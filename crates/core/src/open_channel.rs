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

/// 打开请求：路径 + 发送方（书库）版本 + 书库当前视图的顺序（队列）。
///
/// 队列让阅读器的「上一部 / 下一部」按用户看到的**网格顺序**走，而不是阅读器自己按
/// 同目录文件名重排（用户 2026-10-05 反馈：切下一部与书库网格顺序对不上）。
/// 老书库不带版本也不带队列 → `sender_version = None`、`queue` 为空（阅读器按目录兜底）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenRequest {
    pub path: PathBuf,
    pub sender_version: Option<String>,
    /// 书库网格顺序里的**绝对路径**（含当前这本）；空 = 没给（老书库 / Finder 打开 / 独立使用）。
    pub queue: Vec<PathBuf>,
}

/// 阅读器监听的本机 socket 路径（每个用户一份，位于应用数据目录内）。
pub fn reader_open_socket_path(data_root: &Path) -> PathBuf {
    data_root.join("reader").join("open.sock")
}

/// 队列文件的路径：书库**拉起新阅读器进程**时走它——命令行塞不下几千条路径。
pub fn reader_open_queue_path(data_root: &Path) -> PathBuf {
    data_root.join("reader").join("open-queue.txt")
}

/// 原子写队列（临时文件 + rename），返回文件路径。
pub fn write_open_queue(data_root: &Path, queue: &[PathBuf]) -> std::io::Result<PathBuf> {
    let path = reader_open_queue_path(data_root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut body = String::new();
    for item in queue {
        body.push_str(&item.to_string_lossy());
        body.push('\n');
    }
    let temporary = path.with_file_name("open-queue.txt.tmp");
    std::fs::write(&temporary, body)?;
    std::fs::rename(&temporary, &path)?;
    Ok(path)
}

/// 读队列文件（阅读器 `--queue-file`）；文件缺失 / 读不动时返回空表（按目录兜底）。
pub fn read_open_queue(path: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect()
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
    queue: &[PathBuf],
) -> std::io::Result<Option<String>> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(socket_path)?;
    stream.write_all(OPEN_REQUEST_PREFIX.as_bytes())?;
    stream.write_all(sender_version.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.write_all(comic_path.to_string_lossy().as_bytes())?;
    stream.write_all(b"\n")?;
    // 队列（可选）：路径之后一行一个绝对路径，读到 EOF 为止。
    // 写失败**不算请求失败**——老阅读器只读前两行就断开，写队列会吃到 EPIPE；
    // 回包（版本）是它在读之前就写好的，仍能读出来（只是没有队列，退回目录兜底）。
    for item in queue {
        if stream.write_all(item.to_string_lossy().as_bytes()).is_err() {
            break;
        }
        if stream.write_all(b"\n").is_err() {
            break;
        }
    }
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
    _queue: &[PathBuf],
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
    let Some(version) = first.strip_prefix(OPEN_REQUEST_PREFIX) else {
        // 老书库：整行就是路径，没有版本也没有队列——**不能**在这里继续读到 EOF：
        // 老书库发完这一行可能还开着连接（2026-10-05 实测会把读取线程挂住）。
        if first.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "打开请求缺少路径",
            ));
        }
        return Ok(OpenRequest {
            path: PathBuf::from(first),
            sender_version: None,
            queue: Vec::new(),
        });
    };
    let mut second = String::new();
    if reader.read_line(&mut second)? == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "打开请求缺少路径",
        ));
    }
    let path = second.trim_end_matches(['\n', '\r']).to_string();
    if path.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "打开请求缺少路径",
        ));
    }
    // 队列（可选）：剩下的每一行都是一个绝对路径，读到 EOF 为止。
    // 新书库读完回包就会断开，所以这里能正常收尾；没有队列的老新书库（0.1.57 之前）
    // 发完两行不关也只会等到 400ms 回包超时后断开，同样会 EOF。
    let mut queue = Vec::new();
    for line in reader.lines() {
        let line = line?;
        let trimmed = line.trim_end_matches(['\n', '\r']);
        if !trimmed.is_empty() {
            queue.push(PathBuf::from(trimmed));
        }
    }
    Ok(OpenRequest {
        path: PathBuf::from(path),
        sender_version: Some(version.trim().to_string()).filter(|text| !text.is_empty()),
        queue,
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

        let reply = send_open_request(&socket, Path::new("/comics/星落 01.cbz"), "0.1.0", &[])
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
        assert!(request.queue.is_empty(), "老书库没有队列");
    }

    /// 新协议带**书库网格顺序**：路径之后的每一行都是一个绝对路径（用户 2026-10-05）。
    #[cfg(unix)]
    #[test]
    fn sends_and_receives_queue_with_the_request() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = reader_open_socket_path(dir.path());
        let listener = bind_open_listener(&socket).expect("监听");
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("接受连接");
            write_open_version_reply(&mut stream, "0.2.0").expect("回包版本");
            read_open_request(&mut stream).expect("读取请求")
        });
        let queue = vec![
            PathBuf::from("/comics/星落 01.cbz"),
            PathBuf::from("/comics/星落 02.cbz"),
            PathBuf::from("/comics/星落 03.cbz"),
        ];
        let reply = send_open_request(&socket, Path::new("/comics/星落 02.cbz"), "0.1.0", &queue)
            .expect("发送")
            .expect("应拿到阅读器版本");
        assert_eq!(reply, "0.2.0");
        let received = handle.join().expect("线程");
        assert_eq!(received.path, PathBuf::from("/comics/星落 02.cbz"));
        assert_eq!(received.queue, queue, "队列要按原顺序原样传到阅读器");
    }

    /// 拉起新进程时的队列文件：原子写入（不留临时文件）+ 按行读回。
    #[test]
    fn queue_file_round_trips_without_leaving_temp_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let queue = vec![
            PathBuf::from("/comics/a.cbz"),
            PathBuf::from("/comics/带空格 的书.cbz"),
        ];
        let path = write_open_queue(dir.path(), &queue).expect("写队列");
        assert!(path.is_file(), "队列文件应落盘：{}", path.display());
        assert_eq!(read_open_queue(&path), queue);
        assert!(
            !path.with_file_name("open-queue.txt.tmp").exists(),
            "原子写入不应留下临时文件"
        );
        // 相同数据再写一次（覆盖）也要是同样的结果
        let again = write_open_queue(dir.path(), &queue).expect("重写队列");
        assert_eq!(read_open_queue(&again), queue);
        assert!(read_open_queue(&dir.path().join("不存在.txt")).is_empty());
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
        let reply =
            send_open_request(&socket, Path::new("/comics/a.cbz"), "0.1.0", &[]).expect("发送");
        assert_eq!(reply, None, "没有回包 → 版本未知");
        handle.join().expect("线程");
    }

    #[cfg(unix)]
    #[test]
    fn send_without_listener_fails_so_caller_can_fall_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = reader_open_socket_path(dir.path());
        assert!(send_open_request(&socket, Path::new("/comics/a.cbz"), "0.1.0", &[]).is_err());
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
