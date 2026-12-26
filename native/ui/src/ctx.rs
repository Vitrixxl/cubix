//! What every page reads and changes: the store, the account's synchronisation, the window's shape and the toast.
use qbix_core::api::Api;
use qbix_core::store::Store;
use qbix_core::training::Stats;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum SyncState {
    /// A guest: everything stays on this device.
    Local,
    Syncing,
    Synced,
    /// Waiting for the network; the changes stay here until then.
    Offline,
    /// The session ended: sign in again.
    SignIn,
    Error(String),
}

/// What figures are worked out of, and the language they are told in: the same as long as none of it changed.
type State = ([u64; 7], &'static str);

/// What a view works out from the store (averages over thousands of solves), kept from one frame to the next until the
/// store changes or `key` does (the event, the order shown). Views draw from `&self`, hence the cell. The settings are
/// not looked at: what is read of them goes in the key.
pub struct Memo<K, V>(RefCell<Option<(State, K, Rc<V>)>>);

impl<K, V> Default for Memo<K, V> {
    fn default() -> Self { Self(Default::default()) }
}

impl<K: PartialEq, V> Memo<K, V> {
    pub fn get(&self, ctx: &Ctx, key: K, work: impl FnOnce() -> V) -> Rc<V> {
        let mut kept = self.0.borrow_mut();
        let state = ctx.state();
        match &*kept {
            Some((s, k, v)) if *s == state && *k == key => v.clone(),
            _ => {
                let v = Rc::new(work());
                *kept = Some((state, key, v.clone()));
                v
            }
        }
    }
}

/// The same, for what takes longer than a frame after years of solves: worked out on a thread of its own, from a copy of
/// the store. Until it is there the one before it answers, and none before the first.
pub struct Ahead<K, V> {
    kept: RefCell<Option<(State, K, Arc<V>)>>,
    coming: RefCell<Option<(State, K, Receiver<V>)>>,
}

impl<K, V> Default for Ahead<K, V> {
    fn default() -> Self { Self { kept: Default::default(), coming: Default::default() } }
}

impl<K: PartialEq, V: Send + Sync + 'static> Ahead<K, V> {
    fn is(&self, ctx: &Ctx, key: &K) -> bool { self.kept.borrow().as_ref().is_some_and(|(s, k, _)| *s == ctx.state() && k == key) }

    /// Has it worked out, before it is shown: nothing waits for it.
    pub fn ask(&self, ctx: &Ctx, key: K, work: impl FnOnce(&Store) -> V + Send + 'static) {
        if self.coming.borrow().is_some() || self.is(ctx, &key) { return }
        let (tx, rx) = channel();
        let (store, wake) = (ctx.store.clone(), ctx.wake.clone());
        std::thread::spawn(move || {
            let _ = tx.send(work(&store));
            if let Some(w) = wake.get() { w.request_repaint() }
        });
        *self.coming.borrow_mut() = Some((ctx.state(), key, rx));
    }

    fn arrive(&self, wait: Duration) {
        let mut coming = self.coming.borrow_mut();
        let Some((state, key, rx)) = coming.take() else { return };
        match rx.recv_timeout(wait) {
            Ok(v) => *self.kept.borrow_mut() = Some((state, key, Arc::new(v))),
            Err(RecvTimeoutError::Timeout) => *coming = Some((state, key, rx)),
            Err(RecvTimeoutError::Disconnected) => {}
        }
    }

    pub fn get(&self, ctx: &Ctx, key: K, work: impl FnOnce(&Store) -> V + Send + 'static) -> Option<Arc<V>> {
        self.arrive(Duration::ZERO);
        if !self.is(ctx, &key) {
            self.ask(ctx, key, work);
            // Most often it takes less than a frame can spare: it is there at once.
            self.arrive(Duration::from_millis(2));
        }
        self.kept.borrow().as_ref().map(|k| k.2.clone())
    }
}

/// What the toast's button does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToastAction {
    UndoDelete,
    /// Downloads the build the server offers, unless it is here already, and hands it to the system's installer.
    Update,
}

/// A newer build than this one, which the server offers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Update {
    pub build: u64,
    /// How much of it is on the phone, in hundredths: 100 once it only has to be installed, None when it is not here.
    pub here: Option<u8>,
}

impl Update {
    /// How far its download is, while it lasts.
    pub fn coming(&self) -> Option<u8> { self.here.filter(|p| *p < 100) }

    /// What its button does.
    pub fn action(&self) -> &'static str { if self.here.is_some() { "Install" } else { "Update" } }
}

