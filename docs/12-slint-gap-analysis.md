# 12 Tauri 版 ↔ Slint 原型：功能差距盘点与补齐路线

> 本文档回答一个问题：**Slint 原型（`slint-poc/`）相对当前 Tauri 版，功能还差哪些、差多少、按什么顺序补。**
>
> 盘点日期：2026-09-28；口径见第 1 节；逐条清单见附录 A/B/C。
> 相关文档：`05`（书库功能详规）、`06`（阅读器功能详规）、`07`（UI/快捷键）、`08`（路线与任务）、`11`（迁移方案）、`13`（原型开发环境搭建）。

---

## 1. 盘点口径与结论

### 1.1 对照方法

| 对照面 | Tauri 版来源 | Slint 原型来源 |
|---|---|---|
| 命令面 | `rust/apps/library/src/lib.rs` 的 `generate_handler!`（103 条）、`rust/apps/reader/src/lib.rs`（29 条） | `slint-poc/src/library/app.rs`、`slint-poc/src/reader/app.rs` 与两个 `.slint` 的回调 |
| 界面面 | `web/packages/{library-app,reader-app,ui}`（17,903 行 TS/TSX） | `slint-poc/ui/*.slint`（2,062 行） |
| 平台面 | `rust/apps/library/src/tray.rs`、`watch.rs`、`rust/crates/desktop/*`、`tauri.conf.json` | `slint-poc/src/common.rs`、`library/mod.rs`、`reader/mod.rs`、`bundle.sh` |
| 需求面 | `docs/05`、`docs/06`、`docs/07`、`docs/08` | 同左（原型就是按它们做的） |

状态标记：**✅ 有等价实现** / **🟡 部分实现或残缺** / **❌ 未做** / **n/a 同进程下无意义**（见 `11` 附录 A）。

### 1.2 一句话结论

Slint 原型已经打通**书库浏览链路**与**阅读主链路**，但只覆盖了 Tauri 版约 **1/4 的代码量**：
差距集中在三块——**书库的管理类对话框**、**阅读器的高级阅读能力**、**两侧的横切基础设施
（设置持久化 / i18n / 快捷键全表 / 托盘 / 单实例 / 测试打包）**。其中只有一项必须换方案而不是照搬：
**PDF**（Tauri 靠 WebView 的原生查看器，Slint 没有 WebView，必须接 pdfium，见 §5 R1）。

### 1.3 覆盖度数字

| 层 | Tauri 版 | Slint 原型 | 覆盖 |
|---|---|---|---|
| 书库命令 | 103 条 | ✅19 / 🟡5 / ❌79 | **18%** |
| 阅读器命令 | 29 条 | ✅10 / 🟡3 / ❌16 | **34%** |
| 书库 UI 代码 | 约 7,886 行非测试 TS/TSX | `ui/app.slint` + `card/sidebar/inspector/widgets` 约 1,290 行 | 约 16% |
| 阅读器 UI 代码 | 约 4,231 行非测试 TS/TSX | `ui/reader.slint` + `reader-types.slint` 约 760 行 | 约 18% |
| Rust 应用层 | 5,652 行（`rust/apps/{library,reader}`，含 `renderer`/`page_cache`） | 3,704 行（含两个状态机与渲染池） | — |
| 测试 | core 单测 + 前端 vitest 约 5,081 行 + criterion 基准 | **0** | **0%** |

### 1.4 差距分类（决定补齐顺序）

1. **能力缺口（做不到）**：PDF、瓦片交付、磁盘交付缓存 —— 影响"迁移后少功能"的风险最高。
2. **基础设施缺口（缺了会返工）**：设置持久化、i18n、快捷键全表 —— 每个后续功能都会踩到。
3. **管理类功能缺口（量大但机械）**：元数据编辑、整理、编号、重复、维护、ComicVine、YDB、统计。
4. **平台集成缺口**：托盘、单实例、文件关联、文件监听、窗口铺满。
5. **工程缺口**：测试、截图回归、性能基线、打包签名、CI。

---

## 2. 书库功能对照

> "Tauri 版"列中的命令名可对照附录 A；POC 的实现位置见 `slint-poc/src/library/`、`slint-poc/ui/app.slint`。

