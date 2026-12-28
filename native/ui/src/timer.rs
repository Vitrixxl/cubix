//! The timer: the scramble, and under it the panel of the page's colour with a solve's time, its averages, its verdict. It is
//! one with that solve's tab among the last ones, beside it, or over it where the window stands up: another pressed, the
//! colour goes to it and the panel tells it. Held, the colour runs out with all that lies on it, and the time goes where it
//! will run: once it does, nothing moves but its digits. It all comes back as it stops. The session, every solve, one
//! solve's detail and the sessions wait in the drawer. Blindfolded solves split the memorisation, Fewest Moves gets its hour
//! and its written solution, Multi-Blind its cubes. Every motion is a spring.
use crate::ctx::{Ctx, Memo, ToastAction};
use crate::icon;
use crate::kit::{self, tx, tx1};
use crate::page::{Drawer, View, piece};
use crate::picker;
use crate::press::{Bit, Look, W, press};
use crate::block::{self, Block, Side, Tab};
use crate::shell;
use crate::spring::Spring;
use crate::task::Task;
use crate::task::keyboard::{self, Key, key::Named};
use crate::theme::*;
use egui::{Align, Align2, Rect, Sense, Ui, pos2, vec2};
use qbix_core::puzzles::Context;
use qbix_core::steps::{self, Way};
use qbix_core::store::{NewSolve, Solve, Store};
use qbix_core::time::{Penalty, best, fmt_solve, fmt_time, last_average, mean, rolling};
use qbix_core::timer::{INSPECTION, Phase, Stop, Timer};
use qbix_core::{date, t, tf};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum Msg {
    Press,
    Release,
    Scrambled(u64, String),
    Next,
    Penalty(i64, Penalty),
    Delete(i64),
    /// One of the last solves takes the panel.
    Show(i64),
    Drawer(Option<Pane>),
    Menu(bool),
    Pick(Context),
    Comment(i64, String),
    SaveComment,
    NewSession,
    Switch(i64),
    Rename(String),
    SaveName,
    DeleteSession(i64),
    // Fewest Moves.
    Solution(String),
    Submit,
    GiveUp,
    StartAttempt,
    // Multi-Blind.
    Cubes(String),
    Solved(String),
    SaveMulti,
    Share(i64),
    Shared(Result<serde_json::Value, qbix_core::api::ApiError>),
    // Comp sim: a WCA round of its own session.
    Comp(bool),
    StartRound,
    EndRound,
    // Typing times instead of timing them.
    Typed(String),
    SaveTyped,
    /// The timer's settings: timed in phases (how many), the WCA inspection, the time hidden while it runs, the hold.
    Phases(u8),
    Inspection,
    HideRunning,
    Hold(u64),
    /// The ways to the cross and some pairs: a solve's shown, then a scramble's found for that many pairs.
    Cross(String),
    Crossed(String, usize, Vec<Way>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pane {
    Session,
    Solves,
    Solve(i64),
    Sessions,
    /// A time typed instead of timed.
    Entry,
    /// The timer's settings.
    Options,
    /// The ways to the cross and one, two or three pairs of the scramble shown.
    Cross,
}

pub struct Page {
    timer: Timer,
    scramble: String,
    asked: u64,
    seed: u64,
    pane: Pane,
    /// Whether the drawer is open, once it was opened or closed here: until then the desktop shows it, a phone does not.
    open: Option<bool>,
    menu: Spring,
    menu_open: bool,
    /// A phone's drawer shows the puzzle's menu: it keeps it while it closes.
    picking: bool,
    /// How far the page has gone from its rest to a solve that runs, where only the time is left; and when the hold that
    /// takes it there began, how far it was, how much of the colour was left.
    focus: Spring,
    held: (Instant, f32, f32),
    /// How much of the colour is left as it runs out; how much of it there is on the window, as drawn.
    drain: Spring,
    risen: Cell<f32>,
    /// How much of the verdict and the averages shows: an inspection has none.
    aside: Spring,
    hold: Spring,
    ready: Spring,
    pub removed: Option<Solve>,
    comment: Option<(i64, String)>,
    name: Option<String>,
    /// Blindfolded: the moment the memorisation ended, within the solve.
    memo: Option<u64>,
    /// Timed in phases: the end of each phase but the last.
    splits: Vec<u64>,
    /// Fewest Moves: the attempt's start, the solution being written.
    fmc: Option<Instant>,
    solution: String,
    /// Multi-Blind: the cubes attempted, their scrambles, and the solve waiting for its count.
    cubes: String,
    multi: Option<Stop>,
    solved: String,
    typed: String,
    /// The inspection's alerts already given: none, the one at 8 seconds, the one at 12.
    beeped: u8,
    /// Comp sim: the round's session and the session it replaced.
    round: Option<(i64, Option<i64>)>,
    /// The turns of the solve that runs, begun by a smart cube's first one; none for a solve begun by hand.
    turned: Option<Vec<(String, i64)>>,
    now: Instant,
    /// The last solve, when it beat every earlier one of its kind; the seconds since, while its confetti falls.
    record: Option<i64>,
    party: Option<f32>,
    /// The ways to the cross and one, two and three pairs of each scramble drawn, searched as soon as it is.
    crosses: HashMap<String, [Option<Vec<Way>>; 3]>,
    /// The solve's scramble whose ways are shown in its detail.
    crossed: Option<String>,
    /// What is said of the last solve, and its colour.
    worth: Memo<(Context, bool, Option<i64>), (String, fn() -> Color)>,
    /// The solve the panel tells when it is not the last one, and where its tab is among them.
    picked: Option<i64>,
    slot: Cell<Spring>,
    /// The last solves' tabs, each on its way to its place.
    steps: RefCell<Vec<Step>>,
    /// The averages (`numbers`), of the session or of the last solves there were, as they were at the solve picked.
    numbers: Memo<(Context, Option<i64>, Option<i64>), Vec<(String, Option<f64>)>>,
    /// The session open in the drawer, and the sessions listed there: each its name, its solves, their best and mean.
    told: Memo<Option<i64>, Told>,
    every: Memo<Context, Listed>,
    /// How many solves the session has.
    count: Memo<Option<i64>, usize>,
    listed: Memo<Context, Vec<(i64, String, String)>>,
    /// The record a competition's round is held against, but for the round itself.
    record_of: Memo<(Context, Option<i64>), Option<f64>>,
}

/// How many of the last solves have a tab at the most.
const OF: usize = 16;
/// How high the averages are, the verdict.
const FIGURES: f32 = 54.0;
const VERDICT: f32 = 44.0;
/// What is left between them, and over them.
const APART: f32 = 30.0;

/// The tab of one of the last solves: how far it is from the first (one coming in or going out is past an end).
struct Step {
    id: i64,
    label: String,
    /// How far it is from the one before it, and the average it made.
    change: String,
    average: String,
    at: Spring,
    /// How much it is pointed at.
    near: Spring,
    /// Its solve is not among the last any more.
    gone: bool,
}

/// How the page is laid out at rest: its digits, how high the panel's edge is over the page's floor, whether the tabs are
/// beside it or over it, how many of them there are and how large.
struct Rest {
    big: f32,
    high: f32,
    beside: bool,
    low: bool,
    of: usize,
    tab: egui::Vec2,
    /// How wide what lies on the panel is; how high its averages are.
    wide: f32,
    figures: f32,
}

/// A session's times, with the average of five ending at each, their trend, and the solves listed: the newest first, each
/// with its place.
struct Told {
    values: Vec<Option<f64>>,
    ao5: Vec<Option<f64>>,
    trend: crate::charts::Trend,
    solves: Vec<(usize, Solve)>,
}

/// Every solve of an event, whatever its session: how many they are, then the newest, each with its place and its average.
#[derive(Default)]
struct Listed {
    count: usize,
    solves: Vec<(usize, Solve, Option<f64>)>,
}

/// How long a record's confetti falls, in seconds.
const PARTY: f32 = 2.4;
/// The most cubes of a Multi-Blind attempt, as the server takes them (src/client/lib/wca.ts).
const CUBES: usize = 40;
/// How much larger the time is while it runs.
const GROWN: f32 = 1.14;

fn seed() -> u64 { qbix_core::store::now_ms().rotate_left(17) ^ 0x9e37_79b9_7f4a_7c15 }

impl Page {
    pub fn new(ctx: &Ctx) -> (Self, Task<Msg>) {
        let mut timer = Timer::new(ctx.store.settings.inspection);
        timer.hold = Duration::from_millis(ctx.store.settings.hold_ms);
        let mut page = Self {
            timer,
            scramble: String::new(),
            asked: 0,
            seed: seed(),
            pane: Pane::Session,
            open: None,
            menu: Spring::dialog(0.0),
            menu_open: false,
            picking: false,
            focus: Spring::smooth(0.0),
            held: (qbix_core::clock::now(), 0.0, 1.0),
            drain: Spring::smooth(1.0),
            risen: Cell::new(1.0),
            aside: Spring::quick(1.0),
            hold: Spring::quick(0.0),
            ready: Spring::quick(0.0),
            removed: None,
            comment: None,
            name: None,
            memo: None,
            splits: vec![],
            fmc: None,
            solution: String::new(),
            cubes: "2".into(),
            multi: None,
            solved: String::new(),
            typed: String::new(),
            beeped: 0,
            round: None,
            turned: None,
            now: qbix_core::clock::now(),
            record: None,
            // QBIX_PARTY=<seconds> shows a record's confetti at that moment, for the captures.
            party: std::env::var("QBIX_PARTY").ok().and_then(|v| v.parse().ok()),
            crosses: HashMap::new(),
            crossed: None,
            worth: Default::default(),
            picked: None,
            slot: Cell::new(Spring::smooth(0.0)),
            steps: Default::default(),
            numbers: Default::default(),
            told: Default::default(),
            every: Default::default(),
            count: Default::default(),
            listed: Default::default(),
            record_of: Default::default(),
        };
        match std::env::var("QBIX_STATE").as_deref() {
            Ok("session") => page.open = Some(true),
            Ok("solves") => (page.open, page.pane) = (Some(true), Pane::Solves),
            Ok("sessions") => (page.open, page.pane) = (Some(true), Pane::Sessions),
            Ok("cross") => (page.open, page.pane) = (Some(true), Pane::Cross),
            Ok("menu") => {
                (page.menu_open, page.picking) = (true, true);
                page.menu.set(1.0);
            }
            _ => {}
        }
        let task = page.next_scramble(ctx);
        (page, task)
    }

    fn context(ctx: &Ctx) -> &Context { &ctx.store.settings.context }

    fn mode(ctx: &Ctx) -> &str { &ctx.store.settings.context.solve_mode }

    /// Whether the page is the competition's.
    fn comp(ctx: &Ctx) -> bool { ctx.store.settings.pref("timer.tab") == Some("comp") && !Self::attempt_mode(ctx) }

    fn session(ctx: &mut Ctx) -> i64 {
        let c = ctx.store.settings.context.clone();
        ctx.store.session(&c)
    }

    fn current_session(&self, store: &Store) -> Option<i64> { store.current_session(&store.settings.context) }

    /// The scramble shown, once it has come.
    fn scramble_shown(&self) -> Option<String> { Some(self.scramble.clone()).filter(|s| !s.is_empty()) }

    /// Draws the next scramble away from the interface's thread (the 3×3's tables take a moment the first time).
    fn next_scramble(&mut self, ctx: &Ctx) -> Task<Msg> {
        self.asked += 1;
        // `QBIX_SEED`: the same ones each time, for the captures.
        let seed = std::env::var("QBIX_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or_else(|| self.seed ^ qbix_core::store::now_ms().rotate_left(23)) ^ self.asked;
        let (asked, c) = (self.asked, Self::context(ctx).clone());
        let count: usize = if c.solve_mode == "multi-blind" { self.cubes.parse().unwrap_or(2).clamp(2, CUBES) } else { 1 };
        Task::perform(crate::ctx::spawn(move || {
            let one = |s: u64| qbix_core::scramble::practice(&c, s).unwrap_or_else(|| qbix_core::scramble(&qbix_core::scramble::competition_event(&c), s));
            if count == 1 { one(seed) } else { (0..count as u64).map(|i| one(seed.wrapping_add(i * 7919))).collect::<Vec<_>>().join("\n") }
        }), move |s| Msg::Scrambled(asked, s))
    }

    /// Searches a scramble's crosses with pairs, unless it was done: one, two and three pairs each away from the
    /// interface, the shorter ones shown while the longer are searched.
    fn find_crosses(&mut self, scramble: String) -> Task<Msg> {
        if self.crosses.contains_key(&scramble) { return Task::none() }
        self.crosses.insert(scramble.clone(), Default::default());
        Task::batch((1..=3).map(|pairs| {
            let s = scramble.clone();
            Task::perform(crate::ctx::spawn(move || (steps::crosses(&s, pairs), s)), move |(ways, s)| Msg::Crossed(s, pairs, ways))
        }))
    }

    pub fn step(&mut self, dt: f32, now: Instant, ctx: &mut Ctx) -> (bool, Task<Msg>) {
        self.now = now;
        let mut moving = false;
        for s in [&mut self.menu, &mut self.focus, &mut self.hold, &mut self.ready, &mut self.drain, &mut self.aside] {
            moving |= s.step(dt);
        }
        if let Some(p) = &mut self.party
            && std::env::var_os("QBIX_PARTY").is_none()
        {
            *p += dt;
            moving = true;
            if *p > PARTY { self.party = None }
        }
        let mut task = Task::none();
        if let Some(stop) = self.timer.tick(now) { task = self.stopped(stop, ctx) }
        // The inspection's alerts: a beep at 8 seconds, another at 12 (WCA regulation A3a2).
        let due = self.timer.inspection_elapsed(now).map_or(0, |gone| if gone.as_secs() >= 12 { 2 } else if gone.as_secs() >= 8 { 1 } else { 0 });
        if due > self.beeped { crate::system::beep() }
        self.beeped = due;
        self.keep_round(ctx);
        self.follow();
        (moving || self.timer.needs_ticks(), task)
    }

    /// ponytail: the thousand newest of a session are listed; a list drawing only what shows if more are wanted.
    fn told(&self, ctx: &Ctx) -> std::rc::Rc<Told> {
        let session = self.current_session(&ctx.store);
        self.told.get(ctx, session, || {
            let solves: Vec<&Solve> = session.map_or_else(Vec::new, |s| ctx.store.solves_of(s).collect());
            let values: Vec<Option<f64>> = solves.iter().map(|s| s.value()).collect();
            let trend = crate::charts::Trend::of(&values, &rolling(&values, 12.min(values.len().max(3))));
            Told { ao5: rolling(&values, 5), values, trend, solves: solves.into_iter().enumerate().rev().take(1000).map(|(i, s)| (i, s.clone())).collect() }
        })
    }

    fn every(&self, ctx: &Ctx) -> std::rc::Rc<Listed> {
        let c = Self::context(ctx);
        self.every.get(ctx, c.clone(), || {
            let all: Vec<&Solve> = ctx.store.solves_in(c).filter(|s| s.case_id.is_none()).collect();
            let ao5 = rolling(&all.iter().map(|s| s.value()).collect::<Vec<_>>(), 5);
            Listed { count: all.len(), solves: all.into_iter().zip(ao5).enumerate().rev().take(1000).map(|(i, (s, a))| (i, s.clone(), a)).collect() }
        })
    }

    /// The solve picked among the last ones, while it is there.
    fn picked<'a>(&self, store: &'a Store) -> Option<&'a Solve> { self.picked.and_then(|id| store.get(id)) }

    /// The solve the panel judges: the one picked, else this session's last.
    fn judged<'a>(&self, store: &'a Store) -> Option<&'a Solve> { self.picked(store).or_else(|| self.last(store)) }

    fn last<'a>(&self, store: &'a Store) -> Option<&'a Solve> { self.current_session(store).and_then(|s| store.solves_of(s).next_back()) }

    /// The solve the panel tells: the one picked (false), else the session's last or, before its first, the last one there
    /// was (false).
    fn shown<'a>(&self, store: &'a Store) -> Option<(&'a Solve, bool)> {
        self.picked(store).map(|s| (s, false)).or_else(|| self.last(store).map(|s| (s, true)).or_else(|| if self.round.is_some() { None } else { store.solves_in(&store.settings.context).rev().find(|s| s.case_id.is_none()).map(|s| (s, false)) }))
    }

    fn stopped(&mut self, stop: Stop, ctx: &mut Ctx) -> Task<Msg> {
        if Self::mode(ctx) == "multi-blind" {
            // The cubes solved are asked before the attempt is saved.
            self.multi = Some(stop);
            self.solved.clear();
            return Task::none();
        }
        let memo = self.memo.take().filter(|_| Self::mode(ctx) == "blindfolded");
        let splits = (!self.splits.is_empty()).then(|| std::mem::take(&mut self.splits));
        // Turned on a smart cube up to its last turn, its time is by the cube's own clock, whatever the radio took. Turns
        // lost on the way leave a solution that solves nothing: it is not kept.
        let (turned, mut penalty) = (self.turned.take(), stop.penalty);
        // Stopped by hand before the cube is solved: a turn away is a +2, more than one a DNF (WCA 10e3).
        if turned.is_some() && let Some(cube) = ctx.smart.cube.as_ref().filter(|c| !c.is_solved()) && penalty != Penalty::Dnf {
            let near = "URFDLB".chars().flat_map(|f| ["", "2", "'"].map(|by| format!("{f}{by}"))).any(|m| { let mut c = cube.clone(); c.apply(&m) && c.is_solved() });
            penalty = if near { Penalty::Plus2 } else { Penalty::Dnf };
        }
        let turned = turned.filter(|_| ctx.smart.cube.as_ref().is_some_and(|c| c.is_solved()) && penalty != Penalty::Dnf);
        let time_ms = turned.as_ref().and_then(|t| Some(qbix_core::time::to_hundredths((t.last()?.1 - t.first()?.1).max(0) as u64))).unwrap_or(stop.ms);
        let solution = turned.filter(|t| solves(&self.scramble, t)).map(|t| qbix_core::analysis::write(&t));
        self.save(ctx, NewSolve { time_ms, penalty, scramble: self.scramble_shown(), memo_ms: memo, splits, solution, ..Default::default() })
    }

    fn save(&mut self, ctx: &mut Ctx, new: NewSolve) -> Task<Msg> {
        let session = Self::session(ctx);
        let c = Self::context(ctx).clone();
        // A record: faster than every earlier solve of its kind, once there are a few to beat.
        let earlier = ctx.store.tally_in(&c);
        let id = ctx.store.add(Some(session), &c, new);
        let beat = earlier.timed >= 5 && ctx.store.get(id).and_then(Solve::value).is_some_and(|v| v < earlier.best);
        self.record = beat.then_some(id);
        if beat { self.party = Some(0.0) }
        ctx.changed();
        self.next_scramble(ctx)
    }

    /// The round is over once its puzzle or its session is left, whatever left it: the solves of its puzzle go where they
    /// went before it.
    fn keep_round(&mut self, ctx: &mut Ctx) {
        if self.round.is_some_and(|(round, _)| self.current_session(&ctx.store) != Some(round)) { self.end_round(ctx) }
    }

    fn end_round(&mut self, ctx: &mut Ctx) {
        let Some((round, previous)) = self.round.take() else { return };
        if let Some(key) = ctx.store.current.iter().find(|(_, s)| **s == round).map(|(k, _)| k.clone()) {
            match previous { Some(p) => ctx.store.current.insert(key, p), None => ctx.store.current.remove(&key) };
        }
        self.timer.inspection = ctx.store.settings.inspection;
        self.timer.reset();
    }

    /// The page's motions after the timer's phase. All of them are over when a solve begins, but for one begun without
    /// a hold (a connected cube's first turn): that one finds the page as it will stay.
    fn follow(&mut self) {
        let phase = self.timer.phase;
        if phase == Phase::Running {
            for (s, there) in [(&mut self.hold, 0.0), (&mut self.ready, 0.0), (&mut self.focus, 1.0), (&mut self.drain, 0.0), (&mut self.aside, 1.0)] { s.set(there) }
            return;
        }
        self.hold.to(if phase == Phase::Holding { 1.0 } else { 0.0 });
        self.ready.to(if phase == Phase::Ready { 1.0 } else { 0.0 });
        if phase != Phase::Holding && phase != Phase::Ready { self.held.0 = self.now }
        match phase {
            Phase::Holding | Phase::Ready => {
                // As long as the hold, or a moment where none is asked; slow at first, as a tap that opens a step is not one.
                let g = ((self.now - self.held.0).as_secs_f32() / self.timer.hold.as_secs_f32().max(0.15)).min(1.0);
                let g = g * g * (3.0 - 2.0 * g);
                self.focus.set(self.held.1 + (1.0 - self.held.1) * g);
                self.drain.set(self.held.2 * (1.0 - g));
            }
            // The inspection's fifteen seconds run out of the colour.
            _ => {
                self.focus.to(0.0);
                self.drain.to(self.timer.inspection_elapsed(self.now).map_or(1.0, |gone| (1.0 - gone.as_secs_f32() / INSPECTION.as_secs_f32()).max(0.0)));
                self.held = (self.now, self.focus.value.clamp(0.0, 1.0), self.drain.value.clamp(0.0, 1.0));
            }
        }
        self.aside.to(if self.timer.inspection_elapsed(self.now).is_some() { 0.0 } else { 1.0 });
    }

    /// A press while the solve runs: a blindfolded solve's first one ends the memorisation.
    fn press(&mut self, ctx: &mut Ctx, now: Instant) -> Task<Msg> {
        if self.timer.phase == Phase::Running && Self::mode(ctx) == "blindfolded" && self.memo.is_none() {
            self.memo = Some(self.timer.elapsed(now));
            return Task::none();
        }
        // Timed in phases: each press before the last phase marks the end of one.
        let phases = Self::phases(ctx);
        if self.timer.phase == Phase::Running && self.splits.len() + 1 < phases {
            self.splits.push(self.timer.elapsed(now));
            return Task::none();
        }
        if self.timer.phase != Phase::Running {
            // The page that offers a round and the one that gives its result time nothing.
            if self.reads(ctx, Self::comp(ctx)) { return Task::none() }
            self.memo = None;
            self.splits.clear();
            self.turned = None;
            self.picked = None;
        }
        // Pressed again while the colour still rises, it runs out from where it is.
        if matches!(self.timer.phase, Phase::Idle | Phase::Stopped) {
            self.drain.set(self.risen.get());
            self.held = (now, self.focus.value.clamp(0.0, 1.0), self.risen.get());
        }
        match self.timer.press(now) {
            Some(stop) => self.stopped(stop, ctx),
            None => Task::none(),
        }
    }

    fn attempt_mode(ctx: &Ctx) -> bool { Self::mode(ctx) == "fewest-moves" }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        let now = qbix_core::clock::now();
        self.now = now;
        let mut task = Task::none();
        match msg {
            Msg::Press if !self.menu_open && self.multi.is_none() && !Self::attempt_mode(ctx) => task = self.press(ctx, now),
            Msg::Press => {}
            Msg::Release => {
                if let Some(stop) = self.timer.release(now) { task = self.stopped(stop, ctx) }
            }
            Msg::Scrambled(asked, s) => {
                if asked == self.asked {
                    self.scramble = s;
                    if steps::crossable(Self::context(ctx), &self.scramble) { task = self.find_crosses(self.scramble.clone()) }
                }
            }
            Msg::Cross(s) => {
                self.crossed = Some(s.clone());
                task = self.find_crosses(s);
            }
            Msg::Crossed(s, pairs, ways) => if let Some(c) = self.crosses.get_mut(&s) { c[pairs - 1] = Some(ways) },
            Msg::Next => {
                self.picked = None;
                task = self.next_scramble(ctx);
            }
            // Pressed again, it is seen whole.
            Msg::Show(id) if self.shown(&ctx.store).is_some_and(|(s, _)| s.id == id) => return self.update(Msg::Drawer(Some(Pane::Solve(id))), ctx),
            Msg::Show(id) => self.picked = Some(id),
            Msg::Penalty(id, p) => {
                if let Some(s) = ctx.store.get(id) {
                    let p = if s.penalty == p { Penalty::None } else { p };
                    ctx.store.set_penalty(id, p);
                    ctx.changed();
                }
            }
            Msg::Delete(id) => {
                self.removed = ctx.store.remove(id);
                if self.picked == Some(id) { self.picked = None }
                ctx.changed();
                        if self.pane == Pane::Solve(id) { self.pane = Pane::Solves }
                ctx.toast_with(t("Solve deleted"), ToastAction::UndoDelete);
                if self.last(&ctx.store).is_none() || self.timer.phase == Phase::Stopped { self.timer.reset() }
            }
            Msg::Drawer(Some(p)) if self.is_open() && self.pane == p => self.open = Some(false),
            Msg::Drawer(Some(p)) => {
                self.pane = p;
                self.open = Some(true);
                self.picking = false;
                self.comment = None;
                self.name = None;
                self.crossed = None;
            }
            Msg::Drawer(None) if self.menu_open && ctx.phone => return self.update(Msg::Menu(false), ctx),
            Msg::Drawer(None) => self.open = Some(false),
            Msg::Phases(n) => {
                ctx.store.settings.set_pref("timer.phases", n.to_string());
                ctx.changed();
            }
            Msg::Inspection => {
                ctx.store.settings.inspection = !ctx.store.settings.inspection;
                self.timer.inspection = ctx.store.settings.inspection;
                ctx.changed();
            }
            Msg::HideRunning => {
                ctx.store.settings.hide_running = !ctx.store.settings.hide_running;
                ctx.changed();
            }
            Msg::Hold(ms) => {
                ctx.store.settings.hold_ms = ms;
                self.timer.hold = Duration::from_millis(ms);
                ctx.changed();
            }
            Msg::Menu(open) => {
                self.menu_open = open;
                self.picking |= open;
                self.menu.to(if open { 1.0 } else { 0.0 });
            }
            Msg::Pick(c) => {
                let changed = c != *Self::context(ctx);
                ctx.store.settings.context = c;
                ctx.changed();
                // The menu stays open while the puzzle changes its options; a scramble type closes it.
                if changed {
                    self.timer.reset();
                    self.picked = None;
                    self.fmc = None;
                    self.multi = None;
                    // A solution's moves or the cubes solved are not typed as a time is.
                    if self.pane == Pane::Cross || (self.pane == Pane::Entry && qbix_core::puzzles::attempt_mode(Self::mode(ctx))) { self.open = Some(false) }
                    // The one left is not another puzzle's.
                    self.scramble.clear();
                    task = self.next_scramble(ctx);
                }
            }
            Msg::Comment(id, s) => self.comment = Some((id, s)),
            Msg::SaveComment => {
                if let Some((id, c)) = self.comment.take() {
                    ctx.store.set_comment(id, Some(c));
                    ctx.changed();
                }
            }
            Msg::NewSession => {
                let c = Self::context(ctx).clone();
                ctx.store.new_session("playground", &c, vec![], None);
                ctx.changed();
                        self.timer.reset();
                ctx.toast(t("New session"));
            }
            Msg::Switch(id) => {
                let key = qbix_core::store::context_key(Self::context(ctx));
                ctx.store.current.insert(key, id);
                ctx.changed();
                self.picked = None;
                        self.timer.reset();
                self.pane = Pane::Session;
            }
            Msg::Rename(s) => self.name = Some(s),
            Msg::SaveName => {
                if let (Some(name), Some(id)) = (self.name.take(), self.current_session(&ctx.store)) {
                    ctx.store.rename_session(id, Some(name));
                    ctx.changed();
                }
            }
            Msg::DeleteSession(id) => {
                ctx.store.delete_session(id);
                ctx.changed();
                        self.timer.reset();
                ctx.toast(t("Session deleted"));
            }
            Msg::StartAttempt => {
                self.fmc = Some(now);
                self.solution.clear();
            }
            Msg::Solution(s) => self.solution = s,
            Msg::Submit | Msg::GiveUp => {
                let Some(start) = self.fmc.take() else { return Task::none() };
                let moves = fmc_count(&self.scramble, &self.solution);
                let dnf = matches!(msg, Msg::GiveUp) || moves.is_none() || now - start > Duration::from_secs(3600);
                let new = NewSolve { time_ms: (now - start).as_millis() as u64, penalty: if dnf { Penalty::Dnf } else { Penalty::None }, scramble: self.scramble_shown(), moves: moves.map(|m| m as u32), solution: (!self.solution.trim().is_empty()).then(|| self.solution.trim().to_string()), ..Default::default() };
                self.solution.clear();
                task = self.save(ctx, new);
            }
            Msg::Cubes(s) => {
                self.cubes = s.chars().filter(char::is_ascii_digit).take(2).collect();
                if self.timer.phase != Phase::Running && self.cubes.parse::<usize>().is_ok_and(|n| (2..=CUBES).contains(&n)) { task = self.next_scramble(ctx) }
            }
            Msg::Solved(s) => self.solved = s.chars().filter(char::is_ascii_digit).take(2).collect(),
            Msg::SaveMulti => {
                let (Some(stop), Ok(solved)) = (self.multi, self.solved.parse::<u32>()) else { return Task::none() };
                let attempted = self.scramble.lines().count() as u32;
                if solved > attempted { return Task::none() }
                self.multi = None;
                task = self.save(ctx, NewSolve { time_ms: stop.ms, penalty: stop.penalty, scramble: self.scramble_shown(), cubes: Some((solved, attempted)), ..Default::default() });
            }
            Msg::Comp(on) => {
                ctx.store.settings.set_pref("timer.tab", if on { "comp" } else { "practice" });
                ctx.changed();
                if !on { return self.update(Msg::EndRound, ctx) }
            }
            Msg::StartRound => {
                // After another round, what was before it still waits.
                self.end_round(ctx);
                let c = Self::context(ctx).clone();
                let previous = self.current_session(&ctx.store);
                let name = tf("Comp {0}", &[&date::short(qbix_core::store::now_ms() as i64)]);
                let id = ctx.store.new_session("playground", &c, vec![], Some(name));
                self.picked = None;
                self.round = Some((id, previous));
                self.timer.reset();
                // A round is inspected, as in competition.
                self.timer.inspection = true;
                        ctx.changed();
                task = self.next_scramble(ctx);
            }
            Msg::EndRound => {
                self.end_round(ctx);
                self.timer.reset();
            }
            Msg::Share(server) => {
                let api = ctx.api();
                return Task::perform(crate::ctx::spawn(move || api.post::<serde_json::Value>(&format!("solves/{server}/share"), &serde_json::json!({}))), Msg::Shared);
            }
            Msg::Shared(r) => match r {
                Ok(v) => {
                    let link = format!("{}/s/{}", ctx.store.settings.server, v["token"].as_str().unwrap_or(""));
                    ctx.toast(t("Link copied: anyone can open it"));
                    return Task::copy(link);
                }
                Err(e) => ctx.toast(e.message()),
            },
            Msg::Typed(s) => self.typed = s,
            Msg::SaveTyped => {
                if let Some((ms, penalty)) = parse_typed(&self.typed) {
                    self.typed.clear();
                    task = self.save(ctx, NewSolve { time_ms: ms, penalty, scramble: self.scramble_shown(), ..Default::default() });
                }
            }
        }
        self.keep_round(ctx);
        self.follow();
        task
    }

    /// A turn of the connected cube: the solve starts on the first turn once the scramble is on the cube, stops when
    /// the cube is solved, its turns kept as its solution.
    pub fn smart_turn(&mut self, turn: &str, at: i64, ctx: &mut Ctx) -> Task<Msg> {
        // Of a Multi-Blind attempt, it is only one of the cubes.
        if Self::context(ctx).puzzle != "333" || qbix_core::puzzles::attempt_mode(Self::mode(ctx)) { return Task::none() }
        let Some(cube) = &ctx.smart.cube else { return Task::none() };
        let now = qbix_core::clock::now();
        let mut task = Task::none();
        if self.timer.phase == Phase::Running {
            if let Some(turns) = &mut self.turned { turns.push((turn.to_string(), at)) }
            if cube.is_solved() && let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) }
        } else if !self.scramble.is_empty() && !self.reads(ctx, Self::comp(ctx)) {
            // As the cube says it, whatever the scramble's wide turns and rotations did to how it is held.
            let mut goal = qbix_core::cube::Cube::solved(3);
            goal.apply(&self.scramble);
            if let Some(r) = qbix_core::alg::upright(&goal) { goal.apply(&r); }
            let mut before = cube.clone();
            before.apply(&qbix_core::alg::invert(turn));
            let goal = goal.net();
            if before.net() == goal {
                // The scramble was on the cube: this turn starts the solve.
                self.memo = None;
                self.splits.clear();
                self.turned = Some(vec![(turn.to_string(), at)]);
                if let Some(stop) = self.timer.begin(now) { task = self.stopped(stop, ctx) }
            } else if cube.net() == goal {
                ctx.toast(t("Scrambled: the first turn starts the timer"));
            }
        }
        self.follow();
        task
    }

    /// A deleted solve comes back, unless its session went since (deleted too, or with the account signed out of).
    pub fn undo(&mut self, ctx: &mut Ctx) {
        if let Some(solve) = self.removed.take().filter(|s| s.session_id.is_none_or(|id| ctx.store.session_row(id).is_some())) {
            ctx.store.restore(solve);
            ctx.changed();
        }
    }

    /// Whether the page is a timer's pad, with nothing over it: Space is the timer's.
    pub fn pad(&self, ctx: &Ctx) -> bool { !self.is_open() && !self.menu_open && !self.reads(ctx, Self::comp(ctx)) && !Self::attempt_mode(ctx) }

    /// Another page of the app is opened: what had not started is given up, its inspection too.
    pub fn leave(&mut self) {
        self.picked = None;
        if self.busy() { self.timer.reset() }
    }

    /// The window or the finger is taken away: nothing will say that what was held is let go of.
    pub fn let_go(&mut self) { self.timer.cancel() }

    pub fn key(&mut self, event: keyboard::Event, ctx: &mut Ctx) -> Task<Msg> {
        let now = qbix_core::clock::now();
        let mut task = Task::none();
        let attempt = Self::attempt_mode(ctx) || self.multi.is_some();
        match event {
            keyboard::Event::KeyPressed { repeat: true, .. } => {}
            keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. } => {
                if self.menu_open {
                    return self.update(Msg::Menu(false), ctx);
                } else if self.timer.phase == Phase::Running {
                    task = self.press(ctx, now);
                } else if matches!(self.timer.phase, Phase::Holding | Phase::Ready) {
                    self.timer.cancel();
                } else if self.timer.phase == Phase::Inspecting {
                    self.timer.reset();
                } else if self.open == Some(true) {
                    self.open = Some(false);
                } else {
                    self.picked = None;
                }
            }
            keyboard::Event::KeyPressed { key, modifiers, .. } => {
                if self.timer.phase == Phase::Running {
                    // Any key stops a solve (or ends a blindfolded one's memorisation).
                    task = self.press(ctx, now);
                } else if self.menu_open || attempt {
                } else if key == Key::Named(Named::Space) {
                    task = self.press(ctx, now);
                } else if let Key::Character(c) = &key {
                    match (modifiers.command(), modifiers.alt(), c.as_str()) {
                        (true, _, "z") => self.undo(ctx),
                        (false, false, "s") => return self.update(Msg::Drawer(Some(Pane::Session)), ctx),
                        (false, false, "e") => return self.update(Msg::Menu(true), ctx),
                        (false, false, "n") => return self.update(Msg::Next, ctx),
                        _ => {}
                    }
                }
            }
            keyboard::Event::KeyReleased { key: Key::Named(Named::Space), .. } => {
                if let Some(stop) = self.timer.release(now) { task = self.stopped(stop, ctx) }
            }
            _ => {}
        }
        self.follow();
        task
    }

    /// Whether the timer is in the middle of something a page change would lose.
    pub fn running(&self) -> bool { self.timer.phase == Phase::Running }
    pub fn busy(&self) -> bool { self.timer.needs_ticks() }

    /// How soon what the page shows changes by itself, when nothing of it moves: a time that counts, an attempt's clock.
    pub fn beat(&self, ctx: &Ctx) -> Option<Duration> {
        if self.running() { return Some(if ctx.store.settings.hide_running { Duration::from_millis(250) } else { qbix_core::timer::BEAT }) }
        self.fmc.map(|_| Duration::from_millis(250))
    }

    pub fn is_open(&self) -> bool { self.open.unwrap_or(false) }

    fn chrome(&self) -> f32 { 1.0 - self.focus.value.clamp(0.0, 1.0) }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let a = self.chrome();
        let c = Self::context(ctx);
        let attempt = Self::attempt_mode(ctx);
        let comp = Self::comp(ctx);
        // What is being solved opens its menu, in the title's place; the tools are on its line, on a phone too, whose foot is
        // the time's.
        let mut view = View::new(if ctx.phone { String::new() } else { t("Timer") }, move |ui: &mut Ui, out: &mut Vec<Msg>| {
            if attempt {
                self.fewest_moves(ui, ctx, out)
            } else if comp {
                self.comp_view(ui, ctx, out)
            } else {
                self.stage(ui, ctx, out)
            }
        });
        view.tools = self.tools(ctx);
        view.up = true;
        let (label, open) = (c.label(), self.menu_open);
        view.lead = Some(piece(move |ui, out| {
            // Its name itself on the page's margin.
            ui.add_space(if kit::phone() { -12.0 } else { -11.0 });
            if picker::title(ui, label, open, a) { out.push(Msg::Menu(!open)) }
        }));
        view.chrome = a;
        view.page = self.place(ctx, comp);
        if !attempt { view.block = self.block(ctx, comp) }
        view.drawer = Some(self.drawer(ctx));
        // On the desktop the menu drops under the title; a phone shows it in its bottom sheet.
        if self.menu.value > 0.002 && !ctx.phone {
            let (m, right) = (self.menu.value, (ctx.width - 40.0 - 482.0).max(16.0));
            view.overlay = Some(piece(move |ui, out| {
                shell::popover(ui, false, m, Msg::Menu(false), 76.0, right, out, |ui, out| if let Some(next) = picker::menu(ui, c, Some(470.0)) { out.push(Msg::Pick(next)) })
            }));
        }
        view
    }

    /// Which of the timer's pages it shows: another puzzle, way of solving or kind of scramble is another page, in the menu's
    /// order; a round's start, its result, an attempt's solution or its count are further in it.
    fn place(&self, ctx: &Ctx, comp: bool) -> usize {
        let c = Self::context(ctx);
        let puzzle = qbix_core::puzzles::puzzles().iter().position(|p| p.id == c.puzzle).unwrap_or(0);
        let mode = qbix_core::puzzles::solve_modes().iter().position(|m| m.id == c.solve_mode).unwrap_or(0);
        let scramble = qbix_core::puzzles::puzzle(&c.puzzle).scrambles.iter().position(|s| *s == c.scramble_type).unwrap_or(0);
        let further = if self.multi.is_some() || self.fmc.is_some() { 1 } else if comp && self.round.is_none() { 2 } else if comp { if self.reads(ctx, comp) { 4 } else { 3 } } else { 0 };
        ((puzzle * 16 + mode) * 1024 + scramble) * 8 + further
    }

    /// What is said of the last solve: how far it is from the one before, a record too when it is one.
    fn worth(&self, ctx: &Ctx) -> std::rc::Rc<(String, fn() -> Color)> {
        // Beside the verdict's buttons, no more than they leave it.
        let short = Self::upright(ctx) || self.rest(ctx).wide < 620.0;
        self.worth.get(ctx, (Self::context(ctx).clone(), short, self.picked), || {
            let Some((last, fresh)) = self.shown(&ctx.store) else { return (String::new(), ink3) };
            // One picked, or the app opened again: when it was.
            if !fresh { return (date::ago(last.at()), ink2) }
            let before = ctx.store.solves_in(Self::context(ctx)).rev().filter(|s| s.case_id.is_none()).skip_while(|s| s.id != last.id).skip(1).find_map(Solve::value);
            let change = last.value().zip(before).map(|(now, was)| qbix_core::time::change(now, was));
            match change {
                // Judged since, it may not be one any more.
                _ if self.record == Some(last.id) && last.value().is_some_and(|v| ctx.store.solves_in(Self::context(ctx)).filter(|s| s.id != last.id).filter_map(Solve::value).all(|w| v < w)) => ([Some(t(if short { "Record" } else { "New personal best" })), change.map(|c| c.0)].into_iter().flatten().collect::<Vec<_>>().join(" · "), acc_ink),
                Some((by, order)) => (by, kit::change_colour(order)),
                None => (String::new(), ink3),
            }
        })
    }

    /// Whether the page is one to read (a round's start, its result, the count of a Multi-Blind): nothing is timed there.
    fn reads(&self, ctx: &Ctx, comp: bool) -> bool {
        let count = if qbix_core::puzzles::round_format(&Self::context(ctx).event_id()) == "ao5" { 5 } else { 3 };
        self.multi.is_some() || (comp && !self.round.is_some_and(|(s, _)| ctx.store.solves_of(s).count() < count))
    }

    /// A phone on its side: wide, and little height to share.
    fn low(ctx: &Ctx) -> bool { !ctx.phone && ctx.height < 560.0 }

    /// The page's measures, its digits as large as the window lets them be. All that is left between its parts is the panel's
    /// own: as much under the scramble as at its sides, and between it and the tabs as from one of them to the next.
    fn rest(&self, ctx: &Ctx) -> Rest {
        let (low, gap) = (Self::low(ctx), block::gap());
        let (pad, round) = (block::pad(ctx.height < 480.0), self.attempts(ctx));
        let room = ctx.width - 2.0 * kit::margin();
        // As many as fit, sharing what is left of the length.
        let share = |long: f32, about: f32, least: usize| {
            // A round's attempts are as many as they are.
            let of = round.map_or_else(|| (((long + gap) / (about + gap)).round() as usize).clamp(least, OF), |r| r.1);
            (of, (long + gap) / of as f32 - gap)
        };
        // The longest scrambles have more of the height.
        let long = matches!(Self::context(ctx).puzzle.as_str(), "666" | "777" | "minx");
        if Self::upright(ctx) {
            // The time at the foot, as wide as the page, over the line of its verdict; the thumb has the panel over it.
            let big = (room / 2.08).min(ctx.height * 0.21);
            let least = big * 0.74 + VERDICT + 18.0 + pad.y + 8.0;
            let (of, w) = share(room + 2.0 * pad.x, if ctx.phone { 84.0 } else { 104.0 }, 5);
            return Rest { big, high: if long { least } else { (ctx.height * if ctx.phone { 0.36 } else { 0.42 }).max(least) }, beside: false, low, of, tab: vec2(w, if ctx.phone { 50.0 } else { 56.0 }), wide: room, figures: 50.0 };
        }
        // What the shell has over the page and under its floor, then the lines of the scramble, a round's attempts over them.
        let (shell, line) = if ctx.height < 480.0 { (56.0 + 60.0 + pad.y, 34.0) } else { (80.0 + 76.0 + pad.y, 46.0) };
        let grown = Self::grown(ctx);
        let (line, figures) = (line * grown, FIGURES * grown);
        // They are written a little smaller before they take another line.
        let lines = (Self::length(&Self::context(ctx).puzzle) * 0.8 * grown / room).ceil().clamp(1.0, 3.0);
        // How many cubes there are is asked under what is said of their scrambles, or beside it in a low window.
        let cubes = Self::mode(ctx) == "multi-blind" && !low;
        let over = if long { ctx.height * if Self::context(ctx).puzzle == "777" { 0.3 } else { 0.26 } } else if cubes { 118.0 } else { lines * line + 6.0 + pad.y };
        let high = (ctx.height - shell - over).max(150.0);
        // The time fills the panel's width, and the tabs have the other half.
        let aside = if low { (room * 0.38).max(290.0) } else { (room - gap) * 0.5 };
        let (of, h) = share(high + pad.y, if low { 46.0 } else { 70.0 * grown }, 2);
        let wide = room - aside - gap;
        // Over the averages, the time has about two thirds of what they leave; beside them, more of it.
        let free = high - VERDICT - if low { 14.0 } else { figures + APART };
        let big = if low { (free * 0.86).min(wide * 0.26) } else { (free * 0.68).min(ctx.height * 0.36).min(wide / 2.24) };
        Rest { big: big.max(60.0), high, beside: true, low, of, tab: vec2(aside, h), wide, figures }
    }

    /// How much larger than in a usual window its words are in a tall one.
    fn grown(ctx: &Ctx) -> f32 { if Self::upright(ctx) { 1.0 } else { (ctx.height / 900.0).clamp(1.0, 1.6) } }

    /// About how long a puzzle's scramble is on one line, in points.
    fn length(puzzle: &str) -> f32 { match puzzle { "444" => 2300.0, "555" => 3000.0, "sq1" => 1300.0, "clock" => 1200.0, _ => 1040.0 } }

    /// How much of the page's width the tabs beside the panel take.
    fn aside(l: &Rest) -> f32 { if l.beside { l.tab.x + block::gap() } else { 0.0 } }

    /// Whether the window stands up: a phone, or a tablet with no room beside the time.
    fn upright(ctx: &Ctx) -> bool { !Self::low(ctx) && (ctx.phone || ctx.width < 1000.0 && ctx.width <= ctx.height) }

    /// The panel under the timer: whole at rest, what is left of it while it runs out, one with the tab of the solve told.
    fn block(&self, ctx: &Ctx, comp: bool) -> Block {
        if self.reads(ctx, comp) { return Block::default() }
        let (l, gap) = (self.rest(ctx), block::gap());
        let live = (!matches!(self.timer.phase, Phase::Idle | Phase::Stopped)).then(|| self.drain.value.clamp(0.0, 1.0));
        let there = self.aside.value.clamp(0.0, 1.0) * self.chrome();
        let slot = self.slot.get().value.clamp(0.0, l.of as f32 - 1.0);
        let tab = Some(if l.beside {
            Tab { side: Side::Right, from: slot * (l.tab.y + gap), size: l.tab.y, out: (l.tab.x + gap) * there, round: l.tab.y / 2.0 }
        } else {
            Tab { side: Side::Top, from: (l.of as f32 - 1.0 - slot) * (l.tab.x + gap), size: l.tab.x, out: (l.tab.y + gap) * there, round: l.tab.y / 2.0 }
        });
        Block { live, tab, aside: Self::aside(&l), ..Block::tall(l.high) }
    }

    /// Entering a time, the competition round, the session.
    fn tools<'a>(&'a self, ctx: &'a Ctx) -> Vec<crate::page::Piece<'a, Msg>> {
        let a = self.chrome();
        let comp = Self::comp(ctx);
        let size = kit::tool_size().min(40.0);
        let tool = move |glyph: char, on: bool, tip: String, m: Msg| -> crate::page::Piece<'a, Msg> {
            piece(move |ui, out| {
                let r = press(if on { Look::Tonal } else { Look::Ghost }, vec![Bit::Icon(glyph, 18.0, fade(if on { acc_ink() } else { ink3() }, a))]).width(W::Fixed(size)).height(size).padding(0.0, 0.0).opacity(a).show(ui);
                if kit::hint(r, tip).clicked() { out.push(m) }
            })
        };
        let mut tools: Vec<crate::page::Piece<'a, Msg>> = vec![];
        // The cross and its first pairs: a competition gives no such help.
        // While a scramble is on its way, as for any: the tools stand still when it comes.
        if !comp && steps::crossable(Self::context(ctx), if self.scramble.is_empty() { "R" } else { &self.scramble }) {
            let on = self.is_open() && self.pane == Pane::Cross;
            tools.push(piece(move |ui, out| if press(if on { Look::Tonal } else { Look::Ghost }, vec![Bit::Text("XCross".into(), 14.0, 500, fade(if on { acc_ink() } else { ink3() }, a))]).height(size).padding(12.0, 0.0).opacity(a).show(ui).clicked() { out.push(Msg::Drawer(Some(Pane::Cross))) }));
        }
        // A time alone says nothing of a solution's moves, nor of the cubes solved.
        if !Self::attempt_mode(ctx) && Self::mode(ctx) != "multi-blind" { tools.push(tool(icon::PENCIL, self.is_open() && self.pane == Pane::Entry, t("Enter a time"), Msg::Drawer(Some(Pane::Entry)))) }
        if !Self::attempt_mode(ctx) {
            tools.push(tool(icon::SLIDERS, self.is_open() && self.pane == Pane::Options, t("Timer settings"), Msg::Drawer(Some(Pane::Options))));
            tools.push(tool(icon::FLAG, comp, t("Competition round"), Msg::Comp(!comp)));
        }
        tools.push(tool(icon::LIST, self.is_open() && self.pane == Pane::Session, t("Session"), Msg::Drawer(Some(Pane::Session))));
        tools
    }

    /// The best result of the event's solves (its average of five where that is what counts), a session's left out.
    fn record(&self, ctx: &Ctx, but: Option<i64>) -> Option<f64> {
        let c = Self::context(ctx);
        *self.record_of.get(ctx, (c.clone(), but), || {
            let all: Vec<Option<f64>> = ctx.store.solves_in(c).filter(|s| but.is_none() || s.session_id != but).map(Solve::value).collect();
            if qbix_core::puzzles::round_format(&c.event_id()) == "ao5" { rolling(&all, 5).into_iter().flatten().reduce(f64::min) } else { best(&all) }
        })
    }

    /// Comp sim: the round's attempts at the top, its result once they are in.
    fn comp_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let event = Self::context(ctx).event_id();
        let format = qbix_core::puzzles::round_format(&event);
        let count = if format == "ao5" { 5 } else { 3 };
        let named = format!("{}{}", format[..1].to_uppercase(), &format[1..]);
        let Some((session, _)) = self.round else {
            let record = self.record(ctx, None);
            kit::middle(ui, "comp-start", |ui| {
                ui.spacing_mut().item_spacing.y = 22.0;
                kit::empty(ui, t("A round, as in competition"), tf("{0} attempts with the WCA's inspection, then your result: {1}.", &[&count, &named]));
                kit::small(ui, tf("Your record: {0}", &[&fmt_time(record)]));
                if kit::button(Look::Primary, None, t("Start the round"), false).show(ui).clicked() { out.push(Msg::StartRound) }
            });
            return;
        };
        // A time typed once they are all in is not one of them.
        let solves: Vec<&Solve> = ctx.store.solves_of(session).take(count).collect();
        let values: Vec<Option<f64>> = solves.iter().map(|s| s.value()).collect();
        // Once they are all made, over what they come to.
        let cells = |ui: &mut Ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
            let w = (rect.width() - 8.0 * (count - 1) as f32) / count as f32;
            for i in 0..count {
                let cell = Rect::from_min_size(rect.min + vec2((w + 8.0) * i as f32, 0.0), vec2(w, rect.height()));
                let k = SHADES[1];
                crate::shape::pebble(ui.painter(), cell, shade_of(k));
                let v = fmt_solve_of(solves[i]);
                crate::press::label_at(ui.painter(), pos2(cell.center().x, cell.top() + 8.0), Align2::CENTER_TOP, (i + 1).to_string(), 12.0, 500, fade(on_shade(k), 0.7));
                crate::press::label_at(ui.painter(), pos2(cell.center().x, cell.bottom() - 8.0), Align2::CENTER_BOTTOM, v, 16.0, 600, on_shade(k));
            }
        };
        if solves.len() >= count {
            let average = if format == "ao5" { qbix_core::time::average_of(&values) } else if values.iter().any(Option::is_none) { None } else { mean(&values) };
            let result = if format == "bo3" { best(&values) } else { average };
            let record = self.record(ctx, Some(session));
            let versus = match (result, record) {
                (Some(r), Some(rec)) if r < rec => (tf("{0} faster than your record", &[&fmt_time(Some(rec - r))]), ok()),
                (Some(r), Some(rec)) => (tf("{0} slower than your record", &[&fmt_time(Some(r - rec))]), ink3()),
                _ => (String::new(), ink3()),
            };
            ui.spacing_mut().item_spacing.y = 16.0;
            cells(ui);
            kit::with_foot(
                ui,
                "comp-result",
                16.0,
                out,
                |ui, out| {
                    ui.vertical_centered(|ui| {
                        kit::row(ui, 8.0, |ui| {
                            if kit::button(Look::Soft, None, t("Back to practice"), false).show(ui).clicked() { out.push(Msg::Comp(false)) }
                            if kit::button(Look::Primary, None, t("Another round"), false).show(ui).clicked() { out.push(Msg::StartRound) }
                        });
                    });
                },
                |ui, _| {
                    kit::middle(ui, "comp-figures", |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        kit::small(ui, t(if format == "bo3" { "Best" } else if format == "ao5" { "Average of 5" } else { "Mean of 3" }));
                        kit::tx1(ui, fmt_time(result), if ctx.phone { 84.0 } else { 120.0 }, 600, ink());
                        kit::tx(ui, versus.0, 15.0, 500, versus.1);
                        kit::small(ui, tf("Best single {0}", &[&fmt_time(best(&values))]));
                    });
                },
            );
            return;
        }
        self.stage(ui, ctx, out);
    }

    /// The page read from its top: the scramble, then the panel and the last solves' tabs. All of it is the pad.
    fn stage(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let room = kit::rest(ui);
        let phone = ctx.phone;
        if let Some(stop) = self.multi {
            let over = Rect::from_min_max(room.min, pos2(room.right(), room.top() + room.height() * 0.7));
            kit::place(ui, over, Align::Center, |ui| self.multi_ask(ui, stop, ctx, out));
            return;
        }
        // Laid first: the buttons over it take their own presses.
        let (began, ended) = kit::hold(ui, room, "timer-pad");
        if began { out.push(Msg::Press) }
        if ended { out.push(Msg::Release) }
        let a = self.chrome();
        let (l, gap) = (self.rest(ctx), block::gap());
        let pad = block::pad(ctx.height < 480.0);
        // Where the panel's edge rests; how much of the panel there is now.
        let (edge, upright, low) = (room.bottom() - l.high, !l.beside, l.low);
        self.risen.set((block::panel().height() / (l.high + pad.y)).clamp(0.0, 1.0));
        let k = self.aside.value.clamp(0.0, 1.0) * a;
        // Where the window stands up, the averages are on the ground, then the tabs on the panel's edge.
        let tabs = if upright { edge - gap - l.tab.y } else { edge };
        let figures = Rect::from_min_max(pos2(room.left(), tabs - 20.0 - 50.0), pos2(room.right(), tabs - 20.0));
        let top = if phone { 10.0 } else { 6.0 };
        let many = Self::mode(ctx) == "multi-blind" && a > 0.02;
        kit::place(ui, Rect::from_min_max(room.min, pos2(room.right(), edge)), Align::Min, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(top);
            // What is read under it has its place.
            self.scrambles(ui, ctx, if upright { figures.top() - 16.0 } else { edge - pad.y + 6.0 } - room.top() - top);
            if many && !low {
                ui.add_space(10.0);
                self.cubes_field(ui, a, out);
            }
        });
        // With no height left under it, beside it.
        if many && low { kit::place(ui, Rect::from_min_max(pos2(room.right() - 160.0, room.top() + top), pos2(room.right(), edge)), Align::Min, |ui| self.cubes_field(ui, a, out)); }
        self.follow_tabs(ui, ctx, &l);
        if k > 0.01 { ui.scope(|ui| self.tabs(ui, room, edge, &l, self.attempts(ctx).is_none().then_some(if Self::of_five(ctx) { "Ao5" } else { "Mo3" }), k, out)); }
        let verdict = Rect::from_min_size(pos2(room.left(), room.bottom() - VERDICT), vec2(l.wide, VERDICT));
        if upright {
            if k > 0.01 { ui.scope(|ui| {
                ui.multiply_opacity(k);
                self.averages(ui, ctx, figures, 3, out);
            }); }
        }
        // What lies on the panel comes and goes with it: it is under it as it runs out, and is there again as it rises.
        let on = ((self.risen.get() - 0.55) / 0.45).clamp(0.0, 1.0) * k;
        if on > 0.01 && self.timer.phase != Phase::Running { on_block_if(true, || ui.scope(|ui| {
            ui.multiply_opacity(on);
            // Its buttons grow a little past the page's room as they are pressed.
            ui.set_clip_rect(verdict.expand(8.0).with_min_y(edge));
            if upright {
                self.judge(ui, ctx, verdict, out);
                return;
            }
            kit::place(ui, verdict, Align::Min, |ui| self.verdict(ui, ctx, out));
            if low {
                // Beside the time, two by two.
                let from = room.left() + l.big * 2.35;
                self.averages(ui, ctx, Rect::from_min_max(pos2(from, edge + 4.0), pos2(verdict.right().min(from + 420.0), verdict.top() - 12.0)), 2, out)
            } else {
                self.averages(ui, ctx, Rect::from_min_size(pos2(verdict.left(), verdict.top() - APART - l.figures), vec2(l.wide, l.figures)), 4, out)
            }
        })); }
        let at = self.time(ui, ctx, room, edge, verdict, &l);
        if let Some(p) = self.party { kit::confetti(ui.ctx(), at, p, if phone { 0.7 } else { 1.0 }) }
        // What is said of it, on the line of its verdict: before it where the window stands up, after it else. While a solve
        // runs it is under the time, in the middle.
        let (said, colour) = self.said(ui, ctx);
        let phase = self.timer.phase;
        let ((said, colour), k) = kit::relay(ui.ctx(), egui::Id::unique("timer-said"), said.clone(), (said.clone(), colour), matches!(phase, Phase::Running | Phase::Ready) || self.risen.get() < 0.02);
        let f = self.focus.value.clamp(0.0, 1.0);
        let (size, weight) = (if phone { 17.0 } else { 16.0 }, if upright { 600 } else { 500 });
        // Beside its buttons, it is as large as they leave it.
        let first = !upright && self.shown(&ctx.store).is_none();
        let most = if phase == Phase::Running { room.width() } else if first { l.wide - VERDICT - 16.0 } else if !upright { l.wide - 384.0 } else if self.judged(&ctx.store).is_some() { room.width() - 236.0 } else { room.width() - 56.0 };
        let size = size * (most.max(40.0) / crate::press::width(ui, &said, size, weight).max(1.0)).min(1.0);
        let words = crate::press::galley(ui, said, size, weight, Color::WHITE, room.width());
        let rest = pos2(if upright { verdict.left() } else if first { verdict.left() + VERDICT + 16.0 } else { verdict.right() - words.size().x }, verdict.center().y - words.size().y / 2.0);
        let run = pos2(room.center().x - words.size().x / 2.0, if upright { rest.y } else { at.bottom() + 20.0 });
        let place = rest + (run - rest) * f;
        block::split(&block::painter(ui), |p| { p.galley_with_override_text_color(place, words.clone(), fade(colour(), k).into()); });
    }

    /// The verdict of the last solve at the end of `line`, where the window stands up: +2 and DNF, each put on it and taken
    /// off it, deleting it, the next scramble. Without a solve of this session, the scramble alone.
    fn judge(&self, ui: &mut Ui, ctx: &Ctx, line: Rect, out: &mut Vec<Msg>) {
        let last = self.judged(&ctx.store).filter(|_| self.multi.is_none());
        let key = egui::Id::unique("judge-lit");
        if crate::turn::arrives() || self.risen.get() < 0.1 { ui.data_mut(|d| { d.remove::<Spring>(key); }) }
        let there = last.is_some() as u8 as f32;
        let lit = kit::glide(ui.ctx(), key, there, Some(there), Spring::quick).clamp(0.0, 1.0);
        let mut right = line.right();
        let mut cell = |w: f32| {
            let r = Rect::from_min_max(pos2(right - w, line.top()), pos2(right, line.bottom()));
            right -= w + 8.0;
            r
        };
        let tool = |ui: &mut Ui, r: Rect, glyph: char, tip: &str, a: f32| kit::hint(press(Look::Soft, vec![Bit::Icon(glyph, 19.0, ink2())]).padding(0.0, 0.0).opacity(a).id(("judge", glyph)).show_at(ui, r), t(tip)).clicked();
        if tool(ui, cell(44.0), icon::NEXT, "New scramble", 1.0) { out.push(Msg::Next) }
        let Some(l) = last else { return };
        if tool(ui, cell(44.0), icon::TRASH, "Delete", lit) { out.push(Msg::Delete(l.id)) }
        for (label, p, w) in [("DNF", Penalty::Dnf, 60.0), ("+2", Penalty::Plus2, 52.0)] {
            let on = l.penalty == p;
            let bits = vec![Bit::Text(label.into(), 15.0, 600, if on { on_acc() } else { ink2() })];
            if press(if on { Look::Primary } else { Look::Soft }, bits).padding(0.0, 0.0).opacity(lit).id(("judge", label)).show_at(ui, cell(w)).clicked() { out.push(Msg::Penalty(l.id, if on { Penalty::None } else { p })) }
        }
    }

    /// The round being done: its session, how many attempts it has.
    fn attempts(&self, ctx: &Ctx) -> Option<(i64, usize)> { self.round.filter(|_| Self::comp(ctx)).map(|(s, _)| (s, if Self::of_five(ctx) { 5 } else { 3 })) }

    /// Whether what counts of the event is an average of five.
    fn of_five(ctx: &Ctx) -> bool { qbix_core::puzzles::round_format(&Self::context(ctx).event_id()) == "ao5" }

    /// Follows the last `of` solves: where each one's tab stands from the first. One that comes or goes moves the others to
    /// their places. And the colour, which goes to the one told.
    fn follow_tabs(&self, ui: &Ui, ctx: &Ctx, l: &Rest) {
        // The last there were, whatever the session; a few more than there is room for, which the last of them are told against.
        // A round's own attempts instead, in the order they are made.
        let (of, round, mean_of) = (l.of, self.attempts(ctx), if Self::of_five(ctx) { 5 } else { 3 });
        let list: Vec<&Solve> = match round {
            Some((s, _)) => ctx.store.solves_of(s).take(of).collect(),
            None => ctx.store.solves_in(Self::context(ctx)).rev().filter(|s| s.case_id.is_none()).take(of + 5).collect(),
        };
        // They are read from the left, where the last solves go back from the right.
        let place = |i: usize| if round.is_some() && !l.beside { of - 1 - i } else { i } as f32;
        let row = &mut *self.steps.borrow_mut();
        // Another page, or a window of another shape: they are there at once.
        let shape = (egui::Id::unique("steps-shape"), ui.ctx().viewport_rect().size());
        let fresh = crate::turn::arrives() || ui.data(|d| d.get_temp::<egui::Vec2>(shape.0)) != Some(shape.1);
        if fresh {
            ui.data_mut(|d| { d.insert_temp(shape.0, shape.1); });
            row.clear();
        }
        let (shown, dt) = (&list[..list.len().min(of)], ui.input(|i| i.stable_dt).min(1.0 / 20.0));
        // Those that were not there come from past the end they are nearer to, where all that were are on its other side; else
        // they come in where they are. Those that left go out where they were.
        let first = shown.iter().position(|s| row.iter().any(|w| w.id == s.id && !w.gone)).unwrap_or(shown.len());
        for w in row.iter_mut() { w.gone = !shown.iter().any(|s| s.id == w.id) }
        for (i, s) in shown.iter().enumerate() {
            let to = place(i);
            let j = row.iter().position(|w| w.id == s.id).unwrap_or_else(|| {
                let from = if fresh || row.is_empty() || round.is_some() { to } else if i < first { to - first as f32 } else { to + 1.0 };
                row.push(Step { id: s.id, label: String::new(), change: String::new(), average: String::new(), at: Spring::smooth(from), near: Spring::quick(0.0), gone: false });
                row.len() - 1
            });
            let w = &mut row[j];
            w.label = fmt_solve_of(s);
            w.at.to(to);
            if round.is_some() {
                (w.change, w.average) = (String::new(), String::new());
                continue;
            }
            w.change = s.value().zip(list.get(i + 1).and_then(|b| b.value())).map_or_else(String::new, |(now, was)| qbix_core::time::change(now, was).0.trim_end_matches(" s").to_string());
            // Of its own session, as the panel says it.
            w.average = list.get(i..i + mean_of).filter(|l| l.iter().all(|x| x.session_id == s.session_id)).map_or_else(String::new, |l| {
                let values: Vec<Option<f64>> = l.iter().map(|s| s.value()).collect();
                fmt_time(if mean_of == 5 { qbix_core::time::average_of(&values) } else if values.iter().any(Option::is_none) { None } else { mean(&values) })
            });
        }
        let mut slot = self.slot.get();
        let told = place(shown.iter().position(|s| Some(s.id) == self.picked).unwrap_or(if round.is_some() { shown.len().saturating_sub(1) } else { 0 }));
        if fresh || self.risen.get() < 0.1 { slot.set(told) } else { slot.to(told) }
        let moving = row.iter_mut().fold(slot.step(dt), |moving, w| w.at.step(dt) | w.near.step(dt) | moving);
        self.slot.set(slot);
        if moving { ui.ctx().request_repaint() }
        row.retain(|w| !w.gone);
    }

    /// The last solves' tabs, the newest first: beside the panel from its top down, or over it from its right end back. Each is
    /// a button that has the panel tell its solve; the one it tells opens it whole. Of a round, its attempts, from the first
    /// (without a `mean`).
    fn tabs(&self, ui: &mut Ui, room: Rect, edge: f32, l: &Rest, mean: Option<&str>, k: f32, out: &mut Vec<Msg>) {
        let (gap, pad) = (block::gap(), block::pad(false).x);
        let right = room.right() + pad;
        let place = |at: f32| Rect::from_min_size(if l.beside { pos2(right - l.tab.x, edge + (l.tab.y + gap) * at) } else { pos2(right - l.tab.x - (l.tab.x + gap) * at, edge - gap - l.tab.y) }, l.tab);
        let (tab, slot, last) = (block::tab(), self.slot.get().value, l.of as f32 - 1.0);
        // They go past the page's room, as the panel does.
        ui.set_clip_rect(ui.ctx().viewport_rect());
        let all = ui.painter().clone();
        // The colour's own tab goes over the others, as far from what is left of them as they are from each other.
        let clear = tab.expand(gap - 0.5);
        let round = l.tab.y / 2.0;
        let pebble = |r: Rect, c: Color| {
            if !clear.is_positive() || !clear.intersects(r) { return crate::surface::fill(&all, r, round, c) }
            let clip = all.clip_rect();
            let parts = if l.beside { [clip.with_max_y(clear.top()), clip.with_min_y(clear.bottom())] } else { [clip.with_max_x(clear.left()), clip.with_min_x(clear.right())] };
            for part in parts { if part.intersects(r) { crate::surface::fill(&all.with_clip_rect(part), r, round, c) } }
        };
        // Brighter as they are newer.
        let shade = |at: f32| if mean.is_none() { 0.3 } else { 0.36 - 0.24 * (at / last.max(1.0)).clamp(0.0, 1.0) };
        let row = &mut *self.steps.borrow_mut();
                let size = if l.beside { (l.tab.y * 0.33).clamp(17.0, 34.0) } else if kit::phone() { 16.0 } else { 18.0 };
        let side = if l.beside { round * 0.8 } else { 8.0 };
        // All as large as the longest lets them be.
        let long = row.iter().map(|w| crate::press::width(ui, &w.label, size, 600)).fold(1.0, f32::max);
        let size = size * ((l.tab.x - 2.0 * side - if l.beside { 90.0 } else { 0.0 }) / long).min(1.0);
        let wide = l.beside && l.tab.x > 420.0;
        let named = row.iter().map(|w| crate::press::width(ui, &w.average, size * 0.74, 600)).fold(0.0, f32::max);
        // Those there are not yet keep their places; a round's have their numbers.
        for i in (0..l.of).filter(|i| !row.iter().any(|w| (w.at.target - *i as f32).abs() < 0.5)) {
            let (at, r) = (i as f32, place(i as f32));
            pebble(r, fade(shade_of(0.06), k));
            if mean.is_some() { continue }
            let ink = fade(mix(mix(ground(), on_shade(0.06), 0.4), on_block_if(true, ink3), (1.0 - (slot - at).abs()).clamp(0.0, 1.0)), k);
            let n = if l.beside { i + 1 } else { l.of - i }.to_string();
            if l.beside { crate::press::label_at(&all, pos2(r.left() + side, r.center().y), Align2::LEFT_CENTER, n, size, 600, ink) } else { crate::press::label_at(&all, r.center(), Align2::CENTER_CENTER, n, size, 600, ink) };
        }
        for w in row.iter_mut() {
            let (at, tone) = (w.at.value, shade(w.at.value));
            // One that comes in from past an end is seen as it nears its place.
            let there = (at + 1.0).clamp(0.0, 1.0) * (last + 1.0 - at).clamp(0.0, 1.0) * k;
            let r = place(at);
            let button = ui.interact(r.expand2(if l.beside { vec2(0.0, gap / 2.0) } else { vec2(gap / 2.0, 6.0) }), egui::Id::unique(("last", w.id)), Sense::click());
            let told = (1.0 - (slot - at).abs()).clamp(0.0, 1.0);
            w.near.to((button.hovered() || button.has_focus()) as u8 as f32);
            let near = w.near.value.clamp(0.0, 1.0) * (1.0 - told);
            pebble(r, fade(shade_of(tone + 0.1 * near), there));
            let on = |c: fn() -> Color| mix(on_shade(tone), on_block_if(true, c), told);
            if l.beside {
                crate::press::label_at(&all, pos2(r.left() + side, r.center().y), Align2::LEFT_CENTER, w.label.clone(), size, 600, fade(on(ink), there));
                let (small, soft) = (size * 0.74, |k: f32| fade(mix(mix(shade_of(tone), on_shade(tone), k), on_block_if(true, ink2), told), there));
                let end = pos2(r.right() - pad, r.center().y);
                if mean.is_none() {
                    crate::press::label_at(&all, end, Align2::RIGHT_CENTER, format!("{:.0}", w.at.target + 1.0), small, 500, soft(0.55));
                } else if !wide {
                    crate::press::label_at(&all, end, Align2::RIGHT_CENTER, w.change.clone(), small, 500, soft(0.72));
                } else {
                    // In columns: how far it is from the one before in the middle, the average it made at the end.
                    crate::press::label_at(&all, pos2(r.left() + r.width() * 0.5, r.center().y), Align2::CENTER_CENTER, w.change.clone(), small, 500, soft(0.72));
                    crate::press::label_at(&all, end, Align2::RIGHT_CENTER, w.average.clone(), small, 600, soft(0.9));
                    if let Some(mean) = mean.filter(|_| !w.average.is_empty()) { crate::press::label_at(&all, pos2(end.x - named - small * 0.6, end.y), Align2::RIGHT_CENTER, mean, small * 0.84, 500, soft(0.55)); }
                }
            } else {
                crate::press::label_at(&all, r.center(), Align2::CENTER_CENTER, w.label.clone(), size, 600, fade(on(ink), there));
            }
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &w.label));
            if button.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && k > 0.5 { out.push(Msg::Show(w.id)) }
        }
    }

    /// The averages: of the session, or of the last solves there were; up to the solve picked, as they were then.
    fn numbers(&self, ctx: &Ctx) -> std::rc::Rc<Vec<(String, Option<f64>)>> {
        let (c, store) = (Self::context(ctx), &ctx.store);
        let session = self.current_session(store).filter(|s| self.round.is_some() || store.solves_of(*s).next_back().is_some());
        let picked = self.picked(store).map(|s| (s.id, s.session_id));
        self.numbers.get(ctx, (c.clone(), session, picked.map(|p| p.0)), || {
            // Every solve there was is only summed up: the averages are the last hundred's.
            let (mut last, best_value, mean_value): (Vec<Option<f64>>, _, _) = match session {
                Some(s) => {
                    let values: Vec<Option<f64>> = store.solves_of(s).rev().map(Solve::value).collect();
                    let (b, m) = (best(&values), mean(&values));
                    (values, b, m)
                }
                None => {
                    let class = qbix_core::store::Class::of(c);
                    let all = store.tally(|k| k == class);
                    (store.solves_in(c).rev().filter(|s| s.case_id.is_none()).take(100).map(Solve::value).collect(), all.best(), all.mean())
                }
            };
            if let Some((id, of)) = picked { last = store.solves_in(c).rev().filter(|s| s.case_id.is_none() && s.session_id == of).skip_while(|s| s.id != id).take(100).map(Solve::value).collect() }
            last.truncate(100);
            last.reverse();
            if qbix_core::puzzles::round_format(&c.event_id()) == "ao5" { vec![("Ao5".to_string(), last_average(&last, 5)), ("Ao12".into(), last_average(&last, 12)), (t("Best"), best_value), ("Ao100".into(), last_average(&last, 100))] } else { vec![("Mo3".into(), mo3(&last)), (t("Mean"), mean_value), (t("Best"), best_value)] }
        })
    }

    /// The averages, `per` to a line; pressed, the session opens.
    fn averages(&self, ui: &mut Ui, ctx: &Ctx, rect: Rect, per: usize, out: &mut Vec<Msg>) {
        let mut numbers = (*self.numbers(ctx)).clone();
        // The best comes last, or the least told of them where there is no room for all.
        if numbers.len() == 4 && per != 3 { numbers.swap(2, 3) }
        if per == 3 { numbers.truncate(3) }
        let per = if numbers.len() == 3 { 3 } else { per };
        let r = ui.interact(rect, egui::Id::unique("averages"), Sense::click());
        let r = kit::hint(r.on_hover_cursor(egui::CursorIcon::PointingHand), t("Session"));
        let rows = numbers.len().div_ceil(per);
        let each = vec2(rect.width() / per as f32, rect.height() / rows as f32);
        // All as large as the longest lets them be.
        let size = (rect.height() / rows as f32 * if rows > 1 { 0.46 } else { 0.6 }).min(54.0);
        let long = numbers.iter().map(|(_, v)| crate::press::width(ui, &fmt_time(*v), size, 600)).fold(1.0, f32::max);
        let size = size * ((each.x - 20.0) / long).min(1.0);
        for (i, (label, v)) in numbers.iter().enumerate() {
            // Another figure takes its place once it has gone.
            let v = fmt_time(*v);
            let (v, seen) = kit::relay(ui.ctx(), egui::Id::unique(("average", label)), v.clone(), v.clone(), self.risen.get() < 0.1);
            kit::figure_of(ui, Rect::from_min_size(rect.min + vec2(each.x * (i % per) as f32, each.y * (i / per) as f32), each), label, &v, size, seen);
        }
        if r.clicked() { out.push(Msg::Drawer(Some(Pane::Session))) }
    }

    /// The scramble to show now and how much of it shows, as another one takes its place.
    fn scramble_seen(&self, ui: &Ui, told: Option<&str>) -> (String, f32) {
        let moves = told.unwrap_or(&self.scramble).to_string();
        kit::relay(ui.ctx(), egui::Id::unique("scramble"), moves.clone(), moves, self.chrome() < 0.5)
    }

    /// The scramble, in the `tall` it has over the colour: a new one takes the place of the last at once. It leaves as the
    /// solve is held: from there on, only the time is left to look at.
    fn scrambles(&self, ui: &mut Ui, ctx: &Ctx, tall: f32) {
        // The first one, or another puzzle's, comes in.
        let key = egui::Id::unique("scramble-in");
        let there = !self.scramble.is_empty() as u8 as f32;
        if crate::turn::arrives() { ui.data_mut(|d| { d.remove::<Spring>(key); }) }
        let a = kit::glide(ui.ctx(), key, 0.0, Some(there), Spring::quick).clamp(0.0, 1.0) * self.chrome();
        if self.scramble.is_empty() { return }
        if Self::mode(ctx) == "multi-blind" {
            let n = self.scramble.lines().count();
            ui.spacing_mut().item_spacing.y = 4.0;
            tx(ui, tf("{0} cubes, {0} scrambles", &[&n]), 18.0, 600, fade(ink(), a));
            tx(ui, t("The scrambles are in the session drawer."), 14.0, 400, fade(ink3(), a));
            return;
        }
        // Another one asked for: the first goes, then it comes. After a solve it is there as the page comes back.
        // While the panel tells an older solve, it is that one's, fainter: not the one to do.
        let old = self.picked(&ctx.store).and_then(|s| s.scramble.as_deref()).filter(|s| !s.is_empty());
        let (moves, k) = self.scramble_seen(ui, old);
        let a = a * k * if moves == self.scramble { 1.0 } else { 0.62 };
        // From side to side of the page; the longest ones smaller, and all where they would run into the time.
        let long = moves.len() > 180;
        let most = if ctx.phone { if long { 17.0 } else { 27.0 } } else if long { 26.0 } else if Self::upright(ctx) { 38.0 } else { 32.0 } * Self::grown(ctx);
        let words = kit::moves(ui, &moves, most, vec2(ui.available_width(), tall.max(20.0)));
        let (rect, _) = ui.allocate_exact_size(words.size(), Sense::hover());
        ui.painter().galley_with_override_text_color(rect.min, words, fade(ink2(), a).into());
    }

    /// The verdict of the last solve, while it is the one shown; the next scramble; deleting it.
    fn verdict(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let h = 44.0;
        // Only a solve of this session is judged here, or the one picked: without one the three words wait, faint, as deleting
        // does.
        let last = self.judged(&ctx.store).filter(|_| self.multi.is_none());
        let on = last.map(|l| match l.penalty { Penalty::None => 0.0, Penalty::Plus2 => 1.0, Penalty::Dnf => 2.0 });
        let keys = ["verdict-lit", "verdict-at"].map(egui::Id::unique);
        // What changed while a solve ran is as it is when the colour comes back.
        if crate::turn::arrives() || self.risen.get() < 0.1 { ui.data_mut(|d| for k in keys { d.remove::<Spring>(k); }) }
        let lit = last.is_some() as u8 as f32;
        let lit = kit::glide(ui.ctx(), keys[0], lit, Some(lit), Spring::quick).clamp(0.0, 1.0);
        let at = kit::glide(ui.ctx(), keys[1], on.unwrap_or(0.0), on, Spring::smooth);
        let faint = 0.45 + 0.55 * lit;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            // Before the very first solve, there is nothing to judge: what to do is said there.
            if self.shown(&ctx.store).is_none() && !self.reads(ctx, Self::comp(ctx)) {
                if kit::hint(press(Look::Soft, vec![Bit::Icon(icon::NEXT, 19.0, ink2())]).width(W::Fixed(h)).height(h).padding(0.0, 0.0).show(ui), t("New scramble")).clicked() { out.push(Msg::Next) }
                return;
            }
            let width = (ui.available_width() - 2.0 * (h + 8.0)).min(248.0);
            let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
            crate::shape::pebble(ui.painter(), rect, track());
            let each = (rect.width() - 8.0) / 3.0;
            let cell = |i: f32| Rect::from_min_size(rect.min + vec2(4.0 + each * i, 4.0), vec2(each, h - 8.0));
            crate::shape::pebble(ui.painter(), cell(at), fade(acc(), lit));
            for (i, (label, p)) in [("OK", Penalty::None), ("+2", Penalty::Plus2), ("DNF", Penalty::Dnf)].into_iter().enumerate() {
                let under = (1.0 - (at - i as f32).abs()).clamp(0.0, 1.0) * lit;
                let bits = vec![Bit::Text(label.into(), 15.0, 600, fade(mix(ink3(), on_acc(), under), faint))];
                if press(Look::Tab { on: false }, bits).padding(0.0, 0.0).id(("verdict", i)).show_at(ui, cell(i as f32)).clicked() && let Some(l) = last { out.push(Msg::Penalty(l.id, p)) }
            }
            for (glyph, tip, faint, m) in [(icon::NEXT, "New scramble", 1.0, Some(Msg::Next)), (icon::TRASH, "Delete", faint, last.map(|l| Msg::Delete(l.id)))] {
                let r = press(Look::Soft, vec![Bit::Icon(glyph, 19.0, fade(ink2(), faint))]).width(W::Fixed(h)).height(h).padding(0.0, 0.0).opacity(faint).show(ui);
                if kit::hint(r, t(tip)).clicked() && let Some(m) = m { out.push(m) }
            }
        });
    }

    /// The time: the running time, the inspection's countdown, or the solve told. At rest on the panel, at its left; held, it
    /// goes to the middle of where the panel was, larger, and is there when it starts to run.
    fn time(&self, ui: &mut Ui, ctx: &Ctx, room: Rect, edge: f32, verdict: Rect, l: &Rest) -> Rect {
        let phase = self.timer.phase;
        let running = matches!(phase, Phase::Running | Phase::Holding | Phase::Ready);
        let counted = self.timer.inspection_elapsed(self.now).map(|gone| INSPECTION.as_secs() as i64 - gone.as_secs() as i64);
        let digits = match counted {
            Some(left) => if left > 0 { left.to_string() } else if left > -2 { "+2".into() } else { "DNF".into() },
            None if phase == Phase::Running && ctx.store.settings.hide_running => t("Solving"),
            None if running => fmt_time(Some(self.timer.elapsed(self.now) as f64)),
            None => self.shown(&ctx.store).map_or("0.00".into(), |(l, _)| fmt_solve(l.time_ms, l.penalty)),
        };
        // A time that counts changes where it stands; so does the one it leaves as it stops. Else one goes, then the other comes.
        let counting = running || counted.is_some();
        let was = egui::Id::unique("timer-ran");
        let ran = ui.data(|d| d.get_temp::<bool>(was)).unwrap_or_default();
        let key = if counting { String::new() } else { digits.clone() };
        let (digits, shown) = kit::relay(ui.ctx(), egui::Id::unique("timer-digits"), key, digits.clone(), phase == Phase::Running || ran);
        ui.data_mut(|d| { d.insert_temp(was, phase == Phase::Running); });
        // A record jumps a little as it lands, and settles.
        let pop = self.party.filter(|_| !running).map_or(1.0, |p| 1.0 + 0.08 * (-5.0 * p).exp() * (13.0 * p).cos());
        let f = self.focus.value.clamp(0.0, 1.0);
        let window = ui.ctx().viewport_rect();
        // The countdown changes once a second: its digits keep their own widths.
        let even = if counted.is_some() { 0.0 } else { f };
        let w = kit::digits_width_even(ui, &digits, 100.0, even);
        // At rest it leaves the averages beside it, and the tabs, their room.
        let rests = if l.low { l.big * 2.2 } else { l.wide };
        let most = rests + (room.width() - rests) * f;
        let size = (l.big * (1.0 + (GROWN - 1.0) * f)).min(100.0 * most / w.max(1.0));
        // As tall as the digits: the line's room above and below them is not the time's.
        let s = vec2(w * size / 100.0, size * 0.74);
        // Over the line of its verdict where the window stands up, and there it stays: only its width changes as it runs. Else
        // in the middle of what the averages and the verdict leave it.
        let foot = verdict.top() - 18.0 - s.y;
        let under = verdict.top() - if l.low { 14.0 } else { l.figures + APART };
        let rest = pos2(room.left(), if l.beside { (edge + under - s.y) / 2.0 } else { foot });
        let run = pos2(window.center().x - s.x / 2.0, if l.beside { (edge + room.bottom() - s.y) / 2.0 } else { foot });
        let rect = Rect::from_min_size(rest + (run - rest) * f, s);
        // Held, the time turns red; ready, green; it warns as the inspection ends.
        let warned = counted.is_some_and(|left| left <= 3);
        // On the move, the time is the largest it gets, made smaller: only one that stands has pictures of its size. Not where
        // the pixels are too small to tell: these digits are most of what the picture of all letters holds, once is enough.
        let (most, fine) = (l.big * GROWN, kit::fine(ui.ctx()));
        let from = if f > 0.0 || fine { most } else { size };
        if f == 0.0 && !running { kit::digits_ready(ui, [most, if fine { most } else { l.big }]) }
        kit::digits_from(ui, pos2(rect.left(), rect.center().y), &digits, from, size * pop / from, even, || fade(mix(mix(if warned { warn() } else { ink() }, bad(), self.hold.value), ok(), self.ready.value), shown));
        rect
    }

    /// Under the time: what is said of the last solve, else what to do; while a solve runs, the memorisation or the phases.
    /// And its colour, as it is where it is drawn.
    fn said(&self, ui: &Ui, ctx: &Ctx) -> (String, fn() -> Color) {
        if matches!(self.timer.phase, Phase::Idle | Phase::Stopped) {
            let worth = self.worth(ctx);
            // Beside the panel, its tab says how far it is from the one before. A first one has nothing to be told against: the
            // room is its buttons'.
            let told = !Self::upright(ctx) && self.picked.is_none() && self.record != self.last(&ctx.store).map(|s| s.id) && self.last(&ctx.store).is_some();
            if told { return (String::new(), ink3) }
            if !worth.0.is_empty() || self.last(&ctx.store).is_some() { return (*worth).clone() }
        }
        match (self.memo, Self::mode(ctx) == "blindfolded" && self.timer.phase == Phase::Running) {
            (Some(m), true) => (tf("Memorised in {0}", &[&fmt_time(Some(m as f64))]), acc_ink),
            (None, true) => (t(if kit::touched(ui) { "Tap when memorised" } else { "Any key when memorised" }), ink3),
            _ if self.timer.phase == Phase::Running && !self.splits.is_empty() => (self.splits.iter().enumerate().map(|(i, s)| format!("{} {}", tf("Phase {0}", &[&(i + 1)]), fmt_time(Some(*s as f64)))).collect::<Vec<_>>().join(" · "), ink3),
            _ => (self.hint(ui), ink3),
        }
    }

    fn hint(&self, ui: &Ui) -> String {
        let touched = kit::touched(ui);
        match self.timer.phase {
            Phase::Inspecting if touched => t("Inspection · hold to start"),
            Phase::Inspecting => t("Inspection · hold Space to start"),
            Phase::Idle | Phase::Stopped if self.timer.inspection => t(if touched { "Tap to start the inspection" } else { "Space starts the inspection" }),
            phase => kit::pad_hint(ui, phase),
        }
    }

    /// Multi-Blind: how many cubes there are to solve.
    fn cubes_field(&self, ui: &mut Ui, a: f32, out: &mut Vec<Msg>) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.multiply_opacity(a);
            let mut cubes = self.cubes.clone();
            ui.allocate_ui(vec2(64.0, 40.0), |ui| if kit::field(ui, "2", &mut cubes).changed() { out.push(Msg::Cubes(cubes)) });
            tx1(ui, t("Cubes"), 15.0, 500, ink3());
        });
    }

    /// Multi-Blind, stopped: how many cubes are solved.
    fn multi_ask(&self, ui: &mut Ui, stop: Stop, ctx: &Ctx, out: &mut Vec<Msg>) {
        let attempted = self.scramble.lines().count();
        let ok = self.solved.parse::<usize>().is_ok_and(|s| s <= attempted);
        kit::middle(ui, "multi", |ui| {
            ui.spacing_mut().item_spacing.y = 16.0;
            kit::tx1(ui, fmt_time(Some(stop.ms as f64)), if ctx.phone { 72.0 } else { 120.0 }, 600, ink());
            kit::body(ui, tf("How many of the {0} cubes are solved?", &[&attempted]));
            let save = crate::press::galley(ui, t("Save"), 14.0, 600, ink(), f32::INFINITY).size().x + 44.0;
            ui.allocate_ui(vec2(90.0 + 10.0 + save, 40.0), |ui| kit::row(ui, 10.0, |ui| {
                let mut solved = self.solved.clone();
                let r = ui.allocate_ui(vec2(90.0, 40.0), |ui| kit::field(ui, "0", &mut solved)).inner;
                if r.changed() { out.push(Msg::Solved(solved)) }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && ok { out.push(Msg::SaveMulti) }
                if press(Look::Primary, vec![Bit::Text(t("Save"), 14.0, 600, on_acc())]).padding(22.0, 0.0).enabled(ok).show(ui).clicked() { out.push(Msg::SaveMulti) }
            }));
        });
    }

    /// Fewest Moves: an hour to find the shortest solution, written then counted.
    fn fewest_moves(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let low = Self::low(ctx);
        // On a short phone, its buttons stay over the navigation.
        let gap = if low { 8.0 } else if ctx.phone && ctx.height < 700.0 { 14.0 } else { 24.0 };
        let rule = |ui: &mut Ui| tx(ui, t("One hour to write a solution. Qbix checks that it solves the scramble and counts the moves."), 15.0, 400, ink3());
        let intro = |ui: &mut Ui, clock: String, colour: Color| {
            ui.spacing_mut().item_spacing.y = gap;
            kit::tx1(ui, clock, if ctx.phone || low { 60.0 } else { (ctx.height * 0.16).clamp(72.0, 190.0) }, 600, colour);
            kit::sec(ui, t("Scramble"), None, |ui| {
                let (moves, k) = self.scramble_seen(ui, None);
                let words = kit::moves(ui, &moves, if ctx.phone { 24.0 } else if low { 17.0 } else { 26.0 }, vec2(ui.available_width(), 160.0));
                let (rect, _) = ui.allocate_exact_size(words.size(), Sense::hover());
                ui.painter().galley_with_override_text_color(rect.min, words, fade(ink2(), k).into());
            });
            if !low { rule(ui); }
        };
        match self.fmc {
            None => {
                let told = self.told(ctx);
                let values = &told.values;
                kit::cols(ui, ctx.phone, "fmc", out, |ui, _| intro(ui, "1:00:00".into(), ink()), |ui, out| {
                    ui.spacing_mut().item_spacing.y = gap.max(14.0);
                    kit::sec(ui, t("Your results"), None, |ui| kit::stats(ui, vec![(t("Mean"), fmt_moves(mean_moves(values))), (t("Best"), fmt_moves(best(values))), (t("Attempts"), values.len().to_string())]));
                    kit::row(ui, 8.0, |ui| {
                        if kit::button(Look::Primary, None, t("Start the attempt"), false).show(ui).clicked() { out.push(Msg::StartAttempt) }
                        if kit::button(Look::Soft, Some(icon::NEXT), t("New scramble"), false).show(ui).clicked() { out.push(Msg::Next) }
                    });
                    if low { rule(ui); }
                });
            }
            Some(start) => {
                let left = 3600i64 - (self.now - start).as_secs() as i64;
                let moves = fmc_count(&self.scramble, &self.solution);
                let state: (String, Color) = match moves {
                    Some(n) => (tf("{0} moves · solves the cube", &[&n]), ok()),
                    None if self.solution.trim().is_empty() => (t("Write your solution"), ink3()),
                    None => (t("This does not solve the cube yet"), warn()),
                };
                let clock = format!("{}:{:02}", left.max(0) / 60, left.max(0) % 60);
                kit::cols(ui, ctx.phone, "fmc", out, |ui, _| intro(ui, clock, if left < 300 { warn() } else { ink() }), |ui, out| {
                    kit::sec(ui, t("Your solution"), None, |ui| {
                        ui.spacing_mut().item_spacing.y = 12.0;
                        let mut solution = self.solution.clone();
                        let r = kit::field(ui, "R U R' F…", &mut solution);
                        if r.changed() { out.push(Msg::Solution(solution)) }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { out.push(Msg::Submit) }
                        tx(ui, state.0, 14.0, 500, state.1);
                        kit::row(ui, 8.0, |ui| {
                            if kit::button(Look::Primary, None, t("Submit"), false).enabled(moves.is_some()).show(ui).clicked() { out.push(Msg::Submit) }
                            if kit::button(Look::Danger, None, t("Give up (DNF)"), false).show(ui).clicked() { out.push(Msg::GiveUp) }
                        });
                    });
                });
            }
        }
    }

    fn drawer<'a>(&'a self, ctx: &'a Ctx) -> Drawer<'a, Msg> {
        let session = self.current_session(&ctx.store);
        let n = *self.count.get(ctx, session, || session.map_or(0, |s| ctx.store.solves_of(s).count()));
        if ctx.phone && self.picking {
            let c = Self::context(ctx);
            return Drawer { wide: false, open: self.menu_open, key: "pick".into(), title: t("Puzzle and scramble"), sub: None, back: None, close: Msg::Menu(false), body: piece(move |ui, out| kit::scroll(ui, "pick", |ui| if let Some(next) = picker::menu(ui, c, None) { out.push(Msg::Pick(next)) })) };
        }
        let pane = self.pane;
        let body = piece(move |ui: &mut Ui, out: &mut Vec<Msg>| match pane {
            Pane::Entry => self.entry_view(ui, out),
            Pane::Options => Self::options_view(ui, ctx, out),
            Pane::Cross => kit::scroll(ui, "cross", |ui| egui::Frame::new().inner_margin(egui::Margin { right: kit::bar_room(), ..Default::default() }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 18.0;
                kit::sec(ui, t("Scramble"), None, |ui| tx(ui, self.scramble.clone(), 15.0, 600, ink()));
                self.crosses_view(ui, &self.scramble);
            })).inner,
            Pane::Session => self.session_view(ui, ctx, out),
            Pane::Solves => self.solves_view(ui, ctx, out),
            Pane::Solve(id) => self.solve_view(ui, id, ctx, out),
            Pane::Sessions => self.sessions_view(ui, ctx, out),
        });
        let (title, sub, back): (String, Option<String>, Option<Msg>) = match self.pane {
            Pane::Entry => (t("Enter a time"), None, None),
            Pane::Options => (t("Timer settings"), None, None),
            Pane::Cross => ("XCross".into(), Some(t("White on the bottom, green in front")), None),
            Pane::Session => (session_title(&ctx.store, session), Some(qbix_core::i18n::plural(n, "{0} solve", "{0} solves")), None),
            Pane::Solves => (t("All solves"), Some(format!("{} · {}", Self::context(ctx).label(), self.every(ctx).count)), Some(Msg::Drawer(Some(Pane::Session)))),
            Pane::Solve(id) => (ctx.store.get(id).map_or_else(|| t("Solve"), fmt_solve_of), ctx.store.get(id).map(|s| date::with_time(s.at())), Some(Msg::Drawer(Some(Pane::Solves)))),
            Pane::Sessions => (t("Sessions"), Some(Self::context(ctx).label()), Some(Msg::Drawer(Some(Pane::Session)))),
        };
        Drawer { wide: false, open: self.is_open(), key: format!("{:?}", self.pane), title, sub, back, close: Msg::Drawer(None), body }
    }

    /// The ways to a scramble's cross and one, two and three pairs: each with its slots and its count.
    fn crosses_view(&self, ui: &mut Ui, scramble: &str) {
        let Some(found) = self.crosses.get(scramble) else { return };
        // As many ways as are searched, each with its room from the start: what is found takes it.
        for ((name, n), ways) in [("XCross", 4), ("XXCross", 3), ("XXXCross", 1)].into_iter().zip(found) {
            let (ways, k) = kit::changed(ui.ctx(), egui::Id::unique(("ways", name)), ways.is_some().then(|| scramble.to_string()), ways.clone());
            kit::sec(ui, name, None, |ui| kit::rows(ui, |ui| match ways {
                Some(ways) => {
                    ui.multiply_opacity(k);
                    for (moves, slots) in &ways { kit::alg_line(moves.clone()).sub(format!("{slots} · {}", tf("{0} moves", &[&moves.split_whitespace().count()]))).show(ui); }
                }
                None => for i in 0..n { kit::alg_line(" ").sub(if i == 0 { t("Searching the shortest solutions…") } else { " ".into() }).show(ui); }
            }));
        }
    }

    /// How many phases a solve is timed in: each press before the last ends one.
    fn phases(ctx: &Ctx) -> usize { ctx.store.settings.pref("timer.phases").and_then(|p| p.parse().ok()).unwrap_or(1) }

    /// The timer's settings, chosen where it is used: the phases, the inspection, the time hidden, the hold.
    fn options_view(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let s = &ctx.store.settings;
        kit::scroll(ui, "timer-options", |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            kit::label(ui, t("Phases"));
            let n = Self::phases(ctx);
            let choices = [(t("One phase"), t("The whole solve, one time")), (tf("{0} phases", &[&2]), t("F2L, last layer")), (tf("{0} phases", &[&3]), t("Cross, F2L, last layer")), (tf("{0} phases", &[&4]), t("Cross, F2L, OLL, PLL"))];
            for (i, (title, sub)) in choices.into_iter().enumerate() {
                if kit::option(ui, title, sub, n == i + 1) { out.push(Msg::Phases(i as u8 + 1)) }
            }
            ui.add_space(12.0);
            kit::label(ui, t("Solve"));
            if kit::option(ui, t("WCA inspection"), t("15 s, +2 after 15 s, DNF after 17 s, beeps at 8 and 12 s"), s.inspection) { out.push(Msg::Inspection) }
            if kit::option(ui, t("Hide the time while solving"), t("The time shows once the solve is over"), s.hide_running) { out.push(Msg::HideRunning) }
            ui.add_space(12.0);
            kit::label(ui, t("Hold before start"));
            let holds = [0u64, 150, 300, 550];
            let items: Vec<(String, bool)> = holds.iter().map(|ms| (if *ms == 0 { "0".to_string() } else { format!("{:.2}", *ms as f64 / 1000.0) }, s.hold_ms == *ms)).collect();
            if let Some(i) = kit::segments(ui, &items) { out.push(Msg::Hold(holds[i])) }
        });
    }

    /// A time typed instead of timed: it joins the session with the scramble shown.
    fn entry_view(&self, ui: &mut Ui, out: &mut Vec<Msg>) {
        let ok = parse_typed(&self.typed).is_some();
        ui.spacing_mut().item_spacing.y = 10.0;
        let mut typed = self.typed.clone();
        let r = kit::big_field(ui, "12.34", &mut typed, 26.0);
        if r.changed() { out.push(Msg::Typed(typed)) }
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && ok { out.push(Msg::SaveTyped) }
        kit::small(ui, t("Accepted: 12.34, 1:02.30, 12.34+ for a +2, DNF."));
        if press(Look::Primary, vec![Bit::Text(t("Add to session"), 14.0, 600, on_acc())]).enabled(ok).show(ui).clicked() { out.push(Msg::SaveTyped) }
        ui.add_space(12.0);
        kit::label(ui, t("Scramble for this solve"));
        tx(ui, self.scramble.clone(), 15.0, 500, ink2());
    }

    fn session_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let told = self.told(ctx);
        let Told { values, ao5, trend, solves } = &*told;
        let n = values.len();
        let best_value = best(values);
        ui.spacing_mut().item_spacing.y = 18.0;
        let three: Vec<(&str, Option<f64>)> = if qbix_core::puzzles::round_format(&Self::context(ctx).event_id()) == "ao5" { vec![("Ao50", last_average(values, 50)), ("Ao100", last_average(values, 100)), ("Mean", mean(values))] } else { vec![("Best", best_value), ("Mean", mean(values))] };
        let mut three: Vec<(String, String)> = three.into_iter().map(|(label, v)| (t(label), fmt_time(v))).collect();
        if three.len() < 3 { three.push((t("Solves"), n.to_string())) }
        kit::stats(ui, three);
        let trend = |ui: &mut Ui, h: f32| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                kit::label(ui, t("Trend"));
                if n >= 2 {
                    crate::charts::trend(ui, trend, false, h, |i| fmt_time(values[i]));
                } else {
                    ui.allocate_ui(vec2(ui.available_width(), h), |ui| kit::middle(ui, "no-trend", |ui| ui.vertical_centered(|ui| kit::small(ui, t("Two solves draw a trend")))));
                }
            });
        };
        let soft = |g, label: String, w: f32| press(Look::Soft, vec![Bit::Icon(g, 16.0, ink()), Bit::Text(label, 14.0, 600, ink())]).width(w).spacing(8.0).padding(12.0, 0.0);
        let sessions = |ui: &mut Ui, w: f32, out: &mut Vec<Msg>| if soft(icon::LAYERS, t("Sessions"), w).show(ui).clicked() { out.push(Msg::Drawer(Some(Pane::Sessions))) };
        let all = |ui: &mut Ui, w: f32, out: &mut Vec<Msg>| if soft(icon::LIST, t("All solves"), w).show(ui).clicked() { out.push(Msg::Drawer(Some(Pane::Solves))) };
        let list = |ui: &mut Ui, out: &mut Vec<Msg>| {
            if Self::mode(ctx) == "multi-blind" {
                kit::scroll(ui, "multi-scrambles", |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for (i, l) in self.scramble.lines().enumerate() {
                        ui.horizontal(|ui| {
                            ui.allocate_ui(vec2(26.0, 18.0), |ui| tx1(ui, format!("{}", i + 1), 13.5, 600, ink3()));
                            tx(ui, l.to_string(), 13.5, 500, ink2());
                        });
                    }
                });
            } else if solves.is_empty() {
                kit::small(ui, t("No times yet"));
            } else {
                kit::scroll(ui, "session-solves", |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    egui::Frame::new().inner_margin(egui::Margin { right: kit::bar_room(), ..Default::default() }).show(ui, |ui| {
                        for (i, s) in solves.iter().take(200) {
                            let colour = match s.penalty {
                                Penalty::Dnf => bad(),
                                _ if s.value() == best_value => ok(),
                                _ => ink(),
                            };
                            if solve_row(ui, *i, s, colour, ao5[*i], false, 32.0) { out.push(Msg::Drawer(Some(Pane::Solve(s.id)))) }
                        }
                    });
                });
            }
        };
        if Self::low(ctx) {
            // A phone on its side: the times beside the rest, which would leave them no room above it.
            ui.columns(2, |cols| {
                cols[0].spacing_mut().item_spacing.y = 8.0;
                list(&mut cols[0], out);
                let ui = &mut cols[1];
                ui.spacing_mut().item_spacing.y = 8.0;
                let (w, h) = (ui.available_width(), (ui.available_height() - 124.0).clamp(40.0, 96.0));
                trend(ui, h);
                sessions(ui, w, out);
                all(ui, w, out);
            });
            return;
        }
        kit::with_foot(
            ui,
            "session-foot",
            18.0,
            out,
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 18.0;
                trend(ui, 96.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    // Half the width each, or what the longer one needs to be written in full.
                    let (room, need) = (ui.available_width() - 8.0, |s: &str| crate::press::width(ui, &t(s), 14.0, 600) + 16.0 + 8.0 + 24.0);
                    let w = (room / 2.0).max(need("Sessions")).min(room - need("All solves"));
                    sessions(ui, w, out);
                    all(ui, room - w, out);
                });
            },
            list,
        );
    }

    fn solves_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let listed = self.every(ctx);
        if listed.solves.is_empty() {
            kit::middle(ui, "no-solves", |ui| kit::empty(ui, t("No times yet"), t("Your solves will be listed here.")));
            return;
        }
        kit::scroll(ui, "all-solves", |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::Frame::new().inner_margin(egui::Margin { right: 12, ..Default::default() }).show(ui, |ui| {
                for (i, s, ao5) in &listed.solves {
                    let colour = match s.penalty {
                        Penalty::Dnf => bad(),
                        Penalty::Plus2 => warn(),
                        _ => ink(),
                    };
                    if solve_row(ui, *i, s, colour, *ao5, s.comment.is_some(), 36.0) { out.push(Msg::Drawer(Some(Pane::Solve(s.id)))) }
                }
            });
        });
    }

    /// The solve `id`, or that one just deleted: its drawer still says it as it leaves.
    pub fn open_solve<'a>(&'a self, ctx: &'a Ctx, id: i64) -> Option<&'a Solve> { ctx.store.get(id).or(self.removed.as_ref().filter(|s| s.id == id)) }

    /// A solve's detail: its verdict, what was measured, its scramble, a comment, sharing, deleting. The statistics
    /// show it too.
    pub fn solve_view(&self, ui: &mut Ui, id: i64, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(s) = self.open_solve(ctx, id) else {
            kit::small(ui, t("This solve was deleted."));
            return;
        };
        let comment = self.comment.as_ref().filter(|c| c.0 == id).map_or_else(|| s.comment.clone().unwrap_or_default(), |c| c.1.clone());
        let editing = self.comment.as_ref().is_some_and(|c| c.0 == id);
        let mut details: Vec<String> = vec![];
        if let Some(m) = s.memo_ms { details.push(tf("Memorisation {0} · execution {1}", &[&fmt_time(Some(m as f64)), &fmt_time(Some(s.time_ms.saturating_sub(m) as f64))])) }
        if let Some(m) = s.moves { details.push(tf("{0} moves", &[&m])) }
        if let (Some(a), Some(b)) = (s.cubes_solved, s.cubes_attempted) { details.push(tf("{0} of {1} cubes solved", &[&a, &b])) }
        if let Some(sp) = &s.splits {
            let mut last = 0;
            let phases: Vec<String> = sp.iter().chain(std::iter::once(&s.time_ms)).enumerate().map(|(i, end)| {
                let d = end.saturating_sub(last);
                last = *end;
                format!("{} {}", tf("Phase {0}", &[&(i + 1)]), fmt_time(Some(d as f64)))
            }).collect();
            details.push(phases.join(" · "));
        }
        if let Some(sol) = &s.solution {
            let turns = qbix_core::analysis::read(sol);
            let steps = turns.as_ref().and_then(|tr| qbix_core::analysis::cfop(s.scramble.as_deref().unwrap_or(""), tr));
            match steps {
                Some(st) => details.push(st.iter().map(|x| format!("{} {}", t(&x.name), fmt_time(x.ms.map(|m| m as f64)))).collect::<Vec<_>>().join(" · ")),
                None => details.push(sol.split_whitespace().map(|w| w.split('@').next().unwrap_or("")).collect::<Vec<_>>().join(" ")),
            }
        }
        kit::with_foot(
            ui,
            "solve-foot",
            22.0,
                out,
            |ui, out| {
                if kit::button(Look::Danger, Some(icon::TRASH), t("Delete solve"), false).width(W::Fill).show(ui).clicked() { out.push(Msg::Delete(id)) }
            },
            |ui, out| {
                // The ways to the cross and its pairs make it scroll: room is left for the bar.
                let crossed = s.scramble.is_some() && self.crossed == s.scramble;
                kit::scroll(ui, "solve", |ui| egui::Frame::new().inner_margin(egui::Margin { right: if crossed { 10 } else { 0 }, ..Default::default() }).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 22.0;
                    let verdicts = [("OK", Penalty::None), ("+2", Penalty::Plus2), ("DNF", Penalty::Dnf)];
                    if let Some(i) = kit::segments(ui, &verdicts.map(|(name, p)| (name.to_string(), p == s.penalty))) { out.push(Msg::Penalty(id, verdicts[i].1)) }
                    if !details.is_empty() {
                        kit::column(ui, 6.0, |ui| for d in details { kit::small(ui, d); });
                    }
                    kit::sec(ui, t("Scramble"), None, |ui| tx(ui, s.scramble.clone().unwrap_or_default(), 15.0, 600, ink()));
                    if let Some(scramble) = s.scramble.as_ref().filter(|x| steps::crossable(&Context::new(&s.puzzle_id, &s.solve_mode, &s.scramble_type), x)) {
                        if crossed {
                            kit::small(ui, t("White on the bottom, green in front"));
                            self.crosses_view(ui, scramble);
                        } else {
                            kit::sec(ui, "XCross", None, |ui| if kit::button(Look::Soft, Some(icon::EYE), t("Show the shortest solutions"), true).show(ui).clicked() { out.push(Msg::Cross(scramble.clone())) });
                        }
                    }
                    kit::sec(ui, t("Comment"), None, |ui| {
                        // Beside the field from the start: what is under does not move as one begins to write.
                        kit::row(ui, 8.0, |ui| {
                            let mut text = comment.clone();
                            let r = beside(ui, t("Save"), |ui| kit::field(ui, &t("Add a comment"), &mut text));
                            if r.changed() { out.push(Msg::Comment(id, text)) }
                            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { out.push(Msg::SaveComment) }
                            if kit::button(Look::Soft, None, t("Save"), false).enabled(editing).show(ui).clicked() { out.push(Msg::SaveComment) }
                        });
                    });
                    kit::sec(ui, t("Share"), None, |ui| {
                        kit::rows(ui, |ui| {
                            let share = s.server_id.filter(|_| ctx.store.signed_in());
                            kit::line(t("Public link")).sub(if ctx.store.signed_in() { t("Copies a link anyone can open") } else { t("Sign in to share a solve") }).right(|ui| if kit::button(Look::Soft, Some(icon::SHARE), t("Copy"), true).enabled(share.is_some()).show(ui).clicked() && let Some(server) = share { out.push(Msg::Share(server)) }).show(ui);
                        });
                    });
                }));
            },
        );
    }

    fn sessions_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let c = Self::context(ctx);
        let current = self.current_session(&ctx.store);
        let sessions = self.listed.get(ctx, c.clone(), || {
            let by = ctx.store.by_session();
            ctx.store.sessions_of("playground", c).rev().map(|s| {
                let (all, first) = by.get(&s.id).copied().unwrap_or((Default::default(), s.created_at.0));
                (s.id, title_of(s, first), format!("{} · {} {} · {} {}", qbix_core::i18n::plural(all.count, "{0} solve", "{0} solves"), t("best"), fmt_time(all.best()), t("mean"), fmt_time(all.mean())))
            }).collect()
        });
        let name = self.name.clone().unwrap_or_else(|| current.and_then(|id| ctx.store.session_row(id)).and_then(|s| s.name.clone()).unwrap_or_default());
        ui.spacing_mut().item_spacing.y = 20.0;
        kit::sec(ui, t("Name of this session"), None, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let mut text = name.clone();
                let r = beside(ui, t("Rename"), |ui| kit::field(ui, &t("Session name"), &mut text));
                if r.changed() { out.push(Msg::Rename(text)) }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { out.push(Msg::SaveName) }
                if kit::button(Look::Soft, None, t("Rename"), false).enabled(self.name.is_some()).show(ui).clicked() { out.push(Msg::SaveName) }
            });
        });
        kit::with_foot(
            ui,
            "sessions-foot",
            20.0,
                out,
            |ui, out| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if kit::button(Look::Danger, Some(icon::TRASH), t("Delete"), false).enabled(current.is_some()).show(ui).clicked() && let Some(id) = current { out.push(Msg::DeleteSession(id)) }
                    if kit::button(Look::Soft, Some(icon::PLUS), t("New session"), false).width(W::Fill).show(ui).clicked() { out.push(Msg::NewSession) }
                });
            },
            |ui, out| {
                kit::scroll(ui, "sessions", |ui| {
                    egui::Frame::new().inner_margin(egui::Margin { right: kit::bar_room(), ..Default::default() }).show(ui, |ui| {
                        kit::rows(ui, |ui| {
                            for (id, title, sub) in sessions.iter() {
                                let on = Some(*id) == current;
                                let mut line = kit::line(title.clone()).sub(sub.clone());
                                if on { line = line.right(|ui| { kit::icon_label(ui, icon::CHECK, 15.0, ink()); }) } else { line = line.on(true) }
                                if line.show(ui) { out.push(Msg::Switch(*id)) }
                            }
                        });
                    });
                });
            },
        );
    }
}

