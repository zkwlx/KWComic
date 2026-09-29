//! 日志初始化：滚动文件 + stderr（见 `docs/02` 第 10 节）。

use std::path::Path;

use crate::error::AppError;

/// 日志初始化句柄；析构时刷新缓冲。
pub struct LogGuard {
    _inner: tracing_appender::non_blocking::WorkerGuard,
    path: std::path::PathBuf,
}

impl LogGuard {
    /// 当前日志文件所在目录（轮转文件的"当前"文件由 tracing-appender 管理）。
    pub fn dir(&self) -> &Path {
        &self.path
    }
}

/// 初始化日志。`level` 形如 `info` / `debug`；`file_prefix` 用于多应用隔离（reader/library）。
pub fn init(log_dir: &Path, file_prefix: &str, level: &str) -> Result<LogGuard, AppError> {
    use tracing_subscriber::layer::SubscriberExt;

    std::fs::create_dir_all(log_dir)?;
    let level = level.trim().to_ascii_lowercase();
    if !matches!(
        level.as_str(),
        "trace" | "debug" | "info" | "warn" | "error"
    ) {
        return Err(AppError::InvalidInput(format!("非法日志级别: {level}")));
    }
    let filter = tracing_subscriber::EnvFilter::try_new(&level)
        .map_err(|err| AppError::InvalidInput(format!("非法日志过滤表达式 {level}: {err}")))?;

    let file_appender = tracing_appender::rolling::daily(log_dir, format!("{file_prefix}.log"));
    let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);

    let subscriber = tracing_subscriber::registry()
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(non_blocking)
                .with_ansi(false)
                .with_target(true),
        )
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr));

    // 已初始化时（例如测试中多次调用）忽略错误，保持首个 subscriber 生效
    if let Err(err) = tracing::subscriber::set_global_default(subscriber) {
        eprintln!("日志系统已初始化，忽略重复初始化: {err}");
    }

    Ok(LogGuard {
        _inner: guard,
        path: log_dir.to_path_buf(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_creates_dir_and_writes_log_lines() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log_dir = dir.path().join("logs");
        let guard = init(&log_dir, "reader-test", "info").expect("初始化日志失败");
        tracing::info!(target: "test", "hello-comic-suite");
        drop(guard); // 触发 flush

        let files: Vec<_> = std::fs::read_dir(&log_dir)
            .expect("列目录失败")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect();
        assert!(!files.is_empty(), "应生成日志文件");
        let contents: String = files
            .iter()
            .map(|p| std::fs::read_to_string(p).unwrap_or_default())
            .collect();
        assert!(
            contents.contains("hello-comic-suite"),
            "日志内容缺失: {contents}"
        );
    }

    #[test]
    fn init_is_fallible_for_invalid_level() {
        let dir = tempfile::tempdir().expect("tempdir");
        // 非法 level 不应 panic，而是返回错误
        let result = init(&dir.path().join("logs"), "reader-test", "not-a-level");
        assert!(result.is_err());
    }
}
