//! 会话层单测（`crates/reader/src/session.rs` 的子模块）。
//!
//! 覆盖：打开 / 写回状态、PDF 拒绝、最近列表、队列翻卷与会话回收。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

/// 无痕阅读（READ-31）：打开时既不写状态、也不记「打开次数 / 最近」。
#[test]
fn incognito_open_skips_state_writes_and_open_count() {
    let fixture = fixture(2);
    let manager = &fixture.manager;
    // 状态库里的键是内容哈希（`session_key` 是界面 / 磁盘缓存用的「f:<hash>」形式）
    let hash = manager
        .recent(10)
        .expect("最近列表")
        .first()
        .expect("正常打开过应有最近条目")
        .hash
        .clone();
    let before = fixture
        .store
        .reading_totals(&hash)
        .expect("读账本")
        .expect("正常打开过应有账本");
    assert!(before.1 >= 1, "正常打开应记一次打开次数");
    let recent_before = manager
        .recent(10)
        .expect("最近列表")
        .into_iter()
        .find(|entry| entry.hash == hash)
        .expect("最近列表应有这本");

    // 开无痕再打开同一本：账本与最近都不动
    manager.set_incognito(true);
    let opened = manager
        .open_at(&fixture.path, None, 1_700_000_100)
        .expect("无痕打开");
    assert_eq!(opened.current_page, 1);
    assert_eq!(
        fixture.store.reading_totals(&hash).expect("读账本"),
        Some(before),
        "无痕打开不应改账本（时长 / 打开次数）"
    );
    let recent_after = manager
        .recent(10)
        .expect("最近列表")
        .into_iter()
        .find(|entry| entry.hash == hash)
        .expect("最近列表应有这本");
    assert_eq!(
        recent_after.opened_at, recent_before.opened_at,
        "无痕打开不应刷新最近打开时间"
    );

    // 关掉后恢复正常：打开次数 +1
    manager.set_incognito(false);
    manager
        .open_at(&fixture.path, None, 1_700_000_200)
        .expect("正常打开");
    let restored = fixture
        .store
        .reading_totals(&hash)
        .expect("读账本")
        .expect("账本");
    assert_eq!(restored.1, before.1 + 1, "关掉无痕后打开次数应恢复 +1");
}

struct Fixture {
    _dir: tempfile::TempDir,
    store: Arc<ReaderStateStore>,
    manager: SessionManager,
    opened: OpenedComic,
    path: PathBuf,
}

fn fixture(pages: u32) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = crate::test_fixtures::write_cbz(dir.path(), "book.cbz", pages, 120, 180);
    let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
    let manager = SessionManager::new(store.clone());
    let opened = manager
        .open_at(&path, None, 1_700_000_000)
        .expect("打开失败");
    Fixture {
        _dir: dir,
        store,
        manager,
        opened,
        path,
    }
}

#[test]
fn open_reports_default_left_to_right_double_page_layout() {
    let fixture = fixture(6);
    let opened = &fixture.opened;
    assert_eq!(opened.title, "book.cbz");
    assert_eq!(opened.page_count, 6);
    assert_eq!(opened.current_page, 1);
    assert!(!opened.read);
    assert_eq!(opened.layout.mode, ViewMode::Double);
    assert_eq!(opened.layout.direction, ReadingDirection::LeftToRight);
    assert!(
        opened.key.starts_with("f:"),
        "key 应为 f:<hash> 形式: {}",
        opened.key
    );
    assert_eq!(
        opened.spreads,
        vec![vec![1], vec![2, 3], vec![4, 5], vec![6]],
        "默认应为封面单页的双页排布"
    );
}

