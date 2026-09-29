//! 界面语言（`docs/07` §7 / `docs/12` GAP-P2-4）。
//!
//! 用途：按设置里的 `language`（`system` / `zh-CN` / `en`）在启动时选一份**编译进二进制**的
//! gettext 翻译（`crates/app/ui/i18n/<lang>/LC_MESSAGES/comic-suite-desktop.po`），
//! `.slint` 里的 `@tr(...)` 由 Slint 自己查表。
//!
//! 范围：`.slint` 走 Slint 的 `@tr` + `.po`；Rust 侧（toast / 对话框默认名 / 错误文案）走本模块的
//! [`tr`] 与 `tr!` 宏 + [`en`] 目录（两边都由 `scripts/check-i18n.sh` 盯着，只降不升）。
//!
//! 数据来源：`Settings` 的 `language`；磁盘上的目录来自 `system_profiler`/`$LANG` 这一层由
//! Slint 的 `set_bundled_languages` 处理（它在没有任何选择时按系统 locale 选）。
//! 消费方：`library::run` / `reader::run` 在创建窗口之后调用 [`apply`]。
//!
//! 为什么只能在启动时定：Slint 的翻译选择是全局的（`select_bundled_translation`），
//! 运行时切换需要重建窗口；按 `docs/07` §7 的口径，切语言提示「重启后生效」。

pub mod en;

use std::sync::atomic::{AtomicU8, Ordering};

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

    fn code(self) -> u8 {
        match self {
            Self::System => 0,
            Self::ZhCn => 1,
            Self::En => 2,
        }
    }
}

/// 当前语言：`apply` 时定；Rust 侧的 `tr` 用它决定查不查目录（默认按系统 = 中文原文）。
static CURRENT: AtomicU8 = AtomicU8::new(0);

/// 当前语言（`.slint` 与 Rust 侧共用同一次选择）。
pub fn current() -> Language {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Language::ZhCn,
        2 => Language::En,
        _ => Language::System,
    }
}

/// 翻译一条 Rust 侧文案（msgid 就是中文原文；没有译文时原样返回）。
///
/// 常规用法是 `tr!` 宏，它顺便处理 `{}` 占位符。
pub fn tr(msgid: &str) -> String {
    if !matches!(current(), Language::En) {
        return msgid.to_string();
    }
    en::lookup(msgid).unwrap_or(msgid).to_string()
}

/// 带 `{}` 占位符的翻译：按顺序把 `args` 填进译文里的 `{}`。
///
/// 只支持位置占位符——需要命名参数或格式说明符的复杂消息，请在调用点拼
/// （如 `format!("{}：{error}", crate::tr!("打开库失败"))`），别整句交给目录。
pub fn tr_fmt(msgid: &str, args: &[&dyn std::fmt::Display]) -> String {
    let template = tr(msgid);
    if args.is_empty() {
        return template;
    }
    let mut output = String::with_capacity(template.len() + 16);
    let mut rest = template.as_str();
    for arg in args {
        match rest.split_once("{}") {
            Some((head, tail)) => {
                output.push_str(head);
                output.push_str(&arg.to_string());
                rest = tail;
            }
            None => break,
        }
    }
    output.push_str(rest);
    output
}

/// Rust 侧文案的翻译宏：`crate::tr!("已导入 {} 个文件", count)`。
///
/// 不传参数时等价于 [`tr`]；传参数时走 [`tr_fmt`]（只支持 `{}`）。
#[macro_export]
macro_rules! tr {
    ($msg:literal $(, $arg:expr)* $(,)?) => {
        $crate::i18n::tr_fmt($msg, &[$(&$arg as &dyn std::fmt::Display),*])
    };
}

/// 按设置选翻译；**必须在第一个组件创建之后调用**（Slint 的约束）。
pub fn apply(settings: &AppSettings) {
    let language = Language::from_setting(&settings.language);
    CURRENT.store(language.code(), Ordering::Relaxed);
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
