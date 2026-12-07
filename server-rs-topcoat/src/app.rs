//! 画面とルートの配線。
//!
//! - セッション・認証の層 (tower-sessions + axum-login) は server-rs のものを `TowerLayer` で差し込む。
//! - GitHub OAuth (sign-in / callback) と dev-login は server-rs の axum ルータを `TowerRoute` で載せる。
//! - 画面とフォームの受け口だけをここで Topcoat の `#[page]` / `#[route]` / `#[shard]` /
//!   `#[procedure]` として書く。
//!
//! タスク一覧は 2 段構え:
//! 1. 土台は素の `<form method="post">` → 303 → GET (JS が無くても動く)。
//! 2. JS ランタイムが動いていれば、`@submit` で送信を止めて procedure を呼び、shard だけを描き直す。
//!    shard は 1 つだけで入れ子にしない。

use serde::Deserialize;
use server_rs::{
    Config,
    app::{AppState, auth_layer},
    auth::{AuthSession, AuthedUser, Backend},
    error::AppError,
    models, tasks,
};
use topcoat::{
    Error, Result,
    asset::{AssetConfig, RouterBuilderAssetExt},
    context::{Cx, context},
    router::{
        Body, Next, Router, Slot, StatusCode,
        content::{Css, Form},
        error::{SeeOther, not_found, see_other, unauthorized},
        layer, layout, page,
        request::extensions,
        response::{IntoResponse, Response},
        route,
        tower::{TowerLayer, TowerRoute},
    },
    runtime::{Event, RuntimeLayer, procedure, shard, signal},
    view::{View, ViewExt, view},
};

const STYLESHEET: &str = include_str!("style.css");

pub fn router(db: toasty::Db, config: &Config, assets: AssetConfig) -> anyhow::Result<Router> {
    let backend = Backend::new(db.clone(), config)?;
    // /api/auth/sign-in/github, /api/auth/callback/github (dev-tools なら /api/auth/dev-login も)。
    let oauth = server_rs::auth::browser_router().with_state(AppState {
        db: db.clone(),
        backend: backend.clone(),
    });
    let auth = auth_layer(db.clone(), config, backend);

    Ok(Router::builder()
        // Toasty の Db はアプリ全体で 1 つ。ハンドラは `context::<toasty::Db>(cx)` で借りて clone する。
        .with(db)
        // パス無しの層は最も外側に入る (登録順)。ここで Session / AuthSession が extensions に載る。
        .layer(TowerLayer::new(auth))
        // shard の再描画・ページの再実行を受ける。アプリの層より後に登録する。
        .layer(RuntimeLayer::new())
        .layer(render_errors)
        // ブラウザ側ランタイム (topcoat.js) の配信。`topcoat asset bundle` の出力を読む。
        .assets(assets)
        .layout(root_layout)
        .page(home)
        .page(tasks_page)
        .page(create_task)
        .route(toggle_task)
        .route(delete_task)
        .route(sign_out)
        .route(task_board)
        .route(add_task)
        .route(set_done)
        .route(remove_task)
        .route(stylesheet)
        .route(health)
        .route(TowerRoute::any("/api/auth/{*rest}", oauth))
        .build())
}

// ---------------------------------------------------------------------------
// 層
// ---------------------------------------------------------------------------

/// ハンドラの `Err` (303 などのリダイレクトも含む) をここで応答に変える。
///
/// ⚠ tower-sessions は内側が `Err` を返すとセッションの保存と Set-Cookie を飛ばす
/// (`inner.call(req).await?`)。`TowerLayer` は Topcoat の `Err` を tower の `Err` として
/// 返すので、変換しないと「page が `Err(see_other)` を返した応答」でセッションが保存されない。
#[layer("/")]
async fn render_errors(cx: &Cx, body: Body, next: Next<'_>) -> Result<Response> {
    match next.run(cx, body).await {
        Ok(response) => Ok(response),
        Err(error) => error.into_response(cx),
    }
}

