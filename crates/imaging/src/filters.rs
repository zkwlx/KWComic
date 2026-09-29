//! 图像滤镜与旋转（见 `docs/04` 第 5.3 节）。

use image::RgbaImage;

/// 滤镜参数，范围 -100..=100（0 = 不变）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Filters {
    pub brightness: i16,
    pub contrast: i16,
    pub gamma: i16,
}

impl Filters {
    pub const NONE: Filters = Filters {
        brightness: 0,
        contrast: 0,
        gamma: 0,
    };

    pub fn is_none(&self) -> bool {
        *self == Filters::NONE
    }

    /// 缓存键片段，例如 `b-10c0g20`。
    pub fn cache_key(&self) -> String {
        format!("b{}c{}g{}", self.brightness, self.contrast, self.gamma)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rotation {
    #[default]
    None,
    Cw90,
    Cw180,
    Cw270,
}

/// 生成 256 项 LUT：先亮度/对比度，再伽马。
pub fn build_lut(filters: &Filters) -> [u8; 256] {
    // 亮度为直接加减的灰阶量（-100..=100 对应 -100..=100 级），保证滑杆行为可预期
    let brightness = f32::from(filters.brightness.clamp(-100, 100));
    let contrast = (f32::from(filters.contrast.clamp(-100, 100)) / 100.0) * 1.5 + 1.0;
    let gamma = {
        let g = f32::from(filters.gamma.clamp(-100, 100)) / 100.0;
        if g >= 0.0 { 1.0 + g } else { 1.0 / (1.0 - g) }
    };
    let exponent = 1.0 / gamma;

    let mut lut = [0u8; 256];
    for (value, slot) in lut.iter_mut().enumerate() {
        let mut v = value as f32 + brightness;
        v = (v - 128.0) * contrast + 128.0;
        v = (v.max(0.0) / 255.0).powf(exponent) * 255.0;
        *slot = v.round().clamp(0.0, 255.0) as u8;
    }
    lut
}

/// 原地应用滤镜（逐像素 LUT）。
pub fn apply_filters(image: &mut RgbaImage, filters: &Filters) {
    if filters.is_none() {
        return;
    }
    let lut = build_lut(filters);
    for pixel in image.pixels_mut() {
        let channels = pixel.0;
        pixel.0 = [
            lut[usize::from(channels[0])],
            lut[usize::from(channels[1])],
            lut[usize::from(channels[2])],
            channels[3],
        ];
    }
}

/// 返回旋转后的图像（不修改入参）。
pub fn apply_rotation(image: &RgbaImage, rotation: Rotation) -> RgbaImage {
    let (width, height) = (image.width(), image.height());
    match rotation {
        Rotation::None => image.clone(),
        Rotation::Cw90 => {
            let mut out = RgbaImage::new(height, width);
            for (x, y, pixel) in image.enumerate_pixels() {
                out.put_pixel(height - 1 - y, x, *pixel);
            }
            out
        }
        Rotation::Cw180 => {
            let mut out = RgbaImage::new(width, height);
            for (x, y, pixel) in image.enumerate_pixels() {
                out.put_pixel(width - 1 - x, height - 1 - y, *pixel);
            }
            out
        }
        Rotation::Cw270 => {
            let mut out = RgbaImage::new(height, width);
            for (x, y, pixel) in image.enumerate_pixels() {
                out.put_pixel(y, width - 1 - x, *pixel);
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn gray(value: u8) -> RgbaImage {
        RgbaImage::from_pixel(2, 2, Rgba([value, value, value, 255]))
    }

    #[test]
    fn no_filters_is_a_noop() {
        let mut image = gray(100);
        apply_filters(&mut image, &Filters::NONE);
        assert_eq!(image.get_pixel(0, 0)[0], 100);
    }

    #[test]
    fn brightness_shifts_and_clamps() {
        let mut brighter = gray(100);
        apply_filters(
            &mut brighter,
            &Filters {
                brightness: 20,
                ..Filters::NONE
            },
        );
        assert_eq!(brighter.get_pixel(0, 0)[0], 120);

        let mut darker = gray(100);
        apply_filters(
            &mut darker,
            &Filters {
                brightness: -30,
                ..Filters::NONE
            },
        );
        assert_eq!(darker.get_pixel(0, 0)[0], 70);

        let mut upper = gray(250);
        apply_filters(
            &mut upper,
            &Filters {
                brightness: 50,
                ..Filters::NONE
            },
        );
        assert_eq!(upper.get_pixel(0, 0)[0], 255);

        let mut lower = gray(10);
        apply_filters(
            &mut lower,
            &Filters {
                brightness: -50,
                ..Filters::NONE
            },
        );
        assert_eq!(lower.get_pixel(0, 0)[0], 0);
    }

    #[test]
    fn contrast_pivots_around_mid_gray() {
        let mut bright = gray(200);
        apply_filters(
            &mut bright,
            &Filters {
                contrast: 50,
                ..Filters::NONE
            },
        );
        assert!(bright.get_pixel(0, 0)[0] > 200, "高光应更亮");

        let mut dark = gray(50);
        apply_filters(
            &mut dark,
            &Filters {
                contrast: 50,
                ..Filters::NONE
            },
        );
        assert!(dark.get_pixel(0, 0)[0] < 50, "暗部应更暗");
    }

    #[test]
    fn gamma_negative_darkens_positive_brightens() {
        let mut dark = gray(128);
        apply_filters(
            &mut dark,
            &Filters {
                gamma: -50,
                ..Filters::NONE
            },
        );
        assert!(dark.get_pixel(0, 0)[0] < 128);

        let mut bright = gray(128);
        apply_filters(
            &mut bright,
            &Filters {
                gamma: 50,
                ..Filters::NONE
            },
        );
        assert!(bright.get_pixel(0, 0)[0] > 128);
    }

    #[test]
    fn alpha_is_preserved() {
        let mut image = RgbaImage::from_pixel(1, 1, Rgba([10, 10, 10, 77]));
        apply_filters(
            &mut image,
            &Filters {
                brightness: 40,
                ..Filters::NONE
            },
        );
        assert_eq!(image.get_pixel(0, 0)[3], 77);
    }

    #[test]
    fn rotation_swaps_dimensions_and_moves_pixels() {
        let mut image = RgbaImage::new(3, 2);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            *pixel = Rgba([x as u8, y as u8, 0, 255]);
        }
        let rotated = apply_rotation(&image, Rotation::Cw90);
        assert_eq!((rotated.width(), rotated.height()), (2, 3));
        assert_eq!(rotated.get_pixel(1, 0), image.get_pixel(0, 0));
    }

    #[test]
    fn cache_key_reflects_parameters() {
        let filters = Filters {
            brightness: -10,
            contrast: 0,
            gamma: 20,
        };
        assert_eq!(filters.cache_key(), "b-10c0g20");
        assert!(!filters.is_none());
        assert!(Filters::NONE.is_none());
    }
}
