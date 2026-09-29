# 11 Tauri → Slint 迁移方案（彻底移除 Tauri）


> **历史文档（2026-09-29 标注）**：迁移方案本身已执行完毕，Tauri/TS 资产已删除（见 [`docs/14`](./14-tauri-retirement.md)）；
> 本文保留作架构决策与迁移过程的追溯，文中「旧壳仍在/待删除」等描述均已过期。

> 本文档回答一个问题：**把 Tauri/WebView/React 这一层整体换成 Slint + Rust，需要做哪些事、开发哪些东西、按什么顺序做、怎么验收。**
> 开发平台 macOS，运行平台 Windows / macOS / Linux 三端。
>
> 阅读顺序建议：先看第 2 节盘点、第 3 节目标架构，再看第 4–5 节的里程碑与任务清单（真正动手的部分）。
> 相关文档：`02`（架构）、`04`（格式与图像）、`06`（阅读器功能）、`07`（UI/UX 与快捷键）、`09`（测试与发布）、`10`（代理工作流）、`12`（**原型与 Tauri 版的功能差距盘点与补齐路线**）、`13`（**原型开发环境搭建**）。

---

## 1. 背景、目标与非目标

### 1.1 为什么迁移

| 动机 | 现状证据 |
|---|---|
| 启动速度 | Tauri 空应用在 macOS 上首次窗口 1.5–2.4 s（外部基准，M1 虚拟机，仅量级参考）；本项目 2 万项库首屏 1255 ms（含约 1 s 扫描，口径见 10.4） |
| 渲染控制力 | 截图/帧率探针显示 WKWebView 冷滚动 56.1 fps；**注意：仓库里 WKWebView vs Chromium 的对比口径不一致，不能作为引擎速度结论，见 10.4** |
| Linux 不确定性 | WebKitGTK 在软件渲染/NVIDIA/Wayland 下有白屏、崩溃、异常慢启动等未解决上游问题 |
| 架构简化 | 现在一个功能要穿过 Rust → 自定义协议 → WebView → React 四层；单进程原型可去掉两层 |
| 依赖收敛 | 574 个 crate 中有 254 个只服务 Tauri/WebView 分支；另有 343 个 npm 包 |

### 1.2 目标

1. 两个桌面应用（阅读器、书库）改为**单进程 Slint 应用**，不含 WebView、不含 JS。
2. **核心 crate 一行不改**：`comic-core` / `comic-archive` / `comic-imaging` / `comic-library-core` / `comic-reader-core` 原样复用（含全部单测与基准）。
3. 功能与当前版本对齐（以 `docs/05`、`docs/06`、`docs/07` 的功能清单为准），不允许"迁移后少功能"。
4. 三端可编译、可打包、可分发：macOS（.app/.dmg）、Windows（NSIS/MSI）、Linux（AppImage/deb/rpm）。
5. 性能不低于当前基线，并在启动、缩放平移、大列表操作上明显更好（见第 10 节验收门槛）。
6. 桌面构建不再需要 Node.js；`cargo build` 即可产出可运行程序。

### 1.3 非目标（本方案明确不做，避免范围失控）

| 不做 | 原因 |
|---|---|
| 重写核心 crate / 数据库 schema / HTTP API | 它们是资产，不是负债；迁移只换"壳" |
| 移动端 App（Android/iOS） | 独立立项；服务器 API 保持不变即可支撑 |
| 浏览器 WebUI 重写（React → Leptos 等） | 与桌面迁移解耦；Node 工具链保留给 `web/packages/web-ui` 单独构建 |
| 无障碍专项（VoiceOver 逐项验收、200% 缩放） | 与 `docs/08` 的 M8-8 决定一致：不投入专项，但 Slint 的 `accessibility` feature 默认开启 |
| Finder QuickLook 扩展 | 与 `docs/08` 的 M8-7 决定一致：不做 |
| 自动更新完整实现 | 第一阶段只做"检查新版本 + 提示下载"；完整 updater 见 MIG-64 |

---

## 2. 现状盘点：迁移面到底有多大

### 2.1 可 100% 复用的资产（不动一行）

| crate | 职责 | 迁移动作 |
|---|---|---|
| `rust/crates/core` | 领域类型、错误、i18n key、设置、路径、日志、jobs、panic 兜底 | 无 |
| `rust/crates/archive` | zip / rar / 7z / tar / epub / folder / 外部后备 | 无 |
| `rust/crates/imaging` | 解码（含 macOS ImageIO 快路径）、缩放、滤镜、合成、瓦片、缓存 | 新增"输出像素"入口（见 3.3） |
| `rust/crates/library` | SQLite、扫描、查询、元数据、整理、维护、Comic Vine | 无 |
| `rust/crates/reader` | 会话、翻页队列、渲染编排、独立状态库、导出、问题面板 | 无 |
| `rust/crates/ipc` | DTO（ts-rs）+ HTTP 适配用类型 | 保留给 server/WebUI；桌面不再导出 TS |
| `rust/apps/server` | axum 服务器（M7 已完成） | 无 |
| `fixtures/`、`bench-results/`、criterion 基准 | 测试与性能资产 | 无 |

> 统计：`Cargo.lock` 574 个包中，核心闭包 233 个；只服务 Tauri/WebView 的 254 个包（含 65 个平台绑定）将被移除。

### 2.2 需要整体替换的 Tauri 能力

