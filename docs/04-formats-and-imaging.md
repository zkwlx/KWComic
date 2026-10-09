# 04 格式支持与图像管线



> **状态标注（2026-09-29）**：本文含 Tauri/React 时代的实现描述（IPC、`comic://` 协议、WebView、pnpm/vitest、Tauri 打包）。
> 这些**实现已整体退役**（见 [`docs/14`](./14-tauri-retirement.md)）；当前架构是 **Slint + Rust 单进程**，
> 依赖 `crates/*` 与 `apps/`（见根 `README.md` 与 `AGENTS.md` §6）。本批已替换技术选型/命令/流程等硬事实，
> 其余历史描述保留作追溯。

> 这是本项目**技术含量最高、最容易做砸**的部分。任何改动都必须跑 `cargo bench -p imaging` 与性能基准脚本。

---

## 1. 格式支持矩阵

| 扩展名 | 类型 | 页面来源 | 优先级 | 写回元数据 | 备注 |
|---|---|---|---|---|---|
| `.cbz` `.zip` | ZIP | `ZipPageSource` | P0 | ✅ 原地写回 | 首选格式 |
| `.cbr` `.rar` | RAR | `RarPageSource` | P0 | ❌ 仅侧车 XML | 含 RAR5；分卷需同目录同名前缀 |
| `.cb7` `.7z` | 7Z | `SevenZipPageSource` | P0 | ❌ 仅侧车 XML | 纯 Rust 实现 |
| `.cbt` `.tar` `.tar.gz` | TAR | `TarPageSource` | P2 | ❌ | 低优先级 |
| `.pdf` | PDF | `PdfPageSource`（pdfium 按目标尺寸渲染，D-PDF-2） | P0 | ❌ | 见第 10 节 + `docs/16` |
| `.epub` | EPUB | `EpubPageSource` | P2 | ❌ | 仅固定版式 / 图片型 EPUB |
| 目录 | Folder | `FolderPageSource` | P0 | — | 目录即一部漫画（仅当直接含图片） |
| `.avif` `.heic` 等单图 | 单页 | 视为 1 页漫画 | P2 | — | 便于快速查看 |

### 1.1 当前实现状态（2026-09-23，M2 进行中）

| 格式 | 状态 |
|---|---|
| `.zip` / `.cbz` | ✅ 已实现并测试：顶层目录包裹、`__MACOSX`/`Thumbs.db` 过滤、自然排序、加密包密码输入（ZipCrypto / WinZip AES，2026-10-09）、CRC/截断不崩溃、单页大小上限 |
| `.cbr` / `.rar` | ⚠️ 代码已实现（列表/多卷首卷推导/加密包密码输入 2026-10-09），但**缺少真实 RAR 样本**（含加密样本），正常路径未测试 |
| `.cb7` / `.7z` | ✅ 已实现并测试（列表 + 按名读取 + AES256 加密包密码输入 2026-10-09） |
| 图片目录 | ✅ 已实现并测试（只扫描直接子项、自然排序） |
| `.pdf` | ✅ 阅读与入库都通了（`docs/16` P0）：pdfium 直接渲染（页数 / 尺寸 / 按目标宽度出 RGBA），书库扫描会入库并生成封面；**没有 pdfium 动态库时**扫描跳过 PDF（计数提示）、打开失败降级为「用系统程序打开」。加密 PDF 的密码输入、P1/P2 体验与三端打包见 `docs/16` |
| `.cbt` / `.tar` | ⏳ P2（未实现） |
| `.epub` | ⏳ P2（未实现） |

**中文压缩包文件名**：ZIP 未设置 UTF-8 标志时，`zip` crate 会按 CP437 解码，中文名会变乱码。
`filter::decode_entry_name` 已加入 GB18030 回退（原始字节非 UTF-8 时尝试 GB18030，解码干净则采用），
保证中文页名正确显示与排序。

**判定规则**

1. 扩展名优先（大小写不敏感）。
2. 扩展名未知时嗅探文件头：`PK\x03\x04` → ZIP；`Rar!\x1a\x07` → RAR；`7z\xbc\xaf\x27\x1c` → 7Z；`%PDF-` → PDF；`\x1f\x8b` → gzip。
3. 目录只有满足"直接包含 ≥ 1 个受支持图片文件"时才当作漫画（否则视为普通目录继续递归）。
4. 排除规则：忽略隐藏文件（`.` 开头）、`__MACOSX/`、`.DS_Store`、`Thumbs.db`、`@eaDir/`、`#recycle/`、`*.txt`、`*.nfo`、`*.xml`（`ComicInfo.xml` 除外）、`*.sfv`、`*.url`。

