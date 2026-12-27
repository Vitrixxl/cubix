//! The app as WebAssembly, as its host (native/vm) calls it: opened once, then a frame at a time. All of it happens on the
//! host's own thread; the app's threads are the host's too (wasi-threads).
#![cfg(target_family = "wasm")]
use qbix_ui::engine::{Engine, Made};
use qbix_ui::frame;
use std::cell::RefCell;

struct Guest {
    engine: Engine,
    /// What the host writes, and what it reads: where it is, how long it is.
    heard: Vec<u8>,
    said: Vec<u8>,
    place: [u32; 2],
    /// The last frame: the host copies from it.
    last: Option<Made>,
    /// Who waits for a picture of the window, the first of them being this number.
    waiting: Vec<Option<egui::ScreenshotCallback>>,
    /// The picture being written.
    picture: Vec<egui::Color32>,
}

thread_local! { static GUEST: RefCell<Option<Guest>> = const { RefCell::new(None) }; }

fn with<T>(f: impl FnOnce(&mut Guest) -> T) -> T { GUEST.with_borrow_mut(|g| f(g.as_mut().expect("the app is open"))) }

/// The host this app is made for (`frame::VERSION`).
#[unsafe(no_mangle)]
pub extern "C" fn qbix_version() -> u32 { frame::VERSION }

/// Opens the app.
#[unsafe(no_mangle)]
pub extern "C" fn qbix_open() {
    let engine = Engine::new(qbix_core::host::frame_in);
    GUEST.set(Some(Guest { engine, heard: vec![], said: vec![], place: [0; 2], last: None, waiting: vec![], picture: vec![] }));
}

/// Where to write `len` bytes of what the window heard.
#[unsafe(no_mangle)]
pub extern "C" fn qbix_room(len: usize) -> *mut u8 {
    with(|g| {
        g.heard.resize(len, 0);
        g.heard.as_mut_ptr()
    })
}

/// Makes a frame of it. What is returned says where what to draw is, and how long; null when what was heard is not read.
#[unsafe(no_mangle)]
pub extern "C" fn qbix_frame() -> *const u32 {
    with(|g| {
        if let Some(mut last) = g.last.take() { last.textures.clear() }
        let Some(given) = frame::received(&g.heard) else { return std::ptr::null() };
        let made = g.engine.frame(given);
        g.said = frame::made(&made, g.waiting.len() as u32);
        g.waiting.extend(made.pictures.iter().cloned().map(Some));
        g.last = Some(made);
        g.place = [g.said.as_ptr() as u32, g.said.len() as u32];
        g.place.as_ptr()
    })
}

/// The screen no longer shows the last frame.
#[unsafe(no_mangle)]
pub extern "C" fn qbix_lost() { with(|g| g.engine.lost()) }

/// The app leaves the screen: what it holds is written now.
#[unsafe(no_mangle)]
pub extern "C" fn qbix_rest() { with(|g| g.engine.app.rest()) }

/// Closes the app: the device has everything once this returns.
#[unsafe(no_mangle)]
pub extern "C" fn qbix_close() {
    if let Some(mut g) = GUEST.take() && let Some(mut last) = g.last.take() { last.textures.clear() }
}

/// Where to write a picture of the window, that many pixels.
#[unsafe(no_mangle)]
pub extern "C" fn qbix_picture_room(pixels: usize) -> *mut egui::Color32 {
    with(|g| {
        g.picture.resize(pixels, egui::Color32::TRANSPARENT);
        g.picture.as_mut_ptr()
    })
}

/// It is written: whoever asked for it under that number has it.
#[unsafe(no_mangle)]
pub extern "C" fn qbix_picture(asked: usize, width: usize, height: usize) {
    with(|g| {
        let pixels = std::mem::take(&mut g.picture);
        let waiting = g.waiting.get_mut(asked).and_then(Option::take);
        if let Some(w) = waiting && pixels.len() == width * height { w.complete(std::sync::Arc::new(egui::ColorImage::new([width, height], pixels))) }
    })
}
