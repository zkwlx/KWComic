//! 设置对话框里的自定义主题编辑器（`docs/07` §6.2）。
//!
//! 数据来源：设置 `theme.custom`（空串 = 没有自定义）。唯一写入方是本模块的
//! [`App::save_custom_theme`] / [`App::clear_custom_theme`]；UI 只有编辑中的草稿
//! （`inner.theme_editor`），点「保存」才落盘。运行时不换色（`docs/12` R2），
//! 保存后提示「重启后生效」。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

use crate::ThemeTokenRow;
use crate::common::theme as theme_spec;

/// 编辑器草稿：与 [`theme_spec::TOKEN_KEYS`] 同序（空串 = 该 token 不覆盖，跟随 `basedOn`）。
pub(super) struct ThemeEditorState {
    pub based_on_dark: bool,
    pub values: Vec<String>,
}

/// 草稿 → UI 行模型（swatch = 能解析出的颜色，非法 / 空则透明）。
fn editor_rows(state: &ThemeEditorState) -> Vec<ThemeTokenRow> {
    let mut rows = Vec::with_capacity(theme_spec::TOKEN_KEYS.len());
    for (index, key) in theme_spec::TOKEN_KEYS.iter().enumerate() {
        let value = state.values.get(index).cloned().unwrap_or_default();
        let swatch = match crate::settings::parse_hex_color(&value) {
            Ok(rgb) => slint::Color::from_rgb_u8(rgb[0], rgb[1], rgb[2]),
            Err(_) => slint::Color::from_argb_u8(0, 0, 0, 0),
        };
        // 只把编辑器覆盖的 token 名字也带上（label 里带 `--cs-*` 便于对照 docs/07）
        rows.push(ThemeTokenRow {
            label: SharedString::from(format!("{}（{}）", theme_spec::token_label(index), key)),
            value: SharedString::from(value),
            swatch,
        });
    }
    rows
}

/// 草稿状态文案（编辑器底部）。
fn editor_status(state: &ThemeEditorState) -> String {
    let mut overridden = 0;
    for (index, key) in theme_spec::TOKEN_KEYS.iter().enumerate() {
        let value = state.values.get(index).map(String::as_str).unwrap_or("");
        if value.trim().is_empty() {
            continue;
        }
        if crate::settings::parse_hex_color(value).is_err() {
            return crate::tr!("{} 的颜色写法不对（要 #RGB 或 #RRGGBB）", key);
        }
        overridden += 1;
    }
    if overridden == 0 {
        crate::tr!("还没有覆盖任何 token：留空的 token 跟随「基底」主题")
    } else {
        crate::tr!(
            "覆盖了 {} 个 token（{}）· 点「保存」后在下次启动生效",
            overridden,
            if state.based_on_dark {
                crate::tr!("深色基底")
            } else {
                crate::tr!("浅色基底")
            }
        )
    }
}

