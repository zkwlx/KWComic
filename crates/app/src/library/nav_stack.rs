//! 书库导航历史（`docs/05` LIB-38）：前进/后退 + 每层的视图状态。
//!
//! 数据来源：当前视图状态由 `library::app` 在切换范围（默认列表 / 目录 / 标签 / 阅读列表）时采集。
//! 消费方：`library::app` 的 `go_back` / `go_forward`，以及工具栏按钮与菜单项（`ui/app.slint`）。
//!
//! 口径：搜索词与排序属于「就地替换」（改它们不压栈）；范围变化才压栈。栈上限 50 层。
//!
//! 跨重启恢复（`docs/05` LIB-38）：整个快照（当前视图 + 前后栈）写成 JSON 存在**库级设置**
//! `lastNavigationState`（上限 64 KB，与 Tauri 版同键同口径）。写入只走 [`save_nav_state`]，
//! 读取只走 [`load_nav_state`]；坏数据一律回落默认视图，不猜测结构。

// 测试里允许 expect（同 crate 其他模块的做法）
#![deny(clippy::unwrap_used, clippy::panic)]

use comic_library_core::FolderNode;
use serde::{Deserialize, Serialize};

/// 库级设置里的键（`docs/03` §7.2：`lastNavigationState`）。
pub const NAV_STATE_KEY: &str = "lastNavigationState";
/// 快照最大字节数（与 Tauri 版同一上限，见 `docs/05` LIB-38）。
pub const NAV_STATE_MAX_BYTES: usize = 64 * 1024;

/// 一层导航记录：够恢复「看的是什么」与「看到哪」。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NavEntry {
    /// 视图 key（`view:all` / `folder:3` / `label:2` / `list:1` …）
    pub view_key: String,
    pub search_text: String,
    /// 搜索时范围是否显式选过（`false` = 全库搜索，`true` = 收窄到当前范围）
    pub search_scope_set: bool,
    pub sort_index: i32,
    pub sort_ascending: bool,
    pub selected_id: i32,
    /// 网格滚动位置（逻辑像素）
    pub scroll_y: f32,
    /// 目录视图的相对路径（`folder:<id>` 时非空）：目录被删除 / 改名后按路径回退到
    /// 最近可用的父目录（`docs/05` LIB-38 边界）。
    pub folder_path: String,
}

impl Default for NavEntry {
    fn default() -> Self {
        Self {
            view_key: "view:all".to_string(),
            search_text: String::new(),
            search_scope_set: false,
            sort_index: 0,
            sort_ascending: true,
            selected_id: -1,
            scroll_y: 0.0,
            folder_path: String::new(),
        }
    }
}

/// 持久化快照（`docs/05` LIB-38「跨重启恢复」）：当前视图 + 前进 / 后退栈。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NavState {
    pub current: NavEntry,
    pub back: Vec<NavEntry>,
    pub forward: Vec<NavEntry>,
}

/// 目录回退的两种结果（**给用户的文案由视图层翻译**，这里只给事实）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderFallback {
    /// 回退到最近可用的父目录（名字）。
    Parent(String),
    /// 一个可用目录都没有：回到「全部漫画」。
    Missing,
}

impl NavEntry {
    /// 目录被删除 / 改名后的回退（`docs/05` LIB-38 边界）：`folder:<id>` 在库里找不到时，
    /// 按保存时的相对路径回退到**最近的可用父目录**；都找不到回到「全部漫画」。
    ///
    /// 返回 `Some` 表示发生了回退（调用方提示用户）；非目录视图与正常目录返回 `None`。
    pub fn remap_folder(&mut self, folders: &[FolderNode]) -> Option<FolderFallback> {
        let id = self
            .view_key
            .strip_prefix("folder:")
            .and_then(|id| id.parse::<i64>().ok())?;
        if folders.iter().any(|folder| folder.id == id) {
            return None;
        }
        // 路径按 `/` 分段从深到浅找：`系列/卷三` → `系列/卷三` → `系列` → 「全部漫画」
        let mut path = self.folder_path.trim_matches('/').to_string();
        while !path.is_empty() {
            if let Some(folder) = folders.iter().find(|folder| folder.path == path) {
                self.view_key = format!("folder:{}", folder.id);
                self.folder_path = folder.path.clone();
                return Some(FolderFallback::Parent(folder.name.clone()));
            }
            let Some((parent, _)) = path.rsplit_once('/') else {
                break;
            };
            path = parent.to_string();
        }
        self.view_key = "view:all".to_string();
        self.folder_path.clear();
        Some(FolderFallback::Missing)
    }
}

