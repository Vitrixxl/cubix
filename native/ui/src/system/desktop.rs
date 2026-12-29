//! The device under a desktop's system.

/// A file picked in the system's file explorer, read whole: its name and its bytes; None when none was picked.
/// Blocks until the explorer is closed.
pub fn pick_file() -> Option<(String, Vec<u8>)> {
    let path = rfd::FileDialog::new().pick_file()?;
    Some((path.file_name()?.to_string_lossy().into_owned(), std::fs::read(&path).ok()?))
}

/// Keeps a picture where the person says; none when they changed their mind, else whether it could be. Blocks until then.
pub fn keep_picture(name: &str, png: &[u8]) -> Option<bool> {
    // QBIX_KEEP=file.png answers for the dialog, for the captures.
    let path = std::env::var_os("QBIX_KEEP").map(std::path::PathBuf::from).or_else(|| rfd::FileDialog::new().set_file_name(name).add_filter("PNG", &["png"]).save_file())?;
    Some(std::fs::write(path, png).inspect_err(|e| eprintln!("keep_picture: {e}")).is_ok())
}

/// Opens a page of the app's own over it: in a window without tabs nor an address, where the person's browser can. It is
/// that browser all the same, with what they are signed in to: Google signs nobody in from a web view.
pub fn open_page(url: &str) -> bool { app_window(url) || open_url(url) }

/// The page closes its own window.
pub fn close_page() {}

// ponytail: Linux alone; Windows and macOS open the browser.
#[cfg(not(target_os = "linux"))]
fn app_window(_url: &str) -> bool { false }

/// Asks the person's browser for a window of its own on `url`; false when it is none that has any (Firefox's family).
#[cfg(target_os = "linux")]
fn app_window(url: &str) -> bool {
    use std::os::unix::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    let said = |command: &str, args: &[&str]| Command::new(command).args(args).stderr(Stdio::null()).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| s.ends_with(".desktop"));
    let Some(entry) = said("xdg-settings", &["get", "default-web-browser"]).or_else(|| said("xdg-mime", &["query", "default", "x-scheme-handler/https"])) else { return false };
    let own = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    let shared = std::env::var("XDG_DATA_DIRS").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let Some(text) = own.into_iter().chain(shared.split(':').map(PathBuf::from)).find_map(|d| std::fs::read_to_string(d.join("applications").join(&entry)).ok()) else { return false };
    let Some(command) = window_command(&text, url) else { return false };
    // Its own from then on: it stays when the app is closed.
    let Ok(mut child) = Command::new(&command[0]).args(&command[1..]).process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return false };
    std::thread::spawn(move || child.wait());
    true
}

/// What starts a browser on a window of its own, from its desktop entry; none when it is not of Chromium's family, the one
/// that has them.
#[cfg(any(test, target_os = "linux"))]
fn window_command(entry: &str, url: &str) -> Option<Vec<String>> {
    let exec = entry.lines().skip_while(|l| l.trim() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('[')).find_map(|l| l.strip_prefix("Exec")?.trim_start().strip_prefix('='))?;
    let name = exec.to_lowercase();
    if !["chrom", "brave", "edge", "vivaldi", "opera", "helium", "thorium"].iter().any(|b| name.contains(b)) { return None }
    // Its words, between quotes where they hold a space.
    let (mut words, mut word, mut quoted, mut any) = (vec![], String::new(), false, false);
    let mut chars = exec.trim().chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => (quoted, any) = (!quoted, true),
            '\\' if quoted => word.extend(chars.next()),
            ' ' if !quoted => if any || !word.is_empty() { words.push(std::mem::take(&mut word)); any = false },
            c => word.push(c),
        }
    }
    if any || !word.is_empty() { words.push(word) }
    // What stands for an address (%U), and Flatpak's marks around it.
    words.retain(|w| !(w.len() == 2 && w.starts_with('%')) && !w.starts_with("@@"));
    if words.is_empty() { return None }
    words.extend([format!("--app={url}"), "--window-size=480,780".into()]);
    Some(words)
}

