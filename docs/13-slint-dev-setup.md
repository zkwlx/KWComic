# 13 Slint 版开发环境搭建（另一台 Mac 从零开始）

> **读者**：换一台 macOS 继续开发（`crates/*` 核心 + `apps/` 桌面应用）的开发者或 AI 代理。
> **目标**：不改动系统环境、不污染 `~/.cargo` / `~/.rustup`，**工具链与缓存只装在仓库根的
> `.toolchain/` 与 `target/`**，
> 装完能编译、能跑、能改代码、能自检，删目录即可整体回退。
>
> 相关文档：`11`（迁移方案，历史）、`12`（功能差距与补齐路线）、`14`（旧资产退役记录）、`README.md`。

---

## 1. 最短路径（复制粘贴）

假设仓库已经克隆到 `~/project/KWComic`（路径随意，命令里换成实际路径）：

```bash
cd ~/project/KWComic/apps

./scripts/setup-toolchain.sh        # ① 装本地 Rust 工具链（1.95.0 + clippy/rustfmt）+ 预取依赖
./scripts/run.sh build              # ② 首次构建：下载 Skia 预编译包并链接（约 10–20 分钟）
./scripts/run.sh fixtures/demo/comics        # ③ 跑书库（首次会建库并首扫；没有 fixtures/demo/comics 时见 §8）
./scripts/run.sh reader "fixtures/demo/comics/光年之外/光年之外 001.cbz"   # ④ 跑阅读器

./scripts/run.sh clippy --all-targets && ./scripts/run.sh fmt -- --check   # ⑤ 质量门禁（必须全绿）
```

**这台机器上除了 Xcode Command Line Tools（一般已有）之外，不需要预装任何东西**：不需要 Node/pnpm，
不需要 Homebrew，也不需要系统级 Rust。

---

## 2. 前置条件

| 项 | 要求 | 检查命令 |
|---|---|---|
| 系统 | macOS 13 或更高（打包出的 `.app` 声明 `LSMinimumSystemVersion 13.0`） | `sw_vers` |
| CPU | Apple Silicon（推荐）或 Intel 均可 | `uname -m` |
| 磁盘 | **≥ 12 GB 空闲**（工具链约 1.1 GB + 构建产物约 5 GB + 余量） | `df -h ~` |
| 网络 | 能访问 `static.rust-lang.org`（rustup）、`crates.io`（依赖）、`github.com`（Skia 预编译包） | `curl -sI https://static.rust-lang.org \| head -1` |
| Xcode CLT | 提供 `clang`（链接与截图工具用） | `xcode-select -p` |
| 可选：Python 3 + Pillow | **仅**用于生成演示漫画库 | `python3 -c "import PIL"` |

装 Xcode CLT（若缺失）：`xcode-select --install`。

**网络受限时先看第 10 节**（rustup / crates.io / Skia 三处都能换源或离线安装）。

---

## 3. 详细安装步骤

### 3.1 准备仓库

`apps` 通过相对路径依赖主仓库的 5 个核心 crate，**两者必须一起存在**：

```bash
git clone <仓库地址> KWComic
cd KWComic
ls apps crates            # 两个目录都要在
git status --porcelain              # 干净（.toolchain/ 与 target/ 已被 gitignore）
```

需要的最小目录结构（缺一不可）：

```
KWComic/
├── crates/{core,archive,imaging,library,reader}/   ← 共享核心（路径依赖）
├── apps/                                           ← 桌面应用包（两个 bin：书库 / 阅读器）
├── scripts/{run,setup-toolchain,bundle}.sh         ← 开发与打包入口
└── fixtures/ demo/                                 ← 测试夹具与演示库生成脚本
```

`crates/*` 与 `apps` 是**同一个 Cargo workspace**（根 `Cargo.toml` 的 `members`），
只有一份 `Cargo.lock` 与一份 `target/`：`./scripts/run.sh test --workspace` 会一次跑完核心与应用的测试。

