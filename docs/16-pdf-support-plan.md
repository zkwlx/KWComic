# 16 · PDF 支持工作规划（pdfium）

> 状态：**规划**（2026-10-03）。上游结论见 `docs/12` §5 R1 与 §7.2 GAP-P0-6（spike 已在 macOS 验通）。
> 本文件是 PDF 正式接入的任务分解与口径来源；`docs/01` D8、`docs/04` §10、`docs/08` M2-14 里
> 「pdf.js / WebView 原生查看器」的旧写法已被本文件取代（相关段落已就地标注）。
>
> **进度（2026-10-03）**：D-PDF-2 与 P0 的 T1（`PdfPageSource` + 会话接入 + 按目标宽度渲染）、
> T3（缺库 / 加密 / 损坏的降级；**加密 PDF 弹密码框、错密码可重试**）、T4（书库扫描入库：
> 页数 + 封面；缺 pdfium 时跳过并计数）已落地。P1–P3 未开始（T2 目前是互斥串行化 + 每次渲染按需
> 重开文档，独立渲染线程留到 P4 与进程隔离一起评估）。
>
> **P1 验证（2026-10-03）**：双页 / 连续 / 平铺 / 放大镜 / 缩略图在 PDF 上都验证通过
> （截图回归新增 `reader-pdf-double` / `-continuous` / `-tile` / `-magnifier` / `-thumbnails`），
> 导出（READ-22）补上「无字节页」分支；1600 px 渲染实测 2–6 ms/页（预算 500 ms，fixture 内容简单）。
>
> **P0 T4 补强（2026-10-04）**：书库扫描 PDF 时一并把 **Info 字典入库**
> （`/Title`→`title`、`/Author`→`writer`、`/Subject`→`summary`、`/Keywords`→`genre`、
> `/CreationDate` 的年份→`year`；`PageSource::metadata()` + `metadata::merge_source_metadata`，
> ComicInfo.xml 优先、只补空字段，见 `docs/03` §4.4）。
>
> **P2 目录（2026-10-04）**：Outline 目录已落地 —— `PageSource::outline()` + pdfium 书签树、
> `SessionManager::outline()`（锁外读）、右侧「目录」面板（点击跳页、空状态、读取中）；
> 详规进 `docs/06` READ-27；截图基线 `reader-pdf-outline`。
>
> **P2 文本选择（`⌘D` 词典）：2026-10-04 决定不做**（只有文字型 PDF 有文本层，与漫画定位不符，
> 见 `docs/06` READ-23 / `docs/12` §6）。P3（三端打包）未开始，但**PDF 打包属于"分发才需要"**：
> 不带 `libpdfium.dylib` 的安装包会让 PDF 静默退化成"用系统程序打开"。

## 1. 为什么 PDF 要单独规划

Slint 版**没有 WebView**，Tauri 版那种「把字节交给系统/浏览器原生 PDF 查看器」的路子不存在；
PDF 页也不是「压缩包里的一张图片」——没有可直接抽取的页字节，只能**按目标尺寸渲染**。
于是它同时牵动四件事：动态库（获取/加载/打包/签名/许可）、渲染线程模型（pdfium 非线程安全）、
`PageSource` 抽象（要新增「直接渲染」能力）、书库扫描（PDF 目前被跳过）。其它格式都不涉及其中任何一项。

## 2. 现状（2026-10-03，实测）

| 环节 | 现状 | 位置 |
|---|---|---|
| 格式识别 | ✅ 认 `.pdf`（扩展名 + `%PDF-` 嗅探） | `crates/archive/src/filter.rs` |
| 书库扫描 | ❌ **跳过** PDF：只计数 + 日志，不入库（`summary.skipped_pdf`，界面会提示） | `crates/library/src/scan.rs` |
| 阅读器会话 | ❌ 打开 `.pdf` 明确报「需要 pdfium」 | `crates/reader/src/session/persist.rs` |
| pdfium 探测 spike | 🟡 已能动态加载 / 读页数 / 按目标宽度渲染 RGBA（1 项单测 + 真机） | `crates/app/src/reader/pdf.rs` |
| 动态库查找顺序 | `CS_PDFIUM_LIB` → `<data>/pdfium/` → 仓库 `vendor/pdfium/lib/` → 可执行文件同级 / `../Frameworks` | 同上 |
| 打开 PDF 的当前行为 | 探测 pdfium → 打日志（页数）→ **降级「用系统程序打开」** | `crates/app/src/reader/` |
| 打包 | ✅ **dylib + 许可随包（2026-10-09，0.1.99）**：`package.sh` 拷到两个 `.app` 的 `Contents/Frameworks/` 与 `Resources/licenses/pdfium-LICENSE.txt`，命中的是 `locate_library` 的 `../Frameworks` 一条；仍只取 macOS arm64 包（通用二进制 / 其它平台待办，见 `docs/12` GAP-P3-4） | `scripts/package.sh` |
| 数据 | PDF 的页数 / 封面 / 元数据在库里全是 0 或空 | `comic_info` |

