pub mod app;
pub mod auth;
pub mod config;
pub mod db;
pub mod error;
pub mod schema;
pub mod session_store;
pub mod tasks;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

pub use config::Config;

#[cfg(test)]
mod db_tests;

/// 同梱マイグレーションを適用する (`server-rs-drizzle migrate` / `server-rs-topcoat migrate` が共有)。
/// 接続先は `Config::database_url()` (DATABASE_URL または POSTGRES_*) で、OAuth 等の設定は要らない。
pub async fn migrate() -> anyhow::Result<()> {
    db::migrate(&Config::database_url()?).await?;
    tracing::info!("migrations done");
    Ok(())
}