### 3.2 安装本地工具链

```bash
./scripts/setup-toolchain.sh
```

它做的事情（全部落在仓库根的 `.toolchain/` 内）：

1. 下载 `rustup-init` 到 `.toolchain/rustup-init`（可用 `RUSTUP_UPDATE_ROOT` / `CS_RUSTUP_INIT_URL` 换源）；
2. 以 `RUSTUP_HOME=.toolchain/rustup`、`CARGO_HOME=.toolchain/cargo` 安装 **Rust 1.95.0**（minimal profile）；
3. 补装 `clippy` 与 `rustfmt` 组件（`./scripts/run.sh clippy` / `fmt` 需要）；
4. `cargo fetch` 预取全部依赖源码（含 Skia 相关 crate）。

预期结尾输出：

```
→ 工具链就绪：cargo 1.95.0 (...)
→ 组件：clippy 0.1.95 (...) / rustfmt 1.95.0 (...)
完成。接着运行：./scripts/run.sh …
```

### 3.3 首次构建

```bash
./scripts/run.sh build
```

首次构建会做两件耗时的事：

1. **下载 Skia 预编译包**（`skia-safe` / `skia-bindings 0.153.3`，来自 GitHub releases，几十 MB），
   解压到 `target/debug/build/skia-bindings-*/out/skia/`（`libskia.a` 约 13 MB ×2 套配置）；
2. **编译约 600 个依赖 crate** 并链接 Skia（debug 构建，不开 LTO）。

时间参考（M 系列芯片）：首次 10–20 分钟；之后改代码增量 5–10 秒。构建期间 CPU 打满属正常。

### 3.4 跑起来

```bash
./scripts/run.sh                     # 书库：空状态，从界面里「打开库 / 新建库」
./scripts/run.sh fixtures/demo/comics         # 书库 + 演示库（会写库注册表并首扫）
./scripts/run.sh reader "路径/漫画.cbz"   # 阅读器（可加 --page N / --mode single|double|continuous）
```

打包成可双击的 `.app`（也让 macOS 把它当正规应用，便于截图与自动化）：

```bash
./scripts/bundle.sh                  # → target/KWComic.app 与 target/KWComicReader.app
open target/KWComicReader.app --args /绝对路径/漫画.cbz
```

---

## 4. 装了什么、装在哪、占多大、怎么删

| 内容 | 位置 | 体积参考 | 删除方式 |
|---|---|---|---|
| rustup 工具链（含 std/clippy/rustfmt） | `.toolchain/rustup` | ~1.1 GB | 删目录 |
| cargo registry（源码 + 下载缓存） | `.toolchain/cargo` | ~0.5 GB | 删目录 |
| 构建产物（含 Skia 静态库与两个 `.app`） | `target` | ~5 GB | `./scripts/run.sh clean` 或删目录 |
| 运行日志 | `target/app.log` | 很小 | 可随时删 |
| 演示漫画库（gitignore，不在仓库里） | `fixtures/demo/comics` | ~5 MB | 删目录 |

**整体回退**：`rm -rf apps`（主仓库其它文件不受影响；`~/.cargo`、`~/.rustup` 从头到尾没被写过）。

只想重建产物、保留工具链：`./scripts/run.sh clean && ./scripts/run.sh build`。

---

## 5. 每日开发命令

