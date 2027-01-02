//! The pieces every page is built of: text in the app's sizes, numbers with their label, chips, list rows, fields,
//! empty states and tooltips. A page says what it shows; these say how. Each draws itself where the `Ui` puts the
//! next widget and answers with its `Response`.
use crate::icon;
use crate::press::{self, Bit, Look, W, press};
use crate::surface::fill as fill_rect;
use crate::theme::*;
use crate::words::{self, Fit};
use qbix_core::t;
use qbix_core::timer::Phase;
use egui::{Align, Frame, Layout, Margin, Rect, Response, RichText, Sense, Stroke, Ui, Vec2, vec2};

/// Text at `size` and `weight`, in `colour`.
pub fn rich(s: impl Into<String>, size: f32, weight: u16, colour: Color) -> RichText { RichText::new(s.into()).size(size).family(text(weight)).color(colour) }

/// A text that wraps in the width it is given.
pub fn tx(ui: &mut Ui, s: impl AsRef<str>, size: f32, weight: u16, colour: Color) -> Response { words::label(ui, s.as_ref(), size, weight, colour, false) }

/// A text on one line, cut with an ellipsis where it does not fit.
pub fn tx1(ui: &mut Ui, s: impl AsRef<str>, size: f32, weight: u16, colour: Color) -> Response { words::label(ui, s.as_ref(), size, weight, colour, true) }

/// A drawer's or a dialog's title.
pub fn h2(ui: &mut Ui, s: impl AsRef<str>) -> Response { tx(ui, s, 20.0, 600, ink()) }
/// Running text.
pub fn body(ui: &mut Ui, s: impl AsRef<str>) -> Response { tx(ui, s, 15.0, 400, ink()) }
/// Text that says less: under a title, beside a number.
pub fn small(ui: &mut Ui, s: impl AsRef<str>) -> Response { tx(ui, s, 13.0, 400, ink3()) }
/// The label over a block.
pub fn label(ui: &mut Ui, s: impl AsRef<str>) -> Response { tx(ui, s, 13.0, 600, ink3()) }

/// Things one under the other, `spacing` apart, as wide as what holds them.
pub fn column<R>(ui: &mut Ui, spacing: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = spacing;
        add(ui)
    }).inner
}

/// Things side by side, `spacing` apart, centred across.
pub fn row<R>(ui: &mut Ui, spacing: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = spacing;
        add(ui)
    }).inner
}

/// How round a card is, whatever it holds.
pub const CARD: u8 = 32;

/// A card: the one kind of box, for what a page is about (the case being trained, today's scramble).
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new().fill(sunken().into()).corner_radius(CARD).inner_margin(20).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    }).inner
}

/// A section of a page: its title in small muted type, what stands at its right, then its content.
pub fn sec<R>(ui: &mut Ui, title: impl Into<String>, right: Option<&mut dyn FnMut(&mut Ui)>, add: impl FnOnce(&mut Ui) -> R) -> R {
    let title = title.into();
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        egui::Sides::new().show(ui, |ui| tx1(ui, title, 13.0, 600, ink3()), |ui| if let Some(r) = right { r(ui) });
        add(ui)
    }).inner
}

/// A small muted text, at the right of a section's title.
pub fn aside(ui: &mut Ui, s: impl AsRef<str>) { tx1(ui, s, 13.0, 500, ink3()); }

/// What leads a line: drawn at a size.
pub type Lead<'a> = Box<dyn FnOnce(&mut Ui) + 'a>;

/// A line of a list, a card: what leads it, its title and what it says, a value, what stands at its right.
pub struct Line<'a> {
    lead: Option<Lead<'a>>,
    title: String,
    weight: u16,
    sub: Option<String>,
    value: Option<String>,
    right: Option<Lead<'a>>,
    on: bool,
    arrow: bool,
}

pub fn line<'a>(title: impl Into<String>) -> Line<'a> { Line { lead: None, title: title.into(), weight: 500, sub: None, value: None, right: None, on: false, arrow: true } }

/// A line whose title is an algorithm.
pub fn alg_line<'a>(alg: impl Into<String>) -> Line<'a> { Line { weight: 600, ..line(alg) } }

impl<'a> Line<'a> {
    pub fn lead(mut self, f: impl FnOnce(&mut Ui) + 'a) -> Self {
        self.lead = Some(Box::new(f));
        self
    }
    pub fn sub(mut self, s: impl Into<String>) -> Self {
        self.sub = Some(s.into());
        self
    }
    pub fn value(mut self, s: impl Into<String>) -> Self {
        self.value = Some(s.into());
        self
    }
    pub fn right(mut self, f: impl FnOnce(&mut Ui) + 'a) -> Self {
        self.right = Some(Box::new(f));
        self
    }
    /// Whether it can be pressed: an arrow at its right, and `show` says when it was.
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    /// One of many that are pressed: without the arrow that would say so of each, what it says on one line.
    pub fn plain(mut self) -> Self {
        (self.on, self.arrow) = (true, false);
        self
    }

    /// Draws the line, a card of its own; true if it was pressed.
    pub fn show(self, ui: &mut Ui) -> bool {
        // A line is at least 50 tall: one line of text gets more room around it than two.
        let pad = if self.sub.is_some() || self.lead.is_some() { 10.0 } else { 15.0 };
        let card = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 0.0));
        // Words keep clear of its round ends; a face or a button fits in them.
        let ends = [self.lead.is_some(), self.right.is_some() && !(self.on && self.arrow)].map(|round| if round { 12.0 } else { 18.0 });
        let width = card.width() - ends[0] - ends[1];
        let top = card.top();
        let id = ui.next_auto_id();
        let ground = ui.painter().add(egui::Shape::Noop);
        // Its three parts are measured the frame before, by what they hold: the words take what the lead and the
        // right leave, and each is centred down the row.
        let keys = [id.with("lead"), id.with("words"), id.with("right")];
        let [lead_s, words_s, right_s] = keys.map(|k| remembered(ui, k, None));
        let (arrow, plain) = (self.on && self.arrow, self.on && !self.arrow);
        let has_right = arrow || self.right.is_some() || self.value.is_some();
        let row_h = lead_s.y.max(words_s.y).max(right_s.y);
        // Out of sight, a line only keeps its place: as high as it was or, not seen yet, as the last of its kind.
        let kind = egui::Id::unique("line-height").with((self.lead.is_some(), self.sub.is_some()));
        let kept = if words_s.y > 0.0 { row_h } else { ui.data(|d| d.get_temp(kind)).unwrap_or(0.0) };
        let whole = Rect::from_min_size(card.min, vec2(card.width(), kept + 2.0 * pad));
        if kept > 0.0 && !ui.is_rect_visible(whole) {
            ui.add_space(pad);
            ui.allocate_exact_size(vec2(card.width(), kept), Sense::hover());
            ui.add_space(pad);
            // As many ids as its parts would take: those of what follows do not depend on what is seen.
            ui.skip_ahead_auto_ids(2 + usize::from(self.lead.is_some()) + usize::from(has_right));
            return false;
        }
        if words_s.y > 0.0 { ui.data_mut(|d| d.insert_temp(kind, row_h)); }
        // Under its parts, where they were the frame before: a button among them takes its own presses.
        let response = self.on.then(|| ui.interact(whole, id.with("line"), Sense::click()));
        let (row_h, mut tall) = (if words_s.y > 0.0 { row_h } else { kept }, 0.0f32);
        ui.add_space(pad);
        let (rect, _) = ui.allocate_exact_size(vec2(card.width(), row_h), Sense::hover());
        let rect = Rect::from_min_max(rect.min + vec2(ends[0], 0.0), rect.max - vec2(ends[1], 0.0));
        let cy = rect.center().y;
        let mut x = rect.left();
        if let Some(lead) = self.lead {
            let (_, used) = place(ui, Rect::from_min_size(egui::pos2(x, cy - lead_s.y / 2.0), vec2(width, lead_s.y.max(1.0))), Align::Min, |ui| ui.horizontal(lead));
            remembered(ui, keys[0], Some(used));
            tall = tall.max(used.y);
            x += lead_s.x + 12.0;
        }
        let right_x = if has_right { rect.right() - right_s.x } else { rect.right() + 12.0 };
        if has_right {
            let (_, used) = place(ui, Rect::from_min_size(egui::pos2(right_x, cy - right_s.y / 2.0), vec2(width, right_s.y.max(1.0))), Align::Min, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if let Some(v) = self.value { words::line(ui, &v, 14.0, 400, ink3()); }
                    if let Some(r) = self.right {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            r(ui)
                        });
                    }
                    if arrow { icon_label(ui, icon::CHEVRON_RIGHT, 14.0, ink3()); }
                })
            });
            remembered(ui, keys[2], Some(used));
            tall = tall.max(used.y);
        }
        let words = (right_x - 12.0 - x).max(40.0);
        let (_, used) = place(ui, Rect::from_min_size(egui::pos2(x, cy - words_s.y / 2.0), vec2(words, words_s.y.max(1.0))), Align::Min, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            tx(ui, self.title, 15.0, self.weight, ink());
            if let Some(s) = self.sub { if plain { tx1(ui, s, 13.0, 400, ink3()); } else { tx(ui, s, 13.0, 400, ink3()); } }
        });
        remembered(ui, keys[1], Some(vec2(words, used.y)));
        // The first of its kind tells the ones after it how tall they are: those out of sight are not laid out even once.
        if kept <= 0.0 { ui.data_mut(|d| d.insert_temp(kind, tall.max(used.y))); }
        // After the whole row, whichever of its parts was drawn last.
        ui.advance_cursor_after_rect(rect);
        ui.add_space(pad);
        // As much room under the words as over them: the gap to the next item is not the card's.
        let card = Rect::from_min_max(egui::pos2(card.left(), top), egui::pos2(card.right(), rect.bottom() + pad));
        let (mut h, mut p) = (0.0, 0.0);
        let pressed = response.is_some_and(|response| {
            (h, p) = press::springs(ui, response.id, response.hovered() && !crate::system::android(), response.is_pointer_button_down_on());
            response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        });
        // Under the content, drawn in the place kept for it.
        let fill = mix(sunken(), mix(track(), line2(), p), h.max(p) * 0.6);
        ui.painter().set(ground, egui::epaint::RectShape::filled(card, crate::surface::radius(crate::shape::round(card.height()).min(28.0)), fill));
        pressed
    }
}

/// Lines one under the other, each a card, 6 apart.
pub fn rows(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        add(ui);
    });
}

