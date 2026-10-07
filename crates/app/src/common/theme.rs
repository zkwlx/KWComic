//! 自定义主题（`docs/07` §6.2）：`theme.custom` JSON 的解析与启动时应用。
//!
//! 数据来源：设置 `theme.custom`（空串 = 没有自定义）。消费方：两个应用启动时
//! （`library::run` / `reader::run`）把 token 覆盖写到 Slint 的 `Theme` 全局；
//! 书库「设置 → 主题 → 自定义」编辑器写回同一个键。
//!
//! 口径：`schema` 必须是 1；`basedOn` 决定深浅基底（`theme.mode = custom` 时）；
//! 未知 token 忽略并记日志（不猜测语义）；颜色非法直接报错（设置层拒绝落盘）。
//! 运行时换主题有已知的 Skia 局部重绘问题（`docs/12` R2），所以只在启动时应用。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use serde::Deserialize;
use slint::ComponentHandle;

use crate::Theme;

/// 支持的 token（`docs/07` §6.1 里 Slint `Theme` 真有的颜色），顺序 = 编辑器里的顺序。
///
/// 显示名走 [`token_label`]（`crate::tr!` 的 msgid 必须是字面量，不能从这个表拼）。
pub const TOKEN_KEYS: [&str; 13] = [
    "--cs-bg",
    "--cs-surface",
    "--cs-surface-2",
    "--cs-surface-3",
    "--cs-text",
    "--cs-text-2",
    "--cs-border",
    "--cs-accent",
    "--cs-accent-soft",
    "--cs-danger",
    "--cs-warning",
    "--cs-success",
    "--cs-on-accent",
];

/// token 的显示名（与 [`TOKEN_KEYS`] 同序；`theme_editor` 的单测保证两边不漏项）。
pub fn token_label(index: usize) -> String {
    match index {
        0 => crate::tr!("背景"),
        1 => crate::tr!("面板"),
        2 => crate::tr!("次级面板"),
        3 => crate::tr!("凹陷面"),
        4 => crate::tr!("主文本"),
        5 => crate::tr!("次文本"),
        6 => crate::tr!("边框"),
        7 => crate::tr!("主色"),
        8 => crate::tr!("主色浅底"),
        9 => crate::tr!("危险"),
        10 => crate::tr!("警告"),
        11 => crate::tr!("成功"),
        12 => crate::tr!("主色上的文字"),
        _ => String::new(),
    }
}

/// 编辑器直接暴露的 token 数（其余靠 JSON 手改，见模块头）。
pub const EDITOR_TOKEN_COUNT: usize = 7;

/// 解析后的自定义主题。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomTheme {
    pub name: String,
    /// `appliesTo`（`docs/07` §6.2）：空 / `app` = 通用；`reader` / `library` = 指定应用。
    pub applies_to: String,
    pub based_on_dark: bool,
    /// 已识别的 token（按 [`TOKEN_KEYS`] 顺序）与颜色。
    pub tokens: Vec<(&'static str, [u8; 3])>,
}

/// `theme.custom` 的 JSON 形状（`docs/07` §6.2）。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTheme {
    schema: u32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    applies_to: String,
    #[serde(default = "default_based_on")]
    based_on: String,
    #[serde(default)]
    tokens: BTreeMap<String, String>,
}

fn default_based_on() -> String {
    "dark".to_string()
}

/// 解析 `theme.custom`：空串 = `Ok(None)`（没有自定义）。
pub fn parse(raw: &str) -> Result<Option<CustomTheme>, String> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    let raw_theme: RawTheme = serde_json::from_str(raw)
        .map_err(|error| crate::tr!("自定义主题 JSON 解析失败：{}", error))?;
    if raw_theme.schema != 1 {
        return Err(crate::tr!(
            "自定义主题 schema 必须是 1：{}",
            raw_theme.schema
        ));
    }
    let based_on_dark = match raw_theme.based_on.as_str() {
        "dark" => true,
        "light" => false,
        other => {
            return Err(crate::tr!(
                "自定义主题 basedOn 只能是 light / dark：{}",
                other
            ));
        }
    };
    if !matches!(
        raw_theme.applies_to.as_str(),
        "" | "app" | "reader" | "library"
    ) {
        tracing::warn!(
            applies_to = %raw_theme.applies_to,
            "自定义主题的 appliesTo 不是 app / reader / library，按通用主题处理"
        );
    }
    let mut tokens: Vec<(&'static str, [u8; 3])> = Vec::new();
    // 按 TOKEN_KEYS 顺序收（编辑器行模型依赖这个顺序；JSON 对象本身是无序的）
    for key in TOKEN_KEYS {
        let Some(value) = raw_theme.tokens.get(key) else {
            continue;
        };
        let color = crate::settings::parse_hex_color(value)
            .map_err(|error| crate::tr!("自定义主题 token {} 颜色非法：{}", key, error))?;
        tokens.push((key, color));
    }
    for key in raw_theme.tokens.keys() {
        if !TOKEN_KEYS.contains(&key.as_str()) {
            tracing::warn!(token = %key, "自定义主题里的未知 token 已忽略");
        }
    }
    Ok(Some(CustomTheme {
        name: raw_theme.name,
        applies_to: raw_theme.applies_to,
        based_on_dark,
        tokens,
    }))
}

