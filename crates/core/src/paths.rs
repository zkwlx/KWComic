//! 应用数据/缓存路径规则（见 `docs/03-data-model.md` 第 1.2 节）。

use std::path::{Path, PathBuf};

/// 应用数据根目录名（`~/Library/Application Support/KWComic`、`~/Library/Caches/KWComic`）。
pub const APP_DIR_NAME: &str = "KWComic";

/// 改名前的数据根目录名（2026-10-01 从 `ComicSuite` 改成 `KWComic`）。
pub const LEGACY_APP_DIR_NAME: &str = "ComicSuite";

/// 把改名前的数据 / 缓存目录一次性搬到新名字下（新目录已存在时什么都不做）。
///
/// 只做**同盘 rename**（快且原子）；失败只记日志、不阻塞启动——最坏情况是设置/库注册表回到默认值，
/// 库本身仍在磁盘上，重新「打开库 / 新建库」即可（库内元数据目录另有同样的改名迁移）。
pub fn migrate_legacy_app_dirs() {
    let mut bases: Vec<PathBuf> = Vec::new();
    if let Some(base) = dirs::data_dir() {
        bases.push(base);
    }
    if let Some(base) = dirs::cache_dir() {
        bases.push(base);
    }
    for base in bases {
        migrate_legacy_app_dir_in(&base);
    }
}

/// [`migrate_legacy_app_dirs`] 的单目录版本（`base` = 平台数据/缓存目录本身）。
pub fn migrate_legacy_app_dir_in(base: &Path) {
    let legacy = base.join(LEGACY_APP_DIR_NAME);
    let current = base.join(APP_DIR_NAME);
    if !legacy.is_dir() || current.exists() {
        return;
    }
    match std::fs::rename(&legacy, &current) {
        Ok(()) => tracing::info!(
            from = %legacy.display(),
            to = %current.display(),
            "已把旧数据目录改名到新名字"
        ),
        Err(error) => tracing::warn!(
            from = %legacy.display(),
            to = %current.display(),
            %error,
            "旧数据目录改名失败（按新目录重新初始化）"
        ),
    }
}

/// 由"平台数据目录"推导出应用数据根目录。
pub fn app_data_root(base: &Path) -> PathBuf {
    base.join(APP_DIR_NAME)
}

/// 由"平台缓存目录"推导出应用缓存根目录。
pub fn app_cache_root(base: &Path) -> PathBuf {
    base.join(APP_DIR_NAME)
}

pub fn reader_settings_path(data_root: &Path) -> PathBuf {
    data_root.join("reader").join("settings.json")
}

pub fn library_settings_path(data_root: &Path) -> PathBuf {
    data_root.join("library").join("settings.json")
}

pub fn reader_state_db_path(data_root: &Path) -> PathBuf {
    data_root.join("reader").join("reader-state.db")
}

/// 阅读器磁盘交付缓存的文件目录（系统缓存目录下，系统可在磁盘紧张时清理）。
pub fn reader_page_cache_dir(cache_root: &Path) -> PathBuf {
    cache_root.join("reader").join("pages")
}

/// 磁盘交付缓存的索引库（与页文件同目录，便于整体清空）。
pub fn reader_page_cache_db_path(cache_root: &Path) -> PathBuf {
    cache_root.join("reader").join("page-cache.db")
}

pub fn libraries_registry_path(data_root: &Path) -> PathBuf {
    data_root.join("library").join("libraries.json")
}

pub fn ipc_socket_path(data_root: &Path, app: &str) -> PathBuf {
    data_root.join(app).join(format!("ipc-{app}.sock"))
}

pub fn logs_dir(data_root: &Path) -> PathBuf {
    data_root.join("logs")
}

/// 当前用户的实际数据根目录（macOS: ~/Library/Application Support/KWComic）。
pub fn default_app_data_root() -> Option<PathBuf> {
    dirs::data_dir().map(|base| app_data_root(&base))
}

/// 当前用户的实际缓存根目录。
pub fn default_app_cache_root() -> Option<PathBuf> {
    dirs::cache_dir().map(|base| app_cache_root(&base))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> PathBuf {
        PathBuf::from("/tmp/base")
    }

    #[test]
    fn data_root_appends_app_dir() {
        assert_eq!(app_data_root(&base()), PathBuf::from("/tmp/base/KWComic"));
    }

    #[test]
    fn cache_root_appends_app_dir() {
        assert_eq!(app_cache_root(&base()), PathBuf::from("/tmp/base/KWComic"));
    }

    #[test]
    fn legacy_data_dir_is_migrated_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let legacy = dir.path().join(LEGACY_APP_DIR_NAME);
        std::fs::create_dir_all(legacy.join("library")).expect("建旧目录");
        std::fs::write(legacy.join("library/libraries.json"), "{}").expect("写文件");

        migrate_legacy_app_dir_in(dir.path());
        let current = dir.path().join(APP_DIR_NAME);
        assert!(
            current.join("library/libraries.json").is_file(),
            "内容应搬过来"
        );
        assert!(!legacy.exists(), "旧目录应消失");

        // 再跑一次：新目录已在，什么都不做（不报错、不覆盖）
        std::fs::write(current.join("marker"), "keep").expect("写标记");
        migrate_legacy_app_dir_in(dir.path());
        assert!(current.join("marker").is_file());
    }

    #[test]
    fn per_app_paths_match_documented_layout() {
        let root = app_data_root(&base());
        assert_eq!(
            reader_settings_path(&root),
            root.join("reader/settings.json")
        );
        assert_eq!(
            library_settings_path(&root),
            root.join("library/settings.json")
        );
        assert_eq!(
            reader_state_db_path(&root),
            root.join("reader/reader-state.db")
        );
        assert_eq!(reader_page_cache_dir(&base()), base().join("reader/pages"));
        assert_eq!(
            reader_page_cache_db_path(&base()),
            base().join("reader/page-cache.db")
        );
        assert_eq!(
            libraries_registry_path(&root),
            root.join("library/libraries.json")
        );
        assert_eq!(
            ipc_socket_path(&root, "reader"),
            root.join("reader/ipc-reader.sock")
        );
        assert_eq!(logs_dir(&root), root.join("logs"));
    }

    #[test]
    fn default_roots_end_with_app_dir() {
        let data = default_app_data_root().expect("应能解析数据目录");
        assert!(data.ends_with(APP_DIR_NAME));
        let cache = default_app_cache_root().expect("应能解析缓存目录");
        assert!(cache.ends_with(APP_DIR_NAME));
    }
}
