# 10 AI 代理工作规范



> **状态标注（2026-09-29）**：本文含 Tauri/React 时代的实现描述（IPC、`comic://` 协议、WebView、pnpm/vitest、Tauri 打包）。
> 这些**实现已整体退役**（见 [`docs/14`](./14-tauri-retirement.md)）；当前架构是 **Slint + Rust 单进程**，
> 依赖 `crates/*` 与 `apps/`（见根 `README.md` 与 `AGENTS.md` §6）。本批已替换技术选型/命令/流程等硬事实，
> 其余历史描述保留作追溯。

> 面向后续在本项目中工作的 AI 编码代理（以及人类开发者）。**动手前必须读完本文件。**

---

## 1. 每次开始工作的固定动作

1. 读 `docs/README.md` → `01-product-spec.md` → 本文件。
2. 打开 `08-roadmap-and-tasks.md`，选一个**未开始**且**前置已完成**的任务。
3. 读该任务涉及的规格章节（`02`–`07`）与数据定义（`03`）。
4. 声明：`我要做的任务、涉及文件、验证方式`（写进你的第一条回复或提交信息）。
5. 用 TDD 完成（见第 3 节），最后按第 5 节的 DoD 自检。
6. 更新任务状态与文档（若接口/行为有变化）。

**不要**跳过第 4 步；不要同时做多个不相关任务；不要在没有测试的情况下提交功能代码。

---

## 2. 目录与命名约定

| 位置 | 规则 |
|---|---|
| Rust crate | `crates/<领域>`，单数小写：`core`、`archive`、`imaging`、`library`、`reader`；界面与两个 bin 在 `apps/` |
| Rust 文件 | `snake_case.rs`，一个文件一个主题；**超过 600 行必须拆分**（按职责拆，不按类型拆） |
| Rust 类型 | `PascalCase`；错误枚举 `XxxError`；对外错误用 `AppError`/`ErrorCode` |
| 应用入口 | 包 `comic-suite-desktop`（`apps/`）的两个 bin：`comic-library`、`comic-reader`（拆包见 `14` §12 阶段 2） |
| Slint 组件 | `crates/app/ui/<主题>.slint`：一个文件一个主题，窗口文件只做装配 |
| 前端工具函数 | `kebab-case.ts`，纯函数优先（便于单测） |
| 测试文件 | 同文件 `#[cfg(test)] mod tests`，或 `crates/app/tests/<主题>.rs`（Slint testing backend 集成用例） |
| 迁移脚本 | `crates/library/migrations/NNNN_<snake_case>.sql`，只增不改 |

---

## 3. 开发流程（TDD）

每个任务按以下循环执行，**不允许"先写实现再补测试"**：

1. **写失败测试**：明确期望行为（含边界与错误路径）。
2. **运行测试确认失败**：记录失败原因（验证测试确实在测目标行为）。
3. **写最小实现**：只满足当前测试，不提前抽象。
4. **运行测试确认通过**。
5. **重构**（保持测试通过）：去重、命名、拆分文件。
6. **跑更上层验证**：`./scripts/run.sh test --workspace` / 相关手工冒烟。
7. **提交**（见第 4 节）。

**测试必须覆盖**：正常路径、边界（空/最大/特殊字符）、错误路径（权限/损坏/锁）、以及本任务对应的验收标准。

**禁止**：`#[ignore]` 掉失败的测试来"通过"；用 `sleep` 掩盖竞态；在测试中访问真实网络（Comic Vine 必须用录制的 fixture + mock server）。

---

## 4. 提交规范

格式（Conventional Commits + 任务号）：

```
<type>(<scope>): <subject>

<body: 做了什么、为什么>

Refs: M3-7
```

- `type`：`feat` / `fix` / `perf` / `refactor` / `test` / `docs` / `chore` / `build`。
- `scope`：`reader` / `library` / `archive` / `imaging` / `db` / `ui` / `slint` / `docs` / `ci`。
- 一次提交只做一件事；**测试与实现同一次提交**（不要拆成"先加实现后加测试"）。
- 大改动拆成多个提交，每个提交都能独立通过测试。

---

## 5. 完成定义（DoD）

任务只有满足以下全部条件才算完成：

- [ ] 功能实现符合对应规格条目的**全部验收标准**（逐条核对，在 PR 描述中列出）。
- [ ] 新增/修改代码有测试，`./scripts/run.sh test --workspace` 全绿。
- [ ] `./scripts/run.sh clippy --workspace --all-targets -- -D warnings` 与 `fmt -- --check` 全绿。
- [ ] 涉及 Slint 界面的改动已重新构建并在窗口里验证（无 dev server/HMR）。
- [ ] 用户可见文本走 i18n key（zh-CN 与 en 都有值）；错误携带 `ErrorCode`。
- [ ] 性能相关改动附基准数据（`cargo bench` 或 E2E 采样）。
- [ ] 文档同步：行为/接口变化已更新 `02`/`03`/`05`/`06`；任务状态已在 `08` 更新。
- [ ] 无新增 `unwrap()`/`expect()`（非测试代码）、无 TODO 遗留、无调试输出（`println!`/`console.log`）。
- [ ] 没有引入规格外的依赖（见第 7 节）。

---

## 6. 代码规范要点

### Rust

- `unwrap`/`expect`/`panic!` 仅限测试与"不可能失败"的初始化（并写注释说明理由）；业务路径一律返回 `Result`。
- 错误用 `thiserror` 定义领域错误，向上层转换为 `AppError`/`ErrorCode`；禁止把 `anyhow::Error` 直接暴露给界面层。
- 长耗时操作必须接受 `CancellationToken` 并检查取消。
- 禁止在持锁时执行 IO；禁止在 `async` 上下文中执行阻塞 CPU 任务（用 `spawn_blocking` 或 worker pool）。
- 公开函数必须有文档注释（`///`），说明用途、错误、并发与性能特性。
- 使用 `tracing` 记录关键路径（含 `comic_id`、`page`、耗时），禁止 `println!`。
- 依赖版本在 `Cargo.toml` 固定到已锁定的次版本（见 `02` 第 1 节）。

