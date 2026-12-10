# server-rs-drizzle

[`server-rs/`](../server-rs)（Axum + **Toasty**）の DB 層を **drizzle-rs**（crates.io の `drizzle` 0.5.0。
Drizzle ORM の Rust クローン）に差し替えたもの。**[server-rs-topcoat](../server-rs-topcoat/) の土台**
（スキーマ・マイグレーション・認証・セッションストア・タスクの読み書き）として lib で使い、単体ではデプロイしない。

HTTP の外から見たふるまい（ルート・ステータス・JSON 形状・cookie）は Toasty 版と同じ。OpenAPI spec は
`server-rs/openapi.json` と完全一致する（`tests/openapi.rs`）。比較に出てくる SeaORM 版（`server-rs-seaorm/`）は
main には無く、`experiment/server-rs-drizzle` ブランチにある。

## 構成

| 役割 | 採用 | 補足 |
|---|---|---|
| HTTP | axum 0.8 | 他の 2 実装と同じ |
| ORM | drizzle 0.5.0（`tokio-postgres`, `time`） | スキーマは `src/schema.rs` |
| 接続 | tokio-postgres 0.7 + deadpool 0.12（自前の `Manager`） | drizzle-rs はプールを持たない（`src/db.rs`） |
| マイグレーション | **スキーマが正典**。`drizzle generate`（CLI）で drizzle-kit 形式のフォルダを生成し、`db.migrate()` で適用 | `drizzle/<ts>_<name>/{migration.sql,snapshot.json}` |
| 認証 | axum-login 0.19 + tower-sessions 0.15 + oauth2 5 | 他の 2 実装と同じ |
| セッションストア | 自前（`src/session_store.rs`）。`sessions` テーブルもスキーマに含める | Toasty 版と同じく session id の SHA-256 を主キーにする |
| 型伝播 | utoipa 6（`time` feature）+ utoipa-axum 0.3 | 他の 2 実装と同じ |

### テーブル

`users` / `accounts` / `sessions` / `tasks`。Toasty 版と同じ形で、FK（`ON DELETE CASCADE`）・CHECK・
一意 index・index をすべて `src/schema.rs` の宣言から生成する（手書き SQL は無い）。

## コマンド

`server-rs-drizzle/` で:

```sh
cargo run -- openapi                      # OpenAPI spec を stdout に出す（DB 不要）
scripts/drizzle.sh generate --name <name> # src/schema.rs の変更から drizzle/<ts>_<name>/ を生成（DB 不要）
scripts/drizzle.sh status                 # ローカルのマイグレーション一覧（DB 不要）
cargo run -- migrate                      # drizzle/ の未適用分を適用（冪等）
cargo run --features dev-tools            # serve（既定）。/api/auth/dev-login が有効
TEST_DATABASE_URL=<管理権限の接続 URL> cargo test   # 単体テスト + OpenAPI 一致 + スナップショットのずれ検出 + DB テスト
cargo clippy --all-targets --features dev-tools,test-support
```

compose ではリポジトリルートで（Topcoat 版の dev スタック。→ [server-rs-topcoat](../server-rs-topcoat/README.md)）:

```sh
pnpm dev:rst                              # postgres-drizzle + server-rs-topcoat
pnpm rsd:migrate                          # = ... exec server-rs-topcoat cargo run -q --features dev-tools -- migrate
pnpm rsd:generate --name <name>           # = server-rs-drizzle/scripts/drizzle.sh generate（ホストで実行・DB 不要）
pnpm rsd:test                             # 起動中のコンテナで server-rs-topcoat と server-rs-drizzle の cargo test
```

- ⚠ **migrate は `exec`（起動中のコンテナ）で流す。`run --rm` は使わない。** dev イメージはソースを
  ビルド時に `COPY` し、以後の編集は watch が起動中のコンテナにだけ同期する。`run --rm` は古いソースで
  ビルドされ、新しいマイグレーション（`include_migrations!` で同梱）が無いまま正常終了する。
- Postgres は Toasty 版と**別インスタンス**（`postgres-drizzle`）。テーブル名が同じなので同じ DB には向けない。
- env は Toasty 版と同じ（`.env.postgres` / `.env.server-ts` の `GITHUB_CLIENT_*`）。

### DB を使うテスト

- `TEST_DATABASE_URL` に **CREATE DATABASE できるロール**の接続 URL を渡す。**無ければ skip せず失敗する**
  （DB を使うテストが黙って通らないように）。DB に触らないテストは env 無しでも通るが、`cargo test` 全体は落ちる。
- テストごとに使い捨ての database（`sekirei_test_<pid>_<連番>_<乱数>`）を作り、`drizzle/` のマイグレーションを
  流してから走る。終わったら（panic しても）`DROP DATABASE .. WITH (FORCE)` で消す（ベストエフォート。失敗は警告だけ）。
- 仕組みは `src/testing.rs`（`TestDb`）。`test-support` feature で公開し、server-rs-topcoat の dev-dependencies が使う
  （本番のビルドには入らない）。

### マイグレーションが作るもの

