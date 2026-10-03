# KWComic 应用图标概念

图标概念方案，每套都包含**书库**与**阅读器**两个图标。源文件是手写 SVG，
可直接缩放、改色、导出 `.icns` / `.iconset`，不依赖设计工具。

## 目录

| 目录 | 方案 | 一句话 |
| --- | --- | --- |
| `01-paper/` | 纸墨书卷 | 暖纸底；书架与精装书。温和拟物，最接近现有奶油色图标。 |
| `02-panels/` | 漫画分镜 | 墨黑底；2×2 分镜格与折角漫画页。漫画气质最强。 |
| `03-minimal/` | 几何极简 | 白底；三本书与对开书页。形状最少，16px 最稳。 |
| `05-minimal-ink/` | 几何极简 · 墨底 | 03 的图形 + 02 的墨底；墨色层板与书签改浅色。**当前选定**，前景图形定稿 124%（2026-10-03）。 |
| `04-bubbles/` | 气泡层叠 | 蓝紫渐变；对话框里放封面与打开的书。个性最强。 |

每套两个文件：`<slug>-library.svg`（书库）、`<slug>-reader.svg`（阅读器），
均为 1024×1024，画布四周留 100px，圆角方块 824×824 / 圆角半径 186（对齐 macOS 图标网格）。

选定的 `05-minimal-ink` 里，前景组带一层
`translate(视觉中心) scale(1.24) translate(-视觉中心)` 的定稿缩放；
`make-scale-variants.py` 会先把它归一化回 100% 基准再按档位缩放，重复运行不会叠加。

## 渲染预览

```bash
./render.sh              # 全部图标 + 对比图
./render.sh 03-minimal   # 只重渲染某一套的图标
```

产物在 `preview/`（已被 `.gitignore` 忽略，不进 git）：

- `preview/1024/*.png`：每个图标一张 1024×1024 透明底 PNG；
- `preview/pair-*.png`：每套一张「书库 + 阅读器」并排图；
- `preview/overview.png`：四套方案的多尺寸对比（含 64/32/16px 阶梯与深色底检查）。
- `preview/scale-compare.png` 与 `preview/scale-<档位>/*.png`：03b 的前景放大档位
  （100 / 112 / 124 / 136%），由 `make-scale-variants.py` 从同一份源文件缩放生成——
  档位只是挑选用的产物，定稿后要把选中的比例写回 `05-minimal-ink/` 的源文件。

渲染用 macOS 自带的 `qlmanage`（QuickLook/WebKit）+ 两个 `make-*.py` 生成脚本，无第三方依赖。

## 设计约定

- 同一套的两个图标共享底色、材质与光效，只有前景图形不同：书库 = 多（书架 / 分镜格 / 书堆），
  阅读器 = 一（打开的书 / 单页）。
- 主色沿用应用主题色 `crates/app/ui/theme.slint` 的 `accent`（浅色 `#2F6FEB`）。
- 图形只用纯色 / 线性渐变 / 单个投影，保证在 16–32px 仍能分辨。

## 定稿与落地（已完成）

选定 `05-minimal-ink`（前景 124%）后已接入应用：

1. `scripts/make-app-icons.sh` 从定稿 SVG 生成 `assets/app-icon-library.png` /
   `assets/app-icon-reader.png`（改图标后重跑这一步）。
2. `scripts/package.sh` 按应用取源图，两个 `.app` 各自生成 `AppIcon.icns`（`iconutil`，10 个尺寸）。
3. 书库「关于」对话框引用 `assets/app-icon-library.png`；阅读器没有关于对话框，图标只出现在 `.app` 上。
4. 旧 `assets/app-icon.png` 已删除（git 历史可查）；版本与记录见 `CHANGELOG.md` 的 0.1.38 条目。
5. 打包 / 签名相关改动按 `AGENTS.md` §1 需要人工确认。
