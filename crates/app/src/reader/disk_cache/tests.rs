// 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! 磁盘交付缓存的单元测试：写入/命中、LRU 预算、清空、降级。

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{DiskPageCache, digest};

fn open(dir: &Path, capacity_bytes: u64) -> DiskPageCache {
    DiskPageCache::open(
        &dir.join("page-cache.db"),
        &dir.join("pages"),
        capacity_bytes,
    )
    .expect("打开缓存")
}

/// 写入是后台线程做的，测试里轮询到期望条数（最多 5 秒）。
fn wait_entries(cache: &DiskPageCache, expected: u64) {
    wait_for(cache, &format!("entries={expected}"), |stats| {
        stats.entries == expected
    });
}

/// 轮询到某个条件成立（写入与淘汰都在后台线程里）。
fn wait_for(cache: &DiskPageCache, what: &str, condition: impl Fn(&super::PageCacheStats) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let stats = cache.stats();
        if condition(&stats) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "等待超时（{what}）：entries={} bytes={}",
            stats.entries,
            stats.bytes
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn pixels(len: usize) -> Arc<Vec<u8>> {
    Arc::new(vec![7u8; len])
}

#[test]
fn store_then_get_round_trip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cache = open(dir.path(), 1024 * 1024);
    let key = digest("session=abc|page=1");
    cache.store(key.clone(), pixels(64), 4, 4);
    wait_entries(&cache, 1);

    let hit = cache.get(&key).expect("应命中");
    assert_eq!(hit.width, 4);
    assert_eq!(hit.height, 4);
    assert_eq!(hit.pixels.len(), 64);
    assert_eq!(cache.stats().bytes, 64);
    assert!(cache.get(&digest("session=abc|page=2")).is_none());
}

#[test]
fn evicts_oldest_to_fit_budget() {
    let dir = tempfile::tempdir().expect("tempdir");
    // 预算 200 字节；每步都等到「只有淘汰之后才会出现的占用值」，避免竞态
    let cache = open(dir.path(), 200);
    cache.store(digest("page=1"), pixels(100), 5, 5);
    wait_entries(&cache, 1);
    cache.store(digest("page=2"), pixels(100), 5, 5);
    wait_entries(&cache, 2);

    // 再写 50 字节：200 + 50 = 250 → 只淘汰最旧的 page1（刚好够）
    cache.store(digest("page=3"), pixels(60), 5, 3);
    wait_for(&cache, "bytes=160", |stats| stats.bytes == 160);
    assert!(cache.get(&digest("page=1")).is_none(), "最旧的应先被淘汰");
    assert!(cache.get(&digest("page=2")).is_some());
    assert!(cache.get(&digest("page=3")).is_some());

    // 再写 120 字节：150 + 120 = 270 → 淘汰 page2
    cache.store(digest("page=4"), pixels(120), 5, 6);
    wait_for(&cache, "bytes=180", |stats| stats.bytes == 180);
    assert!(cache.get(&digest("page=2")).is_none());

    // 收紧预算到 150：180 → 120，淘汰最旧的 page3
    cache.set_capacity_bytes(150);
    wait_for(&cache, "entries=1 且 bytes=120", |stats| {
        stats.entries == 1 && stats.bytes == 120
    });
    assert!(cache.get(&digest("page=3")).is_none());
    assert!(cache.get(&digest("page=4")).is_some());
}

#[test]
fn zero_capacity_clears_and_disables() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cache = open(dir.path(), 1024);
    cache.store(digest("page=1"), pixels(32), 4, 2);
    wait_entries(&cache, 1);

    cache.set_capacity_bytes(0);
    assert_eq!(cache.stats().entries, 0, "改成 0 应清空");
    assert_eq!(cache.stats().bytes, 0);
    cache.store(digest("page=2"), pixels(32), 4, 2);
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(cache.stats().entries, 0, "容量 0 时不再写入");
    assert!(cache.get(&digest("page=2")).is_none());
}

#[test]
fn clear_removes_entries_and_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cache = open(dir.path(), 1024 * 1024);
    cache.store(digest("page=1"), pixels(16), 2, 2);
    wait_entries(&cache, 1);

    cache.clear();
    assert_eq!(cache.stats().entries, 0);
    assert_eq!(cache.stats().bytes, 0);
    let leftover = std::fs::read_dir(dir.path().join("pages"))
        .map(|entries| entries.filter_map(Result::ok).count())
        .unwrap_or(0);
    assert_eq!(leftover, 0, "页文件也应被删掉");
}

#[test]
fn missing_file_is_dropped_on_get() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cache = open(dir.path(), 1024 * 1024);
    let key = digest("page=1");
    cache.store(key.clone(), pixels(16), 2, 2);
    wait_entries(&cache, 1);

    // 模拟系统清理缓存目录：文件没了，索引还在
    let files_dir = dir.path().join("pages");
    for entry in std::fs::read_dir(&files_dir).expect("列目录") {
        let entry = entry.expect("条目");
        if entry.path().is_dir() {
            for inner in std::fs::read_dir(entry.path()).expect("列子目录") {
                std::fs::remove_file(inner.expect("文件").path()).expect("删文件");
            }
        }
    }
    assert!(cache.get(&key).is_none(), "文件丢了就不命中");
    assert_eq!(cache.stats().entries, 0, "顺手清掉索引里的死条目");
}

#[test]
fn reopen_keeps_entries() {
    let dir = tempfile::tempdir().expect("tempdir");
    let key = digest("page=1");
    {
        let cache = open(dir.path(), 1024 * 1024);
        cache.store(key.clone(), pixels(24), 3, 2);
        wait_entries(&cache, 1);
    }
    let reopened = open(dir.path(), 1024 * 1024);
    assert!(reopened.get(&key).is_some(), "重启后仍应命中");
}

#[test]
fn digest_is_stable_hex() {
    let one = digest("session=f:abc:123|page=7");
    assert_eq!(one, digest("session=f:abc:123|page=7"));
    assert_ne!(one, digest("session=f:abc:123|page=8"));
    assert_eq!(one.len(), 40);
    assert!(one.chars().all(|character| character.is_ascii_hexdigit()));
}
