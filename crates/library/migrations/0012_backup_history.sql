-- 0012：备份历史（LIB-30；备份文件写在 .comiclibrarian/backups/ 下）。
CREATE TABLE IF NOT EXISTS backup_history (
    id         INTEGER PRIMARY KEY,
    file_path  TEXT NOT NULL,
    kind       TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS backup_history_kind_idx ON backup_history(kind, created_at DESC);
