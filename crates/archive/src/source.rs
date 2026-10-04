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

/// 目录（Outline / 书签树）里的一项（`docs/16` P2、`docs/06` READ-27）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineEntry {
    /// 层级：0 = 顶层，子项 +1（用于界面缩进）。
    pub depth: u8,
    pub title: String,
    /// 目标页（1 起）。
    pub page: u32,
}

/// 文件自带的元数据（目前只有 PDF 的 Info 字典；`docs/03` 第 4 节）。
///
/// 字段缺失一律是空串 / `None`——由上层决定怎么用（`crate::library` 侧把缺的字段
/// 补进 `comic_info`，ComicInfo.xml 优先，见 `docs/05` LIB-02 的入库规则）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceMetadata {
    /// 文档标题（PDF `/Title`）。
    pub title: String,
    /// 作者（PDF `/Author`）。
    pub author: String,
    /// 主题 / 描述（PDF `/Subject`）。
    pub subject: String,
    /// 关键词（PDF `/Keywords`，原文，分隔符不归一）。
    pub keywords: String,
    /// 创建年份（从 PDF `/CreationDate` 解出；解不出 = `None`）。
    pub year: Option<i64>,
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

    /// 目录（Outline）：默认没有；PDF 从 pdfium 的书签树读出（`docs/16` P2）。
    fn outline(&self) -> Vec<OutlineEntry> {
        Vec::new()
    }

    /// 文件自带的元数据（PDF Info 字典）：默认没有（`docs/03` 第 4 节）。
    fn metadata(&self) -> SourceMetadata {
        SourceMetadata::default()
    }

    /// 该来源是否「没有字节页、只能按目标尺寸直接渲染」——目前只有 PDF
    /// （见 `docs/04` 第 2 节与 `docs/16` D-PDF-2）。为 true 时调用方不应调用
    /// [`PageSource::read_page`]，而要调用 [`PageSource::render_page`]。
    fn renders_directly(&self) -> bool {
        false
    }

    /// 按目标宽度直接渲染一页（仅当 [`PageSource::renders_directly`] 为 true 时调用）。
    ///
    /// - `target_width`：期望的像素宽度（实现自己做下限保护）；高度由页面宽高比决定；
    /// - 返回的是**未旋转、未滤镜**的原始渲染结果，旋转 / 合成 / 滤镜 / 最终缩放由调用方
    ///   的渲染管线负责（与字节页来源的解码结果同一形态）。
    fn render_page(
        &self,
        index: usize,
        target_width: u32,
    ) -> Result<image::RgbaImage, ArchiveError> {
        let _ = (index, target_width);
        Err(ArchiveError::Unsupported(
            "该来源不支持直接渲染".to_string(),
        ))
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
