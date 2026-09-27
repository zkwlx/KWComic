# 05 书库应用（Comic Library）功能详规

> 阅读本文件时，配合 `01-product-spec.md` 的优先级总表与 `03-data-model.md` 的字段定义。
> 每个条目格式：**目标 / 交互 / 数据与接口 / 边界与错误 / 验收标准**。
> 所有功能默认遵循 `10-agent-workflow.md` 的工程规范（TDD、i18n、错误码、性能门槛）。

---

## L1 库生命周期

### LIB-01 创建库 / 添加已有库 / 重命名 / 移除（P0）

**目标**：用户可以把任意本地目录变成漫画库，或在多台机器/多个磁盘间维护多个库。

**交互**

1. 首次启动且无库：空状态页展示两个操作——"创建库"与"添加已有库"，并说明库目录中会生成 `.comiclibrarian/` 隐藏目录。文案中明确"不会移动、不会修改你的漫画文件"。
2. 创建库：选择目录 → 输入库名称（默认取目录名）→ 二次确认（显示将扫描的路径与"首次扫描可能需要几分钟"）→ 创建并拷贝/校验 `library.json` → 进入首扫流程（LIB-02）。
3. 添加已有库：选择目录 → 校验是否存在 `.comiclibrarian/library.json`（否则报"该目录不是 Comic Suite 库"）→ 注册到 `libraries.json` → 打开。
4. 重命名库：只改显示名，不移动目录、不改 `uuid`。
5. 移除库：从应用移除，可选"同时删除 `.comiclibrarian/` 元数据目录"（默认不删；删除前二次确认并说明漫画文件不受影响）。
6. 库列表：侧栏顶部下拉切换；显示名称、漫画数、路径、最后更新时间；支持按最近打开排序。

**数据与接口**：`library_*` 命令组；`libraries.json`（`[{uuid, name, rootPath, lastOpenedAt}]`）；库内 `library_info` 表。

**边界与错误**

- 目标目录不可写 → 报 `PermissionDenied` 并提示"请选择有写权限的目录"。
- 目标目录已在别处注册（同 uuid）→ 直接切换到已有条目，不重复注册。
- 目录被移动/磁盘未挂载：打开时校验 `root_path` 与 `volume_id`；失败则提示"库不可用"，提供"重新定位…"（用户选中新路径后校验 `library.json` 的 uuid 是否一致）与"移除"。
- 同一 uuid 的库被两个进程同时打开：允许（WAL），但维护操作需抢 `maintenance.lock`。

**验收标准**

- 创建库后 `.comiclibrarian/library.db`、`library.json`、`backups/`、`cache/` 全部生成，且漫画文件 mtime 未变。
- 移动整个库目录到新路径后，"重新定位"可恢复，无需重建。
- 移除库不会删除任何漫画文件（用 fixture 目录校验哈希目录对比）。

### LIB-36 多库管理与快速切换（P0）

**目标**：同时管理多个库（如"本地收藏""NAS 收藏"）。

**交互**：侧栏顶部下拉列出全部库；切换时保留每个库的上次浏览位置（`library_settings.lastViewedFolder`）；支持在设置中调整库顺序。

**数据与接口**：`libraries.json` 保存顺序；切换触发 `library_open` + 前端状态重建。

**边界与错误**：库不可用时下拉项显示感叹号并可重新定位或移除。同时打开两个库会占用两套连接：限制最多 8 个库注册，超出提示。

**验收标准**：切换库 ≤ 300 ms（10,000 项库），且上一个库的滚动位置在切回时恢复。

### LIB-19 库信息与统计（P1）

**目标**：让用户了解库的规模与状态，并为维护提供入口。

**交互**：菜单"库 → 库信息"或侧栏右键；面板显示：目录数、漫画数、已读/在读/未读数、总大小、按类型分布（漫画/日漫/条漫/4koma）、最近更新时间、数据库大小、缓存占用；提供按钮：更新库、备份、修复、清理缓存、打开库目录。

**数据与接口**：聚合查询 `query_facets`；`library_info` 的计数列（增量维护，扫描时更新）。

**边界与错误**：计数与实际不一致时提供"重新统计"（重新计算并校准，不做全表扫描以外的事）。

**验收标准**：统计值与直接 SQL 查询一致；20,000 项库打开统计面板 ≤ 200 ms。

---

## L2 扫描与索引

### LIB-02 首次扫描入库（P0）

**目标**：把目录树中的漫画文件建立索引，生成元数据与缩略图。

**交互**

1. 扫描开始后显示进度条与阶段文案：`枚举文件 → 解析元数据 → 生成封面`，显示 `已处理/总数` 与当前路径（节流 100 ms 更新）。
2. 可随时"停止"；停止后保留已入库结果，并提供"继续扫描"（LIB-03 的增量逻辑会补齐未处理项）。
3. 完成后显示汇总：新增 N、跳过 M（已存在）、失败 K（可查看明细并重试）。
4. 扫描期间 UI 可正常浏览已入库内容（不阻塞）。

**阶段设计（必须按此顺序实现，保证可中断）**

1. **枚举**：`walkdir` 遍历（默认不跟随符号链接），应用忽略规则，识别漫画文件与"图片目录"；产出待处理清单写入内存队列，按路径排序（稳定顺序）。
2. **入库**：对每个文件计算哈希（`sha1(前512KB)+size`）→ 查重 → 新建/更新 `comic` 与 `folder` 记录 → 读 `num_pages`（页数需要读压缩包目录，成本可控）。
3. **元数据**：解析 `ComicInfo.xml`（若存在）；否则用文件名启发式预填 `series`/`number`（P1，见 LIB-20 的"文件名解析"）。
4. **封面**：解码 `cover_page` 页 → 缩放 320×480 → 写 WebP 缩略图；失败不影响入库，记入 `scan_error`。

**数据与接口**：`scan_start` / `scan_cancel` / `scan_status` / `scan_resume`；事件 `cs://scan/progress`、`cs://scan/finished`；`scan_error` 表。

**边界与错误**

- 单个文件失败（损坏、加密、权限）→ 记录并继续，不中断整体扫描。
- 文件在扫描中被删除 → 跳过并记录。
- 扫描过程中应用被强杀 → 下次启动检测到 `organize_run`/扫描元数据中的 `running` 标记，提示"上次扫描未完成，是否继续"。
- 超大目录（> 200,000 文件）→ 分批处理，每 1,000 条提交一次事务，避免长事务。

**验收标准**

- 2,000 个文件的库首扫 ≤ 5 分钟（含缩略图），纯元数据模式 ≥ 50 文件/s。
- 扫描中断后重启，已处理项不重复计算哈希（用 `comic.path + size + mtime` 快速跳过）。
- 扫描期间内存增长 ≤ 200 MB。

### LIB-03 增量更新（P0）

**目标**：只处理变化的部分，避免每次全量重扫。

**触发方式**

| 方式 | 设置项 | 默认 |
|---|---|---|
| 手动"更新库" | — | 菜单/工具栏/快捷键 `⌘R` |
| 启动时更新 | `scan.updateOnStartup` | 开启 |
| 定时更新 | `scan.schedule = interval` + `scan.intervalMinutes` | 关闭 |
| 每日定时 | `scan.schedule = daily` + `scan.dailyTime` | 关闭 |
| 文件系统监听 | `scan.detectChanges` | 开启 |

**增量算法**

1. 遍历文件系统，得到 `路径 → (size, mtime)` 集合。
2. 与数据库对比，得到四类差异：新增、修改（size 或 mtime 变化）、删除（DB 有、磁盘无）、移动（同哈希不同路径，可选识别）。
3. 新增/修改 → 走 LIB-02 的入库流程（修改时保留用户状态字段，只刷新内容事实与元数据）。
4. 删除 → 标记 `comic.missing = 1`（**不立即删除记录**），在 UI 中显示为"缺失"，并提供"清理缺失记录"操作；30 天后自动清理（可在设置关闭）。
5. 目录结构变化 → 同步 `folder` 表（重命名目录时保持 `finished`/`completed`/`type` 状态）。

**边界与错误**

- `scan.useMtime = true` 时仅比较 mtime（更快但可能漏检）：UI 需提示"不建议"。
- 网络盘导致 stat 慢：并发探测（默认 8 线程），失败时退化为单线程并提示。
- 更新过程中用户操作同一漫画：以 DB 事务串行化，用户操作优先（扫描只更新非用户字段）。

**验收标准**：在 5,000 文件的库中新增 10 个文件，增量更新 ≤ 5 s；删除 10 个文件后正确标记为缺失且不丢用户状态。

### LIB-04 内容哈希与去重（P0）

**目标**：同一部漫画的多个副本共享元数据与阅读状态；为重复检测提供基础。

**交互**：无独立 UI；在信息面板显示"该文件有 N 个副本"并提供"查看副本"（LIB-29）。

**数据与接口**：见 `03` 第 2.4 节；`comic_info.hash` 唯一。

**边界与错误**

- 前 512 KB 相同的不同文件（同系列扫描版）→ 误判为同一部。缓解：哈希冲突时比较文件大小与总字节数；仍相同则按同一部处理（与 YACReader 一致），并在设置提供"按完整文件哈希"（更慢）选项。
- 文件小于 512 KB 全部参与哈希。

**验收标准**：复制同一 CBZ 到另一个目录后更新库，两部"漫画"在 UI 中共享同一条 comic_info（阅读进度一致），但各自出现在自己的目录里。

### LIB-05 / LIB-06 元数据与页面信息提取（P0）

**目标**：入库时获得足以展示与排序的信息。

**交互**：无 UI；信息面板展示结果。

**数据与接口**

- 元数据：解析 `ComicInfo.xml`（见 `03` 第 4 节）；无 XML 时字段留空。
- 页面信息：页数（`num_pages`）、封面页（`cover_page`）、封面尺寸与宽高比（`cover_size_ratio`、`original_cover_size`）、逐页尺寸（`page_index`，惰性生成：网格只需首图尺寸，阅读器首次打开时补全）。

**边界与错误**：损坏文件读不到页数 → `num_pages = NULL`，UI 显示"未知"，不阻断入库。

**验收标准**：带 ComicInfo.xml 的样本入库后，信息面板显示的字段与 XML 逐项一致（用黄金测试断言 20 个字段）。

