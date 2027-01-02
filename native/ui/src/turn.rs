//! A page left for another slides out whole as the new one slides in: its title, its tools, what it shows, the colour it
//! stands on. What leaves is its drawing as it was last on the screen, so it goes as it was seen whatever has changed
//! since, and a page changed while another still slides carries on from where it is. What enters is drawn in its place,
//! then moved: it is pressed where it will stand.
//!
//! On a phone the colour at the window's foot is a dock (`Turn::dock`): it is the same one from a page to the next. What
//! the page left had on it goes to a side and out, the dock takes the next one's height, and what that one has comes in
//! from the other side; what is over the dock does the same.
use crate::block::Stands;
use crate::theme::{fade, ground};
use egui::emath::TSTransform;
use egui::epaint::ClippedShape;
use egui::epaint::shape_transform::adjust_colors;
use egui::layers::{PaintList, ShapeIdx};
use egui::{Color32, Rect, Ui, Vec2};
use std::cell::{Cell, RefCell};

/// How much of the window goes with the page left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    /// Another page of the same section: the title's line and the controls stay, what differs in them fades across.
    Body,
    /// Another section, or a page deeper in it: all but the navigation.
    Page,
    /// Into a training that takes the whole window, or out of it.
    Window,
}

/// The parts of a page, in the order they are drawn.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// The colour, as it stands.
    Ground,
    /// What the page shows, on it and over it.
    Body,
    /// What is under the controls while the colour changes there.
    Strip,
    Title,
    Tools,
    Tabs,
    /// The navigation, and what the app has to say in its place.
    Foot,
}
const PARTS: usize = 7;

/// What a frame drew, and where each part of it ends.
#[derive(Default)]
struct Drawing {
    shapes: Vec<ClippedShape>,
    ends: [usize; PARTS],
    window: Option<Rect>,
    /// How much of the page's colour there was under the controls.
    tone: f32,
    /// How the colour stood, and how much of what lay on it and over it was seen: a page left as it came in.
    stands: Stands,
    seen: f32,
    /// The dock had grown into a menu: what it held, its `Tabs` here, is over this height, where its navigation begins.
    menu: Option<f32>,
}

/// A frame's dock grown into a menu, as it was painted: where the page began, its shape, its navigation (`grew`).
#[derive(Clone, Copy)]
pub struct Grew {
    pub page: usize,
    pub dock: [usize; 2],
    pub nav: usize,
    pub stands: Stands,
    pub floor: f32,
}

/// How far to a side what a dock's page shows goes, as a share of the window, by the time it is out of sight.
const ASIDE: f32 = 0.24;

impl Drawing {
    fn part(&self, p: Part) -> &[ClippedShape] { &self.shapes[if p as usize == 0 { 0 } else { self.ends[p as usize - 1] }..self.ends[p as usize]] }
}

thread_local! {
    /// Where the page drawn in this frame is in what is painted, and where each part of it ends (`undock`).
    static PAGE: Cell<Option<(usize, [usize; PARTS])>> = const { Cell::new(None) };
    /// The page being drawn was not there the frame before (`arrives`).
    static ARRIVES: Cell<bool> = const { Cell::new(false) };
    static GREW: Cell<Option<Grew>> = const { Cell::new(None) };
    /// How far from its place the page being drawn is shown (`away`).
    static AWAY: Cell<Vec2> = const { Cell::new(Vec2::ZERO) };
}

/// Whether what is drawn belongs to a page seen for the first time: its buttons are already as they are, whatever the
/// page before had in their places.
pub fn arrives() -> bool { ARRIVES.get() }

/// How far from where it is drawn a page is shown while it slides in: a page heavy to draw begins with what is seen of it.
pub fn away() -> Vec2 { AWAY.get() }

