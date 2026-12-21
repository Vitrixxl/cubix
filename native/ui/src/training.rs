//! The training: cases in a round (those picked, learned, whole sets or the recommended ones), the steps of a method
//! (the cross, an EOLine… at a set number of moves, with their optimal solutions), recognition as flash cards, and the
//! review of the cases due (spaced repetition). The cases' figures and the choice wait in the drawer.
use crate::ctx::Ctx;
use crate::diagram;
use crate::icon;
use crate::kit::{self, tx, tx1};
use crate::page::{Drawer, View, piece};
use crate::press::{Bit, Look, W, press};
use crate::shell;
use crate::spring::Spring;
use crate::task::Task;
use crate::task::keyboard::{self, Key, key::Named};
use crate::theme::*;
use egui::{Align, Margin, Rect, Ui, pos2, vec2};
use qbix_core::catalog::{Case, catalog};
use qbix_core::modules::{self, Module};
use qbix_core::puzzles::Context;
use qbix_core::store::NewSolve;
use qbix_core::time::{Penalty, fmt_solve, fmt_time};
use qbix_core::timer::{Phase, Stop, Timer};
use qbix_core::training::{self, CaseStats};
use qbix_core::{routine, steps, t, tf};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// The daily training: its modules, and the one running.
    Daily,
    /// A daily module's average: never a tab of its own.
    Average,
    Cases,
    Steps,
    Recognition,
    Review,
    Blind,
    /// The modules, ready-made or made here.
    Modules,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Kind(Kind),
    Press,
    Release,
    Next,
    Reveal,
    Drawer(Option<Pane>),
    Menu(bool),
    Puzzle(String),
    /// The cases of a round.
    Pool(Vec<String>),
    ToggleSet(String),
    /// One case more or less among those trained.
    ToggleCase(String),
    RandomAuf,
    Penalty(Penalty),
    Delete,
    Target(String),
    Moves(u32),
    Scrambled(u64, String),
    Solutions(u64, Vec<(String, String)>),
    /// A recognition case done: its time stops.
    Recognised,
    /// Back to the case or the scramble before.
    Back,
    Seconds(u32),
    /// How the cases come: random, least, slowest, due.
    Order(String),
    /// The daily training: a module chosen or not, started (None: the next one to do), stopped.
    Module(String),
    Start(Option<String>),
    /// A module opened to be changed (None: a new one), its draft as it is now, kept, left as it was, deleted.
    ModuleEdit(Option<String>),
    ModuleDraft(Box<Module>),
    ModuleSave,
    ModuleCancel,
    ModuleDelete(String),
    /// A tab's training starts, in its zen mode.
    Begin,
    Stop,
    /// One of the daily training's settings.
    Set(&'static str, String),
    /// A set the daily recognition draws from, or not.
    RecogSet(String),
    Found(bool),
    /// The training's setup: opened again, its method, a set to learn or not, the time a day, its step, its end.
    SetupOpen,
    SetupMethod(String),
    SetupSet(String),
    SetupTime(u8),
    SetupModule(&'static str),
    SetupStep(u8),
    SetupDone,
    SetupSkip,
    SetupOpenClose,
    AvgPenalty(Penalty),
    AvgDelete,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pane {
    Choose,
    ByCase,
    /// The cases of a set, to choose one by one.
    Set(&'static str),
    /// The sets of a daily module: `learn` or `recog`.
    Sets(&'static str),
    /// The daily training's settings.
    Daily,
}

/// A case or a scramble left for the next one, as it was: what going back brings again.
struct Past {
    current: Option<String>,
    scramble: String,
    auf: String,
    revealed: bool,
    solutions: Option<Vec<(String, String)>>,
    last: Option<i64>,
}

pub struct Page {
    /// The cases and scrambles of this training before the one shown, the last one last.
    past: Vec<Past>,
    timer: Timer,
    current: Option<String>,
    previous: Option<String>,
    scramble: String,
    /// The random U turn the case was given: its undoing comes before the algorithm shown.
    auf: String,
    revealed: bool,
    last: Option<i64>,
    session: Option<i64>,
    asked: u64,
    solutions: Option<Vec<(String, String)>>,
    shown_at: Instant,
    /// Recognition: each case of this session, how long it took to be recognised and done (ms) and whether its seconds
    /// ran out before; and when the last answer showed.
    tries: Vec<training::RecogTry>,
    answered_at: Instant,
    /// Recognition with a smart cube: whether the case stands on the cube yet (its time runs from then).
    armed: bool,
    known: usize,
    missed: usize,
    open: bool,
    pane: Pane,
    menu: Spring,
    menu_open: bool,
    focus: Spring,
    hold: Spring,
    ready: Spring,
    swap: Spring,
    now: Instant,
    stats: HashMap<String, CaseStats>,
    stats_revision: u64,
    /// The daily module running.
    module: Option<&'static str>,
    /// The training just ended: its figures show.
    recap: bool,
    /// A tab's training started: the window is the training's alone.
    zen: bool,
    /// The settings' module (`Settings::module`) is being edited, not run.
    editing: bool,
    /// The module running: how much of it is done (tries or seconds), when it was last counted, its solves.
    done: u32,
    counted_at: Instant,
    solves: Vec<i64>,
    /// The setup open again, or begun (a puzzle without a plan shows it from its defaults until then).
    setup: Option<Setup>,
}

/// The training's setup, a question a step: the method, the sets to learn in it, the time a day.
#[derive(Clone)]
struct Setup {
    step: u8,
    method: String,
    sets: Vec<String>,
    time: u8,
    modules: Vec<&'static str>,
}

impl Setup {
    /// From what is set already: the method of the algorithms, the plan, else the method's main sets not learned yet.
    fn new(ctx: &Ctx) -> Self {
        let puzzle = Page::puzzle(ctx);
        let method = Page::method(ctx).map_or_else(String::new, |m| m.id.clone());
        let sets = routine::plan(&ctx.store, &puzzle).filter(|p| !p.is_empty()).unwrap_or_else(|| Self::main_sets(ctx, &method));
        let time = match routine::recog_goal(&ctx.store) { (false, n) if n <= 10 => 0, (false, n) if n >= 50 => 2, (true, m) if m >= 5 => 2, _ => 1 };
        let chosen: Vec<&str> = routine::MODULES.iter().map(|m| m.0).filter(|m| routine::in_daily(&ctx.store, m)).collect();
        let modules = if chosen.is_empty() { vec!["learn", "recog"] } else { chosen };
        Self { step: 0, method, sets, time, modules }
    }

    /// The modules a method trains: Cross + 1 only where a solve begins with the cross.
    fn offered(&self) -> impl Iterator<Item = &'static (&'static str, &'static str)> + '_ {
        routine::MODULES.iter().filter(|(m, _)| *m != "cross" || matches!(self.method.as_str(), "cfop" | "beginner"))
    }

    /// The modules kept: those chosen that the method trains, and new cases only with sets to learn.
    fn kept(&self) -> Vec<&'static str> { self.offered().map(|m| m.0).filter(|m| self.modules.contains(m) && (*m != "learn" || !self.sets.is_empty())).collect() }

    /// The sets a method's steps name, but those beyond it, without those already learned.
    fn main_sets(ctx: &Ctx, method: &str) -> Vec<String> {
        let puzzle = Page::puzzle(ctx);
        let Some(m) = qbix_core::methods::get(&puzzle, method) else { return vec![] };
        m.steps.iter().filter(|s| s.title != "Going further").flat_map(|s| s.sets.iter()).filter(|id| catalog().cases_of_set(id).any(|c| !ctx.store.is_learned(&c.id))).cloned().collect()
    }
}

/// A case drawn over the time, as large as the room it is given.
type Picture<'a> = Box<dyn FnOnce(&mut Ui, egui::Vec2) + 'a>;

fn seed(n: u64) -> u64 { qbix_core::store::now_ms().rotate_left(13) ^ n.wrapping_mul(0x9e37_79b9_7f4a_7c15) }

impl Page {
    pub fn new(ctx: &Ctx) -> Self {
        let mut timer = Timer::new(false);
        timer.hold = Duration::from_millis(ctx.store.settings.hold_ms);
        Self {
            timer,
            current: None,
            previous: None,
            scramble: String::new(),
            auf: String::new(),
            past: Vec::new(),
            revealed: false,
            last: None,
            session: None,
            asked: 0,
            solutions: None,
            shown_at: Instant::now(),
            tries: Vec::new(),
            answered_at: Instant::now(),
            armed: false,
            known: 0,
            missed: 0,
            open: false,
            pane: Pane::Choose,
            menu: Spring::dialog(0.0),
            menu_open: false,
            focus: Spring::smooth(0.0),
            hold: Spring::quick(0.0),
            ready: Spring::quick(0.0),
            swap: Spring::smooth(1.0),
            now: Instant::now(),
            stats: HashMap::new(),
            stats_revision: u64::MAX,
            module: None,
            recap: false,
            zen: false,
            editing: false,
            done: 0,
            counted_at: Instant::now(),
            solves: Vec::new(),
            setup: None,
        }
    }

    fn kind(ctx: &Ctx) -> Kind {
        if let Some(m) = &ctx.store.settings.module {
            return match m.kind.as_str() { "recognition" => Kind::Recognition, "steps" => Kind::Steps, "blind" => Kind::Blind, _ => Kind::Cases };
        }
        match ctx.store.settings.pref("training.kind") {
            Some("steps") => Kind::Steps,
            Some("recognition") => Kind::Recognition,
            Some("review") => Kind::Review,
            Some("blind") => Kind::Blind,
            Some("cases") => Kind::Cases,
            Some("modules") => Kind::Modules,
            _ => Kind::Daily,
        }
    }

    /// How the page behaves: the tab shown, or what the daily module running is made of.
    fn acts(&self, ctx: &Ctx) -> Kind {
        match (Self::kind(ctx), self.module) {
            (Kind::Daily, Some("learn")) => Kind::Cases,
            (Kind::Daily, Some("recog")) => Kind::Recognition,
            (Kind::Daily, Some("cross")) => Kind::Steps,
            (Kind::Daily, Some(_)) => Kind::Average,
            (k, _) => k,
        }
    }

    fn puzzle(ctx: &Ctx) -> String { if let Some(m) = &ctx.store.settings.module { return m.puzzle.clone() } ctx.store.settings.pref("algs.puzzle").unwrap_or("333").to_string() }

    /// The method trained on the puzzle, the one the algorithms show.
    fn method(ctx: &Ctx) -> Option<&'static qbix_core::methods::Method> {
        let p = Self::puzzle(ctx);
        let all = qbix_core::methods::solving(&p);
        let id = ctx.store.settings.pref(&format!("algs.method.{p}")).map(String::from).unwrap_or_else(|| if p == "333" { "cfop".into() } else { String::new() });
        all.iter().find(|m| m.id == id).or(all.first()).copied()
    }

    /// The sets offered to train, under their headings: the method's by its steps, else the puzzle's by stage.
    fn groups(ctx: &Ctx) -> Vec<(String, Vec<&'static qbix_core::catalog::Set>)> {
        let puzzle = Self::puzzle(ctx);
        let of_method = Self::method(ctx).map(|m| qbix_core::methods::sets(m, &puzzle)).unwrap_or_default();
        if !of_method.is_empty() { return of_method.into_iter().map(|(step, sets)| (t(step), sets)).collect() }
        catalog().stages(&puzzle).into_iter().map(|stage| (t(&stage), catalog().sets.iter().filter(|s| s.puzzle() == puzzle && s.stage == stage).collect())).collect()
    }

    /// Whether the setup shows: opened again, or the puzzle has methods and no plan yet.
    fn setting_up(&self, ctx: &Ctx) -> bool {
        self.setup.is_some() || (ctx.store.settings.module.is_none() && routine::plan(&ctx.store, &Self::puzzle(ctx)).is_none() && Self::method(ctx).is_some())
    }

    pub fn pool(ctx: &Ctx) -> Vec<String> {
        let only_learned = Self::only_learned(ctx);
        // A case the catalog no longer has (renamed, removed) is left out.
        Self::picked(ctx).into_iter().filter(|id| catalog().case(id).is_some() && (!only_learned || ctx.store.is_learned(id))).collect()
    }

    /// The cases chosen, learned or not: while the learned ones only are trained, the others wait in it.
    fn picked(ctx: &Ctx) -> Vec<String> { ctx.store.settings.picked().to_vec() }

    /// The cases this round draws from: the pool, or the cases due for a review.
    fn round(&self, ctx: &Ctx) -> Vec<String> {
        if let Some(m) = &ctx.store.settings.module { return m.pool(&ctx.store, &self.stats, qbix_core::store::now_ms() as i64) }
        match (self.acts(ctx), self.module) {
            (_, Some("learn")) => routine::learn_pool(&ctx.store),
            (_, Some("recog")) => routine::recog_pool(&ctx.store, &Self::puzzle(ctx)),
            (Kind::Review, _) => training::due_cases(&ctx.store, &self.stats, qbix_core::store::now_ms() as i64).into_iter().filter(|id| catalog().case(id).is_some_and(|c| c.puzzle() == Self::puzzle(ctx))).collect(),
            _ => Self::pool(ctx),
        }
    }

    fn target(&self, ctx: &Ctx) -> (&'static steps::Spec, u32) {
        if self.module.is_some() { return (steps::spec("xcross").unwrap(), routine::cross_moves(&ctx.store)) }
        let kind = ctx.store.settings.pref("training.steps").unwrap_or("cross-5");
        steps::of_type(kind).unwrap_or_else(|| steps::of_type("cross-5").unwrap())
    }

    fn steps_context(&self, ctx: &Ctx) -> Context {
        let (s, n) = self.target(ctx);
        Context::new("333", "standard", &if s.moves.is_empty() { s.id.to_string() } else { format!("{}-{n}", s.id) })
    }

    pub fn refresh_stats(&mut self, ctx: &Ctx) {
        if self.stats_revision != ctx.store.revision {
            self.stats = training::stats(&ctx.store);
            self.stats_revision = ctx.store.revision;
        }
    }

    /// The page shown: its stats read again, a case or a step ready.
    pub fn enter(&mut self, ctx: &mut Ctx) -> Task<Msg> {
        self.refresh_stats(ctx);
        // Sent to another tab from elsewhere, the module running is left.
        if Self::kind(ctx) != Kind::Daily { self.module = None }
        match self.acts(ctx) {
            Kind::Steps | Kind::Blind | Kind::Average if self.scramble.is_empty() || self.current.is_some() => self.next(ctx),
            Kind::Cases | Kind::Review | Kind::Recognition if self.current.as_ref().is_none_or(|c| !self.round(ctx).contains(c)) => self.next(ctx),
            _ => Task::none(),
        }
    }

    fn next(&mut self, ctx: &mut Ctx) -> Task<Msg> {
        if self.reached(ctx) { return self.finish() }
        if !self.scramble.is_empty() || self.current.is_some() {
            if self.past.len() >= 50 { self.past.remove(0); }
            self.past.push(Past { current: self.current.clone(), scramble: self.scramble.clone(), auf: self.auf.clone(), revealed: self.revealed, solutions: self.solutions.clone(), last: self.last });
        }
        self.revealed = false;
        self.solutions = None;
        self.timer.reset();
        self.last = None;
        self.shown_at = Instant::now();
        self.armed = false;
        self.asked += 1;
        self.swap.set(0.0);
        self.swap.to(1.0);
        if matches!(self.acts(ctx), Kind::Daily | Kind::Modules) {
            self.current = None;
            self.scramble.clear();
            return Task::none();
        }
        if self.acts(ctx) == Kind::Average {
            self.current = None;
            let (asked, seed, c) = (self.asked, seed(self.asked), ctx.store.settings.context.clone());
            return Task::perform(crate::ctx::spawn(move || qbix_core::scramble(&qbix_core::scramble::competition_event(&c), seed)), move |s| Msg::Scrambled(asked, s));
        }
        if self.acts(ctx) == Kind::Blind {
            self.current = None;
            let (asked, seed) = (self.asked, seed(self.asked));
            return Task::perform(crate::ctx::spawn(move || qbix_core::scramble("333bf", seed)), move |s| Msg::Scrambled(asked, s));
        }
        if self.acts(ctx) == Kind::Steps {
            self.current = None;
            let (s, n) = self.target(ctx);
            let (asked, seed) = (self.asked, seed(self.asked));
            return Task::perform(crate::ctx::spawn(move || steps::scramble(s, n, &mut qbix_core::Rng::new(seed))), move |s| Msg::Scrambled(asked, s));
        }
        let round = self.round(ctx);
        if round.is_empty() {
            // A module whose cases are all done (those due) ends there.
            if self.zen && self.done > 0 { return self.finish() }
            self.current = None;
            self.scramble.clear();
            return Task::none();
        }
        let pick = self.draw(&round, ctx);
        self.previous = self.current.take();
        self.current = Some(round[pick].clone());
        let c = catalog().case(&round[pick]).unwrap();
        let random_auf = ctx.store.settings.pref("training.auf") != Some("off");
        let (s, auf) = qbix_core::scramble::case(c, seed(self.asked));
        (self.scramble, self.auf) = if random_auf { (s, auf) } else { (qbix_core::alg::expand(&c.setup), String::new()) };
        Task::none()
    }

    /// Which case of the round comes next, in the order chosen: at random, the least practised first, the slowest
    /// first, or the soonest due. Never the one just done, when there is another.
    fn draw(&self, round: &[String], ctx: &Ctx) -> usize {
        let random = (seed(self.asked) % round.len() as u64) as usize;
        let others = || (0..round.len()).filter(|&i| round.len() == 1 || self.current.as_ref() != Some(&round[i]));
        let stat = |i: usize| self.stats.get(&round[i]);
        let picked = match if self.module.is_some() { "random" } else { ctx.store.settings.order() } {
            "least" => others().min_by_key(|&i| stat(i).map_or(0, |s| s.count)),
            // A case never timed has no mean: it comes first.
            "slowest" => others().max_by(|&a, &b| stat(a).and_then(|s| s.mean).unwrap_or(f64::MAX).total_cmp(&stat(b).and_then(|s| s.mean).unwrap_or(f64::MAX))),
            "due" => others().min_by_key(|&i| stat(i).map_or(0, |s| s.due)),
            _ => others().nth(random % others().count().max(1)),
        };
        picked.unwrap_or(random)
    }

    fn session(&mut self, ctx: &mut Ctx) -> i64 {
        if let Some(s) = self.session.filter(|s| ctx.store.session_row(*s).is_some()) { return s }
        let c = Context::new(&Self::puzzle(ctx), "standard", "case");
        let id = ctx.store.new_session("training", &c, Self::pool(ctx), None);
        self.session = Some(id);
        id
    }

    fn stopped(&mut self, stop: Stop, ctx: &mut Ctx) -> Task<Msg> {
        if self.acts(ctx) == Kind::Average {
            routine::today_mut(&mut ctx.store).avg.push((stop.ms, stop.penalty));
            routine::settle(&mut ctx.store);
            self.revealed = true;
            ctx.changed();
            return if routine::done(&ctx.store, "avg") { self.finish() } else { Task::none() };
        }
        let new = NewSolve { time_ms: stop.ms, penalty: stop.penalty, scramble: Some(self.scramble.clone()), case_id: self.current.clone(), ..Default::default() };
        let id = if self.acts(ctx) == Kind::Steps {
            let c = self.steps_context(ctx);
            let session = ctx.store.session(&c);
            ctx.store.add(Some(session), &c, new)
        } else {
            let session = self.session(ctx);
            let c = Context::new(&Self::puzzle(ctx), "standard", "case");
            ctx.store.add(Some(session), &c, new)
        };
        self.last = Some(id);
        self.revealed = true;
        self.solves.push(id);
        self.count(ctx);
        let ended = self.module == Some("learn") && {
            let ended = routine::learn_tried(&mut ctx.store);
            if routine::today(&ctx.store).learn == routine::LEARN_ALONE { ctx.toast(t("Now among the cases you already know")) }
            ended
        };
        ctx.changed();
        self.refresh_stats(ctx);
        if ended { self.finish() } else { Task::none() }
    }

    /// A daily module starts: its cases drawn, its first try ready.
    fn start(&mut self, id: &str, ctx: &mut Ctx) -> Task<Msg> {
        self.leave(ctx);
        let Some(module) = routine::MODULES.iter().map(|m| m.0).find(|m| *m == id) else { return self.run(id, ctx) };
        let puzzle = Self::puzzle(ctx);
        if module == "learn" && routine::learn_cases(&mut ctx.store, &puzzle).is_empty() {
            ctx.toast(t("Every case of this puzzle is learned"));
            return Task::none();
        }
        self.module = Some(module);
        (self.open, self.recap) = (false, false);
        (self.known, self.missed) = (0, 0);
        self.tries.clear();
        self.current = None;
        self.scramble.clear();
        self.past.clear();
        self.next(ctx)
    }

    /// A module runs, as a tab's training does, with its settings: from where it was left today when the daily training
    /// asks for it.
    fn run(&mut self, id: &str, ctx: &mut Ctx) -> Task<Msg> {
        let Some(m) = modules::find(&ctx.store, id) else { return Task::none() };
        self.refresh_stats(ctx);
        if m.has_cases() && m.pool(&ctx.store, &self.stats, qbix_core::store::now_ms() as i64).is_empty() {
            ctx.toast(t(if m.from == "due" { "Nothing to review today" } else { "This module has no case to train yet: learn some first" }));
            return Task::none();
        }
        let (n, of) = routine::progress(&ctx.store, id);
        let begun = if Self::kind(ctx) == Kind::Daily && n < of && m.goal > 0 { n } else { 0 };
        ctx.store.settings.module = Some(m);
        self.session = None;
        self.current = None;
        self.scramble.clear();
        let task = self.update(Msg::Begin, ctx);
        self.done = begun;
        task
    }

    /// Out of any module, as of any training running: what is shown is the tab's again.
    pub fn leave(&mut self, ctx: &mut Ctx) {
        (self.module, self.recap, self.zen, self.editing) = (None, false, false, false);
        if ctx.store.settings.module.take().is_some() {
            self.session = None;
            self.current = None;
            self.scramble.clear();
        }
    }

    /// A try of the module running, or the time since the one before (two minutes at most: one may have walked away).
    fn count(&mut self, ctx: &mut Ctx) {
        let Some((id, minutes)) = ctx.store.settings.module.as_ref().filter(|_| self.zen).map(|m| (m.id.clone(), m.minutes)) else { return };
        let by = if minutes { self.counted_at.elapsed().as_secs().min(120) as u32 } else { 1 };
        self.counted_at = Instant::now();
        self.done += by;
        routine::add(&mut ctx.store, &id, by);
    }

    /// Whether the module running has had what it asks for.
    fn reached(&self, ctx: &Ctx) -> bool { self.zen && ctx.store.settings.module.as_ref().is_some_and(|m| m.goal > 0 && self.done >= m.amount()) }

    /// Whether a state is planned in the head, then said found or missed, rather than solved against the time.
    fn planned(&self, ctx: &Ctx) -> bool { self.module == Some("cross") || (self.zen && self.acts(ctx) == Kind::Steps && ctx.store.settings.pref("training.check") == Some("on")) }

    /// The module running is done for today: its figures, and the next one only when it is asked for.
    fn finish(&mut self) -> Task<Msg> {
        self.module = None;
        self.zen = false;
        self.current = None;
        self.scramble.clear();
        self.timer.reset();
        // The figures, and what follows when something does: the next module is never started unasked.
        self.recap = true;
        Task::none()
    }

    pub fn step(&mut self, dt: f32, now: Instant, ctx: &mut Ctx) -> (bool, Task<Msg>) {
        self.now = now;
        let mut moving = false;
        // Out of sight a while (the app left, its window hidden), the time stands still.
        if dt > 1.0 {
            let away = Duration::from_secs_f32(dt);
            (self.shown_at, self.answered_at, self.counted_at) = (self.shown_at + away, self.answered_at + away, self.counted_at + away);
        }
        for s in [&mut self.menu, &mut self.focus, &mut self.hold, &mut self.ready, &mut self.swap] {
            moving |= s.step(dt);
        }
        let mut task = Task::none();
        if let Some(stop) = self.timer.tick(now) { task = self.stopped(stop, ctx) }
        // Recognition: the card turns over once its seconds are gone.
        // Recognition: with a time per case, the answer shows once it is gone, then the next case comes; without,
        // the time runs until it is stopped, by a smart cube solved when one is connected.
        if self.acts(ctx) == Kind::Recognition && self.current.is_some() && (self.zen || self.module.is_some()) {
            let seconds = Self::seconds(ctx);
            // Frames keep coming through a change of case too: without them its time would only move with the pointer.
            moving |= !self.revealed || seconds > 0;
            if self.revealed {
                if seconds > 0 && now - self.answered_at >= Self::pause(ctx) { task = self.recog_next(ctx) }
            } else if seconds > 0 && now - self.shown_at >= Duration::from_secs(seconds as u64) {
                task = self.recognised(now, true, ctx);
            } else if let Some(cube) = ctx.smart.cube.as_ref().filter(|_| seconds == 0) {
                if !self.armed && cube.same_up_to_turning(&Self::case_state(&self.scramble)) {
                    (self.armed, self.shown_at) = (true, now);
                } else if self.armed && cube.is_solved() {
                    task = self.recognised(now, false, ctx);
                }
            }
        }
        self.follow();
        (moving || self.timer.needs_ticks(), task)
    }

    /// The time a recognition case shows for; none (0): until it is stopped.
    fn seconds(ctx: &Ctx) -> u32 { ctx.store.settings.pref("training.seconds").and_then(|s| s.parse().ok()).unwrap_or(0) }

    /// With a time per case, how long its answer stays before the next one comes.
    fn pause(ctx: &Ctx) -> Duration { Duration::from_secs_f32(ctx.store.settings.pref("training.pause").and_then(|s| s.parse().ok()).filter(|s| (0.0..=60.0).contains(s)).unwrap_or(1.5)) }

    /// The cube once a case is set up on a solved one.
    fn case_state(scramble: &str) -> qbix_core::cube::Cube {
        let mut cube = qbix_core::cube::Cube::solved(3);
        cube.apply(scramble);
        cube
    }

    /// A recognition case stopped, or its seconds gone (`out`): its answer shows, its time counted.
    fn recognised(&mut self, now: Instant, out: bool, ctx: &mut Ctx) -> Task<Msg> {
        let Some(case) = self.current.clone().filter(|_| !self.revealed) else { return Task::none() };
        let ms = if out { Self::seconds(ctx) as u64 * 1000 } else { (now - self.shown_at).as_millis() as u64 };
        (self.revealed, self.answered_at) = (true, now);
        // Kept with those before from its first case on: a session cut short is not lost.
        if self.tries.is_empty() { ctx.store.recognition.push(training::RecogSession { at: qbix_core::store::now_ms() as i64, tries: vec![] }) }
        self.tries.push((case, ms, out));
        if let Some(s) = ctx.store.recognition.last_mut() { s.tries.clone_from(&self.tries) }
        self.count(ctx);
        if self.module == Some("recog") {
            let d = routine::today_mut(&mut ctx.store);
            d.recog += 1;
            d.recog_known += 1;
            // A case left open does not count for more than half a minute.
            d.recog_ms += ms.min(30_000);
            routine::settle(&mut ctx.store);
        }
        ctx.changed();
        Task::none()
    }

    /// The next recognition case, or the end of the daily module once it has had its count.
    fn recog_next(&mut self, ctx: &mut Ctx) -> Task<Msg> {
        if self.module == Some("recog") && routine::done(&ctx.store, "recog") { return self.finish() }
        self.next(ctx)
    }

    fn follow(&mut self) {
        let phase = self.timer.phase;
        self.hold.to((phase == Phase::Holding) as u8 as f32);
        self.ready.to((phase == Phase::Ready) as u8 as f32);
        self.focus.to((phase == Phase::Running) as u8 as f32);
    }

    /// Whether a try is being timed: the whole window then stops it.
    pub fn running(&self) -> bool { self.timer.phase == Phase::Running }
    pub fn busy(&self) -> bool { matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready) }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        let now = Instant::now();
        self.now = now;
        let mut task = Task::none();
        match msg {
            Msg::Kind(k) => {
                self.leave(ctx);
                ctx.store.settings.set_pref("training.kind", match k { Kind::Daily | Kind::Average => "daily", Kind::Cases => "cases", Kind::Steps => "steps", Kind::Recognition => "recognition", Kind::Review => "review", Kind::Blind => "blind", Kind::Modules => "modules" });
                ctx.changed();
                self.current = None;
                self.scramble.clear();
                task = self.enter(ctx);
            }
            Msg::Press if !self.zen && self.module.is_none() => {}
            Msg::Press if self.menu_open || matches!(self.acts(ctx), Kind::Recognition | Kind::Daily | Kind::Modules) || self.planned(ctx) => {}
            Msg::Press => {
                // After a solve, a press only goes on to the next case: it is seen before a hold starts its time.
                if self.goes_on() {
                    task = self.next(ctx);
                } else if let Some(stop) = self.timer.press(now) {
                    task = self.stopped(stop, ctx)
                }
            }
            Msg::Release => {
                if let Some(stop) = self.timer.release(now) { task = self.stopped(stop, ctx) }
            }
            // A press meant for the case whose time just ran out does not skip its answer.
            Msg::Next if self.acts(ctx) == Kind::Recognition && self.tries.last().is_some_and(|x| x.2) && now - self.answered_at < Duration::from_millis(400) => {}
            Msg::Next if self.acts(ctx) == Kind::Recognition => task = self.recog_next(ctx),
            Msg::Next => {
                // A memo has no time to stop: the next one asked says it is done.
                if self.acts(ctx) == Kind::Blind && !self.scramble.is_empty() {
                    self.count(ctx);
                    ctx.changed();
                }
                task = self.next(ctx)
            }
            // No state drawn yet: its solutions would be those of a solved cube.
            Msg::Reveal if self.acts(ctx) == Kind::Steps && self.scramble.is_empty() => {}
            Msg::Reveal => {
                self.revealed = !self.revealed;
                if self.acts(ctx) == Kind::Steps && self.solutions.is_none() {
                    let (s, _) = self.target(ctx);
                    let (asked, scramble) = (self.asked, self.scramble.clone());
                    task = Task::perform(crate::ctx::spawn(move || steps::solutions(&scramble, s, 4)), move |r| Msg::Solutions(asked, r));
                }
            }
            Msg::Drawer(Some(p)) if self.open && self.pane == p => self.open = false,
            Msg::Drawer(Some(p)) => {
                self.pane = p;
                self.open = true;
            }
            Msg::Drawer(None) => self.open = false,
            Msg::Menu(open) => {
                self.menu_open = open;
                self.menu.to(open as u8 as f32);
            }
            Msg::Puzzle(p) => {
                ctx.store.settings.set_pref("algs.puzzle", p);
                self.setup = None;
                self.menu_open = false;
                self.menu.to(0.0);
                ctx.changed();
            }
            Msg::Pool(ids) => {
                ctx.store.settings.set_picked(ids);
                self.session = None;
                ctx.changed();
                self.current = None;
                task = self.next(ctx);
            }
            Msg::ToggleSet(set) => {
                let mut pool = Self::picked(ctx);
                let only_learned = Self::only_learned(ctx);
                let ids: Vec<String> = catalog().cases_of_set(&set).filter(|c| !only_learned || ctx.store.is_learned(&c.id)).map(|c| c.id.clone()).collect();
                if ids.iter().all(|id| pool.contains(id)) { pool.retain(|id| !ids.contains(id)) } else {
                    let new: Vec<String> = ids.into_iter().filter(|id| !pool.contains(id)).collect();
                    pool.extend(new)
                }
                return self.update(Msg::Pool(pool), ctx);
            }
            Msg::ToggleCase(id) => {
                let mut pool = Self::picked(ctx);
                if let Some(i) = pool.iter().position(|x| *x == id) { pool.remove(i); } else { pool.push(id) }
                return self.update(Msg::Pool(pool), ctx);
            }
            Msg::RandomAuf => {
                let off = ctx.store.settings.pref("training.auf") == Some("off");
                ctx.store.settings.set_pref("training.auf", if off { "on" } else { "off" });
                ctx.changed();
            }
            Msg::Penalty(p) => {
                if let Some(id) = self.last && let Some(s) = ctx.store.get(id) {
                    let p = if s.penalty == p { Penalty::None } else { p };
                    ctx.store.set_penalty(id, p);
                    ctx.changed();
                    self.refresh_stats(ctx);
                }
            }
            Msg::Delete => {
                if let Some(id) = self.last.take() {
                    ctx.store.remove(id);
                    ctx.changed();
                    self.refresh_stats(ctx);
                    ctx.toast(t("Solve deleted"));
                }
            }
            Msg::Target(id) => {
                let s = steps::spec(&id).unwrap();
                let kind = if s.moves.is_empty() { id } else { format!("{id}-{}", s.moves[s.moves.len() / 2]) };
                ctx.store.settings.set_pref("training.steps", kind);
                ctx.changed();
                task = self.next(ctx);
            }
            Msg::Moves(n) => {
                let (s, _) = self.target(ctx);
                ctx.store.settings.set_pref("training.steps", format!("{}-{n}", s.id));
                ctx.changed();
                task = self.next(ctx);
            }
            Msg::Back => {
                if let Some(p) = self.past.pop() {
                    (self.current, self.scramble, self.auf, self.revealed, self.solutions, self.last) = (p.current, p.scramble, p.auf, p.revealed, p.solutions, p.last);
                    self.timer.reset();
                    // What was still being worked out for the case left comes too late for this one.
                    self.asked += 1;
                    // Its answer stays as long as the first time.
                    (self.shown_at, self.answered_at, self.armed) = (now, now, false);
                    self.swap.set(0.0);
                    self.swap.to(1.0);
                }
            }
            Msg::Scrambled(asked, s) => {
                if asked == self.asked {
                    self.scramble = s;
                    self.swap.set(0.0);
                    self.swap.to(1.0);
                }
            }
            Msg::Solutions(asked, r) => if asked == self.asked { self.solutions = Some(r) },
            Msg::Recognised => task = self.recognised(now, false, ctx),
            Msg::Module(m) => {
                routine::toggle(&mut ctx.store, &m);
                ctx.changed();
            }
            Msg::Start(m) => {
                if let Some(m) = m.or_else(|| routine::next(&ctx.store)) { task = self.start(&m, ctx) }
            }
            Msg::ModuleEdit(id) => {
                let m = id.and_then(|id| modules::find(&ctx.store, &id)).map_or_else(|| Module::new(&Self::puzzle(ctx)), Module::own);
                self.leave(ctx);
                ctx.store.settings.module = Some(m);
                self.editing = true;
            }
            Msg::ModuleDraft(m) => {
                if self.editing { ctx.store.settings.module = Some(*m) }
                self.current = None;
            }
            Msg::ModuleSave => {
                if let Some(mut m) = ctx.store.settings.module.clone().filter(|_| self.editing) {
                    m.name = m.name.trim().to_string();
                    if m.name.is_empty() { m.name = t(Self::name_of(Self::kind(ctx))) }
                    self.leave(ctx);
                    modules::save(&mut ctx.store, m);
                    routine::settle(&mut ctx.store);
                    ctx.changed();
                }
                self.open = false;
            }
            Msg::ModuleCancel => {
                // One never kept leaves nothing behind it.
                if let Some(id) = ctx.store.settings.module.as_ref().map(|m| m.id.clone()) && !modules::exists(&ctx.store, &id) && routine::in_daily(&ctx.store, &id) { routine::toggle(&mut ctx.store, &id) }
                self.leave(ctx);
                self.open = false;
            }
            Msg::ModuleDelete(id) => {
                self.leave(ctx);
                self.open = false;
                modules::remove(&mut ctx.store, &id);
                ctx.changed();
            }
            Msg::Begin => {
                self.zen = true;
                (self.open, self.recap) = (false, false);
                (self.known, self.missed) = (0, 0);
                self.tries.clear();
                self.solves.clear();
                (self.done, self.counted_at) = (0, now);
                task = self.next(ctx);
                self.past.clear();
            }
            Msg::Stop => {
                // A recognition left with cases done ends on its figures.
                // So does a module of which something was done.
                let figures = (self.zen || self.module.is_some()) && ((self.acts(ctx) == Kind::Recognition && !self.tries.is_empty()) || !self.solves.is_empty() && ctx.store.settings.module.is_some() || self.known + self.missed > 0);
                (self.module, self.recap, self.zen) = (None, figures, false);
                if !figures { self.leave(ctx) }
                self.past.clear();
                self.timer.reset();
                self.current = None;
                self.scramble.clear();
            }
            Msg::Set(key, value) => {
                ctx.store.settings.set_pref(key, value);
                // Another set to learn from: today's cases are drawn again, unless they were begun.
                if key == "daily.learn.set" && routine::today(&ctx.store).learn == 0 { routine::today_mut(&mut ctx.store).learn_cases.clear() }
                routine::settle(&mut ctx.store);
                ctx.changed();
            }
            Msg::SetupOpen => {
                self.setup = Some(Setup::new(ctx));
                self.open = false;
            }
            Msg::SetupOpenClose => self.setup = None,
            Msg::SetupMethod(m) => {
                let s = self.setup.get_or_insert_with(|| Setup::new(ctx));
                s.sets = Setup::main_sets(ctx, &m);
                s.method = m;
            }
            Msg::SetupSet(set) => {
                let s = self.setup.get_or_insert_with(|| Setup::new(ctx));
                if s.sets.contains(&set) { s.sets.retain(|x| *x != set) } else { s.sets.push(set) }
            }
            Msg::SetupTime(n) => self.setup.get_or_insert_with(|| Setup::new(ctx)).time = n,
            Msg::SetupModule(m) => {
                let s = self.setup.get_or_insert_with(|| Setup::new(ctx));
                if s.modules.contains(&m) { s.modules.retain(|x| *x != m) } else { s.modules.push(m) }
            }
            Msg::SetupStep(n) => self.setup.get_or_insert_with(|| Setup::new(ctx)).step = n,
            Msg::SetupSkip => {
                let puzzle = Self::puzzle(ctx);
                if routine::plan(&ctx.store, &puzzle).is_none() { ctx.store.settings.set_pref(&format!("training.plan.{puzzle}"), String::new()) }
                self.setup = None;
                ctx.changed();
            }
            Msg::SetupDone => {
                let s = self.setup.take().unwrap_or_else(|| Setup::new(ctx));
                let puzzle = Self::puzzle(ctx);
                let prefs = &mut ctx.store.settings;
                prefs.set_pref(&format!("algs.method.{puzzle}"), s.method.clone());
                // The plan in the method's order, whatever order the sets were chosen in.
                let order: Vec<String> = qbix_core::methods::get(&puzzle, &s.method).map(|m| qbix_core::methods::sets(m, &puzzle).into_iter().flat_map(|(_, sets)| sets).map(|x| x.id.clone()).collect()).unwrap_or_default();
                let plan: Vec<String> = order.into_iter().filter(|id| s.sets.contains(id)).collect();
                prefs.set_pref(&format!("training.plan.{puzzle}"), plan.join(","));
                // The modules chosen, each as long as the time a day allows.
                // The other modules added to the day stay in it.
                let others: Vec<String> = prefs.pref("daily.modules").unwrap_or("").split(',').filter(|m| m.contains(':')).map(String::from).collect();
                prefs.set_pref("daily.modules", s.kept().into_iter().map(String::from).chain(others).collect::<Vec<_>>().join(","));
                let i = s.time.min(2) as usize;
                prefs.set_pref("daily.recog.goal", ["c10", "c20", "c50"][i]);
                prefs.set_pref("daily.avg.n", ["5", "5", "12"][i]);
                prefs.set_pref("daily.cross.count", ["5", "10", "20"][i]);
                // What to learn and recognise comes from the plan now.
                prefs.set_pref("daily.learn.set", String::new());
                prefs.set_pref("daily.recog.sets", String::new());
                prefs.set_pref("training.kind", "daily");
                if routine::today(&ctx.store).learn == 0 { routine::today_mut(&mut ctx.store).learn_cases.clear() }
                routine::settle(&mut ctx.store);
                ctx.changed();
            }
            Msg::RecogSet(set) => {
                let mut sets = routine::recog_sets(&ctx.store);
                if sets.contains(&set) { sets.retain(|s| *s != set) } else { sets.push(set) }
                ctx.store.settings.set_pref("daily.recog.sets", sets.join(","));
                ctx.changed();
            }
            Msg::Found(found) if ctx.store.settings.module.is_some() => {
                if self.scramble.is_empty() { return Task::none() }
                if found { self.known += 1 } else { self.missed += 1 }
                self.count(ctx);
                ctx.changed();
                task = self.next(ctx);
            }
            Msg::Found(found) => {
                if let Some(moves) = routine::cross_answered(&mut ctx.store, found) { ctx.toast(tf("Next step: cross + 1 in {0} moves", &[&moves])) }
                ctx.changed();
                task = if routine::done(&ctx.store, "cross") { self.finish() } else { self.next(ctx) };
            }
            Msg::AvgPenalty(p) => {
                if let Some(last) = routine::today_mut(&mut ctx.store).avg.last_mut() { last.1 = if last.1 == p { Penalty::None } else { p } }
                ctx.changed();
            }
            Msg::AvgDelete => {
                routine::today_mut(&mut ctx.store).avg.pop();
                routine::settle(&mut ctx.store);
                self.revealed = false;
                ctx.changed();
            }
            Msg::Order(o) => {
                ctx.store.settings.set_order(o);
                ctx.changed();
            }
            Msg::Seconds(s) => {
                ctx.store.settings.set_pref("training.seconds", s.to_string());
                ctx.changed();
            }
        }
        self.follow();
        task
    }

    pub fn key(&mut self, event: keyboard::Event, ctx: &mut Ctx) -> Task<Msg> {
        let now = Instant::now();
        let mut task = Task::none();
        match event {
            keyboard::Event::KeyPressed { repeat: true, .. } => {}
            keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. } => {
                if self.menu_open { return self.update(Msg::Menu(false), ctx) }
                if self.editing && !self.open { return self.update(Msg::ModuleCancel, ctx) }
                if self.timer.phase == Phase::Running { if let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) } } else if matches!(self.timer.phase, Phase::Holding | Phase::Ready) { self.timer.cancel() } else if self.open || !(self.zen || self.recap || self.module.is_some()) { self.open = false } else { return self.update(Msg::Stop, ctx) }
            }
            // Out of a training, its keys do nothing.
            keyboard::Event::KeyPressed { .. } if !self.zen && self.module.is_none() => {}
            // The case or the scramble before, from any training.
            keyboard::Event::KeyPressed { key: Key::Named(Named::ArrowLeft), .. } if self.timer.phase == Phase::Idle || self.timer.phase == Phase::Stopped => return self.update(Msg::Back, ctx),
            keyboard::Event::KeyPressed { key, .. } => {
                if self.timer.phase == Phase::Running {
                    if let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) }
                } else if self.planned(ctx) {
                    match &key {
                        Key::Named(Named::Space) => return self.update(Msg::Found(true), ctx),
                        Key::Named(Named::Backspace) => return self.update(Msg::Found(false), ctx),
                        Key::Character(c) if c == "x" => return self.update(Msg::Found(false), ctx),
                        Key::Character(c) if c == "h" => return self.update(Msg::Reveal, ctx),
                        _ => {}
                    }
                } else if self.acts(ctx) == Kind::Daily {
                } else if self.acts(ctx) == Kind::Recognition {
                    match &key {
                        Key::Named(Named::Space) | Key::Named(Named::Enter) => return self.update(if self.revealed { Msg::Next } else { Msg::Recognised }, ctx),
                        _ => {}
                    }
                } else if key == Key::Named(Named::Space) {
                    return self.update(Msg::Press, ctx);
                } else if key == Key::Character("n".into()) || key == Key::Named(Named::Enter) {
                    return self.update(Msg::Next, ctx);
                } else if key == Key::Character("h".into()) {
                    return self.update(Msg::Reveal, ctx);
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

    fn chrome(&self) -> f32 { 1.0 - self.focus.value.clamp(0.0, 1.0) }

    /// The name of the training a tab starts, as its zen mode shows it.
    fn name_of(kind: Kind) -> &'static str {
        match kind {
            Kind::Cases => "Cases",
            Kind::Steps => "Steps",
            Kind::Recognition => "Recognition",
            Kind::Review => "Review",
            Kind::Blind => "Blind",
            Kind::Daily | Kind::Average => "Daily",
            Kind::Modules => "Modules",
        }
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let (kind, acts) = (Self::kind(ctx), self.acts(ctx));
        let a = self.chrome();
        let due = training::due_cases(&ctx.store, &self.stats, qbix_core::store::now_ms() as i64).len();
        let setting_up = self.module.is_none() && !self.zen && !self.recap && self.setting_up(ctx);
        let body = move |ui: &mut Ui, out: &mut Vec<Msg>| match (acts, self.module) {
            _ if setting_up => self.setup_view(ui, ctx, out),
            _ if self.editing => self.editor_view(ui, ctx, out),
            _ if self.recap && ctx.store.settings.module.is_some() => self.module_recap(ui, ctx, out),
            (Kind::Modules, _) => self.modules_view(ui, ctx, out),
            (Kind::Daily, _) if self.recap => self.recap_view(ui, ctx, out),
            (Kind::Recognition, None) if self.recap => self.recog_recap(ui, ctx, out),
            (Kind::Daily, _) => self.daily_view(ui, ctx, out),
            (Kind::Average, _) => self.average_view(ui, ctx, out),
            (_, Some("cross")) => self.cross_view(ui, ctx, out),
            (_, Some("learn")) => self.case_stage(ui, ctx, out, routine::today(&ctx.store).learn < routine::LEARN_ALONE),
            (_, Some(_)) => self.recog_view(ui, ctx, out),
            // A tab's training started: nothing but the training.
            (Kind::Recognition, None) if self.zen => self.recog_view(ui, ctx, out),
            (Kind::Steps, None) if self.zen && self.planned(ctx) => self.cross_view(ui, ctx, out),
            (Kind::Steps, None) if self.zen => self.steps_zen(ui, ctx, out),
            (Kind::Blind, None) if self.zen => self.blind_zen(ui, ctx, out),
            (_, None) if self.zen => self.case_stage(ui, ctx, out, false),
            // Its settings, the start at their foot.
            (Kind::Steps, None) => self.steps_config(ui, ctx, out),
            (Kind::Blind, None) => self.blind_config(ui, ctx, out),
            (Kind::Recognition, None) => self.recognition_config(ui, ctx, out),
            (Kind::Review, None) => self.review_config(ui, ctx, out),
            _ => self.cases_config(ui, ctx, out),
        };
        // A training running takes the whole window: what leaves it at the top left, then how far it is.
        let module = self.module.and_then(|m| routine::MODULES.iter().find(|x| x.0 == m)).copied();
        let zen = self.zen && self.module.is_none();
        let mut view = View::new(t("Training"), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            let progress: Option<(String, Option<f32>, String)> = match module {
                Some((m, name)) => {
                    let (n, of) = routine::progress(&ctx.store, m);
                    let count = if m == "recog" && routine::recog_goal(&ctx.store).0 { format!("{} / {} min", n / 60, of / 60) } else { format!("{n} / {of}") };
                    Some((t(name), Some(n as f32 / of.max(1) as f32), count))
                }
                None if let Some(m) = ctx.store.settings.module.as_ref().filter(|_| zen) => {
                    let since = if m.minutes { (self.now - self.counted_at).as_secs().min(120) as u32 } else { 0 };
                    let (n, of) = (self.done + since, m.amount());
                    let count = match (m.goal, m.minutes) { (0, false) => n.to_string(), (_, true) => format!("{}:{:02} / {} min", n / 60, n % 60, m.goal), _ => format!("{n} / {of}") };
                    Some((m.title(), (m.goal > 0).then(|| (n as f32 / of as f32).min(1.0)), count))
                }
                None if zen => {
                    let count = match acts {
                        // A phone's line has no room for the mean beside a long name.
                        Kind::Recognition if ctx.phone => qbix_core::i18n::plural(self.tries.len(), "{0} case", "{0} cases"),
                        Kind::Recognition => Self::recog_count(&self.tries),
                        Kind::Review => qbix_core::i18n::plural(self.round(ctx).len(), "{0} case", "{0} cases"),
                        _ => qbix_core::i18n::plural(self.session.map_or(0, |s| ctx.store.solves_of(s).count()), "{0} try", "{0} tries"),
                    };
                    Some((t(Self::name_of(acts)), None, count))
                }
                None => None,
            };
            let Some((name, ratio, count)) = progress else { return body(ui, out) };
            ui.spacing_mut().item_spacing.y = 16.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if press(Look::Soft, vec![Bit::Icon(icon::CLOSE, 20.0, fade(ink(), a))]).width(W::Fixed(44.0)).height(44.0).radius(22.0).padding(0.0, 0.0).opacity(a).show(ui).clicked() { out.push(Msg::Stop) }
                let back = !self.past.is_empty();
                let r = press(Look::Soft, vec![Bit::Icon(icon::BACK, 18.0, fade(if back { ink() } else { ink3() }, a))]).width(W::Fixed(44.0)).height(44.0).radius(22.0).padding(0.0, 0.0).opacity(a).enabled(back).show(ui);
                if kit::hint(r, t("Back to the one before")).clicked() { out.push(Msg::Back) }
                tx1(ui, name, 15.0, 600, fade(ink(), a));
                let counted = crate::press::galley(ui, count.clone(), 13.0, 500, ink3(), f32::INFINITY).size().x;
                let w = ui.available_width() - counted - 12.0;
                match ratio {
                    Some(r) => kit::short_bar(ui, w, r, fade(acc(), a)),
                    None => ui.add_space(w),
                }
                tx1(ui, count, 13.0, 500, fade(ink3(), a));
            });
            body(ui, out)
        });
        view.chrome = a;
        if self.module.is_some() || zen || self.recap {
            view.solo = true;
            return view;
        }
        if !setting_up && !self.editing { view.tabs = vec![(t("Daily"), Msg::Kind(Kind::Daily), kind == Kind::Daily), (t("Modules"), Msg::Kind(Kind::Modules), kind == Kind::Modules), (t("Cases"), Msg::Kind(Kind::Cases), kind == Kind::Cases), (t("Steps"), Msg::Kind(Kind::Steps), kind == Kind::Steps), (t("Recognition"), Msg::Kind(Kind::Recognition), kind == Kind::Recognition), (if due > 0 { format!("{} · {due}", t("Review")) } else { t("Review") }, Msg::Kind(Kind::Review), kind == Kind::Review), (t("Blind"), Msg::Kind(Kind::Blind), kind == Kind::Blind)] }
        let puzzle = Self::puzzle(ctx);
        // A module being edited keeps its puzzle: its cases are of it.
        if setting_up || (!self.editing && matches!(acts, Kind::Cases | Kind::Recognition | Kind::Review | Kind::Modules)) {
            let (label, menu_open) = (t(&qbix_core::puzzles::puzzle(&puzzle).label), self.menu_open);
            view.tools.push(piece(move |ui, out| if crate::picker::button(ui, label, menu_open, a) { out.push(Msg::Menu(!menu_open)) }));
        }
        if !setting_up && kind == Kind::Daily {
            let open = self.open && self.pane == Pane::Daily;
            view.tools.push(piece(move |ui, out| {
                let r = press(if open { Look::Tonal } else { kit::tool_look() }, vec![Bit::Icon(icon::SETTINGS, 18.0, fade(if open { acc_ink() } else { ink3() }, a))]).width(W::Fixed(kit::tool_size())).height(kit::tool_size()).radius(10.0).padding(0.0, 0.0).opacity(a).show(ui);
                if kit::hint(r, t("Settings")).clicked() { out.push(Msg::Drawer(Some(Pane::Daily))) }
            }));
        }
        if !setting_up && !self.editing && matches!(acts, Kind::Cases | Kind::Recognition | Kind::Review) {
            let open = self.open && self.pane == Pane::ByCase;
            view.tools.push(piece(move |ui, out| {
                let r = press(if open { Look::Tonal } else { kit::tool_look() }, vec![Bit::Icon(icon::CHART, 18.0, fade(if open { acc_ink() } else { ink3() }, a))]).width(W::Fixed(kit::tool_size())).height(kit::tool_size()).radius(10.0).padding(0.0, 0.0).opacity(a).show(ui);
                if kit::hint(r, t(if acts == Kind::Recognition { "Progress" } else { "By case" })).clicked() { out.push(Msg::Drawer(Some(Pane::ByCase))) }
            }));
        }
        if !setting_up && !matches!(acts, Kind::Steps | Kind::Blind | Kind::Average | Kind::Modules) { view.drawer = Some(self.drawer(ctx)) }
        if self.menu.value > 0.002 {
            let (m, phone) = (self.menu.value, ctx.phone);
            let right = if phone { 20.0 } else { 40.0 + 44.0 };
            view.overlay = Some(piece(move |ui, out| {
                shell::popover(ui, phone, m, Msg::Menu(false), 76.0, right, out, |ui, out| {
                    egui::Frame::new().inner_margin(8).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 10.0;
                        kit::label(ui, t("Puzzle"));
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let w = if phone { ui.available_width() } else { 200.0 };
                        for p in qbix_core::puzzles::puzzles().iter().filter(|p| p.relay.is_empty() && catalog().sets_of(&p.id).next().is_some()) {
                            let on = p.id == puzzle;
                            if press(Look::Tab { on }, vec![Bit::Text(t(&p.label), 14.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), Bit::Fill]).width(W::Fixed(w)).height(36.0).radius(8.0).padding(10.0, 0.0).show(ui).clicked() { out.push(Msg::Puzzle(p.id.clone())) }
                        }
                    });
                })
            }));
        }
        view
    }

    /// The setup, a question at a time: how the puzzle is solved, what to learn in that method, how long a day. Its
    /// answers make the daily training, which is then changed as any.
    fn setup_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let s = self.setup.clone().unwrap_or_else(|| Setup::new(ctx));
        let puzzle = Self::puzzle(ctx);
        let method = qbix_core::methods::get(&puzzle, &s.method);
        let groups = method.map(|m| qbix_core::methods::sets(m, &puzzle)).unwrap_or_default();
        // A method without sets of its own has nothing to learn: its question is passed.
        let steps: Vec<u8> = if groups.is_empty() { vec![0, 2] } else { vec![0, 1, 2] };
        let at = steps.iter().position(|x| *x == s.step).unwrap_or(0);
        let (next, last) = (steps.get(at + 1).copied(), at + 1 == steps.len());
        let start = if last { (t("Set up my training"), !s.kept().is_empty(), Msg::SetupDone) } else { (t("Continue"), !s.method.is_empty(), Msg::SetupStep(next.unwrap_or(2))) };
        let first_time = routine::plan(&ctx.store, &puzzle).is_none();
        let head = |ui: &mut Ui, out: &mut Vec<Msg>| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 36.0), egui::Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if at > 0 && press(Look::Soft, vec![Bit::Icon(icon::CHEVRON_LEFT, 18.0, ink())]).width(W::Fixed(36.0)).height(36.0).radius(18.0).padding(0.0, 0.0).show(ui).clicked() { out.push(Msg::SetupStep(steps[at - 1])) }
                kit::label(ui, tf("Step {0} of {1}", &[&(at + 1), &steps.len()]));
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let leave = if first_time { t("Skip") } else { t("Cancel") };
                    if kit::button(Look::Ghost, None, leave, true).show(ui).clicked() { out.push(if first_time { Msg::SetupSkip } else { Msg::SetupOpenClose }) }
                });
            });
            let p = t(&qbix_core::puzzles::puzzle(&puzzle).label);
            let (title, sub) = match s.step {
                0 => (tf("How do you solve the {0}?", &[&p]), t("Your training follows its steps.")),
                1 => (t("What do you want to learn?"), t("Two new cases a day, in this order.")),
                _ => (t("How do you want to train?"), t("You can change each part afterwards.")),
            };
            kit::h2(ui, title);
            kit::small(ui, sub);
        };
        let choices = |ui: &mut Ui, out: &mut Vec<Msg>| {
            ui.spacing_mut().item_spacing.y = 8.0;
            match s.step {
                0 => {
                    for m in qbix_core::methods::solving(&puzzle) {
                        if kit::option(ui, t(&m.name), t(&m.summary), m.id == s.method) { out.push(Msg::SetupMethod(m.id.clone())) }
                    }
                }
                1 => {
                    for (i, (step, sets)) in groups.iter().enumerate() {
                        if i > 0 { ui.add_space(10.0) }
                        kit::label(ui, t(step));
                        for set in sets {
                            let learned = catalog().cases_of_set(&set.id).filter(|c| ctx.store.is_learned(&c.id)).count();
                            let sub = if learned == 0 { qbix_core::i18n::plural(set.count, "{0} case", "{0} cases") } else if learned >= set.count { t("Learned") } else { tf("{0} of {1} learned", &[&learned, &set.count]) };
                            if kit::option(ui, t(&set.label), sub, s.sets.contains(&set.id)) { out.push(Msg::SetupSet(set.id.clone())) }
                        }
                    }
                }
                _ => {
                    kit::label(ui, t("Time a day"));
                    let times: Vec<(String, bool)> = ["5 min", "15 min", "30 min"].iter().enumerate().map(|(i, x)| (x.to_string(), s.time == i as u8)).collect();
                    if let Some(i) = kit::segments_of(ui, &times, true) { out.push(Msg::SetupTime(i as u8)) }
                    ui.add_space(12.0);
                    kit::label(ui, t("What to train"));
                    for (m, name) in s.offered() {
                        let what = match *m { "learn" if s.sets.is_empty() => "Nothing chosen to learn", "learn" => "Two new cases a day", "recog" => "Name the case before the time runs out", "avg" => "Full solves, apart from the timer's", _ => "Plan the cross and a first pair" };
                        let on = s.modules.contains(m) && (*m != "learn" || !s.sets.is_empty());
                        if kit::option(ui, t(name), t(what), on) && (*m != "learn" || !s.sets.is_empty()) { out.push(Msg::SetupModule(m)) }
                    }
                }
            }
        };
        Self::config(ui, "setup", out, start, |ui, out| {
            kit::column(ui, 0.0, |ui| head(ui, out));
            kit::column(ui, 0.0, |ui| choices(ui, out));
        });
    }

    /// A training's settings, one column read from the top, and what starts it at their foot, under the thumb.
    fn config(ui: &mut Ui, id: &str, out: &mut Vec<Msg>, start: (String, bool, Msg), settings: impl FnOnce(&mut Ui, &mut Vec<Msg>)) {
        // What cannot start yet says why, in ink: the accent is for what can be pressed. As wide as the settings, which
        // leave the scroll bar its room.
        let button = |ui: &mut Ui, out: &mut Vec<Msg>| {
            let (label, enabled, m) = start;
            egui::Frame::new().inner_margin(Margin { right: 10, ..Margin::ZERO }).show(ui, |ui| {
                if kit::button(if enabled { Look::Primary } else { Look::Soft }, None, label, false).width(W::Fill).height(50.0).enabled(enabled).show(ui).clicked() { out.push(m) }
            });
        };
        let settings = |ui: &mut Ui, out: &mut Vec<Msg>| egui::Frame::new().inner_margin(Margin { right: 10, bottom: 8, ..Margin::ZERO }).show(ui, |ui| kit::column(ui, 32.0, |ui| settings(ui, out)));
        let room = kit::rest(ui);
        // A phone: the settings from the top, the button under the thumb.
        if kit::phone() {
            kit::place(ui, room, Align::Min, |ui| kit::with_foot(ui, (id, "start"), 16.0, out, button, |ui, out| { kit::scroll(ui, id, |ui| settings(ui, out)); }));
            return;
        }
        // A desktop: a column in the middle of the window, the button under what it starts; what does not fit scrolls.
        let w = room.width().min(560.0);
        let column = Rect::from_min_size(pos2(room.center().x - w / 2.0, room.top()), vec2(w, room.height()));
        kit::place(ui, column, Align::Min, |ui| {
            kit::middle(ui, (id, "middle"), |ui| {
                ui.spacing_mut().item_spacing.y = 24.0;
                kit::scroll_upto(ui, id, (room.height() - 120.0).max(160.0), |ui| settings(ui, out));
                button(ui, out);
            });
        });
    }

    /// Cases: what the round draws from, its order, its options; started, a case at a time.
    fn cases_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let pool = Self::pool(ctx);
        let start = if pool.is_empty() { (t("Choose cases first"), false, Msg::Begin) } else { (tf("Train {0}", &[&qbix_core::i18n::plural(pool.len(), "{0} case", "{0} cases")]), true, Msg::Begin) };
        Self::config(ui, "cases", out, start, |ui, out| {
            let puzzle = Self::puzzle(ctx);
            let learned: Vec<String> = catalog().cases.iter().filter(|c| c.puzzle() == puzzle && ctx.store.is_learned(&c.id)).map(|c| c.id.clone()).collect();
            let recommended: Vec<String> = training::recommend(&ctx.store, &self.stats, 8).into_iter().map(|r| r.0).collect();
            let (is_learned, is_recommended) = (!pool.is_empty() && pool == learned, !pool.is_empty() && pool == recommended);
            let what = if pool.is_empty() { t("None chosen") } else if is_learned { tf("{0} · learned", &[&qbix_core::i18n::plural(pool.len(), "{0} case", "{0} cases")]) } else if is_recommended { tf("{0} · recommended", &[&qbix_core::i18n::plural(pool.len(), "{0} case", "{0} cases")]) } else { qbix_core::i18n::plural(pool.len(), "{0} case", "{0} cases") };
            if kit::pick(ui, t("Cases"), what) { out.push(Msg::Drawer(Some(Pane::Choose))) }
            self.order_and_auf(ui, ctx, out);
        });
    }

    /// The order the cases come in and the random AUF, as Cases and Review share them.
    fn order_and_auf(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let order = ctx.store.settings.order();
        kit::sec(ui, t("Draw order"), None, |ui| {
            let orders = [("random", "Random"), ("least", "Least practised first"), ("slowest", "Slowest first"), ("due", "Due for review")];
            let items: Vec<(String, bool)> = orders.iter().map(|&(id, label)| (t(label), order == id || (id == "random" && !["least", "slowest", "due"].contains(&order)))).collect();
            if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Order(orders[i].0.into())) }
        });
        kit::column(ui, 8.0, |ui| {
            let setup = Self::setup_shown(ctx);
            if kit::option(ui, t("Show the setup"), t("The moves that make the case; without them, the case is drawn"), setup) { out.push(Msg::Set("training.setup", if setup { "off" } else { "on" }.into())) }
            if kit::option(ui, t("Random AUF"), t("Adds a random U turn before the case"), ctx.store.settings.pref("training.auf") != Some("off")) { out.push(Msg::RandomAuf) }
            let solution = Self::solution_shown(ctx);
            if kit::option(ui, t("Show the solution"), t("The case's algorithm under the time, from the start of each try"), solution) { out.push(Msg::Set("training.solution", if solution { "off" } else { "on" }.into())) }
        });
        Self::view_settings(ui, ctx, out);
    }

    /// Review: the cases due today; started, each one as in Cases.
    fn review_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let due = self.round(ctx);
        let start = if due.is_empty() { (t("Nothing to review today"), false, Msg::Begin) } else { (tf("Review {0}", &[&qbix_core::i18n::plural(due.len(), "{0} case", "{0} cases")]), true, Msg::Begin) };
        Self::config(ui, "review", out, start, |ui, _| {
            kit::column(ui, 4.0, |ui| {
                tx1(ui, due.len().to_string(), 56.0, 600, ink());
                kit::small(ui, if due.is_empty() { t("Every learned case is fresh. Come back tomorrow.") } else { qbix_core::i18n::plural(due.len(), "case to review today", "cases to review today") });
            });
            // Where they come from: their sets, the largest first.
            let mut by_set: Vec<(String, usize)> = vec![];
            for c in due.iter().filter_map(|id| catalog().case(id)) {
                match by_set.iter_mut().find(|x| x.0 == c.set_label) {
                    Some(x) => x.1 += 1,
                    None => by_set.push((c.set_label.clone(), 1)),
                }
            }
            by_set.sort_by(|a, b| b.1.cmp(&a.1));
            if by_set.len() > 3 {
                let rest: usize = by_set[2..].iter().map(|x| x.1).sum();
                by_set.truncate(2);
                by_set.push((t("Others"), rest));
            }
            if !by_set.is_empty() { kit::stats(ui, by_set.into_iter().map(|(set, n)| (t(&set), n.to_string())).collect()) }
        });
    }

    /// Recognition's pace: how long each case shows, and its answer after it.
    fn pace(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let seconds = Self::seconds(ctx);
        kit::column(ui, 16.0, |ui| {
            let text = if seconds == 0 { t("No limit") } else { format!("{seconds} s") };
            if let Some(s) = kit::slider(ui, t("Time per case"), text, seconds as f32, 0.0..=20.0, 1.0) { out.push(Msg::Seconds(s as u32)) }
            // Without a limit, the next case waits to be asked for.
            if seconds == 0 { return }
            let pause = Self::pause(ctx).as_secs_f32();
            if let Some(s) = kit::slider(ui, t("Time between cases"), format!("{pause:.1} s"), pause, 0.0..=10.0, 0.5) { out.push(Msg::Set("training.pause", s.to_string())) }
        });
    }

    /// Recognition: the time each case is shown, the cases; started, flash cards.
    fn recognition_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let pool = Self::pool(ctx);
        let start = if pool.is_empty() { (t("Choose cases first"), false, Msg::Begin) } else { (t("Start"), true, Msg::Begin) };
        Self::config(ui, "recognition", out, start, |ui, out| {
            Self::pace(ui, ctx, out);
            Self::view_settings(ui, ctx, out);
            if kit::pick(ui, t("Cases"), qbix_core::i18n::plural(pool.len(), "{0} case", "{0} cases")) { out.push(Msg::Drawer(Some(Pane::Choose))) }
        });
    }

    /// Steps: the step and its exact number of moves; started, a state at a time.
    fn steps_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        Self::config(ui, "steps", out, (t("Start"), true, Msg::Begin), |ui, out| self.step_choice(ui, ctx, out));
    }

    /// The step trained, by method, and its number of moves.
    fn step_choice(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (spec, n) = self.target(ctx);
        {
            kit::sec(ui, t("Step"), None, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                for method in ["CFOP", "ZZ", "Roux", "Petrus"] {
                    let specs: Vec<&steps::Spec> = steps::specs().iter().filter(|s| s.method == method).collect();
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.allocate_ui(vec2(52.0, 32.0), |ui| {
                            ui.set_min_width(52.0);
                            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| tx1(ui, method, 13.0, 500, ink3()))
                        });
                        ui.vertical(|ui| {
                            let items: Vec<(String, bool)> = specs.iter().map(|s| (t(s.label), s.id == spec.id)).collect();
                            if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Target(specs[i].id.to_string())) }
                        });
                    });
                }
            });
            if !spec.moves.is_empty() {
                kit::sec(ui, t("Exact number of moves"), None, |ui| {
                    let items: Vec<(String, bool)> = spec.moves.iter().map(|m| (m.to_string(), *m == n)).collect();
                    if let Some(i) = kit::segments_of(ui, &items, true) { out.push(Msg::Moves(spec.moves[i])) }
                });
            }
        }
    }

    /// Blind: the lettering; started, scrambles to memorise and their memo.
    fn blind_config(&self, ui: &mut Ui, _ctx: &Ctx, out: &mut Vec<Msg>) {
        Self::config(ui, "blind", out, (t("Start"), true, Msg::Begin), |ui, _| {
            kit::sec(ui, t("Scheme"), None, |ui| kit::stats(ui, vec![(t("Lettering"), "Speffz".into()), (t("Edge buffer"), "UF".into()), (t("Corner buffer"), "UFR".into())]));
        });
    }

    /// A case to solve, as on the timer: the scramble at the top, the whole window to press, the case over the time and
    /// its algorithm under it once shown (from the start while it is learned `alone`).
    fn case_stage(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>, alone: bool) {
        let Some(c) = self.current.as_deref().and_then(|id| catalog().case(id)) else {
            let (title, sub) = if self.acts(ctx) == Kind::Review { (t("Nothing to review today"), t("The cases you learned come back here when they are due, sooner when they go badly.")) } else { (t("Choose your cases"), t("Train the cases you learned, whole sets, or those you are slowest at.")) };
            return kit::middle(ui, "no-case", |ui| kit::empty(ui, title, sub));
        };
        let a = self.chrome();
        let last = self.last.and_then(|id| ctx.store.get(id)).map(|s| fmt_solve(s.time_ms, s.penalty));
        // The case itself, turned by the random AUF as its moves would have: always without its setup, else once shown.
        let told = self.revealed || alone || Self::solution_shown(ctx);
        let drawn = (told || !Self::setup_shown(ctx)) && !self.scramble.is_empty();
        let shown = Self::shown(ctx);
        let picture: Option<Picture> = drawn.then(|| Box::new(move |ui: &mut Ui, room: egui::Vec2| { diagram::scrambled(ui, c, &self.scramble, room, shown); }) as Picture);
        if !alone { self.live_options(ui, ctx, c, true, out) }
        self.stage(
            ui,
            ctx,
            last,
            out,
            picture,
            |ui| {
                if told {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    tx(ui, c.title().to_string(), 18.0, 600, fade(ink2(), a));
                    // The case as it stands, turned by its AUF: that turn undone first. Large enough to be read
                    // while the cube is in the hands.
                    let alg = Self::alg_of(ctx, c);
                    // On a last layer, a first turn of the whole cube about U is a turn of the top: one turn shown.
                    let alg = if self.auf.is_empty() { alg } else {
                        let ll = matches!(c.stage.as_str(), "OLL" | "PLL" | "COLL" | "ZBLL" | "OLLCP" | "ELL" | "CLL" | "Parity");
                        match qbix_core::alg::lead_auf(&alg, &self.auf, ll) { (lead, rest) if lead.is_empty() => rest, (lead, rest) => format!("({lead}) {rest}") }
                    };
                    Self::centred_text(ui, alg, if ctx.phone { 22.0 } else { 26.0 }, 600, fade(ink(), a));
                }
            },
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 8.0;
                kit::centre_row(ui, "case-actions", 8.0, |ui| {
                    if !alone && !Self::solution_shown(ctx) && kit::button(Look::Soft, Some(icon::EYE), if self.revealed { t("Hide case") } else { t("Reveal case") }, false).show(ui).clicked() { out.push(Msg::Reveal) }
                    if kit::button(if self.goes_on() { Look::Primary } else { Look::Soft }, None, t("Next case"), false).show(ui).clicked() { out.push(Msg::Next) }
                });
                self.fixes(ui, ctx, out);
            },
        );
    }

    /// A step to solve: the state on a cube under the time, its shortest solutions on demand.
    fn steps_zen(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (spec, _) = self.target(ctx);
        let last = self.last.and_then(|id| ctx.store.get(id)).map(|s| fmt_solve(s.time_ms, s.penalty));
        // The state to solve over the time, as large as the room lets it be, as a case is: turned by a drag.
        let beside = Self::beside(ui);
        let picture: Option<Picture> = (!self.scramble.is_empty()).then(|| Box::new(move |ui: &mut Ui, room: egui::Vec2| self.state_cube(ui, room, beside)) as Picture);
        self.stage(
            ui,
            ctx,
            last,
            out,
            picture,
            |ui| {
                if self.revealed && !beside { self.solutions_list(ui) }
            },
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 8.0;
                kit::centre_row(ui, "steps-actions", 8.0, |ui| {
                    if steps::has_solutions(spec) && kit::button(Look::Soft, Some(icon::EYE), if self.revealed { t("Hide") } else { t("Solutions") }, false).show(ui).clicked() { out.push(Msg::Reveal) }
                    if kit::button(if self.goes_on() { Look::Primary } else { Look::Soft }, None, t("New state"), false).show(ui).clicked() { out.push(Msg::Next) }
                });
                self.fixes(ui, ctx, out);
            },
        );
    }

    /// Whether the window is wide enough for the solutions to stand beside the cube, which then keeps its size.
    fn beside(ui: &Ui) -> bool {
        // The cube is about as wide as it is tall, and the words and buttons take some 200 of the height.
        let room = ui.available_size_before_wrap();
        room.x - (room.y - 200.0) > 640.0
    }

    /// A state on a cube, as large as `room` lets it be; its solutions, once asked, on its right when `beside`.
    fn state_cube(&self, ui: &mut Ui, room: egui::Vec2, beside: bool) {
        let right = ui.max_rect().right();
        let cube = diagram::turnable(ui, &self.scramble, room).rect;
        if !self.revealed || !beside { return }
        let slot = Rect::from_min_max(pos2(cube.right() + 24.0, cube.top()), pos2(right.min(cube.right() + 384.0), cube.bottom()));
        // Its own layer of the layout: what stands beside the cube does not count in the room under it.
        let mut side = ui.new_child(egui::UiBuilder::new().max_rect(slot).layout(egui::Layout::top_down(Align::Center)));
        kit::middle(&mut side, "solutions", |ui| self.solutions_list(ui));
    }

    /// The shortest solutions of the state, or that they are searched.
    fn solutions_list(&self, ui: &mut Ui) {
        match &self.solutions {
            Some(list) => { ui.allocate_ui(vec2(ui.available_width().min(420.0), 0.0), |ui| kit::rows(ui, |ui| for (m, slot) in list { kit::alg_line(steps::held(m)).value(slot.clone()).show(ui); })); }
            None => { kit::small(ui, t("Searching the shortest solutions…")); }
        }
    }

    /// A scramble to memorise: the cube in the middle, its memo once asked, the next one under the thumb.
    fn blind_zen(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        self.focus(
            ui,
            ctx,
            out,
            |ui| {
                ui.add_space(8.0);
                let text = if self.scramble.is_empty() { t("Generating a scramble") } else { self.scramble.replace(' ', "\u{2004}") };
                ui.with_layout(egui::Layout::top_down(if ctx.phone { Align::Min } else { Align::Center }), |ui| tx(ui, text, if ctx.phone { 20.0 } else { 27.0 }, 600, fade(ink(), self.swap.value.clamp(0.0, 1.0))));
            },
            |ui, room| {
                if !self.scramble.is_empty() {
                    let mut cube = qbix_core::cube::Cube::solved(3);
                    cube.apply(&self.scramble);
                    let setup = format!("{} {}", self.scramble, qbix_core::alg::upright(&cube).unwrap_or_default());
                    diagram::turnable(ui, &setup, room);
                }
            },
            |ui| {
                ui.spacing_mut().item_spacing.y = if ctx.phone { 10.0 } else { 14.0 };
                if self.revealed && !self.scramble.is_empty() {
                    let m = qbix_core::bld::memo(&self.scramble);
                    let turned = |p: &qbix_core::bld::Part| if p.turned.is_empty() { t("None") } else { p.turned.iter().collect::<String>() };
                    kit::small(ui, t("Edges"));
                    Self::centred_text(ui, qbix_core::bld::pairs(&m.edges.targets).join(" · "), 18.0, 600, ink());
                    kit::small(ui, t("Corners"));
                    Self::centred_text(ui, qbix_core::bld::pairs(&m.corners.targets).join(" · "), 18.0, 600, ink());
                    kit::small(ui, format!("{} {} · {} {} · {} {}", t("Edges flipped in place"), turned(&m.edges), t("Corners twisted in place"), turned(&m.corners), t("Parity"), if m.edges.parity || m.corners.parity { t("Yes") } else { t("No") }));
                }
            },
            |ui, out| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let w = (ui.available_width() - 10.0) / 2.0;
                    if kit::button(Look::Soft, Some(icon::EYE), if self.revealed { t("Hide memo") } else { t("Reveal memo") }, false).width(W::Fixed(w)).height(56.0).show(ui).clicked() { out.push(Msg::Reveal) }
                    if kit::button(Look::Primary, None, t("Next scramble"), false).width(W::Fixed(w)).height(56.0).show(ui).clicked() { out.push(Msg::Next) }
                });
            },
        );
    }

    /// After a try, a press brings the next case instead of starting a time: what the pad says and lights.
    fn goes_on(&self) -> bool { self.timer.phase == Phase::Stopped && self.revealed }

    fn pad_hint(&self, ctx: &Ctx) -> String {
        match self.timer.phase {
            _ if self.goes_on() && ctx.phone => t("Tap for the next one"),
            _ if self.goes_on() => t("Press Space for the next one"),
            Phase::Holding => t("Keep holding…"),
            Phase::Ready => t("Release to start"),
            Phase::Running if ctx.phone => t("Tap to stop"),
            Phase::Running => t("Any key to stop"),
            _ if ctx.phone => t("Hold, then release to start"),
            _ => t("Hold Space, release to start"),
        }
    }

    /// The card a try happens in: the whole card is the pad.
    fn fixes(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(s) = self.last.and_then(|id| ctx.store.get(id)) else {
            ui.add_space(32.0);
            return;
        };
        kit::centre_row(ui, "fixes", 8.0, |ui| {
            for (label, p) in [("+2", Penalty::Plus2), ("DNF", Penalty::Dnf)] {
                let on = s.penalty == p;
                if press(if on { Look::Tonal } else { Look::Soft }, vec![Bit::Text(label.into(), 13.0, 600, if on { acc_ink() } else { ink() })]).height(32.0).padding(12.0, 0.0).show(ui).clicked() { out.push(Msg::Penalty(p)) }
            }
            if kit::button(Look::Soft, None, t("Delete last try"), true).show(ui).clicked() { out.push(Msg::Delete) }
        });
    }

    fn alg_of(ctx: &Ctx, c: &Case) -> String { ctx.store.learned.get(&c.id).and_then(|v| v.first().map(|a| qbix_core::alg::triggers(a))).or_else(|| c.algorithms.first().map(|x| x.display())).unwrap_or_default() }

    fn centred_text(ui: &mut Ui, s: String, size: f32, weight: u16, colour: Color) { ui.add(egui::Label::new(kit::rich(s, size, weight, colour)).wrap().halign(Align::Center).selectable(false)); }

    /// Cases, Recognition and Review: the try in its card and the last tries; beside it, what the round draws from.
    fn drawer<'a>(&'a self, ctx: &'a Ctx) -> Drawer<'a, Msg> {
        let pane = self.pane;
        let title = match pane {
            Pane::Choose => t("Choose cases"),
            Pane::ByCase if self.acts(ctx) == Kind::Recognition => t("Progress"),
            Pane::ByCase => t("By case"),
            Pane::Set(id) => catalog().sets.iter().find(|s| s.id == id).map_or_else(String::new, |s| t(&s.label)),
            Pane::Sets(module) => t(if module == "learn" { "Set to learn" } else { "Sets to recognise" }),
            Pane::Daily => t("Daily training"),
        };
        let sub = (!matches!(pane, Pane::Sets(_) | Pane::Daily)).then(|| qbix_core::i18n::plural(Self::pool(ctx).len(), "{0} case chosen", "{0} cases chosen"));
        let body = piece(move |ui: &mut Ui, out: &mut Vec<Msg>| match pane {
            Pane::Choose => self.choose_view(ui, ctx, out),
            Pane::ByCase if self.acts(ctx) == Kind::Recognition => self.recog_progress(ui, ctx),
            Pane::ByCase => self.by_case_view(ui, ctx),
            Pane::Set(id) => self.set_view(ui, ctx, id, out),
            Pane::Daily => self.daily_settings(ui, ctx, out),
            Pane::Sets(module) => {
                let learn = module == "learn";
                let (one, many) = (ctx.store.settings.pref("daily.learn.set").unwrap_or(""), routine::recog_sets(&ctx.store));
                let auto = if learn { one.is_empty() } else { many.is_empty() };
                kit::scroll(ui, "sets", |ui| {
                    egui::Frame::new().inner_margin(Margin { right: 10, ..Margin::ZERO }).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        if kit::option(ui, t("Let the app choose"), if learn { t("The next set of your plan") } else { t("The cases you learned") }, auto) { out.push(Msg::Set(if learn { "daily.learn.set" } else { "daily.recog.sets" }, String::new())) }
                        for (heading, sets) in Self::groups(ctx) {
                            ui.add_space(10.0);
                            kit::label(ui, heading);
                            for s in sets {
                                let on = if learn { one == s.id } else { many.contains(&s.id) };
                                if kit::option(ui, t(&s.label), qbix_core::i18n::plural(s.count, "{0} case", "{0} cases"), on) { out.push(if learn { Msg::Set("daily.learn.set", if on { String::new() } else { s.id.clone() }) } else { Msg::RecogSet(s.id.clone()) }) }
                            }
                        }
                    });
                });
            }
        });
        // A daily module's sets open from the daily settings, and go back to them.
        let back = match pane {
            Pane::Sets(_) if Self::kind(ctx) == Kind::Daily => Some(Msg::Drawer(Some(Pane::Daily))),
            // A set's cases open from the choice of the sets, and go back to it.
            Pane::Set(_) => Some(Msg::Drawer(Some(Pane::Choose))),
            _ => None,
        };
        Drawer { wide: matches!(pane, Pane::Set(_)), open: self.open, key: format!("{:?}", self.pane), title, sub, back, close: Msg::Drawer(None), body }
    }

    /// The cases to train, chosen by set: of each set its learned cases only, or all of them; or at once every learned
    /// case, or the slowest.
    fn choose_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let puzzle = Self::puzzle(ctx);
        let pool = Self::pool(ctx);
        let only_learned = Self::only_learned(ctx);
        let learned: Vec<String> = catalog().cases.iter().filter(|c| c.puzzle() == puzzle && ctx.store.is_learned(&c.id)).map(|c| c.id.clone()).collect();
        let recommended: Vec<String> = training::recommend(&ctx.store, &self.stats, 8).into_iter().map(|r| r.0).collect();
        let same = |a: &[String], b: &[String]| !a.is_empty() && a.len() == b.len() && a.iter().all(|x| b.contains(x));
        kit::with_foot(
            ui,
            "choose-clear",
            16.0,
            out,
            |ui, out| if kit::button(Look::Soft, None, t("Clear the choice"), false).width(W::Fill).enabled(!pool.is_empty()).show(ui).clicked() { out.push(Msg::Pool(vec![])) },
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 16.0;
                kit::column(ui, 8.0, |ui| {
                    let items = [(t("Learned"), only_learned), (t("All cases"), !only_learned)];
                    if let Some(i) = kit::segments_of(ui, &items, true) { out.push(Msg::Set("training.pick", if i == 0 { "learned" } else { "all" }.into())) }
                    ui.add_space(4.0);
                    if kit::option(ui, t("All learned cases"), qbix_core::i18n::plural(learned.len(), "{0} case", "{0} cases"), same(&pool, &learned)) && !learned.is_empty() { out.push(Msg::Pool(learned.clone())) }
                    if kit::option(ui, t("Recommended"), if recommended.is_empty() { t("No recommendation yet") } else { t("Your slowest learned cases") }, same(&pool, &recommended)) && !recommended.is_empty() { out.push(Msg::Pool(recommended.clone())) }
                });
                kit::scroll(ui, "choose", |ui| {
                    egui::Frame::new().inner_margin(Margin { right: 10, ..Margin::ZERO }).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (heading, sets) in Self::groups(ctx) {
                            // A set counts its learned cases only, when those are chosen from; one without any is left out.
                            let sets: Vec<(&qbix_core::catalog::Set, Vec<&Case>)> = sets.into_iter().map(|s| (s, catalog().cases_of_set(&s.id).filter(|c| !only_learned || ctx.store.is_learned(&c.id)).collect::<Vec<_>>())).filter(|(_, cases)| !cases.is_empty()).collect();
                            if sets.is_empty() { continue }
                            ui.add_space(18.0);
                            kit::label(ui, heading);
                            ui.add_space(8.0);
                            ui.spacing_mut().item_spacing.y = 8.0;
                            for (s, cases) in sets {
                                let chosen = cases.iter().filter(|c| pool.contains(&c.id)).count();
                                let (on, partial) = (chosen == cases.len(), chosen > 0 && chosen < cases.len());
                                // One line: the set and how many of its cases are chosen, a press taking or leaving
                                // them all; beside it, a button of its own opens them, to choose some.
                                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), egui::Sense::hover());
                                let (card, open) = (Rect::from_min_max(row.min, pos2(row.right() - 48.0 - 8.0, row.bottom())), Rect::from_min_max(pos2(row.right() - 48.0, row.top()), row.max));
                                let bits = vec![
                                    Bit::Text(t(&s.label), 15.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }),
                                    Bit::Fill,
                                    Bit::Text(format!("{chosen}/{}", cases.len()), 13.0, 500, if on || partial { acc_mute() } else { ink3() }),
                                ];
                                if press(Look::Chip { on }, bits).radius(10.0).padding(14.0, 0.0).id(("set", s.id.as_str())).show_at(ui, card).clicked() { out.push(Msg::ToggleSet(s.id.clone())) }
                                let r = press(Look::Soft, vec![Bit::Icon(icon::CHEVRON_RIGHT, 18.0, ink())]).radius(10.0).padding(0.0, 0.0).id(("open-set", s.id.as_str())).show_at(ui, open);
                                if kit::hint(r, t("Choose its cases")).clicked() { out.push(Msg::Drawer(Some(Pane::Set(s.id.as_str())))) }
                            }
                        }
                    });
                });
            },
        );
    }

    /// A set's cases, each chosen or not by a press on its tile; the whole set at once over them.
    fn set_view(&self, ui: &mut Ui, ctx: &Ctx, id: &'static str, out: &mut Vec<Msg>) {
        let pool = Self::pool(ctx);
        let only_learned = Self::only_learned(ctx);
        let cases: Vec<&Case> = catalog().cases_of_set(id).filter(|c| !only_learned || ctx.store.is_learned(&c.id)).collect();
        let chosen = cases.iter().filter(|c| pool.contains(&c.id)).count();
        // The learned cases alone, or all: as in the choice of the sets, what shows is what is trained.
        ui.spacing_mut().item_spacing.y = 14.0;
        let items = [(t("Learned"), only_learned), (t("All cases"), !only_learned)];
        if let Some(i) = kit::segments_of(ui, &items, true) { out.push(Msg::Set("training.pick", if i == 0 { "learned" } else { "all" }.into())) }
        if cases.is_empty() { return kit::middle(ui, "set-cases", |ui| kit::empty(ui, t("No learned case in this set"), t("Choose among all cases to pick from every one."))) }
        kit::scroll(ui, "set-cases", |ui| {
            egui::Frame::new().inner_margin(Margin { right: 10, ..Margin::ZERO }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 14.0;
                if kit::option(ui, t("The whole set"), tf("{0} of {1} chosen", &[&chosen, &cases.len()]), chosen == cases.len()) { out.push(Msg::ToggleSet(id.to_string())) }
                // By group, as the algorithms show them: a case is found by its shape. Every tile as wide as the
                // others, a short group's too: as many a row as fit at 100.
                let groups: Vec<(String, Vec<&Case>)> = catalog().groups(id).into_iter().map(|(g, cs)| (g, cs.into_iter().filter(|c| cases.iter().any(|k| k.id == c.id)).collect::<Vec<_>>())).filter(|(_, cs)| !cs.is_empty()).collect();
                let many = groups.len() > 1;
                let full = ui.available_width();
                let per = ((full + 8.0) / (100.0 + 8.0)).floor().max(1.0);
                let w = ((full - 8.0 * (per - 1.0)) / per).floor();
                for (group, cs) in groups {
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        if many { kit::label(ui, t(&group)); }
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                            for &c in &cs {
                                let on = pool.contains(&c.id);
                                let size = (w - 24.0).min(120.0);
                                let name = crate::press::galley1(ui, c.title().to_string(), 13.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }, w - 8.0);
                                let (rect, _) = ui.allocate_exact_size(vec2(w, 12.0 + size + 6.0 + name.size().y + 10.0), egui::Sense::hover());
                                if press(Look::Chip { on }, vec![]).radius(12.0).padding(0.0, 0.0).id(("pick-case", c.id.as_str())).show_at(ui, rect).clicked() { out.push(Msg::ToggleCase(c.id.clone())) }
                                // A learned case is marked as the algorithms mark it: a check at its corner.
                                let learned = ctx.store.is_learned(&c.id);
                                let pic = egui::Rect::from_min_size(pos2(rect.center().x - size / 2.0, rect.top() + 12.0), vec2(size, size));
                                diagram::draw_case(ui, pic, c);
                                kit::learned_mark(ui, &c.id, pos2(rect.right() - 6.0 - 9.0, rect.top() + 6.0 + 9.0), learned);
                                ui.painter().galley(pos2(rect.center().x - name.size().x / 2.0, pic.bottom() + 6.0), name, egui::Color32::WHITE);
                            }
                        });
                    });
                }
            });
        });
    }

    /// Whether a set adds its learned cases only to those trained.
    fn only_learned(ctx: &Ctx) -> bool { ctx.store.settings.pref("training.pick") != Some("all") }

    fn by_case_view(&self, ui: &mut Ui, ctx: &Ctx) {
        let mut rows: Vec<(&Case, Option<&CaseStats>)> = self.round(ctx).iter().filter_map(|id| catalog().case(id)).map(|c| (c, self.stats.get(&c.id))).collect();
        if rows.is_empty() { return kit::middle(ui, "by-case", |ui| kit::empty(ui, t("No attempt yet"), t("Each case's figures show here once trained."))) }
        rows.sort_by(|a, b| b.1.and_then(|s| s.mean).unwrap_or(f64::MAX).total_cmp(&a.1.and_then(|s| s.mean).unwrap_or(f64::MAX)));
        kit::scroll(ui, "by-case", |ui| {
            egui::Frame::new().inner_margin(Margin { right: 10, ..Margin::ZERO }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (c, s) in rows {
                    kit::line(c.title().to_string()).lead(move |ui| { diagram::case(ui, c, 40.0); }).sub(s.map_or_else(|| t("Not trained yet"), |s| tf("{0} attempts · best {1}", &[&s.count, &fmt_time(s.best)]))).value(fmt_time(s.and_then(|s| s.mean))).show(ui);
                }
            });
        });
    }

    /// The daily training: today's parts in their order, what each asks for and how far it is, the streak over them;
    /// the start at the foot. What they are is set up in the setup, changed in the settings' pane.
    fn daily_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let store = &ctx.store;
        let chosen = routine::chosen(store);
        let next = routine::next(store);
        let label = if chosen.is_empty() { t("Choose your modules") } else if next.is_none() { t("Done for today") } else if chosen.iter().any(|m| routine::progress(store, m).0 > 0) { t("Continue the training") } else { t("Start the training") };
        Self::config(ui, "daily", out, (label, next.is_some(), Msg::Start(None)), |ui, out| {
            let (current, longest) = routine::streak(store);
            let days_of = |n: u32| qbix_core::i18n::plural(n as usize, "{0} day", "{0} days");
            let done = chosen.iter().filter(|m| routine::done(store, m)).count();
            kit::stats(ui, vec![(t("Streak"), days_of(current)), (t("Longest"), days_of(longest)), (t("Today"), format!("{done} / {}", chosen.len()))]);
            kit::column(ui, 8.0, |ui| {
                if chosen.is_empty() && kit::pick(ui, t("Plan"), t("Set up the training")) { out.push(Msg::SetupOpen) }
                for (i, m) in chosen.iter().enumerate() {
                    if self.part(ui, ctx, i, m, next.as_ref() == Some(m)) { out.push(Msg::Start(Some(m.clone()))) }
                }
            });
            if chosen.iter().any(|m| m == "avg") {
                let d = routine::today(store);
                let [yesterday, week, _] = routine::evolution(store);
                let now = d.average().filter(|_| routine::done(store, "avg"));
                kit::sec(ui, tf("Ao{0} of the day", &[&routine::avg_n(store)]), None, |ui| kit::stats(ui, vec![(t("Today"), fmt_time(now)), (t("Yesterday"), fmt_time(yesterday)), (t("Last 7 days"), fmt_time(week))]));
            }
        });
    }

    /// A part of today's training: its number (a tick once done), what it is and asks for today, how far it is. The
    /// next to do stands out; pressing one starts it.
    fn part(&self, ui: &mut Ui, ctx: &Ctx, i: usize, m: &str, next: bool) -> bool {
        let store = &ctx.store;
        let own = modules::find(store, m);
        let (n, of) = routine::progress(store, m);
        let finished = n >= of;
        let (minutes, goal) = routine::recog_goal(store);
        let detail = match m {
            "learn" => {
                let set = routine::today(store).learn_cases.first().and_then(|c| catalog().case(c)).map(|c| c.set.clone()).or_else(|| routine::learn_set(store, &Self::puzzle(ctx)));
                format!("{}{}", t("Two new cases"), set.and_then(|s| catalog().set(&s)).map_or_else(String::new, |s| format!(" · {}", t(&s.label))))
            }
            "recog" => format!("{} · {}", if minutes { format!("{goal} min") } else { qbix_core::i18n::plural(goal as usize, "{0} case", "{0} cases") }, if routine::recog_sets(store).is_empty() { t("cases you learned") } else { routine::recog_sets(store).iter().filter_map(|s| catalog().set(s)).map(|s| t(&s.label)).collect::<Vec<_>>().join(", ") }),
            "avg" => format!("Ao{} · {}", routine::avg_n(store), t("full solves")),
            _ if let Some(own) = &own => Self::summary(own),
            _ => tf("{0} states in {1} moves", &[&routine::cross_count(store), &routine::cross_moves(store)]),
        };
        let count = if finished { t("Done") } else if (m == "recog" && minutes) || own.is_some_and(|m| m.minutes) { format!("{} / {} min", n / 60, of / 60) } else { format!("{n} / {of}") };
        let disc = Bit::Paint(vec2(30.0, 30.0), Box::new(move |p: &egui::Painter, r: Rect| {
            let (fill, ink_of) = if finished { (fade(ok(), 0.18), ok()) } else if next { (acc(), on_acc()) } else { (track(), ink3()) };
            p.circle_filled(r.center(), 15.0, fill);
            if finished { kit::icon_at(p, r.center(), icon::CHECK, 16.0, ink_of) } else { p.text(r.center(), egui::Align2::CENTER_CENTER, (i + 1).to_string(), egui::FontId::new(14.0, text(600)), ink_of.into()); }
        }));
        let quiet = if next { acc_mute() } else { ink3() };
        let lines = vec![(routine::name(store, m), 15.0, 600, if finished { ink3() } else { ink() }), (detail, 13.0, 400, quiet)];
        press(Look::Chip { on: next }, vec![disc, Bit::Lines(lines, 2.0), Bit::Fill, Bit::Text(count, 13.0, 500, if finished { ok() } else { quiet })]).width(W::Fill).height(None).padding(14.0, 12.0).radius(12.0).id(("part", m)).show(ui).clicked()
    }

    /// The daily training's settings, in their pane: the plan, then each module, chosen or not, its options under it.
    fn daily_settings(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let store = &ctx.store;
        let chosen = routine::chosen(store);
        let set_name = |id: &str| catalog().set(id).map_or_else(|| t("The app chooses"), |s| t(&s.label));
        // A module's one choice among a few: a segmented control, unlike the modules, chosen by their own look.
        let pills = |ui: &mut Ui, key: &'static str, now: String, items: Vec<(String, String)>, out: &mut Vec<Msg>| {
            let names: Vec<(String, bool)> = items.iter().map(|(label, v)| (label.clone(), *v == now)).collect();
            if let Some(i) = kit::segments_of(ui, &names, true) { out.push(Msg::Set(key, items[i].1.clone())) }
        };
        let plan = routine::plan(store, &Self::puzzle(ctx)).unwrap_or_default();
        let plan_label = format!("{}{}", Self::method(ctx).map_or_else(String::new, |m| t(&m.name)), if plan.is_empty() { String::new() } else { format!(" · {}", plan.iter().map(|s| set_name(s)).collect::<Vec<_>>().join(", ")) });
        kit::scroll(ui, "daily-settings", |ui| {
            egui::Frame::new().inner_margin(Margin { right: 10, ..Margin::ZERO }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                if kit::pick(ui, t("Plan"), plan_label) { out.push(Msg::SetupOpen) }
                ui.add_space(16.0);
                for (m, name) in routine::MODULES {
                    let on = chosen.iter().any(|x| x == m);
                    let sub = t(match m { "learn" => "Two new cases a day", "recog" => "Name the case before the time runs out", "avg" => "Full solves, apart from the timer's", _ => "Plan the cross and a first pair" });
                    if kit::option(ui, t(name), sub, on) { out.push(Msg::Module(m.into())) }
                    if !on { continue }
                    match m {
                        "learn" => {
                            if kit::pick(ui, t("Set"), set_name(store.settings.pref("daily.learn.set").unwrap_or(""))) { out.push(Msg::Drawer(Some(Pane::Sets("learn")))) }
                        }
                        "recog" => {
                            let (minutes, amount) = routine::recog_goal(store);
                            // A number of cases or a time: one row each, one choice between them.
                            let now = format!("{}{amount}", if minutes { 'm' } else { 'c' });
                            pills(ui, "daily.recog.goal", now.clone(), [10, 20, 50].iter().map(|n| (qbix_core::i18n::plural(*n, "{0} case", "{0} cases"), format!("c{n}"))).collect(), out);
                            pills(ui, "daily.recog.goal", now, [2, 5, 10].iter().map(|n| (format!("{n} min"), format!("m{n}"))).collect(), out);
                            let sets = routine::recog_sets(store);
                            if kit::pick(ui, t("Cases"), if sets.is_empty() { t("The app chooses") } else { sets.iter().map(|s| set_name(s)).collect::<Vec<_>>().join(", ") }) { out.push(Msg::Drawer(Some(Pane::Sets("recog")))) }
                        }
                        "avg" => pills(ui, "daily.avg.n", routine::avg_n(store).to_string(), [5, 12, 25, 50].iter().map(|n| (format!("Ao{n}"), n.to_string())).collect(), out),
                        _ => {
                            pills(ui, "daily.cross.count", routine::cross_count(store).to_string(), [5, 10, 20].iter().map(|n| (qbix_core::i18n::plural(*n, "{0} state", "{0} states"), n.to_string())).collect(), out);
                            pills(ui, "daily.cross.moves", routine::cross_moves(store).to_string(), routine::CROSS_MOVES.iter().map(|n| (tf("{0} moves", &[n]), n.to_string())).collect(), out);
                        }
                    }
                    ui.add_space(12.0);
                }
                // The modules made here, then those that come with the app.
                ui.add_space(8.0);
                kit::label(ui, t("Modules"));
                for m in store.settings.modules.iter().cloned().chain(modules::ready(&Self::puzzle(ctx)).into_iter().map(|r| r.0)) {
                    if kit::option(ui, m.title(), Self::summary(&m), chosen.contains(&m.id)) { out.push(Msg::Module(m.id)) }
                }
            });
        });
    }

    /// The end of a training: what it tells, then its buttons (a name, its look and what it does each), always in sight.
    /// In the middle of a desktop's window, the buttons under the thumb on a phone; what does not fit scrolls.
    fn ending(ui: &mut Ui, id: &str, width: f32, buttons: Vec<(String, Look, Msg)>, out: &mut Vec<Msg>, tells: impl FnOnce(&mut Ui)) {
        // As wide as what it stands under, which leaves the scroll bar its room.
        let foot = |ui: &mut Ui, out: &mut Vec<Msg>| {
            egui::Frame::new().inner_margin(Margin { right: 10, ..Margin::ZERO }).show(ui, |ui| kit::row(ui, 8.0, |ui| {
                let w = (ui.available_width() - 8.0 * (buttons.len() - 1) as f32) / buttons.len() as f32;
                for (name, look, m) in buttons {
                    if kit::button(look, None, name, false).width(W::Fixed(w)).height(50.0).show(ui).clicked() { out.push(m) }
                }
            }));
        };
        let tells = |ui: &mut Ui| egui::Frame::new().inner_margin(Margin { right: 10, bottom: 8, ..Margin::ZERO }).show(ui, |ui| kit::column(ui, 28.0, tells));
        let room = kit::rest(ui);
        let w = room.width().min(width);
        kit::place(ui, Rect::from_center_size(room.center(), vec2(w, room.height())), Align::Min, |ui| {
            if kit::phone() { return kit::with_foot(ui, (id, "foot"), 16.0, out, foot, |ui, _| { kit::scroll(ui, id, tells); }) }
            kit::middle(ui, (id, "middle"), |ui| {
                ui.spacing_mut().item_spacing.y = 24.0;
                kit::scroll_upto(ui, id, (room.height() - 90.0).max(160.0), tells);
                foot(ui, out);
            });
        });
    }

    /// At the end of a part of the daily training: done, or the next one, started only when asked.
    fn then_next(ctx: &Ctx) -> Vec<(String, Look, Msg)> {
        // Half a phone's width holds a short name only.
        let name = |n: &str| if ctx.phone && n.chars().count() > 10 { t("Next") } else { tf("Next: {0}", &[&n]) };
        match routine::next(&ctx.store) {
            Some(m) => vec![(t("Done"), Look::Soft, Msg::Stop), (name(&routine::name(&ctx.store, &m)), Look::Primary, Msg::Start(Some(m)))],
            None => vec![(t("Done"), Look::Primary, Msg::Stop)],
        }
    }

    /// The end of a module: its figures, then done, or again, or what follows in the daily training.
    fn module_recap(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(m) = &ctx.store.settings.module else { return };
        let daily = ctx.store.settings.prefs.get("training.kind").is_none_or(|k| k == "daily");
        let buttons = if daily { Self::then_next(ctx) } else { vec![(t("Done"), Look::Soft, Msg::Stop), (t("Start again"), Look::Primary, Msg::Begin)] };
        let recognised = m.kind == "recognition";
        // The solves as they are now: one deleted is out, a penalty counts.
        let solved: Vec<training::RecogTry> = self.solves.iter().filter_map(|id| ctx.store.get(*id)).filter_map(|s| Some((s.case_id.clone().unwrap_or_default(), s.value()? as u64, false))).collect();
        let tries = if recognised { &self.tries } else { &solved };
        let wide = !ctx.phone && m.has_cases();
        Self::ending(ui, "module-recap", if wide { 960.0 } else { 560.0 }, buttons, out, |ui| {
            kit::h2(ui, m.title());
            if self.known + self.missed > 0 { kit::stats(ui, vec![(t("Tries"), (self.known + self.missed).to_string()), (t("Found"), self.known.to_string()), (t("Missed"), self.missed.to_string())]) }
            if tries.is_empty() && self.known + self.missed == 0 { kit::stats(ui, vec![(t("Tries"), if m.minutes { self.past.len() } else { self.done as usize }.to_string())]) }
            self.figures_of(ui, ctx, tries, recognised, wide);
        });
    }

    /// What a module is, in a line: what it trains, on what, and how much of it.
    fn summary(m: &Module) -> String {
        let pref = |k: &str| m.prefs.get(k).map(String::as_str);
        let mut parts = vec![];
        match m.kind.as_str() {
            "steps" => {
                if let Some((spec, n)) = steps::of_type(pref("training.steps").unwrap_or("cross-5")) { parts.push(if spec.moves.is_empty() { t(spec.label) } else { tf("{0} in {1} moves", &[&t(spec.label), &n]) }) }
            }
            "blind" => parts.push(t("Blind")),
            kind => {
                parts.push(t(if kind == "recognition" { "Recognition" } else { "Cases" }));
                parts.push(match m.from.as_str() {
                    "learned" => t("cases you learned"),
                    "slowest" => t("Your slowest learned cases"),
                    "due" => t("Due for review"),
                    _ => qbix_core::i18n::plural(m.cases.len(), "{0} case", "{0} cases"),
                });
                if let Some(s) = pref("training.seconds").filter(|s| kind == "recognition" && *s != "0") { parts.push(format!("{s} s")) }
            }
        }
        parts.push(match (m.goal, m.minutes) { (0, _) => t("No end"), (n, true) => format!("{n} min"), (n, false) => qbix_core::i18n::plural(n as usize, "{0} try", "{0} tries") });
        parts.join(" · ")
    }

    /// The modules: those made here, then those that come with the app, each started by a press; beside it, a button
    /// of its own opens its settings (a copy of one that came with the app).
    fn modules_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let own = &ctx.store.settings.modules;
        Self::config(ui, "modules", out, (t("Create a module"), true, Msg::ModuleEdit(None)), |ui, out| {
            let mut row = |ui: &mut Ui, m: &Module, about: String| {
                let mine = !m.id.starts_with("ready:");
                let glyph = match m.kind.as_str() { "recognition" => icon::EYE, "steps" => icon::TARGET, "blind" => icon::LAYERS, _ => icon::TIMER };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let lines = Bit::Lines(vec![(m.title(), 15.0, 600, ink()), (about, 13.0, 400, ink3())], 2.0);
                    let card = press(Look::Chip { on: false }, vec![Bit::Icon(glyph, 18.0, acc_ink()), lines, Bit::Fill]).width(W::Fixed(ui.available_width() - 52.0)).height(None).padding(14.0, 12.0).radius(12.0).id(("module", m.id.as_str())).show(ui);
                    if card.clicked() { out.push(Msg::Start(Some(m.id.clone()))) }
                    let r = press(Look::Soft, vec![Bit::Icon(icon::PENCIL, 16.0, ink2())]).width(W::Fixed(44.0)).height(44.0).padding(0.0, 0.0).radius(12.0).id(("module-edit", m.id.as_str())).show(ui);
                    if kit::hint(r, t(if mine { "Edit" } else { "Make it mine" })).clicked() { out.push(Msg::ModuleEdit(Some(m.id.clone()))) }
                });
            };
            kit::sec(ui, t("My modules"), None, |ui| {
                if own.is_empty() { kit::small(ui, t("Yours will be here: made from nothing, or from one of those below.")); }
                kit::column(ui, 8.0, |ui| for m in own { row(ui, m, Self::summary(m)) });
            });
            kit::sec(ui, t("Ready to go"), None, |ui| {
                kit::column(ui, 8.0, |ui| for (m, about) in modules::ready(&Self::puzzle(ctx)) { row(ui, &m, t(about)) });
            });
        });
    }

    /// A module's settings, all of them: its name, what it trains and on what, how it goes, what ends it, and whether
    /// it is part of the daily training.
    fn editor_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(m) = &ctx.store.settings.module else { return };
        let empty = m.has_cases() && m.from == "picked" && self.round(ctx).is_empty();
        let save = if empty { (t("Choose cases first"), false, Msg::ModuleSave) } else { (t("Save"), true, Msg::ModuleSave) };
        Self::config(ui, "module-editor", out, save, |ui, out| {
            let change = |out: &mut Vec<Msg>, f: &dyn Fn(&mut Module)| {
                let mut new = m.clone();
                f(&mut new);
                out.push(Msg::ModuleDraft(Box::new(new)));
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if press(Look::Soft, vec![Bit::Icon(icon::CHEVRON_LEFT, 18.0, ink())]).width(W::Fixed(36.0)).height(36.0).radius(18.0).padding(0.0, 0.0).show(ui).clicked() { out.push(Msg::ModuleCancel) }
                kit::h2(ui, t(if modules::exists(&ctx.store, &m.id) { "Edit the module" } else { "New module" }));
            });
            kit::sec(ui, t("Name"), None, |ui| {
                let mut name = m.name.clone();
                if kit::field(ui, &t(Self::name_of(Self::kind(ctx))), &mut name).changed() { change(out, &|m| m.name = name.chars().take(40).collect()) }
            });
            kit::sec(ui, t("What it trains"), None, |ui| {
                // The steps and the blind are the 3×3's.
                let kinds: Vec<(&str, &str)> = [("recognition", "Recognition"), ("cases", "Cases"), ("steps", "Steps"), ("blind", "Blind")].into_iter().filter(|k| m.puzzle == "333" || matches!(k.0, "recognition" | "cases")).collect();
                let items: Vec<(String, bool)> = kinds.iter().map(|k| (t(k.1), k.0 == m.kind)).collect();
                if let Some(i) = kit::pills(ui, &items) { change(out, &|m| m.kind = kinds[i].0.into()) }
            });
            if m.has_cases() {
                kit::sec(ui, t("Cases"), None, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    let from = [("learned", "Learned"), ("slowest", "Slowest"), ("due", "Due for review"), ("picked", "My choice")];
                    let items: Vec<(String, bool)> = from.iter().map(|f| (t(f.1), f.0 == m.from)).collect();
                    if let Some(i) = kit::pills(ui, &items) { change(out, &|m| m.from = from[i].0.into()) }
                    let n = qbix_core::i18n::plural(self.round(ctx).len(), "{0} case", "{0} cases");
                    if m.from != "picked" { kit::small(ui, tf("{0} now", &[&n])); } else if kit::pick(ui, t("Choose cases"), n) { out.push(Msg::Drawer(Some(Pane::Choose))) }
                });
            }
            match m.kind.as_str() {
                "recognition" => {
                    Self::pace(ui, ctx, out);
                    Self::view_settings(ui, ctx, out);
                }
                "cases" => self.order_and_auf(ui, ctx, out),
                "steps" => {
                    self.step_choice(ui, ctx, out);
                    let check = ctx.store.settings.pref("training.check") == Some("on");
                    kit::sec(ui, t("How it goes"), None, |ui| {
                        let items = [(t("Against the time"), !check), (t("In the head"), check)];
                        if let Some(i) = kit::segments_of(ui, &items, true) { out.push(Msg::Set("training.check", if i == 1 { "on" } else { "off" }.into())) }
                    });
                }
                _ => {}
            }
            kit::sec(ui, t("What ends it"), None, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                let items = [(t("Tries"), m.goal > 0 && !m.minutes), (t("Minutes"), m.goal > 0 && m.minutes), (t("No end"), m.goal == 0)];
                if let Some(i) = kit::segments_of(ui, &items, true) { change(out, &|m| (m.goal, m.minutes) = [(20, false), (5, true), (0, false)][i]) }
                if m.goal > 0 {
                    let (most, step) = if m.minutes { (60.0, 1.0) } else { (100.0, 1.0) };
                    let text = if m.minutes { format!("{} min", m.goal) } else { qbix_core::i18n::plural(m.goal as usize, "{0} try", "{0} tries") };
                    if let Some(v) = kit::slider(ui, t("How much"), text, m.goal as f32, 1.0..=most, step) { change(out, &|m| m.goal = v as u32) }
                }
            });
            let daily = routine::in_daily(&ctx.store, &m.id);
            if kit::option(ui, t("In the daily training"), t("One of the parts of each day"), daily) { out.push(Msg::Module(m.id.clone())) }
            if modules::exists(&ctx.store, &m.id) && kit::button(Look::Danger, Some(icon::TRASH), t("Delete this module"), false).width(W::Fill).show(ui).clicked() { out.push(Msg::ModuleDelete(m.id.clone())) }
        });
    }

    /// The end of a recognition: its figures, then done or again.
    fn recog_recap(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let buttons = vec![(t("Done"), Look::Soft, Msg::Stop), (t("Start again"), Look::Primary, Msg::Begin)];
        Self::ending(ui, "recog-recap", 960.0, buttons, out, |ui| {
            kit::h2(ui, t("Recognition"));
            self.figures_of(ui, ctx, &self.tries, true, !ctx.phone);
        });
    }

    /// What the recognition just done tells: its times, how it goes against the sessions before, its groups and the
    /// cases to improve; the last two side by side when `wide`. Only a recognition is kept with those before (`kept`).
    fn figures_of(&self, ui: &mut Ui, ctx: &Ctx, tries: &[training::RecogTry], kept: bool, wide: bool) {
        let Some(r) = training::recognition(tries) else { return };
        let time = |ms: f64| fmt_time(Some(ms));
        let last = if r.out > 0 { (t("Time ran out"), r.out.to_string()) } else { (t("Standard deviation"), time(r.deviation)) };
        kit::stats(ui, vec![(t(if kept { "Cases" } else { "Tries" }), r.count.to_string()), (t("Mean"), time(r.mean)), (t("Median"), time(r.median)), (t("Best"), time(r.best)), (t("Worst"), time(r.worst)), last]);
        if !kept { return if !r.groups.is_empty() { Self::recog_lists(ui, &r, &[], wide) } }
        // This session is the last one kept.
        let all = &ctx.store.recognition;
        let changes = training::recog_changes(all.split_last().map_or(&[], |x| x.1), tries);
        // The sessions beside this one, over the sets it was on.
        Self::recog_curve(ui, &training::recog_curve(all, |c| r.groups.iter().any(|g| g.0 == c.set)), &changes);
        Self::recog_lists(ui, &r, &changes, wide);
    }

    /// Recognition as it goes over the sessions, whenever it is asked: the mean of each, then the groups and the cases
    /// to improve by their last tries.
    fn recog_progress(&self, ui: &mut Ui, ctx: &Ctx) {
        let puzzle = Self::puzzle(ctx);
        let Some(r) = training::recognition(&training::recog_now(&ctx.store.recognition, &puzzle)) else {
            return kit::middle(ui, "recog-progress", |ui| kit::empty(ui, t("No attempt yet"), t("Each case's figures show here once trained.")));
        };
        kit::scroll(ui, "recog-progress", |ui| {
            egui::Frame::new().inner_margin(Margin { right: 10, ..Margin::ZERO }).show(ui, |ui| kit::column(ui, 28.0, |ui| {
                kit::stats(ui, vec![(t("Mean"), fmt_time(Some(r.mean))), (t("Median"), fmt_time(Some(r.median))), (t("Best"), fmt_time(Some(r.best)))]);
                Self::recog_curve(ui, &training::recog_curve(&ctx.store.recognition, |c| c.puzzle() == puzzle), &[]);
                Self::recog_lists(ui, &r, &[], false);
            }));
        });
    }

    /// The mean of these changes (ms) in words, and whether it is for the better; none without one.
    fn change(list: impl Iterator<Item = f64>) -> Option<(String, bool)> {
        let d = qbix_core::time::mean(&list.map(Some).collect::<Vec<_>>())?;
        Some((tf(if d <= 0.0 { "{0} s faster than before" } else { "{0} s slower than before" }, &[&fmt_time(Some(d.abs()))]), d <= 0.0))
    }

    /// The sessions' means one after the other, and how this one goes against those before; nothing at a first one.
    fn recog_curve(ui: &mut Ui, means: &[Option<f64>], changes: &[(&str, f64)]) {
        let change = Self::change(changes.iter().map(|x| x.1));
        if means.len() < 2 && change.is_none() { return }
        let mut aside = |ui: &mut Ui| if let Some((text, better)) = &change { tx1(ui, text.clone(), 13.0, 600, if *better { ok() } else { bad() }); };
        kit::sec(ui, t("Progress"), Some(&mut aside), |ui| if means.len() > 1 { crate::charts::trend(ui, means, means, true, 120.0) });
    }

    /// Recognition's groups from the fastest to the slowest, and the cases slower than the mean, side by side when
    /// `wide`; under each, what it gained or lost where `changes` knows.
    fn recog_lists(ui: &mut Ui, r: &training::Recognition, changes: &[(&str, f64)], wide: bool) {
        let time = |ms: f64| fmt_time(Some(ms));
        let tries = |n: usize| qbix_core::i18n::plural(n, "{0} try", "{0} tries");
        let one_set = r.groups.iter().all(|g| g.0 == r.groups[0].0);
        let longest = r.groups.last().map_or(1.0, |g| g.2.max(1.0));
        let groups = |ui: &mut Ui| {
            kit::sec(ui, t("Groups, fastest first"), None, |ui| kit::rows(ui, |ui| for &(set, group, mean, n) in &r.groups {
                let name = if one_set { t(group) } else { format!("{} · {}", catalog().set(set).map_or_else(String::new, |s| t(&s.label)), t(group)) };
                let change = Self::change(changes.iter().filter(|x| catalog().case(x.0).is_some_and(|c| c.set == set && c.group == group)).map(|x| x.1));
                kit::line(name).sub(change.map_or_else(|| tries(n), |c| format!("{} · {}", tries(n), c.0))).right(move |ui| {
                    kit::short_bar(ui, 72.0, (mean / longest) as f32, acc());
                    tx1(ui, time(mean), 15.0, 600, ink());
                }).show(ui);
            }));
        };
        let slow = |ui: &mut Ui| {
            kit::sec(ui, t("Cases to improve"), None, |ui| kit::rows(ui, |ui| for &(c, mean, n) in r.slow.iter().take(8) {
                let change = Self::change(changes.iter().filter(|x| x.0 == c.id).map(|x| x.1));
                let sub = change.map_or_else(|| tf("{0} s over the mean", &[&time(mean - r.mean)]), |c| c.0);
                kit::line(c.title().to_string()).lead(move |ui| { diagram::case(ui, c, 44.0); }).sub(format!("{} · {sub}", tries(n))).right(move |ui| { tx1(ui, time(mean), 15.0, 600, ink()); }).show(ui);
            }));
        };
        if !wide || r.slow.is_empty() {
            groups(ui);
            if !r.slow.is_empty() { slow(ui) }
            return;
        }
        ui.spacing_mut().item_spacing.x = 24.0;
        ui.columns(2, |cols| {
            groups(&mut cols[0]);
            slow(&mut cols[1]);
        });
    }

    fn recap_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let d = routine::today(&ctx.store);
        let title = if routine::next(&ctx.store).is_none() && !routine::chosen(&ctx.store).is_empty() { t("Done for today") } else { t("Training") };
        // What follows today, started only when asked.
        let buttons = Self::then_next(ctx);
        // A recognition's figures take two columns.
        let wide = !ctx.phone && !self.tries.is_empty();
        Self::ending(ui, "recap", if wide { 960.0 } else { 560.0 }, buttons, out, |ui| {
            kit::h2(ui, title);
            if d.learn > 0 || d.recog > 0 || d.tried > 0 {
                kit::rows(ui, |ui| {
                    if d.learn > 0 {
                        let cases = d.learn_cases.iter().filter_map(|c| catalog().case(c)).map(|c| c.title().to_string()).collect::<Vec<_>>().join(", ");
                        kit::line(t("Learn new cases")).sub(cases).value(if d.learn >= routine::LEARN_TRIES { t("Learned") } else { format!("{} / {}", d.learn, routine::LEARN_TRIES) }).show(ui);
                    }
                    if d.recog > 0 { kit::line(t("Recognition")).sub(qbix_core::i18n::plural(d.recog as usize, "{0} case", "{0} cases")).value(tf("mean {0}", &[&fmt_solve(d.recog_ms / d.recog as u64, Default::default())])).show(ui); }
                    if d.tried > 0 { kit::line(t("Cross + 1")).sub(tf("{0} moves", &[&d.cross_moves])).value(tf("{0} found of {1}", &[&d.found, &d.tried])).show(ui); }
                });
            }
            self.figures_of(ui, ctx, &self.tries, true, wide);
            self.figures(ui, ctx);
        });
    }

    /// Today's modules, how far each is, and what starts them.
    fn figures(&self, ui: &mut Ui, ctx: &Ctx) {
        let store = &ctx.store;
        let chosen = routine::chosen(store);
        let (current, longest) = routine::streak(store);
        let days_of = |n: u32| qbix_core::i18n::plural(n as usize, "{0} day", "{0} days");
        let d = routine::today(store);
        let [yesterday, week, month] = routine::evolution(store);
        // Today's counts once it has all its times.
        let now = d.average().filter(|_| routine::done(store, "avg"));
        // Against the day before: faster in green, slower in red.
        let change = match (now, yesterday) {
            (Some(a), Some(b)) => format!(" ({}{:.2})", if a <= b { "−" } else { "+" }, (a - b).abs() / 1000.0),
            _ => String::new(),
        };
        kit::column(ui, 32.0, |ui| {
            kit::sec(ui, t("Streak"), None, |ui| kit::stats(ui, vec![(t("Current"), days_of(current)), (t("Longest"), days_of(longest)), (t("Today"), format!("{} / {}", chosen.iter().filter(|m| routine::done(store, m)).count(), chosen.len()))]));
            if !chosen.iter().any(|m| m == "avg") && d.avg.is_empty() { return }
            let mut aside = |ui: &mut Ui| kit::aside(ui, format!("{} / {}", d.avg.len(), routine::avg_n(store)));
            kit::sec(ui, t("Average"), Some(&mut aside), |ui| {
                kit::rows(ui, |ui| {
                    kit::line(t("Today")).value(format!("{}{change}", fmt_time(now))).show(ui);
                    kit::line(t("Yesterday")).value(fmt_time(yesterday)).show(ui);
                    kit::line(t("Last 7 days")).value(fmt_time(week)).show(ui);
                    kit::line(t("Last 30 days")).value(fmt_time(month)).show(ui);
                });
            });
        });
    }

    /// A module's try laid out as on the timer: the scramble at the top, the rest of the window the pad with the time
    /// in its middle, what there is to press at its foot (gone while a solve runs).
    #[allow(clippy::too_many_arguments)]
    fn stage(&self, ui: &mut Ui, ctx: &Ctx, last: Option<String>, out: &mut Vec<Msg>, picture: Option<Picture>, under: impl FnOnce(&mut Ui), foot: impl FnOnce(&mut Ui, &mut Vec<Msg>)) {
        let a = self.chrome();
        let running = matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready);
        let digits = if running { fmt_time(Some(self.timer.elapsed(self.now) as f64)) } else { last.unwrap_or_else(|| "0.00".into()) };
        let size = if ctx.phone { 112.0 } else { 200.0 };
        ui.add_space(8.0);
        // The case drawn in place of the moves that make it, when its setup is not shown.
        // A step's state comes with its moves: they are what scrambles the cube.
        if picture.is_some() && self.acts(ctx) != Kind::Steps && !Self::setup_shown(ctx) { return self.stage_rest(ui, ctx, digits, size, out, picture, under, foot) }
        let text = if self.scramble.is_empty() { t("Generating a scramble") } else { self.scramble.replace(' ', "\u{2004}") };
        let scramble_size = if ctx.phone { 20.0 } else { 27.0 };
        let mut job = egui::text::LayoutJob::simple(text, egui::FontId::new(scramble_size, crate::theme::text(600)), fade(ink(), self.swap.value.clamp(0.0, 1.0) * a).into(), ui.available_width());
        job.halign = if ctx.phone { Align::Min } else { Align::Center };
        for section in &mut job.sections { section.format.line_height = Some(scramble_size * 1.5) }
        ui.with_layout(egui::Layout::top_down(if ctx.phone { Align::Min } else { Align::Center }), |ui| ui.add(egui::Label::new(job).selectable(false)));
        self.stage_rest(ui, ctx, digits, size, out, picture, under, foot)
    }

    /// The rest of a try under what it starts from: the pad with the time in its middle, what to press at its foot.
    #[allow(clippy::too_many_arguments)]
    fn stage_rest(&self, ui: &mut Ui, ctx: &Ctx, digits: String, size: f32, out: &mut Vec<Msg>, picture: Option<Picture>, under: impl FnOnce(&mut Ui), foot: impl FnOnce(&mut Ui, &mut Vec<Msg>)) {
        let a = self.chrome();
        ui.add_space(16.0);
        let room = kit::rest(ui);
        let foot_h = 84.0;
        let middle = Rect::from_min_max(room.min, pos2(room.right(), room.bottom() - foot_h - 10.0));
        // Under a case drawn the time gives way: the case takes all that the time and the words leave.
        let h = middle.height();
        let size = if picture.is_some() { size.min(h * 0.14) } else { size.min((h - 70.0) * 0.8) }.max(40.0);
        // A long time in smaller digits, in the same room: nothing moves as a minute passes.
        let font = size * if digits.len() > 5 { 0.8 } else { 1.0 };
        let (began, ended) = kit::hold(ui, middle, "module-pad");
        if began { out.push(Msg::Press) }
        if ended { out.push(Msg::Release) }
        let words = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            let g = ui.fonts_mut(|f| f.layout_no_wrap(digits, egui::FontId::new(font, display(600)), mix(mix(ink(), bad(), self.hold.value), ok(), self.ready.value).into()));
            let (r, _) = ui.allocate_exact_size(vec2(g.size().x, size), egui::Sense::hover());
            ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, egui::Color32::WHITE);
            under(ui);
            tx(ui, self.pad_hint(ctx), 13.0, if self.goes_on() { 600 } else { 400 }, if self.goes_on() { acc_ink() } else { ink3() });
        };
        kit::place(ui, middle, Align::Center, |ui| match picture {
            Some(picture) => kit::pictured(ui, "module-time", 10.0, picture, words),
            None => kit::middle(ui, "module-time", words),
        });
        if a > 0.5 { kit::place(ui, Rect::from_min_max(pos2(room.left(), room.bottom() - foot_h), room.max), Align::Center, |ui| foot(ui, out)); }
    }

    /// Learning: the case and its algorithm in view while it is learned alone, hidden until asked for afterwards.
    fn average_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let d = routine::today(&ctx.store);
        let last = d.avg.last().filter(|_| self.revealed).copied();
        self.stage(ui, ctx, last.map(|(ms, p)| fmt_solve(ms, p)), out, None, |_| {}, |ui, out| {
            let Some((_, penalty)) = last else {
                ui.add_space(40.0);
                return;
            };
            kit::centre_row(ui, "avg-fixes", 8.0, |ui| {
                for (label, p) in [("+2", Penalty::Plus2), ("DNF", Penalty::Dnf)] {
                    if press(if penalty == p { Look::Tonal } else { Look::Soft }, vec![Bit::Text(label.into(), 13.0, 600, if penalty == p { acc_ink() } else { ink() })]).height(40.0).padding(16.0, 0.0).show(ui).clicked() { out.push(Msg::AvgPenalty(p)) }
                }
                if kit::button(Look::Soft, None, t("Delete last try"), false).show(ui).clicked() { out.push(Msg::AvgDelete) }
            });
        });
    }

    /// What a module without a timer fills the window with: what to look at, as large as the room lets it be, a few
    /// words under it, the answers under the thumb.
    #[allow(clippy::too_many_arguments)]
    fn focus(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>, top: impl FnOnce(&mut Ui), picture: impl FnOnce(&mut Ui, egui::Vec2), under: impl FnOnce(&mut Ui), foot: impl FnOnce(&mut Ui, &mut Vec<Msg>)) {
        top(ui);
        let phone = ctx.phone;
        kit::with_foot(ui, "focus-foot", 16.0, out, |ui, out| {
            ui.vertical_centered(|ui| {
                let w = if phone { ui.available_width() } else { ui.available_width().min(420.0) };
                ui.allocate_ui(vec2(w, 0.0), |ui| {
                    ui.set_width(w);
                    foot(ui, out)
                });
            });
        }, |ui, _| kit::pictured(ui, "focus-middle", 14.0, picture, under));
    }

    /// Two answers side by side, each as wide as the other.
    fn answers(ui: &mut Ui, no: Msg, yes: Msg, yes_name: String, out: &mut Vec<Msg>) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let w = (ui.available_width() - 10.0) / 2.0;
            if kit::button(Look::Danger, None, t("Missed"), false).width(W::Fixed(w)).height(56.0).show(ui).clicked() { out.push(no) }
            if kit::button(Look::Primary, None, yes_name, false).width(W::Fixed(w)).height(56.0).show(ui).clicked() { out.push(yes) }
        });
    }

    /// What a recognition session counts: its cases, and their mean once one was timed.
    fn recog_count(tries: &[training::RecogTry]) -> String {
        let cases = qbix_core::i18n::plural(tries.len(), "{0} case", "{0} cases");
        let Some(r) = training::recognition(tries) else { return cases };
        format!("{cases} · {}", tf("mean {0}", &[&fmt_time(Some(r.mean))]))
    }

    /// Recognition: the case large in the middle, its time running from when it shows (or its seconds running out),
    /// then its name, its algorithm and the time it took.
    fn recog_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(c) = self.current.as_deref().and_then(|id| catalog().case(id)) else { return };
        let seconds = Self::seconds(ctx);
        let elapsed = (self.now - self.shown_at).as_secs_f32();
        let shown = Self::shown(ctx);
        // With a smart cube, the case is first set up on it: its time runs once it stands there, until it is solved.
        let smart = seconds == 0 && ctx.smart.cube.is_some();
        let done = if ctx.phone { t("Tap once it is solved") } else { t("Space once it is solved") };
        self.live_options(ui, ctx, c, false, out);
        // The whole window under them is what is pressed: done, then the next case.
        if ui.interact(ui.available_rect_before_wrap(), egui::Id::unique("recog-pad"), egui::Sense::click()).clicked() { out.push(if self.revealed { Msg::Next } else { Msg::Recognised }) }
        kit::pictured(ui, "focus-middle", 18.0, |ui, room| { diagram::case_in(ui, c, room, shown); }, |ui| {
            ui.spacing_mut().item_spacing.y = 18.0;
            if self.revealed {
                tx(ui, format!("{}{}", c.title(), c.detail().map_or_else(String::new, |d| format!(" · {d}"))), 22.0, 600, ink());
                Self::centred_text(ui, Self::alg_of(ctx, c), 17.0, 600, ink());
                if let Some(&(_, ms, false)) = self.tries.last() { tx(ui, fmt_solve(ms, Default::default()), 34.0, 600, acc_ink()); }
                if seconds > 0 {
                    let left = 1.0 - (self.now - self.answered_at).as_secs_f32() / Self::pause(ctx).as_secs_f32().max(0.01);
                    kit::short_bar(ui, 240.0, left.clamp(0.0, 1.0), ink3());
                }
                tx(ui, if ctx.phone { t("Tap for the next one") } else { t("Press Space for the next one") }, 13.0, 600, acc_ink());
            } else if seconds > 0 {
                let gone = (elapsed / seconds as f32).clamp(0.0, 1.0);
                kit::short_bar(ui, 240.0, 1.0 - gone, acc());
                kit::small(ui, tf("{0} s left for this case", &[&format!("{:.1}", seconds as f32 * (1.0 - gone))]));
                kit::small(ui, done);
            } else if smart && !self.armed {
                kit::small(ui, t("Set the case up on your cube"));
                Self::centred_text(ui, self.scramble.clone(), 17.0, 600, ink());
            } else {
                tx(ui, format!("{:.1}", elapsed), 34.0, 600, ink2());
                kit::small(ui, if smart { t("Solve it: the cube stops the time") } else { done });
            }
        });
    }

    /// What a running training lets change without leaving it: how its cases are drawn and, where they are solved,
    /// whether their setup and their solution show. One row, each press as tall as the others, from the left on a
    /// phone as the scramble is; gone with the rest while a time runs.
    fn live_options(&self, ui: &mut Ui, ctx: &Ctx, c: &Case, solved: bool, out: &mut Vec<Msg>) {
        let shown = Self::shown(ctx);
        let h = if ctx.phone { 44.0 } else { 40.0 };
        let chip = |ui: &mut Ui, name: String, on: bool| press(Look::Chip { on }, vec![Bit::Text(name, 14.0, 500, if on { ink() } else { ink2() })]).height(h).radius(12.0).padding(14.0, 0.0).show(ui).clicked();
        let row = |ui: &mut Ui| {
            ui.multiply_opacity(self.chrome());
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            if crate::cube3d::top_view(&c.stage) && let Some(m) = Self::view_choice(ui, shown.solid, false) { out.push(m) }
            if shown.solid && chip(ui, t("Hidden stickers"), shown.hints) { out.push(Self::hints_toggle(shown.hints)) }
            if !solved { return }
            let (setup, solution) = (Self::setup_shown(ctx), Self::solution_shown(ctx));
            if chip(ui, t("Setup"), setup) { out.push(Msg::Set("training.setup", if setup { "off" } else { "on" }.into())) }
            if chip(ui, t("Solution"), solution) { out.push(Msg::Set("training.solution", if solution { "off" } else { "on" }.into())) }
        };
        ui.add_space(8.0);
        if ctx.phone { ui.horizontal_wrapped(row); } else { kit::centre_row(ui, "live-options", 8.0, row) }
    }

    /// Whether the last layer's cases show in 3D rather than from above.
    fn solid(ctx: &Ctx) -> bool { ctx.store.settings.pref("training.view") != Some("top") }

    /// How a training draws its cases: in 3D or from above, with the far sides' stickers that matter or not.
    fn shown(ctx: &Ctx) -> diagram::Shown { diagram::Shown { solid: Self::solid(ctx), hints: ctx.store.settings.pref("training.hidden") == Some("on"), room: true } }

    fn hints_toggle(on: bool) -> Msg { Msg::Set("training.hidden", if on { "off" } else { "on" }.into()) }

    /// Whether a case's setup is given to make it on the cube, or the case drawn instead.
    fn setup_shown(ctx: &Ctx) -> bool { ctx.store.settings.pref("training.setup") != Some("off") }

    /// Whether a case's algorithm shows from the start of its try, not once revealed.
    fn solution_shown(ctx: &Ctx) -> bool { ctx.store.settings.pref("training.solution") == Some("on") }

    /// How cases are drawn: in 3D or from above, and, in 3D, the far sides' stickers that matter.
    fn view_settings(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let shown = Self::shown(ctx);
        kit::sec(ui, t("Case view"), None, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            if let Some(m) = Self::view_choice(ui, shown.solid, true) { out.push(m) }
            if shown.solid && kit::option(ui, t("Hidden stickers"), t("The stickers of the far sides that matter, beside the cube"), shown.hints) { out.push(Self::hints_toggle(shown.hints)) }
        });
    }

    /// The choice between a case in 3D and from above; the message that changes it, when pressed.
    fn view_choice(ui: &mut Ui, solid: bool, fill: bool) -> Option<Msg> {
        let items = [("3D".to_string(), solid), (t("Top view"), !solid)];
        kit::segments_of(ui, &items, fill).map(|i| Msg::Set("training.view", if i == 0 { "3d" } else { "top" }.into()))
    }

    /// The daily cross + 1: the scramble at the top, the state to plan in the middle, found or not under the thumb; its
    /// shortest solutions on demand.
    fn cross_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (spec, n) = self.target(ctx);
        let asked = if self.module.is_some() { tf("Cross + 1 in {0} moves", &[&n]) } else if spec.moves.is_empty() { t(spec.label) } else { tf("{0} in {1} moves", &[&t(spec.label), &n]) };
        let beside = Self::beside(ui);
        self.focus(
            ui,
            ctx,
            out,
            |ui| {
                ui.add_space(8.0);
                let text = if self.scramble.is_empty() { t("Generating a scramble") } else { self.scramble.replace(' ', "\u{2004}") };
                let size = if ctx.phone { 20.0 } else { 27.0 };
                let mut job = egui::text::LayoutJob::simple(text, egui::FontId::new(size, crate::theme::text(600)), fade(ink(), self.swap.value.clamp(0.0, 1.0)).into(), ui.available_width());
                job.halign = if ctx.phone { Align::Min } else { Align::Center };
                for section in &mut job.sections { section.format.line_height = Some(size * 1.5) }
                ui.with_layout(egui::Layout::top_down(if ctx.phone { Align::Min } else { Align::Center }), |ui| ui.add(egui::Label::new(job).selectable(false)));
            },
            |ui, room| if self.scramble.is_empty() { ui.add_space(room.y) } else { self.state_cube(ui, room, beside) },
            |ui| {
                ui.spacing_mut().item_spacing.y = 14.0;
                tx(ui, asked, 17.0, 600, ink());
                if self.revealed && !beside { self.solutions_list(ui) }
            },
            |ui, out| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    if steps::has_solutions(spec) && kit::button(Look::Ghost, Some(icon::EYE), if self.revealed { t("Hide") } else { t("Show the shortest solutions") }, true).show(ui).clicked() { out.push(Msg::Reveal) }
                    Self::answers(ui, Msg::Found(false), Msg::Found(true), t("Found"), out);
                });
            },
        );
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    /// A recognition with a time per case goes on by itself, frame after frame, its answers shown as long as asked.
    #[test]
    fn a_timed_recognition_goes_on_by_itself() {
        let mut store = qbix_core::store::Store::memory();
        store.settings.training_cases.insert("picked".into(), vec!["OLL 21".into(), "OLL 22".into()]);
        for id in ["OLL 21", "OLL 22"] { store.set_learned(id, true, vec![]) }
        for (k, v) in [("training.kind", "recognition"), ("training.seconds", "2"), ("training.pause", "3")] { store.settings.set_pref(k, v) }
        let mut ctx = Ctx::new(store);
        let mut page = Page::new(&ctx);
        let ago = |s| Instant::now() - Duration::from_secs(s);
        let frame = |page: &mut Page, ctx: &mut Ctx, dt: f32| page.step(dt, Instant::now(), ctx).0;
        let _ = page.update(Msg::Begin, &mut ctx);
        let first = page.current.clone();
        assert!(first.is_some() && frame(&mut page, &mut ctx, 0.01) && !page.revealed);
        // Its seconds gone: the answer, counted for those seconds; a press come just too late does not skip it.
        page.shown_at = ago(5);
        assert!(frame(&mut page, &mut ctx, 0.01) && page.revealed);
        assert_eq!((page.tries.len(), page.tries[0].1, page.tries[0].2), (1, 2000, true));
        let _ = page.update(Msg::Next, &mut ctx);
        assert!(page.revealed && page.current == first);
        // Then the pause asked for, no less, and the next case, its time started.
        page.answered_at = ago(2);
        assert!(frame(&mut page, &mut ctx, 0.01) && page.revealed);
        page.answered_at = ago(4);
        assert!(frame(&mut page, &mut ctx, 0.01) && !page.revealed && page.current != first);
        assert!(frame(&mut page, &mut ctx, 0.01) && page.shown_at.elapsed() < Duration::from_secs(1));
        // Back to the one before: it stays. Away for a while: the time stood still.
        let _ = page.update(Msg::Back, &mut ctx);
        assert!(frame(&mut page, &mut ctx, 0.01) && page.revealed && page.current == first);
        page.answered_at = ago(60);
        assert!(frame(&mut page, &mut ctx, 59.0) && page.revealed && page.current == first);
    }

    /// A module made, kept, run to its end from the daily training, its settings never the training's own.
    #[test]
    fn a_module_from_its_making_to_its_end() {
        let mut ctx = Ctx::new(qbix_core::store::Store::memory());
        for (k, v) in [("training.kind", "modules"), ("training.seconds", "8"), ("training.plan.333", "")] { ctx.store.settings.set_pref(k, v) }
        let mut page = Page::new(&ctx);
        let _ = page.update(Msg::ModuleEdit(None), &mut ctx);
        let mut m = ctx.store.settings.module.clone().unwrap();
        (m.name, m.from, m.goal) = ("  Mine ".into(), "picked".into(), 2);
        let id = m.id.clone();
        let _ = page.update(Msg::ModuleDraft(Box::new(m)), &mut ctx);
        let _ = page.update(Msg::Pool(vec!["PLL T".into(), "PLL H".into()]), &mut ctx);
        let _ = page.update(Msg::Seconds(0), &mut ctx);
        let _ = page.update(Msg::Module(id.clone()), &mut ctx);
        let _ = page.update(Msg::ModuleSave, &mut ctx);
        let kept = &ctx.store.settings.modules[0];
        assert_eq!((kept.name.as_str(), kept.cases.len(), kept.prefs["training.seconds"].as_str()), ("Mine", 2, "0"));
        assert!(ctx.store.settings.module.is_none() && Page::seconds(&ctx) == 8 && Page::kind(&ctx) == Kind::Modules);
        // Half of it, left: its figures, then the rest from the daily training.
        ctx.store.settings.set_pref("training.kind", "daily");
        let _ = page.update(Msg::Start(None), &mut ctx);
        assert!(page.zen && Page::kind(&ctx) == Kind::Recognition && page.current.is_some());
        let _ = page.update(Msg::Recognised, &mut ctx);
        let _ = page.update(Msg::Stop, &mut ctx);
        assert!(page.recap && ctx.store.settings.module.is_some());
        let _ = page.update(Msg::Stop, &mut ctx);
        assert!(!page.recap && ctx.store.settings.module.is_none() && routine::progress(&ctx.store, &id) == (1, 2));
        let _ = page.update(Msg::Start(None), &mut ctx);
        let _ = page.update(Msg::Recognised, &mut ctx);
        let _ = page.update(Msg::Next, &mut ctx);
        assert!(page.recap && !page.zen && routine::done(&ctx.store, &id) && routine::next(&ctx.store).is_none());
        // One that was never kept leaves nothing.
        let _ = page.update(Msg::ModuleEdit(Some("ready:pll".into())), &mut ctx);
        let copy = ctx.store.settings.module.clone().unwrap();
        assert!(copy.id.starts_with("own:"));
        let _ = page.update(Msg::Module(copy.id.clone()), &mut ctx);
        let _ = page.update(Msg::ModuleCancel, &mut ctx);
        assert!(!routine::in_daily(&ctx.store, &copy.id) && ctx.store.settings.modules.len() == 1);
        let _ = page.update(Msg::ModuleDelete(id.clone()), &mut ctx);
        assert!(ctx.store.settings.modules.is_empty() && !routine::in_daily(&ctx.store, &id));
    }

    /// States planned in the head are said found or missed, and end the module at its count.
    #[test]
    fn a_planned_module_counts_what_is_found() {
        let mut ctx = Ctx::new(qbix_core::store::Store::memory());
        ctx.store.settings.set_pref("training.kind", "modules");
        let mut page = Page::new(&ctx);
        let _ = page.update(Msg::Start(Some("ready:cross".into())), &mut ctx);
        assert!(page.planned(&ctx));
        for i in 0..10 {
            let _ = page.update(Msg::Scrambled(page.asked, "R U F".into()), &mut ctx);
            let _ = page.update(Msg::Found(i % 2 == 0), &mut ctx);
        }
        assert!(page.recap && (page.known, page.missed) == (5, 5));
    }
}
