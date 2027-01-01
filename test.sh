#!/bin/sh
# test.sh: run the tests in an Alpine container (Docker), with the fonts and typing tables they read.
# For a computer with an x86_64 processor; once before: rustup target add x86_64-unknown-linux-musl
set -eu
cd "$(dirname "$0")"
T=x86_64-unknown-linux-musl
bin=$(cargo test --locked --no-run --target $T 2>&1 | tee /dev/stderr | sed -n 's/.*Executable.*(\(.*\))$/\1/p')
[ -n "$bin" ] || exit 1
case "$bin" in /*) ;; *) bin=$PWD/$bin ;; esac
rev=$(sed -n 's/^ngosen-bamboo.*rev = "\(.......\).*/\1/p' Cargo.toml)
data=$(echo "${CARGO_HOME:-$HOME/.cargo}"/git/checkouts/ngosen-*/"$rev"/data)
docker run --rm --platform linux/amd64 -v "$bin:/statusd-test:ro" -v "$data:/data:ro" -v "$PWD:/src:ro" -w /src alpine sh -c '
    apk add -q font-inter font-jetbrains-mono font-dejavu bash
    mkdir -p /usr/local/share/statusd
    cp /data/diacritics.* /data/english-common.txt /data/keep-words.txt /usr/share/fonts/dejavu/DejaVuSans.ttf /usr/local/share/statusd/
    exec /statusd-test "$@"' sh "$@"
