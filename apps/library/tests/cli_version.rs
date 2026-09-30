//! `comic-library --version`：打印与阅读器共用的同一个版本号（根 `Cargo.toml` 的 workspace 版本）。

use std::process::Command;

#[test]
fn version_flag_prints_shared_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_comic-library"))
        .arg("--version")
        .output()
        .expect("运行 comic-library --version");
    assert!(output.status.success(), "退出码应为 0：{:?}", output.status);
    let stdout = String::from_utf8(output.stdout).expect("UTF-8 输出");
    assert_eq!(
        stdout.trim(),
        format!("comic-library {}", env!("CARGO_PKG_VERSION")),
        "版本号应来自 workspace 版本（两个应用共用）"
    );
}
