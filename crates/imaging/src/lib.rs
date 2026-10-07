//! 图像工具：解码 / 滤镜 / 旋转 / 缩放 / 合成 / 编码（见 `docs/04` 第 5–7 节）。
//!
//! 设计要点：只提供**零件**（单步操作），"一页怎么变成交付像素"的编排在
//! `crates/app/src/reader/pages/` 的交付管线里（唯一一条渲染路径，见 `docs/15` R2）。
//! 长生命周期缓存只存**编码后的字节**，全分辨率位图用完即释放（一张 4K 页 = 96 MB）。

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod border;
pub mod compose;
pub mod decode;
pub mod encode;
pub mod filters;
pub mod region;
pub mod resize;

pub use border::detect_content_box;
pub use compose::{
    SpreadPlan, SpreadRegionRequest, compose_horizontal, compose_spread_maximized,
    deliver_spread_region, plan_spread_maximized,
};
pub use decode::{
    DecodedImage, ImagingError, MAX_DIMENSION, MAX_PIXELS, MAX_TALL_DIMENSION, decode, decode_wide,
    decode_with_max_dimension, prewarm_native_codecs, probe_dimensions,
};
pub use encode::{OutputFormat, choose_format, encode_image, has_alpha};
pub use filters::{Filters, Rotation, apply_filters, apply_rotation};
pub use region::{NormalizedRegion, PixelRegion, RegionRequest, deliver_region};
pub use resize::{FitMode, ResizeAlgorithm, fit_size, resize_to};
