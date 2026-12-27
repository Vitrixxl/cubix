#!/bin/sh
# Builds the app people download from the landing page into a directory: ./package.sh <dir>
#   <dir>/qbix-arm64.apk    Android, on a phone
#   <dir>/qbix.apk          Android on any processor (x86_64 too), which the apps installed before the other existed update to
#   <dir>/app.bin, app.json   the app as WebAssembly, which the phones that have it run without installing anything (guest/)
# The desktop app is not served: it is built where it runs (install.sh).
# CARGO_TARGET_DIR is honoured, so a deployment's checkout can reuse this one's build.
set -e
dest=$(realpath -m "$1")
cd "$(dirname "$0")"
mkdir -p "$dest"
./android/build.sh all
(cd "${CARGO_TARGET_DIR:-target}" && cp qbix.apk qbix-arm64.apk qbix.json "$dest/")
# Not made here for want of the key or of the target, the phones have this build from their installer, as before.
./guest/build.sh "$dest" || { rm -f "$dest/app.bin" "$dest/app.json"; echo "Warning: no WebAssembly build: the phones will have to install the APK." >&2; }
ls -la "$dest"
