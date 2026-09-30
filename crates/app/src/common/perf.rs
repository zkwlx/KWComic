//! 应用级性能探针（`docs/12` GAP-P3-3 / `docs/11` §10.4）。
//!
//! 用途：在真实 winit + Skia 窗口上量「冷启动到首屏内容 / 翻页完成延迟 / 缩放与滚动期间 UI 线程
//! 是否跟得上 / 常驻内存」。每个阶段写一行 `PERF {json}` 到 stdout，`scripts/perf.sh` 多次运行后
//! 汇总中位数与 p95；正常启动（不带 `--perf-probe` / `CS_PERF=1`）时这个模块一行都不执行。
//!
//! 数据来源：`mark_process_start` 记下的进程启动时刻、UI 定时器的墙钟时间、`ps` 的 RSS。
//! 消费方：`reader::probe` / `library::probe`。
//!
//! 已知限制（实测，见 `docs/12` §7.2）：`Window::set_rendering_notifier`（本可给出每帧
//! `AfterRendering` 时间戳）在 winit + Skia 的 macOS 组合下**一次都不回调**，所以这里不报告
//! 帧间隔/p95 帧时间，只报告上面这些可复现的墙钟指标。要补帧时间得改用 winit 层的
//! `RedrawRequested`（`i-slint-backend-winit` 的 `CustomApplicationHandler`）或升级 Slint。

use std::time::Instant;

use slint::ComponentHandle;
use slint::LogicalPosition;
use slint::platform::WindowEvent;

/// `main()` 的第一件事：记下进程启动时刻（冷启动计时的起点）。
pub fn mark_process_start() {
    PROCESS_START.get_or_init(Instant::now);
}

static PROCESS_START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// 探针模式：命令行带 `--perf-probe`，或 `CS_PERF=1`。
pub fn enabled() -> bool {
    std::env::var("CS_PERF").is_ok_and(|value| value == "1")
        || std::env::args().any(|argument| argument == "--perf-probe")
}

/// 进程启动到现在的毫秒数。
pub fn ms_since_start() -> f64 {
    let start = *PROCESS_START.get_or_init(Instant::now);
    round2(start.elapsed().as_secs_f64() * 1000.0)
}

/// 一组毫秒样本的 p50 / p95 / 最大 / 均值。
#[derive(Default)]
pub struct Latency {
    samples: Vec<f64>,
}

impl Latency {
    pub fn push(&mut self, value_ms: f64) {
        self.samples.push(value_ms);
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// `(p50, p95, max, mean)`；没有样本时是 `None`。
    pub fn summary(&self) -> Option<(f64, f64, f64, f64)> {
        if self.samples.is_empty() {
            return None;
        }
        let mut sorted = self.samples.clone();
        sorted.sort_by(f64::total_cmp);
        let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
        Some((
            round2(percentile(&sorted, 0.50)),
            round2(percentile(&sorted, 0.95)),
            round2(sorted[sorted.len() - 1]),
            round2(mean),
        ))
    }
}

/// 把 `Latency` 展开成 `emit` 的字段（`latency_fields("flip", "ms", …)` →
/// `flip_p50_ms` / `flip_p95_ms` / `flip_max_ms` / `flip_mean_ms`）。
pub fn latency_fields(prefix: &str, unit: &str, latency: &Latency) -> Vec<(String, f64)> {
    let Some((p50, p95, max, mean)) = latency.summary() else {
        return vec![(format!("{prefix}_samples"), 0.0)];
    };
    vec![
        (format!("{prefix}_samples"), latency.len() as f64),
        (format!("{prefix}_p50_{unit}"), p50),
        (format!("{prefix}_p95_{unit}"), p95),
        (format!("{prefix}_max_{unit}"), max),
        (format!("{prefix}_mean_{unit}"), mean),
    ]
}

/// 派发一次滚轮事件（UI 线程），返回这次派发占用的毫秒数。
pub fn scroll_once<C: ComponentHandle>(ui: &C, position: LogicalPosition, delta_y: f32) -> f64 {
    time_ms(|| {
        let _ = ui
            .window()
            .dispatch_event_with_result(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.0,
                delta_y,
            });
    })
}

/// 量一段 UI 线程代码（派发回调 / 事件）占用的毫秒数。
pub fn time_ms(run: impl FnOnce()) -> f64 {
    let started = Instant::now();
    run();
    started.elapsed().as_secs_f64() * 1000.0
}

/// 当前进程的常驻内存（MB）。
pub fn rss_mb() -> Option<f64> {
    let pid = std::process::id().to_string();
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .ok()?;
    let kilobytes: f64 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .ok()?;
    Some(round2(kilobytes / 1024.0))
}

/// 打一行 `PERF {"app":…,"phase":…,…}`（`scripts/perf.sh` 按行解析）。
pub fn emit(app: &str, phase: &str, fields: &[(String, f64)]) {
    let mut map = serde_json::Map::new();
    map.insert("app".to_string(), serde_json::Value::from(app));
    map.insert("phase".to_string(), serde_json::Value::from(phase));
    for (key, value) in fields {
        map.insert(key.clone(), serde_json::Value::from(*value));
    }
    println!("PERF {}", serde_json::Value::Object(map));
}

/// 里程碑行：`at_ms` = 进程启动到现在的毫秒数，后面跟 `extra` 里的字段。
///
/// 阶段耗时用 `at_ms` 的差值算（同一进程内所有线程共用 [`PROCESS_START`] 这个时间基），
/// 这样后台线程里发生的事件（打开会话 / 探测页尺寸 / 首帧）也能与 UI 侧的里程碑对齐。
pub fn milestone(app: &str, phase: &str, extra: &[(String, f64)]) {
    let mut fields = Vec::with_capacity(extra.len() + 1);
    fields.push(("at_ms".to_string(), ms_since_start()));
    fields.extend_from_slice(extra);
    emit(app, phase, &fields);
}

pub fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = ((sorted.len() - 1) as f64 * fraction).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentile_picks_nearest_rank() {
        let values = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
        assert_eq!(percentile(&values, 0.5), 6.0);
        assert_eq!(percentile(&values, 0.95), 10.0);
        assert_eq!(percentile(&[], 0.95), 0.0);
    }

    #[test]
    fn latency_summary_reports_p50_p95_max_mean() {
        let mut latency = Latency::default();
        for sample in [10.0, 20.0, 30.0, 40.0] {
            latency.push(sample);
        }
        let (p50, p95, max, mean) = latency.summary().unwrap_or_default();
        // 最近秩：4 个样本的 p50 落在第 round(1.5)=2 号（0 起算）样本上
        assert_eq!((p50, p95, max, mean), (30.0, 40.0, 40.0, 25.0));
        assert_eq!(latency_fields("flip", "ms", &latency)[1].0, "flip_p50_ms");
        assert!(Latency::default().summary().is_none());
    }
}
