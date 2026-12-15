//! The app's look: a neutral, flat ground (anthracite by night, off-white by day), hairlines instead of boxes, one
//! accent for the main action and what is current, green and red for won and lost. Hanken Grotesk everywhere.
use crate::surface::Material;

/// A colour in sRGB, not premultiplied, as iced had it: what the pages compute with (`mix`, `fade`).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
    pub const WHITE: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    pub const BLACK: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
    pub const fn from_rgb8(r: u8, g: u8, b: u8) -> Color { Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 } }
    pub const fn from_rgb(r: f32, g: f32, b: f32) -> Color { Color { r, g, b, a: 1.0 } }
    pub const fn from_rgba(r: f32, g: f32, b: f32, a: f32) -> Color { Color { r, g, b, a } }
    pub fn scale_alpha(self, f: f32) -> Color { Color { a: self.a * f, ..self } }
}

impl From<Color> for egui::Color32 {
    fn from(c: Color) -> Self {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        egui::Color32::from_rgba_unmultiplied(q(c.r), q(c.g), q(c.b), q(c.a))
    }
}

const fn hex(rgb: u32) -> Color { Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8) }

/// The accents offered: id (kept in the settings), name, the accent, the ink that reads on it.
pub const ACCENTS: [(&str, &str, u32, u32); 7] = [
    ("blue", "Blue", 0x5b8cff, 0x06102b),
    ("violet", "Violet", 0x9d7bff, 0x120a2e),
    ("pink", "Pink", 0xff74b4, 0x2c0a1b),
    ("red", "Red", 0xff6b63, 0x2b0a08),
    ("orange", "Orange", 0xff9a3d, 0x2a1402),
    ("yellow", "Yellow", 0xffd24a, 0x261c02),
    ("green", "Green", 0x35d08a, 0x04220f),
];

/// The modes offered: id, name.
pub const MODES: [(&str, &str); 3] = [("system", "System"), ("light", "Light"), ("dark", "Dark")];

#[derive(Clone, Copy, Debug)]
struct Palette {
    /// The window's ground, which the pages lie on directly.
    ground: Color,
    /// The same ground, for what is drawn over a page to hide it.
    sheet: Color,
    /// A quiet block on the ground (a field, a card, a hovered row).
    sunken: Color,
    /// The thumb of a segmented control, a pressed segment.
    raised: Color,
    /// The track of a segmented control, a plain button.
    track: Color,
    soft: Color,
    /// What floats: the navigation, menus, dialogs.
    glass: Color,
    glass_edge: Color,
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
    on_acc: Color,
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

fn palette(accent: &str, dark: bool) -> Palette {
    let (_, _, acc, on_acc) = ACCENTS.iter().find(|a| a.0 == accent).copied().unwrap_or(ACCENTS[0]);
    let (acc, on_acc, w, k) = (hex(acc), hex(on_acc), Color::WHITE, Color::BLACK);
    // The neutrals: ground, three steps above it, a hairline, text and muted text.
    let (ground, s1, s2, s3, line, ink, mute, ok, bad, warn) = if dark { (hex(0x0e0f11), hex(0x151619), hex(0x1e2023), hex(0x2b2d32), hex(0x25272b), hex(0xededf0), hex(0x8c8f9a), hex(0x4cc38a), hex(0xf2766d), hex(0xe8a94a)) } else { (hex(0xfcfcfd), hex(0xf5f5f7), hex(0xececf0), w, hex(0xe3e3e8), hex(0x1a1b1f), hex(0x676a76), hex(0x12805a), hex(0xc9372c), hex(0xa86a00)) };
    // The neutrals lean a little towards the accent: the ground and what sits on it change with the theme, quietly.
    let lean = |c: Color| mix(c, acc, if dark { 0.05 } else { 0.035 });
    let (ground, s1, s2, s3, line) = (lean(ground), lean(s1), lean(s2), lean(s3), lean(line));
    Palette {
        ground,
        sheet: ground,
        sunken: s1,
        raised: s3,
        track: s2,
        soft: s1,
        glass: lean(if dark { hex(0x26282d) } else { w }),
        glass_edge: lean(if dark { hex(0x3a3c42) } else { hex(0xe3e3e8) }),
        ink,
        ink2: mix(ink, mute, 0.6),
        ink3: mute,
        ink4: mix(mute, ground, 0.45),
        line,
        line2: mix(line, ink, 0.1),
        acc,
        acc_hi: mix(acc, ink, 0.12),
        acc_lo: mix(acc, k, 0.12),
        acc_edge: mix(ground, acc, 0.6),
        acc_tint: mix(ground, acc, 0.16),
        acc_tint2: mix(ground, acc, 0.24),
        // The accent as text on the ground: itself by night, darkened by day to keep its contrast.
        acc_ink: if dark { acc } else { mix(acc, k, 0.42) },
        on_acc,
        ok,
        ok_soft: mix(ground, ok, 0.16),
        warn,
        warn_soft: mix(ground, warn, 0.16),
        bad,
        bad_soft: mix(ground, bad, 0.14),
        bad_soft2: mix(ground, bad, 0.22),
        bad_ink: bad,
        shade: if dark { k } else { hex(0x1e202d) },
        dark,
    }
}

static PALETTE: std::sync::LazyLock<std::sync::RwLock<Palette>> = std::sync::LazyLock::new(|| std::sync::RwLock::new(palette("blue", true)));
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
pub fn apply_settings(settings: &qbix_core::store::Settings) { apply(settings.pref("theme.accent").unwrap_or("blue"), settings.pref("theme.mode").unwrap_or("system")) }

/// An accent's colour in the mode in use, for its swatch.
pub fn swatch(id: &str) -> Color {
    hex(ACCENTS.iter().find(|a| a.0 == id).copied().unwrap_or(ACCENTS[0]).2)
}

/// One of seven hues, for what tells people or things apart (an avatar, a step of a solve): never for decoration.
pub fn hue(i: usize) -> Color {
    let (dark, light) = [(0x6ea0ff, 0x2f6be6), (0x4cc38a, 0x12805a), (0xe8a94a, 0xa86a00), (0xf2766d, 0xc9372c), (0xa48bf5, 0x6d4fe0), (0xec7bb3, 0xc2397f), (0x45c3c9, 0x0b8088)][i % 7];
    hex(if is_dark() { dark } else { light })
}

pub fn revision() -> u64 { REVISION.load(std::sync::atomic::Ordering::Relaxed) }
pub fn is_dark() -> bool { PALETTE.read().unwrap().dark }
/// The ground, as the backdrop draws it.
pub fn ground() -> [Color; 4] { [PALETTE.read().unwrap().ground; 4] }

macro_rules! colours {
    ($($name:ident),*) => { $(pub fn $name() -> Color { PALETTE.read().unwrap().$name })* };
}
colours!(sheet, glass, glass_edge, on_acc, sunken, raised, track, soft, ink, ink2, ink3, ink4, line, line2, acc, acc_hi, acc_lo, acc_edge, acc_tint, acc_tint2, acc_ink, ok, ok_soft, warn, warn_soft, bad, bad_soft, bad_soft2, bad_ink, shade);

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }
}

