//! The year told, a page at a time over the whole window: what one's solves of it come to, each page a figure on the
//! page's colour and what it is made of standing over it; the last one is a card with all of it, to keep or to share. Each
//! has a mix of colours of its own, which grows from where one pressed and falls to its place; what stands there bounces up,
//! a ball goes over it (`lively.rs`), and none of it ever stops altogether. A press, Space or the arrows go from one page to
//! the next, and it goes on by itself after a while; the profile opens it (`Page::invite`).
mod lively;

use crate::block::{self, Block};
use crate::ctx::{Ahead, Ctx, spawn};
use crate::diagram::{Player, Turned};
use crate::icon;
use crate::kit;
use crate::page::View;
use crate::press::{Bit, Look, W, label_at, press, width};
use crate::shape::Row;
use crate::task::Task;
use crate::task::keyboard::{Event, Key, key::Named};
use crate::theme::*;
use crate::wca::grouped;
use egui::{Align, Align2, Pos2, Rect, Ui, Vec2, pos2, vec2};
use qbix_core::catalog::catalog;
use qbix_core::i18n::plural;
use qbix_core::time::{change, fmt_time};
use qbix_core::wrapped::{Event as Timed, Year, year_told};
use lively::{ball, bounce, breath, falls, glide, pop, rising, shaken, twinkle};
use qbix_core::{date, t, tf};
use std::cell::{Cell, RefCell};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum Msg {
    Open,
    Close,
    /// The next page, or the one before.
    Go(bool),
    /// The card kept as a picture, then whether it was; none when the person changed their mind.
    Keep,
    Kept(Option<bool>),
}

/// What there may be to tell, a page each, in their order.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Told {
    Opening,
    Solves,
    Days,
    Hours,
    Best,
    Progress,
    Cases,
    Puzzles,
    Card,
}

/// How long a page is there before the next one comes by itself, in seconds; how long the colour of the next one takes to
/// cover it.
const STAYS: f32 = 9.0;
const WIPES: f32 = 0.5;
/// From when on the card stands still.
const STANDS: f32 = 1.6;

/// The mix a page wears: the one in use for the first and the last, one of its own for each of the others.
fn worn(page: Told) -> Option<&'static str> {
    match page {
        Told::Opening | Told::Card => None,
        Told::Solves => Some("petrol"),
        Told::Days => Some("fir"),
        Told::Hours => Some("midnight"),
        Told::Best => Some("royal"),
        Told::Progress => Some("electric"),
        Told::Cases => Some("grape"),
        Told::Puzzles => Some("cocoa"),
    }
}

/// The page asked for, while its colour covers the one that leaves: for how long it has, from where.
struct Coming {
    to: usize,
    page: Told,
    cube: Option<Player>,
    for_: f32,
    from: Pos2,
}

pub struct Page {
    open: bool,
    at: usize,
    /// The page shown, for how long it has been there, in seconds, and how much of it one was not holding it.
    shown: Option<Told>,
    age: f32,
    waited: f32,
    coming: Option<Coming>,
    /// Where the window was pressed last, and whether it is held; the window.
    pressed: Cell<Option<Pos2>>,
    held: Cell<bool>,
    window: Cell<Rect>,
    /// The cube that turns on the page.
    cube: RefCell<Option<Player>>,
    /// For how long that cube has been done with its moves.
    rested: f32,
    /// The mix the app wears by itself.
    own: String,
    /// Nothing flies over the card: its picture is being taken.
    quiet: bool,
    /// The captures' (QBIX_YEAR, QBIX_YEAR_AT): the page stands still at that moment.
    still: Option<f32>,
    year: Ahead<i64, Option<Year>>,
    /// Where the card was last drawn, and whether its picture is being made.
    card: Cell<Option<Rect>>,
    keeping: bool,
}

impl Default for Page {
    fn default() -> Self { Self { open: false, at: 0, shown: None, age: 0.0, waited: 0.0, coming: None, pressed: Cell::new(None), held: Cell::new(false), window: Cell::new(Rect::ZERO), cube: RefCell::default(), rested: 0.0, own: String::new(), quiet: false, still: None, year: Ahead::default(), card: Cell::new(None), keeping: false } }
}

/// The page being drawn: its room within the window's margins, where the colour's edge is.
struct Stage {
    window: Rect,
    room: Rect,
    /// Where the colour's edge is now, and how high it stands over the window's foot once it has fallen to its place.
    edge: f32,
    high: f32,
    phone: bool,
    low: bool,
    age: f32,
}

impl Stage {
    /// Where a page's own room begins, under the line of the pages.
    fn top(&self) -> f32 { self.room.top() + if self.low { 48.0 } else if self.phone { 60.0 } else { 76.0 } }

    /// How large the ball is.
    fn ball(&self) -> f32 { if self.low { 8.0 } else if self.phone { 10.0 } else { 15.0 * self.large() } }

    /// How much larger what is written is in a large window.
    fn large(&self) -> f32 { if self.phone { 1.0 } else { (self.window.width() / 1440.0).min(self.window.height() / 900.0).clamp(1.0, 1.7) } }

    /// The ball, `k` times as large as it is, over its stops: it rests under the line of the pages.
    fn hops(&self, ui: &Ui, stops: &[(f32, Pos2)], k: f32) { ball(ui, self.age, stops, self.ball() * k, self.window.top(), self.top() - 24.0) }
}

/// A line of text wherever it stands, on the colour or over it: as large as `size`, or as `room` lets it be.
#[allow(clippy::too_many_arguments)]
fn say(ui: &Ui, at: egui::Pos2, side: Align2, text: &str, size: f32, weight: u16, colour: fn() -> Color, room: f32) -> f32 {
    let size = size * (room / width(ui, text, size, weight).max(1.0)).min(1.0);
    block::split(&block::painter(ui), |p| { label_at(p, at, side, text, size, weight, colour()); });
    size
}

/// The figure a page is about, on the colour, and what it is of: beside it, or under it where the window is narrow. `under`
/// is what stands between the edge and it; `now` is what it says on the way there, and `lands` when it is there: it jumps,
/// and the words that say what it is rise after it.
#[allow(clippy::too_many_arguments)]
fn sum(ui: &Ui, s: &Stage, under: f32, figure: &str, now: Option<String>, lands: f32, of: &str, said: &str) {
    let rest = s.window.bottom() - s.high;
    let room = Rect::from_min_max(pos2(s.room.left(), rest + under), pos2(s.room.right(), s.room.bottom()));
    let since = s.age - lands;
    // Its digits keep about the same place while they run, then close up as it lands.
    let even = if now.is_some() { 0.6 * (1.0 - glide(since, 0.12)) } else { 0.0 };
    let shown = if since < 0.0 { now.unwrap_or_else(|| figure.to_string()) } else { figure.to_string() };
    // It comes with the colour, and is there before it counts.
    let come = bounce(s.age - 0.32);
    let one = kit::digits_width(ui, figure, 100.0, false).max(1.0);
    let (large, small) = if s.low { (24.0, 14.0) } else if s.phone { (24.0, 15.0) } else { (36.0 * s.large(), 19.0 * s.large()) };
    let beside = room.width() - one / 100.0 * room.height() * 0.9;
    let most = room.width() * if s.phone { 1.0 } else { 0.62 };
    let draw = |at: Pos2, size: f32| {
        // Never out of the window, however wide what it says on the way; a little alive once it is there.
        let most = (s.window.right() - 8.0 - at.x) / kit::digits_width_even(ui, &shown, size, even).max(1.0);
        let k = (come * pop(since) * (1.0 + 0.006 * breath(s.age, lands + 0.8, 0.0))).min(most);
        if k > 0.02 { kit::digits_from(ui, at, &shown, size, k, even, ink) }
    };
    if !s.phone && beside > 260.0 {
        let size = (room.height() * 0.92).min(300.0 * s.large()).min(100.0 * most / one);
        let y = room.center().y;
        draw(pos2(room.left(), y), size);
        let x = room.left() + kit::digits_width(ui, figure, size, false) + 36.0;
        let foot = y + size * 0.37;
        rising(ui, pos2(x, foot + small * 0.2), Align2::LEFT_BOTTOM, said, small, 500, ink3, room.right() - x, since - 0.35);
        rising(ui, pos2(x, foot - small * 1.15), Align2::LEFT_BOTTOM, of, large, 600, ink, room.right() - x, since - 0.1);
    } else {
        // The words keep their two lines at the foot, the figure what is left over them.
        let words = large * 1.25 + small * 1.5;
        let size = ((room.height() - words - 24.0) / 0.74).min(168.0 * s.large()).min(100.0 * most / one);
        let top = room.top() + ((room.height() - words - 12.0 - size * 0.74) / 2.0).max(0.0);
        draw(pos2(room.left(), top + size * 0.37), size);
        let y = top + size * 0.74 + 12.0;
        rising(ui, pos2(room.left(), y), Align2::LEFT_TOP, of, large, 600, ink, room.width(), since - 0.1);
        rising(ui, pos2(room.left(), y + large * 1.25), Align2::LEFT_TOP, said, small, 500, ink3, room.width(), since - 0.35);
    }
}

