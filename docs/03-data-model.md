# 03 数据模型

---

## 1. 磁盘布局

### 1.1 库目录

用户在任意目录建立库（例如 `/Volumes/Comics`）。库的私有数据放在根目录下的隐藏目录：

```
<库根>/
├── .kwcomic/
│   ├── library.db              # 主数据库（SQLite, WAL）
│   ├── library.db-wal / -shm   # WAL 伴生文件（自动）
│   ├── backups/
│   │   ├── 2026-09-23T10-00-00.db
│   │   └── ...
│   ├── cache/
│   │   ├── thumbs/ab/abcdef-0.jpg     # 封面缩略图（512×768 JPEG q82）
│   │   └── pages/                     # 可选：页面尺寸索引之外的图像缓存
│   ├── recovery/                      # 损坏数据库的隔离区
│   ├── journal/                       # 组织/重命名操作日志（可撤销）
│   ├── maintenance.lock               # 维护锁
│   └── library.json                   # 库标识（uuid、名称、格式版本），人类可读
└── …（用户的漫画文件与目录，原样保留，不移动、不隐藏）
```

> 与 YACReader 的差异：YACReader 用 `.yacreaderlibrary/` + `library.ydb`。我们用 `.kwcomic/` + `library.db`，
> 不记录 `yacreader_compat`，也不提供 YACReader 库 / `.ydb` 信息包的导入（LIB-42 于 2026-09-27、LIB-31 于 2026-09-29 决定不做）。

### 1.2 应用数据目录

```
~/Library/Application Support/KWComic/
├── reader/
│   ├── settings.json        # 阅读器应用设置
│   ├── reader-state.db      # 独立文件阅读状态（无库时）
│   ├── open.sock            # 书库 → 阅读器的打开通道（`open_channel`；另有 open-queue.txt 队列文件）
│   └── …
├── library/
│   ├── settings.json        # 书库应用设置
│   ├── libraries.json       # 已知库清单（uuid → 根路径、名称、最后打开时间）
│   ├── progress.sock        # 阅读器 → 书库的进度通知
│   └── …
└── logs/
    └── app.log              # 两个应用共用；开发检出里写到仓库 target/app.log
```

缓存目录（可被系统清理）：`~/Library/Caches/KWComic/`（阅读器磁盘交付缓存在 `reader/rgba/`，
旧版 `reader/pages/` 编码格式已废弃，可整目录删除重建）。

---

## 2. 数据库 DDL（权威定义）

> 迁移脚本位于 `crates/library/migrations/NNNN_<name>.sql`，按序号在事务中应用。以下为最终形态（`0001_init.sql`）。
> 命名约定：列名 `snake_case`；时间统一 `INTEGER`（Unix 秒，UTC）；布尔用 `INTEGER 0/1`。

### 2.1 元信息

```sql
CREATE TABLE schema_migrations (
    version     INTEGER PRIMARY KEY,
    applied_at  INTEGER NOT NULL,
    description TEXT NOT NULL
);

CREATE TABLE library_info (
    id             INTEGER PRIMARY KEY CHECK (id = 1),  -- 单行表
    uuid           TEXT    NOT NULL UNIQUE,
    name           TEXT    NOT NULL,
    root_path      TEXT    NOT NULL,   -- 绝对路径（仅用于显示与校验）
    volume_id      TEXT,               -- 磁盘卷标识，用于检测库被移动/换盘
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    last_scan_at   INTEGER,
    comic_count    INTEGER NOT NULL DEFAULT 0,
    folder_count   INTEGER NOT NULL DEFAULT 0,
    read_count     INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE library_settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL        -- JSON 编码
);
```

### 2.2 目录与漫画

```sql
CREATE TABLE folder (
    id                INTEGER PRIMARY KEY,
    parent_id         INTEGER NOT NULL REFERENCES folder(id) ON DELETE CASCADE,
    name              TEXT    NOT NULL,
    path              TEXT    NOT NULL,           -- 相对库根的 POSIX 路径，'' 表示根
    finished          INTEGER NOT NULL DEFAULT 0, -- 阅读状态：已读完
    completed         INTEGER NOT NULL DEFAULT 1, -- 收藏状态：已收全
    num_children      INTEGER,                    -- 直接子项数（含子目录），缓存值
    first_child_hash  TEXT,                       -- 目录封面用（首个漫画的哈希）
    custom_image      TEXT,                       -- 自定义目录封面（相对 cache/folder-covers/）
    added             INTEGER NOT NULL,
    updated           INTEGER NOT NULL
);

CREATE UNIQUE INDEX folder_path_unique ON folder(path);
CREATE INDEX folder_parent_idx ON folder(parent_id);

> **M3 运行时子集（2026-09）**：`folder` 目前只落地 `id / parent_id / name / path` 四列，且**不建 `id = 1` 的根记录**——库根用 `parent_id = 0` 隐式表示（空库的目录计数因此为 0）。`finished` / `num_children` / `custom_image` 等列在 M5 引入目录操作与维护时一并补齐，届时再建立根记录。

CREATE TABLE comic (
    id             INTEGER PRIMARY KEY,
    parent_id      INTEGER NOT NULL REFERENCES folder(id) ON DELETE CASCADE,
    comic_info_id  INTEGER NOT NULL REFERENCES comic_info(id) ON DELETE RESTRICT,
    file_name      TEXT    NOT NULL,
    path           TEXT    NOT NULL,      -- 相对库根，含文件名
    size_bytes     INTEGER NOT NULL,
    mtime          INTEGER NOT NULL,      -- 文件修改时间（秒）
    added          INTEGER NOT NULL,
    updated        INTEGER NOT NULL,
);

CREATE UNIQUE INDEX comic_path_unique ON comic(path);
CREATE INDEX comic_parent_idx ON comic(parent_id);
CREATE INDEX comic_info_idx   ON comic(comic_info_id);
```