pub fn fade(c: Color, a: f32) -> Color { Color { a: c.a * a.clamp(0.0, 1.0), ..c } }

/// The face of a weight: Hanken Grotesk at 400, 500, 600 or 700.
pub fn text(w: u16) -> egui::FontFamily {
    egui::FontFamily::Name(match w {
        0..=449 => "w400",
        450..=549 => "w500",
        550..=649 => "w600",
        _ => "w700",
    }.into())
}

/// The times and the numbers that stand out: the same face, never bolder than semibold.
pub fn display(w: u16) -> egui::FontFamily { text(w.clamp(500, 600)) }

pub fn icons() -> egui::FontFamily { egui::FontFamily::Name("icons".into()) }

/// The app's faces: Hanken Grotesk at four weights, Lucide's icons.
pub fn fonts() -> egui::FontDefinitions {
    use std::sync::Arc;
    let mut defs = egui::FontDefinitions::empty();
    let faces: [(&str, &'static [u8]); 5] = [
        ("w400", include_bytes!("../assets/fonts/Hanken-400.ttf")),
        ("w500", include_bytes!("../assets/fonts/Hanken-500.ttf")),
        ("w600", include_bytes!("../assets/fonts/Hanken-600.ttf")),
        ("w700", include_bytes!("../assets/fonts/Hanken-700.ttf")),
        ("icons", include_bytes!("../assets/fonts/lucide.ttf")),
    ];
    for (name, bytes) in faces {
        defs.font_data.insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
        defs.families.insert(egui::FontFamily::Name(name.into()), vec![name.into(), "w400".into()]);
    }
    defs.families.insert(egui::FontFamily::Proportional, vec!["w400".into(), "icons".into()]);
    defs.families.insert(egui::FontFamily::Monospace, vec!["w400".into()]);
    defs
}

// Surfaces: the pages have none (they lie on the ground); only what floats over them has a pane, a hairline around it
// and a shadow under it.

/// The navigation's capsule and its round buttons.
pub fn nav_surface() -> Material { Material { fill: fade(glass(), 0.94), radius: 30.0, shadow: 0.3, blur: 24.0 } }

/// Menus and toasts.
pub fn float_surface() -> Material { Material { fill: glass(), radius: 14.0, shadow: 0.3, blur: 24.0 } }

/// A phone's drawer, risen from the bottom.
pub fn bottom_surface() -> Material { Material { fill: sunken(), radius: 20.0, shadow: 0.3, blur: 28.0 } }

/// Dialogs.
pub fn dialog_surface() -> Material { Material { fill: glass(), radius: 16.0, shadow: 0.34, blur: 36.0 } }
