//! 查询与筛选（LIB-10/11） 单测（`crates/library/src/query.rs` 的子模块）。

use super::*;
use std::io::Write;

fn write_cbz(
    dir: &std::path::Path,
    name: &str,
    series: &str,
    number: &str,
    writer: &str,
) -> std::path::PathBuf {
    let path = dir.join(name);
    let file = std::fs::File::create(&path).expect("创建");
    let mut writer_zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer_zip
        .start_file("ComicInfo.xml", options)
        .expect("条目");
    writer_zip
        .write_all(
            format!(
                "<ComicInfo><Series>{series}</Series><Number>{number}</Number><Writer>{writer}</Writer>\
                 <Penciller>Lee</Penciller><Count>12</Count><Year>2020</Year></ComicInfo>"
            )
            .as_bytes(),
        )
        .expect("写元数据");
    writer_zip.start_file("001.png", options).expect("条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(6, 9, image::Rgba([9, 9, 9, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码");
    writer_zip.write_all(&png).expect("写图片");
    writer_zip.finish().expect("收尾");
    path
}

fn seeded_library() -> (tempfile::TempDir, LibraryStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
    write_cbz(dir.path(), "a.cbz", "星落纪年", "1", "张三");
    write_cbz(dir.path(), "b.cbz", "海畔纪事", "2", "李四");
    crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
    (dir, store)
}

#[test]
fn metadata_is_stored_and_returned() {
    let (_dir, store) = seeded_library();
    let comics = store.list_comics(0).expect("列表");
    assert_eq!(comics.len(), 2);
    let star = comics
        .iter()
        .find(|c| c.file_name == "a.cbz")
        .expect("应存在");
    assert_eq!(star.series, "星落纪年");
    assert_eq!(star.number, "1");
    assert_eq!(star.writer, "张三");
    assert_eq!(star.year, Some(2020));
}

#[test]
fn comic_rows_expose_never_opened_state() {
    let (_dir, store) = seeded_library();
    let before = store.list_comics(0).expect("列表");
    assert!(before.iter().all(|comic| !comic.has_been_opened));

    store
        .set_progress(before[0].id, 1, false)
        .expect("打开一次");
    let opened_id = before[0].id;
    let after = store.list_comics(0).expect("列表");
    assert_eq!(
        after
            .iter()
            .filter(|comic| comic.has_been_opened)
            .map(|comic| comic.id)
            .collect::<Vec<_>>(),
        vec![opened_id],
        "只有被打开的那一本离开从未打开状态"
    );
}

/// `comic_row` 必须读到**刚写入**的状态，而不是任何缓存（信息面板同步的依据）。
#[test]
fn comic_row_reads_current_state_by_id() {
    let (_dir, store) = seeded_library();
    let comics = store.list_comics(0).expect("列表");
    let star = comics
        .iter()
        .find(|c| c.file_name == "a.cbz")
        .expect("应存在");
    store.set_rating(star.id, 4.0).expect("写评分");
    store.set_comic_favorite(star.id, true).expect("写收藏");
    let row = store
        .comic_row(star.id)
        .expect("读一行")
        .expect("该 id 应存在");
    assert_eq!(row.rating, 4.0);
    assert!(row.favorite);
    assert_eq!(row.file_name, "a.cbz");
    assert!(store.comic_row(9999).expect("读不存在的行").is_none());
}

#[test]
fn search_matches_series_title_writer_and_file_name() {
    let (_dir, store) = seeded_library();
    assert_eq!(
        store
            .search_comics("星落", SortKey::FileName, 0)
            .expect("搜索")
            .len(),
        1
    );
    assert_eq!(
        store
            .search_comics("李四", SortKey::FileName, 0)
            .expect("搜索")
            .len(),
        1
    );
    assert_eq!(
        store
            .search_comics("b.cbz", SortKey::FileName, 0)
            .expect("搜索")
            .len(),
        1
    );
    assert_eq!(
        store
            .search_comics("不存在", SortKey::FileName, 0)
            .expect("搜索")
            .len(),
        0
    );
    assert_eq!(
        store
            .search_comics("", SortKey::FileName, 0)
            .expect("空查询")
            .len(),
        2
    );
}

