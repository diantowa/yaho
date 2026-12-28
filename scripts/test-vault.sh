#!/bin/sh
# Membuat vault percobaan berisi sandi palsu. Sandi utamanya: test
#   scripts/test-vault.sh BERKAS.kdbx
set -eu
file=${1:?"usage: scripts/test-vault.sh FILE.kdbx"}
[ ! -e "$file" ] || { echo "$file already exists"; exit 1; }
mkdir -p "$(dirname "$file")"
printf 'test\ntest\n' | keepassxc-cli db-create -q -p "$file"
add() { # judul user situs sandi
    printf 'test\n%s\n' "$4" | keepassxc-cli add -q -u "$2" --url "$3" -p "$file" "$1"
}
printf 'test\n' | keepassxc-cli mkdir -q "$file" Work
add "GitHub" "budi" "https://github.com/login" 'fake-Gh1!pass'
add "Google" "budi@example.com" "https://accounts.google.com" 'fake "quotes" & $pace'
add "Tokopedia" "budi@example.com" "https://www.tokopedia.com" 'fake-Tk3'
add "Bank" "0812000111" "https://ib.example-bank.co.id" 'fake-ünïcode-4'
add "Work/GitLab" "budi.w" "https://gitlab.example.com" 'fake-Gl5'
add "Old forum" "budi" "https://forum.example.net" 'fake-old'
printf 'test\n' | keepassxc-cli rm -q "$file" "Old forum" # masuk tempat sampah
echo "Made $file, master password: test"
