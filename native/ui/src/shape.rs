//! The app's shapes: everything is a pebble (a bar, a button, a card), full-round when it is small, and two that belong
//! together melt into each other. egui fills a rounded box by itself; what is hollow (a fillet, a neck) is a mesh here.
use crate::theme::Color;
use egui::epaint::{Color32, CornerRadius, Mesh, Vertex, WHITE_UV};
use egui::{Painter, Pos2, Rect, Vec2, pos2, vec2};
use std::f32::consts::FRAC_PI_2;

/// How round the corners of something `h` tall are: its ends whole while it is small, softer as it grows.
pub fn round(h: f32) -> f32 { (h / 2.0).min(14.0 + 0.29 * h).min(if crate::kit::phone() { 44.0 } else { 52.0 }) }

/// Corners apart: those of the top, then those of the bottom.
pub fn corners(top: f32, bottom: f32) -> CornerRadius {
    let q = |r: f32| r.round().clamp(0.0, 255.0) as u8;
    CornerRadius { nw: q(top), ne: q(top), sw: q(bottom), se: q(bottom) }
}

/// A pebble: `rect` with the corners its size asks for.
pub fn pebble(painter: &Painter, rect: Rect, colour: Color) { crate::surface::fill(painter, rect, round(rect.height().min(rect.width())), colour) }

/// Adds to a mesh what lies between two lines of points, `far` left out of the colour when `soft`.
fn strip(mesh: &mut Mesh, near: &[Pos2], far: &[Pos2], colour: Color32, soft: bool) {
    let from = mesh.vertices.len() as u32;
    for (a, b) in near.iter().zip(far) {
        mesh.vertices.push(Vertex { pos: *a, uv: WHITE_UV, color: colour });
        mesh.vertices.push(Vertex { pos: *b, uv: WHITE_UV, color: if soft { Color32::TRANSPARENT } else { colour } });
    }
    for i in 0..near.len().saturating_sub(1) as u32 {
        let k = from + 2 * i;
        mesh.indices.extend([k, k + 1, k + 2, k + 2, k + 1, k + 3]);
    }
}

/// A quarter of a circle, from `from` a quarter turn on, `r` from `centre`.
fn arc(centre: Pos2, r: f32, from: f32, by: f32) -> Vec<Pos2> {
    let n = (r * by.abs() / 3.0).ceil().clamp(4.0, 48.0) as usize;
    (0..=n).map(|i| centre + r * Vec2::angled(from + by * i as f32 / n as f32)).collect()
}

/// Fills the hollow corner two edges make at `corner`, as rounded as `r`; the hollow opens to `side` (its signs).
pub fn fillet(painter: &Painter, corner: Pos2, r: f32, side: Vec2, colour: Color) {
    if r < 0.5 || colour.a <= 0.001 { return }
    let side = vec2(side.x.signum(), side.y.signum());
    let feather = 1.0 / painter.ctx().pixels_per_point();
    let centre = corner + side * r;
    let turn = |radius: f32| -> Vec<Pos2> { arc(Pos2::ZERO, r, 0.0, FRAC_PI_2).into_iter().map(|p| centre - vec2(p.x * side.x, p.y * side.y) * (radius / r)).collect() };
    let (near, far) = (turn(r + feather / 2.0), turn(r - feather / 2.0));
    let colour: Color32 = colour.into();
    let mut mesh = Mesh::default();
    // A fan from the corner, a hair under the two edges, which are soft themselves.
    strip(&mut mesh, &near, &vec![corner - side * feather; near.len()], colour, false);
    strip(&mut mesh, &near, &far, colour, true);
    painter.add(mesh);
}

/// Lets what has gone up past the top of `room` go out softly there, `k` of it.
pub fn dim_top(painter: &Painter, room: Rect, k: f32, colour: Color) {
    let mut mesh = Mesh::default();
    for (y, c) in [(room.top() - 1.0, crate::theme::fade(colour, k)), (room.top() + 28.0, crate::theme::fade(colour, 0.0))] {
        for x in [room.left(), room.right()] { mesh.vertices.push(Vertex { pos: pos2(x, y), uv: WHITE_UV, color: c.into() }) }
    }
    mesh.indices.extend([0, 1, 2, 2, 1, 3]);
    painter.add(mesh);
}

/// Lets what goes on under the end of `room`, down to `end`, go out softly in `colour`.
pub fn dim(painter: &Painter, room: Rect, end: f32, colour: Color) {
    let h = (end - room.bottom()).clamp(0.0, 32.0);
    if h < 0.5 { return }
    let mut mesh = Mesh::default();
    let y = room.bottom() - h;
    // And the row of pixels its end is in.
    for (y, c) in [(y, crate::theme::fade(colour, 0.0)), (room.bottom(), colour), (room.bottom() + 1.0, colour)] {
        for x in [room.left(), room.right()] { mesh.vertices.push(Vertex { pos: pos2(x, y), uv: WHITE_UV, color: c.into() }) }
    }
    mesh.indices.extend([0, 1, 2, 2, 1, 3, 2, 3, 4, 4, 3, 5]);
    painter.with_clip_rect(painter.clip_rect().expand(1.0)).add(mesh);
}

