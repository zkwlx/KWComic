# 归集到作者目录 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在书库内搜索作者后，用两步向导把跨目录的漫画归集到用户选择/新建的作者目录，支持预览、冲突处理与整批撤销。

**Architecture:** 文件名解析只新增一个纯函数 `parse_creator_hint`；现有 `organize` 模块增加“显式目标目录”预览/应用接口，复用已有移动、建目录、journal 与 undo。应用侧增加作者分组视图模型和专用对话框；不新增永久作者实体或数据库迁移。

**Tech Stack:** Rust 1.95、Slint 1.18 + Skia、rusqlite、现有 `comic-library-core` organize 引擎。

**Spec:** `docs/superpowers/specs/2026-11-08-author-folder-grouping-design.md`

## Global Constraints

- Slint + Rust 单进程，无 WebView/JS；UI 线程不做文件 IO/SQLite。
- 生产代码禁止 `unwrap()` / `expect()` / `panic!()` / `unsafe`；测试文件可局部 allow。
- 不新增第三方依赖。
- 所有移动必须“预览 → 应用 → 可撤销”，不覆盖现有文件，绝不把文件移出库根。
- 批量对象只来自“当前查询结果 ∩ 选择集”；遵守 0.1.122 的选择作用域规则。
- 目标目录必须由用户明确选择；组织分层开关默认关闭。
- 文件 ≤600 行、函数 ≤60 行；新增行为写 CHANGELOG，完成时版本 `0.1.123 → 0.1.124`。
- 门禁：`./scripts/run.sh fmt --all -- --check`、`clippy --workspace --all-targets -- -D warnings`、`test --workspace`、`./scripts/check-i18n.sh`。

---

### Task 1: 文件名作者/组织解析器

**Files:**
- Modify: `crates/library/src/filename_metadata.rs`
- Test: `crates/library/src/filename_metadata.rs`（同文件 tests）

**Interfaces:**
- Consumes: 文件名 `&str`
- Produces: `pub fn parse_creator_hint(file_name: &str) -> CreatorHint`；`CreatorHint { author, organization, raw, ambiguous }`

- [ ] **Step 1: 写失败测试**

在 `filename_metadata.rs` 的 tests 模块加入：

```rust
#[test]
fn parses_creator_hints_from_first_bracket_group() {
    let both = parse_creator_hint("[クリムゾン (赤木リオ)] 作品.zip");
    assert_eq!(both.author, "赤木リオ");
    assert_eq!(both.organization, "クリムゾン");
    assert!(!both.ambiguous);

    let single = parse_creator_hint("[赤木リオ] 作品.zip");
    assert_eq!(single.author, "赤木リオ");
    assert!(single.organization.is_empty());
    assert!(single.ambiguous, "单方括号无法区分作者与组织");

    let fullwidth = parse_creator_hint("【サークル名 (作者名)】作品.zip");
    assert_eq!(fullwidth.author, "作者名");
    assert_eq!(fullwidth.organization, "サークル名");

    let none = parse_creator_hint("没有括号的作品.zip");
    assert!(none.raw.is_empty());
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `./scripts/run.sh test -p comic-library-core filename_metadata::tests::parses_creator_hints_from_first_bracket_group`

Expected: FAIL，提示 `parse_creator_hint` / `CreatorHint` 未定义。

- [ ] **Step 3: 实现解析**

在 `FilenameHints` 旁加入：

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreatorHint {
    /// 建议作者；单方括号时预填括号内容，但 ambiguous=true 时必须由用户确认。
    pub author: String,
    /// `[组织 (作者)]` 中的组织；其它形态为空。
    pub organization: String,
    /// 第一个方括号组原文（不含括号）；空 = 没有可识别括号。
    pub raw: String,
    /// 单个名称无法区分作者/组织。
    pub ambiguous: bool,
}

pub fn parse_creator_hint(file_name: &str) -> CreatorHint {
    let stem = strip_extension(file_name).trim_start();
    let Some((open, close)) = [( '[', ']'), ('【', '】')]
        .into_iter()
        .find(|(open, _)| stem.starts_with(*open))
    else {
        return CreatorHint::default();
    };
    let rest = &stem[open.len_utf8()..];
    let Some(end) = rest.find(close) else {
        return CreatorHint::default();
    };
    let raw = rest[..end].trim().to_string();
    if raw.is_empty() {
        return CreatorHint::default();
    }
    // `组织 (作者)`：最后一个成对圆括号内是作者，前面是组织。
    if let Some(paren) = raw.rfind('(') {
        let author = raw[paren + 1..]
            .trim_end_matches(')')
            .trim()
            .to_string();
        let organization = raw[..paren].trim().to_string();
        if !author.is_empty() && !organization.is_empty() {
            return CreatorHint {
                author,
                organization,
                raw,
                ambiguous: false,
            };
        }
    }
    CreatorHint {
        author: raw.clone(),
        organization: String::new(),
        raw,
        ambiguous: true,
    }
}
```