/// 裸文本搜索覆盖**库内相对路径**（目录名）：用户 2026-10-01 反馈——
/// 很多漫画按「社保日期 / 2026-9-4」这类目录名找，只搜文件名会「搜了几个都搜不到」。
#[test]
fn search_matches_library_relative_path_segments() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
    let folder = dir.path().join("社保日期").join("2026-9-4");
    std::fs::create_dir_all(&folder).expect("建目录");
    write_cbz(&folder, "c.cbz", "无关系列", "1", "无名");
    crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");

    for keyword in ["社保日期", "2026-9-4", "c.cbz"] {
        assert_eq!(
            store
                .search_comics(keyword, SortKey::FileName, 0)
                .expect("搜索")
                .len(),
            1,
            "「{keyword}」应命中 1 部（目录名与文件名都在搜索范围内）"
        );
    }
}

/// NFC / NFD 规范化：macOS 的 readdir 给 **NFD**（`ギャル` = `キ` + U+3099），
/// 输入法给 **NFC**，字节比较会让日文标题搜不到（用户 2026-10-01 反馈）。
#[test]
fn search_matches_across_nfc_and_nfd_forms() {
    use unicode_normalization::UnicodeNormalization;

    let dir = tempfile::tempdir().expect("tempdir");
    let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
    let nfd_name: String = "ギャル.cbz".nfd().collect();
    assert_ne!(nfd_name, "ギャル.cbz", "夹具应是 NFD 形式（组合字符）");
    write_cbz(dir.path(), &nfd_name, "无关系列", "1", "无名");
    write_cbz(dir.path(), "ギャル 2.cbz", "另一系列", "2", "无名");
    crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");

    let stored: Vec<String> = store
        .list_comics(0)
        .expect("列表")
        .into_iter()
        .map(|comic| comic.file_name)
        .collect();
    assert!(
        stored.iter().any(|name| name.contains('\u{3099}')),
        "库里应存有一份 NFD 文件名（组合浊点），实际 {stored:?}"
    );

    // NFC 输入：NFD 与 NFC 两份文件都要命中
    assert_eq!(
        store
            .search_comics("ギャル", SortKey::FileName, 0)
            .expect("NFC 搜索")
            .len(),
        2,
        "NFC 输入应同时命中 NFD 与 NFC 文件名"
    );
    // NFD 输入：同样两份都命中
    let nfd_keyword: String = "ギャル".nfd().collect();
    assert_eq!(
        store
            .search_comics(&nfd_keyword, SortKey::FileName, 0)
            .expect("NFD 搜索")
            .len(),
        2,
        "NFD 输入同样应命中两份"
    );
}

#[test]
fn sorting_changes_order() {
    let (_dir, store) = seeded_library();
    let by_name = store.search_comics("", SortKey::FileName, 0).expect("排序");
    assert_eq!(by_name[0].file_name, "a.cbz");
    let by_series = store.search_comics("", SortKey::Series, 0).expect("排序");
    assert_eq!(by_series[0].series, "星落纪年", "按系列排序时中文按码点序");
}

#[test]
fn sorts_series_number_naturally() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
    for number in ["10", "2", "1"] {
        write_cbz(
            dir.path(),
            &format!("n{number}.cbz"),
            "星落",
            number,
            "张三",
        );
    }
    crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");

    let numbers: Vec<String> = store
        .search(&SearchQuery {
            sort: SortKey::Series,
            ..Default::default()
        })
        .expect("排序")
        .into_iter()
        .map(|comic| comic.number)
        .collect();
    assert_eq!(numbers, vec!["1", "2", "10"], "期号应按自然序而不是字典序");
}

#[test]
fn supports_the_twelve_sort_keys() {
    let (_dir, store) = seeded_library();
    for key in [
        SortKey::FileName,
        SortKey::Title,
        SortKey::Series,
        SortKey::Number,
        SortKey::Volume,
        SortKey::Publisher,
        SortKey::Year,
        SortKey::Rating,
        SortKey::PageCount,
        SortKey::Size,
        SortKey::Added,
        SortKey::LastOpened,
    ] {
        let rows = store
            .search(&SearchQuery {
                sort: key,
                ..Default::default()
            })
            .unwrap_or_else(|error| panic!("排序键 {key:?} 失败：{error:?}"));
        assert_eq!(rows.len(), 2, "{key:?}");
    }
}

