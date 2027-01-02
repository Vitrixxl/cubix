//! A thing of a page pressed open on a phone: it leaves its place and grows into the sheet that tells of it, its picture
//! becoming the one there; as the sheet closes it goes back where it was.
use crate::surface::Material;
use crate::theme::{Color, fade, mix};
use egui::emath::TSTransform;
use egui::epaint::ClippedShape;
use egui::layers::ShapeIdx;
use egui::{Id, Pos2, Rect, Ui, pos2, vec2};
use std::cell::{Cell, RefCell};

/// What left its place, as it was drawn there.
#[derive(Clone)]
pub struct Lifted {
    id: Id,
    /// The frame it was last drawn in, and whether enough of it was seen there.
    at: u64,
    seen: bool,
    rect: Rect,
    fill: Color,
    picture: Rect,
    /// How much larger than its picture the cube in 3D is drawn so that the one lies on the other, when it is seen from
    /// above: that one is then, as it leaves.
    top: Option<f32>,
    drawn: Vec<ClippedShape>,
    words: Vec<ClippedShape>,
}

/// The large picture of a sheet: what was painted of it, and where.
#[derive(Clone, Copy)]
struct Large {
    from: usize,
    to: usize,
    rect: Rect,
    /// All of it is seen, not scrolled away.
    whole: bool,
}

thread_local! {
    static WANTED: Cell<Option<Id>> = const { Cell::new(None) };
    static LIFTED: RefCell<Option<Lifted>> = const { RefCell::new(None) };
    static LARGE: Cell<Option<Large>> = const { Cell::new(None) };
    /// The sheet last drawn: the frame, what it is of, whether it came out of it.
    static CAME: Cell<Option<(u64, Id, bool)>> = const { Cell::new(None) };
    /// How far a cube that was seen from above has turned to its usual angle.
    static TURNED: Cell<f32> = const { Cell::new(1.0) };
}

/// Says what the sheet of this frame is of: its place is left empty.
pub fn want(id: Option<Id>) { WANTED.set(id) }
pub fn wanted(id: Id) -> bool { WANTED.get() == Some(id) }

/// How many shapes the layer has.
pub fn painted(ui: &Ui) -> usize { ui.ctx().graphics_mut(|g| g.entry(ui.layer_id()).next_idx().0) }

/// How much larger a cube of `n` in 3D is to be drawn than its picture from above for the two to be one on the other.
pub fn over_top(n: usize) -> f32 { n as f32 / (n as f32 + 0.9) / (2.0 * 0.2564 * 10.0 / 9.0) }

/// Takes what was just drawn of `id` at `rect` off the page, for the sheet to have it: what it lies on, coloured `fill`,
/// from `parts[0]` on, its `picture` from the next, its words from the last.
pub fn take(ui: &Ui, id: Id, rect: Rect, fill: Color, picture: Rect, top: Option<f32>, parts: [usize; 3]) {
    let there = ui.clip_rect().intersect(rect);
    let seen = there.is_positive() && there.area() > 0.6 * rect.area();
    if !seen { return LIFTED.set(None) }
    let [back, from, words] = parts;
    let (drawn, words) = ui.ctx().graphics_mut(|g| {
        let list = g.entry(ui.layer_id());
        let end = list.next_idx().0;
        let of = |a: usize, b: usize| list.all_entries().skip(a).take(b - a).cloned().collect::<Vec<_>>();
        let taken = (of(from, words), of(words, end));
        for i in back..end { list.reset_shape(ShapeIdx(i)) }
        taken
    });
    LIFTED.set(Some(Lifted { id, at: ui.ctx().cumulative_frame_nr(), seen, rect, fill, picture, top, drawn, words }));
}

/// Says that a sheet's large picture was painted in `rect`, from `from` on.
pub fn large(ui: &Ui, from: usize, rect: Rect) { LARGE.set(Some(Large { from, to: painted(ui), rect, whole: ui.clip_rect().expand(1.0).contains_rect(rect.shrink(rect.height() * 0.1)) })) }

/// The angle a cube is seen at, on its way from above to its own.
pub fn turned(yaw: f32, pitch: f32) -> (f32, f32) {
    let k = TURNED.get();
    (yaw * k, std::f32::consts::FRAC_PI_2 + (pitch - std::f32::consts::FRAC_PI_2) * k)
}

/// What the sheet that is `m` of the way there comes out of, when it does: that is chosen while it is not there yet or
/// whole, for what is seen then.
pub fn from(ui: &Ui, id: Id, m: f32) -> Option<Lifted> {
    let now = ui.ctx().cumulative_frame_nr();
    let held = CAME.get().filter(|c| c.1 == id && c.0 + 1 >= now && m < 0.95).map(|c| c.2);
    LIFTED.with_borrow(|l| {
        let l = l.as_ref().filter(|l| l.id == id);
        let out = held.unwrap_or_else(|| l.is_some_and(|l| l.seen && l.at == now));
        CAME.set(Some((now, id, out)));
        l.filter(|_| out).cloned()
    })
}

