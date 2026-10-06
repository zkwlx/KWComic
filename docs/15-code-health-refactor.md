# 15 代码健康度体检与重构清单

> **状态：执行中（2026-10-05 起按批次落地）。** 本文只列「哪里有结构性问题、建议怎么改、怎么验收」，
> 已完成的条目在原文下补「执行结果」小节；执行时按 §4 的批次逐项做，每批跑完门禁再进下一批；
> 每项改动都要遵守 `AGENTS.md` 的「定义 → 初始化 → 唯一写入方 → 消费方 → 验证」五角色链条和提交规范。
>
> 进度：R1 ✅（0.1.61）、R8 ✅（0.1.61）、R16 ✅（0.1.61）、R2 ✅（0.1.62，选「上收」）。
>
> 盘点日期：2026-10-01（Apple M4 Pro / macOS 15.8，release 构建）。复现命令见 §7。
> 范围：`crates/{core,archive,imaging,library,reader,app}` + `apps/{library,reader}` +
> `crates/app/ui/*.slint`（约 48k 行 Rust、8k 行 Slint）。
>
> **本文的性质**：一次**系统性体检**（按 `AGENTS.md` 的模块化 / 可读性 / 分层条款做全仓检索 +
> 定向阅读），不是逐行 code review；每条结论都给了可复现的证据命令。执行 agent 动手前请先用
> 同样的命令核对现状（代码可能已经变了）。

---

## 1. 结论摘要

| 编号 | 主题 | 类型 | 规模 | 风险 | 优先级 |
|---|---|---|---|---|---|
| R1 | core 里一批「建好但没接线」的抽象（fs 注入 / panic hook / 预热 / 缓存路径 / 错误 i18n key） | 死代码 / 半迁移 | 中 | 低 | P1 |
| R2 | 渲染管线有三份，只有 `app::reader::pages` 是活的 | 死代码 / 概念分叉 | 大 | 中 | P1 |
| R3 | `crates/app/src/common.rs` 杂物间（621 行 / 24 个公开符号 / 两个 LRU） | 模块化 | 中 | 低 | P1 |
| R4 | `crates/app/src/reader/app.rs` 4220 行 / 102 个方法 | 模块化 | 大 | 中 | P1 |
| R5 | 库应用 `Inner` 35 字段状态袋 + 子模块 `use super::*` 全开放 | 封装 / 耦合 | 大 | 中 | P2 |
| R6 | 枚举 ↔ Slint 下拉下标两处维护（含魔数 `2` / `3`） | 概念两处家 | 小 | 低 | P1 |
| R7 | 无界 `mpsc` 队列 4 处（渲染 / 封面 / 打开通道 / 文件监听） | 并发规范 | 小 | 低 | P1 |
| R8 | 派生数据原子写没统一（封面缓存 / ComicInfo 写回用裸 `fs::write`） | 数据安全 | 小 | 低 | P1 |
| R9 | 错误被抹平（`let _ =` 98 处 + `unwrap_or_default()` 典型 3 处） | 错误处理 | 中 | 低 | P2 |
| R10 | 时钟注入只做了一半（`SystemClock` 直呼 13 处） | 可测试性 | 中 | 低 | P2 |
| R11 | 46 个函数体 > 60 行（最长 370 行） | 可读性 | 中 | 低 | P2 |
| R12 | 三个巨型集成测试函数（672 / 430 / 377 行）+ 5 处 `thread::sleep` | 测试 | 中 | 低 | P2 |
| R13 | Slint 主题 token 没走干净（`#00000099` 遮罩散落 9 个文件、card / reader 硬编码色） | UI 规范 | 小 | 低 | P2 |
| R14 | `comic-suite-desktop` 的 lint 收紧靠人手（10 个模块没有 `#![deny(...)]`） | 门禁 | 小 | 低 | P2 |
| R15 | 文档漂移（`docs/10` 仍指向已退役的 `web/packages`；settings 注释指向已删除的 `crates/desktop`） | 文档 | 小 | 低 | P3 |
| R16 | 全量「零消费方符号」审计：完全零引用 12 个 / 仅测试引用 26 个 / 同文件内使用但对外 `pub` 141 个 | 死代码 / 公开面 | 中 | 低 | P1 |

**不要动**的清单见 §3（依赖方向、`unsafe`、`#[ignore]`、`println!` 等经核查是合规的）。

---

## 2. 任务明细

### R1 core 里「建好但没接线」的抽象

**现状（证据）**

```bash
rg -n "comic_core::fs|core::fs::" crates apps --glob '*.rs'          # 空 → Fs trait 无消费方
rg -n "install_panic_hook" crates apps --glob '*.rs'                 # 只有定义 + 它自己的测试
rg -n "prewarm_native_codecs" crates apps --glob '*.rs'              # 只有定义 + lib.rs 的 re-export
rg -n "reader_page_cache_dir|reader_page_cache_db_path" crates apps  # 只有定义 + 它自己的测试
rg -n "message_key" crates apps --glob '*.rs'                        # 只有定义
```