### LIB-39 文件系统监听与自动更新（P1）

**目标**：用户往目录里丢新漫画后，库自动感知。

**交互**：默认开启；侧栏显示"正在更新…"的轻量指示；新增内容以淡入动画出现在网格（不打断当前滚动位置）。

**数据与接口**：`notify`（FSEvents）监听库根目录；事件去抖 2 s；同一路径 5 s 内多次变化合并；监听期间若维护锁被占用则排队。

**边界与错误**

- 监听目录数过多（> 200）时降级为定时轮询（每 5 分钟）。
- macOS 上 FSEvents 可能丢失事件 → 每 6 小时兜底执行一次轻量全量比对（仅 stat，不重算哈希）。
- 大量文件同时变化（如整目录拷贝）→ 去抖窗口内合并为一次增量更新。

**验收标准**：拖入 3 个新 CBZ，2 s 内出现在 UI 中且状态正确。

---

## L3 元数据与抓取

### LIB-20 元数据编辑器（单条 + 批量）（P1）

**目标**：手工补齐/修正元数据。

**交互**

1. 网格或列表选中一部漫画 → 信息面板 → "编辑信息"（`⌘E`）打开编辑器；选中多部 → 批量编辑器（仅显示可批量设置的字段）。
2. 字段分组（与 YACReader 一致的信息分组，便于用户迁移）：
   - **常规**：Series、Title、Number、Count、Volume、Alternate Series/Number/Count、Series Group、Type（comic/manga/western manga/webcomic/4koma）、Language、Age Rating
   - **创作**：Writer、Penciller、Inker、Colorist、Letterer、Cover Artist、Editor
   - **出版**：Publisher、Imprint、Format、Color/BW、Year、Month、Day、Genre
   - **剧情**：Story Arc、Arc Number/Count、Characters、Teams、Locations、Main Character or Team、Synopsis、Review、Notes、Tags
   - **封面**：当前封面预览 + "设为封面页…"、"载入自定义图片"、"重置为默认"
3. 多作者字段：逗号分隔输入，编辑器提供"标签化输入"（回车确认），保存时仍以逗号拼接。
4. 保存行为：写库 → 若设置开启（`metadata.writebackMode`）则同步写回 ComicInfo.xml → 更新 `edited = 1`、`last_time_metadata_set = now` → 刷新信息面板与网格显示。
5. 批量编辑：只写用户实际修改过的字段（未触碰的字段保持各部漫画原值）。

**数据与接口**：`comic_update_metadata`、`comic_update_batch`；`edited`、`last_time_metadata_set`。
**已实现（2026-09-26）**：迁移 0007 新增 `edited` / `last_time_metadata_set`；
`library_comic_metadata`（读取全部字段）、`library_comic_update_metadata`（单条 + 乐观锁）、
`library_comic_update_metadata_batch`（批量，只写触碰过的字段；数字字段 `null` = 清空）；
编辑器（⌘E）按 常规 / 创作 / 出版 / 剧情 分组，脏字段高亮；`edited = 1` 后扫描/强制重扫不再覆盖元数据。
**仍待补**：Age Rating / Language / Imprint / Format / Color / Month / Day / Story Arc / Characters / Teams /
Locations / Main Character / Review / Tags / Series Group 等字段尚未入库（`docs/03` 第 4 节的全量 schema），
写回 ComicInfo.xml 属 LIB-21（M5-2）。

**边界与错误**

- Number/Volume 允许非数字（字符串字段）。
- Year 范围 1800–2100，Month 1–12，Day 1–31，越界提示不保存。
- 写回失败（只读介质、空间不足）→ 库内已保存，提示"写回文件失败（已保存到库内）"，并在信息面板标记警告图标。
- 并发修改：以 `last_time_metadata_set` 做乐观锁，冲突时提示"该漫画已被其他窗口/进程修改"。

**验收标准**：编辑 10 个字段后写回，用外部工具（`unzip -p x.cbz ComicInfo.xml`）验证 XML 内容正确；CBR 文件走 `sidecar` 模式生成同名 `.xml`。

### LIB-21 元数据写回 ComicInfo.xml（P1）

**目标**：让元数据跟随文件本身，不锁定在应用数据库里。

**交互**：设置 `metadata.writebackMode`：`sidecar`（默认，非 ZIP 格式用侧车 XML）/ `skip`（从不写回）；编辑器与批量编辑保存时自动触发；另有"导出元数据到文件…"手动入口（选择目标目录，为每部漫画生成 XML，不修改原文件）。

**数据与接口**：`metadata_write_comicinfo`；实现细节见 `03` 第 4.3 节。
**已实现（2026-09-26）**：设置键 `metadataWritebackMode`（`sidecar` = ZIP 原地写回 + 其它格式侧车 XML；
`skip` = 从不写回，只存库内）；`library_writeback_metadata`（单条，编辑器保存后自动调用）、
`library_export_metadata`（右键「导出元数据到文件…」，写 `<目录>/<文件名>.xml`，不改原文件）；
写回前校验文件可写 + 剩余空间 ≥ 文件大小 × 1.2，ZIP 走「临时文件 → fsync → 原子替换」并保留条目顺序与压缩方式，
条目被占用时重试 2 次；写回后重算哈希并按新哈希更新 `comic_info.hash`（**保留 `comic_info.id` 与进度/评分/标签**），
成功写 `organize_journal(action = 'metadata_writeback')`。
写回后的哈希登记统一走 `merge_comic_info_into_hash`（M5-8 收口）：新哈希未被占用时直接更新，
已被另一条记录占用时把本记录并入对方（用户状态取并集、空元数据补齐、副本重指向后删除被并记录），
结果通过 `WritebackOutcome.merged_into` 返回，编辑器提示「与库中已有副本内容相同，记录已合并」。
**仍待补**：把 `page_index` 的尺寸/宽页标记写入 `<Pages>`（需要先落地逐页索引表）。

**边界与错误**

- 目标文件被其它进程占用 → 重试 2 次后报错，保留库内数据。
- 写回前校验 ZIP 可写；写回后重新计算哈希（内容变了！）→ **重要**：写回会改变文件哈希，导致 `comic_info.hash` 变化。处理策略：写回后按新哈希更新 `comic_info.hash` 并保留 `id` 与用户状态（避免进度丢失），同时检查是否与新哈希冲突（若冲突则合并记录并提示）。
- 写回记录审计：`scan_error` 不记录成功；成功写入 `organize_journal`（`action = 'metadata_writeback'`）以便追溯。

**验收标准**：写回后文件哈希变化的场景下，用户状态（阅读进度/评分/标签）不丢失；连续两次写回结果幂等（第二次内容一致）。

### LIB-24 Comic Vine 抓取（P1）

**目标**：自动获取元数据与高清封面。

**交互流程（三步向导）**

1. **配置**：首次使用提示需要免费 API Key（链接到 comicvine.com/api），输入后存 Keychain 并测试连通性。
2. **选择卷（Volume）**：以库里选中的漫画的 `series` + `number` 预填搜索；结果列表显示封面、卷名、起始年份、出版社、期数；用户选定一卷。
3. **匹配期号**：展示该卷的期号列表（封面 + 编号 + 标题 + 发布日期），与库中漫画列表左右对照；支持拖拽对齐、按序自动匹配（series+number）、手工选择；支持"只匹配未填元数据的漫画"。确认后批量写入。

**抓取内容**：Volume（name、start year、publisher、count of issues、description、cover）、Issue（issue number、title、cover date、store date、description、writers、pencillers、characters、teams、locations、story arc、person credits）、封面图（选原图或缩放版）。

**数据与接口**：`metadata_comicvine_search_volume` / `_list_issues` / `_apply`；`comic_vine_id` 字段；请求节流 `comicvine.throttleMs`（默认 1200 ms，遵守官方限流）；失败重试 3 次指数退避（1s/4s/12s）；遇到 420/429 时暂停 60 s 并在 UI 提示。

**已实现（2026-09-26，后端 + 命令）**：
- 核心 `comicvine` 模块：`ComicVineClient`（节流 1200 ms、5xx/网络错误按 1s/4s/12s 退避重试、420/429 暂停 60 s 后重试一次并标记 `was_rate_limited`、401/403 提示 Key 无效）、
  `/volumes/?filter=name:<关键词>` 与 `/issues/?filter=volume:<id>` 解析（`field_list` 限定字段）、
  `apply_comicvine_issue`（默认**只填空字段**，`overwrite = true` 才覆盖已有值；返回写入字段数）。
- 传输层抽象 `ComicVineTransport`：测试用 mock + 录制 fixture（**不发真网络请求**）；真实实现 `CurlTransport` 走系统 `curl`，避免为一次抓取引入 Rust TLS 依赖（如需纯 Rust 客户端可替换该实现）。
- IPC：`library_comicvine_search_volumes` / `_list_issues` / `_apply`（apply 可选下载封面写入自定义封面，不改原文件）；API Key 存设置键 `comicVineApiKey`。
**三步向导已落地（2026-09-26）**：右键「从 Comic Vine 获取…」→ ①配置 Key（保存后立刻用预填关键词做连通性测试，Key 无效/限流都停在原步骤提示）
②选卷（关键词可改，列出卷名/起始年/出版社/期数）③匹配期号（按期号精确匹配、缺失时按顺序回退，可手工改或选「不写入」；
「覆盖已有值」默认关闭、「把封面写为自定义封面」默认开启；完成后提示写入字段数并刷新网格）。
**仍待补**：Keychain 存储（现为设置文件）、`comic_vine_id` 落库与批量「只匹配未填元数据」入口、
characters/teams/locations/story arc 字段（依赖 M5-1 的全量字段列）、拖拽对齐（现为下拉选择）。

**边界与错误**

- API Key 无效 → 明确提示并提供重新输入入口。
- 网络不可用 → 提示并允许稍后重试；不阻塞其它功能。
- 结果为空 → 提示"换个关键词/直接输入 Volume ID"。
- 抓取覆盖已有用户编辑内容 → 默认**只填空字段**；提供"覆盖已有值"开关（明确警告）。
- 封面写入选 `custom_cover`（不修改原文件），并记 `uses_external_cover = 1`。

**验收标准**：用 mock HTTP 服务（录制真实响应为 fixture，测试不发真网络请求）完成一次 5 部漫画的抓取，字段映射正确率 100%；限流逻辑在有 420 响应时正确退避。

