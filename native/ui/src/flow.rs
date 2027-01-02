//! One of several tiles is chosen, and the colour is a liquid that stands in it: another one chosen, it is drawn to it,
//! goes through what lies between them by a neck that thins and breaks, and fills it, pushing its far side a little as it
//! comes to rest. Nothing else of the tiles moves. A finger draws it along, as far as it goes itself (`choose`).
//! Two drops that come close melt into one (the smooth least of their distances); what they make is cut out of a grid
//! each frame, for as long as it flows.
use crate::spring::Spring;
use crate::theme::*;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::layers::ShapeIdx;
use egui::{Color32, Id, Painter, Pos2, Rect, Shape, Ui, Vec2, vec2};
use std::cell::RefCell;

/// From how far two drops are drawn to each other.
const DRAWN: f32 = 20.0;
/// How far a tile's side is pushed at the most by what comes into it.
const PUSHED: f32 = 5.0;

/// What takes it from one tile to the other, from none of the way to all: it goes a little past it, then settles.
fn way(e: f32) -> Spring { Spring::with(e, 84.0, 0.74) }

/// Where it stands, kept from a frame to the next.
#[derive(Clone, Copy)]
struct Kept {
    frame: u64,
    /// The tile it goes to, and the one it comes from: which, and where.
    to: (u64, Rect),
    from: (u64, Rect),
    /// How far on its way it is, from none to all, and a little past it.
    e: Spring,
    /// Until which frame it goes where a finger takes it, whatever is chosen.
    led: u64,
}

impl Kept {
    fn flows(&self) -> bool { !self.e.settled() || self.e.value != 1.0 }

    /// It goes back where it comes from, from where it is.
    fn turned(self) -> Self { Self { to: self.from, from: self.to, e: self.e.turned(), ..self } }

    /// `tile`, its far side pushed by what fills it, while it goes past its rest.
    fn pushed(&self, tile: Rect) -> Rect {
        let (way, past) = (self.to.1.center() - self.from.1.center(), self.e.value - 1.0);
        let wide = if way.x.abs() > way.y.abs() { tile.width() } else { tile.height() };
        let by = (past * wide * 0.5).clamp(-PUSHED, PUSHED) * if way.x.abs() > way.y.abs() { vec2(way.x.signum(), 0.0) } else { vec2(0.0, way.y.signum()) };
        // The side it came in by follows, less.
        let (low, high) = (by.min(Vec2::ZERO), by.max(Vec2::ZERO));
        if past <= 0.0 { tile } else { Rect::from_min_max(tile.min + low + high * 0.3, tile.max + high + low * 0.3) }
    }
}

/// A group of tiles of which one is chosen, being drawn: `begin`, its tiles, `end`.
pub struct Flow {
    id: Id,
    painter: Painter,
    /// The places kept under what is written on the tiles: for the tiles, then for the liquid.
    under: [ShapeIdx; 2],
    was: Option<Kept>,
    tiles: RefCell<Vec<(u64, Rect, bool)>>,
}

impl Flow {
    pub fn begin(ui: &Ui, id: impl std::hash::Hash + std::fmt::Debug) -> Self {
        let id = Id::unique(id).with("flow");
        let (painter, frame) = (ui.painter().clone(), ui.ctx().cumulative_frame_nr());
        let mut was = ui.data(|d| d.get_temp::<Kept>(id)).filter(|k| k.frame + 1 >= frame && !crate::turn::arrives());
        // On its way before anything is written: the words are cut where it is now. A frame laid out twice is one frame.
        if let Some(k) = was.as_mut().filter(|k| k.flows() && k.frame != frame && k.led < frame) { k.e.step(ui.input(|i| i.stable_dt).min(1.0 / 30.0)); }
        Self { id, under: [painter.add(Shape::Noop), painter.add(Shape::Noop)], painter, was, tiles: RefCell::default() }
    }

    pub fn id(&self) -> Id { self.id }

    /// One of its tiles, and what to write on it with.
    pub fn tile(&self, key: impl std::hash::Hash, at: Rect, on: bool) -> Ink {
        let key = egui::util::hash(key);
        self.tiles.borrow_mut().push((key, at, on));
        match &self.was {
            Some(k) if k.flows() => Ink { on, liquid: Some(Liquid::new(k)) },
            Some(k) => Ink { on: k.to.0 == key, liquid: None },
            None => Ink { on, liquid: None },
        }
    }

