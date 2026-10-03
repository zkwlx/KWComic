#!/bin/bash
# 把 1024×1024 的应用图标 PNG 转成 .icns（10 个尺寸，覆盖 16–1024 px）：
#
#   scripts/make-icns.sh assets/app-icon-library.png <某目录>/AppIcon.icns
#
# 正式打包（scripts/package.sh）与开发临时 .app（scripts/dev-app.sh）共用这一份
# sips + iconutil 逻辑，避免两处各写一遍。
set -euo pipefail

source_png="${1:?用法: make-icns.sh <源 png> <输出 icns>}"
out_icns="${2:?用法: make-icns.sh <源 png> <输出 icns>}"
if [ ! -f "$source_png" ]; then
    echo "缺少图标源图：$source_png（先跑 scripts/make-app-icons.sh）" >&2
    exit 1
fi

iconset="$(mktemp -d)/$(basename "${out_icns%.icns}").iconset"
mkdir -p "$iconset"
for spec in \
    "16:icon_16x16.png" "32:icon_16x16@2x.png" \
    "32:icon_32x32.png" "64:icon_32x32@2x.png" \
    "128:icon_128x128.png" "256:icon_128x128@2x.png" \
    "256:icon_256x256.png" "512:icon_256x256@2x.png" \
    "512:icon_512x512.png" "1024:icon_512x512@2x.png"; do
    size="${spec%%:*}"
    name="${spec#*:}"
    sips -z "$size" "$size" "$source_png" --out "$iconset/$name" >/dev/null
done

mkdir -p "$(dirname "$out_icns")"
iconutil -c icns "$iconset" -o "$out_icns"