### LIB-25 Comic Vine 标签下载（P2）

**目标**：为已抓取过的漫画补充 tags/人物等标签类信息。

**交互**：多选 → 右键"从 Comic Vine 下载标签" → 后台批量执行（进度可取消）→ 完成后提示写入条数。

**数据与接口**：写入 `comic_info.tags`（与用户自定义标签同一字段，默认**追加不覆盖**，用逗号去重）。

**边界与错误**：未匹配到卷/期的漫画跳过并汇总；避免与 `label`（用户标签系统）混淆，UI 文案必须写清"这是元数据标签，不是左侧标签分类"。

**验收标准**：批量 50 部漫画，限流下不触发 429；重复执行不产生重复标签。

---

## L4 浏览与导航

### LIB-08 网格浏览（P0）

**目标**：书库的主视图，快速浏览大量封面。

**交互**

- 虚拟化网格（`@tanstack/react-virtual`）：行虚拟化 + 固定列数（按容器宽度自适应 3–10 列）；单元格显示封面 + 标题 + 系列/期号 + 阅读状态角标 + 评分星标。
- 悬停：显示简要信息卡（标题、系列、页数、体积、添加时间、标签），鼠标停留 600 ms 后出现。
- 选择：单击选中、`⌘`/`Shift` 多选、`⌘A` 全选；选中项显示在底部状态条（"已选 N 部"）。
- 右键菜单：打开、在访达中显示、设为已读/未读、设置评分、设置类型、设为封面、编辑信息、添加到…、删除…。
- 拖放：拖入文件/文件夹 → 导入到当前目录；拖入图片到单元格 → 设为该漫画封面；拖动单元格到目录 → 移动文件（LIB-27）。
- 键盘：方向键移动，回车打开，空格预览（P2）。
- 阅读状态可视化：未读（无角标）、在读（进度条角标）、已读（对勾）；"最近"（蓝点）；缺失文件（红色感叹号）。

**数据显示**：封面来自 `cover://thumb/<libraryId>/<comicId>?w=320&h=480&v=<coverStamp>`；未生成封面时先显示占位（按 `cover_size_ratio` 预留正确宽高比，避免布局跳动），后台生成后替换。

**边界与错误**

- 20,000 项网格滚动必须 60 fps：只渲染可视行 + 上下各 2 行；图片使用 `loading="lazy"` 与 `decoding="async"`。
- 缺失文件用占位图 + 角标。

**验收标准**：20,000 项库首屏 ≤ 500 ms 出现首批封面；滚动全程 ≥ 58 fps（E2E 采样）。

### LIB-09 文件夹树导航（P0）

**目标**：按磁盘目录结构浏览。

**交互**：左侧树（虚拟化，支持 10,000 节点）；展开/折叠（状态持久化）；单击导航；右键菜单：新建文件夹、重命名、删除、更新此文件夹、设为根、在访达中显示；顶部面包屑显示当前路径并支持点击跳转；顶部显示当前目录的漫画数与子目录数。

**数据与接口**：`query_folders`；`folder.path` 相对路径；面包屑由路径拆分（避免递归查询）。

**边界与错误**

- 目录重命名（在应用内）→ 同步更新磁盘与 DB（LIB-33），保持状态字段。
- 目录在 Finder 中被改名 → 更新库时识别为"删除 + 新增"，状态丢失；UI 在更新后提示"检测到 N 个目录被重命名，是否迁移状态？"（按子项哈希匹配，P2 增强）。

**验收标准**：10,000 节点的树展开/折叠流畅，键盘导航（↑↓←→）可用。

### LIB-14 信息面板（P0）

**目标**：查看选中项的详情。

**交互**：右侧面板；内容随选择变化：

- 单个漫画：封面（可拖放替换）、标题/系列/期号、页数、体积、添加时间、最近阅读、阅读进度（x/y + 百分比）、评分（可点击星级）、标签、列表归属、Comic Vine 链接（若有）、文件路径（可复制）、"在该目录中显示"。
- 多个漫画：数量、总体积、总页数、类型分布、平均评分；批量操作按钮。
- 目录：目录名、子目录数、漫画数、阅读/收藏状态（可切换）、目录封面（可设置）、更新时间。
- 阅读列表/标签：名称、包含数量、"重命名"、"删除"。
- 空态（无选择）：显示库概览（LIB-19 的简版）+ 快捷入口。

**数据与接口**：`query_comics`（带 `include: ["info","labels","lists"]`）；面板数据通过事件 `cs://library/changed` 增量刷新。

**边界与错误**：元数据缺失字段显示"—"而非空白；面板宽度可拖拽并记忆。

**验收标准**：选中切换 ≤ 50 ms 出内容；编辑元数据后面板无需手动刷新即更新。

### LIB-17 默认列表：收藏 / 继续阅读 / 最近 / 未读 / 在读（P0）

**目标**：提供开箱即用的筛选视图。

**交互**：左侧栏"图书馆"分组的固定条目：

- **继续阅读**：`has_been_opened = 1 AND read = 0`，按 `last_time_opened DESC`，显示进度；顶部横幅（可关闭）展示最近 3 部，点击直接续读。
- **收藏**：`comic_default_list(favorites)` 手工维护。
- **最近添加**：`added` 在 `metadata.recentDays` 天内（默认 7 天）。
- **未读**：`has_been_opened = 0`。
- **在读**：`has_been_opened = 1 AND read = 0`。

**数据与接口**：`query_continue_reading`、`default_list` 表；"继续阅读"默认可由阅读器回写进度自动维护。

**边界与错误**：空列表显示引导文案与插图（对标 YACReader 的空态），例如"你还没有开始阅读任何漫画"。

**验收标准**：阅读器读到第 10 页后返回书库，"继续阅读"顺序与进度正确；标记已读后条目从列表消失。

### LIB-38 导航历史与状态恢复（P1）

**目标**：像浏览器一样前进/后退，并恢复滚动位置。

**交互**：工具栏前进/后退按钮 + `⌘[` / `⌘]`；在不同视图（网格/信息/列表）间切换时恢复各自的滚动位置与选中项；关闭应用再打开恢复到上次位置。

**数据与接口**：前端维护导航栈（最多 50 层），持久化到 `library_settings.lastNavigationState`；后端只需提供当前目录与筛选条件。

**边界与错误**

- 前进/后退越界时按钮禁用。
- 目录被删除后回退到最近的可用父目录并提示。

**验收标准**：连续 20 次导航后前进/后退结果正确；重启应用恢复到退出前的目录、滚动位置与筛选条件。

**已实现（2026-09-27，核心 + IPC + UI）**：前端 `navigation` 模块维护导航栈（上限 50 层），
范围变化（默认列表 / 标签 / 阅读列表 / 目录 / 收藏）压入新的一层，搜索词与排序属于「就地替换」；
每层保存视图（关键词 / 排序 / 方向 / 筛选 / 范围 / 目录）+ 选中项 + 活动漫画 + 网格滚动位置 + 目录相对路径。
工具栏「← 后退 / 前进 →」按钮（越界禁用）与 `⌘[` / `⌘]`；切换时恢复滚动位置与选中项。
持久化：库级设置 `lastNavigationState`（`library_navigation_state` / `library_set_navigation_state`，
上限 64 KB），前端去抖 500 ms 写入，打开/切换库时读回并应用，因此重启后回到退出前的目录、滚动位置与筛选条件。
目录被删除/改名时按路径回退到**最近可用父目录**（都找不到则回「全部漫画」），状态栏提示 6 秒后自动消失。
`parseNavigation` 对外部 JSON 做严格收窄，非法内容一律回落默认视图（不猜测结构）。

### LIB-37 背景图（用当前封面）（P2）

**目标**：视觉上更沉浸（对标 YACReader）。

**交互**：设置中开启；当前选中的漫画封面作为窗口背景，模糊 `blur` 与不透明度 `opacity` 可调；切换选中时带 300 ms 淡入淡出；性能不足时自动禁用（帧率 < 50 连续 2 s）。

**数据与接口**：复用 `cover://full` 的低分辨率请求（例如宽 800）；前端用 CSS `filter: blur()`。

**边界与错误**：封面缺失时用中性渐变；深色/浅色主题下的对比度需满足可读性（前景文字对比度 ≥ 4.5:1）。

**验收标准**：开启背景后网格滚动仍 ≥ 58 fps。

**已实现（2026-09-27，核心 + IPC + UI）**：设置键 `libraryBackgroundFromCover`（默认关闭）、
`libraryBackgroundOpacity`（0.05–0.8，默认 0.35）、`libraryBackgroundBlur`（0–40 px，默认 24），
在信息面板「外观」里开关与调节（越界值后端 `AppSettings::validate` 拒绝）。
背景直接复用 `cover://thumb/<id>?v=<coverStamp>` 缩略图（320×480，反正要模糊，比 800 宽的全尺寸请求更省），
两层交叉淡入淡出 300 ms（`prefers-reduced-motion` 下关闭动画），封面缺失/记录缺失时用中性渐变兜底；
遮罩用主题背景色 62–78% 叠在模糊封面上，前景文字仍走原有 token（对比度不因背景下降）。
性能保护：背景开启时用 rAF 采样帧率，连续 2 s 平均低于 50 fps 就在**本次会话**自动关闭并提示（设置保持不变）；
`shouldDisableForPerformance` 是纯函数，有单测覆盖。
**仍待补**：≥ 58 fps 的验收需要在真机用 `VITE_PERF_PROBE=1` 的滚动帧率探针实测（本次只做了逻辑与构建验证）。

---

## L4b 阅读状态与阅读器联动

### LIB-12 阅读状态、评分与类型（P0）

**目标**：把"读到哪、好不好看、是什么类型"沉淀成可筛选的数据。

**交互**

- **阅读状态**：未读 / 在读 / 已读。来源有三：用户手动设置（右键菜单/信息面板/快捷键）、阅读器自动回写（打开即"在读"，读到最后一页自动"已读"）、批量操作（多选设置）。
- **评分**：0–5 星，支持半星（0.5 步进）；网格与信息面板可直接点星；右键"重置评分"。
- **类型**：comic / manga（右开）/ western manga（左开）/ webcomic（连续滚动）/ 4koma；右键"设置类型"或信息面板下拉；类型会影响阅读器的默认阅读方向与模式。
- **目录状态**：目录的"已读完（finished）"与"已收藏完整（completed）"可切换，作用于该目录下所有漫画的聚合状态显示。

