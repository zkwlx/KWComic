# 12 Tauri 版 ↔ Slint 原型：功能差距盘点与补齐路线


> **历史文档（2026-09-29 标注）**：本文的对照基线（Tauri 版）已整体退役，`rust/apps/*`、`web/`、`crates/{ipc,desktop}`
> 均不存在（见 [`docs/14`](./14-tauri-retirement.md)）；附录里的命令映射与差距清单保留作历史，
> 其中仍有效的待办（P2-3 文件关联 / P2-4 i18n / P3-2 截图回归 / P3-3 性能基线 / P3-4 打包）继续沿用本文的任务 ID。

> 本文档回答一个问题：**Slint 原型（`apps/`）相对当前 Tauri 版，功能还差哪些、差多少、按什么顺序补。**
>
> 盘点日期：2026-09-28；口径见第 1 节；逐条清单见附录 A/B/C。
> 相关文档：`05`（书库功能详规）、`06`（阅读器功能详规）、`07`（UI/快捷键）、`08`（路线与任务）、`11`（迁移方案）、`13`（原型开发环境搭建）。

---

## 1. 盘点口径与结论

### 1.1 对照方法

| 对照面 | Tauri 版来源 | Slint 原型来源 |
|---|---|---|
| 命令面 | `rust/apps/library/src/lib.rs` 的 `generate_handler!`（103 条）、`rust/apps/reader/src/lib.rs`（29 条） | `crates/app/src/library/app.rs`、`crates/app/src/reader/app.rs` 与两个 `.slint` 的回调 |
| 界面面 | `web/packages/{library-app,reader-app,ui}`（17,903 行 TS/TSX） | `crates/app/ui/*.slint`（2,062 行） |
| 平台面 | `rust/apps/library/src/tray.rs`、`watch.rs`、`crates/desktop/*`、`tauri.conf.json` | `crates/app/src/common.rs`、`library/mod.rs`、`reader/mod.rs`、`bundle.sh` |
| 需求面 | `docs/05`、`docs/06`、`docs/07`、`docs/08` | 同左（原型就是按它们做的） |

状态标记：**✅ 有等价实现** / **🟡 部分实现或残缺** / **❌ 未做** / **n/a 同进程下无意义**（见 `11` 附录 A）。

### 1.2 一句话结论

Slint 原型已经打通**书库浏览/管理链路**与**阅读主链路**（命令面：书库 86% / 阅读器 83%，见 §1.3），
差距收敛到三块——**书库的少数长尾功能**（ComicVine / 导航栈 / 搜索语法帮助）、
**阅读器的高级能力**（瓦片交付 / 放大镜 / 自动滚动 / 完整设置面板）、
**横切与工程**（i18n / 文件关联 / 测试 / 截图回归 / 性能基线 / 打包 / CI）。
其中只有一项必须换方案而不是照搬：**PDF**（Tauri 靠 WebView 的原生查看器，Slint 没有 WebView，
必须接 pdfium，见 §5 R1）。

### 1.3 覆盖度数字

| 层 | Tauri 版 | Slint 原型 | 覆盖 |
|---|---|---|---|
| 书库命令 | 103 条（其中 3 条 YDB 已移除、2 条同进程下 n/a） | ✅84 / 🟡5 / ❌9 | **88%** |
| 阅读器命令 | 29 条 | ✅21 / 🟡3 / ❌3（另 2 条同进程下 n/a，不计入） | **83%** |
| 书库 UI 代码 | 约 7,886 行非测试 TS/TSX | 书库侧 21 个 `.slint`（app / card / sidebar / inspector / widgets / 9 个对话框与浮层）约 6,300 行 | 约 80% |
| 阅读器 UI 代码 | 约 4,231 行非测试 TS/TSX | 阅读器侧 8 个 `.slint`（reader + 工具栏/底栏/浮层）约 1,630 行 | 约 39% |
| Rust 应用层 | 5,652 行（`rust/apps/{library,reader}`，含 `renderer`/`page_cache`） | 12,641 行（`crates/app/src`，含两个状态机、渲染池、磁盘缓存与单测） | — |
| 测试 | core 单测 + 前端 vitest 约 5,081 行 + criterion 基准 | 69 项单测 + 3 条 Slint 集成用例（书库：打开/搜索/目录/导入/Esc；阅读器：翻页与进度落库）；截图回归与性能基线仍未做 | 约 35% |

### 1.4 差距分类（决定补齐顺序）

1. **能力缺口（做不到）**：PDF、瓦片交付、磁盘交付缓存 —— 影响"迁移后少功能"的风险最高。
2. **基础设施缺口（缺了会返工）**：设置持久化、i18n、快捷键全表 —— 每个后续功能都会踩到。
3. **管理类功能缺口（量大但机械）**：元数据编辑、整理、编号、重复、维护、ComicVine、统计。
4. **平台集成缺口**：托盘、单实例、文件关联、文件监听、窗口铺满。
5. **工程缺口**：测试、截图回归、性能基线、打包签名、CI。

---

## 2. 书库功能对照

> "Tauri 版"列中的命令名可对照附录 A；POC 的实现位置见 `crates/app/src/library/`、`crates/app/ui/app.slint`。

| 功能块 | Tauri 版 | Slint 原型 | 差距 |
|---|---|---|---|
| 库生命周期 | 建/开/信息/注册表 + 重命名 + 移除 + 重新定位 + 侧栏库下拉 | ✅ 工具栏「库 ▾」下拉切换（当前库打勾）+ 库管理对话框（重命名 / 重新定位 / 移除）+ 排序偏好持久化（GAP-P1-9） | ✅ |
| 扫描 | 增量 + 暂停/恢复 + 单本重扫 + 失败明细（`scan_error`） | 增量 + 进度（100ms 节流）+ 取消 + 封面生成 + 单本重扫（GAP-LIB-A）+ 自动更新暂停（菜单「文件 → 自动更新」，GAP-LIB-B） | 🟡 失败明细仍缺（core 的 `ScanSummary` 只有计数，无逐文件错误） |
| 导入 | `library_import_paths`（把外部路径拖进库） | ✅ 拖入文件/文件夹 → 复制进**当前目录**（无目录视图时进库根）→ 静默增量扫描（GAP-LIB-A） | ✅ |
| 目录操作 | 新建/重命名/删除目录 + 目录访达定位 | ✅ 侧栏目录右键：新建子目录 / 重命名 / 删除（废纸篓）/ 在访达中显示；新建后自动选中新目录（GAP-LIB-A） | ✅ |
| 网格交互 | 多选（⌘/⇧）+ 批量条 + 右键菜单（打开/已读/收藏/标签/列表/重扫/删除）+ 悬停信息卡 | ✅ ⌘/⇧ 多选 + 工具栏「多选」模式（勾选框）+ 批量条（全选/清空/已读/收藏/批量编辑）+ 右键菜单（打开/编辑信息/已读/收藏/访达/加入选择）+ 悬停信息卡（页数/体积/进度/评分）（GAP-P1-2）。标签/列表/重扫/删除等右键项随各自任务补 | ✅ |
| 详情面板 | 元数据 + 标签/列表归属 + 封面页/自定义封面/重置 + 第三方阅读器命令 | ComicInfo 字段 + 进度 + 评分 + 收藏/已读 + 打开阅读器 + 访达 + 封面操作（P1-6）+ 第三方阅读器（右键菜单，见下） | ✅ |
| 搜索 | 语法引擎（47 字段）+ 语法帮助对话框 + 独立计数缓存 | ✅ 语法引擎 + 220ms 防抖 + **语法帮助对话框**（字段表直接来自 core 的 `SEARCH_FIELDS`，点「用这个例子」回填搜索框） | ✅ |
| 排序 | 12 键 + `sortPreference` 持久化 | 12 键（不持久化） | ❌ 持久化 |
| 导航栈 | `navigation_state`（前进/后退 + 每视图滚动位置） | ✅ 工具栏 ◀ ▶ + 编辑菜单（⌘[ / ⌘]）：范围切换压栈（上限 50），恢复视图/搜索/排序/选中/网格滚动位置；**跨重启恢复未做** | 🟡 |
| 默认列表 | 全部/收藏/未读/在读/高评分/最近 + 计数 | 同 | ✅ |
| 标签 | 增/删/改名/改色 + 给漫画打标签（右键） | ✅ 工具栏「标签」管理对话框（新建/改名/改色/删除）+ 卡片右键勾选归属（计数与侧栏同步）（GAP-P1-7） | ✅ |
| 阅读列表 | 增/删/改名/排序 + 拖拽排序 + 头部组件 | ✅ 新建/改名/删除 + 右键勾选归属 + 侧栏「阅读列表」分区筛选（按 `ordering` 排列）+ 卡片 `◀/▶` 调整列表顺序（GAP-P1-7） | 🟡 拖拽改为 ◀/▶（有意差异） |
| 元数据编辑 | 编辑器（5 组字段、标签化输入、批量）+ 写回 ComicInfo + 导出 + 删除 | ✅ 编辑器 20 字段（只写改过的字段 + 乐观锁）+ 写回 + 导出 XML + 清空 + **批量编辑**（多选后只填要改的字段）（GAP-P1-1） | ✅ |
| 封面操作 | 设封面页 / 自定义封面 / 重置 / 导出封面 / 缓存统计与清理 | ✅ 信息面板「封面」一节 + 卡片右键菜单（设为封面页…/自定义封面…/重置封面/导出封面…/清理封面缓存）；改完失效内存封面并重取，信息面板显示缓存占用（GAP-P1-6） | ✅ |
| 阅读状态 | 进度/已读/评分/收藏 + `sync_reader_state` + 进度 socket | 同（含 socket 自动同步） | ✅ |
| 整理 | `organize_*` 6 条 + 对话框（预览/应用/撤销/未完成） | ✅ 右键「重命名文件…」「整理到文件夹…」：模板 + 六类状态预览 + 应用 + 撤销本次 + 未完成批次提示（GAP-P1-3） | ✅ |
| 编号 | `assign_numbers_*` 4 条 + 对话框 | ✅ 右键「按当前顺序分配期号…」：起始/步长/只处理未编号项 + 冲突预览 + 应用 + 撤销本次 / 撤销上一次（GAP-P1-3） | ✅ |
| 重复检测 | `duplicates*` 4 条 + 对话框 | ✅ 工具栏「重复」：分组清单 + 保留项/待删勾选 + 删除副本（废纸篓）+ 忽略/取消忽略 + 导出 CSV + 清理缺失（GAP-P1-4） | ✅ |
| 维护 | `maintenance_*` 9 条 + 对话框（备份/恢复/修复/重建/诊断） | ✅ 「库管理 → 维护…」：立即备份 + 备份列表（恢复/删除）+ 快速/深度检查 + 重建索引 + 体检当前库/任意库目录 + 修复库目录（GAP-P1-5） | ✅ |
| Comic Vine | 3 条 + 对话框（API Key 设置） | 无 | ❌ |
| YDB（LIB-31） | 3 条 + 导入导出对话框 | **功能取消（2026-09-29）**：Tauri 版的 3 条命令、core `ydb` 模块、IPC DTO/生成类型、前端对话框已整体删除（见 `docs/05` LIB-31 与 `CHANGELOG.md`） | n/a |
| 统计 | `library_stats` + 统计对话框 | ✅ 工具栏「统计」对话框（2026-10-01 重做视觉：KPI 卡片 + 分段条 + 柱状图 + 榜单 + 库占用）：总量/页数/体积、阅读状态、库信息（库目录/数据库/封面缓存体积）、评分/出版社/年代分布、最近 30 天、最大 10 部、采样标注；另有「更新库/打开库目录/刷新」（GAP-P1-8） | ✅ |
| 删除 | 单删 / 批量删 / 清理缺失 / 缺失计数 | ✅ 右键/批量条「删除…」→ 移入废纸篓 或 仅移除记录（二次确认）+ 清理缺失记录（GAP-P1-4） | ✅ |
| 第三方阅读器 | `check_third_party` / `open_third_party` + 命令模板设置 | ✅ 设置面板「第三方阅读器」命令模板（本地校验 + 程序存在性提示）+ 卡片右键「用第三方阅读器打开」（没配模板就不出现），占位符替换与参数数组复用 core 的 `third_party` 模块 | ✅ |
| 背景图 / 继续阅读 | 封面背景层（LIB-37）+ 继续阅读横幅（LIB-17） | 无 | ❌ |
| 服务器面板 | `ServerPanel`（绑定/端口/配对/二维码，M7） | 无（`apps/server` 是独立应用，不在桌面迁移范围） | 🟡 见第 4 节 |
| 托盘 | 打开书库 / 继续阅读 5 项 / 暂停自动更新 / 退出 | ✅ 原生系统托盘：图标 + 四项菜单 + `closeToTray`/`startHidden` 两个设置；「暂停自动更新」与主菜单同一份状态（GAP-P2-1） | ✅ |
| 文件监听 | `notify` + 1.5s 去抖 + 自动增量扫描 + 前端刷新 | ✅ `app/watch.rs`（notify 递归 + 1.5s 去抖 + 自动增量扫描，忽略 `.comiclibrarian/` 避免自触发；可暂停）（GAP-P2-5 / GAP-LIB-B） | ✅ |
| 窗口 | 启动铺满显示器工作区（`apply_work_area`） | ✅ 启动时最大化到工作区（`--windowed` 关；多显示器/缩放交给系统）（GAP-P2-6） | 🟡 用「最大化」等价 |
| 损坏库处理 | 修复/重建/重新定位对话框 | 打开失败只弹提示 | ❌ |

---

## 3. 阅读器功能对照

| 功能块 | Tauri 版 | Slint 原型 | 差距 |
|---|---|---|---|
| 打开来源 | CLI + 拖放 + ⌘O + 打开文件夹 + 最近 + **单实例 socket** + `pending_path` | ✅ CLI + 拖放 + ⌘O/⇧⌘O 文件夹对话框 + 最近（20 条、缺失置灰）+ **单实例**：已有阅读器在跑时把路径写进 `open.sock`，复用同一窗口跳转（GAP-P2-2/P2-7）；书库「打开阅读器」同样 socket 优先 | ✅ |
| 模式 | 单页 / 双页 / 连续 + **条漫模式** + 逐页旋转覆盖 | 单页 / 双页 / 连续（+ 阅读方向 RTL + 封面单独成页）+ **平铺总览（READ-29，Slint 版新增）**；连续里可切「普通 / 条漫」（条漫 = 页间 0 间距 + 按宽度适配 + 设备像素比上限 1.5×）+ **逐页旋转覆盖**（READ-10：`R` / `⇧R` 只转当前页，菜单 / 面板可「应用到全部页」，落阅读状态库） | 🟡 条漫只差**长图纵向切片**（见 R3）；🟡 **宽幅跨页**：宽高比启发式 + 独占一屏已做（R11 第①步），落库/手动标记未做；模式/方向只有工具栏 + 裸键 `D/M/C`，**没有菜单项** |
| 适配与缩放 | 工具栏「适配」组：整页/宽度/高度/原始（与右键菜单的适配整页/适配宽度/适配高度/原始尺寸同口径）+ 0.25×–8× + 视口尺寸防抖 | 同 + 8px 阈值防抖 | ✅ |
| 导航 | 快捷键全表 + 页码跳转 + 缩略图流 + 队列（上一部/下一部 + 末尾提示） | 裸键全表（翻页/适配/模式/旋转/书签/缩放）+ 修饰键走原生菜单 + 页码输入 + 缩略图条 + 队列 + ✅ **末尾提示**（最后一屏再往后翻弹「已到末尾 · 下一部：XXX」横幅，再按一次才切换；连续模式要求滚到底） | ✅ |
| 图像调整 | 亮度/对比度/伽马 + 默认值持久化 + 逐页旋转 | 亮度/对比度/伽马 + 「存为默认」（`imageFiltersDefault`，READ-19）+ **逐页旋转覆盖**（READ-10：逐页角度 + 整本默认，落阅读状态库） | ✅ |
| 缩放算法 | nearest / bilinear / lanczos3 可设 | ✅ 设置面板「缩放算法」三档 + 落库 `imageScaling`（此前那行写「固定 Lanczos3」是盘点时的旧状态） | ✅ |
| 缓存与交付 | 内存缓存 + **磁盘交付缓存**（键含尺寸/滤镜/算法/质量）+ 统计与清理 | 内存页面 LRU + 解码 LRU + ✅ **磁盘交付缓存**（键含内容哈希/页/尺寸/滤镜/旋转/算法；GAP-P0-4） | 🟡 瓦片交付仍缺 |
| 瓦片交付 | `zoom > 1.2` 走 tile；长条页切片 | 整页重渲染（受 16M 像素预算限制） | ❌ |
| 性能设置 | 低性能模式 / 预取页数 / 内存预算 / 缓存上限 / 合成层滚动 / 缩略图软件渲染 / 外部 7z·unrar 后备 | ✅ 低性能模式、预取屏数、内存预算、磁盘缓存上限、缩略图流预设与软件渲染开关、**外部 7z / unrar 后备**（`externalArchiveFallback` 面板开关 → `SessionManager::set_external_archive_fallback`，内置后端打不开时用系统工具，下一次打开生效）都在设置面板里且落库；❌ 「合成层滚动」（Slint 无对应开关） | 🟡 |
| 缩略图流 | stripe / overlapped 预设 + 软件渲染开关 + 高倍虚拟化 | 缩略图条（ListView + 懒加载）+ ✅ 设置面板里的 stripe / overlapped 预设与「软件渲染」开关（都落库） | 🟡 高倍虚拟化 / 降级仍未做 |
| 放大镜 | 圆形/方形、尺寸与倍数可调 | ✅ 单页 / 双页跟随指针的镜片（READ-20，见 §7.2）：`⌘Y` 开关（菜单）、`[` / `]` 尺寸（120–420，步进 40）、`⌥[` / `⌥]` 倍数（1.5–8，步进 0.5）、矩形 / 圆形 / 圆环、边缘缓动、越界翻转并夹在窗口内；内容用**专属渲染**（当前屏 × 倍数，同滤镜 / 旋转），指针移动只挪镜片、不重渲染；低性能模式自动缩小并提示 | ✅ 未做：`⌘0` 重置（仍是「重置为适配整页」）、`zoom > 1.2` 从现成瓦片裁剪（依赖 R3） |
| 自动滚动 | rAF 驱动、滚轮暂停、末尾停止、低性能模式禁用 | ✅ 连续模式下 `⇧⌘↓` 开关（菜单）+ 设置面板速度档（0.5/1/2/4×）：16ms 定时器推进 `content-y`、滚轮/按键/指针活动立即暂停、到末尾自动停并提示、低性能模式禁用并提示；❌ 四方向与「先横后竖/先竖后横」两轴序策略、⌥↑/⌥↓ 速度快捷键 | 🟡 |
| 导出 | 保存当前页 + 页码范围 + 冲突处理 + 取消 | ✅ 文件菜单「保存当前页…」(⌘S，另存为 JPG)、「导出全部页…」与「导出页码范围…」(⇧⌘S：范围表达式 `5-12` / `1,3,5-9`、JPG/PNG/WebP、是否套用图像调整、非法表达式红字并禁用导出) + 同名文件预检（覆盖/跳过/取消）+ 进度写轻提示 + 「取消导出」 | ✅ |
| 问题面板 | 失败页清单 + 跳过 + 占位页 + 面板（落库） | ✅ 失败页清单 + 跳转 + 跳过（跳过页交付占位图）+ 工具栏计数徽标（GAP-P0-5）。**问题清单是会话内存态**——Tauri 版同样没有落库（规格里的 `problem` 表实际未实现） | ✅ |
| PDF | raw-only 会话 + `comic://raw` 交给 WebView 原生查看器（`PdfView`） | **不支持**（页数 0 / 打不开） | ❌ 需 pdfium（见 §5 R1） |
| 书签 | 3 槽 + ⌥1/2/3 设置 + 1/2/3 跳转 + 书签对话框 | 3 槽 + 1/2/3 智能切换（空位设置 / 同页清除 / 其它跳转）+ **书签对话框**（⌘B：三格缩略图 + 页码 + 跳转 / 设为当前页 / 清除，「无效书签」红字提示）+ 进度条标记点 + 读到书签页的短提示 | ✅ |
| 进度 | 状态库 + 通知书库 + 读到末页自动已读 | 状态库 + 通知书库 + at-end 状态 | ✅ |
| 设置面板 | 完整（上面各性能/渲染项）+ 快捷键覆盖 | 图像调整 / 背景 / 方向 / 封面单页 / 书签 / 缩放算法 / 预取 / 内存预算 / 低性能 / 连续模式 / 自动滚动速度 / 缩略图流 / 磁盘缓存 / 放大镜（形状 / 尺寸 / 倍数 / 边缘缓动）；❌ 快捷键覆盖编辑器 | 🟡 |
| 全屏与工具栏 | 原生全屏 + 全屏下自动隐藏工具栏 | ✅ 原生全屏（⌃⌘F）+ 工具栏/底栏 overlay：**只在全屏**空闲 2s 自动收起，鼠标移动 / 任意按键 / 滚动 / 点击唤回（手动 ⌘⇧T 收起后不再自动唤出）；窗口模式一直显示 | ✅ |
| 最近列表 | 20 条 + 单条移除 + 重新定位 + 缺失置灰 | 20 条 + 缺失置灰（点击只提示「已不在原位置」）；**单条移除/重新定位**要等 core 给出写入口（现在只有 `recent`/`clear_recent`）（GAP-P2-7） | 🟡 |

