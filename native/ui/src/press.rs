//! Everything you can press: one widget whose hover and press are springs, so each button answers the pointer at
//! once and settles smoothly; it sinks a little when pressed, and says when it cannot be pressed.
//!
//! What a button holds is a row of `Bit`s (texts, icons, room that grows), measured first so the button can size
//! itself around them, as iced's widget did.
use crate::spring::Spring;
use crate::surface::{boxed, fill, radius};
use crate::theme::*;
use egui::{Align2, FontId, Pos2, Rect, Response, Sense, Ui, Vec2, pos2, vec2};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    /// The one main action of a screen: the accent, filled.
    Primary,
    /// A secondary action that matters: a tint of the accent, its text in the accent.
    Tonal,
    /// A plain action on the track's grey.
    Soft,
    /// Nothing until the pointer comes, then the track's grey.
    Ghost,
    /// A segment among others in a track: the chosen one raised on its own thumb.
    Tab { on: bool },
    /// A section in the rail: the chosen one on a panel of its own.
    Nav { on: bool },
    /// What cannot be undone, asked for in a dialog: the red, filled.
    Alarm,
    /// The way out of a dialog: darker than it, outlined.
    Outline,
    /// A filter among others: the chosen one of the page's colour, mixed into the ground.
    Chip { on: bool },
    /// A destructive action: a red tint.
    Danger,
}

/// A piece of what a button (or a row) shows, laid out from left to right and centred across.
pub enum Bit {
    /// A text: its words, size, weight and colour.
    Text(String, f32, u16, Color),
    /// An icon of Lucide's font.
    Icon(char, f32, Color),
    /// Room that takes what the others leave.
    Fill,
    /// Lines over one another (a title and what it says), each a text, `gap` apart; as wide as what is left.
    Lines(Vec<(String, f32, u16, Color)>, f32),
    /// Something drawn of its own, at a size.
    Paint(Vec2, Box<dyn FnOnce(&egui::Painter, Rect)>),
}


/// How wide a button is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum W {
    Fixed(f32),
    Fill,
    Shrink,
}

impl From<f32> for W {
    fn from(w: f32) -> Self { W::Fixed(w) }
}

enum Sized {
    Galley(Arc<egui::Galley>),
    Icon(Arc<egui::Galley>),
    Stack(Vec<Arc<egui::Galley>>, f32),
    Fill,
    Paint(Vec2, Box<dyn FnOnce(&egui::Painter, Rect)>),
}

impl Sized {
    fn size(&self) -> Vec2 {
        match self {
            Sized::Galley(g) | Sized::Icon(g) => g.size(),
            Sized::Stack(lines, gap) => vec2(lines.iter().map(|g| g.size().x).fold(0.0, f32::max), lines.iter().map(|g| g.size().y).sum::<f32>() + gap * lines.len().saturating_sub(1) as f32),
            Sized::Fill => Vec2::ZERO,
            Sized::Paint(s, _) => *s,
        }
    }
}

pub fn galley(ui: &Ui, s: String, size: f32, weight: u16, colour: Color, wrap: f32) -> Arc<egui::Galley> {
    let font = FontId::new(size, crate::theme::text(weight));
    ui.fonts_mut(|f| f.layout(s, font, colour.into(), wrap))
}

/// A text on one line, cut with an ellipsis past `width`.
pub fn galley1(ui: &Ui, s: String, size: f32, weight: u16, colour: Color, width: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(s, FontId::new(size, crate::theme::text(weight)), colour.into());
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.fonts_mut(|f| f.layout_job(job))
}

pub fn icon_galley(ui: &Ui, g: char, size: f32, colour: Color) -> Arc<egui::Galley> { ui.fonts_mut(|f| f.layout_no_wrap(g.to_string(), FontId::new(size, icons()), colour.into())) }

/// Paints an icon with its drawing's middle at `centre`: the font's line around a glyph is not centred on it.
pub fn paint_icon(painter: &egui::Painter, centre: Pos2, g: Arc<egui::Galley>) { paint_icon_in(painter, centre, g, None) }