> **历史段（2026-09-29 起）**：下面是 Tauri/React 时代的前端规范，前端资产已按 `docs/14` 退役；
> 现行界面规范见 `docs/07`（Slint + `crates/app/ui/*.slint`）。文档里出现 `web/`、`src-tauri/`、
> `crates/desktop` 都属于历史遗留，以 `docs/README.md` 的「架构现状」段为准。

### TypeScript / React

- `strict: true`；禁止 `any`（用 `unknown` + 类型守卫）。
- 组件单一职责；单个组件文件建议 ≤ 200 行，超过 300 行考虑拆分。
- 数据获取统一走唯一入口（历史写法：`web/packages/ipc/client.ts`；Slint 版 = 组件只读属性、
  行为走回调，业务在 `crates/app` 的状态机里）。
- 状态尽量局部；跨组件共享用 zustand store，避免 prop drilling 超过 2 层。
- 所有用户可见字符串走 i18n；禁止在 JSX 中写字面量文案。
- 列表/网格必须虚拟化（> 200 项）。
- 每个组件至少有"渲染 + 关键交互"的测试；复杂逻辑抽成纯函数并单测。

---

## 7. 依赖引入流程

引入新依赖前必须：

1. 说明现有依赖为何不够用（在提交信息或 PR 描述中写清）。
2. 检查：许可证（必须为 MIT/Apache-2.0/BSD 类；GPL/AGPL/商业限制型一律禁止）、最近 12 个月是否维护、下载量与替代方案。
3. 评估体积与性能影响（二进制体积、启动时间、编译时间）。
4. 更新 `02-architecture.md` 的选型表（版本 + 用途 + 原因）。
5. 若涉及原生依赖（C/C++ 编译或系统库），必须额外说明打包与分发影响。

**明确禁止**：`libarchive` crate（停维护）、任何 GPL 代码/依赖、未锁定版本的通配依赖、只在测试中需要的重依赖进主依赖表。

---

## 8. 明确禁止的事项

1. **复制 YACReader 源码**（GPL-3.0）。`/Users/zkw/ai/Comic/yacreader` 仅可阅读理解功能意图；实现必须独立编写。若某段逻辑不可避免高度相似，需在代码注释中说明"参考其行为，独立实现"。
2. 修改 `01`–`07` 规格之外的隐性行为（例如擅自改变快捷键、改变数据字段语义）。行为变化必须改文档。
3. 破坏性数据库迁移（删列/改语义）而不提供备份与回滚说明。
4. 静默失败（`catch {}` 空实现、忽略 `Result`、吞掉事件）。
5. 在测试中访问网络、依赖系统时区/语言/已有用户数据。
6. 把大文件（> 5 MB）提交进 git（fixtures 用脚本生成）。
7. 未经确认就改动项目名称、bundle id、许可证、签名配置。

---

## 9. 必须停下来问用户的场景

- 需要改变产品范围（新增 P0/P1 功能、砍功能）。
- 需要在 `01` 的"待确认项"（Q1–Q7）上做决定。
- 需要引入 GPL 或商业授权依赖、上架 App Store、或涉及付费服务。
- 需要破坏性数据迁移或改变库目录结构。
- 发现规格自相矛盾，或规格与实现冲突且影响用户可见行为。

提问要**具体**：给出选项、各自影响、你的推荐与理由，不要开放式发问。

---

## 10. 常见陷阱（踩过请补充）

| 陷阱 | 后果 | 规避 |
|---|---|---|
| 把全分辨率 RGBA 放进长时间缓存 | 内存爆掉（96 MB/页） | 只缓存交付图字节（`04` 第 7 节） |
| 在 IPC handler 里同步解码 | UI 卡死 | 一律丢给 worker pool |
| 每页都新建 SQLite 连接 | 性能差、锁竞争 | 使用连接池 / 单写者 actor |
| 用绝对路径存 `comic.path` | 库移动后全失效 | 相对库根存储 |
| 扫描时覆盖用户状态字段 | 用户丢进度/评分 | 只刷新"内容事实"列（见 `03` 第 3 节不变量 4） |
| 写回 ComicInfo.xml 后忘记哈希变化 | 记录错乱、进度丢失 | 写回后重算哈希并保留 `comic_info.id` |
| 前端直接拼 `invoke("cmd", ...)` | 类型漂移、重构困难 | 统一走 typed client |
| 忘记 `v` 参数 | 换了封面仍显示旧图 | 所有封面/页面 URL 带 `v` |
| E2E 用 `sleep` 等加载 | flaky | 用可观测状态（`data-testid` + `waitFor`） |
| 中文查询走 FTS 无结果 | 用户以为没书 | 含 CJK 时走 LIKE 分支 |

---

## 11. 任务完成报告模板

完成任务后，用这个结构汇报（写进 PR 描述或对话中）：

```
任务：M3-7 搜索（词法/AST/SQL + 预设 + 语法帮助）
状态：已完成
改动：crates/library/src/search/{lexer,parser,sql}.rs；crates/app/ui/library-dialogs.slint
验证：
  - cargo test -p library search：42 通过（含 6 条错误语法用例）
  - 基准：20k 库裸文本查询 118 ms（门槛 ≤ 150 ms）
  - E2E：搜索预设 + 语法错误提示通过
验收标准核对：逐条列出（见 05 LIB-10）
文档更新：03 第 2.5 节（CJK 分支说明）、08 任务状态
未决问题：无
```
