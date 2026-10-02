//! 整理模板与文件命名（纯函数，`crates/library/src/organize.rs` 的子模块）。
//!
//! 数据来源：库内元数据（`MetadataDetail`）与用户填写的模板字符串；
//! 消费方：父模块的预览 / 应用 / 撤销流程（通过 `pub use template::*` 复用，公开 API 不变）。
//!
//! 这一层**不碰文件系统**：只把模板 + 字段算成「文件名 / 相对路径 + 截断标志」，
//! 真正的改名与库记录更新留在父模块。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::metadata_edit::MetadataDetail;

/// 模板渲染结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedName {
    pub name: String,
    /// 模板里出现的字段（用于 no_metadata 提示）。
    pub fields: Vec<String>,
    /// 有字段为空（`{field}` 单独出现且为空 → 该行跳过）。
    pub missing_field: Option<String>,
}

/// 模板错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateError {
    /// 文件名格式里出现 `/`（docs/05 LIB-26：禁止，改用整理到文件夹）。
    PathSeparator,
    /// `<...>` 未闭合。
    UnclosedOptional,
}

impl std::fmt::Display for TemplateError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TemplateError::PathSeparator => {
                write!(
                    formatter,
                    "文件名格式里不能包含「/」（如需分目录请用「整理到文件夹」）"
                )
            }
            TemplateError::UnclosedOptional => write!(formatter, "可选段 <...> 没有闭合"),
        }
    }
}

/// 渲染模板（LIB-26 的权威语法）。
///
/// - `{field}` 原样插入；`{field:000}` 按位数补零（非数字原样）。
/// - `<...>` 可选段：段内**所有**字段为空时整段消失（含标点）。
/// - `{field}` 在可选段之外且为空 → `missing_field`（调用方标记 `no_metadata`）。
pub fn render_template(
    template: &str,
    fields: &HashMap<String, String>,
) -> Result<RenderedName, TemplateError> {
    render_template_impl(template, fields, false)
}

/// 模板渲染实现；`allow_slash = true` 用于路径模板（`/` 是目录分隔）。
fn render_template_impl(
    template: &str,
    fields: &HashMap<String, String>,
    allow_slash: bool,
) -> Result<RenderedName, TemplateError> {
    if !allow_slash && template.contains('/') {
        return Err(TemplateError::PathSeparator);
    }
    let mut rendered = String::new();
    let mut used: Vec<String> = Vec::new();
    let mut missing: Option<String> = None;
    let mut rest = template;

    while let Some(start) = rest.find('<') {
        let (head, tail) = rest.split_at(start);
        // 可选段之前的部分按普通文本渲染
        let (head_text, head_missing) = render_segment(head, fields, &mut used);
        rendered.push_str(&head_text);
        if missing.is_none() {
            missing = head_missing;
        }
        let Some(end) = tail.find('>') else {
            return Err(TemplateError::UnclosedOptional);
        };
        let inner = &tail[1..end];
        let (inner_text, inner_missing) = render_segment(inner, fields, &mut used);
        // 规则：段内**所有**字段都为空时整段消失；只要有一个有值就渲染（空值留白）
        let all_empty = inner_missing.is_some() && option_segment_all_empty(inner, fields);
        if !all_empty {
            rendered.push_str(&inner_text);
        }
        rest = &tail[end + 1..];
    }
    let (tail_text, tail_missing) = render_segment(rest, fields, &mut used);
    rendered.push_str(&tail_text);
    if missing.is_none() {
        missing = tail_missing;
    }

    used.sort();
    used.dedup();
    Ok(RenderedName {
        // 路径模板保留 `/` 分层，由调用方逐段清洗
        name: if allow_slash {
            rendered
        } else {
            sanitize_name(&rendered)
        },
        fields: used,
        missing_field: missing,
    })
}

