//! 长任务取消与进度（见 `docs/02` 第 8 节）。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, TS)]
#[serde(transparent)]
#[ts(export, type = "string")]
pub struct JobId(pub String);

impl JobId {
    pub fn new(kind: &str) -> Self {
        Self(format!("{kind}-{}", nanoid::nanoid!(12)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// 可克隆的取消标志，任务在安全点轮询 `is_cancelled()`。
#[derive(Debug, Clone, Default)]
pub struct CancelFlag {
    flag: Arc<AtomicBool>,
}

impl CancelFlag {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    /// 若已请求取消则返回 `AppError::JobCancelled`。
    pub fn check(&self) -> Result<(), crate::error::AppError> {
        if self.is_cancelled() {
            return Err(crate::error::AppError::JobCancelled);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct JobProgress {
    pub job_id: JobId,
    pub phase: String,
    pub done: u64,
    pub total: u64,
    pub current: Option<String>,
}

impl JobProgress {
    pub fn percent(&self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        (self.done as f64 / self.total as f64 * 100.0) as f32
    }
}

#[derive(Debug, Clone)]
pub struct ProgressMeter {
    total: Arc<AtomicU64>,
    done: Arc<AtomicU64>,
}

impl ProgressMeter {
    pub fn new(total: u64) -> Self {
        Self {
            total: Arc::new(AtomicU64::new(total)),
            done: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn inc(&self, by: u64) {
        self.done.fetch_add(by, Ordering::SeqCst);
    }

    pub fn snapshot(&self) -> (u64, u64) {
        (
            self.done.load(Ordering::SeqCst),
            self.total.load(Ordering::SeqCst),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_flag_starts_unset_and_can_be_cancelled() {
        let flag = CancelFlag::new();
        assert!(!flag.is_cancelled());
        flag.check().expect("未取消时不应报错");
        flag.cancel();
        assert!(flag.is_cancelled());
        let cloned = flag.clone();
        assert!(cloned.is_cancelled(), "克隆应共享同一标志");
    }

    #[test]
    fn cancel_flag_check_returns_job_cancelled() {
        let flag = CancelFlag::new();
        flag.cancel();
        let err = flag.check().expect_err("应返回错误");
        assert_eq!(err.code(), crate::error::ErrorCode::JobCancelled);
    }

    #[test]
    fn job_id_has_kind_prefix_and_is_unique() {
        let a = JobId::new("scan");
        let b = JobId::new("scan");
        assert!(a.as_str().starts_with("scan-"), "实际: {}", a.as_str());
        assert_ne!(a, b, "两次生成的 JobId 应不同");
        assert_eq!(a.as_str().len(), "scan-".len() + 12, "应为 nanoid(12)");
    }

    #[test]
    fn percent_handles_zero_total() {
        let progress = JobProgress {
            job_id: JobId::new("scan"),
            phase: "enumerate".into(),
            done: 0,
            total: 0,
            current: None,
        };
        assert_eq!(progress.percent(), 0.0);
    }

    #[test]
    fn percent_is_done_over_total() {
        let progress = JobProgress {
            job_id: JobId::new("scan"),
            phase: "metadata".into(),
            done: 25,
            total: 200,
            current: Some("/x/y.cbz".into()),
        };
        assert!((progress.percent() - 12.5).abs() < f32::EPSILON);
    }

    #[test]
    fn progress_meter_tracks_increments() {
        let meter = ProgressMeter::new(10);
        meter.inc(3);
        meter.inc(2);
        assert_eq!(meter.snapshot(), (5, 10));
    }
}
