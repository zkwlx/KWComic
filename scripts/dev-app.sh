#!/bin/bash
# 快速开发运行（`docs/13` 的「构建速度」一节）：
# 只构建**一个** debug 二进制，包成一个独立 bundle id 的临时 .app，然后前台运行。
#
#   ./scripts/dev-app.sh reader fixtures/demo/comics/光年之外/光年之外 001.cbz --mode double
#   ./scripts/dev-app.sh library fixtures/demo/comics
#
# 为什么不用 bundle.sh：bundle.sh 一次构建两个 bin、并覆盖 target/ 下的正式 .app；
# 日常验证只要一条 `cargo build --bin <bin>` + 一次 cp（本机约 7 秒），快得多。
# 独立 bundle id（dev.kwcomic.<app>.dev）能让开发实例与正式包**同时运行**，
# 也方便自动化按 bundle id 精确绑定（不会误点到用户正在用的那个）。
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="${1:-}"
if [ "$app" != "reader" ] && [ "$app" != "library" ]; then
    echo "用法: $0 <reader|library> [应用参数...]" >&2
    exit 2
fi
shift

case "$app" in
    reader)
        bin="comic-reader"
        bundle_id="dev.kwcomic.reader.dev"
        display="Comic Suite 阅读器（dev）"
        ;;
    library)
        bin="comic-library"
        bundle_id="dev.kwcomic.library.dev"
        display="Comic Suite 漫画库（dev）"
        ;;
esac

"$root/scripts/run.sh" build --bin "$bin"

target="$root/target/dev-$app.app"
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

exec "$target/Contents/MacOS/$bin" "$@"