/// How high what is written under the edge, at the foot of the bars, is.
fn names_high(s: &Stage) -> f32 { if s.phone || s.low { 30.0 } else { 44.0 * s.large() } }

/// The bars of a page: where each stands, how high it is at rest.
struct Bars<'a> {
    shares: &'a [f32],
    lit: usize,
    step: f32,
    gap: f32,
    wide: f32,
    write: f32,
    high: f32,
    foot: f32,
    from: f32,
    age: f32,
}

impl<'a> Bars<'a> {
    fn new(s: &Stage, shares: &'a [f32], lit: usize) -> Self {
        let step = s.room.width() / shares.len().max(1) as f32;
        let gap = (step * 0.2).clamp(3.0, 18.0);
        let wide = (step - gap).min(180.0);
        // Narrow and many, only the one told is written over: it has the room.
        let write = if shares.len() > 12 && !s.phone && !s.low { 19.0 * s.large() } else { (wide * 0.26).clamp(13.0, 22.0 * s.large()) };
        // The ball has its room over the tallest.
        Self { shares, lit, step, gap, wide, write, high: s.window.bottom() - s.high - s.top() - write - 14.0 - 2.6 * s.ball(), foot: s.window.bottom() - s.high, from: s.room.left(), age: s.age }
    }

    fn x(&self, i: usize) -> f32 { self.from + self.step * (i as f32 + 0.5) }

    fn tall(&self, i: usize) -> f32 { if i == self.lit { (self.shares[i] * self.high).max(self.wide.min(40.0)) } else { (self.shares[i] * self.high).max(self.gap.max(8.0) + self.wide.min(24.0)) } }

    /// How far down it breathes now, and the ball on it.
    fn sways(&self, i: usize) -> f32 { breath(self.age, 2.2, i as f32) * (2.0 + 0.016 * self.tall(i)) }

    /// Where the ball stands on one: on its top, over what is written there; on the dot of one that has nothing.
    fn on(&self, i: usize, written: bool) -> Pos2 { pos2(self.x(i), self.foot - if self.shares[i] <= 0.0 { self.gap.max(8.0) + 2.0 * (self.wide / 2.0).min(5.0) } else { self.tall(i) - self.sways(i) + if written { self.write + 14.0 } else { 0.0 } }) }

    /// Draws them: each bounces up from the moment `up` says, gives when it is hit (`hit`), then breathes. The one told
    /// (`lit`) is of the colour and stands in it, the others float over it. `over` is what is written over a bar, `names`
    /// what is under it.
    fn draw(&self, ui: &Ui, s: &Stage, up: impl Fn(usize) -> f32, hit: impl Fn(usize) -> f32, over: impl Fn(usize) -> String, names: impl Fn(usize) -> String) {
        let p = block::painter(ui);
        let Self { shares, lit, step, gap, wide, write, .. } = *self;
        // Written over every bar, or over the one told alone where one of them would not hold.
        let texts: Vec<String> = (0..shares.len()).map(over).collect();
        let all = texts.iter().all(|x| width(ui, x, write, 600) < step - 5.0);
        for (i, share) in shares.iter().enumerate() {
            let (x, since) = (self.x(i), s.age - up(i));
            let k = bounce(since);
            let give = shaken(s.age - hit(i)) * (7.0 + 0.05 * self.tall(i)) + self.sways(i);
            let rect = |tall: f32, foot: f32| Rect::from_min_max(pos2(x - wide / 2.0, s.edge - tall), pos2(x + wide / 2.0, s.edge - foot));
            let r = (wide / 2.0).min(56.0);
            let top = if *share <= 0.0 {
                // Nothing there: its place alone.
                let dot = (wide / 2.0).min(5.0) * k.min(1.2);
                p.circle_filled(pos2(x, s.edge - gap.max(8.0) - (wide / 2.0).min(5.0)), dot, track());
                continue;
            } else if i == lit {
                let tall = (self.tall(i) * k - give * k.min(1.0)).max(0.0);
                let mut bar = rect(tall, -1.0);
                // The first or the last goes to the window's side, down over the round corner there.
                let ends = [i == 0, i + 1 == shares.len()];
                if ends[0] { bar.min.x = s.window.left() }
                if ends[1] { bar.max.x = s.window.right() }
                if ends[0] || ends[1] { bar.max.y = s.edge + 60.0 }
                p.rect_filled(bar, crate::shape::corners(r.min(tall), 0.0), shade_of(1.0));
                // Hollow where it meets what it stands in.
                let hollow = gap.min(tall / 2.0).min(14.0);
                for (corner, side, end) in [(bar.left(), -1.0, ends[0]), (bar.right(), 1.0, ends[1])] { if !end { crate::shape::fillet(&p, pos2(corner, s.edge), hollow, vec2(side, -1.0), shade_of(1.0)) } }
                bar.top()
            } else {
                let foot = gap.max(8.0);
                let bar = rect((self.tall(i) * k - give * k.min(1.0)).max(foot * k.min(1.0)), foot * k.min(1.0));
                // Hit, it lights up.
                let lights = (-3.5 * (s.age - hit(i)).max(0.0)).exp() * (s.age > hit(i)) as u8 as f32;
                crate::surface::fill(&p, bar, r, shade_of((0.2 + 0.3 * share + 0.4 * lights).min(0.96)));
                bar.top()
            };
            let text = &texts[i];
            if !text.is_empty() && (i == lit || all) {
                // Within the window, whatever bar it is of.
                let half = width(ui, text, write, 600) / 2.0;
                let x = x.clamp(s.window.left() + half + 8.0, s.window.right() - half - 8.0);
                label_at(&p, pos2(x, top - 6.0), Align2::CENTER_BOTTOM, text, write, 600, fade(if i == lit { ink() } else { ink2() }, ((since - 0.12) / 0.3).clamp(0.0, 1.0)));
            }
        }
        for i in 0..shares.len() {
            let name = names(i);
            if !name.is_empty() { rising(ui, pos2(self.x(i), s.edge + names_high(s) * 0.62), Align2::CENTER_CENTER, &name, if s.phone { 12.0 } else { 14.0 * s.large() }, 600, if i == lit { ink } else { ink3 }, step * 3.0, s.age - up(i) - 0.1) }
        }
    }
}

/// When the days in a row begin to be counted, and when each of them is, of `n`.
const RUN: f32 = 1.7;
fn counts(i: usize, n: usize) -> f32 { RUN + 1.1 * i as f32 / n.max(1) as f32 }

