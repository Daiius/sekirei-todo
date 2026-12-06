//! 認証: GitHub OAuth (authorization code + state + PKCE) と axum-login によるセッション。
//!
//! ルートのパスは better-auth 時代と揃えてある (`/api/auth/callback/github`) ので、
//! GitHub 側の OAuth App の callback URL は変更不要。

use axum::{
    Json, Router,
    extract::{FromRequestParts, Query, State},
    http::{StatusCode, header, request::Parts},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use axum_login::{AuthUser, AuthnBackend, UserId};
use drizzle::core::expr::{and, eq};
use drizzle::error::DrizzleError;
use drizzle::postgres::TransactionConfig;
use drizzle::postgres::prelude::*;
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointNotSet, EndpointSet,
    PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, TokenResponse, TokenUrl,
    basic::BasicClient,
};
use rand::{Rng, distr::Alphanumeric};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use tower_sessions::Session;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    app::AppState,
    config::Config,
    db::{Db, Pool, PoolError},
    error::{AppError, AppResult, ErrorBody},
    schema::{
        InsertAccounts, InsertUsers, Schema, SelectUsers, UpdateUsers, Users, users_returning,
    },
};

const CSRF_STATE_KEY: &str = "oauth.github.state";
const PKCE_VERIFIER_KEY: &str = "oauth.github.pkce";
const GITHUB: &str = "github";
/// ログイン後の遷移先。callbackURL をクエリで受け取らない (オープンリダイレクトを作らない)。
const AFTER_LOGIN: &str = "/tasks";

// ---------------------------------------------------------------------------
// axum-login backend
// ---------------------------------------------------------------------------

/// セッションに載せるユーザ。エンティティの Model そのものではなく、必要な列だけを持つ。
#[derive(Clone, Serialize, Deserialize)]
pub struct AuthedUser {
    pub id: i64,
    pub name: String,
    pub image: Option<String>,
    auth_hash: String,
}

impl std::fmt::Debug for AuthedUser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthedUser")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl From<SelectUsers> for AuthedUser {
    fn from(u: SelectUsers) -> Self {
        Self {
            id: u.id,
            name: u.name,
            image: u.image,
            auth_hash: u.auth_hash,
        }
    }
}

impl AuthUser for AuthedUser {
    type Id = i64;

    fn id(&self) -> i64 {
        self.id
    }

    fn session_auth_hash(&self) -> &[u8] {
        self.auth_hash.as_bytes()
    }
}

#[derive(Debug, Clone)]
pub struct Credentials {
    pub code: String,
    pub old_state: String,
    pub new_state: String,
    pub pkce_verifier: String,
}

#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error(transparent)]
    Db(#[from] DrizzleError),
    #[error(transparent)]
    Pool(#[from] PoolError),
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error("oauth token exchange: {0}")]
    OAuth(String),
}

type GithubClient =
    BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;

#[derive(Clone)]
pub struct Backend {
    db: Pool,
    github: GithubClient,
    http: reqwest::Client,
}

impl Backend {
    pub fn new(db: Pool, config: &Config) -> anyhow::Result<Self> {
        let github = BasicClient::new(ClientId::new(config.github_client_id.clone()))
            .set_client_secret(ClientSecret::new(config.github_client_secret.clone()))
            .set_auth_uri(AuthUrl::new(
                "https://github.com/login/oauth/authorize".into(),
            )?)
            .set_token_uri(TokenUrl::new(
                "https://github.com/login/oauth/access_token".into(),
            )?)
            .set_redirect_uri(RedirectUrl::new(format!(
                "{}/api/auth/callback/github",
                config.public_origin
            ))?);
        let http = reqwest::Client::builder()
            // リダイレクトを追うと SSRF の踏み台になりうるので無効化する。
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("sekirei-todo")
            .build()?;
        Ok(Self { db, github, http })
    }
}

#[derive(Debug, Deserialize)]
struct GithubUser {
    id: i64,
    login: String,
    name: Option<String>,
    avatar_url: Option<String>,
}

impl AuthnBackend for Backend {
    type User = AuthedUser;
    type Credentials = Credentials;
    type Error = BackendError;

