-- 0016：逐页索引缓存（docs/03 §2.3 / docs/12 R11 第②步）。
--
-- 数据来源：阅读器首开探测逐页尺寸后写进自己的状态库（reader_state.page_sizes），
-- 书库对账（sync_from_reader_state）时搬进这里；`is_double_page` = 宽 > 高
-- （与阅读器 wide_pages::detect 同一口径）。
-- 消费方：ComicInfo <Pages> 写回（docs/03 §4.2）。
-- 规格里的 name / size_bytes / kind / Bookmark 没有数据源（阅读器只探尺寸），先不建列；
-- 封面页由 comic_info.cover_page 提供，不需要在每行重复。
--
-- 注意：连接上没有开 PRAGMA foreign_keys，ON DELETE CASCADE 不会生效——
-- 孤立行由 prune_unseen 的孤儿清理一并删掉（见 scan.rs）。
CREATE TABLE IF NOT EXISTS page_index (
    comic_info_id  INTEGER NOT NULL REFERENCES comic_info(id) ON DELETE CASCADE,
    page           INTEGER NOT NULL,     -- 1 起
    width          INTEGER,
    height         INTEGER,
    is_double_page INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (comic_info_id, page)
);
