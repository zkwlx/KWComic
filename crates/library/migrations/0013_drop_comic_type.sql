-- 0013：删除「漫画类型」特征（2026-09-27 决定）。
-- 背景：LIB-12/13 当初照搬 YACReader 的 comic_info.type（Comic/Manga/…），
-- 但我们的阅读方向是独立设置（layout.direction），类型只剩一个标签 + 搜索字段 + 统计图；
-- 决定彻底删除，避免"只写不读"的字段继续扩散。
-- 0004 仍保留在迁移链里（历史不可改），本迁移把列去掉：新库建完即删，老库在此回收。
ALTER TABLE comic_info DROP COLUMN type;
