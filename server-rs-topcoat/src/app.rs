//! 画面とルートの配線。見た目と操作は Next.js 版 (`nextjs/src/components/*`) にそろえる。
//!
//! - セッション・認証の層 (tower-sessions + axum-login) は server-rs-drizzle のものを `TowerLayer` で差し込む。
//! - GitHub OAuth (sign-in / callback) と dev-login は server-rs-drizzle の axum ルータを `TowerRoute` で載せる。
//! - タスクの読み書き (所有者での絞り込みを含む) は server-rs-drizzle の `tasks` の関数を呼ぶ。
//! - 画面とフォームの受け口だけをここで Topcoat の `#[page]` / `#[route]` / `#[shard]` /
//!   `#[procedure]` として書く。
//!
//! タスク一覧の更新:
//! - 追加・削除 (一覧の構造が変わる): `@submit` で送信を止めて procedure を呼び、shard を描き直す。
//!   shard は 1 つだけで入れ子にしない。JS が無ければ素のフォーム POST → 303 → GET。
//! - その場編集: Next.js 版と同じく入力が止まって 500ms 後に保存する。procedure を呼ぶだけで
//!   shard は描き直さない (編集中の入力欄のフォーカスや値に触らない)。JS が無ければ Enter で POST。

mod ui;

use serde::Deserialize;
use server_rs_drizzle::{
    Config,
    app::{AppState, auth_layer},
    auth::{AuthSession, AuthedUser, Backend},
    db::{Pool, PooledDb},
    error::AppError,
    tasks::{self, TaskPatch},
};
use topcoat::{
    Error, Result,
    asset::{Asset, AssetConfig, RouterBuilderAssetExt, asset},
    context::{Cx, context},
    router::{
        Body, Next, Router, Slot, StatusCode,
        content::Form,
        error::{SeeOther, not_found, see_other, unauthorized},
        layer, layout, page,
        request::extensions,
        response::{IntoResponse, Response},
        route,
        tower::{TowerLayer, TowerRoute},
    },
    runtime::{Event, RuntimeLayer, procedure, shard, signal},
    view::{View, ViewExt, component, view},
};

use ui::{BUTTON, INPUT, hero_icon, sekirei_icon};

/// scripts/tailwind.sh が生成してコミットしたもの。ビルドに Tailwind は要らない。
pub(crate) const TAILWIND_CSS: Asset = asset!("assets/tailwind.css");
/// テーマ (ダークモード) とメニューの開閉。
pub(crate) const APP_JS: Asset = asset!("assets/app.js");
/// nextjs/src/app/icon.ico と同じもの。
pub(crate) const ICON: Asset = asset!("assets/icon.ico");

