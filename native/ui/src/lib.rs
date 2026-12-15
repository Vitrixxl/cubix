//! The app, built to WebAssembly and run by the host (native/host), which can replace it over the air.
//!
//! What crosses between them: the host writes the frame's input (JSON: egui's input, how long the last frame
//! took here) into `qbix_input(len)`'s buffer, calls `qbix_frame()`, and reads what to draw at `qbix_output()`
//! (`ui::write`'s format). Every frame of the interface runs here; the host only draws.
pub mod host;
mod timer;
pub mod wire;

use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, RawInput};
use serde::Deserialize;
use std::cell::RefCell;
use std::sync::Arc;

#[derive(Deserialize)]
struct Input {
    raw: RawInput,
    /// How long the last frame took in this module, in microseconds, when the host measures it (0 otherwise).
    #[serde(default)]
    took: u64,
}

struct App {
    ctx: Context,
    timer: timer::Timer,
}

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Where the host writes the next frame's input, `len` bytes long.
#[unsafe(no_mangle)]
pub extern "C" fn qbix_input(len: u32) -> *mut u8 { INPUT.with_borrow_mut(|b| { b.resize(len as usize, 0); b.as_mut_ptr() }) }

/// Runs a frame on the input written; returns the length of the output, or 0 if the input could not be read.
#[unsafe(no_mangle)]
pub extern "C" fn qbix_frame() -> u32 {
    let Some(input) = INPUT.with_borrow(|b| serde_json::from_slice::<Input>(b).ok()) else { return 0 };
    let out = APP.with_borrow_mut(|app| {
        let app = app.get_or_insert_with(App::new);
        let took = input.took;
        let full = app.ctx.run_ui(input.raw, |ui| app.timer.ui(ui, took));
        let primitives = app.ctx.tessellate(full.shapes.clone(), full.pixels_per_point);
        wire::write(&full, &primitives)
    });
    let len = out.len() as u32;
    OUTPUT.set(out);
    len
}

/// Where the last frame's output is.
#[unsafe(no_mangle)]
pub extern "C" fn qbix_output() -> *const u8 { OUTPUT.with_borrow(|b| b.as_ptr()) }

pub const GROUND: Color32 = Color32::from_rgb(0x10, 0x11, 0x15);
pub const INK: Color32 = Color32::from_rgb(0xed, 0xed, 0xf0);
pub const MUTE: Color32 = Color32::from_rgb(0x8c, 0x8f, 0x9a);
pub const LINE: Color32 = Color32::from_rgb(0x27, 0x29, 0x30);
pub const ACCENT: Color32 = Color32::from_rgb(0x5b, 0x8c, 0xff);
pub const OK: Color32 = Color32::from_rgb(0x4c, 0xc3, 0x8a);

/// Hanken Grotesk: its regular for text, its semibold as `FontFamily::Name("strong")`.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("hanken".into(), Arc::new(FontData::from_static(include_bytes!("../../app/assets/fonts/Hanken-400.ttf"))));
    fonts.font_data.insert("hanken600".into(), Arc::new(FontData::from_static(include_bytes!("../../app/assets/fonts/Hanken-600.ttf"))));
    fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "hanken".into());
    fonts.families.insert(FontFamily::Name("strong".into()), vec!["hanken600".into(), "hanken".into()]);
    fonts
}

impl App {
    fn new() -> App {
        let ctx = Context::default();
        ctx.set_fonts(fonts());
        ctx.set_visuals(egui::Visuals { panel_fill: GROUND, window_fill: GROUND, override_text_color: Some(INK), ..egui::Visuals::dark() });
        App { ctx, timer: timer::Timer::new() }
    }
}
