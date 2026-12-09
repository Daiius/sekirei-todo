//! ルータ全体を通すテスト。外部 DB は使わず、Toasty の SQLite (メモリ上) にモデルから
//! スキーマを作る (Postgres の CHECK 制約などは無いが、ここではアプリ側の検査を見る)。
//! ログイン済みの状態は server-rs の dev-login (dev-dependencies で dev-tools を有効化) で作る。

use topcoat::{
    asset::{AssetConfig, MANIFEST_VERSION, Manifest, ManifestEntry},
    router::{
        Body, Router, StatusCode,
        header::{CONTENT_TYPE, COOKIE, LOCATION, SET_COOKIE},
        request::Request,
        response::Response,
        to_bytes,
    },
};

use super::*;

const PUBLIC_ORIGIN: &str = "http://localhost:3200";

async fn test_db() -> toasty::Db {
    let mut builder = toasty::Db::builder();
    builder.models(toasty::models!(
        models::User,
        models::Account,
        models::Session,
        models::Task
    ));
    // メモリ上の SQLite は接続ごとに別の DB になるので、プールを 1 本にする。
    builder.max_pool_size(1);
    let db = builder.connect("sqlite::memory:").await.unwrap();
    db.push_schema().await.unwrap();
    db
}

/// 実バンドルの代わりに、宣言したアセットを外部 URL に向けた設定。
fn test_assets() -> AssetConfig {
    let entry = |asset: topcoat::asset::Asset, file: &str| ManifestEntry {
        id: asset.id(),
        file: file.into(),
        hash: String::new(),
        content_type: String::new(),
    };
    AssetConfig::hosted_at(
        "https://assets.test",
        Manifest {
            version: MANIFEST_VERSION,
            assets: vec![
                entry(topcoat::runtime::SCRIPT, "topcoat.js"),
                entry(TAILWIND_CSS, "tailwind.css"),
                entry(APP_JS, "app.js"),
                entry(ICON, "icon.ico"),
            ],
        },
    )
}

async fn test_router() -> Router {
    test_router_with_db().await.0
}

async fn test_router_with_db() -> (Router, toasty::Db) {
    let config = Config {
        database_url: String::new(),
        public_origin: PUBLIC_ORIGIN.into(),
        github_client_id: "test".into(),
        github_client_secret: "test".into(),
        port: 0,
    };
    let db = test_db().await;
    (router(db.clone(), &config, test_assets()).unwrap(), db)
}

async fn send(router: &Router, request: Request) -> (Response, String) {
    let response = router.handle(request).await;
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, usize::MAX).await.unwrap();
    (
        Response::from_parts(parts, Body::empty()),
        String::from_utf8(bytes.to_vec()).unwrap(),
    )
}

fn get(path: &str, cookie: Option<&str>) -> Request {
    let mut request = Request::builder().uri(path);
    if let Some(cookie) = cookie {
        request = request.header(COOKIE, cookie);
    }
    request.body(Body::empty()).unwrap()
}

/// ブラウザの同一オリジンのフォーム送信と同じヘッダで POST する。
fn post(path: &str, content_type: &str, body: String, cookie: Option<&str>) -> Request {
    let mut request = Request::builder()
        .method("POST")
        .uri(path)
        .header(CONTENT_TYPE, content_type)
        .header("sec-fetch-site", "same-origin");
    if let Some(cookie) = cookie {
        request = request.header(COOKIE, cookie);
    }
    request.body(Body::from(body)).unwrap()
}

fn form(path: &str, body: &str, cookie: &str) -> Request {
    post(
        path,
        "application/x-www-form-urlencoded",
        body.to_owned(),
        Some(cookie),
    )
}

fn location(response: &Response) -> &str {
    response.headers()[LOCATION].to_str().unwrap()
}

