# 14 Tauri / TS 资产退役清理清单

> **状态：待执行。** 本文只列「要删什么、改成什么、按什么顺序、怎么验收」，**不包含任何删除动作**；
> 执行时按 §5 的批次逐项打勾，每批跑完门禁再进下一批。
>
> 背景：项目已**完全切换**到 Slint + Rust 架构（`apps/` 的两个应用 + `crates/*` 共享核心）。
> 旧 Tauri 壳、React/TSX 前端、M7 服务器与 WebUI 都不再需要，也没有对外交付过版本，因此
> `docs/11`（迁移方案）与 `docs/12`（差距盘点）中「旧壳冻结、直到 M6 才删」的过渡约束**作废**。
>
> 盘点日期：2026-09-29。盘点的复现命令见 §9。

---

## 1. 决策与范围

| # | 决策 | 说明 |
|---|---|---|
| D1 | 删除全部 Tauri 资产 | `tauri` / `tauri-build` / `tauri-plugin-*` 依赖、两个 Tauri 应用、`comic-desktop` 壳 |
| D2 | 删除全部 TS/前端资产 | `web/`（React + TSX + Vite + Vitest）、pnpm/Node 配置与依赖、`comic-ipc`（ts-rs 导出） |
| D3 | 删除 M7 服务器与 WebUI | **已确认（2026-09-29）**：`rust/apps/server`（唯一消费方是 WebUI）、`web/packages/web-ui`；`01` 的 LIB-40/41 标「不做」 |
| D4 | 保留共享 Rust 核心 | `crates/{core,archive,imaging,library,reader}` —— Slint 版直接依赖，是唯一的核心 |
| D5 | 保留 Slint 版工件 | `apps/**`（含自带工具链、`run.sh`/`bundle.sh`、测试与 demo）、`fixtures/`、`bench-results/` |
| D6 | 文档随代码一起清 | 规格（01–07）改口径，迁移/差距文档（11/12）归档，索引（README）重写，`AGENTS.md` 重写 |
| D7 | 不再需要 Node | CI 删除 node/pnpm 步骤；仓库根不再有 `package.json`/锁文件 |

**退役后的目标结构**

```
KWComic/
├── apps/                 # 两个 Slint 应用（书库 / 阅读器）+ 自带工具链 + 测试（可择机改名为 apps/）
├── rust/
│   ├── crates/{core,archive,imaging,library,reader}   # 唯一的核心层
│   └── (apps/ 整个消失)
├── fixtures/  bench-results/  assets/
├── docs/（01–07 规格、13 环境、14 本文、archive/11、archive/12）
├── scripts/（清空；打包脚本在 P3-4 另建）
├── .github/workflows/ci.yml   # 只剩 rust + apps 两个作业
├── Cargo.toml  Cargo.lock  rust-toolchain.toml
├── AGENTS.md  CHANGELOG.md  .gitignore
```

---

## 2. 清理总览（按层）

| 层 | 删除 | 改写 | 保留 |
|---|---|---|---|
| Rust workspace | `rust/apps/*`（3 个）、`crates/{desktop,ipc}` | 根 `Cargo.toml`、`crates/core` 去 TS 化 | `crates/{core,archive,imaging,library,reader}` |
| Node / 前端 | `web/`、`pnpm-*`、`package.json`、`.npmrc`、`eslint.config.js`、`tsconfig.base.json`、`node_modules/` | — | — |
| 脚本 | `scripts/`（5 脚本 + i18n 基线） | — | `apps/{run,bundle,setup-toolchain}.sh` |
| CI | `web` / `ipc-contract` / `app-build` 三个作业 | `ci.yml`（删 node/pnpm 步骤） | `rust`、`apps` 作业 |
| 文档 | — | `README`、`01`–`10`、`13`、`appendix-a`、`AGENTS.md` | `01`–`07`（改口径后）、`13`、`appendix-a`、`CHANGELOG.md` |
| 文档归档 | — | `11`、`12` → `docs/archive/` | — |
| Slint 版注释 | — | `apps/**` 里 24 个提到「Tauri 版」的文件、设置快照 | `apps` 代码与测试本身 |

---

## 3. 逐项清单

### 3.1 Rust workspace（`rust/`）

**整目录删除**

| 路径 | 体量 | 依据 |
|---|---|---|
| `rust/apps/library/` | 2,824 行 rs（5 文件）+ `tauri.conf.json` + `capabilities/` + `icons/` + `build.rs` + `package.json` | Tauri 书库壳，Slint 版已替代 |
| `rust/apps/reader/` | 2,758 行 rs（6 文件）+ 同上 | Tauri 阅读器壳，Slint 版已替代 |
| `rust/apps/server/` | 1,268 行 rs（3 文件） | M7 axum 服务器，唯一用途是托管 WebUI 静态资源 + `/api/*`（见 D3） |
| `crates/desktop/` | 2,329 行 rs（9 文件：`commands`/`dto`/`page_service`/`platform`/`protocol`/`state`/`window`） | Tauri 壳与 Tauri 专属页面服务；删除 `apps/*` 后无消费方 |
| `crates/ipc/` | 1,964 行 rs（9 文件：DTO + `export-ipc` bin） | 跨进程 IPC DTO 与 ts-rs 导出；删除 `apps/*` 后无消费方 |

> `[workspace] members = ["crates/*", "rust/apps/*"]` 是通配符，目录删掉即可，不用改 members；
> 但 `rust/apps/` 会变成空目录，顺手删掉。

**改写**

