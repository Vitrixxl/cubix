//! The timer: the scramble; the last solves, each a step as tall as its time; and on the page's colour the last one's
//! time, what it is worth, its verdict, the averages. Held, the colour runs out; it stays away while the solve runs, nothing
//! moving behind the time, and comes back as it stops. The session, every solve, one solve's detail and the sessions wait in the drawer. Blindfolded solves split the memorisation, Fewest Moves gets its hour and its
//! written solution, Multi-Blind its cubes. Every motion is a spring.
use crate::ctx::{Ctx, Memo, ToastAction};
use crate::icon;
use crate::kit::{self, tx, tx1};
use crate::page::{Drawer, View, piece};
use crate::picker;
use crate::press::{Bit, Look, W, press};
use crate::block::{self, Block};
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
    focus: Spring,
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
    /// A smart cube: the scramble is on it, the solve's first turn, its turns.
    /// Comp sim: the round's session and the session it replaced.
    round: Option<(i64, Option<i64>)>,
    smart_ready: bool,
    smart_start: i64,
    smart_solution: Vec<(String, i64)>,
    now: Instant,
    /// The last solve, when it beat every earlier one of its kind; the seconds since, while its confetti falls.
    record: Option<i64>,
    party: Option<f32>,
    /// The ways to the cross and one, two and three pairs of each scramble drawn, searched as soon as it is.
    crosses: HashMap<String, [Option<Vec<Way>>; 3]>,
    /// The solve's scramble whose ways are shown in its detail.
    crossed: Option<String>,
    /// What is said of the last solve, and its colour.
    worth: Memo<Context, (String, fn() -> Color)>,
    /// The averages beside it (`numbers`), of the session or of the last solves there were.
    numbers: Memo<(Context, Option<i64>), Vec<(String, Option<f64>)>>,
    /// The session open in the drawer, and the sessions listed there: each its name, its solves, their best and mean.
    told: Memo<Option<i64>, Told>,
    listed: Memo<Context, Vec<(i64, String, String)>>,
    /// The record a competition's round is held against, but for the round itself.
    record_of: Memo<(Context, Option<i64>), Option<f64>>,
    /// The last solve taking its place among the steps.
    step_in: Spring,
}


/// A session's times, with the average of five ending at each, their trend, and the solves listed: the newest first, each
/// with its place.
struct Told {
    values: Vec<Option<f64>>,
    ao5: Vec<Option<f64>>,
    trend: crate::charts::Trend,
    solves: Vec<(usize, Solve)>,
}

