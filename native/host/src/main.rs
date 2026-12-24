fn main() {
    // The iPhone's app keeps its files in its own container, where only its Library is written to.
    #[cfg(target_os = "ios")]
    if let Some(home) = std::env::var_os("HOME") {
        // SAFETY: set at the very start, before any other thread exists.
        unsafe { std::env::set_var("QBIX_DATA_DIR", std::path::Path::new(&home).join("Library/Application Support/qbix")) };
    }
    // Two of them on the same data would each undo what the other keeps.
    let Some(_alone) = qbix_ui::alone() else { return eprintln!("Qbix is already open.") };
    #[cfg(target_os = "linux")]
    quick_graphics();
    qbixhost::run(winit::event_loop::EventLoop::with_user_event().build().expect("an event loop"), || {});
}

/// A quick start: Vulkan on the integrated card, a sleeping NVIDIA card left asleep (waking it
/// takes a second, and it hangs presenting in a headless compositor). `QBIX_GPU` or any of these set keeps the system's.
#[cfg(target_os = "linux")]
fn quick_graphics() {
    if std::env::var_os("QBIX_GPU").is_none() && ["WGPU_BACKEND", "WGPU_POWER_PREF", "VK_LOADER_DRIVERS_DISABLE", "VK_DRIVER_FILES", "VK_ICD_FILENAMES"].iter().all(|k| std::env::var_os(k).is_none()) {
        // SAFETY: set at the very start, before any other thread exists.
        unsafe {
            std::env::set_var("WGPU_BACKEND", "vulkan");
            std::env::set_var("WGPU_POWER_PREF", "low");
            std::env::set_var("VK_LOADER_DRIVERS_DISABLE", "*nvidia*");
        }
    }
}
