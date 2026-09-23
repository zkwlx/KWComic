#!/usr/bin/env bash
# 生成前端使用的 TypeScript 类型（见 docs/02 第 4.2 节）。
#
# 用法：
#   ./scripts/gen-ipc.sh            # 生成
#   CI 中：./scripts/gen-ipc.sh && git diff --exit-code   # 检查类型漂移
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# ts-rs 通过环境变量决定输出目录；.cargo/config.toml 已配置为 web/packages/ipc/generated
export TS_RS_EXPORT_DIR="${TS_RS_EXPORT_DIR:-$ROOT/web/packages/ipc/generated}"
export TS_RS_LARGE_INT="${TS_RS_LARGE_INT:-number}"

mkdir -p "$TS_RS_EXPORT_DIR"

echo "→ 导出 TypeScript 类型到 $TS_RS_EXPORT_DIR"
cargo run --quiet -p comic-ipc --bin export-ipc

echo "→ 完成"