**数据与接口**：`comic_set_read`、`comic_set_rating`、`comic_set_type`、`folder_set_status`；字段 `read` / `has_been_opened` / `current_page` / `rating` / `type`（见 `03`）。

**状态推导规则（必须实现为一处共享逻辑）**

```
未读   := has_been_opened = 0
在读   := has_been_opened = 1 AND read = 0
已读   := read = 1
```

**边界与错误**

- 阅读器把最后一页读完 → `read = 1`；用户把页面翻回前面 → 不自动取消已读（需手动）。
- 评分支持 0（未评分）与 0.5 起的最小值之间的区别：`rating = 0` 表示未评分，UI 显示空心星。
- 类型变更只影响默认值，不覆盖用户在阅读器中的临时选择。

**验收标准**：三种状态在网格角标、筛选、搜索（`read:`/`hasBeenOpened:`）中一致；半星评分可保存与显示。

### LIB-13 在阅读器中打开（P0）

**目标**：书库与阅读器的核心联动入口。

**交互**

- 双击单元格 / 回车 / 工具栏"打开"→ 用阅读器打开该漫画；若该漫画有进度，直接跳到 `current_page` 并显示"继续阅读第 N 页"的提示浮层。
- 右键"用阅读器打开（从第 1 页）"→ 忽略进度从头读。
- 阅读器未安装或路径无效 → 明确提示并给出设置入口（设置里指定可执行文件路径）。
- 多选后打开 → 依次打开（按当前排序顺序），阅读器侧"下一部漫画"可继续（READ-03）。

**数据与接口**

```
comic-reader --library <libraryDbPath> --comic-id <id> [--page <n>] [--mode single|double|continuous]
```

- 优先通过 Unix socket 让已运行的阅读器实例换书（避免窗口爆炸）；若用户开启 `reader.singleInstance = false` 或阅读器未运行，则 spawn 新进程。
- 书库应用在打开后监听 `cs://reader/progress` 事件，更新对应单元格的进度显示（不整表刷新）。

**边界与错误**

- 文件缺失（`missing = 1`）→ 禁止打开并提示"文件不存在，是否重新定位？"
- 阅读器崩溃/未响应 → 书库应用不阻塞（fire-and-forget），仅在 5 s 内未收到 `opened` 回报时记录日志。
- 路径含特殊字符（空格、Unicode、换行）→ 参数数组传递，禁止拼接 shell。

**验收标准**：从书库打开第 37 页 → 阅读器显示第 37 页；阅读器翻到第 50 页 → 书库网格进度立即更新为 50/总数。

---

## L5 搜索与筛选

### LIB-10 搜索（自由文本 + 字段语法 + 预设）（P0）

**目标**：从数万部漫画中定位目标，且支持精确的复合条件。

**交互**

- 顶部搜索框（`⌘F` 聚焦）；输入即时搜索（去抖 180 ms）；结果在网格中原地展示，并显示"找到 N 部漫画 / M 个目录"。
- 搜索框右侧下拉：**快捷预设**（未读 / 在读 / 高评分 / 最近添加 / 已读完）、**搜索语法帮助**（打开对话框，含字段表与示例，可复制示例）。
- 清空搜索（`Esc` 或清空按钮）恢复当前目录视图。
- 搜索范围：默认当前库全库；提供"仅当前目录"开关（按 `folder.path` 前缀过滤）。

**查询语法（必须完整实现，语法是用户可见契约）**

```
query      := or_expr
or_expr    := and_expr ( "OR" and_expr )*
and_expr   := not_expr ( ("AND")? not_expr )*        // 空格等同 AND
not_expr   := ["NOT"] primary
primary    := field_condition | "(" or_expr ")" | free_text
field_condition := field (":" | "=" | ">=" | "<=" | ">" | "<") value
value      := quoted_string | bare_token
```

**字段表（与 `03` 的列一一对应，闭集）**

| 类别 | 字段 | 类型 | 示例 |
|---|---|---|---|
| 常规 | `title` `series` `number` `volume` `type` `rating` `tags` | 文本/枚举/数值 | `series:"Starfall"`, `rating>=4`, `type:manga` |
| 创作 | `writer` `penciller` `inker` `colorist` `letterer` `coverartist` `editor` | 文本 | `writer:Smith` |
| 剧情 | `storyarc` `arcnumber` `arccount` `characters` `teams` `locations` `maincharacter` `synopsis` | 文本/数值 | `characters:Solara` |
| 出版 | `publisher` `imprint` `format` `agerating` `genre` `languageiso` `date` `seriesgroup` `alternateseries` `alternatenumber` `alternatecount` `count` | 文本/数值 | `publisher:Image` |
| 阅读与文件 | `read` `hasBeenOpened` `edited` `color` `numpages` `filename` `folder` `added` `lastTimeOpened` | 布尔/数值/日期 | `read:false`, `added<7` |
| 目录 | `completed` `finished` `foldertype` `added` `updated` | 布尔/枚举/日期 | `finished:false` |

**语义规则**

1. `:` 为"包含"（大小写不敏感子串，等价于 `LIKE %value%`）；`=` 为"完全相等"。
2. 数值字段支持 `>` `>=` `<` `<=` `=`；布尔字段接受 `true/false/yes/no/1/0`。
3. 日期字段（`added`、`lastTimeOpened`、`updated`）语义为"距今天数"：`added<7` = 最近 7 天内添加；`added>30` = 30 天前及更早。
4. 枚举字段：`type` 接受 `comic|manga|westernmanga|western|webcomic|web|4koma|yonkoma`（大小写不敏感，多别名归一）。
5. `"引号"` 保护空格与特殊字符；`(` `)` 控制优先级；`NOT`/`-` 取反。
6. 无字段名的裸文本 → **全字段搜索**（title/series/writer/characters/tags/summary/notes/synopsis 等的 OR 组合；CJK 查询走 `LIKE`，见 `03` 第 2.5 节）。
7. 空查询 = 无过滤。
8. 语法错误 → 输入框下方显示错误位置与期望值（例如 `rating>=abc` → "rating 需要数字"），并保留上一次有效结果，不清空网格。

**快捷预设**（内置查询，下拉即可用）

| 名称 | 等价查询 |
|---|---|
| 未读 | `hasBeenOpened:false` |
| 在读 | `hasBeenOpened:true AND read:false` |
| 高评分 | `rating>=4` |
| 最近添加 | `added<7` |
| 已读完 | `read:true` |
| 已收藏 | `list:favorites`（特殊字段，见下） |

**特殊字段 `list:` / `label:`**（P1）：`list:favorites`、`list:"我的阅读顺序"`、`label:"待重读"`。

**数据与接口**：`query_search { query, scope, sort, pagination }`；Rust 侧 `search_engine`：词法分析 → AST → SQL（`LIKE`/`=`/比较/`EXISTS` 子查询 for list/label）→ 与排序、分页组合；`comic_fts` 用于裸文本的排序优化（先 FTS 命中集，再与其它条件求交）。

**边界与错误**

- 查询注入：全部走参数绑定，禁止字符串拼接 SQL；字段名走白名单映射。
- 超长查询（> 1,000 字符）拒绝并提示。
- `LIKE` 通配符 `%`/`_` 由用户输入时转义（`ESCAPE '\'`）。
- 结果上限：分页每次 200 条；总数用 `COUNT(*)` 单独查询并缓存 5 s。

**验收标准**

- 至少 40 条查询语法单元测试（含错误输入），全部通过。
- 20,000 项目录下裸文本查询 ≤ 150 ms；复合查询 ≤ 250 ms。

---

## L6 排序、组织与重命名

### LIB-11 排序与分页（P0）

**目标**：按用户关心的维度排列。

**排序键（全部实现，含升降序）**：文件名、标题、系列、系列+期号（自然序，默认）、期号、卷、出版社、年份/日期、添加时间、最近打开、评分、页数、体积、阅读状态、类型、标签数。

**交互**：工具栏排序下拉 + "升序/降序"切换；网格按行分组显示（可选按首字母/系列分组，P2）；用户选择持久化到 `library_settings.sortDefault/sortDirection`（按目录分别记忆，P1）。

**数据与接口**：排序在 SQL 层完成（利用索引），系列+期号排序用 `series` + 自然序 `number`（存额外排序键 `number_sort`，或注册 SQLite 自定义函数 `natural_key()`）。

**边界与错误**：空值排序位置固定（始终在后）；自然序对比必须与 `04` 第 4.1 节的实现一致（共享同一函数，避免两处实现分歧）。

**验收标准**：`series + number` 排序结果符合人工核对清单（含 `1, 2, 10, 10.5, Annual 1`）。

### LIB-28 拖拽排序与序号分配（P1）

**目标**：把阅读顺序写进元数据（对标 YACReader 的 "Assign current order to comics"）。

**交互**：在阅读列表视图内可拖拽调整顺序（保存 `comic_reading_list.ordering`）；另提供两个命令：

- **按当前顺序分配期号**：把选中漫画的 `number` 依次设为起始值、起始+1…（对话框：起始编号、步长、是否只处理未编号项）。
- **按当前顺序写入阅读列表顺序**：仅更新列表 ordering（不改元数据）。

**数据与接口**：`comic_assign_numbers { start, step, onlyEmpty }`；事务批量更新；提供"撤销上一次批量编号"（保存原值快照，见 organize_journal）。

**边界与错误**：可能出现重复 `number`（同系列）→ 分配前检测并在预览中列出冲突项。

**验收标准**：对 20 部漫画分配 `1..20` 后，网格按自然序显示与拖拽顺序一致；撤销后完全恢复原值。

