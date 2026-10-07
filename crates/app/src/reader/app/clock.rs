//! 阅读账本与「最近打开」列表（`crates/app/src/reader/app.rs` 的子模块）。
//!
//! 数据来源 / 去向：
//! - 账本：打开漫画时由会话层记「打开次数」，这里按 15s 心跳累加阅读秒数，
//!   攒够一批交给后台线程写进阅读器状态库（`docs/03` 第 6 节）；
//! - 最近列表：读阅读器状态库的 `recent_file`，回投给空状态浮层与「⌃⌘O 打开最近一部」。
//!
//! 唯一的共享状态是 `Inner.reading_clock`（`Mutex<ReadingClock>`）：唯一写入方是
//! [`ReadingClock::tick`]（心跳）与 [`ReadingClock::switch_to`]（换书 / 退出）。

use super::*;

/// 阅读账本：结算心跳（秒）。
pub(super) const READING_CLOCK_TICK: Duration = Duration::from_secs(15);
/// 阅读账本：这么长时间没有任何活动（翻页 / 键鼠）就不再把间隔算成阅读。
///
/// 15 分钟（2026-10-02 调整，原 5 分钟）：慢读一页文字量大的页面常常超过 5 分钟，
/// 原来的窗口会把这段真实阅读截掉；放宽到 15 分钟后「挂着去干别的」最多多算 15 分钟，
/// 两次误判的代价不对等。要再调就改这一个常量。
const READING_IDLE_CUTOFF_MS: u64 = 15 * 60 * 1000;
/// 阅读账本：攒够这么多秒就落库一次（崩掉最多丢这么多）。
pub(super) const READING_FLUSH_SECONDS: i64 = 60;

/// 阅读时长账本：谁在计、攒了多少、上次结算在什么时候。
///
/// 语义（2026-10-01 用户要求「记录每本漫画的总浏览时长、次数」）：打开一部漫画就从它
/// 开始计时，每 [`READING_CLOCK_TICK`] 结算一次，**只有「最近有活动」的那段间隔**算进
/// 阅读时长——离开电脑或睡着时不会把一整夜算成阅读。次数由会话层在打开时 +1。
pub(super) struct ReadingClock {
    /// 正在记账的漫画内容哈希；`None` = 当前没有打开的漫画。
    hash: Option<String>,
    /// 已结算但还没落库的秒数。
    pending_seconds: i64,
    /// 上次结算的 Unix 毫秒。
    last_tick_ms: u64,
}

impl ReadingClock {
    pub(super) fn new(now_ms: u64) -> Self {
        Self {
            hash: None,
            pending_seconds: 0,
            last_tick_ms: now_ms,
        }
    }

    /// 结算到 `now_ms`：攒够一批时返回 `(hash, 秒数)` 交调用方落库。
    pub(super) fn tick(&mut self, now_ms: u64, idle_ms: u64) -> Option<(String, i64)> {
        let elapsed_ms = now_ms.saturating_sub(self.last_tick_ms);
        self.last_tick_ms = now_ms;
        let hash = self.hash.clone()?;
        if elapsed_ms > 0 && idle_ms <= READING_IDLE_CUTOFF_MS {
            self.pending_seconds += (elapsed_ms / 1000) as i64;
        }
        if self.pending_seconds < READING_FLUSH_SECONDS {
            return None;
        }
        Some((hash, std::mem::take(&mut self.pending_seconds)))
    }

    /// 换一部漫画（`None` = 关掉漫画 / 退出）：把欠账交出来落库。
    pub(super) fn switch_to(&mut self, hash: Option<String>, now_ms: u64) -> Option<(String, i64)> {
        self.last_tick_ms = now_ms;
        let flushed = match (self.hash.take(), std::mem::take(&mut self.pending_seconds)) {
            (Some(previous), seconds) if seconds > 0 => Some((previous, seconds)),
            _ => None,
        };
        self.hash = hash;
        flushed
    }

    /// 无痕阅读（READ-31）：丢掉攒下的秒数（时间照常推进，但不记账）。
    pub(super) fn discard_pending(&mut self, now_ms: u64) {
        self.pending_seconds = 0;
        self.last_tick_ms = now_ms;
    }
}

/// 阅读账本落库（后台线程）：写进阅读状态库后顺带通知书库同步一次，
/// 这样书库开着时统计面板很快就能看到新的时长 / 次数。
pub(super) fn flush_reading_seconds(inner: Arc<Inner>, hash: String, seconds: i64) {
    if seconds <= 0 {
        return;
    }
    if inner.incognito.load(Ordering::Relaxed) {
        tracing::debug!(seconds, "无痕阅读：丢弃阅读时长，不写账本");
        return;
    }
    std::thread::spawn(move || {
        if let Err(error) = inner.manager.add_reading_seconds(&hash, seconds) {
            tracing::warn!(%error, hash, seconds, "阅读时长写入失败");
            return;
        }
        tracing::debug!(hash, seconds, "阅读时长已记账");
        let socket = comic_core::open_channel::library_progress_socket_path(&inner.data_root);
        if let Err(error) = comic_core::open_channel::send_progress_notice(&socket, &hash) {
            tracing::debug!(%error, "书库没在监听进度通知（正常）");
        }
    });
}