/// The smart cube: what the radio sees and, once one is connected, its state as it turns.
#[derive(Default)]
pub struct Smart {
    pub found: Vec<(String, String)>,
    pub scanning: bool,
    pub connecting: Option<String>,
    pub name: Option<String>,
    pub battery: Option<u8>,
    /// The cube as it stands, white on top and green in front (as the cube reports it).
    pub cube: Option<qbix_core::cube::Cube>,
    /// Its turns, with when they were made (ms since 1970).
    pub turns: Vec<(String, i64)>,
    pub need_mac: Option<(String, Option<String>)>,
    pub error: Option<String>,
    /// Bumped at each change, for the drawings that follow it.
    pub revision: u64,
}

pub struct Ctx {
    pub store: Store,
    pub sync: SyncState,
    /// A phone's layout: the tab bar, sheets from the bottom.
    pub phone: bool,
    pub width: f32,
    pub height: f32,
    pub toast: Option<(String, Option<ToastAction>)>,
    /// The newer build the server offers, if it does.
    pub update: Option<Update>,
    /// The account's changes should come down now (a sign-in).
    pub pull: bool,
    /// The app's socket, once connected (messages sent while it is down are dropped).
    pub live: Option<qbix_core::live::Sender>,
    /// The socket is up, and says what changes: the beat has nothing to ask.
    pub online: bool,
    pub ble: Option<crate::ble::Handle>,
    pub smart: Smart,
    /// Every trained case's figures (`stats`), and the first ones, worked out as the app starts.
    stats: RefCell<Arc<Stats>>,
    first: Arc<OnceLock<Stats>>,
    /// The window, for the threads that have something new for it.
    pub wake: Arc<OnceLock<egui::Context>>,
}

impl Ctx {
    pub fn new(mut store: Store) -> Self {
        qbix_core::sync::retry(&mut store);
        let sync = if store.signed_in() { SyncState::Offline } else { SyncState::Local };
        let first = Arc::new(OnceLock::new());
        let (copy, ready) = (store.clone(), first.clone());
        std::thread::spawn(move || {
            let mut stats = Stats::default();
            stats.refresh(&copy);
            let _ = ready.set(stats);
        });
        Self { store, sync, phone: false, width: 1440.0, height: 900.0, toast: None, update: None, pull: false, live: None, online: false, ble: None, smart: Smart::default(), stats: Default::default(), first, wake: Default::default() }
    }

    /// The store changed: it is written now (on its own thread, which says what it cannot write), and goes up at the next
    /// synchronisation.
    pub fn changed(&mut self) { self.store.save() }

    fn state(&self) -> State { (self.store.state(), qbix_core::i18n::language()) }

    /// Every trained case's figures, as they stand.
    pub fn stats(&self) -> Arc<Stats> {
        let mut stats = self.stats.borrow_mut();
        if !stats.fresh(&self.store) {
            if stats.is_empty() && let Some(first) = self.first.get() { *stats = Arc::new(first.clone()) }
            Arc::make_mut(&mut stats).refresh(&self.store);
        }
        stats.clone()
    }

    pub fn api(&self) -> Api { Api { live: self.live.clone(), ..Api::new(&self.store.settings.server, self.store.token.clone()) } }

    pub fn toast(&mut self, text: String) { self.toast = Some((text, None)) }

    pub fn toast_with(&mut self, text: String, action: ToastAction) { self.toast = Some((text, Some(action))) }

    pub fn username(&self) -> String { self.store.user.as_ref().filter(|u| !u.is_guest).map_or_else(|| qbix_core::t("Guest"), |u| u.username.clone()) }
}

/// Whether the bench draws the app as Android has it.
static AS_ANDROID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the app runs on Android: no pointer that hovers, bars of the system's over and under it.
pub fn android() -> bool { cfg!(target_os = "android") || AS_ANDROID.load(std::sync::atomic::Ordering::Relaxed) }

/// Draws the app as on Android, wherever it runs (the bench's films of a phone).
pub fn as_android() { AS_ANDROID.store(true, std::sync::atomic::Ordering::Relaxed) }

/// What the system's bars cover of each side of the window (left, top, right, bottom), in pixels.
static BARS: [std::sync::atomic::AtomicU32; 4] = [const { std::sync::atomic::AtomicU32::new(0) }; 4];

