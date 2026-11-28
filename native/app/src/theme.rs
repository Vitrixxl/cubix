//! Design G: a warm, quiet ground; white panels; one accent (raspberry by default) for what matters; Golos Text for
//! the interface and Gabarito for the times.
use crate::surface::Material;
use iced::font::{Family, Weight};
use iced::{Color, Font};

const fn hex(rgb: u32) -> Color { Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8) }

// The colours follow the theme chosen in Settings: an accent and a mode (light, dark, or the system's). The neutrals
// carry a trace of the accent's hue: each accent turns the raspberry neutrals to its own hue, keeping their depths.
// Read through the functions below, from the palette in use.

/// The accents offered: id (kept in the settings), name, light accent, dark accent.
pub const ACCENTS: [(&str, &str, u32, u32); 7] = [
    ("raspberry", "Raspberry", 0xc0135a, 0xe0306f),
    ("periwinkle", "Periwinkle", 0x4a48c6, 0x8583f5),
    ("blue", "Blue", 0x1e5bd0, 0x4d8cf5),
    ("green", "Green", 0x16794f, 0x34b27a),
    ("cyan", "Cyan", 0x0f6c8f, 0x2fa8cf),
    ("orange", "Orange", 0xb4470f, 0xf07a32),
    ("peach", "Peach", 0x9a3d12, 0xf2936a),
];

/// The modes offered: id, name.
pub const MODES: [(&str, &str); 3] = [("system", "System"), ("light", "Light"), ("dark", "Dark")];

#[derive(Clone, Copy, Debug)]
struct Palette {
    /// The window's ground, under the panels.
    ground: Color,
    /// Panels and what floats.
    sheet: Color,
    /// A well inside a panel (the timer's pad, a diagram's frame).
    sunken: Color,
    /// The thumb of a segmented control, a secondary button.
    raised: Color,
    /// The track of a segmented control, a disabled button.
    track: Color,
    soft: Color,
    ink: Color,
    ink2: Color,
    ink3: Color,
    ink4: Color,
    line: Color,
    line2: Color,
    acc: Color,
    acc_hi: Color,
    acc_lo: Color,
    acc_edge: Color,
    acc_tint: Color,
    acc_tint2: Color,
    acc_ink: Color,
    ok: Color,
    ok_soft: Color,
    warn: Color,
    warn_soft: Color,
    bad: Color,
    bad_soft: Color,
    bad_soft2: Color,
    bad_ink: Color,
    shade: Color,
    dark: bool,
}

