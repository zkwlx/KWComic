//! 快捷键自定义（`docs/17` #6）：动作表 + 生效映射 + `settings.shortcuts` 的读写（纯逻辑）。
//!
//! **范围**：裸键。⌘ / ⌥ 组合走 macOS 原生菜单（Slint 1.18 的 winit 后端在 macOS 上不投递
//! 修饰键状态，见 `docs/12` R8），本模块不接管、也不参与冲突检测。
//!
//! 键名 = Slint `KeyEvent.text` 的可读写法：可打印键就是该字符（`f` / `[` / `1`），
//! 具名键用 [`NAMED_KEYS`] 里的名字（`Space` / `ArrowUp` / `Escape` …）。
//! 匹配单字符键时**不区分大小写**（与 Slint `Keys` 的语义一致，见 `i-slint-core` 的 `Keys::matches`）。
//!
//! 数据来源 / 消费方：`App`（键路由与设置面板）读写本模块的 [`ShortcutMap`]；
//! 持久化只走 `Settings::set(SettingKey::Shortcuts, …)`（唯一写入方是快捷键 UI）。

use std::collections::BTreeMap;

/// 一个可自定义动作。`id` 是写进 `settings.shortcuts` 的稳定键。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortcutAction {
    pub id: &'static str,
    /// 默认键位（空 = 默认没有裸键，可自行绑定）。
    pub default_keys: &'static [&'static str],
}

/// 具名键 → Slint 的 `KeyEvent.text`（`i-slint-common` 的键表，见 `docs/12` R8）。
pub const NAMED_KEYS: &[(&str, char)] = &[
    ("Backspace", '\u{0008}'),
    ("Tab", '\u{0009}'),
    ("Enter", '\u{000a}'),
    ("Escape", '\u{001b}'),
    ("Space", '\u{0020}'),
    ("Delete", '\u{007f}'),
    ("ArrowUp", '\u{F700}'),
    ("ArrowDown", '\u{F701}'),
    ("ArrowLeft", '\u{F702}'),
    ("ArrowRight", '\u{F703}'),
    ("Home", '\u{F729}'),
    ("End", '\u{F72B}'),
    ("PageUp", '\u{F72C}'),
    ("PageDown", '\u{F72D}'),
];

/// 动作表。顺序 = 冲突时的优先级（靠前的动作赢），也是编辑器 / 帮助浮层的展示顺序。
pub const ACTIONS: &[ShortcutAction] = &[
    ShortcutAction {
        id: "next-page",
        default_keys: &["ArrowRight", "ArrowDown", "Space", "PageDown"],
    },
    ShortcutAction {
        id: "prev-page",
        default_keys: &["ArrowLeft", "ArrowUp", "PageUp"],
    },
    ShortcutAction {
        id: "first-page",
        default_keys: &["Home"],
    },
    ShortcutAction {
        id: "last-page",
        default_keys: &["End"],
    },
    ShortcutAction {
        id: "fit-page",
        default_keys: &["f"],
    },
    ShortcutAction {
        id: "fit-width",
        default_keys: &["w"],
    },
    ShortcutAction {
        id: "fit-height",
        default_keys: &["h"],
    },
    ShortcutAction {
        id: "zoom-in",
        default_keys: &["+", "="],
    },
    ShortcutAction {
        id: "zoom-out",
        default_keys: &["-"],
    },
    ShortcutAction {
        id: "zoom-reset",
        default_keys: &["0"],
    },
    ShortcutAction {
        id: "toggle-mode",
        default_keys: &["d"],
    },
    ShortcutAction {
        id: "toggle-direction",
        default_keys: &["m"],
    },
    ShortcutAction {
        id: "continuous-mode",
        default_keys: &["c"],
    },
    ShortcutAction {
        id: "tile-mode",
        default_keys: &["o"],
    },
    ShortcutAction {
        id: "jump-dialog",
        default_keys: &["g"],
    },
    ShortcutAction {
        id: "rotate-right",
        default_keys: &["r"],
    },
    // ⇧R 需要修饰键状态（macOS 上不投递，见模块注释）：默认留空，用户可绑一个裸键
    ShortcutAction {
        id: "rotate-left",
        default_keys: &[],
    },
    ShortcutAction {
        id: "magnifier-smaller",
        default_keys: &["["],
    },
    ShortcutAction {
        id: "magnifier-larger",
        default_keys: &["]"],
    },
    ShortcutAction {
        id: "thumbnails",
        default_keys: &["t"],
    },
    ShortcutAction {
        id: "bookmark-1",
        default_keys: &["1"],
    },
    ShortcutAction {
        id: "bookmark-2",
        default_keys: &["2"],
    },
    ShortcutAction {
        id: "bookmark-3",
        default_keys: &["3"],
    },
    ShortcutAction {
        id: "escape",
        default_keys: &["Escape"],
    },
];