/// The year's days, a month to a line (to a column where the window stands up): as much colour as solves, all of it for the
/// days in a row.
fn calendar(ui: &Ui, s: &Stage, y: &Year) {
    // The colour uncovers it as it falls.
    let (p, rest) = (block::painter(ui), s.window.bottom() - s.high);
    let p = p.with_clip_rect(s.window.with_max_y(s.edge));
    let across = s.window.width() < s.window.height();
    let (label, write) = if across { (22.0, 13.0) } else { (50.0 * s.large(), 13.0 * s.large()) };
    let room = if across { Rect::from_min_max(pos2(s.room.left(), s.top() + label), pos2(s.room.right(), rest - 20.0)) } else { Rect::from_min_max(pos2(s.room.left() + label, s.top()), pos2(s.room.right(), rest - 28.0)) };
    let (cols, lines) = if across { (12.0, 31.0) } else { (31.0, 12.0) };
    let cell = room.size() / vec2(cols, lines);
    let gap = (cell.min_elem() * 0.16).clamp(1.5, 6.0);
    let most = y.fullest().1.max(1) as f32;
    let run = y.streak.1 - y.streak.0 as i64 + 1..=y.streak.1;
    let today = date::today();
    for m in 0..12usize {
        let days = date::days_of(y.year * 12 + m as i64);
        let name = if across { initial(m) } else { date::month_name(m) };
        let at = if across { pos2(room.left() + cell.x * (m as f32 + 0.5), room.top() - label / 2.0) } else { pos2(s.room.left(), room.top() + cell.y * (m as f32 + 0.5)) };
        // One in so many where the lines are too close for all of them.
        if across || m % (write * 1.15 / cell.y).ceil() as usize == 0 { label_at(&p, at, if across { Align2::CENTER_CENTER } else { Align2::LEFT_CENTER }, name, write, 600, ink3()); }
        for (d, day) in days.enumerate() {
            let place = if across { vec2(m as f32, d as f32) } else { vec2(d as f32, m as f32) };
            let n = y.days.get(&day).copied().unwrap_or(0);
            let rect = Rect::from_min_size(room.min + place * cell, cell).shrink(gap / 2.0);
            let r = rect.size().min_elem() * 0.42;
            crate::surface::fill(&p, rect, r, fade(track(), if day > today { 0.35 } else { 0.8 }));
            if n == 0 { continue }
            // They come one after the other, as the year went; those of the run light up in their turn, as it is counted, then
            // something goes along them again and again.
            let place = m as f32 * 31.0 + d as f32;
            let come = bounce(s.age - 0.4 - place / 372.0 * 1.3);
            let in_run = (day - run.start()) as f32;
            let lit = if run.contains(&day) { s.age - counts(in_run as usize, y.streak.0) } else { -1.0 };
            let along = if run.contains(&day) && s.age > RUN + 1.2 { let head = ((s.age - RUN - 1.2) * 14.0) % (y.streak.0 as f32 + 16.0); (-(in_run - head).powi(2) / 5.0).exp() } else { 0.0 };
            let size = come * (1.0 + if lit > 0.0 { (pop(lit) - 1.0) * 2.4 + 0.42 * along } else { 0.09 * twinkle(s.age, place as u32) * glide(s.age - 2.0, 1.0) });
            let quiet = shade_of(0.24 + 0.3 * (n as f32 / most).sqrt());
            let colour = if lit > 0.0 { mix(quiet, shade_of(1.0), (lit * 5.0).min(1.0)) } else { quiet };
            crate::surface::fill(&p, Rect::from_center_size(rect.center(), rect.size() * size), r * size, colour);
        }
    }
}

/// A month's first letter, where its name has no room.
fn initial(month: usize) -> String { date::month_name(month).chars().take(1).flat_map(char::to_uppercase).collect() }

/// The time the cube was in hand.
fn in_hand(ms: u64) -> String {
    let minutes = ms / 60_000;
    if minutes < 60 { format!("{minutes} min") } else { format!("{} h {:02}", minutes / 60, minutes % 60) }
}

fn solves(n: usize) -> String { tf(if n == 1 { "{0} solve" } else { "{0} solves" }, &[&grouped(n as i64)]) }

/// The puzzle of an event as it is said, "3×3".
fn puzzle_name(id: &str) -> String { t(&qbix_core::puzzles::puzzle(id).label) }

impl Page {
    pub fn is_open(&self) -> bool { self.open }
    pub fn leave(&mut self) { self.open = false }

    /// The mix the window wears while the page shown has one of its own.
    pub fn wears(&self) -> Option<&'static str> { self.shown.filter(|_| self.open).and_then(worn) }

    /// The year there is to tell now, once it is worked out; none with too few solves.
    fn year(&self, ctx: &Ctx) -> Option<Arc<Option<Year>>> {
        let year = year_told(date::today());
        self.year.get(ctx, year, move |s| Year::of(s, year)).filter(|y| y.is_some())
    }

    /// Has it worked out before it is asked for.
    pub fn prepare(&self, ctx: &Ctx) {
        let year = year_told(date::today());
        self.year.ask(ctx, year, move |s| Year::of(s, year));
    }

    /// The pages there are, for what the year has.
    fn told(y: &Year) -> Vec<Told> {
        let faster = y.event.as_ref().and_then(Timed::gained).is_some_and(|g| g <= -10.0);
        [
            (Told::Opening, true),
            (Told::Solves, true),
            (Told::Days, y.streak.0 > 1),
            (Told::Hours, true),
            (Told::Best, y.event.is_some()),
            // What went slower is not a year's news.
            (Told::Progress, faster),
            (Told::Cases, y.cases.iter().map(|c| c.1).sum::<usize>() >= 20),
            (Told::Puzzles, y.puzzles.get(1).is_some_and(|p| p.1 >= 10)),
            (Told::Card, true),
        ].into_iter().filter(|x| x.1).map(|x| x.0).collect()
    }

    /// The page asked for is there.
    fn arrive(&mut self) {
        let Some(c) = self.coming.take() else { return };
        (self.at, self.shown, self.age, self.waited, self.rested, self.quiet) = (c.to, Some(c.page), 0.0, 0.0, 0.0, false);
        *self.cube.get_mut() = c.cube;
    }