| 符号 | 位置 | 现状 | 建议 |
|---|---|---|---|
| `Fs` / `RealFs::write_atomic` | `crates/core/src/fs.rs` | 全仓 0 消费方；真实写文件的地方各自 `std::fs` | **接线**（推荐，配合 R8）：让封面缓存与 ComicInfo 写回走 `write_atomic`；`Fs` trait 保留作注入点，或按 §4「不做投机性抽象」删除 |
| `install_panic_hook` | `crates/core/src/panic.rs` | 两个 app 都没装 → panic 不进应用日志（§5.2「不静默失败」） | **接线**：在两个 app 的入口（`common::init_logging()` 之后）各调用一次；补一条「panic 写进日志」的测试 |
| `prewarm_native_codecs` | `crates/imaging/src/decode.rs:169` | 注释写「两个应用在启动时用后台线程调用它」，实际没人调用；首个 WebP 仍付约 0.9 s 初始化 | **接线**：启动时后台线程预热；用 `./scripts/perf.sh` 对比首屏耗时，确认预热没有挪到关键路径上 |
| `reader_page_cache_dir` / `reader_page_cache_db_path` | `crates/core/src/paths.rs:31,36` | 无消费方；`app::reader::app` 自己拼 `reader/rgba/pages`、`reader/rgba/page-cache.db`，**两处定义已经漂移** | **收敛到一处**：让 disk cache 用 `paths` 的助手（或删助手、改 `docs/03` 的路径口径）。注意：改路径 = 旧缓存失效，按 §2「不做数据兼容」直接删缓存目录重建 |
| `core::i18n::keys::ERR_*` + `ErrorCode::message_key()` | `crates/core/src/i18n.rs`、`error.rs:29` | key 表与映射都在，但没有调用方，UI 仍走中文 `tr!` | **二选一**：接到错误展示链路（`AppError` → key → 文案），或删掉 key 表并把 `docs/02` §4.4 的口径改成「错误文案直接用中文」 |

**验收**：每个符号要么有真实消费方 + 测试，要么被删除且文档同步；上面几条 `rg` 不再出现「只有定义」。

**执行结果（2026-10-05，0.1.61）**

- **接线**：`install_panic_hook` 在两个应用共用的 `common::init_logging()` 里安装（subscriber 之后）；
  `prewarm_native_codecs` 在两个应用入口各起一条后台线程（不占启动关键路径）；
  两个应用改用 `comic_core::paths::reader_page_cache_dir/_db_path`，助手同步改成实际口径
  `<cache_root>/reader/rgba/{pages,page-cache.db}`（旧 `reader/pages/` 缓存直接作废：**旧页缓存需要重建**）。
- **删除**：`core::logging`（两个应用各有 `common::init_logging`，模块内只有 `LogGuard`/`init` 自测，
  顺手去掉 core 的 `tracing-subscriber`/`tracing-appender` 依赖）；`core::i18n` 整个模块与
  `ErrorCode::message_key()`（UI 文案走 `crate::tr!`，`docs/02` §4.4 已改口径）；
  `core::paths::ipc_socket_path`（Tauri 期遗留，现行 socket 在 `core::open_channel`）；
  `core::settings::{with_fs, SettingsStoreWithFs, LoadOutcome::is_recovered}` 与 `Fs` trait
  （没有注入方；`core::fs` 只留 `write_atomic` 自由函数）。
- **验证**：`rg -n "install_panic_hook|prewarm_native_codecs|reader_page_cache_dir|message_key" crates apps`
  不再出现「只有定义 + 自测」；`cargo test --workspace` 全绿。

### R2 渲染管线有三份，只有一份是活的

**现状（证据）**

```bash
rg -n "render_page|render_spread|render_tile|plan_page_delivery|decoded_page_cached" crates apps --glob '*.rs'
#  → 除 crates/reader/src/render.rs 自身与 lib.rs 的 re-export 外，没有任何调用点
rg -n "plan_delivery|DeliveryMode|RenderOutcome" crates apps --glob '*.rs'   # 只有 lib.rs 的 re-export
rg -n "ByteLru|CacheStats" crates apps --glob '*.rs'                         # 只有 lib.rs 的 re-export
```

| 位置 | 规模 | 现状 |
|---|---|---|
| `crates/reader/src/render.rs` | 807 行 | 完整渲染管线（解码 / 瓦片 / 交付计划 / 两级缓存）+ 自带测试，**全仓无消费方** |
| `crates/imaging/src/pipeline.rs` | — | `render` / `plan_delivery` / `DeliveryMode` / `RenderOutcome` 只有 criterion 基准在用 |
| `crates/imaging/src/cache.rs` | — | `ByteLru` / `CacheStats` 全仓无消费方 |
| `crates/app/src/reader/pages.rs` | 944 行 | **实际在跑**的管线（解码 → 旋转 → 合成 → 滤镜 → 缩放 + 内存 / 磁盘缓存 + 像素预算） |

**问题**：同一概念（一页怎么变成交付像素）三处实现，缓存键、预算、降级策略各写一遍；`docs/04`
§5–§7 描述的交付语义与真正跑的那份不一致，改一处很容易让另两处失真（§4「一个概念一个家」「删干净」）。

**建议方向（二选一，需要一次决策）**

1. **下沉**：把 app 侧的真实需求（像素预算、磁盘交付缓存、预取 / 过期丢弃）下沉进
   `comic-reader-core::render`，app 只保留「提交 job + 把结果写进 Slint 模型」；
   删掉 `imaging::pipeline` / `imaging::cache` 或把它们接入。
