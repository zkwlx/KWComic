//! 更新检查（`docs/03` §7.1 `updates.checkOnStart`）：只查 GitHub Releases 的最新 tag，
//! 发现新版本给一句提示——**不下载、不安装**（更新二进制暂放 GitHub Releases，见 `docs/12`）。
//!
//! 数据来源：`https://api.github.com/repos/{repo}/releases/latest`（系统 curl，见
//! `comic_core::http`）。消费方：两个应用的启动路径（`App::check_updates_on_start`）。
//!
//! 门禁：`checkOnStart` 关闭、或「网络功能」关闭（`docs/05` LIB-24：关掉后一个请求都不发）
//! 时不发请求；失败只记日志（更新检查不该打扰使用）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

/// 发布仓库（`owner/name`）：与 `git remote origin` 一致。
pub const RELEASE_REPO: &str = "zkwlx/KWComic";

/// GitHub `releases/latest` 响应 → tag 名（去掉可选的 `v` 前缀）。
pub fn parse_latest_tag(json: &str) -> Result<String, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| crate::tr!("GitHub 响应解析失败：{}", error))?;
    let tag = value
        .get("tag_name")
        .and_then(|tag| tag.as_str())
        .ok_or_else(|| crate::tr!("GitHub 响应里没有 tag_name"))?;
    Ok(tag.trim().trim_start_matches('v').to_string())
}

/// 远端版本是否比当前版本新：按 `.` 拆数字段比较（缺位当 0），数字相同再比段数。
///
/// 只用来决定「要不要提示」——不理解的形态（空串 / 非数字）一律按「不比对方新」处理，
/// 宁可漏提示也不误报。
pub fn is_newer(current: &str, remote: &str) -> bool {
    let parse = |value: &str| -> Option<Vec<u64>> {
        if value.is_empty() {
            return None;
        }
        value
            .split('.')
            .map(|part| part.parse::<u64>().ok())
            .collect::<Option<Vec<u64>>>()
    };
    let (Some(current), Some(remote)) = (parse(current), parse(remote)) else {
        return false;
    };
    let length = current.len().max(remote.len());
    for index in 0..length {
        let left = current.get(index).copied().unwrap_or(0);
        let right = remote.get(index).copied().unwrap_or(0);
        if right != left {
            return right > left;
        }
    }
    false
}

/// 给用户的一句提示（带 GitHub Releases 地址）。
pub fn notice_text(current: &str, remote: &str, repo: &str) -> String {
    crate::tr!(
        "发现新版本 {}（当前 {}）· 见 https://github.com/{}/releases",
        remote,
        current,
        repo
    )
}

/// 检查（阻塞）：`fetch_tag` 取远端 tag——抽出来是为了让单测不碰网络。
///
/// 返回 `Ok(Some(新版本))` / `Ok(None)`（已是最新或无法比较）/ `Err`（网络或解析失败）。
pub fn check_with(
    fetch_tag: impl FnOnce() -> Result<String, String>,
    current: &str,
) -> Result<Option<String>, String> {
    let remote = fetch_tag()?;
    if is_newer(current, &remote) {
        Ok(Some(remote))
    } else {
        Ok(None)
    }
}

/// 启动检查（后台线程 + `notify` 回投）。两个应用各接自己的 toast。
pub fn spawn_check_on_start(
    settings: &crate::settings::AppSettings,
    notify: impl Fn(String) + Send + 'static,
) {
    if !settings.check_on_start {
        return;
    }
    if !settings.network_enabled {
        tracing::debug!("网络功能已关闭：跳过更新检查");
        return;
    }
    let current = crate::APP_VERSION;
    std::thread::spawn(move || {
        let result = check_with(fetch_latest_tag, current);
        match result {
            Ok(Some(remote)) => {
                tracing::info!(%remote, current, "发现新版本");
                notify(notice_text(current, &remote, RELEASE_REPO));
            }
            Ok(None) => {
                tracing::debug!(current, "已是最新版本（或远端 tag 不可比较）");
            }
            Err(error) => {
                tracing::warn!(%error, "更新检查失败（不影响使用）");
            }
        }
    });
}

/// 生产实现：GitHub API 取最新 release 的 tag（失败给可读文案）。
fn fetch_latest_tag() -> Result<String, String> {
    let url = format!("https://api.github.com/repos/{RELEASE_REPO}/releases/latest");
    let user_agent = format!("KWComic/{}", crate::APP_VERSION);
    let response = comic_core::http::curl_get(&url, &user_agent)?;
    if response.status == 404 {
        // 还没有发布过 release：不是错误，只是没得比
        return Err(crate::tr!("仓库还没有 Release"));
    }
    if response.status != 200 {
        return Err(crate::tr!("GitHub 返回状态码 {}", response.status));
    }
    let body = String::from_utf8_lossy(&response.body);
    parse_latest_tag(&body)
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// 真实 GitHub `releases/latest` 响应的裁剪版（2026-10-08 用 curl 抓 `zkwlx/KWComic` 得到，
    /// 仓库还没有 Release 时另用合成 JSON 覆盖）。
    const GITHUB_RESPONSE: &str = r#"{
      "url": "https://api.github.com/repos/zkwlx/KWComic/releases/1",
      "tag_name": "v0.2.0",
      "name": "KWComic 0.2.0",
      "draft": false,
      "prerelease": false,
      "assets": []
    }"#;

    #[test]
    fn parses_tag_name_with_optional_v_prefix() {
        assert_eq!(parse_latest_tag(GITHUB_RESPONSE).expect("解析"), "0.2.0");
        assert_eq!(
            parse_latest_tag(r#"{"tag_name":"0.1.96"}"#).expect("解析"),
            "0.1.96"
        );
        assert!(parse_latest_tag("{}").is_err(), "没有 tag_name 要报错");
        assert!(parse_latest_tag("不是 JSON").is_err());
    }

    #[test]
    fn newer_compares_numerically_not_lexically() {
        assert!(is_newer("0.1.94", "0.1.95"));
        assert!(is_newer("0.1.94", "0.2.0"));
        assert!(is_newer("0.1.9", "0.1.10"), "按数字段比，不是字符串");
        assert!(is_newer("0.1", "0.1.1"), "缺位当 0");
        assert!(!is_newer("0.1.95", "0.1.95"), "相同不提示");
        assert!(!is_newer("0.1.95", "0.1.94"), "更老不提示");
        assert!(!is_newer("0.1.95", "0.1.95-beta.1"), "非数字段不猜");
        assert!(!is_newer("0.1.95", ""), "空 tag 不提示");
    }

    #[test]
    fn check_reports_only_newer_versions_and_surfaces_errors() {
        let older = check_with(|| Ok("0.1.94".to_string()), "0.1.95").expect("检查");
        assert!(older.is_none());
        let newer = check_with(|| Ok("0.1.96".to_string()), "0.1.95").expect("检查");
        assert_eq!(newer.as_deref(), Some("0.1.96"));
        let failed = check_with(|| Err("网络不通".to_string()), "0.1.95");
        assert!(failed.is_err(), "网络失败要能区分（日志用）");
    }

    #[test]
    fn notice_points_at_github_releases() {
        let text = notice_text("0.1.95", "0.1.96", RELEASE_REPO);
        assert!(text.contains("0.1.96") && text.contains("0.1.95"));
        assert!(
            text.contains("https://github.com/zkwlx/KWComic/releases"),
            "提示里要带 Releases 地址：{text}"
        );
    }
}
