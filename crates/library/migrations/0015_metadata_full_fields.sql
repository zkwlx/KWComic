-- 0015：补齐 docs/03 §4.1 的 ComicInfo v2.0 字段列（LIB-20 的「仍待补」清单）。
-- 只增不改：新库按 0001 基线建表后由本迁移补齐；老库在打开时补齐。
-- 旧数据无兼容问题：新列都有默认值，缺省即「没有这个字段」。
ALTER TABLE comic_info ADD COLUMN month INTEGER;
ALTER TABLE comic_info ADD COLUMN day INTEGER;
ALTER TABLE comic_info ADD COLUMN imprint TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN format TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN web TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN language_iso TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN black_and_white INTEGER NOT NULL DEFAULT 0;
ALTER TABLE comic_info ADD COLUMN characters TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN teams TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN locations TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN scan_information TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN story_arc TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN series_group TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN age_rating TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN community_rating REAL;
ALTER TABLE comic_info ADD COLUMN main_character_or_team TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN review TEXT NOT NULL DEFAULT '';
-- Comic Vine 的卷/期 id（LIB-24 的「仍待补：comic_vine_id 落库」）
ALTER TABLE comic_info ADD COLUMN comic_vine_id INTEGER;
