//! 书库导航历史（`docs/05` LIB-38）：前进/后退 + 每层的视图状态。
//!
//! 数据来源：当前视图状态由 `library::app` 在切换范围（默认列表 / 目录 / 标签 / 阅读列表）时采集。
//! 消费方：`library::app` 的 `go_back` / `go_forward`，以及工具栏按钮与菜单项（`ui/app.slint`）。
//!
//! 口径：搜索词与排序属于「就地替换」（改它们不压栈）；范围变化才压栈。栈上限 50 层。
//! 跨重启恢复（写库设置 `lastNavigationState`）还没做，见 `docs/12` §2 的备注。

// 测试里允许 expect（同 crate 其他模块的做法）
#![deny(clippy::unwrap_used, clippy::panic)]

/// 一层导航记录：够恢复「看的是什么」与「看到哪」。
#[derive(Debug, Clone, PartialEq)]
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
}
