# 08 路线图与任务分解


> **历史文档（2026-09-29 标注）**：本文是 Tauri 时代的里程碑排期（M0–M8），**保留作追溯**；
> 其中 M6「切换与退役」已随 `docs/14` 执行，M7「服务器与 WebUI」已取消（见 `docs/01` LIB-40/41）。
> 当前任务清单以 [`docs/12`](./12-slint-gap-analysis.md) §7 与 `docs/14` 为准。

> 任务状态在本文件中维护：`未开始` / `进行中` / `已完成` / `阻塞（原因）`。
> 领取任务时请同时阅读 `10-agent-workflow.md` 的流程要求。每个任务都必须有测试与验收依据。

---

## 0. 里程碑总览

| 里程碑 | 名称 | 目标 | 关键交付 | 前置 |
|---|---|---|---|---|
| **M0** | 工程骨架 | 两个空应用能跑起来，IPC/协议/日志/设置就绪 | 可运行的空白窗口 + CI + 类型生成 | — |
| **M1** | 格式与图像底座 | 打开 CBZ/CBR/CB7/目录并渲染页面 | `archive` + `imaging` crate + 基准 | M0 |
| **M2** | 阅读器 MVP（P0） | 独立可用的阅读器 | 单页/双页/连续/缩放/书签/进度/主题 | M1 |
| **M3** | 书库 MVP（P0） | 建库、扫描、浏览、搜索、打开阅读器 | 网格 + 搜索 + 标签/列表 + 联动 | M1 |
| **M4** | 阅读器完整体验（P1） | 对标 YACReader 的阅读体验 | 放大镜/自动滚动/调整/流/快捷键 | M2 |
| **M5** | 书库进阶（P1） | 元数据、整理、维护、抓取 | 编辑/重命名/整理/备份/Comic Vine | M3 |
| **M6** | 打包发布与长尾（P1/P2） | 可分发 + 性能打磨 | DMG/签名/公证 + i18n + 优化 | M4, M5 |
| **M7** | 服务器与 WebUI（P2） | 局域网浏览器阅读 | axum + REST + WebUI 复用 | M5 |
| **M8** | 长尾功能（P2/P3） | EPUB/TAR/YACReader 导入/外部后端 | 多格式扩展与迁移 | M7 |

---

## M0 工程骨架

**目标**：两个 Tauri 应用能在开发机上启动，基础设施（IPC、协议、日志、设置、类型生成、CI）齐备。

**状态：✅ 已完成（2026-09-23）**。验证证据见本节末。

**任务**

| ID | 任务 | 交付 |
|---|---|---|
| M0-1 | 创建 Cargo workspace 与 pnpm workspace，按 `02` 第 2 节的目录结构落地 | 目录骨架 + `README` 开发指南 |
| M0-2 | `crates/core`：错误类型、i18n key 常量、`Fs`/`Clock` trait、panic hook、日志初始化 | 单元测试 |
| M0-3 | `crates/ipc`：DTO 基类 + ts-rs 导出 + `scripts/gen-ipc.sh` | 生成的 `web/packages/ipc/generated/*.ts` |
| M0-4 | `apps/reader` 与 `apps/library` 的 Tauri 工程（窗口、菜单骨架、图标、bundle id） | 两个应用可 `pnpm tauri dev` 启动 |
| M0-5 | `comic://` 协议骨架：注册、路由、错误响应、LRU 占位实现（返回测试图片） | 单测 + 手工验证 |
| M0-6 | 前端脚手架：React + TS + Vite + Tailwind + `AppShell` 空壳 + mock IPC 客户端 | `VITE_IPC_MOCK=1 pnpm dev` 可跑 |
| M0-7 | 设置存储封装（读写 JSON + 默认值 + 校验） | 单测（含损坏文件回退） |
| M0-8 | 日志落盘（`tracing` + 轮转 + 脱敏） | 日志文件生成、路径写入诊断信息 |
| M0-9 | CI：`cargo fmt/clippy/test`、`pnpm lint/typecheck/test`、IPC 类型漂移检查 | GitHub Actions 通过 |
| M0-10 | 开发脚本文档化：`scripts/dev.md`（如何启动、如何跑测试、如何生成 fixture） | 文档 |

**M0 完成门槛（DoD）**

- `cargo test --workspace` 与 `pnpm -r test` 全绿。
- 两个应用都能启动、显示空窗口、日志写入文件。
- `scripts/gen-ipc.sh` 生成结果与仓库内容一致（CI 校验）。
- 无 `unwrap()` 出现在非测试代码（CI 用 `clippy` lint 兜底）。

**完成证据（2026-09-23）**

| 检查项 | 命令 | 结果 |
|---|---|---|
| Rust 测试 | `cargo test --workspace` | 90 通过（core 39 / desktop 33 / ipc 18） |
| Rust 静态检查 | `cargo clippy --workspace --all-targets -- -D warnings` | 无警告 |
| Rust 格式 | `cargo fmt --all -- --check` | 通过 |
| 前端测试 | `pnpm -r test` | 21 通过（ipc 7 / ui 7 / reader 5 / library 2） |
| 前端类型与 lint | `pnpm -r typecheck`、`pnpm -r lint` | 4 个包全部通过 |
| IPC 类型生成 | `./scripts/gen-ipc.sh` | 导出 14 个类型到 `web/packages/ipc/generated/` |
| 应用构建 | `pnpm --dir rust/apps/{reader,library} build:debug` | 生成 `target/debug/comic-{reader,library}` |
| 实机启动 | 直接运行两个二进制 | 进程存活；日志出现 `Comic Reader 启动`、`前端已连接（app_info）`、`comic:// 请求 url=comic://ping/` |