    pub fn step(&mut self, dt: f32) -> bool {
        if !self.open { return false }
        let dt = dt.min(1.0 / 20.0);
        if self.still.is_some_and(|at| self.age >= at) && self.coming.is_none() { return self.keeping }
        self.age += dt;
        if self.coming.is_none() && !self.held.get() { self.waited += dt }
        if let Some(p) = self.cube.get_mut() {
            // It turns on itself all along, and begins again once it has rested.
            p.turn_view(dt * 0.42, 0.0);
            if self.age > 0.7 && !p.playing {
                self.rested += dt;
                if p.at == 0 || self.rested > 1.1 {
                    p.play();
                    self.rested = 0.0;
                }
            }
            p.step(dt);
        }
        if let Some(c) = &mut self.coming { c.for_ += dt }
        if self.coming.as_ref().is_some_and(|c| c.for_ >= WIPES) { self.arrive() }
        true
    }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        let of = year_told(date::today());
        let year = self.year.get(ctx, of, move |s| Year::of(s, of));
        // Asked for before it is worked out: it opens as soon as it is.
        if year.is_none() && matches!(msg, Msg::Open) { return Task::perform(spawn(|| std::thread::sleep(std::time::Duration::from_millis(30))), |()| Msg::Open) }
        let Some(y) = year.as_deref().and_then(Option::as_ref) else { return Task::none() };
        let told = Self::told(y);
        let last = told.len() - 1;
        match msg {
            // QBIX_YEAR opens it on a page, which stands still at QBIX_YEAR_AT seconds, for the captures.
            Msg::Open => {
                let asked = |name: &str| std::env::var(name).ok().and_then(|p| p.parse::<f32>().ok());
                let at = (asked("QBIX_YEAR").unwrap_or(0.0) as usize).min(last);
                self.still = asked("QBIX_YEAR_AT").or(asked("QBIX_YEAR").map(|_| 7.0));
                self.own = ctx.store.settings.pref("theme.pair").unwrap_or("").to_string();
                self.coming = Some(Coming { to: at, page: told[at], cube: cube_of(told[at], y), for_: 0.0, from: Pos2::ZERO });
                self.arrive();
                self.open = true;
            }
            Msg::Close => self.open = false,
            Msg::Go(on) => {
                // Asked again as the next one comes: it is there at once, and another comes.
                self.arrive();
                let to = if on { (self.at + 1).min(last) } else { self.at.saturating_sub(1) };
                let window = self.window.get();
                let from = self.pressed.take().unwrap_or(pos2(window.left() + window.width() * if on { 0.86 } else { 0.14 }, window.bottom() - window.height() * 0.12));
                if to != self.at {
                    self.coming = Some(Coming { to, page: told[to], cube: cube_of(told[to], y), for_: 0.0, from });
                    self.card.set(None);
                }
            }
            Msg::Keep => {
                if !self.open || self.at != last || self.keeping { return Task::none() }
                // Pressed while the card still comes up, it stands at once; nothing flies over it any more. It is taken as
                // soon as it is drawn so.
                let (true, Some(egui), Some(card)) = (self.quiet, ctx.wake.get(), self.card.get()) else {
                    self.quiet = true;
                    self.age = self.age.max(STANDS);
                    return Task::perform(spawn(|| std::thread::sleep(std::time::Duration::from_millis(80))), |()| Msg::Keep);
                };
                self.keeping = true;
                let (tx, rx) = std::sync::mpsc::channel();
                egui.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| { let _ = tx.send(image); })));
                let (scale, name) = (egui.pixels_per_point(), format!("qbix-{}.png", year_told(date::today())));
                return Task::perform(spawn(move || {
                    let Ok(image) = rx.recv_timeout(std::time::Duration::from_secs(5)) else { return Some(false) };
                    let cut = whole(image.region(&card, Some(scale)));
                    crate::system::keep_picture(&name, &qbix_core::png::encode(cut.width() as u32, cut.as_raw()))
                }), Msg::Kept);
            }
            Msg::Kept(done) => {
                self.keeping = false;
                match done {
                    Some(true) if !crate::system::android() => ctx.toast(t("Picture saved")),
                    Some(false) => ctx.toast(t("The picture could not be saved")),
                    _ => {}
                }
            }
        }
        Task::none()
    }

    /// What a key does while it is open.
    pub fn key(event: &Event) -> Option<Msg> {
        let Event::KeyPressed { key: Key::Named(key), .. } = event else { return None };
        match key {
            Named::Space | Named::Enter | Named::ArrowRight | Named::ArrowDown => Some(Msg::Go(true)),
            Named::ArrowLeft | Named::ArrowUp => Some(Msg::Go(false)),
            Named::Escape => Some(Msg::Close),
            _ => None,
        }
    }

    /// The way in, on the profile: the year, how many solves it has; whether it was pressed.
    pub fn invite(&self, ui: &mut Ui, ctx: &Ctx) -> bool {
        let year = self.year(ctx);
        let Some(y) = year.as_deref().and_then(Option::as_ref) else { return false };
        let phone = ctx.phone;
        let lines = Bit::Lines(vec![(t("Your year"), if phone { 17.0 } else { 20.0 }, 600, on_acc()), (solves(y.solves), 14.0, 500, acc_mute())], 2.0);
        let bits = vec![Bit::Text(y.year.to_string(), if phone { 40.0 } else { 56.0 }, 600, on_acc()), lines, Bit::Fill, Bit::Icon(icon::CHEVRON_RIGHT, 24.0, on_acc())];
        let pressed = press(Look::Primary, bits).width(W::Fill).height(if phone { 76.0 } else { 104.0 }).padding(if phone { 22.0 } else { 34.0 }, 0.0).spacing(if phone { 14.0 } else { 22.0 }).id("year-invite").show(ui).on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        ui.add_space(if phone { 16.0 } else { 28.0 });
        pressed
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> Option<View<'a, Msg>> {
        if !self.open { return None }
        let year = self.year(ctx)?;
        let told = Self::told((*year).as_ref()?);
        let at = self.at.min(told.len() - 1);
        let page = told[at];
        // The colour the page came with falls to its place, from all of the window.
        let high = Self::high(ctx, page).unwrap_or(-12.0);
        let stands = high + (ctx.height - high) * (1.0 - lively::falls(self.age));
        let mut view = View::new(String::new(), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            let Some(y) = (*year).as_ref() else { return };
            let (window, room) = (ui.ctx().viewport_rect(), kit::rest(ui));
            self.window.set(window);
            let s = Stage { window, room, edge: window.bottom() - stands, high, phone: ctx.phone, low: !ctx.phone && ctx.height < 520.0, age: self.age };
            // Anywhere: on to the next, or back from the window's left; what is pressed over it has its own presses.
            // A finger drawn across goes the way it is drawn, once. Held, the page stays.
            let pad = ui.interact(window, egui::Id::unique("year-pad"), egui::Sense::click_and_drag());
            // egui lets go of a finger that stays: it is held until it leaves the glass.
            self.held.set(pad.is_pointer_button_down_on() || self.held.get() && ui.input(|i| i.pointer.any_down()));
            let mut go = |on: bool, at: Option<Pos2>| {
                self.pressed.set(at);
                out.push(Msg::Go(on))
            };
            let gone = pad.id.with("gone");
            if !pad.dragged() { ui.data_mut(|d| d.remove::<bool>(gone)) } else if let Some(by) = pad.total_drag_delta().map(|d| d.x).filter(|x| x.abs() > 56.0) && !ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default(gone), true)) { go(by < 0.0, pad.interact_pointer_pos()) }
            if pad.clicked() && let Some(p) = pad.interact_pointer_pos() { go(p.x > window.left() + window.width() * 0.3, Some(p)) }
            if self.waited > STAYS && at + 1 < told.len() && self.coming.is_none() && self.still.is_none() { go(true, None) }
            match page {
                Told::Opening => opening(ui, &s, y),
                Told::Solves => solved(ui, &s, y),
                Told::Days => {
                    calendar(ui, &s, y);
                    let days = plural(y.days.len(), "{0} day practised", "{0} days practised");
                    let n = y.streak.0;
                    let now = (0..n).filter(|i| s.age > counts(*i, n)).count();
                    sum(ui, &s, 20.0, &n.to_string(), Some(now.to_string()), counts(n, n), &t("days in a row"), &format!("{} – {} · {days}", date::short(date::day_start(y.streak.1 - n as i64 + 1)), date::short(date::day_start(y.streak.1))));
                }
                Told::Hours => hours(ui, &s, y),
                Told::Best => if let Some(e) = &y.event { best(ui, &s, e, &mut self.cube.borrow_mut()) },
                Told::Progress => if let Some((e, by)) = y.event.as_ref().and_then(|e| Some((e, e.gained()?))) { progress(ui, &s, e, by) },
                Told::Cases => cases(ui, &s, y, &mut self.cube.borrow_mut()),
                Told::Puzzles => puzzles(ui, &s, y),
                Told::Card => self.card(ui, &s, y, ctx, out),
            }
            line(ui, &s, at, told.len(), (self.waited / STAYS).min(1.0), self.still.is_some(), out);
            if let Some(c) = &self.coming { lively::wipe(ui, c.from, (c.for_ / WIPES).min(1.0), mix_of(worn(c.page).unwrap_or(&self.own)).duo(is_dark()).colour) }
        });
        view.solo = true;
        view.depth = 1;
        view.block = if stands <= 0.0 { Block::none() } else { Block { live: Some(1.0), ..Block::tall(stands) } };
        Some(view)
    }

    /// How high the colour stands over the window's foot; none on the card's page, which has it.
    fn high(ctx: &Ctx, page: Told) -> Option<f32> {
        let share = match page {
            Told::Card => return None,
            Told::Opening => 0.17,
            Told::Days => 0.3,
            Told::Best => 0.32,
            _ => 0.38,
        };
        Some((ctx.height * share).max(if page == Told::Opening { 110.0 } else if ctx.phone { 226.0 } else { 150.0 }))
    }

    /// All of it on a card, to keep or to share.
    fn card(&self, ui: &mut Ui, s: &Stage, y: &Year, ctx: &Ctx, out: &mut Vec<Msg>) {
        let foot = Rect::from_min_max(pos2(s.room.left(), s.room.bottom() - 50.0), s.room.max);
        // Under it what there is to press; at its right in a window too low for that.
        let room = if s.low { Rect::from_min_max(pos2(s.room.left(), s.top()), pos2(s.room.right() - 230.0, s.room.bottom())) } else { Rect::from_min_max(pos2(s.room.left(), s.top() + (2.4 * s.ball() - 36.0).max(0.0)), pos2(s.room.right(), foot.top() - 20.0)) };
        let w = room.width().min(room.height() * 0.8).min(860.0);
        // It is thrown up from under the window, and stands.
        let there = s.age >= STANDS;
        let k = if there { 1.0 } else { bounce(s.age - 0.3) };
        let at = Rect::from_center_size(room.center() + vec2(0.0, (1.0 - k) * s.window.height()), vec2(w, w * 1.25));
        self.card.set(there.then_some(at));
        // A four-hundredth of its width: all on it is as large as it is.
        let u = w / 400.0;
        crate::surface::fill(ui.painter(), at, w * ROUND, shade_of(1.0));
        on_block_if(true, || {
            let p = ui.painter().clone();
            let inner = at.shrink(26.0 * u);
            kit::digits_on(ui, pos2(inner.left(), inner.top() + 38.0 * u), &y.year.to_string(), 104.0 * u, ink());
            label_at(&p, inner.right_top() + vec2(0.0, 2.0 * u), Align2::RIGHT_TOP, "Qbix", 20.0 * u, 700, ink());
            if ctx.store.signed_in() { label_at(&p, inner.right_top() + vec2(0.0, 28.0 * u), Align2::RIGHT_TOP, ctx.username(), 13.0 * u, 500, ink3()); }
            let e = y.event.as_ref();
            let (gap, tall) = (8.0 * u, 78.0 * u);
            let mut figures = vec![
                (t("Solves"), grouped(y.solves as i64)),
                (t("Cube in hand"), in_hand(y.ms)),
                (t("Days in a row"), y.streak.0.to_string()),
                (t("Days practised"), y.days.len().to_string()),
            ];
            if let Some(e) = e {
                figures.push((tf("Best {0}", &[&e.context.label()]), fmt_time(e.best.value())));
                // The longest average there is.
                if let Some((n, a)) = [5, 12, 100].into_iter().zip(e.averages).filter_map(|(n, a)| Some((n, a?))).next_back() { figures.push((format!("Ao{n}"), fmt_time(Some(a)))) }
            }
            let top = inner.top() + 96.0 * u;
            for (i, (name, value)) in figures.iter().enumerate() {
                let one = vec2((inner.width() - gap) / 2.0, tall);
                cell(ui, Rect::from_min_size(pos2(inner.left() + (one.x + gap) * (i % 2) as f32, top + (tall + gap) * (i / 2) as f32), one), name, value, if there { 9.0 } else { s.age - 0.55 - 0.08 * i as f32 });
            }
            // The year's months along its foot.
            let from = top + (tall + gap) * figures.len().div_ceil(2) as f32 + 12.0 * u;
            let most = y.months.iter().copied().max().unwrap_or(1).max(1) as f32;
            let step = (inner.width() + 6.0 * u) / 12.0;
            for (i, n) in y.months.iter().enumerate() {
                let x = inner.left() + step * i as f32;
                let high = (inner.bottom() - from) * (*n as f32 / most);
                let high = high.max(6.0 * u) * if there { 1.0 } else { bounce(s.age - 0.6 - 0.04 * i as f32) };
                crate::surface::fill(&p, Rect::from_min_max(pos2(x, inner.bottom() - high), pos2(x + step - 6.0 * u, inner.bottom())), 12.0 * u, if *n as f32 == most { ink() } else if *n > 0 { mix(shade_of(1.0), ink(), 0.45) } else { track() });
            }
        });
        if !self.quiet {
            // The ball stands on it; what is left of the party flies from its two sides.
            s.hops(ui, &[(1.5, pos2(at.left() + w * 0.76, at.top()))], 1.2);
            for (from, side) in [(1.0, at.left()), (1.35, at.right())] { if s.age > from { kit::confetti(ui.ctx(), Rect::from_center_size(pos2(side, at.center().y), Vec2::splat(20.0)), s.age - from, if s.phone { 0.75 } else { 1.1 }) } }
        }
        let wide = if s.phone { (foot.width() - 8.0) / 2.0 } else { 220.0 };
        let place = if s.low { Rect::from_center_size(pos2(s.room.right() - wide / 2.0, s.room.center().y), vec2(wide, 108.0)) } else { Rect::from_center_size(foot.center(), vec2(wide * 2.0 + 8.0, 50.0)) };
        let buttons = [(Look::Soft, None, t("Done"), Msg::Close), (Look::Primary, Some(icon::SHARE), t(if crate::system::android() { "Share" } else { "Save the picture" }), Msg::Keep)];
        for (i, (look, glyph, name, m)) in buttons.into_iter().enumerate() {
            let at = Rect::from_min_size(place.min + if s.low { vec2(0.0, 58.0 * i as f32) } else { vec2((wide + 8.0) * i as f32, 0.0) }, vec2(wide, 50.0));
            kit::place(ui, at, Align::Min, |ui| if kit::button(look, glyph, name, false).width(W::Fixed(wide)).height(50.0).show(ui).clicked() { out.push(m) });
        }
    }
}