---

## 4. 横切与工程能力对照

| 项 | Tauri 版 | Slint 原型 | 差距 |
|---|---|---|---|
| 设置持久化 | `settings.json`，30+ 键（`SettingKey` 枚举，见 `docs/03` 第 7 节） | ✅ 读写**同一份** `settings.json`（复用 `comic_core::settings::SettingsStore`）；POC 可改 10 个键，其余键原样保留（GAP-P0-1） | ✅ |
| i18n | zh-CN / en 两套 locale JSON + provider + `check-i18n.sh` | ✅ `.slint` 全量 `@tr` + en `.po`（297 条）+ 语言设置 + `scripts/check-i18n.sh` 门禁；Rust 侧 445 行中文按基线只降不升（GAP-P2-4） | 🟡 |
| 主题 | CSS token 深浅两套 + 低性能模式 | Slint `Theme` 深浅两套（**启动时选择**） | 🟡 运行时切换有 Skia 重绘问题（R2） |
| 快捷键 | 全表 + 用户覆盖 + 冲突检测编辑器 | 裸键走 `KeyBinding`、⌘/⌥ 组合走原生 `MenuBar`（见 R8）；书库 9 项 + 阅读器 22 项（GAP-P0-2）；**用户覆盖与冲突编辑器未做** | 🟡 |
| 无障碍 | Web 侧 aria 标注 | Slint `accessibility` 已开启，但未加 `accessible-label` | 🟡 |
| 原生菜单 | 未使用（工具栏在页面内） | ✅ 两个应用都加了 macOS 原生 `MenuBar`（文件/编辑/显示…）；**不是为了对齐 Tauri，而是 ⌘ 组合键在 Slint 下唯一的可用通道**（见 R8） | 🟡 有意偏离 |
| 托盘 | `tray.rs`（Tauri tray-icon） | ✅ Slint `SystemTrayIcon`（Cargo 打开 `system-tray` feature）：macOS 走 NSStatusBar、Linux 走 ksni，无托盘宿主时 Slint 内部降级（不建图标、不保活事件循环） | ✅ |
| 单实例 / 参数转发 | reader open socket + `pending_path` | ✅ 阅读器抢 `reader/open.sock`，第二个实例转发路径后退出；书库 `open_in_reader` socket 优先（GAP-P2-2） | ✅ |
| 文件关联 | `tauri.conf.json`（实际未声明） | ✅ `package.sh` 给**阅读器**写 `CFBundleDocumentTypes`（cbz/cbr/cb7/cbt/epub/pdf）；双击/「打开方式」的 Apple Event 由 `crates/app/src/common/finder_open.rs` 给 winit 的 `NSApplicationDelegate` 补 `application:openURLs:` 收（`class_addMethod`，全仓唯一一处 `unsafe`）；书库拿到漫画文件转交阅读器、拿到库目录当库打开（GAP-P2-3） | ✅ |
| 剪贴板 | 未接入 | 无 | 与 Tauri 对齐 |
| 更新检查 | 计划中，未实现 | 无 | 与 Tauri 对齐 |
| 日志 | `tracing` + 应用数据目录日志文件 | `tracing` + `target/app.log`（`CS_LOG` 控制级别） | ✅ |
| 数据兼容 | 库文件 / 状态库 / 设置文件 | 直接复用同一份数据目录与 schema | ✅ |
| 测试 | core 单测 + vitest（5,081 行）+ criterion 基准 | 单测 + 4 个集成用例（书库主链路、阅读器翻页、整理/重复、**截图回归**）+ criterion/应用级性能基线（2026-09-29 起） | ✅ |
| 打包 | Tauri bundle（dmg/nsis/appimage…）+ 签名公证流程 | ✅ `scripts/package.sh`：release 构建 + 图标（`assets/app-icon-{library,reader}.png` → 两个 `.app` 各自的 `AppIcon.icns`）+ 文件关联声明 + `dist/Comic Suite/*.app` + 校验过的 DMG；**签名/公证与 Windows/Linux 产物待做**（GAP-P3-4） | 🟡 |
| CI | GitHub Actions（fmt/clippy/test/打包） | 🟡 已接入 fmt/clippy/test + `check-i18n.sh`（`ci.yml` 的 `apps` 作业）；打包与冒烟未接 | 🟡 |
| 性能验收 | `bench-results/*.json` + `docs/11` §10.2 门槛 | ✅ `bench-results/p3-3-*.txt`（criterion）+ `p3-3-app-*.json`（应用级探针）；4K 页 158.9 ms → **104.8 ms 达标**（2026-09-30 缩放改超采样后），帧时间仍量不到（R9） | 🟡 |

---

## 5. 迁移风险登记（按影响排序）

| # | 风险 | 现状证据 | 影响 | 缓解 / 下一步 |
|---|---|---|---|---|
| R1 | **PDF 无 WebView 可用** | `comic-reader-core::open_source` 对 `.pdf` 返回 `RawOnlySource`（页数 0），Tauri 侧靠 `comic://raw` + WebView 原生查看器渲染 | 高（迁移后直接少一个格式） | ✅ 方案已验证（GAP-P0-6 spike，见 §7.2）：`pdfium-render 0.9.4` + bblanchon 预编译 `libpdfium.dylib` 动态加载 + 按页渲染到 RGBA；**尚未做**：会话集成与三端打包（macOS 已验，Windows/Linux + 签名/公证待办） |
| R2 | **Skia 运行时整窗换主题局部不重绘** | 实测：切到浅色后 `Theme.bg` 已是 `#f7f7f8`，但只有部分区域重绘；`Window::request_redraw()` 只能补一部分；启动时定主题则完全正常 | 中（影响 `docs/11` §3.5/§3.7 主题落地） | 列为迁移 spike 第一项；先按"启动时选择 + 跟随系统"落地，运行时切换另立项 |
| R3 | 大图/长条缺瓦片交付 | 原型用"像素预算裁剪"（单页 16M 像素 / 连续 6M）替代切片 | 中（超高分辨率页放大后不如 Tauri 版清晰） | 补 `render_tile_from_image` 路径 + 视口切片缓存 |
| R4 | 设置与 i18n 基础设施缺失 | 原型无 settings 读写、文案硬编码 | 中高（后续每个功能都要返工） | 先做 GAP-P0-1 / GAP-P2-4 |
| R5 | 20,000 项库未验证 | 原型一次查询建全量模型，未做滑动窗口 | 中（`docs/11` §10.2 门槛未达） | 补滑动窗口 model + 按 `docs/11` §10.4 协议测冷启动/滚动帧时间 |
| R6 | 无障碍标注缺失 | Slint accessibility 已开，但未标注 | 低（`docs/08` M8-8 已决定不专项） | 随手标注关键元素即可 |
| R7 | 测试与 CI 为空 | 原型已有 69 项单测 + 3 条 Slint 集成用例，但截图回归/性能基线与 CI 仍缺 | 中（回归无保护） | 按 GAP-P3-1/2/5 继续补 |
| R8 | **Slint 1.18.1 的 winit 后端在 macOS 上不投递修饰键状态**，且 Apple 平台沿用 Qt 约定把 **⌘ 与 ⌃ 对调** | 事件探针实测：按 ⌘F 收到的 `KeyEvent` 是 `text="f"、meta=0/ctrl=0/shift=0`（纯裸键），`i-slint-backend-winit` 的 `KeyboardInput` 分支只设 `text`、从不设置 `modifiers`；`muda.rs` 又把 slint 的 `control` 映射成 macOS 的 ⌘、`meta` 映射成 ⌃ | 高（`docs/07` §5 的快捷键表绝大多数是 ⌘ 组合，2–3 天的 GAP-P0-2 会因为"按了没反应"直接卡住） | 两个应用加原生 `MenuBar`：⌘/⌥ 组合交给系统菜单（muda → NSMenu，实测 ⌘F/⌘W/⌥⌘I/⌘, 生效），裸键继续用 `KeyBinding`；`.slint` 里 **写 `Control` 才等于 mac 的 ⌘**。升级 Slint 时优先复查这一条 |
| R9 | **`Window::set_rendering_notifier` 在 winit + Skia(macOS) 下不回调** | 探针实测：装上回调后跑满 8s（页面/缩放/滚动都在重绘）**一次都没触发**（`RenderingSetup` / `AfterRendering` 皆无）；`SkiaRenderer` 的源码里有调用点，但 winit 的 `WinitSkiaRenderer::render()` 走的路径没到那里 | 中（量不到合成器帧时间与 p95 帧间隔，P3-3 只能用墙钟指标） | 后续改用 winit 层的 `RedrawRequested`（`i-slint-backend-winit` 的 `CustomApplicationHandler`，需在 `select_backend` 里直接构造后端）或升级 Slint 后复测；见 GAP-P3-3 §7.2 |
| R10 | **阅读器在 4K 页连翻时 RSS 冲到 ~2 GB** | 复测（release + 探针）：默认设置连翻 20 页 **2.1–2.4 GB**；把 `memoryBudgetMb` 压到 128、`pageCacheMb=0`、`prefetchPages=0` 后仍 **1387 MB**，而同一时刻 `页面缓存 used_bytes` 只有 **109 MB**（说明不是页面缓存超预算）。冷开一屏时 RSS 已经 ~1 GB，而缓存计入 48 MB。双页 4K 跨页的**交付图本身是 4096×3042 ≈50 MB**（Retina 2× 的 2048×1521 显示尺寸），一次连翻会产生 20+ 张互不相同的交付图。2026-09-30 复测：30 页 4000×6000 单页/平铺都是 **2.2–2.5 GB**（渲染提速没有改变内存） | 中（`docs/11` §10.2 空载内存门槛 ≤120 MB；连翻峰值要单独定档） | 已做：**磁盘写队列从无界改成上限 4 条**（`reader/disk_cache.rs`，队列满就丢这次落盘、内存缓存仍有效；实测一轮连翻触发 3 次丢弃）。剩余待查：交付图在**我们自己的缓存之外**被谁持有（Slint/Skia 的图片纹理缓存嫌疑最大）——下一步：拿 `vmmap` 细分区域、试「降低交付预算（按窗口而不是源尺寸）」与「复用同一块像素缓冲」，或升级 Slint 后复测 |
| R11 🟡 | **宽幅跨页（`is_double_page`）**：第①步已做，第②步未做 | ✅ 已做（2026-09-29）：`crates/app/src/reader/wide_pages.rs` 的**宽高比启发式**（宽/高 > 1.15 且宽 > 前 20 页中位宽 × 1.5）+ `comic_reader_core::spreads_with_wide_pages`（宽页独占一屏、相邻页顺延），打开/切模式时后台探测逐页尺寸后自动重排并提示「检测到 N 张宽幅跨页」；❌ 未做：`page_index` 表与落库（`is_double_page`）、**手动标记跨页**、文件名启发式（`1011.jpg`）、ComicInfo `Pages` 元数据、展开顺延的写回 | 中（未做部分：目前每次打开都要重新探测一遍尺寸，也没有手动纠正入口） | 第②步：按 `docs/03` §2.3 建 `page_index` 表并写入尺寸/宽页标记（顺带省掉重复探测），再接手动切换与写回 |
| R12 🟡 | **目录树右键菜单还差两项**：LIB-09 列出的「更新此文件夹」（只扫子树）与「设为根」 | ✅ 已做（2026-09-30）：虚拟化列表、↑↓←→ 键盘导航 + 自动滚入视口、展开状态持久化（库内 `sidebarExpandedFolders`）、面包屑点击跳转、层级参考线、双击展开、新建子目录自动展开祖先链；❌ 未做：**「更新此文件夹」需要给 `ScanOptions` 加子树范围**（现在 `scan_library` 的 `mark_missing` / `sync_folders` 都是全库口径，直接复用会把子树外的漫画标成 missing），**「设为根」**要先定义「树的显示根」这个状态（含清除入口），都不适合顺手加 | 低（日常用「更新库」覆盖；两项都不影响浏览） | 若要做：`ScanOptions` 加 `under: Option<String>` 并让 `mark_missing` / `sync_folders` 只在该前缀内生效（带单测）；「设为根」作为书库应用的视图状态（不写库）并在面包屑上给「返回全部目录」 |

---

## 5b. 统计面板：候选补充数据（2026-10-01，待用户拍板）

现状（`docs/05` LIB-43）已经能统计：漫画数 / 目录数 / 总体积 / 总页数、阅读状态（已读 / 在读 / 未读 / 收藏）、
评分分布、出版社 Top 10、年代分布、最近 30 天「每天打开过的漫画」、体积最大的 10 部、库占用
（数据库 + 封面缓存）。下面这些是**目前没统计**、但数据已在库里（除注明外）可以直接加一项 SQL 就出来的：

| 候选 | 数据来源 | 代价 | 备注 |
|---|---|---|---|
| 格式分布（CBZ / CBR / CB7 / PDF / 目录…） | `comic.path` 后缀 | 一条 SQL | 与「未支持格式」的排查有关 |
| 体积分档（<10 MB / 10–50 / 50–200 / >200） | `comic.size_bytes` | 一条 SQL | |
| 页数分档（<20 / 20–50 / 50–100 / 100–300 / >300） | `comic_info.num_pages` | 一条 SQL | |
| 作者 / 系列 / 标签 Top N | `comic_info.writer` / `series` / `comic_label` | 一条 SQL + 一个分组 | 出版社已做，这几个同构 |
| 入库时间线（按 `comic.added` 分月新增多少部） | `comic.added` | 一条 SQL | 「我什么时候扫进来的」 |
| 数据健康度（缺失文件 / 重复组 / 没提取到封面的本数） | `comic.missing` / `content_hash` 分组 / `comic_info.cover_file IS NULL` | 复用已有查询 | 一眼看出库要不要维护 |
| 阅读时长 / 打开次数排行 | `comic_info.reading_seconds` / `open_count` | ✅ 已做（2026-10-01） | 阅读器开账本（闲置 15 分钟以上不计时），书库开着 / 打开库时按 hash 对账合并；统计面板「阅读排行（TOP 10）」两栏展示 |
| 每月阅读量趋势 / 每次打开的事件流水 | **需要新埋点** | 中等 | 现在只有「累计时长 + 累计次数 + 最后一次打开时间」，还原不了「哪天读了多少」；真要做要在阅读器里记事件表（新表 + 写回 + 清理策略） |

## 6. 明确不算差距的项

盘点时要避免把下面这些算成"Slint 版少做了"：

1. **`apps/server` + WebUI（M7）**：按 `docs/11` §1.3，浏览器 WebUI 重写不在桌面迁移范围；服务器继续用 Rust + React 独立构建。
2. **三视图（网格 / 封面流 / 经典列表）**：`docs/07` 第 2 节要求，但 **Tauri 版实际只实现了网格**（`web/packages/library-app` 中没有 flow/classic 视图代码）。原型只做网格与 Tauri 版对齐。
3. **系统词典（⌘D）、剪贴板、自动更新**：Tauri 版同样未实现或标 △/计划中。
   **2026-10-04 补充决定**：⌘D 与它依赖的"PDF 文本选择"（`docs/06` READ-23 / READ-27 后半）**不做**——
   全仓库只有文字型 PDF 有文本层（EPUB 只支持图片型固定版式，CBZ/CBR 没有文本），而漫画的对白在图里，
   对应能力其实是 OCR（成本 / 质量不可接受）。留着这条记录是为了下次有人提"补文本选择"时先看结论。
4. **`ping` / `frontend_log`**：同进程下无意义，`docs/11` 附录 A 已判为删除。
5. **移动端、Finder QuickLook**：`docs/11` §1.3 明确的非目标。

---

## 7. 补齐路线（建议顺序）

> 预估按单人开发、每天 4–6 小时有效编码折算；ID 用于后续在 `docs/08` 或 issue 中引用。

### P0：让原型变成"能日常用"（约 2–3 人周）

| ID | 任务 | 依赖 | 验收 | 预估 |
|---|---|---|---|---|
| GAP-P0-1 ✅ | **设置基础设施**：`settings.json` 读写（与 Tauri 版**同文件同字段名**）+ 两个应用启动注入 + 覆盖已用到的键（阅读区背景、缩放算法、预取页数、内存预算、缓存上限、默认滤镜、低性能模式、缩略图预设、连续模式…） | — | 改设置重启后保留；Tauri 版读同一文件不报错 | 3–5 天 |
| GAP-P0-2 🟡 | **快捷键全表**：`docs/07` §5 阅读器 28 项 + 书库 21 项（含 ⌘G 跳页、F/W/H/0/1、D/M/C、⌘F 缩略图、⌘⇧T 工具栏、⌥1/2/3 书签等） | — | 表内 ✅/⭐ 项逐条可用；冲突有提示 | 2–3 天 |
| GAP-P0-3 ✅ | 阅读器**全屏 + 工具栏自动隐藏**（连续滚动时隐藏、停手恢复） | — | 与 Tauri 版行为一致 | 1–2 天 |
| GAP-P0-4 ✅ | 阅读器**磁盘交付缓存**：键 = 内容哈希+页+目标尺寸+滤镜+旋转+算法；LRU + 上限设置 + 统计/清理 UI | GAP-P0-1 | 第二次打开同一本书命中磁盘缓存（日志可验证）；上限生效 | 3–4 天 |
| GAP-P0-5 ✅ | 阅读器**问题面板**：失败页清单 + 跳过 + 占位 + 面板（并落 `problem` 表） | — | 损坏 fixture 覆盖；失败页不阻塞翻页 | 2–3 天 |
| GAP-P0-6 🟡 | **PDF spike**（pdfium）：三端预编译库获取、按页渲染到 RGBA（复用页面渲染池）、签名/公证与 rpath、加载失败降级为"外部打开" | — | 三端能渲染同一 PDF fixture；产出结论与打包清单 | 3–5 天 |

### P1：书库管理闭环（约 3–4 人周）

| ID | 任务 | 验收 | 预估 |
|---|---|---|---|
| GAP-P1-1 ✅ | 元数据编辑器（单条 + 批量 + 写回 + 导出 + 删除元数据） | 写回后的 `ComicInfo.xml` 与 Tauri 版字节等价 | 5–7 天 |
| GAP-P1-2 ✅ | 网格多选 / 批量条 / 右键菜单 / 悬停信息卡 | ⌘/⇧ 多选、批量操作与 Tauri 版一致 | 3–4 天 |
| GAP-P1-3 ✅ | 整理（预览/应用/撤销/未完成）+ 编号（预览/应用/撤销/上一次） | 中断恢复用例通过；撤销后文件与库一致 | 4–6 天 |
| GAP-P1-4 ✅ | 重复检测（忽略/删除/导出）+ 删除（单删/批量/清理缺失） | 真实文件系统用例通过；缺失不丢用户状态 | 2–3 天 |
| GAP-P1-5 ✅ | 维护（备份/恢复/修复/重建/诊断/路径修复） | 备份可恢复；损坏库 fixture 覆盖 | 3–4 天 |
| GAP-P1-6 ✅ | 封面操作（封面页/自定义/重置/导出/缓存统计与清理） | 与 Tauri 版缓存键与失效规则一致 | 2 天 |
| GAP-P1-7 ✅ | 标签与阅读列表 CRUD + 归属编辑 + 拖拽排序（Slint 用 ◀/▶ 等价交互） | 与 Tauri 版行为一致；计数同步 | 3–4 天 |
| GAP-P1-8 ✅ | 统计对话框 + 库信息面板 | 统计值与直接 SQL 一致 | 1–2 天 |
| GAP-P1-9 ✅ | 库生命周期补齐（库下拉切换/重命名/移除/重新定位；损坏库向导仍缺） | 多库切换 ≤300ms；重新定位后进度不丢 | 2–3 天 |
| GAP-LIB-A ✅ | 拖入导入（LIB-08）+ 库内目录操作（LIB-33）+ 单本重扫（LIB-03）+ Esc 关层顺序搬进 Rust | 见 §7.2 记录 | 3–4 天 |
| GAP-LIB-B 🟡 | 文件监听「暂停自动更新」（托盘 GAP-P2-1 的前置语义，UI 暂放「文件」菜单） | 见 §7.2 记录 | 0.5 天 |

### P2：平台集成（约 1–2 人周）