impl NavState {
    /// 序列化（camelCase）。超过 [`NAV_STATE_MAX_BYTES`] 时返回 `None`——
    /// 宁可放弃这次持久化，也不写坏共用的库设置。
    pub fn to_json(&self) -> Option<String> {
        let json = serde_json::to_string(self).ok()?;
        (json.len() <= NAV_STATE_MAX_BYTES).then_some(json)
    }

    /// 解析（严格）：坏 JSON / 超限一律 `None`，调用方回落默认视图。
    pub fn from_json(raw: &str) -> Option<Self> {
        if raw.len() > NAV_STATE_MAX_BYTES {
            return None;
        }
        serde_json::from_str(raw).ok()
    }
}

/// 读取库设置里的导航快照（不存在 / 坏数据 → `None`）。
pub fn load_nav_state(store: &comic_library_core::LibraryStore) -> Option<NavState> {
    let raw = store.setting(NAV_STATE_KEY).ok().flatten()?;
    NavState::from_json(&raw)
}

/// 写回库设置（**唯一写入方**；`docs/05` LIB-38）。
pub fn save_nav_state(
    store: &comic_library_core::LibraryStore,
    state: &NavState,
) -> Result<(), comic_library_core::LibraryError> {
    let Some(json) = state.to_json() else {
        return Err(comic_library_core::LibraryError::Invalid(
            "导航快照超过 64 KB，放弃写回".to_string(),
        ));
    };
    store.set_setting(NAV_STATE_KEY, &json)
}

/// 导航栈：`back` 栈顶是「上一个视图」，`forward` 栈顶是「下一个视图」。
#[derive(Debug, Default)]
pub struct NavStack {
    back: Vec<NavEntry>,
    forward: Vec<NavEntry>,
    limit: usize,
}

impl NavStack {
    pub fn new(limit: usize) -> Self {
        Self {
            back: Vec::new(),
            forward: Vec::new(),
            limit: limit.max(1),
        }
    }

