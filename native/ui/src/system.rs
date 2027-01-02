//! What the app has the device do, and what the device says of itself: one set of functions for a desktop, one for Android,
//! one for the app run as WebAssembly, which has them from its host.
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};

#[cfg(target_os = "android")]
mod android;
#[cfg(target_family = "wasm")]
mod asked;
#[cfg(not(any(target_os = "android", target_family = "wasm")))]
mod desktop;

#[cfg(target_os = "android")]
use android as device;
#[cfg(target_family = "wasm")]
use asked as device;
#[cfg(not(any(target_os = "android", target_family = "wasm")))]
use desktop as device;

#[cfg(target_os = "android")]
pub use android::{read_system, set_activity};
pub use device::{beep, close_page, keep_picture, open_page, open_url, pick_file};

/// Whether the app is drawn as Android has it, wherever it is compiled for.
static AS_ANDROID: AtomicBool = AtomicBool::new(cfg!(target_os = "android"));

/// Whether the app runs on Android: no pointer that hovers, bars of the system's over and under it.
pub fn android() -> bool { AS_ANDROID.load(Relaxed) }

/// Draws the app as on Android (the bench's films of a phone, the app run there as WebAssembly).
pub fn as_android() { AS_ANDROID.store(true, Relaxed) }

/// What the system's bars cover of each side of the window (left, top, right, bottom), in pixels.
static BARS: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

/// Says what the system's bars cover of the window: its buttons, its status bar, the notch.
pub fn set_bars(sides: [u32; 4]) { for (bar, side) in BARS.iter().zip(sides) { bar.store(side, Relaxed) } }

/// What they cover of each side of the window (left, top, right, bottom), in points: nothing but on Android.
pub fn bars(ctx: &egui::Context) -> [f32; 4] {
    let scale = ctx.pixels_per_point();
    std::array::from_fn(|i| BARS[i].load(Relaxed) as f32 / scale)
}

/// How much of the window's foot the keyboard covers, in points, as the app knows it (`App::lift`).
static KEYBOARD: AtomicU32 = AtomicU32::new(0);
pub fn set_keyboard(high: f32) { KEYBOARD.store(high.to_bits(), Relaxed) }
pub fn keyboard() -> f32 { f32::from_bits(KEYBOARD.load(Relaxed)) }

/// The system's dark mode as a platform without it in the window reports it (Android): 0 not said, 1 light, 2 dark.
static SYSTEM_DARK: AtomicU8 = AtomicU8::new(0);

/// Tells the app the system's mode, from a platform that watches it itself (Android's activity).
#[cfg(target_os = "android")]
fn system_dark(dark: bool) { SYSTEM_DARK.store(if dark { 2 } else { 1 }, Relaxed) }

/// The system's mode, where the platform says it apart from the window.
pub fn told_dark() -> Option<bool> {
    match SYSTEM_DARK.load(Relaxed) {
        0 => None,
        v => Some(v == 2),
    }
}

/// What the device says of itself, for the app that is run in this one's place (`frame`).
#[cfg(not(target_family = "wasm"))]
pub(crate) fn told() -> ([u32; 4], u8, bool) { (std::array::from_fn(|i| BARS[i].load(Relaxed)), SYSTEM_DARK.load(Relaxed), android()) }

/// The same, as that app hears it.
#[cfg(any(test, target_family = "wasm"))]
pub(crate) fn hear(bars: [u32; 4], dark: u8, android: bool) {
    set_bars(bars);
    SYSTEM_DARK.store(dark, Relaxed);
    AS_ANDROID.store(android, Relaxed);
}

/// Tells the system whether what its icons lie on is dark, at the top of the window and at its foot, once it changes.
pub fn system_icons(top: bool, foot: bool) {
    static SAID: AtomicU8 = AtomicU8::new(0);
    let now = 4 | top as u8 | (foot as u8) << 1;
    if SAID.swap(now, Relaxed) != now { device::icons(top, foot) }
}

/// This build's number (the minute of the last commit that changed the app), 0 when it was not built to be served.
pub fn build() -> u64 { option_env!("QBIX_BUILD").and_then(|b| b.parse().ok()).unwrap_or(0) }

/// How a newer build comes when it is run rather than installed (native/vm), where the host does.
#[cfg(not(target_family = "wasm"))]
pub trait Updates: Send + Sync {
    /// Begins to fetch a build from `server`; false when it has none that this host runs, which is then installed.
    fn begin(&self, server: &str, build: u64) -> bool;
    /// How much of it is here, in hundredths; None when it is not coming.
    fn here(&self, build: u64) -> Option<u8>;
    /// Runs it in place of this one.
    fn finish(&self, build: u64) -> bool;
    /// The folder where it is not allowed to put one, once it tried.
    fn locked(&self) -> Option<std::path::PathBuf> { None }
}

#[cfg(not(target_family = "wasm"))]
static UPDATES: std::sync::OnceLock<Box<dyn Updates>> = std::sync::OnceLock::new();

#[cfg(not(target_family = "wasm"))]
pub fn set_updates(updates: Box<dyn Updates>) { let _ = UPDATES.set(updates); }

/// Whether a build can come while the app is used, without a word of the system's.
#[cfg(not(target_family = "wasm"))]
pub fn quiet() -> bool { UPDATES.get().is_some() }
#[cfg(target_family = "wasm")]
pub use asked::quiet;