/// How long a record's confetti falls, in seconds.
const PARTY: f32 = 2.4;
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
            focus: Spring::smooth(0.0),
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
            smart_ready: false,
            smart_start: 0,
            smart_solution: vec![],
            now: qbix_core::clock::now(),
            record: None,
            // QBIX_PARTY=<seconds> shows a record's confetti at that moment, for the captures.
            party: std::env::var("QBIX_PARTY").ok().and_then(|v| v.parse().ok()),
            crosses: HashMap::new(),
            crossed: None,
            worth: Default::default(),
            numbers: Default::default(),
            told: Default::default(),
            listed: Default::default(),
            record_of: Default::default(),
            step_in: Spring::smooth(1.0),
        };
        match std::env::var("QBIX_STATE").as_deref() {
            Ok("session") => page.open = Some(true),
            Ok("solves") => (page.open, page.pane) = (Some(true), Pane::Solves),
            Ok("sessions") => (page.open, page.pane) = (Some(true), Pane::Sessions),
            Ok("cross") => (page.open, page.pane) = (Some(true), Pane::Cross),
            Ok("menu") => {
                page.menu_open = true;
                page.menu.set(1.0);
            }
            _ => {}
        }
        let task = page.next_scramble(ctx);
        (page, task)
    }

    fn context(ctx: &Ctx) -> &Context { &ctx.store.settings.context }

    fn mode(ctx: &Ctx) -> &str { &ctx.store.settings.context.solve_mode }

    fn session(ctx: &mut Ctx) -> i64 {
        let c = ctx.store.settings.context.clone();
        ctx.store.session(&c)
    }

    fn current_session(&self, store: &Store) -> Option<i64> { store.current_session(&store.settings.context) }

    /// Draws the next scramble away from the interface's thread (the 3×3's tables take a moment the first time).
    fn next_scramble(&mut self, ctx: &Ctx) -> Task<Msg> {
        self.asked += 1;
        let (asked, c, seed) = (self.asked, Self::context(ctx).clone(), self.seed ^ qbix_core::store::now_ms().rotate_left(23) ^ self.asked);
        let count: usize = if c.solve_mode == "multi-blind" { self.cubes.parse().unwrap_or(2).clamp(2, 60) } else { 1 };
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
        for s in [&mut self.menu, &mut self.focus, &mut self.hold, &mut self.ready, &mut self.step_in] {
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
        if due > self.beeped { crate::ctx::beep() }
        self.beeped = due;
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

    fn last<'a>(&self, store: &'a Store) -> Option<&'a Solve> { self.current_session(store).and_then(|s| store.solves_of(s).next_back()) }

    /// The solve the page shows: the session's last or, before its first, the last one there was (false).
    fn shown<'a>(&self, store: &'a Store) -> Option<(&'a Solve, bool)> {
        self.last(store).map(|s| (s, true)).or_else(|| store.solves_in(&store.settings.context).rev().find(|s| s.case_id.is_none()).map(|s| (s, false)))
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
        self.save(ctx, NewSolve { time_ms: stop.ms, penalty: stop.penalty, scramble: Some(self.scramble.clone()), memo_ms: memo, splits, ..Default::default() })
    }

    fn save(&mut self, ctx: &mut Ctx, new: NewSolve) -> Task<Msg> {
        let session = Self::session(ctx);
        let c = Self::context(ctx).clone();
        // A record: faster than every earlier solve of its kind, once there are a few to beat.
        let earlier = ctx.store.tally_in(&c);
        let id = ctx.store.add(Some(session), &c, new);
        let beat = earlier.timed >= 5 && ctx.store.get(id).and_then(Solve::value).is_some_and(|v| v < earlier.best);
        self.record = beat.then_some(id);
        self.step_in.set(0.0);
        self.step_in.to(1.0);
        if beat { self.party = Some(0.0) }
        ctx.changed();
        self.next_scramble(ctx)
    }

    fn follow(&mut self) {
        let phase = self.timer.phase;
        self.hold.to(if phase == Phase::Holding { 1.0 } else { 0.0 });
        self.ready.to(if phase == Phase::Ready { 1.0 } else { 0.0 });
        self.focus.to(if phase == Phase::Running { 1.0 } else { 0.0 });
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
        if !matches!(self.timer.phase, Phase::Running) {
            self.memo = None;
            self.splits.clear();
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
            Msg::Next => task = self.next_scramble(ctx),
            Msg::Penalty(id, p) => {
                if let Some(s) = ctx.store.get(id) {
                    let p = if s.penalty == p { Penalty::None } else { p };
                    ctx.store.set_penalty(id, p);
                    ctx.changed();
                }
            }
            Msg::Delete(id) => {
                self.removed = ctx.store.remove(id);
                ctx.changed();
                        if self.pane == Pane::Solve(id) { self.pane = Pane::Solves }
                ctx.toast_with(t("Solve deleted"), ToastAction::UndoDelete);
                if self.last(&ctx.store).is_none() || self.timer.phase == Phase::Stopped { self.timer.reset() }
            }
            Msg::Drawer(Some(p)) if self.is_open() && self.pane == p => self.open = Some(false),
            Msg::Drawer(Some(p)) => {
                self.pane = p;
                self.open = Some(true);
                self.comment = None;
                self.name = None;
                self.crossed = None;
            }
            Msg::Drawer(None) if self.menu_open && ctx.phone => self.menu_open = false,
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
                self.menu.to(if open { 1.0 } else { 0.0 });
            }
            Msg::Pick(c) => {
                let changed = c != *Self::context(ctx);
                ctx.store.settings.context = c;
                Self::session(ctx);
                ctx.changed();
                // The menu stays open while the puzzle changes its options; a scramble type closes it.
                if changed {
                    self.timer.reset();
                    self.fmc = None;
                    self.multi = None;
                    if self.pane == Pane::Cross { self.open = Some(false) }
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
                Self::session(ctx);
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
                let new = NewSolve { time_ms: (now - start).as_millis() as u64, penalty: if dnf { Penalty::Dnf } else { Penalty::None }, scramble: Some(self.scramble.clone()), moves: moves.map(|m| m as u32), solution: (!self.solution.trim().is_empty()).then(|| self.solution.trim().to_string()), ..Default::default() };
                self.solution.clear();
                task = self.save(ctx, new);
            }
            Msg::Cubes(s) => {
                self.cubes = s.chars().filter(char::is_ascii_digit).take(2).collect();
                if self.timer.phase != Phase::Running && self.cubes.parse::<usize>().is_ok_and(|n| (2..=60).contains(&n)) { task = self.next_scramble(ctx) }
            }
            Msg::Solved(s) => self.solved = s.chars().filter(char::is_ascii_digit).take(2).collect(),
            Msg::SaveMulti => {
                let (Some(stop), Ok(solved)) = (self.multi, self.solved.parse::<u32>()) else { return Task::none() };
                let attempted = self.scramble.lines().count() as u32;
                if solved > attempted { return Task::none() }
                self.multi = None;
                task = self.save(ctx, NewSolve { time_ms: stop.ms, penalty: stop.penalty, scramble: Some(self.scramble.clone()), cubes: Some((solved, attempted)), ..Default::default() });
            }
            Msg::Comp(on) => {
                ctx.store.settings.set_pref("timer.tab", if on { "comp" } else { "practice" });
                ctx.changed();
                if !on { return self.update(Msg::EndRound, ctx) }
            }
            Msg::StartRound => {
                let c = Self::context(ctx).clone();
                let previous = self.current_session(&ctx.store);
                let name = tf("Comp {0}", &[&date::short(qbix_core::store::now_ms() as i64)]);
                let id = ctx.store.new_session("playground", &c, vec![], Some(name));
                self.round = Some((id, previous));
                self.timer.reset();
                // A round is inspected, as in competition.
                self.timer.inspection = true;
                        ctx.changed();
                task = self.next_scramble(ctx);
            }
            Msg::EndRound => {
                if let Some((_, previous)) = self.round.take() && let Some(p) = previous {
                    let key = qbix_core::store::context_key(Self::context(ctx));
                    ctx.store.current.insert(key, p);
                    ctx.changed();
                }
                self.timer.inspection = ctx.store.settings.inspection;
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
                    task = self.save(ctx, NewSolve { time_ms: ms, penalty, scramble: Some(self.scramble.clone()), ..Default::default() });
                }
            }
        }
        self.follow();
        task
    }

    /// A turn of the connected cube: the solve starts on the first turn once the scramble is on the cube, stops when
    /// the cube is solved, its turns kept as its solution.
    pub fn smart_turn(&mut self, turn: &str, at: i64, ctx: &mut Ctx) {
        if Self::context(ctx).puzzle != "333" || Self::attempt_mode(ctx) { return }
        let Some(cube) = &ctx.smart.cube else { return };
        let now = qbix_core::clock::now();
        match self.timer.phase {
            Phase::Running => {
                self.smart_solution.push((turn.to_string(), at));
                if cube.is_solved() {
                    if let Some(stop) = self.timer.press(now) {
                        let ms = (at - self.smart_start).max(0) as u64;
                        let solution = Some(qbix_core::analysis::write(&self.smart_solution));
                        self.smart_solution.clear();
                        let _ = self.save(ctx, NewSolve { time_ms: qbix_core::time::to_hundredths(ms.max(stop.ms.min(ms + 50))), penalty: stop.penalty, scramble: Some(self.scramble.clone()), solution, ..Default::default() });
                        let _ = ms;
                    }
                }
            }
            Phase::Idle | Phase::Stopped if self.smart_ready => {
                // The scramble was on the cube: this turn starts the solve.
                self.smart_ready = false;
                self.smart_start = at;
                self.smart_solution = vec![(turn.to_string(), at)];
                self.timer.hold = Duration::ZERO;
                self.timer.press(now);
                self.timer.release(now);
                self.timer.hold = Duration::from_millis(ctx.store.settings.hold_ms);
            }
            _ => {
                let mut target = qbix_core::cube::Cube::solved(3);
                target.apply(&self.scramble);
                self.smart_ready = cube.net() == target.net();
                if self.smart_ready { ctx.toast(t("Scrambled: the first turn starts the timer")) }
            }
        }
        self.follow();
    }

    /// A deleted solve comes back.
    pub fn undo(&mut self, ctx: &mut Ctx) {
        if let Some(solve) = self.removed.take() {
            ctx.store.restore(solve);
            ctx.changed();
            }
    }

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
                } else if self.open == Some(true) {
                    self.open = Some(false);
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

    fn is_open(&self) -> bool { self.open.unwrap_or(false) }

    fn chrome(&self) -> f32 { 1.0 - self.focus.value.clamp(0.0, 1.0) }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let a = self.chrome();
        let c = Self::context(ctx);
        let attempt = Self::attempt_mode(ctx);
        let comp = ctx.store.settings.pref("timer.tab") == Some("comp") && !attempt;
        // What is being solved opens its menu: in the title's place on the desktop, from the round button's menu on a
        // phone, whose top is left to the scramble.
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
        if ctx.phone {
            view.more = Some((t("Puzzle and scramble"), c.label(), Msg::Menu(true)));
        } else {
            let (label, open) = (c.label(), self.menu_open);
            view.lead = Some(piece(move |ui, out| if picker::button(ui, label, open, a) { out.push(Msg::Menu(!open)) }));
        }
        view.chrome = a;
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

    /// What is said of the last solve: how far it is from the one before, a record too when it is one.
    fn worth(&self, ctx: &Ctx) -> std::rc::Rc<(String, fn() -> Color)> {
        self.worth.get(ctx, Self::context(ctx).clone(), || {
            let Some((last, fresh)) = self.shown(&ctx.store) else { return (String::new(), ink3) };
            // The app opened again: where one was.
            if !fresh { return (tf("Your last solve, {0}", &[&date::ago(last.at())]), acc_ink) }
            let before = ctx.store.solves_in(Self::context(ctx)).rev().filter(|s| s.case_id.is_none()).skip_while(|s| s.id != last.id).skip(1).find_map(Solve::value);
            let change = last.value().zip(before).map(|(now, was)| qbix_core::time::change(now, was));
            match change {
                _ if self.record == Some(last.id) => ([Some(t("New personal best")), change.map(|c| c.0)].into_iter().flatten().collect::<Vec<_>>().join(" · "), acc_ink),
                Some((by, order)) => (tf("{0} vs the last one", &[&by]), kit::change_colour(order)),
                None => (String::new(), ink3),
            }
        })
    }

    /// Whether the page is one to read (a round's start, its result, the count of a Multi-Blind): nothing is timed there.
    fn reads(&self, ctx: &Ctx, comp: bool) -> bool {
        let count = if qbix_core::puzzles::round_format(&Self::context(ctx).event_id()) == "ao5" { 5 } else { 3 };
        self.multi.is_some() || (comp && !self.round.is_some_and(|(s, _)| ctx.store.solves_of(s).count() < count))
    }

    /// The time's digits at rest, as large as the window lets them be, and how high the colour stands to hold them, what
    /// they are worth, their verdict and the averages.
    fn rest(ctx: &Ctx) -> (f32, f32) {
        // On the desktop the averages stand beside the time, which takes their room.
        if ctx.phone { let big = (ctx.height * 0.176).clamp(92.0, 152.0); (big, big * 0.74 + 194.0) } else { let big = (ctx.height * 0.26).clamp(130.0, 260.0); (big, big * 0.74 + 142.0) }
    }

    /// The colour under the timer.
    fn block(&self, ctx: &Ctx, comp: bool) -> Block {
        if self.reads(ctx, comp) { return Block::default() }
        let live = |share: f32| Block { live: Some(share), ..Block::tall(Self::rest(ctx).1) };
        // The inspection's fifteen seconds run out of it, then the hold.
        let left = self.timer.inspection_elapsed(self.now).map_or(1.0, |gone| (1.0 - gone.as_secs_f32() / INSPECTION.as_secs_f32()).max(0.0));
        match self.timer.phase {
            Phase::Idle | Phase::Stopped => Block::tall(Self::rest(ctx).1),
            // Nothing moves behind a solve.
            Phase::Running => live(0.0),
            _ => live(left * (1.0 - self.timer.held(self.now))),
        }
    }

    /// Entering a time, the competition round, the session.
    fn tools<'a>(&'a self, ctx: &'a Ctx) -> Vec<crate::page::Piece<'a, Msg>> {
        let a = self.chrome();
        let comp = ctx.store.settings.pref("timer.tab") == Some("comp") && !Self::attempt_mode(ctx);
        let tool = move |glyph: char, on: bool, tip: String, m: Msg| -> crate::page::Piece<'a, Msg> {
            piece(move |ui, out| {
                let r = press(if on { Look::Tonal } else { kit::tool_look() }, vec![Bit::Icon(glyph, 18.0, fade(if on { acc_ink() } else { ink3() }, a))]).width(W::Fixed(kit::tool_size())).height(kit::tool_size()).radius(10.0).padding(0.0, 0.0).opacity(a).show(ui);
                if kit::hint(r, tip).clicked() { out.push(m) }
            })
        };
        let mut tools: Vec<crate::page::Piece<'a, Msg>> = vec![];
        // The cross and its first pairs: a competition gives no such help.
        if !comp && steps::crossable(Self::context(ctx), &self.scramble) {
            let on = self.is_open() && self.pane == Pane::Cross;
            tools.push(piece(move |ui, out| if press(if on { Look::Tonal } else { kit::tool_look() }, vec![Bit::Text("XCross".into(), 14.0, 500, fade(if on { acc_ink() } else { ink3() }, a))]).height(kit::tool_size()).padding(12.0, 0.0).opacity(a).show(ui).clicked() { out.push(Msg::Drawer(Some(Pane::Cross))) }));
        }
        tools.push(tool(icon::PENCIL, self.is_open() && self.pane == Pane::Entry, t("Enter a time"), Msg::Drawer(Some(Pane::Entry))));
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
        let Some((session, _)) = self.round else {
            let record = self.record(ctx, None);
            kit::middle(ui, "comp-start", |ui| {
                ui.spacing_mut().item_spacing.y = 22.0;
                kit::empty(ui, t("A round, as in competition"), tf("{0} attempts with the WCA's inspection, then your result: {1}.", &[&count, &format]));
                kit::small(ui, tf("Your record: {0}", &[&fmt_time(record)]));
                if kit::button(Look::Primary, None, t("Start the round"), false).show(ui).clicked() { out.push(Msg::StartRound) }
            });
            return;
        };
        let solves: Vec<&Solve> = ctx.store.solves_of(session).collect();
        let values: Vec<Option<f64>> = solves.iter().map(|s| s.value()).collect();
        let cells = |ui: &mut Ui| {
            // Each attempt a step of the page's colour once it is made, the one to do of the full colour.
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
            let w = (rect.width() - 4.0 * (count - 1) as f32) / count as f32;
            for i in 0..count {
                let cell = Rect::from_min_size(rect.min + vec2((w + 4.0) * i as f32, 0.0), vec2(w, rect.height()));
                let k = if i == solves.len() { 1.0 } else if i < solves.len() { SHADES[1] } else { 0.1 };
                ui.painter().rect_filled(cell, 0.0, shade_of(k));
                let v = solves.get(i).map_or("·".into(), |s| fmt_solve_of(s));
                crate::press::label_at(ui.painter(), pos2(cell.center().x, cell.top() + 8.0), Align2::CENTER_TOP, (i + 1).to_string(), 12.0, 500, fade(on_shade(k), 0.7));
                crate::press::label_at(ui.painter(), pos2(cell.center().x, cell.bottom() - 8.0), Align2::CENTER_BOTTOM, v, 16.0, 600, on_shade(k));
            }
        };
        if solves.len() >= count {
            let average = if format == "ao5" { qbix_core::time::average_of(&values[..5]) } else if values.iter().any(Option::is_none) { None } else { mean(&values) };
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
        ui.spacing_mut().item_spacing.y = 12.0;
        cells(ui);
        self.stage(ui, ctx, out);
    }

    /// The page read from its top: the scramble, the last solves as steps on the colour's edge, the time and what is said
    /// and done of it on the colour. All of it is the pad.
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
        let (big, high) = Self::rest(ctx);
        // Where the colour rests, and where it is now: what lies on it goes with it.
        let edge = room.bottom() - high;
        let ((), used) = kit::place(ui, Rect::from_min_max(room.min, pos2(room.right(), edge)), Align::Min, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(if phone { 14.0 } else { 6.0 });
            self.scrambles(ui, ctx);
            if Self::mode(ctx) == "multi-blind" && !matches!(self.timer.phase, Phase::Running) {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    tx1(ui, t("Cubes"), 13.0, 400, fade(ink3(), a));
                    let mut cubes = self.cubes.clone();
                    ui.allocate_ui(vec2(64.0, 32.0), |ui| if kit::field(ui, "2", &mut cubes).changed() { out.push(Msg::Cubes(cubes)) });
                });
            }
        });
        let steps = Rect::from_min_max(pos2(room.left(), room.top() + used.y + 26.0), pos2(room.right(), edge));
        // They sink with the colour as it runs out, and are gone once it has.
        let shown = a * (1.0 - self.timer.held(self.now)).powi(2);
        // A tap on a step, too short to be a hold, opens its solve: the one it began on, the steps sinking with the colour.
        let (tapped, touched) = (egui::Id::unique("step-tapped"), self.steps(ui, ctx, steps, shown));
        if began { ui.data_mut(|d| { d.insert_temp(tapped, touched); }) }
        if ended && self.timer.phase == Phase::Holding && self.timer.inspection_elapsed(self.now).is_none() && let Some(id) = ui.data(|d| d.get_temp::<Option<i64>>(tapped)).flatten() { out.push(Msg::Drawer(Some(Pane::Solve(id)))) }
        let at = self.time(ui, ctx, room, edge, big);
        if let Some(p) = self.party { kit::confetti(ui.ctx(), at, p, if phone { 0.7 } else { 1.0 }) }
        // What is said of it, under it: at rest where the colour holds it, else with the running time.
        let (said, colour) = self.said(ctx);
        let y = at.bottom() + if phone { 14.0 } else { 18.0 };
        let size = if phone { 17.0 } else { 18.0 };
        block::split(&block::painter(ui), |p| { crate::press::label_at(p, pos2(at.left().max(room.left()), y), Align2::LEFT_TOP, &said, size, 500, colour()); });
        if a > 0.02 && matches!(self.timer.phase, Phase::Idle | Phase::Stopped | Phase::Holding) {
            let foot = Rect::from_min_max(pos2(room.left(), room.bottom() - if phone { 116.0 } else { 52.0 }), room.max);
            block::over(foot.center().y, || kit::place(ui, foot, Align::Min, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                self.verdict(ui, ctx, out);
                if phone { self.averages(ui, ctx, out) }
            }));
            // Beside the time, as far as it leaves room.
            let wide = (room.right() - at.right() - 80.0).min(460.0);
            if !phone && wide > 220.0 {
                let aside = Rect::from_min_max(pos2(room.right() - wide, block::edge() + 22.0), pos2(room.right(), block::edge() + high));
                block::over(aside.center().y, || kit::place(ui, aside, Align::Min, |ui| self.averages_aside(ui, ctx, high - 40.0, out)));
            }
        }
    }

    /// The last solves, five on a phone (the average being made), twelve on the desktop: steps standing on the colour's
    /// edge, each as tall as its time, the last one of the full colour. Answers the one under the pointer.
    fn steps(&self, ui: &Ui, ctx: &Ctx, room: Rect, a: f32) -> Option<i64> {
        let n = if ctx.phone { 5 } else { 12 };
        // The last there were, whatever the session: only a competition's round counts its own.
        let list: Vec<&Solve> = match self.round {
            Some((s, _)) => ctx.store.solves_of(s).rev().take(n + 1).collect(),
            None => ctx.store.solves_in(Self::context(ctx)).rev().filter(|s| s.case_id.is_none()).take(n + 1).collect(),
        };
        // No room for them under a long scramble.
        if a < 0.02 || room.height() < 84.0 || list.is_empty() { return None }
        // Across the window, from the page's own side: they leave with it.
        let (left, across) = (room.left() - kit::margin(), room.width() + 2.0 * kit::margin());
        let g = self.step_in.value.clamp(0.0, 1.0);
        let wide = across / n as f32;
        let kept = &list[..list.len().min(n)];
        let (lo, hi) = kept.iter().filter_map(|s| s.value()).fold((f64::MAX, 0.0f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
        // How they compare: a fifth between the fastest and the slowest fills the room, less keeps them close.
        let hi = hi.max(lo * 1.2);
        // An average leaves out its best and its worst: they are written as competitions do, once they are of one session.
        let counted = kept.len() == n && kept.iter().all(|s| s.session_id == kept[0].session_id) && qbix_core::puzzles::round_format(&Self::context(ctx).event_id()) == "ao5";
        let out_of = |s: &Solve| counted && {
            let key = |s: &Solve| s.value().unwrap_or(f64::MAX);
            let by = |x: &&&Solve, y: &&&Solve| key(x).total_cmp(&key(y));
            kept.iter().min_by(by).is_some_and(|b| b.id == s.id) || kept.iter().max_by(by).is_some_and(|w| w.id == s.id)
        };
        let (floor, p) = (block::edge(), block::painter(ui));
        let mut over = None;
        for (i, s) in list.iter().enumerate() {
            // The newest at the right end; the one before last leaves as it comes in.
            let place = n as f32 - 1.0 - i as f32 + (1.0 - g);
            if place <= -1.0 { continue }
            let share = s.value().map_or(1.0, |v| 0.34 + 0.66 * ((v - lo) / (hi - lo).max(1.0)).clamp(0.0, 1.0) as f32);
            let tall = (room.height() * share * if i == 0 { 0.15 + 0.85 * g } else { 1.0 }).max(30.0);
            let r = Rect::from_min_max(pos2((left + wide * place).round(), floor - tall), pos2((left + wide * (place + 1.0)).round(), floor + 1.0));
            // From the ground's side to the full colour.
            let k = if i == 0 { 1.0 } else { 0.52 - 0.34 * (i - 1) as f32 / (n - 2) as f32 };
            p.rect_filled(r, 0.0, fade(shade_of(k), a));
            let time = fmt_solve_of(s);
            let size = (wide * 0.21).clamp(13.0, 19.0);
            crate::press::label_at(&p, pos2(r.center().x, r.top() + 12.0), Align2::CENTER_TOP, if out_of(s) { format!("({time})") } else { time }, size, 600, fade(on_shade(k), a * if out_of(s) { 0.7 } else { 1.0 }));
            if ui.input(|i| i.pointer.interact_pos().is_some_and(|q| r.contains(q))) { over = Some(s.id) }
        }
        over
    }

    /// The session's averages and its best; before its first solve, those of the last ones there were.
    fn numbers(&self, ctx: &Ctx) -> std::rc::Rc<Vec<(String, Option<f64>)>> {
        let (c, store) = (Self::context(ctx), &ctx.store);
        let session = self.current_session(store).filter(|s| store.solves_of(*s).next_back().is_some());
        self.numbers.get(ctx, (c.clone(), session), || {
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
            last.truncate(100);
            last.reverse();
            if qbix_core::puzzles::round_format(&c.event_id()) == "ao5" { vec![("Ao5".to_string(), last_average(&last, 5)), ("Ao12".into(), last_average(&last, 12)), (t("Best"), best_value), ("Ao100".into(), last_average(&last, 100))] } else { vec![("Mo3".into(), mo3(&last)), (t("Mean"), mean_value), (t("Best"), best_value)] }
        })
    }

    /// The averages on the desktop, large, a line each, as many as `room` holds; pressed, the session opens.
    fn averages_aside(&self, ui: &mut Ui, ctx: &Ctx, room: f32, out: &mut Vec<Msg>) {
        let a = self.chrome();
        let numbers = self.numbers(ctx);
        let n = ((room / 60.0) as usize).clamp(2, numbers.len());
        let h = (room / n as f32).min(84.0);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), h * n as f32), Sense::click());
        let r = kit::hint(r.on_hover_cursor(egui::CursorIcon::PointingHand), t("Session"));
        for (i, (label, v)) in numbers.iter().take(n).enumerate() {
            let line = Rect::from_min_size(rect.min + vec2(0.0, h * i as f32), vec2(rect.width(), h));
            let p = ui.painter();
            crate::press::label_at(p, line.left_center(), Align2::LEFT_CENTER, label, 19.0, 500, fade(ink3(), a));
            crate::press::label_at(p, line.right_center(), Align2::RIGHT_CENTER, fmt_time(*v), h * 0.6, 600, fade(ink(), a));
            if i + 1 < n { p.hline(line.x_range(), line.bottom(), egui::Stroke::new(1.0, fade(line2(), a))); }
        }
        if a > 0.5 && r.clicked() { out.push(Msg::Drawer(Some(Pane::Session))) }
    }

    /// The averages, each under its name; pressed, the session opens.
    fn averages(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let a = self.chrome();
        let numbers = self.numbers(ctx);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
        let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
        let p = ui.painter();
        p.hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0, fade(line2(), a)));
        for (i, (label, v)) in numbers.iter().take(3).enumerate() {
            let x = rect.left() + rect.width() * i as f32 / 3.0;
            crate::press::label_at(p, pos2(x, rect.top() + 8.0), Align2::LEFT_TOP, label, 13.0, 500, fade(ink3(), a));
            crate::press::label_at(p, pos2(x, rect.bottom() + 1.0), Align2::LEFT_BOTTOM, fmt_time(*v), 21.0, 600, fade(ink(), a));
        }
        kit::icon_at(p, pos2(rect.right() - 8.0, rect.center().y + 2.0), icon::CHEVRON_RIGHT, 16.0, fade(ink3(), a));
        if a > 0.5 && r.clicked() { out.push(Msg::Drawer(Some(Pane::Session))) }
    }

    /// The scramble: a new one takes the place of the last at once.
    fn scrambles(&self, ui: &mut Ui, ctx: &Ctx) {
        // From the hold on, only the time is left to look at.
        let a = self.chrome() * if matches!(self.timer.phase, Phase::Holding | Phase::Ready) { 0.35 } else { 1.0 };
        let phone = ctx.phone;
        if Self::mode(ctx) == "multi-blind" {
            let n = self.scramble.lines().count();
            ui.spacing_mut().item_spacing.y = 4.0;
            tx(ui, tf("{0} cubes, {0} scrambles", &[&n]), 18.0, 600, fade(ink(), a));
            tx(ui, t("The scrambles are in the session drawer."), 14.0, 400, fade(ink3(), a));
            return;
        }
        let long = self.scramble.len() > 180;
        let size = if phone { if long { 14.5 } else { 20.0 } } else if long { 18.0 } else { 26.0 };
        // Moves stand apart.
        let words = self.scramble.replace(' ', "\u{2002}");
        let mut job = egui::text::LayoutJob::simple(words, egui::FontId::new(size, crate::theme::text(500)), fade(ink2(), a).into(), ui.available_width());
        for section in &mut job.sections { section.format.line_height = Some(size * 1.5) }
        let words = ui.fonts_mut(|f| f.layout_job(job));
        let (rect, _) = ui.allocate_exact_size(words.size(), Sense::hover());
        ui.painter().galley(rect.min, words, egui::Color32::WHITE);
    }

    /// The verdict of the last solve, while it is the one shown; the next scramble; deleting it.
    fn verdict(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let a = self.chrome();
        let h = 44.0;
        // Only a solve of this session is judged here.
        let last = self.last(&ctx.store).filter(|_| self.multi.is_none());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let width = (ui.available_width() - 2.0 * (h + 8.0)).min(260.0);
            let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
            crate::surface::fill(ui.painter(), rect, 15.0, fade(track(), a));
            let each = (rect.width() - 8.0) / 3.0;
            // Without a solve to judge, its three words wait, faint.
            let a = if last.is_some() { a } else { a * 0.45 };
            for (i, (label, p)) in [("OK", Penalty::None), ("+2", Penalty::Plus2), ("DNF", Penalty::Dnf)].into_iter().enumerate() {
                let on = last.is_some_and(|l| l.penalty == p);
                let at = Rect::from_min_size(rect.min + vec2(4.0 + each * i as f32, 4.0), vec2(each, h - 8.0));
                let bits = vec![Bit::Text(label.into(), 15.0, 600, fade(if on { on_acc() } else { ink3() }, a))];
                if press(if on { Look::Primary } else { Look::Tab { on: false } }, bits).radius(8.0).padding(0.0, 0.0).opacity(a).id(("verdict", i)).show_at(ui, at).clicked() && let Some(l) = last { out.push(Msg::Penalty(l.id, p)) }
            }
            ui.add_space((ui.available_width() - 2.0 * h - 8.0).max(0.0) * if ctx.phone { 1.0 } else { 0.0 });
            for (glyph, tip, m) in [(icon::NEXT, "New scramble", (a > 0.5).then_some(Msg::Next)), (icon::TRASH, "Delete", last.map(|l| Msg::Delete(l.id)))] {
                let r = press(Look::Soft, vec![Bit::Icon(glyph, 19.0, fade(ink2(), a))]).width(W::Fixed(h)).height(h).padding(0.0, 0.0).opacity(a).enabled(m.is_some()).show(ui);
                if kit::hint(r, t(tip)).clicked() && let Some(m) = m { out.push(m) }
            }
        });
    }

    /// The time: the running time, the inspection's countdown, or the last solve. At rest under the colour's edge at the
    /// left, `big`; running, in the middle of where the colour was, larger.
    fn time(&self, ui: &mut Ui, ctx: &Ctx, room: Rect, edge: f32, big: f32) -> Rect {
        let running = matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready);
        let counted = self.timer.inspection_elapsed(self.now).map(|gone| INSPECTION.as_secs() as i64 - gone.as_secs() as i64);
        let digits = match counted {
            Some(left) => if left > 0 { left.to_string() } else if left > -2 { "+2".into() } else { "DNF".into() },
            None if self.timer.phase == Phase::Running && ctx.store.settings.hide_running => t("Solving"),
            None if running => fmt_time(Some(self.timer.elapsed(self.now) as f64)),
            None => self.shown(&ctx.store).map_or("0.00".into(), |(l, _)| fmt_solve(l.time_ms, l.penalty)),
        };
        // A record jumps a little as it lands, and settles.
        let pop = self.party.filter(|_| !running).map_or(1.0, |p| 1.0 + 0.08 * (-5.0 * p).exp() * (13.0 * p).cos());
        let f = self.focus.value.clamp(0.0, 1.0);
        let window = ui.ctx().viewport_rect();
        let w = kit::digits_width(ui, &digits, 100.0, running);
        let size = (big * (1.0 + (GROWN - 1.0) * f)).min(100.0 * room.width() / w.max(1.0));
        // As tall as the digits: the line's room above and below them is not the time's.
        let s = vec2(w * size / 100.0, size * 0.74);
        let rest = pos2(room.left(), edge + if ctx.phone { 26.0 } else { 28.0 });
        let run = pos2(window.center().x - s.x / 2.0, (edge + window.bottom() - s.y) / 2.0);
        let rect = Rect::from_min_size(rest + (run - rest) * f, s);
        // Held, the time turns red; ready, green; it warns as the inspection ends.
        let warned = counted.is_some_and(|left| left <= 3);
        // On the move, the time is the largest it gets, made smaller: only one that stands has pictures of its size.
        let from = if f > 0.0 { big * GROWN } else { size };
        if f == 0.0 && !running { kit::digits_ready(ui, [big * GROWN, big]) }
        kit::digits_from(ui, pos2(rect.left(), rect.center().y), &digits, from, size * pop / from, running, || mix(mix(if warned { warn() } else { ink() }, bad(), self.hold.value), ok(), self.ready.value));
        rect
    }

    /// Under the time: what is said of the last solve, else what to do; while a solve runs, the memorisation or the phases.
    /// And its colour, as it is where it is drawn.
    fn said(&self, ctx: &Ctx) -> (String, fn() -> Color) {
        if matches!(self.timer.phase, Phase::Idle | Phase::Stopped) {
            let worth = self.worth(ctx);
            if !worth.0.is_empty() { return (*worth).clone() }
        }
        match (self.memo, Self::mode(ctx) == "blindfolded" && self.timer.phase == Phase::Running) {
            (Some(m), true) => (tf("Memorised in {0}", &[&fmt_time(Some(m as f64))]), acc_ink),
            (None, true) => (t("Any key when memorised"), ink3),
            _ if self.timer.phase == Phase::Running && !self.splits.is_empty() => (self.splits.iter().enumerate().map(|(i, s)| format!("{} {}", tf("Phase {0}", &[&(i + 1)]), fmt_time(Some(*s as f64)))).collect::<Vec<_>>().join(" · "), ink3),
            _ => (self.hint(ctx), ink3),
        }
    }

    fn hint(&self, ctx: &Ctx) -> String {
        match self.timer.phase {
            Phase::Inspecting if ctx.phone => t("Inspection · hold to start"),
            Phase::Inspecting => t("Inspection · hold Space to start"),
            Phase::Holding => t("Keep holding…"),
            Phase::Ready => t("Release to start"),
            Phase::Running if ctx.phone => t("Tap to stop"),
            Phase::Running => t("Any key to stop"),
            _ if self.timer.inspection => t("Space starts the inspection"),
            _ if ctx.phone => t("Hold, then release to start"),
            _ => t("Hold Space, release to start"),
        }
    }

    /// Multi-Blind, stopped: how many cubes are solved.
    fn multi_ask(&self, ui: &mut Ui, stop: Stop, ctx: &Ctx, out: &mut Vec<Msg>) {
        let attempted = self.scramble.lines().count();
        let ok = self.solved.parse::<usize>().is_ok_and(|s| s <= attempted);
        kit::middle(ui, "multi", |ui| {
            ui.spacing_mut().item_spacing.y = 16.0;
            kit::tx1(ui, fmt_time(Some(stop.ms as f64)), if ctx.phone { 72.0 } else { 120.0 }, 600, ink());
            kit::body(ui, tf("How many of the {0} cubes are solved?", &[&attempted]));
            kit::row(ui, 10.0, |ui| {
                let mut solved = self.solved.clone();
                let r = ui.allocate_ui(vec2(90.0, 40.0), |ui| kit::field(ui, "0", &mut solved)).inner;
                if r.changed() { out.push(Msg::Solved(solved)) }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && ok { out.push(Msg::SaveMulti) }
                if press(Look::Primary, vec![Bit::Text(t("Save"), 14.0, 600, on_acc())]).padding(22.0, 0.0).enabled(ok).show(ui).clicked() { out.push(Msg::SaveMulti) }
            });
        });
    }

    /// Fewest Moves: an hour to find the shortest solution, written then counted.
    fn fewest_moves(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let big = |ui: &mut Ui, text: String, colour: Color| {
            kit::tx1(ui, text, if ctx.phone { 60.0 } else { 84.0 }, 600, colour);
        };
        let intro = |ui: &mut Ui, clock: String, colour: Color| {
            ui.spacing_mut().item_spacing.y = 24.0;
            big(ui, clock, colour);
            kit::small(ui, t("One hour to write a solution. Qbix checks that it solves the scramble and counts the moves."));
            kit::sec(ui, t("Scramble"), None, |ui| tx(ui, self.scramble.replace(' ', "\u{2004}"), 16.0, 600, ink()));
        };
        match self.fmc {
            None => {
                let told = self.told(ctx);
                let values = &told.values;
                kit::cols(ui, ctx.phone, "fmc", out, |ui, _| intro(ui, "1:00:00".into(), ink()), |ui, out| {
                    ui.spacing_mut().item_spacing.y = 24.0;
                    kit::sec(ui, t("Your results"), None, |ui| kit::stats(ui, vec![(t("Mean"), fmt_moves(mean_moves(values))), (t("Best"), fmt_moves(best(values))), (t("Attempts"), values.len().to_string())]));
                    kit::row(ui, 8.0, |ui| {
                        if kit::button(Look::Primary, None, t("Start the attempt"), false).show(ui).clicked() { out.push(Msg::StartAttempt) }
                        if kit::button(Look::Soft, Some(icon::NEXT), t("New scramble"), false).show(ui).clicked() { out.push(Msg::Next) }
                    });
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
        let n = session.map_or(0, |s| ctx.store.solves_of(s).count());
        if ctx.phone && self.menu_open {
            let c = Self::context(ctx);
            return Drawer { wide: false, open: true, key: "pick".into(), title: t("Puzzle and scramble"), sub: None, back: None, close: Msg::Menu(false), body: piece(move |ui, out| kit::scroll(ui, "pick", |ui| if let Some(next) = picker::menu(ui, c, None) { out.push(Msg::Pick(next)) })) };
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
            Pane::Solves => (t("All solves"), Some(n.to_string()), Some(Msg::Drawer(Some(Pane::Session)))),
            Pane::Solve(id) => (ctx.store.get(id).map_or_else(|| t("Solve"), fmt_solve_of), ctx.store.get(id).map(|s| date::with_time(s.at())), Some(Msg::Drawer(Some(Pane::Solves)))),
            Pane::Sessions => (t("Sessions"), Some(Self::context(ctx).label()), Some(Msg::Drawer(Some(Pane::Session)))),
        };
        Drawer { wide: false, open: self.is_open(), key: format!("{:?}", self.pane), title, sub, back, close: Msg::Drawer(None), body }
    }

    /// The ways to a scramble's cross and one, two and three pairs: each with its slots and its count.
    fn crosses_view(&self, ui: &mut Ui, scramble: &str) {
        let Some(found) = self.crosses.get(scramble) else { return };
        for (name, ways) in ["XCross", "XXCross", "XXXCross"].into_iter().zip(found) {
            kit::sec(ui, name, None, |ui| match ways {
                Some(ways) => kit::rows(ui, |ui| for (moves, slots) in ways { kit::alg_line(moves.clone()).sub(format!("{slots} · {}", tf("{0} moves", &[&moves.split_whitespace().count()]))).show(ui); }),
                None => { kit::small(ui, t("Searching the shortest solutions…")); }
            });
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
        kit::with_foot(
            ui,
            "session-foot",
            18.0,
                out,
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 18.0;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    kit::label(ui, t("Trend"));
                    if n >= 2 {
                        crate::charts::trend(ui, trend, false, 96.0, |i| fmt_time(values[i]));
                    } else {
                        ui.allocate_ui(vec2(ui.available_width(), 96.0), |ui| ui.centered_and_justified(|ui| kit::small(ui, t("Two solves draw a trend"))));
                    }
                });
                ui.columns(2, |cols| {
                    let soft = |g, label: String| press(Look::Soft, vec![Bit::Icon(g, 16.0, ink()), Bit::Text(label, 14.0, 600, ink())]).width(W::Fill).spacing(8.0);
                    if soft(icon::LAYERS, t("Sessions")).show(&mut cols[0]).clicked() { out.push(Msg::Drawer(Some(Pane::Sessions))) }
                    if soft(icon::LIST, t("All solves")).show(&mut cols[1]).clicked() { out.push(Msg::Drawer(Some(Pane::Solves))) }
                });
            },
            |ui, out| {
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
            },
        );
    }

    fn solves_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let told = self.told(ctx);
        let Told { ao5, solves, .. } = &*told;
        if solves.is_empty() {
            kit::middle(ui, "no-solves", |ui| kit::empty(ui, t("No times yet"), t("Your solves of this session will be listed here.")));
            return;
        }
        kit::scroll(ui, "all-solves", |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::Frame::new().inner_margin(egui::Margin { right: 12, ..Default::default() }).show(ui, |ui| {
                for (i, s) in solves {
                    let colour = match s.penalty {
                        Penalty::Dnf => bad(),
                        Penalty::Plus2 => warn(),
                        _ => ink(),
                    };
                    if solve_row(ui, *i, s, colour, ao5[*i], s.comment.is_some(), 36.0) { out.push(Msg::Drawer(Some(Pane::Solve(s.id)))) }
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
                    if let Some(m) = verdict(ui, id, s.penalty, 1.0, 34.0) { out.push(m) }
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
                        ui.spacing_mut().item_spacing.y = 8.0;
                        let mut text = comment.clone();
                        let r = kit::field(ui, &t("Add a comment"), &mut text);
                        if r.changed() { out.push(Msg::Comment(id, text)) }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { out.push(Msg::SaveComment) }
                        if editing && kit::button(Look::Soft, None, t("Save"), true).show(ui).clicked() { out.push(Msg::SaveComment) }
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
                let w = ui.available_width() - 100.0;
                let r = ui.allocate_ui(vec2(w, 40.0), |ui| kit::field(ui, &t("Session name"), &mut text)).inner;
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

/// A solve's verdict, OK, +2 or DNF, as segments: the one it has raised. The message of the one pressed.
fn verdict(ui: &mut Ui, id: i64, penalty: Penalty, a: f32, height: f32) -> Option<Msg> {
    let mut pressed = None;
    egui::Frame::new().fill(track().into()).corner_radius(15).inner_margin(4).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (label, glyph, p) in [("OK", Some(icon::CHECK), Penalty::None), ("+2", None, Penalty::Plus2), ("DNF", None, Penalty::Dnf)] {
                let on = penalty == p;
                let colour = fade(if on { ink() } else { ink2() }, a);
                let mut bits = vec![];
                if let Some(g) = glyph.filter(|_| on) { bits.push(Bit::Icon(g, 14.0, colour)) }
                bits.push(Bit::Text(label.into(), 13.5, if on { 650 } else { 500 }, colour));
                if press(Look::Tab { on }, bits).height(height).radius(9.0).padding(20.0, 0.0).spacing(6.0).opacity(a).show(ui).clicked() { pressed = Some(Msg::Penalty(id, p)) }
            }
        });
    });
    pressed
}

/// A solve in a list, a card: its number, its time (with a mark when it has a comment), the average of five ending there.
fn solve_row(ui: &mut Ui, i: usize, s: &Solve, colour: Color, ao5: Option<f64>, commented: bool, number: f32) -> bool {
    let mut bits = vec![Bit::Paint(vec2(number, 16.0), Box::new({
        let n = format!("{}", i + 1);
        move |p: &egui::Painter, r: Rect| { crate::press::label_at(p, r.left_center(), Align2::LEFT_CENTER, n, 13.0, 400, ink3()); }
    })), Bit::Text(fmt_solve_of(s), 15.0, 500, colour)];
    if commented { bits.push(Bit::Icon(icon::PENCIL, 13.0, ink3())) }
    bits.extend([Bit::Fill, Bit::Text(fmt_time(ao5), 14.0, 400, ink3()), Bit::Icon(icon::CHEVRON_RIGHT, 14.0, ink3())]);
    let pressed = press(Look::Chip { on: false }, bits).width(W::Fill).height(44.0).radius(9.0).padding(14.0, 0.0).spacing(8.0).id(("solve", s.id)).show(ui).clicked();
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

/// A time typed by hand: "12.34", "1:02.30", "12.34+", "DNF".
pub fn parse_typed(s: &str) -> Option<(u64, Penalty)> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("dnf") { return Some((0, Penalty::Dnf)) }
    let (s, penalty) = match s.strip_suffix('+') {
        Some(rest) => (rest, Penalty::Plus2),
        None => (s, Penalty::None),
    };
    let (minutes, seconds) = match s.split_once(':') {
        Some((m, sec)) => (m.parse::<u64>().ok()?, sec),
        None => (0, s),
    };
    let secs: f64 = if seconds.contains('.') { seconds.parse().ok()? } else if seconds.len() > 2 && minutes == 0 {
        // "1234" is 12.34, as competition timers are typed.
        seconds.parse::<f64>().ok()? / 100.0
    } else {
        seconds.parse().ok()?
    };
    let ms = ((minutes as f64 * 60.0 + secs) * 1000.0).round() as u64;
    (ms > 0 && ms < 24 * 3600 * 1000).then_some((qbix_core::time::to_hundredths(ms), penalty))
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
        assert_eq!(parse_typed("abc"), None);
        assert_eq!(fmc_count("R U", "U' R'"), Some(2));
        assert_eq!(fmc_count("R U", "U R"), None);
    }
}
