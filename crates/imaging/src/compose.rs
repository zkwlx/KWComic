//! 双页合成（见 `docs/04` 第 6 节 spread 规则）。

use image::{Rgba, RgbaImage};

use crate::decode::ImagingError;
use crate::region::{NormalizedRegion, PixelRegion, RegionRequest, deliver_region};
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

/// 双页最大化合成的排版：整张画布尺寸 + 每页在画布里的摆放矩形 `(x, y, 宽, 高)`。
///
/// 布局只由两页的源尺寸、间隙与目标尺寸决定；[`compose_spread_maximized`]（整张合成）与
/// [`deliver_spread_region`]（只合成一块）共用它，保证两条路的排版完全一致。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpreadPlan {
    /// 整张合成图的尺寸（物理像素）。
    pub canvas: (u32, u32),
    /// 每页在画布里的摆放矩形。
    pub placements: [(u32, u32, u32, u32); 2],
}

/// 计算双页展开「尽量占满」的排版（规则见 [`compose_spread_maximized`]）。
pub fn plan_spread_maximized(pages: [(u32, u32); 2], gap: u32, target: (u32, u32)) -> SpreadPlan {
    let target_width = target.0.max(1) as f32;
    let target_height = target.1.max(1) as f32;
    let fit = |page: (u32, u32)| {
        (target_width / page.0.max(1) as f32).min(target_height / page.1.max(1) as f32)
    };
    let ideal = [fit(pages[0]), fit(pages[1])];
    let ideal_width = |page: (u32, u32)| page.0 as f32 * fit(page);
    let total_width = ideal_width(pages[0]) + ideal_width(pages[1]) + gap as f32;
    let scales = if total_width <= target_width {
        ideal
    } else {
        let raw_width = pages[0].0 as f32 + pages[1].0 as f32 + gap as f32;
        let tall = pages[0].1.max(pages[1].1).max(1) as f32;
        let uniform = (target_width / raw_width).min(if tall > 0.0 {
            target_height / tall
        } else {
            1.0
        });
        // 不回退到「不放大」：整体等比缩放（相当于旧的 contain）本来就允许放大，
        // 夹掉会坑小尺寸页——1024×1024 的两页在 Retina 下排不下时保持 1:1，
        // 整屏缩在中间、宽高都没占满（用户 2026-10-16 反馈，见 pipeline 的 target）。
        [uniform; 2]
    };

    let scaled = |page: (u32, u32), scale: f32| -> (u32, u32) {
        (
            ((page.0 as f32 * scale).round() as u32).max(1),
            ((page.1 as f32 * scale).round() as u32).max(1),
        )
    };
    let sizes = [scaled(pages[0], scales[0]), scaled(pages[1], scales[1])];
    let canvas_height = sizes[0].1.max(sizes[1].1).max(1);
    let canvas_width = sizes[0]
        .0
        .saturating_add(gap)
        .saturating_add(sizes[1].0)
        .max(1);
    SpreadPlan {
        canvas: (canvas_width, canvas_height),
        placements: [
            (0, (canvas_height - sizes[0].1) / 2, sizes[0].0, sizes[0].1),
            (
                sizes[0].0.saturating_add(gap),
                (canvas_height - sizes[1].1) / 2,
                sizes[1].0,
                sizes[1].1,
            ),
        ],
    }
}

/// 双页展开的「尽量占满」合成（用户 2026-10-05）。
///
/// - 每页先各自按 `target`（物理像素的视口）做 contain：比例不同的两页会得到**不同缩放**
///   ——能撑满高度的就撑满，短的那页不再被长页拖着一起缩、屏幕下方留一大块空白；
/// - 两页按各自缩放排不下（总宽超出 target）时退回**整体等比缩放**（等于原来的 contain 行为，
///   绝不裁切，**允许放大**：小尺寸页同样要放大到占满宽或高，不能缩在屏幕中间，
///   见 `square_pages_fill_width_in_uniform_fallback`）；只有两页并排装不下才会走到这里；
/// - 两页高度不同时在画布里**垂直居中**（旧行为是顶对齐，短页看着更小）。
pub fn compose_spread_maximized(
    left: &RgbaImage,
    right: &RgbaImage,
    gap: u32,
    target: (u32, u32),
    algorithm: ResizeAlgorithm,
) -> Result<RgbaImage, ImagingError> {
    let pages = [
        (left.width(), left.height()),
        (right.width(), right.height()),
    ];
    let plan = plan_spread_maximized(pages, gap, target);
    let mut canvas = RgbaImage::from_pixel(plan.canvas.0, plan.canvas.1, Rgba([0, 0, 0, 255]));
    for (image, (x, y, width, height)) in [left, right].iter().zip(plan.placements) {
        let scaled = if (image.width(), image.height()) == (width, height) {
            (*image).clone()
        } else {
            resize_to(image, (width, height), algorithm)?
        };
        image::imageops::replace(&mut canvas, &scaled, i64::from(x), i64::from(y));
    }
    Ok(canvas)
}

