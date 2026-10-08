//! 两个应用共用的小工具：日志、后端选择、体积/时间格式化、访达定位、拉起阅读器、
//! Finder「打开方式」投递（`finder_open`）、macOS 系统「关于」菜单接管（`about_panel`）、
//! 应用级性能探针（`perf`）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

pub mod about_panel;
pub mod app_activate;
pub mod finder_open;
pub mod keychain;
pub mod pdfium;
pub mod perf;
pub mod theme;
pub mod update_check;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// 书库拉起阅读器时传入的「启动方版本」环境变量（阅读器启动时据此比对）。
pub const LAUNCHER_VERSION_ENV: &str = "CS_LAUNCHER_VERSION";

/// 与对端应用的版本比对结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionStatus {
    /// 一致：不需要提示。
    Matched,
    /// 对端版本不同（带对端版本号）。
    Different(String),
    /// 对端没有回报版本：多半是旧版本（旧协议没有回包能力），也可能读取超时。
    Unknown,
}

/// 比对两个应用的版本（纯逻辑，便于单测）：`remote` 为 `None` 表示对端没回报版本。
///
/// 版本号是 `[workspace.package] version` 的字符串（形如 `0.1.0`），这里只做相等判断，
/// 不解释语义——两个应用必须来自**同一次构建/同一份安装**，否则界面与数据结构都可能对不上。
pub fn compare_version(local: &str, remote: Option<&str>) -> VersionStatus {
    match remote {
        Some(version) if version == local => VersionStatus::Matched,
        Some(version) => VersionStatus::Different(version.to_string()),
        None => VersionStatus::Unknown,
    }
}

/// `--version` / `-V`：打印「<应用名> <版本>」并返回 `true`（进程入口据此直接退出，
/// 不建窗口）。两个应用共用同一个版本号，所以输出里的版本总是一致。
pub fn print_version_if_requested(app_name: &str) -> bool {
    let requested = std::env::args()
        .skip(1)
        .any(|argument| argument == "--version" || argument == "-V");
    if requested {
        println!("{app_name} {}", crate::APP_VERSION);
    }
    requested
}

/// 初始化日志（两个应用共用；重复调用无副作用）。
///
/// 输出到 stderr，同时追加到 `target/app.log`：`.app` 由 `open` 拉起时看不到终端输出，
/// 排查问题时直接看这个文件。级别用 `CS_LOG` 控制（默认 debug）——
/// 有意不读 `RUST_LOG`：开发机上的全局 `RUST_LOG=warn` 会把 POC 的调试日志全过滤掉。
pub fn init_logging() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        use tracing_subscriber::fmt::writer::{BoxMakeWriter, MakeWriterExt};
        let filter = std::env::var("CS_LOG")
            .ok()
            .and_then(|value| tracing_subscriber::EnvFilter::try_new(value).ok())
            .unwrap_or_else(|| {
                // 只看我们自己的日志，压掉 wgpu / slint 内部的 debug 噪音
                tracing_subscriber::EnvFilter::new(
                    "debug,wgpu_core=warn,wgpu_hal=warn,naga=warn,softbuffer=info,i-slint=info,slint=info",
                )
            });
        let log_path = log_file_path();
        if let Some(parent) = log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // 打不开日志文件不阻塞启动，但要说清楚原因（不静默失败）
        let opened = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path);
        let (file, open_error) = match opened {
            Ok(file) => (Some(file), None),
            Err(error) => (None, Some(error)),
        };
        let writer = file
            .map(|file| BoxMakeWriter::new(std::sync::Mutex::new(file)))
            .unwrap_or_else(|| BoxMakeWriter::new(std::io::stderr))
            .and(std::io::stderr);
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(writer)
            .with_ansi(false)
            .try_init();
        // panic 兜底（docs/02 §4.4）：装完 subscriber 再装 hook，panic 才会写进应用日志。
        comic_core::panic::install_panic_hook();
        if let Some(error) = open_error {
            tracing::warn!(log = %log_path.display(), %error, "日志文件打不开，只写 stderr");
        }
        tracing::debug!(log = %log_path.display(), "日志系统就绪");
    });
}

