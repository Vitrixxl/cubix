//! The flat colour that stands on a page's ground, from the bottom of the window up to where the page wants it. It is
//! what is yours there: the time just made, the step to do, the side you play. One for the whole app: from a page to
//! the next, and as the timer is held, its edge moves.
use crate::spring::Spring;
use crate::theme::*;
use egui::{Painter, Rect, pos2, vec2};
use std::cell::Cell;

/// What a page asks of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    /// How high it stands over the page's controls; none, and they lie on the ground.
    pub height: Option<f32>,
    /// How much higher its left side stands, and the share of the window that side has.
    pub hill: (f32, f32),
    /// How much of the colour it has (`theme::shade_of`).
    pub tone: f32,
    /// It follows a hold or a count: the share of its height it has now, from the window's bottom, taken at once.
    pub live: Option<f32>,
    /// How much of it is seen: a phone's dock goes out as a solve begins, what lay on it gone before it.
    pub seen: f32,
    /// A phone's page has its main button among the controls: room is kept for it (`start`).
    pub start: bool,
}

/// Under the controls alone.
impl Default for Block {
    fn default() -> Self { Self { height: Some(0.0), hill: (0.0, 0.5), tone: 1.0, live: None, seen: 1.0, start: false } }
}

impl Block {
    /// A page all on the ground, its controls too: where cubes are looked at.
    pub fn none() -> Self { Self { height: None, ..Self::default() } }
    pub fn tall(height: f32) -> Self { Self { height: Some(height), ..Self::default() } }
}

/// How what stands at the window's foot floats: how far from its sides, how far from its foot, over the system's bar; and
/// the room in it around what is pressed there, the same under it, over it and (to what a page's margin leaves) beside it.
#[derive(Clone, Copy)]
struct Float {
    side: f32,
    foot: f32,
    pad: f32,
}

thread_local! {
    static FLOAT: Cell<Float> = const { Cell::new(Float { side: 14.0, foot: 14.0, pad: 22.0 }) };
}

/// Says what window this frame is of: a phone's, or a wide one that may have little height; `bar`, what the system covers of
/// its foot.
pub fn set_float(phone: bool, height: f32, bar: f32) {
    FLOAT.set(if phone { Float { side: 8.0, foot: bar.max(8.0), pad: 12.0 } } else if height < 480.0 { Float { side: 8.0, foot: bar + 8.0, pad: 10.0 } } else { Float { side: 14.0, foot: bar + 14.0, pad: 22.0 } });
}

pub fn float() -> f32 { FLOAT.get().side }
pub fn foot() -> f32 { FLOAT.get().foot }
pub fn pad() -> f32 { FLOAT.get().pad }

/// What it covers, its edge at `edge`, and how round it is: it floats, less and less as it comes to fill the window.
pub fn body(window: Rect, edge: f32) -> (Rect, f32) {
    let k = ((edge - window.top()) / 60.0).clamp(0.0, 1.0);
    let at = Rect::from_min_max(pos2(window.left() + float() * k, edge), window.max - vec2(float(), foot()) * k);
    (at, corner(window, edge).min(at.height() / 2.0).max(0.0))
}

/// How round its two top corners are, its edge at `edge`: less where it is low, and none once it fills the window.
pub fn corner(window: Rect, edge: f32) -> f32 {
    let r: f32 = if window.width() < 700.0 { 36.0 } else { 56.0 };
    r.min((window.bottom() - edge) * 0.46).min((edge - window.top()) * 0.6).max(0.0)
}

/// How the colour stands in a frame: how high its edge is over the window's bottom, how much higher its left side is and
/// the share of the window that side has, its tone.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Stands {
    pub top: f32,
    pub hill: (f32, f32),
    pub tone: f32,
}

impl Stands {
    /// `k` of the way to `to`. Where one of the two pages has none, it comes out of the ground's colour in its place.
    pub fn between(self, to: Self, k: f32) -> Self {
        let none = |s: Self, other: Self| if s.top <= -3.5 { Self { top: other.top, hill: (0.0, other.hill.1), tone: 0.0 } } else { s };
        let (a, b) = (none(self, to), none(to, self));
        let at = |a: f32, b: f32| a + (b - a) * k;
        Self { top: at(a.top, b.top), hill: (at(a.hill.0, b.hill.0), if b.hill.0 > 0.5 { b.hill.1 } else { a.hill.1 }), tone: at(a.tone, b.tone) }
    }

