//! The panel of flat colour on a page's ground, over the window's controls. It is what is yours there: the time just made,
//! the step to do, the side you play. One for the whole app: from a page to the next, and as the timer is held, its edges
//! move. What it shows of a list is one with it: a tab goes out of its side, as round and as far from its neighbours as they
//! are from each other.
use crate::spring::Spring;
use crate::theme::*;
use egui::{Painter, Rect, Vec2, pos2, vec2};
use std::cell::Cell;

/// What is left between two things that belong together: the panel and the tabs beside it, a tab and the next.
pub fn gap() -> f32 { if crate::kit::phone() { 8.0 } else { 12.0 } }

/// How far the panel goes past what lies on it, across and down. What lies on it so keeps the page's own margins: the
/// words over the panel and those on it begin on one line.
pub fn pad(low: bool) -> Vec2 { if crate::kit::phone() { Vec2::splat(12.0) } else if low { vec2(24.0, 14.0) } else { Vec2::splat(24.0) } }

/// How round its corners are.
pub fn round() -> f32 { if crate::kit::phone() { 34.0 } else { 36.0 } }

/// The side of the panel a tab goes out of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Right,
    Top,
}

/// What goes out of the panel, one with it: where it begins along that side (down the right one, across the top), how much
/// of the side it takes, how far it goes, how round its own corners are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tab {
    pub side: Side,
    pub from: f32,
    pub size: f32,
    pub out: f32,
    pub round: f32,
}

/// What a page asks of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    /// How high it stands over the page's floor; none, and all of the page is on the ground.
    pub height: Option<f32>,
    /// How much of the page's width it leaves at its right.
    pub aside: f32,
    pub tab: Option<Tab>,
    /// How much of the colour it has (`theme::shade_of`).
    pub tone: f32,
    /// It follows a hold or a count: the share of its height it has now, taken at once.
    pub live: Option<f32>,
    /// A page has its main button at its foot: room is kept for it (`start`), on the panel where there is one.
    pub start: bool,
}

/// None: all on the ground.
impl Default for Block {
    fn default() -> Self { Self { height: None, aside: 0.0, tab: None, tone: 1.0, live: None, start: false } }
}

impl Block {
    pub fn tall(height: f32) -> Self { Self { height: Some(height), ..Self::default() } }
}

/// Where a page's content lies: its sides, its floor, and the foot of the panel under it.
#[derive(Clone, Copy, Debug)]
pub struct Lies {
    pub left: f32,
    pub right: f32,
    pub floor: f32,
    pub foot: f32,
}

/// It as it stands, on its way to the page's: how high it is, how far its foot is over the window's, how much of the width
/// it leaves, how far its tab goes, its tone.
pub struct Standing {
    at: Cell<[Spring; 5]>,
    tab: Cell<Option<Tab>>,
}

thread_local! {
    /// Where it is in the window drawn, and its tab, for what a page draws over them (`covers`, `split`).
    static PANEL: Cell<Rect> = const { Cell::new(Rect::NOTHING) };
    static TAB: Cell<Rect> = const { Cell::new(Rect::NOTHING) };
}

impl Standing {
    pub fn new() -> Self { Self { at: Cell::new([Spring::with(0.0, 150.0, 0.82), Spring::smooth(0.0), Spring::smooth(0.0), Spring::smooth(0.0), Spring::smooth(1.0)]), tab: Cell::new(None) } }

    /// Whether it still has somewhere to go.
    pub fn restless(&self) -> bool { self.at.get().iter().any(|s| !s.settled()) }

    /// Moves on by `dt` seconds.
    pub fn step(&mut self, dt: f32) -> bool {
        self.at.get_mut().iter_mut().fold(false, |moving, s| s.step(dt) | moving)
    }

