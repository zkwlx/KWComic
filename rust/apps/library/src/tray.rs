//! 托盘图标与菜单（see `docs/05` LIB-35）。
//
// 数据来源：当前库的「继续阅读」查询与 `LibraryState`（扫描暂停标志、取消句柄）。
// 唯一写入方：本模块（托盘图标与菜单；退出时负责取消扫描）。
// 消费方：`lib.rs` 的窗口关闭事件、扫描命令与前端「暂停自动更新」开关。

use tauri::menu::{Menu, MenuBuilder, MenuEvent, MenuItemBuilder};
use tauri::tray::{TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use comic_library_core::{LibraryStore, SearchQuery, SortDirection, SortKey};

use crate::LibraryState;

/// 托盘菜单 id 前缀（「继续阅读」的每一项用 `continue-<index>`）。
const MENU_OPEN: &str = "tray-open";
const MENU_PAUSE: &str = "tray-pause";
const MENU_QUIT: &str = "tray-quit";
const CONTINUE_PREFIX: &str = "tray-continue-";
/// 托盘菜单里最多列几部「继续阅读」（docs/05 LIB-35：最近 5 部）。
pub const CONTINUE_LIMIT: u32 = 5;
/// 退出前等待扫描收尾的上限。
const QUIT_WAIT: std::time::Duration = std::time::Duration::from_millis(2_000);

/// 「继续阅读」菜单项文案：`系列 期号 — 文件名`（缺项自动省略）。
pub fn continue_reading_label(series: &str, number: &str, file_name: &str) -> String {
    let index = format!("{} {}", series.trim(), number.trim());
    let index = index.trim();
    if index.is_empty() {
        file_name.to_string()
    } else {
        format!("{index} — {file_name}")
    }
}

/// 建立托盘图标（失败时返回 false，调用方降级为「无托盘」：关闭窗口即退出）。
pub fn setup<R: Runtime>(app: &AppHandle<R>, state: &LibraryState) -> bool {
    let icon = app.default_window_icon().cloned();
    let mut builder = TrayIconBuilder::with_id("library-tray")
        .tooltip("Comic Library")
        // macOS 菜单栏用模板图标，自动适配深浅色
        .icon_as_template(true)
        .on_menu_event(on_menu_event)
        .on_tray_icon_event(|tray, event| {
            // 左键点击也顺手刷新一次「继续阅读」列表
            if matches!(event, TrayIconEvent::Click { .. }) {
                let app = tray.app_handle().clone();
                let state = app.state::<LibraryState>();
                refresh(&app, &state);
            }
        });
    if let Some(icon) = icon {
        builder = builder.icon(icon);
    }
    match builder.build(app) {
        Ok(tray) => {
            if let Some(menu) = build_menu(app, state) {
                if let Err(error) = tray.set_menu(Some(menu)) {
                    tracing::warn!(%error, "托盘菜单设置失败");
                }
            }
            tracing::info!("托盘图标已创建");
            true
        }
        Err(error) => {
            tracing::warn!(%error, "托盘不可用（无托盘宿主时降级为 Dock 模式）");
            false
        }
    }
}

/// 重建菜单（扫描/进度变化后调用，让「继续阅读」保持最新）。
pub fn refresh<R: Runtime>(app: &AppHandle<R>, state: &LibraryState) {
    let Some(tray) = app.tray_by_id("library-tray") else {
        return;
    };
    let Some(menu) = build_menu(app, state) else {
        return;
    };
    if let Err(error) = tray.set_menu(Some(menu)) {
        tracing::warn!(%error, "托盘菜单刷新失败");
    }
}

/// 当前库的「继续阅读」前 N 部（没有库/查询失败时返回空表）。
fn continue_reading_rows<R: Runtime>(app: &AppHandle<R>, limit: u32) -> Vec<(String, String)> {
    let Some(store) = current_store(app) else {
        return Vec::new();
    };
    let rows = match store.search(&SearchQuery {
        filter: comic_library_core::LibraryFilter::InProgress,
        sort: SortKey::LastOpened,
        direction: SortDirection::Desc,
        limit,
        ..SearchQuery::default()
    }) {
        Ok(rows) => rows,
        Err(error) => {
            tracing::warn!(%error, "托盘菜单读取继续阅读失败");
            return Vec::new();
        }
    };
    rows.into_iter()
        .map(|row| {
            (
                row.path.clone(),
                continue_reading_label(&row.series, &row.number, &row.file_name),
            )
        })
        .collect()
}

fn current_store<R: Runtime>(app: &AppHandle<R>) -> Option<std::sync::Arc<LibraryStore>> {
    let state = app.state::<LibraryState>();
    state.current.lock().ok()?.clone()
}

fn build_menu<R: Runtime>(app: &AppHandle<R>, state: &LibraryState) -> Option<Menu<R>> {
    let mut builder = MenuBuilder::new(app)
        .item(
            &MenuItemBuilder::with_id(MENU_OPEN, "打开书库")
                .build(app)
                .ok()?,
        )
        .separator();
    let rows = continue_reading_rows(app, CONTINUE_LIMIT);
    if rows.is_empty() {
        builder = builder
            .item(
                &MenuItemBuilder::with_id("tray-continue-empty", "（没有在读的漫画）")
                    .enabled(false)
                    .build(app)
                    .ok()?,
            )
            .separator();
    } else {
        for (index, (_path, label)) in rows.iter().enumerate() {
            builder = builder.item(
                &MenuItemBuilder::with_id(format!("{CONTINUE_PREFIX}{index}"), label)
                    .build(app)
                    .ok()?,
            );
        }
        builder = builder.separator();
    }
    let paused = state.scan_paused.load(std::sync::atomic::Ordering::SeqCst);
    builder = builder
        .item(
            &MenuItemBuilder::with_id(
                MENU_PAUSE,
                if paused {
                    "恢复自动更新"
                } else {
                    "暂停自动更新"
                },
            )
            .build(app)
            .ok()?,
        )
        .separator()
        // 自定义「退出」项：退出前要安全中止扫描，所以不用系统的 quit 项
        .item(
            &MenuItemBuilder::with_id(MENU_QUIT, "退出")
                .build(app)
                .ok()?,
        );
    builder.build().ok()
}

fn on_menu_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    let id = event.id().as_ref().to_string();
    let state = app.state::<LibraryState>();
    match id.as_str() {
        MENU_OPEN => show_main_window(app),
        MENU_PAUSE => {
            let next = !state.scan_paused.load(std::sync::atomic::Ordering::SeqCst);
            state
                .scan_paused
                .store(next, std::sync::atomic::Ordering::SeqCst);
            let _ = app.emit("library-scan-paused", next);
            tracing::info!(paused = next, "自动更新暂停状态已切换（托盘）");
            refresh(app, &state);
        }
        MENU_QUIT => request_quit(app),
        other if other.starts_with(CONTINUE_PREFIX) => {
            let index: usize = other
                .trim_start_matches(CONTINUE_PREFIX)
                .parse()
                .unwrap_or(usize::MAX);
            let rows = continue_reading_rows(app, CONTINUE_LIMIT);
            if let Some((path, _label)) = rows.get(index) {
                crate::open_path_in_reader(app, path);
            }
        }
        _ => {}
    }
}

/// 显示主窗口（托盘「打开书库」）。
pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// 退出：先安全中止扫描（最多等 2 s），再退出进程（锁文件由 Drop 释放）。
pub fn request_quit<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<LibraryState>();
    let cancel = state
        .scan_cancel
        .lock()
        .ok()
        .and_then(|guard| guard.clone());
    if let Some(flag) = cancel {
        tracing::info!("退出前取消正在进行的扫描");
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
        let deadline = std::time::Instant::now() + QUIT_WAIT;
        while std::time::Instant::now() < deadline {
            let running = state
                .scan_cancel
                .lock()
                .map(|guard| guard.is_some())
                .unwrap_or(false);
            if !running {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        tracing::info!("退出前已等待扫描收尾");
    }
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continue_reading_label_uses_series_number_and_file_name() {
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
}
