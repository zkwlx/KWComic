-- 0010：整理运行批次（LIB-26 重命名 / LIB-27 整理到文件夹的撤销单位）。
CREATE TABLE IF NOT EXISTS organize_run (
    id         INTEGER PRIMARY KEY,
    kind       TEXT NOT NULL,
    template   TEXT NOT NULL DEFAULT '',
    status     TEXT NOT NULL DEFAULT 'running',
    started_at INTEGER NOT NULL,
    ended_at   INTEGER
);