**已实现（2026-09-26，核心 + IPC + UI）**：迁移 0011 给 `organize_journal` 补 `run_id`，编号批次按批次精确回放旧值。
`assign_numbers_preview`：按传入顺序（当前视图/拖拽顺序）生成新期号，`onlyEmpty` 时跳过的行不占号；
新期号与**同系列、且不在本批改写范围内**的已有期号冲突时，该行标 `conflict` 并在冲突清单里列出占用者（同批一起分配时，被改写的行会腾出旧期号，不算冲突）。
`assign_numbers_apply`：整批一个事务，只写 `will_change` 行，`number` 与 `edited` / `last_time_metadata_set` 同批更新，
旧值以 JSON 快照写进 `organize_journal(run_id)`；`assign_numbers_undo` 按每份元数据最早的快照恢复，撤销过一次的批次拒绝再撤销；
`last_assign_numbers_run` 提供「撤销上一次批量编号」。IPC：`library_assign_numbers_preview` / `_apply` / `_undo` / `_last`。
UI：右键「按当前顺序分配期号…」→ 起始编号 / 步长 / 只处理未编号项 → 逐行预览（含冲突清单）→ 应用汇总（N 已编号 / M 跳过 / K 失败）→「撤销本次编号」，
对话框底部另有「撤销上一次批量编号（N 部）」。阅读列表内的拖拽排序继续走 `library_reorder_list`（只写 `comic_reading_list.ordering`）。

### LIB-26 按元数据重命名文件（P1）

**目标**：把命名混乱的文件整理成一致格式。

**交互流程（必须是"预览 → 应用 → 可撤销"三步）**

1. 选中漫画（可跨目录）→ 右键"重命名文件…"打开对话框。
2. 顶部输入 **文件名格式**（默认 `{series} {number:000}`），下方实时预览列表：`新版名称 | 原名称 | 状态`。
3. 状态分六类（必须全部实现）：`will_rename`、`unchanged`（新名等同旧名）、`conflict`（目标已存在）、`missing`（源文件不存在）、`no_metadata`（模板所需字段为空）、`manual_change`（用户手改过的行，应用时保留）。
4. 支持开关"只显示需要变更的项"；支持逐行手工改写目标名；支持"移出列表"（不处理该项）。
5. 应用后显示汇总：`N 个已重命名 / M 个跳过 / K 个失败`，并提供"撤销"（撤销本次运行的整批操作）与"复制失败明细"。

**模板语法（权威定义）**

| 语法 | 含义 | 示例 |
|---|---|---|
| `{field}` | 插入元数据字段（字段名 = `03` 的列名，另加 `year`、`month`、`day`、`title`、`series`、`number`、`volume`、`publisher`、`writer` 等） | `{series}` |
| `{number:000}` | 数字补零（`:` 后为格式，位数不足补 0） | `{number:000}` → `007` |
| `{number}` | 原样插入 | |
| `<...>` | **可选段**：段内所有字段都为空时整段消失（含标点） | `< ({year})>` |
| 其它字符 | 字面量 | ` - ` |
| `/` | **文件名格式中禁止**（提示改用"整理到文件夹"）；路径格式中作为目录分隔 | |

**字段为空时的行为**：`{field}` 单独出现且为空 → 该行状态为 `no_metadata` 并跳过（不生成 `null` 之类的垃圾名）。可选段 `<...>` 内的字段全空时整段消失。

**示例**

```
格式：{series} ({year}) - {number:000}< - {title}>
输入：series=Starfall, year=2024, number=7, title="" → "Starfall (2024) - 007"
输入：series=Starfall, year=NULL, number=7, title="Dark" → "Starfall - 007 - Dark"
输入：series="", year=NULL, number=1 → 跳过（no_metadata）
```

**数据与接口**：`organize_preview`（只读计算，返回每行状态与新名）、`organize_apply`、`organize_undo`；写 `organize_run` / `organize_journal`。

**已实现（2026-09-26，核心 + IPC）**：迁移 0010 `organize_run`（批次，崩溃后 `status = running` 可提示继续/撤销）；
`render_template` 支持 `{field}` / `{field:000}`（数字补零，非数字原样）/ `<可选段>`（段内全空整段消失，含标点）/ 文件名中禁 `/`；
`sanitize_name` 处理 `:` `/`、前导 `.` 与 255 字节上限；预览六类状态全部实现（`will_rename` / `unchanged` / `conflict` / `missing` /
`no_metadata` / `manual_change`，手改行由 `with_manual_target` 生成、目标已存在时降级为 conflict）；
应用逐行改名 + 写库 + `organize_journal` 记账（仅大小写变化走临时名两步改名），撤销按相反顺序还原且单行失败不影响其它行；
IPC `library_organize_preview` / `_apply` / `_undo`（7 个新类型）。
**对话框已落地（2026-09-26）**：右键「重命名文件…」→ 顶部填格式（默认 `{series} {number:000}`）、300ms 防抖实时预览、
「只显示需要变更的项」开关、逐行手改目标名（转为 `manual_change`）、逐行「移出列表/移回列表」、
应用后显示 `N 已处理 / M 跳过 / K 失败` 与「撤销本次操作」「复制失败明细」；`/` 路径模板属 LIB-27 的「整理到文件夹…」。
**仍待补**：`organize_run` 的「上次未完成」提示入口（命令 `library_organize_unfinished` 已就绪，界面提示待接）。

**边界与错误**

- 非法字符：macOS 上 `/` 与 `:`（Finder 显示为 `/`）必须替换；文件名以 `.` 开头需告警；长度 > 255 字节需截断并提示。
- 大小写不敏感文件系统（APFS 默认）：`abc.cbz` → `ABC.cbz` 视为改名（需两步重命名避免冲突）。
- 目标已存在且内容相同（同哈希）→ 提示"目标文件已存在且内容相同"，提供"删除重复副本"或"跳过"。
- 应用过程中断电/崩溃 → 重新打开时检测 `organize_run.status = running`，提示"上次整理未完成"，提供"继续"或"撤销已完成的步骤"。
- 撤销时目标文件已被用户改名/删除 → 该行标记失败并列出，其余行继续撤销（禁止整体回滚半途失败）。

**验收标准**

- 预览状态判定 6 类各有单测（含 Unicode、空格、`#`、`&`、前导零）。
- 应用后文件系统与数据库一致（用 fixture 目录做真实文件操作测试）。
- 撤销后目录结构与文件名与操作前逐字节一致（对比快照）。

### LIB-27 按元数据整理到文件夹（P1）

**目标**：把散落的文件组织成 `系列/卷` 结构。

**交互**：与 LIB-26 同一对话框，切换到"路径格式"输入（默认 `{series}/Vol.{volume}`）；预览列显示 `新位置 | 原位置 | 状态`；额外状态：`new_folder`（需要创建目录，记在行的 `detail` 里：`新目录: …`）、`moved_back`（撤销中）、`empty_folder`（整理后产生空目录，可自动清理并汇总提示）。

**已实现（2026-09-26，核心 + IPC）**：`render_path_template`（按 `/` 分层、逐段套用 LIB-26 语法、段内可选段可含分隔符）、
`organize_folder_preview`（复用六类状态；目标在库外/含 `..` 判为 conflict 并说明；需要建目录时在 `detail` 标注；模板以 `/` 结尾时只给目录、沿用原文件名）、
`organize_folder_apply`（建目录 → 同卷 `rename`、失败回退「复制 + 校验 + 删除」→ 同步 `comic.path`/`parent_id` 与 `folder` 表 → 写 `organize_journal`），
撤销复用 `organize_undo`（日志记相对路径，跨目录也能还原到原位置）；IPC `library_organize_folder_preview` / `_apply` 与 `library_organize_unfinished`（未完成批次）。
**对话框已落地（2026-09-26）**：右键「整理到文件夹…」复用同一预览表（默认模板 `{series}/Vol.{volume}/`），逐行手改/移出列表/只显示需变更/应用/撤销都可直接用。
**仍待补**：空目录自动清理与汇总提示、与重命名同屏的模式切换（现为两个右键入口）。

**规则**

- 路径格式用 `/` 分层，最后一段是文件名（若最后一段不含 `{...}` 则沿用原名）。
- 目标目录不存在则创建（预览中标记 `new_folder`）。
- 目标位置在库根之外时禁止（防止误移出库）。
- 与 LIB-26 共用日志与撤销机制；一次运行可以同时改名与移动。
- 移动后自动更新 `comic.path` / `comic.parent_id`，并同步 `folder` 表（创建缺失的目录记录）。

**边界与错误**：跨卷移动（库根在 A 盘、目标在 B 盘）→ 禁止（提示"目标不在库内"）；同卷移动用 `rename`（原子），跨目录移动失败时回退为"复制 + 校验 + 删除"，失败任一步骤则保留原文件。

**验收标准**：把 50 个散落文件整理进 8 个系列目录，撤销后完全还原；中途强杀进程后能继续或撤销。

---

## L7 封面系统

### LIB-07 封面提取与缩略图缓存（P0）

**目标**：网格浏览的基础设施。

**交互**：入库时后台生成；未生成时网格显示按宽高比占位的骨架屏；生成失败显示占位图标（可右键"重新生成封面"）。

**数据与接口**

- 输出：`.comiclibrarian/cache/thumbs/<hash 前2位>/<hash>-<coverStamp>.webp`，320×480（保持比例，不足填空或按比例裁剪由设置决定，默认 `contain` 留白透明）。
- 生成策略：每部漫画只解码封面页；并发 `min(4, cores/2)`；解码后立即释放原图。
- 失效：`coverStamp` 变化（改封面页/换自定义封面/编辑元数据）→ URL 的 `v` 变化 → 重新生成。
- 清理：设置中"清理缓存"删除 `cache/`；库信息面板显示缓存占用。

**边界与错误**

- 封面页损坏或格式不支持 → 降级尝试第 1 页 → 再失败用纯色占位（写入 `scan_error`）。
- 目录封面：优先 `folder.custom_image`，否则用 `first_child_hash` 对应漫画的封面，否则显示文件夹图标。
- 缩略图生成失败的重试上限 3 次（记录次数，避免每次启动都重试）。

**验收标准**：2,000 张缩略图生成 ≥ 20 张/s；缓存目录体积符合预期（≈ 30 KB × 漫画数）。

### LIB-22 自定义封面（P1）

**目标**：用户可以用任意图片覆盖默认封面（对标 YACReader 的封面管理）。

**交互（四种入口，全部实现）**