/// 日志文件位置：`CS_LOG_DIR` > 开发检出根目录的 `target/` > 用户数据目录的 `logs/`。
///
/// 开发时希望日志就在仓库里（`target/app.log`，方便 tail）；打包后的 `.app` 没有仓库目录，
/// 于是落到 `~/Library/Application Support/KWComic/logs/`（`docs/03` 的数据目录约定）。
fn log_file_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("CS_LOG_DIR") {
        return PathBuf::from(dir).join("app.log");
    }
    // `CARGO_MANIFEST_DIR` = <仓库>/crates/app → 仓库根在两级之上
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let dev_log = repo_root.join("target").join("app.log");
    if dev_log.parent().is_some_and(Path::is_dir) {
        return dev_log;
    }
    comic_core::paths::logs_dir(&data_root()).join("app.log")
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

/// 主题决策（`docs/12` GAP-P0-1）：命令行 / `CS_THEME` > 设置里的 `themeMode` > 系统外观。
///
/// 运行时整窗换主题在 macOS + Skia 下有局部不重绘问题（`docs/12` R2），所以主题只在启动时定。
pub fn resolve_dark_mode(theme_mode: &str) -> bool {
    resolve_dark_mode_for(theme_mode, "")
}

/// 同 [`resolve_dark_mode`]，但 `theme.mode = custom` 时按 `theme.custom` 的 `basedOn`
/// 决定深浅基底（`docs/07` §6.2）；自定义 JSON 坏了就按系统外观兜底。
pub fn resolve_dark_mode_for(theme_mode: &str, theme_custom: &str) -> bool {
    if std::env::args().any(|argument| argument == "--light") {
        return false;
    }
    match std::env::var("CS_THEME")
        .map(|value| value.to_ascii_lowercase())
        .as_deref()
    {
        Ok("light") => return false,
        Ok("dark") => return true,
        _ => {}
    }
    match theme_mode {
        "light" => false,
        "dark" => true,
        "custom" => theme::parse(theme_custom)
            .ok()
            .flatten()
            .map(|custom| custom.based_on_dark)
            .unwrap_or_else(|| system_prefers_dark().unwrap_or(true)),
        // `system`：跟随系统外观；探测不到时保持 POC 一贯的深色
        _ => system_prefers_dark().unwrap_or(true),
    }
}

/// 系统是否处于深色外观；探测不到返回 `None`（非 macOS 或 `defaults` 不可用）。
fn system_prefers_dark() -> Option<bool> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let output = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleInterfaceStyle"])
        .output()
        .ok()?;
    // 深色外观下该键为 "Dark"；浅色外观下键不存在（命令失败、stdout 为空）
    Some(String::from_utf8_lossy(&output.stdout).trim() == "Dark")
}

/// 应用数据根目录（macOS: `~/Library/Application Support/KWComic`）。
///
/// 两个应用共用同一份数据目录：设置、库注册表、阅读状态库都在这里（docs/11 第 8 节）。
/// `CS_DATA_ROOT` 可以覆盖（集成测试与「书库用自定义数据目录」时，拉起阅读器会把它传下去，
/// 保证两个进程看到同一份数据与同一个单实例 socket）；正常启动不设置。
pub fn data_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("CS_DATA_ROOT") {
        return PathBuf::from(dir);
    }
    comic_core::paths::default_app_data_root().unwrap_or_else(|| PathBuf::from(".comic-suite"))
}

/// 本机当前时区相对 UTC 的偏移（秒；东八区 = 28800）。
///
/// 用途：统计面板把「阅读量 / 更新日期」归到**本地日**（`docs/05` LIB-43）。跨夏令时的历史
/// 日期会有一小时量级的偏差，对「每天读了几本」这种统计可以接受（比整日错位好得多）。
/// 时区是平台细节，所以留在这里由上层注入给领域层（`AGENTS.md` §4）。
#[cfg(target_os = "macos")]
pub fn local_utc_offset_seconds() -> i32 {
    objc2_foundation::NSTimeZone::localTimeZone().secondsFromGMT() as i32
}