| 现在的能力 | 现在用什么 | 迁移后 | 备注 |
|---|---|---|---|
| 窗口 / 事件循环 | `tauri` + `tao` + `wry` | **Slint 内置**（winit 后端） | `apply_work_area` 逻辑保留，改用 Slint 的窗口 API |
| 原生菜单 | 未使用（工具栏在网页内） | **Slint `MenuBar`** | macOS/Windows 走原生（内部是 muda），Linux 为窗口内菜单栏 |
| 托盘图标 | `tauri` tray-icon（LIB-35） | **Slint `SystemTrayIcon`**（默认 feature，Linux 走 ksni） | 菜单项"继续阅读"逻辑保留 |
| 文件/文件夹对话框 | `tauri-plugin-dialog` | **`rfd`** | 同步/异步两种 API；Linux 走 XDG portal |
| 剪贴板 | 计划插件，未接入 | **`arboard`** | Slint 未公开剪贴板 API，标准控件内部自用 |
| 单实例 + 参数转发 | 计划插件，未接入 | **`single-instance`**（或自建 socket） | 阅读器"新实例"开关需要 |
| 打开外部程序 / 在访达显示 | `std::process::Command` | 不变 | 顺手修掉硬编码 `open`（见 MIG-53） |
| 图像交付 | `comic://` 自定义协议 + `<img>` | **Slint `Image` / 纹理** | 见 3.3，本方案最核心的改动 |
| IPC 命令（136 个） | `#[tauri::command]` + `invoke` | **Rust 直接函数调用 + Slint 回调/属性** | 见附录 A 的映射表 |
| 事件推送 | `tauri::Emitter` + `listen` | **Slint 属性/回调 + `invoke_from_event_loop`** | 语义一一对应 |
| 拖放 | `tauri` 拖放事件 | **Slint `DropArea`** | 阅读器"拖 zip 即读"必须保留 |
| 前端构建 | Vite + React + Tailwind | **`.slint` 编译进二进制**（`slint-build`） | 无 dev server、无 HMR |
| 类型同步 | ts-rs 导出 TS | **不需要**（桌面是同一进程） | `gen-ipc.sh` 仅服务 server/WebUI |
| 自动更新 | `tauri-plugin-updater`（计划） | **`self_update` / 自研** | 分阶段，见 MIG-64 |
| 文件关联 / 深链接 | `tauri.conf.json` bundle 配置 | **cargo-packager 配置 + 平台实现** | `.cbz/.cbr/.cb7/.pdf` |
| 权限白名单 | `capabilities/*.json` | **不需要** | 无 IPC 边界后这道防线自然消失 |

### 2.3 需要重写的 UI 规模

`web/packages/{ui,reader-app,library-app}` 共 **17,903 行** TS/TSX（含 5,081 行测试），其中约 **12,800 行是需要移植的 UI 代码**（`ipc` 与 `web-ui` 不计入，它们继续服务 server/WebUI）：

| 包 | 非测试行数（约） | 说明 |
|---|---|---|
| `reader-app` | 4,231 | 主视图、连续滚动、设置面板、导出、缩略图、问题面板、PDF 视图 |
| `library-app` | 7,886 | 网格、侧栏、目录树、信息面板、元数据编辑、整理/编号/重复/维护/ComicVine/统计对话框 |
| `ui` | 705 | AppShell、Toolbar、ToolbarMenu、ProgressBar、ShortcutEditor |

以及配套：`web/packages/ui/locales/{en,zh-CN}/*.json`（i18n 文案）、`styles.css` + CSS Modules（主题）、`reader-shortcuts.ts`（快捷键表）。

### 2.4 现有命令分布（迁移的"接口清单"）

| 来源 | 数量 | 性质 |
|---|---|---|
| `rust/apps/reader/src/lib.rs` | 29 | 29 个中有 20 个是 `comic-reader-core` 的薄封装 |
| `rust/apps/library/src/lib.rs` | 103 | 绝大多数是 `comic-library-core` 的薄封装 |
| `rust/crates/desktop/src/commands.rs` | 4 | app_info / ping / settings_get / settings_set |

**结论：命令数量看着吓人（136 个），但其中约 90% 是"一层函数调用 + 错误转换"，迁移时变成直接调用，工作量集中在 UI 侧和平台集成侧。**

---

## 3. 目标架构

### 3.1 目录结构

```
rust/
├── crates/
│   ├── core/            # 不变
│   ├── archive/         # 不变
│   ├── imaging/         # 新增 Deliverable::Pixels 输出入口
│   ├── library/         # 不变
│   ├── reader/          # 不变
│   ├── ipc/             # 保留（server/WebUI 用），桌面不依赖
│   ├── ui/              # ★ 新增：Slint 组件库（.slint + Rust 绑定 + 主题 + i18n）
│   ├── shell/           # ★ 新增：窗口/菜单/托盘/对话框/快捷键/单实例/更新
│   └── desktop/         # ✖ 退役：能力拆入 shell 与两个应用
└── apps/
    ├── reader/          # Slint 应用（main.rs + ui/*.slint + view model）
    ├── library/         # Slint 应用（同上）
    └── server/          # 不变
```

依赖规则（延续 `docs/02` 第 2 节）：

1. `core` 不依赖任何本项目 crate；
2. `archive` / `imaging` / `metadata` 只依赖 `core`；
3. `library` → `core` + `archive` + `imaging`；
4. `ui` 只依赖 `slint`（不含业务逻辑，可被两个应用共用）；
5. `shell` → `core` + `ui`；
6. `apps/*` → 所有；**反向依赖一律禁止**。

### 3.2 进程与线程模型

每个应用一个进程（与现在相同），内部：

```
┌─ Slint 事件循环线程（主线程）──────────────────────────┐
│  窗口、菜单、托盘、输入、动画、绘制（GPU）              │
│  规则：任何 > 16 ms 的工作不得在此线程执行              │
├─────────────────────────────────────────────────────────┤
│  std::thread + rayon CPU 池（渲染/扫描/缩略图/元数据）  │
│  产出通过 slint::invoke_from_event_loop 发布到 UI       │
├─────────────────────────────────────────────────────────┤
│  图像渲染线程池（默认 2 worker，沿用现状语义）          │
├─────────────────────────────────────────────────────────┤
│  DB 写线程（单写者 actor）+ 只读连接池（4）             │
├─────────────────────────────────────────────────────────┤
│  Job queue（扫描/缩略图/整理/导出）：可暂停、可取消、   │
│  进度通过属性或回调推送                                  │
├─────────────────────────────────────────────────────────┤
│  （可选）内置 HTTP 服务器：独立 tokio 线程              │
└─────────────────────────────────────────────────────────┘
```

不要做的事：

- **不要把 tokio 引入 UI 主线程**：Slint 有自己的事件循环与 `spawn_local`；网络/服务器用独立 tokio 线程，通过 channel 与 UI 通信。
- **不要在 Slint 回调里同步做重活**：沿用 `docs/02` 第 3 节现有规则（提交 job + 进度回调）。
- **不要每帧重建 Image**：纹理上传有一次成本，必须靠缓存命中。

### 3.3 图像交付路径（本方案最关键的变化）

**现在：**

```
PageService → 解码 → 缩放 → 编码 JPEG/PNG → comic:// → <img> → WKWebView 解码 → 合成
```

**迁移后：**

```
PageService → 解码 → 缩放/滤镜 → SharedPixelBuffer(RGBA) → slint::Image → 渲染器上传纹理 → 绘制
```

设计要点：

