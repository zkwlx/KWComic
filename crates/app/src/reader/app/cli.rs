//! 阅读器的命令行参数（`docs/06` 的启动参数）。
//!
//! 子模块（`crates/app/src/reader/app.rs`）。数据来源：`std::env::args`；
//! 消费方：`App::start`（要不要打开指定文件）与 `reader::run`（单实例转发时取路径）。

use super::*;

/// 命令行参数：`<path> [--page N] [--mode single|double|continuous]`。
pub(super) fn parse_arguments() -> (Option<PathBuf>, Option<u32>, Option<ViewMode>) {
    let mut path = None;
    let mut page = None;
    let mut mode = None;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--page" => page = arguments.next().and_then(|value| value.parse().ok()),
            "--mode" => {
                mode = match arguments.next().as_deref() {
                    Some("single") => Some(ViewMode::Single),
                    Some("continuous") => Some(ViewMode::Continuous),
                    Some("double") => Some(ViewMode::Double),
                    Some("tile") => Some(ViewMode::Tile),
                    _ => None,
                }
            }
            other if !other.starts_with('-') => path = Some(PathBuf::from(other)),
            _ => {}
        }
    }
    (path, page, mode)
}

/// 命令行里的漫画路径（启动早期判断「要不要把请求转发给已有实例」时用）。
pub fn cli_path() -> Option<PathBuf> {
    parse_arguments().0
}