#[test]
fn progress_is_clamped_and_persisted_across_sessions() {
    let fixture = fixture(6);
    let id = fixture.opened.session_id.clone();

    let summary = fixture
        .manager
        .set_progress(&id, 99, false)
        .expect("设置进度");
    assert_eq!(summary.current_page, 6, "页码应被钳制到最后一页");
    assert!(summary.read, "读到最后一页应自动标记已读");

    // 新 manager 复用同一个状态库，模拟重新打开应用
    let reopened_manager = SessionManager::new(fixture.store.clone());
    let reopened = reopened_manager
        .open_at(&fixture.path, None, 1_700_000_100)
        .expect("重新打开");
    assert_eq!(reopened.current_page, 6);
    assert!(reopened.read);
}

#[test]
fn start_page_overrides_persisted_progress() {
    let fixture = fixture(6);
    fixture
        .manager
        .set_progress(&fixture.opened.session_id, 4, false)
        .expect("进度");

    let reopened_manager = SessionManager::new(fixture.store.clone());
    let reopened = reopened_manager
        .open_at(&fixture.path, Some(2), 1_700_000_200)
        .expect("重新打开");
    assert_eq!(reopened.current_page, 2, "显式页码应覆盖已保存进度");
}

#[test]
fn bookmarks_persist_and_can_be_cleared() {
    let fixture = fixture(6);
    let id = fixture.opened.session_id.clone();

    fixture
        .manager
        .set_bookmark(&id, 0, Some(4))
        .expect("设置书签");
    let summary = fixture
        .manager
        .set_bookmark(&id, 1, Some(2))
        .expect("设置书签");
    assert_eq!(summary.bookmarks, [4, 2, -1]);

    let reopened_manager = SessionManager::new(fixture.store.clone());
    let reopened = reopened_manager
        .open_at(&fixture.path, None, 1_700_000_300)
        .expect("重新打开");
    assert_eq!(reopened.bookmarks, [4, 2, -1], "书签应持久化");

    let cleared = fixture
        .manager
        .set_bookmark(&id, 0, None)
        .expect("清除书签");
    assert_eq!(cleared.bookmarks[0], -1);
    assert!(matches!(
        fixture.manager.set_bookmark(&id, 5, Some(1)),
        Err(ReaderError::InvalidBookmarkSlot(5))
    ));
}

#[test]
fn layout_changes_persist() {
    let fixture = fixture(6);
    let id = fixture.opened.session_id.clone();
    let layout = LayoutOptions {
        mode: ViewMode::Single,
        direction: ReadingDirection::RightToLeft,
        cover_single: false,
        offset: 1,
    };
    fixture.manager.set_layout(&id, layout).expect("设置版式");

    let reopened_manager = SessionManager::new(fixture.store.clone());
    let reopened = reopened_manager
        .open_at(&fixture.path, None, 1_700_000_400)
        .expect("重新打开");
    assert_eq!(reopened.layout, layout);
    assert_eq!(reopened.spreads.len(), 6, "单页模式每页一屏");
}

#[test]
fn persists_image_filters_per_comic() {
    let fixture = fixture(4);
    let updated = fixture
        .manager
        .set_filters(&fixture.opened.session_id, "b10c-5g20")
        .expect("设置调整");
    assert_eq!(updated.image_filters, "b10c-5g20");

    // 重开同一文件：调整值随内容哈希持久化
    let reopened = fixture
        .manager
        .open_at(&fixture.path, None, 1_700_000_500)
        .expect("重开");
    assert_eq!(reopened.image_filters, "b10c-5g20");
}

#[test]
fn persists_per_page_and_all_page_rotation() {
    let fixture = fixture(4);
    let updated = fixture
        .manager
        .set_rotation(&fixture.opened.session_id, Some(3), 90)
        .expect("逐页旋转");
    assert_eq!(updated.page_rotation.get(&3), Some(&90));
    assert_eq!(updated.rotation, 0, "逐页旋转不影响全局");

    let all = fixture
        .manager
        .set_rotation(&fixture.opened.session_id, None, 270)
        .expect("全部页旋转");
    assert_eq!(all.rotation, 270);
    assert!(all.page_rotation.is_empty(), "应用全部页后清空逐页覆盖");

    let reopened = fixture
        .manager
        .open_at(&fixture.path, None, 1_700_000_600)
        .expect("重开");
    assert_eq!(reopened.rotation, 270, "旋转应持久化");
}

