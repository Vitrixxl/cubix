//! The app the host runs, and how a newer one arrives over the air.
//!
//! The app (native/ui) is WebAssembly, run by an interpreter (wasmi): the stores allow downloaded code only so. One is
//! shipped inside the host; the server offers the latest at `download/app.json` (`{"build": N}`) and
//! `download/app.wasm`. A newer one is downloaded in the background as `app-N.wasm` and run from the next start.
//! One that fails to load, or fails a frame, is deleted and the shipped one runs instead. One that asks the host for
//! something this host does not have fails to load, so it waits for the host's update from the store.
use std::path::{Path, PathBuf};
use scrambler::Rng;
use wasmi::{Caller, Engine, Extern, Linker, Memory, Module, Store, TypedFunc};

/// The app shipped with this host.
const SHIPPED: &[u8] = include_bytes!(env!("QBIX_UI_WASM"));

/// The build of the app shipped (the minute of the last commit that changed it), 0 in a development build.
pub fn shipped_build() -> u64 { option_env!("QBIX_BUILD").and_then(|b| b.parse().ok()).unwrap_or(0) }

pub fn server() -> String { std::env::var("QBIX_SERVER").ok().or(option_env!("QBIX_SERVER").map(String::from)).unwrap_or_else(|| "https://cubix.vitrixxl.fr".into()) }

pub enum App {
    Wasm { store: Store<Rng>, memory: Memory, input: TypedFunc<u32, u32>, frame: TypedFunc<(), u32>, output: TypedFunc<(), u32> },
    /// The same app compiled into the host (`QBIX_NATIVE`), to measure what the interpreter costs.
    Native,
}

impl App {
    fn wasm(bytes: &[u8]) -> Result<App, wasmi::Error> {
        let engine = Engine::default();
        let module = Module::new(&engine, bytes)?;
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        let mut store = Store::new(&engine, Rng::new(seed));
        let mut linker = Linker::<Rng>::new(&engine);
        linker.func_wrap("qbix", "scramble", scramble)?;
        let instance = linker.instantiate_and_start(&mut store, &module)?;
        let memory = instance.get_memory(&store, "memory").ok_or_else(|| wasmi::Error::new("no memory"))?;
        let input = instance.get_typed_func(&store, "qbix_input")?;
        let frame = instance.get_typed_func(&store, "qbix_frame")?;
        let output = instance.get_typed_func(&store, "qbix_output")?;
        Ok(App::Wasm { store, memory, input, frame, output })
    }

    /// Runs a frame on `input` (the JSON `native/ui` reads) and returns what to draw.
    pub fn frame(&mut self, input: &[u8]) -> Result<Vec<u8>, String> {
        match self {
            App::Wasm { store, memory, input: at, frame, output } => {
                let ptr = at.call(&mut *store, input.len() as u32).map_err(|e| e.to_string())?;
                memory.write(&mut *store, ptr as usize, input).map_err(|e| e.to_string())?;
                let len = frame.call(&mut *store, ()).map_err(|e| e.to_string())?;
                if len == 0 {
                    return Err("the app could not read its input".into());
                }
                let ptr = output.call(&mut *store, ()).map_err(|e| e.to_string())?;
                let mut out = vec![0; len as usize];
                memory.read(&*store, ptr as usize, &mut out).map_err(|e| e.to_string())?;
                Ok(out)
            }
            App::Native => {
                // SAFETY: the buffer `qbix_input` returns is `input.len()` long, and the output `len` long.
                unsafe {
                    std::ptr::copy_nonoverlapping(input.as_ptr(), qbix_ui::qbix_input(input.len() as u32), input.len());
                    let len = qbix_ui::qbix_frame();
                    if len == 0 {
                        return Err("the app could not read its input".into());
                    }
                    Ok(std::slice::from_raw_parts(qbix_ui::qbix_output(), len as usize).to_vec())
                }
            }
        }
    }
}

/// The app's `scramble(event, len, out, cap) -> written`: a scramble of the event named at `event`, written at `out`.
fn scramble(mut caller: Caller<'_, Rng>, event: u32, len: u32, out: u32, cap: u32) -> u32 {
    let Some(memory) = caller.get_export("memory").and_then(Extern::into_memory) else { return 0 };
    let mut id = vec![0; len as usize];
    if memory.read(&caller, event as usize, &mut id).is_err() {
        return 0;
    }
    let mut text = String::new();
    if !scrambler::event(&String::from_utf8_lossy(&id), caller.data_mut(), &mut text) || text.len() > cap as usize {
        return 0;
    }
    if memory.write(&mut caller, out as usize, text.as_bytes()).is_err() { 0 } else { text.len() as u32 }
}

