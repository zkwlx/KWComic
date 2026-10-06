# 17 对标开源漫画应用的能力差距梳理

> 盘点日期：2026-10-05。**本文只做梳理，不改变任何规格**：确定要做的项目按 `10-agent-workflow.md`
> 的流程先落到 `docs/01` 的优先级总表与 `docs/05`/`docs/06` 的条目，再开工。
>
> 口径：只列「同类应用普遍提供、我们尚无」的功能，按**与本项目范围（本地库 + 本地阅读器、macOS 优先）
> 的契合度**分三档。现状证据来自 `docs/05`/`docs/06` 的「已实现 / 仍待补」段与源码 `rg`（§5 有复现命令）；
> `docs/12` 的 ❌/🟡 清单有历史漂移（它对照的是已退役的 Tauri 版），以 `05`/`06` 的最近更新段为准。

---

## 1. 对标对象

| 应用 | 形态 | 参考价值 |
|---|---|---|
| **YACReader / YACReaderLibrary**（本项目的对标基线） | C++/Qt 桌面 + 可选服务器 | 阅读器交互、库结构、书签/阅读列表语义 |
| **Komga** | JVM 服务器 + Web 阅读器 | 元数据抓取（ComicVine/Metron）、系列/卷模型、书签、全库管理 |
| **Kavita** | .NET 服务器 + Web 阅读器 | 同上 + CBL 阅读列表导入、阅读统计、设备推送 |
| **Calibre** | Python 桌面 | 库管理标杆：虚拟库/保存搜索、批量元数据、设备同步 |
| **Mihon（Tachiyomi 后继）** | Android | 阅读体验：条漫/裁边/拆页、无痕阅读、阅读时长统计、备份 |
| **ComicRack / CDisplayEx / Perfect Viewer** | 桌面 / Android | 智能列表、自动裁边、加密压缩包、双页拆分 |

## 2. 我们已经做到的（对照基线）

读/库主链路都已闭环，且部分能力超过 YACReader：

- **格式**：CBZ/ZIP、CBR/RAR、CB7/7Z、CBT/TAR、目录、PDF（pdfium）、EPUB（固定版式）；
  嵌套压缩包与外部 7z/unrar 后备可选。
- **阅读器**：单页/双页/连续/平铺、条漫（缺纵向切片）、RTL、封面单页、逐页旋转、
  适配四模式、缩放、放大镜、自动滚动、缩略图条、图像调整、3 槽书签、进度恢复、
  磁盘交付缓存、低性能模式、问题页报告、导出页/范围。
- **书库**：多库、增量扫描、内容哈希去重、ComicInfo 解析/编辑/写回、封面（自定义/封面页/导出/缓存）、
  网格 + 列表视图、文件夹树 + 面包屑 + 导航栈、标签/阅读列表/收藏、搜索语法 + 预设、
  12 种排序、整理/重命名（预览 + 撤销）、重复文件管理、备份/恢复/修复/重建、统计页、
  文件监听自动入库、拖拽导入、第三方阅读器集成、i18n（zh/en）、DMG 打包。

## 3. 差距清单

### 3.1 第一梯队：同类应用里高频使用，且落在我们的范围内

