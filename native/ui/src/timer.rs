//! The timer: the scramble, the time, three numbers and the button. The session, every solve, one solve's detail and
//! the sessions wait in the drawer. Blindfolded solves split the memorisation, Fewest Moves gets its hour and its
//! written solution, Multi-Blind its cubes. Every motion is a spring.
use crate::ctx::{Ctx, ToastAction};
use crate::icon;
use crate::kit::{self, tx, tx1};
use crate::page::{Drawer, View, piece};
use crate::picker;
use crate::press::{Bit, Look, W, press};
use crate::shell;
use crate::spring::Spring;
use crate::task::Task;
use crate::task::keyboard::{self, Key, key::Named};
use crate::theme::*;
use egui::{Align, Align2, Layout, Rect, Sense, Ui, pos2, vec2};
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
    previous: String,
    asked: u64,
    seed: u64,
    pane: Pane,
    /// Whether the drawer is open, once it was opened or closed here: until then the desktop shows it, a phone does not.
    open: Option<bool>,
    menu: Spring,
    menu_open: bool,
    focus: Spring,
    swap: Spring,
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
}

/// How long a record's confetti falls, in seconds.
const PARTY: f32 = 2.4;

fn seed() -> u64 { qbix_core::store::now_ms().rotate_left(17) ^ 0x9e37_79b9_7f4a_7c15 }