| 文件 | 动作 |
|---|---|
| `Cargo.toml`（根） | 删 `[workspace.dependencies]` 的 `ts-rs`、`tauri`、`tauri-build`、`tauri-plugin-dialog`、`axum`、`tokio`；删 `[profile.dev.package.comic-desktop]`、`[profile.dev.package.comic-reader]`（都是已删的包）；`exclude = ["web"]` 删掉；注释里「M7 HTTP 服务器」「Tauri」段落清理 |
| `Cargo.lock` | 重新生成（`cargo metadata` / `cargo check`）；Tauri 系 16 个直接命名的包（`tauri*`、`muda`、`objc2-web-kit`、`window-vibrancy`、`tray-icon`…）与其专属传递依赖消失 |
| `crates/core/Cargo.toml` | 删 `ts-rs.workspace = true` |
| `crates/core/src/error.rs` | 删 `use ts_rs::TS;`、`#[derive(..., TS)]`/`#[ts(export)]`；删 **`IpcError`** 与其两条单测（`ipc_error_*`）；**`ErrorCode` 保留**（被 archive/imaging/library/reader 的错误类型使用） |
| `crates/core/src/jobs.rs` | 整个文件删除（`JobId`/`JobProgress` 当前只有 `core` 与 `ipc` 使用），并去掉 `lib.rs` 里的 `pub mod jobs;` |
| `crates/core/src/lib.rs` | 模块列表与文档注释同步（去掉「IPC 错误协议」表述） |
| `crates/reader/src/session.rs` | 删 PDF raw-only 会话：`RawOnlySource`、`is_raw_only_path()`、`SessionManager::is_raw_only()`、`ReaderSession.raw_only` 字段、`OpenedComic.raw_only` 与单测 `opens_pdf_as_raw_only_session`；`open_source()` 的 `*.pdf` 分支改为返回明确错误（「PDF 需要由应用用 pdfium 渲染」，见 `docs/12` §5 R1） |
| `crates/archive/src/source.rs` | 删 `PageSource::is_raw_only()`（trait 默认方法，当前只有 `RawOnlySource` 覆写） |
| 其余 crate | 已确认 `archive`/`imaging`/`library`/`reader` 不依赖 `tauri`/`ts-rs`/`comic-ipc`，无需改动 |

### 3.2 Node / 前端（`web/` 与根配置）

| 路径 | 体量 | 动作 |
|---|---|---|
| `web/packages/library-app/` | 10,623 行 ts/tsx（51 文件） | 删除（Tauri 书库前端） |
| `web/packages/reader-app/` | 6,078 行（26 文件） | 删除（Tauri 阅读器前端） |
| `web/packages/ipc/` | 1,744 行（9 文件，含 `generated/*`） | 删除（ts-rs 类型 + invoke 客户端 + mock） |
| `web/packages/ui/` | 1,062 行（19 文件） | 删除（React 组件库，无消费方） |
| `web/packages/web-ui/` | 349 行（5 文件） | 删除（M7 WebUI，见 D3） |
| `web/testing/` | `setup-jest-dom.ts` | 删除（前端测试基建） |
| `pnpm-lock.yaml` / `pnpm-workspace.yaml` / `package.json` / `.npmrc` / `eslint.config.js` / `tsconfig.base.json` | — | 删除（Node 工具链配置；`package.json` 里的 `dev:*`/`build:*`/`i18n:check` 脚本随之消失） |
| `node_modules/`（221 MB） | 本地/CI 缓存 | 删除（已 gitignore，不进提交） |

### 3.3 脚本（`scripts/`）

| 文件 | 动作 | 依据 |
|---|---|---|
| `dev-library.sh` / `dev-reader.sh` | 删除 | 拉起 `tauri dev`；Slint 版用 `./scripts/run.sh [reader]` |
| `build-apps.sh` | 删除 | 构建 Tauri 二进制；Slint 版用 `./scripts/bundle.sh`（P3-4 可另写 `build-slint.sh`） |
| `gen-ipc.sh` | 删除 | 为前端生成 ts-rs 类型；无前端后无意义 |
| `check-i18n.sh` + `i18n-baseline.json` | 删除 | 只为统计 `web/packages/*/src` 的硬编码文案；Slint 版 i18n（P2-4）落地时另写扫描 `.slint` 的脚本 |

`scripts/` 目录本身可以删掉（打包脚本在 P3-4 另建），或留空目录 + `.gitkeep`。

### 3.4 CI（`.github/workflows/ci.yml`）

| 作业 | 动作 |
|---|---|
| `rust` | 保留（workspace 变小，命令不变） |
| `apps` | 保留（2026-09-29 刚接入） |
| `web` | 删除（不再有前端） |
| `ipc-contract` | 删除（不再有 ts-rs 类型漂移检查） |
| `app-build` | 删除（不再构建 Tauri 应用；打包在 P3-4 另立 `slint-bundle` 作业） |

同时删掉所有 `pnpm/action-setup`、`actions/setup-node`、`pnpm install` 步骤；`concurrency` 与 `on` 保持不变。
重写后整个 workflow 只剩 Node 无关的两个作业（macOS runner）。

### 3.5 文档（`docs/`）