#[cfg(not(target_os = "macos"))]
pub fn local_utc_offset_seconds() -> i32 {
    // 两个应用目前只发布 macOS；其它平台先按 UTC 处理
    0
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

/// 按字节预算淘汰的 LRU（阅读器的页面缓存用；预算来自设置 `memoryBudgetMb`）。
///
/// 与 [`LruCache`] 的区别：条目带权重，插入后从最旧的开始淘汰，**只淘汰刚好够的条目**。
/// 单条就超过预算时不淘汰（否则会把刚渲染好的页面立刻丢掉，页面永远显示不出来）。
pub struct ByteLruCache<K, V> {
    budget: usize,
    used: usize,
    map: std::collections::HashMap<K, (V, usize)>,
    order: std::collections::VecDeque<K>,
}

impl<K: std::hash::Hash + Eq + Clone, V> ByteLruCache<K, V> {
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            budget: budget_bytes.max(1),
            used: 0,
            map: std::collections::HashMap::new(),
            order: std::collections::VecDeque::new(),
        }
    }

    /// 调整预算；收紧时立即按 LRU 淘汰（设置面板改「内存预算」时调用）。
    pub fn set_budget(&mut self, budget_bytes: usize) {
        self.budget = budget_bytes.max(1);
        self.evict();
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key).map(|(value, _)| value)
    }

    pub fn insert(&mut self, key: K, value: V, bytes: usize) {
        if let Some((_, old_bytes)) = self.map.insert(key.clone(), (value, bytes)) {
            self.used = self.used.saturating_sub(old_bytes);
        } else {
            self.order.push_back(key);
        }
        self.used = self.used.saturating_add(bytes);
        self.evict();
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
        self.used = 0;
    }

    pub fn used_bytes(&self) -> usize {
        self.used
    }

    fn evict(&mut self) {
        while self.used > self.budget && self.map.len() > 1 {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some((_, bytes)) = self.map.remove(&oldest) {
                self.used = self.used.saturating_sub(bytes);
            }
        }
    }
}

/// 计数加千位分隔符（5125 → "5,125"；统计页的大数字用）。
pub fn format_count(value: i64) -> String {
    let digits = value.max(0).to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    let bytes = digits.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if index > 0 && (bytes.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(*byte as char);
    }
    out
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
        0 if delta < 3_600 => crate::tr!("刚刚").to_string(),
        0 => crate::tr!("{} 小时前", delta / 3_600),
        1..=6 => crate::tr!("{} 天前", days),
        _ => format_date(unix_seconds),
    }
}

/// UTC 秒 → `YYYY-MM-DD`（只做展示，不引入时区库）。
pub fn format_date(unix_seconds: i64) -> String {
    let (year, month, day) = civil_from_days(unix_seconds.div_euclid(86_400));
    format!("{year:04}-{month:02}-{day:02}")
}

/// UTC 秒 → `MM-DD`（统计面板的「最近 30 天」标签用）。
pub fn format_day(unix_seconds: i64) -> String {
    let (_, month, day) = civil_from_days(unix_seconds.div_euclid(86_400));
    format!("{month:02}-{day:02}")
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

/// 找阅读器可执行文件：环境变量 `CS_READER_BIN` → 可执行文件同目录 → 正式包隔壁的 Reader.app
/// → 仓库构建目录（debug 优先）。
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
        // 同一个构建目录 / 同一个 .app 的 Contents/MacOS
        candidates.push(dir.join("comic-reader"));
        // 打包形态：<…>/KWComic.app/Contents/MacOS → 隔壁的 KWComicReader.app。
        // **只在正式包里这么找**：`scripts/dev-app.sh` 产出的 `dev-*.app` 旁边没有配套的
        // Reader.app，而 `target/` 里可能还留着以前 bundle.sh 打出来的旧包——那样 dev 书库
        // 会拉起旧阅读器（2026-09-30 实测踩坑）。dev 情况直接跳过，交给下面的仓库构建目录。
        let bundle_name = dir
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .and_then(|name| name.to_str());
        if bundle_name.is_some_and(|name| name.starts_with("KWComic")) {
            candidates.push(
                dir.join("..")
                    .join("..")
                    .join("..")
                    .join("KWComicReader.app")
                    .join("Contents")
                    .join("MacOS")
                    .join("comic-reader"),
            );
        }
    }
    // workspace 的构建目录（`CARGO_MANIFEST_DIR` = <仓库>/crates/app，仓库根在两级之上）
    // debug 优先：开发循环里 debug 才是最新构建，release 只用于打包（旧 release 会让人以为"没更新"）
    let workspace_target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target");
    candidates.push(workspace_target.join("debug").join("comic-reader"));
    candidates.push(workspace_target.join("release").join("comic-reader"));
    candidates
        .into_iter()
        .find(|path| path.is_file())
        // 候选里带 `..`（打包形态的隔壁 .app），落盘前先规整，日志里路径才好读
        .map(|path| path.canonicalize().unwrap_or(path))
}

