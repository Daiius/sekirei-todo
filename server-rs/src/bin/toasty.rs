//! dev 専用のマイグレーション CLI (`--features cli`)。
//!
//!   cargo run --features cli --bin toasty -- migrate generate --bin server-rs --name <name>
//!
//! Toasty 0.12 から CLI は単体のバイナリになった (`toasty-cli` の `run()`)。
//! generate は server-rs の bin を dev プロファイルでビルドし、`TOASTY_DUMP_SCHEMA`
//! を付けて起動してスキーマを読み出す。DB には接続しない。
//! 対象の bin が 2 つ (server-rs / toasty) あるので `--bin server-rs` を付ける。
//! 適用は本体バイナリの `server-rs migrate` で行う (本番と同じ経路)。

fn main() -> anyhow::Result<()> {
    toasty_cli::run()
}