| ID | 任务 | 验收 | 预估 |
|---|---|---|---|
| GAP-P2-1 ✅ | 托盘（打开书库 / 继续阅读 5 项 / 暂停自动更新 / 退出） | 见 §7.2 记录 | 2–3 天 |
| GAP-P2-2 ✅ | 单实例 + 参数转发（reader open socket + `pending_path`） | 第二次打开复用同一窗口并跳转 | 1–2 天 |
| GAP-P2-3 ✅ | 文件关联（cbz/cbr/cb7/cbt/epub/pdf）+ "打开方式" | 见 §7.2 记录：`package.sh` 声明 `CFBundleDocumentTypes`，Apple Event 由 `finder_open.rs` 接；双击/`open -a` 实测进阅读、书库转交阅读器 | 1–2 天 |
| GAP-P2-4 ✅ | i18n（locale JSON → Translator + `@tr`/属性注入，扩展 `check-i18n.sh` 扫描 `.slint`） | 见 §7.2：`.slint` 全量 `@tr` + en `.po`（308 条）+ Rust 侧 `crate::tr!` + 目录（323 条）+ 语言设置 + `check-i18n.sh` 进 CI；剩余 44 行是多行日志与分类关键词（基线锁住） | 2–3 天 |
| GAP-P2-5 ✅ | 文件监听 + 1.5s 去抖 + 自动增量扫描 | 拖入 3 个 CBZ，2s 内出现在网格 | 2 天 |
| GAP-P2-6 ✅ | 窗口铺满工作区 + 多显示器/缩放因子 | 与 `apply_work_area` 行为一致 | 1 天 |
| GAP-P2-7 🟡 | 打开文件夹对话框 + 最近列表增强（缺失置灰已做；移除/重新定位缺 core 写入口） | READ-02/26 交互一致 | 1–2 天 |

### P3：工程与验收（约 1–2 人周）

| ID | 任务 | 验收 | 预估 |
|---|---|---|---|
| GAP-P3-1 🟡 | Slint testing backend 用例（打开/翻页/搜索/整理关键路径，锁 `i-slint-backend-testing` 版本） | 见 §7.2 记录：书库主链路 + 阅读器翻页已覆盖；整理/维护对话框与事件级用例仍缺 | 3–4 天 |
| GAP-P3-2 ✅ | 截图回归（同一 fixture 同一尺寸 + 阈值） | 见 §7.2：`crates/app/tests/screenshots.rs` + 基线 `tests/screenshots/*.png`（**本地资产，不进 git**）；基线缺失时该用例跳过（CI 因此不拦视觉回归）；阈值 0.5% 差异像素 | 2 天 |
| GAP-P3-3 ✅ | 性能基线（按 `docs/11` §10.4 协议：冷启动/冷页/连翻/滚动/缩放/内存） | 见 §7.2：criterion（`bench-results/p3-3-*.txt`）+ 应用级探针（`bench-results/p3-3-app-*.json`）都跑通并入库；**帧时间**暂缺（Slint 的 rendering notifier 在该组合下不回调，见 R9） | 3–4 天 |
| GAP-P3-4 🟡 | 打包（图标、签名、公证、dmg/nsis/appimage） | 见 §7.2 记录：macOS 已出「图标 + 文件关联声明 + DMG」的 `package.sh`；签名/公证（需 Developer ID）与 Windows/Linux 产物仍缺 | 3–5 天 |
| GAP-P3-5 🟡 | CI 矩阵 + 冒烟脚本 | 见 §7.2 记录：fmt/clippy/test + i18n 门禁已接；打包与真机冒烟未接 | 2–3 天 |

### 7.1 建议的第一个迭代

如果要"先把原型做扎实"，建议按 **GAP-P0-1 → GAP-P0-2 → GAP-P0-4 → GAP-P0-3 → GAP-P0-5** 做：
前两项消除返工风险，第三项直接对齐 `docs/11` §10.2 的性能门槛方向，后两项补齐阅读器最常用的两个交互缺口。
PDF（GAP-P0-6）可以并行做 spike，结论出来再决定是否进 P1。

### 7.2 完成记录（按 ID，倒序追加）

#### 阅读器：平铺铺满 / 工具栏唤回 / 右侧面板浮层（2026-09-30，用户反馈）

用户报了四件事：① 平铺全屏时顶栏仍占内容空间；② 顶栏自动隐藏后，键盘 / 翻页等操作也会把它弹出来；
③ 平铺内容（尤其页数少、只剩一行时）没有铺满窗口；④ 窗口右边一大块白、漫画被挤窄。

- **① 顶栏占位**：`tile_inset` 改为「全屏或工具栏收起时为 0」——全屏下工具栏是浮层且会自动隐藏，
  不再让出那 46px；窗口模式仍让开顶部（避免内容被常显的工具栏挡住），底栏同显隐所以上下各让一条。
- **② 唤回规则**：`ToolbarVisibility::on_activity` 不再把 `AutoHidden` 变回 `Shown`（只重置空闲倒计时）；
  新增 `on_top_strip_hover`——`reader.slint` 在工具栏收起时实例化一条顶部热区（`height = 工具栏高 + 4`），
  指针进入即调用 `reveal-toolbar`。手动收起（`⌘⇧T`）仍不受影响。真机复核（cua 驱动）：
  按 `←` 翻屏后 AX 树里**没有**工具栏按钮；点页面中间也没有；指针移到窗口顶部才出现全部按钮。
- **③ 铺满**：`tile::layout_screen` 排完两条带后再整体缩放
  （`scale = min(视口宽 / 最宽带，视口高 / 整块高)`，间距一起缩放），宽或高至少占满一个；
  末屏只剩 1 页时会放大到填满视口高。单测覆盖单页 / 两页 / 稀疏末屏，`reader_flow` 断言
  「窗口模式让开 46px、全屏从 y=0 开始且整块铺满窗口高」。
- **④ 右边大块白**：三个右侧面板（缩略图 128px / 调整 248px / 文件问题 300px，
  浅色主题下是白底）原先作为**布局列**参与排版，把页面区挤窄。现在它们移进 `page_area` 作为
  **浮层**（`x = page_area.width - self.width`、随工具栏显隐调整 y/height、加 18px 投影），
  页面区始终占满窗口。真机复核：⌘F 打开缩略图面板前后，平铺格子位置与尺寸完全不变（面板盖在右侧）。
- **验证**：`fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` 全绿；
  `reader_flow` 新增平铺铺满 / 全屏 inset 断言，`tile` 单测 11 条，`toolbar` 单测 5 条；
  截图回归 `reader-tile` / `reader-panel` 重生成（tile 显示两带铺满、panel 显示浮层不挤页面）；
  真机（全屏 + 平铺）逐项复核四个现象。
  顺带修了截图测试的假阴性：`wait_until` 之前只跑一次事件循环，可能被别处残留的 `quit_event_loop()`
  提前打断而误判失败；现在超时前反复重进事件循环，且先跑一拍再判定（避免读到上一部漫画的旧状态）。

#### 阅读器窗口状态 / 平铺缓存 + 书库目录树（2026-09-30，用户反馈）

用户反馈四件事：① 书库左栏目录列表还是 demo 水平（多层目录 + 上千本）；② 上次全屏 + 平铺，
打开下一部却是窗口模式；③ 打开漫画有「从小到大填充窗口」的动画；④ 平铺模式应该缓存比单页 /
双页多得多的页数。

- **③ 从小到大**：两层原因。窗口是 `show()` 之后才 `set_maximized`，macOS 走 Zoom 动画；
  同时首张交付图用的是渲染参数的默认 900×700 / 1×，随后才被真实视口（窗口尺寸 × 设备像素比）
  的结果替换。现在 `apply_work_area` 在 `show()` 之前调用（最大化作为**窗口创建属性**生效，
  日志可见 `winit create_window ... maximized: true, visible: false`），打开漫画前先
  `sync_viewport_from_window` 把窗口尺寸 / 像素比写进渲染参数。回归用例：
  `reader_flow` 断言单页交付高度 = 窗口逻辑高度（改回旧顺序立刻失败：700 vs 860）。
  **踩坑记录**：只把最大化提前还不够。`i-slint-backend-winit` 的 `set_visibility`
  在**首次 show** 时，如果 `has_explicit_size == false`，会用组件的 preferred 尺寸
  `resize_window()` 一次——刚创建好的最大化窗口会被拽回 1440×900（真机实测
  3716×2054 → 2880×1800 → 稳定在 2880×1800，看起来就是"窗口模式"）。
  解法：`apply_work_area` 里先 `window.set_size(window.size())` 设一次显式尺寸（只影响这条分支，
  不改窗口实际大小），再 `set_maximized(true)`；复核窗口稳定在工作区尺寸（1858×1055）。
- **② 全屏没恢复**：`restore_fullscreen_on_start` 原先在 `App::new`（`ui.show()` 之前）执行，
  AppKit 对未映射窗口的 `toggleFullScreen` 静默无效，而 Slint 侧已把「已请求」记成「已全屏」。
  现在在 `run()` 里 show 之后启动一个看门狗：50ms 轮询「窗口尺寸已经不是 preferred 尺寸」（原生
  窗口已就绪）再请求全屏，最多 1.2s 兜底；另外 UI 线程新增 `start_window_state_watch`，把**系统**
  改变的全屏状态（绿灯按钮 / 系统 Esc）也写回 `display.fullscreenOnStart`。
  真机验证：日志 `按设置恢复全屏 waited_ms=50 mapped=true` + `工具栏自动隐藏 fullscreen=true`
  （自动隐藏只在全屏生效，所以这条就是"真的全屏了"的证据）。
- **④ 平铺缓存**：`push_tile_screen` 铺完当前屏后再预取相邻屏（前后各 `prefetchPages` 屏、
  总页数上限 48；纯逻辑 `tile::adjacent_screen_starts` 带单测），预取按请求序号过期丢弃；
  窗口尺寸变化不再清空页面缓存（键含格子视口，旧条目不会被误用）。平铺打开时也先取逐页尺寸，
  首屏直接用真实比例排版（不再先按 1.4 兜底再重排）。真机验证（60 页漫画、窗口模式）：
  一屏 8 页 + 预取两屏 = 请求到第 24 页，全部 `viewport=(269, 404)`（= 800×1200 页的真实比例）。
- **① 目录树**：按 `docs/05` LIB-09 的 2026-09-30 小节重写侧栏——统一行模型 + `ListView`
  虚拟化（同一个 `VecModel` 增量更新）、层级参考线、↑↓←→ 键盘游标 + 自动滚入视口、
  展开状态落库恢复、面包屑点击跳转、双击展开、新建子目录自动展开祖先链。
  未做两项登记为 R12。
- **验证**：`fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace`（含
  `library_flow` 新增键盘导航 + 面包屑 + 展开持久化断言、`reader_flow` 首屏尺寸断言、
  `tree_nav` 单测、`tile` 相邻屏单测、截图回归新增 `library-tree` 基线）/
  `check-i18n.sh` 全绿；真机跑过书库与阅读器（窗口创建属性 maximized、全屏恢复、平铺预取）。

#### 阅读器交互修订：工具栏「只在全屏自动隐藏」+ 平铺 1:1 交付（2026-09-29，用户反馈）

- **背景**：用户实测两点——① 平铺总览里的每页看着发虚；② 窗口模式下（连续/平铺）工具栏会自己收起来，
  而且收起来之后只有 `⌘⇧T` 能唤回，移动鼠标没反应。
- **平铺发虚的根因**：`request_tile_page` 里设备像素比被 `TILE_MAX_SCALE = 1.5` 截断。Retina（2×）上
  交付图只有显示框的 0.75 倍，Slint 再放大 1.33× 贴到格子里 → 一定发虚。改成与单页/双页同一口径
  （`MAX_SCALE = 2.0`，交付像素 = 显示框 × 设备像素比），日志可见 `display=(269.0, 404.0)` →
  `width=538 height=808`（正好 2×）；平铺格子小、一屏十来页，内存代价可以忽略。
- **工具栏交互（docs/06 READ-14 定稿）**：新增 `crates/app/src/reader/toolbar.rs` 状态机
  （`Shown / AutoHidden / ManualHidden`，纯函数 + 5 项单测）：
  - 看门狗只在 `fullscreen` 下才收起（窗口模式永远不自动隐藏）；
  - 自动收起后，鼠标移动 / 任意按键 / 滚动 / 点击 / 拖拽都会唤回，并重新计时；
  - `⌘⇧T` 手动收起的状态不会被自动唤回（再按一次才显示）；进出全屏都回到「显示」；
  - 首次自动收起时给一次提示：「全屏下工具栏会自动隐藏：移动鼠标 / 按任意键 / ⌘⇧T 可以唤出」。
- **鼠标移动为什么要单独轮询**：Slint 的指针事件会被正文的 `TouchArea` / `Flickable` 命中，铺在最底层的
  活动探针在正文上收不到 `move`——这正是「移动鼠标没用」的原因。macOS 上改用 `NSEvent.mouseLocation()`
  （safe API，objc2-app-kit 的 `NSEvent` feature）每 250 ms 取一次位置，位移超过 0.5 点即算活动；
  其它平台仍走 `ui-activity`。
- **顺带**：自动滚动自己推进 `content-y` 触发的 `ui-activity` 不再算用户活动（否则全屏下工具栏永远收不起来）。
- **验证**（沙盒 `HOME` + 独立 bundle id 的调试实例，避免干扰用户正在跑的 release）：
  - 窗口模式 + 连续滚动，静置 4 s：工具栏仍在（改前 2 s 就会隐藏）；
  - 进全屏 3.2 s：日志 `工具栏自动隐藏 idle=2088 fullscreen=true`，AX 里工具栏消失，并弹出一次唤出提示；
  - 之后鼠标移动 / 点击空白处：日志 `鼠标移动唤出工具栏`（轮询路径）与 `工具栏因活动唤出`，
    工具栏回来、再静置 2 s 又自动收起（日志只在状态变化时打印，不再是每 250 ms 一条）；
  - 平铺模式：`display=(269.0, 404.0)` → 交付 `538×808`，截图里 7 页两带排布、文字锐利。

#### READ-10 ✅ 逐页旋转覆盖（2026-09-29）

- **背景**：`docs/06` READ-10 要求旋转是**逐页**状态（+ 可应用到全部页），Slint 版此前只有「整本
  一起转」——`docs/12` §3 的模式行与图像调整行都记着这个 ❌。
- **实现**：
  - **数据**：core 的 `reader_state.page_rotation`（JSON `{"7":180}`）与
    `SessionManager::set_rotation(id, page, degrees)` **本来就有**（Tauri 期实现），但
    `OpenedComic` 没把覆盖读出来 —— 这次只补了这个字段（core 的 1 行改动 + 1 个字段，见下面的
    「core 改动」说明）。会话规则：某页角度 == 整本默认 → 删掉该页覆盖；`page = None` →
    写到整本默认并清空全部覆盖。
  - **渲染**（`crates/app/src/reader/pages.rs`）：`RenderSpec.rotation` 换成 `rotations: [Rotation; 2]`
    （一屏最多两页），**在双页拼接之前**逐页旋转，再统一做滤镜；缓存键里的
    `rotation` 也换成 `rotations=A-B`，避免不同页角度的旧图命中。放大镜 / 缩略图 / 连续 / 平铺
    四条渲染入口都按「该页的有效角度」传（`Current::rotation_for` / `rotations_for`）。
  - **交互**：`R` / `⇧R` 转当前页（界面 `rotation` 属性 = 当前页的有效角度）；菜单「旋转本页
    （R / ⇧R）」与「把旋转应用到全部页」；设置面板也有「把旋转应用到全部页（R 只转当前页）」。
  - **core 改动**（AGENTS §6 要求写进 docs/12）：`crates/reader/src/session.rs` 的
    `OpenedComic` 增加 `page_rotation: HashMap<u32, u16>` 字段并在打开时从会话状态读出。
    理由：逐页角度本来就在状态库里，只是打开时没暴露；不改它就只能把覆盖状态再存一份到 app 层
    （重复来源）。**风险低**：纯新增字段，无 schema 变更、无行为分支。
- **验证**：`reader_flow`——第 2 页转 90° → 第 3 页仍是 0°（逐页生效）→ 第 3 页也转 90° →
  「应用到全部页」后第 2 页是 90° → 第 7 页单独转 180° → 等状态库里出现 `"7":180` →
  重开同一本：第 7 页仍是 180°（落库 + 读回）；截图回归新增 `reader-rotation`（图案 fixture
  左上角的红条转到右上角，肉眼可见）；`fmt` / `clippy -D warnings` / `test --workspace` /
  `check-i18n` 全绿。
- **未做**：旋转 180° 的「按页独立缩放」微调（规格没有）。

#### READ-17 ✅ 书签对话框（⌘B）+ 进度条标记 + 到页提示（2026-09-29）

- **背景**：三格书签与 `1/2/3` 智能切换早就有，`docs/07` §5.1 的 `⌘B`「书签对话框」一直没做
  （`docs/12` §3 书签行记着「键位与对话框」）。
- **实现**：
  - 新组件 `crates/app/ui/reader-bookmarks-dialog.slint`：三格（`ReaderBookmarkItem`：位号 / 页码 /
    缩略图 / 状态）——空位显示「未设置」、加载中显示「第 N 页（缩略图加载中…）」、
    页码超出当前文件显示红字「无效书签」；每行「跳转 / 设为当前页 / 清除」；
  - Rust：打开时按需请求三格缩略图（复用缩略图交付，缩略图回来时若对话框开着就刷新模型）；
    新增 `clear_bookmark`（显式清除，与 `set_bookmark` 的「同页再按 = 清除」互补），
    两者共用 `set_bookmark_value`（写内存 + 落库 + toast + 刷新对话框）；
  - 底栏进度条按页码比例画三个**书签标记点**（`reader-bottom-bar.slint`）；
  - 翻到书签页时短提示「书签 N」（`goto_page`，`docs/06` READ-17 的最后一条交互）；
  - 菜单「书签 → 书签对话框…」（⌘B）；`Esc` 先关对话框。
- **验证**：`reader_flow` 场景——设第 3 / 第 5 页书签 → 打开对话框 → 两格缩略图就绪（状态 1 且
  图非空）→ 第三格是空位 → 清除第一格后模型与 `bookmark1` 同步变空 → 关闭；
  截图回归新增 `reader-bookmarks`（顺带修掉卡片高度写死导致「关闭」按钮溢出卡片的问题）；
  另修平铺截图的两处抖动：书签场景把进度停在第 5 页，平铺截图先回第 1 页；平铺模式空闲 2s 会
  自动隐藏工具栏，截图前固定为「显示」并等 150ms 动画走完。`fmt` / `clippy -D warnings` /
  `test --workspace` / `check-i18n` 全绿。
- **未做**：书签重命名/备注（规格里没有）；对话框不做批量清除。

#### 外部 7z / unrar 后备接进设置（2026-09-29）

- **背景**：core/会话层早就支持「内置后端失败 → 调系统 `7z`/`unrar`」（`comic_archive::open_path_with_fallback`
  + `SessionManager::set_external_archive_fallback`），但 Slint 版从没消费 `externalArchiveFallback` 这个设置键
  （docs/12 §3 性能设置行一直记着）。
- **实现**：设置面板「性能与渲染」新增开关「外部 7z / unrar 后备：开/关」（附一句说明：7z / RAR
  内置打不开时会调系统工具，需自行安装，下一次打开生效）；`SettingKey::ExternalArchiveFallback` 落盘；
  `apply_settings` 把值同步给会话管理器。
- **验证**：`settings` 单测（默认关 → 写 true → 落盘键名 `externalArchiveFallback` → 重新加载仍为 true）；
  `reader_flow` 断言面板开关把 UI 属性与 `settings.json` 都改成 true；`reader-panel` 截图基线重生成
  （能看到新区块）；`fmt` / `clippy -D warnings` / `test --workspace` / `check-i18n` 全绿。
- **未做**：真正走外部工具的端到端用例（需要机器上装 7z/unrar 并造一个内置解压不了的 7z fixture）。

#### READ-22 ✅ 导出页码范围对话框（2026-09-29）

- **背景**：`docs/07` §5.1 的 `⇧⌘S` 是「导出页码范围…」，此前只做了「导出全部页」的目录版
  （范围表达式与范围对话框待补）。
- **实现**：
  - 新组件 `crates/app/ui/reader-export-dialog.slint`：居中卡片 + 半透明遮罩，含范围输入框
    （占位符「如 5-12」）、格式（JPG / PNG / WebP）、「套用图像调整」勾选、校验行与
    取消 / 导出到目录…按钮；
  - Rust 侧：`parse_range` 做校验（空串 = 全部页），合法时提示「将导出 N 页（第 X 页起）」、
    非法时红字并禁用导出；确认后选目录 → 组装 `ExportRequest`（命名 = 书名 + 三位页码）→
    同名预检（覆盖 / 跳过 / 取消）→ 后台导出（进度 + 可取消），与「导出全部页」共用
    `export_after_conflict_check`；
  - 菜单：`⇧⌘S` 改为「导出页码范围…」，「导出全部页…」仍可点；`Esc` 先关对话框。
