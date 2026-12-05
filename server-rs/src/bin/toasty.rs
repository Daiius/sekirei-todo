//! dev 専用のマイグレーション CLI (`--features cli`)。
//!
//!   cargo run --features cli --bin toasty -- migration generate --name <name>
//!
//! generate はモデル定義と toasty/snapshots の差分から SQL を作る。DB には接続しない
//! (`build_db_lazy`)。URL はドライバ (postgres) の選択にだけ使う。
//! 適用は本体バイナリの `server-rs migrate` で行う (本番と同じ経路)。

use toasty_cli::{Config, ToastyCli};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = Config::load()?;
    let db = server_rs::build_db_lazy(&database_url()).await?;
    ToastyCli::with_config(db, config).parse_and_run().await
}

/// env が揃っていればそれを使い、無ければドライバ選択用のダミー URL にする
/// (generate / snapshot は接続しないので、env なしでも動く)。
fn database_url() -> String {
    server_rs::Config::database_url()
        .unwrap_or_else(|_| "postgresql://localhost/toasty-cli-offline".into())
}
