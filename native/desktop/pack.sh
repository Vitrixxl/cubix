#!/bin/sh
# Makes what the site offers under /download/ of the programs build.sh left in a folder: ./desktop/pack.sh <folder>
#   qbix-x86_64.AppImage            any Linux: downloaded, then replaced by the app itself, which reads
#   linux-x86_64.json               which build it is, its size and its sum, signed
#   apt/                            a repository of one package, for Debian and Ubuntu: apt/qbix_amd64.deb is downloaded, and has
#                                   the system take the next ones from there
#   qbix-linux-x86_64.tar.gz, PKGBUILD   Arch: `makepkg -si`
#   qbix-windows-x86_64.exe         what a person downloads on Windows
#   windows-x86_64.bin, .json       the same gzipped, which the app replaces itself with, and which build it is
# One of the two programs alone is packed alone. The programs themselves leave the folder: all that is left there is served.
#   QBIX_SITE    the site they come from and look at for the next ones (https://cubix.vitrixxl.fr)
# It signs where the keys are, which are nowhere else, both in ~/.local/share/qbix-toolchain: ota.pem, which the app knows by
# vm/ota.pub (guest/build.sh), and apt/, which the systems know by desktop/qbix.gpg. `./desktop/pack.sh key` made that one,
# once: lost, those who installed the .deb would have to install another by hand.
# Elsewhere it leaves what is to be signed, a few lines of text, in <folder>/unsigned: bring that folder alone to the keys,
# `./desktop/pack.sh sign <unsigned>`, and put what it makes there in its place (InRelease goes to apt/).
# Debian's tools come from a container, made here the first time (rdock).
set -e
RUNTIME=20251108
RUNTIME_SUM=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
refuse() { echo "$1" >&2; exit 1; }
[ "$1" ] || refuse "./desktop/pack.sh <folder>"
what=$1
[ "$what" = sign ] && shift
[ "$what" = key ] || out=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."
T=$HOME/.local/share/qbix-toolchain
site=${QBIX_SITE:-https://cubix.vitrixxl.fr}
who="Qbix <noreply@cubix.vitrixxl.fr>"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

command -v rdock >/dev/null || refuse "rdock is missing: Debian's tools run in a container of its."
# A machine that lends containers no users of its own (/etc/subuid) has none for apt to fetch as.
mkdir "$tmp/image"
cat > "$tmp/image/Dockerfile" <<END
FROM debian:trixie-slim
RUN echo 'APT::Sandbox::User "root";' > /etc/apt/apt.conf.d/00root && apt-get update && apt-get install -y --no-install-recommends apt-utils gnupg gpgv squashfs-tools && rm -rf /var/lib/apt/lists/* && mkdir -p -m 700 /run/user/0
END
tools=qbix-pack:$(sha256sum "$tmp/image/Dockerfile" | cut -c1-12)
rdock image inspect "$tools" >/dev/null 2>&1 || rdock build -t "$tools" "$tmp/image" >&2
# Runs a Debian tool in the folder of what is being made; gpg with the repository's key besides, which only it is shown.
debian() { rdock run --rm --network none -v "$tmp:/w" -w /w -e SOURCE_DATE_EPOCH="$at" "$tools" "$@"; }
gpg() { rdock run --rm --network none -v "$tmp:/w" -v "$T/apt:/key" -w /w "$tools" gpg --homedir /key --batch --yes --pinentry-mode loopback --passphrase '' "$@"; }

if [ "$what" = key ]; then
  [ ! -e desktop/qbix.gpg ] || refuse "desktop/qbix.gpg is there: the systems that have the .deb take nothing signed by another key."
  mkdir -m 700 "$T/apt"
  gpg --quiet --quick-generate-key "$who" ed25519 sign never
  gpg --export > desktop/qbix.gpg
  echo "The key is in $T/apt, for this machine alone: keep a copy of it in a safe place. Commit desktop/qbix.gpg, its public half."
  exit
fi

key=$T/ota.pem
keys() {
  [ -f "$key" ] && [ -d "$T/apt" ] || refuse "The keys are not here ($T): no app nor system takes an update that is not signed with them."
  [ "$(openssl pkey -in "$key" -pubout -outform DER | tail -c 32 | od -An -v -tx1 | tr -d ' \n')" = "$(cat vm/ota.pub)" ] || refuse "$key is not the key of vm/ota.pub."
}
# Signs what a folder ($1) says of each build: `<system>` holds its number, its weight and its sum. The app checks these very
# words (`Offer::said`, host/src/updates.rs).
sign() {
  for system in linux-x86_64 windows-x86_64; do
    [ -f "$1/$system" ] || continue
    read -r number size sum < "$1/$system"
    printf 'qbix %s %s %s' "$system" "$number" "$sum" > "$tmp/said"
    signature=$(openssl pkeyutl -sign -rawin -inkey "$key" -in "$tmp/said" | od -An -v -tx1 | tr -d ' \n')
    [ ${#signature} = 128 ] || refuse "$system could not be signed."
    echo "{\"build\": $number, \"size\": $size, \"sha256\": \"$sum\", \"signature\": \"$signature\"}" > "$1/$system.json"
  done
  if [ -f "$1/Release" ]; then
    cp "$1/Release" "$tmp/Release"
    gpg --digest-algo SHA512 --clearsign -o InRelease Release
    cp desktop/qbix.gpg "$tmp/qbix.gpg"
    debian gpgv --quiet --keyring /w/qbix.gpg InRelease || refuse "The repository is not signed by the key of desktop/qbix.gpg."
    cp "$tmp/InRelease" "$1/InRelease"
  fi
}
if [ "$what" = sign ]; then
  keys
  sign "$out"
  ls -la "$out"
  exit
fi

[ -f "$out/build" ] || refuse "No build in $out: ./desktop/build.sh <folder> first."
build=$(cat "$out/build")
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml).$build
# What is packed is dated from the build: packed again, it is the same to the byte (the repository says when it was signed).
at=$((build * 60))
# What is to be signed of a system's update ($2): which build it is, its weight, its sum.
offer() { echo "$build $(wc -c < "$2") $(sha256sum "$2" | cut -d' ' -f1)" > "$tmp/unsigned/$1"; }
# A program says the number it is offered under, or every app that took it would look for it again. Nothing is mounted to know.
says() {
  said=$(APPIMAGE_EXTRACT_AND_RUN=1 TMPDIR=$tmp "$1" --build) || refuse "$1 does not start."
  [ "$said" = "$build" ] || refuse "$1 says it is build $said, not $build."
}

linux() {
  says "$out/qbix"
  files=$tmp/files
  mkdir "$files"
  install -m 755 "$out/qbix" "$files/qbix"
  install -m 644 desktop/qbix.desktop "$files/qbix.desktop"
  install -m 644 icon-512.png "$files/qbix.png"

  # The AppImage: a program that opens the picture of a disk which follows it, and runs what is on it.
  runtime=$T/desktop/runtime-x86_64-$RUNTIME
  [ -f "$runtime" ] || { mkdir -p "$T/desktop" && curl -fsSL -o "$runtime" "https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME/runtime-x86_64"; }
  echo "$RUNTIME_SUM  $runtime" | sha256sum -c --quiet || { rm "$runtime"; refuse "The AppImage's runtime is not the one expected: it was removed."; }
  mkdir -p "$tmp/AppDir/usr/bin"
  cp -p "$files/qbix" "$tmp/AppDir/usr/bin/"
  cp -p "$files/qbix.desktop" "$files/qbix.png" "$tmp/AppDir/"
  ln -s usr/bin/qbix "$tmp/AppDir/AppRun"
  ln -s qbix.png "$tmp/AppDir/.DirIcon"
  debian mksquashfs AppDir disk -quiet -no-progress -all-root -no-xattrs -comp zstd -Xcompression-level 22 -b 1M
  image=$tmp/out/qbix-x86_64.AppImage
  cat "$runtime" "$tmp/disk" > "$image"
  chmod 755 "$image"
  says "$image"
  offer linux-x86_64 "$image"

  # The .deb, and the repository it has the system look at. That file is in /etc without being a setting of the person's
  # (conffiles): it goes with the package, as the key does, and `apt update` has nothing to say of a key that is no more.
  deb=$tmp/deb
  mkdir -p "$deb/DEBIAN"
  install -Dm 755 "$files/qbix" "$deb/usr/bin/qbix"
  install -Dm 644 "$files/qbix.desktop" "$deb/usr/share/applications/qbix.desktop"
  install -Dm 644 "$files/qbix.png" "$deb/usr/share/icons/hicolor/512x512/apps/qbix.png"
  install -Dm 644 desktop/qbix.gpg "$deb/usr/share/keyrings/qbix.gpg"
  mkdir -p "$deb/etc/apt/sources.list.d"
  cat > "$deb/etc/apt/sources.list.d/qbix.sources" <<END
# Has Qbix updated with the rest of the system.
Types: deb
URIs: $site/download/apt
Suites: ./
Architectures: amd64
Signed-By: /usr/share/keyrings/qbix.gpg
END
  # All but libc6 are looked for as it runs, where a missing one would be a window that never opens.
  cat > "$deb/DEBIAN/control" <<END
Package: qbix
Version: $version
Architecture: amd64
Maintainer: $who
Installed-Size: $(du -sk --apparent-size --exclude=DEBIAN "$deb" | cut -f1)
Section: games
Priority: optional
Homepage: $site
Depends: ca-certificates, libc6 (>= 2.28), libdbus-1-3, libvulkan1, libwayland-client0, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxkbcommon-x11-0, libxkbcommon0, mesa-vulkan-drivers | vulkan-icd
Recommends: xdg-desktop-portal, xdg-utils
Suggests: bluez
Description: Speedcubing timer and algorithm trainer
 Times solves, trains the algorithms of every method, reads smart cubes over
 Bluetooth, and keeps it all with an account from one device to the next.
END
  chmod -R go-w "$deb"
  mkdir "$tmp/out/apt"
  debian dpkg-deb -Zxz --root-owner-group --build deb out/apt/qbix_amd64.deb
  debian sh -ec 'cd out/apt; apt-ftparchive packages . > Packages; gzip -9 -n -k Packages
    said() { echo "APT::FTPArchive::Release::$1 \"$2\";"; }
    { said Origin Qbix; said Label Qbix; said Suite stable; said Architectures amd64; } > /w/release.conf
    apt-ftparchive -c /w/release.conf release . > /w/Release; mv /w/Release .'
  cp "$tmp/out/apt/Release" "$tmp/unsigned/"

  # Arch's: the program and what shows it in the menu, which makepkg puts in its places.
  tar -C "$files" --sort=name --mtime="@$at" --owner=0 --group=0 --numeric-owner -I 'gzip -9 -n' -cf "$tmp/out/qbix-linux-x86_64.tar.gz" qbix qbix.desktop qbix.png
  sum=$(sha256sum "$tmp/out/qbix-linux-x86_64.tar.gz" | cut -d' ' -f1)
  sed "s|@version@|$version|; s|@site@|$site|; s|@sha256@|$sum|" desktop/PKGBUILD.in > "$tmp/out/PKGBUILD"
}

windows() {
  # Nothing here runs it: its version, which Windows shows, is the number it was compiled with.
  tr -d '\0' < "$out/qbix.exe" | grep -aqF "$version" || refuse "$out/qbix.exe is not build $build."
  cp "$out/qbix.exe" "$tmp/out/qbix-windows-x86_64.exe"
  gzip -9 -n -c "$out/qbix.exe" > "$tmp/out/windows-x86_64.bin"
  offer windows-x86_64 "$tmp/out/windows-x86_64.bin"
}

mkdir "$tmp/out" "$tmp/unsigned"
[ ! -f "$out/qbix" ] || linux
[ ! -f "$out/qbix.exe" ] || windows
if [ -f "$key" ] && [ -d "$T/apt" ]; then
  keys
  sign "$tmp/unsigned"
  cp "$tmp"/unsigned/*.json "$tmp/out/"
  [ ! -f "$tmp/unsigned/InRelease" ] || cp "$tmp/unsigned/InRelease" "$tmp/out/apt/"
else
  cp -r "$tmp/unsigned" "$tmp/out/"
  echo "The keys are not here: $out/unsigned is to be signed where they are (./desktop/pack.sh sign <unsigned>)." >&2
fi
# Nothing failed: it goes to the folder together, in place of another build's and of what it was made of.
for made in "$tmp"/out/*; do rm -rf "$out/$(basename "$made")"; done
cp -a "$tmp/out/." "$out/"
rm -f "$out/qbix" "$out/qbix.exe" "$out/build"
echo "Build $build ($version), for $site/download/:"
ls -laR "$out"