- **验证**：`reader_flow` 场景——空范围提示「将导出全部 N 页」→ `1-2` 解析成 2 页 →
  `abc` 红字并禁用 → 格式切 WebP → 关掉滤镜开关 → `Esc` 关对话框且不退出；
  截图回归新增 `reader-export-dialog`；`fmt` / `clippy -D warnings` / `test --workspace` /
  `check-i18n` 全绿。
- **未做**：JPG 质量滑杆（固定 88）；导出页码范围不支持自选命名模板（固定「书名 - 第N页」）。

#### READ-03 ✅ 末尾提示：最后一屏再往后翻才切下一部（2026-09-29）

- **背景**：上一部 / 下一部与队列早就可用，"翻到最后一页继续下一页时提示下一部"一直没做
  （`docs/12` §3 导航行最后一项）。
- **实现**：
  - 打开漫画时顺便取 `adjacent_path(Next)` 的 **队列标题**（`comic_reader_core::queue_title`，去扩展名）
    写进 `next-title`；
  - `step_page` 到边界（`step_target` 返回同一页）且方向是「往后翻」时：第一次只弹横幅
    （`show-end-prompt`），横幅开着时再按一次 `→` 才 `open_adjacent(1)`；任何其它导航先收起横幅；
  - 连续模式额外要求**已滚到底**（复用自动滚动的内容高度计算），避免在最后一页中途误弹；
  - UI：顶部居中的横幅「已到末尾 · 下一部：XXX」+「打开下一部」+「✕」。
- **验证**：`reader_flow` 场景——打开自然序里第一部（《宽幅 006》，有下一部）→ 翻到最后一页 →
  再翻弹出提示且标题非空 → 「✕」收起后不换书 → 再翻又出现 → 第二次翻真的打开下一部（页数变化）；
  截图回归新增 `reader-end-prompt`；`fmt` / `clippy -D warnings` / `test --workspace` /
  `check-i18n` 全绿。
- **未做**：横幅没有「不再提示」开关（`docs/03` 无对应设置键）。

#### READ-20 ✅ 放大镜（2026-09-29）

- **背景**：`docs/06` READ-20 / `docs/07` §5.1 的放大镜一直没做（Tauri 版在 M4 做过同款，
  本次按同口径移植：尺寸 120–420 / 步进 40、倍数 1.5–8 / 步进 0.5、默认矩形 220×160 @2×）。
- **实现**：
  - **UI**（`crates/app/ui/reader.slint`）：跟随指针的镜片 + 三种形状（矩形 / 圆形 / 圆环）、
    边缘缓动（指针到页面外时把放大区域夹在页面边界内）、**越界翻转**（优先右下方 16px，
    贴近右 / 下边缘时翻到另一侧，最后夹在窗口内）。镜片坐标 / 可见性做成 `out` 属性
    （`magnifier-visible` / `magnifier-lens-x|y`），集成用例直接断言。
  - **内容**：Rust 侧按「当前屏的显示尺寸 × 倍数」提交一张**专属渲染**（`RenderKey.purpose = 3`，
    与主图同滤镜 / 旋转 / 算法），交付到 `magnifier-image`；指针移动只挪镜片、**不触发重渲染**。
    结果按「最近一次请求的 key」判定，翻页后旧图不会盖上来。专属渲染未就绪时回退成主图放大。
  - **入口**：菜单「放大镜（⌘Y）」+ 工具栏按钮；裸键 `[` / `]` 调尺寸；菜单 `⌥[` / `⌥]`
    调倍数（⌘/⌥ 组合在 Slint 1.18 只能走原生菜单，见 R8）；设置面板新增「放大镜」区块
    （开关 / 形状 / 尺寸 ± / 倍数 ± / 边缘缓动）。规格状态是会话内的，与 Tauri 版一致不落库。
  - **低性能模式**：开启放大镜时自动把尺寸缩到 ≤160px 并提示一次（`docs/04` 的内存策略）。
  - **顺带修一个真 bug**：缩略图条（128px）与调整面板（248px）之前只用 `visible` 隐藏，
    而 **Slint 的布局不会跳过不可见元素**——两个侧栏一起把页面区压窄 376px（1280 的窗口里页面区
    只有 904）。改成在 `reader.slint` 里用 `if (...)` 实例化；真机截图能看到页面区恢复整宽。
- **验证**：
  - `reader_flow` 新增场景：开镜 → 专属交付宽 = 主图宽 × 倍数 → `⌥]` 换倍数后重取 → `[` / `]`
    档位与 120 下限 → 形状 / 边缘缓动 → 连续模式拒绝；并用 `Window::dispatch_event(PointerMoved)`
    断言「跟随 + 越界翻转」。
  - 截图回归新增 `reader-magnifier`（棋盘格 fixture：镜片里的格子明显更大、光标处像素落在镜片中心）
    与 `reader-panel`（设置面板 + 放大镜区块）。
  - 真机（winit + Skia，⌘Y 经 osascript 触发）：日志 `放大镜已开启 width=220.0 zoom=2.0`，
    `screencapture -l` 截图里镜片跟随光标、内容放大正确。
  - `fmt` / `clippy --workspace -D warnings` / `test --workspace` / `check-i18n` 全绿。
- **未做**：`⌘0` 重置放大镜（现在 `⌘0` 仍是「重置为适配整页」）；`zoom > 1.2` 时从现成瓦片裁剪
  （依赖 R3，现在走专属渲染，效果等价但会多一次整屏渲染）；连续 / 平铺模式里的放大镜。
- **顺带修门禁**：`scripts/i18n_check.py` 的日志识别只在单行内生效，跨行 `tracing::xxx!(…)`
  里的中文会被误判成「硬编码用户文案」（本次新增的日志就撞上了）。改成先跟踪跨行日志块，
  再按行判定；基线随之从 44 降到 31（只降不升）。

#### LIB-38 导航历史（前进 / 后退 + 滚动位置）（2026-09-29）

- **实现**：
  - `crates/app/src/library/nav_stack.rs`：`NavEntry`（视图 key / 搜索词 / 排序与方向 / 选中项 /
    网格滚动位置）+ 双栈（上限 50，新导航清空前进栈），带 3 条单测；
  - `library/app/view.rs`：`select_item` 在切范围前 `push_nav_entry()`；`go_back` / `go_forward`
    取出目标层后恢复范围（走 `select_item_without_nav`，不再压栈）+ 搜索/排序/选中 +
    `pending_scroll`（行模型是异步重建的，刷新完成后再把 `content-y` 落回去）；
  - UI：工具栏「◀ ▶」（越界禁用）+ 编辑菜单「后退 / 前进」（⌘[ / ⌘]）+ `can-go-back/forward` 属性；
    `ListView.content-y <=> grid-scroll-y`（`viewport-y` 在 1.18 已弃用）。
  - 顺带修一个测试暴露的老 bug：切到「收藏」时视图标题没改（一直显示「全部漫画」）。
- **验证**：集成用例场景 10——`未读 → 收藏 → 后退 → 前进 → 后退`，每步断言标题与按钮可用性；
  截图回归基线在工具栏多出 ◀ ▶ 后重新生成（`library-main` 等 4 张）；
  `fmt` / `clippy -D warnings` / `test --workspace` / `check-i18n` 全绿。
- **未做**：跨重启恢复（`lastNavigationState`，需要库设置读写 + 启动时应用）；「活动漫画」
  （信息面板当前项）也进栈；搜索/排序按原规格是「就地替换」，不压栈。

#### LIB-10 搜索语法帮助对话框（2026-09-29）

- **实现**：搜索框右侧新增「?」按钮 → `LibraryContentDialogs` 里的帮助浮层：
  - 顶部是语法规则摘要（`:` 包含 / `=` 相等 / 比较运算符 / AND·OR·NOT / `"引号"` / 日期字段按天数）；
  - 下面是**字段表**，直接由 core 的 `comic_library_core::SEARCH_FIELDS`（47 条闭集：名称/类型/分组/示例）
    生成（`crates/app/src/library/search_help.rs`）——不抄第二份，core 加字段时对话框自动跟上；
  - 每行「用这个例子」把示例填进搜索框并走同一条 `search_changed` 链路。
- **验证**：集成用例场景 9——帮助表行数 ≥40、`show-search-help` 可开、点示例后 `search_text == "rating>=4"`；
  截图回归新增 `library-search-help` 基线（表头/字段名/按钮都在）；`fmt` / `clippy -D warnings` /
  `test --workspace` / `check-i18n` 全绿。
- **未做**：`docs/05` 提到的「复制示例」用「填入搜索框」替代（Slint 侧剪贴板写入需要一个后端 API，
  本轮没接）；快捷预设下拉（未读/在读/…）已有侧栏与筛选代替。

#### LIB-34 第三方阅读器集成（2026-09-29）

- **背景**：core 早在 Tauri 期就有 `third_party` 模块（模板 → 参数数组、三个占位符、`NotFound` /
- 立刻退出的 stderr 摘要），但 Slint 版没有入口，`docs/12` §2 一直记着 ❌。
- **实现**：
  - 设置面板新增「第三方阅读器（LIB-34）」区块：`LineEdit` 输入命令模板，输入即校验
    （`validate_third_party_template`），**没通过就不落盘**并在下面显示原因；通过后写入
    `thirdPartyReaderCommand`，状态行显示「已保存：<程序>」或「已保存，但找不到程序：<程序>」。
  - 卡片右键菜单新增「用第三方阅读器打开」，**只在模板非空时出现**（`third-party-configured` 属性）；
    点击后取漫画绝对路径 + 阅读状态里的当前页 + 库根，交给 `spawn_third_party`（参数数组、不过 shell）。
  - `SettingKey::ThirdPartyReaderCommand` 在写入时再做一次 core 校验，坏模板进不了 `settings.json`。
- **验证**：
  - `crates/app/tests/library_flow.rs` 场景 8：把模板指向一个记录参数的临时脚本 →
    `invoke_open_third_party` 后脚本被调用，参数正是 `["…/xx.cbz", "--page", "1"]`（3 个参数、
    无 shell 展开）；`third-party-configured` 为真。
  - 截图回归新增 `library-settings` 基线（测试后端 + Skia），对话框里能看到新区块与「未配置…」状态。
  - `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` 全绿；
    `check-i18n.sh` 通过（.slint 311 条、Rust 333 条都有译文）。
- **未做**：模板里 `{page}` 用「状态库里的当前页」（首次打开为 1）；`{library_root}` 已支持但 UI 没演示。

#### GAP-P3-2 ✅ 截图回归（书库主窗口 + 阅读器单页）（2026-09-29）

- **实现**：`crates/app/tests/screenshots.rs`（一个 `#[test]`，因为测试后端每进程只能初始化一次）：
  - 后端用 `i_slint_backend_testing` 的 **Skia 光栅化**（dev-dependency 打开 `renderer-skia`，
    与产品同一条渲染路径），窗口固定 1280×860，`Window::take_snapshot()` 拿 RGBA 缓冲；
  - 场景 1「书库主窗口」：临时库 + 4 部脚本生成的 CBZ（颜色固定）→ 打开库 → 等网格 4 行 + 封面异步解码
    → 截图；场景 2「阅读器单页」：同一 fixture → 打开 → 等 `has-comic && !page-loading` → 截图；
  - 基线 `crates/app/tests/screenshots/*.png`（**本地资产，不进版本库**，用户 2026-10-03 要求）；
    判据「单通道差 > 12 的像素占比 ≤ 0.5%」；失败时把实际图写到 `target/screenshot-diff/<名字>.png`
    并打印差异比例；`UPDATE_SCREENSHOTS=1` 本地重生成基线；本地没有基线的场景打印「跳过」后继续
    （全新 clone / CI 不会因为没有基线而失败，代价是 CI 不拦视觉回归）。
- **验证**：连续 3 次运行都是 0 差异（同一台机器上是确定性的：固定 fixture、固定窗口、固定渲染器）；
  故意把基线的一块区域涂红后跑测试 → `差异 10.901%（阈值 0.500%）` 失败、实际图落盘，恢复基线后重新通过
  （证明这个门禁真的会拦）。
- **注意**：基线是「macOS + Skia + 系统字体」的产物，换平台/大改字体时要重新生成；
  没有做多 DPI 与多语言基线（英文界面目前靠 `i18n` 的检查脚本兜底）。

#### GAP-P2-4 🟡 i18n：`.slint` 全量 `@tr` + 英文目录 + 语言设置 + 门禁（2026-09-29）

- **实现**：
  - **界面文案**：`crates/app/ui/*.slint` 里 297 条显示文案全部包成 `@tr("中文原文")`
    （脚本 `scripts/i18n_wrap_slint.py`，只碰 `text:` / `title:` / `placeholder-text:` / `tooltip:` /
    `accessible-label:` / `name:`，`--check` 模式可查漏）；带变量的改成占位符形式
    （如 `@tr("已选中 {} 部", n)`），不再用「拼接碎片」——碎片译不出正确语序。
  - **英文目录**：`crates/app/ui/i18n/en/LC_MESSAGES/comic-suite-desktop.po`（297 条全部翻译，
    domain = 包名，`build.rs` 用 `with_bundled_translations` + `DefaultTranslationContext::None` 编进二进制）；
    没命中的 msgid 回退中文原文。
  - **语言设置**：`SettingKey::Language`（`system` / `zh-CN` / `en`）+ `crates/app/src/i18n.rs`
    （在第一个组件创建之后调 `slint::select_bundled_translation`）；书库「设置 → 界面语言」
    三选一，落盘后提示「重启后生效」——Slint 的翻译是全局的，运行时切换要重建窗口（`docs/07` §7）。
  - **门禁**：`scripts/check-i18n.sh`（`scripts/i18n_check.py`）查三件事——`.slint` 文案是否都有 en 翻译、
    `.po` 有没有过期条目、Rust 侧硬编码中文行数是否超基线；`scripts/i18n-baseline.json` 记现状
    （当前 `slint_missing: 0`、`rust_hardcoded: 445`），只降不升；CI 的 `apps` 作业已接。
- **验证**（沙盒 `HOME` + 真机 .app/二进制）：
  - `language: "en"`：启动日志 `界面语言已选择 language="en"`，窗口标题 `Comic Suite Library`；
    `screencapture -l`（窗口级截图）看到工具栏 `Open library / New library / Update library /
    Search: keyword / title:xxx / rating:>=4 / Sidebar / Info / Multi-select`、侧栏 `Default lists / Folders`、
    空信息面板 `Select a comic to see its details`、卡片 `28 comics`；
  - `language: "zh-CN"`：标题回到 `Comic Suite 漫画库`（原文回退路径正常）；
  - `./scripts/check-i18n.sh` 通过（0 缺失 / 0 过期 / 445 行基线）。
#### GAP-P2-4 ✅ 收尾：Rust 侧也迁进 i18n（2026-09-29，同日第二次提交）

- **实现**：
  - `crates/app/src/i18n.rs` 增加 Rust 通道：`tr(msgid)` / `tr_fmt(msgid, args)` + `tr!` 宏
    （`crate::tr!("已导入 {} 个文件", count)`，只支持 `{}` 位置占位符），当前语言由 `apply()`
    写进全局；`crates/app/src/i18n/en.rs` 是显式目录（`(msgid, msgstr)` 静态表，323 条）。
  - 迁移工具 `scripts/i18n_wrap_rust.py`：识别 `format!("…")` / 裸字面量 / 跨行 `format!(…)`，
    自动包成 `crate::tr!(…)`（命名占位符转位置式、日志宏里的字面量不动），并列出要人工处理的；
    本次共迁移 ~320 处（书库/阅读器/toast/对话框/状态条/错误文案）。
  - `scripts/check-i18n.py` 增加两条检查：`crate::tr!` 用到的 msgid 必须在 `i18n/en.rs` 里有译文、
    目录里不能有没人用的条目；基线从 445 行降到 **44 行**。
- **没迁的部分**（基线的 44 行，都是有理由的）：多行 `tracing` 日志（日志不走 i18n）、
  `reader/pages.rs` 里按中文关键词归类 core 错误的字符串（是**数据**，翻译了反而匹配不上）、
  以及少数需要命名参数的复杂消息。
