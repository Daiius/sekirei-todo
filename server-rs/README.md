# server-rs

server-ts（Hono + better-auth + MySQL）を **Axum + Toasty + axum-login + Postgres** で書き直した API。
main に残しているが、単体ではデプロイしない。[server-rs-topcoat](../server-rs-topcoat/) の土台は
DB 層を drizzle-rs にした [server-rs-drizzle](../server-rs-drizzle/) に移り、Topcoat 版はもうこれに依存しない。

⚠ Next.js を server-rs に向ける変更（OpenAPI から生成した型で `openapi-fetch` で叩く）は
main には無く、`experiment/server-rs` ブランチにある。main の `nextjs/` は server-ts 向けのまま。

## 構成

| 役割 | 採用 | 補足 |
|---|---|---|
| HTTP | axum 0.8 | |
| ORM / マイグレーション | toasty 0.12（`postgresql`, `jiff`, `migration`） | SQL は `toasty/` に生成し、`embed_migrations!` でバイナリに同梱 |
| 認証 | axum-login 0.19 + tower-sessions 0.15 + oauth2 5 | GitHub OAuth（state + PKCE S256）。セッションストアは Toasty で自前実装 |
| API 仕様 | utoipa 6 + utoipa-axum 0.3 → `openapi.json` | 配線するルートと spec は同じ `OpenApiRouter` から作るので、ずれない。Next.js 側の型生成は `experiment/server-rs` にだけある |

### テーブル

ログイン手段は `users` から切り離し、`accounts`（1:N、`(provider, provider_account_id)` で一意）に置く。
プロバイダや passkey を足すときに `users` を変えずに済む。

- `users` — 表示名・アイコン・`auth_hash`（作り直すと全セッション無効）
- `accounts` — IdP のアカウント。アクセストークンは保存しない。`user_id` は `users.id` への FK（ON DELETE CASCADE）
- `sessions` — tower-sessions のレコード。主キーは cookie 値ではなくその SHA-256
- `tasks` — `user_id` は `users.id` への FK（ON DELETE CASCADE）

## コマンド（リポジトリルートで）

```sh
pnpm dev:rs            # postgres + server-rs（MySQL / server-ts / nextjs は起動しない。ホストには公開しない）
pnpm rs:migrate        # 同梱マイグレーションを適用（冪等。pnpm dev:rs が上がっている必要がある）
pnpm rs:generate --name <name>   # モデル変更から SQL を生成（DB には接続しない。`toasty migrate generate --bin server-rs`）
```

- `openapi.json` を作り直すときは `server-rs/` で `cargo run -q -- openapi > openapi.json`（DB 不要）。

- `.env.postgres`（`POSTGRES_USER` / `POSTGRES_PASSWORD` / `POSTGRES_DB`）が要る。postgres コンテナと共有する。
- `.env.server-ts` からは `GITHUB_CLIENT_ID` / `GITHUB_CLIENT_SECRET` だけを使う。
- dev ログイン: `/api/auth/dev-login` を踏むと固定の dev ユーザでログインする。
  **`dev-tools` feature のときだけコンパイルされる**（`Dockerfile.prod` は付けない）。

## Toasty のフォーク