#[test]
fn opening_pdf_without_pdfium_reports_clear_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sample.pdf");
    std::fs::write(&path, b"%PDF-1.4\n1 0 obj<</Type/Catalog>>endobj\n%%EOF").expect("写 PDF");
    let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
    let manager = SessionManager::new(store);

    // 没有注入 pdfium 路径时：明确告诉用户缺动态库，而不是把 0 页的空会话传下去
    let error = manager
        .open(&path, None)
        .expect_err("缺 pdfium 时应明确报错");
    assert!(
        error.to_string().contains("pdfium"),
        "错误里应指向 pdfium 方案：{error}"
    );
}

#[test]
fn outline_comes_from_pdf_bookmarks_and_is_empty_for_cbz() {
    // CBZ 没有目录概念：返回空表（不是报错），UI 据此显示空状态
    let fixture = fixture(3);
    let outline = fixture
        .manager
        .outline(&fixture.opened.session_id)
        .expect("CBZ 目录");
    assert!(outline.is_empty(), "CBZ 应没有目录：{outline:?}");

    // 未知会话：明确报错，不让 UI 把「查不到会话」误当「没有目录」
    assert!(matches!(
        fixture.manager.outline("sess-missing"),
        Err(ReaderError::SessionNotFound(_))
    ));

    let Some(library) = crate::test_fixtures::pdfium_library() else {
        eprintln!("没有 pdfium 动态库，跳过 PDF 目录会话用例");
        return;
    };
    let toc = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sample-comic-toc.pdf");
    let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
    let manager = SessionManager::new(store);
    manager.set_pdfium_library(Some(library));
    let opened = manager.open(&toc, None).expect("打开带目录的 PDF");
    let outline = manager.outline(&opened.session_id).expect("读目录");
    assert_eq!(outline.len(), 5, "应有 5 条目录项：{outline:?}");
    assert_eq!(
        (outline[0].title.as_str(), outline[0].depth, outline[0].page),
        ("第一话 启程", 0, 1)
    );
    assert_eq!(
        (outline[2].title.as_str(), outline[2].depth, outline[2].page),
        ("场景 B", 1, 2),
        "子项缩进一级、页码取书签目标页"
    );
    assert_eq!(
        (outline[4].title.as_str(), outline[4].depth, outline[4].page),
        ("第三话 归途", 0, 3)
    );
}

#[test]
fn unknown_session_reports_not_found() {
    let fixture = fixture(2);
    let err = fixture.manager.summary("sess-missing").expect_err("应报错");
    assert!(matches!(err, ReaderError::SessionNotFound(_)), "{err:?}");
    assert!(fixture.manager.spreads("sess-missing").is_err());
}

#[test]
fn parses_hash_from_both_key_flavours() {
    assert_eq!(hash_from_key("f:abc:4096").as_deref(), Some("abc:4096"));
    assert_eq!(hash_from_key("f:abc").as_deref(), Some("abc"));
    assert_eq!(
        hash_from_key("l:lib-uuid:34:abc:4096").as_deref(),
        Some("abc:4096")
    );
    assert_eq!(hash_from_key("f:"), None);
    assert_eq!(hash_from_key("l:lib-uuid:34"), None);
    assert_eq!(hash_from_key("nope"), None);
}

#[test]
fn recent_list_reflects_opened_comics() {
    let fixture = fixture(3);
    let recent = fixture.manager.recent(5).expect("最近列表");
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].title, "book.cbz");
    assert_eq!(recent[0].page_count, 3);

    assert!(fixture.manager.close(&fixture.opened.session_id));
    assert!(!fixture.manager.close(&fixture.opened.session_id));
}

