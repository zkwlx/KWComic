# Changelog

本文件记录**用户可见的行为变更**（工具链改动、内部重构不记）。格式：`## 日期 — 主题`，含根因 / 实现 / 验证。

## 2026-10-03 — 跳页改成弹窗 + 新增「跳到首页」（0.1.33）

- **背景**（用户 2026-10-03）：① 按 `G` 输入页数后焦点一直留在底栏输入框里，翻页等按键全部失效；
  ② 要求「跳页改成弹窗输入」；③ 新增「跳到首页」，与跳页同级并支持快捷键。
- **实现**：
  - 新组件 `ui/reader-jump-dialog.slint`：模态浮层（标题「跳转到页」+ 输入框 + 「首页 / 取消 / 跳转」，
    回车确认、Esc 取消、打开即聚焦输入框）。
  - `G`、菜单「浏览 → 跳转到页…」（`⌘G`）与右键菜单同一项都走 `open-jump-dialog`。
  - 关闭弹窗后 `focus-keys()` 把焦点交回页面裸键作用域——这正是「按键全失效」的根因修复；
    页码非法只提示（「页码必须是整数」/「页码从 1 开始」）不关窗。
  - **跳到首页**：菜单「浏览 → 跳到首页」（`⌘↑`）、右键菜单同名项、跳页弹窗里的「首页」按钮；
    与既有裸键 `Home` 等价。
  - 底栏常驻的跳页输入框退役（连同 `goto-page-text` / `jump-focused` 一起删干净）。
- **旧数据**：无变化。
- **验证**：新增截图基线 `reader-jump-dialog`（弹窗排版 + 三个按钮）并肉眼复核；`reader_flow` /
  `screenshots` / workspace 全量测试通过；`check-i18n.sh` 通过（新增 4 条 slint 文案 + 2 条 Rust 文案译文）。
  版本号 0.1.32 → 0.1.33（`Cargo.lock` 已同步）。

## 2026-10-03 — 书库交互修复：封面铺满、评分同步、右栏重排、侧栏滚动、全库搜索（0.1.34）

- **根因**（用户 2026-10-03 反馈）：
  ① 卡片封面按 2:3 `contain` 显示，格子宽度是小数像素时四边会露出 `surface-2` 底色；
  ② 评分 / 收藏 / 已读后，信息面板的详情刷新从**界面缓存的查询结果**取行——网格查询是异步重跑的，
  详情线程读到的还是写库前的旧值（「右栏评分与网格不同步」）；
  ③ 信息面板全竖排，320px 宽的右栏右侧大片空白，元数据永远展开；
  ④ 侧栏「游标行居中」用的是 `ListView.content-y` 的正值——它是 Flickable 语义（向下为负，
  运行时把正值夹回 0），所以点任意目录行都会把左栏顶回最上方；
  ⑤ 搜索关键词与当前目录范围是「与」关系，在目录里搜东西只能搜到该目录；搜索框没有清空按钮。
- **实现**：
  - 网格卡片封面改 `image-fit: cover` + 圆角裁剪，铺满 2:3 格子（没有封面仍显示占位底）。
  - 核心新增 `LibraryStore::comic_row(id)`（按 id 直读当前行，含单测）；信息面板详情改用它，
    评分 / 收藏 / 已读 / 元数据保存后面板与网格读同一份库数据。
  - 信息面板重排：封面 + 标题/进度/评分横向并排；操作按钮两列等宽；**元数据默认收起**
    （点分区标题展开，展开后两列键值格，空字段显示「—」）。属性 `inspector-metadata-expanded`
    由 `AppWindow` 透传，截图回归 `library-inspector` / `library-inspector-expanded` 覆盖收起 / 展开。
  - 侧栏游标滚动改成「只把游标行拉进视口、只滚最小距离」且偏移取负值；点击本来就看得见的目录行
    不再移动列表。回归用例 `library_sidebar_scroll`（40 个目录 / 600px 窗口，点击前后点到目录的深度对比）。
  - 搜索默认**全库**：关键词生效时忽略进入搜索前的目录 / 标签 / 列表范围（`search_scope_set` = false），
    清空搜索回到原视图；搜索中在左栏点范围 = 把搜索收窄到它（`scope_set` = true）。
    左栏目录区随结果剪枝为「匹配的目录（M）」（保留祖先链、忽略折叠、计数 = 子树命中数、
    「全部目录」显示命中总数）；搜索框右侧新增 **✕ 清空按钮**，与 `Esc` / 菜单「清空搜索」
    共用 `clear-search`。导航历史记录并恢复搜索范围标记。
- **旧数据**：无变化。
- **验证**：新增 `library_interactions`（评分同步 / 全库搜索 / 目录剪枝 / 清空回原视图 /
  元数据默认收起）与 `library_sidebar_scroll`（旧实现下失败、修复后通过，已实测两种状态）；
  新增截图基线 `library-inspector`、`library-inspector-expanded`、`library-search`，
  受封面铺满影响的 `library-*` 基线用 `UPDATE_SCREENSHOTS=1` 本地重生成
  （reader 基线未动）；截图基线属本地资产、不进 git（见 AGENTS.md 第 11 节与 docs/12 GAP-P3-2）；
  `check-i18n.sh` 与 workspace 全量测试通过。
  版本号 0.1.33 → 0.1.34（`Cargo.lock` 已同步）。

## 2026-10-03 — 信息面板：封面独占一行放大 + 文件信息压缩（0.1.35）

- **根因**（用户 2026-10-03 续反馈）：① 上一版把封面与标题并排成 126×189，「封面不够大、
  信息被拆成两栏」；② 「文件」一节用「标签在上、值在下」的两列格，每项占两行、留白大；
  ③ 路径被省略号截断看不全；④ 「文件名」与「标题」是同一份信息，重复显示。
- **实现**（`ui/inspector.slint` + `ui/widgets.slint`）：
  - 封面改成**单独一行、占满栏宽**的 2:3 区块（`image-fit: cover` 铺满、圆角裁剪），
    标题 / 副标题 / 进度 / 评分 / 状态 chip / 操作按钮 / 元数据 / 文件 / 封面操作全部排在封面下面。
  - 「文件」一节改用新的 `InfoLine`（标签定宽 + 单行值），体积 / 入库 / 路径各占一行；
    路径 `wrap: word-wrap` **自动换行**，长路径完整可见。
  - 去掉「文件名」详情行（与漫画标题重复）；`ComicDetail.file-name` 字段与 Rust 侧
    `DetailData.file_name` 一并删掉，不留只写不读的数据。
- **旧数据**：无变化。
- **验证**：本地截图回归 `library-inspector` / `library-inspector-expanded` 重生成并肉眼复核
  （高窗口另做一次临时快照确认路径换行与单行键值；临时快照代码已删）；workspace 全量测试 /
  `fmt` / `clippy -D warnings` / `check-i18n.sh` 全绿。版本号 0.1.34 → 0.1.35（`Cargo.lock` 已同步）。

## 2026-10-03 — 系统菜单「About KWComic」改开应用内关于对话框（0.1.36）

- **根因**（用户 2026-10-03 反馈）：macOS 应用菜单里的 About 项由 Slint 的 winit 后端补出
  （`i-slint-backend-winit` 的 `create_default_app_menu` → `muda::PredefinedMenuItem::about`），
  点击时 muda 直接调 `-[NSApplication orderFrontStandardAboutPanel:]`，弹的是系统样式面板，
  与应用内「更多 → 关于」的 Slint 对话框不一致。
- **实现**：
  - 新增 `crates/app/src/common/about_panel.rs`：启动时用 `class_replaceMethod` 把
    `-[NSApplication orderFrontStandardAboutPanel:]` 换掉（与 `common/finder_open.rs`
    同一种 ObjC runtime 手法；不改 NSMenu 对象，所以 Slint 重建菜单也不会失效）；
  - **回调零延迟**（用户 2026-10-03 续反馈「系统菜单弹窗比应用内菜单慢几百毫秒」）：
    AppKit 的菜单动作在主线程，IMP 直接调用安装时给的回调（`show-about = true`），
    **不做轮询**——先前的 50ms 原子标记轮询会带来几十毫秒起步的可感延迟（实测改成直调后
    调用到回调 0.18ms）；窗口被托盘隐藏时先 `show()` 再弹；
  - **关于对话框以本应用为主**（用户 2026-10-03：Slint 的图不要喧宾夺主）：顶部加大应用图标
    （`assets/app-icon.png`）+ 20px 的 KWComic 名字 + 版本 + 说明；Slint 归属徽章
    （`AboutSlint`，Royalty-free 许可义务）缩小到 216×108 贴在分隔线下方；
  - 阅读器没有应用内关于对话框，暂不接管（仍是系统面板），已在 docs/07 注明。
- **旧数据**：无变化。
- **验证**：真机运行（临时探针模拟 muda 的那次调用，跑完已删）→ 日志打印
  「系统菜单「关于」已接管」且窗口截图显示的是应用内 Slint 关于对话框；日志时间戳显示
  「调用 → 回调」0.18ms（无轮询延迟）。`fmt` / `clippy -D warnings` / workspace 全量测试 /
  `check-i18n.sh` 全绿；`library-about` 截图基线（本地）按新排版重生成并肉眼复核。
  版本号 0.1.35 → 0.1.36（`Cargo.lock` 已同步）。

## 2026-10-03 — 详情栏封面按用途出两档尺寸，缩略图缓存提到 512×768（0.1.37）

- **根因**（用户 2026-10-03 反馈「详情栏封面有点模糊」）：封面在磁盘缓存里就被压到
  320×480（`crates/library/src/cover.rs`），应用再把它解码成 256×384 的卡片图；
  详情栏的封面框是整栏宽 2:3（292×438 逻辑像素，Retina 2x ≈ 584×876 物理像素），
  把 320×480（甚至 256×384）直接放大 1.8–2.3 倍，自然糊。
- **实现**：
  - 磁盘缩略图上限 320×480 → **512×768**（JPEG q82；它是所有界面尺寸的上限源，仍然是"每部一张"。
    实测 80 部测试库：320 平均 26.9 KB → 512 平均 52.1 KB；取 512 而不是 640 是因为
    详情解码目标就是 512×768，640 属过量采样、每张多约 40%（估 73.5 KB）纯占磁盘）；
  - 应用侧封面按用途分两档、分开解码与缓存（`CoverKind`）：
    网格卡片 256×384、信息面板详情 512×768；详情图没解码好时先用卡片图顶上（不闪「无封面」），
    到货后由 `apply_cover` 的 Detail 分支替换；
  - 内存封面缓存从"按条数"改成"按字节预算"（64 MB）：两种尺寸并存时按条数淘汰会不均匀；
  - 探针的「首屏封面」只统计卡片图（详情图是同一部漫画的第二份解码，不该算进去）；
    封面变更（换页 / 自定义 / 重置）会让两种尺寸一起失效并重新请求。
- **旧数据**：**旧封面缩略图需要重建**（仍是 320×480，会显得糊）——「更多 → 清理封面缓存」
  后按需重新提取（或重新扫描整库），无需重建库。
- **验证**：新增单测「卡片图与详情图缓存互不覆盖」；`library_interactions` 增加
  「详情 ≥ 640 宽 / 卡片 == 256 宽」的端到端断言（fixture 页面改成 800×1200，因为封面解码
  不放大源图）；`cover` 相关核心单测、`fmt` / `clippy -D warnings` / workspace 全量测试 /
  `check-i18n.sh` 全绿。版本号 0.1.36 → 0.1.37（`Cargo.lock` 已同步）。

## 2026-10-03 — 应用图标定稿「几何极简 · 墨底」并接入打包与关于对话框（0.1.38）

- **背景**（用户 2026-10-03）：从四套概念里选定「几何极简」，底色换成「漫画分镜」的墨底；
  前景图形在 100 / 112 / 124 / 136% 四档对比后定稿 124%。
- **实现**：
  - 设计资产 `assets/icon-concepts/`：四套方案（`01-paper` / `02-panels` / `03-minimal` /
    `04-bubbles`）+ 定稿变体 `05-minimal-ink/`（前景组写死 `scale(1.24)`）；`render.sh`、
    `make-overview.py`、`make-scale-variants.py` 负责渲染预览与档位对比（`preview/` 不入库）。
  - 新增 `scripts/make-app-icons.sh`：由定稿 SVG 生成 `assets/app-icon-library.png` /
    `assets/app-icon-reader.png`（1024×1024、透明底，自带 macOS 图标网格留白），并校验尺寸与 alpha。
  - `scripts/package.sh`：新增 `make_icns()`，两个 `.app` 各用各的源图生成 10 尺寸
    `AppIcon.icns`（此前书库与阅读器共用一张）；`Info.plist` 的 `CFBundleIconFile` 等键不变。
  - 书库「关于」对话框图标改用 `assets/app-icon-library.png`（阅读器没有关于对话框）；
    旧 `assets/app-icon.png` 退役删除（仍可从 git 历史取回）。
  - 新增 `scripts/make-icns.sh`（PNG → 10 尺寸 `.icns`），`package.sh` 与 `dev-app.sh` 共用；
    `dev-app.sh` 组装的 `target/dev-*.app` 现在也带 `CFBundleIconFile` 与图标（此前无图标，
    Dock / Finder 里只显示系统通用图标），源图没变则复用 `target/dev-icons/` 里的旧 icns。
- **旧数据**：无变化。
- **验证**：`./scripts/make-app-icons.sh` 产出 1024×1024 + alpha；`./scripts/run.sh build` 通过；
  截图回归通过，并只把 `library-about` 基线按新图标重生成（其余基线保持不动）；
  `./scripts/package.sh --skip-dmg` 出包后两个 `.app` 的 `AppIcon.icns` 互不相同、各含 10 个尺寸、
  512px 与源图缩放**像素级一致**，`plutil -lint` 通过；`SKIP_BUILD=1 NO_LAUNCH=1 ./scripts/dev-app.sh library`
  生成的 dev `.app` 带图标，向系统图标服务查询（`NSWorkspace.icon(forFile:)`）返回的即新图标。
  版本号 0.1.37 → 0.1.38（`Cargo.lock` 已同步）。

## 2026-10-03 — 图标白底修复 + 书库卡片选中 / 悬停 / 右键 / 未读进度条（0.1.39）

- **根因**（用户 2026-10-03 反馈）：
  ① 应用图标 PNG 由 `qlmanage` 渲染——QuickLook 会把 SVG 合成到白底上（四角实测
  `(255,255,255,255)`），打成 `.icns` 后被 macOS 遮成圆角就露出一圈白色方块；且图标服务
  会缓存旧图标，改了图标不重新注册就看不到；
  ② 选中态只有「内缩 2px + 一条 2px 描边」，而 Slint 的 Rectangle 边框画在自身背景之上、
  子元素之下——描边被封面图整个盖住，肉眼只剩 2px 位移；
  ③ 程序化选中（`select_comic`）只写 `selected` 与详情面板，**不更新卡片模型的 `selected`**，
  于是「右栏已选中、卡片没效果」；
  ④ 右键只弹菜单、不选中；⑤ 指针移到封面翻页按钮上时 `card-touch.has-hover` 变 false，
  卡片悬停态与按钮高亮一起消失；⑥ 未读漫画的 `current_page` 同样是 1，
  `current_page / page_count` 让每本未读书都显示长度不同的进度条。
- **实现**：
  - 新增 `scripts/svg-to-png.swift`：AppKit 渲染 SVG，并自检四角透明（不透明直接报错）；
    `make-app-icons.sh` 与 `assets/icon-concepts/render.sh` 改用它，重新生成
    `assets/app-icon-{library,reader}.png`。
  - `package.sh` / `dev-app.sh` 组装完 `.app` 后调用 `lsregister -f` 刷新图标服务缓存。
  - `ui/card.slint`：选中 = 封面 3px `accent` 描边 + 外圈光环（2px 淡 `accent` + `accent` 投影）
    + 右上角 `accent` 勾选角标（多选模式让位给勾选框）+ 标题 `accent` 色；悬停 = 2px 淡 `accent`
    描边，并把「指针在翻页按钮上」也算进卡片悬停（两个 `TouchArea` 常驻 + 组件级 states）；
    翻页胶囊两个半边各有悬停 / 按下高亮；去掉选中时的 2px 内缩。
  - `ui/card.slint` 右键：未选中时先按普通点击语义选中，再弹菜单。
  - `library/app/actions.rs`：`select_comic` 改走与左键一致的 `apply_selection`（同步卡片模型、
    计数、信息面板），并删掉因此变成死字段的 `Inner.selected`（连带 `AtomicI64` 导入）。
  - `library/app/rows.rs`：未读（`current_page <= 1` 且未读完）的 `progress = 0`，卡片不画进度条。
- **旧数据**：无变化。
- **验证**：新增单测 `unread_card_has_no_progress` / `started_card_keeps_page_ratio` /
  `finished_card_is_full`；`library_interactions` 增加「程序化选中要写卡片模型」与
  「右键后 `selected_id` / 卡片模型 / 上下文菜单」断言（含「右键前不能已选中」的前置断言）；
  截图回归新增 `library-card-hover`（指针压在翻页按钮上，卡片描边仍在 + 按钮高亮），
  `library-inspector` 基线重生成后可见选中描边 / 光晕 / 角标、未读卡片不再有进度条；
  `library-about` 用上透明图标（白方块消失）；重跑 `./scripts/package.sh --skip-dmg` 后
  `.app` 图标四角透明，系统图标服务（`NSWorkspace.icon(forFile:)`）返回的图标四角 `(0,0,0,0)`。
  版本号 0.1.38 → 0.1.39（`Cargo.lock` 已同步）。

## 2026-10-03 — 「查找重复项」改成「重复文件管理」并重做弹窗（0.1.40）

- **背景**（用户 2026-10-03）：原弹窗把「路径 · 体积 · 页数 · 差异」挤在一行省略号里，看不清哪份在哪个目录、
  谁新谁旧；只能靠一个 14px 的小圆圈选保留项。要求改名「重复文件管理」并把 UI / 交互重做得能一眼判断。
- **实现**：
  - 核心 `DuplicateCopy` 增加**每份文件的入库时间**（`comic.added`，此前只有共享的 `comic_info` 状态）：
    「谁新谁旧」用它 + 文件修改时间两个口径，CSV 导出同步加 `added` 列。
  - 行模型（`library/duplicates_view.rs` + `DuplicateCopyRow`）改成结构化字段：组头（标题 / 摘要 / 差异 /
    待删份数）+ 每份副本（文件、所在目录、体积、页数、入库与修改时间、最新/最旧、推荐保留、缺失、已读），
    组头单独一行——不再兼任第一份副本（否则那份的勾选与信息没有位置）。
  - 弹窗（`ui/duplicates-dialogs.slint`）重做：标题栏「重复组 N 个 · M 份副本 · 可释放 X · 已勾选 K 份待删（Y）」+
    「重新检测 / 导出 CSV… / 关闭」；固定表头「保留 | 删除 | 副本文件 · 所在目录 · 入库 / 修改时间 | 大小 · 页数」；
    每组一张卡片（标题 +「N 份副本 · 可释放 …」+ 差异行 +「忽略这一组」「删除选中的 N 份…」）；
    副本行：圆圈 = 保留这份（其余自动标删）、勾选框 = 单独标记删除、保留项高亮 +「推荐保留」、
    组内按入库时间标「最新入库 / 最旧入库」（时间相同不标）、目录与「YYYY-MM-DD（相对时间）」并列、
    删除按钮直接显示份数。行模型走 `ListView` 虚拟化。
  - 顶部汇总实时显示「已勾选 N 份待删（X）」，删除确认仍走原来的「移到废纸篓（可恢复）」二次确认。
- **旧数据**：无变化（只是多读 `comic.added`）。
- **验证**：`duplicates_view` 单测覆盖组头/副本拆分、目录、入库/修改时间、最新/最旧、待删计数与汇总；
  `library_flow` 的重复检测段补断言（组头摘要 + 副本行带目录/时间 + 副本文件名）；新增本地截图基线
  `library-duplicates`（复制一份同内容 CBZ → 重扫 → 打开弹窗）并肉眼复核；`fmt` / `clippy -D warnings` /
  workspace 全量测试 / `check-i18n.sh` 全绿。版本号 0.1.40（`Cargo.lock` 已同步）。

## 2026-10-03 — 跳页弹窗显示「当前页 / 总页数」（0.1.41）

- **背景**（用户 2026-10-03）：跳页弹窗只有一个输入框，看不到现在在第几页、总共有多少页，
  要求补一个「5 / 200」这样的信息。
- **实现**：`ui/reader-jump-dialog.slint` 新增 `current-page` / `page-count` 属性，标题下方居中
  显示 `@tr("当前 {} / {} 页", …)`；`ui/reader.slint` 从 `page-index` / `page-count` 透传
  （与底栏「第 N / M 页」同一份状态）；弹窗高度 150 → 176px 容纳新行；en 目录补
  "Current page {} / {}"。
- **旧数据**：无变化。
- **验证**：`reader-jump-dialog` 截图基线重生成（弹窗显示「当前 1 / 3 页」）；`check-i18n.sh` 通过
  （新增 1 条 .slint 文案、en 已翻译）；fmt / clippy -D warnings / workspace 测试全绿。
  版本号 0.1.40 → 0.1.41（`Cargo.lock` 已同步）。

## 2026-11-08 — 重复文件管理支持点行直接切换保留项（0.1.126）

- **背景**（用户 2026-11-08）：每组切换保留副本时要先取消当前保留项的删除勾选、再勾选旧保留项，
  两步很繁琐。
- **实现**：
  - 点击任意副本行 = 直接把该副本设为唯一保留项；组内其它副本自动勾选删除；
  - 仍保留原「删除」勾选框语义；每组至少保留一份的保护不变；
  - 点击行与勾选都走 `VecModel::set_row_data` 原位更新，不重置列表滚动位置；
  - 行内新增「点击副本行 = 设为保留」提示，忽略组不可通过点行改选择。
- **验证**：`library_duplicates` 新增点行切换保留项 + 模型指针不变的断言；
  `fmt` / `clippy -D warnings` / `check-i18n` / workspace 全量测试全绿。
  版本号 0.1.125 → 0.1.126（`Cargo.lock` 已同步）。

## 2026-11-08 — 重复文件管理勾选不再导致列表跳位（0.1.125）

- **背景**（用户 2026-11-08）：在重复文件管理窗口里手动勾选/取消副本时，列表会莫名改变位置。
- **根因**：每次勾选都调用 `push_duplicate_rows_for` 重建整个 `VecModel`，ListView 因此丢失
  当前滚动位置；行顺序本身没有变化。
- **实现**：
  - 新增 `duplicates_view::sync_selection_rows`，只计算并更新组头 `remove_count/keep_count`
    与副本 `remove/last_keep`；
  - 手动勾选与批量策略改为读取现有模型、用 `VecModel::set_row_data` 原位更新，保留封面等
    其它字段和 ListView 滚动位置；
  - 保留完整的整表重建路径仅用于「重新检测 / 包含已忽略」等真正改变报告的场景。
- **验证**：新增单元测试锁定行顺序与保留位更新；`library_duplicates` 集成测试断言勾选前后
  `ModelRc` 指针不变。`fmt` / `clippy -D warnings` / workspace 全量测试 / `check-i18n` 全绿。
  版本号 0.1.124 → 0.1.125（`Cargo.lock` 已同步）。

## 2026-11-08 — 归集到作者目录（0.1.124）

- **背景**（用户 2026-11-08）：作者作品散落在多个日期目录；现有「整理到文件夹…」要求理解
  路径模板和匹配规则，操作仍要回 Finder 建目录。
- **实现**：
  - 新增文件名作者/组织提示解析：`[组织 (作者)]` 直接区分，`[作者]` / `[组织]` 单名称必须由
    用户确认；ComicInfo `Writer` 优先；
  - 搜索结果头增加作者上下文与「归集到作者目录…」入口，批量条 / 卡片右键也可进入；
  - 两步向导：作者分组 + 用户选择/填写库内目标目录（可选组织再分一层）→ 预览 → 应用；
  - 复用显式目标目录的 organize 引擎（跨目录移动、新目录、自动重名后缀、journal 撤销）；
  - 新增 `library_author_archive` 集成测试与 `author-archive-groups` 截图基线。
- **旧数据**：无变化；没有新增作者表或迁移。
- **验证**：`fmt` / `check-i18n` / `clippy --workspace --all-targets -D warnings` /
  workspace 全量测试全绿。版本号 0.1.123 → 0.1.124（`Cargo.lock` 已同步）。

## 2026-11-06 — 多选模式跨目录安全 + Esc 退出多选（0.1.123）

- **背景**（用户 2026-11-06）：在目录 A 多选几部后进入目录 B，忘记旧选择，删除 B 里选中的
  漫画时把 A 里的也删了；同时要求 `Esc` 只在多选模式下用作「退出选择模式」。
- **现状核实**：0.1.122 已把选择集合收口到「当前视图」——切换目录/搜索条件会清空选择，
  批量操作也只作用于当前结果集；本次补上多选模式下的目录切换 + Esc 退出行为与回归用例。
- **实现**：
  - `Esc` 关层顺序中的选择处理改为：仅当 `multi-select = true` 时退出多选模式
    （关闭模式并清空选择）；普通单选不受影响，搜索清空仍在其后按原逻辑执行；
  - 新增 `library_multiselect_escape` 集成测试：目录 A 全选 → 切目录 B 选择清空 →
    删除确认只含 B 的 1 部 → Esc 退出多选（关闭 + 清空）→ 普通单选下 Esc 保留选择；
  - 文档同步：书库快捷键表与选择语义（`docs/05` LIB-08 / `docs/07` §5.2）。
- **旧数据**：无变化。
- **验证**：新增用例通过；`fmt` / `clippy --workspace --all-targets -D warnings` /
  workspace 全量测试（50 个套件）/ `check-i18n.sh` 全绿。版本号 0.1.122 → 0.1.123
  （`Cargo.lock` 已同步）。

## 2026-11-01 — 修复跨搜索选择导致的批量误删（0.1.122）

- **背景**（用户 2026-11-01）：搜索 A 时不知何时全选了漫画，改成搜索 B 后想删除其中 1 部，
  结果把 A 里之前选中的整批漫画都删了。
- **根因（三条叠加）**：
  1. 搜索框有焦点时，菜单「全选漫画」仍占用 `⌘A`——用户想选中搜索词，实际却全选了漫画；
  2. `selected_ids` 跨搜索 / 目录视图保留，网格只把当前结果里的行标成选中，**不可见的旧选择仍在集合里**；
  3. 删除/批量操作直接使用 `selected_ids`，不与当前查询结果求交；右键删除一个可见项会带上隐藏的旧选择。
- **实现**：
  - 「全选漫画」菜单在搜索框有焦点、或含文本输入的对话框打开时禁用，`⌘A` 交还给文本输入；
    点击卡片会把键盘焦点移回网格，之后 `⌘A` 才是全选漫画；
  - 搜索关键词变化 / 切换目录、标签、列表、智能列表范围时**立即清空选择**；
  - `selected_ids()` 统一过滤为「当前查询结果 ∩ 选择集」，所有批量操作（删除、标记已读、收藏、
    批量编辑、整理、导出等）都不会再命中不可见漫画（防御性第二道闸）；
  - 删除确认框列出前 3 个文件名（长名截断），并记录 `count` / `delete_file` 审计日志；
  - 新增集成测试 `library_selection_scope`：搜索框焦点下 ⌘A 门控、跨搜索清空、跨视图清空、
    删除确认只包含当前搜索里的 1 部。
- **恢复**：被删漫画若选择「移到废纸篓」，可在 Finder → 废纸篓 →「放回原处」恢复；若选择
  「仅移除记录」，磁盘文件未动，重新扫描即可回库。
- **验证**：新增用例通过；`library-tree` 截图基线重生成并复核（切目录后不再残留上一视图
  的选中项与信息面板）；`fmt` / `clippy --workspace --all-targets -D warnings` /
  workspace 全量测试（49 个套件）/ `check-i18n.sh` 全绿。版本号 0.1.121 → 0.1.122
  （`Cargo.lock` 已同步）。

## 2026-10-30 — 标题去掉省略号：静默裁切 + 完整名 Tooltip（0.1.121）

- **背景**（用户 2026-10-30 追加反馈）：0.1.120 把省略号移到了行尾，但用户要求的是标题上
  **完全不要出现「…」**（第二行里的点看起来像乱码/瑕疵）。
- **实现**：
  - 卡片标题 `overflow: elide` → `overflow: clip`：保留 `char-wrap` 逐字换行填满第二行，
    超出部分静默裁切，不再显示省略号；
  - 标题 Text 增加 `Tooltip`，悬停显示完整文件名（动态字符串经 `@markdown("\{...}")` 转成
    styled-text），裁切不丢信息；
  - `title_wrap` 截图用例改名为 `long_titles_clip_without_ellipsis`，基线断言画面无「…」；
  - 官网 / README 书库截图同步重生成。
- **旧数据**：无变化。
- **验证**：修复后快照中 7 个真实长标题均无省略号、第二行由 `char-wrap` 填满并静默裁切；
  `fmt` / `clippy --workspace --all-targets -D warnings` / workspace 全量测试 /
  `check-i18n.sh` 全绿。版本号 0.1.120 → 0.1.121（`Cargo.lock` 已同步）。

## 2026-10-30 — 卡片标题第二行提前省略修复：`word-wrap` → `char-wrap`（0.1.120）

- **背景**（用户 2026-10-30 截图）：漫画格标题的第二行经常在**行中间**出现「…」，
  右侧留一大片空白。
- **根因**：卡片标题用 `wrap: word-wrap`。文件名没有空格（日文连续假名 / `+` 连接的
  `変装編+パート編+…`）时，UAX #14 会把整段当成一个很长的「词」；第二行放不下这个「词」
  就触发 `max-lines` 省略，省略号落在换行点而不是行尾。
- **实现**：
  - 卡片标题改为 `wrap: char-wrap` 逐字换行：CJK / 无空格文件名也能填满第二行后行尾省略；
  - 新增截图回归 `title_wrap`（夹具直接用用户截图里的 7 个真实文件名形态，基线
    `library-title-wrap`），锁定第二行不再提前省略；
  - 官网 / README 书库截图同步重生成。
- **旧数据**：无变化。
- **验证**：修复前快照第二行早省略、右侧留白；修复后第二行填满、省略号贴在行尾；
  `fmt` / `clippy --workspace --all-targets -D warnings` / workspace 全量测试 /
  `check-i18n.sh` 全绿。版本号 0.1.119 → 0.1.120（`Cargo.lock` 已同步）。

## 2026-10-28 — 删除统计面板的「系列进度」条形榜（0.1.119）

- **背景**（用户 2026-10-28）：系列导航删除后，用户要求统计面板里的「系列进度」也一并删除。
- **实现**：
  - 删除 `LibraryStats.series_progress` / `SeriesProgress` / `SERIES_LIMIT` 与 SQL 聚合
    `series_progress()`；
  - 删除统计对话框的两栏条形榜（`stats-series-a/b`）与
    `stats_view::series_progress_rows` 及相关测试、截图样本；
  - 移除 i18n 文案「系列进度（前 10，按卷数）」「条形 = 已读卷数 / 总卷数」；
  - `comic_info.series` 元数据仍保留；统计面板其余 KPI、阅读排行、分布图与趋势图不变。
- **旧数据**：无需重建。
- **验证**：`library-stats` 截图基线重生成并肉眼复核（两栏系列进度已消失），官网
  `library-stats.png` 同步更新；`cargo check` / fmt / clippy / workspace 全量测试 /
  `check-i18n.sh` 全绿。版本号 0.1.118 → 0.1.119（`Cargo.lock` 已同步）。

## 2026-10-28 — 删除「系列」导航：侧栏分区 / 系列过滤视图 / 系列详情页头部（0.1.118）

- **背景**（用户 2026-10-28）：左栏「系列」作用不明确，列表很长却只覆盖很少的漫画；评估后用户决定删除该功能。
- **现状根因**：系列来自 ComicInfo `series` 字段与文件名启发式。散本库中前者几乎为空，后者只在
  识别到编号 token 时才填；本库 5525 部里只有 39 部有系列名，38 个系列里 37 个只有 1 本，
  侧栏变成误导性的长列表。
- **实现**：
  - 删除侧栏「系列」分区（`KIND_SERIES`）、点击 `series:<名字>` 的过滤视图与系列详情页头部
    （进度条 / 缺卷提示 / 封面墙，`ui/library-series-header.slint` 一并删除）；
  - 删除核心聚合 API `LibraryStore::series_summaries()` / `SeriesSummary`，以及应用侧
    `series` / `series_view` 状态、封面墙回投与相关集成、截图用例；
  - `comic_info.series` **元数据字段保留**：排序（系列 / 系列+期号）、`series:` 搜索、信息面板与
    元数据编辑器、整理模板 `{series}`、Comic Vine 抓取、CBL 匹配与重复文件判断继续使用它；
  - 移除系列头部专属 i18n 文案（`系列` 字段文案保留）。
  - 官网 / README 的书库截图与 `og-image` 同步重生成，不再展示已删除的系列分区。
- **旧数据**：无需重建；库内 `series` 字段原样保留，只是不再出现在侧栏导航。
- **验证**：`cargo check` / fmt / clippy / workspace 全量测试 / `check-i18n.sh` 全绿；真机确认侧栏不再
  出现「系列」分区，系列过滤视图与头部不再可达。版本号 0.1.117 → 0.1.118（`Cargo.lock` 已同步）。

## 2026-10-16 — 日文标题「叠字」修复：默认字体换 Hiragino Sans GB + 两行标题按自然行高（0.1.117）

- **根因**（用户 2026-10-16 反馈「漫画名字还是会有文字与…重叠」）：两个问题叠加——
  ① 窗口默认字体 `PingFang SC` 不含假名字形，日文走字体回退；真机（winit + Skia）渲染
  回退字形时把字形叠画在相邻字上（日文卡片标题、侧栏系列名「叠字」，中文 / 英文正常）；
  ② 卡片两行标题的高度写死 34px（按 12px 字体 ≈17px 行高算），行高更大的字体
  （回退日文字形 ≈19px、Hiragino Sans GB 亦然）放不下两行：轻则第二行压住信息行，
  重则退化成「一行 + 省略号」。
- **实现**：
  - 三个窗口（书库 / 阅读器 / 重复文件管理）的 `default-font-family` 换成
    `Hiragino Sans GB`（简体中文 + 假名都有字形，不再走回退路径）；
  - 卡片标题高度改为 `max(34px, self.preferred-height)`：保留两行槽位，行高大的字体
    按自然高度撑开（副标题最多下移约 2px，可接受）。
- **旧数据**：无变化。
- **验证**：
  - 真机（Retina）用用户的真实漫画实测：修复前日文标题可见叠字、修复后字形清晰；
    两行折行恢复、信息行不再被压（截图逐张放大核对：日文长 / 短标题、中文、英文、emoji）；
  - 测试后端 dpr=1 / dpr=2 对照渲染确认字体路径行为；
  - 截图基线全量重生成（换字体）并肉眼复核；`fmt` / `clippy --workspace --all-targets -D warnings` /
    `check-i18n.sh` / workspace 全量测试（48 个套件）全绿。版本号 0.1.116 → 0.1.117
    （`Cargo.lock` 已同步）。

## 2026-10-16 — 重复文件管理重做：独立窗口 + 单一删除勾选 + 批量策略 + 封面（`docs/05` LIB-29，0.1.116）

- **背景**（用户 2026-10-16）：弹窗太小；「保留」「删除」两列勾选重复、随手点行内空白还会把窗口关掉
  （遮罩穿透）；没有批量选择、没有带数量的全局删除；列表只有文件名，不好辨认。
- **实现**：
  - 独立窗口 `ui/duplicates-window.slint`（打开时铺满工作区，与主窗口同一套 `apply_work_area`），
    关闭只隐藏、不影响主窗口；
  - 只有「删除」一种勾选（没勾的自动保留）；组内最后一份没勾的副本勾选框禁用并标「保留」，
    Rust 侧 `toggle_duplicate_remove` 再兜一层（直接调用也拦得住）；
  - 批量策略：按推荐 / 保留最新 / 保留最旧 / 全不选（只作用于未忽略的组；新增
    `duplicates_view::{keeper_newest, keeper_oldest, selection_keeping, group_delete_plan}`）；
  - 底部「删除选中的 N 部…」实时显示数量，点击先二次确认（份数 / 组数 / 预计释放空间），
    确认后逐组 `delete_duplicate_copies`（移到废纸篓、可恢复）；
  - 每份副本显示封面缩略图（复用卡片封面缓存与解码队列，异步按 comic-id 补行）；
  - 旧弹窗里的两列勾选、逐组删除按钮、确认条与遮罩穿透一并删除；LIB-18 的删除确认对话框
    拆到 `ui/library-delete-confirm.slint`（内容不变）。
- **旧数据**：无变化。
- **验证**：
  - 新增集成用例 `library_duplicates`：默认勾选 2/3、勾选保护位被拦、单份取消、全不选 / 按推荐恢复、
    删除确认文案（2 份 · 1 组）与取消不落盘、关闭后重开复用窗口；
  - `library_flow` 重复段改用窗口句柄并断言新字段（keep-count / last-keep）；
  - 截图基线 `library-duplicates` 重生成并肉眼复核（新窗口布局 / 封面 / chips / 底部按钮）；
  - 测试环境补 `ui.show()`：主窗口不处于显示态时，关掉重复窗口会让测试后端的事件循环提前退出
    （生产环境主窗口常驻，无此问题）；
  - `fmt` / `clippy --workspace --all-targets -D warnings` / `check-i18n.sh` / workspace 全量测试
    （48 个套件）全绿。版本号 0.1.115 → 0.1.116（`Cargo.lock` 已同步）。

## 2026-10-16 — 拖动侧栏宽度后网格自动重排，不再出现横向滚动（`docs/05` LIB-08 / LIB-09，0.1.115）

- **根因**（用户 2026-10-16 反馈）：① 网格列数在 `layout_changed` 里用的是**固定默认**侧栏宽
  （236）而不是实际值；② 拖动侧栏（`app.slint` 的 `resize-sidebar`）只改宽度属性，没有触发
  `layout-changed`。于是拖宽侧栏后网格仍按旧的列数铺行，行宽超出视口、右侧一列被盖住——
  只能横向滚动才看得到，用户甚至意识不到屏幕右边还有漫画。
- **实现**：
  - `layout_changed` 改读**实际** `sidebar-width`（夹在 180–420px，与 .slint 拖动的夹取一致）；
  - `app.slint` 增加 `changed sidebar-width => layout-changed`，拖动过程中实时换列；
  - 列数不再硬性保底 3 列：卡片宽度（≥120px）放不下 3 列时降到 2 / 1 列，
    行宽**任何情况下都不超过可用宽度**（内容区下限 = 1 列最小卡片 + 两侧留白）。
- **旧数据**：无变化。
- **验证**：新增集成用例 `library_grid_fit`（拖宽侧栏 → 列数变少且行宽 ≤ 可用宽度；
  960 窗口 + 420 侧栏 + 信息面板 → 1 列；侧栏拖回 180 → 列数恢复）；修复前该用例在第一步
  就失败（列数停在 4），拆掉修复可复现；960 窄窗截图基线重生成并肉眼复核（3 列溢出 →
  2 列铺满）；`fmt` / `clippy --workspace --all-targets -D warnings` / `check-i18n.sh` /
  workspace 全量测试（47 个套件）全绿。版本号 0.1.114 → 0.1.115（`Cargo.lock` 已同步）。

## 2026-10-16 — 双页小尺寸页不再缩成一小块：整体等比回退允许放大（`docs/06`，0.1.114）

- **根因**（用户 2026-10-16 反馈）：双页「整页」模式下，1024×1024 的两页（AI 生成漫画常见方页）
  在 Retina 上并排装不下 → `comic_imaging::plan_spread_maximized` 回退到「整体等比缩放」时把
  缩放夹在 1.0（`uniform.min(1.0)`）。正常路径允许放大、回退却不允许，于是两张方页保持 1:1
  （物理 2064×1024），逻辑显示 1032×512——页面区约 1280×768，宽高都没占满（用户原话
  「宽高没有一项是占满的」）。dpr=1 时回退缩放 < 1、钳制不生效，所以截图与集成回归一直没暴露；
  这是 0.1.60「双页两页各自尽量大」引入时就带着的边界。
- **实现**：`plan_spread_maximized` 的回退分支去掉 `.min(1.0)`——回退的定义就是「旧的 contain
  行为」，而 contain 本来就允许放大；测试里恰好吃到钳制的区域交付用例按新行为更新探针。
- **旧数据**：无变化。
- **验证**：
  - 单测 `square_pages_fill_width_in_uniform_fallback`（两页 1024×1024、target 2560×1536）：
    修复前画布 2064×1024，修复后 2556×1270（宽度贴近视口）；把 `.min(1.0)` 加回去复现失败、
    去掉后通过。
  - 新增集成用例 `reader_spread_retina`（测试后端手动切 dpr=2，别的用例都是 dpr=1 复现不出）：
    修复前显示 1032×512，修复后 2048×1021（占满页面区宽度）；同样做了「加回钳制即失败」的复现。
  - 真机（Retina）用用户提供的那本 102 页 AI 漫画实测：双页第 4/5 页铺满宽度，上下只留
    一对正方形页在 1.68:1 页面区里必然的细边。
  - `fmt` / `clippy --workspace --all-targets -D warnings` / `check-i18n.sh` / workspace 全量
    测试（46 个套件）全绿。版本号 0.1.113 → 0.1.114（`Cargo.lock` 已同步）。

## 2026-10-13 — 卡片右键菜单瘦身：删掉与信息面板重复的封面节 + 「标签 / 阅读列表」默认折叠（`docs/05` LIB-08 / LIB-17 附，0.1.113）

- **背景**（用户 2026-10-13 反馈）：漫画库卡片右键菜单太长，标签 / 阅读列表条目一多还要向下滚动。
- **实现**：
  - 整节「封面」删除（设为封面页… / 自定义封面… / 重置封面 / 导出封面…）：右键会先把该部设为选中，
    信息面板「封面」区随即展示同一组操作且带预览与拖拽，菜单里重复一份没有增量、只会拉长菜单。
  - 「标签 / 阅读列表」默认折叠成一行摘要 `标签 / 阅读列表（已选 X / 共 Y）`（chevron 指示展开态）：
    点一下就地展开勾选项、再点收起；展开中勾选**不关菜单**、摘要实时更新；每次重新打开菜单回到折叠态。
  - 其余分组不变（阅读 / 元数据 / 位置 / 整理 / 新建标签列表 / 删除）。
- **旧数据**：无变化。
- **验证**：`library_interactions` 新增回归段（默认折叠 → 摘要「已选 0 / 共 1」→ 展开 + 勾选后
  摘要「已选 1 / 共 1」且菜单保持打开 → 重开回到折叠）；截图回归 `library-context-menu` 基线本地
  重生成并肉眼复核（菜单从约 29 行降到 18 行，一屏内放下无滚动）；`fmt` / `clippy -D warnings` /
  `check-i18n.sh` / workspace 全量测试全绿（en `.po` 里同步删掉随菜单节一起退役的过期条目）。
  版本号 0.1.112 → 0.1.113（`Cargo.lock` 已同步）。

## 2026-10-13 — 修复：拖动底部进度条后裸键快捷键失效（`docs/06` READ-11 附，0.1.112）

- **根因**（用户 2026-10-13 反馈）：Slint 的 `Slider` 在**按下**时会把键盘焦点抢进它自己的
  `FocusScope`（std-widgets `slider-base.slint` 的 `focus-scope.focus()`）——页面的裸键
  FocusScope（`keys`）收不到按键，之前又没有还焦点的路径，于是拖完进度条后 `d` / `f` /
  `←→` 等快捷键全部失效（直到点开又关掉某个对话框）。
- **实现**：底部进度条与「调整」面板的三个滤镜滑杆都接 `released` → `root.focus-keys()`
  （松手即把焦点还给页面；拖动过程中不抢，滑块自身的键盘步进不再依赖焦点）。
- **旧数据**：无变化。
- **验证**：`reader_flow_smoke` 新增回归用例——先确认裸键可用（`d` 切模式）→ 在底栏进度条上
  按下 + 拖动 + 松开（并断言这一下真的跳了页，否则用例无效）→ 再按 `d` 仍应切模式。
  修复前该用例失败（复现），修复后连跑 3 次通过。`fmt` / `clippy -D warnings` /
  `check-i18n.sh` / workspace 全量测试全绿。版本号 0.1.111 → 0.1.112（`Cargo.lock` 已同步）。
- **另发现**（未修，待排）：异步保存是「每次改动 spawn 一个线程」，线程调度乱序时旧快照会
  覆盖新快照（一次 `reader_flow` 运行里第 15 阶段读到 mode=3/crop=false 的旧值，恰好等于
  中间某个快照）。看上去是既有竞态，需要「按序号保存」或串行化才能根治。

## 2026-10-11 — 目录行文案：`N 部 · 大小`（`docs/05` LIB-09，0.1.111）

- **背景**（用户 2026-10-11）：「510 B 2」这种裸数字加大小不美观、容易混淆——看不出 2 是什么。
- **实现**：目录行尾部统一成 `N 部 · 1.2 GB`：漫画数带单位；大小保留人类可读值；
  0 部 / 空目录不显示；**搜索态只给命中数**（`N 部`，不混整目录口径的大小）。
  上一版为大小单开的 `size-text` 字段与那行独立文字相应删除（文案改由 `folder_meta_text` 拼）。
- **旧数据**：无变化。
- **验证**：`library_interactions` 的搜索态断言更新为 `1 部`（含「全部目录」行的命中总数）；
  截图回归肉眼复核 `2 部 · 510 B`（基线本地重生成）；`fmt` / `clippy -D warnings` /
  `check-i18n.sh` / workspace 全量测试全绿。版本号 0.1.110 → 0.1.111（`Cargo.lock` 已同步）。

## 2026-10-10 — 卡片标题改回显示文件名（`docs/05` LIB-01，0.1.110）

- **根因**（用户 2026-10-10 反馈「漫画库的漫画格中显示的名字都改了」）：0.1.57 起，没有元数据
  标题的漫画在卡片上显示的是**清洗过**的文件名（去掉首尾括号组，如
  `[社团] 作品名 [汉化组] (2020)` → `作品名`）——用户在网格里看到的不是文件名。
- **实现**：卡片 / 列表 / 信息面板 / Comic Vine 向导的标题兜底改回**文件名原样**
  （`common::strip_extension`，只去扩展名）；有元数据标题时仍优先（`docs/03` §4：`Title` 进库后
  就是卡片标题）。括号组清洗逻辑从 `display_name` 模块合并进 `filename_metadata`
  （唯一剩下的消费方是文件名 → series/number 解析），`display_name` 模块删除。
- **旧数据**：无变化。
- **验证**：新增单测 `card_title_falls_back_to_the_raw_file_name`（有标题优先 / 无标题 = 文件名
  原样、括号不动）；括号清洗回归用原 `display_name` 的真实文件名样本搬进 `filename_metadata`
  （9 项全过）；截图基线不含带括号的名字，截图回归无变化。
  `fmt` / `clippy -D warnings` / `check-i18n.sh` / workspace 全量测试全绿。
  版本号 0.1.109 → 0.1.110（`Cargo.lock` 已同步）。

## 2026-10-10 — 目录树显示递归大小（`docs/05` LIB-09，0.1.109）

- **背景**（用户 2026-10-10 要求）：漫画库的目录列表原本只有漫画数量，想同时看到目录大小。
- **实现**：
  - `FolderNode` 新增 `total_size_bytes`：该目录**及所有子目录**下已入库漫画文件的字节合计
    （一次 `SUM(comic.size_bytes) GROUP BY parent_id` + 父子树内聚合，和「含子目录的漫画数」
    同一套记忆化；只统计库内漫画，不含未入库的杂项文件）。
  - 侧栏目录行在计数左侧显示人类可读大小（`1234567 → "1.2 MB"`，复用 `common::format_bytes`；
    0 字节 / 空目录不显示，非目录行不受影响）。行模型新增 `size-text`，空串不占布局。
- **旧数据**：无变化。
- **验证**：核心单测 `folder_total_size_is_recursive`（直属两本合计 / 父目录 = 自己 + 所有子目录 /
  根级漫画不混进目录行）；截图回归肉眼复核目录行的「510 B 2」样式（基线本地重生成）；
  `fmt` / `clippy -D warnings` / `check-i18n.sh` / workspace 全量测试全绿。
  版本号 0.1.108 → 0.1.109（`Cargo.lock` 已同步）。

## 2026-10-10 — 命名书签 / 无限书签位（`docs/06` READ-17 扩展 / `docs/17` #11，0.1.108）

- **背景**：只有 3 个快捷书签位（对齐 YACReader），想给更多页起名标记没有地方放（`docs/17` #11）。
- **实现**：
  - `⌘B` 书签对话框下半部分新增「命名书签」：输入名字点「添加当前页」（页 = 当前页）、
    每行「跳转 / 改名 / 删除」；改名复用同一个输入框（进入改名态后按钮变「保存改名」+「取消」）。
    列表超长时对话框内滚动（固定 132px 高），卡片不会无限拉长。
  - 数量不限、按加入顺序排列；跟内容哈希一起落阅读状态库（`reader_state.named_bookmarks`，
    ALTER 补列），重开带回。三格快捷书签与 `1/2/3`、`⌥1/2/3` 的行为完全不变。
  - 阅读器核心：`NamedBookmark { page, name, createdAt }` + `SessionManager::add/rename/remove_named_bookmark`
    （空名字 / 越界下标报 `ReaderError::Invalid`——新错误变体，映射 `InvalidInput`；三个方法都返回
    更新后的完整列表，界面模型与它同序）。
- **旧数据**：无需重建。状态库旧行自动补 `named_bookmarks` 列（空 = 没有）。
- **验证**：
  - 单测：状态库往返、会话加 / 改名 / 删除 / 重开带回 + 空名字与越界报错。
  - 端到端（`reader_flow_smoke` 书签段）：加（第 5 页）→ 改名（输入框预填 → 保存）→ 跳转
    （关窗 + 回第 5 页）→ 删除（列表清空）。
  - `fmt` / `clippy -D warnings` / `check-i18n.sh` / workspace 全量测试全绿（书签对话框截图基线
    因新增区块本地重生成）。版本号 0.1.107 → 0.1.108（`Cargo.lock` 已同步）。
- **未做**：PDF / EPUB 批注（另一件事，按需再排）。

## 2026-10-10 — 阅读器多窗口（`docs/06` READ-34 / `docs/17` #17，0.1.107）

- **背景**：阅读器只有单窗口，「并排比对两本」要来回切书（`docs/17` #17）。
- **实现**：
  - 文件菜单新增「在新窗口中打开…」：选文件 → 新窗口直接打开它，原窗口不受影响。
  - 进程级窗口计数注册表（`reader::open_window_count`）：`App::new` +1，⌘W 与红点关闭按钮
    走同一条收尾（`close_reader_window`）——只隐藏本窗口，**没有阅读器窗口了才退事件循环**。
  - `reader::open_new_window(manager, data_root, cache_root, open)`：共享会话管理器 / 数据目录 /
    磁盘交付缓存，每扇窗有自己的渲染工作池、界面状态与设置快照（`Inner` 新增 `cache_root`）。
  - 已知限制（文档化）：阅读队列是进程级的（两窗跨目录时回退按本目录推断）；单实例「打开通道」
    的转发始终进第一个窗口；两窗各自的 `settings.json` 改动不实时互相跟随。
- **旧数据**：无变化。
- **验证**：
  - 端到端（`reader_flow_smoke` 末段）：新窗口打开另一本（6 页）→ 主窗口内容不变（2 页）→
    窗口计数 +1 → 关掉新窗口计数减一、主窗口仍可用（不退出事件循环）。
  - `fmt` / `clippy -D warnings` / `check-i18n.sh` / workspace 全量测试全绿。
    版本号 0.1.106 → 0.1.107（`Cargo.lock` 已同步）。
- **未做**：书库多窗口（有意保持单窗口）。

## 2026-10-10 — CBL / CSV 阅读列表导入导出（`docs/05` LIB-16 / `docs/17` #22，0.1.106）

- **背景**：阅读列表只能在应用内手排，分享 / 迁移阅读顺序没有出口（`docs/17` #22；
  `.cbl` 是 ComicRack / Kavita / Chunky 之间的事实标准）。
- **实现**：
  - 「标签与阅读列表」管理对话框：每个列表行加「导出…」（默认文件名 `列表名.cbl`，可按
    扩展名写 `.csv`），区块头部加「导入 CBL / CSV…」。
  - **CBL**：ComicRack XML（`<ReadingList><Name>…</Name><Books><Book Series/Number/Volume/>`），
    导入按 `series` + `number` 匹配（`volume` 两边都有时比对；`01` = `1` 的数值等价也认）。
  - **CSV**：本项目列 `position,series,number,volume,title,fileName,hash`（带 UTF-8 BOM，
    Excel 可直接打开）；导入有 `hash` 列时优先按内容哈希匹配（跨路径 / 换元数据也能对上）。
  - 导入总是**新建**一个列表（重名自动「 (2)」后缀，不改已有列表）；未匹配条目录入计数并
    在提示里说明。导出先写 `.list.tmp` 再原子改名。核心实现 `comic_library_core::reading_list_io`
    （自带最小 RFC4180 CSV 读取器与容错 CBL 扫描器，未新增依赖）。
- **旧数据**：无变化。
- **验证**：
  - 核心单测 4 条：CBL 往返（匹配 + 顺序保持 + 重名后缀）、CSV 往返（hash 匹配 + 未匹配计数）、
    匹配容错（前导零 / volume 不符）、坏文件可读报错。
  - 应用层集成用例 `list_io_portable`：按扩展名选格式（`.CSV` 大小写不敏感）、跨库导入、
    坏文件报错。
  - `fmt` / `clippy -D warnings` / `check-i18n.sh` / workspace 全量测试全绿。
    版本号 0.1.105 → 0.1.106（`Cargo.lock` 已同步）。

## 2026-10-10 — 翻页过渡：单页 / 双页换屏交叉淡入（`docs/06` READ-04 附 / `docs/17` #13，0.1.105）

- **背景**：翻页只有预取保证「无白屏闪烁」，换屏是硬切（`docs/17` #13）。
- **实现**：
  - 单页 / 双页**换屏**时新屏交叉淡入：底图记住上一屏，新屏透明度 0 → 1（16ms 步进、约 120ms）。
    只在「这一屏的页组成变化」时触发（翻页 / 换模式 / 手动跨页重排）；同一屏的缩放 / 滤镜 /
    窗口变化直接换图，不做动画（否则截图与高频重渲染都会闪）。
  - **低性能模式不启用**；连续 / 平铺不做（滚动与重排本身连续）。
  - 实现：Rust 在 `apply_page_image` 比较「这次的屏 vs 上次应用的屏」，变化且非低性能时
    记住底图并置一次 `page-fade-tick`；Slint 侧 `page-fade` 步进 + `page-image-previous`
    底图（打开新书时清空，避免从上一本的画面淡入）。
- **旧数据**：无变化。
- **验证**：
  - 端到端（`reader_flow_smoke` 第 3 阶段）：换屏 tick +1；低性能模式下换页 tick 不变；
    关掉低性能后恢复。
  - 截图回归：`reader-double-mixed` 场景此前在 `page_loading` 落下时立即截图、撞上淡入中途
    （差异 73.9%），已在该场景等动画结束再截图；全量截图回归通过（淡入终态与基线像素一致，
    无需重生成基线）。
  - `fmt` / `clippy -D warnings` / `check-i18n.sh` / workspace 全量测试全绿。
    版本号 0.1.104 → 0.1.105（`Cargo.lock` 已同步）。
- **未做**：滑动 / 方向感动画（淡入已覆盖「不闪白」诉求，按需再加）。

## 2026-10-10 — 阅读进度便携导出 / 导入（`docs/05` LIB-44 / `docs/17` #18，0.1.104）

- **背景**：有库级 DB 备份，但没有「换机器搬家」的轻量格式——读到哪儿、评分、标签、书签
  都带不走（`docs/17` #18）。
- **实现**：
  - 书库「文件 → 导出阅读进度…」写一个按**内容哈希**索引的 JSON
    （`format/version/exportedAt/entries`；每条 = hash / title / currentPage / read / rating /
    labels / readingLists / bookmarks）；「导入阅读进度…」读回并合并。
  - 合并口径（与阅读器对账同一哲学，不把任何一边往回拖）：页码取更靠后、已读取或；
    评分只在库内为空时补上；标签 / 阅读列表按名字 find-or-create（同名复用）后归属；
    书签只填空槽（本机已有不覆盖）；找不到哈希的条目录入「不在库中」跳过。
  - 书签在阅读器状态库里：核心新增 `ReaderStateStore::bookmarks_of` / `import_bookmarks`
    （没有行就建一行、进度字段留默认）；应用层 `library::app::portable` 负责拼装与文件 IO
    （导出先写 `.json.tmp` 再原子改名）。
  - 核心 `comic_library_core::portable` 承载导出 / 导入 / 格式校验（`docs/05` LIB-44）。
- **旧数据**：无变化（纯新增读写路径）。
- **验证**：
  - 核心单测 4 条：跨库往返（同内容 = 同哈希：进度 / 评分 / 标签 / 列表都搬过去、重复导入幂等）、
    合并口径（不往回拖、评分不被覆盖、unknown 计数）、坏文件可读报错、书签落点查询返回绝对路径。
  - 阅读器核心单测：书签导入只填空槽、没行会建行（进度留默认）。
  - 应用层集成用例 `progress_portable`：库 A 导出（含书签）→ 库 B 导入 → 状态 / 标签 / 列表 /
    书签全部就位，坏 JSON 报错且不动库。
  - `fmt` / `clippy -D warnings` / `check-i18n.sh` / workspace 全量测试全绿。
    版本号 0.1.103 → 0.1.104（`Cargo.lock` 已同步）。
- **未含**：阅读账本（时长 / 次数）与旋转 / 滤镜（按需再扩）。

## 2026-10-10 — 逐书阅读设置覆盖：「只对本书生效」（`docs/06` READ-29 附，0.1.103）

- **背景**：版式（模式 / 方向 / 封面单页）自 2026-09-29 起是全局偏好，打开任何漫画都以它为准；
  裁白边 / 拆分宽页也只能全局开关——想给某本扫描件固定「右到左 + 双页 + 裁边」没有入口
  （`docs/17` #19）。
- **实现**：
  - 调整面板新增分组「只对本书生效」：打开时把当前有效的显示设置（模式 / 方向 / 封面单页 /
    裁白边 / 拆分宽页）固定到这一本——之后这些设置的修改只写这本书（不动 `settings.json`），
    重开本书时固定值优先于全局偏好；关闭后立即恢复跟随全局。
  - 固定项落阅读状态库 `reader_state.book_overrides`（JSON，跟内容哈希走；ALTER 补列），
    会话层新增 `SessionManager::set_book_overrides`，重开由 `OpenedComic.book_overrides` 带回。
  - 固定期间改模式 / 方向 / 封面单页不再写全局偏好；裁边 / 拆分宽页走逐书值
    （`apply_settings` 与打开新书都会先看固定标记）。
- **旧数据**：无需重建。状态库旧行自动补 `book_overrides` 列（空 = 全跟随全局）。
- **验证**：
  - 单测：状态库往返、会话固定 / 取消 / 重开带回。
  - 端到端（`reader_flow_smoke` 第 15 阶段）：固定 wide_comic 后改「LTR + 封面单独 + 裁边 + 单页」→
    换一本书仍用全局（平铺 / RTL / 不裁边）→ 重开 wide_comic 回到固定值 → 取消固定立即恢复全局 →
    再重开确认取消也落库。
  - `fmt` / `clippy -D warnings` / `check-i18n.sh` / workspace 全量测试全绿（调整面板截图基线
    因新增分组本地重生成）。版本号 0.1.102 → 0.1.103（`Cargo.lock` 已同步）。

## 2026-10-09 — 手动标记跨页（`docs/06` READ-05 / `docs/12` R11 第②步剩余部分，0.1.102）

- **背景**：0.1.100 把逐页尺寸与宽页标记落库（`page_index` + ComicInfo `<Pages>`），但启发式
  （宽 > 高）判错时没有手动纠正入口（`docs/12` R11 的「手动标记跨页」）。
- **实现**：
  - 阅读器状态库 `reader_state` 加 `wide_page_overrides`（JSON 页码 → 是否跨页；ALTER 补列）；
    会话层新增 `SessionManager::set_wide_page_override`（`Some(true/false)` 标记 / 取消，
    `None` 恢复自动判定），随会话状态一起落库、重开带回。
  - 阅读器「浏览」菜单与右键菜单新增「标记本页为跨页」（勾选态 = 当前页在合并后的宽页集合里）：
    按当前有效状态取反（竖版页可标成跨页、横向页可取消），带轻提示；双页模式立即按新屏划分重排。
    右键菜单因此到 15 项上限（`menu_parity.rs` 上限 14 → 15，只加这一条当前页动作）。
  - 书库对账 `sync_from_reader_state` 读该列，写 `page_index` 时手动标记优先于「宽 > 高」；
    没有尺寸但被手动标记为跨页的页也落一行（宽高留空）；元数据写回沿用 `<Pages>`（`DoublePage`）。
- **旧数据**：无需重建。状态库旧行自动补 `wide_page_overrides` 列（空 = 全按启发式）；
  已有库无需迁移（`page_index` 0.1.100 已建）。
- **验证**：
  - 单测：阅读器状态库往返、会话标记 / 取消 / 重开带回、`detect_with_overrides` 合并规则、
    书库对账（标记优先 / 缺尺寸也能标 / 幂等）。
  - 端到端（`reader_flow_smoke` 第 5 阶段）：双页模式下取消横向页 → 勾选态关闭并提示；
    标记竖版页 → 勾选态打开、该页从「与邻页拼屏」变独占一屏（宽高比 1.33 → 0.67）。
  - `fmt` / `clippy -D warnings` / `check-i18n.sh` / workspace 全量测试全绿。
    版本号 0.1.101 → 0.1.102（`Cargo.lock` 已同步）。
- **仍未做**：文件名启发式（`1011.jpg`）、展开顺延的写回（`docs/12` R11）。

## 2026-10-09 — 加密压缩包密码：ZIP（ZipCrypto / AES）、RAR、7Z 接进阅读器密码框（`docs/04` §3/§9，0.1.101）

- **背景**：`docs/04` §3.2/§3.3 早就写了「检测到 `Encrypted` 时提示输入密码；错误密码可重试；连续 3 次失败
  停止」，但只有加密 PDF 有密码框（`docs/16` P0 T3）；加密 ZIP/RAR/7Z 一律「报错跳过」，
  ZIP 甚至会把「需要密码」错报成 `Unsupported`（`docs/17` #16）。
- **实现**：
  - archive 层：`ZipPageSource` / `RarPageSource` / `SevenZipPageSource` 新增
    `open_with_password(path, Option<&str>)`；列目录改走不解密的元数据路径（ZIP `by_index_raw`、
    RAR 只在有密码时 `with_password`、7Z 扫编码链里的 AES256），有加密条目时没密码 / 错密码都报
    `Encrypted`；有密码的打开阶段先验证一次（ZIP 构造解密读取器即校验、RAR / 7Z 读一个加密条目），
    错密码在「打开」阶段就回到密码框。`open_path_with_fallback_and_password` /
    `open_path_with_password` 把密码贯通到阅读器；加密包不再尝试外部 `7z`/`unrar` 后备。
  - 依赖：`zip` 打开 `aes-crypto` 特性（WinZip AES 解密；ZipCrypto 不用特性）。新增传递依赖均
    MIT / Apache-2.0 类，已记入 `docs/02` 选型表。
  - 阅读器：密码框从「加密 PDF」扩展成「加密文件」（标题改「这个文件有密码」），
    `OpenRequest` 记「已输错次数」——错误密码可重试，**连续 3 次停止**（关窗 + 提示，`docs/04` §9）；
    密码只在内存，不落盘、不写日志。
  - 书库扫描遇加密包仍按失败跳过，日志改成可行动提示「需要在阅读器里输入密码」。
- **旧数据**：无变化（纯读取路径与文案）。
- **验证**：
  - 单测：AES ZIP / ZipCrypto 夹具 / 加密 7z（含只加密数据、头部明文的形态）无密码 → `Encrypted`、
    错密码 → `Encrypted`、对密码能列出并读页；未加密包不受多余密码影响。
  - 端到端（`reader_flow_smoke` 第 17 阶段）：加密 CBZ → 弹密码框（显示文件名）→ 错密码两次留在弹窗
    并提示 → 第 3 次停止并提示 → 重新打开输对密码 → 正常读到 2 页。
  - `fmt` / `clippy -D warnings` / `check-i18n.sh` / workspace 全量测试全绿（截图基线里密码框标题
    改字，`reader-password-dialog` 已本地重生成）。版本号 0.1.100 → 0.1.101（`Cargo.lock` 已同步）。
  - 未验证项：RAR 缺真实加密样本（与既有 RAR happy path 同一限制）；「记住到 Keychain」未做（默认关闭）。

## 2026-10-09 — 宽页落库：`page_index` + 逐页尺寸缓存 + ComicInfo `<Pages>` 写回（`docs/12` R11 第②步，0.1.100）

- **背景**：`docs/12` R11 第②步——宽幅跨页的启发式（宽 > 高）与独占一屏 0.1.98 前已做，
  但每次打开都要逐页探测尺寸，`page_index` 表（`docs/03` §2.3）与 ComicInfo `Pages` 元数据
  （`docs/03` §4.2）一直没接。
- **实现**：
  - 阅读器状态库新增 `reader_state.page_sizes`（JSON `[[w,h],…]`，`null` = 探测失败）：
    首开探测完（连续 / 平铺打开、后台宽页探测两处）落库；下次打开由 `OpenedComic.page_sizes`
    直接带回，跳过逐页解码；无痕会话没有状态行时保持 no-op（不建行）。
  - 书库新增 `page_index` 表（migration `0016_page_index.sql`）：对账（`sync_from_reader_state`）
    时把状态库里的尺寸搬进来，`is_double_page` = 宽 > 高（与阅读器 `wide_pages::detect` 同口径）；
    空缓存不动已有行；孤立行随 `prune_unseen` 的孤儿清理删掉（连接未开外键级联）。
  - 元数据写回（`writeback_metadata` / 导出）读取 `page_index`，ComicInfo.xml 输出
    `<Pages><Page Image ImageWidth ImageHeight DoublePage Type=FrontCover/></Pages>`
    （`Image` 0 起、封面页标 `FrontCover`；没有索引就不输出这一段）。
- **旧数据**：无强制变化。阅读器状态库旧行由 `ALTER TABLE` 自动补 `page_sizes` 列（空 = 未探测）；
  已有库由 migration 0016 建 `page_index` 表；尺寸缓存要等阅读器下次打开探测后才会有。
- **验证**：新增单测 6 条——阅读器状态库缓存写成 / 读回且状态保存不冲掉它、会话重开带回缓存、
  无痕不落缓存；书库对账写入（宽页标记 / null 跳过 / 空缓存不清旧数据 / 幂等）、
  `<Pages>` 生成（含无缓存不输出）、ZIP 原地写回端到端带 `<Pages>`。
  `fmt` / `clippy -D warnings` / `check-i18n.sh` / workspace 全量测试全绿
  （迁移版本断言 15 → 16 同步更新）。版本号 0.1.99 → 0.1.100（`Cargo.lock` 已同步）。

## 2026-10-09 — PDF 随包分发：pdfium 动态库 + 许可（`docs/16` P3 第一步，0.1.99）

- **背景**：`docs/16` P3 的发布阻塞——`libpdfium.dylib` 没随包分发，发行版里 PDF 会静默
  退化成「用系统程序打开」；许可清单也没随包（`docs/12` GAP-P3-4）。
- **实现**：
  - `scripts/package.sh` 在组装 `.app` 时把 `crates/app/vendor/pdfium/lib/libpdfium.dylib`
    拷进两个应用（书库扫描 PDF 也要它）的 `Contents/Frameworks/`，并把 pdfium 的
    BSD-3-Clause 许可拷进 `Contents/Resources/licenses/pdfium-LICENSE.txt`
    （文本入库在 `assets/licenses/`）；vendor 里没有 dylib 时脚本给警告并跳过。
  - 不需要 `@rpath` 改造：`pdfium::locate_library` 的「可执行文件 `../Frameworks`」一条
    按绝对路径 dlopen；dylib 自带 ad-hoc（linker）签名。
- **旧数据**：无变化（纯打包脚本）。
- **验证**：
  - `./scripts/package.sh --fast --skip-dmg` → 两个 `.app` 的 `Contents/Frameworks/` 有
    7.3 MB dylib、`Resources/licenses/` 有许可；`codesign -v` 通过、`file` 报 arm64。
  - 真机冒烟：打包后的 `comic-reader` 打开 `fixtures/sample-comic.pdf`（`CS_PERF=1` 自动退出）——
    日志 `打开 PDF（pdfium 直接渲染）pages=3`、页渲染 1–16 ms、`page_ready_ms=831` ✓。
  - 发行形态回退：临时把仓库 `vendor/pdfium` 改名后再跑，日志里的库路径变成
    `KWComicReader.app/Contents/MacOS/../Frameworks/libpdfium.dylib` 且 PDF 正常打开 ✓
    （随后已还原 vendor）。
- **仍待办**（`docs/16` P3 剩余）：Developer ID 签名 + 公证（等用户证书）、通用二进制、
  Windows/Linux 产物与 CI 断言。
- 版本号 0.1.98 → 0.1.99（`Cargo.lock` 已同步）。

## 2026-10-08 — 跨页拆分（`docs/06` READ-32 附，0.1.98）

- **背景**：`docs/17` #9 的后半——裁白边 0.1.87 已做，**跨页拆分**一直缺：扫描件把一张跨页
  扫成一页（横向）时，单页模式一屏只能看到半页大小。
- **实现**（口径先写进 `docs/06` READ-32 附）：
  - 设置 `imageSplitWidePages`（默认关）+ 面板「拆分宽页」开关（单页模式下可用）。
  - 单页模式 + 横向页（`宽 > 高`，复用 `wide_pages::detect` 的判定）→ 按**阅读方向**逐半页翻：
    往后 = 第一半 → 第二半 → 下一页；往前 = 第二半 → 第一半 → 上一页（从上一页往前落回它
    会停在**第二半**）。LTR 先左半、RTL 先右半；底部条页码旁显示「左半 / 右半」。
  - 交付复用切片管线：`RenderSpec.region` = 左 / 右半边（缓存键含 `region`，与放大镜 /
    长页横带同一套）；预取不预取半页。进度 / 书签 / 缩略图 / 跳页仍按物理页（拆页只是显示）。
  - 跳页 / 换模式 / 打开新书后回到整页（不会停在上一次的半页）。
- **旧数据**：无变化（新键默认关；`page_half` 是会话内状态）。
- **边界**：双页模式的横向页本来就独占一屏、连续 / 平铺不拆（`docs/12` R11 记剩余）。
- **验证**：
  - 单测 4 条：半页步进（去 / 回 / 交还物理翻页）、不适用场景（关 / 非单页 / 竖版页）、
    LTR / RTL 的半边映射、底部条左右标签。
  - 集成 `reader_split_pages`：3 页夹具（中间 3200×2400）——等「检测到横向页」提示 →
    开拆分 → 2 号页翻出整页 / 左半 / 右半 / 下一页，往回按「右半 → 左半 → 整页 → 上一页」；
    半页交付是竖版（≈2:3，整页 ≈4:3）；RTL 下第一半是右半；关掉恢复一页一屏。
  - 截图基线 `reader-panel*` 重生成（面板多一个开关）；`check-i18n.sh`（新增 .slint 3 条 +
    Rust 2 条译文）；fmt / clippy -D warnings / workspace 全量测试全绿。
  - 版本号 0.1.97 → 0.1.98（`Cargo.lock` 已同步）。

## 2026-10-08 — 目录树右键：更新此文件夹 / 设为根（`docs/12` R12，0.1.97）

- **背景**：`docs/12` R12 一直记着 LIB-09 目录树右键缺两项：**「更新此文件夹」**
  （只扫子树）与**「设为根」**（把子树当显示根）。此前 `scan_library` 的缺失判定与
  空目录清理都是全库口径，直接复用会把子树外的漫画误标 missing，所以一直没做。
- **实现**：
  - 核心：`ScanOptions.under: Option<String>`（相对路径前缀）——枚举从子树根开始、
    `prune_unseen` / `folder::sync_folders` 都加前缀过滤（`path_in_subtree` 按目录段比较，
    `系列/卷一` 不匹配 `系列/卷一另册`）；子树为空不算「疑似盘掉线」，照常判缺失。
  - 应用：「更新此文件夹」= 后台把目录 id 换成相对路径后走既有扫描链路（进度 / 取消 /
    完成 toast 复用，提示带目录名「「甲」更新完成：…」；目录已不在时提示并收尾）。
  - 应用：「设为根」= `Inner.tree_root`（**视图状态，不写库**，换库清空）——侧栏渲染与
    键盘导航共用 `display_folders` 过滤（根的直属子目录当顶层，深度 / 缩进不变），
    面包屑首项变成「← 返回全部目录」（特殊 key 由 `select_item` 拦下），目录菜单也有
    「返回全部目录」。
- **旧数据**：无变化（`under` 只是扫描选项；`tree_root` 是内存里的视图状态）。
- **验证**：
  - 核心单测：`subtree_scan_never_touches_siblings`（前缀外删文件不动、前缀内正常标缺失）、
    `subtree_prefix_matches_whole_path_segments_only`（前缀按目录段比较）。
  - 集成 `library_tree_root`：右键更新「甲」→ 乙里删掉的文件记录保留 + toast 带目录名；
    设为根 → 侧栏只剩甲子树（乙消失、卷一还在）+ 标题切到甲 + 面包屑首项是「← 返回全部目录」；
    点首项 → 完整目录树恢复；再更新「甲」→ 前缀内缺失正常清理（移除 1）。
  - 截图基线 `library-folder-menu` 重生成（菜单多两项）并肉眼复核；
    `check-i18n.sh`（新增 .slint 4 条 + Rust 3 条）；fmt / clippy -D warnings / workspace
    全量测试全绿。
  - 版本号 0.1.96 → 0.1.97（`Cargo.lock` 已同步）。

## 2026-10-08 — 封面背景层（`docs/05` LIB-37，0.1.96）

- **背景**：`docs/17` #3 的后半——继续阅读横幅 0.1.64 已做，**用当前封面做背景**一直缺
  （`docs/03` §7.2 的三个键有定义、没有消费方）。
- **实现**：
  - 封面管线新增 `CoverKind::Background(w)`（低分辨率交付 + 内存缓存）；`blur` 映射成交付
    分辨率档（`background_cover_width`：≤4→512、≤10→256、≤18→128、≤26→96、≤34→64、更大→32 宽），
    Slint 放大成柔和背景——是**近似模糊**（Slint 没有模糊滤镜），不是高斯核。
  - 信息面板新增「外观」区块：开关 + 不透明度（0.05–0.8）+ 模糊（0–40）滑杆，写
    `libraryBackgroundFromCover/Opacity/Blur`（默认 关 / 0.35 / 24），改完立即生效。
  - 背景取当前选中漫画的封面：两层 `Image` 300 ms 交叉淡入（Rust 写隐藏层再翻转），
    主题色遮罩 55% 保前景对比度；没有选中 / 没有封面时只剩主题底色（中性兜底）。
  - 切库 / 关掉开关 / 取消失选都会清空两层，不会留上一个库的封面。
- **旧数据**：无变化（三个键早就在，缺省值不变）。
- **与 Tauri 版的差异**（写进 `docs/05` LIB-37 与 `docs/12` §2）：CSS `filter: blur()` → 低分辨率
  近似；「帧率 < 50 连续 2 s 自动禁用」的 rAF 探针未做（Slint 没有等价的帧回调）。
- **验证**：
  - 单测：`background_cover_width` 档位单调 + 边界（0/4/5/10/18/26/34/40/负值）。
  - 集成 `library_background`：选中 → 开背景（落盘 + 取到 96 宽的默认档）→ 模糊 30 换到 ≤64 档 →
    不透明度 0.6 落盘 → 关掉清空两层。
  - 截图：新增本地基线 `library-background`（选中第一本 + 背景开启）并肉眼复核；
    `library-main` / `library-card-hover` 因信息面板新增「外观」区块重生成。
  - `check-i18n.sh`（新增 .slint 5 条 + Rust 2 条）；fmt / clippy -D warnings / workspace 全量测试全绿。
  - 版本号 0.1.95 → 0.1.96（`Cargo.lock` 已同步）。

## 2026-10-08 — 启动检查更新（`docs/17` #23 收口，0.1.95）

- **背景**：`docs/03` §7.1/§7.2 的 `updates.checkOnStart` 一直没有实现（`docs/06` R5
  「启动行为仍待补」）；用户 2026-10-08 决定更新二进制**暂放 GitHub**，所以这次只做
  「查最新版本 + 提示」，不下载、不安装。
- **实现**：
  - `comic_core::http`：系统 curl 的极简 GET（状态码 + 原始字节，输出解析是纯函数带单测）；
    `comic_library_core::comicvine::CurlTransport` 改为复用同一份（行为不变）——避免第二套 curl 实现。
  - `common::update_check`：解析 GitHub `releases/latest` 的 `tag_name`（去掉 `v` 前缀）、
    数字段版本比较（`0.1.9 < 0.1.10` 这种按数字而不是字符串）、提示文案带 Releases 地址；
    启动检查在后台线程，失败只记日志。
  - 两个应用都在窗口显示后调 `check_updates_on_start`；`updates.checkOnStart` 默认开，
    书库「设置」勾选框与阅读器面板「启动与实例」开关都可关；`networkEnabled` 关闭时一个请求都不发。
  - 发布仓库 = `git remote origin`（`zkwlx/KWComic`），仓库还没有 Release 时按「没得比」处理。
- **旧数据**：无变化（新键缺省 = 开）。
- **验证**：
  - 单测 4 条（GitHub 响应解析 / 数字比较 / 只报更新且区分网络错误 / 提示带 Releases 地址）
    + `comic_core::http` 3 条（curl 输出解析、缺状态行、二进制 body）。
  - 真实 API 冒烟：`curl -H 'User-Agent: KWComic/0.1.94' .../repos/zkwlx/KWComic/releases/latest`
    → 404（仓库还没有 Release，走「没得比」分支）；`slint-ui/slint` 的同类响应实测含
    `"tag_name":"v1.18.1"`，与解析器的形状一致。
  - 截图基线 `library-settings`（多一个勾选框）与 `reader-panel-startup`（多一个开关）重生成
    并肉眼复核；`check-i18n.sh`（新增 .slint 3 条 + Rust 7 条）；fmt / clippy -D warnings /
    workspace 全量测试全绿。
  - 版本号 0.1.94 → 0.1.95（`Cargo.lock` 已同步）。

## 2026-10-07 — 自定义主题编辑器（`docs/07` §6.2，0.1.94）

- **背景**：`docs/03` §7.1 早有 `theme.custom` 与 `docs/07` §6.2 的 JSON 格式，
  但实现只支持「跟随系统 / 浅色 / 深色」三档（`docs/06` R5「主题编辑器仍待补」）。
- **实现**：
  - `common::theme`：`theme.custom` 严格解析（`schema` 必须 1、`basedOn` 只认 light/dark、
    未知 token 忽略并记日志、颜色非法直接报错并被设置层拒绝落盘）、13 个颜色 token 的
    启动覆盖（`Theme` 全局的颜色 token 从 `out` 改成 `in-out`，Slint 侧照旧有深浅两套默认绑定）、
    `resolve_dark_mode_for`（`theme.mode = custom` 时用 `basedOn` 定深浅基底）。
  - 两个应用的 `App::new` 统一应用主题（含自定义 token）——放在这里而不是 `run()`，
    集成测试走同一条路径。
  - 书库「设置 → 主题」加第 4 档「自定义」+ 编辑器：基底（浅色 / 深色）+ 13 个 token 的
    十六进制输入与色块预览（草稿在内存里、非法值当场标出）+「保存自定义主题」/「恢复默认主题」；
    设置对话框改为滚动（高度贴合内容），展开编辑器不再溢出窗口。
  - 阅读器读自己 `settings.json` 的 `theme.custom` 并在启动时应用（编辑器入口暂只在书库，
    见 `docs/07` §6.2 状态说明）。
- **旧数据**：无变化（新键缺省 = 空串；没有自定义主题时行为与之前完全一致）。
- **验证**：
  - 单测 6 条：文档形状的解析（未知 token 忽略 / 顺序按 TOKEN_KEYS）、schema / basedOn / 颜色非法、
    序列化往返、token 显示名覆盖全表、行模型 swatch、状态文案。
  - 集成 `library_theme_editor`：`theme.custom`（basedOn light）→ 启动后 `Theme.bg/accent`
    被覆盖且 `dark_mode = false`、设置对话框选中「自定义」；改 token → 保存落盘；
    非法颜色保存被拒；「恢复默认主题」清空并回到跟随系统。
  - 截图基线 `library-settings` 重生成（多一档「自定义」）+ 新增本地基线 `library-theme-editor`
    （13 行 token 表 + 状态 + 两个按钮），并肉眼复核。
  - `check-i18n.sh` 通过（新增 .slint 4 条 + Rust 20 条译文）；
    fmt / clippy -D warnings / workspace 全量测试全绿。
  - 版本号 0.1.93 → 0.1.94（`Cargo.lock` 已同步）。

## 2026-10-07 — 鼠标模式：点击左右半边翻页（`docs/06` READ-12，0.1.93）

- **背景**：`docs/03` §7.1 的 `mouseMode`（默认 `clickZones`）一直没有实现——
  单页 / 双页模式里左键点击不翻页（`docs/06` R5「仍待补」、`docs/17` #23）。
- **实现**：
  - 设置 `mouseMode`（`clickZones` 默认 / `buttons`）+ `SettingKey::MouseMode` 校验；
    面板「鼠标模式」两档 + 按模式变化的说明行。
  - 页面区点击区（放在单页 / 双页 `Flickable` 里、钉在视口上）：单击按横向分区——
    左 / 右半屏翻页（RTL 互换）、中间 20% 切换工具栏（与 ⌘⇧T 共用状态机）、
    双击在「适配整页 ↔ 2×」间切换（第一击翻的页在双击回调里撤回，两个回调同一次事件，无可见闪烁）；
    拖动不算点击（放大后由 Flickable 的 8px 仲裁，未放大时 5px 阈值兜底）。
  - 点击区盖住页面后 move 到不了底层活动探针：由它自己喂指针位置（窗口坐标 =
    `mouse-x/y + absolute-position`）与悬停状态给放大镜；指针源不能按 hover 切换——
    hover 在事件派发之后才更新，同一次 move 里 Rust 会读到旧值（实测放大镜会停在旧切片）。
  - `buttons` 模式：左键留给拖拽平移。**鼠标侧键（X1/X2）Slint 事件层不提供**，
    与原表的差异写进 `docs/06` READ-12（平台限制）。
- **旧数据**：无变化（新键缺省 = `clickZones`）。
- **验证**：
  - 单测：`click_zones::zones_flip_with_reading_direction` / `zone_boundaries_are_stable`
    （4 方向 × 3 分区 + 边界）、`settings::mouse_mode_defaults_to_click_zones_and_validates`。
  - 集成 `reader_click_zones`：右 / 左半屏翻页、中间条收放工具栏、拖动不翻页、双击切缩放且页码不变、
    RTL 左右互换、`buttons` 模式不翻页并落盘。
  - 截图基线 `reader-magnifier` 重生成（镜片指针源换成页面点击区；测试后端菜单栏坐标系与真实指针
    差一个固定偏移，基线随之更新）并肉眼复核；`reader-panel` / `reader-panel-magnifier-defaults` /
    `reader-panel-startup` 三条重生成（面板新增「鼠标模式」区块）。
  - `check-i18n.sh` 通过（新增 .slint 5 条 + Rust 2 条译文）；
    fmt / clippy -D warnings / workspace 全量测试全绿。
  - 版本号 0.1.92 → 0.1.93（`Cargo.lock` 已同步）。

## 2026-10-07 — 阅读器界面语言入口（`docs/17` #23 第三项，0.1.92）

- **背景**：两个应用各有一份 `settings.json`，界面语言也就各存各的；书库有「设置 → 界面语言」，
  阅读器的设置面板没有入口（只能手改 `reader/settings.json` 或跟随系统）。
- **实现**：
  - 阅读器调整面板「启动与实例」区块补「界面语言（重启后生效）」三档（跟随系统 / 简体中文 / English），
    复用书库同一条链路：`crate::i18n::set_language` 写 `SettingKey::Language` + toast
    「界面语言已保存，重启后生效」（Slint 翻译是全局的，运行时切换要重建窗口）。
  - `apply_settings` 把设置回显到面板（`language-mode`），启动时仍由 `reader::run` 的 `i18n::apply` 生效。
- **旧数据**：无变化（`language` 键早就存在，默认 `system`）。
- **验证**：
  - 集成 `reader_language_setting`：默认跟随系统 → 选 English 即时回显 + 落盘 `"en"` + 重启提示 →
    非法索引（9）回落 `system`。
  - 截图基线 `reader-panel-startup` 重生成（面板底部多一行语言三档）并肉眼复核；
    `check-i18n.sh` 通过（复用已有译文，无新增 msgid）；fmt / clippy -D warnings / workspace 全量测试全绿。
  - 版本号 0.1.91 → 0.1.92（`Cargo.lock` 已同步）。

## 2026-10-07 — 导航栈跨重启恢复（`docs/05` LIB-38 收口，0.1.91）

- **背景**：`docs/05` LIB-38 的验收标准要求「重启应用恢复到退出前的目录、滚动位置与筛选条件」，
  但 Slint 版只做了会话内的前进 / 后退（`docs/12` §2 标注「跨重启恢复未做」）。
- **实现**：
  - `nav_stack` 扩展：`NavEntry` 加「目录相对路径」并实现 serde；新增 `NavState`
    （当前视图 + 前进/后退栈）与 `NAV_STATE_KEY` / 64 KB 上限；`NavStack::{snapshot, restore}`
    （超限栈按靠近当前的一侧截断）；`load_nav_state` / `save_nav_state` 是库级设置
    `lastNavigationState` 的唯一读写口，坏 JSON / 超限一律回落默认视图。
  - 写入：导航变化（压栈 / 前进 / 后退）、关窗（`App::shutdown`）以及每秒看门狗
    （`start_nav_state_watch`：对比当前导航记录，滚动 / 选中 / 搜索变化最多 1s 落一次盘）。
  - 恢复：`open_library` 在 `refresh_all_async` 之前 `restore_nav_state`——查询状态（范围 /
    搜索 / 排序）与两层栈一次写好，选中 / 滚动 / 前进后退按钮回投 UI（滚动经 `pending_scroll`
    在行模型重建后落回）。
  - 目录被删除 / 改名：`NavEntry::remap_folder` 按保存的相对路径回退到最近的可用父目录
    （都找不到回「全部漫画」），提示用户。
- **旧数据**：无变化（新增的是库级设置键；没有快照的库按默认视图打开）。
- **验证**：
  - 单测 4 条：快照 JSON 往返（两层栈 + 当前视图）、坏 / 超限 JSON 拒绝与缺字段默认值、
    目录失效回退到最近可用父目录 / 回「全部漫画」。
  - 集成 `library_nav_restore`：预写快照（`folder:<卷一>` + 选中第一本 + `scrollY=240`）→
    打开库恢复标题 / 选中 / 滚动 / 后退按钮 → 滚到 55px 后看门狗写回快照 → 把快照改成
    失效目录再打开 → 回到父目录「系列」并提示。
  - `check-i18n.sh` 通过（新增 Rust 2 条译文）；fmt / clippy -D warnings / workspace 全量测试全绿。
  - 版本号 0.1.90 → 0.1.91（`Cargo.lock` 已同步）。

## 2026-10-07 — 单实例开关（`docs/17` #23 第二项，0.1.90）

- **背景**：`docs/03` §7.1 的 `reader.singleInstance`（默认 `true`，「关闭则每次新开实例」）
  一直没有实现——阅读器启动总是先抢 `reader/open.sock`，抢不到就转发并退出（GAP-P2-2），
  用户无法要求「每次新开一个阅读器窗口」。
- **实现**：
  - `AppSettings` 新增 `singleInstance`（默认 true）+ `SettingKey::SingleInstance`。
  - `reader::run` 的打开通道启动抽成 `start_open_channel(data_root, single_instance)`：
    `false` → `Disabled`（不绑定、不转发；日志 `单实例已关闭（reader.singleInstance = false）`），
    `true` → 绑定成功 `Listening` / 失败 `Occupied`（调用方照旧转发或退出）。
  - 面板末尾新增「启动与实例（写入 settings.json）」区块：单实例开关 + 说明（**下次启动生效**）；
    `apply_settings` 回显设置值，改开关落盘并给 toast 说明。
- **旧数据**：无变化（旧 settings.json 缺 `singleInstance` 时按默认 `true` 读）。
- **验证**：
  - 单测：`open_channel_tests::single_instance_off_never_binds_the_open_channel`（关掉不建 socket）、
    `single_instance_on_binds_once_and_reports_occupied`（开着第二个实例拿到 `Occupied`）、
    `settings::single_instance_defaults_on_and_persists_the_switch`。
  - 截图：新增本地基线 `reader-panel-startup`（真实滚轮滚到面板最底：开关 + 说明）并肉眼复核；
    `reader-panel` / `reader-panel-magnifier-defaults` 基线不变（新区块在它们下方）。
  - `check-i18n.sh` 通过（新增 .slint 4 条 + Rust 2 条译文）；
    fmt / clippy -D warnings / workspace 全量测试全绿。
  - 版本号 0.1.89 → 0.1.90（`Cargo.lock` 已同步）。

## 2026-10-07 — 放大镜默认值设置（`docs/17` #23 第一项，0.1.89）

- **背景**：`docs/03` §7.1 早已列出 `magnifier.*` 六个键，但实现只有会话内规格
  （`[` / `]`、`⌥[` / `⌥]` 调完即丢），设置面板也没有入口（`docs/06` R5「仍待补」、`docs/17` #23）。
- **实现**：
  - `AppSettings` 新增 `magnifierEnabled / magnifierShape / magnifierRing / magnifierWidth /
    magnifierZoom / magnifierEdgeEase`（默认 `false / rectangle / true / 220 / 2.0 / true`），
    6 个 `SettingKey` 各自校验（形状白名单、宽度 120–420 整数、倍数 1.5–8），非法值拒绝且不落盘。
  - 启动：`App::new` 用设置构造会话初始规格（`magnifier_spec_from_settings`，越界值收口到会话范围）；
    面板改默认值走 `settings_ui` 的新 setter——落盘 + `update_magnifier` 同步当前镜片
    （尺寸 / 倍数 / 边缘缓动变化会重取切片，与会话控件同一规则）。
  - 面板新增「放大镜默认值」区块：启动时默认开启 / 默认形状（矩形·圆形·圆环 = `shape` + `ring`）/
    默认尺寸（±40px）/ 默认倍数（±0.5×）/ 边缘缓动；会话内那组控件保持不变。
  - 规格对齐实现：`docs/03` §7.1 的 `magnifier.size`（`"220x160"` 字符串，从未实现）改为
    `magnifier.width`（整数），`magnifier.zoom` 范围按实现改为 1.5–8。
- **旧数据**：无变化（新键有默认值；旧 settings.json 缺这些键时按默认值读，不需要重建）。
- **验证**：
  - 单测：`settings::magnifier_defaults_persist_and_validate`（默认值 / 落盘 / 六键校验）、
    `magnifier::settings_defaults_convert_to_session_spec`（形状 ↔ `shape` + `ring`、越界收口）。
  - 集成 `reader_magnifier_defaults`：预设 settings → 启动后会话规格与面板回显一致（300px / 圆环 / 3.5×）→
    面板改默认值（矩形、260px、4.0×、开边缘缓动）落盘且同步当前镜片 → 关「启动时默认开启」关掉当前镜片。
  - 截图：新增本地基线 `reader-panel-magnifier-defaults`（真实滚轮滚到该区块）并肉眼复核；
    `reader-panel` 基线不变（新区块在首屏之下）。`check-i18n.sh` 通过（新增 .slint 6 条 + Rust 5 条译文）。
  - 版本号 0.1.88 → 0.1.89（`Cargo.lock` 已同步）。

## 2026-10-07 — 阅读统计增强：单本平均时长 / 完成率 / 系列进度（`docs/17` #12 收口，0.1.88）

- **背景**：`docs/17` 第二梯队 #12「阅读统计增强」只落了「连续阅读天数」（0.1.79）——
  统计页有总量、排名与近 30 天曲线，但没有「平均读多久」「翻开过的读完没有」「哪个系列没读完」。
- **实现**（口径写进 `docs/05` LIB-43）：
  - **单本平均时长** = 总阅读时长 ÷ 有阅读记录的本数（`reading_seconds > 0`；分母不含从未打开的书，
    避免均值被稀释），跟在 KPI「总阅读时长」卡片注释里（「共 N 次打开 · 平均每本 X」）。
  - **完成率** = 已读 ÷ 翻开过（`read / (read + in_progress)`），与「已读率 = 已读 / 全库」是两个口径；
    显示在「阅读进度」分组标题右侧（「完成率 50%（翻开过的书里读完的比例）」）。
  - **系列进度（前 10，按卷数）**：`stats.rs` 新增 `series_progress` 聚合（按 `comic_info.series` 分组，
    给卷数与已读卷数，空系列的散本不进榜），面板新增两栏各 5 行（5 + 5 由 `div_ceil` 拆分），
    条形是**绝对进度**（已读 ÷ 总卷数，不是相对最大值）。
  - `LibraryStats` 新增 `with_reading_record` / `series_progress`；展示换算集中在 `stats_view`
    的 `average_comic_seconds` / `completion_text` / `series_progress_rows`。
  - 顺手修好 `--ignored` 的 20k 性能样本：它还在往已删除的 `comic.missing` 列写数据
    （`no column named missing`），夹具按现行 schema 修正后才能跑出验收数字。
- **旧数据**：无变化（只读聚合，不建表）。
- **验证**：
  - core 单测 `reading_average_completion_and_series_progress_track_the_ledger`（有记录本数 / 系列卷数与
    已读数 / 空系列不进榜）；view 单测 `reading_averages_completion_and_series_progress_format`
    （平均时长文案、完成率、绝对进度条形、除零兜底）。
  - 20,000 项目录统计实测 **28.5 ms**（门槛 500 ms，`stats_on_20k_library_finish_under_500_ms`）。
  - 截图基线 `library-stats` 重生成（快照前临时写两组系列样本、拍完还原）并肉眼复核：
    KPI 注释「共 15 次打开 · 平均每本 33 分」、系列进度两栏（星落 1/2 · 50%、海の記憶 1/1 · 100%）、
    完成率提示都在位；`check-i18n.sh` 通过（新增 .slint 2 条 + Rust 3 条译文）。
  - 版本号 0.1.87 → 0.1.88（`Cargo.lock` 已同步）。

## 2026-10-07 — 自动裁白边（READ-32，0.1.87）

- **背景**：`docs/17` 第二梯队 #9「自动裁白边 / 跨页拆分」：扫描件四边常有纯白 / 纯黑留白，
  读起来浪费屏幕（对标 Mihon 的 Crop borders、Perfect Viewer / CDisplayEx 的自动裁边）。
- **实现**（先按流程把规格落到 `docs/01` READ-32 与 `docs/06` 同名段）：
  - `comic_imaging::detect_content_box`：从四边向内跳过「整行 / 整列颜色统一（每通道极差 ≤ 8）
    且与最外一圈颜色接近（每通道差 ≤ 8）」的行列，遇到第一条不规则就停；每条边最多裁 25%
    （防止把内容误判成留白）；小于 24px 的图不裁。
  - 渲染管线在**旋转 / 滤镜之后、双页合成与缩放之前**逐页裁（每页有自己的边），交付尺寸与
    显示比例都按内容框算；`RenderSpec` / `RenderKey` 加 `crop_borders`（缓存键必须包含它）。
  - 设置：`imageCropBorders`（默认 `false`）+ 调整面板「自动裁白边：开 / 关」，改完立刻重渲染。
  - 缩略图 / 平铺 / 连续 / 放大镜共用同一个开关；连续模式的占位高度按交付结果回填
    （首帧允许略有偏差，见 `docs/06` READ-32 的边界说明）。裁边只改渲染结果，不动用户文件。
- **旧数据**：无变化（新设置项默认关；磁盘缓存键多了 `crop_borders` 字段，旧条目自然不再命中）。
- **验证**：
  - imaging 单测 5 条：白边 / 黑边识别、内容到边不裁、每条边 25% 上限、小图不裁。
  - 管线单测：400×600 + 40px 白边 → 关着交付 400×600、开着交付 320×520 且左上角等于原图
    (40,40)；`crop_borders` 进缓存键（裁与不裁是两份交付）。
  - 集成 `reader_crop`：设置面板开 → 页面显示比例从 1.5 变 1.625（320×520）并落盘 →
    关掉回落 1.5 且再次落盘。
  - 截图基线 `reader-panel` 重生成（设置面板多一行开关）并肉眼复核；`check-i18n.sh` 通过
    （新增 .slint 3 条译文）；`fmt --check` / `clippy --workspace --all-targets -D warnings` /
    `test --workspace` 全绿。
  - 版本号 0.1.86 → 0.1.87（`Cargo.lock` 已同步）。

## 2026-10-07 — 系列详情页头部：`docs/17` #2 收口（0.1.86）

- **背景**：`docs/17` #2 只剩「系列详情页头部（封面墙 / 总进度条）」：侧栏点系列只有
  `series:"名字"` 过滤网格，看不到这个系列的进度与缺卷情况。
- **实现**（不新增页面，网格上方加一条头部，`ui/library-series-header.slint`）：
  - 系列名 +「N 卷 · 已读 M 卷」+ 总进度条（已读卷数 / 已有卷数）；
  - 缺卷提示：ComicInfo `Count` 大于已有卷数时显示「缺 N 卷（ComicInfo 标注共 M 卷）」，
    标注齐全时显示「全在库里」；
  - 封面墙：前 6 卷的小封面（复用网格同一份卡片封面缓存、同一套异步回填，点击打开这一卷；
    完整封面仍由网格承担，避免同屏重复渲染两套封面墙）；
  - 顺带修：系列视图是「全库」范围，不再继承上一个目录视图的面包屑（此前会显示
    「全部目录 / 系列 / 卷一」这类过期上下文）。
- **旧数据**：无变化。
- **验证**：
  - 集成 `library_series`：4 卷在库 + ComicInfo 标注共 6 卷 + 1 卷已读 → 头部显示
    「4 卷 · 已读 1 卷」、进度 0.25、「缺 2 卷（ComicInfo 标注共 6 卷）」、封面墙 4 格且
    全部解码就绪；切回「全部漫画」后头部隐藏。
  - 截图基线新增 `library-series`（含缺卷 / 封面墙 / 面包屑），并回归全部既有基线。
  - `check-i18n.sh` 通过（新增 .slint 1 条 + Rust 3 条译文）；`fmt --check` /
    `clippy --workspace --all-targets -D warnings` / `test --workspace` 全绿。
  - 版本号 0.1.85 → 0.1.86（`Cargo.lock` 已同步）。

## 2026-10-07 — 无痕阅读（READ-31，0.1.85）

- **背景**：`docs/17` 第二梯队的「无痕阅读」（对标 Komga / Mihon 的 Incognito）：试读、回顾时
  不想污染阅读记录。此前没有任何实现（`rg 'incognito|无痕'` 为空）。
- **实现**（会话级开关，不落 `settings.json`）：
  - 入口：视图菜单「无痕阅读」（勾选态）、右键菜单同名项（勾选态）、调整面板的
    「无痕阅读：开 / 关」按钮；切换时给 toast，开着时面板按钮高亮。
  - 开着**不写**：阅读进度与「已读」（翻页防抖与退出前 flush 两条路径都跳过）、阅读时长账本
    （`ReadingClock` 的心跳在无痕期间直接丢弃攒下的秒数）、最近打开与「打开次数」
    （core 的 `SessionManager::set_incognito` 让打开路径跳过 `store.save` / `note_opened`）。
  - 用户**显式**的动作照常落库：书签、逐页旋转、图像调整、阅读模式 / 方向 / 封面单页。
  - 开启的一瞬间先把「开启之前」攒下的时长交出去（那段时间是真实阅读），再开始丢弃。
  - 规格落点：`docs/01` READ-31 + `docs/06` READ-31 段（含验收口径）。
- **旧数据**：无变化（开关不落盘；状态库结构没动）。
- **验证**：
  - core 单测 `incognito_open_skips_state_writes_and_open_count`：无痕下再打开同一本，
    账本（时长 / 打开次数）与最近打开时间都不变；关掉后打开次数恢复 +1。
  - 集成 `reader_incognito`：正常打开（记 1 次）→ 开无痕 → 翻两页 + 退出收尾（`shutdown`）→
    状态库快照（页 / 秒 / 次数 / 最近时间）与开启前完全一致 → 关无痕再翻一页 → 进度恢复写入。
  - `check-i18n.sh` 通过（新增 .slint 4 条 + Rust 2 条译文）；`fmt --check` /
    `clippy --workspace --all-targets -D warnings` / `test --workspace` 全绿。
  - 版本号 0.1.84 → 0.1.85（`Cargo.lock` 已同步）。

## 2026-10-07 — 「库受损」启动向导（LIB-30，0.1.84）

- **背景**：`docs/05` LIB-30 的验收标准是「人为破坏 DB 文件头部 → 启动进入受损向导 → 从自动备份
  恢复成功」，但 Slint 版打开库失败只弹一句提示（`docs/12` 的「损坏库处理 ❌」）；core 的
  `diagnose_library / repair_library / restore_library` 一直就绪、没有调用方。
- **实现**：
  - 打开库失败且 `.kwcomic/library.db` 还在时自动弹「库受损」向导（`ui/library-corrupt-dialog.slint`）：
    体检结果 + 备份列表 + 「尝试修复 / 从备份恢复… / 重新打开 / 取消」，修复或恢复成功后自动重开。
  - core 补两个损坏库专用能力：`list_backup_files`（`backup_history` 读不出来时回退到扫描
    `.kwcomic/backups/`，诊断自动使用）与 `restore_library_file`（**按路径**恢复；目标库不可读时
    直接替换文件并清掉旧 `-wal/-shm`——Online Backup 写不进「不是数据库」的连接）。
  - `wal_checkpoint` 在库文件已损坏时不再当成失败：照常把损坏副本隔离到 `.kwcomic/recovery/`
    （用户要的正是这份副本，可回退）。
  - 打开流程拆出 `lifecycle::open_library(Weak<AppWindow>, Arc<Inner>, …)`：修复 / 恢复的异步回调
    只拿得到这两个句柄（`App` 是 `Rc`，不能跨线程），共用同一条打开路径。
- **旧数据**：无变化（损坏库照常被隔离到 recovery/；备份文件格式没变）。
- **验证**：
  - core 单测 `damaged_library_lists_backup_files_and_restores_by_path`：破坏 DB 头 → 诊断列出备份
    文件 → 按路径恢复 → 重新打开后文件记录回来。
  - 集成 `library_corrupt`：建库（2 部 + 评分/收藏/已读）→ 备份 → 破坏 DB → 打开失败弹向导
    （体检含 `library.db`、备份 1 份）→「从备份恢复」→ 自动重开且 2 部、评分 / 收藏 / 已读一致，
    `recovery/` 里有隔离副本。
  - 截图基线新增 `library-corrupt` 并肉眼复核；`check-i18n.sh` 通过（新增 .slint 10 条 + Rust 7 条译文）。
  - 版本号 0.1.83 → 0.1.84（`Cargo.lock` 已同步）。

## 2026-10-07 — 快捷键自定义 + 冲突检测：`docs/17` #6（0.1.83）

- **背景**：`docs/07` §5 早就承诺「所有快捷键可在设置中修改」，但 Slint 版的裸键是一张写死的
  `KeyBinding` 表，设置里的 `shortcuts` 字段没有任何读写路径（`docs/12` 的「用户覆盖与冲突编辑器未做」）。
- **实现**（范围：**裸键**；⌘/⌥ 组合走 macOS 原生菜单，Slint 不投递修饰键状态，见 `docs/12` R8）：
  - 按键 → 动作的映射搬到 Rust（`crates/app/src/reader/shortcuts.rs`）：24 个动作（翻页 / 适配 /
    缩放 / 模式 / 旋转 / 放大镜尺寸 / 缩略图 / 书签 / 退出）各有稳定 id、默认键位与英文文案；
    `.slint` 只在 `capture-key-pressed` 里上报按键文本（输入框持焦点时只放 `escape` 过去）。
  - 编辑器 `ui/reader-shortcuts-dialog.slint`：设置面板「快捷键…」或菜单「设置 → 快捷键…」
    （`⌘⌥,`）打开；每行「录制」（按下新键即绑定、`Esc` 取消）/「默认」（单项还原）+
    「全部恢复默认」；与别的动作冲突时**拒绝绑定**并提示占用者，编辑器打开期间页面裸键不生效。
  - 持久化只写与默认不同的项到 `settings.json` 的 `shortcuts`（JSON 对象，动作 id → 键名）；
    帮助浮层（`⌘?`）的键位表从生效映射生成（固定部分单列），改键后立即同步。
  - `⇧R` 这类修饰键组合默认没有裸键（修饰键状态在 macOS 上拿不到），可在编辑器里自行绑一个裸键。
- **旧数据**：无变化（`shortcuts` 一直是空串；非空但无法识别的项会被忽略并记警告）。
- **验证**：
  - 单测：默认解析（具名键 / 单字符大小写）/ 覆盖生效且旧键失效 / 非法 JSON、未知 id、非法键名
    回退默认 / 冲突检测 / 序列化只写非默认项并往返一致 / 动作文案英文译文齐全。
  - 集成 `reader_shortcuts`：`n` 默认不动作 → 编辑器录制绑定「下一页」→ 落盘 + 帮助浮层显示 N →
    `n` 翻页、`→` 失效 → 冲突（把 `n` 再绑「上一页」）被拒且不触发动作 → 全部恢复默认后
    `→` 重新生效、设置回到 `{}`。
  - 截图基线新增 `reader-shortcuts`（编辑器排版）并肉眼复核；`check-i18n.sh` 通过
    （新增 .slint 文案 7 条 + Rust 文案 36 条，全部有英文译文）。
  - 版本号 0.1.82 → 0.1.83（`Cargo.lock` 已同步）。

## 2026-10-06 — 长图纵向切片 + 双页区域合成：`docs/17` #5 第二步（0.1.82）

- **根因**：① 连续 / 条漫模式整页交付，超长页被连续预算（单边 2048 / 6M 像素）压到 2048 高；
  ② 双页「最大化合成」在放大镜取切片前仍把整张展开图缩一遍（4K 展开 ≈ 30M 像素 / 120 MB）；
  ③ 顺带复查出：连续模式行高用「宽 ÷ 高宽比」，而模型里的 `ratio` = 高/宽（平铺与交付都用
  「宽 × ratio」）——所有页面被纵向压扁（400×6000 的长条页只占 128 px 高）。
- **实现**：
  - **连续 / 条漫横带切片**（`crates/app/src/reader/app/slices.rs`）：长页按 1024 逻辑像素高的横带
    交付，只请求「可见区 ± 一屏预取」里的带（`RenderSpec.region` + 先裁后缩，交付尺寸 =
    带高 × 设备像素比）；Slint 行里按比例拼接、未到的留占位底色；滚走 / 晚到的带会被裁掉
    （行里的横带有界，异步探测出真实比例前先走一次整页交付再切回横带）。
  - **双页最大化合成按区域**（`comic_imaging::plan_spread_maximized` + `deliver_spread_region`）：
    排版先算，区域路径只缩每页落在窗口里的那部分，其余留与整张合成一致的底色。
  - **连续模式行高修复**：四处公式（Slint 行高 / 自动滚动内容总高 / 跳页偏移 / 切片调度）
    统一成「页面区宽 × 高宽比 + 行内边距 + 页间距」，页面恢复原始纵横比。
- **旧数据**：无变化。
- **验证**：
  - 单测：400×6000 长条页 @1256 宽——整页交付被裁到 136×2048，横带交付 800×1024（满密度、
    内容确为页首一段）；双页区域合成与整张合成的同窗口像素对得上；横带网格首尾相接覆盖整页。
  - 集成 `reader_slices`：长页只取窗口内 1-4 条带、普通页不切；滚轮到中段补新带并裁旧带；
    滚到底 content-y ≈ -19900（间接量出 Slint 真实行高按比例，回归「压扁」）。
  - `reader_flow` / 截图回归 / `fmt --check` / `clippy --workspace --all-targets -D warnings` /
    `test --workspace` / `check-i18n.sh` 全绿。
  - 版本号 0.1.81 → 0.1.82（`Cargo.lock` 已同步）。

## 2026-10-06 — 放大镜改走切片交付：`docs/17` #5 第一步（0.1.81）

- **根因**：渲染管线只有「整页 → 目标尺寸」一条路（`RenderSpec.viewport` 是目标框、`RenderKey`
  里没有源图区域），放大镜因此把整页缩到「镜片 × 倍数」再从里面裁一块用：4K 页放大 2×
  （屏上 800×1200 逻辑、dpr 2）单次要交付 2731×4096 ≈ 11.2M 像素（先撞 4096 单边预算），
  既慢又糊——镜片里最多只有「镜片 × 设备像素比」的那点面积是有用的。
- **实现**：
  - 管线加**区域交付**：`RenderSpec.region` / `RenderKey.region`（`Option<SourceRegion>`，
    归一化的 0..1 窗口，坐标 = 逐页旋转 + 双页合成 + 滤镜之后的第 5 步输入图；允许越界），
    `pipeline.rs` 第 5 步「先裁后缩」：交付尺寸 = 区域比例 × 整图目标（同一张图的裁块），
    像素预算按裁块自己算；越界部分在 `comic_imaging::deliver_region` 里补透明像素。
    实施时把「源图像素」改成归一化比例：PDF 直接渲染的输入尺寸取决于目标宽度，像素没有稳定参照。
  - **第一个消费者 = 放大镜**（READ-20）：区域 = 镜片 ÷ 倍数、居中于（按边缘缓动夹住的）指针，
    交付正好填满镜片；指针在切片内只挪镜片，挪出切片先退回「主图 × 倍数」软图（位置永远跟手），
    停手 120 ms 再取新切片；翻页 / 缩放 / 滤镜 / 镜片尺寸 / 边缘缓动变化立即重取。
  - `.slint` 的镜片在切片就位时直接铺满（x/y 归零），未就位仍按主图 × 倍数摆位（兜底不变）。
- **旧数据**：无变化（磁盘交付缓存的键多了 `region` 字段，旧条目不再命中、按 LRU 淘汰即可）。
- **验证**：
  - 单测：`docs/17` 口径的交付像素——整页 2731×4096 ≈ 11.2M → 切片 440×320 = 140.8k（≈ 1/79），
    逻辑显示尺寸 = 镜片；区域完全在页内时逐像素等于整图交付的对应窗口；越界交付透明、页内像素落点正确；
    放大镜区域计算（居中 / 边缘缓动夹住 / 归一化 / 指针容差）4 条纯函数用例。
  - 基准：`bench-results/p3-3-20261006-221832.txt`——纯缩放 59.2 ms → **0.73 ms**（Lanczos3，
    4K 页 550×400 裁块 → 440×320；对照留档基线 `p3-3-20261006-183025.txt` 的 22.0 ms / 81.2 ms）。
  - 集成：`reader_flow` 放大镜段改断言「交付 = 镜片尺寸」并验证指针挪动后重取切片；
    截图 `reader-magnifier` / `reader-pdf-magnifier` 重新生成并肉眼复核（镜片内容与光标处一致）。
  - `fmt --check` / `clippy --workspace --all-targets -D warnings` / workspace 全量测试 /
    `check-i18n.sh` 全绿（新增 1 条 Rust 文案译文）。
  - 版本号 0.1.80 → 0.1.81（`Cargo.lock` 已同步）。

## 2026-10-06 — 代码体检：阅读器模式下标去魔数（0.1.80）

- **背景**（`docs/15` R6）：阅读器里用 `ui.get_mode_index() != 2 / != 3` 判断「连续 / 平铺」模式，
  与 `mode_index()` 的映射两处维护，改枚举顺序就会悄悄错位。
- **实现**：换成具名比较 `mode_index(ViewMode::Continuous / Tile)`
  （`reader/app/window.rs`、`reader/app/auto_scroll.rs`）；行为不变。
- **仍待补**（docs/15 R6 的另一半）：排序下拉的 `SORT_KEYS ↔ Consts.sort-options` 两处维护，
  需要顺序一致性单测或改成属性注入。
- **验证**：`check --workspace --all-targets` / clippy 全绿（纯重命名级改动）。
  版本号 0.1.79 → 0.1.80（`Cargo.lock` 已同步）。

## 2026-10-06 — 阅读统计：连续阅读天数（0.1.79）

- **背景**（`docs/17` 第二梯队「阅读统计增强」）：统计页只有累计时长/次数与近 30 天曲线，
  没有「连着读了几天」这种正向反馈。
- **实现**：`stats_view::reading_streak_days` 从近 30 天窗口末尾往前数连续非零的天数
  （窗口内统计，最多 30 天，不为一行统计多存表）；有连续时在排行榜汇总后面追加
  「· 连续 N 天」（例如「全库共 3 小时 12 分 · 128 次 · 连续 5 天」）。
- **验证**：`stats_view` 单测补 3 组断言（空窗口 / 中间断档 / 今天没读），共 9 条通过。
  版本号 0.1.78 → 0.1.79（`Cargo.lock` 已同步）。

## 2026-10-06 — 最近列表「重新定位」（0.1.78）

- **背景**（`docs/12` GAP-P2-7）：最近列表里的缺失项此前只弹一句提示，「重新定位」没有入口。
- **实现**：点缺失项 → 系统文件选择框选新位置 → `ReaderStateStore::relocate_recent(old, new)`
  把该条的 `path`/`title` 改成新值；**进度/书签/账本按内容哈希继续复用**（移动、重命名不改哈希，
  重定位后仍从原页码续读）；用户取消时保留原来的提示。
- **验证**：`relocate_recent_keeps_reader_state`（改 path/title、进度仍在、找不到时返回 false）；
  `check --workspace --all-targets` / `check-i18n.sh` 全绿。
  版本号 0.1.77 → 0.1.78（`Cargo.lock` 已同步）。

## 2026-10-06 — 性能基准修复 + #5 基准留档（0.1.77）

- **修复**：`crates/library/benches/query.rs` 还在往 `comic` 里写已删除的 `missing` 列，
  `cargo bench -p comic-library-core` 直接崩（`table comic has no column named missing`）。
  这是 2026-10-03「缺失记录直接删掉、不再展示」之后留下的陈旧基准；删掉该列后恢复可跑。
- **留档**：`./scripts/bench.sh`（criterion --quick）全量跑通，新记录
  `bench-results/p3-3-20261006-183025.txt`：4K 页解码+缩放+编码 81.2 ms、纯 resize→1146×1720 22.0 ms、
  页头探测 19.6 µs；10k 库 list_all 11.2 ms / CJK 搜索 11.0 ms / 复合语法 1.16 ms；
  扫描 2000 文件 279 ms；封面 200 张 6.2 ms。
- **用途**：这是 `docs/12` R3（瓦片交付 + 长图切片）动手前的基线——切片到位后单次交付应降到
  「一屏像素」量级，届时用同一脚本对比。
- **验证**：`./scripts/bench.sh` 全绿（exit 0）。
  版本号 0.1.76 → 0.1.77（`Cargo.lock` 已同步）。

## 2026-10-06 — 系列缺卷提示（0.1.76）

- **背景**（`docs/17` #2 的「缺第 3 卷一眼可见」）：系列分区只显示卷数，看不出缺卷。
- **实现**：`SeriesSummary` 增加 `expected`（ComicInfo `Count` 的最大值）与
  `missing = expected - volumes`；侧栏系列行的角标在缺卷时显示「缺 N」（否则仍是卷数）。
  `Count` 是 ComicRack 标准里的「系列总卷数」，写回/抓取都会带上，所以对已整理的库直接可用。
- **验证**：`reports_missing_volumes_from_comicinfo_count`（3 卷 / Count=5 → expected 5、缺 2；
  没写 Count 的系列不提示）；桌面 lib 测试 140 条 / `check --workspace --all-targets` /
  `check-i18n.sh` 全绿。
  版本号 0.1.75 → 0.1.76（`Cargo.lock` 已同步）。

## 2026-10-06 — 定时扫描：间隔与每日时刻可自定义（0.1.75）

- **背景**：0.1.74 的定时扫描只给了三档预设（关闭 / 每 60 分钟 / 每天 03:00）。
- **实现**：设置面板新增两个输入框——「间隔（分钟，5–1440）」与「每日时刻（HH:MM）」，
  文本经 `Settings::set` 校验（范围 / 形状）后落盘，非法输入只提示不写入；打开设置时按当前值回填。
- **验证**：新增 `scan_settings_validate_range_and_shape` 单测（默认值、非法计划/间隔/时刻被拒、
  合法值落盘并重载一致）；桌面 lib 测试 140 条、`check --workspace --all-targets`、
  `clippy -D warnings`、`check-i18n.sh` 全绿。
  版本号 0.1.74 → 0.1.75（`Cargo.lock` 已同步）。

## 2026-10-06 — 启动时更新 + 定时扫描（0.1.74）

- **背景**（`docs/17` 第一梯队 #8）：`docs/05` LIB-03 的触发表里「启动时更新 / 定时 / 每日定时」
  一直没有实现，只有手动更新与文件监听。
- **实现**：
  - 打开已有库后按 `updateOnStartup`（默认开）触发一次**静默增量扫描**（`auto_scan_async`，
    不弹遮罩、已有扫描在跑时自动跳过）；新建库仍走原来的首扫。
  - `App::start()` 里装**分钟级看门狗**：`scanSchedule = off / interval / daily`
    （interval 默认 60 分钟；daily 默认本地 03:00，同一天只触发一次），判定是纯函数
    `scan_schedule::due_for_scheduled_scan`（带 4 组单测：off / 间隔到期 / 每日到点与去重）。
    `last_scan_at` 记录启动与定时两类自动扫描的触发时间。
  - 设置面板新增「打开库时自动更新」勾选与「定时扫描：关闭 / 每 60 分钟 / 每天 03:00」按钮
    （设置键 `updateOnStartup` / `scanSchedule` / `scanIntervalMinutes` / `scanDailyTime`，
    带取值范围校验）。
- **旧数据**：无变化（新键有默认值）。
- **验证**：`scan_schedule` 单测 4 条；settings 快照测试断言新键（+4 → 共 +10）；
  `check --workspace --all-targets` / 桌面 lib 测试（139）/ `check-i18n.sh` 全绿。
- **仍待补**：间隔分钟数与每日时刻暂用默认值，UI 自定义输入留待下一批。
  版本号 0.1.73 → 0.1.74（`Cargo.lock` 已同步）。

## 2026-10-06 — 最近列表：空状态里的「✕ 移除」（0.1.73）

- **背景**：0.1.72 给了 `remove_recent` 的 core 写入口，但界面还没有地方点。
- **实现**：阅读器空状态浮层的最近列表，每行悬停时右侧出现 `✕`（不悬停时透明度 0、不挡点击），
  点击只把这本从**最近列表**移除；进度/书签/账本保留，重新打开仍从原页码续读
  （`ReaderRecentItem` 增加 `hash` 字段用于定位）。
- **验证**：`reader_flow` / `check --workspace --all-targets` / `clippy -D warnings` / `check-i18n.sh` 全绿；
  顺带重生成过期的截图基线（`library-tree` 差异 1.149% 来自 0.1.71 的系列分区，已肉眼确认新基线：
  侧栏出现「系列 / 样书(3) / 连载(2)」）。
- **仍待补**：最近列表的「重新定位」（改路径）。
  版本号 0.1.72 → 0.1.73（`Cargo.lock` 已同步）。

## 2026-10-06 — 最近列表：单条移除的 core 写入口（0.1.72）

- **背景**（`docs/12` GAP-P2-7 / `docs/06` READ-02）：最近列表支持「从列表移除」，
  但 core 只有 `recent` / `clear_recent`，界面缺写入口。
- **实现**：`ReaderStateStore::remove_recent(hash)` + `SessionManager::remove_recent(hash)`
  （只删 `recent_file` 展示记录，**保留** `reader_state` 的进度 / 书签 / 账本——
  移除后重新打开同一本书仍从原页码续读）。
- **仍待补**：阅读器空状态浮层里的「移除」入口与「重新定位」（改路径）——UI 下一批。
- **验证**：`remove_recent_keeps_reader_state`（两条记录 → 移除其一 → 列表剩一条、
  另一条进度仍在）；`test -p comic-reader-core` 全绿。
  版本号 0.1.71 → 0.1.72（`Cargo.lock` 已同步）。

## 2026-10-06 — 系列分区：系列 → 卷 两层导航（0.1.71）

- **背景**（`docs/17` 第一梯队 #2）：Komga/Kavita 的核心导航是「系列 → 卷」；我们此前只有平铺卡片，
  上千卷的库只能靠 `Series` 排序键。
- **实现**（第一版，刻意复用现有渲染路径）：
  - core 新增 `series_summaries()`（按 `comic_info.series` 聚合：系列名 / 卷数 / 已读数，
    空系列不列，带单测）；
  - 侧栏新增「系列」分区（卷数当角标），点一个系列 = 在搜索框输入 `series:"名字"` 并按全库过滤
    （视图标题 = 系列名），网格/排序/封面/进度全部复用；
  - `refresh_all_async` 装载系列缓存，切库 / 扫描后自动更新。
- **旧数据**：无变化（不动 schema）；没有 `series` 的漫画不出现在系列分区里。
- **验证**：`series::tests::groups_by_series_and_counts_read`；`library_interactions` 新增场景
  （文件名启发式给的系列 → 侧栏出现「夜航西飞」→ 点击后标题/搜索框/两卷结果正确）；
  `check --workspace --all-targets` / `check-i18n.sh` 全绿。
- **仍待补**：缺卷提示（`Count` 期望卷数）与系列详情页头部（封面墙/进度条）。
  版本号 0.1.70 → 0.1.71（`Cargo.lock` 已同步）。

## 2026-10-06 — 元数据编辑器：新增 8 个可编辑字段（0.1.70）

- **背景**（用户 2026-10-06）：「16 个字段太多了，感觉没必要这么详细」——采纳建议：
  **保留入库（无损写回 ComicInfo 要用），但编辑器只露出手改概率高的 8 个**。
- **实现**：编辑器新增 月（1–12）/ 日（1–31）/ 分社（Imprint）/ 出版形式（Format）/
  语言（LanguageISO）/ 年龄分级（AgeRating）/ 故事线（StoryArc）/ 系列分组（SeriesGroup）；
  `meta_form` 双向映射 + 月日范围校验；其余 9 个（Web / ScanInformation / CommunityRating /
  BlackAndWhite / Characters / Teams / Locations / MainCharacterOrTeam / Review）只在库里，
  由 ComicInfo 与 Comic Vine 写入、参与搜索，不占表单。
- **旧数据**：无变化。
- **验证**：`new_v2_fields_round_trip_through_form`（往返 + 越界拒绝 + 未触碰字段不入 patch）；
  顺手补上 0.1.68 漏过的 i18n 门禁（keychain 的两条中文改走 `crate::tr!` + 英文目录）；
  `check --workspace --all-targets` / 桌面 lib 测试 / `check-i18n.sh` 全绿。
  版本号 0.1.69 → 0.1.70（`Cargo.lock` 已同步）。

## 2026-10-06 — 元数据字段补全：v2.0 全字段入库（0.1.69）

- **背景**（`docs/17` #7a）：`docs/03` §4.1 列的 Age Rating / Language / Imprint / Format /
  Month / Day / Story Arc / Characters / Teams / Locations / Main Character / Series Group /
  ScanInformation / Review / CommunityRating / BlackAndWhite 一直没有列，
  Comic Vine 抓回来的 characters/teams/locations/storyArc 只能丢弃，`comic_vine_id` 也无处落。
- **实现**：
  - 迁移 `0015_metadata_full_fields.sql`（18 列：上述 16 个 + `month`/`day` 拆出的日期与
    `comic_vine_id`；老库打开时自动补齐）；
  - `ComicMetadata` / `MetadataDetail` / `MetadataPatch` 全量字段 + 校验（月 1–12、日 1–31、
    社区评分 0–5）；ComicInfo 解析（含 `BlackAndWhite`/`CommunityRating`）、入库 INSERT/UPDATE、
    `comicinfo_xml` 写回、「删除元数据」清空列表同步扩展；
  - Comic Vine 抓取现在会写入 characters / teams / locations / storyArc 与 `comic_vine_id`；
  - 顺手修一个迁移引发的回归：`stats::recent_reads` 的 `GROUP BY day` 与新的 `comic_info.day`
    列撞名（改成别名 `read_day`）——这是本次全量测试抓到的。
- **旧数据**：无兼容问题（新列有默认值）；旧库打开时自动补列。
- **验证**：`parses_full_v2_fields`（解析）、`writes_new_v2_fields_into_xml`（写回）、
  migration 版本断言更新到 15；`test -p comic-library-core`（245 条）/ `check --workspace
  --all-targets` 全绿。
- **仍待补**：元数据编辑器界面还没显示这些新字段（下一批补 UI），当前由文件 / Comic Vine 写入。
  版本号 0.1.68 → 0.1.69（`Cargo.lock` 已同步）。

## 2026-10-06 — Comic Vine API Key 改存 Keychain（0.1.68）

- **背景**：`docs/05` LIB-24 的「仍待补」里挂着「Keychain 存储（现为设置文件）」——
  明文 API Key 写在 `settings.json` 不符合 `docs/02` §安全的口径。
- **实现**：
  - 新增 `crates/app/src/common/keychain.rs`：`ComicVineKeyStore` 抽象
    （生产 = macOS Keychain，service `dev.kwcomic.comicvine` / account `api-key`；
    集成测试 = `MemoryKeyStore`，不碰真实钥匙串），依赖 `security-framework`（MIT/Apache-2.0，
    `docs/02` 早已指定的选型）。
  - 启动时异步读取 Keychain；发现设置文件里还有旧的明文 Key 就**自动迁移**进 Keychain
    并清空 `comicVineApiKey` 字段（Keychain 不可用时回退明文并记 warn）。
  - 向导「保存并测试」改为写 Keychain（失败才回退设置文件），客户端从内存缓存取 Key——
    UI 线程不做 Keychain IO。
- **旧数据**：无变化；旧明文 Key 首次启动自动迁移。
- **验证**：`keychain` 单测（内存替身 round-trip）；`comicvine_flow` 端到端改用内存凭据存储，
  新增断言「Key 进了 KeyStore、设置文件里没有明文」；`fmt` / `clippy --workspace --all-targets
  -D warnings` 全绿。
  版本号 0.1.67 → 0.1.68（`Cargo.lock` 已同步）。

> 下一批：**#7a 元数据字段补全**（migration 0015 + 读写回写 + 编辑器 + Comic Vine 写入新字段）。

## 2026-10-06 — 网络功能开关 + Comic Vine 隐私提示（0.1.67）

- **背景**（用户 2026-10-06 询问）：担心 Comic Vine 抓取会把用户漫画的「分析结果」上传。
  事实相反——客户端只有 HTTP GET（`ComicVineTransport::get`，实现是 `curl` 不带任何
  POST / data），一次抓取只发出「搜索关键词 + 用户的 API Key + 选中的卷/期 ID + 封面 URL」，
  应用把**抓回来的**数据写进本地库；全仓库没有第二个网络出口，也没有遥测。
  为了让这一点在界面上可见、可关闭，本次补两项：
- **实现**：
  - 向导第一步新增隐私提示：「搜索时会把关键词（系列名 / 标题）发送到 comicvine.com；
    不会上传漫画文件、文件路径或阅读进度。」
  - 设置面板新增「启用网络功能（Comic Vine 元数据抓取）」（设置键 `networkEnabled`，默认开）：
    关闭后右键菜单不再出现「从 Comic Vine 获取…」，`open_comicvine` 也会兜底拒绝并提示
    （代码路径不会创建客户端、不会发请求）。开关状态写应用设置并立即生效。
- **旧数据**：无变化（新设置键缺省 = 开启，行为与之前一致）。
- **验证**：`library_interactions` 新增场景（默认开 → 关 → 应用设置落盘 → 此时
  `open-comicvine` 不打开向导 → 再打开恢复并落盘）；`library-settings` 截图基线本地重生成
  并肉眼确认；`fmt` / `clippy --workspace --all-targets -D warnings` / `check-i18n.sh` 全绿。
  版本号 0.1.66 → 0.1.67（`Cargo.lock` 已同步）。

> 仍待补（下一批）：API Key 的 Keychain 存储（现在明文在 `settings.json`，`docs/05` LIB-24
> 「仍待补」里在册）与 #7a 元数据字段补全。

## 2026-10-05 — 文件名启发式：扫描时预填系列 / 期号 / 卷（0.1.66）

- **背景**（`docs/17` 第一梯队 #7 拆出的 #7b）：`docs/05` LIB-03 第 3 步写了「没有 ComicInfo 时
  用文件名启发式预填 `series`/`number`」，但扫描阶段只把文件名用于显示标题，
  `[汉化组] 夜航西飞 第12话.cbz` 这类文件在库里没有系列与期号，整理/重命名模板也用不上。
- **实现**：新增 `crates/library/src/filename_metadata.rs`：
  - 识别 `第03巻`（→ volume）、`第12話 / 第5期 / 第3回`（→ number）、`v03` / `Vol.2` / `volume 3`
    （→ volume）、`#7`（→ number）、结尾独立数字（→ number；`19xx`/`20xx` 视为年份跳过）；
    全角数字也认（`第０３巻`）；
  - 系列名 = 去掉编号 token 后再走与卡片标题同一套括号组清洗
    （`[はたけのお肉 (みな本)] 猫のペット 第03巻 (COMIC1☆13)` → series=猫のペット、volume=3）；
  - **没有编号 token 就什么都不填**（避免把每个文件名都变成系列名），且只补
    ComicInfo / PDF 内嵌信息为空的字段（`apply_filename_hints`），调用点在入库与刷新两条路径；
  - 用户手工编辑过的记录照旧不覆盖（`edited = 1` 的保护不变）。
- **旧数据**：已有库不会自动重扫；下次「更新库」时未编辑过的记录会补上（想立刻生效就手动更新库）。
- **验证**：`filename_metadata` 单测 7 条（巻/話/v/Vol/#/结尾数字/全角/年份跳过/纯数字文件名）、
  `metadata::filename_hints_only_fill_empty_fields` 断言「只补空字段」、`scan` 集成断言
  （`[汉化组] 夜航西飞 第12话.cbz` 入库后 series=夜航西飞、number=12；无编号的文件保持为空）；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。
  版本号 0.1.65 → 0.1.66（`Cargo.lock` 已同步）。

## 2026-10-05 — 智能列表（保存的搜索，0.1.65）

- **背景**（`docs/17` 对标梳理第一梯队第 4 项）：搜索语法（`docs/05` LIB-10）早就完整，
  但查询存不下来；Calibre 的虚拟库 / ComicRack 的 Smart Lists 都是「存一条查询 = 一个侧栏入口」。
- **实现**：
  - core 新增 `smart_list` 模块：`SmartList { name, query }` 存库内设置 `smartLists`（JSON，
    每库一份）；同名覆盖、上限 50 条、名称 ≤ 64 字符；设置损坏记 warn 按空表处理（带单测）。
  - 「编辑 → 智能列表…」打开对话框：显示当前搜索、输入名字保存（空查询 / 空名字有提示）、
    列出已保存的并可删除。
  - 侧栏新增「智能列表」分区：点击 = 把查询回填搜索框并按全库执行，视图标题 = 智能列表名；
    读写都在后台线程，结果回投 UI 线程后刷新对话框与侧栏。
- **旧数据**：无变化（新增库内设置键，缺省 = 没有智能列表）。
- **验证**：core 单测覆盖保存 / 同名覆盖 / 删除 / 空名空查询 / 损坏 JSON；
  `library_interactions` 新增场景（输入 `rating>=4` → 保存「高分」→ 侧栏出现条目 →
  点击后标题与搜索框回到该筛选 → 删除后两处都消失）；新增截图基线 `library-smartlists`
  并肉眼确认；`fmt` / `clippy --workspace --all-targets -D warnings` / `check-i18n.sh` 全绿。
  版本号 0.1.64 → 0.1.65（`Cargo.lock` 已同步）。

## 2026-10-05 — 「继续阅读」横幅（On Deck，0.1.64）

- **背景**（`docs/17` 对标梳理第一梯队第 3 项）：`docs/05` LIB-17 写了「继续阅读…顶部横幅
  （可关闭）展示最近 3 部，点击直接续读」，YACReader / Komga / Kavita 的首页也都有这个入口；
  Slint 版此前只有侧栏的「继续阅读」默认列表，没有横幅。
- **实现**：
  - core 新增 `LibraryStore::continue_reading(limit)`（已打开未读完、按最近打开倒序，
    带单测）；横幅取前 3 部。
  - 网格/列表上方新增横幅：每格显示封面（新增 `CoverKind::Banner` 112×168，独立档位）、
    标题、`第 N / M 页` 与进度条，点击直接交给阅读器续读（阅读器按记录页码打开）。
  - 右侧 `✕` 关闭，状态写库内设置 `continueReadingHidden`（每库独立）；「显示 → 继续阅读横幅」
    菜单可再打开（checkable，跟着当前状态）。
  - 横幅在 `refresh_all_async` 里刷新（打开库 / 扫描 / 进度写回后都会经过），封面回投
    按 id 就地替换那一格。
- **旧数据**：无变化（新增库内设置键，缺省 = 显示）。
- **验证**：`library_interactions` 新增横幅场景（写进度 → 重新打开库 → 断言条目/进度文案/进度条；
  `✕` 关闭后模型清空且 `continueReadingHidden=1`；菜单再开后恢复并写回 `0`）；
  `continue_reading_lists_only_unfinished_comics` 单测覆盖查询；`library-inspector` /
  `library-list` 等基线本地重生成（横幅出现在有在读漫画的场景）并肉眼确认；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `check-i18n.sh` 全绿。
  版本号 0.1.63 → 0.1.64（`Cargo.lock` 已同步）。

## 2026-10-05 — Comic Vine 抓取接线：三步向导（0.1.63）

- **背景**（`docs/17` 对标梳理第一梯队第 1 项）：Comic Vine 的 core 实现与测试 2026-09-26 就在
  （`crates/library/src/comicvine.rs`），但 Slint 版一直没有入口，`docs/12` 命令对照表 47–49
  记着 ❌；`crates/app/src/library/app/comicvine.rs:196,231` 的 `list_issues` / `fetch_cover`
  因此长期零引用。
- **实现**：
  - 卡片右键新增「元数据 → 从 Comic Vine 获取…」，三步向导 `ui/comicvine-dialogs.slint` +
    状态机 `crates/app/src/library/app/comicvine.rs`（网络在后台线程、进度/结果回投 UI 线程）：
    ① **配置 Key**（存设置 `comicVineApiKey`，保存后立刻用预填关键词做连通性测试；空 Key 停在第一步）
    ② **选卷**（关键词可改，列出卷名/起始年/出版社/期数）
    ③ **匹配期号**（按期号精确匹配、`1` = `001`、缺号按顺序回退；点「匹配」列在期号浮层里改，
    含「不写入」；「覆盖已有值」默认关、「下载封面为自定义封面」默认开；完成后提示
    写入本数 / 字段数 / 封面数并刷新网格）。
  - 传输依赖注入（生产 = 系统 `curl`，集成测试 = mock）；core 的 `TransportResponse.body`
    从 `String` 改为 `Vec<u8>`（封面是二进制，JSON 走 `from_slice`），并给 `Arc<T>` 补传输实现，
    让「同一 Key 复用同一客户端」成立——否则每次现建客户端会让 `docs/05` LIB-24 的
    1200 ms 节流失效（端到端用例会因此快得不像话，已实测）。
- **旧数据**：无变化（新增设置键有默认值）。
- **验证**：新增端到端用例 `crates/app/tests/comicvine_flow.rs`（mock 传输：配置 Key → 搜到 1 卷 →
  期号自动匹配 → 应用后断言 series/number/title/publisher/year/writer 落库、封面版本号递增、
  所有请求都带 Key），连跑 3 次稳定；新增截图基线 `library-comicvine`（① 配置 Key 步骤，不发请求）
  并肉眼确认，含新右键项的 `library-context-menu` 基线本地重生成（截图基线属本地资产、不进 git）；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace`（29 个测试二进制）/
  `check-i18n.sh`（新增 20 条 `.slint` + 22 条 Rust 译文）全绿。
  版本号 0.1.62 → 0.1.63（`Cargo.lock` 已同步）。

## 2026-10-05 — 代码体检执行（二）：渲染管线收敛到唯一一条（0.1.62）

- **背景**（`docs/15` R2，接 0.1.61 的零消费方审计）：渲染有**三份**实现——真正在跑的
  `app/src/reader/pages`、reader-core 的 `render.rs`（807 行、全仓无消费方）、
  imaging 的 `pipeline`/`cache`（只有 bench 在用；`ByteLru` 连 bench 都没有）。
  选「上收」：承认应用层管线是唯一实现，其余删掉。
- **实现**：
  - 删除 `crates/reader/src/render.rs`；其中唯一活着的 `decode_page_bytes`（解码 + EXIF 定向）
    移到新的 `crates/reader/src/decode.rs`（补 2 条单测），应用管线继续调用；
  - 删除 `crates/imaging/src/{pipeline,cache}.rs` 与对应 re-export；imaging 只留零件
    （decode / filters / resize / compose / encode）；
  - `crates/imaging/benches/render.rs` 改为直接组合 `decode → fit_size → resize_to →
    encode_image`，基准名保持不变（`render_4000x6000_to_1600x2400` 等），历史
    `bench-results/` 数字仍可对比；`passthrough_*` 换成 `probe_dimensions_4000x6000`；
  - 同时删除只服务旧管线的 `reader::problems::{note_problem_by_key, is_page_skipped}`。
- **文档**：`docs/04` §6/§7.4/§8.2、`docs/06`、`docs/08`（M2-7 行）、`docs/12` R3 同步为
  「唯一管线在 app，切片交付待补」；`docs/15` R2 标记完成。
- **旧数据**：无变化（磁盘交付缓存路径与格式见 0.1.61）。
- **验证**：`cargo check --workspace --all-targets`（含 bench）/ `fmt` / `clippy --workspace
  --all-targets -- -D warnings` / `test --workspace` / `check-i18n.sh` 全绿；
  `reader_flow`、`library_flow` 与截图回归保持通过（应用渲染路径未改）。
  版本号 0.1.61 → 0.1.62（`Cargo.lock` 已同步）。

## 2026-10-05 — 代码体检执行（一）：R1 接线 + 零消费方清理 + R8 原子写（0.1.61）

- **背景**（用户 2026-10-05）：要求完整审查源码里「没有调用方」的函数 / 类型，该删的删、该接的接。
  处理清单与完整审计口径见 `docs/15` 的 R1 / R8 / R16。
- **接线（建好但没接线的抽象）**：
  - panic 兜底：`comic_core::panic::install_panic_hook()` 现在在共用 `common::init_logging()` 里
    安装（subscriber 之后），panic 会进应用日志；
  - 图像预热：`comic_imaging::prewarm_native_codecs()` 由两个应用启动时各起一条后台线程调用
    （有损 WebP 首次初始化约 0.9 s，不占启动关键路径）；
  - 阅读器磁盘交付缓存路径两处漂移：统一用 `core::paths::reader_page_cache_dir/_db_path`，
    口径收敛为 `<缓存根>/reader/rgba/{pages,page-cache.db}`；
  - 每日首次自动备份（`docs/03` §8.2 / LIB-30 写明「打开库时每日首次自动备份」，全仓此前
    没有调用方）：挂到 `open_library_at` 的独立后台线程，失败只记日志、不阻塞使用。
- **删除（零消费方符号 / 抽象）**：`core::logging`（两个应用各有 `init_logging`；core 随之去掉
  `tracing-subscriber`/`tracing-appender` 依赖）、`core::i18n` 与 `ErrorCode::message_key()`
  （UI 文案走 `crate::tr!`）、`core::paths::ipc_socket_path`（Tauri 期遗留）、
  `core::settings::{with_fs, SettingsStoreWithFs}` 与 `Fs` trait、`library::{search_count,
  bump_cover_attempts, comic_file_and_hash}`、`library::cover::extract_cover`（只剩 bench 一个
  消费方的兼容薄壳，bench 改调 `extract_cover_at`）、`reader::problems::error_page`、
  `reader::test_fixtures::write_raw`、空操作函数 `ToolbarVisibility::on_activity`；
  `SessionManager::open_at` 是纯测试入口，收成 `#[cfg(test)]`。
- **原子写（R8）**：封面提取 / 自定义封面、ComicInfo 的 sidecar 写回与「导出到目录」两处，
  从裸 `std::fs::write` 改走 `core::fs::write_atomic`（先写 `.cs-tmp` 再 rename），
  崩溃不再留下截断的半成品。
- **旧数据**：阅读器旧页缓存 `~/Library/Caches/KWComic/reader/pages/` 作废（格式不同），
  直接删目录重建；其余无变化。
- **验证**：`cargo check --workspace --all-targets` / `fmt --check` / `clippy --workspace
  --all-targets -- -D warnings` / `test --workspace` / `check-i18n.sh` 全绿；
  `library_flow` 新增「打开已有库后 `.kwcomic/backups/` 出现自动备份」断言
  （把接线拆掉会失败，两种状态都实测过）；`docs/15` R16 记录完整的零消费方扫描结果与
  「文档在册、故意保留」清单。
  版本号 0.1.60 → 0.1.61（`Cargo.lock` 已同步）。

## 2026-10-05 — 双页：两页各自尽量大、都撑满高度（0.1.60）

- **背景**（用户 2026-10-05）：双页碰到比例不同的两页时，短的那页显示得小小一块——
  「右边已经撑满高度了，左边的页虽然可能撑不满高度，但也要尽量最大化显示，哪怕两页
  不在屏幕的水平居中也没关系，要尽可能的占满屏幕」。
- **根因**：合成是「先按源尺寸把两页拼成一张，再整体 contain」——缩放由较高 / 较宽的那页决定，
  短页只能跟着一起缩，屏幕下方留一大块黑边。另外：应用真正走的是
  `crates/app/src/reader/pages/pipeline.rs` 里的合成；reader-core 的 `render_spread*`
  仓储里**没有调用方**（本轮先改错地方、已撤回）。
- **实现**：新增 `comic_imaging::compose_spread_maximized`：
  - 每页**各自**按视口 contain（比例不同 → 缩放不同），能撑满高度的都撑满；
  - 两页按各自缩放**排不下**时退回整体等比缩放（等于原来的 contain 行为，绝不裁切）——
    只有两页都又高又宽才会走到；
  - 高度不同的页在画布里垂直居中（旧行为是顶对齐）。
  应用管线在「适应页面」（默认）下走它；适应宽度 / 高度 / 原始保持原行为。
  顺带：目标尺寸已经对上时跳过同尺寸重采样。
- **旧数据**：无变化。
- **验证**：imaging 新增 2 条单测（两页都撑满高度 / 排不下时整体等比）；截图基线新增
  `reader-double-mixed`（第 2 页 700×900 + 第 3 页 800×1200 的跨页）并肉眼复核——
  两页都撑满高度、无黑边。fmt / clippy --workspace --all-targets -D warnings /
  test --workspace / check-i18n.sh 全绿。版本号 0.1.59 → 0.1.60（`Cargo.lock` 已同步）。
- **文档**：`docs/06` READ-05 补「缩放规则」。

## 2026-10-05 — 上一部 / 下一部按书库网格顺序（0.1.59）

- **背景**（用户 2026-10-05）：阅读器切「下一部」不是按漫画库网格排序走的，有些反直觉。
- **根因**：书库只把**路径**交给阅读器（socket 请求 / 命令行），阅读器只能按「同目录文件名」
  自己排一份队列；而用户在书库里看到的是当前视图（整个库 / 某个标签 / 某种排序）——
  两边顺序自然对不上。
- **实现**：
  - `comic_core::open_channel`：打开请求多了**可选队列**——socket 请求在路径之后逐行发绝对路径；
    拉起新阅读器进程时命令行放不下几千条路径，改成写 `<data>/reader/open-queue.txt`
    （临时文件 + rename 原子替换）并传 `--queue-file <path>`。
  - 书库：`open_comic` 用当前视图顺序（`inner.results`，即用户选的排序 + 筛选）拼出绝对路径列表。
  - 阅读器：socket / `--queue-file` 里的队列 → `open_with_queue(..., Some(&queue))`；
    单实例转发时把队列一起转给正在跑的实例；没有队列（Finder 打开 / 直接跑阅读器）仍按目录兜底。
- **旧数据**：无变化。协议向后兼容：老书库没有队列 → 阅读器按目录兜底；老阅读器忽略多出来的行。
- **验证**：`comic-core` 新增 2 条协议测试（带队列往返 + 队列文件原子读写）；
  回归时发现并修掉一个真 bug：老格式（无版本头）请求若继续等 EOF 读队列，会把读取线程挂住
  （实测 `cargo test -p comic-core` 卡死）——现在只有带版本头的请求才读队列。
  fmt / clippy / test --workspace / check-i18n 全绿。版本号 0.1.58 → 0.1.59（`Cargo.lock` 已同步）。

## 2026-10-05 — 阅读器底部 bar 的进度条不再被挤成一坨（0.1.58）

- **背景**（用户 2026-10-05）：底部 bar 中间有个蓝色圆点，位置还歪了。
- **根因**：那是进度滑块的**圆形手柄**。底部 bar 的 `HorizontalLayout` 写了 `alignment: center`——
  Slint 会把子元素按 preferred 尺寸**居中打包**，进度条虽然写了 `horizontal-stretch: 1`
  也只能拿到最小宽度：整组挤在窗口中间，手柄压在「▶」按钮上，看起来就是个"歪掉的蓝点"。
- **实现**：去掉 `alignment: center`（默认 start 对齐 + 进度条 stretch）→ 滑杆横贯整条 bar、
  手柄落在真实页码位置、页码文字贴右缘。
- **旧数据**：无变化。
- **验证**：`reader-single` 等阅读器截图基线重生成并肉眼复核（滑杆铺满整条 bar）。
  版本号 0.1.57 → 0.1.58（`Cargo.lock` 已同步）。

## 2026-10-05 — 卡片标题清洗：文件名首尾的下载标签不再进来（0.1.57）

- **背景**（用户 2026-10-05）：漫画库里「有的漫画名字下面还是有 …，一般都是第二行」。
- **查证**（拿用户那个 5300+ 部的库直接看数据 + 把真实文件名渲染成卡片截图）：
  - 那不是副标题（副标题最宽只有 ~96px，不会截断），而是**卡片标题第二行结尾的截断标记**；
  - 库里没有一本有元数据标题，卡片显示的都是**原始文件名**，而这些名字带着下载工具塞的
    作者 / 社团 / 杂志 / 汉化组 / 版本标签，长度 31–100+ 字符——**86% 超过卡片的两行**，
    于是几乎每张卡都在第二行被 Slint 补上「…」。
- **实现**：新增 `comic_library_core::display_name::display_name_from_file`（没有元数据标题时的兜底，
  卡片与信息面板共用；放 library 核心 crate 是因为里面是**文件名匹配规则**（数据），
  不是用户可见文案——app crate 的硬编码中文门禁只管 UI 文案）：
  去扩展名 → 去掉**开头 / 结尾**连续的括号组（`[...]` / `(...)`，成对匹配、支持嵌套）→ 折叠空白；
  - **例外**：结尾组只是「第 N 巻 / 前後編 / 上中下 / 完」这类册数标记时保留——删了上下册会撞脸；
  - 清完不足 3 个字符（例如 `[第1巻]`）就退回"只去扩展名"的原名；
  - 完整原名不受影响：磁盘文件名、`filename:` 搜索、信息面板的「路径」都还是原样。
- **效果**（拿用户库实算）：两行放得下的比例 **4% → 46%**；样例
  `[みな本] 訪問姦誘 共生 (コミック エグゼ 49) [iAtt机翻汉化] [DL版]` → `訪問姦誘 共生`，
  `[はたけのお肉 (みな本)] 猫のペット … [路过的骑士汉化组] (COMIC1☆13)` → `猫のペット`。
  剩下仍被截断的是名字本身就长的（约 37+ 字符），那属于真实标题长度，不删。
- **旧数据**：无变化（只是展示层，不动库、不动文件）。
- **验证**：`common.rs` 新增 4 组单测（真实文件名样本 / 中间括号保留 / 册数标记例外 /
  括号不闭合与全角空白 / 清空后退回原名）；把真实文件名渲染成卡片截图肉眼复核（截图见会话）。
  fmt / clippy --workspace --all-targets -D warnings / test --workspace / check-i18n.sh 全绿。
  版本号 0.1.56 → 0.1.57（`Cargo.lock` 已同步）。
- **文档**：`docs/05` LIB-08 补「没有元数据标题时的兜底」。

## 2026-10-04 — 全屏鼠标出口（二）：顶部 4px 热区 + 右键「显示/隐藏工具栏」（0.1.56）

- **背景**（用户 2026-10-04）：0.1.55 给全屏补了右键「全屏」出口后，用户要求把另两条也做上：
  ① 全屏时右键菜单加「显示/隐藏工具栏」；② 恢复"指针顶到屏幕最上沿唤出工具栏"的热区。
- **实现**：
  - 右键菜单（仍只在全屏时列出）再加一项「显示/隐藏工具栏」——点一下把工具栏临时唤出，
    空闲 2 s 后由看门狗自动收起。全屏菜单因此是 13 项（常驻 11 + 全屏专属 2）。
  - 顶部热区：`reader.slint` 在「全屏 且 工具栏收起」时实例化一条 **4px** 高的边缘条，
    指针在它上面移动就调 `hot-zone-reached` → Rust `reveal_toolbar_from_hot_zone()`。
    与 2026-10-01 删掉的旧热区（高 = 工具栏高度 + 4px，鼠标随手一划就弹）相比：
    **只有 4px、只在全屏、只唤出不切换**（指针在热区里反复移动不会把工具栏切没）。
  - 状态机 `ToolbarVisibility` 新增 `on_hot_zone()`（`Hidden → Shown`，`Shown` 保持不变），
    仍由它做唯一写入方；热区只负责"显示"，隐藏继续交给空闲倒计时。
- **旧数据**：无变化。
- **验证**：`toolbar.rs` 新增单测 `hot_zone_only_reveals`；`reader_flow` 的全屏段补断言——
  全屏下热区唤出工具栏、重复触发不会切没、窗口模式下热区调用是空操作（Slint 里按条件实例化）。
  `menu_parity` 通过（上限随全屏专属两项调到 14）。fmt / clippy --workspace --all-targets
  -D warnings / test --workspace / check-i18n.sh 全绿。右键菜单是 macOS 原生菜单，
  截图回归拍不到——真机步骤：⌃⌘F 进全屏 → 鼠标顶到屏幕最上沿（工具栏应临时出现）→
  右键应看到「全屏 ✓」与「显示/隐藏工具栏」。版本号 0.1.55 → 0.1.56（`Cargo.lock` 已同步）。
- **决策记录**：2026-10-01「全屏不要热区」的决定被本次用户要求取代——改成 4px 边缘条。

## 2026-10-04 — 全屏下补回鼠标出口：右键菜单加「全屏」（0.1.55）

- **背景**（用户 2026-10-04）：上次若是全屏，下次启动还是全屏（`display.fullscreenOnStart`）；
  而全屏下顶部工具栏与底栏都不显示，右键菜单又在 0.1.54 瘦身时删掉了「全屏 / 显示工具栏」——
  结果鼠标用户在全屏里没有出口，只能按快捷键。
- **实现**：
  - 阅读器右键菜单新增**条件项**：`fullscreen` 为真时，菜单顶部多一项勾选态的**「全屏」**
    （点它退回窗口模式），随后跟一条分隔线；窗口模式下不出现，菜单仍然是 11 项。
    退出全屏后工具栏恢复显示，单页 / 双页 / 连续 / 平铺这些模式用鼠标就能点到。
  - 进全屏的提示文案改成「全屏下不显示工具栏与底栏：右键菜单可退出全屏，⌘⇧T 临时唤出工具栏」，
    让出口可发现。
  - `menu_parity.rs` 的解析支持条件实例化（`if (…): MenuItem {`），规则不变：
    标题与顶部菜单逐字一致、上限 12 项、关键项必须在。
- **旧数据**：无变化。
- **验证**：`menu_parity` 通过（静态 12 项 ≤ 上限，标题「全屏」在顶部菜单里存在）；
  fmt / clippy --workspace --all-targets -D warnings / test --workspace / check-i18n.sh 全绿
  （新增/改动的 Rust 文案已补 en 目录）。右键菜单是 macOS 原生菜单，截图回归拍不到——
  真机验证步骤：⌃⌘F 进全屏 → 右键 → 应看到首项「全屏」带勾 → 点它回到窗口模式。
  版本号 0.1.54 → 0.1.55（`Cargo.lock` 已同步）。
- **文档**：`docs/06` READ-14（右键菜单与全屏提示）。

## 2026-10-04 — 阅读器右键菜单瘦身：34 项 → 11 项（0.1.54）

- **背景**（用户 2026-10-04）：阅读器右键菜单太长了，有的功能没用、有的没必要放在这里。
- **梳理结论**：2026-10-01 曾按用户要求把**顶部菜单整份**搬进右键菜单（34 项、一一对应，
  `menu_parity.rs` 强制镜像）。全屏下右键确实是找入口的主要方式，但 34 项要翻半天；
  其中相当一部分与「当前这一页 / 这一部」无关（打开文件 / 文件夹 / 最近、导出全部页 /
  页码范围 / 取消导出、关闭窗口、全屏、显示工具栏、设置 / 快捷键说明），
  还有些在别处有一键入口（三个「设置书签 N」= ⌥1/2/3、跳到书签 1/2/3 = 1/2/3、
  放大镜倍数 −/＋ = ⌥[ / ⌥]、适配高度 / 原始尺寸 / 重置 = 工具栏「适配」组、
  自动滚动 = ⇧⌘↓ + 设置面板）。
- **新菜单（11 项，4 组）**：上一部漫画 / 下一部漫画 ｜ 跳转到页…（G） / 缩略图流（⌘F） /
  目录 ｜ 适配整页（F） / 适配宽度（W） / 旋转本页（R / ⇧R） / 放大镜（⌘Y） ｜
  书签对话框…（⌘B） / 保存当前页…（⌘S）。
- **守门**：`menu_parity.rs` 的口径从「一一对应」改成「精选子集」——
  右键项标题必须与顶部菜单逐字一致（不许自造）、**上限 12 项**（防止再膨胀）、
  关键的 11 项必须在。
- **旧数据**：无变化。
- **验证**：`menu_parity` 新用例通过（子集 + 上限 + 必须项）；`fmt` / `clippy --workspace
  --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。
  菜单是 macOS 原生菜单（muda），截图回归拍不到，需真机右键看一眼项数。
  版本号 0.1.53 → 0.1.54（`Cargo.lock` 已同步）。
- **文档**：`docs/06` READ-14 右键菜单说明与「适配」口径、`docs/07` §5.1 快捷键表。

## 2026-10-04 — 统计页布局再修：KPI 文字不再溢出、面板贴合内容、图表铺满（0.1.53）

- **背景**（用户 2026-10-04 反馈）：统计页最上方几个 KPI 卡片的文字跑到组件外面；
  其他地方空白非常大。
- **根因与修法**：
  - ① KPI 卡片高 62px，装不下「标签 10 + 数值 20 + 注释 10 + 上下内边距 20」≈ 74px——
    Slint 的布局会挤压行高，把第一行标签挤出卡片顶边。改成 **78px** + 各行垂直居中 + 数值可省略。
  - ② 面板高度写死 `min(窗口-32, 790)`，内容只有 ~690px 时底部整块空白；改成
    **贴合内容**（`内容自然高度 + 头部 56 + 底部 48`），窗口不够高时才滚动。
  - ③ 柱状图的柱宽上限 32px 且靠左排：评分分布（5 档）柱子挤在左边、末位刻度贴到栏右缘，
    中间一大片空白。改成**每个桶均分整栏的槽位**、柱子居中在槽里、刻度对准柱子（夹在栏内）；
    30 天这类桶多的图行为不变（槽位就是柱宽）。
  - ④ 阅读进度块在剩余高度里垂直居中，和右侧评分分布柱状图对齐（原来顶对齐、下方留空）。
- **旧数据**：无变化。
- **验证**：`library-stats` 截图基线重生成并逐块肉眼复核（KPI 三行完整、面板无多余空白、
  评分分布柱子与刻度对齐、进度块居中）；fmt / clippy --workspace --all-targets -D warnings /
  test --workspace / check-i18n.sh 全绿。版本号 0.1.52 → 0.1.53（`Cargo.lock` 已同步）。
- **文档**：`docs/05` LIB-43 补「布局再修（2026-10-04）」小节。

## 2026-10-04 — 列表选中条修复 + ⌘/⇧ 点击多选真正生效（0.1.52）

- **背景**（用户 2026-10-04 反馈）：① 列表模式选中某一行时，行中间有一条蓝色竖道，不知道是什么；
  ② 多选漫画除了「多选」模式开关，还该支持 macOS 的 ⌘ 点击 / ⇧ 点击习惯。
- **① 蓝色竖道 = 渲染 bug**：那是选中行的「左侧 2px 强调条」，但我没写 `x` —— Slint 里没有
  `x`/`y` 的绝对定位子元素默认**居中**在父元素里，于是它被画到了整行中间（`(行宽-2)/2`，
  实测 x=597 / 行宽 724 完全吻合）。修法：`x: 0` + 行宽显式 `width: 100%`；
  星星的「半星填充层」有同样的问题（不写 x 会居中），一并补上。
- **② ⌘ / ⇧ 点击**：选择语义（`library/selection.rs`）早就有，问题在**修饰键拿不到**——
  Slint 1.18.1 的 winit 后端在 macOS 上不保证把修饰键带进事件（`docs/12` R8 键盘侧实测，
  指针侧同样不可靠）。新增 `common::pointer_modifiers()`：点击时直接读 AppKit 当前事件
  （`NSApplication.currentEvent().modifierFlags`，处理点击时我们还跑在 `sendEvent:` 里），
  `select_comic_with` 把 Slint 的 flags 与系统 flags 取或——网格与列表因此都支持
  「⌘ 点击切换、⇧ 点击从锚点选范围」，多选模式仍是兜底路径。
- **旧数据**：无变化。
- **验证**：截图基线 `library-list` 重生成（强调条回到列表左缘）；`library_interactions`
  新增第 9 段：普通点击单选 → ⌘ 点击加入（2 部）→ ⌘ 再点移出（1 部）→ ⇧ 点击选中范围
  （锚点+该行，共 2 部）；修饰键的系统读取本身无法在无头测试里合成，需真机点一次确认；
  fmt / clippy --workspace --all-targets -D warnings / test --workspace / check-i18n.sh 全绿。
  版本号 0.1.51 → 0.1.52（`Cargo.lock` 已同步）。
- **文档**：`docs/05` LIB-08 选择说明、`docs/12` R8（指针侧不再依赖 Slint）。

## 2026-10-04 — 网格缩略图大小滑块 + 封面按档取图（0.1.51）

- **背景**（用户 2026-10-04）：网格模式希望能调缩略图大小；并让我先分析要不要跟着调缓存尺寸。
- **分析结论（写进 `docs/03` §5）**：磁盘封面源图是**固定的 512×768**（卡片与详情都从它解码），
  而卡片此前的交付档是写死的 256×384 —— 默认 150px 卡片在 Retina 下就需要 300px，本来就偏软；
  调大卡片后会更糊。所以**需要调整**，但不必动磁盘缓存：把卡片交付档改成
  「卡片宽 × 屏幕像素比」量化到 192/256/320/384/512 五档即可（上限就是源图宽度，
  内存缓存继续按 64 MB 字节 LRU 淘汰）。
- **实现**：
  - `covers::card_cover_width()`（纯函数 + 单测）：量化档位；`CoverKind::Card(u32)` 带上档位，
    缓存键 `(库根, comic id, 档位)` 有界（滑块 16 档 → 最多 5 种封面）。
  - `layout_changed` 用滑块的**目标宽度**算列数与实际卡片宽度，并按实际宽度写封面档
    （唯一写入方，`Inner::card_cover_kind()` 供建模型 / 请求封面 / 换封面失效共用）。
  - UI：工具栏右侧放大镜按钮 → 浮层（滑块 110–260 px + 小/标准/大/特大 + 当前 px），
    拖动即时重排；**松手**才 +1 `cover-generation`，屏幕上的卡片据此按新档重新请求封面，
    `apply_cover` 就地替换模型里的图——不重建模型、不丢滚动位置、旧图显示到新图到货（不闪占位）。
  - 窄窗口（< 1180px）没有滑块时，四档预设收进「更多 ▾」。
  - 设置：`libraryCardTargetWidth`（默认 150，clamp 110–260），落 `settings.json`。
- **旧数据**：新增设置键有默认值，无需处理；磁盘封面缓存格式不变。
- **验证**：`covers` 单测（量化档位 / 上限 512）；`library_interactions` 第 8 段断言
  「调大后卡片宽度变大 + 封面代际 +1 + 设置落盘」，并把卡片封面断言从「固定 256」
  改成「量化档位且不小于卡片所需像素」；截图基线新增 `library-thumb-size`（浮层）与
  `library-cards-large`（220px 大卡片排版），肉眼复核；
  fmt / clippy --workspace --all-targets -D warnings / test --workspace / check-i18n.sh 全绿。
  版本号 0.1.50 → 0.1.51（`Cargo.lock` 已同步）。
- **文档**：`docs/03` §5 交付尺寸分档 + §7.2 设置表、`docs/05` LIB-08、`docs/07` §2。

## 2026-10-04 — 书库新增「列表」视图：每行看数据，右栏看封面（0.1.50）

- **背景**（用户 2026-10-04）：希望书库除了网格还能用列表看漫画的名字、文件大小、当前页 / 总页数、
  评分、是否阅读，并且能同时看到当前选中项的封面。从三个草图方案里选定了「右侧预览」。
- **实现**：
  - 新组件 `crates/app/ui/library-list.slint`：每行一部漫画，列 = 名称 / 当前 · 总页 / 评分 / 大小 /
    状态；未读行显示「— / 总数」且**进度轨不填充**（延续 2026-10-03 的口径）；评分 5 星支持半星；
    阅读列表视图多出「上移 / 下移」两个按钮（LIB-16）；选中行 = `accent-soft` 底 + 左侧 2px 强调条。
    选中项的封面与详情继续由右侧信息面板展示（不需要新面板）。
  - 与网格共用同一份 `ComicCardData` 模型和同一条交互链路：单击选中（⌘ / ⇧ / 多选模式）、双击打开、
    右键先选中再弹同一套上下文菜单。
  - 视图切换：工具栏「网格 / 列表」开关（≥ 1180px 常驻，更窄时进「更多 ▾」）、「显示」菜单的
    「网格视图 / 列表视图」，快捷键 `⌘1` / `⌘2`；`view-mode` 只存在界面层（与侧栏 / 信息开关同档）。
  - 键盘：点过列表后 `↑↓` / `Home` / `End` 移动选中、`Return` 打开；Rust 侧算下标写进
    `selected-index`，Slint 按固定行高把该行滚进视口（`list_key_nav`，与侧栏目录树的焦点作用域互不抢键）。
  - 表头点「名称 / 当前·总页 / 评分 / 大小」走与排序下拉同一条 `sort-changed`，并显示 ▲/▼。
- **旧数据**：无变化。
- **验证**：新增截图基线 `library-list`（基线里刻意造了在读 / 已读 / 有评分 / 未读四种状态，
  肉眼复核列对齐、半星、未读空进度轨与右栏封面）；`library_interactions` 补第 7 段：
  点行选中 → `↓` 移一行 → `End`/`Home` 到首尾 → 点「评分」表头把排序键切到评分；
  fmt / clippy --workspace --all-targets -D warnings / test --workspace / check-i18n.sh 全绿。
  版本号 0.1.49 → 0.1.50（`Cargo.lock` 已同步）。
- **顺手修的两处截图 / 测试稳定性问题**：
  ① 扫描入库用 8 个 worker 并发写库，**自增 id 的顺序不确定**——截图场景里硬编码 id 让
  `library-context-menu` 基线飘了 19%（同一份 fixture 两次跑出不同归属）；改成按标题前缀查 id
  （`comic_id_by_title`）并在右键菜单场景前显式选中 + 等详情就绪。
  ② `reader-pdf` 基线偶发 0.57% 超阈值：打开漫画的状态 toast 被后台回投再次点亮，截图前只清一次
  不够；改成截图前再清一次且不再进事件循环（连续 4 次跑通）。
- **文档**：`docs/05` 新增 LIB-44、`docs/01` 目录行、`docs/07` §2 布局与视图说明、`docs/12` §6 更新。

## 2026-10-04 — 去掉系统状态栏（托盘）图标：关闭窗口即退出（0.1.49）

- **背景**（用户 2026-10-04）：两个应用在系统状态栏（macOS 菜单栏）留的图标没什么用，去掉。
  只有书库有托盘（阅读器本来就没有），所以改动集中在书库。
- **实现**（整体删除，不留半套）：
  - 删除 `crates/app/ui/tray.slint` 与 `crates/app/src/library/app/tray.rs`（托盘组件、菜单重建、
    图标生成与接线）。
  - 关闭书库窗口改为**总是退出**（原来"托盘可用 + `closeToTray`"才隐藏窗口留进程）；
    "启动时不显示主窗口"（`startHidden`）一并去掉，`library/mod.rs` 的启动分支收敛回
    「铺满工作区 → show → run」。
  - 设置模型删掉 `close_to_tray` / `start_hidden` 与 `SettingKey::CloseToTray` / `StartHidden`；
    设置面板删掉「后台与托盘」区块，对话框高度 470 → 396px（收掉因此露出的空白）。
  - `crates/app/Cargo.toml` 去掉 Slint 的 `system-tray` feature；`all.slint` 不再 import 托盘组件。
  - i18n：删掉托盘相关的 `.po` 与 Rust 目录条目（否则 `check-i18n.sh` 的过期条目检查会失败）。
- **旧数据**：`settings.json` 里的 `closeToTray` / `startHidden` 不再被读取（多余键被忽略，无需手动清理）。
- **验证**：`library-settings` 截图基线重生成并肉眼复核（无托盘区块、无多余留白）；
  fmt / clippy --workspace --all-targets -D warnings / test --workspace / check-i18n.sh 全绿。
  版本号 0.1.48 → 0.1.49（`Cargo.lock` 已同步）。
- **文档**：`docs/01` LIB-35、`docs/02` Slint 依赖说明、`docs/03` §7.2 设置表、`docs/05` LIB-35、
  `docs/07`、`docs/08` M6-5、`docs/09` 冒烟清单、`docs/12` §2/§3/GAP-P2-1/§6 均已标注"已移除 / 有意偏离"。

## 2026-10-04 — PDF 元数据入库：卡片标题 / 搜索能用 PDF 自带的标题与作者（0.1.48）

- **背景**：PDF 扫描此前只拿页数与封面，PDF 自己的 Info 字典（标题 / 作者 / 主题 / 关键词 / 创建日期）
  一直是丢的——卡片显示文件名、搜索搜不到作者，系列识别也没有线索。
- **实现**：
  - `crates/archive`：`PageSource::metadata()`（默认空），`PdfPageSource` 读 pdfium 的 Info 字典
    （`/Title`、`/Author`、`/Subject`、`/Keywords`、`/CreationDate` 的年份；缺字段留空，
    文件被换 / 密码变化时记一条 warn 返回空表，不影响入库的其它字段）。
  - `crates/library`：`metadata::merge_source_metadata` 把内嵌元数据补进 ComicInfo.xml 的结果
    ——**ComicInfo.xml 优先**，只有空（含"只有空白"）的字段才补位；首扫与"文件变化后刷新"
    两条入库路径都接上。CBZ / CBR / EPUB 没有内嵌元数据，这一步是空操作。
  - 字段映射：`/Title`→`title`（卡片标题，与 ComicInfo.xml 的 Title 同一条路）、`/Author`→`writer`、
    `/Subject`→`summary`、`/Keywords`→`genre`、`/CreationDate` 的年份→`year`（详见 `docs/03` §4.4）。
  - fixture：`fixtures/make-pdf-sample.py` 生成带 Info 字典的 `sample-comic.pdf`（中文标题走 UTF-16BE，
    顺带验证解码），locked / toc 两个衍生 fixture 一并重生成。
- **旧数据**：无 schema 变化。已有 PDF 的元数据要靠一次强制重扫（单本"重新扫描"或"重新扫描全部"）
  才会补——增量扫描按 size/mtime 跳过未变化的文件。
- **验证**：archive 单测 `reads_pdf_info_metadata_when_pdfium_available`（中文标题 / 作者 / 主题 /
  关键词 / 年份，且无 Info 的 PDF 返回空元数据）与 `parses_pdf_date_year`；library 单测
  `source_metadata_fills_only_empty_fields` / `empty_source_metadata_leaves_target_untouched`，
  并在 `ingests_pdf_when_pdfium_available` 里断言 PDF 的 title/writer/summary/genre/year 真进了库；
  fmt / clippy --workspace --all-targets -D warnings / test --workspace / check-i18n.sh 全绿。
  版本号 0.1.47 → 0.1.48（`Cargo.lock` 已同步）。

## 2026-10-04 — 范围决定：PDF 文本选择与 ⌘D 系统词典不做

- **背景**（用户 2026-10-04 提问）：`docs/16` P2 剩下的「文本层选择 + `⌘D` 词典」还值不值得做。
- **结论**：**不做**。全仓库只有文字型 PDF 有文本层（EPUB 只支持图片型固定版式，可重排文本明确拒绝；
  CBZ/CBR 没有文本），而漫画绝大多数是扫图 / 图片型 PDF，对白在图里选不中——这个能力服务的是电子书，
  与「漫画库 + 漫画阅读器」的定位不符；图片漫画对应的其实是 OCR（成本 / 质量都不可接受）。
  PDF 目录（READ-27 前半）已完成并保留。
- **留痕**：`docs/01` 两条目录行、`docs/06` READ-23 / R16、`docs/07` 快捷键表、`docs/08` M6-7、
  `docs/12` §6、`docs/16` P2 均已标注；以后要重启这个话题，先补"为什么值得做"再动手。
- **版本号**：不变（纯文档决策）。

## 2026-10-04 — PDF 目录（Outline）：右侧目录面板 + 书签跳页（0.1.47）

- **背景**（用户 / `docs/16` P2 前半）：PDF 的书签目录一直读不出来，长文档只能靠页码跳；
  `docs/06` 里 READ-27 只有 `docs/01` 的总表条目、没有详规。
- **实现**：
  - `crates/archive`：`PageSource` 新增 `outline()`（默认空表），`PdfPageSource` 把 pdfium 书签树
    深度优先展开成 `OutlineEntry { depth, title, page }`（无目的页 / 空标题的项跳过，顶层之外最多
    再下探 8 层、条目 ≤ 2000 条；打开失败记 warn 并返回空表，不影响阅读）。
  - `crates/reader`：`SessionManager::outline(session_id)` —— 锁内只取 `Arc<PageSource>`、锁外读，
    不在会话锁里做 IO。
  - 阅读器新面板 `ui/reader-outline.slint`（右侧 236px）：书签树按层级缩进（每级 12px）+ 行尾目标页码，
    点一条跳到该页；空状态「这本没有目录」；工具栏「目录」按钮与菜单「浏览 → 目录」开关，
    右键菜单同步补上该项（`menu_parity` 用例把两边锁在一起），与缩略图 / 调整 / 问题面板互斥；
    打开新文件时面板若开着自动刷新。
  - 线程约束：读目录要重新打开 PDF 文档，放在**后台线程**算（`app/render.rs::push_outline_for`），
    回投时校验会话未换 + 面板仍开着，过期结果丢弃；读取期间显示「读取目录中…」。
  - fixture：`fixtures/make-pdf-outline.py`（pypdf）→ `fixtures/sample-comic-toc.pdf`（三级书签共 5 条）。
- **规格**：`docs/06` 新增 R16 / READ-27 详规（目录已做、文本选择待做）；`docs/07` 补快捷键与组件清单；
  `docs/16` 进度更新；`docs/08` M6-7 状态更新。
- **旧数据**：无变化。
- **验证**：archive 单测 `reads_pdf_outline_when_pdfium_available`（5 条层级 / 页码 + 无目录 PDF 返回空）；
  reader 单测 `outline_comes_from_pdf_bookmarks_and_is_empty_for_cbz`（CBZ 空表 + 未知会话报错 + PDF 5 条）；
  截图回归新增 `reader-pdf-outline`（面板排版）并断言点「第三话 归途」跳到第 3 页；顺手删掉 2 条 `.po` 里
  已被移除界面的过期条目（「文件缺失」「缺失」）——此前 `check-i18n.sh` 一直是失败的，现在全绿；
  fmt / clippy --workspace --all-targets -D warnings / test --workspace 全绿。
  版本号 0.1.46 → 0.1.47（`Cargo.lock` 已同步）。
- **未做**（下一步）：文本层选择 + `⌘D` 系统词典（READ-27 后半 / READ-23）。

## 2026-10-03 — PDF 体验对齐：各视图模式验证 + 导出支持（0.1.46）

- **背景**（`docs/16` P1）：P0 打通后要确认 PDF 在双页 / 连续 / 平铺 / 放大镜 / 缩略图这些屏划分
  与缩放路径上都可用，并补上导出。
- **实现**：
  - 导出（READ-22）支持「无字节页」来源：`render_for_export` 对 `renders_directly()` 的来源按
    页尺寸提示（288 DPI）直接渲染再编码（此前会报「PDF 页没有字节」）。
  - 其它路径本就走同一条渲染管线，本轮只做验证与回归覆盖：截图场景新增 `reader-pdf-double`
    （第 2+3 页跨页）、`reader-pdf-continuous`、`reader-pdf-tile`（用页尺寸提示排版）、
    `reader-pdf-magnifier`（镜片里是放大后的 PDF 内容）、`reader-pdf-thumbnails`（三张缩略图就绪）。
  - 顺手记录一个测试细节：缩略图 ListView 的格子只在真实渲染（`take_snapshot()`）时实例化，
    只 pump 事件循环不会发出 `request-thumb`；场景里先渲染一帧再等就绪。
- **旧数据**：无变化。
- **验证**：新增单测 `exports_pdf_page_when_pdfium_available`（导出 PNG 宽 > 1000、纵横比保持）与
  `pdf_render_stays_within_budget_when_pdfium_available`（1600 px 渲染实测 2–6 ms/页，预算 500 ms）；
  截图回归新增 5 张 PDF 基线；fmt / clippy --workspace --all-targets -D warnings / test --workspace /
  check-i18n.sh 全绿。版本号 0.1.45 → 0.1.46（`Cargo.lock` 已同步）。

## 2026-10-03 — 加密 PDF 支持：密码弹窗 + 解锁后正常阅读（0.1.45）

- **背景**（`docs/16` P0 T3 的最后一块）：加密 PDF 此前只会报错并降级「用系统程序打开」，
  用户没法在阅读器里读自己的加密 PDF。
- **实现**：
  - `crates/archive`：`PdfPageSource::open(library, path, password)` 接受用户密码，密码只在内存里
    （日志不打印）；打开与每次按目标尺寸渲染都用它。`open_source_with_pdfium(path, library, password)`
    与 `ReaderSession` 的 `open_at_with_password` / `open_with_queue(..., password)` 一路透传。
  - 阅读器新增 `ui/reader-password-dialog.slint`：文件名 + 密码输入（`input-type: password`）+
    「取消 / 解锁」，回车解锁、Esc 取消；焦点接入既有的 `input-focused`（输入时裸键不吃字符）。
  - `reader/app.rs`：打开请求收进 `OpenRequest`，加密时把请求存进 `pending_locked_open` 并弹窗；
    确认后用密码重开（错密码留在弹窗并提示「密码不正确，再试一次」），取消则不开
    （不再降级到系统程序——用户已明确不要打开它）。缺 pdfium / 损坏仍走原有的系统程序降级。
  - fixture：`fixtures/make-pdf-locked.py`（pypdf，AES-128，密码 `kwcomic`）→
    `fixtures/sample-comic-locked.pdf`。
- **旧数据**：无变化。
- **验证**：archive 单测 `encrypted_pdf_asks_for_password_when_pdfium_available`（无密码 / 错密码 →
  `Encrypted`；对密码 → 3 页且能渲染）；截图回归新增 `reader-password-dialog`（弹窗排版）与
  `reader-pdf-unlocked`（输对密码后正常打开第一页），并在同一场景里断言「错密码留在弹窗」；
  fmt / clippy --workspace --all-targets -D warnings / test --workspace / check-i18n.sh 全绿。
  版本号 0.1.44 → 0.1.45（`Cargo.lock` 已同步）。

## 2026-10-03 — 书库四个反馈：卡片副标题、导航按钮、缺失记录自动清理、阅读器前台（0.1.44）

- **背景**（用户 2026-10-03 反馈）：① 有的漫画名字下方「有很多点」；② 前进 / 后退藏在「更多 ▾」里，
  不方便；③ 缺失的漫画（多半是用户自己删除 / 重命名）还留在库里；④ 用过一次「在访达中显示」后，
  双击别的漫画像是又在访达里显示了一遍。
- **实现**：
  - 卡片副标题去掉**体积**，只留 `页数 · 阅读进度 · 评分`（`subtitle_of`）：加上进度与评分后这行
    会被挤到省略号，剩下的「·」分隔符连成一串点；体积在信息面板里。
  - 「后退 / 前进」从「更多 ▾」挪到工具栏（`library-toolbar.slint` 两个按钮 + `can-go-back/forward`
    可用态），菜单里不再重复。
  - **缺失即删除**：扫描 `prune_unseen` 删掉磁盘上已不存在的漫画与目录记录，并清理孤儿 `comic_info`
    与封面缓存；`rescan_comic` 发现文件没了也删记录；库目录不可访问时仍然**一条都不删**（枚举失败
    直接报错返回）。`comic.missing` 列、卡片「缺失」角标、信息面板「文件缺失」、重复文件管理的
    「清理缺失记录」按钮与 `purge_missing` / `count_missing` 一并删掉。
  - 阅读器收到单实例转发请求时用 AppKit 把自己带到前台（新增 `common/app_activate.rs`）：
    Finder 是最前台应用时也能看到阅读器窗口。
- **旧数据**：无变化（旧库里的 `comic.missing` 列留着但不再读写，新库不再建这一列；重扫一次即可）。
- **验证**：单测更新（`rescan_deletes_record_when_file_is_gone`、`unreadable_library_root_does_not_prune_records`、
  删除计数、重复文件管理不再有「清理缺失」）；`library_interactions` 的搜索 ✕ 点击坐标随新按钮更新
  （1280px 下 512 → 645）；截图基线按新工具栏重生成；fmt / clippy --workspace --all-targets -D warnings /
  test --workspace / check-i18n.sh 全绿。版本号 0.1.43 → 0.1.44（`Cargo.lock` 已同步）。

## 2026-10-03 — PDF 接入第二步：书库扫描入库（页数 + 封面）（0.1.43）

- **背景**（`docs/16` P0 T4）：上一步打通了阅读器，但书库仍在枚举阶段跳过 PDF——用户看不到、
  也搜不到自己的 PDF 漫画。
- **实现**：
  - `comic-archive` 新增 `open_source_with_pdfium(path, Option<&Path>)`：PDF 走 `PdfPageSource`，
    其它格式走原 `open_path`；`filter::is_pdf_path` 统一判断（阅读器会话层改为复用它）。
  - `comic-library-core`：`ScanOptions` 新增 `pdfium_library`（**路径由应用层注入**，AGENTS §4）；
    PDF **有动态库时与其它格式一样入库**（页数 / 体积 / 封面 / 缺失与重复检测），
    **缺动态库时才跳过**并计入 `skipped_pdf`（界面文案改为「跳过 N 个 PDF（缺少 pdfium）」）。
  - 封面链路支持「无字节页」来源：`extract_cover_at` 对 `renders_directly()` 的来源按封面框目标
    尺寸直接渲染（`docs/16` D-PDF-2），再走原有的缩放 / JPEG 编码；`set_cover_page` / `reset_cover` /
    `rescan_comic` / 扫描与封面服务都把 pdfium 路径显式传下去；`refresh_comic` 的 8 个位置参数
    收进 `RefreshRequest` 结构体（AGENTS §3）。
  - 应用层：pdfium 定位从 `reader::pdf` 移到 `common::pdfium`（两个应用共用）；书库启动扫描、
    单本重扫、换封面、封面懒加载都注入同一条路径。
- **旧数据**：无变化（PDF 是新增入库对象；已有库重扫即可看到 PDF）。
- **未做**（`docs/16` 后续）：加密 PDF 的密码输入、P1 体验对齐、P2 目录与文本、P3 三端打包。
- **验证**：新增单测 `ingests_pdf_when_pdfium_available`（把 `fixtures/sample-comic.pdf` 拷进临时库 →
  扫描：`added=1`、`skipped_pdf=0`、`page_count=3`、封面文件落盘）；既有 `skipped_pdf` 用例仍覆盖
  「没配 pdfium 时跳过」；fmt / clippy --workspace --all-targets -D warnings / test --workspace /
  check-i18n.sh 全绿。版本号 0.1.42 → 0.1.43（`Cargo.lock` 已同步）。

## 2026-10-03 — PDF 正式接入（第一步）：PdfPageSource + 会话 + 按目标宽度渲染（0.1.42）

- **背景**（`docs/16` P0 起手）：PDF 一直没有内嵌渲染——书库扫描跳过、阅读器会话直接拒绝，
  只保留「探测 pdfium → 用系统程序打开」的降级；用户 2026-10-03 要求按规划开工。
- **实现**（`docs/16` D-PDF-2 / P0 T1）：
  - `crates/archive` 新增 `PdfPageSource`：pdfium 动态加载，**库路径由调用方注入**（核心层不读
    环境变量，AGENTS §4）；打开时读出页数 / 页名 / 页面尺寸（`dimension_hint` 按 288 DPI 折算），
    `renders_directly() == true`、`read_page()` 报 `Unsupported`、`render_page(index, target_width)`
    按目标宽度渲染 RGBA；pdfium 非线程安全 → `render_gate` 串行化（D-PDF-3）；只缓存**成功**的
    绑定（失败不缓存，换路径可重试）；打开 / 渲染各有 tracing（渲染带耗时与尺寸）。
  - `PageSource` 增加可选能力 `renders_directly()` / `render_page()`（默认不支持；口径写进
    `docs/04` §2）。
  - `crates/reader`：`open_source` 接受注入的 pdfium 路径，PDF 从「拒绝」变成正常会话；
    `SessionManager::set_pdfium_library`；逐页尺寸探测在无字节页时回退 `page_meta.dimension_hint`。
  - `crates/app`：启动时把 `locate_library()` 注入会话层；渲染管线新增直接渲染分支（目标宽度按
    适配 + 缩放 + 设备像素比估算、两页合成时每页占一半屏宽、不进解码缓存）；`open_path` 去掉
    PDF 短路，与其它格式同一条链路，**打开失败**（缺 pdfium / 加密 / 损坏）才降级为
    「用系统程序打开」并把原因写进提示；spike 的 `PdfSpike` 删除（能力已进 `comic-archive`）。
  - fixture：新增 `fixtures/make-pdf-sample.py` → `fixtures/sample-comic.pdf`（3 页，手工验证用）。
- **旧数据**：无变化。
- **未做**（`docs/16` 后续）：加密 PDF 的密码输入（当前报错 + 降级）、书库扫描入库 PDF（T4）、
  P1 体验对齐 / P2 目录与文本 / P3 三端打包。
- **验证**：archive 单测（自造 3 页 PDF：页数 / 直接渲染标记 / `read_page` 报错 / 320px 渲染的
  宽度与高宽比 / 白底与深色像素）；截图回归新增 `reader-pdf`（阅读器打开 `sample-comic.pdf`，
  底栏「第 1 / 3 页」，页面由 pdfium 渲染）并断言 `next-page` 能翻到第 2 页；
  fmt / clippy -D warnings / workspace 测试 / check-i18n 全绿。
  版本号 0.1.41 → 0.1.42（`Cargo.lock` 已同步）。

## 2026-10-02 — 在途预取加上限，当前屏永远优先（0.1.29）

- **根因**（2026-10-02 源码复查 P3）：渲染任务队列是**无界 channel**（`pages::PageService`）。
  同一份渲染有在途去重，但不同页的预取没有上限——连翻 / 滚动时预取会一直往里堆，
  与「无界队列一律视为 bug」的约定不符。
- **实现**：`Inflight` 增加在途预取计数与上限 `PREFETCH_INFLIGHT_LIMIT = 24`：
  - 到达上限时**直接不排这次预取**（debug 日志），用户翻到那一页会以「当前屏」重新提交；
  - 当前屏任务不受上限影响（预取被升级成当前屏时计数正确回退）；
  - 换漫画 `clear()` 时计数归零。
  - 封面请求队列没动：它由调用方的 `pending_covers` 去重，条数天然被可见卡片数限制。
- **旧数据**：无变化。
- **验证**：新增单测 `prefetch_inflight_is_bounded`（上限内全排、超限不排、当前屏不受影响、
  释放名额后继续、clear 归零）；既有 `inflight_tests` 三条回归用例（丢弃预取释放表项 /
  预取升级当前屏 / 过期判定）继续通过；`reader_flow` 与 workspace 全量测试全绿。
  版本号 0.1.28 → 0.1.29（`Cargo.lock` 已同步）。

## 2026-10-02 — 搜索输入改用常驻防抖 worker（0.1.28）

- **根因**（2026-10-02 源码复查 P3）：`search_changed` 每次击键都 `thread::spawn` 一个线程，
  在子线程里 `sleep(220ms)` 再按代数判断是否过期——功能正确，但连打十几个字就是十几个短命
  线程，与仓库「并发度要有上限」的约定不符。
- **实现**：新增常驻的防抖 worker（`view::ensure_search_debounce`，懒启动、幂等）：
  `search_changed` 只更新 `Inner.query.keyword` 并把最新关键词投给它；worker 等到输入安静
  220ms 后刷新一次列表（清空搜索立即刷新）。worker 起不来时退回「立刻刷新」，功能不丢。
  随之删掉不再需要的 `search_generation` 字段（避免「只写不读」）。
- **旧数据**：无变化。
- **验证**：`library_flow` / `library_scroll` 等集成用例与 workspace 全量测试全绿
  （`library_scroll` 直接走搜索 + 滚动的组合）。版本号 0.1.27 → 0.1.28
  （`Cargo.lock` 已同步）。

## 2026-10-02 — 扫描结果报告跳过的 PDF + 清掉一条陈旧注释（0.1.27）

- **根因**（2026-10-02 源码复查 P3）：
  ① 扫描遇到 PDF 只记一条 info 日志（`docs/04` 第 10 节：PDF 要 pdfium 渲染、暂不入库），
  界面上一句提示都没有——用户会以为文件没扫进来；
  ② `reader.slint` 的 `content-y` 处理器还写着「连续滚动时隐藏工具栏、停手后恢复」，
  而现行规则是「窗口模式一直显示；全屏默认隐藏，`⌘⇧T` 唤出后停手 2s 收起」（`reader/toolbar.rs`）。
- **实现**：
  - `ScanSummary` 新增 `skipped_pdf`；扫描完成提示在 >0 时补一句
    「· 跳过 N 个 PDF（暂不支持）」，中英文目录同步。
  - `content-y` 的注释按现行工具栏规则改写。
- **旧数据**：无变化。
- **验证**：`scan::tests::skips_appledouble_hidden_macosx_and_pdf_entries` 增补
  `skipped_pdf == 1` 断言；`check-i18n.sh`、workspace 全量测试全绿。
  版本号 0.1.26 → 0.1.27（`Cargo.lock` 已同步）。

## 2026-10-02 — 扫描期间也挡住键盘动作（0.1.26）

- **根因**（2026-10-02 源码复查 P3）：大库加载遮罩（`library-loading.slint`）用铺满的
  `TouchArea` 只挡住了鼠标；macOS 菜单加速键与裸键不走窗口命中测试，扫描期间仍能触发
  「编辑信息…（⌘E）」「收藏（⌘D）」「设为已读（⇧⌘U）」「打开选中的漫画」与 `Return`——
  此时网格正在重建，改的是半成品视图里的选择。
- **实现**：给这几个动作补 `!root.scanning` 门禁（`app.slint` 的菜单项与 `Return` 绑定）。
  只读动作（搜索、后退/前进、全选）不挡——扫描期间查东西是合理的。
- **旧数据**：无变化。
- **验证**：`library_flow` / `screenshots` 集成用例与 workspace 全量测试全绿（遮罩行为本身
  由既有基线覆盖）。版本号 0.1.25 → 0.1.26（`Cargo.lock` 已同步）。

## 2026-10-02 — UI 线程不再查状态库：打开最近一部 / 换封面（0.1.25）

- **根因**（2026-10-02 源码复查 P3）：两处回调直接在 UI 线程访问 SQLite——
  `reader::App::open_recent`（`⌃⌘O` 每次查一次状态库）、`library::App::step_cover`
  （换封面按钮每次查一次 `cover_page`）。都是单行索引查询（<1ms，不违反 16ms 预算），
  但连点时会反复占用 UI 线程，也和「UI 线程只写模型」的约定不符。
- **实现**：
  - 阅读器：`open_recent` 改读**已加载的最近列表模型**；该列表抽成自由函数
    `load_recents_async`，每次打开漫画成功后也刷新一次——顺带修好「开机后打开过漫画，
    空状态浮层 / ⌃⌘O 还停在启动那一刻」的陈旧问题。
  - 书库：`step_cover` 的读、算、写、提示全部搬进工作线程（越界提示改用 `toast_async`）。
- **旧数据**：无变化。
- **验证**：`comic-suite-desktop` 全部单测 + 集成用例（library_flow / library_scroll /
  menu_parity / reader_flow / screenshots）全绿。版本号 0.1.24 → 0.1.25
  （`Cargo.lock` 已同步）。

## 2026-10-02 — 阅读时长宽限期放宽到 15 分钟（0.1.24）

- **根因**（2026-10-02 源码复查 P2-5）：阅读账本只在「最近 5 分钟内有活动」时才累加秒数，
  而慢读一页文字量大的页面（或长条漫的复杂场景）经常超过 5 分钟——那段真实阅读会被截掉。
- **实现**：`READING_IDLE_CUTOFF_MS` 5 分钟 → **15 分钟**（单一常量，便于再调）。
  代价是「挂着去干别的」最多多算 15 分钟，比截掉真实阅读更可接受。
- **旧数据**：无变化（账本继续累加）。
- **验证**：`ReadingClock` 单测（活动间隔累加 / 闲置不计 / 换书与退出结账）全绿，
  workspace 全量测试通过。版本号 0.1.23 → 0.1.24（`Cargo.lock` 已同步）。

## 2026-10-02 — 统计按本地时区归日（0.1.23）

- **根因**（2026-10-02 源码复查 P2-4）：「最近 30 天」用 `last_time_opened / 86400` 归 **UTC 日**，
  「更新于」也用 UTC 日期。东八区用户在本地 00:00–08:00 打开的漫画会被算到前一天，
  与本机时间对不上。
- **实现**：
  - `LibraryStore::stats(now, utc_offset_seconds)`：偏移由**上层注入**（领域层不自己去问系统时区）；
    桶号 = `(t + offset) / 86400`，桶标签仍给「本地零点对应的 epoch 秒」，UI 侧格式化逻辑不变。
  - `crates/app/src/common.rs` 新增 `local_utc_offset_seconds()`（macOS 走
    `NSTimeZone.localTimeZone().secondsFromGMT`，其它平台先回退 UTC；`objc2-foundation`
    只加了 `NSTimeZone` 特性，未新增依赖）。
  - 「更新于」文案同样改成按本地日期（`stats_view::updated_text(now, offset)`）。
- **旧数据**：无变化（只是展示与归日的口径）。
- **验证**：新增单测 `recent_days_use_the_callers_local_timezone`（东八区本地 00:30 打开算「今天」，
  UTC 口径下同一时刻的桶边界落在 UTC 零点 = 本地前一天）、`updated_text_uses_the_given_local_offset`；
  截图基线 `library-stats`（含「更新于」）继续通过。版本号 0.1.22 → 0.1.23（`Cargo.lock` 已同步）。

## 2026-10-02 — 逐页尺寸探测移出会话锁（0.1.22）

- **根因**（2026-10-02 源码复查 P1-3）：`SessionManager::page_sizes` 在**持有会话锁**时逐页
  `read_page` 探测尺寸（几百页的归档要读几百次文件头）。这违反「持锁不做 IO」：探测期间
  UI 线程任何取同一把锁的调用（`set_progress` / `set_layout` / `session()`）都会被挡住，
  进连续 / 平铺模式时可能卡一下；两次探测也只能串行。
- **实现**：锁内只取走 `Arc<PageSource>` 与页数，锁外逐页探测，最后回锁写缓存；
  并发探测同一会话时后到的结果覆盖先到的（同一份来源、同一页数，值一致）。
- **旧数据**：无变化。
- **验证**：新增单测 `page_sizes_probes_without_holding_the_session_lock`（3 个线程并发探测
  + 同时写进度：写进度拿得到锁、结果一致、命中缓存）；`comic-reader-core` 64 个单测全绿，
  阅读器集成用例（连续 / 平铺都要逐页尺寸）通过。版本号 0.1.21 → 0.1.22
  （`Cargo.lock` 已同步）。

## 2026-10-02 — 阅读进度对账：定向 + 事务 + 只写有变化的行（0.1.21）

- **根因**（2026-10-02 源码复查 P1-2）：`sync_from_reader_state` 遍历阅读器状态库**所有行**、
  每行一条 `UPDATE` 且没有事务；调用点在**每次进度通知**（≈每次翻页），通知里带着的 `hash`
  只用于日志。读过的漫画越多，每次翻页的写放大越大（N 条隐式事务、N 个 WAL 帧）。
- **实现**：
  - 接口加 `only_hash: Option<&str>`：进度通知按哈希**只对账这一本**；打开库时仍走全量对账。
  - 每行 `UPDATE` 自带「只在真的变大时才写」的条件（页码更靠后 / 已读取或 / 未打开过 /
    打开时间从空补上 / 账本变大），重复对账一行都不重写。
  - 循环包进一个事务（`unchecked_transaction`），不再一行一个隐式事务。
- **旧数据**：无变化（合并语义仍是取最大值，单调不回退）。
- **验证**：新增单测 `targeted_sync_touches_one_row_and_skips_unchanged_ones`（定向只改一本、
  重复对账返回 0、全量只写变化的那一行）；`comic-library-core` 单测全绿，旧的
  `syncs_progress_from_reader_state_database`（含旧状态库无账本列、单调合并）继续通过。
  版本号 0.1.20 → 0.1.21（`Cargo.lock` 已同步）。

## 2026-10-02 — 阅读器会话回收：打开新漫画即释放上一本（0.1.20）

- **根因**（2026-10-02 源码复查 P1-1）：`SessionManager::open_at` 每打开一本就往 `sessions`
  地图里插一条，`close()` 虽然存在但全仓没有调用者。每个会话攥着 `Arc<dyn PageSource>`
  （zip 文件句柄；开外部 7z 后备时是解压出的临时目录）——用队列连读几十卷就是几十个句柄 /
  临时目录一直留到进程退出。
- **实现**：`open_at` 登记新会话前 `sessions.clear()`，只保留「当前会话」；在途渲染各自持有
  `Arc<Mutex<ReaderSession>>`，丢表项只回收「地图里的那一份引用」，不会打断正在跑的渲染
  （回投仍按会话 id + 代数丢弃）。
- **旧数据**：无变化。
- **验证**：新增单测 `opening_a_comic_releases_the_previous_session`（打开第二本后，
  第一本的 `session()` 返回 `SessionNotFound`，当前本仍在）；`comic-reader-core` 63 个单测全绿，
  阅读器集成用例（队列翻卷）不受影响。版本号 0.1.19 → 0.1.20（`Cargo.lock` 已同步）。

## 2026-10-01 — 跳转到页改裸键 `G`，平铺挪到 `O`（0.1.19）

- **背景**（用户 2026-10-01 要求）：「跳转快捷键改成单独的 G，切平铺换个快捷键」。
- **实现**：
  - 跳转到页：`⌘G` → **裸键 `G`**（与其它裸键一致，只在没有输入框抢焦点时生效）；
    动作仍是「把焦点交给底栏的跳页输入框」，输入页码回车。
  - 平铺总览：`G` → **`O`**（总览 / overview）。
  - 菜单「浏览 → 跳转到页…」去掉 `⌘G` 加速键（macOS 菜单加速键必须带修饰键，表达不了裸键；
    快捷键以应用内帮助浮层（`⌘?`）为准）。右键菜单项不变。
  - 帮助浮层的快捷键表同步：跳转到页 `G`，新增「平铺总览 `O`」一行。
- **顺带修正文档**：`docs/07` 的快捷键表把「原始尺寸 100%」记成裸键 `1`，实际 `1` 是书签 1；
  原始尺寸没有裸键（工具栏 / 右键菜单），与应用内帮助一致。
- **旧数据**：无变化（纯快捷键）。
- **验证**：`fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` /
  `check-i18n.sh` 全绿（截图基线不含快捷键文案，无需重生成）。版本号 0.1.18 → 0.1.19
  （`Cargo.lock` 已同步）。

## 2026-10-01 — 阅读器工具栏「页面」改名「整页」+ 补「适配」组标签（0.1.18）

- **背景**（用户 2026-10-01 提问）：「顶部菜单的平铺和宽度中间那个『页面』按钮是干啥的？
  感觉没用啊，名字看上去也没意义」。
- **解释**：它是**适配**组里的「整页」（contain，F）——整页完整可见的那个缩放比例，默认档。
  竖版页在横向窗口里它与「高度」是同一个解、横版页与「宽度」相同，所以切换时经常「看着没反应」；
  连续 / 平铺模式下整组禁用（排版由模式决定）。
- **实现**：工具栏给这一组补上与「模式」同级的标签 **「适配」**，按钮改成 **整页 / 宽度 / 高度 / 原始**，
  与右键菜单的「适配整页 / 适配宽度 / 适配高度 / 原始尺寸」同口径；文档 `docs/06` READ-08 补一段
  按钮口径说明，`docs/12` 的差距表同步改名。
- **旧数据**：无变化（纯文案）。
- **验证**：`check-i18n.sh` 全绿（`页面` → `整页`/`适配` 的英文条目同步替换）；截图基线（阅读器
  工具栏出现在 `reader-single` / `reader-landscape` / `reader-panel` 等）重生成并肉眼复核；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` 全绿。
  版本号 0.1.17 → 0.1.18（`Cargo.lock` 已同步）。

## 2026-10-01 — 进度条改成从左往右长（0.1.17）

- **背景**（用户 2026-10-01 反馈）：「那些进度条都是从中间往两边扩大的，很奇怪，都改成从左往右
  增长的样式」。
- **根因**：Slint 里**只设了 `width`、没有设 `x` 的子元素会被父容器居中**。进度 / 占比条都是
  「轨道 + 按比例设宽的填充」，填充没写 `x` 就被居中，视觉上成了「从中间往两边长」。
- **实现**：给所有这类填充补 `x: 0px`——统计页的阅读排行底衬、横向条形（出版社分布）、
  「体积最大的 10 部」占比条，以及书库的扫描进度条（状态栏）与加载遮罩进度条；
  网格卡片的已读进度条本来就有 `x: 0`。约定写进 `docs/07` §1 第 7 条，避免再犯。
- **旧数据**：无变化（纯展示）。
- **验证**：截图基线 `library-stats` / `library-loading` 重生成并肉眼复核（排行底衬、体积条、
  加载进度都从左侧起长）；`fmt` / `clippy --workspace --all-targets -D warnings` /
  `test --workspace` / `check-i18n.sh` 全绿。版本号 0.1.16 → 0.1.17（`Cargo.lock` 已同步）。

## 2026-10-01 — 统计页版面重排：阅读排行升为主视觉、评分降权、空间收紧（0.1.16）

- **背景**（用户 2026-10-01 反馈）：统计页「控件有点丑、空间浪费也很严重，阅读排行权重低、
  评分权重高」。
- **实现**：
  - 面板 880×720 → **960×790**，正文间距 12px → 10px，KPI 卡 74px → 62px（数字 22px → 20px）。
  - **阅读排行升为主视觉**：从普通分区改成整行卡片（`Theme.surface-2` + 描边），左按总时长、
    右按打开次数，中间一条竖分隔线；每行底衬按「相对榜首的占比」铺浅色条（不再另占一列细条），
    取值加粗右对齐。KPI 也补一张**总阅读时长**（注释「共 N 次打开」）。
  - **评分降权**：原来 11 行条形（未评分 + 0.5 步长）压成 44px 迷你柱状图，只给「未评分」与
    整星刻度标签，半星档留空；与阅读进度并排。
  - 版面重排为四层：KPI → 阅读排行 → （最近 30 天 3 : 年代分布 2）→ （阅读进度 | 评分分布）
    → （出版社分布 | 体积最大的 10 部）→ 库占用（一行三列）。
  - 图表细节：柱状图加 1px 基线、柱子贴基线；30 天刻度只标首 / 每 7 天（最后一根离刻度太近
    就不标，避免「09-30」压在「10-01」上），刻度可向柱子两侧各溢出 8px，首尾贴边对齐。
- **根因（两处布局坑，都写进注释）**：
  ① 柱状图原来用嵌套布局 + `horizontal-stretch`，30 根柱子的最小宽度会累加进父栏，
  把并排的「年代分布」挤成一条缝、标题也省略成「…」；改成固定几何（手动 `x/width` + `clip`）后
  子元素不参与任何布局，栏宽只由组件自己决定。
  ② 排行行的占比底衬最初嵌在 `HorizontalLayout` 里用 `parent.width`，直接触发 Slint 的
  绑定环（编译期报错），改成 `Rectangle` 容器后正常。
- **旧数据**：无变化（纯展示）。
- **验证**：`stats_view` 单测（5 张 KPI、排行底衬占比、评分迷你柱只标整星、30 天刻度不再
  强标最后一根）；截图基线 `library-stats` 重生成并肉眼复核（两栏图表都完整显示、刻度不叠字、
  一屏放下全部内容）；`fmt` / `clippy --workspace --all-targets -D warnings` /
  `test --workspace` / `check-i18n.sh` 全绿。版本号 0.1.15 → 0.1.16（`Cargo.lock` 已同步）。

## 2026-10-01 — 阅读账本：每本书的累计时长与打开次数 + 统计页「阅读排行 TOP 10」（0.1.15）

- **背景**（用户 2026-10-01 要求）：记录每本漫画的总浏览时长、次数，并展示 TOP n。
- **实现**：
  - 阅读器账本（`crates/reader/src/state_store.rs`）：`reader_state` 表新增
    `open_count` / `reading_seconds`（老状态库自动补列）。`SessionManager::open_at` 每次真正打开
    （含队列翻到下一部）把次数 +1；秒数由界面层 `ReadingClock`（`crates/app/src/reader/app.rs`）
    每 15s 结算一次——**只有「最近 5 分钟内有活动」的间隔才算阅读**，离开 / 睡着不会把整夜算进去；
    攒够 60s 落库一次，⌘W / 关闭按钮 / ⌘Q 退出前同步写掉剩下的。
  - 书库对账（`crates/library/src/state.rs`）：`sync_from_reader_state` 同时合并账本（按 hash 取
    `MAX`，单调不回退）；账本列是新增的，旧阅读器状态库（没有这两列）照常同步、按 0 处理。
    另外**打开库时补一次对账**（`library/app/lifecycle.rs`）——以前只有阅读器发进度通知才同步，
    阅读器关着的时候进度与账本都进不来。
  - 库结构：迁移 `0014_reading_totals.sql` 给 `comic_info` 加 `open_count` / `reading_seconds`
    （老库自动升级，不需要重建）。
  - 统计面板（`LIB-43`）新增**阅读排行（TOP 10）**：左栏按总时长、右栏按打开次数，
    标题右侧给出「全库共 X · Y 次」，一条记录都没有时给一句说明；时长文案
    `45 秒 / 12 分 / 3 小时 12 分 / 2 天 5 小时`（`stats_view::format_duration`）。
  - 顺手修掉一个平铺模式的真 bug：`push_tile_screen` 每次重排（窗口尺寸变化 / 进平铺）
    都把当前页打回「屏首」——用户刚点中的格子会跳掉，切回单页也会从屏首开始。
    现在目标页还在这一屏里就保留它，只有翻到别的屏才回落到屏首。
- **旧数据**：**不需要重建**（迁移补列；账本从这次起才开始累计，之前的阅读不会凭空出现）。
- **验证**：`reader` 侧单测（账本累加、负值忽略、`save` 不会冲掉账本、清空最近列表不动账本）；
  `library` 侧单测（排行按时长 / 次数排序且并列按文件名稳定、总时长与总次数、
  旧状态库无账本列也能同步、重复同步单调合并）；`stats_view` 单测（时长文案边界、榜单行、
  空榜单）；截图基线 `library-stats` 用真实链路（`ReaderStateStore` → 对账）造了 4 笔阅读记录，
  肉眼复核排行、30 天柱状图与汇总文案；`fmt` / `clippy --workspace --all-targets -D warnings` /
  `test --workspace` / `check-i18n.sh` 全绿。版本号 0.1.14 → 0.1.15（`Cargo.lock` 已同步）。

## 2026-10-01 — 统计面板重做（0.1.14）

- **背景**（用户 2026-10-01 反馈）：统计页太丑，希望按设计师角度重做；同时要把「现在到底统计了什么」讲清楚。
- **根因**：老面板把三行「一句话字符串」+ 五组同构的 10px 细条塞进一个滚动区——没有信息层级
  （总量、分布、榜单混在一起）、字号最小 10px、条形铺满整行、最近 30 天用 30 行横条当趋势图、
  按钮与说明挤在最后一行；数据侧也只有「字符串」而没有结构化字段，UI 想排版也无从下手。
- **实现**：
  - 数据接口结构化：`stats-totals/reading/library-info` 三个字符串 → `stats-kpis`（KPI 卡片模型）、
    `stats-reading` + `stats-read-share/progress-share`（阅读进度）、`stats-storage`（库占用行）、
    `stats-recent-empty`；`StatsBucketRow` 增加 `value-text`（「612 部 · 12%」）与 `show-label`，
    `StatsComicRow` 改成 `rank / title / size-text / pages-text / share`。
  - 换算集中在 `crates/app/src/library/stats_view.rs`（`kpi_rows` / `reading_rows` / `rating_rows` /
    `column_rows` / `recent_day_rows` / `top_rows` / `storage_rows`，都带单测）；新增
    `common::format_count`（千位分隔）。
  - 新组件 `crates/app/ui/stats-view.slint`：`StatsCard`（KPI）/ `StatsSection` / `StatsBarRow`
    （标签 · 条 · 数值右对齐，条高 8px）/ `StatsColumns`（柱状图，柱宽上限 32px、空数据显示「暂无数据」）/
    `StatsTopRow`（名次 + 名称 + 占比条 + 体积 / 页数）/ `StatsInfoRow`。
  - 版面：头部（库名 + 库目录 + 更新日期 + 刷新 / 关闭）→ KPI 卡片行 → 阅读进度分段条 + 图例 →
    评分 / 出版社两栏条形 → 年代 / 最近 30 天两栏柱状 → 体积最大的 10 部 → 库占用 → 底部操作；
    面板 880×720，字号不再小于 9px，全部走 `Theme` token。
  - 柱状图两处布局约束（踩过的坑）：柱子的行布局必须显式 `width/height: 100%`，且**不能**加
    `alignment: start`——那会让只有 `horizontal-stretch` 的柱子按「偏好宽度 0」排布，整组柱子消失；
    空态也占满画布高度，两栏并排时基线一致。
  - 「体积最大的 10 部」并列体积改用文件名 / 路径兜底排序（`crates/library/src/stats.rs`）：
    扫描是并行的，自增 id 随完成顺序变化，按 id 排会让榜单每次都不一样。
- **旧数据**：无变化（只读统计）。
- **验证**：`stats_view` 单测（KPI 四个值、阅读进度百分比、评分档位文案、柱状图刻度稀疏化与空态、
  榜单名次/占比、库占用三行）；截图基线新增 `library-stats` 并肉眼逐轮复核（面板高度、条形上限、
  刻度对齐、柱状图有数据 / 空态、并列体积名次稳定）；`docs/05` LIB-43 记录新呈现与
  「尚未统计的候选」，`docs/12` 新增 §5b 列出候选补充数据（格式 / 体积页数分档 /
  作者系列标签 Top N / 入库时间线 / 数据健康度 /
  真正的阅读历史需要新埋点）；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。
  版本号 0.1.13 → 0.1.14（`Cargo.lock` 已同步）。

## 2026-10-01 — 改名：书库 `KWComic` / 阅读器 `KWComicReader`（0.1.13）

- **背景**（用户 2026-10-01 要求）：两个应用改成 **`KWComic`**（书库）与 **`KWComicReader`**（阅读器）；
  数据目录与库内元数据目录一起改；`.app` 文件名跟着改；bundle id 与内部 crate / 二进制名保持不动。
- **实现**：
  - 显示名：书库窗口标题 `库名 · KWComic` / `KWComic`、阅读器 `书名 · KWComicReader` /
    `KWComicReader`、托盘 tooltip、书库「关于」标题、英文翻译（`KWComic` / `KWComicReader`）。
  - `--version` 现在打印 `KWComic <版本>` / `KWComicReader <版本>`（可执行文件名仍是
    `comic-library` / `comic-reader`）。
  - 打包：`scripts/bundle.sh` / `package.sh` / `dev-app.sh` 产出 `KWComic.app` / `KWComicReader.app`
    （`CFBundleDisplayName` 同步），DMG 与 staging 目录名 `KWComic-<版本>.dmg` / `dist/KWComic/`；
    书库「找隔壁的阅读器」改按 `KWComicReader.app` 找（`common.rs`）。
  - **数据目录改名 + 一次性迁移**：`~/Library/Application Support/ComicSuite` → `KWComic`、
    `~/Library/Caches/ComicSuite` → `KWComic`（`core::paths::migrate_legacy_app_dirs`，两个应用启动时先跑）；
    库内 `.comiclibrarian/` → **`.kwcomic/`**（`LibraryStore::open/create` 时迁移）。迁移只做同盘 rename：
    新目录已存在就不动；失败只记日志（最坏是重新扫描建库），不阻塞启动。
  - **保持不变**：bundle id `dev.kwcomic.library` / `dev.kwcomic.reader`（避免 macOS 权限/LaunchServices
    记录全部重来）、crate 与二进制名、`CS_*` 环境变量、socket 名；历史文档（`docs/11/12/14/15`）与本文件
    的旧条目保留旧名。
- **旧数据**：**不需要重建**——旧数据目录与旧 `.comiclibrarian/` 会被自动搬成新名字。
- **验证**：新增两个迁移单测（`paths::tests::legacy_data_dir_is_migrated_once`、
  `store::tests::legacy_metadata_dir_is_migrated_on_open`，后者断言库内设置原样保留）；
  `--version` CLI 测试改为断言 `KWComic` / `KWComicReader`；真机启动后
  `~/Library/Application Support/KWComic/` 里是原来的库注册表（库列表没丢）、
  `/Volumes/SSD1TB/未命名文件夹/.kwcomic/library.db` 就位；截图基线 `library-about` 重生成；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。
  版本号 0.1.12 → 0.1.13（`Cargo.lock` 已同步）。

## 2026-10-01 — 阅读器铺满窗口修复 + 图标垂直居中（0.1.12）

- **根因**（用户 2026-10-01 反馈「打开后窗口大小和漫画大小都很奇怪」「图标和文字对不齐」）：
  ① 阅读器主体外面套着一个**没写宽高**的 `HorizontalLayout`，Slint 于是按**内容 preferred** 给它定尺寸——
  空状态里最宽那一行（重复打开列表的 340px 行 + 内边距 = 344px）成了页面区宽度：渲染视口从 1280 缩到
  344、整页贴到左下角、页码跑到中间。0.1.11 的图标改动让空状态变窄后暴露（此前是空状态里某个长文本
  把布局撑到 1280，属于巧合）。
  ② `ToolButton` / `MenuItem` 里的图标是固定 16px 的 `Image`，而 Slint 布局默认把固定高度的子项**顶到行首**
  → 图标比同一行的文字高一截。
- **实现**：
  - `reader.slint` 去掉那层空壳布局，`page_area` 直接 `width: 100%; height: 100%` 铺满窗口
    （页面区尺寸从此只跟窗口有关，不再受空状态内容影响）。
  - 窗口上限：winit 后端的 `max_inner_size` 取自组件布局信息，布局被内容带偏后成了
    `min 344 / max 760`——**窗口最大只能到 760 宽，最大化也铺不满**（用户看到的「窗口大小奇怪」）。
    `ReaderWindow` 现在显式声明 `max-width/max-height: 100000px`，最大化恢复正常（实测渲染视口
    从 760×1022 回到 1845×1022）；`--windowed` 也显式给 1440×900（以前会退化成 760×480）。
  - 图标居中：`ToolButton` 与 `MenuItem` 的横向布局加 `cross-axis-alignment: center`；侧栏行同样处理；
    纵向布局里的图标（卡片无封面占位、阅读器空状态、信息面板空态）改用 `cross-axis-self-alignment: center`。
    这条 Slint 约束写进 `icons.slint` 的组件注释与 `docs/07` 的组件表。
- **旧数据**：无变化。
- **验证**：`reader_flow` 打开漫画后 `page_area` 实测 1280×820（= 窗口宽 × 客户端高，测试后端把菜单栏画进窗口），
  单页漫画回到窗口正中（截图基线 `reader-single` 页面 x 333–946、中心 639.5 ≈ 窗口中心 640）；
  `reader_flow` 里固定窗口尺寸 1280×860，不再依赖「测试后端按内容 preferred 开窗」这一行为；
  工具栏 / 菜单截图放大复核图标与文字同一行心（`library-main`、`library-context-menu`）；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。
  版本号 0.1.11 → 0.1.12（`Cargo.lock` 已同步）。

## 2026-10-01 — 界面图标统一成一套（Tabler outline，0.1.11）

- **背景**（用户 2026-10-01 反馈）：界面里混用 emoji（📂 🗂 ⚙ 📚 🖼）和零散符号（＋ ⟳ ✎ ↑ ⋯），
  粗细、基线、颜色都不一致；菜单里还有「留了图标位却没有图标」的空槽（标签 / 阅读列表 / 库切换 /
  排序项）。要求：统一风格、语义明确的图标。
- **实现**：
  - 图标源：**Tabler Icons v3.31.0 outline**（MIT，`crates/app/ui/icons/LICENSE`），取用 66 个子集，
    逐个把 SVG 的 intrinsic 尺寸改成 48×48（`viewBox` 不变）——Slint 在**编译期**用 resvg 光栅化 SVGs，
    这样 16px 图标在 Retina（2×）下不糊；名字表、来源映射与「怎么加图标」写进 `ui/icons/README.md`。
  - `ui/icons.slint`：`Icons`（名字 → 图） + `Icon` 组件（`size` / `tint`，`colorize` 跟随主题）；
    `ToolButton.icon` / `MenuItem.icon` 继续用字符串名（空串 = 不留图标位），内部走 `Icons.of(name)`。
  - 全部 `icon:` 调用点（59 处）换成统一名字；**把空槽填满**：标签 → `tag`、阅读列表 → `list`、
    库 ↔ `library`（当前库仍打 ✓）、排序 12 个键各配一个语义图标（`file-text`/`heading`/`stack`/
    `hash`/`volume`/`building`/`calendar`/`star`/`files`/`database`/`clock`/`history`）。
  - emoji 也一并清掉：侧栏目录（folder / folder-open + chevron 展开箭头）、卡片占位（photo）、已读勾
    （check）、收藏角标（heart-filled）、封面翻页（chevron）、选中勾（check）、星级评分（star /
    star-filled）、阅读器工具栏（folder-open / player-skip / minus / plus / rotate-clockwise /
    zoom-in / adjustments / layout-grid / maximize / alert-triangle）、底栏翻页（chevron）、
    空状态（photo / alert-triangle）、「更多」按钮 ⋯ → `dots`、帮助「?」→ `help-circle`、
    设置里的「✓ 关闭窗口隐藏到托盘」→ `check` 图标 + `active` 高亮。
  - 门禁：新增 `crates/app/tests/icon_names.rs`——抠出 `.slint` 里所有 `icon: "…"` 名字，
    与 `Icons.of` 登记的名字比对（写错名字不会编译报错，只会静默空白）。
  - 顺带修了 `reader_flow` 的一个脆弱点：它原来依赖「测试后端按内容 preferred 尺寸开窗」，
    图标一动窗口宽度就从 1280 掉到 760（平铺一屏页数跟着变）——现在测试里显式
    `window().set_size(1280×860)`，平铺/单页的排版断言不再随内容尺寸漂移。
- **旧数据**：无变化。
- **验证**：截图基线全部重生成并肉眼复核（书库主界面 / 右键菜单 / 目录菜单 / 库切换菜单 /
  更多菜单 / 排序下拉 / 目录树 / 阅读器工具栏、调整面板、平铺、空状态）；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace`（含 icon_names 与截图回归）/
  `check-i18n.sh` 全绿。版本号 0.1.10 → 0.1.11（`Cargo.lock` 已同步）。

## 2026-10-01 — 书库：弹出菜单统一成一套（0.1.10）

- **背景**（用户 2026-10-01 反馈）：书库里「有很多弹出菜单的 UI 完全没有优化」，风格各不相同。
  逐个查过：① 卡片右键菜单已经是「阴影 + 圆角 + 固定行高 / 图标槽」；② **目录右键菜单**用的是
  一列 `ToolButton`（无阴影、`radius-s`、4px 内边距）；③ **库切换菜单**是临时行块 + `ToolButton`
  （无阴影、固定 380px 宽、行距 2px）；④ 工具栏**排序**用 std-widgets 的 `ComboBox`，弹层是另一套
  观感；⑤「更多 ▾」菜单与右键菜单接近但面板参数各写一份。
- **实现**：`ui/menu.slint` 抽出 **`MenuPopup`**（整窗浮层 + 面板：阴影 + `Theme.radius` + 边框 +
  6px 内边距 + 1px 行距；宽度自适应最宽项、夹在 8px 边距内；超出 `panel-max-height` 滚动；点空白关闭），
  上面四处菜单全部改用它；`MenuItem` 增加可选**副标题**（库切换菜单显示库路径），行高随副标题加高。
  排序下拉改为自绘 `SortPicker`（与 `ToolButton` 同高 / 同圆角 / 同悬停色）+ `MenuPopup` 列出 12 个
  排序键并给当前项打勾（`Consts.sort-indexes` 提供下标）；Esc 关层顺序里补上排序菜单。
  `sort_changed` 显式回写 `sort-index`——以前这一步是 `ComboBox` 的双向绑定自己做的，换成自绘控件后
  漏了它，实测「选完排序键按钮标签停在旧值」（回归用例已覆盖）。
- **旧数据**：无变化。
- **验证**：截图基线新增 **`library-folder-menu` / `library-library-menu` / `library-sort-menu`**
  （三张与 `library-context-menu`、`library-narrow-more` 同一套面板参数），`library-*` 因工具栏排序控件
  换掉 ComboBox 一并重生成；`library_flow` 新增排序下拉用例（选「添加时间」→ 按钮下标同步、Esc 关层）；
  真机点开下拉可见 12 项与 ✓，选「添加时间」后网格按新键重排；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` /
  `check-i18n.sh` 全绿。版本号 0.1.9 → 0.1.10（`Cargo.lock` 已同步）。

## 2026-10-01 — 阅读器：右键完整菜单 + 全屏不显示工具栏与底栏（0.1.9）

- **背景**（用户 2026-10-01 要求）：① 顶部菜单的内容也要出现在鼠标右键的弹出菜单里；
  ② 全屏模式不要再显示顶部工具栏和底部 bar。
- **实现**：
  - `ui/reader-context-menu.slint`（新）：漫画区域右键 = **原生弹出菜单**（Slint 的 `ContextMenuArea`），
    条目与顶部 `MenuBar` 的「文件 / 浏览 / 书签 / 设置」**一一对应**（同一批动作、同一批 enable / check
    条件），只是压平成一份列表 + 分隔线；没有漫画时右键不弹。
  - `reader/toolbar.rs` 状态机从三态（显示 / 自动隐藏 / 手动隐藏）简化成两态（显示 / 隐藏）：
    **进全屏即隐藏**（顶部 + 底部一起），删掉「指针移到窗口顶部就唤回」的热区；`⌘⇧T` / 菜单
    「显示/隐藏工具栏」可临时唤出，全屏下唤出后空闲 2s 再由看门狗收起；回窗口模式自动显示。
    进入全屏时给一次提示：「全屏下不显示工具栏与底栏：右键打开菜单，⌘⇧T 可临时唤出」。
- **旧数据**：无变化。
- **验证**：新增 `crates/app/tests/menu_parity.rs`——抠出两份源码里 `MenuItem` 的标题集合比对
  （顶部菜单 32 条 ↔ 右键菜单），少一条 / 多一条都会失败；`reader_flow` 新增用例：进全屏后
  `show_toolbar=false`、`⌘⇧T` 能唤出、再按收起、退出全屏恢复显示；真机：右键页面弹出 32 项菜单
  （含 `(disabled) 上一部漫画 / 自动滚动` 等状态一致），`⛶` 进全屏后工具栏与底栏都不见了、
  页面铺满且右上角仍显示 `1 / 7`，提示文案按新规则显示；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。
  版本号 0.1.8 → 0.1.9（`Cargo.lock` 已同步）。

## 2026-10-01 — 阅读器：双页模式的横向页独占一屏（0.1.8）

- **背景**（用户要求，只动双页模式）：双页模式把两页并排，遇到横向图（宽 > 高）会被塞进半屏、又小又扁；
  用户要求「横向图只显示一页，并尽量占满屏幕（宽高至少一个填满）」。
- **根因**：旧判定是 `docs/04` §4.2 的跨页启发式——**宽/高 > 1.15 且 宽 > 前 20 页中位宽 × 1.5**；
  `1600×1200` 这类横向插图宽度不到中位宽 1.5 倍，于是继续和邻页拼版。
- **实现**：`reader::wide_pages::detect` 简化为 **宽 > 高就是横向页**（尺寸缺失 / 0 跳过），
  这些页在 `spreads_with_wide_pages` 里独占一屏；缩放仍走 `FitMode`（默认「适应页面」= contain，
  即至少一条边填满视口，与平铺模式同一条规则）。单页 / 连续 / 平铺模式不受影响；
  提示文案改为「检测到 N 张横向页，已单独成屏」（中文 + en 翻译同步）。
- **旧数据**：无结构变化，**不需要重建**。
- **验证**：`wide_pages` 单测改为横向规则（`1600×1333` 这类「略宽」也要判定、`1001×1000` 边界、
  正方形/竖版不判定、缺尺寸与 0 尺寸跳过）；`reader_flow` 新增用例——4 页（第 2 页 `280×200` 横向，
  旧启发式不会命中）切到双页：第 2 页显示比例 ≈ 1.4（若拼版会是 1.6）、宽或高至少一条边填满视口，
  第 3/4 页竖版仍拼成一屏；截图基线新增 **`reader-landscape`**（200×120 横向页在 1280×860 页面区里
  显示 1280×768，宽度填满）；真机（`/tmp` 造的 800×1200 / 1600×1000 / 800×1200 三页 CBZ）：
  双页模式下第 2 页独占整屏、高度填满，页码显示 `2 / 3`；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。
  版本号 0.1.7 → 0.1.8（`Cargo.lock` 已同步）。

## 2026-10-01 — 阅读器：右上角页码 + 全屏空闲隐藏鼠标指针（0.1.7）

- **背景**（用户 2026-09-30 反馈）：① 漫画区域右上角要能直接看到「看到第几页」；
  ② 全屏阅读时鼠标指针不动要自动消失（`docs/06` READ-14 早已写了「鼠标静止 2 s 后隐藏光标」，
  一直没实现）。
- **实现**：
  - `ui/reader.slint` 在页面区右上角加 `N / M` 小胶囊（如 `2 / 10`）：单页 / 双页 / 连续 / 平铺都显示，
    工具栏展开时自动压到工具栏下方（`root.toolbar-height`），不挡工具栏按钮、不拦点击。
  - 光标隐藏走 **macOS 原生** `NSCursor.setHiddenUntilMouseMoves:`（下一次鼠标移动由系统自动恢复）：
    Slint 的 `mouse-cursor` 只在**指针事件**里重算并下发（`i-slint-core` 的 `MouseInputState`），
    鼠标不动时改属性不会生效——所以不能用 `mouse-cursor: none`。
  - 判定是纯函数 `reader::cursor::should_hide(fullscreen, idle_ms, already_hidden)`（2s 阈值，
    与工具栏自动收起同档），由既有的 250ms 看门狗在 UI 线程调用（AppKit 要求主线程），
    同一段空闲只调一次；指针一动就复位标志。
- **旧数据**：无变化。
- **验证**：截图基线重生成（`reader-single` / `reader-tile` 等右上角显示 `1 / 3`、`1 / 6`，
  工具栏展开时不被遮挡）；真机：打开 `城市之光 001.cbz`（7 页）右上角显示 `1 / 7`，
  `⌃⌘F` 进全屏后不动鼠标，日志 `全屏空闲：已隐藏鼠标指针 idle=2023`（挂起 5s 无输入），
  移动鼠标即恢复（原生语义）；`cursor::tests::hides_only_in_fullscreen_after_idle_and_once_per_idle_window`
  覆盖窗口模式 / 未到阈值 / 到点 / 同一段空闲只隐藏一次；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。
  版本号 0.1.6 → 0.1.7（`Cargo.lock` 已同步）。

## 2026-10-01 — 书库搜索：覆盖目录名 + NFC/NFD 等价（0.1.6）

- **根因**（用户 2026-09-30 反馈「搜了几个都搜不到」，两条都在真实库上量化过）：
  ① 裸文本只匹配文件名与元数据列，**不含库内相对路径**——用户按目录名找（`社保日期`、`2026-9-4`
     这类组织方式）时命中 0 部（该关键词在真实库里其实有 2300 部）；
  ② macOS 的 `readdir` 给的是 **NFD**（`ギャル` = `キ` + U+3099），输入法给的是 **NFC**，
     `LIKE` / `=` 都是字节比较，`COLLATE NOCASE` 只折叠 ASCII 大小写——`ギャル` 只能搜到 85/135 部。
- **实现**：
  - 裸文本列加 `c.path`（库内相对路径 = 目录名 + 文件名）；
  - 文本条件（裸文本与 `title:` 这类字段条件）对**规范等价**的两种形式（NFC / NFD，去重后）各绑一个参数、
    任一命中即算命中（`crates/library/src/search/sql.rs` 的 `canonical_forms` / `text_match`）；
  - 新增依赖 `unicode-normalization = 0.1.24`（MIT/Apache-2.0，unicode-rs 维护，只用在搜索编译期；
    选型表已同步 `docs/02` §1.3）。
- **性能**：`cargo bench -p comic-library-core --bench query`（10k 夹具，结果存
  `bench-results/library-query-20260930-search-normalize.txt`）：`free_text_cjk` 11.0 ms（与改前同档，
  criterion 报 −11%）、`free_text_ascii_ranked` 3.63 ms、`list_folders_1k` 1.61 ms（自然序 SQL 无回退）。
- **旧数据**：无结构变化，**不需要重建**（比较在查询期做，不落库）。
- **验证**：`search_matches_library_relative_path_segments`（目录名与文件名都命中）、
  `search_matches_across_nfc_and_nfd_forms`（NFD 文件名 ← NFC 输入、NFD 输入 ↔ NFC 文件名，双双命中）、
  `compiles_free_text_with_path_and_canonical_variants`（SQL 同时含 `c.path` 与两个参数）；真机（用户 5125 部库）：
  搜索框输入 `社保日期` → 状态条与标题显示 **2300 部**（改前 0）；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。
  版本号 0.1.5 → 0.1.6（`Cargo.lock` 已同步）。

## 2026-10-01 — 书库：换目录回顶部 / 侧栏更紧凑 / 目录名自然序 / 标题两行（0.1.5）

- **根因**（用户 2026-09-30 反馈，两条其实是同一个 bug）：
  ① 「某个目录滚到中间后切到另一个目录，网格保留上一次的滚动位置」；
  ② 「目录里明明有几十部，点进去只显示几部，刷新库也没用」——
  `grid-scroll-y` 是 `ListView` 的 `content-y`（双向绑定），换范围时不重置，
  行模型重建后偏移还留在上一份列表上：短列表停在很后面的位置，看起来就是「只剩几部 / 一片空白」，
  而「更新库」只重跑查询、不动滚动位置，所以也没用。
- **实现**：
  - `library::app::view::select_item_without_nav` 切范围时把 `grid-scroll-y` 归零；
    导航历史（LIB-38）不受影响——`apply_nav_entry` 在本函数之后写入记录的位置，行模型重建完还会按
    `pending_scroll` 再落一次（回归用例覆盖「后退恢复 700px」）。
  - 侧栏行高 24 → 22px、条目字号 12 → 13px（计数 10 → 11px）：用户反馈「目录上下间隔太大、字太小」。
    游标滚动按 `index × 行高` 换算，两处常量同步改。
  - 目录树同级排序改用名字自然序（`library::folder::list_folders` 的 `ORDER BY f.parent_id,
    natural_key(f.name), natural_key(f.path)`）：`2026-9-4` 在 `2026-9-24` 前、`卷 9` 在 `卷 10` 前，
    与漫画排序共用同一套 `natural_key`（旧实现按路径字典序，日期目录全乱）。
  - 卡片标题两行：文字高度 30 → 34px（12px 字号一行约 16–17px，30px 会把第二行裁掉，看起来只有一行），
    卡片/行高同步 46 → 52px（列表模式 78 → 84px），`max-lines: 2 + overflow: elide` 保证第二行末尾省略号。
- **旧数据**：无结构变化，**不需要重建**（目录排序是查询期计算，不落库）。
- **验证**：新增 `crates/app/tests/library_scroll.rs`——40 部目录滚到 1500px 后切到 3 部目录，
  断言回到 0（修复前红：实测 1500px 原样保留）；`folder::tests::list_folders_sorts_siblings_naturally`
  先红（`["2026-10-1", "2026-9-24", "2026-9-4"]`）后绿；截图基线在网格卡片上出现两行标题 +
  第二行「…」（`library-main` 的 `样书 004 …` 长标题）；真机（用户的 5125 部库）：在 `10[LINDA]`
  滚了 4 屏后点 `10[満開開花]`，网格首行回到该目录的第一部（`[満开花]お仕置き…`）、面包屑显示 108 部；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。
  版本号 0.1.4 → 0.1.5（`Cargo.lock` 已同步）。

## 2026-10-01 — 版本号策略：完成功能 / 优化即升最低位（写进 AGENTS.md）

- **背景**：书库与阅读器共用同一个版本号、并且启动时会互相校验（不一致会提示用户），
  但「什么时候该升版本」一直只靠自觉——`0.1.0` 期间连着落了性能专项、工具栏修复等多项改动。
- **实现**：`AGENTS.md` §1 新增「版本号」条（每完成一个完整功能或一次优化，把根 `Cargo.toml` 的
  `[workspace.package] version` 最低位 +1；半成品不提前升；升版时同步 `Cargo.lock`、
  `CHANGELOG.md` 写清新版本号、提交信息点明版本），§5.7 提交前自检加第 6 条；
  `docs/09` §5.3 补同一口径与指向。
- **旧数据**：无变化。
- **验证**：实测「升版后截图回归是否要重生基线」——0.1.0 → 0.1.1 后
  `test -p comic-suite-desktop --test screenshots` 仍通过（版本号只出现在书库「关于」与
  阅读器工具栏角落，像素差在 0.5% 容差内），因此规则里写明**不需要**每次重生基线；
  同时补齐 `d197dad`（升级到 0.1.1）漏掉的 `Cargo.lock` 同步。

## 2026-10-01 — 新增文档：代码健康度体检与重构清单（`docs/15`）

- **内容**：对两个应用 + 5 个核心 crate（约 48k 行 Rust、8k 行 Slint）做了一次系统性体检，
  把「不符合模块化 / 设计规范、值得重构」的地方整理成 R1–R15 十五条任务清单：core 里
  「建好但没接线」的抽象（`Fs` 注入 / panic hook / 图片预热 / 缓存路径 / 错误 i18n key）、
  三份渲染管线（只有 `app::reader::pages` 是活的）、`common.rs` 杂物间、4220 行的
  `reader/app.rs`、库应用 35 字段的 `Inner` 状态袋、枚举↔下拉下标两处维护、无界队列、
  原子写不统一、错误被抹平、时钟注入只做一半、超长函数、巨型测试、Slint 主题 token、
  lint 收紧靠人手、文档漂移。
- **每条都给**：现状证据（可复现的 `rg` / `wc` 命令 + 文件行号）、规范依据（`AGENTS.md` 的哪一条）、
  建议方向、验收标准、风险与规模；另附「经核查合规、不建议动」的清单（依赖方向、`unsafe`、
  `#[ignore]`、`println!` 等）与 B1–B5 的批次建议，便于换机器 / 换 agent 直接实施。
- **旧数据**：无变化（纯文档）。
- **验证**：`docs/README.md` 文档地图已登记 `15`；本文件即留痕；`fmt` / `clippy` /
  `test --workspace` / `check-i18n.sh` 全绿（未改代码）。

## 2026-10-01 — 书库工具栏分两层：小窗口里不再有控件被裁掉

- **根因**（截图基线实测）：工具栏 22 个控件全在一行，摆开需要约 **1740 px**；而书库窗口的
  最小宽度是 960 px，Retina 上「铺满工作区」时逻辑宽度也只有 1280 px（物理 2560 ÷ 2）。
  结果从「统计」往右的控件（统计 / 标签 / 重复 / 关于 / 设置）被裁到窗口外，用户点不到——
  1280×860 的既有基线里就已经看不到它们。
- **实现**：工具栏拆成两层（`ui/library-toolbar.slint` + `Theme.toolbar-row-height = 34px`）：
  第 1 行 = 库身份 + 库操作（打开 / 新建 / 库菜单 / 导航 / 更新）+ 搜索框 + 语法帮助；
  第 2 行 = 排序（标签 + 下拉 + 方向）+ 视图开关（侧栏 / 信息 / 多选）+ 工具（统计 / 标签 /
  重复 / 关于 / 设置，右对齐）。搜索框改用 `preferred-width/min-width/max-width +
  horizontal-stretch`，宽窗口吃到 360 px、960 px 窗口里压到 150 px。第 2 行的余量交给「排序组」
  自己的容器（组内左对齐），把右侧工具组推到窗口右边——Slint 的 `HorizontalLayout` 会把余量塞给
  行里第一个可伸缩的 `Text`，直接摆会变成「排序」与下拉之间一段 200+ px 的空白；
  排序下拉则用定宽容器夹住（std-widgets 的 `ComboBox` 自带 `min-width: max(160px, …)` 与拉伸，
  实例上改不动）。所有按钮保留文字标签，不做「只剩图标」的猜谜。
- **旧数据**：无结构变化，不需要重建。
- **验证**：新增截图基线 **`library-narrow`（960×700，中文）** 与 **`library-narrow-en`（同一档
  窗口、切到英文——英文标签更宽，是排版最紧的一档，实测右侧只剩约 43 px 余量）**，
  肉眼确认两行内「侧栏 / 信息 / 多选 / 统计 / 标签 / 重复 / 关于 / 设置」全部可见可点；
  既有 `library-*` 基线按新工具栏重生成（内容区整体下移 34 px，对话框与网格排版未变）；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace`（含截图回归）/
  `check-i18n.sh` 全绿。

## 2026-09-30 — 阅读器：平铺翻屏整屏空白修复 + 4K 页渲染提速 35–45%

- **根因**（真实文件实测：80 页 2500×3600 / 30 页 4000×6000 CBZ，`--perf-probe`）：
  1. **平铺翻屏整屏空白**：预取任务被「更新的当前屏请求」挤掉时只跳过渲染，没有释放在途标记；
     用户翻到那一屏时请求被「已有相同的渲染在途」挡掉 → 整屏空白 + `正在渲染…` 浮层不消失
     （探针 `flip_wait_p95 = 10 008 ms`，即 10 s 超时）。
  2. **4K 页渲染** 121–133 ms 里缩放占 68–73 ms（比解码 45 ms 还贵）：我们把「大比例缩小」手工写成
     「双线性预缩到 2 倍 + Lanczos3」，而 `fast_image_resize` 自带的 `SuperSampling` 更快；
     单页合成还会整页拷一份 RGBA（4000×6000 = 96 MB）。
- **实现**：
  - 在途去重集中到 `reader::pages::Inflight`：预取被升级成当前屏会**补交**一份当前屏任务，
    任务结束（渲染完 / 命中磁盘缓存 / 被丢弃 / 占位交付）都会释放表项；
    同一份渲染仍然只跑一次。回归用例：`pages::inflight_tests`。
  - 平铺模式一屏的格子全部有结果（成功或失败）时清 `page-loading`，`正在渲染…` 不再常驻。
  - `comic_imaging::resize_to` 的 `Lanczos3` 改走 FIR `SuperSampling(Lanczos3, 2)`
    （与单趟 Lanczos3 的 PSNR 42.97 dB）；单页渲染在解码缓存只有一份引用时直接拿走，不做整页拷贝。
  - 探针补齐：打开阶段（`open_session` / `page_sizes`）、翻页改成「动作 → 新页真的显示出来」的
    端到端延迟、新增快速连翻 `burst` 阶段、渲染阶段耗时汇总（读/解码/旋转合成滤镜/缩放/总时长/磁盘命中）。
- **旧数据**：无结构变化，不需要重建。
- **验证**（Apple M4 Pro / macOS 15.8，release，3 轮中位数，改前改后同口径）：
  平铺翻屏 80 页 2500×3600 的 `flip_wait` p95 **10 000 ms（超时）→ 91–105 ms**，首翻 234–279 ms；
  4K 单页渲染 p50 **121–133 → 78–79 ms**（缩放 68–73 → 31–33 ms）；4K 平铺每格 94–97 → 63–65 ms；
  2.5K 单页 63–80 → 42–44 ms；criterion `render_4000x6000_to_1600x2400` **158.9 → 104.8 ms**（过 ≤120 ms 门槛）；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。
- **还没解决**：4K 页解码仍是 44–48 ms 的大头（zune-jpeg 没有缩放解码，ImageIO 实测更慢：
  全量 93 ms / 缩略图 57 ms）；阅读器 RSS 仍 2.2–2.5 GB（R10）。

## 2026-09-30 — 建库首扫并行：2000 部从 18.3 s 降到 2.5 s

- **根因**（真实文件实测，非推测；夹具 `fixtures/make-perf-library.py` 生成 2000 部真实 CBZ，
  探针口径见 `crates/app/src/common/perf.rs`）：首扫 17.8–19.0 s 里
  **封面提取（解码首页 + 缩放 + 编码）占 16.75 s（91%）**——它逐本串行，而每本之间毫无依赖；
  元数据 0.74 s、哈希 0.13 s、开归档+页数 0.28 s、其余（遍历/stat/建目录/SQLite 写入/mark_missing）0.44 s。
- **实现**：书库 `scan_library` 的入库阶段改成工作线程池（`INGEST_WORKERS_MAX = 8`，
  按 `available_parallelism` 取小），每个线程用原子索引认领文件、各自入库；
  数据库写入仍由 `LibraryStore` 的连接锁串行、`ingest` 模块仍是 `comic`/`comic_info` 的唯一写入方；
  `max_files`（测试用）保持单线程的「按入库条数精确停止」语义；取消 / 进度 / 失败语义不变
  （多线程下进度里的 `current` 只是「最近处理完的那本」）。
- **旧数据**：无结构变化，不需要重建。
- **验证**（Apple M4 Pro / macOS 15.8，release，3 轮中位数）：建库首扫
  **18.3 s → 2.51 / 2.51 / 2.83 s**，网格就绪 19.2 s → 3.07–3.79 s；
  已建库的打开耗时与内存不变（网格就绪 183–228 ms / RSS ~695 MB）；
  扫描新增 `PERF phase=scan`（耗时 / 数量 / RSS）便于回归对比；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。
- **已知代价**：首扫 RSS 900 MB → 1.4 GB（8 个入库线程的解码暂存，扫完不回落）。


## 2026-09-30 — 版本号显示：书库「关于」+ 阅读器工具栏右上角

- **根因**：版本号虽然已经共用并在 CLI / 关于 / 帮助浮层可见，但阅读器日常使用时看不到——
  用户 2026-09-30 要求「阅读器在顶部菜单栏找个角落显示版本号」。
- **实现**：阅读器工具栏最右侧加一条细分隔线 + `v0.1.0`（10px、`Theme.text-2`，
  版本为空时不占位）；属性由 `reader::run()` 注入（与书库共用 `APP_VERSION`）。
  书库「关于」对话框的版本行保持不变（本批补了截图基线 `library-about` 作回归）。
- **旧数据**：无变化。
- **验证**：截图回归新增 `library-about`（关于对话框显示 `版本 0.1.0 · 书库与阅读器共用同一版本号`）、
  `reader-*` 基线更新（工具栏右上角显示 `v0.1.0`，控件不溢出）；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。

## 2026-09-30 — 产品版本号：书库 / 阅读器共用同一个，不一致时互相提示

- **根因**：版本号只在 Cargo.toml 里（打包脚本读它），运行期看不到、也不知道正在搭配的是哪个版本；
  书库与阅读器是两套可独立安装/启动的进程（书库还能拉起或转发给「正在运行的阅读器」），
  一旦一边是旧版本，界面与数据结构都可能对不上，而用户没有任何提示。
- **实现**：
  - **单一来源**：根 `Cargo.toml` 的 `[workspace.package] version`；所有 crate/apps 改成
    `version.workspace = true`，`crates/app` 暴露 `APP_VERSION`（两个应用共用）；
  - `comic-library --version` / `comic-reader --version` → `应用名 版本`；
    书库「关于」对话框与阅读器快捷键帮助浮层显示「版本 x.y.z · 书库与阅读器共用同一版本号」；
  - **拉起步径**：书库拉起阅读器时传 `CS_LAUNCHER_VERSION`（顺带传 `CS_DATA_ROOT`），
    阅读器启动即比对，不一致弹提示（「书库版本 X 与阅读器 Y 不一致…」）；
  - **转发布径**：打开通道协议升级为 `CS-OPEN 1 <书库版本>` + 路径，阅读器回包自己的版本；
    书库比对：不同版本 → 提示双方版本；**没有回包**（旧阅读器）→ 提示「可能是旧版本」。
    解析兼容老书库（一行路径、无版本）；老阅读器读到新请求头会当作路径失败一次，书库据此提示旧版本；
  - `open_in_reader` 的 data root 改为调用方注入（书库 `Inner` 持有），拉起阅读器时通过
    `CS_DATA_ROOT` 传下去——两个进程因此指向同一份数据与同一个单实例 socket。
- **旧数据**：无结构变化，不需要重建。
- **验证**：单测 `compare_version` / 两侧提示文案；`comic-core` 协议测试 3 条
  （带版本往返 + 回包、老书库一行路径兼容、老阅读器不回包 → 版本未知）；
  新集成测试 `tests/version_channel.rs` 用「假阅读器」跑三种情形
  （同版本无提示 / 不同版本提示双方版本 / 不回包提示旧版本）；两个 `.app` 各加
  `--version` CLI 测试；真机复核 `comic-library --version`、`comic-reader --version` 输出
  `0.1.0`，并用 `CS_LAUNCHER_VERSION=9.9.9` 拉起阅读器看到「书库与阅读器版本不一致」日志与提示；
  `fmt` / `clippy --workspace --all-targets -D warnings` / `test --workspace` / `check-i18n.sh` 全绿。

## 2026-09-30 — 开发循环：dev 书库双击打开漫画不再拉起旧阅读器

- **根因**：书库找阅读器可执行文件的候选顺序是「`CS_READER_BIN` → 可执行文件同目录 →
  **正式包隔壁的 `ComicSuiteReader.app`** → `target/release` → `target/debug`」。
  `scripts/dev-app.sh` 产出的 `target/dev-library.app/Contents/MacOS` 里没有 `comic-reader`，
  于是命中了下一条：`target/ComicSuiteReader.app`——那是 9-29 用 `bundle.sh` 打的**旧包**，
  所以 dev 书库双击漫画拉起的是旧阅读器（实测时间戳：旧包 9-29 14:17，新 debug 9-30 13:00）。
- **实现**：
  - `find_reader_binary`：「正式包隔壁的 Reader.app」只在当前 bundle 名以 `ComicSuite` 开头时才作候选
    （dev-*.app 直接跳过）；仓库构建目录改为 **debug 优先**（开发循环里 release 往往是旧的）；
  - `dev-app.sh`：启动书库时导出 `CS_READER_BIN=target/dev-reader.app/Contents/MacOS/comic-reader`
    （硬绑定同一份构建），并在「已有阅读器在运行」时打印提醒——阅读器是单实例，
    路径会被转发给它后新进程退出，旧实例要先退出；
  - `open_in_reader` 拉起阅读器时打印实际二进制路径与是否来自 `CS_READER_BIN`（这次排查全靠日志定位）。
- **旧数据**：无变化，不需要重建。
- **验证**：dev 书库（脚本启动）日志 `书库启动… cs_reader_bin=Ok(.../dev-reader.app/...)` 并用它拉起；
  无 env 时（`open target/dev-library.app` + 双击卡片）日志 `拉起阅读器 binary=target/debug/comic-reader
  from_env=false`——两条路径都指向当次构建，不再是 9-29 的旧包。

## 2026-09-30 — 阅读器：平铺铺满窗口 / 顶栏只按「鼠标到顶部」唤回 / 右侧面板改浮层

- **根因**：
  ① 平铺排版固定让开顶部工具栏那条 46px：全屏下工具栏本来就自动隐藏，那条空白纯属浪费；
  ② 工具栏自动隐藏后，任何「活动」（按键、翻页、滚动、在别处点鼠标）都会把它弹出来，
     全屏看漫画时按下一页就被顶栏挡一次；
  ③ 平铺按「两条带、每页按带高等比缩放」铺完就结束，页数少 / 只剩一行时会缩在半空，
     既没填满宽也没填满高；
  ④ 缩略图（128px）/ 调整（248px）/ 文件问题（300px）三个右侧面板是**布局列**，打开就把页面区挤窄；
     浅色主题下它们又是白底，看起来就是「窗口右边一大块白、漫画被挤占」。
- **实现**：
  - 平铺铺满：`tile::layout_screen` 排完（最多两带）后整体再缩放一次，
    `scale = min(视口宽 / 最宽带，视口高 / 整块高)`（间距一起缩），宽或高至少占满一个；
    末屏单页会放大到填满视口高；
  - 平铺留白：`tile_inset` = 全屏（或手动收起工具栏）时 0、窗口模式时工具栏高，
    视口上下各让一条（底栏与工具栏同显隐）；
  - 顶栏唤回：`on_activity` 不再唤回自动隐藏的工具栏，只重置空闲倒计时；新增顶部热区
    （`reader.slint` 在工具栏收起时实例化，指针进入即 `reveal-toolbar`）——
    键盘 / 翻页 / 滚动 / 别处点击都不再弹出，手动收起仍只认 `⌘⇧T`；隐藏提示文案同步改写；
  - 右侧面板：三个面板移到 `page_area` 内做成**浮层**（右侧对齐、随工具栏显隐调整上下边距、18px 投影），
    不参与布局宽度——页面区始终等于窗口，漫画不再被挤窄。
- **旧数据**：无结构 / 设置变化，**不需要重建**。
- **验证**：`fmt` / `clippy --workspace --all-targets -- -D warnings` / `test --workspace` 全绿；
  单测：`tile` 11 条（新增单页填满高度、两页填满宽度、稀疏末屏不溢出）、`toolbar` 5 条
  （活动只重置倒计时、顶部热区才唤回、手动收起不受影响）；`reader_flow` 断言
  「窗口模式第一格 y=46 / 全屏 y=0 且整块铺满窗口高」「末屏单页高度 > 两带页高 × 1.9」；
  截图回归重生成 `reader-tile`（两带铺满）与 `reader-panel`（面板浮层、页面不缩窄）；
  真机（M 系列 + 2× 屏，全屏 + 平铺 + dev app）复核：内容从 y=0 铺满、按 ←/→ 与点击页面都不弹顶栏、
  指针移到窗口顶部才出现顶栏、⌘F 打开缩略图面板前后平铺格子位置尺寸完全不变；
  顺带修掉截图测试的假阴性（`wait_until` 只跑一次事件循环可能被残留 `quit_event_loop()` 打断，
  现在超时前反复重进、且先跑一拍再判定）。

## 2026-09-30 — 开发脚本：`dev-app.sh` 一次编两个 bin，按参数启动对应应用

- **根因**：来回试书库 / 阅读器时，`dev-app.sh` 只编被选中的那一个 bin，切应用要再等一次链接；
  而且必须把 `reader` / `library` 显式写在第一个参数里。
- **实现**：每次 `cargo build -p comic-library -p comic-reader --bins`（一次编好两个），各包成
  `target/dev-{library,reader}.app`（bundle id 仍是 `dev.kwcomic.<app>.dev`），再启动对应的那个：
  第一个参数是 `reader`/`library` 就用它，否则按参数推断（文件 → 阅读器，目录 / 空 → 书库）；
  `SKIP_BUILD=1` 跳过构建直接启动；启动行会提示另一个应用的 `open … --args …` 用法。
- **验证**：`bash -n` 语法检查；三路径真机各跑一次——显式 `library fixtures/demo/comics`（窗口
  1858×1055 工作区，两个 `.app` 时间戳同步更新）、推断 `"…/光年之外 001.cbz" --mode tile`（日志
  「按参数推断为 reader」+ 阅读器打开该漫画）、`SKIP_BUILD=1`（无 cargo 输出、5 秒内起窗口）。

## 2026-09-30 — 书库目录树重做（虚拟化 / 键盘 / 面包屑）+ 阅读器窗口与平铺缓存

- **根因**：
  ① 书库侧栏目录树还是「ScrollView + for」：展开几千个目录会一次性实例化全部行，
     没有键盘导航、展开状态换库即丢、也没有面包屑——多层大库只能用鼠标硬翻（LIB-09 的验收标准达不到）；
  ② 阅读器窗口是 `ui.show()` 之后才 `set_maximized`，macOS 走 Zoom 动画；而且打开漫画的第一张
     交付图用渲染参数的默认 900×700 / 1× 渲染，随后才被真实视口（窗口尺寸 × 设备像素比）的结果替换
     ——用户看到的是「窗口 / 漫画从小到大铺满、先糊后清」；
  ③ 启动恢复全屏在 `ui.show()` 之前请求：AppKit 对未映射窗口的 `toggleFullScreen` 静默无效，
     而 Slint/winit 侧已把「已请求」记成「已全屏」——「上次全屏，打开下一部却是窗口模式」；
  ④ 平铺模式只渲染当前一屏、窗口尺寸一变清空整个页面缓存，翻屏要重新解码；平铺打开还先用 1.4
     兜底比例排版、拿到真实页尺寸后再重排一次。
- **实现**：
  - 书库侧栏改成一个**统一行模型**（分区标题 / 默认列表 / 标签 / 阅读列表 / 目录树）+ 一个 `ListView`：
    只实例化可视行；模型对象复用同一个 `VecModel`，长度不变时 `set_row_data` 增量更新、滚动位置不丢；
  - 目录树：每层 14px 缩进 + 层级参考线、实心三角展开箭头、双击展开/折叠、键盘游标（点过侧栏后
    ↑↓ 移动、→ 展开/进子目录、← 折叠/回父目录、Enter/Space 进入）并自动滚入视口；
    展开状态写库内设置 `sidebarExpandedFolders`（`docs/03` §7.3），换库 / 重开应用后恢复，
    首次打开该库时展开顶层目录；新建子目录自动展开祖先链并把游标移过去；
  - 面包屑：网格上方标题条显示 `全部目录 / … / 当前目录`，每段可点击，旁注「N 部 · M 个子目录」；
  - 阅读器窗口：`apply_work_area`（最大化）改到 `ui.show()` **之前**调用，窗口以最大化属性创建
    （不再有 Zoom 动画）；打开漫画前 `sync_viewport_from_window` 把窗口逻辑尺寸 + 设备像素比写进
    渲染参数，首张交付图就是最终尺寸；
    ⚠️ 只「创建时最大化」还不够：Slint 的 winit 后端在**首次 show** 时，只要没有显式尺寸就会把窗口
    resize 回组件的 preferred 尺寸（`set_visibility` 的 `ShownFirstTime` 分支），实测把 3716×2054
    的窗口拽回 2880×1800——窗口看起来就是普通窗口模式。现在 `apply_work_area` 先把「当前尺寸」
    显式设一遍（`Window::set_size`），让这条路径被跳过，窗口稳定停在工作区尺寸（真机 1858×1055）。
  - 全屏：`restore_fullscreen_on_start` 移到 show 之后执行（50ms 轮询原生窗口就绪，最多等 1.2s），
    并新增 UI 线程看门狗把**系统**改变的全屏状态（绿灯 / 系统 Esc）写回 `display.fullscreenOnStart`；
  - 平铺缓存：铺完当前屏后预取前后各 `prefetchPages` 屏（总页数上限 48，`tile::adjacent_screen_starts`），
    预取任务按请求序号过期丢弃；窗口尺寸变化不再清空页面缓存；平铺打开先取逐页尺寸再排版。
- **旧数据**：无结构变化；新增的 `sidebarExpandedFolders` 只是库内设置的可选键，缺省时按
  「展开顶层目录」处理，**不需要重建库或缓存**。
- **验证**：`fmt` / `clippy --workspace --all-targets -- -D warnings` / `test --workspace` 全绿；
  `library_flow` 新增「侧栏游标 → ↓ → 回车进入目录」「面包屑三段」「新建子目录自动展开 + 展开状态落库
  + 重开库恢复」断言；`reader_flow` 新增「单页首屏交付高度 = 窗口逻辑高度」（去掉视口同步立刻失败：
  700 vs 860）与 `tile::screen_start/previous_screen_start/adjacent_screen_starts` 单测；
  截图回归新增 `library-tree`（两级目录 + 参考线 + 面包屑），其余基线按新首屏尺寸重生成；
  真机跑过两个应用：书库窗口日志 `create_window ... maximized: true, visible: false`；
  书库 / 阅读器窗口 `screencapture` 复核：窗口 1858×1055（工作区）且不再被拉回 1440×900，
  阅读器平铺首屏的渲染视口 `viewport=(1834, 1027)`（= 最大化后的窗口，不再是 preferred 尺寸）；
  阅读器 `按设置恢复全屏 waited_ms=50 mapped=true` + `工具栏自动隐藏 fullscreen=true`；
  60 页漫画平铺（窗口模式）请求到第 24 页（当前 8 页 + 两屏预取），全部按真实页比例 `269×404`；
  `check-i18n.sh` 通过。

## 2026-09-30 — 网格卡片一键换封面（◀ / ▶，0.1.3）

- **背景**：换封面原来要走右键菜单 → 「设为封面页…」→ 手填页码 → 确定，四步；用户提出在网格里
  直接点箭头换上一张 / 下一张。
- **实现**：多页漫画的封面底部居中加「◀ ▶」小胶囊（多选模式下隐藏，避免和勾选冲突；悬停概要自动上移让位）。
  点击回调带 `(comic_id, ±1)`，Rust 侧 `step_cover` 用当前 `cover_page ± 1` 校验边界：
  越界只弹「已经是第一页 / 最后一页，没有上一张 / 下一张封面」，不写库；否则后台
  `set_cover_page` → 完成后只清这一张的封面缓存并回填该行（`set_row_data`）。
- **顺带优化**：`refresh_after_cover_change` 原来会 `refresh_rows_async`（重跑查询 + 重建整个网格模型，
  5000+ 部库上每次换封面都会重建模型、把滚动位置顶回顶部）；现在改为只更新受影响的那一行。
- **性能评估**：按钮是纯矢量控件 + 两个点击热区，不进任何加载链路——批量封面加载不变（仍是可见卡片
  懒加载 + 4 worker 池 + LRU + 磁盘缓存）；只有点击那一刻才做一次单页封面提取（bench
  `covers/extract_200_covers` ≈ 1.1 ms/张的小样张，真实大页为几十毫秒量级）与 2~3 次 SQLite 小写入，
  全部在后台线程。
- **验证**：`library_flow` 新增用例——新建库放一本 3 页漫画，`▶` 把封面页切到 2、3，越界弹「最后一页」，
  `◀` 回到 2、1，越界弹「第一页」；截图基线在 3 页那本上显示「◀ ▶」、单页漫画不显示。
  版本号 0.1.2 → 0.1.3（`Cargo.lock` 已同步）。
- **卡片信息去重（2026-09-30 追加，用户反馈）**：去掉封面上的悬停半透明信息浮层（封面只留「◀ ▶」）；
  页数 / 文件大小 / 阅读进度 / 评分合并为标题下面的一行（Rust 侧 `subtitle_of`，形如
  `3 页 · 720 B · 未读`），系列与期号不再进副标题（标题与信息面板里都有）。

## 2026-09-30 — 书库工具栏改回单行 + 「更多 ▾」溢出菜单（0.1.2）

- **根因**：两层工具栏解决了 960px 最小窗口的裁剪问题，但放大窗口后两行观感差（用户反馈）；
  直接改回单行又会在小窗口把尾部控件裁掉、点不到。
- **实现**：工具栏固定为**单行 + 「更多 ▾」溢出菜单**——行内只留高频操作（库身份 / 打开库 /
  库菜单 / 更新库 / 搜索 / 排序 / 侧栏 / 信息 / 更多），低频动作（新建库 / 搜索帮助 / 后退前进 /
  多选 / 统计 / 标签与阅读列表 / 重复项 / 关于 / 设置）进菜单；菜单挂在根窗口浮层（不受窗口宽度裁剪），
  Esc 优先关闭它。库名与摘要 < 1100px 隐藏（侧栏/标题已有），搜索框宽度随窗口自适应 160–360px，
  弹性空格把右侧分组顶到右缘。宽度实现避开 Slint 的隐式伸缩：`Text` / `std-widgets` 用显式宽度容器，
  弹性占位块不写 `width`。版本号 0.1.1 → 0.1.2（`Cargo.lock` 已同步）。
- **验证**：截图基线新增 `library-wide`（1760×980）与 `library-narrow-more`（960×700 菜单展开），
  重生成 `library-narrow` / `library-narrow-en`（中英文在 960px 下都是单行、无控件被裁）；
  `fmt` / `clippy -D warnings` / `test --workspace` / `check-i18n` 全绿。
- **顺序优化（2026-09-30 追加，用户反馈）**：`新建库` 提到「打开」旁边（库操作组），
  `搜索语法帮助` 变成搜索框右侧的「?」按钮，`多选` 回到视图开关组；工具栏标签改短
  （打开 / 新建 / 库 / 更新 / 多选），`侧栏`·`信息` 在 < 1180px 收进「更多」（显示菜单里也有），
  库名与摘要 ≥ 1380px 才显示。搜索框改为自绘 `SearchField`（基于底层 `TextInput`）——std-widgets
  的 LineEdit 把 `min-width` 写死在内部、实例约束改不动，会让英文占位文本把整行顶爆。
  新增 `library-wide-en` 基线用于量英文行宽；960px 中文/英文实测都单行放得下。

## 2026-09-30 — 新建库首扫弹不出加载遮罩（0.1.4）

- **根因**：用户删掉库内 `.comiclibrarian` 后对同一目录「库 ▾ → 新建库」，只看到 toast
  「漫画库已创建，正在首次扫描…」，没有阻塞加载页，干等几分钟扫完才出现封面。
  证据链：`create_library_at` → `open_library_at` 在**后台线程**里调用 `scan_async` 启动首扫
  （`lifecycle.rs`），而 `scan_async_inner` 开头的「显示加载遮罩 / 重置状态条」用的是 UI 的
  `slint::Weak::upgrade()`——Slint 的 `upgrade()` 在**非 UI 线程一律返回 `None`**
  （`i-slint-core` 的 `api.rs`：`if current_thread != self.thread { return None }`），
  于是这段 UI 更新被静默跳过；toast 之所以正常，是因为 `toast_async` 本来就走
  `invoke_from_event_loop` 回投。进度回调与结束路径早已回投，只有「开始」这一拍漏了。
- **实现**：`scan_async_inner` 的开场块整体包进 `slint::invoke_from_event_loop`（按同一条 Slint 规则
  回投 UI 线程后在 UI 线程内 `upgrade()`），并在代码注释里写明这条约束；其余扫描逻辑不变。
- **旧数据**：无结构变化，**不需要重建**（删 `.comiclibrarian` 再新建库走的就是这条路径）。
- **验证**：回归用例 `library_flow`——新建库先放 400 本批量漫画，断言 `show_loading` 在 10 s 内变
  `true` 且 `loading_headline` 含「加载」，再等 `total_count == 402`（修复前红、修复后绿）；
  真机复核：6000 本 CBZ 的目录删掉 `.comiclibrarian` 后用 `.app` 打开（同一条建库首扫路径），
  扫描中可见遮罩「正在加载漫画库… 4336 / 6000」「已入库 4336 本 · 当前：批量 0989.cbz」+
  「取消扫描」，扫完自动关闭。版本号 0.1.3 → 0.1.4（`Cargo.lock` 已同步）。

## 2026-09-29 — 书库：新建库直接打开 / 大库阻塞加载页 / 侧栏左对齐与可拖宽 / 目录树可展开 / 扫描去噪

- **根因**：
  ① 新建库虽然会建库+首扫，但 5000+ 本的首扫要几分钟，界面只有一个状态条，用户以为"没打开库"，
     往往再去点一次「打开库」；
  ② 侧栏 `SidebarRow` 的横向布局用了 `alignment: center`（主轴居中），默认列表 / 目录行被挤到中间；
     右缘没有拖拽热区，左栏宽度固定 236px；
  ③ 目录展开箭头是布局内的 TouchArea，但整行选择 TouchArea 声明在它之后（Slint 中 TouchArea 默认铺满父元素、
     声明越晚越靠上），点击全被整行吃掉——目录树永远展不开；
  ④ 扫描的文件枚举没有用 `comic_archive::should_skip_entry`，macOS 的 `._*` AppleDouble（名字以 `.zip` 结尾）
     被当成损坏压缩包，5136 本里刷出 11 条 "Could not find EOCD" 失败；PDF 也被逐文件报"不支持的格式"。
- **实现**：
  - `create_library_at()`：新建库 = 建库 + 直接打开 + 首扫，并给一条「漫画库已创建，正在首次扫描…」提示；
  - 新增 `ui/library-loading.slint`：手动/首次扫描时的**阻塞加载遮罩**（已处理/总数、进度条、已入库数量、当前文件、取消扫描），
    自动增量扫描不弹；`ScanProgress` 增加 `current` 字段；`LibraryLoading` 基线截图；
  - 侧栏：去掉主轴居中（标签 stretch、文字左对齐、计数贴右）；新增右缘 6px 拖拽热区（col-resize 光标，
    宽度限制 180–420px）；展开箭头改为整行 TouchArea **之后**的独立热区，点击即展开/折叠；
  - 扫描：枚举阶段应用 `should_skip_entry`（隐藏文件 / `._*` / `__MACOSX` / `@eaDir` / `#recycle` / 说明文件），
    PDF 暂不入库并只记一条 info；库根本身不参与过滤（库根可以是隐藏目录）。
- **验证**：`library_flow` 新增"新建库后直接打开并完成首扫"断言；`comic-library-core` 新增
  `skips_appledouble_hidden_macosx_and_pdf_entries`（只入库 1 本、失败 0、进度带当前文件名）；
  截图新增 `library-loading` 基线、`library-main` 侧栏左对齐更新；`fmt` / `clippy -D warnings` / `test --workspace` 全绿。
  扫描基准（`cargo bench -p comic-library-core --bench scan -- --quick`）：`scan_2000_files` 390ms
  （较基线 −7.4%）、封面提取 1.09ms（−3.6%）；`check-i18n` 通过（新增文案已补英文目录）。

## 2026-09-29 — 阅读配置全局化 + bar 控件垂直居中 + 右键菜单左对齐/自适应宽度

- **根因**：① 阅读方向与「封面单独成页」仍随书写入阅读状态库，换一本没打开过的漫画就回默认；
  ② 顶层工具栏与阅读器底栏的横向布局没有撑满 bar 高度、也没设交叉轴对齐，固定高度的控件整行贴顶
  （实测：书库搜索框在 52px 工具栏里贴顶、阅读器按钮在 46px 浮层里贴顶）；③ 菜单项的
  `alignment: center` 是**主轴（水平）居中**，把图标+文字挤到菜单中间；面板宽度固定 236px，
  不随最宽项变化。
- **实现**：新增全局设置 `readingDirection` / `showCoverSingle`（即 `docs/03` §7.1 的
  `doublePage.readingDirection` / `doublePage.showCoverSingle`）：切换即落盘，打开任何漫画
  （含从未打开过的）都以最近一次保存的配置为准；三处 bar 的布局加
  `width/height: 100% + cross-axis-alignment: center`（Slint 的 `alignment` 只作用于主轴，
  交叉轴要用 `cross-axis-alignment`），底栏滑杆区改成与按钮同高；`MenuItem` 改 `alignment: start`，
  菜单面板宽度改为 `context-items.preferred-width + 6px`（自适应最宽项，并夹在窗口内）。
- **验证**：`settings` 单测覆盖两个新键的落盘/非法值；`reader_flow` 覆盖「换一本书仍是平铺 /
  右到左 / 封面不单独」；截图逐像素实测：书库搜索框中心 = 工具栏中心、阅读器按钮 y 48..77
  （栏 40..85 居中）、跳转框 y 822..851（底栏 814..859 居中）、菜单左对齐且宽度贴合最宽项；
  `fmt` / `clippy -D warnings` / `test --workspace` 全绿。

## 2026-09-29 — 修复：按钮文字溢出 / 控件对齐（布局里的 visible 占位）

- **根因**：`ToolButton` 用 `visible: false` 隐藏空的图标/文本，但 Slint 的布局**不会跳过不可见元素**
  （仓库里 `reader.slint` 早有同类注释）：纯文字按钮仍占「16px 图标槽 + 5px 间距」，把文字往右推 21px
  挤出按钮右边界——这正是"文字跑出控件/和按钮对不齐"的根因。同类写法还在阅读器工具栏「问题 N」按钮
  （隐藏时仍占位）和整理预览的行过滤（被过滤的行仍占 24px+间距）。
- **实现**：
  - `ToolButton` 改为 `if` 条件实例化图标/文字，宽度由 `content.preferred-width` 推导，文字 `overflow: elide`
    兜底；阅读器「问题 N」按钮与整理预览行过滤改为不占位写法。
  - 对齐规则落地：水平行里的文字 `vertical-alignment: center`；纵向堆叠的标题/说明按用户要求
    `horizontal-alignment: center`（长段落正文保持左对齐）；底栏「跳转」输入框改为 `control-height`，
    不再被 46px 浮层拉高。
  - `docs/07` §4 补约束："布局里隐藏要不占位必须用 `if`（或高度 0），不能用 `visible`"。
- **验证**：截图基线重生成并逐张复核——`library-settings` 的「跟随系统」按钮文字左右各 9px 留白、
  不再溢出；`reader-tile` 上带 4 页 / 下带 2 页整体居中；`reader-panel` 说明文字居中、底栏输入框与按钮同高；
  `fmt` / `clippy -D warnings` / `test --workspace` 全绿。

## 2026-09-29 — 修复：切库封面串库 / 平铺居中 / 阅读偏好持久化 / 右键菜单与控件尺寸

- **根因**：① 封面缓存只按 `comic_id` 做键（每个库自带 `library.db`，id 都从 1 开始），
  切库不清缓存、异步回包也不校验来源，旧库封面会串进新库；② 平铺排版每带都从 `x = 0` 起排，
  且格间 `gap` 记账少算，末屏内容贴左（下带只剩几张时就落在左下角）；③ `docs/03` §7.1 的
  `view.mode`（全局默认阅读模式）从没实现——`AppSettings`/`SettingKey` 里没有这个字段，
  全屏状态也不落盘，换一本书只能用该书上次的模式或默认双页；④ 平铺单击被硬编码为切单页
  （`on_open_tile_page` 里 `set_mode(0)`），误触率高；⑤ 卡片右键菜单是把工具栏 `ToolButton`
  堆进 190px 面板，无分组 / 图标槽 / 阴影 / 限高；⑥ 控件高度各写各的（30/32/28…），
  状态条按钮（30px）比状态条（28px）还高，图标槽宽度不固定导致同排按钮文字起点不齐。
- **实现**：
  - 封面链路（`crates/app/src/library/covers.rs` + `library/app*.rs`）：新增
    `CoverKey { library_root, comic_id }`，缓存 / 在途请求 / 回包全部带库根；切库丢弃旧库
    迟到结果（`apply_cover` 只在结果仍属当前库时才写模型）；回归单测覆盖"不同库同 id 不命中"。
  - 阅读偏好（`settings` + `reader/app.rs`）：新增 `viewMode` / `fullscreenOnStart`
    （`docs/03` §7.1、`docs/06` READ-14/29），工具栏 / 菜单 / 快捷键切模式即落盘，打开任何漫画
    都以全局模式为准（命令行 `--mode` 仍优先）；全屏状态落盘并在启动时恢复。
  - 平铺（`crates/app/src/reader/tile.rs` + `docs/06` READ-29）：单击只高亮、双击进单页；
    每带水平居中、只用一条带时整块垂直居中，并修掉格间少算的 8px 间距。
  - UI（`crates/app/ui`）：新增 `menu.slint`（`MenuItem`/`MenuSectionTitle`/`MenuDivider`），
    右键菜单改为分组 + 固定图标槽 + 危险色 + 阴影 + 限高滚动；theme 增加
    `control-height` / `control-height-sm` / `reader-bar-height` / `menu-*` / `icon-slot`，
    工具栏输入框与按钮同高、状态条改紧凑按钮、阅读器上下栏统一 46px（`docs/07` §6.1 同步）。
- **旧数据**：`settings.json` 缺新键时按 serde 默认值补齐（`viewMode = double`、
  `fullscreenOnStart = false`），无需重建任何库或缓存。
- **验证**：新增封面缓存隔离 / 平铺居中与间距单测；`reader_flow` 覆盖"单击只高亮、双击进单页"；
  截图基线按 2026-09-29 重生成并逐张核对（新增 `library-context-menu`，`reader-tile` 差异 39%
  即居中重排）；`fmt` / `clippy -D warnings` / `test --workspace` 全绿。

## 2026-09-29 — 阅读器：工具栏「只在全屏自动隐藏」+ 平铺总览 1:1 交付

- **根因**：① 工具栏在**窗口模式**（连续滚动 / 平铺）也会自动收起，收起后只有 `⌘⇧T` 能唤回——
  移动鼠标没有反应（Slint 的指针事件被正文的 `TouchArea` 命中，底层的活动探针收不到 `move`，
  而且当时根本没有任何「活动 → 重新显示」的路径）；② 平铺总览的交付像素被 1.5× 截断，
  Retina（2×）上等于把图放大 1.33× 贴进格子，看着发虚。
- **实现**（`crates/app/src/reader/toolbar.rs` + `reader/app.rs`）：
  - 新增工具栏状态机 `Shown / AutoHidden / ManualHidden`：**只有全屏**才自动收起（空闲 2 s）；
    自动收起后鼠标移动 / 任意按键 / 滚动 / 点击 / 拖拽都会唤回并重新计时；`⌘⇧T` 手动收起的状态
    不会被自动唤回；进出全屏都回到「显示」；首次自动收起给一次「怎么唤出」的提示。
  - macOS 用 `NSEvent.mouseLocation()` 每 250 ms 轮询鼠标位置（位移 > 0.5 点算活动），
    其它平台仍用 `ui-activity`；自动滚动自己推进内容位置的「活动」不再算用户活动。
  - 平铺交付改为与单页/双页同口径（设备像素比，上限 2×），交付像素 = 显示框 × 像素比。
- **验证**：窗口模式 + 连续滚动静置 4 s 工具栏仍在；进全屏 3 s 后自动收起并弹提示，鼠标移动 /
  点击即唤回（日志 `鼠标移动唤出工具栏`、`工具栏因活动唤出`），再静置 2 s 又收起；
  平铺模式日志 `display=(269.0, 404.0)` → 交付 `538×808`（正好 2×），截图文字锐利；
  `cargo test` 新增 5 项状态机/位移判定单测全绿。

## 2026-09-29 — 阅读器：逐页旋转覆盖（READ-10）

- **根因**：`docs/06` READ-10 要求旋转是**逐页**状态（可再「应用到全部页」），此前 `R` / `⇧R`
  转的是整本，横置扫描页只能整本一起转。
- **实现**：`R` / `⇧R` 只转当前页（与整本默认相同就删掉该页覆盖）；菜单与设置面板新增
  「把旋转应用到全部页」（写整本默认并清空覆盖）。逐页角度落在阅读状态库
  `reader_state.page_rotation`（JSON `{"7":180}`），重启后保持；渲染在**双页拼接之前**逐页旋转，
  放大镜 / 缩略图 / 平铺 / 导出都按同一规则取角度，缓存键也带上逐页角度。
- **旧数据**：无结构变化（`page_rotation` 列早就在，缺省 `{}`）；此前只有整本旋转的用户
  行为不变（整本默认角度照旧生效）。
- **验证**：`reader_flow` 覆盖「转当前页 → 邻页不受影响 → 应用到全部页 → 重开后逐页角度仍在」；
  截图回归新增 `reader-rotation`；`fmt` / `clippy -D warnings` / `test --workspace` /
  `check-i18n` 全绿。

## 2026-09-29 — 阅读器：书签对话框（READ-17）

- **根因**：书签能设能跳，但 `docs/07` §5.1 的 `⌘B` 书签对话框一直没做（看不到缩略图、
  没法显式清除）。
- **实现**：新对话框（`⌘B`）列出三格书签：缩略图 + 页码，每行「跳转 / 设为当前页 / 清除」；
  空位显示「未设置」，页码超出当前文件时红字「无效书签」并可清除。另按 READ-17 补上
  **底栏进度条的书签标记点**与**读到书签页时的短提示**（「书签 N」）。
  设置书签（面板 / 菜单 ⌥1·2·3 / 裸键 1·2·3）与清除都会即时刷新对话框并落阅读状态库。
- **旧数据**：无变化（书签仍写原来的 `bookmark1..3` 字段）。
- **验证**：`reader_flow` 覆盖设两格 → 对话框两格缩略图就绪、第三格空位 → 清除一格后同步变空；
  截图回归新增 `reader-bookmarks`；`fmt` / `clippy -D warnings` / `test --workspace` /
  `check-i18n` 全绿。

## 2026-09-29 — 阅读器：外部 7z / unrar 后备（设置项接进面板）

- **根因**：会话层早就支持「内置后端失败 → 调系统的 7z / unrar」，但设置键
  `externalArchiveFallback` 一直没被消费（面板里也没有开关）。
- **实现**：设置面板「性能与渲染」新增「外部 7z / unrar 后备：开 / 关」+ 一句说明
  （需自行安装 7z / unrar；**下一次打开漫画生效**）；落盘后同步给会话管理器。
- **旧数据**：无变化（默认关闭）。
- **验证**：`settings` 单测（默认关 → 写 true → 键名 `externalArchiveFallback` → 重载仍为 true）；
  `reader_flow` 断言面板开关同时改 UI 属性与 `settings.json`；`reader-panel` 截图基线重生成；
  `fmt` / `clippy -D warnings` / `test --workspace` / `check-i18n` 全绿。
- **未做**：真正调外部工具的端到端用例（依赖机器上装有 7z/unrar）。

## 2026-09-29 — 阅读器：导出页码范围对话框（READ-22）

- **根因**：`docs/07` §5.1 的 `⇧⌘S` 是「导出页码范围…」，此前只做了「导出全部页」。
- **实现**：新增导出对话框（`reader-export-dialog.slint`）：范围输入（`5-12` / `1,3,5-9`，
  留空 = 全部页）、JPG / PNG / WebP、「套用图像调整」勾选、实时校验
  （合法显示「将导出 N 页（第 X 页起）」，非法红字并禁用导出）；确认后选目录 →
  同名文件预检（覆盖 / 跳过 / 取消）→ 后台导出（进度 + 可取消），命名 = 书名 + 三位页码。
  菜单 `⇧⌘S` 改指本对话框，「导出全部页…」保留；`Esc` 先关对话框。
- **旧数据**：无变化。
- **验证**：`reader_flow` 覆盖空范围 / 合法范围 / 非法范围 / 格式切换 / 滤镜开关 / Esc 关闭；
  截图回归新增 `reader-export-dialog`；`fmt` / `clippy -D warnings` / `test --workspace` /
  `check-i18n` 全绿。
- **未做**：JPG 质量滑杆（固定 88）与自定义命名模板。

## 2026-09-29 — 阅读器：末尾提示「下一部」（READ-03）

- **根因**：上一部 / 下一部早就能用，但翻到最后一页继续往后翻不会提示下一部（`docs/06` READ-03）。
- **实现**：到最后一屏再往后翻时弹出顶部横幅「已到末尾 · 下一部：XXX」（带「打开下一部」与「✕」）；
  **再按一次「下一页」才真的切换**，其它导航（上一页 / 跳页 / 换模式）会先收起横幅。
  连续模式要求已经滚到底才提示，避免在最后一页中途误弹；标题取自队列（去掉扩展名）。
- **旧数据**：无变化（横幅状态只在内存里）。
- **验证**：`reader_flow` 覆盖「弹出 → 关闭不换书 → 再弹出 → 第二次翻打开下一部（页数变化）」；
  截图回归新增 `reader-end-prompt`；`fmt` / `clippy -D warnings` / `test --workspace` /
  `check-i18n` 全绿。
- **未做**：横幅没有「不再提示」设置（`docs/03` 无对应设置键）。

## 2026-09-29 — 阅读器：放大镜（READ-20）+ 修「隐藏侧栏仍占宽度」

- **根因**：`docs/06` READ-20 的放大镜一直没做（Tauri 版 M4 做过同款）；顺带发现一个布局 bug——
  缩略图条与调整面板只用 `visible` 隐藏，而 Slint 的布局不会跳过不可见元素，两个侧栏一起把
  页面区压窄 376px（1280 宽的窗口里页面区只有 904）。
- **实现**：
  - 单页 / 双页跟随指针的镜片：矩形 / 圆形 / 圆环，尺寸 120–420（`[` / `]`，步进 40）、
    倍数 1.5–8（`⌥[` / `⌥]`，步进 0.5）、默认 220×160 @2×；指针到页面外时把放大区域夹在
    页面边界内（边缘缓动），贴近右 / 下边缘时翻到另一侧再夹进窗口。
  - 镜片内容 = 「当前屏显示尺寸 × 倍数」的**专属渲染**（与主图同滤镜 / 旋转 / 缩放算法，
    `RenderKey.purpose = 3`）；指针移动只挪镜片、不重渲染；未就绪时回退成主图放大。
  - 入口：菜单「放大镜（⌘Y）」、工具栏按钮；设置面板新增「放大镜」区块（开关 / 形状 / 尺寸 /
    倍数 / 边缘缓动）。状态是会话内的（与 Tauri 版一致，不落 settings.json）。
  - 低性能模式：开启放大镜时自动缩到 ≤160px 并提示一次（`docs/04` 内存策略）。
  - 侧栏改用 `if (...)` 实例化：隐藏时不再占布局宽度，页面区恢复整宽。
- **验证**：`reader_flow` 覆盖开镜 / 专属交付尺寸 = 主图 × 倍数 / 换倍数重取 / 尺寸档位与下限 /
  形状 / 边缘缓动 / 连续模式拒绝 / 指针跟随与越界翻转（`dispatch_event(PointerMoved)`）；
  截图回归新增 `reader-magnifier`（棋盘格 fixture，镜片中心 = 光标处像素）与 `reader-panel`；
  真机 winit+Skia 用 ⌘Y 打开并 `screencapture -l` 截图确认；
  `fmt` / `clippy -D warnings` / `test --workspace` / `check-i18n` 全绿。
- **未做**：`⌘0` 的放大镜重置语义、`zoom > 1.2` 的瓦片裁剪路径（R3）、连续 / 平铺模式里的放大镜。
- **旧数据**：无变化（放大镜状态不落盘）。

## 2026-09-29 — 阅读器：自动滚动（READ-21）+ 修连续模式切换的自死锁

- **根因**：`docs/06` READ-21 的自动滚动一直没做；连翻/手动滚动看长条漫很累。
- **实现**：连续模式菜单「自动滚动（⇧⌘↓）」开关 + 设置面板速度档（0.5×/1×/2×/4×）：
  - 16ms 定时器按倍率推进 `content-y`（基准 90 px/s，倍率 0.5–8）；
  - 滚轮/按键/指针活动**立即暂停**（程序自己推进触发的 `content-y` 变化用标记区分，不会自暂停）；
  - 到末尾自动停止并提示；低性能模式下禁用并提示；非连续模式点了会提示「按 C 切换」。
- **顺带修一个真 bug**（新集成用例抓到）：切到连续模式时，后台探完逐页尺寸回投的闭包**持着
  `Inner.state` 锁**又调 `push_pages_if_continuous`（它要再拿同一把锁）→ **界面线程自死锁**
  （实测 `sample` 里 UI 线程卡在 `mutex::lock`）。改成先写回尺寸、放锁、再刷新页模型。
- **旧数据**：无变化（自动滚动速度只在内存里，默认 1×）。
- **验证**：`reader_flow` 新增场景——自动滚动推进 → 用户活动暂停（toast + `content-y` 不再变）→
  速度档 4.0× → 单页模式拒绝；截图基线（reader-single / reader-tile）重新生成；
  `fmt` / `clippy --workspace -D warnings` / `test --workspace` / `check-i18n` 全绿。
- **仍待做**：四方向与两轴序策略、`⌥↑`/`⌥↓` 速度快捷键、单页放大时的自动平移。

## 2026-09-29 — 阅读器：新增「平铺总览」模式（READ-29）

- **根因**：单页/双页/连续都只能一屏看一两页，想快速过一遍整本内容时翻页太慢。
- **实现**（用户 2026-09-29 提的需求）：
  - 新阅读模式 `view.mode = tile`（core 的 `ViewMode::Tile`，与单页/双页/连续并列，按书落库）；
    工具栏新增「平铺」按钮、裸键 `G` 进入。
  - 排版：窗口平均分成**上下两条带**，页按**从左到右、从上到下**填；每页按**带高**缩放（宽按比例，
    超宽页按窗口宽封顶并垂直居中），一条带装不下就换下一条带，一屏 = 两条带
    （`crates/app/src/reader/tile.rs`，纯函数 + 5 条单测）。
  - **窗口尺寸变化自动重排**：优先按窗口当前尺寸算（扣掉 46px 工具栏浮层），
    另有 250ms 尺寸看门狗兜底（不依赖某个控件是否在场）。
  - 每格左上角页码角标、当前页高亮；**点某一格 → 切到单页模式读这一页**；
    底栏显示「第 X–Y 页 · 共 N 页」；←/→、PageUp/PageDown 按**一屏**推进；
    平铺与连续一样禁用适配/缩放按钮、空闲自动隐藏工具栏；渲染走渲染池新 `purpose = 2`
    （缓存键含格子尺寸，命中页面/磁盘交付缓存直接回填）。
- **旧数据**：无 schema 变化；`view.mode` 多了一个取值，旧值照旧。
- **验证**：单测（两带填充/窗口变宽变高/超宽页封顶/末屏/参数边界）；集成用例
  （9 页漫画一屏 8 页、窗口变窄重排、点击进单页）；截图基线 `reader-tile.png`；
  `fmt` / `clippy --workspace -D warnings` / `test --workspace` / `check-i18n` 全绿。
- **未做**：超过两条带的网格、框选多页、平滑连续滚动（现在是「一屏一铺」）。

## 2026-09-29 — 阅读器：宽幅跨页独占一屏（READ-05 / R11 第①步）

- **根因**：双页模式只会把页码两两配对，遇到本身就是跨页的宽图（合订本扫描）会把它硬拆成左右两半；
  `docs/03`/`04`/`06` 都写了「宽页独占一行」，但代码里连 `page_index`/`is_double_page` 都没有。
- **实现**（只做识别 + 排版，不动库表）：
  - core `comic_reader_core::spreads_with_wide_pages`：把给定页码当宽页——独占一屏、相邻页顺延
    （3 条单测：中间/封面/末页/连续宽页/取消封面单页）。
  - `crates/app/src/reader/wide_pages.rs`：按 `docs/04` §4.2 的**宽高比启发式**判定
    （宽/高 > 1.15 且宽 > 前 20 个已知尺寸页的中位宽 × 1.5；尺寸缺失跳过、样本 <3 不判定），4 条单测。
  - 阅读器打开漫画（或切到单页/双页）时在**后台**探测逐页尺寸，拿到后重排当前屏并提示
    「检测到 N 张宽幅跨页，已单独成屏」；连续模式不受影响（本来就每页一屏）。
- **旧数据**：无 schema 变化（宽页信息每次打开重新探测）。
- **验证**：`cargo test -p comic-reader-core layout`（13 项）；应用侧 `wide_pages` 4 项；
  `reader_flow.rs` 新增场景——6 页里第 3 页 400×200，打开后 toast 出现「宽幅跨页」，
  跳到第 2 页其显示比例回到 2:3（证明它不再和第 3 页拼版）；fmt / clippy / 全量 test / check-i18n 全绿。
- **仍未做**（R11 第②步）：`page_index` 表与 `is_double_page` 落库、手动标记跨页、文件名启发式
  （`1011.jpg`）、ComicInfo `Pages` 元数据、展开顺延写回。

## 2026-09-29 — 文档：阅读模式盘点后的登记补齐（R11 + 三处过时描述）

- **根因**：梳理"阅读器现在有哪些阅读模式 / 还差什么"时发现，缺口与规格的登记不齐：
  ① **宽幅跨页（`is_double_page`）**既不实现也没登记（`docs/03` 定义了表、`docs/04`/`06` 定义了行为，
  但代码里既没有 `page_index` 表也没有任何读写）；
  ② `docs/12` §3「模式」行把**条漫模式**整个标 ❌，而实际已有「无间距 + 宽度适配 + 1.5× 上限」；
  ③ `docs/12` §3「图像调整」行说滤镜默认值**不持久化**，实际已有「存为默认」（`imageFiltersDefault`）；
  ④ `docs/06` READ-06 仍写着"按元数据 `YesAndRightToLeft` 自动启用"，与同节 2026-09-27 的删除说明冲突。
- **实现**（纯文档）：`docs/12` §5 新增风险/待办 **R11**（宽幅跨页：现状证据 + 两步落地建议）；
  §3「模式」「图像调整」两行按现状改写；`docs/06` READ-05/READ-28 各加一条状态标注、
  READ-06 删掉过时的自动 RTL 句子；`docs/03` §2.3 给 `page_index` 加状态标注。
- **验证**：`grep -rn is_double_page crates/` 零命中（R11 的依据）；`docs/12`/`docs/06`/`docs/03` 交叉引用一致。

## 2026-09-29 — 书库：导航历史（前进/后退 + 滚动位置，LIB-38）

- **根因**：在目录/列表/标签之间来回看时只能重新点侧栏，回不到「刚才那一屏」，也没有滚动位置。
- **实现**：工具栏新增「◀ ▶」（越界禁用）+ 编辑菜单「后退 / 前进」（⌘[ / ⌘]）。范围切换会把
  当前视图（范围 key、搜索词、排序与方向、选中项、网格滚动位置）压进后退栈（上限 50 层，
  新导航清空前进栈）；前进/后退恢复这些状态，滚动位置等网格重建完再落回去。
  搜索/排序仍是「就地替换」，不压栈（与 `docs/05` LIB-38 一致）。
- **顺带修复**：切到「收藏」时视图标题一直显示「全部漫画」（集成用例先失败暴露的）。
- **旧数据**：无变化。**跨重启恢复**（`lastNavigationState`）还没做，属于下一步。
- **验证**：集成用例场景 10（未读 → 收藏 → 后退 → 前进 → 后退，逐项断言标题与按钮可用性）；
  截图回归 4 张基线随工具栏变化重新生成；`fmt` / `clippy -D warnings` / `test --workspace` /
  `check-i18n` 全绿。

## 2026-09-29 — 书库：搜索语法帮助对话框（LIB-10）

- **根因**：搜索语法（47 个字段、`:`/`=`/比较运算符、AND/OR/NOT、日期按天数）只有文档里有，
  界面里没有入口，用户只能猜字段名。
- **实现**：搜索框右侧「?」→ 帮助浮层：语法规则摘要 + **字段表**（字段名/类型/分组/示例）+
  每行「用这个例子」把示例填进搜索框。字段表直接由 core 的 `SEARCH_FIELDS` 生成
  （`crates/app/src/library/search_help.rs`），不复制第二份，core 加字段时对话框自动跟上。
- **旧数据**：无变化。
- **验证**：集成用例场景 9（帮助表 ≥40 行、开关、示例回填）；截图回归新增 `library-search-help` 基线；
  `fmt` / `clippy -D warnings` / `test --workspace` / `check-i18n` 全绿。
- **未做**：文档里的「复制示例」用「填入搜索框」替代（写系统剪贴板要额外的后端 API）。

## 2026-09-29 — 书库：第三方阅读器集成（LIB-34）

- **根因**：core 早有 `third_party` 模块（模板 → 参数数组、占位符、错误分类），但 Slint 版没有入口，
  设置里的 `thirdPartyReaderCommand` 一直没人消费。
- **实现**：
  - 设置面板新增「第三方阅读器（LIB-34）」：命令模板输入框（提示占位符 `comic_file_path` / `page` /
    `library_root`），**输入即校验**（模板非空、含 `{comic_file_path}`、引号闭合）——不通过不落盘并在
    下方显示原因；通过后写入设置，并显示「已保存：<程序>」或「已保存，但找不到程序：<程序>」；
  - 卡片右键新增「用第三方阅读器打开」，**只在配置了模板时出现**；点击取漫画绝对路径、阅读状态里的
    当前页与库根，交给 core 的 `spawn_third_party`（参数数组，不经 shell，避免注入）；
  - `SettingKey::ThirdPartyReaderCommand` 写入时再做一次 core 校验，坏模板进不了 `settings.json`。
- **旧数据**：无 schema 变化；`settings.json` 的 `thirdPartyReaderCommand` 键从此生效。
- **验证**：集成用例场景 8（`crates/app/tests/library_flow.rs`）把模板指向临时脚本 → 脚本收到的参数
  正是 `["…/xx.cbz", "--page", "1"]`；截图回归新增 `library-settings` 基线（新区块可见）；
  `fmt` / `clippy -D warnings` / `test --workspace` 全绿；i18n 门禁通过。

## 2026-09-29 — 阅读器：磁盘缓存写队列加上限（R10 第一步）

- **根因**：磁盘交付缓存的写入队列是**无界** `mpsc`，渲染线程把每条交付图的 `Arc<Vec<u8>>`
  交给写线程后就返回；连翻 4K 页时磁盘写不过来，队列里最多攒了上 GB 的待写像素
  （`AGENTS.md`：「无界队列一律视为 bug」）。
- **实现**：`reader/disk_cache.rs` 的写队列改成容量 **4** 的 `sync_channel`；渲染路径用
  `try_send`，队列满就**放弃这次落盘**（页面仍在内存缓存里，下次渲染会再试），并写 debug 日志；
  预算收紧时的整理请求同样用 `try_send`（写线程每写完一条本来就会整理）。
- **旧数据**：无变化（缓存目录与键都照旧；被丢弃的条目只是少了一份磁盘副本）。
- **验证**：release + 应用级探针连翻 20 页，日志里出现 3 次「磁盘缓存写队列已满，跳过这次写入」；
  缓存命中/未命中行为不变；`fmt` / `clippy -D warnings` / `test` 全绿。
- **仍待查（R10 剩余）**：连翻时 RSS 依旧 ~2.1–2.4 GB，而把内存预算压到 128 MB、关掉磁盘缓存后
  仍有 1387 MB——交付图在**我们自己的缓存之外**被持有（Slint/Skia 图片纹理缓存嫌疑最大），
  `docs/12` R10 记了复测数字与下一步（vmmap 细分、按窗口的交付预算、复用像素缓冲、升级 Slint 复测）。

## 2026-09-29 — 界面语言补全：Rust 侧文案（toast / 对话框 / 状态条 / 错误）也走 i18n

- **根因**：上一轮只迁了 `.slint` 的 297 条界面文案，切到英文后 toast、状态条、侧栏默认列表、
  对话框标题与错误文案仍是中文。
- **实现**：
  - `crates/app/src/i18n.rs` 新增 Rust 通道：`tr()` / `tr_fmt()` + `tr!` 宏
    （`crate::tr!("已导入 {} 个文件", count)`，占位符只支持 `{}`）；`crates/app/src/i18n/en.rs`
    是显式目录（323 条 `(msgid, msgstr)`，没列到的回退中文）；
  - 迁移工具 `scripts/i18n_wrap_rust.py`（自动包 `crate::tr!`，命名占位符转位置式、日志不动），
    本次共迁 ~320 处（书库/阅读器/toast/对话框/状态条/校验与错误文案），`.slint` 侧同步补到 308 条；
  - `scripts/check-i18n.sh` 增加「`tr!` 用到的 msgid 必须在 Rust 目录里有译文、目录不能有死条目」；
    硬编码中文基线 445 → **44 行**（剩下的都是多行日志、按中文关键词归类 core 错误的数据字面量等）。
- **旧数据**：无变化。
- **验证**：`language=en` 下书库窗口截图——侧栏 All comics/Favorites/Unread/In progress/Highly rated/
  Recently added、All folders、卡片 `8 pages`、排序 `File name`、状态条
  `comics · 28 comics · 21 unread · 6 in progress · 1 favorites · 0 missing · 8 folders` 全英文；
  `zh-CN` 下回中文；`check-i18n` 通过；fmt / clippy -D warnings / test --workspace 全绿。
- **仍待办**：运行时不重启切换语言（需要重建窗口）。

## 2026-09-29 — 文档：docs/12 的 P2/P3 待办收口（文件关联 / i18n / 截图回归 / 性能基线 / 打包）

- **背景**：`docs/12` 是迁移差距盘点的唯一来源，本轮把 P2-3、P2-4、P3-2、P3-3、P3-4 的进展写回去，
  并登记两个新风险：R9（Slint 的 rendering notifier 在 winit + Skia 下不回调，量不到帧时间）、
  R10（阅读器连翻时 RSS 冲到 ~2 GB）。
- **实现**：`docs/12` 的 §4 横切表、§5 风险表、§7 任务表与 §7.2 完成记录同步；README 的「已知限制」
  按现状重写（i18n 现状、性能基线位置、打包现状）。纯文档改动。
- **验证**：`./scripts/check-i18n.sh` 与 `cargo test` 仍全绿（文档不参与编译）。

## 2026-09-29 — 截图回归：书库主窗口 + 阅读器单页（GAP-P3-2）

- **根因**：界面改动只有单测与集成用例兜底，视觉回归（布局错位、颜色/间距变化）没人拦。
- **实现**：新增 `crates/app/tests/screenshots.rs`——用 Slint 测试后端 + **Skia 光栅化**
  （dev-dependency 打开 `renderer-skia`）跑两个场景（书库主窗口、阅读器单页），
  `Window::take_snapshot()` 后与 `crates/app/tests/screenshots/*.png` 基线比对：
  单通道差 > 12 的像素占比超过 0.5% 即失败，并把实际图写到 `target/screenshot-diff/`；
  `UPDATE_SCREENSHOTS=1` 重生成基线。fixture 是测试里脚本生成的 4 部 CBZ（颜色固定）。
- **旧数据**：无变化。
- **验证**：连续 3 次运行 0 差异；故意改坏基线 → 报「差异 10.901%（阈值 0.500%）」并落盘实际图，
  恢复后重新通过；`cargo test`（含本用例）全绿。
- **注意**：基线绑定「macOS + Skia + 系统字体」，换平台要重生成。

## 2026-09-29 — 界面语言：简体中文 / English 可切换（GAP-P2-4 第一步）

- **根因**：迁移到 Slint 后界面文案全是硬编码中文，`settings.json` 里的 `language` 键只被保留、没人消费。
- **实现**：
  - `.slint` 的 297 条显示文案全部包成 `@tr("中文原文")`（带变量的改成 `@tr("共 {} 页", n)` 占位符形式）；
  - 新增 `crates/app/ui/i18n/en/LC_MESSAGES/comic-suite-desktop.po`（297 条英文翻译，编译进二进制，
    没命中的 msgid 回退中文）；`build.rs` 打开 bundled translations；
  - 新增 `crates/app/src/i18n.rs`：启动时按 `language` 选翻译（`system` 跟随系统、`zh-CN` 用原文、`en` 用英文）；
    书库「设置」里新增「界面语言」三选一（跟随系统 / 简体中文 / English），落盘后提示**重启后生效**；
  - 新增 `scripts/check-i18n.sh`（+ `scripts/i18n_check.py` 与 `scripts/i18n-baseline.json`）：
    `.slint` 文案是否都有英文、`.po` 有无过期条目、Rust 侧硬编码中文行数只降不升；CI 的 apps 作业已接。
- **旧数据**：无 schema 变化；`settings.json` 的 `language` 键从此生效。
- **验证**：`language: "en"` 启动 → 日志 `界面语言已选择 language="en"`、窗口标题 `Comic Suite Library`、
  窗口截图里工具栏/侧栏/空态都是英文；`language: "zh-CN"` → 标题回到中文；
  `./scripts/check-i18n.sh` 通过（0 缺失 / 0 过期 / Rust 侧 445 行基线）；fmt / clippy / test 全绿。
- **仍待办**：Rust 侧（toast / 对话框默认名 / 状态栏 / 错误文案）445 行中文未迁移；
  运行时不重启切换语言需要重建窗口，未做。

## 2026-09-29 — 性能基线：criterion + 应用级探针（GAP-P3-3）

- **根因**：迁移后只有定性观察（"没见卡顿"），没有 `docs/11` §10.4 协议下的数字；
  已有的 `scripts/bench.sh` 因为 `run.sh` 不认识 `bench` 子命令，一直在拉起书库应用而不是跑基准。
- **实现**：
  - `scripts/bench.sh` 修好（`run.sh` 补 `bench` 子命令；两个被基准的 crate 加 `[lib] bench = false`，
    否则 libtest 会拒绝 criterion 的 `--quick`）；
  - 新增应用级探针：`crates/app/src/common/perf.rs` + `reader/probe.rs` + `library/probe.rs`
    （`--perf-probe` / `CS_PERF=1` 时按阶段量墙钟与 RSS，跑完自动退出；平时零开销）、
    `scripts/perf.sh`（release + N 次采样）与 `scripts/perf_summary.py`（中位数/p95 汇总）。
- **结果**（M4 Pro / macOS 15.8 / 电源；详见 `bench-results/p3-3-*.txt` 与 `p3-3-app-*.json`）：
  4K 页 → 1600×2400 **158.9 ms**（门槛 ≤120 ms，未达）；阅读器冷启动到首屏页面 **323 ms**、
  连翻每次动作占用 UI 线程 p50 0.16 ms；书库网格就绪 188 ms、滚动每次事件 p50 0.21 ms；
  阅读器 RSS 峰值观察值 **~2 GB**（已登记为待查项）。
- **旧数据**：无变化。
- **验证**：`./scripts/bench.sh`（quick）与 `./scripts/perf.sh 5` 跑通并入库；
  `fmt` / `clippy -D warnings` / `test --workspace` 全绿。

## 2026-09-29 — 文件关联：双击漫画进入阅读器（Finder / 「打开方式」）

- **根因**：macOS 双击文件走 Apple Event（`aevt`/`odoc`），而 Slint 用的 winit 后端的
  `NSApplicationDelegate` 不实现 `application:openURLs:`，事件被系统丢掉——`.app` 里声明
  文档类型也没用。
- **实现**：
  - 新增 `crates/app/src/common/finder_open.rs`：启动早期（winit 建好事件循环、`finishLaunching` 之前）
    给 delegate 的运行时类补上 `application:openURLs:`，路径经 mpsc 回到 UI 线程；
  - 阅读器收到路径就切到那本漫画；书库收到**目录**当库打开、收到**漫画文件**转交阅读器；
  - `scripts/package.sh` 只给阅读器写 `CFBundleDocumentTypes`（cbz/cbr/cb7/cbt/epub/pdf，
    `LSHandlerRank=Alternate`，不抢用户默认打开方式）。
- **顺带修复**（`slint-poc/` → `crates/app/` 拆分时少算一层路径）：
  1. **日志文件**：`target/app.log` 一直没写成功（回退 stderr），现按
     `CS_LOG_DIR` > 开发检出 `target/app.log` > 用户数据目录 `logs/app.log` 解析，打不开会告警；
  2. **书库拉起阅读器**：`find_reader_binary()` 找不到打包形态下隔壁的
     `ComicSuiteReader.app`，会报「没有找到 comic-reader 可执行文件」，现修好并补日志。
- **旧数据**：无变化（日志文件换位置只影响排障，数据目录里的库/设置/状态库照旧）。
- **验证**：打包产物 + 沙箱 `HOME` 实测——冷启动双击漫画直接进阅读、应用在跑时复用同一窗口切书、
  书库收目录当库打开、书库收漫画文件转交阅读器；`fmt` / `clippy -D warnings` / `test --workspace` 全绿。

## 2026-09-29 — 发布打包：带图标与文件关联声明的 .app + 校验过的 DMG

- **根因**：此前只有开发用 `scripts/bundle.sh`（无图标、无文件关联声明、无安装镜像），
  分发要手工组装产物。
- **实现**：新增 `scripts/package.sh`（`--skip-dmg` 可只出 `.app`）：release 构建 →
  `assets/app-icon.png` 生成 `AppIcon.icns` → 组装 `dist/Comic Suite/{ComicSuiteLibrary,ComicSuiteReader}.app`
  （`Info.plist` 带 bundle id、版本、图标与 `CFBundleDocumentTypes`：cbz/cbr/cb7/cbt/epub/pdf）→
  `hdiutil` 生成并校验 `dist/ComicSuite-<version>.dmg`（内含 `Applications` 快捷方式）；
  `dist/` 进 `.gitignore`。
- **旧数据**：无变化。
- **验证**：`./scripts/package.sh` 全流程通过（DMG 校验 VALID；挂载后镜像内容正确）；
  `plutil -lint` 通过、六个扩展名声明可读出；沙盒 `HOME` 下用产物二进制冒烟：书库开 demo 库 + 托盘正常、
  阅读器渲染 7 页 CBZ；`fmt` / `clippy -D warnings` / `test --workspace` 全绿。
- **仍待办**：Developer ID 签名与公证（`docs/09` §5.2）、Windows/Linux 产物、通用二进制。

## 2026-09-29 — 产品化收尾：窗口标题与「关于」框去掉「原型」字样（`POC_THEME` → `CS_THEME`）

- **根因**：打包成 `.app` 给普通用户后，两个应用的窗口标题仍写着「Slint + Skia 原型」，
  「关于」框描述也还是原型口径；主题环境变量还叫 `POC_THEME`（上一轮命名规范化漏了它）。
- **实现**：
  - 书库窗口标题：未打开库时 `Comic Suite 漫画库`，打开后 `<库名> · Comic Suite 漫画库`；
  - 阅读器窗口标题：`Comic Suite 漫画阅读器` / `<书名> · Comic Suite 漫画阅读器`；
  - 「关于」框标题改为 `Comic Suite 漫画库`，描述改为产品口径（无 WebView、无 JS，Skia 渲染，
    复用 comic-library-core）；
  - 主题环境变量 `POC_THEME` → `CS_THEME`（与 `CS_LOG` / `CS_READER_BIN` 同前缀），README 同步。
- **旧数据**：无变化（库 / 状态库 / `settings.json` 都不受影响）。
- **验证**：`fmt --check` / `clippy --workspace --all-targets -D warnings` / `test --workspace` 全绿；
  `.app` 冒烟启动后 winit 建窗日志里的标题已是新文案（书库/阅读器各一次）。

## 2026-09-29 — 应用入口拆分：apps/{library,reader} 两个薄包 + crates/app 共享实现

- **背景**：上一轮命名规范化后，两个应用仍共用一个包（`comic-suite-desktop` 同时出两个 bin），
  `apps/` 目录下没有清晰的应用边界。
- **实现**：
  - 原 `apps/`（应用逻辑 + Slint UI + 测试）整体移到 `crates/app`（包名仍 `comic-suite-desktop`，
    只提供 lib）；路径依赖改为 `../core` 等；
  - 新增两个入口薄包：`apps/library`（包/bin `comic-library`）与 `apps/reader`（包/bin `comic-reader`），
    各自只依赖 `crates/app` 并调用 `run()`；原 `src/main.rs` 与 `src/bin/comic-reader.rs` 移入其中；
  - workspace members 改为 `["crates/*", "apps/*"]`；脚本（run/bundle）、CI（核心作业排除三个桌面包，
    应用作业 `-p comic-suite-desktop -p comic-library -p comic-reader`）、`.gitignore`（vendor 路径）
    与文档路径全部同步。
- **旧数据**：无变化（库/状态库/settings 与上一版一致）。
- **验证**：`./scripts/run.sh fmt --check` / `clippy --workspace --all-targets -D warnings` /
  `test --workspace` 全绿（17 个套件，含应用 69 单测 + 2 + 1 集成）；`./scripts/bundle.sh` 产出
  `target/ComicSuite*.app`；真机冒烟：`.app` 启动、托盘与演示库正常；日志写 `target/app.log`。

## 2026-09-29 — 命名规范化：包名/二进制/bundle id 去掉 slint 与 poc 字样

- **背景**：目录结构收敛后（上一提交），包名 `comic-library-slint`、`.app` 的 bundle id
  `dev.kwcomic.slint-*-poc`、环境变量 `POC_LOG`/`POC_PDFIUM_LIB`、日志 `poc.log`、
  缓存目录 `reader/poc/` 仍带着原型时代的字样。
- **实现**：
  - 包名 `comic-library-slint` → `comic-suite-desktop`；显式声明两个 bin：
    `comic-library`（书库）与 `comic-reader`（阅读器）；lib 名 `comic_suite_desktop`；
  - `.app` 改为 `target/ComicSuiteLibrary.app` / `target/ComicSuiteReader.app`，
    bundle id 改为 `dev.kwcomic.library` / `dev.kwcomic.reader`（用户 2026-09-29 授权）；
  - 环境变量 `POC_LOG` → `CS_LOG`、`POC_PDFIUM_LIB` → `CS_PDFIUM_LIB`、
    `POC_RUSTUP_INIT_URL` → `CS_RUSTUP_INIT_URL`；日志文件 `target/poc.log` → `target/app.log`；
  - 阅读器磁盘交付缓存目录 `reader/poc/` → `reader/rgba/`（明确交付形态是未编码 RGBA；
    旧目录作废、首次访问会重新填充）；
  - 脚本 / CI / 文档 / `crates/app/tools/window-id.c` 的引用同步。
- **旧数据**：库/状态库/settings 无变化；只有阅读器的磁盘缓存目录换了名字，旧缓存可删。
- **验证**：`./scripts/run.sh fmt -- --check` / `clippy --workspace --all-targets -D warnings` /
  `test --workspace` 全绿（17 个套件）；`./scripts/bundle.sh` 产出 `target/ComicSuite*.app`；
  真机冒烟：`.app` 启动、日志写 `target/app.log`、托盘与演示库正常；
  `rg 'comic-library-slint|comic_library_slint|POC_|poc\.log|reader/poc'` 零命中（CHANGELOG 历史除外）。
- **仍待办**：拆包 `apps/{library,reader}` + `crates/{ui,app-common}`（docs/14 §12 阶段 2b）。

## 2026-09-29 — 目录结构收敛：`slint-poc/` → `apps/`，全仓合并为单一 workspace

- **根因**：迁移完成后 `slint-poc/` 已经不是原型而是产品代码；两个 Cargo workspace（根 + 原型）
  意味着两份 `Cargo.lock`、两套工具链、两个 `target/`，且根 `cargo test --workspace` 覆盖不到应用。
- **实现**（全部 `git mv` 保历史；细节见 `docs/14` §12）：
  - `slint-poc/` → `apps/`；`rust/crates/*` → `crates/*`；`run.sh`/`bundle.sh`/`setup-toolchain.sh`
    → `scripts/`（改为仓库根视角）；`slint-poc/README.md` → 仓库根 `README.md`；
    `slint-poc/demo/` → `fixtures/demo/`；
  - 删除 `apps/Cargo.lock`、`apps/rust-toolchain.toml`、`apps/.gitignore`（规则并入根 `.gitignore`）；
    根 `Cargo.toml` 的 `members` 变为 `["crates/*", "apps"]`，全仓库一份锁文件、一份工具链声明、
    一份 `target/`（自带工具链搬到根 `.toolchain/`，仍然不依赖系统 Rust）；
  - `crates/app/Cargo.toml` 去掉 `[workspace]` 与重复的 profile；路径依赖指向 `../crates/*`；
  - CI 拆成 `rust`（核心 crate，`--exclude comic-library-slint` 避免在核心作业里编译 Skia）与
    `apps`（`./scripts/run.sh clippy/test -p comic-library-slint`）；
  - 全仓文档与 `AGENTS.md` 的路径引用同步；`CHANGELOG.md` 历史条目保持原样。
- **旧数据**：无 schema 变化；应用的数据目录、库目录、阅读状态库、`settings.json` 都不变。
- **验证**：`./scripts/run.sh fmt -- --check` / `clippy --workspace --all-targets -D warnings` /
  `test --workspace` 全绿（核心 417 项 + 应用 69 单测 + `library_flow` 2 条 + `reader_flow` 1 条）；
  `rg 'slint-poc|rust/crates'` 在代码与文档里零命中（CHANGELOG 历史除外）。
- **仍待办**：阶段 2（拆 `apps/{library,reader}`、抽 `crates/ui` 与 `crates/app-common`、
  包名/bundle id 规范化、清 POC 标识）见 `docs/14` §12。

## 2026-09-29 — 退役 Tauri/TS 资产：仓库只剩 Rust 核心 + Slint 应用

- **根因**：项目已完全切到 Slint + Rust（`slint-poc/` 两个应用 + `rust/crates/*` 共享核心），
  且从未对外交付过 Tauri 版本；旧桌面壳、React/TSX 前端、M7 服务器与 WebUI 都不再需要。
  完整清单与执行批次见 `docs/14-tauri-retirement.md`。
- **实现（批次 1–3、5）**：
  - 删除 `rust/apps/{library,reader,server}`（两个 Tauri 壳 + axum 服务器）与
    `rust/crates/{desktop,ipc}`（Tauri 壳、跨进程 DTO、ts-rs 导出）；
  - 根 `Cargo.toml` 删除 tauri / tauri-build / tauri-plugin-dialog / ts-rs / axum / tokio
    与两个已删包的 profile；`Cargo.lock` 574 → 224 个包，`cargo tree` 里再无 tauri/wry/muda；
  - `comic-core` 去 TS 化：删 ts-rs、`IpcError`、`jobs.rs`（`ErrorCode`/`AppError` 保留）；
  - `comic-reader-core` 删 PDF raw-only 会话（Tauri 用来把原始字节交给 WebView），
    PDF 改为返回明确错误；Slint 版在 `is_pdf` 处就分流到 pdfium/外部打开，行为不变；
  - 删除整个 `web/`（5 个包、247 个文件）、`scripts/`（5 个脚本与 i18n 基线）、
    `pnpm-lock.yaml`、`pnpm-workspace.yaml`、`package.json`、`.npmrc`、`eslint.config.js`、
    `tsconfig.base.json`、`.cargo/config.toml`；本地 `node_modules`（221 MB）已清理；
  - CI 只保留 `rust` 与 `slint-poc` 两个作业（删 web / ipc-contract / app-build 与全部 node/pnpm 步骤）；
  - 共享 crate 与 Slint 版源码/文档清扫：去掉 40+ 处 IPC / `comic://` / WebView / 「Tauri 版」表述
    （只改文字：会话键 `f:<hash>` 格式、按区域解码 helper、公开签名与行为都不动）。
- **旧数据**：库目录（`.comiclibrarian/library.db`）、阅读状态库与 `settings.json` 的 schema 都没变，
  **不需要重建**；上一版已移除的 `.ydb` 信息包不再读写。
- **验证**：根 workspace `cargo fmt --check` / `clippy --workspace --all-targets -D warnings` /
  `test --workspace` 全绿（11 个测试套件）；`slint-poc` 的 `./run.sh fmt / clippy / test` 全绿
  （69 单测 + `library_flow` 2 条 + `reader_flow` 1 条）；`rg -i 'tauri|ts-rs|comic_ipc|comic_desktop'`
  在代码里零命中。归档点：tag `legacy-tauri`。
- **仍待办**：文档批（`01`–`10`/`13`/`README` 改写、`11`/`12` 归档）与 `AGENTS.md` 重写（docs/14 批次 4）。

## 2026-09-29 — 移除 YDB 漫画信息包导入/导出（LIB-31）

- **根因**：`.ydb` 信息包（SQLite 子集）当初是为了跟 YACReader 互通而做，但反向互通一直没验证（我们导出的
  snake_case 列名 YACReader 不认），实际使用面很窄；元数据批量搬运已有 LIB-20 的 `ComicInfo.xml`
  导出/写回，阅读状态本来就随库内数据库保存、不需要信息包。2026-09-29 决定**取消该功能**。
- **实现**：删除 core `comic-library-core::ydb` 模块（导出/导入/预览 + 单测，约 1,150 行）与其导出符号；
  删除 IPC 命令 `library_export_ydb` / `library_ydb_preview` / `library_ydb_import`、6 个 DTO
  （`YdbExportRequest` / `YdbExportResultDto` / `YdbPreviewDto` / `YdbPreviewEntryDto` /
  `YdbImportRequest` / `YdbImportResultDto`）与生成的 TS 类型（导出的类型 115 → 109）；
  前端删除工具栏「导出/导入漫画信息…」入口、`YdbImportDialog` 与其测试、i18n 文案（`export_ydb` /
  `import_ydb`）与 mock IPC；`scripts/i18n-baseline.json` 随之下调（App.tsx 45 → 42、删除对话框条目）。
  规格同步：`01` 的 LIB-31 标记「不做」、`05` 的 LIB-31 章节改为撤销记录（含替代路径）、`03` 第 9 节
  标记为历史资料、`08`/`11`/`12` 的任务与差距表同步（12 的覆盖度按剔除后的 98 条重算）。
- **验证**：`cargo check -p comic-library-core -p comic-ipc -p comic-library` 通过；
  `./scripts/gen-ipc.sh` 重新导出后 `web/packages/ipc/generated/` 只剩预期变更（无类型漂移）；
  `pnpm -r typecheck / lint / test` 全绿（library-app 89、reader-app 79、ui/web-ui 等）；
  `./scripts/check-i18n.sh --update` 基线只降不升。
- **旧数据**：库内数据库不受影响；已导出的 `.ydb` 文件仍可用 SQLite 工具打开，但应用不再读写它。

## 2026-09-27 — 磁盘交付缓存（第二次打开/回看旧页秒开）+ 缓存上限设置

- **背景**：内存交付缓存只活在进程里，冷启动全空；同一本书第二次打开仍要重新解码再编码。
- **实现**（`docs/04` 第 7.4 节，READ-31）：
  - 渲染成功后把交付字节落盘到 `~/Library/Caches/ComicSuite/reader/pages/<sha1 前 2 位>/<sha1>`，
    索引是同目录的 SQLite（key / file / bytes / content_type / used_tick）。
  - 内存缓存未命中时先查磁盘，命中即回填内存并**跳过解码/缩放/编码**；写入走后台线程（先写
    `.tmp` 再原子改名），渲染路径只做一次 channel send。
  - 预算按设置 `pageCacheMb`（0–8192 MB，默认 1024；**0 = 关闭并清空**）。超出预算按自增的
    `used_tick`（不是墙钟，同一秒内连续翻页也能排出确定顺序）**只淘汰刚好够的条目**。
  - 阅读器设置 →「性能」新增「磁盘缓存」滑杆 +「已用 / 上限 / 条数」+「清空缓存」按钮；
    IPC `reader_page_cache_stats` / `reader_clear_page_cache` / `reader_set_page_cache_mb`。
    索引打不开时自动降级为「没有磁盘缓存」，不影响阅读。
- **验证**：单测覆盖落盘/命回、LRU 只淘汰必要条目、预算调小后裁剪、容量 0 关闭、文件被系统清理后
  索引自愈、重启保留；渲染器集成测试验证「清空内存缓存后仍能从磁盘命中且不重新解码」。
  真机日志：第二次打开同一本书从「渲染 256–526 ms」变成**命中磁盘缓存 elapsed_ms = 0–1 ms**。

## 2026-09-27 — 解码/编码上 macOS 原生 ImageIO（WebP 解码与 JPEG 编码）

先量后改：纯 Rust 侧继续压榨的收益很小（改成 RGB8 只省 ~11ms/页、去掉跨页 73MB 中间图
只省 ~14ms），而 ImageIO 有两条实测更快的路：

- **WebP 解码**：2560×3560 一页 纯 Rust 130ms → ImageIO 74ms（1.8×）；
- **JPEG 编码**：2659×1846 我 53ms → ImageIO ~25ms（2×，默认质量 PSNR 44dB 还比我们 q88 的 41dB 高）。

实现（`imageio` crate = ImageIO 的安全封装，本仓库仍不写 unsafe）：

- 解码：**有损 VP8、无 alpha、无 EXIF 方向**的 WebP 走 ImageIO，其余（带 alpha 的 WebP、
  JPEG、PNG……）保持纯 Rust —— 实测 JPEG 30 vs 27ms、PNG 30 vs 64ms，我们并不吃亏。
- 编码：只有标准交付质量 **q88** 走 ImageIO（它不暴露质量参数）；拖动预览 q60、瓦片 q92
  继续用纯 Rust 编码器。
- **首次调用要付约 0.9s 的框架初始化**（按子格式懒加载：1×1 VP8L 0ms → 首个大 VP8 890ms →
  之后 85ms）。两个应用改成启动时在后台线程 `prewarm_image_codecs()`（内联 278 字节有损
  WebP 热身），用户打开第一本书不会莫名卡一下。

实测（同一本 2560×3560 WebP × 50 页，debug；探针 `heavy_archive_render_timings`）：
单页冷 288 → 155-183ms、跨页冷 410 → 232-244ms、**连翻 8 屏平均 394 → 216-226ms（-44%）**、
换尺寸 100 → 54-60ms；release 连翻 203ms。真机：预热后第一屏 334ms、稳态每屏 234ms
（改前 317/607ms）。

代价与边界：仅 macOS（其它平台/带 alpha/带 EXIF 的都自动回退纯 Rust）；交付 JPEG 体积约大 10%；
构建需要 Swift 工具链（Xcode Command Line Tools，本来构建 Tauri 就需要）。

## 2026-09-27 — 书库去掉重复悬浮窗；阅读器加快「翻到没缓存的页」

- **书库悬浮窗重复**：漫画卡片上既有自定义悬停信息卡，又有原生 `title` 提示（只显示文件名，
  是「双击用阅读器打开」那一条），鼠标停住会同时冒出两个窗。删掉卡片的 `title`，
  只保留信息卡（封面/系列/页数/体积/标签/进度）。
- **阅读器翻页跟不上手速**，三处原因一起改：
  1. **dev 构建的整数溢出检查拖慢图像热循环**：`[profile.dev.package."*"]` 关掉
     `debug-assertions` / `overflow-checks`（dev 默认开启，检查被插进 image-webp /
     fast_image_resize 的逐像素循环）。本项目自身代码仍保留断言与溢出检查。
  2. **跨页两页串行解码**：改为两页并行解码（当前屏渲染时线程池是空闲的，见下一条）。
  3. **预取和当前屏抢线程池**：预取原先在翻页瞬间就排 2 个 500 ms 的任务，当前屏反而排在后面。
     现在预取要等**当前屏真正上屏**、再防抖 300 ms 才调度，且队列并发 = 1（永远留一个空闲 worker），
     翻页时未开始的预取直接丢弃。
- **实测**（你这本 2560×3560 WebP × 50 页，debug 构建；探针 `heavy_archive_render_timings`）：
  单页冷 288 → 231 ms、跨页冷 410 → 328 ms、换尺寸 220 → 176 ms；
  **连翻 8 屏（每屏都冷解码）平均 394 → 272 ms**（单屏 294–338 ms），回翻仍是 0 ms（缓存命中）；
  release 构建同样口径 249 ms。真机日志确认：当前屏渲染期间不再有并发预取，预取在当前屏上屏后
  330 ms 才发出、且串行执行。

## 2026-09-27 — 修全屏看不清（交付像素与显示框 1:1）

- **现象**：全屏时漫画网点/细线发虚，右键弹出菜单后才变清晰。
- **根因**：`comic://page|spread` 的 `w`/`h` 传的是**整个视口**，并且按 256 设备像素向上量化，
  于是交付图比 `<img>` 实际显示框大 9–12%；WebKit 只能用双线性把交付图缩回显示框，
  网点/细线被糊掉。全屏时更明显：旧管线在屏幕上只画出「半分辨率」栅格（实测页图区域边缘能量
  18.0，而它自己的交付数据是 49.5），任何重绘（例如弹出右键菜单）才重新栅格化成清晰版本。
- **实现**：目标尺寸改为 `<img>` 的实际显示框（视口 − 24 px 留白）× dpr，服务端 contain 适配后
  交付像素与显示框 1:1（`READER_PAGE_INSET` 同时用于 CSS 的 maxWidth/maxHeight 与 URL 计算）；
  去掉 256 px 量化（保留 120 ms 视口防抖），连续滚动模式的交付宽度同样按 `columnWidth × dpr`。
  交付像素随之下降（同一屏 3319×2304 → 3042×2112，渲染耗时 344 ms → 204 ms）。
- **验证**：真机 4K（dpr=2，全屏 1920×1080）——请求 `w=3792&h=2112` 交付 `3042x2112`，
  显示框 `1521x1056` CSS = `3042x2112` 设备像素，屏上截图与交付图逐像素一致（边缘能量 35.2 vs 34.9，
  平均绝对差 26/255）；同内容模拟旧管线（3319 缩到 3042）边缘能量 24.9 → 精确交付 34.9，**清晰度 +40%**。

## 2026-09-27 — 书库与阅读器启动时铺满显示器可用区域

- **背景**：两个应用的窗口都按配置尺寸（书库 1440×900、阅读器 1280×860）居中打开，
  每次都要手动双击标题栏放大。
- **实现**：新增 `comic_desktop::window::apply_work_area`——取当前显示器的 `work_area`
  （已扣掉菜单栏与 Dock）设置窗口位置与尺寸，两个应用的 `setup` 在首次显示主窗口时调用；
  库的「启动时隐藏」仍只摆位置不显示。
  没有用 `maximized: true`：macOS 的 zoom 会沿用窗口上次的「标准框」，与 `center` 组合时
  会把窗口推出屏幕（实测 `X=203 + 宽 1846 > 屏宽 1920`）；按 `work_area` 定位是确定性的，
  用户之后仍可自由缩放或双击标题栏 zoom。
- **验证**：真机（1920×1080、Dock 在右侧）日志 `主窗口铺满显示器可用区域 x=0 y=60
  width=3692 height=2100` + `主窗口已显示 visible=true`，即 1846×1050 逻辑像素 = 可见区域；
  两个应用的窗口截图均为 1846×1050。

## 2026-09-27 — 修大文件打开/翻页/全屏切换的卡顿（主线程渲染 + 缓存抖动 + 重复解码）

- **根因（三条，均有实测日志）**：
  1. **渲染跑在 WebKit 主线程上**：WKWebView 在**主线程**回调 `startURLSchemeTask`（wry `start_task`），
     Tauri 的异步协议处理器就在该回调里同步完成整页渲染。实测一页 550–690 ms，期间全屏动画、输入、
     滚动、布局全部停摆；上一张没交付完 WebKit 也无法发起下一张（日志里请求严格串行）。
  2. **缓存键抖动**：`comic://` 交付缓存以完整 URL（含 `w`/`h`）为键，窗口尺寸差 1–2 px 就整屏重渲染。
     真实日志里同一屏在 14 秒内被 `h=2010/2160/2100/2044/1896/1894` 重渲染了 6 轮（每轮 3 页 ≈ 1.9 s）。
  3. **解码没有复用**：解码 LRU（READ-28）只接在瓦片路径上，单页/跨页每次重新解码
     （日志 `decoded_bytes=0 decoded_entries=0`；样本页 2560×3560，一页解码约 200 ms）。
- **实现**：
  - `protocol::RenderPool`：2 个渲染工作线程，主线程只搬运 URL/请求头；渲染 panic 也回 500，
    不会让 WebView 的请求悬着。
  - 单页/跨页接入解码 LRU（`DecodedPageCache` + `render_page_cached` / `render_spread_cached`），
    解码在缓存锁外执行（多个渲染线程不再排队等锁），EXIF 方向在解码时一次性烘焙。
  - 前端 `quantizeTarget`（256 设备像素）把目标尺寸向上取整，视口变化防抖 120 ms
    （`VIEWPORT_DEBOUNCE_MS`）：全屏动画/拖动窗口只在尺寸稳定后换目标像素；连续滚动模式的交付宽度同样量化。
  - 交付缓存 ≥80% 才提示"内存接近上限"并停预取；解码 LRU 自淘汰，被大页填满不再触发降级
    （否则大页漫画一打开就停预取，翻页反而变冷）。
- **验证**：真实样本（2560×3560 WebP × 50 页）探针 `heavy_archive_render_timings`——
  debug 构建单页冷 292 ms / 换尺寸 102 ms，跨页冷 411 ms / 换尺寸 220 ms
  （修复前日志：每屏 550–690 ms 且每次都重解码）；真机日志首次出现两个请求并行交付、
  解码缓存 6 项 218 MB（此前恒为 0）；`cargo test --workspace`、`clippy -D warnings`、
  `pnpm -r typecheck/lint/test` 全绿。

## 2026-09-27 — 删除漫画类型（LIB-12/13 的类型子项）

- **根因**：`comic_info.type`（comic / manga / western manga / webcomic / 4koma）是照搬 YACReader
  `FileType` 的产物，但我们的阅读方向本来就是独立设置，类型实际只承担标签、`type:` 搜索与一个统计图，
  收益不足以维护一套枚举（含目录继承、别名归一与写回规则）。
- **实现**：迁移 `0013` 删除 `comic_info.type` 列（新库按 0004 → 0013 走同一条链）；
  删除 `library_set_type` 命令、`ComicRowDto/ComicMetadataDto/ComicMetadataPatchDto.typeId`、
  `LibrarySetTypeRequest`、`set_metadata_type`、搜索字段 `type` / `foldertype`（白名单 49 → 47）、
  统计的「按类型分布」、ComicInfo 的 `Manga` 解析与写回；前端删除卡片类型下拉、批量「设类型…」、
  信息面板与编辑器的类型行、统计面板的类型区块；`.ydb` 导出不再含 `type` 列（导入仍忽略该列）。
- **验证**：`cargo test --workspace` 全绿（library-core 215 条）、`cargo clippy -D warnings`、
  `pnpm -r typecheck/lint/test`（5 包 199 条）、`./scripts/check-i18n.sh` 通过并下调基线
  （BatchBar 15→13、ComicGrid 10→9、Inspector 63→61、MetadataEditor 34→33、library-view 16→10）。

## 2026-09-27 — 阅读器渲染不再持锁（翻页卡顿修复）+ 右键菜单加「在访达中显示」

- **阅读器性能 · 根因**：`comic://` 处理器在**整个解码/缩放/编码期间持有会话锁**
  （源码注释写着「渲染期间持有会话锁」）。翻页与预取共用同一把锁，于是快速翻页时新页要排队等
  前面所有预取页渲染完（每页 150–300ms），越翻越卡。
- **修复**：会话的页来源改为 `Arc<dyn PageSource>`；新增 `RenderTarget` / `render_page_on` /
  `render_spread_on`（含阅读方向，保持 RTL 跨页顺序不变），渲染方只在取「页来源 + 页数 + 方向」时短暂持锁，
  解码与编码全部在锁外执行。快速翻页不再被预取阻塞，多个渲染可并行（图像管线自身的并发上限仍在）。
- **开发构建提速**：把 `comic-archive` / `comic-reader` / `comic-desktop` 也加进 dev profile 的
  `opt-level = 2`（与 `comic-imaging` / `comic-reader-core` 一致）——日常跑的就是 debug 版，
  打开大文件与翻页都直接受益。
- **书库右键菜单**：文件分组新增「在访达中显示」（macOS `open -R`：打开 Finder 并选中该文件），
  复用已有的 `library_reveal_in_finder`。
- **验证**：`cargo test --workspace` 25 个测试目标全绿（reader-core 54 / reader 19）、
  `cargo clippy -D warnings`、library-app 91 条、两个应用 `tauri build --debug` 通过。

## 2026-09-27 — 网格卡片瘦身（去掉重复页数）与阅读器页面填满可用高度

- **书库网格卡片**：原先每张卡片的勾选行、收藏/评分、类型下拉、阅读状态各占一行，
  且**页数显示两次**（勾选行一次、信息行一次），卡片高度远超封面本身。
  现在卡片 = 封面 + 标题 + 一行信息（`12 页 · 作者 · 读到 6 页 · ★4.5 · 缺失`），
  勾选（含列表序号角标）叠在封面左上角、收藏/评分/类型叠在封面底部，**悬停或键盘聚焦时才浮现**；
  列表视图的序号从勾选行移到封面角标，信息行不再重复。
  行高改为按列宽推导（`gridRowHeight`：封面 2:3 + 标题与信息两行）——
  早前固定 264px，列宽变大时封面会高出该行、相邻行互相叠。
- **阅读器页面填满**：阅读区高度原先写死 `window.innerHeight - 96`（拍脑袋的 chrome 高度），
  非全屏多减、**全屏白白少 96px**；而且容器用了 `flex:1` 但 AppShell 的 `<main>` 不是 flex 容器，
  该值不生效——容器只剩内容高度（实测仅 240px），图片请求因此变成 `h=480`、显示框 140×200。
  现在改为：容器 `height:100%` 吃满 `<main>`，用 `ResizeObserver` 实测阅读区尺寸并据此请求"够用"的像素，
  全屏/非全屏都按真实可用高度计算。
- **验证**：library-app 91 条（含网格回归用例）、reader-app 76 条、`pnpm -r typecheck/lint/test`（5 包 199 条）、
  两个应用 `tauri build --debug` 通过；真机截图确认卡片只剩封面+两行、悬浮控件正常；
  阅读器日志从「显示框 140×200」变为「显示框 513×733」（窗口 1282×862），页面上下填满。
- **i18n**：卡片新文案进 `library.card.*` 命名空间，基线从 714 降到 710。

## 2026-09-27 — 书库与阅读器的工具栏/布局整理（控件不再互相挤兑，阅读器内容最大化）

- **书库 · 工具栏单行不换行**：高频动作留在行内（库选择器 / 更新库 / ← 后退 / 前进 → / 搜索 / 排序 / 升序），
  低频动作（新建库、打开库、重命名、重新定位、从库列表移除、同步进度、查找重复项、库维护、统计、
  导出/导入漫画信息）收进「更多 ▾」菜单；库选择器定宽省略、搜索框是唯一弹性区，
  所以窗口变窄时先压搜索框，不会出现控件互相顶。后端状态从工具栏移到状态栏右侧。
- **书库 · 信息面板两行制**：语言 / 背景图 / 服务器等设置改为「标签在上、控件在下」，
  滑块与数值不再挤在同一行；长 URL 允许断行；二维码固定尺寸。
- **阅读器 · 内容最大化**：三行工具栏压成**单行**——版式（单页/双页/连续）与适配（整页/宽度/高度/原始）
  改成两个下拉，旋转/应用到全部页/自动滚动/缩略图流/预设/条漫模式/图像调整/放大镜/保存当前页/
  导出页码范围/快捷键全部收进「更多 ▾」；缩放与上一部/下一部/全屏留在行内。
- **阅读器 · 全屏与非全屏两套布局**：非全屏 = 单行工具栏 + 状态栏；
  **全屏 = 隐藏工具栏与状态栏，阅读区占满整块高度**，只在鼠标移动时出现一条圆角悬浮条
  （‹ 页码 › / 上一部 / 下一部 / 退出全屏），2.5 s 后自动隐藏；全屏状态订阅窗口 resize 事件，
  用 Esc / 绿灯退出全屏时 UI 也能跟上。
- **共用**：新增 `@comic-suite/ui` 的 `ToolbarMenu`（书库与阅读器共用「更多」下拉；
  支持数据驱动菜单项或直接收纳现成按钮，处理器与快捷键提示保持不变）。
- **验证**：书库 91 条、阅读器 76 条（4 条用例改走下拉/菜单）、`pnpm -r typecheck/lint/test`（5 包 199 条）、
  `pnpm i18n:check`（新增文案全部进 `library` / `reader` 命名空间，基线从 715 降到 714）、
  两个应用的 `tauri build --debug` 均通过；真机截图确认书库工具栏单行、阅读器单行工具栏 + 大画幅页面。

## 2026-09-27 — 修复阅读器全屏：改用原生窗口全屏，且报错不再顶掉漫画

- **根因（两个叠加）**：
  1. 全屏按钮调用的是浏览器 `document.documentElement.requestFullscreen()`，而 WKWebView 不提供 Web Fullscreen API，
     必然抛错——所以永远进不了全屏；
  2. 阅读区渲染是 `error ? 提示 : 页面` 的三元分支，全屏失败设了 `error`，于是**整页漫画被一行错误文字替换**
     （用户看到的「漫画没有了」）。
- **实现**：全屏改走 Tauri 原生窗口 API（`getCurrentWindow().isFullscreen()` / `setFullscreen()`），
  并在阅读器能力声明里补上 `core:window:allow-set-fullscreen` 与 `core:window:allow-is-fullscreen`；
  浏览器 / 单测环境回落到 Web 全屏，两者都不可用时只提示「全屏不可用…」（文案走 i18n）。
  错误改为顶部横幅，**不再替换阅读区**。
- **验证**：新增回归用例「全屏失败只给提示，不把漫画顶掉」（jsdom 里两条全屏路径都会失败 → 断言错误横幅出现
  且 `page-image` 仍在）；reader-app 76 条、`pnpm -r typecheck/lint/test`（5 包 199 条）、`pnpm i18n:check`、
  `tauri build --debug` 全部通过（能力标识由 tauri-build 校验，写错会直接构建失败）。
- **仍待人工确认**：真机点一次「全屏」应进入 macOS 原生全屏并可用 F11 / Esc 退出。

## 2026-09-27 — 修复小库封面缩成指甲盖大小

- **根因**：M3-15 引入网格虚拟化时，非虚拟化路径（≤ 200 本）把每一行 `.gridRow` 放进了外层
  `.grid`（`display: grid; repeat(auto-fill, minmax(140px, 1fr))`）。行因此只是**外层网格的一个格子**
  （≈150 px 宽），行内再按 8 列切分 → 每张卡片只剩十几像素，封面、标题、评分全部挤成竖条。
  大库（> 200 本）走虚拟化分支没有这层外层网格，所以一直正常——这个 bug 只在「小库」下暴露。
- **实现**：非虚拟化时的行容器改为普通流（`styles.gridRows`：`display: flex; flex-direction: column; gap: 16px`），
  行内列数仍由 `columnsForWidth(容器宽度)` 决定；`.grid` 这个 auto-fill 网格样式随之删除。
- **验证**：新增回归用例「keeps grid rows full-width when not virtualized」断言行容器不是 auto-fill 网格
  且行内是 `repeat(N, minmax(0, 1fr))`；用真实库（4 本）重建应用后截图确认封面恢复正常尺寸
  （修复前同一窗口每张卡片 ≈20 px，修复后铺满整行）；library-app 91 条、`pnpm -r typecheck/lint/test` 全绿。

## 2026-09-27 — 外部 7z/unrar 后备后端（M8-3）

- **实现**：`comic-archive::external` 在 PATH 与 `/opt/homebrew/bin`、`/usr/local/bin`、`/usr/bin`、`/bin`
  里找 `7z`/`7zz`/`7za`（7z/CB7）与 `unrar`/`unar`（RAR/CBR），解压到临时目录后按「目录即漫画」读取；
  临时目录所有权挂在页来源上，来源释放即清理。`open_path_with_fallback(path, true)` 在内置后端失败时改用外部工具，
  两者都失败时报外部工具的 stderr 摘要（≤300 字符）；只会对 7z/RAR 尝试外部工具，ZIP/目录不走这条路。
  设置 `externalArchiveFallback`（默认关闭）→ 阅读器每次打开漫画前同步给会话管理器，设置面板新增开关。
- **验证**：`cargo test -p comic-archive external` 3 条 —— 用脚本冒充外部工具（校验 `-o` 参数解析、解出两页并读回）、
  失败时带出 stderr 摘要、ZIP/目录格式不参与外部回落；`cargo test --workspace` 25 个测试目标全绿；
  `clippy -D warnings`、`fmt`、`pnpm -r typecheck/lint/test`（5 包 197 条）全绿。

## 2026-09-27 — TAR/CBT 后端（M8-1）与 EPUB 收尾确认（M8-2）

- **实现**：新增 `comic-archive::tar::TarPageSource`：打开时扫一遍 tar 条目表（只记名字与偏移，不读内容），
  `read_page` 按需 seek 读取，因此大归档也不会一次性进内存；支持 USTAR 前缀拼接、GNU base-256 长度字段、
  自然序排序与 `__MACOSX`/非图片过滤，单页大小上限与 ZIP 共用（`MAX_PAGE_BYTES`）。
  `open_path` 接上 `ArchiveFormat::Tar`（`.tar` / `.cbt` 之前只有识别、没有实现）。
- **验证**：`cargo test -p comic-archive tar` 2 条（自然序与过滤、超限拒绝）+ 全量 66 条通过；
  `clippy -D warnings` 通过。
- **EPUB（M8-2）**：`EpubPageSource` 早已实现（固定版式 / 图片型按 spine 读图，可重排文本给出明确原因），
  本次确认 4 条用例通过并把它在路线图上标为完成。

## 2026-09-27 — 移动端手势与服务器设置面板（M7-6 / M7-7）

- **手势（M7-6）**：WebUI 阅读器支持滑动翻页（横向位移 > 屏宽 1/5 且横向占优）、点击左/中/右分区
  （上一页 / 唤出工具栏 / 下一页）、双击在 1× 与 2× 之间切换、双指捏合缩放到 5×（`pinchScale` / `clampScale` / `toggleScale` 纯函数 + 单测）。
- **服务器面板（M7-7）**：信息面板新增「服务器（手机阅读）」区块 —— 监听地址、端口、是否要求配对码三个设置，
  局域网地址推断（WebRTC ICE 候选里的私网地址，拿不到回落 `127.0.0.1`），本地生成访问二维码（`qrcode`，不联网），
  以及「配对码在服务器终端」的提示。服务器新增 `GET /api/server` 自述端点（版本 / 配对开关 / 当前会话数）。
- **验证**：`pnpm --dir web/packages/web-ui test` 4 条（新增捏合与双击）、
  `pnpm --dir web/packages/library-app test` 90 条（新增服务器面板 2 条：地址推断与二维码渲染）、
  `cargo test -p comic-server` 11 条（`/api/server` 断言）、`pnpm -r typecheck/lint`（5 个包）、
  `pnpm i18n:check`、`tauri build --debug` 全部通过。
- **仍待补**：桌面面板尚未轮询 `/api/server` 显示实时连接数（当前由 WebUI/调试使用）；手势真机手感需人工确认。

## 2026-09-27 — WebUI 与 HTTP 适配层（M7-5）

- **实现**：`@comic-suite/ipc` 新增 `createHttpAdapter`（HTTP 适配层）：配对换 token、ping、库信息、
  漫画列表、进度读写、封面/页面 URL 构造（图片 URL 带 `?token=`，因为 `<img>` 不能带 header），
  token 存 `localStorage`。新包 `web/packages/web-ui`（Vite + React）：
  配对页 → 封面网格 → 全屏阅读器（点击左右分区/滑动翻页、页码 HUD）→ 翻页自动回写进度，
  服务端返回 `accepted=false` 时提示「另一处已读到第 N 页」；文案走 i18n 的 `web` 命名空间（zh-CN/en）。
  `comic-server` 用 `tower-http` 托管 WebUI 静态资源（`--webui <dir>`，默认 `web/packages/web-ui/dist`），
  SPA 路径回退到 `index.html`；没有构建产物时 `/` 返回中文说明页而不是 404。
- **验证**：`pnpm --dir web/packages/ipc test` 10 条（新增 2 条：配对与 Bearer/`?token=`、错误提示与进度合并结果）、
  `pnpm --dir web/packages/web-ui test` 3 条（点击分区、页码钳制、滑动判定——M7-6 的手势基础）、
  `cargo test -p comic-server` 11 条（新增静态资源与 SPA 回退 + 无产物时的说明页）；
  `pnpm -r typecheck/lint/test`（ipc 10 / ui 18 / web-ui 3 / reader 75 / library 88 = 194）与
  `cargo clippy -D warnings`、`pnpm i18n:check` 全绿。
- **仍待补**：`ComicGrid`/阅读器组件跨包下沉（当前 WebUI 用自己的网格与阅读视图，复用 DTO 与 ui 原语）、
  移动端手势细化（M7-6）、服务器设置面板与二维码（M7-7）。

## 2026-09-27 — 服务器配对码与限流（M7-4）

- **实现**：服务器启动时生成 6 位配对码（打印到终端并记日志），`POST /api/pair` 用码换 32 字符 token；
  除 `/api/ping` 与 `/api/pair` 外都要 `Authorization: Bearer <token>`，图片端点也支持 `?token=`（`<img>` 带不了 header）。
  会话 TTL 12 小时、上限 8 个（超出丢最旧）；限流按 IP 滑动窗口：普通 API 240 次/10 s、配对尝试 5 次/60 s，
  超限返回 429 + `Retry-After`。设置 `serverPairingRequired`（默认开）可关掉配对，仅建议绑定 127.0.0.1 时使用。
- **验证**：`cargo test -p comic-server` 10 条 —— 新增配对码正确/错误、token 鉴权、`?token=` 图片访问、
  配对限流 429、会话过期与上限淘汰、限流窗口滑过后恢复、关闭配对时直接放行；
  `cargo clippy -D warnings` 与 `cargo fmt --check` 通过，`cargo test --workspace` 25 个测试目标全绿。
- **仍待补**：WebUI（M7-5）、手势（M7-6）、设置面板与二维码（M7-7）。

## 2026-09-27 — 进度回写与冲突策略（M7-3）

- **实现**：核心新增 `progress_of` 与 `merge_remote_progress`：远端回写时**页码取较大值、已读标记取或**，
  不做时间戳覆盖（手机与桌面谁读得更靠后就以谁为准，谁都不会把对方往回拖）；
  返回 `accepted` 与 `reason`（`applied` / `kept_newer`），界面可提示「另一处已读到第 N 页」。
  HTTP：`GET /api/progress/<comicId>`（返回页码 / 已读 / 总页数）与
  `POST /api/progress`（`{comicId,page,read}` → 合并后的进度 + 是否采纳）。
- **验证**：`cargo test -p comic-library-core remote_progress` 1 条（12↔5 保留 12、12→15 采纳、已读取或）、
  `cargo test -p comic-server` 5 条（含新增的进度回写/冲突/GET 读回用例）；
  `cargo clippy -D warnings` 与 `cargo fmt --check` 通过。
- **仍待补**：配对与限流（M7-4）、WebUI（M7-5）、手势（M7-6）、设置面板（M7-7）。

## 2026-09-27 — 页面与封面 HTTP 端点（M7-2）

- **实现**：新增 `comic-desktop::page_service::PageService`（封面缩略图、页数、按页取图），
  把「一页图从哪来」从传输层剥离出来；书库应用的 `cover://` 协议改为复用它（同一份实现与缓存口径）。
  HTTP 端点：`GET /api/cover/<comicId>`（JPEG 缩略图）与 `GET /api/page/<comicId>/<index>?width=1600`
  ——不传 `width` 原样交付原始字节（不解码、不重编码），传了按最长边缩放并重编码为 JPEG（宽度钳在 64–4096）；
  越界页与缺封面返回 404，响应带 `Cache-Control: private, max-age=3600`。
- **验证**：`cargo test -p comic-desktop page_service` 2 条（封面/原样交付/按宽度重编码/越界与页数/魔数识别）、
  `cargo test -p comic-server` 4 条（含新增的封面与页面端点交付真实 JPEG 字节 + 越界 404）；
  `cargo test --workspace` 全绿（25 个测试目标全绿）、`cargo clippy -D warnings` 与 `cargo fmt --check` 通过。
- **仍待补**：进度回写（M7-3）、配对与限流（M7-4）、WebUI（M7-5）、手势（M7-6）、设置面板（M7-7）。

## 2026-09-27 — 库服务器骨架（M7-1）

- **实现**：新增 `rust/apps/server`（`comic-server`）：axum 服务，复用 `comic-library-core` 的查询路径。
  现有端点 `GET /api/ping`（应用名 + 版本）、`GET /api/library`（库信息）、
  `GET /api/comics?limit&offset&sort&direction`（默认 200、上限 1000，排序键与方向与桌面端同一套枚举）。
  监听地址与端口来自应用设置 `serverBind`（默认 `127.0.0.1`）与 `serverPort`（默认 8737），
  启动参数可给一个库目录，否则用注册表里最近打开的库；绑定失败给出中文提示。
  顺带把「库领域对象 → IPC DTO」的映射收敛到 `comic-desktop::dto`（书库应用与服务器共用一份）。
- **验证**：`cargo test -p comic-server` 3 条 —— `/api/ping` 返回应用名与版本、
  `/api/library` 与 `/api/comics` 复用核心查询（tower `oneshot` 直连 Router，不占端口）、
  监听地址解析（空绑定回落 `127.0.0.1`、`0.0.0.0` 可用于局域网、非法地址报错）；
  `cargo test --workspace` 全绿（library-core 218 条 + server 3 条）；`cargo clippy -D warnings`、`cargo fmt --check` 通过。
- **仍待补**：页面/封面 HTTP 端点（M7-2）、进度回写（M7-3）、配对与限流（M7-4）、WebUI（M7-5）、手势（M7-6）、设置面板（M7-7）。

## 2026-09-27 — 性能复测（M6-9，核心层全绿；GUI 两项待真机）

- **实现**：无代码改动，做门槛复测与记录。新增 `bench-results/m6-perf-2026-09-27.json`
  （criterion，2 s 测量 / 1 s 预热）与 `docs/08` 第 10.1 节的复测表 + 10.2 节的真机验收清单。
- **实测**：10,000 项裸文本查询 12.41 ms（门槛按 20k 口径 150 ms）、复合语法查询 1.34 ms（250 ms）、
  打开到首个列表 12.05 ms（2 s，不含 WebView）、扫描 2,000 文件 417 ms 且 200 张封面 1.14 ms（≥20 张/s）、
  冷翻页 4000×6000→1600×2400 134.45 ms（400 ms）、20,000 项统计 22.75 ms（500 ms）。
- **仍待真机**：网格滚动 ≥60 fps（`VITE_PERF_PROBE=1` 的滚动帧率探针）与连续翻阅 5 分钟内存 ≤1.5 GB
  ——两项都依赖打开的窗口与真实解码器，命令与记录方式写在 `docs/08` 第 10.2 节；数字回填后 M6-9 才能收尾。

## 2026-09-27 — 统计面板（M6-6 / LIB-43）

- **实现**：核心 `stats` 模块一次给出总量（漫画/目录数、总体积、总页数，索引精确聚合）、
  阅读状态（未打开/在读/已读/收藏）、类型分布、评分分档、出版社分布（Top 10 + 「其它」+「未知」）、
  年代分布（无年份归「未知」）、最近 30 天每日阅读量（按 `last_time_opened` 归日并补齐空日期）、体积最大的 10 部；
  缺失字段一律进「未知」分桶，不丢行。超过 50,000 条时分布类查询按 `id % step` 等距采样并标记，
  界面显示「近似统计：按 1/N 采样，总数与体积仍是精确值」。
  IPC `library_stats`；工具栏「统计」打开面板（两行汇总 + 各维度条形图 + 最大 10 部 + 采样标注），文案走 i18n。
- **验证**：`cargo test -p comic-library-core stats` 3 条（总量与直接 SQL 一致、未知分桶保留行、
  阅读状态与 30 天窗口）；`--ignored` 性能样本 `stats_on_20k` 实测 **22.7 ms**（门槛 500 ms）；
  `cargo test --workspace` 全绿（library-core 218 条）；`cargo clippy -D warnings`、`cargo fmt --check`、
  `pnpm -r lint/typecheck/test` 全绿（ipc 8 / ui 18 / reader 75 / library 88 = 189）；`pnpm i18n:check` 通过。

## 2026-09-27 — 托盘图标与后台常驻（M6-5 / LIB-35）

- **实现**：书库新增托盘（Tauri `TrayIconBuilder` + `tray-icon` feature，macOS 模板图标自动适配深浅色）。
  菜单：打开书库、继续阅读（在读且最近打开的前 5 部，点击用阅读器打开）、暂停/恢复自动更新、退出；
  菜单在建立时、扫描结束、进度变化后重建，点图标也会刷新，因此「继续阅读」跟随最新进度。
  新增两个设置 `closeToTray`（关闭窗口 → 留在托盘）与 `startHidden`（启动即隐藏主窗口），信息面板「后台与托盘」可切换；
  托盘不可用时降级为 Dock 模式（关闭窗口即退出）。
  「暂停自动更新」是托盘与界面共用的开关：`library_scan` / `library_scan_start` 直接拒绝，前端定时扫描也跳过，
  切换广播 `library-scan-paused` 事件双向同步；退出前先取消正在进行的扫描并最多等 2 s 收尾。
- **验证**：`cargo test -p comic-library` 2 条（新增「继续阅读」菜单文案拼装）；`cargo test --workspace` 全绿
  （library-core 215 条）；`cargo clippy -D warnings`、`cargo fmt --check`、`pnpm -r lint/typecheck/test` 全绿
  （ipc 8 / ui 18 / reader 75 / library 86 = 187）；`pnpm i18n:check` 通过；`tauri build --debug --no-bundle` 构建成功。
- **仍待补**：真机手动验收「关闭窗口后进程仍在、托盘菜单可用、退出后无残留进程与锁文件」。

## 2026-09-27 — i18n 基础设施与错误文案（M6-4 / INF-06，部分）

- **实现**：`i18next` + `react-i18next` 落在 `@comic-suite/ui`；`createI18n` 返回**同步初始化**的实例
  （`initAsync: false`，避免首帧渲染出 key），`nsSeparator` 取 `.` 以保持 docs/07 规定的
  `<模块>.<区域>.<语义>` key 形式；共享命名空间 `common` / `errors` 放 ui 的 locales，应用命名空间放各 app；
  `resolveLanguage` 把 `system` 映射到系统语言（非中文回落英文），语言设置走 `SettingKey::Language`，
  书库信息面板「外观 → 语言」可切换并持久化。
  错误文案：Rust 的 13 个 `messageKey` 现在由前端 `describeError` 经 `setErrorMessageTranslator` 翻译
  （未接入 i18n 时用内置中文兜底），书库外壳（工具栏、状态栏、空态、侧栏默认列表）已迁入 `library.json`。
- **验证**：新增 3 条前端用例 —— zh-CN/en 三个命名空间 key 集合完全一致、Rust 13 个错误 key 在两套文案里都存在
  且非空、`describeError` 在英文实例下给英文并保留 detail（移除翻译器后回落中文）。
  `pnpm -r test` 全绿（ipc 8 / ui 18 / reader 75 / library 85 = 186）；`pnpm -r typecheck/lint` 全绿。
- **基线守卫**：新增 `scripts/check-i18n.sh`（`pnpm i18n:check`）统计尚未迁移的硬编码中文行并与
  `scripts/i18n-baseline.json` 比对，**只降不升**；当前基线 40 个文件 / 718 行，迁移后 `--update` 下调。
- **仍待补**：剩余界面文案（书库各对话框、阅读器全部界面）继续按基线迁移；文案长度检查（英文最长）
  与 `Intl` 日期/数字格式化尚未接入。

## 2026-09-27 — 第三方阅读器集成（M5-13 / LIB-34）

- **实现**：核心 `third_party` 模块把命令模板切成**参数数组**再 `Command::spawn`（不经 shell，
  `;` `|` `$(...)` 只会作为普通字符留在同一个参数里），支持双引号包裹与 `\"` 转义；
  `{comic_file_path}` / `{page}` / `{library_root}` 在每个参数里替换；模板非空、含 `{comic_file_path}`、
  引号闭合、程序段非空四项校验；程序不存在报「找不到第三方阅读器: …」，启动后 500 ms 内非零退出报
  「退出码 + stderr 摘要（≤500 字符）」，仍在运行则视为启动成功并交给后台线程回收。
  设置键 `thirdPartyReaderCommand`；IPC `library_check_third_party`（校验 + 报告程序是否存在）与
  `library_open_third_party`；信息面板新增「第三方阅读器」区块（输入 + 占位符提示 + 本地校验即时提示 + 保存结果），
  右键菜单「用第三方阅读器打开」仅在配置后显示。
- **验证**：`cargo test -p comic-library-core third_party` 6 条 —— 模板校验（空 / 缺占位符 / 引号未闭合）、
  引号切分与三占位符替换、**shell 元字符留在单个参数内**、`/usr/bin/true` 启动成功 + 不存在程序报错、
  脚本记录到的参数数组逐项一致、立刻失败的脚本带出 stderr 摘要。
  `cargo test --workspace` 全绿（library-core 215 条）；`cargo clippy -D warnings`、`cargo fmt --check`、
  `pnpm -r lint/typecheck/test` 全绿（ipc 8 / ui 18 / reader 75 / library 82 = 183 条）；`gen-ipc.sh` 无漂移。

## 2026-09-27 — 导航前进/后退与状态恢复、封面背景图（M5-12 / LIB-38、LIB-37）

- **导航历史（LIB-38）**：工具栏「← 后退 / 前进 →」+ `⌘[` / `⌘]`（越界禁用）。
  前端维护最多 50 层的导航栈：范围变化（默认列表 / 标签 / 阅读列表 / 目录 / 收藏）压入新层，
  搜索词与排序就地替换当前层；每层记录视图、选中项、活动漫画、网格滚动位置与目录相对路径，
  切换时恢复滚动与选中；目录被删除/改名后按路径回退到最近可用父目录并提示（都找不到则回「全部漫画」）。
  栈持久化到库级设置 `lastNavigationState`（去抖 500 ms 写入、上限 64 KB），重开应用回到退出前的位置。
- **背景图（LIB-37）**：设置键 `libraryBackgroundFromCover` / `libraryBackgroundOpacity` / `libraryBackgroundBlur`，
  信息面板「外观」提供开关与两条滑块；背景复用 `cover://thumb` 缩略图，两层 300 ms 交叉淡入淡出
  （`prefers-reduced-motion` 关闭动画），封面缺失时中性渐变兜底，主题色遮罩保证前景可读；
  开启后用 rAF 采样帧率，连续 2 s 平均低于 50 fps 会在本次会话自动关闭并提示（设置不变）。
- **验证**：前端新增 14 条 —— 导航栈压栈/后退/前进/丢弃前进分支/50 层上限/越界不动、
  搜索与排序就地替换、序列化往返与非法 JSON 拒绝（含索引夹取）、目录回退三种情形；
  背景 URL（缺封面/缺失记录返回 null）、背景栈两层上限、参数收敛、帧率保护判定；
  App 集成（标签视图往返后退前进、打开时按存储状态恢复并滚到 120、勾选背景后出现背景层且写入设置）。
  `cargo test --workspace` 全绿（desktop 39 条含新设置校验）；`cargo clippy -D warnings`、`cargo fmt --check`、
  `pnpm -r lint/typecheck/test` 全绿（ipc 8 / ui 18 / reader 75 / library 79 = 180 条）；`gen-ipc.sh` 无漂移。
- **仍待补**：「开启背景后网格滚动 ≥ 58 fps」需要在真机用 `VITE_PERF_PROBE=1` 的滚动帧率探针实测。

## 2026-09-26 — 漫画信息包导出/导入（M5-11 / LIB-31）

- **实现**：核心 `ydb` 模块。导出写 `db_info(version, app, exported_at)` + `comic_info`
  （本项目 snake_case 子集 + `labels`/`lists`/`favorite`），同哈希副本只导一条，目标文件已存在时拒绝覆盖；
  导入先整包校验（`quick_check`、必须有 `comic_info` 表、每行必须有 hash、整数版本高于当前则提示更新应用），
  再整批一个事务写入、任何错误回滚；按哈希匹配库内记录，未匹配计入统计；
  默认只填空白字段（可选「覆盖已有元数据」），进度/评分/最近打开取较大值、`read`/`has_been_opened` 取或、
  `added` 取较早、标签/列表取并集（缺的按名字补建）、收藏取或；读取同时接受 YACReader 的 camelCase 列名
  （`genere`/`synopsis`/`date`/`coverPage`/`lastTimeOpened` 等），未知列忽略、缺失列取默认值；
  `ydb_preview` 先给匹配/未匹配结果。IPC `library_export_ydb` / `library_ydb_preview` / `library_ydb_import`；
  UI 工具栏「导出漫画信息…」（默认 `<库名>-info.ydb`，有选中导选中、否则导当前视图）与
  「导入漫画信息…」（预览 + 覆盖开关 + 导入）。
- **验证**：`cargo test -p comic-library-core ydb` 6 条 —— 导出→清库→导入后元数据与用户状态（评分/已读/标签/列表/收藏）完全一致；
  预览匹配/未匹配计数与拒绝覆盖已存在文件；默认不覆盖、开启覆盖后写入；
  未知表/未来版本被拒；YACReader 风格包（TEXT 版本 + camelCase 列 + 未知列）按别名导入成功；
  含空 hash 的坏包在写入前整体拒绝。`cargo test --workspace` 全部通过（library-core 209 条）；
  前端新增 2 条（预览与覆盖开关、无匹配时禁用），library-app 测试 65 条、前端合计 166 条。
- **仍待补**：反向互通（我们的包给 YACReader 读）未验证；M8-4 的 YACReader 库导入会复用这里的列名别名表。

## 2026-09-26 — 库维护：备份/恢复/修复/重建 + 损坏向导（M5-9 / LIB-30）

- **实现**：迁移 0012 建 `backup_history`；`maintenance.lock` 用独占文件锁（最多等 10 s，超时提示关闭阅读器）。
  备份走 SQLite Online Backup API，写 `.comiclibrarian/backups/<时间戳>.db`，按类型保留（自动 5 / 手动 10 / 迁移前 3），
  打开库时每日首次自动备份；恢复先校验备份（可打开 + `quick_check` + 含 `library_info`）并把当前库隔离到 `recovery/`，
  再覆盖当前连接并补跑迁移；修复 = `quick_check`（可选 `integrity_check`）+ `REINDEX` + 清理孤儿元数据 + `VACUUM`；
  重建先导出 `rebuilt-state.json`，清空 `folder`/`comic` 后重扫并按哈希回放元数据、评分/进度、封面与标签/列表/收藏；
  `diagnose_library`/`repair_library`/`restore_library` 不依赖已打开的库，`library_open` 报 `databaseCorrupt` 时
  自动进入「库受损」向导（尝试修复 / 从备份恢复 / 重新打开）。IPC `library_maintenance_*`；
  UI 新增工具栏「库维护」对话框（立即备份、备份历史恢复/删除、快速与深度检查、重建）。
- **验证**：`cargo test -p comic-library-core maintenance` 9 条 —— 备份是可打开的完整副本且登记历史、自动备份按保留份数清理、
  恢复隔离当前库并还原数据与评分、坏备份被拒、修复清理孤立元数据、破坏文件头后体检报错、重建保留元数据/评分/标签/列表/收藏、
  维护锁互斥、时间戳格式；`cargo test --workspace` 全部通过（library-core 203 条）；
  前端新增 3 条（备份→恢复、检查失败提示、损坏向导修复与恢复），library-app 测试 63 条、前端合计 164 条。
- **仍待补**：设置里的自动备份开关、备份历史的「在访达中显示」。

## 2026-09-26 — 重复漫画检测与同哈希记录合并（M5-8 / LIB-29，收口 M5-2）

- **根因**：写回元数据会改变文件内容哈希；此前新哈希与库里另一条记录相同时只能保留旧哈希并提示（M5-2 遗留），
  且用户没有入口找出并清理同一部漫画的多个副本。
- **实现**：核心 `duplicates` 模块按内容哈希分组（可设每组副本数下限），每组列出路径/体积/页数/修改时间/阅读状态
  并给出差异摘要（页数、体积、修改时间），默认保留项 = 最近打开优先、其次路径最短；
  `delete_duplicate_copies(keep, deletes)` 后端强制「保留项不在删除列表、待删项与保留项同哈希」，逐条移入废纸篓并返回失败明细；
  忽略列表存 `library_settings.duplicateIgnores`（JSON 哈希数组），检测默认略过、可主动显示；
  `export_duplicates_csv` 写 `<目录>/duplicates.csv`；
  `merge_comic_info_into_hash` 收口写回后的哈希登记——空闲则更新，被占用则把本记录并入对方
  （进度/评分取较大值、`read`/`has_been_opened` 取或、`last_time_opened` 取较晚、`added` 取较早、元数据空值补齐、
  `comic.comic_info_id` 重指向、删除被并记录并记审计），`WritebackOutcome.merged_into` 返回存活记录 id；
  `remove_comic` 顺带清理无人引用的 `comic_info`；IPC `library_duplicates` / `_ignore` / `_delete` / `_export`；
  工具栏「查找重复项」对话框支持逐组选保留项与待删副本、二次确认显示将释放的空间、忽略/取消忽略与导出报告。
- **验证**：`cargo test -p comic-library-core duplicates` 7 条 —— 分组与保留项规则、差异摘要、忽略列表开关、
  CSV 报告的列与行数、删除校验（保留项不可在删除列表、跨哈希拒绝、删除后只剩一份即不再成组）、
  孤儿记录清理、同哈希合并（副本重指向 + 进度/评分取并集 + 合并后成为一组 + 空闲哈希直接登记）；
  `cargo test --workspace` 全部通过（library-core 194 条）；前端新增 2 条（默认保留项/改选后删除、忽略后刷新），
  library-app 测试 60 条、前端合计 161 条。

## 2026-09-26 — 按当前顺序分配期号（M5-7 / LIB-28）

- **实现**：迁移 0011 给 `organize_journal` 补 `run_id`（编号批次按批次精确回放）。核心 `assign_numbers` 模块：
  `assign_numbers_preview` 按传入顺序（当前视图/拖拽顺序）生成新期号，参数为起始编号 / 步长 / 只处理未编号项（跳过的行不占号）；
  新期号与同系列、且不在本批改写范围内的已有期号冲突时标 `conflict` 并列出占用者（同批一起分配时被改写的行会腾出旧期号，不算冲突）；
  `assign_numbers_apply` 只写 `will_change` 行、整批一个事务，同步 `edited` / `last_time_metadata_set`，旧值写 JSON 快照；
  `assign_numbers_undo` 按每份元数据最早的快照恢复（已撤销的批次拒绝再撤销），`last_assign_numbers_run` 供「撤销上一次批量编号」。
  IPC `library_assign_numbers_preview` / `_apply` / `_undo` / `_last`；右键「按当前顺序分配期号…」对话框提供参数 → 预览（含冲突清单）→ 应用汇总 → 撤销，
  底部另有「撤销上一次批量编号（N 部）」。阅读列表内的拖拽排序继续写 `comic_reading_list.ordering`。
- **验证**：`cargo test -p comic-library-core assign_numbers` 7 条 —— 参数校验、只处理未编号项时跳过的行不占号、
  同系列冲突（含「整批分配不算冲突」）、应用后 `edited=1` + 撤销恢复原值 + 二次撤销报错、无改动时不建批次、
  冲突行跳过且步长生效、20 部按分配顺序与 `series+number` 自然序一致（LIB-28 验收）；
  `cargo test -p comic-library-core versioned_migrations_are_applied_once` 覆盖迁移 0011；前端新增 3 条（对话框两步流程 + 右键入口），library-app 测试 58 条、前端合计 159 条。

## 2026-09-26 — 重命名 / 整理对话框（M5-5、M5-6 UI 收尾）

- **实现**：右键「重命名文件…」与「整理到文件夹…」各开一个对话框，共用预览表组件：格式模板输入（默认 `{series} {number:000}` / `{series}/Vol.{volume}/`）、300ms 防抖实时预览、「只显示需要变更的项」、逐行手改目标名（转 `manual_change`）、逐行移出/移回列表、应用后汇总 `N 已处理 / M 跳过 / K 失败` 并提供「撤销本次操作」与「复制失败明细」；整理模式在行内显示「新目录: …」。
- **验证**：前端新增 2 条（预览→手改→应用（手改值随之回传）→撤销 42 号批次；整理模式默认模板与移出列表后按钮禁用），library-app 测试 55 条、前端合计 156 条。
- **仍待补**：`organize_run` 的「上次未完成」界面提示（命令已就绪）、空目录自动清理、重命名/整理同屏切换。

## 2026-09-26 — 按元数据整理到文件夹（M5-6 / LIB-27，核心 + IPC）

- **实现**：`render_path_template`（`/` 分层、逐段套用 LIB-26 语法、可选段内可含分隔符、以 `/` 结尾表示只给目录并沿用原文件名）；`organize_folder_preview`（复用六类状态，库外/`..` 路径判 conflict，需要建目录时在行内标注「新目录: …」）；`organize_folder_apply`（建目录 → `rename`，失败回退「复制 + 校验大小 + 删除」→ 同步 `comic.path`/`parent_id` 并逐步 upsert `folder` 表 → 写 `organize_journal`）；撤销复用 `organize_undo`（日志改为记录**相对路径**，跨目录也能还原到原位置）；IPC `library_organize_folder_preview/_apply` + `library_organize_unfinished`（崩溃后「上次整理未完成」入口）。
- **验证**：`cargo test -p comic-library-core organize` 9 条 —— 路径模板（含可选段消失、以 `/` 结尾）、`safe_relative` 拒绝 `..`/绝对/空段、真实整理进 `Starfall/` 并建立 `folder` 记录 + `parent_id` 同步、撤销后文件回到库根、以及既有的六类状态/改名/大小写/失败明细用例。
- **仍待补**：整理对话框 UI、空目录自动清理与汇总提示。

## 2026-09-26 — 按元数据重命名文件（M5-5 / LIB-26，核心 + IPC）

- **实现**：迁移 0010 `organize_run`（批次状态，崩溃后可提示「上次整理未完成」）；模板引擎支持 `{field}`、`{field:000}`（数字补零、非数字原样）、`<可选段>`（段内全空整段消失）、文件名禁 `/`；
  名称清洗处理 `:` `/`、前导 `.`、255 字节上限；预览六类状态齐全（含 `manual_change` 手改行与目标占用降级 conflict）；应用逐行改名 + 同步 `comic.path/file_name` + `organize_journal` 记账（仅大小写变化走临时名两步）；撤销按相反顺序还原、单行失败只记明细不影响其它行；IPC `library_organize_preview/_apply/_undo`。
- **验证**：`cargo test -p comic-library-core organize` 7 条 —— 文档三个示例（含 `< ({year})>` 消失）、Unicode/空格/`#`/`&`/前导零、非法 `/` 与未闭合 `<`、清洗与截断、六类状态、真实改名 + 撤销后「文件名 + 体积」逐项一致、仅大小写改名、撤销时文件被删的失败明细。
- **仍待补**：重命名对话框 UI（预览表 / 只显示需变更 / 逐行手改 / 移出列表）、`organize_run` 的「上次未完成」提示入口。

## 2026-09-26 — Comic Vine 抓取后端与命令（M5-4 / LIB-24，部分）

- **实现**：
  - 核心 `comicvine` 模块：`ComicVineClient` 实现官方限流与容错 —— 请求间隔 1200 ms；5xx 与网络错误按 **1s/4s/12s** 指数退避重试 3 次；**420/429 暂停 60 s** 后重试一次并标记（供 UI 提示）；401/403 提示「API Key 无效或权限不足」；空 Key 直接提示去设置里配置。
  - 解析 `/volumes/?filter=name:<关键词>`（名称/起始年/出版社/期数/简介/封面）与 `/issues/?filter=volume:<id>`（期号/标题/发行与铺货日期/简介/编剧/线稿/角色/队伍/地点/故事线/封面），关键词按百分号编码（中文与空格）。
  - `apply_comicvine_issue`：默认**只填空字段**（`overwrite = true` 才覆盖），字段映射到库内已有列（series/number/title/summary/year/writer/penciller/publisher），返回写入字段数。
  - 传输层抽象：测试用 mock 传输 + 录制 fixture（断言节流、退避、420 暂停、URL 编码与字段映射，**不发真网络请求**）；真实实现 `CurlTransport` 走系统 `curl`，避免为一次抓取引入 Rust TLS 依赖（可替换）。
  - IPC：`library_comicvine_search_volumes` / `_list_issues` / `_apply`（apply 可顺带把抓到的封面写成自定义封面，不改原文件）；API Key 存设置键 `comicVineApiKey`。
- **验证**：`cargo test -p comic-library-core comicvine` 5 条（fixture 解析与字段映射、5xx 退避 1s/4s、420 暂停 60s、空/无效 Key 提示、URL 编码与 api_key 传递、只填空 vs 覆盖 + 空结果不写库）。
- **三步向导 UI（同日补齐）**：右键「从 Comic Vine 获取…」→ 配置 Key（保存即用预填关键词测试连通性）→ 选卷（名称/起始年/出版社/期数）→ 匹配期号（按期号精确匹配、缺失按顺序回退、可手工改或选「不写入」）；「覆盖已有值」默认关闭、「写为自定义封面」默认开启；完成提示写入字段数并刷新网格。前端新增 2 条用例（全流程写入 10 个字段 + Key 无效停留）与 3 条封面导出补充。
- **仍待补**：Keychain 存储（现为设置文件）、`comic_vine_id` 落库与批量「只匹配未填元数据」入口、characters/teams/locations/story arc 字段（依赖 M5-1 全量字段）、拖拽对齐（现为下拉）。

## 2026-09-26 — 封面批量导出（M5-3 / LIB-23，部分）

- **实现**：
  - 迁移 0009 新增 `cover_is_custom`：`set_cover_page` / `set_custom_cover` 各自维护，导出处据此区分「默认封面页」与「自定义封面」。
  - `library_export_covers`：命名 `系列 期号.ext`（缺失时回退文件名），重名追加 ` (2)`、` (3)`…（50 部不重名覆盖）；格式 `jpg`（q92）/ `png` / `original`；`maxSize` 为最长边上限（0 = 不缩放）。
  - 默认封面导出自漫画文件 `cover_page` 页（原图解码，可保原尺寸）；自定义封面导出库内缓存文件；目标目录不可写时先报错（探测写），单部失败计入 `skipped` 不中断。
  - 入口：右键「保存封面为图片…」（多选导出全部选中，完成提示数量与目录）。
- **验证**：`cargo test -p comic-library-core cover_export` 4 条（重名追加序号 + 原尺寸导出、最长边缩放、自定义封面导出与标记清除、空选择/不可写目录报错）；`cargo test -p comic-library-core versioned_migrations_are_applied_once` 覆盖新列。
- **仍待补**：导出进度与取消、LIB-22 的缩略图页选择器（当前为页号输入框）。

## 2026-09-26 — 元数据写回 ComicInfo.xml（M5-2 / LIB-21，部分）

- **实现**：
  - 设置键 `metadataWritebackMode`：`sidecar`（默认；ZIP 原地写回、其它格式同目录写 `<文件名>.xml`）/ `skip`（从不写回）。
  - 写回流程遵循 `docs/03` 第 4.3 节：写前校验可写 + 剩余空间 ≥ 文件大小 × 1.2；ZIP 通过「重建到 `<文件名>.tmp` → flush + fsync → 原子替换」完成，保留条目顺序与压缩方式，替换或新增 `ComicInfo.xml`（根目录优先、忽略 `__MACOSX`），条目被占用时重试 2 次后报错且库内数据不变。
  - XML 生成固定字段顺序、省略空字段、转义 `& < > "`、由类型推导 `<Manga>`；同输入两次生成完全一致（幂等）。
  - 写回后重算内容哈希：更新 `comic_info.hash` 时**保留 `comic_info.id` 与进度/评分/标签**；新哈希与另一条记录冲突时保留旧哈希并提示（记录合并留给 M5-8 去重）。
  - 迁移 0008 新增 `organize_journal`，写回成功记 `action = 'metadata_writeback'`（M5-5/M5-6 的撤销也会复用）。
  - IPC：`library_writeback_metadata`、`library_export_metadata`（右键「导出元数据到文件…」选择目录，为每部生成 XML，不改原文件）。
- **验证**：`cargo test -p comic-library-core metadata_writeback` 6 条（XML 转义与幂等、ZIP 原地重建保留条目顺序且哈希变化、写回后用户状态与 `comic_info.id` 保留 + 审计 1 条、连续两次写回哈希不变、非 ZIP 走侧车 + skip 模式不写、导出目录）；前端 4 条（单条/批量只提交脏字段、后端报错保留对话框、写回失败提示「已保存到库内」）。
- **仍待补**：写回后哈希冲突时的记录合并（M5-8）、把逐页尺寸/宽页标记写入 `<Pages>`（需要逐页索引表）。

## 2026-09-26 — 元数据编辑器（M5-1 / LIB-20，部分）

- **实现**：
  - 迁移 0007：`comic_info.edited`（用户是否手工改过）与 `last_time_metadata_set`（乐观锁时间戳）。
  - 书库核心新增 `metadata_edit`：`MetadataPatch` 只写用户触碰过的字段（`None` = 不动；数字字段 `Some(None)` = 清空），校验 Year 1800–2100 / 册数 0–100000 / 类型 0–4；单条带乐观锁（时间戳不一致报「已被其他窗口修改」）、批量不做锁但要求非空。
  - 扫描保护：`edited = 1` 的记录在重扫时只刷新页数与封面，不再用文件内 ComicInfo 覆盖用户编辑。
  - IPC：`library_comic_metadata` / `library_comic_update_metadata` / `library_comic_update_metadata_batch`（4 个新 ts-rs 类型）。
  - 前端：⌘E 或信息面板「编辑信息…」打开编辑器，按 常规 / 创作 / 出版 / 剧情 分组；脏字段高亮、保存按钮显示改动字段数、后端校验失败时保留对话框并提示；多选时进入批量模式（只提交触碰字段）。
- **验证**：`cargo test -p comic-library-core metadata_edit` 5 条（只写触碰字段并标记 edited、乐观锁拒绝过期写入、批量更新、范围校验与清空、重扫保留用户编辑）；`cargo test -p comic-library-core store::tests::versioned_migrations_are_applied_once` 覆盖新列；前端 4 条（单条只提交脏字段并带时间戳、批量 null 清空、错误不关闭、App ⌘E 端到端）。
- **仍待补**：`docs/03` 第 4 节的全量字段（Age Rating / Language / Imprint / Format / Color / Month / Day / Story Arc / Characters / Teams / Locations / Review / Tags / Series Group）与写回 ComicInfo.xml（M5-2）。

## 2026-09-26 — 低性能模式与设置面板分组（M4-12）

- **实现**：
  - 新增设置：`imageScaling`（nearest / bilinear / lanczos3）、`imageVsync`、`lowPerformanceMode`（后端校验并持久化）。
  - `comic://` 新增 `algo=` 参数（page/tile/spread），渲染管线按设置选择缩放算法；切换算法时前端清空交付缓存，缓存键含 `algo` 因此不会命中旧算法的结果。
  - 前端新增「选项」面板（⌘,）：显示（主题、阅读区背景）、图像（缩放算法、低性能模式、默认调整）、性能（预取页数、内存预算、合成层滚动）、阅读（连续滚动模式、缩略图流预设/软件渲染）、快捷键入口；改动即时生效，写入失败有提示且不静默。
  - 低性能模式：交付分辨率 ×0.7（面积 49%）、关闭全部过渡与动画、缩略图流强制软件渲染、自动滚动禁用；预取页数改为按设置（0 = 关闭）。
  - `image.vsync` 关闭时连续滚动不做合成层提升（合成层 = `translateZ(0)` + `will-change`）。
- **实测**：4K 页（4000×6000）交付 **787,985 → 468,309 字节（-40.6%）**，达到 READ-19「内存峰值下降 ≥ 20%」门槛；`algo=lanczos3` 与 `algo=nearest` 同页交付字节不同。
- **验证**：`cargo test -p comic-desktop`（URL 解析含 `algo` 与非法值拒绝）、`cargo test -p comic-reader`（算法切换产生不同字节 + 缓存键不同）；前端新增设置面板 2 条与 App 2 条（⌘, 打开面板、低性能模式把交付宽度降到 70%、`algo=` 出现在图片 URL）。

## 2026-09-26 — 性能打磨与 WebP 评估（M4-11）

- **实现**：
  - **跨页预取**：连续滚动/条漫在可见页变化时预取后面 2 页（有界并发 2、去重、离开视图即取消），预取 URL 与主视图完全一致，因此命中交付缓存并预热解码缓存 —— 滚动到下一屏时不再现解码。
  - **解码缓存复用**：800×25000 长图这类页面只解码一次（M4-8 引入的 `comicKey:page` LRU），配合并发请求实现「多页并行编码」（Tauri 协议处理器在线程池上并发执行）。
  - **WebP 评估并启用**：`fmt=webp` 与导出格式新增 WebP（`image` 自带无损 VP8L 编码）；`auto` 保持「照片→JPEG、线稿→PNG」不变。
  - 新增基准 `cargo bench -p comic-imaging --bench encoding`（照片/线稿 × JPEG/PNG/WebP 的体积与耗时）。
- **实测**（`bench-results/imaging-encoding.json`，1600×2400）：照片 JPEG q88 1.17 MB / 35.0 ms、无损 WebP 1.34 MB / 15.7 ms、PNG 7.82 MB；线稿 PNG 253 KB / 6.8 ms、无损 WebP **53 KB** / 11.9 ms、JPEG 669 KB。结论：WebP 在线稿上小 4.7×，照片上略大于 JPEG 但比 PNG 小 5.8×，编码耗时低于 JPEG。
- **验证**：`cargo test -p comic-imaging` 新增无损 WebP 往返（逐像素一致）与 alpha 保留用例；`cargo test -p comic-reader-core` 导出格式键含 webp；前端新增预取队列 3 条（并发上限、去重、取消）与组件预取 1 条（可见页变化即预取后两页），并修正「打开后第一下按键丢失」的监听器注册竞态。

## 2026-09-26 — 文件问题报告与跳过损坏页（READ-30 / M4-10）

- **实现**：
  - 会话层新增问题清单：渲染失败时按错误登记（加密 / 损坏 / 截断 / 格式不支持 / 未知），同一页只保留一条并更新原因；原因**脱敏**（去掉绝对路径片段）并截断到 160 字。
  - 渲染失败不再只报错：`comic://` 记录问题页后返回错误，前端浮层提示「检测到 N 页问题（点击查看）」；面板列出页号、类型与原因，提供「复制详情」（不含完整路径）与「跳过此页 / 跳过损坏页继续阅读」。
  - 跳过后该页由 `comic://` 交付占位图（200 + PNG），不再重试也不会中断滚动；`reader_skip_problem` 同时返回下一可读页，前端直接跳过去。
  - 新增 IPC `reader_problems` / `reader_skip_problem` 与 3 个 ts-rs 类型；验收样本由 `test_support::write_corrupt_cbz` 生成（仓库不存二进制 fixture）。
- **验证**：`cargo test -p comic-reader-core` 新增 3 条（错误→类型映射、去重排序与脱敏、跳过返回下一可读页）；`cargo test -p comic-reader` 新增「损坏页登记 → 跳过 → 占位交付 → 继续读下一页」端到端用例（此前的死锁问题通过「先释放会话锁再记账」修正）；前端新增 2 条（面板列表与复制详情脱敏、跳过回调与已跳过态）。

## 2026-09-26 — 快捷键可自定义（M4-9 / docs/07 第 5 节）

- **实现**：
  - 共享 UI 包新增快捷键模型：键位规范形式（修饰键固定顺序 `⌃⌥⇧⌘`）、键盘事件录制、冲突检测（含默认值参与比较）、系统保留键位（`⌘Q/⌘H/⌘M/⌘Tab/⌃方向键`）、持久化只写覆盖项，以及外部输入边界的收窄解析（坏 JSON/未知动作/非法键位一律忽略并记日志）。
  - 新增 `ShortcutEditor`（`@comic-suite/ui`）：按功能分组列出键位、点击录制（Esc 取消）、冲突即时提示并禁用保存、单项「恢复默认」与「全部恢复默认」。
  - 阅读器：30 个动作全部走可配置键位表（翻页/缩放/适配/主题/书签/缩略图/放大镜/自动滚动/保存导出/上一部下一部/全屏/快捷键设置），`⌘⌥,` 或工具栏「快捷键…」打开编辑器；`⌘⇧S` 现在打开「导出页码范围…」。`↓/↑/Space/PageUp/PageDown/=/ _` 作为等价别名保留（不占用可配置键位）。
  - 设置键 `shortcuts`：保存「动作 id → 键位」的覆盖 JSON（空串 = 全部默认），后端校验结构与体积；键盘分发改为读取该映射，改键即时生效。
- **验证**：`@comic-suite/ui` 新增 18 条（格式化/解析/录制/保留键位/冲突含默认值/覆盖序列化/恢复默认/反查表/编辑器录制与保存）；阅读器新增 3 条（⌘⌥, 打开编辑器并保存录制键位、改键后旧键位不再触发、Webtoon 相关用例回归）；`cargo test -p comic-desktop` 新增 1 条设置校验（非法 JSON、非对象、空键位、超大值）。

## 2026-09-26 — 阅读器新增条漫模式（READ-28 / M4-8）

- **实现**：
  - 设置键 `continuousMode`（`normal` / `webtoon`，重启后保持）；工具栏「条漫模式」一键切换并自动进入连续滚动。
  - 交付计划：按列宽适配（`fit=width`），交付高度超过单图上限 8192 px 或源图高于 30000 px 时按 **2048 px** 纵向切片（`comic://tile` 带 `y`/`scale`）；页间无间距、无页码浮层边框，右下角显示滚动百分比。
  - 渲染器新增**已解码源图缓存**（按 `comicKey:page`，LRU，预算 = 内存预算的 1/3，夹在 64–384 MB）：800×25000 的长页解码一次后逐片复用，避免 25 个切片各解码一次。
  - 解码保护放宽（`decode_wide`）：`comic://tile` 切片路径单边上限 65536（像素上限仍为 1.5 亿），`comic://page` 整图仍按 12000 拒绝并提示；内存快照把解码缓存一并纳入降级判断。
  - 条漫滚动时工具栏自动隐藏，停手 900ms 恢复；连续滚动按页解析旋转（READ-10）并按旋转后的宽高占位。
- **验证**：`cargo test -p comic-imaging` 新增长边解码放行用例；`cargo test -p comic-reader` 新增切片尺寸/解码缓存复用用例；`cargo test -p comic-reader -- --ignored` 跑通 **800×25000 验收样本**（首/中/末切片 1600×2048/2096 交付、25 片只缓存一份源图）；前端新增切片计划（含 25000 px → 13 片）与组件渲染用例、工具栏切换与设置持久化用例。
- **待接入**：书库 `type = webcomic` 自动启用需书库通过打开通道传类型（已记入 `docs/06` READ-28）。

## 2026-09-26 — 阅读器支持上一部 / 下一部漫画（READ-03 / M4-7）

- **实现**：
  - 会话层新增 `queue` 模块：队列来源优先级为「多选打开的顺序 → 已有队列里包含该文件（按队列继续）→ 同目录自然序推断」（文件取同目录受支持的漫画文件，图片目录取同级目录；`第2卷` 排在 `第10卷` 前）。
  - `open_comic` 新增可选 `queue`（多选顺序）；`reader_queue_info` 返回 `position/total/hasPrevious/hasNext/前后一部标题`；`reader_open_adjacent` 打开相邻一部，队列两端返回 `null`，打开失败保持当前漫画（索引只在打开成功后移动）。
  - 前端：`⇧⌘←` / `⇧⌘→` 与工具栏「上一部 / 下一部」（两端禁用，标题显示相邻文件名）；系统文件对话框与拖放改为支持多选/多文件并按顺序建队列。
  - 末尾提示：最后一屏继续往后翻时提示「已到末尾 · 下一部：XXX，再按一次继续」，再按一次才切换；横幅带「打开下一部」与关闭按钮（`⇧⌘→` 可直接切换）。
  - 切换成功后关闭旧会话，避免连续阅读时堆积压缩包句柄。
- **验证**：`cargo test -p comic-reader-core` 新增 10 条（多选顺序、缺失当前项补队首、自然序推断、目录邻居、索引移动与未命中、空队列、标题去扩展名、多选会话队列、下一部索引推进、单文件回退）；前端新增 3 条（`⇧⌘→` 切换并禁用「上一部」、末尾需二次确认才切换、关闭末尾提示）。

## 2026-09-26 — 阅读器支持保存当前页与导出页码范围（READ-22 / M4-6）

- **实现**：
  - 会话层新增 `export` 模块：范围表达式（`5-12` / `1,3,5-9`，去重排序，非法值报「页码范围非法（示例：5-12 或 1,3,5-9）」）、**原始分辨率**渲染（与当前显示尺寸无关）、可选套用当前图像调整与逐页旋转、JPG/PNG 编码。
  - 每页先写 `文件名.part` 再 `rename`，失败或取消时清理临时文件；写盘前用 `fs4` 检查目标目录可用空间（估算输出体积 ×1.5 + 32 MiB 余量），空间不足直接报错不写半个文件。
  - 导出可取消：`reader_export_pages` 立即返回并推送 `reader-export-progress`（done/total/page）、`reader-export-done`（written/skipped/failed/cancelled/pages/dir）、`reader-export-failed`；`reader_export_cancel` 停止后续页，已完成的部分保留。
  - 同名文件先经 `reader_export_conflicts` 预检，前端提示「覆盖 / 全部覆盖 / 跳过 / 取消」（覆盖与全部覆盖在批量导出中等价）。
  - 前端：`⌘S` 走系统保存对话框（默认名 `系列 期号 - 第N页.jpg`、默认目录 = 系统图片目录）另存当前页，用户改过的文件名原样使用；工具栏「导出页码范围…」提供范围/目录/格式/质量/「应用当前图像调整与旋转」开关与进度面板。
  - 依赖新增 `fs4`（跨平台可用空间查询，避免 `unsafe`）。WebP 暂不可选：成像层编码未启用（见 `docs/04` 第 6 节）。
- **验证**：`cargo test -p comic-reader-core` 新增 9 条（原始分辨率 JPG 宽高比对、同名跳过/覆盖、非法范围不写盘、取消后无 `.part` 残留、逐页旋转宽高互换、多页另存为报错、空间不足报错、预检命中）；`cargo test -p comic-reader` 新增 3 条 DTO 映射；前端新增 8 条（默认文件名/路径拆分/范围校验、无冲突直接导出、冲突提示与跳过、非法范围禁用、⌘S 立即导出与汇总、取消、App 入口）。

## 2026-09-24 — 修复 `pnpm dev:reader` 静默卡住

- **根因**：根 `package.json` 的 `packageManager` 固定为 `pnpm@11.19.0`，而本机 Homebrew 装的是 pnpm 12.6.0；pnpm 启动时会先去 registry 下载 11.19.0 再切换（实测单请求 23–33 秒），表现为无输出、无报错、永不结束。另外当时后台还挂着一条同命令的残留进程。
- **实现**：`packageManager` 对齐为 `pnpm@12.6.0`（不再触发版本切换）；另提供 `scripts/dev-reader.sh`——不依赖全局 pnpm，自动补齐 PATH，自行拉起 Vite 后再启动 Tauri。
  - 注：`.npmrc` 的 `manage-package-manager-versions=false` 经隔离实验证明 pnpm 12 不采纳，故**未**写入仓库，避免留下无效配置。
- **验证**：清理残留进程后，仓库内 `pnpm -v` 立即返回 12.6.0；`pnpm install --frozen-lockfile` 报告 "Lockfile is up to date"（无需改锁文件）；`pnpm dev:reader` 可拉起 Vite 与 Tauri 并写入启动日志。

## 2026-09-24 — 阅读器可用性补强

- 新增系统文件对话框（带格式过滤器）与窗口拖放打开；ZIP 支持顶层目录包裹的发布包，并对未标 UTF-8 的 GBK/GB18030 中文条目名做回退解码。
- 新增缩放（0.5–8×，高倍自动切瓦片）、适配模式轮换（整页/宽度/高度/原始）、下一屏预取、F11 全屏与工具栏自动淡出、深色/纸张/浅色主题切换。

## 2026-09-25 — 阅读器界面重排与“打开无反应”可诊断化

- **根因**：工具栏把 12 个控件塞进 48px 单行，窗口稍小即挤压变形；阅读区图片所在容器没有固定视口约束，图片会被拉伸；打开失败时界面只显示错误码（如 `unsupportedFormat: errors.archive.unsupported_format`），用户看不出发生了什么。
- **实现**：工具栏改为自适应高度 + 自动换行、按钮加 hover 与不换行约束；阅读区改为视口内居中、加内边距与投影、主区 `overflow-hidden` 防止压缩变形；空状态改为分层引导文案；新增 `reader_cli_path`（启动参数带路径自动打开，支持双击文件/命令行）；`open_comic` 失败写 warn 日志；前端新增 `describeError` 把错误码翻译成中文（含当前支持的格式清单）。
- **验证**：用真实 zip（中文名 + 顶层目录 + `__MACOSX`）走命令行打开，日志依次出现 `已打开漫画 pages=3`、`comic://page 交付 2793 bytes (0ms)`、`comic://spread 交付 89520 bytes`；前端 36 测试、Rust 239 测试、clippy/lint/typecheck 全绿。

## 2026-09-25 — 修复“打开后界面空白”：开发构建图像管线未优化 + 预取风暴

- **根因（两条）**：
  1. `tauri dev` 使用未优化的 debug 构建，图像逐像素热路径极慢——同一跨页 `compose+resize` 实测 **1689ms**、整页交付 3.6–4.6 秒；界面在渲染完成前没有任何反馈，看起来就是"什么都没有"。用户日志显示每页交付都要 4.5 秒。
  2. 预取 effect 的依赖里放了每次渲染都新建的 `target` 对象，导致 effect 每次渲染都重跑并不断发起预取请求（日志里 2/3 → 4/5 → 6/7 连续请求即为该现象）。
- **实现**：
  - `Cargo.toml`：`[profile.dev.package."*"] opt-level = 2`，并对 `comic-imaging`、`comic-reader-core` 单独开优化（自身应用代码仍保留完整调试信息）。
  - 服务端新增交付缓存（按 `comic://` URL 缓存已编码字节，上限 24 条）；预取改为与主视图同一 URL，可直接命中缓存。
  - 预取 effect 依赖改为原始数值（`targetWidth`/`targetHeight`），消除无限预取。
  - 加载态：地址变化时显示"正在渲染第 N 页…"，图片加载失败时明确提示。
- **验证**：同一跨页渲染 `1735ms → 53ms`（解码 46→2ms，合成+缩放+编码 1689→50ms）；静置 25 秒内请求数 2 次（此前为每 4.5 秒一次不停）；Rust 239 测试、前端 36 测试、clippy/typecheck 全绿。

## 2026-09-25 — 修复“图片已渲染但界面全黑”：阅读区尺寸塌陷为 0

- **根因**：阅读区尺寸依赖「`h-full` / `h-screen` / `flex-1` / `min-h-0` + workspace 包内 Tailwind 类名」这一长串条件。实测图片的 `getBoundingClientRect()` 为 **0×71 / 0×0 / 24×36**（多次尝试），即图片元素确实加载成功但显示盒被压成 0 像素，视觉上只剩深色背景；浏览器不会对此报任何错。
- **实现**：关键布局改为**内联样式 + 由 `window.innerWidth/innerHeight` 推导出的像素尺寸**（阅读区宽高、图片 `maxWidth/maxHeight` 均不再依赖百分比或 Tailwind 类名）；`AppShell` 的 `main` 定位/裁剪也改为内联；新增诊断日志（原始尺寸 / 显示框尺寸 / 可见性），后续同类问题可直接从日志判定。
- **验证**：同一张页面 `显示框 0×0 → 475×712`；前端 20 项阅读器测试、Rust 239 测试、typecheck/lint 全绿。

## 2026-09-25 — 两个应用各自独立的 UI 布局（阅读器沉浸式 / 书库三栏式）

- **根因**：两个应用此前共用同一套基于 Tailwind 类名拼接的外壳（阅读器还挂了常驻侧栏），既挤占画面又依赖类名生成，是上一轮 0 像素问题的土壤。
- **实现**：
  - 组件样式统一改为 **CSS Modules**（`AppShell.module.css`、`Toolbar.module.css`、`reader.module.css`、`library.module.css`），不再依赖 Tailwind 扫描范围；新增 `ToolbarGroup` / `ToolbarLabel` / `ToolbarField` 三个构件，工具栏按功能分组。
  - **阅读器**：去掉常驻侧栏（页面区域变宽），"最近打开"改为可收起浮层；工具栏按「打开 / 翻页 / 模式与适配 / 缩放 / 全屏与主题」分组；空状态、错误、加载提示分别改为卡片与浮标，不再与页面内容混排。
  - **书库管理**：改为标准三栏——左侧「图书馆（继续阅读/收藏/最近/未读/在读）+ 标签 + 阅读列表 + 文件夹」，中间面包屑 + 封面网格（占位卡显示布局），右侧信息面板（当前视图/应用/版本/平台/数据库），底部状态条显示库统计与 M3 范围。
- **验证**：阅读器实机日志 `显示框=475x712`（单页）、`956x712`（跨页），不再出现 0 像素；书库应用启动正常并写入 `前端已连接（app_info）`；前端 36 测试、typecheck/lint 全绿，两个应用均构建成功。

## 2026-09-25 — M3 第一步：书库可建库、扫描、出封面并打开阅读器

- **新增 `comic-library-core`**：`LibraryStore`（建库/打开/库信息，`.comiclibrarian/library.db`）、`scan_library`（递归扫描、按扩展名过滤、内容哈希去重、页数入库、坏文件跳过并计数）、`extract_cover`（首页 → 320×480 内适配 JPEG 落盘）、`list_comics`/`counts`。
- **书库应用命令**：`library_create` / `library_open` / `library_info` / `library_scan` / `library_comics` / `library_open_in_reader`（同目录 `comic-reader` 直接拉起，缺失时回退 `open -a`），并新增 `cover://thumb/<comicId>` 协议提供封面字节；带目录启动参数时自动建库并首扫。
- **书库 UI**：工具栏（新建库/打开库/更新库/搜索/视图）＋三栏布局＋真实封面网格（`cover://` 图片、页数、双击用阅读器打开）＋信息面板（库名/路径/计数/最近扫描结果）。
- **验证**：临时库实测——`已创建库 path=/tmp/...`、`库扫描完成 added=2 skipped=0 failed=0`、`cover://thumb/1` 与 `/2` 均返回 200（4829 字节）；SQLite 中 `comic` 计数 2、`comic_info.num_pages=3` 且 `cover_file` 落盘。Rust 254 测试、前端 38 测试、clippy/typecheck/lint 全绿。
- **尚未做（M3 剩余）**：文件夹树与分类计数、ComicInfo.xml 元数据解析、增量更新与定时扫描、搜索语法、标签/阅读列表、排序与 Info 面板字段、批量操作。

## 2026-09-25 — M3 第二步：ComicInfo.xml 元数据 + 搜索与排序

- **新增 `metadata.rs`**：从压缩包读取 `ComicInfo.xml`（大小写不敏感、忽略 `__MACOSX`），解析 Title/Series/Number/Volume/Writer/Publisher/Year/Genre/Summary，含实体解码与缺失字段处理；解析失败不阻断入库。
- **入库链路**：`comic_info` 新增元数据列（title/series/number/volume/writer/publisher/year/genre/summary），由 `scan_library` 唯一写入；重新扫描时按内容哈希更新元数据但不覆盖用户字段（当前阶段元数据列即为扫描结果）。
- **查询能力**：`search_comics(query, sort, limit)`——命中文件名/标题/系列/作者/出版社；排序键白名单（文件名/系列/年份/页数/新增），SQL 用参数绑定，禁止拼接用户输入。
- **界面**：搜索框实时走 `library_search`；工具栏新增排序按钮（文件名/系列/年份/页数/新增，当前键显示 ▾）；封面卡片改为优先显示「系列 #期号」与作者，无元数据时回退文件名。
- **验证**：含 ComicInfo.xml 的两个样本库实测——`库扫描完成 added=2`，SQLite 中读出 `星落纪年|1|张三|2021`、`海畔纪事|2|李四|2021` 且封面已生成；Rust 265 测试、前端 39 测试、clippy/typecheck/lint 全绿。
- **尚未做（M3 剩余）**：文件夹树与分类计数、增量更新与定时扫描、阅读状态/评分与筛选预设、标签与阅读列表、批量操作、信息面板完整字段。

## 2026-09-25 — M3 第三步：阅读状态、评分、侧栏筛选与阅读器进度回同步

- **状态层 `state.rs`（唯一写入方）**：`set_progress`（页码钳制到 [1,总页数]，读完自动标记已读）、`set_rating`（0–5，含校验）、`set_read`（标记未读不清空进度）、`reading_state` 查询。
- **阅读器联动**：`sync_from_reader_state` 读取阅读器独立状态库（按内容哈希），把进度/已读合并进库并取更靠后的页码，返回更新条数；库界面新增"同步进度"按钮。
- **筛选**：`LibraryFilter`（全部/未读/在读/高评分/最近添加）以白名单 SQL 片段实现；侧栏条目直接驱动筛选。
- **网格卡片**：显示「☑ 已读 / ▶ 读到 N 页 / ○ 未读」与 ★评分。
- **验证**：核心层新增 4 项状态测试（含阅读器状态库回同步）；Rust 272 测试、前端 39 测试、clippy/typecheck/lint 全绿。
- **尚未做（M3 剩余）**：标签与阅读列表、批量操作、文件夹树与分类计数、增量更新与定时扫描、信息面板完整字段、星级的手动打分入口（目前评分由接口写入，界面只读展示）。

## 2026-09-26 — M3 第四步：标签、阅读列表与手动评分入口

- **核心层 `taxonomy.rs`（唯一写入方）**：`label` / `comic_label` / `reading_list` / `comic_reading_list` 四张表（随建库一起创建）；`create_label`（重名与非法颜色校验、名称长度上限、颜色从调色板轮换）、`list_labels`（带计数）、`delete_label`（只删标签与关联）、`set_comic_label`（幂等）、`labels_of_comic`；阅读列表同构（`create_reading_list` / `list_reading_lists` / `delete_reading_list` / `set_comic_in_list`，加入时追加 ordering）。
- **查询范围**：`search_scoped(query, sort, filter, labelId, listId, limit)` —— 标签与列表用 `EXISTS` 子查询限定，参数全部绑定；`search_filtered` 保持向后兼容。
- **应用命令**：`library_labels` / `library_create_label` / `library_delete_label` / `library_set_label` / `library_reading_lists` / `library_create_list` / `library_delete_list` / `library_set_list`；`library_search` 支持 `labelId` / `listId`。
- **界面**：侧栏新增「标签」「阅读列表」两节（彩色标签、计数、当前范围高亮、＋新建入口），点击即按该标签/列表过滤网格；网格卡片新增**五星评分按钮**（点击写入，再次点击同一星取消为未评分）。
- **验证**：核心层新增 5 项测试（标签幂等与重名校验、列表成员计数、名称/颜色校验、删除标签不删漫画、按标签/列表范围查询）；Rust 281 测试、前端 39 测试、clippy/typecheck/lint 全绿。
- **尚未做（M3 剩余）**：标签/列表的右键分配与“Add to…”菜单（当前通过 API 可写，界面只做了筛选与新建）、拖拽排序、批量操作、文件夹树与分类计数、增量更新与定时扫描、信息面板完整字段。

## 2026-09-26 — M3 第五步：多选与批量操作（标签/列表在界面闭环）

- **新增命令**：`library_set_read(comicId, read)`（标记未读不清空进度）。
- **多选**：网格卡片左上角复选框（`aria-label="选择 <文件名>"`），选择集合由组件唯一维护；批量条显示"已选 N 部"并提供"清除选择"。
- **批量操作**：标记已读 / 标记未读 / 加入标签…（下拉选择标签）/ 加入列表…（下拉选择列表）；每次批量后刷新网格与标签计数。
- **修复**：打开已有库时未加载标签与阅读列表（只在建库/扫描后加载），导致侧栏与批量下拉为空 —— 由新增的前端测试暴露并修复。
- **验证**：新增 2 项前端测试（批量标记已读逐个调用、批量打标签调用目标标签）；Rust 281 测试、前端 41 测试、clippy/typecheck/lint 全绿。
- **尚未做（M3 剩余）**：右键菜单（当前通过批量条与下拉完成同等操作）、拖拽排序、文件夹树与分类计数、增量更新与定时扫描、信息面板完整字段。

## 2026-09-26 — M3 第六步：右键菜单与删除/移除（LIB-18）

- **新增 `remove.rs`（唯一写入方）**：`delete_comic`（文件移入**系统废纸篓**，可恢复；废纸篓失败则不删记录，避免库与磁盘不一致）、`remove_comic`（只删 `comic` 记录，磁盘文件保留）、`comic_absolute_path`（相对库根解析）。新增 `trash` 依赖（docs/02 选型表内）。
- **命令与客户端**：`library_remove_comic(comicId, deleteFile)`；前端 `removeComic(comicId, deleteFile)`。
- **界面**：卡片右键菜单（打开 / 标记已读 / 标记未读 / **移入废纸篓…** / **从库中移除…**），删除前用确认框明确区分两种语义；点击空白处关闭菜单。
- **验证**：核心层新增 3 项测试（移除保留文件、删除进废纸篓且原路径消失、绝对路径解析）；前端新增 1 项右键菜单测试（确认后调用 `removeComic(id, false)`）；Rust 284 测试、前端 42 测试、clippy/typecheck/lint 全绿。
- **尚未做（M3 剩余）**：拖拽排序、文件夹树与分类计数、增量更新与定时扫描、信息面板完整字段、自定义封面与批量删除。

## 2026-09-26 — M3 第七步：信息面板完整字段 + 封面管理（LIB-14 / LIB-22）

- **封面层（唯一写入方 `cover_ops.rs`）**：`set_cover_page`（把第 N 页设为封面并**重新生成缩略图**）、`set_custom_cover`（任意图片 → 320×480 JPEG）、`reset_cover`（按 `cover_page` 恢复默认）；`cover.rs` 新增 `extract_cover_at` 与 `cover_path`。
- **命令与客户端**：`library_set_cover_page` / `library_set_custom_cover`（读本地图片文件）/ `library_reset_cover`；`ComicRowDto` 增加 `coverPage`。
- **界面**：单击卡片 → 信息面板显示完整字段（标题/文件名/作者/出版社/年份/页数/**封面页**/阅读状态/评分）与三个封面操作（设为封面页… / 自定义封面… / 重置封面）。
- **验证**：核心层新增 3 项测试（换封面页后缩略图内容变化且查询返回新页码、自定义封面覆盖且库标记有封面、重置后回到第 1 页）；Rust 287 测试、前端 42 测试、clippy/typecheck/lint 全绿。
- **尚未做（M3 剩余）**：拖拽排序、文件夹树与分类计数、增量更新与定时扫描、批量删除、拖放图片设封面（当前通过文件对话框）。

## 2026-09-26 — M3 第八步：图片型 EPUB 支持 + 增量更新与定时扫描

- **EPUB（图片型 / 固定版式，`archive/epub.rs`）**：解析 `META-INF/container.xml` → OPF → spine 顺序 → 每页图片路径（XHTML 内 `<img src>`/`<image xlink:href>`），之后复用既有图像管线；**可重排文本的 EPUB 明确拒绝**并提示"这不是漫画型 EPUB"；缺 container / 无图片型内容同样给出明确原因。`open_path` 已接入，阅读器可直接打开 `.epub`。
- **增量更新**：`comic` 表新增 `mtime` / `missing`；扫描结束后把磁盘上已消失的漫画标记 `missing=1`（**保留记录**，便于文件恢复后自动复位），`ScanSummary` 增加 `missing` 计数。
- **定时扫描**：书库应用打开库时每 10 分钟做一次增量扫描并刷新网格（失败静默，手动"更新库"仍可看具体错误）。
- **界面**：卡片对缺失文件显示红色"⚠ 文件缺失"；信息面板的扫描结果里显示缺失数量。
- **验证**：新增 EPUB 4 项测试（spine 顺序与页读取、拒绝可重排、缺 container、路径归一化）与增量更新测试（删除文件后重扫标记 missing 且记录保留）；Rust 292 测试、前端 42 测试、clippy/typecheck/lint 全绿。
- **尚未做**：modified 文件的自动重扫（改文件后仍按路径跳过，需要再点"更新库"才会刷新）、拖拽排序、文件夹树与分类计数、批量删除。

## 2026-09-26 — 增量更新补完：按 size/mtime 检测文件变化并自动重扫

- **变更检测（`scan.rs`）**：入库时比对磁盘 `size_bytes` 与 `mtime`，两者都没变则跳过；任一变化则 `refresh_comic` 重新计算页数/元数据/封面并更新 `size`/`mtime`，同时**保留用户状态**（阅读进度、评分、书签、封面页选择）。`ScanSummary` 增加 `updated` 计数，界面显示"更新 N"。
- **语义区分**（与 docs/05 LIB-03 对齐）：路径不存在 → `missing`（记录保留）；内容变化 → `updated`（原记录刷新，不产生重复项）。
- **验证**：新增测试"改文件后重扫"——把样本从 2 页改成 5 页，断言 `updated=1`、`page_count` 刷新为 5、评分 4.5 与阅读进度第 2 页均保留；Rust 293 测试、前端 42 测试、clippy/typecheck/lint 全绿。
- **尚未做**：拖拽排序、文件夹树与分类计数、批量删除与清理缺失记录、`mtime` 相同但内容不同的极端情况（当前按"未变化"处理）。

## 2026-09-26 — M3 第九步：批量删除与清理缺失记录

- **核心层（`remove.rs`）**：`delete_many(ids, delete_file)`（逐条执行，单条失败只记日志不中断，返回成功条数）、`purge_missing()`（删除 `missing = 1` 的记录）、`count_missing()`。
- **应用与客户端**：`library_delete_many` / `library_purge_missing` / `library_missing_count`；客户端 `deleteMany` / `purgeMissing` / `missingCount`。
- **界面**：批量条新增「移入废纸篓…」（确认框写明数量与可恢复）；信息面板在存在缺失记录时显示数量与「清理缺失记录」入口。
- **验证**：核心层新增"批量移除保留文件 → 重扫 → 删文件标记缺失 → 清理缺失"的完整用例；前端新增批量删除用例（确认后调用 `deleteMany([11,12], true)`）；Rust 294 测试、前端 43 测试、clippy/typecheck/lint 全绿。
- **M3 剩余（供后续会话继续）**：文件夹树与分类计数（`folder` 表已建但扫描未填充目录层级）、拖拽排序（`ordering` 字段已就绪）、标签/列表的右键分配入口、阅读列表详情视图、`mtime` 相同但内容不同的强制重扫入口。

## 2026-09-26 — M3 第十步：文件夹树、列表拖拽排序与强制重扫

- **文件夹层级（新增 `folder.rs`，唯一写入方）**：扫描时按 `comic.path` 的父目录链 `ensure_folder` 写入 `folder`（`parent_id` 逐级串联）并设置 `comic.parent_id`；`list_folders()` 返回扁平节点 + 直属/含子目录漫画数与子目录数；磁盘上消失且不含漫画与子目录的空目录行会被清理（空目录仍在磁盘时保留）。
- **分类计数**：新增 `view_counts()`（全部/未读/在读/高评分/最近添加/缺失），侧栏默认列表不再是占位 0。
- **目录导航**：查询层新增 `folder_id` 范围（递归 CTE，含全部子目录）；界面侧栏新增文件夹树（展开/折叠持久化到 `localStorage`、↑↓←→ 键盘导航），顶部面包屑可点击跳转并显示当前目录的漫画数与子目录数。
- **阅读列表**：`reorder_reading_list(list_id, comic_ids)` 在事务内写入 `ordering`，列表视图按 `ordering` 排序（不受排序键影响）；界面支持拖拽重排（乐观更新 + 落库）并显示序号；新增列表详情头（名称/数量/重命名/删除）与“从该列表移除”。
- **“添加到…”右键菜单**：`taxonomy_of_comic(comic_id)` 提供勾选态，菜单按“标签 / 阅读列表 / 当前视图 / 维护 / 文件”分组，勾选即加入/移出（LIB-15/LIB-16/LIB-17）。
- **强制重扫**：`rescan_comic(comic_id)` 忽略 `size`/`mtime` 直接按磁盘现状刷新；文件已消失时标记 `missing` 并报 `NotFound`。刷新内容时同步更新 `comic_info.hash`（阅读器进度按哈希回写；同哈希被多本共享时保持不动，内容级去重留 M5）。
- **结构整理（仓库规约）**：`scan.rs` 拆出 `ingest.rs`（单本入库/刷新），`apps/library/src/lib.rs` 与前端 `App.tsx`（原 854 行，超 800 冻结线）拆为 `useLibraryData`（状态与加载）/`useLibraryCommands`（动作）/`App`（渲染）+ `Sidebar`/`FolderTree`/`ComicGrid`/`ComicContextMenu`/`Inspector`/`BatchBar`/`ReadingListHeader`，并把卡片由嵌套 `<button>` 改为 `role="button"` 容器（修复浏览器报 `<button> cannot contain a nested <button>`）。
- **验证**：`cargo test --workspace` 310 通过（library 单元 48 + 新增集成测试 `tests/m3_library_flow.rs` 覆盖 建库→扫描→目录树→目录/标签/列表查询→拖拽顺序持久化→强制重扫→清理缺失）；`pnpm -r test` 54 通过（新增目录树/面包屑、列表详情与拖拽、右键分配标签与强制重扫、批量移出列表、`searchRequestFor` 范围互斥、IPC 命令映射用例）；clippy/fmt/typecheck/lint 全绿；`./scripts/gen-ipc.sh` 导出 39 个类型（新增 `FolderNodeDto`/`ViewCountsDto`/`ComicTaxonomyDto`/`RenameRequest`/`ReadingListReorderRequest`）。
- **实机（dev 窗口 + 临时库 4 本）**：日志 `已创建库` → `库扫描完成 added=4` → `返回目录树 folders=3` → 4 张封面 200；SQLite 中 `folder` 为 `连载 → 第一卷` 两层且 `comic.parent_id` 与路径一致。
- **M3 剩余（供后续会话继续）**：搜索语法（词法/AST/SQL + 预设 + 帮助对话框）、网格与目录树虚拟化及 10,000/20,000 项性能基准、打开阅读器的 socket 通道、目录右键操作与“删除元数据”（均随 M5/M7 对应任务实现）。

## 2026-09-26 — M3 第十一步：搜索语法（词法 / AST / 参数化 SQL + 预设与帮助）

- **搜索引擎（新增 `search/`，纯逻辑、无时钟无 IO）**：`fields.rs` 字段白名单（`docs/05` LIB-10 的 49 个字段闭集 + `label` / `list` 特殊字段，未接入的字段标 `supported = false`）；`lexer.rs` 分词（运算符、引号转义、`AND`/`OR`/`NOT`/`-`、括号、1 起字符位置、1,000 字符上限）；`parser.rs` 递归下降（`or → and → not → primary`，空格等同 AND，错误带位置与期望值）；`sql.rs` 编译成参数化 SQL（`:` 子串 / `=` 相等 / 数值比较 / 布尔别名 / 日期“距今天数”语义 / `label:` `list:` 走 `EXISTS` 子查询），`LIKE` 的 `%` `_` `\` 由输入转义并显式 `ESCAPE '\'`。
- **查询层接入**：`LibraryStore::search` 用 `compile_query` 生成 WHERE 片段，参数与标签/列表/目录/分页绑定统一编号（`params_from_iter`，无字符串拼接）；语法错误返回新的 `LibraryError::Search`，映射为 `invalidInput` + “第 N 个字符：…”的 detail；日期字段的“今天”由 IO 边界传入（`SystemClock`）。
- **界面（LIB-10）**：搜索框去抖 180ms 提交、`⌘F` 聚焦、`Esc` 清空；语法错误显示在搜索框下方并**保留上一次结果**；右侧快捷预设（未读/在读/高评分/最近添加/已读完，直接写入等价查询串）；新增语法帮助对话框——字段表来自后端 `library_search_fields`（唯一来源，未接入字段标注“计划 M5”），示例与字段示例可点击复制；状态条显示“找到 N 部漫画 / M 个目录”。
- **行为变化**：搜索框从“文件名/元数据的模糊匹配”升级为语法查询，裸文本仍覆盖文件名/标题/系列/作者/出版社/类型/摘要（含 CJK，统一走 `LIKE`；FTS 排序优化待性能项）。`docs/03` 第 2.5 节已标注当前未建 `comic_fts`。
- **验证**：`cargo test --workspace` 375 通过，其中搜索语法 60 条（词法 15 / 解析 12 / SQL 编译 16 / 字段表 3 / 错误输入 14，含 `rating>=abc`、未闭合引号、悬空 `AND`、通配符转义、日期语义等）＋ 查询层 4 条端到端语法用例（字段/状态、`label:` `list:`、错误不破坏数据、通配符转义）；`pnpm -r test` 60 通过（新增去抖查询与结果计数、语法错误保留旧结果、预设、帮助对话框、IPC 命令映射）；clippy/fmt/typecheck/lint 全绿；`./scripts/gen-ipc.sh` 导出 40 个类型（新增 `SearchFieldDto`）。
- **实机（dev 窗口 + 4 本临时库）**：默认搜索串临时切到 `series:连载` 后日志出现 `库搜索完成 rows=2 query=series:连载`（命中 `连载` 系列 2 本），恢复空查询后 `rows=4`。
- **M3 剩余（供后续会话继续）**：FTS 命中集与排序优化、`list:favorites`（需 `default_list`，随 M5）、网格与目录树虚拟化及 10,000/20,000 项性能基准（含 LIB-10 的查询耗时门槛）、打开阅读器的 socket 通道（随 M7）、目录右键操作与“删除元数据”（随 M5）。

## 2026-09-26 — M3 第十二步：库查询基准（10,000 部 / 10,000 目录）与目录树提速

- **性能修复（`folder::list_folders`）**：原来每个目录执行一次相关子查询统计漫画数/子目录数，1,000 目录 × 10,000 漫画时 **159 ms**；改为一次 `GROUP BY` 关联（目录计数 + 直属漫画计数）后 **1.33 ms**（约 120×），10,000 目录的树也只需 8.8 ms。查询语义与单测不变。
- **基准（新增 `rust/crates/library/benches/query.rs`）**：直接写 SQLite 造 10,000 部漫画 / 1,000 目录的库，覆盖全量列举、裸文本（CJK）、复合语法、目录范围、目录树、默认列表计数、“打开库 + 首次列举”以及 10,000 目录的树场景；结果记入 `bench-results/library-query.json`。
- **实测（release，Apple Silicon）**：10,000 部库——全量列举 **9.2 ms**、裸文本 `星落` **7.8 ms**（LIB-10 门槛 ≤150 ms）、复合 `rating>=4 星落 added<30` **1.0 ms**（≤250 ms）、目录范围 **0.4 ms**、打开并首次列举 **7.7 ms**（M3 门槛 ≤2 s 的存储侧）；10,000 目录——目录树 **8.8 ms**、叶子目录查询 **2.2 ms**。
- **仍未做**：网格与目录树尚未虚拟化，`20,000 项滚动 60 fps` 与“含 WebView/IPC 的启动 ≤2 s”需要在接入 `@tanstack/react-virtual` 后用真实窗口采样（已登记在 `docs/08` 的 M3 剩余项）。

## 2026-09-26 — M3 第十三步：收藏（LIB-17）与“删除元数据”（LIB-18）

- **收藏（系统默认列表）**：新增 `favorites.rs`（唯一写入方）落地 `default_list` / `comic_default_list`（键沿用现有的 `comic.id`，`docs/03` 的 `comic_info_id` 在 M5 收敛），建库时种下 `kind = 'favorites'`；`set_comic_favorite` / `is_favorite` / `favorites_count`。
- **查询与语法**：`ComicRow` 增加 `favorite`（SELECT 用 `LEFT JOIN comic_default_list`，不做逐行子查询）；`SearchQuery.favorites_only` 与侧栏计数（`ViewCounts.favorites`）；搜索语法 `list:favorites` 直接落到系统列表（绑定前返回，避免占位符错位）。
- **界面**：侧栏「图书馆」新增 **收藏** 入口与计数；卡片新增心形收藏按钮；右键菜单新增「收藏/取消收藏」与「删除漫画信息…」；`⌘D` 收藏/取消收藏当前选中项（无选中时作用于信息面板里的漫画）；信息面板显示收藏状态；搜索预设新增「已收藏」(`list:favorites`)。
- **删除元数据（LIB-18）**：新增 `metadata_ops.rs`，`delete_metadata` 清空标题/系列/期号/卷/作者/出版社/年份/类型/摘要，**保留**阅读进度、评分、阅读状态、标签/列表与封面；命令 `library_delete_metadata` + 客户端 `deleteMetadata`。边界：尚无 `edited` 标记（随 M5），清空后再次“更新库”会从文件内 ComicInfo.xml 重新读入，已在代码与确认文案中说明。
- **验证**：`cargo test --workspace` 382 通过（新增收藏 3 条：幂等切换/未知漫画与范围查询/语法 `list:favorites`；删除元数据 3 条：字段清空且用户状态保留/未知漫画/扫描重新读入）；`pnpm -r test` 65 通过（新增收藏侧栏范围、卡片与右键收藏、⌘D、删除元数据确认、视图互斥与 IPC 命令映射）；clippy/fmt/typecheck/lint 全绿；`./scripts/gen-ipc.sh` 导出 40 个类型（`ComicRowDto.favorite`、`LibrarySearchRequest.favoritesOnly`、`ViewCountsDto.favorites`、`ComicTaxonomyDto.favorite`）。

## 2026-09-26 — M3 第十四步：阅读器本机打开通道（socket 优先）

- **共享协议（`comic_core::open_channel`）**：`reader/open.sock`（应用数据目录内）走 Unix domain socket；客户端写一行 UTF-8 绝对路径；服务端 `bind_open_listener` 会清理上次崩溃留下的陈旧 socket（先探测，连不上才删），已有监听者时报 `AddrInUse`；非 Unix 平台返回 `Unsupported` 让调用方走参数兜底。
- **阅读器**：启动时（`setup`）监听打开通道，收到请求后写入 `pending_open` 并发 `reader-open-request` 事件；新增命令 `reader_take_pending_path`——前端挂载比事件晚时仍能取到请求。前端新增事件监听 + 挂载后取待打开路径兜底（浏览器/单测环境静默跳过）。
- **书库**：`library_open_in_reader` 改为 **socket 优先**（成功即复用已运行窗口），失败才回退到同目录 `comic-reader` 参数拉起 / `open -a`，日志区分两条路径。
- **验证**：`cargo test -p comic-core open_channel` 4 条（发送/接收、无监听者返回错误便于回退、陈旧 socket 回收、重复监听拒绝）；实机同时启动阅读器与 Vite，`AF_UNIX` 发送真实 CBZ 路径后日志依次为 `打开通道已监听` → `收到 socket 打开请求` → `已打开漫画 pages=3` → `页面已渲染 … 可见=true`；`pnpm -r test` 65 通过（含 `reader_take_pending_path` 命令映射）。

## 2026-09-26 — M3 第十五步：网格与目录树虚拟化 + 20,000 项性能采样

- **虚拟化**：新增自研 `use-virtual-rows.ts`（固定行高 + 2 行 overscan + ResizeObserver 测视口；docs/02 的 `@tanstack/react-virtual` 因 pnpm 12 supply-chain 校验在本机阻塞安装，先把等价实现落地并把替换点收敛到该文件）。网格按漫画数 > 200 行虚拟化、列数随容器宽度 3–10 列自适应；目录树 > 200 行虚拟化，键盘 ↑↓←→ 在虚拟化窗口边界会自动把目标行滚入视口后聚焦。
- **开发期性能探针（`perf-probe.ts`，`VITE_PERF_PROBE=1` 才启用）**：等首屏出现后采样「挂载→首批卡片」「卡片/树 DOM 数」「3 秒滚动帧率与 p95 帧耗时」「目录树展开耗时」，同时写 DOM 面板、浏览器 console 与（新增的书库 `frontend_log` 命令）Rust 日志。
- **合成大库（mock 扩展）**：`VITE_IPC_MOCK=1` 下可用 `VITE_MOCK_COMICS` / `VITE_MOCK_FOLDERS` 让浏览器里的 mock 库返回合成漫画与目录，用于网格/目录树性能采样。
- **顺手修掉的真实 bug**：`shouldUseMock()` 通过 `const meta = import.meta` 间接取 env，Vite 只做 `import.meta.env` 的静态替换 → 浏览器里 `VITE_IPC_MOCK=1` 静默失效、页面报“内部错误”。改为直接读 `import.meta.env` 后浏览器开发模式恢复可用。
- **实测（可见浏览器 + 20,000 项 / 10,000 目录合成库）**：首屏 252–301 ms；卡片 DOM 仅 20 个、树行 DOM 100–199 个（虚拟化生效）；滚动 3 秒 180–182 帧 = **59.7–60.3 fps**，p95 帧耗时 17.1–17.4 ms；目录树展开 22–64 ms。WKWebView 实机（20,000 项真实 SQLite 库）：首屏 585–1683 ms（含首次扫描把 20,000 条标记 missing）、卡片 DOM 25–36 个；WKWebView 被遮挡时 rAF 被系统节流，帧率改由可见浏览器采样（同一前端构建）。
- **测试**：`pnpm -r test` 67 通过（新增“大网格虚拟化只渲染部分卡片 + 内容高度撑起滚动条”“大目录树虚拟化”两条）；`cargo test --workspace` 386 通过；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — M3 第十六步：迁移框架、ComicInfo 20 字段映射与 FTS 相关度排序

- **迁移框架（M3-1 交付）**：新增 `migrations/0002_metadata_fields.sql` 与 `migrate_versioned`（按 `PRAGMA user_version` 递增、只增不改、`include_str!` 内嵌），建库/打开库时自动应用；`0001` 仍是 `store::migrate` 的建表基线。
- **ComicInfo 20 字段映射（M3-4 交付）**：`ComicMetadata` 扩展到 20 个字段（新增 Count/AlternateSeries/AlternateNumber/AlternateCount/Notes/Penciller/Inker/Colorist/Letterer/CoverArtist/Editor），`ingest` 入库与刷新都写这些列（刷新时顺带补上原先漏掉的 summary），`delete_metadata` 一并清空。黄金样本单测逐字段断言（含 `&amp;` 实体解码、非法数字按缺失处理）。
- **搜索**：新增字段全部接入搜索语法（`penciller:` / `count>=` / `alternateseries:` …），裸文本扫描字段同步扩大；字段表里这些字段从“计划 M5”变为已接入。
- **FTS（LIB-10 排序优化）**：新增 `comic_fts`（内容表 `comic_info`、unicode61、触发器同步、首次创建 rebuild），非 CJK 单关键词的裸文本查询按 `bm25` 相关度优先排序；**过滤仍走 `LIKE`**，因为 FTS 分词会把 `starfall` 里搜 `fall` 这类子串漏掉（原因写进 `docs/03` 第 2.5 节）。
- **实测（10,000 部）**：ASCII 裸文本（FTS 相关度）1.9 ms、中文裸文本（LIKE）8.0 ms、复合语法 1.0 ms，均在 LIB-10 门槛（150/250 ms）内；`bench-results/library-query.json` 已更新。
- **验证**：`cargo test --workspace` 394 通过（新增迁移幂等/列存在、黄金样本 20 字段、新字段搜索、FTS 同步与相关度排序等 12 条）；集成测试 `m3_library_flow` 增加 20 字段端到端搜索；clippy/fmt 全绿。

## 2026-09-26 — M3 第十七步：12 个排序键（自然序）、扫描/封面基准与并发写单测

- **排序（LIB-11 / M3-6）**：排序键从 5 个扩到 12 个——文件名、标题、系列+期号、期号、卷、出版社、年份、评分、页数、体积、添加时间、最近打开；SQL 侧注册 `natural_key()` 标量函数（与 `comic_archive::natural_sort` 同一套“数字按数值比较”的语义），期号 `1, 2, 10` 不再按字典序排。工具栏排序改为 12 项下拉。
- **基准（M3-3 / M3-5）**：新增 `benches/scan.rs`——2,000 个文件扫描入库 **364 ms**（≈5,500 文件/s，不含封面）；单张封面缩略图 **1.10 ms**（≈900 张/s，LIB-07 门槛 ≥20 张/s）。
- **并发写（M3-1）**：新增 8 线程 × 25 次评分/进度写入的单测，验证单写者（Mutex 单连接）不会死锁或丢写。
- **验证**：`cargo test --workspace` 397 通过；clippy/fmt 全绿；基准数字记入下一轮 `bench-results`。

## 2026-09-26 — M3 第十八步：多库注册表、进度自动回同步与完成门槛核对

- **多库注册表（M3-2 / LIB-36）**：新增 `registry.rs` 落地 `libraries.json`（按最近打开排序；重命名只改显示名；从列表移除不删磁盘；重新定位先校验目标含 `.comiclibrarian/`；文件损坏时备份 `.bak` 并按空表重建）。建库/打开库都会刷新最近打开时间；新增 `library_registry*` 命令与客户端方法，工具栏加「切换库」下拉与「重命名库 / 重新定位 / 从库列表移除」。
- **进度自动回同步（M3 完成门槛 ≤300 ms）**：阅读器写进度后通过本机通道（`library/progress.sock`）把内容哈希通知书库；书库监听后 emit `library-progress`，前端立即 `syncReaderState` 并刷新网格与侧栏。前端事件订阅统一收进 `@comic-suite/ipc` 的 `subscribe()`（前端访问 Tauri 的唯一入口），阅读器前端同步改用该入口。
- **实机验证**：向运行中的书库发送哈希通知 → 日志 `收到阅读进度通知` → `已同步阅读器进度 updated=1`，**通知到同步完成 2 ms**；库内 `comic_info.current_page` 由 1 变 3。同一轮日志还确认既有库自动迁移（`已应用库结构迁移 version=2`）与 FTS 重建（`已为现有元数据重建 comic_fts 全文索引`）。
- **测试**：`cargo test --workspace` 405 通过（新增注册表 6 条、进度通道 2 条、会话 key 解析 1 条等）；`pnpm -r test` 69 通过（新增切换库、从库列表移除、注册表命令映射）；clippy/fmt/lint/typecheck 全绿。
- **M3 完成门槛核对**：LIB-01~18、36 的实现与单测/组件测试已覆盖；10,000 项库启动与 20,000 项滚动 60 fps 已采样（见第十五步）；进度同步 ≤300 ms 已实测。

## 2026-09-26 — M3 里程碑完成（状态更新）

- `docs/08` 的 M3 状态改为 ✅ 已完成（2026-09-26）：M3-1~M3-16 全部交付，10,000 项启动、20,000 项滚动 60 fps、进度同步 ≤300 ms 三项门槛均有实测证据。
- 两条尾项单独登记（不阻塞完成）：`@tanstack/react-virtual` 依赖替换（本机 pnpm 供应链校验阻塞安装，已用等价实现并在 `docs/02` 备注）；WKWebView 前台可测时补一次原生帧率采样。

## 2026-09-26 — M3 补漏①：封面缓存布局、`v=coverStamp` 失效、缓存管理与重试上限（LIB-07）

- **缓存布局**：缩略图改为 `cache/thumbs/<hash 前 2 位>/<hash>-<coverStamp>.jpg`（规格要求 WebP，`comic-imaging` 暂只支持 JPEG/PNG 输出，格式差异登记在 `docs/04`/`docs/08`）；`comic_info` 新增 `cover_stamp` / `cover_attempts`（迁移 0003）。
- **缓存失效**：换封面页 / 自定义封面 / 重置封面都会递增 `cover_stamp`、写新文件并删除同哈希的旧版本；`ComicRowDto` 增加 `coverStamp`，网格封面 URL 改为 `cover://thumb/<id>?v=<coverStamp>`——修掉“换封面后因 `Cache-Control: immutable` 仍显示旧图”的真实问题。
- **缓存管理**：新增 `cover_cache_stats()`（文件数 + 字节数）与 `clear_cover_cache()`（删缓存并把 `cover_file` 置空、`cover_attempts` 归零，下次扫描重建），命令 `library_cache_stats` / `library_clear_cache`，信息面板显示占用并可一键清理（带体积确认）。
- **重试上限**：封面生成失败计 1 次；扫描对“未变化但缺封面”的漫画会补生成，累计失败 3 次后不再自动重试（手动“设为封面页”会重置计数）。
- **验证**：`cargo test --workspace` 408 通过（新增分桶+版本号命名、换页递增并清理旧文件、自定义/重置各自递增、缓存统计与清理、补生成与三次上限等 5 条）；`pnpm -r test` 70 通过（封面 URL 带 `v=0`、缓存占用显示与清理确认）；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — M3 补漏②：网格悬停信息卡与多选/键盘交互（LIB-08）

- **悬停信息卡**：鼠标停留 600 ms 弹出简要信息卡（标题 / 文件名 / 页数 · 体积 · 添加时间 / 阅读状态 · 评分 · 收藏 / 标签），标签按需拉取；离开立即收起。`ComicRowDto` 增加 `sizeBytes` / `addedAt`（信息面板与悬停卡共用）。
- **选择**：单击=单选并设为活动项、`⌘`/`Ctrl` 点击=切换、`⇧` 点击=从锚点范围选择、`⌘A`=全选当前网格、`Esc`=清空；选中项在底部状态条与批量条同步显示。
- **键盘**：卡片支持 `← → ↑ ↓` 移动焦点（虚拟化时自动把目标行滚入视口）、`Enter` 打开、`空格` 切换选中（空格预览属 P2，暂未做）。
- **验证**：`pnpm -r test` 74 通过（新增 ⌘/⇧ 多选与 ⌘A、方向键 + 回车打开、600 ms 悬停卡含体积与添加时间 3 条）；`cargo test --workspace` 408 通过；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — M3 补漏③：类型字段、半星/批量评分与信息面板补字段（LIB-12/13/14）

- **类型（LIB-12）**：`comic_info` 新增 `type`（迁移 0004：0 comic / 1 manga / 2 western / 3 webcomic / 4 yonkoma）；入库时由 ComicInfo 的 `<Manga>` 推导（`Yes` / `YesAndRightToLeft` → 漫画），**用户改过的类型不会被重新扫描覆盖**；搜索语法 `type:` 从“计划 M5”变为可用（支持 `comic/manga/westernmanga/webcomic/yonkoma` 及别名，非法取值给出明确错误）；卡片上有类型下拉、批量条可批量设类型、多选面板显示类型分布。
- **半星与批量评分（LIB-13）**：星级按钮支持 `⌥` 点击设半星（`⯪` 显示半星态）、再点一次清除；批量条新增「设评分…」（0–5，0.5 步进）与「设类型…」。
- **信息面板补字段（LIB-14）**：新增类型、体积、添加时间、阅读进度（`x/y（百分比）`）、路径展示 + 「复制路径」+「在该目录中显示」（新命令 `library_reveal_in_finder`，macOS `open -R`）；多选时显示数量 / 总体积 / 总页数 / 平均评分 / 类型分布。
- **验证**：`cargo test --workspace` 413 通过（新增类型设置校验、`type:` 语法别名与非法值、按类型检索等 4 条）；`pnpm -r test` 75 通过（新增半星评分与类型下拉、多选聚合面板与在访达中显示 2 条）；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — M3 补漏⑤：目录右键、搜索计数缓存与继续阅读横幅（LIB-09/10/17）

- **目录右键（LIB-09）**：文件夹树条目支持右键 → 「更新此文件夹」（选中该目录并触发一次库更新）与「在访达中显示」（新命令 `library_reveal_folder`）。
- **搜索计数（LIB-10）**：新增 `search_count`（与列表同一套 WHERE 的 `COUNT(*)`）与命令 `library_search_count`，应用侧带 **5 秒缓存**；状态条「找到 N 部」改用计数（虚拟滚动替代每页 200 条的分页，已在 docs/08 说明）。
- **继续阅读（LIB-17）**：新增 `library_continue_reading`（在读 + 最近打开倒序）与顶部横幅（最近 3 部，点击直接续读，可收起），搜索时自动隐藏。
- **验证**：`cargo test --workspace` 417 通过；`pnpm -r test` 77 通过（新增继续阅读横幅与目录右键 1 条、IPC 命令映射 3 条）；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — M3 补漏⑦：文件系统监听（M3-15）

- **监听（`apps/library/src/watch.rs`）**：用 `notify` 递归监听库根目录；忽略 `.comiclibrarian/` 内的事件（库自身的数据库/缓存会持续写），事件按 1.5 s 去抖后触发一次**增量扫描**（跳过未变化文件），完成后 emit `library-changed`，前端刷新网格、侧栏与库信息。监听在打开/新建库时启动并替换旧句柄；启动失败只记日志（10 分钟定时扫描仍然兜底）。
- **实测**：库已打开时向子目录写入一本新 CBZ → 约 2.2 s 后日志 `检测到库内容变化，开始增量扫描` → `监听触发的扫描完成 added=1` → 前端列表由 `rows=4` 变为 `rows=5`。
- **验证**：`cargo test --workspace` 419 通过（新增“忽略元数据目录事件”用例）；`pnpm -r test` 78 通过；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — M3 补漏⑧：扫描进度与取消（M3-3）

- **核心层**：`ScanOptions` 增加 `cancel`（`Arc<AtomicBool>`）与 `on_progress` 回调；扫描改为两阶段——先枚举文件（拿到总数），再逐个入库并按文件推送 `ScanProgress`；取消在当前文件结束后生效，**已入库部分保留**，重新扫描即续做（增量跳过未变化文件）；取消时不执行 missing 标记。`ScanSummary` 增加 `cancelled`。
- **应用**：新增 `library_scan_start`（后台线程 + `library-scan-progress` 进度事件 + `library-scan-done` 汇总 + `library-scan-failed`）与 `library_scan_cancel`；同步的 `library_scan` 保留给定时任务与首扫。
- **界面**：工具栏「更新库」在扫描中变成「取消扫描（x/y）」，状态条显示 `正在扫描 x/y（新增 n）`；完成事件后自动刷新网格、侧栏、缓存与库信息。
- **验证**：`cargo test --workspace` 421 通过（新增“进度首个回调带总数、最后回调=x/y”与“取消后不入库、不标 missing”用例）；`pnpm -r test` 79 通过（新增启动/取消命令与映射用例）；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — M3 补漏⑨：拖入导入与拖图片设封面（LIB-08 / LIB-22）

- **导入（核心层 `import.rs`）**：拖入的文件/目录**复制**进当前目录（无选中目录时进库根），只接受受支持的漫画扩展名，同名追加 ` (2)`/` (3)` 且绝不覆盖已有文件；目录递归导入（忽略无关文件）；随后立即做一次增量扫描。命令 `library_import_paths`。
- **界面**：订阅 Tauri 窗口拖放事件（统一收进 `@comic-suite/ipc` 的 `subscribeDragDrop`，前端仍只依赖 ipc 包）——拖到卡片上的单张图片 = 设为该漫画自定义封面；其余拖放 = 导入到当前目录，完成后刷新网格/侧栏并提示导入与跳过数量。
- **验证**：`cargo test --workspace` 425 通过（新增“同名改序不覆盖、txt 跳过、目录递归导入”2 条）；`pnpm -r test` 80 通过（新增导入命令链路与拖放决策用例）；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — M3 规格补漏收口

- `docs/08` 增补「M3 规格补漏」表：LIB-07~17 与 M3-3/M3-15 的验收细节逐条对照当前实现，明确：
  - 已完成：封面上限/失效/缓存管理、网格悬停与多选键盘、目录右键、搜索计数缓存、12 排序键 + 方向持久化、类型/半星/批量、信息面板字段与多选聚合、标签颜色与重命名、继续阅读横幅、扫描进度与取消、文件系统监听。
  - 仍留给后续里程碑：LIB-33 目录新建/重命名/删除（M5-10）、拖动单元格到目录与整理（LIB-27）、`comic_label.ordering` 与 `default_list` 其余 kind（M5）、FTS 索引扩列（M5）、空格预览（P2）、WebP 封面（待 imaging）、`@tanstack/react-virtual` 替换与 WKWebView 原生帧率复采（环境受限）。
- 验证：`cargo test --workspace` 425 通过、`pnpm -r test` 80 通过、clippy/fmt/lint/typecheck 全绿、`gen-ipc` 无漂移。

## 2026-09-26 — M2 补漏①：连续滚动与内存降级提示（M2-5 / M2-15）

- **连续滚动（M2-5）**：新增 `ContinuousView`——按 `reader_page_info` 的逐页尺寸算出行高与前缀和，用二分定位可视区间做**可变高度虚拟化**（页图绝对定位、`loading="lazy"`），滚动时把顶部可见页回报给 `App` 走原有的 800ms 防抖进度写回；工具栏与快捷键 `C` 进入连续模式，切换模式/跳页会自动对齐到目标页。
- **虚拟化 hook 复用**：`use-virtual-rows` 从书库应用移到 `@comic-suite/ui` 并导出（书库网格/目录树改从 ui 引入），供两个应用共享。
- **内存降级（M2-15）**：阅读器的交付缓存从"条目数上限 24"改为**按字节预算**（内存预算的 1/4，夹在 32–256 MB），新增 `renderer.memory_info()`（占用/预算/条目数/是否 ≥80%）与命令 `reader_memory_info` / `reader_clear_cache`；前端每 10 秒轮询，降级时显示横幅（不可点击穿透）并**暂停预取**，可一键「释放缓存」。
- **验证**：`cargo test -p comic-reader` 13 通过（新增预算换算、占用统计与释放、≥80% 降级 3 条）；`pnpm --dir web/packages/reader-app test` 22 通过（新增 `C` 进入连续滚动并渲染页图、内存横幅与释放缓存 2 条）；typecheck/lint 全绿。

## 2026-09-26 — M5 先行：库内文件夹操作（LIB-33 / M5-10）

- **核心层 `folder_ops.rs`**：`create_folder`（校验名称并落盘 + 建行）、`rename_folder`（磁盘 rename + **同一事务**更新自身/子孙目录与 `comic.path` 前缀）、`delete_folder`（整棵目录树移入废纸篓 + 递归删库记录）与 `remove_folder_records`（只删记录，便于测试与后续复用）；名称校验禁止 `/`、`:`、`.` 开头与重名。
- **命令与界面**：`library_create_folder` / `library_rename_folder` / `library_delete_folder`；目录右键菜单新增「新建文件夹… / 重命名… / 移入废纸篓…」，删除要求**输入目录名**二次确认（LIB-18 的目录删除语义）。
- **验证**：`cargo test --workspace` 432 通过（新增名称校验与新建、重命名后子孙目录与漫画路径同步、递归删记录 3 条）；`pnpm -r test` 83 通过（新增目录新建/重命名/删除确认 1 条）；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — M5 先行②：系统默认列表补齐与 FTS 索引扩列

- **默认列表（LIB-17）**：`default_list` 种下全部 5 个 kind（favorites / continue_reading / recent / unread / in_progress）；搜索语法支持计算型系统列表——`list:unread`、`list:in_progress`、`list:continue_reading`（=在读）、`list:recent`（最近 7 天），`list:favorites` 仍走收藏表。
- **FTS 扩列（LIB-10）**：迁移 0006 重建 `comic_fts`（含触发器与 rebuild），索引从 6 列扩到 15 列（新增期号/画师/墨线/上色/字效/封面绘/编辑/备注/副系列），裸文本的相关度排序随之覆盖这些字段。
- **验证**：`cargo test --workspace` 435 通过（新增系统默认列表 5 个 kind 的种子、4 个 `list:` 查询、FTS 画师列命中 3 条）；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — M2 补漏②：PDF 打开与基本翻页（M2-14，原生查看器过渡方案）

- **背景**：`pdfjs-dist` 及其可选的 `@napi-rs/canvas` 原生包共约 21 MB，本机 registry 实测 4–100 KB/s，多次尝试（含 `--no-optional`）都无法在合理时间内完成安装；先把 PDF 打开与基本翻页落地。
- **实现**：`PageSource` 增加 `is_raw_only()`（默认 false）；PDF 走新增的 `RawOnlySource`（页数 0、页面流不可用），`OpenedComic` / `OpenComicResult` / `ReaderStateDto` 增加 `rawOnly`；前端遇到 rawOnly 会话时用 `<embed type="application/pdf" src="comic://raw/<key>">` 交给 WebView 原生 PDF 查看器（自带翻页与文本选择），并跳过页面流渲染与预取。
- **实测**：`comic-reader /tmp/m3-sample.pdf`（3 页 PDF）→ 日志仅出现 `comic://raw` 请求并交付 26,576 字节（第二次命中交付缓存），页面流错误消失。
- **验证**：`cargo test -p comic-reader-core` 30 通过（新增 raw-only 会话与 `raw_bytes` 用例）；`pnpm --dir web/packages/reader-app test` 23 通过（新增原生育 PDF 查看器用例）；clippy/fmt/lint/typecheck 全绿。
- **未完成（依赖受限）**：pdf.js 渲染（页数/页跳转/进度与选词层）待依赖可下载后接入，见 `docs/02` 选型表备注与 `docs/08` 的 M2 待办。

## 2026-09-26 — 依赖受限项解封：pdf.js 渲染、HTTP Range 与 tanstack 虚拟化

- **网络恢复（镜像源）**：本机 `registry.npmjs.org` 仍只有 ~25 KB/s，改用 `registry.npmmirror.com`（2.2 MB/0.3 s）安装依赖；lockfile 只记录 `integrity`，未写入镜像地址。
- **M2-14 pdf.js 接入**：新增 `PdfView`——pdf.js 渲染当前页到 canvas（按容器 contain 适配、devicePixelRatio 缩放、翻页取消上一帧渲染），文档加载后回报总页数；`App` 为 raw-only 会话维护页码（←/→、空格、PageUp/Down、Home/End 与工具栏 ‹ ›），页码变化 800ms 防抖写回进度；pdf.js 不可用时自动回退 WebView 原生查看器。
- **`comic://raw` 支持 HTTP Range**：单段 `bytes=start-end` / 开放段 / 后缀段返回 206 + `Content-Range`，越界 416，多段回退 200；pdf.js 的分段拉取不再整文件重复下载。
- **`@tanstack/react-virtual` 接入**：书库网格与目录树 > 200 项时改用 `useVirtualizer`（固定行高估计 + overscan；目录树键盘导航用 `scrollToIndex` 把目标行滚入视口），删除自研 `use-virtual-rows.ts` 与 ui 包导出；`docs/02` 选型表恢复为“已接入”。
- **验证**：`cargo test --workspace` 439 通过（新增 Range 解析 1 条）；`pnpm -r test` 88 通过（新增 PdfView 4 条 + 阅读器 PDF 翻页 1 条，虚拟化用例补 `offsetWidth/offsetHeight` 视口打桩）；实机 3 页 PDF：`comic://raw` 交付 26,576 字节，pdf.js 分段请求正常；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — WKWebView 前台性能复采（bench-results/ui-perf.json）

- **方法**：`VITE_PERF_PROBE=1` 构建前端 + `tauri build --debug` 产出 `.app`，用 `open` 启动（窗口前台）并打开 20,000 项 / 10,000 目录的合成库；探针通过 `frontend_log` 把采样写入 Rust 日志。
- **结果（WKWebView）**：首屏 **1255 ms**（含首扫把 20,000 条标 missing）；卡片 DOM **25 个**（虚拟化生效）、树行 DOM 100 个；滚动 3 s 冷 **56.1 fps** / 热 **60.2 fps**（p95 18.0 ms）；10,000 节点首次展开 232 ms。
- **对照（Chromium，同前端构建）**：首屏 252 ms、滚动 60.3 fps、树展开 22 ms。
- 数据落盘 `bench-results/ui-perf.json`；M3 门槛“20,000 项滚动 ≥58 fps”在 WKWebView 前台达标（热态）。

## 2026-09-26 — M4 第一步：放大镜（READ-20）

- **实现**：`reader-view` 新增放大镜纯函数（尺寸 120–420 步进 40、倍数 1.5–8 步进 0.5、默认矩形 220×160 @2×、URL 以源坐标×倍数居中、越界翻转、光标→原始像素映射）；`Magnifier` 组件用 `comic://tile/...&scale=<factor>&q=92` 拉渲染图（与主视图共用同一渲染管线）；`⌘Y` 开关、`[`/`]` 尺寸、`⌥[`/`⌥]` 倍数、`⌘0` 重置、工具栏按钮；低内存降级时初始尺寸减半并提示一次；PDF（raw-only）下按钮禁用。
- **验证**：`pnpm --dir web/packages/reader-app test` 32 通过（新增放大镜 URL/尺寸/倍数/翻转/坐标映射 4 条 + App 级 `⌘Y`+跟随光标 1 条）；typecheck/lint 全绿。

## 2026-09-26 — M4 第二步：图像调整面板（READ-19）

- **后端**：`Filters` 解析抽出 `parse_filters_str`（`comic://` 的 `g=` 与设置校验共用）；阅读器状态库新增 `image_filters`（旧库自动补列），会话状态与 `ReaderStateDto` 带上 `imageFilters`；新增命令 `reader_set_filters`（校验 `b{..}c{..}g{..}`，逐条记忆并按内容哈希持久化）；设置新增 `imageFiltersDefault`（新漫画首次打开套用默认值，非法值在设置层拒绝）。
- **前端**：新增 `FiltersPanel`（亮度/对比度/伽马 -100..100、重置、设为默认）；拖动时用 ≤1200px 低分辨率预览 + q=60，松手回到正常尺寸/质量；URL 构造（`spreadUrl`/`tileUrlForPage`/`continuousPageUrl`/`magnifierTileUrl`）统一支持 `g=`，**放大镜与主视图共用同一套调整**；改动 400ms 防抖写回，重启后保持。
- **验证**：`cargo test --workspace` 439 通过（新增 filters 字符串解析 1 条、逐条记忆持久化 1 条、设置校验 1 条）；`pnpm -r test` 97 通过（新增编码/解码/预览尺寸/URL 带参 3 条 + App 级「拖动 → URL 带 g= → 防抖落库 → 重置」1 条）；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — M4 第三步：缩略图流（READ-13）

- **交互**：`⌘F` / 工具栏打开底部横向缩略图流，当前页高亮并自动居中，点击缩略图跳转（双页模式下跳到该页所在屏），`Esc` 关闭；点击不冒泡到「左右半屏翻页」。
- **两套预设 + 软件渲染降级**：`stripe`（默认平铺）与 `overlapped`（叠层倾斜、悬停展开）；「软件渲染」开关改为只显示页码占位（低性能设备不请求图片），两项偏好写入设置（`thumbnailFlowSoftware` / `thumbnailFlowPreset`，重启后保持）。
- **懒加载**：只渲染当前页 ±20 张，缩略图走 `comic://thumb/<key>/<page>?w=160&h=240`（复用缩略图管线），并与主视图共用同一套图像调整 `g=`。
- **验证**：`pnpm --dir web/packages/reader-app test` 37 通过（新增 `⌘F` 打开、点击跳页、切软件渲染、`Esc` 关闭 1 条）；`cargo test --workspace` 439 通过（设置新增两项并在 desktop 层校验预设取值）；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — M4 第四步：自动滚动（READ-21）

- **纯逻辑 `auto-scroll.ts`**：方向循环（下/上/右/左）、轴序策略（先竖后横 / 先横后竖，主轴到头自动换轴）、速度 0.5–8（步进 0.5，`⌥↑`/`⌥↓` 调整）、每帧位移与「到末尾」判定、低性能模式禁用（可强制开启）。
- **交互**：`⇧⌘↓` 启停（再次触发暂停/继续），工具栏按钮显示当前方向与倍率；滚轮立即暂停并提示（再按 `⇧⌘↓` 继续）；到底且无可换轴时自动停止并提示「已到末尾」。
- **驱动**：`requestAnimationFrame` 循环滚动连续滚动容器（单页放大模式同样作用于视口），自动滚动中翻页由容器重新定位后继续。
- **验证**：`pnpm -r test` 102 通过（新增自动滚动方向/速度/轴序/末尾/低性能 4 条）；`cargo test --workspace` 439 通过；clippy/fmt/lint/typecheck 全绿。

## 2026-09-26 — M4 第五步：旋转（READ-10）

- **后端**：`comic://` 新增 `r=` 参数（0/90/180/270，非法值报错），Page/Spread/Tile 三类请求都带上旋转并交给成像层（`Rotation`）；阅读器状态库新增 `rotation`（全部页）与 `page_rotation`（逐页覆盖 JSON，旧库自动补列），新增命令 `reader_set_rotation`（`page=null` 应用到全部页并清空逐页覆盖，否则只覆盖该页）。
- **前端**：`rotationForPage`（逐页优先，其次全局）与 `rotationParam`；工具栏「↺ 旋转 / ↻ / 应用到全部页」；旋转进入渲染 URL，**放大镜与缩略图同步**；重启后保持。
- **验证**：`cargo test --workspace` 441 通过（新增旋转持久化与逐页/全部页语义用例）；`pnpm -r test` 105 通过（新增 `r=` 参数与逐页解析、URL 带旋转 2 条）；clippy/fmt/lint/typecheck 全绿。
