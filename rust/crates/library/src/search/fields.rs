//! 搜索字段白名单（闭集，见 `docs/05` LIB-10 的字段表）。
//!
//! 数据来源：`docs/03` 的 `comic_info` / `comic` / `folder` / `label` / `reading_list` 列。
//! 消费方：`search::parser`（字段解析）、`search::sql`（列映射）与语法帮助对话框（`library_search_fields`）。
//!
//! 尚未接入的字段保留在白名单里并标 `supported = false`：查询它们会得到明确错误（而不是静默空结果），
//! 帮助对话框也会标出“计划 M5”。

/// 字段类型：决定比较语义（文本包含/相等、数值比较、布尔、距今天数、枚举）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Number,
    Bool,
    /// 距今天数（`added<7` = 最近 7 天）。
    Days,
    Enum,
}

impl FieldKind {
    /// 给前端展示的类型名。
    pub fn as_str(self) -> &'static str {
        match self {
            FieldKind::Text => "text",
            FieldKind::Number => "number",
            FieldKind::Bool => "bool",
            FieldKind::Days => "days",
            FieldKind::Enum => "enum",
        }
    }
}

/// 单个可搜索字段的规格。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldSpec {
    /// 规范名（小写；查询时大小写不敏感）。
    pub name: &'static str,
    /// 展示名（保留 camelCase，便于帮助文档与用户输入一致）。
    pub display: &'static str,
    pub kind: FieldKind,
    pub category: &'static str,
    /// 当前 schema 是否已接入；未接入时查询会明确报错。
    pub supported: bool,
    pub example: &'static str,
}

