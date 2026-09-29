//! `comic-reader`：阅读器入口（Slint + Skia，实现见 `src/reader/`）。
//!
//! 用法：
//!   comic-reader <漫画文件|图片目录> [--page N] [--mode single|double|continuous]

fn main() -> Result<(), Box<dyn std::error::Error>> {
    comic_library_slint::reader::run()
}
