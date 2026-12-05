-- 手書き。Toasty の generate は #[belongs_to] から FOREIGN KEY を作らない (関連はアプリ層で扱う) ので、
-- DB 側の整合性はこのマイグレーションで張る。user を消したら付随行も消える。
ALTER TABLE "accounts"
    ADD CONSTRAINT "accounts_user_id_fkey" FOREIGN KEY ("user_id") REFERENCES "users" ("id") ON DELETE CASCADE;
-- #[toasty::breakpoint]
ALTER TABLE "tasks"
    ADD CONSTRAINT "tasks_user_id_fkey" FOREIGN KEY ("user_id") REFERENCES "users" ("id") ON DELETE CASCADE;
