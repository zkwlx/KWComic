#!/bin/bash
# 用仓库自带的本地工具链（`.toolchain/`）运行/构建整个 workspace，
# 不依赖系统里的 Rust，也不污染 ~/.cargo。
#   ./scripts/run.sh                          # 跑书库（空状态，从界面里选库）
#   ./scripts/run.sh fixtures/demo/comics     # 跑书库并打开指定目录（没有 .comiclibrarian 时建库并首扫）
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
# 渲染后端固定 Skia（见 apps/src/main.rs 的 BackendSelector）
export SLINT_BACKEND="${SLINT_BACKEND:-winit-skia}"

if [ ! -x "$CARGO_HOME/bin/cargo" ]; then
    echo "本地工具链缺失：请先运行 ./scripts/setup-toolchain.sh" >&2
    exit 1
fi

cd "$root"
if [ "${1:-}" = "reader" ]; then
    shift
    exec cargo run --quiet -p comic-library-slint --bin comic-reader -- "$@"
fi
case "${1:-}" in
    build|check|clippy|fmt|test|doc|clean|update|tree|metadata|fetch|search|add|remove)
        exec cargo "$@"
        ;;
    *)
        exec cargo run --quiet -p comic-library-slint --bin comic-library-slint -- "$@"
        ;;
esac
