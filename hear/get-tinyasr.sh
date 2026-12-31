#!/bin/sh
# Puts the source of tinyasr (https://github.com/dkaraush/tinyasr, Apache-2.0) into ./tinyasr, and with an argument the
# Vietnamese model into that directory: get-tinyasr.sh /usr/local/share/statusd/asr
# Not a git dependency of cargo: that would load the whole repository, 2 GB of models. The version on crates.io (0.1.0)
# is much older. To update: a new commit here, then build.
set -e
REV=c2e03f26442ab2e4b9e14c3919a85eede2f86d84
cd "$(dirname "$0")"
if [ "$(cat tinyasr/REV 2>/dev/null)" != $REV ]; then
    t=$(mktemp -d)
    git init -q "$t"
    git -C "$t" sparse-checkout set --no-cone /src/ /Cargo.toml /LICENSE /README.md
    git -C "$t" fetch -q --depth 1 --filter=blob:none https://github.com/dkaraush/tinyasr $REV
    git -C "$t" checkout -q FETCH_HEAD
    patch -s -p1 -d "$t" < tinyasr.patch
    rm -rf tinyasr "$t/.git"
    echo $REV > "$t/REV"
    mv "$t" tinyasr
    chmod 755 tinyasr
fi
[ -n "$1" ] || exit 0
mkdir -p "$1"
for f in vi.tzf silero_vad.onnx; do
    [ -s "$1/$f" ] && continue
    curl -fsSL --retry 3 "https://raw.githubusercontent.com/dkaraush/tinyasr/$REV/models/$f.gz" | gzip -d > "$1/$f.part"
    mv "$1/$f.part" "$1/$f"
done