// ---------------------------------------------------------------------------
// セッションと DB の読み出し
// ---------------------------------------------------------------------------

/// axum-login の層が extensions に入れた AuthSession。`TowerLayer` は内側の Cx に
/// 書き換え後の request parts を渡すので、`extensions(cx)` から読める。
fn auth_session(cx: &Cx) -> Result<AuthSession> {
    extensions(cx)
        .get::<AuthSession>()
        .cloned()
        .ok_or_else(|| Error::msg("AuthSession が無い (auth の TowerLayer が外れている)"))
}

async fn current_user(cx: &Cx) -> Result<Option<AuthedUser>> {
    Ok(auth_session(cx)?.user().await)
}

/// 画面・フォーム用。未ログインなら `/` へ 303。
async fn require_user(cx: &Cx) -> Result<AuthedUser> {
    current_user(cx).await?.ok_or_else(|| see_other("/").into())
}

/// procedure 用。未ログインなら 401 (fetch がリダイレクトを追って HTML を受け取らないように)。
async fn require_user_api(cx: &Cx) -> Result<AuthedUser> {
    current_user(cx).await?.ok_or_else(|| unauthorized().into())
}

fn db(cx: &Cx) -> toasty::Db {
    context::<toasty::Db>(cx).clone()
}

// ---------------------------------------------------------------------------
// レイアウトと画面
// ---------------------------------------------------------------------------

#[layout("/")]
async fn root_layout(cx: &Cx, slot: Slot<'_>) -> Result<impl View> {
    let user = current_user(cx).await?;
    Ok(view! {
        <!DOCTYPE html>
        <html lang="ja">
            <head>
                <meta charset="utf-8">
                <meta name="viewport" content="width=device-width, initial-scale=1">
                <title>"Sekirei Todo"</title>
                <link rel="stylesheet" href="/style.css">
                topcoat::runtime::script()
            </head>
            <body>
                <header class="site-header">
                    <a class="brand" href="/">"Sekirei Todo"</a>
                    if let Some(user) = &user {
                        <span class="who">(user.name.as_str())</span>
                        <form method="post" action="/sign-out">
                            <button type="submit" class="link">"ログアウト"</button>
                        </form>
                    }
                </header>
                <main>(slot)</main>
            </body>
        </html>
    })
}

#[page("/")]
async fn home(cx: &Cx) -> Result<impl View> {
    let signed_in = current_user(cx).await?.is_some();
    Ok(view! {
        <section class="landing">
            <h1>"Sekirei Todo"</h1>
            <p>"セキレイの個人用 Todo。"</p>
            if signed_in {
                <a class="button" href="/tasks">"タスクを開く"</a>
            } else {
                <a class="button" href="/api/auth/sign-in/github">"GitHub でログイン"</a>
            }
        </section>
    })
}

#[page("/tasks")]
async fn tasks_page(cx: &Cx) -> Result<impl View> {
    require_user(cx).await?;
    Ok(view! {
        <h1>"タスク"</h1>
        task_board(initial_draft: String::new(), initial_error: String::new())
    })
}

#[derive(Debug, Deserialize)]
struct NewTaskForm {
    description: String,
}

/// 追加フォームの受け口 (JS 無し)。成功は 303 で `/tasks` へ (PRG)。
/// 文字数違反は同じ画面を 422 で描き直し、入力を残してエラーを出す。
#[page(POST "/tasks")]
async fn create_task(cx: &Cx, Form(input): Form<NewTaskForm>) -> Result<impl View> {
    let user = require_user(cx).await?;
    if let Err(message) = insert_task(cx, &user, input.description.clone()).await? {
        return Ok(view! {
            (StatusCode::UNPROCESSABLE_ENTITY)
            <h1>"タスク"</h1>
            task_board(initial_draft: input.description, initial_error: message)
        });
    }
    Err(see_other("/tasks").into())
}

