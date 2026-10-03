#!/bin/bash
# 用仓库自带的本地工具链（`.toolchain/`）运行/构建整个 workspace，
# 不依赖系统里的 Rust，也不污染 ~/.cargo。
#   ./scripts/run.sh                          # 跑书库（空状态，从界面里选库）
#   ./scripts/run.sh fixtures/demo/comics     # 跑书库并打开指定目录（没有 .kwcomic 时建库并首扫）
#   ./scripts/run.sh reader <漫画>             # 跑阅读器并打开指定漫画
#   ./scripts/run.sh build                    # 只构建（cargo 参数原样透传）
#   ./scripts/run.sh clippy --all-targets     # 静态检查
#   ./scripts/run.sh test                     # 全 workspace 测试（含两个集成用例文件）
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export RUSTUP_HOME="$root/.toolchain/rustup"
export CARGO_HOME="$root/.toolchain/cargo"
export PATH="$CARGO_HOME/bin:$PATH"
# 构建产物与缓存固定在仓库根（合并 workspace 后只有一份 target/）
export CARGO_TARGET_DIR="$root/target"
# 渲染后端固定 Skia（见 crates/app/src/main.rs 的 BackendSelector）
export SLINT_BACKEND="${SLINT_BACKEND:-winit-skia}"
# Skia 预编译包：默认从 GitHub releases 下载，本机网络常在 HTTP/2 framing 上被中断
# （curl error 16）→ 退化成源码编译（需要 GN/ninja，几十分钟）。若本地缓存了 tar.gz
# 就优先用它（docs/13 §10.3；包里没有这个文件时保持原行为）。
if [ -z "${SKIA_BINARIES_URL:-}" ] && [ -f "$root/.toolchain/skia-binaries-0.153.3.tar.gz" ]; then
    export SKIA_BINARIES_URL="file://$root/.toolchain/skia-binaries-0.153.3.tar.gz"
fi

if [ ! -x "$CARGO_HOME/bin/cargo" ]; then
    echo "本地工具链缺失：请先运行 ./scripts/setup-toolchain.sh" >&2
    exit 1
fi

cd "$root"
if [ "${1:-}" = "reader" ]; then
    shift
    exec cargo run --quiet -p comic-reader --bin comic-reader -- "$@"
fi
case "${1:-}" in
    build|check|clippy|fmt|test|bench|doc|clean|update|tree|metadata|fetch|search|add|remove)
        exec cargo "$@"
        ;;
    *)
        exec cargo run --quiet -p comic-library --bin comic-library -- "$@"
        ;;
esac
