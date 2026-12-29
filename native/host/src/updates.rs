//! The desktop's program replaces itself, where it is one file of the person's own: the AppImage on Linux, wherever they put
//! it; on Windows the program itself, which goes to its own folder the first time, with a shortcut in the Start menu, and
//! needs no rights but theirs. One that came with a package of the system's is left to it.
//!
//! While it is used it fetches the next one from the site (`download/<system>.json` says which, signed, native/served),
//! tries it, and gives it its own place, the old one kept in `.qbix` beside it. The new one runs when the person asks for
//! it, else the next time the app is opened. One that does not last, three times over, gives the place back.
use qbix_core::api::SYSTEM;
use qbix_served::{self as served, TRIES, keep};
use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// What a program asked for its number answers to, and does nothing else.
const ASK: &str = "--build";
/// How long a build is used before it is known to work.
const LASTS: Duration = Duration::from_secs(10);
/// The file of the site that the program is.
const FILE: &str = if cfg!(windows) { "windows-x86_64.bin" } else { "qbix-x86_64.AppImage" };

/// What starts a program: an AppImage as this one was, unpacked first where nothing can be mounted.
fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    if cfg!(target_os = "linux") && std::env::var("APPDIR").is_ok_and(|d| !d.contains("/.mount_")) { command.env("APPIMAGE_EXTRACT_AND_RUN", "1"); }
    command
}