/// 用阅读器打开漫画；返回 `Ok(Some(提示))` 表示已打开但**版本不一致**（调用方要提示用户），
/// 找不到可执行文件时返回 `Err` 由调用方降级处理。
///
/// `data_root` 由调用方注入（书库的 `Inner` 持有）：socket 路径与拉起阅读器时传下去的
/// `CS_DATA_ROOT` 都用它，两个进程因此指向同一份数据（集成测试用临时目录）。
pub fn open_in_reader(data_root: &Path, path: &Path) -> Result<Option<String>, String> {
    open_in_reader_with_queue(data_root, path, &[])
}

/// 同 [`open_in_reader`]，但带上**书库当前网格顺序**（用户 2026-10-05：切上一部 / 下一部
/// 要按用户看到的那份顺序走，而不是阅读器按同目录文件名重排）。
///
/// 队列走两条路：已有阅读器在跑 → 跟着 socket 请求一起发过去；
/// 没有 → 写进 `<data>/reader/open-queue.txt`（原子替换）并给新进程 `--queue-file`。
pub fn open_in_reader_with_queue(
    data_root: &Path,
    path: &Path,
    queue: &[std::path::PathBuf],
) -> Result<Option<String>, String> {
    // 单实例优先（docs/12 P2-2）：已有阅读器在监听打开通道时，直接把路径转发过去，
    // 复用同一个窗口；连不上才回退到拉起新进程。
    let socket_path = comic_core::open_channel::reader_open_socket_path(data_root);
    match comic_core::open_channel::send_open_request(&socket_path, path, crate::APP_VERSION, queue)
    {
        Ok(remote_version) => {
            tracing::info!(
                path = %path.display(),
                local_version = crate::APP_VERSION,
                remote_version = ?remote_version,
                "已把打开请求转发给运行中的阅读器"
            );
            return Ok(version_notice_for_reader(remote_version.as_deref()));
        }
        Err(error) => {
            tracing::debug!(%error, "没有运行中的阅读器，回退到拉起新进程");
        }
    }
    let Some(binary) = find_reader_binary() else {
        let message = crate::tr!(
            "没有找到阅读器可执行文件（开发时先 ./scripts/run.sh build，或设置 CS_READER_BIN）"
        );
        tracing::warn!("{message}");
        return Err(message.to_string());
    };
    // 拉起新进程：队列放命令行太长（几千条路径），落文件后传 `--queue-file`
    let queue_file = (!queue.is_empty())
        .then(|| comic_core::open_channel::write_open_queue(data_root, queue).ok())
        .flatten();
    // 拉起了哪一个二进制要留痕：dev 书库曾经命中 target/ 里旧的正式包，排查时全靠日志
    tracing::info!(
        binary = %binary.display(),
        from_env = std::env::var("CS_READER_BIN").is_ok(),
        "拉起阅读器"
    );
    let mut command = std::process::Command::new(binary);
    command
        .arg(path)
        // 阅读器启动时据此比对版本（两个应用必须同版本；不一致时阅读器会提示）
        .env(LAUNCHER_VERSION_ENV, crate::APP_VERSION)
        // 同一份数据目录（含单实例 socket / 阅读状态库）
        .env("CS_DATA_ROOT", data_root);
    if let Some(queue_file) = queue_file.as_ref() {
        command.arg("--queue-file").arg(queue_file);
    }
    command.spawn().map(|_| None).map_err(|error| {
        tracing::warn!(%error, "拉起阅读器失败");
        crate::tr!("拉起阅读器失败：{}", error,)
    })
}

