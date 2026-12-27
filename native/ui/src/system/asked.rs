//! The device for an app that is run as WebAssembly: its host's (`qbix_core::host`), which answers with the functions of the
//! same names compiled into it (`super::answer`).
use qbix_core::host::ask;
use qbix_core::wire::{In, Out};

fn yes(answer: Option<Vec<u8>>) -> bool { answer.is_some_and(|a| a == [1]) }

pub fn open_url(url: &str) -> bool { yes(ask("open", &Out::new().text(url).done())) }

/// Opens a page of the app's own over it, on the app's ground.
pub fn open_page(url: &str) -> bool { yes(ask("page", &Out::new().text(url).bytes(&super::ground()).done())) }

/// Takes that page away, once it has shown that it is done.
pub fn close_page() { ask("page.close", &[]); }

/// A short beep (the inspection's alerts at 8 and 12 seconds).
pub fn beep() { ask("beep", &[]); }

pub fn icons(top: bool, foot: bool) { ask("icons", &Out::new().yes(top).yes(foot).done()); }

/// A file the person picked, read whole: its name and its bytes. Blocks until they have.
pub fn pick_file() -> Option<(String, Vec<u8>)> {
    let answer = ask("pick", &[])?;
    let mut r = In(&answer);
    Some((r.text()?.into(), r.bytes()?.into()))
}

/// Keeps a picture where the person says; none when they changed their mind, else whether it could be.
pub fn keep_picture(name: &str, png: &[u8]) -> Option<bool> { In(&ask("keep", &Out::new().text(name).bytes(png).done())?).yes() }

pub fn apk_here(build: u64) -> Option<u8> { In(&ask("update.here", &Out::new().u64(build).done())?).u8() }

pub fn apk_begin(server: &str, build: u64) -> bool { yes(ask("update.begin", &Out::new().text(server).u64(build).done())) }

pub fn begin_run(server: &str, build: u64) -> bool { yes(ask("update.come", &Out::new().text(server).u64(build).done())) }

pub fn apk_finish(build: u64) -> bool { yes(ask("update.finish", &Out::new().u64(build).done())) }

/// Whether a build can come while the app is used, without a word of the system's.
pub fn quiet() -> bool { yes(ask("update.quiet", &[])) }