| 目的 | 命令 |
|---|---|
| 构建（两个二进制） | `./scripts/run.sh build` |
| 跑书库 / 带库启动 | `./scripts/run.sh` / `./scripts/run.sh fixtures/demo/comics` |
| 跑阅读器 | `./scripts/run.sh reader <路径> [--page N] [--mode single\|double\|continuous]` |
| 快速跑应用（一次编两个 bin + 两个独立 bundle id 的临时 .app，再启动对应的那个；图标取 `assets/app-icon-<app>.png`，Dock 里与正式包一致） | `./scripts/dev-app.sh reader <漫画> [参数…]` / `./scripts/dev-app.sh library [库目录]`；应用名可省略（文件 → 阅读器、目录 → 书库），`SKIP_BUILD=1` 跳过构建，`NO_LAUNCH=1` 只生成不启动 |
| 静态检查（与主仓库同口径） | `./scripts/run.sh clippy --all-targets` |
| 格式检查 / 自动格式化 | `./scripts/run.sh fmt -- --check` / `./scripts/run.sh fmt` |
| 查看依赖特性（确认 Skia） | `./scripts/run.sh tree -p comic-suite-desktop -e features` |
| 只编测试单测（最快，不链集成用例） | `./scripts/run.sh test -p comic-suite-desktop --lib` |
| 打包 `.app` + DMG | `./scripts/package.sh`（先自己试用可加 `--fast`，重打包约 10 秒） |
| 任意 cargo 子命令 | `./scripts/run.sh <子命令> …`（`build/check/clippy/fmt/test/doc/clean/update/tree/metadata/fetch` 直通 cargo） |

**这些命令必须通过 `./scripts/run.sh` 走**：系统里没有 Rust，直接敲 `cargo` 会 `command not found`；
`run.sh` 负责设置 `RUSTUP_HOME` / `CARGO_HOME` / `CARGO_TARGET_DIR` / `PATH` / `SLINT_BACKEND`。

代码布局（改哪儿）：

```
apps/
├── ui/            界面（.slint）：all.slint 是唯一编译入口
│   ├── app.slint / card.slint / sidebar.slint / inspector.slint      # 书库
│   └── reader.slint / reader-types.slint                             # 阅读器
├── src/
│   ├── lib.rs     include_modules!() + 共享模块
│   ├── main.rs    / src/bin/comic-reader.rs                          # 两个入口
│   ├── common.rs  日志、后端选择、格式化、访达定位、LRU
│   ├── library/   书库状态机（app.rs）与封面池（covers.rs）
│   └── reader/    阅读器状态机（app.rs）与页面渲染池（pages.rs）
└── build.rs       编译 ui/all.slint
```

改 `.slint` 或 Rust 之后都要重新 `./scripts/run.sh build`（没有 dev server / HMR，UI 是编译进二进制的）。

### 5.1 构建速度：什么时候用什么命令（本机实测，2026-09-29）

本机是 Apple Silicon、`.toolchain` 在仓库根、`target/` 单份，热缓存下：

| 命令 | 无改动 | 改一行 Rust | 改一个 `.slint` | 说明 |
|---|---|---|---|---|
| `run.sh check --bin comic-reader` | 0.5 s | **4 s** | 4 s | 只做类型检查，迭代改代码先用它 |
| `run.sh build --bin comic-reader` | 1.9 s | **6.5 s** | 6.9 s | 只编阅读器一个 bin（`--bins` 会连书库一起编） |
| `run.sh test -p comic-suite-desktop --lib` | 1 s | **6.5 s** | 6.5 s | 单测（90 项），不链集成用例 |
| `run.sh test -p comic-suite-desktop` | — | ~47 s | ~47 s | 含 `tests/*.rs`（每个都要链接 Skia 整套） |
| `run.sh test --workspace` | — | 1–2 min | 1–2 min | 提交前跑一次即可 |
| `run.sh build --release -p comic-reader` | — | ~1 min 40 s | ~1 min 40 s | LTO + 单 codegen-unit，重链慢 |
| `package.sh --fast`（release-fast，无 LTO） | — | ~1 min 15 s | ~1 min 15 s | 重打包 DMG 场景；已热缓存时 8–10 s |
| `package.sh`（正式 release） | — | ~2–4 min | ~2–4 min | 正式分发/让你试用时才跑 |

经验规则：