fn paint_icon_in(painter: &egui::Painter, centre: Pos2, g: Arc<egui::Galley>, colour: Option<Color>) {
    let drawn = g.rows.first().and_then(|placed| {
        let glyph = placed.row.glyphs.first()?;
        (!glyph.uv_rect.is_nothing()).then(|| Rect::from_min_size(placed.pos + glyph.pos.to_vec2() + glyph.uv_rect.offset, glyph.uv_rect.size))
    });
    let middle = drawn.map_or_else(|| g.rect.center(), |r| r.center());
    let at = centre - middle.to_vec2();
    match colour { Some(c) => painter.galley_with_override_text_color(at, g, c.into()), None => painter.galley(at, g, egui::Color32::WHITE) };
}

/// A row of bits laid out in `rect`: measured, the room left shared by the `Fill`s, each centred across.
pub struct RowLayout {
    bits: Vec<Sized>,
    spacing: f32,
    /// The colours its first bits are written in.
    inks: Inks,
}

type Inks = [Color; 3];

impl RowLayout {
    pub fn new(ui: &Ui, bits: Vec<Bit>, spacing: f32, wrap: f32) -> Self {
        let mut inks = [Color::TRANSPARENT; 3];
        let written = bits.iter().filter_map(|b| match b {
            Bit::Text(_, _, _, c) | Bit::Icon(_, _, c) => Some(*c),
            Bit::Lines(lines, _) => lines.first().map(|l| l.3),
            _ => None,
        });
        for (i, c) in inks.iter_mut().zip(written) { *i = c }
        // Lines have what the rest of the row leaves: the bits beside them are measured first.
        let count = bits.iter().filter(|b| !matches!(b, Bit::Fill)).count();
        let beside: f32 = bits.iter().map(|b| match b {
            Bit::Text(s, size, w, c) => galley(ui, s.clone(), *size, *w, *c, f32::INFINITY).size().x,
            Bit::Icon(g, size, c) => icon_galley(ui, *g, *size, *c).size().x,
            Bit::Paint(size, _) => size.x,
            _ => 0.0,
        }).sum::<f32>() + spacing * count.saturating_sub(1) as f32;
        // What is a little too long for its button is written a little smaller.
        let k = if beside > wrap { (wrap / beside).max(0.78) } else { 1.0 };
        let wrap = (wrap - beside).max(10.0);
        let bits = bits.into_iter().map(|b| match b {
            Bit::Text(s, size, w, c) => Sized::Galley(galley(ui, s, size * k, w, c, f32::INFINITY)),
            Bit::Icon(g, size, c) => Sized::Icon(icon_galley(ui, g, size, c)),
            Bit::Fill => Sized::Fill,
            Bit::Lines(lines, gap) => Sized::Stack(lines.into_iter().map(|(s, size, w, c)| galley(ui, s, size, w, c, wrap)).collect(), gap),
            Bit::Paint(size, f) => Sized::Paint(size, f),
        }).collect();
        RowLayout { bits, spacing, inks }
    }

    /// The size the row needs (`Fill`s take none).
    pub fn size(&self) -> Vec2 {
        let n = self.bits.iter().filter(|b| !matches!(b, Sized::Fill)).count();
        let w: f32 = self.bits.iter().map(|b| b.size().x).sum::<f32>() + self.spacing * n.saturating_sub(1) as f32;
        vec2(w, self.bits.iter().map(|b| b.size().y).fold(0.0, f32::max))
    }

