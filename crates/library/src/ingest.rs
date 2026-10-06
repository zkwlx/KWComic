//! 单本漫画入库与内容刷新（见 `docs/05` LIB-02/LIB-03/LIB-04）。
//!
//! 数据来源：磁盘上的漫画文件（扫描器或“强制重扫”入口传入路径）。
//! 唯一写入方：本模块（`comic` / `comic_info` 两张表的写入；`folder` 表由 `folder` 模块负责）。
//! 消费方：`scan::scan_library`（增量扫描）与 `scan::rescan_comic`（强制重扫）。

use std::path::Path;

use comic_archive::content_hash;
use comic_core::clock::Clock;

use crate::cover::{cover_relative_path, extract_cover_at};
use crate::error::LibraryError;
use crate::metadata::{apply_filename_hints, merge_source_metadata, read_metadata};
use crate::store::LibraryStore;

/// 单次入库的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Upsert {
    Added,
    Updated,
    Unchanged,
}

/// 读取文件的 `(size, mtime 秒)`；读不到时返回 `(0, 0)`（随后入库会按失败处理）。
pub(crate) fn file_stamp(path: &Path) -> (i64, i64) {
    let metadata = std::fs::metadata(path).ok();
    let size_bytes = metadata.as_ref().map(|meta| meta.len()).unwrap_or(0) as i64;
    let mtime = metadata
        .as_ref()
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    (size_bytes, mtime)
}

