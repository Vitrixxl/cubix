//! How a newer build of the app comes to a phone: fetched from the site as WebAssembly (native/guest), compiled for the
//! phone's processor while the app is used, kept, and run in place of the one compiled into the host, at once if the person
//! asks for it, else the next time the app is opened. The host's own comes back as soon as it is as new, or if that one
//! fails.
//!
//! The site's `download/app.json` says which build `download/app.bin` is, gzipped, with its signature: only what is made
//! with the key of `ota.pub` is run, whoever holds the site.
use qbix_core::net;
use ring::digest::{SHA256, digest};
use ring::signature::{ED25519, UnparsedPublicKey};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The key a build is signed with (its public half, in hexadecimal).
const KEY: &str = include_str!("../ota.pub");
/// The most a build weighs, on the site and unpacked.
const MOST: u64 = 64 << 20;
/// How many times a build is started without lasting before it is given up.
const TRIES: u32 = 3;

fn bytes(hex: &str) -> Option<Vec<u8>> {
    let hex = hex.trim();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()).collect()
}

/// What the site says of the build it has.
#[derive(serde::Deserialize)]
struct Offer {
    build: u64,
    /// The host it is made for (`frame::VERSION`).
    version: u32,
    /// The digest of the file, and the signature of `said`.
    sha256: String,
    signature: String,
}

impl Offer {
    /// What is signed: nothing of it can be told of another build.
    fn said(&self) -> String { format!("qbix app {} {} {}", self.build, self.version, self.sha256) }

    fn genuine(&self, key: &str) -> bool { bytes(key).zip(bytes(&self.signature)).is_some_and(|(key, signature)| UnparsedPublicKey::new(&ED25519, key).verify(self.said().as_bytes(), &signature).is_ok()) }

    fn is(&self, file: &[u8]) -> bool { bytes(&self.sha256).is_some_and(|d| d == digest(&SHA256, file).as_ref()) }
}