    /// Whether what is at `p` lies on it.
    pub fn holds(&self, window: Rect, p: egui::Pos2) -> bool {
        let edge = window.bottom() - self.top;
        p.y >= edge || (self.hill.0 > 0.5 && p.y >= edge - self.hill.0 && p.x < window.left() + window.width() * self.hill.1)
    }

    /// The room it covers, and its left side's over it, when it has one.
    pub fn room(&self, window: Rect) -> (Rect, Option<Rect>) {
        let at = body(window, window.bottom() - self.top).0;
        (at, (self.hill.0 > 0.5).then(|| Rect::from_min_max(pos2(at.left(), at.top() - self.hill.0), pos2(window.left() + window.width() * self.hill.1, at.top()))))
    }

    /// Draws the ground around its round corners: what lies on it, cut straight at its sides, would be seen past them.
    pub fn round(&self, painter: &Painter, window: Rect) {
        if self.top <= -3.5 { return }
        let ((at, hill), r) = (self.room(window), body(window, window.bottom() - self.top).1);
        let corner = |p: egui::Pos2, r: f32, x: f32, y: f32| crate::shape::fillet(painter, p, r, vec2(x, y), ground());
        match hill {
            Some(h) => {
                let r = crate::shape::hill_round(h.height());
                // What the page has beside it stands at its other corner.
                corner(h.left_top(), r, 1.0, 1.0);
            }
            None => corner(at.left_top(), r, 1.0, 1.0),
        }
        corner(at.right_top(), r, -1.0, 1.0);
        corner(at.left_bottom(), r, 1.0, -1.0);
        corner(at.right_bottom(), r, -1.0, -1.0);
    }

    /// Draws it, `seen` of it: over what lies on it, it hides that much.
    pub fn draw(&self, painter: &Painter, window: Rect, seen: f32) { self.draw_in(painter, window, fade(shade_of(self.tone), seen)) }

    /// The same in a colour of its own, on its way to being another thing.
    pub fn draw_in(&self, painter: &Painter, window: Rect, c: Color) {
        if self.top <= -4.0 + 0.5 { return }
        let edge = window.bottom() - self.top;
        let (at, r) = body(window, edge);
        if at.height() <= 0.0 { return }
        if self.hill.0 <= 0.5 {
            painter.rect_filled(at, crate::surface::radius(r), c);
            return;
        }
        // Its left side goes down into it: each place is drawn once, as it may be seen through.
        let side = Rect::from_min_max(pos2(at.left(), edge - self.hill.0), pos2(window.left() + window.width() * self.hill.1, edge));
        let (under, all) = (edge + crate::shape::UNDER, painter.clip_rect());
        for part in [Rect::from_min_max(pos2(side.right(), all.top()), pos2(all.right(), under)), Rect::from_min_max(pos2(all.left(), under), all.max)] {
            painter.with_clip_rect(part.intersect(all)).rect_filled(at, crate::surface::radius(r), c);
        }
        crate::shape::hill(painter, side, c)
    }
}

/// It as it stands, on its way to the page's: how high its edge is over the window's bottom, its left side's over
/// it, its tone.
pub struct Standing {
    at: Cell<[Spring; 3]>,
    /// How far from the window's foot it floated: what changes there (a keyboard) takes it along at once.
    foot: Cell<f32>,
}

thread_local! {
    /// Where its edge is in the window drawn, for what a page draws over it (`covers`, `split`).
    static EDGE: Cell<f32> = const { Cell::new(f32::INFINITY) };
    /// How it stands there, for what grows out of it (`shell::popover`).
    static NOW: Cell<Stands> = const { Cell::new(Stands { top: -4.0, hill: (0.0, 0.5), tone: 1.0 }) };
    /// How much of it is seen there.
    static SEEN: Cell<f32> = const { Cell::new(1.0) };
}

impl Standing {
    pub fn new() -> Self { Self { at: Cell::new([Spring::with(0.0, 150.0, 0.82), Spring::smooth(0.0), Spring::smooth(1.0)]), foot: Cell::new(0.0) } }

    /// Whether it still has somewhere to go.
    pub fn restless(&self) -> bool { self.at.get().iter().any(|s| !s.settled()) }

    /// Moves on by `dt` seconds.
    pub fn step(&mut self, dt: f32) -> bool {
        self.at.get_mut().iter_mut().fold(false, |moving, s| s.step(dt) | moving)
    }

