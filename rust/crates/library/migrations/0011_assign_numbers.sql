-- 0011：编号批次与审计行的显式关联（LIB-28 按批次精确回放旧值）。
-- 重命名 / 写回的审计行不写 run_id（保持 NULL），它们仍按 at + action 匹配。
ALTER TABLE organize_journal ADD COLUMN run_id INTEGER;
CREATE INDEX IF NOT EXISTS organize_journal_run_idx ON organize_journal(run_id);
