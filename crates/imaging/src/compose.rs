//! 双页合成（见 `docs/04` 第 6 节 spread 规则）。

use image::{Rgba, RgbaImage};

use crate::decode::ImagingError;
use crate::resize::{ResizeAlgorithm, resize_to};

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

/// 双页展开的「尽量占满」合成（用户 2026-10-05）。
///
/// - 每页先各自按 `target`（物理像素的视口）做 contain：比例不同的两页会得到**不同缩放**
///   ——能撑满高度的就撑满，短的那页不再被长页拖着一起缩、屏幕下方留一大块空白；
/// - 两页按各自缩放排不下（总宽超出 target）时退回**整体等比缩放**（等于原来的 contain 行为，
///   绝不裁切）；只有两页都又高又宽才会走到这里；
/// - 两页高度不同时在画布里**垂直居中**（旧行为是顶对齐，短页看着更小）。
pub fn compose_spread_maximized(
    left: &RgbaImage,
    right: &RgbaImage,
    gap: u32,
    target: (u32, u32),
    algorithm: ResizeAlgorithm,
) -> Result<RgbaImage, ImagingError> {
    let pages = [left, right];
    let target_width = target.0.max(1) as f32;
    let target_height = target.1.max(1) as f32;
    let ideal: Vec<f32> = pages
        .iter()
        .map(|image| {
            (target_width / image.width().max(1) as f32)
                .min(target_height / image.height().max(1) as f32)
        })
        .collect();
    let total_width: f32 = pages
        .iter()
        .zip(ideal.iter())
        .map(|(image, scale)| image.width() as f32 * scale)
        .sum::<f32>()
        + gap as f32;
    let scales: Vec<f32> = if total_width <= target_width {
        ideal
    } else {
        let raw_width: f32 =
            pages.iter().map(|image| image.width() as f32).sum::<f32>() + gap as f32;
        let tall = pages.iter().map(|image| image.height()).max().unwrap_or(1) as f32;
        let uniform = (target_width / raw_width).min(if tall > 0.0 {
            target_height / tall
        } else {
            1.0
        });
        vec![uniform.min(1.0); pages.len()]
    };

    let sizes: Vec<(u32, u32)> = pages
        .iter()
        .zip(scales.iter())
        .map(|(image, scale)| {
            (
                ((image.width() as f32 * scale).round() as u32).max(1),
                ((image.height() as f32 * scale).round() as u32).max(1),
            )
        })
        .collect();
    let canvas_height = sizes.iter().map(|size| size.1).max().unwrap_or(1);
    let canvas_width =
        sizes.iter().map(|size| size.0).sum::<u32>() + gap * (sizes.len().saturating_sub(1) as u32);
    let mut canvas = RgbaImage::from_pixel(canvas_width, canvas_height, Rgba([0, 0, 0, 255]));
    let mut x = 0u32;
    for (image, size) in pages.iter().zip(sizes.iter()) {
        let scaled = if (image.width(), image.height()) == *size {
            (*image).clone()
        } else {
            resize_to(image, *size, algorithm)?
        };
        let y = (canvas_height.saturating_sub(size.1)) / 2;
        for (px, py, pixel) in scaled.enumerate_pixels() {
            canvas.put_pixel(x + px, y + py, *pixel);
        }
        x += size.0 + gap;
    }
    Ok(canvas)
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

    /// 用户 2026-10-05：双页里"短一点"的那页此前只能跟着长页一起缩、下面留一大块空白。
    /// 现在两页各自撑满高度，整组仍不超出 target 宽。
    #[test]
    fn maximized_spread_fills_height_for_both_pages() {
        let short = solid(700, 900, [200, 100, 50, 255]);
        let tall = solid(800, 1200, [10, 20, 30, 255]);
        let composed =
            compose_spread_maximized(&short, &tall, 8, (1280, 760), ResizeAlgorithm::Lanczos3)
                .expect("合成");
        assert_eq!(composed.height(), 760, "两页都应撑满高度");
        // 左 700×900 按 760/900 → 591 宽；右 800×1200 按 760/1200 → 507 宽；合计 ≈1106
        assert!(
            (1100..=1112).contains(&composed.width()),
            "两页都应尽量大且不超视口：{}",
            composed.width()
        );
    }

    /// 两页都又高又宽、各自撑满排不下时：退回整体等比缩放（旧的 contain 行为），不裁切。
    #[test]
    fn maximized_spread_falls_back_to_uniform_when_too_wide() {
        let left = solid(1600, 1100, [1, 2, 3, 255]);
        let right = solid(1600, 1100, [4, 5, 6, 255]);
        let composed =
            compose_spread_maximized(&left, &right, 8, (1280, 760), ResizeAlgorithm::Lanczos3)
                .expect("合成");
        assert!(
            composed.width() <= 1292 && composed.height() <= 760,
            "退回应刚好放得下：{}×{}",
            composed.width(),
            composed.height()
        );
        assert!(
            composed.width() >= 1270,
            "等比缩放后宽度应接近视口：{}",
            composed.width()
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
