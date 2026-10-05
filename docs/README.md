# KWComic 开发文档索引

> **本目录是唯一权威的需求与设计来源（single source of truth）。**
> 后续参与开发的 AI 代理（以及人类开发者）必须先读本文件，按其中的阅读顺序加载文档，再开始写代码。

---

## 1. 这个项目是什么

**KWComic**（工作名，可随时改）是一套 macOS 优先的漫画管理与阅读应用，用 **Slint + Rust** 实现（单进程本体，无 WebView、无 JS），功能对标开源项目 **YACReader**（C++/Qt，GPL-3.0）。参考源码已克隆在仓库外的兄弟目录：`/Users/zkw/ai/Comic/yacreader`（**只读参考，禁止复制其 GPL 代码进本项目**，见 `10-agent-workflow.md`）。

> **架构现状（2026-09-29）**：Tauri / React / TS 资产**已退役**（清单与执行记录见
> [`14-tauri-retirement.md`](./14-tauri-retirement.md)），仓库只剩 `crates/*` 共享核心与
> `apps/` 的两个 Slint 应用；`11`/`12`/`13` 是迁移期的过程文档，原地保留作历史与路线参考。

它由**两个独立应用**组成，与 YACReader 的产品结构一致：

| 应用 | 对标 | 职责 |
|---|---|---|
| **Comic Library**（书库管理） | YACReaderLibrary | 建立书库、扫描入库、元数据、封面、标签/阅读列表、搜索、排序、重命名整理、备份修复、启动阅读器 |
| **Comic Reader**（阅读器） | YACReader | 打开并阅读漫画（CBZ/CBR/CB7/CBT/PDF/图片文件夹/EPUB），翻页、缩放、双页、连续滚动、放大镜、书签、图像调整、主题、快捷键 |

两者共享一套 Rust 核心库与一套 TypeScript UI 组件库；阅读器**可以脱离书库独立使用**（双击打开文件即可阅读）。

---

## 2. 文档地图

按依赖顺序阅读。标 ✅ 的是**开工前必读**。

| 文件 | 内容 | 读者 |
|---|---|---|
| ✅ [`01-product-spec.md`](./01-product-spec.md) | 产品定位、范围、**功能优先级总表（P0–P3）**、关键决策与待确认项、术语表 | 所有人 |
| ✅ [`02-architecture.md`](./02-architecture.md) | 技术选型与版本锁定、仓库结构、进程/线程模型、IPC、自定义协议、缓存、并发、错误处理、性能预算 | 所有人 |
| ✅ [`03-data-model.md`](./03-data-model.md) | 库目录布局、**完整 SQLite DDL**、字段语义、ComicInfo.xml v2.0 映射、设置项清单、迁移与备份 | 后端/数据 |
| ✅ [`04-formats-and-imaging.md`](./04-formats-and-imaging.md) | 格式支持矩阵、`PageSource` 抽象、解压后端、页序规范化、**图像渲染管线与性能预算**、PDF/EPUB 方案 | 后端/图形 |
| ✅ [`05-library-features.md`](./05-library-features.md) | 书库应用的**逐条功能详规**（ID / 优先级 / 交互 / 数据 / 边界 / 验收标准） | 功能开发 |
| ✅ [`06-reader-features.md`](./06-reader-features.md) | 阅读器的**逐条功能详规** | 功能开发 |
| [`07-ui-ux-and-shortcuts.md`](./07-ui-ux-and-shortcuts.md) | 界面布局线框、组件清单、交互细节、快捷键全表、主题系统、i18n | 前端 |
| [`08-roadmap-and-tasks.md`](./08-roadmap-and-tasks.md) | 里程碑 M0–M8、任务分解、依赖顺序、每个里程碑的验收门槛 | 所有人 |
| [`09-testing-and-release.md`](./09-testing-and-release.md) | 测试策略（单元/集成/E2E/性能/手工）、CI、打包、签名与公证、发布流程 | 所有人 |
| [`10-agent-workflow.md`](./10-agent-workflow.md) | **给后续 AI 代理的工作规范**：任务选择、TDD 流程、提交规范、完成定义、禁止事项 | AI 代理 |
| [`11-slint-migration-plan.md`](./11-slint-migration-plan.md) | Tauri → Slint 迁移方案：架构、里程碑、任务清单与验收门槛（**迁移已完成，保留作历史**） | 所有人 |
| [`12-slint-gap-analysis.md`](./12-slint-gap-analysis.md) | **Slint 原型 vs 旧版的功能差距盘点**：逐条命令映射、风险登记、P0–P3 补齐路线（**旧版基线已退役，保留作历史对照与待办来源**） | 所有人 |
| [`13-slint-dev-setup.md`](./13-slint-dev-setup.md) | **Slint 原型开发环境搭建**（新机器从零到能改代码：本地工具链、Skia 预编译、换源、自检与排障） | 开发者/AI 代理 |
| [`14-tauri-retirement.md`](./14-tauri-retirement.md) | **Tauri / TS 资产退役清理清单与执行记录**（逐项删除清单、依赖收敛、执行批次与验收断言） | 所有人 |
| [`15-code-health-refactor.md`](./15-code-health-refactor.md) | **代码健康度体检与重构清单**（R1–R15：死代码 / 半迁移、模块化、概念两处家、并发与错误处理；含证据命令、批次与验收标准） | 所有人 / 执行重构的 AI 代理 |
| [`16-pdf-support-plan.md`](./16-pdf-support-plan.md) | **PDF 支持工作规划**（pdfium：现状盘点、设计决策、P0–P3 分期任务与验收、打包/签名/许可风险） | 所有人 / 接手 PDF 的 AI 代理 |
| [`17-reference-feature-gap.md`](./17-reference-feature-gap.md) | **对标开源漫画应用的能力差距梳理**（Komga/Kavita/Calibre/Mihon/YACReader 等；分三档列出未做功能、证据与建议顺序，**不改变规格**） | 所有人 / 排期的产品决策 |
| [`appendix-a-yacreader-inventory.md`](./appendix-a-yacreader-inventory.md) | YACReader 源码功能盘点与证据（表结构、模块、字符串清单、变更日志要点） | 需要追溯需求来源时 |