**格式类功能（FMT-\*）实现位置对照**

| ID | 功能 | 本文档章节 |
|---|---|---|
| FMT-01 | 图片文件夹 | 第 3.5 节 |
| FMT-02 | ZIP/CBZ | 第 3.1 节 |
| FMT-03 | RAR/CBR | 第 3.2 节 |
| FMT-04 | 7Z/CB7 | 第 3.3 节 |
| FMT-05 | PDF（pdfium） | 第 10 节 + `docs/16` |
| FMT-06 | TAR/CBT | 第 3.4 节 |
| FMT-07 | EPUB | 第 11 节 |
| FMT-08 | 图片解码 | 第 5.1 节 |
| FMT-09 | 高质量缩放 | 第 5.2 节 |
| FMT-10 | 高倍缩放瓦片 | 第 6 节（tile） |
| FMT-11 | 双页合成 | 第 6 节（spread） |
| FMT-12 | 页序规范化 | 第 4 节 |
| FMT-13 | 缓存与预取 | 第 7 节 |
| FMT-14 | 加密/损坏/截断降级 | 第 9 节 |
| FMT-15 | 嵌套压缩包/多余文件过滤 | 第 1 节判定规则 4、第 3.7 节 |
| FMT-16 | 外部 7z/unrar 后备 | 第 3.7 节 |

---

## 2. `PageSource` 抽象

```rust
// crates/archive/src/source.rs（接口示意，实际以代码为准）
pub trait PageSource: Send + Sync {
    fn page_count(&self) -> usize;
    fn page_name(&self, index: usize) -> Option<&str>;
    fn read_page(&self, index: usize) -> Result<Vec<u8>, ArchiveError>;
    fn page_meta(&self, index: usize) -> Option<PageMeta>;
    fn read_pages(&self, indices: &[usize]) -> Vec<Result<Vec<u8>, ArchiveError>>;

    /// 「没有字节页、只能按目标尺寸直接渲染」的来源（目前只有 PDF，见第 10 节与 `docs/16` D-PDF-2）：
    /// 为 true 时调用方不要调用 `read_page`，改为调用 `render_page`。
    fn renders_directly(&self) -> bool { false }
    fn render_page(&self, index: usize, target_width: u32) -> Result<RgbaImage, ArchiveError>;
}

pub struct PageMeta {
    pub name: String,
    pub compressed_size: Option<u64>,
    pub uncompressed_size: Option<u64>,
    pub dimension_hint: Option<(u32, u32)>,
}

pub enum ArchiveError {
    NotFound,
    Unsupported,
    Encrypted,
    Corrupt { page: Option<usize>, detail: String },
    Io(std::io::Error),
    TooLarge { limit: u64 },
    Timeout { seconds: u64 },
}
```

**约束**

- `PageSource` 必须 `Send + Sync`，可被多个 worker 线程并发使用。
- **无字节页的来源**（PDF）：`renders_directly()` 返回 true，`read_page` 一律报 `Unsupported`；
  渲染必须走 `render_page(index, target_width)`，返回**未旋转、未滤镜**的 RGBA——
  旋转、双页合成、滤镜与最终缩放仍由渲染管线统一处理（与字节页来源的解码结果同一形态）。
  目标宽度由调用方按「适配 + 缩放 + 设备像素比」估算并受像素预算钳制（`docs/16` D-PDF-4）。
- 直接渲染来源**不进解码缓存**（渲染结果依赖目标宽度），最终交付仍由完整参数键的交付缓存命中。
- 压缩包解压是顺序流：单个 `PageSource` 内部用 `Mutex` 串行化读取（并发 1），**解码与缩放**在其外部并行（并发 N）。
- 打开压缩包时**不建立完整页索引**（避免打开大文件就耗时）；首次需要时建立，并缓存到 `page_index` 表 / 内存。
- 超大压缩包（> 4 GB）按 64 位偏移处理，禁止 `usize` 假设。
- 单页读取超时 10 s，超时报 `Timeout`（避免损坏文件卡死 UI）。

---

## 3. 各后端实现要点

### 3.1 ZIP / CBZ（`zip` crate 8.6）

