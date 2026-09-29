//! `comic-library`：书库应用入口（实现见 `src/library/`）。

fn main() -> Result<(), slint::PlatformError> {
    comic_suite_desktop::library::run()
}
