//! The board a time is told on, a solve's as a training's try's: the page's panel, the time on it with its averages, the line
//! that judges it, and the last times there were, each a tab of the panel. The one it tells is one with it (`block::Tab`);
//! the others are pebbles, as far from it as from each other, and buttons: pressed, the panel tells theirs.
use crate::block::{self, Side, Tab};
use crate::ctx::Ctx;
use crate::icon;
use crate::kit;
use crate::press::{Bit, Look, W, label_at, press};
use crate::spring::Spring;
use crate::theme::*;
use egui::{Align2, Rect, Sense, Ui, Vec2, pos2, vec2};
use qbix_core::t;
use qbix_core::time::Penalty;
use std::cell::{Cell, RefCell};

/// How high the averages are, the line under them; what is left between the two, and over them.
pub const FIGURES: f32 = 54.0;
pub const VERDICT: f32 = 44.0;
pub const APART: f32 = 30.0;
/// How much larger the time is while it runs.
const GROWN: f32 = 1.14;

/// A phone on its side: wide, and little height to share.
pub fn low(ctx: &Ctx) -> bool { !ctx.phone && ctx.height < 560.0 }

/// Whether the window stands up: a phone, or a tablet with no room beside the time.
pub fn upright(ctx: &Ctx) -> bool { !low(ctx) && (ctx.phone || ctx.width < 1000.0 && ctx.width <= ctx.height) }

/// How much larger than in a usual window its words are in a tall one.
pub fn grown(ctx: &Ctx) -> f32 { if upright(ctx) { 1.0 } else { (ctx.height / 900.0).clamp(1.0, 1.6) } }

/// How much of the page's width is beside the panel, in a window that lies down: the time fills the panel's, and what is
/// beside it has the other half.
pub fn side(ctx: &Ctx) -> f32 {
    let room = ctx.width - 2.0 * kit::margin();
    if low(ctx) { (room * 0.38).max(290.0) } else { (room - block::gap()) * 0.5 }
}

/// How it is laid out at rest: its digits, how high the panel's edge is over the page's floor, whether the time is in the
/// middle of the panel, over its averages, or at its foot, in a window that stands up; the tabs.
pub struct Rest {
    pub big: f32,
    pub high: f32,
    pub lies: bool,
    pub low: bool,
    pub tabs: Row,
    /// How wide what lies on the panel is; how high its averages are.
    pub wide: f32,
    pub figures: f32,
}

/// The puzzles whose scrambles are the longest: they have more of the height.
pub fn is_long(puzzle: &str) -> bool { matches!(puzzle, "666" | "777" | "minx") }

/// How much of the height a puzzle's scramble takes over the panel, in a window that lies down: about how long it is on one
/// line, in points, tells how many it has. It is written a little smaller before it takes another.
pub fn over(ctx: &Ctx, puzzle: &str) -> f32 {
    if is_long(puzzle) { return ctx.height * if puzzle == "777" { 0.3 } else { 0.26 } }
    let grown = grown(ctx);
    let line = if ctx.height < 480.0 { 34.0 } else { 46.0 } * grown;
    let length = match puzzle { "444" => 2300.0, "555" => 3000.0, "sq1" => 1300.0, "clock" => 1200.0, _ => 1040.0 };
    (length * 0.8 * grown / (ctx.width - 2.0 * kit::margin())).ceil().clamp(1.0, 3.0) * line + 6.0 + block::pad(ctx.height < 480.0).y
}

/// How large a scramble of `moves` is written at the most.
pub fn moves_size(ctx: &Ctx, moves: &str) -> f32 {
    let long = moves.len() > 180;
    let size = if ctx.phone { if long { 17.0 } else { 27.0 } } else if long { 26.0 } else if upright(ctx) { 38.0 } else { 32.0 };
    size * grown(ctx)
}

/// What the shell has over a page and under its panel (`tabs`: the section's pages have a line of their own on a tablet
/// that stands up).
pub fn shell(ctx: &Ctx, tabs: bool) -> (f32, f32) {
    if ctx.phone { return (40.0, 134.0) }
    if ctx.height < 480.0 { return (56.0, 60.0) }
    (80.0 + if tabs && ctx.width < 900.0 && ctx.height > ctx.width { 54.0 } else { 0.0 }, 76.0)
}

