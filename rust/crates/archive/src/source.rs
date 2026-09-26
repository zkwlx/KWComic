//! `PageSource` 抽象（见 `docs/04` 第 2 节）。

use crate::error::ArchiveError;
use crate::filter::ArchiveFormat;

/// 单页的轻量元信息；尺寸可能未知（压缩包内无法预知时）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PageMeta {
    pub name: String,
    pub compressed_size: Option<u64>,
    pub uncompressed_size: Option<u64>,
    pub dimension_hint: Option<(u32, u32)>,
}

/// 统一的页面来源。
pub trait PageSource: Send + Sync + std::fmt::Debug {
    /// 页数（已应用过滤规则）。
    fn page_count(&self) -> usize;

    /// 页名（已按自然序排序）。
    fn page_name(&self, index: usize) -> Option<&str>;

    /// 读取一页的原始字节。
    fn read_page(&self, index: usize) -> Result<Vec<u8>, ArchiveError>;

    /// 页的轻量元信息。
    fn page_meta(&self, index: usize) -> Option<PageMeta>;

    /// 来源格式。
    fn format(&self) -> ArchiveFormat;

    /// 是否为“只提供原始字节”的会话（PDF 等交给前端自渲染的格式）。
    fn is_raw_only(&self) -> bool {
        false
    }

    /// 全部页名（便利方法，默认实现）。
    fn page_names(&self) -> Vec<String> {
        (0..self.page_count())
            .filter_map(|index| self.page_name(index).map(str::to_string))
            .collect()
    }

    /// 读取全部页（测试与小文件用；大文件请按需读取）。
    fn read_all_pages(&self) -> Result<Vec<Vec<u8>>, ArchiveError> {
        (0..self.page_count())
            .map(|index| self.read_page(index))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// 内存实现，用于验证 trait 的默认方法。
    #[derive(Debug)]
    struct MemorySource {
        names: Vec<String>,
        pages: Vec<Vec<u8>>,
        reads: Mutex<usize>,
    }

    impl PageSource for MemorySource {
        fn page_count(&self) -> usize {
            self.names.len()
        }

        fn page_name(&self, index: usize) -> Option<&str> {
            self.names.get(index).map(String::as_str)
        }

        fn read_page(&self, index: usize) -> Result<Vec<u8>, ArchiveError> {
            let mut reads = self.reads.lock().expect("锁");
            *reads += 1;
            self.pages
                .get(index)
                .cloned()
                .ok_or(ArchiveError::OutOfRange {
                    index,
                    total: self.pages.len(),
                })
        }

        fn page_meta(&self, index: usize) -> Option<PageMeta> {
            self.page_name(index).map(|name| PageMeta {
                name: name.to_string(),
                ..PageMeta::default()
            })
        }

        fn format(&self) -> ArchiveFormat {
            ArchiveFormat::Folder
        }
    }

    fn source() -> MemorySource {
        MemorySource {
            names: vec!["1.jpg".into(), "2.jpg".into()],
            pages: vec![vec![1, 2, 3], vec![4, 5]],
            reads: Mutex::new(0),
        }
    }

    #[test]
    fn page_names_returns_all_names_in_order() {
        assert_eq!(source().page_names(), vec!["1.jpg", "2.jpg"]);
    }

    #[test]
    fn read_all_pages_reads_every_page() {
        let source = source();
        let pages = source.read_all_pages().expect("读取失败");
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0], vec![1, 2, 3]);
        assert_eq!(pages[1], vec![4, 5]);
    }

    #[test]
    fn out_of_range_returns_error() {
        let source = source();
        let err = source.read_page(9).expect_err("越界应报错");
        assert!(
            matches!(err, ArchiveError::OutOfRange { index: 9, total: 2 }),
            "{err:?}"
        );
    }

    #[test]
    fn page_meta_carries_the_name() {
        let meta = source().page_meta(1).expect("应有元信息");
        assert_eq!(meta.name, "2.jpg");
        assert!(meta.dimension_hint.is_none());
    }
}