#[test]
fn multi_select_queue_keeps_selection_order() {
    let dir = tempfile::tempdir().expect("tempdir");
    let volumes: Vec<PathBuf> = ["第10卷.cbz", "第2卷.cbz", "第1卷.cbz"]
        .iter()
        .map(|name| crate::test_fixtures::write_cbz(dir.path(), name, 2, 60, 80))
        .collect();
    let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
    let manager = SessionManager::new(store);
    let opened = manager
        .open_with_queue(&volumes[0], None, Some(&volumes), None)
        .expect("打开失败");

    let queue = manager.queue_for_session(&opened.session_id).expect("队列");
    assert_eq!(queue.paths(), volumes.as_slice(), "顺序应与选择顺序一致");
    assert_eq!(queue.position(), 1);
    assert_eq!(
        manager
            .adjacent_path(&opened.session_id, QueueDirection::Previous)
            .expect("上一部"),
        None
    );
    assert_eq!(
        manager
            .adjacent_path(&opened.session_id, QueueDirection::Next)
            .expect("下一部"),
        Some(volumes[1].clone())
    );
}

#[test]
fn opening_the_next_volume_moves_the_queue_index() {
    let dir = tempfile::tempdir().expect("tempdir");
    let first = crate::test_fixtures::write_cbz(dir.path(), "第1卷.cbz", 2, 60, 80);
    let second = crate::test_fixtures::write_cbz(dir.path(), "第2卷.cbz", 2, 60, 80);
    let third = crate::test_fixtures::write_cbz(dir.path(), "第10卷.cbz", 2, 60, 80);
    let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
    let manager = SessionManager::new(store);
    manager.open(&first, None).expect("打开第一卷");

    // 无显式队列时按同目录自然序推断（1 < 2 < 10）
    let opened_first = manager
        .open_with_queue(&first, None, None, None)
        .expect("打开第一卷");
    let queue = manager
        .queue_for_session(&opened_first.session_id)
        .expect("队列");
    assert_eq!(
        queue.paths(),
        &[first.clone(), second.clone(), third.clone()]
    );
    assert_eq!(queue.position(), 1);

    let next = manager
        .adjacent_path(&opened_first.session_id, QueueDirection::Next)
        .expect("下一部")
        .expect("存在下一部");
    assert_eq!(next, second);
    let opened_second = manager
        .open_with_queue(&next, None, None, None)
        .expect("打开下一部");
    let moved = manager
        .queue_for_session(&opened_second.session_id)
        .expect("队列");
    assert_eq!(moved.position(), 2, "打开后索引应移动");
    assert_eq!(moved.paths(), queue.paths(), "队列内容不应被重建");

    // 队列两端：第三部之后没有下一部
    let opened_third = manager
        .open_with_queue(&third, None, None, None)
        .expect("打开第三部");
    assert_eq!(
        manager
            .adjacent_path(&opened_third.session_id, QueueDirection::Next)
            .expect("下一部"),
        None
    );
}

#[test]
fn queue_falls_back_to_the_current_file_when_alone() {
    let fixture = fixture(3);
    let queue = fixture
        .manager
        .queue_for_session(&fixture.opened.session_id)
        .expect("队列");
    assert_eq!(queue.len(), 1);
    assert_eq!(queue.position(), 1);
    assert!(!queue.contains(Path::new("/nope.cbz")));
}

/// 打开新会话会回收旧会话：旧会话的句柄不该陪跑一整场阅读（2026-10-02）。
#[test]
fn opening_a_comic_releases_the_previous_session() {
    let dir = tempfile::tempdir().expect("tempdir");
    let first = crate::test_fixtures::write_cbz(dir.path(), "第1卷.cbz", 2, 60, 80);
    let second = crate::test_fixtures::write_cbz(dir.path(), "第2卷.cbz", 2, 60, 80);
    let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
    let manager = SessionManager::new(store);

    let opened_first = manager.open(&first, None).expect("打开第一卷");
    let opened_second = manager.open(&second, None).expect("打开第二卷");

    assert!(
        manager.session(&opened_second.session_id).is_ok(),
        "当前会话应在"
    );
    assert!(
        matches!(
            manager.session(&opened_first.session_id),
            Err(ReaderError::SessionNotFound(_))
        ),
        "上一个会话应已回收（句柄 / 临时目录不再挂着）"
    );
}

