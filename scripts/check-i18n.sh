#!/bin/bash
# i18n 门禁（docs/07 §7 / docs/12 GAP-P2-4）：只降不升，见 scripts/i18n_check.py 的说明。
#
#   ./scripts/check-i18n.sh            # 检查
#   ./scripts/check-i18n.sh --update   # 迁移掉一批文案后下调基线
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
exec python3 "$root/scripts/i18n_check.py" "$@"
