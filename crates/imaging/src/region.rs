//! 区域交付（`docs/17` #5 第一步）：从整页像素里取一块出来缩放，交付尺寸只跟区域有关。
//!
//! 动机：阅读管线原来只有「整页 → 目标尺寸」一条路。放大镜（READ-20）只显示指针周围
//! 一小块，却要解码 + 缩放 + 上传整页（4K 页放大 2× 时交付 3200×4800 ≈ 15M 像素），
//! 交付量与镜片面积无关。先把区域裁出来再缩，交付量就压到「区域像素」量级。
//!
//! 越界语义：区域允许越出源图（放大镜在页面边缘 / 指针在页面外时就是这样），
//! 越界部分交付**透明**像素——镜片自己的背景色透出来，与「指针到页面外」的既有观感一致。
//! 越界只发生在交付侧：源图本身一行都不改。

use image::{Rgba, RgbaImage};

use crate::decode::ImagingError;
use crate::resize::{ResizeAlgorithm, resize_to};

/// 源图上的像素矩形：`x` / `y` 允许为负、右下角允许越出源图（见模块注释）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRegion {
    pub x: i64,
    pub y: i64,
    pub width: u32,
    pub height: u32,
}

/// 归一化窗口（0..1，允许越界）：与具体图像尺寸无关的区域描述。
///
/// 渲染管线用它表达「只交付这一块」（`docs/17` #5）：坐标是**目标图**的比例，
/// `x` / `y` 可以为负、右 / 下边可以 > 1（放大镜在页面边缘就是这种）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NormalizedRegion {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl NormalizedRegion {
    /// 整图窗口（`None` 的等价物，双页区域合成等地方用）。
    pub const WHOLE: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };

    /// 归一化窗口 → 像素矩形：四舍五入、宽高至少 1 像素、允许越界（越界部分交付透明）。
    pub fn to_pixels(self, size: (u32, u32)) -> PixelRegion {
        let width = f64::from(size.0);
        let height = f64::from(size.1);
        let left = (f64::from(self.x) * width).round() as i64;
        let top = (f64::from(self.y) * height).round() as i64;
        let right = (f64::from(self.x + self.width) * width).round() as i64;
        let bottom = (f64::from(self.y + self.height) * height).round() as i64;
        PixelRegion {
            x: left,
            y: top,
            width: right.saturating_sub(left).clamp(1, i64::from(u32::MAX)) as u32,
            height: bottom.saturating_sub(top).clamp(1, i64::from(u32::MAX)) as u32,
        }
    }
}

/// 一次区域交付的请求。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionRequest {
    /// 要取的区域（源图像素；允许越界）。
    pub region: PixelRegion,
    /// 交付尺寸（像素）：区域按这个尺寸重采样，越界处补透明。
    pub target: (u32, u32),
    pub algorithm: ResizeAlgorithm,
}

/// 透明像素（`RgbaImage::from_pixel` 的填充色）。
const TRANSPARENT: Rgba<u8> = Rgba([0, 0, 0, 0]);

/// 裁出 `region` 与源图相交的部分，缩放到它在交付图里占的尺寸，再摆到透明画布上。
///
/// 返回图尺寸恒为 `request.target`，便于调用方按「区域 = 镜片矩形」直接摆放。
pub fn deliver_region(
    image: &RgbaImage,
    request: RegionRequest,
) -> Result<RgbaImage, ImagingError> {
    let target = (request.target.0.max(1), request.target.1.max(1));
    let region = PixelRegion {
        width: request.region.width.max(1),
        height: request.region.height.max(1),
        ..request.region
    };
    let Some(clip) = intersect_with_image(image, region) else {
        // 整块都在源图外：一张透明图，尺寸仍然是调用方要的
        return Ok(RgbaImage::from_pixel(target.0, target.1, TRANSPARENT));
    };
    let cropped = crop_in_bounds(image, clip);
    let clip_target = proportional_target(clip, region, target);
    let resized = resize_to(&cropped, clip_target, request.algorithm)?;
    if clip == region {
        // 常见路径（区域完全在源图内）：没有越界，不用再摆一次
        return Ok(resized);
    }
    let mut delivered = RgbaImage::from_pixel(target.0, target.1, TRANSPARENT);
    let offset = clip_offset_in_target(clip, region, target);
    image::imageops::replace(&mut delivered, &resized, offset.0, offset.1);
    Ok(delivered)
}

/// 区域与源图的相交矩形；完全不相交时返回 `None`。
fn intersect_with_image(image: &RgbaImage, region: PixelRegion) -> Option<PixelRegion> {
    let left = region.x.max(0);
    let top = region.y.max(0);
    let right = region
        .x
        .saturating_add(i64::from(region.width))
        .min(i64::from(image.width()));
    let bottom = region
        .y
        .saturating_add(i64::from(region.height))
        .min(i64::from(image.height()));
    if right <= left || bottom <= top {
        return None;
    }
    Some(PixelRegion {
        x: left,
        y: top,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    })
}

