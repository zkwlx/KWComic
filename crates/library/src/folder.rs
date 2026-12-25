//! 文件夹树与分类计数（见 `docs/05` LIB-09）。
//!
//! 数据来源：扫描时枚举到的库内目录（`scan::scan_library` 收集后调用 `sync_folders`）。
//! 唯一写入方：本模块（`folder` 表；`comic.parent_id` 由 `scan` 写入同一个值）。
//! 消费方：`query`（按目录限定网格）、书库应用的左侧文件夹树与面包屑、库信息计数。

use std::collections::{BTreeSet, HashMap};

use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 文件夹树节点（扁平返回，前端按 `parent_id` 组装；根目录不建行，用 `parent_id = 0` 表示）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderNode {
    pub id: i64,
    pub parent_id: i64,
    pub name: String,
    /// 相对库根的路径（与 `comic.path` 同基准）。
    pub path: String,
    /// 直属该目录的漫画数（不含子目录）。
    pub comic_count: u32,
    /// 含所有子目录的漫画数（树节点与面包屑计数用）。
    pub total_comic_count: u32,
    /// 含所有子目录的漫画文件大小合计（字节；用户 2026-10-10 要求，侧栏目录行显示人类可读值）。
    /// 只统计库内已入库的漫画文件（`comic.size_bytes`），不含未入库的杂项文件。
    pub total_size_bytes: u64,
    /// 含所有子目录的未打开漫画数（`has_been_opened = 0`）；用于侧栏目录的新内容提示。
    pub unread_count: u32,
    /// 直属子目录数。
    pub folder_count: u32,
}

/// 库内视图的计数（侧栏默认列表与状态条展示用，见 `docs/05` LIB-17）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewCounts {
    pub all: u32,
    pub unread: u32,
    pub in_progress: u32,
    pub highly_rated: u32,
    pub recent: u32,
    /// 收藏数（系统默认列表 favorites，见 LIB-17）。
    pub favorites: u32,
}

/// 目录相对路径的父路径（`a/b` → `a`，`a` → `""`）。
fn parent_path(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((parent, _)) => parent,
        None => "",
    }
}

/// 把一个目录相对路径补齐为从根开始的路径链（`a/b` → `["a", "a/b"]`）。
fn path_chain(path: &str) -> Vec<String> {
    let mut chain = Vec::new();
    let mut cursor = String::new();
    for segment in path.split('/').filter(|segment| !segment.is_empty()) {
        if !cursor.is_empty() {
            cursor.push('/');
        }
        cursor.push_str(segment);
        chain.push(cursor.clone());
    }
    chain
}

/// 保证某目录（含其全部父目录）已在 `folder` 表中，返回该目录的 id（库根返回 0）。
///
/// 幂等：重复调用只更新 `parent_id` / `name`，不产生重复行。
pub(crate) fn ensure_folder(
    connection: &rusqlite::Connection,
    path: &str,
) -> Result<i64, LibraryError> {
    if path.is_empty() {
        return Ok(0);
    }
    let parent_id = ensure_folder(connection, parent_path(path))?;
    let name = path.rsplit('/').next().unwrap_or(path);
    connection.execute(
        "INSERT INTO folder (parent_id, name, path) VALUES (?1, ?2, ?3)
         ON CONFLICT(path) DO UPDATE SET parent_id = excluded.parent_id, name = excluded.name",
        rusqlite::params![parent_id, name, path],
    )?;
    connection
        .query_row("SELECT id FROM folder WHERE path = ?1", [path], |row| {
            row.get(0)
        })
        .map_err(Into::into)
}