> 说明：`comic://` 在 M0 返回占位 PNG（`x-cs-placeholder: 1`），真实渲染在 M1/M2 接入；`open_comic` 命令当前返回"尚未实现（M2 交付）"错误，前端已按 `docs/02` 第 4.4 节展示该错误。

---

## M1 格式与图像底座

**目标**：`archive` + `imaging` 两个 crate 达到可用状态，附带基准与 fixture 工具。

**状态：✅ 已完成（2026-09-23）**。验证证据见本节末。

**任务**

| ID | 任务 | 交付 |
|---|---|---|
| M1-1 | `natural_sort` 实现 + 20 条用例（含中日文、前导零、`1,2,10`） | 单测 |
| M1-2 | `PageSource` trait + `FolderPageSource` + 文件过滤/嗅探规则（`04` 第 1 节） | 单测 + 真实目录 fixture |
| M1-3 | `ZipPageSource`（含 zip64、异常条目、CRC 错误不中断） | 单测 + `corrupt.cbz` fixture |
| M1-4 | `RarPageSource`（含分卷、加密检测） | 单测 + fixtures |
| M1-5 | `SevenZipPageSource` | 单测 + fixtures |
| M1-6 | 图像解码层（EXIF 方向、CMYK 回退、超大图拒绝） | 单测（含 `lineart.png`、`cmyk.jpg`） |
| M1-7 | 缩放层（Lanczos3、两段式、预乘 alpha） | 单测 + 黄金样本（PSNR/SSIM 阈值） |
| M1-8 | 编码层（JPEG/PNG 选择规则、质量参数、线稿降级） | 单测 + 体积/耗时断言 |
| M1-9 | 滤镜 LUT（亮度/对比度/伽马 + 旋转） | 单测（逐像素校验） |
| M1-10 | 内存 LRU 缓存（字节预算、优先级淘汰） | 单测（模拟压力） |
| M1-11 | `fixtures` 生成脚本（含 300 MB 大样本，按需生成） | 脚本 + 文档 |
| M1-12 | `cargo bench -p imaging` 基线与 CI 微基准 | 基准报告 |

**M1 完成门槛**

- 冷翻页（4000×6000 JPEG）在 Apple Silicon 上 ≤ 400 ms（release，单页）。
- 解码/缩放/编码三类基准有可复现数字并记录在 `bench-results/baseline.json`。
- 损坏/加密/超大文件的错误路径各有测试。

**完成证据（2026-09-23）**

| 检查项 | 命令 | 结果 |
|---|---|---|
| archive 测试 | `cargo test -p comic-archive` | 50 通过（自然排序 10、过滤/嗅探 6、目录源 5、ZIP 9、7Z 5、RAR 错误路径 3、分发 6、错误映射 1 等） |
| imaging 测试 | `cargo test -p comic-imaging` | 39 通过（缓存 6、解码 5、滤镜/旋转 7、缩放 7、编码 5、管线 9） |
| 静态检查 | `cargo clippy --workspace --all-targets -- -D warnings` | 无警告 |
| 基准（release） | `cargo bench -p comic-imaging --bench render` | 1600×2400→1200×1800：**30.6 ms**；4000×6000→1600×2400：**129.6 ms**（门槛 400 ms）；直通模式：**35 µs** |

**明确的缺口（不阻塞 M1，登记在案）**

1. **RAR happy-path 未测**：仓库无法用纯 Rust 生成 RAR 文件，`RarPageSource` 目前只有错误路径与多卷命名测试；需要一份手工 fixture（见 `docs/09` 第 2 节）。读取实现遵循 unrar crate 官方示例（`open_for_processing` + `read_header`/`skip`/`read`）。
2. **多卷 RAR 自动发现**：`first_part()` 已实现命名推导，但尚未与解压流程串起来（M2 打开流程接入）。
3. **AVIF/TIFF 解码**：M1 未启用（避免 rav1e 编译成本），AVIF/HEIC 走"原始字节交给 WebView"的降级路径。
4. **WebP 编码**：`encode_image(Webp)` 明确返回 `UnsupportedFormat`，留待 M4 评估（`docs/04` 第 6 节）。

---

## M2 阅读器 MVP（P0）

**目标**：把 M1 的能力变成能日常使用的阅读器。

**状态：🟡 进行中（2026-09-23 起）**。核心层、协议接入与阅读界面主链路已完成；剩余工作见下方"待办"。

**已完成（2026-09-23）**

| 内容 | 交付 |
|---|---|
| 版式配对 `M2-4` | `crates/reader/src/layout.rs`：单页/双页/连续、封面单页、offset 偏移、RTL；**默认左到右双页**（用户偏好） |
| 会话与状态 `M2-1/M2-9` | `session.rs` + `state_store.rs`：打开/关闭、进度（钳制 + 读完自动标记）、3 槽书签、版式持久化、最近列表 |
| 页面渲染 `M2-7 基础` | `render.rs`：单页渲染（imaging 管线）与双页合成（RTL 交换、间隙、补白） |
| 内容哈希 | `archive::content_hash`（sha1 前 512KB + 大小，与 YACReader 兼容） |
| 协议接入 `M2-7` | `comic-desktop` 新增 `PageRenderer` 注入点；阅读器实现 `ReaderRenderer`，`comic://page|spread` 返回真实渲染结果（404/422 语义已定） |
| IPC 命令 `M2-1/M2-9` | `open_comic`/`reader_state`/`reader_set_progress`/`reader_set_bookmark`/`reader_set_layout`/`reader_recent`/`reader_close` + 5 个新 DTO（ts-rs 自动生成） |
| 阅读界面 `M2-2/M2-3/M2-11` | `web/packages/reader-app`：双页默认可视化、←/→（按方向）、空格、Home/End、D 切换单双页、1/2/3 书签、点击左右半屏翻页、状态浮层、最近打开侧栏、800ms 防抖进度写回 |
| 打开方式 `M2-10 部分` | 系统文件对话框（`tauri-plugin-dialog`，含格式过滤器）与**窗口拖放打开** |
| ZIP 兼容性加固 | 顶层目录包裹的发布包、GBK/GB18030 中文条目名回退解码（中文页名排序正确） |
| 缩放与适配 `M2-6` | 适配模式轮换（整页/宽度/高度/原始）、`+`/`-`/`0` 缩放（0.5–8×）、工具条滑杆按钮与百分比 |
| 瓦片渲染 `M2-7` | Tauri 版 `render_tile`：按缩放坐标裁剪（越界钳制）、高倍自动切瓦片；Slint 版暂由像素预算裁剪替代（切片交付见 `docs/12` R3） |
| 预取 `M2-8` | 翻屏后预取下一屏（低质量参数），瓦片/高倍时跳过 |
| 全屏与工具栏 `M2-12` | `F11`/按钮全屏、鼠标静止 2.5s 自动淡出工具栏 |
| 主题 `M2-13` | 深色/纸张/浅色/跟随系统循环切换，持久化到设置，纸张主题使用暖色阅读背景 |
| 页尺寸查询 | `reader_page_info` 命令（惰性探测并缓存逐页尺寸，供连续滚动占位与"原始尺寸"适配） |