- 打开时读取中央目录，过滤目录条目与非图片条目。
- 读取单页：`by_index` 流式复制到 `Vec<u8>`，限制解压后大小（默认 256 MB/页，超限报 `TooLarge`）。
- 支持 `Stored` 与 `Deflated`；其它压缩方法（如 zstd-in-zip）尝试后失败报 `Unsupported` 并记录到 `scan_error`。
- 支持 zip64。
- **加密**（2026-10-09）：ZipCrypto（传统 PKWARE）与 WinZip AES-128/256 都能解；列目录走 `by_index_raw`
  （加密条目也能列出），有加密条目时没密码 / 错密码报 `Encrypted`（构造解密读取器时即校验密码），
  由阅读器弹密码框重试（见 §9）；密码只在内存，不落盘、不写日志。
- 元数据/`ComicInfo.xml` 写回见 `03` 第 4.3 节（临时文件 + 原子替换）。

### 3.2 RAR / CBR（`unrar` crate 0.5.8）

- 支持 RAR4 / RAR5。
- 分卷（`.part1.rar`、`.r00`）：用户提供首卷，其余按同名前缀自动发现；缺失分卷报 `Corrupt`，提示"不完整的压缩包"。
- 加密（`-p`，2026-10-09 已接）：检测到 `Encrypted` 时提示输入密码（阅读器密码框）；打开带密码时先读一个
  加密条目验证（数据加密的包列目录不验密码），错密码在打开阶段就回到密码框；密码只在内存保留
  （"记住到 Keychain" 仍为未做的可选项，默认关闭语义不变）。⚠️ 缺真实加密样本，本地只能验证错误路径。
- ⚠️ **许可风险 R3**：`unrar` 内含 UnRAR 源码，限制"用其代码实现 RAR 压缩 / 逆向压缩算法"。个人使用与直接分发可接受；**若未来要上架 App Store，必须替换**（见 3.7 与 `02` 风险表）。

### 3.3 7Z / CB7（`sevenz-rust2` 0.23）

- 纯 Rust，无外部依赖；支持 LZMA/LZMA2/BCJ 等常见编码。
- 加密 7z 同 3.2 的密码流程（2026-10-09 已接）：`Archive::open_with_password` + 编码链 AES256 检测；
  只加密数据（头部明文）的包也会在读第一页时被识别，打开阶段就报 `Encrypted`。
- 随机访问优化：首次访问某页时顺序解压到内存 LRU（上限 512 MB），避免每次从头解压。

### 3.4 TAR / CBT（`tar` + `flate2` + `zstd`）

- 识别未压缩 / gzip / zstd 三种容器。
- 顺序读取，建立"条目名 → 数据偏移"索引实现随机访问；索引惰性构建。

### 3.5 目录（`FolderPageSource`）

- 只扫描直接子项（不递归），按自然序排序受支持的图片。
- ~~P2 选项：若目录本身无图片、但包含多个"每个都含图片"的子目录，则把子目录按自然序拼接成一部漫画（章节模式）。~~
  2026-09-27 决定不做（见 `08` 的 M8-6）；目录内不含图片时仍按原行为提示，用户可用「阅读列表」手工组织。

### 3.6 PDF / EPUB

PDF 由 pdfium 在 Rust 侧**按目标尺寸直接渲染**（见第 10 节与 `docs/16`），
EPUB 解析为页清单后交给同一套图像管线（见第 11 节）。

### 3.7 外部二进制后备（P2，默认关闭）

内置后端失败时（罕见 ZIP 压缩方法、异常 7z、RAR 新特性），按设置尝试系统 `7z` / `unar` / `unrar`：

- 探测顺序：设置指定 → `/opt/homebrew/bin` → `/usr/local/bin` → `PATH`。
- 参数数组 spawn，禁止拼接 shell 字符串；stdout/stderr 写入日志。
- 解压结果落地到 `app_cache_dir/reader/extract/<hash>/`，会话结束或超过 1 天清理。
- 该后备默认关闭，需用户在设置中显式开启（避免意外的行为差异与安全风险）。

> P2 备选：vendored libarchive（BSD-2，仅读，覆盖 ZIP/RAR4/RAR5/7z/TAR），可作为 RAR 许可风险的长期替代。需要 `cc` 编译 C 源码，体积增加约 1–2 MB。若实现，走 `archive` crate 内部的可选 feature `libarchive-backend`，接口仍是 `PageSource`。

---

## 4. 页序规范化与跨页识别

### 4.1 自然排序

- 规则：数字段按数值比较、字符串段按 Unicode 码点比较、大小写不敏感。
- 必须通过的用例：`1, 2, 10, 11, 100`；`p1-1, p1-2, p1-10`；前导零 `001, 002, 010`；中/日文文件名；混合大小写。
- 排序键：主体名（去扩展名）→ 完整条目名。