impl Rest {
    /// In a window that stands up: the time at the foot, as wide as the page, over the line of its verdict; the thumb has the
    /// panel over it, but where what is over it is `long`. Its tabs are the last times, or a `round`'s so many attempts.
    pub fn standing(ctx: &Ctx, long: bool, round: Option<usize>) -> Self {
        let (pad, room) = (block::pad(ctx.height < 480.0), ctx.width - 2.0 * kit::margin());
        let big = (room / 2.08).min(ctx.height * 0.21);
        let least = big * 0.74 + VERDICT + 18.0 + pad.y + 8.0;
        let (of, w) = share(room + 2.0 * pad.x, if ctx.phone { 84.0 } else { 104.0 }, 5, round);
        let high = if long { least } else { (ctx.height * if ctx.phone { 0.36 } else { 0.42 }).max(least) };
        Self { big, high, lies: false, low: low(ctx), tabs: Row { beside: false, of, size: vec2(w, if ctx.phone { 50.0 } else { 56.0 }), round: round.is_some() }, wide: room, figures: 50.0 }
    }

    /// In one that lies down, the panel `high` and what is on it `wide`. Over the averages, the time has about two thirds of
    /// what they leave; beside them, more of it.
    pub fn lying(ctx: &Ctx, high: f32, wide: f32, tabs: Row) -> Self {
        let (low, figures) = (low(ctx), FIGURES * grown(ctx));
        let free = high - VERDICT - if low { 14.0 } else { figures + APART };
        let big = if low { (free * 0.86).min(wide * 0.26) } else { (free * 0.68).min(ctx.height * 0.36).min(wide / 2.24) };
        Self { big: big.max(60.0), high, lies: true, low, tabs, wide, figures }
    }

    /// Where the averages are over the line of the verdict, on a panel whose edge is at `edge`, and how many to a line: beside
    /// the time, two by two, in a low window.
    pub fn averages(&self, verdict: Rect, edge: f32) -> (Rect, usize) {
        if self.low {
            let from = verdict.left() + self.big * 2.35;
            return (Rect::from_min_max(pos2(from, edge + 4.0), pos2(verdict.right().min(from + 420.0), verdict.top() - 12.0)), 2);
        }
        (Rect::from_min_size(pos2(verdict.left(), verdict.top() - APART - self.figures), vec2(self.wide, self.figures)), 4)
    }

    /// Writes the time, and answers where: at rest on the panel, at its left; as it is held, on its way (`f`) to the middle
    /// of where the panel was, larger, where it is when it starts to run. `even`: how much its digits are all as wide.
    #[allow(clippy::too_many_arguments)]
    pub fn time(&self, ui: &Ui, room: Rect, edge: f32, verdict: Rect, digits: &str, (f, even, pop): (f32, f32, f32), running: bool, colour: impl Fn() -> Color) -> Rect {
        let window = ui.ctx().viewport_rect();
        let w = kit::digits_width_even(ui, digits, 100.0, even);
        // At rest it leaves the averages beside it, and what is beside the panel, their room.
        let rests = if self.low { self.big * 2.2 } else { self.wide };
        let most = rests + (room.width() - rests) * f;
        let size = (self.big * (1.0 + (GROWN - 1.0) * f)).min(100.0 * most / w.max(1.0));
        // As tall as the digits: the line's room above and below them is not the time's.
        let s = vec2(w * size / 100.0, size * 0.74);
        // Over the line of its verdict where the window stands up, and there it stays: only its width changes as it runs. Else
        // in the middle of what the averages and the verdict leave it.
        let foot = verdict.top() - 18.0 - s.y;
        let under = verdict.top() - if self.low { 14.0 } else { self.figures + APART };
        let rest = pos2(room.left(), if self.lies { (edge + under - s.y) / 2.0 } else { foot });
        let run = pos2(window.center().x - s.x / 2.0, if self.lies { (edge + room.bottom() - s.y) / 2.0 } else { foot });
        let rect = Rect::from_min_size(rest + (run - rest) * f, s);
        // On the move, the time is the largest it gets, made smaller: only one that stands has pictures of its size. Not where
        // the pixels are too small to tell: these digits are most of what the picture of all letters holds, once is enough.
        let (most, fine) = (self.big * GROWN, kit::fine(ui.ctx()));
        let from = if f > 0.0 || fine { most } else { size };
        if f == 0.0 && !running { kit::digits_ready(ui, [most, if fine { most } else { self.big }]) }
        kit::digits_from(ui, pos2(rect.left(), rect.center().y), digits, from, size * pop / from, even, colour);
        rect
    }

