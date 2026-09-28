//! `comic://` URL 解析（权威语法见 `docs/02-architecture.md` 第 5.1 节）。

/// 单边最大像素（见 `docs/02` 第 5.1 节）。
pub const MAX_DIMENSION: u32 = 8192;

/// 瓦片缩放下限 / 上限。
pub const MIN_TILE_SCALE: f32 = 0.1;
pub const MAX_TILE_SCALE: f32 = 8.0;

/// 默认 JPEG/WebP 编码质量。
pub const DEFAULT_QUALITY: u8 = 88;

/// 漫画键：`l:<libraryUuid>:<comicId>:<contentHash>` 或 `f:<contentHash>`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComicKey(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Auto,
    Webp,
    Jpeg,
    Png,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitMode {
    Contain,
    Cover,
    Width,
    Height,
}

/// 图像滤镜（亮度/对比度/伽马，范围 -100..=100）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Filters {
    pub brightness: i16,
    pub contrast: i16,
    pub gamma: i16,
}

impl Filters {
    pub const NONE: Filters = Filters {
        brightness: 0,
        contrast: 0,
        gamma: 0,
    };

    pub fn is_none(&self) -> bool {
        *self == Filters::NONE
    }

    /// 缓存键片段，例如 `b-10c0g20`。
    pub fn key(&self) -> String {
        format!("b{}c{}g{}", self.brightness, self.contrast, self.gamma)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageRequest {
    pub key: ComicKey,
    pub page: u32,
    pub size: TargetSize,
    pub fit: FitMode,
    pub quality: u8,
    pub format: OutputFormat,
    pub filters: Filters,
    pub version: u64,
    /// 旋转角度（0/90/180/270，见 READ-10）。
    pub rotation: u16,
    /// 缩放算法（设置 `image.scaling`：`nearest` / `bilinear` / `lanczos3`）。
    pub scaling: ScalingAlgorithm,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TileRequest {
    pub key: ComicKey,
    pub page: u32,
    pub x: u32,
    pub y: u32,
    pub size: TargetSize,
    pub scale: f32,
    pub filters: Filters,
    /// 旋转角度（0/90/180/270，见 READ-10）。
    pub rotation: u16,
    pub scaling: ScalingAlgorithm,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpreadRequest {
    pub key: ComicKey,
    pub left: u32,
    pub right: u32,
    pub size: TargetSize,
    pub quality: u8,
    pub filters: Filters,
    /// 旋转角度（0/90/180/270，见 READ-10）。
    pub rotation: u16,
    pub scaling: ScalingAlgorithm,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThumbRequest {
    pub key: ComicKey,
    pub size: TargetSize,
    pub version: u64,
    /// 旋转角度（0/90/180/270，见 READ-10）。
    pub rotation: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ComicUrl {
    Ping,
    Page(PageRequest),
    Tile(TileRequest),
    Spread(SpreadRequest),
    Thumb(ThumbRequest),
    /// 原始文件字节（PDF 等交给前端渲染，见 docs/04 第 10 节）。
    Raw {
        key: ComicKey,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComicUrlError {
    Unsupported(String),
    MissingParam(&'static str),
    InvalidParam {
        name: &'static str,
        value: String,
        expected: &'static str,
    },
}

impl std::fmt::Display for ComicUrlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ComicUrlError::Unsupported(what) => write!(f, "不支持的请求: {what}"),
            ComicUrlError::MissingParam(name) => write!(f, "缺少参数: {name}"),
            ComicUrlError::InvalidParam {
                name,
                value,
                expected,
            } => {
                write!(f, "参数 {name}={value} 非法，期望 {expected}")
            }
        }
    }
}

impl std::error::Error for ComicUrlError {}

impl ComicKey {
    pub fn parse(raw: &str) -> Result<Self, ComicUrlError> {
        let parts: Vec<&str> = raw.split(':').collect();
        let valid = match parts.first() {
            Some(&"l") => parts.len() == 4 && parts[1..].iter().all(|p| !p.is_empty()),
            // 独立文件：`f:<sha1>:<size>`（内容哈希本身含冒号，见 docs/03 第 2.4 节）；
            // 兼容不带大小的 `f:<hash>` 形式
            Some(&"f") => {
                (2..=3).contains(&parts.len()) && parts[1..].iter().all(|p| !p.is_empty())
            }
            _ => false,
        };
        if !valid {
            return Err(ComicUrlError::InvalidParam {
                name: "key",
                value: raw.to_string(),
                expected: "l:<libraryUuid>:<comicId>:<hash> 或 f:<hash>",
            });
        }
        Ok(Self(raw.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl ComicUrl {
    pub fn parse(raw: &str) -> Result<Self, ComicUrlError> {
        if raw.len() < 8 || !raw[..8].eq_ignore_ascii_case("comic://") {
            return Err(ComicUrlError::Unsupported(raw.to_string()));
        }
        let rest = &raw[8..];
        let (path, query) = match rest.find('?') {
            Some(index) => (&rest[..index], &rest[index + 1..]),
            None => (rest, ""),
        };

        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let params = Params::parse(query);

        let Some((&kind, args)) = segments.split_first() else {
            return Err(ComicUrlError::Unsupported(raw.to_string()));
        };

        match kind {
            "ping" => Ok(ComicUrl::Ping),
            "page" => {
                let key = ComicKey::parse(&percent_decode(require_segment(args, 0, raw)?))?;
                let page = parse_page_number(require_segment(args, 1, raw)?)?;
                Ok(ComicUrl::Page(PageRequest {
                    key,
                    page,
                    size: parse_size(&params)?,
                    fit: parse_fit(&params)?,
                    quality: parse_quality(&params)?,
                    format: parse_format(&params)?,
                    filters: parse_filters(&params)?,
                    rotation: parse_rotation(&params)?,
                    scaling: parse_scaling(&params)?,
                    version: parse_version(&params)?,
                }))
            }
            "tile" => {
                let key = ComicKey::parse(&percent_decode(require_segment(args, 0, raw)?))?;
                let page = parse_page_number(require_segment(args, 1, raw)?)?;
                Ok(ComicUrl::Tile(TileRequest {
                    key,
                    page,
                    x: parse_bounded_u32(&params, "x", 0, 1_000_000)?,
                    y: parse_bounded_u32(&params, "y", 0, 1_000_000)?,
                    size: parse_size(&params)?,
                    scale: parse_scale(&params)?,
                    filters: parse_filters(&params)?,
                    rotation: parse_rotation(&params)?,
                    scaling: parse_scaling(&params)?,
                }))
            }
            "spread" => {
                let key = ComicKey::parse(&percent_decode(require_segment(args, 0, raw)?))?;
                let left = parse_page_number(require_segment(args, 1, raw)?)?;
                let right = parse_page_number(require_segment(args, 2, raw)?)?;
                Ok(ComicUrl::Spread(SpreadRequest {
                    key,
                    left,
                    right,
                    size: parse_size(&params)?,
                    quality: parse_quality(&params)?,
                    filters: parse_filters(&params)?,
                    rotation: parse_rotation(&params)?,
                    scaling: parse_scaling(&params)?,
                }))
            }
            "thumb" => {
                let key = ComicKey::parse(&percent_decode(require_segment(args, 0, raw)?))?;
                Ok(ComicUrl::Thumb(ThumbRequest {
                    key,
                    size: parse_size(&params)?,
                    rotation: parse_rotation(&params)?,
                    version: parse_version(&params)?,
                }))
            }
            // comic://raw/<key>：返回原始文件字节（前端自渲染格式）
            "raw" => {
                let key = ComicKey::parse(&percent_decode(require_segment(args, 0, raw)?))?;
                Ok(ComicUrl::Raw { key })
            }
            other => Err(ComicUrlError::Unsupported(format!("/{other}"))),
        }
    }

    /// 稳定缓存键：由解析后的全部字段生成（同 URL 必然同键，不同 quality/尺寸则是不同键）。
    pub fn to_cache_key(&self) -> String {
        format!("{self:?}")
    }
}

/// 取路径段，缺失时报 `Unsupported`（路径结构错误）。
fn require_segment<'a>(
    args: &[&'a str],
    index: usize,
    raw: &str,
) -> Result<&'a str, ComicUrlError> {
    args.get(index)
        .copied()
        .ok_or_else(|| ComicUrlError::Unsupported(raw.to_string()))
}

/// 页码：从 1 开始。
pub fn parse_page_number(raw: &str) -> Result<u32, ComicUrlError> {
    let value = raw
        .parse::<u32>()
        .map_err(|_| ComicUrlError::InvalidParam {
            name: "page",
            value: raw.to_string(),
            expected: "从 1 开始的正整数",
        })?;
    if value == 0 {
        return Err(ComicUrlError::InvalidParam {
            name: "page",
            value: raw.to_string(),
            expected: "从 1 开始的正整数",
        });
    }
    Ok(value)
}

/// 解析尺寸参数（`w` / `h`）。
pub fn parse_size(params: &Params) -> Result<TargetSize, ComicUrlError> {
    Ok(TargetSize {
        width: parse_bounded_u32(params, "w", 1, MAX_DIMENSION)?,
        height: parse_bounded_u32(params, "h", 1, MAX_DIMENSION)?,
    })
}

/// 解析质量参数（默认 `DEFAULT_QUALITY`）。
pub fn parse_quality(params: &Params) -> Result<u8, ComicUrlError> {
    let Some(raw) = params.get("q") else {
        return Ok(DEFAULT_QUALITY);
    };
    let quality = raw.parse::<u8>().map_err(|_| ComicUrlError::InvalidParam {
        name: "q",
        value: raw.to_string(),
        expected: "1..=100 的整数",
    })?;
    if !(1..=100).contains(&quality) {
        return Err(ComicUrlError::InvalidParam {
            name: "q",
            value: raw.to_string(),
            expected: "1..=100 的整数",
        });
    }
    Ok(quality)
}

/// 解析滤镜参数 `g`（默认全 0）。
/// 解析旋转角度（默认 0；只接受 0/90/180/270）。
pub fn parse_rotation(params: &Params) -> Result<u16, ComicUrlError> {
    match params.get("r") {
        None => Ok(0),
        Some("0") => Ok(0),
        Some("90") => Ok(90),
        Some("180") => Ok(180),
        Some("270") => Ok(270),
        Some(other) => Err(ComicUrlError::InvalidParam {
            name: "r",
            value: other.to_string(),
            expected: "0 | 90 | 180 | 270",
        }),
    }
}

/// 缩放算法（设置 `image.scaling`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScalingAlgorithm {
    Nearest,
    Bilinear,
    #[default]
    Lanczos3,
}

/// 解析缩放算法参数 `algo`（默认 `lanczos3`）。
pub fn parse_scaling(params: &Params) -> Result<ScalingAlgorithm, ComicUrlError> {
    match params.get("algo") {
        None | Some("lanczos3") => Ok(ScalingAlgorithm::Lanczos3),
        Some("nearest") => Ok(ScalingAlgorithm::Nearest),
        Some("bilinear") => Ok(ScalingAlgorithm::Bilinear),
        Some(other) => Err(ComicUrlError::InvalidParam {
            name: "algo",
            value: other.to_string(),
            expected: "nearest | bilinear | lanczos3",
        }),
    }
}

pub fn parse_filters(params: &Params) -> Result<Filters, ComicUrlError> {
    let Some(raw) = params.get("g") else {
        return Ok(Filters::NONE);
    };
    parse_filters_str(raw).map_err(|_| ComicUrlError::InvalidParam {
        name: "g",
        value: raw.to_string(),
        expected: "形如 b-10c0g20，每项取值 -100..=100",
    })
}

/// 解析单独给出的 filters 字符串（如 `b-10c0g20`）；空串表示不过滤。
///
/// 与 `parse_filters` 共用同一套语法，供设置校验与 `reader_set_filters` 使用。
pub fn parse_filters_str(raw: &str) -> Result<Filters, String> {
    if raw.is_empty() {
        return Ok(Filters::NONE);
    }
    let invalid = || "形如 b-10c0g20，每项取值 -100..=100".to_string();
    let bytes = raw.as_bytes();
    let mut filters = Filters::NONE;
    let mut index = 0usize;
    let mut seen: Vec<u8> = Vec::new();
    while index < bytes.len() {
        let channel = bytes[index];
        if !matches!(channel, b'b' | b'c' | b'g') || seen.contains(&channel) {
            return Err(invalid());
        }
        seen.push(channel);
        index += 1;
        let start = index;
        if index < bytes.len() && bytes[index] == b'-' {
            index += 1;
        }
        let digits_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if digits_start == index {
            return Err(invalid());
        }
        let value = raw
            .get(start..index)
            .ok_or_else(invalid)?
            .parse::<i16>()
            .map_err(|_| invalid())?;
        if !(-100..=100).contains(&value) {
            return Err(invalid());
        }
        match channel {
            b'b' => filters.brightness = value,
            b'c' => filters.contrast = value,
            _ => filters.gamma = value,
        }
    }
    Ok(filters)
}

/// 解析适配模式（默认 `contain`）。
pub fn parse_fit(params: &Params) -> Result<FitMode, ComicUrlError> {
    match params.get("fit") {
        None => Ok(FitMode::Contain),
        Some("contain") => Ok(FitMode::Contain),
        Some("cover") => Ok(FitMode::Cover),
        Some("width") => Ok(FitMode::Width),
        Some("height") => Ok(FitMode::Height),
        Some(other) => Err(ComicUrlError::InvalidParam {
            name: "fit",
            value: other.to_string(),
            expected: "contain | cover | width | height",
        }),
    }
}

/// 解析输出格式（默认 `auto`）。
pub fn parse_format(params: &Params) -> Result<OutputFormat, ComicUrlError> {
    match params.get("fmt") {
        None | Some("auto") => Ok(OutputFormat::Auto),
        Some("webp") => Ok(OutputFormat::Webp),
        Some("jpeg") => Ok(OutputFormat::Jpeg),
        Some("png") => Ok(OutputFormat::Png),
        Some(other) => Err(ComicUrlError::InvalidParam {
            name: "fmt",
            value: other.to_string(),
            expected: "auto | webp | jpeg | png",
        }),
    }
}

/// 解析瓦片缩放比（默认 1.0）。
pub fn parse_scale(params: &Params) -> Result<f32, ComicUrlError> {
    let Some(raw) = params.get("scale") else {
        return Ok(1.0);
    };
    let scale = raw
        .parse::<f32>()
        .map_err(|_| ComicUrlError::InvalidParam {
            name: "scale",
            value: raw.to_string(),
            expected: "0.1..=8.0 的数字",
        })?;
    if !(MIN_TILE_SCALE..=MAX_TILE_SCALE).contains(&scale) || !scale.is_finite() {
        return Err(ComicUrlError::InvalidParam {
            name: "scale",
            value: raw.to_string(),
            expected: "0.1..=8.0 的数字",
        });
    }
    Ok(scale)
}

/// 解析版本号（缓存失效用，默认 0）。
pub fn parse_version(params: &Params) -> Result<u64, ComicUrlError> {
    let Some(raw) = params.get("v") else {
        return Ok(0);
    };
    raw.parse::<u64>().map_err(|_| ComicUrlError::InvalidParam {
        name: "v",
        value: raw.to_string(),
        expected: "非负整数",
    })
}

fn parse_bounded_u32(
    params: &Params,
    name: &'static str,
    min: u32,
    max: u32,
) -> Result<u32, ComicUrlError> {
    let raw = params.require(name)?;
    let value = raw
        .parse::<u32>()
        .map_err(|_| ComicUrlError::InvalidParam {
            name,
            value: raw.to_string(),
            expected: "整数",
        })?;
    if value < min || value > max {
        return Err(ComicUrlError::InvalidParam {
            name,
            value: raw.to_string(),
            expected: match (min, max) {
                (_, 8192) => "1..=8192",
                (0, _) => "非负整数",
                _ => "范围内的整数",
            },
        });
    }
    Ok(value)
}

/// 百分号解码（不处理 `+`，哈希中可能合法包含 `+`）。
pub fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = &raw[index + 1..index + 3];
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// 查询参数集合（键值均已做百分号解码）。
#[derive(Debug, Default, Clone)]
pub struct Params {
    pairs: Vec<(String, String)>,
}

impl Params {
    pub fn parse(query: &str) -> Self {
        let pairs = query
            .split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| match pair.split_once('=') {
                Some((key, value)) => (percent_decode(key), percent_decode(value)),
                None => (percent_decode(pair), String::new()),
            })
            .collect();
        Self { pairs }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.pairs
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn require(&self, name: &'static str) -> Result<&str, ComicUrlError> {
        self.get(name).ok_or(ComicUrlError::MissingParam(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ping() {
        assert_eq!(
            ComicUrl::parse("comic://ping").expect("应解析"),
            ComicUrl::Ping
        );
    }

    #[test]
    fn parses_page_request_with_all_params() {
        let url = ComicUrl::parse(
            "comic://page/l:3f2b-uuid:34:abc123/12?w=1600&h=2400&fit=cover&q=92&fmt=webp&g=b-10c0g20&v=7",
        )
        .expect("应解析");
        let ComicUrl::Page(page) = url else {
            panic!("应为 Page");
        };
        assert_eq!(page.key.as_str(), "l:3f2b-uuid:34:abc123");
        assert_eq!(page.page, 12);
        assert_eq!(
            page.size,
            TargetSize {
                width: 1600,
                height: 2400
            }
        );
        assert_eq!(page.fit, FitMode::Cover);
        assert_eq!(page.quality, 92);
        assert_eq!(page.format, OutputFormat::Webp);
        assert_eq!(
            page.filters,
            Filters {
                brightness: -10,
                contrast: 0,
                gamma: 20
            }
        );
        assert_eq!(page.version, 7);
    }

    #[test]
    fn applies_defaults_for_optional_params() {
        let url = ComicUrl::parse("comic://page/f:abc/3?w=800&h=1200").expect("应解析");
        let ComicUrl::Page(page) = url else {
            panic!("应为 Page");
        };
        assert_eq!(page.quality, DEFAULT_QUALITY);
        assert_eq!(page.format, OutputFormat::Auto);
        assert_eq!(page.fit, FitMode::Contain);
        assert!(page.filters.is_none());
        assert_eq!(page.version, 0);
    }

    #[test]
    fn page_requires_explicit_size() {
        let err = ComicUrl::parse("comic://page/f:abc/3?w=800").expect_err("缺 h 应报错");
        assert_eq!(err, ComicUrlError::MissingParam("h"));
    }

    #[test]
    fn rejects_zero_page_number() {
        let err = ComicUrl::parse("comic://page/f:abc/0?w=800&h=1200").expect_err("页码从 1 开始");
        assert!(
            matches!(err, ComicUrlError::InvalidParam { name: "page", .. }),
            "{err:?}"
        );
    }

    #[test]
    fn rejects_too_large_dimension() {
        let err =
            ComicUrl::parse("comic://page/f:abc/1?w=9000&h=1200").expect_err("超过上限应报错");
        assert!(
            matches!(err, ComicUrlError::InvalidParam { name: "w", .. }),
            "{err:?}"
        );
    }

    #[test]
    fn rejects_unknown_fit_mode() {
        let err =
            ComicUrl::parse("comic://page/f:abc/1?w=800&h=1200&fit=stretch").expect_err("非法 fit");
        assert!(
            matches!(err, ComicUrlError::InvalidParam { name: "fit", .. }),
            "{err:?}"
        );
    }

    #[test]
    fn rejects_unknown_host() {
        let err = ComicUrl::parse("comic://whatever/1").expect_err("未知 host 应报错");
        assert!(matches!(err, ComicUrlError::Unsupported(_)), "{err:?}");
    }

    #[test]
    fn rejects_wrong_scheme() {
        let err = ComicUrl::parse("file:///etc/passwd").expect_err("协议不符应报错");
        assert!(matches!(err, ComicUrlError::Unsupported(_)), "{err:?}");
    }

    #[test]
    fn parses_tile_request() {
        let url = ComicUrl::parse("comic://tile/f:abc/9?x=2048&y=1024&w=1024&h=1024&scale=2.5")
            .expect("应解析");
        let ComicUrl::Tile(tile) = url else {
            panic!("应为 Tile");
        };
        assert_eq!(tile.x, 2048);
        assert_eq!(tile.y, 1024);
        assert_eq!(tile.scale, 2.5);
        assert_eq!(
            tile.size,
            TargetSize {
                width: 1024,
                height: 1024
            }
        );
    }

    #[test]
    fn tile_scale_defaults_to_one_and_is_bounded() {
        let url = ComicUrl::parse("comic://tile/f:abc/9?x=0&y=0&w=512&h=512").expect("应解析");
        let ComicUrl::Tile(tile) = url else {
            panic!("应为 Tile");
        };
        assert_eq!(tile.scale, 1.0);

        let err = ComicUrl::parse("comic://tile/f:abc/9?x=0&y=0&w=512&h=512&scale=99")
            .expect_err("越界 scale");
        assert!(
            matches!(err, ComicUrlError::InvalidParam { name: "scale", .. }),
            "{err:?}"
        );
    }

    #[test]
    fn parses_spread_request() {
        let url = ComicUrl::parse("comic://spread/f:abc/4/5?w=3200&h=2400&q=90").expect("应解析");
        let ComicUrl::Spread(spread) = url else {
            panic!("应为 Spread");
        };
        assert_eq!(spread.left, 4);
        assert_eq!(spread.right, 5);
        assert_eq!(spread.quality, 90);
    }

    #[test]
    fn parses_thumb_request() {
        let url = ComicUrl::parse("comic://thumb/f:abc?w=320&h=480&v=3").expect("应解析");
        let ComicUrl::Thumb(thumb) = url else {
            panic!("应为 Thumb");
        };
        assert_eq!(
            thumb.size,
            TargetSize {
                width: 320,
                height: 480
            }
        );
        assert_eq!(thumb.version, 3);
    }

    #[test]
    fn decodes_percent_encoded_key() {
        let url = ComicUrl::parse("comic://thumb/f%3Aabc%20def?w=320&h=480").expect("应解析");
        let ComicUrl::Thumb(thumb) = url else {
            panic!("应为 Thumb");
        };
        assert_eq!(thumb.key.as_str(), "f:abc def");
    }

    #[test]
    fn rejects_malformed_key() {
        let err = ComicUrl::parse("comic://thumb/f:?w=320&h=480").expect_err("空哈希应报错");
        assert!(
            matches!(err, ComicUrlError::InvalidParam { name: "key", .. }),
            "{err:?}"
        );

        let err = ComicUrl::parse("comic://thumb/x:abc?w=320&h=480").expect_err("未知前缀应报错");
        assert!(
            matches!(err, ComicUrlError::InvalidParam { name: "key", .. }),
            "{err:?}"
        );
    }

    #[test]
    fn accepts_standalone_key_with_size_suffix() {
        // 独立文件 key 形如 f:<sha1>:<size>（内容哈希自带冒号）
        let url = ComicUrl::parse("comic://page/f:abc123:4096/2?w=800&h=1200").expect("应解析");
        let ComicUrl::Page(page) = url else {
            panic!("应为 Page");
        };
        assert_eq!(page.key.as_str(), "f:abc123:4096");
    }

    #[test]
    fn rejects_invalid_filter_syntax_and_range() {
        let err = ComicUrl::parse("comic://page/f:abc/1?w=800&h=1200&g=nope")
            .expect_err("非法滤镜应报错");
        assert!(
            matches!(err, ComicUrlError::InvalidParam { name: "g", .. }),
            "{err:?}"
        );

        let err = ComicUrl::parse("comic://page/f:abc/1?w=800&h=1200&g=b200")
            .expect_err("越界滤镜应报错");
        assert!(
            matches!(err, ComicUrlError::InvalidParam { name: "g", .. }),
            "{err:?}"
        );
    }

    #[test]
    fn rejects_invalid_quality_and_format() {
        let err = ComicUrl::parse("comic://page/f:abc/1?w=800&h=1200&q=0").expect_err("非法质量");
        assert!(
            matches!(err, ComicUrlError::InvalidParam { name: "q", .. }),
            "{err:?}"
        );

        let err =
            ComicUrl::parse("comic://page/f:abc/1?w=800&h=1200&fmt=bmp").expect_err("非法格式");
        assert!(
            matches!(err, ComicUrlError::InvalidParam { name: "fmt", .. }),
            "{err:?}"
        );
    }

    #[test]
    fn parses_scaling_algorithm_and_rejects_unknown() {
        // M4-12：`algo=` 决定缩放算法，默认 lanczos3
        let default = ComicUrl::parse("comic://page/f:abc/1?w=800&h=1200").expect("解析");
        let ComicUrl::Page(page) = default else {
            panic!("应为 page 请求");
        };
        assert_eq!(page.scaling, ScalingAlgorithm::Lanczos3);

        let nearest =
            ComicUrl::parse("comic://page/f:abc/1?w=800&h=1200&algo=nearest").expect("解析");
        let ComicUrl::Page(page) = nearest else {
            panic!("应为 page 请求");
        };
        assert_eq!(page.scaling, ScalingAlgorithm::Nearest);

        let tile =
            ComicUrl::parse("comic://tile/f:abc/1?x=0&y=0&w=64&h=64&algo=bilinear").expect("解析");
        let ComicUrl::Tile(tile) = tile else {
            panic!("应为 tile 请求");
        };
        assert_eq!(tile.scaling, ScalingAlgorithm::Bilinear);

        let err = ComicUrl::parse("comic://page/f:abc/1?w=800&h=1200&algo=lanczos9")
            .expect_err("未知算法应报错");
        assert!(
            matches!(err, ComicUrlError::InvalidParam { name: "algo", .. }),
            "{err:?}"
        );
    }

    #[test]
    fn params_are_percent_decoded_and_last_wins() {
        let params = Params::parse("w=800&h=1200&g=b%2D5");
        assert_eq!(params.get("w"), Some("800"));
        assert_eq!(params.get("g"), Some("b-5"));
        assert_eq!(params.get("missing"), None);

        let params = Params::parse("w=1&w=2");
        assert_eq!(params.get("w"), Some("2"));
    }
}
