//! TAR / CBT 读取（见 `docs/04` 第 3 节；M8-1）。
//!
//! 数据来源：磁盘上的 `.tar` / `.cbt`（未压缩 tar；`.tar.gz` 按扩展名识别为不支持）。
//! 消费方：`open_path` 分发与上层图像管线。
//!
//! 实现说明：tar 没有中央目录，打开时扫一遍条目表（只记名字与偏移，不读内容），
//! 因此后续 `read_page` 是「seek 到偏移再读」——大文件也不会一次性读进内存。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::error::ArchiveError;
use crate::filter::{ArchiveFormat, is_image_entry, should_skip_entry};
use crate::natural_sort::natural_cmp;
use crate::source::{PageMeta, PageSource};
use crate::zip::MAX_PAGE_BYTES;

#[derive(Debug, Clone)]
struct EntryInfo {
    name: String,
    offset: u64,
    size: u64,
}

/// TAR 归档的页来源。
#[derive(Debug)]
pub struct TarPageSource {
    path: PathBuf,
    entries: Vec<EntryInfo>,
    max_page_bytes: u64,
}

impl TarPageSource {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ArchiveError> {
        Self::open_with_limit(path, MAX_PAGE_BYTES)
    }

    pub fn open_with_limit(
        path: impl AsRef<Path>,
        max_page_bytes: u64,
    ) -> Result<Self, ArchiveError> {
        let path = path.as_ref().to_path_buf();
        let mut file = File::open(&path)?;
        let mut entries = Vec::new();
        let file_len = file.metadata()?.len();
        let mut header = [0u8; 512];
        loop {
            let position = file.stream_position()?;
            if position + 512 > file_len {
                break;
            }
            file.read_exact(&mut header)?;
            // 连续两个全零块表示归档结束
            if header.iter().all(|byte| *byte == 0) {
                break;
            }
            let name = entry_name(&header)?;
            let size = entry_size(&header)?;
            let type_flag = header[156];
            let content_offset = position + 512;
            // 只收普通文件里的图片；目录（'5'）与其它类型跳过
            if (type_flag == 0 || type_flag == b'0')
                && !should_skip_entry(&name)
                && is_image_entry(&name)
            {
                entries.push(EntryInfo {
                    name: decode_name(&name),
                    offset: content_offset,
                    size,
                });
            }
            let padded = size.div_ceil(512) * 512;
            file.seek(SeekFrom::Start(content_offset + padded))?;
        }
        entries.sort_by(|left, right| natural_cmp(&left.name, &right.name));
        Ok(Self {
            path,
            entries,
            max_page_bytes,
        })
    }
}

impl PageSource for TarPageSource {
    fn page_count(&self) -> usize {
        self.entries.len()
    }

    fn page_name(&self, index: usize) -> Option<&str> {
        self.entries.get(index).map(|entry| entry.name.as_str())
    }

    fn read_page(&self, index: usize) -> Result<Vec<u8>, ArchiveError> {
        let entry = self
            .entries
            .get(index)
            .ok_or_else(|| ArchiveError::NotFound(format!("第 {} 页", index + 1)))?;
        if entry.size > self.max_page_bytes {
            return Err(ArchiveError::TooLarge {
                size: entry.size,
                limit: self.max_page_bytes,
            });
        }
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(entry.offset))?;
        let mut bytes = vec![0u8; entry.size as usize];
        file.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn page_meta(&self, index: usize) -> Option<PageMeta> {
        self.entries.get(index).map(|entry| PageMeta {
            name: entry.name.clone(),
            compressed_size: None,
            uncompressed_size: Some(entry.size),
            dimension_hint: None,
        })
    }

    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Tar
    }
}