**待办（M2 剩余）**

- **M2-14 PDF（⛔ 旧计划作废）**：这条写的是 Tauri / WebView 时代的过渡方案（raw-only 会话 + 原生查看器 / pdf.js）。
  Slint 版无 WebView，方案已改为 pdfium 自渲染，正式任务分解见 **`docs/16-pdf-support-plan.md`**（P0–P3 分期 + 验收）。
- 缩略图导航（READ-13）属于 M4、内存面板与调整属于 M4

**M2 补漏进度（2026-09-26 起）**

1. ✅ M2-5 连续滚动（可变高度虚拟化 + 懒加载 + 进度回报 + `C` 快捷键）。
2. ✅ M2-15 内存降级（交付缓存改字节预算、`reader_memory_info`/`reader_clear_cache`、降级横幅与暂停预取、一键释放）。
3. ⛔ M2-14 PDF：旧的「原生查看器 / pdf.js」路径随 WebView 退役作废；改由 `docs/16` 的 pdfium 计划承接。

**任务**

| ID | 任务 | 交付 |
|---|---|---|
| M2-1 | 会话模型：打开文件/目录、队列、页面清单、页尺寸惰性获取 | `session` 模块 + 单测 |
| M2-2 | `PageView` 基础：适配整页/宽度/高度/原始尺寸 | 组件 + E2E 截图对比 |
| M2-3 | 翻页交互：键盘、点击区域、滚轮、拖拽进度条 | E2E（16 组方向/模式用例） |
| M2-4 | 双页模式 + 封面单页 + 偏移 + RTL | 单测（配对算法）+ E2E |
| M2-5 | 连续滚动（虚拟列表 + 尺寸占位 + 懒加载） | E2E 性能采样 |
| M2-6 | 缩放：捏合、`⌘滚轮`、快捷键、滑杆、双击切换 | E2E |
| M2-7 | 瓦片渲染通道（`scale`）+ 视口瓦片调度 | 单测 + 截图清晰度验证 |
| M2-8 | 预取与解码闸门（优先级、快速翻页暂停） | 单测 + 性能采样 |
| M2-9 | 进度与书签（独立状态库 + 防抖写回） | 单测 + 崩溃恢复测试 |
| M2-10 | 最近文件列表（含失效重新定位） | 单测 + E2E |
| M2-11 | 浮层（页码/时间/加载/错误） | E2E |
| M2-12 | 全屏、工具栏自动隐藏、隐藏光标 | 手工清单 + E2E |
| M2-13 | 主题（系统/浅/深/纸张）+ 背景色 | E2E 截图 |
| M2-14 | PDF 打开与基本翻页（**已改口径：pdfium，见 `docs/16`**） | E2E + 性能采样 |
| M2-15 | 内存压力降级（READ-29） | 压力测试脚本 |

**M2 完成门槛**

- READ-01~18、24、26、29 全部通过验收标准。
- 300 MB / 200 页漫画连续翻阅 5 分钟：内存 ≤ 1.5 GB，无崩溃，无页面错位。
- PDF 与 CBZ 的翻页体验差异在可接受范围（PDF 单页渲染 ≤ 500 ms）。

---

## M3 书库 MVP（P0）

**目标**：书库应用可用于日常管理，并与阅读器联动。

**状态：✅ 已完成（2026-09-26）**。M3-1~M3-16 全部交付；两条受环境限制的尾项见下方“M3 尾项（不阻塞完成）”。

**已完成（按步交付，细节见 `CHANGELOG.md`）**