| 功能块 | Tauri 版 | Slint 原型 | 差距 |
|---|---|---|---|
| 库生命周期 | 建/开/信息/注册表 + 重命名 + 移除 + 重新定位 + 侧栏库下拉 | 建/开/自动注册/启动恢复最近库 | ❌ 下拉切换、重命名、移除、重新定位、多库排序 |
| 扫描 | 增量 + 暂停/恢复 + 单本重扫 + 失败明细（`scan_error`） | 增量 + 进度（100ms 节流）+ 取消 + 封面生成 | ❌ 暂停/恢复、单本重扫、失败明细 |
| 导入 | `library_import_paths`（把外部路径拖进库） | 无 | ❌ |
| 目录操作 | 新建/重命名/删除目录 + 目录访达定位 | 只读目录树（展开、筛选） | ❌ |
| 网格交互 | 多选（⌘/⇧）+ 批量条 + 右键菜单（打开/已读/收藏/标签/列表/重扫/删除）+ 悬停信息卡 | 单选 + 角标 + 双击打开 | ❌ 多选/批量/右键/悬停卡 |
| 详情面板 | 元数据 + 标签/列表归属 + 封面页/自定义封面/重置 + 第三方阅读器命令 | ComicInfo 字段（只读）+ 进度 + 评分 + 收藏/已读 + 打开阅读器 + 访达 | ❌ 归属编辑、封面操作、第三方阅读器 |
| 搜索 | 语法引擎（47 字段）+ 语法帮助对话框 + 独立计数缓存 | 语法引擎 + 220ms 防抖 | ❌ 语法帮助对话框 |
| 排序 | 12 键 + `sortPreference` 持久化 | 12 键（不持久化） | ❌ 持久化 |
| 导航栈 | `navigation_state`（前进/后退 + 每视图滚动位置） | 无 | ❌ |
| 默认列表 | 全部/收藏/未读/在读/高评分/最近 + 计数 | 同 | ✅ |
| 标签 | 增/删/改名/改色 + 给漫画打标签（右键） | 列表 + 筛选 | ❌ CRUD 与归属 |
| 阅读列表 | 增/删/改名/排序 + 拖拽排序 + 头部组件 | 无 | ❌ 整套 |
| 元数据编辑 | 编辑器（5 组字段、标签化输入、批量）+ 写回 ComicInfo + 导出 + 删除 | 无（只读展示） | ❌ 全套（书库最大一块） |
| 封面操作 | 设封面页 / 自定义封面 / 重置 / 导出封面 / 缓存统计与清理 | 按需生成缩略图 + LRU | ❌ |
| 阅读状态 | 进度/已读/评分/收藏 + `sync_reader_state` + 进度 socket | 同（含 socket 自动同步） | ✅ |
| 整理 | `organize_*` 6 条 + 对话框（预览/应用/撤销/未完成） | 无 | ❌ |
| 编号 | `assign_numbers_*` 4 条 + 对话框 | 无 | ❌ |
| 重复检测 | `duplicates*` 4 条 + 对话框 | 无 | ❌ |
| 维护 | `maintenance_*` 9 条 + 对话框（备份/恢复/修复/重建/诊断） | 无 | ❌ |
| Comic Vine | 3 条 + 对话框（API Key 设置） | 无 | ❌ |
| YDB | 3 条 + 导入导出对话框 | 无 | ❌ |
| 统计 | `library_stats` + 统计对话框 | 状态条计数 | ❌ |
| 删除 | 单删 / 批量删 / 清理缺失 / 缺失计数 | 只有 missing 角标 | ❌ |
| 第三方阅读器 | `check_third_party` / `open_third_party` + 命令模板设置 | 无 | ❌ |
| 背景图 / 继续阅读 | 封面背景层（LIB-37）+ 继续阅读横幅（LIB-17） | 无 | ❌ |
| 服务器面板 | `ServerPanel`（绑定/端口/配对/二维码，M7） | 无（`apps/server` 是独立应用，不在桌面迁移范围） | 🟡 见第 4 节 |
| 托盘 | 打开书库 / 继续阅读 5 项 / 暂停自动更新 / 退出 | 无 | ❌ |
| 文件监听 | `notify` + 1.5s 去抖 + 自动增量扫描 + 前端刷新 | 无 | ❌ |
| 窗口 | 启动铺满显示器工作区（`apply_work_area`） | 固定 1440×900 | ❌ |
| 损坏库处理 | 修复/重建/重新定位对话框 | 打开失败只弹提示 | ❌ |

---

## 3. 阅读器功能对照

