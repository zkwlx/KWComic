//! 平台信息（macOS 细节集中在此，便于跨平台编译）。

/// 操作系统标识：`macos` / `windows` / `linux` / 其它。
pub fn os_name() -> String {
    std::env::consts::OS.to_string()
}

/// CPU 架构：`aarch64` / `x86_64` 等。
pub fn arch() -> String {
    std::env::consts::ARCH.to_string()
}

/// 系统版本字符串；取不到时返回 `unknown`（不阻塞启动）。
pub fn os_version() -> String {
    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !text.is_empty() {
                    return text;
                }
            }
        }
        "unknown".to_string()
    }
    #[cfg(not(target_os = "macos"))]
    {
        "unknown".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_current_platform() {
        assert_eq!(os_name(), std::env::consts::OS);
        assert!(!arch().is_empty());
        let version = os_version();
        assert!(!version.is_empty(), "版本字符串不应为空");
        #[cfg(target_os = "macos")]
        assert!(
            version == "unknown" || version.chars().next().is_some_and(|c| c.is_ascii_digit()),
            "macOS 版本应形如 26.6: {version}"
        );
    }
}