/// 区域化双页合成的请求（`docs/17` #5 第二步）：只产出 `region` 那一块。
pub struct SpreadRegionRequest<'a> {
    pub left: &'a RgbaImage,
    pub right: &'a RgbaImage,
    /// 两页之间的物理间隙（与 [`compose_spread_maximized`] 的 `gap` 同一个值）。
    pub gap: u32,
    /// 整张画布的目标尺寸（与 [`compose_spread_maximized`] 的 `target` 同一个值）。
    pub canvas_target: (u32, u32),
    pub algorithm: ResizeAlgorithm,
    /// 要交付的窗口：相对**整张画布**的比例（允许越界）。
    pub region: NormalizedRegion,
    /// 交付尺寸（像素）。
    pub delivery: (u32, u32),
}

/// 只合成 `region` 这一块：每页只缩它落在区域里的部分，画布 = 交付尺寸。
///
/// 排版与 [`compose_spread_maximized`] 共用 [`plan_spread_maximized`]，所以区域里的像素
/// 与「整张合成再裁剪」逐块一致（±1 px 取整）。区域落在两页之外的部分（页间隙、短页留白）
/// 交付与整张合成相同的黑色底。
pub fn deliver_spread_region(request: SpreadRegionRequest) -> Result<RgbaImage, ImagingError> {
    let pages = [
        (request.left.width(), request.left.height()),
        (request.right.width(), request.right.height()),
    ];
    let plan = plan_spread_maximized(pages, request.gap, request.canvas_target);
    let delivery = (request.delivery.0.max(1), request.delivery.1.max(1));
    let region = request.region.to_pixels(plan.canvas);
    let mut canvas = RgbaImage::from_pixel(delivery.0, delivery.1, Rgba([0, 0, 0, 255]));
    for (image, placement) in [request.left, request.right].iter().zip(plan.placements) {
        let Some(clip) = intersect_placement(region, placement) else {
            continue;
        };
        let (dx, dy, width, height) = project_rect(
            clip,
            (region.x, region.y, region.width, region.height),
            delivery,
        );
        let page_rect = (0, 0, placement.2.max(1), placement.3.max(1));
        let source = project_rect(
            (
                clip.0 - i64::from(placement.0),
                clip.1 - i64::from(placement.1),
                clip.2,
                clip.3,
            ),
            page_rect,
            (image.width().max(1), image.height().max(1)),
        );
        let part = deliver_region(
            image,
            RegionRequest {
                region: PixelRegion {
                    x: source.0,
                    y: source.1,
                    width: source.2,
                    height: source.3,
                },
                target: (width, height),
                algorithm: request.algorithm,
            },
        )?;
        image::imageops::replace(&mut canvas, &part, dx, dy);
    }
    Ok(canvas)
}

/// `region`（画布坐标）与一页摆放矩形的交集；空交集返回 `None`。
fn intersect_placement(
    region: PixelRegion,
    placement: (u32, u32, u32, u32),
) -> Option<(i64, i64, u32, u32)> {
    let left = region.x.max(i64::from(placement.0));
    let top = region.y.max(i64::from(placement.1));
    let right = region
        .x
        .saturating_add(i64::from(region.width))
        .min(i64::from(placement.0) + i64::from(placement.2));
    let bottom = region
        .y
        .saturating_add(i64::from(region.height))
        .min(i64::from(placement.1) + i64::from(placement.3));
    (right > left && bottom > top).then_some((
        left,
        top,
        (right - left) as u32,
        (bottom - top) as u32,
    ))
}