/// Says what the system's bars cover of the window: its buttons, its status bar, the notch.
pub fn set_bars(sides: [u32; 4]) { for (bar, side) in BARS.iter().zip(sides) { bar.store(side, std::sync::atomic::Ordering::Relaxed) } }

/// What they cover of each side of the window (left, top, right, bottom), in points: nothing but on Android.
pub fn bars(ctx: &egui::Context) -> [f32; 4] {
    let scale = ctx.pixels_per_point();
    std::array::from_fn(|i| BARS[i].load(std::sync::atomic::Ordering::Relaxed) as f32 / scale)
}

/// Runs a blocking call (the network, a long computation) away from the interface.
pub fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> crate::task::Work<T> { Box::new(work) }

/// This build's number (the minute of the last commit that changed the app), 0 when it was not built to be served.
pub fn build() -> u64 { option_env!("QBIX_BUILD").and_then(|b| b.parse().ok()).unwrap_or(0) }

/// How much of a build is on the phone (`Update::here`). Only Android's build is served: elsewhere the app is built
/// where it runs.
#[cfg(not(target_os = "android"))]
pub fn downloaded(_build: u64) -> Option<u8> { None }

#[cfg(target_os = "android")]
pub fn downloaded(build: u64) -> Option<u8> {
    activity(|env, a| env.call_method(a, "downloaded", "(J)I", &[(build as i64).into()])?.i()).and_then(|p| u8::try_from(p).ok())
}

/// Installs the build a server offers; false when it could not be.
#[cfg(not(target_os = "android"))]
pub fn install(server: &str, _build: u64, _told: impl Fn(u8)) -> bool { open_url(&qbix_core::api::apk(server)) }