```sql
CREATE TABLE comic_info (
    id                INTEGER PRIMARY KEY,
    hash              TEXT    NOT NULL UNIQUE,   -- sha1(前 512KB) + size，见 2.4

    -- ── 内容事实（每次扫描可刷新） ─────────────────────────────
    num_pages         INTEGER,
    cover_page        INTEGER NOT NULL DEFAULT 1, -- 第几页作为封面（1 起）
    has_comic_info_xml INTEGER NOT NULL DEFAULT 0,

    -- ── 元数据（ComicInfo.xml 映射，见第 4 节） ────────────────
    title             TEXT,
    series            TEXT,
    number            TEXT,
    count             INTEGER,
    volume            TEXT,
    alternate_series  TEXT,
    alternate_number  TEXT,
    alternate_count   INTEGER,
    summary           TEXT,
    notes             TEXT,
    year              INTEGER,
    month             INTEGER,
    day               INTEGER,
    writer            TEXT,
    penciller         TEXT,
    inker             TEXT,
    colorist          TEXT,
    letterer          TEXT,
    cover_artist      TEXT,
    editor            TEXT,
    publisher         TEXT,
    imprint           TEXT,
    genre             TEXT,
    web               TEXT,
    language_iso      TEXT,
    format            TEXT,
    black_and_white   INTEGER NOT NULL DEFAULT 0,
    characters        TEXT,
    teams             TEXT,
    locations         TEXT,
    scan_information  TEXT,
    story_arc         TEXT,
    arc_number        TEXT,
    arc_count         INTEGER,
    series_group      TEXT,
    age_rating        TEXT,
    community_rating  REAL,
    main_character_or_team TEXT,
    review            TEXT,
    tags              TEXT,      -- 逗号分隔（Comic Vine 标签 / 用户标签）
    -- ── 用户状态（用户操作，扫描不得覆盖） ─────────────────────
    edited            INTEGER NOT NULL DEFAULT 0,  -- 元数据是否被用户改过
    read              INTEGER NOT NULL DEFAULT 0,
    has_been_opened   INTEGER NOT NULL DEFAULT 0,
    current_page      INTEGER NOT NULL DEFAULT 1,
    rating            REAL    NOT NULL DEFAULT 0,  -- 0–5，0.5 步进
    bookmark1         INTEGER NOT NULL DEFAULT -1,
    bookmark2         INTEGER NOT NULL DEFAULT -1,
    bookmark3         INTEGER NOT NULL DEFAULT -1,
    image_filters     TEXT,                        -- JSON：{"brightness":0,"contrast":0,"gamma":0,"rotation":0}
    last_time_opened  INTEGER,
    last_time_read    INTEGER,
    open_count        INTEGER NOT NULL DEFAULT 0,  -- 阅读账本：累计打开次数
    reading_seconds   INTEGER NOT NULL DEFAULT 0,  -- 阅读账本：累计阅读秒数

    -- ── 封面（见第 5 节） ──────────────────────────────────────
    cover_size_ratio      REAL,    -- 宽/高
    original_cover_size   TEXT,    -- "HxW" 字符串，兼容 YACReader 语义
    uses_external_cover   INTEGER NOT NULL DEFAULT 0,
    last_time_cover_set   INTEGER NOT NULL DEFAULT 0,
    last_time_metadata_set INTEGER NOT NULL DEFAULT 0,

    -- ── 外部数据源 ────────────────────────────────────────────
    comic_vine_id     TEXT,

    added             INTEGER NOT NULL
);

CREATE INDEX comic_info_series_idx     ON comic_info(series);
CREATE INDEX comic_info_series_num_idx ON comic_info(series, number);
CREATE INDEX comic_info_last_open_idx  ON comic_info(last_time_opened);
CREATE INDEX comic_info_read_idx       ON comic_info(read);
CREATE INDEX comic_info_rating_idx     ON comic_info(rating);
```

### 2.3 标签、列表与页面索引

