#!/bin/sh
# Setelan login: yaho buat sudo dan dialog aplikasi. Dipanggil lewat `yaho on|off`.
#   on      pasang, coba bareng user, dan kembalikan kalau gak berhasil
#   off     kembalikan seperti semula
#   update  perbarui aturan yang sudah terpasang (dipakai install.sh)
#   is-on   0 kalau semua tempat memakai yaho
set -eu
pam=/etc/pam.d
files="sudo sudo-i polkit-1"
backup=/var/lib/yaho-backup

put() { # isi dari stdin, ditukar sekaligus supaya gak pernah setengah jadi
    cat >"$pam/$1.yaho-new"
    chmod 644 "$pam/$1.yaho-new"
    mv "$pam/$1.yaho-new" "$pam/$1"
    if command -v restorecon >/dev/null; then restorecon "$pam/$1"; fi
}
uses_yaho() { grep -q yaho "$pam/$1" 2>/dev/null; }
put_rule() { # abort = user membatalkan: berhenti, jangan minta sandi. Selain itu lanjut ke sandi
    put common-auth-yaho <<'PAM'
auth	[success=done new_authtok_reqd=done abort=die default=ignore]	pam_yaho.so
auth	include	common-auth
PAM
}
is_on() {
    for f in $files; do uses_yaho "$f" || return 1; done
}
restore() {
    bad=0
    for f in $files; do
        # kalau distro sudah mengganti berkasnya, jangan ditimpa salinan lama
        uses_yaho "$f" || continue
        if [ -s "$backup/$f" ]; then
            put "$f" <"$backup/$f"
        else
            echo "No copy of the old $pam/$f, so it was left alone."
            bad=1
        fi
    done
    [ "$bad" = 1 ] || echo "Login settings are back as they were."
    return "$bad"
}
try() { # sebagai user, di terminal ini; -k: jangan pakai izin sudo yang masih berlaku
    timeout --foreground 120 setpriv --reuid "$SUDO_UID" --regid "$SUDO_GID" --init-groups sudo -k true
}

case "${1:-}" in
is-on) is_on; exit ;;
off) restore; exit ;;
update) if [ -f "$pam/common-auth-yaho" ]; then put_rule; fi; exit ;;
on) ;;
*) echo "yaho-login on | off | update | is-on"; exit 2 ;;
esac

if is_on; then
    echo "yaho is already on for sudo and app dialogs."
    exit 0
fi
: "${SUDO_UID:?run this through: yaho on}"
for f in $files; do
    [ -f "$pam/$f" ] || { echo "$pam/$f is missing, so yaho can't be switched on here. Nothing was changed."; exit 1; }
done
[ -f /usr/lib64/security/pam_yaho.so ] || { echo "yaho is not installed completely. Run install.sh again."; exit 1; }

install -d -m 700 "$backup"
for f in $files; do
    uses_yaho "$f" || cp -a "$pam/$f" "$backup/$f"
done
# mulai sini, berhenti di mana pun berarti kembali seperti semula
trap 'echo; restore' EXIT
trap 'exit 1' INT HUP TERM
put_rule
for f in $files; do
    # Howdy atau common-auth biasa jadi yaho; baris account mencatat sandi yang benar
    new=$(sed -E 's/^(auth[[:space:]]+include[[:space:]]+)common-auth(-howdy)?[[:space:]]*$/\1common-auth-yaho/
        /^account[[:space:]].*pam_yaho/d
        0,/^account[[:space:]]/s/^account[[:space:]]/account  optional       pam_yaho.so\n&/' "$pam/$f")
    case "$new" in
    *common-auth-yaho*) printf '%s\n' "$new" | put "$f" ;;
    *) echo "$pam/$f looks different than expected."; exit 1 ;;
    esac
done

echo "Let's try it. If anything goes wrong, or you press Ctrl+C, everything goes back."
echo
echo "1/2  Your face: press Enter in the window and look at the camera."
try || { echo "That did not work."; exit 1; }
echo "2/2  Your password: choose \"Use password instead\" in the window."
try || { echo "That did not work."; exit 1; }
trap - EXIT
echo
echo "Done. yaho is on for sudo and app dialogs. To stop: yaho off"
