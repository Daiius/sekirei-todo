# server-rs（実験）

server-ts（Hono + better-auth + MySQL）を **Axum + Toasty + axum-login + Postgres** に置き換える実験。
Next.js 側は OpenAPI から生成した型（`openapi-fetch`）で叩く。

## 構成

| 役割 | 採用 | 補足 |
|---|---|---|
| HTTP | axum 0.8 | |
| ORM / マイグレーション | toasty 0.11（`postgresql`, `jiff`, `migration`） | SQL は `toasty/` に生成し、`embed_migrations!` でバイナリに同梱 |
| 認証 | axum-login 0.19 + tower-sessions 0.15 + oauth2 5 | GitHub OAuth（state + PKCE S256）。セッションストアは Toasty で自前実装 |
| 型伝播 | utoipa 6 + utoipa-axum 0.3 → `openapi.json` → openapi-typescript → openapi-fetch | 配線するルートと spec は同じ `OpenApiRouter` から作るので、ずれない |

### テーブル

ログイン手段は `users` から切り離し、`accounts`（1:N、`(provider, provider_account_id)` で一意）に置く。
プロバイダや passkey を足すときに `users` を変えずに済む。

- `users` — 表示名・アイコン・`auth_hash`（作り直すと全セッション無効）
- `accounts` — IdP のアカウント。アクセストークンは保存しない
- `sessions` — tower-sessions のレコード。主キーは cookie 値ではなくその SHA-256
- `tasks` — `user_id` は `users.id` への FK（ON DELETE CASCADE）

## コマンド（リポジトリルートで）

```sh
pnpm dev:rs            # postgres + server-rs + nextjs（server-ts / MySQL は起動しない）
pnpm rs:migrate        # 同梱マイグレーションを適用（本番と同じ経路・冪等）
pnpm rs:generate --name <name>   # モデル変更から SQL を生成（DB には接続しない）
pnpm rs:openapi        # openapi.json を出し、nextjs の api-schema.d.ts を作り直す
```

- `.env.postgres`（`POSTGRES_USER` / `POSTGRES_PASSWORD` / `POSTGRES_DB`）が要る。postgres コンテナと共有する。
- `.env.server-ts` からは `GITHUB_CLIENT_ID` / `GITHUB_CLIENT_SECRET` だけを使う。
- dev ログイン: `/api/auth/dev-login` を踏むと固定の dev ユーザでログインする。
  **`dev-tools` feature のときだけコンパイルされる**（`Dockerfile.prod` は付けない）。

## Toasty のローカルフォーク

Toasty は crates.io 版ではなく、ローカルフォークを `Cargo.toml` の `[patch.crates-io]` で使う。

- 置き場所: このリポジトリと並べた `../toasty`（`server-rs/` から `../../toasty/crates/<crate>`）。
  上流 tokio-rs/toasty の v0.11.0（`d71114e`）から切った **`sekirei/fixes` ブランチ**。
- コンテナ内では `/toasty` に置く。dev は `compose.rs.yml` が読み取り専用でマウントし、
  本番は `Dockerfile.prod` が名前付きコンテキストから COPY する
  （`docker build --build-context toasty=../toasty -f server-rs/Dockerfile.prod .`）。
- `Cargo.lock` はフォークの置き場所に依存しない（path 依存は source / checksum を持たない）。
  フォーク側で依存やバージョンを変えたときは `cargo update -p toasty` 等で更新する。
- ⚠ path 依存になるので、Toasty 自身の警告（deprecated 等）が `cargo check` に出る。

## Toasty 0.11 で踏んだこと

- **`#[column(type = varchar(N))]` の長さ検査がバイト数。** ドキュメントは文字数と書くが、
  実装（`ConstraintLength::check`）は `value.len()`。日本語 512 文字（1536 バイト）が 500 になった。
  → **フォークで修正済み（上流には未提出）**: `sekirei/fixes` の `8956f82`（`chars().count()` で数える）。
  ただしスキーマは `TEXT` + `CHECK` のまま変えていない（上限はアプリ側の文字数と DB の `CHECK` で守る）。
- ⚠ **`#[belongs_to]` から FOREIGN KEY は生成されない**（関連はアプリ層で扱う）。
  `#[default]` も DB の DEFAULT にはならない。→ FK は手書きマイグレーションで張っている。
- 手書きマイグレーションは `toasty/migrations/` に SQL を置き、`history.toml` に行を足せば
  生成分と同じ経路で適用される。以後の `generate` もスナップショット基準なので干渉しない。
- `migration generate` は差分計算だけだが **DB に接続できないと起動しなかった**（`Db::connect` が即時接続）。
  → **フォークで修正済み（上流には未提出）**: `sekirei/fixes` の `6ade2bc` で
  `Builder::connect_lazy` / `build_lazy`（初回接続の確認を省く）を足し、`src/bin/toasty.rs` は
  `build_db_lazy` 経由でそれを使う。`apply` / `reset` は実行時に接続する。
  postgres の env が無ければドライバ選択用のダミー URL で動く。
- `toasty::models!(crate::models::*)` は recursion limit で落ちた。モデルを列挙して回避。
