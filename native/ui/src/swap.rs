//! What takes another's place within a page: a list for the next one, words for others. What leaves is its drawing as it
//! was last on the screen (as `turn` has it for whole pages), so it goes whole whatever has changed since, and a change
//! made while another still moves carries on from what is seen.
use crate::spring::Spring;
use egui::emath::TSTransform;
use egui::epaint::ClippedShape;
use egui::layers::ShapeIdx;
use egui::{Id, Pos2, Rect, Ui, UiBuilder, Vec2, pos2, vec2};
use std::sync::{Arc, Mutex};

struct Kept {
    key: Id,
    /// The frame it was last drawn in: not the one before, and it is seen for the first time again.
    at: u64,
    /// The room it had, and the room what left had: one may be wider than the other.
    room: Rect,
    before: Rect,
    /// Where the room began as the change was made: what leaves follows the page if that scrolls meanwhile.
    since: Pos2,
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
    let kept = ui.data_mut(|d| d.get_temp_mut_or_insert_with(id.with("swap"), || Arc::new(Mutex::new(Kept { key, at: 0, room: Rect::NOTHING, before: Rect::NOTHING, since: Pos2::ZERO, last: vec![], left: vec![], way: None, k: Spring::smooth(1.0), tall: [0.0; 3] }))).clone());
    let room = ui.available_rect_before_wrap();
    let (now, dt, px) = (ctx.cumulative_frame_nr(), ui.input(|i| i.stable_dt).min(1.0 / 20.0), ctx.pixels_per_point());
    let (k, come, from, clip) = {
        let mut s = kept.lock().unwrap();
        let s = &mut *s;
        if crate::turn::arrives() || s.at + 1 < now || (s.key == key && (s.room.width() - room.width()).abs() > 0.5) {
            s.k.set(1.0);
        } else if s.key != key {
            std::mem::swap(&mut s.left, &mut s.last);
            (s.way, s.tall[0], s.before, s.since) = (way, s.tall[2], s.room, room.min);
            s.k.set(0.0);
            s.k.to(1.0);
        }
        (s.key, s.at, s.room) = (key, now, room);
        if s.k.step(dt) { ctx.request_repaint() } else { s.left.clear() }
        let k = if s.left.is_empty() && s.way.is_some() { 1.0 } else { s.k.value.clamp(0.0, 1.0) };
        // Across, it goes past the page's margins, to the window's sides.
        let clip = ui.clip_rect().intersect(if fold { Rect::EVERYTHING } else if k < 1.0 { room.union(s.before).expand2(vec2(crate::kit::margin(), 0.0)) } else { room.expand2(vec2(crate::kit::margin(), 0.0)) });
        let whole = |v: Vec2| ((v * clip.size()) * px).round() / px;
        // Among a page's lines, no more is seen than the room they take.
        let clip = if fold && k < 1.0 { clip.intersect(Rect::from_min_max(pos2(clip.left(), room.top() - 4.0), pos2(clip.right(), room.top() + s.tall[2].max(0.0) + 4.0))) } else { clip };
        let along = ((room.min - s.since) * px).round() / px;
        let gone = s.way.map(|w| whole(w * -k));
        // The two touch: what one leaves the other takes.
        let come = s.way.filter(|_| k < 1.0).zip(gone).map(|(w, g)| g + whole(w));
        let from = ctx.graphics_mut(|g| {
            let list = g.entry(layer);
            let from = list.next_idx().0;
            for old in &s.left {
                let (to, seen) = gone.map_or((along, (1.0 - k * 2.0).max(0.0)), |g| (along + g, 1.0));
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
        if k < 1.0 { inner.set_clip_rect(clip) }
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

/// Whether what is kept of something was not drawn the frame before (`at`, the last one it was): it is seen for the first
/// time again.
fn anew(ui: &Ui, at: &mut u64) -> bool {
    let now = ui.ctx().cumulative_frame_nr();
    std::mem::replace(at, now) + 1 < now || crate::turn::arrives()
}

/// Says that something is on its way once it has been awaited a while: what comes at once is not announced.
pub fn waiting(ui: &mut Ui, text: String) {
    let id = ui.next_auto_id().with("waiting");
    let now = ui.input(|i| i.time);
    let (mut at, mut since): (u64, f64) = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    if anew(ui, &mut at) { since = now }
    ui.data_mut(|d| d.insert_temp(id, (at, since)));
    let k = (((now - since) as f32 - 0.3) / 0.16).clamp(0.0, 1.0);
    if k < 1.0 { ui.ctx().request_repaint_after_secs((0.3 - (now - since) as f32).max(0.0)) }
    ui.scope(|ui| {
        ui.multiply_opacity(k);
        crate::kit::small(ui, text)
    });
}

#[derive(Clone)]
struct Said {
    at: u64,
    was: String,
    now: String,
    k: Spring,
}

/// What to write where `now` is said by hand, and how much of it is seen: the words before go, then the new ones come.
pub fn said(ui: &Ui, id: impl std::hash::Hash + std::fmt::Debug, now: String) -> (String, f32) {
    let id = Id::unique(id).with("said");
    let mut s = ui.data_mut(|d| d.remove_temp::<Option<Said>>(id)).flatten().unwrap_or_else(|| Said { at: 0, was: String::new(), now: now.clone(), k: Spring::smooth(1.0) });
    let anew = anew(ui, &mut s.at);
    if s.now != now {
        // Said again before the first words are gone, they are the ones that go.
        let v = if s.k.value < 0.5 { s.k.value } else { s.was = std::mem::take(&mut s.now); 1.0 - s.k.value.min(1.0) };
        s.now = now;
        s.k.set(v);
        s.k.to(1.0);
    }
    if anew { s.k.set(1.0) }
    if s.k.step(ui.input(|i| i.stable_dt).min(1.0 / 20.0)) { ui.ctx().request_repaint() }
    let k = s.k.value.clamp(0.0, 1.0);
    let shown = if k < 0.5 { (s.was.clone(), 1.0 - k * 2.0) } else { (s.now.clone(), k * 2.0 - 1.0) };
    ui.data_mut(|d| d.insert_temp(id, Some(s)));
    shown
}

/// A button whose name follows what it does, as wide as the widest of the `names` it may have.
pub fn button(ui: &Ui, id: impl std::hash::Hash + std::fmt::Debug, look: crate::press::Look, name: String, names: &[String], small: bool) -> crate::press::Press {
    let id = Id::unique(id);
    let (text, k) = said(ui, id, name);
    let size = if small { 13.0 } else { 14.0 };
    let wide = names.iter().map(|n| crate::press::galley(ui, n.clone(), size, 600, crate::theme::ink(), f32::INFINITY).size().x).fold(0.0, f32::max);
    crate::kit::button(look, None, text, small).written(k).width(crate::press::W::Fixed(wide + if small { 24.0 } else { 32.0 })).id(id)
}

/// A list of lines all as tall, one of which goes (or comes back): those under it close over it as it is cut (or open
/// for it), all in one piece.
#[derive(Clone, Default)]
pub struct Closing {
    state: Arc<Mutex<Lines>>,
    /// The line whose place closes, and how much of it is still open.
    pub at: usize,
    open: f32,
    /// The line that came back.
    born: Option<usize>,
    doomed: Option<i64>,
}

#[derive(Default)]
struct Lines {
    key: Option<Id>,
    revision: u64,
    ids: Vec<i64>,
    at: usize,
    born: Option<usize>,
    open: Option<Spring>,
    /// The line about to go, its drawing as it was last seen and where.
    doomed: Option<i64>,
    kept: Option<(i64, Rect, Vec<ClippedShape>)>,
}

/// How tall a line is, its rule with it.
const LINE: f32 = 41.0;

impl Closing {
    /// The lines `ids` of the list `key`, as they stand at the store's `revision`.
    pub fn of(ui: &Ui, revision: u64, key: impl std::hash::Hash + std::fmt::Debug, ids: impl Iterator<Item = i64>) -> Self {
        let state = ui.data_mut(|d| d.get_temp_mut_or_insert_with::<Arc<Mutex<Lines>>>(Id::unique("closing"), Default::default).clone());
        let key = Id::unique(key);
        let mut s = state.lock().unwrap();
        if s.key != Some(key) || s.revision != revision {
            let ids: Vec<i64> = ids.collect();
            if s.key == Some(key) && s.ids != ids {
                let at = s.ids.iter().zip(&ids).position(|(a, b)| a != b).unwrap_or(s.ids.len().min(ids.len()));
                // One line less, or one more: anything else is another list.
                let less = s.ids.get(at + 1..).is_some_and(|rest| rest.iter().zip(&ids[at.min(ids.len())..]).all(|(a, b)| a == b));
                let more = ids.get(at + 1..).is_some_and(|rest| rest.iter().zip(&s.ids[at.min(s.ids.len())..]).all(|(a, b)| a == b));
                let mut open = Spring::smooth(if less { 1.0 } else { -1.0 });
                open.to(0.0);
                s.open = (less || more).then_some(open);
                s.born = (more && !less).then_some(at);
                if !less || s.kept.as_ref().map(|k| k.0) != s.ids.get(at).copied() { s.kept = None }
                s.at = at;
                s.doomed = None;
            }
            (s.key, s.revision, s.ids) = (Some(key), revision, ids);
        }
        let dt = ui.input(|i| i.stable_dt).min(1.0 / 20.0);
        if let Some(open) = &mut s.open {
            if open.step(dt) { ui.ctx().request_repaint() } else { (s.open, s.born) = (None, None) }
        }
        let c = Self { state: state.clone(), at: if s.open.is_some() { s.at } else { usize::MAX }, open: s.open.map_or(0.0, |o| o.value), born: s.born, doomed: s.doomed };
        drop(s);
        c
    }

    /// How far line `row` is from its place.
    pub fn shift(&self, row: usize) -> f32 { if self.open != 0.0 && row >= self.at + self.born.is_some() as usize { self.open * LINE } else { 0.0 } }

    /// How much of line `row` is seen: one that comes back shows once there is room for it.
    pub fn seen(&self, row: usize) -> f32 { if self.born == Some(row) { ((1.0 + self.open) * 2.0 - 1.0).clamp(0.0, 1.0) } else { 1.0 } }

    /// Draws the line that goes in what is left of its place, `rect` being that of the line that takes it.
    pub fn gone(&self, ui: &Ui, rect: Rect) {
        let s = self.state.lock().unwrap();
        let Some((_, was, shapes)) = s.kept.as_ref().filter(|_| self.open > 0.0 && self.born.is_none()) else { return };
        let left = Rect::from_min_size(rect.min, vec2(rect.width(), self.open * LINE)).intersect(ui.clip_rect());
        let to = rect.min - was.min;
        ui.ctx().graphics_mut(|g| {
            let list = g.entry(ui.layer_id());
            for x in shapes {
                let at = list.next_idx();
                list.add(left, x.shape.clone());
                list.mutate_shape(at, |y| y.transform_after_tessellation = TSTransform::from_translation(to) * x.transform_after_tessellation);
            }
        });
    }

    /// Line `id` is asked to go: its drawing is kept from now on.
    pub fn doom(&self, id: i64) { self.state.lock().unwrap().doomed = Some(id) }
    pub fn doomed(&self, id: i64) -> bool { self.doomed == Some(id) }

    /// Where a line begins in what is painted, then its drawing, kept for when it goes.
    pub fn begins(ui: &Ui) -> usize { ui.ctx().graphics_mut(|g| g.entry(ui.layer_id()).next_idx().0) }
    pub fn keep(&self, ui: &Ui, id: i64, begins: usize, rect: Rect) {
        let mut s = self.state.lock().unwrap();
        s.kept = Some((id, rect, ui.ctx().graphics(|g| g.get(ui.layer_id()).map_or_else(Vec::new, |l| l.all_entries().skip(begins).cloned().collect()))));
    }
}