2. **上收**：承认 app 的 `pages.rs` 是唯一实现，删掉 `reader::render` 与
   `imaging::{pipeline,cache}`，同步 `docs/04` §5.2 / §7 与 `docs/11` 的相关段落，
   并把 bench 改成直接测 `resize_to` / `decode`。

**验收**：全仓只有**一条**渲染路径；`cargo bench -p comic-imaging --bench render` 仍能测到 4K 页的
解码 / 缩放数字；`crates/app/tests/reader_flow.rs` 与截图回归全绿；`docs/04` 与代码一致。

**风险**：本轮最大的一项（涉及阅读器核心路径），务必先补 / 保留 `reader_flow` 集成测试再动。

**执行结果（2026-10-05，0.1.62，选「上收」）**

- 删除 `crates/reader/src/render.rs`（807 行：解码缓存 / 瓦片 / 双页 / 交付计划 + 自测）——
  逐符号 `rg` 确认除 `lib.rs` 的 re-export 外零消费方；其中唯一活着的是 `decode_page_bytes`
  （解码 + EXIF 定向），移到新的 `crates/reader/src/decode.rs`（附 2 条单测），
  `crates/app/src/reader/pages/pipeline.rs` 继续用它。
- 删除 `crates/imaging/src/{pipeline,cache}.rs`：`pipeline::render/plan_delivery/DeliveryMode/RenderOutcome`
  只有 criterion bench 一个消费方；`ByteLru/CacheStats` 连 bench 都没有（app 有自己的
  `common::ByteLruCache` 与 `disk_cache`）。`imaging` 现在只提供**零件**
  （decode / filters / resize / compose / encode）。
- `crates/imaging/benches/render.rs` 改成直接组合 `decode → fit_size → resize_to → encode_image`
  测同一批场景（基准名 `render_4000x6000_to_1600x2400` 等保持不变，便于和历史
  `bench-results/` 对比；`passthrough_*` 换成 `probe_dimensions_4000x6000`）。
- 文档同步：`docs/04` §6/§7.4/§8.2（交付语义 + 缓存路径 + 基准命令）、`docs/06`（双页说明）、
  `docs/08`（M2-7 行）、`docs/12` R3 改指向应用层切片交付。
- **验证**：`cargo check --workspace --all-targets`（含 bench）、`fmt`、`clippy -D warnings`、
  `test --workspace`、`check-i18n.sh` 全绿；应用侧渲染路径未改（本来就只走
  `app/src/reader/pages`），`reader_flow` 与截图基线保持通过。

### R3 `crates/app/src/common.rs` 是杂物间

**现状**：621 行、24 个公开符号（`rg -n "^pub (fn|const|enum|struct|mod)" crates/app/src/common.rs`），
内容包括：日志初始化、Skia 后端选择、主题判定、`data_root`、**两个 LRU 实现**、字节 / 日期格式化、
`now_unix`、Finder 显示、找阅读器二进制、拉起阅读器、铺满工作区、扩展名、PDF 判断、外部打开。
`crates/app/src/lib.rs:6` 的注释也自认「common 放两边共用的小工具」——`AGENTS.md` §4 明确禁止
`utils.rs` / `helpers.rs` / `common.rs` 这类杂物间。

**建议拆分**（一个文件一个主题，公开面保持最小）：

| 新文件 | 迁入内容 |
|---|---|
| `logging.rs` | `init_logging`、日志级别 / 路径、`CS_LOG` / `CS_LOG_DIR` |
| `backend.rs` | `select_backend`、`resolve_dark_mode` |
| `paths.rs` | `data_root`、`find_reader_binary` 的路径推导 |
| `format.rs` | `format_bytes` / `format_added` / `format_date` / `format_day`、`strip_extension` |
| `cache.rs` | `LruCache`、`ByteLruCache`（顺带评估与 R2 里的 `imaging::cache`、`reader/disk_cache` 的关系） |
| `shell.rs` | `reveal_in_finder`、`open_in_reader`、`open_externally`、`is_pdf` |
| `window.rs` | `apply_work_area`、`now_unix`（或归 `clock`） |
| `version.rs` | `compare_version`、`VersionStatus`、`print_version_if_requested` |

**验收**：`common.rs` 消失或只剩模块声明；`cargo clippy --workspace --all-targets -- -D warnings`
全绿；截图回归与 `library_flow` / `reader_flow` 全绿。

### R4 `crates/app/src/reader/app.rs` 4220 行 / 102 个方法

**现状（证据）**

```bash
wc -l crates/app/src/reader/app.rs                     # 4220（AGENTS §4 的分界是 600）
rg -c '^    (pub )?fn ' crates/app/src/reader/app.rs   # 102
rg -n "^fn |^pub fn |^struct |^const " crates/app/src/reader/app.rs | head -40
```

文件里同时住着：CLI 参数解析、窗口 / 全屏恢复、打开流程（`open_path` 235 行）、缩略图、平铺排版接线、
放大镜、导出、书签 / 问题面板、自动滚动、渲染回投（`apply_render` 121 行）……
**对照样板**：`crates/app/src/library/app.rs` 613 行，已按职责拆成 `crates/app/src/library/app/`
下 24 个子模块（合计 6941 行），阅读器可以照搬这套结构。