| 功能块 | Tauri 版 | Slint 原型 | 差距 |
|---|---|---|---|
| 打开来源 | CLI + 拖放 + ⌘O + 打开文件夹 + 最近 + **单实例 socket** + `pending_path` | CLI + 拖放 + ⌘O + 最近（8 条） | ❌ 文件夹对话框、单实例、参数转发；🟡 最近列表增强 |
| 模式 | 单页 / 双页 / 连续 + **条漫模式** + 逐页旋转覆盖 | 单页 / 双页 / 连续 | ❌ 条漫、逐页旋转 |
| 适配与缩放 | 页面/宽度/高度/原始 + 0.25×–8× + 视口尺寸防抖 | 同 + 8px 阈值防抖 | ✅ |
| 导航 | 快捷键全表 + 页码跳转 + 缩略图流 + 队列（上一部/下一部 + 末尾提示） | 部分快捷键 + 页码输入 + 缩略图条 + 队列 | ❌ 全表键位、末尾"下一部"提示 |
| 图像调整 | 亮度/对比度/伽马 + 默认值持久化 + 逐页旋转 | 亮度/对比度/伽马 + 整体旋转（不持久化默认值） | 🟡 |
| 缩放算法 | nearest / bilinear / lanczos3 可设 | 固定 Lanczos3 | ❌ |
| 缓存与交付 | 内存缓存 + **磁盘交付缓存**（键含尺寸/滤镜/算法/质量）+ 统计与清理 | 内存页面 LRU + 解码 LRU | ❌ 磁盘缓存与 UI |
| 瓦片交付 | `zoom > 1.2` 走 tile；长条页切片 | 整页重渲染（受 16M 像素预算限制） | ❌ |
| 性能设置 | 低性能模式 / 预取页数 / 内存预算 / 缓存上限 / 合成层滚动 / 缩略图软件渲染 / 外部 7z·unrar 后备 | 固定策略 | ❌ |
| 缩略图流 | stripe / overlapped 预设 + 软件渲染开关 + 高倍虚拟化 | 基础缩略图条（ListView + 懒加载） | ❌ 预设与降级开关 |
| 放大镜 | 圆形/方形、尺寸与倍数可调 | 无 | ❌ |
| 自动滚动 | rAF 驱动、滚轮暂停、末尾停止、低性能模式禁用 | 无 | ❌ |
| 导出 | 保存当前页 + 页码范围 + 冲突处理 + 取消 | 无 | ❌ |
| 问题面板 | 失败页清单 + 跳过 + 占位页 + 面板（落库） | 单页错误卡片 | ❌ |
| PDF | raw-only 会话 + `comic://raw` 交给 WebView 原生查看器（`PdfView`） | **不支持**（页数 0 / 打不开） | ❌ 需 pdfium（见 §5 R1） |
| 书签 | 3 槽 + ⌥1/2/3 设置 + 1/2/3 跳转 + 书签对话框 | 3 槽 + 1/2/3 智能切换（空位设置 / 同页清除 / 其它跳转） | 🟡 键位与对话框 |
| 进度 | 状态库 + 通知书库 + 读到末页自动已读 | 状态库 + 通知书库 + at-end 状态 | ✅ |
| 设置面板 | 完整（上面各性能/渲染项）+ 快捷键覆盖 | 仅图像调整 / 背景 / 方向 / 封面单页 | ❌ |
| 全屏与工具栏 | 原生全屏 + 连续滚动自动隐藏工具栏 | 无 | ❌ |
| 最近列表 | 20 条 + 单条移除 + 重新定位 + 缺失置灰 | 8 条 + 点击打开 | 🟡 |

---

## 4. 横切与工程能力对照

| 项 | Tauri 版 | Slint 原型 | 差距 |
|---|---|---|---|
| 设置持久化 | `settings.json`，30+ 键（`SettingKey` 枚举，见 `docs/03` 第 7 节） | 无（阅读器的布局/滤镜/书签/进度进状态库；其余在内存） | ❌ |
| i18n | zh-CN / en 两套 locale JSON + provider + `check-i18n.sh` | 中文硬编码 | ❌ |
| 主题 | CSS token 深浅两套 + 低性能模式 | Slint `Theme` 深浅两套（**启动时选择**） | 🟡 运行时切换有 Skia 重绘问题（R2） |
| 快捷键 | 全表 + 用户覆盖 + 冲突检测编辑器 | 阅读器部分键位；书库几乎没有 | ❌ |
| 无障碍 | Web 侧 aria 标注 | Slint `accessibility` 已开启，但未加 `accessible-label` | 🟡 |
| 原生菜单 | 未使用（工具栏在页面内） | 无 | 与 Tauri 对齐（都不做） |
| 托盘 | 有 | 无 | ❌ |
| 单实例 / 参数转发 | reader open socket + `pending_path` | 每次拉起新进程 | ❌ |
| 文件关联 | `tauri.conf.json` 声明 cbz/cbr/cb7/cbt/pdf | `.app` 未声明 `CFBundleDocumentTypes` | ❌ |
| 剪贴板 | 未接入 | 无 | 与 Tauri 对齐 |
| 更新检查 | 计划中，未实现 | 无 | 与 Tauri 对齐 |
| 日志 | `tracing` + 应用数据目录日志文件 | `tracing` + `target/poc.log`（`POC_LOG` 控制级别） | ✅ |
| 数据兼容 | 库文件 / 状态库 / 设置文件 | 直接复用同一份数据目录与 schema | ✅ |
| 测试 | core 单测 + vitest（5,081 行）+ criterion 基准 | 0 | ❌ |
| 打包 | Tauri bundle（dmg/nsis/appimage…）+ 签名公证流程 | 最小 `.app`，无图标/签名/关联 | ❌ |
| CI | GitHub Actions（fmt/clippy/test/打包） | 无 | ❌ |
| 性能验收 | `bench-results/*.json` + `docs/11` §10.2 门槛 | 定性观察 | ❌ |

