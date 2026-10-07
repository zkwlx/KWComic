//! 快捷键的 Slint 接线（`docs/17` #6）：键路由、编辑器状态与设置持久化。
//!
//! 子模块（`crates/app/src/reader/app.rs`）。纯逻辑（动作表 / 键名 / 映射 / 冲突检测）在
//! `crate::reader::shortcuts`；这里只做三件事：
//! 1. `capture-key-pressed` → [`App::try_shortcut`]：查映射、执行动作、吞掉按键；
//! 2. 编辑器对话框的状态（哪一行在录制、提示文案）与「录制 → 绑定 → 落盘」；
//! 3. 把生效键位推给帮助浮层与编辑器模型。

use super::*;
use crate::reader::shortcuts::{self, ShortcutMap};
use crate::{ReaderShortcutEditorItem, ReaderShortcutRow};

impl App {
    /// 从设置里装载快捷键映射（启动与「恢复默认」后调用）。
    pub(super) fn load_shortcuts(self: &Rc<Self>) {
        let raw = self.settings.borrow().value().shortcuts.clone();
        let (map, warnings) = ShortcutMap::load(&raw);
        for warning in &warnings {
            tracing::warn!(%warning, "快捷键设置有问题，已用默认值兜底");
        }
        *self.shortcuts.borrow_mut() = map;
        self.push_shortcut_models();
    }

    /// 键路由（`capture-key-pressed` → Rust）：命中就执行动作并吞掉这个按键。
    ///
    /// 输入框（跳页 / 密码）持有焦点时只放 `escape` 过去——用户要能按 Esc 关弹窗。
    pub(super) fn try_shortcut(self: &Rc<Self>, text: &str, input_focused: bool) -> bool {
        let resolved = self.shortcuts.borrow().resolve(text);
        let Some(action) = resolved else {
            return false;
        };
        if input_focused && action != "escape" {
            return false;
        }
        self.run_shortcut_action(action);
        true
    }

    /// 执行一个动作（编辑器录制的动作也走这里，保证「改键 == 原动作」）。
    fn run_shortcut_action(self: &Rc<Self>, action: &str) {
        match action {
            "next-page" => self.step_page(1),
            "prev-page" => self.step_page(-1),
            "first-page" => self.goto_page(1),
            "last-page" => {
                if let Some(current) = self.current() {
                    self.goto_page(current.page_count.max(1));
                }
            }
            "fit-page" => self.set_fit(0),
            "fit-width" => self.set_fit(1),
            "fit-height" => self.set_fit(2),
            "zoom-in" => self.step_zoom(1.25),
            "zoom-out" => self.step_zoom(0.8),
            "zoom-reset" => self.set_zoom(1.0),
            "toggle-mode" => self.toggle_mode(),
            "toggle-direction" => self.toggle_direction(),
            "continuous-mode" => self.set_mode(mode_index(ViewMode::Continuous)),
            "tile-mode" => self.set_mode(mode_index(ViewMode::Tile)),
            "jump-dialog" => self.open_jump_dialog(),
            "rotate-right" => self.rotate_by(1),
            "rotate-left" => self.rotate_by(-1),
            "magnifier-smaller" => {
                if self.magnifier_open() {
                    self.magnifier_size(-40.0);
                }
            }
            "magnifier-larger" => {
                if self.magnifier_open() {
                    self.magnifier_size(40.0);
                }
            }
            "thumbnails" => self.toggle_thumbs(),
            "bookmark-1" => self.goto_bookmark(1),
            "bookmark-2" => self.goto_bookmark(2),
            "bookmark-3" => self.goto_bookmark(3),
            "escape" => self.escape(),
            other => {
                tracing::warn!(action = other, "未知快捷键动作");
            }
        }
    }

    fn magnifier_open(self: &Rc<Self>) -> bool {
        self.inner
            .magnifier
            .lock()
            .map(|spec| spec.on)
            .unwrap_or(false)
    }

    /// 打开 / 关闭「快捷键」对话框（设置面板与菜单入口都走这里）。
    pub(super) fn open_shortcuts_dialog(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        *self.shortcut_recording.borrow_mut() = None;
        ui.set_shortcut_hint(SharedString::default());
        ui.set_shortcut_hint_error(false);
        ui.set_show_shortcuts(true);
        self.push_shortcut_editor(&ui);
        // 编辑器打开期间页面裸键不生效：焦点交给对话框自己的按键作用域
        ui.invoke_focus_shortcut_recorder();
    }

    pub(super) fn close_shortcuts_dialog(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_show_shortcuts(false);
        *self.shortcut_recording.borrow_mut() = None;
        // 关窗把焦点交回页面裸键作用域
        ui.set_shortcut_recording(false);
        ui.invoke_focus_keys();
    }

