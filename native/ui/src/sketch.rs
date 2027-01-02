//! Choices that are drawn: a tile with a sketch of what it does and its name, full of the page's colour once it is on. What a
//! line would say of it is a tip on the desktop.
use crate::kit;
use crate::press::{Look, label_at, press, width};
use crate::theme::*;
use egui::{Align2, Painter, Pos2, Rect, Sense, Ui, pos2, vec2};

/// What is drawn of a choice.
#[derive(Clone, Copy)]
pub enum Sketch {
    /// The fifteen seconds, their two beeps, then what being late costs.
    Inspection,
    /// The time, seen or not.
    Time(bool),
    /// The moves that make a case.
    Moves,
    /// A turn of the top before it.
    Turn,
    /// The time, the algorithm under it.
    Answer,
    /// A cube, and it from above.
    Solid,
    Top,
    /// A cube, its far stickers beside it.
    Stickers,
    /// A case, then its algorithm; a case, then the next; the two at once.
    After,
    Never,
    Before,
}

pub struct Choice {
    pub name: String,
    pub tip: String,
    pub on: bool,
    pub sketch: Sketch,
}

/// The choices, `per` to a line; the one pressed.
pub fn choices(ui: &mut Ui, per: usize, all: Vec<Choice>) -> Option<usize> {
    const GAP: f32 = 8.0;
    const TALL: f32 = 100.0;
    let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), all.len().div_ceil(per) as f32 * (TALL + GAP) - GAP), Sense::hover());
    let w = (room.width() - GAP * (per - 1) as f32) / per as f32;
    let mut pressed = None;
    for (i, c) in all.into_iter().enumerate() {
        let r = Rect::from_min_size(room.min + vec2((w + GAP) * (i % per) as f32, (TALL + GAP) * (i / per) as f32), vec2(w, TALL));
        let answer = press(Look::Chip { on: c.on }, vec![]).padding(0.0, 0.0).id(("choice", &c.name)).show_at(ui, r);
        answer.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, c.on, &c.name));
        let ink = on_chosen(c.on, ink2());
        draw(ui.painter(), pos2(r.center().x, r.top() + 40.0), c.sketch, ink);
        let size = (14.0 * (w - 20.0) / width(ui, &c.name, 14.0, 600).max(1.0)).min(14.0);
        label_at(ui.painter(), pos2(r.center().x, r.bottom() - 14.0), Align2::CENTER_BOTTOM, &c.name, size, 600, ink);
        if kit::hint(answer, c.tip).clicked() { pressed = Some(i) }
    }
    pressed
}

/// A solve cut in its phases, each as long as it usually is, its name under it.
pub fn phases(ui: &mut Ui, n: usize) {
    let all: &[(&str, f32)] = match n {
        2 => &[("F2L", 0.64), ("Last layer", 0.36)],
        3 => &[("Cross", 0.18), ("F2L", 0.46), ("Last layer", 0.36)],
        4 => &[("Cross", 0.18), ("F2L", 0.46), ("OLL", 0.18), ("PLL", 0.18)],
        _ => &[("", 1.0)],
    };
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    let (gap, mut x) = (5.0, r.left());
    let whole = r.width() - gap * (all.len() - 1) as f32;
    for (i, (name, share)) in all.iter().enumerate() {
        let bar = Rect::from_min_size(pos2(x, r.top()), vec2(whole * share, 10.0));
        crate::surface::fill(ui.painter(), bar, 5.0, fade(acc(), 1.0 - 0.2 * i as f32));
        label_at(ui.painter(), pos2(bar.center().x, bar.bottom() + 6.0), Align2::CENTER_TOP, qbix_core::t(name), 12.5, 500, ink3());
        x = bar.right() + gap;
    }
}

/// A cube of edge `r` seen from a corner: its three sides, each a shade.
pub fn cube(p: &Painter, at: Pos2, r: f32, c: Color) {
    let (x, y) = (r * 0.866, r * 0.5);
    for (side, shade) in [([(0.0, -r), (x, -y), (0.0, 0.0), (-x, -y)], 1.0), ([(-x, -y), (0.0, 0.0), (0.0, r), (-x, y)], 0.65), ([(x, -y), (0.0, 0.0), (0.0, r), (x, y)], 0.4)] {
        // A little apart from each other.
        let middle = side.iter().fold(egui::Vec2::ZERO, |m, (x, y)| m + vec2(*x, *y)) / 4.0;
        p.add(egui::Shape::convex_polygon(side.map(|(x, y)| at + middle + (vec2(x, y) - middle) * 0.92).to_vec(), fade(c, shade), egui::Stroke::NONE));
    }
}

