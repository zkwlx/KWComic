//! 文件问题报告（见 `docs/06` READ-30）。
//!
//! 数据来源：渲染失败时由渲染器登记（`SessionManager::note_problem`）。
//! 被谁消费：IPC `reader_problems` / `reader_skip_problem`、前端「文件问题」面板与占位交付。

use comic_archive::ArchiveError;

use crate::error::ReaderError;
use crate::session::{ReaderSession, SessionManager};

/// 问题类型（面板分组与文案用；`key` 是 IPC 里的稳定字符串）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemKind {
    Encrypted,
    Corrupt,
    Truncated,
    Unsupported,
    Unknown,
}

impl ProblemKind {
    pub fn key(self) -> &'static str {
        match self {
            ProblemKind::Encrypted => "encrypted",
            ProblemKind::Corrupt => "corrupt",
            ProblemKind::Truncated => "truncated",
            ProblemKind::Unsupported => "unsupported",
            ProblemKind::Unknown => "unknown",
        }
    }
}

/// 一页的问题记录（页 1 起；`reason` 已脱敏，不含绝对路径）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageProblem {
    pub page: u32,
    pub kind: ProblemKind,
    pub reason: String,
    /// 用户已选择跳过该页（交付占位图，不再重试）。
    pub skipped: bool,
}

impl ReaderSession {
    /// 登记一次页面失败：同一页只保留一条，重复失败只更新原因（避免面板刷屏）。
    pub fn note_problem(&mut self, page: u32, kind: ProblemKind, reason: &str) {
        let reason = sanitize_reason(reason);
        if let Some(existing) = self.problems.iter_mut().find(|item| item.page == page) {
            existing.kind = kind;
            existing.reason = reason;
            return;
        }
        self.problems.push(PageProblem {
            page,
            kind,
            reason,
            skipped: false,
        });
        self.problems.sort_by_key(|item| item.page);
    }

    pub fn problems(&self) -> &[PageProblem] {
        &self.problems
    }

    /// 标记跳过（READ-30 的「跳过损坏页继续阅读」）。
    pub fn mark_problem_skipped(&mut self, page: u32) -> bool {
        let Some(problem) = self.problems.iter_mut().find(|item| item.page == page) else {
            return false;
        };
        problem.skipped = true;
        true
    }

    pub fn is_problem_page(&self, page: u32) -> bool {
        self.problems.iter().any(|item| item.page == page)
    }

    /// `from` 之后第一个没有问题的页（1 起；没有则 None）。
    pub fn next_readable_page(&self, from: u32) -> Option<u32> {
        (from.saturating_add(1)..=self.page_count).find(|page| !self.is_problem_page(*page))
    }
}

impl SessionManager {
    /// 登记某会话的一页失败；错误类型自动映射到 [`ProblemKind`]。
    pub fn note_problem(&self, session_id: &str, page: u32, error: &ReaderError) {
        let session = match self.session(session_id) {
            Ok(session) => session,
            Err(_) => return,
        };
        let Ok(mut guard) = session.lock() else {
            return;
        };
        let kind = problem_kind(error);
        guard.note_problem(page, kind, &error.to_string());
    }

    /// 按会话 key 登记（渲染器只拿到 `comic://` 里的 key）。
    pub fn note_problem_by_key(&self, key: &str, page: u32, error: &ReaderError) {
        let Ok(session) = self.session_by_key(key) else {
            return;
        };
        let Ok(mut guard) = session.lock() else {
            return;
        };
        let kind = problem_kind(error);
        guard.note_problem(page, kind, &error.to_string());
    }

    /// 该页是否已被跳过（跳过页交付占位图，见 READ-30）。
    pub fn is_page_skipped(&self, key: &str, page: u32) -> bool {
        let Ok(session) = self.session_by_key(key) else {
            return false;
        };
        let Ok(guard) = session.lock() else {
            return false;
        };
        guard
            .problems()
            .iter()
            .any(|item| item.page == page && item.skipped)
    }

    /// 会话的问题清单（面板用）。
    pub fn problems(&self, session_id: &str) -> Result<Vec<PageProblem>, ReaderError> {
        let session = self.session(session_id)?;
        let guard = session
            .lock()
            .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
        Ok(guard.problems().to_vec())
    }

    /// 跳过某页并返回下一可读页（之后的第一个无问题页）。
    pub fn skip_problem(&self, session_id: &str, page: u32) -> Result<Option<u32>, ReaderError> {
        let session = self.session(session_id)?;
        let mut guard = session
            .lock()
            .map_err(|_| ReaderError::State("会话锁失效".to_string()))?;
        guard.mark_problem_skipped(page);
        Ok(guard.next_readable_page(page))
    }
}

/// 错误 → 问题类型（加密/损坏/截断/不支持；其余归 `Unknown`）。
pub fn problem_kind(error: &ReaderError) -> ProblemKind {
    match error {
        ReaderError::Archive(ArchiveError::Encrypted) => ProblemKind::Encrypted,
        ReaderError::Archive(ArchiveError::Unsupported(_)) => ProblemKind::Unsupported,
        ReaderError::Archive(ArchiveError::Corrupt { detail, .. }) => {
            if detail.to_lowercase().contains("truncat") || detail.contains("截断") {
                ProblemKind::Truncated
            } else {
                ProblemKind::Corrupt
            }
        }
        ReaderError::Archive(ArchiveError::TooLarge { .. }) => ProblemKind::Corrupt,
        ReaderError::Imaging(comic_imaging::ImagingError::Decode(_)) => ProblemKind::Corrupt,
        ReaderError::Imaging(comic_imaging::ImagingError::TooLarge { .. }) => ProblemKind::Corrupt,
        _ => ProblemKind::Unknown,
    }
}

