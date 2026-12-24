//! A list whose things come, go and change places: what stays slides from where it was to where it is, what is new comes
//! in once there is room for it, what is taken away goes, and what is under the list follows its height.
use crate::spring::Spring;
use egui::emath::TSTransform;
use egui::epaint::ClippedShape;
use egui::layers::ShapeIdx;
use egui::{Id, Rect, Ui, UiBuilder, Vec2, pos2, vec2};
use std::sync::{Arc, Mutex};

/// A value of what is drawn under `id`, which goes to `target`; at once on a page seen for the first time.
pub fn follow(ui: &Ui, id: impl std::hash::Hash + std::fmt::Debug, target: f32) -> f32 {
    let (ctx, id) = (ui.ctx(), Id::unique(id));
    let now = ctx.cumulative_frame_nr();
    let was = ctx.data_mut(|d| std::mem::replace(d.get_temp_mut_or_insert_with(id.with("seen"), || 0), now));
    if crate::turn::arrives() || was + 1 < now { ctx.data_mut(|d| { d.insert_temp(id, Spring::smooth(target)); }) }
    crate::kit::glide(ctx, id, target, Some(target), Spring::smooth)
}

struct Row {
    key: Id,
    /// Where it lies in the list, and how far from there it is seen.
    y: f32,
    off: Spring,
    /// How much of it is there.
    k: Spring,
    last: Vec<ClippedShape>,
}

#[derive(Default)]
struct Kept {
    /// The frame it was last drawn in: not the one before, and it is seen for the first time again.
    at: u64,
    width: f32,
    top: f32,
    rows: Vec<Row>,
    gone: Vec<Row>,
    tall: Option<Spring>,
}

/// Draws a row for each of `keys`, one under the other, `item_spacing` apart: each key is what makes a row the same one
/// from a frame to the next, whatever its place.
pub fn shelf(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, keys: &[Id], mut row: impl FnMut(&mut Ui, usize)) {
    let (ctx, layer, id) = (ui.ctx().clone(), ui.layer_id(), Id::unique(id).with("shelf"));
    let kept = ui.data_mut(|d| d.get_temp_mut_or_insert_with(id, || Arc::new(Mutex::new(Kept::default()))).clone());
    let room = ui.available_rect_before_wrap();
    let (now, dt, px) = (ctx.cumulative_frame_nr(), ui.input(|i| i.stable_dt).min(1.0 / 20.0), ctx.pixels_per_point());
    let mut s = kept.lock().unwrap();
    let still = crate::turn::arrives() || s.at + 1 < now || (s.width - room.width()).abs() > 0.5;
    if still { *s = Kept::default() }
    (s.at, s.width) = (now, room.width());
    // Scrolled, what is on its way out goes along.
    let scrolled = room.top() - std::mem::replace(&mut s.top, room.top());
    let changed = !still && !s.rows.iter().map(|r| &r.key).eq(keys.iter());
    let mut was = std::mem::take(&mut s.rows);
    if changed {
        let (stay, mut left): (Vec<Row>, Vec<Row>) = was.into_iter().partition(|r| keys.contains(&r.key));
        for r in &mut left { r.k.to(0.0) }
        was = stay;
        s.gone.extend(left);
    }
    let mut moving = false;
    s.gone.retain_mut(|r| {
        moving |= r.k.step(dt);
        r.k.value > 0.5
    });
    ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        for r in &mut s.gone {
            for old in &mut r.last {
                old.clip_rect = old.clip_rect.translate(vec2(0.0, scrolled));
                old.transform_after_tessellation = TSTransform::from_translation(vec2(0.0, scrolled)) * old.transform_after_tessellation;
                let at = list.next_idx();
                list.add(old.clip_rect, old.shape.clone());
                list.mutate_shape(at, |x| {
                    crate::turn::faded(&mut x.shape, (r.k.value * 2.0 - 1.0).clamp(0.0, 1.0));
                    x.transform_after_tessellation = old.transform_after_tessellation;
                });
            }
        }
    });
    let gap = ui.spacing().item_spacing.y;
    let mut inner = ui.new_child(UiBuilder::new().max_rect(room));
    if let Some(t) = s.tall.filter(|t| !t.settled()) { inner.set_clip_rect(ui.clip_rect().intersect(Rect::from_min_max(pos2(f32::NEG_INFINITY, room.top()), pos2(f32::INFINITY, room.top() + (t.value - gap).max(0.0))))) }
    for (i, key) in keys.iter().enumerate() {
        let y = inner.cursor().top() - room.top();
        let mut r = match was.iter().position(|r| r.key == *key) {
            Some(j) => was.swap_remove(j),
            None => Row { key: *key, y, off: Spring::smooth(0.0), k: Spring::smooth(if still { 1.0 } else { 0.0 }), last: vec![] },
        };
        // From where it is seen, at the speed it had.
        if changed { r.off.value += r.y - y }
        r.off.to(0.0);
        r.k.to(1.0);
        r.y = y;
        moving |= r.off.step(dt) | r.k.step(dt);
        let start = ctx.graphics_mut(|g| g.entry(layer).next_idx().0);
        inner.push_id(*key, |ui| {
            if !r.k.settled() { ui.multiply_opacity((r.k.value * 2.0 - 1.0).clamp(0.0, 1.0)) }
            row(ui, i)
        });
        let by = Vec2::new(0.0, (r.off.value * px).round() / px);
        ctx.graphics_mut(|g| {
            let list = g.entry(layer);
            let end = list.next_idx();
            if by != Vec2::ZERO { list.transform_after_rounding_range(ShapeIdx(start), end, TSTransform::from_translation(by)) }
            r.last.clear();
            r.last.extend(list.all_entries().skip(start).cloned());
        });
        s.rows.push(r);
    }
    let used = if keys.is_empty() { 0.0 } else { inner.min_rect().height() + gap };
    let tall = s.tall.get_or_insert(Spring::smooth(used));
    // Only what comes and goes makes it slide: a row that grows by itself is followed at once.
    if changed || !tall.settled() { tall.to(used) } else { tall.set(used) }
    moving |= tall.step(dt);
    let takes = tall.value;
    drop(s);
    crate::swap::takes_up(ui, room, takes, gap);
    if moving { ctx.request_repaint() }
}

