//! 元数据编辑器的表单 ↔ `MetadataPatch` 转换（`docs/05` LIB-20）。
//!
//! 数据来源：Slint 的 [`MetadataForm`]（全是字符串）+ 打开编辑器时的 `MetadataDetail` 基准。
//! 唯一写入方：不改库——只产出 `MetadataPatch`，由 `LibraryStore::update_metadata` 落库。
//! 被谁消费：`library::app` 的保存回调；纯函数便于单测（哪些字段算「用户改过」）。

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use comic_library_core::{MAX_YEAR, MIN_YEAR, MetadataDetail, MetadataPatch};

use crate::MetadataForm;

/// 表单 + 基准详情 → 只包含「用户改过」字段的 patch（LIB-20 的「只写用户触碰过的字段」）。
///
/// 数字字段（册数 / 副刊册数 / 年份）空串 = 清空（`Some(None)`），非数字报错。
pub fn patch_from_form(
    form: &MetadataForm,
    base: &MetadataDetail,
) -> Result<MetadataPatch, String> {
    let mut patch = MetadataPatch::default();
    set_text(&mut patch.title, &form.title, &base.title);
    set_text(&mut patch.series, &form.series, &base.series);
    set_text(&mut patch.number, &form.number, &base.number);
    set_text(&mut patch.volume, &form.volume, &base.volume);
    set_text(
        &mut patch.alternate_series,
        &form.alternate_series,
        &base.alternate_series,
    );
    set_text(
        &mut patch.alternate_number,
        &form.alternate_number,
        &base.alternate_number,
    );
    set_text(&mut patch.writer, &form.writer, &base.writer);
    set_text(&mut patch.penciller, &form.penciller, &base.penciller);
    set_text(&mut patch.inker, &form.inker, &base.inker);
    set_text(&mut patch.colorist, &form.colorist, &base.colorist);
    set_text(&mut patch.letterer, &form.letterer, &base.letterer);
    set_text(
        &mut patch.cover_artist,
        &form.cover_artist,
        &base.cover_artist,
    );
    set_text(&mut patch.editor, &form.editor, &base.editor);
    set_text(&mut patch.publisher, &form.publisher, &base.publisher);
    set_text(&mut patch.genre, &form.genre, &base.genre);
    set_text(&mut patch.notes, &form.notes, &base.notes);
    set_text(&mut patch.summary, &form.summary, &base.summary);

    set_number(
        &mut patch.count,
        &form.count,
        base.count,
        &crate::tr!("册数"),
    )?;
    set_number(
        &mut patch.alternate_count,
        &form.alternate_count,
        base.alternate_count,
        &crate::tr!("副刊册数"),
    )?;
    set_number(&mut patch.year, &form.year, base.year, &crate::tr!("年份"))?;
    if let Some(Some(year)) = patch.year
        && !(MIN_YEAR..=MAX_YEAR).contains(&year)
    {
        return Err(crate::tr!("年份必须在 {}–{} 之间", MIN_YEAR, MAX_YEAR));
    }
    // docs/17 #7a：编辑器只露出这 8 个新字段（其余 9 个只入库、由文件 / Comic Vine 写入）
    set_optional_number(
        &mut patch.month,
        &form.month,
        base.month,
        &crate::tr!("月份"),
        1,
        12,
    )?;
    set_optional_number(
        &mut patch.day,
        &form.day,
        base.day,
        &crate::tr!("日期"),
        1,
        31,
    )?;
    set_text(&mut patch.imprint, &form.imprint, &base.imprint);
    set_text(&mut patch.format, &form.format, &base.format);
    set_text(
        &mut patch.language_iso,
        &form.language_iso,
        &base.language_iso,
    );
    set_text(&mut patch.age_rating, &form.age_rating, &base.age_rating);
    set_text(&mut patch.story_arc, &form.story_arc, &base.story_arc);
    set_text(
        &mut patch.series_group,
        &form.series_group,
        &base.series_group,
    );
    Ok(patch)
}

/// `MetadataDetail` → 表单（打开编辑器时填充）。
pub fn form_from_detail(detail: &MetadataDetail) -> MetadataForm {
    MetadataForm {
        title: detail.title.clone().into(),
        series: detail.series.clone().into(),
        number: detail.number.clone().into(),
        count: detail
            .count
            .map(|value| value.to_string())
            .unwrap_or_default()
            .into(),
        volume: detail.volume.clone().into(),
        alternate_series: detail.alternate_series.clone().into(),
        alternate_number: detail.alternate_number.clone().into(),
        alternate_count: detail
            .alternate_count
            .map(|value| value.to_string())
            .unwrap_or_default()
            .into(),
        writer: detail.writer.clone().into(),
        penciller: detail.penciller.clone().into(),
        inker: detail.inker.clone().into(),
        colorist: detail.colorist.clone().into(),
        letterer: detail.letterer.clone().into(),
        cover_artist: detail.cover_artist.clone().into(),
        editor: detail.editor.clone().into(),
        publisher: detail.publisher.clone().into(),
        year: detail
            .year
            .map(|value| value.to_string())
            .unwrap_or_default()
            .into(),
        genre: detail.genre.clone().into(),
        notes: detail.notes.clone().into(),
        summary: detail.summary.clone().into(),
        month: detail
            .month
            .map(|value| value.to_string())
            .unwrap_or_default()
            .into(),
        day: detail
            .day
            .map(|value| value.to_string())
            .unwrap_or_default()
            .into(),
        imprint: detail.imprint.clone().into(),
        format: detail.format.clone().into(),
        language_iso: detail.language_iso.clone().into(),
        age_rating: detail.age_rating.clone().into(),
        story_arc: detail.story_arc.clone().into(),
        series_group: detail.series_group.clone().into(),
    }
}