/// A figure in its pebble, under its name: both as large as the pebble is tall. It pops up at 0 of `t`, what is written on
/// it right after.
fn cell(ui: &Ui, r: Rect, name: &str, value: &str, t: f32) {
    let u = r.height() / 78.0;
    let k = bounce(t);
    if k <= 0.0 { return }
    crate::surface::fill(ui.painter(), Rect::from_center_size(r.center(), r.size() * k.min(1.08)), 26.0 * u.min(1.7), track());
    let seen = ((t - 0.1) / 0.25).clamp(0.0, 1.0);
    // Too low for two lines, they are at its two ends.
    if r.height() < 56.0 && r.width() > 180.0 {
        label_at(ui.painter(), r.left_center() + vec2(16.0, 0.0), Align2::LEFT_CENTER, name, 13.0, 500, fade(ink3(), seen));
        label_at(ui.painter(), r.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, value, r.height() * 0.46, 600, fade(ink(), seen));
        return;
    }
    let x = r.left() + 18.0 * u;
    let fit = |text: &str, size: f32, weight| size * ((r.width() - 36.0 * u) / width(ui, text, size, weight).max(1.0)).min(1.0);
    label_at(ui.painter(), pos2(x, r.top() + 15.0 * u), Align2::LEFT_TOP, name, fit(name, 14.0 * u, 500), 500, fade(ink3(), seen));
    label_at(ui.painter(), pos2(x, r.bottom() - 10.0 * u), Align2::LEFT_BOTTOM, value, fit(value, 31.0 * u, 600), 600, fade(ink(), seen));
}