    pub fn end(self, ui: &Ui) {
        let (tiles, frame) = (self.tiles.into_inner(), ui.ctx().cumulative_frame_nr());
        let ground = |pushed: &dyn Fn(u64, Rect) -> Rect| Shape::Vec(tiles.iter().map(|(key, at, _)| pebble(pushed(*key, *at), track())).collect());
        self.painter.set(self.under[0], ground(&|_, at| at));
        let Some(&(key, at, _)) = tiles.iter().find(|t| t.2) else { return ui.data_mut(|d| { d.remove::<Kept>(self.id); }) };
        // Scrolled, or the window resized: both tiles are where they are now.
        let place = |(key, at): (u64, Rect)| (key, tiles.iter().find(|t| t.0 == key).map_or(at, |t| t.1));
        let mut k = match self.was {
            None => Kept { frame, to: (key, at), from: (key, at), e: way(1.0), led: 0 },
            Some(k) if k.led >= frame => k,
            // Taken back on its way: it goes back from where it is.
            Some(k) if k.to.0 != key && k.from.0 == key && k.flows() => k.turned(),
            Some(k) if k.to.0 != key => {
                let mut e = way(0.0);
                e.to(1.0);
                Kept { to: (key, at), from: k.to, e, ..k }
            }
            Some(k) => k,
        };
        (k.to, k.from) = (place(k.to), place(k.from));
        k.frame = frame;
        if k.flows() {
            ui.ctx().request_repaint();
            self.painter.set(self.under[0], ground(&|key, at| if key == k.to.0 { k.pushed(at) } else { at }));
        }
        self.painter.set(self.under[1], if k.e.value < 1.0 { Liquid::new(&k).mesh(1.0 / ui.ctx().pixels_per_point(), acc().into()).into() } else { pebble(k.pushed(k.to.1), acc()) });
        ui.data_mut(|d| d.insert_temp(self.id, k));
    }

    /// A finger draws it `far` of the way to the tile `to`, from `from`: it is there in the next frames, until it is let go.
    fn lead(&mut self, ui: &Ui, from: (u64, Rect), to: (u64, Rect), far: f32) {
        let frame = ui.ctx().cumulative_frame_nr();
        self.was = Some(Kept { frame, from, to, e: way(far.clamp(0.0, 0.999)), led: frame + 1 });
    }

    /// Let go: on to the tile it was drawn to, at `speed` of the way a second, or back.
    fn let_go(&mut self, ui: &Ui, on: bool, speed: f32) {
        let Some(k) = self.was.as_mut() else { return };
        k.e.fling(1.0, speed.clamp(-9.0, 9.0));
        // What it is for is chosen by the next frame.
        k.led = if on { ui.ctx().cumulative_frame_nr() } else { 0 };
    }
}

