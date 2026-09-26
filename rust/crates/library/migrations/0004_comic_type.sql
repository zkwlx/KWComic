-- 0004：漫画类型（LIB-12 / LIB-13）。
-- 取值与 docs/03 的 comic_info.type / folder.type 枚举一致：0 comic,1 manga,2 western_manga,3 webcomic,4 yonkoma；
-- 入库时由 ComicInfo.xml 的 <Manga> 推导（Yes / YesAndRightToLeft → manga），用户可在信息面板/批量条修改。
ALTER TABLE comic_info ADD COLUMN type INTEGER NOT NULL DEFAULT 0;
