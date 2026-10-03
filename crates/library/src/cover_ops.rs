//! 封面管理与缓存维护（见 `docs/05` LIB-07 / LIB-22）。
//!
//! 唯一写入方：本模块（`comic_info` 的 `cover_page` / `cover_file` / `cover_stamp` /
//! `cover_attempts` 与 `cache/thumbs/` 下的缩略图文件）。
//! 消费方：书库应用的信息面板、`cover://` 协议与扫描入库（`ingest` 写入首次封面）。

use crate::cover::{
    cover_relative_path, extract_cover_at, remove_other_versions, write_custom_cover,
};
use crate::error::LibraryError;
use crate::store::LibraryStore;

/// 封面缓存统计（信息面板展示与「清理缓存」确认文案用）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverCacheStats {
    pub files: u32,
    pub bytes: u64,
}

impl LibraryStore {
    /// 把第 `page`（1 起）设为封面页并生成新版本缩略图（`coverStamp` 递增）。
    ///
    /// `pdfium_library`：PDF 需要 pdfium 动态库路径（`docs/16` P0），其它格式忽略。
    pub fn set_cover_page(
        &self,
        comic_id: i64,
        page: u32,
        pdfium_library: Option<&std::path::Path>,
    ) -> Result<(), LibraryError> {
        let (relative, hash, _cover_page, stamp) = self.comic_cover_state(comic_id)?;
        let absolute = self.root().join(&relative);
        let next_stamp = stamp + 1;
        let written = extract_cover_at(
            &absolute,
            &self.cover_dir(),
            &hash,
            page,
            next_stamp,
            pdfium_library,
        )?;
        let keep = file_name_of(&written);
        remove_other_versions(&self.cover_dir(), &hash, &keep);
        self.set_cover_page_record(comic_id, page)?;
        self.set_cover_state(
            comic_id,
            Some(&cover_relative_path(&hash, next_stamp)),
            next_stamp,
            0,
        )?;
        self.set_cover_custom(comic_id, false)?;
        Ok(())
    }

    /// 用任意图片字节作为封面（自定义封面，同样递增版本号）。
    pub fn set_custom_cover(&self, comic_id: i64, image_bytes: &[u8]) -> Result<(), LibraryError> {
        let (_relative, hash, _cover_page, stamp) = self.comic_cover_state(comic_id)?;
        let next_stamp = stamp + 1;
        let written = write_custom_cover(&self.cover_dir(), &hash, image_bytes, next_stamp)?;
        let keep = file_name_of(&written);
        remove_other_versions(&self.cover_dir(), &hash, &keep);
        self.set_cover_state(
            comic_id,
            Some(&cover_relative_path(&hash, next_stamp)),
            next_stamp,
            0,
        )?;
        self.set_cover_custom(comic_id, true)?;
        Ok(())
    }

    /// 重置为按 `cover_page` 生成的默认封面（默认第 1 页）。
    pub fn reset_cover(
        &self,
        comic_id: i64,
        pdfium_library: Option<&std::path::Path>,
    ) -> Result<(), LibraryError> {
        let (_relative, _hash, cover_page, _stamp) = self.comic_cover_state(comic_id)?;
        self.set_cover_page(comic_id, cover_page.max(1), pdfium_library)
    }

    /// 封面缓存占用（文件数与字节数）。
    pub fn cover_cache_stats(&self) -> Result<CoverCacheStats, LibraryError> {
        let mut stats = CoverCacheStats::default();
        let dir = self.cover_dir();
        if !dir.is_dir() {
            return Ok(stats);
        }
        for entry in walkdir::WalkDir::new(&dir)
            .into_iter()
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_file() {
                continue;
            }
            stats.files += 1;
            stats.bytes += entry.metadata().map(|meta| meta.len()).unwrap_or(0);
        }
        Ok(stats)
    }

    /// 清理封面缓存：删除缩略图文件并清空 `cover_file`（下次扫描会重新生成），返回删除文件数。
    pub fn clear_cover_cache(&self) -> Result<u32, LibraryError> {
        let stats = self.cover_cache_stats()?;
        let dir = self.cover_dir();
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
            std::fs::create_dir_all(&dir)?;
        }
        let connection = self.connection()?;
        connection.execute(
            "UPDATE comic_info SET cover_file = NULL, cover_attempts = 0",
            [],
        )?;
        tracing::info!(files = stats.files, bytes = stats.bytes, "已清理封面缓存");
        Ok(stats.files)
    }
}

