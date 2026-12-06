# server-rs-drizzle（実験）

[`server-rs/`](../server-rs)（Axum + **Toasty**）の DB 層を **drizzle-rs**（crates.io の `drizzle` 0.5.0。
Drizzle ORM の Rust クローン）に差し替えた比較実験。HTTP の外から見たふるまい（ルート・ステータス・
JSON 形状・cookie）は Toasty 版・[SeaORM 版](../server-rs-seaorm)と同じ。OpenAPI spec は
`server-rs/openapi.json` と完全一致する（`tests/openapi.rs`）。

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
cargo test                                # DB 不要の単体テスト + OpenAPI 一致 + スナップショットのずれ検出
cargo clippy --all-targets --features dev-tools
```

compose ではリポジトリルートで（Toasty 版の上に重ねる）:

```sh
pnpm dev:rsd                              # = docker compose -f compose.yml -f compose.rs.yml -f compose.rs-drizzle.yml up --build --watch
pnpm rsd:migrate                          # = ... exec server-rs-drizzle cargo run -q --features dev-tools -- migrate
pnpm rsd:generate <name>                  # = server-rs-drizzle/scripts/drizzle.sh generate --name <name>（ホストで実行）
```

- ⚠ **migrate は `exec`（起動中のコンテナ）で流す。`run --rm` は使わない。** dev イメージはソースを
  ビルド時に `COPY` し、以後の編集は watch が起動中のコンテナにだけ同期する。`run --rm` は古いソースで
  ビルドされ、新しいマイグレーション（`include_migrations!` で同梱）が無いまま正常終了する。
- Postgres は他の実装と**別インスタンス**（`postgres-drizzle`）。テーブル名が同じなので同じ DB には向けない。
- env は Toasty 版と同じ（`.env.postgres` / `.env.server-ts` の `GITHUB_CLIENT_*`）。
