#!/bin/sh
# Bikin paket siap pakai: dist/yaho-x86_64.tar.gz dan hash-nya. Tanpa Nix.
# Jalankan di sistem paling tua yang didukung (openSUSE Leap 16.1), karena GTK dan glibc-nya
# dipakai dari sistem. Butuh: gcc cargo meson ninja gtk4-devel pam-devel wayland-protocols-devel checkpolicy
set -eu
cd "$(dirname "$0")/.."
unset YAHO_TEST_DIR # cuma buat tes
work=$PWD/target/dist
shell=1.3.0
shell_hash=1ebb01ab14e98afd1727f68f64981c37bd23305b1f131f5667c02b94cf593192

scripts/fetch-models.sh

# gtk4-layer-shell gak ada di openSUSE, jadi ikut dibawa
if [ ! -e "$work/shell/lib/libgtk4-layer-shell.so.0" ]; then
    mkdir -p "$work/src"
    curl -fsSL --retry 3 -o "$work/src/shell.tar.gz" "https://github.com/wmww/gtk4-layer-shell/archive/v$shell.tar.gz"
    echo "$shell_hash  $work/src/shell.tar.gz" | sha256sum -c --quiet
    tar -xzf "$work/src/shell.tar.gz" -C "$work/src"
    meson setup --wipe "$work/src/build" "$work/src/gtk4-layer-shell-$shell" --prefix="$work/shell" --libdir=lib --buildtype=release \
        -Dexamples=false -Ddocs=false -Dtests=false -Dintrospection=false -Dvapi=false
    meson install -C "$work/src/build" --quiet
fi

cargo build --release --locked &
rest=$!
PKG_CONFIG_PATH="$work/shell/lib/pkgconfig" YAHO_WTYPE=/usr/bin/wtype CARGO_TARGET_DIR="$work/window" \
    RUSTFLAGS='-C link-arg=-Wl,-rpath,$ORIGIN/../lib' cargo build --release --locked -p yaho-window
wait "$rest"

new=$(mktemp -d)
trap 'rm -r "$new"' EXIT
p=$new/yaho
mkdir -p "$p/bin" "$p/desktop/bin" "$p/desktop/lib" "$p/models" "$p/licenses"
cp target/release/yaho target/release/yaho-oni target/release/libpam_yaho.so "$p/bin/"
cp target/release/yaho-agent "$work/window/release/yaho-window" "$work/window/release/yaho-vault" "$work/window/release/yaho-passkey" "$p/desktop/bin/"
cp -L "$work/shell/lib/libgtk4-layer-shell.so.0" "$p/desktop/lib/"
strip "$p/desktop/lib/libgtk4-layer-shell.so.0"
cp models/yunet.onnx models/sface.onnx "$p/models/"
cp -r install.sh system extension "$p/"
cp LICENSE "$p/licenses/yaho"
scripts/licenses.sh >"$p/licenses/rust-libraries"
grep -q 'Apache License' "$p/licenses/rust-libraries" # juga lisensi SFace
echo "models/yunet.onnx: MIT. models/sface.onnx: Apache 2.0, see rust-libraries for the text. Both from https://github.com/opencv/opencv_zoo" >"$p/licenses/models"
cp "$work/src/gtk4-layer-shell-$shell/LICENSE" "$p/licenses/gtk4-layer-shell"
checkmodule -M -m -o "$new/yaho.mod" system/yaho.te >/dev/null
semodule_package -o "$p/system/yaho.pp" -m "$new/yaho.mod"
mkdir -p dist
tar -czf dist/yaho-x86_64.tar.gz --owner=0 --group=0 --numeric-owner -C "$new" yaho
(cd dist && sha256sum yaho-x86_64.tar.gz >yaho-x86_64.tar.gz.sha256)
ls -lh dist