1. **设为封面页**：信息面板/右键 → "设置封面页…" → 打开页选择器（缩略图列表）→ 选定第 N 页 → 写 `cover_page = N`。
2. **载入自定义图片**：文件选择器（支持 png/jpg/webp）→ 复制到 `cache/covers/` → 写 `custom_cover` 表 → `uses_external_cover = 1`。
3. **拖放**：把图片文件拖到网格单元格或信息面板封面上即完成同样操作。
4. **删除自定义封面**：恢复为默认封面页。

**数据与接口**：`cover_set_custom`、`cover_set_page`、`cover_clear`；写入后更新 `last_time_cover_set`。

**边界与错误**：非图片文件 → 报"不是有效图片"；超大图片（> 50 MB 或 > 12000 px）→ 先缩放存储（最长边 2000 px）；透明 PNG 保留 alpha（缩略图背景用单元格底色）。

**验收标准**：四种入口都能生效且网格立即更新（≤ 200 ms）；重启后保持。

### LIB-23 封面批量导出（P1）

**目标**：导出封面用于分享或备份。

**交互**：多选 → 右键"保存封面为图片…" → 选择目标目录 → 按 `系列 期号.ext` 命名导出（默认 JPG q92，可选 PNG/原图）；文件名冲突时追加序号；完成提示导出数量与目标路径。

**数据与接口**：`cover_export { comicIds, dir, format, size }`。
**已实现（2026-09-26）**：迁移 0009 新增 `cover_is_custom`（区分「按 `cover_page` 生成」与「自定义封面」，
由 `set_cover_page` / `set_custom_cover` 写入）；`library_export_covers`：
命名 `系列 期号.ext`（缺失时回退文件名），重名追加 ` (2)`、` (3)`…；格式 `jpg`（q92）/ `png` / `original`；
`maxSize` 为最长边上限（0 = 原图）；默认封面从漫画文件取 `cover_page` 页的**原始分辨率**，
自定义封面导出库内缓存文件；目标目录不可写时立即报错（先写探测文件再逐部导出，失败计入 `skipped`）。
入口：右键「保存封面为图片…」（多选时导出全部选中）。
**仍待补**：导出进度条与取消（当前是逐个同步导出，完成一次性提示）；LIB-22 的「页选择器（缩略图列表）」
仍是页号输入框。

**边界与错误**：目标目录不可写 → 报错并中止（不产生半成品）；导出中取消 → 保留已导出的文件并提示。

**验收标准**：50 部漫画导出无重名覆盖；导出的图片能被系统预览打开。

### LIB-32 封面包打包 / 解包（P2，兼容 YACReader 的 `.clc`）

> **不做（2026-09-27 决定）**：见 `08` 的 M8-5。下面是历史规格，保留备查。

**目标**：在机器之间迁移封面（YACReader 的 "Pack/Unpack covers"）。

**交互**

- **打包**：选择库 → 导出 `<库名>.clc`（ZIP 容器，内含 `covers/<hash>.jpg` + `manifest.json`）。
- **解包**：选择 `.clc` 文件 → 校验 → 按哈希匹配库中漫画 → 导入为自定义封面（跳过不存在的哈希）。
- 兼容性：若检测到 YACReader 生成的 `.clc`（无 manifest），按文件名哈希匹配导入。

**数据与接口**：`cover_pack { libraryId, outPath }`、`cover_unpack { libraryId, clcPath }`。

**边界与错误**：损坏的包 → 报错不部分导入；同名哈希冲突 → 提示覆盖策略。

**验收标准**：打包 → 清空缓存 → 解包，封面完全恢复；用 YACReader 生成的样本 `.clc` 能成功导入（fixture 测试）。

---

## L8 标签与阅读列表

### LIB-15 标签（Label，含颜色）（P0）

**目标**：跨目录的分类维度。

**交互**

- 左侧栏"标签"分组：新建标签（输入名称 + 颜色选择器，默认从调色板轮换）、重命名、删除（二次确认，说明"只删除标签，不删除漫画"）、拖拽调整顺序。
- 给漫画打标签：右键"添加到…"菜单、信息面板的标签区域（可搜索、可新建）、拖拽漫画到左侧标签节点。
- 从标签移除：右键"从该标签移除"或信息面板点击标签上的 ×。
- 标签视图：网格展示该标签下所有漫画；空态显示"该标签还没有漫画"。

**数据与接口**：`label` / `comic_label` 表；`query_comics { filter: { labelId } }`；排序用 `label.ordering`，漫画在标签内的顺序用 `comic_label.ordering`（支持拖拽排序）。

**边界与错误**：标签名重复 → 提示；标签名长度 ≤ 64；颜色必须是合法十六进制。

**验收标准**：一部漫画可属于多个标签；删除标签后漫画本身与其它标签不受影响。

### LIB-16 阅读列表（P0）

**目标**：用户自定义的有序阅读集合（对标 YACReader 的 Reading Lists）。

**交互**

- 新建/重命名/删除列表；把漫画加入列表（右键"添加到…"，可多选）；列表内拖拽排序；从列表移除（不删除文件）。
- 列表视图显示序号、封面、标题；支持"按当前顺序分配期号"（LIB-28）。
- 列表内可继续加目录（P2：允许把一个目录作为列表项，展开显示其中的漫画）。

**数据与接口**：`reading_list` / `comic_reading_list` 表；`reading_list_*` 命令组。

**边界与错误**：同一漫画重复加入 → 幂等（不产生重复行）；删除列表 → 只删关系，不删漫画。

**验收标准**：拖拽重排后重启仍保持顺序；列表内漫画的阅读进度与网格视图一致（同一 comic_info）。

### LIB-17 补充：收藏（Favorites）与"添加到…"菜单（P0）

**目标**：一键收藏，并统一所有"添加到"入口。

**交互**：右键/信息面板的"添加到…"菜单列出全部标签与列表（含"收藏"），带复选状态；`⌘D` 快捷收藏当前选中项；收藏视图同标签视图。

**数据与接口**：`default_list(kind='favorites')` + `comic_default_list`。

**边界与错误**：与标签、列表的菜单项需分组清晰（默认列表 / 标签 / 阅读列表），避免用户混淆（对标 YACReader 的 "Add to..." 体验）。

**验收标准**：`⌘D` 收藏后立即出现在收藏视图；再次按下取消收藏并给出提示。

---

## L9 文件与磁盘操作

### LIB-18 删除（磁盘）与移除（库内）（P0）

**目标**：区分"从磁盘删文件"和"只从库/列表里移除"，避免误删。

**交互与语义**

| 操作 | 入口 | 行为 | 确认文案要点 |
|---|---|---|---|
| 从磁盘删除 | 右键"删除…"（`⌘⌫`） | 文件移入废纸篓（`trash` crate）；DB 标记 `missing` 并在地毯式清理时移除 | 明确列出将删除的文件数与总大小 |
| 从库移除 | 右键"从库中移除" | 只删 `comic` 记录（保留文件）；用户状态随 `comic_info` 保留（若无人引用则清理） | 说明"文件不会被删除" |
| 从标签/列表移除 | 标签/列表视图右键 | 只删关系 | 说明"文件与库记录保留" |
| 删除元数据 | 右键"删除漫画信息" | 清空 `comic_info` 的元数据字段并 `edited=0`（保留进度、评分、标签） | 说明"只清元数据" |
| 删除目录（磁盘） | 目录右键 | 递归移入废纸篓 | 强警告：显示路径、含多少文件、总大小；需输入目录名二次确认 |

**数据与接口**：`comic_delete`、`comic_remove`、`folder_delete`、`comic_delete_metadata`。

**边界与错误**

- 无写权限 / 文件被占用 → 报错并列出失败项，成功的继续。
- 已删除文件的记录保留 `missing = 1`，UI 显示为"缺失"，不显示封面（用占位图）。
- 删除目录后若其下有漫画被其它库引用（同哈希），不影响其它库。

**验收标准**：删除 10 个文件后，废纸篓中可恢复；"从库移除"不改变磁盘；两者在 UI 中的视觉区分明显（不同图标与颜色）。

### LIB-33 库内文件夹操作（P1）

**目标**：在应用里安全地新建/重命名/删除目录，并保持库状态。

**交互**：目录右键菜单 → 新建文件夹（在选中目录下创建并选中）、重命名（输入框，校验非法字符）、删除（同 LIB-18 的目录删除）。重命名后刷新树与网格，保持 `finished`/`completed`/`type`/`custom_image` 等状态。

**数据与接口**：`folder_create`、`folder_rename`、`folder_delete`；重命名在**同一事务**中更新所有子孙目录的 `path` 前缀（SQL 用 `path` 前缀替换），失败则回滚并提示。

**边界与错误**

- 名称非法（含 `/`、`:`、以 `.` 开头）→ 拒绝并给出具体原因。
- 目标名已存在 → 拒绝（大小写不敏感比较）。
- 磁盘重命名成功但 DB 更新失败 → 记录到日志并在 UI 明确提示"磁盘已改名，库需更新"（提供一键"更新库"）。

**验收标准**：重命名含 3 层子目录的目录后，所有子项路径与状态正确；故意制造 DB 失败时能给出可恢复的提示（单测注入故障）。

### LIB-34 第三方阅读器集成（P2）

**目标**：用其它阅读器打开漫画。

**交互**：设置中填写命令模板，例如 `/Applications/Panels.app/Contents/MacOS/Panels "{comic_file_path}"`；右键菜单出现"用第三方阅读器打开"（仅在配置后显示）。

**数据与接口**：`thirdPartyReader.command`（含占位符 `{comic_file_path}`、`{page}`、`{library_root}`）。

**边界与错误**：模板缺少 `{comic_file_path}` → 设置页报错；程序不存在 → 提示并保留设置；启动失败 → 显示 stderr 摘要。

**验收标准**：用 `/usr/bin/true` 与一个脚本（记录参数）验证参数传递正确（参数数组 spawn，无 shell 注入）。

