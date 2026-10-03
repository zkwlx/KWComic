//! 深度正确性：**扫描 → 入库（含封面）→ 统计** 一条链路的端到端验收。
//!
//! 为什么单独一个集成测试：单元测试各自只覆盖一段，这条链路里最容易出问题的是「段与段之间」
//! ——枚举到的文件是否都进了库、每本是否都拿到封面、统计的数字是否与磁盘/元数据一致、
//! 重复扫描是否幂等，以及跑完整条链路后**有没有留下文件句柄**（封面提取、归档读取都开文件）。
//!
//! 规模取 120 本（真实规模 5000+ 本时同一逻辑会被放大，但正确性口径一致）：跑得动、
//! 能在 CI 里当冒烟用，同时足够暴露「漏掉一部分」这类错误。

// 测试代码允许 panic/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::io::Write;
use std::path::Path;

use comic_library_core::{LibraryStore, ScanOptions, scan_library};

/// 漫画本数（分成 3 个目录 × 40 本，出版社/年份各不相同）。
const COMICS: usize = 120;
/// 每本页数在 1..=6 之间轮转，用来验证「总页数」不是碰巧对上的。
const MAX_PAGES: u32 = 6;

/// 写一本带 ComicInfo 的 CBZ（封面是第 1 页，扫描时会提取）。
fn write_cbz(path: &Path, pages: u32, publisher: &str, year: i32, tag: u8) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("ComicInfo.xml", options).expect("条目");
    writer
        .write_all(
            format!("<ComicInfo><Publisher>{publisher}</Publisher><Year>{year}</Year></ComicInfo>")
                .as_bytes(),
        )
        .expect("元数据");
    for page in 1..=pages {
        writer
            .start_file(format!("{page:03}.png"), options)
            .expect("条目");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(320, 480, image::Rgba([tag, 60, 90, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("编码");
        writer.write_all(&png).expect("图片");
    }
    writer.finish().expect("收尾");
}

/// 当前进程的常驻内存（KB）；拿不到就返回 0（探针只用于「明显泄漏」的兜底断言）。
fn rss_kb() -> u64 {
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok();
    output
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .and_then(|text| text.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

/// 当前进程打开的 fd 数（macOS / Linux 都有 `/dev/fd`）。
fn open_fds() -> usize {
    std::fs::read_dir("/dev/fd")
        .map(|entries| entries.count())
        .unwrap_or(0)
}

#[test]
fn scan_ingest_cover_stats_chain_matches_disk_and_leaves_no_handles() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("lib");
    std::fs::create_dir_all(&root).expect("建库目录");

    // ── 造库：3 个目录 × 40 本，出版社 A/B/C，年份 1990/2000/2010，页数 1..=6 轮转 ──
    let publishers = ["甲社", "乙社", "丙社"];
    let years = [1990, 2000, 2010];
    let mut expected_pages: i64 = 0;
    let mut expected_bytes: i64 = 0;
    for folder in 0..3usize {
        let dir = root.join(format!("目录{}", folder + 1));
        std::fs::create_dir_all(&dir).expect("建目录");
        for index in 0..(COMICS / 3) {
            let pages = (index as u32 % MAX_PAGES) + 1;
            let name = format!("{folder}-{index:03}.cbz");
            let path = dir.join(&name);
            write_cbz(
                &path,
                pages,
                publishers[folder],
                years[folder],
                (index * 7) as u8,
            );
            expected_pages += i64::from(pages);
            expected_bytes += std::fs::metadata(&path).expect("体积").len() as i64;
        }
    }

    let store = LibraryStore::create(&root, "链路库").expect("建库");
    let fds_before = open_fds();
    let rss_before = rss_kb();

    // ── 第一段：扫描入库 ──
    let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
    assert_eq!(summary.added as usize, COMICS, "应全部入库");
    assert_eq!(summary.failed, 0, "样本都该成功：{:?}", summary);
    assert_eq!(summary.skipped, 0);
    assert_eq!(summary.skipped_pdf, 0);
    assert!(!summary.cancelled);

    // ── 第二段：每本都要有封面文件（第 1 页提取）──
    let rows = store.list_comics(COMICS as u32).expect("列表");
    assert_eq!(rows.len(), COMICS);
    let cover_dir = store.cover_dir();
    for row in &rows {
        let cover = row.cover_file.as_deref().unwrap_or_else(|| {
            panic!("{} 没有封面文件（cover_file 为空）", row.file_name);
        });
        let cover_path = cover_dir.join(cover);
        assert!(
            cover_path.is_file(),
            "{} 的封面文件不存在：{}",
            row.file_name,
            cover_path.display()
        );
    }

    // ── 第三段：统计数字必须与磁盘 / 已知页数一致 ──
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("时间")
        .as_secs() as i64;
    let stats = store.stats(now, 8 * 3_600).expect("统计");
    assert_eq!(stats.comics as usize, COMICS);
    assert_eq!(stats.pages, expected_pages, "总页数应与写入的页数一致");
    assert_eq!(
        stats.size_bytes, expected_bytes,
        "总体积应与磁盘上的文件体积一致"
    );
    assert_eq!(stats.unread as usize, COMICS, "谁都没打开过 → 全部未读");
    assert_eq!(stats.read + stats.in_progress, 0);
    for (index, publisher) in publishers.iter().enumerate() {
        let bucket = stats
            .by_publisher
            .iter()
            .find(|bucket| bucket.label == *publisher)
            .unwrap_or_else(|| {
                panic!("出版社分布里没有 {publisher}（第 {index} 个）");
            });
        assert_eq!(bucket.count as usize, COMICS / 3);
    }
    for year in years {
        let decade = format!("{}", year / 10 * 10);
        assert!(
            stats.by_decade.iter().any(|bucket| bucket.label == decade),
            "年代分布里应有 {decade}"
        );
    }
    assert_eq!(stats.largest.len(), 10, "体积榜固定 10 条");
    assert!(!stats.sampled, "120 本不该触发采样");

    // ── 第四段：重复扫描幂等（不新增、不失败、全部跳过）──
    let again = scan_library(&store, ScanOptions::default()).expect("重扫");
    assert_eq!(again.added, 0, "重扫不应新增");
    assert_eq!(again.updated, 0, "文件没变，不应有更新");
    assert_eq!(again.skipped as usize, COMICS, "应全部跳过");
    assert_eq!(
        store.list_comics(COMICS as u32).expect("列表").len(),
        COMICS
    );

    // ── 第五段：资源探针——跑完整条链路不该留下文件句柄 ──
    let fds_after = open_fds();
    let rss_after = rss_kb();
    // 打印实际数字（`--nocapture` 可见）：探针的阈值是兜底的，趋势比阈值更有信息量
    println!(
        "链路探针：{} 本 · fd {} → {} · RSS {} → {} KB（封面 {} 张）",
        COMICS,
        fds_before,
        fds_after,
        rss_before,
        rss_after,
        rows.len()
    );
    assert!(
        fds_after <= fds_before + 16,
        "链路跑完应释放归档句柄：fd {fds_before} → {fds_after}"
    );
    if rss_before > 0 && rss_after > 0 {
        let growth_mb = (rss_after.saturating_sub(rss_before)) / 1024;
        assert!(
            growth_mb < 512,
            "解码 120 张封面后常驻内存不该涨这么多：{growth_mb} MB（{rss_before} → {rss_after} KB）"
        );
    }
}