pub struct Turn {
    last: RefCell<Drawing>,
    left: RefCell<Drawing>,
    reach: Cell<Reach>,
    /// Where the page that enters comes from, in windows.
    way: Cell<Vec2>,
    /// The page that enters has not been drawn yet.
    fresh: Cell<bool>,
    /// The colour stays from a page to the next, as a phone's does.
    docked: Cell<bool>,
    /// A finger takes the one away and brings the other (`held`).
    held: Cell<bool>,
}

impl Turn {
    /// The app opens on a page a little low, which rises into place.
    pub fn new() -> Self { Self { last: Default::default(), left: Default::default(), reach: Cell::new(Reach::Page), way: Cell::new(Vec2::new(0.0, 0.06)), fresh: Cell::new(true), docked: Cell::new(false), held: Cell::new(false) } }

    /// The page last drawn leaves, `way` being where the next one comes from. Said twice before a frame, it is one change.
    pub fn leave(&self, reach: Reach, way: Vec2) {
        if self.fresh.replace(true) {
            self.reach.set(self.reach.get().max(reach));
            return;
        }
        self.left.swap(&self.last);
        self.reach.set(reach);
        self.way.set(way);
    }

    /// Says, as a page leaves, whether a finger takes it: the two then go side by side, whole, as far as it does.
    pub fn held(&self, on: bool) { self.held.set(on) }

    /// Says whether this frame's colour is a phone's dock, before it begins.
    pub fn dock(&self, on: bool) { self.docked.set(on && self.left.borrow().window.is_some() && self.reach.get() < Reach::Window) }

    /// The frame is drawn: had its dock grown into a menu, a page left now goes from there.
    pub fn drawn(&self, ui: &Ui) {
        let Some(Grew { page, dock: [from, to], nav, stands, floor }) = GREW.take() else { return };
        let mut last = self.last.borrow_mut();
        ui.ctx().graphics_mut(|g| {
            let list = g.entry(ui.layer_id());
            let end = list.next_idx().0;
            last.shapes.clear();
            // The colour, the page out of focus, what the menu holds, the navigation.
            for (p, (a, b)) in [(Part::Ground, (from, to)), (Part::Body, (page, from)), (Part::Tabs, (to, nav)), (Part::Foot, (nav, end))] {
                last.shapes.extend(list.all_entries().skip(a).take(b - a).filter(|s| s.shape != egui::Shape::Noop).cloned());
                let ends = last.shapes.len();
                last.ends[p as usize..].fill(ends);
            }
        });
        (last.stands, last.seen, last.menu) = (stands, 1.0, Some(floor));
    }

    /// Whether the page drawn now is seen for the first time: its colour stands in its place at once.
    pub fn fresh(&self) -> bool { self.fresh.get() }

    pub fn reach(&self) -> Reach { self.reach.get() }

    /// How much of the colour is under the controls, `tone` being the new page's and `e` how far it has come.
    pub fn tone(&self, tone: f32, e: f32) -> f32 {
        let left = self.left.borrow();
        if e >= 1.0 || left.window.is_none() { tone } else { left.tone + (tone - left.tone) * e }
    }

