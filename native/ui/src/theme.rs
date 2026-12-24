//! The app's look: two flat colours, a deep ground and one that stands on it (`block.rs`), everything else mixed from
//! them: no box, no outline, green and red for won and lost alone. The colour is what is yours on the page: your time,
//! your place, your next step. What lies on it is drawn in the same two the other way round (`on_block_if`). A cube always
//! lies on the deep one, which no face of a cube has. Onest everywhere.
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

/// The mixes offered: id (kept in the settings), name, the ground, the colour that stands on it.
pub const PAIRS: [(&str, &str, u32, u32); 12] = [
    ("aubergine", "Aubergine", 0x2b1838, 0xff9d78),
    ("midnight", "Midnight", 0x10243f, 0xffc65c),
    ("fir", "Fir", 0x14332c, 0xf4b3c2),
    ("slate", "Lilac", 0x1b2436, 0xc7b0ff),
    ("petrol", "Coral", 0x0a2d36, 0xff9a8a),
    ("electric", "Lime", 0x17164a, 0xc9f26b),
    ("cocoa", "Cocoa", 0x2c1c17, 0x9fc9f5),
    ("grape", "Lemon", 0x331447, 0xffe066),
    ("graphite", "Mint", 0x1c1c22, 0x8fd6c0),
    ("royal", "Candy", 0x171f63, 0xffb0d8),
    ("moss", "Moss", 0x20290f, 0xffab5c),
    ("ink", "Ink", 0x121214, 0xe9e1d2),
];

/// A mix's two colours, the first one's when there is no `id`.
pub fn pair(id: &str) -> (Color, Color) {
    let (_, _, ground, colour) = PAIRS.iter().find(|p| p.0 == id).copied().unwrap_or(PAIRS[0]);
    (hex(ground), hex(colour))
}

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
    /// What floats: the navigation, menus, dialogs.
    glass: Color,
    ink: Color,
    ink2: Color,
    ink3: Color,
    line: Color,
    line2: Color,
    acc: Color,
    acc_hi: Color,
    acc_lo: Color,
    acc_tint: Color,
    acc_tint2: Color,
    acc_ink: Color,
    on_acc: Color,
    ok: Color,
    warn: Color,
    bad: Color,
    bad_soft: Color,
    bad_soft2: Color,
    shade: Color,
    dark: bool,
}

/// Every colour of a page of `ground`, written in `ink`, its actions in `acc` (`acc_ink` as a text on the ground).
fn mixed(ground: Color, ink: Color, acc: Color, acc_ink: Color, on_acc: Color, dark: bool) -> Palette {
    let at = |k: f32| mix(ground, ink, k);
    let (ok, bad, warn) = if dark { (hex(0x6fdcab), hex(0xff7d6e), hex(0xf0b65c)) } else { (hex(0x0f7a55), hex(0xbf2f24), hex(0x8f5a00)) };
    Palette {
        ground,
        sheet: ground,
        sunken: at(0.06),
        raised: if dark { at(0.18) } else { mix(ground, Color::WHITE, 0.75) },
        track: at(0.1),
        glass: if dark { at(0.035) } else { mix(ground, Color::WHITE, 0.7) },
        ink,
        ink2: at(0.84),
        ink3: at(if dark { 0.64 } else { 0.74 }),
        line: at(0.13),
        line2: at(0.2),
        acc,
        acc_hi: mix(acc, ink, 0.14),
        acc_lo: mix(acc, ground, 0.14),
        acc_tint: mix(ground, acc, 0.24),
        acc_tint2: mix(ground, acc, 0.32),
        acc_ink,
        on_acc,
        ok,
        warn,
        bad,
        bad_soft: mix(ground, bad, 0.16),
        bad_soft2: mix(ground, bad, 0.24),
        shade: if dark { Color::BLACK } else { mix(ink, Color::BLACK, 0.3) },
        dark,
    }
}

/// A mix's page by night or by day: the ground in its deep colour, or a breath of the other on white.
fn palette(id: &str, dark: bool) -> Palette {
    let (deep, colour) = pair(id);
    let pale = mix(Color::WHITE, colour, 0.13);
    if dark { mixed(deep, pale, colour, mix(colour, Color::WHITE, 0.2), deep, true) } else { mixed(pale, deep, deep, mix(colour, deep, 0.6), colour, false) }
}

