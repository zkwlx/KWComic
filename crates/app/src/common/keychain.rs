//! Comic Vine API Key 的凭据存储（`docs/02` §安全：不写明文配置文件；`docs/05` LIB-24）。
//!
//! 生产实现走 macOS Keychain（generic password，service = `dev.kwcomic.comicvine`，
//! account = `api-key`，可以在「钥匙串访问」里查看 / 删除）；非 macOS 平台返回 `None` / `Err`，
//! 调用方回退到设置文件。集成测试注入 [`MemoryKeyStore`]，不碰真实钥匙串。

use std::sync::Mutex;

/// Keychain 条目的服务名 / 账号名（固定）。
pub const KEYCHAIN_SERVICE: &str = "dev.kwcomic.comicvine";
pub const KEYCHAIN_ACCOUNT: &str = "api-key";

/// 凭据存储抽象：生产 = Keychain；集成测试 / 无 Keychain 环境 = 内存。
pub trait ComicVineKeyStore: Send + Sync {
    /// 读 Key；没有或读不到返回 `None`。
    fn load(&self) -> Option<String>;
    /// 写 / 覆盖 Key。
    fn save(&self, key: &str) -> Result<(), String>;
}

/// 生产实现：macOS Keychain。
#[derive(Debug, Default)]
pub struct KeychainKeyStore;

#[cfg(target_os = "macos")]
impl ComicVineKeyStore for KeychainKeyStore {
    fn load(&self) -> Option<String> {
        match security_framework::passwords::get_generic_password(
            KEYCHAIN_SERVICE,
            KEYCHAIN_ACCOUNT,
        ) {
            Ok(bytes) => String::from_utf8(bytes).ok(),
            // 条目不存在 / 用户拒绝访问：都按「没有 Key」处理（向导会停在配置步骤）
            Err(error) => {
                tracing::debug!(%error, "Keychain 里没有可用的 Comic Vine Key");
                None
            }
        }
    }

    fn save(&self, key: &str) -> Result<(), String> {
        security_framework::passwords::set_generic_password(
            KEYCHAIN_SERVICE,
            KEYCHAIN_ACCOUNT,
            key.as_bytes(),
        )
        .map_err(|error| error.to_string())
    }
}

#[cfg(not(target_os = "macos"))]
impl ComicVineKeyStore for KeychainKeyStore {
    fn load(&self) -> Option<String> {
        None
    }

    fn save(&self, _key: &str) -> Result<(), String> {
        Err(crate::tr!("当前平台没有 Keychain 实现（回退到设置文件）"))
    }
}

/// 内存实现：集成测试与无 Keychain 环境用（进程退出即失）。
#[derive(Debug, Default)]
pub struct MemoryKeyStore(Mutex<Option<String>>);

impl MemoryKeyStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ComicVineKeyStore for MemoryKeyStore {
    fn load(&self) -> Option<String> {
        self.0.lock().ok().and_then(|slot| slot.clone())
    }

    fn save(&self, key: &str) -> Result<(), String> {
        let mut slot = self.0.lock().map_err(|_| crate::tr!("锁失效"))?;
        *slot = Some(key.to_string());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn memory_store_round_trips() {
        let store = MemoryKeyStore::new();
        assert_eq!(store.load(), None);
        store.save("abc123").expect("保存");
        assert_eq!(store.load().as_deref(), Some("abc123"));
        store.save("def456").expect("覆盖");
        assert_eq!(store.load().as_deref(), Some("def456"));
    }
}