1. `comic-desktop::page_service` 的 `RenderedImage { bytes, content_type }` 扩展为：

   ```rust
   pub enum Deliverable {
       /// 给导出 / HTTP / 剪贴板用的编码字节（保留现有编码路径）
       Encoded { bytes: Vec<u8>, content_type: &'static str },
       /// 给桌面显示用的像素（新增，跳过编码）
       Pixels { buffer: SharedPixelBuffer<Rgba8Pixel>, /* … */ },
   }
   ```

2. 页面缓存（内存 LRU / 解码位图 LRU / 磁盘交付缓存）**三层全部保留**，只是"交付图"这一层的元素从 `Vec<u8>`（JPEG 字节）变为 `slint::Image` 句柄；磁盘缓存仍然存编码字节（跨进程复用，供 WebUI/导出复用）。

3. 瓦片（tile）与长图（webtoon）继续走现有切片逻辑，只是每个瓦片变成一个 `Image` 而不是一个绝对定位的 `<img>`。

4. `passthrough` 模式语义调整：原来是"原样把字节交给 WebView 解码"，现在是"我们解码后直接给纹理"。对超大图（例如 12000×18000）必须强制走 tile，避免一次性分配巨量 RGBA。

5. 渲染线程的规则不变：worker 渲完 → `invoke_from_event_loop` → 在 UI 线程把 `Image` 写入 model/property。

### 3.4 状态与数据流

| 现在 | 迁移后 |
|---|---|
| zustand store + 每次 `invoke` 拉数据 | Rust 侧 model 持有状态；Slint 用 `VecModel<T>` / `Property<T>` 展示 |
| 列表分页由前端切片 | 前端只请求可视窗口（`visible-range` 回调 → Rust 侧从 SQLite 取窗口行） |
| 设置改动 `settings_set` 命令 | `shell::Settings` + Slint 双向绑定；改动即时保存 |
| 扫描进度靠事件推送 | job 持有 `Property<f32>`，Rust 侧更新，UI 自动重绘 |

分页窗口建议：网格一次取 `visible + 2 屏`；20,000 项库禁止一次性 `VecModel` 灌满（内存与首屏都受不了），改为"滑动窗口 model + 占位"。

### 3.5 渲染后端策略（决定"流畅度"是否有收益）

Slint 默认后端是 **femtovg（OpenGL）**，`renderer-skia` 为可选；三者可同时编入、运行时选择，也可以用 feature 裁剪。

| 平台 | 推荐 | 原因 | 风险 |
|---|---|---|---|
| macOS | **Skia + Metal** | OpenGL 在 macOS 已废弃；Skia 走 CAMetalLayer | `skia-safe` 需要预编译二进制（首次下载几十 MB） |
| Windows | **Skia + D3D12**，femtovg/WGL 兜底 | 与 macOS 一致，减少一个变量 | 老显卡驱动 |
| Linux | 默认 femtovg/GL；Vulkan 或软件渲染作可选 | 覆盖面最广；Wayland/X11 都走 dlopen | 软件渲染环境（VM/CI）需回退到 `renderer-software` |

落地方式：`Cargo.toml` 中显式声明 `slint/renderer-skia` 与 `slint/renderer-femtovg`，并在运行时按平台/设置选择；同时保留"低性能模式"设置项（现有 `lowPerformanceMode` 语义）。

### 3.6 PDF 方案（最容易低估的一块）

现在 PDF 走 pdf.js（WebView 内），迁移后必须换：

| 方案 | 许可 | 分发 | 结论 |
|---|---|---|---|
| **pdfium-render（推荐）** | BSD-3（内含第三方组件许可，需过一次清单） | 需要自带 `pdfium` 动态库（三平台预编译二进制） | 体验最接近现在，可控 |
| Poppler | GPL-2/3 | 系统库或自带 | 许可与分发复杂，排除 |
| MuPDF | AGPL / 商业 | 自带 | AGPL 不适合，排除 |
| 系统原生（PDFKit/Edge 内核） | 平台各异 | 无 | 三端行为不一致，排除 |

落地要点：动态库随包分发（macOS 放 `Contents/Frameworks`、Windows 与 exe 同目录、Linux 加 rpath），并在 CI 中校验版本与签名；渲染放独立线程，崩溃时降级为"提示用外部程序打开"。

### 3.7 i18n 与主题

**i18n**：保留现有 JSON 文案（`web/packages/ui/locales`）作为唯一来源，Rust 侧做一层 `Translator`：

- `.slint` 里用 `@tr("..." )` 或 `Property<string>`（由 Rust 注入）两种方式二选一：**推荐字符串走 `@tr` + `init_translations!`（gettext）**，动态内容走 model；
- Rust 侧错误继续沿用 `comic-core` 的 i18n key（`errors.*`），由 UI 层翻译；
- `scripts/check-i18n.sh` 的扫描目录从 `web/packages/*/src` 扩展到 `rust/crates/ui/**/*.slint`。

**主题**：`docs/07` 的 token（颜色/圆角/间距）落到一个 Slint `global Theme`：`Theme.dark`、`Theme.accent`、`Theme.radius` 等；自定义主题 JSON 解析保留在 Rust 侧，解析后写主题属性。CSS Modules 与 Tailwind 全部废弃。

### 3.8 快捷键、IME、无障碍

- 快捷键：`docs/07` 第 5 节的"权威表"原样迁移，落到 `shell::shortcuts`（动作 id → 键位），由 Slint 的 `KeyBinding`/`Keys` 处理；用户覆盖仍存在 `settings.shortcuts`。
- IME（中文输入法）：**这是必须优先验证的点**（搜索框、元数据编辑、重命名）。验证项：候选窗位置、预编辑态显示、全角/半角、粘贴。失败则有备用方案（关键输入控件自绘 + 手动转发 IME 事件），但要先测。
- 无障碍：开启 `slint/accessibility`（AccessKit），给关键元素加 `accessible-role` / `accessible-label`；范围与 M8-8 决定一致（不专项验收，但随手标注）。

### 3.9 测试体系

| 层级 | 现在 | 迁移后 |
|---|---|---|
| Rust 单测 | `cargo test --workspace` | **不变** |
| 基准 | `cargo bench`（imaging / query / scan） | **不变**，另加 UI 帧时间探针 |
| 前端单测 | vitest + Testing Library（约 5,081 行） | **Slint testing backend**：独立 crate `i-slint-backend-testing`（内部 crate，必须 `=1.18.x` 精确锁版本，官方标注为 preliminary API，不保证 semver），提供 `init_integration_test_with_mock_time()`、元素查询（`search_api` / `ElementHandle`）、鼠标键盘注入与 mock 时间 |
| E2E | WebdriverIO（计划） | 三平台冒烟脚本：启动 → 打开 fixture → 翻页 → 断言截图/日志 |
| 视觉回归 | 无 | Slint 截图对比（同一 fixture 同一尺寸，阈值内通过） |
| IPC 契约 | ts-rs diff | 桌面不再需要；server/WebUI 保留 |

