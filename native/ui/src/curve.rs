//! The edge of the page's colour, drawn by the times themselves: it goes through each of them, high where it was slow, low
//! where it was fast, never over or under two of them on its way from one to the next, and lies flat past its ends.
use crate::block;
use crate::theme::*;
use egui::epaint::{Color32, Mesh, PathShape, PathStroke, Vertex, WHITE_UV};
use egui::{Align2, Painter, Pos2, Rangef, Rect, pos2, vec2};

/// How far over the edge, or under it, what is written of a time is.
const AWAY: f32 = 11.0;
/// The room around it when it is a button.
const PAD: egui::Vec2 = vec2(9.0, 3.0);

pub struct Curve {
    at: Vec<Pos2>,
    slope: Vec<f32>,
}

impl Curve {
    /// Through points from left to right; two on the same place are one.
    pub fn through(points: impl IntoIterator<Item = Pos2>) -> Self {
        let mut at: Vec<Pos2> = vec![];
        for p in points { if at.last().is_none_or(|l| p.x - l.x > 0.5) { at.push(p) } }
        let step: Vec<f32> = at.windows(2).map(|w| (w[1].y - w[0].y) / (w[1].x - w[0].x)).collect();
        // Flat at a crest, at a hollow and at its ends, else halfway between the two slopes there: as supple as it can be
        // without going past its points.
        let slope = (0..at.len()).map(|i| match (i.checked_sub(1).and_then(|i| step.get(i)), step.get(i)) {
            (Some(a), Some(b)) if a * b > 0.0 => a.signum() * ((a + b).abs() / 2.0).min(3.0 * a.abs().min(b.abs())),
            _ => 0.0,
        }).collect();
        Self { at, slope }
    }

    /// How high it is at `x`; none of a curve without a point.
    pub fn y(&self, x: f32) -> Option<f32> {
        let (first, last) = (self.at.first()?, self.at.last()?);
        if x <= first.x { return Some(first.y) }
        if x >= last.x { return Some(last.y) }
        let i = self.at.partition_point(|p| p.x <= x) - 1;
        let (a, b) = (self.at[i], self.at[i + 1]);
        let (h, u) = (b.x - a.x, (x - a.x) / (b.x - a.x));
        let (u2, u3) = (u * u, u * u * u);
        Some((2.0 * u3 - 3.0 * u2 + 1.0) * a.y + (u3 - 2.0 * u2 + u) * h * self.slope[i] + (3.0 * u2 - 2.0 * u3) * b.y + (u3 - u2) * h * self.slope[i + 1])
    }

    /// Its points across `x`, close enough to each other to be seen as one line.
    fn along(&self, x: Rangef) -> Vec<Pos2> {
        let n = (x.span() / 3.0).ceil().max(1.0) as usize;
        (0..=n).filter_map(|i| { let x = x.min + x.span() * i as f32 / n as f32; Some(pos2(x, self.y(x)?)) }).collect()
    }

    /// Fills what is under it across `x`, down to `floor`.
    pub fn fill(&self, painter: &Painter, x: Rangef, floor: f32, colour: Color) {
        let line = self.along(x);
        if line.len() < 2 || colour.a <= 0.001 { return }
        let half = 0.5 / painter.ctx().pixels_per_point();
        let colour: Color32 = colour.into();
        let mut mesh = Mesh::default();
        for (i, p) in line.iter().enumerate() {
            // Its soft edge is as wide on a slope as on the flat; what goes under the floor is not there.
            let (a, b) = (line[i.saturating_sub(1)], line[(i + 1).min(line.len() - 1)]);
            let soft = half * vec2(b.x - a.x, b.y - a.y).length() / (b.x - a.x).max(0.01);
            for (y, c) in [(p.y - soft, Color32::TRANSPARENT), (p.y + soft, colour), (floor, colour)] { mesh.vertices.push(Vertex { pos: pos2(p.x, y.min(floor)), uv: WHITE_UV, color: c }) }
        }
        for i in 0..line.len() as u32 - 1 {
            let k = 3 * i;
            for r in [k, k + 1] { mesh.indices.extend([r, r + 1, r + 3, r + 3, r + 1, r + 4]) }
        }
        painter.add(mesh);
    }

    /// Draws it as a line across `x`.
    pub fn line(&self, painter: &Painter, x: Rangef, width: f32, colour: Color) { painter.add(PathShape::line(self.along(x), PathStroke::new(width, Color32::from(colour)))); }

    /// Where what is said of its point `i` goes, and whether that is under it: over a crest, under a hollow, and on the
    /// open side of a slope.
    pub fn beside(&self, i: usize) -> (f32, bool) {
        let y = self.at[i].y;
        let (a, b) = (i.checked_sub(1).map_or(y, |i| self.at[i].y), self.at.get(i + 1).map_or(y, |p| p.y));
        let last = i + 1 == self.at.len();
        if a <= y && b <= y && a + b < 2.0 * y && !last { return (0.0, true) }
        // The last one has all the room at its right, where the curve lies flat.
        if last && a < y { return (1.0, false) }
        // As far aside as it is steep, going down to the right to the right.
        (self.slope[i].clamp(-1.0, 1.0), false)
    }
}

/// What is written of a time beside the curve: over it on the ground, or in the colour under it (`under`, on its way from
/// one to the other: it goes out on one side and comes in on the other).
pub struct Tag<'a> {
    pub at: Pos2,
    pub lean: f32,
    pub under: f32,
    pub text: &'a str,
    pub size: f32,
    /// How much it is the one told: bolder, in full ink.
    pub lit: f32,
    pub alpha: f32,
    /// Both sides of the curve are the same: it is a line on what is there.
    pub alone: bool,
    /// It can be pressed, and how much it is about to be: a button, faint, then in full.
    pub button: Option<f32>,
}

