//! The timer: the scramble, the time, three numbers and the button. The session, every solve, one solve's detail and
//! the sessions wait in the drawer. Blindfolded solves split the memorisation, Fewest Moves gets its hour and its
//! written solution, Multi-Blind its cubes. Every motion is a spring.
use crate::charts::Trend;
use crate::ctx::{Ctx, ToastAction};
use crate::icon::{self, icon};
use crate::page::{Drawer, View};
use crate::picker;
use crate::press::{Look, press};
use crate::shell;
use crate::spring::Spring;
use crate::theme::*;
use crate::ui::{self, tx};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{Space, canvas, column, container, float, mouse_area, row, stack, text};
use iced::{Alignment, Color, Element, Length, Padding, Task, Vector};
use qbix_core::puzzles::Context;
use qbix_core::store::{NewSolve, Solve, Store};
use qbix_core::time::{Penalty, best, fmt_solve, fmt_time, last_average, mean, rolling};
use qbix_core::timer::{INSPECTION, Phase, Stop, Timer};
use qbix_core::{date, t, tf};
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
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pane {
    Session,
    Solves,
    Solve(i64),
    Sessions,
    /// A time typed instead of timed.
    Entry,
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
    trend: canvas::Cache,
}

fn seed() -> u64 { qbix_core::store::now_ms().rotate_left(17) ^ 0x9e37_79b9_7f4a_7c15 }

