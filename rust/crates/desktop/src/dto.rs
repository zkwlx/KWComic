//! 库领域对象 → IPC DTO 的共享转换（书库应用与 M7 的 HTTP 服务器共用）。
//!
//! 数据来源：`comic-library-core` 的查询结果；消费方：`apps/library` 的 Tauri 命令与 `apps/server` 的路由。
//! 放在这里而不是各自实现：同一份映射只允许有一个家（见 AGENTS.md 的「模块化设计」）。

use comic_ipc::{ComicRowDto, LibraryInfoDto};
use comic_library_core::{ComicRow, LibraryInfo};

pub fn comic_row_dto(row: ComicRow) -> ComicRowDto {
    ComicRowDto {
        id: row.id,
        file_name: row.file_name,
        path: row.path,
        page_count: row.page_count,
        has_cover: row.cover_file.is_some(),
        title: row.title,
        series: row.series,
        number: row.number,
        writer: row.writer,
        publisher: row.publisher,
        year: row.year,
        read: row.read,
        current_page: row.current_page,
        rating: row.rating,
        cover_page: row.cover_page,
        cover_stamp: row.cover_stamp,
        missing: row.missing,
        favorite: row.favorite,
        size_bytes: row.size_bytes,
        added_at: row.added_at,
        type_id: row.type_id,
    }
}

pub fn comic_rows_dto(rows: Vec<ComicRow>) -> Vec<ComicRowDto> {
    rows.into_iter().map(comic_row_dto).collect()
}

pub fn library_info_dto(info: LibraryInfo) -> LibraryInfoDto {
    LibraryInfoDto {
        name: info.name,
        root_path: info.root_path,
        comic_count: info.comic_count,
        folder_count: info.folder_count,
    }
}
