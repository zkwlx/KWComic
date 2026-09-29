-- 0008：整理/写回审计（LIB-21 写回记录；M5-5/M5-6 的撤销也复用这张表）。
CREATE TABLE IF NOT EXISTS organize_journal (
    id       INTEGER PRIMARY KEY,
    at       INTEGER NOT NULL,
    action   TEXT NOT NULL,
    comic_id INTEGER,
    detail   TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS organize_journal_action_idx ON organize_journal(action, at);
