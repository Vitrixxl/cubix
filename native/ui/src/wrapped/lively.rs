//! What moves on the year's pages: how a thing comes up and settles, the ball that goes from one to the next, the words
//! that rise into their line. Everything is told by how long the page has been there, so that a page seen again begins
//! again, and one that is held still stays as it is.
use crate::block;
use crate::press::{galley1, width};
use crate::theme::*;
use egui::{Align2, Pos2, Ui, pos2, vec2};
use std::f32::consts::TAU;

/// How far a thing let go of at 0 has come: up past its place, back under it, then there.
pub fn bounce(t: f32) -> f32 { if t <= 0.0 { 0.0 } else { 1.0 - (-6.2 * t).exp() * ((11.5 * t).cos() + 0.54 * (11.5 * t).sin()) } }

/// The same without a bounce, there after `lasts`.
pub fn glide(t: f32, lasts: f32) -> f32 { 1.0 - (1.0 - (t / lasts).clamp(0.0, 1.0)).powi(3) }

/// How far the colour a page came with has fallen: gently at first, a little past its place, then there.
pub fn falls(t: f32) -> f32 { if t <= 0.0 { 0.0 } else { 1.0 - (-6.0 * t).exp() * ((6.0 * t).cos() + (6.0 * t).sin()) } }

/// How much a thing just hit gives under it, from 1 to none, shaking.
pub fn shaken(t: f32) -> f32 { if t <= 0.0 { 0.0 } else { (-8.0 * t).exp() * (24.0 * t).cos() } }

/// How much larger a thing is as it lands, then as it always is.
pub fn pop(t: f32) -> f32 { if t <= 0.0 { 1.0 } else { 1.0 + 0.2 * (-6.5 * t).exp() * (15.0 * t).cos() } }

/// What stands never stops altogether: each a little after the one before, between -1 and 1, once the page has come.
pub fn breath(t: f32, from: f32, i: f32) -> f32 { ((t - from) / 1.2).clamp(0.0, 1.0) * ((t - from) * 2.6 - i * 0.62).sin() }

/// The ball: it falls on the first of its `stops` (when it lands there, where), hops from each to the next, and on the last
/// one it goes on hopping, never over `roof`. `r` is how large it is; `top` where it falls from.
pub fn ball(ui: &Ui, t: f32, stops: &[(f32, Pos2)], r: f32, top: f32, roof: f32) {
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else { return };
    let falls = 0.5;
    if t < first.0 - falls { return }
    // How far under its foot what it is on gives, how high a hop of so long goes: as a thing thrown does, no higher than the page.
    let thrown = |lasts: f32, from: f32| (lasts * lasts * 780.0 * (r / 13.0)).min((from - top).max(30.0) * 0.86);
    let (at, speed, since) = if t < first.0 {
        let k = 1.0 - (first.0 - t) / falls;
        (pos2(first.1.x, top - 3.0 * r + (first.1.y - top + 3.0 * r) * k * k), 1.6 * k, f32::MAX)
    } else if t < last.0 {
        let i = stops.iter().rposition(|s| s.0 <= t).unwrap_or(0);
        let (a, b) = (stops[i], stops[i + 1]);
        let (lasts, u) = (b.0 - a.0, (t - a.0) / (b.0 - a.0));
        let high = thrown(lasts, a.1.y.min(b.1.y));
        (pos2(a.1.x + (b.1.x - a.1.x) * u, a.1.y + (b.1.y - a.1.y) * u - 4.0 * high * u * (1.0 - u)), (1.0 - 2.0 * u).abs() * (high / 90.0).min(1.6), t - a.0)
    } else {
        // Two hops ever smaller, then one now and then.
        let gone = t - last.0;
        let (since, lasts, high) = if gone < 0.46 { (gone, 0.46, 5.0) } else if gone < 0.76 { (gone - 0.46, 0.3, 2.2) } else {
            let round = (gone - 0.76) % 1.7;
            if round < 0.9 { (9.0, 0.0, 0.0) } else if round < 1.4 { (round - 0.9, 0.5, 4.2) } else { (round - 1.4, 0.3, 1.5) }
        };
        let high = high * ((last.1.y - 2.0 * r - roof) / (5.0 * r)).clamp(0.2, 1.0);
        let u = if lasts > 0.0 { (since / lasts).min(1.0) } else { 0.0 };
        (last.1 - vec2(0.0, 4.0 * high * r * u * (1.0 - u)), if lasts > 0.0 { (1.0 - 2.0 * u).abs() * 0.7 } else { 0.0 }, if lasts > 0.0 { since } else { 9.0 })
    };
    // Drawn out by its speed, flat for a moment where it lands.
    let flat = (1.0 - since / 0.09).max(0.0) * 0.3;
    let tall = (1.0 + 0.16 * speed.min(1.6)) * (1.0 - flat);
    let size = vec2(r / tall.sqrt() * (1.0 + flat * 0.4), r * tall);
    let centre = at - vec2(0.0, size.y);
    block::split(&block::painter(ui), |p| { p.add(egui::Shape::ellipse_filled(centre, size, ink())); });
}