/// A session's name: its own, or its first day.
pub fn session_title(store: &Store, id: Option<i64>) -> String {
    let Some(s) = id.and_then(|id| store.session_row(id)) else { return t("Session") };
    title_of(s, store.solves_of(s.id).next().map_or(s.created_at.0, Solve::at))
}

fn title_of(s: &qbix_core::store::Session, first: i64) -> String { s.name.clone().unwrap_or_else(|| tf("Session of {0}", &[&date::short(first)])) }

/// A solve's result as shown: its time, its moves (Fewest Moves), its cubes (Multi-Blind).
pub fn fmt_solve_of(s: &Solve) -> String {
    match s.solve_mode.as_str() {
        "fewest-moves" if s.penalty != Penalty::Dnf => s.moves.map_or_else(|| "DNF".into(), |m| m.to_string()),
        "multi-blind" if s.penalty != Penalty::Dnf => match (s.cubes_solved, s.cubes_attempted) {
            (Some(a), Some(b)) if s.value().is_some() => format!("{a}/{b} {}", fmt_time(Some(s.time_ms as f64))),
            _ => "DNF".into(),
        },
        _ => fmt_solve(s.time_ms, s.penalty),
    }
}

/// Draws `f` (a field) in the room a button named `label` leaves it on its line.
fn beside<R>(ui: &mut Ui, label: String, f: impl FnOnce(&mut Ui) -> R) -> R {
    let button = crate::press::galley(ui, label, 14.0, 600, ink(), f32::INFINITY).size().x + 32.0;
    let w = ui.available_width() - button - ui.spacing().item_spacing.x;
    ui.allocate_ui(vec2(w, 40.0), f).inner
}