- [ ] **Step 4: 运行测试确认通过**

Run: `./scripts/run.sh test -p comic-library-core filename_metadata::tests::parses_creator_hints_from_first_bracket_group`

Expected: PASS。

- [ ] **Step 5: 提交**

```bash
git add crates/library/src/filename_metadata.rs
git commit -m "feat(library): 文件名作者/组织提示解析"
```

---

### Task 2: 显式目标目录的整理预览与应用

**Files:**
- Modify: `crates/library/src/organize.rs`
- Test: `crates/library/src/organize/tests.rs`

**Interfaces:**
- Consumes: `&[AuthorArchiveTarget]`、`ConflictPolicy`
- Produces: `organize_author_preview(...) -> Result<Vec<RenameRow>, LibraryError>`；`organize_author_apply(&[RenameRow], now) -> Result<RenameSummary, LibraryError>`

- [ ] **Step 1: 写失败测试**

在 `organize/tests.rs` 加入：

```rust
#[test]
fn author_archive_preview_and_apply_move_and_undo() {
    let (_dir, store, ids) = seeded();
    let a = ids[0];
    let b = ids[1];
    let rows = store
        .organize_author_preview(
            &[
                AuthorArchiveTarget { comic_id: a, target_dir: "作者/赤木".into() },
                AuthorArchiveTarget { comic_id: b, target_dir: "作者/赤木".into() },
            ],
            ConflictPolicy::AutoSuffix,
        )
        .expect("预览");
    assert!(rows.iter().all(|row| row.status == RenameStatus::WillRename));
    assert_eq!(rows[0].target_path, "作者/赤木/messy0.cbz");

    let summary = store
        .organize_author_apply(&rows, 1_700_000_000)
        .expect("应用");
    assert_eq!(summary.renamed, 2);
    assert!(store.root().join("作者/赤木/messy0.cbz").exists());
    let undo = store
        .organize_undo(summary.run_id.unwrap(), 1_700_000_100)
        .expect("撤销");
    assert_eq!(undo.restored, 2);
    assert!(store.root().join("messy0.cbz").exists());
}

#[test]
fn author_archive_conflict_policy_appends_suffix_or_skips() {
    let (_dir, store, ids) = seeded();
    let id = ids[0];
    std::fs::create_dir_all(store.root().join("作者/赤木")).expect("建目录");
    std::fs::copy(store.root().join("messy0.cbz"), store.root().join("作者/赤木/messy0.cbz"))
        .expect("造冲突");
    let target = [AuthorArchiveTarget { comic_id: id, target_dir: "作者/赤木".into() }];
    let suffix = store
        .organize_author_preview(&target, ConflictPolicy::AutoSuffix)
        .expect("预览");
    assert_eq!(suffix[0].target_name, "messy0 (2).cbz");
    let skip = store
        .organize_author_preview(&target, ConflictPolicy::Skip)
        .expect("预览");
    assert_eq!(skip[0].status, RenameStatus::Conflict);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `./scripts/run.sh test -p comic-library-core organize::tests::author_archive_preview_and_apply_move_and_undo`

Expected: FAIL，提示类型/函数未定义。

- [ ] **Step 3: 实现显式目标 API**

在 `organize.rs` 增加：

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorArchiveTarget {
    pub comic_id: i64,
    /// 相对库根的目录；空串 = 库根。
    pub target_dir: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictPolicy {
    AutoSuffix,
    Skip,
}

pub fn organize_author_preview(
    &self,
    targets: &[AuthorArchiveTarget],
    conflict_policy: ConflictPolicy,
) -> Result<Vec<RenameRow>, LibraryError> {
    // 逐项：取 comic 相对路径/原文件名/源文件存在性；
    // target_dir 经 safe_relative 校验（None→Conflict「目标在库根之外」）；
    // 目标名默认沿用 current_name；目标已存在或本批重名时：
    //   AutoSuffix → `stem (2).ext`，ConflictPolicy::Skip → Conflict；
    // 目录不存在时 detail = "新目录: …"；
    // 返回与现有 RenameRow 完全相同的结构。
}

pub fn organize_author_apply(
    &self,
    rows: &[RenameRow],
    now: i64,
) -> Result<RenameSummary, LibraryError> {
    // 与 organize_folder_apply 相同，但 kind = "author_archive"；
    // 只处理 WillRename / ManualChange，调用 move_one_with_kind(row, now, "author_archive")。
}
```