| 文件 | 动作 | 要点 |
|---|---|---|
| `README.md`（索引） | 改写 | 项目描述去掉「Tauri 2 + React」；文档地图把 `11/12` 标为已归档、加入本文件（14） |
| `01-product-spec.md` | 改写 | 技术栈与理由（第 4 点）、Q6（服务器 + WebUI）→ LIB-40/41 标「不做（2026-09-29）」；LIB-31 已处理；术语表里的 Tauri/WebView/React 条目清理 |
| `02-architecture.md` | 大改 | 技术选型表删 Tauri/React/WebView；目录结构改为实际（`crates/*` + `apps`）；删 IPC、`comic://` 协议、前端进程模型章节；保留线程/性能/错误处理 |
| `03-data-model.md` | 小改 | 删 IPC/DTO 映射表述；设置项清单里「Tauri 版」措辞改为「历史键（与旧版 settings.json 同形）」；库/状态库 schema 不动 |
| `04-formats-and-imaging.md` | 中改 | 删「Markdown→WebView 解码降级」「`comic://raw` 交 WebView」等路径；PDF 章节改为 pdfium 方案（与 `12` 的 R1 结论一致）；保留编解码/缓存/性能预算 |
| `05-library-features.md` | 中改 | LIB-35 托盘（Tauri `tray-icon`）改为 Slint `SystemTrayIcon` 现状；LIB-31/42 已标注不做；「启动阅读器」命令措辞改为 Slint 版口径；保留其余功能规格 |
| `06-reader-features.md` | 小改 | 去掉 WebView 相关验收（如原生查看器），其余保留 |
| `07-ui-ux-and-shortcuts.md` | 中改 | 组件清单从 React 组件改为 Slint 组件；删 aria（Web）章节或注明「Slint accessibility 现状」；快捷键表保留；i18n 章节保留为待办 |
| `08-roadmap-and-tasks.md` | 大改/归档 | M0–M8 都是 Tauri 时代排期；建议整篇改为「历史路线（已归档）」或移动 meta 到 `archive/`，新路线以 `12`/issue 为准 |
| `09-testing-and-release.md` | 大改 | 删 Tauri 打包/签名/公证流程、WebdriverIO E2E、pnpm/vitest 章节；改为「Rust 单测 + Slint testing backend 集成用例 + （待做）截图回归/性能基线/打包」 |
| `10-agent-workflow.md` | 中改 | 门禁命令由 `pnpm`/`cargo` 双轨改为「根 `cargo`（共享 crate）+ `scripts/run.sh`（应用）」；提交 scope 去掉 `ipc`/`ui`(Web)；删 tsx/vitest 相关条目 |
| `11-slint-migration-plan.md` | 归档 | 移至 `docs/archive/11-slint-migration-plan.md`，文件头加「历史文档：迁移已完成，保留作追溯」 |
| `12-slint-gap-analysis.md` | 归档 | 移至 `docs/archive/12-tauri-gap-analysis.md`；文件头注明「对比基线（Tauri 版）已删除，本文仅历史」；其中仍有效的待办（P2-3 文件关联、P2-4 i18n、P3-2/3/4）在退役后由 issue 或新路线文档承接 |
| `13-slint-dev-setup.md` | 小改 | 去掉「Tauri 版怎么跑」的对照；其余（本地工具链/skia/换源/排障）保留 |
| `appendix-a-yacreader-inventory.md` | 小改 | 保留历史盘点；删「同时提供 LIB-42 导入」「`.ydb` 复用」等已取消承诺（YDB 已在 2026-09-29 移除） |
| `dev-setup.md` | 重写 | 目前讲 Tauri/pnpm 环境；改为「共享 crate + Slint 应用」两段 |

### 3.6 `AGENTS.md`（仓库级代理规则）

| 章节 | 动作 |
|---|---|
| §0 项目与迁移状态 | 删「过渡期现状」「旧壳冻结/只做必要修复」「M6 整体删除」；改为「仓库只含 Slint + Rust 两个应用（`apps/`）+ 5 个共享 crate；`docs/archive/11,12` 是历史」 |
| §1 工作方式 | 提交 scope 去掉 `ipc`（保留 `reader/library/archive/imaging/db/ui/slint/docs/ci`）；「push/PR 前人工确认」保留 |
| §6 依赖方向 | 分层图删 `ipc`、`desktop`、`ui`(Web)、`shell`；改为实际：`core → {archive, imaging, library, reader}` + `apps` 依赖全部 |
| §7 Rust 约定 | 保留双工具链说明（根 workspace 1.95 用于共享 crate，`apps/` 自带），删 Tauri 相关示例 |
| §8 线程与性能 | 保留（本就是 Slint 口径），去掉「与 Tauri 对齐」背景句 |
| §9 Slint 约定 | 保留；补一句「渲染后端固定 Skia，见 `apps/`」 |
| §11 不要碰/不要提交 | 删 `web/`、`tauri` 相关条目；保留 `target/`、`.toolchain`、`target`、`fixtures/demo/comics/` 等忽略规则说明 |

### 3.7 Slint 版自身的注释与快照（`apps/**`）

当前有 **24 个文件**提到「Tauri」（多为注释里的对照说明），清单如下（执行时逐个过一遍）：

```
crates/app/Cargo.toml                      README.md
crates/app/src/common.rs                   crates/app/src/reader/app.rs
crates/app/src/settings/mod.rs             crates/app/src/reader/disk_cache.rs
crates/app/src/settings/tests.rs           crates/app/src/reader/nav.rs
crates/app/src/settings/values.rs          crates/app/src/reader/pages.rs
crates/app/src/library/preference.rs       crates/app/ui/app-dialogs.slint
crates/app/src/library/selection.rs        crates/app/ui/reader-adjust-panel.slint
crates/app/src/library/duplicates_view.rs  crates/app/ui/reader-help.slint
crates/app/src/library/app/folders.rs      crates/app/ui/reader.slint
crates/app/src/library/app/lifecycle.rs    crates/app/ui/tray.slint
crates/app/src/library/app/maintenance.rs
crates/app/src/library/app/numbers.rs
crates/app/src/library/app/tray.rs
crates/app/src/library/app/view.rs
```

其中两处指向已删路径，必须改（其余是措辞）：

| 位置 | 现状 | 动作 |
|---|---|---|
| `crates/app/src/library/preference.rs` | 「见 `rust/apps/library/src/lib.rs` 的 `library_sort_preference`」 | 改为「见 `docs/03` 第 7 节的排序偏好键」 |
| `crates/app/src/reader/nav.rs` | 「与 Tauri 版 `web/packages/reader-app/src/App.tsx` 的 `forward` 语义一致」 | 改为「与 `docs/07` 第 5 节的翻页语义一致」 |

| 位置 | 动作 |
|---|---|
| `crates/app/src/settings/tests.rs` | `TAURI_DEFAULT_JSON` 快照来源消失 → 改名为 `LEGACY_DEFAULT_JSON`（或 `EXPECTED_DEFAULT_JSON`），注释写明「来自已退役的 Tauri 版，作兼容性期望值保留」 |
| `crates/app/src/settings/mod.rs`、`values.rs` | 「与 Tauri 版共用同一份 settings.json」「权威定义在 `crates/desktop/...`」→ 改为「与历史版本共用的同一份 settings.json / 语法定义见 `docs/03` 第 7 节」 |
| `crates/app/src/common.rs` | 「与 Tauri 版共用数据目录」「把现有 Tauri 版阅读器拉起来」→ 改为「两个 Slint 应用共用数据目录」；`find_reader_binary()` 里指向仓库根 `target/{debug,release}/comic-reader` 的回退路径删掉（那是已删的 Tauri 阅读器；POC 自己的二进制优先） |
| `crates/app/src/library/**`、`src/reader/**` 其它注释 | 用 `rg -n -i tauri apps --glob '!target' --glob '!.toolchain'` 逐条改成中性表述（「与历史 Tauri 版行为一致」→「按 `docs/05/06` 的验收口径」） |
| `crates/app/ui/reader-help.slint`、`README.md` | 同上（快捷键说明里的「与 Tauri 版默认键位对齐」改为「与 `docs/07` 第 5 节对齐」） |
| `CHANGELOG.md` | **历史条目保留原样**（含 Tauri 时代的记录），只在退役批次新增一条「2026-09-29 — 退役 Tauri/TS 资产」 |

