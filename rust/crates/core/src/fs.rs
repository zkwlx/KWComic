//! 文件系统抽象，便于注入测试替身（见 `docs/02` 第 12 节）。

use std::path::Path;

pub trait Fs: Send + Sync {
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>>;
    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()>;
    fn exists(&self, path: &Path) -> bool;
    fn create_dir_all(&self, path: &Path) -> std::io::Result<()>;
    fn remove_file(&self, path: &Path) -> std::io::Result<()>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct RealFs;

impl RealFs {
    /// 临时文件后缀：写入完成后通过 rename 原子替换目标文件。
    pub const TMP_SUFFIX: &'static str = ".cs-tmp";
}

impl Fs for RealFs {
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        use std::io::Write;

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = tmp_path(path);
        {
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(bytes)?;
            // 确保数据落盘后再 rename，避免崩溃后留下空文件
            file.sync_all()?;
        }
        match std::fs::rename(&tmp, path) {
            Ok(()) => Ok(()),
            Err(err) => {
                let _ = std::fs::remove_file(&tmp);
                Err(err)
            }
        }
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn create_dir_all(&self, path: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn remove_file(&self, path: &Path) -> std::io::Result<()> {
        std::fs::remove_file(path)
    }
}

/// 原子写入使用的临时文件路径（固定后缀，便于识别与清理）。
pub fn tmp_path(path: &Path) -> std::path::PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(RealFs::TMP_SUFFIX);
    std::path::PathBuf::from(os)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_atomic_creates_file_and_leaves_no_temp() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fs = RealFs;
        let target = dir.path().join("a/b/c.json");
        fs.write_atomic(&target, b"hello").expect("写入失败");
        assert_eq!(fs.read(&target).expect("读取失败"), b"hello");

        let leftovers: Vec<_> = std::fs::read_dir(dir.path().join("a/b"))
            .expect("列目录失败")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(RealFs::TMP_SUFFIX))
            .collect();
        assert!(leftovers.is_empty(), "不应残留临时文件：{leftovers:?}");
    }

    #[test]
    fn write_atomic_overwrites_existing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fs = RealFs;
        let target = dir.path().join("settings.json");
        fs.write_atomic(&target, b"first").expect("首次写入失败");
        fs.write_atomic(&target, b"second").expect("覆盖写入失败");
        assert_eq!(fs.read(&target).expect("读取失败"), b"second");
    }

    #[test]
    fn exists_and_remove_work() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fs = RealFs;
        let target = dir.path().join("x.txt");
        assert!(!fs.exists(&target));
        fs.write_atomic(&target, b"x").expect("写入失败");
        assert!(fs.exists(&target));
        fs.remove_file(&target).expect("删除失败");
        assert!(!fs.exists(&target));
    }
}