    /// Draws the row in `rect`, all of it of `colour` when given, or its first bits in `inks` while they change; with no
    /// `Fill` it sits in the middle.
    fn paint(self, painter: &egui::Painter, rect: Rect, colour: Option<Color>, inks: Option<Inks>) {
        let write = |at: Pos2, g: Arc<egui::Galley>, colour: Option<Color>| match colour { Some(c) => painter.galley_with_override_text_color(at, g, c.into()), None => painter.galley(at, g, egui::Color32::WHITE) };
        let need = self.size();
        let fills = self.bits.iter().filter(|b| matches!(b, Sized::Fill)).count();
        let spare = (rect.width() - need.x).max(0.0);
        let mut x = if fills == 0 { rect.left() + spare / 2.0 } else { rect.left() };
        let cy = rect.center().y;
        let mut first = true;
        let mut inks = inks.into_iter().flatten();
        for bit in self.bits {
            if matches!(bit, Sized::Fill) {
                x += spare / fills as f32;
                continue;
            }
            if !first { x += self.spacing }
            first = false;
            let s = bit.size();
            let colour = if matches!(bit, Sized::Paint(..)) { None } else { colour.or(inks.next()) };
            match bit {
                Sized::Galley(g) => { write(pos2(x, cy - s.y / 2.0), g, colour); }
                Sized::Icon(g) => paint_icon_in(painter, pos2(x + s.x / 2.0, cy), g, colour),
                Sized::Stack(lines, gap) => {
                    let mut y = cy - s.y / 2.0;
                    for (i, g) in lines.into_iter().enumerate() {
                        let h = g.size().y;
                        write(pos2(x, y), g, colour.filter(|_| i == 0));
                        y += h + gap;
                    }
                }
                Sized::Paint(size, f) => f(painter, Rect::from_min_size(pos2(x, cy - size.y / 2.0), size)),
                _ => {}
            }
            x += s.x;
        }
    }
}

pub struct Press {
    look: Look,
    bits: Vec<Bit>,
    enabled: bool,
    width: W,
    height: Option<f32>,
    radius: f32,
    padding: Vec2,
    spacing: f32,
    opacity: f32,
    id: Option<egui::Id>,
}

/// A button of `look` showing `bits`, 40 tall, 16 of room at its sides.
pub fn press(look: Look, bits: Vec<Bit>) -> Press { Press { look, bits, enabled: true, width: W::Shrink, height: Some(40.0), radius: 10.0, padding: vec2(16.0, 0.0), spacing: 7.0, opacity: 1.0, id: None } }

impl Press {
    pub fn width(mut self, w: impl Into<W>) -> Self {
        self.width = w.into();
        self
    }
    /// A fixed height; `None` lets the content and the padding decide.
    pub fn height(mut self, h: impl Into<Option<f32>>) -> Self {
        self.height = h.into();
        self
    }
    pub fn radius(mut self, r: f32) -> Self {
        self.radius = r;
        self
    }
    /// The room around the content: across, then down.
    pub fn padding(mut self, x: f32, y: f32) -> Self {
        self.padding = vec2(x, y);
        self
    }
    pub fn spacing(mut self, s: f32) -> Self {
        self.spacing = s;
        self
    }
    pub fn opacity(mut self, o: f32) -> Self {
        self.opacity = o.clamp(0.0, 1.0);
        self
    }
    /// How much of what is written on it is seen, while one name takes the place of another (`swap::button`).
    pub fn written(mut self, k: f32) -> Self {
        for b in &mut self.bits { if let Bit::Text(_, _, _, c) | Bit::Icon(_, _, c) = b { *c = fade(*c, k) } }
        self
    }
    /// Whether it can be pressed (one that cannot says so, washed out).
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    pub fn id(mut self, id: impl std::hash::Hash + std::fmt::Debug) -> Self {
        self.id = Some(egui::Id::unique(id));
        self
    }