    async fn authenticate(&self, creds: Credentials) -> Result<Option<AuthedUser>, BackendError> {
        // state の一致 (定数時間比較)。不一致は「認証失敗」で、エラーではない。
        if !ct_eq(creds.old_state.as_bytes(), creds.new_state.as_bytes()) {
            return Ok(None);
        }

        let token = self
            .github
            .exchange_code(AuthorizationCode::new(creds.code))
            .set_pkce_verifier(PkceCodeVerifier::new(creds.pkce_verifier))
            .request_async(&self.http)
            .await
            .map_err(|e| BackendError::OAuth(e.to_string()))?;

        let gh: GithubUser = self
            .http
            .get("https://api.github.com/user")
            .bearer_auth(token.access_token().secret())
            .header(header::ACCEPT, "application/vnd.github+json")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        // アクセストークンは以後使わないので保存しない (漏れて困るものを持たない)。

        let name = gh.name.filter(|n| !n.is_empty()).unwrap_or(gh.login);
        let mut db = self.db.get().await?;
        let user = upsert_user(&mut db, GITHUB, &gh.id.to_string(), name, gh.avatar_url).await?;
        Ok(Some(user.into()))
    }

    async fn get_user(&self, id: &UserId<Self>) -> Result<Option<AuthedUser>, BackendError> {
        let db = self.db.get().await?;
        let Schema { users, .. } = Schema::new();
        let user: Option<SelectUsers> = db
            .select(())
            .from(users)
            .r#where(eq(users.id, *id))
            .get()
            .await?;
        Ok(user.map(Into::into))
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// (provider, provider_account_id) で user を引き、無ければ user + account を作る。
/// 既存なら表示名とアイコンだけ IdP の最新値に更新する。
pub async fn upsert_user(
    db: &mut Db,
    provider: &str,
    provider_account_id: &str,
    name: String,
    image: Option<String>,
) -> Result<SelectUsers, DrizzleError> {
    let Schema {
        users, accounts, ..
    } = Schema::new();
    // users ⋈ accounts を 1 本の SELECT で引く (accounts の一意 index に当たる)。
    // 結合の ON は FK (`references = Users::id`) から組み立てられる。
    let existing: Option<SelectUsers> = db
        .select(UserRow::Select)
        .from(users)
        .inner_join(accounts)
        .r#where(and(
            eq(accounts.provider, provider),
            eq(accounts.provider_account_id, provider_account_id),
        ))
        .get()
        .await?
        .map(|r: UserRow| r.into());
    if let Some(user) = existing {
        if user.name == name && user.image == image {
            return Ok(user);
        }
        // updated_at を UPDATE で自動更新する仕組みは無いので、ここで入れる。
        let set = UpdateUsers::default()
            .with_name(name)
            .with_updated_at(OffsetDateTime::now_utc());
        // ⚠ with_<nullable 列>() は Option を受け取らない (INSERT 側は受け取って None を「省略」にする)。
        // NULL にするには PostgresUpdateValue::Null を明示する。
        let set = match image {
            Some(image) => set.with_image(image),
            None => set.with_image(PostgresUpdateValue::Null),
        };
        let updated: Option<SelectUsers> = db
            .update(users)
            .set(set)
            .r#where(eq(users.id, user.id))
            .returning(users_returning(users))
            .get()
            .await?;
        // 読んでから更新までの間に user が消された場合。
        return updated.ok_or_else(|| DrizzleError::NotFound);
    }
    // user と account は 1 トランザクションで入れる。同時ログインで
    // (provider, provider_account_id) の一意制約に当たった場合は丸ごとロールバックされ、
    // エラーとして返る (Toasty 版・SeaORM 版と同じ扱い)。
    let auth_hash = random_token(32);
    db.transaction(TransactionConfig::default(), async |tx| {
        let user: SelectUsers = tx
            .insert(users)
            .value(InsertUsers::new(name, auth_hash).with_image(image))
            .returning(users_returning(users))
            .get()
            .await?
            .ok_or(DrizzleError::NotFound)?;
        tx.insert(accounts)
            .value(InsertAccounts::new(user.id, provider, provider_account_id))
            .execute()
            .await?;
        Ok(user)
    })
    .await
}