- **验证**（沙盒 HOME + `language=en`）：书库窗口截图里侧栏（All comics / Favorites / Unread /
  In progress / Highly rated / Recently added）、`All folders`、网格标题、卡片副标题（`8 pages`）、
  排序下拉（`File name`）、底部状态条（`comics · 28 comics · 21 unread · 6 in progress ·
  1 favorites · 0 missing · 8 folders`）都是英文；`zh-CN` 下全部回中文；
  `./scripts/check-i18n.sh` 通过（0 缺失 / 323 条 Rust 译文 / 44 行基线）；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` 全绿
  （截图回归基线仍是中文界面，未受影响）。
- **未做**：运行时切换语言（不重启）需要重建窗口，另立项。

#### GAP-P3-3 ✅ 性能基线：criterion + 应用级探针（2026-09-29）

- **criterion（`./scripts/bench.sh`，`--quick` 10 样本；原始输出 `bench-results/p3-3-20260929-151929.txt`）**
  在 Apple M4 Pro / macOS 15.8 / 电源供电下：
  - `comic-imaging`：4K 页 4000×6000 → 1600×2400 **158.9 ms**（`docs/11` §10.2 门槛 ≤120 ms，**未达**）；
    1600×2400 源 → 1200×1800 12.3 ms；直通 31.6 µs；JPEG 编码 1600×2400 照片 16.5 ms / 线稿 11.2 ms；
  - `comic-library-core`：`library_10k/list_all` 13.4 ms、`view_counts` 2.26 ms、`folder_scope` 0.50 ms、
    `open_and_first_list` 12.8 ms、`scan_2000_files` 527 ms、covers/extract 1.21 ms。
  - **顺带修掉两个脚本 bug**（此前 `bench.sh` 从未真正跑起来）：`run.sh` 不认识 `bench` 子命令，
    把 `bench -p …` 当参数去拉起书库应用；`cargo bench` 默认还会把库目标当基准跑，
    而 libtest 不认 criterion 的 `--quick` → 两个 crate 加 `[lib] bench = false`、cmd 列表补 `bench`。
- **应用级探针（`./scripts/perf.sh 5`；`bench-results/p3-3-app-20260929-151021.json`）**：
  release 构建、每次固定窗口（`--windowed`）、沙盒 HOME + 演示库（28 部）：
  - 阅读器：进程启动 → **首屏页面就绪 323 ms**（5 次 256–743；门槛 ≤400 ms 基本达标）、
    打开后第一次翻页（未命中磁盘缓存）204 ms；连翻 20 页每次动作占用 UI 线程
    **p50 0.16 ms / p95 0.33 ms**；缩放 6 次 p50 0.08 ms；**RSS 2048 MB**（见 R10）；
  - 书库：进程启动 → 网格就绪 **188 ms**（28 部；2 万项门槛另测）、滚动 40 步每次事件
    p50 0.21 ms / p95 0.36 ms（UI 线程跟得上 60fps 输入）、**RSS 705 MB**。
- **实现**：新增 `crates/app/src/common/perf.rs`（探针骨架：进程起点、毫秒延迟统计、滚轮事件派发、
  RSS）+ `reader/probe.rs` / `library/probe.rs`（各自的阶段状态机，跑完自动退出）+ `scripts/perf.sh`
  （release 构建、N 次采样、机器信息）+ `scripts/perf_summary.py`（中位数/p95 汇总成 JSON）。
  代码里对 `--perf-probe`/`CS_PERF=1` 之外**零开销**（不建定时器、不装回调）。
- **没测到的**（R9）：合成器帧时间 / p95 帧间隔——`Window::set_rendering_notifier` 在本组合下一次都不回调
  （实测 8 秒内 0 次）；连续模式里合成 40 次滚轮事件还会让 UI 线程卡死（0% CPU、事件循环不再出回调），
  所以「滚动」这一档目前只报**每次事件的 UI 线程成本**，不报帧率。
- **未做**：2 万项真实库的冷启动与滚动（需要生成大 fixture）；Windows/Linux 上的同样探针。

#### 2026-09-30 性能专项：真实规模夹具 + 三处真瓶颈（首扫 / 平铺翻屏 / 缩放）

**口径**：Apple M4 Pro / macOS 15.8，release 构建，`--perf-probe --windowed`，沙盒 HOME；
夹具用 `fixtures/make-perf-library.py` 生成**真实文件**（仓库外 `/tmp`）：
2000 部 6 页 900×1350 CBZ（364 MB，目录三层）、80 页 2500×3600（13.5 MB）、30 页 4000×6000（11.2 MB）。
每项 3 轮取中位数；改前/改后同一台机器、同一个探针。

| 场景 | 改前 | 改后 | 手段 |
|---|---|---|---|
| 建库首扫 2000 部（`scan.scan_ms`） | 17.8 – 19.0 s | **2.86 – 3.31 s** | 入库阶段按核数并行（上限 8），数据库写入仍串行 |
| 首扫后网格就绪 | 18.0 – 19.2 s | **3.07 – 3.79 s** | 同上 |
| 平铺翻屏（80 页 2500×3600，`flip_wait` p95） | **10 000 ms 超时**（整改前每轮都超时） | **91 – 105 ms** | 修「预取任务被挤掉却不释放在途表项」的泄漏 |
| 4K 单页渲染（`render_total` p50） | 121 – 133 ms | **78 – 79 ms** | 缩放改 FIR `SuperSampling(Lanczos3,2)` + 单页不再整页拷贝 |
| 4K 平铺每格渲染（p50） | 94 – 97 ms | **63 – 65 ms** | 同上 |
| 4K 缩放一步（p50） | 68 – 73 ms | **31 – 33 ms** | 同上（criterion：4000×6000→1146×1720 59 → 30 ms） |
| 2.5K 单页渲染（p50） | 63 – 80 ms | **42 – 44 ms** | 同上 |

- **归因方法（不猜）**：先按阶段做「跳过某一环」的对照跑——首扫里封面提取
  **16.75 s / 18.33 s（91%）**、元数据 0.74 s、哈希 0.13 s、开归档+页数 0.28 s、
  其余（遍历/stat/建目录/SQLite 写入/mark_missing）0.44 s；读者侧用渲染阶段探针
  （读/解码/旋转合成滤镜/缩放）确认 4K 页的瓶颈是**缩放 ≈ 解码的 1.5 倍**。
- **平铺翻屏的根因**：预取任务被「更新的当前屏请求」挤掉时只 `continue`，没有释放
  `Inner::pending` 里的在途标记；用户翻到那一屏时请求被「已有相同的渲染在途」挡掉，
  整屏空白、`正在渲染…` 浮层不消失（探针里表现为 10 s 超时）。现在在途去重集中在
  `reader::pages::Inflight`：预取被升级为当前屏会**补交**一份当前屏任务，任务结束（含被丢弃）
  都会释放表项。顺带修掉平铺模式 `page-loading` 永不归零的问题。
- **还留在桌面上的**：4K 页解码 44 – 48 ms（zune-jpeg，无缩放解码；ImageIO 更慢 —— 实测
  4000×6000 全量 93 ms、`CGImageSourceCreateThumbnailAtIndex` 1720 57 ms、纯 Rust 30 ms）；
  阅读器 RSS 2.2 – 2.5 GB（R10 未变）；建库首扫 RSS 900 MB → 1.4 GB（8 个入库线程的
  解码暂存，扫完不回落）。

#### GAP-P2-3 ✅ Finder 文件关联（双击 / 「打开方式」）（2026-09-29）

- **难点**：macOS 双击文件不走命令行参数，走 Apple Event（`aevt`/`odoc`）。Slint 用的
  winit 后端的 `NSApplicationDelegate` 只实现 `applicationDidFinishLaunching:` /
  `applicationWillTerminate:`，没有 `application:openURLs:`，事件被系统静默丢掉；
  而 AppKit 自己的 `odoc` 处理器是在 `finishLaunching` 里注册的，早期注册会被它覆盖。
- **实现**：
  - `crates/app/src/common/finder_open.rs`（**全仓库唯一 `unsafe` 文件**，模块级 `#![allow(unsafe_code)]`）：
    取 `NSApplication.delegate()` 的**运行时类**（`WinitApplicationDelegate`），用
    `class_addMethod` 补上 `application:openURLs:`（类型编码 `v@:@@"`，IMP 是自由函数，
    路径经全局 `mpsc` 回投）；在 `select_backend()` 之后、事件循环启动之前安装——
    这时 winit 已经建好事件循环、delegate 已挂上，而 `finishLaunching` 还没发生。
  - 两个应用各起一个 300ms 轮询定时器（`App` 是 `Rc`，不能跨线程）：阅读器把路径交给
    `App::open_external_path`；书库走新增的 `App::open_from_finder`——**目录**当库打开
    （先检查 `.comiclibrarian`，不是库就提示怎么建库）、**漫画文件**交给阅读器（socket 优先）。
  - `scripts/package.sh` 只给**阅读器**写 `CFBundleDocumentTypes`（cbz/cbr/cb7/cbt/epub/pdf，
    `LSHandlerRank=Alternate`，不抢用户的默认打开方式）；书库不声明——它拿到文件也只是转交。
  - 依赖：`objc2` / `objc2-app-kit` / `objc2-foundation`（macOS 目标专属，三个本来就在
    winit/muda 的依赖树里，不新增下载）。
- **顺带修掉的两个路径回归**（`slint-poc/` → `crates/app/` 拆分时少算了一层 `..`，本任务验证时才发现）：
  1. 日志文件路径算成了 `<仓库>/crates/target/app.log`（不存在），于是**从拆分起日志文件就没再写过**，
     只落到 stderr（`.app` 由 Finder 拉起时 stderr 看不到）。现在 `log_file_path()` 三段式：
     `CS_LOG_DIR` > 开发检出根的 `target/app.log` > 用户数据目录 `logs/app.log`；
     打不开时会 `warn` 说明原因（此前是静默回退）。
  2. `find_reader_binary()` 同样少一层 `..`，而且没找**隔壁的 `ComicSuiteReader.app`**——
     打包后的书库「打开阅读器」会报「没有找到 comic-reader 可执行文件」。现在候选包括
     同目录、`../../../ComicSuiteReader.app/Contents/MacOS/comic-reader` 与工作区
     `target/{debug,release}`，找到后 `canonicalize` 再返回；失败会写 `warn` 日志。
- **验证**（打包产物 `dist/Comic Suite/*.app` + 沙箱 `HOME` + `lsregister`；每次只跑一个场景）：
  - **冷启动**：`open -n --env HOME=… -a ComicSuiteReader.app "光年之外 001.cbz"` →
    日志 `已给 winit 的 NSApplicationDelegate 补上 application:openURLs:` →
    `Finder 打开：切换到这本漫画` → 页面缓存 1.3MB → 38MB（真的渲染了 7 页）；
  - **热启动复用**：应用已在跑时再 `open -a … "城市之光 001.cbz"` → 系统提示
    「already running」（没有起第二个进程，`pgrep` 计数 1）→ 运行中的实例日志
    `Finder 打开：切换到这本漫画`，窗口切到新书；
  - **书库收目录**：`open -n -a ComicSuiteLibrary.app <lib 目录>` → `Finder 打开：当作漫画库打开` → `库已打开`；
  - **书库收文件**：`open -a ComicSuiteLibrary.app "夜航西飞 001.cbz"` → `Finder 打开：交给阅读器` →
    socket 未命中 → 走新修的 `find_reader_binary` 拉起隔壁 .app 的二进制（进程路径实测
    `…/ComicSuiteReader.app/Contents/MacOS/comic-reader`）→ 阅读器 `从命令行打开漫画`；
  - `fmt --check` / `clippy --workspace --all-targets -D warnings` / `test --workspace` 全绿。
- **未做**：「打开方式」菜单里的图标（`CFBundleTypeIconFile`）；一次投递多个文件（当前按顺序逐个打开，
  最后一个生效）；Windows/Linux 的文件关联（随 P3-4 的跨平台打包）。

#### GAP-P3-4 🟡 发布打包：图标 + 文件关联声明 + DMG（2026-09-29）

- **背景**：此前只有 `scripts/bundle.sh` 出两个**最小** `.app`（无图标、无文件关联声明、无安装镜像），
  Tauri 版则有 `bundle` 流程（app/dmg + 图标 + 签名公证计划）。
- **实现**：新增 `scripts/package.sh`（`./scripts/package.sh [--skip-dmg]`）：
  1. `run.sh build --release -p comic-library -p comic-reader`；
  2. 用 `assets/app-icon-library.png` / `assets/app-icon-reader.png`（1024×1024，由
     `scripts/make-app-icons.sh` 从 `assets/icon-concepts/05-minimal-ink/*.svg` 生成）经
     `sips` + `iconutil` 各生成一份 `AppIcon.icns`（10 个尺寸）；
  3. 组装 `dist/Comic Suite/{ComicSuiteLibrary,ComicSuiteReader}.app`：`Contents/MacOS/<bin>` +
     `Contents/Resources/AppIcon.icns` + `Info.plist`（`CFBundleIdentifier` = `dev.kwcomic.{library,reader}`、
     版本取根 `Cargo.toml`、`LSMinimumSystemVersion` 13.0、`CFBundleIconFile`、**`CFBundleDocumentTypes`** =
     cbz/cbr/cb7/cbt/epub/pdf，`LSHandlerRank=Alternate`）；另放 `Applications` 快捷方式；
  4. `hdiutil create -format UDZO` 出 `dist/ComicSuite-<version>.dmg` 并 `hdiutil verify`。
  产物目录进 `.gitignore`（`/dist/`）。
- **验证**（本机 macOS 26 / Apple Silicon）：
  - `./scripts/package.sh` 全流程通过，DMG `checksum ... is VALID`；
    `hdiutil attach` 后镜像里是 `Applications` 软链 + 两个 `.app`，`detach` 正常；
  - `plutil -lint` 通过；`PlistBuddy` 读到的 `CFBundleTypeExtensions` 是 6 个扩展名；
    `Contents/Resources/AppIcon.icns`（书库 / 阅读器各一份，互不相同）；
  - 冒烟（沙盒 `HOME` + `dist/...` 里的二进制）：书库用 demo 库启动后建窗日志标题
    `Comic Suite 漫画库`、托盘「继续阅读」刷新；阅读器打开 7 页 CBZ 渲染正常、单实例 socket 建在沙盒数据目录；
  - `./scripts/run.sh fmt -- --check` / `clippy --workspace --all-targets -D warnings` / `test --workspace` 全绿。
- **未做**：Developer ID 签名 + 公证 + 装订（需要证书，命令见 `docs/09` §5.2）；Windows/Linux 产物
  （当前脚本是 macOS 专用：`sips`/`iconutil`/`hdiutil`）；通用二进制（arm64 + x86_64）；
  双击文件后的 **Apple Event 处理**见 P2-3（`CFBundleDocumentTypes` 只是声明，事件投递要单独接）。

#### GAP-P3-3 🟡 性能基线：脚本与口径就绪（2026-09-29）

- **背景**：`docs/11` §10.4 定义了统一测量协议（冷启动 / 冷页 / 连翻 / 滚动 / 缩放 / 内存），
  旧的 `bench-results/ui-perf.json` 口径不一致（已在其 README 标注为历史）。
- **本轮落地**：新增 `scripts/bench.sh`：
  - `./scripts/bench.sh` = 有界模式（criterion `--quick`，10 样本，几分钟）；
  - `./scripts/bench.sh --full` = criterion 默认采样（正式基线，建议后台跑）；
  - 覆盖 `comic-imaging`（render/encoding）与 `comic-library-core`（query/scan）；
    控制台输出存 `bench-results/p3-3-<时间戳>.txt`，criterion 报告在 `target/criterion/`。
- **为什么没在本轮给出数字**：默认采样下图像基准单轮就要数十分钟（实测 15 分钟未跑完一半），
  为不阻塞其他工作改为「脚本就绪 + 下一轮后台跑完记录数值」；应用级指标（冷启动/连翻/滚动帧率/
  内存）还需要在 `apps/` 里加真机探针（P3-3 的剩余部分）。

#### GAP-P3-1 🟡 Slint testing backend 集成用例（第一批：书库主链路 + 阅读器翻页）（2026-09-29）

- **背景**：P3-1 的原口径是「打开/翻页/搜索/整理关键路径有自动化用例」。此前原型 0 集成测试，
  托盘、导入、目录操作、维护这些功能全靠人工点。
- **实现**：
  - 依赖加 `i-slint-backend-testing = "1.18.1"`（与 Slint 版本锁死）与 `zip`（造 CBZ fixture 的
    dev-dependency，本来就在依赖树里）；测试后端每个进程只能初始化一次，所以**一个测试二进制一个
    `#[test]`**，内部顺序跑多个场景。
  - **注入数据目录**（`docs/11` 的依赖注入口径）：`library::app::App::new` 增加 `data_root` 参数、
    `reader::app::App::new` 增加 `cache_root` 参数；两个 `mod.rs` 各自传真实路径，测试传 `tempfile`
    目录——不再依赖进程 `HOME`（Rust 2024 里 `std::env::set_var` 是 unsafe，测试里不用它）。
  - `tests/library_flow.rs`：打开库（走「切换库」回调，与库下拉同链路）→ 网格 4 部 → 搜索「夜航」剩 2 部
    （含 220ms 防抖）→ 新建目录（磁盘 + 侧栏模型 + 自动切到新目录视图）→ 重命名目录（磁盘同步）→
    拖入导入（构造 `DataTransfer` → 复制进库根 + 静默扫描，5 部，源文件不动）→ Esc 关设置对话框 / 清多选。
  - `tests/reader_flow.rs`：打开 3 页 CBZ（真实会话 + 渲染池）→ 页数 3、停在第 1 页、磁盘缓存落在注入目录 →
    切单页模式 → `next-page` 推进到 2、3（末页不越界）→ 进度 350ms 防抖落进阅读状态库。
  - 事件循环用「20ms 定时器轮询 + 条件成立就 `quit_event_loop`」的 `wait_until_ui` 辅助函数，
    配合 `init_integration_test_with_system_time()`（真实时间，后台线程的 `invoke_from_event_loop` 才会被处理）。
- **验证**：`./scripts/run.sh fmt -- --check`、`./scripts/run.sh clippy --all-targets`（无警告）、`./scripts/run.sh test`
  → 单测 69 条 + 集成 `library_flow` 2 条 + `reader_flow` 1 条全部通过（单次全跑 ≈ 2s）。
- **第二批（同日提交 `test(slint): 集成用例补「整理」与「重复检测」`）**：fixture 支持写 `ComicInfo.xml`；
  新增「整理」场景（改模板 → 预览出「将重命名 → 夜航西飞 第1期.cbz」→ 应用后磁盘改名 → 撤销还原）
  与「重复检测」场景（复制同内容 CBZ → 扫描 6 部 → 面板报「重复组 1 个」并列出副本行）。
  至此 P3-1 点名的「打开 / 翻页 / 搜索 / 整理」四条关键路径都有自动化用例。
- **未做（P3-1 剩余）**：编号/维护/ComicVine 这些对话框路径仍没用例；鼠标/键盘**事件级**用例
  （`ElementHandle` 点击、`send_keyboard_string_sequence`，后者需要测试后端的 `internal` feature）
  目前只覆盖到回调层。

#### GAP-P3-5 🟡 CI 接入原型门禁（2026-09-29）

- **实现**：`.github/workflows/ci.yml` 新增 `apps` 作业（macos-14）：跑 `setup-toolchain.sh`
  装原型自带工具链 → 缓存 `.toolchain/cargo/registry` 与 `target`（skia-safe 预编译二进制靠它摊销）
  → `./scripts/run.sh fmt -- --check` / `clippy --all-targets` / `test`（含 69 单测与 3 条集成用例）。
- **未接**：打包（P3-4）、截图回归（P3-2）、性能基线（P3-3）与真机冒烟脚本；CI 上首次构建要下载
  skia 预编译包，耗时较长（有缓存后是增量）。

#### YDB 导入/导出整体移除（LIB-31）（2026-09-29）

- **决定**：`.ydb` 信息包（含与 YACReader 互通）不再作为产品能力（见 `docs/05` LIB-31 与 `CHANGELOG.md`）。
- **改动**：core 删 `ydb` 模块与其导出；IPC 删 3 条命令与 6 个 DTO（导出类型 115 → 109）、
  `web/packages/ipc/generated/` 重新生成；前端删工具栏入口、`YdbImportDialog` 与测试、i18n 文案与 mock；
  `scripts/i18n-baseline.json` 下调；规格 `01`/`03`/`05`/`08`/`11` 同步标注。
- **对本文档的影响**：附录 A 的第 73–75 行改为 `n/a（已移除）`，书库命令有效条数 103 → 98，
  覆盖率按剔除后重算为 **88%**。

#### GAP-P2-1 ✅ 系统托盘（打开书库 / 继续阅读 / 自动更新 / 退出）（2026-09-29）

- **实现**：新 `ui/tray.slint`（`export component LibraryTray inherits SystemTrayIcon`；Slint 的托盘是**顶层组件**，
  不能放进 `Window`），由 `library/app/tray.rs` 在启动时创建并保存在 UI 线程的 thread-local 里；
  Cargo 打开 slint 的 `system-tray` feature（macOS → NSStatusBar，Linux/BSD → ksni，无宿主时 Slint 内部降级为 dummy）。
  - **菜单**：打开书库（显示 + 取消最小化）/ 继续阅读（`LibraryFilter::InProgress` + `SortKey::LastOpened` 前 5 部，
    文案 `系列 期号 — 文件名`，点击走 `open_in_reader` 的 socket→新进程回退链）/ 自动更新（checkable，与主菜单「文件 → 自动更新」
    共用 `auto_scan_paused`）/ 退出（先给扫描置取消标志、最多等 2s，再 `quit_event_loop()`）。
  - **刷新时机**：库打开、扫描结束（`refresh_all_async`）与阅读器进度同步后各刷一次；后台查 SQLite，
    结果经 `invoke_from_event_loop` 回投；换库后用「查询用的 `Arc<LibraryStore>` 是否仍是当前 store」判定丢弃过期结果。
  - **设置**：`tray.closeToTray` 与 `tray.startHidden`（此前只保留、未消费）接进「设置 → 后台与托盘」；
    关闭窗口时 `closeToTray && 托盘可用` → 默认的「隐藏窗口」（托盘保活进程），否则显式 `quit_event_loop()`；
    `startHidden` 时走 `slint::run_event_loop()`（不能用 `ui.run()`，它内部会先 `show()`）。
  - **图标**：代码生成的 36px 圆角蓝底 + 白色书页（无二进制资源）。Slint 1.18 的 macOS 托盘不做模板图
    （没有 `icon_as_template`），所以用彩色徽标，深浅色菜单栏都能看清。
- **踩到的两个坑（留痕）**：
  1. `.slint` 里对**只读 `in` 属性**的绑定会被常量折叠：`icon: root.tray-icon` 编译成 `set_constant()`，
     Rust 侧 `set_tray_icon` 传不进去 → 平台托盘句柄根本不会创建（表现为「日志说有托盘、菜单栏没图标」）。
     托盘组件里被 Rust 写入的属性必须声明成 `in-out`，生成代码才走 `set_property_binding_erased`。
  2. 「继续阅读」的启动首刷会和 `App::start()` 抢跑：库还没写进 `Inner.library` 时按 root 路径比对会把结果全丢，
     改成按 store 句柄比对（见上）。
- **验证**（沙盒 `HOME` + 真机 .app + CUA + `screencapture`）：
  - 托盘图标确实由系统创建并渲染：`screencapture` + 像素扫描（换成洋红探针跑一遍）确认运行时出现 364 个
    图标像素、退出后只剩 6 个背景像素；图标本体是 36px 圆角蓝底 + 白色书页（≈15pt）；
  - 继续阅读：书库右键「打开」拉起阅读器 → 翻到 `第 6 / 7 页` → `⌘W` 关闭 → 库日志
    `已同步阅读器进度 … count=1` → `托盘「继续阅读」已刷新 count=1 has_library=true`，侧栏/状态条同步为「在读 1」；
  - `closeToTray=true`：点关闭按钮 → 日志 `关闭窗口：隐藏到托盘（tray.closeToTray）`，**进程仍在**
    （说明平台托盘句柄在保活事件循环）；
  - `closeToTray=false`：关闭窗口 → 日志 `关闭窗口：退出应用`，进程退出、无残留；
  - `startHidden=true`：启动日志 `按设置启动：不显示主窗口，只留托盘（tray.startHidden）`，窗口不出现、进程在事件循环里；
  - 设置面板「后台与托盘」两个开关写入 `settings.json` 的 `closeToTray`/`startHidden`（与 Tauri 版同键）。
- **未验证 / 未做**：**原生托盘菜单本体没有用自动化点开过**——CUA 只能绑定到窗口，状态栏条目不在 app 的 AX 树里，
  所以只验证了「图标可见 + 菜单模型与勾选态由 Rust 写入 + 依赖托盘的关闭/启动行为」；
  菜单项点击（打开书库 / 继续阅读 / 退出）需要人工点一次复核。「关闭窗口时正在扫描」的二次确认弹框没做
  （按 Tauri 版口径先取消扫描 + 最多等 2s）。