### 4.2 跨页（double page）识别

避免在双页模式下把已是跨页的图再切一半：

1. **元数据优先**：ComicInfo `Pages/Page[@DoublePage='true']`。
2. **文件名启发式**：`1011.jpg`、`10-11.jpg`、`01a02.jpg` 这类连续编号（同 YACReader 的做法）→ 标记为跨页。
3. **宽高比启发式（2026-10-01 按用户要求改）**：**宽 > 高就是横向页 → 标记为「独占一屏」**。
   旧规则是「宽/高 > 1.15 且宽度 > 前 20 页中位宽度 × 1.5」（避免误判），但它会把 `1600×1200`
   这类横向插图继续和邻页拼版、缩到半屏——用户要求：「双页模式遇到横向图就只显示一页，并尽量占满屏幕
   （至少一条边填满）」。缩放走 `FitMode`（默认「适应页面」= contain，等价于「至少一条边填满」）。
4. 用户可在阅读器里手动切换当前页的跨页状态（✅ 2026-10-09，0.1.102：浏览 / 右键菜单
   「标记本页为跨页」，先落阅读状态库 `wide_page_overrides`，对账写进 `page_index.is_double_page`
   并随元数据写回同步到 ComicInfo.xml；手动标记优先于宽高比启发式）。

### 4.3 封面页选择

优先级：`comic_info.cover_page`（用户设置）> ComicInfo `Type=FrontCover` > 文件名含 `cover` 的第一页 > 第 1 页 > 自定义封面（用于网格展示）。

### 4.4 阅读方向

- 阅读方向是**用户设置**，不从文件元数据推导：库内不存漫画类型，ComicInfo 的 `Manga` 元素在读入时不解析、写回时也不生成（2026-09-27 决定，见 `docs/05` LIB-12）。
- 默认 LTR 双页；用户可在阅读器中切换单本方向，切换结果按漫画记录在阅读器状态库（`reader` 的 `reading_direction`），下次打开同一本沿用。

---

## 5. 图像解码与缩放

### 5.1 解码

默认用 `image` crate（0.25）的解码器；**macOS 上另有 ImageIO 快路径**（见下表）：

| 源格式 | 解码器 | 备注 |
|---|---|---|
| JPEG | `zune-jpeg`（`image` 内部快路径） | 主战场，优先保证性能 |
| PNG | `png` | 支持 8/16 位；alpha 保留 |
| WebP | **有损静态图走 ImageIO（macOS）**，其余走 `image` 内置解码 | 实测 2560×3560 一页：纯 Rust 130ms → ImageIO 74ms |
| GIF | `image` | 只取第 1 帧 |
| BMP | `image` | |
| AVIF | `image`（`avif` feature） | 解码较慢，谨慎使用 |
| HEIC / 其它 | ❌ `image` 不支持 | **回退**：把原始字节直接交给 WKWebView（原生支持 HEIC）；需要缩放时报 `Unsupported` |

**macOS ImageIO 快路径（2026-09-27 加入）**

- 用 `imageio` crate（安全封装，内部 Swift bridge；本仓库仍然不写 `unsafe`）。
  ImageIO 处理 WebP 比纯 Rust 解码器快约 1.8×（2560×3560：130ms → 74ms）。
- **只接管**：有损 WebP（VP8）、无 alpha、无 EXIF 方向的图。带 alpha 的 WebP 会退回纯 Rust
  （ImageIO 交付的是预乘 BGRA，与我们的直通 alpha 语义不一致）；JPEG/PNG 也保持纯 Rust
  （实测我们的解码器更快或持平：JPEG 30 vs 27ms、PNG 30 vs 64ms）。
- **首次调用要付约 0.9 s 的框架初始化**（按子格式懒加载：1×1 VP8L 0ms → 首个大 VP8 890ms →
  之后 85ms）。两个应用启动时用 `comic_desktop::prewarm_image_codecs()` 在后台线程提前付掉，
  常量里内联了一份 278 字节的有损 WebP 用于热身。

**必须处理的特例**

1. **EXIF 方向**：JPEG 可能带 `Orientation`。解码后用 `kamadak-exif`（实现时确认版本）读取并旋转到直立；解析失败则忽略并记日志。
2. **CMYK JPEG**：`image` 支持有限，失败时回退"原样交给 WebView"并记日志；仍失败则显示占位图。
3. **超大图**：解码后尺寸 > 12000×12000 或像素数 > 1.5 亿 → 拒绝并报 `TooLarge`，防止 OOM。
   **例外（READ-28 条漫）**：按区域交付的 `comic://tile` 切片走 `decode_wide`，单边上限放宽到 65536、
   像素上限不变（800×25000 的长条页可切片渲染）；整图缩放的 `comic://page` 仍按 12000 拒绝并提示。
   已解码的长图由渲染器按字节预算缓存复用（内存预算的 1/3，夹在 64–384 MB），避免逐片重新解码。
