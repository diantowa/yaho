#!/bin/sh
# curl -fsSL https://raw.githubusercontent.com/diantowa/yaho/main/get.sh | sh
# Mengunduh yaho yang sudah jadi, mencocokkan hash-nya, lalu menjalankan install.sh di dalamnya.
set -eu
repo=diantowa/yaho
from="${YAHO_FROM:-https://github.com/$repo/releases/latest/download}" # bisa diganti buat tes

stop() { echo "$*" >&2; exit 1; }

# semuanya di dalam fungsi: kalau unduhan skrip ini putus di tengah, gak ada yang jalan
main() {
    [ "$(id -u)" != 0 ] || stop "Please run this without sudo. It asks for your password when it needs it."
    [ "$(uname -m)" = x86_64 ] || stop "yaho needs a 64-bit Intel or AMD computer for now."
    system=$(. /etc/os-release && echo "$ID $VERSION_ID")
    if [ "$system" != "opensuse-leap 16.1" ] && [ -z "${YAHO_ANYWAY:-}" ]; then
        stop "yaho is only tested on openSUSE Leap 16.1, and this is $system. Nothing was installed."
    fi
    tmp=$(mktemp -d)
    trap 'rm -rf "${tmp:?}"' EXIT
    trap 'exit 1' INT HUP TERM
    echo "Downloading yaho"
    file=yaho-x86_64.tar.gz
    curl -fL --progress-bar --retry 3 -o "$tmp/$file" "$from/$file" || stop "The download failed. Nothing was installed."
    curl -fsSL --retry 3 -o "$tmp/$file.sha256" "$from/$file.sha256" || stop "The download failed. Nothing was installed."
    (cd "$tmp" && sha256sum -c --status "$file.sha256") || stop "The download is damaged. Nothing was installed. Please try again."
    tar --no-same-owner -xzf "$tmp/$file" -C "$tmp"
    # stdin-nya skrip ini sendiri, padahal pemasangannya bertanya ke user
    if (: </dev/tty) 2>/dev/null; then
        "$tmp/yaho/install.sh" </dev/tty
    else
        "$tmp/yaho/install.sh" </dev/null
    fi
}
main
