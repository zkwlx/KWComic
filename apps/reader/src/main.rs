//! `KWComicReader`（阅读器）入口；可执行文件名仍是 `comic-reader`（实现见 `src/reader/`）。
//!
//! 用法：
//!   comic-reader <漫画文件|图片目录> [--page N] [--mode single|double|continuous]
//!   comic-reader --version        # 打印 `KWComicReader <版本>`（与书库共用同一个版本）
//!
//! 性能探针：追加 `--perf-probe`（或 `CS_PERF=1`）跑完自动退出，每个阶段打一行
//! `PERF {json}`，由 `scripts/perf.sh` 汇总。

fn main() -> Result<(), Box<dyn std::error::Error>> {
    comic_suite_desktop::common::perf::mark_process_start();
    if comic_suite_desktop::common::print_version_if_requested("KWComicReader") {
        return Ok(());
    }
    comic_suite_desktop::reader::run()
}
