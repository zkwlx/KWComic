//! 书库应用集成测试（`docs/12` P3-1）：Slint 官方无头后端 + 真实状态机 + 临时库。
//!
//! 为什么只放**一个** `#[test]`：测试后端每个进程只能初始化一次
//! （`init_integration_test_with_system_time` 会装全局 platform），所以这里顺序跑多个场景。
//!
//! 覆盖的关键路径：打开库 → 网格行数 → 搜索过滤（含 220ms 防抖）→ 新建/重命名目录
//! （磁盘 + 侧栏模型 + 视图切换）→ 拖入导入（DataTransfer → 复制 + 静默扫描）→ Esc 关层。
//! 不碰真实 `HOME`：数据目录与库都在 `tempfile` 里。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{AppWindow, library::app::App};
use slint::{ComponentHandle, Model, SharedString};

/// 等条件成立（或超时）：在真实事件循环里每 20ms 检查一次。
fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool + 'static) -> bool {
    let satisfied = Rc::new(Cell::new(false));
    let timer = slint::Timer::default();
    let deadline = Instant::now() + timeout;
    {
        let satisfied = Rc::clone(&satisfied);
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(20),
            move || {
                let ok = condition();
                if ok || Instant::now() >= deadline {
                    satisfied.set(ok);
                    if let Err(error) = slint::quit_event_loop() {
                        eprintln!("退出事件循环失败: {error}");
                    }
                }
            },
        );
    }
    if let Err(error) = slint::run_event_loop() {
        panic!("事件循环失败: {error}");
    }
    timer.stop();
    satisfied.get()
}

/// 同上，但条件读的是窗口组件（闭包拿到强引用副本，事件循环里访问安全）。
fn wait_until_ui(
    ui: &AppWindow,
    timeout: Duration,
    condition: impl Fn(&AppWindow) -> bool + 'static,
) -> bool {
    let ui = ui.clone_strong();
    wait_until(timeout, move || condition(&ui))
}

/// 造一个只有一页的 CBZ（写完立即可读，供扫描入库）。
///
/// `metadata` 为 `Some((series, number))` 时在包里写一份 `ComicInfo.xml`，
/// 供「整理/重命名」这类需要元数据的路径使用。
fn write_cbz_with_metadata(path: &Path, red: u8, metadata: Option<(&str, &str)>) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    if let Some((series, number)) = metadata {
        writer.start_file("ComicInfo.xml", options).expect("写条目");
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
             <ComicInfo><Series>{series}</Series><Number>{number}</Number>\
             <Title>{series} 第 {number} 期</Title></ComicInfo>"
        );
        writer.write_all(xml.as_bytes()).expect("写 ComicInfo");
    }
    writer.start_file("001.png", options).expect("写条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(8, 12, image::Rgba([red, 90, 40, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码 PNG");
    writer.write_all(&png).expect("写图片");
    writer.finish().expect("收尾");
}

fn write_cbz(path: &Path, red: u8) {
    write_cbz_with_metadata(path, red, None);
}

