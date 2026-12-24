//! What changes in a page that stays: something shown in the place of something else, rows that come and go, a name that
//! follows what its button does. What goes is its drawing as it was last seen, and what follows glides to its new place.
//! Seen for the first time (another page, a window resized), all of it is where it belongs at once.
use crate::kit;
use crate::press::Press;
use crate::spring::Spring;
use crate::theme::*;
use crate::turn;
use egui::emath::TSTransform;
use egui::epaint::ClippedShape;
use egui::layers::ShapeIdx;
use egui::{Id, Rect, Ui, UiBuilder, Vec2, pos2, vec2};
use std::fmt::Debug;
use std::hash::{Hash, Hasher};

fn hashed(key: impl Hash) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    key.hash(&mut h);
    h.finish()
}

/// When something was last drawn, and since when without a frame missed.
#[derive(Clone, Copy, Default)]
struct Seen {
    frame: u64,
    since: u64,
}

impl Seen {
    /// It is drawn now: the time gone since the last frame (none for a frame laid out again), and whether it is new. What
    /// it holds is measured in its first frames, and is not to be seen moving for that.
    fn now(&mut self, ui: &Ui) -> (f32, bool) {
        let frame = ui.ctx().cumulative_frame_nr();
        let dt = if self.frame == frame { 0.0 } else { ui.input(|i| i.stable_dt) };
        if self.frame + 1 < frame || self.since == 0 { self.since = frame }
        self.frame = frame;
        (dt, frame < self.since + 3 || turn::arrives())
    }
}

/// Where the next thing drawn goes in what is painted.
fn at(ui: &Ui) -> usize {
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| g.entry(layer).next_idx().0)
}

fn drawn(ui: &Ui, from: usize) -> Vec<ClippedShape> {
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| g.entry(layer).all_entries().skip(from).cloned().collect())
}

fn shift(shapes: &mut [ClippedShape], by: Vec2) { if by != Vec2::ZERO { for s in shapes { s.transform(TSTransform::from_translation(by)) } } }

fn whole(ui: &Ui, v: f32) -> f32 {
    let px = ui.ctx().pixels_per_point();
    (v * px).round() / px
}

/// How what comes takes the place of what was there.
#[derive(Clone, Copy)]
pub enum How {
    /// What differs goes, then what is new comes, where they are.
    Fade,
    /// It comes in whole from that side and pushes the other out.
    From(Vec2),
}

#[derive(Clone, Default)]
struct Swap {
    seen: Seen,
    key: u64,
    room: Option<Rect>,
    last: Vec<ClippedShape>,
    left: Vec<ClippedShape>,
    from: Option<Vec2>,
    /// How far what comes has come, and the height taken.
    moves: Option<(Spring, Spring)>,
}

/// Draws what `key` names; another key, and it takes the place of what was drawn there, whose height glides to its own.
pub fn swap<R>(ui: &mut Ui, id: impl Hash + Debug, key: impl Hash, how: How, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (id, key) = (Id::unique(id).with("swap"), hashed(key));
    let mut s: Swap = ui.data_mut(|d| d.remove_temp(id)).unwrap_or_default();
    let (dt, new) = s.seen.now(ui);
    let room = ui.available_rect_before_wrap();
    let new = new || s.room.is_none_or(|r| (r.width() - room.width()).abs() > 0.5);
    if let Some(was) = s.room.replace(room) {
        shift(&mut s.last, room.min - was.min);
        shift(&mut s.left, room.min - was.min);
    }
    let (come, high) = s.moves.get_or_insert((Spring::smooth(1.0), Spring::smooth(0.0)));
    if new {
        come.set(1.0);
        s.left.clear();
    } else if key != s.key {
        s.left = std::mem::take(&mut s.last);
        s.from = match how { How::Fade => None, How::From(side) => Some(side) };
        come.set(0.0);
        come.to(1.0);
    }
    s.key = key;
    let coming = come.step(dt);
    let e = come.value.clamp(0.0, 1.0);
    if !coming { s.left.clear() }
    let start = at(ui);
    let layout = *ui.layout();
    let mut inner = ui.new_child(UiBuilder::new().scope_id(id.with(key)).max_rect(room).layout(layout));
    let r = add(&mut inner);
    let used = inner.min_rect();
    if new { high.set(used.height()) } else { high.to(used.height()) }
    let moving = high.step(dt) | coming;
    let taken = Rect::from_min_size(used.min, vec2(used.width(), if high.settled() { used.height() } else { whole(ui, high.value.max(0.0)) }));
    if coming {
        let (layer, px) = (ui.layer_id(), ui.ctx().pixels_per_point());
        let end = at(ui);
        ui.ctx().graphics_mut(|g| {
            let list = g.entry(layer);
            // After nothing, it comes at once.
            let Some(side) = s.from else { return turn::across(list, start, &s.left, if s.left.is_empty() { 0.5 + e / 2.0 } else { e }) };
            let clip = Rect::from_min_max(room.min, pos2(room.right(), taken.bottom()));
            let far = side * vec2(room.width(), taken.height());
            let gone = (far * -e * px).round() / px;
            for i in start..end { list.mutate_shape(ShapeIdx(i), |x| moved(x, gone + (far * px).round() / px, clip)) }
            for old in &s.left {
                let at = list.next_idx();
                list.add(old.clip_rect, old.shape.clone());
                list.mutate_shape(at, |x| {
                    x.transform_after_tessellation = old.transform_after_tessellation;
                    moved(x, gone, clip)
                });
            }
        });
    }
    if moving { ui.ctx().request_repaint() }
    s.last = drawn(ui, start);
    ui.data_mut(|d| d.insert_temp(id, s));
    ui.advance_cursor_after_rect(taken);
    r
}

