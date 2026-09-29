# bench-results：历史基准记录

本目录保存**历史测量结果**，用于追溯性能演进；其中一部分来自已退役的实现路线：

| 文件 | 来源 |
|---|---|
| `baseline.json`、`imaging-encoding.json`、`library-query.json` | `comic-imaging` / `comic-library-core` 的 criterion 基准（**仍然有效**，与 UI 技术栈无关） |
| `m6-perf-2026-09-27.json` | M6 收尾时的真机测量（Tauri 版，**历史**） |
| `ui-perf.json` | Tauri + WebView 前端（Vite 构建 + `web/packages/library-app/src/perf-probe.ts`）的网格性能探针结果（**历史**） |
| `p3-3-<时间戳>.txt` | Slint 版 criterion 基准的原始输出（`scripts/bench.sh`，quick 模式；2026-09-29 起） |
| `p3-3-app-<时间戳>.{json,raw.txt}` | Slint 版**应用级探针**（`scripts/perf.sh`：冷启动/首次翻页/连翻/缩放/滚动派发成本/内存）；口径与限制见 `crates/app/src/common/perf.rs` 与 `docs/12` §7.2 |

退役 Tauri/TS 资产后（见 `docs/14-tauri-retirement.md`），旧前端探针与构建产物已删除；
新的 Slint 版性能基线按 `docs/11` §10.4 的协议重跑后另存新文件（GAP-P3-3）。

`bench-results/2*.json` 被 `.gitignore` 忽略（本地临时结果不进仓库）。