/// `shelf` for lines `gap` apart, each known by any key of its own, which leave no room under themselves.
pub fn lines<K: std::hash::Hash + std::fmt::Debug>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, gap: f32, keys: &[K], mut line: impl FnMut(&mut Ui, usize)) {
    let keys: Vec<Id> = keys.iter().map(Id::unique).collect();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = gap;
        shelf(ui, id, &keys, |ui, i| {
            ui.spacing_mut().item_spacing.y = 0.0;
            line(ui, i)
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What comes after a list, or after lines that fold, is the same thing whether they are there or not, and stands
    /// where it would under a thing as tall.
    #[test]
    fn what_follows_keeps_its_ids_and_its_place() {
        let ctx = egui::Context::default();
        let run = |rows: usize, open: bool| {
            let mut found = vec![];
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                let top = ui.cursor().top();
                shelf(ui, "list", &(0..rows).map(|i| Id::unique(i)).collect::<Vec<_>>(), |ui, _| { ui.allocate_exact_size(vec2(50.0, 20.0), egui::Sense::hover()); });
                found.push((ui.next_auto_id(), ui.cursor().top() - top));
                crate::swap::fold(ui, "lines", open, |ui| if open { ui.allocate_exact_size(vec2(50.0, 40.0), egui::Sense::hover()); });
                found.push((ui.next_auto_id(), ui.cursor().top() - top));
            });
            found
        };
        let settled = |rows, open| (0..200).map(|_| run(rows, open)).last().unwrap();
        let (none, all) = (settled(0, false), settled(2, true));
        assert_eq!((none[0].1, none[1].1, all[0].1, all[1].1), (0.0, 0.0, 60.0, 110.0));
        assert_eq!((none[0].0, none[1].0), (all[0].0, all[1].0));
        // On its way, each frame a little further.
        let mut was = 110.0;
        for _ in 0..60 {
            let now = run(0, false)[1].1;
            assert!(now <= was + 0.05 && was - now < 40.0, "from {was} to {now}");
            was = now;
        }
        assert_eq!(was, 0.0);
    }
}