**已实现（2026-09-27，核心 + IPC + UI）**：核心 `third_party` 模块把命令模板转成**参数数组**后直接
`Command::spawn`（不经 shell，`;` `|` `$(...)` 只会作为普通字符留在同一个参数里），支持双引号包裹与 `\"` 转义，
三个占位符 `{comic_file_path}` / `{page}` / `{library_root}` 在**每个**参数里替换；
模板非空、含 `{comic_file_path}`、引号闭合、程序段非空四项校验（设置键 `thirdPartyReaderCommand`）；
程序不存在 → `NotFound`「找不到第三方阅读器: …」；启动后 500 ms 内非零退出 → 报「退出码 + stderr 摘要（≤500 字符）」，
仍在运行则视为启动成功并交给后台线程回收（不产生僵尸进程；macOS 对新建可执行文件的首次执行检查会占用这段时间）。
IPC：`library_check_third_party`（传模板按它校验、不传读设置；返回 `configured` / `program` / `exists` / `error`）与
`library_open_third_party`（取漫画绝对路径、当前页与库根做替换）。
UI：信息面板「第三方阅读器」区块（模板输入 + 占位符提示 + 本地校验即时提示 + 保存后显示「已保存：<程序>」或
「已保存，但找不到程序」；缺占位符时保存按钮禁用）；右键菜单「用第三方阅读器打开」**仅在模板非空时出现**，
启动失败通过状态栏提示。

---

## L10 维护与数据安全

### LIB-30 备份 / 恢复 / 修复 / 重建（P1）

**目标**：用户永远不会因为应用问题丢库数据。

**交互**

- **立即备份**：菜单"库 → 备份数据库"，完成后提示路径与体积，并在"备份历史"里列出（可"在访达中显示""删除""恢复"）。
- **恢复备份**：选择备份文件 → 校验完整性 → 提示"将替换当前数据库，是否继续"（若库正被阅读器使用则提示先关闭）→ 替换前把当前库另存为 `recovery/`。
- **修复**：`quick_check` → （可选）`integrity_check` → 自动修复可修复问题 → 报告修复摘要。
- **重建数据库**：保留用户状态（评分/进度/标签/列表/封面/自定义封面），重建索引数据；执行前自动导出 `rebuilt-state.json`。
- **自动备份**：见 `03` 第 8.2 节；在设置中可关闭自动备份（不推荐）。

**数据与接口**：`maintenance_*` 命令组；`backup_history` 表；`maintenance.lock` 文件。

**边界与错误**

- 备份时磁盘空间不足 → 明确报错并删除半成品文件。
- 恢复需要独占：若检测到维护锁或 WAL 活跃写入，先停止/等待，超时 10 s 后提示"请关闭阅读器后重试"。
- 损坏数据库启动检测：打开失败 → 进入"库受损"向导（尝试修复 / 从备份恢复 / 重建 / 取消）。

**验收标准**：人为破坏 DB 文件头部 → 启动进入受损向导 → 从自动备份恢复成功；恢复后用户状态与文件记录一致。

**已实现（2026-09-26，核心 + IPC + UI）**：核心 `maintenance` 模块；
迁移 0012 建 `backup_history`；`maintenance.lock` 用 `fs4` 独占锁（最多等 10 s，超时提示「请关闭后重试」）。
- **备份**：`backup_now(kind)` 走 SQLite Online Backup API（不阻塞读写），文件写
  `.comiclibrarian/backups/<YYYY-MM-DDTHH-MM-SS>.db`，登记 `backup_history` 并按类型保留
  （自动 5 / 手动 10 / 迁移前 3，超出删文件 + 删记录）；打开库时每日首次自动备份
  （`library_settings.lastAutoBackupDay`）。
- **恢复**：`restore_backup` 先校验备份（可打开 + `quick_check` + 含 `library_info`），
  `wal_checkpoint(TRUNCATE)` 有活跃写入时报错，当前库先复制到 `.comiclibrarian/recovery/<时间戳>.db`，
  再用 Online Backup API 覆盖当前连接（连接保持可用），最后补跑迁移。
- **修复**：`repair(deep)` = `quick_check`（可选 `integrity_check`）+ `REINDEX` + 清理孤立 `comic_info` + `VACUUM`，
  结果含检查原文、动作清单与问题清单；检查不通过时不改动数据，由界面引导恢复或重建。
- **重建**：`rebuild_index` 先导出 `.comiclibrarian/rebuilt-state.json`（逐哈希的元数据 + 评分/进度/阅读状态 +
  封面页/自定义封面 + 标签/列表/收藏名），再清空 `folder` / `comic` 重新扫描，随后按哈希回放状态与归属，
  最后清理孤儿元数据；封面文件按哈希存放因此不受影响。
- **损坏向导**：`diagnose_library` / `repair_library` / `restore_library` 不经过 `LibraryStore`，
  库打不开时也能体检、修复、从备份恢复；书库应用在 `library_open` 返回 `databaseCorrupt` 时自动弹「库受损」对话框
  （尝试修复 / 从备份恢复 / 重新打开）。
IPC：`library_maintenance_backup` / `_backups` / `_delete_backup` / `_restore` / `_repair` / `_rebuild` /
`_diagnose` / `_repair_path` / `_restore_path`；UI：工具栏「库维护」对话框（立即备份、备份历史恢复/删除、快速与深度检查、重建）。

**仍待补**：设置里的「自动备份开关」（当前固定每日首次自动备份）、备份历史的「在访达中显示」入口。

### LIB-29 重复漫画检测（P1）

**目标**：找出同一部漫画的多个副本，释放空间。

**交互**：菜单"工具 → 查找重复项"：按哈希分组列出（组内显示路径、体积、页数、修改时间、阅读状态），支持：

- 展开每组的副本列表，标记"保留项"（默认保留：最近打开或路径最短者）。
- 批量"移入废纸篓"其它副本（二次确认显示将释放的空间）。
- "忽略此组"（写入忽略表，后续不再提示）。
- 导出报告 CSV。

**数据与接口**：`comic_duplicates { minGroups }`；SQL：`SELECT hash, COUNT(*) FROM comic JOIN comic_info ... GROUP BY hash HAVING COUNT(*) > 1`；忽略列表存 `library_settings.duplicateIgnores`。

**边界与错误**：同哈希不同文件名的"不同版本"（例如重新扫描）→ 报告中显示差异（页数/体积/修改时间）供用户判断；删除最后一份副本时禁止（至少保留一份）。

**验收标准**：10 组重复、每组 2–3 份，识别准确率 100%，删除后释放空间与预期一致。

**已实现（2026-09-26，核心 + IPC + UI）**：核心 `duplicates` 模块按内容哈希分组（`HAVING COUNT(*) >= minCopies`），
每组列出副本的路径 / 体积 / 页数 / 修改时间 / 阅读状态，并给出**差异摘要**（页数、体积、修改时间不同时逐条列出）；
默认保留项 = 最近打开优先、其次路径最短（副本共享 `comic_info`，因此通常按路径决定）。
删除走 `delete_duplicate_copies(keep, deletes)`：后端强制「保留项不在删除列表、所有待删项与保留项同哈希」，
逐条移入废纸篓并返回失败明细；`remove_comic` 现在会清理无人引用的 `comic_info`（避免孤儿记录占着 hash 唯一索引）。
忽略列表存 `library_settings.duplicateIgnores`（JSON 哈希数组），检测默认略过、`includeIgnored` 时标 `ignored`。
`export_duplicates_csv(dir, includeIgnored)` 写 `<目录>/duplicates.csv`（hash/系列/期号/文件名/路径/体积/页数/修改时间/阅读状态/保留/忽略）。
IPC：`library_duplicates` / `_ignore` / `_delete` / `_export`；UI：工具栏「查找重复项」对话框（分组列表、逐组选保留项与待删副本、
二次确认显示将释放的空间、忽略/取消忽略、导出 CSV）。

**同哈希记录合并（M5-2 收口）**：`merge_comic_info_into_hash` 在写回后登记哈希——空闲则直接更新；被占用则把本记录并入对方
（进度/评分取较大值、`read`/`has_been_opened` 取或、`last_time_opened` 取较晚、`added` 取较早、元数据空值补齐、
`comic.comic_info_id` 重指向并删除被并记录、记 `organize_journal(action = 'merge_comic_info')`）。

---

## L11 导入与导出

### LIB-31 漫画信息包导出/导入（`*.ydb`，P1）

**目标**：把元数据与阅读状态导出/导入，可与 YACReader 互通。

**交互**

- **导出**：菜单"库 → 导出漫画信息…" → 选择输出路径（默认 `<库名>-info.ydb`）→ 选择范围（全部/选中/当前目录）→ 导出。
- **导入**：菜单"库 → 导入漫画信息…" → 选择 `.ydb` → 选择目标目录（默认库根）→ 预览匹配结果（按哈希匹配 N 条、未匹配 M 条）→ 导入。

**格式**：SQLite 数据库，含 `comic_info`（我们的 schema 子集）+ `db_info(version, app)`。字段命名与 `03` 一致；导入时忽略未知列，缺失列取默认值。

**边界与错误**

- 导入时默认**不覆盖**已有用户编辑字段（可选"覆盖元数据"开关）；进度/评分/标签默认合并（取"更晚者"或"更完整者"，规则：进度取较大值，评分非 0 优先，标签取并集）。
- 版本不兼容（未来 schema）→ 提示需要更新应用。
- 导入中断 → 事务回滚，不产生半成品。

**验收标准**：导出 → 清库 → 导入，元数据与用户状态完全一致；与 YACReader 导出的 `.ydb` 互相导入成功（fixture 测试）。

**已实现（2026-09-26，核心 + IPC + UI）**：核心 `ydb` 模块。
- **格式**：`db_info(version INTEGER, app TEXT, exported_at INTEGER)` + `comic_info`（本项目 snake_case 子集：
  20 个元数据列 + `count`/`alternate_*` + `read`/`rating`/`current_page`/`has_been_opened`/`last_time_opened`/
  `added`/`num_pages`/`cover_page`/`edited`/`last_time_metadata_set`，另加 `labels`/`lists`（JSON 名数组）与 `favorite`）。
- **导出** `export_ydb(comic_ids, path)`：按 `comic_info` 去重（同哈希副本只导一条），目标文件已存在时拒绝覆盖；
  标签/列表取名字并集、收藏取或。
- **导入** `import_ydb(path, overwrite)`：整包先校验（`quick_check` + 必须有 `comic_info` + 每行必须有 hash +
  整数版本不得高于当前），再整批一个事务写入，任何错误回滚；
  按哈希匹配库内记录，未匹配计入 `unmatched`；**默认只填空白字段**，`overwrite = true` 才覆盖已有元数据；
  进度/评分/最近打开取较大值、`read`/`has_been_opened` 取或、`added` 取较早、标签/列表取并集（缺的标签/列表按名字补建）、收藏取或。