/// dev-login を踏んで、セッション cookie (`name=value`) を返す。
async fn login(router: &Router) -> String {
    let (response, _) = send(router, get("/api/auth/dev-login", None)).await;
    assert!(response.status().is_redirection(), "{response:?}");
    assert_eq!(location(&response), "/tasks");
    let set_cookie = response.headers()[SET_COOKIE].to_str().unwrap();
    // server-rs と同じ cookie (http なので `__Host-` 無し)。
    assert!(set_cookie.starts_with("sekirei.sid="), "{set_cookie}");
    assert!(set_cookie.contains("HttpOnly"), "{set_cookie}");
    assert!(set_cookie.contains("SameSite=Lax"), "{set_cookie}");
    set_cookie.split(';').next().unwrap().to_owned()
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// `<li id="task-N" ...>` の id を文書順に拾う。
fn task_ids(html: &str) -> Vec<i64> {
    html.match_indices("id=\"task-")
        .map(|(at, m)| {
            let rest = &html[at + m.len()..];
            rest[..rest.find('"').unwrap()].parse().unwrap()
        })
        .collect()
}

#[tokio::test]
async fn signed_out_home_links_to_github_and_loads_the_runtime() {
    let router = test_router().await;
    let (response, html) = send(&router, get("/", None)).await;
    assert_eq!(response.status(), StatusCode::OK, "{html}");
    assert!(html.contains("Sign-in by Github"), "{html}");
    assert!(html.contains("href=\"/api/auth/sign-in/github\""), "{html}");
    for file in ["topcoat.js", "tailwind.css", "app.js", "icon.ico"] {
        assert!(
            html.contains(&format!("https://assets.test/{file}")),
            "{file}: {html}"
        );
    }
    assert!(html.contains("animate-tail-wag"), "{html}");
    assert!(!html.contains("Welcome:"), "{html}");
    // 未ログインではセッションを作らない (DB にも cookie にも書かない)。
    assert!(response.headers().get(SET_COOKIE).is_none());
}

#[tokio::test]
async fn tasks_redirects_to_home_when_signed_out() {
    let router = test_router().await;
    let (response, _) = send(&router, get("/tasks", None)).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), "/");

    let (response, _) = send(
        &router,
        post(
            "/tasks",
            "application/x-www-form-urlencoded",
            "description=x".into(),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), "/");
}

#[tokio::test]
async fn signed_in_home_redirects_to_tasks() {
    let router = test_router().await;
    let cookie = login(&router).await;
    // Next.js 版の proxy.ts と同じく、ログイン済みで `/` を開くと `/tasks` へ。
    let (response, _) = send(&router, get("/", Some(&cookie))).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), "/tasks");

    let (_, html) = send(&router, get("/tasks", Some(&cookie))).await;
    assert!(html.contains("Welcome: Dev User"), "{html}");
    assert!(html.contains("SignOut"), "{html}");
    assert!(html.contains("placeholder=\"New task...\""), "{html}");
}

