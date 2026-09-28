//! 两个应用共用的小工具：日志、后端选择、体积/时间格式化、访达定位、拉起阅读器。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// 初始化日志（两个应用共用；重复调用无副作用）。
///
/// 输出到 stderr，同时追加到 `target/poc.log`：`.app` 由 `open` 拉起时看不到终端输出，
/// 排查问题时直接看这个文件。级别用 `POC_LOG` 控制（默认 debug）——
/// 有意不读 `RUST_LOG`：开发机上的全局 `RUST_LOG=warn` 会把 POC 的调试日志全过滤掉。
pub fn init_logging() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        use tracing_subscriber::fmt::writer::{BoxMakeWriter, MakeWriterExt};
        let filter = std::env::var("POC_LOG")
            .ok()
            .and_then(|value| tracing_subscriber::EnvFilter::try_new(value).ok())
            .unwrap_or_else(|| {
                // 只看我们自己的日志，压掉 wgpu / slint 内部的 debug 噪音
                tracing_subscriber::EnvFilter::new(
                    "debug,wgpu_core=warn,wgpu_hal=warn,naga=warn,softbuffer=info,i-slint=info,slint=info",
                )
            });
        let log_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("poc.log");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .ok();
        let writer = file
            .map(|file| BoxMakeWriter::new(std::sync::Mutex::new(file)))
            .unwrap_or_else(|| BoxMakeWriter::new(std::io::stderr))
            .and(std::io::stderr);
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(writer)
            .with_ansi(false)
            .try_init();
        tracing::debug!(log = %log_path.display(), "日志系统就绪");
    });
}

/// 后端选择：winit 窗口 + **Skia** 渲染器（docs/11 第 3.5 节）。
///
/// 两个应用都只编入 `renderer-skia`，选不到就直接失败，不静默降级到别的渲染器。
pub fn select_backend() -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new()
        .backend_name("winit".to_string())
        .renderer_name("skia".to_string())
        .select()?;
    tracing::info!("渲染后端：winit + skia");
    Ok(())
}

/// 是否要求浅色主题（`--light` 或 `POC_THEME=light`）。
pub fn want_light_theme() -> bool {
    std::env::args().any(|argument| argument == "--light")
        || std::env::var("POC_THEME")
            .map(|value| value.eq_ignore_ascii_case("light"))
            .unwrap_or(false)
}

/// 应用数据根目录（macOS: `~/Library/Application Support/ComicSuite`）。
///
/// 与 Tauri 版共用同一份数据目录：设置、库注册表、阅读状态库都在这里（docs/11 第 8 节）。
pub fn data_root() -> PathBuf {
    comic_core::paths::default_app_data_root().unwrap_or_else(|| PathBuf::from(".comic-suite"))
}

/// 极简 LRU（书库的封面缓存与阅读器的页面缓存共用）。
pub struct LruCache<K, V> {
    capacity: usize,
    map: std::collections::HashMap<K, V>,
    order: std::collections::VecDeque<K>,
}

impl<K: std::hash::Hash + Eq + Clone, V> LruCache<K, V> {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            map: std::collections::HashMap::new(),
            order: std::collections::VecDeque::new(),
        }
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key)
    }

    pub fn contains(&self, key: &K) -> bool {
        self.map.contains_key(key)
    }

    pub fn insert(&mut self, key: K, value: V) {
        if self.map.insert(key.clone(), value).is_none() {
            self.order.push_back(key);
        }
        while self.map.len() > self.capacity {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.map.remove(&oldest);
        }
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

/// 人类可读体积（1234567 → "1.2 MB"）。
pub fn format_bytes(bytes: i64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes.max(0) as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// 入库时间：7 天内显示"N 天前"，更早显示日期。
pub fn format_added(unix_seconds: i64, now_unix: i64) -> String {
    let delta = now_unix.saturating_sub(unix_seconds).max(0);
    let days = delta / 86_400;
    match days {
        0 if delta < 3_600 => "刚刚".to_string(),
        0 => format!("{} 小时前", delta / 3_600),
        1..=6 => format!("{days} 天前"),
        _ => format_date(unix_seconds),
    }
}

/// UTC 秒 → `YYYY-MM-DD`（只做展示，不引入时区库）。
fn format_date(unix_seconds: i64) -> String {
    let (year, month, day) = civil_from_days(unix_seconds.div_euclid(86_400));
    format!("{year:04}-{month:02}-{day:02}")
}

/// Howard Hinnant 的 days → civil date 算法。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// 当前时间（UTC 秒）。
pub fn now_unix() -> i64 {
    use comic_core::clock::Clock;
    comic_core::clock::SystemClock.now_unix()
}

/// 在系统文件管理器里定位文件（macOS 访达 / Windows 资源管理器 / Linux xdg-open）。
pub fn reveal_in_finder(path: &Path) {
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(target_os = "windows")]
    let result = std::process::Command::new("explorer")
        .arg(format!("/select,{}", path.display()))
        .spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = std::process::Command::new("xdg-open")
        .arg(path.parent().unwrap_or(path))
        .spawn();
    if let Err(error) = result {
        tracing::warn!(path = %path.display(), error = %error, "打开文件管理器失败");
    }
}

/// 找阅读器可执行文件：环境变量 → 同目录 → 主仓库 target/{debug,release}。
///
/// POC 不重做阅读器（见 docs/11 的 M2），所以这里只是把现有 Tauri 版阅读器拉起来。
pub fn find_reader_binary() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("CS_READER_BIN") {
        let candidate = PathBuf::from(value);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(current) = std::env::current_exe()
        && let Some(dir) = current.parent()
    {
        candidates.push(dir.join("comic-reader"));
        if let Some(target) = dir.parent() {
            candidates.push(target.join("release").join("comic-reader"));
            if let Some(repo) = target.parent() {
                candidates.push(repo.join("target").join("debug").join("comic-reader"));
                candidates.push(repo.join("target").join("release").join("comic-reader"));
            }
        }
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // POC 自己的构建目录（书库以 .app 启动时，找不到同级二进制，要走这里）
    candidates.push(manifest.join("target").join("debug").join("comic-reader"));
    candidates.push(manifest.join("target").join("release").join("comic-reader"));
    if let Some(repo) = manifest.parent() {
        candidates.push(repo.join("target").join("debug").join("comic-reader"));
        candidates.push(repo.join("target").join("release").join("comic-reader"));
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// 用阅读器打开漫画；找不到可执行文件时返回 `Err` 由调用方降级处理。
pub fn open_in_reader(path: &Path) -> Result<(), String> {
    let binary =
        find_reader_binary().ok_or_else(|| "没有找到 comic-reader 可执行文件".to_string())?;
    std::process::Command::new(binary)
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("拉起阅读器失败：{error}"))
}

/// 去掉文件扩展名。
pub fn strip_extension(file_name: &str) -> String {
    match file_name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.to_string(),
        _ => file_name.to_string(),
    }
}
