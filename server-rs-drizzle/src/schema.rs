//! スキーマの正典。
//!
//! ここを変えたら `drizzle generate --name <name>` (`pnpm rsd:generate <name>`) で
//! `drizzle/<timestamp>_<name>/{migration.sql,snapshot.json}` を生成し、目視してコミットする。
//! CLI はこのファイルを **構文として読む** (コンパイルも DB 接続もしない)。
//! そのため属性の値はリテラルで書く (定数や式を渡すと CLI 側に伝わらない)。
//!
//! - FK: `references = Users::id, on_delete = CASCADE`。制約名は既定で `{table}_{column}_fkey`。
//! - CHECK: `check = "..."` (列) / `check(name, expr)` (表)。式は生の SQL。
//! - index: `#[PostgresIndex]` を付けた tuple struct を `Schema` に並べる。
//! - created_at / updated_at の初期値は DB の `DEFAULT now()`。updated_at を UPDATE で動かす仕組みは
//!   drizzle-rs に無いので、更新するコードで値を入れる (auth.rs)。
//! - ⚠ テーブル・列に付けた `///` は `COMMENT ON TABLE/COLUMN` として DDL に入る
//!   (文言を直すだけでマイグレーションが出る)。説明は `//` で書く。

use drizzle::postgres::prelude::*;
use time::OffsetDateTime;

#[PostgresTable(name = "users")]
pub struct Users {
    #[column(identity(by_default), primary)]
    pub id: i64,
    pub name: String,
    pub image: Option<String>,
    // axum-login の session_auth_hash に使う乱数。作り直すと既存セッションがすべて無効になる。
    #[column(varchar(64))]
    pub auth_hash: String,
    #[column(default = now())]
    pub created_at: OffsetDateTime,
    #[column(default = now())]
    pub updated_at: OffsetDateTime,
}

// 外部 IdP のアカウント。(provider, provider_account_id) で一意 (`AccountsProviderAccount`)。
#[PostgresTable(name = "accounts")]
pub struct Accounts {
    #[column(identity(by_default), primary)]
    pub id: i64,
    #[column(references = Users::id, on_delete = CASCADE)]
    pub user_id: i64,
    #[column(varchar(32))]
    pub provider: String,
    #[column(varchar(255))]
    pub provider_account_id: String,
    #[column(default = now())]
    pub created_at: OffsetDateTime,
    #[column(default = now())]
    pub updated_at: OffsetDateTime,
}

// tower-sessions のセッションレコード。id は cookie 値ではなく SHA-256 の hex
// (DB が漏れても、そのまま cookie として使えない)。
#[PostgresTable(name = "sessions")]
pub struct Sessions {
    #[column(varchar(64), primary)]
    pub id: String,
    // tower-sessions の Record.data (JSON)
    pub data: String,
    pub expires_at: OffsetDateTime,
}

#[PostgresTable(name = "tasks")]
pub struct Tasks {
    #[column(identity(by_default), primary)]
    pub id: i64,
    #[column(references = Users::id, on_delete = CASCADE)]
    pub user_id: i64,
    // 上限は文字数 (char_length) で守る。1〜512 の両端を 1 か所で表すため CHECK にまとめる。
    #[column(check = "char_length(description) BETWEEN 1 AND 512")]
    pub description: String,
    #[column(default = false)]
    pub done: bool,
    pub due_at: Option<OffsetDateTime>,
    #[column(default = now())]
    pub created_at: OffsetDateTime,
}

#[PostgresIndex(name = "accounts_user_id_idx")]
pub struct AccountsUserId(Accounts::user_id);

#[PostgresIndex(unique, name = "accounts_provider_account_key")]
pub struct AccountsProviderAccount(Accounts::provider, Accounts::provider_account_id);

#[PostgresIndex(name = "sessions_expires_at_idx")]
pub struct SessionsExpiresAt(Sessions::expires_at);

#[PostgresIndex(name = "tasks_user_id_idx")]
pub struct TasksUserId(Tasks::user_id);

#[derive(PostgresSchema)]
pub struct Schema {
    pub users: Users,
    pub accounts: Accounts,
    pub sessions: Sessions,
    pub tasks: Tasks,
    pub accounts_user_id: AccountsUserId,
    pub accounts_provider_account: AccountsProviderAccount,
    pub sessions_expires_at: SessionsExpiresAt,
    pub tasks_user_id: TasksUserId,
}

#[cfg(test)]
mod tests {
    use drizzle::migrations::{Schema as _, Snapshot, diff};

    /// schema.rs を変えたのに `drizzle generate` を回していない、を検出する。
    /// コンパイルされたスキーマ (proc macro 側) と、CLI が書いた最新の snapshot.json (構文解析側) を
    /// drizzle-rs 自身の diff にかけ、差分が空であることを確かめる (DB 不要)。
    #[test]
    fn snapshot_is_up_to_date() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("drizzle");
        let latest = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.join("snapshot.json").exists())
            .max()
            .expect("drizzle/ にマイグレーションが無い");
        let prev =
            Snapshot::load(&latest.join("snapshot.json"), drizzle::Dialect::PostgreSQL).unwrap();
        let plan = diff(&prev, &super::Schema::new().to_snapshot()).unwrap();
        assert!(
            plan.statements.is_empty(),
            "src/schema.rs と {} がずれている。`scripts/drizzle.sh generate --name <name>` を回すこと: {:#?}",
            latest.display(),
            plan.statements
        );
    }
}
