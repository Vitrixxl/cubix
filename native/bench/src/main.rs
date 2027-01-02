//! The app without a window: it is drawn off the screen, on a clock moved by hand, and a script presses, waits and
//! looks. Its motions are filmed frame by frame, the same at every run, its texts are read back with their places, its
//! frames are timed. See `HELP`, or run it with nothing.
mod count;
mod film;
mod gpu;
mod stage;
mod twin;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

const HELP: &str = r#"qbix-bench [options] "step; step; …"     (or the steps on standard input, one a line)

Options
  --size 1440x900     the window, in points (phones: 392x844, 360x640; tablets: 800x1280)
  --scale 1           pixels to a point of what is written
  --android           touched, not pointed at, and laid out as on Android (the default under 720 of width)
  --mouse             pointed at, whatever the size
  --bars 0,24,0,48    what Android's bars cover: left, top, right, bottom (its three buttons are 48 high)
  --fps 60            frames to a second of the clock
  --data DIR          the app's folder (default: an empty one, made for the run); a copy of it is used
  --out DIR           where pictures go (default: .)
  --lang fr           the interface's language (default: en)
  --pref key=value    a setting of `prefs`, as many as wanted ("theme.mode=light", "theme.pair=ink")
  --env KEY=value     a variable of the app's own ("QBIX_SECTION=algs"), as many as wanted
  --wasm FILE         runs that build of the app (guest/build.sh) beside the one compiled in: `time` and `shot` give both
  --intro             lets the app's first second play (skipped otherwise)

Steps
  settle              frames until the app asks for none (its motions over, its threads back)
  wait 0.5            that many seconds of the clock
  net 2               up to that many real seconds for the network, until nothing comes any more
  tap TEXT            presses the text shown ("tap Training"), or what the interface's language says for it;
                      "tap 2:TEXT" the second one from the top
  tap @TRASH          presses an icon, by its name in ui/src/icon.rs
  tap 120,300         presses a place
  down X | up         a press begun, let go; X as for tap
  move X | gone       the pointer goes there, leaves the window
  drag X Y 0.25       pressed at X, let go at Y after that many seconds (flung if it is short)
  wheel 300,400 -240  a touchpad's strokes there, that many points in all
  seek 300,400 TEXT   what is there scrolled until the text is shown
  key space           a key pressed and let go: space escape enter up down left right back backspace, or a letter
  hold space | free space
  taken               the system takes the finger that is down
  away                the window loses the keys
  type TEXT           typed in the field that has the focus
  size 392x844        the window resized
  scale 2             the window on a screen of that many pixels to a point
  blur                the window loses the keyboard
  shot NAME           the window as it is → NAME.png
  film NAME 0.05      from here, a picture every 0.05 s…
  cut                 …until here → NAME.png, a sheet of them, and how much changed at each frame
  texts               the texts shown: place, size, and what is wrong with them (cut, out of the window, one over another)
  check NAME          those of them with something wrong alone, and, if there are any, the window → NAME.png
  find TEXT           whether it is shown, and where (ends the run with an error if it is not)
  time NAME           from here, each frame is timed…
  end                 …until here: the interface, the triangles, the GPU, what was allocated
  memory              what the app holds in memory, now
  keep DIR            the app's folder as it stands, copied there (for a later --data)
  idle 3              seconds with nothing done: how many frames the app asks for (none, if it is at rest)
"#;

/// Counts what is allocated, for the frames timed: how many times and how many bytes, each thread its own. One count for
/// all of them would have those that read the store wait for each other, four times as long as in the app.
struct Counting;
thread_local! { static COUNTED: Cell<(u64, u64)> = const { Cell::new((0, 0)) }; }
pub fn allocated() -> (u64, u64) { COUNTED.get() }
fn count(bytes: usize) { let _ = COUNTED.try_with(|c| c.set((c.get().0 + 1, c.get().1 + bytes as u64))); }
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count(l.size());
        // SAFETY: the system's allocator, with what it was asked.
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        count(n);
        // SAFETY: as above.
        unsafe { System.realloc(p, l, n) }
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

/// The folder of the app run as WebAssembly, in the other's.
const TWIN: &str = "twin";

/// What the command line asked.
pub struct Options {
    pub size: egui::Vec2,
    pub scale: f32,
    pub touch: bool,
    pub fps: f32,
    pub out: std::path::PathBuf,
}

fn pair(s: &str) -> Option<egui::Vec2> {
    let (x, y) = s.split_once('x')?;
    Some(egui::vec2(x.parse().ok()?, y.parse().ok()?))
}