**建议拆分顺序**（每步都能单独编译、单独提交）：

1. `reader/cli.rs`：`parse_arguments` / `cli_path`；
2. `reader/open.rs`：`open_path` / `open_pdf_fallback` / `open_external_path` 与打开相关里程碑；
3. `reader/render_ui.rs`：`render_current` / `submit_unit` / `apply_render` / `apply_page_image` / 连续模式；
4. `reader/tile_ui.rs`：`push_tile_screen` / `request_tile_page*` / `update_tile_item`；
5. `reader/thumbs.rs`：缩略图推送与失效；
6. `reader/magnifier.rs`：放大镜（规格 + 专属渲染 + 回投判定）；
7. `reader/export_ui.rs`、`reader/bookmarks_ui.rs`、`reader/autoscroll.rs`。

**约束**：拆分只搬运、不改行为；`Inner` 的字段如果跨模块共用，先在 `app.rs` 里用最小可见性
（`pub(super)`），**不要**用 `use super::*`（见 R5）。

**验收**：每个子模块 < 600 行、函数 < 60 行；`reader_flow` + 截图回归（`reader-*.png`）全绿；
不新增文件头 `#![allow(...)]`。

### R5 库应用 `Inner` 是 35 字段状态袋

**现状（证据）**

```bash
sed -n '/^struct Inner {/,/^}/p' crates/app/src/library/app.rs | grep -c ":"   # 35
rg -c "Mutex<" crates/app/src/library/app.rs                                   # 28
rg -n "use super::\*" crates/app/src/library/app/*.rs | wc -l                  # 24（全部子模块）
```

24 个子模块全部以 `#[allow(unused_imports)] use super::*;` 开头（`app.rs:529` 起还有一批
`#[allow(unused_imports)] use refresh::*;`）——**物理上分文件、逻辑上没有封装**：任何子模块都能读写
任何字段，模块间的依赖关系不可见（§3「不藏控制流」、§4「公开面最小」）。

**建议方向**：把 `Inner` 按状态域拆成若干小结构体，子模块显式 `use` 自己需要的那几个：

| 小结构体 | 字段（示例） |
|---|---|
| `QueryState`（已有） | keyword / sort / filter / view_key |
| `ScanState` | scanning / scan_cancel / scan_progress |
| `CoverState` | covers / pending_covers / 封面缓存统计 |
| `SelectionState` | selected / selected_ids / anchor / multi_select |
| `WriteState` | organize / numbers / duplicates / maintenance 的在途任务与取消标记 |

**验收**：`use super::*` 数量降为 0；每个子模块的 `use` 列表能说明它依赖什么；
`library_flow` + 截图回归全绿。

### R6 枚举 ↔ Slint 下拉下标两处维护

**现状（证据）**

```bash
rg -n "SORT_KEYS" crates/app/src                    # app.rs:35（注释写「与 types.slint 一一对应」）
rg -n "sort-options" crates/app/ui/types.slint       # 209
rg -n "get_mode_index\(\) != [0-9]" crates/app/src/reader/app.rs
```

- 排序：Rust 的 `SORT_KEYS: [SortKey; 12]` 与 `types.slint` 的 `Consts.sort-options` 只靠注释约定；
- 阅读器：`mode_index` / `direction_index` 是手写映射，且已经出现
  `ui.get_mode_index() != 2`（reader/app.rs:2146）、`!= 3`（2308）这类**魔数下标**。

**建议**：列表与映射只留一份（推荐放 Rust，Slint 侧通过属性注入或生成的常量读取），并加一条
「顺序一致性」单测（例如断言 `SORT_KEYS[i]` 与 Slint 模型第 i 项的语义相同）；魔数换成
`mode_index(ViewMode::Tile)` 这样的具名比较。

**部分执行（2026-10-06，0.1.80）**：阅读器里的 `get_mode_index() != 2 / != 3` 魔数已换成
`mode_index(ViewMode::Continuous / Tile)` 具名比较（`reader/app/{window,auto_scroll}.rs`）；
排序下拉的「Rust `SORT_KEYS` ↔ Slint `Consts.sort-options` 两处维护」仍待补（需要一条顺序一致性单测
或改成属性注入）。

### R7 无界队列 4 处

**现状（证据）**

```bash
rg -n "mpsc::channel|sync_channel" crates --glob '*.rs'
```

| 位置 | 用途 | 现状 |
|---|---|---|
| `crates/app/src/reader/pages.rs:430` | 渲染任务 | 无界（`mpsc::channel`） |
| `crates/app/src/library/covers.rs:48` | 封面请求 | 无界 |
| `crates/app/src/reader/mod.rs:109` | 打开通道事件 | 无界 |
| `crates/app/src/library/app/watch.rs:64` | 文件监听通知 | 无界 |
| `crates/app/src/reader/disk_cache.rs:110` | 磁盘写队列 | **有界**（`sync_channel(cap)`）✓ 可作模板 |

`AGENTS.md` §5.3 把无界队列直接视为 bug。建议：渲染 / 封面用有界 + `try_send`（满了丢弃并写
debug 日志，语义与现有「预取过期丢弃」一致）；文件监听通知做去重合并；打开通道是低频事件，
只加注释说明为什么无界安全即可。

