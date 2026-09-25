# Changelog

本文件记录**用户可见的行为变更**（工具链改动、内部重构不记）。格式：`## 日期 — 主题`，含根因 / 实现 / 验证。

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
