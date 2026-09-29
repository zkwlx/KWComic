#!/bin/bash
# 安装本仓库专用、且**只装在仓库根**的 Rust 工具链：
#   .toolchain/rustup  — rustup 的 toolchain 目录
#   .toolchain/cargo   — cargo 的 registry/缓存目录
#
# 不写 ~/.cargo、不写 ~/.rustup、不改 PATH（run.sh 会自己设好环境变量）。
# 想彻底回退：删掉 .toolchain/ 与 target/ 即可（都是本地产物，不进 git）。
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
toolchain="$root/.toolchain"
rustup_home="$toolchain/rustup"
cargo_home="$toolchain/cargo"
channel="$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$root/rust-toolchain.toml")"
channel="${channel:-1.95.0}"

mkdir -p "$toolchain"
if [ ! -x "$cargo_home/bin/cargo" ]; then
    # 下载地址可覆盖：国内网络可先 export RUSTUP_UPDATE_ROOT=https://<镜像>/rustup
    update_root="${RUSTUP_UPDATE_ROOT:-https://static.rust-lang.org/rustup}"
    # 注意 uname -m 在 Apple Silicon 上是 arm64，而 rustup 的路径用 aarch64
    case "$(uname -m)" in
        arm64|aarch64) host_triple="aarch64-apple-darwin" ;;
        x86_64) host_triple="x86_64-apple-darwin" ;;
        *) host_triple="$(uname -m)-apple-darwin" ;;
    esac
    rustup_url="${POC_RUSTUP_INIT_URL:-$update_root/dist/$host_triple/rustup-init}"
    echo "→ 下载 rustup-init（仅一次，放在 $toolchain/rustup-init）"
    echo "  $rustup_url"
    curl --proto '=https' --tlsv1.2 -sSfL "$rustup_url" -o "$toolchain/rustup-init"
    chmod +x "$toolchain/rustup-init"
    echo "→ 安装 Rust $channel 到 $toolchain"
    RUSTUP_HOME="$rustup_home" CARGO_HOME="$cargo_home" \
        "$toolchain/rustup-init" -y --no-modify-path --default-toolchain "$channel" --profile minimal
fi

export RUSTUP_HOME="$rustup_home"
export CARGO_HOME="$cargo_home"
export PATH="$cargo_home/bin:$PATH"

# clippy / rustfmt：`./scripts/run.sh clippy` 与 `./scripts/run.sh fmt` 需要（minimal profile 不带）
if ! "$cargo_home/bin/cargo" clippy --version >/dev/null 2>&1; then
    echo "→ 补装 clippy / rustfmt 组件"
    "$cargo_home/bin/rustup" component add clippy rustfmt
fi

cd "$root"
echo "→ 工具链就绪：$(cargo --version)"
echo "→ 组件：$(cargo clippy --version 2>/dev/null || echo 'clippy 缺失') / $(cargo fmt --version 2>/dev/null || echo 'rustfmt 缺失')"
echo "→ 预取依赖（含 Skia 预编译二进制，下载到 ./target 下）"
cargo fetch
echo
echo "完成。接着运行：./scripts/run.sh            # 空状态启动"
echo "             ./scripts/run.sh fixtures/fixtures/demo/comics  # 用演示库启动（首次会建库+扫描）"