/// 尺寸探测不持锁（2026-10-02 P1-3）：并发探测 + 同时写进度不应互相卡住，
/// 且缓存写回后两次探测结果一致。
#[test]
fn page_sizes_probes_without_holding_the_session_lock() {
    let fixture = fixture(6);
    let id = fixture.opened.session_id.clone();
    let manager = Arc::new(fixture.manager);
    let mut handles = Vec::new();
    for _ in 0..3 {
        let manager = Arc::clone(&manager);
        let id = id.clone();
        handles.push(std::thread::spawn(move || {
            manager.page_sizes(&id).expect("探测尺寸")
        }));
    }
    // 探测在跑的同时写进度：拿得到锁就说明探测没把锁攥在自己手里
    manager.set_progress(&id, 3, false).expect("写进度");
    let probed = handles.pop().expect("句柄").join().expect("线程");
    for handle in handles {
        handle.join().expect("线程");
    }
    assert_eq!(probed.len(), 6, "六页都要有探测结果");
    assert_eq!(
        manager.page_sizes(&id).expect("再探测"),
        probed,
        "命中缓存后结果一致"
    );
}

/// 逐页尺寸缓存（`docs/12` R11 第②步）：探测 → 保存 → 重开直接带回，不再逐页解码。
#[test]
fn page_sizes_cache_is_returned_by_the_next_open() {
    let fixture = fixture(6);
    let id = fixture.opened.session_id.clone();
    assert!(
        fixture.opened.page_sizes.is_empty(),
        "首开时状态库里还没有缓存"
    );

    let probed = fixture.manager.page_sizes(&id).expect("探测");
    assert_eq!(probed.len(), 6);
    fixture.manager.save_page_sizes(&id, &probed);

    let reopened = fixture
        .manager
        .open_at(&fixture.path, None, 1_700_000_100)
        .expect("重开");
    assert_eq!(reopened.page_sizes, probed, "重开应带回缓存的逐页尺寸");
}

/// 无痕阅读不落尺寸缓存（保存时没有 `reader_state` 行 → no-op），之后普通打开也没有缓存。
#[test]
fn incognito_open_never_persists_page_sizes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = crate::test_fixtures::write_cbz(dir.path(), "book.cbz", 3, 120, 180);
    let store = Arc::new(ReaderStateStore::in_memory().expect("内存库"));
    let manager = SessionManager::new(store.clone());
    manager.set_incognito(true);
    let opened = manager
        .open_at(&path, None, 1_700_000_000)
        .expect("无痕打开");
    manager.save_page_sizes(&opened.session_id, &[Some((120, 180))]);

    manager.set_incognito(false);
    let reopened = manager
        .open_at(&path, None, 1_700_000_100)
        .expect("普通打开");
    assert!(
        reopened.page_sizes.is_empty(),
        "无痕的尺寸不应落库：{}",
        reopened.key
    );
}