/// 把 `from` 坐标系里的一块矩形等比投影到 `to` 尺寸（四边取整、宽高至少 1）。
fn project_rect(
    rect: (i64, i64, u32, u32),
    from: (i64, i64, u32, u32),
    to: (u32, u32),
) -> (i64, i64, u32, u32) {
    let map = |value: i64, from_origin: i64, from_len: u32, to_len: u32| -> i64 {
        let offset = (value - from_origin) as f64 / f64::from(from_len.max(1)) * f64::from(to_len);
        offset.round() as i64
    };
    let x0 = map(rect.0, from.0, from.2, to.0);
    let y0 = map(rect.1, from.1, from.3, to.1);
    let x1 = map(rect.0 + i64::from(rect.2), from.0, from.2, to.0);
    let y1 = map(rect.1 + i64::from(rect.3), from.1, from.3, to.1);
    (x0, y0, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32)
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

    /// 排版计划与整张合成是同一套规则：画布尺寸一致、每页中心落在对应颜色上。
    #[test]
    fn plan_matches_the_full_composition() {
        let left = solid(100, 150, [255, 0, 0, 255]);
        let right = solid(120, 150, [0, 0, 255, 255]);
        let plan = plan_spread_maximized([(100, 150), (120, 150)], 8, (400, 300));
        let composed =
            compose_spread_maximized(&left, &right, 8, (400, 300), ResizeAlgorithm::Nearest)
                .expect("合成");
        assert_eq!(plan.canvas, (composed.width(), composed.height()));
        for (index, (x, y, width, height)) in plan.placements.iter().enumerate() {
            let expected = if index == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            let center = composed.get_pixel(x + width / 2, y + height / 2);
            assert_eq!(center.0, expected, "第 {index} 页中心颜色应一致");
        }
    }

    /// 区域化交付：尺寸 = 交付尺寸，窗口内像素与「整张合成再裁剪」对得上（纯色页比对）。
    #[test]
    fn spread_region_delivery_matches_the_full_composition() {
        let left = solid(100, 150, [255, 0, 0, 255]);
        let right = solid(100, 150, [0, 0, 255, 255]);
        let (gap, target) = (8, (400, 300));
        let composed =
            compose_spread_maximized(&left, &right, gap, target, ResizeAlgorithm::Nearest)
                .expect("合成");
        // 窗口横跨「左页 + 页间隙 + 右页」（画布 x ≈ 157..235，间隙在 192..200）
        let region = NormalizedRegion {
            x: 0.4,
            y: 0.25,
            width: 0.2,
            height: 0.5,
        };
        let canvas = plan_spread_maximized([(100, 150), (100, 150)], gap, target).canvas;
        let crop = region.to_pixels(canvas);
        let delivered = deliver_spread_region(SpreadRegionRequest {
            left: &left,
            right: &right,
            gap,
            canvas_target: target,
            algorithm: ResizeAlgorithm::Nearest,
            region,
            delivery: (crop.width, crop.height),
        })
        .expect("区域合成");
        assert_eq!(
            (delivered.width(), delivered.height()),
            (crop.width, crop.height)
        );
        // 两页在画布里整体等比放大到 192×288（uniform = 400/208 ≈ 1.92，允许上采样）：
        // 左页 0..192、间隙 192..200、右页 200..392；
        // 窗口是画布 x 157..235 → 交付图里 x<35 是左页（红）、35..43 是间隙（黑）、>43 是右页（蓝）。
        let mid_y = delivered.height() / 2;
        assert_eq!(delivered.get_pixel(8, mid_y).0, [255, 0, 0, 255]);
        assert_eq!(
            delivered.get_pixel(39, mid_y).0,
            [0, 0, 0, 255],
            "页间隙应与整张合成一致（黑）"
        );
        assert_eq!(delivered.get_pixel(50, mid_y).0, [0, 0, 255, 255]);
        // 与整张合成的同窗口逐点比对（允许边界重采样差异）
        for y in (0..delivered.height()).step_by(7) {
            for x in (0..delivered.width()).step_by(7) {
                let expected = composed.get_pixel(crop.x as u32 + x, crop.y as u32 + y);
                let actual = delivered.get_pixel(x, y);
                let close = expected
                    .0
                    .iter()
                    .zip(actual.0.iter())
                    .all(|(a, b)| (*a as i16 - *b as i16).abs() <= 40);
                assert!(
                    close,
                    "({x},{y}) 交付 {:?} 与整张合成 {:?} 差太多",
                    actual.0, expected.0
                );
            }
        }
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

    /// 回退路径必须允许放大：1024×1024 的两页在 Retina（视口 ×2）下并排装不下，
    /// 修复前缩放被夹在 1.0，整屏缩成 2064×1024（物理）、宽高都没占满
    /// （用户 2026-10-16 反馈：双页第 4/5 页四周都是黑边）。
    #[test]
    fn square_pages_fill_width_in_uniform_fallback() {
        let plan = plan_spread_maximized([(1024, 1024), (1024, 1024)], 16, (2560, 1536));
        assert!(
            plan.canvas.0 >= 2540,
            "回退后宽度应接近视口：{}×{}",
            plan.canvas.0,
            plan.canvas.1
        );
        assert!(
            plan.canvas.1 > 1200,
            "回退后高度应随宽度一起放大：{}×{}",
            plan.canvas.0,
            plan.canvas.1
        );
        for (_, _, width, height) in plan.placements {
            assert!(
                width > 1200 && height > 1200,
                "每页都应放大：{width}×{height}"
            );
        }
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
