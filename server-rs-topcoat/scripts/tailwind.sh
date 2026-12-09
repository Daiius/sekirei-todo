#!/usr/bin/env bash
# assets/tailwind.input.css から assets/tailwind.css (コミット対象) を生成する。
# `asset!` はコンパイル時にファイルを読むので、生成物をコミットしておけばビルドに Tailwind は要らない。
# src/ のクラスを変えたら実行し、差分を一緒にコミットする。
#
#   scripts/tailwind.sh            # 生成 (minify)
#   scripts/tailwind.sh --watch    # 追加の引数は CLI にそのまま渡す
#
# - Node / npm は使わない。Tailwind の standalone CLI を版を固定してダウンロードし、
#   sha256 を検証してから server-rs-topcoat/.tools/ (gitignore 済み) に置く。
# - 版は nextjs/ の tailwindcss と同じ 4.3.3。上げるときは版とハッシュの両方を書き換える
#   (ハッシュはリリースに添付の sha256sums.txt の値)。
set -euo pipefail

TAILWIND_VERSION=4.3.3

case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) asset=tailwindcss-linux-x64
        sha256=dc61b3ac6b8c9ca874c0cc4c57b2409791a64c5540404ca5f5367360babc313a ;;
    Linux-aarch64 | Linux-arm64) asset=tailwindcss-linux-arm64
        sha256=55fd0b241214eff3de1e8ee4f22796662f2d2e7a49bcfca7477cfd0bac398195 ;;
    Darwin-arm64) asset=tailwindcss-macos-arm64
        sha256=cdf646702987a743464dff4d9c60fd4480d1c1e73dd819a9a67f1078815dce9d ;;
    Darwin-x86_64) asset=tailwindcss-macos-x64
        sha256=7922e0953f2110c05976e3bf58f14e643d90427575e766b7d433f5f80cbee7e1 ;;
    *) echo "未対応のプラットフォーム: $(uname -s)-$(uname -m)" >&2; exit 1 ;;
esac

cd "$(dirname "$0")/.."
bin=.tools/tailwindcss-$TAILWIND_VERSION

sha256_of() {
    if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1
    else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

if [[ ! -x $bin ]] || [[ $(sha256_of "$bin") != "$sha256" ]]; then
    mkdir -p .tools
    tmp=$(mktemp .tools/tailwindcss.XXXXXX)
    trap 'rm -f "$tmp"' EXIT
    echo "downloading tailwindcss $TAILWIND_VERSION ($asset) into $(pwd)/.tools" >&2
    curl -fsSL -o "$tmp" \
        "https://github.com/tailwindlabs/tailwindcss/releases/download/v$TAILWIND_VERSION/$asset"
    actual=$(sha256_of "$tmp")
    if [[ $actual != "$sha256" ]]; then
        echo "sha256 が一致しない: expected $sha256, got $actual" >&2
        exit 1
    fi
    chmod +x "$tmp"
    mv "$tmp" "$bin"
    trap - EXIT
fi

exec "$bin" --input assets/tailwind.input.css --output assets/tailwind.css --minify "$@"
