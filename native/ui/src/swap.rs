//! What takes another's place within a page: a list for the next one, words for others. What leaves is its drawing as it
//! was last on the screen (as `turn` has it for whole pages), so it goes whole whatever has changed since, and a change
//! made while another still moves carries on from what is seen.
use crate::spring::Spring;
use egui::emath::TSTransform;
use egui::epaint::ClippedShape;
use egui::layers::ShapeIdx;
use egui::{Id, Rect, Ui, UiBuilder, Vec2, pos2, vec2};
use std::sync::{Arc, Mutex};

struct Kept {
    key: Id,
    /// The frame it was last drawn in: not the one before, and it is seen for the first time again.
    at: u64,
    /// The room it had, and the room what left had: one may be wider than the other.
    room: Rect,
    before: Rect,
    last: Vec<ClippedShape>,
    left: Vec<ClippedShape>,
    way: Option<Vec2>,
    /// How far what comes has come.
    k: Spring,
    /// How tall what left was, how tall what is there is, how much of the page they take now.
    tall: [f32; 3],
}

/// Draws `add` in the room left. When `key` changes, what was there slides out whole as the new slides in from `way`
/// (in rooms: `x` 1 from the right, `y` 1 from the bottom), or, without a way, fades out, then the new fades in.
pub fn swap<R>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, key: impl std::hash::Hash + std::fmt::Debug, way: Option<Vec2>, add: impl FnOnce(&mut Ui) -> R) -> R { run(ui, Id::unique(id), Id::unique(key), way, false, add) }

/// `swap` among a page's lines: one fades for the other, and the room they take goes from the height of the first to the
/// second's, taking what is under them along. What draws nothing takes no room.
pub fn fold<R>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, key: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut Ui) -> R) -> R { run(ui, Id::unique(id), Id::unique(key), None, true, add) }

/// Goes on `takes` further down, the gap that follows with it: from nothing at all to what a thing as tall would take,
/// nothing jumps under it. What is drawn after keeps its ids either way.
pub(crate) fn takes_up(ui: &mut Ui, room: Rect, takes: f32, gap: f32) {
    if takes <= 0.5 { return ui.skip_ahead_auto_ids(1) }
    let bottom = room.top() - gap + takes;
    ui.advance_cursor_after_rect(Rect::from_min_max(pos2(room.left(), room.top().min(bottom)), pos2(room.right(), bottom)));
}

fn run<R>(ui: &mut Ui, id: Id, key: Id, way: Option<Vec2>, fold: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (ctx, layer) = (ui.ctx().clone(), ui.layer_id());
    let kept = ui.data_mut(|d| d.get_temp_mut_or_insert_with(id.with("swap"), || Arc::new(Mutex::new(Kept { key, at: 0, room: Rect::NOTHING, before: Rect::NOTHING, last: vec![], left: vec![], way: None, k: Spring::smooth(1.0), tall: [0.0; 3] }))).clone());
    let room = ui.available_rect_before_wrap();
    let (now, dt, px) = (ctx.cumulative_frame_nr(), ui.input(|i| i.stable_dt).min(1.0 / 20.0), ctx.pixels_per_point());
    let (k, come, from, clip) = {
        let mut s = kept.lock().unwrap();
        let s = &mut *s;
        if crate::turn::arrives() || s.at + 1 < now || (s.key == key && (s.room.width() - room.width()).abs() > 0.5) {
            s.k.set(1.0);
        } else if s.key != key {
            std::mem::swap(&mut s.left, &mut s.last);
            (s.way, s.tall[0], s.before) = (way, s.tall[2], s.room);
            s.k.set(0.0);
            s.k.to(1.0);
        }
        (s.key, s.at, s.room) = (key, now, room);
        if s.k.step(dt) { ctx.request_repaint() } else { s.left.clear() }
        let k = if s.left.is_empty() && s.way.is_some() { 1.0 } else { s.k.value.clamp(0.0, 1.0) };
        // Across, it goes past the page's margins, to the window's sides.
        let clip = ui.clip_rect().intersect(if fold { Rect::EVERYTHING } else if k < 1.0 { room.union(s.before).expand2(vec2(crate::kit::margin(), 0.0)) } else { room.expand2(vec2(crate::kit::margin(), 0.0)) });
        let whole = |v: Vec2| ((v * clip.size()) * px).round() / px;
        let gone = s.way.map(|w| whole(w * -k));
        // The two touch: what one leaves the other takes.
        let come = s.way.filter(|_| k < 1.0).zip(gone).map(|(w, g)| g + whole(w));
        let from = ctx.graphics_mut(|g| {
            let list = g.entry(layer);
            let from = list.next_idx().0;
            for old in &s.left {
                let (to, seen) = gone.map_or((Vec2::ZERO, (1.0 - k * 2.0).max(0.0)), |g| (g, 1.0));
                let cut = old.clip_rect.translate(to).intersect(clip);
                if seen <= 0.0 || !cut.is_positive() { continue }
                let at = list.next_idx();
                list.add(cut, old.shape.clone());
                list.mutate_shape(at, |x| {
                    if seen < 1.0 { crate::turn::faded(&mut x.shape, seen) }
                    x.transform_after_tessellation = TSTransform::from_translation(to) * old.transform_after_tessellation;
                });
            }
            from
        });
        (k, come, from, clip)
    };
    let start = ctx.graphics_mut(|g| g.entry(layer).next_idx().0);
    let draw = |ui: &mut Ui| {
        if k < 1.0 && come.is_none() { ui.multiply_opacity((k * 2.0 - 1.0).max(0.0)) }
        add(ui)
    };
    let r = if fold {
        let mut inner = ui.new_child(UiBuilder::new().max_rect(room));
        let tall = kept.lock().unwrap().tall;
        if k < 1.0 { inner.set_clip_rect(clip.intersect(Rect::from_min_max(pos2(clip.left(), room.top() - 4.0), pos2(clip.right(), room.top() + tall[2].max(0.0))))) }
        let r = draw(&mut inner);
        let (gap, used) = (ui.spacing().item_spacing.y, inner.min_rect().height());
        // The gap under it comes and goes with it.
        let whole = |h: f32| if h > 0.5 { h + gap } else { 0.0 };
        let takes = whole(tall[0]) + (whole(used) - whole(tall[0])) * k;
        takes_up(ui, room, takes, gap);
        kept.lock().unwrap().tall = [tall[0], used, (takes - gap).max(0.0)];
        r
    } else {
        ui.scope(draw).inner
    };
    ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx().0;
        if let Some(come) = come {
            list.transform_after_rounding_range(ShapeIdx(start), ShapeIdx(end), TSTransform::from_translation(come));
            for i in start..end { list.mutate_shape(ShapeIdx(i), |x| x.clip_rect = x.clip_rect.intersect(clip)) }
        }
        let mut s = kept.lock().unwrap();
        s.last.clear();
        s.last.extend(list.all_entries().skip(from).take(end - from).filter(|s| s.clip_rect.is_positive()).cloned());
    });
    r
}
