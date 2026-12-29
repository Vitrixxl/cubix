# Qbix native

The app in Rust, one code for the desktop (Linux, Wayland or X11), Android and the iPhone: [egui](https://github.com/emilk/egui)
on wgpu, drawn by the app itself, no web view. It talks to the same API as the web app (`api/`).

- `core/`: everything without an interface. Puzzles and events (`data/puzzles.json`), scrambles of every type
  (`scrambler/`), step training (cross, XCross, EOLine…), the algorithm catalogue (`data/catalog.json`) and the solving
  methods, the timer, times and averages, the store kept on the device and its synchronisation with the account
  (`/api/sync`, its pages packed by `api/src/pack.rs` and read by `pack.rs`), the app's socket (duel, matches, messages,
  and the API's own requests while it is open), the daily scramble (the web's exactly), awards and levels,
  the year told at its end (`wrapped.rs`), spaced repetition, blindfolded memo (Speffz), the analysis of smart cube solves (CFOP steps), other timers' exports,
  and the smart cubes' protocols (GAN, MoYu, QiYi, Giiker, GoCube), tested on captures of real cubes.
- `ui/`: the interface, in egui. Each page keeps its state and answers messages (`update`); a frame draws the pages
  from their state and hands what was pressed back as messages; work away from the interface (`Task`) comes back as
  messages too. The shell (a capsule of icons without labels: along the bottom of a phone with a round
  button for the rest, down the left of the desktop; a section's pages as a segmented control on the title's line, or
  as a menu at its right on a phone), the pages (Timer, Training, Algs, Challenges, Social, Profile, Settings, Guides,
  Smart cubes), their shared pieces (`kit.rs`: sections, lines under hairlines, stats, cards, two columns), the look
  (`theme.rs`: a ground and one colour, out of eighteen mixes, by night or by day; `shape.rs`: everything is a pebble,
  and what belongs together melts into one shape; `block.rs`: the colour the page stands on; Onest, no glow), the 3D cube and the case diagrams (the other puzzles', `assets/cases`, embedded by `build.rs` as shapes, a hundredth of
  their pixels' weight), the icons (Lucide's font cut to those of `icon.rs`, `bun desktop/scripts/cut-icons.ts`), the Bluetooth radio (btleplug, desktop only).
- `bench/`: the workshop's tool, in nothing that ships (below).
- `guest/`: the app (`ui/`, `core/`) as WebAssembly, the only one a phone has; `vm/`: what runs it there; `compile/`: what
  compiles it for the phone's processor (« Updates without the installer », below); `served/`: how a newer build is fetched
  and checked, on a phone as on a computer.
- `host/`: the app in a window of its own (winit, egui-winit, egui-wgpu), on the desktop and as Android's
  NativeActivity; the desktop binary is `qbix`.
- `desktop/`: the programs people download for a computer, and what they are packed in (« Desktop », below).
- `core/data/`: the methods and the guides exported from `src/` (`bun native/core/data/export-methods.ts`,
  `export-guides.ts`); the interface's translations are read from `src/client/i18n`, then from `core/data/i18n`
  for the texts only this app has.

## Run

```sh
cargo run --release -p qbix-host    # the app
cargo test --release                 # the tests
QBIX_DATA_DIR=/tmp/qbix cargo run …  # with data apart (the default: ~/.local/share/qbix)
```

Signing in with Google or the WCA goes through the browser: the app asks the server for a code and opens its page
`/connect?code=…` over itself, in a window without tabs or a custom tab, by the person's own browser (`api/src/connect.rs`, a page of its own, outside the web app), then receives the session once the
person has signed in there. The server is set in Settings › Account (the production one by default). For the dev API (`bun run dev:docker`), use
`http://127.0.0.1:47130`: Profile signs in with any seeded username (dev, coach, lena_speed…).

Development helpers: `QBIX_SECTION=algs|training|challenges|social|profile|settings|help|devices` opens on a page,
`QBIX_STATE=session|solves|sessions|cross|menu` on the timer's drawer or menu, `QBIX_CASE="OLL 27"` on a case, `QBIX_SETUP=0|1|2` on a step of the training's setup, `QBIX_PANE=daily|choose` on its daily settings or the choice of cases, `QBIX_MODULE=ready:pll` runs a training module, `QBIX_EDIT=ready:pll` opens its settings, `QBIX_RECAP=1` shows the end of the last recognition kept; `QBIX_UPDATE=look|42|100|none` lets the settings look for a newer build, or offers one, so much of it here; `QBIX_YEAR=3` opens the year told (`ui/src/wrapped.rs`, with `QBIX_SECTION=profile`) on a page, which stands still at `QBIX_YEAR_AT=2.5` seconds (7 without it: its motions are over), `QBIX_KEEP=card.png` keeps its card there without asking; `QBIX_RADIO=demo|lost|off` plays a Bluetooth radio (three cubes to connect to, one that goes out of reach, none);
`./desk.sh out.png` runs it full screen on Hyprland and captures it.