/// The same mix for what lies on its colour, mixed into the ground but for `tone` of it: written in the deep colour, or
/// in the page's ink where too little of it is left to be read on.
fn block_palette(id: &str, dark: bool, tone: f32) -> Palette {
    let (deep, colour) = pair(id);
    let page = palette(id, dark);
    let fill = between(page.ground, colour, tone);
    if contrast(page.ink, fill) > contrast(deep, fill) && dark {
        // Between the two colours, neither ink is far from what it lies on: what says less keeps closer to it.
        let at = |k: f32| mix(fill, page.ink, k);
        return Palette { ink2: at(0.94), ink3: at(0.8), ..mixed(fill, page.ink, colour, page.ink, deep, true) };
    }
    let p = mixed(fill, deep, deep, deep, fill, false);
    Palette { raised: mix(fill, Color::WHITE, 0.4), ..p }
}

/// What is in use: the mix's id, its two colours, the page's palette and the one of what lies on its colour.
struct Theme {
    id: String,
    deep: Color,
    colour: Color,
    page: Palette,
    block: Palette,
    tone: f32,
    /// What lies on the colour itself, then on each of its shades (`TONES`).
    tones: [Palette; 4],
    /// Those shades, and what is written on each: asked for by every row and every name, at every frame.
    shades: [Color; 4],
    on_shades: [Color; 4],
}

impl Theme {
    fn new(id: &str, dark: bool, tone: f32) -> Self {
        let ((deep, colour), page) = (pair(id), palette(id, dark));
        let shades = TONES.map(|k| between(page.ground, colour, k));
        Self { id: id.to_string(), deep, colour, page, block: block_palette(id, dark, tone), tone, tones: TONES.map(|k| block_palette(id, dark, k)), shades, on_shades: shades.map(|c| written_on(c, page.ink, deep)) }
    }
}

/// What is read best on `on`: the page's ink or the deep colour.
fn written_on(on: Color, ink: Color, deep: Color) -> Color { if contrast(ink, on) > contrast(deep, on) { ink } else { deep } }

thread_local! {
    /// The one thread that draws keeps it: a frame asks for hundreds of colours.
    static THEME: std::cell::RefCell<Theme> = std::cell::RefCell::new(Theme::new("", true, 1.0));
    /// What is being drawn lies on: the ground (0), the page's colour (1), a band of one of `TONES` (2 and on).
    static ON: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The colours in use where the drawing is: the page's, or those of what lies on its colour.
fn current<R>(of: impl FnOnce(&Palette) -> R) -> R { THEME.with_borrow(|t| of(match ON.get() { 0 => &t.page, 1 => &t.block, i => &t.tones[i - 2] })) }

/// Draws `f` as lying on the page's colour, or on its ground: every colour it asks for is the one that reads there.
pub fn on_block_if<R>(colour: bool, f: impl FnOnce() -> R) -> R { on(colour as usize, f) }

/// Draws `f` as lying on a band of `TONES[i]`.
pub fn on_tone<R>(i: usize, f: impl FnOnce() -> R) -> R { on(i + 2, f) }

fn on<R>(what: usize, f: impl FnOnce() -> R) -> R {
    let before = ON.replace(what);
    let r = f();
    ON.set(before);
    r
}

/// Whether what is being drawn lies on the page's colour.
pub fn lies_on_block() -> bool { ON.get() > 0 }

/// How much of its colour the page's block has: 1 for the colour itself, less for a shade between it and the ground.
pub fn set_tone(tone: f32) {
    THEME.with_borrow_mut(|t| {
        if (t.tone - tone).abs() < 0.002 { return }
        t.tone = tone;
        t.block = block_palette(&t.id, t.page.dark, tone);
    })
}

/// The page's colour mixed into its ground: 0 the ground, 1 the colour. The steps between the two are what tells apart
/// what is yours from the rest (`SHADES`).
pub fn shade_of(k: f32) -> Color { THEME.with_borrow(|t| TONES.iter().position(|tone| *tone == k).map_or_else(|| between(t.page.ground, t.colour, k), |i| t.shades[i])) }

/// A colour in OKLab: its lightness, then how far it is from grey along two axes.
fn lab(c: Color) -> [f32; 3] {
    let l = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let (r, g, b) = (l(c.r), l(c.g), l(c.b));
    let [x, y, z] = [0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b, 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b, 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b].map(f32::cbrt);
    [0.210_454_26 * x + 0.793_617_8 * y - 0.004_072_047 * z, 1.977_998_5 * x - 2.428_592_2 * y + 0.450_593_7 * z, 0.025_904_037 * x + 0.782_771_77 * y - 0.808_675_77 * z]
}

fn from_lab([l, a, b]: [f32; 3]) -> Color {
    let [x, y, z] = [l + 0.396_337_78 * a + 0.215_803_76 * b, l - 0.105_561_346 * a - 0.063_854_17 * b, l - 0.089_484_18 * a - 1.291_485_5 * b].map(|v| v * v * v);
    let s = |v: f32| (if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }).clamp(0.0, 1.0);
    Color::from_rgb(s(4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z), s(-1.268_438 * x + 2.609_757_4 * y - 0.341_319_38 * z), s(-0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z))
}

