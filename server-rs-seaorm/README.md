# server-rs-seaorm（実験）

[`server-rs/`](../server-rs)（Axum + **Toasty**）の DB 層を **SeaORM 2** に差し替えた比較実験。
HTTP の外から見たふるまい（ルート・ステータス・JSON 形状・cookie）は Toasty 版と同じにしてある。
OpenAPI spec は `server-rs/openapi.json` と完全一致する（`tests/openapi.rs` で機械的に確認）。

## 構成

| 役割 | 採用 | 補足 |
|---|---|---|
| HTTP | axum 0.8 | Toasty 版と同じ |
| ORM | sea-orm 2.0.4（`sqlx-postgres`, `with-time`, dense エンティティ形式） | `src/entities.rs` |
| マイグレーション | sea-orm-migration 2.0.4 の DSL で**手書き** | `src/migration/`。バイナリに同梱 |
| 認証 | axum-login 0.19 + tower-sessions 0.15 + oauth2 5 | Toasty 版と同じ（GitHub OAuth・state + PKCE S256） |
| セッションストア | tower-sessions-sqlx-store 0.16 の `PostgresStore` | SeaORM が持つ sqlx プールを共有（`src/lib.rs`） |
| 型伝播 | utoipa 6（`time` feature）+ utoipa-axum 0.3 | Toasty 版と同じ |

### テーブル

アプリのテーブル（`users` / `accounts` / `tasks`）は Toasty 版と同じ形。違いは次のとおり。

- `sessions` テーブルは無い。セッションはストアが作る **`tower_sessions.session`**
  （別スキーマ。`id text` / `data bytea`（MessagePack）/ `expiry_date timestamptz`）に入る。
- マイグレーション履歴は `seaql_migrations`（Toasty 版は Toasty 自身の履歴テーブル）。
- `tasks.description` の CHECK は列制約で、名前は PG の自動命名（`tasks_description_check`）。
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
cargo run -- migrate                     # Migrator::up + セッションテーブル作成（冪等）
cargo run --features dev-tools           # serve（既定）。/api/auth/dev-login が有効
cargo test                               # DB 不要の単体テスト（MockDatabase）+ OpenAPI 一致
cargo clippy --all-targets --features dev-tools
```

compose ではリポジトリルートで（Toasty 版の上に重ねる）:

```sh
docker compose -f compose.yml -f compose.rs.yml -f compose.rs-seaorm.yml up --build --watch
docker compose -f compose.yml -f compose.rs.yml -f compose.rs-seaorm.yml run --rm server-rs-seaorm cargo run -q -- migrate
```

- Postgres は Toasty 版と**別インスタンス**（`postgres-seaorm`）。テーブル名が同じなので、同じ DB に
  向けると初回マイグレーションの `CREATE TABLE` が衝突する。
- env は Toasty 版と同じ（`.env.postgres` / `.env.server-ts` の `GITHUB_CLIENT_*`）。
- スキーマを変えるとき: `src/migration/` にファイルを足して `migrations()` に並べ、`src/entities.rs` を
  手で揃える。`sea-orm-cli migrate generate` は空の雛形を作るだけで差分からは生成しない。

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
- **マイグレーションが Rust の DSL で型付き。** FK（`ON DELETE CASCADE`）・一意 index・CHECK を
  初回マイグレーションの中で張れる。Toasty 版は生成 SQL に FK が出ないので手書き SQL を後から足した。
  生成される DDL は `sea-query` の `to_string(PostgresQueryBuilder)` で DB 無しに確認できる。
- **DB 無しで SQL を検証できる。** `sea-orm` の `mock` feature（dev-dependency のみ）で、発行 SQL と
  トランザクション境界を単体テストにできた。Toasty には相当物が見当たらなかった。
- **セッションストアを書かずに済む。** sqlx プールを共有して既製ストアが使える（ただし上記の平文問題あり）。
- **migrate / generate に DB の稼働が要らない。** 雛形は手で書くので、Toasty の
  「`migration generate` が DB 接続できないと起動しない」問題が無い。

### 書きにくかった点

- **エンティティとマイグレーションを二重に書く。** 方針として `create_table_from_entity` /
  `schema-sync` を使わない（過去のマイグレーションの意味が後のエンティティ変更で変わるのを避ける）ので、
  列の型・NULL 可否・長さを 2 か所で揃える。**ずれてもコンパイルは通る**
  （例: エンティティの `auth_hash: String` は長さを持たないが、DB は `varchar(64)`）。
  Toasty はモデルが正典でスナップショット差分から SQL が出るので、この種のずれが起きない。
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

### 行数（DB 層に相当する部分）

| | Toasty 版 | SeaORM 版 |
|---|---|---|
| モデル / エンティティ | `models.rs` 109 | `entities.rs` 116（`before_save` hook 込み） |
| マイグレーション（手で書く部分） | SQL 4 本 48 + `history.toml` 21 | `migration/` 154 |
| マイグレーション（生成物） | スナップショット 408 | なし |
| セッションストア | `session_store.rs` 122 | 0（`lib.rs` の数行） |
| 接続・migrate の組み立て | `lib.rs` 25 + `bin/toasty.rs` 15 | `lib.rs` 34 |

ハンドラ側（`auth.rs` / `tasks.rs`）の DB 呼び出しは、どちらもほぼ同じ行数に収まった
（`auth.rs` 363 → 455、`tasks.rs` 173 → 222。増分の大半は単体テスト: `auth.rs` の MockDatabase テスト
約 80 行、`tasks.rs` の検証テスト約 25 行）。
