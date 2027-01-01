#!/bin/sh
# build.sh THU-MUC: build app Rust trong /opt/work/apps/THU-MUC và đặt chương trình vào đó với tên "app".
set -eu
apps=$(cd "$(dirname "$0")/.." && pwd)
name=$(basename "${1:?cách dùng: build.sh THU-MUC}")
command -v cargo > /dev/null || { echo "chưa có Rust: doas apk add rust cargo" >&2; exit 1; }
cd "$apps/$name"
cargo build --release
# Đặt bên cạnh rồi đổi tên: app đang chạy không bị hỏng
cp "$apps/.target/release/$name" app.new
mv app.new app
echo "xong: $apps/$name/app. Xem thử: /usr/local/sbin/statusd --try $apps/$name --shot /tmp/$name.png"