/// How round the card is, of its width.
const ROUND: f32 = 0.1;

/// The card's picture to its very corners and sides: what showed of the page past them is of its colour.
fn whole(mut card: egui::ColorImage) -> egui::ColorImage {
    let [w, h] = card.resolution();
    let r = w as f32 * ROUND;
    let Some(&colour) = card.pixels().get(w * (h / 100) + w / 2) else { return card };
    for (i, p) in card.pixels_mut().iter_mut().enumerate() {
        // From the pixel to the nearest place a corner turns around: under two pixels from its edge, they are mixed.
        let of = |v: usize, long: usize| { let v = v as f32 + 0.5; (r - v).max(v - (long as f32 - r)).max(0.0) };
        let side = |v: usize, long: usize| v < 2 || v + 2 >= long;
        if side(i % w, w) || side(i / w, h) || Vec2::new(of(i % w, w), of(i / w, h)).length() > r - 2.0 && of(i % w, w) > 0.0 && of(i / w, h) > 0.0 { *p = colour }
    }
    card
}

/// Where one is: a pebble to a page, those seen filled, the one shown filling (`gone`) until the next one comes; and the
/// way out.
fn line(ui: &mut Ui, s: &Stage, at: usize, n: usize, gone: f32, still: bool, out: &mut Vec<Msg>) {
    let size = if s.phone { 40.0 } else { 44.0 };
    let close = Rect::from_min_size(pos2(s.room.right() - size, s.room.top()), Vec2::splat(size));
    let (gap, tall) = (5.0, 5.0);
    let room = Rect::from_min_max(pos2(s.room.left(), close.center().y - tall / 2.0), pos2(close.left() - 16.0, close.center().y + tall / 2.0));
    let wide = (room.width() + gap) / n as f32 - gap;
    // Read on the colour as it falls past them, then on the ground.
    block::split(&block::painter(ui), |p| for i in 0..n {
        let one = Rect::from_min_size(pos2(room.left() + (wide + gap) * i as f32, room.top()), vec2(wide, tall));
        crate::surface::fill(p, one, tall / 2.0, track());
        let k = if i < at || (i == at && (still || at + 1 == n)) { 1.0 } else if i == at { gone } else { 0.0 };
        if k > 0.0 { crate::surface::fill(p, one.with_max_x(one.left() + (wide * k).max(tall)), tall / 2.0, ink()) }
    });
    block::over(close.center().y, || if press(Look::Soft, vec![Bit::Icon(icon::CLOSE, 20.0, ink())]).padding(0.0, 0.0).id("year-close").show_at(ui, close).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { out.push(Msg::Close) });
}

/// How high the first step of the year stands, of the last one.
const LOWEST: f32 = 0.42;

/// The year itself, a step to a digit, each higher than the one before; the last is one with the colour. The ball goes up
/// them, and each digit jumps as it lands.
fn opening(ui: &mut Ui, s: &Stage, y: &Year) {
    let p = block::painter(ui);
    let digits = y.year.to_string();
    let n = digits.len();
    let row = Row::new(s.room.left(), s.window.right(), n);
    let rest = s.window.bottom() - s.high;
    let high = rest - s.top() - 2.6 * s.ball() - if s.low { 0.0 } else { 40.0 };
    // The lowest step holds its digit whole, and what is over it.
    let over = |wide: f32| if s.low { 8.0 } else { (wide * 0.2).clamp(18.0, 60.0) };
    let size = (row.wide() * 1.05).min((high * LOWEST - crate::shape::lift() - 1.7 * over(row.wide()) - 8.0) / 0.74);
    let share = |i: usize| LOWEST + (1.0 - LOWEST) * i as f32 / (n - 1).max(1) as f32;
    let lands = |i: usize| 1.15 + 0.42 * i as f32;
    let sways = |i: usize| breath(s.age, lands(n), i as f32 * 1.4) * 5.0;
    for (i, c) in digits.chars().enumerate() {
        let tone = [SHADES[2], SHADES[1], SHADES[0], 1.0][(i + 4 - n.min(4)).min(3)];
        let k = bounce(s.age - 0.3 - 0.12 * i as f32);
        let give = shaken(s.age - lands(i)) * 26.0 + sways(i);
        let bar = row.bar(&p, i as f32, s.edge - (high * share(i) * k - give * k.min(1.0)).max(0.0), s.edge, shade_of(tone));
        // It goes up with its step, under its round top, and jumps as it is hit.
        let c = c.to_string();
        let hop = { let t = s.age - lands(i) - 0.04; if (0.0..0.5).contains(&t) { 4.0 * size * 0.16 * (t / 0.5) * (1.0 - t / 0.5) } else { 0.0 } };
        let at = pos2(bar.center().x - kit::digits_width(ui, &c, size, false) / 2.0, bar.top() + size * 0.37 + over(row.wide()) - hop);
        // Nothing of it is seen out of its step.
        kit::place(ui, bar, Align::Min, |ui| {
            ui.set_clip_rect(bar);
            kit::digits_on(ui, at, &c, size, on_shade(tone));
        });
    }
    let stops: Vec<(f32, Pos2)> = (0..n).map(|i| { let (l, r) = row.at(i as f32); (lands(i), pos2((l + r) / 2.0, rest - high * share(i) + sways(i))) }).collect();
    s.hops(ui, &stops, if s.phone { 1.1 } else { 1.5 });
    let large = if s.low { 32.0 } else if s.phone { 36.0 } else { 68.0 * s.large() };
    rising(ui, pos2(s.room.left(), s.top()), Align2::LEFT_TOP, &t("Your year"), large, 600, ink, row.at(n as f32 - 2.0).0 - s.room.left() - 12.0, s.age - 0.7);
    let foot = (rest + s.room.bottom()) / 2.0;
    let hint = t(if crate::system::android() { "Tap to go on" } else { "Space, or a click, to go on" });
    rising(ui, pos2(s.room.left(), foot), Align2::LEFT_CENTER, &hint, if s.phone { 17.0 } else { 20.0 * s.large() }, 600, ink, s.room.width(), s.age - 2.9);
}

/// The year's solves, month by month: the ball goes from one to the next, and they are counted as it lands; then it leaps
/// back on the fullest.
fn solved(ui: &Ui, s: &Stage, y: &Year) {
    let most = y.months.iter().copied().max().unwrap_or(1).max(1);
    let lit = y.months.iter().position(|n| *n == most).unwrap_or(0);
    let shares = y.months.map(|n| n as f32 / most as f32);
    let bars = Bars::new(s, &shares, lit);
    // From the first month there is something in to the last, slower where they are few.
    let (first, last) = (y.months.iter().position(|n| *n > 0).unwrap_or(0), y.months.iter().rposition(|n| *n > 0).unwrap_or(11));
    let hop = (2.3 / (last - first).max(1) as f32).min(0.46);
    let lands = |i: usize| 1.0 + hop * (i - first) as f32;
    let written = (0..12).all(|i| width(ui, &grouped(y.months[i] as i64), bars.write, 600) < bars.step - 5.0);
    let mut stops: Vec<(f32, Pos2)> = (first..=last).map(|i| (lands(i), bars.on(i, written || i == lit))).collect();
    let back = lands(last) + 0.62;
    if lit != last { stops.push((back, bars.on(lit, true))) }
    let ends = if lit == last { lands(last) } else { back };
    bars.draw(ui, s, |i| 0.32 + 0.055 * i as f32, |i| if i == lit && s.age > ends { ends } else if (first..=last).contains(&i) { lands(i) } else { f32::MAX }, |i| grouped(y.months[i] as i64), |i| if s.phone { initial(i) } else { date::month_name(i) });
    // Each month's solves run in as the ball lands on it.
    let now: f32 = (first..=last).map(|i| y.months[i] as f32 * glide(s.age - lands(i), 0.2)).sum();
    let all = y.solves as f32 / y.months.iter().sum::<usize>().max(1) as f32;
    sum(ui, s, names_high(s), &grouped(y.solves as i64), Some(grouped((now * all).round() as i64)), lands(last) + 0.2, &t("solves"), &tf("{0} with the cube in hand", &[&in_hand(y.ms)]));
    s.hops(ui, &stops, 1.0);
}