把现有 `move_one` 改成 `move_one_with_kind(row, now, journal_action)`；现有
`organize_folder_apply` 传 `"organize_folder"`，作者归档传 `"author_archive"`。
`organize_undo` 的 journal 查询加入 `'author_archive'`。

- [ ] **Step 4: 运行测试确认通过**

Run: `./scripts/run.sh test -p comic-library-core organize::tests`

Expected: PASS（含已有整理用例）。

- [ ] **Step 5: 提交**

```bash
git add crates/library/src/organize.rs crates/library/src/organize/tests.rs
git commit -m "feat(library): 按作者显式目标目录整理与撤销"
```

---

### Task 3: 作者分组视图模型

**Files:**
- Create: `crates/app/src/library/author_archive_view.rs`
- Modify: `crates/app/src/library/mod.rs`
- Test: `crates/app/src/library/author_archive_view.rs`

**Interfaces:**
- Consumes: `&[ComicRow]`（当前视图行，已含 `file_name` / `writer`）
- Produces: `build_author_groups(rows: &[ComicRow]) -> Vec<AuthorGroup>`；`author_context_text(groups: &[AuthorGroup]) -> String`

- [ ] **Step 1: 写失败测试**

```rust
#[test]
fn writer_wins_and_filename_fills_circle() {
    let rows = vec![
        row(1, "[クリムゾン (赤木リオ)] a.cbz", ""),
        row(2, "[赤木リオ] b.cbz", ""),
        row(3, "[クリムゾン] c.cbz", ""),
        row(4, "x.cbz", "ComicInfo作者"),
    ];
    let groups = build_author_groups(&rows);
    assert_eq!(groups.len(), 4);
    assert_eq!(groups[0].author, "赤木リオ");
    assert_eq!(groups[0].organization, "クリムゾン");
    assert!(groups[1].ambiguous);
    assert!(groups[2].ambiguous);
    assert_eq!(groups[3].source, CreatorSource::ComicInfo);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `./scripts/run.sh test -p comic-suite-desktop author_archive_view::tests::writer_wins_and_filename_fills_circle`

Expected: FAIL，模块缺少。

- [ ] **Step 3: 实现纯模型**

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreatorSource { ComicInfo, Filename, Manual }

pub struct AuthorGroup {
    pub key: String,
    pub author: String,
    pub organization: String,
    pub source: CreatorSource,
    pub ambiguous: bool,
    pub comic_ids: Vec<i64>,
}

pub fn build_author_groups(rows: &[ComicRow]) -> Vec<AuthorGroup> {
    // 1. 对每行 parse_creator_hint(&row.file_name)；
    // 2. writer 非空 → author=writer, organization=filename hint 的 organization,
    //    source=ComicInfo, ambiguous=false；
    // 3. 否则 author=hint.author, organization=hint.organization,
    //    source=Filename, ambiguous=hint.ambiguous；
    // 4. 按 (author, organization, ambiguous) 聚合，保留当前视图顺序。
}
```

`author_context_text`：单组返回 `作者：X · 组织：Y · N 部`；多组返回
`识别到 N 位作者 · M 部`；全空返回 `作者待确认…`。

- [ ] **Step 4: 运行测试确认通过**

Run: `./scripts/run.sh test -p comic-suite-desktop author_archive_view::tests`

Expected: PASS。

- [ ] **Step 5: 提交**

```bash
git add crates/app/src/library/author_archive_view.rs crates/app/src/library/mod.rs
git commit -m "feat(ui): 作者上下文分组模型"
```

---

### Task 4: 归集向导的 Rust 状态与目录选择

**Files:**
- Create: `crates/app/src/library/app/author_archive.rs`
- Create: `crates/app/tests/library_author_archive.rs`
- Modify: `crates/app/src/library/app.rs`（`mod`、`Inner` 字段、`wire`）
- Modify: `crates/app/src/library/app/wire.rs`
- Modify: `crates/app/src/library/app/refresh.rs`（封面/列表刷新后清理关闭态）

