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

/// サーバ本体・migrate・toasty CLI が共有する Db の組み立て。
pub async fn build_db(database_url: &str) -> anyhow::Result<toasty::Db> {
    toasty::Db::builder()
        .models(toasty::models!(models::User, models::Account, models::Session, models::Task))
        .max_pool_size(8)
        .connect(database_url)
        .await
        .context("connect to postgres")
}