/// The hours of the day: the ball goes over them as the sun does, and comes down on one's own.
fn hours(ui: &Ui, s: &Stage, y: &Year) {
    let (hour, every) = (y.hour(), if s.phone { 6 } else { 3 });
    let most = y.hours[hour].max(1) as f32;
    let shares = y.hours.map(|n| n as f32 / most);
    let bars = Bars::new(s, &shares, hour);
    let (from, lands) = (1.0, 2.25);
    bars.draw(ui, s, |i| 0.3 + 0.03 * i as f32, |i| if i == hour { lands } else if i == 0 { from } else { f32::MAX }, |i| if i == hour { solves(y.hours[i]) } else { String::new() }, |i| if i % every == 0 { format!("{i} h") } else { String::new() });
    let (day, n) = y.fullest();
    let now = (hour as f32 * ((s.age - from) / (lands - from)).clamp(0.0, 1.0)) as usize;
    sum(ui, s, names_high(s), &format!("{hour}:00"), Some(format!("{now}:00")), lands, &t("is your hour"), &tf("Your biggest day: {0}, {1}", &[&date::of_day(day), &solves(n)]));
    s.hops(ui, &[(from, bars.on(0, false)), (lands, bars.on(hour, true))], 1.0);
}

/// How much faster one is: the ball goes down the year's steps, and what it loses is counted.
fn progress(ui: &Ui, s: &Stage, e: &Timed, by: f64) {
    let (lo, hi) = e.steps.iter().fold((f64::MAX, 0.0f64), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    // A tenth between them fills the room: less keeps them close.
    let span = (hi - lo).max(hi * 0.06);
    let shares: Vec<f32> = e.steps.iter().map(|v| 1.0 - 0.66 * ((hi - v) / span) as f32).collect();
    let last = shares.len() - 1;
    let bars = Bars::new(s, &shares, last);
    let lands = |i: usize| 1.05 + 0.4 * i as f32;
    bars.draw(ui, s, |i| 0.32 + 0.07 * i as f32, lands, |i| fmt_time(Some(e.steps[i])), |_| String::new());
    let gone = (0..last).map(|i| glide(s.age - lands(i), 0.36)).sum::<f32>() / last.max(1) as f32;
    let said = |by: f64| change(by, 0.0).0.trim_end_matches(" s").to_string();
    sum(ui, s, 20.0, &said(by), Some(said(by * gone as f64)), lands(last), &tf("seconds, {0}", &[&e.context.label()]), &tf("Usually {0} at the start, {1} at the end", &[&fmt_time(e.steps.first().copied()), &fmt_time(e.steps.last().copied())]));
    let written = (0..=last).all(|i| width(ui, &fmt_time(Some(e.steps[i])), bars.write, 600) < bars.step - 5.0);
    s.hops(ui, &(0..=last).map(|i| (lands(i), bars.on(i, written || i == last))).collect::<Vec<_>>(), 1.15);
    let party = s.age - lands(last);
    if party > 0.0 { kit::confetti(ui.ctx(), Rect::from_center_size(bars.on(last, true), Vec2::splat(20.0)), party, if s.phone { 0.6 } else { 0.9 }) }
}

/// The puzzles, the ball on the one solved the most, after all the others.
fn puzzles(ui: &Ui, s: &Stage, y: &Year) {
    let list = &y.puzzles[..y.puzzles.len().min(if s.phone { 5 } else { 9 })];
    let most = list[0].1.max(1) as f32;
    let shares: Vec<f32> = list.iter().map(|p| p.1 as f32 / most).collect();
    let bars = Bars::new(s, &shares, 0);
    let n = list.len();
    // From the last to the first.
    let lands = |i: usize| 1.0 + 0.27 * (n - 1 - i) as f32 + if i == 0 { 0.3 } else { 0.0 };
    bars.draw(ui, s, |i| 0.32 + 0.08 * (n - 1 - i) as f32, lands, |i| grouped(list[i].1 as i64), |i| puzzle_name(&list[i].0));
    let now = (0..n).filter(|i| s.age > lands(*i)).count() + y.puzzles.len() - n;
    sum(ui, s, names_high(s), &y.puzzles.len().to_string(), Some(now.to_string()), lands(0), &t("puzzles"), &tf("Most of all, {0}", &[&puzzle_name(&list[0].0)]));
    let written = list.iter().all(|p| width(ui, &grouped(p.1 as i64), bars.write, 600) < bars.step - 5.0);
    s.hops(ui, &(0..n).rev().map(|i| (lands(i), bars.on(i, written || i == 0))).collect::<Vec<_>>(), 1.0);
}

/// The cube a page has: scrambled as for the best time then solved again, or a case solved then made again, for ever.
fn cube_of(page: Told, y: &Year) -> Option<Player> {
    let there_and_back = |alg: &str| format!("{alg} {}", qbix_core::alg::invert(alg));
    let (mut p, speed) = match page {
        Told::Best => {
            let e = y.event.as_ref()?;
            let scramble = e.best.scramble.as_deref().filter(|x| !x.is_empty())?;
            (Player::new(e.context.cube_size()?, "", &there_and_back(scramble), crate::cube3d::Mask::Full), 2.3)
        }
        Told::Cases => {
            let c = y.cases.iter().find_map(|(id, _)| catalog().case(id))?;
            (Player::new(c.size()?, &c.setup, &there_and_back(&c.algorithms.first()?.alg), crate::cube3d::Mask::for_stage(&c.stage)), 1.25)
        }
        _ => return None,
    };
    p.speed = speed;
    Some(p)
}

/// That cube in the middle of `room`, as large as it holds; a finger turns it.
fn turning(ui: &mut Ui, room: Rect, p: &mut Player) {
    let side = (room.size() / crate::cube3d::REACH).min_elem();
    if side < 20.0 { return }
    let at = Rect::from_center_size(room.center(), Vec2::splat(side));
    if let Some(Turned::Drag(x, y)) = kit::place(ui, at, Align::Min, |ui| p.view(ui, side)).0 { p.turn_view(x, y) }
}

/// The best time of the year: the clock runs up to it and stops, and the cube is scrambled as it was, again and again; the
/// averages beside it.
fn best(ui: &mut Ui, s: &Stage, e: &Timed, cube: &mut Option<Player>) {
    let room = Rect::from_min_max(pos2(s.room.left(), s.top()), pos2(s.room.right(), s.window.bottom() - s.high - 24.0));
    let averages: Vec<(String, String)> = [5, 12, 100].into_iter().zip(e.averages).filter_map(|(n, a)| Some((format!("Ao{n}"), fmt_time(Some(a?))))).collect();
    // Side by side where the window is wide, one over the other on a phone.
    let (left, right) = if s.phone { room.split_top_bottom_at_y(room.bottom() - if averages.is_empty() { 0.0 } else { 88.0 }) } else { room.split_left_right_at_fraction(if averages.is_empty() { 1.0 } else if cube.is_some() { 0.62 } else { 0.0 }) };
    let up = (1.0 - falls(s.age - 0.35)) * s.window.height() * 0.5;
    if let (Some(p), Some(scramble)) = (cube, e.best.scramble.as_deref()) {
        let write = if s.phone { 15.0 } else { 19.0 * s.large() };
        // Its moves under it, on lines about as long as each other, those done standing out; none where the window is too low.
        let n = p.moves.len() / 2;
        let done = if p.at <= n { p.at } else { 2 * n - p.at };
        let (whole, most) = (width(ui, scramble, write, 600), left.width() - 12.0);
        let rows = (whole / most).ceil().max(1.0);
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = if rows > 1.0 { (whole / rows * 1.12).min(most) } else { most };
        job.halign = Align::Center;
        for (i, m) in scramble.split_whitespace().enumerate() { job.append(&format!("{m} "), 0.0, egui::TextFormat { font_id: egui::FontId::new(write, text(600)), color: if i < done { ink() } else { fade(ink3(), 0.55) }.into(), ..Default::default() }) }
        let moves = ui.fonts_mut(|f| f.layout_job(job));
        let under = if s.low { 0.0 } else { moves.size().y + 14.0 };
        let stage = left.with_max_y(left.bottom() - under).translate(vec2(0.0, up));
        turning(ui, stage, p);
        let foot = stage.center().y + (stage.size() / crate::cube3d::REACH).min_elem() * crate::cube3d::REACH.y / 2.0;
        if !s.low && s.age > 0.6 { ui.painter().galley(pos2(left.center().x, foot + 14.0), moves, egui::Color32::WHITE); }
    }
    let count = averages.len() as f32;
    for (i, (name, value)) in averages.iter().enumerate() {
        let since = s.age - 2.3 - 0.13 * i as f32;
        let (i, gap) = (i as f32, if s.phone { 6.0 } else { 12.0 });
        let at = if s.phone {
            let w = (right.width() - gap * (count - 1.0)) / count;
            Rect::from_min_size(pos2(right.left() + (w + gap) * i, right.bottom() - 76.0), vec2(w, 76.0))
        } else {
            let h = ((right.height() - gap * (count - 1.0)) / count).min(170.0 * s.large());
            let top = right.center().y - (h * count + gap * (count - 1.0)) / 2.0;
            Rect::from_min_size(pos2(right.left(), top + (h + gap) * i), vec2(right.width(), h))
        };
        cell(ui, at.translate(vec2(0.0, 3.0 * breath(s.age, 3.6, i))), name, value, since);
    }
    let said = format!("{} · {}", date::short(e.best.at()), solves(e.count));
    // The clock starts with the page, and stops as it did that day.
    let (from, stops) = (0.45, 2.1);
    let best = e.best.value().unwrap_or(0.0);
    sum(ui, s, 20.0, &fmt_time(Some(best)), Some(fmt_time(Some((best * ((s.age - from) / (stops - from)).clamp(0.0, 1.0) as f64).floor()))), stops, &tf("your best {0}", &[&e.context.label()]), &said);
    for (from, x) in [(stops, 0.18), (stops + 0.45, 0.8)] { if s.age > from { kit::confetti(ui.ctx(), Rect::from_center_size(pos2(s.window.left() + s.window.width() * x, s.edge), vec2(120.0, 10.0)), s.age - from, if s.phone { 0.8 } else { 1.2 }) } }
}

/// The case trained the most, large, solved then made again without end, then the ones after it.
fn cases(ui: &mut Ui, s: &Stage, y: &Year, cube: &mut Option<Player>) {
    let known: Vec<_> = y.cases.iter().filter_map(|(id, n)| Some((catalog().case(id)?, *n))).collect();
    let Some(&(first, n)) = known.first() else { return };
    let room = Rect::from_min_max(pos2(s.room.left(), s.top()), pos2(s.room.right(), s.window.bottom() - s.high - 24.0));
    let others = &known[1..known.len().min(if s.phone { 5 } else { 7 })];
    let (left, right) = if s.phone { room.split_top_bottom_at_y(room.bottom() - if others.is_empty() { 0.0 } else { 108.0 }) } else { room.split_left_right_at_fraction(if others.is_empty() { 1.0 } else { 0.46 }) };
    let up = (1.0 - falls(s.age - 0.35)) * s.window.height() * 0.5;
    match cube {
        Some(p) => turning(ui, left.translate(vec2(0.0, up)), p),
        None => crate::diagram::draw_case(ui, Rect::from_center_size(left.center() + vec2(0.0, up), Vec2::splat(left.size().min_elem() * 0.94)), first),
    }
    let across = if s.phone { others.len() } else { 3 }.max(1);
    let (lines, gap) = (others.len().div_ceil(across).max(1) as f32, if s.phone { 6.0 } else { 14.0 });
    let one = vec2((right.width() - gap * (across - 1) as f32) / across as f32, if s.phone { 96.0 } else { ((right.height() - gap * (lines - 1.0)) / lines).min(280.0 * s.large()).min((right.width() - gap * (across - 1) as f32) / across as f32 * 1.3) });
    let top = right.bottom() - if s.phone { one.y } else { (right.height() + one.y * lines + gap * (lines - 1.0)) / 2.0 };
    for (i, (c, n)) in others.iter().enumerate() {
        let k = bounce(s.age - 0.6 - 0.11 * i as f32);
        // Each a little up, a little down, after the one before.
        let float = vec2(0.0, 5.0 * breath(s.age, 2.0, i as f32 * 1.5));
        let at = Rect::from_min_size(pos2(right.left() + (one.x + gap) * (i % across) as f32, top + (one.y + gap) * (i / across) as f32), one).translate(float);
        if k <= 0.0 { continue }
        crate::shape::pebble(ui.painter(), Rect::from_center_size(at.center(), at.size() * k.min(1.08)), sunken());
        if k < 0.8 { continue }
        let write = (one.y * 0.09).clamp(13.0, 18.0 * s.large());
        let picture = (one.y - write * 2.6 - 24.0).min(one.x * 0.66).max(20.0);
        let whole = picture + write * 1.7;
        crate::diagram::draw_case(ui, Rect::from_center_size(pos2(at.center().x, at.center().y - whole / 2.0 + picture / 2.0), Vec2::splat(picture)), c);
        let said = if s.phone { n.to_string() } else { format!("{} · {n}", c.said()) };
        say(ui, pos2(at.center().x, at.center().y + whole / 2.0), Align2::CENTER_BOTTOM, &said, write, 600, ink2, one.x - 16.0);
    }
    let tries: usize = y.cases.iter().map(|c| c.1).sum();
    let said = tf("{0} tries on {1}", &[&grouped(tries as i64), &plural(y.cases.len(), "{0} case", "{0} cases")]);
    sum(ui, s, 20.0, &n.to_string(), Some(format!("{:.0}", n as f32 * glide(s.age - 0.6, 1.3))), 1.9, &tf("times {0}", &[&first.said()]), &said);
}

#[cfg(test)]
mod tests {
    use egui::{Color32, ColorImage};

    #[test]
    fn the_card_is_kept_to_its_corners() {
        // A card a hundred wide on a white page, a figure in its middle.
        let (w, h, r) = (100usize, 125usize, 10.0f32);
        let inside = |x: usize, y: usize| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = ((r - x).max(x - (w as f32 - r)).max(0.0), (r - y).max(y - (h as f32 - r)).max(0.0));
            dx.hypot(dy) <= r
        };
        let mut page = ColorImage::new([w, h], (0..w * h).map(|i| if inside(i % w, i / w) { Color32::BLUE } else { Color32::WHITE }).collect());
        page.pixels_mut()[w * 60 + 50] = Color32::RED;
        // Between two pixels, its side lets some of the page through.
        for y in 0..h { page.pixels_mut()[w * y] = Color32::GRAY }
        let kept = super::whole(page);
        assert_eq!(kept.pixels().iter().filter(|p| **p == Color32::BLUE).count(), w * h - 1);
        assert_eq!(kept.pixels()[w * 60 + 50], Color32::RED);
    }
}