/// Choices side by side, each a pebble of `at`, the colour in the one chosen: pressed, another has it; a finger takes it
/// along to the one beside. The one chosen now, if it is another.
pub fn choose(ui: &mut Ui, at: Rect, id: &str, names: &[(String, bool)]) -> Option<usize> {
    const GAP: f32 = 8.0;
    const PAD: f32 = 14.0;
    let (n, chosen) = (names.len().max(1), names.iter().position(|x| x.1)?);
    let w = (at.width() - GAP * (n - 1) as f32) / n as f32;
    let tiles: Vec<(u64, Rect)> = (0..n).map(|i| (egui::util::hash(i), Rect::from_min_size(at.min + vec2((w + GAP) * i as f32, 0.0), vec2(w, at.height())))).collect();
    // All as large, the longest in its tile.
    let long = names.iter().map(|x| crate::press::width(ui, &x.0, 16.0, 600)).fold(1.0, f32::max);
    let size = (16.0 * (w - 2.0 * PAD) / long).clamp(11.0, 16.0);
    let mut flow = Flow::begin(ui, ("choose", id));
    let under: Vec<egui::Response> = tiles.iter().enumerate().map(|(i, t)| {
        let r = ui.interact(t.1, flow.id.with(i), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, i == chosen, &names[i].0));
        r
    }).collect();
    let mut picked = under.iter().position(egui::Response::clicked).filter(|i| *i != chosen);
    let (key, pitch) = (flow.id.with("along"), w + GAP);
    let mut along = ui.data(|d| d.get_temp::<crate::kit::Along>(key)).or_else(|| crate::kit::Along::begun(ui, &under));
    if let Some(a) = &mut along {
        use crate::kit::Went;
        let to = |by: f32| chosen.checked_add_signed(by.signum() as isize).filter(|i| *i < n);
        match a.follow(ui) {
            Went::Nowhere => {}
            // None beyond the last: it stays where it is.
            Went::By(by) => match to(by) {
                Some(i) => flow.lead(ui, tiles[chosen], tiles[i], by.abs() / pitch),
                None => flow.lead(ui, tiles[chosen], tiles[if chosen == 0 { n - 1 } else { 0 }], 0.0),
            },
            Went::Off { by, speed } => {
                let (far, fast) = (by.abs() / pitch, speed * by.signum() / pitch);
                let on = to(by).filter(|_| far + fast * 0.12 > 0.5);
                flow.let_go(ui, on.is_some(), fast);
                picked = picked.or(on);
                along = None;
            }
            Went::Away => {
                flow.let_go(ui, false, 0.0);
                along = None;
            }
        }
    }
    ui.data_mut(|d| if let Some(a) = along { d.insert_temp(key, a); } else { d.remove::<crate::kit::Along>(key); });
    for (i, ((_, tile), r)) in tiles.iter().zip(&under).enumerate() {
        let words = flow.tile(i, *tile, i == chosen);
        let (over, _) = crate::press::springs(ui, r.id, r.hovered() && !crate::system::android() || r.has_focus(), r.is_pointer_button_down_on());
        let g = crate::words::laid(ui.ctx(), &names[i].0, size, 600, crate::words::Fit::Line);
        words.write(ui.painter(), tile.center() - g.size() / 2.0, g, mix(ink2(), ink(), over), on_acc());
    }
    flow.end(ui);
    picked
}

/// What is written on a tile is read on its ground and on the colour, each letter by what is under it as that goes by.
pub struct Ink {
    on: bool,
    liquid: Option<Liquid>,
}

impl Ink {
    /// Writes `words` at `at`, in `off` on the ground and in `on` on the colour.
    pub fn write(&self, painter: &Painter, at: Pos2, words: std::sync::Arc<egui::Galley>, off: Color, on: Color) {
        let Some(liquid) = &self.liquid else { return crate::words::paint(painter, at, words, if self.on { on } else { off }) };
        const STRIP: f32 = 2.0;
        let (size, clip) = (words.size(), painter.clip_rect());
        let under = |i: usize| ((0.5 - liquid.far(at + vec2((i as f32 + 0.5) * STRIP, size.y / 2.0)) / STRIP).clamp(0.0, 1.0) * 4.0).round() / 4.0;
        let strips = (size.x / STRIP).ceil() as usize;
        let mut from = 0;
        for i in 1..=strips {
            // Those alike go together.
            if i < strips && under(i) == under(from) { continue }
            let (left, right) = (if from == 0 { clip.left() } else { at.x + from as f32 * STRIP }, if i == strips { clip.right() } else { at.x + i as f32 * STRIP });
            let strip = Rect::from_min_max(egui::pos2(left, clip.top()), egui::pos2(right, clip.bottom())).intersect(clip);
            crate::words::paint(&painter.with_clip_rect(strip), at, words.clone(), mix(off, on, under(from)));
            from = i;
        }
    }
}

fn pebble(at: Rect, colour: Color) -> Shape { egui::epaint::RectShape::filled(at, crate::surface::radius(crate::shape::round(at.height().min(at.width()))), colour).into() }

/// A drop: a round rectangle.
#[derive(Clone, Copy)]
struct Drop {
    at: Rect,
    r: f32,
}

impl Drop {
    /// How far `p` is from its edge, less than nothing inside.
    fn far(&self, p: Pos2) -> f32 {
        let q = (p - self.at.center()).abs() - self.at.size() / 2.0 + Vec2::splat(self.r);
        q.max(Vec2::ZERO).length() + q.x.max(q.y).min(0.0) - self.r
    }
}

fn ease(x: f32) -> f32 { let x = x.clamp(0.0, 1.0); x * x * (3.0 - 2.0 * x) }
fn part(e: f32, from: f32, to: f32) -> f32 { ((e - from) / (to - from)).clamp(0.0, 1.0) }