/// The number that a program says of itself: that it starts at all on this machine is worth knowing before it is given the
/// place of one that does.
fn answers(program: &Path) -> Option<u64> {
    let start = || command(program).arg(ASK).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    // Just written, it may be held by what looks for viruses, or by another thread starting a program of its own.
    let mut child = (0..10).find_map(|_| start().inspect_err(|_| std::thread::sleep(Duration::from_millis(300))).ok())?;
    let begun = Instant::now();
    while child.try_wait().ok()?.is_none() {
        if begun.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut said = String::new();
    child.stdout.take()?.read_to_string(&mut said).ok()?;
    said.trim().parse().ok()
}

/// What the site says of the program it has for this system.
#[derive(serde::Deserialize)]
struct Offer {
    build: u64,
    /// What its file weighs, packed, and its digest.
    size: u64,
    sha256: String,
    /// The signature of `said`.
    signature: String,
}

impl Offer {
    /// What is signed: nothing of it can be told of another build, nor of another system's.
    fn said(&self) -> String { format!("qbix {} {} {}", SYSTEM.unwrap_or_default(), self.build, self.sha256) }
}

/// Where a program is, and what it keeps beside it.
#[derive(Clone, Debug, PartialEq)]
struct Place(PathBuf);

impl Place {
    /// The AppImage that this program came out of. What it says of itself is what every program started from it hears too:
    /// it is told by where this one runs from.
    #[cfg(target_os = "linux")]
    fn own() -> Option<Self> {
        let (image, inside) = (std::env::var_os("APPIMAGE")?, std::env::var_os("APPDIR").filter(|d| !d.is_empty())?);
        let me = std::env::current_exe().ok()?;
        me.starts_with(Path::new(&inside).canonicalize().ok()?).then(|| Self(image.into()))
    }

    /// The person's own folder of programs.
    #[cfg(windows)]
    fn own() -> Option<Self> { Some(Self(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs").join("Qbix").join("qbix.exe"))) }

    fn folder(&self) -> &Path { self.0.parent().unwrap_or(Path::new(".")) }

    /// On the same disk, for a program to change places without being copied.
    fn beside(&self, name: &str) -> PathBuf { self.folder().join(".qbix").join(name) }

    fn program(&self, name: &str) -> PathBuf { self.beside(name).with_extension(std::env::consts::EXE_EXTENSION) }

    /// The build being tried here, and how many times it was started.
    fn trying(&self) -> Option<(u64, u64)> { if let [build, times] = served::numbers(&self.beside("trying"))[..] { Some((build, times)) } else { None } }

    fn try_again(&self, build: u64, times: u64) -> io::Result<()> { keep(&self.beside("trying"), format!("{build} {times}").as_bytes()) }

    /// Nothing is being tried here: what is left of it goes, and the folder with it.
    fn tidy(&self) {
        if !self.beside("").exists() { return }
        for gone in [self.beside("trying"), self.program("old"), self.program("bad")] { let _ = fs::remove_file(gone); }
        if let Ok(Some(_alone)) = self.alone() { for gone in [self.program("new"), self.program("me"), self.beside("lock")] { let _ = fs::remove_file(gone); } }
        // Not while it holds which build was given up.
        let _ = fs::remove_dir(self.beside(""));
    }

    /// Fetching a program is for one window at a time (another may be open on another folder of data): None when one is at it.
    fn alone(&self) -> io::Result<Option<File>> {
        fs::create_dir_all(self.beside(""))?;
        let file = File::options().create(true).read(true).append(true).open(self.beside("lock"))?;
        let taken = matches!(file.try_lock(), Err(TryLockError::WouldBlock));
        Ok((!taken).then_some(file))
    }

    /// Writes a program down beside the place, ready to be run.
    fn write(&self, name: &str, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<PathBuf> {
        let new = self.program(name);
        fs::create_dir_all(self.beside(""))?;
        let mut file = File::create(&new)?;
        fill(&mut file)?;
        #[cfg(unix)]
        file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
        // On the disk before it has the place: a power cut then leaves one or the other, whole.
        file.sync_all()?;
        Ok(new)
    }

    /// Gives the place to `new`; the one that had it goes to `aside`, if it is to be kept.
    #[cfg(unix)]
    fn give(&self, new: &Path, aside: Option<PathBuf>) -> io::Result<()> {
        if let Some(aside) = aside {
            let _ = fs::remove_file(&aside);
            fs::hard_link(&self.0, &aside).or_else(|_| fs::copy(&self.0, &aside).map(drop))?;
        }
        fs::rename(new, &self.0)?;
        // A folder that cannot be told to write itself does so in its own time.
        let _ = File::open(self.folder()).and_then(|f| f.sync_all());
        Ok(())
    }

    /// Windows replaces no program that runs, but lets it be moved: for a moment nothing has the place.
    #[cfg(windows)]
    fn give(&self, new: &Path, aside: Option<PathBuf>) -> io::Result<()> {
        if aside.is_none() && fs::rename(new, &self.0).is_ok() { return Ok(()) }
        let aside = aside.unwrap_or_else(|| self.program("bad"));
        let _ = fs::remove_file(&aside);
        fs::rename(&self.0, &aside)?;
        let moved = (0..10).find_map(|_| fs::rename(new, &self.0).inspect_err(|_| std::thread::sleep(Duration::from_millis(100))).ok());
        moved.ok_or_else(|| {
            let e = io::Error::last_os_error();
            let _ = fs::rename(&aside, &self.0);
            e
        })
    }

    /// Before the app opens, for the program that is here: whether another is to run in its place, one kept from before
    /// this one, which never lasted.
    fn gives_back(&self, own: u64) -> bool {
        let old = self.program("old");
        match self.trying() {
            Some((build, times)) if build == own && old.exists() => {
                if times < TRIES { let _ = self.try_again(build, times + 1); return false }
                let _ = keep(&self.beside("refused"), build.to_string().as_bytes());
                if let Err(e) = self.give(&old, None) { eprintln!("the build {build} does not last, and the one before cannot come back: {e}"); return false }
                let _ = fs::remove_file(self.beside("trying"));
                eprintln!("the build {build} is given up");
                true
            }
            // Nothing is being tried, or it never had the place: what is left of it goes.
            _ => { self.tidy(); false }
        }
    }

    /// Puts the program `me` here unless a newer one is: what is here is then to run.
    #[cfg(any(windows, test))]
    fn take(&self, me: &Path, own: u64) -> io::Result<()> {
        if answers(&self.0).is_none_or(|there| there < own) {
            // Read and written, not copied: the mark of what was downloaded stays with the download.
            let new = self.write("me", |file| io::copy(&mut File::open(me)?, file).map(drop))?;
            self.give(&new, None)?;
            for gone in ["trying", "refused"] { let _ = fs::remove_file(self.beside(gone)); }
        }
        Ok(())
    }
}

/// Where the person's own entries of the system's menu are, and their icons.
#[cfg(target_os = "linux")]
fn shared() -> Option<PathBuf> { std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share"))) }

/// Whether the menu has an entry whose program is still there: an AppImage is moved as one likes.
#[cfg(target_os = "linux")]
fn in_menu() -> bool {
    let Some(entry) = shared().map(|d| d.join("applications/qbix.desktop")) else { return true };
    fs::read_to_string(entry).is_ok_and(|e| runs(&e).is_some_and(|program| !program.starts_with('/') || Path::new(&program).exists()))
}

/// The program that an entry of ours runs.
#[cfg(target_os = "linux")]
fn runs(entry: &str) -> Option<String> { entry.lines().find_map(|l| l.strip_prefix("Exec=")).map(|e| e.trim_matches('"').replace("%%", "%")) }

/// The program's entry in the system's menu, and its icon.
#[cfg(target_os = "linux")]
fn menu(program: &Path) -> io::Result<()> {
    let shared = shared().ok_or(io::ErrorKind::NotFound)?;
    let (entries, icons) = (shared.join("applications"), shared.join("icons/hicolor/512x512/apps"));
    fs::create_dir_all(&entries)?;
    fs::create_dir_all(&icons)?;
    fs::write(icons.join("qbix.png"), include_bytes!("../../icon-512.png"))?;
    fs::write(entries.join("qbix.desktop"), entry(&program.to_string_lossy()))
}

/// The entry that runs a program, quoted where its path holds a space.
#[cfg(target_os = "linux")]
fn entry(program: &str) -> String {
    let program = program.replace('%', "%%");
    let exec = if program.contains(' ') { format!("\"{program}\"") } else { program };
    format!("[Desktop Entry]\nType=Application\nName=Qbix\nComment=Speedcubing timer and algorithm trainer\nExec={exec}\nIcon=qbix\nCategories=Game;Utility;\nTerminal=false\n")
}

#[cfg(windows)]
fn shortcut() -> Option<PathBuf> { Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Microsoft/Windows/Start Menu/Programs/Qbix.lnk")) }

#[cfg(windows)]
fn in_menu() -> bool { shortcut().is_none_or(|s| s.exists()) }

/// The program's shortcut in the Start menu, with the icon that the program holds.
#[cfg(windows)]
fn menu(program: &Path) -> io::Result<()> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface};
    let to = shortcut().ok_or(io::ErrorKind::NotFound)?;
    if let Some(folder) = to.parent() { fs::create_dir_all(folder)? }
    let program = program.to_path_buf();
    // On a thread of its own: the window's says itself how it uses COM.
    std::thread::spawn(move || {
        // SAFETY: COM is asked for and given back on this thread, once all that came of it is dropped.
        let made = unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().and_then(|()| {
                let made = (|| {
                    let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                    link.SetPath(&HSTRING::from(program.as_path()))?;
                    if let Some(folder) = program.parent() { link.SetWorkingDirectory(&HSTRING::from(folder))? }
                    link.cast::<IPersistFile>()?.Save(&HSTRING::from(to.as_path()), true)
                })();
                CoUninitialize();
                made
            })
        };
        made.map_err(io::Error::other)
    }).join().unwrap_or_else(|_| Err(io::Error::other("no shortcut")))
}

/// Runs the program that is at `place` instead of this one, as this one was started, without the variables of `ours`.
fn run(place: &Path, ours: &[&str]) -> io::Result<()> {
    let mut next = command(place);
    next.args(std::env::args_os().skip(1));
    for name in ours { next.env_remove(name); }
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" { fn syscall(number: std::ffi::c_long, ...) -> std::ffi::c_long; }
        // SAFETY: close_range(3, all of them, CLOSE_RANGE_CLOEXEC): what is open closes as the next one takes over, the
        // AppImage's own line with what mounted it first of all. A system too old for it leaves them open.
        unsafe { syscall(436, 3u32, u32::MAX, 4u32) };
        Err(std::os::unix::process::CommandExt::exec(&mut next))
    }
    #[cfg(windows)]
    next.spawn().map(drop)
}

/// The place this program runs from, once it is its own.
static HERE: OnceLock<Place> = OnceLock::new();
/// The folder that could not be written in.
static LOCKED: Mutex<Option<PathBuf>> = Mutex::new(None);
/// The program that has the place now is to run once this one is closed.
static AGAIN: AtomicBool = AtomicBool::new(false);

fn locked() -> Option<PathBuf> { LOCKED.lock().unwrap_or_else(|e| e.into_inner()).clone() }

/// What went wrong at a place, kept if it is that nothing may be written there.
fn told<T>(place: &Place, done: io::Result<T>) -> Result<T, String> {
    done.map_err(|e| {
        if matches!(e.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem) { *LOCKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(place.folder().to_path_buf()) }
        e.to_string()
    })
}

/// The first thing the program does: whether it goes on. It does not when it was only asked for its number, nor once the
/// one in its place runs instead. A program built where it runs has no number, and stays as it is.
pub fn start() -> bool {
    let own = qbix_ui::system::build();
    if std::env::args_os().nth(1).is_some_and(|a| a == ASK) {
        println!("{own}");
        return false;
    }
    let Some(place) = SYSTEM.filter(|_| own > 0).and_then(|_| Place::own()) else { return true };
    // Started from the folder of the downloads, it goes to its own.
    #[cfg(windows)]
    if let Ok(me) = std::env::current_exe() && place.0.canonicalize().ok() != me.canonicalize().ok() {
        let Err(e) = told(&place, place.take(&me, own).and_then(|()| run(&place.0, &[]))) else { return false };
        eprintln!("Qbix stays where it is: {e}");
        return true;
    }
    let _ = HERE.set(place);
    true
}

/// The next thing it does, once it is alone to: whether it goes on, or the one before it runs again.
pub fn lasts() -> bool {
    let Some(here) = HERE.get() else { return true };
    if here.gives_back(qbix_ui::system::build()) && run(&here.0, &[]).is_ok() { return false }
    if !in_menu() && let Err(e) = menu(&here.0) { eprintln!("no entry in the menu: {e}") }
    true
}

/// The app is on the screen: it will have lasted in a while.
pub fn shown() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| {
            std::thread::sleep(LASTS);
            closed();
        });
    });
}

