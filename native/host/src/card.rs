//! Which graphics card draws the window, on Linux.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// What a quick start sets for wgpu and Vulkan's loader, and what they are called.
const QUICK: [(&str, &str); 3] = [("WGPU_BACKEND", "vulkan"), ("WGPU_POWER_PREF", "low"), ("VK_LOADER_DRIVERS_DISABLE", "*nvidia*")];
const NAMES: [&str; 3] = [QUICK[0].0, QUICK[1].0, QUICK[2].0];
/// NVIDIA, as the bus says it.
const NVIDIA: &str = "0x10de";

/// Whether this program started the quick way.
static QUICKLY: AtomicBool = AtomicBool::new(false);

/// A quick start: Vulkan on the integrated card, a sleeping NVIDIA card left asleep (waking it takes a second, and it hangs
/// presenting in a headless compositor). Where NVIDIA's is the only one, it draws. `QBIX_GPU` or any of what is set here, set
/// already, keeps the system's own choice. Returns the variables that were set, which are this program's alone.
pub fn quick() -> &'static [&'static str] {
    if ["QBIX_GPU", "VK_DRIVER_FILES", "VK_ICD_FILENAMES"].iter().chain(&NAMES).any(|k| std::env::var_os(k).is_some()) || !another(Path::new("/sys/class/drm")) { return &[] }
    // SAFETY: called at the very start, before any other thread exists.
    for (name, value) in QUICK { unsafe { std::env::set_var(name, value) } }
    QUICKLY.store(true, Relaxed);
    &NAMES
}

/// Whether one of the system's cards is not NVIDIA's.
fn another(cards: &Path) -> bool { std::fs::read_dir(cards).into_iter().flatten().flatten().filter_map(|c| std::fs::read_to_string(c.path().join("device/vendor")).ok()).any(|v| v.trim() != NVIDIA) }

/// No card draws the window: started the quick way (the integrated card may have no Vulkan driver), the program starts again
/// on what the system has, OpenGL too. It comes back only when there is nothing else to try.
pub fn start_again() {
    if !QUICKLY.swap(false, Relaxed) { return }
    eprintln!("no card draws this way: Qbix starts again with the system's own choice");
    let Ok(me) = std::env::current_exe() else { return };
    let mut next = std::process::Command::new(me);
    next.args(std::env::args_os().skip(1)).env("QBIX_GPU", "system");
    for name in NAMES { next.env_remove(name); }
    eprintln!("it could not: {}", std::os::unix::process::CommandExt::exec(&mut next));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_s_card_draws_where_it_is_the_only_one() {
        let dir = std::env::temp_dir().join(format!("qbix-cards-{}", std::process::id()));
        let card = |name: &str, vendor: &str| { let d = dir.join(name).join("device"); std::fs::create_dir_all(&d).unwrap(); std::fs::write(d.join("vendor"), vendor).unwrap(); };
        assert!(!another(&dir), "none is known: the system chooses");
        card("card0", "0x10de\n");
        std::fs::create_dir_all(dir.join("card0-HDMI-A-1")).unwrap();
        assert!(!another(&dir));
        card("card1", "0x8086\n");
        assert!(another(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