```sql
CREATE TABLE label (
    id         INTEGER PRIMARY KEY,
    name       TEXT    NOT NULL UNIQUE,
    color      TEXT    NOT NULL,       -- "#RRGGBB"
    ordering   INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE comic_label (
    comic_info_id INTEGER NOT NULL REFERENCES comic_info(id) ON DELETE CASCADE,
    label_id      INTEGER NOT NULL REFERENCES label(id)      ON DELETE CASCADE,
    ordering      INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (comic_info_id, label_id)
);

CREATE TABLE reading_list (
    id         INTEGER PRIMARY KEY,
    name       TEXT    NOT NULL UNIQUE,
    ordering   INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE comic_reading_list (
    comic_info_id   INTEGER NOT NULL REFERENCES comic_info(id)   ON DELETE CASCADE,
    reading_list_id INTEGER NOT NULL REFERENCES reading_list(id) ON DELETE CASCADE,
    ordering        INTEGER NOT NULL DEFAULT 0,
    added_at        INTEGER NOT NULL,
    PRIMARY KEY (comic_info_id, reading_list_id)
);

-- 系统默认列表：favorites / continue_reading / recent / unread / in_progress
CREATE TABLE default_list (
    id       INTEGER PRIMARY KEY,
    kind     TEXT    NOT NULL UNIQUE,
    name_key TEXT    NOT NULL,          -- i18n key
    ordering INTEGER NOT NULL
);

CREATE TABLE comic_default_list (
    comic_info_id   INTEGER NOT NULL REFERENCES comic_info(id)   ON DELETE CASCADE,
    default_list_id INTEGER NOT NULL REFERENCES default_list(id) ON DELETE CASCADE,
    ordering        INTEGER NOT NULL DEFAULT 0,
    added_at        INTEGER NOT NULL,
    PRIMARY KEY (comic_info_id, default_list_id)
);

-- 页面索引缓存（阅读器首开探测逐页尺寸 → 书库对账搬进来；写回 ComicInfo <Pages> 用）
CREATE TABLE page_index (
    comic_info_id  INTEGER NOT NULL REFERENCES comic_info(id) ON DELETE CASCADE,
    page           INTEGER NOT NULL,     -- 1 起
    width          INTEGER,
    height         INTEGER,
    is_double_page INTEGER NOT NULL DEFAULT 0, -- 宽 > 高（与阅读器 wide_pages::detect 同口径）
    PRIMARY KEY (comic_info_id, page)
);

-- 自定义封面（拖放 / 选图），每部漫画最多一条
CREATE TABLE custom_cover (
    comic_info_id INTEGER PRIMARY KEY REFERENCES comic_info(id) ON DELETE CASCADE,
    file_path     TEXT NOT NULL,   -- 相对 .kwcomic/cache/covers/
    added_at      INTEGER NOT NULL
);
```

> **状态（2026-10-09，0.1.100）**：`page_index` 已建表（migration `0016_page_index.sql`），落的是
> 阅读器探测得到的尺寸与宽页标记：阅读器首开探测后写进自己的状态库（`reader_state.page_sizes`），
> 书库对账（`sync_from_reader_state`）时搬进本表，元数据写回时输出 ComicInfo `<Pages>`；
> 再次打开同一本直接复用缓存、不再逐页探测。规格里的 `name` / `size_bytes` / `kind`
> （及 `ComicInfo` 的 `Bookmark` 属性）**没有数据源，暂不建列**。
> **手动标记（2026-10-09，0.1.102）**：阅读器的浏览 / 右键菜单「标记本页为跨页」写 `reader_state.
> wide_page_overrides`（页码 → 是否跨页），对账时优先于「宽 > 高」写进本表的 `is_double_page`。
> 文件名启发式（`1011.jpg`）、展开顺延的写回仍未做——见 `docs/12` **R11**。

### 2.4 内容哈希规则（必须与 YACReader 兼容）

```
hash = sha1(文件前 512 * 1024 字节) 的十六进制 + ":" + 文件字节大小（十进制）
```

示例：`3f2b…9c:104857600`

- 文件小于 512 KB 时取全部内容。
- 该哈希作为 `comic_info.hash` 唯一键：**同一内容的不同副本共享一条 `comic_info`**（阅读进度、书签、评分、滤镜随之共享，与 YACReader 行为一致）。
- 文件被修改或重新打包后哈希变化，视为新漫画；旧记录由"清理孤立记录"维护操作移除。
- 扫描时若已存在相同哈希，只插入 `comic` 行，不重复计算元数据与封面。

### 2.5 全文检索（FTS5）

```sql
CREATE VIRTUAL TABLE comic_fts USING fts5(
    title, series, writer, penciller, characters, teams, locations,
    tags, summary, notes, review, story_arc, genre, publisher,
    content = 'comic_info', content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2'
);
-- 由 AFTER INSERT/UPDATE/DELETE 触发器同步（写法见 0001_init.sql）
```

> 中文检索：`unicode61` 不做中文分词。`search_engine` 检测到查询串含 CJK 时自动改走 `LIKE` 子串匹配。后续如需中文分词可切换 `simple` 分词器或引入 jieba 预处理（P2，需基准对比）。

> **M3 运行时状态（2026-09）**：`comic_fts` 已创建（列：title/series/writer/publisher/genre/summary 的运行时子集，
> 触发器同步，首次创建时 `rebuild`）。**裸文本过滤仍走 `LIKE`**（保证 `starfall` 里搜 `fall` 这类子串召回），
> FTS 只用于非 CJK 单关键词的 `bm25` 相关度排序——若用 FTS 命中集取交集会因分词语义漏结果，故未采用；
> 中文串不进 FTS（unicode61 不分词），与本节说明一致。索引字段待 M5 元数据列补齐后再扩展。

### 2.6 维护与日志表

```sql
CREATE TABLE organize_run (
    run_id       TEXT    PRIMARY KEY,
    kind         TEXT    NOT NULL,     -- rename | organize
    template     TEXT    NOT NULL,
    started_at   INTEGER NOT NULL,
    finished_at  INTEGER,
    status       TEXT    NOT NULL,     -- running | finished | undone | failed
    total        INTEGER NOT NULL,
    succeeded    INTEGER NOT NULL DEFAULT 0,
    failed       INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE organize_journal (
    run_id      TEXT    NOT NULL REFERENCES organize_run(run_id) ON DELETE CASCADE,
    seq         INTEGER NOT NULL,
    comic_id    INTEGER,
    action      TEXT    NOT NULL,      -- rename | move | mkdir
    from_path   TEXT    NOT NULL,
    to_path     TEXT    NOT NULL,
    status      TEXT    NOT NULL,      -- pending | done | failed | undone
    error       TEXT,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (run_id, seq)
);

CREATE TABLE scan_error (
    id         INTEGER PRIMARY KEY,
    run_id     TEXT,
    path       TEXT NOT NULL,
    error_code TEXT NOT NULL,
    detail     TEXT,
    created_at INTEGER NOT NULL
);

CREATE TABLE backup_history (
    id         INTEGER PRIMARY KEY,
    file_path  TEXT NOT NULL,
    kind       TEXT NOT NULL,     -- auto | manual | pre_migration
    size_bytes INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);
```

