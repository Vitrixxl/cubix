#!/bin/sh
# Builds the app as WebAssembly, for the phones that have a host to run it (vm/): ./build.sh → target/app.wasm. With a
# folder, what the site offers goes there too: app.bin (gzipped) and app.json (which build it is, for which host, signed).
#   QBIX_BUILD   the build's number (the minute of the last commit that changed the app)
# The Rust toolchain with the wasm32-wasip1-threads target, and the key builds are signed with (ota.pem), live in
# ~/.local/share/qbix-toolchain. Every phone knows the key by vm/ota.pub: lost, their next build has to be installed.
set -e
cd "$(dirname "$0")/.."
out=${1:+$(mkdir -p "$1" && cd "$1" && pwd)}
T=$HOME/.local/share/qbix-toolchain
export RUSTUP_HOME=$T/rustup PATH=$T/cargo/bin:$PATH
command -v sccache >/dev/null && export RUSTC_WRAPPER=${RUSTC_WRAPPER:-sccache}
tgt=${CARGO_TARGET_DIR:-target}
export QBIX_BUILD=${QBIX_BUILD:-$(( $(git log -1 --format=%ct -- .) / 60 ))}
# The vectors every phone's processor has, which wasmtime makes its own of.
export CARGO_TARGET_WASM32_WASIP1_THREADS_RUSTFLAGS="-C target-feature=+simd128,+bulk-memory,+nontrapping-fptoint,+sign-ext,+mutable-globals -C strip=symbols"
cargo build --release -p qbix-guest --target wasm32-wasip1-threads --target-dir "$tgt/wasm"
cp "$tgt/wasm/wasm32-wasip1-threads/release/qbixguest.wasm" "$tgt/app.wasm"
[ "$out" ] || { echo "$tgt/app.wasm ($(du -h "$tgt/app.wasm" | cut -f1))"; exit; }
key=$T/ota.pem
[ -f "$key" ] || { echo "$key is missing: the phones run nothing that is not signed with it." >&2; exit 1; }
[ "$(openssl pkey -in "$key" -pubout -outform DER | tail -c 32 | od -An -v -tx1 | tr -d ' \n')" = "$(cat vm/ota.pub)" ] || { echo "$key is not the key of vm/ota.pub." >&2; exit 1; }
# Zopfli takes a minute to pack it 4 % closer than gzip, for the same unpacking: every phone downloads it.
[ -x "$T/zopfli/bin/zopfli" ] || cargo install --quiet --locked zopfli --version 0.8.4 --root "$T/zopfli" || echo "No zopfli: packed by gzip." >&2
if [ -x "$T/zopfli/bin/zopfli" ]; then
  "$T/zopfli/bin/zopfli" "$tgt/app.wasm"
  mv "$tgt/app.wasm.gz" "$out/app.bin"
else
  gzip -9 -n -c "$tgt/app.wasm" > "$out/app.bin"
fi
version=$(sed -n 's/^pub const VERSION: u32 = \([0-9]*\);/\1/p' ui/src/frame.rs)
sum=$(sha256sum "$out/app.bin" | cut -d' ' -f1)
said=$(mktemp)
printf 'qbix app %s %s %s' "$QBIX_BUILD" "$version" "$sum" > "$said"
signature=$(openssl pkeyutl -sign -rawin -inkey "$key" -in "$said" | od -An -v -tx1 | tr -d ' \n')
rm "$said"
echo "{\"build\": $QBIX_BUILD, \"version\": $version, \"sha256\": \"$sum\", \"signature\": \"$signature\"}" > "$out/app.json"
echo "$out/app.bin ($(du -h "$out/app.bin" | cut -f1)), build $QBIX_BUILD for hosts of version $version"
