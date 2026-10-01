-- 0014：阅读账本（2026-10-01，用户要求「记录每本漫画的总浏览时长、次数」）。
-- 数据来源：阅读器的 `reader-state.db`（每次打开 +1、按活动累加秒数），
-- 由 `LibraryStore::sync_from_reader_state` 按 hash 取最大值合并进来；
-- 消费方：统计面板的「阅读排行」与 KPI。
ALTER TABLE comic_info ADD COLUMN open_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE comic_info ADD COLUMN reading_seconds INTEGER NOT NULL DEFAULT 0;