impl Page {
    /// Draws its charts again, in the theme's new colours.
    pub fn restyle(&mut self) { self.trend.clear(); }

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
            menu: Spring::smooth(0.0),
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
            trend: canvas::Cache::new(),
        };
        match std::env::var("QBIX_STATE").as_deref() {
            Ok("session") => page.open = Some(true),
            Ok("solves") => (page.open, page.pane) = (Some(true), Pane::Solves),
            Ok("sessions") => (page.open, page.pane) = (Some(true), Pane::Sessions),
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

    pub fn step(&mut self, dt: f32, now: Instant, ctx: &mut Ctx) -> (bool, Task<Msg>) {
        self.now = now;
        let mut moving = false;
        for s in [&mut self.menu, &mut self.focus, &mut self.swap, &mut self.hold, &mut self.ready] {
            moving |= s.step(dt);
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
        ctx.store.add(Some(session), &c, new);
        ctx.changed();
        self.trend.clear();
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
        let phases: usize = ctx.store.settings.pref("timer.phases").and_then(|p| p.parse().ok()).unwrap_or(1);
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
                }
            }
            Msg::Next => task = self.next_scramble(ctx),
            Msg::Penalty(id, p) => {
                if let Some(s) = ctx.store.get(id) {
                    let p = if s.penalty == p { Penalty::None } else { p };
                    ctx.store.set_penalty(id, p);
                    ctx.changed();
                    self.trend.clear();
                }
            }
            Msg::Delete(id) => {
                self.removed = ctx.store.remove(id);
                ctx.changed();
                self.trend.clear();
                if self.pane == Pane::Solve(id) { self.pane = Pane::Solves }
                ctx.toast_with(t("Solve deleted"), ToastAction::UndoDelete);
                if self.last(&ctx.store).is_none() || self.timer.phase == Phase::Stopped { self.timer.reset() }
            }
            Msg::Drawer(Some(p)) if self.is_open(ctx) && self.pane == p => self.open = Some(false),
            Msg::Drawer(Some(p)) => {
                self.pane = p;
                self.open = Some(true);
                self.comment = None;
                self.name = None;
            }
            Msg::Drawer(None) if self.menu_open && ctx.phone => self.menu_open = false,
            Msg::Drawer(None) => self.open = Some(false),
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
                    self.trend.clear();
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
                self.trend.clear();
                self.timer.reset();
                ctx.toast(t("New session"));
            }
            Msg::Switch(id) => {
                let key = qbix_core::store::context_key(Self::context(ctx));
                ctx.store.current.insert(key, id);
                ctx.changed();
                self.trend.clear();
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
                self.trend.clear();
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
                self.trend.clear();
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
                self.trend.clear();
            }
            Msg::Share(server) => {
                let api = ctx.api();
                return Task::perform(crate::ctx::spawn(move || api.post::<serde_json::Value>(&format!("solves/{server}/share"), &serde_json::json!({}))), Msg::Shared);
            }
            Msg::Shared(r) => match r {
                Ok(v) => {
                    let link = format!("{}/s/{}", ctx.store.settings.server, v["token"].as_str().unwrap_or(""));
                    ctx.toast(t("Link copied: anyone can open it"));
                    return iced::clipboard::write(link);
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
            self.trend.clear();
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
                } else if modifiers.command() && key.as_ref() == Key::Character("z") {
                    self.undo(ctx);
                } else if !modifiers.command() && !modifiers.alt() {
                    match key.as_ref() {
                        Key::Character("s") => return self.update(Msg::Drawer(Some(Pane::Session)), ctx),
                        Key::Character("e") => return self.update(Msg::Menu(true), ctx),
                        Key::Character("n") => return self.update(Msg::Next, ctx),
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

    pub fn set_inspection(&mut self, on: bool, hold_ms: u64) {
        self.timer.inspection = on;
        self.timer.hold = Duration::from_millis(hold_ms);
    }

    fn is_open(&self, ctx: &Ctx) -> bool { self.open.unwrap_or(!ctx.phone) }

    fn chrome(&self) -> f32 { 1.0 - self.focus.value.clamp(0.0, 1.0) }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let a = self.chrome();
        let c = Self::context(ctx);
        let comp = ctx.store.settings.pref("timer.tab") == Some("comp") && !Self::attempt_mode(ctx);
        let body: Element<'a, Msg> = if Self::attempt_mode(ctx) { self.fewest_moves(ctx) } else if comp { self.comp_view(ctx) } else { self.stage(ctx) };
        // What is being solved opens its menu: in the title's place on the desktop, first under the thumb on a phone,
        // whose top is left to the scramble.
        let mut view = View::new(if ctx.phone { String::new() } else { t("Timer") }, body);
        // A phone chooses its puzzle from the round button's menu, and keeps the tools over the verdict, in the pad;
        // an attempt, which has no pad, keeps them in the row over the capsule.
        if ctx.phone {
            view.more = Some((t("Puzzle and scramble"), c.label(), Msg::Menu(true)));
            if Self::attempt_mode(ctx) { view.tools = self.tools(ctx) }
        } else {
            view.lead = Some(picker::button(c.label(), self.menu_open, a, Msg::Menu(!self.menu_open)));
            view.tools = self.tools(ctx);
        }
        view.chrome = a;
        view.drawer = Some(self.drawer(ctx));
        // On the desktop the menu drops under the title; a phone shows it in its bottom sheet.
        if self.menu.value > 0.002 && !ctx.phone {
            view.overlay = Some(shell::popover(false, picker::menu(c, Msg::Pick, Length::Fixed(470.0)), self.menu.value, Msg::Menu(false), 76.0, (ctx.width - 148.0 - 482.0).max(16.0)));
        }
        view
    }

    /// Entering a time, the competition round, the session.
    fn tools<'a>(&'a self, ctx: &'a Ctx) -> Vec<Element<'a, Msg>> {
        let a = self.chrome();
        let comp = ctx.store.settings.pref("timer.tab") == Some("comp") && !Self::attempt_mode(ctx);
        let tool = |glyph: char, on: bool, tip: String, m: Msg| ui::hint(press(if on { Look::Tonal } else { ui::tool_look() }, icon(glyph, 18.0, fade(if on { acc_ink() } else { ink3() }, a))).width(ui::tool_size()).height(ui::tool_size()).radius(10.0).padding(0).opacity(a).on_press(m), tip, iced::widget::tooltip::Position::Bottom);
        let mut tools: Vec<Element<'a, Msg>> = vec![tool(icon::PENCIL, self.is_open(ctx) && self.pane == Pane::Entry, t("Enter a time"), Msg::Drawer(Some(Pane::Entry)))];
        if !Self::attempt_mode(ctx) { tools.push(tool(icon::FLAG, comp, t("Competition round"), Msg::Comp(!comp))) }
        tools.push(tool(if ctx.phone { icon::PANEL_BOTTOM } else { icon::PANEL_RIGHT }, self.is_open(ctx) && self.pane == Pane::Session, t("Session"), Msg::Drawer(Some(Pane::Session))));
        tools
    }

    /// Comp sim: the round's attempts at the top, its result once they are in.
    fn comp_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let event = Self::context(ctx).event_id();
        let format = qbix_core::puzzles::round_format(&event);
        let count = if format == "ao5" { 5 } else { 3 };
        let Some((session, _)) = self.round else {
            let all: Vec<Option<f64>> = ctx.store.solves_in(Self::context(ctx)).map(Solve::value).collect();
            let record = if format == "ao5" { rolling(&all, 5).into_iter().flatten().reduce(f64::min) } else { best(&all) };
            return container(column![
                ui::empty(icon::TROPHY, t("A round, as in competition"), tf("{0} attempts with the WCA's inspection, then your result: {1}.", &[&count, &format])),
                ui::small(tf("Your record: {0}", &[&fmt_time(record)])),
                ui::button(Look::Primary, None, t("Start the round"), false).on_press(Msg::StartRound),
            ].spacing(22).align_x(Alignment::Center)).center(Length::Fill).into();
        };
        let solves: Vec<&Solve> = ctx.store.solves_of(session).collect();
        let values: Vec<Option<f64>> = solves.iter().map(|s| s.value()).collect();
        let cells = row((0..count).map(|i| {
            let v = solves.get(i).map_or("·".into(), |s| fmt_solve_of(s));
            let on = i == solves.len();
            container(column![tx((i + 1).to_string(), 11.0, 400, ink3()), tx(v, 15.0, 600, ink())].spacing(1).align_x(Alignment::Center)).width(Length::Fill).padding([9, 4]).style(move |_| container::Style { background: on.then(|| acc_tint().into()), border: iced::Border { radius: if i == 0 || i + 1 == count { 10.0 } else { 0.0 }.into(), width: 1.0, color: if on { acc_edge() } else { line() } }, ..Default::default() }).into()
        }));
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
            return column![
                cells,
                container(column![ui::small(t(if format == "bo3" { "Best" } else if format == "ao5" { "Average of 5" } else { "Mean of 3" })), text(fmt_time(result)).size(if ctx.phone { 84.0 } else { 120.0 }).font(display(600)).color(ink()).line_height(1.0), tx(versus.0, 15.0, 500, versus.1), ui::small(tf("Best single {0}", &[&fmt_time(best(&values))]))].spacing(8).align_x(Alignment::Center)).center(Length::Fill),
                row![ui::button(Look::Soft, None, t("Back to practice"), false).on_press(Msg::Comp(false)), ui::button(Look::Primary, None, t("Another round"), false).on_press(Msg::StartRound)].spacing(8).align_y(Alignment::Center),
            ]
            .spacing(16)
            .align_x(Alignment::Center)
            .height(Length::Fill)
            .into();
        }
        column![cells, self.stage(ctx)].spacing(12).height(Length::Fill).into()
    }

    fn stage<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        // Everything to read is at the top; the rest of the stage is the pad, left free for the thumb.
        let pad: Element<'a, Msg> = match self.multi {
            Some(stop) => self.multi_ask(stop, ctx),
            None => {
                let middle = container(column![self.time(ctx), self.under(ctx), tx(self.hint(ctx), 13.0, 400, ink3())].spacing(10).align_x(Alignment::Center)).center(Length::Fill);
                // On a phone the tools and the verdict sit under the thumb, at the foot of the pad; while a solve runs their place
                // is part of the pad.
                let content: Element<'a, Msg> = if !ctx.phone { middle.into() } else if self.chrome() > 0.5 { column![middle, row![Space::new().width(Length::Fill)].extend(self.tools(ctx)).spacing(8), self.verdict(ctx)].spacing(10).into() } else { column![middle, Space::new().height(46.0 + 10.0 + ui::tool_size())].into() };
                mouse_area(content).on_press(Msg::Press).on_release(Msg::Release).into()
            }
        };
        let (scramble, figures) = self.info(ctx);
        let wide = |e: Element<'a, Msg>| container(container(e).max_width(820)).width(Length::Fill).center_x(Length::Fill);
        // A phone reads everything at the top, the pad under the thumb; the desktop, played from the keyboard, keeps
        // the scramble at the top and its figures at the bottom, the time between them.
        if ctx.phone { column![scramble, figures, pad].height(Length::Fill).into() } else { column![wide(scramble), pad, wide(figures)].height(Length::Fill).into() }
    }

    fn scramble_text<'a>(&self, s: &str, alpha: f32, ctx: &Ctx) -> Element<'a, Msg> {
        let long = s.len() > 180;
        let size = if ctx.phone { if long { 14.5 } else { 20.0 } } else if long { 18.0 } else if s.len() > 90 { 22.0 } else { 27.0 };
        // Moves stand apart; the line is centred on the desktop, where it is long enough.
        text(s.replace(' ', if ctx.phone { "\u{2004}" } else { "\u{2002}" })).size(size).line_height(1.5).font(crate::theme::text(600)).color(fade(ink(), alpha)).align_x(if ctx.phone { Alignment::Start } else { Alignment::Center }).width(Length::Fill).into()
    }

    /// What there is to read: the scramble, then the figures (the averages, the last solves, the last solve's
    /// verdict, the session).
    fn info<'a>(&'a self, ctx: &'a Ctx) -> (Element<'a, Msg>, Element<'a, Msg>) {
        let a = self.chrome();
        let phone = ctx.phone;
        let s = self.swap.value.clamp(0.0, 1.0);
        let scrambles: Element<'a, Msg> = if Self::mode(ctx) == "multi-blind" {
            let n = self.scramble.lines().count();
            column![tx(tf("{0} cubes, {0} scrambles", &[&n]), 18.0, 600, fade(ink(), a)), tx(t("The scrambles are in the session drawer."), 14.0, 400, fade(ink3(), a))].spacing(4).align_x(if phone { Alignment::Start } else { Alignment::Center }).width(Length::Fill).into()
        } else {
            // The current scramble first: a stack takes the size of its first layer.
            stack![float(self.scramble_text(&self.scramble, s * a, ctx)).translate(move |_, _| Vector::new(0.0, 8.0 * (1.0 - s))), float(self.scramble_text(&self.previous, (1.0 - s) * a, ctx)).translate(move |_, _| Vector::new(0.0, -6.0 * s))].into()
        };
        let scrambles = container(scrambles).width(Length::Fill).height(if phone { Length::Shrink } else { Length::Fixed(104.0) }).align_y(if phone { Alignment::Start } else { Alignment::Center }).padding(Padding { top: if phone { 18.0 } else { 0.0 }, bottom: if phone { 16.0 } else { 0.0 }, ..Padding::ZERO });

        // The averages, in a closed box, a hairline between each.
        let values = self.values(&ctx.store);
        let numbers: Vec<(String, Option<f64>)> = if qbix_core::puzzles::round_format(&Self::context(ctx).event_id()) == "ao5" { vec![("Ao5".into(), last_average(&values, 5)), ("Ao12".into(), last_average(&values, 12)), (t("Best"), best(&values))] } else { vec![("Mo3".into(), mo3(&values)), (t("Mean"), mean(&values)), (t("Best"), best(&values))] };
        let mut stats = row![].height(if phone { 56 } else { 62 });
        for (i, (label, v)) in numbers.into_iter().enumerate() {
            if i > 0 { stats = stats.push(container(Space::new()).width(1).height(Length::Fill).style(move |_| container::Style { background: Some(fade(line(), a).into()), ..Default::default() })) }
            stats = stats.push(container(column![tx(label, 12.0, 400, fade(ink3(), a)), tx(fmt_time(v), if phone { 22.0 } else { 26.0 }, 600, fade(ink(), a))].spacing(1)).width(Length::Fill).center_y(Length::Fill).padding([0, 14]));
        }

        let mut col = column![];
        if !phone { col = col.push(container(self.verdict(ctx)).width(Length::Fill).center_x(Length::Fill)).push(Space::new().height(14)) }
        col = col.push(ui::boxed(stats, a));
        // The last five solves of the session, the newest first: each opens its solve.
        let last: Vec<Element<'a, Msg>> = self.current_session(&ctx.store).map_or_else(Vec::new, |id| ctx.store.solves_of(id).rev().take(5).enumerate().map(|(i, s)| press(Look::Soft, tx(fmt_time(s.value()), if phone { 15.0 } else { 17.0 }, 600, fade(if i == 0 { ink() } else { ink2() }, a))).width(Length::Fill).height(if phone { 36 } else { 40 }).radius(10.0).padding(0).opacity(a).on_press(Msg::Drawer(Some(Pane::Solve(s.id)))).into()).collect());
        if !last.is_empty() { col = col.push(Space::new().height(8)).push(row(last).spacing(6)) }
        if Self::mode(ctx) == "multi-blind" && !matches!(self.timer.phase, Phase::Running) {
            col = col.push(container(row![tx(t("Cubes"), 13.0, 400, fade(ink3(), a)), ui::field("2", &self.cubes, Msg::Cubes).width(64).padding([5, 10])].spacing(8).align_y(Alignment::Center)).padding(ui::padding_top(10.0)));
        }
        if phone {
            let session = self.current_session(&ctx.store);
            let n = session.map_or(0, |s| ctx.store.solves_of(s).count());
            col = col.push(press(Look::Ghost, row![tx(format!("{} · {}", session_title(&ctx.store, session), qbix_core::i18n::plural(n, "{0} solve", "{0} solves")), 13.0, 400, fade(ink3(), a)), Space::new().width(Length::Fill), icon(icon::CHEVRON_RIGHT, 14.0, fade(ink3(), a))].align_y(Alignment::Center)).width(Length::Fill).height(40).padding(0).opacity(a).on_press(Msg::Drawer(Some(Pane::Session))));
        }
        (scrambles.into(), col.into())
    }

    /// The verdict of the last solve, while it is the one shown; the next scramble; deleting it.
    fn verdict<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let a = self.chrome();
        let phone = ctx.phone;
        let h = if phone { 42 } else { 36 };
        let last = self.last(&ctx.store).filter(|_| matches!(self.timer.phase, Phase::Idle | Phase::Stopped) && self.multi.is_none());
        let seg = |label: &'static str, p: Penalty| -> Element<'a, Msg> {
            let on = last.is_some_and(|l| l.penalty == p);
            press(Look::Tab { on }, tx(label, 14.0, 500, fade(if on { ink() } else { ink3() }, a))).width(Length::Fill).height(if phone { h - 6 } else { h }).radius(9.0).padding(0).opacity(a).on_press_maybe(last.map(|l| Msg::Penalty(l.id, p))).into()
        };
        let tool = |glyph: char, tip: String, m: Option<Msg>| ui::hint(press(ui::tool_look(), icon(glyph, 18.0, fade(ink3(), a))).width(h).height(h).radius(9.0).padding(0).opacity(a).on_press_maybe(m), tip, iced::widget::tooltip::Position::Bottom);
        let segs = row![seg("OK", Penalty::None), seg("+2", Penalty::Plus2), seg("DNF", Penalty::Dnf)].spacing(if phone { 2 } else { 6 });
        if phone { return row![ui::track(segs).width(Length::Fill), tool(icon::NEXT, t("New scramble"), (a > 0.5).then_some(Msg::Next)), tool(icon::TRASH, t("Delete"), last.map(|l| Msg::Delete(l.id)))].spacing(8).align_y(Alignment::Center).into() }
        row![segs.width(Length::Fill), tool(icon::NEXT, t("New scramble"), (a > 0.5).then_some(Msg::Next)), tool(icon::TRASH, t("Delete"), last.map(|l| Msg::Delete(l.id)))].spacing(4).width(360).into()
    }

    /// The time: the running time, the inspection's countdown, or the last solve.
    fn time<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let running = matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready);
        // Running, the time takes the accent by night; by day it stays in ink, the accent being too light to read.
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
        text(digits).size(size).font(display(600)).color(colour).line_height(1.0).into()
    }

    /// Under the time while it runs: the memorisation of a blindfolded solve, the phases so far.
    fn under<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        match (self.memo, Self::mode(ctx) == "blindfolded" && self.timer.phase == Phase::Running) {
            (Some(m), true) => tx(tf("Memorised in {0}", &[&fmt_time(Some(m as f64))]), 15.0, 600, ok()).into(),
            (None, true) => tx(t("Any key when memorised"), 15.0, 500, ink3()).into(),
            _ if self.timer.phase == Phase::Running && !self.splits.is_empty() => tx(self.splits.iter().enumerate().map(|(i, s)| format!("{} {}", tf("Phase {0}", &[&(i + 1)]), fmt_time(Some(*s as f64)))).collect::<Vec<_>>().join(" · "), 15.0, 500, ink3()).into(),
            _ => Space::new().height(0).into(),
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
    fn multi_ask<'a>(&'a self, stop: Stop, ctx: &'a Ctx) -> Element<'a, Msg> {
        let attempted = self.scramble.lines().count();
        let ok = self.solved.parse::<usize>().is_ok_and(|s| s <= attempted);
        container(
            column![
                text(fmt_time(Some(stop.ms as f64))).size(if ctx.phone { 72.0 } else { 120.0 }).font(display(600)).color(ink()),
                ui::body(tf("How many of the {0} cubes are solved?", &[&attempted])),
                row![ui::field("0", &self.solved, Msg::Solved).on_submit(Msg::SaveMulti).width(90), press(Look::Primary, tx(t("Save"), 14.0, 600, on_acc())).height(40).padding([0, 22]).on_press_maybe(ok.then_some(Msg::SaveMulti))].spacing(10).align_y(Alignment::Center),
            ]
            .spacing(16)
            .align_x(Alignment::Center),
        )
        .center(Length::Fill)
        .into()
    }

    /// Fewest Moves: an hour to find the shortest solution, written then counted.
    fn fewest_moves<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let big = |text: String, colour: Color| tx(text, if ctx.phone { 60.0 } else { 84.0 }, 600, colour);
        let scramble = ui::sec(t("Scramble"), None, tx(self.scramble.replace(' ', "\u{2004}"), 16.0, 600, ink()));
        let note = ui::small(t("One hour to write a solution. Qbix checks that it solves the scramble and counts the moves."));
        match self.fmc {
            None => {
                let values = self.values(&ctx.store);
                let side = column![ui::sec(t("Your results"), None, ui::stats(vec![(t("Mean"), fmt_moves(mean_moves(&values))), (t("Best"), fmt_moves(best(&values))), (t("Attempts"), values.len().to_string())])), row![ui::button(Look::Primary, None, t("Start the attempt"), false).on_press(Msg::StartAttempt), ui::button(Look::Soft, Some(icon::NEXT), t("New scramble"), false).on_press(Msg::Next)].spacing(8)].spacing(24);
                ui::cols(ctx.phone, column![big("1:00:00".into(), ink()), note, scramble].spacing(24), side)
            }
            Some(start) => {
                let left = 3600i64 - (self.now - start).as_secs() as i64;
                let moves = fmc_count(&self.scramble, &self.solution);
                let state: (String, Color) = match moves {
                    Some(n) => (tf("{0} moves · solves the cube", &[&n]), ok()),
                    None if self.solution.trim().is_empty() => (t("Write your solution"), ink3()),
                    None => (t("This does not solve the cube yet"), warn()),
                };
                let side = ui::sec(t("Your solution"), None, column![
                    ui::field("R U R' F…", &self.solution, Msg::Solution).on_submit(Msg::Submit).size(17.0),
                    tx(state.0, 14.0, 500, state.1),
                    row![ui::button(Look::Primary, None, t("Submit"), false).on_press_maybe(moves.map(|_| Msg::Submit)), ui::button(Look::Danger, None, t("Give up (DNF)"), false).on_press(Msg::GiveUp)].spacing(8),
                ].spacing(12));
                ui::cols(ctx.phone, column![big(format!("{}:{:02}", left.max(0) / 60, left.max(0) % 60), if left < 300 { warn() } else { ink() }), note, scramble].spacing(24), side)
            }
        }
    }

    fn drawer<'a>(&'a self, ctx: &'a Ctx) -> Drawer<'a, Msg> {
        let session = self.current_session(&ctx.store);
        let n = session.map_or(0, |s| ctx.store.solves_of(s).count());
        if ctx.phone && self.menu_open {
            return Drawer { open: true, key: "pick".into(), title: t("Puzzle and scramble"), sub: None, back: None, close: Msg::Menu(false), body: ui::scroll(picker::menu(Self::context(ctx), Msg::Pick, Length::Fill)).height(Length::Fill).into() };
        }
        let (title, sub, back, body): (String, Option<String>, Option<Msg>, Element<'a, Msg>) = match self.pane {
            Pane::Entry => (t("Enter a time"), None, None, self.entry_view()),
            Pane::Session => (session_title(&ctx.store, session), Some(qbix_core::i18n::plural(n, "{0} solve", "{0} solves")), None, self.session_view(ctx)),
            Pane::Solves => (t("All solves"), Some(n.to_string()), Some(Msg::Drawer(Some(Pane::Session))), self.solves_view(ctx)),
            Pane::Solve(id) => (ctx.store.get(id).map_or_else(|| t("Solve"), |s| fmt_solve_of(s)), ctx.store.get(id).map(|s| date::with_time(s.at())), Some(Msg::Drawer(Some(Pane::Solves))), self.solve_view(id, ctx)),
            Pane::Sessions => (t("Sessions"), Some(Self::context(ctx).label()), Some(Msg::Drawer(Some(Pane::Session))), self.sessions_view(ctx)),
        };
        Drawer { open: self.is_open(ctx), key: format!("{:?}", self.pane), title, sub, back, close: Msg::Drawer(None), body }
    }

    /// A time typed instead of timed: it joins the session with the scramble shown.
    fn entry_view<'a>(&'a self) -> Element<'a, Msg> {
        let ok = parse_typed(&self.typed).is_some();
        column![
            ui::field("12.34", &self.typed, Msg::Typed).on_submit(Msg::SaveTyped).size(26.0).padding([14, 16]),
            ui::small(t("Accepted: 12.34, 1:02.30, 12.34+ for a +2, DNF.")),
            press(Look::Primary, tx(t("Add to session"), 14.0, 600, on_acc())).height(40).on_press_maybe(ok.then_some(Msg::SaveTyped)),
            Space::new().height(12),
            ui::label(t("Scramble for this solve")),
            tx(self.scramble.clone(), 15.0, 500, ink2()),
        ]
        .spacing(10)
        .into()
    }

    fn session_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let values = self.values(&ctx.store);
        let n = values.len();
        let stat = |label: &'static str, v: Option<f64>| container(ui::stat(fmt_time(v), t(label), 22.0, ink())).width(Length::Fill).center_x(Length::Fill);
        let best_value = best(&values);
        let ao5 = rolling(&values, 5);
        let solves: Vec<(usize, &Solve)> = self.current_session(&ctx.store).map_or_else(Vec::new, |s| ctx.store.solves_of(s).enumerate().collect());
        let rows = column(solves.iter().rev().take(200).map(|&(i, s)| {
            let colour = match s.penalty {
                Penalty::Dnf => bad(),
                _ if s.value() == best_value => ok(),
                _ => ink(),
            };
            column![press(Look::Ghost, row![tx(format!("{}", i + 1), 13.0, 400, ink3()).width(32), tx(fmt_solve_of(s), 15.0, 500, colour), Space::new().width(Length::Fill), tx(fmt_time(ao5[i]), 14.0, 400, ink3()), icon(icon::CHEVRON_RIGHT, 14.0, ink3())].spacing(8).align_y(Alignment::Center)).width(Length::Fill).height(42).radius(0.0).padding(0).on_press(Msg::Drawer(Some(Pane::Solve(s.id)))), ui::rule()].into()
        }));
        let trend: Element<'a, Msg> = if n >= 2 {
            canvas(OwnedTrend { times: values.clone(), averages: rolling(&values, 12.min(n.max(3))), cache: &self.trend }).width(Length::Fill).height(96).into()
        } else {
            container(ui::small(t("Two solves draw a trend"))).height(96).center_y(96).into()
        };
        let list: Element<'a, Msg> = if Self::mode(ctx) == "multi-blind" {
            ui::scroll(column(self.scramble.lines().enumerate().map(|(i, l)| row![tx(format!("{}", i + 1), 13.5, 600, ink3()).width(26), tx(l.to_string(), 13.5, 500, ink2())].into())).spacing(6)).height(Length::Fill).into()
        } else if solves.is_empty() {
            container(ui::small(t("No times yet"))).height(Length::Fill).into()
        } else {
            ui::scroll(column![ui::rule(), rows].padding(Padding { right: 10.0, ..Padding::ZERO })).height(Length::Fill).into()
        };
        let three = if qbix_core::puzzles::round_format(&Self::context(ctx).event_id()) == "ao5" { row![stat("ao50", last_average(&values, 50)), stat("ao100", last_average(&values, 100)), stat("mean", mean(&values))] } else { row![stat("best", best_value), stat("mean", mean(&values)), stat("solves", Some(n as f64 * 1000.0)).width(Length::Fill)] };
        column![
            three,
            list,
            column![ui::label(t("Trend")), trend].spacing(10),
            row![
                press(Look::Soft, row![icon(icon::LAYERS, 16.0, ink()), tx(t("Sessions"), 14.0, 600, ink())].spacing(8).align_y(Alignment::Center)).width(Length::Fill).height(40).on_press(Msg::Drawer(Some(Pane::Sessions))),
                press(Look::Soft, row![icon(icon::LIST, 16.0, ink()), tx(t("All solves"), 14.0, 600, ink())].spacing(8).align_y(Alignment::Center)).width(Length::Fill).height(40).on_press(Msg::Drawer(Some(Pane::Solves))),
            ]
            .spacing(8),
        ]
        .spacing(18)
        .height(Length::Fill)
        .into()
    }

    fn solves_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let values = self.values(&ctx.store);
        let ao5 = rolling(&values, 5);
        let solves: Vec<&Solve> = self.current_session(&ctx.store).map_or_else(Vec::new, |s| ctx.store.solves_of(s).collect());
        if solves.is_empty() { return container(ui::empty(icon::TIMER, t("No times yet"), t("Your solves of this session will be listed here."))).center(Length::Fill).into() }
        let rows = column(solves.iter().enumerate().rev().take(1000).map(|(i, s)| {
            let colour = match s.penalty {
                Penalty::Dnf => bad(),
                Penalty::Plus2 => warn(),
                _ => ink(),
            };
            column![press(Look::Ghost, row![tx(format!("{}", i + 1), 13.0, 400, ink3()).width(36), tx(fmt_solve_of(s), 15.0, 500, colour), if s.comment.is_some() { Element::from(icon(icon::PENCIL, 13.0, ink3())) } else { Space::new().into() }, Space::new().width(Length::Fill), tx(fmt_time(ao5[i]), 14.0, 400, ink3()), icon(icon::CHEVRON_RIGHT, 14.0, ink3())].spacing(8).align_y(Alignment::Center))
                .width(Length::Fill)
                .height(42)
                .radius(0.0)
                .padding(0)
                .on_press(Msg::Drawer(Some(Pane::Solve(s.id)))), ui::rule()]
                .into()
        }));
        ui::scroll(rows.padding(Padding { right: 12.0, ..Padding::ZERO })).height(Length::Fill).into()
    }

    /// A solve's detail: its verdict, what was measured, its scramble, a comment, sharing, deleting. The statistics
    /// show it too.
    pub fn solve_view<'a>(&'a self, id: i64, ctx: &'a Ctx) -> Element<'a, Msg> {
        let Some(s) = ctx.store.get(id) else { return ui::small(t("This solve was deleted.")).into() };
        let comment = self.comment.as_ref().filter(|c| c.0 == id).map_or_else(|| s.comment.clone().unwrap_or_default(), |c| c.1.clone());
        let editing = self.comment.as_ref().is_some_and(|c| c.0 == id);
        let mut details = column![].spacing(6);
        if let Some(m) = s.memo_ms { details = details.push(ui::small(tf("Memorisation {0} · execution {1}", &[&fmt_time(Some(m as f64)), &fmt_time(Some(s.time_ms.saturating_sub(m) as f64))]))) }
        if let Some(m) = s.moves { details = details.push(ui::small(tf("{0} moves", &[&m]))) }
        if let (Some(a), Some(b)) = (s.cubes_solved, s.cubes_attempted) { details = details.push(ui::small(tf("{0} of {1} cubes solved", &[&a, &b]))) }
        if let Some(sp) = &s.splits {
            let mut last = 0;
            let phases: Vec<String> = sp.iter().chain(std::iter::once(&s.time_ms)).enumerate().map(|(i, end)| {
                let d = end.saturating_sub(last);
                last = *end;
                format!("{} {}", tf("Phase {0}", &[&(i + 1)]), fmt_time(Some(d as f64)))
            }).collect();
            details = details.push(ui::small(phases.join(" · ")));
        }
        if let Some(sol) = &s.solution {
            let turns = qbix_core::analysis::read(sol);
            let steps = turns.as_ref().and_then(|tr| qbix_core::analysis::cfop(s.scramble.as_deref().unwrap_or(""), tr));
            match steps {
                Some(st) => details = details.push(ui::small(st.iter().map(|x| format!("{} {}", t(&x.name), fmt_time(x.ms.map(|m| m as f64)))).collect::<Vec<_>>().join(" · "))),
                None => details = details.push(ui::small(sol.split_whitespace().map(|w| w.split('@').next().unwrap_or("")).collect::<Vec<_>>().join(" "))),
            }
        }
        column![
            verdict(id, s.penalty, 1.0, 34.0),
            details,
            ui::sec(t("Scramble"), None, tx(s.scramble.clone().unwrap_or_default(), 15.0, 600, ink())),
            ui::sec(t("Comment"), None, column![ui::field(&t("Add a comment"), &comment, move |c| Msg::Comment(id, c)).on_submit(Msg::SaveComment), if editing { Element::from(row![ui::button(Look::Soft, None, t("Save"), true).on_press(Msg::SaveComment)]) } else { Space::new().into() }].spacing(8)),
            ui::sec(t("Share"), None, ui::rows(vec![ui::line(t("Public link")).sub(if ctx.store.signed_in() { t("Copies a link anyone can open") } else { t("Sign in to share a solve") }).right(ui::button(Look::Soft, Some(icon::SHARE), t("Copy"), true).on_press_maybe(s.server_id.filter(|_| ctx.store.signed_in()).map(Msg::Share))).into()])),
            ui::fill(),
            ui::button(Look::Danger, Some(icon::TRASH), t("Delete solve"), false).width(Length::Fill).on_press(Msg::Delete(id)),
        ]
        .spacing(22)
        .height(Length::Fill)
        .into()
    }

    fn sessions_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let c = Self::context(ctx);
        let current = self.current_session(&ctx.store);
        let sessions: Vec<_> = ctx.store.sessions_of("playground", c).rev().collect();
        let name = self.name.clone().unwrap_or_else(|| current.and_then(|id| ctx.store.session_row(id)).and_then(|s| s.name.clone()).unwrap_or_default());
        let list = column(sessions.into_iter().map(|s| {
            let values: Vec<Option<f64>> = ctx.store.solves_of(s.id).map(Solve::value).collect();
            let on = Some(s.id) == current;
            let title = session_title(&ctx.store, Some(s.id));
            let sub = format!("{} · {} {} · {} {}", qbix_core::i18n::plural(values.len(), "{0} solve", "{0} solves"), t("best"), fmt_time(best(&values)), t("mean"), fmt_time(mean(&values)));
            {
                let mut line = ui::line(title).sub(sub);
                if on { line = line.right(icon(icon::CHECK, 15.0, ink())) } else { line = line.on(Some(Msg::Switch(s.id))) }
                Element::from(line)
            }
        }));
        column![
            ui::sec(t("Name of this session"), None, row![ui::field(&t("Session name"), &name, Msg::Rename).on_submit(Msg::SaveName), ui::button(Look::Soft, None, t("Rename"), false).on_press_maybe(self.name.as_ref().map(|_| Msg::SaveName))].spacing(8).align_y(Alignment::Center)),
            ui::scroll(column![ui::rule(), list].padding(Padding { right: 10.0, ..Padding::ZERO })).height(Length::Fill),
            row![ui::button(Look::Danger, Some(icon::TRASH), t("Delete"), false).on_press_maybe(current.map(Msg::DeleteSession)), ui::button(Look::Soft, Some(icon::PLUS), t("New session"), false).width(Length::Fill).on_press(Msg::NewSession)].spacing(8),
        ]
        .spacing(20)
        .height(Length::Fill)
        .into()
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