/// An icon of Lucide's font, as a label.
pub fn icon_label(ui: &mut Ui, g: char, size: f32, colour: Color) -> Response {
    let galley = words::icon(ui.ctx(), g, size);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    press::paint_icon(ui.painter(), rect.center(), galley, colour);
    response
}

/// Figures in pebbles `tall`, `per` across; the last line's as wide as they come.
pub fn figures(ui: &mut Ui, list: &[(String, String)], per: usize, tall: f32) {
    let gap = if phone() { 6.0 } else { 8.0 };
    column(ui, gap, |ui| for line in list.chunks(per) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), tall), Sense::hover());
        let w = (rect.width() - gap * (line.len() - 1) as f32) / line.len() as f32;
        let at = |i: usize| Rect::from_min_size(rect.min + vec2((w + gap) * i as f32, 0.0), vec2(w, tall));
        // All of a line as large as the longest lets it.
        let size = line.iter().map(|x| figure_size(ui, at(0), &x.1)).fold(f32::INFINITY, f32::min);
        for (i, (name, value)) in line.iter().enumerate() { figure_of(ui, at(i), name, value, size, 1.0) }
    });
}

/// Numbers three across, each in its pebble.
pub fn stats(ui: &mut Ui, list: Vec<(String, String)>) { figures(ui, &list, 3, 68.0) }

/// The room around what scrolls in a second column, which lies on the ground as the first: its bar's at the right.
pub const PANE: Margin = Margin { top: 10, right: 10, bottom: 24, left: 0 };

/// A page in two columns on the desktop, the second 400 wide; one after the other on a phone.
/// Both are handed `state` (where they push what was pressed).
pub fn cols<S: ?Sized>(ui: &mut Ui, phone: bool, id: &str, state: &mut S, main: impl FnOnce(&mut Ui, &mut S), side: impl FnOnce(&mut Ui, &mut S)) { split(ui, phone, id, 400.0, state, main, side) }

/// Two columns on the desktop, the second `side` wide (half the room when 0).
pub fn split<S: ?Sized>(ui: &mut Ui, phone: bool, id: &str, side_width: f32, state: &mut S, main: impl FnOnce(&mut Ui, &mut S), side: impl FnOnce(&mut Ui, &mut S)) {
    if phone {
        // Its bar in the page's margin.
        wide_scroll(ui, id, |ui| inset(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 32.0;
            main(ui, state);
            side(ui, state);
            ui.add_space(0.0);
        }));
        return;
    }
    let full = ui.available_rect_before_wrap();
    let side_width = if side_width > 0.0 { side_width } else { (full.width() - 40.0) / 2.0 };
    let pane = Rect::from_min_max(egui::pos2(full.right() - side_width, full.top()), full.max);
    let left = Rect::from_min_max(full.min, egui::pos2(pane.left() - 40.0, full.bottom()));
    ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
        scroll(ui, &format!("{id}-main"), |ui| {
            Frame::new().inner_margin(PANE).show(ui, |ui| {
                ui.set_width(ui.available_width());
                main(ui, state)
            });
        });
    });
    ui.scope_builder(egui::UiBuilder::new().max_rect(pane.shrink2(vec2(0.0, 0.0))), |ui| {
        scroll(ui, &format!("{id}-side"), |ui| {
            Frame::new().inner_margin(PANE).show(ui, |ui| {
                ui.set_width(ui.available_width());
                side(ui, state)
            });
        });
    });
    ui.allocate_rect(full, Sense::hover());
}

/// A plain button of the app: 40 tall, or 32 when `small`.
pub fn button(look: Look, glyph: Option<char>, label: impl Into<String>, small: bool) -> press::Press {
    let colour = match look {
        Look::Primary => on_acc(),
        Look::Danger => bad(),
        Look::Alarm => Color::WHITE,
        Look::Tonal => acc_ink(),
        _ => ink(),
    };
    let mut bits = vec![];
    if let Some(g) = glyph { bits.push(Bit::Icon(g, 15.0, colour)) }
    bits.push(Bit::Text(label.into(), if small { 13.0 } else { 14.0 }, 600, colour));
    press(look, bits).height(if small { 32.0 } else { 40.0 }).padding(if small { 12.0 } else { 16.0 }, 0.0)
}

/// A medal: gold, silver, bronze, or not yet won.
pub fn medal(ui: &mut Ui, tier: Option<&str>) -> Response {
    let (bg, fg) = match tier {
        Some("gold") => (Color::from_rgb8(0xe2, 0xb5, 0x4a), Color::from_rgb8(0x2a, 0x1c, 0x00)),
        Some("silver") => (Color::from_rgb8(0xbf, 0xc4, 0xce), Color::from_rgb8(0x1d, 0x22, 0x30)),
        Some("bronze") => (Color::from_rgb8(0xc0, 0x8a, 0x62), Color::from_rgb8(0x2a, 0x14, 0x05)),
        _ => (track(), ink3()),
    };
    disc(ui, 36.0, bg, |p, r| icon_at(p, r.center(), icon::STAR, 16.0, fg))
}

/// A round (or rounded, `square`) tile of `size`, its fill, what is drawn in it.
pub fn disc(ui: &mut Ui, size: f32, bg: Color, draw: impl FnOnce(&egui::Painter, Rect)) -> Response { tile(ui, size, size / 2.0, bg, draw) }

pub fn tile(ui: &mut Ui, size: f32, r: f32, bg: Color, draw: impl FnOnce(&egui::Painter, Rect)) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    fill_rect(ui.painter(), rect, r, bg);
    draw(ui.painter(), rect);
    response
}

/// An icon centred at a point.
/// A value that follows `target` on a spring egui keeps under `id`, from `from` the first time it is asked for;
/// `None` leaves it going where it went. Asks for frames while it moves.
#[track_caller]
pub fn glide(ctx: &egui::Context, id: egui::Id, from: f32, target: Option<f32>, make: fn(f32) -> crate::spring::Spring) -> f32 {
    let dt = ctx.input(|i| i.stable_dt).min(1.0 / 20.0);
    let (v, moving) = ctx.data_mut(|d| {
        let s = d.get_temp_mut_or_insert_with(id, || make(from));
        if let Some(t) = target { s.to(t) }
        let moving = s.step(dt);
        (s.value, moving)
    });
    if moving { ctx.request_repaint() }
    v
}

/// What a place says as it changes: what it was goes, then what it is comes. What to write there now, and how much of it
/// shows. It changes when `key` does; `now` alone (a count) is written at once, as is what was not there the frame before,
/// or another language.
pub fn changed<K: PartialEq + Clone + Send + Sync + 'static, T: Clone + Send + Sync + 'static>(ctx: &egui::Context, id: egui::Id, key: K, now: T) -> (T, f32) { relay(ctx, id, key, now, false) }

/// `changed`, of which nothing is seen `at_once`: a solve runs, or the page is not back from one.
pub fn relay<K: PartialEq + Clone + Send + Sync + 'static, T: Clone + Send + Sync + 'static>(ctx: &egui::Context, id: egui::Id, key: K, now: T, at_once: bool) -> (T, f32) {
    let (dt, frame, fresh, tongue) = (ctx.input(|i| i.stable_dt), ctx.cumulative_frame_nr(), at_once || crate::turn::arrives(), qbix_core::i18n::language());
    let (said, k, moving) = ctx.data_mut(|d| {
        let s = d.get_temp_mut_or_insert_with(id, || (key.clone(), now.clone(), crate::spring::Spring::quick(1.0), frame, tongue));
        if fresh || frame > s.3 + 1 || s.4 != tongue { *s = (key.clone(), now.clone(), crate::spring::Spring::quick(1.0), frame, tongue) }
        if s.0 == key { s.1 = now.clone() }
        s.2.to(if s.0 == key { 1.0 } else { 0.0 });
        // A frame laid out twice is one moment.
        if frame > s.3 { s.2.step(dt); }
        s.3 = frame;
        if s.0 != key && s.2.value < 0.03 { (s.0, s.1) = (key, now) }
        (s.1.clone(), s.2.value.clamp(0.0, 1.0), !s.2.settled() || s.2.target == 0.0)
    });
    if moving { ctx.request_repaint() }
    (said, k)
}

/// Confetti thrown up from `from`, `t` seconds after, in the accent and the app's hues: they fly, slow, fall
/// fluttering and fade. `scale` shrinks the throw on a small screen.
pub fn confetti(ctx: &egui::Context, from: Rect, t: f32, scale: f32) {
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("confetti")));
    let colours = [acc(), hue(1), hue(2), hue(3), hue(5), hue(6)];
    let left = 1.0 - ((t - 1.7) / 0.7).clamp(0.0, 1.0);
    if left <= 0.0 { return }
    let (drag, gravity) = (1.8, 1000.0 * scale);
    // How far a throw has gone against the air, per unit of its speed.
    let gone = (1.0 - (-drag * t).exp()) / drag;
    for i in 0..60u32 {
        // Each piece its own throw, the same at every frame: a hash of its number.
        let r = |k: u32| (i.wrapping_add(1).wrapping_mul(2_654_435_761) ^ k.wrapping_mul(2_246_822_519)).wrapping_mul(3_266_489_917) as f32 / u32::MAX as f32;
        let angle = -std::f32::consts::FRAC_PI_2 + (r(1) - 0.5) * 2.2;
        let speed = (420.0 + 680.0 * r(2)) * scale;
        let start = egui::pos2(from.left() + r(8) * from.width(), from.center().y);
        let at = start + vec2(angle.cos() * speed * gone, angle.sin() * speed * gone + gravity / drag * (t - gone));
        let (sin, cos) = ((r(3) - 0.5) * 12.0 * t + r(4) * 6.3).sin_cos();
        let (w, h) = ((7.0 + 5.0 * r(5)) * scale, (4.0 + 2.0 * r(9)) * scale);
        // Turning over as it falls: its width comes and goes.
        let flutter = (t * (5.0 + 6.0 * r(6)) + r(7) * 6.3).cos().abs().max(0.2);
        let corner = |x: f32, y: f32| {
            let (x, y) = (x * w * 0.5 * flutter, y * h * 0.5);
            egui::pos2(at.x + x * cos - y * sin, at.y + x * sin + y * cos)
        };
        let shape = vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
        painter.add(egui::Shape::convex_polygon(shape, egui::Color32::from(fade(colours[i as usize % colours.len()], left)), Stroke::NONE));
    }
}

/// A case's name, its line's middle at `at`, a tick after it once the case is learned, which comes and goes as it is.
pub fn case_name(ui: &Ui, case: &str, at: egui::Pos2, name: &str, width: f32, learned: bool) { case_lines(ui, case, at, name, width, 1, learned) }