### 3.8 根配置与其它

| 文件 | 动作 |
|---|---|
| `.cargo/config.toml` | 删除（只有 `TS_RS_EXPORT_DIR` / `TS_RS_LARGE_INT` 两个 ts-rs 环境变量）；整个 `.cargo/` 目录可删 |
| `.gitignore` | 删 `node_modules/`、`dist/`、`.pnpm-store/`、`web/packages/*/dist/`、**`rust/apps/*/gen/`、`rust/apps/*/target/`**（后两条随 apps 删除变成死规则）；保留 `target/`、`yacreader/`、`bench-results/2*.json`、`fixtures/generated/`、`.toolchain/`、`target/`、`fixtures/demo/comics/`、`crates/app/vendor/pdfium/` |
| `assets/app-icon.png` | **保留（已确认 2026-09-29）**：当前无引用（Tauri 图标在各 app 的 `icons/` 里），留给 P3-4 的 Slint 打包使用。→ 2026-10-03 已按此接入打包，随后拆成 `app-icon-library.png` / `app-icon-reader.png`，原文件删除 |
| `pnpm`/Node 相关缓存 | `node_modules/`（221 MB）删除；`target/`（6.1 GB）与 `target/`（19 GB）是构建产物，可 `cargo clean` 回收，不属于提交内容 |

### 3.9 共享 crate 的术语/注释清扫（Tauri 命名残留）

删除 `apps/*` 与 `ipc`/`desktop` 后，5 个共享 crate 里仍有 **18 个文件**的注释/文案提到 Tauri 时代的
`IPC`、`comic://` 协议与 WebView（都是文字，不是代码依赖）。清理口径：**只改注释与用户可见文案，
不动任何公开签名、字段格式与行为**。

**必须保留的（改了会真的影响功能）**

- `Session.hash` / 会话键的格式 `f:<sha1>:<size>`：Slint 版的磁盘交付缓存键（`RenderKey.content_hash`）
  就是它，**只改注释里的「`comic://` 会话键」措辞，不改格式**；
- `imaging` 里按区域解码/缩放的 helper（原 `comic://tile` 路径）：瓦片交付（R3）将来要用，
  **只把注释里的协议名前缀去掉**，代码不动。注意：`decode_wide` 目前唯一的调用方是
  `comic-reader-core::render`，而 Slint 版用自己的 `reader/pages.rs`、导出走 `comic_imaging::decode`，
  所以删掉 Tauri 后 `render` 模块会暂时没有消费方 —— 本次**不删**（R3 瓦片/长条与 P0-6 会复用或替代它），
  只在 `docs/12` 之外登记为后续任务：要么在 R3 里重新接上，要么单独提一次「裁剪 core 渲染死代码」；
- `RawOnlySource`（PDF 原始字节会话）：**本次一并删除**（2026-09-29 复核结论：不影响 Slint 版现在与将来的
  PDF 路径，详见 §11.5）。

| 文件 | 命中 | 动作 |
|---|---|---|
| `crates/core/src/error.rs` | 「领域错误与 IPC 错误协议」、`IpcError` 注释 | 改标题注释；`IpcError` 本身按 §3.1 删除 |
| `crates/library/src/lib.rs` | 「被谁消费：`apps/library`（Tauri 命令）」 | 改为「被 Slint 版书库消费」 |
| `crates/library/src/{third_party,stats,assign_numbers,comicvine,metadata_edit,maintenance,folder,organize,duplicates}.rs` | 「`library_*` IPC」「前端回传」「侧栏 IPC」等 | 改为 Slint 口径（「书库应用」/「设置面板」） |
| `crates/reader/src/{problems,queue,export,render,session}.rs` | 「IPC `reader_*`」「前端面板」「`apps/reader` 的 `comic://` 处理器」「`comic://raw` 交 WebView」「`comic://tile`」 | 改为「阅读器应用」/「按区域交付」；`session.rs` 的 raw-only 错误文案去掉协议名 |
| `crates/imaging/src/{decode,pipeline}.rs` | 「`comic://tile` 切片」「WebView 可直接显示」 | 改为「按区域交付（瓦片）」「可原样直通」 |

清扫依据命令（执行时逐条改完再跑一遍，期望只剩 `docs/archive`、`CHANGELOG.md`）：

```bash
rg -n 'IPC|WebView|comic://|apps/' crates --glob '!target'
```

---

## 4. 依赖清理明细

### 4.1 Cargo（根 `[workspace.dependencies]`）

| 依赖 | 当前消费方 | 退役后 |
|---|---|---|
| `tauri`（含 `tray-icon` feature）、`tauri-build`、`tauri-plugin-dialog` | `apps/{library,reader}`、`crates/desktop` | **删** |
| `ts-rs` | `crates/ipc`、`crates/core` | **删**（core 里的 `#[derive(TS)]` 一起删） |
| `axum`、`tokio` | `apps/server` | **删**（D3；将来要 HTTP API 再立项） |
| `nanoid` | `core`、`reader`、`server` | **留**（core/reader 生成 id） |
| `dirs` | `core` | 留 |
| `serde` / `serde_json` / `thiserror` / `tracing*` / `rusqlite` / `image` / `zip` / `sevenz-rust2` / `unrar` / `walkdir` / `fast_image_resize` / `kamadak-exif` / `imageio` / `sha1` / `trash` / `fs4` / `encoding_rs` / `base64` / `tempfile` / `criterion` | 共享 crate | 全留 |
| `[profile.dev.package.comic-desktop]` | `crates/desktop` | 删 |
| `[profile.dev.package.comic-reader]` | `apps/reader` | 删（注意：`comic-reader-core`、`comic-imaging`、`comic-archive` 的 profile 保留） |

`Cargo.lock` 现状 574 个包，其中直接命名含 Tauri 系的 16 个（`tauri*`、`muda`、`objc2-web-kit`、`window-vibrancy`、`tray-icon` 等），加上其专属传递依赖（wry、objc2-* 等）会一并消失；执行批次 1 时用 `cargo tree` 记录前后对比。