---

## 3. 关键不变量

1. `comic.path` 唯一；`comic.parent_id` 必须等于该路径父目录对应的 `folder.id`，库根目录下的漫画为 `0`（扫描器保证）。
2. `folder.path` 唯一且只存子目录（`parent_id = 0` 表示库根，见上方的 M3 运行时子集说明）。
3. `folder` 行只在“目录已从磁盘消失、且不含任何漫画与子目录”时被清理（`folder::sync_folders`）；级联删除与目录操作在 M5（LIB-33）接入，但**不删除** `comic_info`（可能被其他副本共享），孤立记录由维护操作清理。
4. 用户状态字段（`read`、`current_page`、`rating`、`bookmark1..3`、`image_filters`、`edited`、标签/列表关系、自定义封面）**永不被扫描覆盖**。
5. `num_pages`、`cover_size_ratio`、`page_index` 属于可重建数据，允许被扫描刷新。
6. 时间字段统一 UTC 秒；显示时按本地时区格式化。
7. 所有写操作在事务中完成，事务内不执行磁盘 IO（先算好再提交）。

---

## 4. ComicInfo.xml 映射（anansi-project v2.0）

权威 schema：`https://github.com/anansi-project/comicinfo` → `schema/v2.0/ComicInfo.xsd`。
实现时把该 XSD 复制到 `crates/metadata/schema/ComicInfo.v2.0.xsd` 供测试校验（**运行时不做严格校验**，用宽容解析）。

### 4.1 字段对照表

| ComicInfo 元素 | DB 列 | 类型 / 取值 | 备注 |
|---|---|---|---|
| `Title` | `title` | string | |
| `Series` | `series` | string | 排序主键之一 |
| `Number` | `number` | string | 保持字符串（可能是 `1.5`、`Annual 2`） |
| `Count` | `count` | int | |
| `Volume` | `volume` | string | |
| `AlternateSeries` / `AlternateNumber` / `AlternateCount` | 同名 snake_case 列 | | |
| `Summary` | `summary` | string | |
| `Notes` | `notes` | string | |
| `Year` / `Month` / `Day` | `year` / `month` / `day` | int | 分开存储，UI 合成日期 |
| `Writer` | `writer` | string | 多作者按原文逗号分隔，不拆分 |
| `Penciller` / `Inker` / `Colorist` / `Letterer` / `CoverArtist` / `Editor` | 同名列 | string | |
| `Publisher` / `Imprint` | `publisher` / `imprint` | string | |
| `Genre` | `genre` | string | 保留 ComicInfo 的拼写（历史原因），UI 显示 "Genre" |
| `Web` | `web` | string | |
| `PageCount` | `num_pages` | int | 与真实页数不一致时以真实页数为准，并记入 `scan_error` |
| `LanguageISO` | `language_iso` | string | |
| `Format` | `format` | string | |
| `BlackAndWhite` | `black_and_white` | 0/1 | |
| `Manga` | — | — | **不解析（2026-09-27 决定）**：漫画类型已删除，阅读方向由阅读器独立设置 |
| `Characters` / `Teams` / `Locations` | 同名列 | string | |
| `ScanInformation` | `scan_information` | string | |
| `StoryArc` | `story_arc` | string | |
| `SeriesGroup` | `series_group` | string | |
| `AgeRating` | `age_rating` | string | |
| `CommunityRating` | `community_rating` | REAL | 0–5 |
| `MainCharacterOrTeam` | `main_character_or_team` | string | |
| `Review` | `review` | string | |
| `Pages/Page` (`ComicPageInfo`) | `page_index` 表 | — | 见 4.2 |

### 4.2 `Pages/ComicPageInfo` 的用法（重要）

v2.0 支持逐页信息。`ComicPageInfo` 属性：`Image`（序号，0 起）、`Type`（FrontCover / InnerCover / Roundup / Story / Advertisement / Editorial / Preview / BackCover / Other）、`DoublePage`、`ImageSize`（KB）、`Key`、`Bookmark`、`ImageWidth`、`ImageHeight`。

本项目用途：

1. **写回时**把 `page_index` 的尺寸、宽页标记、封面页类型写进 `Pages`（✅ 2026-10-09，0.1.100：
   有逐页索引才输出这一段；`Image` 0 起、尺寸来自阅读器探测、宽页 `DoublePage="true"`、
   `cover_page` 那页标 `Type="FrontCover"`；`ImageSize` / `Key` / `Bookmark` 没有数据源，不写），
   让其他阅读器（YACReader / Chunky / Panels 等）获得一致的跨页体验。
2. **读取时**优先用 `Type=FrontCover` 确定封面页；没有 XML 时用文件名启发式（`cover`、`000`）+ 首图。
3. `DoublePage=true` 的页在双页模式下独占一个展开页。
4. 导出书签时可参考 `Key=true` 的页。

### 4.3 解析与写回规则

**解析（宽容）**

