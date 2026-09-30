#!/bin/bash
# 快速开发运行（`docs/13` 的「构建速度」一节）：
# 每次都构建**两个** debug 二进制（书库 + 阅读器）、各包成一个独立 bundle id 的临时 .app，
# 再按参数启动对应的应用——来回试书库 / 阅读器时不用再等第二个 bin 的链接。
#
#   ./scripts/dev-app.sh library fixtures/demo/comics                     # 显式：书库
#   ./scripts/dev-app.sh reader fixtures/demo/comics/光年之外/光年之外 001.cbz --mode double
#   ./scripts/dev-app.sh fixtures/demo/comics                             # 目录 → 书库（推断）
#   ./scripts/dev-app.sh "xxx.cbz" --page 5                               # 文件 → 阅读器（推断）
#   SKIP_BUILD=1 ./scripts/dev-app.sh reader "xxx.cbz"                    # 跳过构建，直接启动
#
# 两个 .app 都留在 target/dev-{library,reader}.app，且 bundle id 独立
# （dev.kwcomic.<app>.dev），能与正式包**同时运行**；想让它带前台激活时用：
#   open target/dev-library.app --args fixtures/demo/comics
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# 1) 选应用：显式 `reader|library` 优先；否则按第一个参数推断（文件 → 阅读器，目录 / 空 → 书库）
app=""
case "${1:-}" in
    reader|library)
        app="$1"
        shift
        ;;
    *)
        if [ -n "${1:-}" ] && [ -f "$1" ]; then
            app="reader"
        else
            app="library"
        fi
        echo "→ 未指定应用：按参数推断为「${app}」（要显式指定就写：$0 <reader|library> …）"
        ;;
esac

# 2) 两个 bin 一起构建 + 打包（SKIP_BUILD=1 时跳过构建，用已有产物）
package() {
    local name="$1" bin="$2" bundle_id="$3" display="$4"
    local target="$root/target/dev-$name.app"
    if [ ! -x "$root/target/debug/$bin" ]; then
        echo "缺少 $root/target/debug/$bin：去掉 SKIP_BUILD 先跑一次构建" >&2
        exit 1
    fi
    mkdir -p "$target/Contents/MacOS"
    cp "$root/target/debug/$bin" "$target/Contents/MacOS/$bin"
    python3 - "$target" "$bin" "$bundle_id" "$display" <<'PY'
import plistlib
import sys

app, binary, bundle_id, display = sys.argv[1:5]
with open(app + "/Contents/Info.plist", "wb") as handle:
    plistlib.dump(
        {
            "CFBundleName": display,
            "CFBundleDisplayName": display,
            "CFBundleExecutable": binary,
            "CFBundleIdentifier": bundle_id,
            "CFBundlePackageType": "APPL",
            "NSHighResolutionCapable": True,
        },
        handle,
    )
PY
}

if [ "${SKIP_BUILD:-0}" != "1" ]; then
    "$root/scripts/run.sh" build -p comic-library -p comic-reader --bins
fi
package library comic-library dev.kwcomic.library.dev "Comic Suite 漫画库（dev）"
package reader comic-reader dev.kwcomic.reader.dev "Comic Suite 阅读器（dev）"

case "$app" in
    library)
        bin="comic-library"
        other="阅读器：open target/dev-reader.app --args <漫画> [参数…]"
        ;;
    reader)
        bin="comic-reader"
        other="书库：open target/dev-library.app --args [库目录]"
        ;;
esac
echo "→ 启动 ${app}（target/dev-${app}.app）；另一个应用随时可用——${other}"

exec "$root/target/dev-$app.app/Contents/MacOS/$bin" "$@"
