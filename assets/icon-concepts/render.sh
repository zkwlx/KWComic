#!/usr/bin/env bash
#
# 把 assets/icon-concepts/<set>/*.svg 渲染成预览图：
#   preview/1024/<name>.png     每个图标一张 1024×1024（透明底）
#   preview/overview.png        全部方案的多尺寸对比图（由 make-overview.py 生成再渲染）
#
# 用法：./render.sh [某个 set 目录名]
# 依赖：macOS 自带 qlmanage（QuickLook/WebKit）与 python3；无第三方依赖。
set -euo pipefail

concept_dir="$(cd "$(dirname "$0")" && pwd)"
only_set="${1:-}"

render_svg() { # render_svg <svg 绝对路径> <输出 png 绝对路径> <边长 px>
  local svg_path="$1" out_path="$2" size="${3:-1024}"
  local thumb_dir
  thumb_dir="$(mktemp -d)"
  qlmanage -t -s "$size" -o "$thumb_dir" "$svg_path" >/dev/null 2>&1
  mv "$thumb_dir/$(basename "$svg_path").png" "$out_path"
}

mkdir -p "$concept_dir/preview/1024"
for set_dir in "$concept_dir"/*/; do
  set_name="$(basename "$set_dir")"
  [ "$set_name" = "preview" ] && continue
  if [ -n "$only_set" ] && [ "$set_name" != "$only_set" ]; then continue; fi
  for svg_path in "$set_dir"*.svg; do
    [ -e "$svg_path" ] || continue
    icon_name="$(basename "${svg_path%.svg}")"
    render_svg "$svg_path" "$concept_dir/preview/1024/${icon_name}.png" 1024
    echo "rendered preview/1024/${icon_name}.png"
  done
done

if [ -z "$only_set" ]; then
  python3 "$concept_dir/make-overview.py"
  # 对比图边长取自 overview.svg 的 width，改版面时不用同步改这里
  overview_size="$(sed -n 's/.*width="\([0-9][0-9]*\)".*/\1/p' \
    "$concept_dir/preview/overview.svg" | head -n 1)"
  render_svg "$concept_dir/preview/overview.svg" "$concept_dir/preview/overview.png" "$overview_size"
  echo "rendered preview/overview.png"
  for pair_svg in "$concept_dir"/preview/pair-*.svg; do
    [ -e "$pair_svg" ] || continue
    pair_name="$(basename "${pair_svg%.svg}")"
    render_svg "$pair_svg" "$concept_dir/preview/${pair_name}.png" 1024
    echo "rendered preview/${pair_name}.png"
  done

  # 03b 的前景放大档位：每个档位一张 1024 预览 + 一张总对比图
  python3 "$concept_dir/make-scale-variants.py"
  for step_svg in "$concept_dir"/preview/scale-*/*.svg; do
    [ -e "$step_svg" ] || continue
    step_name="$(basename "${step_svg%.svg}")"
    step_dir="$(basename "$(dirname "$step_svg")")"
    render_svg "$step_svg" "$concept_dir/preview/${step_dir}/${step_name}.png" 1024
    echo "rendered preview/${step_dir}/${step_name}.png"
  done
  compare_size="$(sed -n 's/.*width="\([0-9][0-9]*\)".*/\1/p' \
    "$concept_dir/preview/scale-compare.svg" | head -n 1)"
  render_svg "$concept_dir/preview/scale-compare.svg" \
    "$concept_dir/preview/scale-compare.png" "$compare_size"
  echo "rendered preview/scale-compare.png"
fi
