//! 接続とマイグレーション。
//!
//! drizzle-rs の tokio-postgres ドライバ (`Drizzle`) は `tokio_postgres::Client` を **1 本** 包むだけで、
//! プールを持たない。clone はできるが同じ接続を共有するだけで、しかも `transaction` / `migrate` は
//! `&mut self` かつ clone が残っていると失敗する (`Arc::get_mut`)。
//! そこで「1 接続 = 1 `Drizzle`」を deadpool で束ね、リクエストごとに 1 本を排他で借りる。

use anyhow::Context;
use deadpool::managed::{self, Metrics, RecycleError, RecycleResult};
use drizzle::migrations::Tracking;
use drizzle::postgres::tokio::Drizzle;
use tokio_postgres::NoTls;

use crate::schema::Schema;

/// 1 接続ぶんの drizzle ハンドル。
pub type Db = Drizzle<Schema>;
pub type Pool = managed::Pool<Manager>;
pub type PoolError = managed::PoolError<tokio_postgres::Error>;

#[derive(Debug)]
pub struct Manager {
    config: tokio_postgres::Config,
}

impl managed::Manager for Manager {
    type Type = Db;
    type Error = tokio_postgres::Error;

    async fn create(&self) -> Result<Db, tokio_postgres::Error> {
        connect(&self.config).await
    }

    async fn recycle(&self, db: &mut Db, _: &Metrics) -> RecycleResult<tokio_postgres::Error> {
        if db.conn().is_closed() {
            return Err(RecycleError::message("connection closed"));
        }
        Ok(())
    }
}

async fn connect(config: &tokio_postgres::Config) -> Result<Db, tokio_postgres::Error> {
    let (client, connection) = config.connect(NoTls).await?;
    tokio::spawn(async move {
        if let Err(e) = connection.await {
            tracing::warn!(error = %e, "postgres connection closed");
        }
    });
    let (db, _schema) = Drizzle::new(client);
    Ok(db)
}

pub fn build_pool(database_url: &str) -> anyhow::Result<Pool> {
    let config: tokio_postgres::Config = database_url.parse().context("parse DATABASE_URL")?;
    Pool::builder(Manager { config })
        .max_size(8)
        .build()
        .context("build pool")
}

/// `drizzle/` 以下の生成済みマイグレーション (コンパイル時に同梱)。
fn migrations() -> Vec<drizzle::migrations::Migration> {
    drizzle::include_migrations!("./drizzle")
}

/// 未適用のマイグレーションを順に適用する。プールとは別の専用接続を使う
/// (`migrate` は clone の無いハンドルを要求する)。
///
/// drizzle-rs の Postgres の `db.migrate` は **1 本ごとに** トランザクションを張り、
/// 履歴 (`drizzle.__drizzle_migrations`) の行と一緒に commit する
/// (drizzle-orm / `drizzle migrate` CLI は全体を 1 トランザクション)。
pub async fn migrate(database_url: &str) -> anyhow::Result<()> {
    let config: tokio_postgres::Config = database_url.parse().context("parse DATABASE_URL")?;
    let mut db = connect(&config).await.context("connect to postgres")?;
    let outcome = db
        .migrate(&migrations(), Tracking::POSTGRES)
        .await
        .context("apply migrations")?;
    tracing::info!(?outcome, "migrate");
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn migrations_are_embedded() {
        let m = super::migrations();
        assert!(!m.is_empty());
    }
}