/// How far over what they stand near the pebbles of a row float.
pub fn lift() -> f32 { if crate::kit::phone() { 12.0 } else { 22.0 } }

/// A row of bars over the page's colour, the last one belonging to it: where each stands, across `from` to `to`.
#[derive(Clone, Copy)]
pub struct Row {
    from: f32,
    to: f32,
    wide: f32,
    step: f32,
    n: f32,
}

impl Row {
    /// `n` of them, the last one against the window's side at `to`.
    pub fn new(from: f32, to: f32, n: usize) -> Self {
        let gap = if crate::kit::phone() { 8.0 } else { 14.0 };
        // The hollow at the foot of the last one keeps it a little farther.
        let wide = ((to - from) - gap * n as f32 - gap * 0.6) / (n as f32 + 0.2);
        Self { from, to, wide, step: wide + gap, n: n as f32 }
    }

    /// The width of one.
    pub fn wide(&self) -> f32 { self.wide }

    /// The two sides of the one at `place` from the left, which may be on its way, or past an end.
    pub fn at(&self, place: f32) -> (f32, f32) {
        let last = self.n - 1.0;
        let own = |place: f32| (self.from + self.step * place, self.from + self.step * place + self.wide);
        let end = (self.to - self.wide * 1.2, self.to);
        if place >= last { return (end.0 + (place - last) * (self.to - end.0), end.1 + (place - last) * (self.to - end.0)) }
        let k = (place - last + 1.0).clamp(0.0, 1.0);
        let one = own(place.min(last - 1.0).max(-9.0));
        (one.0 + (end.0 - one.0) * k, one.1 + (end.1 - one.1) * k)
    }

    /// The bar at `place`, its top at `top`: floating over `floor`, or melting into what is there as it comes to the end.
    /// Answers the room it takes.
    pub fn bar(&self, painter: &Painter, place: f32, top: f32, floor: f32, colour: Color) -> Rect {
        let (left, right) = self.at(place);
        let melts = (place - self.n + 2.0).clamp(0.0, 1.0);
        // Coming off, its hollow closes, then its foot rounds as it rises.
        let (joined, free) = ((melts * 2.0 - 1.0).max(0.0), (1.0 - melts * 2.0).max(0.0));
        let bottom = floor - lift() * free;
        let rect = Rect::from_min_max(pos2(left, top), pos2(right, bottom.max(top)));
        if melts > 0.0 && free <= 0.0 {
            // Down over the corner of what it stands on.
            let under = if right >= self.to - 1.0 {
                let (body, r) = crate::block::body(painter.ctx().viewport_rect(), floor);
                (r + 2.0).min(body.height() - r).max(1.0)
            } else { 1.0 };
            melted(painter, Rect::from_min_max(rect.min, pos2(right, floor + under)), floor, joined, colour);
        } else {
            let r = (rect.width() / 2.0).min(64.0).min(rect.height() / 2.0);
            painter.rect_filled(rect, corners(r, r * free), colour);
        }
        rect
    }

    /// Where what is written on a bar begins: the middle of its round top.
    pub fn head(rect: Rect) -> f32 { rect.top() + (rect.width() * 0.44).clamp(24.0, 46.0).min(rect.height() / 2.0) }
}