/// Written whole or not at all.
fn keep(to: &Path, bytes: &[u8]) -> io::Result<()> {
    let new = to.with_extension("new");
    let mut file = File::create(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(new, to)
}

/// Compiles a build on half the cores, after everything else: the person may be solving.
fn compile(wasm: &[u8]) -> Result<Vec<u8>, String> {
    #[cfg(target_os = "android")]
    unsafe extern "C" { fn nice(more: i32) -> i32; }
    let pool = rayon::ThreadPoolBuilder::new().num_threads(qbix_core::host::cores().div_ceil(2)).start_handler(|_| {
        // SAFETY: a number; on Linux it is this thread's alone.
        #[cfg(target_os = "android")]
        unsafe { nice(10) };
    }).build().map_err(|e| e.to_string())?;
    pool.install(|| crate::compile(wasm)).map_err(|e| format!("{e:?}"))
}

#[derive(Clone)]
pub struct Updates(Arc<Inner>);

struct Inner {
    folder: PathBuf,
    /// The build on its way or here, and how much of it is, in hundredths.
    here: Mutex<Option<(u64, u8)>>,
    /// Has the host run it.
    run: Box<dyn Fn() + Send + Sync>,
}

impl Updates {
    /// The builds kept in `folder`; `run` is called when one is to take the app's place.
    pub fn new(folder: PathBuf, run: impl Fn() + Send + Sync + 'static) -> Self { Self(Arc::new(Inner { folder, here: Mutex::default(), run: Box::new(run) })) }

    fn file(&self, build: u64) -> PathBuf { self.0.folder.join(format!("app-{build}.run")) }

    fn number(&self, name: &str) -> Vec<u64> { fs::read_to_string(self.0.folder.join(name)).unwrap_or_default().split_whitespace().filter_map(|n| n.parse().ok()).collect() }

    /// The builds kept, the newest first.
    fn kept(&self) -> Vec<u64> {
        let mut all: Vec<u64> = fs::read_dir(&self.0.folder).into_iter().flatten().flatten().filter_map(|f| f.file_name().to_str()?.strip_prefix("app-")?.strip_suffix(".run")?.parse().ok()).collect();
        all.sort_by(|a, b| b.cmp(a));
        all
    }

    /// The newest build that is here.
    pub fn newest(&self) -> Option<u64> { self.kept().first().copied() }

    /// The build to run in place of the host's own, if one is newer, and its file. Called as it is about to run: one that
    /// was, time and again, without `lasted` being said of it is given up.
    pub fn next(&self, own: u64) -> Option<(u64, PathBuf)> {
        let mut found = None;
        for build in self.kept() {
            if build <= own || found.is_some() { let _ = fs::remove_file(self.file(build)); } else { found = Some(build) }
        }
        let build = found?;
        let tries = match self.number("trying")[..] { [b, n] if b == build => n as u32, _ => 0 };
        if tries >= TRIES {
            self.refuse(build);
            return None;
        }
        // Not written, a build that fails would be tried for ever.
        keep(&self.0.folder.join("trying"), format!("{build} {}", tries + 1).as_bytes()).ok()?;
        Some((build, self.file(build)))
    }

    /// The build that runs has been used a while.
    pub fn lasted(&self) { let _ = fs::remove_file(self.0.folder.join("trying")); }

    /// A build failed: it is neither run nor fetched again.
    pub fn refuse(&self, build: u64) {
        crate::log(&format!("the build {build} is given up"));
        let _ = keep(&self.0.folder.join("refused"), build.to_string().as_bytes());
        let _ = fs::remove_file(self.file(build));
        self.lasted();
        *self.lock() = None;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(u64, u8)>> { self.0.here.lock().unwrap_or_else(|e| e.into_inner()) }

    /// Fetches the build that is offered, checks it, compiles it and keeps it.
    fn fetch(&self, server: &str, offer: &Offer) -> Result<(), String> {
        let at = |percent: u64| *self.lock() = Some((offer.build, percent.min(99) as u8));
        // Compiling is told as the last tenth.
        let url = format!("{server}/download/app.bin?{}", offer.build);
        let mut tried = 0;
        let packed = loop {
            tried += 1;
            match net::download(&url, MOST, |here, all| at(if all > 0 { here * 90 / all } else { 0 })) {
                Ok(b) => break b,
                Err(e) if tried == 5 => return Err(e),
                Err(_) => std::thread::sleep(std::time::Duration::from_secs(tried * 3)),
            }
        };
        if !offer.is(&packed) { return Err("it is not the build that is offered".into()) }
        at(90);
        let mut wasm = vec![];
        flate2::read::GzDecoder::new(&packed[..]).take(MOST).read_to_end(&mut wasm).map_err(|e| e.to_string())?;
        let compiled = compile(&wasm)?;
        fs::create_dir_all(&self.0.folder).and_then(|()| keep(&self.file(offer.build), &compiled)).map_err(|e| e.to_string())
    }
}

impl qbix_ui::system::Updates for Updates {
    fn begin(&self, server: &str, build: u64) -> bool {
        let server = server.trim_end_matches('/');
        let ask = net::Request { method: "GET", url: &format!("{server}/download/app.json"), token: None, body: None, seconds: 15 };
        let Some(offer) = net::fetch(&ask).ok().filter(|r| r.status == 200).and_then(|r| serde_json::from_slice::<Offer>(&r.body.ok()?).ok()) else { return false };
        if offer.build < build || offer.version != qbix_ui::frame::VERSION || self.number("refused").contains(&offer.build) || !offer.genuine(KEY) { return false }
        // It is told of as the one asked for.
        let offer = Offer { build: offer.build, ..offer };
        {
            let mut here = self.lock();
            if here.is_some() { return true }
            *here = Some((offer.build, 0));
        }
        let (own, server) = (self.clone(), server.to_string());
        std::thread::spawn(move || {
            let done = own.fetch(&server, &offer);
            if let Err(e) = &done { crate::log(&format!("the build {} did not come: {e}", offer.build)) }
            *own.lock() = done.is_ok().then_some((offer.build, 100));
        });
        true
    }

    fn here(&self, build: u64) -> Option<u8> {
        if let Some((b, n)) = *self.lock() && b >= build { return Some(n) }
        self.newest().is_some_and(|b| b >= build).then_some(100)
    }

    fn finish(&self, _build: u64) -> bool {
        (self.0.run)();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("qbix-updates-{name}-{}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn updates(&self) -> Updates { Updates::new(self.0.clone(), || {}) }
    }
    impl Drop for Folder {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }

    #[test]
    fn only_what_the_key_signed_is_genuine() {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let key = hex(pair.public_key().as_ref());
        let mut offer = Offer { build: 9, version: 1, sha256: hex(digest(&SHA256, b"app").as_ref()), signature: String::new() };
        assert!(!offer.genuine(&key));
        offer.signature = hex(pair.sign(offer.said().as_bytes()).as_ref());
        assert!(offer.genuine(&key) && offer.is(b"app") && !offer.is(b"apq"));
        assert!(!offer.genuine(KEY), "another key's");
        offer.build = 10;
        assert!(!offer.genuine(&key), "said of another build");
        assert_eq!(bytes(KEY).map(|k| k.len()), Some(32));
    }

    #[test]
    fn the_newest_runs_until_the_host_is_as_new() {
        let f = Folder::new("newest");
        let u = f.updates();
        assert!(u.next(5).is_none());
        for b in [6, 8, 7] { fs::write(u.file(b), "x").unwrap() }
        assert_eq!(u.next(5), Some((8, u.file(8))));
        assert_eq!(u.kept(), [8], "the others go");
        assert_eq!(u.next(8), None);
        assert!(u.kept().is_empty());
    }

    #[test]
    fn one_that_never_lasts_is_given_up_and_one_that_does_is_not() {
        let f = Folder::new("lasts");
        let u = f.updates();
        fs::write(u.file(8), "x").unwrap();
        for _ in 0..2 { assert!(u.next(5).is_some()) }
        u.lasted();
        for _ in 0..TRIES { assert!(u.next(5).is_some()) }
        assert!(u.next(5).is_none() && u.kept().is_empty());
        assert_eq!(u.number("refused"), [8]);
        // Another one has all its chances.
        fs::write(u.file(9), "x").unwrap();
        assert!(u.next(5).is_some());
    }
}
