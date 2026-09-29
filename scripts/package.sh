#!/bin/bash
# 正式打包（GAP-P3-4 第一步）：release 构建 → 带图标与文件关联声明的 .app → DMG。
#
#   ./scripts/package.sh              # 两个 .app + 一个 DMG（内含 Applications 快捷方式）
#   ./scripts/package.sh --fast       # 用 release-fast（无 LTO、并行 codegen）：重打包快 ~30%，
#                                     # 产物名带 -fast，只用于「先自己试一下」
#   ./scripts/package.sh --skip-dmg   # 只出 .app
#
# 产物：dist/Comic Suite/{ComicSuiteLibrary,ComicSuiteReader}.app 与 dist/ComicSuite-<version>.dmg
# 未做（需要 Apple Developer 证书）：Developer ID 签名、公证与装订，见 docs/09 的发布流程。
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)"
version="${version:-0.1.0}"
dist="$root/dist"
tmp="$(mktemp -d /tmp/comic-suite-package.XXXX)"
trap 'rm -rf "$tmp"' EXIT

profile="release"
dmg_suffix=""
staging_name="Comic Suite"
build_args=(--release)
if [ "${1:-}" = "--fast" ]; then
    profile="release-fast"
    dmg_suffix="-fast"
    staging_name="Comic Suite (fast)"
    build_args=(--profile release-fast)
    shift
    echo "⚠ 使用 release-fast（无 LTO）：仅用于自己试用，正式分发请不带 --fast 重跑"
fi
staging="$dist/$staging_name"

echo "→ ${profile} 构建（version ${version}）"
"$root/scripts/run.sh" build "${build_args[@]}" -p comic-library -p comic-reader

echo "→ 生成 AppIcon.icns（源：assets/app-icon.png）"
iconset="$tmp/AppIcon.iconset"
mkdir -p "$iconset"
for spec in \
    "16:icon_16x16.png" "32:icon_16x16@2x.png" \
    "32:icon_32x32.png" "64:icon_32x32@2x.png" \
    "128:icon_128x128.png" "256:icon_128x128@2x.png" \
    "256:icon_256x256.png" "512:icon_256x256@2x.png" \
    "512:icon_512x512.png" "1024:icon_512x512@2x.png"; do
    size="${spec%%:*}"
    name="${spec#*:}"
    sips -z "$size" "$size" "$root/assets/app-icon.png" --out "$iconset/$name" >/dev/null
done
iconutil -c icns "$iconset" -o "$tmp/AppIcon.icns"

make_app() {
    local app_name="$1" binary="$2" bundle_id="$3" display="$4" doc_types="$5"
    local app="$staging/$app_name.app"
    rm -rf "$app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp "$root/target/$profile/$binary" "$app/Contents/MacOS/$binary"
    cp "$tmp/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
    {
        cat <<PLIST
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
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.entertainment</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSRequiresAquaSystemAppearance</key>
    <false/>
PLIST
        # 文件关联只声明在阅读器上：书库拿到漫画文件也只是转交阅读器（docs/12 GAP-P2-3）。
        # 真正收 Apple Event 的是 Rust 侧给 NSApplicationDelegate 补的 application:openURLs:
        # （见 crates/app/src/common/finder_open.rs）。
        if [ "$doc_types" = "comics" ]; then
            cat <<'PLIST'
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Comic Archive</string>
            <key>CFBundleTypeRole</key>
            <string>Viewer</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>CFBundleTypeExtensions</key>
            <array>
                <string>cbz</string>
                <string>cbr</string>
                <string>cb7</string>
                <string>cbt</string>
                <string>epub</string>
                <string>pdf</string>
            </array>
        </dict>
    </array>
PLIST
        fi
        cat <<PLIST
</dict>
</plist>
PLIST
    } > "$app/Contents/Info.plist"
    echo "    $app"
}

echo "→ 组装 .app"
# 只清掉本次要写的这一份（`dist/` 里可能还留着另一次打包的 release / release-fast 产物）
rm -rf "$staging"
mkdir -p "$staging"
make_app "ComicSuiteLibrary" "comic-library" "dev.kwcomic.library" "Comic Suite 漫画库" "none"
make_app "ComicSuiteReader" "comic-reader" "dev.kwcomic.reader" "Comic Suite 漫画阅读器" "comics"
ln -s /Applications "$staging/Applications"

if [ "${1:-}" != "--skip-dmg" ]; then
    dmg="$dist/ComicSuite-$version$dmg_suffix.dmg"
    echo "→ 生成 DMG"
    hdiutil create -volname "Comic Suite" -srcfolder "$staging" -ov -format UDZO "$dmg" >/dev/null
    hdiutil verify "$dmg" >/dev/null
    echo "→ DMG 已验证：$dmg"
fi

echo
echo "完成："
echo "  .app：$staging/ComicSuiteLibrary.app, $staging/ComicSuiteReader.app"
[ "${1:-}" != "--skip-dmg" ] && echo "  DMG ：$dist/ComicSuite-$version$dmg_suffix.dmg"
echo "签名与公证（需要 Developer ID 证书）见 docs/09 的发布流程。"
