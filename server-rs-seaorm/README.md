# server-rs-seaorm（実験）

[`server-rs/`](../server-rs)（Axum + **Toasty**）の DB 層を **SeaORM 2** に差し替えた比較実験。
HTTP の外から見たふるまい（ルート・ステータス・JSON 形状・cookie）は Toasty 版と同じにしてある。
OpenAPI spec は `server-rs/openapi.json` と完全一致する（`tests/openapi.rs` で機械的に確認）。

## 構成

| 役割 | 採用 | 補足 |
|---|---|---|
| HTTP | axum 0.8 | Toasty 版と同じ |
| ORM | sea-orm 2.0.4（`sqlx-postgres`, `with-time`, dense エンティティ形式） | `src/entities.rs` |
| マイグレーション | **エンティティが正典**。差分 SQL を psqldef（sqldef v3.11.31）で生成し、sea-orm-migration の Migrator で適用 | `migrations/*.sql` を `build.rs` が同梱。→ [マイグレーション](#マイグレーションエンティティが正典psqldef-で差分生成) |
| 認証 | axum-login 0.19 + tower-sessions 0.15 + oauth2 5 | Toasty 版と同じ（GitHub OAuth・state + PKCE S256） |
| セッションストア | tower-sessions-sqlx-store 0.16 の `PostgresStore` | SeaORM が持つ sqlx プールを共有（`src/lib.rs`） |
| 型伝播 | utoipa 6（`time` feature）+ utoipa-axum 0.3 | Toasty 版と同じ |

### テーブル

アプリのテーブル（`users` / `accounts` / `tasks`）は Toasty 版と同じ形。違いは次のとおり。

- `sessions` テーブルは無い。セッションはストアが作る **`tower_sessions.session`**
  （別スキーマ。`id text` / `data bytea`（MessagePack）/ `expiry_date timestamptz`）に入る。
- マイグレーション履歴は `seaql_migrations`（Toasty 版は Toasty 自身の履歴テーブル）。
- `tasks.description` の CHECK は列制約で、名前は `tasks_description_check`（エンティティの `extra` で明示）。
  Toasty 版は `tasks_description_length`。
- `created_at` / `updated_at` の初期値は DB の `DEFAULT CURRENT_TIMESTAMP`（Toasty 版はアプリ側で値を入れる）。

### 既知の差分（外から見えないが性質が変わる点）

- ⚠ **session id を平文で保存する。** Toasty 版は自前ストアで cookie 値の SHA-256 を主キーにしていた
  （DB が漏れても cookie として使えない）。既製の `PostgresStore` は `id.to_string()` をそのまま保存する。
  同じ性質が要るなら自前ストアを書く（Toasty 版の `session_store.rs` と同じく 100 行程度）。
- 期限切れセッションの削除は 1 時間ごと・失敗はログだけで継続（Toasty 版と同じ）。ストア付属の
  `continuously_delete_expired` は最初のエラーでタスクごと終わるので使っていない（`src/main.rs`）。

## コマンド

`server-rs-seaorm/` で:

```sh
cargo run -- openapi                     # OpenAPI spec を stdout に出す（DB 不要）
cargo run -- schema                      # エンティティから desired スキーマの SQL を stdout に出す（DB 不要）
scripts/generate-migration.sh <name>     # エンティティの変更から差分 SQL を migrations/ に生成（DB 不要）
cargo run -- migrate                     # migrations/*.sql を順に適用 + セッションテーブル作成（冪等）
cargo run --features dev-tools           # serve（既定）。/api/auth/dev-login が有効
cargo test                               # DB 不要の単体テスト（MockDatabase）+ OpenAPI 一致
cargo clippy --all-targets --features dev-tools
```

compose ではリポジトリルートで（Toasty 版の上に重ねる）:

```sh
docker compose -f compose.yml -f compose.rs.yml -f compose.rs-seaorm.yml up --build --watch
docker compose -f compose.yml -f compose.rs.yml -f compose.rs-seaorm.yml exec server-rs-seaorm cargo run -q --features dev-tools -- migrate
```

- ⚠ **migrate は `exec`（起動中のコンテナ）で流す。`run --rm` は使わない。** dev イメージはソースを
  ビルド時に `COPY` し、以後の編集は watch が起動中のコンテナにだけ同期する。`run --rm` はイメージから
  新しいコンテナを作るので**古いソース**でビルドされ、新しいマイグレーション（`include_str!` で同梱）が
  存在しないまま「migrations done」で正常終了する。

- Postgres は Toasty 版と**別インスタンス**（`postgres-seaorm`）。テーブル名が同じなので、同じ DB に
  向けると初回マイグレーションの `CREATE TABLE` が衝突する。
- env は Toasty 版と同じ（`.env.postgres` / `.env.server-ts` の `GITHUB_CLIENT_*`）。
- スキーマを変えるとき: `src/entities.rs` を直して `scripts/generate-migration.sh <name>`（次節）。

## マイグレーション（エンティティが正典・psqldef で差分生成）

Drizzle の `drizzle-kit generate` / Toasty の `migration generate` と同じ流れにした。

1. `src/entities.rs` を直す。DB にだけ効く情報もここに書く:
   長さ `column_type = "String(StringLen::N(64))"`、DEFAULT `default_expr = "Expr::current_timestamp()"` /
   `default_value = false`、CHECK `extra = "CONSTRAINT <名前> CHECK (..)"`、index `indexed`、
   一意 `unique_key = "<名前>"`、列名の変更 `renamed_from = "old"`。
2. `scripts/generate-migration.sh <name>` を実行する。
   - `cargo run -q -- schema` が desired スキーマを出す（`src/schema.rs`。SeaORM の
     `Schema::get_column_def` / `create_index_from_entity` / `Relation::def` を使う。DB 不要）。
   - 前回のスナップショット `schema/schema.sql` と psqldef の**オフライン比較**
     （`psqldef current.sql < desired.sql`）にかけ、差分を `migrations/m<YYYYMMDD>_<連番6桁>_<name>.sql` に書き、
     スナップショットを置き換える。差分が無ければ何も書かない。
   - **DROP を含む差分は `--enable-drop` を付けない限り何も書かずに止まる**（下記）。
3. 生成された SQL とスナップショットの差分を目視してコミットする。
4. `migrate` サブコマンドが `migrations/*.sql` を名前順に適用する。1 ファイル = 1 つの `MigrationTrait`
   （`execute_unprepared`）で、適用済みの記録と冪等性は `seaql_migrations`、Postgres では
   「1 本 = 1 トランザクション」を sea-orm-migration がそのまま持つ。`build.rs` がディレクトリを走査して
   `include_str!` するので、ファイルを足すだけで同梱される（Rust 側に列挙を書かない）。

- **psqldef の入手**: スクリプトが固定版（v3.11.31）を GitHub Releases から取り、GitHub が assets に付ける
  sha256 と照合して `~/.cache/sekirei-todo/sqldef/<版>/` にキャッシュする（linux / darwin の amd64・arm64）。
  `PSQLDEF=/path/to/psqldef` で差し替えられる。リポジトリにも Docker イメージにも入れない
  （生成は dev 専用。本番は同梱した SQL を流すだけで psqldef を使わない）。
- **ずれの検出**: `cargo test` の `schema::tests::snapshot_is_up_to_date` が「エンティティを変えたのに
  生成していない」を落とす（desired とスナップショットの文面比較）。
- **名前は Postgres の慣例に寄せる**（`src/schema.rs`）: FK `<table>_<col>_fkey`、index `<table>_<col>_idx`、
  `unique_key` は `<table>_<key>_key`。SeaORM の既定（`fk-tasks-user_id` / `idx-accounts-provider_account`）
  ではない。dense 形式の `belongs_to` は `fk_name` を受け付けないので、`RelationDef.fk_name` を書き換えて渡す。
- **既存 DB との関係**: 手書き DSL の `m20261206_000001_init` は削除し、**同名の SQL**
  `migrations/m20261206_000001_init.sql` に置き換えた。DSL を sea-query で SQL にしたものと
  psqldef で双方向に比較して `Nothing is modified` を確認済み（CHECK の名前を PG の自動命名
  `tasks_description_check` に揃えた上で）。DSL を適用済みの DB は `seaql_migrations` の名前が一致するので
  再適用されず、続きの `m20261206_000002_add_due_at` だけが流れる。sea-orm-migration は
  「記録はあるがファイルが無い」名前があると起動時にエラーにするので、名前は変えられない。
- `down` は書かない（既定でエラー）。戻すときは前向きのマイグレーションを足す。

### psqldef（v3.11.31）で確かめたこと（オフライン比較）

| 変更 | 生成された SQL | 評価 |
|---|---|---|
| 列の追加（`due_at: Option<..>`） | `ALTER TABLE "tasks" ADD COLUMN "due_at" timestamp WITH TIME ZONE;` | 期待どおり |
| 列名の変更（注釈なし） | DROP を含むので停止。`--enable-drop` 付きで `ADD COLUMN "is_done" ..` + `DROP COLUMN "done"`（**データが消える**） | 期待どおり（安全装置が効く） |
| 列名の変更（`renamed_from = "done"`） | `ALTER TABLE "tasks" RENAME COLUMN "done" TO "is_done";` | 期待どおり。注釈はスナップショットに残っても以後は no-op |
| FK の ON DELETE 変更 | `DROP CONSTRAINT "tasks_user_id_fkey"` + `ADD CONSTRAINT .. ON DELETE SET NULL` | 期待どおり（`NOT NULL` 列への `SET NULL` という矛盾は検出しない） |
| FK の追加（新テーブル + 新列） | `CREATE TABLE "projects"` → `ADD COLUMN` → `CREATE INDEX` → `ADD CONSTRAINT .. FOREIGN KEY` の順 | 期待どおり |
| FK の削除（`skip_fk`） | `ALTER TABLE "tasks" DROP CONSTRAINT "tasks_project_id_fkey";` | `--enable-drop` 無しでも出る（制約は対象外） |
| CHECK の変更 / 追加 / 削除（名前付き） | `DROP CONSTRAINT` + `ADD CONSTRAINT ..` / `ADD CONSTRAINT ..` / `DROP CONSTRAINT ..` | 期待どおり。式は正規化される（`BETWEEN 1 AND 1024` → `>= 1 and <= 1024`） |
| CHECK の変更（**名前なし**） | エラーで停止（`cannot drop unnamed PostgreSQL CHECK constraint`） | → CHECK は必ず `CONSTRAINT <名前>` を付ける |
| index / unique_key の追加 | `CREATE INDEX` / `CREATE UNIQUE INDEX` | 期待どおり |
| index / unique_key の削除 | DROP を含むので停止。`--enable-drop` 付きで `DROP INDEX` | 期待どおり（後述の修正込み） |
| index 名の変更（注釈なし） | 新 `CREATE UNIQUE INDEX` → 旧 `DROP INDEX` | 作ってから消す順なので安全 |
| 列の削除 | 停止（`-- Skipped: ALTER TABLE "tasks" DROP COLUMN "due_at";`）。`--enable-drop` で `DROP COLUMN` | 期待どおり |
| 列の型変更 | `ALTER TABLE "accounts" ALTER COLUMN "provider" TYPE varchar(64);` | 期待どおり |

⚠ **踏んだこと**

- **列制約の `UNIQUE` の追加・削除を拾わない。** `a int` ↔ `a int UNIQUE` が `Nothing is modified`
  （テーブル制約 `CONSTRAINT .. UNIQUE (a)` なら拾う）。SeaORM の `unique` 属性はこの形を出すので、
  `src/schema.rs` で `unique` を見つけたら panic させ、`unique_key` を使わせる。
- **オフライン比較では既定スキーマが空文字になる。** `DROP INDEX ""."name"` と出る（PG では構文エラー）。
  スクリプトで `""."` を外して search_path に任せる。逆に desired を `"public"."users"` と修飾すると、
  無修飾のスナップショットとは別テーブル扱いになる（全テーブルの CREATE + DROP が出る）。
- **DROP は既定で `-- Skipped:` のコメントになるだけ。** そのまま書くと「スナップショットからは消えたのに
  DB には残る」になるので、スクリプトが止める。`--enable-drop` が効くのはテーブル・列・index 等で、
  FK・CHECK の `DROP CONSTRAINT` は常に出る。
- **入力は CREATE 文の宣言だけ。** 生成済みの `migrations/*.sql`（ALTER を含む）を current に渡すと構文エラー。
  「マイグレーションを順に流した結果 = スナップショット」はオフラインでは確かめられない（実 DB で確かめる）。
- 名前なしの CHECK と名前付きの CHECK は、定義が同じなら一致とみなす向きと、エラーになる向きがある
  （current が名前なしだと DROP できない）。
- Postgres 18 は sqldef の CI の対象（[`.github/workflows/sqldef.yml`](https://github.com/sqldef/sqldef/blob/v3.11.31/.github/workflows/sqldef.yml) の matrix に 13 と 18）。
  オフライン比較は PG のバージョンに依らない。実 DB に向けた `--dry-run`（export 経由）は未確認。

### できなかったこと・未確認

- 実 DB での確認（既存 dev DB への適用、新規 DB へ全マイグレーションを流した結果とスナップショットの一致、
  PG 18 の export との比較）。いずれも supervisor 側の作業。
- エンティティで表せないもの: テーブル制約の複数列 CHECK、部分 index・式 index、`ON UPDATE` 以外のトリガ、
  セッションストアの `tower_sessions.session`（ストアが自分で作る）。必要になったら「補助の SQL を desired に
  追記する」形（`src/schema.rs` で `include_str!` して末尾に足す）を考える。

## Toasty 版との比較

### 書きやすかった点

- **トランザクション付きのネスト insert が 1 式で書ける。** `upsert_user` の新規作成は
  `user::ActiveModel::builder().set_name(..).add_account(account::ActiveModel::builder()..).insert(db)`
  （`src/auth.rs`）。生成コードが内部で `begin()` → 親 INSERT → 子の `user_id` を埋めて INSERT → `commit`
  をする。MockDatabase で実際の SQL 列が `BEGIN / INSERT users / SAVEPOINT / INSERT accounts /
  RELEASE SAVEPOINT / COMMIT` になることをテストで固定した（`auth::tests`）。
  Toasty の `create!(User { accounts: [{ .. }] })` と同等の書き味。
- **クエリが SQL の語彙のまま組める。** `inner_join(account::Entity)` + `filter` で users ⋈ accounts を
  1 本の SELECT にできた（Toasty 版は account → user の 2 クエリ）。一覧の `ORDER BY created_at, id` も
  DB でできる（Toasty 0.11 版はアプリ側で `sort_by_key` していた）。
- **(id, user_id) で絞った DELETE を 1 本で出せる。** `delete_many().filter(..).filter(..)` の
  `rows_affected == 0` を 404 にする（`src/tasks.rs`）。Toasty 版は SELECT してから delete。
- **部分更新が素直。** `ActiveValue::set_if_not_equals` で、値が変わる列だけ SET 句に載る。
  `Option` の組み合わせごとに `update!` を書き分ける必要がない（Toasty 版は 4 分岐の `match`）。
- **FK・一意 index・CHECK・DEFAULT をエンティティ側に書ける。** psqldef の差分生成と組み合わせると、
  FK（`ON DELETE CASCADE`）も生成 SQL に出る。Toasty 版は生成 SQL に FK が出ないので手書き SQL を後から足した。
- **DB 無しで SQL を検証できる。** `sea-orm` の `mock` feature（dev-dependency のみ）で、発行 SQL と
  トランザクション境界を単体テストにできた。Toasty には相当物が見当たらなかった。
- **セッションストアを書かずに済む。** sqlx プールを共有して既製ストアが使える（ただし上記の平文問題あり）。
- **migrate 以外に DB の稼働が要らない。** `schema` / `generate-migration.sh` は DB に接続しないので、Toasty の
  「`migration generate` が DB 接続できないと起動しない」問題が無い。

### 書きにくかった点

- ~~**エンティティとマイグレーションを二重に書く。**~~ → psqldef で差分を生成する形に変えて解消
  （[マイグレーション](#マイグレーションエンティティが正典psqldef-で差分生成)）。過去のマイグレーションは
  生成済みの SQL として固定されるので、後のエンティティ変更で意味が変わる心配も無い。
  ただし生成には SeaORM の外の道具（psqldef・シェルスクリプト）が要り、名前付けや整形の糊（`src/schema.rs`）を自分で持つ。
- **`updated_at` の自動更新を自分で書く。** Toasty の `#[update(Timestamp::now())]` 相当は無く、
  `ActiveModelBehavior::before_save` を実装する（`src/entities.rs`）。列は `Column` 値で動的に指す
  `ActiveModelTrait::try_set(col, Value)` なので、型の不一致は実行時にしか分からない。
  さらに「何も変わっていなければ触らない」を自分で書かないと、no-op の update が UPDATE を出すようになる。
- **`time::OffsetDateTime` の serde 既定が RFC3339 ではない。** そのまま `Serialize` すると独自形式になり、
  OpenAPI の `format: date-time` と食い違う。`#[serde(with = "time::serde::rfc3339")]` が要る（`src/tasks.rs`）。
  Toasty 版は jiff の `Timestamp` で何もしなくてよかった。
- **生成される名前が推測しづらい。** dense 形式の `#[sea_orm(has_many)] accounts` から生成される
  `Relation` の variant は `Accounts` ではなく `Account`（関連エンティティのモジュール名由来）。
  `user::Relation::Accounts.def()` でコンパイルエラーになり、`inner_join(account::Entity)`（`Related` 経由）に
  切り替えた。同様に `unique_key = "provider_account"` からは `find_by_provider_account((String, String))` が
  生えるが、引数が所有型のタプルで `&str` を渡せない。
- **トレイト・メソッドが多く、import が長い。** `ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter,
  QueryOrder, Set, ..` をハンドラごとに並べる。どのメソッドがどのトレイトにあるかはコンパイラ頼み。

### ハマった点

- ⚠ **`ActiveModelBehavior` の hook を書くと E0195（lifetime 不一致）。** トレイトが `#[async_trait]` で
  定義されているので、impl 側にも `#[async_trait::async_trait]` が要る。rustdoc の例（`ignore` 付き）には
  属性が無く、そのまま写すと通らない。
- **`update()` の no-op は「何もしない」ではない。** 変更列が 0 のとき UPDATE は出さないが、
  主キーで SELECT し直して返す（`exec_update_and_return_updated` の `is_noop` 分岐）。
  また `Set(v)` は値が同じでも Set 扱いで UPDATE に載る → 比較したいなら `set_if_not_equals`。
- **ネストした save は入れ子トランザクション = SAVEPOINT を使う。** `TransactionTrait` を取るので
  `DatabaseTransaction` を渡しても動くが、その場合は外側のトランザクションの中の SAVEPOINT になる。
- **既製ストアのセッションテーブル周り。**
  - `PostgresStore::migrate()` は `create schema if not exists` が一意制約違反で失敗したとき、
    「別プロセスが作った」とみなして**テーブル作成をせずに** `Ok` を返す（同時起動時の回避策）。
    `migrate` は使い捨てコンテナで 1 回だけ流す運用なら問題にならない。
  - `delete_expired` は `expiry_date < (now() at time zone 'utc')`（timestamptz と timestamp の比較）で、
    セッションの TimeZone が UTC でないとずれる。sqlx は接続時に `TimeZone=UTC` を送るので実害は無い。
  - プール共有は **sqlx のメジャーが揃っていること**が前提（いまは sea-orm 2.0.4 と
    tower-sessions-sqlx-store 0.16 がともに sqlx 0.9）。片方だけ上げると `PgPool` の型が別物になる。
  - `get_postgres_connection_pool()` は Postgres 以外の接続だと panic する（型では守られない）。
- **utoipa: フィールドの `///` は spec の description に漏れる。** 実装メモを doc コメントで書いたら
  OpenAPI に入って Toasty 版との差分になった。実装メモは `//` で書く。

### マイグレーション生成: Toasty の `migration generate` との比較

| | Toasty 0.11（フォーク） | SeaORM + psqldef |
|---|---|---|
| 正典 | モデル | エンティティ |
| 差分の計算 | Toasty 自身（スナップショットは Toasty の内部表現・TOML） | psqldef（スナップショットは素の SQL。読める・git diff が意味を持つ） |
| FK | 生成されない（手書き SQL を足す） | 生成される。ON DELETE の変更も追随 |
| CHECK・DEFAULT・長さ | CHECK は手書き。`#[default]` は DB の DEFAULT にならない | エンティティ属性で書ける（CHECK は `extra` の生 SQL） |
| リネーム | 対話・ヒントで指示 | `renamed_from` → `-- @renamed` 注釈 |
| DROP の扱い | 生成する | 既定でスキップ。スクリプトで止めて `--enable-drop` を要求 |
| 外部依存 | なし（同じバイナリ） | psqldef（Go 製の単一バイナリ。版とチェックサムを固定） |
| DB 接続 | 上流は要る（フォークで解消） | 要らない |
| 適用 | `embed_migrations!` + 自前履歴 | `include_str!` + `seaql_migrations` |

### 行数（DB 層に相当する部分）

| | Toasty 版 | SeaORM 版 |
|---|---|---|
| モデル / エンティティ | `models.rs` 109 | `entities.rs` 116（`before_save` hook 込み） |
| マイグレーション（手で書く部分） | SQL 4 本 48 + `history.toml` 21 | なし（以前は DSL 154） |
| マイグレーション（生成物） | スナップショット 408 | SQL 2 本 33 + スナップショット 36 |
| 生成・適用の仕組み | （Toasty 内蔵） | `schema.rs` 約 160 + `migration/mod.rs` 60 + `build.rs` 28 + スクリプト 125 |
| セッションストア | `session_store.rs` 122 | 0（`lib.rs` の数行） |
| 接続・migrate の組み立て | `lib.rs` 25 + `bin/toasty.rs` 15 | `lib.rs` 34 |

ハンドラ側（`auth.rs` / `tasks.rs`）の DB 呼び出しは、どちらもほぼ同じ行数に収まった
（`auth.rs` 363 → 455、`tasks.rs` 173 → 222。増分の大半は単体テスト: `auth.rs` の MockDatabase テスト
約 80 行、`tasks.rs` の検証テスト約 25 行）。