### 4.2 npm / Node

| 项 | 动作 |
|---|---|
| `@tauri-apps/api`、`@tauri-apps/cli`、`@tauri-apps/plugin-dialog` | 随 `web/` 与 `rust/apps/*/package.json` 删除 |
| React 全家桶（`react`、`react-dom`、`@types/react*`、`@vitejs/plugin-react`、`@testing-library/*`） | 随 `web/`、根 `package.json` 删除 |
| `vite`、`vitest`、`eslint`、`typescript`、`tailwindcss`、`jsdom`、`globals`、`@eslint/js`、`typescript-eslint`、`@tailwindcss/vite` | 同上 |
| `node_modules/`、`pnpm-lock.yaml`、`pnpm-workspace.yaml` | 删除（D7：仓库不再需要 Node） |

### 4.3 文件系统/缓存

- `.cargo/config.toml`（ts-rs 环境变量）删除；
- `node_modules/`（约 221 MB）删除；
- `target/`（约 6.1 GB）与 `target/`（约 19 GB）可 `cargo clean` 回收（构建产物，本来就不提交）。

---

## 5. 执行批次（每批都能独立编译 + 过门禁）

> 全程在一个分支（建议 `chore/retire-tauri`）上分批提交，先打 tag `legacy-tauri` 作为归档点。
> 每批的门禁见 §6 的对应命令。

**批次 0：准备**
1. 确认工作区干净（`git status` 只剩 `AGENTS.md` 这类既定未跟踪文件）。
2. `git tag legacy-tauri`（归档当前状态，删错可随时 `git checkout legacy-tauri`）。
3. 记录现状：`git rev-parse HEAD`、`cargo metadata` 的包数、`du -sh web node_modules`。

**批次 1：Rust 侧删除（最大的一步）**
1. 删 `rust/apps/{library,reader,server}`、`crates/{desktop,ipc}`、空的 `rust/apps/`。
2. 改根 `Cargo.toml`（§4.1 的删依赖 + 删两个 profile + 删 `exclude = ["web"]`）。
3. `crates/core`：删 `ts-rs` 依赖、`TS` derive、`IpcError`、`jobs.rs`（§3.1）。
4. `crates/reader` + `crates/archive`：删 PDF raw-only 会话（§3.1 的两行），PDF 改为返回明确错误。
5. 门禁：`cargo fmt --all -- --check` / `cargo clippy --workspace --all-targets -- -D warnings` / `cargo test --workspace`
   （此时 workspace 只剩 5 个 crate；`Cargo.lock` 自动收敛）。
6. 提交：`refactor(rust)!: 删除 Tauri 应用/IPC/desktop 与 PDF raw-only 会话，workspace 只保留共享核心`。

**批次 2：前端与脚本**
1. 删 `web/`、`pnpm-lock.yaml`、`pnpm-workspace.yaml`、`package.json`、`.npmrc`、`eslint.config.js`、`tsconfig.base.json`、`node_modules/`。
2. 删 `scripts/`（5 个脚本 + `i18n-baseline.json`）。
3. 门禁：根 `cargo` 三连（不受影响）+ `apps` 三连（§6）。
4. 提交：`chore: 删除 React/TSX 前端与 Node 工具链（含 pnpm 锁文件与脚本）`。

**批次 3：CI 与根配置**
1. 重写 `.github/workflows/ci.yml`（§3.4：只留 `rust` + `apps`）。
2. 删 `.cargo/config.toml`（及空目录）。
3. 改 `.gitignore`（§3.8）。
4. 校验：`python3 -c "import yaml,pathlib;yaml.safe_load(pathlib.Path('.github/workflows/ci.yml').read_text())"`。
5. 提交：`ci: 退役 Tauri/Web 作业与 ts-rs 配置，CI 只保留 Rust 与 Slint 原型`。

**批次 4：文档与 AGENTS.md**
1. 按 §3.5 逐份改写；`git mv docs/11-… docs/archive/11-…`、`git mv docs/12-… docs/archive/12-…`（新建 `docs/archive/README.md` 说明「历史文档，不再维护」）。
2. 重写 `docs/README.md` 索引（加入 14、11/12 标归档）。
3. 按 §3.6 改 `AGENTS.md`。
4. 门禁：`rg -n 'docs/(11|12)-' docs/README.md` 应指向 `archive/`；文档内链接自检（手动过一遍索引）。
5. 提交：`docs: 退役 Tauri/TS 相关文档，归档迁移与差距盘点，重写索引与 AGENTS.md`。

**批次 5：Slint 版注释与快照**
1. 按 §3.7 扫 `apps/**`（当前 24 个文件提到 Tauri）逐条改成中性表述。
2. `common.rs` 删掉指向仓库根 `target/` 的阅读器回退路径。
3. `CHANGELOG.md` 新增退役条目（含「旧数据需要重建」不需要——库/状态库 schema 未动）。
4. 门禁：`apps` 三连 + 手工冒烟（见 §6 最后两条）。
5. 提交：`refactor(slint): 去掉源码与文档里对已退役 Tauri 版的引用`。

**批次 6：验收与收尾**
1. 跑 §6 的全部断言。
2. `cargo clean` + 删 `node_modules`（可选，回收约 25 GB）。
3. 手工冒烟：`./scripts/run.sh <demo>` 开库、右键打开阅读器、`⌘,` 设置、托盘菜单、退出。

---

## 6. 验收断言（可直接复制执行）