    /// Begins a frame, the entering page being `e` of the way in: what leaves is drawn first.
    pub fn frame<'a>(&'a self, ui: &Ui, window: Rect, e: f32) -> Frame<'a> {
        let (ctx, layer) = (ui.ctx().clone(), ui.layer_id());
        ARRIVES.set(self.fresh.get());
        if e >= 1.0 || self.left.borrow().window != Some(window) { *self.left.borrow_mut() = Drawing::default() }
        let reach = self.reach.get();
        // The dock's page is drawn in its place; what is seen of the two is put together once it is (`finish`).
        let docked = self.docked.get() && e < 1.0 && self.left.borrow().window.is_some();
        let px = ctx.pixels_per_point();
        let whole = |v: Vec2| ((v * window.size()) * px).round() / px;
        let gone = whole(self.way.get() * -e);
        // The two pages touch: what one leaves the other takes.
        let come = if e >= 1.0 || docked { Vec2::ZERO } else { gone + whole(self.way.get()) };
        let (from, body) = ctx.graphics_mut(|g| {
            let list = g.entry(layer);
            let from = list.next_idx().0;
            let left = self.left.borrow();
            for p in [Part::Ground, Part::Body, Part::Title, Part::Tools, Part::Tabs, Part::Foot] {
                if left.window.is_none() || docked || (p == Part::Foot && reach < Reach::Window) || (p > Part::Body && reach < Reach::Page) { continue }
                for s in left.part(p) {
                    let clip = s.clip_rect.translate(gone);
                    if !clip.intersects(window) { continue }
                    let at = list.next_idx();
                    list.add(clip, s.shape.clone());
                    list.mutate_shape(at, |x| x.transform_after_tessellation = TSTransform::from_translation(gone) * s.transform_after_tessellation);
                }
            }
            (from, list.next_idx().0)
        });
        AWAY.set(come);
        Frame { turn: self, ctx, layer, window, from, body, ends: [from; PARTS], at: 0, e, come, tone: 1.0, docked, stands: Stands::default() }
    }
}

/// Says that the dock has grown into a menu, once all of it is painted.
pub fn grew(g: Grew) { GREW.set(Some(g)) }

/// Takes a phone's dock off the page just drawn, for what it becomes: what lay on it, then its navigation; and where the
/// page begins in what is painted. Nothing where there is none, or while it still goes from one page's to another's.
pub fn undock(ui: &Ui, window: Rect) -> Option<([Vec<ClippedShape>; 2], usize)> {
    let (stands, (from, ends)) = (crate::block::stands(), PAGE.take()?);
    if stands.top <= 0.0 { return None }
    let mut off = [vec![], vec![]];
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(ui.layer_id());
        let page: Vec<ClippedShape> = list.all_entries().skip(from).take(ends[PARTS - 1] - from).cloned().collect();
        for (i, s) in page.into_iter().enumerate().map(|(i, s)| (from + i, s)) {
            let at = s.transform_after_tessellation * s.shape.visual_bounding_rect();
            if i >= ends[Part::Ground as usize] && !stands.holds(window, at.intersect(s.clip_rect).center()) { continue }
            list.reset_shape(ShapeIdx(i));
            if i >= ends[Part::Ground as usize] { off[(i >= ends[Part::Tabs as usize]) as usize].push(s) }
        }
    });
    Some((off, from))
}

/// Draws again what was taken off, moved by `by`, `seen` of it, within `clip`; each thing goes out as it comes to its top.
pub fn again(ui: &Ui, shapes: &[ClippedShape], by: Vec2, clip: Rect, seen: f32) {
    if seen <= 0.0 { return }
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(ui.layer_id());
        for s in shapes {
            let seen = if by.y < 0.0 { seen * (((s.transform_after_tessellation * s.shape.visual_bounding_rect()).bottom() + by.y - clip.top()) / 56.0).clamp(0.0, 1.0) } else { seen };
            if seen <= 0.0 { continue }
            let at = list.next_idx();
            list.add(s.clip_rect.translate(by).intersect(clip), s.shape.clone());
            list.mutate_shape(at, |x| {
                if seen < 1.0 { faded(&mut x.shape, seen) }
                x.transform_after_tessellation = TSTransform::from_translation(by) * s.transform_after_tessellation
            });
        }
    });
}

/// A frame being drawn, part after part.
pub struct Frame<'a> {
    turn: &'a Turn,
    ctx: egui::Context,
    layer: egui::LayerId,
    window: Rect,
    /// Where it begins in what is painted, and where the entering page does, after the one that leaves.
    from: usize,
    body: usize,
    ends: [usize; PARTS],
    at: usize,
    e: f32,
    come: Vec2,
    tone: f32,
    docked: bool,
    stands: Stands,
}