---

## 5. 迁移风险登记（按影响排序）

| # | 风险 | 现状证据 | 影响 | 缓解 / 下一步 |
|---|---|---|---|---|
| R1 | **PDF 无 WebView 可用** | `comic-reader-core::open_source` 对 `.pdf` 返回 `RawOnlySource`（页数 0），Tauri 侧靠 `comic://raw` + WebView 原生查看器渲染 | 高（迁移后直接少一个格式） | `docs/11` §3.6 的 pdfium 方案：三端预编译动态库 + 签名 + 渲染线程隔离 + 崩溃降级为"外部打开" |
| R2 | **Skia 运行时整窗换主题局部不重绘** | 实测：切到浅色后 `Theme.bg` 已是 `#f7f7f8`，但只有部分区域重绘；`Window::request_redraw()` 只能补一部分；启动时定主题则完全正常 | 中（影响 `docs/11` §3.5/§3.7 主题落地） | 列为迁移 spike 第一项；先按"启动时选择 + 跟随系统"落地，运行时切换另立项 |
| R3 | 大图/长条缺瓦片交付 | 原型用"像素预算裁剪"（单页 16M 像素 / 连续 6M）替代切片 | 中（超高分辨率页放大后不如 Tauri 版清晰） | 补 `render_tile_from_image` 路径 + 视口切片缓存 |
| R4 | 设置与 i18n 基础设施缺失 | 原型无 settings 读写、文案硬编码 | 中高（后续每个功能都要返工） | 先做 GAP-P0-1 / GAP-P2-4 |
| R5 | 20,000 项库未验证 | 原型一次查询建全量模型，未做滑动窗口 | 中（`docs/11` §10.2 门槛未达） | 补滑动窗口 model + 按 `docs/11` §10.4 协议测冷启动/滚动帧时间 |
| R6 | 无障碍标注缺失 | Slint accessibility 已开，但未标注 | 低（`docs/08` M8-8 已决定不专项） | 随手标注关键元素即可 |
| R7 | 测试与 CI 为空 | 原型 0 测试 | 中（回归无保护） | 按 GAP-P3-1/2/5 补 |

---

## 6. 明确不算差距的项

盘点时要避免把下面这些算成"Slint 版少做了"：

1. **`apps/server` + WebUI（M7）**：按 `docs/11` §1.3，浏览器 WebUI 重写不在桌面迁移范围；服务器继续用 Rust + React 独立构建。
2. **三视图（网格 / 封面流 / 经典列表）**：`docs/07` 第 2 节要求，但 **Tauri 版实际只实现了网格**（`web/packages/library-app` 中没有 flow/classic 视图代码）。原型只做网格与 Tauri 版对齐。
3. **系统词典（⌘D）、剪贴板、自动更新**：Tauri 版同样未实现或标 △/计划中。
4. **`ping` / `frontend_log`**：同进程下无意义，`docs/11` 附录 A 已判为删除。
5. **移动端、Finder QuickLook**：`docs/11` §1.3 明确的非目标。

---

## 7. 补齐路线（建议顺序）

> 预估按单人开发、每天 4–6 小时有效编码折算；ID 用于后续在 `docs/08` 或 issue 中引用。

### P0：让原型变成"能日常用"（约 2–3 人周）

| ID | 任务 | 依赖 | 验收 | 预估 |
|---|---|---|---|---|
| GAP-P0-1 | **设置基础设施**：`settings.json` 读写（与 Tauri 版**同文件同字段名**）+ 两个应用启动注入 + 覆盖已用到的键（阅读区背景、缩放算法、预取页数、内存预算、缓存上限、默认滤镜、低性能模式、缩略图预设、连续模式、外部后备…） | — | 改设置重启后保留；Tauri 版读同一文件不报错 | 3–5 天 |
| GAP-P0-2 | **快捷键全表**：`docs/07` §5 阅读器 28 项 + 书库 21 项（含 ⌘G 跳页、F/W/H/0/1、D/M/C、⌘F 缩略图、⌘⇧T 工具栏、⌥1/2/3 书签等） | — | 表内 ✅/⭐ 项逐条可用；冲突有提示 | 2–3 天 |
| GAP-P0-3 | 阅读器**全屏 + 工具栏自动隐藏**（连续滚动时隐藏、停手恢复） | — | 与 Tauri 版行为一致 | 1–2 天 |
| GAP-P0-4 | 阅读器**磁盘交付缓存**：键 = 内容哈希+页+目标尺寸+滤镜+旋转+算法；LRU + 上限设置 + 统计/清理 UI | GAP-P0-1 | 第二次打开同一本书命中磁盘缓存（日志可验证）；上限生效 | 3–4 天 |
| GAP-P0-5 | 阅读器**问题面板**：失败页清单 + 跳过 + 占位 + 面板（并落 `problem` 表） | — | 损坏 fixture 覆盖；失败页不阻塞翻页 | 2–3 天 |
| GAP-P0-6 | **PDF spike**（pdfium）：三端预编译库获取、按页渲染到 RGBA（复用页面渲染池）、签名/公证与 rpath、加载失败降级为"外部打开" | — | 三端能渲染同一 PDF fixture；产出结论与打包清单 | 3–5 天 |