#[test]
fn sort_direction_flips_order_and_keeps_missing_last() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
    write_cbz(dir.path(), "a.cbz", "甲", "1", "张三");
    write_cbz(dir.path(), "b.cbz", "乙", "2", "李四");
    write_cbz(dir.path(), "c.cbz", "丙", "3", "王五");
    crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
    let comics = store.list_comics(0).expect("列表");
    store.set_rating(comics[0].id, 2.0).expect("评分");
    store.set_rating(comics[1].id, 5.0).expect("评分");

    let asc: Vec<f64> = store
        .search(&SearchQuery {
            sort: SortKey::Rating,
            direction: SortDirection::Asc,
            ..Default::default()
        })
        .expect("升序")
        .into_iter()
        .map(|comic| comic.rating)
        .collect();
    assert_eq!(asc, vec![0.0, 2.0, 5.0]);

    let desc: Vec<f64> = store
        .search(&SearchQuery {
            sort: SortKey::Rating,
            direction: SortDirection::Desc,
            ..Default::default()
        })
        .expect("降序")
        .into_iter()
        .map(|comic| comic.rating)
        .collect();
    assert_eq!(desc, vec![5.0, 2.0, 0.0]);
}

#[test]
fn scopes_by_label_and_reading_list() {
    let (_dir, store) = seeded_library();
    let comics = store.list_comics(0).expect("列表");
    let label = store.create_label("值得重读", None).expect("标签");
    let list = store.create_reading_list("2026 待读").expect("列表");
    store
        .set_comic_label(comics[0].id, label.id, true)
        .expect("打标签");
    store
        .set_comic_in_list(comics[0].id, list.id, true)
        .expect("加入列表");

    let by_label = store
        .search(&SearchQuery {
            label_id: Some(label.id),
            ..Default::default()
        })
        .expect("按标签");
    assert_eq!(by_label.len(), 1);
    assert_eq!(by_label[0].id, comics[0].id);

    let by_list = store
        .search(&SearchQuery {
            list_id: Some(list.id),
            ..Default::default()
        })
        .expect("按列表");
    assert_eq!(by_list.len(), 1);

    let none = store
        .search(&SearchQuery {
            label_id: Some(999),
            ..Default::default()
        })
        .expect("不存在的标签");
    assert!(none.is_empty());
}

#[test]
fn folder_scope_includes_descendants() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
    std::fs::create_dir_all(dir.path().join("连载/第一卷")).expect("建目录");
    write_cbz(dir.path(), "根.cbz", "根", "0", "张三");
    write_cbz(dir.path(), "连载/第一卷/01.cbz", "连载", "1", "张三");
    write_cbz(dir.path(), "连载/第二卷.cbz", "连载", "2", "张三");
    crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");

    let series = store
        .list_folders()
        .expect("目录树")
        .into_iter()
        .find(|node| node.path == "连载")
        .expect("连载目录");
    let scoped = store
        .search(&SearchQuery {
            folder_id: Some(series.id),
            ..Default::default()
        })
        .expect("按目录");
    let names: Vec<String> = scoped.into_iter().map(|comic| comic.file_name).collect();
    assert_eq!(
        names,
        vec!["01.cbz", "第二卷.cbz"],
        "应含子目录漫画，不含根目录漫画"
    );
}

#[test]
fn list_scope_uses_manual_ordering() {
    let (_dir, store) = seeded_library();
    let comics = store.list_comics(0).expect("列表");
    let list = store.create_reading_list("待读").expect("列表");
    let second = comics.iter().find(|c| c.file_name == "b.cbz").expect("b");
    let first = comics.iter().find(|c| c.file_name == "a.cbz").expect("a");
    store
        .set_comic_in_list(second.id, list.id, true)
        .expect("加入");
    store
        .set_comic_in_list(first.id, list.id, true)
        .expect("加入");

    let ordered = store
        .search(&SearchQuery {
            list_id: Some(list.id),
            sort: SortKey::FileName,
            ..Default::default()
        })
        .expect("列表顺序");
    let names: Vec<String> = ordered.into_iter().map(|comic| comic.file_name).collect();
    assert_eq!(
        names,
        vec!["b.cbz", "a.cbz"],
        "列表视图按手工顺序，不受排序键影响"
    );
}