impl Frame<'_> {
    /// All that was drawn since the part before is `p`. One that stays in its place shows what differs in it from the
    /// page left: that fades out, then what is new fades in.
    pub fn end(&mut self, p: Part) {
        let (turning, e) = (self.e < 1.0 && self.turn.reach.get() == Reach::Body && matches!(p, Part::Title | Part::Tools), self.e);
        let start = self.ends[self.at.max(1) - 1].max(self.from);
        let start = if self.at == 0 { self.body } else { start };
        let end = self.ctx.graphics_mut(|g| {
            let list = g.entry(self.layer);
            let left = self.turn.left.borrow();
            if turning && left.window.is_some() { across(list, start, left.part(p), e) }
            list.next_idx().0
        });
        for i in self.at..=p as usize { self.ends[i] = if i == p as usize { end } else { start } }
        self.at = p as usize + 1;
    }

    /// How much of the colour is under the controls.
    pub fn tone(&mut self, tone: f32) { self.tone = tone }

    /// How the colour stands under the page that enters, once it has come.
    pub fn stands(&mut self, stands: Stands) { self.stands = stands }

    /// Moves the page that enters where it is on its way, and keeps the drawing for when it leaves.
    pub fn finish(self) {
        if self.docked { return self.finish_docked() }
        let goes = match self.turn.reach.get() { Reach::Body => Part::Body, Reach::Page => Part::Tabs, Reach::Window => Part::Foot };
        self.ctx.graphics_mut(|g| {
            let list = g.entry(self.layer);
            if self.come != Vec2::ZERO {
                // Not what is under the controls, which stays with them.
                let (body, strip) = (self.ends[Part::Body as usize], self.ends[Part::Strip as usize]);
                for (a, b) in [(self.body, body), (strip, self.ends[goes as usize].max(strip))] { list.transform_after_rounding_range(ShapeIdx(a), ShapeIdx(b), TSTransform::from_translation(self.come)) }
            }
            let mut last = self.turn.last.borrow_mut();
            last.shapes.clear();
            // Cut at the window: what had already left does not come back with it.
            last.shapes.extend(list.all_entries().skip(self.from).take(self.ends[PARTS - 1] - self.from).map(|s| ClippedShape { clip_rect: s.clip_rect.intersect(self.window), ..s.clone() }));
            last.ends = self.ends.map(|i| i - self.from);
            last.window = Some(self.window);
            (last.tone, last.stands, last.seen, last.menu) = (self.tone, self.stands, 1.0, None);
        });
        PAGE.set(Some((self.from, self.ends)));
        self.close();
    }

    /// The two pages put together around the dock. In the first half of the way what is left is seen, going to a side as
    /// it fades; in the second, what comes, from the other side. Each is hidden by the colour it lies on, drawn over it as
    /// much as it is gone: what lies on the dock is cut at its edge, which goes from the one's height to the other's.
    fn finish_docked(self) {
        PAGE.set(None);
        let (e, px, way) = (self.e, self.ctx.pixels_per_point(), self.turn.way.get());
        // What goes with its page; the rest stays in its place.
        let whole = |v: Vec2| ((v * self.window.size()) * px).round() / px;
        let (mut last, left) = (self.turn.last.borrow_mut(), self.turn.left.borrow());
        // Out of a menu, all of the page changes.
        let page = self.turn.reach.get() == Reach::Page || left.menu.is_some();
        let goes = |p: Part| p == Part::Body || page && matches!(p, Part::Title | Part::Tools | Part::Tabs);
        let now = left.stands.between(self.stands, e);
        let mut new = Drawing { window: Some(self.window), stands: self.stands, ..Default::default() };
        self.ctx.graphics_mut(|g| {
            let list = g.entry(self.layer);
            new.shapes.extend(list.all_entries().skip(self.from).take(self.ends[PARTS - 1] - self.from).cloned());
            new.ends = self.ends.map(|i| i - self.from);
            for i in self.from..self.ends[PARTS - 1] { list.reset_shape(ShapeIdx(i)) }
        });
        let leaving = e < 0.5;
        // Under a finger, both are seen, one right after the other.
        let held = self.turn.held.get();
        let (from, by, seen) = if held { (&*left, whole(way * -e), 1.0) } else if leaving { (&*left, whole(way * -ASIDE * 2.0 * e), left.seen * (1.0 - e * 2.0)) } else { (&new, whole(way * ASIDE * 2.0 * (1.0 - e)), e * 2.0 - 1.0) };
        let painter = egui::Painter::new(self.ctx.clone(), self.layer, self.window);
        // What is over the dock ends at its edge, and what lies on it within it, its round corners too.
        let (room, hill) = now.room(self.window);
        // A menu goes down as the dock does, behind the navigation, and what the next page has on it comes from over it.
        let room = left.menu.map_or(room, |floor| room.with_max_y(floor));
        let on_by = by + Vec2::new(0.0, left.menu.map_or(0.0, |_| if leaving { left.stands.top - now.top } else { self.stands.top - now.top }));
        let ends = Rect::from_min_max(self.window.min, egui::pos2(self.window.right(), if now.top <= -3.5 { self.window.bottom() } else { room.top() }));
        // Each part of what is seen now, kept for when it leaves before it has come.
        let (mut dock, mut body, mut rest): (Vec<ClippedShape>, Vec<ClippedShape>, [Vec<ClippedShape>; PARTS]) = Default::default();
        let put = |s: &ClippedShape, clip: Rect, by: Vec2| {
            let mut s = ClippedShape { clip_rect: s.clip_rect.translate(by).intersect(clip), shape: s.shape.clone(), transform_after_tessellation: TSTransform::from_translation(by) * s.transform_after_tessellation };
            // The colour is not drawn over itself: where it has two shapes, what lies on it fades by itself.
            if clip == room && hill.is_some() || Some(clip) == hill { faded(&mut s.shape, seen) }
            if s.clip_rect.is_positive() {
                self.ctx.graphics_mut(|g| {
                    let list = g.entry(self.layer);
                    let at = list.next_idx();
                    list.add(s.clip_rect, s.shape.clone());
                    list.mutate_shape(at, |x| x.transform_after_tessellation = s.transform_after_tessellation);
                });
            }
            s
        };
        let parts = [Part::Body, Part::Title, Part::Tools, Part::Tabs];
        let of = |from: &'_ Drawing| -> (Vec<ClippedShape>, Vec<ClippedShape>) {
            let (on, over): (Vec<_>, Vec<_>) = parts.into_iter().filter(|p| goes(*p)).flat_map(|p| from.part(p).iter().map(move |s| (p, s))).partition(|(p, s)| {
                if leaving && left.menu.is_some() { return *p == Part::Tabs }
                let at = s.transform_after_tessellation * s.shape.visual_bounding_rect();
                from.stands.holds(self.window, at.intersect(s.clip_rect).center())
            });
            [on, over].map(|l| l.into_iter().map(|(_, s)| s.clone()).collect()).into()
        };
        let (on, over) = of(from);
        body.extend(over.iter().map(|s| put(s, ends, by)));
        // The next one begins where this one ends, to the pixel.
        let (next, next_by) = (if held { of(&new) } else { Default::default() }, by + whole(way));
        body.extend(next.1.iter().map(|s| put(s, ends, next_by)));
        painter.rect_filled(self.window, 0.0, fade(ground(), 1.0 - seen));
        let begins = self.ctx.graphics_mut(|g| g.entry(self.layer).next_idx().0);
        now.draw(&painter, self.window, 1.0);
        self.ctx.graphics_mut(|g| dock.extend(g.entry(self.layer).all_entries().skip(begins).cloned()));
        for room in [Some(room), hill].into_iter().flatten() {
            body.extend(on.iter().map(|s| put(s, room, on_by)));
            body.extend(next.0.iter().map(|s| put(s, room, next_by)));
        }
        if hill.is_none() { now.draw(&painter, self.window, 1.0 - seen) }
        now.round(&painter, self.window);
        for p in [Part::Title, Part::Tools, Part::Tabs, Part::Foot] {
            if !goes(p) { rest[p as usize].extend(new.part(p).iter().map(|s| put(s, self.window, Vec2::ZERO))) }
        }
        (rest[Part::Ground as usize], rest[Part::Body as usize]) = (dock, body);
        last.shapes.clear();
        for (i, part) in rest.iter_mut().enumerate() {
            last.shapes.append(part);
            last.ends[i] = last.shapes.len();
        }
        (last.window, last.tone, last.stands, last.seen, last.menu) = (Some(self.window), self.tone, now, seen, None);
        drop((last, left));
        self.close();
    }

    fn close(&self) {
        // A frame thrown away to be laid out again was not seen.
        if !self.ctx.will_discard() { self.turn.fresh.set(false) }
        ARRIVES.set(false);
        AWAY.set(Vec2::ZERO);
    }
}