**验收**：每条队列都有上限与「满了怎么办」的明确语义；快速翻页 + 大库首扫的探针数据不回退
（`./scripts/perf.sh`，口径见 `docs/12` 的 GAP-P3-3 段）。

### R8 派生数据原子写没统一

**现状（证据）**

```bash
rg -n "std::fs::write" crates/library/src crates/app/src crates/reader/src | grep -v test
```

- 合规样板：`reader/disk_cache.rs:293-296`（tmp + `rename`）、`reader/export.rs:251`；
- **不合规**：封面缓存 `crates/library/src/cover.rs:60`（直接 `std::fs::write`）、
  ComicInfo 写回 `crates/library/src/metadata_writeback.rs:80,130`。

§5.1 要求「写缓存 / 派生数据先写临时文件再原子改名」。崩溃在中间会留下截断的封面文件，
而 `retry_missing_cover` 只看文件是否存在，不会重生成——用户会一直看到占位图。

**建议**：复用 `core::fs::RealFs::write_atomic`（同时解决 R1 里 `Fs` 没接线的问题）；
封面路径的原子改名注意分桶目录要先 `create_dir_all`（助手已处理）。

**执行结果（2026-10-05，0.1.61）**

- `crates/library/src/cover.rs` 的两处封面写入（提取 / 自定义封面）改走 `comic_core::fs::write_atomic`
  （助手自己建父目录 + 写 `.cs-tmp` 再 rename），不再裸 `std::fs::write`。
- `crates/library/src/metadata_writeback.rs` 的 sidecar 写回与「导出到目录」两处同样改走 `write_atomic`。
- `extract_cover`（「兼容旧调用」薄壳，唯一消费方是 bench）删除；bench 直接调 `extract_cover_at`。

### R9 错误被抹平

**现状（证据）**

```bash
rg -c "let _ = " crates apps --glob '*.rs' | awk -F: '{s+=$2} END {print s}'   # 98
rg -n "unwrap_or_default\(\)" crates/app/src/library/app/*.rs | head
```

典型（按影响排序）：

- `crates/app/src/library/app/sidebar_tree.rs:212`：`store.list_folders().unwrap_or_default()`
  → 目录读失败表现为「空目录树」，用户无从判断；
- `crates/app/src/library/app/organize.rs:92`：读未完成整理记录失败 → 当作没有未完成项；
- `crates/app/src/reader/app.rs`（打开流程）：`page_sizes(...).unwrap_or_default()` → 平铺按 1.4 兜底，
  用户只看到「排得不对」；
- 98 处 `let _ =` 大多是 `slint::invoke_from_event_loop`（事件循环已退出属正常），但按 §5.2 至少
  在失败时留一条 `tracing::debug!`。

**建议**：给「静默兜底」的位置补 `tracing::warn!` / `debug!` + 用户可感知的降级提示（toast 或状态条），
并把 `let _ =` 收敛成显式的 `if let Err(error) = ... { tracing::debug!(...) }`。

### R10 时钟注入只做了一半

**现状（证据）**

```bash
rg -n "SystemClock" crates --glob '*.rs'
```

`core::clock::Clock` trait 存在，阅读器也有 `open_at(..., now)` 这样的显式时间入口，但深处仍是直接
调用 `SystemClock.now_unix()`：`library/src/store.rs:76`、`ingest.rs:117`、`query.rs:237,333`、
`state.rs:95`、`favorites.rs:69`、`reader/src/session.rs`（6 处），共 13 处。库侧几乎无法注入时间。

**建议**：库侧入口（`LibraryStore` / `scan_library` / `query`）接受 `&dyn Clock` 或 `Clock` 值，
默认 `SystemClock`；`reader::SessionManager` 把剩余 6 处换成已有的 `open_at` / 内部时钟字段。

### R11 函数体 > 60 行（46 个）

**现状（证据）**：复现脚本见 §7（按大括号配平统计函数体长度）。

最长的一批（非测试）：`wire` 370 / 340 行（`crates/app/src/library/app/wire.rs:50`、
`crates/app/src/reader/app.rs:869`）、`open_path` 235、`reader::run` 172、`scan_async_inner` 160、
`build_sidebar_rows` 137、`save_metadata` 125、`apply_render` 121、`folder_key_nav` 92、`open_stats` 90。

**建议**：`wire` 按「工具条 / 列表 / 对话框 / 快捷键」分组拆；`open_path` 按「解析 → 打开会话 →
计算版面 → 写 UI」四段拆；其余按职责拆。拆分保持行为不变，每拆一个跑一次对应集成测试。

### R12 巨型集成测试 + `sleep`

**现状（证据）**

```bash
wc -l crates/app/tests/*.rs                    # reader_flow 757 / library_flow 536 / screenshots 587
rg -n "thread::sleep" crates/app/tests crates/app/src/reader/disk_cache/tests.rs
```

- 三个测试函数体 672 / 430 / 377 行（`reader_flow_smoke`、`library_flow_smoke`、
  `screenshots_match_baseline`）；
- `thread::sleep` 5 处：`reader_flow.rs:374/553/725`（300 / 150 / 50 ms）、`disk_cache/tests.rs:42/108`。

