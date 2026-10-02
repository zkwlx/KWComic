//! 渲染工作池单测（`crates/app/src/reader/pages.rs` 的子模块）。

use super::*;

#[cfg(test)]
mod problem_tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{ProblemKind, placeholder_pixels, problem_kind_from_message};

    #[test]
    fn maps_messages_to_problem_kinds() {
        assert_eq!(
            problem_kind_from_message("读取第 3 页失败：archive is encrypted"),
            ProblemKind::Encrypted
        );
        assert_eq!(
            problem_kind_from_message("读取第 3 页失败：unexpected EOF（截断）"),
            ProblemKind::Truncated
        );
        assert_eq!(
            problem_kind_from_message("解码第 2 页失败：unsupported image format"),
            ProblemKind::Unsupported
        );
        assert_eq!(
            problem_kind_from_message("解码第 2 页失败：invalid JPEG data"),
            ProblemKind::Corrupt
        );
        assert_eq!(
            problem_kind_from_message("会话已切换"),
            ProblemKind::Unknown
        );
    }

    #[test]
    fn placeholder_has_requested_size_and_is_opaque() {
        let (pixels, width, height) = placeholder_pixels((300.0, 200.0), 2.0);
        assert_eq!((width, height), (600, 400));
        assert_eq!(pixels.len(), 600 * 400 * 4);
        assert!(
            pixels.chunks(4).all(|pixel| pixel[3] == 255),
            "占位页应不透明"
        );
    }
}

#[cfg(test)]
mod inflight_tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{Inflight, JobKind, PREFETCH_INFLIGHT_LIMIT, RenderKey, RenderSpec};
    use comic_imaging::{Filters, FitMode, ResizeAlgorithm, Rotation};
    use comic_reader_core::layout::ReadingDirection;

    fn key(page: u32) -> RenderKey {
        RenderKey::new(
            1,
            "sess-test",
            "f:hash:1",
            &[page],
            &RenderSpec {
                viewport: (800.0, 600.0),
                scale: 1.0,
                fit: FitMode::Contain,
                zoom: 1.0,
                original: false,
                filters: Filters::NONE,
                rotations: [Rotation::None, Rotation::None],
                direction: ReadingDirection::LeftToRight,
                algorithm: ResizeAlgorithm::Bilinear,
                low_performance: false,
            },
            false,
            0,
        )
    }

    /// 回归（2026-09-30 平铺整屏空白）：预取任务被丢掉时必须释放表项，
    /// 否则用户翻到那一页时请求会被「已经在途」挡掉，永远不会渲染。
    #[test]
    fn dropped_prefetch_releases_entry_for_later_request() {
        let inflight = Inflight::default();
        let page = key(7);
        let seq = inflight
            .admit(&page, JobKind::Prefetch)
            .expect("预取应登记");
        assert!(
            inflight.admit(&page, JobKind::Prefetch).is_none(),
            "同一份预取不重复提交"
        );
        // worker 发现它过期 → 丢弃并释放
        inflight.finish(&page, seq);
        assert!(
            inflight.admit(&page, JobKind::Current).is_some(),
            "释放后这一页必须还能作为当前屏重新提交"
        );
    }

    /// 在途的预取被升级成当前屏时：补交一份当前屏任务，旧任务收尾不会误删新表项。
    #[test]
    fn current_request_upgrades_prefetch() {
        let inflight = Inflight::default();
        let page = key(3);
        let prefetch_seq = inflight.admit(&page, JobKind::Prefetch).expect("预取");
        let current_seq = inflight
            .admit(&page, JobKind::Current)
            .expect("当前屏应补交");
        assert_ne!(prefetch_seq, current_seq);
        inflight.finish(&page, prefetch_seq);
        assert!(
            inflight.admit(&page, JobKind::Current).is_none(),
            "补交的当前屏任务还在途，应继续去重"
        );
        inflight.finish(&page, current_seq);
        assert!(
            inflight.admit(&page, JobKind::Current).is_some(),
            "释放后可再提交"
        );
    }

    /// 过期判定只看预取任务：当前屏任务永远不按序号丢弃。
    #[test]
    fn only_prefetch_jobs_expire() {
        let inflight = Inflight::default();
        let first = inflight.admit(&key(1), JobKind::Current).expect("当前屏");
        let second = inflight
            .admit(&key(2), JobKind::Current)
            .expect("第二个当前屏");
        assert!(inflight.is_stale(true, first), "更早的预取已过期");
        assert!(!inflight.is_stale(true, second));
        assert!(!inflight.is_stale(false, first), "当前屏任务不过期");
    }

    /// 预取在途有上限：超出的预取直接不排队，当前屏永远不受影响（2026-10-02）。
    #[test]
    fn prefetch_inflight_is_bounded() {
        let inflight = Inflight::default();
        let mut admitted = Vec::new();
        for page in 0..(PREFETCH_INFLIGHT_LIMIT as u32 + 10) {
            if let Some(seq) = inflight.admit(&key(page), JobKind::Prefetch) {
                admitted.push((page, seq));
            }
        }
        assert_eq!(
            admitted.len(),
            PREFETCH_INFLIGHT_LIMIT,
            "在途预取应被限制在上限内"
        );
        assert!(
            inflight.admit(&key(9_999), JobKind::Current).is_some(),
            "当前屏任务不受预取上限影响"
        );
        // 释放一个预取后，又有名额可以排新的预取
        let (page, seq) = admitted[0];
        inflight.finish(&key(page), seq);
        assert!(
            inflight.admit(&key(9_998), JobKind::Prefetch).is_some(),
            "释放名额后应能继续预取"
        );
        // 清空（换漫画）把计数一起归零
        inflight.clear();
        assert!(
            inflight.admit(&key(9_997), JobKind::Prefetch).is_some(),
            "clear 后计数归零"
        );
    }
}
