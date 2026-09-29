//! 生成大库 fixture（供前端性能采样与基准复用，见 `docs/09` 第 2 节的 `library-10k/`）。
//!
//! 用法：`cargo run -p comic-library-core --example gen-large-library -- <目录> [漫画数] [一级目录] [每目录子目录]`
//! 例：`cargo run -p comic-library-core --example gen-large-library -- /tmp/perf-lib 20000 100 99`
//!
//! fixture 只写 SQLite（不落漫画文件）：用于测量网格滚动、目录树与启动路径；
//! 因为磁盘上没有对应文件，封面为空、更新库会把它们标记为缺失，别拿它当真实库用。

#![allow(clippy::expect_used, clippy::panic)]

use std::path::Path;

use comic_library_core::LibraryStore;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args
        .next()
        .expect("用法：gen-large-library <目录> [漫画数] [一级目录] [每目录子目录]");
    let comics: usize = args
        .next()
        .map_or(20_000, |value| value.parse().expect("漫画数"));
    let series: usize = args
        .next()
        .map_or(100, |value| value.parse().expect("一级目录数"));
    let volumes: usize = args
        .next()
        .map_or(99, |value| value.parse().expect("子目录数"));

    let root = Path::new(&dir);
    std::fs::create_dir_all(root).expect("建目录");
    let store = LibraryStore::create(root, "性能采样库").expect("建库");
    let leaf_count = series * volumes;
    let now = 1_800_000_000_i64;
    {
        let mut connection = store.connection().expect("连接");
        let transaction = connection.transaction().expect("事务");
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
        for index in 0..leaf_count {
            transaction
                .execute(
                    "INSERT INTO folder (id, parent_id, name, path) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![
                        (index + series + 1) as i64,
                        (index % series + 1) as i64,
                        format!("卷{index:03}"),
                        format!("系列{:03}/卷{index:03}", index % series)
                    ],
                )
                .expect("二级目录");
        }
        for index in 0..comics {
            transaction
                .execute(
                    "INSERT INTO comic_info
                         (hash, num_pages, cover_page, title, series, number, writer, publisher,
                          year, genre, summary, read, rating, current_page, has_been_opened, added)
                     VALUES (?1, ?2, 1, ?3, ?4, ?5, '采样作者', '采样出版社', 2021, '科幻', ?6,
                             ?7, ?8, 1, ?7, ?9)",
                    rusqlite::params![
                        format!("perf-hash{index:08}"),
                        80 + (index % 220) as i64,
                        format!("第 {index} 部"),
                        format!("性能系列{:03}", index % 200),
                        format!("{}", index % 40),
                        format!("简介 {index}"),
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
                            index % leaf_count / volumes,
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
    let info = store.info().expect("库信息");
    println!(
        "已生成 fixture：{}（{} 部漫画 / {} 个目录）",
        root.display(),
        info.comic_count,
        info.folder_count
    );
}
