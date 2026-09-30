#!/bin/bash
# 应用级性能基线（GAP-P3-3 / docs/11 §10.4）：release 构建 + N 次真机采样 + 汇总。
#
#   ./scripts/perf.sh [次数=5]       # 每次跑阅读器与书库的 --perf-probe（各自自动退出）
#
# 环境变量（测量真实规模时用；默认是 fixtures/demo 的演示库副本）：
#   CS_PERF_LIBRARY=<目录>   # 用它当库根（就地打开，不再复制演示库）
#   CS_PERF_COMIC=<文件>     # 阅读器打开的文件（默认演示库第一部）
#   CS_PERF_MODE=<模式>      # 阅读器启动模式：single / double / continuous / tile
#
# 产物：
#   bench-results/p3-3-app-<时间戳>.raw.txt   # 原始 PERF 行（stdout 原样）
#   bench-results/p3-3-app-<时间戳>.json      # 中位数/p95 汇总 + 机器信息
#
# 口径与限制见 crates/app/src/common/perf.rs 的模块注释（不测合成器帧时间）。
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
runs="${1:-5}"
stamp="$(date +%Y%m%d-%H%M%S)"
raw="$root/bench-results/p3-3-app-$stamp.raw.txt"
report="$root/bench-results/p3-3-app-$stamp.json"

echo "→ release 构建"
"$root/scripts/run.sh" build --release -p comic-library -p comic-reader

if [ ! -d "$root/fixtures/demo/comics" ]; then
    echo "→ 生成演示库（fixtures/demo/make-demo-library.py）"
    python3 "$root/fixtures/demo/make-demo-library.py"
fi

# 探针跑在沙盒 HOME 里：不动真实设置/状态库；库是演示库的副本
sandbox="$(mktemp -d /tmp/comic-suite-perf.XXXX)"
trap 'rm -rf "$sandbox"' EXIT
mkdir -p "$sandbox/Library/Application Support/ComicSuite"
if [ -n "${CS_PERF_LIBRARY:-}" ]; then
    # 真实规模的库（fixtures/make-perf-library.py 生成的 /tmp 夹具）：就地测，不复制
    library_root="$CS_PERF_LIBRARY"
    echo "→ 用真实库：$library_root"
else
    cp -R "$root/fixtures/demo/comics" "$sandbox/lib"
    library_root="$sandbox/lib"
fi
comic="${CS_PERF_COMIC:-$library_root/光年之外/光年之外 001.cbz}"
if [ ! -f "$comic" ]; then
    comic="$(find "$library_root" -type f \( -name '*.cbz' -o -name '*.epub' \) | head -1)"
fi
mode_args=()
if [ -n "${CS_PERF_MODE:-}" ]; then
    mode_args=(--mode "$CS_PERF_MODE")
fi

echo "→ 采样 $runs 轮（阅读器 + 书库；原始输出：${raw}）"
: > "$raw"
for round in $(seq 1 "$runs"); do
    echo "  第 $round/$runs 轮：阅读器"
    HOME="$sandbox" "$root/target/release/comic-reader" "$comic" ${mode_args[@]+"${mode_args[@]}"} --perf-probe --windowed >> "$raw"
    echo "  第 $round/$runs 轮：书库"
    HOME="$sandbox" "$root/target/release/comic-library" "$library_root" --perf-probe --windowed >> "$raw"
done

machine_args=(
    --machine "model=$(sysctl -n hw.model)"
    --machine "cpu=$(sysctl -n machdep.cpu.brand_string)"
    --machine "macos=$(sw_vers -productVersion)"
    --machine "power=$(pmset -g ps | head -1 | sed 's/.*: //')"
    --label "Slint + Skia release；库=${CS_PERF_LIBRARY:-演示库(28 部)}；模式=${CS_PERF_MODE:-默认}；$runs 次采样的中位数"
)
echo "→ 汇总"
# 汇总 JSON 写文件；人读的表由 perf_summary.py 打到 stderr
python3 "$root/scripts/perf_summary.py" "$raw" "${machine_args[@]}" > "$report"
echo
echo "完成："
echo "  原始：$raw"
echo "  汇总：$report"