#### GAP-LIB-A 拖入导入 / 目录操作 / 单本重扫（LIB-08 / LIB-33 / LIB-03）（2026-09-29）

- **实现**：
  - **拖入导入（LIB-08）**：新 `ui/library-drop-target.slint` 铺满窗口接 `DropArea`（拖入时整窗高亮提示），
    回调交给 `library/app/folders.rs` 的 `import_transfer` → 用 core 的 `import_paths` 把外部文件/文件夹
    **复制进当前目录**（无目录视图时进库根，同名追加 ` (2)`，只认受支持的扩展名），随后走**静默增量扫描**
    并弹「已导入 N 个文件…」；跳过项逐条写日志（`library/folder_view.rs` 的文案单测锁 4 种组合）。
  - **目录操作（LIB-33）**：侧栏目录行右键（`SidebarRow` 的 `pointer-event` 判 `PointerButton.right`）→
    `ui/folder-dialogs.slint`：新建子目录 / 重命名 / 在访达中显示 / 删除目录。名字由 core 的
    `validate_folder_name` 校验（空、`/`、`:`、以 `.` 开头、重名都会**留在对话框里**显示原因，可改后重试）；
    删除走二次确认（文案含「N 部漫画」）→ `delete_folder`（整棵树移入废纸篓 + 删库记录）；
    新建成功后按 LIB-33 的要求**直接选中新目录**（面包屑与空状态都给出反馈）。
  - **单本重扫（LIB-03）**：卡片右键「重新扫描这本」→ core 的 `rescan_comic`（忽略 size/mtime 强制刷新页数、
    元数据与封面；文件不在磁盘时标记 `missing` 并提示），成功后失效内存封面并重取。
  - **Esc 关层顺序搬进 Rust**：`ui/app.slint` 的 FocusScope 只把 `escape-pressed` 转发给
    `library/app/view.rs::escape_pressed`（设置/关于 → 维护/删除/重复/整理/编号 → 目录菜单与三个目录对话框 →
    卡片右键菜单 → 清空多选 → 清空搜索）。顺带把**浮层移进 FocusScope**（对话框里的输入框拿到焦点时 Esc 仍能冒泡），
    并在关闭路径调新增的 `public function refocus()`——输入框随对话框销毁会让键盘焦点丢失，
    之后 Esc / Return 等裸键会全部失效（本次实测踩到并修掉）。
- **验证**（沙盒 `HOME` + 临时库 + 真机 .app + CUA）：
  - 目录右键出现「新建子目录… / 重命名… / 在访达中显示 / 删除目录…」（`全部目录` 行只有新建与访达）；
  - 新建：标题「在「连载」下新建目录」→ 输入 `第三卷` → 侧栏出现该目录、目录数 4→5、
    toast「已新建目录「第三卷」」，磁盘上 `lib/连载/第三卷` 存在；
  - 非法名 `第三卷/坏名字` → 对话框不关，红字「参数非法: 目录名不能包含 / 或 :」；改成 `第三卷 改` →
    toast 确认、磁盘与侧栏同步（core 日志 `已重命名为目录 from=连载/第三卷 to=连载/第三卷 改`）；
  - 删除：确认框文案「删除目录「第三卷 改」？…（0 部漫画）」→ **按 Esc 取消**（本次没有真删，避免动用户数据）；
  - 新建根目录 `导入测试` → 视图自动切到该目录（`导入测试 · 0 部` + 空状态）；
  - 单本重扫：卡片右键 → toast「已重新扫描这本书」，信息面板封面/元数据/进度照常；
  - Esc：重命名对话框（输入框有焦点）与删除确认框都能关掉；卡片右键菜单也能关掉。
- **未验证 / 未做**：真机**拖放**没有跑完整链路（需要 Finder 跨应用拖拽，本次只验证了 DropArea 的接线与
  core 的 `import_paths` 单测）；拖图片到卡片设封面与拖卡片到目录移文件（LIB-08 的另两条）仍未做；
  重命名「磁盘成功但 DB 失败」的故障注入没做（core 的 `rename_folder` 在同一事务里改路径，失败会回滚）。

#### GAP-LIB-B 文件监听「暂停自动更新」（托盘语义的一部分）（2026-09-29）

- **实现**：`Inner` 加 `auto_scan_paused: AtomicBool`；`library/app/watch.rs` 在去抖结束后先看这个标记，
  暂停时只记 debug 日志、不触发 `auto_scan_async`（手动「更新库」不受影响）。UI 入口放在菜单
  **「文件 → 自动更新（库目录监听）」**（checkable；Tauri 版这项在托盘里，见 GAP-P2-1），
  切换时写日志并按状态弹提示。
- **验证**（沙盒 `HOME`）：菜单勾掉 → toast「自动更新已暂停（仍可手动「更新库」）」，往库里 `cp` 一个 CBZ，
  5s 内**没有**「检测到库目录变化」日志、网格仍是 4 部；重新勾上 → toast「自动更新已恢复」，
  再 `cp` 一个文件 → 1.5s 去抖后 `扫描完成：新增 2 · 跳过 4`，网格变 6 部。

#### 阅读器导出（READ-22）+ `reader.slint` 拆分（2026-09-29）

- **实现**：
  - 文件菜单新增「保存当前页…」（⌘S，默认文件名 `书名 第 N 页.jpg`，`ExportNaming::Exact`）与
    「导出全部页…」（⇧⌘S，选目录后先用 `export_conflicts` 预检同名文件，弹「覆盖/跳过/取消」，
    再按 `Pattern` 命名导出）；进度每 300ms 写进轻提示，完成后给
    「写出 N · 跳过 N · 失败 N → 目录」；另有「取消导出」菜单项（置取消标记，core 的回调返回 false 即停）。
    三处都走 core 的 `export_pages`（原始分辨率、先写 `.part` 再原子改名）。
  - **`reader.slint` 按 AGENTS.md 的 800 行冻结线拆分**（1301 → 754 行）：工具栏、底部进度条、
    快捷键帮助浮层、空状态、缩略图条、调整/设置面板各自成文件，属性/回调用同名双向绑定透传。
- **验证**（沙盒 `HOME`）：打开 7 页 demo → 文件菜单「导出全部页…」→ 选沙盒目录 →
  toast `导出全部页完成：写出 7 · 跳过 0 · 失败 0 → …/export`，目录里 7 张 JPG
  （`光年之外 001 - 第N页.jpg`，与 core 的命名规则一致）；「保存当前页…」默认文件名
  `光年之外 001 第 1 页.jpg` → 保存后 toast `写出 1`、文件 73.6 KB；空闲时点「取消导出」提示
  「没有正在进行的导出」。
- **未做**：范围表达式对话框（`5-12` / `1,3,5-9`）、PNG/WebP 选择、质量滑杆、冲突清单逐条处理。

#### GAP-P2-2 ✅ 单实例 + 参数转发（2026-09-29）

- **实现**：阅读器启动时先用 core 的 `bind_open_listener` 抢 `~/Library/Application Support/ComicSuite/reader/open.sock`：
  - 抢到 → 起监听线程收路径（`mpsc` + 150ms `Timer` 轮询切到 UI 线程，`App` 是 `Rc` 不能跨线程），
    收到就切到那本漫画；
  - 抢不到（`AddrInUse`）→ 说明已有实例在跑：把本次命令行路径 `send_open_request` 过去，
    **本进程直接退出**；没带路径就直接退出（不弹第二个窗口）。
  - 书库侧 `common::open_in_reader` 改成 socket 优先，连不上才回退到拉起新进程（`CS_READER_BIN` 逻辑不变）。
- **验证**（沙盒 `HOME`）：先开阅读器（日志 `打开通道已监听（单实例）`），再用第二个进程打开另一本：
  第二个进程日志 `已有阅读器在运行，已转发打开请求` 后 **exit=0**；第一个进程日志
  `收到单实例打开请求` → 150ms 后 `单实例转发：切换到这本漫画`，窗口标题/工具栏/页码都换成新书。
  书库右键「打开」→ 日志 `已把打开请求转发给运行中的阅读器`，阅读器随即切换（没有新进程）。

#### GAP-P2-5 ✅ 文件监听（2026-09-29）

- **实现**：新增依赖 `notify 8.2.0`（与主仓库同版本）+ `src/library/app/watch.rs`：库打开后递归监听库根，
  事件先过滤掉 `.comiclibrarian/`（扫描自己会写库文件，不过滤会自我触发死循环）与隐藏文件，
  1.5s 去抖（窗口内继续吸收事件）后调 `auto_scan_async`；换库时停掉上一个监听。
  `scan_async` 拆出 quiet 变体：自动扫描不弹「已经在扫描」这类打扰提示，只在真有新增/更新/缺失/失败时提示。
- **验证**（沙盒 `HOME`）：往库里 `cp` 3 个 CBZ → 日志 `检测到库目录变化，开始自动增量扫描` →
  1.6s 内 `扫描完成：新增 3 · 跳过 28`，网格 28 → 31 部；再等 6s 只有这 1 次自动扫描（无自触发循环）。

#### GAP-P2-6 ✅ 窗口铺满工作区（2026-09-29）

- **实现**：`common::apply_work_area`：窗口 show 之后调 `Window::set_maximized(true)`（macOS 上即 Zoom
  到可见区域，自动避让菜单栏/Dock）；`--windowed` 保留固定尺寸（调布局用）。两个应用启动都调用。
- **验证**（真机，1920×1080 逻辑分辨率）：书库/阅读器日志 `窗口已铺满显示器工作区（docs/12 P2-6）`，
  winit 日志 `maximized: true`、`Resized(3690×2044)`（= 工作区物理像素）、`Moved(x=0, y=60)`（避开菜单栏）。

#### GAP-P2-7 🟡 最近列表增强（2026-09-29）

- **实现**：最近打开从 8 条提到 **20 条**（与 Tauri 版一致）；`ReaderRecentItem` 新增 `missing`，
  用 `path.is_file()` 判断：缺失项标题前加 `⚠` 并置灰，副标题显示「文件已不在原位置：<路径>」，
  点击只弹提示不打开。打开文件夹对话框（⇧⌘O）此前已接，这里一并复核。
- **未做**：**单条移除 / 重新定位**——core 的 `ReaderStateStore` 只有 `recent` / `clear_recent`，
  没有按条删除或改路径的写入口；POC 不应该绕过 core 直接写状态库（单写入方原则）。
- **验证**（沙盒 `HOME`）：把已打开过的 `城市之光 003.cbz` 移出库目录后重启阅读器 → 最近列表出现
  `⚠ 城市之光 003.cbz · 文件已不在原位置：…`，点击弹出「这个文件已不在原位置；可以重新定位后再打开」，
  没有进入阅读（仍是空状态）。

#### GAP-P1-7 ✅ 标签与阅读列表（收尾：侧栏分区 + 列表顺序）（2026-09-29）

- **实现**：侧栏新增「阅读列表」分区（`SidebarRow` 复用，key = `list:<id>`），选中后网格按
  core 的 `comic_reading_list.ordering` 排列（`SearchQuery.list_id` 一填，core 就按列表顺序排）；
  列表视图里每张卡片底部多一行 `◀ 列表顺序 ▶`，前移/后移一位后整体写回 `reorder_reading_list`。
- **与 Tauri 版的有意差异**：Tauri 用**拖拽**排序；Slint 的网格是 `ListView` 行级虚拟化 +
  自绘卡片，拖拽落点计算没做，改用「◀/▶ 微调」这一等价交互（写同一份 ordering，验收口径不变）。
- **验证**（沙盒 `HOME` + 临时库）：新建列表「阅读顺序」，4 部漫画归属后侧栏显示 `阅读顺序 4`；
  点侧栏分区 → 标题变「阅读顺序 · 4 部」、网格只剩 4 部且按列表顺序；点第一张卡的 `▶` →
  toast「已调整列表顺序」，库里 ordering `001:0,002:1,003:2,004:3` → `002:0,001:1,003:2,004:3`，
  网格次序随之变化（重启后仍按新顺序）。

#### GAP-P1-5 ✅ 维护（备份 / 恢复 / 修复 / 重建 / 体检）（2026-09-29）

- **实现**：`src/library/app/maintenance.rs` + `ui/maintenance-dialogs.slint`（入口在「库管理」→「维护…」）：
  - **立即备份**：`backup_now(Manual)` → toast 带文件路径与体积；列表显示「时间 · 类型 · 体积」，
    文件被外部删掉的行标「文件已丢失」且「恢复」按钮禁用；
  - **恢复**：二次确认（文案说明会覆盖当前库、恢复前的库另存 `recovery/`）→ `restore_backup`，
    结果里给出 `结构版本 13 → 13` 与 recovery 副本路径；恢复完自动刷新网格与备份列表；
  - **快速 / 深度检查**：`repair(deep)` → 文案含 `quick_check` / `integrity_check` / 已执行的修复动作；
  - **重建索引**：二次确认 → `rebuild_index` → 文案「28 部漫画 · 标签归属 … · 状态快照已导出到 rebuilt-state.json」；
  - **体检当前库**：直接读磁盘的 `diagnose_library`（不依赖已打开的连接）→ 目录 / library.db / 检查结果 /
    结构版本 / 漫画数 / 备份份数；另有「体检库目录…」「修复库目录…」两个目录选择入口，
    对应 Tauri 的 `library_maintenance_diagnose` 与 `_repair_path`。
- **验证**（沙盒 `HOME` + 临时库）：立即备份 → 列表「备份 1 份 · 合计 160.0 KB」；快速检查 →
  「检查：通过 · ok · 已修复：REINDEX；VACUUM」；体检 → 「结构版本：13 · 漫画：29 部 · 备份：1 份」；
  恢复 → 「已从备份恢复：…（结构版本 13 → 13）；恢复前的库另存于 …/recovery/…」；
  重建 → 「已重建索引：28 部漫画 … 状态快照已导出到 …/rebuilt-state.json」，网格刷新正常。

#### GAP-P1-4 ✅ 重复检测 + 删除（LIB-29 / LIB-18）（2026-09-29）

- **实现**：
  - `src/library/duplicates_view.rs`（纯展示层 + 4 项单测）：报告 + 每组勾选 → 扁平行模型；
    默认保留建议项（最近打开优先）并把其余副本标为待删；组头带「N 份副本 · 可释放 X · 差异」。
  - `src/library/app/duplicates.rs` + `ui/duplicates-dialogs.slint`（工具栏「⧉ 重复」）：按内容哈希分组
    → 每组可改「保留这份」（点圆点）/勾选待删副本；「删除选中副本…」先给确认文案（含预计释放空间），
    确认后走 core 的 `delete_duplicate_copies`（移入废纸篓，可恢复）；「忽略这一组 / 取消忽略」写
    `library_settings.duplicateIgnores`；「包含已忽略」开关；「导出 CSV…」选目录导出 `duplicates.csv`；
    「清理缺失记录（N 条）」按钮只在有缺失时出现。
  - `src/library/app/delete.rs`（LIB-18）：卡片右键「删除…」与批量条「删除…」→ 确认对话框三选一
    （移到废纸篓 / 仅移除记录 / 取消），分别走 `delete_many(ids, true/false)`。
- **验证**（沙盒 `HOME` + 临时库）：
  - 复制一份 `城市之光 001.cbz` 后扫描 → 对话框「重复组 1 个 · 可释放 179.5 KB」，组里两行
    （一份待删勾选、一份保留且复选框禁用）；「删除选中副本…」→ 确认 → toast「已删除 1 个副本」，
    文件与库记录都消失（废纸篓路径）；
  - 忽略 → 汇总变「没有未忽略的重复组（已忽略 1 组…）」，勾「包含已忽略」后组回来且按钮变「取消忽略」；
  - 删除流程：右键「删除…」→ 确认 →「仅移除记录」→ toast「已从库中移除 1 部」，**磁盘文件保留**、
    库记录消失；再扫描可重新入库；
  - 清理缺失：把文件移走后扫描 → 面板出现「清理缺失记录（1 条）」→ 点击 → toast「已清理 1 条缺失记录」。

#### GAP-P1-3 ✅ 整理（重命名 / 整理到文件夹）+ 编号（LIB-26 / LIB-27 / LIB-28）（2026-09-29）

- **实现**：
  - `src/library/organize_view.rs` / `src/library/numbers_view.rs`（纯展示层，9 项单测）：
    core 的 `RenameRow` / `AssignNumberRow` → Slint 行模型；六类重命名状态与五类编号状态的中文标签、
    预览/应用/撤销汇总文案、未完成批次提示文案。
  - `src/library/app/organize.rs` + `ui/tidy-dialogs.slint`：右键「重命名文件…」「整理到文件夹…」打开
    同一个对话框（模式切换会换默认模板）；模板输入 + `{field}` / `{number:000}` / `<可选段>` 由 core 解析；
    「只显示需要变更的项」开关（纯 UI 过滤）；预览表逐行「原文件名 → 目标名 · 状态 · 说明」；
    「应用」用当前模板重算一遍再落盘（避免拿旧预览）；「撤销本次整理」按批次回滚；
    打开对话框时会查 `unfinished_organize_runs`，有残留批次就显示「上次的…批次 #N 没有正常结束」+
    「撤销上次」。
  - `src/library/app/numbers.rs`：「按当前顺序分配期号」对话框（起始/步长/只处理未编号项 + 预览冲突 +
    应用 + 撤销本次 + 撤销上一次批量编号）；目标集合按**网格顺序**排（选中集合是 `HashSet`，
    直接遍历会写错号——这里加了 `ids_in_view_order`）。
- **验证**（沙盒 `HOME` + 临时库，逐步 SQL 对账）：
  - 重命名：多选 4 部 → 模板 `{series} 第{number}期` → 预览「可应用 3 · 跳过 1 · 冲突 0」（缺元数据那部
    标「缺元数据 · 模板字段 series 为空」）→ 应用「已重命名 3 · 跳过 1 · 失败 0」，
    磁盘文件名与 `comic.path/file_name` 同步；撤销 → 文件名、库路径与 `organize_run.status='undone'` 全对。
  - 整理到文件夹：模板 `{publisher}/{series} {number:000}` → 预览带「新目录: …/星海文化」→ 应用后
    文件移入 `星海文化/`、`folder` 表新增一行；撤销后文件回到原目录。
  - 编号：4 部（其中一部无元数据）→ 不勾「只处理未编号项」、起始 10 → 预览「将写入 4 · 冲突 0」→
    应用「已编号 4」→ 库里 `001:10, 002:11, 003:12, 004:13`（**按网格顺序**）→ 「撤销上一次批量编号」
    → 恢复 `1 / 空 / 3 / 4`。
  - 未完成批次：手工造「改名改到一半、批次停在 running」的库 → 打开对话框即出现提示 → 点「撤销上次」
    → 文件与库路径还原、批次标 `undone`。

#### GAP-P1-9 ✅ 库生命周期（多库切换 / 重命名 / 重新定位 / 移除）（2026-09-29）

- **实现**：工具栏「库 ▾」→ 列出注册表里的库（当前库打 ✓、按最近打开倒序），点一行即切换；
  「管理当前库…」对话框做重命名（只改注册表显示名）/ 重新定位（选新目录 → 校验 `library.db` →
  改注册表 → 打开新位置）/ 移除（二次确认，磁盘文件保留）。
  顺带修了两处：重命名后**状态条**也刷新库名；重新打开库时显示名**以注册表为准**
  （此前用库内 `library_info.name`，重命名后一重启就丢）。
- **验证**（沙盒 `HOME`，两个临时库 A/B）：库菜单列出两个库且当前库打勾；点击切换 → 工具栏/侧栏/
  网格全变（日志 `库已打开 path=…/libB`，切换 < 300ms）；重命名 `libB → 乙库` → 注册表与工具栏同步、
  状态条跟着变；重新定位到 `libB_copy` → 注册表路径更新并自动打开新位置；移除 → 注册表里只剩 A、
  磁盘上的库目录还在。验证用的临时库与注册表条目已清理（真实 `libraries.json` 回到原有 4 条）。

#### 工程：`app.rs` / `app.slint` 按功能拆分（2026-09-29）

AGENTS.md 的「已超 800 行的文件冻结，只能拆分、不能继续加功能」：`crates/app/src/library/app.rs`
（2,923 行）拆成 `app/{metadata,selection,stats,covers,lifecycle,taxonomy,wire,view,actions,refresh,scan,rows,sidebar,status}`
与后续新增的 `{organize,numbers,duplicates,delete,maintenance}`；`ui/app.slint`（1,660 行）拆出
`library-{toolbar,batch-bar,status-bar,body,toast,dialogs,lifecycle-dialogs}.slint`、`app-dialogs.slint`、
`tidy-dialogs.slint`、`duplicates-dialogs.slint`、`maintenance-dialogs.slint`。
拆分只搬代码：属性/回调用「同名双向绑定」透传，行为与拆分前逐项对照过（工具栏、批量条、状态条、
统计、标签、封面、右键菜单、库菜单与库管理对话框都在拆分后重新走查过一遍）。