/// A cube behind a blindfold, in `s` of height.
pub fn blind(p: &Painter, at: Pos2, s: f32, c: Color) {
    cube(p, at, s * 0.56, fade(c, 0.5));
    crate::surface::fill(p, Rect::from_center_size(at, vec2(s * 1.44, s * 0.34)), 5.0, c);
}

/// A face of nine of `side`, a case's stickers lit.
pub fn face(p: &Painter, at: Pos2, side: f32, c: Color) { lit(p, at, side, &[1, 3, 4, 8], c) }

/// One with those of `on` lit.
pub fn lit(p: &Painter, at: Pos2, side: f32, on: &[usize], c: Color) {
    let cell = side / 3.0;
    for i in 0..9 { crate::surface::fill(p, Rect::from_center_size(at + vec2(((i % 3) as f32 - 1.0) * cell, ((i / 3) as f32 - 1.0) * cell), vec2(cell - 2.0, cell - 2.0)), (cell * 0.24).max(2.5), if on.contains(&i) { c } else { fade(c, 0.3) }) }
}

fn draw(p: &Painter, at: Pos2, what: Sketch, c: Color) {
    let quiet = fade(c, 0.45);
    let boxed = |r: Rect, round: f32, c: Color| crate::surface::fill(p, r, round, c);
    let around = |x: f32, y: f32, w: f32, h: f32| Rect::from_center_size(at + vec2(x, y), vec2(w, h));
    let write = |x: f32, y: f32, s: &str, size: f32, c: Color| { label_at(p, at + vec2(x, y), Align2::CENTER_CENTER, s, size, 600, c); };
    let face = |x: f32, y: f32, side: f32, c: Color| face(p, at + vec2(x, y), side, c);
    let lines = |x: f32, y: f32| for (i, w) in [(0, 34.0), (1, 24.0)] { boxed(Rect::from_min_size(at + vec2(x - 17.0, y - 7.0 + 9.0 * i as f32), vec2(w, 4.0)), 2.0, c) };
    let arrow = |x: f32, y: f32| kit::icon_at(p, at + vec2(x, y), crate::icon::CHEVRON_RIGHT, 16.0, quiet);
    match what {
        Sketch::Inspection => {
            let second = |s: f32| -60.0 + 120.0 * s / 18.0;
            boxed(around((second(0.0) + second(15.0)) / 2.0, 2.0, second(15.0) - second(0.0) - 2.0, 6.0), 3.0, c);
            boxed(around((second(15.0) + second(18.0)) / 2.0, 2.0, second(18.0) - second(15.0) - 2.0, 6.0), 3.0, quiet);
            for s in [8.0, 12.0] {
                p.circle_filled(at + vec2(second(s), 2.0), 6.0, c);
                write(second(s), -14.0, &format!("{s}"), 12.0, c);
            }
            write(second(15.0), -14.0, "15", 12.0, c);
            write(second(16.5), 18.0, "+2 · DNF", 11.0, quiet);
        }
        Sketch::Time(seen) => write(0.0, 0.0, if seen { "12.34" } else { "••.••" }, 26.0, c),
        Sketch::Moves => write(0.0, 0.0, "R U R'", 22.0, c),
        Sketch::Turn => {
            face(-18.0, 0.0, 36.0, c);
            kit::icon_at(p, at + vec2(24.0, 0.0), crate::icon::RESET, 24.0, c);
        }
        Sketch::Answer => {
            write(0.0, -10.0, "3.21", 22.0, quiet);
            write(0.0, 13.0, "R U R' U'", 13.0, c);
        }
        Sketch::Solid => cube(p, at, 21.0, c),
        Sketch::Top => face(0.0, 0.0, 38.0, c),
        Sketch::Stickers => {
            cube(p, at, 19.0, quiet);
            for x in [-1.0, 1.0] { p.add(egui::Shape::convex_polygon([(20.0, -17.0), (28.0, -13.0), (28.0, -1.0), (20.0, -5.0)].map(|(u, v)| at + vec2(x * (u + 4.0), v)).to_vec(), c, egui::Stroke::NONE)); }
        }
        Sketch::After => {
            face(-26.0, 0.0, 30.0, c);
            arrow(0.0, 0.0);
            lines(26.0, 0.0);
        }
        Sketch::Never => {
            face(-26.0, 0.0, 30.0, c);
            arrow(0.0, 0.0);
            face(26.0, 0.0, 30.0, c);
        }
        Sketch::Before => {
            face(0.0, -8.0, 30.0, c);
            lines(0.0, 18.0);
        }
    }
}
