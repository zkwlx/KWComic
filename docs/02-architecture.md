# 02 架构设计



> **状态标注（2026-09-29）**：本文含 Tauri/React 时代的实现描述（IPC、`comic://` 协议、WebView、pnpm/vitest、Tauri 打包）。
> 这些**实现已整体退役**（见 [`docs/14`](./14-tauri-retirement.md)）；当前架构是 **Slint + Rust 单进程**，
> 依赖 `crates/*` 与 `apps/`（见根 `README.md` 与 `AGENTS.md` §6）。本批已替换技术选型/命令/流程等硬事实，
> 其余历史描述保留作追溯。

---

## 1. 技术选型与版本锁定

> 版本为调研时（2026-09-23）的稳定版。**实现时必须锁定小版本**（Cargo `=` 精确锁定或提交 `Cargo.lock`），升级需单独提交并跑性能基准。

### 1.1 应用框架

| 组件 | 版本 | 说明 |
|---|---|---|
| Slint | `1.18.1`（`compat-1-2`，只开 `renderer-skia`） | 桌面 UI 框架，编译进二进制（无 WebView/JS） |
| Rust | `1.95.0`（`rust-toolchain.toml` 固定） | edition 2024 |
| `rfd` | `0.15` | 原生文件/目录选择框（替代 Tauri dialog 插件） |
| `pdfium-render` + bblanchon 预编译 pdfium | `0.9.4` | PDF 按目标尺寸渲染（`comic-archive` 的 `PdfPageSource`，见 `docs/16`）；动态库路径由应用层查找后注入，动态库本身不进仓库 |

### 1.2 应用层依赖（Slint 栈）

| 插件 | 版本 | 用途 |
|---|---|---|
| `slint` | 1.18.1 | UI 框架（Skia 渲染后端；托盘 feature 已于 2026-10-04 随 LIB-35 移除） |
| `notify` | 8.2.0 | 库目录文件监听 + 1.5s 去抖（GAP-P2-5） |
| `tracing` + `tracing-subscriber` | 0.1 / 0.3 | 日志（应用自带级别，不走 `RUST_LOG`） |
| `rusqlite` + `sha1` | 0.40 / 0.10 | 阅读器磁盘交付缓存索引与键 |

### 1.3 Rust 核心依赖

| 领域 | crate | 版本 | 备注 |
|---|---|---|---|
| ZIP | `zip` | `8.6.0` | CBZ/EPUB/ZIP 读取与写回；`aes-crypto` 特性用于**解密** WinZip AES 加密包（2026-10-09，见 `04` 3.1）。该特性引入 `aes` / `hmac` / `pbkdf2` / `sha1 0.11` / `zeroize` / `constant_time_eq`（均 MIT 或 Apache-2.0；`constant_time_eq` 是三选一许可、含 Apache-2.0）与 `cmov` / `ctutils`（Apache-2.0 OR MIT），都是纯 Rust 密码学小库，编译期一次性成本，只在打开加密包时才走 |
| RAR | `unrar` | `0.5.8` | 见风险 R3 与 D9；加密包走 `Archive::with_password`（`04` 3.2） |
| 7Z | `sevenz-rust2` | `0.23.0` | 纯 Rust，无需外部二进制；默认特性自带 `aes256`，加密包走 `Archive::open_with_password`（`04` 3.3） |
| TAR | `tar` + `flate2` | `0.4.46` / `1.1.10` | CBT |
| SQLite | `rusqlite`（bundled） | `0.40.2` | 自带 SQLite，避免系统版本差异 |
| 图像解码/编码 | `image` | `0.25.10` | 开启 jpeg/png/webp/gif/bmp/avif 特性（纯 Rust 兜底路径） |
| macOS 原生编解码 | `imageio` | `0.12.0` | 安全封装的 ImageIO（内部 Swift bridge，本仓库不写 unsafe）：**有损 WebP 解码**与**标准质量 JPEG 编码**走它，实测快 1.8–2×（见 `04` 第 5 节） |
| 高质量缩放 | `fast_image_resize` | `6.1.0` | Lanczos3 |
| 文件监听 | `notify` | `8.2.0` | macOS 走 FSEvents |
| HTTP 客户端 | `reqwest` | `0.13.5` | Comic Vine 抓取 |
| 异步运行时 | — | — | 不用 tokio；Slint 单进程 + std 线程与 channel |
| CPU 并行 | `rayon` | `1.12.0` | 图像管线 |
| XML | `quick-xml` | `0.42.0` | ComicInfo.xml 读写 |
| 哈希 | `sha1` | `0.10.7` | 内容哈希（兼容 YACReader） |
| 哈希（新用途） | `blake3` | `1.8.7` | 缓存键等内部用途 |
| 类型导出 | `ts-rs` | `12.0.1` | Rust DTO → TS 类型 |
| Unicode 规范化 | `unicode-normalization` | `0.1.24` | 搜索的 NFC/NFD 规范等价比较（macOS 文件名是 NFD，输入法是 NFC；见 `05` LIB-10）。MIT/Apache-2.0，只在搜索编译期用 |
| 错误 | `thiserror` | `2.0.20` | 领域错误 |
| 日志 | `tracing` + `tracing-subscriber` | `0.1.44` | 结构化日志 |
| HTTP 服务 | `axum` + `tower-http` | `0.8.9` / `0.7.1` | P2 的 server/WebUI |
| 其它 | `serde` `serde_json` `parking_lot` `lru` `dirs` `walkdir` `nanoid` `trash` | 见锁文件 | — |