| # | 功能 | 谁在用 | 我们的现状（证据） | 价值 | 粗估成本 | 落点 |
|---|---|---|---|---|---|---|
| 1 | **在线元数据抓取接线**（ComicVine 三步向导：选卷 → 选期 → 批量写入/下封面） | ComicRack、Komga、Kavita、Calibre；我们自己的 `LIB-24/25` 早已规划 | ✅ **已接线（2026-10-05，0.1.63）**：右键「元数据 → 从 Comic Vine 获取…」，三步向导 + 期号自动匹配 + 可选下载自定义封面；仍待补卷/期号封面缩略图、`comic_vine_id` 落库 | —— | —— | `docs/05` LIB-24 |
| 2 | **系列 / 卷 分组浏览 + 系列详情页**（把「一本一卡」升级为「系列 → 卷」两层，系列页显示缺卷/已读进度） | Komga、Kavita 的核心模型；Calibre 的 series 列；ComicRack 的书库视图 | ✅ **第一版已落地（2026-10-06，0.1.71）**：侧栏「系列」分区（`series_summaries()` 聚合：系列名 + 卷数 + 已读），点系列 = `series:"名字"` 过滤网格（复用现有卡片/排序/封面）；**缺卷提示已补（0.1.76）**：ComicInfo `Count` > 已有卷数时侧栏角标显示「缺 N」；仍待补系列详情页头部（进度条/封面墙） | —— | —— | `docs/05` LIB-11 |
| 3 | **「继续阅读 / On Deck」首屏入口**（打开库即见最近在读的 3 部 + 进度，可直接续读；可选封面背景） | Komga「On Deck」、Kavita 首页、YACReader 首页横幅；`docs/05` LIB-17 规格里写了「顶部横幅」、LIB-37「背景图」 | ✅ **横幅已落地（2026-10-05，0.1.64）**：最近在读 3 部（封面 + `第 N / M 页` + 进度条）、点击续读、`✕` 关闭并按库记忆、「显示」菜单可再开；❌ 封面背景层（LIB-37）未做 | —— | —— | `docs/05` LIB-17 / LIB-37 |
| 4 | **智能列表 / 保存的搜索**（把 `rating>=4 AND read:false` 这类查询存成侧栏条目，随库实时刷新） | Calibre 的虚拟库 + 保存搜索、ComicRack 的 Smart Lists；Komga 也有「read lists / collections」的组合视图 | ✅ **已落地（2026-10-05，0.1.65）**：「编辑 → 智能列表…」保存当前搜索（库内设置 `smartLists`，同名覆盖），侧栏「智能列表」分区点击即回到该筛选，对话框可删除；仍待补拖拽排序与导入/导出 | —— | —— | `docs/05` LIB-10 |
| 5 | **瓦片交付 + 长图纵向切片**（高倍放大不糊；条漫超长页不整页降采样） | Komga/Kavita 的 Web 阅读器都按瓦片交付；YACReader 高倍缩放也走裁剪 | `docs/12` R3 ❌：应用管线用「像素预算裁剪」替代切片；`docs/15` R2 删掉旧 `render_tile*` 后，切片要在 `reader/pages/pipeline.rs` 重做 | 超高清扫描页（4000×6000+）放大清晰度的直接短板 | 中（裁剪 + 切片缓存 + 过期判定） | `docs/12` R3、`docs/06` READ-28 段 |
| 6 | **快捷键自定义 + 冲突检测** | YACReader、Calibre、Komga/Kavita 的 Web 阅读器都可改键 | `docs/07` §5 明确「所有快捷键可在设置中修改」，但 Slint 版只落地了固定表（`docs/12` §2「用户覆盖与冲突编辑器未做」）；设置面板也没有入口 | 高频用户的第一诉求；规格里已经承诺 | 中（编辑器 UI + 配置持久化 + 冲突校验） | `docs/01` INF-08、`docs/07` §5 |
| 7a | **元数据字段补全**（Age Rating/Language/Imprint/Format/Color/Month/Day/Story Arc/Characters/Teams/Locations/Main Character/Review/Tags/Series Group 入库） | Komga/Kavita 的元数据面板、Calibre 的字段集、ComicRack 的 ComicInfo 全字段 | `docs/05` LIB-20「仍待补」列着这些字段未入库（schema 0015 未建、编辑器未显示、**Comic Vine 抓回来的** characters/teams/locations/storyArc 本地没有列可存） | 元数据编辑器的完整性；也让抓取结果能落到本地库 | 中（migration + 读/写/回写 + 编辑器） | `docs/05` LIB-20、`docs/03` §4 |
| 7b | **文件名启发式预填 series/number** | Komga/Kavita 从文件名解析系列/卷/章；Calibre 也从文件名猜 | ✅ **已落地（2026-10-05，0.1.66）**：`第03巻`/`第12話`/`v03`/`Vol.2`/`#7`/结尾数字 + 括号组清洗，只补空字段、没有编号就不猜 | —— | —— | `docs/05` LIB-03 |
| 8 | **定时 / 启动时自动扫描** | Komga 定时扫描、Kavita 定时任务、Mihon 定时更新；`docs/05` LIB-03 的触发表 | ✅ **已落地（2026-10-06，0.1.74）**：打开库静默增量（`updateOnStartup`，默认开）+ 分钟级看门狗（`scanSchedule = off/interval/daily`，interval 默认 60 分钟、daily 默认 03:00，纯函数单测覆盖）；设置面板可自定义间隔（5–1440）与每日时刻（HH:MM） | —— | —— | `docs/05` LIB-03 |

