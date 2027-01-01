#!/bin/sh
# test.sh: run the tests in an Alpine container (Docker), with the fonts and typing tables they read.
# For a computer with an x86_64 processor; once before: rustup target add x86_64-unknown-linux-musl
# Arguments go on to the test program, such as the name of a test.
set -eu
cd "$(dirname "$0")"
T=x86_64-unknown-linux-musl
cargo test --locked --no-run --target $T
bin=$(cargo test --locked --no-run --target $T 2>&1 | sed -n 's/.*Executable.*(\(.*\))$/\1/p')
rev=$(sed -n 's/^ngosen-bamboo.*rev = "\(.......\).*/\1/p' Cargo.toml)
data=$(echo "${CARGO_HOME:-$HOME/.cargo}"/git/checkouts/ngosen-*/"$rev"/data)
# Through a pipe, not with -v: not every Docker on a Mac can read every folder
pack=$(mktemp -d)
trap 'rm -rf "$pack"' EXIT
cp "$bin" "$pack/statusd-test"
cp "$data"/diacritics.names "$data"/diacritics.timsen "$data"/english-common.txt "$data"/keep-words.txt "$pack/"
cp -R tests "$pack/"   # recorded output of Claude Code, read from the current directory
COPYFILE_DISABLE=1 tar -cf - -C "$pack" . | docker run --rm -i --platform linux/amd64 alpine sh -c '
    d=/usr/local/share/statusd
    mkdir -p $d && tar -xf - -C $d
    apk add -q font-inter font-jetbrains-mono font-dejavu bash
    cp /usr/share/fonts/dejavu/DejaVuSans.ttf $d/
    cd $d && exec ./statusd-test "$@"' sh "$@"
