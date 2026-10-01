//! `KWComic`（书库）应用入口；可执行文件名仍是 `comic-library`（实现见 `src/library/`）。
//!
//! 用法：`comic-library [库目录]`；`comic-library --version` 打印 `KWComic <版本>`（与阅读器共用同一个版本）。
//!
//! 性能探针：`comic-library <库目录> --perf-probe`（或 `CS_PERF=1`）跑完自动退出，
//! 每个阶段打一行 `PERF {json}`，由 `scripts/perf.sh` 汇总。

fn main() -> Result<(), slint::PlatformError> {
    comic_suite_desktop::common::perf::mark_process_start();
    if comic_suite_desktop::common::print_version_if_requested("KWComic") {
        return Ok(());
    }
    comic_suite_desktop::library::run()
}
