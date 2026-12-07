//! server-rs-topcoat: sekirei-todo を Topcoat だけで描く実験 (HTML + 認証 + DB を 1 バイナリで返す)。
//!
//! DB スキーマとマイグレーションは server-rs のものを使う。このバイナリはマイグレーションを
//! 適用しない (server-rs の `migrate` で適用済みの DB に繋ぐ)。

mod app;

use std::time::Duration;

use anyhow::Context;
use server_rs::{Config, build_db, session_store::ToastySessionStore};
use topcoat::asset::AssetBundle;
use tower_sessions::ExpiredDeletion;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,toasty=warn".into()),
        )
        .init();

    let config = Config::from_env()?;
    let db = build_db(&config.database_url).await?;

    // 期限切れセッションの掃除 (server-rs の main と同じ)。
    let store = ToastySessionStore::new(db.clone());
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