**Interfaces:**
- Consumes: `AuthorGroup`、`store.list_folders()`、`store.create_folder()`、`store.organize_author_preview/apply`
- Produces: `App::open_author_archive(targets: Vec<i64>)`、`preview_author_archive()`、`apply_author_archive()`、`undo_author_archive(run_id)`

- [ ] **Step 1: 写失败集成测试（先只测打开与分组）**

```rust
ui.invoke_search_changed(SharedString::from("赤木"));
wait_total(&ui, 2);
ui.invoke_select_all_view();
ui.invoke_open_author_archive();
assert!(wait_until(&ui, || ui.get_show_author_archive()));
assert_eq!(ui.get_author_archive_groups().row_count(), 1);
assert_eq!(ui.get_author_archive_groups().row_data(0).unwrap().author, "赤木リオ");
```

- [ ] **Step 2: 运行测试确认失败**

Run: `./scripts/run.sh test -p comic-suite-desktop --test library_author_archive`

Expected: FAIL，`open-author-archive` 等未定义。

- [ ] **Step 3: 实现状态**

```rust
struct AuthorArchiveState {
    rows: Vec<RenameRow>,
    run_id: Option<i64>,
}

// Inner:
author_archive: Mutex<AuthorArchiveState>,
author_archive_targets: Mutex<Vec<AuthorArchiveTarget>>,

fn open_author_archive(self: &Rc<Self>, targets: Vec<i64>) {
    // 从 inner.results 取 ComicRow（必须仍在当前结果里）；
    // build_author_groups → UI groups；folders = store.list_folders() 扁平化；
    // 每组的默认目标目录留空，必须由用户在 UI 选择；
    // 清空旧预览、run_id、冲突策略默认 AutoSuffix；
    // set_show_author_archive(true)。
}
```

目录模型使用 `FolderNode`：

```rust
AuthorFolderRow { id, label: full_path, path: relative_path, depth }
```

新目录：

```rust
let parent = selected_folder_id.unwrap_or(0);
let id = store.create_folder(Some(parent), &sanitized_name)?;
```

- [ ] **Step 4: 运行测试确认通过**

Run: `./scripts/run.sh test -p comic-suite-desktop --test library_author_archive`

Expected: 打开/分组断言 PASS；本任务只提交已实现断言，预览/应用/撤销断言在 Task 7 追加到同一个测试文件。

- [ ] **Step 5: 提交**

```bash
git add crates/app/src/library/app/author_archive.rs crates/app/src/library/app.rs \
  crates/app/src/library/app/wire.rs crates/app/src/library/app/refresh.rs
git commit -m "feat(ui): 作者归集向导状态与目录选择"
```

---

### Task 5: 两步对话框 UI

**Files:**
- Create: `crates/app/ui/library-author-archive.slint`
- Modify: `crates/app/ui/types.slint`
- Modify: `crates/app/ui/app.slint`
- Modify: `crates/app/ui/library-body.slint`
- Modify: `crates/app/ui/i18n/en/LC_MESSAGES/comic-suite-desktop.po`

**Interfaces:**
- Produces Slint models:
  `AuthorGroupRow { key, author, organization, source, count, ambiguous, target, target-path }`
  `AuthorFolderRow { id, label, path, depth }`
  `AuthorPreviewRow { id, current-name, target-path, status, detail }`
- Callbacks: `open-author-archive`、`edit-author-group(string, string, string)`、
  `choose-author-target(string, int)`、`create-author-folder(string, int, string)`、
  `preview-author-archive`、`apply-author-archive`、`undo-author-archive`、`close-author-archive`

- [ ] **Step 1: 写最小 UI 组件**

```slint
export component AuthorArchiveDialog inherits Rectangle {
    in-out property <bool> show: false;
    in-out property <int> step: 0; // 0 分组/目标，1 预览
    in-out property <[AuthorGroupRow]> groups;
    in-out property <[AuthorFolderRow]> folders;
    in-out property <[AuthorPreviewRow]> previews;
    in-out property <string> status;
    in-out property <bool> auto-suffix: true;
    callback preview();
    callback apply();
    callback undo();
    callback close();
    // 两步内容：组行 + 目标目录搜索/列表 + 新建目录输入；预览表 + 状态。
}
```

- [ ] **Step 2: 接线到 AppWindow**

在 `app.slint` 增加属性/回调转发，并在根布局中挂载
`AuthorArchiveDialog { show: root.show-author-archive; ... }`；`library-body.slint`
只负责把批量条/右键入口转发回来。

- [ ] **Step 3: 运行 Slint 编译**

