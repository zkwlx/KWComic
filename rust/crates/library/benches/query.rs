//! 基准：10,000 项库的查询路径（见 `docs/08` 的 M3 门槛与 `docs/05` LIB-10/LIB-11）。
//!
//! 用法：`cargo bench -p comic-library-core --bench query`
//!
//! 说明：fixture 直接写 SQLite（基准只测查询/打开路径，不测扫描与解压）；
//! 真实库的 `comic_info` 列更多、封面命中磁盘缓存，因此绝对值会略高于这里。

// 基准属于测试代码，允许 panic/expect
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::path::Path;

use comic_library_core::{LibraryStore, SearchQuery, SortKey};
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;

/// 建一个 10,000 部漫画 / 1,000 个目录的库，返回可用句柄。
/// `series` 个一级目录 × `volumes_per_series` 个二级目录 + `comics` 部漫画。
fn build_library(
    root: &Path,
    comics: usize,
    series: usize,
    volumes_per_series: usize,
) -> LibraryStore {
    let store = LibraryStore::create(root, "基准库").expect("建库");
    {
        let mut connection = store.connection().expect("连接");
        let transaction = connection.transaction().expect("事务");
        // 一级目录
        for index in 0..series {
            transaction
                .execute(
                    "INSERT INTO folder (id, parent_id, name, path) VALUES (?1, 0, ?2, ?3)",
                    rusqlite::params![
                        (index + 1) as i64,
                        format!("系列{index:03}"),
                        format!("系列{index:03}")
                    ],
                )
                .expect("一级目录");
        }
        // 二级目录
        let leaf_count = series * volumes_per_series;
        for index in 0..leaf_count {
            let parent = index % series;
            transaction
                .execute(
                    "INSERT INTO folder (id, parent_id, name, path) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![
                        (index + series + 1) as i64,
                        (parent + 1) as i64,
                        format!("卷{index:03}"),
                        format!("系列{:03}/卷{index:03}", index % series)
                    ],
                )
                .expect("二级目录");
        }
        for index in 0..comics {
            let series_name = format!("星落纪年{:03}", index % 200);
            let now = 1_800_000_000_i64;
            transaction
                .execute(
                    "INSERT INTO comic_info
                     (hash, num_pages, cover_page, title, series, number, writer, publisher,
                      year, genre, summary, read, rating, current_page, has_been_opened, added)
                 VALUES (?1, ?2, 1, ?3, ?4, ?5, '基准作者', '基准出版社', 2020, '科幻', ?6,
                         ?7, ?8, 1, ?7, ?9)",
                    rusqlite::params![
                        format!("hash{index:06}"),
                        100 + (index % 100) as i64,
                        format!("第 {index} 部"),
                        series_name,
                        format!("{}", index % 30),
                        format!("某段简介 {index}"),
                        (index % 2) as i64,
                        ((index % 10) as f64) / 2.0,
                        now - (index as i64 % 365) * 86_400
                    ],
                )
                .expect("元数据");
            let comic_info_id = transaction.last_insert_rowid();
            transaction
            .execute(
                "INSERT INTO comic (parent_id, comic_info_id, file_name, path, size_bytes, mtime,
                                    missing, added)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7)",
                rusqlite::params![
                    (index % leaf_count + series + 1) as i64,
                    comic_info_id,
                    format!("{index:05}.cbz"),
                    format!(
                        "系列{:03}/卷{:03}/{index:05}.cbz",
                        index % leaf_count / volumes_per_series,
                        index % leaf_count
                    ),
                    (1_000_000 + index * 1_000) as i64,
                    now - (index as i64 % 365) * 86_400,
                    now - (index as i64 % 365) * 86_400
                ],
            )
            .expect("漫画");
        }
        transaction.commit().expect("提交");
    }
    store
}

fn bench_queries(c: &mut Criterion) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = build_library(dir.path(), 10_000, 100, 9);
    let series_folder = store.list_folders().expect("目录树")[0].id;

    let mut group = c.benchmark_group("library_10k");
    // 全量 10k 行查询较慢：减小采样规模，保持总耗时可控
    group.sample_size(15);
    group.bench_function("list_all", |bench| {
        let query = SearchQuery {
            sort: SortKey::Added,
            ..Default::default()
        };
        bench.iter(|| black_box(store.search(&query).expect("全量查询")));
    });
    group.bench_function("free_text_cjk", |bench| {
        let query = SearchQuery {
            keyword: "星落".to_string(),
            ..Default::default()
        };
        bench.iter(|| black_box(store.search(&query).expect("裸文本查询")));
    });
    group.bench_function("free_text_ascii_ranked", |bench| {
        let query = SearchQuery {
            keyword: "author".to_string(),
            ..Default::default()
        };
        bench.iter(|| black_box(store.search(&query).expect("ASCII 裸文本查询")));
    });
    group.bench_function("compound_syntax", |bench| {
        let query = SearchQuery {
            keyword: "rating>=4 星落 added<30".to_string(),
            ..Default::default()
        };
        bench.iter(|| black_box(store.search(&query).expect("复合查询")));
    });
    group.bench_function("folder_scope", |bench| {
        let query = SearchQuery {
            folder_id: Some(series_folder),
            ..Default::default()
        };
        bench.iter(|| black_box(store.search(&query).expect("目录范围查询")));
    });
    group.bench_function("list_folders_1k", |bench| {
        bench.iter(|| black_box(store.list_folders().expect("目录树")));
    });
    group.bench_function("view_counts", |bench| {
        bench.iter(|| black_box(store.view_counts().expect("计数")));
    });
    group.finish();

    // 启动路径：打开已有 10k 库并完成首次列举（M3 门槛“10,000 项库启动 ≤ 2 s”的存储侧部分）
    c.bench_function("open_and_first_list", |bench| {
        bench.iter(|| {
            let opened = LibraryStore::open(dir.path()).expect("打开库");
            black_box(opened.search(&SearchQuery::default()).expect("首次列举"))
        });
    });
}

/// 目录树 10,000 节点的目标场景（LIB-09）。
fn bench_folder_tree(c: &mut Criterion) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = build_library(dir.path(), 9_900, 100, 99);

    let mut group = c.benchmark_group("library_tree_10k");
    group.sample_size(20);
    group.bench_function("list_folders_10k", |bench| {
        bench.iter(|| black_box(store.list_folders().expect("目录树")));
    });
    group.bench_function("folder_scope_leaf", |bench| {
        let folder_id = store.list_folders().expect("目录树")[1].id;
        let query = SearchQuery {
            folder_id: Some(folder_id),
            ..Default::default()
        };
        bench.iter(|| black_box(store.search(&query).expect("叶子目录查询")));
    });
    group.finish();
}

criterion_group!(benches, bench_queries, bench_folder_tree);
criterion_main!(benches);