    /// Writes what is said of the time, `at` where that is, in `most` of width: on the line of its verdict, before it where the
    /// window stands up, after it else, or `next` to its buttons, so far from its start; while it runs (`f`) under it, in the
    /// middle.
    #[allow(clippy::too_many_arguments)]
    pub fn say(&self, ui: &Ui, room: Rect, verdict: Rect, at: Rect, said: String, f: f32, most: f32, next: Option<f32>, colour: impl Fn() -> Color) {
        let (size, weight) = (if kit::phone() { 17.0 } else { 16.0 }, if self.lies { 500 } else { 600 });
        let size = size * (most.max(40.0) / crate::press::width(ui, &said, size, weight).max(1.0)).min(1.0);
        let words = crate::press::galley(ui, said, size, weight, Color::WHITE, room.width());
        let rest = pos2(if !self.lies { verdict.left() } else if let Some(x) = next { verdict.left() + x } else { verdict.right() - words.size().x }, verdict.center().y - words.size().y / 2.0);
        let run = pos2(room.center().x - words.size().x / 2.0, if self.lies { at.bottom() + 20.0 } else { rest.y });
        let place = rest + (run - rest) * f;
        block::split(&block::painter(ui), |p| { p.galley_with_override_text_color(place, words.clone(), colour().into()); });
    }
}

/// The averages in `rect`, `per` to a line, all as large as the longest lets them be. Another figure takes the place of one
/// once that has gone, at once under a panel that is not there (`jump`).
pub fn figures(ui: &Ui, rect: Rect, numbers: &[(String, String)], per: usize, jump: bool) {
    let per = if numbers.len() == 3 { 3 } else { per };
    let rows = numbers.len().div_ceil(per);
    let each = vec2(rect.width() / per as f32, rect.height() / rows as f32);
    let size = (rect.height() / rows as f32 * if rows > 1 { 0.46 } else { 0.6 }).min(54.0);
    let long = numbers.iter().map(|(_, v)| crate::press::width(ui, v, size, 600)).fold(1.0, f32::max);
    let size = size * ((each.x - 20.0) / long).min(1.0);
    for (i, (label, v)) in numbers.iter().enumerate() {
        let (v, seen) = kit::relay(ui.ctx(), egui::Id::unique(("average", label)), v.clone(), v.clone(), jump);
        kit::figure_of(ui, Rect::from_min_size(rect.min + vec2(each.x * (i % per) as f32, each.y * (i / per) as f32), each), label, &v, size, seen);
    }
}

/// What the line under a time was asked.
pub enum Asked {
    Penalty(Penalty),
    Delete,
    Next,
    /// What the page has there of its own, by its place.
    Own(usize),
}

/// A round button of that line: its icon, what it says it does.
pub type Tool<'a> = (char, &'a str);

