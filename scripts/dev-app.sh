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
#   NO_LAUNCH=1 ./scripts/dev-app.sh library                              # 只生成 target/dev-*.app，不启动
#
# 两个 .app 都留在 target/dev-{library,reader}.app，且 bundle id 独立
# （dev.kwcomic.<app>.dev），能与正式包**同时运行**；图标取 assets/app-icon-<app>.png
# （生成到 target/dev-icons/，源图没变就复用）；想让它带前台激活时用：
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
# 图标：先把 1024 源图转成 .icns（源图没变就复用 target/dev-icons/ 里的旧产物），
# 否则 dev .app 没有 CFBundleIconFile，Dock / Finder 里只会显示系统的通用图标。
ensure_icns() { # ensure_icns <library|reader>，把 icns 路径打到 stdout，日志走 stderr
    local kind="$1"
    local source_png="$root/assets/app-icon-$kind.png"
    local icns="$root/target/dev-icons/AppIcon-$kind.icns"
    if [ ! -f "$source_png" ]; then
        echo "缺少图标源图：$source_png（先跑 scripts/make-app-icons.sh）" >&2
        exit 1
    fi
    if [ ! -f "$icns" ] || [ "$source_png" -nt "$icns" ]; then
        "$root/scripts/make-icns.sh" "$source_png" "$icns"
        echo "→ 生成开发图标 $(basename "$icns")" >&2
    fi
    printf '%s' "$icns"
}

package() {
    local name="$1" bin="$2" bundle_id="$3" display="$4" icon_icns="$5"
    local target="$root/target/dev-$name.app"
    if [ ! -x "$root/target/debug/$bin" ]; then
        echo "缺少 $root/target/debug/$bin：去掉 SKIP_BUILD 先跑一次构建" >&2
        exit 1
    fi
    mkdir -p "$target/Contents/MacOS" "$target/Contents/Resources"
    cp "$root/target/debug/$bin" "$target/Contents/MacOS/$bin"
    cp "$icon_icns" "$target/Contents/Resources/AppIcon.icns"
    # 图标/版本变了要让图标服务重新读 bundle，否则 Finder / Dock 里可能还是旧的（或带白底的）缓存
    local lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
    if [ -x "$lsregister" ]; then
        "$lsregister" -f "$target" >/dev/null 2>&1 || true
    fi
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
            "CFBundleIconFile": "AppIcon",
            "NSHighResolutionCapable": True,
        },
        handle,
    )
PY
}

if [ "${SKIP_BUILD:-0}" != "1" ]; then
    "$root/scripts/run.sh" build -p comic-library -p comic-reader --bins
fi
package library comic-library dev.kwcomic.library.dev "KWComic（dev）" "$(ensure_icns library)"
package reader comic-reader dev.kwcomic.reader.dev "KWComicReader（dev）" "$(ensure_icns reader)"

case "$app" in
    library)
        bin="comic-library"
        other="阅读器：open target/dev-reader.app --args <漫画> [参数…]"
        # dev 书库里「打开漫画」必须拉起**同一个构建**的阅读器：显式给出 CS_READER_BIN，
        # 否则 find_reader_binary 可能命中 target/ 里以前打包留下的旧 Reader.app（实测踩坑）。
        export CS_READER_BIN="$root/target/dev-reader.app/Contents/MacOS/comic-reader"
        echo "→ 书库打开漫画时用：${CS_READER_BIN}（通过 CS_READER_BIN 指定）"
        # 单实例通道：已有阅读器在监听时，打开请求会被转发给它（可能是旧版本）
        if pgrep -f "comic-reader" >/dev/null 2>&1; then
            echo "⚠ 检测到已在运行的阅读器：打开请求会先转发给它——如果是旧版本，"
            echo "  先退出它（⌘Q 或 pkill -f comic-reader）再试。"
        fi
        ;;
    reader)
        bin="comic-reader"
        other="书库：open target/dev-library.app --args [库目录]"
        # 阅读器单实例：已有阅读器在监听时，新进程会把路径转发过去后自己退出——
        # 如果那个实例是旧版本，你会看到旧窗口（先退出它再试）。
        if pgrep -f "comic-reader" >/dev/null 2>&1; then
            echo "⚠ 已有阅读器在运行：这次的路径会转发给它（新进程直接退出）。"
            echo "  想用刚构建的版本，先退出旧实例（⌘Q 或 pkill -f comic-reader）。"
        fi
        ;;
esac
if [ "${NO_LAUNCH:-0}" = "1" ]; then
    echo "→ NO_LAUNCH=1：已生成 target/dev-${app}.app（未启动）"
    exit 0
fi

echo "→ 启动 ${app}（target/dev-${app}.app）；另一个应用随时可用——${other}"

exec "$root/target/dev-$app.app/Contents/MacOS/$bin" "$@"