/// 动作名（用户可见文案）：字面量集中在这里，`scripts/check-i18n.sh` 按 `tr!` 核对译文。
pub fn action_label(id: &str) -> String {
    match id {
        "next-page" => crate::tr!("下一页"),
        "prev-page" => crate::tr!("上一页"),
        "first-page" => crate::tr!("跳到首页"),
        "last-page" => crate::tr!("跳到末页"),
        "fit-page" => crate::tr!("适配整页"),
        "fit-width" => crate::tr!("适配宽度"),
        "fit-height" => crate::tr!("适配高度"),
        "zoom-in" => crate::tr!("放大"),
        "zoom-out" => crate::tr!("缩小"),
        "zoom-reset" => crate::tr!("重置缩放"),
        "toggle-mode" => crate::tr!("单页 / 双页切换"),
        "toggle-direction" => crate::tr!("漫画模式（右到左）"),
        "continuous-mode" => crate::tr!("连续滚动"),
        "tile-mode" => crate::tr!("平铺总览"),
        "jump-dialog" => crate::tr!("跳转到页…"),
        "rotate-right" => crate::tr!("顺时针旋转（本页）"),
        "rotate-left" => crate::tr!("逆时针旋转（本页）"),
        "magnifier-smaller" => crate::tr!("放大镜尺寸 −（开启时）"),
        "magnifier-larger" => crate::tr!("放大镜尺寸 +（开启时）"),
        "thumbnails" => crate::tr!("缩略图流"),
        "bookmark-1" => crate::tr!("书签 1（跳转 / 设置 / 清除）"),
        "bookmark-2" => crate::tr!("书签 2（跳转 / 设置 / 清除）"),
        "bookmark-3" => crate::tr!("书签 3（跳转 / 设置 / 清除）"),
        "escape" => crate::tr!("退出 / 取消（关浮层）"),
        other => other.to_string(),
    }
}

/// 键名 → Slint 的 `KeyEvent.text`；无法解析返回 `None`。
pub fn text_for_key(name: &str) -> Option<String> {
    if let Some((_, character)) = NAMED_KEYS.iter().find(|(key, _)| *key == name) {
        return Some(character.to_string());
    }
    let mut characters = name.chars();
    let first = characters.next()?;
    (characters.next().is_none() && !first.is_control()).then(|| first.to_string())
}

/// 键名是否合法（能解析成键）。
pub fn is_valid_key(name: &str) -> bool {
    text_for_key(name).is_some()
}

/// 键名是否命中事件文本（单字符不区分大小写，与 Slint `Keys` 一致）。
pub fn key_matches(name: &str, event_text: &str) -> bool {
    let Some(expected) = text_for_key(name) else {
        return false;
    };
    if expected.chars().count() == 1 && event_text.chars().count() == 1 {
        return expected.to_lowercase() == event_text.to_lowercase();
    }
    expected == event_text
}

/// 键位的显示文案（单字符字母大写，具名键原样）。
pub fn key_display(name: &str) -> String {
    let mut characters = name.chars();
    match (characters.next(), characters.next()) {
        (Some(first), None) if first.is_alphabetic() => first.to_uppercase().collect(),
        _ => name.to_string(),
    }
}

/// 动作的生效键位：`keys[index]` 与 [`ACTIONS`] 同下标；`None` 表示该动作不存在。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutMap {
    keys: Vec<Vec<String>>,
}