4. **色彩**：`image` 不做 ICC 转换。非 sRGB 且需要缩放时允许轻微偏色（记日志）；P2 再评估引入 `lcms2`。**不做 ICC 转换是已知取舍**，需写入产品限制说明。
5. **渐进式 JPEG**：正常支持（略慢），不特殊处理。

### 5.2 缩放

统一用 `fast_image_resize`（6.1）：

- 默认 `Lanczos3`（对应设置 `image.scaling`）。
- 使用预乘 alpha 缩放，避免透明边缘发黑。
- **大比例缩小两段式**：`Lanczos3` 走 FIR 的 `SuperSampling(Lanczos3, 2)`
  （先把源图最近邻缩到目标的 2 倍，再做自适应核 Lanczos3；比例不够大时 FIR 内部自动退回单趟卷积）。
  4000×6000 → 1146×1720 实测 **30 ms**（旧的手工「双线性预缩 + Lanczos3」是 59 ms；
  与单趟 Lanczos3 的 PSNR 42.97 dB，2026-09-30 实测）。
- 放大仅在 `image.enlargeToFit = true` 时进行。
- 目标尺寸取整且宽高 ≥ 1；极端宽高比（> 20:1）按最长边限制。

### 5.3 图像滤镜（亮度/对比度/伽马）

- 用 **LUT** 在 Rust 侧实现，一次遍历像素（rayon 按行并行），编码前生成 256 项查找表。
- 参数范围 -100..100：`brightness` 直接加减灰阶（-100..=100 对应 -100..=100 级），`contrast` 绕 128 线性拉伸（系数 0.1–2.5），`gamma` 用 `powf` 曲线（`gamma < 0` 变暗）。
- 滤镜签名（`b{..}c{..}g{..}`）参与缓存键，保证同一页不同滤镜各有缓存。
- 旋转（0/90/180/270）在同一遍处理中完成。

---

## 6. 交付的四种模式

> **Slint 版（2026-10-05）**：这四种模式由**唯一一条**应用层管线实现——
> `crates/app/src/reader/pages.rs`（调度 / 内存缓存 / 磁盘缓存）+
> `crates/app/src/reader/pages/pipeline.rs`（读页 → 解码 → 合成 → 滤镜 / 旋转 → 缩放 → 像素预算）。
> `comic-reader-core::render`（整文件）与 `comic-imaging::{pipeline, cache}` 这两套并行的渲染实现
> 已删除，见 `docs/15` R2。下面的表格描述交付语义；「WebView / URL / DOM」等措辞是 Tauri 期的历史表述。

> 原则：**只交付"够用"的像素**。把 4000×6000 原图塞进 WebView 是性能事故的根源。

| 模式 | 触发条件 | Rust 侧工作 | 输出 |
|---|---|---|---|
| **passthrough** | 单页、无滤镜/旋转、请求尺寸 ≥ 原图、源格式 WebView 可直接显示 | 仅从压缩包读字节 | 原始字节 |
| **resize** | 适配屏幕、缩略图、预取 | 解压 → 解码 → 缩放 → 编码 | 目标尺寸图（默认 JPEG q88） |
| **tile** | 缩放 > 1.2×，或视口大于已交付图 | 解压 → 解码 → 裁剪（→ 缩放）→ 编码 | 瓦片（≤ 1024×1024，PNG 若 ≤ 400 KB 否则 JPEG q92） |
| **spread** | 双页模式 | 解压两页 → 解码 → 拼接 → 缩放 → 编码 | 单张合成图 |

**编码格式选择**（`fmt=auto`）

1. 源为 JPEG，或源为 PNG 但判定为照片型（颜色数 > 4096）→ JPEG q88（resize/spread）/ q92（tile）。
2. 源为 PNG/GIF/BMP 且判定为线稿/低色 → PNG；编码后 > 1.5 MB 时自动降级为 JPEG q94 并记日志。
3. 需要 alpha 的透明图 → PNG。
4. 设置项 `image.pngDelivery = jpeg | png | auto` 可强制。

