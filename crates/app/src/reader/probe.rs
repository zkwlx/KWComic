//! 阅读器性能探针（`docs/12` GAP-P3-3）：
//! 冷启动到首屏内容 → 连翻 20 页（每次都等新页真的显示出来）→ 缩放 6 次 → 常驻内存，
//! 最后自动退出事件循环。
//!
//! 由 `reader::run` 在 `common::perf::enabled()` 时调用。口径见 `common::perf` 的模块注释：
//! 「翻页」是动作 → 新页**显示出来**的墙钟延迟（10ms 轮询），同时也记「派发这次翻页占用的
//! UI 线程时间」（能不能跟上输入）；「缩放」量的是每次动作占用的 UI 线程时间。
//! 渲染阶段耗时（读归档 / 解码 / 旋转合成滤镜 / 缩放）由 `reader::pages::RenderStats` 汇总，
//! 在报告阶段打成一行 `render`。
//!
//! 滚动没做：`docs/12` §7.2 记了原因——连续模式里合成 40 次滚轮事件会让 UI 线程卡住
//! （0% CPU、事件循环不再出回调，疑似与后台渲染线程的锁交互死锁），先按「不稳定的测量」
//! 放到后续任务里查。

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::ComponentHandle;
use slint::Model;

use crate::ReaderWindow;
use crate::common::perf::{self, Latency};

