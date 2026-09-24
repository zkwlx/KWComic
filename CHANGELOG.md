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
