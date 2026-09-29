-- 0009：封面来源标记（LIB-23 导出需要区分「默认封面页」与「自定义封面」）。
ALTER TABLE comic_info ADD COLUMN cover_is_custom INTEGER NOT NULL DEFAULT 0;
