#!/bin/sh
# Builds the app people download from the landing page into a directory: ./package.sh <dir>
#   <dir>/qbix.apk    Android (arm64 and x86_64)
# The desktop app is not served: it is built where it runs (install.sh).
# CARGO_TARGET_DIR is honoured, so a deployment's checkout can reuse this one's build.
set -e
dest=$(realpath -m "$1")
cd "$(dirname "$0")"
mkdir -p "$dest"
./android/build.sh all
cp "${CARGO_TARGET_DIR:-target}/qbix.apk" "${CARGO_TARGET_DIR:-target}/qbix.json" "$dest/"
ls -la "$dest"
