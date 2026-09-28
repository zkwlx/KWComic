# Slint 漫画套件原型：书库 + 阅读器（`slint-poc/`）

> 按 `docs/11-slint-migration-plan.md` 做的 Slint 原型：**书库**与**阅读器**两个应用都换成
> Slint 1.18 + **Skia** 渲染后端，业务逻辑直接复用现有核心 crate（一行未改）：
> `comic-library-core`（书库）与 `comic-reader-core`（阅读器会话/分屏/持久化）。
>
> **与 Tauri 版的功能差距、逐条命令映射与补齐路线见 [`docs/12-slint-gap-analysis.md`](../docs/12-slint-gap-analysis.md)。**
> **换机器继续开发（装什么、装在哪、怎么自检）见 [`docs/13-slint-dev-setup.md`](../docs/13-slint-dev-setup.md)。**

---

## 1. 结论（先给结论）

| 结论 | 依据 |
|---|---|
| **两个应用都可行** | 书库：建库 → 扫描 → 网格 → 详情 → 评分/收藏/已读 → 搜索 → 目录过滤；阅读器：单页/双页/连续、缩放平移、滤镜旋转、书签、缩略图、最近列表、进度回写书库，全部实测跑通 |
| **Skia 后端可用** | `slint` 只编入 `renderer-skia`（没有 femtovg、没有软件渲染器），启动时 `BackendSelector` 强制 `winit + skia`，选不到就直接启动失败 |
| **核心代码零改动** | 只 `use` 了 `comic-core` / `comic-archive` / `comic-imaging` / `comic-library-core` / `comic-reader-core`；主仓库的 `Cargo.toml`、`Cargo.lock`、工作区成员都没动（本目录是独立 workspace） |
| **依赖可整体删除** | 工具链、crates 缓存、Skia 预编译库、构建产物、演示库全在 `slint-poc/` 内，`rm -rf slint-poc` 即可回退 |

---

## 2. 快速开始

```bash
cd slint-poc

./setup-toolchain.sh                # 只装到 ./.toolchain（不碰 ~/.cargo、~/.rustup、不改 PATH）

./run.sh                            # 书库（空状态，从界面里选库）
./run.sh demo/comics                # 书库 + 演示库（首次会建库并首扫，约 1 秒）
./run.sh demo/comics --light        # 浅色主题启动（默认深色）

./run.sh reader "demo/comics/光年之外/光年之外 001.cbz"     # 阅读器
./run.sh reader <路径> --page 5 --mode double               # 起始页 + 模式（single/double/continuous）

python3 demo/make-demo-library.py   # 重新生成演示库（8 个系列 / 28 部 / 带 ComicInfo.xml）
./bundle.sh                         # 打包成两个 .app，可双击启动
open target/SlintComicLibrary.app --args /绝对路径/漫画库
open target/SlintComicReader.app  --args /绝对路径/漫画.cbz
```

其他命令（都走本地工具链）：`./run.sh build`、`./run.sh clippy --all-targets`、`./run.sh fmt -- --check`。

有用的环境变量：

| 变量 | 作用 |
|---|---|
| `POC_LOG` | 日志级别（默认 `debug`），日志同时写到 stderr 与 `target/poc.log` |
| `POC_THEME=light` | 等价于 `--light`：启动即浅色 |
| `SLINT_BACKEND` | `run.sh` 已设为 `winit-skia`；代码里还会再显式 `renderer_name("skia")` |
| `CS_READER_BIN` | 指定书库「打开阅读器」要拉起的可执行文件 |

> 有意不读 `RUST_LOG`：开发机上的全局 `RUST_LOG=warn` 会把 POC 的调试日志全过滤掉（踩过）。

---

## 3. 依赖都装在哪 / 怎么回退

| 内容 | 位置 | 体积量级 |
|---|---|---|
| Rust 工具链（1.95.0，minimal） | `.toolchain/rustup` | ~1 GB |
| cargo registry / 源码缓存 | `.toolchain/cargo` | ~0.5 GB |
| Skia 预编译静态库（首次构建自动下载） | `target/debug/build/skia-bindings-*/out/skia/libskia.a` | ~14 MB ×2 |
| 构建产物 + 两个 `.app` | `target/` | ~5 GB（debug） |
| 演示漫画库 | `demo/comics/`（含 `.comiclibrarian/`） | ~5 MB |

回退：删掉整个 `slint-poc/`。主仓库只多了这一个未跟踪目录（`git status` 可验证）。

数据目录沿用主仓库约定（`~/Library/Application Support/ComicSuite`）：本原型与 Tauri 版
**共用同一份库注册表、库文件与阅读状态库**（`docs/11` 第 8 节）。演示库会被登记进
`libraries.json`，删掉 `demo/comics` 后从注册表移除即可。

---

## 4. 书库应用（`comic-library-slint`）

对照 `docs/05` 与 `docs/11` 的 M3（`MIG-40`–`MIG-53`）子集：

| 区域 | 已实现 |
|---|---|
| 库生命周期 | 打开已有库、新建库（选目录→建库→自动首扫）、启动恢复最近库、命令行传目录、绝对路径规范化 |
| 扫描 | 复用 `scan_library`：增量、进度回调（100ms 节流）、取消、封面生成、missing 标记 |
| 网格 | `ListView` 行级虚拟化 + 封面懒加载（4 线程解码）+ 进度条/收藏/已读/缺失角标 + 选中态 |
| 侧栏 | 默认列表（全部/收藏/未读/在读/高评分/最近添加，带计数）+ 标签 + 目录树（展开/收起） |
| 搜索 | 复用 core 的搜索语法（47 个字段），输入 220ms 防抖 |
| 排序 | 12 个排序键 + 升降序 |
| 信息面板 | 封面、进度、五星评分、收藏/已读、`ComicInfo.xml` 全字段、简介、打开阅读器、在访达中显示 |
| 与阅读器联动 | 监听阅读器的进度通知 socket，收到后 `sync_from_reader_state` 同步进库并刷新界面 |
| 其他 | 状态条、扫描进度+取消、轻提示、深/浅主题、AX 无障碍、About 里的 `AboutSlint`（许可义务位） |