    /// Lays the button out where the `ui` places the next widget.
    pub fn show(self, ui: &mut Ui) -> Response {
        let wrap = match self.width {
            W::Fixed(w) => w - 2.0 * self.padding.x,
            W::Fill => ui.available_width() - 2.0 * self.padding.x,
            W::Shrink => f32::INFINITY,
        };
        let layout = RowLayout::new(ui, self.bits, self.spacing, wrap.max(10.0));
        let need = layout.size();
        let w = match self.width {
            W::Fixed(w) => w,
            W::Fill => ui.available_width(),
            W::Shrink => need.x + 2.0 * self.padding.x,
        };
        let h = self.height.unwrap_or(need.y + 2.0 * self.padding.y);
        let (rect, response) = ui.allocate_exact_size(vec2(w, h), if self.enabled { Sense::click() } else { Sense::hover() });
        paint(ui, self.id.unwrap_or(response.id), self.look, self.enabled, self.radius, self.opacity, rect, &response, layout, self.padding);
        if self.enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
    }

    /// Draws the button at `rect`, and answers presses there.
    pub fn show_at(self, ui: &mut Ui, rect: Rect) -> Response {
        let layout = RowLayout::new(ui, self.bits, self.spacing, (rect.width() - 2.0 * self.padding.x).max(10.0));
        let response = ui.interact(rect, self.id.unwrap_or_else(|| ui.next_auto_id()), if self.enabled { Sense::click() } else { Sense::hover() });
        ui.skip_ahead_auto_ids(1);
        paint(ui, response.id, self.look, self.enabled, self.radius, self.opacity, rect, &response, layout, self.padding);
        response
    }
}

/// The resting, hovered and pressed fills of a look.
fn fills(look: Look) -> (Color, Color, Color) {
    match look {
        Look::Primary => (acc(), acc_hi(), acc_lo()),
        Look::Tonal => (acc_tint(), acc_tint2(), acc_tint2()),
        Look::Soft => (track(), mix(track(), ink(), 0.07), mix(track(), ink(), 0.12)),
        Look::Ghost => (fade(track(), 0.0), track(), line2()),
        Look::Tab { on: false } => (fade(ink(), 0.0), fade(ink(), 0.05), fade(ink(), 0.08)),
        Look::Tab { on: true } => (raised(), raised(), raised()),
        Look::Nav { on: false } => (fade(ink(), 0.0), fade(ink(), 0.05), fade(ink(), 0.08)),
        Look::Nav { on: true } => (fade(ink(), 0.14), fade(ink(), 0.16), fade(ink(), 0.18)),
        Look::Chip { on: false } => (track(), mix(track(), ink(), 0.07), mix(track(), ink(), 0.12)),
        Look::Chip { on: true } => (acc_tint2(), acc_tint2(), acc_tint2()),
        Look::Danger => (bad_soft(), bad_soft2(), bad_soft2()),
        Look::Outline => (mix(sunken(), shade(), 0.25), sunken(), track()),
        Look::Alarm => (mix(bad(), Color::BLACK, 0.2), mix(bad(), Color::BLACK, 0.1), mix(bad(), Color::BLACK, 0.3)),
    }
}

/// The springs of hover and press of a widget, stepped by the frame's time; asks for frames while they move.
pub fn springs(ui: &Ui, id: egui::Id, hover: bool, down: bool) -> (f32, f32) {
    let dt = ui.input(|i| i.stable_dt).min(1.0 / 20.0);
    let (h, p, moving) = ui.data_mut(|d| {
        let s = d.get_temp_mut_or_insert_with(id.with("springs"), || (Spring::quick(0.0), Spring::quick(0.0)));
        s.0.to(if hover { 1.0 } else { 0.0 });
        s.1.to(if down { 1.0 } else { 0.0 });
        let moving = s.0.step(dt) | s.1.step(dt);
        (s.0.value, s.1.value, moving)
    });
    if moving { ui.ctx().request_repaint() }
    (h, p)
}

/// What a button wore the frame before.
#[derive(Clone, Copy)]
struct Worn {
    look: Look,
    from: (Color, Inks),
    shown: (Color, Inks),
    k: Spring,
}