/// The higher left side of a block, `rect` over its edge: round at its right, hollow where it comes down to the rest.
pub fn hill(painter: &Painter, rect: Rect, colour: Color) {
    let (r, h) = (soft(), rect.height());
    // Two arcs of the same round, one into the other: each a quarter turn where it is high enough, less where it is low,
    // which makes of it a slope, then nothing.
    let turn = (1.0 - (h / (2.0 * r)).min(1.0)).acos();
    let (top, foot) = (pos2(rect.right() - r * turn.sin(), rect.top()), pos2(rect.right() + r * turn.sin(), rect.bottom()));
    let mut line = vec![pos2(top.x - 1.0, top.y)];
    line.extend(arc(top + vec2(0.0, r), r, -FRAC_PI_2, turn));
    line.extend(arc(foot - vec2(0.0, r), r, FRAC_PI_2 + turn, -turn));
    let feather = 1.0 / painter.ctx().pixels_per_point();
    // Out of it, across the line: up at its two ends, to the right where it is upright.
    let out = |i: usize| {
        let along = line[(i + 1).min(line.len() - 1)] - line[i.saturating_sub(1)];
        vec2(along.y, -along.x).normalized()
    };
    let (near, far): (Vec<Pos2>, Vec<Pos2>) = (0..line.len()).map(|i| (line[i] - out(i) * feather / 2.0, line[i] + out(i) * feather / 2.0)).unzip();
    let (within, fill) = (Rect::from_min_max(rect.min - vec2(feather, feather), pos2(foot.x + feather, rect.bottom() + UNDER)), colour);
    let painter = painter.with_clip_rect(within.intersect(painter.clip_rect()));
    // At the window's side it is as round as what it stands on, however low it is.
    let body = painter.with_clip_rect(Rect::from_min_max(painter.clip_rect().min, pos2(top.x, painter.clip_rect().bottom())));
    body.rect_filled(Rect::from_min_max(rect.min, pos2(top.x + 2.0, rect.bottom() + UNDER + 2.0)), CornerRadius { nw: hill_round(h).round() as u8, ..CornerRadius::ZERO }, colour);
    let colour: Color32 = fill.into();
    let mut mesh = Mesh::default();
    let down: Vec<Pos2> = near.iter().map(|p| pos2(p.x, rect.bottom())).collect();
    strip(&mut mesh, &near, &down, colour, false);
    strip(&mut mesh, &near, &far, colour, true);
    // Down into what it stands on, to the side of it alone.
    strip(&mut mesh, &[pos2(top.x, rect.bottom()), pos2(rect.right(), rect.bottom())], &[pos2(top.x, rect.bottom() + UNDER), pos2(rect.right(), rect.bottom() + UNDER)], colour, false);
    painter.with_clip_rect(Rect::from_min_max(pos2(top.x, painter.clip_rect().top()), painter.clip_rect().max)).add(mesh);
}

/// How far a hill goes down into what it stands on, and how round that leaves its corner at the window's side.
pub const UNDER: f32 = 60.0;
pub fn hill_round(height: f32) -> f32 { soft().min((height + UNDER) / 2.0) }

/// How round the largest shapes are.
pub fn soft() -> f32 { if crate::kit::phone() { 36.0 } else { 64.0 } }

/// What stands on something it belongs to: `rect`, round at its top, going down into what it lies on at `floor`, hollow
/// where it meets it at its left (`melts` of the hollow, from none to all).
fn melted(painter: &Painter, rect: Rect, floor: f32, melts: f32, colour: Color) {
    let (r, tall) = ((rect.width() / 2.0).min(56.0), (floor - rect.top()).max(0.0));
    let hollow = r.min(tall / 2.0) * melts;
    painter.rect_filled(rect, corners(r.min(tall - hollow), 0.0), colour);
    fillet(painter, pos2(rect.left(), floor), hollow, vec2(-1.0, -1.0), colour);
}

/// What joins two pebbles standing side by side, grown by `k`.
pub fn neck(ctx: &egui::Context, left: Rect, right: Rect, k: f32, colour: Color) -> egui::Shape {
    let (k, r) = (k.clamp(0.0, 1.0), round(left.height().min(left.width())));
    if k < 0.02 { return egui::Shape::Noop }
    let (gap, mid, middle) = (right.left() - left.right(), (left.right() + right.left()) / 2.0, left.center().y);
    let f = 0.7 * r;
    let across = r + gap / 2.0;
    let down = ((r + f).powi(2) - across * across).max(0.0).sqrt();
    let feather = 1.0 / ctx.pixels_per_point();
    let colour: Color32 = colour.into();
    let mut mesh = Mesh::default();
    // Half of it, then the other upside down: the arc that lies in the hollow, down to the middle.
    for up in [1.0f32, -1.0] {
        let y = middle - up * (left.height() / 2.0 - r);
        let centre = pos2(mid, y - up * down);
        let half = (across / (r + f)).asin();
        let line = |radius: f32| -> Vec<Pos2> { arc(Pos2::ZERO, radius, FRAC_PI_2 - half, 2.0 * half).into_iter().map(|p| centre + vec2(p.x, p.y * up)).collect() };
        // Grown: from the middle out to its place.
        let grown = |p: Pos2| pos2(p.x, middle + (p.y - middle) * k);
        let near: Vec<Pos2> = line(f + feather / 2.0);
        let far: Vec<Pos2> = near.iter().map(|p| *p - vec2(0.0, up * feather)).map(grown).collect();
        let near: Vec<Pos2> = near.into_iter().map(grown).collect();
        let deep: Vec<Pos2> = near.iter().map(|p| pos2(p.x, middle)).collect();
        strip(&mut mesh, &near, &deep, colour, false);
        strip(&mut mesh, &near, &far, colour, true);
    }
    mesh.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_things_are_round_and_large_ones_soft() {
        assert_eq!(round(40.0), 20.0);
        assert!(round(116.0) < 58.0 && round(116.0) > 40.0);
        assert_eq!(round(900.0), 52.0);
    }
}