    /// 点某一行「录制」：把下一个按键绑给这个动作。
    pub(super) fn record_shortcut(self: &Rc<Self>, action_id: String) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if shortcuts::action_index(&action_id).is_none() {
            return;
        }
        *self.shortcut_recording.borrow_mut() = Some(action_id.clone());
        ui.set_shortcut_hint(crate::tr!("按下要绑定的键（Esc 取消）").into());
        ui.set_shortcut_hint_error(false);
        ui.set_shortcut_recording(true);
        self.push_shortcut_editor(&ui);
        ui.invoke_focus_shortcut_recorder();
    }

    pub(super) fn cancel_shortcut_record(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        *self.shortcut_recording.borrow_mut() = None;
        ui.set_shortcut_hint(SharedString::default());
        ui.set_shortcut_hint_error(false);
        ui.set_shortcut_recording(false);
        self.push_shortcut_editor(&ui);
        // 取消录制后焦点仍留在对话框：页面裸键继续不生效
        ui.invoke_focus_shortcut_recorder();
        ui.invoke_focus_keys();
    }

    /// 录制到的按键（对话框的 recorder FocusScope → Rust）。返回 `true` = 已处理。
    pub(super) fn record_shortcut_key(self: &Rc<Self>, text: &str) -> bool {
        let Some(action_id) = self.shortcut_recording.borrow().clone() else {
            return false;
        };
        // Esc 取消录制（不写设置）
        if text == "\u{1b}" {
            self.cancel_shortcut_record();
            return true;
        }
        let Some(key_name) = shortcuts::NAMED_KEYS
            .iter()
            .find(|(_, character)| character.to_string() == text)
            .map(|(name, _)| (*name).to_string())
            .or_else(|| {
                (text.chars().count() == 1 && !text.chars().next()?.is_control())
                    .then(|| text.to_string())
            })
        else {
            // 整窗按键里混进来的控制字符：忽略，继续录
            return true;
        };
        let Some(ui) = self.ui.upgrade() else {
            return true;
        };
        let conflict = self
            .shortcuts
            .borrow()
            .conflict(&action_id, &key_name)
            .map(|other| {
                shortcuts::action_index(other)
                    .map(|index| shortcuts::action_label(shortcuts::ACTIONS[index].id))
                    .unwrap_or_default()
                    .to_string()
            });
        if let Some(other_label) = conflict {
            ui.set_shortcut_hint(
                crate::tr!(
                    "「{}」已被「{}」占用，换一个键",
                    shortcuts::key_display(&key_name),
                    other_label
                )
                .into(),
            );
            ui.set_shortcut_hint_error(true);
            self.push_shortcut_editor(&ui);
            return true;
        }
        {
            let mut map = self.shortcuts.borrow_mut();
            map.set(&action_id, &key_name);
        }
        self.persist_shortcuts();
        *self.shortcut_recording.borrow_mut() = None;
        ui.set_shortcut_hint(crate::tr!("已绑定：{}", shortcuts::key_display(&key_name)).into());
        ui.set_shortcut_hint_error(false);
        self.push_shortcut_models();
        ui.invoke_focus_keys();
        true
    }

    /// 恢复某个动作的默认键位。
    pub(super) fn reset_shortcut(self: &Rc<Self>, action_id: String) {
        self.shortcuts.borrow_mut().reset(&action_id);
        self.persist_shortcuts();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_shortcut_hint(SharedString::default());
            ui.set_shortcut_hint_error(false);
        }
        self.push_shortcut_models();
    }

    /// 全部恢复默认。
    pub(super) fn reset_all_shortcuts(self: &Rc<Self>) {
        self.shortcuts.borrow_mut().reset_all();
        self.persist_shortcuts();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_shortcut_hint(crate::tr!("已全部恢复默认").into());
            ui.set_shortcut_hint_error(false);
        }
        self.push_shortcut_models();
    }

    /// 落盘（唯一写入方）：只写与默认不同的项。
    fn persist_shortcuts(self: &Rc<Self>) {
        let json = self.shortcuts.borrow().to_settings_json();
        let result = self
            .settings
            .borrow_mut()
            .set(SettingKey::Shortcuts, SettingValue::Text(json));
        if let Err(error) = result {
            tracing::warn!(%error, "保存快捷键设置失败");
            set_status_toast(&self.ui, crate::tr!("保存快捷键失败：{}", error));
        }
    }

    /// 帮助浮层（生效键位）+ 编辑器行。
    pub(super) fn push_shortcut_models(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        self.push_shortcut_editor(&ui);
        let map = self.shortcuts.borrow();
        let rows: Vec<ReaderShortcutRow> = shortcuts::ACTIONS
            .iter()
            .map(|action| {
                let keys = map.keys_of(action.id);
                let text = if keys.is_empty() {
                    crate::tr!("（未绑定）").to_string()
                } else {
                    keys.iter()
                        .map(|key| shortcuts::key_display(key))
                        .collect::<Vec<_>>()
                        .join(" / ")
                };
                ReaderShortcutRow {
                    action: shortcuts::action_label(action.id).into(),
                    keys: text.into(),
                }
            })
            .collect();
        ui.set_shortcut_rows(ModelRc::new(VecModel::from(rows)));
    }

    fn push_shortcut_editor(self: &Rc<Self>, ui: &ReaderWindow) {
        let recording = self.shortcut_recording.borrow().clone();
        let map = self.shortcuts.borrow();
        let recording_any = recording.is_some();
        if !recording_any {
            ui.set_shortcut_recording(false);
        }
        let rows: Vec<ReaderShortcutEditorItem> = shortcuts::ACTIONS
            .iter()
            .map(|action| {
                let is_recording = recording.as_deref() == Some(action.id);
                let keys = map.keys_of(action.id);
                let text = if is_recording {
                    crate::tr!("按下新键…").to_string()
                } else if keys.is_empty() {
                    crate::tr!("（未绑定）").to_string()
                } else {
                    keys.iter()
                        .map(|key| shortcuts::key_display(key))
                        .collect::<Vec<_>>()
                        .join(" / ")
                };
                ReaderShortcutEditorItem {
                    id: action.id.into(),
                    action: shortcuts::action_label(action.id).into(),
                    keys: text.into(),
                    recording: is_recording,
                    modified: map.is_modified(action.id),
                }
            })
            .collect();
        ui.set_shortcut_editor_rows(ModelRc::new(VecModel::from(rows)));
    }
}
