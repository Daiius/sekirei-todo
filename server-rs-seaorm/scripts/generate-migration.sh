#!/usr/bin/env bash
# エンティティ (src/entities.rs) の変更から、差分マイグレーション SQL を生成する。DB には接続しない。
#
#   scripts/generate-migration.sh <name> [--enable-drop]
#
# 1. `cargo run -q -- schema` で desired スキーマを出す
# 2. 前回のスナップショット (schema/schema.sql) と psqldef のオフライン比較 (current.sql < desired.sql) にかける
# 3. 差分を migrations/m<YYYYMMDD>_<連番6桁>_<name>.sql に書き、スナップショットを desired で置き換える
#
# - 差分が無ければ何も書かない。
# - DROP (列・テーブル・index 等) を含む差分は、--enable-drop を付けない限り何も書かずに止まる。
#   psqldef は既定で DROP を `-- Skipped:` のコメントにするだけなので、そのまま書くと
#   「スナップショットからは消えたのに DB には残る」状態になる。
# - psqldef は $PSQLDEF があればそれを使う。無ければ固定版をチェックサム付きで取得してキャッシュする
#   ($SQLDEF_CACHE、既定 ~/.cache/sekirei-todo/sqldef/<版>)。
set -euo pipefail

SQLDEF_VERSION=v3.11.31
# GitHub Releases が assets に付ける sha256 (gh api repos/sqldef/sqldef/releases/tags/$SQLDEF_VERSION)。
declare -A SQLDEF_SHA256=(
    [linux_amd64]=a07782adec908cfebf2f70bb8651d95d9a8adb526faf69192c7edfedfedb0b05
    [linux_arm64]=e543286fe88ba8a195673394a89d1a7541c2b658cc77a5ddea2830c5f46082ba
    [darwin_amd64]=724d22824903a00baf55ee188cb26fe450a63375f0f34db7108467f90d253eb9
    [darwin_arm64]=dd1d27c58c6708efb6b8bcf00f5a693ddd3d06ab977d38ac95c5461acb2efef6
)

usage() { echo "usage: $0 <name> [--enable-drop]   (name: [a-z0-9_]+)" >&2; exit 64; }

name=${1:-}
[[ $name =~ ^[a-z0-9_]+$ ]] || usage
enable_drop=0
case ${2:-} in
    '') ;;
    --enable-drop) enable_drop=1 ;;
    *) usage ;;
esac

cd "$(dirname "$0")/.."
snapshot=schema/schema.sql
migrations=migrations

ensure_psqldef() {
    if [[ -n ${PSQLDEF:-} ]]; then
        echo "$PSQLDEF"
        return
    fi
    local os arch platform cache bin url archive sum
    case $(uname -s) in Linux) os=linux ;; Darwin) os=darwin ;; *) echo "unsupported OS" >&2; exit 1 ;; esac
    case $(uname -m) in x86_64 | amd64) arch=amd64 ;; aarch64 | arm64) arch=arm64 ;; *) echo "unsupported arch" >&2; exit 1 ;; esac
    platform=${os}_${arch}
    cache=${SQLDEF_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/sekirei-todo/sqldef/$SQLDEF_VERSION}
    bin=$cache/psqldef
    if [[ ! -x $bin ]]; then
        mkdir -p "$cache"
        if [[ $os == linux ]]; then archive=psqldef_$platform.tar.gz; else archive=psqldef_$platform.zip; fi
        url=https://github.com/sqldef/sqldef/releases/download/$SQLDEF_VERSION/$archive
        echo "downloading $url" >&2
        curl -fsSLo "$cache/$archive" "$url"
        sum=${SQLDEF_SHA256[$platform]}
        if command -v sha256sum >/dev/null; then
            echo "$sum  $cache/$archive" | sha256sum -c --quiet - >&2
        else
            echo "$sum  $cache/$archive" | shasum -a 256 -c --quiet - >&2
        fi
        if [[ $os == linux ]]; then tar -xzf "$cache/$archive" -C "$cache" psqldef; else unzip -oq "$cache/$archive" psqldef -d "$cache"; fi
        rm -f "$cache/$archive"
    fi
    echo "$bin"
}

psqldef=$(ensure_psqldef)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

cargo run -q -- schema >"$tmp/desired.sql"
[[ -f $snapshot ]] || : >"$snapshot"

# オフライン比較 (第 1 引数が .sql のとき DB に接続しない)。
"$psqldef" "$snapshot" <"$tmp/desired.sql" >"$tmp/diff.out"

if grep -qx -- '-- Nothing is modified --' "$tmp/diff.out"; then
    if cmp -s "$tmp/desired.sql" "$snapshot"; then
        echo "差分なし (src/entities.rs と $snapshot が一致)。何も書かなかった。"
    else
        # スキーマとしては同じだが文面が違う (例: renamed_from を外した)。SQL は書かず、スナップショットだけ揃える。
        cp "$tmp/desired.sql" "$snapshot"
        echo "スキーマの差分なし。マイグレーションは書かず、$snapshot の文面だけ更新した。"
    fi
    exit 0
fi

if grep -q -- '^-- Skipped:' "$tmp/diff.out"; then
    if [[ $enable_drop -eq 0 ]]; then
        echo "DROP を含む差分がある。意図したものなら --enable-drop を付けて再実行する:" >&2
        grep -- '^-- Skipped:' "$tmp/diff.out" >&2
        exit 1
    fi
    "$psqldef" --enable-drop "$snapshot" <"$tmp/desired.sql" >"$tmp/diff.out"
fi

# psqldef の枠 (-- dry run -- / BEGIN; / COMMIT;) を外す。トランザクションは Migrator が張る。
# ⚠ オフライン比較では既定スキーマが空文字になり、DROP INDEX が `""."name"` と出る (PG では構文エラー)。
#   desired 側はスキーマ無しで書いているので、修飾を外して search_path に任せる。
sed -e '/^-- dry run --$/d' -e '/^BEGIN;$/d' -e '/^COMMIT;$/d' -e 's/""\."/"/g' "$tmp/diff.out" >"$tmp/body.sql"

# 連番は日付をまたいで通しで振る (名前順 = 適用順を保つ)。m<8 桁>_ の後ろ 6 桁。
mkdir -p "$migrations"
last=0
for f in "$migrations"/m[0-9]*_[0-9]*_*.sql; do
    [[ -e $f ]] || continue
    n=$((10#$(basename "$f" | cut -c11-16)))
    ((n > last)) && last=$n
done
seq=$(printf '%06d' $((last + 1)))
out=$migrations/m$(date +%Y%m%d)_${seq}_$name.sql

{
    echo "-- 生成物: scripts/generate-migration.sh $name ($("$psqldef" --version | head -1))"
    echo "-- 目視してからコミットする。適用済みのファイルは書き換えない。"
    cat "$tmp/body.sql"
} >"$out"
cp "$tmp/desired.sql" "$snapshot"

echo "wrote $out"
cat "$tmp/body.sql"