/// 读取 512 字节头里的名字（USTAR 前缀 + 名字两段拼接；兼容长名扩展留待需要时再做）。
fn entry_name(header: &[u8; 512]) -> Result<String, ArchiveError> {
    let name = trim_nul(&header[0..100]);
    let prefix = trim_nul(&header[345..500]);
    if name.is_empty() {
        return Err(ArchiveError::Corrupt {
            page: None,
            detail: "tar 条目名为空".to_string(),
        });
    }
    Ok(if prefix.is_empty() {
        name
    } else {
        format!("{prefix}/{name}")
    })
}

/// 读取八进制（或 GNU base-256）表示的大小。
fn entry_size(header: &[u8; 512]) -> Result<u64, ArchiveError> {
    let field = &header[124..136];
    if field[0] & 0x80 != 0 {
        // GNU base-256：最高位标记 + 大端整数
        let mut value: u64 = 0;
        for byte in &field[1..] {
            value = (value << 8) | u64::from(*byte);
        }
        return Ok(value);
    }
    let text = trim_nul(field);
    u64::from_str_radix(text.trim(), 8).map_err(|error| ArchiveError::Corrupt {
        page: None,
        detail: format!("tar 条目大小无法解析（{text}）：{error}"),
    })
}

fn trim_nul(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

fn decode_name(name: &str) -> String {
    // tar 头里的名字不保证是 UTF-8：原先的字节已经丢失，这里按 UTF-8 原样返回
    name.to_string()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    /// 手工写一个极简 tar（USTAR 头 + 内容 + 填充 + 结束块）。
    fn write_tar(path: &Path, entries: &[(&str, &[u8])]) {
        let mut file = std::fs::File::create(path).expect("创建");
        for (name, content) in entries {
            let mut header = [0u8; 512];
            header[..name.len()].copy_from_slice(name.as_bytes());
            header[100..108].copy_from_slice(b"0000644\0"); // mode
            header[108..116].copy_from_slice(b"0000000\0"); // uid
            header[116..124].copy_from_slice(b"0000000\0"); // gid
            let size_field = format!("{:011o}\0", content.len());
            header[124..136].copy_from_slice(size_field.as_bytes());
            header[136..148].copy_from_slice(b"00000000000\0"); // mtime
            header[156] = b'0';
            header[257..263].copy_from_slice(b"ustar\0");
            header[263..265].copy_from_slice(b"00");
            // 校验和：先按空格算，再写回
            header[148..156].copy_from_slice(b"        ");
            let checksum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
            let checksum_field = format!("{checksum:06o}\0 ");
            header[148..156].copy_from_slice(checksum_field.as_bytes());
            file.write_all(&header).expect("头");
            file.write_all(content).expect("内容");
            let padding = content.len().div_ceil(512) * 512 - content.len();
            file.write_all(&vec![0u8; padding]).expect("填充");
        }
        file.write_all(&[0u8; 1024]).expect("结束块");
    }

    #[test]
    fn reads_image_entries_in_natural_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("book.cbt");
        write_tar(
            &path,
            &[
                ("10.png", b"ten"),
                ("2.png", b"two"),
                ("readme.txt", b"ignore me"),
                ("__MACOSX/._2.png", b"junk"),
            ],
        );
        let source = TarPageSource::open(&path).expect("打开");
        assert_eq!(source.format(), ArchiveFormat::Tar);
        assert_eq!(
            source.page_names(),
            vec!["2.png", "10.png"],
            "自然序且过滤非图片"
        );
        assert_eq!(source.read_page(0).expect("第 1 页"), b"two");
        assert_eq!(source.read_page(1).expect("第 2 页"), b"ten");
        assert_eq!(
            source.page_meta(0).expect("元信息").uncompressed_size,
            Some(3)
        );
        assert!(source.read_page(9).is_err());
    }

    #[test]
    fn rejects_pages_over_the_size_limit() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("big.tar");
        write_tar(&path, &[("1.png", b"0123456789")]);
        let source = TarPageSource::open_with_limit(&path, 4).expect("打开");
        assert!(matches!(
            source.read_page(0),
            Err(ArchiveError::TooLarge { .. })
        ));
    }
}