/// 扫描后同步目录层级：补建缺失行，并清理“磁盘上已不存在且不含任何漫画”的空目录。
///
/// 参数 `seen_directories` 是本次扫描枚举到的目录相对路径（不含库根本身）；
/// `under` 是子树范围（`docs/12` R12）：只清理该前缀内的空目录，前缀外一律不动。
pub(crate) fn sync_folders(
    store: &LibraryStore,
    seen_directories: &[String],
    under: Option<&str>,
) -> Result<(), LibraryError> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for directory in seen_directories {
        for chain_path in path_chain(directory) {
            // 链上的每级目录都视为存在（walkdir 会枚举全部目录，这里只是防御性补齐）
            seen.insert(chain_path);
        }
    }
    let connection = store.connection()?;
    for path in &seen {
        ensure_folder(&connection, path)?;
    }

    // 清理：磁盘上已不存在的目录，且直属没有漫画、子目录也都被清掉时删除。
    loop {
        let mut empty_folders: Vec<(i64, String)> = Vec::new();
        {
            let mut statement = connection.prepare(
                "SELECT f.id, f.path FROM folder f
                 WHERE NOT EXISTS (SELECT 1 FROM comic c WHERE c.parent_id = f.id)
                   AND NOT EXISTS (SELECT 1 FROM folder child WHERE child.parent_id = f.id)",
            )?;
            let rows = statement.query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (id, path) = row?;
                // 子树扫描：只清理前缀内的空目录（前缀外这次没扫，不能当成空）
                if !crate::scan::path_in_subtree(&path, under) {
                    continue;
                }
                if !seen.contains(&path) {
                    empty_folders.push((id, path));
                }
            }
        }
        if empty_folders.is_empty() {
            break;
        }
        for (id, _path) in &empty_folders {
            connection.execute("DELETE FROM folder WHERE id = ?1", [id])?;
        }
    }
    Ok(())
}

impl LibraryStore {
    /// 目录树（扁平列表：同一父目录下按**名字自然序**排列）+ 每级计数。
    ///
    /// 排序口径与漫画排序一致（`store::natural_key` / `comic_archive::natural_cmp`）：
    /// 日期目录 `2026-9-4` 在 `2026-9-24` 前面、`卷 9` 在 `卷 10` 前面
    /// （用户 2026-10-01 反馈：以前按路径字典序，日期目录的顺序是乱的）。
    /// 侧栏目录树、键盘导航、面包屑都消费这份顺序，所以排序只在这里做一次。
    pub fn list_folders(&self) -> Result<Vec<FolderNode>, LibraryError> {
        let connection = self.connection()?;
        let mut nodes: Vec<FolderNode> = Vec::new();
        {
            // 计数用一次 GROUP BY 关联（而不是每个目录一次相关子查询）：
            // 1,000 个目录的库从 ~160 ms 降到个位数毫秒（见 benches/query.rs）
            let mut statement = connection.prepare(
                "SELECT f.id, f.parent_id, f.name, f.path,
                        COALESCE(direct.count, 0),
                        COALESCE(children.count, 0),
                        COALESCE(direct.size_bytes, 0),
                        COALESCE(direct.unread_count, 0)
                 FROM folder f
                 LEFT JOIN (SELECT c.parent_id, COUNT(*) AS count, SUM(c.size_bytes) AS size_bytes,
                                   SUM(CASE WHEN ci.has_been_opened = 0 THEN 1 ELSE 0 END) AS unread_count
                            FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id
                            GROUP BY c.parent_id) direct
                        ON direct.parent_id = f.id
                 LEFT JOIN (SELECT parent_id, COUNT(*) AS count FROM folder GROUP BY parent_id) children
                        ON children.parent_id = f.id
                 ORDER BY f.parent_id, natural_key(f.name), natural_key(f.path)",
            )?;
            let rows = statement.query_map([], |row| {
                Ok(FolderNode {
                    id: row.get(0)?,
                    parent_id: row.get(1)?,
                    name: row.get(2)?,
                    path: row.get(3)?,
                    comic_count: row.get::<_, i64>(4)? as u32,
                    total_comic_count: 0,
                    folder_count: row.get::<_, i64>(5)? as u32,
                    // 直属大小先存这里，下面用 `direct_sizes` 备份后聚合成「含子目录」的值
                    total_size_bytes: row.get::<_, i64>(6)? as u64,
                    // 与大小同理：先存直属未打开数，再沿父子树聚合。
                    unread_count: row.get::<_, i64>(7)? as u32,
                })
            })?;
            for row in rows {
                nodes.push(row?);
            }
        }

        // 总量按父子关系在内存中聚合（避免每级一次递归 SQL）。
        let mut children: HashMap<i64, Vec<i64>> = HashMap::new();
        for node in &nodes {
            children.entry(node.parent_id).or_default().push(node.id);
        }
        let direct: HashMap<i64, u32> = nodes
            .iter()
            .map(|node| (node.id, node.comic_count))
            .collect();
        let direct_sizes: HashMap<i64, u64> = nodes
            .iter()
            .map(|node| (node.id, node.total_size_bytes))
            .collect();
        let mut totals: HashMap<i64, u32> = HashMap::new();
        let mut size_totals: HashMap<i64, u64> = HashMap::new();
        let direct_unread: HashMap<i64, u32> = nodes
            .iter()
            .map(|node| (node.id, node.unread_count))
            .collect();
        let mut unread_totals: HashMap<i64, u32> = HashMap::new();
        for node in &mut nodes {
            node.total_comic_count = subtree_total(node.id, &children, &direct, &mut totals);
            node.total_size_bytes =
                subtree_total(node.id, &children, &direct_sizes, &mut size_totals);
            node.unread_count =
                subtree_total(node.id, &children, &direct_unread, &mut unread_totals);
        }
        Ok(nodes)
    }