> ⚠️ **不要**引入 `libarchive` crate（`0.1.1`，2016 年后停止维护）。RAR 走 `unrar`，7z 走 `sevenz-rust2`，必要时才考虑 vendored libarchive（P2，见 `04` 第 3.7 节）。

### 1.5 基础设施类功能（INF-\*）的实现位置对照

| ID | 功能 | 本文档对应章节 |
|---|---|---|
| INF-01 | 工作区与双应用骨架、CI | 第 2 节（仓库结构）、`09` 第 4 节 |
| INF-02 | ~~IPC 命令层 + ts-rs 类型生成~~ **已退役**（2026-09-29，进程内直调） | — |
| INF-03 | ~~`comic://` 图像流服务~~ **已退役**（交付走渲染池像素路径） | — |
| INF-04 | 日志、错误协议、panic 兜底 | 第 4.4 节（错误协议）、第 10 节（安全） |
| INF-05 | 设置存储 | 第 3.2 节（状态管理）、`03` 第 7 节 |
| INF-06 | i18n 框架 | `07` 第 7 节 |
| INF-07 | 主题系统 | `07` 第 6 节 |
| INF-08 | 快捷键系统 | `07` 第 5 节 |
| INF-09 | 版本检查与更新 | `09` 第 5.3 节、（M6-3） |
| INF-10 | 无障碍 | `07` 第 8 节 |

### 1.4 前端依赖（Tauri / Web 时代，已退役）

> 整表随 Tauri 退役作废（见 `docs/14`），仅作历史对照。其中 PDF 一项已改为 **pdfium 自渲染**，
> 方案与任务见 `docs/16-pdf-support-plan.md`。

| 组件 | 版本 | 用途 |
|---|---|---|
| React | `19.3.0` | UI |
| TypeScript | `7.0.2` | 类型（若工具链不兼容则回退 5.x，见风险 R7） |
| TypeScript（实际采用） | `5.9.3` | **已按风险 R7 回退**：`typescript-eslint 8.x` 尚未支持 TS 7；等生态跟上再升级 |
| Vite | `8.3.0` | 构建 |
| Tailwind CSS | `4.3.3` | 样式 |
| Radix UI primitives | 最新 | 无障碍基础组件（shadcn 风格） |
| `zustand` | `5.0.15` | 应用状态 |
| ~~`pdfjs-dist`~~ | ~~`5.7.284`~~ | ~~PDF 渲染（M2-14）~~ **已退役**：Slint 版无 WebView，改用 pdfium（`docs/16`） |
| `@tanstack/react-virtual` | `3.14.13` | 网格/长列表虚拟化（书库网格与目录树 > 200 项时启用；阅读器连续滚动用同库的可变高度虚拟化） |
| ~~`pdfjs-dist`~~ | ~~`6.3.289`~~ | ~~PDF 渲染~~ **已退役**：见上 |
| `i18next` + `react-i18next` | 最新 | 国际化 |
| `vitest` + `@testing-library/react` | 最新 | 前端单元测试 |
| `i-slint-backend-testing` | 1.18.1 | Slint 集成用例（书库主链路 / 阅读器翻页，GAP-P3-1） |

