-- 生成物: scripts/generate-migration.sh add_due_at (3.11.31 (c6f9f26))
-- 目視してからコミットする。適用済みのファイルは書き換えない。
ALTER TABLE "tasks" ADD COLUMN "due_at" timestamp WITH TIME ZONE;