/// A solve in a list, a card: its number, its time (with a mark when it has a comment), the average of five ending there.
fn solve_row(ui: &mut Ui, i: usize, s: &Solve, colour: Color, ao5: Option<f64>, commented: bool, number: f32) -> bool {
    // Out of sight, it only keeps its place.
    let size = vec2(ui.available_width(), 44.0);
    if !ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, size)) {
        ui.allocate_exact_size(size, Sense::hover());
        ui.add_space(6.0);
        return false;
    }
    let mut bits = vec![Bit::Paint(vec2(number, 16.0), Box::new({
        let n = format!("{}", i + 1);
        move |p: &egui::Painter, r: Rect| { crate::press::label_at(p, r.left_center(), Align2::LEFT_CENTER, n, 13.0, 400, ink3()); }
    })), Bit::Text(fmt_solve_of(s), 15.0, 500, colour)];
    if commented { bits.push(Bit::Icon(icon::PENCIL, 13.0, ink3())) }
    bits.extend([Bit::Fill, Bit::Text(fmt_time(ao5), 14.0, 400, ink3()), Bit::Icon(icon::CHEVRON_RIGHT, 14.0, ink3())]);
    let pressed = press(Look::Chip { on: false }, bits).width(W::Fill).height(44.0).padding(14.0, 0.0).spacing(8.0).id(("solve", s.id)).show(ui).clicked();
    ui.add_space(6.0);
    pressed
}