### 3.2 第二梯队：常见、值得按需排期

| # | 功能 | 谁在用 | 我们的现状 | 备注 |
|---|---|---|---|---|
| 9 | **自动裁白边 / 跨页拆分** | Mihon「Crop borders / Split wide pages」、Perfect Viewer、CDisplayEx | 无（`rg 'crop'` 仅命中无关代码）；只有「宽页独占一屏」的排版启发式 | 扫描件常见；拆分需要逐页宽高比 + 图像切分，落 `imaging` |
| 10 | **无痕阅读**（本次不写进度/统计） | Komga「Incognito」、Mihon「Incognito」 | 无（`rg 'incognito|无痕'` 为空） | 试读/回顾时不想污染进度；实现=会话级开关 |
| 11 | **命名书签 / 无限书签位** | Komga、Kavita 的书签与批注 | 只有 3 个快捷书签位（对齐 YACReader） | 漫画场景需求低；PDF/EPUB 的批注可一并考虑 |
| 12 | **阅读统计增强**（连续阅读天数、单本平均时长、完成率、按系列的进度） | Mihon 的统计页、Kavita 的阅读记录 | 统计页已有总量/分布/最近 30 天；阅读账本（`reading_seconds`/`open_count`）已落库 | 数据都在，纯聚合 + 图表 |
| 13 | **翻页过渡动画**（淡入/滑动，低性能模式可关） | Mihon、CDisplayEx、部分 Web 阅读器 | 无；只有预取保证「无白屏闪烁」（`docs/06` 验收标准） | 纯 UX；Slint 侧实现成本可控 |
| 14 | **最近列表增强**（单条移除 / 重新定位） | YACReader、Komga 的「继续阅读」条目管理 | `docs/12` GAP-P2-7 🟡：core 只有 `recent`/`clear_recent`，缺写入口 | 小缺口，顺手可补 |
| 15 | **损坏库启动向导**（打开失败 → 修复 / 从备份恢复 / 重建） | Komga/Kavita 的库修复流程；YACReader 的库重建 | `docs/12` 🟡：「恢复走已打开库的 `restore_backup`」，`maintenance::restore_library`（不依赖 store）已就绪但没有 UI | core 都写好了，差一个对话框 |
| 16 | **加密压缩包（RAR/ZIP）密码输入** | Perfect Viewer、CDisplayEx | 只有加密 PDF 会弹密码框（`docs/16` P0 T3）；ZIP/RAR 加密走「报错跳过」 | 少见但真实存在；RAR 需要 `unrar` crate 的密码 API |
| 17 | **多窗口同时阅读**（并排比对两本） | Calibre 可开多个阅读窗口 | 两个应用都是单窗口 | 架构上要允许 `App` 多实例；成本中等 |
| 18 | **阅读进度便携导出 / 导入**（JSON，含进度/评分/标签/书签） | Mihon 的 `.tachibk` 备份、Komga 的 API 导出 | 有库级 DB 备份，但没有「跨机器搬家」的轻量格式 | 也为未来多设备铺路 |
| 19 | **逐书阅读设置覆盖**（某本固定 RTL + 双页 + 裁边） | Mihon 的「每部漫画单独设置」 | `SessionState`（版式/旋转/滤镜）已按内容哈希持久化，但设置面板里没有「只对本书生效」的显式入口 | 半成品，补 UI 即可 |
| 20 | **目录树右键「更新此文件夹 / 设为根」** | Calibre 的库子集视图、YACReader 的目录操作 | `docs/12` R12：都未做，原因与做法已写明 | 低优先，但方案已备 |
| 21 | **宽页落库 + 手动标记跨页** | Komga/Kavita 的 `isDoublePage` 元数据 | `docs/12` R11 第②步：启发式已做，`page_index` 落库与手动纠正未做 | 顺带省掉每次打开的尺寸探测 |
| 22 | **CBL / CSV 阅读列表导入导出** | Kavita、ComicRack（`.cbl` 是跨界阅读顺序的事实标准） | 只有应用内阅读列表（手排 + ◀/▶ 调整） | 用户之间分享阅读顺序时有用 |
| 23 | **阅读器设置补全**（语言 / 单实例 / 启动行为 / 放大镜默认值 / 主题编辑器 / 鼠标模式） | YACReader 的设置项分组；`docs/06` 已列出 | `docs/06` R5 段「仍待补」逐项在案 | 都是小项，适合批量收口 |

