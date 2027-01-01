#!/bin/sh
# install.sh: install statusd on the phone, from the directory package.sh made. Run as root on the phone:
#
#   sh install.sh DEVICE           DEVICE is a directory of deploy/: n61 (iPhone 6), lotuss3 (VNPT Lotus S3)
#
# It starts at the next boot, or now with: rc-service statusd restart
# The fonts come from Alpine's mirror, unless they are installed already.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
device=${1:-}
if [ -z "$device" ] || [ ! -f "$here/deploy/$device/statusd.initd" ]; then
    echo "usage: install.sh DEVICE, one of: $(ls "$here/deploy" | tr '\n' ' ')" >&2
    exit 1
fi
[ -f "$here/statusd" ] || { echo "install: no statusd here, run package.sh on a computer first" >&2; exit 1; }

share=/usr/local/share/statusd
mkdir -p /usr/local/sbin /usr/local/bin "$share" /var/lib/statusd
# Beside the old file, then over it: a running program cannot be written to
put() { cp "$1" "$2.new"; chown root:root "$2.new"; chmod "${3:-755}" "$2.new"; mv "$2.new" "$2"; }
put "$here/statusd" /usr/local/sbin/statusd
put "$here/deploy/$device/statusd.initd" /etc/init.d/statusd

# Inter for the text, JetBrains Mono and DejaVu for Claude Code's terminal.
# Without the fonts only the information page is left.
apk add font-inter font-jetbrains-mono font-dejavu || echo "install: no fonts, statusd shows the information page only" >&2
# statusd keeps these files mapped, so they are replaced, never written over
[ ! -f /usr/share/fonts/dejavu/DejaVuSans.ttf ] || put /usr/share/fonts/dejavu/DejaVuSans.ttf "$share/DejaVuSans.ttf" 644
if [ -d "$here/data" ]; then
    for f in "$here"/data/*; do put "$f" "$share/$(basename "$f")" 644; done
else
    echo "install: no data, typing Vietnamese is left out" >&2
fi
if [ -f "$here/hear" ]; then
    put "$here/hear" /usr/local/bin/hear
    mkdir -p "$share/asr"
    cp "$here"/asr/* "$share/asr/" 2>/dev/null || echo "install: no asr, the microphone key will not work" >&2
    apk add alsa-utils || true
fi

# What only one phone needs
case "$device" in
    # Minimal Alpine's touch keyboard for the console would draw over statusd, which has its own
    n61) rc-update del orchard-keyboard default 2>/dev/null || true ;;
esac
[ -x /usr/local/bin/display ] || echo "install: no /usr/local/bin/display, statusd cannot turn the screen on and off (README.md)" >&2
rc-update add statusd default
echo "install: done"
