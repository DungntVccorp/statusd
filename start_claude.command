#!/bin/bash
# Khởi động Claude Code với token lấy từ `claude setup-token` (bản cho Linux/Alpine).
# Token đọc từ file .env nằm cùng thư mục với script này:
#     CLAUDE_CODE_OAUTH_TOKEN=sk-ant-oat01-...
# Cách chạy:
#   - Trên máy:   /opt/work/start_claude.command
#   - Từ máy khác: ssh -t tablet@192.168.1.166 /opt/work/start_claude.command
#   - Tham số thêm vào được chuyển nguyên cho claude (ví dụ: --continue).
# Chạy bằng root cũng được: script tự chuyển sang chủ của thư mục này (user đã cài Claude).

set -u

SCRIPT_PATH="$(readlink -f "${BASH_SOURCE[0]}")"
SCRIPT_DIR="$(dirname "$SCRIPT_PATH")"
ENV_FILE="$SCRIPT_DIR/.env"

fail() {
    echo "LỖI: $1" >&2
    exit 1
}

# Claude Code được cài cho một user thường, không cho root: chạy lại bằng chủ thư mục
if [ "$(id -u)" = "0" ]; then
    OWNER="$(stat -c %U "$SCRIPT_DIR" 2>/dev/null)"
    [ -n "$OWNER" ] && [ "$OWNER" != "root" ] ||
        fail "đang là root và $SCRIPT_DIR thuộc root: chạy script bằng user đã cài Claude (gõ exit để về user đó)."
    echo "Đang là root: chuyển sang user $OWNER để chạy Claude Code."
    # User kia không vào được thư mục nhà của root: đứng ở thư mục chứa script
    [ "$PWD" = "$HOME" ] && cd "$SCRIPT_DIR"
    # BusyBox su đọc cả tham số sau tên user như tùy chọn của nó: gói hết vào -c
    exec su -s /bin/bash -c "exec $(printf '%q ' "$SCRIPT_PATH" "$@")" "$OWNER"
fi

[ -f "$ENV_FILE" ] || fail "không thấy file $ENV_FILE (tạo file .env rồi dán token vào)."
[ -r "$ENV_FILE" ] || fail "không đọc được $ENV_FILE (file thuộc $(stat -c %U "$ENV_FILE")): sửa quyền bằng root."

# Đọc đúng một biến, không `source` file .env để tránh chạy lệnh lạ trong đó.
# Chấp nhận: dòng trống, dòng chú thích #, tiền tố `export `, dấu nháy, xuống dòng kiểu Windows.
TOKEN=""
while IFS= read -r line || [ -n "$line" ]; do
    line="${line%$'\r'}"
    line="${line#"${line%%[![:space:]]*}"}"          # bỏ khoảng trắng đầu dòng
    case "$line" in ''|'#'*) continue ;; esac
    line="${line#export }"
    key="${line%%=*}"
    key="${key%"${key##*[![:space:]]}"}"             # bỏ khoảng trắng cuối tên biến
    [ "$key" = "CLAUDE_CODE_OAUTH_TOKEN" ] || continue
    val="${line#*=}"
    val="${val#"${val%%[![:space:]]*}"}"
    val="${val%"${val##*[![:space:]]}"}"
    case "$val" in
        \"*\") val="${val#\"}"; val="${val%\"}" ;;
        \'*\') val="${val#\'}"; val="${val%\'}" ;;
    esac
    TOKEN="$val"
done < "$ENV_FILE"

[ -n "$TOKEN" ] || fail "CLAUDE_CODE_OAUTH_TOKEN trong $ENV_FILE đang trống."
case "$TOKEN" in
    sk-ant-oat*) ;;
    *) echo "Cảnh báo: token không bắt đầu bằng sk-ant-oat, có thể không phải token của setup-token." >&2 ;;
esac

# File .env chứa token: chỉ chủ file được đọc (Linux: stat -c, macOS: stat -f)
MODE="$(stat -c %a "$ENV_FILE" 2>/dev/null || stat -f %Lp "$ENV_FILE" 2>/dev/null || echo 600)"
if [ "${MODE: -2}" != "00" ]; then
    if [ -O "$ENV_FILE" ]; then
        chmod 600 "$ENV_FILE" && echo "Đã khóa quyền đọc file .env (chmod 600)."
    else
        echo "Cảnh báo: $ENV_FILE ai cũng đọc được nhưng không thuộc bạn; khóa lại bằng root: chmod 600 $ENV_FILE" >&2
    fi
fi

# Tìm lệnh claude (phiên SSH cũ hoặc su có thể thiếu PATH)
CLAUDE_BIN="$(command -v claude || true)"
if [ -z "$CLAUDE_BIN" ]; then
    for c in "$HOME/.local/bin/claude" "$HOME/.claude/local/claude" /usr/local/bin/claude /usr/bin/claude; do
        [ -x "$c" ] && CLAUDE_BIN="$c" && break
    done
fi
[ -n "$CLAUDE_BIN" ] || fail "không tìm thấy lệnh claude. Cài Claude Code trước rồi chạy lại."

# Chạy từ thư mục nhà (ssh -t ... hoặc su) thì chuyển về thư mục chứa script
[ "$PWD" = "$HOME" ] && [ "$SCRIPT_DIR" != "$HOME" ] && cd "$SCRIPT_DIR"

export CLAUDE_CODE_OAUTH_TOKEN="$TOKEN"
# API key (nếu có sẵn trong máy) được ưu tiên hơn token, nên bỏ đi trong phiên này
unset ANTHROPIC_API_KEY ANTHROPIC_AUTH_TOKEN
# Alpine (musl): dùng ripgrep của hệ thống
export USE_BUILTIN_RIPGREP=0

echo "Đã nạp token (...${TOKEN: -4}). Mở Claude Code tại: $PWD"
exec "$CLAUDE_BIN" "$@"
