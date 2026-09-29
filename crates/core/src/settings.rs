//! 设置存储：JSON 文件读写、损坏恢复、原子写入（见 `docs/03` 第 7 节）。

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::clock::Clock;
use crate::error::AppError;
use crate::fs::{Fs, RealFs};

/// 设置类型必须可序列化、可反序列化并带默认值；`validate` 用于语义校验。
pub trait SettingsSpec: Serialize + DeserializeOwned + Default {
    /// 校验语义合法性；返回 `Err(原因)` 时会被视为损坏并回退默认值。
    fn validate(&self) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    /// 文件不存在，已写入默认设置。
    Created,
    /// 正常读取。
    Loaded,
    /// 文件损坏或非法，已备份并回退默认值。
    Recovered { backup_path: PathBuf },
}

#[derive(Debug, Clone)]
pub struct LoadOutcome<T> {
    pub value: T,
    pub status: LoadStatus,
}

impl<T> LoadOutcome<T> {
    pub fn is_recovered(&self) -> bool {
        matches!(self.status, LoadStatus::Recovered { .. })
    }
}

/// 单个应用设置文件的读写器。
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 读取设置；文件缺失或损坏时返回默认值，并保证磁盘状态可继续使用。
    pub fn load<T: SettingsSpec>(&self) -> Result<LoadOutcome<T>, AppError> {
        let fs = RealFs;
        if !fs.exists(&self.path) {
            let value = T::default();
            self.save(&value)?;
            return Ok(LoadOutcome {
                value,
                status: LoadStatus::Created,
            });
        }

        let bytes = fs.read(&self.path)?;
        match serde_json::from_slice::<T>(&bytes) {
            Ok(value) => match value.validate() {
                Ok(()) => Ok(LoadOutcome {
                    value,
                    status: LoadStatus::Loaded,
                }),
                Err(reason) => self.recover(reason),
            },
            Err(err) => self.recover(err.to_string()),
        }
    }

    /// 原子保存设置（先写临时文件再 rename）。
    pub fn save<T: SettingsSpec>(&self, value: &T) -> Result<(), AppError> {
        let bytes = to_pretty_json(value)?;
        RealFs.write_atomic(&self.path, &bytes)?;
        Ok(())
    }

    /// 损坏文件备份 + 写回默认值。
    fn recover<T: SettingsSpec>(&self, reason: String) -> Result<LoadOutcome<T>, AppError> {
        tracing::warn!(path = %self.path.display(), reason = %reason, "设置文件损坏或非法，回退默认值");
        let backup_path = unique_backup_path(&self.path, crate::clock::SystemClock.now_unix());
        std::fs::rename(&self.path, &backup_path)?;
        let value = T::default();
        self.save(&value)?;
        Ok(LoadOutcome {
            value,
            status: LoadStatus::Recovered { backup_path },
        })
    }

    /// 读取时使用的底层文件系统（测试可注入替身）。
    pub fn with_fs(self, fs: std::sync::Arc<dyn Fs>) -> SettingsStoreWithFs {
        SettingsStoreWithFs { store: self, fs }
    }
}

/// 带注入文件系统的设置读写器。
pub struct SettingsStoreWithFs {
    store: SettingsStore,
    fs: std::sync::Arc<dyn Fs>,
}

impl SettingsStoreWithFs {
    pub fn fs(&self) -> &std::sync::Arc<dyn Fs> {
        &self.fs
    }

    pub fn path(&self) -> &Path {
        self.store.path()
    }
}

/// 备份文件名：`<原名>.corrupt-<unix秒>.json`。
pub fn corrupt_backup_path(path: &Path, now_unix: i64) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(format!(".corrupt-{now_unix}.json"));
    PathBuf::from(os)
}

/// 同一秒内多次损坏时避免覆盖已有备份。
fn unique_backup_path(path: &Path, now_unix: i64) -> PathBuf {
    let base = corrupt_backup_path(path, now_unix);
    if !base.exists() {
        return base;
    }
    for index in 1..1000 {
        let mut os = base.as_os_str().to_os_string();
        os.push(format!(".{index}"));
        let candidate = PathBuf::from(os);
        if !candidate.exists() {
            return candidate;
        }
    }
    base
}

