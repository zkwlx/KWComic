# 09 测试、CI 与发布



> **状态标注（2026-09-29）**：本文含 Tauri/React 时代的实现描述（IPC、`comic://` 协议、WebView、pnpm/vitest、Tauri 打包）。
> 这些**实现已整体退役**（见 [`docs/14`](./14-tauri-retirement.md)）；当前架构是 **Slint + Rust 单进程**，
> 依赖 `crates/*` 与 `apps/`（见根 `README.md` 与 `AGENTS.md` §6）。本批已替换技术选型/命令/流程等硬事实，
> 其余历史描述保留作追溯。

---

## 1. 测试策略总览

| 层级 | 范围 | 工具 | 要求 |
|---|---|---|---|
| 单元测试 | Rust 核心逻辑（archive/imaging/library/metadata） | `cargo test` | 每个公开函数有测试；纯逻辑覆盖率 ≥ 80% |
| 集成测试 | 数据库、文件系统、扫描、整理、备份（真实临时目录） | `cargo test --test ...` | 关键流程端到端跑通 |
| 基准测试 | 解码/缩放/编码/合成/瓦片/查询 | `cargo bench` | 与基线对比，劣化 > 15% 阻断 |
| Slint 集成 | 组件属性/回调/模型与关键用户路径 | `i-slint-backend-testing`（与 Slint 版本锁死） | 书库主链路、阅读器翻页等关键路径必须有用例（GAP-P3-1） |
| 契约测试 | IPC DTO 与生成类型一致性 | `ts-rs` 导出 + diff 检查 | CI 强制 |
| E2E（待做） | 真实 `.app` 的冒烟（打开库/漫画/退出） | 手工冒烟清单 + 截图回归（GAP-P3-2/3） | P0 用户旅程先按手工清单验收 |
| 手工清单 | 手势、全屏、多显示器、公证包 | 人工 | 每版执行一次 |

**E2E 说明（重要）**：macOS 上原生 `tauri-driver` 不可用（WKWebView 无 WebDriver 驱动），官方推荐路径是 WebdriverIO 的 `@wdio/tauri-service`，默认使用**内嵌 WebDriver 服务**，可在 macOS 直接驱动 Tauri 应用。CI 与本地统一采用该方案。

---

## 2. 测试数据（fixtures）

`fixtures/` 必须提供（小文件进 git，大文件由脚本生成）：

| 文件 | 用途 |
|---|---|
| `small.cbz` | 20 页 800×1200 JPEG，覆盖基本翻页 |
| `comicinfo.cbz` | 内嵌完整 ComicInfo.xml（含 Pages/ComicPageInfo） |
| `cjk-names.cbz` | 中文/日文条目名，验证自然序与编码 |
| `lineart.cbz` | PNG 线稿（验证 PNG/JPEG 交付选择） |
| `spread.cbz` | 含跨页图与 `1011.jpg` 命名 |
| `sample.cbr` / `sample.cb7` | RAR / 7Z 后端 |
| `multi-part.rar` + `.r00` | 分卷 RAR |
| `encrypted.cbz` | 加密（密码 `test`） |
| `corrupt.cbz` | 截断文件（验证部分读取） |
| `sample.pdf` | 30 页 PDF（含目录与文本层） |
| `imagefolder/` | 目录漫画（含 `__MACOSX`、隐藏文件干扰） |
| `yacreader-library/` | YACReader 样本库（LIB-42 用） |
| `large.cbz` | 200 页 4000×6000（脚本生成，不进 git） |
| `library-10k/` | 10,000 条记录的库（脚本生成，仅性能测试） |

**规则**：fixtures 必须可再生成（脚本化）；不得包含受版权保护的漫画内容（使用生成的色块/文字图）。

**当前状态（M1）**：ZIP、7Z、目录、自然排序、过滤规则、错误路径的 fixture 均由测试内联生成（见 `crates/archive/src/*.rs` 的 `test_support`）；`sample.cbr` 因无法用纯 Rust 生成，**尚未纳入仓库**，`RarPageSource` 目前只覆盖错误路径与多卷命名，需要一份手工 RAR fixture（含分卷 `.part1.rar`/`.r00` 与加密包）后补测。

---

## 3. 关键测试用例清单

### 3.1 格式与图像

