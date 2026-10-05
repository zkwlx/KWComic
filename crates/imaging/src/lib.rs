//! 图像管线：解码 → 滤镜 → 旋转 → 缩放 → 编码（见 `docs/04` 第 5–7 节）。
//!
//! 设计要点：
//! - 只交付"够用"的像素：屏幕适配走 `resize`，放大走 `tile`，双页走 `spread`，无需变换时 `passthrough`；
//! - 长生命周期缓存只存**编码后的字节**，全分辨率位图用完即释放（一张 4K 页 = 96 MB）。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod cache;
pub mod compose;
pub mod decode;
pub mod encode;
pub mod filters;
pub mod pipeline;
pub mod resize;

pub use cache::{ByteLru, CacheStats};
pub use compose::{compose_horizontal, compose_spread_maximized};
pub use decode::{
    DecodedImage, ImagingError, MAX_DIMENSION, MAX_PIXELS, MAX_TALL_DIMENSION, decode, decode_wide,
    decode_with_max_dimension, prewarm_native_codecs, probe_dimensions,
};
pub use encode::{OutputFormat, choose_format, encode_image, has_alpha};
pub use filters::{Filters, Rotation, apply_filters, apply_rotation};
pub use pipeline::{DeliveryMode, RenderOptions, RenderOutcome, plan_delivery, render};
pub use resize::{FitMode, ResizeAlgorithm, fit_size, resize_to};
