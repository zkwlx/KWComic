//! 截图回归（`docs/12` GAP-P3-2）：测试后端 + **Skia 光栅化** → `Window::take_snapshot()` → 与基线 PNG 比对。
//!
//! - 基线在 `crates/app/tests/screenshots/*.png`，是**本地资产、不进版本库**（用户 2026-10-03 要求）；
//!   本地重生成：`UPDATE_SCREENSHOTS=1 ./scripts/run.sh test -p comic-suite-desktop --test screenshots`
//! - 没有基线的场景打印一行「跳过」后继续：全新 clone / CI 不会因为没有基线而失败
//! - 阈值：单通道差 > 12 的像素占比 ≤ 0.5%（跨机器/字体光栅化会有细微差别，但布局变化一定超）
//! - 失败时把实际截图写到 `target/screenshot-diff/<名字>.png`，方便和基线并排看
//! - 基线是「macOS + Skia + 系统字体」的产物：换平台/大改字体时要重新生成（CI 目前就是 macOS）
//! - 夹具库固定在 `/tmp/kwcomic-demo-library`：信息面板 / 统计页会把库路径画进截图，
//!   随机 tempdir 名字的字形宽度会让路径换行位置在两次运行之间漂移（2026-10-13 实测 0.7%）
//!
//! 为什么只放**一个** `#[test]`：测试后端每个进程只能初始化一次（装全局 platform）。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::{Cell, RefCell};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use comic_core::clock::Clock;
use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_reader_core::{PersistedState, ReaderStateStore};
use comic_suite_desktop::settings::{AppScope, SettingKey, SettingValue, Settings};
use comic_suite_desktop::{
    AppWindow, ReaderWindow, library::app::App as LibraryApp, reader::app::App as ReaderApp,
};
use slint::{ComponentHandle, Model, PhysicalSize, SharedPixelBuffer, SharedString};

/// 基线目录（相对 crate 根，测试进程的 cwd 不确定，所以用编译期路径）。
const BASELINE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/screenshots");
/// 允许的差异像素占比（单通道差 > [`CHANNEL_DELTA`] 才算差异）。
const MAX_DIFF_RATIO: f64 = 0.005;
const CHANNEL_DELTA: i16 = 12;
/// 因为本地没有基线而跳过的场景数（跑完在末尾汇总打印一次）。
static SKIPPED_BASELINES: AtomicUsize = AtomicUsize::new(0);
/// 固定的窗口尺寸（逻辑像素 × 缩放因子 1）：两个场景都用它，保证基线与当前一致。
const WINDOW_SIZE: (u32, u32) = (1280, 860);
/// 宽窗口基线：模拟放大/铺满工作区时单行工具栏的观感。
const WIDE_WINDOW_SIZE: (u32, u32) = (1760, 980);
/// 小窗口基线（书库窗口的最小宽度就是 960px）：单行工具栏 + 更多菜单在这档必须能操作所有动作。
const NARROW_WINDOW_SIZE: (u32, u32) = (960, 700);

/// 截图夹具的固定根目录：库路径会写进截图，路径必须可复现（见文件头说明）。
/// 测试开始时清空重建，结束时由 `Drop` 清理。
struct ScreenshotFixture(PathBuf);

impl ScreenshotFixture {
    fn new() -> Self {
        let root = PathBuf::from("/tmp/kwcomic-demo-library");
        if root.exists() {
            std::fs::remove_dir_all(&root).expect("清理旧夹具目录");
        }
        std::fs::create_dir_all(&root).expect("建夹具目录");
        Self(root)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScreenshotFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 等条件成立（或超时）：真实事件循环里每 20ms 检查一次。
///
/// 注意：事件循环可能被**别处残留的 `quit_event_loop()`**（例如上一段 `settle` 的定时器、
/// 或应用自己的异步回调）提前结束。这里在超时之前反复重进事件循环，
/// 而不是只跑一次就下结论——否则会出现「条件明明会成立，却因为循环被提前打断而判失败」的假阴性
/// （2026-09-30 排查书签缩略图截图时实测到：缩略图随后就绪，但断言已经提前失败）。
fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool + 'static) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        // 先跑一小段事件循环再判定：把刚刚 `invoke_from_event_loop` 投递进来的回调（例如
        // 「打开漫画」的结果）消化掉——否则会读到上一部漫画的旧状态（2026-09-30 实测：
        // 上一部也是 1 页，`page_count == 1 && !page_loading` 提前成立）。
        slint::Timer::single_shot(Duration::from_millis(20), || {
            let _ = slint::quit_event_loop();
        });
        slint::run_event_loop().expect("事件循环");
        if condition() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
    }
}

fn settle(millis: u64) {
    let done = Rc::new(Cell::new(false));
    let flag = Rc::clone(&done);
    slint::Timer::single_shot(Duration::from_millis(millis), move || {
        flag.set(true);
        let _ = slint::quit_event_loop();
    });
    slint::run_event_loop().expect("事件循环");
    assert!(done.get(), "等待 {millis}ms 失败");
}

/// 切换界面语言（截图回归要覆盖「英文标签更宽」的排版；`index` 是 `Language::index()`）。
fn switch_language(ui: &AppWindow, data_root: &Path, language: &str, index: i32) {
    let mut settings = Settings::load(AppScope::Library, data_root);
    settings
        .set(
            SettingKey::Language,
            SettingValue::Text(language.to_string()),
        )
        .expect("设置语言");
    comic_suite_desktop::i18n::apply(settings.value());
    ui.set_language_mode(index);
    settle(200);
}

/// 读取演示封面素材（`scripts/make-demo-covers.py` 生成、`assets/demo-covers/` 入库）。
/// 夹具用真实比例的插画页代替纯色块：截图（与官网素材）才有可看性（用户 2026-10-13）。
fn demo_cover(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/demo-covers")
        .join(name);
    std::fs::read(&path)
        .unwrap_or_else(|error| panic!("读取演示素材 {} 失败：{error}", path.display()))
}

/// 写一个逐页使用指定素材（PNG 字节）的 CBZ：页尺寸由素材本身决定，保证基线可复现。
fn write_cbz_with_arts(path: &Path, arts: &[Vec<u8>]) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for (index, art) in arts.iter().enumerate() {
        writer
            .start_file(format!("{:03}.png", index + 1), options)
            .expect("写条目");
        writer.write_all(art).expect("写图片");
    }
    writer.finish().expect("收尾");
}

/// 写一个棋盘格图案的单页 CBZ（放大镜截图用：镜片里的格子放大后应明显更大）。
fn write_pattern_cbz(path: &Path) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    let mut canvas = image::RgbaImage::from_pixel(80, 112, image::Rgba([235, 235, 235, 255]));
    for y in 0..112u32 {
        for x in 0..80u32 {
            if ((x / 8) + (y / 8)) % 2 == 0 {
                canvas.put_pixel(x, y, image::Rgba([45, 65, 95, 255]));
            }
        }
    }
    // 中央一块纯红：肉眼确认镜片中心对上了光标位置
    for y in 48..64u32 {
        for x in 32..48u32 {
            canvas.put_pixel(x, y, image::Rgba([200, 60, 60, 255]));
        }
    }
    // 左上角的红条：旋转前后位置不同（棋盘格对称，没它看不出转没转）
    for y in 8..28u32 {
        for x in 8..18u32 {
            canvas.put_pixel(x, y, image::Rgba([200, 60, 60, 255]));
        }
    }
    let mut png = Vec::new();
    canvas
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码 PNG");
    writer.start_file("001.png", options).expect("写条目");
    writer.write_all(&png).expect("写图片");
    writer.finish().expect("收尾");
}

/// 给统计屏造阅读账本：写一份真实的「阅读器状态库」，再让库按 hash 对账合并。
///
/// 走的是生产链路的两个公开接口（`ReaderStateStore` → `sync_from_reader_state`），
/// 而不是往库里塞测试专用的写口；`plan` 是 `(阅读秒数, 打开次数, 几天前打开)`。
fn seed_reading_ledger(library_root: &Path, data_root: &Path, plan: &[(i64, i64, i64)]) {
    let reader_db = comic_core::paths::reader_state_db_path(data_root);
    let reader = ReaderStateStore::open(&reader_db).expect("阅读状态库");
    let store = LibraryStore::open(library_root).expect("打开库");
    let comics = store.list_comics(100).expect("列表");
    let now = comic_core::clock::SystemClock.now_unix();
    for (row, (seconds, opens, days_ago)) in comics.iter().zip(plan) {
        // 库里存的是相对库根的路径（见 `ingest`），阅读器状态库按绝对路径记录
        let path = library_root.join(&row.path);
        let hash = comic_archive::content_hash(&path).expect("内容哈希");
        reader
            .save(
                &hash,
                &path,
                &row.file_name,
                row.page_count,
                &PersistedState::default(),
                now - days_ago * 86_400,
            )
            .expect("写阅读器状态");
        for _ in 0..*opens {
            reader.note_opened(&hash).expect("记打开次数");
        }
        reader.add_reading_seconds(&hash, *seconds).expect("记时长");
    }
    store
        .sync_from_reader_state(&reader_db, None)
        .expect("账本对账");
}

