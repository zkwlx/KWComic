# 开发环境与常用命令

> 面向开发者与 AI 代理：本文件是动手前的操作手册。需求与设计见 `01`–`07`，任务见 `08`。
>
> **注意**：本文件写的是 **Tauri 版**（`rust/` + `web/`）的环境。要开发 Slint 原型（`slint-poc/`），
> 它自带一套"只装在项目目录内"的工具链，请直接看 [`13-slint-dev-setup.md`](./13-slint-dev-setup.md)：
> 那台机器不需要装 Node/pnpm，也不建议用系统级 Rust。

---

## 1. 环境要求

| 组件 | 版本 | 检查命令 |
|---|---|---|
| macOS | 13+（开发机为 26.x） | `sw_vers` |
| Rust | 1.95.0（`rust-toolchain.toml` 固定） | `cargo --version` |
| Node.js | ≥ 23 | `node -v` |
| pnpm | 11.x（`packageManager` 固定） | `pnpm -v` |
| Xcode Command Line Tools | 必需（含 clang、codesign） | `xcode-select -p` |

可选项：

- **完整 Xcode**：公证、Instruments 性能分析、图形化调试时需要（见 `09` 第 5 节）。
- **ImageMagick**：生成大体积测试 fixtures（`scripts/make-fixtures.sh`，M1 提供）。

安装 Rust（若缺失）：

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

### 1.1 安装 pnpm（三选一）

`pnpm` 是仓库唯一的包管理器（`packageManager: pnpm@11.19.0`）。如果终端提示 `zsh: command not found: pnpm`，任选一种：

```bash
brew install pnpm            # 推荐：Homebrew 管理
corepack enable pnpm         # 用 Node 自带的 corepack（需要 /opt/homebrew/bin 可写）
npm install -g pnpm          # 全局 npm 安装
```

装好后 `pnpm -v` 应输出 `11.x`。

**不想装 pnpm？** 直接跑仓库自带的启动脚本（只用 Node + corepack + Rust）：

```bash
./scripts/dev-reader.sh
```

该脚本会自己补齐 PATH、启动 Vite 开发服务器、再拉起 Tauri；`Ctrl-C` 一起退出。

---

## 2. 首次初始化

```bash
cd comic-suite
pnpm install            # 安装前端与 Tauri CLI 依赖
./scripts/gen-ipc.sh    # 生成 web/packages/ipc/generated/*.ts
```

`gen-ipc.sh` 从 Rust DTO 生成 TypeScript 类型；任何 DTO 改动后都必须重新运行（CI 会检查漂移）。

---

## 3. 日常开发

### 3.1 运行桌面应用

```bash
pnpm dev:reader     # Comic Reader（tauri dev，自动启动 Vite dev server 5273）
pnpm dev:library    # Comic Library（Vite dev server 5274）
```

不装 pnpm 也能跑（脚本自带 PATH 与 Vite 兜底）：

```bash
./scripts/dev-reader.sh     # 阅读器
./scripts/dev-library.sh    # 书库管理
```

**两种运行方式（重要：决定“双击打开”是否会白屏）**

| 方式 | 命令 | 特点 |
|---|---|---|
| 开发模式 | `pnpm dev:reader` / `pnpm dev:library` | 前端走 Vite（5273/5274），改了代码即时生效 |
| 独立运行（推荐日常用） | `./scripts/build-apps.sh` 然后直接跑 `./target/debug/comic-library` | 前端打包进二进制，**不依赖开发服务器** |

⚠️ 常见白屏：只跑 `pnpm dev:library` 时，书库"双击封面"会启动 `target/debug/comic-reader`；
如果那个二进制是 `tauri dev` 产物（指向 `http://localhost:5273`），而 5273 上没有开发服务器，
新窗口就会白屏。两种解决办法：
1. `./scripts/dev-library.sh` —— 脚本会**同时**启动阅读器的 Vite（5273）与书库的（5274）；
2. `./scripts/build-apps.sh` —— 把两个应用都构建成独立版本，之后不需要任何开发服务器。

**两个应用长什么样（别搞混）**

| | Comic Reader（阅读器） | Comic Library（书库管理） |
|---|---|---|
| 窗口标题 | `Comic Reader` | `Comic Library` |
| 布局 | 沉浸式：只有顶部一组工具栏 + 满屏页面区，无侧栏 | 三栏：左侧分类/标签/列表/文件夹，中间封面网格，右侧信息面板 |
| 首次打开 | 显示"还没有打开漫画"卡片，拖 zip 进去即读 | 显示"还没有库"卡片 + 封面网格骨架，库功能在 M3 落地 |
| 端口 | 5273 | 5274 |