```bash
# 0) 工作区与归档点
git status --short                      # 应无 Tauri/前端相关改动残留
git tag -l legacy-tauri                 # 归档 tag 存在

# 1) 代码与当前入口文档里不再有 Tauri / ts-rs / ipc / desktop
#（历史坐标：docs/02/04/05/06/07/09/10/11/12 仍含 Tauri 时代描述 + 状态标注，属预期）
rg -n -i 'tauri|@tauri|ts-rs|ts_rs|comic_ipc|comic-ipc|comic_desktop|comic-desktop' \
   crates apps scripts README.md AGENTS.md .github
# 期望：只剩「已退役」这类历史说明（AGENTS.md / README.md 的提示行）；代码与脚本零命中

# 2) 仓库不再有前端/Node
ls web pnpm-lock.yaml pnpm-workspace.yaml package.json .npmrc eslint.config.js tsconfig.base.json 2>&1 | grep -v 'No such file'
# 期望：全部 "No such file"（无输出）
rg -n -i 'react|vite|vitest|pnpm|tsx' crates apps scripts README.md AGENTS.md .github
# 期望：无输出（bench-results/ 与历史文档里的记录不算）

# 3) Cargo 依赖树里没有 Tauri
cargo tree --workspace -e normal | rg -i 'tauri|wry|muda|objc2-web-kit' || echo "OK: no tauri in tree"

# 3b) 共享 crate 里不再有 Tauri 时代术语（IPC / WebView / comic:// / apps/）
rg -n 'IPC|WebView|comic://|apps/' crates apps --glob '!target' --glob '!.toolchain'
# 期望：无输出（§3.9 清扫完成后；`docs/archive`、CHANGELOG 不在扫描范围内）

# 3c) 关键行为不变量（清扫只改文案，不改格式/签名）
cargo test -p comic-reader-core --lib session::tests    # 会话键 f:<hash> 相关用例仍绿
cargo test -p comic-imaging --lib                       # 按区域解码/缩放用例仍绿

# 4) 门禁
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
( cd apps && ./scripts/run.sh fmt -- --check && ./scripts/run.sh clippy --all-targets && ./scripts/run.sh test )

# 5) 文档索引自检
for f in $(rg -o '\(\./([0-9a-z-]+\.md)\)' -r '$1' docs/README.md); do test -f "docs/$f" || echo "missing: $f"; done

# 6) 手工冒烟（真机）
./scripts/run.sh fixtures/demo/comics        # 书库：打开库 → 右键「打开」→ 阅读器起来 → 托盘图标在
```

---

## 7. 明确保留（不清理）

- `crates/{core,archive,imaging,library,reader}` —— 唯一核心层（Slint 版直接依赖）；
- `apps/**` —— 两个 Slint 应用、自带工具链、`run.sh`/`bundle.sh`/`setup-toolchain.sh`、单元与集成测试、demo；
- `fixtures/`（EPUB/ZIP 样例）、`bench-results/`（基准与性能记录）、`assets/app-icon.png`（待 P3-4 用；
  2026-10-03 拆分并删除，见 §3.8）；
- `docs/01`–`07`（改口径后作为规格）、`docs/13`、`docs/appendix-a`、`CHANGELOG.md`（历史条目原样保留）；
- `rust-toolchain.toml`（共享 crate 的门禁工具链）、`.github/workflows/ci.yml`（重写后）。

---

## 8. 风险与注意

| # | 风险 | 缓解 |
|---|---|---|
| R1 | 删除 `comic-desktop` 后 `apps/server` 编译失败 | 本方案已把 `apps/server` 一并删除（D3）；若将来要 HTTP API，另起不带 Tauri 的新 crate |
| R2 | 删除 `comic-ipc` 会连带 `core` 的 `ErrorCode` | **不要删 `ErrorCode`**：它被 archive/imaging/library/reader 的错误类型使用；只删 `IpcError` 与 `TS` derive |
| R3 | `comic-reader` 与 `comic-reader-core` 名字相近，profile 删错 | 只删 `[profile.dev.package.comic-reader]`（app）与 `comic-desktop`；`comic-reader-core`/`comic-imaging`/`comic-archive` 的 profile 保留 |
| R4 | 退役时 Slint 版还没有打包（P3-4） | 顺序上把「删 CI 的 Tauri 打包」安排在 P3-4 之后；本清单批次 3 可延后执行，其余批次不受影响 |
| R5 | `apps` 的 `find_reader_binary()` 回退路径指向已删的 Tauri 阅读器 | 批次 5 一并删掉该回退分支；正常路径（POC 自己的 `target/debug/comic-reader` + socket）不受影响 |
| R6 | 设置文件兼容性 | `settings.json` 是 Rust 侧共用产物，结构未变；`TAURI_DEFAULT_JSON` 快照失去来源但保留为静态期望值即可，**不需要重建用户数据** |
| R7 | 文档删改遗漏导致规格与实现不一致 | 批次 4 单独提交，并在 `docs/README.md` 明确「01–07 为当前规格，11/12 为历史」 |
| R8 | 误删共享资源（`fixtures/`、`assets/`、`bench-results/`） | §7 列出保留清单；删除前用 §6 的断言 1/2 复核命中范围 |

---

## 9. 盘点复现命令（2026-09-29 的证据）

```bash
# 谁依赖 tauri / comic-ipc / comic-desktop
rg -n 'comic-ipc|comic-desktop' --glob 'Cargo.toml' .
rg -ln 'tauri' --glob 'Cargo.toml' .

# 各资产体量
for d in rust/apps/library rust/apps/reader rust/apps/server crates/desktop crates/ipc; do
  printf "%-24s %5s 行\n" "$d" "$(find $d -name '*.rs' | xargs cat | wc -l)"; done
find web -type f -not -path '*/node_modules/*' | wc -l
find web -type f -name '*.ts*' -not -path '*/node_modules/*' | xargs cat | wc -l

# 前端消费方（决定哪些能删）
for f in web/packages/*/package.json; do echo "--- $f"; rg -n 'tauri|@comic-suite' "$f"; done
rg -n 'comic_desktop|comic_ipc' rust/apps/server/src/*.rs

# 文档侧命中
for kw in Tauri WebUI pnpm React tsx server; do printf "%-8s " "$kw"; rg -c "$kw" docs/*.md | tr '\n' ' '; echo; done
```

---

## 10. 与其它文档的关系

- `11`（迁移方案）、`12`（差距盘点）：退役后归档到 `docs/archive/`，只作历史；其中仍有效的待办
  （P2-3 文件关联、P2-4 i18n、P3-2 截图回归、P3-3 性能基线、P3-4 打包）由新的路线文档或 issue 承接。
- `13`（Slint 原型环境）：继续有效，是退役后唯一的开发环境说明（去掉 Tauri 对照后）。
- `AGENTS.md`：退役后是唯一的代理规则来源（按 §3.6 重写）。

---