/// 字段白名单（`docs/05` LIB-10 字段表的闭集 + `label` / `list` 特殊字段）。
pub const FIELDS: [FieldSpec; 49] = [
    // 常规
    spec(
        "title",
        "title",
        FieldKind::Text,
        "常规",
        true,
        "title:\"Starfall\"",
    ),
    spec(
        "series",
        "series",
        FieldKind::Text,
        "常规",
        true,
        "series:Starfall",
    ),
    spec(
        "number",
        "number",
        FieldKind::Text,
        "常规",
        true,
        "number:=7",
    ),
    spec(
        "volume",
        "volume",
        FieldKind::Text,
        "常规",
        true,
        "volume:=2",
    ),
    spec("type", "type", FieldKind::Enum, "常规", false, "type:manga"),
    spec(
        "rating",
        "rating",
        FieldKind::Number,
        "常规",
        true,
        "rating>=4",
    ),
    spec("tags", "tags", FieldKind::Text, "常规", false, "tags:space"),
    // 创作
    spec(
        "writer",
        "writer",
        FieldKind::Text,
        "创作",
        true,
        "writer:Smith",
    ),
    spec(
        "penciller",
        "penciller",
        FieldKind::Text,
        "创作",
        false,
        "penciller:Smith",
    ),
    spec(
        "inker",
        "inker",
        FieldKind::Text,
        "创作",
        false,
        "inker:Smith",
    ),
    spec(
        "colorist",
        "colorist",
        FieldKind::Text,
        "创作",
        false,
        "colorist:Smith",
    ),
    spec(
        "letterer",
        "letterer",
        FieldKind::Text,
        "创作",
        false,
        "letterer:Smith",
    ),
    spec(
        "coverartist",
        "coverartist",
        FieldKind::Text,
        "创作",
        false,
        "coverartist:Smith",
    ),
    spec(
        "editor",
        "editor",
        FieldKind::Text,
        "创作",
        false,
        "editor:Smith",
    ),
    // 剧情
    spec(
        "storyarc",
        "storyarc",
        FieldKind::Text,
        "剧情",
        false,
        "storyarc:\"Dark Tide\"",
    ),
    spec(
        "arcnumber",
        "arcnumber",
        FieldKind::Number,
        "剧情",
        false,
        "arcnumber:=3",
    ),
    spec(
        "arccount",
        "arccount",
        FieldKind::Number,
        "剧情",
        false,
        "arccount:12",
    ),
    spec(
        "characters",
        "characters",
        FieldKind::Text,
        "剧情",
        false,
        "characters:Solara",
    ),
    spec(
        "teams",
        "teams",
        FieldKind::Text,
        "剧情",
        false,
        "teams:\"Storm Watch\"",
    ),
    spec(
        "locations",
        "locations",
        FieldKind::Text,
        "剧情",
        false,
        "locations:Mars",
    ),
    spec(
        "maincharacter",
        "maincharacter",
        FieldKind::Text,
        "剧情",
        false,
        "maincharacter:Solara",
    ),
    spec(
        "synopsis",
        "synopsis",
        FieldKind::Text,
        "剧情",
        true,
        "synopsis:向导",
    ),
    // 出版
    spec(
        "publisher",
        "publisher",
        FieldKind::Text,
        "出版",
        true,
        "publisher:Image",
    ),
    spec(
        "imprint",
        "imprint",
        FieldKind::Text,
        "出版",
        false,
        "imprint:Wildstorm",
    ),
    spec(
        "format",
        "format",
        FieldKind::Text,
        "出版",
        false,
        "format:annual",
    ),
    spec(
        "agerating",
        "agerating",
        FieldKind::Text,
        "出版",
        false,
        "agerating:Teen",
    ),
    spec(
        "genre",
        "genre",
        FieldKind::Text,
        "出版",
        true,
        "genre:科幻",
    ),
    spec(
        "languageiso",
        "languageiso",
        FieldKind::Text,
        "出版",
        false,
        "languageiso:zh",
    ),
    spec("date", "date", FieldKind::Days, "出版", false, "date<365"),
    spec(
        "seriesgroup",
        "seriesgroup",
        FieldKind::Text,
        "出版",
        false,
        "seriesgroup:星落",
    ),
    spec(
        "alternateseries",
        "alternateseries",
        FieldKind::Text,
        "出版",
        false,
        "alternateseries:Starfall",
    ),
    spec(
        "alternatenumber",
        "alternatenumber",
        FieldKind::Text,
        "出版",
        false,
        "alternatenumber:=1",
    ),
    spec(
        "alternatecount",
        "alternatecount",
        FieldKind::Number,
        "出版",
        false,
        "alternatecount:12",
    ),
    spec(
        "count",
        "count",
        FieldKind::Number,
        "出版",
        false,
        "count:12",
    ),
    // 阅读与文件
    spec(
        "read",
        "read",
        FieldKind::Bool,
        "阅读与文件",
        true,
        "read:false",
    ),
    spec(
        "hasbeenopened",
        "hasBeenOpened",
        FieldKind::Bool,
        "阅读与文件",
        true,
        "hasBeenOpened:true",
    ),
    spec(
        "edited",
        "edited",
        FieldKind::Bool,
        "阅读与文件",
        false,
        "edited:true",
    ),
    spec(
        "color",
        "color",
        FieldKind::Bool,
        "阅读与文件",
        false,
        "color:true",
    ),
    spec(
        "numpages",
        "numpages",
        FieldKind::Number,
        "阅读与文件",
        true,
        "numpages>200",
    ),
    spec(
        "filename",
        "filename",
        FieldKind::Text,
        "阅读与文件",
        true,
        "filename:vol01",
    ),
    spec(
        "folder",
        "folder",
        FieldKind::Text,
        "阅读与文件",
        true,
        "folder:连载",
    ),
    spec(
        "added",
        "added",
        FieldKind::Days,
        "阅读与文件",
        true,
        "added<7",
    ),
    spec(
        "lasttimeopened",
        "lastTimeOpened",
        FieldKind::Days,
        "阅读与文件",
        true,
        "lastTimeOpened<30",
    ),
    // 目录
    spec(
        "completed",
        "completed",
        FieldKind::Bool,
        "目录",
        false,
        "completed:false",
    ),
    spec(
        "finished",
        "finished",
        FieldKind::Bool,
        "目录",
        false,
        "finished:false",
    ),
    spec(
        "foldertype",
        "foldertype",
        FieldKind::Enum,
        "目录",
        false,
        "foldertype:comic",
    ),
    spec(
        "updated",
        "updated",
        FieldKind::Days,
        "目录",
        false,
        "updated<7",
    ),
    // 特殊字段（按名称匹配标签 / 阅读列表，见 LIB-10 的 P1 条目）
    spec(
        "label",
        "label",
        FieldKind::Text,
        "标签与列表",
        true,
        "label:\"待重读\"",
    ),
    spec(
        "list",
        "list",
        FieldKind::Text,
        "标签与列表",
        true,
        "list:favorites",
    ),
];

const fn spec(
    name: &'static str,
    display: &'static str,
    kind: FieldKind,
    category: &'static str,
    supported: bool,
    example: &'static str,
) -> FieldSpec {
    FieldSpec {
        name,
        display,
        kind,
        category,
        supported,
        example,
    }
}

/// 按（大小写不敏感的）字段名查找；`summary` 是 `synopsis` 的别名。
pub fn find_field(name: &str) -> Option<&'static FieldSpec> {
    let normalized = name.to_ascii_lowercase();
    if normalized == "summary" {
        return FIELDS.iter().find(|field| field.name == "synopsis");
    }
    FIELDS.iter().find(|field| field.name == normalized)
}