### P1：书库管理闭环（约 3–4 人周）

| ID | 任务 | 验收 | 预估 |
|---|---|---|---|
| GAP-P1-1 | 元数据编辑器（单条 + 批量 + 写回 + 导出 + 删除元数据） | 写回后的 `ComicInfo.xml` 与 Tauri 版字节等价 | 5–7 天 |
| GAP-P1-2 | 网格多选 / 批量条 / 右键菜单 / 悬停信息卡 | ⌘/⇧ 多选、批量操作与 Tauri 版一致 | 3–4 天 |
| GAP-P1-3 | 整理（预览/应用/撤销/未完成）+ 编号（预览/应用/撤销/上一次） | 中断恢复用例通过；撤销后文件与库一致 | 4–6 天 |
| GAP-P1-4 | 重复检测（忽略/删除/导出）+ 删除（单删/批量/清理缺失） | 真实文件系统用例通过；缺失不丢用户状态 | 2–3 天 |
| GAP-P1-5 | 维护（备份/恢复/修复/重建/诊断/路径修复） | 备份可恢复；损坏库 fixture 覆盖 | 3–4 天 |
| GAP-P1-6 | 封面操作（封面页/自定义/重置/导出/缓存统计与清理） | 与 Tauri 版缓存键与失效规则一致 | 2 天 |
| GAP-P1-7 | 标签与阅读列表 CRUD + 归属编辑 + 拖拽排序 | 与 Tauri 版行为一致；计数同步 | 3–4 天 |
| GAP-P1-8 | 统计对话框 + 库信息面板 | 统计值与直接 SQL 一致 | 1–2 天 |
| GAP-P1-9 | 库生命周期补齐（库下拉切换/重命名/移除/重新定位 + 损坏库对话框） | 多库切换 ≤300ms；重新定位后进度不丢 | 2–3 天 |

### P2：平台集成（约 1–2 人周）

| ID | 任务 | 验收 | 预估 |
|---|---|---|---|
| GAP-P2-1 | 托盘（打开书库 / 继续阅读 5 项 / 暂停自动更新 / 退出） | 三端可用，Linux 无托盘宿主时降级 | 2–3 天 |
| GAP-P2-2 | 单实例 + 参数转发（reader open socket + `pending_path`） | 第二次打开复用同一窗口并跳转 | 1–2 天 |
| GAP-P2-3 | 文件关联（cbz/cbr/cb7/cbt/pdf）+ "打开方式" | 双击文件进入阅读 | 1–2 天 |
| GAP-P2-4 | i18n（locale JSON → Translator + `@tr`/属性注入，扩展 `check-i18n.sh` 扫描 `.slint`） | zh-CN/en 切换；缺失键检查进 CI | 2–3 天 |
| GAP-P2-5 | 文件监听 + 1.5s 去抖 + 自动增量扫描 | 拖入 3 个 CBZ，2s 内出现在网格 | 2 天 |
| GAP-P2-6 | 窗口铺满工作区 + 多显示器/缩放因子 | 与 `apply_work_area` 行为一致 | 1 天 |
| GAP-P2-7 | 打开文件夹对话框 + 最近列表增强（移除/重新定位/缺失置灰） | READ-02/26 交互一致 | 1–2 天 |

### P3：工程与验收（约 1–2 人周）

| ID | 任务 | 验收 | 预估 |
|---|---|---|---|
| GAP-P3-1 | Slint testing backend 用例（打开/翻页/搜索/整理关键路径，锁 `i-slint-backend-testing` 版本） | 关键路径有自动化用例 | 3–4 天 |
| GAP-P3-2 | 截图回归（同一 fixture 同一尺寸 + 阈值） | 基线图入库，CI 可比对 | 2 天 |
| GAP-P3-3 | 性能基线（按 `docs/11` §10.4 协议：冷启动/冷页/连翻/滚动/缩放/内存） | 结果写入 `bench-results/` | 3–4 天 |
| GAP-P3-4 | 打包（图标、签名、公证、dmg/nsis/appimage） | 三端产物可安装启动 | 3–5 天 |
| GAP-P3-5 | CI 矩阵 + 冒烟脚本 | fmt/clippy/test/打包/冒烟全绿 | 2–3 天 |

### 7.1 建议的第一个迭代

如果要"先把原型做扎实"，建议按 **GAP-P0-1 → GAP-P0-2 → GAP-P0-4 → GAP-P0-3 → GAP-P0-5** 做：
前两项消除返工风险，第三项直接对齐 `docs/11` §10.2 的性能门槛方向，后两项补齐阅读器最常用的两个交互缺口。
PDF（GAP-P0-6）可以并行做 spike，结论出来再决定是否进 P1。