impl Default for ShortcutMap {
    fn default() -> Self {
        Self {
            keys: ACTIONS
                .iter()
                .map(|action| {
                    action
                        .default_keys
                        .iter()
                        .map(|key| (*key).to_string())
                        .collect()
                })
                .collect(),
        }
    }
}

impl ShortcutMap {
    /// 从 `settings.shortcuts`（JSON 对象）读覆盖项；返回（映射, 警告文案）。
    ///
    /// 未知动作 id / 非法键名只记一条警告并跳过——设置文件可能是旧版本或手改过。
    pub fn load(raw: &str) -> (Self, Vec<String>) {
        let mut map = Self::default();
        let mut warnings = Vec::new();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return (map, warnings);
        }
        let parsed: serde_json::Value = match serde_json::from_str(trimmed) {
            Ok(value) => value,
            Err(error) => {
                warnings.push(crate::tr!("shortcuts 不是合法 JSON，已忽略：{}", error));
                return (map, warnings);
            }
        };
        let Some(object) = parsed.as_object() else {
            warnings.push(crate::tr!("shortcuts 必须是 JSON 对象，已忽略"));
            return (map, warnings);
        };
        for (id, value) in object {
            let Some(index) = action_index(id) else {
                warnings.push(crate::tr!("shortcuts 里的动作 id 未知，已忽略：{}", id));
                continue;
            };
            let Some(key) = value.as_str() else {
                warnings.push(crate::tr!("shortcuts[{}] 必须是键名字符串，已忽略", id));
                continue;
            };
            if !is_valid_key(key) {
                warnings.push(crate::tr!(
                    "shortcuts[{}] 的键名无法识别，已忽略：{}",
                    id,
                    key
                ));
                continue;
            }
            map.keys[index] = vec![key.to_string()];
        }
        (map, warnings)
    }

    /// 动作的生效键位（空 = 没有绑定）。
    pub fn keys_of(&self, id: &str) -> &[String] {
        action_index(id)
            .and_then(|index| self.keys.get(index))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// 是否与默认值不同（编辑器显示「已修改」、序列化只写这些项）。
    pub fn is_modified(&self, id: &str) -> bool {
        let Some(index) = action_index(id) else {
            return false;
        };
        let default: Vec<String> = ACTIONS[index]
            .default_keys
            .iter()
            .map(|key| (*key).to_string())
            .collect();
        self.keys[index] != default
    }

    /// 事件文本 → 动作 id（按 [`ACTIONS`] 顺序取第一个命中）。
    pub fn resolve(&self, event_text: &str) -> Option<&'static str> {
        for (index, action) in ACTIONS.iter().enumerate() {
            if self.keys[index]
                .iter()
                .any(|key| key_matches(key, event_text))
            {
                return Some(action.id);
            }
        }
        None
    }

    /// 绑定一个裸键（覆盖该动作的全部默认键位）。
    pub fn set(&mut self, id: &str, key: &str) {
        if let Some(index) = action_index(id) {
            self.keys[index] = vec![key.to_string()];
        }
    }

    /// 恢复某个动作的默认键位。
    pub fn reset(&mut self, id: &str) {
        if let Some(index) = action_index(id) {
            self.keys[index] = ACTIONS[index]
                .default_keys
                .iter()
                .map(|key| (*key).to_string())
                .collect();
        }
    }

    /// 全部恢复默认。
    pub fn reset_all(&mut self) {
        *self = Self::default();
    }

    /// 冲突检测：除 `id` 之外，还有哪个动作占着这个键（返回那个动作的 id）。
    pub fn conflict(&self, id: &str, key: &str) -> Option<&'static str> {
        for (index, action) in ACTIONS.iter().enumerate() {
            if action.id == id {
                continue;
            }
            if self.keys[index].iter().any(|bound| key_matches(bound, key)) {
                return Some(action.id);
            }
        }
        None
    }

    /// 序列化：只写与默认不同的项（`{}` = 全默认）。
    pub fn to_settings_json(&self) -> String {
        let mut overrides: BTreeMap<&str, &str> = BTreeMap::new();
        for action in ACTIONS {
            if !self.is_modified(action.id) {
                continue;
            }
            if let Some(key) = self.keys_of(action.id).first() {
                overrides.insert(action.id, key.as_str());
            }
        }
        serde_json::to_string(&overrides).unwrap_or_else(|_| "{}".to_string())
    }
}

