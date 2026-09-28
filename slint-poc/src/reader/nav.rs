//! 翻屏导航的纯计算：把「阅读方向上的上一屏 / 下一屏」换算成目标页码。
//!
//! 与 Tauri 版 `web/packages/reader-app/src/App.tsx` 的 `forward` 语义一致：
//! 左到右（LTR）时 `→` 往后翻，右到左（RTL，漫画模式）时 `←` 才是往后翻。
//! 抽成纯函数是为了让方向、边界与连续模式的分支有单测（UI 之外的回归保护）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

/// 阅读方向（与 `comic_reader_core::ReadingDirection` 对应，避免在本模块依赖 core 类型）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavDirection {
    LeftToRight,
    RightToLeft,
}

/// 阅读方向上翻 `steps` 屏后的目标页（1 起页码）。
///
/// - `spreads` 是双页模式下按页序排好的展开页；单页模式传空切片即可（按页走）。
/// - `steps` 正数 = 往阅读方向后面翻，负数 = 往前翻。
/// - 到头/到头尾时停在边界页（不环绕）。
pub fn step_target(
    spreads: &[Vec<u32>],
    current_page: u32,
    steps: i32,
    direction: NavDirection,
    continuous: bool,
    page_count: u32,
) -> u32 {
    let page_count = page_count.max(1);
    let current = current_page.clamp(1, page_count);
    // 阅读方向：LTR 时「后一屏」= 页码 +1，RTL 时是 -1
    let sign = match direction {
        NavDirection::LeftToRight => 1i32,
        NavDirection::RightToLeft => -1i32,
    };
    let delta = steps * sign;
    if continuous || spreads.is_empty() {
        let target = i64::from(current) + i64::from(delta);
        return target.clamp(1, i64::from(page_count)) as u32;
    }
    let index = spreads
        .iter()
        .position(|spread| spread.contains(&current))
        .unwrap_or(0) as i64;
    let target = (index + i64::from(delta)).clamp(0, spreads.len() as i64 - 1) as usize;
    spreads
        .get(target)
        .and_then(|spread| spread.first().copied())
        .unwrap_or(current)
}

#[cfg(test)]
mod tests {
    use super::{NavDirection, step_target};

    fn spreads() -> Vec<Vec<u32>> {
        vec![vec![1], vec![2, 3], vec![4, 5], vec![6]]
    }

    #[test]
    fn ltr_next_and_previous_move_in_page_order() {
        let s = spreads();
        assert_eq!(
            step_target(&s, 1, 1, NavDirection::LeftToRight, false, 6),
            2
        );
        assert_eq!(
            step_target(&s, 4, 1, NavDirection::LeftToRight, false, 6),
            6
        );
        assert_eq!(
            step_target(&s, 2, -1, NavDirection::LeftToRight, false, 6),
            1
        );
    }

    #[test]
    fn rtl_flips_the_reading_direction() {
        let s = spreads();
        // 漫画模式：往后翻 = 页码变小
        assert_eq!(
            step_target(&s, 4, 1, NavDirection::RightToLeft, false, 6),
            2
        );
        assert_eq!(
            step_target(&s, 2, -1, NavDirection::RightToLeft, false, 6),
            4
        );
    }

    #[test]
    fn clamps_at_both_ends() {
        let s = spreads();
        assert_eq!(
            step_target(&s, 1, -1, NavDirection::LeftToRight, false, 6),
            1
        );
        assert_eq!(
            step_target(&s, 6, 1, NavDirection::LeftToRight, false, 6),
            6
        );
        assert_eq!(
            step_target(&s, 1, 1, NavDirection::RightToLeft, false, 6),
            1
        );
    }

    #[test]
    fn continuous_walks_page_by_page() {
        assert_eq!(
            step_target(&[], 3, 1, NavDirection::LeftToRight, true, 6),
            4
        );
        assert_eq!(
            step_target(&[], 3, -1, NavDirection::LeftToRight, true, 6),
            2
        );
        assert_eq!(
            step_target(&[], 9, 1, NavDirection::LeftToRight, true, 6),
            6
        );
    }

    #[test]
    fn unknown_page_falls_back_to_first_spread() {
        // 展开页不含当前页（理论上不该发生）：按第 0 屏起算，不 panic
        let s = vec![vec![1], vec![4, 5], vec![6]];
        assert_eq!(
            step_target(&s, 2, 1, NavDirection::LeftToRight, false, 6),
            4
        );
        assert_eq!(
            step_target(&s, 2, -1, NavDirection::LeftToRight, false, 6),
            1
        );
    }

    #[test]
    fn out_of_range_page_clamps_into_document() {
        let s = spreads();
        assert_eq!(
            step_target(&s, 99, 1, NavDirection::LeftToRight, false, 6),
            6
        );
        assert_eq!(
            step_target(&s, 0, 1, NavDirection::LeftToRight, false, 6),
            2
        );
    }
}