### 3.10 打包、签名与分发

| 平台 | 产物 | 工具 |
|---|---|---|
| macOS | `.app` + `.dmg`（universal：arm64 + x86_64） | `cargo-packager` + `codesign` + `notarytool` |
| Windows | NSIS `.exe`（首推）+ MSI（可选） | `cargo-packager` |
| Linux | AppImage（首推）+ deb/rpm；Flatpak（可选） | `cargo-packager` |

签名：

- macOS：Developer ID + 公证（需要完整 Xcode 与账号，沿用 `docs/09` 第 5 节流程）；
- Windows：Authenticode（可选，先不做也能发布，但会有 SmartScreen 提示）；
- Linux：无签名，提供 SHA256 与可选 GPG。

文件关联：`.cbz/.cbr/.cb7/.cbt/.pdf` 在打包配置里声明；macOS 走 `Info.plist` 的 `CFBundleDocumentTypes`，Windows 走注册表（packager 生成），Linux 走 `.desktop` 的 `MimeType`。

### 3.11 许可合规（必须写进发布清单）

Slint 采用三选一许可：GPLv3 / **Royalty-free** / 商业。选择 Royalty-free 的**义务**是二者之一：

1. 在顶层菜单可达的 About 对话框里放 `AboutSlint` 组件；或
2. 在应用下载页展示 "Made with Slint" 徽章。

本项目是开源仓库（MIT/Apache 代码），但若将来发布闭源版本，需重新评估。**迁移任务 MIG-71 负责落地并写入发布检查表。**

---

## 4. 迁移策略与里程碑

### 4.1 总体策略

1. **新壳并行开发，旧壳不动**：Tauri 版本保持可运行、可发布，直到 M6 才删除；期间所有核心 crate 的改动两边共享、两边测试。
2. **阅读器优先**：阅读器 UI 小（3,800 行）、性能收益最大、且是"超高清漫画"主战场；书库 UI 大（6,000 行）放后面。
3. **先打通一条垂直切片**：打开 CBZ → 显示第一页 → 翻页 → 关闭。这条切片验证了窗口、渲染后端、图像交付、线程模型、打包五件事，之后才是横向铺功能。
4. **每个里程碑都必须能打包三端**：不允许"最后统一处理平台差异"。

### 4.2 里程碑总览

| 里程碑 | 内容 | 预估（人周） | 退出标准 |
|---|---|---|---|
| **M0** 准备 | 依赖选型确认、渲染后端 spike、PDF/IME 预研 | 1–2 | 三个 spike 有结论，Cargo 依赖清单冻结 |
| **M1** 骨架 + 阅读器垂直切片 | 窗口/菜单/图像交付/翻页/打包 | 3–4 | 三端能打开 CBZ 并翻页，冷启动 ≤ 500 ms |
| **M2** 阅读器功能对齐 | 单双页/连续/条漫/缩放/滤镜/书签/导出/问题面板/PDF | 6–8 | `docs/06` 功能清单全绿 |
| **M3** 书库功能对齐 | 网格/侧栏/信息面板/元数据/整理/维护/ComicVine/统计 | 8–10 | `docs/05` 功能清单全绿 |
| **M4** 平台集成 | 托盘/单实例/文件关联/快捷键/深链接/更新检查 | 2–3 | 三端系统级行为与现状一致 |
| **M5** 打包与性能验收 | 三端产物、签名、CI 矩阵、性能对比报告 | 2–3 | 第 10 节验收门槛全部达成 |
| **M6** 切换与退役 | 删除 Tauri 层与 npm 依赖、文档更新 | 1 | `cargo tree` 无 tauri；仓库无 Node 依赖（桌面） |

合计：里程碑净估算 **23–31 人周**，加上 10–20% 缓冲约 **30–42 人周**（明细见第 7 节）。
对应排期：两人全职约 4–5 个月，三人约 3 个月；单人约 7–10 个月，建议分两阶段（先只交付阅读器，书库继续用 Tauri 版）。不确定度主要来自 M3 与 M4 的平台细节。

### 4.3 并行与依赖

```
M0 ──► M1 ──► M2 ──┐
              └────► M3 ──► M4 ──► M5 ──► M6
                        ▲
              (M2/M3 在 M1 完成后可并行，前提是 crates/ui 的基础控件先落地)
```

---

## 5. 详细任务清单

> 编号规则：`MIG-<模块><序号>`。每项都应能在 PR 里独立交付。

### 5.1 M0：准备与预研（1–2 人周）

| ID | 任务 | 产出 | 验收 |
|---|---|---|---|
| MIG-01 | 锁定 Slint 版本（`1.18.x`）与 feature 组合 | `Cargo.toml` 注释 + `docs/02` 更新 | `cargo tree -p slint` 无意外 feature |
| MIG-02 | 渲染后端 spike：Skia(Metal) vs femtovg 在三端的帧时间/内存/启动对比 | `bench-results/slint-backend-*.json` | 结论写入 3.5 节 |
| MIG-03 | IME spike：中文输入法在 Slint `TextInput`/`LineEdit` 的候选窗、预编辑态 | 录屏 + 结论 | 能用或给出替代方案 |
| MIG-04 | 图像交付 spike：`SharedPixelBuffer` → 纹理上传耗时与内存曲线（1600×2400 / 4000×6000 / 800×25000） | 微基准 | 上传 < 10 ms/页（1600×2400） |
| MIG-05 | PDF 方案 spike：pdfium-render 三端加载与渲染 | 最小 demo | 三端均能渲染 30 页样本 |
| MIG-06 | Slint 许可与归属方案确认（AboutSlint / 徽章） | 决策记录 | 写入第 3.11 节 |

### 5.2 M1：骨架与阅读器垂直切片（3–4 人周）