`bench/` is the app without a window, on a clock moved by hand: a script presses, waits and looks. It films a motion
frame by frame (a sheet of pictures, how much changed at each frame, the jumps), reads the texts back with what is wrong
with them (cut, out of the window, one over another), and times the frames. Run it with nothing for its steps.

```sh
cargo build --profile quick -p qbix-bench
target/quick/qbix-bench --size 392x844 "tap @TARGET; settle; texts; film menu 0.05; tap @ELLIPSIS; settle; cut"
target/quick/qbix-bench --data ~/some/folder "settle; time algs; tap Algs; wait 1; end"   # a copy of its qbix.json
bench/audit.sh ~/some/folder /tmp/audit "settings|help" "360x640 844x390" "de"            # nothing after the folders: everything
```

`bench/audit.sh` opens every screen, tab, panel and dialog at eight sizes in English, French and German, and lists what is
cut, one over another or out of the window, with a picture of each such window: run it after a change of layout, and add
a line to its `screens` with a new screen.

`bun scripts/weigh.ts` weighs what the app, or the site, puts on the network: a proxy that counts each request's bytes, and
can play a slow line. Point a copy of a `qbix.json` at its port.

## Updates without the installer

On a phone the app is WebAssembly (`guest/build.sh`) and nothing else. The APK is a host without an app of its own, and the
WebAssembly of the day it was made, compiled already for the processor (`compile/`): the first opening waits for nothing.
The site offers the latest one beside the APK. An installed app that finds a newer one there fetches it (4 MB), checks its signature, has wasmtime compile it for the phone's processor while the person goes on, and says so: a
press, and it is in the other's place, in the same window; left alone, it is the one that opens the next time. No installer,
no question of the system's.

- **What is native stays so.** The network, the device (`ui/src/system.rs`) and what keeps a processor busy for long
  (`core/src/heavy.rs`: random states solved, the steps' searches; the cases' pictures) are the host's own code, asked for by
  name with bytes both ways (`core/src/host.rs`, `core/src/wire.rs`). A name the host does not know has no answer, and the
  app does the work itself: a name is never given another meaning, its next version gets another one (`crosses/2`).
- **A frame** crosses in `ui/src/frame.rs`: what the window heard goes in, triangles come out, copied straight from the app's
  memory. It takes about a quarter longer than the app compiled in, and draws the same pixels: `qbix-bench --wasm
  target/app.wasm "…"` runs both side by side, times them and compares them. Run it after a change of either file.
- **Its threads** are the system's (wasm32-wasip1-threads), over one shared memory; its files are its folder's, and nothing
  else's (`vm/src/wasi.rs`).
- **When it fails** (a panic, a file that does not open, three starts that did not last), the one of the APK takes its place
  back in the same window, and that build is neither run nor fetched again (`vm/src/updates.rs`).
- **Which one is newer**: as it opens, and when it is asked at the foot of the settings, the app asks for both, `download/app.json` (what it runs) and `download/qbix.json` (the APK), and
  only sends to the installer for an APK newer than what it can run (`Offered`, `ui/src/lib.rs`).
- **When an APK is needed all the same**: a change of the host itself (`host/`, `vm/`, the Java, a permission), or of what the
  two say to each other: raise `VERSION` in `ui/src/frame.rs`, and the apps installed before go back to the APK for that build.
  A deployment only makes the APKs again when something of the host changed since those the site has (the list is in
  `package.sh`); a new phone starts on them, and runs the newest at its next opening. `bun run deploy:bg --apk` makes them
  anyway: now and then, for that first opening not to be of an old app.
- **The key** is `~/.local/share/qbix-toolchain/ota.pem`; its public half, `vm/ota.pub`, is in every installed app. Copy it to
  each machine that deploys and keep it safe: without it a deployment only offers the APK.

```sh
guest/build.sh                       # → target/app.wasm (rustup target add wasm32-wasip1-threads, in ~/.local/share/qbix-toolchain)
QBIX_WASM=target/app.wasm cargo run --release -p qbix-host --features vm    # a phone's host, in a desktop's window
```

The site's Android app is that host; the Play Store's has the app compiled into it for now (its rules allow code run by a
virtual machine), as has the desktop's, which replaces itself whole (« Desktop », below). An iPhone lets no app compile: wasmtime's interpreter (Pulley) would run it there, far
slower.

## What it weighs

- **A WebAssembly memory never shrinks**: what the app takes for a moment, it holds until it closes. Nothing large is copied
  to be handed over, and nothing large grows by being copied.
