//! Which way the graphics card is spoken to, on Windows: its own first, DirectX 12, then what is left.

/// No card draws the window that way: the program starts again on Vulkan, then OpenGL. It comes back only when that was
/// tried already, or chosen (`QBIX_GPU`, `WGPU_BACKEND`).
pub fn start_again() {
    if ["QBIX_GPU", "WGPU_BACKEND"].iter().any(|k| std::env::var_os(k).is_some()) { return }
    let Ok(me) = std::env::current_exe() else { return };
    if std::process::Command::new(me).args(std::env::args_os().skip(1)).env("QBIX_GPU", "system").env("WGPU_BACKEND", "vulkan,gl").spawn().is_ok() { std::process::exit(0) }
}
