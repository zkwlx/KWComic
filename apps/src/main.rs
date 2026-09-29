//! `comic-library-slint`：书库应用入口（实现见 `src/library/`）。

fn main() -> Result<(), slint::PlatformError> {
    comic_library_slint::library::run()
}