- 查找压缩包内 `ComicInfo.xml`：根目录优先，其次任意一层子目录（大小写不敏感，忽略 `__MACOSX`）。
- 编码：先看 XML 声明；无声明按 UTF-8 解析，失败回退 GB18030 / CP1252 并记录警告。
- 未知元素忽略；非法数字（`Number = "1-2"`）保留字符串；超长文本截断到 64 KB 并记录警告。
- 解析失败不阻断入库：漫画照常入库，`has_comic_info_xml = 0`，错误写入 `scan_error`。

**写回（仅 ZIP 系）**

- 支持 CBZ / ZIP：写临时文件 `name.cbz.tmp` → 保留原条目顺序与压缩方式（Deflated/Stored）→ 替换或新增 `ComicInfo.xml` → fsync → 原子替换 → 更新 `comic.mtime` 与 `has_comic_info_xml`。
- 写回前检查：文件可写、剩余空间 ≥ 文件大小 × 1.2；任一不满足则中止并保持原文件不变。
- CBR / CB7 / CBT：不支持原地写回。按设置 `metadata.writeback_mode` 处理：`sidecar`（同目录写 `同名.xml`）或 `skip`（仅存库内），默认 `sidecar`。

### 4.4 文件内嵌元数据（PDF Info 字典，2026-10-04）

没有 `ComicInfo.xml` 的格式由"文件自带的元数据"补位，目前只有 PDF 的 Info 字典
（pdfium `FPDF_GetMetaText`）：

| PDF Info | DB 列 | 规则 |
|---|---|---|
| `/Title` | `title` | 空白不写入；进库后就是卡片标题（与 ComicInfo.xml 的 `Title` 同一条路） |
| `/Author` | `writer` | 多作者按原文保留，不拆分 |
| `/Subject` | `summary` | |
| `/Keywords` | `genre` | 原文保留（逗号 / 分号分隔不归一），与 ComicInfo 的 `Genre` 同列 |
| `/CreationDate` | `year` | 只取 `D:YYYY…` 的年份；解不出 = 空（月日 / XMP 日期不解析） |

规则：

- **ComicInfo.xml 优先**：只有目标列为空（含"只有空白"）时才用内嵌元数据补位
  （`metadata::merge_source_metadata`，唯一调用方是 `ingest` 的两条入库路径）。
- 用户手工编辑过的记录（`comic_info.edited = 1`）在扫描刷新时整个元数据块不被覆盖（LIB-20）。
- 缺 pdfium / 打开失败 / 没有 Info 字典：字段留空并记一条日志，**不阻断入库**；
  CBZ / CBR / EPUB 没有内嵌元数据，这一步是空操作。
- 解码：pdfium 返回 UTF-16LE 字符串，中文标题直接可用（fixture `sample-comic.pdf` 即中文标题）。

---

## 5. 封面系统

| 概念 | 存储 | 说明 |
|---|---|---|
| 默认封面 | 由 `cover_page` 指向的页实时生成 | 不落盘原图 |
| 缩略图 | `.kwcomic/cache/thumbs/<xx>/<hash>-<coverStamp>.jpg` | 512×768 内适配，质量 82（2026-10-03 提高：详情栏封面清晰度） |
| 自定义封面 | `cache/covers/<hash>-<coverStamp>.<ext>` + `custom_cover` 表 | 用户拖放或选图 |
| 目录封面 | `folder.custom_image` → `cache/folder-covers/` | 或用 `first_child_hash` 自动取首本漫画封面 |

`coverStamp = max(last_time_cover_set, last_time_metadata_set, custom_cover.added_at)`，作为 `cover://` URL 的 `v` 参数实现缓存自动失效。

**交付尺寸分档（2026-10-04，配合缩略图大小滑块）**

- **磁盘源图固定 512×768**：`extract_cover_at` 一次生成，卡片与详情都从它解码
  （详情本身就是 512×768，够整栏宽 + Retina；再大没有信息量）。
- **卡片交付档跟着卡片宽度走**：`covers::card_cover_width(卡片逻辑宽, 屏幕像素比)` 把
  「卡片宽 × 像素比」量化到 **192 / 256 / 320 / 384 / 512** 五档（取不小于所需像素的最小档，
  上限就是源图宽度）。滑块 16 档 → 最多 5 种封面档，缓存键 `(库根, comic id, 档位)` 因此有界。
- **内存缓存按字节 LRU**（预算 64 MB，`app.rs::COVER_CACHE_BUDGET`）：档位调大后单张更大、
  缓存条数自然变少；换档只让**屏幕上的卡片**重新解码（`cover-generation`），不重建模型、
  不丢滚动位置，旧图显示到新图到货。
- 因此**不需要**为滑块调磁盘缓存尺寸；需要的话（例如将来支持 >260px 卡片）应先提高源图宽度。

---

## 6. 阅读器独立状态库

阅读器打开**不属于任何已注册库**的文件（或用户完全不用书库功能）时，状态写入：
`~/Library/Application Support/KWComic/reader/reader-state.db`