- テーブル・index・sequence は接続先の既定スキーマ（`search_path`。通常 `public`）に作る（SQL はスキーマ名を書かない）。
- 適用履歴は **`drizzle` スキーマ**の `__drizzle_migrations`（無ければ `CREATE SCHEMA` する）。
- そのため適用するロールには、database への `CREATE`（スキーマ作成）と `public` への `CREATE` が要る
  （Postgres 15 以降、`public` への `CREATE` は既定で database の所有者にしか無い）。

## マイグレーション（スキーマが正典・drizzle-kit 形式）

1. `src/schema.rs` を直す。FK `references = Users::id, on_delete = CASCADE`、CHECK `check = "..."`、
   長さ `varchar(N)`、DEFAULT `default = now()` / `default = false`、index は `#[PostgresIndex]` の
   tuple struct を `Schema` に並べる。
2. `scripts/drizzle.sh generate --name <name>` を実行する。CLI は `src/schema.rs` を**構文として読み**
   （コンパイルしない）、最新の `snapshot.json` と比べて `drizzle/<YYYYMMDDHHMMSS>_<name>/` に
   `migration.sql` と `snapshot.json`（2 本目以降は drizzle-kit 1.0 の delta 形式）を書く。**DB には接続しない**
   （CLI は driver の feature 無しで入れてあり、接続する手段自体を持たない）。
3. 生成物を目視してコミットする。⚠ **破壊的な変更（列・テーブルの削除、型変更、NOT NULL 化）に
   Postgres では警告が出ない**（下記）。SQL を必ず読む。
4. `migrate` サブコマンドが `db.migrate(&include_migrations!("./drizzle"), Tracking::POSTGRES)` で適用する
   （`src/db.rs`）。履歴は `drizzle.__drizzle_migrations`。Postgres では **1 本ごとに 1 トランザクション**
   （drizzle-orm と CLI の `drizzle migrate` は全体で 1 トランザクション）。

- **CLI の入手**: `scripts/drizzle.sh` が初回に `cargo install drizzle-cli --version 0.5.0 --locked --root .tools`
  で `server-rs-drizzle/.tools/`（gitignore 済み）に入れる。グローバルには入れない。
- **ずれの検出**: `cargo test` の `schema::tests::snapshot_is_up_to_date` が、コンパイルされたスキーマ
  （proc macro 側）と最新の `snapshot.json`（CLI = 構文解析側）を drizzle-rs 自身の diff にかけ、
  差分が空であることを確かめる。2 つの実装（proc macro と CLI のパーサ）の解釈がずれた場合もここで落ちる。
- **`build.rs`** は `cargo:rerun-if-changed=drizzle` だけ。`include_migrations!` は既存ファイルの変更しか
  追跡しないので、新しいフォルダを足したときに再ビルドさせる。
- ⚠ **テーブル・列の `///` は `COMMENT ON` として DDL に入る**（文言を直すだけで差分が出る）。説明は `//` で書く。

### 自動で付く制約名

| 宣言 | 名前 |
|---|---|
| 主キー | `{table}_pkey`（PG の既定と同じ） |
| 列の `references` / 表の `foreign_key` | `{table}_{col}_fkey`。⚠ 複合 FK でも**先頭列だけ**（`child_pid_fkey`）。同じ名前になる FK があると `{table}_{col1}_{col2}_fkey` に変わる |
| 列の `unique` / 表の `unique(a, b)` | `{table}_{col}_key` / `{table}_a_b_key` |
| 列の `check` | `{table}_{col}_check` |
| 表の `check`（名前なし） | 1 本なら `{table}_check`、2 本なら `{table}_check1` / `{table}_check2`（PG 自身は `_check` / `_check1`）。⚠ 本数で名前が変わる → 表の CHECK には `name` を付ける |
| `#[PostgresIndex]`（名前なし） | struct 名の snake_case + `_idx` |

### 過去に試した差分生成（`tasks.due_at`）

実験中に `pub due_at: Option<OffsetDateTime>` を足して `generate --name add_due_at` を回し、
`ALTER TABLE "tasks" ADD COLUMN "due_at" TIMESTAMPTZ;` の 1 行が出ることを確かめた。
列は使わないので、Topcoat 版に載せる前に外し、マイグレーションは init 1 本に作り直した（いまのスキーマに `due_at` は無い）。

### 破壊的な変更（実験中に一時的に作った差分。コミットしていない）

下の `due_at` は上の試行で足していた列。

| 変更 | 生成 SQL | 警告 |
|---|---|---|
| 列の削除（`due_at`） | `ALTER TABLE "tasks" DROP COLUMN "due_at";` | なし |
| 型変更（`done: bool` → `i32`） | `ALTER COLUMN "done" SET DATA TYPE INTEGER USING "done"::INTEGER;` + `SET DEFAULT 0` | なし |
| 型の縮小（`varchar(255)` → `varchar(16)`） | `ALTER COLUMN .. SET DATA TYPE VARCHAR(16) USING ..::VARCHAR(16);` | なし |
| NOT NULL 化（`Option<..>` → 非 Option） | `ALTER COLUMN "due_at" SET NOT NULL;` | なし |
| テーブルの削除 | `DROP TABLE "sessions";` | なし |