| 任务 | 交付 |
|---|---|
| M3-1 / M3-2 | `crates/library`：SQLite schema（`library_info` / `folder` / `comic` / `comic_info` + 标签/列表四表）、建库/打开/库信息、`library_*` 命令组 |
| M3-3 | 扫描器：两阶段（枚举 → 逐个入库）→ 内容哈希去重 → 元数据 → 封面；**可取消（已入库部分保留，重扫即续做）且带进度事件**；分文件失败不中断；按 `size`/`mtime` 增量刷新，`missing` 标记保留记录 |
| M3-4 | ComicInfo.xml 宽容解析与 **20 字段映射**（标题/系列/期号/期数/卷/副系列/副期号/副期数/作者/画师/墨线/上色/字效/封面绘/编辑/出版社/年份/类型/备注/摘要，黄金样本单测）；新增 0002 版本化迁移补齐列 |
| M3-5 | 封面缩略图：`cache/thumbs/<hash前2位>/<hash>-<coverStamp>.jpg` + `cover://thumb/<comicId>?v=<coverStamp>` 失效、缓存占用与清理、失败重试上限 3 次；含设为封面页/自定义封面/重置（规格要求 WebP，当前 JPEG，见 `docs/04`） |
| M3-6 / M3-10 / M3-11 | 查询层（关键词 + **12 个排序键（自然序）** + 默认筛选 + 标签/列表/目录范围）、信息面板完整字段、标签 CRUD 与阅读列表 CRUD/拖拽排序 |
| M3-7 | 搜索语法引擎：词法 → AST → 参数化 SQL；字段白名单（49 个，未接入字段明确报错）、`label:` / `list:` 特殊字段、`LIKE` 通配符转义、语法错误带位置；搜索框去抖 180ms + `⌘F` / `Esc` + 快捷预设 + 语法帮助对话框 |
| M3-8 | 网格视图：封面/占位、状态角标、评分、收藏心形、多选与批量操作、右键菜单（打开/已读/收藏/添加到标签与列表/重扫/删除元数据/删除）；**> 200 项按行虚拟化**（3–10 列自适应） |
| M3-9 | 文件夹树：扫描填充目录层级与计数、展开/折叠（持久化）、↑↓←→ 键盘导航（虚拟化时自动滚入视口）、面包屑点击跳转；**> 200 行虚拟化** |
| M3-12 / M3-13 | 默认列表（全部/**收藏**/未读/在读/高评分/最近添加 + 缺失计数）与阅读状态/评分/半星/批量标记；收藏支持右键、卡片心形与 `⌘D` |
| M3-14 | 打开阅读器：**本机 socket 优先**（`reader/open.sock`），无运行实例时同目录 `comic-reader` 参数拉起，再回退 `open -a`；进度回同步 |
| M3-15 | 增量更新：手动、启动首扫、**文件系统监听（notify + 1.5s 去抖 → 增量扫描 → 事件刷新）**、每 10 分钟定时兜底、单本“强制重扫（忽略时间戳）” |
| M3-16 | 删除到废纸篓 / 从库移除 / 清理缺失记录（三种语义区分） |

> **后续变更（2026-09-27）**：M3-4 / M3-13 两行里的「漫画类型」（`comic_info.type`、`comic_set_type`、ComicInfo `Manga` 映射）已整体删除，LIB-12 只剩阅读状态与评分；搜索字段白名单随之 49 → 47（去掉 `type` / `foldertype`）。原因与范围见 `docs/05` LIB-12 的变更说明。

**任务**

| ID | 任务 | 交付 |
|---|---|---|
| M3-1 | `crates/library`：schema + 迁移框架 + 连接/事务封装（单写者 actor） | 单测（迁移、并发写） |
| M3-2 | 库生命周期：创建/打开 + **多库注册表 `libraries.json`**（列表/重命名/从列表移除/重新定位，按最近打开排序，损坏回退并备份）| 单测 + E2E |
| M3-3 | 扫描器：枚举 → 哈希 → 入库 → 元数据 → 封面（分阶段、可取消、可续做） | 单测 + 2,000 文件基准 |
| M3-4 | ComicInfo.xml 解析（宽容）与字段映射（黄金样本 20 字段） | 单测 |
| M3-5 | 缩略图生成与缓存（`cover://` 协议） | 单测 + 吞吐基准 |
| M3-6 | 查询层：目录树、漫画列表、分页、排序（`natural_key`） | 单测（排序清单） |
| M3-7 | 搜索：词法/AST/SQL + 预设 + 语法帮助对话框 | 40+ 单测 |
| M3-8 | 网格视图（虚拟化 + 占位 + 角标 + 右键菜单） | E2E + 20,000 项滚动基准 |
| M3-9 | 文件夹树 + 面包屑 + 历史前进/后退 | E2E |
| M3-10 | 信息面板（漫画/多选/目录/列表/空态） | E2E |
| M3-11 | 标签（CRUD + 颜色 + 分配）与阅读列表（CRUD + 拖拽排序） | 单测 + E2E |
| M3-12 | 默认列表：收藏/继续阅读/最近/未读/在读 | E2E |
| M3-13 | 阅读状态/评分/类型（含半星、批量、角标） | 单测 + E2E |
| M3-14 | 打开阅读器（socket 优先 + 参数兜底）+ 进度事件回写 | 集成测试（两个进程） |
| M3-15 | 增量更新（手动/启动时/定时/监听） | 单测 + E2E |
| M3-16 | 删除到废纸篓 / 从库移除 / 删除元数据（三种语义区分，均已实现） | 单测（真实文件） |

**M3 剩余（后续会话继续）**

1. **M3-7 后续**：FTS 索引字段随 M5 的元数据列扩展（当前索引 6 列 + 相关度排序；纯 `LIKE` 与 `FTS` 交集因分词语义会漏子串结果，已在 `docs/03` 记录原因）。
2. **M3-8 / M3-9 性能项**：虚拟化与采样已完成（见下方证据）。**剩余**：用 `@tanstack/react-virtual` 替换自研 `use-virtual-rows`（pnpm 12 供应链校验阻塞安装，见 `docs/02` 选型表备注），以及在 WKWebView 前台可测时补一次原生 WebView 的帧率采样（本轮帧率来自可见浏览器的同一前端构建）。
4. **M3-9 目录操作**：新建/重命名/删除/在访达中显示属于 LIB-33，跟随 M5 的文件夹操作实现；重命名后的状态迁移同批处理。
5. **M3-16 删除元数据的边界**：`edited` 标记随 M5 元数据编辑器落地；当前清空后再次“更新库”会从文件内的 ComicInfo.xml 重新读入（已在代码与帮助文档标注）。

**完成证据（2026-09-26，第十/十一步）**