/// Installs the build a server offers: the system downloads it, unless it has or is at it already, then its installer
/// is shown the file. `told` how far the download is, each time it moves.
#[cfg(target_os = "android")]
pub fn install(server: &str, build: u64, told: impl Fn(u8)) -> bool {
    if downloaded(build).is_none() {
        let url = qbix_core::api::apk(server);
        let asked = activity(|env, a| {
            let url = env.new_string(&url)?;
            env.call_method(a, "download", "(Ljava/lang/String;J)V", &[(&url).into(), (build as i64).into()])?.v()
        });
        if asked.is_none() { return false }
    }
    // The system keeps at it through a network lost, as long as it takes: so is it followed.
    let mut last = None;
    loop {
        match downloaded(build) {
            None => return false,
            Some(100..) => return activity(|env, a| env.call_method(a, "install", "(J)V", &[(build as i64).into()])?.v()).is_some(),
            here => if here != last { last = here; here.into_iter().for_each(&told) },
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// A file picked in the system's file explorer, read whole: its name and its bytes; None when none was picked.
/// Blocks until the explorer is closed.
#[cfg(not(target_os = "android"))]
pub fn pick_file() -> Option<(String, Vec<u8>)> {
    let path = rfd::FileDialog::new().pick_file()?;
    Some((path.file_name()?.to_string_lossy().into_owned(), std::fs::read(&path).ok()?))
}

/// Keeps a picture where the person says; none when they changed their mind, else whether it could be. Blocks until then.
#[cfg(not(target_os = "android"))]
pub fn keep_picture(name: &str, png: &[u8]) -> Option<bool> {
    // QBIX_KEEP=file.png answers for the dialog, for the captures.
    let path = std::env::var_os("QBIX_KEEP").map(std::path::PathBuf::from).or_else(|| rfd::FileDialog::new().set_file_name(name).add_filter("PNG", &["png"]).save_file())?;
    Some(std::fs::write(path, png).inspect_err(|e| eprintln!("keep_picture: {e}")).is_ok())
}

/// Puts a picture among the phone's own, and shows the system's ways to share it.
#[cfg(target_os = "android")]
pub fn keep_picture(name: &str, png: &[u8]) -> Option<bool> {
    let kept = activity(|env, activity| {
        let (name, png) = (env.new_string(name)?, env.byte_array_from_slice(png)?);
        env.call_method(activity, "keep", "(Ljava/lang/String;[B)Z", &[(&name).into(), (&png).into()])?.z()
    });
    Some(kept.unwrap_or(false))
}

/// The activity (QbixActivity), as the host was given it: ndk_context's context is the application's.
#[cfg(target_os = "android")]
static ACTIVITY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(target_os = "android")]
pub fn set_activity(activity: usize) { ACTIVITY.store(activity, std::sync::atomic::Ordering::Relaxed) }

/// Calls QbixActivity; nothing when it cannot be.
#[cfg(target_os = "android")]
fn activity<T>(call: impl FnOnce(&mut jni::JNIEnv, &jni::objects::JObject) -> jni::errors::Result<T>) -> Option<T> {
    // SAFETY: the VM is the process's own; the activity's reference is the host's, alive as long as the process.
    let vm = unsafe { jni::JavaVM::from_raw(ndk_context::android_context().vm().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let activity = unsafe { jni::objects::JObject::from_raw(ACTIVITY.load(std::sync::atomic::Ordering::Relaxed) as jni::sys::jobject) };
    if activity.is_null() { return None }
    // What Java gives is let go of at once: this thread never goes back to it, which would.
    let done = env.with_local_frame(8, |env| call(env, &activity));
    // An exception left pending would end the process at the next call into the VM.
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    done.inspect_err(|e| eprintln!("activity: {e}")).ok()
}

/// Asks the activity what winit does not tell of the system: what its bars cover (`bars`), its dark mode.
#[cfg(target_os = "android")]
pub fn read_system() {
    let told = activity(|env, activity| {
        let told = jni::objects::JIntArray::from(env.call_method(activity, "system", "()[I", &[])?.l()?);
        let mut all = [0; 5];
        env.get_int_array_region(&told, 0, &mut all)?;
        Ok(all)
    });
    let Some([sides @ .., night]) = told else { return };
    set_bars(sides.map(|s| s.max(0) as u32));
    crate::system_dark(night == 1);
}

/// Tells the system whether what its icons lie on is dark, at the top of the window and at its foot, once it changes.
pub fn system_icons(_top: bool, _foot: bool) {
    #[cfg(target_os = "android")]
    {
        static SAID: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
        let now = 4 | _top as u8 | (_foot as u8) << 1;
        if SAID.swap(now, std::sync::atomic::Ordering::Relaxed) == now { return }
        activity(|env, activity| env.call_method(activity, "icons", "(ZZ)V", &[(!_top).into(), (!_foot).into()]).map(|_| ()));
    }
}

/// A file picked in the system's file explorer: QbixActivity opens it, then is asked for the file until it has one.
#[cfg(target_os = "android")]
pub fn pick_file() -> Option<(String, Vec<u8>)> {
    use jni::objects::{JByteArray, JObject};
    let android = ndk_context::android_context();
    let pick = || -> jni::errors::Result<Vec<u8>> {
        // SAFETY: the VM is the process's own; the activity's reference is the host's, alive as long as the process.
        let vm = unsafe { jni::JavaVM::from_raw(android.vm().cast()) }?;
        let mut env = vm.attach_current_thread()?;
        let activity = unsafe { JObject::from_raw(ACTIVITY.load(std::sync::atomic::Ordering::Relaxed) as jni::sys::jobject) };
        if activity.is_null() { return Ok(vec![]) }
        let ask = |env: &mut jni::JNIEnv| -> jni::errors::Result<Vec<u8>> {
            env.call_method(&activity, "pick", "()V", &[])?;
            let class = env.get_object_class(&activity)?;
            // ponytail: asked every 200 ms for at most an hour; a callback into Rust if it ever matters.
            for _ in 0..18_000 {
                std::thread::sleep(std::time::Duration::from_millis(200));
                let b = env.call_static_method(&class, "take", "()[B", &[])?.l()?;
                if !b.is_null() { return env.convert_byte_array(JByteArray::from(b)) }
            }
            Ok(vec![])
        };
        let got = ask(&mut env);
        // An exception left pending would end the process when the thread leaves the VM.
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        got
    };
    let bytes = pick().inspect_err(|e| eprintln!("pick_file: {e}")).ok().filter(|b| !b.is_empty())?;
    Some((String::new(), bytes))
}

/// Opens a page of the app's own over it: in a window without tabs nor an address, where the person's browser can. It is
/// that browser all the same, with what they are signed in to: Google signs nobody in from a web view.
#[cfg(not(target_os = "android"))]
pub fn open_page(url: &str) -> bool { app_window(url) || open_url(url) }

/// The page closes its own window.
#[cfg(not(target_os = "android"))]
pub fn close_page() {}

// ponytail: Linux alone, where the desktop app is built for now; macOS and Windows open the browser.
#[cfg(not(any(target_os = "android", target_os = "linux")))]
fn app_window(_url: &str) -> bool { false }

/// Asks the person's browser for a window of its own on `url`; false when it is none that has any (Firefox's family).
#[cfg(target_os = "linux")]
fn app_window(url: &str) -> bool {
    use std::os::unix::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    let said = |command: &str, args: &[&str]| Command::new(command).args(args).stderr(Stdio::null()).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| s.ends_with(".desktop"));
    let Some(entry) = said("xdg-settings", &["get", "default-web-browser"]).or_else(|| said("xdg-mime", &["query", "default", "x-scheme-handler/https"])) else { return false };
    let own = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    let shared = std::env::var("XDG_DATA_DIRS").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let Some(text) = own.into_iter().chain(shared.split(':').map(PathBuf::from)).find_map(|d| std::fs::read_to_string(d.join("applications").join(&entry)).ok()) else { return false };
    let Some(command) = window_command(&text, url) else { return false };
    // Its own from then on: it stays when the app is closed.
    let Ok(mut child) = Command::new(&command[0]).args(&command[1..]).process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return false };
    std::thread::spawn(move || child.wait());
    true
}

/// What starts a browser on a window of its own, from its desktop entry; none when it is not of Chromium's family, the one
/// that has them.
#[cfg(any(test, target_os = "linux"))]
fn window_command(entry: &str, url: &str) -> Option<Vec<String>> {
    let exec = entry.lines().skip_while(|l| l.trim() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('[')).find_map(|l| l.strip_prefix("Exec")?.trim_start().strip_prefix('='))?;
    let name = exec.to_lowercase();
    if !["chrom", "brave", "edge", "vivaldi", "opera", "helium", "thorium"].iter().any(|b| name.contains(b)) { return None }
    // Its words, between quotes where they hold a space.
    let (mut words, mut word, mut quoted, mut any) = (vec![], String::new(), false, false);
    let mut chars = exec.trim().chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => (quoted, any) = (!quoted, true),
            '\\' if quoted => word.extend(chars.next()),
            ' ' if !quoted => if any || !word.is_empty() { words.push(std::mem::take(&mut word)); any = false },
            c => word.push(c),
        }
    }
    if any || !word.is_empty() { words.push(word) }
    // What stands for an address (%U), and Flatpak's marks around it.
    words.retain(|w| !(w.len() == 2 && w.starts_with('%')) && !w.starts_with("@@"));
    if words.is_empty() { return None }
    words.extend([format!("--app={url}"), "--window-size=480,780".into()]);
    Some(words)
}