Run: `./scripts/run.sh check -p comic-suite-desktop`

Expected: PASS；没有未知属性/回调。

- [ ] **Step 4: 截图基线用例**

在 `crates/app/tests/screenshots.rs` 增加 `author-archive-groups` 与
`author-archive-preview` 两个场景；使用 `[组织 (作者)]`、`[作者]`、`[组织]`
三类夹具，`UPDATE_SCREENSHOTS=1` 生成，肉眼确认目标目录行与预览表。

- [ ] **Step 5: 提交**

```bash
git add crates/app/ui/library-author-archive.slint crates/app/ui/types.slint \
  crates/app/ui/app.slint crates/app/ui/library-body.slint \
  crates/app/ui/i18n/en/LC_MESSAGES/comic-suite-desktop.po \
  crates/app/tests/screenshots.rs
git commit -m "feat(ui): 作者归集两步对话框"
```

---

### Task 6: 搜索头、批量条与右键入口

**Files:**
- Modify: `crates/app/src/library/app/rows.rs`
- Modify: `crates/app/ui/library-body.slint`
- Modify: `crates/app/ui/library-batch-bar.slint`
- Modify: `crates/app/ui/library-context-menu.slint`（或 `app.slint` 中的右键菜单）
- Modify: `crates/app/src/library/app/wire.rs`

**Interfaces:**
- 搜索头属性：`author-context-visible`、`author-context-text`
- 新回调：`open-author-archive()`（作用于当前选择/当前结果，由 App 决定）

- [ ] **Step 1: 写模型测试**

在 `author_archive_view` 测试中加入单组/多组/空组文案断言。

- [ ] **Step 2: 在 `push_rows` 写 header**

```rust
let groups = inner
    .results
    .lock()
    .map(|rows| author_archive_view::build_author_groups(&rows))
    .unwrap_or_default();
ui.set_author_context_visible(!groups.is_empty());
ui.set_author_context_text(SharedString::from(
    author_archive_view::author_context_text(&groups),
));
```

组行只在 header 显示，不写库、不建侧栏。

- [ ] **Step 3: 入口行为**

- header 按钮：目标 = 当前 `rows` 全部 id；
- 批量条按钮：目标 = `selected_ids()`（当前结果交集）；
- 右键：先 `organize_targets_for` 同口径，再打开对话；
- 未选/空结果时按钮 disabled。

Run: `./scripts/run.sh test -p comic-suite-desktop --test library_interactions`

Expected: PASS（新增“搜索作者后出现 header，点击打开向导”断言）。

- [ ] **Step 4: 提交**

```bash
git add crates/app/src/library/app/rows.rs crates/app/ui/library-body.slint \
  crates/app/ui/library-batch-bar.slint crates/app/ui/library-context-menu.slint \
  crates/app/src/library/app/wire.rs
git commit -m "feat(ui): 作者上下文与归集入口"
```

---

### Task 7: 预览、应用、撤销与冲突策略

**Files:**
- Modify: `crates/app/src/library/app/author_archive.rs`
- Modify: `crates/app/src/library/app/wire.rs`
- Modify: `crates/app/tests/library_author_archive.rs`（Task 4 已创建）

**Interfaces:**
- `preview_author_archive()` → `Vec<RenameRow>` → UI `AuthorPreviewRow`
- `apply_author_archive()` → `RenameSummary` + refresh
- `undo_author_archive(run_id)` → `UndoSummary` + refresh
- `ConflictPolicy` 默认 `AutoSuffix`，可切换 `Skip`

- [ ] **Step 1: 写失败集成测试**

夹具：

```rust
write_cbz("lib/2026-01/[クリムゾン (赤木リオ)] A.cbz");
write_cbz("lib/2026-02/[赤木リオ] B.cbz");
write_cbz("lib/2026-03/[クリムゾン] C.cbz");
```

测试流程：

1. 打开库 → 搜索 `赤木` → header 出现；
2. `invoke_open_author_archive()`；
3. 编辑歧义组：`[クリムゾン]` 选择“作为组织”，作者填 `赤木リオ`；
4. 选择/新建目标目录 `作者/赤木リオ`；
5. `invoke_preview_author_archive()`，断言 3 行 `将移动`；
6. `invoke_apply_author_archive()`，断言 3 个目标文件存在；
7. `invoke_undo_author_archive(run_id)`，断言文件回原目录。

- [ ] **Step 2: 运行测试确认失败**

Run: `./scripts/run.sh test -p comic-suite-desktop --test library_author_archive`

