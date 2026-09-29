-- 0003：封面版本号与失败重试计数（见 docs/05 LIB-07 的失效与重试规则）。
-- cover_stamp 递增 → cover://thumb/<id>?v=<coverStamp> 触发缓存失效；
-- cover_attempts 记录封面生成失败次数，≥3 后扫描不再重试（可手动“重新生成封面”清零）。
ALTER TABLE comic_info ADD COLUMN cover_stamp INTEGER NOT NULL DEFAULT 0;
ALTER TABLE comic_info ADD COLUMN cover_attempts INTEGER NOT NULL DEFAULT 0;