/// The window as it was before it changed colours or language, all of it at once.
#[derive(Default)]
pub struct Before {
    layers: Vec<(egui::LayerId, Vec<Worn>)>,
    /// Another language says it with other words: the old ones fade out over the new.
    words: bool,
    left: Option<crate::spring::Spring>,
}

/// A shape as it was, and its colours in the order `adjust_colors` goes through them.
struct Worn {
    was: ClippedShape,
    colours: Vec<Color32>,
}

impl Worn {
    /// Whether `now` is the same thing drawn again: its kind, as many colours, its place unless it may have moved.
    fn is(&self, now: &ClippedShape, count: usize, moved: bool) -> bool {
        let (a, b) = (self.was.shape.visual_bounding_rect(), now.shape.visual_bounding_rect());
        std::mem::discriminant(&self.was.shape) == std::mem::discriminant(&now.shape) && self.colours.len() == count && (moved || (a.min - b.min).abs().max_elem() < 1.5 && (a.max - b.max).abs().max_elem() < 1.5)
    }
}

thread_local! {
    /// The colours a shape is read into or given, one after the other: `adjust_colors` takes nothing it could borrow.
    static COLOURS: RefCell<(Vec<Color32>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

pub(crate) fn colours_of(s: &egui::Shape) -> Vec<Color32> {
    COLOURS.with_borrow_mut(|c| c.0.clear());
    adjust_colors(&mut s.clone(), |c| COLOURS.with_borrow_mut(|all| all.0.push(*c)));
    COLOURS.with_borrow_mut(|c| std::mem::take(&mut c.0))
}

/// `s` in the colours `was` had, `k` of the way to its own.
pub(crate) fn dyed(s: &mut egui::Shape, was: &[Color32], k: f32) {
    COLOURS.with_borrow_mut(|c| {
        c.0.clear();
        c.0.extend_from_slice(was);
        c.1 = 0;
    });
    adjust_colors(s, move |c| {
        let was = COLOURS.with_borrow_mut(|(all, i)| {
            *i += 1;
            all.get(*i - 1).copied()
        });
        if let Some(was) = was.filter(|w| *w != Color32::PLACEHOLDER && *c != Color32::PLACEHOLDER) { *c = was.lerp_to_gamma(*c, k) }
    });
    COLOURS.with_borrow_mut(|c| c.0.clear());
}

impl Before {
    /// Keeps what this frame drew, to be called as the change is made. Changed again before it is over, it carries on
    /// from what is seen.
    pub fn keep(&mut self, ctx: &egui::Context, words: bool) {
        // The page's own layer, then what floats over it, as they are painted.
        let page = egui::LayerId::background();
        let mut layers: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().filter(|l| l.order != egui::Order::Debug && *l != page).collect());
        layers.sort_by_key(|l| l.order);
        layers.insert(0, page);
        let read = |s: &ClippedShape| Worn { was: s.clone(), colours: if words { Vec::new() } else { colours_of(&s.shape) } };
        self.layers = ctx.graphics(|g| layers.into_iter().filter_map(|l| Some((l, g.get(l)?.all_entries().map(read).collect()))).collect());
        self.words = words;
        self.left = Some(crate::spring::Spring::smooth(1.0));
    }

    /// A frame was drawn: it is seen a little less like the window was at each one.
    pub fn draw(&mut self, ctx: &egui::Context) {
        let Some(left) = &mut self.left else { return };
        left.to(0.0);
        let moving = left.step(ctx.input(|i| i.stable_dt));
        let k = left.value.clamp(0.0, 1.0);
        ctx.graphics_mut(|g| {
            if self.words {
                let list = g.entry(egui::LayerId::new(egui::Order::Debug, egui::Id::unique("before")));
                for s in self.layers.iter().flat_map(|l| &l.1).map(|w| &w.was) {
                    let at = list.next_idx();
                    list.add(s.clip_rect, s.shape.clone());
                    list.mutate_shape(at, |x| {
                        faded(&mut x.shape, k);
                        x.transform_after_tessellation = s.transform_after_tessellation
                    });
                }
                return;
            }
            for (layer, worn) in &self.layers {
                let Some(list) = g.get_mut(*layer) else { continue };
                let count: Vec<usize> = list.all_entries().map(|s| colours_of(&s.shape).len()).collect();
                // What is where it was, in the order it is drawn; then, between two of those, what may have moved.
                let mut found: Vec<Option<usize>> = Vec::with_capacity(count.len());
                let mut at = 0;
                for (s, n) in list.all_entries().zip(&count) {
                    let j = worn.iter().enumerate().skip(at).take(24).find(|(_, w)| w.is(s, *n, false)).map(|(j, _)| j);
                    if let Some(j) = j { at = j + 1 }
                    found.push(j);
                }
                at = 0;
                for i in 0..found.len() {
                    if found[i].is_none() {
                        let end = found[i..].iter().flatten().next().copied().unwrap_or(worn.len());
                        let s = list.all_entries().nth(i);
                        found[i] = (at..end).find(|&j| s.is_some_and(|s| worn[j].is(s, count[i], true)));
                    }
                    let Some(j) = found[i] else { continue };
                    list.mutate_shape(ShapeIdx(i), |x| dyed(&mut x.shape, &worn[j].colours, 1.0 - k));
                    at = j + 1;
                }
            }
        });
        if moving && k > 0.004 { ctx.request_repaint() } else { *self = Self::default() }
    }
}

pub(crate) fn faded(s: &mut egui::Shape, k: f32) { adjust_colors(s, move |c| if *c != Color32::PLACEHOLDER { *c = c.gamma_multiply(k) }) }

/// What was drawn from `start` on takes the place of `old`: the same shapes stay, the others go in the first half of the
/// way and come in the second.
fn across(list: &mut PaintList, start: usize, old: &[ClippedShape], e: f32) {
    let new: Vec<ClippedShape> = list.all_entries().skip(start).cloned().collect();
    let (gone, come) = ((1.0 - e * 2.0).max(0.0), (e * 2.0 - 1.0).max(0.0));
    for (i, s) in new.iter().enumerate() {
        if !old.contains(s) { list.mutate_shape(ShapeIdx(start + i), |x| faded(&mut x.shape, come)) }
    }
    if gone <= 0.0 { return }
    for s in old.iter().filter(|s| !new.contains(s)) {
        let at = list.next_idx();
        list.add(s.clip_rect, s.shape.clone());
        list.mutate_shape(at, |x| {
            faded(&mut x.shape, gone);
            x.transform_after_tessellation = s.transform_after_tessellation
        });
    }
}