---

## 2. 仓库结构

```
comic-suite/
├── Cargo.toml                 # Rust workspace
├── package.json               # pnpm workspace 根
├── pnpm-workspace.yaml
├── rust/
│   ├── crates/
│   │   ├── core/              # 领域类型、错误、配置结构、i18n key 常量
│   │   ├── archive/           # PageSource 实现：zip/rar/7z/tar/folder/epub
│   │   ├── imaging/           # 解码、缩放、编码、瓦片、双页合成、缓存
│   │   ├── metadata/          # ComicInfo.xml 解析/写回、Comic Vine 客户端
│   │   ├── library/           # SQLite schema、查询、扫描器、组织、备份修复
│   │   ├── readerstate/       # 独立模式状态库（无库时的进度/书签/滤镜）
│   │   ├── ui/                # Slint 组件 + 主题（仓库 crates/app/ui）
│   │   └── …                  # 桌面应用见仓库 apps/（原 Tauri 壳与 ipc/desktop 已退役）
│   │   └── platform/          # macOS 专有细节（词典、Finder 集成、路径）
│   └── apps/
│       ├── reader/            # 阅读器 Tauri 应用（src-tauri + tauri.conf.json）
│       ├── library/           # 书库 Tauri 应用
│       └── server/            # P2：axum server（复用 core/archive/library）
├── web/
│   ├── packages/
│   │   ├── ui/                # 共享设计系统组件
│   │   ├── ipc/               # 生成的 TS 类型 + typed client
│   │   ├── reader-app/        # 阅读器前端
│   │   ├── library-app/       # 书库前端
│   │   └── webui/             # P2：浏览器 UI（复用 reader-app 组件）
│   └── package.json
├── fixtures/                  # 测试用微型漫画（cbz/cbr/cb7/pdf/目录）
├── scripts/                   # gen-ipc.sh、make-fixtures.sh、bench.sh
└── docs/                      # 本目录
```

**职责边界与依赖规则（必须遵守）**

1. `core` 不依赖任何其他本项目 crate。
2. `archive` / `imaging` / `metadata` 只依赖 `core`。
3. `library` 依赖 `core` + `metadata` + `archive`（扫描时需要读页数与封面）。
4. `ipc` 依赖 `core`（+ 只读引用其他 crate 的公开 DTO）。
5. `apps/*` 依赖全部；**反向依赖一律禁止**。
6. 前端包依赖方向：`reader-app`/`library-app` → `ui` + `ipc`；`ui` 不依赖 `ipc`。
7. 禁止循环依赖；CI 用 `cargo tree` 与 `depcruise` 检查。

**已落地（M0 完成）**：`crates/{core,ipc,desktop}` 与 `apps/{reader,library}`、`web/packages/{ipc,ui,reader-app,library-app}` 均已建立。`crates/desktop` 承担两个应用共享的 Tauri 装配（协议注册、命令实现、应用状态），应用自身的 `src/lib.rs` 只保留 `#[tauri::command]` 薄封装。

> **待办（M6 安全项）**：两个应用的 `tauri.conf.json` 目前是 `security.csp = null`（开发期便利）。M6 必须收紧为白名单（至少 `img-src 'self' comic: asset: data: blob:`、`connect-src 'self' ipc: http://ipc.localhost`），并在打包后回归验证。

---

## 3. 运行时模型

### 3.1 进程与线程

每个 Tauri 应用是一个进程。进程内：