> **macOS JPEG 编码快路径（2026-09-27）**：标准交付质量 **q88** 走 ImageIO
> （`imageio` crate），实测 2659×1846：纯 Rust 53ms → ImageIO ~25ms；它的默认质量对应
> PSNR 约 44dB（比我们的 q88 高），体积约大 10%。ImageIO 不暴露质量参数，所以
> **q≠88 的路径（拖动预览 q60、瓦片 q92）继续用纯 Rust 编码器**，质量参数语义不变。
> 首次调用同样有框架初始化开销，由 `comic_imaging::prewarm_native_codecs()` 在两个应用启动时
> （后台线程）付掉。

> `image` crate 的 WebP **编码器仅支持无损**；lossy WebP 需引入 `webp` crate（vendored libwebp 编译）。
> **M4-11 结论（实测见 `bench-results/imaging-encoding.json`）**：WebP 已启用为**显式选项**
> （`fmt=webp`、导出格式 WebP，无损 VP8L）：
> - 照片 1600×2400：JPEG q88 1.17 MB / 35.0 ms，无损 WebP 1.34 MB / 15.7 ms（大 14%，但比 PNG 小 5.8×）；
> - 线稿 1600×2400：PNG 253 KB / 6.8 ms，无损 WebP **53 KB** / 11.9 ms（小 4.7×）。
>
> `auto` 仍按上面的规则选 JPEG/PNG（不改变既有交付行为，也避免 WebView 之外的消费端兼容风险）；
> 线稿改投 WebP 的收益已量化，作为后续可选项登记。WebP 编码忽略 `q=`（无损）。

**双页合成（spread）细节**

- 顺序：LTR 为 `[左页, 右页]`；RTL 对调两页内容，视觉上仍从左到右绘制。
- `doublePage.showCoverSingle = true` 时第 1 页单独显示，从第 2 页开始配对。
- `is_double_page = true` 的页独占展开位置，其相邻页顺延。
- 两页高度不一致时按较小高度对齐，中线间距默认 8 px（`0` = 无缝）。
- 末尾单页（奇数页）按设置补白或居中。

**瓦片（tile）细节**

- 瓦片尺寸 1024×1024（可配置 512–2048）。
- 前端按 `scale = zoom × devicePixelRatio` 计算所需瓦片，只请求视口内 + 1 圈预取。
- 瓦片 URL 带 `scale`，Rust 先按 `scale` 变换原始像素再裁剪，保证清晰。
- 缓存键 `(comicKey, page, x, y, size, scale, filters)`；LRU 上限默认 128 MB。
- DOM 中用 `position: absolute; transform: translate3d()` 定位，容器尺寸 = 页尺寸 × zoom，滚动由外层容器承担。

**旋转**：在 Rust 完成，前端不做 CSS 旋转（避免与瓦片定位冲突）。

---

## 7. 缓存与内存策略

### 7.1 缓存什么（关键）

| 数据 | 缓存位置 | 量级 | 说明 |
|---|---|---|---|
| 交付图（缩放后的 JPEG/PNG 字节） | 内存 LRU | 50–400 KB/页 | **主要缓存对象**，命中即秒开 |
| 压缩包条目字节（解压后原图） | 内存 LRU（可选） | 2–15 MB/页 | 仅当源在慢速磁盘（网络盘）时开启 |
| 解码后的 RGBA 位图 | 内存 LRU（自淘汰） | 8–96 MB/页 | READ-28：键 `(comicKey, page)`，预算取内存预算的 1/3（夹 64–384 MB）；单页/跨页/切片三条路径共用，交付尺寸变化时只重做合成/缩放/编码 |
| 瓦片 | 内存 LRU | ≤ 400 KB/片 | 缩放时使用 |
| 缩略图 | 磁盘 + 内存 | ~30 KB/张 | 网格浏览 |
| 页面尺寸索引 | 库 DB / 磁盘 | 少量字节 | 连续滚动占位 |

**禁止无上限地缓存 RGBA**：位图缓存必须有字节预算并自淘汰（一张 4000×6000 就是 96 MB）。
有了这份缓存，换窗口尺寸/全屏切换只需重做合成+缩放+编码（本项目实测：2560×3560 的 WebP 双页
在 768 MB 预算的 debug 构建里，冷交付 585 ms → 换尺寸 220 ms）。

### 7.2 淘汰与预算

- 内存 LRU 默认预算 768 MB（设置 `performance.memoryBudgetMB`），统计"交付图 + 瓦片 + 条目字节"合计。
- 淘汰顺序：预取页 → 距离当前页最远的页 → 非当前漫画的条目缓存。
- 内存压力感知：交付图缓存占用 ≥ 80% 预算（或预算被调小）时暂停预取、缩小放大镜并提示
  （`RendererMemory.degraded`）。解码 LRU 是自淘汰的固定容量池，被大页填满属常态，
  **不**作为降级信号——否则大页漫画一打开就会停掉预取，翻页重新变冷。

