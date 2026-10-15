# KWComic

**漫画书库 + 阅读器：在 macOS 上管理并阅读你的漫画收藏。** 原生桌面应用（Rust + Slint，无 WebView、无 JS）。

[![CI](https://github.com/zkwlx/KWComic/actions/workflows/ci.yml/badge.svg)](https://github.com/zkwlx/KWComic/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/zkwlx/KWComic?label=release)](https://github.com/zkwlx/KWComic/releases)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](./LICENSE-MIT)
[![Platform](https://img.shields.io/badge/platform-macOS%2013%2B-lightgrey)](#下载)

![书库网格视图](website/assets/library-grid.png)
![目录管理右键菜单](website/assets/library-folder-menu.png)

## 下载

- **macOS 13+（Apple Silicon / M 系列）** → [下载最新 DMG](https://github.com/zkwlx/KWComic/releases/latest)
  （也见[官网](https://zkwlx.github.io/KWComic/)的下载区）
- **首次打开被 macOS 拦下**：当前版本尚未签名与公证，这是预期行为——右键 App →「打开」，
  或到 系统设置 → 隐私与安全性 →「仍要打开」。签名与公证已列入计划（见 [`docs/09`](./docs/09-testing-and-release.md) §5.2）。
- 一个 DMG 里打包两个应用：**KWComic**（书库）与 **KWComicReader**（阅读器）；从书库打开漫画会自动交给阅读器。

## 功能亮点

- **书库**：虚拟化网格 / 列表两种视图，多级目录树（含子目录漫画数与递归大小），2 万部不卡；
  信息面板、搜索语法（47 字段）、统计、重复文件管理。
- **阅读器**：单页 / 双页 / 平铺 / 连续滚动；宽页自动拆分、翻页过渡、缩放平移、滤镜旋转、放大镜、缩略图、书签。
- **格式**：CBZ / CBR / CB7 / CBT / ZIP / RAR / 7Z / PDF / 固定版式 EPUB / 图片目录；加密压缩包支持密码。
- **元数据**：ComicInfo.xml 读写、Comic Vine 抓取、批量编辑、重命名与整理（预览 + 撤销）、按顺序编号。
- **整理**：标签、阅读列表（CBL / CSV 导入导出）、智能列表、收藏与已读、跨应用阅读进度与统计。
- **原生**：Rust + Slint（Skia 渲染），无 WebView、无 JS 运行时；深色 / 浅色 / 自定义主题，中英双语界面。

## 性能（实测）

性能在这里是设计约束，不是口号——每次交互的工作量有上限、重活都在后台线程，
数字实测并随仓库提交（`bench-results/`）。

- **无 WebView、无 JS 运行时**：Slint + Skia（macOS 走 Metal）直接渲染，界面编译进二进制。
- **像素路径交付**：解码 → 滤镜/旋转 → 缩放 → `SharedPixelBuffer` → `slint::Image`，显示链路不做 JPEG/PNG 编解码往返。
- **UI 线程只写模型、建图片句柄**：解码 / 缩放 / 查询 / 扫描全在后台线程，回投带过期判定（迟到结果永不覆盖当前显示）。
- **三层缓存**（内存 / 解码位图 / 磁盘交付）有键、有上限、有淘汰；键包含影响输出的全部参数
  （内容哈希、页码、目标尺寸、滤镜、旋转、质量）。
- **切片与像素预算**：长页按横带交付（可见区 ± 一屏）、双页按区域合成、放大镜只算镜片覆盖的区域
  （4K 页单次交付 ≈ 整页的 1/79）；单页 / 双页有单边与总像素上限。
- **默认虚拟化**：网格 / 目录树 / 阅读器瓦片只实例化可见行，两万部漫画的库是设计规模。

实测（Apple M4 Pro，完整记录在 [`bench-results/`](./bench-results/)）：

| 指标 | 结果 | 来源 |
|---|---|---|
| 4K 页（4000×6000）渲染到 1600×2400 | **78.6 ms** | criterion |
| 放大镜区域切片交付（4K 页局部） | **0.73 ms**（整页路径 59.2 ms） | criterion |
| 滚动 / 翻页 / 缩放的单次事件成本（UI 线程 p95） | **≤ 0.5 ms** | release 真机探针 |
| 1 万部库：全部列表 / 中日文全文搜索 / 目录范围 | 11.1 / 11.0 / 0.47 ms | criterion |
| 冷启动到可交互（书库，演示库 28 部）/ 阅读器首帧 | 188 ms / 323 ms（中位数） | 真机探针 |

复现：`./scripts/bench.sh`（criterion）与 `./scripts/perf.sh`（真机探针）；
门槛与测量协议见 [`docs/11`](./docs/11-slint-migration-plan.md) §10.2–10.4。

![阅读器双页](website/assets/reader-double.png)
![阅读器平铺](website/assets/reader-tile.png)

**官网（中英双语）**：https://zkwlx.github.io/KWComic/

## English

KWComic is a native comic library & reader for macOS, built with Rust + Slint (Skia) — no WebView, no JS.
Manage large local collections, read CBZ / CBR / CB7 / CBT / PDF / EPUB, and keep reading progress
in sync across both apps. Download the latest DMG from
[GitHub Releases](https://github.com/zkwlx/KWComic/releases/latest); website:
[https://zkwlx.github.io/KWComic/](https://zkwlx.github.io/KWComic/). The UI ships in English and Chinese.

Performance is an engineering constraint, not a slogan: bounded work per event, heavy lifting on
background threads, pixel-path delivery and bounded caches — with measured numbers checked into
[`bench-results/`](./bench-results/).

---

## 开发文档（中文）

> 两个桌面应用（**书库**与**阅读器**）用 Slint 1.18 + **Skia** 渲染，编译进单个二进制（无 WebView、无 JS）；
> 业务逻辑复用 `crates/*` 的 Rust 核心（`comic-library-core` / `comic-reader-core` / `archive` / `imaging` / `core`）。
>
> **怎么跑**：`./scripts/setup-toolchain.sh`（装仓库自带工具链）→ `./scripts/run.sh`（空状态启动）或
> `./scripts/run.sh fixtures/demo/comics`（用演示库启动）。门禁：`./scripts/run.sh fmt -- --check`、
> `./scripts/run.sh clippy --workspace --all-targets -- -D warnings`、`./scripts/run.sh test --workspace`。
>
> **目录导览**：`crates/*` 共享核心；`crates/app` 桌面应用共享实现（`src/library`、`src/reader`、`ui/*.slint`、`tests/`）；
> `apps/{library,reader}` 两个进程入口（bin `comic-library` / `comic-reader`）；
> `scripts/` 开发与打包脚本；`fixtures/` 测试夹具与演示库；`docs/` 规格与过程文档；
> `website/` 官网（GitHub Pages 部署）；`bench-results/` 基准记录；
> `assets/` 应用图标与[演示封面素材](./assets/demo-covers/README.md)（截图 / 演示库共用）。
>
> **功能对照与补齐路线见 [`docs/12-slint-gap-analysis.md`](./docs/12-slint-gap-analysis.md)；换机器继续开发见
> [`docs/13-slint-dev-setup.md`](./docs/13-slint-dev-setup.md)；旧 Tauri/TS 资产退役记录见
> [`docs/14-tauri-retirement.md`](./docs/14-tauri-retirement.md)。**

## 许可证

本项目采用 **MIT OR Apache-2.0** 双许可（见 [`LICENSE-MIT`](./LICENSE-MIT) 与 [`LICENSE-APACHE`](./LICENSE-APACHE)）——
你可以任选其一使用。界面框架 [Slint](https://slint.dev) 以
[Slint Royalty-free License](https://slint.dev/pricing) 使用，关于对话框内保留其归属组件。

---

## 1. 结论（先给结论）

| 结论 | 依据 |
|---|---|
| **两个应用都可行** | 书库：建库 → 扫描 → 网格 → 详情 → 评分/收藏/已读 → 搜索 → 目录过滤；阅读器：单页/双页/连续、缩放平移、滤镜旋转、书签、缩略图、最近列表、进度回写书库，全部实测跑通 |
| **Skia 后端可用** | `slint` 只编入 `renderer-skia`（没有 femtovg、没有软件渲染器），启动时 `BackendSelector` 强制 `winit + skia`，选不到就直接启动失败 |
| **核心代码零改动** | 只 `use` 了 `comic-core` / `comic-archive` / `comic-imaging` / `comic-library-core` / `comic-reader-core`；核心 crate 未为界面开洞 |
| **依赖可整体删除** | 工具链与 crates 缓存都在仓库根的 `.toolchain/`，构建产物只有一份 `target/`，演示库在 `fixtures/demo/comics/`（gitignore）；三个目录整体删掉即可回到"只有源码"的状态 |

---

## 2. 快速开始

```bash
./scripts/setup-toolchain.sh                # 只装到 ./.toolchain（不碰 ~/.cargo、~/.rustup、不改 PATH）

./scripts/run.sh                            # 书库（空状态，从界面里选库）
./scripts/run.sh fixtures/demo/comics                # 书库 + 演示库（首次会建库并首扫，约 1 秒）
./scripts/run.sh fixtures/demo/comics --light        # 浅色主题启动（默认深色）
./scripts/run.sh fixtures/demo/comics --windowed     # 不铺满工作区（固定 1440×900，调布局用）

./scripts/run.sh reader "fixtures/demo/comics/光年之外/光年之外 001.cbz"     # 阅读器
./scripts/run.sh reader <路径> --page 5 --mode double               # 起始页 + 模式（single/double/continuous）

# 开发循环（推荐）：一次编好两个 bin + 两个 dev .app，再启动对应应用
./scripts/dev-app.sh fixtures/demo/comics                          # 目录 → 书库
./scripts/dev-app.sh "fixtures/demo/comics/光年之外/光年之外 001.cbz" --mode tile   # 文件 → 阅读器
# dev .app 自带应用图标（assets/app-icon-<app>.png → target/dev-icons/），Dock 里与正式包一致

python3 demo/make-demo-library.py   # 重新生成演示库（8 个系列 / 28 部 / 带 ComicInfo.xml）
./scripts/bundle.sh                         # 打包成两个 .app，可双击启动
./scripts/package.sh                        # 发布打包：带图标与文件关联的 .app + 校验过的 DMG（dist/，不进 git）
open target/KWComic.app --args /绝对路径/漫画库
open target/KWComicReader.app  --args /绝对路径/漫画.cbz
```

其他命令（都走本地工具链）：`./scripts/run.sh build`、`./scripts/run.sh clippy --all-targets`、`./scripts/run.sh fmt -- --check`。

**开发循环与构建速度**（实测见 `docs/13` §5.1）：验证功能一律用 debug——改代码先 `./scripts/run.sh check`，
跑真机用 `./scripts/dev-app.sh reader <漫画>`（一次编好**两个** bin，各包成独立 bundle id 的临时 .app，
并带上 `assets/app-icon-<app>.png` 生成的图标；应用名可以省略，按第一个参数推断：文件 → 阅读器、
目录 → 书库，`SKIP_BUILD=1` 可跳过构建、`NO_LAUNCH=1` 只生成不启动），
单测用 `./scripts/run.sh test -p comic-suite-desktop --lib`（约 6 秒）；`test --workspace` 留给提交前，
release 打包只在要分发/试用时跑，想快点看效果可以 `./scripts/package.sh --fast`。

有用的环境变量：

| 变量 | 作用 |
|---|---|
| `CS_LOG` | 日志级别（默认 `debug`），日志同时写到 stderr 与 `target/app.log` |
| `CS_THEME=light` | 等价于 `--light`：启动即浅色 |
| `SLINT_BACKEND` | `run.sh` 已设为 `winit-skia`；代码里还会再显式 `renderer_name("skia")` |
| `CS_READER_BIN` | 指定书库「打开阅读器」要拉起的可执行文件 |

> 有意不读 `RUST_LOG`：开发机上的全局 `RUST_LOG=warn` 会把应用的调试日志全过滤掉（踩过）。

---

## 3. 依赖都装在哪 / 怎么回退

| 内容 | 位置 | 体积量级 |
|---|---|---|
| Rust 工具链（1.95.0，minimal） | `.toolchain/rustup` | ~1 GB |
| cargo registry / 源码缓存 | `.toolchain/cargo` | ~0.5 GB |
| Skia 预编译静态库（首次构建自动下载） | `target/debug/build/skia-bindings-*/out/skia/libskia.a` | ~14 MB ×2 |
| 构建产物 + 两个 `.app` | `target/` | ~5 GB（debug） |
| 演示漫画库 | `fixtures/demo/comics/`（含 `.kwcomic/`） | ~5 MB |

回退：删掉整个 `apps/`。主仓库只多了这一个未跟踪目录（`git status` 可验证）。

数据目录沿用主仓库约定（`~/Library/Application Support/KWComic`）：两个 Slint 应用
**共用同一份库注册表、库文件与阅读状态库**（`docs/11` 第 8 节）。演示库会被登记进
`libraries.json`，删掉 `fixtures/demo/comics` 后从注册表移除即可。

---

## 4. 书库应用（bin `comic-library`，包 `comic-suite-desktop`）

对照 `docs/05` 与 `docs/11` 的 M3（`MIG-40`–`MIG-53`）子集：

| 区域 | 已实现 |
|---|---|
| 库生命周期 | 打开已有库、新建库（选目录→建库→自动首扫）、启动恢复最近库、命令行传目录、绝对路径规范化；工具栏「库 ▾」多库切换（当前库打勾）+ 库管理对话框（重命名 / 重新定位 / 移除）+ 每库排序偏好持久化 |
| 扫描 | 复用 `scan_library`：增量、进度回调（100ms 节流）、取消、封面生成、missing 标记 |
| 网格 | `ListView` 行级虚拟化 + 封面懒加载（4 线程解码）+ 进度条/收藏/已读/缺失角标 + 选中态；**多选**（⌘/⇧ 点击或工具栏「多选」模式 + 勾选框）、**批量条**（全选/清空/已读/收藏/批量编辑）、**右键菜单**（打开/编辑信息/已读/收藏/访达/加入选择）、**悬停信息卡**（页数/体积/进度/评分） |
| 侧栏 | 默认列表（全部/收藏/未读/在读/高评分/最近添加，带计数）+ 标签 + 阅读列表（选中后按列表顺序显示）+ **目录树**：`ListView` 虚拟化（上万行只建可视行）、层级参考线、↑↓←→ 键盘游标（自动滚入视口）、展开状态随库持久化、双击展开、新建子目录自动展开祖先链；标题条是**可点击面包屑**（`全部目录 / … / 当前目录` + 「N 部 · M 个子目录」） |
| 搜索 | 复用 core 的搜索语法（47 个字段），输入 220ms 防抖 |
| 排序 | 12 个排序键 + 升降序 |
| 信息面板 | 封面、进度、五星评分、收藏/已读、`ComicInfo.xml` 全字段、简介、打开阅读器、在访达中显示 |
| 与阅读器联动 | 监听阅读器的进度通知 socket，收到后 `sync_from_reader_state` 同步进库并刷新界面 |
| 文件监听 | `notify` 递归监听库根 + 1.5s 去抖 → 自动增量扫描（忽略 `.kwcomic/`，不会自触发）；拖进来的漫画 2s 内进网格 |
| 窗口 | 启动铺满显示器工作区（`--windowed` 关）：**创建窗口时就带最大化属性**（无 macOS Zoom 动画；show 之后再最大化会看到窗口/内容从「preferred 尺寸」放大） |
| 设置 | 「设置」对话框：主题（跟随系统/浅色/深色，**启动时生效**）写入共用的 `library/settings.json`，并显示设置文件路径 |
| 元数据编辑 | 「编辑信息」对话框（信息面板按钮或 **⌘E**）：20 个字段，保存时**只写改过的字段** + 乐观锁；「保存并写回 ComicInfo」（zip 原地/侧车，模式取设置）、「导出 XML…」、「清空元数据」（二次确认，进度/评分/标签保留）。信息面板的元数据也改为**读库内字段**（原来读文件，编辑后不一致） |
| 标签与阅读列表 | 工具栏「🏷 标签」管理对话框：标签新建/改名/改色（8 色调色板）/删除，阅读列表新建/改名/删除；卡片右键动态列出标签与列表的勾选项（✓ 切换归属），计数与侧栏同步；侧栏「阅读列表」分区筛选（按 `ordering` 排列）+ 列表视图里卡片 `◀/▶` 调整顺序（旧版用拖拽，写同一份 ordering） |
| 统计 | 工具栏「📊 统计」：总量/页数/体积、阅读状态、库目录 + 数据库/封面缓存体积、评分/出版社/年代分布条形图、最近 30 天阅读量（`MM-DD`）、最大 10 部、采样标注；「更新库 / 打开库目录 / 刷新」 |
| 整理与编号 | 右键「重命名文件…」「整理到文件夹…」：模板（`{field}` / `{number:000}` / `<可选段>`）+ 六类状态预览 + 应用 + 撤销本次 + 未完成批次提示；右键「按当前顺序分配期号…」：起始/步长/只处理未编号项 + 冲突预览 + 应用 + 撤销本次 / 撤销上一次 |
| 重复与删除 | 工具栏「⧉ 重复」：按内容哈希分组、保留项/待删勾选、删除副本（废纸篓）、忽略/取消忽略、导出 CSV、清理缺失记录；右键或批量条「删除…」→ 移入废纸篓 / 仅移除记录（二次确认） |
| 维护 | 「库管理 → 维护…」：立即备份 + 备份列表（恢复 / 删除）+ 快速/深度检查 + 重建索引 + 体检当前库/任意库目录 + 修复库目录 |
| 封面操作 | 信息面板「封面」一节 + 卡片右键菜单：设为封面页…（填页码，core 递增 `cover_stamp`）、自定义封面…、重置封面、导出封面…（多选时导出整个集合）、清理封面缓存；改完失效内存封面并重取，面板显示「缓存：N 个文件 · X」 |
| 快捷键 | 裸键：`Return` 打开选中漫画、`Esc` 关对话框/清空搜索（搜索框里也生效）；⌘/⌥ 组合走 macOS 原生菜单：`⌘F` 搜索、`⌘R` 更新库、`⌘D` 收藏、`⌘⇧U` 已读、`⌥⌘S` 侧栏、`⌥⌘I` 信息面板、`⌘,` 设置 |
| 其他 | 状态条、扫描进度+取消、轻提示、深/浅主题、AX 无障碍、About 里的 `AboutSlint`（许可义务位） |

## 5. 阅读器（`comic-reader`）

对照 `docs/06` 的 P0/P1 子集：

| 区域 | 已实现 |
|---|---|
| 打开 | 命令行（`<路径> [--page N] [--mode ...]`）、`⌘O` 文件对话框、**拖放文件/图片目录**（Slint `DropArea`）、空状态里的「最近打开」列表 |
| 模式 | 单页 / 双页（封面单独成页、左到右/右到左）/ 连续滚动 / **平铺总览**（READ-29：一屏两条带、每格 1:1 设备像素交付；单击高亮、双击进单页）；模式与方向是**全局偏好**，切换即落盘，打开任何漫画都以它为准 |
| 适配与缩放 | 适应页面 / 宽度 / 高度 / 原始尺寸；`⌘=`·`⌘-` 缩放（0.25×–8×）；放大后拖拽平移（`Flickable`） |
| 导航 | ←/→、PgUp/PgDn、空格、Home/End；底部滑杆、页码跳转输入、缩略图条点击跳页；上一部/下一部（同目录自然序队列） |
| 全屏与工具栏 | `⌃⌘F` 原生全屏、`⌘⇧T` 手动显隐；工具栏与底部进度条是 **overlay**（y 位移 + 淡入淡出 150ms，不重排页面）；**只在全屏**空闲 2s 自动隐藏，鼠标移动 / 任意按键 / 滚动 / 点击即唤回（手动收起后不自动唤出）；启动按 `fullscreenOnStart` 恢复全屏（等原生窗口映射出来再请求），系统侧进出全屏（绿灯/Esc）也会同步 UI 并落盘 |
| 渲染 | 解码 → 双页合成 → 滤镜 → 旋转 → 缩放 → RGBA → `Image::from_rgba8`（**不经 JPEG 编解码**，docs/11 §3.3）；3 个工作线程 + 页面 LRU（按 `memoryBudgetMb` 字节预算淘汰）+ 解码 LRU + 前后各 N 屏预取；打开漫画时先按窗口尺寸 + 设备像素比同步一次渲染参数（首张图就是最终尺寸，不会先小后大）；平铺模式额外预取相邻屏（前后各 `prefetchPages` 屏、上限 48 页），窗口尺寸变化不清缓存 |
| 磁盘交付缓存 | 渲染成功的 RGBA 落盘（`~/Library/Caches/KWComic/reader/rgba/`，与旧版目录分开：POC 存未编码像素）；键 = 内容哈希 + 页 + 视口 + 设备像素比 + 滤镜 + 旋转 + 算法 + 低性能；SQLite 索引 + `used_tick` LRU + `pageCacheMb` 上限（0 = 关闭并清空）；设置面板显示「已用 / 上限 / 条数」并可一键清空。**第二次打开同一本书实测 9/9 命中，跳过解码/滤镜/缩放** |
| 文件问题面板 | 坏页在渲染失败时登记进会话（加密/损坏/截断/不支持/未知，原因已脱敏）；工具栏「⚠ 问题 N」→ 面板列出页码/类型/原因，可「跳转 / 跳过」；跳过页交付**占位图**（深灰底 + 边框）不再重试，翻页与滚动不被坏页卡住（清单是会话内存态；规格里的 `problem` 表尚未落库） |
| PDF | spike 已验证：`pdfium-render 0.9.4` 动态加载 bblanchon 预编译 `libpdfium.dylib`（放 `vendor/pdfium/`，gitignore），能读页数并把一页渲染成 RGBA（`src/reader/pdf.rs` + 单测）。**内嵌阅读尚未接入**：打开 `.pdf` 现在是「探测 pdfium → 日志页数 → 用系统程序打开」；缺库也不崩，同样降级外部打开 |
| 调整 | 亮度/对比度/伽马（LUT，与 core 的 `Filters` 一致）、整体旋转 90°、三种阅读背景色 |
| 设置 | 「调整」面板里的「性能与渲染」：缩放算法（最近邻/双线性/Lanczos）、预取屏数、内存预算、低性能模式、连续滚动（普通/条漫）、缩略图流（条纹/交叠 + 软件渲染）、「存为默认」图像调整、阅读背景；全部写入 `reader/settings.json`，重启保留 |
| 进度 | 每次翻页 350ms 防抖写状态库，并通过 socket 通知书库（实测书库 `current_page` 同步为 3、界面自动刷新） |
| 书签 | 3 个书签位：按 `1/2/3`（或点面板按钮）——空位=设置、同页=清除、其它=跳转；`⌘1/2/3` 也可设置 |
| 快捷键 | 裸键：`→/↓/Space/PgDn` 翻下一页、`←/↑/⇧Space/PgUp` 上一页、`Home/End`、`F/W/H` 适配、`+ − 0` 缩放、`D` 单页⇄双页、`M` 漫画模式、`C` 连续滚动、`R/⇧R` 旋转、`1/2/3` 书签、`T` 缩略图、`Esc` 退出；⌘/⌥ 组合走 macOS 原生菜单（`⌘O`/`⇧⌘O`/`⌃⌘O`/`⇧⌘←→`/`⌘G`/`⌘F`/`⌘0`/`⌘,`/`⌥1..3`/`⌘W`/`⌘?`），`⌘?` 打开快捷键说明浮层 |
| 其他 | 加载中/错误页提示、损坏页不阻塞翻页、深/浅主题、AX 无障碍 |

---

## 6. 关键实现点（与 `docs/11` 对应）

1. **渲染后端**（§3.5）：`slint` 关掉默认 feature，只开 `renderer-skia` + `backend-winit`；
   `BackendSelector::new().backend_name("winit").renderer_name("skia").select()`。
2. **像素交付**（§3.3）：两个应用都不走「编码成 JPEG 再交给 WebView」的老路——
   解码后的 RGBA 直接 `SharedPixelBuffer` → `Image::from_rgba8`。
3. **线程模型**（§3.2/§3.4）：UI 线程只写模型、建图片；SQLite、扫描、解码、缩放都在后台线程，
   结果经 `slint::invoke_from_event_loop` 回到 UI 线程。`slint::Image` 不是 `Send`，
   所以封面/页面缓存留在 UI 线程的 `thread_local` 里，后台只传像素字节。
4. **书库虚拟化**：`ListView` 每一项是「一行」，行内 12 个固定槽位（`visible` 折叠多余槽位），
   用 `items[row_index * columns + slot]` 索引扁平模型；列宽/列数由窗口宽度算好下发。
5. **阅读器渲染预算**：单页/双页最多 4096 单边、16M 像素；连续滚动最多 2048 单边、6M 像素、
   设备像素比上限 1.5——否则一屏多页会把内存和 UI 线程（纹理上传）拖垮（踩过）。
6. **局部模型更新**：封面/页面到达时 `VecModel::set_row_data(index, item)` 只改那一格。
7. **预取只进缓存**：预取结果到达时先比对「当前这一屏」是否就是它，一致才写显示区（踩过）。
8. **进度联动**（docs/08 M3-14）：阅读器 `send_progress_notice`，书库线程监听 socket →
   `sync_from_reader_state` → 刷新网格。
9. **磁盘交付缓存**（GAP-P0-4）：键取 `RenderKey` 的规范摘要——**必须用内容哈希而不是
   `session_id`**（后者是每次启动新生成的 `sess-…`，拿它做键跨重启永远不命中，实测踩过）；
   写入与淘汰都在后台写线程里，渲染路径只做一次 channel send。

---

## 7. 实测记录

环境：macOS 15.8 / arm64、Rust 1.95.0、Slint 1.18.1、skia-safe 0.153.3（预编译 `libskia.a`）。

| 操作 | 结果 |
|---|---|
| 书库首扫 28 部 / 8 目录 | 通过（含封面生成） |
| 书库：选中卡片 | 信息面板显示 ComicInfo 全字段、进度、评分、操作按钮 |
| 书库：评分 2 星 / 加入收藏 / 标记已读 | 写库成功，卡片角标与侧栏计数同步 |
| 书库：搜索「山海」/ 点目录过滤 | 命中 8 部（含出版社匹配）/ 只剩该目录 4 部 |
| 阅读器：单页翻页 | 第 1→2→3 页，页码/滑杆/缓存命中、下一屏预取正常 |
| 阅读器：双页模式 | 封面单独成页，之后 [2,3] [4,5] 合成一屏（RTL 时左右互换） |
| 阅读器：连续滚动 | 按宽度适配、可见页懒加载、缩略图跳页 |
| 阅读器：旋转 90° / 缩略图条 / 调整面板 | 正常（缩略图 6 格、当前页高亮；面板含三个滑杆与背景/方向/书签） |
| 阅读器：书签 | `3` 设置 → 翻页 → `3` 跳回；写入状态库（实测 `bookmark3=1`） |
| 阅读器：进度回写 | 翻到第 3 页后，书库日志 `已同步阅读器进度`，库内 `current_page=3`、`has_been_opened=1` |
| 阅读器：重开续读 | 从状态库恢复页码/模式/滤镜/书签 |
| 设置：读写共用 `settings.json` | 真机点「最近邻」→ 文件写入 `imageScaling: nearest`；点回「Lanczos」→ **校验和与改动前逐字节一致**（保持 settings.json 的 JSON 形状兼容） |
| 设置：重启生效 | 沙盒 `HOME` 下改 `lowPerformanceMode=true` → 渲染尺寸减半（2080×1544 → 1034×772）；`prefetchPages=0` → 日志不再出现预取任务；日志「设置已应用」逐项核对 |
| 设备像素比 | 接通 `Window::scale_factor()` 后，Retina 上单页/双页按 2× 交付（此前恒为 1×，页面被拉软） |
| 快捷键（裸键） | `→` 翻页、`D` 单页⇄双页（日志 `mode=Single`）、`Esc` 关浮层后再按退出（退出前落进度，日志可见） |
| 快捷键（⌘/⌥，原生菜单） | 阅读器 `⌘F` 打开缩略图条、`⌘W` 退出；书库 `⌘F` 聚焦搜索（输入 “Holy”→ 结果 7→1 部）、`⌥⌘I` 收起信息面板、`⌘,` 打开设置对话框、搜索框内 `Esc` 清空回到 7 部 |
| 磁盘交付缓存命中 | 第二次打开 demo 漫画：**9/9 全部命中**（日志「命中磁盘交付缓存 … bytes=…」），冷启动只写 9 条 |
| 磁盘缓存上限 | 上限 16MB（总写入 22MB）→ 9 写 8 淘汰，最终 `1 条 / 12.8MB ≤ 16MB`；上限 0 → 清空并停止读写 |
| 全屏 + 工具栏自动隐藏 | `⌃⌘F` 进全屏（日志 `切换全屏 fullscreen=true`）→ 2.2s 后 `工具栏自动隐藏`（截图无工具栏/底栏）→ `⌘⇧T` 恢复（AX 树出现两者）→ 再按 `⌃⌘F` 退出，窗口恢复 1280×888 |
| 连续滚动自动隐藏 | `--mode continuous` 启动：空闲 2s 日志 `工具栏自动隐藏 … continuous=true`，截图无工具栏；按 `→`（活动）工具栏回来，页码 3→4→5 |
| 坏页处理（READ-30） | 自造「第 4 页 PNG 损坏」的 CBZ：错误卡片 + 日志 `页面渲染失败，已登记问题 page=4` + 工具栏「⚠ 问题 1」；面板「跳过」→ toast + 跳到第 5 页 + 占位图交付（日志 `跳过的问题页交付占位 page=4`），不再出现错误卡片 |
| PDF spike | 自造 2 页 PDF：日志 `PDF spike：pdfium 可用，已读出页数 … pages=2` + 外部打开；把 dylib 移走后重跑 → `没有找到 pdfium 动态库` 且仍降级外部打开（不崩） |
| 元数据编辑 | 临时库副本上 ⌘E 改标题 →「保存并写回」→ toast + 库内 `title/edited=1` + **CBZ 内 `ComicInfo.xml` 标题确实更新**；「清空元数据」→ 字段清空且进度/评分保留；再填标题+系列 → 网格与信息面板立即联动 |
| 多选与批量（P1-2） | 开多选点两张卡 → 批量条「已选中 2 部」+ 勾选框；批量填「出版社」→ toast「已批量更新 2 部」，库里恰好 2 行被改、未填字段保留；批量标记已读 → 卡片已读角标；右键 → 菜单 6 项 → 切换收藏后 ♥ 角标与侧栏收藏 0→1 同步；悬停显示页数/体积/进度/评分 |
| 统计面板（P1-8） | 面板数字与直接 SQL 逐条一致（28 部 / 8 目录 / 5.1 MB / 196 页；出版社 8/7/5/8；年代 4/16/8），条形图与「最近 30 天」日期标签渲染正常（截图确认） |
| 标签与阅读列表（P1-7） | 新建「待读」标签 + 「夏季度假」列表 → 改名「立刻读」；右键卡片勾选 → 菜单变「✓ 立刻读」、侧栏计数 1、`comic_label` 1 行；改色选蓝 → `color=#2F6FEB`；删除标签 → 标签表 0 行、关联级联清空 |
| 封面操作（P1-6） | 右键「设为封面页…」填 3 → toast + 库里 `cover_page=3 / cover_stamp=1` + 缩略图重写（总数仍 28）；面板「缓存：28 个文件 · 524.8 KB」→「清理封面缓存」→ toast「已清理 28 个」+ 面板归零、卡片封面自动重生成 |
| 库生命周期（P1-9） | 沙盒两个临时库：库 ▾ 列出并打勾当前库 → 切换（日志即时打开、<300ms）；重命名 `libB → 乙库`（注册表 + 工具栏 + 状态条同步）；重新定位到 `libB_copy` 并自动打开；移除后注册表只剩 A、磁盘文件保留 |
| 整理与编号（P1-3） | 多选 4 部：模板 `{series} 第{number}期` 预览「可应用 3 · 跳过 1 · 冲突 0」→ 应用后磁盘与 `comic.path` 同步、撤销后 `organize_run.status='undone'`；整理到 `{publisher}/…` 后文件进 `星海文化/` 且 `folder` 表新增一行，撤销回原目录；编号起始 10 → `001:10 … 004:13`（按网格顺序），撤销上一次恢复 `1/空/3/4`；手工造「未完成批次」→ 对话框出现提示 →「撤销上次」把文件和库都还原 |
| 重复与删除（P1-4） | 复制一份文件后扫描 → 「重复组 1 个 · 可释放 179.5 KB」→ 删除选中副本 toast「已删除 1 个副本」（文件与记录都消失）；忽略后汇总变「没有未忽略的重复组」、勾「包含已忽略」可找回；右键「删除…」→「仅移除记录」→ 记录消失而**磁盘文件保留**；移走文件再扫描 → 「清理缺失记录（1 条）」→ 清理成功 |
| 维护（P1-5） | 立即备份 → 「备份 1 份 · 合计 160.0 KB」；快速检查 → 「检查：通过 · ok · 已修复：REINDEX；VACUUM」；体检 → 「结构版本：13 · 漫画：29 部 · 备份：1 份」；恢复 → 「已从备份恢复 …（13 → 13）；恢复前的库另存于 …/recovery/…」；重建 → 「已重建索引：28 部漫画 …」 |
| 标签列表收尾（P1-7） | 侧栏「阅读列表 → 阅读顺序 4」→ 点选后网格按列表顺序只剩 4 部；卡片 `▶` → toast「已调整列表顺序」，库里 ordering `001:0,002:1,…` → `002:0,001:1,…` |
| 单实例（P2-2） | 第二个阅读器进程带另一本书启动 → 日志「已有阅读器在运行，已转发打开请求」后 **exit=0**；第一个进程「收到单实例打开请求」→ 150ms 后切换（标题/工具栏/页码都变）。书库右键「打开」也走转发（「已把打开请求转发给运行中的阅读器」），没有新进程 |
| 文件监听（P2-5） | 往库里 `cp` 3 个 CBZ → 日志「检测到库目录变化，开始自动增量扫描」→ 1.6s 内「新增 3 · 跳过 28」，网格 28 → 31 部；静置 6s 未出现第 2 次扫描（不会自触发） |
| 窗口铺满（P2-6） | 两个应用启动日志「窗口已铺满显示器工作区」；**show 之前**下发最大化，winit `create_window ... maximized: true, visible: false` + `Resized(3716×2054)`（工作区物理像素，避开菜单栏）——窗口第一帧就是工作区尺寸，不播 Zoom 动画（2026-09-30 修） |
| 启动恢复全屏（READ-14） | 设 `fullscreenOnStart=true` 后启动：日志 `按设置恢复全屏 waited_ms=50 mapped=true`（等原生窗口映射出来再请求）→ 2s 后 `工具栏自动隐藏 fullscreen=true`（自动隐藏只在全屏生效 ⇒ 真的进了全屏） |
| 平铺缓存（READ-29） | 60 页漫画 `--mode tile`：一屏 8 页 + 预取前后各 2 屏 = 请求到第 24 页，全部 `viewport=(269,404)`（= 真实页比例 800×1200）；窗口尺寸变化不再清空页面缓存 |
| 最近列表（P2-7） | 上限 20 条；把已打开过的文件移走后重启 → 置灰显示「⚠ 城市之光 003.cbz · 文件已不在原位置：…」，点击只弹「可以重新定位后再打开」，不进入阅读 |
| 导出（READ-22） | 文件菜单「导出全部页…」→ 选目录 → toast「写出 7 · 跳过 0 · 失败 0 → …/export」，目录里 7 张 `光年之外 001 - 第N页.jpg`；「保存当前页…」默认名 `光年之外 001 第 1 页.jpg`、写出 1 张 73.6 KB；空闲点「取消导出」提示「没有正在进行的导出」 |
| `clippy --all-targets` / `fmt --check` | 通过（Slint 生成的代码单独放开 lint；自己的模块仍禁止 unwrap/expect/panic） |
| `cargo test` | 62 项通过（设置 26 + 翻页导航 6 + 磁盘缓存 7 + 问题类型/占位图 2 + PDF 渲染 1 + 元数据表单 4 + 多选语义 6 + 统计展示 5 + 整理展示 5 + 编号展示 4 + 重复展示 4 + 维护展示 3） |

工具：`tools/window-id.c` 给视觉检查用（`clang -framework CoreGraphics tools/window-id.c -o /tmp/window-id` →
`/tmp/window-id "KWComicReader"` 拿窗口号，再 `screencapture -l <id>`）。

---

## 8. 已知限制 / 尚未实现

- **⚠️ 运行时整窗换主题在 macOS + Skia 下有局部不重绘问题**：`Theme.dark` 与
  `Palette.color-scheme` 的值确实传播（实测切换后 `Theme.bg` 已是 `#f7f7f8`），但只有部分区域重绘；
  `Window::request_redraw()` 也只能补一部分。启动时就把主题定好则完全正常，因此两个应用都改成
  启动时定主题：命令行 `--light` / `CS_THEME` > 设置 `themeMode` > 系统外观（书库的「设置」
  与阅读器共用同一套设置文件）。建议作为迁移 spike 的第一项（影响 §3.5/§3.7）。
- **阅读器未做**：PDF 会话接入（spike 已通过，见上表；现在只会探测后外部打开）、瓦片交付
  （高倍放大仍整页缩放）、逐页旋转覆盖、导出范围表达式与格式选择、放大镜、跨页自动检测、
  快捷键自定义与冲突编辑器、单实例/参数转发（书库每次都会拉起一个新的阅读器进程）。
- **READ-14 的两个设置键没有落地**（`display.hideToolbarInFullscreen` / `display.hideCursorAfterMs`）：
  `settings.json` 里同样没有这两个键（规格有、实现没有），所以 POC 用内置默认值
  （POC 固定为「只在全屏空闲 2s 自动隐藏，鼠标移动/按键唤回」；延迟可调与光标隐藏未做——
  Slint 侧没有可靠的全局光标控制）。
- **设置（GAP-P0-1）已完成基础设施**：两个应用读写**同一份** `settings.json`，
  阅读器可改 11 个键（背景/缩放算法/预取/内存预算/磁盘缓存上限/低性能/连续模式/缩略图/默认滤镜等）
  并重启生效；其余键（`shortcuts`、`libraryBackground*`、`externalArchiveFallback` 等）
  属于后续任务，POC 会原样保留、不会写坏。
- **磁盘交付缓存（GAP-P0-4）与旧版目录分开**：POC 交付的是未编码 RGBA（不做 JPEG 往返），
  旧版缓存的是编码后的交付字节——格式不同、互相读会花屏，所以 POC 用自己的
  `~/Library/Caches/KWComic/reader/rgba/`。大页在预算偏小时会被淘汰（例如双页 Retina 交付图
  单张 12.8MB，预算 8MB 就一条都留不住），这是「超预算就淘汰」的语义。
- **⚠️ 快捷键必须走原生菜单（GAP-P0-2 / docs/12 R8）**：Slint 1.18.1 的 winit 后端在 macOS 上
  **不投递修饰键状态**（事件探针实测：按 ⌘F 收到的是纯 `f`，`modifiers` 全 0），并且 Apple 平台
  沿用 Qt 约定把 **⌘ 与 ⌃ 对调**——`.slint` 里写 `Control` 才是 mac 的 ⌘，写 `Meta` 反而是 ⌃。
  因此两个应用都加了 macOS 原生 `MenuBar` 承载 ⌘/⌥ 组合键（这是有意偏离旧版的「工具栏内菜单」做法）；
  裸键仍然用 `KeyBinding`。已知残留：`⌥1/2/3` 作为菜单加速键在 macOS 上不触发（Option+数字 会变成 `¡`），
  主路径是裸键 `1/2/3`；`shortcuts` 用户覆盖与冲突检测编辑器（`⌘⌥,`）尚未做。
- **书库未做**：Comic Vine、损坏库启动向导、第三方阅读器命令、搜索语法帮助、导航栈（前进/后退）、
  背景图/继续阅读横幅、扫描失败明细（core 的 `ScanSummary` 只有计数）；
  阅读列表的**拖拽**排序用 `◀/▶` 等价实现（见 §4）。YDB 导入/导出（LIB-31）已决定不做，
  core/IPC/UI 相关代码已删除。
- **虚拟化只做到「行级」**：书库一次性把查询结果建成模型（未做 docs/11 §3.4 的滑动窗口）；
  阅读器连续滚动靠 `ListView` 懒实例化，但没有做超长条的切片优化。
- **i18n**：`.slint`（308 条）与 Rust 侧（323 条 toast/对话框/状态条/错误）都走 i18n，
  书库「设置 → 界面语言」切换（重启生效）；剩余 44 行基线是多行日志与「按中文关键词归类 core 错误」
  的数据字面量，由 `./scripts/check-i18n.sh` 锁住只降不升。快捷键已按平台约束落地（见上一条），
  但还没有用户覆盖（`shortcuts` 设置）与冲突检测编辑器。
- **性能**：`./scripts/perf.sh`（应用级探针：冷启动/首次翻页/连翻/缩放/滚动派发成本/内存）与
  `./scripts/bench.sh`（criterion）都有基线，见 `bench-results/p3-3-*` 与 `docs/12` §7.2 /
  R9（Slint 的 rendering notifier 在本组合下不回调，量不到合成器帧时间）、R10（阅读器连翻时 RSS 高）。
- **打包**：`package.sh` 出带图标与文件关联声明的 `.app` + DMG，但**未签名、未公证**（需要 Developer ID
  证书，见 `docs/09` §5.2）；Windows/Linux 产物与通用二进制仍未做。

---

## 9. 目录结构

```
KWComic/
├── Cargo.toml / Cargo.lock / rust-toolchain.toml   # 唯一 workspace：members = ["crates/*", "apps/*"]
├── crates/
│   ├── core/ archive/ imaging/ library/ reader/    # 共享核心（设置/归档/图像/书库/阅读器）
│   └── app/            # 包 comic-suite-desktop：两个应用的状态机 + Slint UI + 集成测试
│       ├── build.rs    # slint-build 编译 ui/all.slint（两个窗口一次编入）
│       ├── src/common.rs + src/common/  # 日志、后端选择、Finder 投递、访达定位、LRU
│       ├── src/settings/                # 设置读写（共用 settings.json）+ 语法校验
│       ├── src/library/                 # 书库：app.rs（状态机）+ app/（拆分模块）+ 各展示层
│       ├── src/reader/                  # 阅读器：app.rs + pages.rs + disk_cache.rs + pdf.rs
│       ├── ui/*.slint                   # 全部界面（all.slint 是唯一编译入口）
│       └── tests/                       # i-slint-backend-testing 集成用例（书库主链路 / 阅读器翻页）
├── apps/
│   ├── library/       # 薄入口：bin comic-library
│   └── reader/        # 薄入口：bin comic-reader
├── scripts/           # run.sh（本地工具链）/ dev-app.sh / bundle.sh / package.sh / make-app-icons.sh / bench.sh
├── fixtures/          # 测试夹具 + demo 演示库生成脚本（comics/ 是生成物，gitignore）
├── assets/                    # 应用图标源图：app-icon-library.png / app-icon-reader.png（package.sh 转 .icns）
├── bench-results/             # 基准与性能记录
├── docs/                      # 规格（01–07）、路线与过程（08–14）、附录
├── .toolchain/                # 仓库自带工具链（gitignore，可整体删）
├── target/                    # 唯一构建目录 + target/app.log（gitignore）
└── dist/                      # package.sh 的发布产物（gitignore）
```