/// users ⋈ accounts から users の列だけを受け取る行。
#[derive(PostgresFromRow)]
#[from(Users)]
struct UserRow {
    id: i64,
    name: String,
    image: Option<String>,
    auth_hash: String,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

impl From<UserRow> for SelectUsers {
    fn from(r: UserRow) -> Self {
        Self {
            id: r.id,
            name: r.name,
            image: r.image,
            auth_hash: r.auth_hash,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

fn random_token(len: usize) -> String {
    rand::rng()
        .sample_iter(&Alphanumeric)
        .take(len)
        .map(char::from)
        .collect()
}

pub type AuthSession = axum_login::AuthSession<Backend>;

// ---------------------------------------------------------------------------
// ハンドラから使う extractor
// ---------------------------------------------------------------------------

/// ログイン必須のハンドラが引数に取る。未ログインなら 401。
pub struct CurrentUser(pub AuthedUser);

impl<S: Send + Sync> FromRequestParts<S> for CurrentUser {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Response> {
        let auth = AuthSession::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        auth.user()
            .await
            .map(CurrentUser)
            .ok_or_else(|| StatusCode::UNAUTHORIZED.into_response())
    }
}

// ---------------------------------------------------------------------------
// ルート
// ---------------------------------------------------------------------------

/// OpenAPI に載せるルート (クライアントが fetch で叩くもの)。
pub fn api_router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get_session))
        .routes(routes!(sign_out))
}

/// ブラウザのナビゲーションで踏むルート (JSON API ではないので OpenAPI に載せない)。
pub fn browser_router() -> Router<AppState> {
    let r = Router::new()
        .route("/api/auth/sign-in/github", get(sign_in_github))
        .route("/api/auth/callback/github", get(callback_github));
    #[cfg(feature = "dev-tools")]
    let r = r.route("/api/auth/dev-login", get(dev::dev_login));
    r
}

async fn sign_in_github(State(state): State<AppState>, session: Session) -> AppResult<Redirect> {
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, csrf) = state
        .backend
        .github
        .authorize_url(CsrfToken::new_random)
        .add_scope(Scope::new("read:user".into()))
        .set_pkce_challenge(challenge)
        .url();
    session
        .insert(CSRF_STATE_KEY, csrf.secret())
        .await
        .map_err(anyhow::Error::from)?;
    session
        .insert(PKCE_VERIFIER_KEY, verifier.secret())
        .await
        .map_err(anyhow::Error::from)?;
    Ok(Redirect::to(url.as_str()))
}

#[derive(Debug, Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

async fn callback_github(
    auth: AuthSession,
    session: Session,
    Query(q): Query<CallbackQuery>,
) -> AppResult<Response> {
    // 一度きりの値なので、成否にかかわらず先に取り除く。
    let old_state: Option<String> = session
        .remove(CSRF_STATE_KEY)
        .await
        .map_err(anyhow::Error::from)?;
    let verifier: Option<String> = session
        .remove(PKCE_VERIFIER_KEY)
        .await
        .map_err(anyhow::Error::from)?;

    if let Some(err) = q.error {
        // ユーザが GitHub 側で拒否した場合など。
        tracing::info!(%err, "github oauth returned error");
        return Ok(Redirect::to("/").into_response());
    }
    let (Some(code), Some(new_state), Some(old_state), Some(pkce_verifier)) =
        (q.code, q.state, old_state, verifier)
    else {
        return Err(AppError::BadRequest("invalid oauth callback".into()));
    };

    let creds = Credentials {
        code,
        old_state,
        new_state,
        pkce_verifier,
    };
    let user = match auth.authenticate(creds).await {
        Ok(Some(user)) => user,
        Ok(None) => return Err(AppError::BadRequest("oauth state mismatch".into())),
        Err(e) => return Err(AppError::Internal(anyhow::anyhow!("{e}"))),
    };
    // login はセッション id を作り直す (セッション固定化対策)。
    auth.login(&user)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(Redirect::to(AFTER_LOGIN).into_response())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SessionUser {
    pub id: i64,
    pub name: String,
    pub image: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SessionResponse {
    pub user: SessionUser,
}

/// 現在のセッションのユーザを返す。
#[utoipa::path(
    get,
    path = "/api/auth/session",
    tag = "auth",
    responses(
        (status = OK, body = SessionResponse),
        (status = UNAUTHORIZED, description = "未ログイン"),
    ),
)]
async fn get_session(CurrentUser(u): CurrentUser) -> Json<SessionResponse> {
    Json(SessionResponse {
        user: SessionUser {
            id: u.id,
            name: u.name,
            image: u.image,
        },
    })
}

/// サインアウト (セッションを破棄)。
#[utoipa::path(
    post,
    path = "/api/auth/sign-out",
    tag = "auth",
    responses(
        (status = NO_CONTENT),
        (status = INTERNAL_SERVER_ERROR, body = ErrorBody),
    ),
)]
async fn sign_out(auth: AuthSession) -> AppResult<StatusCode> {
    auth.logout().await.map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(feature = "dev-tools")]
mod dev {
    //! 🔒 dev 専用。`dev-tools` feature 付きでビルドしたときだけ存在する。
    //! OAuth を通さずに、固定の dev ユーザでログインする (E2E / 手動確認用)。
    use super::*;

    pub async fn dev_login(
        State(state): State<AppState>,
        auth: AuthSession,
    ) -> AppResult<Redirect> {
        let mut db = state.db.get().await?;
        let user = upsert_user(&mut db, "dev", "dev-user", "Dev User".into(), None).await?;
        auth.login(&user.into())
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(Redirect::to(AFTER_LOGIN))
    }
}
