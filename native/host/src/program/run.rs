//! The app run as WebAssembly (native/vm): the newest build that came from the site, else the one that came with the host.
use super::Shown;
use crate::Wake;
use qbix_ui::engine::Given;
use qbix_vm::Vm;
use qbix_vm::updates::Updates;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use winit::event_loop::EventLoopProxy;

/// How long a build runs before it is said to last.
const LASTS: Duration = Duration::from_secs(4);

pub struct Program {
    /// None once closed, for another to open the same folder.
    vm: Option<Box<Vm>>,
    /// The build that runs, and since when until it has lasted.
    build: u64,
    since: Option<Instant>,
    updates: Updates,
    /// The build that came with the host, compiled.
    own: PathBuf,
    /// What the window's events are turned into egui's for (its scale): the app's own is out of reach.
    context: egui::Context,
    proxy: EventLoopProxy<Wake>,
}

/// Where the builds from the site are kept: on Android, out of what the system saves with the person's account, which they
/// would fill.
fn folder() -> PathBuf {
    let data = qbix_core::store::default_dir();
    if cfg!(target_os = "android") && let Some(app) = data.parent() { app.join("no_backup/builds") } else { data.join("builds") }
}

/// The build that came with the host: compiled with the APK (native/compile), unpacked by the installer beside the
/// host's own library.
#[cfg(target_os = "android")]
fn own() -> Result<PathBuf, String> {
    let maps = std::fs::read_to_string("/proc/self/maps").map_err(|e| e.to_string())?;
    let host = maps.lines().filter_map(|l| l.find('/').map(|at| Path::new(&l[at..]))).find(|p| p.ends_with("libqbixhost.so")).ok_or("the host's library is not found")?;
    Ok(host.with_file_name("libqbixapp.so"))
}

/// On a desktop, where this host is only tried: `QBIX_WASM`, what native/guest/build.sh gives, compiled now.
#[cfg(not(target_os = "android"))]
fn own() -> Result<PathBuf, String> {
    let wasm = std::env::var_os("QBIX_WASM").ok_or("QBIX_WASM=target/app.wasm says which app to run")?;
    let compiled = qbix_vm::compile(&std::fs::read(wasm).map_err(|e| e.to_string())?).map_err(|e| format!("{e:?}"))?;
    let to = folder().join("tried");
    std::fs::create_dir_all(folder()).and_then(|()| std::fs::write(&to, compiled)).map_err(|e| e.to_string())?;
    Ok(to)
}

impl Program {
    pub fn new(proxy: EventLoopProxy<Wake>) -> Self {
        let again = proxy.clone();
        let updates = Updates::new(folder(), move || { let _ = again.send_event(Wake::Renew); });
        // Without a number, it is not from the site: nothing newer is asked for.
        if qbix_ui::system::build() > 0 { qbix_ui::system::set_updates(Box::new(updates.clone())) }
        let own = own().unwrap_or_else(|e| panic!("no app to run: {e}"));
        let mut program = Self { vm: None, build: 0, since: None, updates, own, context: Default::default(), proxy };
        program.open();
        program
    }

    /// Opens the newest build that is here.
    fn open(&mut self) {
        let own = qbix_ui::system::build();
        if own > 0 && let Some((build, file)) = self.updates.next(own) {
            match self.run(build, &file) {
                Ok(()) => return,
                Err(e) => {
                    qbix_vm::log(&format!("the build {build} does not open: {e}"));
                    self.updates.refuse(build);
                }
            }
        }
        self.run(own, &self.own.clone()).unwrap_or_else(|e| panic!("the app does not open: {e}"));
    }

    fn run(&mut self, build: u64, file: &Path) -> Result<(), String> {
        let (proxy, begun) = (self.proxy.clone(), Instant::now());
        // SAFETY: what `compile` gave, kept by `updates` in the app's own folder, by the installer, or just now.
        let vm = unsafe { Vm::open(file, &qbix_core::store::default_dir(), move |delay| { let _ = proxy.send_event(Wake::Frame(delay)); }) }.map_err(|e| format!("{e:?}"))?;
        qbix_vm::log(&format!("the build {build} opened in {} ms", begun.elapsed().as_millis()));
        (self.vm, self.build, self.since) = (Some(Box::new(vm)), build, Some(begun));
        Ok(())
    }

    pub fn context(&self) -> &egui::Context { &self.context }

    /// A frame of the app; None when it failed: the one that came with the host is in its place.
    pub fn frame(&mut self, given: Given) -> Option<Shown<'_>> {
        match self.vm.as_mut()?.frame(&given) {
            Ok(f) => {
                if self.since.is_some_and(|s| s.elapsed() > LASTS) { self.lasted() }
                let (stays, d, vm) = (f.drawn.stays, f.drawn, self.vm.as_ref()?);
                Some(Shown { pixels_per_point: d.pixels_per_point, triangles: (!stays).then(|| &vm.layer()[..]), textures: d.textures, platform: d.platform, next: d.next, pictures: f.pictures })
            }
            Err(e) => {
                qbix_vm::log(&format!("the app failed: {e:?}"));
                self.vm = None;
                if self.build > qbix_ui::system::build() {
                    self.updates.refuse(self.build);
                } else if self.since.is_some() {
                    // Opened again, it would fail again.
                    panic!("the app fails as it opens: {e:?}");
                }
                self.open();
                None
            }
        }
    }

    fn lasted(&mut self) { if self.since.take().is_some() { self.updates.lasted() } }

    /// The screen no longer shows the last frame.
    pub fn lost(&mut self) { if let Some(vm) = &mut self.vm { vm.lost() } }

    /// The app leaves the screen, and may be ended there: what it holds is written.
    pub fn rest(&mut self) {
        if let Some(vm) = &mut self.vm { vm.rest() }
        self.lasted();
    }

    /// The program ends: the app closes, its folder written.
    pub fn close(self) { if let Some(vm) = self.vm { vm.close() } }

    /// Puts the newer build that is here in the app's place; whether another app is now there.
    pub fn renew(&mut self) -> bool {
        if self.updates.newest().is_none_or(|b| b <= self.build) { return false }
        // Closed first: two of them would each write the folder as they have it.
        if let Some(vm) = self.vm.take() { vm.close() }
        self.open();
        true
    }
}
