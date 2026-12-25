#!/bin/bash
# 正式打包（GAP-P3-4）：release 构建 → 带图标与关联声明的 .app → ad-hoc 签名校验 → DMG。
#
#   ./scripts/package.sh              # 两个 .app + 一个 DMG（内含 Applications 快捷方式）
#   ./scripts/package.sh --fast       # 用 release-fast（无 LTO、并行 codegen）：重打包快 ~30%，
#                                     # 产物名带 -fast，只用于「先自己试一下」
#   ./scripts/package.sh --skip-dmg   # 只出 .app
#
# 产物：dist/KWComic/{KWComic,KWComicReader}.app 与 dist/KWComic-<version>.dmg
# 当前只做 ad-hoc 签名，修复 App 资源封条不完整的问题；Developer ID 签名、公证与装订
# 仍需要证书，见 docs/09 的发布流程。
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)"
version="${version:-0.1.0}"
dist="$root/dist"
tmp="$(mktemp -d /tmp/comic-suite-package.XXXX)"
trap 'rm -rf "$tmp"' EXIT

profile="release"
dmg_suffix=""
staging_name="KWComic"
build_args=(--release)
if [ "${1:-}" = "--fast" ]; then
    profile="release-fast"
    dmg_suffix="-fast"
    staging_name="KWComic (fast)"
    build_args=(--profile release-fast)
    shift
    echo "⚠ 使用 release-fast（无 LTO）：仅用于自己试用，正式分发请不带 --fast 重跑"
fi
staging="$dist/$staging_name"

echo "→ ${profile} 构建（version ${version}）"
"$root/scripts/run.sh" build "${build_args[@]}" -p comic-library -p comic-reader

# 两个应用各一张图标：书库 / 阅读器源图见 scripts/make-app-icons.sh
echo "→ 生成 AppIcon.icns（书库 / 阅读器各一张）"
"$root/scripts/make-icns.sh" "$root/assets/app-icon-library.png" "$tmp/AppIconLibrary.icns"
"$root/scripts/make-icns.sh" "$root/assets/app-icon-reader.png" "$tmp/AppIconReader.icns"

sign_app() {
    local app="$1"
    local bundle_id="$2"
    local nested_pdfium="$app/Contents/Frameworks/libpdfium.dylib"
    # 先签嵌套代码，最后签 App。Ad-hoc 身份不提供发行者信任，但会为 Info.plist、
    # 图标、许可证和嵌套库建立完整的资源封条；缺少这一步，下载后的 App 会被 macOS
    # 判成“已损坏”。
    if [ -f "$nested_pdfium" ]; then
        codesign --force --sign - --timestamp=none "$nested_pdfium"
    fi
    codesign --force --sign - --timestamp=none --identifier "$bundle_id" "$app"
    codesign --verify --deep --strict --verbose=2 "$app"
}

make_app() {
    local app_name="$1" binary="$2" bundle_id="$3" display="$4" doc_types="$5" icon_icns="$6"
    local app="$staging/$app_name.app"
    rm -rf "$app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp "$root/target/$profile/$binary" "$app/Contents/MacOS/$binary"
    cp "$icon_icns" "$app/Contents/Resources/AppIcon.icns"
    # PDF（docs/16 P3）：pdfium 随包分发到 Contents/Frameworks ——
    # `pdfium::locate_library` 的第 4 条查找路径就是「可执行文件 ../Frameworks」，
    # 不需要改 rpath（动态库按绝对路径 dlopen）。许可一起进 Resources/licenses。
    # 两个应用都要：书库扫描 PDF（页数 / 封面）也用它。
    local pdfium="$root/crates/app/vendor/pdfium/lib/libpdfium.dylib"
    if [ -f "$pdfium" ]; then
        mkdir -p "$app/Contents/Frameworks" "$app/Contents/Resources/licenses"
        cp "$pdfium" "$app/Contents/Frameworks/libpdfium.dylib"
        cp "$root/assets/licenses/pdfium-LICENSE.txt" \
            "$app/Contents/Resources/licenses/pdfium-LICENSE.txt"
    else
        echo "  ⚠ 没找到 $pdfium：这个包里的 PDF 会退化成「用系统程序打开」（docs/16 P3）"
    fi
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
    sign_app "$app" "$bundle_id"
    # 图标/版本变了要让图标服务重新读已签名的 .app，否则 Finder / Dock 里可能还是旧缓存。
    local lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
    if [ -x "$lsregister" ]; then
        "$lsregister" -f "$app" >/dev/null 2>&1 || true
    fi
    echo "    $app"
}

echo "→ 组装 .app"
# 只清掉本次要写的这一份（`dist/` 里可能还留着另一次打包的 release / release-fast 产物）
rm -rf "$staging"
mkdir -p "$staging"
make_app "KWComic" "comic-library" "dev.kwcomic.library" "KWComic" "none" \
    "$tmp/AppIconLibrary.icns"
make_app "KWComicReader" "comic-reader" "dev.kwcomic.reader" "KWComicReader" "comics" \
    "$tmp/AppIconReader.icns"
ln -s /Applications "$staging/Applications"

if [ "${1:-}" != "--skip-dmg" ]; then
    dmg="$dist/KWComic-$version$dmg_suffix.dmg"
    echo "→ 生成 DMG"
    hdiutil create -volname "KWComic" -srcfolder "$staging" -ov -format UDZO "$dmg" >/dev/null
    hdiutil verify "$dmg" >/dev/null
    echo "→ DMG 已验证：$dmg"
fi

echo
echo "完成："
echo "  .app：$staging/KWComic.app, $staging/KWComicReader.app"
[ "${1:-}" != "--skip-dmg" ] && echo "  DMG ：$dist/KWComic-$version$dmg_suffix.dmg"
echo "两个 .app 已通过 ad-hoc 签名与 codesign --verify --deep --strict。"
echo "Developer ID 签名、公证与装订仍需证书，见 docs/09 的发布流程。"