/// The line under a time, where the window stands up: at its end, +2 and DNF, each put on the time and taken off it,
/// deleting it, the page's `own`, then the `next` one. Without a time to judge, the last two alone.
pub fn judge(ui: &mut Ui, line: Rect, judged: Option<Penalty>, own: &[Tool], next: Tool, jump: bool) -> Option<Asked> {
    let key = egui::Id::unique("judge-lit");
    if crate::turn::arrives() || jump { ui.data_mut(|d| { d.remove::<Spring>(key); }) }
    let there = judged.is_some() as u8 as f32;
    let lit = kit::glide(ui.ctx(), key, there, Some(there), Spring::quick).clamp(0.0, 1.0);
    let mut right = line.right();
    let mut cell = |w: f32| {
        let r = Rect::from_min_max(pos2(right - w, line.top()), pos2(right, line.bottom()));
        right -= w + 8.0;
        r
    };
    let mut asked = None;
    let tool = |ui: &mut Ui, r: Rect, glyph: char, tip: &str, a: f32| kit::hint(press(Look::Soft, vec![Bit::Icon(glyph, 19.0, ink2())]).padding(0.0, 0.0).opacity(a).id(("judge", glyph)).show_at(ui, r), t(tip)).clicked();
    if tool(ui, cell(44.0), next.0, next.1, 1.0) { asked = Some(Asked::Next) }
    for (i, (glyph, tip)) in own.iter().enumerate().rev() { if tool(ui, cell(44.0), *glyph, tip, 1.0) { asked = Some(Asked::Own(i)) } }
    let Some(penalty) = judged else { return asked };
    if tool(ui, cell(44.0), icon::TRASH, "Delete", lit) { asked = Some(Asked::Delete) }
    for (label, p, w) in [("DNF", Penalty::Dnf, 60.0), ("+2", Penalty::Plus2, 52.0)] {
        let on = penalty == p;
        let bits = vec![Bit::Text(label.into(), 15.0, 600, if on { on_acc() } else { ink2() })];
        if press(if on { Look::Primary } else { Look::Soft }, bits).padding(0.0, 0.0).opacity(lit).id(("judge", label)).show_at(ui, cell(w)).clicked() { asked = Some(Asked::Penalty(if on { Penalty::None } else { p })) }
    }
    asked
}

/// The line under a time in a window that lies down: what the time is worth, the `next` one, deleting it, then the page's
/// `own`, the last one first. Without a time to judge, the three words wait, faint, as deleting does; `bare`, there are none.
pub fn verdict(ui: &mut Ui, bare: bool, judged: Option<Penalty>, own: &[Tool], next: Tool, jump: bool) -> Option<Asked> {
    let h = VERDICT;
    let on = judged.map(|p| match p { Penalty::None => 0.0, Penalty::Plus2 => 1.0, Penalty::Dnf => 2.0 });
    let keys = ["verdict-lit", "verdict-at"].map(egui::Id::unique);
    // What changed while a time ran is as it is when the colour comes back.
    if crate::turn::arrives() || jump { ui.data_mut(|d| for k in keys { d.remove::<Spring>(k); }) }
    let lit = judged.is_some() as u8 as f32;
    let lit = kit::glide(ui.ctx(), keys[0], lit, Some(lit), Spring::quick).clamp(0.0, 1.0);
    let at = kit::glide(ui.ctx(), keys[1], on.unwrap_or(0.0), on, Spring::smooth);
    let faint = 0.45 + 0.55 * lit;
    let mut asked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let width = if bare { 0.0 } else { (ui.available_width() - (2 + own.len()) as f32 * (h + 8.0)).min(248.0) };
        if !bare {
            let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
            crate::shape::pebble(ui.painter(), rect, track());
            let each = (rect.width() - 8.0) / 3.0;
            let cell = |i: f32| Rect::from_min_size(rect.min + vec2(4.0 + each * i, 4.0), vec2(each, h - 8.0));
            crate::shape::pebble(ui.painter(), cell(at), fade(acc(), lit));
            for (i, (label, p)) in [("OK", Penalty::None), ("+2", Penalty::Plus2), ("DNF", Penalty::Dnf)].into_iter().enumerate() {
                let under = (1.0 - (at - i as f32).abs()).clamp(0.0, 1.0) * lit;
                let bits = vec![Bit::Text(label.into(), 15.0, 600, fade(mix(ink3(), on_acc(), under), faint))];
                if press(Look::Tab { on: false }, bits).padding(0.0, 0.0).id(("verdict", i)).show_at(ui, cell(i as f32)).clicked() && judged.is_some() { asked = Some(Asked::Penalty(p)) }
            }
        }
        let tools = [(next.0, next.1, 1.0, Some(Asked::Next)), (icon::TRASH, "Delete", faint, judged.map(|_| Asked::Delete))].into_iter().filter(|x| !bare || x.0 != icon::TRASH).chain(own.iter().enumerate().rev().map(|(i, o)| (o.0, o.1, 1.0, Some(Asked::Own(i)))));
        for (glyph, tip, faint, m) in tools {
            let r = press(Look::Soft, vec![Bit::Icon(glyph, 19.0, fade(ink2(), faint))]).width(W::Fixed(h)).height(h).padding(0.0, 0.0).opacity(faint).show(ui);
            if kit::hint(r, t(tip)).clicked() && m.is_some() { asked = m }
        }
    });
    asked
}

