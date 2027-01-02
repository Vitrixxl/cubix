//! What a phone's menu shows of a section's pages before one is opened: each a tile, with what is done there as a sketch, or
//! how it stands now.
use crate::kit;
use crate::press::{Look, label_at, press, width};
use crate::sketch::face;
use crate::surface::fill;
use crate::theme::*;
use egui::{Align2, Painter, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use qbix_core::t;

pub enum Face {
    /// The day's training: each of its parts, done or not, and how many days in a row it was whole.
    Day(Vec<bool>, u32),
    /// A case, then what it takes.
    Solve,
    /// A case, then what it may be, one of them right.
    Recognise,
    /// The phases of a solve: one after the other, or each where the one before ends.
    Phases,
    Stairs,
    /// How many wait; a tick when none does.
    Count(usize),
    /// A cube behind a blindfold.
    Blind,
    /// What is put together: blocks, room for one more.
    Blocks,
    /// A level and how far the next one is.
    Level(u32, f32),
    /// The last times, each a bar, the shortest lit.
    Times(Vec<f64>),
    /// How many of all there are, around an icon if there is one.
    Share(usize, usize, Option<char>),
    /// A lesson, read or not.
    Lesson(bool),
    /// Won and lost.
    Score(usize, usize),
    /// Two that race.
    Race,
    /// Who meets whom, down to the last one.
    Bracket,
    /// A day of the month.
    Date(u32),
    Podium,
    Icon(char),
}

/// Something of a grown dock at `r`, the `i`th of what comes as it grows, `m` of the way: what it holds is drawn by `add`.
/// True when it was pressed.
pub fn rising(ui: &mut Ui, i: usize, m: f32, r: Rect, look: Look, name: &str, add: &mut dyn FnMut(&Painter, Rect, f32)) -> bool {
    let k = ((m - 0.1) * 2.6 - 0.12 * i.min(6) as f32).clamp(0.0, 1.0);
    let k = k * k * (3.0 - 2.0 * k);
    ui.scope(|ui| {
        ui.multiply_opacity(k);
        let r = r.translate(vec2(0.0, 18.0 * (1.0 - k)));
        let pressed = press(look, vec![]).padding(0.0, 0.0).id(("menu-tile", i)).show_at(ui, r);
        pressed.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, matches!(look, Look::Chip { on: true }), name));
        add(ui.painter(), r, k);
        pressed.clicked()
    }).inner
}

const GAP: f32 = 8.0;

/// A section's pages, two by two, the day's across the first line, the one shown full of colour, then what they are of (its
/// name, what is chosen), nearest the thumb; the one pressed, past the last page for that.
pub fn pages(ui: &mut Ui, all: &[(String, bool)], faces: Vec<Face>, of: Option<(&str, &str)>, m: f32) -> Option<usize> {
    let day = matches!(faces.first(), Some(Face::Day(..)));
    let tall = if all.len() > 9 { 78.0 } else { 94.0 };
    // One that is alone on its line has all of it.
    let (head, n) = (day as usize, all.len());
    let lines = head + (n - head).div_ceil(2);
    let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), lines as f32 * (tall + GAP) - GAP), Sense::hover());
    let half = (room.width() - GAP) / 2.0;
    let place = |i: usize| {
        let (line, left) = if i < head { (0, true) } else { (head + (i - head) / 2, (i - head) % 2 == 0) };
        let alone = i < head || left && i + 1 == n;
        Rect::from_min_size(pos2(room.left() + if left { 0.0 } else { half + GAP }, room.top() + line as f32 * (tall + GAP)), vec2(if alone { room.width() } else { half }, tall))
    };
    let (mut pressed, mut faces) = (None, faces.into_iter());
    for (i, (name, on)) in all.iter().enumerate() {
        // How many there are is the picture's to say.
        let name = name.split(" · ").next().unwrap_or(name).trim_end_matches(" ✓");
        let what = faces.next();
        let at = place(i);
        // A long name is written smaller.
        let size = (15.0 * (at.width() - 40.0) / width(ui, name, 15.0, 600).max(1.0)).min(15.0);
        if rising(ui, i, m, at, Look::Chip { on: *on }, name, &mut |p, r, k| {
            let c = on_chosen(*on, ink());
            label_at(p, r.left_bottom() + vec2(20.0, -14.0), Align2::LEFT_BOTTOM, name, size, 600, c);
            if let Some(what) = &what { draw(p, r, what, c, k) }
        }) { pressed = Some(i) }
    }
    if let Some((name, value)) = of {
        ui.add_space(GAP - 2.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
        if rising(ui, n, m, r, Look::Soft, name, &mut |p, r, _| {
            label_at(p, r.left_center() + vec2(20.0, 0.0), Align2::LEFT_CENTER, name, 15.0, 600, ink2());
            kit::icon_at(p, r.right_center() - vec2(26.0, 0.0), crate::icon::CHEVRON_RIGHT, 16.0, ink3());
            label_at(p, r.right_center() - vec2(44.0, 0.0), Align2::RIGHT_CENTER, value, 17.0, 600, ink());
        }) { pressed = Some(n) }
    }
    pressed
}

