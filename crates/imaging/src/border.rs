//! 扫描件留白检测（`docs/06` READ-32）：从四边向内找出「内容框」。
//!
//! 只做**纯函数**：给定一张页图，返回内容框 `(x, y, w, h)`。裁剪动作由渲染管线
//! （`crates/app/src/reader/pages/pipeline.rs`）按这个框做——`imaging` 不碰管线策略。
//!
//! 判定规则（保守优先，宁可少裁）：
//! - 从每条边向内看：整行 / 整列**颜色统一**（每通道极差 ≤ [`UNIFORM_TOLERANCE`]）
//!   且与「该边最外一圈」颜色接近（每通道差 ≤ [`EDGE_TOLERANCE`]）→ 算留白；
//! - 遇到第一条不满足的行 / 列就停；
//! - 每条边最多裁掉 [`MAX_CROP_RATIO`]（防止把整页内容误判成留白）。

use image::RgbaImage;

/// 整行 / 整列算「颜色统一」的每通道极差。
const UNIFORM_TOLERANCE: i16 = 8;
/// 留白行 / 列与最外一圈颜色的每通道差。
const EDGE_TOLERANCE: i16 = 8;
/// 每条边最多裁掉的比例（按对应边的长度算）。
const MAX_CROP_RATIO: f32 = 0.25;
/// 小于这个尺寸的图不裁（缩略图 / 极端小图没必要，也避免把「全白小图」裁没）。
const MIN_DIMENSION: u32 = 24;

/// 内容框 `(x, y, 宽, 高)`；没有可裁的留白时就是整图。
pub fn detect_content_box(image: &RgbaImage) -> (u32, u32, u32, u32) {
    let (width, height) = (image.width(), image.height());
    if width < MIN_DIMENSION || height < MIN_DIMENSION {
        return (0, 0, width, height);
    }
    let max_x = ((width as f32 * MAX_CROP_RATIO) as u32).max(1);
    let max_y = ((height as f32 * MAX_CROP_RATIO) as u32).max(1);

    let mut left = 0;
    while left < max_x && column_is_border(image, left, line_color(image, left, true)) {
        left += 1;
    }
    let mut right = width - 1;
    while right > width - 1 - max_x
        && column_is_border(image, right, line_color(image, right, true))
    {
        right -= 1;
    }
    let mut top = 0;
    while top < max_y && row_is_border(image, top, line_color(image, top, false)) {
        top += 1;
    }
    let mut bottom = height - 1;
    while bottom > height - 1 - max_y
        && row_is_border(image, bottom, line_color(image, bottom, false))
    {
        bottom -= 1;
    }
    let crop_width = right.saturating_sub(left) + 1;
    let crop_height = bottom.saturating_sub(top) + 1;
    if crop_width < 2 || crop_height < 2 {
        return (0, 0, width, height);
    }
    (left, top, crop_width, crop_height)
}

/// 第 `index` 行（`vertical = false`）或第 `index` 列（`vertical = true`）的「代表色」：
/// 取与相邻像素同样的方式取首像素就够——留白行本来就要求颜色统一。
fn line_color(image: &RgbaImage, index: u32, vertical: bool) -> [i16; 4] {
    let pixel = if vertical {
        image.get_pixel(index, 0)
    } else {
        image.get_pixel(0, index)
    };
    [
        i16::from(pixel.0[0]),
        i16::from(pixel.0[1]),
        i16::from(pixel.0[2]),
        i16::from(pixel.0[3]),
    ]
}

/// 一列是否算留白：整列颜色统一，且与 `edge`（最外一圈的颜色）接近。
fn column_is_border(image: &RgbaImage, x: u32, edge: [i16; 4]) -> bool {
    let mut min = [255i16; 4];
    let mut max = [0i16; 4];
    for y in 0..image.height() {
        let pixel = image.get_pixel(x, y).0;
        for channel in 0..4 {
            let value = i16::from(pixel[channel]);
            min[channel] = min[channel].min(value);
            max[channel] = max[channel].max(value);
        }
    }
    (0..4).all(|channel| {
        max[channel] - min[channel] <= UNIFORM_TOLERANCE
            && (min[channel] - edge[channel]).abs() <= EDGE_TOLERANCE
    })
}

/// 一行是否算留白。
fn row_is_border(image: &RgbaImage, y: u32, edge: [i16; 4]) -> bool {
    let mut min = [255i16; 4];
    let mut max = [0i16; 4];
    for x in 0..image.width() {
        let pixel = image.get_pixel(x, y).0;
        for channel in 0..4 {
            let value = i16::from(pixel[channel]);
            min[channel] = min[channel].min(value);
            max[channel] = max[channel].max(value);
        }
    }
    (0..4).all(|channel| {
        max[channel] - min[channel] <= UNIFORM_TOLERANCE
            && (min[channel] - edge[channel]).abs() <= EDGE_TOLERANCE
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use image::Rgba;

    /// 白底 + 中间一块内容（内容到边时不裁）。
    fn page_with_border(border: u8, content: [u8; 4]) -> RgbaImage {
        let mut image = RgbaImage::from_pixel(400, 600, Rgba([border, border, border, 255]));
        for y in 40..560 {
            for x in 40..360 {
                image.put_pixel(x, y, Rgba(content));
            }
        }
        image
    }

    #[test]
    fn detects_white_border() {
        let image = page_with_border(255, [30, 30, 200, 255]);
        assert_eq!(detect_content_box(&image), (40, 40, 320, 520));
    }

    #[test]
    fn detects_black_border() {
        let image = page_with_border(0, [230, 30, 30, 255]);
        assert_eq!(detect_content_box(&image), (40, 40, 320, 520));
    }

    #[test]
    fn content_to_the_edge_is_kept() {
        // 内容到边：行列颜色都不统一（两个方向都随坐标变化）→ 不裁
        let mut image = RgbaImage::from_pixel(400, 600, Rgba([200, 120, 60, 255]));
        for y in 0..600 {
            for x in 0..400 {
                image.put_pixel(
                    x,
                    y,
                    Rgba([(x % 64) as u8 * 4, (y % 32) as u8 * 8, 60, 255]),
                );
            }
        }
        assert_eq!(detect_content_box(&image), (0, 0, 400, 600));
    }

    #[test]
    fn crop_is_capped_per_edge() {
        // 整页都是留白色：每条边最多裁 25%（400×600 的图 → 100 / 150）
        let image = RgbaImage::from_pixel(400, 600, Rgba([255, 255, 255, 255]));
        assert_eq!(detect_content_box(&image), (100, 150, 200, 300));
    }

    #[test]
    fn tiny_images_are_not_cropped() {
        let image = RgbaImage::from_pixel(12, 16, Rgba([255, 255, 255, 255]));
        assert_eq!(detect_content_box(&image), (0, 0, 12, 16));
    }
}