---

## 附录 A：书库命令逐条映射（103 条）

| # | 命令 | 领域 | 原型 | 备注 |
|---|---|---|---|---|
| 1 | `app_info` | 基础 | 🟡 | 原型只有硬编码的「关于」对话框 |
| 2 | `ping` | 基础 | n/a | 同进程无意义（`11` 附录 A） |
| 3 | `settings_get` | 基础 | ❌ | GAP-P0-1 |
| 4 | `settings_set` | 基础 | ❌ | GAP-P0-1 |
| 5 | `library_create` | 库管理 | ✅ | 目录名建库 + 自动首扫 |
| 6 | `library_open` | 库管理 | ✅ | 绝对路径规范化 + 注册 |
| 7 | `library_info` | 库管理 | ✅ | 顶部库名/计数/路径 |
| 8 | `library_registry` | 库管理 | 🟡 | 只用于恢复最近库，无列表/排序 |
| 9 | `library_sort_preference` | 导航 | ❌ | |
| 10 | `library_navigation_state` | 导航 | ❌ | |
| 11 | `library_set_navigation_state` | 导航 | ❌ | |
| 12 | `library_check_third_party` | 外部 | ❌ | |
| 13 | `library_open_third_party` | 外部 | ❌ | |
| 14 | `library_search_count` | 查询 | ✅ | 与查询同批返回 |
| 15 | `library_continue_reading` | 列表 | ❌ | |
| 16 | `library_reveal_folder` | 外部 | ❌ | 只有漫画级的"在访达中显示" |
| 17 | `library_set_sort_preference` | 导航 | ❌ | |
| 18 | `library_registry_rename` | 库管理 | ❌ | |
| 19 | `library_registry_remove` | 库管理 | ❌ | |
| 20 | `library_registry_relocate` | 库管理 | ❌ | |
| 21 | `library_scan` | 扫描 | ✅ | |
| 22 | `library_scan_start` | 扫描 | ✅ | 后台线程 + 进度 |
| 23 | `library_import_paths` | 扫描 | ❌ | |
| 24 | `library_create_folder` | 目录 | ❌ | |
| 25 | `library_rename_folder` | 目录 | ❌ | |
| 26 | `library_delete_folder` | 目录 | ❌ | |
| 27 | `library_scan_cancel` | 扫描 | ✅ | 状态条取消按钮 |
| 28 | `library_comics` | 查询 | ✅ | |
| 29 | `library_search` | 查询 | ✅ | 完整语法 |
| 30 | `library_search_fields` | 查询 | ❌ | 语法帮助对话框 |
| 31 | `library_folders` | 查询 | ✅ | 目录树 |
| 32 | `library_view_counts` | 查询 | ✅ | 侧栏计数 |
| 33 | `library_comic_taxonomy` | 分类 | ❌ | |
| 34 | `library_rename_label` | 分类 | ❌ | |
| 35 | `library_rename_list` | 分类 | ❌ | |
| 36 | `library_set_label_color` | 分类 | ❌ | |
| 37 | `library_reorder_list` | 分类 | ❌ | |
| 38 | `library_rescan_comic` | 扫描 | ❌ | |
| 39 | `library_set_favorite` | 状态 | ✅ | 卡片角标 + 侧栏计数 |
| 40 | `library_delete_metadata` | 元数据 | ❌ | |
| 41 | `library_comic_metadata` | 元数据 | 🟡 | 只展示 8 个字段（且从文件读，非库内全字段） |
| 42 | `library_comic_update_metadata` | 元数据 | ❌ | GAP-P1-1 |
| 43 | `library_comic_update_metadata_batch` | 元数据 | ❌ | GAP-P1-1 |
| 44 | `library_writeback_metadata` | 元数据 | ❌ | GAP-P1-1 |
| 45 | `library_export_metadata` | 元数据 | ❌ | GAP-P1-1 |
| 46 | `library_export_covers` | 封面 | ❌ | GAP-P1-6 |
| 47 | `library_comicvine_search_volumes` | ComicVine | ❌ | |
| 48 | `library_comicvine_list_issues` | ComicVine | ❌ | |
| 49 | `library_comicvine_apply` | ComicVine | ❌ | |
| 50 | `library_organize_preview` | 整理 | ❌ | GAP-P1-3 |
| 51 | `library_organize_apply` | 整理 | ❌ | GAP-P1-3 |
| 52 | `library_organize_undo` | 整理 | ❌ | GAP-P1-3 |
| 53 | `library_organize_folder_preview` | 整理 | ❌ | GAP-P1-3 |
| 54 | `library_organize_folder_apply` | 整理 | ❌ | GAP-P1-3 |
| 55 | `library_organize_unfinished` | 整理 | ❌ | GAP-P1-3 |
| 56 | `library_assign_numbers_preview` | 编号 | ❌ | GAP-P1-3 |
| 57 | `library_assign_numbers_apply` | 编号 | ❌ | GAP-P1-3 |
| 58 | `library_assign_numbers_undo` | 编号 | ❌ | GAP-P1-3 |
| 59 | `library_assign_numbers_last` | 编号 | ❌ | GAP-P1-3 |
| 60 | `library_duplicates` | 重复 | ❌ | GAP-P1-4 |
| 61 | `library_duplicates_ignore` | 重复 | ❌ | GAP-P1-4 |
| 62 | `library_duplicates_delete` | 重复 | ❌ | GAP-P1-4 |
| 63 | `library_duplicates_export` | 重复 | ❌ | GAP-P1-4 |
| 64 | `library_maintenance_backup` | 维护 | ❌ | GAP-P1-5 |
| 65 | `library_maintenance_backups` | 维护 | ❌ | GAP-P1-5 |
| 66 | `library_maintenance_delete_backup` | 维护 | ❌ | GAP-P1-5 |
| 67 | `library_maintenance_restore` | 维护 | ❌ | GAP-P1-5 |
| 68 | `library_maintenance_repair` | 维护 | ❌ | GAP-P1-5 |
| 69 | `library_maintenance_rebuild` | 维护 | ❌ | GAP-P1-5 |
| 70 | `library_maintenance_diagnose` | 维护 | ❌ | GAP-P1-5 |
| 71 | `library_maintenance_repair_path` | 维护 | ❌ | GAP-P1-5 |
| 72 | `library_maintenance_restore_path` | 维护 | ❌ | GAP-P1-5 |
| 73 | `library_export_ydb` | YDB | ❌ | |
| 74 | `library_ydb_preview` | YDB | ❌ | |
| 75 | `library_ydb_import` | YDB | ❌ | |
| 76 | `library_set_progress` | 状态 | 🟡 | 由阅读器同步触发，无直接 UI |
| 77 | `library_set_read` | 状态 | ✅ | |
| 78 | `library_set_rating` | 状态 | ✅ | 五星点选 |
| 79 | `library_sync_reader_state` | 状态 | ✅ | socket 通知 → 自动同步 |
| 80 | `library_labels` | 分类 | 🟡 | 只读展示 + 筛选 |
| 81 | `library_create_label` | 分类 | ❌ | GAP-P1-7 |
| 82 | `library_delete_label` | 分类 | ❌ | GAP-P1-7 |
| 83 | `library_set_label` | 分类 | ❌ | GAP-P1-7 |
| 84 | `library_reading_lists` | 列表 | ❌ | GAP-P1-7 |
| 85 | `library_create_list` | 列表 | ❌ | GAP-P1-7 |
| 86 | `library_delete_list` | 列表 | ❌ | GAP-P1-7 |
| 87 | `library_set_list` | 列表 | ❌ | GAP-P1-7 |
| 88 | `library_remove_comic` | 删除 | ❌ | GAP-P1-4 |
| 89 | `library_delete_many` | 删除 | ❌ | GAP-P1-4 |
| 90 | `library_purge_missing` | 删除 | ❌ | GAP-P1-4 |
| 91 | `library_missing_count` | 删除 | ✅ | `view_counts.missing` |
| 92 | `library_set_cover_page` | 封面 | ❌ | GAP-P1-6 |
| 93 | `library_set_custom_cover` | 封面 | ❌ | GAP-P1-6 |
| 94 | `library_reset_cover` | 封面 | ❌ | GAP-P1-6 |
| 95 | `library_cache_stats` | 封面 | ❌ | GAP-P1-6 |
| 96 | `library_clear_cache` | 封面 | ❌ | GAP-P1-6 |
| 97 | `library_reveal_in_finder` | 外部 | ✅ | |
| 98 | `library_open_in_reader` | 外部 | ✅ | 拉起 `target/debug/comic-reader` |
| 99 | `library_cli_path` | 基础 | ✅ | 命令行目录参数 |
| 100 | `library_scan_paused` | 扫描 | ❌ | |
| 101 | `library_set_scan_paused` | 扫描 | ❌ | |
| 102 | `library_stats` | 统计 | ❌ | GAP-P1-8 |
| 103 | `frontend_log` | 基础 | n/a | 同进程直接 `tracing` |