- **What it carries is packed** (`core/build.rs`, `ui/build.rs`, made again by `core/src/packed.rs`): as it is, it would be
  held whole for as long as the app runs, and a new catalogue or language would weigh ten times as much there.
- **The picture of all letters** is the largest thing it holds, twice (the graphics card has it too): `vendor/epaint` packs the
  letters close (`src/skyline.rs`) and has it grow by a few rows. Another version of egui needs these changes again: they are
  marked `Qbix`.
- `memory` in `qbix-bench` says what the app holds; the letters a phone remembers are not a desktop's, and count for much: give
  it a folder with a phone's `letters`.

## Desktop

```sh
./desktop/build.sh <folder> [linux|windows|all]   # compiles, on any machine: qbix, qbix.exe and their number
./desktop/pack.sh <folder>                        # packs and signs them, where the keys are: the folder is then what the site offers
./desktop/pack.sh key                             # the apt repository's key, made once (done: desktop/qbix.gpg is its public half)
```

One program for each system, both made from Linux by zig (`cargo-zigbuild`): Linux's asks for glibc 2.28 and nothing else (what
speaks Bluetooth is built in; the window's, the keyboard's, Vulkan's and the file dialog's libraries are looked for as it runs), Windows' for what comes with
Windows 10. `build.sh` refuses one that asks for more. `qbix --build` says a program's number and opens nothing.

- **Any Linux**: `qbix-x86_64.AppImage`, which the app replaces by the next one itself (`linux-x86_64.json` says which, signed
  with `ota.pem`).
- **Debian 11, Ubuntu 20.04 and later**: `apt/qbix_amd64.deb`. It brings `/etc/apt/sources.list.d/qbix.sources` and the key
  of the repository it is in (`apt/`), so the system updates it with the rest; both go with the package. A library that a
  dependency opens as it runs has to be added to its `Depends`, and to the `PKGBUILD`'s: nothing else would say it is missing.
- **Arch**: `PKGBUILD` (from `PKGBUILD.in`) and `qbix-linux-x86_64.tar.gz`, by `makepkg -si`. Not on the AUR.
- **Windows**: `qbix-windows-x86_64.exe`, which replaces itself by `windows-x86_64.bin`, as the AppImage does. It is not signed as
  Windows understands it: SmartScreen warns of it.

**How the AppImage and Windows' program replace themselves** (`host/src/updates.rs`): as it opens, then every six hours, and when it is asked at the foot of
the settings, the app reads which build the site has. A newer one, signed, is fetched into `.qbix` beside the program, checked, started once with
`--build` to see that it runs on this machine, and given the program's place; the old one stays in `.qbix` meanwhile. « Restart Qbix » runs the new
one at once; left alone, it is the one that opens the next time. It has lasted after ten seconds on the screen, or once closed as it
should be, and the old one goes; started three times without lasting, it gives the place back and is never fetched again. On Windows, a program
opened from anywhere else first goes to `%LOCALAPPDATA%\Programs\Qbix`, with its shortcut in the Start menu; an AppImage stays where it is
put, and writes its entry in the menu. To remove Qbix: that folder and its shortcut, or the AppImage and `~/.local/share/applications/qbix.desktop`.
A program built where it runs (`install.sh`) has no number, and is never replaced.

Debian's tools (mksquashfs, dpkg-deb, apt-ftparchive, gpg) run in a container that `pack.sh` makes the first time. The two keys are in
`~/.local/share/qbix-toolchain` alone: `ota.pem`, and `apt/` for the repository. Keep a copy of both: without the second, whoever installed the
.deb has to install another by hand. On a machine without them `pack.sh` leaves `<folder>/unsigned`, a few lines to sign where they are
(`pack.sh sign <unsigned>`): what is heavy need not travel. `QBIX_SITE=http://127.0.0.1:8000` packs for another site, and `QBIX_BUILD=5` compiles a number
that never replaces a real one, to try all of it.

## Android

```sh
./android/build.sh            # x86_64 and arm64 → target/qbix.apk, and target/qbix-arm64.apk for the phones
./android/build.sh arm64      # a phone only
adb install -r target/qbix.apk
./android/build.sh play       # → target/qbix.aab, for the Play Store
```

A NativeActivity, no Java. The script uses a Rust toolchain with the Android targets and a JDK kept in
`~/.local/share/qbix-toolchain` (apart from the system's), the SDK and NDK of `~/Android/Sdk`, and signs with a debug key.
The site offers a phone the arm64 APK, half the weight; `qbix.apk` runs on any processor, and the apps installed before the
other existed update to it. The site's APK runs its updates as they come (above), and installs those it cannot; the Play build has neither the build number nor the permission to install, so
Play brings them. It is signed with the upload key `upload.keystore` of that folder (its password in `upload.pass`),
made on the first run: keep a copy of both, Play knows the app's uploads by it.
