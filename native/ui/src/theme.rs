//! The app's look: two flat colours, a deep ground and one that stands on it (`block.rs`), everything else mixed from
//! them: no box, no outline, green and red for won and lost alone. The colour is what is yours on the page: your time,
//! your place, your next step. What lies on it is drawn in the same two the other way round (`on_block_if`). A cube always
//! lies on the deep one, which no face of a cube has. Figtree everywhere.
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

/// A mix by night or by day: the ground and what is written on it, the colour that stands on it and what is written on
/// that one.
#[derive(Clone, Copy)]
pub struct Duo {
    pub ground: Color,
    ink: Color,
    pub colour: Color,
    pub on: Color,
}

pub struct Mix {
    /// What the settings keep.
    pub id: &'static str,
    pub name: &'static str,
    night: Duo,
    day: Duo,
}

impl Mix {
    /// Each of its two pages drawn for itself: ground, ink, colour, what is written on it.
    const fn plain(id: &'static str, name: &'static str, night: [u32; 4], day: [u32; 4]) -> Self {
        const fn duo([ground, ink, colour, on]: [u32; 4]) -> Duo { Duo { ground: hex(ground), ink: hex(ink), colour: hex(colour), on: hex(on) } }
        Self { id, name, night: duo(night), day: duo(day) }
    }

    /// Two colours, a deep one and one that stands on it: by night the deep one is the ground, by day a breath of the
    /// other on white is.
    const fn two(id: &'static str, name: &'static str, deep: u32, colour: u32) -> Self {
        let (deep, colour) = (hex(deep), hex(colour));
        let pale = Color::from_rgb(1.0 + (colour.r - 1.0) * 0.13, 1.0 + (colour.g - 1.0) * 0.13, 1.0 + (colour.b - 1.0) * 0.13);
        Self { id, name, night: Duo { ground: deep, ink: pale, colour, on: deep }, day: Duo { ground: pale, ink: deep, colour, on: deep } }
    }

    pub fn duo(&self, dark: bool) -> Duo { if dark { self.night } else { self.day } }
}

/// The mixes offered, the plain ones first: one colour on a ground that has next to none.
pub static MIXES: [Mix; 18] = [
    Mix::plain("ember", "Ember", [0x1d1029, 0xfbeff7, 0xff7448, 0x2a0d08], [0xfdf4f0, 0x26122e, 0xff7448, 0x2a0d08]),
    Mix::plain("blue", "Blue", [0x101319, 0xf3f5fa, 0x2f62e8, 0xffffff], [0xf4f6fa, 0x151a24, 0x2f62e8, 0xffffff]),
    Mix::plain("white", "White", [0x131417, 0xf2f3f5, 0xf2f3f5, 0x131417], [0xf5f5f4, 0x1b1c1f, 0x1b1c1f, 0xffffff]),
    Mix::plain("sky", "Sky", [0x121a26, 0xf0f5fb, 0x8fc4ff, 0x121a26], [0xf2f6fb, 0x121a26, 0x8fc4ff, 0x121a26]),
    Mix::plain("green", "Green", [0x101614, 0xeff6f2, 0x4fce8f, 0x101614], [0xf3f7f4, 0x15201b, 0x14754f, 0xffffff]),
    Mix::plain("orange", "Orange", [0x161413, 0xf8f3ef, 0xff8f45, 0x161413], [0xf8f6f4, 0x20160f, 0xff8f45, 0x20160f]),
    Mix::two("aubergine", "Aubergine", 0x2b1838, 0xff9d78),
    Mix::two("midnight", "Midnight", 0x10243f, 0xffc65c),
    Mix::two("fir", "Fir", 0x14332c, 0xf4b3c2),
    Mix::two("slate", "Lilac", 0x1b2436, 0xc7b0ff),
    Mix::two("petrol", "Coral", 0x0a2d36, 0xff9a8a),
    Mix::two("electric", "Lime", 0x17164a, 0xc9f26b),
    Mix::two("cocoa", "Cocoa", 0x2c1c17, 0x9fc9f5),
    Mix::two("grape", "Lemon", 0x331447, 0xffe066),
    Mix::two("graphite", "Mint", 0x1c1c22, 0x8fd6c0),
    Mix::two("royal", "Candy", 0x171f63, 0xffb0d8),
    Mix::two("moss", "Moss", 0x20290f, 0xffab5c),
    Mix::two("ink", "Ink", 0x121214, 0xe9e1d2),
];