#### GAP-P0-1 🟡 设置基础设施（2026-09-28，部分完成）

- **实现**：新增 `crates/app/src/settings/`：`AppSettings` 与 `crates/desktop/src/state.rs`
  同形同默认值，复用 `comic_core::settings::SettingsStore`（原子写 + 损坏备份），两个应用启动时
  读 `~/Library/Application Support/ComicSuite/{reader,library}/settings.json`。
- **已被消费的键（10 个）**：`themeMode`（命令行 `--light` / `POC_THEME` > 设置 > 系统外观；
  只在启动时定，见 R2）、`backgroundColor`、`imageFiltersDefault`（新漫画首次打开时套用并落库）、
  `imageScaling`、`prefetchPages`、`memoryBudgetMb`（页面缓存按字节预算淘汰）、
  `lowPerformanceMode`（交付分辨率 -30% + 不做 Retina 超采样）、`continuousMode`（条漫无页间距）、
  `thumbnailFlowPreset` / `thumbnailFlowSoftware`（缩略图流预设与软件渲染降级）。
- **顺带修正**：阅读器此前从未把窗口的设备像素比接进渲染参数（`scale` 恒为 1.0），
  Retina 上高分辨率页被拉软、低性能模式也无从生效；现按 `Window::scale_factor()` 交付
  （单页/双页上限 2×，连续滚动 1.5×）。
- **仍未消费的键**：`pageCacheMb`（属于 GAP-P0-4）、`externalArchiveFallback`（归档后备）、
  `shortcuts`（GAP-P0-2）、`libraryBackground*` / `thirdPartyReaderCommand` / `closeToTray` /
  `startHidden` / `server*`（P1/P2）。这些键在两个应用的文件里**原样保留**：POC 保存设置时不会
  删掉它们（单测锁定 26 键往返）。
- **验证**：`apps` 单测 13 项（默认值与 Tauri 快照逐字段一致、部分文件加载、非法值不落盘、
  损坏文件备份、颜色/滤镜语法、字节预算 LRU）；沙盒 `HOME` 真跑：改设置后重启生效
  （`lowPerformanceMode` 渲染尺寸减半、`prefetchPages=0` 不再预取，日志「设置已应用」逐项核对）；
  真机 UI 点「最近邻」→ 文件写入 `nearest`，点回「Lanczos」→ **校验和与改动前完全一致**
  （POC 写出的 JSON 与 Tauri 版逐字节兼容）。
- **收尾**：GAP-P0-4 已落地 `pageCacheMb`（见下条），GAP-P0-1 至此 ✅。

#### GAP-P1-7 🟡 标签与阅读列表（2026-09-28）

- **实现**：工具栏「🏷 标签」打开管理对话框：两个分区各自列出条目（颜色点 / 计数）并可
  **新建、改名、删除**（标签还能从 8 色调色板**改色**）；卡片右键菜单动态列出当前漫画的
  **标签与阅读列表勾选项**（✓ 表示已归属，点击切换）+「新建标签 / 列表…」。
  颜色只接受 core 的 `LABEL_COLORS`（UI 传调色板下标，Rust 侧映射成色值）；
  删除走外键级联，改完刷新侧栏计数与网格。
- **验证**（临时库副本，已清理）：新建「待读」标签与「夏季度假」列表 → 改名「立刻读」；
  右键卡片勾选「立刻读」→ 菜单项变「✓ 立刻读」、侧栏「立刻读 1」、库里 `comic_label` 恰好 1 行；
  改色选「蓝」→ 库里 `color=#2F6FEB`；删除标签 → 标签表 0 行且 `comic_label` 级联清空（阅读列表不受影响）。
- **未做**：阅读列表的**拖拽排序**（`reorder_reading_list`）、侧栏「阅读列表」分区筛选、
  多选批量打标签 —— 拖拽在 Slint 里要自己做落点计算，排在后续。

#### GAP-P1-6 ✅ 封面操作（2026-09-28）

- **实现**：信息面板新增「封面」一节（缓存占用 + 设为封面页…/自定义封面…/重置封面/导出封面…/
  清理封面缓存），卡片右键菜单也加了同样四项（右键菜单是 AX 可达的操作入口）。
  「设为封面页」弹小对话框填页码 → `set_cover_page`（core 会提取该页、递增 `cover_stamp`、
  删掉旧版本缩略图）；改完在 UI 线程失效 `CoverCache` 里那一项并重新请求，网格与信息面板立即换图；
  「清理封面缓存」走 `clear_cover_cache` 并清空内存封面；「导出封面…」在多选时导出整个选中集合
  （JPEG、最长边 2000，`export_covers`）。
- **验证**（临时库副本，已清理）：右键卡片 →「设为封面页…」→ 填 3 → toast「已把第 3 页设为封面」；
  库里 `cover_page=3 / cover_stamp=0→1`，缩略图文件被重写（旧版本已删，总数仍 28）；
  信息面板显示「缓存：28 个文件 · 524.8 KB」；点「清理封面缓存」→ toast「已清理 28 个封面缓存文件」，
  面板立刻变「缓存：0 个文件 · 0 B」，卡片封面重新生成。
  （「自定义封面…」「导出封面…」走系统文件/目录选择框，未用 CUA 点击；其 core 调用有单测覆盖。）

#### GAP-P1-8 ✅ 统计对话框 + 库信息（2026-09-28）

- **实现**：新增 `crates/app/src/library/stats_view.rs`（展示层纯函数 + 4 项单测）与工具栏「📊 统计」
  对话框：调用 core 的 `LibraryStats`（SQL 聚合）→ 总量/页数/体积、阅读状态、库目录 / 数据库体积 /
  封面缓存体积（目录遍历）、评分 / 出版社 / 年代分布条形图、最近 30 天阅读量（把 core 的 epoch 标签
  格式化成 `MM-DD`）、最大 10 部、采样标注；底部「更新库 / 打开库目录 / 刷新 / 关闭」。
  条形占比按「相对最大值」归一（`bucket_rows`），空桶不除零。
- **验证**（临时库副本，已清理）：面板数字与**直接 SQL 逐条对齐**——
  `28 部 / 8 目录 / 5,321,354 字节（5.1 MB）/ 196 页`；出版社 `星海文化 8 · 拾光漫画 7 · 山海社 5 ·
  未知 8`；年代 `2010:4 · 2020:16 · 未知:8`，与 `group by` 查询完全一致；截图确认条形图与
  「最近 30 天（08-30 … 09-09）」标签渲染正常。

#### GAP-P1-2 ✅ 网格多选 / 批量条 / 右键菜单 / 悬停信息卡（2026-09-28）

- **实现**：
  - **多选**：`crates/app/src/library/selection.rs`（纯函数 + 6 项单测）实现
    「普通点击=单选 / ⌘点击=切换 / ⇧点击=从锚点选范围 / 多选模式=切换」；
    卡片走 `pointer-event(event).modifiers`（Slint 1.18 的 `PointerEvent` 确实带 `modifiers`）。
  - **工具栏「多选」模式**：卡片右上角出现勾选框，普通点击即切换——这是 macOS 上
    「⌘/⇧ 点击」万一投递不到修饰键（R8）时的兜底路径；**⌘A 全选**（编辑菜单）与 **Esc 清空**
    走原生菜单/焦点作用域，键盘可完成。
  - **批量条**：选中数 + 全选/清空 + 标记已读/未读 + 加入/取消收藏 + 批量编辑信息…；
    core 只有单条状态 API，批量按选中集合循环，完成后 `refresh_all_async` 刷新网格/侧栏/状态条。
  - **批量编辑元数据**：编辑器以「空详情」为基准，**只有填写过的字段**进入 patch，
    走 `update_metadata_batch`；「保存并写回」在批量下逐条写回并汇总成功/失败数。
  - **右键菜单**：自定义浮层（卡片 `pointer-event` 取 `PointerEventButton.right` + 窗口坐标），
    项目：打开 / 编辑信息… / 切换已读 / 切换收藏 / 在访达中显示 / 加入选择·移出选择；
    点别处或 Esc 关闭（标签/列表/重扫/删除等项随 P1-4/P1-7 补）。
  - **悬停信息卡**：悬停时封面底部浮出「页数 · 体积 / 进度 / 评分」。
- **验证**（临时库副本，已清理）：开多选 → 点两张卡 → 批量条显示「已选中 2 部」、卡片出现勾选框；
  「批量编辑信息…」填「出版社=批量出版社」→ toast「已批量更新 2 部」，
  **库里恰好 2 行被改**且未填字段（作者/年份/简介）原样保留；「标记已读」→ toast + 两张卡出现已读角标；
  右键卡片 → 菜单出现（AX 树列出 6 项）→ 点「切换收藏」→ 卡片 ♥ 角标 + 侧栏收藏 0→1、状态条同步；
  悬停卡片时 AX 里能看到「8 页 · 208.0 KB / 已读 13% / 未评分」。
  期间截图确认整窗渲染正常（多选勾选框、批量条、右键菜单、悬停浮层都可见）。
- **与文档的差异**：`docs/12` 原表写的「⌘/⇧ 多选」在代码里已按 Slint 契约实现；
  由于本机 CUA 无法合成「修饰键 + 点击」，实际验证走的是「多选模式 + 批量条」路径（同一条选择逻辑）。

#### GAP-P1-1 ✅ 元数据编辑器（单条 + 批量，2026-09-28）

- **实现**（`crates/app/src/library/meta_form.rs` + 书库「编辑信息」对话框）：
  - 20 个字段的表单（标题/系列/期号/册数/卷/副刊三件套/作者/铅笔/墨线/上色/字体/封面画师/编辑/
    出版社/年份/类型/备注/简介），入口是信息面板「✎ 编辑信息」或 **⌘E**（`docs/07` §5.2 的快捷键）。
  - **只写用户改过的字段**：打开时记下 `MetadataDetail` 基准，保存时逐字段比对生成
    `MetadataPatch`（数字字段空串 = 清空；年份 1800–2100、册数上限由 core 校验），
    并带 `last_time_metadata_set` 做乐观锁——4 项单测锁住「没碰的字段不进 patch」等行为。
  - 「保存并写回 ComicInfo」走 `writeback_metadata`（zip 原地重写 / 其它格式写侧车，
    模式取设置 `metadataWritebackMode`），完成后重新查行与详情；导出走 `export_metadata_dir`；
    「清空元数据」有二次确认，只清元数据、保留进度/评分/标签/封面。
  - **顺带收口一个 🟡**：信息面板原来用 `read_metadata(文件)` 展示，和编辑器（写库）不一致；
    现在面板也读**库内** `metadata_detail`，并据此显示「ComicInfo」徽标。
- **验证**（临时库副本 `/tmp/poc-meta-lib`，不碰真实库）：
  - ⌘E 打开 → 表单从库里带出 20 个字段；改标题后「保存并写回」→ toast
    「已保存并写回 …/光年之外 001.cbz（哈希变化）」，库内 `title/edited=1/last_time_metadata_set`
    正确，**CBZ 里的 `ComicInfo.xml` 标题确实变成新值**；
  - 「清空元数据」→ 库内字段清空、网格回退显示文件名、面板元数据变空、**进度/评分/阅读状态保留**；
  - 再填标题+系列并「保存」→ 网格与信息面板立即联动（`元数据已保存`）。
  - 验证用的临时库与注册表条目已清理（`libraries.json` 回到原有 4 条）。
- **批量**：已在 GAP-P1-2 里补上（多选 → 批量编辑信息…，只写填写过的字段）。
  「标签化输入」与 5 组分栏只是排版差异，字段集合已与 core/Tauri 对齐。

#### GAP-P0-6 🟡 PDF spike（pdfium，macOS 已验，2026-09-28）

- **做法**：按 `docs/11` §3.6 选 `pdfium-render 0.9.4`（MIT/Apache 系）+ bblanchon/pdfium-binaries 的
  macOS arm64 预编译包（`pdfium-mac-arm64.tgz`，本机实测版本 **156.0.8066**，`libpdfium.dylib` 7.3 MB、
  ad-hoc 签名）。库放在 `crates/app/vendor/pdfium/`（**gitignore，不进仓库**），
  运行时按 `CS_PDFIUM_LIB` → `<data>/pdfium/` → 仓库 `vendor/` → 可执行文件同级/Frameworks 的顺序查找。
- **已验证**（`crates/app/src/reader/pdf.rs` + 1 项单测 + 真机）：
  - `Pdfium::bind_to_library` 动态加载成功；`load_pdf_from_file` 读出**页数**；
    `render_with_config(set_target_width(400))` 把一页渲染成 RGBA，单测断言尺寸与「有白底、有黑字像素」；
  - 真机用自造的 2 页 PDF 跑阅读器：日志
    `PDF spike：pdfium 可用，已读出页数（内嵌渲染尚未接入）… pages=2`；
  - **降级路径**：把 dylib 临时移走后重跑 → 日志 `PDF spike：没有找到 pdfium 动态库`，
    应用不崩，仍然「用系统程序打开」（`open`）。
- **打包清单（结论）**：
  - macOS：`libpdfium.dylib` 放 `Contents/Frameworks`，可执行文件加 `@rpath`（或 `install_name_tool -add_rpath`），
    **dylib 必须单独签名 + 公证**（当前预编译包只有 ad-hoc 签名）；`bundle.sh` 需要新增这一步；
  - Windows：`pdfium.dll` 与 exe 同目录；Linux：`libpdfium.so` + `$ORIGIN` rpath；
  - 许可：pdfium 本体 BSD-3，`vendor/pdfium/licenses/` 里的第三方清单（freetype/icu/libjpeg-turbo/
    libpng/openjpeg/zlib/agg23/abseil/…）要随包附上；`pdfium-render` 自身 MIT/Apache-2.0；
  - 渲染放**独立线程**（pdfium 不是线程安全的；将来也可考虑独立进程，崩溃不影响主进程），
    失败一律降级为「系统程序打开」；
  - CI 需要校验：pdfium 版本号（VERSION 文件）与预编译包校验和一致、dylib 架构只含宿主机目标架构。
- **尚未做**（留给正式接入任务）：把 PDF 变成一个真正的**会话**（页数/展开页/旋转/滤镜/书签/进度
  复用现有渲染池与状态库，缩略图由 pdfium 渲染小图）；`bundle.sh` 分发 dylib；Windows/Linux 取包与验证。
  现在阅读器打开 `.pdf` 的行为是：探测 pdfium → 打印页数/失败原因 → **外部程序打开**。
  正式接入的分期任务、验收标准与打包/签名/许可清单见 **`docs/16-pdf-support-plan.md`**。

#### GAP-P0-5 ✅ 阅读器问题面板（READ-30，2026-09-28）

- **实现**：复用核心已有的 `ReaderSession::{note_problem,mark_problem_skipped,next_readable_page}`——
  POC 只补了「渲染层 → 问题登记」与 UI：
  - 渲染失败改成结构化 `RenderFailure`（`Page{page,message}` vs `Aborted`），只有**页级失败**
    才登记进会话（会话切换、页码越界这些不是文件问题）；错误文案按
    `problem_kind_from_message` 归类成 加密 / 截断 / 不支持 / 损坏 / 未知（2 项单测锁映射）。
  - 工具栏新增「⚠ 问题 N」按钮（`N=0` 时不显示），点开右侧「文件问题」面板：逐条列出
    页码 + 类型 + 已脱敏原因（脱敏与截断由 core 的 `note_problem` 负责），每条带「跳转 / 跳过」。
  - **跳过**：`manager.skip_problem` 标记后跳到下一可读页；之后该页渲染直接交付**占位图**
    （深灰底 + 边框，不再重试损坏页），滚动/翻页都不再被坏页卡住。
- **与 Tauri 版一致**：问题清单是**会话内存态**——`docs/12` 原表写的「落 `problem` 表」其实是规格
  里的设想，Tauri 版（`rust/apps/reader`）也只存在会话内存里，POC 按实现对齐并在表里注明。
- **验证**（真机 .app + CUA + 截图）：自造一个「第 4 页 PNG 数据被破坏」的 CBZ：
  - 打开即出错误卡片 + 日志 `页面渲染失败，已登记问题 page=4 …`，工具栏出现「⚠ 问题 1」；
  - 面板列出「第 4 页 · 损坏」+ 完整原因；点「跳过」→ toast `已跳过第 4 页`、自动跳到第 5 页
    （`第 5 / 7 页`）、面板行变成「损坏（已跳过）」、按钮禁用；
  - 同一屏重新渲染时日志 `跳过的问题页交付占位 page=4`，截图里左半页是占位图、**不再有错误卡片**，
    翻页/滚动不受影响；
  - 顺带修了工具栏溢出（新增按钮后在 1280 宽下被裁掉）：上一部/下一部改图标按钮、标题块 190→156。
  - `cargo test`：问题类型映射 + 占位图尺寸/不透明共 2 项，合计 28 项全绿。

#### GAP-P0-3 ✅ 阅读器全屏 + 工具栏自动隐藏（2026-09-28）

- **实现**：
  - **工具栏与底部进度条改成 overlay**（原来在 `VerticalLayout` 里占位，显隐会让页面重排）：
    页面区铺满窗口，两条栏用 `y` 位移 + 淡入淡出（150ms）浮在上层——满足 READ-14
    「工具栏动画不引起页面重排」的验收。
  - `⌃⌘F` 原生全屏（`slint::Window::set_fullscreen`）：进全屏先露一下工具栏，2s 后自动隐藏；
    退出全屏恢复原窗口尺寸。系统侧退出（绿灯/Esc）由看门狗每 250ms 同步回 UI。
  - `⌘⇧T` 手动显隐；**自动隐藏**：全屏或连续滚动模式下，空闲 2s 隐藏，任何按键 / 指针移动 /
    滚动 / 拖拽平移都会立即恢复并重算倒计时；普通窗口 + 单页/双页模式不自动隐藏。
    （READ-14 里的 `display.hideToolbarInFullscreen` / `display.hideCursorAfterMs` 等键
    **Tauri 版也没有实现**，两边 settings.json 里都不存在，所以这里用内置默认值，不新增键。）
  - 光标隐藏（READ-14 的 `hideCursorAfterMs`）未做：Slint 侧没有可靠的全局光标控制，
    且两版的设置里都没有这个键。
- **验证**（真机 .app + CUA）：
  - `⌃⌘F` → 日志 `切换全屏 fullscreen=true`，窗口进入原生全屏（截图：页面铺满、工具栏浮层可见）；
    2.2s 后日志 `工具栏自动隐藏 idle=2164 fullscreen=true`，截图里工具栏与底栏都已滑出；
  - `⌘⇧T` → 工具栏/底栏元素重新出现在 AX 树里（截图确认）；再按 `⌃⌘F` 退出全屏（日志
    `fullscreen=false`，窗口恢复 1280×888）；
  - 连续滚动（`--mode continuous`）：空闲 2s 后日志 `工具栏自动隐藏 … continuous=true`，
    截图无工具栏；按 `→`（活动）工具栏立刻回来（AX 树出现工具栏与底栏元素），页码 3→4→5。

#### GAP-P0-4 ✅ 阅读器磁盘交付缓存（2026-09-28）

- **实现**：新增 `crates/app/src/reader/disk_cache.rs`（+ 7 项单测）。索引用 SQLite
  （`key/file/bytes/width/height/used_tick`），页文件名 = 键的 sha1，先写 `.tmp` 再原子改名；
  写入交给后台写线程（渲染路径只做一次 channel send）；`used_tick` 是自增序号而不是墙钟
  （同一秒连续翻页也能排出确定顺序）；超预算只淘汰「刚好够」的最旧条目；索引打不开就
  降级为「只用内存缓存」，死条目在命中时顺手清掉。设置面板新增「磁盘交付缓存」一栏：
  关/256M/1G/4G + 已用/上限/条数 + 清空，`pageCacheMb` 从「未消费」变成真正生效。
- **键**：`RenderKey::cache_digest()`（内容哈希 + 页 + 视口 + 设备像素比 + 适配/缩放 +
  滤镜 + 旋转 + 方向 + 算法 + 低性能模式 + 用途）。**最初用 `session_id` 做键，实测跨重启 0 命中**：
  它是每次启动新生成的 `sess-…` 随机号，改用会话语义里的内容哈希 `f:<sha1>:<size>` 后命中正常。
- **与 Tauri 版的有意差异**：POC 交付的是**未编码 RGBA**（`docs/11` §3.3 不做 JPEG 往返），
  Tauri 版缓存的是编码后的交付字节；两者格式不同、互相读会花屏，所以目录分开
  （`~/Library/Caches/ComicSuite/reader/rgba/`，Tauri 是 `.../reader/pages/`）。