fn moved(s: &mut ClippedShape, by: Vec2, clip: Rect) {
    s.clip_rect = s.clip_rect.translate(by).intersect(clip);
    s.transform_after_tessellation = TSTransform::from_translation(by) * s.transform_after_tessellation;
}

#[derive(Clone)]
struct Row {
    key: u64,
    /// How far it is from the first one's place, and how much it is there.
    y: Spring,
    there: Spring,
    shapes: Vec<ClippedShape>,
}

#[derive(Clone, Default)]
struct Rows {
    seen: Seen,
    room: Option<Rect>,
    high: Option<Spring>,
    rows: Vec<Row>,
    gone: Vec<Row>,
}

/// Rows one under the other, `gap` apart, each known by its key: one that comes appears in the place the others make for
/// it, one that goes leaves them hers.
pub fn rows<K: Hash>(ui: &mut Ui, id: impl Hash + Debug, gap: f32, keys: &[K], mut row: impl FnMut(&mut Ui, usize)) {
    let id = Id::unique(id).with("rows");
    let mut s: Rows = ui.data_mut(|d| d.remove_temp(id)).unwrap_or_default();
    let (dt, new) = s.seen.now(ui);
    let room = ui.available_rect_before_wrap();
    let new = new || s.room.is_none_or(|r| (r.width() - room.width()).abs() > 0.5);
    let by = s.room.replace(room).map_or(Vec2::ZERO, |was| room.min - was.min);
    let keys: Vec<u64> = keys.iter().map(hashed).collect();
    let mut was = std::mem::take(&mut s.rows);
    s.gone.extend(was.extract_if(.., |r| !keys.contains(&r.key)));
    if new { s.gone.clear() }
    let mut moving = false;
    // Those that go are under those that take their place.
    s.gone.retain_mut(|r| {
        r.there.to(0.0);
        shift(&mut r.shapes, by);
        r.there.step(dt)
    });
    let mut all = ui.new_child(UiBuilder::new().scope_id(id).max_rect(room).layout(egui::Layout::top_down(egui::Align::Min)));
    let layer = ui.layer_id();
    for r in &s.gone {
        moving = true;
        let k = seen(r.there.value);
        ui.ctx().graphics_mut(|g| {
            let list = g.entry(layer);
            for old in r.shapes.iter().filter(|_| k > 0.0) {
                let at = list.next_idx();
                list.add(old.clip_rect, old.shape.clone());
                list.mutate_shape(at, |x| {
                    x.transform_after_tessellation = old.transform_after_tessellation;
                    turn::faded(&mut x.shape, k)
                });
            }
        });
    }
    let mut y = 0.0;
    for (i, key) in keys.into_iter().enumerate() {
        let mut r = was.iter().position(|r| r.key == key).map_or_else(|| Row { key, y: Spring::smooth(y), there: Spring::smooth(if new { 1.0 } else { 0.0 }), shapes: vec![] }, |i| was.swap_remove(i));
        if new { r.y.set(y) } else { r.y.to(y) }
        r.there.to(1.0);
        moving |= r.y.step(dt) | r.there.step(dt);
        let top = room.top() + if r.y.settled() { y } else { whole(ui, r.y.value) };
        let start = at(ui);
        let mut inner = all.new_child(UiBuilder::new().scope_id(id.with(key)).max_rect(Rect::from_min_max(pos2(room.left(), top), pos2(room.right(), room.bottom().max(top)))));
        let k = seen(r.there.value);
        if k < 1.0 { inner.multiply_opacity(k) }
        // The gap is this one's to give.
        inner.spacing_mut().item_spacing.y = 0.0;
        row(&mut inner, i);
        let used = inner.min_rect();
        all.advance_cursor_after_rect(used);
        r.shapes = drawn(ui, start);
        y += used.height() + gap;
        s.rows.push(r);
    }
    let tall = (y - gap).max(0.0);
    let high = s.high.get_or_insert(Spring::smooth(tall));
    if new { high.set(tall) } else { high.to(tall) }
    moving |= high.step(dt);
    let taken = if high.settled() { tall } else { whole(ui, high.value.max(0.0)) };
    if moving { ui.ctx().request_repaint() }
    ui.data_mut(|d| d.insert_temp(id, s));
    ui.advance_cursor_after_rect(Rect::from_min_size(room.min, vec2(room.width(), taken)));
}

