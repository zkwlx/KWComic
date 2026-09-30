//! 书库 ↔ 阅读器版本握手（`docs/02` 的「版本号」小节）：用假的「阅读器」验证书库侧的行为。
//!
//! 三个场景：对方回同一版本（无提示）、回不同版本（提示双方版本）、不回包（旧版本 → 提示）。
//! 全部走 `common::open_in_reader`，数据目录用临时目录注入，不碰真实数据。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[cfg(unix)]
mod unix {
    use std::path::Path;

    use comic_suite_desktop::APP_VERSION;
    use comic_suite_desktop::common::open_in_reader;

    /// 起一个「假阅读器」：接受一次连接，把请求交回测试线程；`reply` 决定要不要回包。
    fn fake_reader(
        data_root: &Path,
        reply: Option<&'static str>,
    ) -> (
        std::thread::JoinHandle<comic_core::open_channel::OpenRequest>,
        std::path::PathBuf,
    ) {
        let socket = comic_core::open_channel::reader_open_socket_path(data_root);
        let listener = comic_core::open_channel::bind_open_listener(&socket).expect("监听 socket");
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("接受连接");
            if let Some(version) = reply {
                comic_core::open_channel::write_open_version_reply(&mut stream, version)
                    .expect("回包版本");
            }
            comic_core::open_channel::read_open_request(&mut stream).expect("读取请求")
        });
        (handle, socket)
    }

    #[test]
    fn matching_reader_version_has_no_notice() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (handle, _socket) = fake_reader(dir.path(), Some(APP_VERSION));
        let notice =
            open_in_reader(dir.path(), Path::new("/comics/漫画 01.cbz")).expect("转发成功");
        assert!(notice.is_none(), "版本一致不该提示：{notice:?}");
        let request = handle.join().expect("线程");
        assert_eq!(
            request.path,
            std::path::PathBuf::from("/comics/漫画 01.cbz")
        );
        assert_eq!(
            request.sender_version.as_deref(),
            Some(APP_VERSION),
            "请求里要带书库版本"
        );
    }

    #[test]
    fn different_reader_version_is_reported_with_both_versions() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (handle, _socket) = fake_reader(dir.path(), Some("0.9.9"));
        let notice = open_in_reader(dir.path(), Path::new("/comics/漫画 01.cbz"))
            .expect("转发成功")
            .expect("版本不同必须提示");
        assert!(
            notice.contains("0.9.9") && notice.contains(APP_VERSION),
            "提示里应带双方版本：{notice}"
        );
        handle.join().expect("线程");
    }

    #[test]
    fn old_reader_without_version_reply_is_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (handle, _socket) = fake_reader(dir.path(), None);
        let notice = open_in_reader(dir.path(), Path::new("/comics/漫画 01.cbz"))
            .expect("转发成功")
            .expect("旧阅读器不回包要提示");
        assert!(
            notice.contains("旧版本"),
            "没回包时提示可能是旧版本：{notice}"
        );
        handle.join().expect("线程");
    }
}