    /// Sends it to `block`, where the page `lies`, and draws it as it stands. A page that comes in (`fresh`), as the window
    /// opening, has it already in its place.
    pub fn draw(&self, painter: &Painter, window: Rect, block: &Block, lies: Lies, low: bool, fresh: bool) {
        let mut at = self.at.get();
        let there = block.height.is_some();
        let tall = block.height.map_or(0.0, |h| lies.foot - lies.floor + h);
        if block.tab.is_some() { self.tab.set(block.tab) }
        // One that goes, goes where it is: down into its own foot.
        let keep = |i: usize, v: f32| if there { v } else { at[i].target };
        let whole = tall;
        let aims = [tall * block.live.unwrap_or(1.0), keep(1, window.bottom() - lies.foot), keep(2, block.aside), block.tab.map_or(0.0, |t| t.out), keep(4, block.tone)];
        // One that comes where there was none has its foot in its place.
        let new = at[0].value < 1.0;
        for (i, (s, aim)) in at.iter_mut().zip(aims).enumerate() {
            if fresh || (new && i > 0 && i != 3) || (block.live.is_some() && i == 0) { s.set(aim) } else { s.to(aim) }
        }
        self.at.set(at);
        let [tall, foot, aside, out, tone] = at.map(|s| s.value);
        set_tone(tone.clamp(0.0, 1.0));
        let pad = pad(low);
        let foot = window.bottom() - foot;
        let panel = Rect::from_min_max(pos2(lies.left - pad.x, foot - tall.max(0.0)), pos2(lies.right + pad.x - aside, foot));
        PANEL.set(panel);
        TAB.set(Rect::NOTHING);
        if tall < 0.5 { return }
        // Draining, or on its way up, the panel moves and the tab at its side stays by what it tells.
        let sunk = if there { (whole - tall).max(0.0) } else { 0.0 };
        let tab = self.tab.get().filter(|_| out > 0.5).map(|t| Tab { out, from: if t.side == Side::Right { t.from - sunk } else { t.from }, ..t });
        if let Some(t) = tab {
            let r = t.rect(panel);
            // What is left of it beside what is left of the panel.
            TAB.set(if t.side == Side::Right { r.with_min_y(r.top().max(panel.top())).with_max_y(r.bottom().min(panel.bottom())) } else { r })
        }
        crate::shape::panel(painter, panel, round(), tab, gap(), shade_of(tone));
    }
}

impl Tab {
    /// Where it is, out of `panel`.
    pub fn rect(&self, panel: Rect) -> Rect {
        match self.side {
            Side::Right => Rect::from_min_size(pos2(panel.right(), panel.top() + self.from), vec2(self.out, self.size)),
            Side::Top => Rect::from_min_size(pos2(panel.left() + self.from, panel.top() - self.out), vec2(self.size, self.out)),
        }
    }
}

/// The panel where it stands now, and its tab; without height where there is none.
pub fn panel() -> Rect { PANEL.get() }
pub fn tab() -> Rect { TAB.get() }

/// Where its upper edge is, now.
pub fn edge() -> f32 { PANEL.get().top() }

/// Whether the panel stands at the height `y`, now.
pub fn covers(y: f32) -> bool { PANEL.get().y_range().contains(y) && PANEL.get().height() > 1.0 }

/// Draws `f` as lying on what is at `y` now: the panel or the ground.
pub fn over<R>(y: f32, f: impl FnOnce() -> R) -> R { on_block_if(covers(y), f) }

/// What draws over the whole window, whatever part of it the page's body has.
pub fn painter(ui: &egui::Ui) -> Painter {
    let mut p = ui.painter().clone();
    p.set_clip_rect(ui.ctx().viewport_rect());
    p
}

/// Draws what the panel's edges may cross: around it in the ground's colours, on it in those that read there.
pub fn split(painter: &Painter, mut draw: impl FnMut(&Painter)) {
    let clip = painter.clip_rect();
    let on = PANEL.get().intersect(clip);
    if !on.is_positive() { return on_block_if(false, || draw(painter)) }
    let around = [
        Rect::from_min_max(clip.min, pos2(clip.right(), on.top())),
        Rect::from_min_max(pos2(clip.left(), on.bottom()), clip.max),
        Rect::from_min_max(pos2(clip.left(), on.top()), on.left_bottom()),
        Rect::from_min_max(on.right_top(), pos2(clip.right(), on.bottom())),
    ];
    on_block_if(false, || for r in around { if r.is_positive() { draw(&painter.with_clip_rect(r)) } });
    on_block_if(true, || draw(&painter.with_clip_rect(on)))
}

const START: &str = "block-start";

/// Where a page draws its main button at its foot, when it has one.
pub fn set_start_room(ui: &egui::Ui, room: Option<Rect>) { ui.data_mut(|d| { d.insert_temp(egui::Id::unique(START), room); }) }

/// Draws `f`, a page's main button, in the room kept for it at its foot; false where there is none.
pub fn start(ui: &mut egui::Ui, f: impl FnOnce(&mut egui::Ui)) -> bool {
    let Some(rect) = ui.data(|d| d.get_temp::<Option<Rect>>(egui::Id::unique(START))).flatten() else { return false };
    over(rect.center().y, || ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect.expand(6.0));
        f(ui)
    }));
    true
}
