use axum::{Router, routing::get};
use axum_login::{AuthManagerLayer, AuthManagerLayerBuilder};
use time::Duration;
use tower_sessions::{Expiry, SessionManagerLayer, cookie::SameSite};
use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;

use crate::{
    auth::{self, Backend},
    config::Config,
    db::Pool,
    session_store::DrizzleSessionStore,
    tasks,
};

#[derive(Clone)]
pub struct AppState {
    pub db: Pool,
    pub backend: Backend,
}

#[derive(OpenApi)]
#[openapi(info(title = "sekirei-todo API", version = "0.1.0"))]
struct ApiDoc;

/// OpenAPI に載るルートの集合。`server-rs openapi` もここから spec を作るので、
/// 実際に配線されるルートと spec がずれない。
fn api_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::with_openapi(ApiDoc::openapi())
        .merge(tasks::router())
        .merge(auth::api_router())
}

/// DB に繋がずに OpenAPI spec だけを出す (TS 型生成用)。
pub fn openapi() -> utoipa::openapi::OpenApi {
    api_routes().into_openapi()
}

/// セッション cookie 名。https の公開オリジンでは `__Host-` 接頭辞
/// (Secure 必須・Domain 不可・Path=/) を付ける。dev (http) では付けられない。
pub fn session_cookie_name(config: &Config) -> &'static str {
    if config.is_https() {
        "__Host-sekirei.sid"
    } else {
        "sekirei.sid"
    }
}

/// セッション (tower-sessions) と認証 (axum-login) の層。cookie の属性はここで決まる。
/// server-rs-topcoat も同じ層を tower 経由で使う (cookie の振る舞いを 1 箇所に保つ)。
pub fn auth_layer(
    db: Pool,
    config: &Config,
    backend: Backend,
) -> AuthManagerLayer<Backend, DrizzleSessionStore> {
    let session_layer = SessionManagerLayer::new(DrizzleSessionStore::new(db))
        .with_name(session_cookie_name(config))
        .with_secure(config.is_https())
        .with_http_only(true)
        // OAuth の callback (GitHub からのトップレベル GET) で cookie が送られる必要がある。
        .with_same_site(SameSite::Lax)
        .with_expiry(Expiry::OnInactivity(Duration::days(30)));
    AuthManagerLayerBuilder::new(backend, session_layer).build()
}

pub fn build(db: Pool, config: &Config) -> anyhow::Result<Router> {
    let backend = Backend::new(db.clone(), config)?;
    let state = AppState {
        db: db.clone(),
        backend: backend.clone(),
    };
    let auth_layer = auth_layer(db, config, backend);

    let (api, _spec) = api_routes().split_for_parts();
    Ok(Router::new()
        .merge(api)
        .merge(auth::browser_router())
        .route("/health", get(|| async { "ok" }))
        .layer(auth_layer)
        .with_state(state))
}
