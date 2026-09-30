//! 书库 → 阅读器的本机打开通道（Unix domain socket，见 `docs/08` M3-14「socket 优先 + 参数兜底」）。
//!
//! 协议（2026-09-30 起带版本）：
//! - 请求两行：`CS-OPEN 1 <书库版本>` + 漫画绝对路径；**老书库**只发一行路径（解析为无版本）；
//! - 回包一行：阅读器版本（新阅读器才回；老阅读器不回 → 书库提示「可能是旧版本」）。
//!
//! 版本用于两个应用互相校验：不一致时提示用户用同一版本打开（见 `docs/02` 的「版本号」小节）。
//! 数据来源：书库应用的“用阅读器打开”；消费方：正在运行的阅读器进程。
//! 非 Unix 平台没有本机 socket：`send_open_request` 返回 `Unsupported`，调用方走参数兜底。

use std::path::{Path, PathBuf};

/// 请求第一行的前缀（新协议）；不带这个前缀的第一行按「老书库：整行就是路径」处理。
const OPEN_REQUEST_PREFIX: &str = "CS-OPEN 1 ";
/// 等待阅读器回报版本的超时：超时按「老版本（不回包）」处理，不让书库卡住。
const VERSION_REPLY_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(400);

/// 打开请求：路径 + 发送方（书库）版本；老书库不带版本 → `sender_version = None`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenRequest {
    pub path: PathBuf,
    pub sender_version: Option<String>,
}

/// 阅读器监听的本机 socket 路径（每个用户一份，位于应用数据目录内）。
pub fn reader_open_socket_path(data_root: &Path) -> PathBuf {
    data_root.join("reader").join("open.sock")
}

/// 书库监听“阅读进度已更新”通知的 socket 路径（阅读器 → 书库，见 M3 门槛 300 ms）。
pub fn library_progress_socket_path(data_root: &Path) -> PathBuf {
    data_root.join("library").join("progress.sock")
}

/// 把“进度已更新”的通知发给书库（内容为漫画内容哈希；书库据此增量同步）。
#[cfg(unix)]
pub fn send_progress_notice(socket_path: &Path, comic_hash: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(socket_path)?;
    stream.write_all(comic_hash.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()
}

#[cfg(not(unix))]
pub fn send_progress_notice(_socket_path: &Path, _comic_hash: &str) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "本机通知通道仅在 Unix 平台可用",
    ))
}

/// 读取一条进度通知（书库侧）。
#[cfg(unix)]
pub fn read_progress_notice(stream: std::os::unix::net::UnixStream) -> std::io::Result<String> {
    use std::io::{BufRead, BufReader};

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let read = reader.read_line(&mut line)?;
    if read == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "进度通知为空",
        ));
    }
    let hash = line.trim_end_matches(['\n', '\r']).to_string();
    if hash.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "进度通知缺少哈希",
        ));
    }
    Ok(hash)
}

/// 把“打开这本漫画”的请求发给正在运行的阅读器（带上本机版本）。
///
/// 返回 `Ok(Some(版本))` = 阅读器回报了它的版本（可直接比对）；`Ok(None)` = 请求已送达但没有回包
/// （多半是旧版本阅读器）；`Err` = 没有阅读器在监听，调用方应回退到参数拉起。
///
/// 文件不存在 / 连接被拒 → `Err`，调用方应回退到参数拉起或 `open -a`。
#[cfg(unix)]
pub fn send_open_request(
    socket_path: &Path,
    comic_path: &Path,
    sender_version: &str,
) -> std::io::Result<Option<String>> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(socket_path)?;
    stream.write_all(OPEN_REQUEST_PREFIX.as_bytes())?;
    stream.write_all(sender_version.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.write_all(comic_path.to_string_lossy().as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()?;

    // 等阅读器回报版本；超时/空回包都按「老版本」处理（不阻塞书库）
    stream.set_read_timeout(Some(VERSION_REPLY_TIMEOUT))?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    match reader.read_line(&mut line) {
        Ok(read) if read > 0 => {
            let version = line.trim_end_matches(['\n', '\r']).trim().to_string();
            Ok((!version.is_empty()).then_some(version))
        }
        _ => Ok(None),
    }
}

#[cfg(not(unix))]
pub fn send_open_request(
    _socket_path: &Path,
    _comic_path: &Path,
    _sender_version: &str,
) -> std::io::Result<Option<String>> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "本机打开通道仅在 Unix 平台可用",
    ))
}

/// 阅读器侧：把自己的版本回报给书库（老书库不读这行，忽略即可）。
///
/// 收任意可写流（阅读器传 `UnixStream`），因此不必按平台分叉。
pub fn write_open_version_reply(
    stream: &mut impl std::io::Write,
    version: &str,
) -> std::io::Result<()> {
    stream.write_all(version.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()
}

/// 创建监听 socket（会清理上次崩溃留下的陈旧文件）。
#[cfg(unix)]
pub fn bind_open_listener(socket_path: &Path) -> std::io::Result<std::os::unix::net::UnixListener> {
    use std::os::unix::net::UnixListener;

    if let Some(parent) = socket_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // 上一次异常退出可能留下无人监听的 socket 文件：先探测，连不上就删掉重建
    if socket_path.exists() {
        match std::os::unix::net::UnixStream::connect(socket_path) {
            Ok(_) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AddrInUse,
                    "已有阅读器在监听打开通道",
                ));
            }
            Err(_) => {
                std::fs::remove_file(socket_path)?;
            }
        }
    }
    UnixListener::bind(socket_path)
}

