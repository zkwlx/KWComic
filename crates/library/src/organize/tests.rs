//! 整理 / 重命名单测（`crates/library/src/organize.rs` 的子模块）。

use super::*;
use crate::metadata_edit::MetadataPatch;
use std::io::Write;

fn fields(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[test]
fn renders_templates_with_padding_and_optional_segments() {
    // docs/05 LIB-26 的三个示例
    let full = render_template(
        "{series} ({year}) - {number:000}< - {title}>",
        &fields(&[("series", "Starfall"), ("year", "2024"), ("number", "7")]),
    )
    .expect("渲染");
    assert_eq!(full.name, "Starfall (2024) - 007");
    assert!(full.missing_field.is_none());

    let no_year = render_template(
        "{series} ({year}) - {number:000}< - {title}>",
        &fields(&[("series", "Starfall"), ("number", "7"), ("title", "Dark")]),
    )
    .expect("渲染");
    assert_eq!(no_year.name, "Starfall () - 007 - Dark");

    let empty_series = render_template(
        "{series} ({year}) - {number:000}",
        &fields(&[("number", "1")]),
    )
    .expect("渲染");
    assert_eq!(empty_series.missing_field.as_deref(), Some("series"));

    // 可选段内全空 → 整段消失（含标点）
    let optional =
        render_template("{series}< ({year})>", &fields(&[("series", "Starfall")])).expect("渲染");
    assert_eq!(optional.name, "Starfall");
    assert!(optional.missing_field.is_none(), "可选段内缺失不算致命");

    // Unicode / 空格 / # / & / 前导零
    let tricky = render_template(
        "{series} #{number:000} & {writer}",
        &fields(&[
            ("series", "星落 第二部"),
            ("number", "7"),
            ("writer", "A & B"),
        ]),
    )
    .expect("渲染");
    assert_eq!(tricky.name, "星落 第二部 #007 & A & B");

    // 非数字的 number 原样保留
    let alpha = render_template("{number:000}", &fields(&[("number", "7A")])).expect("渲染");
    assert_eq!(alpha.name, "7A");

    assert_eq!(
        render_template("a/b", &fields(&[])).expect_err("斜杠应报错"),
        TemplateError::PathSeparator
    );
    assert_eq!(
        render_template("<a", &fields(&[])).expect_err("未闭合应报错"),
        TemplateError::UnclosedOptional
    );
}

#[test]
fn sanitizes_forbidden_characters_and_length() {
    assert_eq!(sanitize_name("a:b/c"), "a_b_c");
    assert_eq!(sanitize_name("..hidden"), "hidden");
    assert_eq!(sanitize_name("   "), "untitled");
    let long = "长".repeat(200);
    assert!(sanitize_name(&long).len() <= 255);
}

/// 建库 + 三本漫画（可指定的元数据与文件名）。
fn seeded() -> (tempfile::TempDir, LibraryStore, Vec<i64>) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
    for (index, series) in ["Starfall", "Starfall", ""].iter().enumerate() {
        let path = dir.path().join(format!("messy{index}.cbz"));
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("ComicInfo.xml", options).expect("条目");
        writer
            .write_all(
                format!(
                    "<ComicInfo><Series>{series}</Series><Number>{}</Number></ComicInfo>",
                    index + 6
                )
                .as_bytes(),
            )
            .expect("元数据");
        writer.start_file("001.png", options).expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(6, 9, image::Rgba([9, 9, 9, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
        writer.finish().expect("收尾");
    }
    crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
    let ids = store
        .list_comics(10)
        .expect("列表")
        .into_iter()
        .map(|row| row.id)
        .collect();
    (dir, store, ids)
}

#[test]
fn author_archive_preview_and_apply_move_and_undo() {
    let (_dir, store, ids) = seeded();
    let rows = store
        .organize_author_preview(
            &[
                AuthorArchiveTarget {
                    comic_id: ids[0],
                    target_dir: "作者/赤木".into(),
                },
                AuthorArchiveTarget {
                    comic_id: ids[1],
                    target_dir: "作者/赤木".into(),
                },
            ],
            ConflictPolicy::AutoSuffix,
        )
        .expect("预览");
    assert!(
        rows.iter()
            .all(|row| row.status == RenameStatus::WillRename)
    );
    assert_eq!(rows[0].target_path, "作者/赤木/messy0.cbz");

    let summary = store
        .organize_author_apply(&rows, 1_700_000_000)
        .expect("应用");
    assert_eq!(summary.renamed, 2);
    assert!(store.root().join("作者/赤木/messy0.cbz").exists());
    let undo = store
        .organize_undo(summary.run_id.expect("批次"), 1_700_000_100)
        .expect("撤销");
    assert_eq!(undo.restored, 2);
    assert!(store.root().join("messy0.cbz").exists());
}

#[test]
fn author_archive_conflict_policy_appends_suffix_or_skips() {
    let (_dir, store, ids) = seeded();
    std::fs::create_dir_all(store.root().join("作者/赤木")).expect("建目录");
    std::fs::copy(
        store.root().join("messy0.cbz"),
        store.root().join("作者/赤木/messy0.cbz"),
    )
    .expect("造冲突");
    let target = [AuthorArchiveTarget {
        comic_id: ids[0],
        target_dir: "作者/赤木".into(),
    }];
    let suffix = store
        .organize_author_preview(&target, ConflictPolicy::AutoSuffix)
        .expect("预览");
    assert_eq!(suffix[0].target_name, "messy0 (2).cbz");
    let skip = store
        .organize_author_preview(&target, ConflictPolicy::Skip)
        .expect("预览");
    assert_eq!(skip[0].status, RenameStatus::Conflict);
}

#[test]
fn preview_reports_missing_conflict_and_no_metadata() {
    let (dir, store, ids) = seeded();
    // 目标名被占用 → conflict；源文件被删 → missing；缺 series → no_metadata
    std::fs::write(dir.path().join("Starfall 007.cbz"), b"occupied").expect("占位");
    std::fs::remove_file(dir.path().join("messy0.cbz")).expect("删除源文件");

    let rows = store
        .organize_preview(&ids, "{series} {number:000}")
        .expect("预览");
    assert_eq!(rows.len(), 3);
    let statuses: Vec<RenameStatus> = rows.iter().map(|row| row.status).collect();
    assert!(
        statuses.contains(&RenameStatus::Missing),
        "应含 missing：{rows:?}"
    );
    assert!(
        statuses.contains(&RenameStatus::Conflict),
        "应含 conflict（目标已存在）：{rows:?}"
    );
    assert!(
        statuses.contains(&RenameStatus::NoMetadata),
        "应含 no_metadata（缺 series）：{rows:?}"
    );
}

#[test]
fn preview_reports_unchanged_and_manual_change() {
    let (_dir, store, ids) = seeded();
    let rows = store
        .organize_preview(&[ids[1]], "{series} {number:000}")
        .expect("预览");
    assert_eq!(rows[0].status, RenameStatus::WillRename);
    store
        .organize_apply(&rows, "{series} {number:000}", 1_700_000_600)
        .expect("应用");

    // unchanged：已经是目标名
    let again = store
        .organize_preview(&[ids[1]], "{series} {number:000}")
        .expect("再次预览");
    assert_eq!(again[0].status, RenameStatus::Unchanged);

    // manual_change：用户手工改名（第六类状态），冲突时自动降级为 conflict
    let mut manual = again[0].clone();
    manual.with_manual_target("我改的名字.cbz", false);
    assert_eq!(manual.status, RenameStatus::ManualChange);
    assert!(manual.target_path.ends_with("我改的名字.cbz"));
    let mut conflict = again[0].clone();
    conflict.with_manual_target("已被占用.cbz", true);
    assert_eq!(conflict.status, RenameStatus::Conflict);
}

#[test]
fn apply_renames_and_undo_restores_names() {
    let (dir, store, ids) = seeded();
    let before: Vec<String> = ["messy0.cbz", "messy1.cbz", "messy2.cbz"]
        .iter()
        .map(|name| {
            let path = dir.path().join(name);
            format!(
                "{}:{}",
                name,
                std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0)
            )
        })
        .collect();

    let rows = store
        .organize_preview(&ids[..2], "{series} {number:000}")
        .expect("预览");
    assert!(
        rows.iter()
            .all(|row| row.status == RenameStatus::WillRename)
    );
    let summary = store
        .organize_apply(&rows, "{series} {number:000}", 1_700_000_000)
        .expect("应用");
    assert_eq!(summary.renamed, 2);
    assert_eq!(summary.skipped, 0);
    assert!(dir.path().join("Starfall 006.cbz").exists());
    assert!(dir.path().join("Starfall 007.cbz").exists());
    assert!(!dir.path().join("messy0.cbz").exists());

    // 数据库与磁盘一致
    let rows = store.list_comics(10).expect("列表");
    let names: Vec<String> = rows.iter().map(|row| row.file_name.clone()).collect();
    assert!(names.contains(&"Starfall 006.cbz".to_string()));

    // 撤销：文件名与体积逐项回到操作前
    let undo = store
        .organize_undo(summary.run_id.expect("run id"), 1_700_000_100)
        .expect("撤销");
    assert_eq!(undo.restored, 2);
    assert_eq!(undo.failed, 0);
    let after: Vec<String> = ["messy0.cbz", "messy1.cbz", "messy2.cbz"]
        .iter()
        .map(|name| {
            let path = dir.path().join(name);
            format!(
                "{}:{}",
                name,
                std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0)
            )
        })
        .collect();
    assert_eq!(after, before, "撤销后应与操作前一致");
}

#[test]
fn case_only_rename_uses_two_steps() {
    let (dir, store, ids) = seeded();
    store
        .update_metadata(
            ids[0],
            &MetadataPatch {
                series: Some("STARFALL".to_string()),
                ..MetadataPatch::default()
            },
            None,
            1_700_000_200,
        )
        .expect("改元数据");
    let rows = store
        .organize_preview(&[ids[0]], "{series} {number:000}")
        .expect("预览");
    assert_eq!(rows[0].status, RenameStatus::WillRename);
    let summary = store
        .organize_apply(&rows, "{series} {number:000}", 1_700_000_300)
        .expect("应用");
    assert_eq!(summary.renamed, 1, "仅大小写变化也应完成");
    assert!(dir.path().join("STARFALL 006.cbz").exists());
}

#[test]
fn undo_reports_rows_whose_file_disappeared() {
    let (dir, store, ids) = seeded();
    let rows = store
        .organize_preview(&[ids[0]], "{series} {number:000}")
        .expect("预览");
    let summary = store
        .organize_apply(&rows, "{series} {number:000}", 1_700_000_400)
        .expect("应用");
    std::fs::remove_file(dir.path().join("Starfall 006.cbz")).expect("用户删除");
    let undo = store
        .organize_undo(summary.run_id.expect("run id"), 1_700_000_500)
        .expect("撤销");
    assert_eq!(undo.restored, 0);
    assert_eq!(undo.failed, 1);
    assert!(
        undo.failures[0].contains("无法撤销"),
        "失败明细应可复制：{:?}",
        undo.failures
    );
}

#[test]
fn renders_path_templates_and_rejects_escapes() {
    let rendered = render_path_template(
        "{series}/Vol.{volume}",
        &fields(&[("series", "Starfall"), ("volume", "3")]),
    )
    .expect("路径模板");
    assert_eq!(rendered.segments, vec!["Starfall", "Vol.3"]);
    // 以 `/` 结尾 → 只给目录（调用方沿用原文件名）
    let dirs_only = render_path_template(
        "{series}/Vol.{volume}/",
        &fields(&[("series", "Starfall"), ("volume", "3")]),
    )
    .expect("路径模板");
    assert_eq!(dirs_only.segments, vec!["Starfall", "Vol.3"]);
    assert!(rendered.missing_field.is_none());

    // 段内缺失字段 → 沿用 LIB-26 的 no_metadata 语义
    let missing = render_path_template("{series}/Vol.{volume}", &fields(&[])).expect("渲染");
    assert_eq!(missing.missing_field.as_deref(), Some("series"));

    assert!(safe_relative("Series/Vol.1/book.cbz").is_some());
    assert!(safe_relative("../outside/book.cbz").is_none());
    assert!(safe_relative("/absolute/book.cbz").is_none());
    assert!(safe_relative("Series//book.cbz").is_none());
}

#[test]
fn organizes_into_folders_and_undo_restores_paths() {
    let (dir, store, ids) = seeded();
    let rows = store
        .organize_folder_preview(&ids[..2], "{series}/Vol.{volume}")
        .expect("预览");
    // 第 1、2 本都是 Starfall，volume 为空 → no_metadata（可选段未用，字段为空）
    assert!(rows.iter().all(|row| matches!(
        row.status,
        RenameStatus::NoMetadata | RenameStatus::WillRename
    )));

    // 用带可选段、以 `/` 结尾的模板：volume 为空时只留 series 目录并沿用原文件名
    let rows = store
        .organize_folder_preview(&ids[..2], "{series}< / Vol.{volume}>/")
        .expect("预览");
    assert_eq!(rows[0].status, RenameStatus::WillRename);
    assert!(
        rows[0].detail.contains("新目录"),
        "需要新建目录时应标记：{rows:?}"
    );
    assert_eq!(
        rows[0].target_path, "Starfall/messy0.cbz",
        "最后一段沿用原名"
    );

    let summary = store
        .organize_folder_apply(&rows, "{series}< / Vol.{volume}>/", 1_700_000_700)
        .expect("整理");
    assert_eq!(summary.renamed, 2);
    assert!(dir.path().join("Starfall/messy0.cbz").exists());
    assert!(dir.path().join("Starfall/messy1.cbz").exists());
    assert!(!dir.path().join("messy0.cbz").exists());

    // folder 表应建立目录记录，comic.parent_id 指向它
    let (folder_id, parent_id): (i64, i64) = {
        let connection = store.connection().expect("连接");
        let folder_id = connection
            .query_row("SELECT id FROM folder WHERE name = 'Starfall'", [], |row| {
                row.get(0)
            })
            .expect("目录记录");
        let parent_id = connection
            .query_row(
                "SELECT parent_id FROM comic WHERE id = ?1",
                [ids[0]],
                |row| row.get(0),
            )
            .expect("漫画");
        (folder_id, parent_id)
    };
    assert_eq!(parent_id, folder_id, "应同步 parent_id");

    // 撤销：文件回到库根
    let undo = store
        .organize_undo(summary.run_id.expect("run id"), 1_700_000_800)
        .expect("撤销");
    let listing: Vec<String> = std::fs::read_dir(dir.path())
        .expect("读目录")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    let journal: Vec<String> = {
        let connection = store.connection().expect("连接");
        let mut statement = connection
            .prepare("SELECT action, detail FROM organize_journal ORDER BY id")
            .expect("语句");
        let rows = statement
            .query_map([], |row| {
                Ok(format!(
                    "{}: {}",
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?
                ))
            })
            .expect("查询");
        rows.filter_map(Result::ok).collect()
    };
    assert_eq!(
        undo.restored, 2,
        "撤销应成功：{undo:?} / 目录：{listing:?} / 日志：{journal:?}"
    );
    assert!(
        dir.path().join("messy0.cbz").exists(),
        "目录：{listing:?} / 日志：{journal:?}"
    );
    assert!(dir.path().join("messy1.cbz").exists());
}