| ID | 任务 | 关键点 | 验收 |
|---|---|---|---|
| MIG-10 | 新建 `crates/shell`：应用启动、窗口创建、`apply_work_area` 等价逻辑 | 用 Slint `Window` API；保留三端差异分支 | 三端窗口尺寸/位置正确 |
| MIG-11 | 新建 `crates/ui`：Theme global、AppShell、Toolbar、ProgressBar、图标 | 从 `web/packages/ui` 移植 | 组件在三个平台渲染一致 |
| MIG-12 | 设置层：`shell::Settings`（读写现有 JSON、校验规则） | 复用 `comic-core::settings` | 与旧版同一份 `settings.json` 可互读 |
| MIG-13 | 日志与崩溃兜底：`tracing` 落盘 + panic hook | 复用 `comic-core::{logging,panic}` | 三端日志路径正确 |
| MIG-14 | `crates/imaging` 增加 `Deliverable::Pixels` 输出 | 不改现有编码路径 | 单测 + 微基准 |
| MIG-15 | `crates/shell::page_service`：会话、渲染池、三层缓存改造为 `slint::Image` | 保留磁盘缓存键格式 | 缓存命中仍是 0–1 ms |
| MIG-16 | 阅读器最小闭环：打开 CBZ → 首页 → 翻页 → 关闭 | `DropArea` 拖入 | 三端可跑 |
| MIG-17 | 构建脚本与三端打包验证：`cargo run` + `cargo-packager` | 新增 `scripts/build-slint.sh` | 三端产物可启动 |
| MIG-18 | 性能探针：冷启动到首帧、翻页耗时、帧时间 | `--features perf-probe` | 数据写入 `bench-results/` |

### 5.3 M2：阅读器功能对齐（6–8 人周）

| ID | 任务 | 对应现有功能 | 验收 |
|---|---|---|---|
| MIG-20 | 单页/双页/左右方向/封面单独显示 | READ-01.. | 16 组方向×模式组合有单测 |
| MIG-21 | 连续滚动（普通）与条漫（webtoon）模式 | READ-28 | 800×25000 fixture 可流畅滚动 |
| MIG-22 | 缩放（捏合/快捷键/滑杆）、平移、双击、放大镜 | READ-1x | 放大到 5× 不掉帧 |
| MIG-23 | 瓦片渲染与预取（可视区 + 1 圈） | tile 细节 | 内存不超预算 |
| MIG-24 | 图像滤镜（亮度/对比度/伽马/旋转）与缓存键 | read-19 | 与旧版像素一致（SSIM ≥ 0.99） |
| MIG-25 | 缩略图流（stripe / overlapped 两个预设） | READ-13 | 两个预设视觉一致 |
| MIG-26 | 书签、进度、阅读状态持久化（独立模式状态库） | readerstate | 与旧版数据库兼容 |
| MIG-27 | 页导出（PDF/图片/格式选项、冲突处理、取消） | READ-3x | 导出结果与旧版一致 |
| MIG-28 | 问题面板（损坏页、跳过、部分读取） | READ-2x | 损坏 fixture 覆盖 |
| MIG-29 | PDF 阅读（pdfium）：页码、跳转、缩放 | M2-14 | 三端样本一致 |
| MIG-30 | 设置面板、快捷键编辑器、i18n 切换 | INF-06/08 | 设置项与 `docs/03` 第 7 节一致 |
| MIG-31 | 阅读器入口：CLI 参数、拖放、从书库拉起 | 单实例/参数转发 | 双击封面可打开对应页 |

### 5.4 M3：书库功能对齐（8–10 人周）

| ID | 任务 | 说明 | 验收 |
|---|---|---|---|
| MIG-40 | 网格 + 滑动窗口 model + 封面懒加载 | 20,000 项 fixture | 首屏 ≤ 1.5 s，滚动 ≥ 58 fps |
| MIG-41 | 侧栏（分类/标签/清单/文件夹）+ 目录树 | | 展开 ≤ 50 ms |
| MIG-42 | 信息面板（Inspector）、封面背景、统计 | LIB-37 | 视觉与行为一致 |
| MIG-43 | 搜索栏 + 语法帮助 + 结果计数 | 40+ 语法用例 | 全部用例通过 |
| MIG-44 | 元数据编辑器（单条/批量/写回/导出/删除） | LIB-2x | 与旧版写出的 ComicInfo.xml 字节等价 |
| MIG-45 | 库管理：创建/打开/注册表/重命名/迁移/修复/诊断 | | 损坏库 fixture 覆盖 |
| MIG-46 | 扫描与导入：导入路径、扫描、暂停、取消、增量 | | 10k fixture 扫描时间不劣化 |
| MIG-47 | 整理（预览/应用/撤销）、编号（预览/应用/撤销） | | 中断恢复用例通过 |
| MIG-48 | 重复检测（忽略/删除/导出）、删除（废纸篓/批量/清理缺失） | | 真实文件系统用例通过 |
| MIG-49 | 维护（备份/恢复/修复/重建） | | 备份可恢复 |
| MIG-50 | Comic Vine（搜索/期号/应用） | | Mock 传输单测 |
| MIG-51 | ~~YDB 导入导出~~ **取消**（2026-09-29 决定不做，见 `docs/05` LIB-31） | | — |
| MIG-52 | 阅读列表/标签/收藏/评分/进度同步 | | 与阅读器联动 |
| MIG-53 | 外部集成：在文件管理器显示、第三方阅读器、用阅读器打开 | 顺手修掉硬编码 `open` / PATH / curl | 三端可用 |

### 5.5 M4：平台集成（2–3 人周）

| ID | 任务 | 备注 |
|---|---|---|
| MIG-60 | 原生菜单（Slint `MenuBar`）：文件/编辑/视图/帮助 + AboutSlint | macOS/Windows 原生；Linux 窗口内 |
| MIG-61 | 托盘图标与菜单（继续阅读 5 项、暂停扫描、退出） | Linux 无托盘宿主时降级 |
| MIG-62 | 单实例与参数转发（阅读器"新实例"开关） | `single-instance` |
| MIG-63 | 文件关联与"打开方式"（cbz/cbr/cb7/cbt/pdf） | 三端打包配置 |
| MIG-64 | 版本检查与更新提示（第一阶段只提示下载） | `self_update` 或自研；完整更新放后续 |
| MIG-65 | 系统主题跟随（深/浅色）、最小系统版本声明 | macOS 13+ / Win10+ / Ubuntu 22.04+ |
| MIG-66 | 高 DPI 与多显示器（缩放因子、窗口跨屏） | 手工清单 |
| MIG-67 | 剪贴板（复制路径/搜索语句）、外部 URL 打开 | `arboard` + Slint `open_url` |
| MIG-68 | 权限与安全：CSP 概念消失后的替代（无 IPC 边界，改为最小权限原则） | 文档化 |

