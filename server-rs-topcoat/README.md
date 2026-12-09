# server-rs-topcoat

sekirei-todo を **Topcoat（Rust の SSR フレームワーク）だけで描く**版。Next.js（Vercel）と
API への 1 ホップを無くし、HTML・認証・DB を 1 バイナリで返す。Next.js + server-ts の経路とは
独立して動く（DB も OAuth App も別）。画面は `/`（ログイン導線）と `/tasks`（一覧・追加・その場編集・削除）だけ。
見た目と操作は Next.js 版（`nextjs/src/components/*`）にそろえている（クラスもそのまま写した）。

## 構成

| 役割 | 採用 | 補足 |
|---|---|---|
| HTML / ルーティング | topcoat `=0.12.1`（`router` `view` `serve` `tower` `runtime` `asset`） | 既定 feature は切って必要分だけ選ぶ |
| モデル・認証・セッション | **server-rs を path 依存で再利用** | `models` / `auth::Backend` / `ToastySessionStore` / `Config` をそのまま使う |
| DB | server-rs と同じ Postgres・同じスキーマ | マイグレーションは server-rs の同梱分。`server-rs-topcoat migrate` で適用して終了する（サーバ起動時には適用しない） |
| CSS | Tailwind v4（Next.js 版と同じ 4.3.3・同じクラス） | 生成物 `assets/tailwind.css` をコミットする。ビルドに Tailwind は要らない |

server-rs 側には挙動を変えない公開だけを足した（`app::auth_layer` の切り出し、
`tasks::{DESCRIPTION_MAX, validate_description, list_for_user, owned_task}` の公開）。
`server-rs openapi` の出力は変わらない。

### server-rs との継ぎ目

- **セッション・認証の層**: server-rs の `auth_layer`（tower-sessions + axum-login）を
  `topcoat::router::tower::TowerLayer` で包んで最も外側に置く。cookie の名前・属性
  （`__Host-` 接頭辞・`SameSite=Lax`・`HttpOnly`・30 日の非活動期限）は server-rs と同一。
- **OAuth / dev-login**: server-rs の axum ルータ（`auth::browser_router`）を
  `TowerRoute::any("/api/auth/{*rest}", ...)` で載せる。
- **ハンドラからの読み出し**: `AuthSession` は `request::extensions(cx)`、Toasty の `Db` は
  `RouterBuilder::with(db)` で登録して `context::<toasty::Db>(cx)` で読む。
- ⚠ tower-sessions は内側が `Err` を返すとセッションの保存と Set-Cookie を飛ばす。
  Topcoat はリダイレクトも `Err` で返すことがあるので、`#[layer("/")]` で `Err` を応答に
  変換してから tower 層に返している（`render_errors`）。

### 一覧の更新

| 操作 | JS あり | JS 無し（退路） |
|---|---|---|
| 追加（一番下の「New task...」で Enter） | `@submit` で送信を止めて procedure → shard（`/_shard/tasks`）だけ再描画 | フォーム POST → 303 → GET |
| 削除（⋮ メニューの「Delete task」） | 同上 | フォーム POST → 303 → GET（メニューは `<details>` なので JS 無しでも開く） |
| その場編集（各行の入力欄） | 入力が 500ms 止まったら procedure で保存。**shard は描き直さない** | 入力欄で Enter → フォーム POST → 303 → GET |

- shard は 1 つだけで入れ子にしない。
- その場編集は Next.js 版の `useDebouncedCallback(..., 500)` と同じ時機で保存する。
  - 遅延は素の `oninput` 属性（`setTimeout`）で作り、`task-save` イベントを投げる。それを
    `@task-save=$(..)` が受けて procedure を呼ぶ（`$()` の語彙にタイマーが無いため）。
  - shard を描き直さないのは、編集中の入力欄（フォーカス・入力途中の値）に触らないため。
    行の構造は変わらないので、表示は入力欄の値のままでよい。
  - 513 文字以上は保存しない。Next.js 版と同じく画面には何も出さない（procedure は文言を返すが使わない）。
- 追加後は Next.js 版と同じく「task added!」を出す。検証エラー（1〜512 文字）は同じ場所に文言を出す。
- 完了（`done`）を切り替える UI は Next.js 版に無いので置かない（列はスキーマに残る）。
- ダークモード: next-themes（`attribute="class"`, `enableSystem`）と同じ判定を `assets/app.js` で行う
  （`localStorage.theme` が無ければ OS の設定。`<html>` に `dark` / `light` と `color-scheme`）。
  ⋮ メニューを外側のクリックと Escape で閉じる処理も同じファイルにある。

ブラウザ側ランタイム（`topcoat.js`）と CSS / JS / アイコンは `asset!` で宣言し、`topcoat asset bundle`
（topcoat-cli）で実行ファイルの隣の `assets/` に書き出す。無いと起動しない。

### CSS の生成

```sh
cd server-rs-topcoat
scripts/tailwind.sh        # assets/tailwind.input.css → assets/tailwind.css（src/ の Rust を走査）
```

Tailwind の standalone CLI を版を固定してダウンロードし、sha256 を検証して `.tools/`（gitignore 済み）に置く。
Node / npm は使わない。`src/` のクラスを変えたら実行し、生成物も一緒にコミットする。

## コマンド（リポジトリルートで）

```sh
pnpm dev:rst          # postgres + server-rs + server-rs-topcoat（http://localhost:3200）
pnpm rs:migrate       # スキーマは server-rs のマイグレーションで作る
pnpm dev:rst:down
```

- 本番イメージ（`Dockerfile.prod`）では、同じイメージを使い捨てで `migrate` 引数付きで起動して適用する
  （ENTRYPOINT が実行ファイルなので、`docker run --rm ... <image> migrate`）。

- dev ログイン: `http://localhost:3200/api/auth/dev-login`（`dev-tools` feature のときだけ存在）。
- GitHub OAuth の callback は `<PUBLIC_ORIGIN>/api/auth/callback/github`。
  ローカルでは `http://localhost:3200/...` になるので、使うなら別の OAuth App が要る。
- `TOPCOAT_BIND`（既定 `127.0.0.1:3200`。dev-login を LAN に出さないため）でホスト側の待ち受け、`TOPCOAT_PUBLIC_ORIGIN` で公開オリジンを変える。

## 検査

```sh
cd server-rs-topcoat
cargo test            # 外部 DB 不要（Toasty の SQLite をメモリ上に作り、ルータ全体を通す）
cargo clippy --all-targets
```

## Topcoat で踏んだこと（0.12.1）

- 0.11 の `RouterBuilder::app_context` は `with` になった。`.runtime()` は `.layer(RuntimeLayer::new())`。
- `topcoat asset bundle` は cargo の feature を渡せない。dev では feature 無しで書き出してから
  `cargo run --features dev-tools` で作り直す（アセット ID は topcoat-runtime 側の宣言で決まる）。
- `view!` に `bool` を属性値として渡すと HTML の真偽属性になる（`true` は値なし、`false` は省略）。
  `value=` や `aria-invalid=` には文字列を渡す。
- `view!` の値なし属性（`required` など）は書けない。`required=(true)` と書く。
- フォーム送信はランタイムが横取りしない（文書全体の再読み込みになる）。部分更新には
  `@submit` で `prevent_default()` して procedure を呼ぶ必要がある。
- shard の endpoint にはページの guard が効かない。shard と procedure の中でログインを確かめる。