Toasty は crates.io 版ではなく、GitHub に置いたフォーク [Daiius/toasty](https://github.com/Daiius/toasty) を
`Cargo.toml` の `[patch.crates-io]` で使う（`git` + `branch = "sekirei/main"`）。上流への PR は出していない。

- 上流 tokio-rs/toasty の v0.12.0（`ff2650e`）から切った **`sekirei/main` ブランチ**。
  中身は `sekirei/fixes`（0.11 時代の修正 2 件）の cherry-pick と、FK 生成の `sekirei/fk` のマージ。
  `sekirei/fk` は 0.12.0 起点で FK だけを持つ（上流に単独で出せる形）。
- 使う commit は **`Cargo.lock` が固定する**（ブランチが進んでも勝手には変わらない）。
  フォークを更新したら `cargo update -p toasty` で追随して `Cargo.lock` をコミットする
  （同じ git ソースの toasty 系 crate はまとめて上がる）。
- dev コンテナも `Dockerfile.prod` も、ビルド時に cargo が GitHub から取得する（clone の置き場所は不要）。
  dev は取得物を `cargo-git` ボリュームに残す。

### 手元のフォークで試す

隣に clone したフォーク（`../toasty`）を使うときは、`--config` で `[patch.crates-io]` を path に差し替える
（config 側の patch が `Cargo.toml` より優先される）。toasty 系 crate は**全部**差し替える
（一部だけだと git 版と path 版が混ざる）。`server-rs/` で:

```sh
cargo check $(for c in toasty toasty-cli toasty-core toasty-macros toasty-sql \
    toasty-driver-mysql toasty-driver-postgresql toasty-driver-sqlite toasty-driver-turso; do
  printf -- "--config patch.crates-io.%s.path='../../toasty/crates/%s' " "$c" "$c"; done)
```

- ⚠ `Cargo.lock` が path 版に書き換わる。**コミットしない**（試し終えたら `git checkout Cargo.lock`）。
  フォーク側を push したら、上の `cargo update -p toasty` で git 版に戻す。
- コンテナには `../toasty` が無いので、この方法は手元の cargo でだけ使える。
- path で使っている間は、Toasty 自身の警告（deprecated 等）が `cargo check` に出る。

## Toasty で踏んだこと（0.11 / 0.12）

- **`#[column(type = varchar(N))]` の長さ検査がバイト数。** ドキュメントは文字数と書くが、
  実装（`ConstraintLength::check`）は `value.len()`。日本語 512 文字（1536 バイト）が 500 になった。
  → **フォークで修正済み（上流には未提出）**: `sekirei/main` の `958e4fb`（`chars().count()` で数える）。
  ただしスキーマは `TEXT` + `CHECK` のまま変えていない（上限はアプリ側の文字数と DB の `CHECK` で守る）。
- **`#[belongs_to]` から FOREIGN KEY は生成されなかった**（関連はアプリ層で扱う）。
  0.11 の間は手書きマイグレーション（`0001_foreign_keys.sql`、名前は `*_user_id_fkey`）で張っていた。
  → **フォークで実装（上流 issue で議論されている設計に沿う。上流には未提出）**: `sekirei/fk`。
  PostgreSQL では `#[belongs_to]` ごとに `fk_<table>_<列>` の FK を生成し、既定は
  `ON DELETE RESTRICT ON UPDATE RESTRICT`。モデルには `foreign_key(on_delete = cascade)` を付けた。
  - 移行（`0004_foreign_keys_from_models.sql`）: 生成された `ADD CONSTRAINT` の前に、
    手書き FK の `DROP CONSTRAINT IF EXISTS` を手で 2 行足した。名前の規則が違うので
    ADD は衝突しないが、消さないと同じ制約が 2 本になる。`IF EXISTS` なので、既存の DB でも
    新規の DB（0001 で張ってから 0004 で張り替える）でも同じ SQL で通る。
    スナップショット（`0004_snapshot.toml`）は生成 FK を持つので、以後の `generate` は差分を出さない。
  - ⚠ 親側に `has_many` / `has_one` が無い `belongs_to` は、アプリ層の cascade が走らない。
    既定の RESTRICT のままだと親を消せなくなる。ここでは `users` が両方に `has_many` を持つうえ
    CASCADE も指定しているので影響しない。
  - `#[default]` は DB の DEFAULT にはならない（変わらず）。
- 手書きマイグレーションは `toasty/migrations/` に SQL を置き、`history.toml` に行を足せば
  生成分と同じ経路で適用される。以後の `generate` もスナップショット基準なので干渉しない。
  生成されたファイルを手で直しても同じ（チェックサムは 0.12 でも検査されない）。
- 0.11 では `migration generate` が **DB に接続できないと起動しなかった**（`Db::connect` が即時接続）。
  フォークで `Builder::connect_lazy` / `build_lazy` を足して回避していた（`sekirei/main` の `678d81c`）。
  → 0.12 で CLI が単体のバイナリ（`toasty migrate ...`）になり、スキーマは対象の bin を
  `TOASTY_DUMP_SCHEMA` 付きで起動して読み出すようになった。DB にも `Db` にも依存しないので、
  `src/bin/toasty.rs` は `toasty_cli::run()` を呼ぶだけにし、`build_db_lazy` は消した。
  server-rs は bin が 2 つあるので `--bin server-rs` を付ける。flavor は `Toasty.toml` に書いた。
- 0.12 は jiff 1.0 に上がった。utoipa 6 には jiff 1 向けの feature が無い（`jiff_0_2` のみ）ので、
  レスポンスの `Timestamp` は `#[schema(value_type = String, format = DateTime)]` で出す（`openapi.json` は不変）。
- `toasty::models!(crate::models::*)` は recursion limit で落ちた。モデルを列挙して回避。