```sql
CREATE TABLE reader_state (
    hash             TEXT PRIMARY KEY,   -- 2.4 定义的哈希
    path             TEXT NOT NULL,      -- 最近一次已知路径
    title            TEXT NOT NULL,      -- 最近一次已知文件名（最近列表显示用）
    page_count       INTEGER NOT NULL DEFAULT 0,
    current_page     INTEGER NOT NULL DEFAULT 1,
    read             INTEGER NOT NULL DEFAULT 0,
    bookmark1        INTEGER NOT NULL DEFAULT -1,
    bookmark2        INTEGER NOT NULL DEFAULT -1,
    bookmark3        INTEGER NOT NULL DEFAULT -1,
    view_mode        TEXT NOT NULL DEFAULT 'double',       -- 版式：single/double/continuous/tile
    reading_direction TEXT NOT NULL DEFAULT 'leftToRight',
    cover_single     INTEGER NOT NULL DEFAULT 1,
    offset           INTEGER NOT NULL DEFAULT 0,           -- 双页偏移
    image_filters    TEXT NOT NULL DEFAULT '',             -- `b-10c0g20` 形式（READ-19）
    rotation         INTEGER NOT NULL DEFAULT 0,           -- 整本旋转角度（READ-10）
    page_rotation    TEXT NOT NULL DEFAULT '{}',           -- 逐页旋转覆盖 JSON
    open_count       INTEGER NOT NULL DEFAULT 0,  -- 阅读账本：累计打开次数（每次打开 +1）
    reading_seconds  INTEGER NOT NULL DEFAULT 0,  -- 阅读账本：累计阅读秒数（按活动累加，闲置不计）
    page_sizes       TEXT NOT NULL DEFAULT '',    -- 逐页尺寸缓存 JSON `[[w,h],…]`（R11 第②步）
    wide_page_overrides TEXT NOT NULL DEFAULT '', -- 手动跨页标记 JSON（READ-05）
    book_overrides   TEXT NOT NULL DEFAULT '',    -- 「只对本书生效」固定项 JSON（READ-29 附）
    last_time_opened INTEGER
);

CREATE TABLE recent_file (
    hash       TEXT PRIMARY KEY,
    path       TEXT NOT NULL,
    title      TEXT NOT NULL,
    page_count INTEGER NOT NULL DEFAULT 0,
    opened_at  INTEGER NOT NULL,
    -- 注：旧结构里的 size_bytes / volume_id / has_been_opened / last_time_read 从未落地，
    -- 2026-10-10 起从本清单删掉（`reader_state` 的列以这一段为准）。
);
```

**查表顺序**：库记录（若文件位于已注册库内）→ 独立状态库（按哈希）→ 新建记录。

**逐书固定显示设置（2026-10-10，0.1.103）**：`book_overrides` 存 JSON
（`pinned` / `cropBorders` / `splitWidePages`）——「只对本书生效」打开时，重开本书不用全局偏好
覆盖版式（模式 / 方向 / 封面单页取本行的 `view_mode` / `reading_direction` / `cover_single`），
裁边与拆分宽页用这里的值；空串 = 全跟随 `settings.json`（见 `docs/06` READ-29 附）。

**阅读账本（2026-10-01，用户要求「记录每本漫画的总浏览时长、次数」）**：`open_count` 在每次
真正打开（含队列里翻到下一部）时 +1；`reading_seconds` 由阅读器界面层的心跳（15s）累加，
**只有「最近 15 分钟内有活动」（键鼠 / 翻页）的那段间隔**才算阅读（2026-10-02 由 5 分钟放宽：
慢读文字量大的页面常超过 5 分钟），离开或睡着不会把整夜算进去，
退出前（⌘W / 关闭按钮 / ⌘Q）把没落库的秒数同步写掉。书库侧由
`LibraryStore::sync_from_reader_state` 按 hash 取 `MAX` 合并（打开库时对账一次，阅读器每次
记账后也会发进度通知触发对账），统计面板的「阅读排行」消费这两个字段。

---

## 7. 设置项清单

### 7.1 阅读器应用设置（`reader/settings.json`）

| key | 默认 | 说明 |
|---|---|---|
| `language` | `system` | `system` / `zh-CN` / `en` |
| `theme.mode` | `system` | `system` / `light` / `dark` / `custom` |
| `theme.custom` | `""` | 自定义主题 JSON（`07` §6.2：`schema:1` + `basedOn` + `tokens`；空串 = 没有）。书库「设置 → 主题 → 自定义」编辑器写它，两个应用启动时按 `theme.mode = custom` 应用 |
| `background.color` | `#202020` | 阅读背景色 |
| `comicsDir` | `~/Pictures` | "我的漫画"默认目录 |
| `display.showPageTime` | `true` | 页码浮层显示当前时间 |
| `display.hideToolbarInFullscreen` | `true` | 全屏自动隐藏工具栏 |
| `display.hideCursorAfterMs` | `2000` | 静止后隐藏光标（0 = 不隐藏） |
| `display.fullscreenOnStart` | `false` | 启动时恢复上次的全屏状态（2026-09-29） |
| `scroll.smooth` | `true` | 连续滚动平滑动画 |
| `scroll.pageTurnOnScroll` | `true` | 滚到底自动翻页 |
| `scroll.singleStep` | `false` | 单步滚动翻页（触控板友好） |
| `mouseMode` | `clickZones` | `clickZones`（点左右半边翻页、中间 20% 切工具栏、双击切缩放） / `buttons`（左键只用于拖拽平移；Slint 不暴露鼠标侧键 X1/X2，见 `docs/12`） |
| `escapeAction` | `quit` | `quit` / `cancelMode` |
| `magnifier.enabled` | `false` | 放大镜默认开关（会话开始时的初始状态，2026-10-07） |
| `shortcuts` | `""`（全默认） | 快捷键覆盖（`docs/17` #6）：JSON 对象 `动作 id → 键名`，**只保存与默认值不同的项**；键名 = Slint `KeyEvent.text` 的可读写法（`f` / `[` / `1` / `Space` / `ArrowUp` / `Escape` …）。只覆盖**裸键**，⌘/⌥ 组合走 macOS 原生菜单（`docs/12` R8）。动作 id 与默认键位见 `crates/app/src/reader/shortcuts.rs` |
| `imageCropBorders` | `false` | 自动裁白边（`docs/06` READ-32）：缩放前逐页裁掉四边留白（纯白 / 纯黑边，每边最多 25%，只影响显示不改文件） |
| `magnifier.shape` | `rectangle` | `rectangle` / `circle`；界面第三档「圆环」= `circle` + `magnifier.ring` |
| `magnifier.ring` | `true` | 圆形放大镜外环（`circle` 时有效） |
| `magnifier.edgeEase` | `true` | 边缘缓动 |
| `magnifier.width` | `220` | 镜片宽度（逻辑像素，120–420；高度按 220:160 推导） |
| `magnifier.zoom` | `2.0` | 放大倍数（1.5–8，步进 0.5） |