    /// Sends it to `block`, its foot `foot` high over the window's bottom, and draws it as it stands. A page that comes in
    /// (`fresh`), as the window opening, has it already in its place. Answers how it stands.
    pub fn draw(&self, painter: &Painter, window: Rect, block: &Block, foot: f32, fresh: bool) -> Stands {
        let mut at = self.at.get();
        let under = self::foot();
        at[0].shift(under - self.foot.replace(under));
        // Out of the window when there is none, its edge just under it.
        let tall = block.height.map_or(-4.0, |h| foot + h);
        let aims = [block.live.map_or(tall, |share| tall * share - 4.0 * (1.0 - share).max(0.0)), block.hill.0, if block.height.is_some() { block.tone } else { at[2].target }];
        for (i, (s, aim)) in at.iter_mut().zip(aims).enumerate() {
            if fresh || (block.live.is_some() && i == 0) { s.set(aim) } else { s.to(aim) }
        }
        self.at.set(at);
        let [top, hill, tone] = at.map(|s| s.value);
        set_tone(tone.clamp(0.0, 1.0));
        EDGE.set(window.bottom() - top);
        SEEN.set(block.seen);
        let stands = Stands { top, hill: (hill, block.hill.1), tone };
        NOW.set(stands);
        stands.draw(painter, window, block.seen);
        stands
    }
}

/// How much of the colour there is under the controls: none of it where a page is all on the ground, or while it drains
/// out of the window.
pub fn under(block: &Block) -> f32 { if block.height.is_some() && block.live.is_none() { block.tone } else { 0.0 } }

/// Where its edge is, now.
pub fn edge() -> f32 { EDGE.get() }

/// How it stands, now, or will once the page that comes has come.
pub fn stands() -> Stands { NOW.get() }

/// How much of it is seen, now: what lies on it is gone first (`on`).
pub fn seen() -> f32 { SEEN.get() }

/// How much there is of what lies on a dock that is `seen` as much: it goes in the first half of its way out.
pub fn on(seen: f32) -> f32 { (2.0 * seen - 1.0).clamp(0.0, 1.0) }

/// A dock on its way out, `gone` of it: how much is seen.
pub fn going(gone: f32) -> f32 {
    let k = (1.0 - gone).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// Whether the colour stands over `y`, now. Hardly there, it is the ground that is read.
pub fn covers(y: f32) -> bool { y >= EDGE.get() && SEEN.get() >= 0.5 }

/// Draws `f` as lying on what is under `y` now: the colour or the ground.
pub fn over<R>(y: f32, f: impl FnOnce() -> R) -> R { on_block_if(covers(y), f) }

/// What draws over the whole window, whatever part of it the page's body has.
pub fn painter(ui: &egui::Ui) -> Painter {
    let mut p = ui.painter().clone();
    p.set_clip_rect(ui.ctx().viewport_rect());
    p
}

/// Draws what the colour's edge may cross: over it in the ground's colours, under it in those that read on it, which give
/// their place to the ground's as it goes out.
pub fn split(painter: &Painter, mut draw: impl FnMut(&Painter)) {
    let (clip, edge) = (painter.clip_rect(), EDGE.get());
    if edge > clip.top() { on_block_if(false, || draw(&painter.with_clip_rect(Rect::from_min_max(clip.min, pos2(clip.right(), edge.min(clip.bottom())))))) }
    if edge >= clip.bottom() { return }
    let under = Rect::from_min_max(pos2(clip.left(), edge.max(clip.top())), clip.max);
    for (colour, seen) in [(true, SEEN.get()), (false, 1.0 - SEEN.get())] {
        if seen <= 0.0 { continue }
        let mut p = painter.with_clip_rect(under);
        p.multiply_opacity(seen);
        on_block_if(colour, || draw(&p))
    }
}

/// How tall a phone's main button is, and what lies beside it.
pub const LINE: f32 = 44.0;

const START: &str = "block-start";

/// Where a phone's page draws its main button among the controls, when it has one.
pub fn set_start_room(ui: &egui::Ui, room: Option<Rect>) { ui.data_mut(|d| { d.insert_temp(egui::Id::unique(START), room); }) }

/// Draws `f`, a page's main button, in the room kept for it among the controls; false where there is none.
pub fn start(ui: &mut egui::Ui, f: impl FnOnce(&mut egui::Ui)) -> bool {
    let Some(rect) = ui.data(|d| d.get_temp::<Option<Rect>>(egui::Id::unique(START))).flatten() else { return false };
    over(rect.center().y, || ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect.expand(6.0));
        f(ui)
    }));
    true
}