/// The same, a long name going on under its first line, whose middle is at `at`: `rows` lines at most.
pub fn case_lines(ui: &Ui, case: &str, at: egui::Pos2, name: &str, width: f32, rows: usize, learned: bool) {
    const TICK: f32 = 14.0;
    let on = if learned { 1.0 } else { 0.0 };
    let k = glide(ui.ctx(), egui::Id::unique(("learned", case)), on, Some(on), |v| crate::spring::Spring::with(v, 420.0, 0.62)).clamp(0.0, 1.15);
    // Over one line, its lines are centred: what `words` keeps begins at the left.
    let g = if rows > 1 {
        let mut job = egui::text::LayoutJob::simple(name.into(), egui::FontId::new(14.0, text(600)), egui::Color32::PLACEHOLDER, width - 14.0);
        (job.wrap.max_rows, job.halign) = (rows, egui::Align::Center);
        ui.fonts_mut(|f| f.layout_job(job))
    } else {
        words::laid(ui.ctx(), name, 14.0, 600, Fit::Single(width - 14.0))
    };
    let line = g.rows.first().map_or(0.0, |r| r.height());
    // The two together in the middle; where they have no room side by side, it stands under the name's last line.
    let beside = g.rows.len() == 1 && g.size().x + TICK + 4.0 <= width;
    let x = at.x - if beside { (TICK + 4.0) / 2.0 * k.min(1.0) } else { 0.0 };
    let whole = Rect::from_min_size(egui::pos2(x - g.size().x / 2.0, at.y - line / 2.0), g.size());
    words::paint(ui.painter(), egui::pos2(whole.left() - g.rect.left(), whole.top()), g, mix(ink2(), ink(), k.min(1.0)));
    if k > 0.01 {
        let tick = if beside { egui::pos2(whole.right() + 4.0 + TICK / 2.0, whole.center().y) } else { egui::pos2(at.x + width / 2.0 - TICK / 2.0, at.y - line - 4.0) };
        icon_at(ui.painter(), tick, icon::CHECK, TICK * k, fade(ok(), k));
    }
}

pub fn icon_at(painter: &egui::Painter, at: egui::Pos2, g: char, size: f32, colour: Color) {
    press::paint_icon(painter, at, words::icon(painter.ctx(), g, size), colour);
}

/// A plain button at work: its icon turns on itself, and it says what it does until it is done.
pub fn at_work(ui: &Ui, g: char, label: impl Into<String>) -> press::Press {
    ui.ctx().request_repaint();
    let turn = (ui.input(|i| i.time) % 1.0) as f32 * std::f32::consts::TAU;
    let icon = Bit::Paint(Vec2::splat(15.0), Box::new(move |p, r| press::paint_turned(p, r.center(), words::icon(p.ctx(), g, 15.0), ink2(), turn)));
    press(Look::Soft, vec![icon, Bit::Text(label.into(), 14.0, 600, ink2())]).height(40.0).padding(16.0, 0.0)
}

/// A line of text to type in, in the app's style.
pub fn field(ui: &mut Ui, placeholder: &str, value: &mut String) -> Response { field_of(ui, placeholder, value, 15.0, Margin::symmetric(12, 10)) }

/// A field that an icon says the use of.
pub fn icon_field(ui: &mut Ui, g: char, placeholder: &str, value: &mut String) -> Response {
    let r = field_of(ui, placeholder, value, 15.0, Margin { left: 40, right: 12, top: 10, bottom: 10 });
    icon_at(ui.painter(), egui::pos2(r.rect.left() - 20.0, r.rect.center().y), g, 16.0, if lies_on_block() { ink2() } else { ink3() });
    r
}

/// A field in large type, for a time typed.
pub fn big_field(ui: &mut Ui, placeholder: &str, value: &mut String, size: f32) -> Response { field_of(ui, placeholder, value, size, Margin::symmetric(16, 14)) }

pub fn field_of(ui: &mut Ui, placeholder: &str, value: &mut String, size: f32, margin: Margin) -> Response {
    let id = ui.next_auto_id().with("field");
    let focused = ui.memory(|m| m.has_focus(id));
    // egui lays out what is in a field by itself; what is being typed is nobody's to keep.
    if !focused { crate::letters::used(value, size, 400) }
    let k = glide(ui.ctx(), id.with("focus"), 0.0, Some(focused as u8 as f32), crate::spring::Spring::quick).clamp(0.0, 1.0);
    Frame::new().fill(sunken().into()).corner_radius((size * 0.65 + margin.topf()).min(30.0)).stroke(Stroke::new(1.0 + 0.5 * k, mix(crate::theme::line(), acc(), k))).inner_margin(margin).show(ui, |ui| {
        let r = ui.add(egui::TextEdit::singleline(value).id(id).font(egui::FontId::new(size, text(400))).text_color(ink().into()).frame(egui::Frame::NONE).desired_width(f32::INFINITY));
        // What it is for, in the colour it is given: egui would wash its own out.
        if value.is_empty() { press::label_at(ui.painter(), r.rect.left_center(), egui::Align2::LEFT_CENTER, placeholder, size, 400, if lies_on_block() { ink2() } else { ink3() }); }
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, placeholder));
        r
    }).inner
}

/// A time laid out character by character, close together: its width, each character and where it stands. Running
/// (`even` 1), every digit takes the widest one's place, so that the time does not tremble.
fn spaced(ui: &Ui, s: &str, size: f32, even: f32) -> (f32, Vec<(f32, std::sync::Arc<egui::Galley>)>) {
    let (width, places) = places(ui, s, size, even);
    (width, s.chars().zip(places).map(|(c, x)| (x, digit(ui, c, size))).collect())
}

fn digit(ui: &Ui, c: char, size: f32) -> std::sync::Arc<egui::Galley> { words::laid(ui.ctx(), c.encode_utf8(&mut [0; 4]), size, 600, Fit::Line) }

/// Where each character stands and how wide they are together, from the font alone: no picture is made of any.
fn places(ui: &Ui, s: &str, size: f32, even: f32) -> (f32, Vec<f32>) {
    let font = egui::FontId::new(size, text(600));
    let width = |c: char| ui.fonts_mut(|f| f.glyph_width(&font, c));
    let wide = if even > 0.0 { ('0'..='9').map(width).fold(0.0, f32::max) } else { 0.0 };
    let (mut x, mut out) = (0.0, vec![]);
    for c in s.chars() {
        let own = width(c);
        let w = if c.is_ascii_digit() { own + (wide - own).max(0.0) * even } else { own };
        out.push(x + (w - own) / 2.0);
        x += w - size * 0.045;
    }
    (x + size * 0.045, out)
}

/// How many pixels a point has where the eye finds none of them any more: a phone's screen, a 4K monitor.
pub const FINE: f32 = 2.0;
pub fn fine(ctx: &egui::Context) -> bool { ctx.pixels_per_point() >= FINE }

/// Makes the pictures of the digits of these sizes, one a frame, while the page stands: a time then runs without one to make.
pub fn digits_ready(ui: &Ui, sizes: [f32; 2]) {
    const ALL: &str = "0123456789.:";
    let id = egui::Id::unique("digits-ready");
    let (of, next) = ui.data(|d| d.get_temp::<([f32; 2], usize)>(id)).unwrap_or_default();
    let next = if of == sizes { next } else { 0 };
    // A window being resized has a new size every frame: they are made once it stands.
    if of == sizes && let Some(c) = ALL.chars().nth(next / 2) { digit(ui, c, sizes[next % 2]); }
    if next < 2 * ALL.len() {
        ui.data_mut(|d| d.insert_temp(id, (sizes, next + usize::from(of == sizes))));
        ui.ctx().request_repaint();
    }
}

/// The room a first digit keeps at its left: large digits stand where their ink begins, under what is over them. Not
/// while they run, where each would move the others.
fn bearing(glyphs: &[(f32, std::sync::Arc<egui::Galley>)], even: f32) -> f32 { (1.0 - even) * glyphs.first().and_then(|(_, g)| g.rows.first()?.row.glyphs.first().map(|g| g.uv_rect.offset.x)).unwrap_or(0.0) }

pub fn digits_width(ui: &Ui, s: &str, size: f32, running: bool) -> f32 { digits_width_even(ui, s, size, running as u8 as f32) }
pub fn digits_width_even(ui: &Ui, s: &str, size: f32, even: f32) -> f32 { places(ui, s, size, even).0 }

/// The colour of a time that is less, as much or more than the one before.
pub fn change_colour(order: std::cmp::Ordering) -> fn() -> Color { match order { std::cmp::Ordering::Less => ok, std::cmp::Ordering::Equal => ink3, std::cmp::Ordering::Greater => bad } }

/// A time in large digits, its left and its middle at `at`, whatever the page's colour covers of it: over the edge in
/// the ground's ink, under it in the colour's (`colour` is asked on each side).
pub fn digits(ui: &Ui, at: egui::Pos2, s: &str, size: f32, running: bool, colour: impl Fn() -> Color) { digits_from(ui, at, s, size, 1.0, running as u8 as f32, colour) }

/// The digits of a size drawn at another, `scale` times as large: a picture is kept of every digit at every size, and a
/// time that grows would have each of its frames make new ones, until the texture that holds them all is full.
pub fn digits_from(ui: &Ui, at: egui::Pos2, s: &str, size: f32, scale: f32, even: f32, colour: impl Fn() -> Color) {
    let glyphs = spaced(ui, s, size, even).1;
    let at = at - vec2(bearing(&glyphs, even) * scale, 0.0);
    let shapes: Vec<_> = glyphs.into_iter().map(|(x, g)| {
        let from = egui::pos2(x, -g.size().y / 2.0);
        let mut shape = egui::epaint::TextShape::new(if scale == 1.0 { at + from.to_vec2() } else { from }, g, egui::Color32::PLACEHOLDER);
        if scale != 1.0 { shape.transform(egui::emath::TSTransform::new(at.to_vec2(), scale)) }
        shape
    }).collect();
    crate::block::split(&crate::block::painter(ui), |p| {
        for shape in &shapes { p.add(shape.clone().with_override_text_color(colour().into())); }
    });
}

/// A time in large digits, of one colour, where nothing crosses it: in a sheet, in a scroll.
pub fn digits_on(ui: &Ui, at: egui::Pos2, s: &str, size: f32, colour: Color) {
    let glyphs = spaced(ui, s, size, 0.0).1;
    let at = at - vec2(bearing(&glyphs, 0.0), 0.0);
    for (x, g) in glyphs { words::paint(ui.painter(), egui::pos2(at.x + x, at.y - g.size().y / 2.0), g, colour) }
}