### 5.6 M5：打包、CI 与性能验收（2–3 人周）

| ID | 任务 | 备注 |
|---|---|---|
| MIG-70 | 三端 CI 矩阵：fmt/clippy/test/bench + 打包产物 | macOS arm64/x86_64、Windows、Ubuntu 22.04 |
| MIG-71 | Slint 许可合规落地（AboutSlint 或徽章） | 发布检查表 |
| MIG-72 | 签名与公证：macOS notarytool、Windows Authenticode（可选） | 沿用 `docs/09` |
| MIG-73 | 安装包冒烟测试脚本（三端） | 安装 → 启动 → 打开样本 → 卸载 |
| MIG-74 | 性能对比报告：迁移前 vs 迁移后 | 写入 `bench-results/` 与第 10 节 |
| MIG-75 | 用户数据兼容验证：设置、库、阅读状态原地升级 | 用真实库副本 |
| MIG-76 | Slint 集成测试框架：testing backend 接入 + 关键路径用例（打开/翻页/搜索/整理） | 锁 `i-slint-backend-testing` 到与 Slint 相同的补丁版本 |
| MIG-77 | 按 10.4 的协议重测**迁移前**基线（冷启动 / 冷页 / 连翻 / 滚动 / 缩放），并作废 `ui-perf.json` 中口径不一致的对比结论 | 单独立项，在 M1 开始前完成，作为 M5 对比的基准 |

### 5.7 M6：切换与退役（1 人周）

| ID | 任务 |
|---|---|
| MIG-80 | 删除 `crates/desktop` 的 Tauri 部分；`apps/*/tauri.conf.json`、`capabilities/`、`build.rs`(tauri-build) 移除 |
| MIG-81 | 移除 `@tauri-apps/cli`、`@tauri-apps/api`、`@tauri-apps/plugin-dialog` 依赖；桌面构建不再需要 Node |
| MIG-82 | `scripts/` 重写：`dev-*.sh` → `cargo run`；`build-apps.sh` → `build-slint.sh`；`gen-ipc.sh` 降级为"仅 WebUI/server" |
| MIG-83 | CI 删除 Tauri 构建 job；`web` job 改为可选（仅 WebUI 需要时触发） |
| MIG-84 | 文档更新：`02`（架构）、`04`（交付模式）、`07`（组件清单）、`09`（发布）、`dev-setup.md` |
| MIG-85 | 归档旧实现（保留一个 `legacy-tauri` 分支或 tag） |

---

## 6. 风险登记

| # | 风险 | 概率 | 影响 | 缓解 | 触发回退的信号 |
|---|---|---|---|---|---|
| R1 | CJK 文本渲染质量/性能不如 WebKit | 中 | 中 | M0 先测；大列表用视口窗口 + 文本缓存 | 2 万项网格滚动 < 50 fps |
| R2 | 中文输入法体验退化 | 中 | 高 | MIG-03 优先验证；必要时关键输入控件自绘 | 搜索/重命名不可用 |
| R3 | 渲染后端在某平台异常（软渲染/驱动） | 中 | 中 | 三后端可切换 + 软件渲染兜底 + 启动自检 | 白屏/崩溃 |
| R4 | PDF 动态库分发与签名问题 | 中 | 中 | 三端 CI 校验；崩溃隔离到独立线程/进程 | 公证失败/加载失败 |
| R5 | Slint API 变动导致返工 | 中 | 低 | 锁小版本 + `compat-1-18` feature；升级单独 PR；测试用 `i-slint-backend-testing` 同步锁版本 | 升级后编译失败面积大 |
| R6 | 无障碍能力下降 | 高 | 低 | 与 M8-8 决定一致：不专项；标注关键元素 | 用户投诉 |
| R7 | 失去浏览器 DevTools，排障变慢 | 高 | 中 | 元素树 dump、截图回归、性能探针、日志分级 | 定位 UI bug 时间显著变长 |
| R8 | 工期超预算（尤其 M3/M4） | 中 | 高 | 里程碑可裁剪（先发布阅读器）；Tauri 版保留 | M3 超期 30% |
| R9 | 自动更新缺失影响分发 | 中 | 中 | 第一阶段只做提示；Sparkle/自研后续 | 用户版本碎片严重 |
| R10 | 许可合规遗漏 | 低 | 高 | MIG-71 进发布检查表 | 法务/上架被拒 |

---

## 7. 工作量估算明细

| 模块 | 人周 | 说明 |
|---|---|---|
| 基础设施（shell/ui/设置/日志/打包骨架） | 4–5 | M1 的大部分 |
| 图像交付与缓存改造 | 2–3 | 最核心的技术改动 |
| 阅读器 UI | 6–8 | 4,231 行移植 + 手势 + 性能调优 |
| 书库 UI | 8–10 | 7,886 行移植 + 网格虚拟化 + 对话框 |
| PDF | 1–2 | pdfium 集成与分发 |
| 平台集成 | 2–3 | 菜单/托盘/单实例/文件关联/更新 |
| 打包与 CI | 2–3 | 三端产物 + 签名 + 冒烟 |
| 测试与文档 | 2–3 | Slint 集成测试 + 截图回归 |
| 缓冲（10–20%） | 3–5 | 平台差异与未知 |
| **合计** | **30–42 人周** | 与 4.2 的里程碑估算一致（含缓冲） |

人力配置建议：

- **最优 2 人**：一人基础设施 + 图像 + 阅读器，一人书库 + 平台集成；打包/CI 共担。
- **单人**：按 M1→M2→M5（先发布阅读器）分段交付，书库继续用 Tauri 版，等阅读器验证后再迁移。

---

## 8. 迁移期间的兼容性约束

1. **数据目录不变**：`~/Library/Application Support/ComicSuite`（macOS）、`%APPDATA%`（Windows）、`~/.local/share`（Linux，按 `dirs` 规则）。
2. **设置文件格式不变**：`settings.json` 字段名与语义不动（`docs/03` 第 7 节）。
3. **库数据库不变**：`.comiclibrarian/library.db` schema 与迁移脚本不动；两个应用可交替运行（Tauri 版 / Slint 版读同一个库）。
4. **HTTP API 不变**：server 与 WebUI 不受影响。
5. **磁盘缓存可共用**：交付缓存键格式保持（含内容哈希），但 Slint 版交付的是编码字节，仍然可被 WebUI/导出复用；像素缓存是进程内的，不落盘。

---

## 9. 每阶段的可回退点