/// 按标题前缀取漫画 id。
///
/// 不能硬编码 id：扫描入库用的是 8 个 worker 并发写库，自增 id 的顺序**不确定**
/// （2026-10-04 实测同一份 fixture 两次跑出不同的 id 归属，`library-context-menu` 基线因此飘了 19%）。
fn comic_id_by_title(ui: &AppWindow, prefix: &str) -> i32 {
    let comics = ui.get_comics();
    (0..comics.row_count())
        .filter_map(|index| comics.row_data(index))
        .find(|card| card.title.starts_with(prefix))
        .map(|card| card.id)
        .unwrap_or_else(|| panic!("fixture 里应有标题以 {prefix} 开头的漫画"))
}

/// 把实际截图与基线比对；`UPDATE_SCREENSHOTS=1` 时只写基线。
fn assert_matches_baseline(name: &str, snapshot: &SharedPixelBuffer<slint::Rgba8Pixel>) {
    let baseline_path = Path::new(BASELINE_DIR).join(format!("{name}.png"));
    let actual = image::RgbaImage::from_raw(
        snapshot.width(),
        snapshot.height(),
        snapshot.as_bytes().to_vec(),
    )
    .expect("构造实际截图");
    if std::env::var_os("UPDATE_SCREENSHOTS").is_some() {
        std::fs::create_dir_all(BASELINE_DIR).expect("建基线目录");
        actual.save(&baseline_path).expect("写基线");
        println!("已更新基线：{}", baseline_path.display());
        return;
    }
    let baseline = match image::open(&baseline_path) {
        Ok(image) => image.to_rgba8(),
        Err(_) => {
            // 基线不进版本库：本地没生成过就跳过这一张，不让全新 clone / CI 挂掉
            SKIPPED_BASELINES.fetch_add(1, Ordering::Relaxed);
            println!(
                "跳过截图 {name}：本地没有基线 {}（UPDATE_SCREENSHOTS=1 生成）",
                baseline_path.display()
            );
            return;
        }
    };
    assert_eq!(
        (baseline.width(), baseline.height()),
        (actual.width(), actual.height()),
        "窗口尺寸变了（{name}）：请确认是有意调整后重生成基线"
    );
    let total = (baseline.width() * baseline.height()) as usize;
    let differing = baseline
        .pixels()
        .zip(actual.pixels())
        .filter(|(left, right)| {
            left.0
                .iter()
                .zip(right.0.iter())
                .any(|(a, b)| (*a as i16 - *b as i16).abs() > CHANNEL_DELTA)
        })
        .count();
    let ratio = differing as f64 / total as f64;
    if ratio > MAX_DIFF_RATIO {
        let diff_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target")
            .join("screenshot-diff");
        let _ = std::fs::create_dir_all(&diff_dir);
        let actual_path = diff_dir.join(format!("{name}.png"));
        let _ = actual.save(&actual_path);
        panic!(
            "截图 {name} 与基线差异 {:.3}%（阈值 {:.3}%）：实际图在 {}",
            ratio * 100.0,
            MAX_DIFF_RATIO * 100.0,
            actual_path.display()
        );
    }
    println!(
        "截图 {name} 通过（差异 {:.4}%，{}×{}）",
        ratio * 100.0,
        actual.width(),
        actual.height()
    );
}

