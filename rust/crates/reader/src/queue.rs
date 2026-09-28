//! 阅读队列：上一部 / 下一部漫画（见 `docs/06` READ-03）。
//!
//! 数据来源：打开时的多选顺序；缺省时按「同目录 + 自然序」推断相邻文件。
//! 被谁消费：`SessionManager::open_with_queue` / `queue_for_session` / `adjacent_path`，
//! 以及 IPC `reader_queue_info` / `reader_open_adjacent` 与阅读器工具栏。

use std::path::{Path, PathBuf};

use comic_archive::supported_file_extensions;

use crate::error::ReaderError;

/// 队列方向（`⇧⌘←` / `⇧⌘→`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueDirection {
    Previous,
    Next,
}

impl QueueDirection {
    /// 解析 IPC 传来的方向键：`previous` / `next`。
    pub fn from_key(key: &str) -> Result<Self, ReaderError> {
        match key {
            "previous" | "prev" => Ok(QueueDirection::Previous),
            "next" => Ok(QueueDirection::Next),
            other => Err(ReaderError::State(format!(
                "队列方向不支持：{other}（可选 previous / next）"
            ))),
        }
    }
}

/// 阅读队列：有序路径 + 当前索引（索引只由 `retarget` 修改）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadingQueue {
    paths: Vec<PathBuf>,
    index: usize,
}

impl ReadingQueue {
    /// 用显式列表（多选打开的顺序）建队列；当前文件不在列表里时补到队首。
    pub fn from_paths(paths: &[PathBuf], current: &Path) -> Self {
        let mut ordered: Vec<PathBuf> = Vec::new();
        for path in paths {
            if !ordered.iter().any(|existing| same_path(existing, path)) {
                ordered.push(path.clone());
            }
        }
        let index = ordered
            .iter()
            .position(|path| same_path(path, current))
            .unwrap_or_else(|| {
                ordered.insert(0, current.to_path_buf());
                0
            });
        Self {
            paths: ordered,
            index,
        }
    }

    /// 推断同目录邻居：文件取同目录下受支持的漫画文件，目录取同级目录（按自然序）。
    pub fn from_directory(current: &Path) -> Self {
        let Some(parent) = current.parent() else {
            return Self::default();
        };
        let is_directory = current.is_dir();
        let Ok(entries) = std::fs::read_dir(parent) else {
            return Self::default();
        };
        let mut siblings: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                if is_directory {
                    path.is_dir()
                } else {
                    path.is_file() && has_supported_extension(path)
                }
            })
            .collect();
        comic_archive::natural_sort_by(&mut siblings, |path| {
            path.file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default()
        });
        let Some(index) = siblings.iter().position(|path| same_path(path, current)) else {
            return Self::default();
        };
        Self {
            paths: siblings,
            index,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }

    /// 当前位置（1 起；空队列返回 0）。
    pub fn position(&self) -> usize {
        if self.paths.is_empty() {
            0
        } else {
            self.index + 1
        }
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.paths.iter().any(|existing| same_path(existing, path))
    }

    /// 把当前索引移到 `path`；不在队列里时返回 false（调用方改用新队列）。
    pub fn retarget(&mut self, path: &Path) -> bool {
        match self
            .paths
            .iter()
            .position(|existing| same_path(existing, path))
        {
            Some(index) => {
                self.index = index;
                true
            }
            None => false,
        }
    }

    /// 相邻一部（只窥视，不移动索引；打开成功后才由 `retarget` 移动）。
    pub fn peek(&self, direction: QueueDirection) -> Option<&Path> {
        match direction {
            QueueDirection::Previous => self.index.checked_sub(1),
            QueueDirection::Next => {
                let next = self.index + 1;
                (next < self.paths.len()).then_some(next)
            }
        }
        .and_then(|index| self.paths.get(index))
        .map(PathBuf::as_path)
    }

    /// 队列里的全部路径（书库队列对照 / 测试用）。
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
}

/// 取标题：文件名（去掉扩展名），目录用末级名。
pub fn queue_title(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && extension.len() <= 5 => stem.to_string(),
        _ => name,
    }
}

fn has_supported_extension(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
        return false;
    };
    let dotted = format!(".{}", extension.to_lowercase());
    supported_file_extensions().contains(&dotted.as_str())
}