**约束**：测试后端每个进程只能初始化一次 Slint platform，所以**不能**简单拆成同文件多个
`#[test]`；可行做法是把场景拆成多个测试**文件**（各自独立进程），或先确认
`i-slint-backend-testing` 是否允许同进程重复创建窗口。`sleep` 换成 `screenshots.rs` 里已有的
`wait_until(deadline, condition)` 轮询范式。

### R13 Slint 主题 token 没走干净

**现状（证据）**

```bash
rg -l "#00000099" crates/app/ui/*.slint | wc -l                                  # 9 个文件
rg -c "#[0-9a-fA-F]{3,8}" crates/app/ui/card.slint crates/app/ui/reader.slint     # 13 / 16
```

**建议**：在 `theme.slint` 增加 `scrim`（`#00000099`）、`on-media`（`#ffffff`）、`favorite`
（`#ff7a8a`）、`badge-bg` 等 token，替换 `card.slint` / `reader.slint` / 各 dialog 的硬编码色。
改完必须重生成受影响的截图基线（`UPDATE_SCREENSHOTS=1`）并肉眼确认。

### R14 `comic-suite-desktop` 的 lint 收紧靠人手

**现状（证据）**

```bash
sed -n 1,12p crates/app/src/lib.rs      # 头部 #![allow(clippy::unwrap_used, expect_used, panic)]
for f in $(find crates/app/src -name '*.rs'); do grep -q '#!\[deny(clippy::unwrap_used' "$f" || echo "$f"; done
# → 10 个模块没有重新收紧：reader/mod.rs、reader/probe.rs、library/mod.rs、library/probe.rs、
#   common/perf.rs、common/finder_open.rs、i18n.rs、i18n/en.rs、reader/disk_cache/tests.rs、settings/tests.rs
```

`[workspace.lints.clippy]` 本身是 deny，但 app crate 为了 Slint 生成的代码在 crate 根放开了；
现在靠「每个文件头自己 `#![deny(...)]`」重建约束，新加文件忘了写就不会被拦。

**建议（二选一）**：把 `slint::include_modules!()` 移到一个独立的小模块 / 子 crate 并只在那里 allow
（推荐，一劳永逸）；或加一条 CI 检查（`scripts/check-lints.sh`）断言 app crate 下每个非测试 `.rs`
都有 `#![deny(clippy::unwrap_used...)]` 头。

### R15 文档漂移

**现状（证据）**

```bash
rg -n "web/packages|crates/desktop" docs crates/app/src --glob '*.md' --glob '*.rs'
```

- `docs/10-agent-workflow.md:111` 仍要求「数据获取统一走 `web/packages/ipc/client.ts`」——该资产已在
  `docs/14` 退役；
- `crates/app/src/settings/mod.rs:4-5` 的注释仍指向已删除的 `crates/desktop/src/state.rs`；
- `crates/imaging/src/decode.rs:169` 的注释声称两个应用启动时会调用 `prewarm_native_codecs`
  （实际没有，见 R1）。

**建议**：改指向当前结构（`crates/app/src/...`），并在 `docs/10` 增补一句「文档里出现 `web/`、
`src-tauri/`、`crates/desktop` 都属于历史遗留，以 `docs/README.md` 的现状段为准」。

**执行结果（2026-10-06，0.1.79 文档批）**
- `docs/10` 的 TypeScript/React 段加「历史段」抬头 + 唯一入口改成 Slint 口径（组件只读属性、行为走回调）；
- `crates/app/src/settings/mod.rs` 的模块注释不再指向已删除的 `crates/desktop/src/state.rs`，
  「暂未消费的键」改为真实情况（只剩 `shortcuts` / `imageVsync`）；
- `docs/07` 的组件清单与引言改指向 `crates/app/ui/*.slint`（保留「优先复用共享组件」的原意）。

---

### R16 全量「零消费方符号」审计（2026-10-05）

**现状（证据）**：对 1255 个 `pub` 声明做「token 引用」扫描，引用按
生产 / 集成测试 / bench / `pub use` re-export / 同文件 分类（脚本见 §7 末），结果：

| 类别 | 数量 | 处理 |
|---|---|---|
| 完全零引用（含只 re-export 无消费方） | 12 | 删除 11 / 接线 1 |
| 只有测试或 bench 引用 | 26 | 删除 2 / 收可见性 1 / 接线 2 / 保留 21（测试夹具或文档在册待接线） |
| 同文件内使用但对外 re-export | 23 | 保留（re-export 是 crate 公共面，多为跨 crate 测试在用） |
| 同文件内使用、无 re-export（`pub`） | 141 | 登记 R16b：收紧为私有/`pub(crate)`，纯机械、编译器验证 |

- **删除（完全零引用）**：`library::{search_count, bump_cover_attempts, comic_file_and_hash}`、
  `reader::{problems::error_page, test_fixtures::write_raw}`、`core::{i18n, logging}`、
  `core::paths::ipc_socket_path`、`core::settings::{with_fs, SettingsStoreWithFs}`、
  `app::reader::toolbar::ToolbarVisibility::on_activity`（空操作函数）、`library::cover::extract_cover`
  （只剩 bench 一个消费方的兼容薄壳，bench 改调 `extract_cover_at`）。
- **接线**：`library::maintenance::maybe_auto_backup`——docs/03 §8.2 与 docs/05 LIB-30
  写明「打开库时每日首次自动备份」，但全仓没有调用方；现在挂在 `library/app/lifecycle.rs` 的
  `open_library_at`（独立线程、失败只记日志，不拖慢打开）。
