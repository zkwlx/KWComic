//! 内容哈希：`sha1(前 512 KB) + ":" + 文件字节大小`（见 `docs/03` 第 2.4 节）。
//!
//! 该算法与 YACReader 一致，用于跨设备/跨库识别同一部漫画。

use std::path::Path;

/// 参与哈希的字节数上限。
pub const HASH_PREFIX_BYTES: usize = 512 * 1024;

/// 计算文件内容哈希；文件小于 512 KB 时取全部内容。
pub fn content_hash(path: impl AsRef<Path>) -> std::io::Result<String> {
    use std::io::Read;

    let path = path.as_ref();
    let metadata = std::fs::metadata(path)?;
    let mut file = std::fs::File::open(path)?;
    let mut buffer = vec![0u8; HASH_PREFIX_BYTES];
    let mut filled = 0usize;
    while filled < buffer.len() {
        let read = file.read(&mut buffer[filled..])?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    buffer.truncate(filled);
    Ok(hash_of_bytes(&buffer, metadata.len()))
}

/// 对已有字节片段计算哈希（调用方需保证片段与文件大小语义一致）。
pub fn hash_of_bytes(prefix: &[u8], size: u64) -> String {
    use sha1::{Digest, Sha1};

    let mut hasher = Sha1::new();
    hasher.update(prefix);
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{hex}:{size}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = dir.join(name);
        let mut file = std::fs::File::create(&path).expect("创建文件");
        file.write_all(bytes).expect("写入");
        path
    }

    #[test]
    fn hash_has_prefix_and_size_suffix() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = write_file(dir.path(), "a.bin", b"hello world");
        let hash = content_hash(&path).expect("哈希失败");
        let (prefix, size) = hash.split_once(':').expect("应含冒号");
        assert_eq!(prefix.len(), 40, "sha1 十六进制应为 40 字符");
        assert!(prefix.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(size, "11");
    }

    #[test]
    fn same_content_same_hash_different_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = write_file(dir.path(), "a.bin", b"same content");
        let b = write_file(dir.path(), "b.bin", b"same content");
        assert_eq!(
            content_hash(&a).expect("哈希"),
            content_hash(&b).expect("哈希")
        );
    }

    #[test]
    fn different_size_changes_hash_even_with_same_prefix() {
        let dir = tempfile::tempdir().expect("tempdir");
        let short = write_file(dir.path(), "short.bin", b"prefix-only");
        let long = write_file(dir.path(), "long.bin", b"prefix-only-plus-more");
        assert_ne!(
            content_hash(&short).expect("哈希"),
            content_hash(&long).expect("哈希")
        );
    }

    #[test]
    fn only_first_512kb_participates() {
        let dir = tempfile::tempdir().expect("tempdir");
        let head = vec![7u8; HASH_PREFIX_BYTES];
        let mut first = head.clone();
        first.extend_from_slice(b"tail-a");
        let mut second = head;
        second.extend_from_slice(b"tail-b-with-different-length");

        let a = write_file(dir.path(), "big-a.bin", &first);
        let b = write_file(dir.path(), "big-b.bin", &second);
        let hash_a = content_hash(&a).expect("哈希");
        let hash_b = content_hash(&b).expect("哈希");
        assert_eq!(
            hash_a.split(':').next().expect("前缀"),
            hash_b.split(':').next().expect("前缀"),
            "前 512 KB 相同则前缀相同"
        );
        assert_ne!(hash_a, hash_b, "大小不同则整体哈希不同");
    }

    #[test]
    fn missing_file_reports_error() {
        assert!(content_hash("/definitely/missing.bin").is_err());
    }

    #[test]
    fn hash_of_bytes_matches_file_hash_for_small_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = write_file(dir.path(), "small.bin", b"abc");
        assert_eq!(content_hash(&path).expect("哈希"), hash_of_bytes(b"abc", 3));
    }
}
