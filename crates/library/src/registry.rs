//! 库注册表 `libraries.json`（见 `docs/05` LIB-36、`docs/03` 第 1.2 节）。
//!
//! 唯一写入方：本模块（应用数据目录里的 `library/libraries.json`）。
//! 消费方：书库应用的库切换下拉与「重命名 / 移除 / 重新定位」入口。
//! 容错：文件缺失或损坏 → 视为空表（损坏内容原样备份为 `.bak`，不吞掉用户数据）。

use std::path::{Path, PathBuf};

use crate::error::LibraryError;

/// 注册表里的一条库记录。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryEntry {
    pub name: String,
    /// 库根目录绝对路径（唯一键）。
    pub path: String,
    pub last_opened_at: i64,
}

/// `libraries.json` 的内存视图。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRegistryFile {
    pub libraries: Vec<LibraryEntry>,
}

/// 库注册表（读写 `libraries.json`）。
#[derive(Debug, Clone)]
pub struct LibraryRegistry {
    file: PathBuf,
    libraries: Vec<LibraryEntry>,
}

impl LibraryRegistry {
    /// 读取注册表；文件不存在或损坏时返回空表（损坏内容备份为 `.bak`）。
    pub fn load(file: impl Into<PathBuf>) -> Self {
        let file = file.into();
        let libraries = match std::fs::read_to_string(&file) {
            Ok(raw) => match serde_json::from_str::<LibraryRegistryFile>(&raw) {
                Ok(parsed) => parsed.libraries,
                Err(err) => {
                    tracing::warn!(path = %file.display(), error = %err, "库注册表损坏，已备份并重建");
                    let backup = file.with_extension("json.bak");
                    let _ = std::fs::write(&backup, raw);
                    Vec::new()
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(err) => {
                tracing::warn!(path = %file.display(), error = %err, "库注册表读取失败，按空表处理");
                Vec::new()
            }
        };
        Self { file, libraries }
    }

    /// 按最近打开时间倒序列出。
    pub fn list(&self) -> Vec<LibraryEntry> {
        let mut libraries = self.libraries.clone();
        libraries.sort_by(|left, right| {
            right
                .last_opened_at
                .cmp(&left.last_opened_at)
                .then_with(|| left.path.cmp(&right.path))
        });
        libraries
    }

    /// 新增或更新一条记录（按路径匹配），并写入磁盘。
    pub fn upsert(
        &mut self,
        path: impl AsRef<Path>,
        name: &str,
        now_unix: i64,
    ) -> Result<(), LibraryError> {
        let path = path.as_ref().to_string_lossy().to_string();
        match self.libraries.iter_mut().find(|entry| entry.path == path) {
            Some(entry) => {
                entry.name = name.to_string();
                entry.last_opened_at = now_unix;
            }
            None => self.libraries.push(LibraryEntry {
                name: name.to_string(),
                path,
                last_opened_at: now_unix,
            }),
        }
        self.save()
    }

    /// 重命名（只改显示名，不动磁盘目录）。
    pub fn rename(&mut self, path: &str, name: &str) -> Result<(), LibraryError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(LibraryError::Invalid("库名不能为空".to_string()));
        }
        self.entry_mut(path)?.name = name.to_string();
        self.save()
    }

    /// 从注册表移除（不删除磁盘上的库文件）。
    pub fn remove(&mut self, path: &str) -> Result<(), LibraryError> {
        let before = self.libraries.len();
        self.libraries.retain(|entry| entry.path != path);
        if self.libraries.len() == before {
            return Err(LibraryError::NotFound(path.to_string()));
        }
        self.save()
    }

    /// 重新定位（用户在访达里移动了库目录）。
    pub fn relocate(&mut self, old_path: &str, new_path: &str) -> Result<(), LibraryError> {
        if !Path::new(new_path)
            .join(crate::store::METADATA_DIR)
            .is_dir()
        {
            return Err(LibraryError::Invalid(format!(
                "目标目录不是库（缺少 {}/）: {new_path}",
                crate::store::METADATA_DIR
            )));
        }
        if self
            .libraries
            .iter()
            .any(|entry| entry.path == new_path && entry.path != old_path)
        {
            return Err(LibraryError::Invalid(format!(
                "该目录已在库列表中: {new_path}"
            )));
        }
        self.entry_mut(old_path)?.path = new_path.to_string();
        self.save()
    }

    fn entry_mut(&mut self, path: &str) -> Result<&mut LibraryEntry, LibraryError> {
        self.libraries
            .iter_mut()
            .find(|entry| entry.path == path)
            .ok_or_else(|| LibraryError::NotFound(path.to_string()))
    }

    fn save(&self) -> Result<(), LibraryError> {
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let payload = serde_json::to_string_pretty(&LibraryRegistryFile {
            libraries: self.libraries.clone(),
        })
        .map_err(|err| LibraryError::Invalid(format!("注册表序列化失败: {err}")))?;
        std::fs::write(&self.file, payload)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_registry(dir: &Path) -> LibraryRegistry {
        LibraryRegistry::load(dir.join("libraries.json"))
    }

    #[test]
    fn upserts_and_lists_by_recent_open() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut registry = open_registry(dir.path());
        registry.upsert("/a", "甲", 100).expect("新增");
        registry.upsert("/b", "乙", 200).expect("新增");
        registry.upsert("/a", "甲改名", 300).expect("更新");

        let list = registry.list();
        assert_eq!(list.len(), 2, "同一路径只应有一条");
        assert_eq!(list[0].path, "/a");
        assert_eq!(list[0].name, "甲改名");
        assert_eq!(list[0].last_opened_at, 300);

        // 重新加载（真实落盘）
        let reloaded = open_registry(dir.path());
        assert_eq!(reloaded.list(), list);
    }

    #[test]
    fn renames_removes_and_relocates() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut registry = open_registry(dir.path());
        registry.upsert("/a", "甲", 100).expect("新增");

        registry.rename("/a", "新名字").expect("重命名");
        assert_eq!(registry.list()[0].name, "新名字");
        assert!(registry.rename("/missing", "x").is_err());
        assert!(registry.rename("/a", "  ").is_err(), "空名应被拒绝");

        // 重新定位：目标必须是合法库目录
        let moved = dir.path().join("moved");
        std::fs::create_dir_all(moved.join(crate::store::METADATA_DIR)).expect("建目标库");
        registry
            .relocate("/a", moved.to_string_lossy().as_ref())
            .expect("重新定位");
        assert_eq!(registry.list()[0].path, moved.to_string_lossy());
        assert!(
            registry
                .relocate(&moved.to_string_lossy(), "/tmp/not-a-library")
                .is_err()
        );

        registry
            .remove(moved.to_string_lossy().as_ref())
            .expect("移除");
        assert!(registry.list().is_empty());
        assert!(registry.remove("/gone").is_err());
    }

    #[test]
    fn corrupt_file_falls_back_to_empty_and_keeps_backup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("libraries.json");
        std::fs::write(&file, b"{ not json").expect("写坏文件");
        let registry = LibraryRegistry::load(&file);
        assert!(registry.list().is_empty());
        assert!(
            dir.path().join("libraries.json.bak").exists(),
            "损坏内容应备份"
        );
    }
}