> `magnifier.*` 是**启动时的初始规格**（2026-10-07，0.1.89）：设置面板「放大镜默认值」写这里，
> 会话内 `[` / `]`、`⌥[` / `⌥]` 的调整仍然只影响本次会话，不回写设置。
| `image.brightness` / `contrast` / `gamma` | `0` | 全局默认图像调整（-100..100） |
| `image.scaling` | `lanczos3` | `nearest` / `bilinear` / `lanczos3` |
| `image.enlargeToFit` | `true` | 小图允许放大到适配尺寸 |
| `image.vsync` | `true` | 影响合成与渲染策略 |
| `doublePage.showCoverSingle` | `true` | 双页模式封面单独成页（**全局偏好**：2026-09-29 起打开任何漫画都以上次保存值为准） |
| `doublePage.readingDirection` | `ltr` | `ltr` / `rtl`（**全局偏好**：同上） |
| `doublePage.offset` | `0` | 双页左右偏移（0 / 1 页） |
| `view.mode` | `double` | **全局默认阅读模式**（用户偏好，2026-09-23 确认；2026-09-29 起按全局偏好实现：打开任何漫画都以它为准，切换模式即落盘）；可选 `single` / `double` / `continuous` / `tile`（平铺总览，READ-29） |
| `continuous.mode` | `paged` | `paged` / `webtoon`（超长图连续滚动） |
| `continuous.pageGap` | `0` | 页间距（px） |
| `reader.singleInstance` | `true` | 单实例：关闭则每次新开阅读器实例（不抢「打开通道」、也不把路径转发给已在运行的实例；**下次启动生效**，见 `docs/06` R5） |
| `performance.decodeParallelism` | `auto` | `auto` = cores-1 |
| `performance.memoryBudgetMB` | `768` | 图像 LRU 预算 |
| `performance.prefetchPages` | `2` | 预取前后页数 |
| `updates.checkOnStart` | `true` | 启动检查更新：只查 GitHub Releases（`zkwlx/KWComic`）的最新 tag 并提示新版本，不下载、不安装；`networkEnabled` 关闭时一个请求都不发 |

### 7.2 书库应用设置（`library/settings.json`）

| key | 默认 | 说明 |
|---|---|---|
| `language` | `system` | 同阅读器 |
| `theme.mode` | `system` | 同阅读器 |
| `lastLibraryId` | `null` | 上次打开的库 |
| `scan.updateOnStartup` | `true` | 启动时更新库 |
| `scan.detectChanges` | `true` | 文件系统监听自动更新 |
| `scan.schedule` | `off` | `off` / `interval` / `daily` |
| `scan.intervalMinutes` | `60` | 30 / 60 / 120 / 240 / 480 / 720 / 1440 |
| `scan.dailyTime` | `"03:00"` | 每日更新时间 |
| `scan.useMtime` | `false` | 用修改时间判断变化（不推荐） |
| `scan.followSymlinks` | `false` | 是否跟随符号链接 |
| `scan.ignoredPatterns` | `[".*", "@eaDir", "#recycle", "Thumbs.db"]` | 忽略规则（glob） |
| `content.mixFoldersAndComics` | `true` | 网格中目录与漫画混合 |
| `content.comicsOnNewRow` | `false` | 漫画另起一行 |
| `content.showContinueReadingBanner` | `true` | 继续阅读横幅 |
| `content.showCurrentComicBanner` | `true` | 当前漫画横幅 |
| `view.mode` | `grid` | `grid` / `flow` / `classic` |
| `view.grid.itemSize` | `md` | sm / md / lg / xl |
| `view.background.enabled` | `false` | 用当前选中漫画的封面做背景（LIB-37，2026-10-08 起有消费方：信息面板「外观」） |
| `view.background.opacity` | `0.35` | 0.05–0.8（背景层不透明度） |
| `view.background.blur` | `24` | 0–40（映射成交付分辨率档，见 `docs/05` LIB-37） |
| `metadata.importComicInfoXml` | `true` | 入库时读取 ComicInfo.xml |
| `metadata.writebackMode` | `sidecar` | `sidecar` / `skip`（CBR/CB7） |
| `metadata.recentDays` | `7` | "最近"判定天数 |
| `comicvine.autoMatch` | `false` | 抓取时自动匹配首条结果 |
| `comicvine.throttleMs` | `1200` | 请求间隔（遵守官方限流） |
| `reader.path` | `null` | 阅读器可执行路径（null = 自动探测） |
| `reader.extraArgs` | `""` | 额外启动参数 |
| `thirdPartyReader.command` | `""` | 第三方阅读器命令模板（含 `{comic_file_path}` / `{page}`） |
| `libraryCardTargetWidth` | `150` | 网格缩略图目标宽度（110–260 逻辑像素；列数按它铺满一行） |
| `organize.presets` | `[]` | 用户保存的命名/路径模板预设 |
| `organize.lastFilenameFormat` | `"{series} {number:000}"` | 上次文件名模板 |
| `organize.lastPathFormat` | `"{series}/Vol.{volume}"` | 上次路径模板 |
| `server.enabled` | `false` | 局域网服务器（P2） |
| `server.port` | `8765` | 端口 |
| `server.bindAllInterfaces` | `true` | 0.0.0.0 或仅本机 |
| `updates.checkOnStart` | `true` | 启动检查更新（与阅读器同一条链路：GitHub Releases 最新 tag，只提示不下载；书库「设置」里可关） |

