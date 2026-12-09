-- 生成 (`migrate generate`) + 先頭の DROP 2 行だけ手で足した。
-- 0001 で手書きした FK (`*_user_id_fkey`) を、#[belongs_to(foreign_key(on_delete = cascade))]
-- から生成される FK (`fk_*_user_id`) に置き換える。名前が違うので ADD は衝突しないが、
-- 消さないと同じ制約が 2 本になる。IF EXISTS なので既存 DB でも新規 DB でも通る。
ALTER TABLE "accounts" DROP CONSTRAINT IF EXISTS "accounts_user_id_fkey";
ALTER TABLE "tasks" DROP CONSTRAINT IF EXISTS "tasks_user_id_fkey";
ALTER TABLE "accounts" ADD CONSTRAINT "fk_accounts_user_id" FOREIGN KEY ("user_id") REFERENCES "users" ("id") ON DELETE CASCADE ON UPDATE RESTRICT;
ALTER TABLE "tasks" ADD CONSTRAINT "fk_tasks_user_id" FOREIGN KEY ("user_id") REFERENCES "users" ("id") ON DELETE CASCADE ON UPDATE RESTRICT;