/// 検証して追加する。外側の `Err` は DB などの失敗、内側の `Err` は利用者向けの検証メッセージ。
async fn insert_task(
    cx: &Cx,
    user: &AuthedUser,
    description: String,
) -> Result<std::result::Result<(), String>> {
    if let Err(e) = tasks::validate_description(&description) {
        return Ok(Err(e.to_string()));
    }
    let mut db = db(cx);
    toasty::create!(models::Task {
        user_id: user.id,
        description
    })
    .exec(&mut db)
    .await?;
    Ok(Ok(()))
}

// ---------------------------------------------------------------------------
// 一覧の shard と、それを動かす procedure
// ---------------------------------------------------------------------------

/// タスク一覧と追加フォーム。ブラウザでは `rev` / `error` が変わるたびに
/// この shard だけがサーバで描き直される (ページの他の部分は触らない)。
///
/// shard の endpoint にはページの guard が効かないので、ここでもログインを確かめる。
#[shard("/_shard/tasks")]
async fn task_board(cx: &Cx, initial_draft: String, initial_error: String) -> Result<impl View> {
    let Some(user) = current_user(cx).await? else {
        return Ok(view! {
            <p class="error">"ログインが切れました。" <a href="/">"トップへ"</a></p>
        }
        .boxed());
    };

    // 変更のたびに 1 増やす。サーバで読む (= 依存にする) ので、増えると shard が再描画される。
    let rev = signal(cx, || 0usize);
    let _ = rev.get();
    // 検証エラーの文言。サーバで読むので、procedure の結果を入れると再描画で表示される。
    let error = signal(cx, || initial_error.clone());
    let message = error.get();
    // 入力中の文字列。ブラウザ側だけで同期し、サーバでは追跡しない (打鍵ごとに再描画しない)。
    let draft = signal(cx, || initial_draft.clone());

    let mut db = db(cx);
    let items = tasks::list_for_user(&mut db, user.id).await?;
    let max = tasks::DESCRIPTION_MAX;

    Ok(view! {
        <section class="tasks" id="board">
            <form
                method="post"
                action="/tasks"
                class="new-task"
                @submit=$(async |e: Event| {
                    e.prevent_default();
                    let message = add_task(draft.get()).await;
                    draft.set(if message.is_empty() { "".to_owned() } else { draft.get() });
                    error.set(message);
                    rev.increment();
                })
            >
                <input
                    type="text"
                    name="description"
                    placeholder="やること (1〜512 文字)"
                    aria-label="新しいタスク"
                    aria-invalid=(if message.is_empty() { "false" } else { "true" })
                    :value=$(draft.get())
                    @input=$(|e: Event| draft.set(e.target.value))
                >
                <button type="submit">"追加"</button>
            </form>
            if !message.is_empty() {
                <p class="error" role="alert">(message.as_str()) " (上限 " (max) " 文字)"</p>
            }
            if items.is_empty() {
                <p class="empty">"タスクはまだありません。"</p>
            } else {
                <ul class="task-list">
                    for task in &items {
                        let id = task.id;
                        let next = !task.done;
                        <li id=(format!("task-{id}")) class=(if task.done { "task done" } else { "task" })>
                            <form
                                method="post"
                                action="/tasks/toggle"
                                @submit=$(async |e: Event| {
                                    e.prevent_default();
                                    set_done(id, next).await;
                                    rev.increment();
                                })
                            >
                                <input type="hidden" name="id" value=(id)>
                                // bool をそのまま渡すと HTML の真偽属性として描かれる (true は値なし) ので文字列にする。
                                <input type="hidden" name="done" value=(if next { "true" } else { "false" })>
                                <button
                                    type="submit"
                                    class="check"
                                    aria-label=(if task.done { "未完了に戻す" } else { "完了にする" })
                                >
                                    (if task.done { "☑" } else { "☐" })
                                </button>
                            </form>
                            <span class="description">(task.description.as_str())</span>
                            <form
                                method="post"
                                action="/tasks/delete"
                                @submit=$(async |e: Event| {
                                    e.prevent_default();
                                    remove_task(id).await;
                                    rev.increment();
                                })
                            >
                                <input type="hidden" name="id" value=(id)>
                                <button type="submit" class="link danger">"削除"</button>
                            </form>
                        </li>
                    }
                </ul>
            }
        </section>
    }
    .boxed())
}

