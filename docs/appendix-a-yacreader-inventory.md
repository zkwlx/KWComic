# 附录 A：YACReader 功能与实现盘点（证据）

> 本附录用于**追溯需求来源**：本项目的功能清单来自对 YACReader 源码的盘点。
> 参考源码位置：`/Users/zkw/ai/Comic/yacreader`（GPL-3.0，**只读参考，禁止复制代码**）。

---

## A.1 仓库事实

| 项目 | 值 |
|---|---|
| 仓库 | `https://github.com/YACReader/yacreader` |
| 许可证 | GPL-3.0（作者 Luis Ángel San Martín） |
| 默认分支 | `develop` |
| 版本 | 10.3.1（`VERSION` 文件） |
| 盘点时最新提交 | `26b8a7a2`，2026-09-20，*Fix scrolls resets while a file is being loaded* |
| 仓库体积 | 约 66 MB（.git 约 81 MB，工作区约 157 MB） |
| 语言 / 构建 | C++20 + Qt 6.9+ + CMake（`INSTALL.md`、`AGENTS.md`） |
| 源码规模 | 约 607 个 `.cpp/.h/.mm` 文件 |
| 国际化 | 13 种语言：en、es、de、fr、it、ko、nl、pt、ru、tr、zh_CN、zh_HK、zh_TW |

---

## A.2 模块结构（对应我们的设计）

| YACReader 目录 / 目标 | 作用 | 本项目对应 |
|---|---|---|
| `YACReader/` | 阅读器应用（Qt Widgets + QML） | `apps/reader` + `web/packages/reader-app` |
| `YACReaderLibrary/` | 书库管理应用 | `apps/library` + `web/packages/library-app` |
| `YACReaderLibraryServer/` | 无界面服务器（供移动 App） | `apps/server`（M7） |
| `YACReaderLibrary/server/` | 内置 HTTP 服务（WebUI + 移动端） | `apps/server`（M7） |
| `common/` | 共享模型（Comic、ComicDB、Folder、Bookmarks、PDF、EPUB 索引、设置） | `crates/core` + `crates/library` |
| `compressed_archive/` | 解压后端（7zip / unarr / libarchive） | `crates/archive` |
| `image_processing/` | 缩放与重采样（Lanczos 等） | `crates/imaging` |
| `custom_widgets/` | 自定义控件 | `web/packages/ui` |
| `shortcuts_management/` | 快捷键管理 | `crates/core` + UI 的 ShortcutEditor |
| `YACReaderLibrary/comic_vine/` | Comic Vine 抓取（卷/期检索、封面、标签） | `crates/metadata`（Comic Vine 客户端） |
| `YACReaderLibrary/organize_files/` | 重命名/整理（含日志与撤销） | `crates/library::organize` |
| `YACReaderLibrary/db/` | 数据库（模型、查询、搜索） | `crates/library` |
| `YACReaderLibrary/qml/` | 网格/信息面板的 QML 视图 | `web/packages/library-app` |
| `common/themes`、`YACReader/themes` | 主题（JSON + 编辑器） | `07` 的主题系统 |
| `third_party/`（QsLog、QtWebApp、KDToolBox、QrCode） | 日志、HTTP 服务、二维码 | `tracing`、`axum`、`qrcode` crate（按需） |
| `dependencies/`（7zip、openssl、pdfium、poppler、unarr） | 预编译依赖 | 用纯 Rust 后端替代（见 `04`） |

---

## A.3 数据库结构（摘自 `YACReaderLibrary/db/data_base_management.cpp`）

**表清单**：`comic_info`、`folder`、`comic`、`db_info`、`label`、`comic_label`、`reading_list`、`comic_reading_list`、`default_reading_list`、`comic_default_reading_list`。

**`folder` 字段**：`id, parentId, name, path, finished, completed, numChildren, firstChildHash, customImage, manga(废弃), type(0 comic/1 manga/2 western manga/3 webcomic/4 4koma), added, updated`。

**`comic` 字段**：`id, parentId, comicInfoId, fileName, path`。

**`comic_info` 字段（要点）**

- 内容/元数据：`title, coverPage, numPages, number, isBis, count, volume, storyArc, arcNumber, arcCount, genere, writer, penciller, inker, colorist, letterer, coverArtist, date, publisher, format, color, ageRating, synopsis, characters, notes, editor, imprint, teams, locations, series, alternateSeries, alternateNumber, alternateCount, languageISO, seriesGroup, mainCharacterOrTeam, review, tags`
- 身份：`hash`（UNIQUE，注释明确写：*sha1 前 512 KB + 文件大小*）、`comicVineID`
- 用户状态：`edited, read, hasBeenOpened, rating, currentPage, bookmark1..3, brightness, contrast, gamma, lastTimeOpened, lastTimeRead(未列)`
- 封面：`coverSizeRatio, originalCoverSize, usesExternalCover, lastTimeCoverSet, lastTimeMetadataSet`
- 滤镜：`imageFiltersJson, lastTimeImageFiltersSet`
- 类型/时间：`manga(废弃), type, added` —— YACReader 的 `FileType`（含目录继承与 `type:manga` 搜索）。**我们不实现（2026-09-27 决定）**：阅读方向是用户设置，类型只承担标签/搜索/统计，见 `docs/05` LIB-12。

