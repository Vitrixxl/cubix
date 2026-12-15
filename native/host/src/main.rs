fn main() {
    quick_graphics();
    qbixhost::run(winit::event_loop::EventLoop::with_user_event().build().expect("an event loop"));
}

/// A quick start, as the iced app's: Vulkan on the integrated card, a sleeping NVIDIA card left asleep (waking it
/// takes a second, and it hangs presenting in a headless compositor). `QBIX_GPU` or any of these set keeps the system's.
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