## 11. 删除安全性复核（2026-09-29）

写本文档后做了一次「别删错、别影响 Slint 版」的复核，方法与结论如下；发现的问题已补回 §3.9、§3.7、§3.8。

### 11.1 结论表（每一项都有命令证据）

| 将删资产 | `apps/` 引用 | 共享 crate 引用 | 结论 |
|---|---|---|---|
| `rust/apps/{library,reader}` | 只有注释；`common.rs::find_reader_binary()` 有一条指向仓库根 `target/{debug,release}/comic-reader` 的**兜底**（POC 自己的二进制优先、socket 优先） | 无（`library/src/lib.rs` 仅一句「被 apps/library 消费」的注释） | ✅ 可删；批次 5 删兜底 + 改注释 |
| `rust/apps/server` | 无 | 无（只有它自己依赖 `desktop`/`ipc`） | ✅ 可删（WebUI 一并取消，D3） |
| `crates/desktop` | 仅注释（`settings/{mod,values,tests}.rs` 提到 `AppSettings` 快照与语法来源） | 无（`library`/`reader`/`archive`/`imaging` 都不引用） | ✅ 可删；快照按 §3.7 改名保留 |
| `crates/ipc` | 无 | 无（`core` 反向不依赖它；`ErrorCode` 属于 core） | ✅ 可删 |
| `web/`（含 web-ui、ipc TS 包） | 无 | 无（全仓唯一命中是 `crates/ipc` 自己的 `GENERATED_DIR` 常量，随它一起删） | ✅ 可删 |
| `scripts/` + Node 配置 | 无（POC 只用自带 `run.sh`/`bundle.sh`/`setup-toolchain.sh`） | 无 | ✅ 可删 |
| `.cargo/config.toml` | 无（只有 `TS_RS_*`，POC 不用 ts-rs） | 无关 | ✅ 可删 |
| `core` 的 `ts-rs` / `IpcError` / `jobs.rs` | 无（POC 只用 `core::{clock,open_channel,paths,settings}`） | `JobId`/`JobProgress` 仅 `core`+`ipc`；`IpcError` 仅 `apps`+`ipc`+`desktop`+`core` 自身测试 | ✅ 按 §3.1 删；**`ErrorCode` 保留**（archive/imaging/library/reader 的错误类型都在用） |

### 11.2 「不影响 Slint 版功能」的三条硬证据

1. **依赖层面**：`crates/app/Cargo.toml` 的依赖里没有 `tauri`/`tauri-build`/`tauri-plugin-*`/`ts-rs`/
   `comic-ipc`/`comic-desktop`（逐行核对）；`./scripts/run.sh clippy --all-targets` 在删除前的依赖图里也不含这些包。
2. **代码层面**：`rg -n 'comic_ipc|comic_desktop|apps/|web/packages' apps` 只命中注释（4 处路径引用），
   **没有任何 `use`/路径依赖**；POC 用到的 core 模块只有 `clock`、`open_channel`、`paths`、`settings`，
   全部在保留清单里。
3. **运行层面**：书库打开阅读器走「socket 优先 → `target/debug/comic-reader`」；
   PDF 走 `is_pdf` → pdfium 探测 → 外部打开；数据目录/设置文件/状态库都在 `~/Library/Application Support/ComicSuite`
   与库内 `.comiclibrarian/`，与前端/服务器无关。

### 11.3 本次复核发现并已补进清单的问题

| # | 问题 | 落点 |
|---|---|---|
| 1 | 共享 crate 里还有 18 个文件的 `IPC` / `comic://` / WebView / `apps/` 注释与文案（含 `session.rs` 的用户可见错误文案） | 新增 §3.9（含「只改文案不改格式」的边界与逐文件清单） |
| 2 | `.gitignore` 里的 `rust/apps/*/gen/`、`rust/apps/*/target/` 会变成死规则 | 补进 §3.8 |
| 3 | `apps` 的 24 个文件清单与「两处指向已删路径」的注释（`preference.rs`、`nav.rs`）没有落到文件级 | 补进 §3.7 |
| 4 | 验收断言缺少「共享 crate 术语清零」与「关键不变量（会话键格式、按区域解码）仍绿」两条 | 补进 §6 的断言 3b / 3c |

### 11.4 执行前仍建议人工确认的三点

1. ~~`rust/apps/server` 的 HTTP API 是否有人在用~~ → **已确认：直接删**（2026-09-29）；
2. ~~`RawOnlySource` / `comic://tile` helper 的去留~~ → **已答复**：`RawOnlySource` 删（不影响 PDF 开发，
   见 §11.5）；`comic://tile` 对应的按区域解码 helper 与 `reader::render` **保留**（R3 要用），只改注释；
3. ~~`assets/app-icon.png` 去留~~ → **已确认：保留**（留给 P3-4 打包；2026-10-03 已用于打包，
   随后按设计稿拆成 `app-icon-library.png` / `app-icon-reader.png`）。

### 11.5 「删 PDF 相关代码会不会影响 Slint 版」的核查（回答 2026-09-29 的提问）

**结论：删 `RawOnlySource`（Tauri 的 PDF raw-only 会话）不影响 Slint 版的 PDF 路径；删按区域解码 helper
才会影响将来的瓦片交付，所以后者保留。**

证据（现状）：

1. Slint 版对 PDF 是**分流处理**，不进会话：
   `crates/app/src/common.rs` 的 `is_pdf()`（注释明确写「PDF 走 pdfium spike / 外部打开的降级路径，不进会话」）
   → `crates/app/src/reader/app.rs::open_path()` 里 `if util::is_pdf(&path) { open_pdf_fallback(path); return; }`
   → `open_pdf_fallback()` 用 `reader/pdf.rs::PdfSpike`（pdfium 探测/按页渲染）→ 失败则 `open_externally()`。
2. `RawOnlySource` 的消费方只有 Tauri 侧：`open_source()` 是 `pub(crate)`，仅 `SessionManager::open` 调用；
   `is_raw_only()` 除了 core 自身的单测，唯一调用点是 `rust/apps/reader`（将删）；
   `apps` 里 `rg 'raw_only|rawOnly'` **零命中**。