/// Whether the app looks for its newer builds itself: made to be served, and not left to the system by a package that says
/// where it comes from (desktop/pack.sh's .deb).
pub fn looks() -> bool { build() > 0 && (quiet() || !cfg!(target_os = "linux") || !std::path::Path::new("/etc/apt/sources.list.d/qbix.sources").exists()) }

/// Whether a build that came has this program's place, and runs once this one is closed: the desktop's.
pub fn restarts() -> bool { qbix_core::api::SYSTEM.is_some() && build() > 0 && quiet() }

/// The folder that has to be written in for a newer build to come, when it may not be.
#[cfg(not(target_family = "wasm"))]
pub fn locked() -> Option<std::path::PathBuf> { UPDATES.get()?.locked() }
#[cfg(target_family = "wasm")]
pub fn locked() -> Option<std::path::PathBuf> { None }

/// How much of a build is here (`Update::here`).
pub fn downloaded(build: u64) -> Option<u8> {
    #[cfg(not(target_family = "wasm"))]
    if let Some(here) = UPDATES.get().and_then(|u| u.here(build)) { return Some(here) }
    device::apk_here(build)
}

/// Begins to fetch a build that is run; false when it has to be installed.
#[cfg(not(target_family = "wasm"))]
fn begin_run(server: &str, build: u64) -> bool { UPDATES.get().is_some_and(|u| u.begin(server, build)) }
#[cfg(target_family = "wasm")]
use asked::begin_run;

#[cfg(not(target_family = "wasm"))]
fn begin(server: &str, build: u64) -> bool { begin_run(server, build) || device::apk_begin(server, build) }
#[cfg(target_family = "wasm")]
use asked::apk_begin as begin;

fn finish(build: u64) -> bool {
    #[cfg(not(target_family = "wasm"))]
    if let Some(u) = UPDATES.get() && u.here(build) == Some(100) { return u.finish(build) }
    device::apk_finish(build)
}

/// The phone's host fetched a build since it was opened, and says of another that it comes when it does not: so did those
/// installed before January 2027, until they are closed.
static STUCK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn stuck() -> bool { STUCK.load(Relaxed) }

/// Whether a build that was asked for (`begun`) is on its way.
fn comes(begun: bool, build: u64) -> bool {
    let stuck = cfg!(target_family = "wasm") && begun && downloaded(build).is_none();
    STUCK.store(stuck, Relaxed);
    begun && !stuck
}

/// Fetches a build that is run, without a word: whether it is here.
pub fn come(server: &str, build: u64) -> bool { (downloaded(build).is_some() || comes(begin_run(server, build), build)) && follow(build, |_| {}) }

/// Follows a build on its way, `told` how far it is each time it moves: whether it is here in the end. On a desktop that
/// builds its app, only the page to download it from was opened.
fn follow(build: u64, told: impl Fn(u8)) -> bool {
    // The system keeps at it through a network lost, as long as it takes: so is it followed.
    let mut last = None;
    loop {
        match downloaded(build) {
            None => return cfg!(not(any(target_os = "android", target_family = "wasm"))) && !quiet(),
            Some(100..) => return true,
            here => if here != last { last = here; here.into_iter().for_each(&told) },
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// Fetches the build a server offers, unless it is here or on its way, then puts it in place of this one: run at once, or
/// shown to the system's installer. False when it could not be.
pub fn install(server: &str, build: u64, told: impl Fn(u8)) -> bool { (downloaded(build).is_some() || comes(begin(server, build), build)) && follow(build, told) && finish(build) }

/// The colour under the pages, for what is opened over them.
#[cfg(any(target_os = "android", target_family = "wasm"))]
fn ground() -> [u8; 3] {
    let ground: egui::Color32 = crate::theme::ground().into();
    [ground.r(), ground.g(), ground.b()]
}

/// Answers the app that is run in this one's place (native/vm): None for what is not known here.
#[cfg(not(target_family = "wasm"))]
pub fn answer(name: &str, args: &[u8]) -> Option<Vec<u8>> {
    use qbix_core::wire::{In, Out};
    let (mut r, mut out) = (In(args), Out::new());
    match name {
        "picture/1" => return crate::pictures::answer(args),
        "open" => { out.yes(open_url(r.text()?)); }
        "page" => {
            let (url, ground) = (r.text()?, <[u8; 3]>::try_from(r.bytes()?).ok()?);
            #[cfg(target_os = "android")]
            out.yes(android::page_on(url, ground));
            #[cfg(not(target_os = "android"))]
            {
                let _ = ground;
                out.yes(open_page(url));
            }
        }
        "page.close" => close_page(),
        "beep" => beep(),
        "icons" => system_icons(r.yes()?, r.yes()?),
        "pick" => {
            let (name, bytes) = pick_file()?;
            out.text(&name).bytes(&bytes);
        }
        "keep" => { out.yes(keep_picture(r.text()?, r.bytes()?)?); }
        "update.here" => { out.u8(downloaded(r.u64()?)?); }
        "update.begin" => { out.yes(begin(r.text()?, r.u64()?)); }
        "update.come" => { out.yes(begin_run(r.text()?, r.u64()?)); }
        "update.finish" => { out.yes(finish(r.u64()?)); }
        "update.quiet" => { out.yes(quiet()); }
        _ => return None,
    }
    Some(out.done())
}
