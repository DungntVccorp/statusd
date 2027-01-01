#!/bin/sh
# package.sh: build statusd on a computer and gather all a phone needs in out/statusd/, the same for every phone.
# Copy that directory to the phone and run its install.sh there, as root.
#
#   sh package.sh [--no-hear]      --no-hear leaves out speech to text (its model is 43 MB)
set -eu
cd "$(dirname "$0")"
hear=1
case "${1:-}" in
    '') ;;
    --no-hear) hear= ;;
    *) echo "usage: package.sh [--no-hear]" >&2; exit 1 ;;
esac
T=aarch64-unknown-linux-musl
out=out/statusd

cargo build --release --locked
rm -rf "$out"
mkdir -p "$out/data"
cp "${CARGO_TARGET_DIR:-target}/$T/release/statusd" "$out/"
# The typing tables, 14 MB, from the commit of Ngó Sen that Cargo.toml names
rev=$(sed -n 's/^ngosen-bamboo.*rev = "\(.......\).*/\1/p' Cargo.toml)
ngosen=$(echo "${CARGO_HOME:-$HOME/.cargo}"/git/checkouts/ngosen-*/"$rev")
mkdir -p "$out/licenses/data"
cp -R "$ngosen/LICENSES/." "$out/licenses/"
for f in diacritics.names diacritics.timsen english-common.txt keep-words.txt; do
    cp "$ngosen/data/$f" "$out/data/"
    cp "$ngosen/data/$f.license" "$out/licenses/data/"
done
if [ -n "$hear" ]; then
    sh hear/get-tinyasr.sh "$PWD/$out/asr"
    (cd hear && cargo build --release --locked)
    cp "${CARGO_TARGET_DIR:-hear/target}/$T/release/hear" "$out/"
    cp hear/tinyasr/LICENSE "$out/licenses/tinyasr.txt"
fi
cp -R install.sh start_claude.command LICENSE deploy sdk "$out/"
du -sh "$out"