/// It lasted, or was closed as it should be. What a newer one that has the place needs is left to it.
pub fn closed() { if let Some(here) = HERE.get() && here.trying().is_some_and(|(build, _)| build == qbix_ui::system::build()) { here.tidy() } }

/// The program ends: the one that took its place runs, if that was asked for.
pub fn follow(ours: &[&str]) { if AGAIN.load(Relaxed) && let Some(here) = HERE.get() && let Err(e) = run(&here.0, ours) { eprintln!("the new version does not start: {e}") } }

#[derive(Clone)]
pub struct Updates(Arc<Inner>);

struct Inner {
    place: Place,
    own: u64,
    key: String,
    /// The number of the program that has the place.
    placed: AtomicU64,
    /// The one on its way, and how much of it is here, in hundredths.
    coming: Mutex<Option<(u64, u8)>>,
    /// Has the window close, for the new one to run.
    leave: Box<dyn Fn() + Send + Sync>,
}

impl Updates {
    /// None for a program that is not its own: it has nowhere to put a newer one.
    pub fn new(leave: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        // Kept out of its folder, it says so to who looks for a newer one.
        let place = HERE.get().cloned().or_else(|| if locked().is_some() { Place::own() } else { None })?;
        Some(Self::at(place, qbix_ui::system::build(), served::KEY, leave))
    }