/// 读取一条打开请求（阅读器侧调用）。
///
/// 新协议：第一行是 `CS-OPEN 1 <书库版本>`，第二行是路径；
/// 老书库只发一行路径——按「整行就是路径、版本未知」解析（`sender_version = None`）。
#[cfg(unix)]
pub fn read_open_request(
    stream: &mut std::os::unix::net::UnixStream,
) -> std::io::Result<OpenRequest> {
    use std::io::{BufRead, BufReader};

    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    let read = reader.read_line(&mut first)?;
    if read == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "打开请求为空",
        ));
    }
    let first = first.trim_end_matches(['\n', '\r']);
    let (path, sender_version) = match first.strip_prefix(OPEN_REQUEST_PREFIX) {
        Some(version) => {
            let mut second = String::new();
            if reader.read_line(&mut second)? == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "打开请求缺少路径",
                ));
            }
            (
                second.trim_end_matches(['\n', '\r']).to_string(),
                Some(version.trim().to_string()),
            )
        }
        // 老书库：整行就是路径
        None => (first.to_string(), None),
    };
    if path.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "打开请求缺少路径",
        ));
    }
    Ok(OpenRequest {
        path: PathBuf::from(path),
        sender_version: sender_version.filter(|version| !version.is_empty()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn sends_and_receives_open_request_with_version() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = reader_open_socket_path(dir.path());
        let listener = bind_open_listener(&socket).expect("监听");

        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("接受连接");
            write_open_version_reply(&mut stream, "0.2.0").expect("回包版本");
            read_open_request(&mut stream).expect("读取请求")
        });

        let reply = send_open_request(&socket, Path::new("/comics/星落 01.cbz"), "0.1.0")
            .expect("发送")
            .expect("应拿到阅读器版本");
        assert_eq!(reply, "0.2.0");
        let received = handle.join().expect("线程");
        assert_eq!(received.path, PathBuf::from("/comics/星落 01.cbz"));
        assert_eq!(received.sender_version.as_deref(), Some("0.1.0"));
    }

    /// 老书库只发一行路径（没有版本头）：按「整行就是路径、版本未知」解析。
    #[cfg(unix)]
    #[test]
    fn parses_legacy_request_without_version() {
        use std::io::Write;
        use std::os::unix::net::{UnixListener, UnixStream};

        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("legacy.sock");
        let listener = UnixListener::bind(&socket).expect("监听");
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("接受连接");
            read_open_request(&mut stream).expect("读取请求")
        });
        let mut client = UnixStream::connect(&socket).expect("连接");
        client
            .write_all(b"/comics/legacy.cbz\n")
            .expect("写老格式请求");
        client.flush().expect("flush");
        let request = handle.join().expect("线程");
        assert_eq!(request.path, PathBuf::from("/comics/legacy.cbz"));
        assert_eq!(request.sender_version, None, "老书库没有版本信息");
    }

    /// 老阅读器不回包：`Ok(None)`，书库据此提示「可能是旧版本」。
    #[cfg(unix)]
    #[test]
    fn missing_version_reply_is_reported_as_unknown() {
        use std::io::{BufRead, BufReader};

        let dir = tempfile::tempdir().expect("tempdir");
        let socket = reader_open_socket_path(dir.path());
        let listener = bind_open_listener(&socket).expect("监听");
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("接受连接");
            // 只读请求、不回包（模拟旧阅读器）
            let mut reader = BufReader::new(stream);
            let mut header = String::new();
            let _ = reader.read_line(&mut header);
            let mut path = String::new();
            let _ = reader.read_line(&mut path);
            assert!(header.starts_with(OPEN_REQUEST_PREFIX));
        });
        let reply = send_open_request(&socket, Path::new("/comics/a.cbz"), "0.1.0").expect("发送");
        assert_eq!(reply, None, "没有回包 → 版本未知");
        handle.join().expect("线程");
    }

    #[cfg(unix)]
    #[test]
    fn send_without_listener_fails_so_caller_can_fall_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = reader_open_socket_path(dir.path());
        assert!(send_open_request(&socket, Path::new("/comics/a.cbz"), "0.1.0").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn bind_reclaims_stale_socket_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = reader_open_socket_path(dir.path());
        std::fs::create_dir_all(socket.parent().expect("父目录")).expect("建目录");
        std::fs::write(&socket, b"stale").expect("写陈旧文件");
        assert!(bind_open_listener(&socket).is_ok(), "陈旧文件应被回收");
    }

    #[cfg(unix)]
    #[test]
    fn sends_and_receives_progress_notice() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = library_progress_socket_path(dir.path());
        let listener = bind_open_listener(&socket).expect("监听");
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("接受连接");
            read_progress_notice(stream).expect("读取通知")
        });
        send_progress_notice(&socket, "abc123").expect("发送");
        assert_eq!(handle.join().expect("线程"), "abc123");
    }

    #[cfg(unix)]
    #[test]
    fn rejects_second_listener() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = reader_open_socket_path(dir.path());
        let _first = bind_open_listener(&socket).expect("第一次监听");
        let second = bind_open_listener(&socket);
        assert!(second.is_err(), "已有监听者时应报错");
    }
}