/// Opens a page of the app's own over it, with the engine of the person's browser (a custom tab): it rises from the foot of
/// the screen, and has what they are signed in to there. Google signs nobody in from a web view.
#[cfg(target_os = "android")]
pub fn open_page(url: &str) -> bool {
    let ground: egui::Color32 = crate::theme::ground().into();
    let opened = activity(|env, activity| {
        let url = env.new_string(url)?;
        env.call_method(activity, "page", "(Ljava/lang/String;I)Z", &[(&url).into(), i32::from_be_bytes([255, ground.r(), ground.g(), ground.b()]).into()])?.z()
    });
    opened == Some(true) || open_url(url)
}

/// Takes that page away, once it has shown that it is done.
#[cfg(target_os = "android")]
pub fn close_page() {
    std::thread::sleep(std::time::Duration::from_millis(1500));
    activity(|env, activity| env.call_method(activity, "back", "()V", &[]).map(|_| ()));
}

/// Opens an address in the person's browser (the system's; UIKit's on the iPhone).
#[cfg(not(target_os = "android"))]
pub fn open_url(url: &str) -> bool {
    use std::process::{Command, Stdio};
    // A launcher may quote its command (Exec="/opt/brave/brave" %U): webbrowser and xdg-open then look for a file whose
    // name has the quotes, and find no browser. GLib's opener reads it as the standard says.
    webbrowser::open(url).is_ok() || cfg!(target_os = "linux") && Command::new("gio").args(["open", url]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// Opens an address in the person's browser: an ACTION_VIEW intent started from the activity.
#[cfg(target_os = "android")]
pub fn open_url(url: &str) -> bool {
    use jni::objects::{JObject, JValue};
    let android = ndk_context::android_context();
    let view = || -> jni::errors::Result<()> {
        // SAFETY: the VM and the activity are the process's own, alive as long as it is.
        let vm = unsafe { jni::JavaVM::from_raw(android.vm().cast()) }?;
        let mut env = vm.attach_current_thread()?;
        let activity = unsafe { JObject::from_raw(android.context().cast()) };
        let address = env.new_string(url)?;
        let uri = env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&address)])?.l()?;
        let action = env.new_string("android.intent.action.VIEW")?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;Landroid/net/Uri;)V", &[JValue::Object(&action), JValue::Object(&uri)])?;
        // A task of its own: the context may be the application's, which cannot start an activity otherwise.
        env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1000_0000)])?;
        let started = env.call_method(&activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)]);
        // An exception left pending would end the process at the next call into the VM.
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        started.map(|_| ())
    };
    view().inspect_err(|e| eprintln!("open_url: {e}")).is_ok()
}

