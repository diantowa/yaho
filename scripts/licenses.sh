#!/bin/sh
# Menulis lisensi semua library Rust yang ikut di paket ke stdout. Butuh crate-nya sudah diunduh.
set -eu
cd "$(dirname "$0")/.."
src=${CARGO_HOME:-$HOME/.cargo}/registry/src
line=================================================================
echo "yaho contains these Rust libraries. Thank you to everyone who wrote them."
cargo tree --workspace --locked -e normal --target x86_64-unknown-linux-gnu --prefix none --format '{p}|{l}|{r}' |
    sed 's/ (\*)$//; s/ (proc-macro)//' | grep -v '(/' | sort -u |
    while IFS='|' read -r package license home; do
        name=${package% v*}
        printf '\n%s\n%s\nLicence: %s\n%s\n' "$line" "$package" "$license" "$home"
        found=
        for f in "$src"/*/"$name-${package##* v}"/*; do
            case "${f##*/}" in
            [Ll][Ii][Cc][Ee][Nn][SsCc][Ee]* | COPYING* | COPYRIGHT* | NOTICE* | UNLICENSE*)
                [ -f "$f" ] || continue
                printf '\n--- %s\n' "${f##*/}"
                cat "$f"
                found=1
                ;;
            esac
        done
        [ -n "$found" ] || echo "(It comes without a licence file. See its home page.)"
    done
