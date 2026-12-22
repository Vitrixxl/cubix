//! The app's first second: its mark, the face of a cube, put together tile by tile from its accent corner, then
//! opened like a door onto the app, which rises into place under it.
use crate::theme::*;
use egui::{Rect, pos2, vec2};

/// When the app starts showing through, and when the intro is gone.
pub const REVEAL: f32 = 0.85;
pub const END: f32 = 1.3;

fn smooth(a: f32, b: f32, t: f32) -> f32 {
    let x = ((t - a) / (b - a)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Out with a little overshoot, as a tile set down a bit hard.
fn back(x: f32) -> f32 {
    let (c1, c3) = (1.70158, 2.70158);
    let x = x.clamp(0.0, 1.0) - 1.0;
    1.0 + c3 * x * x * x + c1 * x * x
}

/// Paints the intro at `t` seconds over the whole window, above everything.
pub fn paint(ctx: &egui::Context, t: f32, phone: bool) {
    let window = ctx.viewport_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("intro")));
    painter.rect_filled(window, 0.0, fade(ground(), 1.0 - smooth(REVEAL, END, t)));
    // The mark leaves first, growing a little as if it came through, then the ground opens onto the app.
    let gone = smooth(REVEAL - 0.15, REVEAL + 0.12, t);
    let size = if phone { 84.0 } else { 104.0 } * (1.0 + 0.3 * gone);
    let centre = window.center() - vec2(0.0, 18.0);
    let (tile, pitch) = (size * 12.0 / 42.0, size * 15.0 / 42.0);
    for row in 0..3 {
        for col in 0..3 {
            // A wave from the accent's corner, at the top right, to the bottom left.
            let wave = (row + 2 - col) as f32;
            let begin = 0.06 + wave * 0.075 + col as f32 * 0.012;
            let k = back((t - begin) / 0.38);
            if k <= 0.0 { continue }
            let at = centre + vec2((col as f32 - 1.0) * pitch, (row as f32 - 1.0) * pitch - 10.0 * (1.0 - k));
            let accent = row == 0 && col == 2;
            let colour = if accent { shade_of(1.0) } else { ink() };
            let side = tile * k;
            painter.rect_filled(Rect::from_center_size(at, vec2(side, side)), tile * 0.25 * k, fade(colour, smooth(begin, begin + 0.12, t) * (1.0 - gone)));
        }
    }
    // Its name, under it, a moment later.
    let named = smooth(0.42, 0.7, t) * (1.0 - gone);
    let y = centre.y + size / 2.0 + 22.0 + 8.0 * (1.0 - smooth(0.42, 0.7, t));
    painter.text(pos2(centre.x, y), egui::Align2::CENTER_TOP, "Qbix", egui::FontId::new(if phone { 22.0 } else { 26.0 }, text(700)), fade(ink(), named).into());
}