/// 手动跨页标记（`docs/06` READ-05）：落状态库、重开带回；`None` 恢复自动判定。
#[test]
fn wide_page_overrides_persist_across_sessions() {
    let fixture = fixture(6);
    let id = fixture.opened.session_id.clone();
    assert!(
        fixture.opened.wide_page_overrides.is_empty(),
        "首开没有手动标记"
    );

    fixture
        .manager
        .set_wide_page_override(&id, 2, Some(true))
        .expect("标记跨页");
    fixture
        .manager
        .set_wide_page_override(&id, 5, Some(false))
        .expect("取消跨页");

    let reopened = fixture
        .manager
        .open_at(&fixture.path, None, 1_700_000_100)
        .expect("重开");
    assert_eq!(reopened.wide_page_overrides.get(&2), Some(&true));
    assert_eq!(reopened.wide_page_overrides.get(&5), Some(&false));

    // None = 恢复自动判定（删掉覆盖）
    fixture
        .manager
        .set_wide_page_override(&reopened.session_id, 2, None)
        .expect("恢复自动");
    let again = fixture
        .manager
        .open_at(&fixture.path, None, 1_700_000_200)
        .expect("再开");
    assert!(!again.wide_page_overrides.contains_key(&2), "覆盖应已删除");
    assert_eq!(again.wide_page_overrides.get(&5), Some(&false));
}

/// 逐书固定显示设置（`docs/06` READ-29 附）：落状态库、重开带回、可取消。
#[test]
fn book_overrides_persist_across_sessions() {
    let fixture = fixture(6);
    let id = fixture.opened.session_id.clone();
    assert!(!fixture.opened.book_overrides.pinned, "首开默认跟随全局");

    fixture
        .manager
        .set_book_overrides(
            &id,
            BookOverrides {
                pinned: true,
                crop_borders: true,
                split_wide_pages: false,
            },
        )
        .expect("固定");

    let reopened = fixture
        .manager
        .open_at(&fixture.path, None, 1_700_000_100)
        .expect("重开");
    assert_eq!(
        reopened.book_overrides,
        BookOverrides {
            pinned: true,
            crop_borders: true,
            split_wide_pages: false,
        }
    );

    fixture
        .manager
        .set_book_overrides(&reopened.session_id, BookOverrides::default())
        .expect("取消固定");
    let again = fixture
        .manager
        .open_at(&fixture.path, None, 1_700_000_200)
        .expect("再开");
    assert!(!again.book_overrides.pinned, "取消固定后应跟随全局");
}

/// 命名书签（`docs/06` READ-17 扩展）：加 / 改名 / 删除 + 重开带回；空名字与越界报错。
#[test]
fn named_bookmarks_persist_and_validate() {
    let fixture = fixture(6);
    let id = fixture.opened.session_id.clone();
    assert!(
        fixture.opened.named_bookmarks.is_empty(),
        "首开没有命名书签"
    );

    let named = fixture
        .manager
        .add_named_bookmark(&id, 3, " 关键页 ")
        .expect("加");
    assert_eq!(named.len(), 1);
    assert_eq!((named[0].page, named[0].name.as_str()), (3, "关键页"));
    let named = fixture
        .manager
        .add_named_bookmark(&id, 5, "结尾")
        .expect("加第二条");
    assert_eq!(named.len(), 2);
    assert!(
        matches!(
            fixture.manager.add_named_bookmark(&id, 1, "   "),
            Err(ReaderError::Invalid(_))
        ),
        "空名字应被拒绝"
    );
    assert!(
        matches!(
            fixture.manager.rename_named_bookmark(&id, 9, "x"),
            Err(ReaderError::Invalid(_))
        ),
        "越界下标应被拒绝"
    );

    let named = fixture
        .manager
        .rename_named_bookmark(&id, 0, "改名后")
        .expect("改名");
    assert_eq!(named[0].name, "改名后");
    let named = fixture
        .manager
        .remove_named_bookmark(&id, 1)
        .expect("删第二条");
    assert_eq!(named.len(), 1);

    let reopened = fixture
        .manager
        .open_at(&fixture.path, None, 1_700_000_100)
        .expect("重开");
    assert_eq!(reopened.named_bookmarks.len(), 1);
    let bookmark = &reopened.named_bookmarks[0];
    assert_eq!(bookmark.page, 3);
    assert_eq!(bookmark.name, "改名后", "名字应去掉首尾空白");
    assert!(bookmark.created_at > 0);
}
