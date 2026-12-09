//! DB スキーマの正典。ここを変えたら `pnpm rs:generate --name <name>` (= `toasty migrate generate`)
//! で SQL を生成し、`toasty/` 配下を commit する。
//!
//! ログイン手段は `users` から切り離して `accounts` (1:N) に置く。GitHub 以外の
//! プロバイダや passkey を足すときは、users を変えずに行/テーブルを足すだけで済む。

use jiff::Timestamp;

#[derive(Debug, Clone, toasty::Model)]
#[table = "users"]
pub struct User {
    #[key]
    #[auto]
    pub id: i64,

    /// 長さの上限は付けない (下記 Task.description の注記を参照)。
    pub name: String,

    pub image: Option<String>,

    /// axum-login の session_auth_hash に使う乱数。値を作り直すと、その user の
    /// 既存セッションがすべて無効になる (全端末ログアウト)。
    #[column(type = varchar(64))]
    pub auth_hash: String,

    #[default(Timestamp::now())]
    pub created_at: Timestamp,

    #[update(Timestamp::now())]
    pub updated_at: Timestamp,

    #[has_many]
    pub accounts: toasty::Deferred<Vec<Account>>,

    #[has_many]
    pub tasks: toasty::Deferred<Vec<Task>>,
}

/// 外部 IdP のアカウント。(provider, provider_account_id) で一意。
#[derive(Debug, Clone, toasty::Model)]
#[table = "accounts"]
#[unique(provider, provider_account_id)]
pub struct Account {
    #[key]
    #[auto]
    pub id: i64,

    #[index]
    pub user_id: i64,

    /// DB の FK `fk_accounts_user_id` (ON DELETE CASCADE) もここから生成される
    /// (フォーク `sekirei/fk`)。user を消したら付随行も消える。
    #[belongs_to(foreign_key(on_delete = cascade))]
    pub user: toasty::Deferred<User>,

    /// "github" など
    #[column(type = varchar(32))]
    pub provider: String,

    /// プロバイダ側の不変 ID (GitHub なら numeric id の文字列)。login 名は変わりうるので使わない。
    #[column(type = varchar(255))]
    pub provider_account_id: String,

    #[default(Timestamp::now())]
    pub created_at: Timestamp,

    #[update(Timestamp::now())]
    pub updated_at: Timestamp,
}

/// tower-sessions のセッションレコード。id は cookie 値そのものではなく SHA-256 を保存する
/// (DB が漏れても、そのまま cookie として使えない)。
#[derive(Debug, Clone, toasty::Model)]
#[table = "sessions"]
pub struct Session {
    #[key]
    #[column(type = varchar(64))]
    pub id: String,

    /// tower-sessions の Record.data (JSON)
    pub data: String,

    #[index]
    pub expires_at: Timestamp,
}

#[derive(Debug, Clone, toasty::Model)]
#[table = "tasks"]
pub struct Task {
    #[key]
    #[auto]
    pub id: i64,

    #[index]
    pub user_id: i64,

    /// DB の FK `fk_tasks_user_id` (ON DELETE CASCADE)。
    #[belongs_to(foreign_key(on_delete = cascade))]
    pub user: toasty::Deferred<User>,

    /// ⚠ `#[column(type = varchar(N))]` は使わない。Toasty 0.11 は VARCHAR の長さを
    /// **バイト数**で検査する (ConstraintLength::check が value.len()) ため、日本語だと
    /// 512 文字に届く前に弾かれる。上限 512 文字はアプリ側 (tasks.rs) と DB の CHECK 制約
    /// (toasty/migrations の手書き分) で守る。
    pub description: String,

    #[default(false)]
    pub done: bool,

    #[default(Timestamp::now())]
    pub created_at: Timestamp,
}
