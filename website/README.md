# KWComic 官网

零构建静态站（纯 HTML + CSS + 一点 JS，无框架、无外部依赖），推 `main` 后由
`.github/workflows/website.yml` 自动部署到 GitHub Pages：

**https://zkwlx.github.io/KWComic/**

## 目录

| 文件 | 用途 |
|---|---|
| `index.html` | 英文版（`/`）——默认入口 |
| `zh/index.html` | 中文版（`/zh/`） |
| `style.css` | 全站样式（颜色对齐应用默认主题，见 `crates/app/ui/theme.slint`） |
| `app.js` | 唯一脚本：从 GitHub API 取最新 Release 版本号；取不到时保留兜底链接 |
| `assets/` | 图标、`og-image`（社交分享图）、应用截图、Slint 徽章 |

## 本地预览

```bash
python3 -m http.server 8000 --directory website
# 打开 http://localhost:8000/（英文）或 http://localhost:8000/zh/（中文）
```

## 一次性设置（仓库管理员）

1. 仓库 **Settings → Pages → Build and deployment → Source** 选 **GitHub Actions**。
2. 之后每次改动 `website/**` 并推送 `main`，Pages 自动更新；也可在 Actions 页手动
   `Run workflow` 触发 `Website`。

## 下载链接的契约

下载按钮指向固定资产名：

```
https://github.com/zkwlx/KWComic/releases/latest/download/KWComic.dmg
```

`.github/workflows/release.yml` 每次打 `v*` tag 都会上传这个固定名（以及带版本名的
副本与 `SHA256SUMS.txt`），**请不要在 Release 里手工改资产名**，否则官网直链会失效。
页面上的"最新版：vX.Y.Z"文字由 `app.js` 调 GitHub API 实时显示；API 不可达时回退为
指向 Releases 页面的链接。

## 更新截图

1. 用应用最新版重生成回归基线：`UPDATE_SCREENSHOTS=1 ./scripts/run.sh test -p comic-suite-desktop --test screenshots`
2. 从 `crates/app/tests/screenshots/` 按下面的映射拷进 `website/assets/`（书名 / 封面素材见
   `assets/demo-covers/README.md`）：

   | 基线 | 网站素材 |
   |---|---|
   | `library-main.png` | `library-grid.png` |
   | `library-wide.png` | `library-search.png` |
   | `library-inspector-full.png` | `library-inspector.png` |
   | `library-context-menu.png` | `library-context-menu.png` |
   | `library-folder-menu.png` | `library-folder-menu.png` |
   | `library-stats.png` | `library-stats.png` |
   | `library-theme-editor.png` | `library-theme.png` |
   | `reader-double-mixed.png` | `reader-double.png` |
   | `reader-tile.png` | `reader-tile.png` |

3. 截图按 256 色量化再保存（插画渐变让 PNG 从 ~1MB 降到 ~100KB，肉眼看不出差别）：

```bash
python3 - <<'PY'
from PIL import Image
from pathlib import Path
for name in ["reader-double.png","reader-tile.png","library-context-menu.png","library-folder-menu.png",
             "library-stats.png","library-theme.png","library-inspector.png","library-grid.png",
             "library-search.png"]:
    p = Path("website/assets")/name
    Image.open(p).convert("RGB").quantize(
        colors=256, method=Image.MEDIANCUT, dither=Image.FLOYDSTEINBERG
    ).save(p, optimize=True)
PY
```

4. `og-image.png` 用一张横向截图重新裁 1200×630：

```bash
sips --resampleWidth 1200 <screenshot>.png --out /tmp/og.png
sips -c 630 1200 /tmp/og.png --out website/assets/og-image.png
```

## 换自定义域名

1. 在 `website/` 放一个 `CNAME` 文件（内容为域名，如 `kwcomic.app`），并到域名商处
   配置指向 GitHub Pages 的 DNS。
2. 把两个 HTML 里的 `canonical` / `hreflang` / `og:image` / `og:url` 与根 `Cargo.toml`
   的 `homepage` 从 `zkwlx.github.io/KWComic` 换成新域名。

## Slint 归属

应用按 [Slint Royalty-free License](https://slint.dev/pricing) 使用 Slint：
合规走「关于对话框里的 `AboutSlint` 组件」这条路（`crates/app/ui/app-dialogs.slint`）；
下载区的 [Made with Slint](https://slint.dev) 徽章是官网侧的补充展示，请保留。
