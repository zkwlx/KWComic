//! 书库系统托盘（docs/05 LIB-35 / docs/12 GAP-P2-1）：打开书库 / 继续阅读 / 自动更新 / 退出。
//!
//! 数据来源：当前库的「在读 + 最近打开」前 5 部（core 的 `SearchQuery`）与 `Inner.auto_scan_paused`。
//! 消费方：`ui/tray.slint` 的原生菜单；唯一写入方：本模块（托盘组件属性 + 退出时取消扫描）。
//!
//! 线程规则：Slint 组件不是 Send，托盘实例放在 UI 线程的 thread-local 里；
//! 「继续阅读」的 SQLite 查询在后台线程做，结果经 `invoke_from_event_loop` 回投。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(unused_imports)]
use super::actions::*;
#[allow(unused_imports)]
use super::refresh::*;
#[allow(unused_imports)]
use super::scan::*;
#[allow(unused_imports)]
use super::sidebar::*;
#[allow(unused_imports)]
use super::status::*;
use super::*;

use slint::{ModelRc, SharedPixelBuffer, VecModel};

use crate::LibraryTray;
use crate::TrayComicItem;

impl App {
    /// 启动时不显示主窗口（`tray.startHidden`；托盘建不起来时仍会显示窗口，避免找不到界面）。
    pub(crate) fn start_hidden(self: &Rc<Self>) -> bool {
        self.settings.borrow().value().start_hidden
    }

    /// 关闭窗口只隐藏到托盘（`tray.closeToTray`）。
    pub(crate) fn close_to_tray(self: &Rc<Self>) -> bool {
        self.settings.borrow().value().close_to_tray
    }

    /// 设置面板「后台与托盘」的两个开关（0 = closeToTray，1 = startHidden；
    /// 写入 `settings.json`，键见 docs/03 第 7 节）。
    pub(super) fn set_tray_setting(self: &Rc<Self>, kind: i32, enabled: bool) {
        let key = if kind == 0 {
            SettingKey::CloseToTray
        } else {
            SettingKey::StartHidden
        };
        let (label, ok_message) = if kind == 0 {
            ("关闭窗口行为", "关闭窗口已改为「隐藏到托盘」")
        } else {
            ("启动显示行为", "启动隐藏已保存（下次启动生效）")
        };
        match self
            .settings
            .borrow_mut()
            .set(key, SettingValue::Flag(enabled))
        {
            Ok(()) => {
                tracing::info!(?key, enabled, "托盘设置已保存");
                self.sync_tray_settings();
                set_toast(
                    &self.ui,
                    if enabled {
                        ok_message.to_string()
                    } else {
                        crate::tr!("{}已恢复默认", label,)
                    },
                );
            }
            Err(error) => set_toast(&self.ui, crate::tr!("设置未保存：{}", error)),
        }
    }

    /// 把「后台与托盘」两个开关同步到界面（`apply_settings` 只在启动时调用）。
    fn sync_tray_settings(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let value = self.settings.borrow().value().clone();
        ui.set_tray_settings(crate::TraySettings {
            close_to_tray: value.close_to_tray,
            start_hidden: value.start_hidden,
        });
    }
}

thread_local! {
    /// 托盘组件实例（`slint::ComponentHandle` 不是 Send，只能留在创建它的 UI 线程）。
    static TRAY: RefCell<Option<LibraryTray>> = const { RefCell::new(None) };
}

/// 托盘图标边长（像素）：macOS 状态栏按 18pt 显示，36px = Retina 2×。
const TRAY_ICON_PX: u32 = 36;
/// 「继续阅读」最多列几项（docs/05 LIB-35：最近 5 部）。
const CONTINUE_LIMIT: u32 = 5;
/// 退出前等待扫描收尾的上限（2s，给扫描线程收尾）。
const QUIT_WAIT: std::time::Duration = std::time::Duration::from_millis(2_000);

/// 「继续阅读」菜单项文案：`系列 期号 — 文件名`（缺项自动省略，见 docs/05 LIB-35）。
pub(super) fn continue_reading_label(series: &str, number: &str, file_name: &str) -> String {
    let index = format!("{} {}", series.trim(), number.trim());
    let index = index.trim();
    if index.is_empty() {
        file_name.to_string()
    } else {
        format!("{index} — {file_name}")
    }
}