---

## 3. AI 代理的阅读顺序

首次进入本项目：

1. 读本文件 → 2. `01-product-spec.md` → 3. `10-agent-workflow.md` → 4. 从 `08-roadmap-and-tasks.md` 领取一个**未完成**任务 → 5. 按任务涉及领域读 `02`–`07` 中的对应章节 → 6. 开始 TDD 开发。

**不要**在没有读完 `10-agent-workflow.md` 的情况下修改代码。

---

## 4. 声明优先级（冲突时以谁为准）

1. 用户（项目所有者）的即时指令
2. 本目录文档（`01`–`07` 是规格，`08` 是排期，`10` 是流程）
3. 代码注释与提交信息
4. `/Users/zkw/ai/Comic/yacreader` 参考源码（仅供理解功能意图，**不是规范**）

任何与文档冲突的实现都必须先改文档再改代码，改文档时在对应小节追加变更说明。

---

## 5. 状态标记约定

文档中的优先级标记（详见 `01-product-spec.md` 第 4 节）：

| 标记 | 含义 |
|---|---|
| **P0** | MVP 必须完成，没有它应用不可用；M1–M3 交付 |
| **P1** | 完整体验的核心功能，对标 YACReader 的主要特性；M4–M5 交付 |
| **P2** | 增强功能，可推迟；M6–M8 交付 |
| **P3** | 明确不在当前范围（记录在案，避免重复讨论） |

任务状态：`未开始` / `进行中` / `已完成` / `阻塞（原因）`。任务状态维护在 `08-roadmap-and-tasks.md`。

---

## 6. 术语表

| 术语 | 含义 |
|---|---|
| **库 / Library** | 用户指定一个根目录，KWComic 在其中建立索引，形成一套漫画集合。库的元数据存在根目录下的 `.kwcomic/` 中 |
| **Comic Info** | 一部漫画的元数据记录（可被同一文件的多个副本共享，按内容哈希去重） |
| **ComicInfo.xml** | ComicRack 提出的漫画元数据标准，嵌入在压缩包内；本项目的权威 schema 为 anansi-project 的 **v2.0**（`ComicInfo.xsd`） |
| **PageSource** | 抽象"一页数据从哪里来"的 Rust trait，统一压缩包、文件夹、PDF、EPUB |
| **页面瓦片（tile）** | 放大查看时按需裁剪出的原始分辨率图像块，用于高倍缩放下保持清晰且内存可控 |
| **Fit 模式** | 适配宽度 / 适配高度 / 适配整页 / 原始尺寸四类显示方式 |
| **阅读列表 / Reading List** | 用户手工维护的有序漫画集合（对标 YACReader 的 reading list） |
| **标签 / Label** | 带颜色的分类标记，一部漫画可属于多个标签 |
| **默认列表 / Default List** | 系统内置的特殊列表：收藏（Favorites）、继续阅读（Continue Reading）等 |
| **组织（Organize）** | 按元数据模板批量重命名文件、移动进文件夹的操作，带撤销日志 |
| **报告（Journal）** | 文件操作的可撤销记录，保存在库目录中 |

---

## 7. 变更记录

| 日期 | 变更 |
|---|---|
| 2026-09-23 | 初版：完成产品规格、架构、数据模型、格式与图像管线、两个应用的功能详规、路线图、测试与发布、AI 工作规范、YACReader 盘点附录 |
