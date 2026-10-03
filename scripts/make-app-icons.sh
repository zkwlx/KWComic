#!/bin/bash
# 从图标源文件生成应用图标 PNG（1024×1024、透明底、含 macOS 图标网格留白）：
#
#   assets/icon-concepts/05-minimal-ink/minimal-ink-{library,reader}.svg
#     → assets/app-icon-{library,reader}.png
#
# 打包（scripts/package.sh 转 .icns）与书库「关于」对话框都用这两张；
# 改图标只需改 SVG，然后重跑本脚本。
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

for kind in library reader; do
    svg="$root/assets/icon-concepts/05-minimal-ink/minimal-ink-$kind.svg"
    out="$root/assets/app-icon-$kind.png"
    if [ ! -f "$svg" ]; then
        echo "缺少图标源文件：$svg" >&2
        exit 1
    fi

    thumb_dir="$(mktemp -d)"
    qlmanage -t -s 1024 -o "$thumb_dir" "$svg" >/dev/null 2>&1
    mv "$thumb_dir/$(basename "$svg").png" "$out"

    width="$(sips -g pixelWidth "$out" | sed -n 's/^ *pixelWidth: //p')"
    height="$(sips -g pixelHeight "$out" | sed -n 's/^ *pixelHeight: //p')"
    alpha="$(sips -g hasAlpha "$out" | sed -n 's/^ *hasAlpha: //p')"
    if [ "$width" != "1024" ] || [ "$height" != "1024" ] || [ "$alpha" != "yes" ]; then
        echo "生成结果不符合预期（${width}×${height}、alpha=${alpha}）：$out" >&2
        exit 1
    fi
    echo "生成 assets/app-icon-$kind.png（1024×1024，透明底）"
done
