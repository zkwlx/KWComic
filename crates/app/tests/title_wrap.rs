//! 卡片标题换行回归（用户 2026-10-30）：日文 / 无空格长标题**不再显示省略号**。
//!
//! 根因：`wrap: word-wrap` 把无空格的 CJK 标题当成一个长「词」；第二个词放不下时直接
//! 触发 `max-lines` 省略，第二行留下大片空白、省略号落在行中间。改用 `char-wrap` 后
//! 逐字换行；用户进一步要求标题上不要出现「点点点」，因此改为 `overflow: clip` 静默裁切，
//! 完整文件名由标题的 Tooltip 在悬停时给出。这里用用户截图里的真实文件名为夹具，
//! 截图基线 `library-title-wrap`（画面里不应出现「…」）。
//!
//! 为什么单独一个测试文件：Slint 测试后端每个进程只能初始化一次（装全局 platform）。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use comic_library_core::{LibraryStore, ScanOptions, scan_library};
use comic_suite_desktop::settings::{AppScope, Settings};
use comic_suite_desktop::{AppWindow, library::app::App};
use slint::{ComponentHandle, PhysicalSize, SharedPixelBuffer, SharedString};

const BASELINE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/screenshots");
const MAX_DIFF_RATIO: f64 = 0.005;
const CHANNEL_DELTA: i16 = 6;

fn wait_until_ui(
    ui: &AppWindow,
    timeout: Duration,
    condition: impl Fn(&AppWindow) -> bool + 'static,
) -> bool {
    let ui = ui.clone_strong();
    let satisfied = Rc::new(Cell::new(false));
    let timer = slint::Timer::default();
    let deadline = Instant::now() + timeout;
    {
        let satisfied = Rc::clone(&satisfied);
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(20),
            move || {
                let ok = condition(&ui);
                if ok || Instant::now() >= deadline {
                    satisfied.set(ok);
                    let _ = slint::quit_event_loop();
                }
            },
        );
    }
    while !satisfied.get() && Instant::now() < deadline {
        slint::run_event_loop().expect("事件循环");
    }
    timer.stop();
    satisfied.get()
}

/// 写一个只有一页的 CBZ；文件名就是卡片标题。
fn write_cbz(path: &Path, red: u8) {
    let file = std::fs::File::create(path).expect("创建 CBZ");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("001.png", options).expect("写条目");
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(200, 300, image::Rgba([red, 90, 40, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("编码 PNG");
    writer.write_all(&png).expect("写图片");
    writer.finish().expect("收尾");
}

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
    let Ok(baseline) = image::open(&baseline_path) else {
        println!(
            "跳过截图 {name}：本地没有基线 {}（UPDATE_SCREENSHOTS=1 生成）",
            baseline_path.display()
        );
        return;
    };
    let baseline = baseline.to_rgba8();
    assert_eq!(
        (baseline.width(), baseline.height()),
        (actual.width(), actual.height()),
        "窗口尺寸变了（{name}）"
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
    assert!(
        ratio <= MAX_DIFF_RATIO,
        "截图 {name} 与基线差异 {:.3}%（阈值 {:.3}%）：实际图在 target/screenshot-diff/{name}.png",
        ratio * 100.0,
        MAX_DIFF_RATIO * 100.0
    );
}

#[test]
fn long_titles_clip_without_ellipsis() {
    // 真实光栅化（Skia）+ 真实时间：快照要走到产品同一条渲染路径。
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: false,
            threading: true,
            renderer_name: Some("skia".into()),
        },
    )))
    .expect("设置测试后端");

    // 用户 2026-10-30 截图里的真实文件名（无空格 CJK / `+` 连接段是问题触发点）。
    const TITLES: [&str; 7] = [
        "[琥珀亭 (堺はまち)] パパ活したら生はめされた若妻-JK変装編+パート編+堕落編 +ハメ撮り編+完結編【AI翻译】",
        "[Whisp (じゅわっと)] 浮気願望欲求不満若妻Sに浮気種付けピストンでメス堕ち [中国翻訳]",
        "[バイオチャンプル (有機リンゴ)] 母娘NTRフーゾク1-3【AI翻译】",
        "[diletta (山雲)] 逆転スイッチ 寝取られ男の僕が、寝取り男に!？（AI翻译）",
        "[史鬼匠人] 桜宮姉妹のネトラレ記録 [中国翻訳] [無修正] [DL版]",
        "[ろいやるびっち (haruhisky)] アオハルトラレ [天魔的黑兔个人汉化] [無修正] [DL版]",
        "[白ネギ屋 (miya9)] ボクの彼女はカフェ店員3〜孕ませられて〜 [中国翻訳] [DL版]",
    ];

    let temp = tempfile::tempdir().expect("tempdir");
    let data_root = temp.path().join("data");
    let library_root = temp.path().join("lib");
    std::fs::create_dir_all(&library_root).expect("建库目录");
    for (index, title) in TITLES.iter().enumerate() {
        write_cbz(
            &library_root.join(format!("{title}.cbz")),
            (index as u8) * 30,
        );
    }
    {
        let store = LibraryStore::create(&library_root, "标题换行回归库").expect("建库");
        let summary = scan_library(&store, ScanOptions::default()).expect("首扫");
        assert_eq!(summary.added, 7, "首扫应入库 7 部");
    }

    let settings = Settings::load(AppScope::Library, &data_root);
    let ui = AppWindow::new().expect("创建窗口组件");
    let _app = App::new(&ui, settings, data_root.clone());
    // 关掉信息面板，让 7 张卡片落在同一行（与用户截图同一观察口径）。
    ui.set_show_inspector(false);
    ui.window().set_size(PhysicalSize::new(1600, 620));
    ui.invoke_switch_library(SharedString::from(
        library_root.to_string_lossy().to_string(),
    ));
    assert!(
        wait_until_ui(&ui, Duration::from_secs(15), |ui| ui.get_total_count() == 7),
        "打开库后网格应有 7 部，实际 {}",
        ui.get_total_count()
    );
    // 等封面解码与排版完成（标题换行与省略号在布局阶段落地）。
    wait_until_ui(&ui, Duration::from_millis(1200), |_| false);
    let snapshot = ui.window().take_snapshot().expect("标题截图");
    assert_matches_baseline("library-title-wrap", &snapshot);
}