    fn at(place: Place, own: u64, key: &str, leave: impl Fn() + Send + Sync + 'static) -> Self { Self(Arc::new(Inner { place, own, key: key.into(), placed: AtomicU64::new(own), coming: Mutex::default(), leave: Box::new(leave) })) }

    fn coming(&self) -> MutexGuard<'_, Option<(u64, u8)>> { self.0.coming.lock().unwrap_or_else(|e| e.into_inner()) }

    /// Whether what the site offers is to be fetched: newer than this one, signed for this system, not given up before.
    fn wants(&self, offer: &Offer) -> bool { offer.build > self.0.own && !served::numbers(&self.0.place.beside("refused")).contains(&offer.build) && served::genuine(&self.0.key, &offer.said(), &offer.signature) }

    /// Fetches the program that is offered, checks it, tries it and gives it the place.
    fn fetch(&self, server: &str, offer: &Offer) -> Result<(), String> {
        let place = &self.0.place;
        let Some(_alone) = told(place, place.alone())? else { return Err("another window is at it".into()) };
        // One that the person built has the place: it is theirs to replace.
        let Some(there) = answers(&place.0).filter(|n| *n > 0) else { return Err("the program in its place has no number".into()) };
        if there < offer.build {
            let file = served::fetch(server, FILE, offer.build, |share| *self.coming() = Some((offer.build, share.min(99) as u8)))?;
            if file.len() as u64 != offer.size || !served::is(&offer.sha256, &file) { return Err("it is not the build that is offered".into()) }
            let new = told(place, place.write("new", |new| if cfg!(windows) { served::unpack(&file, new).map(drop) } else { new.write_all(&file) }))?;
            if answers(&new) != Some(offer.build) {
                let _ = fs::remove_file(new);
                let _ = keep(&place.beside("refused"), offer.build.to_string().as_bytes());
                return Err("it does not start here".into());
            }
            if answers(&place.0) != Some(there) { return Err("another program took the place meanwhile".into()) }
            // Said before it has the place: how many times it is started counts from the first. The one kept is the last
            // that is known to work, which one never started is not.
            told(place, place.try_again(offer.build, 0).and_then(|()| place.give(&new, (there == self.0.own).then(|| place.program("old")))))?;
        }
        self.0.placed.store(offer.build.max(there), Relaxed);
        Ok(())
    }
}

impl qbix_ui::system::Updates for Updates {
    fn begin(&self, server: &str, build: u64) -> bool {
        let Some(offer) = served::offer::<Offer>(server, &format!("{}.json", SYSTEM.unwrap_or_default())) else { return false };
        if offer.build < build || !self.wants(&offer) { return false }
        {
            let mut coming = self.coming();
            if coming.is_some() { return true }
            *coming = Some((offer.build, 0));
        }
        let (own, server) = (self.clone(), server.to_string());
        std::thread::spawn(move || {
            if let Err(e) = own.fetch(&server, &offer) { eprintln!("the build {} did not come: {e}", offer.build) }
            *own.coming() = None;
        });
        true
    }