```
┌─ Tauri main thread ──────────── WebView (WKWebView) ─────────────┐
│  事件循环、窗口、菜单、原生对话框                                 │
├──────────────────────────────────────────────────────────────────┤
│  tokio runtime（Tauri 内置）                                      │
│   - IPC command handlers（async）                                 │
│   - 文件 IO、HTTP（Comic Vine）、notify 文件监听                   │
├──────────────────────────────────────────────────────────────────┤
│  CPU worker pool（rayon，线程数 = max(2, cores-1)）                │
│   - 解压 → 解码 → 缩放 → 编码 → 瓦片                              │
│   - 缩略图批处理、扫描期的元数据解析                               │
├──────────────────────────────────────────────────────────────────┤
│  DB writer thread（独占写连接）                                    │
│   - 单写者 actor：通过 mpsc 接收写请求，保证事务串行               │
│   - 另有若干只读连接（r2d2 池，尺寸 = 4）                          │
├──────────────────────────────────────────────────────────────────┤
│  Job queue（扫描、缩略图、组织文件等长任务）                        │
│   - 可暂停/取消；进度通过事件推给前端                              │
└──────────────────────────────────────────────────────────────────┘
```

**规则**

- 任何可能 > 16 ms 的 CPU 工作都**不得**在主线程或 IPC handler 内同步执行；一律提交给 worker pool 并 await 结果。
- 图像解码/缩放任务必须设置并发上限（默认 `cores-1`，可在设置中降为 1–2），避免与 WebView 渲染抢 CPU。
- 长任务（扫描、组织）必须有 `JobHandle { id, cancel(), progress_stream() }`；同一时间同类任务只允许一个（如两个扫描），冲突任务返回 `JobConflict` 错误。

### 3.2 状态管理

| 状态 | 存放位置 | 生命周期 |
|---|---|---|
| 应用设置 | `tauri-plugin-store` JSON（`app_config_dir/settings.json`） | 持久 |
| 每库设置 | 库数据库 `library_settings` 表 | 持久 |
| 库数据 | 库数据库 `.kwcomic/library.db` | 持久 |
| 独立阅读状态（无库） | `app_config_dir/reader-state.db` | 持久 |
| 缩略图/封面缓存 | `app_cache_dir/thumbnails/`（库内亦有一份，见 `03`） | 可重建 |
| 解码图像 LRU | 进程内存 | 进程内 |
| 前端 UI 状态 | zustand store | 会话 |

**前端禁止**保存任何"真相数据"（唯一例外是纯 UI 偏好，如列宽）。所有业务状态从 Rust 侧查询。

---

## 4. IPC 设计

### 4.1 命令分组与命名

命令名使用 `snake_case`，按前缀分组；每个命令只做一件事，禁止"万能命令"。

```
app_*        版本、平台信息、日志控制、打开外部链接
settings_*   读写应用设置
library_*    库管理：library_create / library_add / library_rename / library_remove
             library_info / library_list / library_open_in_reader
scan_*       scan_start / scan_cancel / scan_status / scan_resume
query_*      query_comics / query_folders / query_labels / query_reading_lists
             query_search / query_facets / query_continue_reading
comic_*      comic_update_metadata / comic_update_batch / comic_set_read / comic_set_rating
             comic_delete / comic_remove / comic_duplicates
cover_*      cover_set_custom / cover_clear / cover_export / cover_import
organize_*   organize_preview / organize_apply / organize_undo / organize_presets
maintenance_* maintenance_backup / maintenance_restore / maintenance_repair
             maintenance_rebuild / maintenance_lock_status
metadata_*   metadata_parse_comicinfo / metadata_write_comicinfo / metadata_comicvine_*
page_*       page_info / page_extract / page_save_image      （阅读器）
state_*      state_get_progress / state_set_progress / state_set_bookmark / state_filters
```

### 4.2 DTO 与类型生成

- 所有跨边界 DTO 定义在 `crates/ipc/src/dto/*.rs`，`#[derive(Serialize, Deserialize, TS)]`，用 `#[ts(export)]` 生成到 `web/packages/ipc/generated/`。
- 生成命令：`./scripts/gen-ipc.sh`（内部执行 `cargo test -p ipc export_bindings`）。CI 会运行一次并检查 git diff 为空，防止前后端类型漂移。
- 前端**只**通过 `web/packages/ipc/client.ts` 调用命令；禁止在组件里直接写 `invoke("...")` 字符串。
- 参数与返回值不允许使用 `any`/未知 JSON；分页结果统一为 `Page<T> { items, total, offset, limit }`。

### 4.3 事件（Rust → 前端）

统一事件名 `cs://<domain>/<action>`：