/// 书库侧：转发给运行中的阅读器之后，根据对端回报的版本决定要不要提示用户。
fn version_notice_for_reader(remote_version: Option<&str>) -> Option<String> {
    match compare_version(crate::APP_VERSION, remote_version) {
        VersionStatus::Matched => None,
        VersionStatus::Different(remote) => {
            tracing::warn!(
                remote,
                local = crate::APP_VERSION,
                "运行中的阅读器版本不一致"
            );
            Some(crate::tr!(
                "运行中的阅读器版本是 {}，当前书库是 {}：版本不一致，建议退出阅读器后用同一版本打开",
                remote,
                crate::APP_VERSION,
            ))
        }
        VersionStatus::Unknown => {
            tracing::warn!("运行中的阅读器没有回报版本（可能是旧版本）");
            Some(crate::tr!(
                "运行中的阅读器没有回报版本（可能是旧版本）：建议退出它后用当前版本打开，或更新到同一版本"
            ))
        }
    }
}

/// 启动时把窗口铺满显示器工作区（docs/12 P2-6）。
///
/// 用「最大化」（macOS 上就是 Zoom 到可见区域，自动避让菜单栏与 Dock），等价于旧版的
/// `apply_work_area` 的效果；多显示器与缩放因子交给系统处理。
/// `--windowed` 保留固定 1440×900 的窗口（调试布局时用）。
///
/// **必须在 `ui.show()` 之前调用**：Slint 会把最大化写进窗口创建属性，窗口第一帧就是
/// 工作区尺寸；show 之后再最大化则是对已映射窗口调用 `zoom:`，会走 AppKit 的缩放动画，
/// 而且首帧按 preferred 尺寸布局（2026-09-30 的「打开漫画从小变大」反馈）。
///
/// 里面先把「当前尺寸」显式设一遍：`i-slint-backend-winit` 在首次 show 时，只要没有显式尺寸，
/// 就会把窗口 resize 回组件的 preferred 尺寸（`set_visibility` 的 `ShownFirstTime` 分支），
/// 那会把创建时的最大化撤销（实测 3716×2054 → 2880×1800）；设过显式尺寸后这条路径被跳过。
pub fn apply_work_area(window: &slint::Window) {
    if std::env::args().any(|argument| argument == "--windowed") {
        // 显式给一个尺寸：winit 后端首次 show 时若没设过尺寸，会按**组件布局信息**的
        // preferred 开窗；而布局 preferred 取决于内容（读者/书库都可能被某个窄元素带偏，
        // 2026-10-01 实测阅读器一度只有 760×480）。`--windowed` 是调试布局用的，固定 1440×900。
        let scale = f64::from(window.scale_factor()).max(1.0);
        window.set_size(slint::PhysicalSize::new(
            (1440.0 * scale) as u32,
            (900.0 * scale) as u32,
        ));
        tracing::info!(width = 1440, height = 900, "--windowed：固定窗口尺寸");
        return;
    }
    let current = window.size();
    window.set_size(current);
    window.set_maximized(true);
    tracing::info!("窗口已铺满显示器工作区（docs/12 P2-6；--windowed 可关）");
}

/// 去掉文件扩展名。
pub fn strip_extension(file_name: &str) -> String {
    match file_name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.to_string(),
        _ => file_name.to_string(),
    }
}