/// 新增 / 内容变化后刷新 / 未变化跳过。
pub(crate) fn ingest_comic(
    store: &LibraryStore,
    root: &Path,
    path: &Path,
    extract_covers: bool,
    pdfium_library: Option<&Path>,
) -> Result<Upsert, LibraryError> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| LibraryError::Invalid("文件不在库根目录内".to_string()))?
        .to_string_lossy()
        .to_string();

    let (size_bytes, mtime) = file_stamp(path);
    let existing: Option<(i64, i64, i64, i64)> = {
        let connection = store.connection()?;
        connection
            .query_row(
                "SELECT id, size_bytes, mtime, comic_info_id FROM comic WHERE path = ?1",
                [&relative],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .ok()
    };
    if let Some((comic_id, stored_size, stored_mtime, comic_info_id)) = existing {
        // 大小与修改时间都没变 → 内容视为未变（见 docs/05 LIB-03）
        if stored_size == size_bytes && stored_mtime == mtime {
            // 封面缺失且未达失败上限时补生成（LIB-07 的重试规则）
            retry_missing_cover(store, path, comic_info_id, extract_covers, pdfium_library)?;
            return Ok(Upsert::Unchanged);
        }
        refresh_comic(
            store,
            path,
            RefreshRequest {
                comic_id,
                comic_info_id,
                size_bytes,
                mtime,
                extract_covers,
                pdfium_library,
            },
        )?;
        return Ok(Upsert::Updated);
    }

    let hash = content_hash(path)?;
    let (page_count, source_metadata) = {
        let source = comic_archive::open_source_with_pdfium(path, pdfium_library, None)?;
        (source.page_count() as u32, source.metadata())
    };

    // 首次入库：第 0 版封面；失败时记录 attempts（≥3 后由扫描跳过，见 LIB-07）
    let mut cover_attempts = 0_i64;
    let cover_file = if extract_covers {
        match extract_cover_at(path, &store.cover_dir(), &hash, 1, 0, pdfium_library) {
            Ok(_) => Some(cover_relative_path(&hash, 0)),
            Err(err) => {
                tracing::warn!(path = %path.display(), error = %err, "封面提取失败");
                cover_attempts = 1;
                None
            }
        }
    } else {
        None
    };

    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("未命名")
        .to_string();
    // 文件内嵌元数据（PDF Info 字典）补 ComicInfo.xml 的空字段（`docs/03` 第 4 节）；
    // 都空着的 series / number / volume 再用文件名启发式补（`docs/05` LIB-03 第 3 步）
    let mut metadata = read_metadata(path).unwrap_or_default();
    merge_source_metadata(&mut metadata, &source_metadata);
    apply_filename_hints(&mut metadata, &file_name);
    let folder_id = {
        let connection = store.connection()?;
        let parent = relative
            .rsplit_once('/')
            .map(|(parent, _)| parent)
            .unwrap_or("");
        crate::folder::ensure_folder(&connection, parent)?
    };

    let now = comic_core::clock::SystemClock.now_unix();

    let connection = store.connection()?;
    connection.execute(
        "INSERT INTO comic_info
             (hash, num_pages, cover_page, cover_file, title, series, number, volume,
              writer, publisher, year, genre, summary, count, alternate_series,
              alternate_number, alternate_count, notes, penciller, inker, colorist,
              letterer, cover_artist, editor, month, day, imprint, format, web,
              language_iso, black_and_white, characters, teams, locations, scan_information,
              story_arc, series_group, age_rating, community_rating, main_character_or_team,
              review, cover_attempts, added)
         VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                 ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25,
                 ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38,
                 ?39, ?40, ?41, ?42)
         ON CONFLICT(hash) DO UPDATE SET
             num_pages = excluded.num_pages,
             title = excluded.title,
             series = excluded.series,
             number = excluded.number,
             volume = excluded.volume,
             writer = excluded.writer,
             publisher = excluded.publisher,
             year = excluded.year,
             genre = excluded.genre,
             summary = excluded.summary,
             count = excluded.count,
             alternate_series = excluded.alternate_series,
             alternate_number = excluded.alternate_number,
             alternate_count = excluded.alternate_count,
             notes = excluded.notes,
             penciller = excluded.penciller,
             inker = excluded.inker,
             colorist = excluded.colorist,
             letterer = excluded.letterer,
             cover_artist = excluded.cover_artist,
             editor = excluded.editor,
             month = excluded.month,
             day = excluded.day,
             imprint = excluded.imprint,
             format = excluded.format,
             web = excluded.web,
             language_iso = excluded.language_iso,
             black_and_white = excluded.black_and_white,
             characters = excluded.characters,
             teams = excluded.teams,
             locations = excluded.locations,
             scan_information = excluded.scan_information,
             story_arc = excluded.story_arc,
             series_group = excluded.series_group,
             age_rating = excluded.age_rating,
             community_rating = excluded.community_rating,
             main_character_or_team = excluded.main_character_or_team,
             review = excluded.review",
        rusqlite::params![
            hash,
            i64::from(page_count),
            cover_file,
            metadata.title,
            metadata.series,
            metadata.number,
            metadata.volume,
            metadata.writer,
            metadata.publisher,
            metadata.year,
            metadata.genre,
            metadata.summary,
            metadata.count,
            metadata.alternate_series,
            metadata.alternate_number,
            metadata.alternate_count,
            metadata.notes,
            metadata.penciller,
            metadata.inker,
            metadata.colorist,
            metadata.letterer,
            metadata.cover_artist,
            metadata.editor,
            metadata.month,
            metadata.day,
            metadata.imprint,
            metadata.format,
            metadata.web,
            metadata.language_iso,
            metadata.black_and_white,
            metadata.characters,
            metadata.teams,
            metadata.locations,
            metadata.scan_information,
            metadata.story_arc,
            metadata.series_group,
            metadata.age_rating,
            metadata.community_rating,
            metadata.main_character_or_team,
            metadata.review,
            cover_attempts,
            now
        ],
    )?;
    let comic_info_id: i64 = connection.query_row(
        "SELECT id FROM comic_info WHERE hash = ?1",
        [&hash],
        |row| row.get(0),
    )?;
    connection.execute(
        "INSERT INTO comic (parent_id, comic_info_id, file_name, path, size_bytes, mtime, added)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![
            folder_id,
            comic_info_id,
            file_name,
            relative,
            size_bytes,
            mtime,
            now
        ],
    )?;
    Ok(Upsert::Added)
}

