#!/usr/bin/env bash
# drizzle-rs の CLI (`drizzle`) を固定版で呼ぶ。server-rs-drizzle/ で実行する前提にそろえる。
#
#   scripts/drizzle.sh generate --name <name>    # src/schema.rs の変更から drizzle/<ts>_<name>/ を生成 (DB 不要)
#   scripts/drizzle.sh status                    # ローカルのマイグレーション一覧 (DB 不要)
#
# - CLI は **グローバルに入れない**。初回だけ `cargo install --root .tools` で
#   server-rs-drizzle/.tools/ (gitignore 済み) に入れ、以後はそれを使う。
# - driver の feature を付けずに入れる。generate / status / import は DB に接続しないので要らない。
#   付けないことで「generate が DB に触らない」ことも保証される (migrate / push は使えない)。
#   適用はアプリの `migrate` サブコマンドで行う (src/db.rs)。
set -euo pipefail

DRIZZLE_CLI_VERSION=0.5.0

cd "$(dirname "$0")/.."
bin=.tools/bin/drizzle
if [[ ! -x $bin ]] || [[ $("$bin" --version) != "drizzle $DRIZZLE_CLI_VERSION" ]]; then
    echo "installing drizzle-cli $DRIZZLE_CLI_VERSION into $(pwd)/.tools" >&2
    cargo install drizzle-cli --version "$DRIZZLE_CLI_VERSION" --locked --root .tools
fi
exec "$bin" "$@"
