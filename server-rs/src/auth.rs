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
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointNotSet, EndpointSet,
    PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, TokenResponse, TokenUrl,
    basic::BasicClient,
};
use rand::{Rng, distr::Alphanumeric};
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    app::AppState,
    config::Config,
    error::{AppError, AppResult, ErrorBody},
    models::{Account, User},
};

const CSRF_STATE_KEY: &str = "oauth.github.state";
const PKCE_VERIFIER_KEY: &str = "oauth.github.pkce";
const GITHUB: &str = "github";
/// ログイン後の遷移先。callbackURL をクエリで受け取らない (オープンリダイレクトを作らない)。
const AFTER_LOGIN: &str = "/tasks";

// ---------------------------------------------------------------------------
// axum-login backend
// ---------------------------------------------------------------------------

/// セッションに載せるユーザ。Toasty のモデルそのものではなく、必要な列だけを持つ。
#[derive(Clone, Serialize, Deserialize)]
pub struct AuthedUser {
    pub id: i64,
    pub name: String,
    pub image: Option<String>,
    auth_hash: String,
}

impl std::fmt::Debug for AuthedUser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthedUser").field("id", &self.id).finish_non_exhaustive()
    }
}

impl From<User> for AuthedUser {
    fn from(u: User) -> Self {
        Self { id: u.id, name: u.name, image: u.image, auth_hash: u.auth_hash }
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
    Db(#[from] toasty::Error),
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error("oauth token exchange: {0}")]
    OAuth(String),
}

type GithubClient =
    BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;

#[derive(Clone)]
pub struct Backend {
    db: toasty::Db,
    github: GithubClient,
    http: reqwest::Client,
}

impl Backend {
    pub fn new(db: toasty::Db, config: &Config) -> anyhow::Result<Self> {
        let github = BasicClient::new(ClientId::new(config.github_client_id.clone()))
            .set_client_secret(ClientSecret::new(config.github_client_secret.clone()))
            .set_auth_uri(AuthUrl::new("https://github.com/login/oauth/authorize".into())?)
            .set_token_uri(TokenUrl::new("https://github.com/login/oauth/access_token".into())?)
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
        let user = upsert_user(&self.db, GITHUB, &gh.id.to_string(), name, gh.avatar_url).await?;
        Ok(Some(user.into()))
    }

    async fn get_user(&self, id: &UserId<Self>) -> Result<Option<AuthedUser>, BackendError> {
        let mut db = self.db.clone();
        Ok(User::filter_by_id(*id).first().exec(&mut db).await?.map(Into::into))
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// (provider, provider_account_id) で user を引き、無ければ user + account を作る。
/// 既存なら表示名とアイコンだけ IdP の最新値に更新する。
pub async fn upsert_user(
    db: &toasty::Db,
    provider: &str,
    provider_account_id: &str,
    name: String,
    image: Option<String>,
) -> Result<User, toasty::Error> {
    let mut db = db.clone();
    if let Some(account) = Account::filter_by_provider_and_provider_account_id(provider, provider_account_id)
        .first()
        .exec(&mut db)
        .await?
    {
        let mut user = User::get_by_id(&mut db, &account.user_id).await?;
        if user.name != name || user.image != image {
            toasty::update!(user { name, image }).exec(&mut db).await?;
        }
        return Ok(user);
    }
    toasty::create!(User {
        name,
        image,
        auth_hash: random_token(32),
        accounts: [{ provider, provider_account_id }],
    })
    .exec(&mut db)
    .await
}

fn random_token(len: usize) -> String {
    rand::rng().sample_iter(&Alphanumeric).take(len).map(char::from).collect()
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
    OpenApiRouter::new().routes(routes!(get_session)).routes(routes!(sign_out))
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
    session.insert(CSRF_STATE_KEY, csrf.secret()).await.map_err(anyhow::Error::from)?;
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
    let old_state: Option<String> = session.remove(CSRF_STATE_KEY).await.map_err(anyhow::Error::from)?;
    let verifier: Option<String> = session.remove(PKCE_VERIFIER_KEY).await.map_err(anyhow::Error::from)?;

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

    let creds = Credentials { code, old_state, new_state, pkce_verifier };
    let user = match auth.authenticate(creds).await {
        Ok(Some(user)) => user,
        Ok(None) => return Err(AppError::BadRequest("oauth state mismatch".into())),
        Err(e) => return Err(AppError::Internal(anyhow::anyhow!("{e}"))),
    };
    // login はセッション id を作り直す (セッション固定化対策)。
    auth.login(&user).await.map_err(|e| anyhow::anyhow!("{e}"))?;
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
    Json(SessionResponse { user: SessionUser { id: u.id, name: u.name, image: u.image } })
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
        let user = upsert_user(&state.db, "dev", "dev-user", "Dev User".into(), None).await?;
        auth.login(&user.into()).await.map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(Redirect::to(AFTER_LOGIN))
    }
}