/// 渲染普通片段：返回（文本，缺失字段）。可选段内只看是否**全部**为空，因此这里把
/// 「有值的字段」也算进 `used`，缺失字段只在段外才致命。
fn render_segment(
    segment: &str,
    fields: &HashMap<String, String>,
    used: &mut Vec<String>,
) -> (String, Option<String>) {
    let mut output = String::new();
    let mut missing: Option<String> = None;
    let mut rest = segment;
    while let Some(start) = rest.find('{') {
        output.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('}') else {
            output.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let token = &rest[start + 1..start + end];
        let (field, format) = match token.split_once(':') {
            Some((field, format)) => (field.trim(), Some(format)),
            None => (token.trim(), None),
        };
        used.push(field.to_string());
        let value = fields.get(field).cloned().unwrap_or_default();
        if value.trim().is_empty() {
            if missing.is_none() {
                missing = Some(field.to_string());
            }
        } else {
            output.push_str(&apply_format(&value, format));
        }
        rest = &rest[start + end + 1..];
    }
    output.push_str(rest);
    (output, missing)
}

/// `{number:000}` → 位数不足补零；非数字或没写格式则原样。
fn apply_format(value: &str, format: Option<&str>) -> String {
    let Some(format) = format else {
        return value.to_string();
    };
    let width = format.trim_matches('0').len();
    let digits = format.chars().filter(|character| *character == '0').count();
    if width > 0 || digits == 0 {
        return value.to_string();
    }
    match value.parse::<i64>() {
        Ok(number) => {
            let negative = number < 0;
            let text = number.abs().to_string();
            let padded = if text.len() >= digits {
                text
            } else {
                format!("{}{}", "0".repeat(digits - text.len()), text)
            };
            if negative {
                format!("-{padded}")
            } else {
                padded
            }
        }
        Err(_) => value.to_string(),
    }
}

/// 非法字符替换与长度保护（LIB-26 边界：`:`、`/`、前导 `.`、>255 字节）。
pub fn sanitize_name(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|character| match character {
            '/' | ':' => '_',
            other => other,
        })
        .collect();
    let trimmed = replaced.trim().trim_matches('.').trim().to_string();
    let mut result = if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed
    };
    // 255 字节上限（UTF-8 按字节截断，保留完整字符）
    while result.len() > 255 {
        result.pop();
    }
    result
}

/// 模板可用字段（`docs/03` 列名 + 标题/年份）。
pub fn fields_of(detail: &MetadataDetail) -> HashMap<String, String> {
    let mut fields = HashMap::new();
    let mut put = |key: &str, value: &str| {
        if !value.trim().is_empty() {
            fields.insert(key.to_string(), value.to_string());
        }
    };
    put("title", &detail.title);
    put("series", &detail.series);
    put("number", &detail.number);
    put("volume", &detail.volume);
    put("publisher", &detail.publisher);
    put("writer", &detail.writer);
    put("penciller", &detail.penciller);
    put("inker", &detail.inker);
    put("colorist", &detail.colorist);
    put("letterer", &detail.letterer);
    put("cover_artist", &detail.cover_artist);
    put("editor", &detail.editor);
    put("genre", &detail.genre);
    put("alternate_series", &detail.alternate_series);
    put("alternate_number", &detail.alternate_number);
    if let Some(year) = detail.year {
        fields.insert("year".to_string(), year.to_string());
    }
    if let Some(count) = detail.count {
        fields.insert("count".to_string(), count.to_string());
    }
    fields
}

/// 目标路径的扩展名（预览用）。
pub fn with_extension(base: &Path, extension: &str) -> PathBuf {
    if extension.is_empty() {
        PathBuf::from(base)
    } else {
        PathBuf::from(format!("{}.{extension}", base.display()))
    }
}

/// 路径模板渲染结果（`/` 分层，段内语法与文件名模板一致）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedPath {
    pub segments: Vec<String>,
    pub fields: Vec<String>,
    pub missing_field: Option<String>,
}

/// 渲染路径模板（LIB-27）：按 `/` 分段，逐段套用 LIB-26 的文件名语法。
pub fn render_path_template(
    template: &str,
    fields: &HashMap<String, String>,
) -> Result<RenderedPath, TemplateError> {
    let trimmed = template.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Err(TemplateError::PathSeparator);
    }
    // 先整体渲染（允许 `/`），这样可选段里带目录分隔也能正确消失
    let rendered = render_template_impl(trimmed, fields, true)?;
    let segments: Vec<String> = rendered
        .name
        .split('/')
        .map(|segment| sanitize_name(segment.trim()))
        .filter(|segment| !segment.is_empty())
        .collect();
    Ok(RenderedPath {
        segments,
        fields: rendered.fields,
        missing_field: rendered.missing_field,
    })
}

/// 可选段内的字段是否**全部**为空（没有字段时返回 false，按字面文本处理）。
fn option_segment_all_empty(segment: &str, fields: &HashMap<String, String>) -> bool {
    let mut found = false;
    let mut rest = segment;
    while let Some(start) = rest.find('{') {
        let Some(end) = rest[start..].find('}') else {
            break;
        };
        let token = &rest[start + 1..start + end];
        let field = token.split(':').next().unwrap_or(token).trim();
        found = true;
        if !fields
            .get(field)
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false)
        {
            rest = &rest[start + end + 1..];
            continue;
        }
        return false;
    }
    found
}

/// 目标相对路径是否仍在库根内（禁止 `..` / 绝对路径 / 空段）。
pub fn safe_relative(path: &str) -> Option<()> {
    if path.is_empty() || path.starts_with('/') {
        return None;
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
    }
    Some(())
}
