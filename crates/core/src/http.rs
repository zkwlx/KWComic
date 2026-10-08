//! 系统 `curl` 的极简 HTTP GET：GitHub Releases、Comic Vine 等共用。
//!
//! 数据来源：`/usr/bin/curl` 的输出。消费方：`comic_library_core::comicvine::CurlTransport`
//! 与桌面应用的更新检查（`crates/app/src/common/update_check.rs`）。
//!
//! 为什么用系统 curl：macOS 自带、TLS / 代理 / 证书都跟着系统走，避免为几次请求引入
//! Rust TLS 依赖（`docs/02` 的依赖纪律）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

/// 一次 HTTP GET 的结果：状态码 + 原始字节（调用方自己解 JSON / 图片）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

/// `curl` 输出 → 响应：`stdout` 的**末行**是 `--write-out "\n%{http_code}"` 写的状态码。
///
/// 纯函数，单测直接覆盖（含没有状态行的兜底、空 body、非 UTF-8 body）。
pub fn parse_curl_output(stdout: &[u8]) -> HttpResponse {
    match stdout.iter().rposition(|byte| *byte == b'\n') {
        Some(index) => HttpResponse {
            status: String::from_utf8_lossy(&stdout[index + 1..])
                .trim()
                .parse::<u16>()
                .unwrap_or(0),
            body: stdout[..index].to_vec(),
        },
        None => HttpResponse {
            status: 0,
            body: stdout.to_vec(),
        },
    }
}

/// GET `url`：20s 超时、跟随重定向、静默（错误进 stderr）。
///
/// `user_agent` 会作为 `User-Agent` 发出（GitHub API 要求请求带 UA）。
/// 错误：curl 起不来 / 失败且没有任何输出 → `Err`（文案可直接给日志或用户）。
pub fn curl_get(url: &str, user_agent: &str) -> Result<HttpResponse, String> {
    let output = std::process::Command::new("/usr/bin/curl")
        .args([
            "--silent",
            "--show-error",
            "--location",
            "--max-time",
            "20",
            "--user-agent",
            user_agent,
            "--write-out",
            "\n%{http_code}",
            url,
        ])
        .output()
        .map_err(|error| format!("无法执行 curl: {error}"))?;
    if !output.status.success() && output.stdout.is_empty() {
        return Err(format!(
            "请求失败：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(parse_curl_output(&output.stdout))
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn parses_body_and_trailing_status() {
        let response = parse_curl_output(b"{\"tag_name\":\"v0.1.95\"}\n200");
        assert_eq!(response.status, 200);
        assert_eq!(response.body, b"{\"tag_name\":\"v0.1.95\"}".to_vec());

        // body 里自带换行（JSON 常见）：只有最后一行才是状态码
        let multiline = parse_curl_output(b"line1\nline2\n404");
        assert_eq!(multiline.status, 404);
        assert_eq!(multiline.body, b"line1\nline2".to_vec());
    }

    #[test]
    fn falls_back_when_status_is_missing_or_broken() {
        let missing = parse_curl_output(b"body-without-status-line");
        assert_eq!(missing.status, 0, "没有状态行按 0（调用方按失败处理）");
        let broken = parse_curl_output(b"body\nnot-a-number");
        assert_eq!(broken.status, 0);
        assert_eq!(broken.body, b"body".to_vec());
    }

    #[test]
    fn keeps_binary_bodies() {
        // 封面图这类二进制也要原样带回来（历史行为：同一传输既送 JSON 也送图片）
        let bytes = vec![0xff, 0x00, 0xfe, b'\n', b'2', b'0', b'0'];
        let response = parse_curl_output(&bytes);
        assert_eq!(response.status, 200);
        assert_eq!(response.body, vec![0xff, 0x00, 0xfe]);
    }
}