fn between(a: Rect, b: Rect, k: f32) -> Rect { Rect::from_min_max(a.min + (b.min - a.min) * k, a.max + (b.max - a.max) * k) }
fn part(m: f32, from: f32, to: f32) -> f32 {
    let k = ((m - from) / (to - from)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

impl Lifted {
    /// What it covers, `m` of the way to `whole`: soon as tall, for its width, as the sheet is, which is seen in it whole.
    fn room(&self, whole: Rect, m: f32) -> Rect {
        let at = between(self.rect, whole, m);
        let tall = at.width() * whole.height() / whole.width();
        at.with_max_y((at.top() + at.height() + (tall - at.height()) * part(m, 0.0, 0.5)).min(whole.bottom()))
    }

    /// Draws what it lies on, `m` of the way to the sheet `to` at `whole`, and what goes in it with `add`, laid out as it
    /// will be; that grows with it.
    pub fn grow<R>(&self, ui: &mut Ui, whole: Rect, to: &Material, m: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
        let room = self.room(whole, m);
        let round = crate::shape::round(self.rect.height().min(self.rect.width()));
        // What lay on nothing has its colour as it leaves.
        let fill = fade(mix(Color { a: 1.0, ..self.fill }, to.fill, m), self.fill.a.max(part(m, 0.0, 0.08)));
        crate::surface::draw_surface(ui.painter(), &Material { fill, radius: round + (to.radius - round) * m, shadow: to.shadow * m, blur: to.blur }, room, 1.0);
        LARGE.set(None);
        TURNED.set(if self.top.is_some() { part(m, 0.12, 1.0) } else { 1.0 });
        let begins = painted(ui);
        let r = add(ui);
        TURNED.set(1.0);
        if m < 1.0 { self.fly(ui, begins, room, whole, m) }
        r
    }

    fn fly(&self, ui: &Ui, begins: usize, room: Rect, whole: Rect, m: f32) {
        // `a` taken to `b`, as wide.
        let to = |a: Rect, b: Rect| {
            let k = b.width() / a.width();
            TSTransform::new(b.center() - a.center().to_vec2() * k - Pos2::ZERO, k)
        };
        let k = room.width() / whole.width();
        let (all, seen) = (TSTransform::new(room.min - whole.min.to_vec2() * k - Pos2::ZERO, k), part(m, 0.12, 0.6));
        let large = LARGE.get().filter(|l| l.whole);
        // The picture's way: to the large one's place, or to where one would be, gone before it is there.
        let starts = Rect::from_center_size(self.picture.center(), self.picture.size() * self.top.unwrap_or(1.0));
        let ends = large.map_or(Rect::from_center_size(pos2(whole.center().x, whole.top() + 200.0), vec2(220.0, 220.0)), |l| l.rect);
        let at = between(starts, ends, m);
        let small = Rect::from_center_size(at.center(), self.picture.size() * (at.width() / starts.width()));
        ui.ctx().graphics_mut(|g| {
            let list = g.entry(ui.layer_id());
            // The same picture, larger, has its place at once; one from above goes as the cube under it turns.
            let (large_seen, goes) = match (large, self.top) { (None, _) => (1.0, [0.0, 0.5]), (_, None) => (1.0, [0.0, 0.1]), _ => (part(m, 0.0, 0.3), [0.16, 0.5]) };
            for i in begins..list.next_idx().0 {
                let (by, seen) = match large { Some(l) if (l.from..l.to).contains(&i) => (to(l.rect, at), large_seen), _ => (all, seen) };
                list.mutate_shape(ShapeIdx(i), |x| {
                    if seen < 1.0 { crate::turn::faded(&mut x.shape, seen) }
                    x.clip_rect = if large.is_some_and(|l| (l.from..l.to).contains(&i)) { room } else { (by * x.clip_rect).intersect(room) };
                    x.transform_after_tessellation = by * x.transform_after_tessellation;
                });
            }
            let mut add = |shapes: &[ClippedShape], by: TSTransform, seen: f32| {
                if seen <= 0.0 { return }
                for s in shapes {
                    let at = list.next_idx();
                    list.add(room, s.shape.clone());
                    list.mutate_shape(at, |x| {
                        if seen < 1.0 { crate::turn::faded(&mut x.shape, seen) }
                        x.transform_after_tessellation = by * s.transform_after_tessellation
                    });
                }
            };
            add(&self.drawn, to(self.picture, small), 1.0 - part(m, goes[0], goes[1]));
            add(&self.words, TSTransform::from_translation(small.center_bottom() - self.picture.center_bottom()), 1.0 - part(m, 0.0, 0.2));
        });
    }
}