> 我们的 schema（`03`）与上述字段一一对应，仅做规范化（snake_case、把 brightness/contrast/gamma 与 imageFiltersJson 合并为 `image_filters`、增加相对路径与 `size/mtime` 字段）。例外：`manga(废弃)` 与 `type` 不落地（YDB 导入已于 2026-09-29 取消，这条只是历史对照）。

---

## A.4 格式与后端

`INSTALL.md` 与 `AGENTS.md` 明确：

- 解压后端：`7zip`（Windows/macOS 默认，7z 支持最好、支持 RAR5）、`unarr`、`libarchive`（Linux 默认）；通过 `-DDECOMPRESSION_BACKEND=` 切换。
- PDF 后端：`pdfium`（Windows）、`pdfkit`（macOS，直接用系统 PDFKit）、`poppler`（Linux）、`no_pdf`。
- 图片扩展名（`common/comic.cpp`）：`jpg, jpeg, png, gif, bmp, webp`（另有 EPUB 页面索引支持：`common/epub_page_index.h`）。
- 页序与跨页：`common/comic.cpp` 内含自然排序（`qnaturalsorting`）与"`1011.jpg` 视为 10-11 跨页"的启发式注释。

---

## A.5 阅读器功能清单（源自界面字符串与变更日志）

**打开与文件**：打开漫画、打开文件夹/图片文件夹、打开最近（含清空）、上一部/下一部漫画、新实例、拖放、无参数时提示"按 O 打开"。

**阅读模式**：单页、双页（含"封面作为单页"）、双页漫画模式（RTL）、双页左右偏移、连续滚动、连续模式选项（禁用平滑滚动、禁用滚轮翻页、单步滚动翻页）。

**适配与缩放**：适配高度、适配宽度、整页适配、原始尺寸、缩放滑杆、`+`/`-` 缩放、重置缩放、捏合与 `⌘滚轮` 缩放（10.2.0 新增）。

**翻页与导航**：上一页/下一页、首页/末页、跳转到页、点击屏幕左右半边翻页、鼠标仅前后键翻页、缩略图流（Go to flow，含 5 套预设与软件渲染降级）、页码浮层（可选显示时间）。

**图像调整**：亮度、对比度、伽马（逐条保存，见 DB 的 `imageFiltersJson`）、缩放算法（Nearest/Bilinear/Lanczos）、"放大图片以适配"、背景色、VSync 选项、低/高性能模式。

**放大镜**：开关、尺寸增减、倍数增减、重置、圆形放大镜、外环、边缘缓动、滚轮需完整刻度才改变（10.2.0）。

**书签**：设置书签、书签对话框（点击图片跳转）。

**页面操作**：保存当前页、导出页码范围（含覆盖提示）。

**系统集成**：全屏、工具栏自动隐藏、隐藏光标、Escape 行为可配置（退出 vs 取消当前模式）、显示系统词典、macOS 服务权限相关修复（10.2.0 提到"go to flow"曾请求控制电脑权限）。

**其它**：快捷键管理（可自定义、冲突提示、恢复默认）、主题（浅/深/自定义 + 编辑器 + JSON 导入导出）、选项对话框（通用/显示/阅读/图像/放大镜/主题/快捷键）、关于/帮助/系统信息/变更日志、更新检查（"有新版可用 / 14 天后再提醒 / 现在不要"）。

---

## A.6 书库应用功能清单（源自 860 条界面字符串）

**库管理**：创建库、添加已有库、重命名库、移除库（可选删除元数据）、库信息（目录数/漫画数/已读数）、多库、库路径失效提示、库版本升级/降级提示、库受损提示与修复/恢复。

**扫描与更新**：首次创建（耗时提示、可停止后继续）、更新库（含进度与取消）、按目录更新、启动时更新、自动检测变化、定时更新（30 分–1 天）、指定时间更新、按修改时间比较（不推荐）、重扫 XML 元数据（兼容 9.8.2 及更早）、修复封面与缺失信息。

**浏览**：网格视图（漫画与目录统一、可混合或分行）、封面流视图（Comic Flow，含 3D 流与性能设置）、经典视图、文件夹树、阅读列表视图、信息面板（漫画/目录/列表/多选/空态）、面包屑、历史前进后退与状态恢复、背景图（用封面，含透明度与模糊）。

**搜索**：搜索框 + 预设（未读/在读/高评分/最近添加）、字段语法（`:`, `=`, `>=`, `<=`, 引号、AND/OR/NOT、括号、日期按天数）、字段注册表（`search_field_registry.cpp` 列出 50+ 字段）、语法帮助对话框、结果为空提示、按库搜索（WebUI）。

