//! The app in the window: the one compiled into the host, or, where the host runs newer builds (`vm`), one that came from
//! the site as WebAssembly. Both are given what the window heard and give what to draw.
use crate::Wake;
use egui::{ClippedPrimitive, PlatformOutput, ScreenshotCallback, TexturesDelta};
use qbix_ui::engine::{Engine, Given};
use std::time::Duration;
use winit::event_loop::EventLoopProxy;

/// What a frame shows.
pub struct Shown<'a> {
    pub pixels_per_point: f32,
    /// None when the screen stays as it is.
    pub triangles: Option<&'a [ClippedPrimitive]>,
    pub textures: TexturesDelta,
    pub platform: PlatformOutput,
    pub next: Option<Duration>,
    pub pictures: Vec<ScreenshotCallback>,
}

pub struct Program {
    runs: Runs,
    /// The last frame's triangles, of the app compiled in.
    triangles: Vec<ClippedPrimitive>,
    /// What the window's events are turned into egui's for (its scale), where the app's own is out of reach.
    #[cfg(feature = "vm")]
    context: egui::Context,
    #[cfg(feature = "vm")]
    proxy: EventLoopProxy<Wake>,
    #[cfg(feature = "vm")]
    newer: newer::Newer,
}

enum Runs {
    Own(Box<Engine>),
    #[cfg(feature = "vm")]
    Newer(Box<qbix_vm::Vm>),
    /// Closed, for another to open the same folder.
    #[cfg(feature = "vm")]
    None,
}

fn own(proxy: &EventLoopProxy<Wake>) -> Runs {
    let proxy = proxy.clone();
    Runs::Own(Box::new(Engine::new(move |delay| { let _ = proxy.send_event(Wake::Frame(delay)); })))
}

impl Program {
    pub fn new(proxy: EventLoopProxy<Wake>) -> Self {
        #[cfg(feature = "vm")]
        {
            let mut newer = newer::Newer::new(proxy.clone());
            let runs = newer.open(&proxy).unwrap_or_else(|| own(&proxy));
            Self { runs, triangles: vec![], context: Default::default(), proxy, newer }
        }
        #[cfg(not(feature = "vm"))]
        Self { runs: own(&proxy), triangles: vec![] }
    }

    pub fn context(&self) -> &egui::Context {
        match &self.runs {
            Runs::Own(e) => e.context(),
            #[cfg(feature = "vm")]
            _ => &self.context,
        }
    }

    /// A frame of the app; None when it failed: the one compiled in is in its place.
    pub fn frame(&mut self, given: Given) -> Option<Shown<'_>> {
        match &mut self.runs {
            Runs::Own(engine) => {
                let made = engine.frame(given);
                let paints = made.triangles.is_some();
                if let Some(t) = made.triangles { self.triangles = t }
                Some(Shown { pixels_per_point: made.pixels_per_point, triangles: paints.then_some(&self.triangles[..]), textures: made.textures, platform: made.platform, next: made.next, pictures: made.pictures })
            }
            #[cfg(feature = "vm")]
            Runs::Newer(vm) => {
                match vm.frame(&given) {
                    Ok(f) => {
                        self.newer.runs();
                        let (stays, d) = (f.drawn.stays, f.drawn);
                        let Runs::Newer(vm) = &self.runs else { return None };
                        Some(Shown { pixels_per_point: d.pixels_per_point, triangles: (!stays).then(|| &vm.layer()[..]), textures: d.textures, platform: d.platform, next: d.next, pictures: f.pictures })
                    }
                    Err(e) => {
                        qbix_vm::log(&format!("the app failed: {e:?}"));
                        self.runs = Runs::None;
                        self.newer.failed();
                        self.runs = own(&self.proxy);
                        None
                    }
                }
            }
            #[cfg(feature = "vm")]
            Runs::None => None,
        }
    }

    /// The screen no longer shows the last frame.
    pub fn lost(&mut self) {
        match &mut self.runs {
            Runs::Own(e) => e.lost(),
            #[cfg(feature = "vm")]
            Runs::Newer(vm) => vm.lost(),
            #[cfg(feature = "vm")]
            Runs::None => {}
        }
    }

    /// The app leaves the screen, and may be ended there: what it holds is written.
    pub fn rest(&mut self) {
        match &mut self.runs {
            Runs::Own(e) => e.app.rest(),
            #[cfg(feature = "vm")]
            Runs::Newer(vm) => {
                vm.rest();
                self.newer.lasted();
            }
            #[cfg(feature = "vm")]
            Runs::None => {}
        }
    }

    /// The program ends: the app closes, its folder written.
    pub fn close(self) {
        #[cfg(feature = "vm")]
        if let Runs::Newer(vm) = self.runs { vm.close() }
    }

    /// Puts the newer build that is here in the app's place; whether another app is now there.
    #[cfg(feature = "vm")]
    pub fn renew(&mut self) -> bool {
        if !self.newer.is_there() { return false }
        // Closed first: two of them would each write the folder as they have it.
        match std::mem::replace(&mut self.runs, Runs::None) {
            Runs::Newer(vm) => vm.close(),
            before => drop(before),
        }
        self.triangles.clear();
        self.runs = self.newer.open(&self.proxy).unwrap_or_else(|| own(&self.proxy));
        true
    }
}