/// A tile `k` full of it, from none to all: a drop as small as the neck it comes by, at `enters`, which grows until it is as
/// tall as the tile, and spreads from there, still going as it reaches the far side.
fn filled(tile: Rect, enters: Pos2, neck: f32, k: f32) -> Option<Drop> {
    if k <= 0.0 { return None }
    let half = tile.height().min(tile.width()) / 2.0;
    let inner = tile.shrink(half);
    let stands = enters.clamp(inner.min, inner.max.max(inner.min));
    let (comes, spreads) = (ease(part(k, 0.0, 0.3)), part(k, 0.1, 1.0).powf(1.25));
    let drop = Rect::from_center_size(enters.lerp(stands, comes), Vec2::splat(2.0 * (neck + (half - neck) * comes)));
    let at = Rect::from_min_max(drop.min.lerp(tile.min, spreads), drop.max.lerp(tile.max, spreads));
    let most = at.height().min(at.width()) / 2.0;
    Some(Drop { at, r: most + (crate::shape::round(2.0 * half).min(most) - most) * spreads })
}

/// The liquid on its way: what is left of it in one tile, what the other has, and the neck between them, as far as its head
/// has gone and its tail has not, with half its height.
struct Liquid {
    drops: [Option<Drop>; 2],
    neck: Option<(Pos2, Pos2, f32)>,
    drawn: f32,
}

impl Liquid {
    /// The same whichever way it goes: taken back, it goes through the same shapes.
    fn new(k: &Kept) -> Self {
        let (from, to, e) = (k.from.1, k.pushed(k.to.1), k.e.value.clamp(0.0, 1.0));
        let (leaves, comes) = (1.0 - part(e, 0.0, 0.74), part(e, 0.26, 1.0));
        let r = from.height().min(from.width()).min(to.height()).min(to.width()) * 0.21;
        // From within a tile to within the other, by the sides that look at each other. Far apart, its tail follows closer.
        let inside = |tile: Rect, other: Rect| { let t = tile.shrink(r); other.center().clamp(t.min, t.max) };
        let (out, into) = (inside(from, to), inside(to, from));
        let arrives = 0.36 + 0.26 * part(out.distance(into) - 2.0 * r, 16.0, 120.0);
        let at = |since: f32, until: f32| out.lerp(into, ease(part(e, since, until)));
        let (head, tail) = (at(0.07, arrives), at(1.0 - arrives, 0.93));
        // None of it jumps across as it sets out, nor as the last of it arrives.
        let drawn = DRAWN * ease(part(e, 0.0, 0.3)) * ease(part(1.0 - e, 0.0, 0.3));
        Self { drops: [filled(from, out, r, leaves), filled(to, into, r, comes)], neck: (e > 0.0 && e < 1.0).then_some((tail, head, r)), drawn }
    }

    fn far(&self, p: Pos2) -> f32 {
        let neck = self.neck.map(|(a, b, r)| {
            let way = b - a;
            (p - (a + way * ((p - a).dot(way) / way.length_sq().max(0.001)).clamp(0.0, 1.0))).length() - r
        });
        self.drops.iter().flatten().map(|d| d.far(p)).chain(neck).reduce(|a, b| {
            let near = (self.drawn - (a - b).abs()).max(0.0);
            a.min(b) - if self.drawn > 0.1 { near * near / (4.0 * self.drawn) } else { 0.0 }
        }).unwrap_or(f32::INFINITY)
    }

    /// Its shape, its edge as soft as `feather`.
    fn mesh(&self, feather: f32, colour: Color32) -> Mesh {
        const CELL: f32 = 4.0;
        let mut mesh = Mesh::default();
        let neck = self.neck.map(|(a, b, r)| Rect::from_two_pos(a, b).expand(r));
        let all = self.drops.iter().flatten().map(|d| d.at).chain(neck).fold(Rect::NOTHING, Rect::union).expand(CELL + 2.0);
        if !all.is_finite() || !all.is_positive() { return mesh }
        let (cols, rows) = ((all.width() / CELL).ceil() as usize, (all.height() / CELL).ceil() as usize);
        let at = |x: usize, y: usize| all.min + vec2(x as f32, y as f32) * CELL;
        let far: Vec<f32> = (0..=rows).flat_map(|y| (0..=cols).map(move |x| (x, y))).map(|(x, y)| self.far(at(x, y))).collect();
        let half = feather / 2.0;
        for y in 0..rows {
            // What is whole goes by lines, the rest a triangle at a time.
            let mut whole: Option<usize> = None;
            for x in 0..=cols {
                let corners = (x < cols).then(|| [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)].map(|(x, y)| (at(x, y), far[y * (cols + 1) + x])));
                if corners.is_some_and(|c| c.iter().all(|p| p.1 <= -half)) {
                    whole.get_or_insert(x);
                    continue;
                }
                if let Some(from) = whole.take() { fan(&mut mesh, &[at(from, y), at(x, y), at(x, y + 1), at(from, y + 1)].map(|p| (p, -half)), half, colour) }
                let Some([a, b, c, d]) = corners else { continue };
                if [a, b, c, d].iter().all(|p| p.1 >= half) { continue }
                for t in [[a, b, c], [a, c, d]] {
                    fan(&mut mesh, &cut(&t, |f| -half - f), half, colour);
                    fan(&mut mesh, &cut(&cut(&t, |f| f + half), |f| half - f), half, colour);
                }
            }
        }
        mesh
    }
}

