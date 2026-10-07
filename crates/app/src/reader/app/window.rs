//! 窗口状态：全屏、工具栏 / 底栏显隐看门狗与鼠标活动（`docs/06` READ-14）。
//!
//! 子模块（`crates/app/src/reader/app.rs`）。规则见 `reader/toolbar.rs` 的状态机：
//! 窗口模式一直显示；全屏默认隐藏，`⌘⇧T` 唤出后空闲 2s 再收起；进出全屏都重置状态。
//! 看门狗直接问窗口尺寸 / 鼠标位置（不依赖控件回调），所以无头测试里也能工作。

use super::*;

pub(super) const FULLSCREEN_RESTORE_TIMEOUT_MS: u32 = 1200;

impl App {
    pub(super) fn mark_activity(self: &Rc<Self>) {
        // 自动滚动自己推进 `content-y` 也会走到这里（`auto_scroll_step` 标记）：
        // 那不算用户活动——既不该唤出工具栏，也不该重置隐藏倒计时，否则全屏下永远收不起来。
        if self.auto_scroll_step.get() {
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            note_activity(&self.inner, &ui);
        }
        // 放大镜（READ-20）：指针 / 页面一动，镜片里的切片就可能不在指针上了
        self.magnifier_follow_pointer();
        // 自动滚动（READ-21）：用户的滚轮/按键/指针活动立即暂停；
        if self.auto_scroll.get() {
            self.auto_scroll.set(false);
            tracing::info!("用户操作，自动滚动暂停");
            set_status_toast(&self.ui, crate::tr!("自动滚动已暂停"));
        }
    }

