#!/bin/bash
# 把 debug 构建打包成两个最小 .app（只为方便双击启动 / 让 macOS 当成正规应用）。
#   ./scripts/bundle.sh            # 构建 + 打包 → target/{KWComic,KWComicReader}.app
#   ./scripts/bundle.sh --release  # 用 release 构建（启动更快，首次编译更久）
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
profile="debug"
cargo_args=()
if [ "${1:-}" = "--release" ]; then
    profile="release"
    cargo_args=(--release)
fi

# bash 3.2（macOS 自带）在 set -u 下对空数组会报 unbound variable，这里分开写
if [ "${#cargo_args[@]}" -gt 0 ]; then
    "$root/scripts/run.sh" build -p comic-library -p comic-reader --bins "${cargo_args[@]}"
else
    "$root/scripts/run.sh" build -p comic-library -p comic-reader --bins
fi

make_bundle() {
    local name="$1" binary="$2" bundle_id="$3" display="$4"
    local app="$root/target/$name.app"
    rm -rf "$app"
    mkdir -p "$app/Contents/MacOS"
    cp "$root/target/$profile/$binary" "$app/Contents/MacOS/$binary"
    cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>$display</string>
    <key>CFBundleDisplayName</key>
    <string>$display</string>
    <key>CFBundleExecutable</key>
    <string>$binary</string>
    <key>CFBundleIdentifier</key>
    <string>$bundle_id</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSRequiresAquaSystemAppearance</key>
    <false/>
</dict>
</plist>
PLIST
    echo "已生成：$app"
}

make_bundle "KWComic" "comic-library" "dev.kwcomic.library" "KWComic"
make_bundle "KWComicReader" "comic-reader" "dev.kwcomic.reader" "KWComicReader"

# 旧名字的包（2026-10-01 改名前的产物）：留在 target/ 里容易双击错，顺手清掉
rm -rf "$root/target/ComicSuiteLibrary.app" "$root/target/ComicSuiteReader.app"

echo "启动书库：open \"$root/target/KWComic.app\" --args /绝对路径/漫画库"
echo "启动阅读器：open \"$root/target/KWComicReader.app\" --args /绝对路径/漫画.cbz"