> Comic Vine API Key **不写在此文件**，存 Keychain（见 `02` 第 10 节）。

### 7.3 每库设置（`library_settings` 表，值为 JSON）

`folderCoverMode`（`first_child` / `custom` / `none`）、`sortDefault`、`sortDirection`、`columnsPerRow`、`lastViewedFolder`、`continueReadingLimit`、`thumbnailQuality`、`excludedFolders`（不扫描的子目录数组）。

**当前实现实际写入的键**（`comic-library-core` 的 `setting` 表；键名不做兼容保证）：
`sortKey` / `sortDirection`（侧栏排序，LIB-11）、`sidebarExpandedFolders`（目录树展开状态，
JSON 数组形式的目录 id，见 LIB-09；存库内而不是全局 settings.json —— 目录 id 只在本库里有效）、
`lastNavigationState`（导航历史快照：当前视图 + 前进/后退栈的 JSON，上限 64 KB，见 LIB-38 跨重启恢复；
2026-10-07 起由书库每秒看门狗 / 导航变化 / 关窗时写回，打开库时恢复目录、搜索、排序、选中与滚动位置）。

---

## 8. 迁移、备份与修复

### 8.1 版本与迁移

- `schema_migrations.version` 单调递增，`0001_init.sql` 为基线。
- 迁移在**单个事务**中执行，执行前自动备份（`kind = pre_migration`）。
- 打开库时 `version < 期望`：提示升级（显示迁移数量）→ 备份 → 迁移 → 记录。
- `version > 期望`（用户降级应用）：拒绝打开并提示升级应用（与 YACReader 行为一致）。
- 迁移脚本必须幂等（`IF NOT EXISTS` / `IF EXISTS` 保护）。

### 8.2 备份策略

| 触发 | 类型 | 保留份数 |
|---|---|---|
| 迁移前 | `pre_migration` | 最多 3 |
| 每日首次打开 | `auto` | 最近 5 |
| 用户手动 | `manual` | 最近 10 |

备份使用 SQLite Online Backup API（`rusqlite::backup`），期间不阻塞读写。备份文件写入 `.kwcomic/backups/`，文件名 `<ISO8601>.db`，并登记到 `backup_history`。

### 8.3 修复流程（维护菜单）

1. **快速检查**：`PRAGMA quick_check`（秒级）。
2. **深度检查**：`PRAGMA integrity_check`（耗时，需提示用户）。
3. **轻微问题**：`REINDEX` + `VACUUM` + 清理孤立 `comic_info` / `page_index`。
4. **损坏**：损坏文件移入 `.kwcomic/recovery/<时间戳>.db`，从最近备份恢复，再提示"更新库"补齐差异。
5. **数据重建**（最后手段）：保留用户状态（评分/进度/标签/列表/封面），重建索引类数据；重建前导出 `rebuilt-state.json` 供人工抢救。

### 8.4 "修复封面与缺失信息"（LIB-30 的一部分）

遍历 `comic` 记录，检查：文件是否存在、`num_pages` 是否可读、封面缩略图能否生成、关键元数据是否缺失。问题写入 `scan_error`，UI 中可查看、单条重试、批量重试、导出 CSV。

---

## 9. 与 YACReader 库的映射（历史资料，已无功能使用）

> **LIB-42（从 YACReader 库导入）2026-09-27 决定不做**（见 `08` 的 M8-4）；
> **LIB-31（`.ydb` 漫画信息包导入导出）2026-09-29 决定不做**，核心模块与 IPC/UI 已删除。
> 下表只作为历史资料保留：它描述 YACReader 的表结构与我们 schema 的对应关系，不再有代码消费。

导入时读取 YACReader 的 `library.ydb`（也是 SQLite），映射如下：

| YACReader | 本项目 | 说明 |
|---|---|---|
| `comic_info.hash` | `comic_info.hash` | 算法相同，可直接使用 |
| `comic_info.*` 元数据列 | 同名列（snake_case） | `genere` → `genre`；`type` 列忽略（2026-09-27 起不做漫画类型） |
| `comic_info.bookmark1..3` | `comic_info.bookmark1..3` | 直接复制 |
| `comic_info.brightness/contrast/gamma` | `image_filters`（JSON） | 三列合成 JSON |
| `comic_info.imageFiltersJson` | `image_filters` | 优先使用该列 |
| `folder.finished` / `completed` / `customImage` | 同名列 | `customImage` 需复制图片文件到我们的 cache |
| `label` / `comic_label` / `reading_list` / `comic_reading_list` | 同名表 | 直接复制，重建 ordering |
| `default_reading_list` / `comic_default_reading_list` | `default_list` / `comic_default_list` | 按 `kind` 映射 |
| `comic_info.comicVineID` | `comic_vine_id` | |
| `db_info.version` | — | 记入 `library_settings.imported_from` |

导入后必须执行一次"更新库"以补齐 `path`、`size_bytes`、`mtime`、`page_index`（YACReader 不存这些或格式不同）。