pub fn router(db: Pool, config: &Config, assets: AssetConfig) -> anyhow::Result<Router> {
    let backend = Backend::new(db.clone(), config)?;
    // /api/auth/sign-in/github, /api/auth/callback/github (dev-tools なら /api/auth/dev-login も)。
    let oauth = server_rs_drizzle::auth::browser_router().with_state(AppState {
        db: db.clone(),
        backend: backend.clone(),
    });
    let auth = auth_layer(db.clone(), config, backend);

    Ok(Router::builder()
        // 接続プールはアプリ全体で 1 つ。ハンドラは `db(cx)` で 1 接続を借りる。
        .with(db)
        // パス無しの層は最も外側に入る (登録順)。ここで Session / AuthSession が extensions に載る。
        .layer(TowerLayer::new(auth))
        // shard の再描画・ページの再実行を受ける。アプリの層より後に登録する。
        .layer(RuntimeLayer::new())
        .layer(render_errors)
        // ランタイム (topcoat.js) と CSS / JS / アイコンの配信。`topcoat asset bundle` の出力を読む。
        .assets(assets)
        .layout(root_layout)
        .page(home)
        .page(tasks_page)
        .page(create_task)
        .page(edit_task)
        .route(delete_task)
        .route(sign_out)
        .route(task_board)
        .route(add_task)
        .route(update_task)
        .route(remove_task)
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

/// プールから 1 接続を借りる (ハンドラを抜けると返る)。
async fn db(cx: &Cx) -> Result<PooledDb> {
    Ok(context::<Pool>(cx).get().await?)
}

// ---------------------------------------------------------------------------
// レイアウトと画面
// ---------------------------------------------------------------------------

/// `app/layout.tsx` + `components/Header.tsx`。
#[layout("/")]
async fn root_layout(cx: &Cx, slot: Slot<'_>) -> Result<impl View> {
    let user = current_user(cx).await?;
    Ok(view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                <meta charset="utf-8">
                <meta name="viewport" content="width=device-width, initial-scale=1">
                <title>"Sekirei Todo"</title>
                <meta name="description" content="セキレイが尻尾を振るTo-Doアプリ">
                <link rel="icon" href=(ICON)>
                <link rel="stylesheet" href=(TAILWIND_CSS)>
                // 描画前に dark クラスを付ける (ちらつかないよう同期で読む)。
                <script src=(APP_JS)></script>
                topcoat::runtime::script()
            </head>
            <body class="bg-slate-200 dark:bg-slate-800 flex flex-col min-h-dvh antialiased">
                <div class="flex flex-row h-12 px-2 items-center dark:bg-slate-900">
                    if let Some(user) = &user {
                        <div class="ms-auto mr-4">"Welcome: " (user.name.as_str())</div>
                        <form method="post" action="/sign-out">
                            <button type="submit" class=(format!("{BUTTON} flex flex-row items-center"))>
                                "SignOut"
                                hero_icon(d: ui::ARROW_RIGHT_START_ON_RECTANGLE, class: "size-6")
                            </button>
                        </form>
                    }
                </div>
                (slot)
            </body>
        </html>
    })
}

/// `app/page.tsx`。ログイン済みなら `/tasks` へ (Next.js 版の proxy.ts と同じ)。
#[page("/")]
async fn home(cx: &Cx) -> Result<impl View> {
    if current_user(cx).await?.is_some() {
        return Err(see_other("/tasks").into());
    }
    Ok(view! {
        <div class="self-center flex flex-col">
            sekirei_icon(class: "self-center my-2")
            <div class="self-center items-center text-pretty mx-5">
                <span>" Sekirei Todoは、シンプルなTodoアプリです "</span>
                <span>" Githubアカウントで認証を行って使用できます "</span>
                <div class="my-2"></div>
                <div>"Sekirei Todo is a simple to-do list with a cute tail-swagger."</div>
                <div>"You can login to manage tasks by your Github account!"</div>
            </div>
            // SignInButton: Next.js 版はボタンの onClick で遷移する。ここでは同じ見た目のリンク。
            <a
                href="/api/auth/sign-in/github"
                class=(format!("{BUTTON} mt-2 p-2 flex flex-row self-center"))
            >
                "Sign-in by Github"
                hero_icon(d: ui::ARROW_LEFT_END_ON_RECTANGLE, class: "size-6 ml-2")
            </a>
        </div>
    })
}

/// `app/tasks/page.tsx`。
#[page("/tasks")]
async fn tasks_page(cx: &Cx) -> Result<impl View> {
    require_user(cx).await?;
    Ok(view! {
        tasks_main(initial_draft: String::new(), initial_message: String::new())
    })
}

#[component]
async fn tasks_main(cx: &Cx, initial_draft: String, initial_message: String) -> Result<impl View> {
    Ok(view! {
        <main class="w-full flex-1 flex flex-col items-center p-6 gap-6 md:p-24 overflow-y-auto">
            sekirei_icon()
            <div class="flex flex-col gap-6 w-full md:w-[60%]">
                task_board(initial_draft: initial_draft, initial_message: initial_message)
            </div>
        </main>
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
            tasks_main(initial_draft: input.description, initial_message: message)
        });
    }
    Err(see_other("/tasks").into())
}

#[derive(Debug, Deserialize)]
struct EditForm {
    id: i64,
    description: String,
}