| 检查项 | 命令 | 结果 |
|---|---|---|
| Rust 测试 | `cargo test --workspace` | 310 通过（comic-library-core 48 + 集成测试 1，其余为 core/archive/imaging/ipc/reader/desktop） |
| Rust 静态检查 | `cargo clippy --workspace --all-targets -- -D warnings` | 无警告 |
| 前端测试 | `pnpm -r test` | 54 通过（ipc 8 / ui 7 / library 19 / reader 20） |
| 前端类型与 lint | `pnpm -r typecheck`、`pnpm -r lint` | 4 个包全部通过 |
| IPC 类型生成 | `./scripts/gen-ipc.sh` | 导出 39 个类型；新增 `FolderNodeDto` / `ViewCountsDto` / `ComicTaxonomyDto` / `RenameRequest` / `ReadingListReorderRequest` |
| 实机（dev 窗口） | `pnpm dev`（库前端）+ 带目录启动 `comic-library` | 日志出现 `已创建库`、`库扫描完成 added=4`、`返回目录树 folders=3`、4 张封面 200；数据库 `folder` 三层层级与 `comic.parent_id` 一致 |
| Rust 测试（第十一步） | `cargo test --workspace` | 375 通过（搜索语法 60 条：词法/解析/SQL 编译 + 错误输入；查询层 4 条端到端语法用例） |
| 前端测试（第十一步） | `pnpm -r test` | 60 通过（搜索去抖与结果计数、语法错误保留旧结果、预设、帮助对话框字段表、IPC 命令映射） |
| 实机语法查询（dev 窗口） | 临时库 + 默认搜索串 `series:连载` | 日志 `库搜索完成 rows=2 query=series:连载`（4 本库中命中 2 本连载），随后恢复为空查询 rows=4 |
| socket 打开通道（第十四步） | `cargo test -p comic-core open_channel`、真机 socket 请求 | 4 条（发送/接收、无监听者回退、陈旧 socket 回收、重复监听拒绝）；实机：阅读器日志 `打开通道已监听` → 用 `AF_UNIX` 发路径 → `收到 socket 打开请求` → `已打开漫画 pages=3` → 页面渲染 `可见=true` |
| 收藏与删除元数据（第十三步） | `cargo test --workspace`、`pnpm -r test` | 收藏：`set_comic_favorite`/`is_favorite`/`favorites_count`、`favorites_only` 范围、语法 `list:favorites`、`⌘D` 与右键/心形入口；删除元数据：清空 9 个字段并保留进度/评分/标签（含扫描会重新读入的边界用例） |
| 多库与进度同步（第十八步） | `cargo test --workspace`、真机 socket 通知 | 注册表：upsert/重命名/移除/重新定位/损坏备份 6 条单测；前端切换库与「从库列表移除」用例；实机：向 `library/progress.sock` 发通知 → 日志 `收到阅读进度通知` → `已同步阅读器进度 updated=1`（间隔 **2 ms**，≤300 ms 门槛），库内 `current_page` 由 1 变 3 |
| 排序/基准/并发（第十七步） | `cargo test --workspace`、`cargo bench -p comic-library-core --bench scan` | 12 个排序键全部可查（含自然序 `1,2,10`）；2,000 文件扫描 364 ms；单封面 1.10 ms（≈900 张/s ≥ 20 张/s 门槛）；8 线程并发写无死锁/丢写 |
| 迁移与 20 字段映射（第十六步） | `cargo test --workspace` | 0002 迁移：`PRAGMA user_version = 2` 且 `comic_info` 含 count/penciller/cover_artist/editor/notes 等列，重开库不重复应用；黄金样本 20 字段（含实体解码与非法数字降级）单测；真实文件库按 `penciller:Lee` / `count>=10` 搜索命中 |
| FTS（第十六步） | `cargo bench -p comic-library-core --bench query -- free_text` | 索引随元数据写入/清空同步（触发器）；ASCII 裸文本相关度排序 1.9 ms（10,000 部，token 命中排在子串命中前且不丢结果）；中文仍 8.0 ms 走 `LIKE` |
| 20,000 项网格 / 10,000 目录树（第十五步） | Chromium（可见浏览器，同前端构建） | 首屏 252–301 ms；卡片 DOM 20 个；树行 DOM 100–199 个；滚动 **60.3 fps**（p95 17.1 ms）；树展开 22–64 ms |
| WKWebView 前台复采（第二十步） | debug `.app` + `open` 启动 + `VITE_PERF_PROBE=1`（前台窗口） | 首屏 **1255 ms**（含 20k fixture 首扫把 20,000 条标 missing）；卡片 DOM **25 个**、树行 DOM 100 个；滚动冷 **56.1 fps** / 热 **60.2 fps**（p95 18.0 ms）；10,000 节点展开 232 ms（首次展开，含 JIT 冷启动）|
| 20,000 项（WKWebView 实机） | `comic-library /tmp/m3-perf-lib`（20,000 部 / 10,000 目录） | 首屏 585–1683 ms（含 fixture 首次扫描把 20,000 条标 missing）；卡片 DOM 25–36 个；树行 DOM 100–199 个（虚拟化生效；WKWebView 被遮挡时 rAF 被节流，帧率改由可见浏览器采样） |
| 查询基准（第十二步） | `cargo bench -p comic-library-core --bench query` | 10,000 部：全量列举 9.2 ms、裸文本 7.8 ms、复合语法 1.0 ms、目录范围 0.4 ms、打开并首次列举 7.7 ms；10,000 目录：目录树 8.8 ms（详见 `bench-results/library-query.json`） |

**M3 完成门槛**

- LIB-01~18、36 全部通过验收标准。
- 10,000 项库启动 ≤ 2 s，网格滚动 60 fps。
- 书库 ↔ 阅读器进度同步在 300 ms 内反映到 UI（已实测：阅读器写进度 → 本机通道通知 → 书库同步 + 刷新，通知到同步完成 2 ms）。