Expected: FAIL，缺少预览/应用/撤销回调。

- [ ] **Step 3: 实现后台预览/应用**

```rust
fn preview_author_archive(self: &Rc<Self>) {
    let targets = ...; // UI 当前 groups 的 (comic_id, target_dir)
    let policy = if ui.get_auto_suffix() { AutoSuffix } else { Skip };
    std::thread::spawn(move || store.organize_author_preview(&targets, policy));
}

fn apply_author_archive(self: &Rc<Self>) {
    // 用当前 targets 重新 preview（避免旧预览）；
    // store.organize_author_apply(&rows, now)；
    // 成功写 UI run_id + toast，refresh_all_async。
}

fn undo_author_archive(self: &Rc<Self>, run_id: i64) {
    // store.organize_undo(run_id, now) + refresh_all_async。
}
```

- [ ] **Step 4: 运行测试确认通过**

Run: `./scripts/run.sh test -p comic-suite-desktop --test library_author_archive`

Expected: PASS。

- [ ] **Step 5: 提交**

```bash
git add crates/app/src/library/app/author_archive.rs \
  crates/app/src/library/app/wire.rs crates/app/tests/library_author_archive.rs
git commit -m "feat(library): 作者归集预览应用与撤销"
```

---

### Task 8: 设置记忆、文档、CHANGELOG 与版本

**Files:**
- Modify: `crates/app/src/library/app/author_archive.rs`（读写 library_settings）
- Modify: `docs/05-library-features.md`
- Modify: `docs/07-ui-ux-and-shortcuts.md`
- Modify: `docs/08-roadmap-and-tasks.md`
- Modify: `CHANGELOG.md`
- Modify: `Cargo.toml`

**Interfaces:**
- library settings：`authorArchiveParent`（相对路径）、`authorArchiveOrgLayer`（0/1）

- [ ] **Step 1: 记住上次父目录**

```rust
let remembered = store
    .setting("authorArchiveParent")?
    .unwrap_or_default();
// 只作为 UI 建议值；用户仍必须点选/确认目标。
let _ = store.set_setting("authorArchiveParent", selected_parent_relative);
```

- [ ] **Step 2: 更新文档**

在 `docs/05` 增加 LIB-45「归集到作者目录」验收条目：
作者解析优先级、单括号歧义确认、目标目录由用户选择、组织分层可选、预览/冲突/撤销。
在 `docs/07` 记录入口与快捷键（无新快捷键；搜索结果头/批量条）。
`docs/08` 记录完成状态。

- [ ] **Step 3: CHANGELOG 与版本**

```markdown
## 2026-11-08 — 归集到作者目录（0.1.124）

- 背景：用户按作者搜索后需在 Finder 手工建目录并逐个移动。
- 实现：文件名作者/组织提示、作者上下文、两步归集向导、用户选择/新建目标目录、
  组织分层可选、跨目录预览/批量移动/撤销、重名自动后缀。
- 验证：...
```

把 `Cargo.toml` 的 workspace version 从 `0.1.123` 改为 `0.1.124`，跑一次
`./scripts/run.sh build -p comic-library` 同步 `Cargo.lock`。

- [ ] **Step 4: 全量门禁**

```bash
./scripts/run.sh fmt --all -- --check
./scripts/check-i18n.sh
./scripts/run.sh clippy --workspace --all-targets -- -D warnings
./scripts/run.sh test --workspace
```

Expected: 全绿；新增集成与截图用例通过。

- [ ] **Step 5: 提交**

```bash
git add Cargo.toml Cargo.lock CHANGELOG.md docs/05-library-features.md \
  docs/07-ui-ux-and-shortcuts.md docs/08-roadmap-and-tasks.md \
  crates/app/src/library/app/author_archive.rs
git commit -m "docs(library): 归集到作者目录收口（0.1.124）"
```

---

## Self-Review

- Spec §3 作者/组织识别 → Task 1/3/4
- Spec §4 搜索头与入口 → Task 6
- Spec §5 两步对话框与用户选目录 → Task 4/5/7
- Spec §6 冲突/命名/库内限制 → Task 2/7
- Spec §7 core/UI/data 落点 → Task 1/2/4/5
- Spec §8 安全与错误 → Task 2/7
- Spec §9 验收标准 → Task 7/8（截图 + 全量门禁）
- 未发现 `TODO`/`TBD` 或未定义接口；`CreatorHint`、`AuthorGroup`、`AuthorArchiveTarget`、
  `ConflictPolicy` 在后续任务中均为同一名称。
