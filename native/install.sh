#!/bin/sh
# Builds Qbix from this checkout and installs it for this user: the app in ~/.local/bin, its launcher and icon where
# the desktop finds them. It needs Rust (https://rustup.rs).
#   git clone --depth 1 https://github.com/Vitrixxl/cubix && cubix/native/install.sh
set -e
cd "$(dirname "$0")"
command -v cargo >/dev/null || { echo "Qbix is built with Rust: install it from https://rustup.rs, then run this again." >&2; exit 1; }
# sccache, where it is installed, keeps what was compiled from one build to the next.
command -v sccache >/dev/null && export RUSTC_WRAPPER=sccache
cargo build --release -p qbix-host --bin qbix
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/512x512/apps
install -m 755 "${CARGO_TARGET_DIR:-target}/release/qbix" ~/.local/bin/qbix
cp ../desktop/renderer/pwa/icon-512.png ~/.local/share/icons/hicolor/512x512/apps/qbix.png
printf '[Desktop Entry]\nType=Application\nName=Qbix\nComment=Speedcubing timer and algorithm trainer\nExec=%s/.local/bin/qbix\nIcon=qbix\nCategories=Game;Utility;\nTerminal=false\n' "$HOME" > ~/.local/share/applications/qbix.desktop
echo "Qbix is installed: open it from your applications, or run ~/.local/bin/qbix"