**元数据**：编辑单条/批量（字段分组：General info / Authors / Publishing / Plot / Notes / Cover page）、从 ComicInfo.xml 导入、写回、Comic Vine 抓取（卷检索 → 期匹配 → 封面/元数据/标签）、"请为这部漫画补充信息"引导。

**封面**：默认封面页、设置封面页、自定义封面（选图/拖放）、删除自定义封面、保存选中封面为 JPG、打包/解包封面包（`.clc`）、目录封面。

**标签与列表**：新建标签（含颜色选择）、重命名、删除、"Add to..." 菜单、收藏（Favorites）、阅读列表（新建/重命名/删除/拖拽排序/分配序号）、空态文案。

**文件操作**：删除漫画（磁盘）、移除漫画（从标签/列表）、删除元数据、删除目录（磁盘）、重命名目录、新建目录、在访达中显示、第三方阅读器打开、拖拽复制/移动、重复检测（按哈希）。

**整理（10.3.0 新增）**：按元数据重命名文件、整理到文件夹、模板（字段 `{series}`、补零 `{number:000}`、可选段 `<...>`、路径分隔 `/`）、预设保存、预览状态（将重命名/移动/不变/已在此处/缺失/无元数据/手工修改保留）、撤销（记录本次运行）、失败明细复制。

**维护**：备份数据库（自动备份保存在 `.yacreaderlibrary/backups`、保留策略）、恢复备份、修复数据库、重建数据库、维护锁（"库被修复占用"提示）、导出/导入漫画信息（`.ydb`）、封面包（`.clc`）。

**设置**：语言、托盘（关闭到托盘、启动进托盘）、Comic Vine API Key、ComicInfo.xml 旧版兼容开关、"最近"天数、第三方阅读器命令模板、更新计划、修改检测、背景图（透明度/模糊/用封面）、内容显示（混合目录与漫画、漫画另起一行）、封面流选项、网格选项、主题与主题编辑器、快捷键、服务器设置。

**服务器**：启用服务器、端口设置、显示 IP/端口、"复制链接"、"打开 Web UI"、移动端 App 下载链接、WebUI（按库搜索、继续阅读、排序一致、滚动位置恢复）。

---

## A.7 变更日志要点（近三个版本，用于功能取舍参考）

**10.3.1**：修复连续滚动快捷键未保存；重命名非法字符处理；重命名/整理对话框布局；新增软件渲染的"go to flow"选项；修复加载文件时滚动被重置。

**10.3.0（Library）**：网格统一目录与漫画浏览；信息面板可显示目录/列表/选中项；状态恢复（导航历史、滚动位置、当前项）；编辑漫画时保持滚动位置；目录重命名保持状态；按元数据重命名与整理（实验性）；拖放图片设置封面。
**10.3.0（WebUI）**：按库搜索、与桌面一致的排序、恢复滚动位置、按库的继续阅读列表。

**10.2.0（Reader）**：放大镜快捷键调整（`[` `]`）、圆形放大镜与外环、边缘缓动、滚轮需完整刻度、修复 macOS 上 go-to-flow 的权限提示、Escape 行为可选、捏合与 `⌘滚轮` 缩放、修复切换阅读方向时的崩溃。
**10.2.0（Library）**：库修复功能（找回缺失封面、重试失败条目）、数据库备份/恢复与自动备份、损坏检测与恢复流程、导出/导入错误处理改进、信息面板高度修正、打开库根目录、搜索帮助与快捷预设、改进服务器对话框。

> 结论：我们把这些能力全部纳入 `05`/`06` 的 P0/P1 清单；其中"整理/重命名"与"备份/修复"是**用户最在意、也最容易做错**的部分，因此在 `05` 中给了最详细的规格（LIB-26/27/30）。

---

## A.8 YACReader 与我们的差异（有意的取舍）

| 维度 | YACReader | 本项目 | 原因 |
|---|---|---|---|
| 技术栈 | C++/Qt 6 | Rust + Tauri 2 + React | 用户指定；Rust 处理解压/图像更安全，Web 前端便于复用 WebUI |
| 图像渲染 | Qt 原生绘制 | WebView + Rust 图像服务（降采样/瓦片） | 规避 WebView 大图劣势，见 `04` 第 6 节 |
| 解压后端 | 7zip/unarr/libarchive | `zip`/`unrar`/`sevenz-rust2`（+ 可选外部后备） | 纯 Rust 优先，减少打包复杂度 |
| PDF | macOS 用 PDFKit | pdf.js（前端渲染） | 跨平台一致、支持文本层与目录 |
| WebUI | 独立 QML Web 前端 | 复用阅读器前端 + HTTP adapter | 减少重复实现（M7） |
| 库目录 | `.yacreaderlibrary/` + `library.ydb` | `.comiclibrarian/` + `library.db` | 自主可控；不提供 YACReader 库 / `.ydb` 导入（LIB-42、LIB-31 均已取消） |
| 主题 | 内建主题 JSON | 同思路（token 化 + 编辑器） | 保留可定制性 |
| 许可证 | GPL-3.0 | 由用户决定（默认 MIT/Apache-2.0） | 独立实现，不受 GPL 传染 |
