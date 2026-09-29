//! 应用数据/缓存路径规则（见 `docs/03-data-model.md` 第 1.2 节）。

use std::path::{Path, PathBuf};

/// 应用数据根目录名。
pub const APP_DIR_NAME: &str = "ComicSuite";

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

/// 当前用户的实际数据根目录（macOS: ~/Library/Application Support/ComicSuite）。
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
        assert_eq!(
            app_data_root(&base()),
            PathBuf::from("/tmp/base/ComicSuite")
        );
    }

    #[test]
    fn cache_root_appends_app_dir() {
        assert_eq!(
            app_cache_root(&base()),
            PathBuf::from("/tmp/base/ComicSuite")
        );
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