Tauri 首次构建需要编译 WebKit 绑定等依赖，约 3–8 分钟；之后增量构建在秒级。

### 3.2 只在浏览器里开发 UI（无需 Tauri）

```bash
VITE_IPC_MOCK=1 pnpm --dir web/packages/reader-app dev
```

mock 后端由 `web/packages/ipc/src/mock.ts` 提供，覆盖 app_info / ping / settings / openComic。

### 3.3 构建应用

```bash
pnpm build:reader             # 打包 .app 与 .dmg（需要签名配置，见 docs/09）
pnpm --dir rust/apps/reader build:debug   # 快速构建（debug、不打包）
```

产物：`target/debug/comic-reader`、`target/debug/comic-library`（`build:debug`）
或 `rust/apps/reader/target/release/bundle/…`（完整打包）。

### 3.4 启动库服务器与手机 WebUI（M7）

手机浏览器看书走「桌面端配置 → 服务器进程 → 手机配对」三步：

```bash
cd comic-suite
pnpm --dir web/packages/web-ui build          # 先构建 WebUI（服务器会托管 dist/）
cargo run -p comic-server -- /path/to/漫画库   # 不传路径时用注册表里最近打开的库
```

启动后终端会打印：

```
Comic Library Server 正在监听 http://127.0.0.1:8737（库：/path/to/漫画库）
配对码：482913（在浏览器里打开服务地址后输入）
```

手机要访问时，先在书库应用的右侧信息面板「服务器（手机阅读）」里把**监听地址改成 `0.0.0.0`**
（默认 `127.0.0.1` 只允许本机），保存后重启 `comic-server`，再扫面板里的二维码（或用面板显示
`http://<局域网IP>:8737/` 打开），输入终端里的配对码即可。设置项：
`serverBind` / `serverPort` / `serverPairingRequired`（仅本机调试可关掉配对）。

WebUI 也可以单独开发调试：`pnpm --dir web/packages/web-ui dev`（端口 5275），
在 URL 后面加 `?server=http://127.0.0.1:8737` 指向服务器。

---

## 4. 质量门禁（提交前必须全绿）

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

pnpm -r lint
pnpm -r typecheck
pnpm -r test
pnpm i18n:check   # 硬编码中文基线只降不升（见 docs/07 第 7 节）

./scripts/gen-ipc.sh && git diff --exit-code -- web/packages/ipc/generated
```

---

## 5. 运行期文件位置

| 内容 | 路径 |
|---|---|
| 应用数据（设置、独立阅读状态） | `~/Library/Application Support/ComicSuite/` |
| 日志 | `~/Library/Application Support/ComicSuite/logs/{reader,library}.log.<日期>` |
| 应用缓存 | `~/Library/Caches/ComicSuite/` |
| 库数据（每个库根目录下） | `<库根>/.comiclibrarian/`（M3 起） |

排障常用：

```bash
tail -f "$HOME/Library/Application Support/ComicSuite/logs/reader.log.$(date +%F)"
```

---

## 6. 常见问题

| 现象 | 原因 / 处理 |
|---|---|
| `pnpm dev:reader` 报端口占用 | Vite 使用固定端口 5273/5274（`strictPort`），先结束占用进程 |
| `zsh: command not found: pnpm` | pnpm 未安装（见 1.1 节）：`brew install pnpm`，或改用 `./scripts/dev-reader.sh` |
| `failed to run 'cargo metadata'` | 脚本/终端 PATH 缺少 `~/.cargo/bin`；`./scripts/dev-reader.sh` 已自动补齐 |
| `cargo build` 卡在下载依赖 | 首次需要下载 WebKit 相关 crate；保持网络，后续走缓存 |
| `gen-ipc.sh` 后 git diff 不为空 | DTO 改了但没提交生成文件；提交 `web/packages/ipc/generated/` |
| 前端报 `Cannot find name 'T'` 之类类型错误 | 检查 `web/packages/*/tsconfig.json` 是否继承了 `tsconfig.base.json` |
| 应用启动即退出 | 看日志文件；`cargo run -p comic-reader` 可看到 stderr |
| 想确认窗口是否真的渲染 | 开发构建的日志里有 `前端已连接（app_info）` 与 `comic:// 请求` 两条记录 |

---

## 7. 当前里程碑状态

见 `08-roadmap-and-tasks.md`。M0（工程骨架）已完成；下一步 M1（格式与图像底座，`crates/archive` + `crates/imaging`）。
