//! 阅读器性能探针（`docs/12` GAP-P3-3）：
//! 冷启动到首屏内容 → 打开后的第一次翻页 → 连翻 20 页 → 缩放 6 次 → 常驻内存，
//! 最后自动退出事件循环。
//!
//! 由 `reader::run` 在 `common::perf::enabled()` 时调用。口径见 `common::perf` 的模块注释：
//! 「第一次翻页」是动作 → 页面渲染结果回投 UI 的墙钟延迟（10ms 轮询）；
//! 「连翻 / 缩放」量的是每次动作占用的 UI 线程时间（能不能跟上输入），不是合成器帧时间。
//!
//! 滚动没做：`docs/12` §7.2 记了原因——连续模式里合成 40 次滚轮事件会让 UI 线程卡住
//! （0% CPU、事件循环不再出回调，疑似与后台渲染线程的锁交互死锁），先按「不稳定的测量」
//! 放到后续任务里查。

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::ComponentHandle;

use crate::ReaderWindow;
use crate::common::perf::{self, Latency};

/// 轮询节拍：10ms ≈ 60fps 帧间隔的一半。
const TICK: Duration = Duration::from_millis(10);
/// 动作段每 5 拍派发一次（≈50ms 一次，接近人手速）。
const TICKS_PER_STEP: u32 = 5;
const FLIP_STEPS: u32 = 20;
const ZOOM_STEPS: u32 = 6;
/// 等渲染结果的上限（超时按「这次没有渲染」处理）。
const RENDER_TIMEOUT: Duration = Duration::from_secs(5);
/// 首屏就绪最多等这么久（书没打开就放弃）。
const READY_TIMEOUT: Duration = Duration::from_secs(30);
/// 第一次翻页若 200ms 内没看到 `page-loading`，就当命中缓存、不记延迟。
const FIRST_FLIP_PROBE: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    WaitReady,
    FirstFlipWait,
    Flip,
    Zoom,
    Report,
    Done,
}

/// 跑完整套探针；返回的定时器要由调用方保活到应用退出。
pub fn run(ui: &ReaderWindow) -> Option<slint::Timer> {
    let ui_weak = ui.as_weak();
    let stage = Rc::new(Cell::new(Stage::WaitReady));
    let started = Rc::new(Cell::new(Instant::now()));
    let action_started = Rc::new(Cell::new(Instant::now()));
    let render_seen = Rc::new(Cell::new(false));
    let ticks = Rc::new(Cell::new(0_u32));
    let flip_ms = Rc::new(RefCell::new(Latency::default()));
    let zoom_ms = Rc::new(RefCell::new(Latency::default()));

    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, TICK, move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        match stage.get() {
            Stage::WaitReady => {
                if ui.get_has_comic() && !ui.get_page_loading() {
                    let fields = vec![("page_ready_ms".to_string(), perf::ms_since_start())];
                    perf::emit("reader", "cold_start", &fields);
                    start_first_flip(&ui, &stage, &action_started, &render_seen);
                } else if started.get().elapsed() > READY_TIMEOUT {
                    tracing::warn!("性能探针：等不到打开的漫画，放弃");
                    stage.set(Stage::Report);
                }
            }
            Stage::FirstFlipWait => {
                let elapsed = action_started.get().elapsed();
                if render_seen.get() && ui.get_page_loading() && elapsed < RENDER_TIMEOUT {
                    return;
                }
                if !render_seen.get() {
                    if elapsed < FIRST_FLIP_PROBE {
                        return;
                    }
                    perf::emit(
                        "reader",
                        "first_flip_cached",
                        &[("first_flip_ms".to_string(), perf::round2(ms(elapsed)))],
                    );
                } else {
                    perf::emit(
                        "reader",
                        "first_flip",
                        &[("first_flip_ms".to_string(), perf::round2(ms(elapsed)))],
                    );
                }
                ticks.set(0);
                stage.set(Stage::Flip);
            }
            Stage::Flip | Stage::Zoom => {
                ticks.set(ticks.get() + 1);
                if ticks.get() >= TICKS_PER_STEP {
                    ticks.set(0);
                    do_action(&ui, stage.get(), &flip_ms, &zoom_ms);
                }
                let (done, _) = progress(stage.get(), &flip_ms, &zoom_ms);
                if !done {
                    return;
                }
                finish_stage(&ui, &stage, &flip_ms, &zoom_ms);
                ticks.set(0);
            }
            Stage::Report => {
                if let Some(rss) = perf::rss_mb() {
                    perf::emit("reader", "memory", &[("rss_mb".to_string(), rss)]);
                }
                stage.set(Stage::Done);
                let _ = slint::quit_event_loop();
            }
            Stage::Done => {}
        }
    });
    Some(timer)
}

fn start_first_flip(
    ui: &ReaderWindow,
    stage: &Cell<Stage>,
    action_started: &Cell<Instant>,
    render_seen: &Cell<bool>,
) {
    action_started.set(Instant::now());
    ui.invoke_next_page();
    render_seen.set(ui.get_page_loading());
    stage.set(Stage::FirstFlipWait);
}

fn do_action(
    ui: &ReaderWindow,
    stage: Stage,
    flip_ms: &RefCell<Latency>,
    zoom_ms: &RefCell<Latency>,
) {
    match stage {
        Stage::Flip => {
            if ui.get_page_index() >= ui.get_page_count() - 1 {
                // 翻到末页就回到第 1 页，保证 20 次都有动作
                ui.invoke_first_page();
            }
            let cost = perf::time_ms(|| ui.invoke_next_page());
            flip_ms.borrow_mut().push(cost);
        }
        Stage::Zoom => {
            let cost = perf::time_ms(|| ui.invoke_zoom_in());
            zoom_ms.borrow_mut().push(cost);
        }
        _ => {}
    }
}

/// 当前阶段是否凑够了样本（返回 `(完成, 已收样本数)`）。
fn progress(stage: Stage, flip_ms: &RefCell<Latency>, zoom_ms: &RefCell<Latency>) -> (bool, u32) {
    let (latency, limit) = match stage {
        Stage::Flip => (flip_ms, FLIP_STEPS),
        _ => (zoom_ms, ZOOM_STEPS),
    };
    let count = latency.borrow().len() as u32;
    (count >= limit, count)
}

fn finish_stage(
    ui: &ReaderWindow,
    stage: &Cell<Stage>,
    flip_ms: &RefCell<Latency>,
    zoom_ms: &RefCell<Latency>,
) {
    match stage.get() {
        Stage::Flip => {
            let mut fields = perf::latency_fields("flip", "ms", &flip_ms.borrow());
            fields.push(("flip_steps".to_string(), FLIP_STEPS as f64));
            perf::emit("reader", "flip", &fields);
            stage.set(Stage::Zoom);
        }
        Stage::Zoom => {
            let mut fields = perf::latency_fields("zoom", "ms", &zoom_ms.borrow());
            fields.push(("zoom_steps".to_string(), ZOOM_STEPS as f64));
            perf::emit("reader", "zoom", &fields);
            ui.invoke_zoom_reset();
            stage.set(Stage::Report);
        }
        _ => stage.set(Stage::Report),
    }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}
