//! 设置值的语法：图像调整串、颜色、数字与快捷键覆盖的校验。
//!
//! 这些语法的权威定义在 `docs/03` 第 7 节（与 `settings.json` 的字段语义同源），
//! 这里必须逐条对齐：校验比它宽松会写坏共用的 `settings.json`，比它严格会把正常文件判成损坏。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use comic_imaging::Filters;
use comic_reader_core::{ReadingDirection, ViewMode};

/// 解析 `readingDirection`（`docs/03` §7.1 的 `doublePage.readingDirection`）。
pub fn parse_reading_direction(raw: &str) -> Result<ReadingDirection, String> {
    match raw {
        "leftToRight" => Ok(ReadingDirection::LeftToRight),
        "rightToLeft" => Ok(ReadingDirection::RightToLeft),
        other => Err(crate::tr!(
            "readingDirection 只能是 leftToRight / rightToLeft：{}",
            other
        )),
    }
}

/// 把 [`ReadingDirection`] 写成设置里的规范值（与 [`parse_reading_direction`] 互逆）。
pub fn format_reading_direction(direction: ReadingDirection) -> &'static str {
    match direction {
        ReadingDirection::LeftToRight => "leftToRight",
        ReadingDirection::RightToLeft => "rightToLeft",
    }
}

/// 解析 `viewMode`（`docs/03` §7.1 的 `view.mode`）：全局默认阅读模式。
pub fn parse_view_mode(raw: &str) -> Result<ViewMode, String> {
    match raw {
        "single" => Ok(ViewMode::Single),
        "double" => Ok(ViewMode::Double),
        "continuous" => Ok(ViewMode::Continuous),
        "tile" => Ok(ViewMode::Tile),
        other => Err(crate::tr!(
            "viewMode 只能是 single / double / continuous / tile：{}",
            other
        )),
    }
}

/// 把 [`ViewMode`] 写成设置里的规范值（与 [`parse_view_mode`] 互逆）。
pub fn format_view_mode(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::Single => "single",
        ViewMode::Double => "double",
        ViewMode::Continuous => "continuous",
        ViewMode::Tile => "tile",
    }
}

/// 解析 `b-10c0g20` 形式的图像调整值（空串 = 不调整，见 `docs/04`）。
pub fn parse_filters(raw: &str) -> Result<Filters, String> {
    if raw.is_empty() {
        return Ok(Filters::NONE);
    }
    let invalid = || crate::tr!("形如 b-10c0g20，每项取值 -100..=100").to_string();
    let bytes = raw.as_bytes();
    let mut filters = Filters::NONE;
    let mut index = 0usize;
    let mut seen: Vec<u8> = Vec::new();
    while index < bytes.len() {
        let channel = bytes[index];
        if !matches!(channel, b'b' | b'c' | b'g') || seen.contains(&channel) {
            return Err(invalid());
        }
        seen.push(channel);
        index += 1;
        let start = index;
        if index < bytes.len() && bytes[index] == b'-' {
            index += 1;
        }
        let digits_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if digits_start == index {
            return Err(invalid());
        }
        let value = raw
            .get(start..index)
            .ok_or_else(invalid)?
            .parse::<i16>()
            .map_err(|_| invalid())?;
        if !(-100..=100).contains(&value) {
            return Err(invalid());
        }
        match channel {
            b'b' => filters.brightness = value,
            b'c' => filters.contrast = value,
            _ => filters.gamma = value,
        }
    }
    Ok(filters)
}

/// 把图像调整值写成设置里的规范形式（`b-10c0g20`；全零也写成 `b0c0g0`）。
pub fn format_filters(filters: &Filters) -> String {
    filters.cache_key()
}

/// `#rrggbb` → RGB 分量；其它形式（简写、命名色、函数式）一律拒绝。
pub fn parse_hex_color(raw: &str) -> Result<[u8; 3], String> {
    let invalid = || crate::tr!("颜色必须是 #rrggbb 形式：{}", raw);
    let digits = raw.strip_prefix('#').ok_or_else(invalid)?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid());
    }
    let channel = |range: std::ops::Range<usize>| {
        u8::from_str_radix(digits.get(range).ok_or_else(invalid)?, 16).map_err(|_| invalid())
    };
    Ok([channel(0..2)?, channel(2..4)?, channel(4..6)?])
}

/// 数字类设置的取值校验：必须是整数且在范围内（避免 `as` 静默截断）。
pub fn whole_number(value: f64, min: f64, max: f64, name: &str) -> Result<f64, String> {
    if !value.is_finite() || value.fract() != 0.0 {
        return Err(crate::tr!("{} 必须是整数", name));
    }
    if !(min..=max).contains(&value) {
        return Err(crate::tr!("{} 必须在 {}..={}", name, min, max));
    }
    Ok(value)
}

/// 快捷键覆盖（M4-9）：动作 id → 非空键位的扁平 JSON 对象；空串 = 全部默认。
pub fn validate_shortcuts(raw: &str) -> Result<(), String> {
    const MAX_LENGTH: usize = 8 * 1024;
    if raw.trim().is_empty() {
        return Ok(());
    }
    if raw.len() > MAX_LENGTH {
        return Err(crate::tr!("shortcuts 过大（应只保存与默认值不同的项）"));
    }
    let parsed: serde_json::Value = serde_json::from_str(raw)
        .map_err(|error| crate::tr!("shortcuts 不是合法 JSON: {}", error))?;
    let Some(object) = parsed.as_object() else {
        return Err(crate::tr!("shortcuts 必须是 JSON 对象"));
    };
    for (action_id, binding) in object {
        if action_id.trim().is_empty() {
            return Err(crate::tr!("shortcuts 的动作 id 不能为空"));
        }
        match binding.as_str() {
            Some(value) if !value.trim().is_empty() => {}
            _ => {
                return Err(crate::tr!("shortcuts[{}] 必须是非空键位字符串", action_id));
            }
        }
    }
    Ok(())
}
