pub mod app;
pub mod auth;
pub mod config;
pub mod entities;
pub mod error;
pub mod migration;
pub mod schema;
pub mod tasks;

use anyhow::Context;
use sea_orm::{ConnectOptions, Database, DatabaseConnection};
use sea_orm_migration::MigratorTrait;
use tower_sessions_sqlx_store::PostgresStore;

pub use config::Config;

pub async fn build_db(database_url: &str) -> anyhow::Result<DatabaseConnection> {
    let mut opt = ConnectOptions::new(database_url);
    opt.max_connections(8).sqlx_logging(false);
    Database::connect(opt).await.context("connect to postgres")
}

/// tower-sessions の既製ストア。SeaORM が内部に持つ sqlx のプールを共有する。
/// ⚠ session id を平文で保存する (Toasty 版は SHA-256 にしていた)。
pub fn session_store(db: &DatabaseConnection) -> PostgresStore {
    PostgresStore::new(db.get_postgres_connection_pool().clone())
}

/// アプリのマイグレーションと、セッションストアのテーブル作成を適用する。
pub async fn migrate(db: &DatabaseConnection) -> anyhow::Result<()> {
    migration::Migrator::up(db, None).await.context("apply migrations")?;
    // セッションテーブルはストア側が DDL を持つ (`tower_sessions.session`、冪等)。
    session_store(db).migrate().await.context("session store migrate")?;
    Ok(())
}