> 门槛中的性能与搜索语法项对应上方“M3 剩余”，未完成前 M3 不标记为已完成。

---

## M4 阅读器完整体验（P1）

| ID | 任务 | 对应功能 |
|---|---|---|
| M4-1 | 放大镜（矩形/圆形/圆环/尺寸与倍数/边缘翻转）✅ | READ-20 |
| M4-2 | 图像调整面板（亮度/对比度/伽马、低分辨率预览、全分辨率应用、逐条记忆、默认值）✅ | READ-19 |
| M4-3 | 缩略图流（`⌘F`、当前页居中高亮、点击跳页、懒加载 ±20；stripe/overlapped 两套预设 + 软件渲染降级开关，偏好持久化）✅ | READ-13 |
| M4-4 | 自动滚动（四方向、轴序策略、0.5–8× 速度、滚轮/快捷键暂停、到末尾停止、低性能禁用）✅ | READ-21 |
| M4-5 | 旋转（`r=` URL 参数、逐页覆盖 + 应用到全部页、持久化、放大镜/缩略图同步）✅ | READ-10 |
| M4-6 | 保存当前页 / 导出页码范围（原始分辨率、范围表达式、覆盖策略、进度可取消、磁盘空间预检）✅ | READ-22 |
| M4-7 | 上一部/下一部漫画（多选队列 + 同目录自然序推断 + 末页提示，`⇧⌘←` / `⇧⌘→`）✅ | READ-03 |
| M4-8 | 条漫模式（长图切片 2048 px + 无间距 + 滚动百分比 + 滚动时隐藏工具栏）✅ | READ-28 |
| M4-9 | 快捷键系统（录制编辑器 + 冲突/保留键位检测 + 按动作持久化，30 个阅读器动作）✅ | 07 第 5 节 |
| M4-10 | 文件问题面板与「跳过损坏页」（问题清单 + 脱敏原因 + 复制详情 + 占位交付）✅ | READ-30 |
| M4-11 | 性能打磨：跨页预取（有界并发 2）+ 解码缓存复用 + 编码并行（并发请求）+ WebP 评估（已启用为显式选项）✅ | 性能门槛 |
| M4-12 | 低性能模式（交付 -30%/关动画/禁用自动滚动）+ 设置面板分组（显示/图像/性能/阅读/快捷键）+ `image.scaling`/`image.vsync` ✅ | READ-19 渲染设置 |
| M4-13 | 阅读账本（每本累计打开次数 + 阅读秒数；15s 心跳、闲置 15 分钟不计时、退出前落库、书库按 hash 对账）✅（2026-10-01） | 03 第 6 节 / LIB-43 |

**M4 完成门槛**：READ-03、10、13、19、20、21、22、28、30 通过验收；性能指标不劣化。

**M4 完成证据（2026-09-26）**

| 检查项 | 命令 / 样本 | 结果 |
|---|---|---|
| Rust 全量 | `cargo test --workspace` | 481 通过（含 reader 19 / reader-core 54） |
| Rust 静态检查 | `cargo clippy --workspace --all-targets -- -D warnings` | 无警告 |
| 前端全量 | `pnpm -r test` | 147 通过（ui 18 / ipc 8 / library 46 / reader 75） |
| 前端类型与 lint | `pnpm -r typecheck`、`pnpm -r lint` | 4 个包全部通过 |
| IPC 类型生成 | `./scripts/gen-ipc.sh` | 60 个类型（新增导出/队列/问题/设置键）；无漂移 |
| 条漫验收样本 | `cargo test -p comic-reader -- --ignored slices_the_800x25000_acceptance_sample` | 800×25000 长图首/中/末切片 1600×2048/2096、25 片共用一份解码缓存 |
| 低性能模式验收 | `cargo test -p comic-reader -- --ignored low_performance_reduces_delivery_bytes_on_4k_page` | 4K 页交付 787,985 → 468,309 字节（-40.6%，≥20% 门槛） |
| 编码基准（WebP 评估） | `cargo bench -p comic-imaging --bench encoding` | 照片 JPEG 1.17MB/35.0ms vs 无损 WebP 1.34MB/15.7ms vs PNG 7.82MB；线稿 PNG 253KB vs WebP 53KB（`bench-results/imaging-encoding.json`） |
| 损坏页验收 | `cargo test -p comic-reader corrupt_page_is_reported_and_can_be_skipped` | 损坏页不崩溃 → 登记问题 → 跳过交付占位图 → 继续读下一页 |
| 导出验收 | `cargo test -p comic-reader-core export` | 5-6 两页原始分辨率（90×140）、同名跳过/覆盖、非法范围不写盘、取消无 `.part` 残留 |

---

## M5 书库进阶（P1）

