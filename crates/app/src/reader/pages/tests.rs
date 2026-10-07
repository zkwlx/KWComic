//! 渲染工作池单测（`crates/app/src/reader/pages.rs` 的子模块）。

use super::*;

#[cfg(test)]
mod problem_tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{ProblemKind, placeholder_pixels, problem_kind_from_message};

    #[test]
    fn maps_messages_to_problem_kinds() {
        assert_eq!(
            problem_kind_from_message("读取第 3 页失败：archive is encrypted"),
            ProblemKind::Encrypted
        );
        assert_eq!(
            problem_kind_from_message("读取第 3 页失败：unexpected EOF（截断）"),
            ProblemKind::Truncated
        );
        assert_eq!(
            problem_kind_from_message("解码第 2 页失败：unsupported image format"),
            ProblemKind::Unsupported
        );
        assert_eq!(
            problem_kind_from_message("解码第 2 页失败：invalid JPEG data"),
            ProblemKind::Corrupt
        );
        assert_eq!(
            problem_kind_from_message("会话已切换"),
            ProblemKind::Unknown
        );
    }

    #[test]
    fn placeholder_has_requested_size_and_is_opaque() {
        let (pixels, width, height) = placeholder_pixels((300.0, 200.0), 2.0);
        assert_eq!((width, height), (600, 400));
        assert_eq!(pixels.len(), 600 * 400 * 4);
        assert!(
            pixels.chunks(4).all(|pixel| pixel[3] == 255),
            "占位页应不透明"
        );
    }
}

#[cfg(test)]
mod inflight_tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{Inflight, JobKind, PREFETCH_INFLIGHT_LIMIT, RenderKey, RenderSpec};
    use comic_imaging::{Filters, FitMode, ResizeAlgorithm, Rotation};
    use comic_reader_core::layout::ReadingDirection;

    fn key(page: u32) -> RenderKey {
        RenderKey::new(
            1,
            "sess-test",
            "f:hash:1",
            &[page],
            &RenderSpec {
                viewport: (800.0, 600.0),
                scale: 1.0,
                fit: FitMode::Contain,
                zoom: 1.0,
                original: false,
                filters: Filters::NONE,
                rotations: [Rotation::None, Rotation::None],
                direction: ReadingDirection::LeftToRight,
                algorithm: ResizeAlgorithm::Bilinear,
                low_performance: false,
                crop_borders: false,
                region: None,
            },
            false,
            0,
        )
    }

    /// 回归（2026-09-30 平铺整屏空白）：预取任务被丢掉时必须释放表项，
    /// 否则用户翻到那一页时请求会被「已经在途」挡掉，永远不会渲染。
    #[test]
    fn dropped_prefetch_releases_entry_for_later_request() {
        let inflight = Inflight::default();
        let page = key(7);
        let seq = inflight
            .admit(&page, JobKind::Prefetch)
            .expect("预取应登记");
        assert!(
            inflight.admit(&page, JobKind::Prefetch).is_none(),
            "同一份预取不重复提交"
        );
        // worker 发现它过期 → 丢弃并释放
        inflight.finish(&page, seq);
        assert!(
            inflight.admit(&page, JobKind::Current).is_some(),
            "释放后这一页必须还能作为当前屏重新提交"
        );
    }

    /// 在途的预取被升级成当前屏时：补交一份当前屏任务，旧任务收尾不会误删新表项。
    #[test]
    fn current_request_upgrades_prefetch() {
        let inflight = Inflight::default();
        let page = key(3);
        let prefetch_seq = inflight.admit(&page, JobKind::Prefetch).expect("预取");
        let current_seq = inflight
            .admit(&page, JobKind::Current)
            .expect("当前屏应补交");
        assert_ne!(prefetch_seq, current_seq);
        inflight.finish(&page, prefetch_seq);
        assert!(
            inflight.admit(&page, JobKind::Current).is_none(),
            "补交的当前屏任务还在途，应继续去重"
        );
        inflight.finish(&page, current_seq);
        assert!(
            inflight.admit(&page, JobKind::Current).is_some(),
            "释放后可再提交"
        );
    }

    /// 过期判定只看预取任务：当前屏任务永远不按序号丢弃。
    #[test]
    fn only_prefetch_jobs_expire() {
        let inflight = Inflight::default();
        let first = inflight.admit(&key(1), JobKind::Current).expect("当前屏");
        let second = inflight
            .admit(&key(2), JobKind::Current)
            .expect("第二个当前屏");
        assert!(inflight.is_stale(true, first), "更早的预取已过期");
        assert!(!inflight.is_stale(true, second));
        assert!(!inflight.is_stale(false, first), "当前屏任务不过期");
    }

    /// 预取在途有上限：超出的预取直接不排队，当前屏永远不受影响（2026-10-02）。
    #[test]
    fn prefetch_inflight_is_bounded() {
        let inflight = Inflight::default();
        let mut admitted = Vec::new();
        for page in 0..(PREFETCH_INFLIGHT_LIMIT as u32 + 10) {
            if let Some(seq) = inflight.admit(&key(page), JobKind::Prefetch) {
                admitted.push((page, seq));
            }
        }
        assert_eq!(
            admitted.len(),
            PREFETCH_INFLIGHT_LIMIT,
            "在途预取应被限制在上限内"
        );
        assert!(
            inflight.admit(&key(9_999), JobKind::Current).is_some(),
            "当前屏任务不受预取上限影响"
        );
        // 释放一个预取后，又有名额可以排新的预取
        let (page, seq) = admitted[0];
        inflight.finish(&key(page), seq);
        assert!(
            inflight.admit(&key(9_998), JobKind::Prefetch).is_some(),
            "释放名额后应能继续预取"
        );
        // 清空（换漫画）把计数一起归零
        inflight.clear();
        assert!(
            inflight.admit(&key(9_997), JobKind::Prefetch).is_some(),
            "clear 后计数归零"
        );
    }
}