/// 是否是 PDF（PDF 走 pdfium 渲染 / 外部打开的降级路径，不进会话，见 `docs/11` §3.6）。
pub fn is_pdf(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

/// 当前正在处理的指针事件带的修饰键：`(⌘, ⇧)`。
///
/// 为什么要直接问 AppKit：Slint 1.18.1 的 winit 后端在 macOS 上不保证把修饰键带进事件
/// （`docs/12` R8 是键盘侧的实测；指针事件的 `modifiers` 同样不可靠），而「⌘ 点击切换选择 /
/// ⇧ 点击选范围」是 macOS 的通用习惯，必须能用。处理点击时我们还跑在 AppKit 的
/// `-[NSApplication sendEvent:]` 里，`NSApplication.currentEvent()` 就是这次点击的事件。
///
/// 非 macOS、不在主线程、或拿不到当前事件（例如测试后端的合成事件）→ `(false, false)`，
/// 调用方按普通点击处理。
pub fn pointer_modifiers() -> (bool, bool) {
    #[cfg(target_os = "macos")]
    {
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSApplication, NSEventModifierFlags};

        let Some(mtm) = MainThreadMarker::new() else {
            return (false, false);
        };
        let Some(event) = NSApplication::sharedApplication(mtm).currentEvent() else {
            return (false, false);
        };
        let flags = event.modifierFlags();
        (
            flags.contains(NSEventModifierFlags::Command),
            flags.contains(NSEventModifierFlags::Shift),
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        (false, false)
    }
}

/// 用系统默认程序打开文件（PDF 未内嵌渲染时的降级，见 `docs/11` §3.6）。
pub fn open_externally(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let command = ("open", vec![path.as_os_str().to_os_string()]);
    #[cfg(target_os = "windows")]
    let command = (
        "cmd",
        vec![
            std::ffi::OsString::from("/C"),
            std::ffi::OsString::from("start"),
            std::ffi::OsString::from(""),
            path.as_os_str().to_os_string(),
        ],
    );
    #[cfg(all(unix, not(target_os = "macos")))]
    let command = ("xdg-open", vec![path.as_os_str().to_os_string()]);
    std::process::Command::new(command.0)
        .args(command.1)
        .spawn()
        .map(|_| ())
        .map_err(|error| crate::tr!("拉起系统程序失败：{}", error))
}

#[cfg(test)]
mod cache_tests {
    // 测试里允许 expect / unwrap（同 crate 其他模块的做法）
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use super::{ByteLruCache, VersionStatus, compare_version, version_notice_for_reader};

    #[test]
    fn evicts_oldest_until_within_budget() {
        let mut cache = ByteLruCache::new(100);
        cache.insert(1, "a", 60);
        cache.insert(2, "b", 30);
        assert_eq!(cache.used_bytes(), 90);
        assert_eq!(cache.get(&1), Some(&"a"));

        cache.insert(3, "c", 50);
        assert_eq!(cache.used_bytes(), 80, "只淘汰刚好够的条目");
        assert_eq!(cache.get(&1), None, "最旧的先出");
        assert_eq!(cache.get(&2), Some(&"b"));
        assert_eq!(cache.get(&3), Some(&"c"));
    }

    #[test]
    fn shrinking_budget_evicts_immediately() {
        let mut cache = ByteLruCache::new(1000);
        cache.insert(1, "a", 400);
        cache.insert(2, "b", 400);
        cache.set_budget(500);
        assert_eq!(cache.used_bytes(), 400);
        assert_eq!(cache.get(&1), None);
    }

    #[test]
    fn oversized_single_entry_is_kept() {
        let mut cache = ByteLruCache::new(10);
        cache.insert(1, "huge", 999);
        assert_eq!(cache.get(&1), Some(&"huge"), "单项超预算也要能显示");
    }

    #[test]
    fn version_compare_matches_different_and_unknown() {
        assert_eq!(
            compare_version("0.1.0", Some("0.1.0")),
            VersionStatus::Matched
        );
        assert_eq!(
            compare_version("0.1.0", Some("0.2.0")),
            VersionStatus::Different("0.2.0".to_string())
        );
        assert_eq!(
            compare_version("0.1.0", None),
            VersionStatus::Unknown,
            "对端没有回报版本（旧版本）要能被识别"
        );
    }

    #[test]
    fn library_notice_distinguishes_old_and_different_reader() {
        // 书库侧：转发给运行中的阅读器之后拿到的对端版本
        assert!(
            version_notice_for_reader(Some(crate::APP_VERSION)).is_none(),
            "版本一致不该提示"
        );
        let different = version_notice_for_reader(Some("0.9.9")).expect("版本不同的提示");
        assert!(
            different.contains("0.9.9") && different.contains(crate::APP_VERSION),
            "提示里应带上双方版本：{different}"
        );
        let unknown = version_notice_for_reader(None).expect("旧阅读器（没回包）的提示");
        assert!(
            unknown.contains("旧版本"),
            "没回包要提示可能是旧版本：{unknown}"
        );
    }
}
