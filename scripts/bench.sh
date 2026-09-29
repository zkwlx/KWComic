#!/bin/bash
# 性能基线（GAP-P3-3 / docs/11 §10.4）：criterion 覆盖 imaging（render/encoding）与
# library（query/scan）。完整默认采样很慢（图像基准单轮就要数十分钟），因此：
#
#   ./scripts/bench.sh            # 有界模式（criterion --quick：10 样本，几分钟）
#   ./scripts/bench.sh --full     # 正式基线（criterion 默认采样，建议后台跑）
#
# 控制台输出同时存到 bench-results/p3-3-<时间戳>.txt；criterion 自己的 HTML/JSON
# 报告在 target/criterion/。应用级指标（冷启动/冷页/连翻/滚动/缩放/内存）见 docs/11 §10.4，
# 需要真机探针，另行记录。
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mode="--quick"
if [ "${1:-}" = "--full" ]; then
    mode=""
fi
stamp="$(date +%Y%m%d-%H%M%S)"
out="$root/bench-results/p3-3-$stamp.txt"
echo "→ 运行基准（$([ -n "$mode" ] && echo '有界 --quick' || echo '默认采样 --full')），输出：$out"
if [ -n "$mode" ]; then
    # 两个 crate 的 [lib] 都设了 bench = false：只跑 criterion 目标，
    # 否则 cargo 会把库目标也当基准跑，而 libtest 不认识 criterion 的 --quick
    "$root/scripts/run.sh" bench -p comic-imaging -p comic-library-core -- "$mode" 2>&1 | tee "$out"
else
    "$root/scripts/run.sh" bench -p comic-imaging -p comic-library-core 2>&1 | tee "$out"
fi
echo "→ 完成。criterion 报告：$root/target/criterion/"
