#!/bin/sh
# Builds the app people download from the landing page into a directory: ./package.sh <dir> [build]
#   <dir>/app.bin, app.json   the app as WebAssembly, which the phones that have it run without installing anything (guest/)
#   <dir>/qbix-arm64.apk    Android, on a phone
#   <dir>/qbix.apk          Android on any processor (x86_64 too), which the apps installed before the other existed update to
# With the build of the APKs the site has already, they are only made again when what they alone bring changed since: the
# installed app runs the WebAssembly of this commit all the same.
#   and what desktop/pack.sh says: the AppImage, the .deb and its repository, Arch's PKGBUILD, Windows' program
# What cannot be made here, for want of a tool or of a key, is left as the site has it.
# CARGO_TARGET_DIR is honoured, so a deployment's checkout can reuse this one's build.
set -e
dest=$(realpath -m "$1")
cd "$(dirname "$0")"
mkdir -p "$dest"
# What the installed app does itself, whatever it runs: its window, Android's side, the engine and what the app asks of it.
host="host vm served compile android vendor Cargo.toml Cargo.lock core/Cargo.toml ui/Cargo.toml ui/src/engine.rs ui/src/frame.rs ui/src/pictures.rs ui/src/system.rs ui/src/system
  core/src/heavy.rs core/src/host.rs core/src/net.rs core/src/steps.rs core/src/wire.rs ../scrambler"
# Whether the APKs of a build still do: its number is the minute of its commit.
still() {
  [ -n "$1" ] || return 1
  commit=$(git log --format='%H %ct' -- . | awk -v build="$1" 'int($2 / 60) == build { print $1; exit }')
  [ -n "$commit" ] && git diff --quiet "$commit" HEAD -- $host
}
# Not made here for want of the key or of the target, the phones have this build from their installer, as before.
./guest/build.sh "$dest" || { rm -f "$dest/app.bin" "$dest/app.json"; echo "Warning: no WebAssembly build: the phones will have to install the APK." >&2; }
if [ -f "$dest/app.json" ] && still "$2"; then
  echo "The APKs of build $2 stay: what is installed did not change."
else
  ./android/build.sh all
  (cd "${CARGO_TARGET_DIR:-target}" && cp qbix.apk qbix-arm64.apk qbix.json "$dest/")
fi
# The computers' programs, of this same build: made anew at each deployment, which costs nothing when nothing changed.
{ ./desktop/build.sh "$dest" all && ./desktop/pack.sh "$dest"; } || { rm -f "$dest/qbix" "$dest/qbix.exe" "$dest/build"; echo "Warning: no program for Linux and Windows: the site keeps those it has." >&2; }
ls -la "$dest"