fn hsl(c: Color) -> (f32, f32, f32) {
    let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    let l = (max + min) / 2.0;
    if max - min < 1e-6 { return (0.0, 0.0, l) }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == c.r { (c.g - c.b) / d + if c.g < c.b { 6.0 } else { 0.0 } } else if max == c.g { (c.b - c.r) / d + 2.0 } else { (c.r - c.g) / d + 4.0 };
    (h / 6.0, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> Color {
    let f = |n: f32| {
        let k = (n + h * 12.0) % 12.0;
        let a = s * l.min(1.0 - l);
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    Color::from_rgb(f(0.0), f(8.0), f(4.0))
}

/// A raspberry neutral turned to another hue, its saturation and lightness kept.
fn turned(c: Color, by: f32) -> Color {
    let (h, s, l) = hsl(c);
    from_hsl((h + by).rem_euclid(1.0), s, l)
}

fn palette(accent: &str, dark: bool) -> Palette {
    let (_, _, light_acc, dark_acc) = ACCENTS.iter().find(|a| a.0 == accent).copied().unwrap_or(ACCENTS[0]);
    let by = hsl(hex(light_acc)).0 - hsl(hex(ACCENTS[0].2)).0;
    let t = |rgb: u32| turned(hex(rgb), by);
    let (w, k) = (Color::WHITE, Color::BLACK);
    if dark {
        let (acc, sheet) = (hex(dark_acc), t(0x1c181c));
        Palette {
            ground: t(0x121013),
            sheet,
            sunken: t(0x171417),
            raised: t(0x2f292e),
            track: t(0x141114),
            soft: t(0x262126),
            ink: t(0xf4eef2),
            ink2: t(0xb9adb5),
            ink3: t(0x8a7f87),
            ink4: t(0x5e555c),
            line: t(0x2c262b),
            line2: t(0x3a3339),
            acc,
            acc_hi: mix(acc, w, 0.1),
            acc_lo: mix(acc, k, 0.13),
            acc_edge: mix(acc, w, 0.2),
            acc_tint: mix(sheet, acc, 0.15),
            acc_tint2: mix(sheet, acc, 0.22),
            acc_ink: mix(acc, w, 0.45),
            ok: hex(0x3cc27a),
            ok_soft: hex(0x163427),
            warn: hex(0xe3a944),
            warn_soft: hex(0x3a2c12),
            bad: hex(0xe5533f),
            bad_soft: hex(0x3a1a16),
            bad_soft2: hex(0x4a201b),
            bad_ink: hex(0xff9283),
            shade: k,
            dark,
        }
    } else {
        let (acc, sheet) = (hex(light_acc), w);
        Palette {
            ground: t(0xf1edef),
            sheet,
            sunken: t(0xf7f4f6),
            raised: w,
            track: t(0xeee8ec),
            soft: t(0xf3eef1),
            ink: t(0x1a1519),
            ink2: t(0x5c5259),
            ink3: t(0x8e838b),
            ink4: t(0xb9afb6),
            line: t(0xe6dfe3),
            line2: t(0xd6ccd2),
            acc,
            acc_hi: mix(acc, w, 0.07),
            acc_lo: mix(acc, k, 0.16),
            acc_edge: mix(acc, k, 0.19),
            acc_tint: mix(sheet, acc, 0.12),
            acc_tint2: mix(sheet, acc, 0.2),
            acc_ink: mix(acc, k, 0.14),
            ok: hex(0x1a8a4f),
            ok_soft: hex(0xdcf2e6),
            warn: hex(0x8f5c08),
            warn_soft: hex(0xfbefd0),
            bad: hex(0xbf2a1c),
            bad_soft: hex(0xfbe8e5),
            bad_soft2: hex(0xf6d3cd),
            bad_ink: hex(0xa52416),
            shade: t(0x3c142d),
            dark,
        }
    }
}

static PALETTE: std::sync::LazyLock<std::sync::RwLock<Palette>> = std::sync::LazyLock::new(|| std::sync::RwLock::new(palette("raspberry", false)));
/// Bumped at each change of palette, for what keeps drawings in its colours (the backdrop, the diagrams' caches).
static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Whether the system is in dark mode, as it last said.
static SYSTEM_DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Takes the theme of the settings (`accent`, `mode`: system, light or dark) as the palette in use.
pub fn apply(accent: &str, mode: &str) {
    let dark = match mode {
        "dark" => true,
        "light" => false,
        _ => SYSTEM_DARK.load(std::sync::atomic::Ordering::Relaxed),
    };
    let next = palette(accent, dark);
    let mut current = PALETTE.write().unwrap();
    if current.acc != next.acc || current.dark != next.dark {
        *current = next;
        REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// What the system said of its mode; `apply` follows it when the settings leave the mode to it.
pub fn set_system_dark(dark: bool) { SYSTEM_DARK.store(dark, std::sync::atomic::Ordering::Relaxed) }

/// The theme the settings keep (`theme.accent`, `theme.mode`) as the palette in use.
pub fn apply_settings(settings: &qbix_core::store::Settings) { apply(settings.pref("theme.accent").unwrap_or("raspberry"), settings.pref("theme.mode").unwrap_or("system")) }

/// An accent's colour in the mode in use, for its swatch.
pub fn swatch(id: &str) -> Color {
    let (_, _, light, dark) = ACCENTS.iter().find(|a| a.0 == id).copied().unwrap_or(ACCENTS[0]);
    hex(if is_dark() { dark } else { light })
}

pub fn revision() -> u64 { REVISION.load(std::sync::atomic::Ordering::Relaxed) }
pub fn is_dark() -> bool { PALETTE.read().unwrap().dark }
/// The ground, as the backdrop draws it.
pub fn ground() -> [Color; 4] { [PALETTE.read().unwrap().ground; 4] }
/// Text and icons on the accent.
pub fn on_acc() -> Color { Color::WHITE }

macro_rules! colours {
    ($($name:ident),*) => { $(pub fn $name() -> Color { PALETTE.read().unwrap().$name })* };
}
colours!(sheet, sunken, raised, track, soft, ink, ink2, ink3, ink4, line, line2, acc, acc_hi, acc_lo, acc_edge, acc_tint, acc_tint2, acc_ink, ok, ok_soft, warn, warn_soft, bad, bad_soft, bad_soft2, bad_ink, shade);

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }
}

pub fn fade(c: Color, a: f32) -> Color { Color { a: c.a * a.clamp(0.0, 1.0), ..c } }

fn weight(w: u16) -> Weight {
    match w {
        0..=449 => Weight::Normal,
        450..=549 => Weight::Medium,
        550..=649 => Weight::Semibold,
        _ => Weight::Bold,
    }
}

/// Golos Text, for the interface (its figures made tabular).
pub fn text(w: u16) -> Font { Font { family: Family::Name("Golos Text"), weight: weight(w), ..Font::DEFAULT } }

/// Gabarito, for the times and the numbers that stand out.
pub fn display(w: u16) -> Font { Font { family: Family::Name("Gabarito"), weight: weight(w.max(500)), ..Font::DEFAULT } }

pub const ICONS: Font = Font::with_name("lucide");

pub const FONTS: [&[u8]; 8] = [
    include_bytes!("../assets/fonts/Golos-400.ttf"),
    include_bytes!("../assets/fonts/Golos-500.ttf"),
    include_bytes!("../assets/fonts/Golos-600.ttf"),
    include_bytes!("../assets/fonts/Golos-700.ttf"),
    include_bytes!("../assets/fonts/Gabarito-500.ttf"),
    include_bytes!("../assets/fonts/Gabarito-600.ttf"),
    include_bytes!("../assets/fonts/Gabarito-700.ttf"),
    include_bytes!("../assets/fonts/lucide.ttf"),
];

// Surfaces over the ground: the pages lie on white panels with rounded corners; what floats over them (menus, toasts,
// dialogs) has a longer shadow.

/// The phone's tab bar, along the bottom of the screen.
pub fn bar_surface() -> Material { Material { fill: sheet(), radius: 0.0, shadow: 0.0, blur: 0.0 } }

/// A page's panel, and the drawer beside it.
pub fn panel_surface() -> Material { Material { fill: sheet(), radius: 20.0, shadow: 0.10, blur: 3.0 } }

/// Menus and toasts.
pub fn float_surface() -> Material { Material { fill: sheet(), radius: 16.0, shadow: 0.16, blur: 24.0 } }

/// A phone's drawer, risen from the bottom.
pub fn bottom_surface() -> Material { Material { fill: sheet(), radius: 24.0, shadow: 0.16, blur: 28.0 } }

/// Dialogs.
pub fn dialog_surface() -> Material { Material { fill: sheet(), radius: 20.0, shadow: 0.2, blur: 36.0 } }