/// What a page says when it has nothing to show yet: a title and a line, no picture.
pub fn empty(ui: &mut Ui, title: impl AsRef<str>, sub: impl Into<String>) {
    let sub = sub.into();
    ui.vertical_centered(|ui| {
        let most = ui.available_width().min(380.0);
        ui.set_max_width(most);
        ui.spacing_mut().item_spacing.y = 4.0;
        tx(ui, title, 17.0, 600, ink());
        // As narrow as its lines let it be: the last one is not left with a word alone.
        let lines = |w: f32| press::galley(ui, sub.clone(), 14.0, 400, ink3(), w).rows.len();
        let (n, narrower) = (lines(most), |steps: usize| most - 16.0 * steps as f32);
        let (mut fits, mut steps) = (0, if n > 1 { ((most - 136.0) / 16.0).ceil().max(0.0) as usize } else { 0 });
        while fits < steps {
            let half = (fits + steps).div_ceil(2);
            if lines(narrower(half)) == n { fits = half } else { steps = half - 1 }
        }
        ui.allocate_ui(vec2(narrower(fits), 0.0), |ui| ui.add(egui::Label::new(rich(sub, 14.0, 400, ink3())).wrap().halign(Align::Center).selectable(false)));
    });
}

/// A round avatar: a name's initials, in one of seven hues chosen by the name.
pub fn avatar(ui: &mut Ui, name: &str, size: f32) -> Response { disc(ui, size, Color::TRANSPARENT, |p, r| seal(p, r, size / 2.0, name)) }

/// Those initials drawn in `r`, its corners `round`: a person's are a disc.
pub fn seal(p: &egui::Painter, r: Rect, round: f32, name: &str) {
    let initials: String = name.split(|c: char| c == ' ' || c == '_').filter_map(|w| w.chars().next()).take(2).flat_map(char::to_uppercase).collect();
    let h = hue(name.bytes().map(usize::from).sum());
    crate::surface::fill(p, r, round, mix(sunken(), h, 0.22));
    press::label_at(p, r.center(), egui::Align2::CENTER_CENTER, if initials.is_empty() { "?".into() } else { initials }, r.width() * 0.36, 600, mix(h, ink(), 0.2));
}

/// A card to press at `r`, flat as a line of a list is, for what is then drawn on it.
pub fn plot(ui: &Ui, r: Rect, id: impl std::hash::Hash + std::fmt::Debug, name: &str) -> Response {
    let response = ui.interact(r, egui::Id::unique(("plot", id)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let (h, p) = press::springs(ui, response.id, response.hovered() && !crate::system::android() || response.has_focus(), response.is_pointer_button_down_on());
    crate::surface::fill(ui.painter(), r, crate::shape::round(r.height().min(r.width())).min(28.0), mix(sunken(), mix(track(), line2(), p), h.max(p) * 0.6));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The page's pages, as a segmented control: the chosen one raised on its thumb. The index pressed, if one was.
pub fn segments(ui: &mut Ui, items: &[(String, bool)]) -> Option<usize> { segments_of(ui, items, false) }

/// Whether segments have room for their names, at the smallest they are written.
pub fn segments_fit(ui: &Ui, items: &[(String, bool)], room: f32) -> bool { items.iter().map(|(name, _)| press::width(ui, name, 11.0, 600) + 14.0 + 2.0).sum::<f32>() + 6.0 <= room }

/// What the chosen segment stands on: its place from the track's left and its width, a spring each, in a track that wide.
#[derive(Clone, Copy)]
struct Thumb {
    left: crate::spring::Spring,
    wide: crate::spring::Spring,
    room: f32,
    /// The finger that takes it, and where it was as that began to go to a side.
    taken: Option<(Along, Option<f32>)>,
}

/// A finger that takes something of the page along to a side: where it came down, where it is, its speed.
#[derive(Clone, Copy)]
pub struct Along {
    from: egui::Pos2,
    x: f32,
    speed: f32,
    /// It is known to go to a side.
    goes: bool,
}

/// Where such a finger has gone in a frame.
pub enum Went {
    /// Not known yet.
    Nowhere,
    /// That far to the right, held.
    By(f32),
    /// Let go that far, at that speed.
    Off { by: f32, speed: f32 },
    /// Up, or down the page, or taken by the system: it is not for this.
    Away,
}

impl Along {
    /// A finger that comes down on one of `answers`.
    pub fn begun(ui: &Ui, answers: &[Response]) -> Option<Self> {
        let from = ui.input(|i| i.pointer.press_origin().filter(|_| i.pointer.primary_pressed()))?;
        (touched(ui) && answers.iter().any(Response::is_pointer_button_down_on)).then_some(Self { from, x: from.x, speed: 0.0, goes: false })
    }

    /// Where it is now: the page does not go with it meanwhile.
    pub fn follow(&mut self, ui: &Ui) -> Went {
        grips(ui.ctx());
        let (down, finger, lost, dt) = ui.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos(), i.events.iter().any(|e| matches!(e, egui::Event::Touch { phase: egui::TouchPhase::Cancel, .. })), i.stable_dt.min(1.0 / 20.0)));
        if let Some(p) = finger.filter(|_| down) {
            self.speed += ((p.x - self.x) / dt.max(0.001) - self.speed) * 0.5;
            self.x = p.x;
            let by = p - self.from;
            if !self.goes && by.length() > 8.0 {
                if by.y.abs() > by.x.abs() { return Went::Away }
                (self.from, self.goes) = (p, true);
            }
        }
        match (down, self.goes) {
            _ if lost => Went::Away,
            (true, false) => Went::Nowhere,
            (false, false) => Went::Away,
            (true, true) => Went::By(self.x - self.from.x),
            (false, true) => Went::Off { by: self.x - self.from.x, speed: self.speed },
        }
    }
}

impl Thumb {
    /// Goes with the finger to a side, from where it is. Let go, answers which of `places` (left and width of each) it is
    /// for: the one it is over, or a third of the way to.
    fn follow(&mut self, ui: &Ui, places: &[(f32, f32)], chosen: usize) -> Option<usize> {
        let (mut along, at) = self.taken?;
        let (at, last) = (at.unwrap_or(self.left.value), places.last()?.0);
        let went = along.follow(ui);
        self.taken = match went { Went::Nowhere => Some((along, None)), Went::By(_) => Some((along, Some(at))), _ => None };
        match went {
            Went::By(by) => {
                let to = (at + by).clamp(0.0, last);
                self.left.set(to);
                // As wide as what it is between.
                if let Some(w) = places.windows(2).find(|w| to <= w[1].0) { self.wide.to(egui::lerp(w[0].1..=w[1].1, (to - w[0].0) / (w[1].0 - w[0].0))) }
                None
            }
            Went::Off { by, speed } => {
                let near = (at + by).clamp(0.0, last) + by * 0.5;
                let i = (0..places.len()).min_by(|a, b| (places[*a].0 - near).abs().total_cmp(&(places[*b].0 - near).abs()))?;
                self.left.fling(places[i].0, speed.clamp(-2000.0, 2000.0));
                self.wide.to(places[i].1);
                (i != chosen).then_some(i)
            }
            _ => None,
        }
    }
}

/// Segments sharing the width they are given (`fill`), or as wide as their names, closer and smaller where there is no
/// room for that. The chosen one stands on a thumb that slides to the next one chosen, or goes there under a finger; the
/// pointer over another only lightens its name.
pub fn segments_of(ui: &mut Ui, items: &[(String, bool)], fill: bool) -> Option<usize> {
    // The track's room around its segments is part of its height: 44 on a phone, 40 on the desktop.
    let h = if phone() { 36.0 } else { 32.0 };
    let gap = 2.0;
    let gaps = gap * items.len().saturating_sub(1) as f32;
    // What their names take, and what is left around each.
    let names: f32 = items.iter().map(|(name, _)| press::width(ui, name, 14.0, 600)).sum();
    let (n, room) = (items.len().max(1) as f32, ui.available_width() - 8.0 - gaps);
    let pad = if fill { 6.0 } else { ((room - names) / (2.0 * n)).clamp(7.0, 18.0) };
    // Sharing a width, the names are made smaller until the longest fits its segment.
    let size = if fill {
        let room = (ui.available_width() - 8.0 - gaps) / items.len().max(1) as f32 - 12.0;
        let widest = items.iter().map(|(name, _)| press::width(ui, name, 14.0, 600)).fold(0.0, f32::max);
        if widest > room { (14.0 * room / widest).max(11.0) } else { 14.0 }
    } else {
        (14.0 * (room - 14.0 * n) / names.max(1.0)).clamp(11.0, 14.0)
    };
    // Each segment as wide as its name in bold, chosen or not: the track keeps its width from one choice to the next,
    // and the thumb slides rather than jump.
    let widths: Vec<f32> = items.iter().map(|(name, _)| press::width(ui, name, size, 600)).collect();
    let width = if fill { ui.available_width() } else { widths.iter().map(|w| w + 2.0 * pad).sum::<f32>() + gaps + 8.0 };
    let (track_rect, _) = ui.allocate_exact_size(vec2(width, h + 8.0), Sense::hover());
    let inner = track_rect.shrink(4.0);
    let mut x = inner.left();
    let rects: Vec<Rect> = widths.iter().map(|g| {
        let w = if fill { (inner.width() - gaps) / items.len().max(1) as f32 } else { g + 2.0 * pad };
        let r = Rect::from_min_size(egui::pos2(x, inner.top()), vec2(w, h));
        x += w + gap;
        r
    }).collect();
    crate::shape::pebble(ui.painter(), track_rect, track());
    let id = ui.make_persistent_id(("segments", items.iter().map(|i| i.0.as_str()).collect::<Vec<_>>()));
    let answers: Vec<Response> = rects.iter().enumerate().map(|(i, r)| ui.interact(*r, id.with(i), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand)).collect();
    let (mut pressed, mut under) = (answers.iter().position(Response::clicked), Rect::NOTHING);
    if let Some(chosen) = items.iter().position(|i| i.1) {
        // Where the thumb is, set at once when the track itself changes width (a window resized), so that only a new choice
        // moves it.
        let places: Vec<(f32, f32)> = rects.iter().map(|r| (r.left() - inner.left(), r.width())).collect();
        let (left, wide) = places[chosen];
        let dt = ui.input(|i| i.stable_dt.min(1.0 / 20.0));
        let new = Thumb { left: crate::spring::Spring::smooth(left), wide: crate::spring::Spring::smooth(wide), room: inner.width(), taken: None };
        let mut thumb = ui.data(|d| d.get_temp::<Thumb>(id)).filter(|t| t.room == inner.width()).unwrap_or(new);
        thumb.left.to(left);
        thumb.wide.to(wide);
        if let Some(finger) = Along::begun(ui, &answers) { thumb.taken = Some((finger, None)) }
        pressed = pressed.or(thumb.follow(ui, &places, chosen));
        if thumb.left.step(dt) | thumb.wide.step(dt) { ui.ctx().request_repaint() }
        ui.data_mut(|d| d.insert_temp(id, thumb));
        under = Rect::from_min_size(egui::pos2(inner.left() + thumb.left.value, inner.top()), vec2(thumb.wide.value, h));
        let corner = h / 2.0;
        ui.painter().add(egui::epaint::Shadow { offset: [0, 1], blur: 2, spread: 0, color: fade(shade(), 0.2).into() }.as_shape(under, crate::surface::radius(corner)));
        crate::surface::fill(ui.painter(), under, corner, raised());
    }
    for (((name, _), r), response) in items.iter().zip(&rects).zip(answers) {
        let (over, _) = crate::press::springs(ui, response.id, response.hovered() && !crate::system::android(), false);
        // Its name thickens as the thumb comes, and thins as it leaves.
        let k = (under.intersect(*r).width() / r.width()).clamp(0.0, 1.0);
        let colour = mix(ink3(), ink(), k.max(over * 0.7));
        for (weight, share) in [(500, 1.0 - k), (600, k)] {
            if share < 0.01 { continue }
            let g = words::laid(ui.ctx(), name, size, weight, Fit::Line);
            words::paint(ui.painter(), r.center() - g.size() / 2.0, g, fade(colour, share));
        }
    }
    pressed
}

static PHONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Whether the window is a phone's: the pieces that differ there read it rather than take it from every caller.
pub fn phone() -> bool { PHONE.load(std::sync::atomic::Ordering::Relaxed) }
pub fn set_phone(on: bool) { PHONE.store(on, std::sync::atomic::Ordering::Relaxed) }

/// Whether a finger presses, however wide the window is: a phone, a tablet, a computer whose screen was touched.
pub fn touched(ui: &Ui) -> bool { crate::system::android() || cfg!(target_os = "ios") || ui.input(|i| i.has_touch_screen()) }
/// What says how to time a solve, by what presses: a finger, or a key.
pub fn pad_hint(ui: &Ui, phase: Phase) -> String {
    t(match (phase, touched(ui)) {
        (Phase::Holding, _) => "Keep holding…",
        (Phase::Ready, _) => "Release to start",
        (Phase::Running, true) => "Tap to stop",
        (Phase::Running, false) => "Any key to stop",
        (_, true) => "Hold, then release to start",
        (_, false) => "Hold Space, release to start",
    })
}
/// A tool of the page's bar: a quiet icon on the desktop, a filled square under the thumb on a phone.
pub fn tool_look() -> Look { if phone() { Look::Soft } else { Look::Ghost } }
pub fn tool_size() -> f32 { if phone() { 44.0 } else if crate::system::android() { 40.0 } else { 36.0 } }

/// A hairline across.
pub fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, crate::theme::line());
}

