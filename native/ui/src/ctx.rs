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
    /// Downloads the build the server offers and hands it to the system's installer.
    Update,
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
    /// The server offers a newer build than this one.
    pub update: bool,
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
        Self { store, sync, phone: false, width: 1440.0, height: 900.0, toast: None, update: false, pull: false, live: None, online: false, ble: None, smart: Smart::default(), stats: Default::default(), first, wake: Default::default() }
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

/// Installs the app found at an address. Only Android's build is served: elsewhere the app is built where it runs.
#[cfg(not(target_os = "android"))]
pub fn install(url: &str) -> bool { open_url(url) }

/// Installs the app found at an address: the system downloads it, then its installer is shown the file.
#[cfg(target_os = "android")]
pub fn install(url: &str) -> bool {
    use jni::objects::{JObject, JValue};
    const APK: &str = "application/vnd.android.package-archive";
    let android = ndk_context::android_context();
    let run = |env: &mut jni::JNIEnv| -> jni::errors::Result<bool> {
        // SAFETY: the activity is the process's own, alive as long as it is.
        let activity = unsafe { JObject::from_raw(android.context().cast()) };
        let (service, address, mime, name) = (env.new_string("download")?, env.new_string(url)?, env.new_string(APK)?, env.new_string("qbix.apk")?);
        let downloads = env.call_method(&activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&service)])?.l()?;
        // The last update's file goes first: the system would keep both under two names.
        let folder = env.call_method(&activity, "getExternalFilesDir", "(Ljava/lang/String;)Ljava/io/File;", &[JValue::Object(&JObject::null())])?.l()?;
        let old = env.new_object("java/io/File", "(Ljava/io/File;Ljava/lang/String;)V", &[JValue::Object(&folder), JValue::Object(&name)])?;
        env.call_method(&old, "delete", "()Z", &[])?;
        let uri = env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&address)])?.l()?;
        let request = env.new_object("android/app/DownloadManager$Request", "(Landroid/net/Uri;)V", &[JValue::Object(&uri)])?;
        env.call_method(&request, "setMimeType", "(Ljava/lang/String;)Landroid/app/DownloadManager$Request;", &[JValue::Object(&mime)])?;
        env.call_method(&request, "setDestinationInExternalFilesDir", "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Landroid/app/DownloadManager$Request;", &[JValue::Object(&activity), JValue::Object(&JObject::null()), JValue::Object(&name)])?;
        let id = env.call_method(&downloads, "enqueue", "(Landroid/app/DownloadManager$Request;)J", &[JValue::Object(&request)])?.j()?;
        // ponytail: asked twice a second for five minutes, a failed download only seen as that time running out; the
        // download's status row if people wait on bad networks.
        for _ in 0..600 {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let file = env.call_method(&downloads, "getUriForDownloadedFile", "(J)Landroid/net/Uri;", &[JValue::Long(id)])?.l()?;
            if file.is_null() { continue }
            let action = env.new_string("android.intent.action.VIEW")?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)])?;
            env.call_method(&intent, "setDataAndType", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&file), JValue::Object(&mime)])?;
            // A task of its own, and the installer may read the file.
            env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1000_0001)])?;
            env.call_method(&activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)])?;
            return Ok(true);
        }
        Ok(false)
    };
    // SAFETY: the VM is the process's own.
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(android.vm().cast()) }) else { return false };
    let Ok(mut env) = vm.attach_current_thread() else { return false };
    let done = run(&mut env);
    // An exception left pending would end the process at the next call into the VM.
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    done.inspect_err(|e| eprintln!("install: {e}")).unwrap_or(false)
}

/// A file picked in the system's file explorer, read whole: its name and its bytes; None when none was picked.
/// Blocks until the explorer is closed.
#[cfg(not(target_os = "android"))]
pub fn pick_file() -> Option<(String, Vec<u8>)> {
    let path = rfd::FileDialog::new().pick_file()?;
    Some((path.file_name()?.to_string_lossy().into_owned(), std::fs::read(&path).ok()?))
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