/// 动作 id → 下标。
pub fn action_index(id: &str) -> Option<usize> {
    ACTIONS.iter().position(|action| action.id == id)
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn defaults_resolve_named_and_character_keys() {
        let map = ShortcutMap::default();
        assert_eq!(map.resolve("\u{F703}"), Some("next-page"), "→ = 下一页");
        assert_eq!(map.resolve(" "), Some("next-page"), "Space = 下一页");
        assert_eq!(map.resolve("f"), Some("fit-page"));
        assert_eq!(map.resolve("F"), Some("fit-page"), "单字符不区分大小写");
        assert_eq!(map.resolve("n"), None, "没绑定的键不命中");
        assert_eq!(map.resolve("\u{1b}"), Some("escape"));
        assert_eq!(
            map.keys_of("rotate-left"),
            Vec::<String>::new(),
            "⇧R 默认不绑裸键"
        );
    }

    #[test]
    fn load_applies_overrides_and_ignores_garbage() {
        let (map, warnings) = ShortcutMap::load(
            r#"{"next-page":"n","rotate-left":"e","nope":"x","zoom-in":7,"zoom-out":"NoSuchKey"}"#,
        );
        assert_eq!(map.resolve("n"), Some("next-page"), "自定义键生效");
        assert_eq!(map.resolve("\u{F703}"), None, "覆盖后默认键失效");
        assert_eq!(map.resolve("e"), Some("rotate-left"));
        assert_eq!(map.resolve("-"), Some("zoom-out"), "非法键名回退默认");
        assert_eq!(
            warnings.len(),
            3,
            "未知 id / 非字符串 / 非法键名各一条：{warnings:?}"
        );
        // 空串 = 全默认
        let (empty, warnings) = ShortcutMap::load("");
        assert!(warnings.is_empty());
        assert_eq!(empty, ShortcutMap::default());
    }

    #[test]
    fn conflict_detection_and_modified_flags() {
        let mut map = ShortcutMap::default();
        assert_eq!(map.conflict("prev-page", "n"), None);
        map.set("next-page", "n");
        assert_eq!(map.conflict("prev-page", "n"), Some("next-page"));
        assert_eq!(map.conflict("next-page", "n"), None, "自己不算冲突");
        assert!(map.is_modified("next-page"));
        assert!(!map.is_modified("prev-page"));
        map.reset("next-page");
        assert!(!map.is_modified("next-page"), "恢复默认后不再算修改");
    }

    #[test]
    fn serialization_only_writes_non_default_entries() {
        let mut map = ShortcutMap::default();
        assert_eq!(map.to_settings_json(), "{}");
        map.set("next-page", "n");
        map.set("rotate-left", "e");
        assert_eq!(
            map.to_settings_json(),
            r#"{"next-page":"n","rotate-left":"e"}"#
        );
        // 往返：序列化 → 读回，生效一致
        let (reloaded, warnings) = ShortcutMap::load(&map.to_settings_json());
        assert!(warnings.is_empty());
        assert_eq!(reloaded.resolve("n"), Some("next-page"));
        assert_eq!(reloaded.resolve("e"), Some("rotate-left"));
    }

    #[test]
    fn key_display_upcases_letters_only() {
        assert_eq!(key_display("f"), "F");
        assert_eq!(key_display("ArrowUp"), "ArrowUp");
        assert_eq!(key_display("["), "[");
        assert_eq!(key_display("1"), "1");
    }

    /// 动作名是运行时查表（`crate::i18n::tr`），i18n 检查器看不到——这里补一条守卫。
    #[test]
    fn every_action_label_has_english_translation() {
        for action in ACTIONS {
            let label = action_label(action.id);
            assert!(
                crate::i18n::en::lookup(&label).is_some(),
                "动作 {} 的文案缺英文译文：{label}",
                action.id
            );
        }
    }
}