## 5. 阅读器（`comic-reader`）

对照 `docs/06` 的 P0/P1 子集：

| 区域 | 已实现 |
|---|---|
| 打开 | 命令行（`<路径> [--page N] [--mode ...]`）、`⌘O` 文件对话框、**拖放文件/图片目录**（Slint `DropArea`）、空状态里的「最近打开」列表 |
| 模式 | 单页 / 双页（封面单独成页、左到右/右到左）/ 连续滚动；模式与方向写回状态库 |
| 适配与缩放 | 适应页面 / 宽度 / 高度 / 原始尺寸；`⌘=`·`⌘-` 缩放（0.25×–8×）；放大后拖拽平移（`Flickable`） |
| 导航 | ←/→、PgUp/PgDn、空格、Home/End；底部滑杆、页码跳转输入、缩略图条点击跳页；上一部/下一部（同目录自然序队列） |
| 渲染 | 解码 → 双页合成 → 滤镜 → 旋转 → 缩放 → RGBA → `Image::from_rgba8`（**不经 JPEG 编解码**，docs/11 §3.3）；3 个工作线程 + 页面 LRU + 解码 LRU + 下一屏预取 |
| 调整 | 亮度/对比度/伽马（LUT，与 core 的 `Filters` 一致）、整体旋转 90°、三种阅读背景色 |
| 进度 | 每次翻页 350ms 防抖写状态库，并通过 socket 通知书库（实测书库 `current_page` 同步为 3、界面自动刷新） |
| 书签 | 3 个书签位：按 `1/2/3`（或点面板按钮）——空位=设置、同页=清除、其它=跳转；`⌘1/2/3` 也可设置 |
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
| `clippy --all-targets` / `fmt --check` | 通过（Slint 生成的代码单独放开 lint；自己的模块仍禁止 unwrap/expect/panic） |

工具：`tools/window-id.c` 给视觉检查用（`clang -framework CoreGraphics tools/window-id.c -o /tmp/window-id` →
`/tmp/window-id "Slint 漫画阅读器"` 拿窗口号，再 `screencapture -l <id>`）。

---

## 8. 已知限制 / 尚未实现

- **⚠️ 运行时整窗换主题在 macOS + Skia 下有局部不重绘问题**：`Theme.dark` 与
  `Palette.color-scheme` 的值确实传播（实测切换后 `Theme.bg` 已是 `#f7f7f8`），但只有部分区域重绘；
  `Window::request_redraw()` 也只能补一部分。启动时就把主题定好则完全正常，因此两个应用都改成
  启动参数选择主题（`--light` / `POC_THEME=light`）。建议作为迁移 spike 的第一项（影响 §3.5/§3.7）。
- **阅读器未做**：PDF/纯字节会话（`raw_only`）、瓦片交付（高倍放大仍整页缩放）、逐页旋转覆盖、
  页导出（PDF/图片）、问题面板、放大镜、跨页自动检测、快捷键自定义、单实例/参数转发
  （书库每次都会拉起一个新的阅读器进程）。
- **书库未做**：元数据编辑器、整理/编号/重复检测/维护、Comic Vine、YDB、阅读列表（只有标签）、
  托盘与原生菜单、多库切换下拉、文件系统监听、导出封面、统计面板。
- **虚拟化只做到「行级」**：书库一次性把查询结果建成模型（未做 docs/11 §3.4 的滑动窗口）；
  阅读器连续滚动靠 `ListView` 懒实例化，但没有做超长条的切片优化。
- **i18n 与快捷键表**：界面文案为中文硬编码；`docs/07` 第 5 节的快捷键只覆盖了阅读器常用键位。
- **性能**：只有定性观察（未见卡顿），未按 `docs/11` §10.4 的协议测冷启动/帧时间/内存。
- **打包**：`bundle.sh` 只生成最小 `.app`（无图标、无签名、无公证、未声明文件关联）。

---

## 9. 目录结构

```
slint-poc/
├── Cargo.toml            # 独立 workspace；slint 只开 renderer-skia
├── rust-toolchain.toml   # 1.95.0（与主仓库一致）
├── build.rs              # slint-build 编译 ui/all.slint（两个窗口一次编入）
├── src/
│   ├── lib.rs            # include_modules!() + 共享库
│   ├── main.rs           # 书库二进制入口
│   ├── bin/comic-reader.rs   # 阅读器二进制入口
│   ├── common.rs         # 日志、后端选择、体积/时间格式化、访达定位、LRU
│   ├── library/          # 书库：app.rs（状态机）+ covers.rs（封面池）
│   └── reader/           # 阅读器：app.rs（状态机）+ pages.rs（页面渲染池）
├── ui/
│   ├── all.slint         # 唯一编译入口（导出两个窗口）
│   ├── app.slint         # 书库窗口
│   ├── reader.slint      # 阅读器窗口
│   ├── reader-types.slint    # 阅读器数据契约
│   ├── theme.slint / types.slint / widgets.slint / card.slint / sidebar.slint / inspector.slint
├── demo/                 # 演示库生成脚本 + 生成的演示库（gitignore）
├── tools/window-id.c     # 开发小工具：查窗口号（截图用）
├── setup-toolchain.sh / run.sh / bundle.sh
└── target/poc.log        # 运行日志（两个应用共用）
```