### 7.3 预取

- 触发：**当前屏真正上屏之后**（`<img onLoad>`）再等 300 ms 防抖；翻页过程中（当前屏还没上屏）
  完全不预取 —— 连翻时预取既追不上、又会把当前屏挤在渲染队列后面
  （2026-09-27 实测：两者并行时当前屏要等 500–690 ms，串行化后回到 ~270 ms）。
- 窗口：单页/双页向前 `performance.prefetchPages`（默认 2）屏；连续滚动前后各 3 页。
- 并发：预取队列并发 = 1（`createPrefetchQueue(..., 1)`），永远给当前屏留一个空闲渲染 worker；
  翻页时未开始的预取直接丢弃（已经在渲染的让它跑完，结果仍进交付缓存）。
- 预取使用与主视图**完全相同的 URL**，因此命中同一份交付缓存与解码缓存。

### 7.4 磁盘交付缓存（READ-31，2026-09-27）

目的：**第二次打开同一本书、翻回看过的页不再重新解码**。内存交付缓存只活在进程里，
冷启动就全空；磁盘缓存把交付过的字节留在磁盘上，命中时与内存命中一样是「读文件 + 回包」。

- **位置**：`~/Library/Caches/KWComic/reader/rgba/pages/<sha1 前 2 位>/<sha1>`（系统缓存目录，
  磁盘紧张时被系统清理也不会坏事）；索引是 `reader/rgba/page-cache.db`。
  交付的是**未编码的 RGBA**（不做 JPEG 往返，见 `docs/11` §3.3）；旧版编码字节格式在
  `reader/pages/`，两种格式互不兼容，直接删旧目录即可。
- **键**：渲染键 `RenderKey` 的规范摘要（含内容哈希、页、目标像素、滤镜、旋转、缩放算法），
  文件名取它的 sha1。文件内容变了哈希就变，旧条目不会再命中，最后由 LRU 淘汰。
- **写入**：渲染成功后交给后台线程落盘（先写 `.tmp` 再原子改名），渲染路径只做一次 channel send。
- **读取**：内存交付缓存未命中时读磁盘；命中即回填内存缓存并跳过解码/缩放/编码。
  只缓存图片交付（PDF 也走同一套交付缓存，缓存键额外带 pdfium 版本，见第 10 节）。
- **预算**：设置 `pageCacheMb`（0–8192，默认 1024，0 = 关闭并清空）。超出预算时按
  `used_tick`（自增的 LRU 序号，不是墙钟——同一秒内连续翻页也要能排出确定顺序）
  **只淘汰刚好够的条目**。设置面板显示「已用 / 上限 / 条数」并提供「清空缓存」。
- **降级**：索引打不开（目录不可写、库损坏）→ 记日志并当作没有磁盘缓存运行；
  索引里指向已丢失文件的条目在开库时直接丢掉。
- **实测**：第二次打开同一本书的同一屏，真机日志从「渲染 256–526 ms」变成
  **命中磁盘缓存 elapsed_ms = 0–1 ms**。

---

## 8. 性能预算与测量

### 8.1 冷启动翻页预算（4000×6000 JPEG，存于 CBZ）

| 阶段 | 预算 | 要点 |
|---|---|---|
| 读取压缩包条目 | 30–60 ms | 顺序读取，1 MB 预读缓冲 |
| 解码（zune-jpeg） | 120–200 ms | 单线程为主，避免过度并行抖动 |
| 缩放（Lanczos3 → 1600×2400） | 26–40 ms | FIR `SuperSampling(Lanczos3, 2)` 两段式（2026-09-30 实测 4K 页 26–33 ms） |
| 编码（JPEG q88） | 30–60 ms | 可与缩放流水线化 |
| 传输 + WebView 显示 | 20–50 ms | 自定义协议，避免 base64 |
| **合计** | **≤ 400 ms** | 冷翻页门槛 |

热翻页（命中交付图缓存）：≤ 100 ms。

### 8.2 基准设施

