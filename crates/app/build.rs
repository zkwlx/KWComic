//! 编译期把 `ui/*.slint` 编译进二进制（docs/11 第 2.2 节：无 WebView、无 dev server）。
//!
//! 入口是 `ui/all.slint`：它 import 了书库与阅读器两个窗口，`include_modules!()` 一次拿到全部组件。

fn main() {
    // 界面文案走 `@tr(...)` + 编译进二进制的 gettext 目录（docs/07 §7 / docs/12 GAP-P2-4）：
    // 目录名是语言（`en`），文件名是包名（slint-build 的默认 translation domain），
    // 默认上下文取组件名，这里统一关掉（一个中文串只对应一条翻译）。
    let config = slint_build::CompilerConfiguration::new()
        .with_bundled_translations("ui/i18n")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    if let Err(error) = slint_build::compile_with_config("ui/all.slint", config) {
        eprintln!("Slint 编译失败: {error}");
        std::process::exit(1);
    }
}