/// Opens an address in the person's browser (the system's; UIKit's on the iPhone).
pub fn open_url(url: &str) -> bool {
    use std::process::{Command, Stdio};
    // A launcher may quote its command (Exec="/opt/brave/brave" %U): webbrowser and xdg-open then look for a file whose
    // name has the quotes, and find no browser. GLib's opener reads it as the standard says.
    webbrowser::open(url).is_ok() || cfg!(target_os = "linux") && Command::new("gio").args(["open", url]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// A short beep (the inspection's alerts at 8 and 12 seconds).
#[cfg(windows)]
pub fn beep() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        safe fn Beep(hertz: u32, ms: u32) -> i32;
    }
    // It returns once the beep is over.
    std::thread::spawn(|| Beep(880, 150));
}

/// A short beep (the inspection's alerts at 8 and 12 seconds).
// ponytail: played by the system's own player (PipeWire, PulseAudio or ALSA), no audio library; one if a desktop without any turns up.
#[cfg(not(windows))]
pub fn beep() {
    std::thread::spawn(|| {
        let path = std::env::temp_dir().join("qbix-beep.wav");
        if !path.exists() {
            // 0.15 s of 880 Hz, mono, 16 bits at 22.05 kHz, faded at both ends.
            let (rate, n) = (22_050u32, 3_300u32);
            let mut wav: Vec<u8> = Vec::with_capacity(44 + n as usize * 2);
            wav.extend(b"RIFF");
            wav.extend((36 + n * 2).to_le_bytes());
            wav.extend(b"WAVEfmt ");
            wav.extend(16u32.to_le_bytes());
            wav.extend(1u16.to_le_bytes());
            wav.extend(1u16.to_le_bytes());
            wav.extend(rate.to_le_bytes());
            wav.extend((rate * 2).to_le_bytes());
            wav.extend(2u16.to_le_bytes());
            wav.extend(16u16.to_le_bytes());
            wav.extend(b"data");
            wav.extend((n * 2).to_le_bytes());
            for i in 0..n {
                let edge = (i.min(n - i) as f32 / 300.0).min(1.0);
                let v = (i as f32 * 880.0 * std::f32::consts::TAU / rate as f32).sin() * edge * 0.4;
                wav.extend(((v * i16::MAX as f32) as i16).to_le_bytes());
            }
            if std::fs::write(&path, wav).is_err() { return }
        }
        for player in ["pw-play", "paplay", "aplay"] {
            if std::process::Command::new(player).arg(&path).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()) { return }
        }
    });
}

/// The app is built where it runs: nothing of another build is here.
pub fn apk_here(_build: u64) -> Option<u8> { None }

/// Offers the page that downloads it.
pub fn apk_begin(server: &str, _build: u64) -> bool { open_url(server) }

pub fn apk_finish(_build: u64) -> bool { true }

pub fn icons(_top: bool, _foot: bool) {}

#[cfg(test)]
mod tests {
    use super::window_command;

    #[test]
    fn a_browser_of_chromium_s_family_gives_a_window() {
        let of = |exec: &str| window_command(&format!("[Desktop Entry]\nName=Browser\nExec={exec}\n[Desktop Action new-window]\nExec=other\n"), "https://a.b/connect?code=1&lang=fr");
        let tail = ["--app=https://a.b/connect?code=1&lang=fr", "--window-size=480,780"];
        assert_eq!(of("/usr/bin/google-chrome-stable %U").unwrap(), [&["/usr/bin/google-chrome-stable"][..], &tail].concat());
        assert_eq!(of("\"/opt/my apps/brave\" --profile-directory=\"Profile 1\" %u").unwrap(), [&["/opt/my apps/brave", "--profile-directory=Profile 1"][..], &tail].concat());
        assert_eq!(of("/usr/bin/flatpak run --command=chromium --file-forwarding org.chromium.Chromium @@u %U @@").unwrap(), [&["/usr/bin/flatpak", "run", "--command=chromium", "--file-forwarding", "org.chromium.Chromium"][..], &tail].concat());
        // Those that have none open their usual tab.
        assert_eq!(of("/usr/lib/firefox/firefox %u"), None);
        assert_eq!(window_command("Exec=chromium", "https://a.b"), None);
    }
}
