//! The pictures of cubes, kept as the triangles they make: a page of cases is dozens of them, each hundreds of faces that
//! say the same thing at every frame. A picture is made around the origin, then only placed: at rest nothing of it is
//! worked out again, and while a page scrolls its points only move.
use egui::epaint::{RectShape, TessellationOptions, Tessellator, Vertex};
use egui::{Mesh, Pos2, Shape, Ui, Vec2};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

struct Picture {
    /// What it shows, and the pass it was last painted in.
    state: u64,
    seen: u64,
    plain: Mesh,
    /// The shapes egui lays on the screen's own pixels, by their first point: worked out again wherever the picture goes.
    snapped: Vec<(usize, Shape)>,
    placed: Arc<Mesh>,
    /// Those of the place before: what was last on the screen is kept until the next frame is drawn (`turn`), so that the
    /// new ones are written over these.
    spare: Arc<Mesh>,
    /// How many of the two still are of another picture.
    stale: u8,
    at: Vec2,
    opacity: f32,
}

#[derive(Default)]
struct Kept {
    pictures: HashMap<u64, Picture>,
    pass: u64,
    drawing: Option<Drawing>,
}

/// What makes the triangles, as egui is told to, and where it writes them before they go in their place.
struct Drawing {
    to: (f32, TessellationOptions),
    tessellator: Tessellator,
    scratch: Mesh,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::default();
}

/// How many passes a picture out of sight stays, and past how many of them only those in sight do, or that were a moment
/// ago (egui may draw a frame twice, and a page not be there the first time).
const STAY: u64 = 240;
const MANY: usize = 160;

/// A pass begins: what was not painted in a while is forgotten.
pub fn begin() {
    KEPT.with_borrow_mut(|k| {
        k.pass += 1;
        let (pass, many) = (k.pass, k.pictures.len() > MANY);
        if many || pass % 64 == 0 { k.pictures.retain(|_, p| p.seen + if many { 4 } else { STAY } >= pass) }
    })
}

/// Whether egui moves a shape onto the pixels: the rectangles, and the lines straight across or down (within the hair its
/// place on the screen rounds off).
fn snaps(s: &Shape) -> bool {
    match s {
        Shape::Rect(_) => true,
        Shape::LineSegment { points: [a, b], .. } => (a.x - b.x).abs() < 1e-3 || (a.y - b.y).abs() < 1e-3,
        _ => false,
    }
}

fn coloured(v: &Vertex, opacity: f32) -> egui::Color32 { if opacity < 1.0 { v.color.gamma_multiply(opacity) } else { v.color } }

impl Picture {
    fn make(&mut self, drawing: &mut Drawing, shapes: Vec<Shape>) {
        self.plain.clear();
        self.snapped.clear();
        for s in shapes {
            if snaps(&s) { self.snapped.push((self.plain.vertices.len(), s.clone())) }
            drawing.tessellator.tessellate_shape(s, &mut self.plain);
        }
        (self.at, self.stale) = (Vec2::NAN, 2);
    }

    /// Its triangles at `at`: the last ones when nothing changed.
    fn place(&mut self, drawing: &mut Drawing, at: Vec2, opacity: f32) -> Arc<Mesh> {
        if self.at == at && self.opacity == opacity { return self.placed.clone() }
        (self.at, self.opacity) = (at, opacity);
        std::mem::swap(&mut self.placed, &mut self.spare);
        if Arc::get_mut(&mut self.placed).is_none() { self.placed = Arc::default() }
        let Some(to) = Arc::get_mut(&mut self.placed) else { return self.placed.clone() };
        if self.stale > 0 || to.indices.len() != self.plain.indices.len() { to.indices.clone_from(&self.plain.indices) }
        self.stale = self.stale.saturating_sub(1);
        to.vertices.clear();
        to.vertices.extend(self.plain.vertices.iter().map(|v| Vertex { pos: v.pos + at, uv: v.uv, color: coloured(v, opacity) }));
        let Drawing { tessellator, scratch, .. } = drawing;
        for (first, s) in &self.snapped {
            scratch.clear();
            match s {
                Shape::LineSegment { points, stroke } => tessellator.tessellate_line_segment(points.map(|p| p + at), *stroke, scratch),
                Shape::Rect(r) => tessellator.tessellate_rect(&RectShape { rect: r.rect.translate(at), ..r.clone() }, scratch),
                _ => {}
            }
            for (v, new) in to.vertices[*first..].iter_mut().zip(&scratch.vertices) { *v = Vertex { color: coloured(new, opacity), ..*new } }
        }
        self.placed.clone()
    }
}

fn hash(what: impl Hash) -> u64 { egui::epaint::util::hash(what) }

/// Paints around `centre` the picture `slot` holds, made by `make` around the origin when what it shows (`state`) or the
/// theme changes.
pub fn paint(ui: &Ui, centre: Pos2, slot: impl Hash, state: impl Hash, make: impl FnOnce() -> Vec<Shape>) {
    let (ctx, painter) = (ui.ctx(), ui.painter());
    let opacity = painter.opacity();
    if opacity <= 0.0 { return }
    let to = (ctx.pixels_per_point(), ctx.tessellation_options(|o| *o));
    let state = hash((hash(state), crate::theme::revision(), to.0.to_bits()));
    let mesh = KEPT.with_borrow_mut(|k| {
        let Kept { pictures, pass, drawing } = k;
        if drawing.as_ref().is_none_or(|d| d.to != to) { *drawing = None }
        let drawing = drawing.get_or_insert_with(|| Drawing { to, tessellator: Tessellator::new(to.0, to.1, [1, 1], vec![]), scratch: Mesh::default() });
        let picture = pictures.entry(hash(slot)).or_insert_with(|| Picture { state: !state, seen: 0, plain: Mesh::default(), snapped: vec![], placed: Arc::default(), spare: Arc::default(), stale: 2, at: Vec2::NAN, opacity: 1.0 });
        picture.seen = *pass;
        if picture.state != state {
            picture.state = state;
            picture.make(drawing, make());
        }
        picture.place(drawing, centre.to_vec2(), opacity)
    });
    if mesh.is_empty() { return }
    // Its colours are already as pale as what is around it: egui would copy it to make them so.
    let mut whole = painter.clone();
    whole.set_opacity(1.0);
    whole.add(Shape::Mesh(mesh));
}