#[cfg(feature = "vm")]
mod newer {
    use super::{Runs, Wake};
    use qbix_vm::Vm;
    use qbix_vm::updates::Updates;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use winit::event_loop::EventLoopProxy;

    /// How long a build runs before it is said to last.
    const LASTS: Duration = Duration::from_secs(4);

    /// The builds that came from the site.
    pub struct Newer {
        updates: Updates,
        /// The one that runs, and since when until it has lasted.
        build: u64,
        since: Option<Instant>,
    }

    /// Where they are kept: on Android, out of what the system saves with the person's account, which they would fill.
    fn folder() -> PathBuf {
        let data = qbix_core::store::default_dir();
        if cfg!(target_os = "android") && let Some(app) = data.parent() { app.join("no_backup/builds") } else { data.join("builds") }
    }

    impl Newer {
        pub fn new(proxy: EventLoopProxy<Wake>) -> Self {
            let updates = Updates::new(folder(), move || { let _ = proxy.send_event(Wake::Renew); });
            qbix_ui::system::set_updates(Box::new(updates.clone()));
            Self { updates, build: qbix_ui::system::build(), since: None }
        }

        /// Whether a build newer than the one that runs is here.
        pub fn is_there(&self) -> bool { self.updates.newest().is_some_and(|b| b > self.build) }

        /// Opens the newest build, if it is newer than the one compiled in.
        pub fn open(&mut self, proxy: &EventLoopProxy<Wake>) -> Option<Runs> {
            self.build = qbix_ui::system::build();
            let (build, file) = match std::env::var_os("QBIX_WASM") {
                Some(wasm) => (u64::MAX, tried(Path::new(&wasm)).inspect_err(|e| qbix_vm::log(e)).ok()?),
                None => self.updates.next(self.build)?,
            };
            let (proxy, begun) = (proxy.clone(), Instant::now());
            // SAFETY: what `compile` gave, kept by `updates` in the app's own folder, or just now.
            match unsafe { Vm::open(&file, &qbix_core::store::default_dir(), move |delay| { let _ = proxy.send_event(Wake::Frame(delay)); }) } {
                Ok(vm) => {
                    qbix_vm::log(&format!("the build {build} opened in {} ms", begun.elapsed().as_millis()));
                    (self.build, self.since) = (build, Some(begun));
                    Some(Runs::Newer(Box::new(vm)))
                }
                Err(e) => {
                    qbix_vm::log(&format!("the build {build} does not open: {e:?}"));
                    self.updates.refuse(build);
                    None
                }
            }
        }

        /// It made a frame.
        pub fn runs(&mut self) { if self.since.is_some_and(|s| s.elapsed() > LASTS) { self.lasted() } }

        pub fn lasted(&mut self) { if self.since.take().is_some() { self.updates.lasted() } }

        pub fn failed(&mut self) {
            self.updates.refuse(self.build);
            (self.build, self.since) = (qbix_ui::system::build(), None);
        }
    }

    /// A build being tried (QBIX_WASM), compiled.
    fn tried(wasm: &Path) -> Result<PathBuf, String> {
        let to = folder().join("tried");
        let compiled = qbix_vm::compile(&std::fs::read(wasm).map_err(|e| e.to_string())?).map_err(|e| format!("{e:?}"))?;
        std::fs::create_dir_all(folder()).and_then(|()| std::fs::write(&to, compiled)).map_err(|e| e.to_string())?;
        Ok(to)
    }
}
