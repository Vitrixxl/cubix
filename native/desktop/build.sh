#!/bin/sh
# Compiles the desktop app people download, one program for each system: ./desktop/build.sh <folder> [linux|windows|all]
#   qbix       Linux's, the same in everything it is packed in
#   qbix.exe   Windows'
#   build      the number they say they are (`qbix --build`)
# It needs no key: any machine does. pack.sh then makes of them what the site offers, on the one that has the keys.
#   QBIX_BUILD   the number (the minute of the last commit that changed the app); to be given where there is no git
#   QBIX_TOOLS   the folder whose bin/ has zig and cargo-zigbuild, where the PATH has not (~/.local/share/qbix-toolchain/desktop)
# Zig is the C compiler and the linker of both: it knows the symbols of every glibc, and brings what a Windows program is
# linked with. Microsoft's own (cargo-xwin) would want its SDK, its licence accepted, and clang besides, for the same calls.
set -e
GLIBC=2.28
refuse() { echo "$1" >&2; exit 1; }
usage() { refuse "./desktop/build.sh <folder> [linux|windows|all]"; }
[ "$1" ] || usage
case ${2:-all} in
  linux) targets=x86_64-unknown-linux-gnu ;;
  windows) targets=x86_64-pc-windows-gnu ;;
  all) targets="x86_64-unknown-linux-gnu x86_64-pc-windows-gnu" ;;
  *) usage ;;
esac
out=$(mkdir -p "$1" && cd "$1" && pwd)
cd "$(dirname "$0")/.."
T=$HOME/.local/share/qbix-toolchain
[ -d "$T/rustup" ] && export RUSTUP_HOME=$T/rustup PATH=$T/cargo/bin:$PATH
tools=${QBIX_TOOLS:-$T/desktop}/bin
PATH=$PATH:$tools
lacks=
need() { command -v "$1" >/dev/null || { echo "$1 is missing: $2" >&2; lacks=1; }; }
need cargo "https://rustup.rs"
need zig "https://ziglang.org/download (0.17.1 does), in the PATH or in $tools"
need cargo-zigbuild "https://github.com/rust-cross/cargo-zigbuild/releases (0.25.1 does), in the PATH or in $tools"
need objdump "binutils, to read what the programs ask of a system"
for target in $targets; do
  [ -d "$(rustc --print sysroot)/lib/rustlib/$target" ] || { echo "Rust has no $target: rustup target add $target" >&2; lacks=1; }
done
[ -z "$lacks" ] || exit 1
[ "$QBIX_BUILD" ] || made=$(git log -1 --format=%ct -- . 2>/dev/null) || refuse "No git here to number the build by: give QBIX_BUILD."
export QBIX_BUILD=${QBIX_BUILD:-$((made / 60))}
# objdump's words are looked for below.
export LC_ALL=C CARGO_PROFILE_RELEASE_STRIP=symbols
tgt=$(mkdir -p "${CARGO_TARGET_DIR:-target}" && cd "${CARGO_TARGET_DIR:-target}" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
# What is there is of one build, whatever was before.
rm -f "$out/qbix" "$out/qbix.exe" "$out/build"

linux() {
  cargo-zigbuild zigbuild --release -p qbix-host --bin qbix --target x86_64-unknown-linux-gnu.$GLIBC --target-dir "$tgt"
  bin=$tgt/x86_64-unknown-linux-gnu/release/qbix
  # It has to start on a system years older than this one: a library more, or a newer glibc's symbol, and it would not. The
  # window's, the keyboard's and Vulkan's are looked for as it runs (pack.sh has the .deb and the PKGBUILD ask for them).
  objdump -p "$bin" | sed -n 's/^ *NEEDED *//p' > "$tmp/needed"
  [ -s "$tmp/needed" ] || refuse "$bin: what it asks for could not be read."
  ! grep -vE '^(ld-linux-x86-64|lib(c|m|dl|rt|pthread|util|gcc_s))\.so' "$tmp/needed" || refuse "$bin asks for the libraries above, which a system may lack."
  newest=$(objdump -T "$bin" | grep -o 'GLIBC_[0-9.]*[0-9]' | sort -Vu | tail -1)
  [ "$(printf 'GLIBC_%s\n%s\n' $GLIBC "$newest" | sort -V | tail -1)" = GLIBC_$GLIBC ] || refuse "$bin asks for $newest: older systems have no more than $GLIBC."
  cp "$bin" "$out/qbix"
}

windows() {
  # What Windows shows of the program: its icon (icon-512.png at the sizes it asks for), its name, its version.
  version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
  number=$(echo "$version" | cut -d. -f1,2 | tr . ,),$((QBIX_BUILD >> 16)),$((QBIX_BUILD & 65535))
  cat > "$tmp/qbix.rc" <<END
1 ICON "$PWD/desktop/qbix.ico"
1 VERSIONINFO FILEVERSION $number PRODUCTVERSION $number FILEOS 0x40004 FILETYPE 1 {
  BLOCK "StringFileInfo" { BLOCK "040904b0" {
    VALUE "FileDescription", "Qbix"
    VALUE "ProductName", "Qbix"
    VALUE "FileVersion", "$version.$QBIX_BUILD"
    VALUE "ProductVersion", "$version.$QBIX_BUILD"
  } }
  BLOCK "VarFileInfo" { VALUE "Translation", 0x409, 1200 }
}
END
  zig rc -- "$tmp/qbix.rc" "$tgt/qbix.res"
  cargo-zigbuild rustc --release -p qbix-host --bin qbix --target x86_64-pc-windows-gnu --target-dir "$tgt" -- -C link-arg="$tgt/qbix.res"
  exe=$tgt/x86_64-pc-windows-gnu/release/qbix.exe
  # A window without a console, and nothing asked for that comes with a compiler rather than with Windows.
  objdump -p "$exe" > "$tmp/said"
  grep -q 'Subsystem.*(Windows GUI)' "$tmp/said" || refuse "$exe would open a console."
  sed -n 's/.*DLL Name: *//p' "$tmp/said" > "$tmp/needed"
  [ -s "$tmp/needed" ] || refuse "$exe: what it asks for could not be read."
  ! grep -iE '^(lib|vcruntime|msvcp)' "$tmp/needed" || refuse "$exe asks for the libraries above, which do not come with Windows."
  cp "$exe" "$out/qbix.exe"
}

case $targets in *linux*) linux ;; esac
case $targets in *windows*) windows ;; esac
echo "$QBIX_BUILD" > "$out/build"
echo "Build $QBIX_BUILD in $out: ./desktop/pack.sh <folder> makes of it what the site offers"
ls -la "$out"
