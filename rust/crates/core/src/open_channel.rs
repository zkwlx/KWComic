//! 书库 → 阅读器的本机打开通道（Unix domain socket，见 `docs/08` M3-14「socket 优先 + 参数兜底」）。
//!
//! 协议：一次连接写一行 UTF-8 的漫画绝对路径（`\n` 结尾），服务端不回包。
//! 数据来源：书库应用的“用阅读器打开”；消费方：正在运行的阅读器进程。
//! 非 Unix 平台没有本机 socket：`send_open_request` 返回 `Unsupported`，调用方走参数兜底。

use std::path::{Path, PathBuf};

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

/// 把“打开这本漫画”的请求发给正在运行的阅读器。
///
/// 返回 `Ok(())` 表示请求已送达（阅读器进程存在且接受连接）；
/// 文件不存在 / 连接被拒 → `Err`，调用方应回退到参数拉起或 `open -a`。
#[cfg(unix)]
pub fn send_open_request(socket_path: &Path, comic_path: &Path) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(socket_path)?;
    stream.write_all(comic_path.to_string_lossy().as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()
}

#[cfg(not(unix))]
pub fn send_open_request(_socket_path: &Path, _comic_path: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "本机打开通道仅在 Unix 平台可用",
    ))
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

/// 读取一条打开请求（服务端调用；按行读取，去掉换行）。
#[cfg(unix)]
pub fn read_open_request(stream: std::os::unix::net::UnixStream) -> std::io::Result<PathBuf> {
    use std::io::{BufRead, BufReader};

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let read = reader.read_line(&mut line)?;
    if read == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "打开请求为空",
        ));
    }
    let path = line.trim_end_matches(['\n', '\r']);
    if path.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "打开请求缺少路径",
        ));
    }
    Ok(PathBuf::from(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn sends_and_receives_open_request() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = reader_open_socket_path(dir.path());
        let listener = bind_open_listener(&socket).expect("监听");

        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("接受连接");
            read_open_request(stream).expect("读取请求")
        });

        send_open_request(&socket, Path::new("/comics/星落 01.cbz")).expect("发送");
        let received = handle.join().expect("线程");
        assert_eq!(received, PathBuf::from("/comics/星落 01.cbz"));
    }

    #[cfg(unix)]
    #[test]
    fn send_without_listener_fails_so_caller_can_fall_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = reader_open_socket_path(dir.path());
        assert!(send_open_request(&socket, Path::new("/comics/a.cbz")).is_err());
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
