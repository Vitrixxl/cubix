//! The device under Android: what only Java is given, through QbixActivity.
/// The activity (QbixActivity), as the host was given it: ndk_context's context is the application's.
static ACTIVITY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn set_activity(activity: usize) { ACTIVITY.store(activity, std::sync::atomic::Ordering::Relaxed) }

/// Calls QbixActivity; nothing when it cannot be.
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
pub fn read_system() {
    let told = activity(|env, activity| {
        let told = jni::objects::JIntArray::from(env.call_method(activity, "system", "()[I", &[])?.l()?);
        let mut all = [0; 5];
        env.get_int_array_region(&told, 0, &mut all)?;
        Ok(all)
    });
    let Some([sides @ .., night]) = told else { return };
    super::set_bars(sides.map(|s| s.max(0) as u32));
    super::system_dark(night == 1);
}

/// Puts a picture among the phone's own, and shows the system's ways to share it.
pub fn keep_picture(name: &str, png: &[u8]) -> Option<bool> {
    let kept = activity(|env, activity| {
        let (name, png) = (env.new_string(name)?, env.byte_array_from_slice(png)?);
        env.call_method(activity, "keep", "(Ljava/lang/String;[B)Z", &[(&name).into(), (&png).into()])?.z()
    });
    Some(kept.unwrap_or(false))
}

/// A file picked in the system's file explorer: QbixActivity opens it, then is asked for the file until it has one.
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

/// Opens a page of the app's own over it, with the engine of the person's browser (a custom tab): it rises from the foot of
/// the screen, and has what they are signed in to there. Google signs nobody in from a web view.
pub fn open_page(url: &str) -> bool { page_on(url, super::ground()) }

/// The same, on a ground of that colour.
pub fn page_on(url: &str, [r, g, b]: [u8; 3]) -> bool {
    let opened = activity(|env, activity| {
        let url = env.new_string(url)?;
        env.call_method(activity, "page", "(Ljava/lang/String;I)Z", &[(&url).into(), i32::from_be_bytes([255, r, g, b]).into()])?.z()
    });
    opened == Some(true) || open_url(url)
}

/// Takes that page away, once it has shown that it is done.
pub fn close_page() {
    std::thread::sleep(std::time::Duration::from_millis(1500));
    activity(|env, activity| env.call_method(activity, "back", "()V", &[]).map(|_| ()));
}

/// Opens an address in the person's browser: an ACTION_VIEW intent started from the activity.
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

/// A short beep (the inspection's alerts at 8 and 12 seconds): the system's tone generator.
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

/// How much of the APK of a build is on the phone, in hundredths.
pub fn apk_here(build: u64) -> Option<u8> { activity(|env, a| env.call_method(a, "downloaded", "(J)I", &[(build as i64).into()])?.i()).and_then(|p| u8::try_from(p).ok()) }

/// Has the system download the APK of a build.
pub fn apk_begin(server: &str, build: u64) -> bool {
    let url = qbix_core::api::apk(server);
    activity(|env, a| {
        let url = env.new_string(&url)?;
        env.call_method(a, "download", "(Ljava/lang/String;J)V", &[(&url).into(), (build as i64).into()])?.v()
    }).is_some()
}

/// Shows it to the system's installer.
pub fn apk_finish(build: u64) -> bool { activity(|env, a| env.call_method(a, "install", "(J)V", &[(build as i64).into()])?.v()).is_some() }

/// Tells the system whether its icons are over something dark, at the top of the window and at its foot.
pub fn icons(top: bool, foot: bool) { activity(|env, activity| env.call_method(activity, "icons", "(ZZ)V", &[(!top).into(), (!foot).into()]).map(|_| ())); }