| 阶段 | 回退动作 |
|---|---|
| M1 之后 | 删除 `crates/ui`/`shell` 与 Slint 依赖，仓库回到纯 Tauri |
| M2 之后 | 阅读器可"双轨"发布：旧版继续发，新版标记 beta |
| M3 中途 | 书库继续用 Tauri 版发布，只发 Slint 阅读器（两个应用本就是独立进程） |
| M5 之后 | 打包失败可临时回退 Tauri 产物发布（保留 tag 与 CI 配置） |

**关键：两个应用相互独立，"只迁移阅读器"始终是一个合法终点。**

---

## 10. 验收标准（DoD）

### 10.1 功能对齐

- `docs/05`（书库）与 `docs/06`（阅读器）功能清单逐项勾选，无"降级实现"；
- `docs/07` 第 5 节快捷键全表可用；
- 三端各完成一次手工清单：安装、首次启动、建库、扫描、阅读、整理、导出、托盘、退出。

### 10.2 性能门槛（同一台 macOS 机器，迁移前 vs 迁移后）

| 指标 | 现状 | 目标 |
|---|---|---|
| 阅读器冷启动到首帧 | ~1.5–2.5 s | **≤ 400 ms** |
| 书库冷启动到可交互（2 万项） | 首屏 1255 ms（WKWebView，含约 1 s 扫描；口径不一致，见 10.4） | **≤ 800 ms** |
| 4K 页冷开（4000×6000 → 1600×2400，墙钟） | ~165 ms | **≤ 120 ms** |
| 连续翻阅 p99 帧时间 | 56 fps（冷滚动） | **≥ 58 fps / p99 ≤ 18 ms** |
| 缩放平移（放大 3×）帧时间 | 未测 | **≥ 58 fps** |
| 2 万项网格滚动 | 56 fps（冷） | **≥ 58 fps** |
| 内存（空载，不含缓存） | 含 WebView 进程 | **≤ 120 MB** |
| 缓存预算行为 | 768 MB | 不变，可配置 |

### 10.3 工程门槛

- `cargo tree` 中不再出现 `tauri` / `wry` / `tao` / `webkit2gtk`；
- 桌面构建与运行**不需要 Node.js**；
- 三端 CI 全绿（fmt / clippy / test / bench / 打包 / 冒烟）；
- 核心 crate 单测与基准无回归（> 15% 劣化需在 `docs/08` 登记例外）。

### 10.4 测量协议与现有数据的可信度（必须先读）

`bench-results/ui-perf.json` 里的 "webkit vs chromium" 两组数字**口径不一致，不能用来比较 WebView 引擎速度**，更不能用来推算 Slint 的收益。三条硬伤（均可在仓库中复现）：

1. **数据源不同**：WKWebView 跑的是真应用（真 SQLite 库 + 20,000 条扫描，文件自己注明"扫描标记 missing 约占 1 秒"）；Chromium 跑的是浏览器里的同一前端，用 `VITE_IPC_MOCK=1` 的 mock 后端（`web/packages/ipc/src/mock.ts` 在内存里同步返回数组，不查库、不扫描、不走 IPC）。
2. **冷热不同**：WKWebView 是冷启动的 `.app`（含 WebKit 框架初始化 + WebContent 子进程 spawn + JS 解析 + React 挂载）；Chromium 是已经开着的浏览器标签页，这些成本早已付过。
3. **负载不同**：mock 卡片 `hasCover: false`，没有封面请求与解码；目录树展开在真应用里要经过 SQLite 查询 → IPC 序列化（2 万行 DTO）→ JS 解析，在 mock 里只是一次内存数组读取。

因此那组数字里"232 ms vs 22 ms"更可能测的是**后端数据路径**的差异，而不是 Blink 与 WebKit 的渲染差异。同表中唯一口径接近的指标是滚动帧率（56.1 vs 60.3 fps，差约 7%），它反而说明两者在稳态渲染上处于同一水平。

**重测基线时统一按下面的协议执行（MIG-77）：**

| 项目 | 要求 |
|---|---|
| 数据 | 同一份真实库（20,000 条，含封面文件），禁止 mock；或两边都用 mock，且必须一致 |
| 冷启动 | 从进程 `exec` 计到"首帧上屏"（不是从点击图标计），三端各 10 次取中位数与 p95 |
| 前端基线 | 浏览器对照必须**冷启动浏览器**或用全新 profile，且使用同一后端（建议直接对 `apps/server` 的 HTTP API） |
| 翻页 | 同一本书同一页：冷开（首次）、缓存命中、连翻 20 页的 p50/p99 |
| 滚动/缩放 | 同一 fixture、同一窗口尺寸：滚动帧时间 p95、放大 3× 后平移的帧时间 p95 |
| 记录 | 机器型号/系统版本/屏幕刷新率/是否接电源/是否开启低电量模式，一并写入 `bench-results/*.json` |

---

## 11. 立刻可以开始的三件事

1. **MIG-02/03/04 三个 spike 并行**（1 周内出结论）：渲染后端、中文输入法、纹理上传性能——它们决定后面所有设计。
2. **MIG-14/15**：让 `PageService` 能产出像素、并让一个最小 Slint 窗口把它画出来（不等 UI 库完成）。
3. **冻结新功能**：迁移期间 `docs/05`/`06` 的功能清单不再新增条目，避免边搬边加。

---

## 附录 A：命令迁移映射（136 个）

### A.1 共享（4）

| 命令 | 迁移后 |
|---|---|
| `app_info` | `shell::AppInfo` → 属性 |
| `ping` | 删除（同进程无意义） |
| `settings_get` / `settings_set` | `shell::Settings` 双向绑定 |
| `frontend_log` | 删除（改为 `tracing` 直接调用） |

### A.2 阅读器（29）

| 分组 | 命令 | 迁移后 |
|---|---|---|
| 会话 | `open_comic`、`reader_close`、`reader_recent`、`reader_cli_path`、`reader_take_pending_path` | `ReaderApp::open/close` 方法 + 回调 |
| 导航 | `reader_open_adjacent`、`reader_page_info`、`reader_queue_info` | `Session` 直接调用 |
| 状态 | `reader_state`、`reader_set_progress`、`reader_set_bookmark`、`reader_set_layout`、`reader_set_filters`、`reader_set_rotation` | model 属性 + 持久化任务 |
| 缓存 | `reader_memory_info`、`reader_clear_cache`、`reader_page_cache_stats`、`reader_clear_page_cache`、`reader_set_page_cache_mb` | `shell::PageCache` 统计属性 |
| 导出 | `reader_export_pages`、`reader_export_cancel`、`reader_export_conflicts` | Job + 进度属性 |
| 问题 | `reader_problems`、`reader_skip_problem` | model + 方法 |
| 其它 | `settings_get/set`、`app_info`、`ping`、`frontend_log` | 见 A.1 |