/// `k` of the way from a ground to a colour. Two hues across the wheel from each other would meet in grey: there the
/// colour keeps its own, darker, as it nears the ground.
fn between(ground: Color, colour: Color, k: f32) -> Color {
    let (g, c) = (lab(ground), lab(colour));
    let far = g[1] * c[1] + g[2] * c[2] < -0.0004;
    if !far { return mix(ground, colour, k) }
    let at = |k: f32| {
        let l = g[0] + (c[0] - g[0]) * k;
        let chroma = 0.35 + 0.65 * k;
        from_lab([l, c[1] * chroma, c[2] * chroma])
    };
    // Its last steps go on into the ground itself.
    if k >= 0.2 { at(k) } else { mix(ground, at(0.2), k / 0.2) }
}

/// How bright a colour is to the eye, and how much two of them stand apart (WCAG's contrast).
fn light(c: Color) -> f32 {
    let l = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * l(c.r) + 0.7152 * l(c.g) + 0.0722 * l(c.b)
}

fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// What is written on a shade of the colour: the page's ink or the deep colour, whichever reads best.
pub fn on_shade(k: f32) -> Color {
    THEME.with_borrow(|t| TONES.iter().position(|tone| *tone == k).map_or_else(|| written_on(between(t.page.ground, t.colour, k), t.page.ink, t.deep), |i| t.on_shades[i]))
}

/// Three steps from the ground to the colour, for what stands in a row after what is current.
pub const SHADES: [f32; 3] = [0.45, 0.32, 0.2];
/// The colour itself, then its shades: what a band may be (`on_tone`).
pub const TONES: [f32; 4] = [1.0, SHADES[0], SHADES[1], SHADES[2]];

/// The deep colour, by day as by night, leaning to white by `k`; to black under 0: a cube's body and its hidden pieces.
pub fn deep(k: f32) -> Color { mix(THEME.with_borrow(|t| t.deep), if k < 0.0 { Color::BLACK } else { Color::WHITE }, k.abs()) }

/// Bumped at each change of palette, for what keeps drawings in its colours (the backdrop, the diagrams' caches).
static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Whether the system is in dark mode, as it last said.
static SYSTEM_DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Takes the theme of the settings (`id` of a mix, `mode`: system, light or dark) as the palette in use.
pub fn apply(id: &str, mode: &str) {
    let dark = match mode {
        "dark" => true,
        "light" => false,
        _ => SYSTEM_DARK.load(std::sync::atomic::Ordering::Relaxed),
    };
    let next = palette(id, dark);
    THEME.with_borrow_mut(|t| if t.page.ground != next.ground || t.page.acc != next.acc {
        *t = Theme::new(id, dark, t.tone);
        REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    })
}

/// What the system said of its mode; `apply` follows it when the settings leave the mode to it.
pub fn set_system_dark(dark: bool) { SYSTEM_DARK.store(dark, std::sync::atomic::Ordering::Relaxed) }

/// The theme the settings keep (`theme.pair`, `theme.mode`) as the palette in use.
pub fn apply_settings(settings: &qbix_core::store::Settings) { apply(settings.pref("theme.pair").unwrap_or(""), settings.pref("theme.mode").unwrap_or("system")) }

/// One of seven hues, for what tells people or things apart (an avatar, a step of a solve): never for decoration.
pub fn hue(i: usize) -> Color {
    let (dark, light) = [(0x6ea0ff, 0x2f6be6), (0x4cc38a, 0x12805a), (0xe8a94a, 0xa86a00), (0xf2766d, 0xc9372c), (0xa48bf5, 0x6d4fe0), (0xec7bb3, 0xc2397f), (0x45c3c9, 0x0b8088)][i % 7];
    hex(if is_dark() { dark } else { light })
}

pub fn revision() -> u64 { REVISION.load(std::sync::atomic::Ordering::Relaxed) }
pub fn is_dark() -> bool { current(|p| p.dark) }
/// The page's ground.
pub fn ground() -> Color { THEME.with_borrow(|t| t.page.ground) }

macro_rules! colours {
    ($($name:ident),*) => { $(pub fn $name() -> Color { current(|p| p.$name) })* };
}
colours!(sheet, glass, on_acc, sunken, raised, track, ink, ink2, ink3, line, line2, acc, acc_hi, acc_lo, acc_tint, acc_tint2, acc_ink, ok, warn, bad, bad_soft, bad_soft2, shade);

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }
}

/// What says less on something chosen (tinted with the accent): the accent, greyed.
pub fn acc_mute() -> Color { mix(acc_ink(), ink3(), 0.55) }