/// その場編集の受け口 (JS 無し。入力欄で Enter)。文字数違反は 422 で一覧ごと描き直す。
#[page(POST "/tasks/update")]
async fn edit_task(cx: &Cx, Form(input): Form<EditForm>) -> Result<impl View> {
    let user = require_user(cx).await?;
    if let Err(message) = save_description(cx, &user, input.id, input.description).await? {
        return Ok(view! {
            (StatusCode::UNPROCESSABLE_ENTITY)
            tasks_main(initial_draft: String::new(), initial_message: message)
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
    let db = db(cx).await?;
    tasks::insert_task(&db, user.id, description).await?;
    Ok(Ok(()))
}

/// 検証して本文を書き換える。戻り値の意味は [`insert_task`] と同じ。
async fn save_description(
    cx: &Cx,
    user: &AuthedUser,
    id: i64,
    description: String,
) -> Result<std::result::Result<(), String>> {
    if let Err(e) = tasks::validate_description(&description) {
        return Ok(Err(e.to_string()));
    }
    let db = db(cx).await?;
    let patch = TaskPatch {
        description: Some(description),
        done: None,
    };
    not_found_if_not_owned(tasks::update_owned(&db, user.id, id, patch).await)?;
    Ok(Ok(()))
}

// ---------------------------------------------------------------------------
// 一覧の shard と、それを動かす procedure
// ---------------------------------------------------------------------------

/// `components/TaskList.tsx` + `<hr>` + `components/TaskInput.tsx`。
/// ブラウザでは `rev` / `message` が変わるたびにこの shard だけがサーバで描き直される。
///
/// shard の endpoint にはページの guard が効かないので、ここでもログインを確かめる。
#[shard("/_shard/tasks")]
async fn task_board(cx: &Cx, initial_draft: String, initial_message: String) -> Result<impl View> {
    let Some(user) = current_user(cx).await? else {
        return Ok(view! {
            <div class="ms-auto">"ログインが切れました。" <a href="/">"トップへ"</a></div>
        }
        .boxed());
    };

    // 追加・削除のたびに 1 増やす。サーバで読む (= 依存にする) ので、増えると shard が再描画される。
    let rev = signal(cx, || 0usize);
    let _ = rev.get();
    // 入力欄の下に出す文言 ("task added!" か検証エラー)。サーバで読むので、変わると再描画される。
    let message = signal(cx, || initial_message.clone());
    let shown = message.get();
    // 入力中の文字列。ブラウザ側だけで同期し、サーバでは追跡しない (打鍵ごとに再描画しない)。
    let draft = signal(cx, || initial_draft.clone());

    let items = tasks::list_for_user(&*db(cx).await?, user.id).await?;

    Ok(view! {
        <div class="text-lg flex flex-col gap-3">
            for task in &items {
                let id = task.id;
                // TaskItem
                <div
                    id=(format!("task-{id}"))
                    class="flex flex-row items-center gap-3 p-2 border border-slate-300 rounded-md"
                >
                    <form
                        method="post"
                        action="/tasks/update"
                        class="w-full"
                        // JS があれば Enter で再読み込みしない (保存は下の task-save が受け持つ)。
                        @submit=$(|e: Event| e.prevent_default())
                    >
                        <input type="hidden" name="id" value=(id)>
                        <input
                            type="text"
                            name="description"
                            value=(task.description.as_str())
                            class=(INPUT)
                            // Next.js 版の useDebouncedCallback(500ms) と同じ。入力が止まったら
                            // task-save を投げ、それを受けて procedure で保存する (shard は描き直さない)。
                            oninput="clearTimeout(this.sekireiSave); this.sekireiSave = setTimeout(() => this.dispatchEvent(new Event('task-save')), 500)"
                            @task-save=$(async |e: Event| {
                                update_task(id, e.target.value).await;
                            })
                        >
                    </form>
                    // TaskItemMenu: Headless UI の Menu の代わりに <details>。閉じ方は assets/app.js。
                    <details data-menu="" class="relative ms-auto">
                        <summary class="ms-auto outline-none border-none list-none cursor-pointer [&::-webkit-details-marker]:hidden">
                            hero_icon(d: ui::ELLIPSIS_VERTICAL, class: "size-4")
                        </summary>
                        <div class="absolute right-0 top-full z-10 w-fit whitespace-nowrap origin-top-left rounded-xl border border-white/5 bg-white/5 transition duration-100 ease-out p-2">
                            // DeleteTaskButton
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
                                <button
                                    type="submit"
                                    class=(format!("{BUTTON} border-none flex flex-row gap-3 items-center p-1"))
                                >
                                    hero_icon(d: ui::TRASH, class: "size-4 stroke-red-500")
                                    "Delete task"
                                </button>
                            </form>
                        </div>
                    </details>
                </div>
            }
        </div>
        <hr class="border-slate-200 dark:border-slate-500">
        // TaskInput
        <form
            method="post"
            action="/tasks"
            class="flex flex-row items-center gap-3 p-2 border border-slate-300 rounded-md"
            @submit=$(async |e: Event| {
                e.prevent_default();
                let error = add_task(draft.get()).await;
                draft.set(if error.is_empty() { "".to_owned() } else { draft.get() });
                message.set(if error.is_empty() { "task added!".to_owned() } else { error });
                rev.increment();
            })
        >
            <input
                type="text"
                name="description"
                placeholder="New task..."
                required=(true)
                autofocus=(true)
                autocomplete="off"
                class=(INPUT)
                :value=$(draft.get())
                @input=$(|e: Event| draft.set(e.target.value))
            >
        </form>
        if !shown.is_empty() {
            <div class="ms-auto">(shown.as_str())</div>
        }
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

/// その場編集の保存。戻り値は [`add_task`] と同じ (画面には出さない。Next.js 版も出さない)。
#[procedure("/_rpc/tasks/update")]
async fn update_task(cx: &Cx, id: i64, description: String) -> Result<String> {
    let user = require_user_api(cx).await?;
    Ok(save_description(cx, &user, id, description)
        .await?
        .err()
        .unwrap_or_default())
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
struct DeleteForm {
    id: i64,
}

#[route(POST "/tasks/delete")]
async fn delete_task(cx: &Cx, Form(input): Form<DeleteForm>) -> Result<SeeOther> {
    let user = require_user(cx).await?;
    delete_owned(cx, &user, input.id).await?;
    Ok(see_other("/tasks"))
}

async fn delete_owned(cx: &Cx, user: &AuthedUser, id: i64) -> Result<()> {
    let db = db(cx).await?;
    not_found_if_not_owned(tasks::delete_owned(&db, user.id, id).await)
}

/// 他人のタスク・存在しないタスク ([`AppError::NotFound`]) を Topcoat の 404 にする。
fn not_found_if_not_owned<T>(result: std::result::Result<T, AppError>) -> Result<T> {
    match result {
        Ok(value) => Ok(value),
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

#[route(GET "/health")]
async fn health(cx: &Cx) -> Result<&'static str> {
    Ok("ok")
}

#[cfg(test)]
mod tests;
