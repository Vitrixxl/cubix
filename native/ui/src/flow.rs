//! One of several tiles is chosen, and the colour is a liquid that stands in it: another one chosen, it is drawn to it,
//! goes through what lies between them by a neck that thins and breaks, and fills it. Nothing else of the tiles moves.
//! Two drops that come close melt into one (the smooth least of their distances); what they make is cut out of a grid
//! each frame, for as long as it flows.
use crate::theme::*;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::layers::ShapeIdx;
use egui::{Color32, Id, Painter, Pos2, Rect, Shape, Ui, Vec2, vec2};
use std::cell::RefCell;

/// How long it takes from one tile to the other.
const LASTS: f32 = 0.46;
/// From how far two drops are drawn to each other.
const DRAWN: f32 = 26.0;

/// Where it stands, kept from a frame to the next.
#[derive(Clone, Copy)]
struct Kept {
    frame: u64,
    /// The tile it goes to, and the one it comes from: which, and where.
    to: (u64, Rect),
    from: (u64, Rect),
    /// How far on its way it is, from none to all.
    e: f32,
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
        if let Some(k) = was.as_mut().filter(|k| k.e < 1.0 && k.frame != frame) { k.e = (k.e + ui.input(|i| i.stable_dt).min(1.0 / 30.0) / LASTS).min(1.0) }
        Self { id, under: [painter.add(Shape::Noop), painter.add(Shape::Noop)], painter, was, tiles: RefCell::default() }
    }

    pub fn id(&self) -> Id { self.id }

    /// One of its tiles, and what to write on it with.
    pub fn tile(&self, key: impl std::hash::Hash, at: Rect, on: bool) -> Ink {
        let key = egui::util::hash(key);
        self.tiles.borrow_mut().push((key, at, on));
        match &self.was {
            Some(k) if k.e < 1.0 => Ink { on, liquid: Some(Liquid::new(k)) },
            Some(k) => Ink { on: k.to.0 == key, liquid: None },
            None => Ink { on, liquid: None },
        }
    }

    pub fn end(self, ui: &Ui) {
        let (tiles, frame) = (self.tiles.into_inner(), ui.ctx().cumulative_frame_nr());
        let ground = tiles.iter().map(|(_, at, _)| pebble(*at, track())).collect();
        self.painter.set(self.under[0], Shape::Vec(ground));
        let Some(&(key, at, _)) = tiles.iter().find(|t| t.2) else { return ui.data_mut(|d| { d.remove::<Kept>(self.id); }) };
        // Scrolled, or the window resized: both tiles are where they are now.
        let place = |(key, at): (u64, Rect)| (key, tiles.iter().find(|t| t.0 == key).map_or(at, |t| t.1));
        let mut k = match self.was {
            None => Kept { frame, to: (key, at), from: (key, at), e: 1.0 },
            // Taken back on its way: it goes back from where it is.
            Some(k) if k.to.0 != key && k.from.0 == key && k.e < 1.0 => Kept { to: k.from, from: k.to, e: 1.0 - k.e, ..k },
            Some(k) if k.to.0 != key => Kept { to: (key, at), from: k.to, e: 0.0, ..k },
            Some(k) => k,
        };
        (k.to, k.from) = (place(k.to), place(k.from));
        k.frame = frame;
        if k.e < 1.0 { ui.ctx().request_repaint() }
        self.painter.set(self.under[1], if k.e < 1.0 { Liquid::new(&k).mesh(1.0 / ui.ctx().pixels_per_point(), acc().into()).into() } else { pebble(k.to.1, acc()) });
        ui.data_mut(|d| d.insert_temp(self.id, k));
    }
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
    fn round(centre: Pos2, r: f32) -> Self { Self { at: Rect::from_center_size(centre, Vec2::splat(2.0 * r)), r } }

    /// How far `p` is from its edge, less than nothing inside.
    fn far(&self, p: Pos2) -> f32 {
        let q = (p - self.at.center()).abs() - self.at.size() / 2.0 + Vec2::splat(self.r);
        q.max(Vec2::ZERO).length() + q.x.max(q.y).min(0.0) - self.r
    }
}

fn ease(x: f32) -> f32 { let x = x.clamp(0.0, 1.0); x * x * (3.0 - 2.0 * x) }
fn part(e: f32, from: f32, to: f32) -> f32 { ((e - from) / (to - from)).clamp(0.0, 1.0) }

/// A tile `k` full of it, from none to all: a drop that comes in by the side turned to `other`, and spreads from there.
fn filled(tile: Rect, other: Pos2, k: f32) -> Option<Drop> {
    if k <= 0.0 { return None }
    let half = tile.height().min(tile.width()) / 2.0;
    // Where the drop stands once it is whole, and where it comes in.
    let inner = tile.shrink(half);
    let stands = other.clamp(inner.min, inner.max.max(inner.min));
    let enters = other.clamp(tile.min, tile.max);
    let (comes, spreads) = (ease(part(k, 0.0, 0.36)), ease(part(k, 0.2, 1.0)));
    let drop = Rect::from_center_size(enters.lerp(stands, comes), Vec2::splat(2.0 * half * comes));
    let at = Rect::from_min_max(drop.min.lerp(tile.min, spreads), drop.max.lerp(tile.max, spreads));
    let most = at.height().min(at.width()) / 2.0;
    Some(Drop { at, r: most + (crate::shape::round(2.0 * half).min(most) - most) * spreads })
}

/// The liquid on its way: what is left of it in one tile, what the other has, and the drop that goes between them.
struct Liquid {
    drops: [Option<Drop>; 3],
    drawn: f32,
}

impl Liquid {
    fn new(k: &Kept) -> Self {
        let (from, to) = (k.from.1, k.to.1);
        let (leaves, comes) = (1.0 - part(k.e, 0.0, 0.74), part(k.e, 0.2, 1.0));
        // By the sides that look at each other.
        let (out, into) = (to.center().clamp(from.min, from.max), from.center().clamp(to.min, to.max));
        let way = ease(part(k.e, 0.06, 0.7));
        let half = from.height().min(from.width()).min(to.height()).min(to.width()) / 2.0;
        let r = half * 0.4 * (std::f32::consts::PI * way).sin().max(0.0);
        let goes = (r > 0.5).then(|| Drop::round(out.lerp(into, way), r));
        // None of it jumps across as it sets out, nor as the last of it arrives.
        let drawn = DRAWN * ease(part(k.e, 0.0, 0.3)) * ease(part(1.0 - k.e, 0.0, 0.3));
        Self { drops: [filled(from, to.center(), leaves), filled(to, from.center(), comes), goes], drawn }
    }

    fn far(&self, p: Pos2) -> f32 {
        self.drops.iter().flatten().map(|d| d.far(p)).reduce(|a, b| {
            let near = (self.drawn - (a - b).abs()).max(0.0);
            a.min(b) - if self.drawn > 0.1 { near * near / (4.0 * self.drawn) } else { 0.0 }
        }).unwrap_or(f32::INFINITY)
    }

    /// Its shape, its edge as soft as `feather`.
    fn mesh(&self, feather: f32, colour: Color32) -> Mesh {
        const CELL: f32 = 4.0;
        let mut mesh = Mesh::default();
        let all = self.drops.iter().flatten().fold(Rect::NOTHING, |a, d| a.union(d.at)).expand(CELL + 2.0);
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
            let at = |e: f32| Liquid::new(&Kept { frame: 0, to: (1, to), from: (0, from), e });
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
        }
    }
}