/// Words that rise into their line one after the other, from under it, from the moment `t` counts from. As large as `size`, or
/// as `room` lets them be.
#[allow(clippy::too_many_arguments)]
pub fn rising(ui: &Ui, at: Pos2, side: Align2, text: &str, size: f32, weight: u16, colour: fn() -> Color, room: f32, t: f32) {
    if t <= 0.0 { return }
    let size = size * (room / width(ui, text, size, weight).max(1.0)).min(1.0);
    let whole = galley1(ui, text, size, weight, Color::WHITE, f32::INFINITY);
    let line = side.anchor_size(at, whole.size());
    let (words, space) = (text.split(' ').collect::<Vec<_>>(), width(ui, " ", size, weight));
    let mut x = line.left();
    let p = block::painter(ui);
    // Nothing of a word is seen before it is over its line's foot.
    let p = p.with_clip_rect(line.expand2(vec2(40.0, size * 0.08)).intersect(p.clip_rect()));
    for (i, word) in words.iter().enumerate() {
        let k = glide(t - 0.07 * i as f32, 0.55);
        let g = galley1(ui, word, size, weight, Color::WHITE, f32::INFINITY);
        let w = g.size().x;
        let y = line.top() + (1.0 - k) * line.height() * 1.05;
        block::split(&p, |p| { p.galley_with_override_text_color(pos2(x, y), g.clone(), fade(colour(), (k * 1.6).min(1.0)).into()); });
        x += w + space;
    }
}

/// The colour of the page to come, growing from where it was asked for until it is all there is.
pub fn wipe(ui: &Ui, from: Pos2, k: f32, colour: Color) {
    let window = ui.ctx().viewport_rect();
    let far = [window.left_top(), window.right_top(), window.left_bottom(), window.right_bottom()].into_iter().map(|c| c.distance(from)).fold(0.0, f32::max);
    // Slow, then all at once, with a rim a little ahead of it.
    let e = k * k * (3.0 - 2.0 * k);
    let p = block::painter(ui);
    let rim = ((k * 1.25).min(1.0)).powi(2);
    p.circle_filled(from, (far + 40.0) * rim, fade(colour, 0.35));
    p.circle_filled(from, (far + 40.0) * e, colour);
}

/// A number between 0 and 1 for a place, the same at every frame.
pub fn chance(i: u32) -> f32 { ((i.wrapping_add(7).wrapping_mul(2_654_435_761) ^ 0x9e37_79b9).wrapping_mul(3_266_489_917) >> 8) as f32 / (1u32 << 24) as f32 }

/// How much a thing twinkles now, `i` its place.
pub fn twinkle(t: f32, i: u32) -> f32 { (t * (1.4 + 1.8 * chance(i)) + chance(i + 999) * TAU).sin() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_up_goes_past_its_place_then_stays_there() {
        assert_eq!(bounce(-1.0), 0.0);
        let most = (0..200).map(|i| bounce(i as f32 / 100.0)).fold(0.0, f32::max);
        assert!((1.05..1.25).contains(&most), "{most}");
        assert!((bounce(1.6) - 1.0).abs() < 0.01 && (pop(2.0) - 1.0).abs() < 0.001 && shaken(1.0).abs() < 0.001);
        assert!((0..500).all(|i| (0.0..1.0).contains(&chance(i))));
    }
}
