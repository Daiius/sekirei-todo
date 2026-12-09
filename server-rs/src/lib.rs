pub mod app;
pub mod auth;
pub mod config;
pub mod error;
pub mod models;
pub mod session_store;
pub mod tasks;

use anyhow::Context;

pub use config::Config;

/// SQL を同梱したマイグレーション一式。`toasty/` 配下 (Toasty.toml の path) を
/// コンパイル時に埋め込むので、適用される SQL はバイナリのビルド時点で固定される。
pub static MIGRATIONS: toasty::migration::MigrationSet = toasty::embed_migrations!();

/// サーバ本体・migrate が共有する Db の組み立て。
fn db_builder() -> toasty::db::Builder {
    let mut builder = toasty::Db::builder();
    builder
        .models(toasty::models!(models::User, models::Account, models::Session, models::Task))
        .max_pool_size(8);
    builder
}

/// 起動時に接続を確かめる (サーバ本体・migrate)。
pub async fn build_db(database_url: &str) -> anyhow::Result<toasty::Db> {
    db_builder().connect(database_url).await.context("connect to postgres")
}

/// 同梱マイグレーションを適用する (`server-rs migrate` / `server-rs-topcoat migrate` が共有)。
/// 接続先は `Config::database_url()` (DATABASE_URL または POSTGRES_*) で、OAuth 等の設定は要らない。
pub async fn migrate() -> anyhow::Result<()> {
    let db = build_db(&Config::database_url()?).await?;
    let report = MIGRATIONS.apply(&db).await.context("apply migrations")?;
    tracing::info!(applied = report.applied(), skipped = report.skipped(), "migrations done");
    Ok(())
}