### 3.3 第三梯队：同类应用常见，但与「非目标」冲突（记录在案，不再重复讨论）

`docs/01` §2 已明确不做，这里只标注对标对象，避免下次又提：

- **服务器 / WebUI / OPDS / 手机端连接**（Komga、Kavita、YACReaderLibraryServer 的核心卖点）——
  `LIB-40/41` 已决定不做；若将来要做，最省的是把 `comics`/进度做成只读 HTTP API。
- **在线漫画源聚合 / 订阅更新**（Mihon）—— 产品定位是本地库。
- **云同步 / 账号 / 多用户与权限 / 社交**（Komga、Kavita）—— 非目标。
- **Kobo / Kindle 推送、格式转码、Send to device**（Calibre、Komga Kobo sync、Kavita Send to Kindle）—— 非目标。
- **从其他管理器导入**（YACReader `.ydb`、Calibre、Komga 导出）—— `LIB-42` 已决定不做 `.ydb`。
- **重复页检测 / 页级哈希**（Komga）—— 我们有文件级重复管理，页级价值低。
- **VoiceOver / 200% 缩放专项**（Inf-10）—— 已决定不投入。

## 4. 建议的推进顺序

按「性价比 × 依赖关系」排，前四项都能在一到两个迭代内闭环：

1. ~~**ComicVine 接线**（#1）~~ ✅ 已完成（0.1.63）；顺带让 #7 的字段有落点。
2. ~~**继续阅读横幅 + 智能列表**（#3、#4）~~ ✅ 均已完成（0.1.64 / 0.1.65）。
3. **元数据字段补全 + 文件名启发式**（#7）—— 决定抓取结果能存多少；`docs/03` §4 的 schema 是现成的目标。
4. **系列 / 卷分组视图**（#2）—— 结构性改动最大的一项，建议单独一批做（先做只读聚合，再做系列页）。
5. **瓦片交付 + 长图切片**（#5）—— 阅读质量短板；`docs/12` R3 有现成方案，先在应用管线里做切片与缓存。
6. **快捷键自定义**（#6）、**定时扫描**（#8）、以及 3.2 里的小项按需穿插。

## 5. 执行进度（2026-10-06 收口）