fn file_name_of(path: &std::path::Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cover::cover_relative_path;
    use std::io::Write;

    fn seeded_with_colored_pages() -> (tempfile::TempDir, LibraryStore, i64) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LibraryStore::create(dir.path(), "测试库").expect("建库");
        let path = dir.path().join("book.cbz");
        let file = std::fs::File::create(&path).expect("创建");
        let mut writer = zip::ZipWriter::new(file);
        for (index, color) in [(1u32, [255u8, 0, 0]), (2, [0, 255, 0])] {
            writer
                .start_file(
                    format!("{index:03}.png"),
                    zip::write::SimpleFileOptions::default(),
                )
                .expect("条目");
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(40, 60, image::Rgba([color[0], color[1], color[2], 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("编码");
            writer.write_all(&png).expect("写图片");
        }
        writer.finish().expect("收尾");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
        let comic_id = store.list_comics(1).expect("列表")[0].id;
        (dir, store, comic_id)
    }

    #[test]
    fn cover_cache_uses_bucketed_stamped_paths() {
        let (_dir, store, comic_id) = seeded_with_colored_pages();
        let (_, hash, _, _) = store.comic_cover_state(comic_id).expect("状态");
        let expected = store.cover_dir().join(cover_relative_path(&hash, 0));
        assert!(expected.exists(), "初次封面应落在 <前2位>/<hash>-0.jpg");
        assert_eq!(
            store.list_comics(1).expect("列表")[0].cover_file.as_deref(),
            Some(cover_relative_path(&hash, 0).as_str())
        );
    }

    #[test]
    fn changing_cover_page_bumps_stamp_and_removes_old_file() {
        let (_dir, store, comic_id) = seeded_with_colored_pages();
        let (_, hash, _, _) = store.comic_cover_state(comic_id).expect("状态");
        let old_file = store.cover_dir().join(cover_relative_path(&hash, 0));
        let before = std::fs::read(&old_file).expect("读旧封面");

        store
            .set_cover_page(comic_id, 2, None)
            .expect("设为第 2 页");

        let row = store.list_comics(1).expect("列表")[0].clone();
        assert_eq!(row.cover_page, 2);
        assert_eq!(row.cover_stamp, 1, "换封面页应递增版本号");
        let new_file = store.cover_dir().join(cover_relative_path(&hash, 1));
        assert!(new_file.exists(), "新版本封面应存在");
        assert!(!old_file.exists(), "旧版本文件应被清理");
        assert_ne!(before, std::fs::read(&new_file).expect("读新封面"));
    }

    #[test]
    fn custom_cover_and_reset_bump_stamp_each_time() {
        let (_dir, store, comic_id) = seeded_with_colored_pages();
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(120, 180, image::Rgba([0, 0, 255, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");

        store.set_custom_cover(comic_id, &png).expect("自定义封面");
        assert_eq!(store.list_comics(1).expect("列表")[0].cover_stamp, 1);
        assert!(store.list_comics(1).expect("列表")[0].cover_file.is_some());

        store.reset_cover(comic_id, None).expect("重置封面");
        let row = store.list_comics(1).expect("列表")[0].clone();
        assert_eq!(row.cover_page, 1, "重置后回到第 1 页");
        assert_eq!(row.cover_stamp, 2);
    }

    #[test]
    fn scan_regenerates_missing_cover_but_stops_after_three_failures() {
        let (_dir, store, comic_id) = seeded_with_colored_pages();
        let (_, hash, _, _) = store.comic_cover_state(comic_id).expect("状态");

        // 清理缓存（cover_file 置空、attempts 归零）后重扫未变化的文件 → 补生成
        store.clear_cover_cache().expect("清理缓存");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("重扫");
        let row = store.list_comics(1).expect("列表")[0].clone();
        assert!(row.cover_file.is_some(), "缺封面时应补生成");
        assert_eq!(row.cover_stamp, 1, "补生成也应递增版本号");

        // 手工制造 3 次失败：再清理缓存并把 attempts 设为 3 → 不再重试
        store.clear_cover_cache().expect("清理缓存");
        store
            .connection()
            .expect("连接")
            .execute(
                "UPDATE comic_info SET cover_attempts = 3 WHERE hash = ?1",
                [&hash],
            )
            .expect("设置失败次数");
        crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("再扫");
        let row = store.list_comics(1).expect("列表")[0].clone();
        assert!(row.cover_file.is_none(), "达到重试上限后不应再生成");
    }

    #[test]
    fn reports_cache_size_and_clears_it() {
        let (_dir, store, _comic_id) = seeded_with_colored_pages();
        let stats = store.cover_cache_stats().expect("缓存统计");
        assert_eq!(stats.files, 1);
        assert!(stats.bytes > 0);

        assert_eq!(store.clear_cover_cache().expect("清理缓存"), 1);
        assert_eq!(store.cover_cache_stats().expect("统计").files, 0);
        assert!(
            store.list_comics(1).expect("列表")[0].cover_file.is_none(),
            "清理后库记录应标记为无封面，便于下次扫描重建"
        );
    }
}
