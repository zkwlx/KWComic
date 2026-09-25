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