1. **验证功能一律用 debug 构建**（`run.sh` / `dev-app.sh` 默认就是 debug）——release 只在「要打包给你试」时跑；
2. 改代码时先 `check` 看编译错误，再 `build --bin <一个>` 跑真机；用 `dev-app.sh` 一步到位：它一次把
   两个 bin 都编好（`-p comic-library -p comic-reader --bins`），包成 `target/dev-{library,reader}.app`
   （bundle id `dev.kwcomic.<app>.dev`，可以和正式包同时开），再按参数启动对应的那个；
   想让它带前台激活（窗口一定在最前）用 `open target/dev-library.app --args …`；
   **dev 书库里的「打开漫画」也走同一份构建**：脚本给书库导出 `CS_READER_BIN=target/dev-reader.app/…`，
   否则 `find_reader_binary` 可能命中 `target/` 里以前 `bundle.sh` 留下的旧 `KWComicReader.app`
   （实测踩坑：双击漫画拉起的是旧阅读器）。阅读器是单实例：**已经有阅读器在运行时，新进程会把
   路径转发给它后退出**——想验证刚构建的版本，先退出旧实例（脚本会打印这条提醒）；
3. 不要用 `bundle.sh` 做日常验证：它覆盖 `target/*.app` 那份「正式」包；
4. `.slint` 与 Rust 改动都在同一个 crate（`crates/app`），重编代价一样（约 7 s），不必刻意凑批；
5. 正式打包前跑 `test --workspace`；只想试效果时 `package.sh --fast`（产物名带 `-fast`，`dist/` 每次打包都会重建）。

开发 profile 已调过（`Cargo.toml`）：`[profile.dev] debug = 1`（行号表，断点/回溯仍有 `文件:行`，
但对象文件与增量缓存小一大截）+ `incremental = true`；依赖在 `[profile.dev.package."*"]` 里
`opt-level = 2 / debug = false`（图像解码与缩放是逐像素热路径，未优化会慢一个数量级）。
如果还想更快、且愿意装工具：`sccache`（跨 target 复用编译结果）与更快的链接器（`lld`）是下一步选项，
需要先 `brew install`——装之前先跟维护者确认。

---

## 6. 环境变量速查

| 变量 | 作用 | 默认 |
|---|---|---|
| `RUSTUP_HOME` / `CARGO_HOME` | 本地工具链位置 | `run.sh` 设为 `.toolchain/{rustup,cargo}` |
| `CARGO_TARGET_DIR` | 构建产物位置 | `target` |
| `CS_LOG` | 日志级别（**不是** `RUST_LOG`） | `debug` |
| `POC_THEME=light` | 启动即浅色主题 | 深色 |
| `SLINT_BACKEND` | 后端名（`run.sh` 设 `winit-skia`，代码里还会显式要求 skia） | `winit-skia` |
| `CS_READER_BIN` | 书库「打开阅读器」要拉起的可执行文件 | 自动找 `target/{debug,release}/comic-reader` |
| `SKIA_BINARIES_URL` | Skia 预编译包地址（可 `file://` 指向本地 tar.gz，见 §10.3） | GitHub releases |
| `RUSTUP_UPDATE_ROOT` / `RUSTUP_DIST_SERVER` | rustup 本体 / 工具链下载源（换镜像用） | 官方 |
| `CS_RUSTUP_INIT_URL` | 直接指定 `rustup-init` 下载地址 | 由上面的源推导 |

> ⚠️ **有意不读 `RUST_LOG`**：开发机上常有全局 `RUST_LOG=warn`，会把 POC 的调试日志全部过滤掉
> （上一台机器上就踩过：日志文件一直是空的）。看日志请用 `CS_LOG=debug`（默认）。
> 日志同时写到 stderr 与 `target/app.log`——`.app` 由 `open` 拉起时终端看不到输出，
> 排查问题直接 `tail -f target/app.log`。

---

## 7. 运行数据放在哪（两个应用共用）

Slint 原型沿用主仓库约定的数据目录（`docs/11` 第 8 节），两个应用共用同一份数据：