    /// 启动时按设置恢复上次的全屏状态（`display.fullscreenOnStart`，READ-14）。
    ///
    /// **必须在窗口真正映射出来之后请求**：`ui.show()` 只是把「显示」写进窗口属性，
    /// 原生窗口要到事件循环第一轮才创建、渲染器就绪后才 order-front；在那之前调
    /// `set_fullscreen`，AppKit 的 `toggleFullScreen` 对未映射的窗口是静默无效的，
    /// 而 Slint/winit 侧已经把「已请求」记成「已全屏」——于是看起来仍是窗口模式
    /// （用户 2026-09-30 反馈：上次全屏 + 平铺，打开下一部却是窗口）。
    ///
    /// 所以这里用一个短时看门狗分步执行：窗口尺寸从 preferred 变成工作区尺寸
    /// （说明原生窗口已经建好并应用了最大化）之后才请求全屏；最多等 2 秒。
    pub fn restore_fullscreen_on_start(self: &Rc<Self>) {
        if !self.settings.borrow().value().fullscreen_on_start {
            return;
        }
        if std::env::args().any(|argument| argument == "--windowed") {
            tracing::info!("--windowed：按调试约定跳过启动恢复全屏");
            return;
        }
        let this = Rc::clone(self);
        let initial = self.window_initial_size.get();
        let waited_ms = Rc::new(Cell::new(0u32));
        self._fullscreen_restore_watch.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(50),
            move || {
                let Some(ui) = this.ui.upgrade() else {
                    return;
                };
                let waited = waited_ms.get() + 50;
                waited_ms.set(waited);
                let logical = logical_window_size(&ui);
                // 「尺寸已经不是 show() 之前那个 preferred 尺寸」= 原生窗口已建好并应用了
                // 最大化（apply_work_area 在 show 之前调用）；等不到就按时限兜底。
                let mapped =
                    (logical.0 - initial.0).abs() > 8.0 || (logical.1 - initial.1).abs() > 8.0;
                if !mapped && waited < FULLSCREEN_RESTORE_TIMEOUT_MS {
                    return;
                }
                this._fullscreen_restore_watch.stop();
                this.apply_fullscreen_state(true);
                tracing::info!(
                    waited_ms = waited,
                    mapped,
                    width = logical.0,
                    height = logical.1,
                    "按设置恢复全屏"
                );
            },
        );
    }

    /// 全屏状态的唯一写入口：窗口状态、UI 镜像、工具栏可见性与设置落盘一次写完。
    pub(super) fn apply_fullscreen_state(self: &Rc<Self>, fullscreen: bool) {
        // 全屏 ⇄ 窗口切换会改变「页面区要不要让开 bar」，先重算 inset 并同步视口
        if let Some(ui) = self.ui.upgrade() {
            sync_viewport_from_window(&ui, &self.inner);
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if ui.window().is_fullscreen() != fullscreen {
            ui.window().set_fullscreen(fullscreen);
        }
        ui.set_fullscreen(fullscreen);
        // 进全屏：顶部工具栏与底部 bar 一律收掉（用户 2026-10-01 要求，全屏时不要这两个 bar）；
        // 回窗口模式：恢复显示。要看工具栏时按 ⌘⇧T / 菜单「显示/隐藏工具栏」，
        // 全屏下唤出的工具栏空闲 2s 后会由看门狗再次收起。
        if let Ok(mut slot) = self.inner.toolbar_watch.lock() {
            slot.visibility = slot.visibility.on_fullscreen_change(fullscreen);
            apply_toolbar_visibility(&ui, slot.visibility);
        }
        if fullscreen {
            set_status_toast(
                &self.ui,
                crate::tr!("全屏下不显示工具栏与底栏：右键菜单可退出全屏，⌘⇧T 临时唤出工具栏"),
            );
        }
        // 全屏状态落盘：下次启动按设置恢复（display.fullscreenOnStart）。
        let _ = self.update_setting(
            SettingKey::FullscreenOnStart,
            SettingValue::Flag(fullscreen),
        );
    }

    /// ⌃⌘F：进入 / 退出 macOS 原生全屏（READ-14）。
    pub(super) fn toggle_fullscreen(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let entering = !ui.window().is_fullscreen();
        self.apply_fullscreen_state(entering);
        self.mark_activity();
        tracing::info!(fullscreen = entering, "切换全屏");
    }

    /// 手动切换工具栏显隐（⌘⇧T 与页面区中间 20% 的单击共用）。
    ///
    /// 全屏下这是临时唤出（空闲 2s 后再由看门狗收起）；窗口模式下收起后不会再自动弹出
    /// （`docs/06` READ-14）。
    pub(super) fn toggle_toolbar_visibility(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let next = {
            let Ok(mut slot) = self.inner.toolbar_watch.lock() else {
                return;
            };
            let next = slot.visibility.on_manual_toggle();
            slot.visibility = next;
            next
        };
        apply_toolbar_visibility(&ui, next);
        tracing::debug!(show = next.is_visible(), "手动切换工具栏");
        self.mark_activity();
    }

    /// 全屏顶部 4px 热区被指针碰到（用户 2026-10-04）：临时唤出工具栏。
    ///
    /// 只处理「隐藏 → 显示」，并且只在全屏下生效：窗口模式工具栏本来就常显；
    /// 显示之后仍由看门狗在空闲 `IDLE_MS` 后自动收起（`note_activity` 从这里起算倒计时）。
    pub(super) fn reveal_toolbar_from_hot_zone(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if !ui.window().is_fullscreen() || ui.get_show_toolbar() {
            return;
        }
        let next = {
            let Ok(mut slot) = self.inner.toolbar_watch.lock() else {
                return;
            };
            let next = slot.visibility.on_hot_zone();
            slot.visibility = next;
            next
        };
        note_activity(&self.inner, &ui);
        apply_toolbar_visibility(&ui, next);
        tracing::debug!("顶部热区唤出工具栏");
    }

    /// 系统全屏（绿灯按钮 / 系统 Esc）的同步与落盘：Slint 的 winit 后端会把原生
    /// 全屏状态回写到 `Window::is_fullscreen`，这里把它收进应用状态并落盘，
    /// 这样「退出全屏后关掉阅读器，下次打开」不会又弹回全屏。
    pub(super) fn start_window_state_watch(self: &Rc<Self>) {
        let weak = self.ui.clone();
        let this = Rc::clone(self);
        self._window_state_watch.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(250),
            move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let fullscreen = ui.window().is_fullscreen();
                if ui.get_fullscreen() == fullscreen {
                    return;
                }
                tracing::info!(fullscreen, "全屏状态由系统改变，已同步并落盘");
                this.apply_fullscreen_state(fullscreen);
                this.mark_activity();
            },
        );
    }

    /// 工具栏自动隐藏看门狗（READ-14）：
    /// - **只有全屏**才自动收起（窗口模式一直显示），空闲 `toolbar::IDLE_MS` 后隐藏；
    /// - 自动收起后，鼠标移动 / 按键 / 滚动 / 点击都会唤回（见 `note_activity`）；
    /// - 同时把系统的全屏状态（绿灯按钮 / 系统 Esc）同步回 UI。
    pub(super) fn start_toolbar_watchdog(self: &Rc<Self>) {
        let inner = Arc::clone(&self.inner);
        let weak = self.ui.clone();
        let spawned = std::thread::Builder::new()
            .name("reader-toolbar-watch".to_string())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_millis(250));
                    let inner = Arc::clone(&inner);
                    let weak = weak.clone();
                    let sent = slint::invoke_from_event_loop(move || {
                        let Some(ui) = weak.upgrade() else {
                            return;
                        };
                        // 全屏状态的同步与落盘在 `start_window_state_watch`；这里只用它做自动隐藏判定。
                        let fullscreen = ui.window().is_fullscreen();
                        // 鼠标位置一变就算「有活动」：Slint 的指针事件会被正文里的 TouchArea 吃掉，
                        // 光靠 ui-activity 唤不出工具栏（用户 2026-09-29 反馈）。
                        let mouse_moved = {
                            let Ok(mut slot) = inner.toolbar_watch.lock() else {
                                return;
                            };
                            match mouse_location() {
                                Some(current) => {
                                    let previous = slot.last_mouse;
                                    let moved =
                                        crate::reader::toolbar::mouse_moved(previous, current);
                                    if previous.is_none() {
                                        tracing::debug!(
                                            x = current.0,
                                            y = current.1,
                                            "鼠标位置轮询已就绪"
                                        );
                                    }
                                    slot.last_mouse = Some(current);
                                    if moved {
                                        // 指针一动：本轮空闲结束，下次空闲到点可以再隐藏
                                        slot.cursor_hidden = false;
                                    }
                                    moved
                                }
                                None => false,
                            }
                        };
                        if mouse_moved {
                            let was_hidden = !ui.get_show_toolbar();
                            note_activity(&inner, &ui);
                            if was_hidden && ui.get_show_toolbar() {
                                tracing::debug!("鼠标移动唤出工具栏");
                            }
                        }
                        let idle = now_millis()
                            .saturating_sub(inner.last_activity_ms.load(Ordering::Relaxed));
                        let (previous, next) = {
                            let Ok(mut slot) = inner.toolbar_watch.lock() else {
                                return;
                            };
                            let previous = slot.visibility;
                            let next = previous.tick(fullscreen, idle);
                            slot.visibility = next;
                            (previous, next)
                        };
                        // 状态机是唯一真相：可见性只由它推导（Slint 属性重复写同一个值没有副作用）
                        apply_toolbar_visibility(&ui, next);
                        if previous != next {
                            tracing::debug!(idle, fullscreen, "工具栏自动隐藏");
                        }
                        // 全屏 + 空闲到点：隐藏鼠标指针（macOS 原生语义：下一次鼠标移动自动恢复）
                        let hide_cursor = {
                            let Ok(mut slot) = inner.toolbar_watch.lock() else {
                                return;
                            };
                            let hide = crate::reader::cursor::should_hide(
                                fullscreen,
                                idle,
                                slot.cursor_hidden,
                            );
                            if hide {
                                slot.cursor_hidden = true;
                            }
                            hide
                        };
                        if hide_cursor {
                            crate::reader::cursor::hide_until_mouse_moves();
                            tracing::debug!(idle, "全屏空闲：已隐藏鼠标指针");
                        }
                    });
                    if sent.is_err() {
                        break;
                    }
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "工具栏看门狗线程启动失败");
        }
    }

    pub(super) fn start_tile_size_watch(self: &Rc<Self>) {
        let weak = self.ui.clone();
        let inner = Arc::clone(&self.inner);
        let seen = Rc::new(RefCell::new((0.0f32, 0.0f32)));
        let seen_for_timer = Rc::clone(&seen);
        self._tile_size_watch.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(250),
            move || {
                let Some(ui) = weak.upgrade() else { return };
                if ui.get_mode_index()
                    != super::mode_index(comic_reader_core::layout::ViewMode::Tile)
                {
                    // 离开平铺模式：下次进来重新比一次
                    *seen_for_timer.borrow_mut() = (0.0, 0.0);
                    return;
                }
                let size = logical_window_size(&ui);
                {
                    let mut last = seen_for_timer.borrow_mut();
                    if (last.0 - size.0).abs() < 1.0 && (last.1 - size.1).abs() < 1.0 {
                        return;
                    }
                    *last = size;
                }
                // 同 `update_viewport` 的平铺分支：缓存键带视口尺寸，不清缓存。
                push_tile_screen(&ui, &inner);
            },
        );
    }
}
