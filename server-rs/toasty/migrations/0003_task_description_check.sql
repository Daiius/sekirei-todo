-- 手書き。上限は文字数で守る (Toasty の VARCHAR 長検査はバイト数なので使わない。models.rs 参照)。
ALTER TABLE "tasks"
    ADD CONSTRAINT "tasks_description_length" CHECK (char_length("description") BETWEEN 1 AND 512);
