//! 配对码、会话与限流（M7-4）。
//!
//! 数据来源：服务器启动时生成的配对码（打印到终端，M7-7 会在设置面板里显示二维码）。
//! 唯一写入方：本模块（会话表、限流桶）。
//! 消费方：HTTP 中间件（除 `/api/ping` 与 `/api/pair` 外都要求 Bearer token）。

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 限流参数（滑动窗口）。
#[derive(Debug, Clone, Copy)]
pub struct RateLimit {
    pub max_requests: usize,
    pub window: Duration,
}

/// 服务器安全配置。
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// 是否需要配对码（关闭后仅建议绑定 127.0.0.1 时使用）。
    pub pairing_required: bool,
    pub session_ttl: Duration,
    pub max_sessions: usize,
    /// 普通 API 限流。
    pub api_rate: RateLimit,
    /// 配对尝试限流（防止暴力猜 6 位码）。
    pub pair_rate: RateLimit,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            pairing_required: true,
            session_ttl: Duration::from_secs(12 * 60 * 60),
            max_sessions: 8,
            api_rate: RateLimit {
                max_requests: 240,
                window: Duration::from_secs(10),
            },
            pair_rate: RateLimit {
                max_requests: 5,
                window: Duration::from_secs(60),
            },
        }
    }
}

/// 认证与限流状态（挂在 axum state 上）。
pub struct AuthState {
    config: ServerConfig,
    pairing_code: String,
    sessions: Mutex<HashMap<String, Instant>>,
    hits: Mutex<HashMap<IpAddr, VecDeque<Instant>>>,
    pair_hits: Mutex<HashMap<IpAddr, VecDeque<Instant>>>,
}

impl AuthState {
    pub fn new(config: ServerConfig) -> Self {
        Self {
            config,
            // 6 位数字：人工抄写方便；配合「5 次/分钟」的尝试限流，猜中的概率可忽略
            pairing_code: format!("{:06}", rand_u32() % 1_000_000),
            sessions: Mutex::new(HashMap::new()),
            hits: Mutex::new(HashMap::new()),
            pair_hits: Mutex::new(HashMap::new()),
        }
    }

    /// 测试用：固定配对码。
    pub fn with_code(mut self, code: &str) -> Self {
        self.pairing_code = code.to_string();
        self
    }

    pub fn pairing_code(&self) -> &str {
        &self.pairing_code
    }

    pub fn pairing_required(&self) -> bool {
        self.config.pairing_required
    }

    /// 当前有效会话数（M7-7 的设置面板/调试端点展示）。
    pub fn active_sessions(&self) -> usize {
        let Ok(mut sessions) = self.sessions.lock() else {
            return 0;
        };
        let now = Instant::now();
        sessions.retain(|_, issued| now.duration_since(*issued) < self.config.session_ttl);
        sessions.len()
    }

    /// 用配对码换会话 token（码不对返回 None）。
    pub fn pair(&self, code: &str) -> Option<String> {
        if !self.config.pairing_required {
            return Some(self.issue_session());
        }
        if code.trim() != self.pairing_code {
            return None;
        }
        Some(self.issue_session())
    }

    fn issue_session(&self) -> String {
        let token = nanoid::nanoid!(32);
        if let Ok(mut sessions) = self.sessions.lock() {
            let now = Instant::now();
            sessions.retain(|_, issued| now.duration_since(*issued) < self.config.session_ttl);
            // 超出上限时先丢最旧的（多人同时连时不会无限增长）
            while sessions.len() >= self.config.max_sessions {
                let Some(oldest) = sessions
                    .iter()
                    .min_by_key(|(_, issued)| **issued)
                    .map(|(token, _)| token.clone())
                else {
                    break;
                };
                sessions.remove(&oldest);
            }
            sessions.insert(token.clone(), now);
        }
        token
    }