- **互通**：读取按列名取值，同时接受 YACReader 的 camelCase 列名（`genere`→`genre`、`synopsis`→`summary`、
  `date`→`year`、`coverPage`/`numPages`/`currentPage`/`hasBeenOpened`/`lastTimeOpened`/`lastTimeMetadataSet`、
  `alternateSeries`/`alternateNumber`/`alternateCount`/`coverArtist`），未知列忽略、缺失列取默认值，
  TEXT 版本号（YACReader 的 `db_info.version`）放行。
- **预览** `ydb_preview(path)`：只读返回总数 + 匹配/未匹配计数 + 前 200 条（系列/期号/状态），界面先看结果再决定导入。
- IPC：`library_export_ydb` / `library_ydb_preview` / `library_ydb_import`；UI：工具栏「导出漫画信息…」
  （默认文件名 `<库名>-info.ydb`，有选中导选中、否则导当前视图）与「导入漫画信息…」（预览 + 覆盖开关 + 导入）。

**仍待补**：反向互通（把我们导出的包给 YACReader 读）未验证——我们的列名是 snake_case，YACReader 按 camelCase 取值，
需要改导出列名或另写一套列；M8-4「从 YACReader 库导入（LIB-42）」会复用这里的列名别名表。

### LIB-42 从 YACReader 库导入（P2）

> **不做（2026-09-27 决定）**：不提供「导入 YACReader 库」（`library.ydb` + `.yacreaderlibrary/`）。
> 下面的交互与验收标准保留为历史记录；映射依据见 `03` 第 9 节（该表仍被 M5-11 的 `.ydb` 列名别名复用）。

**目标**：老用户迁移。

**交互**：菜单"文件 → 导入 YACReader 库…" → 选择 YACReader 库根目录（含 `.yacreaderlibrary/`）→ 预览（漫画数、标签数、列表数、封面数）→ 选择"创建新库"或"导入到当前库" → 执行（进度可取消）。

**数据与接口**：映射规则见 `03` 第 9 节；导入后提示"需要执行一次更新库以完善信息"并提供一键执行。

**边界与错误**

- YACReader 库版本过新/过旧 → 尽量读取已知表结构，失败则明确报错并建议先用 YACReader 打开一次再导出。
- 封面文件（YACReader 存于其库目录）→ 复制到我们的缓存目录并按哈希命名。

**验收标准**：用 YACReader 10.3.1 生成的样本库导入后，漫画数、标签数、列表数、阅读进度、评分、封面全部正确（逐项断言）。

---

## L12 服务器与 WebUI（P2）

### LIB-40 局域网服务器（P2）

**目标**：让平板/手机在浏览器里看书（对标 YACReader 的 server + 移动 App）。

**交互**：设置 → 服务器：开关、端口（默认 8765）、绑定范围（仅本机/局域网）；开启后显示 `http://<IP>:<port>`、二维码（手机扫码）、"复制链接"、"打开 Web UI"；显示已连接客户端数与最近请求时间。

**数据与接口**：`axum` 服务，复用 `library` crate 的查询；HTTP 端点：

```
GET /api/libraries
GET /api/library/{uuid}/folders?path=
GET /api/library/{uuid}/comics?folder=&sort=&offset=&limit=
GET /api/comic/{hash}/cover?w=
GET /api/comic/{hash}/pages            # 页清单 + 尺寸
GET /api/comic/{hash}/page/{n}?w=&fmt=  # 与 comic:// 相同的图像管线
GET /api/search?q=&library=
POST /api/comic/{hash}/progress         # 回写进度/书签
```

**安全**：默认仅监听局域网；可选"要求 6 位配对码"（首次连接输入，存 Keychain，带会话 cookie）；拒绝路径穿越（只允许哈希/ID 寻址）；限流每 IP 每分钟 600 请求。

**边界与错误**：端口被占用 → 提示换端口；无网络接口 → 提示"请先连接网络"；服务崩溃 → 自动重启（最多 3 次）并记录。

**验收标准**：同一网络下用手机浏览器完成"浏览目录 → 翻页 → 进度回写 → 回桌面继续阅读"的完整闭环。

### LIB-41 WebUI（P2）

**目标**：浏览器端阅读体验（复用阅读器前端）。

**交互**：`http://<IP>:<port>/` 提供网格浏览 + 阅读器（复用 `web/packages/reader-app` 的组件，通过 HTTP 适配层替换 IPC 层）；支持继续阅读、搜索、排序（与桌面端一致）、键盘翻页。

**数据与接口**：与 LIB-40 相同的 API；阅读器前端通过 `IpcAdapter` 抽象（桌面用 Tauri invoke，WebUI 用 fetch），这是 P2 的关键设计约束：**所有数据访问必须经过适配层接口**。

**边界与错误**：移动端触摸手势（捏合缩放、左右滑动翻页）必须支持；桌面端与 WebUI 的阅读进度写入冲突 → 以"最后写入者胜"并保留最大值策略。

**验收标准**：WebUI 与桌面端展示一致的库内容与阅读进度。

---

## L13 设置、托盘与统计

### LIB-35 托盘图标（P2）

**目标**：常驻后台，快速打开库或继续阅读。

**交互**：设置项"关闭窗口时最小化到托盘""启动时不显示主窗口"；托盘菜单：打开书库、继续阅读（最近 5 部）、暂停/恢复更新、退出。

**数据与接口**：`tauri-plugin-window-state` + 托盘 API（`TrayIconBuilder`）；macOS 上使用模板图标（适配深浅色）。

**边界与错误**：macOS 无托盘（Dock 模式）时降级为 Dock 菜单；退出应用需确保扫描/组织任务安全中止（提示"正在更新库，是否仍要退出"）。

**验收标准**：关闭窗口后进程仍在、托盘菜单可用；退出后无残留进程与锁文件。

**已实现（2026-09-27，核心 + IPC + UI）**：`rust/apps/library/src/tray.rs` 用 Tauri `TrayIconBuilder`
（`tauri` 打开 `tray-icon` feature）建托盘，macOS 用模板图标（`icon_as_template`，自动适配深浅色）。
菜单：打开书库（显示并聚焦主窗口）、继续阅读（在读且最近打开的前 5 部，点击交给阅读器——复用 socket → 同目录
`comic-reader` → `open -a` 的回退链）、暂停/恢复自动更新、退出。
菜单在建立时、扫描结束后、进度写入/阅读器进度同步后重建，点托盘图标也会顺手刷新，因此「继续阅读」保持最新。
两个设置：`closeToTray`（关闭窗口 → 隐藏窗口，进程留在托盘）与 `startHidden`（启动即隐藏主窗口），
信息面板「后台与托盘」可切换；关闭窗口事件仅在**托盘可用**时拦截，托盘建不起来（无托盘宿主）时降级为 Dock 模式，
关闭窗口即正常退出并记日志。
暂停开关存 `LibraryState.scan_paused`：`library_scan` / `library_scan_start` 会直接拒绝（提示「自动更新已暂停」），
前端 10 分钟定时扫描也先查该状态；切换会广播 `library-scan-paused` 事件，托盘与信息面板双向同步
（IPC：`library_scan_paused` / `library_set_scan_paused`）。
退出走自定义菜单项：先给正在进行的扫描置取消标志并最多等 2 s 收尾，再 `app.exit(0)`（库连接随进程释放，
维护锁与 WAL 由 SQLite/OS 正常回收）。
**仍待补**：验收里的「关闭窗口后进程仍在 / 退出后无残留进程与锁文件」需要在真机手动跑一遍（本次只做了构建与逻辑验证）。

### LIB-43 统计面板（P2）

**目标**：了解收藏结构与阅读习惯。

**交互**：侧栏"统计"或菜单打开：漫画总数/总体积、按类型分布（饼图）、按出版社/年代分布（柱状）、阅读状态分布、评分分布、最近 30 天阅读量（按 `last_time_read` 统计）、最大的 10 部漫画。

**数据与接口**：SQL 聚合；大数据量下使用近似统计（采样）并标注。

**边界与错误**：字段缺失较多的库中，图表需显示"未知"分桶而不是丢弃数据。

**验收标准**：统计值与 SQL 直接查询一致（允许采样误差标注）；20,000 项库统计 ≤ 500 ms。

**已实现（2026-09-27，核心 + IPC + UI）**：核心 `stats` 模块一次查询给出总量（漫画/目录数、总体积、总页数，
走索引精确聚合）、阅读状态（未打开 / 在读 / 已读 / 收藏）、类型分布、评分分档（0.5 步长）、
出版社分布（Top 10 + 「其它」+「未知」）、年代分布（`year/10*10`，无年份归「未知」）、
最近 30 天每天的阅读量（按 `last_time_opened` 归 UTC 日并补齐空日期）、体积最大的 10 部。
**未知/其它分桶不丢数据**（缺出版社、缺年份的行分别落进「未知」）。
大库策略：超过 50,000 条时分布类查询按 `id % step = 0` 等距采样并置 `sampled = true` / `sample_step`，
界面标注「近似统计：分布类数据按 1/N 采样，总数与体积仍是精确值」。
IPC `library_stats`；UI 工具栏「统计」打开面板（总量与阅读状态两行 + 各维度条形图 + 最大 10 部列表 + 采样标注）。

**验收数据（2026-09-27）**：`cargo test -p comic-library-core --lib -- --ignored --nocapture stats_on_20k`
构造 20,000 条记录后统计耗时 **22.7 ms**（门槛 500 ms）；`cargo test -p comic-library-core stats` 3 条
（总量与直接 SQL 一致、未知分桶保留行、阅读状态与最近 30 天窗口）。

### L14 书库应用的快捷键与全局交互（P0/P1）

见 `07-ui-ux-and-shortcuts.md` 的快捷键全表（权威）。此处只列必须实现的行为约束：

- 所有快捷键必须可在设置中自定义（P1），冲突检测与"恢复默认"。
- 菜单栏（macOS 原生菜单）必须包含：文件（新建/添加/打开库）、编辑（搜索、全选、编辑信息）、视图（视图切换、排序、放大缩小网格）、库（更新、备份、修复、导入导出、退出）、窗口、帮助。
- 主工具栏：库选择、前进/后退、搜索、排序、视图切换、更新库、打开漫画。