| 事件 | 负载 | 说明 |
|---|---|---|
| `cs://scan/progress` | `{ jobId, phase, done, total, currentPath, errors }` | 扫描进度，节流到 ≥ 100 ms 一次 |
| `cs://scan/finished` | `{ jobId, added, updated, removed, failed }` | 结束汇总 |
| `cs://library/changed` | `{ libraryId, kinds: ["comics","folders","covers"] }` | 触发前端重新查询 |
| `cs://job/progress` | 通用长任务进度 | 缩略图/组织/备份共用 |
| `cs://reader/open` | `{ path, page, comicId, libraryId }` | 跨应用打开（阅读器） |
| `cs://reader/progress` | `{ comicId, page, read }` | 阅读器回报（书库应用刷新） |

事件负载同样由 ts-rs 生成类型。

### 4.4 错误协议

> **Slint 版（2026-10-05）**：Tauri/IPC 退役后错误不再带 `message_key`——领域错误由
> `comic_core::error::AppError` 表示，`AppError::code()` 给出稳定的 `ErrorCode` 供分支；
> 用户文案由 UI 层用 `crate::tr!` 生成（`core::i18n` 的 `errors.*` key 表与
> `ErrorCode::message_key()` 已删除）。下面这段 IpcError 结构是 Tauri 期的历史描述，
> 保留作对照（见 `docs/14`）。

所有命令返回 `Result<T, IpcError>`，`IpcError` 结构：

```rust
// crates/core/src/error.rs（示意，实际以代码为准）
pub struct IpcError {
    pub code: ErrorCode,      // 枚举，前端据此做分支
    pub message_key: String,  // i18n key，前端翻译
    pub detail: Option<String>, // 技术细节，仅日志/复制诊断
    pub retryable: bool,
}
```

错误码至少覆盖：`NotFound`、`PermissionDenied`、`ArchiveCorrupt`、`ArchiveEncrypted`、`UnsupportedFormat`、`DatabaseBusy`、`DatabaseCorrupt`、`JobConflict`、`JobCancelled`、`OutOfMemory`、`NetworkError`、`InvalidInput`、`Internal`。

**规则**：命令内禁止 `unwrap()`/`expect()`（测试除外）；panic 由
`core::panic::install_panic_hook()` 兜底写日志（两个应用在 `init_logging()` 里安装一次）。

---

## 5. 自定义协议（图像交付通道）

WebView 通过 `<img src>` / `fetch` 直接读取，避免 base64 与 IPC 大负载。

### 5.1 URL 语法

协议名：阅读器注册 `comic://`，书库注册 `cover://`（两个应用各自注册，避免权限交叉）。

```
comic://page/<comicKey>/<page>?w=1600&h=2400&fit=contain&q=88&fmt=webp&v=<hash>
comic://tile/<comicKey>/<page>?x=2048&y=0&w=1024&h=1024&scale=1.0
comic://spread/<comicKey>/<left>/<right>?w=3200&h=2400&q=88
comic://thumb/<comicKey>?w=320&h=480
cover://thumb/<libraryId>/<comicId>?w=320&h=480
cover://full/<libraryId>/<comicId>?w=1200
```

`comicKey` 规则：

- 库内漫画：`l:<libraryUuid>:<comicId>:<contentHash>`
- 独立文件：`f:<sha1>:<size>`（即 `f:` + `docs/03` 第 2.4 节的内容哈希；兼容不带大小的 `f:<hash>`）

参数：

| 参数 | 含义 | 默认 |
|---|---|---|
| `w`/`h` | 目标像素尺寸（设备像素，前端应传 `cssPx * devicePixelRatio`，上限 8192） | 必填（`thumb` 除外） |
| `fit` | `contain` / `cover` / `width` / `height` | `contain` |
| `q` | 编码质量 1–100（PNG 忽略） | 88 |
| `fmt` | `auto` / `webp` / `jpeg` / `png` | `auto`（按内容与目标尺寸选，见 `04` 第 6 节） |
| `scale` | 瓦片渲染时相对原始像素的比例（1.0 = 原图） | 1.0 |
| `v` | 内容版本号（用于缓存失效，取 `lastTimeCoverSet`/文件 mtime） | 0 |
| `g` | 图像滤镜签名（亮度/对比度/伽马，格式 `b100c100g100`） | 无 |