fn main() {
    // Without a player, an inspection's beeps are not heard: its seconds go by in no time here, several windows at once.
    // SAFETY: before any other thread starts.
    unsafe { std::env::set_var("PATH", "") }
    let mut args = std::env::args().skip(1);
    let (mut size, mut scale, mut fps, mut out, mut data, mut lang) = (egui::vec2(1440.0, 900.0), 1.0, 60.0, ".".to_string(), None, "en".to_string());
    let (mut android, mut mouse, mut intro, mut bars, mut prefs, mut script) = (false, false, false, None, vec![], String::new());
    let mut wasm = None;
    while let Some(a) = args.next() {
        let mut next = || args.next().unwrap_or_else(|| fail(&format!("{a}: a value is missing")));
        match a.as_str() {
            "--size" => size = pair(&next()).unwrap_or_else(|| fail("--size 1440x900")),
            "--scale" => scale = next().parse().unwrap_or(1.0),
            "--fps" => fps = next().parse().unwrap_or(60.0),
            "--out" => out = next(),
            "--data" => data = Some(next()),
            "--lang" => lang = next(),
            "--android" => android = true,
            "--mouse" => mouse = true,
            "--bars" => match next().split(',').map(|s| s.parse::<f32>().ok()).collect::<Option<Vec<_>>>().and_then(|v| <[f32; 4]>::try_from(v).ok()) {
                Some(v) => bars = Some(v),
                None => fail("--bars 0,24,0,48"),
            },
            "--intro" => intro = true,
            "--wasm" => wasm = Some(next()),
            "--pref" => prefs.push(next()),
            "--env" => {
                let v = next();
                let (k, v) = v.split_once('=').unwrap_or((&v, "1"));
                // SAFETY: before any other thread starts.
                unsafe { std::env::set_var(k, v) }
            }
            "-h" | "--help" => return print!("{HELP}"),
            s => script += &format!("{s}\n"),
        }
    }
    if script.trim().is_empty() && std::io::IsTerminal::is_terminal(&std::io::stdin()) { return print!("{HELP}") }
    let touch = (android || size.x < 720.0) && !mouse;
    if touch { qbix_ui::system::as_android() }
    if let Some(bars) = bars { qbix_ui::system::set_bars(bars.map(|b| (b * scale) as u32)) }
    // A folder of its own: the app writes in it, never in the one it was given.
    let folder = std::env::temp_dir().join(format!("qbix-bench-{}", std::process::id()));
    if std::env::var_os("QBIX_BENCH_FOLDER").is_none_or(|f| f != folder) {
        prepare(&folder, data, &lang, prefs);
        if wasm.is_some() {
            let _ = std::fs::create_dir_all(folder.join(TWIN));
            for f in ["qbix.json", "letters"] { let _ = std::fs::copy(folder.join(f), folder.join(TWIN).join(f)); }
        }
        // SAFETY: before any other thread starts.
        unsafe {
            std::env::set_var("QBIX_BENCH_FOLDER", &folder);
            std::env::set_var("QBIX_DATA_DIR", &folder);
            if !intro { std::env::set_var("QBIX_INTRO", "9") }
        }
        // Begun again, for the app alone: the store read whole just now would be counted in its memory.
        #[cfg(unix)]
        if let Ok(own) = std::env::current_exe() { fail(&std::os::unix::process::CommandExt::exec(std::process::Command::new(own).args(std::env::args_os().skip(1))).to_string()) }
    }
    if script.trim().is_empty() { let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut script); }
    let _ = std::fs::create_dir_all(&out);
    qbix_core::clock::hold();
    let twin = wasm.map(|w| twin::Twin::new(&w, &folder.join(TWIN)));
    let result = stage::Stage::new(Options { size, scale, touch, fps, out: out.into() }, twin).play(&script);
    let _ = std::fs::remove_dir_all(&folder);
    if let Err(e) = result { fail(&e) }
}

/// The app's folder, a copy of `data` in the language and with the settings asked for.
fn prepare(folder: &std::path::Path, data: Option<String>, lang: &str, prefs: Vec<String>) {
    std::fs::create_dir_all(folder).expect("a folder for the app");
    // The letters it remembers, where it has run before.
    if let Some(d) = &data { let _ = std::fs::copy(std::path::Path::new(d).join("letters"), folder.join("letters")); }
    let kept = data.map(|d| std::fs::read(std::path::Path::new(&d).join("qbix.json")).unwrap_or_else(|e| fail(&format!("{d}/qbix.json: {e}"))));
    let mut store: serde_json::Value = kept.map_or_else(|| serde_json::json!({}), |b| serde_json::from_slice(&b).expect("a store"));
    // Never the real server, whatever the copy says: a store given with an account would send it what is tried here.
    let server = store["settings"]["server"].as_str().unwrap_or("").to_string();
    if !server.starts_with("http://127.0.0.1") && !server.starts_with("http://localhost") {
        store["settings"]["server"] = "http://127.0.0.1:9".into();
        store["token"] = serde_json::Value::Null;
        store["user"] = serde_json::Value::Null;
        store["outbox"] = serde_json::json!([]);
    }
    store["settings"]["language"] = lang.into();
    for p in prefs {
        let (k, v) = p.split_once('=').unwrap_or((&p, ""));
        store["settings"]["prefs"][k] = v.into();
    }
    // As the app writes it, its fields in their order: that is how it is read fast.
    let store: qbix_core::store::Store = serde_json::from_value(store).expect("a store");
    std::fs::write(folder.join("qbix.json"), serde_json::to_vec(&store).expect("a store")).expect("the app's file");
}

fn fail(why: &str) -> ! {
    eprintln!("qbix-bench: {why}");
    std::process::exit(1)
}