- **收可见性**：`reader::SessionManager::open_at` 是「显式时间戳，便于测试」的入口，改成 `#[cfg(test)]`。
- **随 R2 删除**：`reader::problems::{note_problem_by_key, is_page_skipped}`（旧渲染管线的按 key 入口）、
  `reader::SessionManager::session_by_key`（同一套按会话键取会话的入口）、
  `imaging::encode::OutputFormat::content_type`（旧交付结构的 MIME 字段）。
- **复扫补删**：`library::taxonomy::labels_of_comic`（与 `taxonomy_of_comic` 首半段重复，
  只剩测试在调；测试改断言 `taxonomy_of_comic().label_ids`）。
- **保留（文档在册的待接线，不是意外死代码）**：
  ~~`library::comicvine::*`~~（**已接线：2026-10-05，0.1.63 三步向导，见 `docs/05` LIB-24 的
  「Slint 版已接线」段；R16 的「零引用」到此清零**）、
  `library::maintenance::restore_library`（docs/12「损坏库启动向导未做」🟡）、
  `archive::rar::first_part`（docs/08 M1 遗留：多卷命名推导还没接进打开流程）、
  `library::organize::RenameRow::with_manual_target`（docs/05 LIB-26「逐行手改目标名」，
  Slint 版对话框还没有可编辑单元格）、
  `reader::{SessionManager::clear_recent, ReaderStateStore::clear_recent}`（docs/06 READ-02
  「清除最近记录」）、`ReaderStateStore::reading_totals`（跨 crate 集成测试断言账本契约）。
- **保留（测试夹具）**：`core::clock::FixedClock`、`reader::test_fixtures`、
  `archive::zip::test_support`、`imaging::decode::tests::png_bytes`。

**验收**：复跑 §7 的扫描，不再出现「完全零引用且不在上面保留清单里」的符号。
`cover_ops` / `metadata_ops` 这类「模块名零引用但 `impl LibraryStore` 方法有消费方」是扫描器的
已知误报，以逐符号 `rg` 为准。

**收口（2026-10-05，三次提交后复扫；同日 0.1.63 接线 Comic Vine 后「完全零引用」清零）**：
复扫时 1175 个 `pub` 声明里完全零引用只剩 `comicvine::{list_issues, fetch_cover}`，
它们随三步向导接线获得了真实消费方；仅测试引用的 9 个符号
（`comicvine` 3 个、`rar::first_part`、`organize::with_manual_target`、`state::merge_remote_progress`、
`taxonomy` 测试夹具、`clock::FixedClock::advance`、`state_store::reading_totals`）都在上面的
「保留」清单里，`SessionManager::open_at` 已加 `#[cfg(test)]`。

## 3. 经核查合规、**不建议动**的部分

| 项 | 证据 | 结论 |
|---|---|---|
| 依赖方向 | 逐个 crate 查 `Cargo.toml`：core ← archive / imaging ← library / reader ← app ← apps | ✅ 无反向 / 循环依赖，符合 §6 |
| `unsafe` | `rg -n "\bunsafe\b" crates apps --glob '*.rs'` 只命中 `common/finder_open.rs`（带 SAFETY 注释 + 单文件 allow） | ✅ 唯一且已说明理由 |
| `#[ignore]` | 只有 `crates/library/src/stats.rs:489`（20k 性能样本，注明 `--ignored` 跑法） | ✅ 不是「掩盖失败用例」 |
| `println!` | 5 处：`--version` 输出、日志初始化失败兜底、PERF 探针、`stats.rs` 性能样本（测试内）、PDF spike | ✅ 都是「进程 stdout 协议 / 兜底」，不是调试残留 |
| 长列表虚拟化 / UI 线程不做重活 / 像素路径交付 | `ListView` + `PageService` / `CoverService` 工作线程 + `SharedPixelBuffer` | ✅ §8 / §9 的主干守住 |

---

## 4. 批次建议（每批一个可独立回滚的提交）

| 批次 | 内容 | 说明 |
|---|---|---|
| B1 | R1（接线或删除）+ R8（原子写）+ R6（下标单一来源） | 都是「小改动 + 明确验收」，先做能立刻消除死代码与静默错位 |
| B2 | R7（有界队列）+ R9（错误可观测）+ R10（时钟注入） | 并发与错误处理；做完跑一次 `./scripts/perf.sh` 对比 |
| B3 | R3（拆 `common.rs`）+ R14（lint 收紧） | 纯搬运 + 门禁增强，改动面大但风险低 |
| B4 | R4 + R5（拆分 `reader/app.rs`、收敛 `Inner`）+ R13（theme token） | 结构大手术，逐个子模块提交，每步跑截图回归 |
| B5 | R2（渲染管线合并） | 本轮最大的一项，建议**单独一个工作分支**，先补测试再动 |
| 随时 | R11（超长函数）、R12（测试拆分）、R15（文档） | 可以顺手做，不阻塞 |