/// 文件未变化但封面缺失时的补生成（含失败重试上限 3 次）。
fn retry_missing_cover(
    store: &LibraryStore,
    path: &Path,
    comic_info_id: i64,
    extract_covers: bool,
    pdfium_library: Option<&Path>,
) -> Result<(), LibraryError> {
    if !extract_covers {
        return Ok(());
    }
    let (cover_file, cover_stamp, cover_attempts): (Option<String>, i64, i64) = {
        let connection = store.connection()?;
        connection.query_row(
            "SELECT cover_file, cover_stamp, cover_attempts FROM comic_info WHERE id = ?1",
            [comic_info_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?
    };
    if cover_file.is_some() || cover_attempts >= 3 {
        return Ok(());
    }
    let hash = content_hash(path)?;
    let cover_page: u32 = {
        let connection = store.connection()?;
        connection.query_row(
            "SELECT cover_page FROM comic_info WHERE id = ?1",
            [comic_info_id],
            |row| row.get::<_, i64>(0),
        )? as u32
    };
    let next_stamp = cover_stamp + 1;
    match extract_cover_at(
        path,
        &store.cover_dir(),
        &hash,
        cover_page.max(1),
        next_stamp,
        pdfium_library,
    ) {
        Ok(_) => {
            let connection = store.connection()?;
            connection.execute(
                "UPDATE comic_info SET cover_file = ?1, cover_stamp = ?2, cover_attempts = 0 WHERE id = ?3",
                rusqlite::params![cover_relative_path(&hash, next_stamp), next_stamp, comic_info_id],
            )?;
        }
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "封面补生成失败");
            let connection = store.connection()?;
            connection.execute(
                "UPDATE comic_info SET cover_attempts = cover_attempts + 1 WHERE id = ?1",
                [comic_info_id],
            )?;
        }
    }
    Ok(())
}

/// 按磁盘现状刷新单本漫画（供“强制重扫”入口使用，忽略 size/mtime 是否变化）。
pub(crate) fn refresh_from_disk(
    store: &LibraryStore,
    path: &Path,
    comic_id: i64,
    comic_info_id: i64,
    pdfium_library: Option<&Path>,
) -> Result<(), LibraryError> {
    let (size_bytes, mtime) = file_stamp(path);
    refresh_comic(
        store,
        path,
        RefreshRequest {
            comic_id,
            comic_info_id,
            size_bytes,
            mtime,
            extract_covers: true,
            pdfium_library,
        },
    )
}

/// [`refresh_comic`] 的入参：文件戳 + 封面选项 + pdfium 路径（避免 8 个位置参数）。
struct RefreshRequest<'a> {
    comic_id: i64,
    comic_info_id: i64,
    size_bytes: i64,
    mtime: i64,
    extract_covers: bool,
    pdfium_library: Option<&'a Path>,
}

