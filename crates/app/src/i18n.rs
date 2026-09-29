//! 界面语言（`docs/07` §7 / `docs/12` GAP-P2-4）。
//!
//! 用途：按设置里的 `language`（`system` / `zh-CN` / `en`）在启动时选一份**编译进二进制**的
//! gettext 翻译（`crates/app/ui/i18n/<lang>/LC_MESSAGES/comic-suite-desktop.po`），
//! `.slint` 里的 `@tr(...)` 由 Slint 自己查表。
//!
//! 范围：这一轮只覆盖 `.slint` 的界面文案。Rust 侧（toast / 对话框默认名 / 错误文案）仍是中文，
//! 数量由 `scripts/check-i18n.sh` 的基线（`scripts/i18n-baseline.json`）看着，只降不升。
//!
//! 数据来源：`Settings` 的 `language`；磁盘上的目录来自 `system_profiler`/`$LANG` 这一层由
//! Slint 的 `set_bundled_languages` 处理（它在没有任何选择时按系统 locale 选）。
//! 消费方：`library::run` / `reader::run` 在创建窗口之后调用 [`apply`]。
//!
//! 为什么只能在启动时定：Slint 的翻译选择是全局的（`select_bundled_translation`），
//! 运行时切换需要重建窗口；按 `docs/07` §7 的口径，切语言提示「重启后生效」。

use crate::settings::{AppSettings, SettingKey, SettingValue, Settings};

/// 支持的语言（`system` 之外的两个具体值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    /// 跟随系统：交给 Slint 的 bundled translation 按系统 locale 选，选不到就是中文原文。
    System,
    /// 简体中文：就是 `.slint` 里的原文，不需要额外选择。
    ZhCn,
    /// English：选 `en` 目录里的 .po。
    En,
}

impl Language {
    /// 设置里的字符串 → 语言（未知值按 `system` 处理，别让一个坏值让应用起不来）。
    pub fn from_setting(raw: &str) -> Self {
        match raw {
            "zh-CN" => Self::ZhCn,
            "en" => Self::En,
            _ => Self::System,
        }
    }

    /// 设置里存的值（写回 `settings.json` 用）。
    pub fn setting_value(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::ZhCn => "zh-CN",
            Self::En => "en",
        }
    }

    /// 语言选择器里的下标（`ui/*.slint` 的按钮顺序：跟随系统 / 简体中文 / English）。
    pub fn index(self) -> i32 {
        match self {
            Self::System => 0,
            Self::ZhCn => 1,
            Self::En => 2,
        }
    }

    /// 下标 → 语言（对话框回调用）。
    pub fn from_index(index: i32) -> Self {
        match index {
            1 => Self::ZhCn,
            2 => Self::En,
            _ => Self::System,
        }
    }
}

/// 按设置选翻译；**必须在第一个组件创建之后调用**（Slint 的约束）。
pub fn apply(settings: &AppSettings) {
    let language = Language::from_setting(&settings.language);
    let requested = match language {
        // 空串 = 回到原文（中文）；`en` 之外的未知语言 Slint 会报错，这里只传这两种
        Language::ZhCn => "",
        Language::En => "en",
        // `system`：不显式选择，保留 Slint 在 set_bundled_languages 时按系统 locale 定的那份
        Language::System => return,
    };
    match slint::select_bundled_translation(requested) {
        Ok(()) => tracing::info!(language = language.setting_value(), "界面语言已选择"),
        Err(error) => tracing::warn!(
            language = language.setting_value(),
            %error,
            "界面语言选择失败，回退到系统/原文"
        ),
    }
}

/// 切换语言并落盘（对话框回调走这里）；返回是否真的改了。
pub fn set_language(settings: &mut Settings, language: Language) -> Result<(), String> {
    settings.set(
        SettingKey::Language,
        SettingValue::Text(language.setting_value().to_string()),
    )
}