/// 归档错误里的页号（0 起）→ 面板用的 1 起页号。
pub fn error_page(error: &ReaderError) -> Option<u32> {
    match error {
        ReaderError::Archive(ArchiveError::Corrupt {
            page: Some(index), ..
        }) => Some((*index as u32).saturating_add(1)),
        _ => None,
    }
}

/// 脱敏：去掉像绝对路径的片段并截断（面板与「复制详情」都不应带用户目录）。
fn sanitize_reason(reason: &str) -> String {
    let redacted: Vec<String> = reason
        .split_whitespace()
        .map(|token| {
            let looks_like_path = token.starts_with('/')
                || token.starts_with('~')
                || token.contains(":\\")
                || token.contains("/Users/");
            if looks_like_path {
                "[路径]".to_string()
            } else {
                token.to_string()
            }
        })
        .collect();
    let joined = redacted.join(" ");
    joined.chars().take(160).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state_store::ReaderStateStore;
    use std::sync::Arc;

    #[test]
    fn maps_archive_and_imaging_errors_to_kinds() {
        let cases = [
            (
                ReaderError::Archive(ArchiveError::Encrypted),
                ProblemKind::Encrypted,
            ),
            (
                ReaderError::Archive(ArchiveError::Unsupported("x".into())),
                ProblemKind::Unsupported,
            ),
            (
                ReaderError::Archive(ArchiveError::Corrupt {
                    page: Some(3),
                    detail: "invalid CRC".into(),
                }),
                ProblemKind::Corrupt,
            ),
            (
                ReaderError::Archive(ArchiveError::Corrupt {
                    page: Some(1),
                    detail: "truncated file".into(),
                }),
                ProblemKind::Truncated,
            ),
            (
                ReaderError::Imaging(comic_imaging::ImagingError::Decode("bad".into())),
                ProblemKind::Corrupt,
            ),
            (ReaderError::State("x".into()), ProblemKind::Unknown),
        ];
        for (error, expected) in cases {
            assert_eq!(problem_kind(&error), expected, "实际错误：{error}");
            assert!(!expected.key().is_empty());
        }
    }

    #[test]
    fn records_dedupes_and_sanitizes_problems() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = crate::test_fixtures::write_cbz(dir.path(), "book.cbz", 5, 60, 80);
        let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
        let manager = SessionManager::new(store);
        let opened = manager.open(&path, None).expect("打开");
        let session = manager.session(&opened.session_id).expect("会话");

        {
            let mut guard = session.lock().expect("锁");
            guard.note_problem(
                2,
                ProblemKind::Corrupt,
                "读取 /Users/zkw/秘密/漫画.cbz 失败",
            );
            guard.note_problem(1, ProblemKind::Encrypted, "压缩包已加密");
            guard.note_problem(3, ProblemKind::Truncated, "被截断");
            guard.note_problem(2, ProblemKind::Corrupt, "读取 /Users/zkw/秘密/2.cbz 失败");
        }
        let problems = manager.problems(&opened.session_id).expect("问题清单");
        assert_eq!(problems.len(), 3, "同一页只保留一条：{problems:?}");
        assert_eq!(problems[0].page, 1, "应按页号排序");
        assert_eq!(problems[1].page, 2, "重复失败更新同一页");
        assert!(
            !problems[1].reason.contains("/Users/"),
            "原因应脱敏：{}",
            problems[1].reason
        );
        assert!(problems[1].reason.contains("[路径]"));
        assert_eq!(problems[2].kind, ProblemKind::Truncated);
    }

    #[test]
    fn skip_returns_the_next_readable_page() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = crate::test_fixtures::write_cbz(dir.path(), "book.cbz", 6, 60, 80);
        let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
        let manager = SessionManager::new(store);
        let opened = manager.open(&path, None).expect("打开");
        {
            let session = manager.session(&opened.session_id).expect("会话");
            let mut guard = session.lock().expect("锁");
            guard.note_problem(2, ProblemKind::Corrupt, "坏页");
            guard.note_problem(3, ProblemKind::Corrupt, "也坏");
        }
        assert_eq!(
            manager.skip_problem(&opened.session_id, 2).expect("跳过"),
            Some(4),
            "第 3 页也有问题时应跳到第 4 页"
        );
        assert!(manager.is_page_skipped(&opened.key, 2));
        assert!(!manager.is_page_skipped(&opened.key, 3), "只跳过指定页");
        assert_eq!(
            manager.skip_problem(&opened.session_id, 3).expect("跳过"),
            Some(4)
        );
        assert_eq!(
            manager
                .skip_problem(&opened.session_id, 6)
                .expect("末页跳过"),
            None,
            "最后一页之后没有可读页"
        );
        manager.note_problem_by_key(&opened.key, 5, &ReaderError::State("x".into()));
        assert_eq!(
            manager.problems(&opened.session_id).expect("清单").len(),
            3,
            "第 5 页登记后共 3 条（2、3、5）"
        );
    }
}
