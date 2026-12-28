#!/bin/sh
# ./install.sh          pasang atau perbarui, lalu lanjut ke `yaho setup` kalau belum aktif
# ./install.sh remove   kembalikan setelan login dan copot yaho
# Dari repo semuanya dibangun dulu. Di paket dari scripts/release.sh sudah ada bin/ dan desktop/.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
lib=/usr/local/libexec
module=/usr/lib64/security/pam_yaho.so
policy=/usr/share/polkit-1/actions/org.yaho.passkey.policy
unit=/etc/systemd/system/yaho-oni.service
share=/usr/local/share/yaho
desktop=/usr/local/lib/yaho # jendela dari paket; yang dari repo ada di nix store
ready=; [ -x "$here/bin/yaho-oni" ] && ready=1

label() { if command -v restorecon >/dev/null; then restorecon -R "$@"; fi; }

# ---------------------------------------------------------------- bagian root
case "${1:-}" in
root-install)
    out="$here/target/release"
    [ -z "$ready" ] || out="$here/bin"
    install -d "$lib" "$share/extension"
    install -m 755 "$out/yaho-oni" "$lib/yaho-oni"
    install -m 755 "$here/system/login.sh" "$lib/yaho-login"
    install -m 755 "$out/yaho" /usr/local/bin/yaho
    # ditukar sekaligus: sudo bisa sedang memakainya
    install -m 755 "$out/libpam_yaho.so" "$module.new"
    mv "$module.new" "$module"
    "$lib/yaho-login" update
    install -m 644 "$here/models/yunet.onnx" "$here/models/sface.onnx" "$share/"
    install -m 644 "$here/extension/manifest.json" "$here/extension/background.js" "$here/extension/icon.png" "$here/extension/asleep.png" "$share/extension/"
    install -m 755 "$here/install.sh" "$share/install.sh" # buat `yaho remove`
    if [ -n "$ready" ]; then
        install -d "$desktop/bin" "$desktop/lib"
        install -m 755 "$here"/desktop/bin/* "$desktop/bin/"
        install -m 644 "$here"/desktop/lib/* "$desktop/lib/"
        label "$desktop"
    fi
    install -m 644 "$here/system/yaho-oni.service" "$unit"
    install -m 644 "$here/system/org.yaho.passkey.policy" "$policy"
    label "$lib/yaho-oni" "$lib/yaho-login" /usr/local/bin/yaho "$share" "$module" "$unit" "$policy"
    if [ -x /usr/sbin/semodule ]; then
        tmp=$(mktemp -d)
        if [ -n "$ready" ]; then
            cp "$here/system/yaho.pp" "$tmp/"
        else
            checkmodule -M -m -o "$tmp/yaho.mod" "$here/system/yaho.te"
            semodule_package -o "$tmp/yaho.pp" -m "$tmp/yaho.mod"
        fi
        /usr/sbin/semodule -i "$tmp/yaho.pp"
        rm -r "$tmp"
    fi
    systemctl daemon-reload
    systemctl enable --quiet yaho-oni.service
    systemctl restart yaho-oni.service
    exit
    ;;
root-remove)
    if [ -x "$lib/yaho-login" ]; then "$lib/yaho-login" off; fi
    # modulnya baru boleh hilang kalau gak ada login yang masih menunjuk ke situ
    if left=$(grep -lE '^[^#]*(pam_yaho|common-auth-yaho)' /etc/pam.d/* | grep -v '/common-auth-yaho$'); then
        echo "Still used by: $left"
        echo "Take yaho out of there first. Nothing was removed."
        exit 1
    fi
    systemctl disable --quiet --now yaho-oni.service || true
    rm -f /etc/pam.d/common-auth-yaho "$module" "$unit" "$policy" "$lib/yaho-oni" "$lib/yaho-login" /usr/local/bin/yaho \
        "$share/yunet.onnx" "$share/sface.onnx" "$share/install.sh" "$share/extension/manifest.json" "$share/extension/background.js" "$share/extension/icon.png" "$share/extension/asleep.png" \
        "$desktop/lib/libgtk4-layer-shell.so.0"
    for b in agent window vault passkey; do rm -f "$desktop/bin/yaho-$b"; done
    for d in "$share/extension" "$share" "$desktop/bin" "$desktop/lib" "$desktop"; do rmdir "$d" 2>/dev/null || true; done
    systemctl daemon-reload
    if [ -x /usr/sbin/semodule ]; then /usr/sbin/semodule -r yaho || true; fi
    exit
    ;;
"" | remove) ;;
*) echo "./install.sh | ./install.sh remove"; exit 2 ;;
esac

# ---------------------------------------------------------------- bagian user
if [ "$(id -u)" = 0 ]; then
    echo "Please run this without sudo. It asks for your password when it needs it."
    exit 1
fi
state="${XDG_STATE_HOME:-$HOME/.local/state}/yaho"
own="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/yaho-agent.service"
config="${XDG_CONFIG_HOME:-$HOME/.config}"
browsers="net.imput.helium chromium google-chrome"
# dots punya unit sendiri buat dialog polkit, dan itu yang menjalankan yaho-agent
theirs() { systemctl --user cat polkit-agent.service >/dev/null 2>&1; }

if [ "${1:-}" = remove ]; then
    sudo "$here/install.sh" root-remove
    if [ -f "$own" ]; then
        systemctl --user disable --quiet --now yaho-agent.service || true
        rm "$own"
        systemctl --user daemon-reload
    fi
    for b in $browsers; do rm -f "$config/$b/NativeMessagingHosts/org.yaho.passkey.json"; done
    rm -f "$state/desktop"
    if [ -L "$HOME/.local/bin/yaho-vault" ]; then rm "$HOME/.local/bin/yaho-vault"; fi
    if theirs; then systemctl --user restart polkit-agent.service || true; fi
    echo "If you loaded the yaho extension, remove it in helium://extensions."
    echo "yaho is removed. Your face numbers are still there. To delete them: sudo rm -r /var/lib/yaho"
    exit 0
fi

missing=
need() { command -v "$1" >/dev/null || missing="$missing\n  $1: $2"; }
[ "$(uname -m)" = x86_64 ] || { echo "yaho needs a 64-bit Intel or AMD computer for now."; exit 1; }
if [ -n "$ready" ]; then
    if ldd "$here/desktop/bin/yaho-window" 2>/dev/null | grep -q "not found"; then
        echo "GTK 4 is needed first: sudo zypper install libgtk-4-1"
        exit 1
    fi
    # percuma dipasang tanpa kameranya; ini gak menyalakan kamera
    if [ ! -x "$lib/yaho-login" ] && ! "$here/bin/yaho" scan; then
        echo "yaho needs a built-in Windows Hello infrared camera. Nothing was installed."
        exit 1
    fi
elif [ ! -f "$here/Cargo.toml" ]; then
    echo "This copy can only remove yaho: yaho remove"
    exit 1
else
    need cargo "https://rustup.rs"
    need nix "https://nixos.org/download (builds the window)"
    need cc "sudo zypper install gcc"
    need curl "sudo zypper install curl"
    [ -e /usr/lib64/libpam.so ] || missing="$missing\n  libpam: sudo zypper install pam-devel"
    if [ -x /usr/sbin/semodule ]; then need checkmodule "sudo zypper install checkpolicy"; fi
    if [ -n "$missing" ]; then
        printf "These are needed first:$missing\n"
        exit 1
    fi
fi

mkdir -p "$state"
if [ -n "$ready" ]; then
    echo "==> 1/3 Already built"
else
    echo "==> 1/3 Building (the first time takes a few minutes)"
    "$here/scripts/fetch-models.sh"
    # jendelanya dibangun bersamaan dengan sisanya
    nix --extra-experimental-features 'nix-command flakes' build "$here#desktop" --out-link "$state/desktop" &
    window=$!
    trap 'kill "$window" 2>/dev/null || true' EXIT
    (cd "$here" && cargo build --release --locked)
    wait "$window"
    trap - EXIT
fi

echo "==> 2/3 Installing (this does not change how you log in)"
sudo "$here/install.sh" root-install
[ -z "$ready" ] || ln -sfn "$desktop" "$state/desktop"
if theirs; then
    systemctl --user restart polkit-agent.service
else
    mkdir -p "$(dirname "$own")"
    cat >"$own" <<UNIT
[Unit]
Description=yaho window for sudo and app dialogs
PartOf=graphical-session.target
After=graphical-session.target

[Service]
ExecStart="$state/desktop/bin/yaho-agent"
Restart=on-failure
RestartSec=3

[Install]
WantedBy=graphical-session.target
UNIT
    systemctl --user daemon-reload
    systemctl --user enable --quiet yaho-agent.service
    systemctl --user restart yaho-agent.service
fi
mkdir -p "$HOME/.local/bin"
ln -sfn "$state/desktop/bin/yaho-vault" "$HOME/.local/bin/yaho-vault"
# siapa yang boleh dipanggil ekstensi passkey; ID-nya dari "key" di extension/manifest.json
for b in $browsers; do
    [ -d "$config/$b" ] || continue
    mkdir -p "$config/$b/NativeMessagingHosts"
    cat >"$config/$b/NativeMessagingHosts/org.yaho.passkey.json" <<JSON
{
  "name": "org.yaho.passkey",
  "description": "yaho passkeys",
  "path": "$state/desktop/bin/yaho-passkey",
  "type": "stdio",
  "allowed_origins": ["chrome-extension://coagonpbdjkmkfdggnipogafmfoaaeea/"]
}
JSON
done
# yaho-agent perlu sebentar buat mendaftar ke polkit
for _ in 1 2 3 4 5 6 7 8 9 10; do
    /usr/local/bin/yaho status | grep -q '^ok Window' && break
    sleep 0.3
done

echo "==> 3/3 Setting up"
if "$lib/yaho-login" is-on; then
    echo "yaho was already on, so your settings stay as they are."
else
    /usr/local/bin/yaho setup
fi
echo
/usr/local/bin/yaho status
