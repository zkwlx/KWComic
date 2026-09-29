//! 书库性能探针（`docs/12` GAP-P3-3）：冷启动到网格就绪 → 连续滚动 40 步 → 常驻内存，
//! 最后自动退出事件循环。
//!
//! 由 `library::run` 在 `common::perf::enabled()` 时调用。指标口径见 `common::perf` 的模块注释：
//! 「滚动」量的是 UI 线程派发 40 次滚轮事件各占多少时间（能不能跟上 60fps 的输入），
//! 不是合成器帧时间。
//!
//! 已知限制：2 万项真实规模的网格还没有 fixture（`fixtures/` 里只有演示库），
//! 这一轮量的是演示库规模；真实规模的冷启动与滚动另开任务。

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::ComponentHandle;
use slint::LogicalPosition;

use crate::AppWindow;
use crate::common::perf::{self, Latency};

const TICK: Duration = Duration::from_millis(10);
const SCROLL_TICKS_PER_STEP: u32 = 5;
const SCROLL_STEPS: u32 = 40;
const SCROLL_STEP_PX: f32 = 240.0;
const READY_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    WaitReady,
    Scroll,
    Report,
    Done,
}

/// 跑完整套探针；返回的定时器要由调用方保活到应用退出。
pub fn run(ui: &AppWindow) -> Option<slint::Timer> {
    let ui_weak = ui.as_weak();
    let stage = Rc::new(Cell::new(Stage::WaitReady));
    let started = Rc::new(Cell::new(Instant::now()));
    let ticks = Rc::new(Cell::new(0_u32));
    let dispatch_us = Rc::new(RefCell::new(Latency::default()));
    let scroll_started = Rc::new(Cell::new(Instant::now()));

    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, TICK, move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        match stage.get() {
            Stage::WaitReady => {
                if ui.get_has_library() && ui.get_total_count() > 0 {
                    let fields = vec![
                        ("grid_ready_ms".to_string(), perf::ms_since_start()),
                        ("comics".to_string(), ui.get_total_count() as f64),
                    ];
                    perf::emit("library", "cold_start", &fields);
                    scroll_started.set(Instant::now());
                    stage.set(Stage::Scroll);
                } else if started.get().elapsed() > READY_TIMEOUT {
                    tracing::warn!("性能探针：等不到打开的漫画库，放弃");
                    stage.set(Stage::Report);
                }
            }
            Stage::Scroll => {
                ticks.set(ticks.get() + 1);
                if ticks.get() < SCROLL_TICKS_PER_STEP {
                    return;
                }
                ticks.set(0);
                let cost = perf::scroll_once(&ui, center(&ui), SCROLL_STEP_PX);
                dispatch_us.borrow_mut().push(cost);
                if (dispatch_us.borrow().len() as u32) < SCROLL_STEPS {
                    return;
                }
                let mut fields = vec![
                    ("scroll_steps".to_string(), SCROLL_STEPS as f64),
                    (
                        "scroll_wall_ms".to_string(),
                        perf::round2(scroll_started.get().elapsed().as_secs_f64() * 1000.0),
                    ),
                ];
                fields.extend(perf::latency_fields(
                    "scroll_dispatch",
                    "ms",
                    &dispatch_us.borrow(),
                ));
                perf::emit("library", "scroll", &fields);
                stage.set(Stage::Report);
            }
            Stage::Report => {
                if let Some(rss) = perf::rss_mb() {
                    perf::emit("library", "memory", &[("rss_mb".to_string(), rss)]);
                }
                stage.set(Stage::Done);
                let _ = slint::quit_event_loop();
            }
            Stage::Done => {}
        }
    });
    Some(timer)
}

fn center(ui: &AppWindow) -> LogicalPosition {
    let physical = ui.window().size();
    let scale = ui.window().scale_factor();
    LogicalPosition::new(
        physical.width as f32 / scale / 2.0,
        physical.height as f32 / scale / 2.0,
    )
}
