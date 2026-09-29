//! `comic-library`：书库应用入口（实现见 `src/library/`）。
//!
//! 性能探针：`comic-library <库目录> --perf-probe`（或 `CS_PERF=1`）跑完自动退出，
//! 每个阶段打一行 `PERF {json}`，由 `scripts/perf.sh` 汇总。

fn main() -> Result<(), slint::PlatformError> {
    comic_suite_desktop::common::perf::mark_process_start();
    comic_suite_desktop::library::run()
}