| ID | 任务 | 对应功能 |
|---|---|---|
| M5-1 | 元数据编辑器（单条 + 批量、只写触碰字段、乐观锁、`edited` 扫描保护）🔸 部分：字段限于库内 20 列 | LIB-20 |
| M5-2 | 元数据写回（ZIP 原地重建 + 侧车/跳过、哈希重算且保留 id 与用户状态、审计日志、导出到目录）🔸 部分：`<Pages>` 索引待逐页表（哈希冲突的记录合并已由 M5-8 收口） | LIB-21 |
| M5-3 | 封面管理（设为封面页/自定义图片/拖放/重置 已完成；批量导出✅ `library_export_covers`：系列 期号.ext、重名序号、jpg/png/原图、最长边上限）🔸 部分：页选择器仍是页号输入、导出无进度条 | LIB-22, LIB-23 |
| M5-4 | Comic Vine 客户端（鉴权 ✅、限流 1200ms ✅、1s/4s/12s 重试 ✅、420/429 暂停 60s ✅、只填空默认 ✅；三步向导 UI ✅；Keychain、comic_vine_id 落库、标签类字段 🔸 待补） | LIB-24 |
| M5-5 | 重命名文件（模板引擎 ✅、六类状态 ✅、应用/撤销 ✅、IPC ✅；对话框 UI ✅；「上次未完成」提示入口 🔸 待补） | LIB-26 |
| M5-6 | 整理到文件夹（路径模板 ✅、新建目录 ✅、撤销 ✅、IPC ✅；对话框 UI ✅；空目录清理与同屏模式切换 🔸 待补） | LIB-27 |
| M5-7 | 归集到作者目录（作者/组织文件名解析、搜索结果上下文、两步向导、目标目录选择、预览/撤销） | LIB-45 |
| M5-7 | 拖拽排序与序号分配（含撤销）✅ | LIB-28 |
| M5-8 | 重复检测（分组 + 忽略 + 导出报告 + 记录合并）✅ | LIB-29 |
| M5-9 | 备份/恢复/修复/重建 + 损坏向导 + 维护锁 ✅（自动备份开关与「在访达中显示」待补） | LIB-30 |
| M5-10 | 库内文件夹操作（新建/重命名/删除，保持状态） | LIB-33 |
| M5-11 | ~~导出/导入漫画信息（`.ydb`）~~ **已移除**（2026-09-29 决定不做：core `ydb` 模块、3 条 IPC 命令、前端对话框与生成的 TS 类型整体删除） | LIB-31 |
| M5-12 | 导航状态恢复（2026-10-07 起含跨重启：`lastNavigationState` 快照 + 目录失效回退）与背景图 ✅（≥58 fps 背景验收待真机实测） | LIB-38, LIB-37 |
| M5-13 | 第三方阅读器集成 ✅ | LIB-34 |

**M5 完成门槛**：所有文件操作类功能必须有"真实文件系统"集成测试与撤销测试；LIB-20~33 通过验收。

---

## M6 打包发布与长尾（P1/P2）

| ID | 任务 | 说明 |
|---|---|---|
| M6-1 | DMG 打包 + 图标 + 启动画面 | `tauri build` + `bundle.targets = ["dmg"]` |
| M6-2 | 代码签名与公证（Developer ID + `notarytool`） | 见 `09` 第 5 节 |
| M6-3 | 自动更新通道（可选，签名校验） | INF-09 |
| M6-4 | i18n 完善（zh-CN/en，含所有错误文案）🔸 部分：框架 + 13 个错误 key + 书库外壳已迁移；其余 40 文件 / 718 行由 `scripts/i18n-baseline.json` 基线守卫（只降不升） | INF-06 |
| M6-5 | ~~托盘图标（书库）~~ **已移除**（2026-10-04 用户决定去掉系统状态栏图标；关闭窗口即退出） | LIB-35 |
| M6-6 | 统计面板 ✅（2026-10-01 重做视觉 + 阅读排行 TOP 10；2026-10-07 阅读统计增强：单本平均时长 / 完成率；20k 统计实测 28.5 ms，门槛 500 ms） | LIB-43 |
| M6-7 | 系统词典 / PDF 目录与文本选择 🔸 PDF 目录（READ-27 前半）✅ 2026-10-04：右侧目录面板 + 书签跳页；**文本选择与 `⌘D` 词典 2026-10-04 决定不做**（只有文字型 PDF 有文本层，与漫画定位不符，见 `docs/06` READ-23 / `docs/12` §6） | READ-23, READ-27 |
| M6-8 | Comic Vine 标签下载 | LIB-25 |
| M6-9 | 性能总攻（大库、大文件、连续滚动）🔸 核心层复测全绿（`bench-results/m6-perf-2026-09-27.json`）；网格帧率与 5 分钟内存待真机按下面的清单验收 | 性能门槛全绿 |
| M6-10 | 用户手册（首次启动引导 + 帮助文档） | 文档 |

**M6 完成门槛**：DMG 在未安装开发环境的 macOS 上可运行（签名+公证通过）；性能门槛全部达标。

---

## M7 服务器与 WebUI（P2）

| ID | 任务 |
|---|---|
| M7-1 | `apps/server`：axum 服务 + 库查询复用 + 端口/绑定设置 ✅（`comic-server`：`/api/ping`、`/api/library`、`/api/comics`；`serverBind`/`serverPort` 设置；3 条路由单测） |
| M7-2 | 图像与页面 HTTP 端点（复用 `comic://` 管线逻辑，抽公共 `PageService`）✅（`comic-desktop::page_service`：封面 / 页码 / 原样交付 / 按宽度重编码；`/api/cover/<id>`、`/api/page/<id>/<index>?width=`；书库的 `cover://` 也改走同一实现） |
| M7-3 | 进度回写端点 + 冲突策略 ✅（`GET/POST /api/progress`；页码取较大值、已读取或；`accepted`/`reason` 让客户端知道是否被采纳） |
| M7-4 | 配对码与会话安全 + 限流 ✅（6 位配对码 → `POST /api/pair` 换 32 字符 token；除 `/api/ping` 与 `/api/pair` 外都要 Bearer 或 `?token=`；会话 TTL 12h / 上限 8；API 240 次/10s、配对 5 次/60s，超限 429；`serverPairingRequired` 可关） |
| M7-5 | WebUI：`IpcAdapter` 抽象 + 网格 + 阅读器 ✅（`@comic-suite/ipc` 新增 HTTP 适配层；新包 `web/packages/web-ui`：配对 → 网格 → 阅读器 → 进度回写；服务器托管静态资源并做 SPA 回退；文案走 i18n 的 `web` 命名空间。组件复用：先用同一套 DTO + ui 原语，`ComicGrid`/阅读器跨包下沉记在待补） |
| M7-6 | 移动端手势（捏合、滑动翻页、滚动）✅（滑动翻页 + 点击左右分区 + 双击 1/2 倍 + 捏合缩放到 5 倍，判定逻辑抽纯函数并有单测；真机手感待验） |
| M7-7 | 服务器设置面板（IP/端口/二维码/连接数）✅（信息面板「服务器（手机阅读）」：绑定/端口/配对开关 + 局域网地址推断 + 本地生成二维码；连接数由 `GET /api/server` 暴露；桌面面板尚未轮询它） |