/// Whether a figure's pebble is a large one, and the room at its sides.
fn figure_pad(r: Rect) -> (bool, f32) { if r.height() >= 84.0 && r.width() >= 170.0 { (true, 16.0 + r.height() * 0.14) } else { (false, 10.0) } }

/// How large a figure is written in the pebble `r`: smaller where a long one would not hold.
fn figure_size(ui: &Ui, r: Rect, value: &str) -> f32 {
    let (large, pad) = figure_pad(r);
    let size = (r.height() * if large { 0.36 } else { 0.33 }).clamp(17.0, 46.0);
    size * ((r.width() - 2.0 * pad) / press::width(ui, value, size, 600).max(1.0)).min(1.0)
}

/// A figure in a pebble, its name over it: in the middle of a small one, from the left of a large one.
pub fn figure(ui: &Ui, r: Rect, name: &str, value: &str, seen: f32) { figure_of(ui, r, name, value, figure_size(ui, r, value), seen) }

fn figure_of(ui: &Ui, r: Rect, name: &str, value: &str, size: f32, seen: f32) {
    crate::shape::pebble(ui.painter(), r, track());
    let (large, pad) = figure_pad(r);
    let small = (size * 0.4).clamp(12.5, 17.0);
    let (x, side) = if large { (r.left() + pad, egui::Align2::LEFT_CENTER) } else { (r.center().x, egui::Align2::CENTER_CENTER) };
    press::label_at(ui.painter(), egui::pos2(x, r.center().y - size * 0.56), side, name, small, 500, ink3());
    press::label_at(ui.painter(), egui::pos2(x, r.center().y + small * 0.62), side, value, size, 600, fade(ink(), seen));
}

/// A horizontal bar filled to `ratio`.
pub fn bar(ui: &mut Ui, ratio: f32, colour: Color, height: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    fill_rect(ui.painter(), rect, height, track());
    let r = ratio.clamp(0.0, 1.0);
    let key = response.id.with("bar");
    if crate::turn::arrives() { ui.data_mut(|d| { d.remove::<crate::spring::Spring>(key); }) }
    let r = glide(ui.ctx(), key, r, Some(r), crate::spring::Spring::smooth).clamp(0.0, 1.0);
    if r > 0.0 { fill_rect(ui.painter(), Rect::from_min_size(rect.min, vec2(rect.width() * r, height)), height, colour) }
    response
}

/// A vertical scroll in the app's style: a slim bar that shows only while it is used. Flung, it carries on and slows
/// down: egui does it for a finger, `coast` for a touchpad (whose system sends no momentum of its own, but on a Mac).
pub fn scroll<R>(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui) -> R) -> R { scroll_of(ui, id, false, add) }

/// A scroll as tall as what it holds, up to `max`.
pub fn scroll_upto<R>(ui: &mut Ui, id: &str, max: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let spare = SPARE.get();
    let r = area(ui, id, beside(), egui::ScrollArea::vertical().max_height(max).auto_shrink([false, true]), add);
    SPARE.set(spare);
    r
}

thread_local! {
    /// How much of the room given to what was drawn last, which takes all of it, it had no use for; how much it lacked,
    /// under nothing.
    static SPARE: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// Draws `f`, which may take all the room it is given (a scroll, what stands against its foot), and answers how much of
/// that it had no use for, if it did.
pub fn spared<R>(f: impl FnOnce() -> R) -> (R, Option<f32>) {
    SPARE.set(None);
    (f(), SPARE.take())
}

/// A scroll kept at its bottom while it is there (a conversation, whose newest message is last).
pub fn scroll_of<R>(ui: &mut Ui, id: &str, bottom: bool, add: impl FnOnce(&mut Ui) -> R) -> R { area(ui, id, beside(), egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(bottom), add) }

/// The frame a dialog, a sheet or a menu was last drawn in, and whether what is drawn now is inside one.
static MODAL_FRAME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);
static IN_MODAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Draws what a dialog, a sheet or a menu holds: while one is open, the scrolls under it stand still and the wheel
/// or the finger scrolls what it holds.
pub fn modal<R>(ctx: &egui::Context, f: impl FnOnce() -> R) -> R {
    use std::sync::atomic::Ordering::Relaxed;
    MODAL_FRAME.store(ctx.cumulative_frame_nr(), Relaxed);
    let was = IN_MODAL.swap(true, Relaxed);
    let r = f();
    IN_MODAL.store(was, Relaxed);
    r
}

/// Whether a scroll drawn now lies under an open dialog, sheet or menu (one drawn this frame or the last).
fn under_modal(ui: &Ui) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    let at = MODAL_FRAME.load(Relaxed);
    at != u64::MAX && at + 1 >= ui.ctx().cumulative_frame_nr() && !IN_MODAL.load(Relaxed)
}

/// How far a phone's scroll goes past what it scrolls, for its bar: into the margin, beside the content.
fn beside() -> f32 { if phone() { 12.0 } else { 0.0 } }

/// A scroll in the app's style: a thin bar floating over the content (or `past` it), flung by a touchpad.
fn area<R>(ui: &mut Ui, id: &str, past: f32, scroll: egui::ScrollArea, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut room = ui.available_rect_before_wrap();
    let width = room.width();
    room.max.x += past;
    ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
        let s = &mut ui.spacing_mut().scroll;
        *s = egui::style::ScrollStyle::floating();
        s.bar_width = 5.0;
        s.floating_width = 5.0;
        s.bar_inner_margin = 2.0;
        // The glide moves the scroll where it was by its share of this frame, before it is laid out: asked of egui as
        // a scroll, it would come a frame late, and be dropped when the touchpad's last event arrives.
        let key = egui::Id::unique(id).with("scroll-id");
        let still = under_modal(ui);
        let glide = if cfg!(target_os = "macos") || still { 0.0 } else { coast(ui, id) };
        let mut scroll = scroll.id_salt(id);
        if still { scroll = scroll.scroll_source(egui::scroll_area::ScrollSource::NONE) }
        if let Some(y) = ui.data_mut(|d| d.remove_temp::<f32>(key)) { scroll = scroll.vertical_scroll_offset(y) }
        // It stops at the end of what it holds, as at its top: pushed further, the scroll would come back to it on
        // the next frame, a jolt at every glide that reaches the bottom.
        if glide != 0.0
            && let Some((sid, end)) = ui.data(|d| d.get_temp::<(egui::Id, f32)>(key))
            && let Some(at) = egui::scroll_area::State::load(ui.ctx(), sid)
        {
            scroll = scroll.vertical_scroll_offset((at.clamped_offset().y - glide).clamp(0.0, end.max(0.0)));
        }
        let o = scroll.show(ui, |ui| {
            ui.set_max_width(width);
            ui.set_width(width);
            add(ui)
        });
        ui.data_mut(|d| d.insert_temp(key, (o.id, o.content_size.y - o.inner_rect.height())));
        SPARE.set(Some(o.inner_rect.height() - o.content_size.y));
        // A phone's page is not cut sharp under its title.
        if phone() && o.state.clamped_offset().y > 0.5 && !IN_MODAL.load(std::sync::atomic::Ordering::Relaxed) && !lies_on_block() { crate::shape::dim_top(ui.painter(), o.inner_rect, (o.state.clamped_offset().y / 24.0).min(1.0), ground()) }
        o.inner
    }).inner
}