/// A short beep (the inspection's alerts at 8 and 12 seconds).
// ponytail: played by the system's own player (PipeWire, PulseAudio or ALSA), no audio library; one if a desktop without any turns up.
#[cfg(not(target_os = "android"))]
pub fn beep() {
    std::thread::spawn(|| {
        let path = std::env::temp_dir().join("qbix-beep.wav");
        if !path.exists() {
            // 0.15 s of 880 Hz, mono, 16 bits at 22.05 kHz, faded at both ends.
            let (rate, n) = (22_050u32, 3_300u32);
            let mut wav: Vec<u8> = Vec::with_capacity(44 + n as usize * 2);
            wav.extend(b"RIFF");
            wav.extend((36 + n * 2).to_le_bytes());
            wav.extend(b"WAVEfmt ");
            wav.extend(16u32.to_le_bytes());
            wav.extend(1u16.to_le_bytes());
            wav.extend(1u16.to_le_bytes());
            wav.extend(rate.to_le_bytes());
            wav.extend((rate * 2).to_le_bytes());
            wav.extend(2u16.to_le_bytes());
            wav.extend(16u16.to_le_bytes());
            wav.extend(b"data");
            wav.extend((n * 2).to_le_bytes());
            for i in 0..n {
                let edge = (i.min(n - i) as f32 / 300.0).min(1.0);
                let v = (i as f32 * 880.0 * std::f32::consts::TAU / rate as f32).sin() * edge * 0.4;
                wav.extend(((v * i16::MAX as f32) as i16).to_le_bytes());
            }
            if std::fs::write(&path, wav).is_err() { return }
        }
        for player in ["pw-play", "paplay", "aplay"] {
            if std::process::Command::new(player).arg(&path).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()) { return }
        }
    });
}

/// A short beep (the inspection's alerts at 8 and 12 seconds): the system's tone generator.
#[cfg(target_os = "android")]
pub fn beep() {
    use jni::objects::JValue;
    let android = ndk_context::android_context();
    let tone = || -> jni::errors::Result<()> {
        // SAFETY: the VM is the process's own, alive as long as it is.
        let vm = unsafe { jni::JavaVM::from_raw(android.vm().cast()) }?;
        let mut env = vm.attach_current_thread()?;
        // STREAM_MUSIC (3) at 80 % of its volume; TONE_PROP_BEEP (24) for 150 ms.
        let generator = env.new_object("android/media/ToneGenerator", "(II)V", &[JValue::Int(3), JValue::Int(80)])?;
        env.call_method(&generator, "startTone", "(II)Z", &[JValue::Int(24), JValue::Int(150)])?;
        Ok(())
    };
    let _ = tone();
}

#[cfg(test)]
mod tests {
    use super::window_command;

    #[test]
    fn a_browser_of_chromium_s_family_gives_a_window() {
        let of = |exec: &str| window_command(&format!("[Desktop Entry]\nName=Browser\nExec={exec}\n[Desktop Action new-window]\nExec=other\n"), "https://a.b/connect?code=1&lang=fr");
        let tail = ["--app=https://a.b/connect?code=1&lang=fr", "--window-size=480,780"];
        assert_eq!(of("/usr/bin/google-chrome-stable %U").unwrap(), [&["/usr/bin/google-chrome-stable"][..], &tail].concat());
        assert_eq!(of("\"/opt/my apps/brave\" --profile-directory=\"Profile 1\" %u").unwrap(), [&["/opt/my apps/brave", "--profile-directory=Profile 1"][..], &tail].concat());
        assert_eq!(of("/usr/bin/flatpak run --command=chromium --file-forwarding org.chromium.Chromium @@u %U @@").unwrap(), [&["/usr/bin/flatpak", "run", "--command=chromium", "--file-forwarding", "org.chromium.Chromium"][..], &tail].concat());
        // Those that have none open their usual tab.
        assert_eq!(of("/usr/lib/firefox/firefox %u"), None);
        assert_eq!(window_command("Exec=chromium", "https://a.b"), None);
    }
}