/// 文件内容变化后刷新：只更新内容事实（页数/封面/元数据/大小/时间），**保留用户状态**。
fn refresh_comic(
    store: &LibraryStore,
    path: &Path,
    request: RefreshRequest<'_>,
) -> Result<(), LibraryError> {
    let RefreshRequest {
        comic_id,
        comic_info_id,
        size_bytes,
        mtime,
        extract_covers,
        pdfium_library,
    } = request;
    let hash = content_hash(path)?;
    let (page_count, source_metadata) = {
        let source = comic_archive::open_source_with_pdfium(path, pdfium_library, None)?;
        (source.page_count() as u32, source.metadata())
    };
    let mut metadata = read_metadata(path).unwrap_or_default();
    merge_source_metadata(&mut metadata, &source_metadata);
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("未命名");
    apply_filename_hints(&mut metadata, file_name);

    let (cover_page, cover_stamp, cover_attempts): (u32, i64, i64) = {
        let connection = store.connection()?;
        connection.query_row(
            "SELECT cover_page, cover_stamp, cover_attempts FROM comic_info WHERE id = ?1",
            [comic_info_id],
            |row| Ok((row.get::<_, i64>(0)? as u32, row.get(1)?, row.get(2)?)),
        )?
    };
    // 失败重试上限 3 次（LIB-07）；手动“重新生成封面”会通过 set_cover_page 清零
    let cover_file = if extract_covers && cover_attempts < 3 {
        let page = cover_page.max(1).min(page_count.max(1));
        let next_stamp = cover_stamp + 1;
        match extract_cover_at(
            path,
            &store.cover_dir(),
            &hash,
            page,
            next_stamp,
            pdfium_library,
        ) {
            Ok(_) => Some(cover_relative_path(&hash, next_stamp)),
            Err(err) => {
                tracing::warn!(path = %path.display(), error = %err, "刷新封面失败");
                None
            }
        }
    } else {
        None
    };

    let connection = store.connection()?;
    // 内容哈希用于阅读器进度回写匹配；内容变化后必须跟着更新。
    // 同一 comic_info 被多本漫画共享（同哈希）时不动，避免影响另一条记录（内容级去重见 M5）。
    let hash_shared: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM comic WHERE comic_info_id = ?1 AND id != ?2)",
        rusqlite::params![comic_info_id, comic_id],
        |row| row.get(0),
    )?;
    if !hash_shared {
        let hash_taken: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM comic_info WHERE hash = ?1 AND id != ?2)",
            rusqlite::params![hash, comic_info_id],
            |row| row.get(0),
        )?;
        if !hash_taken {
            connection.execute(
                "UPDATE comic_info SET hash = ?1 WHERE id = ?2",
                rusqlite::params![hash, comic_info_id],
            )?;
        } else {
            tracing::warn!(comic_id, "新哈希已被其它记录占用，保留旧哈希");
        }
    }
    // 用户手工编辑过的记录：扫描只刷新页数与封面，不再用文件内元数据覆盖（LIB-20）
    let edited: i64 = connection
        .query_row(
            "SELECT edited FROM comic_info WHERE id = ?1",
            [comic_info_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if edited != 0 {
        connection.execute(
            "UPDATE comic_info SET
                 num_pages = ?1, cover_file = COALESCE(?2, cover_file),
                 cover_stamp = CASE WHEN ?2 IS NULL THEN cover_stamp ELSE ?3 END,
                 cover_attempts = CASE WHEN ?2 IS NULL THEN cover_attempts + 1 ELSE 0 END
             WHERE id = ?4",
            rusqlite::params![
                i64::from(page_count),
                cover_file,
                cover_stamp + 1,
                comic_info_id
            ],
        )?;
        tracing::debug!(comic_id, "元数据已被手工编辑，扫描跳过覆盖");
        connection.execute(
            "UPDATE comic SET size_bytes = ?1, mtime = ?2 WHERE id = ?3",
            rusqlite::params![size_bytes, mtime, comic_id],
        )?;
        return Ok(());
    }
    connection.execute(
        "UPDATE comic_info SET
             num_pages = ?1, title = ?2, series = ?3, number = ?4, volume = ?5,
             writer = ?6, publisher = ?7, year = ?8, genre = ?9,
             count = ?10, alternate_series = ?11, alternate_number = ?12,
             alternate_count = ?13, notes = ?14, penciller = ?15, inker = ?16,
             colorist = ?17, letterer = ?18, cover_artist = ?19, editor = ?20,
             summary = ?21, cover_file = COALESCE(?22, cover_file),
             cover_stamp = CASE WHEN ?22 IS NULL THEN cover_stamp ELSE ?24 END,
             cover_attempts = CASE WHEN ?22 IS NULL THEN cover_attempts + 1 ELSE 0 END
         WHERE id = ?23",
        rusqlite::params![
            i64::from(page_count),
            metadata.title,
            metadata.series,
            metadata.number,
            metadata.volume,
            metadata.writer,
            metadata.publisher,
            metadata.year,
            metadata.genre,
            metadata.count,
            metadata.alternate_series,
            metadata.alternate_number,
            metadata.alternate_count,
            metadata.notes,
            metadata.penciller,
            metadata.inker,
            metadata.colorist,
            metadata.letterer,
            metadata.cover_artist,
            metadata.editor,
            metadata.summary,
            cover_file,
            comic_info_id,
            cover_stamp + 1
        ],
    )?;
    connection.execute(
        "UPDATE comic SET size_bytes = ?1, mtime = ?2 WHERE id = ?3",
        rusqlite::params![size_bytes, mtime, comic_id],
    )?;
    tracing::info!(comic_id, pages = page_count, "文件内容变化，已刷新库记录");
    Ok(())
}
