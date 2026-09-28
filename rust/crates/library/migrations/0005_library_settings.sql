-- 0005：库级设置（LIB-11 的排序偏好持久化）。
-- 只放"每个库一份"的偏好；应用级设置仍在 settings.json（theme/language 等）。
CREATE TABLE IF NOT EXISTS library_settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
