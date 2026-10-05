//! 派生数据（缓存 / 设置 / 写回文件）的原子写：先写临时文件再 rename（见 `docs/02` 第 12 节）。
//!
//! 唯一实现；跨模块共用（设置存储、封面缓存、ComicInfo 写回）。

use std::path::{Path, PathBuf};

/// 临时文件后缀：写入完成后通过 rename 原子替换目标文件。
pub const TMP_SUFFIX: &str = ".cs-tmp";

/// 原子写入 `path`：自动建父目录；崩溃时最坏留下一个 `.cs-tmp` 临时文件，不会截断已有文件。
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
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

/// 原子写入使用的临时文件路径（固定后缀，便于识别与清理）。
fn tmp_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(TMP_SUFFIX);
    PathBuf::from(os)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_atomic_creates_file_and_leaves_no_temp() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("a/b/c.json");
        write_atomic(&target, b"hello").expect("写入失败");
        assert_eq!(std::fs::read(&target).expect("读取失败"), b"hello");

        let leftovers: Vec<_> = std::fs::read_dir(dir.path().join("a/b"))
            .expect("列目录失败")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(TMP_SUFFIX))
            .collect();
        assert!(leftovers.is_empty(), "不应残留临时文件：{leftovers:?}");
    }

    #[test]
    fn write_atomic_overwrites_existing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("settings.json");
        write_atomic(&target, b"first").expect("首次写入失败");
        write_atomic(&target, b"second").expect("覆盖写入失败");
        assert_eq!(std::fs::read(&target).expect("读取失败"), b"second");
    }
}