/// A solve's verdict, OK, +2 or DNF, as segments: the one it has raised.
fn verdict<'a>(id: i64, penalty: Penalty, a: f32, height: f32) -> Element<'a, Msg> {
    let seg = |label: String, glyph: Option<char>, p: Penalty| -> Element<'a, Msg> {
        let on = penalty == p;
        let colour = fade(if on { ink() } else { ink2() }, a);
        let mut content = row![].spacing(6).align_y(Alignment::Center);
        if let Some(g) = glyph.filter(|_| on) { content = content.push(icon(g, 14.0, colour)) }
        press(Look::Tab { on }, content.push(tx(label, 13.5, if on { 650 } else { 500 }, colour))).height(height).radius(9.0).padding([0, 20]).opacity(a).on_press(Msg::Penalty(id, p)).into()
    };
    ui::track(row![seg("OK".into(), Some(icon::CHECK), Penalty::None), seg("+2".into(), None, Penalty::Plus2), seg("DNF".into(), None, Penalty::Dnf)].spacing(2)).into()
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

struct OwnedTrend<'a> {
    times: Vec<Option<f64>>,
    averages: Vec<Option<f64>>,
    cache: &'a canvas::Cache,
}

impl canvas::Program<Msg> for OwnedTrend<'_> {
    type State = ();
    fn draw(&self, state: &(), renderer: &iced::Renderer, theme: &iced::Theme, bounds: iced::Rectangle, cursor: iced::mouse::Cursor) -> Vec<canvas::Geometry> {
        canvas::Program::<Msg>::draw(&Trend { times: &self.times, averages: &self.averages, axis: false, cache: self.cache }, state, renderer, theme, bounds, cursor)
    }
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