/// 供派生使用的辅助：把设置序列化为带缩进的 JSON 字节。
pub fn to_pretty_json<T: Serialize>(value: &T) -> Result<Vec<u8>, AppError> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    /// 测试用设置类型：验证 `SettingsSpec` 契约（默认值 + 校验）。
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct ExampleSettings {
        language: String,
        prefetch_pages: u8,
    }

    impl Default for ExampleSettings {
        fn default() -> Self {
            Self {
                language: "system".into(),
                prefetch_pages: 2,
            }
        }
    }

    impl SettingsSpec for ExampleSettings {
        fn validate(&self) -> Result<(), String> {
            if self.prefetch_pages > 8 {
                return Err("prefetch_pages 不能超过 8".into());
            }
            Ok(())
        }
    }

    fn store(dir: &Path) -> SettingsStore {
        SettingsStore::new(dir.join("reader").join("settings.json"))
    }

    #[test]
    fn creates_default_file_when_missing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(dir.path());
        let outcome = store.load::<ExampleSettings>().expect("加载失败");
        assert_eq!(outcome.status, LoadStatus::Created);
        assert_eq!(outcome.value, ExampleSettings::default());
        assert!(store.path().exists(), "应写入默认设置文件");
    }

    #[test]
    fn loads_existing_values() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(dir.path());
        std::fs::create_dir_all(store.path().parent().expect("parent")).expect("建目录");
        std::fs::write(store.path(), br#"{"language":"zh-CN","prefetchPages":4}"#)
            .expect("写入失败");

        let outcome = store.load::<ExampleSettings>().expect("加载失败");
        assert_eq!(outcome.status, LoadStatus::Loaded);
        assert_eq!(outcome.value.language, "zh-CN");
        assert_eq!(outcome.value.prefetch_pages, 4);
    }

    #[test]
    fn tolerates_unknown_fields() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(dir.path());
        std::fs::create_dir_all(store.path().parent().expect("parent")).expect("建目录");
        std::fs::write(
            store.path(),
            br#"{"language":"en","prefetchPages":1,"futureOption":true}"#,
        )
        .expect("写入失败");
        let outcome = store.load::<ExampleSettings>().expect("加载失败");
        assert_eq!(outcome.value.language, "en");
    }

    #[test]
    fn recovers_from_corrupt_json_and_backs_up_original() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(dir.path());
        std::fs::create_dir_all(store.path().parent().expect("parent")).expect("建目录");
        std::fs::write(store.path(), b"{not json").expect("写入失败");

        let outcome = store.load::<ExampleSettings>().expect("加载失败");
        match outcome.status {
            LoadStatus::Recovered { backup_path } => {
                assert!(backup_path.exists(), "损坏文件应被备份");
                let backed_up = std::fs::read(&backup_path).expect("读取备份");
                assert_eq!(backed_up, b"{not json");
            }
            other => panic!("期望 Recovered，实际 {other:?}"),
        }
        assert_eq!(outcome.value, ExampleSettings::default());
        let rewritten = std::fs::read(store.path()).expect("默认值应写回");
        assert!(!rewritten.is_empty());
    }

    #[test]
    fn recovers_when_validation_fails() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(dir.path());
        std::fs::create_dir_all(store.path().parent().expect("parent")).expect("建目录");
        std::fs::write(store.path(), br#"{"language":"en","prefetchPages":99}"#).expect("写入失败");

        let outcome = store.load::<ExampleSettings>().expect("加载失败");
        assert!(outcome.is_recovered(), "非法值应触发恢复流程");
        assert_eq!(outcome.value.prefetch_pages, 2);
    }

    #[test]
    fn save_round_trips_and_is_pretty_printed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(dir.path());
        let value = ExampleSettings {
            language: "en".into(),
            prefetch_pages: 3,
        };
        store.save(&value).expect("保存失败");

        let text = std::fs::read_to_string(store.path()).expect("读取失败");
        assert!(text.contains('\n'), "应为格式化输出，便于用户查看/编辑");
        assert!(text.ends_with('\n'), "文件应以换行结尾");

        let loaded = store.load::<ExampleSettings>().expect("加载失败");
        assert_eq!(loaded.value, value);
        assert_eq!(loaded.status, LoadStatus::Loaded);
    }

    #[test]
    fn corrupt_backup_path_shape_is_stable() {
        let path = PathBuf::from("/tmp/settings.json");
        let backup = corrupt_backup_path(&path, 1_700_000_000);
        assert_eq!(
            backup,
            PathBuf::from("/tmp/settings.json.corrupt-1700000000.json")
        );
    }

    #[test]
    fn real_fs_atomic_write_leaves_no_temp_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(dir.path());
        store.save(&ExampleSettings::default()).expect("保存失败");
        let parent = store.path().parent().expect("parent");
        let names: Vec<String> = std::fs::read_dir(parent)
            .expect("列目录")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["settings.json".to_string()]);
    }

    #[test]
    fn with_fs_exposes_injected_filesystem() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(dir.path()).with_fs(std::sync::Arc::new(RealFs));
        assert_eq!(store.path(), dir.path().join("reader/settings.json"));
        assert!(store.fs().exists(dir.path().parent().expect("parent")));
    }
}