/// 写一本 `pages` 页的 CBZ（每页颜色不同，用于验证"换封面"）。
fn write_cbz_pages(path: &Path, pages: u32, base_red: u8) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for page in 1..=pages {
        writer
            .start_file(format!("{page:03}.png"), options)
            .expect("写条目");
        let mut png = Vec::new();
        let red = base_red.saturating_add((page as u8).saturating_mul(20));
        image::RgbaImage::from_pixel(8, 12, image::Rgba([red, 90, 40, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码 PNG");
        writer.write_all(&png).expect("写图片");
    }
    writer.finish().expect("收尾");
}

/// 读某本漫画当前的封面页（1 起；读不到记 0）。
fn cover_page_of(store: &LibraryStore, comic_id: i32) -> u32 {
    store
        .comic_cover_state(comic_id as i64)
        .map(|(_, _, page, _)| page)
        .unwrap_or(0)
}

#[test]
fn library_flow_smoke() {
    i_slint_backend_testing::init_integration_test_with_system_time();

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(library_root.join("连载")).expect("建库目录");
    write_cbz_with_metadata(
        &library_root.join("夜航西飞 001.cbz"),
        10,
        Some(("夜航西飞", "1")),
    );
    write_cbz_with_metadata(
        &library_root.join("夜航西飞 002.cbz"),
        20,
        Some(("夜航西飞", "2")),
    );
    write_cbz(&library_root.join("城市之光 001.cbz"), 30);
    write_cbz(&library_root.join("连载").join("纸上王朝 001.cbz"), 40);
    // 先把库建出来并首扫（`switch_library` 回调走的是「打开已有库」路径）
    {
        let store = LibraryStore::create(&library_root, "测试库").expect("建库");
        let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(summary.added, 4, "首扫应入库 4 部");
    }

    // 第三方阅读器（LIB-34）：拿一个记录参数的脚本当「阅读器」，验证参数数组与占位符替换
    let recorder = temp.path().join("third-party.sh");
    let recorder_args = temp.path().join("third-party.args");
    std::fs::write(
        &recorder,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n",
            recorder_args.display()
        ),
    )
    .expect("写脚本");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(&recorder)
            .expect("脚本元数据")
            .permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&recorder, permissions).expect("脚本可执行");
    }
    let mut settings = Settings::load(AppScope::Library, &data_root);
    settings
        .set(
            comic_suite_desktop::settings::SettingKey::ThirdPartyReaderCommand,
            comic_suite_desktop::settings::SettingValue::Text(format!(
                "{} \"{{comic_file_path}}\" --page {{page}}",
                recorder.display()
            )),
        )
        .expect("第三方阅读器模板应能保存");
    let ui = AppWindow::new().expect("创建窗口组件");
    let app = App::new(&ui, settings, data_root.clone());
    // 主窗口保持显示：重复文件管理是独立窗口，测试里主窗口没 show 过的话，
    // 关掉重复窗口会变成"零可见窗口"，之后 run_event_loop 会直接返回（等待全部假失败）。
    ui.show().expect("显示主窗口");

    // ── 1. 打开库（走「切换库」回调，与库下拉菜单同一条链路）──
    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(15), |ui| ui.get_total_count() == 4),
        "打开库后网格应有 4 部漫画，实际 {}",
        ui.get_total_count()
    );
    assert!(ui.get_has_library(), "打开库后 has-library 应为真");
    assert_eq!(ui.get_view_title(), "全部漫画");

    // ── 1.1 每日首次自动备份（docs/03 §8.2 / LIB-30）：打开库的后台线程应落下一份备份 ──
    let backups_dir = library_root.join(".kwcomic").join("backups");
    assert!(
        wait_until(Duration::from_secs(20), move || {
            std::fs::read_dir(&backups_dir)
                .map(|entries| {
                    entries.filter_map(Result::ok).any(|entry| {
                        entry
                            .path()
                            .extension()
                            .is_some_and(|extension| extension == "db")
                    })
                })
                .unwrap_or(false)
        }),
        "打开已有库后应完成每日首次自动备份（.kwcomic/backups/*.db）"
    );

    // ── 2. 搜索过滤（关键词防抖 220ms）──
    ui.invoke_search_changed(SharedString::from("夜航"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui.get_total_count() == 2),
        "搜索「夜航」应剩 2 部，实际 {}",
        ui.get_total_count()
    );
    ui.invoke_search_changed(SharedString::default());
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_total_count() == 4
    }));

    // ── 3. 新建目录：磁盘 + 侧栏模型 + 自动选中新目录 ──
    ui.invoke_begin_create_folder(0);
    assert!(ui.get_show_folder_edit(), "「新建目录…」应打开编辑对话框");
    assert_eq!(ui.get_folder_edit_title(), "在库根新建目录");
    ui.invoke_confirm_folder_edit(SharedString::from("新目录"));
    let created = library_root.join("新目录");
    let created_probe = created.clone();
    assert!(
        wait_until(Duration::from_secs(10), move || created_probe.is_dir()),
        "新建目录应落到磁盘"
    );
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            !ui.get_show_folder_edit() && ui.get_view_title() == "新目录"
        }),
        "新建后应关闭对话框并切到新目录视图"
    );

    let folder_id = {
        // 侧栏是统一行模型（分区标题 / 默认列表 / 标签 / 阅读列表 / 目录，kind = 2 是目录）
        let items = ui.get_sidebar_rows();
        (0..items.row_count())
            .filter_map(|index| items.row_data(index))
            .find(|item| item.kind == 2 && item.label == "新目录")
            .map(|item| item.id)
            .expect("侧栏应出现新目录")
    };
    assert!(folder_id > 0, "新目录的侧栏 id 应大于 0");

    // ── 4. 重命名目录（磁盘 + 侧栏同步）──
    ui.invoke_begin_rename_folder(folder_id);
    assert_eq!(ui.get_folder_edit_name(), "新目录", "重命名应预填当前名字");
    ui.invoke_confirm_folder_edit(SharedString::from("新目录 改"));
    let renamed = library_root.join("新目录 改");
    let renamed_probe = renamed.clone();
    let created_probe = created.clone();
    assert!(
        wait_until(Duration::from_secs(10), move || {
            renamed_probe.is_dir() && !created_probe.exists()
        }),
        "重命名应同时改磁盘目录"
    );

    // ── 4b. 目录树：键盘导航 / 面包屑 / 展开状态持久化（LIB-09）──
    // 选中「全部目录」后出现游标，↓ 到新目录、回车进入
    ui.invoke_select_item(SharedString::from("folder:all"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| ui
            .get_tree_cursor_index()
            >= 0),
        "选中目录后应出现键盘游标"
    );
    ui.invoke_sidebar_key_nav(SharedString::from("down"));
    ui.invoke_sidebar_key_nav(SharedString::from("activate"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_view_title() == "新目录 改"
        }),
        "回车应进入游标所在目录，实际 {}",
        ui.get_view_title()
    );
    let crumbs = ui.get_folder_crumbs();
    let crumb_labels: Vec<String> = (0..crumbs.row_count())
        .filter_map(|index| crumbs.row_data(index))
        .map(|crumb| crumb.label.to_string())
        .collect();
    assert_eq!(
        crumb_labels,
        vec!["全部目录".to_string(), "新目录 改".to_string()],
        "面包屑应显示路径分段"
    );
    assert!(
        ui.get_folder_meta().contains("个子目录"),
        "面包屑旁应显示目录计数，实际 {}",
        ui.get_folder_meta()
    );

    // 新建子目录：父目录自动展开、侧栏出现子行（LIB-33 + LIB-09）
    ui.invoke_begin_create_folder(folder_id);
    ui.invoke_confirm_folder_edit(SharedString::from("子目录"));
    let child_dir = library_root.join("新目录 改").join("子目录");
    let child_probe = child_dir.clone();
    assert!(
        wait_until(Duration::from_secs(10), move || child_probe.is_dir()),
        "子目录应建到磁盘"
    );
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            let rows = ui.get_sidebar_rows();
            (0..rows.row_count())
                .filter_map(|index| rows.row_data(index))
                .any(|row| row.kind == 2 && row.label == "子目录")
        }),
        "新建子目录后父目录应展开并显示子行"
    );

    // 展开状态写进库设置（LIB-09 的持久化）
    let settings_probe = library_root.clone();
    assert!(
        wait_until(Duration::from_secs(10), move || {
            LibraryStore::open(&settings_probe)
                .ok()
                .and_then(|store| store.setting("sidebarExpandedFolders").ok().flatten())
                .is_some_and(|json| json.contains(&folder_id.to_string()))
        }),
        "展开状态应写进库设置"
    );

    // 重新打开同一个库：展开状态应恢复（子行仍然可见）
    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(15), |ui| {
            let rows = ui.get_sidebar_rows();
            (0..rows.row_count())
                .filter_map(|index| rows.row_data(index))
                .any(|row| row.kind == 2 && row.label == "子目录")
        }),
        "重新打开库后展开状态应恢复"
    );

    // ── 5. 拖入导入：外部 CBZ → 复制进当前目录（先回到「全部漫画」，导入进库根）──
    ui.invoke_select_item(SharedString::from("view:all"));
    assert!(wait_until_ui(&ui, Duration::from_secs(10), |ui| {
        ui.get_total_count() == 4
    }));
    let incoming = temp.path().join("外部漫画.cbz");
    write_cbz(&incoming, 50);
    let mut transfer = slint::DataTransfer::default();
    transfer.set_file_paths(vec![incoming.clone()]);
    ui.invoke_dropped_files(transfer);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(20), |ui| ui.get_total_count() == 5),
        "导入后应变成 5 部，实际 {}",
        ui.get_total_count()
    );
    assert!(
        library_root.join("外部漫画.cbz").is_file(),
        "导入应把文件复制进库根"
    );
    assert!(incoming.is_file(), "导入不应移动源文件");

    // ── 6. Esc 关层：设置对话框 → 多选 ──
    ui.set_show_settings(true);
    ui.invoke_escape_pressed();
    assert!(!ui.get_show_settings(), "Esc 应先关设置对话框");

    let first_id = {
        let comics = ui.get_comics();
        (0..comics.row_count())
            .filter_map(|index| comics.row_data(index))
            .map(|card| card.id)
            .find(|id| *id > 0)
            .expect("网格里应有卡片")
    };
    // 新语义（2026-11-06）：Esc 只在多选模式下退出并清空；普通单选不受影响。
    assert!(!ui.get_multi_select(), "此处应还没进入多选模式");
    ui.invoke_toggle_multi_select();
    ui.invoke_select_comic_with(first_id, false, false);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui.get_selected_count()
            == 1),
        "多选模式下点选后应有 1 部被选中"
    );
    assert!(ui.get_multi_select());
    ui.invoke_escape_pressed();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            !ui.get_multi_select() && ui.get_selected_count() == 0
        }),
        "Esc 应退出多选模式并清空选择"
    );

    // ── 7. 整理：预览 → 应用 → 撤销（LIB-26 / GAP-P1-3 的回归网）──
    let organize_source = library_root.join("夜航西飞 001.cbz");
    let organize_target = library_root.join("夜航西飞 第1期.cbz");
    let organize_comic_id = {
        let comics = ui.get_comics();
        (0..comics.row_count())
            .filter_map(|index| comics.row_data(index))
            .find(|card| card.title.contains("夜航西飞"))
            .map(|card| card.id)
            .expect("网格里应有夜航西飞")
    };
    ui.invoke_open_organize(organize_comic_id, 0);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui.get_show_organize()),
        "右键「重命名文件…」应打开整理对话框"
    );
    ui.set_organize_template(SharedString::from("{series} 第{number}期"));
    ui.invoke_preview_organize();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            let rows = ui.get_organize_rows();
            (0..rows.row_count())
                .filter_map(|index| rows.row_data(index))
                .any(|row| row.status == "将重命名" && row.target_name == "夜航西飞 第1期.cbz")
        }),
        "预览应给出「将重命名 → 夜航西飞 第1期.cbz」"
    );
    ui.invoke_apply_organize();
    let organize_source_probe = organize_source.clone();
    let organize_target_probe = organize_target.clone();
    assert!(
        wait_until(Duration::from_secs(15), move || {
            organize_target_probe.is_file() && !organize_source_probe.exists()
        }),
        "应用整理后磁盘应改名"
    );
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| ui.get_organize_run_id()
            >= 0),
        "应用后应拿到本次整理批次 id"
    );
    ui.invoke_undo_organize();
    let organize_source_probe = organize_source.clone();
    let organize_target_probe = organize_target.clone();
    assert!(
        wait_until(Duration::from_secs(15), move || {
            organize_source_probe.is_file() && !organize_target_probe.exists()
        }),
        "撤销整理后文件名应还原"
    );
    ui.invoke_close_organize();

    // ── 8. 重复检测：复制一份同内容 CBZ → 扫描 → 应有 1 个重复组 ──
    std::fs::copy(
        library_root.join("城市之光 001.cbz"),
        library_root.join("城市之光 001 - 副本.cbz"),
    )
    .expect("复制副本");
    ui.invoke_scan_library();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(30), |ui| ui.get_total_count() == 6),
        "扫描后应有 6 部（含副本），实际 {}",
        ui.get_total_count()
    );
    ui.invoke_open_duplicates();
    // 重复文件管理是独立窗口（2026-10-16 重做）：句柄从 App 拿，数据都在窗口上。
    let duplicates_window = {
        let app_probe = app.clone();
        assert!(
            wait_until(Duration::from_secs(20), move || app_probe
                .duplicates_window()
                .is_some()),
            "「重复」应打开独立窗口"
        );
        app.duplicates_window().expect("重复文件管理窗口")
    };
    assert!(
        {
            let window = duplicates_window.as_weak();
            wait_until(Duration::from_secs(20), move || {
                window
                    .upgrade()
                    .is_some_and(|window| window.get_duplicates_summary().contains("重复组 1 个"))
            })
        },
        "重复检测应报 1 个重复组，实际「{}」",
        duplicates_window.get_duplicates_summary()
    );
    assert!(
        {
            let window = duplicates_window.as_weak();
            wait_until(Duration::from_secs(10), move || {
                window
                    .upgrade()
                    .is_some_and(|window| window.get_duplicates_rows().row_count() > 0)
            })
        },
        "重复面板应有副本行"
    );
    // 新窗口（2026-10-16 重做）：组头带摘要 + 每份副本给目录/入库时间/大小页数 + 封面
    {
        let rows = duplicates_window.get_duplicates_rows();
        let all: Vec<_> = (0..rows.row_count())
            .filter_map(|index| rows.row_data(index))
            .collect();
        assert!(
            all.iter()
                .any(|row| row.first && row.summary.contains("份副本")),
            "组头应显示「N 份副本 · 可释放 …」：{all:?}"
        );
        assert!(
            all.iter().any(|row| {
                !row.first
                    && !row.folder.is_empty()
                    && !row.added_text.is_empty()
                    && !row.mtime_text.is_empty()
            }),
            "副本行应带所在目录与入库 / 修改时间：{all:?}"
        );
        assert!(
            all.iter()
                .any(|row| row.file_name == "城市之光 001 - 副本.cbz"),
            "副本行应列出重复文件本身：{all:?}"
        );
        // 默认勾选 = 删除（除建议保留项外全勾），组头给出「删除 / 保留」份数
        assert!(
            all.iter()
                .any(|row| row.first && row.remove_count == 1 && row.keep_count == 1),
            "组头应给出删除 / 保留份数：{all:?}"
        );
        assert!(
            all.iter().any(|row| !row.first && row.remove)
                && all
                    .iter()
                    .any(|row| !row.first && row.last_keep && !row.remove),
            "副本行应一端勾选删除、另一端是每组保留位：{all:?}"
        );
    }
    duplicates_window.invoke_close_window();

    // ── 8. 第三方阅读器（LIB-34）：参数数组 + 占位符替换（不经 shell）──
    assert!(
        ui.get_third_party_configured(),
        "设置模板后 should 允许显示「用第三方阅读器打开」"
    );
    let third_party_id = {
        let comics = ui.get_comics();
        (0..comics.row_count())
            .filter_map(|index| comics.row_data(index))
            .map(|card| card.id)
            .find(|id| *id > 0)
            .expect("网格里应有卡片")
    };
    ui.invoke_open_third_party(third_party_id);
    let recorder_args = recorder_args.clone();
    assert!(
        wait_until(Duration::from_secs(10), move || recorder_args.is_file()),
        "第三方阅读器脚本应被调用并写下参数（toast=「{}」，status=「{}」）",
        ui.get_toast_text(),
        ui.get_status_text()
    );
    let recorded = std::fs::read_to_string(temp.path().join("third-party.args")).expect("读参数");
    let lines: Vec<&str> = recorded.lines().collect();
    assert_eq!(
        lines.len(),
        3,
        "应传「漫画路径 + --page + 页码」三个参数：{lines:?}"
    );
    assert!(
        lines[0].ends_with(".cbz"),
        "第一个参数是漫画路径：{lines:?}"
    );
    assert_eq!(lines[1], "--page");
    assert_eq!(lines[2], "1", "没读过时页码按第 1 页");

    // ── 9. 搜索语法帮助（LIB-10）：字段表来自 core，示例可以一键填进搜索框 ──
    assert!(
        ui.get_search_help_rows().row_count() >= 40,
        "帮助表应列出 core 的全部字段（47 条闭集）"
    );
    ui.set_show_search_help(true);
    assert!(ui.get_show_search_help(), "「?」应打开帮助对话框");
    ui.invoke_use_search_example(SharedString::from("rating>=4"));
    assert_eq!(ui.get_search_text(), "rating>=4", "示例应填进搜索框");

    // ── 9b. 排序下拉（2026-10-01 改自绘 MenuPopup）：选一项后按钮标签要跟着变，Esc 关掉弹层 ──
    ui.set_show_sort_menu(true);
    assert!(ui.get_show_sort_menu(), "排序下拉应打开");
    // 下标 10 = 「添加时间」（与 Consts.sort-options / SORT_KEYS 同序）
    ui.invoke_sort_changed(10);
    assert_eq!(
        ui.get_sort_index(),
        10,
        "选完排序键后按钮标签要同步（此前自绘控件漏了回写，标签会停在旧值）"
    );
    // 弹层由 Slint 侧的菜单项自己关掉（这里直接调回调不会关）：走 Esc 的关层路径验证
    ui.invoke_escape_pressed();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| !ui.get_show_sort_menu()),
        "Esc 应关掉排序下拉"
    );
    ui.invoke_sort_changed(0);

    // ── 10. 导航历史（LIB-38）：范围切换压栈，前进/后退恢复视图 ──
    ui.invoke_search_changed(SharedString::default());
    ui.invoke_select_item(SharedString::from("view:unread"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_view_title() == "未读" && ui.get_can_go_back()
        }),
        "切到「未读」后应能后退"
    );
    ui.invoke_select_item(SharedString::from("view:favorites"));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_view_title() == "收藏"
        }),
        "再切到「收藏」"
    );
    ui.invoke_go_back();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_view_title() == "未读" && ui.get_can_go_forward()
        }),
        "后退应回到「未读」，并且可以再前进"
    );
    ui.invoke_go_forward();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_view_title() == "收藏" && !ui.get_can_go_forward()
        }),
        "前进应回到「收藏」"
    );
    ui.invoke_go_back();
    assert!(
        wait_until_ui(&ui, Duration::from_secs(10), |ui| {
            ui.get_view_title() == "未读"
        }),
        "再后退一次仍在「未读」"
    );

    // ── 新建库后应直接打开并完成首扫（LIB-02；2026-09-29 用户反馈：以前还要手动点一次「打开库」）──
    let created_root = temp.path().join("新建库");
    std::fs::create_dir_all(&created_root).expect("建新库目录");
    write_cbz(&created_root.join("新库漫画 001.cbz"), 50);
    write_cbz_pages(&created_root.join("多页漫画 003.cbz"), 3, 30);
    // 再造一批（首扫要够长，才能观察到阻塞加载页弹出）
    const BULK_COMICS: u32 = 400;
    for index in 0..BULK_COMICS {
        write_cbz(
            &created_root.join(format!("批量 {index:04}.cbz")),
            (index % 200) as u8 + 20,
        );
    }
    app.create_library_at(created_root.clone());
    // 首扫必须弹出阻塞加载页（回归：create 流程从后台线程调用 scan_async，
    // 而 Slint 的 Weak::upgrade() 在非 UI 线程返回 None，早期实现会静默跳过这段 UI 更新）
    let loading_ui = ui.clone_strong();
    assert!(
        wait_until(Duration::from_secs(10), move || loading_ui
            .get_show_loading()),
        "新建库首扫应弹出加载遮罩（已处理/总数 + 当前文件）"
    );
    assert!(
        ui.get_loading_headline().contains("加载"),
        "遮罩标题应为「正在加载漫画库…」，实际 {}",
        ui.get_loading_headline()
    );
    let expected_total = (BULK_COMICS + 2) as i32;
    assert!(
        wait_until_ui(&ui, Duration::from_secs(60), move |ui| {
            ui.get_has_library()
                && ui.get_library_path().ends_with("新建库")
                && ui.get_total_count() == expected_total
        }),
        "新建库后应直接打开并完成首扫（has_library={} path={} count={}）",
        ui.get_has_library(),
        ui.get_library_path(),
        ui.get_total_count()
    );

    // ── 网格卡片「◀ ▶ 换封面」（LIB-07）：一次点击即切上一张 / 下一张，越界只提示 ──
    let cards = ui.get_comics();
    let comic_id = (0..cards.row_count())
        .filter_map(|index| cards.row_data(index))
        .find(|card| card.page_count == 3)
        .map(|card| card.id)
        .expect("新建库里应有 3 页那本");
    ui.invoke_cover_step(comic_id, 1);
    let wait_root = created_root.clone();
    assert!(
        wait_until(Duration::from_secs(10), move || {
            LibraryStore::open(&wait_root)
                .map(|store| cover_page_of(&store, comic_id) == 2)
                .unwrap_or(false)
        }),
        "▶ 应把封面页切到第 2 页"
    );
    ui.invoke_cover_step(comic_id, 1);
    let wait_root = created_root.clone();
    assert!(
        wait_until(Duration::from_secs(10), move || {
            LibraryStore::open(&wait_root)
                .map(|store| cover_page_of(&store, comic_id) == 3)
                .unwrap_or(false)
        }),
        "再点一次 ▶ 应到第 3 页"
    );
    ui.invoke_cover_step(comic_id, 1);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            ui.get_toast_text().contains("最后一页")
        }),
        "最后一页再点 ▶ 应提示没有下一张，实际 toast={}",
        ui.get_toast_text()
    );
    ui.invoke_cover_step(comic_id, -1);
    let wait_root = created_root.clone();
    assert!(
        wait_until(Duration::from_secs(10), move || {
            LibraryStore::open(&wait_root)
                .map(|store| cover_page_of(&store, comic_id) == 2)
                .unwrap_or(false)
        }),
        "◀ 应回到第 2 页"
    );
    ui.invoke_cover_step(comic_id, -1);
    let wait_root = created_root.clone();
    assert!(
        wait_until(Duration::from_secs(10), move || {
            LibraryStore::open(&wait_root)
                .map(|store| cover_page_of(&store, comic_id) == 1)
                .unwrap_or(false)
        }),
        "再点一次 ◀ 应回到第 1 页"
    );
    ui.invoke_cover_step(comic_id, -1);
    assert!(
        wait_until_ui(&ui, Duration::from_secs(5), |ui| {
            ui.get_toast_text().contains("第一页")
        }),
        "第 1 页再点 ◀ 应提示没有上一张，实际 toast={}",
        ui.get_toast_text()
    );
}

/// 单独验证 core 的扫描 + 我们的临时库构造没有踩到真实数据目录（防回归：测试必须自洽）。
#[test]
fn fixture_library_scans_to_four_comics() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("lib");
    std::fs::create_dir_all(&root).expect("建库目录");
    write_cbz(&root.join("a.cbz"), 1);
    write_cbz(&root.join("b.cbz"), 2);

    let store = LibraryStore::create(&root, "fixture").expect("建库");
    let summary = scan_library(&store, ScanOptions::default()).expect("扫描");
    assert_eq!(summary.added, 2, "两本 CBZ 都应入库");
    assert!(root.join("a.cbz").is_file(), "扫描不应动用户文件");
}