- 自然序：`1,2,10,11,100`；`p1-1,p1-2,p1-10`；前导零；中文；日文。
- 过滤：`__MACOSX/`、`.DS_Store`、`Thumbs.db`、`.txt`、非图片。
- 跨页识别：文件名启发式、宽高比启发式、元数据优先。
- 解码：EXIF 方向 8 种、CMYK JPEG 回退、16 位 PNG、超大图拒绝、渐进式 JPEG。
- 缩放：三种算法；两段式 vs 单段式在同一输入的 SSIM 差异 ≤ 0.02。
- 编码选择：JPEG 源 → JPEG；线稿 PNG → PNG；透明图 → PNG。
- 错误：单页 CRC 失败不影响其它页；截断文件末尾页缺失；加密文件提示密码。

### 3.2 数据层

- 迁移：空库 → 最新版本；重复执行幂等；升级前自动备份。
- 哈希：< 512 KB、恰好 512 KB、大文件；同内容不同路径共享 `comic_info`。
- 事务：写入失败回滚（注入故障）；两进程并发写通过 WAL + busy_timeout 成功。
- 查询：40+ 搜索语法用例（含错误语法、注入尝试、CJK）。
- FTS：增删改后 `comic_fts` 与 `comic_info` 一致（触发器）。
- 清理：删除 `comic` 后孤立 `comic_info` 被清理，被引用的不清理。

### 3.3 文件操作（真实文件系统）

- 重命名：空格、`#`、`&`、Unicode、大小写差异、超长名、非法字符替换。
- 整理：创建目录、移动、撤销、中断恢复（模拟运行中崩溃）。
- 删除：进废纸篓可恢复、权限不足的部分失败、只读卷。
- 库目录重命名：路径前缀更新、状态保持、失败回滚。

### 3.4 跨应用

- 书库 → 阅读器：换书（socket）、新实例（spawn）、页码定位。
- 阅读器 → 书库：进度事件、UI 增量刷新。
- 并发：两个阅读器同时打开同一漫画时的进度写回策略。

### 3.5 UI / E2E

- 首次启动向导（无库 → 创建 → 首扫 → 打开第一本）。
- 网格：20,000 项滚动、键盘导航、多选、右键菜单、拖放设封面。
- 搜索：预设、语法错误提示、清空恢复。
- 阅读器：四种方向 × 单/双页 × 点击区域（16 组）。
- 阅读器：缩放（捏合/快捷键/滑杆）→ 瓦片切换；放大镜；连续滚动。
- 主题：切换、导入/导出、重启保持。
- 整理：预览 → 应用 → 撤销（真实文件）。

---

## 4. CI 流水线

**触发**：PR、主分支推送、每日定时（跑完整基准）。

```yaml
# 概要，实际实现见 .github/workflows/ci.yml
jobs:
  rust:
    steps:
      - cargo fmt --check
      - cargo clippy --workspace --all-targets -- -D warnings
      - cargo test --workspace
      - cargo bench --workspace -- --quick      # 微基准，与基线对比
  web:
    steps:
      - ./scripts/run.sh fmt -- --check
      - ./scripts/run.sh clippy --workspace --all-targets -- -D warnings
      - ./scripts/run.sh test --workspace
  ipc-contract:
    steps:
      - ./scripts/gen-ipc.sh && git diff --exit-code
  e2e:
    steps:
      - ./scripts/bundle.sh                       # 生成两个 .app（P3-4 打包待完善）
  fixtures:
    steps:
      - ./scripts/make-fixtures.sh --small
      - cargo test --test fixtures
```

**门禁**：任一 job 失败阻断合并；`clippy -D warnings`、IPC 类型漂移、基准劣化 > 15% 均阻断。
**环境**：macOS runner（Apple Silicon）；Rust 与 Node 版本由 `rust-toolchain.toml` 与 `.nvmrc` 固定。
**缓存**：`.toolchain/cargo/registry`、`target/`。
**每日任务**：完整基准 + 大 fixture 扫描测试，结果归档到 `bench-results/<date>.json`。

---

## 5. 打包、签名与分发

### 5.1 构建

```bash
./scripts/bundle.sh                  # 开发用：debug .app → target/{KWComic,KWComicReader}.app
./scripts/package.sh                 # 发布用：release .app + 图标/关联 + ad-hoc 签名校验 + dist/KWComic-<version>.dmg
./scripts/package.sh --skip-dmg      # 只要 .app（跳过 hdiutil）
# 通用二进制（x86_64 + arm64）与 Developer ID 签名/公证仍待办（P3-4）
```