| 内容 | 路径（macOS） |
|---|---|
| 库注册表 | `~/Library/Application Support/KWComic/library/libraries.json` |
| 阅读状态库（进度/书签/模式/滤镜） | `~/Library/Application Support/KWComic/reader/reader-state.db` |
| 库本体与封面缓存 | `<库目录>/.kwcomic/{library.db,cache/thumbs/}` |
| 进度通知 socket | `~/Library/Application Support/KWComic/library/progress.sock` |

两点注意：

1. 原型启动时会**往共用注册表里写演示库路径**；不需要时编辑 `libraries.json` 删掉该条目或删掉 `fixtures/demo/comics`。
2. 库与阅读状态 schema 由 `crates/*` 统一定义（见 `docs/03`）。

---

## 8. 演示库（`fixtures/demo/comics` 不在仓库里）

`fixtures/demo/comics/` 是 **gitignore** 的，换机器后不存在。三种选择：

1. **自己生成**（需要 Pillow，只装在本目录）：

   ```bash
   cd apps
   python3 -m venv .venv && .venv/bin/pip install pillow
   .venv/bin/python demo/make-demo-library.py     # → fixtures/demo/comics（8 系列 / 28 部 / 含 ComicInfo.xml）
   ./scripts/run.sh fixtures/demo/comics
   ```

2. **用自己的库**：`./scripts/run.sh /path/to/你的库`（目录里没有 `.kwcomic` 时会当新建库并首扫）。
3. **只用阅读器**：`./scripts/run.sh reader /path/to/任意.cbz`，不依赖书库。

---

## 9. 装完后的自检清单

```bash
cd apps

# 1. Skia 是唯一编入的渲染后端（应只有 i-slint-renderer-skia，没有 femtovg）
./scripts/run.sh tree -p comic-suite-desktop -e features | grep -E "i-slint-renderer-(skia|femtovg)" | sort -u

# 2. Skia 预编译静态库已就位
ls -lh target/debug/build/skia-bindings-*/out/skia/libskia.a

# 3. 构建通过 + 两个二进制产出
./scripts/run.sh build && ls -lh target/debug/comic-library target/debug/comic-reader

# 4. 质量门禁全绿
./scripts/run.sh clippy --all-targets && ./scripts/run.sh fmt -- --check

# 5. 真跑一次：窗口出现 + 日志有「渲染后端：winit + skia」
./scripts/run.sh reader "fixtures/demo/comics/光年之外/光年之外 001.cbz" &
sleep 5 && tail -5 target/app.log
```

补充：

- **应用起不来又没报错**：先看 `target/app.log`。如果日志里没有「渲染后端：winit + skia」，
  说明卡在后端选择——此时进程会**直接退出**（`main.rs` 用 `renderer_name("skia")` 强制选择，
  失败即返回错误，不静默降级到别的渲染器）。
- **截图做视觉检查**（建议用 `.app`）：

  ```bash
  clang -framework CoreGraphics -framework CoreFoundation -O2 tools/window-id.c -o /tmp/window-id
  /tmp/window-id "Slint 漫画阅读器"                 # 打印 窗口号 + 尺寸
  screencapture -x -o -l <窗口号> /tmp/shot.png     # 只截该窗口（需要「屏幕录制」权限）
  ```

  裸二进制（`target/debug/comic-reader`）不会出现在 macOS 的应用/辅助功能列表里，
  要做 UI 自动化或窗口截图请用 `./scripts/bundle.sh` 产出的 `.app`。

---

## 10. 网络受限时的三处换源

### 10.1 rustup（下载工具链）

```bash
export RUSTUP_DIST_SERVER=https://<镜像地址>
export RUSTUP_UPDATE_ROOT=https://<镜像地址>/rustup
./scripts/setup-toolchain.sh
```

### 10.2 crates.io（拉依赖）