/// What a tile shows over its name, from its left, `k` of the way there.
fn draw(p: &Painter, r: Rect, what: &Face, c: Color, k: f32) {
    let room = r.height() - 44.0;
    // The height of a picture, its left and its middle.
    let (s, at) = (room.min(36.0), pos2(r.left() + 20.0, r.top() + 12.0 + room / 2.0));
    let quiet = fade(c, 0.35);
    let bar = |x: f32, y: f32, w: f32, h: f32, c: Color| fill(p, Rect::from_min_size(pos2(at.x + x, at.y + y - h / 2.0), vec2(w, h)), h / 2.0, c);
    let said = |x: f32, words: &str, size: f32| label_at(p, pos2(at.x + x, at.y), Align2::LEFT_CENTER, words, size, 600, c);
    let icon = |g: char| kit::icon_at(p, pos2(at.x + 14.0, at.y), g, 28.0, c);
    // A ring, as much of it lit as there is done.
    let ring = |middle: Pos2, radius: f32, share: f32| {
        p.circle_stroke(middle, radius, Stroke::new(4.0, fade(c, 0.2)));
        let far = share.clamp(0.0, 1.0) * k;
        let line: Vec<Pos2> = (0..=48).map(|i| middle + radius * Vec2::angled(std::f32::consts::TAU * (far * i as f32 / 48.0 - 0.25))).collect();
        if far > 0.01 { p.add(egui::Shape::line(line, Stroke::new(4.0, c))); }
    };
    match what {
        Face::Day(parts, streak) => {
            let (n, wide) = (parts.len().max(1) as f32, r.width() * 0.56);
            let each = (wide - 6.0 * (n - 1.0)) / n;
            for i in 0..parts.len().max(1) { bar(i as f32 * (each + 6.0), 0.0, each, 12.0, if parts.get(i) == Some(&true) { c } else { fade(c, 0.2) }) }
            if *streak > 0 {
                let end = pos2(r.right() - 22.0, r.center().y);
                label_at(p, end - vec2(0.0, 16.0), Align2::RIGHT_CENTER, t("Streak"), 13.0, 500, fade(c, 0.72));
                label_at(p, end + vec2(0.0, 9.0), Align2::RIGHT_CENTER, streak.to_string(), 30.0, 600, c);
            }
        }
        Face::Solve => {
            face(p, pos2(at.x + s / 2.0, at.y), s, c);
            said(s + 14.0, "R U R'", 19.0);
        }
        Face::Recognise => {
            face(p, pos2(at.x + s / 2.0, at.y), s, c);
            for (i, w) in [30.0, 44.0, 36.0].into_iter().enumerate() { bar(s + 14.0, (i as f32 - 1.0) * s / 3.0, w, 7.0, if i == 1 { c } else { quiet }) }
        }
        Face::Phases => {
            let wide = r.width() - 40.0;
            let mut x = 0.0;
            for (i, share) in [0.18, 0.46, 0.18, 0.18].into_iter().enumerate() {
                bar(x, 0.0, wide * share - 5.0, 12.0, fade(c, 1.0 - 0.22 * i as f32));
                x += wide * share;
            }
        }
        Face::Stairs => {
            let wide = (r.width() - 40.0).min(130.0);
            let mut x = 0.0;
            for (i, share) in [0.18, 0.46, 0.18, 0.18].into_iter().enumerate() {
                bar(x, (i as f32 - 1.5) * s / 4.0, wide * share, 6.0, fade(c, 1.0 - 0.2 * i as f32));
                x += wide * share;
            }
        }
        Face::Count(0) => icon(crate::icon::CHECK),
        Face::Count(n) => { said(0.0, &n.to_string(), s.min(34.0)); }
        Face::Blind => crate::sketch::blind(p, pos2(at.x + s * 0.72, at.y), s, c),
        Face::Blocks => {
            let side = s / 2.0 - 2.0;
            for (i, shade) in [1.0, 0.6, 0.35].into_iter().enumerate() { fill(p, Rect::from_min_size(at + vec2((i % 2) as f32 * (side + 4.0), (i / 2) as f32 * (side + 4.0) - s / 2.0), vec2(side, side)), 5.0, fade(c, shade)) }
            kit::icon_at(p, at + vec2(side * 1.5 + 4.0, side / 2.0 + 2.0), crate::icon::PLUS, side, c);
        }
        Face::Level(level, share) => {
            let middle = pos2(at.x + s / 2.0, at.y);
            ring(middle, s / 2.0 - 1.0, *share);
            label_at(p, middle, Align2::CENTER_CENTER, level.to_string(), 14.0, 600, c);
        }
        Face::Times(times) => {
            let (least, most) = times.iter().fold((f64::MAX, 0.0f64), |(a, b), &v| (a.min(v), b.max(v)));
            let (w, n) = (7.0, times.len().min(12));
            // At their foot, the shortest at least a third of the tallest.
            for (i, &v) in times[times.len() - n..].iter().enumerate() {
                let h = s * (0.35 + 0.65 * ((v - least) / (most - least).max(1e-6)) as f32) * k;
                fill(p, Rect::from_min_max(pos2(at.x + i as f32 * (w + 4.0), at.y + s / 2.0 - h), pos2(at.x + i as f32 * (w + 4.0) + w, at.y + s / 2.0)), w / 2.0, if v == least { c } else { quiet });
            }
            if n == 0 { icon(crate::icon::CHART) }
        }
        Face::Share(n, of, g) => {
            let middle = pos2(at.x + s / 2.0, at.y);
            ring(middle, s / 2.0 - 1.0, *n as f32 / (*of).max(1) as f32);
            if let Some(g) = g { kit::icon_at(p, middle, *g, 15.0, c) } else if n == of { kit::icon_at(p, middle, crate::icon::CHECK, 16.0, c) }
            let w = said(s + 12.0, &n.to_string(), 20.0).width();
            label_at(p, pos2(at.x + s + 12.0 + w + 5.0, at.y + 1.0), Align2::LEFT_CENTER, format!("/ {of}"), 14.0, 500, fade(c, 0.65));
        }
        Face::Lesson(read) => {
            face(p, pos2(at.x + s / 2.0, at.y), s, c);
            if *read { kit::icon_at(p, pos2(at.x + s + 26.0, at.y), crate::icon::CHECK, 22.0, c) }
        }
        Face::Score(won, lost) => {
            let w = said(0.0, &won.to_string(), 30.0).width();
            label_at(p, pos2(at.x + w + 10.0, at.y), Align2::LEFT_CENTER, format!("– {lost}"), 30.0, 600, quiet);
        }
        Face::Race => for (y, w, c) in [(-0.25, 92.0, c), (0.25, 64.0, quiet)] {
            bar(0.0, y * s, w, 7.0, fade(c, 0.5));
            p.circle_filled(pos2(at.x + w, at.y + y * s), 7.0, c);
        },
        Face::Bracket => {
            let (w, line) = (20.0, Stroke::new(2.0, quiet));
            let level = |col: usize, i: usize| (at.x + col as f32 * (w + 14.0), at.y + s * ((i as f32 + 0.5) / [4.0, 2.0, 1.0][col] - 0.5));
            for col in 0..3 { for i in 0..[4, 2, 1][col] {
                let (x, y) = level(col, i);
                if col < 2 {
                    let (to, by) = level(col + 1, i / 2);
                    p.line_segment([pos2(x + w, y), pos2(x + w + 7.0, y)], line);
                    p.line_segment([pos2(x + w + 7.0, y), pos2(x + w + 7.0, by)], line);
                    p.line_segment([pos2(x + w + 7.0, by), pos2(to, by)], line);
                }
                fill(p, Rect::from_min_size(pos2(x, y - 3.0), vec2(w, 6.0)), 3.0, if col == 2 { c } else { fade(c, 0.55) });
            } }
        }
        Face::Date(day) => {
            let sheet = Rect::from_min_size(pos2(at.x, at.y - s / 2.0), vec2(s, s));
            fill(p, sheet, 9.0, fade(c, 0.2));
            p.with_clip_rect(Rect::from_min_max(sheet.min, pos2(sheet.right(), sheet.top() + s * 0.25)).intersect(p.clip_rect())).rect_filled(sheet, crate::surface::radius(9.0), c);
            label_at(p, sheet.center() + vec2(0.0, s * 0.11), Align2::CENTER_CENTER, day.to_string(), s * 0.46, 600, c);
        }
        Face::Podium => for (i, (h, shade)) in [(0.66, 0.55), (1.0, 1.0), (0.42, 0.35)].into_iter().enumerate() {
            let x = at.x + i as f32 * 21.0;
            fill(p, Rect::from_min_max(pos2(x, at.y + s / 2.0 - s * h * k), pos2(x + 18.0, at.y + s / 2.0)), 5.0, fade(c, shade));
        },
        Face::Icon(g) => icon(*g),
    }
}