fn fmt_moves(v: Option<f64>) -> String { v.map_or("–".into(), |m| format!("{:.2}", m / 1000.0).trim_end_matches('0').trim_end_matches('.').to_string()) }

fn mean_moves(values: &[Option<f64>]) -> Option<f64> { mean(values) }

/// The mean of the last three (Fewest Moves, the big cubes).
fn mo3(values: &[Option<f64>]) -> Option<f64> {
    if values.len() < 3 { return None }
    let last = &values[values.len() - 3..];
    if last.iter().any(Option::is_none) { return None }
    Some(last.iter().flatten().sum::<f64>() / 3.0)
}

/// The move count of a Fewest Moves solution, when it solves the scramble (rotations do not count).
pub fn fmc_count(scramble: &str, solution: &str) -> Option<usize> {
    let solution = qbix_core::alg::expand(solution);
    if solution.is_empty() || solution.len() > 400 { return None }
    let mut cube = qbix_core::cube::Cube::solved(3);
    if !cube.apply(scramble) || !cube.apply(&solution) { return None }
    let upright = qbix_core::alg::upright(&cube)?;
    cube.apply(&upright);
    cube.is_solved().then(|| solution.split_whitespace().filter(|m| !m.starts_with(['x', 'y', 'z'])).count())
}