产物：`dist/KWComic/KWComicReader.app` / `KWComic.app` 与 `dist/KWComic-<version>.dmg`
（版本号取自根 `Cargo.toml`；`dist/` 不进 git）。本地迭代可只构建 `aarch64-apple-darwin` 以节省时间。

**pdfium 随包（2026-10-09，0.1.99，`docs/16` P3）**：`package.sh` 会把
`crates/app/vendor/pdfium/lib/libpdfium.dylib`（本地、gitignore）拷进两个 `.app` 的
`Contents/Frameworks/`，许可文件拷进 `Contents/Resources/licenses/pdfium-LICENSE.txt`
（`assets/licenses/`）；运行期由 `pdfium::locate_library` 的「可执行文件 `../Frameworks`」
一条命中，不需要改 rpath（按绝对路径 dlopen）。vendor 里没有 dylib 时脚本会警告并跳过——
那种包里的 PDF 会退化成「用系统程序打开」。

**CI 发布（2026-10-13）**：打 tag `v<version>` 触发 `.github/workflows/release.yml`
（macos-14）跑 `package.sh`，并把 `KWComic.dmg`（固定名，官网
`releases/latest/download/KWComic.dmg` 直链的契约）、
`KWComic-<version>-macos-arm64.dmg` 与 `SHA256SUMS.txt` 传到 GitHub Release；
tag 与 `Cargo.toml` 版本不一致时 workflow 直接失败。官网（`website/`，零构建静态站）
由 `.github/workflows/website.yml` 自动部署到 GitHub Pages（一次性设置：
仓库 Settings → Pages → Source 选「GitHub Actions」）。

### 5.2 签名与公证（分发给他人时必须）

1. 需要 Apple Developer Program 账号（$99/年），创建 **Developer ID Application** 证书并安装到钥匙串。
2. 环境变量（CI 中作为 secrets）：

```bash
export APPLE_SIGNING_IDENTITY="Developer ID Application: Your Name (TEAMID)"
export APPLE_ID="you@example.com"
export APPLE_PASSWORD="app-specific-password"   # App 专用密码
export APPLE_TEAM_ID="TEAMID"
```

3. **过渡签名（2026-12-25，0.1.131）**：没有 Developer ID 时，`package.sh` 在
   `Info.plist`、图标、许可证和 pdfium 全部就位后，先重签嵌套的 `libpdfium.dylib`，
   再以 ad-hoc 身份签整个 `.app`，并对每个 App 执行
   `codesign --verify --deep --strict`；任何一步失败都会终止打包。它修复“主程序只有
   链接器签名、App 资源封条不完整，下载后被 macOS 判为已损坏”的打包缺陷，但不提供
   Developer ID 身份，也不满足 Gatekeeper 对公开下载的信任要求（`spctl` 仍会拒绝）。

   本机可直接复核：

   ```bash
   codesign --verify --deep --strict --verbose=2 dist/KWComic/KWComic.app
   codesign --verify --deep --strict --verbose=2 dist/KWComic/KWComicReader.app
   ```

4. **正式 Developer ID 签名与公证尚未接入**（P3-4 剩余项，正式签名和公证的示例命令）：

```bash
dmg="dist/KWComic-<version>.dmg"
xcrun notarytool submit "$dmg" \
  --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID" --wait
xcrun stapler staple "$dmg"
spctl -a -vvv -t open --context context:primary-signature "$dmg"
```

5. 当前的 ad-hoc 包仅适合自用 / 预发布：`codesign` 校验封条有效，但其它机器首次打开仍可能提示
   "无法验证开发者"或"未公证"，需右键 App →「打开」或到系统设置中允许。正式公开分发
   必须在正式流程中对嵌套 dylib 与两个 `.app` 使用 Developer ID Application 签名、公证并装订。

### 5.3 版本与变更日志

- 版本号 `MAJOR.MINOR.PATCH`：**唯一来源是根 `Cargo.toml` 的 `[workspace.package] version`**
  （各 crate / apps 用 `version.workspace = true`）——书库与阅读器共用同一个版本。
  改版本只改那一处，然后跑一次 `cargo build/test` 让 `Cargo.lock` 同步（版本脚本随 P3-4 补齐）。