/// 区域交付（`docs/17` #5 第一步）：先裁后缩的像素正确性与交付尺寸。
#[cfg(test)]
mod region_tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use comic_reader_core::{ReaderStateStore, SessionManager};
    use std::io::Write;
    use std::path::Path;

    /// 渐变页尺寸（宽 × 高）。
    const PAGE: (u32, u32) = (400, 600);

    /// 造两页 400×600 渐变 PNG（无损编码，像素可比对）并打开会话。
    fn open_fixture(dir: &Path) -> (Arc<Mutex<ReaderSession>>, String) {
        let path = dir.join("region.cbz");
        let file = std::fs::File::create(&path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        for index in 1..=2u32 {
            writer
                .start_file(
                    format!("{index:03}.png"),
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
            let mut page = RgbaImage::new(PAGE.0, PAGE.1);
            for (x, y, pixel) in page.enumerate_pixels_mut() {
                *pixel = image::Rgba([(x % 256) as u8, (y % 256) as u8, index as u8 * 32, 255]);
            }
            let mut png = Vec::new();
            page.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            writer.write_all(&png).unwrap();
        }
        writer.finish().unwrap();

        let store = Arc::new(ReaderStateStore::in_memory().unwrap());
        let manager = SessionManager::new(store);
        let opened = manager.open(&path, None).unwrap();
        let session = manager.session(&opened.session_id).unwrap();
        (session, opened.session_id)
    }

    fn spec(region: Option<NormalizedRegion>) -> RenderSpec {
        RenderSpec {
            viewport: (PAGE.0 as f32, PAGE.1 as f32),
            scale: 1.0,
            fit: FitMode::Contain,
            zoom: 1.0,
            original: false,
            filters: Filters::NONE,
            rotations: [Rotation::None, Rotation::None],
            direction: ReadingDirection::LeftToRight,
            algorithm: ResizeAlgorithm::Nearest,
            low_performance: false,
            crop_borders: false,
            region,
        }
    }

    fn render_page(
        session: &Arc<Mutex<ReaderSession>>,
        session_id: &str,
        spec: RenderSpec,
    ) -> (RgbaImage, (f32, f32)) {
        render_pages(session, session_id, spec, &[1])
    }

    fn render_pages(
        session: &Arc<Mutex<ReaderSession>>,
        session_id: &str,
        spec: RenderSpec,
        pages: &[u32],
    ) -> (RgbaImage, (f32, f32)) {
        let decode_cache: SharedDecodeCache = Arc::new(Mutex::new(LruCache::new(DECODE_CACHE)));
        let job = Job {
            key: RenderKey::new(1, session_id, "f:test:1", pages, &spec, false, 0),
            session: Arc::clone(session),
            pages: pages.to_vec(),
            spec,
            continuous: false,
            prefetch: false,
            request_id: 0,
        };
        render(&job, &decode_cache, None)
            .unwrap_or_else(|failure| panic!("渲染失败：{}", failure.message()))
    }

    fn render_continuous_page(
        session: &Arc<Mutex<ReaderSession>>,
        session_id: &str,
        spec: RenderSpec,
    ) -> (RgbaImage, (f32, f32)) {
        let decode_cache: SharedDecodeCache = Arc::new(Mutex::new(LruCache::new(DECODE_CACHE)));
        let job = Job {
            key: RenderKey::new(1, session_id, "f:test:1", &[1], &spec, true, 0),
            session: Arc::clone(session),
            pages: vec![1],
            spec,
            continuous: true,
            prefetch: false,
            request_id: 0,
        };
        render(&job, &decode_cache, None)
            .unwrap_or_else(|failure| panic!("渲染失败：{}", failure.message()))
    }

    /// 区域完全在页内：交付的就是整图交付的对应窗口（1:1 缩放，逐像素一致）。
    #[test]
    fn region_matches_the_same_window_of_the_full_render() {
        let dir = tempfile::tempdir().unwrap();
        let (session, id) = open_fixture(dir.path());
        let (full, full_display) = render_page(&session, &id, spec(None));
        assert_eq!((full.width(), full.height()), PAGE);
        assert_eq!(full_display, (PAGE.0 as f32, PAGE.1 as f32));

        let region = NormalizedRegion {
            x: 0.25,
            y: 0.25,
            width: 0.5,
            height: 0.5,
        };
        let (cropped, display) = render_page(&session, &id, spec(Some(region)));
        assert_eq!((cropped.width(), cropped.height()), (200, 300));
        assert_eq!(display, (200.0, 300.0));
        for y in 0..300 {
            for x in 0..200 {
                assert_eq!(
                    cropped.get_pixel(x, y),
                    full.get_pixel(100 + x, 150 + y),
                    "区域像素应与整图交付的对应窗口一致（{x},{y}）"
                );
            }
        }
    }

    /// 区域越界：交付尺寸不变，越界部分透明、页内像素落在正确位置。
    #[test]
    fn out_of_page_region_delivers_transparent_padding() {
        let dir = tempfile::tempdir().unwrap();
        let (session, id) = open_fixture(dir.path());
        let (full, _) = render_page(&session, &id, spec(None));

        // 以页面左上角为中心取整页大小的一块：左上半在页面外
        let region = NormalizedRegion {
            x: -0.5,
            y: -0.5,
            width: 1.0,
            height: 1.0,
        };
        let (image, display) = render_page(&session, &id, spec(Some(region)));
        assert_eq!((image.width(), image.height()), PAGE);
        assert_eq!(display, (PAGE.0 as f32, PAGE.1 as f32));
        assert_eq!(image.get_pixel(0, 0).0[3], 0, "页面外应透明");
        assert_eq!(image.get_pixel(199, 299).0[3], 0, "页面外应透明");
        assert_eq!(
            image.get_pixel(200, 300),
            full.get_pixel(0, 0),
            "页内起点应落在越界偏移处"
        );
        assert_eq!(image.get_pixel(399, 599), full.get_pixel(199, 299));
    }

    /// 放大镜口径（`docs/17` #5 第一步的验收）：页面在屏上 800×1200 逻辑像素、镜片 220×160、
    /// 放大 2×、设备像素比 2 时，整页交付先撞像素预算 4096 → 2731×4096 ≈ 11.2M 像素；
    /// 切片只交付「镜片 × 设备像素比」= 440×320 = 140.8k 像素（约 1/79），且不受整页预算影响
    /// ——高倍放大不再被整页降采样拖糊。
    #[test]
    fn magnifier_region_delivers_lens_times_scale_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let (session, id) = open_fixture(dir.path());
        // 渲染参数 = 放大镜的请求口径：viewport 是页面显示尺寸，zoom 是镜片倍数
        let mut magnifier = spec(None);
        magnifier.viewport = (800.0, 1200.0);
        magnifier.scale = 2.0;
        magnifier.zoom = 2.0;
        let (full, _) = render_page(&session, &id, magnifier);
        assert_eq!(
            (full.width(), full.height()),
            (2731, 4096),
            "整页路径撞 4096 单边预算"
        );

        // 镜片中心落在页面中心：区域 = 镜片 ÷ 倍数 = 110×80（页面显示坐标 800×1200 的正中）
        let region = NormalizedRegion {
            x: (400.0 - 55.0) / 800.0,
            y: (600.0 - 40.0) / 1200.0,
            width: 110.0 / 800.0,
            height: 80.0 / 1200.0,
        };
        let magnifier_region = RenderSpec {
            region: Some(region),
            ..magnifier
        };
        let (slice, display) = render_page(&session, &id, magnifier_region);
        assert_eq!(
            (slice.width(), slice.height()),
            (440, 320),
            "镜片 × 设备像素比"
        );
        assert_eq!(display, (220.0, 160.0), "逻辑显示尺寸 = 镜片尺寸");
        let delivered = u64::from(slice.width()) * u64::from(slice.height());
        let full_delivered = u64::from(full.width()) * u64::from(full.height());
        assert!(
            full_delivered / delivered >= 75,
            "整页交付 {full_delivered} 应至少是切片交付 {delivered} 的 75 倍"
        );
    }

    /// 双页最大化 + 区域（`docs/17` #5 第二步）：只合成区域那一块，交付仍是「镜片 × 设备像素比」
    /// 量级，内容与「整张放大合成再裁」对得上。
    #[test]
    fn spread_region_delivers_lens_size_and_matches_the_full_spread() {
        let dir = tempfile::tempdir().unwrap();
        let (session, id) = open_fixture(dir.path());
        // 1) 主视图口径的合成（视图框 = 窗口、倍数 1、dpr 2）：拿到双页在屏上的显示尺寸
        let mut main_view = spec(None);
        main_view.viewport = (900.0, 700.0);
        main_view.scale = 2.0;
        let (_, spread_display) = render_pages(&session, &id, main_view, &[1, 2]);
        assert!(spread_display.0 > 100.0 && spread_display.1 > 100.0);

        // 2) 放大镜口径：视图框 = 双页显示尺寸、倍数 2 → 整张放大合成（对照）
        let mut magnifier = spec(None);
        magnifier.viewport = spread_display;
        magnifier.scale = 2.0;
        magnifier.zoom = 2.0;
        let (full, _) = render_pages(&session, &id, magnifier, &[1, 2]);

        // 3) 区域 = 镜片 ÷ 倍数（220×160 的镜片、2 倍），居中于双页显示区
        let (lens, zoom) = ((220.0, 160.0), 2.0);
        let region = NormalizedRegion {
            x: (spread_display.0 / 2.0 - lens.0 / zoom / 2.0) / spread_display.0,
            y: (spread_display.1 / 2.0 - lens.1 / zoom / 2.0) / spread_display.1,
            width: lens.0 / zoom / spread_display.0,
            height: lens.1 / zoom / spread_display.1,
        };
        let magnifier_region = RenderSpec {
            region: Some(region),
            ..magnifier
        };
        let (slice, display) = render_pages(&session, &id, magnifier_region, &[1, 2]);
        // 双页合成的固定物理间隙（8×dpr）在两个目标尺寸里占比略不同：留 3% 容差
        assert!(
            (slice.width() as f32 / (lens.0 * 2.0) - 1.0).abs() < 0.03,
            "切片宽 {} 应≈镜片×dpr {}",
            slice.width(),
            lens.0 * 2.0
        );
        assert_eq!(slice.height(), 320, "切片高 = 镜片 × dpr");
        assert!(
            (display.0 - lens.0).abs() / lens.0 < 0.03 && (display.1 - lens.1).abs() < 1.0,
            "逻辑显示尺寸应≈镜片：{display:?}"
        );
        // 内容：切片中心 ≈ 整张放大合成里同一位置的像素（渐变页，允许重采样差）
        let center = (
            (region.x + region.width / 2.0) * full.width() as f32,
            (region.y + region.height / 2.0) * full.height() as f32,
        );
        let expected = full.get_pixel(center.0.round() as u32, center.1.round() as u32);
        let actual = slice.get_pixel(slice.width() / 2, slice.height() / 2);
        let close = expected
            .0
            .iter()
            .zip(actual.0.iter())
            .all(|(a, b)| (*a as i16 - *b as i16).abs() <= 32);
        assert!(
            close,
            "切片中心 {:?} 应与整张放大合成 {:?} 接近",
            actual.0, expected.0
        );
    }

    /// 连续 / 条漫长页的横带（`docs/17` #5 第二步）：整页交付会被连续预算（单边 2048）裁掉，
    /// 单条横带按「区域比例 × 整图目标」交付，仍是满密度的一屏像素。
    #[test]
    fn continuous_band_keeps_full_density_on_a_long_page() {
        let dir = tempfile::tempdir().unwrap();
        // 单独的 400×6000 长条页（渐变：蓝通道随 y 增大）
        let path = dir.path().join("long.cbz");
        let file = std::fs::File::create(&path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("001.png", zip::write::SimpleFileOptions::default())
            .unwrap();
        let mut page = RgbaImage::new(400, 6000);
        for (x, y, pixel) in page.enumerate_pixels_mut() {
            *pixel = image::Rgba([40, (x % 256) as u8, (y % 256) as u8, 255]);
        }
        let mut png = Vec::new();
        page.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        writer.write_all(&png).unwrap();
        writer.finish().unwrap();
        let store = Arc::new(ReaderStateStore::in_memory().unwrap());
        let manager = SessionManager::new(store);
        let opened = manager.open(&path, None).unwrap();
        let session = manager.session(&opened.session_id).unwrap();

        // 连续口径：视口 800 宽、按宽度适配 → 整页显示 800×12000（比例 15）
        let mut line = spec(None);
        line.viewport = (800.0, 800.0);
        line.fit = FitMode::Width;
        let (full, _) = render_continuous_page(&session, &opened.session_id, line);
        assert!(
            full.height() == 2048 && full.width() < 200,
            "整页会被连续预算裁到 2048 高：{}×{}",
            full.width(),
            full.height()
        );

        // 横带：页面顶部 1024 / 12000 这一段 → 交付 800×1024（满密度，不被整页预算拖累）
        let display_height = 800.0 * 15.0;
        let band_region = NormalizedRegion {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1024.0 / display_height,
        };
        let band_spec = RenderSpec {
            region: Some(band_region),
            ..line
        };
        let (band, display) = render_continuous_page(&session, &opened.session_id, band_spec);
        assert_eq!((band.width(), band.height()), (800, 1024));
        assert_eq!(display, (800.0, 1024.0));
        let top_blue = band.get_pixel(400, 8)[2];
        let bottom_blue = band.get_pixel(400, 1016)[2];
        assert!(
            bottom_blue > top_blue,
            "横带内容应来自页面顶部这一段（蓝通道 {top_blue} → {bottom_blue}）"
        );
    }
}

/// 自动裁白边（`docs/06` READ-32）：切开时按内容框交付，关着时原样。
#[cfg(test)]
mod crop_tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use comic_reader_core::{ReaderStateStore, SessionManager};
    use std::io::Write;
    use std::path::Path;

    /// 400×600 的页：四周 40px 纯白留白 + 中间渐变内容（到内容边界为止）。
    fn open_bordered_fixture(dir: &Path) -> (Arc<Mutex<ReaderSession>>, String) {
        let path = dir.join("border.cbz");
        let file = std::fs::File::create(&path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("001.png", zip::write::SimpleFileOptions::default())
            .unwrap();
        let mut page = RgbaImage::from_pixel(400, 600, image::Rgba([255, 255, 255, 255]));
        for y in 40..560 {
            for x in 40..360 {
                page.put_pixel(
                    x,
                    y,
                    image::Rgba([(x % 251) as u8, (y % 241) as u8, 32, 255]),
                );
            }
        }
        let mut png = Vec::new();
        page.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        writer.write_all(&png).unwrap();
        writer.finish().unwrap();

        let store = Arc::new(ReaderStateStore::in_memory().unwrap());
        let manager = SessionManager::new(store);
        let opened = manager.open(&path, None).unwrap();
        let session = manager.session(&opened.session_id).unwrap();
        (session, opened.session_id)
    }

    fn spec(crop_borders: bool) -> RenderSpec {
        RenderSpec {
            viewport: (400.0, 600.0),
            scale: 1.0,
            fit: FitMode::Contain,
            zoom: 1.0,
            // 用「原始尺寸」让显示尺寸直接等于交付图尺寸，断言最直观
            original: true,
            filters: Filters::NONE,
            rotations: [Rotation::None, Rotation::None],
            direction: ReadingDirection::LeftToRight,
            algorithm: ResizeAlgorithm::Nearest,
            low_performance: false,
            crop_borders,
            region: None,
        }
    }

    fn render_once(
        session: &Arc<Mutex<ReaderSession>>,
        session_id: &str,
        crop_borders: bool,
    ) -> (RgbaImage, (f32, f32)) {
        let decode_cache: SharedDecodeCache = Arc::new(Mutex::new(LruCache::new(DECODE_CACHE)));
        let spec = spec(crop_borders);
        let job = Job {
            key: RenderKey::new(1, session_id, "f:test:border", &[1], &spec, false, 0),
            session: Arc::clone(session),
            pages: vec![1],
            spec,
            continuous: false,
            prefetch: false,
            request_id: 0,
        };
        render(&job, &decode_cache, None)
            .unwrap_or_else(|failure| panic!("渲染失败：{}", failure.message()))
    }

    #[test]
    fn crop_borders_delivers_the_content_box() {
        let dir = tempfile::tempdir().unwrap();
        let (session, id) = open_bordered_fixture(dir.path());

        // 关着：整页 400×600
        let (full, display) = render_once(&session, &id, false);
        assert_eq!((full.width(), full.height()), (400, 600));
        assert_eq!(display, (400.0, 600.0));
        assert_eq!(full.get_pixel(0, 0).0, [255, 255, 255, 255], "留白是白的");

        // 开着：按内容框 320×520 交付（40px 留白被裁掉）
        let (cropped, display) = render_once(&session, &id, true);
        assert_eq!(
            (cropped.width(), cropped.height()),
            (320, 520),
            "裁剪后应剩内容框"
        );
        assert_eq!(display, (320.0, 520.0));
        assert_eq!(
            cropped.get_pixel(0, 0),
            full.get_pixel(40, 40),
            "裁剪图左上角应等于整图的 (40,40)"
        );
    }

    /// 裁与不裁必须是两份不同的缓存键（否则第二次渲染会拿到旧交付）。
    #[test]
    fn crop_flag_enters_the_cache_key() {
        let key_plain = RenderKey::new(1, "sess", "f:hash:1", &[1], &spec(false), false, 0);
        let key_crop = RenderKey::new(1, "sess", "f:hash:1", &[1], &spec(true), false, 0);
        assert_ne!(key_plain.cache_digest(), key_crop.cache_digest());
    }
}