    /// 侧栏默认列表的计数（一次取齐，避免每个按钮一次查询）。
    pub fn view_counts(&self) -> Result<ViewCounts, LibraryError> {
        // 注意：整段只取一次库锁（`self.favorites_count()` 会再次加锁 → 死锁）
        let connection = self.connection()?;
        let count = |where_clause: &str| -> Result<u32, LibraryError> {
            let sql = format!(
                "SELECT COUNT(*) FROM comic c JOIN comic_info ci ON ci.id = c.comic_info_id WHERE {where_clause}"
            );
            let value: i64 = connection.query_row(&sql, [], |row| row.get(0))?;
            Ok(value as u32)
        };
        let favorites: i64 = connection.query_row(
            "SELECT COUNT(*) FROM comic_default_list WHERE default_list_id = ?1",
            [crate::favorites::FAVORITES_LIST_ID],
            |row| row.get(0),
        )?;
        Ok(ViewCounts {
            all: count("1 = 1")?,
            unread: count("ci.has_been_opened = 0")?,
            in_progress: count("ci.has_been_opened = 1 AND ci.read = 0")?,
            highly_rated: count("ci.rating >= 4")?,
            recent: count("c.added >= strftime('%s','now') - 7*86400")?,
            favorites: favorites as u32,
        })
    }
}

