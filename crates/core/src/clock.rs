//! 时钟抽象（便于测试时间相关逻辑）。

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub trait Clock: Send + Sync + 'static {
    /// 当前 Unix 时间戳（秒，UTC）。
    fn now_unix(&self) -> i64;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_unix(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or_default()
    }
}

/// 测试用固定时钟。
#[derive(Debug)]
pub struct FixedClock {
    now: AtomicI64,
}

impl FixedClock {
    pub fn new(now_unix: i64) -> Self {
        Self {
            now: AtomicI64::new(now_unix),
        }
    }

    pub fn set(&self, now_unix: i64) {
        self.now.store(now_unix, Ordering::SeqCst);
    }

    pub fn advance(&self, seconds: i64) {
        self.now.fetch_add(seconds, Ordering::SeqCst);
    }
}

impl Clock for FixedClock {
    fn now_unix(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_clock_returns_plausible_timestamp() {
        let now = SystemClock.now_unix();
        let expected = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("系统时间应晚于 1970")
            .as_secs() as i64;
        assert!(
            (now - expected).abs() <= 5,
            "系统时钟偏差过大: {now} vs {expected}"
        );
    }

    #[test]
    fn fixed_clock_can_be_set_and_advanced() {
        let clock = FixedClock::new(1_700_000_000);
        assert_eq!(clock.now_unix(), 1_700_000_000);
        clock.advance(60);
        assert_eq!(clock.now_unix(), 1_700_000_060);
        clock.set(0);
        assert_eq!(clock.now_unix(), 0);
    }
}