impl Tag<'_> {
    /// Writes it within `room`; answers where.
    pub fn draw(&self, p: &Painter, room: Rect) -> Rect {
        let (under, k) = (self.under > 0.5, (2.0 * self.under - 1.0).abs());
        let half = self.size * 1.3;
        let x = (self.at.x + self.lean * self.size * 1.4).clamp(room.left() + half, (room.right() - half).max(room.left() + half));
        let weight = if self.lit > 0.5 { 700 } else { 600 };
        // A button keeps its round ends off the curve.
        let away = AWAY + if self.button.is_some() { PAD.y } else { 0.0 };
        let (y, side) = if under { (self.at.y + away, Align2::CENTER_TOP) } else { (self.at.y - away - self.lean.abs() * 2.0, Align2::CENTER_BOTTOM) };
        // On what it lies on: the colour under the edge, the ground over it.
        let near = self.button.unwrap_or(0.0).clamp(0.0, 1.0);
        let shades = || (if under && !self.alone { ink() } else { mix(ink3(), ink(), self.lit.max(near * 0.5)) }, mix(track(), ink(), near), if under { shade_of(1.0) } else { ground() });
        let (said, fill, cut) = if self.alone { shades() } else { on_block_if(under, shades) };
        let rect = side.anchor_size(pos2(x, y), crate::words::laid(p.ctx(), self.text, self.size, weight, crate::words::Fit::Line).size());
        let a = k * self.alpha;
        if self.button.is_some() { crate::surface::fill(p, rect.expand2(PAD * (1.0 + 0.12 * near)), rect.height(), fade(fill, a)) }
        crate::press::label_at(p, pos2(x, y), side, self.text, self.size, weight, fade(mix(said, cut, near), a));
        rect.expand2(PAD)
    }
}

/// Writes `text` beside every point of the curve, or beside the one told (`lit`) alone where they would not all hold; `k`
/// of each is there, `button` when one can be pressed.
#[allow(clippy::too_many_arguments)]
pub fn tell(p: &Painter, room: Rect, curve: &Curve, at: &[Pos2], lit: usize, size: f32, alone: bool, text: impl Fn(usize) -> String, k: impl Fn(usize) -> f32, button: impl Fn(usize) -> Option<f32>) {
    let step = at.windows(2).map(|w| w[1].x - w[0].x).fold(f32::INFINITY, f32::min);
    let all = step > size * 2.5;
    for (i, at) in at.iter().enumerate().filter(|(i, _)| all || *i == lit) {
        let ((lean, under), text) = (curve.beside(i), text(i));
        // The one told is over the curve, under its ball's light.
        Tag { at: *at, lean, under: under as u8 as f32, text: &text, size, lit: (i == lit) as u8 as f32, alpha: k(i), alone, button: button(i) }.draw(p, room);
        if let Some(near) = button(i) { point(p, *at, near, k(i)) }
    }
}

/// The point of a time that can be pressed, `near` as it is about to be.
pub fn point(p: &Painter, at: Pos2, near: f32, k: f32) { if k > 0.02 { p.circle_filled(at, (4.5 + 3.5 * near) * k, on_block_if(false, ink)); } }

/// The ball on the time told, where the curve is.
pub fn ball(p: &Painter, at: Pos2, k: f32) { if k > 0.02 { p.circle_filled(at, if crate::kit::phone() { 7.0 } else { 9.0 } * k, on_block_if(false, ink)); } }

/// A step down from `from` to `to`, its middle at `x`, as gentle as `wide`.
pub fn slope(window: Rangef, x: f32, wide: f32, from: f32, to: f32) -> Curve {
    Curve::through([pos2(window.min.min(x - wide) - 1.0, from), pos2(x - wide / 2.0, from), pos2(x + wide / 2.0, to), pos2(window.max.max(x + wide) + 1.0, to)])
}

/// How far down what stands on the block goes, to hide its edge.
pub fn floor() -> f32 { block::edge() + 60.0 }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_through_its_points_and_never_past_two_of_them() {
        let points = [pos2(0.0, 10.0), pos2(10.0, 90.0), pos2(20.0, 80.0), pos2(30.0, 82.0), pos2(40.0, 5.0)];
        let c = Curve::through(points);
        for p in points { assert!((c.y(p.x).unwrap() - p.y).abs() < 0.001) }
        for w in points.windows(2) {
            let (lo, hi) = (w[0].y.min(w[1].y), w[0].y.max(w[1].y));
            for i in 0..=20 { let y = c.y(w[0].x + i as f32 * 0.5).unwrap(); assert!(y >= lo - 0.001 && y <= hi + 0.001, "{y} out of {lo}..{hi}") }
        }
        assert_eq!((c.y(-50.0), c.y(99.0)), (Some(10.0), Some(5.0)), "flat past its ends");
        assert_eq!(Curve::through([]).y(3.0), None);
    }

    #[test]
    fn a_time_is_written_where_there_is_room_for_it() {
        // Lower on the screen is a larger y: a crest, a hollow, a slope going down, the last one.
        let c = Curve::through([pos2(0.0, 50.0), pos2(10.0, 20.0), pos2(20.0, 60.0), pos2(30.0, 30.0), pos2(40.0, 40.0), pos2(50.0, 55.0)]);
        assert_eq!(c.beside(1), (0.0, false));
        assert_eq!(c.beside(2), (0.0, true));
        assert!(c.beside(4).0 > 0.0 && !c.beside(4).1);
        assert!(!c.beside(5).1, "the last one, the one told, is over the edge");
    }
}