/// What of a shape `keeps`, by how far each of its points is from the edge.
fn cut(shape: &[(Pos2, f32)], keeps: impl Fn(f32) -> f32) -> Vec<(Pos2, f32)> {
    let mut out = Vec::with_capacity(shape.len() + 1);
    for (i, a) in shape.iter().enumerate() {
        let b = &shape[(i + 1) % shape.len()];
        let (ka, kb) = (keeps(a.1), keeps(b.1));
        if ka >= 0.0 { out.push(*a) }
        if (ka > 0.0 && kb < 0.0) || (ka < 0.0 && kb > 0.0) {
            let t = ka / (ka - kb);
            out.push((a.0.lerp(b.0, t), a.1 + (b.1 - a.1) * t));
        }
    }
    out
}

fn fan(mesh: &mut Mesh, shape: &[(Pos2, f32)], half: f32, colour: Color32) {
    if shape.len() < 3 { return }
    let from = mesh.vertices.len() as u32;
    mesh.vertices.extend(shape.iter().map(|(p, f)| Vertex { pos: *p, uv: WHITE_UV, color: colour.gamma_multiply(((half - f) / (2.0 * half)).clamp(0.0, 1.0)) }));
    for i in 1..shape.len() as u32 - 1 { mesh.indices.extend([from, from + i, from + i + 1]) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn it_goes_from_one_tile_to_the_other_whole() {
        let (a, b) = (Rect::from_min_size(pos2(0.0, 0.0), vec2(360.0, 56.0)), Rect::from_min_size(pos2(370.0, 0.0), vec2(360.0, 56.0)));
        let below = a.translate(vec2(0.0, 66.0));
        for (from, to) in [(a, b), (b, a), (a, below), (below, b)] {
            let of = |from: Rect, to: Rect, e: f32| Liquid::new(&Kept { frame: 0, to: (1, to), from: (0, from), e: way(e), led: 0 });
            let at = |e: f32| of(from, to, e);
            // It is all in the one as it sets out, all in the other as it arrives.
            assert!(at(0.0).far(from.center()) < -20.0 && at(0.0).far(to.center()) > 20.0);
            assert!(at(1.0).far(to.center()) < -20.0 && at(1.0).far(from.center()) > 20.0);
            for x in [0.06, 0.5, 0.94] { assert!(at(1.0).far(to.lerp_inside(vec2(x, 0.5))) < -20.0, "the tile is not full at {x}") }
            // Half way, there is some between the two.
            let between = (to.center().clamp(from.min, from.max) + from.center().clamp(to.min, to.max).to_vec2()) / 2.0;
            assert!((0..=20).any(|i| at(i as f32 / 20.0).far(between.to_vec2().to_pos2()) < 0.0));
            // No frame is far from the one before: nothing jumps.
            let big = |e: f32| at(e).mesh(1.0, Color32::WHITE).vertices.len();
            for i in 0..=46 { assert!(big(i as f32 / 46.0) > 20) }
            // Taken back, it is the same liquid going the other way.
            for (e, x) in [0.1, 0.35, 0.5, 0.8].into_iter().flat_map(|e| [-40.0, 0.0, 30.0].map(|x| (e, x))) {
                let p = between.to_vec2().to_pos2() + vec2(x, 3.0);
                assert!((at(e).far(p) - of(to, from, 1.0 - e).far(p)).abs() < 0.01, "at {e}, {x} away");
            }
        }
    }
}