/// 记忆化计算“本目录 + 所有子目录”的某个计数。
fn subtree_total<T>(
    folder_id: i64,
    children: &HashMap<i64, Vec<i64>>,
    direct: &HashMap<i64, T>,
    totals: &mut HashMap<i64, T>,
) -> T
where
    T: Copy + Default + std::ops::AddAssign,
{
    if let Some(value) = totals.get(&folder_id) {
        return *value;
    }
    let mut total = direct.get(&folder_id).copied().unwrap_or_default();
    for child in children.get(&folder_id).map(Vec::as_slice).unwrap_or(&[]) {
        total += subtree_total(*child, children, direct, totals);
    }
    totals.insert(folder_id, total);
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::Path;

    fn write_cbz(dir: &Path, name: &str, pages: u32) {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("建目录");
        }
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        for page in 1..=pages {
            writer
                .start_file(
                    format!("{page:03}.png"),
                    zip::write::SimpleFileOptions::default(),
                )
                .expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(6, 9, image::Rgba([20, 40, 60, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("写图片");
        }
        writer.finish().expect("收尾");
    }

    #[test]
    fn scan_builds_folder_hierarchy_with_counts() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "根目录.cbz", 1);
        write_cbz(dir.path(), "连载/第一卷/01.cbz", 1);
        write_cbz(dir.path(), "连载/第一卷/02.cbz", 1);
        write_cbz(dir.path(), "连载/第二卷/03.cbz", 1);

        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");

        let folders = store.list_folders().expect("目录树");
        let names: Vec<&str> = folders.iter().map(|node| node.path.as_str()).collect();
        assert_eq!(names, vec!["连载", "连载/第一卷", "连载/第二卷"]);

        let series = folders
            .iter()
            .find(|node| node.path == "连载")
            .expect("连载");
        assert_eq!(series.parent_id, 0);
        assert_eq!(series.comic_count, 0, "直属漫画为 0（都在子目录里）");
        assert_eq!(series.total_comic_count, 3);
        assert_eq!(series.folder_count, 2);

        let first = folders
            .iter()
            .find(|node| node.path == "连载/第一卷")
            .expect("第一卷");
        assert_eq!(first.parent_id, series.id);
        assert_eq!(first.comic_count, 2);
        assert_eq!(first.total_comic_count, 2);

        assert_eq!(
            store.counts().expect("计数").comics,
            4,
            "含根目录与子目录共 4 本"
        );
        let root_comic = store
            .list_comics(0)
            .expect("漫画列表")
            .into_iter()
            .find(|comic| comic.file_name == "根目录.cbz")
            .expect("根目录漫画");
        let parent_id: i64 = store
            .connection()
            .expect("连接")
            .query_row(
                "SELECT parent_id FROM comic WHERE id = ?1",
                [root_comic.id],
                |row| row.get(0),
            )
            .expect("查询 parent_id");
        assert_eq!(parent_id, 0, "库根目录的漫画 parent_id 为 0");
    }

    #[test]
    fn folder_unread_counts_cover_the_whole_subtree() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        // 页数不同 → 内容哈希不同，每本都有独立阅读状态（相同文件会按内容共享状态）。
        write_cbz(dir.path(), "根目录.cbz", 1);
        write_cbz(dir.path(), "连载/第一卷/a.cbz", 2);
        write_cbz(dir.path(), "连载/第一卷/b.cbz", 3);
        write_cbz(dir.path(), "连载/第二卷/c.cbz", 4);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");

        let counts = |store: &LibraryStore| {
            store
                .list_folders()
                .expect("目录树")
                .into_iter()
                .map(|folder| (folder.path, folder.unread_count))
                .collect::<HashMap<_, _>>()
        };
        let initial = counts(&store);
        assert_eq!(initial["连载"], 3, "父目录包含两个子目录里的漫画");
        assert_eq!(initial["连载/第一卷"], 2);
        assert_eq!(initial["连载/第二卷"], 1);
        assert_eq!(initial.len(), 3, "库根直属漫画不属于目录行");

        let comics = store.list_comics(0).expect("列表");
        let first = comics
            .iter()
            .find(|comic| comic.file_name == "a.cbz")
            .expect("a.cbz");
        store.set_progress(first.id, 1, false).expect("打开一本");
        let after_one = counts(&store);
        assert_eq!(after_one["连载"], 2);
        assert_eq!(after_one["连载/第一卷"], 1);
        assert_eq!(after_one["连载/第二卷"], 1);

        let second = comics
            .iter()
            .find(|comic| comic.file_name == "b.cbz")
            .expect("b.cbz");
        store.set_progress(second.id, 1, false).expect("再开一本");
        let after_two = counts(&store);
        assert_eq!(after_two["连载"], 1, "父目录仍由第二卷支撑");
        assert_eq!(after_two["连载/第一卷"], 0);
        assert_eq!(after_two["连载/第二卷"], 1);
    }

    /// 目录名排序（用户 2026-10-01 反馈）：按名字的自然序排，日期段的数字按**数值**比较——
    /// `2026-9-4` 在 `2026-9-24` 前面，`2026-10-1` 在最后（不再是字典序）。
    #[test]
    fn list_folders_sorts_siblings_naturally() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        // 日期目录：字典序会把 "2026-10-1" 排到最前、"2026-9-24" 排到 "2026-9-4" 前
        write_cbz(dir.path(), "社保日期/2026-9-4/a.cbz", 1);
        write_cbz(dir.path(), "社保日期/2026-9-24/b.cbz", 1);
        write_cbz(dir.path(), "社保日期/2026-10-1/c.cbz", 1);
        // 纯数字目录：字典序 "10" 会在 "9" 前
        write_cbz(dir.path(), "卷 9/d.cbz", 1);
        write_cbz(dir.path(), "卷 10/e.cbz", 1);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");

        let folders = store.list_folders().expect("目录树");
        let siblings_of = |parent_path: &str| -> Vec<String> {
            let parent_id = folders
                .iter()
                .find(|node| node.path == parent_path)
                .map(|node| node.id)
                .unwrap_or(0);
            folders
                .iter()
                .filter(|node| node.parent_id == parent_id)
                .map(|node| node.name.clone())
                .collect()
        };

        assert_eq!(
            siblings_of("社保日期"),
            vec!["2026-9-4", "2026-9-24", "2026-10-1"],
            "日期目录按数值段排序（2026-9-4 < 2026-9-24 < 2026-10-1）"
        );
        assert_eq!(
            siblings_of(""),
            vec!["卷 9", "卷 10", "社保日期"],
            "顶层目录同样按自然序"
        );
    }

    #[test]
    fn view_counts_track_filters() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "a.cbz", 3);
        write_cbz(dir.path(), "b.cbz", 1);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comics = store.list_comics(0).expect("列表");
        store.set_progress(comics[0].id, 1, false).expect("进度");
        store.set_rating(comics[0].id, 5.0).expect("评分");

        let counts = store.view_counts().expect("计数");
        assert_eq!(counts.all, 2);
        assert_eq!(counts.unread, 1);
        assert_eq!(counts.in_progress, 1);
        assert_eq!(counts.highly_rated, 1);
        assert_eq!(counts.recent, 2);
    }

    #[test]
    fn keeps_empty_directories_and_prunes_vanished_ones() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "连载/第一卷/01.cbz", 1);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        assert_eq!(store.list_folders().expect("目录树").len(), 2);

        std::fs::create_dir_all(dir.path().join("空目录")).expect("建空目录");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("重扫");
        let folders = store.list_folders().expect("目录树");
        let empty = folders
            .iter()
            .find(|node| node.path == "空目录")
            .expect("空目录应保留在树里");
        assert_eq!(empty.total_comic_count, 0);

        // 漫画被移出库 + 磁盘目录消失 → 空目录行被清理
        let comic = store.list_comics(0).expect("列表")[0].clone();
        store.remove_comic(comic.id).expect("移除记录");
        std::fs::remove_dir_all(dir.path().join("连载")).expect("删目录");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("再扫");
        let paths: Vec<String> = store
            .list_folders()
            .expect("目录树")
            .into_iter()
            .map(|node| node.path)
            .collect();
        assert_eq!(paths, vec!["空目录"], "已消失的空目录行应被清理");
    }

    /// 目录行的递归大小（用户 2026-10-10 要求）：含所有子目录的漫画文件合计（字节）。
    #[test]
    fn folder_total_size_is_recursive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        write_cbz(dir.path(), "根目录.cbz", 1);
        write_cbz(dir.path(), "连载/第一卷/01.cbz", 1);
        write_cbz(dir.path(), "连载/第一卷/02.cbz", 1);
        write_cbz(dir.path(), "连载/第二卷/03.cbz", 1);
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        // 文件真实大小随压缩实现变化，测试里直接写确定的字节数
        {
            let connection = store.connection().expect("连接");
            for (path, size) in [
                ("连载/第一卷/01.cbz", 1000_i64),
                ("连载/第一卷/02.cbz", 2000),
                ("连载/第二卷/03.cbz", 500),
                ("根目录.cbz", 7000),
            ] {
                connection
                    .execute(
                        "UPDATE comic SET size_bytes = ?1 WHERE path = ?2",
                        rusqlite::params![size, path],
                    )
                    .expect("设大小");
            }
        }

        let folders = store.list_folders().expect("目录树");
        let size_of = |path: &str| {
            folders
                .iter()
                .find(|node| node.path == path)
                .expect("目录存在")
                .total_size_bytes
        };
        assert_eq!(size_of("连载/第一卷"), 3000, "直属两本合计");
        assert_eq!(size_of("连载/第二卷"), 500);
        assert_eq!(size_of("连载"), 3500, "父目录 = 自己 + 所有子目录");
        // 根目录直属的漫画不属于任何目录行（「全部目录」行由侧栏自己算）
        assert!(
            !folders.iter().any(|node| node.total_size_bytes == 7000),
            "根级漫画不应混进目录行"
        );
    }
}