spike 结论（`docs/12` GAP-P0-6）：`pdfium-render 0.9.4` + bblanchon/pdfium-binaries 预编译包
（实测 `156.0.8066`，`libpdfium.dylib` 7.3 MB，ad-hoc 签名）在 macOS arm64 可用；
**尚未做**的是「把 PDF 变成真正的会话」与三端打包。

## 3. 目标与非目标

**目标（P0）**

- 书库：PDF 正常入库（页数、封面、体积、缺失检测、重复检测、搜索/排序/标签/阅读状态与其它格式一视同仁），
  `skipped_pdf` 归零。
- 阅读器：PDF 是一等会话——单页/双页/连续、适配（整页/宽度/高度/原始）、缩放与旋转、书签、进度回写、
  最近列表、问题面板、缩略图，全部复用现有链路。
- 失败可解释：缺动态库 / 加密（要密码）/ 损坏 / 架构不符 → 明确提示，并保留「用系统程序打开」的降级。
- 分发：三端把 pdfium 随包带上，签名/公证与第三方许可清单齐全。

**非目标（明确不做）**

- PDF 写回（不把 ComicInfo.xml 写进 PDF）；注释/表单填写；OCR；流式重排电子书。

## 4. 关键设计决策

- **D-PDF-1 渲染器**：pdfium（`pdfium-render` + bblanchon 预编译包），不做 poppler/mupdf 备选；
  版本号与校验和固定后写进 `docs/12`，升级单独提交。
- **D-PDF-2 交付形态**：`PageSource` 增加**可选能力**（例如 `render_page_direct(page, target_w, rotation, filter)`
  → RGBA），PDF 走它；压缩包/目录格式仍走「读字节 → `imaging` 解码」。缓存键沿用 `docs/04` §7 的规则，
  但必须**多带 pdfium 版本**（同一页不同渲染器版本结果会变）。
- **D-PDF-3 线程模型**：pdfium 不是线程安全的 → 库实例固定在**单个渲染线程**，不跨线程共享；
  渲染任务可取消、有预算；P1 用 `catch_unwind` 兜 panic，P4 再评估**独立子进程**（崩溃不带走主进程）。
- **D-PDF-4 尺寸与预算**：用 pdfium 的点尺寸 × 目标 DPI 得到像素尺寸，再套 `docs/04` §5.2 的目标尺寸规则
  （按目标渲染而不是「整页解码再缩」），超大图拒绝口径沿用 `docs/04` §5.2。
- **D-PDF-5 字体**：只用 bblanchon 包自带的字体资源，不依赖系统字体，保证三端渲染一致。
- **D-PDF-6 文本层与目录**：P2 用 pdfium 的 text page / outline API；无文本层或复杂版式（竖排等）
  降级为图片页，菜单项禁用并说明原因（对应 `docs/01` 的 READ-27，详规本期补进 `docs/06`）。
- **D-PDF-7 许可**：pdfium 本体 BSD-3，随包附 `licenses/`（freetype/icu/libjpeg-turbo/libpng/openjpeg/zlib/abseil…）；
  `pdfium-render` 自身 MIT/Apache-2.0。CI 断言清单与 dylib 版本一致。

## 5. 分期计划

### P0 打通「能读、能入库」（预估 3–5 天）

| 任务 | 交付 |
|---|---|
| T1 `PdfPageSource` + 会话接入 | 页数、单页翻页、旋转；书签/进度回写复用 `reader-state.db` |
| T2 渲染线程 | 单线程 pdfium worker（任务队列 + 取消 + 预算），失败返回结构化错误 |
| T3 降级与错误 | 缺库/加密/损坏各自的用户文案；加密支持输入密码；一律可「用系统程序打开」 |
| T4 扫描入库 | `scan.rs` 不再跳过 PDF：页数、体积、封面（第 1 页小图）、缺失检测、重复检测 |

**验收**：200 页 PDF 首屏 ≤ 1 s、翻页 ≤ 500 ms（沿用 `docs/08` M2 门槛）；按目标尺寸渲染，
单页峰值内存 ≤ 64 MB；PDF 入库后 `skipped_pdf = 0` 且封面正确；加密 PDF 提示后不崩；
缺 dylib 时降级路径可用（`docs/12` GAP-P0-6 的既有降级行为不能丢）。