/// The mix the settings name, the first one when they name none.
pub fn mix_of(id: &str) -> &'static Mix { MIXES.iter().find(|m| m.id == id).unwrap_or(&MIXES[0]) }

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
fn mixed(ground: Color, ink: Color, acc: Color, acc_ink: Color, on_acc: Color) -> Palette {
    let at = |k: f32| mix(ground, ink, k);
    let dark = light(ink) > light(ground);
    // Its quiet fills lean to what is written on it; under white written on a colour, to black: white keeps standing out.
    let deepens = dark && light(ground) > 0.03;
    let quiet = |k: f32| if deepens { mix(ground, Color::BLACK, k * 1.6) } else { at(k) };
    let (ok, bad, warn) = if dark { (0x6fdcab, 0xff7d6e, 0xf0b65c) } else { (0x0f7a55, 0xbf2f24, 0x8f5a00) };
    let [ok, bad, warn] = [ok, bad, warn].map(|c| legible(hex(c), ground, ink, 4.0));
    Palette {
        ground,
        sheet: ground,
        sunken: quiet(0.06),
        raised: if deepens { quiet(0.2) } else if dark { at(0.18) } else { mix(ground, Color::WHITE, 0.75) },
        track: quiet(0.1),
        glass: if dark { at(0.035) } else { mix(ground, Color::WHITE, 0.7) },
        ink,
        ink2: at(if deepens { 0.96 } else { 0.84 }),
        ink3: at(if deepens { 0.9 } else if dark { 0.64 } else { 0.74 }),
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

/// `c`, leaning to `ink` as little as it takes to be read on `ground`.
fn legible(c: Color, ground: Color, ink: Color, least: f32) -> Color { (0..20).map(|i| mix(c, ink, i as f32 * 0.05)).find(|c| contrast(*c, ground) >= least).unwrap_or(ink) }

/// A mix's page: its actions in its colour, or in its ink where a pale colour on a pale ground would say nothing.
fn palette(Duo { ground, ink, colour, on }: Duo) -> Palette {
    let dark = light(ink) > light(ground);
    if dark { return mixed(ground, ink, colour, legible(mix(colour, Color::WHITE, 0.2), ground, ink, 4.5), on) }
    if contrast(colour, ground) >= 4.5 { mixed(ground, ink, colour, colour, on) } else {
        // What is tinted there keeps the page's colour, not its ink's grey.
        Palette { acc_tint: between(ground, colour, 0.38), acc_tint2: between(ground, colour, 0.5), ..mixed(ground, ink, ink, mix(colour, ink, 0.6), colour) }
    }
}

/// The same mix for what lies on its colour, mixed into the ground but for `tone` of it.
fn block_palette(duo: Duo, tone: f32) -> Palette {
    let fill = between(duo.ground, duo.colour, tone);
    let ink = written_on(fill, duo);
    if light(ink) > light(fill) && light(duo.on) < light(duo.colour) {
        // Between the two colours, neither ink is far from what it lies on: what says less keeps closer to it.
        let at = |k: f32| mix(fill, ink, k);
        return Palette { ink2: at(0.94), ink3: at(0.8), sunken: at(0.06), track: at(0.1), raised: at(0.18), ..mixed(fill, ink, duo.colour, ink, duo.on) };
    }
    let p = mixed(fill, ink, ink, ink, fill);
    if p.dark { p } else { Palette { raised: mix(fill, Color::WHITE, 0.4), ..p } }
}

/// What is in use: the mix, by night or by day, the page's palette and the one of what lies on its colour.
struct Theme {
    duo: Duo,
    deep: Color,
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
    fn new(mix: &Mix, dark: bool, tone: f32) -> Self {
        let duo = mix.duo(dark);
        let shades = TONES.map(|k| between(duo.ground, duo.colour, k));
        Self { duo, deep: mix.night.ground, page: palette(duo), block: block_palette(duo, tone), tone, tones: TONES.map(|k| block_palette(duo, k)), shades, on_shades: shades.map(|c| written_on(c, duo)) }
    }
}

/// What is read best on `fill`, a shade of the mix's colour: the page's ink, what is written on the colour itself, or
/// the ground; plain white or black halfway, where none of them would be.
fn written_on(fill: Color, Duo { ground, ink, on, .. }: Duo) -> Color {
    let best = |of: &[Color]| of.iter().copied().reduce(|a, b| if contrast(b, fill) > contrast(a, fill) { b } else { a }).unwrap_or(ink);
    let own = best(&[ink, on, ground]);
    if contrast(own, fill) >= 4.4 { own } else { best(&[Color::WHITE, hex(0x0a0a0d)]) }
}

thread_local! {
    /// The one thread that draws keeps it: a frame asks for hundreds of colours.
    static THEME: std::cell::RefCell<Theme> = std::cell::RefCell::new(Theme::new(&MIXES[0], true, 1.0));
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
        t.block = block_palette(t.duo, tone);
    })
}

