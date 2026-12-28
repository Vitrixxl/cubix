//! The app's shapes: everything is a pebble (a bar, a button, a card), full-round when it is small, and two that belong
//! together melt into each other. egui fills a rounded box by itself; what is hollow (a neck) is a mesh here.
use crate::block::{Side, Tab};
use crate::theme::Color;
use egui::epaint::{Color32, CornerRadius, Mesh, Vertex, WHITE_UV};
use egui::{Painter, Pos2, Rect, Vec2, pos2, vec2};
use std::f32::consts::FRAC_PI_2;

/// How round the corners of something `h` tall are: its ends whole while it is small, softer as it grows.
pub fn round(h: f32) -> f32 { (h / 2.0).min(14.0 + 0.29 * h).min(if crate::kit::phone() { 44.0 } else { 52.0 }) }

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

/// The page's panel, one with its `tab`. All that is hollow or round there follows one line: where the tab meets the side it
/// goes out of, the hollow is as round as the tab beside it and the `gap` between the two, so that what is left between them
/// is as wide everywhere. Near an end of that side, the corner and the hollow share what is left of it, down to none where the
/// tab is flush with the end.
pub fn panel(painter: &Painter, rect: Rect, round: f32, tab: Option<Tab>, gap: f32, colour: Color) { melted(painter, rect, round, tab, [tab.map_or(0.0, |t| t.round + gap); 2], colour) }

/// The same where what stands on the two sides of the tab is not as round as it: how round each of its hollows is, the one
/// before it first.
pub fn melted(painter: &Painter, rect: Rect, round: f32, tab: Option<Tab>, hollows: [f32; 2], colour: Color) {
    let r = round.min(rect.height() / 2.0).min(rect.width() / 2.0);
    let ink: Color32 = colour.into();
    let Some(tab) = tab else {
        painter.rect_filled(rect, CornerRadius::same(r.round() as u8), ink);
        return;
    };
    let long = match tab.side { Side::Right => rect.height(), Side::Top => rect.width() };
    // It goes with what drains of the side it goes out of.
    let (from, to) = (tab.from.clamp(0.0, long), (tab.from + tab.size).clamp(0.0, long));
    let gone = 1.0 - (to - from) / tab.size.max(1.0);
    let own = tab.round.min(tab.size / 2.0).min(tab.out / 2.0);
    let hollows = hollows.map(|h| h.min(tab.out - own).max(0.0));
    // What is left of the side before the tab, and after it, against what its corner and the hollow ask for.
    let share = |left: f32, hollow: f32| (left / (r + hollow).max(1.0)).clamp(0.0, 1.0);
    let (a, b) = (share(from, hollows[0]), share(long - to, hollows[1]));
    let corner = |k: f32| (r * k.max(gone)).round() as u8;
    let whole = r.round() as u8;
    let corners = match tab.side {
        Side::Right => CornerRadius { nw: whole, sw: whole, ne: corner(a), se: corner(b) },
        Side::Top => CornerRadius { sw: whole, se: whole, nw: corner(a), ne: corner(b) },
    };
    painter.rect_filled(rect, corners, ink);
    let out = own.round() as u8;
    // It begins well inside the panel: nothing shows of where one ends and the other begins.
    let (body, corners) = match tab.side {
        Side::Right => (Rect::from_min_max(pos2(rect.right() - r.max(2.0), rect.top() + from), pos2(rect.right() + tab.out, rect.top() + to)), CornerRadius { nw: 0, sw: 0, ne: out, se: out }),
        Side::Top => (Rect::from_min_max(pos2(rect.left() + from, rect.top() - tab.out), pos2(rect.left() + to, rect.top() + r.max(2.0))), CornerRadius { nw: out, ne: out, sw: 0, se: 0 }),
    };
    if body.width() < 0.5 || body.height() < 0.5 { return }
    painter.rect_filled(body, corners, ink);
    let ends = match tab.side {
        Side::Right => [(pos2(rect.right(), body.top()), vec2(1.0, -1.0)), (pos2(rect.right(), body.bottom()), vec2(1.0, 1.0))],
        Side::Top => [(pos2(body.left(), rect.top()), vec2(-1.0, -1.0)), (pos2(body.right(), rect.top()), vec2(1.0, -1.0))],
    };
    let mut mesh = Mesh::default();
    let feather = 1.0 / painter.ctx().pixels_per_point();
    for ((at, way), r) in ends.into_iter().zip([hollows[0] * a, hollows[1] * b]) { if r > 1.0 { fillet(&mut mesh, at, way, r, feather, ink) } }
    painter.add(mesh);
}

/// Fills the corner two sides make at `at`, open towards `way`, up to a circle of `r` that touches both.
fn fillet(mesh: &mut Mesh, at: Pos2, way: Vec2, r: f32, feather: f32, colour: Color32) {
    let centre = at + way * r;
    // From one side to the other, on the quarter that faces the corner.
    let from = if way.x > 0.0 { std::f32::consts::PI } else { 0.0 };
    let by = if (way.x > 0.0) == (way.y > 0.0) { FRAC_PI_2 } else { -FRAC_PI_2 };
    let edge = arc(centre, r, from, by);
    let toward = |p: &Pos2, d: f32| *p + (*p - centre).normalized() * d;
    let near: Vec<Pos2> = edge.iter().map(|p| toward(p, feather / 2.0)).collect();
    let far: Vec<Pos2> = edge.iter().map(|p| toward(p, -feather / 2.0)).collect();
    // From a little past the corner, under both sides.
    strip(mesh, &near, &vec![at - way; near.len()], colour, false);
    strip(mesh, &near, &far, colour, true);
}

/// A pebble of the row the panel's tab goes along: what is left of it past `clear`, the tab and the gap around it, so that it
/// keeps as far from the tab as from its neighbours.
pub fn beside(painter: &Painter, rect: Rect, round: f32, side: Side, clear: Rect, colour: Color) {
    if !clear.is_positive() || !clear.intersects(rect) { return crate::surface::fill(painter, rect, round, colour) }
    let clip = painter.clip_rect();
    let parts = match side {
        Side::Right => [clip.with_max_y(clear.top()), clip.with_min_y(clear.bottom())],
        Side::Top => [clip.with_max_x(clear.left()), clip.with_min_x(clear.right())],
    };
    for part in parts { if part.intersects(rect) { crate::surface::fill(&painter.with_clip_rect(part), rect, round, colour) } }
}

/// Lets what goes on under the end of `room`, down to `end`, go out softly in `colour`.
pub fn dim(painter: &Painter, room: Rect, end: f32, colour: Color) {
    let h = (end - room.bottom()).clamp(0.0, 32.0);
    if h < 0.5 { return }
    let mut mesh = Mesh::default();
    let y = room.bottom() - h;
    for (y, c) in [(y, crate::theme::fade(colour, 0.0)), (room.bottom(), colour)] {
        for x in [room.left(), room.right()] { mesh.vertices.push(Vertex { pos: pos2(x, y), uv: WHITE_UV, color: c.into() }) }
    }
    mesh.indices.extend([0, 1, 2, 2, 1, 3]);
    painter.add(mesh);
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