### P1 阅读体验对齐（预估 2–3 天）

- 连续滚动 / 双页 / 瓦片缩放的 PDF 路径；放大镜对 PDF 走「按目标尺寸重渲染」或局部重渲染（`docs/06` READ-20）。
- 缩略图流与预取（小目标宽度 + 低质量参数），滚动时不逐帧排队。
- **验收**：PDF 与 CBZ 的翻页体验差异在可接受范围；瓦片放大不糊、无错位；预取有上限、可取消。

### P2 目录与文本（预估 3–5 天，对应 READ-27）

- ~~补 `docs/06` 的 READ-27 详规~~ ✅（2026-10-04，R16 新增目录 + 文本选择详规）。
- ~~Outline 目录跳转~~ ✅（2026-10-04：pdfium 书签树 → 右侧目录面板 → 点击跳页；`fixtures/sample-comic-toc.pdf`）。
- ~~文本层选择 + `⌘D` 系统词典~~ **2026-10-04 决定不做**（收益集中在文字型 PDF，与漫画定位不符；
  详见 `docs/06` READ-23 状态块与 `docs/12` §6）。
- **验收**：`docs/06` READ-27 详规的目录验收（跳页、空状态、层级 / 页码）；
  文本选择部分不再验收（决定不做）。

### P3 打包与分发（预估 2–4 天）

- macOS：✅ **已做（2026-10-09，0.1.99）**——`libpdfium.dylib` 拷进 `Contents/Frameworks`、
  许可进 `Resources/licenses/`（`package.sh`）；本实现按**绝对路径 dlopen**（`locate_library`），
  不需要 `@rpath`；dylib 自带 ad-hoc 签名（`codesign -v` 通过）。**仍待办**：Developer ID
  签名 + 公证（整个 `.app` 目前未签名，见 `docs/09` §5.2）、通用二进制 / Windows / Linux 包。
- Windows：`pdfium.dll` 与 exe 同目录；Linux：`libpdfium.so` + `$ORIGIN` rpath。
- CI：dylib 版本/校验和/架构断言 + 许可清单齐全。
- **验收**：三端打开 PDF fixture 渲染正常；`codesign --verify` / `spctl` 与 `hdiutil verify` 通过。

### P4 后续评估（不做承诺）

独立进程隔离、多文档标签、PDF 注释、加密 PDF 的密码记忆。

## 6. 风险与对策

| 风险 | 影响 | 对策 |
|---|---|---|
| 动态库体积（约 7.3 MB/架构） | 安装包变大 | 只带目标架构；DMG 压缩；必要时裁剪 |
| 签名 / 公证 | Gatekeeper 拦、打不开 | dylib 单独签名 + 公证；`@rpath` 与加载失败降级 |
| pdfium 非线程安全 / 原生崩溃 | 阅读器直接崩 | 单线程 worker + `catch_unwind`；P4 评估子进程 |
| 「无字节页」改变缓存语义 | 缓存污染、重复渲染 | 缓存键加 pdfium 版本与渲染参数（D-PDF-2） |
| 许可合规 | 分发风险 | 随包 `licenses/` + CI 断言（D-PDF-7） |
| 三端取包不一致 | 渲染差异、回归难复现 | 固定版本 + 校验和，写进 `docs/12` |

## 7. 与其它文档、代码的关系

- 规格：`docs/01` FMT-05 / D8（已改为 pdfium）与 READ-27（详规已进 `docs/06` R16）、`docs/04` §10（已重写）、
  `docs/06` READ-20（放大镜）与 READ-23（词典）。
- 现状记录：`docs/12` §5 R1、§7.2 GAP-P0-6（spike 细节、打包清单）。
- 里程碑：`docs/08` M2-14（Tauri 时代的 pdf.js 计划，已标注被本文件取代）。
- 代码入口：`crates/app/src/reader/pdf.rs`（spike）、`crates/library/src/scan.rs`（跳过 PDF）、
  `crates/reader/src/session/persist.rs`（拒绝 PDF）、`crates/archive/src/filter.rs`（格式识别）。

## 8. 起手第一步（建议）

1. 先把 D-PDF-2 的「直接渲染」能力定稿并写进 `docs/04` §2（`PageSource` 抽象）——这是后续所有任务的地基，
   会同时影响缓存、预取、会话三处接口。
2. 用脚本生成 PDF fixture（多页 / 加密 / 损坏三种），纳入 `fixtures/` 既有生成流程。
3. 写 `PdfPageSource` + 会话接入的最小闭环（读页数 → 渲染当前页 → 翻页 → 进度回写），
   按 P0 验收标准做性能采样，再决定是否继续 P1/P2。
