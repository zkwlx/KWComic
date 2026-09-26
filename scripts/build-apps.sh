#!/usr/bin/env bash
# 把两个应用构建成可直接运行的版本（前端打包进二进制，不依赖 Vite 开发服务器）。
#
# 用途：书库的“双击用阅读器打开”会启动同目录的 comic-reader；
# 如果那个二进制是 `tauri dev` 产物，它会去连 http://localhost:5273，开发服务器没开就白屏。
# 跑一次本脚本后，target/debug 下的两个二进制都能独立运行。
#
# 用法：./scripts/build-apps.sh
set -euo pipefail

export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

echo "→ 构建阅读器（embedded 前端）"
pnpm --dir rust/apps/reader build:debug
echo "→ 构建书库（embedded 前端）"
pnpm --dir rust/apps/library build:debug

echo
echo "完成。两个应用可直接运行："
echo "  ./target/debug/comic-library             # 书库（双击封面会用下面的阅读器打开）"
echo "  ./target/debug/comic-reader <漫画路径>    # 阅读器"
