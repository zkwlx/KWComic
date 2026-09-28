-- 0006：FTS 索引覆盖 M3 补齐的元数据列（LIB-10 的裸文本排序优化）。
-- FTS5 不支持 ALTER，这里按官方做法：删表 → 重建（含触发器）→ rebuild 填索引。
DROP TRIGGER IF EXISTS comic_fts_insert;
DROP TRIGGER IF EXISTS comic_fts_delete;
DROP TRIGGER IF EXISTS comic_fts_update;
DROP TABLE IF EXISTS comic_fts;
CREATE VIRTUAL TABLE comic_fts USING fts5(
    title, series, number, writer, penciller, inker, colorist, letterer,
    cover_artist, editor, publisher, genre, summary, notes, alternate_series,
    content = 'comic_info', content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER comic_fts_insert AFTER INSERT ON comic_info BEGIN
    INSERT INTO comic_fts(rowid, title, series, number, writer, penciller, inker, colorist,
                          letterer, cover_artist, editor, publisher, genre, summary, notes,
                          alternate_series)
    VALUES (new.id, new.title, new.series, new.number, new.writer, new.penciller, new.inker,
            new.colorist, new.letterer, new.cover_artist, new.editor, new.publisher, new.genre,
            new.summary, new.notes, new.alternate_series);
END;
CREATE TRIGGER comic_fts_delete AFTER DELETE ON comic_info BEGIN
    INSERT INTO comic_fts(comic_fts, rowid, title, series, number, writer, penciller, inker,
                          colorist, letterer, cover_artist, editor, publisher, genre, summary,
                          notes, alternate_series)
    VALUES ('delete', old.id, old.title, old.series, old.number, old.writer, old.penciller,
            old.inker, old.colorist, old.letterer, old.cover_artist, old.editor, old.publisher,
            old.genre, old.summary, old.notes, old.alternate_series);
END;
CREATE TRIGGER comic_fts_update AFTER UPDATE ON comic_info BEGIN
    INSERT INTO comic_fts(comic_fts, rowid, title, series, number, writer, penciller, inker,
                          colorist, letterer, cover_artist, editor, publisher, genre, summary,
                          notes, alternate_series)
    VALUES ('delete', old.id, old.title, old.series, old.number, old.writer, old.penciller,
            old.inker, old.colorist, old.letterer, old.cover_artist, old.editor, old.publisher,
            old.genre, old.summary, old.notes, old.alternate_series);
    INSERT INTO comic_fts(rowid, title, series, number, writer, penciller, inker, colorist,
                          letterer, cover_artist, editor, publisher, genre, summary, notes,
                          alternate_series)
    VALUES (new.id, new.title, new.series, new.number, new.writer, new.penciller, new.inker,
            new.colorist, new.letterer, new.cover_artist, new.editor, new.publisher, new.genre,
            new.summary, new.notes, new.alternate_series);
END;
INSERT INTO comic_fts(comic_fts) VALUES('rebuild');