/// 打开新漫画时切换账本对象：先把上一部没落库的时间交出去，再从新的这部开始计时。
pub(super) fn switch_reading_session(inner: &Arc<Inner>, hash: String) {
    let pending = {
        let Ok(mut clock) = inner.reading_clock.lock() else {
            return;
        };
        clock.switch_to(Some(hash), now_millis())
    };
    if let Some((previous, seconds)) = pending {
        flush_reading_seconds(Arc::clone(inner), previous, seconds);
    }
}

/// 后台加载最近打开列表（20 条）并回投到空状态浮层。
///
/// 抽成自由函数（只吃 `Arc<Inner>` + `Weak`）是因为打开漫画的回投闭包里拿不到 `Rc<App>`：
/// 每次打开成功后都要刷新这份列表，「⌃⌘O 打开最近一部」才能直接读它、不再在 UI 线程查状态库。
pub(super) fn load_recents_async(inner: Arc<Inner>, weak: slint::Weak<ReaderWindow>) {
    std::thread::spawn(move || {
        // 20 条（GAP-P2-7）；缺失文件置灰并提示
        let entries = inner.manager.recent(20).unwrap_or_default();
        let items: Vec<ReaderRecentItem> = entries
            .iter()
            .map(|entry| {
                let missing = !entry.path.is_file();
                ReaderRecentItem {
                    title: SharedString::from(entry.title.clone()),
                    detail: SharedString::from(if missing {
                        crate::tr!("文件已不在原位置：{}", entry.path.display())
                    } else {
                        crate::tr!(
                            "第 {} / {} 页 · {}",
                            entry.current_page,
                            entry.page_count,
                            util::format_added(entry.opened_at, util::now_unix()),
                        )
                    }),
                    path: SharedString::from(entry.path.to_string_lossy().to_string()),
                    hash: SharedString::from(entry.hash.clone()),
                    missing,
                }
            })
            .collect();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_recents(ModelRc::new(VecModel::from(items)));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{READING_FLUSH_SECONDS, READING_IDLE_CUTOFF_MS, ReadingClock};

    /// 有活动的间隔按秒累加，攒够一批才吐出来（中途不落库）。
    #[test]
    fn reading_clock_accumulates_only_active_time() {
        let mut clock = ReadingClock::new(0);
        assert_eq!(clock.tick(15_000, 0), None, "没有打开的漫画时不记账");

        clock.switch_to(Some("hash-a".to_string()), 0);
        // 15s 一跳：第一跳 15s 不够落库门槛，第二跳再 +60s 才吐出一批 75s
        assert_eq!(clock.tick(15_000, 0), None, "15s：还没到落库阈值");
        let flush_at = 15_000 + READING_FLUSH_SECONDS as u64 * 1_000;
        let (hash, seconds) = clock.tick(flush_at, 0).expect("攒够一批");
        assert_eq!(hash, "hash-a");
        assert_eq!(seconds, 15 + READING_FLUSH_SECONDS);
        assert_eq!(clock.tick(flush_at, 0), None, "同一时刻不会重复吐数");

        // 闲置超过上限：这段间隔不算阅读
        assert_eq!(
            clock.tick(120_000, READING_IDLE_CUTOFF_MS + 1),
            None,
            "闲置期间不累加"
        );
    }

    /// 换一部漫画 / 退出时把上一部没落库的时间交出来。
    #[test]
    fn reading_clock_flushes_on_switch_and_exit() {
        let mut clock = ReadingClock::new(0);
        clock.switch_to(Some("hash-a".to_string()), 0);
        assert_eq!(clock.tick(15_000, 0), None);
        let (hash, seconds) = clock
            .switch_to(Some("hash-b".to_string()), 15_000)
            .expect("换书结账");
        assert_eq!((hash.as_str(), seconds), ("hash-a", 15));
        assert!(clock.switch_to(None, 15_000).is_none(), "新书还没攒够时间");

        clock.switch_to(Some("hash-b".to_string()), 15_000);
        assert_eq!(clock.tick(30_000, 0), None);
        let (hash, seconds) = clock.switch_to(None, 30_000).expect("退出结账");
        assert_eq!((hash.as_str(), seconds), ("hash-b", 15));
        assert!(
            clock.switch_to(None, 30_000).is_none(),
            "结完账再退出不能重复吐数"
        );
    }
}
