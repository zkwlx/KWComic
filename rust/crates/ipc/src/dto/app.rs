use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 应用与平台信息（`app_info` 命令返回）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    /// 构建号（git describe 或 CI 构建号），本地开发为 `dev`。
    pub build: String,
    pub platform: PlatformInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlatformInfo {
    /// `macos` / `windows` / `linux`
    pub os: String,
    /// `aarch64` / `x86_64`
    pub arch: String,
    /// 系统版本字符串，取不到时为 `unknown`
    pub os_version: String,
    /// 应用数据根目录（绝对路径）
    pub app_data_dir: String,
}

/// IPC 冒烟测试（`ping` 命令）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PingResult {
    pub ok: bool,
    pub version: String,
}