### 5.2 行为约定

- 处理器是**异步**的（`register_asynchronous_uri_scheme_protocol`），但 WebKit 是在**主线程**上回调它的
  （wry 的 `startURLSchemeTask`），因此回调里只做 URL/请求头搬运，渲染提交给 2 个渲染工作线程
  （`protocol::RenderPool`）。**渲染绝不能在主线程做**：实测一页 2560×3560 的 WebP 冷交付
  550–690 ms，同步渲染会让全屏动画、输入、滚动全部停摆，且 WebKit 无法并发发起下一张图。
- 前端传的 `w`/`h` 是 `<img>` 的**实际显示框**（视口 − 24 px 留白）× dpr，不是整个视口：
  服务端 contain 适配后的交付像素与显示框 **1:1**，WebKit 直接贴图、不二次重采样。
  交付图比显示框大时（早期版本按视口传并向上量化到 256 px，大 9–12%）浏览器会用双线性缩放，
  网点与细线明显发虚；全屏下还会出现「半分辨率栅格、右键弹出菜单重绘后才清晰」的现象
  （2026-09-27 实测：旧管线全屏屏上边缘能量 18.0，交付数据 49.5，精确尺寸交付 70.1）。
  视口变化仍然防抖 120 ms（`VIEWPORT_DEBOUNCE_MS`），只在尺寸稳定后换目标像素。
- 成功返回 `200` + `Content-Type`；未知 key 返回 `404`；解码失败返回 `422` + 结构化错误体（前端 `<img onerror>` 显示占位图）。
- **缓存头**：响应带 `Cache-Control: private, max-age=31536000, immutable`（配合 `v` 参数），让 WKWebView 自行缓存；同时 Rust 侧维护 LRU 以加速再次命中。
- 请求去重：同一 URL 的并发请求合并为一个任务（`in-flight map`）。
- 并发闸门：同时进行的解码/缩放任务数 ≤ `decodeParallelism`（默认 `cores-1`，最少 2），超出的请求排队，避免滚动时风暴式解码。

### 5.3 为什么不让前端解码原图

`createImageBitmap` 能解码，但把 4000×6000 的位图塞进 WKWebView 会带来：内存不可控（GPU 纹理 + 解码缓冲）、无法做高质量 Lanczos 缩放、无法在缩放时复用解码结果。因此统一由 Rust 交付"恰好够用"的像素。

---

## 6. 跨应用通信

### 6.1 书库 → 阅读器

1. 书库应用定位阅读器可执行文件路径（同 bundle 属性 `CSReaderPath`，默认同目录，允许用户在设置里指定）。
2. 若阅读器已在运行且未开启"总是新实例"：通过 Unix socket 发送 `open` 命令。
3. 否则用 `Command::new(reader).args([...])` 启动（macOS 上使用 `open -a` 亦可，但直接 spawn 更容易拿到参数）。
4. 参数形式（稳定契约，写进 `10-agent-workflow.md`）：

```
comic-reader --library <libraryDbPath> --comic-id <id> [--page <n>] [--mode <single|double|continuous>]
comic-reader <path-to-comic> [--page <n>]
```

### 6.2 阅读器 → 书库

- 写回库数据库（`comic_info.current_page` / `read` / `has_been_opened` / `last_time_opened` / 书签 / 滤镜），并在事务提交后尝试通过 socket 广播 `progress` 事件。
- 书库应用收到事件后，只刷新受影响的行（避免整表重查）。
- 若书库应用未运行，阅读器仍能正常写库（SQLite WAL 支持跨进程）。

### 6.3 Socket 协议

路径：`~/Library/Application Support/KWComic/ipc-<app>.sock`（用户级，权限 0600）。

消息为 **单行 JSON**（NDJSON），每条一个命令，响应亦为单行 JSON：

```json
{"id":"1","cmd":"open","payload":{"path":"/x/y.cbz","page":12,"comicId":34,"libraryId":"uuid"}}
{"id":"1","ok":true,"result":null}
```

错误：`{"id":"1","ok":false,"error":{"code":"NotFound",...}}`。