/// 托盘图标：圆角方块（应用主色）+ 白色对开书页。
///
/// Slint 1.18 的托盘不做 macOS 模板图（没有 `icon_as_template`），所以用「深色底 + 白字」的
/// 彩色徽标，深浅色菜单栏下都能看清（纯白/纯黑图标在另一种外观下会消失）。
pub(super) fn tray_icon_image(size: u32) -> slint::Image {
    let size = size.max(16);
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    let radius = (size as f32 / 5.0).round() as i32;
    let inset = (size as f32 / 12.0).round() as i32;
    let badge = [47u8, 111, 235, 255];
    for y in 0..size as i32 {
        for x in 0..size as i32 {
            if !inside_rounded(x, y, inset, size as i32 - inset - 1, radius) {
                continue;
            }
            let offset = ((y as u32 * size + x as u32) * 4) as usize;
            pixels[offset..offset + 4].copy_from_slice(&badge);
        }
    }

    // 书页：中间留一条书脊缝，两侧各一页白纸
    let page_top = (size as f32 * 0.28).round() as i32;
    let page_bottom = (size as f32 * 0.72).round() as i32;
    let margin = (size as f32 * 0.22).round() as i32;
    let spine = (size as f32 * 0.06).round().max(1.0) as i32;
    for y in page_top..=page_bottom {
        for x in margin..(size as i32 - margin) {
            let distance_to_center = (x - size as i32 / 2).abs();
            if distance_to_center <= spine / 2 {
                continue;
            }
            let offset = ((y as u32 * size + x as u32) * 4) as usize;
            pixels[offset..offset + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }

    slint::Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&pixels, size, size))
}

/// 圆角矩形命中测试（托盘图标很小，不需要抗锯齿）。
fn inside_rounded(x: i32, y: i32, left: i32, right: i32, radius: i32) -> bool {
    if x < left || x > right || y < left || y > right {
        return false;
    }
    let corner_x = if x < left + radius {
        left + radius - x
    } else if x > right - radius {
        x - (right - radius)
    } else {
        0
    };
    let corner_y = if y < left + radius {
        left + radius - y
    } else if y > right - radius {
        y - (right - radius)
    } else {
        0
    };
    corner_x * corner_x + corner_y * corner_y <= radius * radius
}

/// 建立托盘：设置图标与回调，并把实例存进 UI 线程的 thread-local。
///
/// 返回 `false` 表示组件创建失败（正常路径不会发生；无托盘宿主由 Slint 内部降级，
/// 表现为「没有图标 + 事件循环不被托盘保活」，关闭窗口即退出）。
pub(crate) fn setup(app: &Rc<App>) -> bool {
    let tray = match LibraryTray::new() {
        Ok(tray) => tray,
        Err(error) => {
            tracing::warn!(%error, "托盘组件创建失败，按无托盘模式运行");
            return false;
        }
    };
    tray.set_tray_icon(tray_icon_image(TRAY_ICON_PX));
    tray.set_auto_update_enabled(!app.inner.auto_scan_paused.load(Ordering::SeqCst));
    tray.set_has_library(
        app.inner
            .library
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(false),
    );
    tray.set_continue_items(ModelRc::new(VecModel::from(Vec::<TrayComicItem>::new())));

    let this = Rc::clone(app);
    tray.on_open_library(move || show_main_window(&this));

    let this = Rc::clone(app);
    tray.on_continue_reading(move |comic_id| this.open_comic(comic_id));

    let this = Rc::clone(app);
    tray.on_toggle_auto_update(move |enabled| this.set_auto_update(enabled));

    let this = Rc::clone(app);
    tray.on_quit_requested(move || request_quit(&this));

    TRAY.with(|slot| match slot.try_borrow_mut() {
        Ok(mut slot) => {
            *slot = Some(tray);
            tracing::debug!("托盘：组件已登记到 UI 线程");
        }
        Err(error) => {
            tracing::warn!(%error, "托盘：登记组件失败（thread-local 被占用）")
        }
    });
    tracing::info!("系统托盘已创建");
    true
}

/// 显示并聚焦主窗口（托盘「打开书库」；窗口可能被 closeToTray 隐藏或最小化过）。
fn show_main_window(app: &Rc<App>) {
    let Some(ui) = app.ui.upgrade() else {
        return;
    };
    if ui.window().is_minimized() {
        ui.window().set_minimized(false);
    }
    if !ui.window().is_visible()
        && let Err(error) = ui.show()
    {
        tracing::warn!(%error, "托盘：显示窗口失败");
        return;
    }
    tracing::info!("托盘：已显示书库窗口");
}