## 附录 B：阅读器命令逐条映射（29 条）

| # | 命令 | 原型 | 备注 |
|---|---|---|---|
| 1 | `app_info` | ❌ | 无「关于」 |
| 2 | `ping` | n/a | 同进程 |
| 3 | `settings_get` | ❌ | GAP-P0-1 |
| 4 | `settings_set` | ❌ | GAP-P0-1 |
| 5 | `open_comic` | ✅ | CLI / 对话框 / 拖放 |
| 6 | `reader_queue_info` | 🟡 | 只有"上一部/下一部"可用性，无队列信息 |
| 7 | `reader_open_adjacent` | ✅ | 同目录自然序 |
| 8 | `reader_state` | ✅ | 会话摘要用于 UI |
| 9 | `reader_set_progress` | ✅ | 350ms 防抖落库 |
| 10 | `reader_set_bookmark` | ✅ | 3 槽 |
| 11 | `reader_set_layout` | ✅ | 模式/方向/封面单页 |
| 12 | `reader_recent` | ✅ | 8 条（Tauri 20 条） |
| 13 | `reader_close` | 🟡 | 只能关窗口，无"关漫画回空状态" |
| 14 | `reader_page_info` | ❌ | 无逐页尺寸/格式信息 |
| 15 | `reader_cli_path` | ✅ | 启动参数 |
| 16 | `reader_memory_info` | ❌ | |
| 17 | `reader_page_cache_stats` | ❌ | GAP-P0-4 |
| 18 | `reader_clear_page_cache` | ❌ | GAP-P0-4 |
| 19 | `reader_set_page_cache_mb` | ❌ | GAP-P0-4 |
| 20 | `reader_set_filters` | ✅ | 亮度/对比度/伽马 |
| 21 | `reader_set_rotation` | ✅ | 整体旋转（无逐页覆盖） |
| 22 | `reader_export_pages` | ❌ | |
| 23 | `reader_export_conflicts` | ❌ | |
| 24 | `reader_export_cancel` | ❌ | |
| 25 | `reader_problems` | ❌ | GAP-P0-5 |
| 26 | `reader_skip_problem` | ❌ | GAP-P0-5 |
| 27 | `reader_clear_cache` | 🟡 | 有内存缓存清理，无 UI/磁盘 |
| 28 | `reader_take_pending_path` | ❌ | GAP-P2-2 |
| 29 | `frontend_log` | n/a | 同进程 |