/// 相交部分在交付图里占的尺寸（按面积比例换算，至少 1 像素）。
fn proportional_target(clip: PixelRegion, region: PixelRegion, target: (u32, u32)) -> (u32, u32) {
    let width = f64::from(clip.width) / f64::from(region.width) * f64::from(target.0);
    let height = f64::from(clip.height) / f64::from(region.height) * f64::from(target.1);
    (
        width.round().max(1.0) as u32,
        height.round().max(1.0) as u32,
    )
}

/// 相交矩形的左上角在交付图里的位置（像素）。
fn clip_offset_in_target(clip: PixelRegion, region: PixelRegion, target: (u32, u32)) -> (i64, i64) {
    let x = clip.x.saturating_sub(region.x) as f64 / f64::from(region.width) * f64::from(target.0);
    let y = clip.y.saturating_sub(region.y) as f64 / f64::from(region.height) * f64::from(target.1);
    (x.round() as i64, y.round() as i64)
}

/// 从源图上取一块（调用方保证已在图内）。
fn crop_in_bounds(image: &RgbaImage, region: PixelRegion) -> RgbaImage {
    image::imageops::crop_imm(
        image,
        region.x as u32,
        region.y as u32,
        region.width,
        region.height,
    )
    .to_image()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use image::RgbaImage;

    /// 左上角像素 = (10, 20, 30, 250)，其余 = (200, 0, 0, 255) 的 4×4 源图。
    fn sample() -> RgbaImage {
        let mut image = RgbaImage::from_pixel(4, 4, Rgba([200, 0, 0, 255]));
        image.put_pixel(0, 0, Rgba([10, 20, 30, 250]));
        image
    }

    fn request(region: PixelRegion, target: (u32, u32)) -> RegionRequest {
        RegionRequest {
            region,
            target,
            algorithm: ResizeAlgorithm::Nearest,
        }
    }

    #[test]
    fn in_bounds_region_is_cropped_to_target() {
        let image = sample();
        let region = PixelRegion {
            x: 1,
            y: 1,
            width: 2,
            height: 3,
        };
        let delivered = deliver_region(&image, request(region, (2, 3))).unwrap();
        assert_eq!((delivered.width(), delivered.height()), (2, 3));
        assert!(
            delivered
                .pixels()
                .all(|pixel| *pixel == Rgba([200, 0, 0, 255])),
            "区域完全在图内时不应有透明像素"
        );
    }

    #[test]
    fn out_of_bounds_region_is_padded_with_transparent_pixels() {
        let image = sample();
        // 从 (-2, -1) 取 4×3：与源图相交的部分是 (0,0)-(2,2)
        let region = PixelRegion {
            x: -2,
            y: -1,
            width: 4,
            height: 3,
        };
        let delivered = deliver_region(&image, request(region, (4, 3))).unwrap();
        assert_eq!((delivered.width(), delivered.height()), (4, 3));
        // 左上角 2×1 完全在源图外 → 透明
        for (x, y) in [(0, 0), (1, 0)] {
            assert_eq!(
                delivered.get_pixel(x, y),
                &TRANSPARENT,
                "({x},{y}) 应为透明"
            );
        }
        // 源图 (0,0) 落在交付图 (2,1)
        assert_eq!(delivered.get_pixel(2, 1), &Rgba([10, 20, 30, 250]));
        assert_eq!(delivered.get_pixel(2, 2), &Rgba([200, 0, 0, 255]));
    }

    #[test]
    fn region_fully_outside_source_is_all_transparent() {
        let image = sample();
        let region = PixelRegion {
            x: 10,
            y: 10,
            width: 2,
            height: 2,
        };
        let delivered = deliver_region(&image, request(region, (2, 2))).unwrap();
        assert_eq!((delivered.width(), delivered.height()), (2, 2));
        assert!(delivered.pixels().all(|pixel| *pixel == TRANSPARENT));
    }

    #[test]
    fn normalized_region_maps_to_pixels_with_rounding_and_allows_overflow() {
        let size = (400, 600);
        assert_eq!(
            NormalizedRegion::WHOLE.to_pixels(size),
            PixelRegion {
                x: 0,
                y: 0,
                width: 400,
                height: 600
            }
        );
        assert_eq!(
            NormalizedRegion {
                x: 0.25,
                y: -0.5,
                width: 0.5,
                height: 1.0,
            }
            .to_pixels(size),
            PixelRegion {
                x: 100,
                y: -300,
                width: 200,
                height: 600
            }
        );
        // 退化输入：宽高至少 1 像素
        let degenerate = NormalizedRegion {
            x: 0.5,
            y: 0.5,
            width: 0.0,
            height: -0.2,
        }
        .to_pixels(size);
        assert_eq!((degenerate.width, degenerate.height), (1, 1));
    }

    #[test]
    fn scaled_region_keeps_target_size_and_samples_the_right_part() {
        let image = sample();
        // 取右上角 2×2（全是 (200,0,0,255)）+ 左侧 2px 越界 → 交付 4×2
        let region = PixelRegion {
            x: -2,
            y: 0,
            width: 4,
            height: 2,
        };
        let delivered = deliver_region(&image, request(region, (4, 2))).unwrap();
        assert_eq!((delivered.width(), delivered.height()), (4, 2));
        assert!(delivered.get_pixel(0, 0).0[3] == 0, "左半应为透明");
        assert!(delivered.get_pixel(3, 1).0[3] == 255, "右半应有源图像素");
    }
}