### A.3 书库（103，按模块分组）

| 模块 | 命令（节选全部） |
|---|---|
| 基础 | `app_info`、`ping`、`settings_get/set`、`frontend_log`、`library_cli_path`、`library_stats` |
| 库管理 | `library_create`、`library_open`、`library_info`、`library_registry`、`registry_rename`、`registry_remove`、`registry_relocate` |
| 目录 | `library_create_folder`、`library_rename_folder`、`library_delete_folder`、`library_folders`、`library_reveal_folder` |
| 扫描/导入 | `library_import_paths`、`library_scan_start`、`library_scan_cancel`、`library_scan`、`library_rescan_comic`、`library_scan_paused`、`library_set_scan_paused` |
| 查询 | `library_comics`、`library_search`、`library_search_fields`、`library_search_count`、`library_view_counts`、`library_navigation_state`、`library_set_navigation_state`、`library_sort_preference`、`library_set_sort_preference`、`library_continue_reading` |
| 分类 | `library_labels`、`create_label`、`delete_label`、`set_label`、`rename_label`、`set_label_color`、`reading_lists`、`create_list`、`delete_list`、`set_list`、`rename_list`、`reorder_list`、`set_favorite` |
| 阅读状态 | `library_set_progress`、`set_read`、`set_rating`、`sync_reader_state` |
| 元数据 | `comic_metadata`、`update_metadata`、`update_metadata_batch`、`writeback_metadata`、`export_metadata`、`delete_metadata`、`comic_taxonomy`、`export_ydb`、`ydb_preview`、`ydb_import` |
| 封面 | `export_covers`、`set_cover_page`、`set_custom_cover`、`reset_cover`、`cache_stats`、`clear_cache` |
| 整理 | `organize_preview`、`organize_folder_preview`、`organize_folder_apply`、`organize_apply`、`organize_undo`、`organize_unfinished` |
| 编号 | `assign_numbers_preview/apply/undo/last` |
| 重复 | `duplicates`、`duplicates_ignore`、`duplicates_delete`、`duplicates_export` |
| 维护 | `maintenance_backup(s)`、`delete_backup`、`restore`、`repair`、`rebuild`、`diagnose`、`repair_path`、`restore_path` |
| 删除 | `delete_many`、`remove_comic`、`purge_missing`、`missing_count` |
| 外部 | `reveal_in_finder`、`check_third_party`、`open_third_party`、`open_in_reader`、`comicvine_*` |

迁移方式统一为三种之一：
1. **直接调用**：UI 事件 → `LibraryStore` 方法 → 更新 model（大多数查询/设置类）；
2. **Job + 进度**：扫描、整理、导出、维护（长任务）；
3. **对话框 + 回调**：文件选择、确认、批量操作（`rfd` + Slint `Dialog`）。

## 附录 B：React 组件 → Slint 组件映射

| 现在（React） | 迁移后（Slint） | 备注 |
|---|---|---|
| `AppShell` / `Toolbar` / `ToolbarMenu` | `ui/AppShell.slint`、`ui/Toolbar.slint` | 共用 |
| `ComicGrid` | `library/ComicGrid.slint`（滑动窗口 model） | 虚拟化 |
| `Sidebar` / `FolderTree` | `library/Sidebar.slint`、`library/FolderTree.slint` | 目录树用递归组件 |
| `Inspector` | `library/Inspector.slint` | |
| `MetadataEditor` | `library/MetadataEditor.slint` | 表单较复杂，优先做 |
| 各 Dialog（Organize/Assign/Duplicates/Maintenance/ComicVine/Stats/SearchHelp/Damaged） | `library/dialogs/*.slint` | 统一 `Dialog` 基类 |
| `ReaderApp` 主视图 | `reader/ReaderView.slint` | 单页/双页/缩放 |
| `ContinuousView` | `reader/ContinuousView.slint` | 虚拟化 + 预取 |
| `ThumbnailStrip` | `reader/ThumbnailStrip.slint` | |
| `SettingsPanel` | `reader/SettingsPanel.slint` | |
| `ExportPagesDialog` | `reader/ExportDialog.slint` | |
| `ProblemsPanel` | `reader/ProblemsPanel.slint` | |
| `PdfView` | `reader/PdfView.slint` + pdfium | 见 3.6 |
| `Magnifier` | `reader/Magnifier.slint` | |
| `ShortcutEditor` | `ui/ShortcutEditor.slint` | |
| `ProgressBar` | `ui/ProgressBar.slint` | |
| zustand store | Rust model（`VecModel`/`Property`） | 见 3.4 |

## 附录 C：新的开发命令（迁移后）

```bash
# 开发（无需 Node）
cargo run -p comic-reader -- fixtures/small.cbz
cargo run -p comic-library

# 质量门禁
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo bench -p comic-imaging

# 打包（三端）
cargo packager --release --formats dmg,app
cargo packager --release --formats nsis
cargo packager --release --formats appimage,deb,rpm

# PDF/资源校验
./scripts/check-pdfium.sh      # 新增：校验动态库存在、版本、签名
./scripts/smoke-macos.sh       # 新增：安装 → 启动 → 打开 fixture → 退出
```

## 附录 D：与现有文档的差异清单（迁移后需要改的地方）

| 文档 | 需要改的内容 |
|---|---|
| `02-architecture.md` | 技术选型表（删除 Tauri 系列）、运行时模型（Slint 事件循环）、IPC 设计章节替换为"进程内调用 + Slint 模型" |
| `04-formats-and-imaging.md` | 第 6 节"交付给 WebView 的四种模式"改为"交付给渲染器的三种模式（整页/瓦片/合成）"；删除 base64/协议相关描述 |
| `07-ui-ux-and-shortcuts.md` | 第 4 节组件清单（改为 `.slint` 组件）、主题 token 落地方式、i18n 机制 |
| `09-testing-and-release.md` | E2E 工具（WebdriverIO → Slint testing backend + 冒烟脚本）、打包流程、签名 |
| `dev-setup.md` | 环境要求（去掉 Node/pnpm 的必要性、加 pdfium）、常用命令 |
| `.github/workflows/ci.yml` | 三端矩阵 + 打包 + 冒烟；web job 改为可选 |