/// The scroll `id` is `y` down what it holds the next time it is drawn, whatever it was gliding to.
pub fn scroll_to(ctx: &egui::Context, id: &str, y: f32) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::unique(id).with("scroll-id"), y);
        d.remove::<(f32, f64, bool, bool)>(egui::Id::unique(id).with("coast"));
    });
    ctx.request_repaint();
}

/// A touchpad's momentum: the speed of its last strokes, kept once the fingers leave, fading by friction. The fingers
/// leave when the touchpad says so (the stroke's end); where it never does, when its strokes have stopped a moment.
/// Answers how far the content glides this frame (down when positive).
fn coast(ui: &mut Ui, id: &str) -> f32 {
    let key = egui::Id::unique(id).with("coast");
    // The speed, the last stroke's time, whether fingers are on the touchpad, whether it tells when they leave.
    let (mut speed, mut last, mut touching, mut told): (f32, f64, bool, bool) = ui.data(|d| d.get_temp(key)).unwrap_or((0.0, 0.0, false, false));
    let (now, dt, stroke, began, ended, pressed) = ui.input(|i| {
        let (mut stroke, mut began, mut ended) = (0.0, false, false);
        // The touchpad's strokes come in points; a wheel's notches in lines, and do not glide.
        for e in &i.events {
            if let egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, phase, .. } = e {
                stroke += delta.y;
                began |= *phase == egui::TouchPhase::Start;
                ended |= matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel);
            }
        }
        (i.time, i.stable_dt.clamp(1.0 / 240.0, 1.0 / 20.0), stroke, began, ended, i.pointer.any_pressed())
    });
    let over = ui.rect_contains_pointer(ui.available_rect_before_wrap());
    told |= began || ended;
    if pressed || began {
        speed = 0.0;
        touching = began;
    }
    if stroke != 0.0 && over {
        // The speed of the strokes, smoothed: what the fingers were doing as they left.
        speed = speed * 0.5 + stroke / dt * 0.5;
        last = now;
        touching = !ended;
    } else if ended {
        touching = false;
    }
    let gliding = if told { !touching } else { now - last > 0.06 };
    let mut glide = 0.0;
    if gliding && speed.abs() > 20.0 {
        glide = speed * dt;
        speed *= (-dt * 3.2).exp();
        ui.ctx().request_repaint();
    } else if gliding {
        speed = 0.0;
    }
    ui.data_mut(|d| d.insert_temp(key, (speed, last, touching, told)));
    glide
}

/// Filters that wrap onto the next line: outlined, the chosen one tinted with the accent. The index pressed.
pub fn pills(ui: &mut Ui, items: &[(String, bool)]) -> Option<usize> {
    let mut pressed = None;
    let h = if touched(ui) { 38.0 } else { 32.0 };
    let pill = |name: &str, on: bool| press(Look::Chip { on }, vec![Bit::Text(name.into(), 14.0, 500, on_chosen(on, ink3()))]).height(h).padding(11.0, 0.0);
    if !phone() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (i, (name, on)) in items.iter().enumerate() {
                if pill(name, *on).show(ui).clicked() { pressed = Some(i) }
            }
        });
        return pressed;
    }
    // On a phone the choices share full rows, as many rows as their names need: none is left alone on a line by a wrap.
    let needs: Vec<f32> = items.iter().map(|(name, _)| press::width(ui, name, 14.0, 500) + 22.0).collect();
    let room = |n: usize| ui.available_width() - 6.0 * n.saturating_sub(1) as f32;
    let least = items.iter().map(|i| i.0.chars().count() + 4).sum::<usize>().div_ceil(36).max(1);
    let mut rows = items.len().div_ceil(items.len().div_ceil(least).max(1)).max(1);
    // The first rows hold one more than the others where they do not share alike.
    let row = |r: usize, rows: usize| r * (items.len() / rows) + r.min(items.len() % rows);
    while rows < items.len() && (0..rows).any(|r| { let own = &needs[row(r, rows)..row(r + 1, rows)]; own.iter().sum::<f32>() > room(own.len()) }) { rows += 1 }
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for r in 0..rows.min(items.len()) {
            let own = row(r, rows)..row(r + 1, rows);
            ui.horizontal(|ui| {
                let room = ui.available_width() - 6.0 * (own.len() - 1) as f32;
                let each = room / own.len() as f32;
                // Where the longest name has no room in its share, each takes what its own needs and shares what is left.
                let spare = (room - needs[own.clone()].iter().sum::<f32>()) / own.len() as f32;
                let alike = spare < 0.0 || needs[own.clone()].iter().all(|w| *w <= each);
                for i in own {
                    let (name, on) = &items[i];
                    if pill(name, *on).width(W::Fixed(if alike { each } else { needs[i] + spare })).show(ui).clicked() { pressed = Some(i) }
                }
            });
        }
    });
    pressed
}

/// A key on the keyboard.
pub fn kbd(ui: &mut Ui, k: impl AsRef<str>) -> Response {
    Frame::new().fill(raised().into()).corner_radius(14).stroke(Stroke::new(1.0, line2())).inner_margin(Margin::symmetric(9, 4)).shadow(egui::epaint::Shadow { offset: [0, 1], blur: 2, spread: 0, color: fade(shade(), if is_dark() { 0.45 } else { 0.10 }).into() }).show(ui, |ui| tx1(ui, k, 12.5, 600, ink())).response
}

/// A tooltip in the app's style, on what `response` covers: shown once the pointer rests on it, until it leaves or
/// presses.
pub fn hint(response: Response, tip: impl Into<String>) -> Response {
    let ctx = response.ctx.clone();
    let id = response.id.with("hint");
    let was = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let (still, clicked, down) = ctx.input(|i| (i.pointer.time_since_last_movement(), i.pointer.time_since_last_click(), i.pointer.any_down()));
    let delay = ctx.global_style().interaction.tooltip_delay;
    // A press lets it go, and it stays away until the pointer moves again.
    let wanted = response.hovered() && !down && clicked > still + 0.1;
    let on = wanted && (was || still >= delay);
    if wanted && !on { ctx.request_repaint_after_secs(delay - still) }
    if on != was { ctx.data_mut(|d| { d.insert_temp(id, on); }) }
    crate::shell::bubble(&ctx, id, on.then(|| (response.rect, tip.into())), false, crate::surface::Material { fill: ink(), radius: 8.0, shadow: 0.0, blur: 0.0 }, sheet());
    response
}

/// The size `f` took the last time it was drawn under `key` (zero the first time); a change runs the frame again
/// before it is shown, so what is placed by it never jumps.
fn remembered(ui: &Ui, key: egui::Id, now: Option<Vec2>) -> Vec2 {
    let before: Vec2 = ui.data(|d| d.get_temp(key)).unwrap_or(Vec2::ZERO);
    if let Some(now) = now
        && (now - before).length() > 0.5
    {
        ui.data_mut(|d| d.insert_temp(key, now));
        ui.ctx().request_discard("a block was measured");
    }
    before
}

/// Draws `f` in `rect` (top-down, its things aligned by `align`) and answers the size it took.
pub fn place<R>(ui: &mut Ui, rect: Rect, align: Align, f: impl FnOnce(&mut Ui) -> R) -> (R, Vec2) {
    let inner = ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(Layout::top_down(align)), |ui| {
        let r = f(ui);
        (r, ui.min_rect().size())
    });
    inner.inner
}

/// Draws `f` in the middle of the room left (across and down), and takes all of that room.
pub fn middle<R>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, f: impl FnOnce(&mut Ui) -> R) -> R {
    let room = ui.available_rect_before_wrap();
    let key = egui::Id::unique(id).with("middle");
    let size = remembered(ui, key, None);
    let top = room.top() + ((room.height() - size.y) / 2.0).max(0.0);
    let (r, used) = place(ui, Rect::from_min_max(egui::pos2(room.left(), top), room.max), Align::Center, f);
    // Only the height places it: a width that moves (a text easing in) does not measure the frame again.
    remembered(ui, key, Some(vec2(0.0, used.y)));
    // With some air over it and under it.
    SPARE.set(Some(room.height() - used.y - 2.0 * 40.0));
    ui.advance_cursor_after_rect(room);
    r
}

/// Draws `foot` against the bottom of the room left and `rest` in the room over it, `gap` between them; takes all
/// of the room. Both are handed `state` (where they push what was pressed).
pub fn with_foot<S: ?Sized, R>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, gap: f32, state: &mut S, foot: impl FnOnce(&mut Ui, &mut S), rest: impl FnOnce(&mut Ui, &mut S) -> R) -> R {
    let room = ui.available_rect_before_wrap();
    let key = egui::Id::unique(id).with("foot");
    let h = remembered(ui, key, None).y;
    let foot_rect = Rect::from_min_max(egui::pos2(room.left(), room.bottom() - h), room.max);
    let ((), used) = place(ui, foot_rect, Align::Min, |ui| foot(ui, state));
    remembered(ui, key, Some(vec2(room.width(), used.y)));
    let above = Rect::from_min_max(room.min, egui::pos2(room.right(), (foot_rect.top() - gap).max(room.top())));
    let ((r, kept), spare) = spared(|| place(ui, above, Align::Min, |ui| rest(ui, state)));
    SPARE.set(Some(room.height() - used.y - gap - spare.map_or(kept.y, |s| above.height() - s)));
    ui.advance_cursor_after_rect(room);
    r
}

/// Says that what is pressed here follows the finger from side to side: the page does not go to the next one with it.
pub fn grips(ctx: &egui::Context) {
    let now = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("gripped"), now));
}
pub fn gripped(ctx: &egui::Context) -> bool { ctx.data(|d| d.get_temp::<u64>(egui::Id::unique("gripped"))).is_some_and(|at| at + 1 >= ctx.cumulative_frame_nr()) }

/// The room a scroll's bar is left at the right of what it scrolls: none on a phone, where it shows as it goes.
pub fn bar_room() -> i8 { if phone() { 0 } else { 10 } }

/// How far a page's words keep from the window's sides.
pub fn margin() -> f32 { if phone() { 20.0 } else { 40.0 } }

/// A page's scroll as wide as what holds it: what is in it keeps the page's margins (`inset`), its bands reach the sides.
/// What goes on under its end goes out softly on the desktop, where nothing of the page's colour is there to hide it; on a
/// phone it ends as far over the dock as that stands from the window's sides.
pub fn wide_scroll<R>(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui) -> R) -> R { wide(ui, id, if phone() { crate::block::float() } else { 0.0 }, add) }

