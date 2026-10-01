# 图标（统一图标集）

书库 / 阅读器的所有图标都来自 **[Tabler Icons](https://tabler.io/icons)**（outline 风格，
MIT 许可，见同目录 `LICENSE`），版本 **3.31.0**，只取用到的子集、未做任何图形改动。

为什么统一：此前界面里混用 emoji（📂 🗂 ⚙ …）和零散符号（＋ ⟳ ✎），同一排控件粗细、基线、
颜色都不一致，还有不少菜单项「留了图标位却没有图标」（用户 2026-10-01 反馈）。

## 用法

```slint
import { Icons, Icon } from "icons.slint";

// 独立图标（颜色跟随主题）
Icon { source: Icons.open; size: 16px; tint: Theme.text; }

// 按名字取图（`ToolButton` / `MenuItem` 的 `icon` 属性用字符串名，空串 = 没有图标位）
ToolButton { text: "更新"; icon: "refresh"; }
```

名字表在 `../icons.slint` 的 `Icons.of(name)` 里；`crates/app/tests/icon_names.rs` 会检查
`.slint` 里出现的每个 `icon: "…"` 名字都存在（写错名字不会静默变成空白）。

## 资产说明

- 文件名 = Slint 侧的名字（不直接用 Tabler 的文件名，改名时只动 `icons.slint` 的映射）：

| Slint 名 | Tabler 图标 |
|---|---|
| `open` | `folder-open` |
| `new` | `folder-plus` |
| `library` | `books` |
| `refresh` | `refresh` |
| `help` | `help-circle` |
| `sidebar` | `layout-sidebar` |
| `info` | `info-circle` |
| `checkbox` | `checkbox` |
| `more` | `dots` |
| `back` | `arrow-left` |
| `forward` | `arrow-right` |
| `stats` | `chart-bar` |
| `tag` | `tag` |
| `list` | `list` |
| `duplicate` | `copy` |
| `settings` | `settings` |
| `sort` | `arrows-sort` |
| `sort-asc` | `arrow-up` |
| `sort-desc` | `arrow-down` |
| `close` | `x` |
| `check` | `check` |
| `chevron-left` / `chevron-right` / `chevron-up` / `chevron-down` | 同名 |
| `folder` | `folder` |
| `pencil` | `pencil` |
| `file-pencil` | `file-pencil` |
| `trash` | `trash` |
| `photo` | `photo` |
| `photo-plus` | `photo-plus` |
| `download` | `download` |
| `reset` | `rotate` |
| `external` | `external-link` |
| `heart` | `heart` |
| `book` | `book-2` |
| `bookmark` / `bookmark-plus` | 同名 |
| `paperclip` | `paperclip` |
| `warning` | `alert-triangle` |
| `adjustments` | `adjustments-horizontal` |
| `grid` | `layout-grid` |
| `maximize` | `maximize` |
| `player-prev` / `player-next` | `player-skip-back` / `player-skip-forward` |
| `zoom` | `zoom-in` |
| `minus` / `plus` | 同名 |
| `hash` | `hash` |
| `star` | `star` |
| `file-text` | `file-text` |
| `heading` | `heading` |
| `stack` / `layers` | `stack-2` |
| `building` | `building` |
| `calendar` | `calendar` |
| `files` | `files` |
| `database` | `database` |
| `clock` | `clock` |
| `history` | `history` |
| `keyboard` | `keyboard` |
| `eye` | `eye` |

- **改动**：把 SVG 的 `width` / `height` 从 `24` 改成 `48`（`viewBox` 不变）——Slint 在**编译期**
  用 resvg 把 SVG 光栅化成纹理，按 `viewBox` 之外的 intrinsic 尺寸出图；48px 保证 16px 图标
  在 Retina（2×）下不糊。
- 图形本身是单色描边（`stroke="currentColor"` → 编译期按黑描边出 alpha 通道），运行时用
  Slint 的 `colorize` 染成主题色（`Icon.tint`）。

## 新增一个图标

```sh
curl -sS "https://cdn.jsdelivr.net/npm/@tabler/icons@3.31.0/icons/outline/<tabler-name>.svg" \
  | sed -e 's/width="24"/width="48"/' -e 's/height="24"/height="48"/' \
  > crates/app/ui/icons/<slint-name>.svg
```

然后在 `icons.slint` 里加 `out property <image> <slint-name>: @image-url("icons/<slint-name>.svg");`
和 `Icons.of` 里的一行 `if`。