同じ変更を MySQL の方言でかけると `Warnings:` に `dropping column .. can lose data` /
`changing the type of .. can truncate or reject existing values` / `making .. NOT NULL can fail when rows contain NULL`
が出る。Postgres の diff は警告を出さない（ライブラリの `Plan::data_loss` には列の削除だけ載るが、
`generate` は表示しない。`push` が確認に使う）。

## Toasty 版・SeaORM 版との比較

### 書きやすかった点

- **FK・CHECK・index・DEFAULT がすべてスキーマ宣言から生成される。** 手書き SQL も外部ツール
  （SeaORM 版の psqldef）も要らない。生成物は drizzle-kit と同じ形式で、TS 版の運用（`generate` → 目視 →
  commit → 実行時に適用）がそのまま通る。
- **クエリが SQL の語彙のまま組めて、発行 SQL が読める。** `select(..).from(users).inner_join(accounts)` の
  ON は FK から組み立てられる。(id, user_id) で絞った `UPDATE .. RETURNING` / `DELETE` を 1 本で出し、
  0 行を 404 にできる（Toasty 版は SELECT してから更新・削除）。
- **DB 無しで SQL を確かめられる。** `drizzle::postgres::builder::QueryBuilder::new::<Schema>()` で
  同じ式を組んで `.to_sql().sql()` を見られる。
- **UPSERT が書ける。** セッションの save は `on_conflict(sessions.id).do_update(..)` の 1 本
  （Toasty 版は `upsert_by_id`、SeaORM 版は既製ストア）。

### 書きにくかった点

- **プールが無い。** `Drizzle` は `tokio_postgres::Client` 1 本を `Arc` で包むだけで、`transaction` /
  `migrate` は `&mut self` かつ clone が残っていると失敗する。deadpool の `Manager` を自分で書き、
  「1 接続 = 1 `Drizzle`」を束ねた（`src/db.rs`、約 30 行）。Toasty・SeaORM はプールを内蔵する。
- **nullable 列の UPDATE に `Option` を渡せない。** `InsertUsers::with_image(Option<String>)` は通る
  （`None` は「省略」= DEFAULT）が、`UpdateUsers::with_image` は `Option` を受け取らず、NULL にするには
  `PostgresUpdateValue::Null` を明示する（`src/auth.rs` の `upsert_user`）。
- **`UpdateX` は「1 列以上 set した」ことを型で持つ。** 空の `SET` を書けないのは安全だが、`Option` の
  組み合わせで部分更新するには `match` で分岐する（`src/tasks.rs` の `update_task`。Toasty 版と同じ 4 分岐）。
- ⚠ **`.returning(())` は `RETURNING *` を出し、行を `SelectX` のフィールド順に位置で読む。**
  `ALTER TABLE .. ADD COLUMN` で足した列は DB では末尾に付くので、構造体の途中に足すと読む位置がずれる
  （実験中に `due_at` を足した後の `POST /tasks` が `error deserializing column 5` の 500 になった）。型が同じ列どうしなら
  エラーにならず値が入れ替わる。`src/schema.rs` の `users_returning` / `tasks_returning` で列を明示して使う。
  明示した列は位置ごとの型がコンパイル時に照合されるが、同じ型（`id` と `user_id` など）の入れ替えは通るので、
  `schema::tests::returning_matches_select` が `select(())` の列リストと文字列で突き合わせる。
  なお `.returning(tasks)`（テーブルを渡す）は `RETURNING "tasks"`（行型の 1 列）になり、これも使えない。
- **`updated_at` の自動更新が無い。** `$onUpdate` 相当は無く、更新するコードで `with_updated_at(now)` を書く。
- **join で片方のテーブルの列だけ受けるには `#[derive(PostgresFromRow)]` の struct を別に書く**
  （`UserRow`。`SelectUsers` をそのまま受け取れない）。
- **`eq(col, None)` が型を通り `= NULL`（常に偽）を出す。** NOT NULL の列でも通る。NULL 比較は `is_null` を使う。
- **テーブル・列の `///` が DB のコメントになる**（上記）。rustdoc のつもりで書くと差分が出る。

### RLS 向けの書き方（コンパイルのみ確認）

```rust
db.transaction(TransactionConfig::default(), async |tx| {
    let uid = user_id.to_string();
    tx.execute(drizzle::sql!("SELECT set_config('app.user_id', {uid}, true)")).await?;
    let rows: Vec<SelectTasks> = tx.select(()).from(tasks).all().await?;
    Ok(rows)
})
```

`sql!` の `{uid}` は bind パラメータ（`$1`）になる。プールから借りた接続を排他で持つので、
`is_local = true` の設定はそのトランザクションの中だけに効く。`i64` をそのまま渡すと bigint で bind されるはず
（`set_config(text, text, bool)` に合わない）なので文字列にしている。実 DB では未確認。
