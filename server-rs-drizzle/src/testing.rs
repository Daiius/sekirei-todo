//! DB を使うテストの土台 (`test-support` feature または `cfg(test)` のときだけ存在する)。
//!
//! 環境変数 `TEST_DATABASE_URL` に **管理権限の** 接続 URL (CREATE DATABASE できるロール) を渡す。
//! テストごとに使い捨ての database を作り、`drizzle/` のマイグレーションを流してから渡す。
//! 後始末は Drop で `DROP DATABASE .. WITH (FORCE)` (ベストエフォート。失敗はログだけ)。
//!
//! 🔒 env が無ければ skip ではなく **panic で失敗させる** (DB のテストが黙って通らないように)。

use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::Context;
use tokio_postgres::NoTls;

use crate::db::{self, Pool};

/// 管理権限の接続 URL を渡す環境変数。
pub const TEST_DATABASE_URL: &str = "TEST_DATABASE_URL";

/// 使い捨ての database と、それに繋いだプール。Drop で database ごと消す。
pub struct TestDb {
    pub pool: Pool,
    admin: tokio_postgres::Config,
    name: String,
}

impl TestDb {
    /// database を作ってマイグレーションを流す。env が無い・繋がらない場合は panic する。
    pub async fn new() -> Self {
        let url = std::env::var(TEST_DATABASE_URL).unwrap_or_else(|_| {
            panic!(
                "{TEST_DATABASE_URL} が未設定。DB を使うテストには、CREATE DATABASE できるロールの接続 URL\
                 を postgresql:// 形式で渡す"
            )
        });
        let admin: tokio_postgres::Config = url
            .parse()
            .unwrap_or_else(|e| panic!("{TEST_DATABASE_URL} を解釈できない: {e}"));

        static SEQ: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "sekirei_test_{}_{}_{:08x}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed),
            rand::random::<u32>()
        );
        exec_admin(&admin, &format!(r#"CREATE DATABASE "{name}""#))
            .await
            .unwrap_or_else(|e| panic!("CREATE DATABASE {name}: {e:#}"));
        // ここから先で panic しても Drop で消えるように、先に組み立てる。
        let mut config = admin.clone();
        config.dbname(&name);
        let pool = db::pool_with_config(config.clone()).expect("build pool");
        let this = Self { pool, admin, name };
        db::migrate_with_config(&config)
            .await
            .unwrap_or_else(|e| panic!("migrate {}: {e:#}", this.name));
        this
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        // プールの接続を閉じてから消す (残っていても FORCE が切る)。
        self.pool.close();
        let admin = self.admin.clone();
        let name = std::mem::take(&mut self.name);
        // Drop は同期なので、別スレッドに専用のランタイムを立てて待つ
        // (テストのランタイムの中で block_on はできない)。
        let result = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            rt.block_on(exec_admin(
                &admin,
                &format!(r#"DROP DATABASE IF EXISTS "{name}" WITH (FORCE)"#),
            ))
            .with_context(|| format!("DROP DATABASE {name}"))
        })
        .join();
        match result {
            Ok(Ok(())) => {}
            Ok(Err(e)) => eprintln!("warning: テスト用 database を消せなかった: {e:#}"),
            Err(_) => eprintln!("warning: テスト用 database の後始末が panic した"),
        }
    }
}

/// 管理用の接続で 1 文を流す。CREATE / DROP DATABASE はトランザクションの外で流す必要があるので
/// drizzle を通さず tokio-postgres を直接使う。
async fn exec_admin(admin: &tokio_postgres::Config, sql: &str) -> anyhow::Result<()> {
    let (client, connection) = admin
        .connect(NoTls)
        .await
        .context("connect (TEST_DATABASE_URL)")?;
    let conn = tokio::spawn(connection);
    let result = client.batch_execute(sql).await.context("execute");
    drop(client);
    let _ = conn.await;
    result
}