/// A `wide_scroll` whose last thing melts into the page's colour: it goes down to it whole.
pub fn melting_scroll<R>(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui) -> R) -> R { wide(ui, id, 0.0, add) }

fn wide<R>(ui: &mut Ui, id: &str, over: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut room = rest(ui).expand2(vec2(margin(), 0.0));
    room.max.y -= over;
    place(ui, room, Align::Min, |ui| {
        let (r, end) = area(ui, id, 0.0, egui::ScrollArea::vertical().auto_shrink([false, false]), |ui| (add(ui), ui.min_rect().bottom()));
        if !phone() && !crate::block::covers(room.bottom() + 20.0) { crate::shape::dim(ui.painter(), room, end, ground()) }
        r
    }).0
}

/// What keeps the page's margins in a `wide_scroll`.
pub fn inset<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new().inner_margin(Margin::symmetric(margin() as i8, 0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    }).inner
}

/// A pebble of the page's colour across a `wide_scroll`, or of one of its shades (`TONES[tone]`), what it holds drawn as
/// lying on it.
pub fn band<R>(ui: &mut Ui, tone: usize, pad: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let ground = ui.painter().add(egui::Shape::Noop);
    let inner = Frame::new().outer_margin(Margin::symmetric(margin() as i8, 0)).inner_margin(Margin::symmetric(if phone() { 20 } else { 24 }, pad as i8 + 4)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        on_tone(tone, || add(ui))
    });
    let rect = inner.response.rect.shrink2(vec2(margin(), 0.0));
    ui.painter().set(ground, egui::epaint::RectShape::filled(rect, CARD, shade_of(TONES[tone])));
    inner.inner
}

/// The page's colour across a `wide_scroll`, from side to side, round at its corners: what stands over it may melt in it.
pub fn shore<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let ground = ui.painter().add(egui::Shape::Noop);
    let inner = Frame::new().inner_margin(Margin::symmetric(margin() as i8, if phone() { 24 } else { 32 })).show(ui, |ui| {
        ui.set_width(ui.available_width());
        on_tone(0, || add(ui))
    });
    // It floats as far from the window's sides as what the controls lie on.
    let (rect, seen) = (inner.response.rect.shrink2(vec2(crate::block::float(), 0.0)), ui.clip_rect());
    ui.painter().set(ground, egui::epaint::RectShape::filled(rect, crate::surface::radius(if phone() { 36.0 } else { 56.0 }), shade_of(1.0)));
    // Going on under the controls, it is one with their colour: nothing shows between the two, whose corners are filled.
    let past = (rect.bottom() - seen.bottom()).clamp(0.0, 42.0);
    if past > 0.0 && rect.top() < seen.bottom() {
        let foot = Rect::from_min_max(egui::pos2(rect.left(), seen.bottom() - 1.0), egui::pos2(rect.right(), seen.bottom() + past));
        crate::block::painter(ui).rect_filled(foot, 0.0, shade_of(1.0));
        // Not over its own round corners, as its head comes in.
        if rect.top() + 90.0 < seen.bottom() { crate::shape::dim(ui.painter(), Rect::from_min_max(egui::pos2(rect.left(), seen.top()), egui::pos2(rect.right(), seen.bottom())), rect.bottom(), shade_of(1.0)) }
    }
    inner.inner
}

/// A block of the page's colour among a page's columns, what it holds drawn as lying on it.
pub fn on_colour<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new().fill(shade_of(1.0).into()).corner_radius(CARD).inner_margin(24).show(ui, |ui| {
        ui.set_width(ui.available_width());
        on_tone(0, || add(ui))
    }).inner
}

/// A band as full as `ratio`, what it is at its left and what it counts at its right (`pad` from its ends), each read on
/// what is under it.
pub fn share(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, name: impl Into<String>, count: String, ratio: f32, pad: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), if phone() { 44.0 } else { 40.0 }), Sense::hover());
    share_at(ui, rect, id, name, count, ratio, pad)
}

/// The band `share` draws, in `rect`: what it says is `pad` from its two ends.
pub fn share_at(ui: &Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, name: impl Into<String>, count: String, ratio: f32, pad: f32) {
    let k = glide(ui.ctx(), egui::Id::unique(("share", id)), ratio, Some(ratio), crate::spring::Spring::smooth).clamp(0.0, 1.0);
    if !ui.is_rect_visible(rect) { return }
    // Round at its end, however little there is of it.
    let at = if k > 0.001 { rect.left() + (rect.width() * k).max(rect.height()) } else { rect.left() };
    let name = name.into();
    let full = Rect::from_min_max(rect.min, egui::pos2(at, rect.bottom()));
    crate::shape::pebble(ui.painter(), rect, shade_of(TONES[3]));
    if k > 0.001 { crate::shape::pebble(ui.painter(), full, shade_of(TONES[0])) }
    for (part, tone) in [(full, 0), (Rect::from_min_max(egui::pos2(at, rect.top()), rect.max), 3)] {
        let p = ui.painter().with_clip_rect(part.intersect(ui.clip_rect()));
        on_tone(tone, || {
            press::label_at(&p, egui::pos2(rect.left() + pad, rect.center().y), egui::Align2::LEFT_CENTER, &name, 16.0, 600, ink());
            press::label_at(&p, egui::pos2(rect.right() - pad, rect.center().y), egui::Align2::RIGHT_CENTER, &count, 15.0, 600, ink());
        });
    }
}

/// The room left, taken whole: what is drawn in it is placed by hand.
pub fn rest(ui: &mut Ui) -> Rect {
    let room = ui.available_rect_before_wrap();
    ui.advance_cursor_after_rect(room);
    room
}

/// A value slid along `range` by `step`s, `text` saying it at the right of its title: dragged, pressed anywhere on its
/// line, or moved by the arrows; the new value when it changes.
pub fn slider(ui: &mut Ui, title: String, text: String, value: f32, range: std::ops::RangeInclusive<f32>, step: f32) -> Option<f32> {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        egui::Sides::new().show(ui, |ui| tx1(ui, title.clone(), 13.0, 600, ink3()), |ui| tx1(ui, text, 15.0, 600, ink()));
        slide(ui, &title, value, range, step)
    }).inner
}

/// The line a value slides on, alone; `name` says what it is to who hears the screen.
pub fn slide(ui: &mut Ui, name: &str, value: f32, range: std::ops::RangeInclusive<f32>, step: f32) -> Option<f32> {
    let (lo, hi) = (*range.start(), *range.end());
    // As tall as a finger, the line thin in its middle.
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click_and_drag());
    if r.is_pointer_button_down_on() { grips(ui.ctx()) }
    r.widget_info(|| egui::WidgetInfo::slider(true, value as f64, name));
    let (left, width, y) = (rect.left() + 12.0, rect.width() - 24.0, rect.center().y);
    let mut next = value;
    if let Some(at) = r.interact_pointer_pos().filter(|_| r.dragged() || r.clicked()) { next = lo + (at.x - left) / width * (hi - lo) }
    if r.has_focus() {
        let by = ui.input(|i| i.key_pressed(egui::Key::ArrowRight) as i32 - i.key_pressed(egui::Key::ArrowLeft) as i32);
        next += by as f32 * step;
    }
    let next = (((next - lo) / step).round() * step + lo).clamp(lo, hi);
    // Under the finger it is where the finger is; pressed further along, or moved by the arrows, it goes there.
    let at = ((next - lo) / (hi - lo)).clamp(0.0, 1.0);
    let key = r.id.with("at");
    if r.dragged() { ui.data_mut(|d| { d.insert_temp(key, crate::spring::Spring::quick(at)); }) }
    let x = left + width * glide(ui.ctx(), key, at, Some(at), crate::spring::Spring::quick).clamp(0.0, 1.0);
    let line = |to: f32| Rect::from_min_max(egui::pos2(left - 3.0, y - 3.0), egui::pos2(to, y + 3.0));
    fill_rect(ui.painter(), line(left + width + 3.0), 3.0, track());
    fill_rect(ui.painter(), line(x), 3.0, acc());
    let knob = glide(ui.ctx(), r.id.with("knob"), 10.0, Some(if r.dragged() || r.has_focus() { 12.0 } else { 10.0 }), crate::spring::Spring::quick);
    ui.painter().circle_filled(egui::pos2(x, y), knob, ink());
    r.on_hover_cursor(egui::CursorIcon::PointingHand);
    ((next - value).abs() > step / 4.0).then_some(next)
}

/// A row of cells sharing the width by `portions` (as many as there are cells), `height` tall; each is drawn by
/// `cell(i, ui)`, its content centred down the row.
pub fn cells(ui: &mut Ui, height: f32, portions: &[f32], mut cell: impl FnMut(usize, &mut Ui)) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let total: f32 = portions.iter().sum();
    let mut x = rect.left();
    for (i, p) in portions.iter().enumerate() {
        let w = rect.width() * p / total;
        let r = Rect::from_min_size(egui::pos2(x, rect.top()), vec2(w, height));
        ui.scope_builder(egui::UiBuilder::new().max_rect(r).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.set_clip_rect(r.intersect(ui.clip_rect()));
            cell(i, ui)
        });
        x += w;
    }
    rect
}

/// A bar as long as `width`, at the right of a line.
pub fn short_bar(ui: &mut Ui, width: f32, ratio: f32, colour: Color) { ui.allocate_ui(vec2(width.max(0.0), 4.0), |ui| bar(ui, ratio, colour, 4.0)); }

/// A press held on `rect` (a timer's pad): whether it began this frame, and whether it ended (anywhere).
pub fn hold(ui: &mut Ui, rect: Rect, id: &str) -> (bool, bool) {
    // Two senses, apart: egui gives a drag to what lies under a button too, and the pad would begin with each button over
    // it. The drag is only kept from a scroll below; the press is the click's, which the top one alone takes.
    ui.interact(rect, egui::Id::unique(id).with("drag"), Sense::drag());
    let response = ui.interact(rect, egui::Id::unique(id), Sense::click());
    let key = egui::Id::unique(id).with("down");
    let was = ui.data(|d| d.get_temp::<bool>(key).unwrap_or(false));
    // A press starts on the pad (not on a button over it), and lasts until the finger leaves the screen: a touch held
    // still is a long press to egui, which forgets the press it began, though nothing was released.
    // Nor is it to be waited for once the system took the touch for itself, which no release says.
    let down = if was { ui.input(|i| i.pointer.any_down() && i.pointer.has_pointer()) } else { response.is_pointer_button_down_on() };
    ui.data_mut(|d| d.insert_temp(key, down));
    // Down and up again before the frame: both at once.
    let tapped = !was && !down && response.clicked();
    (down && !was || tapped, was && !down || tapped)
}

