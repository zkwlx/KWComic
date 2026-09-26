-- 0007：元数据编辑标记（LIB-20 / M5-1）。
-- `edited` = 用户手工改过（扫描不再覆盖）；`last_time_metadata_set` 作为乐观锁时间戳。
ALTER TABLE comic_info ADD COLUMN edited INTEGER NOT NULL DEFAULT 0;
ALTER TABLE comic_info ADD COLUMN last_time_metadata_set INTEGER;