fn set_text(target: &mut Option<String>, form: &str, base: &str) {
    if form != base {
        *target = Some(form.to_string());
    }
}

fn set_number(
    target: &mut Option<Option<i64>>,
    form: &str,
    base: Option<i64>,
    label: &str,
) -> Result<(), String> {
    let trimmed = form.trim();
    let parsed = if trimmed.is_empty() {
        None
    } else {
        Some(
            trimmed
                .parse::<i64>()
                .map_err(|_| crate::tr!("{}必须是整数（收到 {}）", label, trimmed))?,
        )
    };
    if parsed != base {
        *target = Some(parsed);
    }
    Ok(())
}

/// 数字字段 + 范围校验（月 / 日；空串 = 清空）。
fn set_optional_number(
    target: &mut Option<Option<i64>>,
    form: &str,
    base: Option<i64>,
    label: &str,
    min: i64,
    max: i64,
) -> Result<(), String> {
    set_number(target, form, base, label)?;
    if let Some(Some(value)) = *target
        && !(min..=max).contains(&value)
    {
        return Err(crate::tr!("{}必须在 {}–{} 之间", label, min, max));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    // 测试允许 unwrap/expect（AGENTS.md：仅测试与「不可能失败」的初始化）
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{form_from_detail, patch_from_form};
    use comic_library_core::MetadataDetail;

    fn base() -> MetadataDetail {
        MetadataDetail {
            title: "旧标题".into(),
            series: "系列".into(),
            year: Some(2020),
            count: Some(3),
            ..MetadataDetail::default()
        }
    }

    #[test]
    fn untouched_form_produces_empty_patch() {
        let detail = base();
        let form = form_from_detail(&detail);
        let patch = patch_from_form(&form, &detail).expect("转换");
        assert!(patch.is_empty(), "没改任何字段时 patch 应该为空：{patch:?}");
    }

    #[test]
    fn changed_fields_become_patch_entries() {
        let detail = base();
        let mut form = form_from_detail(&detail);
        form.title = "新标题".into();
        form.year = "2024".into();
        let patch = patch_from_form(&form, &detail).expect("转换");
        assert_eq!(patch.title.as_deref(), Some("新标题"));
        assert_eq!(patch.year, Some(Some(2024)));
        assert_eq!(patch.series, None, "没碰的字段不应进 patch");
    }

    #[test]
    fn empty_number_clears_value() {
        let detail = base();
        let mut form = form_from_detail(&detail);
        form.count = "  ".into();
        let patch = patch_from_form(&form, &detail).expect("转换");
        assert_eq!(patch.count, Some(None), "空串 = 清空");
    }

    #[test]
    fn invalid_numbers_are_rejected() {
        let detail = base();
        let mut form = form_from_detail(&detail);
        form.year = "先年".into();
        assert!(patch_from_form(&form, &detail).is_err());
        form.year = "1700".into();
        assert!(patch_from_form(&form, &detail).is_err(), "越界年份应被拒");
    }

    /// docs/17 #7a：编辑器露出的 8 个新字段能往返；越界月份被拒；没碰的不进 patch。
    #[test]
    fn new_v2_fields_round_trip_through_form() {
        let detail = MetadataDetail {
            month: Some(5),
            day: Some(6),
            imprint: "某某分社".into(),
            format: "Annual".into(),
            language_iso: "zh-CN".into(),
            age_rating: "Teen".into(),
            story_arc: "归途".into(),
            series_group: "星落宇宙".into(),
            ..base()
        };
        let mut form = form_from_detail(&detail);
        assert_eq!(form.month, "5");
        assert_eq!(form.imprint, "某某分社");
        assert_eq!(form.series_group, "星落宇宙");

        form.month = "13".into();
        assert!(patch_from_form(&form, &detail).is_err(), "月份越界应被拒");
        form.month = "6".into();
        let patch = patch_from_form(&form, &detail).expect("转换");
        assert_eq!(patch.month, Some(Some(6)));
        assert_eq!(patch.day, None, "没碰的字段不应进 patch");
        assert_eq!(patch.imprint, None);
    }
}