/// 轮询节拍：10ms ≈ 60fps 帧间隔的一半。
const TICK: Duration = Duration::from_millis(10);
/// 每两次翻页之间隔多少拍（≈50ms 一次派发，接近人手速）。
const TICKS_PER_STEP: u32 = 5;
const FLIP_STEPS: u32 = 20;
const ZOOM_STEPS: u32 = 6;
/// 「快速连翻」阶段一次派发多少跳（间隔 [`TICKS_PER_STEP`]，不等待渲染）。
const BURST_STEPS: u32 = 6;
/// 等一屏渲染结果的上限（超时按「这一屏没渲染出来」处理，样本照记，值就是超时值）。
const RENDER_TIMEOUT: Duration = Duration::from_secs(10);
/// 首屏就绪最多等这么久（书没打开就放弃）。
const READY_TIMEOUT: Duration = Duration::from_secs(30);
/// 第一次翻页若这么久还没看到 `page-loading`，就当命中缓存、不计入冷渲染延迟。
const FIRST_FLIP_PROBE: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    WaitReady,
    FirstFlipWait,
    FlipLoop,
    Burst,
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
    let flip_wait_ms = Rc::new(RefCell::new(Latency::default()));
    let flip_dispatch_ms = Rc::new(RefCell::new(Latency::default()));
    let zoom_ms = Rc::new(RefCell::new(Latency::default()));
    // 翻页阶段：正在等新页显示出来时记下期望页码与派发时刻
    let waiting = Rc::new(Cell::new(false));
    let expected_page = Rc::new(Cell::new(0_i32));
    let flip_started = Rc::new(Cell::new(Instant::now()));
    // 快速连翻阶段：连续派发若干跳（不等渲染），再看最后一跳多久显示出来
    let burst_index = Rc::new(Cell::new(0_u32));
    let burst_started = Rc::new(Cell::new(Instant::now()));
    let burst_last_dispatch = Rc::new(Cell::new(Instant::now()));
    let burst_dispatch_ms = Rc::new(Cell::new(0.0_f64));

    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, TICK, move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        match stage.get() {
            Stage::WaitReady => {
                if ui.get_has_comic() && screen_ready(&ui) {
                    perf::emit(
                        "reader",
                        "cold_start",
                        &[("page_ready_ms".to_string(), perf::ms_since_start())],
                    );
                    // 第一次翻页：动作 → 新页显示出来
                    action_started.set(Instant::now());
                    ui.invoke_next_page();
                    render_seen.set(ui.get_page_loading());
                    expected_page.set(ui.get_page_index());
                    stage.set(Stage::FirstFlipWait);
                } else if started.get().elapsed() > READY_TIMEOUT {
                    tracing::warn!("性能探针：等不到打开的漫画，放弃");
                    stage.set(Stage::Report);
                }
            }
            Stage::FirstFlipWait => {
                let elapsed = action_started.get().elapsed();
                let landed = ui.get_page_index() == expected_page.get() && screen_ready(&ui);
                if !landed && elapsed < RENDER_TIMEOUT {
                    return;
                }
                if !landed {
                    tracing::warn!(
                        expected = expected_page.get(),
                        actual = ui.get_page_index(),
                        "性能探针：首次翻页超时（新页没在超时前显示出来）"
                    );
                }
                // 200ms 内没看到过 page-loading：这一次翻页命中了缓存，单独记一条
                if !render_seen.get() && elapsed < FIRST_FLIP_PROBE {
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
                flip_wait_ms.borrow_mut().push(ms(elapsed));
                waiting.set(false);
                ticks.set(0);
                stage.set(Stage::FlipLoop);
            }
            Stage::FlipLoop => {
                // 上一跳还没落地：等它显示出来再派发下一跳，量的是「翻一页要多久」
                if waiting.get() {
                    let elapsed = flip_started.get().elapsed();
                    let landed = ui.get_page_index() == expected_page.get() && screen_ready(&ui);
                    if !landed && elapsed < RENDER_TIMEOUT {
                        return;
                    }
                    flip_wait_ms.borrow_mut().push(ms(elapsed));
                    waiting.set(false);
                    if flip_wait_ms.borrow().len() as u32 >= FLIP_STEPS {
                        finish_flip(&stage, &flip_wait_ms, &flip_dispatch_ms);
                        return;
                    }
                }
                ticks.set(ticks.get() + 1);
                if ticks.get() < TICKS_PER_STEP {
                    return;
                }
                ticks.set(0);
                // 末页就回到第 1 页，保证 20 次都有动作（这一跳不算样本）
                if ui.get_page_index() >= ui.get_page_count() - 1 {
                    ui.invoke_first_page();
                    return;
                }
                let cost = perf::time_ms(|| ui.invoke_next_page());
                flip_dispatch_ms.borrow_mut().push(cost);
                flip_started.set(Instant::now());
                expected_page.set(ui.get_page_index());
                waiting.set(true);
            }
            Stage::Burst => {
                // 第一拍：回到第 1 页，让连翻从一个确定的起点开始
                if burst_index.get() == 0 && !waiting.get() {
                    ui.invoke_first_page();
                    burst_started.set(Instant::now());
                    burst_dispatch_ms.set(0.0);
                    burst_index.set(1);
                    return;
                }
                if burst_index.get() > 0 && burst_index.get() <= BURST_STEPS {
                    ticks.set(ticks.get() + 1);
                    if ticks.get() < TICKS_PER_STEP {
                        return;
                    }
                    ticks.set(0);
                    if ui.get_page_index() >= ui.get_page_count() - 1 {
                        // 已经翻到末页：提前收尾，样本数如实记账
                        let fields = vec![
                            (
                                "burst_steps".to_string(),
                                f64::from(burst_index.get()) - 1.0,
                            ),
                            (
                                "burst_total_ms".to_string(),
                                perf::round2(ms(burst_started.get().elapsed())),
                            ),
                            (
                                "burst_dispatch_ms".to_string(),
                                perf::round2(burst_dispatch_ms.get()),
                            ),
                        ];
                        perf::emit("reader", "burst", &fields);
                        stage.set(Stage::Zoom);
                        return;
                    }
                    let cost = perf::time_ms(|| ui.invoke_next_page());
                    burst_dispatch_ms.set(burst_dispatch_ms.get() + cost);
                    burst_last_dispatch.set(Instant::now());
                    expected_page.set(ui.get_page_index());
                    burst_index.set(burst_index.get() + 1);
                    return;
                }
                // 连翻派发完：等最后一屏显示出来（这段就是用户感知的「卡住」时长）
                let elapsed = burst_last_dispatch.get().elapsed();
                let landed = ui.get_page_index() == expected_page.get() && screen_ready(&ui);
                if !landed && elapsed < RENDER_TIMEOUT {
                    return;
                }
                let fields = vec![
                    ("burst_steps".to_string(), f64::from(BURST_STEPS)),
                    (
                        "burst_total_ms".to_string(),
                        perf::round2(ms(burst_started.get().elapsed())),
                    ),
                    (
                        "burst_drain_ms".to_string(),
                        perf::round2(ms(burst_last_dispatch.get().elapsed())),
                    ),
                    ("burst_landed".to_string(), f64::from(u8::from(landed))),
                    (
                        "burst_dispatch_ms".to_string(),
                        perf::round2(burst_dispatch_ms.get()),
                    ),
                ];
                perf::emit("reader", "burst", &fields);
                ticks.set(0);
                stage.set(Stage::Zoom);
            }
            Stage::Zoom => {
                ticks.set(ticks.get() + 1);
                if ticks.get() < TICKS_PER_STEP {
                    return;
                }
                ticks.set(0);
                let cost = perf::time_ms(|| ui.invoke_zoom_in());
                zoom_ms.borrow_mut().push(cost);
                if (zoom_ms.borrow().len() as u32) < ZOOM_STEPS {
                    return;
                }
                let mut fields = perf::latency_fields("zoom_dispatch", "ms", &zoom_ms.borrow());
                fields.push(("zoom_steps".to_string(), ZOOM_STEPS as f64));
                perf::emit("reader", "zoom", &fields);
                ui.invoke_zoom_reset();
                stage.set(Stage::Report);
            }
            Stage::Report => {
                emit_render_stats();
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

/// 当前这一屏（或平铺的一屏）是否已经真的显示出来。
///
/// 平铺模式不写「整页图」，而是逐格回填 `tile-items` 的 `status`（0 = 未加载），
/// 所以判据是「一屏里的格子全部有结果」；其它模式看 `page-loading`。
fn screen_ready(ui: &ReaderWindow) -> bool {
    let tiles = ui.get_tile_items();
    let rows = tiles.row_count();
    if rows > 0 {
        return (0..rows).all(|index| tiles.row_data(index).is_some_and(|item| item.status != 0));
    }
    !ui.get_page_loading()
}

/// 翻页阶段收尾：等延迟与派发成本各打一行。
fn finish_flip(stage: &Cell<Stage>, wait_ms: &RefCell<Latency>, dispatch_ms: &RefCell<Latency>) {
    let mut fields = perf::latency_fields("flip_wait", "ms", &wait_ms.borrow());
    fields.extend(perf::latency_fields(
        "flip_dispatch",
        "ms",
        &dispatch_ms.borrow(),
    ));
    fields.push(("flip_steps".to_string(), FLIP_STEPS as f64));
    perf::emit("reader", "flip", &fields);
    stage.set(Stage::Burst);
}

/// 渲染阶段汇总（读 / 解码 / 旋转合成滤镜 / 缩放 / 总时长；命中的磁盘缓存单独计数）。
fn emit_render_stats() {
    let Some(stats) = crate::reader::pages::probe_render_stats() else {
        return;
    };
    let samples = stats.snapshot();
    if samples.is_empty() {
        return;
    }
    let mut read_ms = Latency::default();
    let mut decode_ms = Latency::default();
    let mut transform_ms = Latency::default();
    let mut resize_ms = Latency::default();
    let mut total_ms = Latency::default();
    let mut disk_hit_ms = Latency::default();
    let mut source_pixels = 0_u64;
    let mut deliver_pixels = 0_u64;
    let mut disk_hits = 0_u32;
    for sample in &samples {
        if sample.disk_hit {
            disk_hits += 1;
            disk_hit_ms.push(sample.total_ms);
            deliver_pixels += sample.deliver_pixels;
            continue;
        }
        read_ms.push(sample.read_ms);
        decode_ms.push(sample.decode_ms);
        transform_ms.push(sample.transform_ms);
        resize_ms.push(sample.resize_ms);
        total_ms.push(sample.total_ms);
        source_pixels += sample.source_pixels;
        deliver_pixels += sample.deliver_pixels;
    }
    let mut fields = vec![
        (
            "renders".to_string(),
            (samples.len() - disk_hits as usize) as f64,
        ),
        ("disk_hits".to_string(), f64::from(disk_hits)),
        (
            "source_mpixels".to_string(),
            perf::round2(source_pixels as f64 / 1e6),
        ),
        (
            "deliver_mpixels".to_string(),
            perf::round2(deliver_pixels as f64 / 1e6),
        ),
    ];
    for (prefix, latency) in [
        ("render_read", &read_ms),
        ("render_decode", &decode_ms),
        ("render_transform", &transform_ms),
        ("render_resize", &resize_ms),
        ("render_total", &total_ms),
        ("render_disk_hit", &disk_hit_ms),
    ] {
        fields.extend(perf::latency_fields(prefix, "ms", latency));
    }
    perf::emit("reader", "render", &fields);
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}
