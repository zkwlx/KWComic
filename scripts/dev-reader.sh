#!/usr/bin/env bash
# 启动阅读器（开发模式），不要求全局安装 pnpm：
#   1) 优先使用 pnpm；2) 退回 corepack pnpm；3) 再退回本地 node_modules 里的 vite
#
# 用法：./scripts/dev-reader.sh
set -euo pipefail

# 不依赖调用者的 PATH：补齐 rustup 与 Homebrew 的默认位置
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_DIR="$ROOT/rust/apps/reader"
WEB_DIR="$ROOT/web/packages/reader-app"
PORT=5273

VITE_PID=""
cleanup() {
  if [[ -n "$VITE_PID" ]] && kill -0 "$VITE_PID" 2>/dev/null; then
    kill "$VITE_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT

echo "→ 启动前端开发服务器（端口 ${PORT}）"
if command -v pnpm >/dev/null 2>&1; then
  (cd "$ROOT" && pnpm --dir "$WEB_DIR" dev) &
elif command -v corepack >/dev/null 2>&1; then
  (cd "$WEB_DIR" && corepack pnpm dev) &
else
  if [[ ! -f "$WEB_DIR/node_modules/vite/bin/vite.js" ]]; then
    echo "✗ 找不到本地 vite；请先安装依赖：" >&2
    echo "    brew install pnpm && pnpm install" >&2
    exit 1
  fi
  (cd "$WEB_DIR" && node node_modules/vite/bin/vite.js) &
fi
VITE_PID=$!

for _ in $(seq 1 60); do
  if curl -sf "http://localhost:$PORT/" >/dev/null 2>&1; then
    break
  fi
  sleep 0.5
done
if ! curl -sf "http://localhost:$PORT/" >/dev/null 2>&1; then
  echo "✗ 前端开发服务器未能在 30 秒内就绪" >&2
  exit 1
fi
echo "→ 前端就绪，启动 Tauri（Ctrl-C 退出）"

TAURI_BIN="$APP_DIR/node_modules/.bin/tauri"
if [[ ! -x "$TAURI_BIN" ]]; then
  echo "→ 未找到本地 Tauri CLI，改用 cargo 直接运行"
  (cd "$APP_DIR" && cargo run)
else
  # beforeDevCommand 留空：Vite 已由本脚本启动
  (cd "$APP_DIR" && "$TAURI_BIN" dev --config '{"build":{"beforeDevCommand":""}}')
fi