/// The most there are.
const MOST: usize = 16;

/// How many tabs of `about` that length there are in `long`, `least` of them at least, and how long each then is: they share
/// all of it. A round's attempts are as many as they are (`exactly`).
pub fn share(long: f32, about: f32, least: usize, exactly: Option<usize>) -> (usize, f32) {
    let gap = block::gap();
    let of = exactly.unwrap_or_else(|| (((long + gap) / (about + gap)).round() as usize).clamp(least, MOST));
    (of, (long + gap) / of as f32 - gap)
}

/// Where the tabs are: beside the panel or over it, how many there are places for, how large each is; whether they are a
/// round's attempts, in the order they are made, rather than the last times.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub beside: bool,
    pub of: usize,
    pub size: Vec2,
    pub round: bool,
}

impl Row {
    /// The place of the time `i`: attempts are read from the left, where the last times go back from the right.
    fn place(&self, i: usize) -> f32 { (if self.round && !self.beside { (self.of - 1).saturating_sub(i) } else { i }) as f32 }

    /// How much of the page's width they take from the panel.
    pub fn aside(&self) -> f32 { if self.beside { self.size.x + block::gap() } else { 0.0 } }

    /// How far from the page's floor what is on the ground stops: over the tabs, where they are over the panel.
    pub fn over(&self) -> f32 { if self.beside { 0.0 } else { self.size.y + block::gap() } }
}

/// One of the last times: what it is known by, what is written of it, how far it is from the one before it, and the average
/// it made.
pub struct Time {
    id: i64,
    label: String,
    change: String,
    average: String,
}

impl Time {
    pub fn new(id: i64, label: String, now: Option<f64>, before: Option<f64>, average: String) -> Self {
        Self { id, label, average, change: now.zip(before).map_or_else(String::new, |(now, was)| qbix_core::time::change(now, was).0.trim_end_matches(" s").to_string()) }
    }
}

/// Its tab: how far it is from the first place (one coming in or going out is past an end), how much it is pointed at,
/// whether its time is not among the last any more.
struct Step {
    time: Time,
    at: Spring,
    near: Spring,
    gone: bool,
}

/// They as they stand, each on its way to its place, and the place of the one told.
pub struct Tabs {
    row: RefCell<Vec<Step>>,
    slot: Cell<Spring>,
    of: Cell<u64>,
}

impl Default for Tabs {
    fn default() -> Self { Self { row: Default::default(), slot: Cell::new(Spring::smooth(0.0)), of: Cell::new(0) } }
}

impl Tabs {
    /// Follows the times shown, the newest first (a round's in their order), `told` which of them the panel tells: one that
    /// comes or goes moves the others to their places, and the colour goes to the one told, at once under a panel that is not
    /// there (`jump`). Those of something else (`of`) are in their places at once.
    pub fn follow(&self, ui: &Ui, l: &Row, of: impl std::hash::Hash, shown: Vec<Time>, told: usize, jump: bool) {
        let row = &mut *self.row.borrow_mut();
        let of = egui::util::hash((of, ui.ctx().viewport_rect().size().round().to_string()));
        // Another page, or a window of another shape: they are there at once.
        let fresh = crate::turn::arrives() || self.of.replace(of) != of;
        if fresh { row.clear() }
        let dt = ui.input(|i| i.stable_dt).min(1.0 / 20.0);
        // Those that were not there come from past the end they are nearer to, where all that were are on its other side; else
        // they come in where they are. Those that left go out where they were.
        let first = shown.iter().position(|t| row.iter().any(|w| w.time.id == t.id && !w.gone)).unwrap_or(shown.len());
        for w in row.iter_mut() { w.gone = !shown.iter().any(|t| t.id == w.time.id) }
        let none = row.is_empty();
        for (i, t) in shown.into_iter().enumerate() {
            let place = l.place(i);
            match row.iter_mut().find(|w| w.time.id == t.id) {
                Some(w) => {
                    w.time = t;
                    w.at.to(place);
                }
                None => {
                    let mut at = Spring::smooth(if fresh || none || l.round { place } else if i < first { place - first as f32 } else { place + 1.0 });
                    at.to(place);
                    row.push(Step { time: t, at, near: Spring::quick(0.0), gone: false });
                }
            }
        }
        let (mut slot, told) = (self.slot.get(), l.place(told));
        if fresh || jump { slot.set(told) } else { slot.to(told) }
        let moving = row.iter_mut().fold(slot.step(dt), |moving, w| w.at.step(dt) | w.near.step(dt) | moving);
        self.slot.set(slot);
        if moving { ui.ctx().request_repaint() }
        row.retain(|w| !w.gone);
    }