#[test]
fn limit_is_respected() {
    let (_dir, store) = seeded_library();
    assert_eq!(
        store
            .search_comics("", SortKey::FileName, 1)
            .expect("限制")
            .len(),
        1
    );
}

#[test]
fn search_syntax_filters_by_field_and_state() {
    let (_dir, store) = seeded_library();
    let comics = store.list_comics(0).expect("列表");
    store.set_rating(comics[0].id, 5.0).expect("评分");

    let by_series = store
        .search(&SearchQuery {
            keyword: "series:星落".to_string(),
            ..Default::default()
        })
        .expect("按系列");
    assert_eq!(by_series.len(), 1);
    assert_eq!(by_series[0].id, comics[0].id);

    let by_rating = store
        .search(&SearchQuery {
            keyword: "rating>=4".to_string(),
            ..Default::default()
        })
        .expect("按评分");
    assert_eq!(by_rating.len(), 1);

    let unread = store
        .search(&SearchQuery {
            keyword: "read:false hasBeenOpened:false".to_string(),
            ..Default::default()
        })
        .expect("按阅读状态");
    assert_eq!(unread.len(), 2);

    let recent = store
        .search(&SearchQuery {
            keyword: "added<7".to_string(),
            ..Default::default()
        })
        .expect("按添加时间");
    assert_eq!(recent.len(), 2, "刚入库的两本都在最近 7 天内");

    let older = store
        .search(&SearchQuery {
            keyword: "added>30".to_string(),
            ..Default::default()
        })
        .expect("30 天前");
    assert!(older.is_empty());
}

#[test]
fn search_syntax_matches_labels_and_lists_by_name() {
    let (_dir, store) = seeded_library();
    let comics = store.list_comics(0).expect("列表");
    let label = store.create_label("待重读", None).expect("标签");
    let list = store.create_reading_list("周末读").expect("列表");
    store
        .set_comic_label(comics[0].id, label.id, true)
        .expect("打标签");
    store
        .set_comic_in_list(comics[1].id, list.id, true)
        .expect("加入列表");

    let by_label = store
        .search(&SearchQuery {
            keyword: "label:待重读".to_string(),
            ..Default::default()
        })
        .expect("按标签名");
    assert_eq!(by_label.len(), 1);
    assert_eq!(by_label[0].id, comics[0].id);

    let by_list = store
        .search(&SearchQuery {
            keyword: "list:\"周末读\"".to_string(),
            ..Default::default()
        })
        .expect("按列表名");
    assert_eq!(by_list.len(), 1);
    assert_eq!(by_list[0].id, comics[1].id);
}

#[test]
fn search_syntax_reports_errors_without_touching_data() {
    let (_dir, store) = seeded_library();
    let error = store
        .search(&SearchQuery {
            keyword: "rating>=abc".to_string(),
            ..Default::default()
        })
        .expect_err("应报语法错误");
    match error {
        LibraryError::Search { detail } => {
            assert!(detail.contains("rating"), "{detail}");
            assert!(detail.contains("第"), "{detail}");
        }
        other => panic!("应为 Search 错误：{other:?}"),
    }
    assert_eq!(
        store.list_comics(0).expect("列表").len(),
        2,
        "数据不应受影响"
    );
}

#[test]
fn search_syntax_covers_the_new_metadata_fields() {
    let (_dir, store) = seeded_library();
    let by_penciller = store
        .search(&SearchQuery {
            keyword: "penciller:Lee".to_string(),
            ..Default::default()
        })
        .expect("按画师");
    assert_eq!(by_penciller.len(), 2, "两本样本都写了 Penciller");

    let by_count = store
        .search(&SearchQuery {
            keyword: "count>=10".to_string(),
            ..Default::default()
        })
        .expect("按期数");
    assert_eq!(by_count.len(), 2);
}

#[test]
fn search_syntax_escapes_like_wildcards() {
    let (_dir, store) = seeded_library();
    let wildcard = store
        .search(&SearchQuery {
            keyword: "filename:%".to_string(),
            ..Default::default()
        })
        .expect("通配符应被转义");
    assert!(wildcard.is_empty(), "% 不应匹配全部文件");
    let underscore = store
        .search(&SearchQuery {
            keyword: "filename:_".to_string(),
            ..Default::default()
        })
        .expect("下划线应被转义");
    assert!(underscore.is_empty(), "_ 不应匹配任意单字符");
}