/// The fill of `look` at rest and the colours written on it: chosen or let go, a button goes from one to the other.
pub fn worn(ui: &Ui, id: egui::Id, look: Look, fill: Color, inks: Inks) -> (Color, Option<Inks>) {
    let dt = ui.input(|i| i.stable_dt).min(1.0 / 20.0);
    let fresh = crate::turn::arrives();
    let (shown, moving) = ui.data_mut(|d| {
        let w = d.get_temp_mut_or_insert_with(id.with("worn"), || Worn { look, from: (fill, inks), shown: (fill, inks), k: Spring::quick(1.0) });
        if w.look != look {
            w.look = look;
            w.from = w.shown;
            w.k.set(0.0);
            w.k.to(1.0);
        }
        if fresh { w.k.set(1.0) }
        let moving = w.k.step(dt);
        let k = w.k.value;
        w.shown = if moving { (mix(w.from.0, fill, k), std::array::from_fn(|i| mix(w.from.1[i], inks[i], k))) } else { (fill, inks) };
        (w.shown, moving)
    });
    if moving { ui.ctx().request_repaint() }
    (shown.0, moving.then_some(shown.1))
}

#[allow(clippy::too_many_arguments)]
fn paint(ui: &Ui, id: egui::Id, look: Look, enabled: bool, r: f32, opacity: f32, rect: Rect, response: &Response, layout: RowLayout, padding: Vec2) {
    if !ui.is_rect_visible(rect) { return }
    // No hover on a phone: a finger leaves its pointer where it lifted, lighting what is there.
    let hover = enabled && response.hovered() && !crate::ctx::android() && !ui.input(|i| i.any_touches());
    let down = enabled && response.is_pointer_button_down_on();
    let (h, p) = springs(ui, id, hover, down);
    // Pressed, the button sinks: 3% smaller around its centre.
    let s = 1.0 - 0.03 * p;
    let scaled = Rect::from_center_size(rect.center(), rect.size() * s);
    // Round, soft to the eye: every button rounds 1.4 times what it asks (small ones a little less).
    let corner = ((if r == 10.0 && rect.height() <= 34.0 { 8.0 } else { r }) * 1.4).min(rect.height() / 2.0) * s;
    let strength = if enabled { 1.0 } else { 0.45 } * opacity;
    let (rest, over, pressed) = fills(look);
    let (rest, inks) = worn(ui, id, look, rest, layout.inks);
    let colour = fade(mix(mix(rest, over, h), pressed, p), strength);
    let painter = ui.painter();
    let quiet = matches!(look, Look::Ghost | Look::Tab { on: false } | Look::Nav { on: false });
    let colour = if !enabled && !quiet { fade(track(), opacity) } else { colour };
    // Only the chosen segment stands a hair above its track.
    if matches!(look, Look::Tab { on: true }) && enabled {
        let shadow = egui::epaint::Shadow { offset: [0, 1], blur: 2, spread: 0, color: fade(shade(), 0.2 * (1.0 - p) * strength).into() };
        painter.add(shadow.as_shape(scaled, radius(corner)));
    }
    match look {
        Look::Outline => boxed(painter, scaled, corner, colour, fade(line2(), strength)),
        _ => fill(painter, scaled, corner, colour),
    }
    // One that cannot be pressed has lost its fill: what was written to be read on it is written for the page.
    let faint = (!enabled && matches!(look, Look::Primary | Look::Alarm)).then(ink);
    layout.paint(painter, rect.shrink2(vec2(padding.x, 0.0)), faint, inks);
    // What cannot be pressed is washed out by its own fill (or the page's, if it has none).
    if !enabled {
        let veil = if colour.a > 0.5 { colour } else { sheet() };
        fill(painter, scaled, corner, fade(veil, 0.55 * opacity));
    }
}

/// Text drawn at a point, as the painter's `text` does, in the app's faces.
pub fn label_at(painter: &egui::Painter, at: Pos2, anchor: Align2, s: impl ToString, size: f32, weight: u16, colour: Color) -> Rect { painter.text(at, anchor, s, FontId::new(size, crate::theme::text(weight)), colour.into()) }