/// A card that is a timer's pad: drawn with its content centred, the presses on it reported as (began, ended). The
/// pad is laid under its content (where the card was the frame before), so a button in it takes its own presses.
pub fn pad_card(ui: &mut Ui, id: &str, margin: Margin, add: impl FnOnce(&mut Ui)) -> (bool, bool) {
    let key = egui::Id::unique(id).with("rect");
    let last: Option<Rect> = ui.data(|d| d.get_temp(key));
    let presses = last.map_or((false, false), |r| hold(ui, r, id));
    let r = Frame::new().fill(sunken().into()).corner_radius(CARD).inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(add);
    });
    if last != Some(r.response.rect) {
        ui.data_mut(|d| d.insert_temp(key, r.response.rect));
        ui.ctx().request_discard("a pad was placed");
    }
    presses
}

/// Things side by side, the row centred across the room (by its width the frame before).
pub fn centre_row<R>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, spacing: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let key = egui::Id::unique(id).with("centre-row");
    let w = remembered(ui, key, None).x;
    let room = ui.available_width();
    let inner = ui.horizontal(|ui| {
        ui.add_space(((room - w) / 2.0).max(0.0));
        ui.spacing_mut().item_spacing.x = spacing;
        let start = ui.cursor().left();
        let r = add(ui);
        (r, ui.min_rect().right() - start)
    });
    let (r, used) = inner.inner;
    remembered(ui, key, Some(vec2(used, 0.0)));
    r
}

/// A setting whose choice is made in a pane of its own: a button on the track's grey, as tall as a segmented control,
/// its name at the left, what is chosen and a chevron at the right. True when pressed.
pub fn pick(ui: &mut Ui, label: impl Into<String>, value: impl Into<String>) -> bool {
    let label = label.into();
    let bits = vec![Bit::Text(label.clone(), 14.0, 500, ink2()), Bit::Fill, Bit::Text(value.into(), 14.0, 500, ink()), Bit::Icon(icon::CHEVRON_RIGHT, 16.0, ink3())];
    press(Look::Soft, bits).width(W::Fill).height(if phone() { 44.0 } else { 40.0 }).padding(14.0, 0.0).id(("pick", label)).show(ui).clicked()
}

/// A choice that is on or off by its own look, not by a switch beside it: chosen, it is tinted with the accent and
/// edged with it, its title in full ink; not chosen, it is only outlined. True when pressed.
pub fn option(ui: &mut Ui, title: impl Into<String>, sub: impl Into<String>, on: bool) -> bool {
    let (title, sub) = (title.into(), sub.into());
    let mut lines = vec![(title.clone(), 15.0, if on { 600 } else { 500 }, on_chosen(on, ink2()))];
    if !sub.is_empty() { lines.push((sub, 13.0, 400, if on { acc_mute() } else { ink3() })) }
    press(Look::Chip { on }, vec![Bit::Lines(lines, 2.0), Bit::Fill]).width(W::Fill).height(None).padding(14.0, 12.0).id(("option", title)).show(ui).clicked()
}

/// A thing to keep in mind, on lines of its own: ticked once it is. True when pressed.
pub fn check(ui: &mut Ui, text: impl Into<String>, on: bool) -> bool {
    const BOX: f32 = 22.0;
    let (text, width) = (text.into(), ui.available_width());
    let words = press::galley(ui, text.clone(), 15.0, 500, if on { ink3() } else { ink() }, width - BOX - 14.0 - 2.0 * 16.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, words.size().y.max(BOX) + 2.0 * 12.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &text));
    let (h, p) = press::springs(ui, response.id, response.hovered() && !crate::system::android() || response.has_focus(), response.is_pointer_button_down_on());
    crate::surface::fill(ui.painter(), rect, crate::shape::round(rect.height()).min(28.0), mix(sunken(), mix(track(), line2(), p), h.max(p) * 0.6));
    // On the words' first line.
    let at = egui::pos2(rect.left() + 16.0 + BOX / 2.0, rect.top() + 12.0 + (words.rows.first().map_or(BOX, |r| r.rect().height()) / 2.0).max(BOX / 2.0));
    let k = glide(ui.ctx(), response.id.with("ticked"), on as u8 as f32, Some(on as u8 as f32), crate::spring::Spring::quick).clamp(0.0, 1.0);
    ui.painter().circle_stroke(at, BOX / 2.0 - 1.0, egui::Stroke::new(1.5, fade(ink3(), 1.0 - k)));
    ui.painter().circle_filled(at, BOX / 2.0 * k, acc());
    icon_at(ui.painter(), at, icon::CHECK, 14.0, fade(on_acc(), k));
    ui.painter().galley(egui::pos2(rect.left() + 16.0 + BOX + 14.0, rect.center().y - words.size().y / 2.0), words, egui::Color32::WHITE);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Cards side by side, as many a row as fit at `min` wide each, `gap` apart; each drawn by `cell(i, ui)`.
pub fn grid(ui: &mut Ui, n: usize, min: f32, gap: f32, mut cell: impl FnMut(usize, &mut Ui)) {
    let w = ui.available_width();
    let per = (((w + gap) / (min + gap)).floor() as usize).clamp(1, n.max(1));
    let each = (w - gap * (per - 1) as f32) / per as f32;
    column(ui, gap, |ui| {
        for start in (0..n).step_by(per) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for i in start..(start + per).min(n) {
                    ui.allocate_ui_with_layout(vec2(each, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(each);
                        cell(i, ui)
                    });
                }
            });
        }
    });
}

/// A card: what it holds on the sunken ground, edged with a hairline.
pub fn panel<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new().fill(sunken().into()).corner_radius(28).inner_margin(18).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    }).inner
}

/// A card to press, laid out as any (lines over one another): outlined, tinted with the accent when `on`, the track's
/// grey under the pointer. True when pressed.
pub fn card_button(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, on: bool, add: impl FnOnce(&mut Ui)) -> bool {
    let id = ui.make_persistent_id(id);
    let ground = ui.painter().add(egui::Shape::Noop);
    let rect = Frame::new().inner_margin(Margin::symmetric(if ui.available_width() < 210.0 { 14 } else { 18 }, 18)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    }).response.rect;
    let response = ui.interact(rect, id, Sense::click());
    let (h, p) = crate::press::springs(ui, id, response.hovered() && !crate::system::android(), response.is_pointer_button_down_on());
    let fill = if on { acc_tint2() } else { mix(sunken(), mix(track(), crate::theme::line2(), p), h.max(p)) };
    let (fill, _) = press::worn(ui, id, Look::Chip { on }, fill, [Color::TRANSPARENT; 3]);
    ui.painter().set(ground, egui::epaint::RectShape::filled(rect, crate::surface::radius(crate::shape::round(rect.height()).min(30.0)), fill));
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines out of sight take the place and the ids of those that are seen.
    #[test]
    fn lines_out_of_sight_keep_their_place() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let mut told = vec![];
        for (frame, clip) in [(0, 2000.0), (1, 2000.0), (2, 130.0), (3, 2000.0)] {
            let _ = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 2000.0))), ..Default::default() }, |ui| {
                ui.set_clip_rect(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, clip)));
                rows(ui, |ui| for i in 0..12 {
                    line(format!("Line {i}")).sub("under it").value("12.34").show(ui);
                    line("Pressed").on(true).show(ui);
                    line("Its lead").lead(|ui| { icon_label(ui, icon::TIMER, 20.0, ink()); }).value("12.34").show(ui);
                    if frame > 0 && ui.ctx().will_discard() { continue }
                    if i == 11 { told.push((frame, ui.next_auto_id(), ui.min_rect().height())) }
                });
            });
        }
        let last: Vec<_> = told.iter().filter(|t| t.0 > 0).map(|t| (t.1, t.2)).collect();
        assert!(last.len() >= 3 && last.iter().all(|t| *t == last[0]), "{told:?}");
    }

    /// A button in a line that can be pressed takes its own presses; the rest of the line takes the others.
    #[test]
    fn a_button_in_a_line_is_pressed_alone() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let mut at = Rect::NOTHING;
        let mut run = |events: Vec<egui::Event>| {
            let (mut own, mut whole) = (false, false);
            let _ = ctx.run_ui(egui::RawInput { events, screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 400.0))), ..Default::default() }, |ui| {
                whole |= line("A tournament").sub("under it").on(true).right(|ui| {
                    let r = button(Look::Primary, None, "Register", true).show(ui);
                    at = r.rect;
                    own |= r.clicked()
                }).show(ui);
            });
            (own, whole, at)
        };
        let mut press = |x: Option<f32>| {
            let mut said = (false, false);
            let at = run(vec![]).2.center();
            let pos = egui::pos2(x.unwrap_or(at.x), at.y);
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)], vec![]] {
                let r = run(events);
                said = (said.0 | r.0, said.1 | r.1);
            }
            said
        };
        for _ in 0..4 { press(Some(590.0)); }
        assert_eq!(press(None), (true, false));
        assert_eq!(press(Some(40.0)), (false, true));
    }

    /// A time is as wide by the font's own figures as by the pictures of its digits.
    #[test]
    fn digits_are_measured_without_being_made() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let _ = ctx.run_ui(egui::RawInput::default(), |_| {});
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| for size in [100.0, 187.3, 41.7] {
            for c in "0123456789.:DNF+–".chars() {
                let (told, made) = (places(ui, &c.to_string(), size, 0.0).0, digit(ui, c, size).size().x);
                assert!((told - made).abs() < 0.05, "{c} at {size}: {told}, {made}");
            }
        });
    }

    #[test]
    fn a_tap_shorter_than_a_frame_is_a_press() {
        let ctx = egui::Context::default();
        let button = |pressed| egui::Event::PointerButton { pos: egui::pos2(50.0, 50.0), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let frame = |events: Vec<egui::Event>| {
            let mut told = (false, false);
            let _ = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(100.0, 100.0))), events, ..Default::default() }, |ui| told = hold(ui, ui.max_rect(), "pad"));
            told
        };
        frame(vec![]);
        frame(vec![egui::Event::PointerMoved(egui::pos2(50.0, 50.0))]);
        assert_eq!(frame(vec![button(true)]), (true, false));
        assert_eq!(frame(vec![button(false)]), (false, true));
        assert_eq!(frame(vec![button(true), button(false)]), (true, true));
        assert_eq!(frame(vec![]), (false, false));
    }
}