impl Page {
    pub fn new(ctx: &Ctx) -> (Self, Task<Msg>) {
        let mut timer = Timer::new(ctx.store.settings.inspection);
        timer.hold = Duration::from_millis(ctx.store.settings.hold_ms);
        let mut page = Self {
            timer,
            scramble: String::new(),
            previous: String::new(),
            asked: 0,
            seed: seed(),
            pane: Pane::Session,
            open: None,
            menu: Spring::dialog(0.0),
            menu_open: false,
            focus: Spring::smooth(0.0),
            swap: Spring::smooth(1.0),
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
            now: Instant::now(),
            record: None,
            // QBIX_PARTY=<seconds> shows a record's confetti at that moment, for the captures.
            party: std::env::var("QBIX_PARTY").ok().and_then(|v| v.parse().ok()),
            crosses: HashMap::new(),
            crossed: None,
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
        for s in [&mut self.menu, &mut self.focus, &mut self.swap, &mut self.hold, &mut self.ready] {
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
        (moving || self.timer.needs_ticks() || self.fmc.is_some(), task)
    }

    fn values(&self, store: &Store) -> Vec<Option<f64>> { self.current_session(store).map_or_else(Vec::new, |s| store.solves_of(s).map(Solve::value).collect()) }

    fn last<'a>(&self, store: &'a Store) -> Option<&'a Solve> { self.current_session(store).and_then(|s| store.solves_of(s).next_back()) }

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
        let earlier: Vec<Option<f64>> = ctx.store.solves_in(&c).map(Solve::value).collect();
        let id = ctx.store.add(Some(session), &c, new);
        let beat = earlier.iter().flatten().count() >= 5 && ctx.store.get(id).and_then(Solve::value).zip(best(&earlier)).is_some_and(|(v, b)| v < b);
        self.record = beat.then_some(id);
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
        let now = Instant::now();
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
                    self.previous = std::mem::replace(&mut self.scramble, s);
                    self.swap.set(0.0);
                    self.swap.to(1.0);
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
        let now = Instant::now();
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
        let now = Instant::now();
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
    pub fn busy(&self) -> bool { matches!(self.timer.phase, Phase::Running | Phase::Inspecting | Phase::Holding | Phase::Ready) || self.fmc.is_some() }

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
        // A phone keeps the tools over the verdict, in the pad; an attempt, which has no pad, keeps them in the row
        // over the capsule.
        if ctx.phone {
            view.more = Some((t("Puzzle and scramble"), c.label(), Msg::Menu(true)));
            if attempt { view.tools = self.tools(ctx) }
        } else {
            let (label, open) = (c.label(), self.menu_open);
            view.lead = Some(piece(move |ui, out| if picker::button(ui, label, open, a) { out.push(Msg::Menu(!open)) }));
            view.tools = self.tools(ctx);
        }
        view.chrome = a;
        view.drawer = Some(self.drawer(ctx));
        // On the desktop the menu drops under the title; a phone shows it in its bottom sheet.
        if self.menu.value > 0.002 && !ctx.phone {
            let (m, right) = (self.menu.value, (ctx.width - 148.0 - 482.0).max(16.0));
            view.overlay = Some(piece(move |ui, out| {
                shell::popover(ui, false, m, Msg::Menu(false), 76.0, right, out, |ui, out| if let Some(next) = picker::menu(ui, c, Some(470.0)) { out.push(Msg::Pick(next)) })
            }));
        }
        view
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

    /// Comp sim: the round's attempts at the top, its result once they are in.
    fn comp_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let event = Self::context(ctx).event_id();
        let format = qbix_core::puzzles::round_format(&event);
        let count = if format == "ao5" { 5 } else { 3 };
        let Some((session, _)) = self.round else {
            let all: Vec<Option<f64>> = ctx.store.solves_in(Self::context(ctx)).map(Solve::value).collect();
            let record = if format == "ao5" { rolling(&all, 5).into_iter().flatten().reduce(f64::min) } else { best(&all) };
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
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
            let w = rect.width() / count as f32;
            for i in 0..count {
                let cell = Rect::from_min_size(rect.min + vec2(w * i as f32, 0.0), vec2(w, rect.height()));
                let on = i == solves.len();
                let r = crate::surface::radius(if i == 0 || i + 1 == count { 10.0 } else { 0.0 });
                ui.painter().rect(cell, r, if on { acc_tint() } else { Color::TRANSPARENT }, egui::Stroke::new(1.0, if on { acc_edge() } else { line() }), egui::StrokeKind::Inside);
                let v = solves.get(i).map_or("·".into(), |s| fmt_solve_of(s));
                crate::press::label_at(ui.painter(), pos2(cell.center().x, cell.top() + 9.0), Align2::CENTER_TOP, (i + 1).to_string(), 11.0, 400, ink3());
                crate::press::label_at(ui.painter(), pos2(cell.center().x, cell.bottom() - 9.0), Align2::CENTER_BOTTOM, v, 15.0, 600, ink());
            }
        };
        if solves.len() >= count {
            let average = if format == "ao5" { qbix_core::time::average_of(&values[..5]) } else if values.iter().any(Option::is_none) { None } else { mean(&values) };
            let result = if format == "bo3" { best(&values) } else { average };
            let earlier: Vec<Option<f64>> = ctx.store.solves_in(Self::context(ctx)).filter(|s| s.session_id != Some(session)).map(Solve::value).collect();
            let record = if format == "ao5" { rolling(&earlier, 5).into_iter().flatten().reduce(f64::min) } else { best(&earlier) };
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

    fn stage(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let room = kit::rest(ui);
        let phone = ctx.phone;
        // A phone reads everything at the top, the pad under the thumb; the desktop, played from the keyboard, keeps
        // the scramble at the top and its figures at the bottom, the time between them.
        let wide = |r: Rect| Rect::from_center_size(r.center(), vec2(r.width().min(820.0), r.height()));
        let (top, bottom) = if phone {
            let ((), used) = kit::place(ui, room, Align::Min, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(18.0);
                self.scrambles(ui, ctx);
                ui.add_space(16.0);
                self.figures(ui, ctx, out);
            });
            (room.top() + used.y, room.bottom())
        } else {
            let head = wide(Rect::from_min_size(room.min, vec2(room.width(), 104.0)));
            kit::place(ui, head, Align::Center, |ui| kit::middle(ui, "scramble", |ui| self.scrambles(ui, ctx)));
            let key = egui::Id::unique("figures-height");
            let h: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(150.0);
            let foot = wide(Rect::from_min_max(pos2(room.left(), room.bottom() - h), room.max));
            let ((), used) = kit::place(ui, foot, Align::Min, |ui| self.figures(ui, ctx, out));
            if (used.y - h).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(key, used.y));
                ui.ctx().request_discard("the figures were measured");
            }
            (head.bottom(), foot.top())
        };
        let pad = Rect::from_min_max(pos2(room.left(), top), pos2(room.right(), bottom));
        // Everything to read is at the top; the rest of the stage is the pad, left free for the thumb.
        if let Some(stop) = self.multi {
            kit::place(ui, pad, Align::Center, |ui| self.multi_ask(ui, stop, ctx, out));
            return;
        }
        // On a phone the tools and the verdict sit under the thumb, at the foot of the pad; while a solve runs their
        // place is part of the pad.
        let foot = if phone { 46.0 + 10.0 + kit::tool_size() } else { 0.0 };
        let middle = Rect::from_min_max(pad.min, pos2(pad.right(), pad.bottom() - foot - if phone { 10.0 } else { 0.0 }));
        let (began, ended) = kit::hold(ui, middle, "timer-pad");
        if began { out.push(Msg::Press) }
        if ended { out.push(Msg::Release) }
        kit::place(ui, middle, Align::Center, |ui| {
            kit::middle(ui, "time", |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                let at = self.time(ui, ctx);
                if let Some(p) = self.party { kit::confetti(ui.ctx(), at, p, if phone { 0.7 } else { 1.0 }) }
                self.under(ui, ctx);
                kit::tx(ui, self.hint(ctx), 13.0, 400, ink3());
            })
        });
        if phone && self.chrome() > 0.5 {
            let tools_row = Rect::from_min_max(pos2(pad.left(), pad.bottom() - foot), pos2(pad.right(), pad.bottom() - foot + kit::tool_size()));
            kit::place(ui, tools_row, Align::Max, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for tool in self.tools(ctx).into_iter().rev() { tool(ui, out) }
                });
            });
            let verdict = Rect::from_min_max(pos2(pad.left(), pad.bottom() - 46.0), pad.max);
            kit::place(ui, verdict, Align::Min, |ui| self.verdict(ui, ctx, out));
        }
    }

    /// The scramble, the new one sliding in over the one it replaces.
    fn scrambles(&self, ui: &mut Ui, ctx: &Ctx) {
        let a = self.chrome();
        let phone = ctx.phone;
        if Self::mode(ctx) == "multi-blind" {
            let n = self.scramble.lines().count();
            ui.spacing_mut().item_spacing.y = 4.0;
            tx(ui, tf("{0} cubes, {0} scrambles", &[&n]), 18.0, 600, fade(ink(), a));
            tx(ui, t("The scrambles are in the session drawer."), 14.0, 400, fade(ink3(), a));
            return;
        }
        let s = self.swap.value.clamp(0.0, 1.0);
        let width = ui.available_width();
        let layout = |text: &str, alpha: f32| {
            let long = text.len() > 180;
            let size = if phone { if long { 14.5 } else { 20.0 } } else if long { 18.0 } else if text.len() > 90 { 22.0 } else { 27.0 };
            // Moves stand apart; the line is centred on the desktop, where it is long enough.
            let words = text.replace(' ', if phone { "\u{2004}" } else { "\u{2002}" });
            let mut job = egui::text::LayoutJob::simple(words, egui::FontId::new(size, crate::theme::text(600)), fade(ink(), alpha).into(), width);
            job.halign = if phone { Align::Min } else { Align::Center };
            for section in &mut job.sections { section.format.line_height = Some(size * 1.5) }
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let now = layout(&self.scramble, s * a);
        let before = layout(&self.previous, (1.0 - s) * a);
        let (rect, _) = ui.allocate_exact_size(vec2(width, now.size().y), Sense::hover());
        let x = if phone { rect.left() } else { rect.center().x };
        ui.painter().galley(pos2(x, rect.top() - 6.0 * s), before, egui::Color32::WHITE);
        ui.painter().galley(pos2(x, rect.top() + 8.0 * (1.0 - s)), now, egui::Color32::WHITE);
    }

    /// What there is to read under the scramble: the averages, the last solves, the last solve's verdict, the session.
    fn figures(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let a = self.chrome();
        let phone = ctx.phone;
        ui.spacing_mut().item_spacing.y = 0.0;
        if !phone {
            ui.vertical_centered(|ui| self.verdict(ui, ctx, out));
            ui.add_space(14.0);
        }
        // The averages, in a closed box, a hairline between each.
        let values = self.values(&ctx.store);
        let numbers: Vec<(String, Option<f64>)> = if qbix_core::puzzles::round_format(&Self::context(ctx).event_id()) == "ao5" { vec![("Ao5".into(), last_average(&values, 5)), ("Ao12".into(), last_average(&values, 12)), (t("Best"), best(&values))] } else { vec![("Mo3".into(), mo3(&values)), (t("Mean"), mean(&values)), (t("Best"), best(&values))] };
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), if phone { 56.0 } else { 62.0 }), Sense::hover());
        crate::surface::boxed(ui.painter(), rect, 12.0, fade(sunken(), a), fade(line(), a));
        let w = rect.width() / 3.0;
        for (i, (label, v)) in numbers.into_iter().enumerate() {
            let cell = Rect::from_min_size(rect.min + vec2(w * i as f32, 0.0), vec2(w, rect.height()));
            if i > 0 { ui.painter().vline(cell.left(), cell.y_range(), egui::Stroke::new(1.0, fade(line(), a))); }
            let top = crate::press::galley(ui, label, 12.0, 400, fade(ink3(), a), f32::INFINITY);
            let big = crate::press::galley(ui, fmt_time(v), if phone { 22.0 } else { 26.0 }, 600, fade(ink(), a), f32::INFINITY);
            let y = cell.center().y - (top.size().y + 1.0 + big.size().y) / 2.0;
            ui.painter().galley(pos2(cell.left() + 14.0, y), top.clone(), egui::Color32::WHITE);
            ui.painter().galley(pos2(cell.left() + 14.0, y + top.size().y + 1.0), big, egui::Color32::WHITE);
        }
        // The last five solves of the session, the newest first: each opens its solve.
        let last: Vec<&Solve> = self.current_session(&ctx.store).map_or_else(Vec::new, |id| ctx.store.solves_of(id).rev().take(5).collect());
        if !last.is_empty() {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let each = (ui.available_width() - 6.0 * (last.len() - 1) as f32) / last.len() as f32;
                for (i, s) in last.iter().enumerate() {
                    let bits = vec![Bit::Text(fmt_time(s.value()), if phone { 15.0 } else { 17.0 }, 600, fade(if i == 0 { ink() } else { ink2() }, a))];
                    if press(Look::Soft, bits).width(W::Fixed(each)).height(if phone { 36.0 } else { 40.0 }).radius(10.0).padding(0.0, 0.0).opacity(a).id(("last", s.id)).show(ui).clicked() { out.push(Msg::Drawer(Some(Pane::Solve(s.id)))) }
                }
            });
        }
        if Self::mode(ctx) == "multi-blind" && !matches!(self.timer.phase, Phase::Running) {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                tx1(ui, t("Cubes"), 13.0, 400, fade(ink3(), a));
                let mut cubes = self.cubes.clone();
                ui.allocate_ui(vec2(64.0, 32.0), |ui| if kit::field(ui, "2", &mut cubes).changed() { out.push(Msg::Cubes(cubes)) });
            });
        }
        if phone {
            let session = self.current_session(&ctx.store);
            let n = session.map_or(0, |s| ctx.store.solves_of(s).count());
            let bits = vec![Bit::Text(format!("{} · {}", session_title(&ctx.store, session), qbix_core::i18n::plural(n, "{0} solve", "{0} solves")), 13.0, 400, fade(ink3(), a)), Bit::Fill, Bit::Icon(icon::CHEVRON_RIGHT, 14.0, fade(ink3(), a))];
            if press(Look::Ghost, bits).width(W::Fill).height(40.0).padding(0.0, 0.0).opacity(a).show(ui).clicked() { out.push(Msg::Drawer(Some(Pane::Session))) }
        }
    }

    /// The verdict of the last solve, while it is the one shown; the next scramble; deleting it.
    fn verdict(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let a = self.chrome();
        let phone = ctx.phone;
        let h = if phone { 42.0 } else { 36.0 };
        let last = self.last(&ctx.store).filter(|_| matches!(self.timer.phase, Phase::Idle | Phase::Stopped) && self.multi.is_none());
        let tool = |ui: &mut Ui, glyph: char, tip: String, m: Option<Msg>, out: &mut Vec<Msg>| {
            let r = press(kit::tool_look(), vec![Bit::Icon(glyph, 18.0, fade(ink3(), a))]).width(W::Fixed(h)).height(h).radius(9.0).padding(0.0, 0.0).opacity(a).enabled(m.is_some()).show(ui);
            if kit::hint(r, tip).clicked() && let Some(m) = m { out.push(m) }
        };
        let segs = |ui: &mut Ui, width: f32, out: &mut Vec<Msg>| {
            let gap = if phone { 2.0 } else { 6.0 };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (label, p) in [("OK", Penalty::None), ("+2", Penalty::Plus2), ("DNF", Penalty::Dnf)] {
                    let on = last.is_some_and(|l| l.penalty == p);
                    let bits = vec![Bit::Text(label.into(), 14.0, 500, fade(if on { ink() } else { ink3() }, a))];
                    if press(Look::Tab { on }, bits).width(W::Fixed((width - 2.0 * gap) / 3.0)).height(if phone { h - 6.0 } else { h }).radius(9.0).padding(0.0, 0.0).opacity(a).enabled(last.is_some()).show(ui).clicked() && let Some(l) = last { out.push(Msg::Penalty(l.id, p)) }
                }
            });
        };
        let next = (a > 0.5).then_some(Msg::Next);
        let delete = last.map(|l| Msg::Delete(l.id));
        if phone {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                // The track as tall as the buttons beside it, its segments 3 inside it.
                let width = ui.available_width() - 2.0 * (h + 8.0);
                let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
                crate::surface::fill(ui.painter(), rect, 15.0, track());
                kit::place(ui, rect.shrink(3.0), Align::Min, |ui| segs(ui, width - 6.0, out));
                tool(ui, icon::NEXT, t("New scramble"), next, out);
                tool(ui, icon::TRASH, t("Delete"), delete, out);
            });
            return;
        }
        ui.allocate_ui(vec2(360.0, h), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                segs(ui, 360.0 - 2.0 * (h + 4.0), out);
                tool(ui, icon::NEXT, t("New scramble"), next, out);
                tool(ui, icon::TRASH, t("Delete"), delete, out);
            });
        });
    }

    /// The time: the running time, the inspection's countdown, or the last solve.
    fn time(&self, ui: &mut Ui, ctx: &Ctx) -> Rect {
        let running = matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready);
        // Running, the time stays in ink: the accent is for what is pressed.
        let live = ink();
        let (digits, colour) = match self.timer.inspection_elapsed(self.now) {
            Some(gone) => {
                let left = INSPECTION.as_secs() as i64 - gone.as_secs() as i64;
                (if left > 0 { left.to_string() } else if left > -2 { "+2".into() } else { "DNF".into() }, if left > 3 { ink() } else { warn() })
            }
            None if self.timer.phase == Phase::Running && ctx.store.settings.hide_running => (t("Solving"), live),
            None if self.timer.phase == Phase::Running => (fmt_time(Some(self.timer.elapsed(self.now) as f64)), live),
            None if running => (fmt_time(Some(self.timer.elapsed(self.now) as f64)), ink()),
            None => (self.last(&ctx.store).map_or("0.00".into(), |l| fmt_solve(l.time_ms, l.penalty)), ink()),
        };
        // Held, the time turns red; ready, green.
        let colour = mix(mix(colour, bad(), self.hold.value), ok(), self.ready.value);
        let size = if ctx.phone { 112.0 } else { 200.0 } * if digits.chars().any(char::is_alphabetic) || digits.len() > 7 { 0.5 } else if digits.len() > 5 { 0.8 } else { 1.0 };
        // A record jumps a little as it lands, and settles.
        let pop = self.party.filter(|_| !running).map_or(1.0, |p| 1.0 + 0.08 * (-5.0 * p).exp() * (13.0 * p).cos());
        let g = ui.fonts_mut(|f| f.layout_no_wrap(digits, egui::FontId::new(size * pop, display(600)), colour.into()));
        // As tall as the digits: the line's room above and below them is not the time's.
        let (rect, _) = ui.allocate_exact_size(vec2(g.size().x / pop, size), Sense::hover());
        ui.painter().galley(rect.center() - g.size() / 2.0, g, egui::Color32::WHITE);
        rect
    }

    /// Under the time while it runs: the memorisation of a blindfolded solve, the phases so far.
    fn under(&self, ui: &mut Ui, ctx: &Ctx) {
        // The last solve a record: said under it, in the accent, until the next one.
        if matches!(self.timer.phase, Phase::Idle | Phase::Stopped) && self.record.is_some() && self.record == self.last(&ctx.store).map(|l| l.id) {
            let row = crate::press::RowLayout::new(ui, vec![Bit::Icon(icon::TROPHY, 15.0, acc_ink()), Bit::Text(t("New personal best"), 14.0, 600, acc_ink())], 7.0, f32::INFINITY);
            let (rect, _) = ui.allocate_exact_size(row.size() + vec2(28.0, 0.0) + vec2(0.0, 32.0 - row.size().y), Sense::hover());
            crate::surface::fill(ui.painter(), rect, 16.0, acc_tint());
            row.paint(ui.painter(), rect.shrink2(vec2(14.0, 0.0)));
            return;
        }
        match (self.memo, Self::mode(ctx) == "blindfolded" && self.timer.phase == Phase::Running) {
            (Some(m), true) => {
                tx(ui, tf("Memorised in {0}", &[&fmt_time(Some(m as f64))]), 15.0, 600, ok());
            }
            (None, true) => {
                tx(ui, t("Any key when memorised"), 15.0, 500, ink3());
            }
            _ if self.timer.phase == Phase::Running && !self.splits.is_empty() => {
                tx(ui, self.splits.iter().enumerate().map(|(i, s)| format!("{} {}", tf("Phase {0}", &[&(i + 1)]), fmt_time(Some(*s as f64)))).collect::<Vec<_>>().join(" · "), 15.0, 500, ink3());
            }
            _ => {}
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
                let values = self.values(&ctx.store);
                kit::cols(ui, ctx.phone, "fmc", out, |ui, _| intro(ui, "1:00:00".into(), ink()), |ui, out| {
                    ui.spacing_mut().item_spacing.y = 24.0;
                    kit::sec(ui, t("Your results"), None, |ui| kit::stats(ui, vec![(t("Mean"), fmt_moves(mean_moves(&values))), (t("Best"), fmt_moves(best(&values))), (t("Attempts"), values.len().to_string())]));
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
            Pane::Cross => kit::scroll(ui, "cross", |ui| egui::Frame::new().inner_margin(egui::Margin { right: 10, ..Default::default() }).show(ui, |ui| {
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
        let values = self.values(&ctx.store);
        let n = values.len();
        let best_value = best(&values);
        let ao5 = rolling(&values, 5);
        let solves: Vec<(usize, &Solve)> = self.current_session(&ctx.store).map_or_else(Vec::new, |s| ctx.store.solves_of(s).enumerate().collect());
        ui.spacing_mut().item_spacing.y = 18.0;
        let three: Vec<(&str, Option<f64>)> = if qbix_core::puzzles::round_format(&Self::context(ctx).event_id()) == "ao5" { vec![("ao50", last_average(&values, 50)), ("ao100", last_average(&values, 100)), ("mean", mean(&values))] } else { vec![("best", best_value), ("mean", mean(&values)), ("solves", Some(n as f64 * 1000.0))] };
        ui.columns(3, |cols| {
            for (col, (label, v)) in cols.iter_mut().zip(three) { kit::stat(col, fmt_time(v), t(label), 22.0, ink()) }
        });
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
                        crate::charts::trend(ui, &values, &rolling(&values, 12.min(n.max(3))), false, 96.0);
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
                        egui::Frame::new().inner_margin(egui::Margin { right: 10, ..Default::default() }).show(ui, |ui| {
                            for &(i, s) in solves.iter().rev().take(200) {
                                let colour = match s.penalty {
                                    Penalty::Dnf => bad(),
                                    _ if s.value() == best_value => ok(),
                                    _ => ink(),
                                };
                                if solve_row(ui, i, s, colour, ao5[i], false, 32.0) { out.push(Msg::Drawer(Some(Pane::Solve(s.id)))) }
                            }
                        });
                    });
                }
            },
        );
    }

    fn solves_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let values = self.values(&ctx.store);
        let ao5 = rolling(&values, 5);
        let solves: Vec<&Solve> = self.current_session(&ctx.store).map_or_else(Vec::new, |s| ctx.store.solves_of(s).collect());
        if solves.is_empty() {
            kit::middle(ui, "no-solves", |ui| kit::empty(ui, t("No times yet"), t("Your solves of this session will be listed here.")));
            return;
        }
        kit::scroll(ui, "all-solves", |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::Frame::new().inner_margin(egui::Margin { right: 12, ..Default::default() }).show(ui, |ui| {
                for (i, s) in solves.iter().enumerate().rev().take(1000) {
                    let colour = match s.penalty {
                        Penalty::Dnf => bad(),
                        Penalty::Plus2 => warn(),
                        _ => ink(),
                    };
                    if solve_row(ui, i, s, colour, ao5[i], s.comment.is_some(), 36.0) { out.push(Msg::Drawer(Some(Pane::Solve(s.id)))) }
                }
            });
        });
    }

    /// A solve's detail: its verdict, what was measured, its scramble, a comment, sharing, deleting. The statistics
    /// show it too.
    pub fn solve_view(&self, ui: &mut Ui, id: i64, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(s) = ctx.store.get(id) else {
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
        let sessions: Vec<_> = ctx.store.sessions_of("playground", c).rev().collect();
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
                    egui::Frame::new().inner_margin(egui::Margin { right: 10, ..Default::default() }).show(ui, |ui| {
                        kit::rows(ui, |ui| {
                            for s in sessions {
                                let values: Vec<Option<f64>> = ctx.store.solves_of(s.id).map(Solve::value).collect();
                                let on = Some(s.id) == current;
                                let sub = format!("{} · {} {} · {} {}", qbix_core::i18n::plural(values.len(), "{0} solve", "{0} solves"), t("best"), fmt_time(best(&values)), t("mean"), fmt_time(mean(&values)));
                                let mut line = kit::line(session_title(&ctx.store, Some(s.id))).sub(sub);
                                if on { line = line.right(|ui| { kit::icon_label(ui, icon::CHECK, 15.0, ink()); }) } else { line = line.on(true) }
                                if line.show(ui) { out.push(Msg::Switch(s.id)) }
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
    s.name.clone().unwrap_or_else(|| tf("Session of {0}", &[&date::short(store.solves_of(s.id).next().map_or_else(|| date::parse(&s.created_at).unwrap_or(0), |x| x.at()))]))
}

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
