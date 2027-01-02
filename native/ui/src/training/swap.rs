//! What changes in a training under way, from one case to the next, from what is asked to what is told: what was there goes,
//! all of it, then what replaces it comes, in its place. A cube stays where it is and only its stickers change colour.
//! Seen hundreds of times in a session, it is over in an eighth of a second, and what is new is pressed from the first frame.
use crate::block;
use crate::spring::Spring;
use crate::turn::{colours_of, dyed, faded};
use egui::emath::TSTransform;
use egui::epaint::ClippedShape;
use egui::{Rect, Shape, Ui, pos2, vec2};
use std::hash::Hash;
use std::time::Duration;

/// How long a new case takes to stand there: its time runs from then.
pub(super) const STANDS: Duration = Duration::from_millis(100);

#[derive(Clone)]
struct Kept {
    key: u64,
    frame: u64,
    /// What it drew, and what it drew before `key`, each with the height it was anchored at.
    now: (f32, Vec<ClippedShape>),
    was: (f32, Vec<ClippedShape>),
    e: Spring,
}

/// Draws `f`, which shows `key`: when that changes, what was shown leaves as the new comes in. All of it is anchored at the
/// height `at`, which it follows. `cut`: the change is taken at once, a time running or just stopped.
pub(super) fn swap<R>(ui: &mut Ui, id: &str, key: impl Hash, at: f32, cut: bool, f: impl FnOnce(&mut Ui) -> R) -> R {
    let id = egui::Id::unique(("training-swap", id));
    let (ctx, layer, key) = (ui.ctx().clone(), ui.layer_id(), egui::util::hash(key));
    let frame = ctx.cumulative_frame_nr();
    let start = ctx.graphics_mut(|g| g.entry(layer).next_idx().0);
    let r = f(ui);
    let kept = ctx.data_mut(|d| d.remove_temp::<Option<Kept>>(id)).flatten();
    let fresh = || Kept { key, frame, now: (at, vec![]), was: (at, vec![]), e: Spring::with(1.0, 1400.0, 1.0) };
    // Out of sight the frame before, it is seen for the first time: it is already as it is.
    let mut k = kept.filter(|k| k.frame + 1 >= frame && !crate::turn::arrives()).unwrap_or_else(fresh);
    let changed = k.key != key;
    if changed {
        k.key = key;
        // Changed again before it was over, what was seen half way is what leaves.
        k.was = std::mem::take(&mut k.now);
        k.e.set(0.0);
        k.e.to(1.0);
        if cut { k.e.set(1.0) }
    }
    // A frame laid out twice is one frame; the time before the change is none of it.
    if k.frame != frame || changed { k.e.step(ctx.input(|i| i.stable_dt).min(if changed { 1.0 / 60.0 } else { 1.0 })); }
    k.frame = frame;
    let (e, ppp) = (k.e.value.clamp(0.0, 1.0), ctx.pixels_per_point());
    let by = vec2(0.0, ((at - k.was.0) * ppp).round() / ppp);
    k.now = (at, ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        if k.e.settled() { k.was.1.clear() } else { across(list, start, &k.was.1, by, e) }
        list.all_entries().skip(start).cloned().collect()
    }));
    if !k.e.settled() { ctx.request_repaint() }
    ctx.data_mut(|d| d.insert_temp(id, Some(k)));
    r
}

/// Whether a drawing is one a cube is made of.
fn face(s: &Shape) -> bool { matches!(s, Shape::Path(_) | Shape::Mesh(_) | Shape::LineSegment { .. }) }

/// What was drawn from `start` on takes the place of `old`, moved by `by`: what is drawn as it was only changes colour, the
/// rest goes in the first half of the way and comes in the second.
fn across(list: &mut egui::layers::PaintList, start: usize, old: &[ClippedShape], by: egui::Vec2, e: f32) {
    let new: Vec<ClippedShape> = list.all_entries().skip(start).cloned().collect();
    let place = |s: &ClippedShape| s.transform_after_tessellation * s.shape.visual_bounding_rect();
    let same = |a: &ClippedShape, b: &ClippedShape| std::mem::discriminant(&a.shape) == std::mem::discriminant(&b.shape);
    // Two cubes seen alike have the same faces, even one a little larger than the other: each is known by its place on them,
    // since the order they are drawn in goes with their colours.
    let cube = new.len() > 20 && new.len() == old.len() && new.iter().zip(old).all(|(a, b)| same(a, b) && face(&a.shape));
    let on_cube = |list: &[ClippedShape]| -> Vec<[f32; 4]> {
        let all: Vec<Rect> = list.iter().map(place).collect();
        let whole = all.iter().fold(Rect::NOTHING, |a, r| a.union(*r));
        all.iter().map(|r| [(r.left() - whole.left()) / whole.width(), (r.top() - whole.top()) / whole.height(), r.width() / whole.width(), r.height() / whole.height()]).collect()
    };
    let (there, here) = if cube { (on_cube(old), on_cube(&new)) } else { Default::default() };
    let (gone, come) = ((1.0 - e * 2.0).max(0.0), (e * 2.0 - 1.0).max(0.0));
    let (mut at, mut stays) = (0, vec![false; old.len()]);
    for (i, s) in new.iter().enumerate() {
        let r = place(s);
        let close = |o: &ClippedShape| {
            let q = place(o).translate(by);
            (q.min - r.min).abs().max_elem() < 1.5 && (q.max - r.max).abs().max_elem() < 1.5
        };
        let found = if cube {
            let far = |j: &usize| there[*j].iter().zip(&here[i]).map(|(a, b)| (a - b).abs()).sum::<f32>();
            (0..old.len()).filter(|j| !stays[*j]).min_by(|a, b| far(a).total_cmp(&far(b)))
        } else { (at..old.len().min(at + 24)).find(|&j| same(&old[j], s) && close(&old[j]) && match (&old[j].shape, &s.shape) { (Shape::Text(a), Shape::Text(b)) => a.galley.text() == b.galley.text(), _ => true }) };
        let into = egui::layers::ShapeIdx(start + i);
        match found {
            Some(j) => {
                (at, stays[j]) = (j + 1, true);
                let was = colours_of(&old[j].shape);
                if old[j].shape != s.shape && was.len() == colours_of(&s.shape).len() { list.mutate_shape(into, |x| dyed(&mut x.shape, &was, e)) }
            }
            None => list.mutate_shape(into, |x| faded(&mut x.shape, come)),
        }
    }
    if gone <= 0.0 { return }
    for (s, _) in old.iter().zip(&stays).filter(|x| !x.1) {
        let at = list.next_idx();
        list.add(s.clip_rect.translate(by), s.shape.clone());
        list.mutate_shape(at, |x| {
            faded(&mut x.shape, gone);
            x.transform_after_tessellation = TSTransform::from_translation(by) * s.transform_after_tessellation
        });
    }
}

/// Draws `f` as lying on the page's colour: it covers it as it drains, and uncovers it as it comes back.
pub(super) fn lying<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    let clip = ui.clip_rect();
    ui.scope(|ui| {
        // On a phone it goes out with it, a little before.
        let there = block::on(block::seen());
        ui.set_clip_rect(if there > 0.0 { Rect::from_min_max(pos2(clip.left(), clip.top().max(block::edge())), clip.max) } else { Rect::NOTHING });
        ui.multiply_opacity(there);
        crate::theme::on_block_if(true, || f(ui))
    }).inner
}