- **什么时候升**（2026-10-01）：**每完成一个完整功能、或完成一次优化，就把最低位（PATCH）+1**
  （`0.1.1` → `0.1.2`）；半成品不提前升。只改了一边（书库或阅读器）也要升——两个应用共用同一个版本号，
  版本不一致会互相提示。口径与自检项见 `AGENTS.md` §1「版本号」与 §5.7 第 6 条。
- 运行期怎么用：`comic-library --version` / `comic-reader --version` 打印 `应用名 版本`；
  书库「关于」对话框显示 `版本 x.y.z · 书库与阅读器共用同一版本号`；
  阅读器在**顶部工具栏最右侧角落**显示 `vx.y.z`（小字弱色，不抢控件），
  快捷键帮助浮层底部也有一行版本。
- **版本不一致提示**（2026-09-30）：书库拉起阅读器时通过 `CS_LAUNCHER_VERSION` 传自己的版本，
  阅读器比对后不一致/未知会弹提示；书库转发给**正在运行**的阅读器时走打开通道协议
  （`CS-OPEN 1 <版本>` + 路径，阅读器回包自己的版本），不一致或对方没回包（旧版本）
  时书库弹提示。接口见 `crates/core/src/open_channel.rs` 与 `crates/app/src/common.rs`。
- `CHANGELOG.md` 按"新增 / 变更 / 修复 / 性能"分类，中文优先并附英文要点。
- schema 版本记录在 `library_info` 与 `library.json`；升级时提示用户。

### 5.4 发布检查清单（每版执行）

- [ ] 版本号已同步（`Cargo.toml` / `Cargo.lock`）
- [ ] 书库与阅读器来自同一次构建（版本不一致时应用内会提示；发布包两个 `.app` 同版本）
- [ ] `./scripts/run.sh fmt -- --check` / `clippy --workspace --all-targets -D warnings` / `test --workspace` 全绿
- [ ] 完整基准通过，无未登记回归
- [ ] E2E 全量通过
- [ ] 手工清单全部执行（见第 6 节）
- [ ] 在干净 macOS 用户账户下安装 DMG 并打开（验证无开发环境依赖）
- [ ] 升级路径测试：用上一版本创建的库 → 新版本打开 → 自动备份 → 迁移成功
- [ ] 更新 `CHANGELOG.md` 与 `08-roadmap-and-tasks.md` 的任务状态
- [ ] 归档产物与基准结果（`bench-results/<version>.json`）
- [ ] 打 tag `v<version>` 触发 `.github/workflows/release.yml`：Release 里应有
      `KWComic.dmg`（固定名）、`KWComic-<version>-macos-arm64.dmg` 与 `SHA256SUMS.txt`；
      打 tag 前确认 `Cargo.toml` 版本与 tag 一致（workflow 会校验），notes 可用
      `--generate-notes` 生成后手工润色

### 5.5 回滚

- 保留上一版 DMG 与签名产物。
- 库 schema 迁移是**单向**的：回滚应用前需从 `.kwcomic/backups/` 恢复数据库；应用打开更高版本的库时会明确提示并拒绝写入。

---

## 6. 手工测试清单（每版必做）

| # | 项目 | 通过标准 |
|---|---|---|
| 1 | 触控板：双指滑动、捏合缩放、轻点两下 | 无误触，方向正确 |
| 2 | 全屏 + 双显示器 | 全屏在正确屏幕，退出恢复窗口尺寸 |
| 3 | 拖放：文件/目录/图片到窗口与卡片 | 分别触发打开 / 打开目录 / 设封面 |
| 4 | Finder 打开方式、拖到 Dock 图标 | 正确拉起并打开文件 |
| 5 | 待机：关闭窗口 → 确认进程退出、库锁文件释放 | 无残留进程与锁文件 |
| 6 | 睡眠/唤醒后继续阅读 | 页面与进度正常 |
| 7 | 外接磁盘拔出再插入 | 库恢复可用，进度保留 |
| 8 | 中英文界面切换 | 无截断、无未翻译文本 |
| 9 | 系统缩放 200% | 界面不重叠、不截断 |
| 10 | 安装包在无开发环境机器 | 正常启动 |
