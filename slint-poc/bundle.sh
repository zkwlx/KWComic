#!/bin/bash
# 把 debug 构建打包成两个最小 .app（只为方便双击启动 / 让 macOS 当成正规应用）。
#   ./bundle.sh            # 构建 + 打包 → target/{SlintComicLibrary,SlintComicReader}.app
#   ./bundle.sh --release  # 用 release 构建（启动更快，首次编译更久）
set -euo pipefail

poc_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
profile="debug"
cargo_args=()
if [ "${1:-}" = "--release" ]; then
    profile="release"
    cargo_args=(--release)
fi

if [ "${#cargo_args[@]}" -gt 0 ]; then
    "$poc_dir/run.sh" build "${cargo_args[@]}"
else
"$poc_dir/run.sh" build --bins
fi

make_bundle() {
    local name="$1" binary="$2" bundle_id="$3" display="$4"
    local app="$poc_dir/target/$name.app"
    rm -rf "$app"
    mkdir -p "$app/Contents/MacOS"
    cp "$poc_dir/target/$profile/$binary" "$app/Contents/MacOS/$binary"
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

make_bundle "SlintComicLibrary" "comic-library-slint" "dev.kwcomic.slint-library-poc" "Slint 漫画库"
make_bundle "SlintComicReader" "comic-reader" "dev.kwcomic.slint-reader-poc" "Slint 漫画阅读器"

echo "启动书库：open \"$poc_dir/target/SlintComicLibrary.app\" --args /绝对路径/漫画库"
echo "启动阅读器：open \"$poc_dir/target/SlintComicReader.app\" --args /绝对路径/漫画.cbz"
