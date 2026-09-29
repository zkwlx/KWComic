-- 0002：补齐 ComicInfo.xml 的 20 字段映射（见 docs/03 第 4 节、docs/08 M3-4）。
-- 只增不改：新库先按 0001 建表，再由本迁移补齐这些列；老库同样在打开时补齐。
ALTER TABLE comic_info ADD COLUMN count INTEGER;
ALTER TABLE comic_info ADD COLUMN alternate_series TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN alternate_number TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN alternate_count INTEGER;
ALTER TABLE comic_info ADD COLUMN notes TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN penciller TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN inker TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN colorist TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN letterer TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN cover_artist TEXT NOT NULL DEFAULT '';
ALTER TABLE comic_info ADD COLUMN editor TEXT NOT NULL DEFAULT '';