3. 将来的 P0-6「PDF 正式会话」需要的是「pdfium 把某页渲染成 RGBA」，与 raw-only（页数 0、`read_page` 报错、
   把原始字节交 WebView）无关；Slint 版已经有 `reader/pdf.rs` 的 spike 作为起点。

删除时的一并改动清单（已写入 §3.1 / §5 批次 1）：

| 位置 | 动作 |
|---|---|
| `reader/src/session.rs` | 删 `RawOnlySource`、`is_raw_only_path()`、`SessionManager::is_raw_only()`、`ReaderSession.raw_only`、`OpenedComic.raw_only`、单测 `opens_pdf_as_raw_only_session` |
| `reader/src/session.rs::open_source()` | `*.pdf` 分支从「返回 RawOnlySource」改为「返回明确错误」（文案指向 pdfium 方案，告调用方用应用层渲染/外部打开） |
| `archive/src/source.rs` | 删 `PageSource::is_raw_only()` 默认方法 |
| `comic-ipc` 的 `ReaderStateDto.rawOnly` | 随 `crates/ipc` 一起删除，无需单独处理 |
| 文档 | `docs/04`（交付模式）、`docs/12`（R1 与 PDF 行）改为 pdfium 口径；`docs/06` 里「WebView 原生查看器」验收改为「pdfium 渲染」 |

风险与兜底：

- 若将来确实要「把 PDF 原样交给外部阅读器」，那是**应用层**行为（Slint 版已有 `open_externally`），
  不需要 core 的 raw-only 会话；
- 若发现遗漏的消费方，`cargo check --workspace` 会立刻报错；归档 tag `legacy-tauri` 可随时找回实现。

---

## 12. 阶段 1 执行记录：目录改名 + 合并 workspace（2026-09-29）

退役完成后紧接着做了「结构收敛」（用户拍板按 §三 的阶段 1 执行），实际改成了：

```
KWComic/
├── Cargo.toml / Cargo.lock / rust-toolchain.toml   # 唯一 workspace（members = crates/* + apps）
├── .toolchain/  target/                            # 仓库自带工具链与唯一构建目录（gitignore）
├── crates/{core,archive,imaging,library,reader}/    # 原 rust/crates/*（前缀拍平）
├── apps/                                            # 原 slint-poc/*（包名 comic-suite-desktop，两个 bin）
│   ├── src/{library,reader,common.rs,settings/}     # 两个 bin：书库 / 阅读器
│   ├── ui/*.slint  tests/*.rs  tools/window-id.c
│   └── vendor/（pdfium，gitignore）
├── scripts/{run,setup-toolchain,bundle}.sh          # 原 apps/*.sh，改为仓库根入口
├── fixtures/demo/（原 apps/demo/）                  # 演示库生成脚本 + gitignore 的合成库
└── README.md                                        # 原 apps/README.md 提升为仓库 README
```

要点与验证：

- 全部用 `git mv` 保历史；`.toolchain/`、`crates/app/vendor/`、`fixtures/demo/comics/`、`apps/target/` 等
  本地产物不进仓库（`.gitignore` 已合并原 `apps/.gitignore` 的规则）；
- 删除 `apps/Cargo.lock` 与 `apps/rust-toolchain.toml`，全仓库只剩一份锁文件与一份工具链声明；
- `scripts/run.sh` / `setup-toolchain.sh` / `bundle.sh` 改为仓库根视角（工具链 `.toolchain/`、
  目标目录 `target/`、`cargo run -p comic-suite-desktop --bin …`）；
- CI 拆成 `rust`（核心 crate，`--exclude comic-suite-desktop` 避开 Skia）与 `apps`
  （`./scripts/run.sh clippy/test -p comic-suite-desktop`）两个作业；
- 全仓文档与 `AGENTS.md` 的路径引用同步（`slint-poc/` → `apps/`、`rust/crates/` → `crates/`、
  `./run.sh` → `./scripts/run.sh`），`CHANGELOG.md` 的历史条目保持原样；
- 验证：`./scripts/run.sh fmt -- --check` / `clippy --workspace --all-targets -D warnings` /
  `test --workspace` 全绿（核心 417 项 + 应用 69 单测 + 2 条书库集成 + 1 条阅读器集成）；
  `rg 'slint-poc|rust/crates'` 在代码与文档里零命中（CHANGELOG 历史除外）。

**阶段 2a（已完成，同日）**：包名 `comic-library-slint` → `comic-suite-desktop`（显式 bin
`comic-library` / `comic-reader`）；`.app` → `target/ComicSuite*.app`、bundle id →
`dev.kwcomic.library` / `dev.kwcomic.reader`；`POC_LOG`/`POC_PDFIUM_LIB`/`POC_RUSTUP_INIT_URL` →
`CS_*`；日志 `target/app.log`；缓存目录 `reader/poc/` → `reader/rgba/`（旧目录作废）。
脚本、CI、文档与测试同步更新，门禁 + 打包 + 真机冒烟全绿（见 `CHANGELOG.md` 同日条目）。

**阶段 2b（已完成第一步，2026-09-29）**：应用逻辑整体收进 `crates/app`（包 `comic-suite-desktop`，
含两个应用状态机、Slint UI 与集成测试）；`apps/library`（包/bin `comic-library`）与
`apps/reader`（包/bin `comic-reader`）成为两个**入口薄包**，各自只依赖 `crates/app` 调 `run()`。
workspace members 变为 `["crates/*", "apps/*"]`；脚本/CI/文档路径同步；门禁、打包与真机冒烟全绿。
**下一步（可选）**：把 `crates/app` 再拆成 `crates/ui`（.slint 组件）+ `crates/app-common`（common/settings）
+ 两个各自持有状态机的应用 crate；当前入口包已独立，拆与不拆都不影响发布。

**原阶段 2b 计划（保留作参考）**：把 `apps` 拆成 `apps/library` + `apps/reader`，抽出
`crates/ui`（.slint 组件）与 `crates/app-common`（`common.rs` + settings 包装）；包名/二进制名改为
`comic-library` / `comic-reader`，`.app` 的 bundle id 从 `dev.kwcomic.slint-*-poc` 换成正式值
（bundle id 改动需用户确认）；同时清掉内部标识里的 POC 字样（`CS_LOG`、`app.log`、
缓存目录 `reader/rgba/` 等）。