**每批的门禁**（`AGENTS.md` §5.7 / §7）：`cargo fmt --all -- --check`、
`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、
`./scripts/check-i18n.sh`；涉及 UI 的要跑截图回归（必要时 `UPDATE_SCREENSHOTS=1` 并肉眼确认
`crates/app/tests/screenshots/*.png`）；涉及性能的加跑 `./scripts/perf.sh`。

**提交规范**：`<type>(<scope>): <subject>` + 正文 + `Refs:`；`CHANGELOG.md` 记一条
（纯文档改动可省「根因」）；**push / 开 PR 前必须人工确认**（`AGENTS.md` §1）。

---

## 5. 执行时的硬约束（复述关键几条）

- **不做数据兼容**（§2）：`settings.json`、库内 `.comiclibrarian/`、阅读状态库、缓存格式都可以直接改；
  改了就在提交信息与回复里写「旧数据需要重建」。绝不删用户漫画文件。
- **先证据后结论**：动手前用 §7 的命令核实现状；「定义 → 初始化 → 唯一写入方 → 消费方 → 验证」
  五角色缺一项就写清理由。
- **最小改动**：不要顺手重构无关代码；一次提交只做一件事。
- **不要绕过门禁**：不放宽 / 跳过任何检查，不改基线文件来「过测试」。
- **截图基线是**本地**回归资产**（不进 git，见 `docs/12` GAP-P3-2）：需要更新时用
  `UPDATE_SCREENSHOTS=1` 重生成并肉眼确认新图；提交前确认 `crates/app/tests/screenshots/`
  没有出现在 `git status`（已被 `.gitignore` 忽略）。
- **不做只写不读**：新加的状态字段 / 函数必须有真实消费方，否则不要提交。

---

## 6. 给执行 agent 的开工顺序建议

1. 先读 `AGENTS.md` + `docs/README.md`（现状段）+ 本文 §3（别把合规的东西也改了）；
2. 从 B1 开始：R1 / R8 / R6 三项都能在一两个小时内闭环，且互不冲突；
3. 每完成一项：跑门禁 → 更新 `CHANGELOG.md` → 更新对应 `docs/`（`03` 路径、`04` 渲染、`07` token、
   `10` 工作流都可能要同步）→ 提交；
4. B5（R2 渲染管线）动手前先写一份「现状 → 目标」的半页说明放进 `docs/12`，避免又留下半迁移状态。

---

## 7. 复现命令（体检用到的原始命令）

```bash
# 规模
find crates apps -name '*.rs' | xargs wc -l | sort -rn | head -30
find crates/app/ui -name '*.slint' | xargs wc -l | sort -rn | head -20

# 函数体 > 60 行（按大括号配平统计）
python3 - <<'PY'
import re, pathlib
def scan(path):
    lines = path.read_text(encoding='utf-8', errors='replace').split('\n')
    out, pending = [], None
    for i, line in enumerate(lines, 1):
        if pending is None:
            m = re.match(r'^(pub(\([^)]*\))?\s+)?fn\s+(\w+)', line.strip())
            if m and 'fn ' in line[:20]:
                pending = [m.group(3), i, line.count('{') - line.count('}')]
                if pending[2] <= 0:
                    pending = None
                continue
        if pending is not None:
            pending[2] += line.count('{') - line.count('}')
            if pending[2] <= 0:
                if i - pending[1] + 1 > 60:
                    out.append((i - pending[1] + 1, f"{path}:{pending[1]}", pending[0]))
                pending = None
    return out
for path in pathlib.Path('crates').rglob('*.rs'):
    for row in scan(path):
        print(row)
PY

# 死代码 / 未接线
rg -n "comic_core::fs|core::fs::" crates apps --glob '*.rs'
rg -n "install_panic_hook|prewarm_native_codecs|reader_page_cache_dir|message_key" crates apps --glob '*.rs'
rg -n "render_page|render_spread|render_tile|plan_page_delivery|decoded_page_cached" crates apps --glob '*.rs'
rg -n "plan_delivery|DeliveryMode|RenderOutcome|ByteLru|CacheStats" crates apps --glob '*.rs'

# 并发 / 错误 / 时间
rg -n "mpsc::channel|sync_channel" crates --glob '*.rs'
rg -c "let _ = " crates apps --glob '*.rs'
rg -n "unwrap_or_default\(\)" crates/app/src/library/app
rg -n "SystemClock" crates --glob '*.rs'

# UI / 门禁
rg -n "#[0-9a-fA-F]{6}" crates/app/ui/*.slint
for f in $(find crates/app/src -name '*.rs'); do grep -q '#!\[deny(clippy::unwrap_used' "$f" || echo "$f"; done

# 文档漂移
rg -n "web/packages|crates/desktop|src-tauri" docs crates/app/src --glob '*.md' --glob '*.rs'
```

**零消费方符号扫描（R16 用的脚本）**：对 `git ls-files` 里的 `crates/**` + `apps/**` 收集
`pub fn/struct/enum/trait/const/static/type/mod` 声明，再按 token 统计每个名字在
「其它文件的生产代码 / 本文件生产代码 / 集成测试与 bench / `pub use`」里的出现次数，
输出「完全零引用」「只被测试引用」两类（临时脚本，不随仓库提交；`docs/15` 的 R16 就是它的输出）。
模块级 `pub mod` 需要人工复核：`cover_ops` / `metadata_ops` 这类 `impl` 方法模块会误报成零引用，
要按方法名再 `rg` 一遍。