/// 路径比较：字面相等优先，其次比较规范化路径（macOS 上 `/var` 与 `/private/var` 指向同一文件）。
fn same_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, b"x").expect("建文件");
        path
    }

    #[test]
    fn explicit_queue_keeps_selection_order() {
        let dir = tempfile::tempdir().expect("临时目录");
        let first = touch(dir.path(), "10.cbz");
        let second = touch(dir.path(), "2.cbz");
        let third = touch(dir.path(), "1.cbz");
        let queue =
            ReadingQueue::from_paths(&[first.clone(), second.clone(), third.clone()], &first);
        assert_eq!(
            queue.paths(),
            &[first.clone(), second.clone(), third.clone()]
        );
        assert_eq!(queue.position(), 1);
        assert_eq!(queue.peek(QueueDirection::Previous), None);
        assert_eq!(queue.peek(QueueDirection::Next), Some(second.as_path()));
    }

    #[test]
    fn explicit_queue_inserts_current_when_missing() {
        let dir = tempfile::tempdir().expect("临时目录");
        let listed = touch(dir.path(), "a.cbz");
        let current = touch(dir.path(), "b.cbz");
        let queue = ReadingQueue::from_paths(std::slice::from_ref(&listed), &current);
        assert_eq!(queue.paths(), &[current.clone(), listed.clone()]);
        assert_eq!(queue.position(), 1);
        assert_eq!(queue.peek(QueueDirection::Next), Some(listed.as_path()));
    }

    #[test]
    fn directory_queue_uses_natural_order_and_skips_junk() {
        let dir = tempfile::tempdir().expect("临时目录");
        touch(dir.path(), "第10卷.cbz");
        touch(dir.path(), "第2卷.cbz");
        let current = touch(dir.path(), "第1卷.cbz");
        let junk = touch(dir.path(), "notes.txt");
        let queue = ReadingQueue::from_directory(&current);
        assert_eq!(
            queue.paths(),
            &[
                dir.path().join("第1卷.cbz"),
                dir.path().join("第2卷.cbz"),
                dir.path().join("第10卷.cbz"),
            ]
        );
        assert_eq!(queue.position(), 1);
        assert!(!queue.contains(&junk));
        assert_eq!(
            queue.peek(QueueDirection::Next),
            Some(dir.path().join("第2卷.cbz").as_path())
        );
    }

    #[test]
    fn directory_queue_handles_image_folders() {
        let root = tempfile::tempdir().expect("临时目录");
        let volume_one = root.path().join("卷 1");
        let volume_two = root.path().join("卷 2");
        fs::create_dir_all(&volume_one).expect("建目录");
        fs::create_dir_all(&volume_two).expect("建目录");
        let queue = ReadingQueue::from_directory(&volume_one);
        assert_eq!(queue.paths(), &[volume_one.clone(), volume_two.clone()]);
        assert_eq!(queue.peek(QueueDirection::Next), Some(volume_two.as_path()));
    }

    #[test]
    fn retarget_moves_the_index_and_reports_misses() {
        let dir = tempfile::tempdir().expect("临时目录");
        let first = touch(dir.path(), "1.cbz");
        let second = touch(dir.path(), "2.cbz");
        let outside = touch(dir.path(), "other.cbz");
        let mut queue = ReadingQueue::from_paths(&[first.clone(), second.clone()], &first);
        assert!(queue.retarget(&second));
        assert_eq!(queue.position(), 2);
        assert_eq!(queue.peek(QueueDirection::Next), None);
        assert_eq!(queue.peek(QueueDirection::Previous), Some(first.as_path()));
        assert!(!queue.retarget(&outside));
        assert_eq!(queue.position(), 2, "未命中不应改索引");
    }

    #[test]
    fn empty_queue_reports_no_neighbours() {
        let queue = ReadingQueue::default();
        assert!(queue.is_empty());
        assert_eq!(queue.position(), 0);
        assert_eq!(queue.peek(QueueDirection::Next), None);
        assert_eq!(queue.peek(QueueDirection::Previous), None);
    }

    #[test]
    fn queue_title_strips_the_extension() {
        assert_eq!(queue_title(Path::new("/x/星落 7.cbz")), "星落 7");
        assert_eq!(queue_title(Path::new("/x/卷 1")), "卷 1");
        assert!(QueueDirection::from_key("next").is_ok());
        assert!(QueueDirection::from_key("sideways").is_err());
    }
}