/// How much a row is seen: it comes once the others have begun to make room, and is gone before they are done taking hers.
fn seen(there: f32) -> f32 { ((there - 0.4) / 0.6).clamp(0.0, 1.0) }

/// Says that something is on its way once it has been awaited a while: what comes at once is not announced.
pub fn waiting(ui: &mut Ui, text: String) {
    let id = ui.next_auto_id().with("waiting");
    let now = ui.input(|i| i.time);
    let (mut seen, mut since): (Seen, f64) = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let before = seen.since;
    seen.now(ui);
    if seen.since != before { since = now }
    ui.data_mut(|d| d.insert_temp(id, (seen, since)));
    let k = (((now - since) as f32 - 0.3) / 0.16).clamp(0.0, 1.0);
    if k < 1.0 { ui.ctx().request_repaint_after_secs((0.3 - (now - since) as f32).max(0.0)) }
    ui.scope(|ui| {
        ui.multiply_opacity(k);
        kit::small(ui, text)
    });
}

#[derive(Clone, Default)]
struct Said {
    seen: Seen,
    was: String,
    now: String,
    k: Option<Spring>,
}

/// What to write where `now` is said, and how much of it is seen: the words before go, then the new ones come.
pub fn said(ui: &Ui, id: impl Hash + Debug, now: String) -> (String, f32) {
    let id = Id::unique(id).with("said");
    let mut s: Said = ui.data_mut(|d| d.remove_temp(id)).unwrap_or_default();
    let (dt, new) = s.seen.now(ui);
    let k = s.k.get_or_insert(Spring::smooth(1.0));
    if s.now != now {
        // Said again before the first words are gone, they are the ones that go.
        if k.value >= 0.5 { s.was = std::mem::take(&mut s.now) }
        s.now = now;
        let v = if k.value >= 0.5 { 1.0 - k.value.min(1.0) } else { k.value };
        k.set(v);
        k.to(1.0);
    }
    if new { k.set(1.0) }
    if k.step(dt) { ui.ctx().request_repaint() }
    let e = k.value.clamp(0.0, 1.0);
    let shown = if e < 0.5 { (s.was.clone(), 1.0 - e * 2.0) } else { (s.now.clone(), e * 2.0 - 1.0) };
    ui.data_mut(|d| d.insert_temp(id, s));
    shown
}

/// A button whose name follows what it does, as wide as the widest of the `names` it may have.
pub fn button(ui: &Ui, id: impl Hash + Debug, look: crate::press::Look, name: String, names: &[String], small: bool) -> Press {
    let id = Id::unique(id);
    let (text, k) = said(ui, id, name);
    let size = if small { 13.0 } else { 14.0 };
    let wide = names.iter().map(|n| crate::press::galley(ui, n.clone(), size, 600, ink(), f32::INFINITY).size().x).fold(0.0, f32::max);
    kit::button(look, None, text, small).written(k).width(crate::press::W::Fixed(wide + if small { 24.0 } else { 32.0 })).id(id)
}