- **验证**（沙盒 `HOME`，demo 漫画 7 页）：
  - 冷启动写 9 条（首屏 + 前后各 2 屏预取），**第二次打开 9/9 全部命中磁盘缓存**（日志逐条
    「命中磁盘交付缓存 …digest=… bytes=…」）；
  - 预算生效：把上限设成 16MB（小于总写入 22MB、大于单页最大 12.8MB）→ 9 写 8 淘汰，
    结束后 `1 条 / 12.8MB ≤ 16MB`；设成 8MB（小于单张双页 Retina 交付图）时全部淘汰——
    与 Tauri 版「超预算就淘汰」一致，只是大页需要更大的预算才能留住；
  - 「关」= `pageCacheMb: 0`：清空索引与页文件并停止读写；
  - `cargo test`：磁盘缓存 7 项（往返、LRU、预算收紧、清空、丢文件自愈、重启保留、sha1 稳定性）。
- **未做**：瓦片交付（GAP-P0-3 之后的 R3）；缓存键里没有「质量」字段（POC 不做编码，无此概念）。

#### GAP-P0-2 🟡 快捷键（2026-09-28，按平台约束落地）

- **实现**：
  - 阅读器**裸键**（`KeyBinding`）：`→ ↓ Space PgDn` 下一页、`← ↑ ⇧Space PgUp` 上一页、
    `Home/End` 首页/末页、`F/W/H` 适配整页/宽度/高度、`+ − 0` 缩放与重置、`D` 单页⇄双页、
    `M` 漫画模式（RTL）、`C` 连续滚动、`R ⇧R` 顺/逆时针转 90°、`1/2/3` 书签（空位设置 / 同页清除 /
    其它跳转，与 Tauri 版 `toggleBookmark` 同一语义）、`T` 缩略图、`Esc` 关浮层后退出。
  - **⌘/⌥ 组合走原生菜单**（`MenuBar` → muda → NSMenu）：`⌘O` 打开文件、`⇧⌘O` 打开文件夹
    （取自然序第一部）、`⌃⌘O` 最近一部、`⇧⌘←/→` 上一部/下一部、`⌘W` 关闭（退出前落进度并通知书库）、
    `⌘G` 跳页、`⌘F` 缩略图、`⌘0` 重置适配、`⌘,` 设置面板、`⌥1/2/3` 设置书签、`⌘?` 快捷键说明；
    书库：`⌘F` 搜索、`⌘R` 更新库、`⌥⌘S` 侧栏、`⌥⌘I` 信息面板、`⌘D` 收藏、`⌘⇧U` 已读、`⌘,` 设置。
  - 翻页方向按阅读方向换算（RTL 下 `←` 才是往后翻，与 Tauri 的 `forward` 一致）：
    `crates/app/src/reader/nav.rs`（6 项单测锁行为）；书库的 `FocusScope` 包住整个界面，
    搜索框里按 `Esc` 也走冒泡清空。
  - **帮助浮层（⌘? / 菜单「设置 → 快捷键说明」）**列出全部键位，作为「快捷键全表」的可见载体。
- **平台限制（见 R8，实测结论）**：Slint 1.18.1 的 winit 后端在 macOS 上不投递修饰键
  （`KeyEvent.modifiers` 恒为 0），且 Apple 平台把 ⌘/⌃ 对调（`.slint` 里写 `Control` 才是 ⌘）。
  另外 `⌥1/2/3` 作为 NSMenu 加速键在 macOS 上不触发（Option+数字 会产生 `¡` 字符），
  **主路径是裸键 `1/2/3`**（与 Tauri 默认一致），菜单项仍可点击。
- **仍未做**（依赖各自功能或编辑器）：`shortcuts` 用户覆盖与冲突检测编辑器（`⌘⌥,`）、
  书签对话框（`⌘B`）、`⌘0` 的放大镜重置语义（现在是「重置为适配整页」）、书库的 `⌘A / ⌘⌫ / ⌘[ ⌘] /
  ⌘⇧L / ⌘⇧N / ⌃⌘D / ⌘⇧B`（分别依赖 P1-2/P1-4/P1-7/P1-5）。
- **验证**（CUA 真机驱动 + 日志/状态库核对）：
  `⌘F` 打开缩略图条；`⌘W` 退出且日志出现「退出前进度」路径；`→` 翻页；`D` 切单页（日志 `mode=Single`）；
  `Esc` 关帮助浮层后再按退出应用；书库 `⌘F` 聚焦搜索（输入 “Holy”→ 结果 7→1 部）、
  搜索框内 `Esc` 清空（回到 7 部）、`⌥⌘I` 收起信息面板、`⌘,` 打开设置对话框。

---

## 附录 A：书库命令逐条映射（103 条；其中 YDB 3 条已于 2026-09-29 移除，标记为 n/a）

| # | 命令 | 领域 | 原型 | 备注 |
|---|---|---|---|---|
| 1 | `app_info` | 基础 | 🟡 | 原型只有硬编码的「关于」对话框 |
| 2 | `ping` | 基础 | n/a | 同进程无意义（`11` 附录 A） |
| 3 | `settings_get` | 基础 | ✅ | 同进程直接读 `SettingsStore`（无 IPC 命令）；GAP-P0-1 |
| 4 | `settings_set` | 基础 | ✅ | 同上（写 `settings.json`，与 Tauri 版同文件同字段） |
| 5 | `library_create` | 库管理 | ✅ | 目录名建库 + 自动首扫 |
| 6 | `library_open` | 库管理 | ✅ | 绝对路径规范化 + 注册 |
| 7 | `library_info` | 库管理 | ✅ | 顶部库名/计数/路径 |
| 8 | `library_registry` | 库管理 | ✅ | 库 ▾ 下拉列表 + 当前库打勾（GAP-P1-9） |
| 9 | `library_sort_preference` | 导航 | ✅ | 每库排序偏好（sortKey/sortDirection），打开库时恢复（GAP-P1-9） |
| 10 | `library_navigation_state` | 导航 | ❌ | |
| 11 | `library_set_navigation_state` | 导航 | ❌ | |
| 12 | `library_check_third_party` | 外部 | ❌ | |
| 13 | `library_open_third_party` | 外部 | ❌ | |
| 14 | `library_search_count` | 查询 | ✅ | 与查询同批返回 |
| 15 | `library_continue_reading` | 列表 | ❌ | |
| 16 | `library_reveal_folder` | 外部 | ✅ | 目录右键「在访达中显示」（含「全部目录」= 库根）（GAP-LIB-A）；信息面板另有库根入口 |
| 17 | `library_set_sort_preference` | 导航 | ✅ | 同上，排序变化写回库设置（GAP-P1-9） |
| 18 | `library_registry_rename` | 库管理 | ✅ | 库管理对话框（GAP-P1-9） |
| 19 | `library_registry_remove` | 库管理 | ✅ | 二次确认，磁盘文件保留（GAP-P1-9） |
| 20 | `library_registry_relocate` | 库管理 | ✅ | 选新目录 → 校验 library.db → 打开新位置（GAP-P1-9） |
| 21 | `library_scan` | 扫描 | ✅ | |
| 22 | `library_scan_start` | 扫描 | ✅ | 后台线程 + 进度 |
| 23 | `library_import_paths` | 扫描 | ✅ | 拖入文件/文件夹 → 复制进当前目录（GAP-LIB-A）；没有「选择文件…」对话框（Tauri 版也只有拖放） |
| 24 | `library_create_folder` | 目录 | ✅ | 侧栏目录右键「新建子目录…」；新建后自动选中（GAP-LIB-A） |
| 25 | `library_rename_folder` | 目录 | ✅ | 侧栏目录右键「重命名…」，非法名字留在对话框里报错（GAP-LIB-A） |
| 26 | `library_delete_folder` | 目录 | ✅ | 侧栏目录右键「删除目录…」→ 二次确认 → 移入废纸篓（GAP-LIB-A） |
| 27 | `library_scan_cancel` | 扫描 | ✅ | 状态条取消按钮 |
| 28 | `library_comics` | 查询 | ✅ | |
| 29 | `library_search` | 查询 | ✅ | 完整语法 |
| 30 | `library_search_fields` | 查询 | ❌ | 语法帮助对话框 |
| 31 | `library_folders` | 查询 | ✅ | 目录树 |
| 32 | `library_view_counts` | 查询 | ✅ | 侧栏计数 |
| 33 | `library_comic_taxonomy` | 分类 | ✅ | `taxonomy_of_comic` 驱动右键勾选态（GAP-P1-7） |
| 34 | `library_rename_label` | 分类 | ✅ | 「标签」管理对话框行内「改名」（GAP-P1-7） |
| 35 | `library_rename_list` | 分类 | ✅ | 同一对话框的列表区「改名」（GAP-P1-7） |
| 36 | `library_set_label_color` | 分类 | ✅ | 同一对话框的调色板（GAP-P1-7） |
| 37 | `library_reorder_list` | 分类 | 🟡 | 卡片 `◀/▶` 前移/后移（Tauri 是拖拽，GAP-P1-7） |
| 38 | `library_rescan_comic` | 扫描 | ✅ | 卡片右键「重新扫描这本」，封面与详情一起刷新（GAP-LIB-A） |
| 39 | `library_set_favorite` | 状态 | ✅ | 卡片角标 + 侧栏计数 |
| 40 | `library_delete_metadata` | 元数据 | ✅ | 编辑器「清空元数据」+ 二次确认（GAP-P1-1） |
| 41 | `library_comic_metadata` | 元数据 | ✅ | 编辑器读 `metadata_detail` 全字段；信息面板也改为**读库内字段**（不再读文件） |
| 42 | `library_comic_update_metadata` | 元数据 | ✅ | 编辑器保存：只写改过的字段 + 乐观锁（GAP-P1-1） |
| 43 | `library_comic_update_metadata_batch` | 元数据 | ✅ | 批量编辑（多选 → 只填要改的字段）（GAP-P1-1/P1-2） |
| 44 | `library_writeback_metadata` | 元数据 | ✅ | 「保存并写回 ComicInfo」（zip 原地 / 其它格式侧车，模式取设置）（GAP-P1-1） |
| 45 | `library_export_metadata` | 元数据 | ✅ | 「导出 XML…」选目录导出（GAP-P1-1） |
| 46 | `library_export_covers` | 封面 | ✅ | 右键「导出封面…」（多选时导出整个选中集合）（GAP-P1-6） |
| 47 | `library_comicvine_search_volumes` | ComicVine | ❌ | |
| 48 | `library_comicvine_list_issues` | ComicVine | ❌ | |
| 49 | `library_comicvine_apply` | ComicVine | ❌ | |
| 50 | `library_organize_preview` | 整理 | ✅ | 整理/编号对话框（GAP-P1-3） |
| 51 | `library_organize_apply` | 整理 | ✅ | 整理/编号对话框（GAP-P1-3） |
| 52 | `library_organize_undo` | 整理 | ✅ | 整理/编号对话框（GAP-P1-3） |
| 53 | `library_organize_folder_preview` | 整理 | ✅ | 整理/编号对话框（GAP-P1-3） |
| 54 | `library_organize_folder_apply` | 整理 | ✅ | 整理/编号对话框（GAP-P1-3） |
| 55 | `library_organize_unfinished` | 整理 | ✅ | 整理/编号对话框（GAP-P1-3） |
| 56 | `library_assign_numbers_preview` | 编号 | ✅ | 整理/编号对话框（GAP-P1-3） |
| 57 | `library_assign_numbers_apply` | 编号 | ✅ | 整理/编号对话框（GAP-P1-3） |
| 58 | `library_assign_numbers_undo` | 编号 | ✅ | 整理/编号对话框（GAP-P1-3） |
| 59 | `library_assign_numbers_last` | 编号 | ✅ | 整理/编号对话框（GAP-P1-3） |
| 60 | `library_duplicates` | 重复 | ✅ | 查找重复项对话框（GAP-P1-4） |
| 61 | `library_duplicates_ignore` | 重复 | ✅ | 查找重复项对话框（GAP-P1-4） |
| 62 | `library_duplicates_delete` | 重复 | ✅ | 查找重复项对话框（GAP-P1-4） |
| 63 | `library_duplicates_export` | 重复 | ✅ | 查找重复项对话框（GAP-P1-4） |
| 64 | `library_maintenance_backup` | 维护 | ✅ | 维护对话框（GAP-P1-5） |
| 65 | `library_maintenance_backups` | 维护 | ✅ | 维护对话框（GAP-P1-5） |
| 66 | `library_maintenance_delete_backup` | 维护 | ✅ | 维护对话框（GAP-P1-5） |
| 67 | `library_maintenance_restore` | 维护 | ✅ | 维护对话框（GAP-P1-5） |
| 68 | `library_maintenance_repair` | 维护 | ✅ | 维护对话框（GAP-P1-5） |
| 69 | `library_maintenance_rebuild` | 维护 | ✅ | 维护对话框（GAP-P1-5） |
| 70 | `library_maintenance_diagnose` | 维护 | ✅ | 维护对话框（GAP-P1-5） |
| 71 | `library_maintenance_repair_path` | 维护 | ✅ | 维护对话框（GAP-P1-5） |
| 72 | `library_maintenance_restore_path` | 维护 | 🟡 | 恢复走已打开库的 `restore_backup`；损坏库启动向导未做 |
| 73 | `library_export_ydb` | YDB | n/a | **已移除**（2026-09-29 决定不做，命令与 core 实现一并删除） |
| 74 | `library_ydb_preview` | YDB | n/a | 同上 |
| 75 | `library_ydb_import` | YDB | n/a | 同上 |
| 76 | `library_set_progress` | 状态 | 🟡 | 由阅读器同步触发，无直接 UI |
| 77 | `library_set_read` | 状态 | ✅ | |
| 78 | `library_set_rating` | 状态 | ✅ | 五星点选 |
| 79 | `library_sync_reader_state` | 状态 | ✅ | socket 通知 → 自动同步 |
| 80 | `library_labels` | 分类 | 🟡 | 只读展示 + 筛选 |
| 81 | `library_create_label` | 分类 | ✅ | 管理对话框「添加标签」（GAP-P1-7） |
| 82 | `library_delete_label` | 分类 | ✅ | 行内「删除」（关联级联清理，实测）（GAP-P1-7） |
| 83 | `library_set_label` | 分类 | ✅ | 卡片右键勾选/取消（GAP-P1-7） |
| 84 | `library_reading_lists` | 列表 | ✅ | 管理对话框列表区（GAP-P1-7） |
| 85 | `library_create_list` | 列表 | ✅ | 「添加列表」（GAP-P1-7） |
| 86 | `library_delete_list` | 列表 | ✅ | 行内「删除」（GAP-P1-7） |
| 87 | `library_set_list` | 列表 | ✅ | 卡片右键勾选/取消（GAP-P1-7） |
| 88 | `library_remove_comic` | 删除 | ✅ | 右键「删除…」→ 仅移除记录（GAP-P1-4） |
| 89 | `library_delete_many` | 删除 | ✅ | 批量条「删除…」→ 废纸篓/仅移除（GAP-P1-4） |
| 90 | `library_purge_missing` | 删除 | ✅ | 重复项面板「清理缺失记录（N 条）」（GAP-P1-4） |
| 91 | `library_missing_count` | 删除 | ✅ | `view_counts.missing` |
| 92 | `library_set_cover_page` | 封面 | ✅ | 「设为封面页…」填页码 → core 提取并递增 `cover_stamp`（GAP-P1-6） |
| 93 | `library_set_custom_cover` | 封面 | ✅ | 「自定义封面…」选本地图片（GAP-P1-6） |
| 94 | `library_reset_cover` | 封面 | ✅ | 「重置封面」（GAP-P1-6） |
| 95 | `library_cache_stats` | 封面 | ✅ | 信息面板「缓存：N 个文件 · X」（GAP-P1-6） |
| 96 | `library_clear_cache` | 封面 | ✅ | 「清理封面缓存」→ toast + 内存封面失效重取（GAP-P1-6） |
| 97 | `library_reveal_in_finder` | 外部 | ✅ | |
| 98 | `library_open_in_reader` | 外部 | ✅ | 拉起 `target/debug/comic-reader` |
| 99 | `library_cli_path` | 基础 | ✅ | 命令行目录参数 |
| 100 | `library_scan_paused` | 扫描 | ✅ | 菜单「文件 → 自动更新（库目录监听）」的勾选态（GAP-LIB-B） |
| 101 | `library_set_scan_paused` | 扫描 | ✅ | 暂停后文件监听不再触发自动扫描；手动「更新库」不受影响（GAP-LIB-B） |
| 102 | `library_stats` | 统计 | ✅ | 「统计」对话框（GAP-P1-8） |
| 103 | `frontend_log` | 基础 | n/a | 同进程直接 `tracing` |

## 附录 B：阅读器命令逐条映射（29 条）

| # | 命令 | 原型 | 备注 |
|---|---|---|---|
| 1 | `app_info` | ❌ | 无「关于」 |
| 2 | `ping` | n/a | 同进程 |
| 3 | `settings_get` | ✅ | 同进程直接读 `SettingsStore`；GAP-P0-1 |
| 4 | `settings_set` | ✅ | 同上 |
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
| 17 | `reader_page_cache_stats` | ✅ | 设置面板「磁盘缓存」显示已用/上限/条数（GAP-P0-4） |
| 18 | `reader_clear_page_cache` | ✅ | 设置面板「清空缓存」（GAP-P0-4） |
| 19 | `reader_set_page_cache_mb` | ✅ | 设置 `pageCacheMb`（0 = 关闭并清空；GAP-P0-4） |
| 20 | `reader_set_filters` | ✅ | 亮度/对比度/伽马 |
| 21 | `reader_set_rotation` | ✅ | 整体旋转（无逐页覆盖） |
| 22 | `reader_export_pages` | ✅ | 文件菜单：保存当前页 / 导出全部页 / 取消导出（范围表达式待补） |
| 23 | `reader_export_conflicts` | ✅ | 文件菜单：保存当前页 / 导出全部页 / 取消导出（范围表达式待补） |
| 24 | `reader_export_cancel` | ✅ | 文件菜单：保存当前页 / 导出全部页 / 取消导出（范围表达式待补） |
| 25 | `reader_problems` | ✅ | 工具栏「⚠ 问题 N」→「文件问题」面板（GAP-P0-5） |
| 26 | `reader_skip_problem` | ✅ | 面板「跳过」→ 登记 skipped + 跳下一可读页 + 交付占位图（GAP-P0-5） |
| 27 | `reader_clear_cache` | 🟡 | 有内存缓存清理，无 UI/磁盘 |
| 28 | `reader_take_pending_path` | ✅ | 单实例 socket 直接投递路径，不再需要 `pending_path`（GAP-P2-2） |
| 29 | `frontend_log` | n/a | 同进程 |

## 附录 C：非命令能力对照

| 能力 | Tauri 版实现 | 原型实现 | 状态 |
|---|---|---|---|
| 封面交付 | `cover://` 协议 + `PageService` + 磁盘缩略图 | 后台解码 → `Image::from_rgba8` + LRU | ✅（语义等价，交付形态不同） |
| 页面交付 | `comic://page|tile|spread|thumb` + 编码字节 | 渲染池 → RGBA 像素 | 🟡 缺 tile/spread 的切片路径 |
| 交付缓存 | `page_cache.rs` 磁盘 LRU + 内存 LRU | ✅ 磁盘 LRU（`crates/app/src/reader/disk_cache.rs`）+ 内存 LRU；POC 存未编码 RGBA，目录与 Tauri 版分开 | ✅ GAP-P0-4 |
| 预取 | `renderer.rs` 预取队列（并发 1 + 可配置页数） | 固定预取下一屏（并发不限） | 🟡 |
| 托盘 | `tray.rs`（打开/继续阅读/暂停/退出） | 无 | ❌ GAP-P2-1 |
| 文件监听 | `watch.rs`（notify + 去抖 + 增量扫描） | ✅ `library/app/watch.rs`（notify 递归 + 1.5s 去抖 + 自动增量扫描）GAP-P2-5 | ✅ |
| 进度通知 | 阅读器 → socket → 书库 `sync_from_reader_state` | 同（原型已实现两端） | ✅ |
| 单实例 / 打开通道 | reader open socket + `pending_path` | ✅ 阅读器抢 `reader/open.sock`，第二个实例转发路径后退出；书库 `open_in_reader` socket 优先、失败才拉起新进程 GAP-P2-2 | ✅ |
| 窗口定位 | `apply_work_area`（铺满工作区） | ✅ 启动即最大化到工作区（书库与阅读器都改了；`--windowed` 保留固定尺寸）GAP-P2-6 | ✅ |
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
wc -l crates/app/ui/*.slint crates/app/src/*.rs crates/app/src/*/*.rs

# 原型界面回调（= 原型的功能面）
rg -n '^\s+callback ' crates/app/ui/app.slint crates/app/ui/reader.slint
```

更新本文档时请同步：第 1.3 节数字、附录 A/B 的状态列、第 5 节风险表的"现状证据"。