#[test]
fn screenshots_match_baseline() {
    // 真实光栅化（Skia）+ 真实时间：截图要走到产品同一条渲染路径
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: false,
            threading: true,
            renderer_name: Some("skia".into()),
        },
    )))
    .expect("设置测试后端");

    let temp = ScreenshotFixture::new();
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(&library_root).expect("建库目录");
    // 多目录结构（LIB-09）：目录管理是书库的招牌，所有书库截图都应该看得到目录树。
    // 根目录放四本散书；子目录分「系列（卷一 / 卷二）」与「单行本」。
    let store = LibraryStore::create(&library_root, "截图库").expect("建库");
    let series_id = store.create_folder(None, "系列").expect("建系列");
    let volume_id = store
        .create_folder(Some(series_id), "卷一")
        .expect("建卷一");
    store
        .create_folder(Some(series_id), "卷二")
        .expect("建卷二");
    store.create_folder(None, "单行本").expect("建单行本");
    drop(store);
    // 书名与封面素材成套（scripts/make-demo-covers.py）：第一本做成 3 页
    // （封面 + 两张内页）——网格卡片上会显示「◀ ▶ 换封面」小胶囊（LIB-07）。
    for (relative_path, art_names) in [
        (
            "星际漂流 000.cbz",
            vec![
                "starfall-drift-cover.png",
                "starfall-drift-page-a.png",
                "starfall-drift-page-b.png",
            ],
        ),
        ("深海底语 001.cbz", vec!["deep-whisper-cover.png"]),
        ("城市之光 002.cbz", vec!["city-lights-cover.png"]),
        // 超长标题：卡片标题要占满两行、第二行末尾用「…」（用户 2026-10-01 反馈）
        (
            "光年之外 004 这是一个非常非常长的标题用来验证两行显示与省略号 [上卷].cbz",
            vec!["beyond-lightyear-cover.png"],
        ),
        (
            "系列/卷一/山海拾遗 001.cbz",
            vec!["mountain-tales-cover.png"],
        ),
        (
            "系列/卷一/山海拾遗 002.cbz",
            vec!["mountain-tales-cover-b.png"],
        ),
        ("系列/卷二/夜航西飞 001.cbz", vec!["night-flight-cover.png"]),
        (
            "系列/卷二/夜航西飞 002.cbz",
            vec!["night-flight-cover-b.png"],
        ),
        ("单行本/机械之心 001.cbz", vec!["clockwork-heart-cover.png"]),
        ("单行本/纸上王朝 003.cbz", vec!["paper-dynasty-cover.png"]),
    ] {
        let arts: Vec<Vec<u8>> = art_names.into_iter().map(demo_cover).collect();
        write_cbz_with_arts(&library_root.join(relative_path), &arts);
    }
    {
        let store = LibraryStore::open(&library_root).expect("打开库");
        let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(summary.added, 10, "首扫应入库 10 部");
        // 标签 / 阅读列表各一个并挂到「深海底语 001」：右键菜单的折叠行（2026-10-13）要有样可看
        let label = store.create_label("科幻", None).expect("建标签");
        let list = store.create_reading_list("周末").expect("建阅读列表");
        let sample = store
            .list_comics(100)
            .expect("列表")
            .into_iter()
            .find(|row| row.file_name.starts_with("深海底语 001"))
            .expect("深海底语 001 应入库");
        store
            .set_comic_label(sample.id, label.id, true)
            .expect("挂标签");
        store
            .set_comic_in_list(sample.id, list.id, true)
            .expect("加列表");
    }

    // ── 场景 1：书库主窗口（网格 + 侧栏 + 工具栏 + 空信息面板）──
    {
        let data_root = temp.path().join("data-library");
        let settings = Settings::load(AppScope::Library, &data_root);
        let ui = AppWindow::new().expect("创建书库窗口");
        // 与 `library::run()` 同一条链路：版本号由入口注入（关于对话框会显示它）
        ui.set_app_version(SharedString::from(comic_suite_desktop::APP_VERSION));
        let app = LibraryApp::new(&ui, settings, data_root);
        // 主窗口保持显示：重复文件管理是独立窗口，关掉它之后事件循环不能因"零可见窗口"退出
        ui.show().expect("显示主窗口");
        ui.window()
            .set_size(PhysicalSize::new(WINDOW_SIZE.0, WINDOW_SIZE.1));
        ui.invoke_switch_library(slint::SharedString::from(
            library_root.to_string_lossy().to_string(),
        ));
        let grid = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || grid.get_total_count()
                == 10),
            "打开库后网格应有 10 部漫画"
        );
        // ListView 的可见行是渲染时才实例化的：先出一帧，卡片 init 才会发出封面请求；
        // 再等封面解码回投（异步）后才截图，避免把「封面还没上屏」的中间态写进基线。
        let _ = ui.window().take_snapshot();
        let cards_ui = ui.clone_strong();
        let _ = wait_until(Duration::from_secs(20), move || {
            let model = cards_ui.get_comics();
            let rows = model.row_count();
            rows > 0
                && (0..rows)
                    .filter_map(|index| model.row_data(index))
                    .all(|card| card.has_cover)
        });
        settle(120);
        let snapshot = ui.window().take_snapshot().expect("书库截图");
        assert_matches_baseline("library-main", &snapshot);

        // 卡片悬停（用户 2026-10-03）：指针压在封面底部「◀ ▶」翻页胶囊上时，
        // 卡片悬停态不能消失，且按钮自身要有悬停高亮（两个半边各自 hover / pressed）。
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                position: slint::LogicalPosition::new(317.0, 350.0),
            });
        settle(200);
        let snapshot = ui.window().take_snapshot().expect("卡片悬停截图");
        assert_matches_baseline("library-card-hover", &snapshot);
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                position: slint::LogicalPosition::new(1270.0, 850.0),
            });
        settle(120);

        // 封面背景层（LIB-37）：选中第一本 → 它的封面做背景（低分辨率交付 + 交叉淡入）；
        // 拍完关掉，后面的基线不带背景。
        let background_target = ui.get_comics().row_data(0).expect("第一张卡片").id;
        ui.invoke_select_comic_with(background_target, false, false);
        let selected = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                selected.get_has_selection() && selected.get_detail().id == background_target
            }),
            "背景场景要先选中一部漫画"
        );
        ui.invoke_set_background_from_cover(true);
        let background_ui = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                if background_ui.get_background_layer_a() {
                    background_ui.get_background_cover_a().size().width > 0
                } else {
                    background_ui.get_background_cover_b().size().width > 0
                }
            }),
            "封面背景应就绪"
        );
        settle(400); // 交叉淡入 300ms
        let snapshot = ui.window().take_snapshot().expect("封面背景截图");
        assert_matches_baseline("library-background", &snapshot);
        ui.invoke_set_background_from_cover(false);
        settle(150);

        // 列表模式（用户 2026-10-04 选定的「右侧预览」方案）：文本列 + 选中项封面在右栏。
        // 列：名称 / 当前 / 总页 / 评分 / 大小 / 状态；选中行左侧 2px 强调条。
        // 基线要同时覆盖「在读 / 已读 / 有评分 / 未读」四种状态（fixture 默认全是未读）。
        let list_target = {
            let store = LibraryStore::open(&library_root).expect("打开库");
            let comics = store.list_comics(10).expect("列表");
            let id_of = |prefix: &str| {
                comics
                    .iter()
                    .find(|row| row.file_name.starts_with(prefix))
                    .map(|row| row.id)
                    .expect("fixture 漫画")
            };
            let (started, read, rated) = (
                id_of("星际漂流 000"),
                id_of("城市之光 002"),
                id_of("深海底语 001"),
            );
            store.set_progress(started, 2, false).expect("在读");
            store.set_rating(started, 4.0).expect("评分");
            store.set_read(read, true).expect("已读");
            store.set_rating(rated, 3.5).expect("评分");
            started as i32
        };
        ui.invoke_sort_changed(ui.get_sort_index());
        let seeded_ui = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                let model = seeded_ui.get_comics();
                (0..model.row_count())
                    .filter_map(|index| model.row_data(index))
                    .any(|card| card.read)
            }),
            "写库后列表模型应刷新出「已读」状态"
        );
        ui.set_view_mode(1);
        ui.invoke_select_comic_with(list_target, false, false);
        let list_ui = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || list_ui.get_selected_id()
                == list_target
                && list_ui.get_detail().id == list_target
                && list_ui.get_detail().has_cover),
            "列表模式选中后，右侧信息面板应带封面就绪"
        );
        settle(200);
        let snapshot = ui.window().take_snapshot().expect("列表模式截图");
        assert_matches_baseline("library-list", &snapshot);
        ui.set_view_mode(0);
        // 复位到一个确定的选中（右键菜单场景会再显式选一次，这里只是别把列表的选中带过去）
        ui.invoke_select_comic_with(comic_id_by_title(&ui, "深海底语 001"), false, false);
        settle(150);

        // 卡片右键菜单（2026-09-29 重做）：固定图标槽 / 分组标题 / 危险色 / 超高时滚动
        let menu_id = comic_id_by_title(&ui, "深海底语 001");
        ui.invoke_select_comic_with(menu_id, false, false);
        let menu_ui = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || menu_ui.get_selected_id()
                == menu_id
                && menu_ui.get_detail().id == menu_id
                && menu_ui.get_detail().has_cover),
            "右键菜单场景的前置选中应就绪"
        );
        ui.set_context_menu_id(menu_id);
        ui.set_context_menu_x(180.0);
        ui.set_context_menu_y(120.0);
        ui.invoke_context_menu_opened(menu_id);
        ui.set_show_context_menu(true);
        settle(200);
        let snapshot = ui.window().take_snapshot().expect("右键菜单截图");
        assert_matches_baseline("library-context-menu", &snapshot);
        ui.set_show_context_menu(false);
        settle(100);

        // 目录右键菜单 + 库切换菜单：2026-10-01 与卡片右键菜单统一成同一套 MenuPopup
        //（阴影 / 圆角 / 行高 / 图标槽 / 悬停色），这里各留一张基线肉眼比对。
        ui.set_folder_menu_id(3);
        ui.set_folder_menu_x(150.0);
        ui.set_folder_menu_y(200.0);
        ui.set_show_folder_menu(true);
        settle(150);
        let snapshot = ui.window().take_snapshot().expect("目录右键菜单截图");
        assert_matches_baseline("library-folder-menu", &snapshot);
        ui.set_show_folder_menu(false);
        settle(80);

        ui.set_library_entries(slint::ModelRc::new(slint::VecModel::from(vec![
            comic_suite_desktop::LibraryEntryItem {
                name: SharedString::from("未命名文件夹"),
                path: SharedString::from("/Volumes/SSD1TB/未命名文件夹"),
                current: true,
            },
            comic_suite_desktop::LibraryEntryItem {
                name: SharedString::from("花咲家的幸福生活"),
                path: SharedString::from("/Users/zkw/Downloads/花咲家的幸福生活"),
                current: false,
            },
        ])));
        ui.set_show_library_menu(true);
        settle(150);
        let snapshot = ui.window().take_snapshot().expect("库切换菜单截图");
        assert_matches_baseline("library-library-menu", &snapshot);
        ui.set_show_library_menu(false);
        settle(80);

        // 排序下拉：2026-10-01 起自绘（原来是 std-widgets 的 ComboBox，弹层跟别的菜单不一样）
        ui.set_show_sort_menu(true);
        settle(150);
        let snapshot = ui.window().take_snapshot().expect("排序下拉截图");
        assert_matches_baseline("library-sort-menu", &snapshot);
        ui.set_show_sort_menu(false);
        settle(80);

        // 缩略图大小浮层（用户 2026-10-04）：滑块 + 四档预设，锚在工具栏右侧
        ui.set_show_thumb_size_menu(true);
        settle(150);
        let snapshot = ui.window().take_snapshot().expect("缩略图大小浮层截图");
        assert_matches_baseline("library-thumb-size", &snapshot);
        ui.set_show_thumb_size_menu(false);
        ui.invoke_set_card_target_width(220.0);
        ui.invoke_refresh_card_covers();
        settle(200);
        let snapshot = ui.window().take_snapshot().expect("大缩略图截图");
        assert_matches_baseline("library-cards-large", &snapshot);
        ui.invoke_set_card_target_width(150.0);
        ui.invoke_refresh_card_covers();
        settle(200);

        // 统计对话框（2026-10-01 重做视觉）：KPI 卡片 + 阅读进度分段条 + 分布 / 趋势 / 榜单
        // 阅读排行需要真账本：先按生产链路（阅读器状态库 → 对账）造几笔阅读记录
        seed_reading_ledger(
            &library_root,
            &temp.path().join("reader-data"),
            &[(5_400, 3, 0), (1_800, 1, 1), (660, 9, 3), (120, 2, 6)],
        );
        // 系列进度（0.1.88）要有系列名与已读状态才出图：直接写库造两组样本
        // （只服务这一张快照，拍完立刻还原，后面的基线不带上它们）。
        {
            let store = LibraryStore::open(&library_root).expect("打开库");
            let connection = store.connection().expect("连接");
            for (file_name, series, read) in [
                ("星际漂流 000.cbz", "星落", 1),
                ("深海底语 001.cbz", "星落", 0),
                ("城市之光 002.cbz", "海の記憶", 1),
            ] {
                connection
                    .execute(
                        "UPDATE comic_info SET series = ?1, read = ?2
                         WHERE id = (SELECT comic_info_id FROM comic WHERE file_name = ?3)",
                        rusqlite::params![series, read, file_name],
                    )
                    .expect("写系列进度样本");
            }
        }
        ui.invoke_open_stats();
        let stats_ui = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                stats_ui.get_stats_kpis().row_count() == 5
                    && stats_ui.get_stats_recent().row_count() == 30
                    && stats_ui.get_stats_series_a().row_count()
                        + stats_ui.get_stats_series_b().row_count()
                        >= 6
            }),
            "统计模型应就绪（5 张 KPI + 最近 30 天 + 系列进度）"
        );
        // 系列进度按「文件名启发式」派生：三组各 2 卷（夜航西飞 / 山海拾遗 / 星落）
        // ＋ 三组 1 卷，按 卷数降序、名字升序取前一半进左列（见 library::stats）。
        assert_eq!(
            ui.get_stats_series_a().row_count(),
            3,
            "系列进度左列应有 3 行"
        );
        assert_eq!(
            ui.get_stats_series_b().row_count(),
            3,
            "系列进度右列应有 3 行"
        );
        settle(200);
        let snapshot = ui.window().take_snapshot().expect("统计对话框截图");
        assert_matches_baseline("library-stats", &snapshot);
        ui.set_show_stats(false);
        {
            let store = LibraryStore::open(&library_root).expect("打开库");
            store
                .connection()
                .expect("连接")
                .execute(
                    "UPDATE comic_info SET series = '', read = 0
                     WHERE id IN (SELECT comic_info_id FROM comic
                                  WHERE file_name IN ('星际漂流 000.cbz', '深海底语 001.cbz',
                                                      '城市之光 002.cbz'))",
                    [],
                )
                .expect("还原系列样本");
        }
        settle(100);

        // 大库加载遮罩（LIB-02）：阻塞式加载页排版单独留基线
        ui.set_show_loading(true);
        ui.set_loading_progress(0.42);
        ui.set_loading_headline(SharedString::from("正在加载漫画库… 2145 / 5122"));
        ui.set_loading_detail(SharedString::from(
            "已入库 2103 本 · 当前：10/10？エアリーソックス/[サンプル] 长文件名示例.zip",
        ));
        settle(150);
        let snapshot = ui.window().take_snapshot().expect("加载遮罩截图");
        assert_matches_baseline("library-loading", &snapshot);
        ui.set_show_loading(false);
        settle(100);

        // 设置对话框（含 LIB-34 第三方阅读器区块与 i18n 开关）单独留一张基线
        ui.set_show_settings(true);
        settle(200);
        let snapshot = ui.window().take_snapshot().expect("设置对话框截图");
        assert_matches_baseline("library-settings", &snapshot);
        // 自定义主题编辑器（docs/07 §6.2）：切到「自定义」时展开的 token 表
        ui.invoke_set_theme_mode(3);
        settle(200);
        let snapshot = ui.window().take_snapshot().expect("自定义主题编辑器截图");
        assert_matches_baseline("library-theme-editor", &snapshot);
        ui.invoke_set_theme_mode(0);
        settle(150);
        ui.set_show_settings(false);
        // 切主题模式会弹一条 4 秒自动消失的 toast，计时挂在真实时间上：并行跑测试时事件循环
        // 累计时间变长，它会提前消失（2026-10-09 实测 `library-narrow-en` 因此假失败）。
        // 显式点掉，后面的基线不依赖它何时消失。
        ui.invoke_dismiss_toast();
        settle(100);

        // 搜索语法帮助（LIB-10）：字段表来自 core，例图防止表格排版被改坏
        ui.set_show_search_help(true);
        settle(200);
        let snapshot = ui.window().take_snapshot().expect("搜索帮助截图");
        assert_matches_baseline("library-search-help", &snapshot);
        ui.set_show_search_help(false);

        // 关于对话框：产品版本号（书库 / 阅读器共用）单独留一张基线
        ui.set_show_about(true);
        settle(200);
        let snapshot = ui.window().take_snapshot().expect("关于对话框截图");
        assert_matches_baseline("library-about", &snapshot);
        ui.set_show_about(false);
        settle(100);

        // 目录树（LIB-09）：两级目录 + 缩进参考线 + 展开箭头 + 面包屑；选中子目录后截图
        //（目录结构在夹具初始化时就建好：所有书库截图都要看得到多目录）
        {
            let tree = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(20), move || {
                    let rows = tree.get_sidebar_rows();
                    (0..rows.row_count())
                        .filter_map(|index| rows.row_data(index))
                        .any(|row| row.kind == 2 && row.label == "系列")
                }),
                "侧栏应出现「系列」目录"
            );
            // 顶层目录默认展开；没展开就点一下（避免依赖具体默认值）
            let series_expanded = {
                let rows = ui.get_sidebar_rows();
                (0..rows.row_count())
                    .filter_map(|index| rows.row_data(index))
                    .find(|row| row.kind == 2 && row.id == series_id as i32)
                    .map(|row| row.expanded)
                    .unwrap_or(false)
            };
            if !series_expanded {
                ui.invoke_toggle_folder(series_id as i32);
            }
            ui.invoke_select_item(slint::SharedString::from(format!("folder:{volume_id}")));
            let crumb = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(20), move || {
                    crumb.get_view_title() == "卷一" && crumb.get_folder_crumbs().row_count() == 3
                }),
                "选中子目录后应有三级面包屑"
            );
            settle(300);
            let snapshot = ui.window().take_snapshot().expect("目录树截图");
            assert_matches_baseline("library-tree", &snapshot);
        }

        // 系列详情页头部（docs/17 #2）：侧栏点「山海拾遗」→ 头部（卷数 / 进度条 / 缺卷 / 封面墙）。
        // 注意窗口还是 1280：目录树场景把宽度改过，这里按需要恢复由后面的场景负责。
        {
            ui.invoke_select_item(slint::SharedString::from("series:山海拾遗"));
            let header = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(20), move || {
                    header.get_show_series_header()
                        && header.get_total_count() == 2
                        && (0..header.get_series_covers().row_count()).all(|index| {
                            header
                                .get_series_covers()
                                .row_data(index)
                                .map(|item| item.status == 1)
                                .unwrap_or(false)
                        })
                }),
                "选中系列后头部与封面墙都应就绪"
            );
            settle(200);
            let snapshot = ui.window().take_snapshot().expect("系列头部截图");
            assert_matches_baseline("library-series", &snapshot);
            // 还原上一场景的视图（后面的搜索场景依赖「清空搜索 = 回到卷一」）
            let volume = (0..ui.get_sidebar_rows().row_count())
                .filter_map(|index| ui.get_sidebar_rows().row_data(index))
                .find(|row| row.kind == 2 && row.label == "卷一")
                .map(|row| row.id)
                .unwrap_or(0);
            ui.invoke_select_item(slint::SharedString::from(format!("folder:{volume}")));
            let restored = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(10), move || restored.get_total_count()
                    == 2
                    && !restored.get_show_series_header()),
                "应回到卷一的目录视图"
            );
        }

        // 宽窗口：单行工具栏，搜索框与弹性空格吸收余量，右侧分组贴右
        ui.window()
            .set_size(PhysicalSize::new(WIDE_WINDOW_SIZE.0, WIDE_WINDOW_SIZE.1));
        settle(300);
        let snapshot = ui.window().take_snapshot().expect("宽窗口截图");
        assert_matches_baseline("library-wide", &snapshot);

        // 小窗口（最小宽度 960px）：单行工具栏必须放得下，低频动作进「更多 ▾」
        // （2026-09-30 反馈：两层工具栏放大后难看；单行 + 溢出菜单两头都要保住）
        ui.window().set_size(PhysicalSize::new(
            NARROW_WINDOW_SIZE.0,
            NARROW_WINDOW_SIZE.1,
        ));
        settle(300);
        let snapshot = ui.window().take_snapshot().expect("小窗口截图");
        assert_matches_baseline("library-narrow", &snapshot);

        // 「更多 ▾」菜单展开：低频动作在小窗口下也能点到
        ui.set_show_toolbar_menu(true);
        settle(150);
        let snapshot = ui.window().take_snapshot().expect("更多菜单截图");
        assert_matches_baseline("library-narrow-more", &snapshot);
        ui.set_show_toolbar_menu(false);
        settle(100);

        // 英文标签更宽：同一档窗口再留一张基线，防止英文排版把控件挤出窗口
        let language_root = temp.path().join("data-language");
        switch_language(&ui, &language_root, "en", 2);
        let snapshot = ui.window().take_snapshot().expect("英文小窗口截图");
        assert_matches_baseline("library-narrow-en", &snapshot);
        // 英文宽窗口：量出英文行的真实占用，作为「单行能放多少控件」的依据
        ui.window()
            .set_size(PhysicalSize::new(WIDE_WINDOW_SIZE.0, WIDE_WINDOW_SIZE.1));
        settle(300);
        let snapshot = ui.window().take_snapshot().expect("英文宽窗口截图");
        assert_matches_baseline("library-wide-en", &snapshot);
        switch_language(&ui, &language_root, "zh-CN", 1);
        ui.window()
            .set_size(PhysicalSize::new(WINDOW_SIZE.0, WINDOW_SIZE.1));

        // ── 右栏信息面板（2026-10-03 重排）：封面 + 标题/进度/评分并排，
        //    「元数据」默认收起；展开态也留一张基线（点分区标题后的样子）──
        {
            let cards = ui.get_comics();
            let first_id = (0..cards.row_count())
                .filter_map(|index| cards.row_data(index))
                .map(|card| card.id)
                .find(|id| *id > 0)
                .expect("目录视图里应有漫画");
            ui.invoke_select_comic(first_id);
            let panel = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(10), move || {
                    panel.get_detail().id == first_id && panel.get_detail().has_cover
                }),
                "信息面板应加载出选中漫画与封面"
            );
            assert!(
                !ui.get_inspector_metadata_expanded(),
                "信息面板的元数据默认应收起"
            );
            settle(200);
            let snapshot = ui.window().take_snapshot().expect("信息面板截图");
            assert_matches_baseline("library-inspector", &snapshot);

            ui.set_inspector_metadata_expanded(true);
            settle(150);
            let snapshot = ui
                .window()
                .take_snapshot()
                .expect("信息面板（元数据展开）截图");
            assert_matches_baseline("library-inspector-expanded", &snapshot);
            ui.set_inspector_metadata_expanded(false);
            settle(100);

            // 「文件」一节（单行键值 + 路径自动换行）在 860px 高的窗口里被折叠在滚动区下方，
            // 单独用一档高窗口留一张：覆盖用户 2026-10-03 反馈的这块排版
            ui.window().set_size(PhysicalSize::new(WINDOW_SIZE.0, 1200));
            settle(250);
            let snapshot = ui.window().take_snapshot().expect("信息面板（全高）截图");
            assert_matches_baseline("library-inspector-full", &snapshot);
            ui.window()
                .set_size(PhysicalSize::new(WINDOW_SIZE.0, WINDOW_SIZE.1));
            settle(250);
        }

        // ── 搜索态（2026-10-03）：从全库搜索、「找到 N 部」、左栏只列命中目录、
        //    搜索框右侧出现清空按钮（✕）──
        {
            // 真实链路是输入框先写 text 再回调 search-changed；这里两步都做，基线才看得到 ✕
            ui.set_search_text(SharedString::from("山海拾遗"));
            ui.invoke_search_changed(SharedString::from("山海拾遗"));
            let grid = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(10), move || grid.get_total_count() == 2),
                "搜「山海拾遗」应命中系列/卷一里的 2 部"
            );
            settle(250);
            let snapshot = ui.window().take_snapshot().expect("搜索态截图");
            assert_matches_baseline("library-search", &snapshot);
            ui.invoke_clear_search();
            let grid = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(10), move || grid.get_total_count() == 2),
                "清空搜索后回到卷一视图"
            );
        }

        // ── 重复文件管理（2026-10-03 重做）：复制一份同内容 CBZ → 扫描 →
        //    每组显示副本数/可释放、每份的目录与入库·修改时间、保留/删除列 ──
        {
            std::fs::copy(
                library_root.join("深海底语 001.cbz"),
                library_root.join("系列/卷一/深海底语 001 副本.cbz"),
            )
            .expect("复制重复文件");
            // 上面的搜索场景停在「卷一」视图，重扫前先回「全部漫画」，断言口径才是整库
            ui.invoke_select_item(SharedString::from("view:all"));
            let grid = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(10), move || grid.get_total_count()
                    == 10),
                "回到「全部漫画」后应有 10 部"
            );
            ui.invoke_scan_library();
            let grid = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(30), move || grid.get_total_count()
                    == 11),
                "重扫后应有 11 部（含 1 份副本）"
            );
            // 扫描完成 toast 和主题 toast 一样挂 4 秒真实时间：显式点掉，基线不依赖它何时消失
            settle(300);
            ui.invoke_dismiss_toast();
            settle(100);
            // 重复文件管理现在是独立窗口（铺满工作区）；截图前给它一个稳定尺寸，
            // 并等副本行的封面解码完成（封面是异步补的）。
            ui.invoke_open_duplicates();
            let app_probe = app.clone();
            assert!(
                wait_until(Duration::from_secs(20), move || {
                    let Some(window) = app_probe.duplicates_window() else {
                        return false;
                    };
                    let rows = window.get_duplicates_rows();
                    rows.row_count() > 1
                        && (0..rows.row_count())
                            .filter_map(|index| rows.row_data(index))
                            .any(|row| !row.first && row.cover.size().width > 0)
                }),
                "重复文件管理窗口应列出重复组并补上封面"
            );
            let window = app.duplicates_window().expect("重复文件管理窗口");
            window
                .window()
                .set_size(PhysicalSize::new(WINDOW_SIZE.0, WINDOW_SIZE.1));
            settle(250);
            let snapshot = window.window().take_snapshot().expect("重复文件管理截图");
            assert_matches_baseline("library-duplicates", &snapshot);
            window.invoke_close_window();
            settle(150);
        }

        // ── Comic Vine 三步向导（LIB-24）：没配 Key 时停在「① 配置 Key」，
        //    这一步不发网络请求，适合做纯视觉基线（②③ 的截图需要 mock 传输） ──
        {
            let first = ui
                .get_comics()
                .row_data(0)
                .map(|card| card.id)
                .expect("网格里应有漫画");
            ui.invoke_open_comicvine(first);
            let dialog = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(5), move || {
                    dialog.get_show_comicvine() && dialog.get_comicvine_step() == "key"
                }),
                "未配置 Key 时向导应停在配置步骤"
            );
            settle(200);
            let snapshot = ui.window().take_snapshot().expect("Comic Vine 向导截图");
            assert_matches_baseline("library-comicvine", &snapshot);
            ui.invoke_close_comicvine();
            settle(150);
        }

        // ── 智能列表 / 保存的搜索（docs/17 #4）：保存对话框（这里是空列表状态） ──
        {
            ui.set_search_text(SharedString::from("rating>=4 AND read:false"));
            ui.invoke_open_smart_lists();
            let dialog = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(5), move || dialog
                    .get_show_smart_lists()),
                "智能列表对话框应打开"
            );
            settle(200);
            let snapshot = ui.window().take_snapshot().expect("智能列表截图");
            assert_matches_baseline("library-smartlists", &snapshot);
            ui.invoke_close_smart_lists();
            ui.set_search_text(SharedString::default());
            settle(150);
        }

        // ── 「库受损」启动向导（LIB-30）：另造一个坏库目录（DB 文件头是垃圾），
        //    走「库切换」同一条打开路径 → 自动弹向导 ──
        {
            let corrupt_root = temp.path().join("lib-corrupt");
            let corrupt_meta = corrupt_root.join(".kwcomic");
            std::fs::create_dir_all(corrupt_meta.join("backups")).expect("建坏库目录");
            // 备份列表用主库的一份备份充数（有备份时向导的完整形态）
            if let Ok(mut entries) = std::fs::read_dir(library_root.join(".kwcomic/backups")) {
                if let Some(Ok(entry)) = entries.next() {
                    if entry.path().extension().and_then(|ext| ext.to_str()) == Some("db") {
                        std::fs::copy(entry.path(), corrupt_meta.join("backups/copy.db"))
                            .expect("复制备份");
                    }
                }
            }
            std::fs::write(corrupt_meta.join("library.db"), b"garbage header").expect("破坏 DB");
            ui.invoke_switch_library(slint::SharedString::from(
                corrupt_root.to_string_lossy().to_string(),
            ));
            let wizard = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(20), move || wizard.get_show_corrupt()),
                "损坏的库应弹出「库受损」向导"
            );
            settle(250);
            let snapshot = ui.window().take_snapshot().expect("库受损向导截图");
            assert_matches_baseline("library-corrupt", &snapshot);
            ui.invoke_corrupt_cancel();
            settle(120);
        }
    }

    // ── 场景 2：阅读器单页（工具栏 + 页面 + 底栏）──
    {
        let data_root = temp.path().join("data-reader");
        let settings = Settings::load(AppScope::Reader, &data_root);
        let store = comic_reader_core::ReaderStateStore::in_memory().expect("内存状态库");
        let manager = std::sync::Arc::new(comic_reader_core::SessionManager::new(
            std::sync::Arc::new(store),
        ));
        // PDF（docs/16 P0）：把 pdfium 动态库注入会话层；没有库时结尾的 PDF 场景会跳过
        let pdfium_library = comic_suite_desktop::common::pdfium::locate_library();
        manager.set_pdfium_library(pdfium_library.clone());
        let cache_root = temp.path().join("cache-reader");
        let ui = ReaderWindow::new().expect("创建阅读器窗口");
        // 与 `reader::run()` 同一条链路：版本号由入口注入（工具栏角落会显示它）
        ui.set_app_version(SharedString::from(comic_suite_desktop::APP_VERSION));
        let app = ReaderApp::new(&ui, manager, data_root, cache_root, settings);
        ui.window()
            .set_size(PhysicalSize::new(WINDOW_SIZE.0, WINDOW_SIZE.1));
        app.open_external_path(library_root.join("星际漂流 000.cbz"));
        let reader = ui.clone_strong();
        // 30s：机器在跑其它构建/视频时，逐页尺寸探测 + 每格渲染可能超过 20s
        //（2026-10-01 实测过一次 20s 超时的假失败）
        assert!(
            wait_until(Duration::from_secs(30), move || {
                reader.get_has_comic() && !reader.get_page_loading()
            }),
            "阅读器应打开第一页并结束加载态"
        );
        settle(300);
        // 窗口状态看门狗（250ms 一次）会在启动后下发页面区 inset（让开顶栏 / 底栏），
        // 视口随之变化会再渲染一次：快照前必须再等一次「不再加载」，否则会把「正在渲染…」
        // 的中间态写进基线（2026-10-03 实测）。
        let settled = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(10), move || !settled.get_page_loading()),
            "阅读器应重新稳定（inset 下发后的第二次渲染）"
        );
        settle(200);
        // toast 会自动消失、也可能被后台回投再次点亮：截图前显式清掉，基线才稳定
        //（平铺那张基线也是这么做的）。
        ui.set_toast_text("".into());
        settle(120);
        let snapshot = ui.window().take_snapshot().expect("阅读器截图");
        assert_matches_baseline("reader-single", &snapshot);

        // 场景 2a：工具栏（平时会自动隐藏，这里显式唤出留一张基线）
        // 盯的是分组文案与对齐：模式组（单页/双页/连续/平铺）+ 适配组（整页/宽度/高度/原始）。
        ui.invoke_ui_activity();
        ui.set_show_toolbar(true);
        settle(120);
        let snapshot = ui.window().take_snapshot().expect("阅读器工具栏截图");
        assert_matches_baseline("reader-toolbar", &snapshot);
        ui.set_show_toolbar(false);
        settle(80);

        // 场景 2a2：跳页弹窗（2026-10-03 用户要求把底栏常驻输入框改成弹窗）
        ui.invoke_open_jump_dialog();
        assert!(ui.get_show_jump_dialog(), "G / 菜单应打开跳页弹窗");
        ui.set_jump_text(SharedString::from("2"));
        settle(150);
        let snapshot = ui.window().take_snapshot().expect("跳页弹窗截图");
        assert_matches_baseline("reader-jump-dialog", &snapshot);
        ui.invoke_cancel_jump();
        assert!(!ui.get_show_jump_dialog(), "取消应关闭弹窗");
        settle(100);

        // 场景 2b：放大镜（READ-20）——指针挪到页面上后，镜片应显示在光标旁并放大页面内容
        // 用棋盘格图案：镜片里的格子应该比镜片外大一倍，肉眼看得出放大
        let pattern_comic = temp.path().join("图案 001.cbz");
        write_pattern_cbz(&pattern_comic);
        app.open_external_path(pattern_comic);
        let patterned = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                patterned.get_page_count() == 1 && !patterned.get_page_loading()
            }),
            "图案漫画应渲染完成"
        );
        ui.invoke_toggle_magnifier();
        let magnified = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                magnified.get_magnifier_ready()
            }),
            "放大镜的专属交付图应就绪"
        );
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                position: slint::LogicalPosition::new(420.0, 420.0),
            });
        // 指针一动，镜片里的切片就要跟着指针重取（docs/17 #5 第一步）：先等这次移动被处理
        // （镜片退回软图、启动停手重取），再等新切片就绪——否则快照可能落在「软图 / 旧切片」上。
        settle(50);
        let refreshed = ui.clone_strong();
        let probed = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                // 切片就位 = ready + 交付尺寸等于镜片（软图回退时是主图 × 倍数，不等）
                refreshed.get_magnifier_ready()
                    && (refreshed.get_magnifier_image_width() - refreshed.get_magnifier_width())
                        .abs()
                        < 1.0
            }),
            "指针挪动后切片应重取（当前 {}×{}，镜片 {}×{}）",
            probed.get_magnifier_image_width(),
            probed.get_magnifier_image_height(),
            probed.get_magnifier_width(),
            probed.get_magnifier_height()
        );
        settle(200);
        assert!(ui.get_magnifier_visible(), "指针进窗口后放大镜应显示");
        settle(200);
        let snapshot = ui.window().take_snapshot().expect("放大镜截图");
        assert_matches_baseline("reader-magnifier", &snapshot);
        ui.invoke_toggle_magnifier();
        settle(100);

        // 场景 2b2：逐页旋转（READ-10）—— 只转当前页，图案跟着转 90°
        ui.invoke_rotate_by(1);
        let rotated = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                rotated.get_rotation() == 90 && !rotated.get_page_loading()
            }),
            "当前页应旋转 90° 并重新渲染完"
        );
        settle(150);
        let snapshot = ui.window().take_snapshot().expect("旋转截图");
        assert_matches_baseline("reader-rotation", &snapshot);
        ui.invoke_rotate_by(-1);
        settle(150);

        // 场景 2c：调整 / 设置面板（含放大镜区块）——面板用 `if` 实例化，顺手防止排版被改坏
        ui.invoke_toggle_settings();
        settle(300);
        assert!(ui.get_show_settings(), "设置面板应打开");
        let snapshot = ui.window().take_snapshot().expect("设置面板截图");
        assert_matches_baseline("reader-panel", &snapshot);
        // 面板下半（滚动后）：放大镜默认值（docs/17 #23）——真实滚轮事件滚到该区块
        for _ in 0..3 {
            ui.window()
                .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
                    position: slint::LogicalPosition::new(1150.0, 420.0),
                    delta_x: 0.0,
                    delta_y: -200.0,
                });
        }
        settle(250);
        let snapshot = ui
            .window()
            .take_snapshot()
            .expect("设置面板（放大镜默认值）截图");
        assert_matches_baseline("reader-panel-magnifier-defaults", &snapshot);
        // 面板最底部：启动与实例（单实例开关，docs/17 #23）——继续滚到尽头
        for _ in 0..10 {
            ui.window()
                .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
                    position: slint::LogicalPosition::new(1150.0, 420.0),
                    delta_x: 0.0,
                    delta_y: -200.0,
                });
        }
        settle(250);
        let snapshot = ui
            .window()
            .take_snapshot()
            .expect("设置面板（启动与实例）截图");
        assert_matches_baseline("reader-panel-startup", &snapshot);
        ui.invoke_toggle_settings();
        settle(100);

        // 场景 2c2：快捷键编辑器（docs/17 #6）——动作表 + 录制 / 默认按钮 + 提示行
        ui.invoke_open_shortcuts();
        settle(250);
        assert!(ui.get_show_shortcuts(), "快捷键编辑器应打开");
        let snapshot = ui.window().take_snapshot().expect("快捷键编辑器截图");
        assert_matches_baseline("reader-shortcuts", &snapshot);
        ui.invoke_close_shortcuts();
        settle(120);

        // 场景 2d：末尾提示（READ-03）—— 最后一页再往后翻时出现的横幅
        // 用书库里那套（根目录 4 部）：挑 1 页的城市之光 002，排序上它后面还有书（星际漂流 000）
        app.open_external_path(library_root.join("城市之光 002.cbz"));
        let ended = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                ended.get_page_count() == 1 && !ended.get_page_loading()
            }),
            "末尾提示用的单页漫画应渲染完成"
        );
        ui.invoke_next_page();
        settle(200);
        assert!(
            ui.get_show_end_prompt(),
            "最后一页再翻应出现末尾提示（同目录应有下一部）"
        );
        // 打开漫画时的状态 toast 由计时器自动消失，快照时刻纯看调度：不显式清掉，
        // 基线会随机带 / 不带这条 toast（2026-10-13 实测 0.55% 漂移）。
        ui.set_toast_text("".into());
        settle(120);
        let snapshot = ui.window().take_snapshot().expect("末尾提示截图");
        assert_matches_baseline("reader-end-prompt", &snapshot);
        ui.invoke_dismiss_end_prompt();
        settle(100);

        // 场景 2e：导出页码范围对话框（READ-22）
        ui.invoke_open_export_dialog();
        settle(200);
        assert!(ui.get_show_export(), "导出对话框应打开");
        let snapshot = ui.window().take_snapshot().expect("导出对话框截图");
        assert_matches_baseline("reader-export-dialog", &snapshot);
        ui.invoke_close_export_dialog();
        settle(100);

        // 场景 2f：书签对话框（READ-17）—— 设两格书签后打开，等缩略图就绪再截图
        // 「星空画集」= 6 页封面素材（画集式的演示文件，平铺/书签截图都看它）
        let tile_comic = library_root.join("星空画集 006.cbz");
        write_cbz_with_arts(
            &tile_comic,
            &[
                demo_cover("starfall-drift-cover.png"),
                demo_cover("deep-whisper-cover.png"),
                demo_cover("city-lights-cover.png"),
                demo_cover("clockwork-heart-cover.png"),
                demo_cover("mountain-tales-cover.png"),
                demo_cover("night-flight-cover.png"),
            ],
        );
        app.open_external_path(tile_comic.clone());
        let bookmark_comic = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                bookmark_comic.get_page_count() == 6
            }),
            "书签截图用的 6 页漫画应打开"
        );
        ui.invoke_goto_page(2);
        ui.invoke_set_bookmark(1);
        ui.invoke_goto_page(5);
        ui.invoke_set_bookmark(2);
        ui.invoke_open_bookmarks_dialog();
        let bookmarked = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                let rows = bookmarked.get_bookmarks();
                (0..2).all(|index| {
                    rows.row_data(index)
                        .is_some_and(|item| item.state == 1 && item.image.size().width > 0)
                })
            }),
            "书签缩略图应就绪：{:?}",
            (0..2)
                .map(|index| ui
                    .get_bookmarks()
                    .row_data(index)
                    .map(|item| (item.page, item.state)))
                .collect::<Vec<_>>()
        );
        settle(150);
        let snapshot = ui.window().take_snapshot().expect("书签对话框截图");
        assert_matches_baseline("reader-bookmarks", &snapshot);
        ui.invoke_close_bookmarks_dialog();
        settle(100);

        // 场景 3：平铺总览（READ-29）—— 6 页铺成上下两条带
        app.open_external_path(tile_comic);
        let tiled = ui.clone_strong();
        let tiled_wait = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                tiled.get_page_count() == 6
            }),
            "平铺截图用的 6 页漫画应打开"
        );
        // 书签场景把进度停在第 5 页；平铺截图固定从第 1 页开始（否则基线会随进度漂）
        ui.invoke_goto_page(1);
        assert!(
            wait_until(Duration::from_secs(20), move || {
                tiled_wait.get_page_index() == 1 && !tiled_wait.get_page_loading()
            }),
            "平铺截图前应回到第 1 页"
        );
        ui.invoke_set_mode(3);
        // 等这一屏「稳定」：逐页尺寸探测与每格渲染都是异步的，晚到的结果会整屏重排
        let tiles = ui.get_tile_items();
        let stable_polls = Rc::new(Cell::new(0usize));
        let previous = Rc::new(RefCell::new(Vec::<(i32, f32, f32, f32, f32, i32)>::new()));
        assert!(
            wait_until(Duration::from_secs(30), move || {
                let sample: Vec<(i32, f32, f32, f32, f32, i32)> = (0..tiles.row_count())
                    .filter_map(|index| tiles.row_data(index))
                    .map(|item| {
                        (
                            item.index,
                            item.x,
                            item.y,
                            item.width,
                            item.height,
                            item.status,
                        )
                    })
                    .collect();
                // 「稳定」= 每个格子都到终态（1 成功 / 2 失败）且连续 5 次采样不再变化。
                // 以前只认 status == 1：只要有一格渲染失败（负载高时可能超时），这里会一直等
                // 到超时，报错却是「30s 内不稳定」，查起来完全跑偏（2026-10-02）。
                let ready =
                    !sample.is_empty() && sample.iter().all(|entry| entry.5 == 1 || entry.5 == 2);
                let unchanged = *previous.borrow() == sample;
                *previous.borrow_mut() = sample;
                stable_polls.set(if ready && unchanged {
                    stable_polls.get() + 1
                } else {
                    0
                });
                stable_polls.get() >= 5
            }),
            "平铺屏应在 30s 内稳定（各格渲染完成且不再重排）；当前格子：{:?}",
            (0..ui.get_tile_items().row_count())
                .filter_map(|index| ui.get_tile_items().row_data(index))
                .map(|item| (item.index, item.status))
                .collect::<Vec<_>>()
        );
        assert!(
            (0..ui.get_tile_items().row_count())
                .filter_map(|index| ui.get_tile_items().row_data(index))
                .all(|item| item.status == 1),
            "平铺屏有格子渲染失败（status=2）：{:?}",
            (0..ui.get_tile_items().row_count())
                .filter_map(|index| ui.get_tile_items().row_data(index))
                .map(|item| (item.index, item.status))
                .collect::<Vec<_>>()
        );
        // 平铺模式会空闲 2s 自动隐藏工具栏（overlay）：截图前固定成「显示」并等动画走完，
        // 否则基线会随看门狗抓到的时机漂移（实测差异 4%）。
        ui.invoke_ui_activity();
        ui.set_show_toolbar(true);
        // 打开漫画时的状态 toast 由计时器自动消失：截图前显式清掉，避免基线随计时器漂移。
        ui.set_toast_text("".into());
        settle(250);
        let snapshot = ui.window().take_snapshot().expect("平铺模式截图");
        assert_matches_baseline("reader-tile", &snapshot);

        // 场景 3b：双页模式遇到横向页（用户 2026-10-01）——横向页独占一屏、至少一条边填满。
        // 1200×750 的横向页在 1280×860 的页面区里按「适应页面」缩放 → 高度填满（约 1229×768）。
        let landscape_comic = temp.path().join("横向 002.cbz");
        write_cbz_with_arts(
            &landscape_comic,
            &[
                demo_cover("starfall-drift-cover.png"),
                demo_cover("starfall-drift-wide.png"),
            ],
        );
        app.open_external_path(landscape_comic.clone());
        let landscape = ui.clone_strong();
        let landscape_wait = ui.clone_strong();
        let landscape_settled = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                landscape.get_page_count() == 2
            }),
            "横向页截图用的 2 页漫画应打开"
        );
        ui.invoke_set_mode(1);
        ui.invoke_goto_page(2);
        assert!(
            wait_until(Duration::from_secs(20), move || {
                landscape_wait.get_page_index() == 2 && !landscape_wait.get_page_loading()
            }),
            "横向页应渲染完成"
        );
        ui.invoke_ui_activity();
        ui.set_show_toolbar(true);
        ui.set_toast_text("".into());
        // 先出一帧：`take_snapshot` 本身会触发一次布局，页面区的尺寸回投会再提交一次当前屏渲染。
        // 等它落定（连续几次轮询都不在加载态）后，第二帧才是稳定画面——否则基线上会挂着
        // 「正在渲染…」的小胶囊（会随调度时机漂移，实测截图前后 loading 会从 false 变 true）。
        let _ = ui.window().take_snapshot();
        let quiet_polls = Rc::new(Cell::new(0usize));
        assert!(
            wait_until(Duration::from_secs(20), move || {
                let quiet = !landscape_settled.get_page_loading()
                    && landscape_settled.get_page_display_width() > 100.0;
                quiet_polls.set(if quiet { quiet_polls.get() + 1 } else { 0 });
                quiet_polls.get() >= 5
            }),
            "横向页应结束加载态"
        );
        let snapshot = ui.window().take_snapshot().expect("横向页截图");
        assert_matches_baseline("reader-landscape", &snapshot);
        ui.invoke_set_mode(0);

        // 场景 1z：双页里两页尺寸不同（用户 2026-10-05）——短页也要尽量大、两页都撑满高度。
        // 此前是「先拼成一张再整体 contain」，700×900 那页只能跟着 800×1200 一起缩，
        // 屏幕下方留一大块空白。
        let mixed_comic = temp.path().join("星际漂流 007.cbz");
        // 3 页：封面单页（1 独立成屏），第 2–3 页组成跨页（尺寸不同）
        write_cbz_with_arts(
            &mixed_comic,
            &[
                demo_cover("starfall-drift-cover.png"),
                demo_cover("starfall-drift-page-a.png"),
                demo_cover("starfall-drift-page-b.png"),
            ],
        );
        app.open_external_path(mixed_comic);
        let mixed = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || mixed.get_page_count() == 3),
            "混排双页漫画应打开"
        );
        ui.invoke_set_mode(1);
        ui.invoke_goto_page(2);
        let mixed_settled = ui.clone_strong();
        assert!(
            wait_until(Duration::from_secs(20), move || {
                mixed_settled.get_page_display_height() > 300.0 && !mixed_settled.get_page_loading()
            }),
            "混排双页应渲染完成（显示尺寸 {}×{}）",
            ui.get_page_display_width(),
            ui.get_page_display_height()
        );
        ui.invoke_ui_activity();
        ui.set_show_toolbar(true);
        ui.set_toast_text("".into());
        // 翻页过渡（docs/06 READ-01 附）会在换屏后 ~120ms 内做交叉淡入：等它走完再截图
        settle(250);
        let _ = ui.window().take_snapshot();
        let snapshot = ui.window().take_snapshot().expect("混排双页截图");
        assert_matches_baseline("reader-double-mixed", &snapshot);
        ui.invoke_set_mode(0);

        // 场景 2x：PDF（docs/16 P0）——pdfium 按目标宽度渲染的一页（含底栏页码与进度）
        if pdfium_library.is_some() {
            app.open_external_path(PathBuf::from(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../fixtures/sample-comic.pdf"
            )));
            let pdf_ui = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(30), move || {
                    pdf_ui.get_has_comic() && !pdf_ui.get_page_loading()
                }),
                "阅读器应打开 PDF 第一页并结束加载态"
            );
            let settled = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(10), move || !settled.get_page_loading()),
                "PDF 页应稳定（inset 下发后的第二次渲染）"
            );
            settle(250);
            ui.set_toast_text("".into());
            settle(120);
            // 清一次可能又被后台回投点亮（2026-10-04 实测：截图撞上「sample-comic.pdf · 共 3 页」
            // 的打开提示，差异 0.57% 超过阈值）：截图前再清一次，且不再进事件循环。
            ui.set_toast_text("".into());
            let snapshot = ui.window().take_snapshot().expect("PDF 截图");
            assert_matches_baseline("reader-pdf", &snapshot);

            // 翻页：PDF 与普通格式走同一套会话/管线，第 2 页由 pdfium 重新按目标宽度渲染
            ui.invoke_next_page();
            let flipped = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(20), move || {
                    flipped.get_page_index() == 2 && !flipped.get_page_loading()
                }),
                "PDF 应能翻到第 2 页（当前 {}）",
                ui.get_page_index()
            );

            // 加密 PDF（docs/16 P0 T3）：先弹密码弹窗；错密码留在弹窗并提示，对密码才打开
            app.open_external_path(PathBuf::from(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../fixtures/sample-comic-locked.pdf"
            )));
            let locked_ui = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(20), move || locked_ui
                    .get_show_password_dialog()),
                "打开加密 PDF 应弹出密码弹窗"
            );
            settle(200);
            let snapshot = ui.window().take_snapshot().expect("密码弹窗截图");
            assert_matches_baseline("reader-password-dialog", &snapshot);

            ui.set_password_text(SharedString::from("wrong"));
            ui.invoke_confirm_password();
            let retry_ui = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(20), move || {
                    retry_ui.get_show_password_dialog()
                        && !retry_ui.get_password_status().is_empty()
                }),
                "错密码应留在弹窗并给出提示"
            );
            ui.set_password_text(SharedString::from("kwcomic"));
            ui.invoke_confirm_password();
            let unlocked = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(30), move || {
                    unlocked.get_has_comic() && !unlocked.get_page_loading()
                }),
                "正确密码后应打开 PDF"
            );
            settle(250);
            ui.set_toast_text("".into());
            settle(120);
            let snapshot = ui.window().take_snapshot().expect("解锁后的 PDF 截图");
            assert_matches_baseline("reader-pdf-unlocked", &snapshot);

            // PDF 的其它视图模式（同一套会话 / 管线，只是屏划分不同）：
            // 双页（1）、连续（2）、平铺（3）+ 放大镜。每换一种都等渲染稳定再截图。
            for (mode, name) in [
                (1, "reader-pdf-double"),
                (2, "reader-pdf-continuous"),
                (3, "reader-pdf-tile"),
            ] {
                ui.invoke_set_mode(mode);
                if mode == 1 {
                    // 双页模式第 1 屏是「封面单独成页」，翻一页才看得到真正的跨页（2+3）
                    ui.invoke_next_page();
                }
                let mode_ui = ui.clone_strong();
                assert!(
                    wait_until(Duration::from_secs(30), move || {
                        mode_ui.get_mode_index() == mode && !mode_ui.get_page_loading()
                    }),
                    "PDF 模式 {mode} 应渲染完成"
                );
                settle(300);
                ui.set_toast_text("".into());
                settle(120);
                let snapshot = ui.window().take_snapshot().expect("PDF 模式截图");
                assert_matches_baseline(name, &snapshot);
            }
            ui.invoke_set_mode(0);
            let back_ui = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(20), move || !back_ui.get_page_loading()),
                "回到单页应渲染完成"
            );
            settle(200);

            // 放大镜：请求当前屏 × 倍数的专属渲染（PDF 由 pdfium 按更大目标宽度重渲染）
            ui.invoke_toggle_magnifier();
            let magnifier_ui = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(20), move || magnifier_ui
                    .get_magnifier_ready()),
                "PDF 放大镜应渲染完成"
            );
            ui.window()
                .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                    // 压在页面里的红色色条上：镜片里应看到被放大的红色块（不是空白页边）
                    position: slint::LogicalPosition::new(545.0, 285.0),
                });
            settle(200);
            let snapshot = ui.window().take_snapshot().expect("PDF 放大镜截图");
            assert_matches_baseline("reader-pdf-magnifier", &snapshot);
            ui.invoke_toggle_magnifier();
            settle(120);

            // 缩略图流（READ-13）：每个缩略图也是一次按小目标宽度的渲染（PDF 走同一条管线）
            ui.invoke_toggle_thumbs();
            let thumbs_ui = ui.clone_strong();
            let ready = |ui: &ReaderWindow| {
                let thumbs = ui.get_thumbs();
                (0..thumbs.row_count())
                    .filter_map(|index| thumbs.row_data(index))
                    .filter(|thumb| thumb.image.size().width > 0)
                    .count()
            };
            // 先渲染一帧：ListView 的格子在真实渲染（take_snapshot）时才会实例化，
            // 进而发出 request-thumb —— 只 pump 事件循环是不够的（实测 ready 一直是 0）
            settle(400);
            let _ = ui.window().take_snapshot();
            assert!(
                wait_until(Duration::from_secs(30), move || ready(&thumbs_ui) >= 3),
                "PDF 缩略图应至少就绪 3 张（show-thumbs={} rows={} ready={} status={:?}）",
                ui.get_show_thumbs(),
                ui.get_thumbs().row_count(),
                ready(&ui),
                (0..ui.get_thumbs().row_count())
                    .filter_map(|index| ui.get_thumbs().row_data(index))
                    .map(|thumb| thumb.status)
                    .collect::<Vec<_>>(),
            );
            settle(200);
            let snapshot = ui.window().take_snapshot().expect("PDF 缩略图截图");
            assert_matches_baseline("reader-pdf-thumbnails", &snapshot);
            ui.invoke_toggle_thumbs();
            settle(120);

            // 目录（Outline，docs/16 P2 / READ-27）：PDF 书签树 → 面板列表 → 点击跳页
            app.open_external_path(PathBuf::from(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../fixtures/sample-comic-toc.pdf"
            )));
            let toc_ui = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(30), move || toc_ui.get_has_comic()
                    && !toc_ui.get_page_loading()),
                "应打开带目录的 PDF"
            );
            ui.invoke_ui_activity();
            ui.set_show_toolbar(true);
            ui.invoke_toggle_outline();
            let outline_ui = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(20), move || outline_ui
                    .get_outline()
                    .row_count()
                    == 5),
                "目录应有 5 条（实际 {}）",
                ui.get_outline().row_count()
            );
            let entries = ui.get_outline();
            let last = entries.row_data(4).expect("第 5 条目录项");
            assert_eq!(
                (last.title.as_str(), last.page, last.depth),
                ("第三话 归途", 3, 0)
            );
            settle(200);
            let snapshot = ui.window().take_snapshot().expect("PDF 目录面板截图");
            assert_matches_baseline("reader-pdf-outline", &snapshot);

            // 点最后一条（第三话 归途 → 第 3 页）：目录面板宽 236px、列表行高 26px；
            // 实测本窗口（1280×860）首行「第一话 启程」中心在 y=176，行距 26px，
            // 所以第 5 行中心 = 176 + 4 × 26 = 280
            let panel_x = ui.window().size().width as f32 - 236.0 + 60.0;
            let entry_y = 176.0 + 4.0 * 26.0;
            let position = slint::LogicalPosition::new(panel_x, entry_y);
            ui.window()
                .dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
            ui.window()
                .dispatch_event(slint::platform::WindowEvent::PointerPressed {
                    position,
                    button: slint::platform::PointerEventButton::Left,
                });
            ui.window()
                .dispatch_event(slint::platform::WindowEvent::PointerReleased {
                    position,
                    button: slint::platform::PointerEventButton::Left,
                });
            let jumped = ui.clone_strong();
            assert!(
                wait_until(Duration::from_secs(20), move || jumped.get_page_index()
                    == 3),
                "点目录项应跳到第 3 页（实际 {}）",
                ui.get_page_index()
            );
        } else {
            eprintln!("没有 pdfium 动态库，跳过 reader-pdf 截图");
        }
    }

    let skipped = SKIPPED_BASELINES.load(Ordering::Relaxed);
    if skipped > 0 {
        println!(
            "截图回归：{skipped} 张基线本地缺失，已跳过（`UPDATE_SCREENSHOTS=1` 生成后可完整回归）"
        );
    }
}
