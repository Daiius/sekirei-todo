//! server-rs-drizzle
//!
//!   server-rs-drizzle            HTTP サーバを起動 (既定)
//!   server-rs-drizzle migrate    drizzle/ のマイグレーションを適用して終了
//!   server-rs-drizzle openapi    OpenAPI spec (JSON) を stdout に出して終了 (DB 不要)

use std::time::Duration;

use server_rs_drizzle::{Config, app, db, session_store::DrizzleSessionStore};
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
        Some("migrate") => {
            db::migrate(&Config::database_url()?).await?;
            tracing::info!("migrations done");
            Ok(())
        }
        Some("openapi") => {
            println!("{}", app::openapi().to_pretty_json()?);
            Ok(())
        }
        Some(other) => anyhow::bail!("unknown command: {other} (serve | migrate | openapi)"),
    }
}

async fn serve() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    let pool = db::build_pool(&config.database_url)?;

    // 期限切れセッションの掃除 (Toasty 版と同じく 1 時間ごと・失敗はログだけ出して続ける)。
    let store = DrizzleSessionStore::new(pool.clone());
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60 * 60));
        loop {
            tick.tick().await;
            if let Err(e) = store.delete_expired().await {
                tracing::warn!(error = %e, "delete expired sessions");
            }
        }
    });

    let router = app::build(pool, &config)?;
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", config.port)).await?;
    tracing::info!(
        port = config.port,
        dev_tools = cfg!(feature = "dev-tools"),
        "listening"
    );
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

/// Ctrl-C (SIGINT) と SIGTERM の両方で穏やかに止まる。
/// `docker stop` は SIGTERM を送り、10 秒で SIGKILL に切り替える。
/// distroless では PID 1 として動くので、自分で拾わないと止まらない。
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(e) => {
                tracing::warn!(error = %e, "SIGTERM handler");
                std::future::pending::<()>().await;
            }
        }
    };
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
    tracing::info!("shutting down");
}
