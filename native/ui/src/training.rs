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
    RandomAuf,
    Penalty(Penalty),
    Delete,
    Target(String),
    Moves(u32),
    Scrambled(u64, String),
    Solutions(u64, Vec<(String, String)>),
    Knew(bool),
    Seconds(u32),
    /// How the cases come: random, least, slowest, due.
    Order(String),
    /// The daily training: a module chosen or not, started (None: the next one to do), stopped.
    Module(&'static str),
    Start(Option<&'static str>),
    Stop,
    /// One of the daily training's settings.
    Set(&'static str, String),
    /// A set the daily recognition draws from, or not.
    RecogSet(String),
    Found(bool),
    AvgPenalty(Penalty),
    AvgDelete,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pane {
    Choose,
    ByCase,
    /// The sets of a daily module: `learn` or `recog`.
    Sets(&'static str),
}

pub struct Page {
    timer: Timer,
    current: Option<String>,
    previous: Option<String>,
    scramble: String,
    revealed: bool,
    last: Option<i64>,
    session: Option<i64>,
    asked: u64,
    solutions: Option<Vec<(String, String)>>,
    shown_at: Instant,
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
    /// The daily module running, and whether the next one follows it.
    module: Option<&'static str>,
    chain: bool,
    /// The training just ended: its figures show.
    recap: bool,
}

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
            revealed: false,
            last: None,
            session: None,
            asked: 0,
            solutions: None,
            shown_at: Instant::now(),
            known: 0,
            missed: 0,
            open: false,
            pane: Pane::Choose,
            menu: Spring::smooth(0.0),
            menu_open: false,
            focus: Spring::smooth(0.0),
            hold: Spring::quick(0.0),
            ready: Spring::quick(0.0),
            swap: Spring::smooth(1.0),
            now: Instant::now(),
            stats: HashMap::new(),
            stats_revision: u64::MAX,
            module: None,
            chain: false,
            recap: false,
        }
    }

    fn kind(ctx: &Ctx) -> Kind {
        match ctx.store.settings.pref("training.kind") {
            Some("steps") => Kind::Steps,
            Some("recognition") => Kind::Recognition,
            Some("review") => Kind::Review,
            Some("blind") => Kind::Blind,
            Some("cases") => Kind::Cases,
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

    fn puzzle(ctx: &Ctx) -> String { ctx.store.settings.pref("algs.puzzle").unwrap_or("333").to_string() }

    pub fn pool(ctx: &Ctx) -> Vec<String> { ctx.store.settings.training_cases.get("picked").cloned().unwrap_or_default() }

    /// The cases this round draws from: the pool, or the cases due for a review.
    fn round(&self, ctx: &Ctx) -> Vec<String> {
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
        self.revealed = false;
        self.solutions = None;
        self.timer.reset();
        self.last = None;
        self.shown_at = Instant::now();
        self.asked += 1;
        self.swap.set(0.0);
        self.swap.to(1.0);
        if self.acts(ctx) == Kind::Daily {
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
            self.current = None;
            self.scramble.clear();
            return Task::none();
        }
        let pick = self.draw(&round, ctx);
        self.previous = self.current.take();
        self.current = Some(round[pick].clone());
        let c = catalog().case(&round[pick]).unwrap();
        let random_auf = ctx.store.settings.pref("training.auf") != Some("off");
        let (s, _) = qbix_core::scramble::case(c, seed(self.asked));
        self.scramble = if random_auf { s } else { qbix_core::alg::expand(&c.setup) };
        Task::none()
    }

    /// Which case of the round comes next, in the order chosen: at random, the least practised first, the slowest
    /// first, or the soonest due. Never the one just done, when there is another.
    fn draw(&self, round: &[String], ctx: &Ctx) -> usize {
        let random = (seed(self.asked) % round.len() as u64) as usize;
        let others = || (0..round.len()).filter(|&i| round.len() == 1 || self.current.as_ref() != Some(&round[i]));
        let stat = |i: usize| self.stats.get(&round[i]);
        let picked = match if self.module.is_some() { "random" } else { ctx.store.settings.training_order.as_str() } {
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
            return if routine::done(&ctx.store, "avg") { self.finish(ctx) } else { Task::none() };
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
        let ended = self.module == Some("learn") && {
            let ended = routine::learn_tried(&mut ctx.store);
            if routine::today(&ctx.store).learn == routine::LEARN_ALONE { ctx.toast(t("Now among the cases you already know")) }
            ended
        };
        ctx.changed();
        self.refresh_stats(ctx);
        if ended { self.finish(ctx) } else { Task::none() }
    }

    /// A daily module starts: its cases drawn, its first try ready.
    fn start(&mut self, module: &'static str, ctx: &mut Ctx) -> Task<Msg> {
        let puzzle = Self::puzzle(ctx);
        if module == "learn" && routine::learn_cases(&mut ctx.store, &puzzle).is_empty() {
            ctx.toast(t("Every case of this puzzle is learned"));
            return Task::none();
        }
        self.module = Some(module);
        self.open = false;
        (self.known, self.missed) = (0, 0);
        self.current = None;
        self.scramble.clear();
        self.next(ctx)
    }

    /// The module running is done for today: the next one follows when they were started together.
    fn finish(&mut self, ctx: &mut Ctx) -> Task<Msg> {
        self.module = None;
        self.current = None;
        self.scramble.clear();
        self.timer.reset();
        if let Some(m) = routine::next(&ctx.store).filter(|_| self.chain) { return self.start(m, ctx) }
        // Nothing follows: the figures, kept out of the way until now.
        self.recap = true;
        Task::none()
    }

    pub fn step(&mut self, dt: f32, now: Instant, ctx: &mut Ctx) -> (bool, Task<Msg>) {
        self.now = now;
        let mut moving = false;
        for s in [&mut self.menu, &mut self.focus, &mut self.hold, &mut self.ready, &mut self.swap] {
            moving |= s.step(dt);
        }
        let mut task = Task::none();
        if let Some(stop) = self.timer.tick(now) { task = self.stopped(stop, ctx) }
        // Recognition: the card turns over once its seconds are gone.
        if self.acts(ctx) == Kind::Recognition && self.current.is_some() && !self.revealed {
            if now - self.shown_at >= Duration::from_secs(Self::seconds(ctx) as u64) { self.revealed = true } else { moving = true }
        }
        self.follow();
        (moving || self.timer.needs_ticks(), task)
    }

    fn seconds(ctx: &Ctx) -> u32 { ctx.store.settings.pref("training.seconds").and_then(|s| s.parse().ok()).unwrap_or(4) }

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
                (self.module, self.recap) = (None, false);
                ctx.store.settings.set_pref("training.kind", match k { Kind::Daily | Kind::Average => "daily", Kind::Cases => "cases", Kind::Steps => "steps", Kind::Recognition => "recognition", Kind::Review => "review", Kind::Blind => "blind" });
                ctx.changed();
                self.current = None;
                self.scramble.clear();
                task = self.enter(ctx);
            }
            Msg::Press if self.menu_open || matches!(self.acts(ctx), Kind::Recognition | Kind::Daily) || self.module == Some("cross") => {}
            Msg::Press => {
                if self.timer.phase == Phase::Stopped && self.revealed && self.timer.phase != Phase::Running {
                    // After a solve, a press goes on to the next case, then holds.
                    task = self.next(ctx);
                }
                if let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) }
            }
            Msg::Release => {
                if let Some(stop) = self.timer.release(now) { task = self.stopped(stop, ctx) }
            }
            Msg::Next => task = self.next(ctx),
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
                self.menu_open = false;
                self.menu.to(0.0);
                ctx.changed();
            }
            Msg::Pool(ids) => {
                ctx.store.settings.training_cases.insert("picked".into(), ids);
                self.session = None;
                ctx.changed();
                self.current = None;
                task = self.next(ctx);
            }
            Msg::ToggleSet(set) => {
                let mut pool = Self::pool(ctx);
                let ids: Vec<String> = catalog().cases_of_set(&set).map(|c| c.id.clone()).collect();
                if ids.iter().all(|id| pool.contains(id)) { pool.retain(|id| !ids.contains(id)) } else {
                    let new: Vec<String> = ids.into_iter().filter(|id| !pool.contains(id)).collect();
                    pool.extend(new)
                }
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
            Msg::Scrambled(asked, s) => {
                if asked == self.asked {
                    self.scramble = s;
                    self.swap.set(0.0);
                    self.swap.to(1.0);
                }
            }
            Msg::Solutions(asked, r) => if asked == self.asked { self.solutions = Some(r) },
            Msg::Knew(k) => {
                if k { self.known += 1 } else { self.missed += 1 }
                if self.module == Some("recog") {
                    let d = routine::today_mut(&mut ctx.store);
                    d.recog += 1;
                    d.recog_known += k as u32;
                    // A card left open does not count for more than half a minute.
                    d.recog_ms += (now - self.shown_at).as_millis().min(30_000) as u64;
                    routine::settle(&mut ctx.store);
                    ctx.changed();
                    if routine::done(&ctx.store, "recog") { return self.finish(ctx) }
                }
                task = self.next(ctx);
            }
            Msg::Module(m) => {
                routine::toggle(&mut ctx.store, m);
                ctx.changed();
            }
            Msg::Start(m) => {
                self.chain = m.is_none();
                if let Some(m) = m.or_else(|| routine::next(&ctx.store)) { task = self.start(m, ctx) }
            }
            Msg::Stop => {
                (self.module, self.recap) = (None, false);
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
            Msg::RecogSet(set) => {
                let mut sets = routine::recog_sets(&ctx.store);
                if sets.contains(&set) { sets.retain(|s| *s != set) } else { sets.push(set) }
                ctx.store.settings.set_pref("daily.recog.sets", sets.join(","));
                ctx.changed();
            }
            Msg::Found(found) => {
                if let Some(moves) = routine::cross_answered(&mut ctx.store, found) { ctx.toast(tf("Next step: cross + 1 in {0} moves", &[&moves])) }
                ctx.changed();
                task = if routine::done(&ctx.store, "cross") { self.finish(ctx) } else { self.next(ctx) };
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
                ctx.store.settings.training_order = o;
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
                if self.timer.phase == Phase::Running { if let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) } } else if matches!(self.timer.phase, Phase::Holding | Phase::Ready) { self.timer.cancel() } else { self.open = false }
            }
            keyboard::Event::KeyPressed { key, .. } => {
                if self.timer.phase == Phase::Running {
                    if let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) }
                } else if self.module == Some("cross") {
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
                        Key::Named(Named::Space) => return self.update(if self.revealed { Msg::Knew(true) } else { Msg::Reveal }, ctx),
                        Key::Named(Named::Backspace) => return self.update(Msg::Knew(false), ctx),
                        Key::Character(c) if c == "x" => return self.update(Msg::Knew(false), ctx),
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

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let (kind, acts) = (Self::kind(ctx), self.acts(ctx));
        let a = self.chrome();
        let due = training::due_cases(&ctx.store, &self.stats, qbix_core::store::now_ms() as i64).len();
        let body = move |ui: &mut Ui, out: &mut Vec<Msg>| match (acts, self.module) {
            (Kind::Daily, _) if self.recap => self.recap_view(ui, ctx, out),
            (Kind::Daily, _) => self.daily_view(ui, ctx, out),
            (Kind::Average, _) => self.average_view(ui, ctx, out),
            (_, Some("cross")) => self.cross_view(ui, ctx, out),
            (_, Some("learn")) => self.learn_view(ui, ctx, out),
            (_, Some(_)) => self.recog_view(ui, ctx, out),
            (Kind::Steps, _) => self.steps_view(ui, ctx, out),
            (Kind::Blind, _) => self.blind_view(ui, ctx, out),
            _ => self.cases_view(ui, ctx, out),
        };
        // A module running takes the whole window: what leaves it at the top left, then how far it is.
        let module = self.module.and_then(|m| routine::MODULES.iter().find(|x| x.0 == m));
        let mut view = View::new(t("Training"), move |ui: &mut Ui, out: &mut Vec<Msg>| match module {
            Some(&(m, name)) => {
                let (n, of) = routine::progress(&ctx.store, m);
                let count = if m == "recog" && routine::recog_goal(&ctx.store).0 { format!("{} / {} min", n / 60, of / 60) } else { format!("{n} / {of}") };
                ui.spacing_mut().item_spacing.y = 16.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if press(Look::Soft, vec![Bit::Icon(icon::CLOSE, 20.0, fade(ink(), a))]).width(W::Fixed(44.0)).height(44.0).radius(22.0).padding(0.0, 0.0).opacity(a).show(ui).clicked() { out.push(Msg::Stop) }
                    tx1(ui, t(name), 15.0, 600, fade(ink(), a));
                    let counted = crate::press::galley(ui, count.clone(), 13.0, 500, ink3(), f32::INFINITY).size().x;
                    let w = ui.available_width() - counted - 12.0;
                    kit::short_bar(ui, w, n as f32 / of.max(1) as f32, fade(acc(), a));
                    tx1(ui, count, 13.0, 500, fade(ink3(), a));
                });
                body(ui, out)
            }
            None => body(ui, out),
        });
        view.chrome = a;
        if self.module.is_some() || (self.recap && kind == Kind::Daily) {
            view.solo = true;
            return view;
        }
        view.tabs = vec![(t("Daily"), Msg::Kind(Kind::Daily), kind == Kind::Daily), (t("Cases"), Msg::Kind(Kind::Cases), kind == Kind::Cases), (t("Steps"), Msg::Kind(Kind::Steps), kind == Kind::Steps), (t("Recognition"), Msg::Kind(Kind::Recognition), kind == Kind::Recognition), (if due > 0 { format!("{} · {due}", t("Review")) } else { t("Review") }, Msg::Kind(Kind::Review), kind == Kind::Review), (t("Blind"), Msg::Kind(Kind::Blind), kind == Kind::Blind)];
        let puzzle = Self::puzzle(ctx);
        if !matches!(acts, Kind::Steps | Kind::Blind | Kind::Average) {
            let (label, menu_open, open, pane) = (t(&qbix_core::puzzles::puzzle(&puzzle).label), self.menu_open, self.open, self.pane);
            view.tools.push(piece(move |ui, out| if crate::picker::button(ui, label, menu_open, a) { out.push(Msg::Menu(!menu_open)) }));
            view.tools.push(piece(move |ui, out| {
                let r = press(if open { Look::Tonal } else { kit::tool_look() }, vec![Bit::Icon(icon::CHART, 18.0, fade(if open { acc_ink() } else { ink3() }, a))]).width(W::Fixed(kit::tool_size())).height(kit::tool_size()).radius(10.0).padding(0.0, 0.0).opacity(a).show(ui);
                if kit::hint(r, t("By case")).clicked() { out.push(Msg::Drawer(Some(if open { pane } else { Pane::ByCase }))) }
            }));
            view.drawer = Some(self.drawer(ctx));
        }
        if self.menu.value > 0.002 {
            let (m, phone) = (self.menu.value, ctx.phone);
            let right = if phone { 20.0 } else { 40.0 + 360.0 * ctx.drawer + 44.0 };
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

    /// The time of the try: running, or the last one's.
    fn stage_time(&self, ui: &mut Ui, ctx: &Ctx) {
        let running = matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready);
        let digits = if running { fmt_time(Some(self.timer.elapsed(self.now) as f64)) } else { self.last.and_then(|id| ctx.store.get(id)).map_or("0.00".into(), |s| fmt_solve(s.time_ms, s.penalty)) };
        tx1(ui, digits, if ctx.phone { 60.0 } else { 84.0 }, 600, mix(mix(ink(), bad(), self.hold.value), ok(), self.ready.value));
    }

    /// What says how to start, under the time.
    fn pad_hint(&self, ctx: &Ctx) -> String {
        match self.timer.phase {
            Phase::Holding => t("Keep holding…"),
            Phase::Ready => t("Release to start"),
            Phase::Running if ctx.phone => t("Tap to stop"),
            Phase::Running => t("Any key to stop"),
            _ if ctx.phone => t("Hold, then release to start"),
            _ => t("Hold Space, release to start"),
        }
    }

    /// The card a try happens in: the whole card is the pad.
    fn pad(&self, ui: &mut Ui, id: &str, out: &mut Vec<Msg>, add: impl FnOnce(&mut Ui, &mut Vec<Msg>)) {
        let mut inner = Vec::new();
        let (began, ended) = kit::pad_card(ui, id, Margin::symmetric(16, 24), |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;
            add(ui, &mut inner)
        });
        // A button pressed in the pad is not a press of the pad.
        if inner.is_empty() {
            if began { out.push(Msg::Press) }
            if ended { out.push(Msg::Release) }
        }
        out.extend(inner);
    }

    /// The last try's corrections: a penalty, or deleting it.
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

    fn scramble_line(&self, ui: &mut Ui, ctx: &Ctx) {
        let text = if self.scramble.is_empty() { t("Generating a scramble") } else { self.scramble.replace(' ', "\u{2004}") };
        ui.add(egui::Label::new(kit::rich(text, if ctx.phone { 16.0 } else { 17.0 }, 600, fade(ink(), self.swap.value.clamp(0.0, 1.0)))).wrap().halign(Align::Center).selectable(false));
    }

    fn alg_of(ctx: &Ctx, c: &Case) -> String { ctx.store.learned.get(&c.id).and_then(|v| v.first().cloned()).or_else(|| c.algorithms.first().map(|x| x.display())).unwrap_or_default() }

    fn centred_text(ui: &mut Ui, s: String, size: f32, weight: u16, colour: Color) { ui.add(egui::Label::new(kit::rich(s, size, weight, colour)).wrap().halign(Align::Center).selectable(false)); }

    /// Cases, Recognition and Review: the try in its card and the last tries; beside it, what the round draws from.
    fn cases_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let review = self.acts(ctx) == Kind::Review;
        let recognition = self.acts(ctx) == Kind::Recognition;
        if ctx.phone && !review && !recognition && self.current.is_none() {
            kit::with_foot(ui, "choose-foot", 12.0, out, |ui, out| if kit::button(Look::Primary, None, t("Choose cases"), false).width(W::Fill).height(50.0).show(ui).clicked() { out.push(Msg::Drawer(Some(Pane::Choose))) }, |ui, out| {
                kit::scroll(ui, "round", |ui| egui::Frame::new().inner_margin(Margin { right: 8, bottom: 8, ..Margin::ZERO }).show(ui, |ui| self.round_side(ui, ctx, out)));
            });
            return;
        }
        let tries: Vec<(String, String)> = self.session.map_or_else(Vec::new, |id| ctx.store.solves_of(id).rev().take(5).map(|s| (s.case_id.as_deref().and_then(|c| catalog().case(c)).map_or_else(|| t("Solve"), |c| c.title().to_string()), crate::timer::fmt_solve_of(s))).collect());
        kit::cols(
            ui,
            ctx.phone,
            "training-cases",
            out,
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 32.0;
                match self.current.as_deref().and_then(|id| catalog().case(id)) {
                    None => {
                        let (title, sub) = if review { (t("Nothing to review today"), t("The cases you learned come back here when they are due, sooner when they go badly.")) } else { (t("Choose your cases"), t("Train the cases you learned, whole sets, or those you are slowest at.")) };
                        egui::Frame::new().fill(sunken().into()).corner_radius(14).stroke(egui::Stroke::new(1.0, line())).inner_margin(Margin::symmetric(16, 40)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.vertical_centered(|ui| {
                                ui.spacing_mut().item_spacing.y = 18.0;
                                kit::empty(ui, title, sub);
                                if !review && kit::button(Look::Primary, None, t("Choose cases"), false).show(ui).clicked() { out.push(Msg::Drawer(Some(Pane::Choose))) }
                            });
                        });
                    }
                    Some(c) if recognition => self.flash_card(ui, c, ctx, out),
                    Some(c) => self.pad(ui, "case-pad", out, |ui, out| {
                        self.scramble_line(ui, ctx);
                        self.stage_time(ui, ctx);
                        if self.revealed {
                            let st = self.stats.get(&c.id);
                            kit::column(ui, 6.0, |ui| {
                                ui.vertical_centered(|ui| {
                                    ui.spacing_mut().item_spacing.y = 6.0;
                                    diagram::case(ui, c, 120.0);
                                    Self::centred_text(ui, format!("{}{}", c.title(), c.detail().map_or_else(String::new, |d| format!(" · {d}"))), 15.0, 600, ink());
                                    Self::centred_text(ui, Self::alg_of(ctx, c), 16.0, 600, ink());
                                    kit::small(ui, st.map_or_else(|| t("First attempt"), |s| tf("{0} attempts · mean {1} · best {2}", &[&s.count, &fmt_time(s.mean), &fmt_time(s.best)])));
                                });
                            });
                        } else {
                            Self::centred_text(ui, format!("{} {}", self.pad_hint(ctx), t("The case stays hidden until you reveal it.")), 13.0, 400, ink3());
                        }
                        kit::centre_row(ui, "case-actions", 8.0, |ui| {
                            if kit::button(Look::Soft, Some(icon::EYE), if self.revealed { t("Hide case") } else { t("Reveal case") }, false).show(ui).clicked() { out.push(Msg::Reveal) }
                            if kit::button(Look::Primary, None, t("Next case"), false).show(ui).clicked() { out.push(Msg::Next) }
                        });
                        self.fixes(ui, ctx, out);
                    }),
                }
                if !tries.is_empty() {
                    // The session's last tries, the latest first.
                    kit::sec(ui, t("Last tries"), None, |ui| kit::rows(ui, |ui| for (name, time) in &tries { kit::line(name.clone()).value(time.clone()).show(ui); }));
                }
            },
            |ui, out| {
                if recognition {
                    self.deck_side(ui, ctx, out)
                } else if review {
                    self.review_side(ui, ctx)
                } else {
                    self.round_side(ui, ctx, out)
                }
            },
        );
    }

    /// Beside the try: the cases the round draws from, their order, the options, what is worth training.
    fn round_side(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let puzzle = Self::puzzle(ctx);
        let pool = Self::pool(ctx);
        let learned: Vec<String> = catalog().cases.iter().filter(|c| c.puzzle() == puzzle && ctx.store.is_learned(&c.id)).map(|c| c.id.clone()).collect();
        let slow = training::recommend(&ctx.store, &self.stats, 8);
        let recommended: Vec<String> = slow.iter().map(|r| r.0.clone()).collect();
        let (is_learned, is_recommended) = (!pool.is_empty() && pool == learned, !pool.is_empty() && pool == recommended);
        ui.spacing_mut().item_spacing.y = 32.0;
        kit::sec(ui, t("Cases to draw from"), None, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            let items = [(format!("{} · {}", t("Selected"), pool.len()), !pool.is_empty() && !is_learned && !is_recommended), (format!("{} · {}", t("Learned"), learned.len()), is_learned), (format!("{} · {}", t("Recommended"), recommended.len()), is_recommended)];
            match kit::pills(ui, &items) {
                Some(0) => out.push(Msg::Drawer(Some(Pane::Choose))),
                Some(1) => out.push(Msg::Pool(learned.clone())),
                Some(_) => out.push(Msg::Pool(recommended.clone())),
                None => {}
            }
            if !(ctx.phone && self.current.is_none()) && kit::button(Look::Soft, None, t("Choose cases"), true).show(ui).clicked() { out.push(Msg::Drawer(Some(Pane::Choose))) }
        });
        let order = ctx.store.settings.training_order.as_str();
        kit::sec(ui, t("Draw order"), None, |ui| {
            let orders = [("random", "Random"), ("least", "Least practised first"), ("slowest", "Slowest first"), ("due", "Due for review")];
            let items: Vec<(String, bool)> = orders.iter().map(|&(id, label)| (t(label), order == id || (id == "random" && !["least", "slowest", "due"].contains(&order)))).collect();
            if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Order(orders[i].0.into())) }
        });
        kit::sec(ui, t("Options"), None, |ui| {
            kit::rows(ui, |ui| {
                let mut flip = false;
                kit::line(t("Random AUF")).sub(t("Adds a random U turn before the case")).right(|ui| flip = crate::press::switch(ui, ctx.store.settings.pref("training.auf") != Some("off")).clicked()).show(ui);
                if flip { out.push(Msg::RandomAuf) }
            });
        });
        if !slow.is_empty() {
            kit::sec(ui, t("Recommended"), None, |ui| {
                kit::rows(ui, |ui| {
                    for (id, mean, _) in slow.iter().take(3) {
                        let Some(c) = catalog().case(id) else { continue };
                        if kit::line(c.title().to_string()).sub(t("One of your slowest learned cases")).value(fmt_time(Some(*mean))).on(true).show(ui) { out.push(Msg::Pool(vec![id.clone()])) }
                    }
                });
            });
        }
    }

    /// Beside a review: the cases due today.
    fn review_side(&self, ui: &mut Ui, ctx: &Ctx) {
        let due = self.round(ctx);
        ui.spacing_mut().item_spacing.y = 16.0;
        let mut aside = |ui: &mut Ui| kit::aside(ui, qbix_core::i18n::plural(due.len(), "{0} case", "{0} cases"));
        kit::sec(ui, t("Due today"), Some(&mut aside), |ui| {
            let cases: Vec<&Case> = due.iter().take(12).filter_map(|id| catalog().case(id)).collect();
            if cases.is_empty() {
                kit::small(ui, t("Nothing to review today"));
                return;
            }
            kit::rows(ui, |ui| {
                for c in cases {
                    kit::line(c.title().to_string()).lead(move |ui| { diagram::case(ui, c, 36.0); }).sub(self.stats.get(&c.id).and_then(|s| s.mean).map_or_else(|| t("Not trained yet"), |m| tf("target {0}", &[&fmt_time(Some(m * 1.2))]))).show(ui);
                }
            });
        });
        kit::small(ui, t("A case solved within its target time moves up one box. A missed case goes back to box 1."));
    }

    /// Steps: the step, its number of moves and its solutions; beside them the state to solve, in its card.
    fn steps_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (spec, n) = self.target(ctx);
        kit::cols(
            ui,
            ctx.phone,
            "steps",
            out,
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 32.0;
                kit::sec(ui, t("Step"), None, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    for method in ["CFOP", "ZZ", "Roux", "Petrus"] {
                        let specs: Vec<&steps::Spec> = steps::specs().iter().filter(|s| s.method == method).collect();
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.allocate_ui(vec2(52.0, 32.0), |ui| { ui.set_min_width(52.0); ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| tx1(ui, method, 13.0, 500, ink3())) });
                            ui.vertical(|ui| {
                                let items: Vec<(String, bool)> = specs.iter().map(|s| (t(s.label), s.id == spec.id)).collect();
                                if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Target(specs[i].id.to_string())) }
                            });
                        });
                    }
                });
                kit::sec(ui, t("Exact number of moves"), None, |ui| {
                    if spec.moves.is_empty() {
                        kit::small(ui, t("A random state of the step's pieces."));
                    } else {
                        let items: Vec<(String, bool)> = spec.moves.iter().map(|m| (m.to_string(), *m == n)).collect();
                        if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Moves(spec.moves[i])) }
                    }
                });
                if steps::has_solutions(spec) {
                    let mut toggle = |ui: &mut Ui| if press(Look::Ghost, vec![Bit::Text(if self.revealed { t("Hide") } else { t("Show the shortest solutions") }, 13.0, 500, ink3())]).height(24.0).padding(6.0, 0.0).show(ui).clicked() { out.push(Msg::Reveal) };
                    kit::sec(ui, t("Solutions"), Some(&mut toggle), |ui| match (&self.solutions, self.revealed) {
                        (Some(list), true) => kit::rows(ui, |ui| for (m, slot) in list { kit::alg_line(steps::held(m)).value(slot.clone()).show(ui); }),
                        (None, true) => {
                            kit::small(ui, t("Searching the shortest solutions…"));
                        }
                        _ => {
                            kit::small(ui, t("White on the bottom, green in front: the solutions are written as you hold the cube."));
                        }
                    });
                }
            },
            |ui, out| {
                self.pad(ui, "steps-pad", out, |ui, out| {
                    self.scramble_line(ui, ctx);
                    if self.scramble.is_empty() { ui.add_space(170.0) } else { diagram::moves(ui, &self.scramble, 3, crate::cube3d::Mask::Full, false, true, 170.0); }
                    self.stage_time(ui, ctx);
                    tx(ui, self.pad_hint(ctx), 13.0, 400, ink3());
                    if kit::button(Look::Primary, None, t("New state"), false).show(ui).clicked() { out.push(Msg::Next) }
                    self.fixes(ui, ctx, out);
                });
            },
        );
    }

    /// Blindfolded memo: a scramble, its memo in Speffz letter pairs once asked, edges from UF then corners from UFR.
    fn blind_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        kit::cols(
            ui,
            ctx.phone,
            "blind",
            out,
            |ui, out| {
                kit::card(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.spacing_mut().item_spacing.y = 14.0;
                        self.scramble_line(ui, ctx);
                        if self.scramble.is_empty() {
                            ui.add_space(150.0);
                        } else {
                            let mut cube = qbix_core::cube::Cube::solved(3);
                            cube.apply(&self.scramble);
                            let setup = format!("{} {}", self.scramble, qbix_core::alg::upright(&cube).unwrap_or_default());
                            diagram::moves(ui, &setup, 3, crate::cube3d::Mask::Full, false, true, 150.0);
                        }
                        kit::centre_row(ui, "blind-actions", 8.0, |ui| {
                            if kit::button(Look::Soft, Some(icon::EYE), if self.revealed { t("Hide memo") } else { t("Reveal memo") }, false).show(ui).clicked() { out.push(Msg::Reveal) }
                            if kit::button(Look::Primary, None, t("Next scramble"), false).show(ui).clicked() { out.push(Msg::Next) }
                        });
                    });
                });
            },
            |ui, _| {
                ui.spacing_mut().item_spacing.y = 32.0;
                if self.revealed && !self.scramble.is_empty() {
                    let m = qbix_core::bld::memo(&self.scramble);
                    let letters = |ui: &mut Ui, p: &qbix_core::bld::Part| { tx(ui, qbix_core::bld::pairs(&p.targets).join(" · "), 17.0, 600, ink()); };
                    let turned = |p: &qbix_core::bld::Part| if p.turned.is_empty() { t("None") } else { p.turned.iter().collect::<String>() };
                    kit::sec(ui, t("Edges"), None, |ui| letters(ui, &m.edges));
                    kit::sec(ui, t("Corners"), None, |ui| letters(ui, &m.corners));
                    kit::sec(ui, t("Notes"), None, |ui| {
                        kit::rows(ui, |ui| {
                            kit::line(t("Edges flipped in place")).value(turned(&m.edges)).show(ui);
                            kit::line(t("Corners twisted in place")).value(turned(&m.corners)).show(ui);
                            kit::line(t("Parity")).value(if m.edges.parity || m.corners.parity { t("Yes") } else { t("No") }).show(ui);
                        });
                    });
                } else {
                    kit::sec(ui, t("Your memo"), None, |ui| kit::small(ui, t("Memorise the cube, then reveal the memo to check yourself: letter pairs, pieces oriented in place and parity.")));
                }
                kit::sec(ui, t("Scheme"), None, |ui| {
                    kit::rows(ui, |ui| {
                        kit::line(t("Lettering")).value("Speffz").show(ui);
                        kit::line(t("Edge buffer")).value("UF").show(ui);
                        kit::line(t("Corner buffer")).value("UFR").show(ui);
                    });
                });
            },
        );
    }

    /// Recognition: a flash card, the answer once asked, then whether it was known.
    fn flash_card(&self, ui: &mut Ui, c: &Case, ctx: &Ctx, out: &mut Vec<Msg>) {
        let seconds = Self::seconds(ctx);
        let gone = ((self.now - self.shown_at).as_secs_f32() / seconds as f32).clamp(0.0, 1.0);
        egui::Frame::new().fill(sunken().into()).corner_radius(14).stroke(egui::Stroke::new(1.0, line())).inner_margin(Margin::symmetric(16, 24)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 14.0;
                diagram::case(ui, c, 170.0);
                if self.revealed {
                    Self::centred_text(ui, format!("{}{}", c.title(), c.detail().map_or_else(String::new, |d| format!(" · {d}"))), 20.0, 600, ink());
                    Self::centred_text(ui, Self::alg_of(ctx, c), 16.0, 600, ink());
                    kit::centre_row(ui, "flash-answers", 8.0, |ui| {
                        if kit::button(Look::Danger, None, t("Missed"), false).show(ui).clicked() { out.push(Msg::Knew(false)) }
                        if kit::button(Look::Primary, None, t("Got it"), false).show(ui).clicked() { out.push(Msg::Knew(true)) }
                    });
                } else {
                    kit::short_bar(ui, 200.0, 1.0 - gone, acc());
                    kit::small(ui, tf("{0} s left for this case", &[&format!("{:.1}", seconds as f32 * (1.0 - gone))]));
                    if kit::button(Look::Primary, Some(icon::EYE), t("Reveal"), false).show(ui).clicked() { out.push(Msg::Reveal) }
                }
                kit::small(ui, t("Space shows the answer, then counts it known; Backspace, missed."));
            });
        });
    }

    /// Beside the flash cards: the time per case, the round's score, the deck.
    fn deck_side(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let seconds = Self::seconds(ctx);
        ui.spacing_mut().item_spacing.y = 32.0;
        kit::sec(ui, t("Time per case"), None, |ui| {
            let choices = [2u32, 4, 8];
            let items: Vec<(String, bool)> = choices.iter().map(|s| (format!("{s} s"), *s == seconds)).collect();
            if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Seconds(choices[i])) }
        });
        kit::sec(ui, t("This round"), None, |ui| kit::stats(ui, vec![(t("Got it"), self.known.to_string()), (t("Missed"), self.missed.to_string()), (t("Cases"), self.round(ctx).len().to_string())]));
        kit::sec(ui, t("Deck"), None, |ui| if kit::button(Look::Soft, None, t("Choose cases"), true).show(ui).clicked() { out.push(Msg::Drawer(Some(Pane::Choose))) });
    }

    fn drawer<'a>(&'a self, ctx: &'a Ctx) -> Drawer<'a, Msg> {
        let pane = self.pane;
        let title = match pane {
            Pane::Choose => t("Choose cases"),
            Pane::ByCase => t("By case"),
            Pane::Sets(module) => t(if module == "learn" { "Set to learn" } else { "Sets to recognise" }),
        };
        let sub = (!matches!(pane, Pane::Sets(_))).then(|| qbix_core::i18n::plural(Self::pool(ctx).len(), "{0} case chosen", "{0} cases chosen"));
        let body = piece(move |ui: &mut Ui, out: &mut Vec<Msg>| match pane {
            Pane::Choose => self.choose_view(ui, ctx, out),
            Pane::ByCase => self.by_case_view(ui, ctx),
            Pane::Sets(module) => {
                let (learn, puzzle) = (module == "learn", Self::puzzle(ctx));
                let (one, many) = (ctx.store.settings.pref("daily.learn.set").unwrap_or(""), routine::recog_sets(&ctx.store));
                let auto = if learn { one.is_empty() } else { many.is_empty() };
                kit::scroll(ui, "sets", |ui| {
                    egui::Frame::new().inner_margin(Margin { right: 10, ..Margin::ZERO }).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let mut flip = false;
                        kit::line(t("Let the app choose")).sub(if learn { t("The set you are in the middle of") } else { t("The cases you learned") }).right(|ui| flip = crate::press::switch(ui, auto).clicked()).show(ui);
                        if flip { out.push(Msg::Set(if learn { "daily.learn.set" } else { "daily.recog.sets" }, String::new())) }
                        for s in catalog().sets_of(&puzzle) {
                            let on = if learn { one == s.id } else { many.contains(&s.id) };
                            let mut flip = false;
                            kit::line(t(&s.label)).sub(qbix_core::i18n::plural(s.count, "{0} case", "{0} cases")).right(|ui| flip = crate::press::switch(ui, on).clicked()).show(ui);
                            if flip { out.push(if learn { Msg::Set("daily.learn.set", if on { String::new() } else { s.id.clone() }) } else { Msg::RecogSet(s.id.clone()) }) }
                        }
                    });
                });
            }
        });
        Drawer { open: self.open, key: format!("{:?}", self.pane), title, sub, back: None, close: Msg::Drawer(None), body }
    }

    fn choose_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let puzzle = Self::puzzle(ctx);
        let pool = Self::pool(ctx);
        let learned: Vec<String> = catalog().cases.iter().filter(|c| c.puzzle() == puzzle && ctx.store.is_learned(&c.id)).map(|c| c.id.clone()).collect();
        let recommended: Vec<String> = training::recommend(&ctx.store, &self.stats, 8).into_iter().map(|r| r.0).collect();
        kit::with_foot(
            ui,
            "choose-clear",
            16.0,
            out,
            |ui, out| if kit::button(Look::Soft, None, t("Clear the choice"), false).width(W::Fill).enabled(!pool.is_empty()).show(ui).clicked() { out.push(Msg::Pool(vec![])) },
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 16.0;
                kit::column(ui, 0.0, |ui| {
                    if kit::item(ui, None, t("All learned cases"), Some(qbix_core::i18n::plural(learned.len(), "{0} case", "{0} cases"))) && !learned.is_empty() { out.push(Msg::Pool(learned.clone())) }
                    if kit::item(ui, None, t("Recommended"), Some(if recommended.is_empty() { t("No recommendation yet") } else { t("Your slowest learned cases") })) && !recommended.is_empty() { out.push(Msg::Pool(recommended.clone())) }
                });
                kit::scroll(ui, "choose", |ui| {
                    egui::Frame::new().inner_margin(Margin { right: 10, ..Margin::ZERO }).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for stage in catalog().stages(&puzzle) {
                            ui.add_space(18.0);
                            kit::label(ui, t(&stage));
                            ui.add_space(6.0);
                            kit::rule(ui);
                            for s in catalog().sets_of(&puzzle).filter(|s| s.stage == stage) {
                                let ids: Vec<&Case> = catalog().cases_of_set(&s.id).collect();
                                let chosen = ids.iter().filter(|c| pool.contains(&c.id)).count();
                                let on = chosen == ids.len() && chosen > 0;
                                let sub = if chosen > 0 && !on { tf("{0} of {1}", &[&chosen, &ids.len()]) } else { qbix_core::i18n::plural(ids.len(), "{0} case", "{0} cases") };
                                let mut flip = false;
                                kit::line(t(&s.label)).sub(sub).right(|ui| flip = crate::press::switch(ui, on).clicked()).show(ui);
                                if flip { out.push(Msg::ToggleSet(s.id.clone())) }
                            }
                        }
                    });
                });
            },
        );
    }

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

    /// The daily training: each module, chosen or not, with what it asks for; beside them, today and the streak.
    fn daily_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let store = &ctx.store;
        let chosen = routine::chosen(store);
        let set_name = |id: &str| catalog().set(id).map_or_else(|| t("The app chooses"), |s| t(&s.label));
        let pills = |ui: &mut Ui, key: &'static str, now: String, items: Vec<(String, String)>, out: &mut Vec<Msg>| {
            let names: Vec<(String, bool)> = items.iter().map(|(label, v)| (label.clone(), *v == now)).collect();
            if let Some(i) = kit::pills(ui, &names) { out.push(Msg::Set(key, items[i].1.clone())) }
        };
        let module = |ui: &mut Ui, m: &'static str, name: &str, about: String, out: &mut Vec<Msg>, options: &mut dyn FnMut(&mut Ui, &mut Vec<Msg>)| {
            let (n, of) = routine::progress(store, m);
            let done = n >= of;
            let mut flip = false;
            let mut toggle = |ui: &mut Ui| flip = crate::press::switch(ui, chosen.contains(&m)).clicked();
            let mut go = false;
            kit::sec(ui, t(name), Some(&mut toggle), |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let label = if done { t("Done") } else if n > 0 { t("Continue") } else { t("Start") };
                    let b = kit::button(if done { Look::Ghost } else { Look::Soft }, done.then_some(icon::CHECK), label.clone(), true).enabled(!done);
                    let bw = crate::press::galley(ui, label, 13.0, 600, ink(), f32::INFINITY).size().x + 24.0 + if done { 22.0 } else { 0.0 };
                    let w = ui.available_width() - bw - 12.0;
                    ui.allocate_ui(vec2(w, 32.0), |ui| { ui.set_min_width(w); kit::small(ui, about) });
                    go = b.show(ui).clicked();
                });
                options(ui, out);
            });
            if flip { out.push(Msg::Module(m)) }
            if go { out.push(Msg::Start(Some(m))) }
        };
        let d = routine::today(store);
        let learning = d.learn_cases.iter().filter_map(|c| catalog().case(c)).map(|c| c.title().to_string()).collect::<Vec<_>>().join(", ");
        let modules = |ui: &mut Ui, out: &mut Vec<Msg>| {
            ui.spacing_mut().item_spacing.y = 32.0;
            module(ui, "learn", "Learn new cases", if learning.is_empty() { t("Two cases you do not know, alone at first, then among those you know.") } else { tf("Today: {0}", &[&learning]) }, out, &mut |ui, out| {
                kit::rows(ui, |ui| if kit::line(t("Set")).value(set_name(store.settings.pref("daily.learn.set").unwrap_or(""))).on(true).show(ui) { out.push(Msg::Drawer(Some(Pane::Sets("learn")))) });
            });
            let (minutes, amount) = routine::recog_goal(store);
            let sets = routine::recog_sets(store);
            module(ui, "recog", "Recognition", t("Flash cards: name the case before the time runs out."), out, &mut |ui, out| {
                pills(ui, "daily.recog.goal", format!("{}{amount}", if minutes { 'm' } else { 'c' }), [10, 20, 50].iter().map(|n| (qbix_core::i18n::plural(*n, "{0} case", "{0} cases"), format!("c{n}"))).chain([2, 5, 10].iter().map(|n| (format!("{n} min"), format!("m{n}")))).collect(), out);
                kit::rows(ui, |ui| if kit::line(t("Cases")).value(if sets.is_empty() { t("The app chooses") } else { sets.iter().map(|s| set_name(s)).collect::<Vec<_>>().join(", ") }).on(true).show(ui) { out.push(Msg::Drawer(Some(Pane::Sets("recog")))) });
            });
            module(ui, "avg", "Average", tf("Full solves of {0}, kept apart from the timer's.", &[&store.settings.context.label()]), out, &mut |ui, out| pills(ui, "daily.avg.n", routine::avg_n(store).to_string(), [5, 12, 25, 50].iter().map(|n| (format!("Ao{n}"), n.to_string())).collect(), out));
            module(ui, "cross", "Cross + 1", tf("Plan the cross and a first pair. {0} perfect days in a row add a move.", &[&routine::CROSS_DAYS]), out, &mut |ui, out| {
                pills(ui, "daily.cross.count", routine::cross_count(store).to_string(), [5, 10, 20].iter().map(|n| (qbix_core::i18n::plural(*n, "{0} state", "{0} states"), n.to_string())).collect(), out);
                pills(ui, "daily.cross.moves", routine::cross_moves(store).to_string(), routine::CROSS_MOVES.iter().map(|n| (tf("{0} moves", &[n]), n.to_string())).collect(), out);
            });
        };
        // On a phone, today and its button come first.
        if ctx.phone {
            kit::cols(ui, true, "daily", out, |ui, out| self.today_box(ui, ctx, out), |ui, out| {
                modules(ui, out);
                self.figures(ui, ctx);
            });
        } else {
            kit::cols(ui, false, "daily", out, |ui, out| modules(ui, out), |ui, out| {
                ui.spacing_mut().item_spacing.y = 32.0;
                self.today_box(ui, ctx, out);
                self.figures(ui, ctx);
            });
        }
    }

    /// The training ended: what today's modules gave, the streak, the average beside the days before.
    fn recap_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let d = routine::today(&ctx.store);
        let title = if routine::next(&ctx.store).is_none() && !routine::chosen(&ctx.store).is_empty() { t("Done for today") } else { t("Training") };
        kit::scroll(ui, "recap", |ui| {
            let w = ui.available_width().min(560.0);
            ui.vertical_centered(|ui| {
                ui.add_space(24.0);
                ui.allocate_ui(vec2(w, 0.0), |ui| {
                    ui.set_width(w);
                    ui.with_layout(egui::Layout::top_down(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 32.0;
                        kit::h2(ui, title);
                        if d.learn > 0 || d.recog > 0 || d.tried > 0 {
                            kit::rows(ui, |ui| {
                                if d.learn > 0 {
                                    let cases = d.learn_cases.iter().filter_map(|c| catalog().case(c)).map(|c| c.title().to_string()).collect::<Vec<_>>().join(", ");
                                    kit::line(t("Learn new cases")).sub(cases).value(if d.learn >= routine::LEARN_TRIES { t("Learned") } else { format!("{} / {}", d.learn, routine::LEARN_TRIES) }).show(ui);
                                }
                                if d.recog > 0 { kit::line(t("Recognition")).sub(qbix_core::i18n::plural(d.recog as usize, "{0} case", "{0} cases")).value(tf("{0} found of {1}", &[&d.recog_known, &d.recog])).show(ui); }
                                if d.tried > 0 { kit::line(t("Cross + 1")).sub(tf("{0} moves", &[&d.cross_moves])).value(tf("{0} found of {1}", &[&d.found, &d.tried])).show(ui); }
                            });
                        }
                        self.figures(ui, ctx);
                        if kit::button(Look::Primary, None, t("Done"), false).width(W::Fill).height(50.0).show(ui).clicked() { out.push(Msg::Stop) }
                    });
                });
            });
        });
    }

    /// Today's modules, how far each is, and what starts them.
    fn today_box(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let store = &ctx.store;
        let chosen = routine::chosen(store);
        let next = routine::next(store);
        kit::sec(ui, t("Today"), None, |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;
            if self.module.is_none() {
                let label = if chosen.is_empty() { t("Choose your modules") } else if next.is_none() { t("Done for today") } else { t("Start the training") };
                if kit::button(Look::Primary, None, label, false).width(W::Fill).enabled(next.is_some()).show(ui).clicked() { out.push(Msg::Start(None)) }
            }
            let lines: Vec<(&str, f32, bool)> = chosen.iter().filter_map(|m| routine::MODULES.iter().find(|x| x.0 == *m)).map(|&(m, name)| {
                let (n, of) = routine::progress(store, m);
                (name, n as f32 / of.max(1) as f32, n >= of)
            }).collect();
            if !lines.is_empty() {
                kit::rows(ui, |ui| for (name, ratio, done) in lines { kit::line(t(name)).right(move |ui| kit::short_bar(ui, 90.0, ratio, if done { ok() } else { acc() })).show(ui); });
            }
        });
    }

    /// The training's streak, and the day's average beside the days before.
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
            if !chosen.contains(&"avg") && d.avg.is_empty() { return }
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
    fn stage(&self, ui: &mut Ui, ctx: &Ctx, last: Option<String>, out: &mut Vec<Msg>, under: impl FnOnce(&mut Ui), foot: impl FnOnce(&mut Ui, &mut Vec<Msg>)) {
        let a = self.chrome();
        let running = matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready);
        let digits = if running { fmt_time(Some(self.timer.elapsed(self.now) as f64)) } else { last.unwrap_or_else(|| "0.00".into()) };
        let size = if ctx.phone { 112.0 } else { 200.0 } * if digits.len() > 5 { 0.8 } else { 1.0 };
        ui.add_space(8.0);
        let text = if self.scramble.is_empty() { t("Generating a scramble") } else { self.scramble.replace(' ', "\u{2004}") };
        let scramble_size = if ctx.phone { 20.0 } else { 27.0 };
        let mut job = egui::text::LayoutJob::simple(text, egui::FontId::new(scramble_size, crate::theme::text(600)), fade(ink(), self.swap.value.clamp(0.0, 1.0) * a).into(), ui.available_width());
        job.halign = if ctx.phone { Align::Min } else { Align::Center };
        for section in &mut job.sections { section.format.line_height = Some(scramble_size * 1.5) }
        ui.with_layout(egui::Layout::top_down(if ctx.phone { Align::Min } else { Align::Center }), |ui| ui.add(egui::Label::new(job).selectable(false)));
        ui.add_space(16.0);
        let room = kit::rest(ui);
        let foot_h = 84.0;
        let middle = Rect::from_min_max(room.min, pos2(room.right(), room.bottom() - foot_h - 10.0));
        let (began, ended) = kit::hold(ui, middle, "module-pad");
        if began { out.push(Msg::Press) }
        if ended { out.push(Msg::Release) }
        kit::place(ui, middle, Align::Center, |ui| {
            kit::middle(ui, "module-time", |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                let g = ui.fonts_mut(|f| f.layout_no_wrap(digits, egui::FontId::new(size, display(600)), mix(mix(ink(), bad(), self.hold.value), ok(), self.ready.value).into()));
                let (r, _) = ui.allocate_exact_size(vec2(g.size().x, size), egui::Sense::hover());
                ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, egui::Color32::WHITE);
                under(ui);
                tx(ui, self.pad_hint(ctx), 13.0, 400, ink3());
            })
        });
        if a > 0.5 { kit::place(ui, Rect::from_min_max(pos2(room.left(), room.bottom() - foot_h), room.max), Align::Center, |ui| foot(ui, out)); }
    }

    /// Learning: the case and its algorithm in view while it is learned alone, hidden until asked for afterwards.
    fn learn_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(c) = self.current.as_deref().and_then(|id| catalog().case(id)) else { return };
        let alone = routine::today(&ctx.store).learn < routine::LEARN_ALONE;
        let a = self.chrome();
        let last = self.last.and_then(|id| ctx.store.get(id)).map(|s| fmt_solve(s.time_ms, s.penalty));
        self.stage(
            ui,
            ctx,
            last,
            out,
            |ui| {
                if self.revealed || alone {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    diagram::case(ui, c, 110.0);
                    tx(ui, c.title().to_string(), 15.0, 600, fade(ink(), a));
                    Self::centred_text(ui, Self::alg_of(ctx, c), 16.0, 600, fade(ink(), a));
                } else {
                    kit::small(ui, t("The case stays hidden until you reveal it."));
                }
            },
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 8.0;
                kit::centre_row(ui, "learn-actions", 8.0, |ui| {
                    if !alone && kit::button(Look::Soft, Some(icon::EYE), if self.revealed { t("Hide case") } else { t("Reveal case") }, false).show(ui).clicked() { out.push(Msg::Reveal) }
                    if kit::button(Look::Soft, None, t("Next case"), false).show(ui).clicked() { out.push(Msg::Next) }
                });
                self.fixes(ui, ctx, out);
            },
        );
    }

    /// The daily average: full solves, their times under the last one.
    fn average_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let d = routine::today(&ctx.store);
        let last = d.avg.last().filter(|_| self.revealed).copied();
        self.stage(ui, ctx, last.map(|(ms, p)| fmt_solve(ms, p)), out, |_| {}, |ui, out| {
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

    /// What a module without a timer fills the window with: what to look at in the middle, the answers under the thumb.
    fn focus(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>, top: impl FnOnce(&mut Ui), middle: impl FnOnce(&mut Ui), foot: impl FnOnce(&mut Ui, &mut Vec<Msg>)) {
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
        }, |ui, _| kit::middle(ui, "focus-middle", middle));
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

    /// The daily recognition: the case large in the middle, its seconds running out, then its name and whether it was known.
    fn recog_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(c) = self.current.as_deref().and_then(|id| catalog().case(id)) else { return };
        let seconds = Self::seconds(ctx);
        let gone = ((self.now - self.shown_at).as_secs_f32() / seconds as f32).clamp(0.0, 1.0);
        self.focus(
            ui,
            ctx,
            out,
            |_| {},
            |ui| {
                ui.spacing_mut().item_spacing.y = 18.0;
                diagram::case(ui, c, if ctx.phone { 240.0 } else { 300.0 });
                if self.revealed {
                    tx(ui, format!("{}{}", c.title(), c.detail().map_or_else(String::new, |d| format!(" · {d}"))), 22.0, 600, ink());
                    Self::centred_text(ui, Self::alg_of(ctx, c), 17.0, 600, ink());
                } else {
                    kit::short_bar(ui, 240.0, 1.0 - gone, acc());
                    kit::small(ui, tf("{0} s left for this case", &[&format!("{:.1}", seconds as f32 * (1.0 - gone))]));
                }
            },
            |ui, out| {
                if self.revealed {
                    Self::answers(ui, Msg::Knew(false), Msg::Knew(true), t("Got it"), out);
                } else if kit::button(Look::Primary, Some(icon::EYE), t("Reveal"), false).width(W::Fill).height(56.0).show(ui).clicked() {
                    out.push(Msg::Reveal)
                }
            },
        );
    }

    /// The daily cross + 1: the scramble at the top, the state to plan in the middle, found or not under the thumb; its
    /// shortest solutions on demand.
    fn cross_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let n = routine::cross_moves(&ctx.store);
        let side = if ctx.phone { 230.0 } else { 280.0 };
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
            |ui| {
                ui.spacing_mut().item_spacing.y = 14.0;
                if self.scramble.is_empty() { ui.add_space(side) } else { diagram::moves(ui, &self.scramble, 3, crate::cube3d::Mask::Full, false, true, side); }
                tx(ui, tf("Cross + 1 in {0} moves", &[&n]), 17.0, 600, ink());
                if self.revealed {
                    match &self.solutions {
                        Some(list) => {
                            ui.allocate_ui(vec2(ui.available_width().min(420.0), 0.0), |ui| kit::rows(ui, |ui| for (m, slot) in list { kit::alg_line(steps::held(m)).value(slot.clone()).show(ui); }));
                        }
                        None => {
                            kit::small(ui, t("Searching the shortest solutions…"));
                        }
                    }
                }
            },
            |ui, out| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    if kit::button(Look::Ghost, Some(icon::EYE), if self.revealed { t("Hide") } else { t("Show the shortest solutions") }, true).show(ui).clicked() { out.push(Msg::Reveal) }
                    Self::answers(ui, Msg::Found(false), Msg::Found(true), t("Found"), out);
                });
            },
        );
    }

}