/// What marks the one shown among others that lie on what the page stands on, and what is written on it: the colour on
/// the ground, its ink on the colour, and all the steps between the two while one becomes the other.
pub fn marked() -> (Color, Color) {
    THEME.with_borrow(|t| {
        let k = if ON.get() == 1 { t.tone * t.tone * (3.0 - 2.0 * t.tone) } else { 0.0 };
        match k {
            0.999.. => (t.block.acc, t.block.on_acc),
            ..0.001 => (t.page.acc, t.page.on_acc),
            _ => {
                let fill = between(t.page.acc, written_on(t.duo.colour, t.duo), k);
                // Cut out of it, what it lies on shows; or the ink the colour has on the ground, where that reads better.
                let (under, over) = (between(t.duo.ground, t.duo.colour, t.tone), t.page.on_acc);
                (fill, if contrast(under, fill) > contrast(over, fill) { under } else { over })
            }
        }
    })
}

/// The page's colour mixed into its ground: 0 the ground, 1 the colour. The steps between the two are what tells apart
/// what is yours from the rest (`SHADES`).
pub fn shade_of(k: f32) -> Color { THEME.with_borrow(|t| TONES.iter().position(|tone| *tone == k).map_or_else(|| between(t.duo.ground, t.duo.colour, k), |i| t.shades[i])) }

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
pub fn between(ground: Color, colour: Color, k: f32) -> Color {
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

/// What is written on a shade of the colour.
pub fn on_shade(k: f32) -> Color {
    THEME.with_borrow(|t| TONES.iter().position(|tone| *tone == k).map_or_else(|| written_on(between(t.duo.ground, t.duo.colour, k), t.duo), |i| t.on_shades[i]))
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
    let (mix, next) = (mix_of(id), mix_of(id).duo(dark));
    THEME.with_borrow_mut(|t| if t.duo.ground != next.ground || t.duo.colour != next.colour {
        *t = Theme::new(mix, dark, t.tone);
        REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    })
}

/// The mix in use, for a page of the app's that is not drawn here: its ground, what is written on it, its colour, what is
/// written on that one ("161413-f8f3ef-ff8f45-161413").
pub fn look() -> String {
    THEME.with_borrow(|t| [t.duo.ground, t.duo.ink, t.duo.colour, t.duo.on].map(|c| [c.r, c.g, c.b].map(|v| format!("{:02x}", (v * 255.0).round() as u8)).concat()).join("-"))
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

/// What is written on something that can be chosen: on the colour once it is, as `ink` before.
pub fn on_chosen(on: bool, ink: Color) -> Color { if on { on_acc() } else { ink } }

/// What says less on something chosen.
pub fn acc_mute() -> Color { mix(on_acc(), acc(), 0.12) }

pub fn fade(c: Color, a: f32) -> Color { Color { a: c.a * a.clamp(0.0, 1.0), ..c } }

/// The faces: Figtree at four weights, Lucide's icons. Made once: every text asks for one.
const FACES: [&str; 5] = ["w400", "w500", "w600", "w700", "icons"];
fn face(i: usize) -> egui::FontFamily {
    static KEPT: std::sync::LazyLock<[egui::FontFamily; 5]> = std::sync::LazyLock::new(|| FACES.map(|name| egui::FontFamily::Name(name.into())));
    KEPT[i].clone()
}

/// The face of a weight: Figtree at 400, 500, 600 or 700.
pub fn text(w: u16) -> egui::FontFamily { face(match w { 0..=449 => 0, 450..=549 => 1, 550..=649 => 2, _ => 3 }) }

pub fn icons() -> egui::FontFamily { face(4) }

/// The app's faces: Figtree at four weights, Lucide's icons (those of icon.rs alone), and, for what people write to each
/// other, the letters Figtree lacks and the usual emoji (desktop/scripts/cut-letters.ts, cut-emoji.ts).
pub fn fonts() -> egui::FontDefinitions {
    use std::sync::Arc;
    let mut defs = egui::FontDefinitions::empty();
    let files: [&'static [u8]; 5] = [
        include_bytes!("../assets/fonts/Figtree-400.ttf"),
        include_bytes!("../assets/fonts/Figtree-500.ttf"),
        include_bytes!("../assets/fonts/Figtree-600.ttf"),
        include_bytes!("../assets/fonts/Figtree-700.ttf"),
        include_bytes!("../assets/fonts/lucide.ttf"),
    ];
    for (name, bytes) in FACES.into_iter().zip(files) {
        defs.font_data.insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
        defs.families.insert(egui::FontFamily::Name(name.into()), vec![name.into(), "w400".into(), "other".into(), "emoji".into()]);
    }
    defs.font_data.insert("other".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/fonts/Onest-other.ttf"))));
    defs.font_data.insert("emoji".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/fonts/emoji.ttf"))));
    defs.families.insert(egui::FontFamily::Proportional, vec!["w400".into(), "icons".into(), "other".into(), "emoji".into()]);
    defs.families.insert(egui::FontFamily::Monospace, vec!["w400".into()]);
    defs
}

// Surfaces: the pages have none (they lie on the ground); only what floats over them has a pane, a hairline around it
// and a shadow under it.

/// Menus and toasts.
pub fn float_surface() -> Material { Material { fill: glass(), radius: 28.0, shadow: 0.3, blur: 24.0 } }

/// A phone's drawer, risen from the bottom: the page's own ground, over the page under its veil.
pub fn bottom_surface() -> Material { Material { fill: ground(), radius: 36.0, shadow: 0.3, blur: 28.0 } }

/// Dialogs.
pub fn dialog_surface() -> Material { Material { fill: ground(), radius: 32.0, shadow: 0.34, blur: 36.0 } }

#[cfg(test)]
mod tests {
    use super::*;

    /// Every mix is read by night and by day, on its ground, on its colour and on the shades between; every face of a cube
    /// stands out of the deep colour, and the pieces that do not matter do not.
    #[test]
    fn every_mix_can_be_read() {
        let mut faults = vec![];
        for mix in &MIXES {
            for dark in [true, false] {
                let duo = mix.duo(dark);
                let mut on = vec![(palette(duo), "page".to_string())];
                for tone in TONES { on.push((block_palette(duo, tone), format!("block {tone}"))) }
                for (p, what) in on {
                    let mut at = |c: Color, on: Color, least: f32, name: &str| if contrast(c, on) < least { faults.push(format!("{}, dark {dark}, {what}: {name} at {:.2}", mix.id, contrast(c, on))) };
                    at(p.ink, p.ground, 4.3, "ink");
                    at(p.ink2, p.ground, 3.8, "ink2");
                    at(p.ink3, p.ground, 3.0, "ink3");
                    at(p.ink, p.track, 3.7, "ink on a quiet fill");
                    at(p.acc_ink, p.ground, 4.0, "accent as text");
                    at(p.on_acc, p.acc, 4.3, "a button's text");
                    at(p.acc, p.ground, 1.6, "a button");
                    for (c, name) in [(p.ok, "ok"), (p.bad, "bad"), (p.warn, "warn")] { at(c, p.ground, 3.9, name) }
                }
            }
            for c in crate::cube3d::CASE { if contrast(c, mix.night.ground) < 3.5 { faults.push(format!("{}: a sticker is lost", mix.id)) } }
        }
        assert!(faults.is_empty(), "{faults:#?}");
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