**M7 完成门槛**：手机浏览器完整闭环（浏览 → 阅读 → 进度回写 → 桌面继续）。

---

## M8 长尾功能（P2/P3）

| ID | 任务 |
|---|---|
| M8-1 | TAR/CBT 后端 ✅（`TarPageSource`：扫条目表只记偏移，`read_page` 按需 seek 读取；自然序 + 过滤 `__MACOSX`/非图片；单页上限与 zip 共用；`.tar.gz` 按扩展名仍走不支持提示） |
| M8-2 | EPUB（固定版式）后端 ✅（`EpubPageSource` 早已实现：container.xml → OPF → spine，固定版式与图片型按 spine 读图，可重排文本给出明确原因；本次补测确认 4 条用例通过） |
| M8-3 | 外部 7z/unrar 后备后端（可选开启）✅（`comic-archive::external`：PATH/常见目录找 `7z`/`7zz`/`7za`/`unrar`/`unar`，解到临时目录后按「目录即漫画」读，临时目录随来源释放；设置 `externalArchiveFallback` 默认关闭，阅读器每次打开前同步该开关；内置与外部都失败时报外部 stderr 摘要） |
| M8-4 | ~~从 YACReader 库导入~~ **不做**（2026-09-27 决定：不做老库迁移；`.ydb` 元数据包导入导出 M5-11 已于 2026-09-29 一并移除） |
| M8-5 | ~~封面包 `.clc` 打包/解包~~ **不做**（2026-09-27 决定：封面缓存本来就在 `.kwcomic/` 里随库目录搬；只拷漫画文件时不承诺带封面，交给目标机器重扫） |
| M8-6 | ~~章节模式（目录型漫画）~~ **不做**（2026-09-27 决定：手动场景用「阅读列表 + 上一部/下一部」已覆盖，自动识别目录型漫画的收益不足以支撑数据模型改动） |
| M8-7 | ~~Finder QuickLook 扩展~~ **不做**（2026-09-27 决定：需原生 Swift 目标 + 独立签名/公证链路 + 跨语言解码通道，收益仅"访达里可预览"；如将来要做，与 M6-1/M6-2 一起排期） |
| M8-8 | ~~无障碍完善~~ **不做专项**（2026-09-27 决定：键盘可达、aria 标签、`prefers-reduced-motion` 已在实现中随手落地；VoiceOver 逐项验收与 200% 缩放专项不投入） |

---

## 9. 并行与依赖建议

- M2 与 M3 在 M1 完成后可**并行推进**（两人/两个代理分别负责阅读器与书库）。
- M0 的 IPC 类型与协议骨架必须最先固定，否则两个应用会漂移。
- M5 的整理/重命名（M5-5/6）与维护（M5-9）建议同一人负责，二者共享事务与日志机制。
- 任何跨里程碑的接口变更（IPC 命令、DTO、DB 列）必须同步更新文档并跑 `scripts/gen-ipc.sh`。

---

## 10. 性能例外登记

### 10.1 核心层复测（2026-09-27，M6-9）

数据文件：`bench-results/m6-perf-2026-09-27.json`（criterion，`--measurement-time 2 --warm-up-time 1`）。

| 指标 | 门槛 | 实测 | 结论 |
|---|---|---|---|
| 10,000 项裸文本查询（中文 LIKE） | ≤ 150 ms（20k 口径） | 12.41 ms | ✅ |
| 10,000 项复合语法查询 | ≤ 250 ms（20k 口径） | 1.34 ms | ✅ |
| 10,000 项库打开到首个列表 | ≤ 2 s | 12.05 ms（不含 WebView） | ✅ |
| 扫描 2,000 文件 / 封面吞吐 | 封面 ≥ 20 张/s | 2,000 文件 417 ms；200 张封面 1.14 ms | ✅ |
| 冷翻页 4000×6000 → 1600×2400 | ≤ 400 ms | 134.45 ms | ✅ |
| 20,000 项统计 | ≤ 500 ms | 22.75 ms | ✅ |

### 10.2 真机（GUI）验收清单

这两项必须在**打开窗口**的环境里跑（依赖 Tauri WebView 与真实解码器），核心层基准无法替代：

1. **网格滚动帧率 ≥ 60 fps（10,000 项库）**
   ```bash
   ./scripts/build-apps.sh                     # 先构建独立版本（避免 dev server 干扰）
   VITE_PERF_PROBE=1 pnpm dev:library          # 或直接跑 target/debug/comic-library 并保证探针开启
   ```
   在探针输出里记录「热」那一轮的滚动帧率（`[perf] 热 … fps`）。若 < 60，先确认是否开着背景图与低性能模式，再记录样本数。
2. **连续翻阅 5 分钟内存 ≤ 1.5 GB（300 MB / 200 页）**
   用 `scripts/make-fixtures.sh` 生成大文件后，在阅读器里连续翻阅 5 分钟；用「活动监视器」记录峰值内存（或 `cargo run -p comic-reader` 时对进程 `footprint`）。记录峰值、是否出现页面错位或崩溃。

两项的实测数字回填到 `bench-results/m6-perf-2026-09-27.json` 的 `thresholds`（把 `measured` 与 `ok` 改掉），M6-9 才能标 ✅。

| 日期 | 指标 | 基线 | 实测 | 原因 | 批准 |
|---|---|---|---|---|---|
| — | — | — | — | — | — |