## 附录 C：非命令能力对照

| 能力 | Tauri 版实现 | 原型实现 | 状态 |
|---|---|---|---|
| 封面交付 | `cover://` 协议 + `PageService` + 磁盘缩略图 | 后台解码 → `Image::from_rgba8` + LRU | ✅（语义等价，交付形态不同） |
| 页面交付 | `comic://page|tile|spread|thumb` + 编码字节 | 渲染池 → RGBA 像素 | 🟡 缺 tile/spread 的切片路径 |
| 交付缓存 | `page_cache.rs` 磁盘 LRU + 内存 LRU | 仅内存 LRU（页面 + 解码） | ❌ GAP-P0-4 |
| 预取 | `renderer.rs` 预取队列（并发 1 + 可配置页数） | 固定预取下一屏（并发不限） | 🟡 |
| 托盘 | `tray.rs`（打开/继续阅读/暂停/退出） | 无 | ❌ GAP-P2-1 |
| 文件监听 | `watch.rs`（notify + 去抖 + 增量扫描） | 无 | ❌ GAP-P2-5 |
| 进度通知 | 阅读器 → socket → 书库 `sync_from_reader_state` | 同（原型已实现两端） | ✅ |
| 单实例 / 打开通道 | reader open socket + `pending_path` | 无 | ❌ GAP-P2-2 |
| 窗口定位 | `apply_work_area`（铺满工作区） | 固定尺寸居中 | ❌ GAP-P2-6 |
| 拖放 | Tauri 拖放事件 | Slint `DropArea`（支持文件路径） | ✅ |
| 主题 | CSS token 深浅 | Slint `Theme` 深浅（启动选择） | 🟡 运行时切换见 R2 |
| i18n | locale JSON + provider | 无 | ❌ GAP-P2-4 |
| 设置在应用间共享 | `settings.json` | 未接入 | ❌ GAP-P0-1 |
| 数据目录共享 | `~/Library/Application Support/ComicSuite` | 同（库/状态库/注册表共用） | ✅ |

---

## 附录 D：本盘点的复现方法

代码变动后可以按下面几条命令重新统计（仓库根目录执行）：

```bash
# 书库命令清单（103 条）
sed -n '/invoke_handler/,/])/p' rust/apps/library/src/lib.rs

# 阅读器命令清单（29 条）
sed -n '/invoke_handler/,/]);/p' rust/apps/reader/src/lib.rs

# 前端 UI 规模
wc -l web/packages/library-app/src/*.tsx web/packages/library-app/src/*.ts \
      web/packages/reader-app/src/*.tsx  web/packages/reader-app/src/*.ts

# 原型 UI / 逻辑规模
wc -l slint-poc/ui/*.slint slint-poc/src/*.rs slint-poc/src/*/*.rs

# 原型界面回调（= 原型的功能面）
rg -n '^\s+callback ' slint-poc/ui/app.slint slint-poc/ui/reader.slint
```

更新本文档时请同步：第 1.3 节数字、附录 A/B 的状态列、第 5 节风险表的"现状证据"。