/// Where downloaded apps are kept.
pub fn dir() -> PathBuf {
    let base = std::env::var_os("QBIX_DATA_DIR").map(PathBuf::from).unwrap_or_else(|| std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share"))).unwrap_or_else(|| ".".into()).join("qbix"));
    base.join("ota")
}

/// The apps downloaded, the newest first.
fn downloaded(dir: &Path) -> Vec<(u64, PathBuf)> {
    let mut found: Vec<(u64, PathBuf)> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| {
        let name = e.file_name().into_string().ok()?;
        Some((name.strip_prefix("app-")?.strip_suffix(".wasm")?.parse().ok()?, e.path()))
    }).collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found
}

/// The app to run and its build: the newest downloaded one that loads and is newer than the one shipped, else that one.
pub fn load(dir: &Path) -> (App, u64) {
    if std::env::var_os("QBIX_NATIVE").is_some() {
        return (App::Native, shipped_build());
    }
    for (build, path) in downloaded(dir) {
        if build <= shipped_build() {
            let _ = std::fs::remove_file(path);
            continue;
        }
        match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| App::wasm(&b).map_err(|e| e.to_string())) {
            Ok(app) => return (app, build),
            Err(e) => {
                eprintln!("qbix: the app {build} does not load ({e}); it is deleted");
                let _ = std::fs::remove_file(path);
            }
        }
    }
    (App::wasm(SHIPPED).expect("the app shipped loads"), shipped_build())
}

/// The shipped app, after the downloaded one `build` failed: that one is deleted.
pub fn fall_back(dir: &Path, build: u64) -> App {
    let _ = std::fs::remove_file(dir.join(format!("app-{build}.wasm")));
    App::wasm(SHIPPED).expect("the app shipped loads")
}

/// Downloads the server's app, in the background, if it is newer than `current`; it runs from the next start.
pub fn fetch(dir: PathBuf, current: u64) {
    std::thread::spawn(move || {
        let server = server();
        let get = |path: &str| ureq::get(format!("{}/download/{path}", server.trim_end_matches('/'))).call().ok();
        let Some(build) = get("app.json").and_then(|mut r| r.body_mut().read_to_string().ok()).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()?.get("build")?.as_u64()) else { return };
        if build <= current {
            return;
        }
        let Some(bytes) = get("app.wasm").and_then(|mut r| r.body_mut().with_config().limit(64 << 20).read_to_vec().ok()) else { return };
        // Only a module that loads is kept; written aside, then renamed, so a half-written file is never taken.
        if App::wasm(&bytes).is_err() || std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let part = dir.join("app.part");
        if std::fs::write(&part, &bytes).is_ok() && std::fs::rename(&part, dir.join(format!("app-{build}.wasm"))).is_ok() {
            for (old, path) in downloaded(&dir) {
                if old != build {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    });
}

/// What a frame costs, interpreted and compiled in: `cargo test -p qbix-host --release -- --ignored --nocapture`.
#[test]
#[ignore]
fn frame_cost() {
    use egui::{Event, PointerButton, Pos2, RawInput, Rect};
    let run = |mut app: App| {
        let mut costs = Vec::new();
        for i in 0..400 {
            let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(392.0, 844.0))), time: Some(i as f64 / 60.0), ..Default::default() };
            // Pressed at frame 10, let go at 40 (the timer runs), pressed again at 390 (it stops).
            for (at, pressed) in [(10, true), (40, false), (390, true)] {
                if i == at {
                    raw.events.push(Event::PointerButton { pos: Pos2::new(200.0, 600.0), button: PointerButton::Primary, pressed, modifiers: Default::default() });
                }
            }
            let input = serde_json::to_vec(&serde_json::json!({ "raw": raw, "took": 0 })).unwrap();
            let started = std::time::Instant::now();
            crate::app::App::frame(&mut app, &input).unwrap();
            costs.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        let running = &costs[50..380];
        (costs[0], running.iter().sum::<f64>() / running.len() as f64, running.iter().copied().fold(0.0, f64::max))
    };
    scrambler::prepare();
    let (first, mean, max) = run(App::wasm(SHIPPED).unwrap());
    println!("interpreted: first frame {first:.1} ms, running {mean:.2} ms (max {max:.2})");
    let (first, mean, max) = run(App::Native);
    println!("compiled:    first frame {first:.1} ms, running {mean:.2} ms (max {max:.2})");
}