    fn here(&self, build: u64) -> Option<u8> {
        if let Some((b, share)) = *self.coming() && b >= build { return Some(share) }
        let placed = self.0.placed.load(Relaxed);
        (placed > self.0.own && placed >= build).then_some(100)
    }

    fn finish(&self, _build: u64) -> bool {
        AGAIN.store(true, Relaxed);
        (self.0.leave)();
        true
    }

    fn locked(&self) -> Option<PathBuf> { locked() }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use qbix_ui::system::Updates as _;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// A folder with a program in its place, and a site that serves another.
    struct World {
        dir: PathBuf,
        site: String,
        files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
        /// How many times the next file is cut on its way.
        cuts: Arc<AtomicU64>,
    }

    fn number(program: &Path) -> u64 { answers(program).unwrap_or(0) }
    fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }
    fn pair() -> Ed25519KeyPair { Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap() }
    fn key() -> String { hex(pair().public_key().as_ref()) }

    /// A program that says its number when it is asked, as ours does.
    fn program(says: &str) -> Vec<u8> { format!("#!/bin/sh\n[ \"$1\" = {ASK} ] && echo {says}\n").into_bytes() }

    impl World {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("qbix-program-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let w = Self { dir, site: format!("http://{}/", listener.local_addr().unwrap()), files: Arc::default(), cuts: Arc::default() };
            let (files, cuts) = (w.files.clone(), w.cuts.clone());
            std::thread::spawn(move || for line in listener.incoming() {
                let mut line = line.unwrap();
                let mut asked = String::new();
                BufReader::new(&line).read_line(&mut asked).unwrap();
                let name = asked.split(['/', '?', ' ']).nth(3).unwrap_or_default().to_string();
                let file = files.lock().unwrap().get(&name).cloned();
                let _ = write!(line, "HTTP/1.1 {}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", if file.is_some() { "200 OK" } else { "404 Not Found" }, file.as_ref().map_or(0, Vec::len));
                let mut file = file.unwrap_or_default();
                if name == FILE && cuts.load(Relaxed) > 0 { cuts.fetch_sub(1, Relaxed); file.truncate(file.len() / 2); }
                let _ = line.write_all(&file);
            });
            w.put(&program("5"));
            w
        }
        fn place(&self) -> Place { Place(self.dir.join("qbix")) }
        fn put(&self, program: &[u8]) { let new = self.place().write("hand", |f| f.write_all(program)).unwrap(); fs::rename(new, self.place().0).unwrap(); }
        /// The site offers a program, as `build`.
        fn offers(&self, build: u64, program: &[u8]) {
            let mut offer = Offer { build, size: program.len() as u64, sha256: hex(ring::digest::digest(&ring::digest::SHA256, program).as_ref()), signature: String::new() };
            offer.signature = hex(pair().sign(offer.said().as_bytes()).as_ref());
            self.files.lock().unwrap().insert(FILE.into(), program.into());
            self.says(&offer);
        }
        fn says(&self, o: &Offer) { self.files.lock().unwrap().insert(format!("{}.json", SYSTEM.unwrap()), format!("{{\"build\": {}, \"size\": {}, \"sha256\": \"{}\", \"signature\": \"{}\"}}", o.build, o.size, o.sha256, o.signature).into_bytes()); }
        fn offer(&self) -> Offer { served::offer(&self.site, &format!("{}.json", SYSTEM.unwrap())).unwrap() }
        fn updates(&self) -> Updates { Updates::at(self.place(), 5, &key(), || {}) }
        /// Whether the build that is offered comes to have the place.
        fn comes(&self, u: &Updates, build: u64) -> bool {
            if !u.begin(&self.site, build) { return false }
            while u.coming().is_some() { std::thread::sleep(Duration::from_millis(5)) }
            u.here(build) == Some(100)
        }
        fn there(&self) -> u64 { number(&self.place().0) }
    }
    impl Drop for World {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.dir); }
    }

    #[test]
    fn a_newer_program_takes_the_place_of_this_one() {
        let w = World::new("newer");
        let u = w.updates();
        assert!(!w.comes(&u, 6) && w.there() == 5, "the site has none");
        w.offers(6, &program("6"));
        // The network is lost on the way: it is asked for again.
        w.cuts.store(1, Relaxed);
        assert!(w.comes(&u, 6) && w.there() == 6);
        let place = w.place();
        assert_eq!((place.trying(), number(&place.program("old"))), (Some((6, 0)), 5), "the old one is kept");
        // Another comes before it was ever started: the one kept is still the last known to work.
        w.offers(7, &program("7"));
        assert!(w.comes(&u, 7) && w.there() == 7);
        assert_eq!((place.trying(), number(&place.program("old"))), (Some((7, 0)), 5));
        // It lasts.
        assert!(!place.gives_back(7));
        place.tidy();
        assert!(w.there() == 7 && !place.beside("").exists(), "nothing is left of it");
    }

    #[test]
    fn nothing_else_takes_it() {
        let w = World::new("else");
        let u = w.updates();
        w.offers(6, &program("6"));
        let good = w.offer();
        let refused = |o: Offer, why: &str| { w.says(&o); assert!(!w.comes(&u, 1) && w.there() == 5 && u.coming().is_none(), "{why}"); };
        refused(Offer { signature: hex(&[1; 64]), ..w.offer() }, "signed by nobody");
        refused(Offer { build: 7, signature: good.signature.clone(), sha256: good.sha256.clone(), size: good.size }, "signed as another build");
        refused(Offer { size: good.size + 1, signature: good.signature.clone(), sha256: good.sha256.clone(), build: 6 }, "of another size");
        assert!(!Updates::at(w.place(), 5, served::KEY, || {}).wants(&good), "signed with another key");
        for build in [4, 5] {
            w.offers(build, &program("6"));
            assert!(!w.comes(&u, 1) && w.there() == 5, "no newer");
        }
        // The site's file is cut, or another.
        w.offers(6, &program("6"));
        w.files.lock().unwrap().get_mut(FILE).unwrap().pop();
        assert!(!w.comes(&u, 6) && w.there() == 5);
        assert!(!w.place().program("new").exists() && w.place().trying().is_none());
        // One that the person built has the place.
        w.put(&program("0"));
        w.offers(6, &program("6"));
        assert!(!w.comes(&u, 6) && fs::read(w.place().0).unwrap() == program("0"));
    }

    #[test]
    fn one_that_does_not_start_never_has_the_place() {
        let w = World::new("start");
        let u = w.updates();
        for (build, starts) in [(6, "5"), (7, ""), (8, "; exit 1")] {
            w.offers(build, &program(starts));
            assert!(!w.comes(&u, build) && w.there() == 5);
            assert!(!u.wants(&w.offer()), "nor is it fetched again");
        }
        w.offers(9, b"not a program");
        assert!(!w.comes(&u, 9) && w.there() == 5);
        w.offers(10, &program("10"));
        assert!(w.comes(&u, 10) && w.there() == 10);
    }

    #[test]
    fn one_that_never_lasts_gives_the_place_back() {
        let w = World::new("lasts");
        let (u, place) = (w.updates(), w.place());
        w.offers(6, &program("6"));
        assert!(w.comes(&u, 6));
        for _ in 0..TRIES { assert!(!place.gives_back(6) && w.there() == 6) }
        assert!(place.gives_back(6) && w.there() == 5);
        assert!(!place.gives_back(5) && place.trying().is_none() && !place.program("old").exists());
        assert!(!w.comes(&w.updates(), 6), "nor is it fetched again");
        // The power cut before it had the place: what was begun is forgotten.
        fs::write(place.program("new"), b"half").unwrap();
        fs::copy(&place.0, place.program("old")).unwrap();
        place.try_again(7, 0).unwrap();
        assert!(!place.gives_back(5) && w.there() == 5);
        assert!(place.trying().is_none() && !place.program("old").exists() && !place.program("new").exists());
    }

    #[test]
    fn one_window_at_a_time_fetches_it() {
        let w = World::new("window");
        w.offers(6, &program("6"));
        let other = w.place().alone().unwrap().unwrap();
        assert!(!w.comes(&w.updates(), 6) && w.there() == 5);
        drop(other);
        assert!(w.comes(&w.updates(), 6) && w.there() == 6);
        // The other one finds it there.
        assert!(w.comes(&w.updates(), 6));
        assert_eq!(number(&w.place().program("old")), 5);
    }

    #[test]
    fn a_program_puts_itself_in_its_place() {
        let w = World::new("place");
        let (mine, place) = (w.dir.join("download"), Place(w.dir.join("home/bin/qbix")));
        for (mine_is, there) in [(5, 5), (7, 7), (6, 7)] {
            fs::write(&mine, program(&mine_is.to_string())).unwrap();
            place.take(&mine, mine_is).unwrap();
            assert_eq!(number(&place.0), there, "never an older one");
        }
        // One that does not start is no loss.
        fs::write(&place.0, "not a program").unwrap();
        place.take(&mine, 6).unwrap();
        assert_eq!(number(&place.0), 6);
    }

    #[test]
    fn a_folder_that_cannot_be_written_in_is_told() {
        use std::os::unix::fs::PermissionsExt;
        let w = World::new("closed");
        w.offers(6, &program("6"));
        w.place().tidy();
        fs::set_permissions(&w.dir, fs::Permissions::from_mode(0o555)).unwrap();
        // Root writes where it likes.
        if File::create(w.dir.join("x")).is_err() {
            let u = w.updates();
            assert!(!w.comes(&u, 6) && w.there() == 5);
            assert_eq!(u.locked(), Some(w.dir.clone()));
        }
        fs::set_permissions(&w.dir, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn the_entry_of_the_menu_runs_the_program() {
        assert!(entry("/home/ana/.local/bin/qbix").contains("\nExec=/home/ana/.local/bin/qbix\n"));
        assert!(entry("/home/ana lee/50%/qbix").contains("\nExec=\"/home/ana lee/50%%/qbix\"\n"));
        for program in ["/home/ana/.local/bin/qbix", "/home/ana lee/50%/qbix"] { assert_eq!(runs(&entry(program)).as_deref(), Some(program)) }
    }
}
