//! The training: cases in a round (those picked, learned, whole sets or the recommended ones), the steps of a method
//! (the cross, an EOLine… at a set number of moves, with their optimal solutions), recognition as flash cards, and the
//! review of the cases due (spaced repetition). The cases' figures and the choice wait in the drawer.
use crate::ctx::Ctx;
use crate::diagram;
use crate::icon::{self, icon};
use crate::page::{Drawer, View};
use crate::press::{Look, press};
use crate::shell;
use crate::spring::Spring;
use crate::theme::*;
use crate::ui::{self, tx};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{Space, column, container, mouse_area, row, text};
use iced::{Alignment, Element, Length, Padding, Task};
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
                    match key.as_ref() {
                        Key::Named(Named::Space) => return self.update(Msg::Found(true), ctx),
                        Key::Named(Named::Backspace) | Key::Character("x") => return self.update(Msg::Found(false), ctx),
                        Key::Character("h") => return self.update(Msg::Reveal, ctx),
                        _ => {}
                    }
                } else if self.acts(ctx) == Kind::Daily {
                } else if self.acts(ctx) == Kind::Recognition {
                    match key.as_ref() {
                        Key::Named(Named::Space) => return self.update(if self.revealed { Msg::Knew(true) } else { Msg::Reveal }, ctx),
                        Key::Named(Named::Backspace) | Key::Character("x") => return self.update(Msg::Knew(false), ctx),
                        _ => {}
                    }
                } else if key == Key::Named(Named::Space) {
                    return self.update(Msg::Press, ctx);
                } else if key.as_ref() == Key::Character("n") || key == Key::Named(Named::Enter) {
                    return self.update(Msg::Next, ctx);
                } else if key.as_ref() == Key::Character("h") {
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
        let body: Element<'a, Msg> = match (acts, self.module) {
            (Kind::Daily, _) if self.recap => self.recap_view(ctx),
            (Kind::Daily, _) => self.daily_view(ctx),
            (Kind::Average, _) => self.average_view(ctx),
            (_, Some("cross")) => self.cross_view(ctx),
            (_, Some("learn")) => self.learn_view(ctx),
            (_, Some(_)) => self.recog_view(ctx),
            (Kind::Steps, _) => self.steps_view(ctx),
            (Kind::Blind, _) => self.blind_view(ctx),
            (Kind::Recognition, _) => self.recognition_view(ctx),
            _ => self.cases_view(ctx),
        };
        // A module running takes the whole window: what leaves it at the top left, then how far it is.
        let body: Element<'a, Msg> = match self.module.and_then(|m| routine::MODULES.iter().find(|x| x.0 == m)) {
            Some(&(m, name)) => {
                let (n, of) = routine::progress(&ctx.store, m);
                let count = if m == "recog" && routine::recog_goal(&ctx.store).0 { format!("{} / {} min", n / 60, of / 60) } else { format!("{n} / {of}") };
                let quit = press(Look::Soft, icon(icon::CLOSE, 20.0, fade(ink(), a))).width(44).height(44).radius(22.0).padding(0).opacity(a).on_press(Msg::Stop);
                let bar = row![quit, tx(t(name), 15.0, 600, fade(ink(), a)), container(ui::bar(n as f32 / of.max(1) as f32, fade(acc(), a), 4.0)).width(Length::Fill), tx(count, 13.0, 500, fade(ink3(), a))].spacing(12).align_y(Alignment::Center);
                column![bar, body].spacing(16).height(Length::Fill).into()
            }
            None => body,
        };
        let mut view = View::new(t("Training"), body);
        view.chrome = a;
        if self.module.is_some() || (self.recap && kind == Kind::Daily) {
            view.solo = true;
            return view;
        }
        view.tabs = vec![(t("Daily"), Msg::Kind(Kind::Daily), kind == Kind::Daily), (t("Cases"), Msg::Kind(Kind::Cases), kind == Kind::Cases), (t("Steps"), Msg::Kind(Kind::Steps), kind == Kind::Steps), (t("Recognition"), Msg::Kind(Kind::Recognition), kind == Kind::Recognition), (if due > 0 { format!("{} · {due}", t("Review")) } else { t("Review") }, Msg::Kind(Kind::Review), kind == Kind::Review), (t("Blind"), Msg::Kind(Kind::Blind), kind == Kind::Blind)];
        let puzzle = Self::puzzle(ctx);
        if !matches!(acts, Kind::Steps | Kind::Blind | Kind::Average) {
            view.tools.push(crate::picker::button(t(&qbix_core::puzzles::puzzle(&puzzle).label), self.menu_open, a, Msg::Menu(!self.menu_open)));
            view.tools.push(ui::hint(press(if self.open { Look::Tonal } else { ui::tool_look() }, icon(icon::CHART, 18.0, fade(if self.open { acc_ink() } else { ink3() }, a))).width(ui::tool_size()).height(ui::tool_size()).radius(10.0).padding(0).opacity(a).on_press(Msg::Drawer(Some(if self.open { self.pane } else { Pane::ByCase }))), t("By case"), iced::widget::tooltip::Position::Bottom));
            view.drawer = Some(self.drawer(ctx));
        }
        if self.menu.value > 0.002 {
            let right = if ctx.phone { 20.0 } else { 40.0 + 360.0 * ctx.drawer + 44.0 };
            let items = column(qbix_core::puzzles::puzzles().iter().filter(|p| p.relay.is_empty() && catalog().sets_of(&p.id).next().is_some()).map(|p| {
                let on = p.id == puzzle;
                press(Look::Tab { on }, tx(t(&p.label), 14.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() })).width(Length::Fill).height(36).radius(8.0).padding([0, 10]).on_press(Msg::Puzzle(p.id.clone())).into()
            }))
            .spacing(2)
            .width(200);
            view.overlay = Some(shell::popover(ctx.phone, column![ui::label(t("Puzzle")), items].spacing(10).padding(8), self.menu.value, Msg::Menu(false), 76.0, right));
        }
        view
    }

    /// The time of the try: running, or the last one's.
    fn stage_time<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let running = matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready);
        let digits = if running { fmt_time(Some(self.timer.elapsed(self.now) as f64)) } else { self.last.and_then(|id| ctx.store.get(id)).map_or("0.00".into(), |s| fmt_solve(s.time_ms, s.penalty)) };
        let colour = mix(mix(ink(), bad(), self.hold.value), ok(), self.ready.value);
        text(digits).size(if ctx.phone { 60.0 } else { 84.0 }).font(display(600)).color(colour).line_height(1.0).into()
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
    fn pad<'a>(&'a self, content: impl Into<Element<'a, Msg>>) -> Element<'a, Msg> {
        mouse_area(ui::card(content).width(Length::Fill).padding([24, 16]).center_x(Length::Fill)).on_press(Msg::Press).on_release(Msg::Release).into()
    }

    /// The last try's corrections: a penalty, or deleting it.
    fn fixes<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let Some(s) = self.last.and_then(|id| ctx.store.get(id)) else { return Space::new().height(32).into() };
        let fix = |label: &'static str, p: Penalty| {
            let on = s.penalty == p;
            press(if on { Look::Tonal } else { Look::Soft }, tx(label, 13.0, 600, if on { acc_ink() } else { ink() })).height(32).padding([0, 12]).on_press(Msg::Penalty(p))
        };
        row![fix("+2", Penalty::Plus2), fix("DNF", Penalty::Dnf), ui::button(Look::Soft, None, t("Delete last try"), true).on_press(Msg::Delete)].spacing(8).into()
    }

    fn scramble_line<'a>(&self, ctx: &Ctx) -> Element<'a, Msg> {
        tx(if self.scramble.is_empty() { t("Generating a scramble") } else { self.scramble.replace(' ', "\u{2004}") }, if ctx.phone { 16.0 } else { 17.0 }, 600, fade(ink(), self.swap.value.clamp(0.0, 1.0))).align_x(Alignment::Center).into()
    }

    /// Cases and Review: the try in its card and the last tries; beside it, what the round draws from.
    fn cases_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let review = self.acts(ctx) == Kind::Review;
        let recognition = self.acts(ctx) == Kind::Recognition;
        if ctx.phone && !review && !recognition && self.current.is_none() {
            return column![ui::scroll(container(self.round_side(ctx)).padding(Padding { right: 8.0, bottom: 8.0, ..Padding::ZERO })).height(Length::Fill), ui::button(Look::Primary, None, t("Choose cases"), false).width(Length::Fill).height(50).on_press(Msg::Drawer(Some(Pane::Choose)))].spacing(12).into();
        }
        let card: Element<'a, Msg> = match self.current.as_deref().and_then(|id| catalog().case(id)) {
            None => {
                let (title, sub) = if review { (t("Nothing to review today"), t("The cases you learned come back here when they are due, sooner when they go badly.")) } else { (t("Choose your cases"), t("Train the cases you learned, whole sets, or those you are slowest at.")) };
                let mut col = column![ui::empty(icon::TARGET, title, sub)].spacing(18).align_x(Alignment::Center);
                if !review { col = col.push(ui::button(Look::Primary, None, t("Choose cases"), false).on_press(Msg::Drawer(Some(Pane::Choose)))) }
                ui::card(col).width(Length::Fill).padding([40, 16]).center_x(Length::Fill).into()
            }
            Some(c) if recognition => self.flash_card(c, ctx),
            Some(c) => {
                let shown: Element<'a, Msg> = if self.revealed {
                    let alg = ctx.store.learned.get(&c.id).and_then(|v| v.first().cloned()).or_else(|| c.algorithms.first().map(|x| x.display())).unwrap_or_default();
                    let st = self.stats.get(&c.id);
                    column![
                        diagram::case(c, 120.0, diagram::cache_of(&format!("case:{}", c.id))),
                        tx(format!("{}{}", c.title(), c.detail().map_or_else(String::new, |d| format!(" · {d}"))), 15.0, 600, ink()),
                        tx(alg, 16.0, 600, ink()).align_x(Alignment::Center),
                        ui::small(st.map_or_else(|| t("First attempt"), |s| tf("{0} attempts · mean {1} · best {2}", &[&s.count, &fmt_time(s.mean), &fmt_time(s.best)]))),
                    ]
                    .spacing(6)
                    .align_x(Alignment::Center)
                    .into()
                } else {
                    tx(format!("{} {}", self.pad_hint(ctx), t("The case stays hidden until you reveal it.")), 13.0, 400, ink3()).align_x(Alignment::Center).into()
                };
                let actions = row![ui::button(Look::Soft, Some(icon::EYE), if self.revealed { t("Hide case") } else { t("Reveal case") }, false).on_press(Msg::Reveal), ui::button(Look::Primary, None, t("Next case"), false).on_press(Msg::Next)].spacing(8);
                self.pad(column![self.scramble_line(ctx), self.stage_time(ctx), shown, actions, self.fixes(ctx)].spacing(14).align_x(Alignment::Center))
            }
        };
        // The session's last tries, the latest first.
        let tries: Vec<Element<'a, Msg>> = self.session.map_or_else(Vec::new, |id| ctx.store.solves_of(id).rev().take(5).map(|s| ui::line(s.case_id.as_deref().and_then(|c| catalog().case(c)).map_or_else(|| t("Solve"), |c| c.title().to_string())).value(crate::timer::fmt_solve_of(s)).into()).collect());
        let mut main = column![card].spacing(32);
        if !tries.is_empty() { main = main.push(ui::sec(t("Last tries"), None, ui::rows(tries))) }
        ui::cols(ctx.phone, main, if recognition { self.deck_side(ctx) } else if review { self.review_side(ctx) } else { self.round_side(ctx) })
    }

    /// Beside the try: the cases the round draws from, their order, the options, what is worth training.
    fn round_side<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let puzzle = Self::puzzle(ctx);
        let pool = Self::pool(ctx);
        let learned: Vec<String> = catalog().cases.iter().filter(|c| c.puzzle() == puzzle && ctx.store.is_learned(&c.id)).map(|c| c.id.clone()).collect();
        let slow = training::recommend(&ctx.store, &self.stats, 8);
        let recommended: Vec<String> = slow.iter().map(|r| r.0.clone()).collect();
        let (is_learned, is_recommended) = (!pool.is_empty() && pool == learned, !pool.is_empty() && pool == recommended);
        let from = ui::pills(vec![
            (format!("{} · {}", t("Selected"), pool.len()), Msg::Drawer(Some(Pane::Choose)), !pool.is_empty() && !is_learned && !is_recommended),
            (format!("{} · {}", t("Learned"), learned.len()), Msg::Pool(learned), is_learned),
            (format!("{} · {}", t("Recommended"), recommended.len()), Msg::Pool(recommended), is_recommended),
        ]);
        let order = ctx.store.settings.training_order.as_str();
        let orders = ui::pills([("random", "Random"), ("least", "Least practised first"), ("slowest", "Slowest first"), ("due", "Due for review")].iter().map(|&(id, label)| (t(label), Msg::Order(id.into()), order == id || (id == "random" && !["least", "slowest", "due"].contains(&order)))).collect());
        let auf = ui::line(t("Random AUF")).sub(t("Adds a random U turn before the case")).right(crate::press::switch(ctx.store.settings.pref("training.auf") != Some("off"), Msg::RandomAuf));
        let mut col = column![
            ui::sec(t("Cases to draw from"), None, if ctx.phone && self.current.is_none() { column![from] } else { column![from, ui::button(Look::Soft, None, t("Choose cases"), true).on_press(Msg::Drawer(Some(Pane::Choose)))].spacing(12) }),
            ui::sec(t("Draw order"), None, orders),
            ui::sec(t("Options"), None, ui::rows(vec![auf.into()])),
        ]
        .spacing(32);
        if !slow.is_empty() {
            col = col.push(ui::sec(t("Recommended"), None, ui::rows(slow.iter().take(3).filter_map(|(id, mean, _)| catalog().case(id).map(|c| ui::line(c.title().to_string()).sub(t("One of your slowest learned cases")).value(fmt_time(Some(*mean))).on(Some(Msg::Pool(vec![id.clone()]))).into())).collect())));
        }
        col.into()
    }

    /// Beside a review: the cases due today.
    fn review_side<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let due = self.round(ctx);
        let lines: Vec<Element<'a, Msg>> = due.iter().take(12).filter_map(|id| catalog().case(id)).map(|c| ui::line(c.title().to_string()).lead(diagram::case(c, 36.0, diagram::cache_of(&format!("small:{}", c.id)))).sub(self.stats.get(&c.id).and_then(|s| s.mean).map_or_else(|| t("Not trained yet"), |m| tf("target {0}", &[&fmt_time(Some(m * 1.2))]))).into()).collect();
        column![
            ui::sec(t("Due today"), ui::aside(qbix_core::i18n::plural(due.len(), "{0} case", "{0} cases")), if lines.is_empty() { Element::from(ui::small(t("Nothing to review today"))) } else { ui::rows(lines) }),
            ui::small(t("A case solved within its target time moves up one box. A missed case goes back to box 1.")),
        ]
        .spacing(16)
        .into()
    }

    /// Steps: the step, its number of moves and its solutions; beside them the state to solve, in its card.
    fn steps_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let (spec, n) = self.target(ctx);
        let mut targets = column![].spacing(8);
        for method in ["CFOP", "ZZ", "Roux", "Petrus"] {
            let items: Vec<(String, Msg, bool)> = steps::specs().iter().filter(|s| s.method == method).map(|s| (t(s.label), Msg::Target(s.id.to_string()), s.id == spec.id)).collect();
            targets = targets.push(row![tx(method, 13.0, 500, ink3()).width(52), ui::pills(items)].spacing(10).align_y(Alignment::Center));
        }
        let moves: Element<'a, Msg> = if spec.moves.is_empty() { ui::small(t("A random state of the step's pieces.")).into() } else { ui::pills(spec.moves.iter().map(|m| (m.to_string(), Msg::Moves(*m), *m == n)).collect()) };
        let solutions: Element<'a, Msg> = match (&self.solutions, self.revealed) {
            (Some(list), true) => ui::rows(list.iter().map(|(m, slot)| ui::alg_line(steps::held(m)).value(slot.clone()).into()).collect()),
            (None, true) => ui::small(t("Searching the shortest solutions…")).into(),
            _ => ui::small(t("White on the bottom, green in front: the solutions are written as you hold the cube.")).into(),
        };
        let mut left = column![ui::sec(t("Step"), None, targets), ui::sec(t("Exact number of moves"), None, moves)].spacing(32);
        if steps::has_solutions(spec) {
            let toggle = press(Look::Ghost, tx(if self.revealed { t("Hide") } else { t("Show the shortest solutions") }, 13.0, 500, ink3())).height(24).padding([0, 6]).on_press(Msg::Reveal);
            left = left.push(ui::sec(t("Solutions"), Some(toggle.into()), solutions));
        }
        let cube: Element<'a, Msg> = if self.scramble.is_empty() { Space::new().height(170).into() } else { iced::widget::canvas(crate::diagram::Moves { setup: self.scramble.clone(), n: 3, mask: crate::cube3d::Mask::Full, top: false, wca: true, cache: crate::diagram::cache_of(&format!("steps:{}", self.asked)) }).width(170).height(170).into() };
        let card = self.pad(column![self.scramble_line(ctx), cube, self.stage_time(ctx), tx(self.pad_hint(ctx), 13.0, 400, ink3()), row![ui::button(Look::Primary, None, t("New state"), false).on_press(Msg::Next)], self.fixes(ctx)].spacing(14).align_x(Alignment::Center));
        ui::cols(ctx.phone, left, card)
    }

    /// Blindfolded memo: a scramble, its memo in Speffz letter pairs once asked, edges from UF then corners from UFR.
    fn blind_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let cube: Element<'a, Msg> = if self.scramble.is_empty() { Space::new().height(150).into() } else {
            let mut cube = qbix_core::cube::Cube::solved(3);
            cube.apply(&self.scramble);
            let setup = format!("{} {}", self.scramble, qbix_core::alg::upright(&cube).unwrap_or_default());
            iced::widget::canvas(crate::diagram::Moves { setup, n: 3, mask: crate::cube3d::Mask::Full, top: false, wca: true, cache: crate::diagram::cache_of(&format!("bld:{}", self.asked)) }).width(150).height(150).into()
        };
        let actions = row![ui::button(Look::Soft, Some(icon::EYE), if self.revealed { t("Hide memo") } else { t("Reveal memo") }, false).on_press(Msg::Reveal), ui::button(Look::Primary, None, t("Next scramble"), false).on_press(Msg::Next)].spacing(8);
        let card = ui::card(column![self.scramble_line(ctx), cube, actions].spacing(14).align_x(Alignment::Center)).width(Length::Fill).padding([24, 16]).center_x(Length::Fill);
        let mut side = column![].spacing(32);
        if self.revealed && !self.scramble.is_empty() {
            let m = qbix_core::bld::memo(&self.scramble);
            let letters = |p: &qbix_core::bld::Part| tx(qbix_core::bld::pairs(&p.targets).join(" · "), 17.0, 600, ink());
            let turned = |p: &qbix_core::bld::Part| if p.turned.is_empty() { t("None") } else { p.turned.iter().collect::<String>() };
            side = side.push(ui::sec(t("Edges"), None, letters(&m.edges))).push(ui::sec(t("Corners"), None, letters(&m.corners))).push(ui::sec(
                t("Notes"),
                None,
                ui::rows(vec![ui::line(t("Edges flipped in place")).value(turned(&m.edges)).into(), ui::line(t("Corners twisted in place")).value(turned(&m.corners)).into(), ui::line(t("Parity")).value(if m.edges.parity || m.corners.parity { t("Yes") } else { t("No") }).into()]),
            ));
        } else {
            side = side.push(ui::sec(t("Your memo"), None, ui::small(t("Memorise the cube, then reveal the memo to check yourself: letter pairs, pieces oriented in place and parity."))));
        }
        side = side.push(ui::sec(t("Scheme"), None, ui::rows(vec![ui::line(t("Lettering")).value("Speffz".into()).into(), ui::line(t("Edge buffer")).value("UF".into()).into(), ui::line(t("Corner buffer")).value("UFR".into()).into()])));
        ui::cols(ctx.phone, card, side)
    }

    /// Recognition: a flash card, the answer once asked, then whether it was known.
    fn flash_card<'a>(&'a self, c: &'a Case, ctx: &'a Ctx) -> Element<'a, Msg> {
        let seconds = Self::seconds(ctx);
        let gone = ((self.now - self.shown_at).as_secs_f32() / seconds as f32).clamp(0.0, 1.0);
        let picture = diagram::case(c, 170.0, diagram::cache_of(&format!("case:{}", c.id)));
        let mut col = column![picture].spacing(14).align_x(Alignment::Center);
        if self.revealed {
            let alg = ctx.store.learned.get(&c.id).and_then(|v| v.first().cloned()).or_else(|| c.algorithms.first().map(|x| x.display())).unwrap_or_default();
            col = col.push(tx(format!("{}{}", c.title(), c.detail().map_or_else(String::new, |d| format!(" · {d}"))), 20.0, 600, ink())).push(tx(alg, 16.0, 600, ink()).align_x(Alignment::Center));
            col = col.push(row![ui::button(Look::Danger, None, t("Missed"), false).on_press(Msg::Knew(false)), ui::button(Look::Primary, None, t("Got it"), false).on_press(Msg::Knew(true))].spacing(8));
        } else {
            col = col.push(container(ui::bar(1.0 - gone, acc(), 4.0)).width(200)).push(ui::small(tf("{0} s left for this case", &[&format!("{:.1}", seconds as f32 * (1.0 - gone))]))).push(ui::button(Look::Primary, Some(icon::EYE), t("Reveal"), false).on_press(Msg::Reveal));
        }
        col = col.push(ui::small(t("Space shows the answer, then counts it known; Backspace, missed.")));
        ui::card(col).width(Length::Fill).padding([24, 16]).center_x(Length::Fill).into()
    }

    /// Beside the flash cards: the time per case, the round's score, the deck.
    fn deck_side<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let seconds = Self::seconds(ctx);
        column![
            ui::sec(t("Time per case"), None, ui::pills([2u32, 4, 8].iter().map(|s| (format!("{s} s"), Msg::Seconds(*s), *s == seconds)).collect())),
            ui::sec(t("This round"), None, ui::stats(vec![(t("Got it"), self.known.to_string()), (t("Missed"), self.missed.to_string()), (t("Cases"), self.round(ctx).len().to_string())])),
            ui::sec(t("Deck"), None, row![ui::button(Look::Soft, None, t("Choose cases"), true).on_press(Msg::Drawer(Some(Pane::Choose)))]),
        ]
        .spacing(32)
        .into()
    }

    fn recognition_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> { self.cases_view(ctx) }

    fn drawer<'a>(&'a self, ctx: &'a Ctx) -> Drawer<'a, Msg> {
        let (title, body) = match self.pane {
            Pane::Choose => (t("Choose cases"), self.choose_view(ctx)),
            Pane::ByCase => (t("By case"), self.by_case_view(ctx)),
            Pane::Sets(module) => {
                let (learn, puzzle) = (module == "learn", Self::puzzle(ctx));
                let (one, many) = (ctx.store.settings.pref("daily.learn.set").unwrap_or(""), routine::recog_sets(&ctx.store));
                let auto = if learn { one.is_empty() } else { many.is_empty() };
                let mut list = column![ui::line(t("Let the app choose")).sub(if learn { t("The set you are in the middle of") } else { t("The cases you learned") }).right(crate::press::switch(auto, Msg::Set(if learn { "daily.learn.set" } else { "daily.recog.sets" }, String::new())))];
                for s in catalog().sets_of(&puzzle) {
                    let on = if learn { one == s.id } else { many.contains(&s.id) };
                    list = list.push(ui::line(t(&s.label)).sub(qbix_core::i18n::plural(s.count, "{0} case", "{0} cases")).right(crate::press::switch(on, if learn { Msg::Set("daily.learn.set", if on { String::new() } else { s.id.clone() }) } else { Msg::RecogSet(s.id.clone()) })));
                }
                return Drawer { open: self.open, key: format!("{:?}", self.pane), title: t(if learn { "Set to learn" } else { "Sets to recognise" }), sub: None, back: None, close: Msg::Drawer(None), body: ui::scroll(list.padding(Padding { right: 10.0, ..Padding::ZERO })).height(Length::Fill).into() };
            }
        };
        let sub = Some(qbix_core::i18n::plural(Self::pool(ctx).len(), "{0} case chosen", "{0} cases chosen"));
        Drawer { open: self.open, key: format!("{:?}", self.pane), title, sub, back: None, close: Msg::Drawer(None), body }
    }

    fn choose_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let puzzle = Self::puzzle(ctx);
        let pool = Self::pool(ctx);
        let learned: Vec<String> = catalog().cases.iter().filter(|c| c.puzzle() == puzzle && ctx.store.is_learned(&c.id)).map(|c| c.id.clone()).collect();
        let recommended: Vec<String> = training::recommend(&ctx.store, &self.stats, 8).into_iter().map(|r| r.0).collect();
        let quick = column![
            ui::item(None, t("All learned cases"), Some(qbix_core::i18n::plural(learned.len(), "{0} case", "{0} cases")), (!learned.is_empty()).then(|| Msg::Pool(learned.clone()))),
            ui::item(None, t("Recommended"), Some(if recommended.is_empty() { t("No recommendation yet") } else { t("Your slowest learned cases") }), (!recommended.is_empty()).then(|| Msg::Pool(recommended.clone()))),
        ];
        let mut sets = column![].spacing(0);
        for stage in catalog().stages(&puzzle) {
            let list: Vec<_> = catalog().sets_of(&puzzle).filter(|s| s.stage == stage).collect();
            sets = sets.push(container(ui::label(t(&stage))).padding(Padding { top: 18.0, bottom: 6.0, ..Padding::ZERO })).push(ui::rule());
            for s in list {
                let ids: Vec<&Case> = catalog().cases_of_set(&s.id).collect();
                let chosen = ids.iter().filter(|c| pool.contains(&c.id)).count();
                let on = chosen == ids.len() && chosen > 0;
                let sub = if chosen > 0 && !on { tf("{0} of {1}", &[&chosen, &ids.len()]) } else { qbix_core::i18n::plural(ids.len(), "{0} case", "{0} cases") };
                sets = sets.push(ui::line(t(&s.label)).sub(sub).right(crate::press::switch(on, Msg::ToggleSet(s.id.clone()))));
            }
        }
        column![quick, ui::scroll(sets.padding(Padding { right: 10.0, ..Padding::ZERO })).height(Length::Fill), ui::button(Look::Soft, None, t("Clear the choice"), false).width(Length::Fill).on_press_maybe((!pool.is_empty()).then(|| Msg::Pool(vec![])))].spacing(16).height(Length::Fill).into()
    }

    fn by_case_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let mut rows: Vec<(&Case, Option<&CaseStats>)> = self.round(ctx).iter().filter_map(|id| catalog().case(id)).map(|c| (c, self.stats.get(&c.id))).collect();
        if rows.is_empty() { return container(ui::empty(icon::CHART, t("No attempt yet"), t("Each case's figures show here once trained."))).center(Length::Fill).into() }
        rows.sort_by(|a, b| b.1.and_then(|s| s.mean).unwrap_or(f64::MAX).total_cmp(&a.1.and_then(|s| s.mean).unwrap_or(f64::MAX)));
        let list = column(rows.into_iter().map(|(c, s)| ui::line(c.title().to_string()).lead(diagram::case(c, 40.0, diagram::cache_of(&format!("small:{}", c.id)))).sub(s.map_or_else(|| t("Not trained yet"), |s| tf("{0} attempts · best {1}", &[&s.count, &fmt_time(s.best)]))).value(fmt_time(s.and_then(|s| s.mean))).into()));
        ui::scroll(list.padding(Padding { right: 10.0, ..Padding::ZERO })).height(Length::Fill).into()
    }

    /// The daily training: each module, chosen or not, with what it asks for; beside them, today and the streak.
    fn daily_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let store = &ctx.store;
        let chosen = routine::chosen(store);
        let set_name = |id: &str| catalog().set(id).map_or_else(|| t("The app chooses"), |s| t(&s.label));
        let pills = |key: &'static str, now: String, items: Vec<(String, String)>| ui::pills(items.into_iter().map(|(label, v)| { let on = v == now; (label, Msg::Set(key, v), on) }).collect());
        let module = |m: &'static str, name: &str, about: String, options: Element<'a, Msg>| {
            let (n, of) = routine::progress(store, m);
            let done = n >= of;
            let go = ui::button(if done { Look::Ghost } else { Look::Soft }, done.then_some(icon::CHECK), if done { t("Done") } else if n > 0 { t("Continue") } else { t("Start") }, true).on_press_maybe((!done).then_some(Msg::Start(Some(m))));
            ui::sec(t(name), Some(crate::press::switch(chosen.contains(&m), Msg::Module(m)).into()), column![row![container(ui::small(about)).width(Length::Fill), go].spacing(12).align_y(Alignment::Center), options].spacing(10))
        };
        let d = routine::today(store);
        let learning = d.learn_cases.iter().filter_map(|c| catalog().case(c)).map(|c| c.title().to_string()).collect::<Vec<_>>().join(", ");
        let learn = module("learn", "Learn new cases", if learning.is_empty() { t("Two cases you do not know, alone at first, then among those you know.") } else { tf("Today: {0}", &[&learning]) },
            ui::rows(vec![ui::line(t("Set")).value(set_name(store.settings.pref("daily.learn.set").unwrap_or(""))).on(Some(Msg::Drawer(Some(Pane::Sets("learn"))))).into()]));
        let (minutes, amount) = routine::recog_goal(store);
        let sets = routine::recog_sets(store);
        let recog = module("recog", "Recognition", t("Flash cards: name the case before the time runs out."), column![
            pills("daily.recog.goal", format!("{}{amount}", if minutes { 'm' } else { 'c' }), [10, 20, 50].iter().map(|n| (qbix_core::i18n::plural(*n, "{0} case", "{0} cases"), format!("c{n}"))).chain([2, 5, 10].iter().map(|n| (format!("{n} min"), format!("m{n}")))).collect()),
            ui::rows(vec![ui::line(t("Cases")).value(if sets.is_empty() { t("The app chooses") } else { sets.iter().map(|s| set_name(s)).collect::<Vec<_>>().join(", ") }).on(Some(Msg::Drawer(Some(Pane::Sets("recog"))))).into()]),
        ].spacing(10).into());
        let avg = module("avg", "Average", tf("Full solves of {0}, kept apart from the timer's.", &[&store.settings.context.label()]), pills("daily.avg.n", routine::avg_n(store).to_string(), [5, 12, 25, 50].iter().map(|n| (format!("Ao{n}"), n.to_string())).collect()));
        let cross = module("cross", "Cross + 1", tf("Plan the cross and a first pair. {0} perfect days in a row add a move.", &[&routine::CROSS_DAYS]), column![
            pills("daily.cross.count", routine::cross_count(store).to_string(), [5, 10, 20].iter().map(|n| (qbix_core::i18n::plural(*n, "{0} state", "{0} states"), n.to_string())).collect()),
            pills("daily.cross.moves", routine::cross_moves(store).to_string(), routine::CROSS_MOVES.iter().map(|n| (tf("{0} moves", &[n]), n.to_string())).collect()),
        ].spacing(10).into());
        // On a phone, today and its button come first.
        if ctx.phone { return ui::cols(true, self.today_box(ctx), column![learn, recog, avg, cross, self.figures(ctx)].spacing(32)) }
        ui::cols(false, column![learn, recog, avg, cross].spacing(32), self.today_side(ctx))
    }

    /// The training ended: what today's modules gave, the streak, the average beside the days before.
    fn recap_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let d = routine::today(&ctx.store);
        let mut lines: Vec<Element<'a, Msg>> = vec![];
        if d.learn > 0 {
            let cases = d.learn_cases.iter().filter_map(|c| catalog().case(c)).map(|c| c.title().to_string()).collect::<Vec<_>>().join(", ");
            lines.push(ui::line(t("Learn new cases")).sub(cases).value(if d.learn >= routine::LEARN_TRIES { t("Learned") } else { format!("{} / {}", d.learn, routine::LEARN_TRIES) }).into());
        }
        if d.recog > 0 { lines.push(ui::line(t("Recognition")).sub(qbix_core::i18n::plural(d.recog as usize, "{0} case", "{0} cases")).value(tf("{0} found of {1}", &[&d.recog_known, &d.recog])).into()) }
        if d.tried > 0 { lines.push(ui::line(t("Cross + 1")).sub(tf("{0} moves", &[&d.cross_moves])).value(tf("{0} found of {1}", &[&d.found, &d.tried])).into()) }
        let title = if routine::next(&ctx.store).is_none() && !routine::chosen(&ctx.store).is_empty() { t("Done for today") } else { t("Training") };
        let mut col = column![ui::h2(title)].spacing(32).max_width(560);
        if !lines.is_empty() { col = col.push(ui::rows(lines)) }
        col = col.push(self.figures(ctx)).push(ui::button(Look::Primary, None, t("Done"), false).width(Length::Fill).height(50).on_press(Msg::Stop));
        ui::scroll(container(col).center_x(Length::Fill).padding(Padding { top: 24.0, right: 10.0, ..Padding::ZERO })).height(Length::Fill).into()
    }

    /// Beside the daily training: today's modules, the streak, the average beside the days before.
    fn today_side<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> { column![self.today_box(ctx), self.figures(ctx)].spacing(32).into() }

    /// Today's modules, how far each is, and what starts them.
    fn today_box<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let store = &ctx.store;
        let chosen = routine::chosen(store);
        let lines: Vec<Element<'a, Msg>> = chosen.iter().filter_map(|m| routine::MODULES.iter().find(|x| x.0 == *m)).map(|&(m, name)| {
            let (n, of) = routine::progress(store, m);
            ui::line(t(name)).right(container(ui::bar(n as f32 / of.max(1) as f32, if n >= of { ok() } else { acc() }, 4.0)).width(90)).into()
        }).collect();
        let next = routine::next(store);
        let mut today = column![].spacing(14);
        if self.module.is_none() {
            let label = if chosen.is_empty() { t("Choose your modules") } else if next.is_none() { t("Done for today") } else { t("Start the training") };
            today = today.push(ui::button(Look::Primary, None, label, false).width(Length::Fill).on_press_maybe(next.map(|_| Msg::Start(None))));
        }
        if !lines.is_empty() { today = today.push(ui::rows(lines)) }
        ui::sec(t("Today"), None, today)
    }

    /// The training's streak, and the day's average beside the days before.
    fn figures<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let store = &ctx.store;
        let chosen = routine::chosen(store);
        let (current, longest) = routine::streak(store);
        let days_of = |n: u32| qbix_core::i18n::plural(n as usize, "{0} day", "{0} days");
        let d = routine::today(store);
        let [yesterday, week, month] = routine::evolution(store);
        // Today's counts once it has all its times.
        let now = d.average().filter(|_| routine::done(store, "avg"));
        // Against the day before: faster in green, slower in red.
        let change = match (now, yesterday) { (Some(a), Some(b)) => format!(" ({}{:.2})", if a <= b { "−" } else { "+" }, (a - b).abs() / 1000.0), _ => String::new() };
        let mut col = column![ui::sec(t("Streak"), None, ui::stats(vec![(t("Current"), days_of(current)), (t("Longest"), days_of(longest)), (t("Today"), format!("{} / {}", chosen.iter().filter(|m| routine::done(store, m)).count(), chosen.len()))]))].spacing(32);
        if !chosen.contains(&"avg") && d.avg.is_empty() { return col.into() }
        col = col.push(
            ui::sec(t("Average"), ui::aside(format!("{} / {}", d.avg.len(), routine::avg_n(store))), ui::rows(vec![
                ui::line(t("Today")).value(format!("{}{change}", fmt_time(now))).into(),
                ui::line(t("Yesterday")).value(fmt_time(yesterday)).into(),
                ui::line(t("Last 7 days")).value(fmt_time(week)).into(),
                ui::line(t("Last 30 days")).value(fmt_time(month)).into(),
            ])),
        );
        col.into()
    }

    /// A module's try laid out as on the timer: the scramble at the top, the rest of the window the pad with the time
    /// in its middle, what there is to press at its foot (gone while a solve runs).
    fn stage<'a>(&'a self, ctx: &'a Ctx, last: Option<String>, under: Element<'a, Msg>, foot: Element<'a, Msg>) -> Element<'a, Msg> {
        let a = self.chrome();
        let running = matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready);
        let digits = if running { fmt_time(Some(self.timer.elapsed(self.now) as f64)) } else { last.unwrap_or_else(|| "0.00".into()) };
        let size = if ctx.phone { 112.0 } else { 200.0 } * if digits.len() > 5 { 0.8 } else { 1.0 };
        let time = text(digits).size(size).font(display(600)).color(mix(mix(ink(), bad(), self.hold.value), ok(), self.ready.value)).line_height(1.0);
        let scramble = text(if self.scramble.is_empty() { t("Generating a scramble") } else { self.scramble.replace(' ', "\u{2004}") }).size(if ctx.phone { 20.0 } else { 27.0 }).line_height(1.5).font(crate::theme::text(600)).color(fade(ink(), self.swap.value.clamp(0.0, 1.0) * a)).align_x(if ctx.phone { Alignment::Start } else { Alignment::Center }).width(Length::Fill);
        let middle = container(column![time, under, tx(self.pad_hint(ctx), 13.0, 400, ink3())].spacing(10).align_x(Alignment::Center)).center(Length::Fill);
        let foot: Element<'a, Msg> = if a > 0.5 { container(foot).center_x(Length::Fill).into() } else { Space::new().height(84).into() };
        column![container(scramble).padding(Padding { top: 8.0, bottom: 16.0, ..Padding::ZERO }), mouse_area(column![middle, foot].spacing(10)).on_press(Msg::Press).on_release(Msg::Release)].height(Length::Fill).into()
    }

    /// Learning: the case and its algorithm in view while it is learned alone, hidden until asked for afterwards.
    fn learn_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let Some(c) = self.current.as_deref().and_then(|id| catalog().case(id)) else { return Space::new().into() };
        let alone = routine::today(&ctx.store).learn < routine::LEARN_ALONE;
        let a = self.chrome();
        let under: Element<'a, Msg> = if self.revealed || alone {
            let alg = ctx.store.learned.get(&c.id).and_then(|v| v.first().cloned()).or_else(|| c.algorithms.first().map(|x| x.display())).unwrap_or_default();
            column![diagram::case(c, 110.0, diagram::cache_of(&format!("case:{}", c.id))), tx(c.title().to_string(), 15.0, 600, fade(ink(), a)), tx(alg, 16.0, 600, fade(ink(), a)).align_x(Alignment::Center)].spacing(6).align_x(Alignment::Center).into()
        } else {
            ui::small(t("The case stays hidden until you reveal it.")).into()
        };
        let mut actions = row![].spacing(8);
        if !alone { actions = actions.push(ui::button(Look::Soft, Some(icon::EYE), if self.revealed { t("Hide case") } else { t("Reveal case") }, false).on_press(Msg::Reveal)) }
        let foot = column![actions.push(ui::button(Look::Soft, None, t("Next case"), false).on_press(Msg::Next)), self.fixes(ctx)].spacing(8).align_x(Alignment::Center);
        self.stage(ctx, self.last.and_then(|id| ctx.store.get(id)).map(|s| fmt_solve(s.time_ms, s.penalty)), under, foot.into())
    }

    /// The daily average: full solves, their times under the last one.
    fn average_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let d = routine::today(&ctx.store);
        let last = d.avg.last().filter(|_| self.revealed);
        let foot: Element<'a, Msg> = match last {
            Some(&(_, penalty)) => {
                let fix = |label: &'static str, p: Penalty| press(if penalty == p { Look::Tonal } else { Look::Soft }, tx(label, 13.0, 600, if penalty == p { acc_ink() } else { ink() })).height(40).padding([0, 16]).on_press(Msg::AvgPenalty(p));
                row![fix("+2", Penalty::Plus2), fix("DNF", Penalty::Dnf), ui::button(Look::Soft, None, t("Delete last try"), false).on_press(Msg::AvgDelete)].spacing(8).into()
            }
            None => Space::new().height(40).into(),
        };
        self.stage(ctx, last.map(|&(ms, p)| fmt_solve(ms, p)), Space::new().into(), foot)
    }

    /// What a module without a timer fills the window with: what to look at in the middle, the answers under the thumb.
    fn focus<'a>(&'a self, ctx: &'a Ctx, top: Element<'a, Msg>, middle: Element<'a, Msg>, foot: Element<'a, Msg>) -> Element<'a, Msg> {
        column![top, container(middle).center(Length::Fill), container(foot).max_width(if ctx.phone { f32::INFINITY } else { 420.0 })].align_x(Alignment::Center).height(Length::Fill).into()
    }

    /// Two answers side by side, each as wide as the other.
    fn answers<'a>(&'a self, no: Msg, yes: Msg, yes_name: String) -> Element<'a, Msg> {
        row![ui::button(Look::Danger, None, t("Missed"), false).width(Length::Fill).height(56).on_press(no), ui::button(Look::Primary, None, yes_name, false).width(Length::Fill).height(56).on_press(yes)].spacing(10).into()
    }

    /// The daily recognition: the case large in the middle, its seconds running out, then its name and whether it was known.
    fn recog_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let Some(c) = self.current.as_deref().and_then(|id| catalog().case(id)) else { return Space::new().into() };
        let seconds = Self::seconds(ctx);
        let gone = ((self.now - self.shown_at).as_secs_f32() / seconds as f32).clamp(0.0, 1.0);
        let mut middle = column![diagram::case(c, if ctx.phone { 240.0 } else { 300.0 }, diagram::cache_of(&format!("case:{}", c.id)))].spacing(18).align_x(Alignment::Center);
        let foot: Element<'a, Msg> = if self.revealed {
            let alg = ctx.store.learned.get(&c.id).and_then(|v| v.first().cloned()).or_else(|| c.algorithms.first().map(|x| x.display())).unwrap_or_default();
            middle = middle.push(tx(format!("{}{}", c.title(), c.detail().map_or_else(String::new, |d| format!(" · {d}"))), 22.0, 600, ink())).push(tx(alg, 17.0, 600, ink()).align_x(Alignment::Center));
            self.answers(Msg::Knew(false), Msg::Knew(true), t("Got it"))
        } else {
            middle = middle.push(container(ui::bar(1.0 - gone, acc(), 4.0)).width(240)).push(ui::small(tf("{0} s left for this case", &[&format!("{:.1}", seconds as f32 * (1.0 - gone))])));
            ui::button(Look::Primary, Some(icon::EYE), t("Reveal"), false).width(Length::Fill).height(56).on_press(Msg::Reveal).into()
        };
        self.focus(ctx, Space::new().into(), middle.into(), foot)
    }

    /// The daily cross + 1: the scramble at the top, the state to plan in the middle, found or not under the thumb; its
    /// shortest solutions on demand.
    fn cross_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let n = routine::cross_moves(&ctx.store);
        let side = if ctx.phone { 230.0 } else { 280.0 };
        let cube: Element<'a, Msg> = if self.scramble.is_empty() { Space::new().height(side).into() } else { iced::widget::canvas(crate::diagram::Moves { setup: self.scramble.clone(), n: 3, mask: crate::cube3d::Mask::Full, top: false, wca: true, cache: crate::diagram::cache_of(&format!("steps:{}", self.asked)) }).width(side).height(side).into() };
        let mut middle = column![cube, tx(tf("Cross + 1 in {0} moves", &[&n]), 17.0, 600, ink())].spacing(14).align_x(Alignment::Center);
        if self.revealed {
            middle = middle.push(match &self.solutions {
                Some(list) => container(ui::rows(list.iter().map(|(m, slot)| ui::alg_line(steps::held(m)).value(slot.clone()).into()).collect())).max_width(420).into(),
                None => Element::from(ui::small(t("Searching the shortest solutions…"))),
            });
        }
        let scramble = text(if self.scramble.is_empty() { t("Generating a scramble") } else { self.scramble.replace(' ', "\u{2004}") }).size(if ctx.phone { 20.0 } else { 27.0 }).line_height(1.5).font(crate::theme::text(600)).color(fade(ink(), self.swap.value.clamp(0.0, 1.0))).align_x(if ctx.phone { Alignment::Start } else { Alignment::Center }).width(Length::Fill);
        let foot = column![ui::button(Look::Ghost, Some(icon::EYE), if self.revealed { t("Hide") } else { t("Show the shortest solutions") }, true).on_press(Msg::Reveal), self.answers(Msg::Found(false), Msg::Found(true), t("Found"))].spacing(10).align_x(Alignment::Center);
        self.focus(ctx, container(scramble).padding(Padding { top: 8.0, ..Padding::ZERO }).into(), middle.into(), foot.into())
    }
}
