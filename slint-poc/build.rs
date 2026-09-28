//! 编译期把 `ui/*.slint` 编译进二进制（docs/11 第 2.2 节：无 WebView、无 dev server）。
//!
//! 入口是 `ui/all.slint`：它 import 了书库与阅读器两个窗口，`include_modules!()` 一次拿到全部组件。

fn main() {
    let config = slint_build::CompilerConfiguration::new();
    if let Err(error) = slint_build::compile_with_config("ui/all.slint", config) {
        eprintln!("Slint 编译失败: {error}");
        std::process::exit(1);
    }
}
