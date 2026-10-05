//! Comic Vine 客户端（LIB-25） 单测（`crates/library/src/comicvine.rs` 的子模块）。

use super::*;

/// mock 传输：按 URL 关键词返回录制好的 fixture，并记录调用顺序（不发真网络请求）。
struct MockTransport {
    responses: Vec<(String, u16, String)>,
    seen: std::sync::Arc<Mutex<Vec<String>>>,
}

impl MockTransport {
    fn new(responses: Vec<(&str, u16, &str)>) -> Self {
        Self {
            responses: responses
                .into_iter()
                .map(|(needle, status, body)| (needle.to_string(), status, body.to_string()))
                .collect(),
            seen: std::sync::Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// 供测试在把传输交给客户端后仍能读调用记录。
    fn calls_handle(&self) -> std::sync::Arc<Mutex<Vec<String>>> {
        std::sync::Arc::clone(&self.seen)
    }
}

impl ComicVineTransport for MockTransport {
    fn get(&self, url: &str) -> Result<TransportResponse, LibraryError> {
        self.seen.lock().expect("锁").push(url.to_string());
        for (needle, status, body) in &self.responses {
            if url.contains(needle.as_str()) {
                return Ok(TransportResponse {
                    status: *status,
                    body: body.clone().into_bytes(),
                });
            }
        }
        Ok(TransportResponse {
            status: 404,
            body: Vec::new(),
        })
    }
}

/// 记录请求的等待时长（不真的睡）；可克隆后共享给客户端。
#[derive(Default, Clone)]
struct RecordingSleep(std::sync::Arc<Mutex<Vec<Duration>>>);

impl RecordingSleep {
    fn slept(&self) -> Vec<Duration> {
        self.0.lock().expect("锁").clone()
    }
}

impl Sleep for RecordingSleep {
    fn sleep(&self, duration: Duration) {
        self.0.lock().expect("锁").push(duration);
    }
}

const VOLUMES_FIXTURE: &str = r#"{
    "status_code": 1,
    "results": [{
        "id": 18166,
        "name": "Starfall",
        "start_year": 2019,
        "publisher": {"name": "Sky Press"},
        "count_of_issues": 12,
        "description": "A long running series.",
        "image": {"medium_url": "https://example.invalid/volume.jpg"}
    }]
}"#;

const ISSUES_FIXTURE: &str = r#"{
    "status_code": 1,
    "results": [{
        "id": 900001,
        "issue_number": "7",
        "name": "The Long Night",
        "cover_date": "2021-03-01",
        "store_date": "2021-02-10",
        "description": "Issue seven.",
        "person_credits": [
            {"name": "Smith", "role": "writer"},
            {"name": "Lee", "role": "penciller,cover"},
            {"name": "Jones", "role": "editor"}
        ],
        "character_credits": [{"name": "Aria"}],
        "team_credits": [{"name": "Night Watch"}],
        "location_credits": [{"name": "Orbital Station"}],
        "story_arc_credits": [{"name": "Cold Orbit"}],
        "image": {"medium_url": "https://example.invalid/issue-7.jpg"}
    }]
}"#;

#[test]
fn throttles_and_retries_with_backoff() {
    let transport = MockTransport::new(vec![
        ("/volumes/", 500, "{}"),
        ("/issues/", 200, ISSUES_FIXTURE),
    ]);
    let sleeper = RecordingSleep::default();
    let client = ComicVineClient::with_policy(
        Box::new(transport),
        "test-key",
        ComicVinePolicy::default(),
        Box::new(sleeper.clone()),
    );

    // 5xx 会重试 3 次：共 1 次失败 + 2 次退避后仍失败 → 报错
    let err = client.search_volumes("Starfall").expect_err("5xx 应报错");
    assert!(err.to_string().contains("HTTP 500"), "实际：{err}");
    let slept = sleeper.slept();
    assert!(
        slept.contains(&Duration::from_secs(1)) && slept.contains(&Duration::from_secs(4)),
        "应按 1s/4s 指数退避：{slept:?}"
    );
}

#[test]
fn pauses_sixty_seconds_on_rate_limit_then_retries() {
    let transport = MockTransport::new(vec![
        ("/volumes/", 420, "{}"),
        ("retry", 200, VOLUMES_FIXTURE),
    ]);
    let sleeper = RecordingSleep::default();
    let client = ComicVineClient::with_policy(
        Box::new(transport),
        "test-key",
        ComicVinePolicy::default(),
        Box::new(sleeper.clone()),
    );

    // 第一次 420 → 暂停 60s 后重试（mock 第二次仍返回 420 → 报限流）
    let err = client.search_volumes("Starfall").expect_err("限流应报错");
    assert!(err.to_string().contains("限流"), "实际：{err}");
    assert!(client.was_rate_limited());
    let slept = sleeper.slept();
    assert!(
        slept.contains(&Duration::from_secs(60)),
        "应按 60s 暂停：{slept:?}"
    );
}

