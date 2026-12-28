#!/bin/sh
# Builds the Android app (NativeActivity, and a class of Java for the file explorer): ./build.sh [x86_64|arm64|all] → target/qbix.apk, the site's APK,
# which installs its own updates; all of them also give target/qbix-arm64.apk, half the weight, for the phones; ./build.sh play → target/qbix.aab, for the Play Store, which brings them instead.
# The site's APKs are a host (host/, vm/) and the app as WebAssembly, compiled for the phone's processor (compile/): QBIX_WASM,
# or what guest/build.sh makes now. The Play Store's has the app compiled into its host.
# The Rust toolchain with the Android targets and a JDK live in ~/.local/share/qbix-toolchain, apart from the system's.
set -e
cd "$(dirname "$0")/.."
abis=${1:-all}
play=; [ "$abis" = play ] && play=1 abis=all
T=$HOME/.local/share/qbix-toolchain
SDK=${ANDROID_HOME:-$HOME/Android/Sdk}
NDK=$(ls -d "$SDK"/ndk/* | tail -1)/toolchains/llvm/prebuilt/linux-x86_64/bin
BT=$(ls -d "$SDK"/build-tools/* | tail -1)
JAR=$(ls "$SDK"/platforms/*/android.jar | tail -1)
export CARGO_HOME=$T/cargo RUSTUP_HOME=$T/rustup PATH=$T/cargo/bin:$T/jdk/bin:$PATH JAVA_HOME=$T/jdk
# sccache, where it is installed, keeps what was compiled from one build to the next.
command -v sccache >/dev/null && export RUSTC_WRAPPER=sccache
tgt=${CARGO_TARGET_DIR:-target}
out=$tgt/android
# The build number, in the APK and in the site's app: the minute of the last commit that changed the app. An app that
# was not given it never asks the site for a newer one.
code=${QBIX_BUILD:-$(( $(git log -1 --format=%ct -- .) / 60 ))}
if [ $play ]; then unset QBIX_BUILD; else export QBIX_BUILD=$code; fi
lib=qbixhost
rm -rf $out && mkdir -p $out/lib
vm=
if [ -z $play ]; then
  vm="--features vm"
  wasm=${QBIX_WASM:-}
  [ "$wasm" ] || { ./guest/build.sh; wasm=$tgt/app.wasm; }
  cargo build --profile quick -p qbix-compile --features cross
fi
sed "s/android:value=\"qbix\"/android:value=\"$lib\"/" android/AndroidManifest.xml | if [ $play ]; then grep -v REQUEST_INSTALL_PACKAGES; else cat; fi > $out/AndroidManifest.xml
build() { # target abi clang
  t=$1; up=$(echo "$t" | tr a-z- A-Z_)
  export CC_$(echo "$t" | tr - _)=$NDK/${3}30-clang AR_$(echo "$t" | tr - _)=$NDK/llvm-ar CARGO_TARGET_${up}_LINKER=$NDK/${3}30-clang
  cargo build --release -p qbix-host --lib $vm --target "$t"
  mkdir -p $out/lib/$2 && cp $tgt/$t/release/lib$lib.so $out/lib/$2/
  "$NDK/llvm-strip" $out/lib/$2/lib$lib.so
  # Named as a library, for the installer to unpack it beside the host's.
  [ $play ] || $tgt/quick/qbix-compile "$wasm" "$t" $out/lib/$2/libqbixapp.so
}
case $abis in x86_64|all) build x86_64-linux-android x86_64 x86_64-linux-android ;; esac
case $abis in arm64|all) build aarch64-linux-android arm64-v8a aarch64-linux-android ;; esac
"$BT/aapt2" compile --dir android/res -o $out/res.zip
# The activity: NativeActivity, with what only Java is given (a file picked in the explorer).
mkdir -p $out/classes $out/dex
javac --release 11 -nowarn -classpath "$JAR" -d $out/classes $(find android/java -name '*.java')
"$BT/d8" --release --min-api 30 --lib "$JAR" --output $out/dex $(find $out/classes -name '*.class')
if [ $play ]; then
  # The bundle: the module's files as aapt2 writes them for it, which bundletool gathers, signed with the upload key.
  bt=$T/bundletool-1.18.3.jar
  [ -f $bt ] || curl -sSfL -o $bt https://github.com/google/bundletool/releases/download/1.18.3/bundletool-all-1.18.3.jar
  "$BT/aapt2" link --proto-format -o $out/proto.zip --manifest $out/AndroidManifest.xml --version-code $code -I "$JAR" $out/res.zip
  python3 -c "
import os, sys, zipfile
z = zipfile.ZipFile(sys.argv[3], 'w', zipfile.ZIP_DEFLATED)
for e in zipfile.ZipFile(sys.argv[1]).infolist():
    z.writestr('manifest/' + e.filename if e.filename == 'AndroidManifest.xml' else e.filename, zipfile.ZipFile(sys.argv[1]).read(e))
for root, _, files in os.walk(sys.argv[2]):
    for f in files:
        path = os.path.join(root, f)
        z.write(path, os.path.relpath(path, os.path.dirname(sys.argv[2])))
z.write(sys.argv[4], 'dex/classes.dex')
z.close()" $out/proto.zip $out/lib $out/base.zip $out/dex/classes.dex
  rm -f $tgt/qbix.aab && java -jar $bt build-bundle --modules=$out/base.zip --output=$tgt/qbix.aab
  # The upload key: Play signs the app with its own, and knows the app's uploads by this one. Keep both files safe.
  key=$T/upload.keystore pass=$T/upload.pass
  [ -f $key ] || { (umask 077; head -c 24 /dev/urandom | base64 > $pass); keytool -genkeypair -keystore $key -storepass "$(cat $pass)" -alias upload -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=Qbix" >/dev/null 2>&1; }
  jarsigner -keystore $key -storepass "$(cat $pass)" $tgt/qbix.aab upload >/dev/null
  echo "$tgt/qbix.aab ($(du -h $tgt/qbix.aab | cut -f1)), version $code"
  exit
fi
key=$T/debug.keystore
[ -f $key ] || keytool -genkeypair -keystore $key -storepass android -keypass android -alias qbix -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Qbix debug" >/dev/null 2>&1
pack() { # file, abis…
  apk=$tgt/$1 base=$out/$1; shift
  "$BT/aapt2" link -o $base --manifest $out/AndroidManifest.xml --version-code $QBIX_BUILD -I "$JAR" $out/res.zip
  python3 -c "
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1], 'a', zipfile.ZIP_DEFLATED, compresslevel=9)
for abi in sys.argv[4:]:
    for lib in ('$lib', 'qbixapp'): z.write(f'{sys.argv[2]}/{abi}/lib{lib}.so', f'lib/{abi}/lib{lib}.so')
z.write(sys.argv[3], 'classes.dex')
z.close()" $base $out/lib $out/dex/classes.dex "$@"
  # -z: packed again by Zopfli, two minutes a library for 3 % less to download, unpacked by the phone as before.
  "$BT/zipalign" -z -f -p 4 $base $base.aligned
  "$BT/apksigner" sign --ks $key --ks-pass pass:android --key-pass pass:android --out $apk $base.aligned
  echo "$apk ($(du -h $apk | cut -f1))"
}
arm64=; [ $abis != all ] || { pack qbix-arm64.apk arm64-v8a & arm64=$!; }
pack qbix.apk $(ls $out/lib)
[ -z "$arm64" ] || wait $arm64
# What the installed app reads to know a newer build is served.
echo "{\"build\": $QBIX_BUILD}" > $tgt/qbix.json
