// Opened from Windows' explorer, no console comes with the window.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    // The iPhone's app keeps its files in its own container, where only its Library is written to.
    #[cfg(target_os = "ios")]
    if let Some(home) = std::env::var_os("HOME") {
        // SAFETY: set at the very start, before any other thread exists.
        unsafe { std::env::set_var("QBIX_DATA_DIR", std::path::Path::new(&home).join("Library/Application Support/qbix")) };
    }
    #[cfg(any(target_os = "linux", windows))]
    if !qbixhost::updates::start() { return }
    // Two of them on the same data would each undo what the other keeps.
    let Some(alone) = qbix_ui::alone() else { return eprintln!("Qbix is already open.") };
    #[cfg(any(target_os = "linux", windows))]
    if !qbixhost::updates::lasts() { return }
    #[cfg(target_os = "linux")]
    let ours = qbixhost::card::quick();
    #[cfg(windows)]
    let ours = &[];
    qbixhost::run(winit::event_loop::EventLoop::with_user_event().build().expect("an event loop"), || {});
    drop(alone);
    #[cfg(any(target_os = "linux", windows))]
    {
        qbixhost::updates::closed();
        qbixhost::updates::follow(ours);
    }
}