/// JS 無しの経路: フォーム POST → 303 → GET で追加・編集・削除が一巡する。
#[tokio::test]
async fn form_posts_add_edit_and_delete() {
    let router = test_router().await;
    let cookie = login(&router).await;

    let (_, html) = send(&router, get("/tasks", Some(&cookie))).await;
    assert!(task_ids(&html).is_empty(), "{html}");

    for d in ["一つ目", "二つ目"] {
        let (response, _) = send(
            &router,
            form("/tasks", &format!("description={}", encode(d)), &cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(location(&response), "/tasks");
    }
    let (_, html) = send(&router, get("/tasks", Some(&cookie))).await;
    let ids = task_ids(&html);
    assert_eq!(ids.len(), 2, "{html}");
    // 作成順。
    assert!(html.find("一つ目").unwrap() < html.find("二つ目").unwrap());

    let (response, _) = send(
        &router,
        form(
            "/tasks/update",
            &format!("id={}&description={}", ids[0], encode("書き換え")),
            &cookie,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let (_, html) = send(&router, get("/tasks", Some(&cookie))).await;
    assert!(html.contains("value=\"書き換え\""), "{html}");
    assert!(!html.contains("一つ目"), "{html}");
    assert_eq!(task_ids(&html), ids, "並びは変わらない: {html}");

    let (response, _) = send(
        &router,
        form("/tasks/delete", &format!("id={}", ids[1]), &cookie),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let (_, html) = send(&router, get("/tasks", Some(&cookie))).await;
    assert_eq!(task_ids(&html), vec![ids[0]], "{html}");
}

/// 512 文字 (日本語) は通り、513 文字は 422 で同じ画面に入力を残してエラーを出す。
#[tokio::test]
async fn description_length_is_counted_in_chars() {
    let router = test_router().await;
    let cookie = login(&router).await;

    let ok = "あ".repeat(512);
    let (response, _) = send(
        &router,
        form("/tasks", &format!("description={}", encode(&ok)), &cookie),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);

    let too_long = "い".repeat(513);
    let (response, html) = send(
        &router,
        form(
            "/tasks",
            &format!("description={}", encode(&too_long)),
            &cookie,
        ),
    )
    .await;
    assert_eq!(
        response.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "{html}"
    );
    assert!(html.contains("description は 1〜512 文字"), "{html}");
    assert!(html.contains(&too_long), "入力が残る: {html}");

    let (response, html) = send(&router, form("/tasks", "description=", &cookie)).await;
    assert_eq!(
        response.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "{html}"
    );
}

/// JS ありの経路: procedure は検証エラーを文言で返し、成功は空文字列。
#[tokio::test]
async fn add_procedure_returns_the_validation_message() {
    let router = test_router().await;
    let cookie = login(&router).await;

    let call = |body: String| post("/_rpc/tasks/add", "application/json", body, Some(&cookie));
    let (response, body) = send(&router, call(r#"["手続きから"]"#.into())).await;
    assert_eq!(response.status(), StatusCode::OK, "{body}");
    assert_eq!(body, r#""""#);

    let too_long = "う".repeat(513);
    let (response, body) = send(&router, call(format!(r#"["{too_long}"]"#))).await;
    assert_eq!(response.status(), StatusCode::OK, "{body}");
    assert!(body.contains("description は 1〜512 文字"), "{body}");

    let (_, html) = send(&router, get("/tasks", Some(&cookie))).await;
    let ids = task_ids(&html);
    assert_eq!(ids.len(), 1, "{html}");
    assert!(html.contains("手続きから"), "{html}");

    // その場編集の procedure。i64 はランタイムの直列化形式で送る。
    let id = ids[0];
    let update = |text: &str| {
        post(
            "/_rpc/tasks/update",
            "application/json",
            format!(r#"[{{"t":"i64","bits":64,"v":"{id}"}},"{text}"]"#),
            Some(&cookie),
        )
    };
    let (response, body) = send(&router, update("編集後")).await;
    assert_eq!(response.status(), StatusCode::OK, "{body}");
    assert_eq!(body, r#""""#);
    let (_, body) = send(&router, update(&too_long)).await;
    assert!(body.contains("description は 1〜512 文字"), "{body}");
    let (_, html) = send(&router, get("/tasks", Some(&cookie))).await;
    assert!(
        html.contains("value=\"編集後\""),
        "長すぎる編集は保存しない: {html}"
    );
}

#[tokio::test]
async fn procedures_reject_signed_out_callers() {
    let router = test_router().await;
    let (response, _) = send(
        &router,
        post(
            "/_rpc/tasks/add",
            "application/json",
            r#"["x"]"#.into(),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

/// 他人のタスクは 404 で、触れない。
#[tokio::test]
async fn other_users_tasks_are_not_found() {
    let (router, db) = test_router_with_db().await;
    let cookie = login(&router).await;

    let other = server_rs::auth::upsert_user(&db, "github", "42", "Other".into(), None)
        .await
        .unwrap();
    let mut conn = db.clone();
    let task = toasty::create!(models::Task {
        user_id: other.id,
        description: "theirs".to_owned()
    })
    .exec(&mut conn)
    .await
    .unwrap();

    let (response, _) = send(
        &router,
        form(
            "/tasks/update",
            &format!("id={}&description=mine", task.id),
            &cookie,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let (response, _) = send(
        &router,
        form("/tasks/delete", &format!("id={}", task.id), &cookie),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let (_, html) = send(&router, get("/tasks", Some(&cookie))).await;
    assert!(!html.contains("theirs"), "{html}");
    let still = models::Task::get_by_id(&mut conn, &task.id).await.unwrap();
    assert_eq!(still.description, "theirs");
}

/// 別オリジンからの状態変更は Topcoat の OriginPolicy が 403 で弾く (CSRF 対策)。
#[tokio::test]
async fn cross_site_posts_are_forbidden() {
    let router = test_router().await;
    let cookie = login(&router).await;
    let request = Request::builder()
        .method("POST")
        .uri("/sign-out")
        .header(COOKIE, &cookie)
        .header("sec-fetch-site", "cross-site")
        .body(Body::empty())
        .unwrap();
    let (response, _) = send(&router, request).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn sign_out_clears_the_session() {
    let router = test_router().await;
    let cookie = login(&router).await;
    let (response, _) = send(&router, form("/sign-out", "", &cookie)).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), "/");
    let set_cookie = response.headers()[SET_COOKIE].to_str().unwrap();
    assert!(set_cookie.contains("Max-Age=0"), "{set_cookie}");

    let (response, _) = send(&router, get("/tasks", Some(&cookie))).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
}

/// shard の再描画 (ブラウザが signal の変化で送る POST) は一覧の HTML 片だけを返す。
#[tokio::test]
async fn shard_rerender_returns_only_the_board() {
    let router = test_router().await;
    let cookie = login(&router).await;
    send(&router, form("/tasks", "description=shard", &cookie)).await;

    let rerender = |cookie: Option<&str>| {
        post(
            "/_shard/tasks",
            "application/json",
            r#"{"args":["",""]}"#.into(),
            cookie,
        )
    };
    let (response, html) = send(&router, rerender(Some(&cookie))).await;
    assert_eq!(response.status(), StatusCode::OK, "{html}");
    assert!(html.contains("value=\"shard\""), "{html}");
    assert!(html.contains("New task..."), "{html}");
    assert!(!html.contains("<html"), "ページ全体ではない: {html}");

    // shard の endpoint にはページの guard が効かない。shard 自身が未ログインを扱う。
    let (response, html) = send(&router, rerender(None)).await;
    assert_eq!(response.status(), StatusCode::OK, "{html}");
    assert!(html.contains("ログインが切れました"), "{html}");
    assert!(!html.contains("value=\"shard\""), "{html}");
}