pub fn fade(c: Color, a: f32) -> Color { Color { a: c.a * a.clamp(0.0, 1.0), ..c } }

/// The faces: Onest at four weights, Lucide's icons. Made once: every text asks for one.
const FACES: [&str; 5] = ["w400", "w500", "w600", "w700", "icons"];
fn face(i: usize) -> egui::FontFamily {
    static KEPT: std::sync::LazyLock<[egui::FontFamily; 5]> = std::sync::LazyLock::new(|| FACES.map(|name| egui::FontFamily::Name(name.into())));
    KEPT[i].clone()
}

/// The face of a weight: Onest at 400, 500, 600 or 700.
pub fn text(w: u16) -> egui::FontFamily { face(match w { 0..=449 => 0, 450..=549 => 1, 550..=649 => 2, _ => 3 }) }

pub fn icons() -> egui::FontFamily { face(4) }

/// The app's faces: Onest at four weights, Lucide's icons (those of icon.rs alone), and the usual emoji for what people
/// write to each other (desktop/scripts/cut-emoji.ts).
pub fn fonts() -> egui::FontDefinitions {
    use std::sync::Arc;
    let mut defs = egui::FontDefinitions::empty();
    let files: [&'static [u8]; 5] = [
        include_bytes!("../assets/fonts/Onest-400.ttf"),
        include_bytes!("../assets/fonts/Onest-500.ttf"),
        include_bytes!("../assets/fonts/Onest-600.ttf"),
        include_bytes!("../assets/fonts/Onest-700.ttf"),
        include_bytes!("../assets/fonts/lucide.ttf"),
    ];
    for (name, bytes) in FACES.into_iter().zip(files) {
        defs.font_data.insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
        defs.families.insert(egui::FontFamily::Name(name.into()), vec![name.into(), "w400".into(), "emoji".into()]);
    }
    defs.font_data.insert("emoji".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/fonts/emoji.ttf"))));
    defs.families.insert(egui::FontFamily::Proportional, vec!["w400".into(), "icons".into(), "emoji".into()]);
    defs.families.insert(egui::FontFamily::Monospace, vec!["w400".into()]);
    defs
}

// Surfaces: the pages have none (they lie on the ground); only what floats over them has a pane, a hairline around it
// and a shadow under it.

/// Menus and toasts.
pub fn float_surface() -> Material { Material { fill: glass(), radius: 14.0, shadow: 0.3, blur: 24.0 } }

/// A phone's drawer, risen from the bottom: the page's own ground, over the page under its veil.
pub fn bottom_surface() -> Material { Material { fill: ground(), radius: 20.0, shadow: 0.3, blur: 28.0 } }

/// Dialogs.
pub fn dialog_surface() -> Material { Material { fill: ground(), radius: 16.0, shadow: 0.34, blur: 36.0 } }

#[cfg(test)]
mod tests {
    use super::*;

    /// Every mix is read by night and by day, on its ground, on its colour and on the shades between; every face of a cube
    /// stands out of the deep colour, and the pieces that do not matter do not.
    #[test]
    fn every_mix_can_be_read() {
        for (id, _, _, _) in PAIRS {
            for dark in [true, false] {
                let p = palette(id, dark);
                let mut on = vec![(p, "page")];
                for tone in TONES { on.push((block_palette(id, dark, tone), "block")) }
                for (p, what) in on {
                    let at = |c: Color, least: f32, name: &str| assert!(contrast(c, p.ground) >= least, "{id}, dark {dark}, {what}: {name} at {:.2}", contrast(c, p.ground));
                    at(p.ink, 4.5, "ink");
                    at(p.ink2, 4.0, "ink2");
                    at(p.ink3, 3.0, "ink3");
                    at(p.acc_ink, 4.0, "accent as text");
                    assert!(contrast(p.acc, p.on_acc) >= 4.5, "{id}, dark {dark}, {what}: a button's text");
                }
            }
            for c in crate::cube3d::CASE { assert!(contrast(c, pair(id).0) >= 3.5, "{id}: a sticker is lost") }
        }
    }

    /// The icon font is cut to the icons of icon.rs: one added there is cut in too (desktop/scripts/cut-icons.ts).
    #[test]
    fn every_icon_has_its_drawing() {
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts());
        let mut lost = Vec::new();
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            for code in include_str!("icon.rs").split("\\u{").skip(1).filter_map(|rest| rest.split('}').next()) {
                let icon = char::from_u32(u32::from_str_radix(code, 16).unwrap()).unwrap();
                if !ui.ctx().fonts_mut(|f| f.has_glyph(&egui::FontId::new(20.0, icons()), icon)) { lost.push(code) }
            }
        });
        assert!(lost.is_empty(), "run desktop/scripts/cut-icons.ts: no {lost:?}");
    }
}