/// 启动时把书库设置里的 `theme.custom` 应用到书库窗口（`theme.mode = custom` 才算）。
pub fn apply_to_library(ui: &crate::AppWindow, settings: &crate::settings::AppSettings) {
    if settings.theme_mode != "custom" {
        return;
    }
    let Ok(Some(custom)) = parse(&settings.theme_custom) else {
        return;
    };
    apply(&ui.global::<Theme>(), &custom);
}

/// 启动时把阅读器设置里的 `theme.custom` 应用到阅读器窗口（`theme.mode = custom` 才算）。
pub fn apply_to_reader(ui: &crate::ReaderWindow, settings: &crate::settings::AppSettings) {
    if settings.theme_mode != "custom" {
        return;
    }
    let Ok(Some(custom)) = parse(&settings.theme_custom) else {
        return;
    };
    apply(&ui.global::<Theme>(), &custom);
}

/// 把自定义 token 写到 `Theme` 全局（两个窗口共用同一个 global 类型）。
///
/// `Theme.dark` 由窗口的 `dark-mode` 属性负责（见 `resolve_dark_mode_for`），这里只覆盖颜色。
pub fn apply(theme: &Theme, custom: &CustomTheme) {
    for (token, color) in &custom.tokens {
        let color = slint::Color::from_rgb_u8(color[0], color[1], color[2]);
        match *token {
            "--cs-bg" => theme.set_bg(color),
            "--cs-surface" => theme.set_surface(color),
            "--cs-surface-2" => theme.set_surface_2(color),
            "--cs-surface-3" => theme.set_surface_3(color),
            "--cs-text" => theme.set_text(color),
            "--cs-text-2" => theme.set_text_2(color),
            "--cs-border" => theme.set_border(color),
            "--cs-accent" => theme.set_accent(color),
            "--cs-accent-soft" => theme.set_accent_soft(color),
            "--cs-danger" => theme.set_danger(color),
            "--cs-warning" => theme.set_warning(color),
            "--cs-success" => theme.set_success(color),
            "--cs-on-accent" => theme.set_on_accent(color),
            _ => {}
        }
    }
}

/// 把一份自定义主题序列化成 `theme.custom`（编辑器「保存」用；保留 `tokens` 顺序）。
pub fn serialize(name: &str, based_on_dark: bool, tokens: &[(&str, String)]) -> String {
    let based_on = if based_on_dark { "dark" } else { "light" };
    let tokens = tokens
        .iter()
        .map(|(key, value)| (key.to_string(), value.clone()))
        .collect::<BTreeMap<String, String>>();
    serde_json::json!({
        "schema": 1,
        "name": name,
        "appliesTo": "app",
        "basedOn": based_on,
        "tokens": tokens,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn parses_documented_shape_and_ignores_unknown_tokens() {
        let json = r##"{
          "schema": 1,
          "name": "Paper",
          "appliesTo": "reader",
          "basedOn": "light",
          "tokens": {
            "--cs-bg": "#FBF7EF",
            "--cs-accent": "#8A5A2B",
            "--cs-reader-bg": "#F5EFE3"
          }
        }"##;
        let theme = parse(json).expect("解析").expect("有自定义");
        assert_eq!(theme.name, "Paper");
        assert!(!theme.based_on_dark, "basedOn = light");
        assert_eq!(
            theme.tokens,
            vec![
                ("--cs-bg", [0xfb, 0xf7, 0xef]),
                ("--cs-accent", [0x8a, 0x5a, 0x2b])
            ],
            "未知 token（阅读背景不在 Theme 里）忽略，其余按 TOKEN_KEYS 顺序"
        );
        assert!(parse("").expect("空串").is_none(), "空串 = 没有自定义");
    }

    #[test]
    fn rejects_bad_schema_based_on_and_colors() {
        assert!(parse("{").is_err(), "坏 JSON 要报错");
        assert!(
            parse(r#"{"schema":2,"tokens":{}}"#).is_err(),
            "schema 不是 1 要报错"
        );
        assert!(
            parse(r#"{"schema":1,"basedOn":"sepia","tokens":{}}"#).is_err(),
            "basedOn 只认 light / dark"
        );
        assert!(
            parse(r##"{"schema":1,"tokens":{"--cs-bg":"#12"}}"##).is_err(),
            "颜色非法要报错（设置层据此拒绝落盘）"
        );
    }

    #[test]
    fn serialize_round_trips_through_parse() {
        let json = serialize(
            "我的主题",
            true,
            &[
                ("--cs-bg", "#101216".to_string()),
                ("--cs-text", "#e6e6ea".to_string()),
            ],
        );
        let theme = parse(&json).expect("解析").expect("有自定义");
        assert_eq!(theme.name, "我的主题");
        assert!(theme.based_on_dark);
        assert_eq!(
            theme.tokens,
            vec![
                ("--cs-bg", [0x10, 0x12, 0x16]),
                ("--cs-text", [0xe6, 0xe6, 0xea])
            ]
        );
    }
}