> 本轮的落地情况（每条都在 CHANGELOG 有对应版本）：
>
> | 条目 | 状态 |
> |---|---|
> | #1 ComicVine 接线 | ✅ 0.1.63（三步向导；隐私提示 0.1.67、Keychain 0.1.68） |
> | #2 系列 / 卷视图 | ✅ 0.1.71 系列分区 + 0.1.76 缺卷提示；❌ 仅剩系列详情页头部（封面墙/总进度条） |
> | #3 继续阅读横幅 | ✅ 0.1.64 |
> | #4 智能列表 | ✅ 0.1.65 |
> | #7a 元数据字段补全 | ✅ 0.1.69 入库 + 0.1.70 编辑器 8 字段（其余 9 个只入库） |
> | #7b 文件名启发式 | ✅ 0.1.66 |
> | #8 启动时 / 定时扫描 | ✅ 0.1.74 + 0.1.75（间隔/时刻可自定义） |
> | 第二梯队：最近列表移除 / 重新定位 | ✅ 0.1.72 · 0.1.73 · 0.1.78 |
>
> **还没做、且都是「整轮工作」的**（每项开工前先读对应文档的验收口径）：
>
> 1. **#5 瓦片交付 + 长图纵向切片**（P1）
>    - 现状：整页交付 + 像素预算降采样；基准已留档
>      `bench-results/p3-3-20261006-183025.txt`（4K 页 81.2 ms / 纯 resize 22.0 ms / 页头探测 19.6 µs）。
>    - **代码级现状（2026-10-06 复核）**：`RenderSpec.viewport` 是**目标框**——管线把整页
>      `fit` 进 `viewport × zoom × scale` 后再套像素预算，`RenderKey` 里没有「源图区域」；
>      放大镜复用的就是这条路径（`viewport = 镜片尺寸`、`zoom = 镜片倍数`），
>      所以 4K 页放大后必然偏软（整页被缩到镜片×倍数再裁剪）。
>    - 第一步（可独立验证）：给 `RenderSpec` / `RenderKey` 加 `region: Option<(x, y, w, h)>`
>      （**源图像素**、旋转/滤镜之后的坐标）+ `pipeline.rs` 第 5 步前「先裁后缩」；
>      **第一个消费者用放大镜**（镜片中心 → 页面矩形）；验收 = 单次交付像素从
>      「整页缩到镜片×倍数」降到「镜片 × 设备像素比」，并用已留档基准对比耗时/像素量。
>    - 第二步：连续/条漫模式按滚动位置请求切片并在 Slint 侧拼接/占位；截图与 `reader_flow` 回归。
>    - 风险：改的是翻页主路径，禁止「半接线」——两步要么同轮完成，要么第一步以单测 + 基准收口。
> 2. **#6 快捷键自定义 + 冲突检测**（P1）
>    - 现状：裸键走 `.slint` 的 `KeyBinding`、⌘ 组合走原生 `MenuBar`，都是静态表；
>      设置里 `shortcuts` 字段与 `validate_shortcuts` 已有，但没有编辑器和生效路径。
>    - 建议：先把阅读器裸键改成 Rust 侧「按键 → 动作」映射（Slint 只上报按键文本），
>      再做编辑器 UI + 冲突检测；⌘ 组合受 macOS 原生菜单限制（`docs/12` R8），可先只覆盖裸键。
> 3. **第二梯队剩余**：系列详情页头部、损坏库启动向导、加密 RAR/ZIP 密码、多窗口、裁边/拆页、
>    CBL 导入、逐书阅读设置覆盖、阅读统计增强、阅读进度便携导出等——按需取用，各自独立成轮。

## 6. 证据命令

```bash
# ComicVine 已有实现、只差接线
rg -n "search_volumes|apply_comicvine_issue" crates/library/src/comicvine.rs
rg -n "comicvine" crates/app/src --glob '*.rs'        # 空 = UI 未接

# 系列视图 / 智能列表 / 继续阅读横幅 / 无痕 / 裁边 / 拆分 / 定时扫描 / 快捷键自定义：全部为空
rg -n "系列视图|按系列分组" crates/app/src crates/app/ui
rg -n "保存搜索|smart.?list|saved.?search" crates/app/src crates/app/ui -i
rg -n "on-deck|continue-reading|continueReading|继续阅读横幅" crates/app -i   # 空 = 没有横幅组件
rg -n "incognito|无痕" crates --glob '*.rs' -i
rg -n "crop|split.?page" crates/imaging/src crates/app/src/reader -i
rg -n "scan.schedule|updateOnStartup|dailyTime" crates apps --glob '*.rs'
rg -n "ShortcutEditor|shortcut.*edit" crates/app/src crates/app/ui

# 规格里已经写下的「仍待补」
rg -n "仍待补|未做" docs/05-library-features.md docs/06-reader-features.md
```