/// Whether these turns, made on a smart cube, solve the scramble.
fn solves(scramble: &str, turns: &[(String, i64)]) -> bool {
    let mut cube = qbix_core::cube::Cube::solved(3);
    cube.apply(scramble);
    if let Some(r) = qbix_core::alg::upright(&cube) { cube.apply(&r); }
    turns.iter().all(|t| cube.apply(&t.0)) && cube.is_solved()
}

/// A solve typed by hand (src/client/lib/format.ts): a time, "12.34+" for one with a +2, "DNF" or "DNF(12.34)".
pub fn parse_typed(s: &str) -> Option<(u64, Penalty)> {
    let s = s.trim().to_lowercase();
    if let Some(dnf) = s.strip_prefix("dnf") {
        let ms = if dnf.is_empty() { 0 } else { parse_time(dnf.strip_prefix('(')?.strip_suffix(')')?)? };
        return Some((ms, Penalty::Dnf));
    }
    match s.strip_suffix('+') {
        Some(rest) => Some((parse_time(rest)?, Penalty::Plus2)),
        None => Some((parse_time(&s)?, Penalty::None)),
    }
}

/// "12.34" or "12,34", "1:02.3", "1:02:03.4"; more than two digits alone are read as competition timers are typed: "1234"
/// is 12.34 and "12345" is 1:23.45.
fn parse_time(s: &str) -> Option<u64> {
    let s = s.trim().replace(',', ".");
    let number = |s: &str| if s.len() < 10 && s.bytes().all(|b| b.is_ascii_digit()) { s.parse::<u64>().ok() } else { None };
    let hundredths = if s.len() > 2 && let Some(n) = number(&s) {
        (n / 1_000_000 * 3600 + n / 10_000 % 100 * 60 + n / 100 % 100) * 100 + n % 100
    } else {
        let (whole, fraction) = s.split_once('.').unwrap_or((&s, ""));
        let (before, seconds) = whole.rsplit_once(':').map_or((None, whole), |(b, s)| (Some(b), s));
        let (hours, minutes) = before.map_or(("0", "0"), |b| b.split_once(':').unwrap_or(("0", b)));
        let seconds = if seconds.is_empty() && !fraction.is_empty() { 0 } else { number(seconds)? };
        let fraction = if fraction.is_empty() { 0 } else { number(&format!("{fraction}0"))? / 10u64.pow(fraction.len() as u32 - 1) };
        (number(hours)? * 3600 + number(minutes)? * 60 + seconds) * 100 + fraction
    };
    (hundredths > 0 && hundredths < 24 * 360_000).then_some(hundredths * 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_typed_times_and_counts_solutions() {
        assert_eq!(parse_typed("12.34"), Some((12_340, Penalty::None)));
        assert_eq!(parse_typed("1:02.3"), Some((62_300, Penalty::None)));
        assert_eq!(parse_typed("1234"), Some((12_340, Penalty::None)));
        assert_eq!(parse_typed("9.99+"), Some((9_990, Penalty::Plus2)));
        assert_eq!(parse_typed("dnf"), Some((0, Penalty::Dnf)));
        assert_eq!(parse_typed("12,34"), Some((12_340, Penalty::None)));
        assert_eq!(parse_typed("9.8765"), Some((9_870, Penalty::None)));
        assert_eq!(parse_typed(".5"), Some((500, Penalty::None)));
        assert_eq!(parse_typed("12"), Some((12_000, Penalty::None)));
        assert_eq!(parse_typed("12345"), Some((83_450, Penalty::None)));
        assert_eq!(parse_typed("1:02:03.4+"), Some((3_723_400, Penalty::Plus2)));
        assert_eq!(parse_typed("DNF(12.34)"), Some((12_340, Penalty::Dnf)));
        for wrong in ["", "0", "0.00", ".", "1:", ":5", "12.3.4", "abc", "-5", "99999999999", "+", "12+3", "12++", "dnf(", "dnf()", "dnf12", "1e3"] { assert_eq!(parse_typed(wrong), None, "{wrong}") }
        assert_eq!(fmc_count("R U", "U' R'"), Some(2));
        assert_eq!(fmc_count("R U", "U R"), None);
    }

    /// The page on a store kept in memory, and the moment its story begins.
    fn page() -> (Page, Ctx, Instant) {
        let ctx = Ctx::new(Store::memory());
        let (page, _) = Page::new(&ctx);
        (page, ctx, Instant::now() - Duration::from_secs(600))
    }

    /// Does `f` as of `ms` after the story began.
    fn at<R>(t0: Instant, ms: u64, f: impl FnOnce() -> R) -> R { qbix_core::clock::at(t0 + Duration::from_millis(ms), f) }

    fn key(p: &mut Page, ctx: &mut Ctx, key: Key, down: bool) {
        let _ = p.key(if down { keyboard::Event::KeyPressed { key, modifiers: Default::default(), repeat: false } } else { keyboard::Event::KeyReleased { key } }, ctx);
    }

    /// A solve timed at the keyboard, its hold begun at `from`: `ms` long.
    fn timed(p: &mut Page, ctx: &mut Ctx, t0: Instant, from: u64, ms: u64) {
        at(t0, from, || key(p, ctx, Key::Named(Named::Space), true));
        at(t0, from + 400, || key(p, ctx, Key::Named(Named::Space), false));
        at(t0, from + 400 + ms, || key(p, ctx, Key::Named(Named::Space), true));
        at(t0, from + 450 + ms, || key(p, ctx, Key::Named(Named::Space), false));
    }

    /// A turn of the connected cube, made at `made` by its clock, heard at `heard`.
    fn turned(p: &mut Page, ctx: &mut Ctx, t0: Instant, turn: &str, made: u64, heard: u64) -> bool {
        ctx.smart.cube.get_or_insert_with(|| qbix_core::cube::Cube::solved(3)).apply(turn);
        let task = at(t0, heard, || p.smart_turn(turn, made as i64, ctx));
        !task.0.is_empty()
    }

    #[test]
    fn a_smart_solve_has_the_cube_s_time_and_the_next_scramble() {
        let (mut p, mut ctx, t0) = page();
        p.scramble = "R U".into();
        for (i, m) in ["R", "U"].iter().enumerate() { assert!(!turned(&mut p, &mut ctx, t0, m, i as u64 * 200, i as u64 * 200)) }
        assert!(!turned(&mut p, &mut ctx, t0, "U'", 5_000, 5_000));
        assert!(p.running());
        assert!(turned(&mut p, &mut ctx, t0, "R'", 15_000, 15_040), "another scramble is asked for");
        let s = ctx.store.solves.last().unwrap();
        assert_eq!((s.time_ms, s.solution.as_deref()), (10_000, Some("U'@0 R'@10000")), "what the radio took is not the solve's");
    }

    #[test]
    fn a_smart_solve_given_up_is_not_a_time() {
        for (turns, penalty) in [(&["B'"][..], Penalty::Dnf), (&["B'", "F2", "U'"][..], Penalty::Plus2), (&["B'", "F2", "U'", "R"][..], Penalty::None)] {
            let (mut p, mut ctx, t0) = page();
            p.scramble = "R' U F2 B".into();
            for m in ["R'", "U", "F2", "B"] { turned(&mut p, &mut ctx, t0, m, 0, 0); }
            for (i, m) in turns.iter().enumerate() { turned(&mut p, &mut ctx, t0, m, 1_000 * (i as u64 + 1), 1_000 * (i as u64 + 1)); }
            if p.running() { at(t0, 6_000, || key(&mut p, &mut ctx, Key::Named(Named::Space), true)); }
            assert_eq!(ctx.store.solves.last().map(|s| s.penalty), Some(penalty), "{turns:?}");
        }
    }

    #[test]
    fn a_smart_cube_stops_a_solve_begun_by_hand() {
        let (mut p, mut ctx, t0) = page();
        p.scramble = "R U".into();
        for m in ["R", "U"] { turned(&mut p, &mut ctx, t0, m, 0, 0); }
        at(t0, 1_000, || key(&mut p, &mut ctx, Key::Named(Named::Space), true));
        at(t0, 1_400, || key(&mut p, &mut ctx, Key::Named(Named::Space), false));
        for (m, t) in [("U'", 2_000), ("R'", 9_400)] { turned(&mut p, &mut ctx, t0, m, 1_700_000_000_000 + t, t); }
        assert_eq!(ctx.store.solves.last().map(|s| s.time_ms), Some(8_000), "timed from the hand's start");
    }

    #[test]
    fn a_smart_solve_starts_in_an_inspection() {
        let (mut p, mut ctx, t0) = page();
        ctx.store.settings.inspection = true;
        p.timer.inspection = true;
        p.scramble = "R".into();
        turned(&mut p, &mut ctx, t0, "R", 0, 0);
        at(t0, 1_000, || key(&mut p, &mut ctx, Key::Named(Named::Space), true));
        turned(&mut p, &mut ctx, t0, "U", 17_000, 17_000);
        assert!(p.running());
        turned(&mut p, &mut ctx, t0, "U'", 18_000, 18_000);
        turned(&mut p, &mut ctx, t0, "R'", 20_000, 20_000);
        assert_eq!(ctx.store.solves.last().map(|s| (s.time_ms, s.penalty)), Some((3_000, Penalty::Plus2)));
    }

    #[test]
    fn another_scramble_waits_for_the_cube_again() {
        let (mut p, mut ctx, t0) = page();
        p.scramble = "R U".into();
        for m in ["R", "U"] { turned(&mut p, &mut ctx, t0, m, 0, 0); }
        // Another one asked for: the turns that make it start nothing.
        let _ = p.update(Msg::Next, &mut ctx);
        p.scramble = "F D".into();
        turned(&mut p, &mut ctx, t0, "F", 1_000, 1_000);
        assert!(!p.running());
        // Nor does a cube turned before its scramble came.
        p.scramble.clear();
        ctx.smart.cube = Some(qbix_core::cube::Cube::solved(3));
        turned(&mut p, &mut ctx, t0, "F", 2_000, 2_000);
        assert!(!p.running());
    }

    #[test]
    fn a_solution_cut_by_the_radio_is_not_kept() {
        let (mut p, mut ctx, t0) = page();
        p.scramble = "R U F".into();
        for m in ["R", "U", "F"] { turned(&mut p, &mut ctx, t0, m, 0, 0); }
        turned(&mut p, &mut ctx, t0, "F'", 1_000, 1_000);
        // Out of reach, then back, a turn later.
        ctx.smart.cube.as_mut().unwrap().apply("U'");
        turned(&mut p, &mut ctx, t0, "R'", 9_000, 9_000);
        assert_eq!(ctx.store.solves.last().map(|s| (s.time_ms, s.solution.clone())), Some((8_000, None)));
    }

    #[test]
    fn a_smart_cube_leaves_a_multi_blind_attempt_alone() {
        let (mut p, mut ctx, t0) = page();
        ctx.store.settings.context = Context::new("333", "multi-blind", "normal");
        p.scramble = "R\nU".into();
        at(t0, 0, || key(&mut p, &mut ctx, Key::Named(Named::Space), true));
        at(t0, 400, || key(&mut p, &mut ctx, Key::Named(Named::Space), false));
        for m in ["R", "R'"] { turned(&mut p, &mut ctx, t0, m, 2_000, 2_000); }
        assert!(p.running() && ctx.store.solves.is_empty(), "the first of its cubes is not its end");
    }

    fn of_session(ctx: &Ctx) -> Vec<(Option<String>, String)> { ctx.store.solves.iter().map(|s| s.session_id.and_then(|id| ctx.store.session_row(id)).map(|s| (s.name.clone(), s.puzzle_id.to_string())).unwrap_or_default()).collect() }

    #[test]
    fn a_round_leaves_the_practice_as_it_was() {
        for before in [false, true] {
            let (mut p, mut ctx, t0) = page();
            if before { timed(&mut p, &mut ctx, t0, 0, 9_000) }
            let practice = p.current_session(&ctx.store);
            let _ = p.update(Msg::Comp(true), &mut ctx);
            // Nothing is timed on the page that offers a round, nor on its result.
            timed(&mut p, &mut ctx, t0, 20_000, 1_000);
            assert_eq!(ctx.store.solves.len(), before as usize);
            for _ in 0..2 {
                let _ = p.update(Msg::StartRound, &mut ctx);
                for i in 0..7 {
                    at(t0, 40_000 + i * 20_000, || key(&mut p, &mut ctx, Key::Named(Named::Space), true));
                    at(t0, 40_100 + i * 20_000, || key(&mut p, &mut ctx, Key::Named(Named::Space), false));
                    timed(&mut p, &mut ctx, t0, 41_000 + i * 20_000, 8_000);
                }
            }
            assert_eq!(ctx.store.solves.len(), 10 + before as usize, "five attempts a round");
            let _ = p.update(Msg::Comp(false), &mut ctx);
            assert_eq!(p.current_session(&ctx.store), practice);
            assert!(!p.timer.inspection);
        }
    }

    #[test]
    fn a_round_left_for_another_puzzle_is_over() {
        let (mut p, mut ctx, t0) = page();
        timed(&mut p, &mut ctx, t0, 0, 9_000);
        let practice = p.current_session(&ctx.store);
        let _ = p.update(Msg::Comp(true), &mut ctx);
        let _ = p.update(Msg::StartRound, &mut ctx);
        let _ = p.update(Msg::Pick(Context::new("444", "standard", "normal")), &mut ctx);
        assert!(p.round.is_none());
        let _ = p.update(Msg::Comp(false), &mut ctx);
        timed(&mut p, &mut ctx, t0, 20_000, 9_000);
        assert_eq!(of_session(&ctx).last().unwrap().1, "444", "a puzzle's solves are in its own sessions");
        let _ = p.update(Msg::Pick(Context::default()), &mut ctx);
        assert_eq!(p.current_session(&ctx.store), practice);
        // Its session deleted, or another begun: the round goes with it.
        for leave in [Msg::NewSession, Msg::DeleteSession(0)] {
            let _ = p.update(Msg::Comp(true), &mut ctx);
            let _ = p.update(Msg::StartRound, &mut ctx);
            let leave = if let Msg::DeleteSession(_) = leave { Msg::DeleteSession(p.round.unwrap().0) } else { leave };
            let _ = p.update(leave, &mut ctx);
            assert!(p.round.is_none());
        }
    }

    #[test]
    fn a_session_begins_with_its_first_solve() {
        let (mut p, mut ctx, t0) = page();
        for puzzle in ["222", "444", "333"] { let _ = p.update(Msg::Pick(Context::new(puzzle, "standard", "normal")), &mut ctx); }
        assert!(ctx.store.sessions.is_empty(), "a puzzle only looked at has none");
        timed(&mut p, &mut ctx, t0, 0, 9_000);
        assert_eq!(ctx.store.sessions.len(), 1);
    }

    #[test]
    fn an_attempt_is_not_typed_as_a_time() {
        let (mut p, mut ctx, _) = page();
        for (mode, open) in [("one-handed", true), ("multi-blind", false), ("fewest-moves", false)] {
            let _ = p.update(Msg::Pick(Context::new("333", "standard", "normal")), &mut ctx);
            p.open = Some(false);
            let _ = p.update(Msg::Drawer(Some(Pane::Entry)), &mut ctx);
            let _ = p.update(Msg::Pick(Context::new("333", mode, "normal")), &mut ctx);
            assert_eq!(p.is_open(), open, "{mode}");
        }
    }

    #[test]
    fn an_inspection_can_be_given_up() {
        let (mut p, mut ctx, t0) = page();
        p.timer.inspection = true;
        for leave in [|p: &mut Page, ctx: &mut Ctx| key(p, ctx, Key::Named(Named::Escape), true), |p: &mut Page, _: &mut Ctx| p.leave()] {
            at(t0, 0, || key(&mut p, &mut ctx, Key::Named(Named::Space), true));
            at(t0, 100, || key(&mut p, &mut ctx, Key::Named(Named::Space), false));
            at(t0, 5_000, || leave(&mut p, &mut ctx));
            let _ = p.step(0.01, t0 + Duration::from_secs(60), &mut ctx);
            assert!(!p.busy() && ctx.store.solves.is_empty(), "no DNF of an attempt that was left");
        }
    }

    #[test]
    fn the_last_solve_is_the_last_one_made() {
        let (mut p, mut ctx, t0) = page();
        timed(&mut p, &mut ctx, t0, 0, 9_000);
        // The device's clock was an hour ahead, and is set right.
        let id = ctx.store.solves.last().unwrap().id;
        ctx.store.solves.find_mut(&id).unwrap().created_at.0 += 3_600_000;
        timed(&mut p, &mut ctx, t0, 20_000, 5_000);
        assert_eq!(p.last(&ctx.store).map(|s| s.time_ms), Some(5_000));
    }

    #[test]
    fn the_panel_judges_the_solve_it_tells() {
        let (mut p, mut ctx, t0) = page();
        for (i, ms) in [9_000, 8_000, 7_000].into_iter().enumerate() { timed(&mut p, &mut ctx, t0, 20_000 * i as u64, ms) }
        let ids: Vec<i64> = ctx.store.solves.iter().map(|s| s.id).collect();
        let judged = |p: &Page, ctx: &Ctx| p.judged(&ctx.store).map(|s| s.id);
        assert_eq!(judged(&p, &ctx), Some(ids[2]));
        let _ = p.update(Msg::Show(ids[0]), &mut ctx);
        assert_eq!((judged(&p, &ctx), p.shown(&ctx.store).map(|s| s.0.id), p.is_open()), (Some(ids[0]), Some(ids[0]), false));
        // Its averages are those of its time: a first solve has none.
        assert_eq!(p.numbers(&ctx)[0].1, None);
        // Deleted, the last one is told again; and so it is as a solve begins.
        let _ = p.update(Msg::Delete(ids[0]), &mut ctx);
        assert_eq!(judged(&p, &ctx), Some(ids[2]));
        let _ = p.update(Msg::Show(ids[1]), &mut ctx);
        at(t0, 100_000, || key(&mut p, &mut ctx, Key::Named(Named::Space), true));
        assert_eq!(p.picked, None);
    }

    #[test]
    fn a_solve_of_a_session_gone_does_not_come_back() {
        let (mut p, mut ctx, t0) = page();
        timed(&mut p, &mut ctx, t0, 0, 9_000);
        let (id, session) = (ctx.store.solves.last().unwrap().id, p.current_session(&ctx.store).unwrap());
        let _ = p.update(Msg::Delete(id), &mut ctx);
        let _ = p.update(Msg::DeleteSession(session), &mut ctx);
        p.undo(&mut ctx);
        assert!(ctx.store.solves.is_empty());
    }
}