#[test]
fn reports_invalid_key_and_missing_key() {
    let transport = MockTransport::new(vec![("/volumes/", 401, "{}")]);
    let client = ComicVineClient::with_policy(
        Box::new(transport),
        "",
        ComicVinePolicy::default(),
        Box::new(RecordingSleep::default()),
    );
    let err = client
        .search_volumes("Starfall")
        .expect_err("空 Key 应报错");
    assert!(err.to_string().contains("未配置"), "实际：{err}");

    let transport = MockTransport::new(vec![("/volumes/", 401, "{}")]);
    let client = ComicVineClient::with_policy(
        Box::new(transport),
        "bad-key",
        ComicVinePolicy::default(),
        Box::new(RecordingSleep::default()),
    );
    let err = client.search_volumes("Starfall").expect_err("401 应报错");
    assert!(err.to_string().contains("API Key 无效"), "实际：{err}");
}

#[test]
fn encodes_query_and_sends_api_key() {
    let transport = MockTransport::new(vec![("/volumes/", 200, VOLUMES_FIXTURE)]);
    let calls_handle = transport.calls_handle();
    let client = ComicVineClient::with_policy(
        Box::new(transport),
        "test-key",
        ComicVinePolicy::default(),
        Box::new(RecordingSleep::default()),
    );
    client.search_volumes("星落 7").expect("搜索");
    let calls = calls_handle.lock().expect("锁").clone();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].contains("api_key=test-key"));
    assert!(
        calls[0].contains("filter=name:%E6%98%9F%E8%90%BD%207"),
        "中文与空格应百分号编码：{}",
        calls[0]
    );
}

#[test]
fn applies_issue_only_filling_empty_fields_by_default() {
    use crate::metadata_edit::MetadataPatch;
    use std::io::Write;

    let dir = tempfile::tempdir().expect("tempdir");
    let store = crate::store::LibraryStore::create(dir.path(), "测试库").expect("建库");
    let path = dir.path().join("book.cbz");
    let file = std::fs::File::create(&path).expect("创建");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("ComicInfo.xml", options).expect("条目");
    writer
        .write_all("<ComicInfo><Series>我自己写的</Series></ComicInfo>".as_bytes())
        .expect("元数据");
    writer.start_file("001.png", options).expect("条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(6, 9, image::Rgba([1, 2, 3, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码");
    writer.write_all(&png).expect("图片");
    writer.finish().expect("收尾");
    crate::scan::scan_library(&store, crate::scan::ScanOptions::default()).expect("扫描");
    let comic_id = store.list_comics(1).expect("列表")[0].id;

    let volume = VolumeHit {
        id: 18166,
        name: "Starfall".to_string(),
        publisher: "Sky Press".to_string(),
        ..VolumeHit::default()
    };
    let issue = IssueHit {
        id: 900001,
        issue_number: "7".to_string(),
        title: "The Long Night".to_string(),
        store_date: "2021-02-10".to_string(),
        description: "Issue seven.".to_string(),
        writers: vec!["Smith".to_string()],
        pencillers: vec!["Lee".to_string()],
        ..IssueHit::default()
    };

    // 默认只填空字段：已填的 series 保持用户值，其余字段补齐
    let written = store
        .apply_comicvine_issue(comic_id, &volume, &issue, false, 1_700_000_000)
        .expect("应用");
    assert!(written >= 5, "应写入多个空白字段，实际 {written}");
    let detail = store.metadata_detail(comic_id).expect("详情");
    assert_eq!(detail.series, "我自己写的", "默认不覆盖已有值");
    assert_eq!(detail.number, "7");
    assert_eq!(detail.title, "The Long Night");
    assert_eq!(detail.writer, "Smith");
    assert_eq!(detail.penciller, "Lee");
    assert_eq!(detail.publisher, "Sky Press");
    assert_eq!(detail.year, Some(2021));

    // 覆盖开关打开时连已有值一起替换
    let written = store
        .apply_comicvine_issue(comic_id, &volume, &issue, true, 1_700_000_100)
        .expect("覆盖应用");
    assert!(written >= 5);
    let detail = store.metadata_detail(comic_id).expect("详情");
    assert_eq!(detail.series, "Starfall", "覆盖模式写入抓取值");

    // 空结果（既无新值也无覆盖）不应写库
    let empty = IssueHit::default();
    let written = store
        .apply_comicvine_issue(
            comic_id,
            &VolumeHit::default(),
            &empty,
            false,
            1_700_000_200,
        )
        .expect("空应用");
    assert_eq!(written, 0);
    // 让 MetadataPatch 的导入不被误判为未使用
    let _ = MetadataPatch::default();
}