/// 托盘「退出」：先给扫描置取消标志并最多等 2s，再退出事件循环。
fn request_quit(app: &Rc<App>) {
    let cancelled = app
        .inner
        .scan_cancel
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().map(Arc::clone));
    if let Some(flag) = cancelled {
        flag.store(true, Ordering::SeqCst);
        tracing::info!("托盘退出：已请求取消正在进行的扫描");
        let deadline = std::time::Instant::now() + QUIT_WAIT;
        loop {
            let scanning = app
                .inner
                .scan_cancel
                .lock()
                .map(|slot| slot.is_some())
                .unwrap_or(false);
            if !scanning || std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    tracing::info!("托盘退出：结束事件循环");
    if let Err(error) = slint::quit_event_loop() {
        tracing::warn!(%error, "退出事件循环失败");
    }
}

/// 刷新「继续阅读」（库打开 / 扫描结束 / 阅读器进度同步后调用）。
pub(super) fn refresh(inner: &Arc<Inner>) {
    let Some(store) = inner.store() else {
        tracing::debug!("托盘：还没有打开的库，清空「继续阅读」");
        set_items(Vec::new(), false);
        return;
    };
    let queried_store = Arc::clone(&store);
    let inner = Arc::clone(inner);
    std::thread::spawn(move || {
        let query = SearchQuery {
            filter: LibraryFilter::InProgress,
            sort: SortKey::LastOpened,
            direction: SortDirection::Desc,
            limit: CONTINUE_LIMIT,
            ..SearchQuery::default()
        };
        let rows = match store.search(&query) {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(%error, "托盘：读取「继续阅读」失败");
                return;
            }
        };
        let items: Vec<(i32, String)> = rows
            .iter()
            .map(|row| {
                (
                    row.id as i32,
                    continue_reading_label(&row.series, &row.number, &row.file_name),
                )
            })
            .collect();
        tracing::debug!(count = items.len(), "托盘：查到「继续阅读」候选");
        let has_library = true;
        let result = slint::invoke_from_event_loop(move || {
            tracing::debug!("托盘：回投刷新到 UI 线程");
            // 换库 / 关库后旧查询的结果作废：只认「查询用的那个 store 仍是当前 store」
            let is_current = inner
                .store()
                .map(|current| Arc::ptr_eq(&current, &queried_store))
                .unwrap_or(false);
            if !is_current {
                tracing::debug!("托盘：库已切换，丢弃过期的「继续阅读」结果");
                return;
            }
            set_items(items, has_library);
        });
        if let Err(error) = result {
            tracing::warn!(%error, "托盘：回投刷新失败");
        }
    });
}

fn set_items(items: Vec<(i32, String)>, has_library: bool) {
    TRAY.with(|slot| {
        let Ok(slot) = slot.try_borrow() else {
            tracing::warn!("托盘：刷新被跳过（thread-local 被占用）");
            return;
        };
        let Some(tray) = slot.as_ref() else {
            tracing::warn!("托盘：刷新被跳过（还没有托盘实例）");
            return;
        };
        let model: Vec<TrayComicItem> = items
            .into_iter()
            .map(|(id, title)| TrayComicItem {
                id,
                title: SharedString::from(title),
            })
            .collect();
        tracing::info!(count = model.len(), has_library, "托盘「继续阅读」已刷新");
        tray.set_continue_items(ModelRc::new(VecModel::from(model)));
        tray.set_has_library(has_library);
    });
}

/// 与菜单「文件 → 自动更新」同步勾选态。
pub(super) fn set_auto_update(enabled: bool) {
    TRAY.with(|slot| {
        let Ok(slot) = slot.try_borrow() else {
            return;
        };
        if let Some(tray) = slot.as_ref() {
            tray.set_auto_update_enabled(enabled);
        }
    });
}

/// 「后台与托盘」两个开关的接线。
pub(super) fn wire_tray(ui: &AppWindow, app: &Rc<App>) {
    let this = Rc::clone(app);
    ui.on_set_tray_setting(move |kind, enabled| {
        this.set_tray_setting(kind, enabled);
    });
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{continue_reading_label, inside_rounded, tray_icon_image};

    #[test]
    fn continue_reading_label_omits_missing_parts() {
        assert_eq!(
            continue_reading_label("星落", "7", "Starfall 007.cbz"),
            "星落 7 — Starfall 007.cbz"
        );
        assert_eq!(
            continue_reading_label("", "", "only-name.cbz"),
            "only-name.cbz"
        );
        assert_eq!(continue_reading_label("  ", " 3 ", "x.cbz"), "3 — x.cbz");
    }

    #[test]
    fn rounded_badge_covers_center_but_not_corners() {
        // 36px 图标：圆心（18,18）在，左上角（0,0）不在
        assert!(inside_rounded(18, 18, 3, 32, 7));
        assert!(!inside_rounded(0, 0, 3, 32, 7));
    }

    #[test]
    fn tray_icon_is_opaque_badge_with_white_pages() {
        let image = tray_icon_image(36);
        let buffer = image.to_rgba8().expect("RGBA");
        assert_eq!((buffer.width(), buffer.height()), (36, 36));
        let pixels = buffer.as_bytes();
        let center = ((18 * 36 + 12) * 4) as usize;
        assert_eq!(&pixels[center..center + 4], &[255, 255, 255, 255]);
        let corner = 0usize;
        assert_eq!(&pixels[corner..corner + 4], &[0, 0, 0, 0]);
    }
}
