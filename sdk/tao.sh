#!/bin/sh
# tao.sh THU-MUC "Tên hiện ra": tạo một app mới từ mẫu, trong /opt/work/apps/THU-MUC. Sau đó: sh build.sh THU-MUC
set -eu
sdk=$(cd "$(dirname "$0")" && pwd)
name=${1:-}
label=${2:-$name}
case "$name" in
    [a-z]*) ;;
    *) echo "cách dùng: tao.sh THU-MUC \"Tên hiện ra\"; THU-MUC bắt đầu bằng chữ thường không dấu" >&2; exit 1 ;;
esac
case "$name$label" in *[\"\\\&\|]*) echo "tên không được có \" \\ & |" >&2; exit 1 ;; esac
case "$name" in *[!a-z0-9-]*) echo "THU-MUC chỉ có a-z, 0-9 và -" >&2; exit 1 ;; esac
dir=$sdk/../$name
mkdir "$dir" # dừng ở đây nếu đã có
cp -R "$sdk/mau/src" "$dir/"
sed "s|TEN|$name|" "$sdk/mau/Cargo.toml" > "$dir/Cargo.toml"
sed "s|NHAN|$label|" "$sdk/mau/app.json" > "$dir/app.json"
echo "đã tạo $(cd "$dir" && pwd)"