- `fixtures/` 提供确定性样本：`small.cbz`（20 页 800×1200 JPEG）、`large.cbz`（200 页 4000×6000 JPEG，约 300 MB，脚本生成，不进 git）、`lineart.cbz`（PNG 线稿）、`sample.cbr`、`sample.cb7`、`sample.pdf`、`corrupt.cbz`（截断）、`encrypted.cbz`。
- `scripts/make-fixtures.sh` 用 ImageMagick（若存在）或 Rust 小工具生成大样本。
- `cargo bench -p comic-imaging --bench render` 覆盖 4K 页的解码 / 缩放 / 编码与页头探测；
  `--bench encoding` 覆盖三种交付格式的编码耗时。
- `scripts/perf.sh` 跑应用级探针（打开、首屏、翻页耗时与内存），结果写入 `bench-results/`。
- CI：每个 PR 跑微基准（不含 300 MB 样本）；每日定时跑完整基准并归档结果。

### 8.3 回归门禁

指标比基线劣化 > 15% 视为回归，必须在 PR 中给出对比数据、说明原因，并在 `08-roadmap-and-tasks.md` 的"性能例外登记"留记录。

---

## 9. 错误与降级处理

| 场景 | 行为 |
|---|---|
| 单页 CRC 错误 | 该页显示占位图 + 提示"第 N 页损坏"，其余页正常 |
| 压缩包截断 | 能读多少读多少；缺失页标记不可用并提示文件不完整 |
| 加密 | 提示输入密码（PDF / ZIP / RAR / 7Z 共用阅读器密码弹窗，2026-10-09）；错误密码可重试；连续 3 次失败停止（已实现，超限后关窗并提示） |
| 不支持的格式 | 立即报 `UnsupportedFormat`，列出支持的扩展名 |
| 单页解压超时（> 10 s） | 报 `Timeout`，跳过该页并允许重试 |
| 单页过大（解压后 > 256 MB 或 > 1.5 亿像素） | 报 `TooLarge`，显示占位图 |
| 内存不足 | 清缓存 → 降低交付分辨率重试 → 仍失败则提示并提供"以低画质打开" |
| 阅读中文件被删除/移动 | 标记"文件不可用"，禁止写回；已缓存页可继续阅读 |
| 库数据库被锁 | 重试 3 次（间隔 200 ms），仍失败则只读打开并提示 |

所有错误必须写日志、带 `ErrorCode`、映射到 i18n 文案。**禁止静默失败**。

---

## 10. PDF 方案（pdfium，2026-10-03 重写）

> 原「pdf.js 前端渲染」方案随 WebView 退役作废（Slint 单进程无 WebView）。
> spike 结论与完整任务分解见 **`docs/16-pdf-support-plan.md`**；本节只写格式层口径。

**决策**：用 pdfium（`pdfium-render` + bblanchon 预编译动态库）在 Rust 侧渲染，
动态库按平台随包分发（macOS `Contents/Frameworks`、Windows 与 exe 同目录、Linux `$ORIGIN`）。

- **没有字节页**：`PageSource` 为 PDF 增加「直接渲染」能力（`render_page_direct(page, target, rotation, filter)`
  → RGBA，见 `docs/16` D-PDF-2）；压缩包/目录仍走「读字节 → `imaging` 解码」。
- 页尺寸来自 pdfium 的点尺寸 × 目标 DPI；按目标尺寸渲染，不整页解码再缩。
- 渲染必须走**单线程**（pdfium 非线程安全），任务可取消、有预算；失败一律可降级为「用系统程序打开」。
- 缓存键在 `docs/04` §7 规则上**追加 pdfium 版本**与渲染参数。
- 支持范围：适配/缩放/旋转、双页与连续、书签与进度回写、缩略图、问题面板（加密/损坏）、
  **书库扫描入库（页数 + 封面）**、**加密 PDF 弹密码解锁**（`docs/16` P0 T3）；文本层与目录（Outline）
  在 P2；**不支持**元数据写回、注释/表单、OCR。
- 性能目标：单页渲染 ≤ 500 ms（A4 300 DPI 源），首屏 ≤ 1 s（200 页文档）。

---

## 11. EPUB 方案（P2）

仅支持两类：

1. **固定版式（fixed-layout）**：每个 XHTML 引用整页图片（`<img>` 或 SVG `image`）。
2. **图片型 EPUB**：spine 每项对应一张大图。

实现：`META-INF/container.xml` → OPF → spine 顺序 → 解析每项 XHTML 得到图片路径 → 构成页清单（`EpubPageSource`），之后复用整套图像管线。封面取 OPF `metadata/meta[name=cover]` 指向的图片，否则取第一页。

**不支持**：流式重排文本的普通电子书 —— 检测到 `rendition:layout = reflowable` 或缺图片时提示"这不是漫画型 EPUB"。
