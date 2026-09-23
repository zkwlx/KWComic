// Windows 发布版不弹出控制台窗口；macOS/Linux 无影响。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    comic_reader_lib::run();
}