    /// 进入新视图前调用：把**当前**状态压进 back，并清空 forward（浏览器语义）。
    pub fn push(&mut self, current: NavEntry) {
        self.back.push(current);
        if self.back.len() > self.limit {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    /// 后退：返回要恢复的那一层（没有就 `None`）。
    pub fn go_back(&mut self, current: NavEntry) -> Option<NavEntry> {
        let entry = self.back.pop()?;
        self.forward.push(current);
        if self.forward.len() > self.limit {
            self.forward.remove(0);
        }
        Some(entry)
    }

    /// 前进：返回要恢复的那一层（没有就 `None`）。
    pub fn go_forward(&mut self, current: NavEntry) -> Option<NavEntry> {
        let entry = self.forward.pop()?;
        self.back.push(current);
        if self.back.len() > self.limit {
            self.back.remove(0);
        }
        Some(entry)
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// 换库时清空（不同库的历史没有意义）。
    pub fn clear(&mut self) {
        self.back.clear();
        self.forward.clear();
    }

    /// 导出快照（`current` = 当前视图；两层栈已在各自上限内）。
    pub fn snapshot(&self, current: NavEntry) -> NavState {
        NavState {
            current,
            back: self.back.clone(),
            forward: self.forward.clone(),
        }
    }

    /// 从快照恢复：装上两层栈，返回当前视图（调用方负责恢复查询与 UI）。
    ///
    /// 手写 / 损坏的超限栈按**靠近当前的一侧**截断（栈尾是最近的历史）。
    pub fn restore(&mut self, state: NavState) -> NavEntry {
        self.back = state.back;
        self.forward = state.forward;
        for stack in [&mut self.back, &mut self.forward] {
            if stack.len() > self.limit {
                stack.drain(..stack.len() - self.limit);
            }
        }
        state.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &str) -> NavEntry {
        NavEntry {
            view_key: key.to_string(),
            search_text: String::new(),
            search_scope_set: false,
            sort_index: 0,
            sort_ascending: true,
            selected_id: -1,
            scroll_y: 0.0,
            folder_path: String::new(),
        }
    }

    #[test]
    fn back_and_forward_round_trip() {
        let mut stack = NavStack::new(50);
        assert!(!stack.can_go_back() && !stack.can_go_forward());
        // 语义：进入新视图**前**把当前视图压栈
        stack.push(entry("view:all")); // 从「全部漫画」进「未读」
        stack.push(entry("view:unread")); // 从「未读」进「目录 1」
        assert!(stack.can_go_back() && !stack.can_go_forward());
        // 在「目录 1」里后退 → 回到「未读」；forward 里是「目录 1」
        let back = stack.go_back(entry("folder:1")).expect("应能后退");
        assert_eq!(back.view_key, "view:unread");
        assert!(stack.can_go_forward());
        let forward = stack.go_forward(entry("view:unread")).expect("应能前进");
        assert_eq!(forward.view_key, "folder:1");
    }

    #[test]
    fn new_navigation_clears_forward() {
        let mut stack = NavStack::new(50);
        stack.push(entry("view:all"));
        stack.go_back(entry("folder:1"));
        assert!(stack.can_go_forward());
        stack.push(entry("view:all"));
        assert!(!stack.can_go_forward(), "新导航应清空前进栈");
    }

    #[test]
    fn stack_is_bounded() {
        let mut stack = NavStack::new(3);
        for index in 0..10 {
            stack.push(entry(&format!("folder:{index}")));
        }
        let mut count = 0;
        while stack.go_back(entry("folder:99")).is_some() {
            count += 1;
            assert!(count <= 3, "上限 3 层，不能无限后退");
        }
        assert_eq!(count, 3);
    }

    /// 跨重启恢复（`docs/05` LIB-38）：快照 → JSON → 解析 → 两层栈与当前视图都在。
    #[test]
    fn snapshot_round_trips_through_json() {
        let mut stack = NavStack::new(50);
        stack.push(entry("view:all"));
        stack.push(entry("view:unread"));
        let _ = stack.go_back(entry("folder:7"));
        let mut current = entry("view:favorites");
        current.search_text = "连载".to_string();
        current.scroll_y = 123.5;
        let state = stack.snapshot(current.clone());

        let json = state.to_json().expect("序列化");
        let parsed = NavState::from_json(&json).expect("解析");
        assert_eq!(parsed, state);
        assert_eq!(parsed.current, current);

        let mut restored = NavStack::new(50);
        let restored_current = restored.restore(parsed);
        assert_eq!(restored_current, current);
        assert_eq!(restored.back.len(), 1, "后退历史都在");
        assert_eq!(restored.forward.len(), 1, "前进历史也在");
        assert_eq!(
            restored
                .go_back(entry("view:all"))
                .expect("恢复后能后退")
                .view_key,
            "view:all"
        );
    }

    #[test]
    fn json_rejects_garbage_and_oversized_snapshots() {
        assert!(NavState::from_json("这不是 JSON").is_none());
        assert!(NavState::from_json("{").is_none());
        let huge = "x".repeat(NAV_STATE_MAX_BYTES + 1);
        assert!(NavState::from_json(&huge).is_none(), "超过 64 KB 不解析");
        // 缺字段的 JSON 按默认值补齐（serde default），拿到的是默认视图而不是失败
        let minimal = NavState::from_json("{\"current\":{\"viewKey\":\"view:unread\"}}")
            .expect("缺字段可解析");
        assert_eq!(minimal.current.view_key, "view:unread");
        assert!(minimal.current.sort_ascending, "缺字段用默认排序方向");
        assert!(minimal.back.is_empty() && minimal.forward.is_empty());
    }

    /// 目录被删除 / 改名后的回退：`folder:` 找不到时按保存的路径回到最近的可用父目录。
    #[test]
    fn removed_folder_falls_back_to_nearest_existing_parent() {
        let folders = vec![folder(1, "系列", "系列"), folder(2, "卷一", "系列/卷一")];
        // 目录还在：不动
        let mut alive = entry("folder:2");
        alive.folder_path = "系列/卷一".to_string();
        assert!(alive.remap_folder(&folders).is_none());
        assert_eq!(alive.view_key, "folder:2");

        // 目录被删：回退到父目录「系列」
        let mut removed = entry("folder:9");
        removed.folder_path = "系列/已删除".to_string();
        assert_eq!(
            removed.remap_folder(&folders),
            Some(FolderFallback::Parent("系列".to_string()))
        );
        assert_eq!(removed.view_key, "folder:1");

        // 整条路径都没了：回到「全部漫画」
        let mut gone = entry("folder:9");
        gone.folder_path = "已删除/子目录".to_string();
        assert_eq!(gone.remap_folder(&folders), Some(FolderFallback::Missing));
        assert_eq!(gone.view_key, "view:all");

        // 非目录视图不受影响
        let mut other_view = entry("view:unread");
        assert!(other_view.remap_folder(&folders).is_none());
    }

    fn folder(id: i64, name: &str, path: &str) -> FolderNode {
        FolderNode {
            id,
            parent_id: 0,
            name: name.to_string(),
            path: path.to_string(),
            comic_count: 0,
            total_comic_count: 0,
            total_size_bytes: 0,
            unread_count: 0,
            folder_count: 0,
        }
    }
}