    /// The panel's own tab, on the one told, `out` of the way.
    pub fn tab(&self, l: &Row, out: f32) -> Tab {
        let (gap, slot) = (block::gap(), self.slot.get().value.clamp(0.0, l.of as f32 - 1.0));
        if l.beside {
            Tab { side: Side::Right, from: slot * (l.size.y + gap), size: l.size.y, out: (l.size.x + gap) * out, round: l.size.y / 2.0 }
        } else {
            Tab { side: Side::Top, from: (l.of as f32 - 1.0 - slot) * (l.size.x + gap), size: l.size.x, out: (l.size.y + gap) * out, round: l.size.y / 2.0 }
        }
    }

    /// Draws them, as much of them as `k`: beside a panel whose edge rests at `edge`, or over it, up to `right`. `mean`: the
    /// name of the average each made; `told`: how much the one the panel tells is one with it. A round's are as bright as each
    /// other, with their numbers. Answers the one pressed.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, ui: &mut Ui, right: f32, edge: f32, l: &Row, mean: &str, k: f32, told: f32) -> Option<i64> {
        let (gap, pad) = (block::gap(), block::pad(false).x);
        let place = |at: f32| Rect::from_min_size(if l.beside { pos2(right - l.size.x, edge + (l.size.y + gap) * at) } else { pos2(right - l.size.x - (l.size.x + gap) * at, edge - gap - l.size.y) }, l.size);
        let (tab, slot, last) = (block::tab(), self.slot.get().value, l.of as f32 - 1.0);
        // They go past the page's room, as the panel does.
        ui.set_clip_rect(ui.ctx().viewport_rect());
        let all = ui.painter().clone();
        // The colour's own tab goes over the others, as far from what is left of them as they are from each other.
        let clear = tab.expand(gap - 0.5);
        let round = l.size.y / 2.0;
        let pebble = |r: Rect, c: Color| crate::shape::beside(&all, r, round, if l.beside { Side::Right } else { Side::Top }, clear, c);
        // Brighter as they are newer.
        let shade = |at: f32| if l.round { 0.3 } else { 0.36 - 0.24 * (at / last.max(1.0)).clamp(0.0, 1.0) };
        let row = &mut *self.row.borrow_mut();
        let size = if l.beside { (l.size.y * 0.33).clamp(17.0, 34.0) } else if crate::kit::phone() { 16.0 } else { 18.0 };
        let side = if l.beside { round * 0.8 } else { 8.0 };
        // All as large as the longest lets them be.
        let long = row.iter().map(|w| crate::press::width(ui, &w.time.label, size, 600)).fold(1.0, f32::max);
        let size = size * ((l.size.x - 2.0 * side - if l.beside { 90.0 } else { 0.0 }) / long).min(1.0);
        let wide = l.beside && l.size.x > 420.0;
        let named = row.iter().map(|w| crate::press::width(ui, &w.time.average, size * 0.74, 600)).fold(0.0, f32::max);
        // Those there are not yet keep their places; a round's have their numbers.
        for i in (0..l.of).filter(|i| !row.iter().any(|w| (w.at.target - *i as f32).abs() < 0.5)) {
            let (at, r) = (i as f32, place(i as f32));
            pebble(r, fade(shade_of(0.06), k));
            if !l.round { continue }
            let ink = fade(mix(mix(ground(), on_shade(0.06), 0.4), on_block_if(true, ink3), (1.0 - (slot - at).abs()).clamp(0.0, 1.0) * told), k);
            if l.beside { label_at(&all, pos2(r.left() + side, r.center().y), Align2::LEFT_CENTER, (i + 1).to_string(), size, 600, ink) } else { label_at(&all, r.center(), Align2::CENTER_CENTER, (l.of - i).to_string(), size, 600, ink) };
        }
        let mut pressed = None;
        for w in row.iter_mut() {
            let (at, tone) = (w.at.value, shade(w.at.value));
            // One that comes in from past an end is seen as it nears its place.
            let there = (at + 1.0).clamp(0.0, 1.0) * (last + 1.0 - at).clamp(0.0, 1.0) * k;
            let r = place(at);
            let button = ui.interact(r.expand2(if l.beside { vec2(0.0, gap / 2.0) } else { vec2(gap / 2.0, 6.0) }), egui::Id::unique(("last", w.time.id)), Sense::click());
            let told = (1.0 - (slot - at).abs()).clamp(0.0, 1.0) * told;
            w.near.to((button.hovered() || button.has_focus()) as u8 as f32);
            let near = w.near.value.clamp(0.0, 1.0) * (1.0 - told);
            pebble(r, fade(shade_of(tone + 0.1 * near), there));
            let on = |c: fn() -> Color| mix(on_shade(tone), on_block_if(true, c), told);
            if l.beside {
                label_at(&all, pos2(r.left() + side, r.center().y), Align2::LEFT_CENTER, w.time.label.clone(), size, 600, fade(on(ink), there));
                let (small, soft) = (size * 0.74, |k: f32| fade(mix(mix(shade_of(tone), on_shade(tone), k), on_block_if(true, ink2), told), there));
                let end = pos2(r.right() - pad, r.center().y);
                if l.round {
                    label_at(&all, end, Align2::RIGHT_CENTER, format!("{:.0}", w.at.target + 1.0), small, 500, soft(0.55));
                } else if !wide {
                    label_at(&all, end, Align2::RIGHT_CENTER, w.time.change.clone(), small, 500, soft(0.72));
                } else {
                    // In columns: how far it is from the one before in the middle, the average it made at the end.
                    label_at(&all, pos2(r.left() + r.width() * 0.5, r.center().y), Align2::CENTER_CENTER, w.time.change.clone(), small, 500, soft(0.72));
                    label_at(&all, end, Align2::RIGHT_CENTER, w.time.average.clone(), small, 600, soft(0.9));
                    if !w.time.average.is_empty() { label_at(&all, pos2(end.x - named - small * 0.6, end.y), Align2::RIGHT_CENTER, mean, small * 0.84, 500, soft(0.55)); }
                }
            } else {
                label_at(&all, r.center(), Align2::CENTER_CENTER, w.time.label.clone(), size, 600, fade(on(ink), there));
            }
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &w.time.label));
            if button.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && k > 0.5 { pressed = Some(w.time.id) }
        }
        pressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_share_all_of_a_side() {
        let gap = block::gap();
        for long in [140.0, 233.0, 498.0, 1248.0] {
            let (of, one) = share(long, 70.0, 2, None);
            assert!(of >= 2 && (one * of as f32 + gap * (of - 1) as f32 - long).abs() < 0.01, "{of} of {one} in {long}");
        }
        assert_eq!(share(9000.0, 70.0, 2, None).0, MOST);
        assert_eq!(share(500.0, 70.0, 2, Some(3)).0, 3);
    }

    #[test]
    fn the_panel_s_tab_is_on_the_one_told() {
        let (tabs, gap) = (Tabs::default(), block::gap());
        let beside = Row { beside: true, of: 3, size: vec2(290.0, 60.0), round: false };
        assert_eq!((beside.aside(), beside.over()), (290.0 + gap, 0.0));
        assert_eq!(tabs.tab(&beside, 1.0), Tab { side: Side::Right, from: 0.0, size: 60.0, out: 290.0 + gap, round: 30.0 });
        // Over the panel, the newest is at its right end.
        let over = Row { beside: false, of: 5, size: vec2(70.0, 50.0), round: false };
        assert_eq!((over.aside(), tabs.tab(&over, 0.5)), (0.0, Tab { side: Side::Top, from: 4.0 * (70.0 + gap), size: 70.0, out: (50.0 + gap) / 2.0, round: 25.0 }));
        // A round's attempts are read from the left there, from the top beside it.
        assert_eq!((over.place(0), Row { round: true, ..over }.place(0), Row { round: true, ..beside }.place(0)), (0.0, 4.0, 0.0));
    }
}