超时 2 s；连接失败视为"对端未运行"，不阻塞用户操作。

---

## 7. 缓存体系

| 层级 | 内容 | 位置 | 失效策略 |
|---|---|---|---|
| L1 内存 | 解码后位图、缩放结果、瓦片 | 进程内 LRU（按字节计） | 预算淘汰 / 漫画关闭 |
| L2 磁盘（库） | 封面缩略图（默认 **512×768** JPEG q82，2026-10-03 由 320×480 提高：详情栏要清晰，并与详情解码目标一致） | `<库根>/.kwcomic/cache/thumbs/<hash[0:2]>/<hash>-<coverStamp>.jpg` | 按 `coverStamp`；库"清理缓存"命令 |
| L3 磁盘（应用） | 独立文件的缩略图与页面尺寸索引 | `app_cache_dir/reader/<contentHash>/` | LRU 上限 2 GB |
| 元数据缓存 | 页名/尺寸/宽页标记 | 库 DB `page_index` 表 | 内容哈希变化时失效 |

**内存预算（默认值，可在设置中调整）**

| 项 | 默认 | 上限 |
|---|---|---|
| 解码位图 LRU | 512 MB | 2 GB |
| 瓦片缓存 | 128 MB | 512 MB |
| 预取窗口 | 前后各 2 页（连续模式前后各 3 页） | — |
| 单页解码尺寸上限 | 12000×12000（超过则拒绝并报 `UnsupportedFormat`） | — |

预取策略：当前页稳定 120 ms 后触发；预取任务优先级低于当前页请求；翻页方向变化（连续 2 次反向）时取消旧预取队列。

---

## 8. 并发与任务队列

```rust
// crates/core/src/jobs.rs（接口示意）
pub trait Job {
    fn id(&self) -> JobId;
    fn run(&self, ctx: JobContext) -> Result<JobOutcome>;
}

pub struct JobContext {
    pub progress: Arc<dyn Fn(JobProgress) + Send + Sync>,
    pub cancel: CancellationToken,
}
```

- 队列并发度：扫描 1、缩略图 `min(4, cores/2)`、图像解码 `cores-1`、组织文件 1、备份 1。
- 取消语义：任务在**安全点**检查 `cancel`；扫描/组织的取消要保证已提交事务完整（见 `03` 第 8 节）。
- 背压：图像请求队列长度上限 64；超限时新请求立即返回 `429`-like 错误码 `JobConflict`（前端改用低分辨率占位）。

---

## 9. 数据一致性

1. **SQLite 配置**：`journal_mode=WAL`、`synchronous=NORMAL`、`foreign_keys=ON`、`busy_timeout=5000`、`temp_store=MEMORY`。
2. **单写者**：每个进程内只有一个写连接（DB writer thread）。跨进程（书库 + 阅读器）靠 WAL + busy_timeout 保证正确性；长事务禁止跨用户交互。
3. **磁盘操作与数据库的一致性**：文件移动/重命名/删除与 DB 更新构成"两步提交"。使用**组织日志（journal）**先写意图，再执行文件操作，再提交 DB；失败时按日志回滚（见 `05` 的 LIB-26/27 详细规格）。
4. **维护锁**：库根目录下的 `.kwcomic/maintenance.lock`（含 pid、时间、操作名）。扫描/备份/修复期间持锁；过期锁（> 2 h 且进程不存在）可提示解除。
5. **备份策略**：每次库升级前与每日首次打开时自动备份；保留最近 5 份；备份写入 `.kwcomic/backups/<timestamp>.db`。
6. **崩溃恢复**：启动时校验 `PRAGMA integrity_check`（快速子集 `quick_check`）；损坏则进恢复流程：尝试从最近备份恢复，损坏原件另存到 `.kwcomic/recovery/`。

---

## 10. 安全与隐私

- 无遥测、无上报、无广告；唯一网络访问是用户主动触发的 Comic Vine 抓取与（可关闭的）更新检查。
- Comic Vine API Key 存在 macOS Keychain（`security-framework` crate）；不写入明文配置文件。
- 自定义协议处理器**只**接受本进程注册过的 key（会话内存表），拒绝任意路径，防止 WebView 越权读盘。
- 所有外部命令（第三方阅读器、外部 7z 后备）使用参数数组形式 spawn，绝不拼 shell 字符串。
- 日志中不写入用户漫画路径之外的敏感信息；提供"复制诊断信息"按钮（脱敏 home 路径）。