⚠️ 本 POC 的 `CARGO_HOME` 在 `.toolchain/cargo`，所以
**写在 `~/.cargo/config.toml` 的镜像不会被读取**，必须写到
`.toolchain/cargo/config.toml`（示例，按需替换镜像地址）：

```toml
[source.crates-io]
replace-with = "mirror"

[source.mirror]
registry = "sparse+https://rsproxy.cn/index/"

[registries.mirror]
index = "sparse+https://rsproxy.cn/index/"

[net]
git-fetch-with-cli = true
```

### 10.3 Skia 预编译包（访问不了 GitHub releases 时）

`skia-bindings` 默认尝试下载匹配的预编译包（`binary-cache` feature，默认开启）；
下载失败会**退化成从源码编译 Skia**（需要 Python + GN + ninja，耗时几十分钟以上，不推荐）。
离线/内网环境的做法是先在有网机器上取到 `skia-binaries` 的 tar.gz，然后：

```bash
export SKIA_BINARIES_URL='file:///绝对路径/skia-binaries-<...>.tar.gz'
./scripts/run.sh build
```

（`file://` 前缀支持本地文件；详见 skia-bindings README 的
「Prebuilt Binaries in an Offline Environment」。该变量也可指向自建 HTTP 镜像。）

**本机现状（2026-10-03）**：默认下载会报 `curl: (16) Error in the HTTP2 framing layer`，
已把包缓存在 `.toolchain/skia-binaries-0.153.3.tar.gz`（gitignore），`scripts/run.sh` 检测到它会
自动导出 `SKIA_BINARIES_URL=file://…`，无需手动设置；想换回在线下载就删掉那个 tar.gz。

---

## 11. 排障

| 症状 | 原因 | 处理 |
|---|---|---|
| `cargo: command not found` | 没走 `run.sh`，系统里没有 Rust | 用 `./scripts/run.sh …`，或手动导出 `RUSTUP_HOME`/`CARGO_HOME`/`PATH` |
| `./scripts/run.sh clippy` 报 `cargo-clippy is not installed` | minimal profile 不含该组件 | 重新跑 `./scripts/setup-toolchain.sh`（已含补装），或 `.toolchain/cargo/bin/rustup component add clippy rustfmt` |
| `target/app.log` 是空的 | `CS_LOG` 被设成 `off`，或应用没走到日志初始化 | 确认启动走 `./scripts/run.sh`；`CS_LOG=debug` 重试 |
| 构建卡在 `skia-bindings` 很久，或报缺 python/ninja | 预编译包下载失败，退化成源码编译 | 见 §10.3 设 `SKIA_BINARIES_URL`，或先修好到 GitHub 的网络 |
| 链接报找不到 `skia` 之类的符号/库 | 预编译包与架构/特性不匹配，或 `target/` 被清了一半 | `./scripts/run.sh clean && ./scripts/run.sh build`；仍失败则删 `target/debug/build/skia-bindings-*` 后重试 |
| 应用启动即退出、日志停在「渲染后端」之前 | Skia 后端不可用（feature 被裁掉，或 `SLINT_BACKEND` 被改） | 检查 `SLINT_BACKEND`；`./scripts/run.sh tree -p comic-suite-desktop -e features \| grep renderer-skia` |
| 窗口发黑 / 局部不刷新 | 已知问题：**运行时整窗换主题**在 macOS + Skia 下有局部不重绘（`docs/12` R2） | 主题用启动参数（`--light` / `POC_THEME=light`）；其它渲染路径正常 |
| `.app` 双击没反应 | `open` 传参要用 `--args`；或路径不是绝对路径 | `open target/KWComicReader.app --args /绝对路径/漫画.cbz` |
| 书库「打开阅读器」提示找不到可执行文件 | 阅读器二进制没构建，或不在候选路径 | `./scripts/run.sh build`；必要时 `CS_READER_BIN=$PWD/target/debug/comic-reader` |
| 截图失败（`could not create image from window`） | 终端没有「屏幕录制」权限 | 系统设置 → 隐私与安全性 → 屏幕录制 勾选终端；或改用 `-R x,y,w,h` 区域截图 |
| 中文显示成方框 | 目标机器缺中文字体（极少见） | 安装任一中文字体；界面默认字体是 `Hiragino Sans GB`（各窗口的 `default-font-family`，换字体原因见 `docs/07` §6） |

