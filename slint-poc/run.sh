#!/bin/bash
# 用 POC 自带的本地工具链运行/构建（不依赖系统里的 Rust，也不污染 ~/.cargo）。
#   ./run.sh                  # 直接运行（空状态，从界面里选库）
#   ./run.sh demo/comics      # 运行并打开指定目录（没有 .comiclibrarian 时会建库并首扫）
#   ./run.sh reader <漫画>     # 运行阅读器并打开指定漫画
#   ./run.sh build            # 只构建
#   ./run.sh clippy           # 静态检查
set -euo pipefail

poc_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export RUSTUP_HOME="$poc_dir/.toolchain/rustup"
export CARGO_HOME="$poc_dir/.toolchain/cargo"
export PATH="$CARGO_HOME/bin:$PATH"
# 构建产物与缓存也留在本目录（默认就是本目录的 target/，这里显式写死避免外部环境变量影响）
export CARGO_TARGET_DIR="$poc_dir/target"
# 渲染后端固定 Skia（见 src/main.rs 的 BackendSelector）
export SLINT_BACKEND="${SLINT_BACKEND:-winit-skia}"

if [ ! -x "$CARGO_HOME/bin/cargo" ]; then
    echo "本地工具链缺失：请先运行 ./setup-toolchain.sh" >&2
    exit 1
fi

cd "$poc_dir"
if [ "${1:-}" = "reader" ]; then
    shift
    exec cargo run --quiet --bin comic-reader -- "$@"
fi
case "${1:-}" in
    build|check|clippy|fmt|test|doc|clean|update|tree|metadata|fetch|search|add|remove)
        exec cargo "$@"
        ;;
    *)
        exec cargo run --quiet -- "$@"
        ;;
esac
