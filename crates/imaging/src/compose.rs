//! 双页合成（见 `docs/04` 第 6 节 spread 规则）。

use image::{Rgba, RgbaImage};

/// 水平拼接两页；`right` 为 `None` 时按左页单页处理。
pub fn compose_horizontal(
    left: &RgbaImage,
    right: Option<&RgbaImage>,
    gap: u32,
    background: [u8; 3],
) -> RgbaImage {
    let height = match right {
        Some(right) => left.height().max(right.height()),
        None => left.height(),
    };
    let width = match right {
        Some(right) => left.width() + gap + right.width(),
        None => left.width(),
    };
    let mut canvas = RgbaImage::from_pixel(
        width,
        height,
        Rgba([background[0], background[1], background[2], 255]),
    );

    for (x, y, pixel) in left.enumerate_pixels() {
        canvas.put_pixel(x, y, *pixel);
    }
    if let Some(right) = right {
        let offset = left.width() + gap;
        for (x, y, pixel) in right.enumerate_pixels() {
            canvas.put_pixel(offset + x, y, *pixel);
        }
    }
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, color: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(width, height, Rgba(color))
    }

    #[test]
    fn joins_two_pages_with_gap() {
        let left = solid(10, 20, [255, 0, 0, 255]);
        let right = solid(12, 20, [0, 0, 255, 255]);
        let spread = compose_horizontal(&left, Some(&right), 4, [0, 0, 0]);
        assert_eq!((spread.width(), spread.height()), (26, 20));
        assert_eq!(spread.get_pixel(0, 0)[0], 255, "左侧应为左页");
        assert_eq!(spread.get_pixel(25, 0)[2], 255, "右侧应为右页");
        assert_eq!(
            &spread.get_pixel(12, 10).0[0..3],
            &[0, 0, 0],
            "中间应为间隙色"
        );
    }

    #[test]
    fn zero_gap_produces_seamless_join() {
        let left = solid(5, 5, [1, 2, 3, 255]);
        let right = solid(5, 5, [4, 5, 6, 255]);
        let spread = compose_horizontal(&left, Some(&right), 0, [0, 0, 0]);
        assert_eq!(spread.width(), 10);
        assert_eq!(&spread.get_pixel(4, 0).0[0..3], &[1, 2, 3]);
        assert_eq!(&spread.get_pixel(5, 0).0[0..3], &[4, 5, 6]);
    }

    #[test]
    fn mismatched_heights_are_padded_with_background() {
        let left = solid(4, 10, [255, 255, 255, 255]);
        let right = solid(4, 6, [0, 0, 0, 255]);
        let spread = compose_horizontal(&left, Some(&right), 2, [128, 128, 128]);
        assert_eq!((spread.width(), spread.height()), (10, 10));
        assert_eq!(
            &spread.get_pixel(9, 9).0[0..3],
            &[128, 128, 128],
            "底部应补背景色"
        );
    }

    #[test]
    fn single_page_spread_keeps_left_page_only() {
        let left = solid(6, 8, [10, 20, 30, 255]);
        let spread = compose_horizontal(&left, None, 4, [0, 0, 0]);
        assert_eq!((spread.width(), spread.height()), (6, 8));
    }
}