---

## 11. 性能预算（硬性门槛）

| 指标 | 门槛 | 测量方法 |
|---|---|---|
| 阅读器冷启动到可交互 | ≤ 800 ms | `bench/startup`，release 构建，Apple Silicon |
| 打开 300 MB CBZ 到首屏 | ≤ 1.5 s | fixtures/large.cbz 基准脚本 |
| 冷翻页（需解压+解码 4000×6000 JPEG） | ≤ 400 ms | `cargo bench -p imaging` |
| 热翻页（命中缓存） | ≤ 100 ms | 同上 |
| 缩放瓦片请求 | ≤ 150 ms | 同上 |
| 连续滚动帧率 | ≥ 58 fps（3000 px 高页面，4 页可见） | WebView 内 `requestAnimationFrame` 采样上报 |
| 内存（打开 200 页 4K 漫画翻阅 2 分钟） | ≤ 1.5 GB 峰值，稳定 ≤ 1.2 GB | `footprint` / `vmmap` 采样 |
| 空闲 CPU（停在某页） | ≤ 1% | Activity Monitor 采样 60 s |
| 书库网格滚动（20,000 项） | 60 fps | E2E 性能脚本 |
| 扫描吞吐（仅元数据+哈希） | ≥ 50 文件/s | `fixtures` 生成 2,000 文件基准 |
| 缩略图生成吞吐 | ≥ 20 张/s（4 线程） | 同上 |
| 库启动到可交互（10,000 项） | ≤ 2 s | 基准脚本 |

任何 PR 若使某项指标劣化 > 15%，必须附基准对比数据并在 `08` 中登记例外。

---

## 12. 可测试性设计

- 所有"重活"都在 `crates/*` 中，可在没有 Tauri 的情况下用 `cargo test` / `cargo bench` 测试。
- 时钟通过 `core::clock::Clock` trait 注入（测试用固定时钟）；派生数据的写入统一走
  `core::fs::write_atomic`（先写 `.cs-tmp` 再 rename），测试用临时目录。
- 前端通过 `web/packages/ipc/client.ts` 这一唯一入口访问后端：浏览器测试用 mock client（`client.mock.ts`）驱动，无需启动 Tauri。
- 图像管线的正确性用**黄金样本 + 指标阈值**（PSNR/SSIM）断言，而非逐像素比较。
- 提供 `dev-harness` 模式：`VITE_IPC_MOCK=1 pnpm dev` 可在浏览器里跑完整 UI，用 `fixtures/` 数据。

---

## 13. 已知风险与缓解

| # | 风险 | 影响 | 缓解 |
|---|---|---|---|
| R1 | WKWebView 在超高分辨率下合成开销大 | 滚动掉帧 | 严格控制交付像素；瓦片化；连续模式使用 `content-visibility: auto` |
| R2 | 大量并发解码导致 CPU 抖动、风扇狂转 | 体验差 | 并发闸门 + 优先级 + 预取节流 |
| R3 | UnRAR 许可证不兼容 App Store | 上架受阻 | 保持 `archive` crate 抽象；需要时切 libarchive 后端（仅读） |
| R4 | 损坏/加密压缩包导致崩溃或长时间卡顿 | 可用性 | 超时（单页 10 s）+ 错误码 + 页面级降级 |
| R5 | 跨进程 SQLite 写冲突 | 数据丢失风险 | 单写者 + WAL + busy_timeout + 维护锁；冲突时重试并提示 |
| R6 | 大规模扫描时内存膨胀（封面解码） | OOM | 封面固定 512×768 上限、流式处理、批量大小限制 |
| R7 | TypeScript 7 / Vite 8 与部分工具链不兼容 | 构建失败 | 先验证再锁定；不兼容则回退 TS 5.x/Vite 7（仍满足需求） |
| R8 | 用户库位于 NAS/外接盘，路径不稳定 | 库失效 | 相对路径存储 + 卷标识记录 + 明确的"库不可用"流程 |