---

## 12. 给接手 AI 代理的工作约定

> 接手前请按 `docs/README.md` 的阅读顺序加载：`11`（迁移方案）→ `12`（差距与任务 ID）→ 本文档 →
> `README.md`（原型现状）。**任务来源与验收口径以 `12` 为准。**

1. **工作范围就是 `apps/`**：不要改主仓库的 `Cargo.toml` / `Cargo.lock` / workspace 成员
   （与核心 crate 同一个 workspace）；核心 crate 的改动按 `docs/10` 的流程走——
   原型的目标是"核心一行不改"。确有必要时，先写进 `docs/12` 的风险项并说明理由。
2. **不要用系统级工具链**：所有 `cargo` 命令走 `./scripts/run.sh`，依赖只装在 `apps/` 内。
3. **改完必须跑三件套**：`./scripts/run.sh fmt && ./scripts/run.sh clippy --all-targets && ./scripts/run.sh build`。
   自己写的模块（`src/{common.rs,library/*,reader/*}`）禁止 `unwrap/expect/panic`；
   Slint 生成的代码在 crate 级 `allow` 里放行。
4. **验证要"看得见"**：UI 改动用 `./scripts/bundle.sh` + `screencapture -l`（§9）截图确认，别只看编译通过；
   数据层改动请查 `library.db` / `reader-state.db` 的实际行。
5. **日志优先**：行为不符预期先 `tail -f target/app.log`（默认 debug 级，渲染路径有详细日志：
   提交渲染任务 / 命中缓存 / 预取结果 等）。
6. **文档要同步**：功能对照与缺口在 `docs/12-slint-gap-analysis.md`（含 P0–P3 任务 ID）；
   完成一项就更新对应状态列，并同步 `README.md` 的"已实现 / 已知限制"。
7. **提交前**：`git status` 应只看到 `apps/` 与 `docs/` 的改动；不要提交 `.toolchain/`、`target/`、
   `fixtures/demo/comics/`（都已在 `.gitignore` 里）。

---

## 13. 卸载 / 重置

| 想做什么 | 命令 |
|---|---|
| 只清构建产物（保留工具链） | `cd apps && ./scripts/run.sh clean` |
| 重置工具链与依赖缓存 | `rm -rf .toolchain && ./scripts/setup-toolchain.sh` |
| 完全回退（不再需要原型） | `rm -rf apps` |
| 清理演示库在注册表里的记录 | 编辑 `~/Library/Application Support/KWComic/library/libraries.json`，删掉对应条目 |

---

## 附录：上一台机器的实际安装记录（对照用）

| 项 | 实际值 |
|---|---|
| 系统 | macOS 15.8（24H23），arm64 |
| Rust | 1.95.0（`rust-toolchain.toml` 固定），组件 clippy + rustfmt |
| Slint | 1.18.1（feature：`std`、`backend-winit`、`renderer-skia`、`compat-1-2`、`accessibility`、`image-default-formats`） |
| skia-safe / skia-bindings | 0.153.3（预编译 `libskia.a` ≈13 MB ×2，feature `gl`） |
| `.toolchain` 占用 | 约 1.1 GB |
| `target` 占用 | 约 5 GB（debug，含两个 `.app`） |
| 首次构建耗时 | 约 10–20 分钟（含 Skia 下载与链接） |
| 增量构建 | 5–10 秒 |
| 验证结果 | `clippy --all-targets`、`fmt --check` 通过；书库 28 部首扫、阅读器单页/双页/连续、进度回写书库均通过（详见 `docs/12` §7） |
