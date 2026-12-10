//! server-rs-topcoat: sekirei-todo を Topcoat だけで描く版 (HTML + 認証 + DB を 1 バイナリで返す)。
//!
//!   server-rs-topcoat            HTTP サーバを起動 (既定)
//!   server-rs-topcoat migrate    同梱マイグレーションを適用して終了 (使い捨てコンテナで明示的に実行する)
//!
//! DB スキーマとマイグレーションは server-rs-drizzle のものを使う (`server_rs_drizzle::migrate` を呼ぶだけ)。
//! サーバ起動時には適用しない。

mod app;

use std::time::Duration;

use anyhow::Context;
use server_rs_drizzle::{Config, db::build_pool, session_store::DrizzleSessionStore};
use topcoat::asset::AssetBundle;
use tower_sessions::ExpiredDeletion;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,drizzle=warn".into()),
        )
        .init();

    match std::env::args().nth(1).as_deref() {
        None | Some("serve") => serve().await,
        Some("migrate") => server_rs_drizzle::migrate().await,
        Some(other) => anyhow::bail!("unknown command: {other} (serve | migrate)"),
    }
}

async fn serve() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    let db = build_pool(&config.database_url)?;
    // プールは接続を遅延して作るので、起動時に 1 本借りて繋がることを確かめる
    // (Toasty 版の build_db と同じく、DB に届かなければ起動しない)。
    drop(db.get().await.context("connect to postgres")?);

    // 期限切れセッションの掃除 (server-rs-drizzle の main と同じ)。
    let store = DrizzleSessionStore::new(db.clone());
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60 * 60));
        loop {
            tick.tick().await;
            if let Err(e) = store.delete_expired().await {
                tracing::warn!(error = %e, "delete expired sessions");
            }
        }
    });

    // ブラウザ側ランタイム (topcoat.js) は `topcoat asset bundle` が実行ファイルの隣の
    // `assets/` に書き出す。無ければ起動しない (描画時に panic するより先に気付けるように)。
    let assets =
        AssetBundle::load().context("assets/ が無い。`topcoat asset bundle` を先に実行する")?;
    let router = app::router(db, &config, assets.into())?;
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", config.port)).await?;
    tracing::info!(
        port = config.port,
        dev_tools = cfg!(feature = "dev-tools"),
        "listening"
    );
    // Ctrl-C / SIGTERM で穏やかに止まる (topcoat::serve が自前で拾う)。
    topcoat::serve(listener, router).await?;
    Ok(())
}