impl App {
    /// 打开设置对话框 / 切到「自定义」时把草稿装进 UI（从已保存的 `theme.custom` 或空模板）。
    pub(super) fn push_theme_editor(&self, ui: &AppWindow) {
        let saved = self.settings.borrow().value().theme_custom.clone();
        let parsed = theme_spec::parse(&saved).ok().flatten();
        let mut state = ThemeEditorState {
            based_on_dark: parsed
                .as_ref()
                .map(|theme| theme.based_on_dark)
                .unwrap_or(true),
            values: vec![String::new(); theme_spec::TOKEN_KEYS.len()],
        };
        if let Some(theme) = &parsed {
            for (key, color) in &theme.tokens {
                if let Some(index) = theme_spec::TOKEN_KEYS.iter().position(|name| name == key) {
                    state.values[index] =
                        format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]);
                }
            }
        }
        ui.set_theme_custom_based(if state.based_on_dark { 1 } else { 0 });
        ui.set_theme_custom_rows(ModelRc::new(VecModel::from(editor_rows(&state))));
        ui.set_theme_custom_status(SharedString::from(editor_status(&state)));
        if let Ok(mut slot) = self.inner.theme_editor.lock() {
            *slot = Some(state);
        }
    }

    /// 基底（0 = 浅色 / 1 = 深色）：只改草稿。
    pub(super) fn set_theme_editor_based(self: &Rc<Self>, index: i32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let status = {
            let Ok(mut slot) = self.inner.theme_editor.lock() else {
                return;
            };
            let Some(state) = slot.as_mut() else {
                return;
            };
            state.based_on_dark = index == 1;
            editor_status(state)
        };
        ui.set_theme_custom_based(index.clamp(0, 1));
        ui.set_theme_custom_status(SharedString::from(status));
    }

    /// 某个 token 的输入框改动（`docs/07` §6.1 的顺序与 `TOKEN_KEYS` 一致）。
    pub(super) fn edit_theme_token(self: &Rc<Self>, index: i32, text: String) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let (row, status) = {
            let Ok(mut slot) = self.inner.theme_editor.lock() else {
                return;
            };
            let Some(state) = slot.as_mut() else {
                return;
            };
            let Some(value) = state.values.get_mut(index.max(0) as usize) else {
                return;
            };
            *value = text;
            (
                editor_rows(state)[index.max(0) as usize].clone(),
                editor_status(state),
            )
        };
        // 只改一格（AGENTS.md：模型更新要局部，整模型重建会丢焦点）
        ui.get_theme_custom_rows()
            .set_row_data(index.max(0) as usize, row);
        ui.set_theme_custom_status(SharedString::from(status));
    }

    /// 保存草稿：写 `theme.custom` + `theme.mode = custom`（两次写入各自校验、原子落盘）。
    pub(super) fn save_custom_theme(self: &Rc<Self>) {
        let (json, has_token) = {
            let Ok(slot) = self.inner.theme_editor.lock() else {
                return;
            };
            let Some(state) = slot.as_ref() else {
                return;
            };
            let mut tokens: Vec<(&str, String)> = Vec::new();
            for (index, key) in theme_spec::TOKEN_KEYS.iter().enumerate() {
                let value = state
                    .values
                    .get(index)
                    .map(|value| value.trim())
                    .unwrap_or("");
                if value.is_empty() {
                    continue;
                }
                if let Err(error) = crate::settings::parse_hex_color(value) {
                    set_toast(&self.ui, crate::tr!("{}：{}", key, error));
                    return;
                }
                tokens.push((key, value.to_string()));
            }
            let has_token = !tokens.is_empty();
            (
                theme_spec::serialize("", state.based_on_dark, &tokens),
                has_token,
            )
        };
        let result = self
            .settings
            .borrow_mut()
            .set(SettingKey::ThemeCustom, SettingValue::Text(json));
        if let Err(error) = result {
            set_toast(&self.ui, crate::tr!("设置未保存：{}", error));
            return;
        }
        let result = self
            .settings
            .borrow_mut()
            .set(SettingKey::ThemeMode, SettingValue::Text("custom".into()));
        if let Err(error) = result {
            set_toast(&self.ui, crate::tr!("设置未保存：{}", error));
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            self.apply_settings(&ui);
            self.push_theme_editor(&ui);
        }
        set_toast(
            &self.ui,
            if has_token {
                crate::tr!("自定义主题已保存（重启后生效）")
            } else {
                crate::tr!("没有覆盖任何 token：已切到自定义模式，颜色跟随基底主题（重启后生效）")
            },
        );
    }

    /// 清除自定义主题：回到「跟随系统」（`theme.custom` 清空）。
    pub(super) fn clear_custom_theme(self: &Rc<Self>) {
        let result = self
            .settings
            .borrow_mut()
            .set(SettingKey::ThemeCustom, SettingValue::Text(String::new()));
        if let Err(error) = result {
            set_toast(&self.ui, crate::tr!("设置未保存：{}", error));
            return;
        }
        let result = self
            .settings
            .borrow_mut()
            .set(SettingKey::ThemeMode, SettingValue::Text("system".into()));
        if let Err(error) = result {
            set_toast(&self.ui, crate::tr!("设置未保存：{}", error));
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            self.apply_settings(&ui);
            self.push_theme_editor(&ui);
        }
        set_toast(&self.ui, crate::tr!("已清除自定义主题（重启后生效）"));
    }
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// 每个 token key 都要有显示名（两份清单同序，漏了就显示成空标签）。
    #[test]
    fn every_token_has_a_label() {
        for index in 0..theme_spec::TOKEN_KEYS.len() {
            let label = theme_spec::token_label(index);
            assert!(
                !label.is_empty(),
                "{} 缺少显示名（token_label 漏了第 {index} 项）",
                theme_spec::TOKEN_KEYS[index]
            );
        }
        assert!(
            theme_spec::token_label(theme_spec::TOKEN_KEYS.len()).is_empty(),
            "越界返回空串"
        );
        assert!(theme_spec::EDITOR_TOKEN_COUNT <= theme_spec::TOKEN_KEYS.len());
    }

    /// 草稿 → 行模型：合法颜色给 swatch，非法 / 空给透明。
    #[test]
    fn rows_track_valid_and_invalid_values() {
        let mut state = ThemeEditorState {
            based_on_dark: true,
            values: vec![String::new(); theme_spec::TOKEN_KEYS.len()],
        };
        state.values[0] = "#123456".to_string();
        state.values[1] = "不是颜色".to_string();
        let rows = editor_rows(&state);
        assert_eq!(rows.len(), theme_spec::TOKEN_KEYS.len());
        assert_eq!(rows[0].swatch, slint::Color::from_rgb_u8(0x12, 0x34, 0x56));
        assert_eq!(rows[1].swatch.alpha(), 0, "非法颜色给透明 swatch");
        assert!(rows[0].label.contains("--cs-bg"), "标签带上 token 名");
    }

    /// 状态文案：空草稿 / 合法覆盖 / 非法值三种。
    #[test]
    fn status_reports_overrides_and_errors() {
        let mut state = ThemeEditorState {
            based_on_dark: false,
            values: vec![String::new(); theme_spec::TOKEN_KEYS.len()],
        };
        assert!(editor_status(&state).contains("还没有覆盖任何 token"));
        state.values[0] = "#ffffff".to_string();
        let status = editor_status(&state);
        assert!(status.contains("覆盖了 1 个 token"), "{status}");
        assert!(status.contains("浅色基底"), "{status}");
        state.values[1] = "#12".to_string();
        assert!(
            editor_status(&state).contains("--cs-surface"),
            "非法值要指出是哪个 token"
        );
    }
}