    /// token 是否有效（顺带做过期清理）。
    pub fn authorize(&self, token: &str) -> bool {
        if !self.config.pairing_required {
            return true;
        }
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        let now = Instant::now();
        sessions.retain(|_, issued| now.duration_since(*issued) < self.config.session_ttl);
        sessions.contains_key(token)
    }

    /// 普通 API 限流：超出返回 false（调用方回 429）。
    pub fn allow_api(&self, ip: IpAddr) -> bool {
        self.allow(&self.hits, ip, self.config.api_rate)
    }

    /// 配对尝试限流。
    pub fn allow_pair(&self, ip: IpAddr) -> bool {
        self.allow(&self.pair_hits, ip, self.config.pair_rate)
    }

    fn allow(
        &self,
        buckets: &Mutex<HashMap<IpAddr, VecDeque<Instant>>>,
        ip: IpAddr,
        limit: RateLimit,
    ) -> bool {
        let Ok(mut buckets) = buckets.lock() else {
            return true;
        };
        let now = Instant::now();
        let entry = buckets.entry(ip).or_default();
        while let Some(front) = entry.front() {
            if now.duration_since(*front) > limit.window {
                entry.pop_front();
            } else {
                break;
            }
        }
        if entry.len() >= limit.max_requests {
            return false;
        }
        entry.push_back(now);
        // 桶数量兜底：IP 很多时不要把内存吃光
        if buckets.len() > 1_024 {
            buckets.retain(|_, queue| !queue.is_empty());
        }
        true
    }
}

/// 随机数（`getrandom` 通过 `nanoid` 的依赖链提供；这里只取一个 u32）。
fn rand_u32() -> u32 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos() as u64)
            .unwrap_or_default(),
    );
    hasher.finish() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip() -> IpAddr {
        "127.0.0.1".parse().expect("ip")
    }

    #[test]
    fn pair_issues_session_and_rejects_wrong_code() {
        let auth = AuthState::new(ServerConfig::default()).with_code("123456");
        assert!(auth.pair("000000").is_none());
        let token = auth.pair("123456").expect("配对成功");
        assert_eq!(token.len(), 32);
        assert!(auth.authorize(&token));
        assert!(!auth.authorize("别的 token"));
    }

    #[test]
    fn sessions_expire_and_are_capped() {
        let auth = AuthState::new(ServerConfig {
            session_ttl: Duration::ZERO,
            max_sessions: 2,
            ..ServerConfig::default()
        })
        .with_code("123456");
        let token = auth.pair("123456").expect("配对");
        assert!(!auth.authorize(&token), "TTL 为 0 时立即过期");

        let auth = AuthState::new(ServerConfig {
            max_sessions: 2,
            ..ServerConfig::default()
        })
        .with_code("123456");
        let first = auth.pair("123456").expect("1");
        std::thread::sleep(Duration::from_millis(2));
        let _second = auth.pair("123456").expect("2");
        let _third = auth.pair("123456").expect("3");
        assert!(!auth.authorize(&first), "超过上限时丢掉最旧的会话");
    }

    #[test]
    fn rate_limiter_blocks_after_limit_and_recovers() {
        let auth = AuthState::new(ServerConfig {
            pair_rate: RateLimit {
                max_requests: 2,
                window: Duration::from_millis(50),
            },
            ..ServerConfig::default()
        });
        assert!(auth.allow_pair(ip()));
        assert!(auth.allow_pair(ip()));
        assert!(!auth.allow_pair(ip()), "第三次应被限流");
        std::thread::sleep(Duration::from_millis(60));
        assert!(auth.allow_pair(ip()), "窗口滑过后恢复");
    }

    #[test]
    fn pairing_can_be_disabled_for_localhost() {
        let auth = AuthState::new(ServerConfig {
            pairing_required: false,
            ..ServerConfig::default()
        });
        assert!(auth.authorize("随便什么"));
        assert!(auth.pair("错码").is_some());
    }
}