/// 追加。検証エラーは `Err` にせず文言として返す (procedure の `Err` はブラウザ側で読めない)。
/// 成功は空文字列。
#[procedure("/_rpc/tasks/add")]
async fn add_task(cx: &Cx, description: String) -> Result<String> {
    let user = require_user_api(cx).await?;
    Ok(insert_task(cx, &user, description)
        .await?
        .err()
        .unwrap_or_default())
}

#[procedure("/_rpc/tasks/set-done")]
async fn set_done(cx: &Cx, id: i64, done: bool) -> Result<()> {
    let user = require_user_api(cx).await?;
    update_done(cx, &user, id, done).await
}

#[procedure("/_rpc/tasks/delete")]
async fn remove_task(cx: &Cx, id: i64) -> Result<()> {
    let user = require_user_api(cx).await?;
    delete_owned(cx, &user, id).await
}

// ---------------------------------------------------------------------------
// フォームの受け口 (JS 無し)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct ToggleForm {
    id: i64,
    /// 反転ではなく「こうしたい」値を送る (二重送信しても結果が変わらない)。
    done: bool,
}

#[route(POST "/tasks/toggle")]
async fn toggle_task(cx: &Cx, Form(input): Form<ToggleForm>) -> Result<SeeOther> {
    let user = require_user(cx).await?;
    update_done(cx, &user, input.id, input.done).await?;
    Ok(see_other("/tasks"))
}

#[derive(Debug, Deserialize)]
struct DeleteForm {
    id: i64,
}

#[route(POST "/tasks/delete")]
async fn delete_task(cx: &Cx, Form(input): Form<DeleteForm>) -> Result<SeeOther> {
    let user = require_user(cx).await?;
    delete_owned(cx, &user, input.id).await?;
    Ok(see_other("/tasks"))
}

async fn update_done(cx: &Cx, user: &AuthedUser, id: i64, done: bool) -> Result<()> {
    let mut db = db(cx);
    let mut task = owned(&mut db, user.id, id).await?;
    toasty::update!(task { done }).exec(&mut db).await?;
    Ok(())
}

async fn delete_owned(cx: &Cx, user: &AuthedUser, id: i64) -> Result<()> {
    let mut db = db(cx);
    let task = owned(&mut db, user.id, id).await?;
    task.delete().exec(&mut db).await?;
    Ok(())
}

/// 自分のタスクだけを引く。他人のタスクは 404。
async fn owned(db: &mut toasty::Db, user_id: i64, id: i64) -> Result<models::Task> {
    match tasks::owned_task(db, user_id, id).await {
        Ok(task) => Ok(task),
        Err(AppError::NotFound) => Err(not_found().into()),
        Err(e) => Err(e.into()),
    }
}

// ---------------------------------------------------------------------------
// その他
// ---------------------------------------------------------------------------

/// セッションを破棄して `/` へ。`Ok` で返すので tower-sessions が cookie を消せる。
#[route(POST "/sign-out")]
async fn sign_out(cx: &Cx) -> Result<SeeOther> {
    auth_session(cx)?
        .logout()
        .await
        .map_err(|e| Error::msg(e.to_string()))?;
    Ok(see_other("/"))
}

#[route(GET "/style.css")]
async fn stylesheet(cx: &Cx) -> Result<Css<&'static str>> {
    Ok(Css(STYLESHEET))
}

#[route(GET "/health")]
async fn health(cx: &Cx) -> Result<&'static str> {
    Ok("ok")
}

#[cfg(test)]
mod tests;
