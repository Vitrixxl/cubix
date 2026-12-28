//! The training: cases in a round (those picked, learned, whole sets or the recommended ones), the steps of a method
//! (the cross, an EOLine… at a set number of moves, with their optimal solutions), recognition as flash cards, and the
//! review of the cases due (spaced repetition). The cases' figures and the choice wait in the drawer.
use crate::block::{self, Block};
use crate::board::Tabs;
use crate::ctx::Ctx;
use crate::diagram;
use crate::icon;
use crate::kit::{self, tx1};
use crate::page::{Drawer, View, piece};
use crate::press::{Bit, Look, W, press};
use crate::shell;
use crate::shelf::shelf;
use crate::spring::Spring;
use crate::swap::fold;
use crate::task::Task;
use crate::task::keyboard::{self, Key, key::Named};
use crate::theme::*;
use egui::{Align, Margin, Rect, Ui, pos2, vec2};
use qbix_core::catalog::{Case, catalog};
use qbix_core::modules::{self, Module, Training};
use qbix_core::puzzles::Context;
use qbix_core::store::NewSolve;
use qbix_core::time::{Penalty, fmt_solve, fmt_time};
use qbix_core::timer::{Phase, Stop, Timer};
use qbix_core::training::{self, CaseStats};
use qbix_core::{routine, steps, t, tf};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

mod ending;
mod stage;
mod swap;
mod tries;

use stage::Shows;
use swap::{lying, swap};
use tries::Try;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    /// The try the panel tells: another of the last ones, what it is worth, gone.
    Show(i64),
    Penalty(i64, Penalty),
    Delete(i64),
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
    /// A training of several modules started, or gone on with after one of them.
    Run(String),
    Onward,
    /// A training opened to be changed (None: a new one), its draft as it is now, kept, left as it was, deleted.
    TrainingEdit(Option<String>),
    TrainingDraft(Box<Training>),
    TrainingSave,
    TrainingCancel,
    TrainingDelete(String),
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
    judged: Option<bool>,
    took: Option<(u64, bool)>,
}

/// A training of several modules under way.
struct Course {
    training: Training,
    modules: Vec<Module>,
    /// The one it is at, when it began, and the time those before it took.
    at: usize,
    since: Instant,
    spent: Duration,
    /// What each module left came to, in a few words; none when nothing was done of it.
    told: Vec<Option<String>>,
}

impl Course {
    fn next(&self) -> Option<&Module> { self.modules.get(self.at + 1) }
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
    /// A state planned: whether it was said found (a memo: gone on from). Gone back to, it is not counted twice.
    judged: Option<bool>,
    /// The time the recognition case shown took (ms), and whether its seconds ran out before.
    took: Option<(u64, bool)>,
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
    /// The memos done and the states planned in this training: the time each took (ms), and whether it was missed.
    counts: Vec<(u64, bool)>,
    open: bool,
    pane: Pane,
    menu: Spring,
    menu_open: bool,
    focus: Spring,
    hold: Spring,
    ready: Spring,
    /// How much of the panel under a training that runs is left as a hold or a count empties it; the page and the window it was
    /// last set for; how much of it there is on the window, as drawn, and what the system's bars take of its height.
    fill: Spring,
    placed: Option<(i32, f32, f32)>,
    risen: Cell<f32>,
    lost: Cell<f32>,
    /// The last tries' tabs, and the try the panel tells when it is not the last one.
    tabs: Tabs,
    picked: Option<i64>,
    /// How far in the trainings under way it is: what follows comes in from the right, what is done again from the left.
    depth: i32,
    /// A state was asked for and is not there yet: the one before still shows.
    waiting: bool,
    /// The last try was made: its press goes on to the figures.
    ended: bool,
    now: Instant,
    stats: std::sync::Arc<training::Stats>,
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
    /// How many tries this training has had.
    made: usize,
    /// The training the module running is a part of, and the one being edited.
    course: Option<Course>,
    draft: Option<Training>,
    /// The puzzle's cases due for a review, by the second.
    due: crate::ctx::Memo<(i64, String), std::rc::Rc<Vec<String>>>,
    /// The cases of the module being edited, from each of where they can come: by its puzzle, whether only learned ones are
    /// chosen, and those chosen.
    pools: crate::ctx::Memo<(String, bool, u64), [Vec<String>; 4]>,
    /// The tries of what is trained now (a case, a step).
    tries_of: crate::ctx::Memo<(Kind, String, Option<Context>, usize), Vec<Try>>,
    /// How recognition goes over all its sessions, by puzzle; and beside them, the one just made, by its number of tries.
    progress: crate::ctx::Memo<String, Option<(training::Recognition, Compared)>>,
    compared: crate::ctx::Memo<usize, Compared>,
    given: crate::ctx::Memo<(String, Option<&'static str>, bool), Given>,
    choice: crate::ctx::Memo<(String, Option<&'static str>, bool, u64), Choice>,
    /// The setup open again, or begun (a puzzle without a plan shows it from its defaults until then).
    setup: Option<Setup>,
}

/// A recognition session beside those before it: how far each of its cases is from how it usually goes (ms), and the mean
/// of the last sessions over the sets it was on.
#[derive(Default)]
struct Compared {
    changes: Vec<(&'static str, f64)>,
    sessions: Vec<Option<f64>>,
}

/// A group seen in a recognition: its set, its name, its mean and its number of tries.
type Group = (&'static str, &'static str, f64, usize);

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

    /// What a module of the day asks for, and whether it can be chosen: new cases, only with sets to learn.
    fn about(&self, module: &str) -> (&'static str, bool) {
        match module {
            "learn" if self.sets.is_empty() => ("Nothing chosen to learn", false),
            _ => (Page::asks(module), true),
        }
    }

    /// Its questions, by their step. A method without sets of its own has nothing to learn: its question is passed.
    fn questions(&self, puzzle: &str) -> Vec<u8> {
        if qbix_core::methods::get(puzzle, &self.method).is_none_or(|m| qbix_core::methods::sets(m, puzzle).is_empty()) { vec![0, 2] } else { vec![0, 1, 2] }
    }

    /// The sets a method's steps name, but those beyond it, without those already learned.
    fn main_sets(ctx: &Ctx, method: &str) -> Vec<String> {
        let puzzle = Page::puzzle(ctx);
        let Some(m) = qbix_core::methods::get(&puzzle, method) else { return vec![] };
        m.steps.iter().filter(|s| s.title != "Going further").flat_map(|s| s.sets.iter()).filter(|id| catalog().cases_of_set(id).any(|c| !ctx.store.is_learned(&c.id))).cloned().collect()
    }
}

/// A question of the setup: its place among them, what goes back to the one before, what leaves them.
struct Ask {
    title: String,
    sub: String,
    step: String,
    back: Option<Msg>,
    leave: (String, Msg),
}

/// Where a module's cases can come from.
const FROM: [(&str, &str); 4] = [("learned", "Learned"), ("slowest", "Slowest"), ("due", "Due for review"), ("picked", "My choice")];

/// What there is to choose cases from, whatever is chosen. A case is told by its place in the catalogue: there are
/// thousands, and one more chosen must not make the screen wait for all of them to be looked for by name.
struct Given {
    is_learned: Vec<bool>,
    learned: Vec<String>,
    recommended: Vec<String>,
    /// The sets, under their headings, and the cases each gives.
    groups: Vec<(String, Vec<(&'static qbix_core::catalog::Set, Vec<usize>)>)>,
}

/// What the choice of the cases comes to, worked out once for all that shows it.
struct Choice {
    given: std::rc::Rc<Given>,
    pool: std::rc::Rc<Vec<String>>,
    /// Whether each case of the catalogue is chosen.
    chosen: Vec<bool>,
    /// The sets to choose from, under their headings: how many of each one's cases are chosen, out of how many it gives.
    groups: Vec<(String, Vec<(&'static qbix_core::catalog::Set, usize, usize)>)>,
}

impl Choice {
    fn has(&self, case: &str) -> bool { catalog().place(case).is_some_and(|i| self.chosen[i]) }
}

/// A case drawn over the time, as large as the room it is given.
type Picture<'a> = Box<dyn FnOnce(&mut Ui, egui::Vec2) + 'a>;

/// What a page of settings has in its second column, where there is room for one: what they come to, drawn in the middle of it,
/// or more of them, under the first ones where there is not.
enum Beside<'a> {
    Shown(Box<dyn FnOnce(&mut Ui, Rect) + 'a>),
    Listed(Box<dyn FnOnce(&mut Ui, &mut Vec<Msg>) + 'a>),
}

/// The most time a module by the minute counts between two tries: one may have walked away.
const WALKED_AWAY: Duration = Duration::from_secs(120);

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
            judged: None,
            took: None,
            session: None,
            asked: 0,
            solutions: None,
            shown_at: qbix_core::clock::now(),
            tries: Vec::new(),
            answered_at: qbix_core::clock::now(),
            armed: false,
            known: 0,
            missed: 0,
            counts: Vec::new(),
            open: false,
            pane: Pane::Choose,
            menu: Spring::dialog(0.0),
            menu_open: false,
            focus: Spring::smooth(0.0),
            hold: Spring::quick(0.0),
            ready: Spring::quick(0.0),
            fill: Spring::dialog(1.0),
            placed: None,
            risen: Cell::new(1.0),
            lost: Cell::new(0.0),
            tabs: Tabs::default(),
            picked: None,
            depth: 0,
            waiting: false,
            ended: false,
            now: qbix_core::clock::now(),
            stats: Default::default(),
            module: None,
            recap: false,
            zen: false,
            editing: false,
            done: 0,
            counted_at: qbix_core::clock::now(),
            solves: Vec::new(),
            made: 0,
            course: None,
            draft: None,
            pools: Default::default(),
            due: Default::default(),
            progress: Default::default(),
            compared: Default::default(),
            given: Default::default(),
            choice: Default::default(),
            tries_of: Default::default(),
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

    fn given(&self, ctx: &Ctx) -> std::rc::Rc<Given> {
        let (puzzle, only_learned) = (Self::puzzle(ctx), Self::only_learned(ctx));
        self.given.get(ctx, (puzzle.clone(), Self::method(ctx).map(|m| m.id.as_str()), only_learned), || {
            let cat = catalog();
            let mut learned: Vec<usize> = ctx.store.learned.keys().filter_map(|id| cat.place(id)).collect();
            learned.sort_unstable();
            let mut is_learned = vec![false; cat.cases.len()];
            for &i in &learned { is_learned[i] = true }
            // A set counts its learned cases only, when those are chosen from; one without any is left out.
            let of = |s: &'static qbix_core::catalog::Set| (s, cat.cases_of_set(&s.id).filter_map(|c| cat.place(&c.id)).filter(|&i| !only_learned || is_learned[i]).collect::<Vec<_>>());
            Given {
                groups: Self::groups(ctx).into_iter().map(|(name, sets)| (name, sets.into_iter().map(of).filter(|s| !s.1.is_empty()).collect::<Vec<_>>())).filter(|g| !g.1.is_empty()).collect(),
                learned: learned.into_iter().map(|i| &cat.cases[i]).filter(|c| c.puzzle() == puzzle).map(|c| c.id.clone()).collect(),
                recommended: training::recommend(&ctx.store, &ctx.stats(), 8).into_iter().map(|r| r.0).collect(),
                is_learned,
            }
        })
    }

    fn choice(&self, ctx: &Ctx) -> std::rc::Rc<Choice> {
        let (puzzle, only_learned) = (Self::puzzle(ctx), Self::only_learned(ctx));
        self.choice.get(ctx, (puzzle.clone(), Self::method(ctx).map(|m| m.id.as_str()), only_learned, egui::util::hash(ctx.store.settings.picked())), || {
            let (cat, given) = (catalog(), self.given(ctx));
            // A case the catalog no longer has (renamed, removed) is left out; so are those chosen for another puzzle.
            let picked: Vec<usize> = ctx.store.settings.picked().iter().filter_map(|id| cat.place(id)).filter(|&i| cat.cases[i].puzzle() == puzzle && (!only_learned || given.is_learned[i])).collect();
            let mut chosen = vec![false; cat.cases.len()];
            for &i in &picked { chosen[i] = true }
            Choice {
                groups: given.groups.iter().map(|(name, sets)| (name.clone(), sets.iter().map(|(s, cases)| (*s, cases.iter().filter(|&&i| chosen[i]).count(), cases.len())).collect())).collect(),
                pool: std::rc::Rc::new(picked.iter().map(|&i| cat.cases[i].id.clone()).collect()),
                chosen,
                given,
            }
        })
    }

    /// How many cases of each set there are among `cases`, the most first.
    fn by_set(cases: impl Iterator<Item = &'static Case>) -> Vec<(String, usize)> {
        let mut list: Vec<(&str, usize)> = vec![];
        let mut at = 0;
        for c in cases {
            // Most often of the same set as the one before.
            if list.get(at).is_none_or(|x| x.0 != c.set_label) {
                at = list.iter().position(|x| x.0 == c.set_label).unwrap_or(list.len());
                if at == list.len() { list.push((&c.set_label, 0)) }
            }
            list[at].1 += 1;
        }
        list.sort_by_key(|x| std::cmp::Reverse(x.1));
        list.into_iter().map(|(s, n)| (s.to_string(), n)).collect()
    }

    /// The cases the module edited has from each of where they can come, in the order of `FROM`.
    fn pools(&self, ctx: &Ctx, m: &Module) -> std::rc::Rc<[Vec<String>; 4]> {
        self.pools.get(ctx, (m.puzzle.clone(), Self::only_learned(ctx), egui::util::hash(&m.cases)), || FROM.map(|(from, _)| Module { from: from.into(), ..m.clone() }.pool(&ctx.store, &self.stats, qbix_core::store::now_ms() as i64)))
    }

    /// The cases this round draws from: the pool, or the cases due for a review.
    fn round(&self, ctx: &Ctx) -> std::rc::Rc<Vec<String>> {
        if let Some(m) = &ctx.store.settings.module { return m.pool(&ctx.store, &self.stats, qbix_core::store::now_ms() as i64).into() }
        match (self.acts(ctx), self.module) {
            (_, Some("learn")) => routine::learn_pool(&ctx.store).into(),
            (_, Some("recog")) => routine::recog_pool(&ctx.store, &Self::puzzle(ctx)).into(),
            (Kind::Review, _) => self.due(ctx),
            _ => self.choice(ctx).pool.clone(),
        }
    }

    /// The cases of the puzzle due for a review. Counted again each second at most: a frame of every motion asks for it.
    fn due(&self, ctx: &Ctx) -> std::rc::Rc<Vec<String>> {
        let (now, puzzle) = (qbix_core::store::now_ms() as i64, Self::puzzle(ctx));
        self.due.get(ctx, (now / 1000, puzzle.clone()), || training::due_cases(&ctx.store, &self.stats, now).into_iter().filter(|id| catalog().case(id).is_some_and(|c| c.puzzle() == puzzle)).collect::<Vec<_>>().into()).as_ref().clone()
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

    pub fn refresh_stats(&mut self, ctx: &Ctx) { self.stats = ctx.stats() }

    /// The page shown: its stats read again, a case or a step ready.
    pub fn enter(&mut self, ctx: &mut Ctx) -> Task<Msg> {
        self.refresh_stats(ctx);
        // What ran waited while another page showed.
        self.stand_still(qbix_core::clock::now().saturating_duration_since(self.now));
        // Sent to another tab from elsewhere, the module running is left.
        if Self::kind(ctx) != Kind::Daily { self.module = None }
        match self.acts(ctx) {
            Kind::Steps | Kind::Blind | Kind::Average if self.scramble.is_empty() || self.current.is_some() => self.next(ctx),
            Kind::Cases | Kind::Review | Kind::Recognition if self.current.as_ref().is_none_or(|c| !self.round(ctx).contains(c)) => self.next(ctx),
            _ => Task::none(),
        }
    }

    fn next(&mut self, ctx: &mut Ctx) -> Task<Msg> {
        if self.last_one(ctx) { return self.finish(ctx) }
        if !self.scramble.is_empty() || self.current.is_some() {
            if self.past.len() >= 50 { self.past.remove(0); }
            self.past.push(Past { current: self.current.clone(), scramble: self.scramble.clone(), auf: self.auf.clone(), revealed: self.revealed, solutions: self.solutions.clone(), last: self.last, judged: self.judged, took: self.took });
        }
        (self.judged, self.took) = (None, None);
        self.revealed = false;
        self.solutions = None;
        self.timer.reset();
        (self.last, self.picked) = (None, None);
        // Its time runs from when it stands there.
        self.shown_at = qbix_core::clock::now() + swap::STANDS;
        self.armed = false;
        self.asked += 1;
        self.waiting = matches!(self.acts(ctx), Kind::Average | Kind::Blind | Kind::Steps);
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
        // Midnight past, the new day has none yet.
        if self.module == Some("learn") {
            let puzzle = Self::puzzle(ctx);
            routine::learn_cases(&mut ctx.store, &puzzle);
        }
        let round = self.round(ctx);
        if round.is_empty() {
            // A module whose cases are all done (those due) ends there.
            if self.zen && self.done > 0 { return self.finish(ctx) }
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
        let mut rng = qbix_core::Rng::new(seed(self.asked));
        // Recognition has no order to choose: its times are not what a case's figures are made of.
        let order = if self.module.is_some() || self.acts(ctx) == Kind::Recognition { "random" } else { ctx.store.settings.order() };
        // Those that came already wait for the others: the two slowest would take turns for ever.
        let mut came: HashMap<&str, usize> = HashMap::new();
        for id in self.past.iter().filter_map(|p| p.current.as_deref()) { *came.entry(id).or_default() += 1 }
        let now = qbix_core::store::now_ms() as i64;
        let rank = |i: usize| {
            let (stat, came) = (self.stats.get(&round[i]), came.get(round[i].as_str()).copied().unwrap_or(0));
            match order {
                "least" => (false, stat.map_or(0, |s| s.count), 0),
                // A case never timed has no mean: it comes first.
                "slowest" => (false, came, stat.and_then(|s| s.mean).map_or(i64::MIN, |m| -(m as i64))),
                // One still due, done badly, comes back before those that are not.
                "due" => { let due = stat.map_or(0, |s| s.due); (due > now, came, due) }
                _ => (false, 0, 0),
            }
        };
        (0..round.len()).filter(|&i| self.current.as_ref() != Some(&round[i])).min_by_key(|&i| (rank(i), rng.next())).unwrap_or(0)
    }

    /// The session a case's try goes to, on that case's own puzzle: today's cases to learn may be of another.
    fn session(&mut self, c: &Context, ctx: &mut Ctx) -> i64 {
        if let Some(s) = self.session.filter(|s| ctx.store.session_row(*s).is_some_and(|s| s.puzzle_id == c.puzzle)) { return s }
        let cases = self.choice(ctx).pool.iter().filter(|id| catalog().case(id).is_some_and(|x| x.puzzle() == c.puzzle)).cloned().collect();
        let id = ctx.store.new_session("training", c, cases, None);
        self.session = Some(id);
        id
    }

    fn stopped(&mut self, stop: Stop, ctx: &mut Ctx) -> Task<Msg> {
        self.picked = None;
        if self.acts(ctx) == Kind::Average {
            routine::today_mut(&mut ctx.store).avg.push((stop.ms, stop.penalty));
            routine::settle(&mut ctx.store);
            (self.revealed, self.ended) = (true, routine::done(&ctx.store, "avg"));
            ctx.changed();
            return Task::none();
        }
        let new = NewSolve { time_ms: stop.ms, penalty: stop.penalty, scramble: Some(self.scramble.clone()), case_id: self.current.clone(), ..Default::default() };
        let id = if self.acts(ctx) == Kind::Steps {
            let c = self.steps_context(ctx);
            let session = ctx.store.session(&c);
            ctx.store.add(Some(session), &c, new)
        } else {
            let puzzle = self.current.as_deref().and_then(|id| catalog().case(id)).map_or_else(|| Self::puzzle(ctx), |c| c.puzzle().to_string());
            let c = Context::new(&puzzle, "standard", "case");
            let session = self.session(&c, ctx);
            ctx.store.add(Some(session), &c, new)
        };
        self.last = Some(id);
        self.revealed = true;
        self.solves.push(id);
        self.count(ctx);
        if self.module == Some("learn") {
            self.ended = routine::learn_tried(&mut ctx.store);
            if routine::today(&ctx.store).learn == routine::LEARN_ALONE { ctx.toast(t("Now among the cases you already know")) }
        }
        ctx.changed();
        self.refresh_stats(ctx);
        self.solve(ctx)
    }

    /// The shortest solutions of the state shown, worked out once they are to be seen.
    fn solve(&self, ctx: &Ctx) -> Task<Msg> {
        let (spec, _) = self.target(ctx);
        if self.acts(ctx) != Kind::Steps || !self.revealed || self.solutions.is_some() || self.waiting || !steps::has_solutions(spec) { return Task::none() }
        let (asked, scramble) = (self.asked, self.scramble.clone());
        Task::perform(crate::ctx::spawn(move || steps::solutions(&scramble, spec, 4)), move |r| Msg::Solutions(asked, r))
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
        (self.open, self.recap, self.ended) = (false, false, false);
        (self.known, self.missed, self.made) = (0, 0, 0);
        self.tries.clear();
        self.counts.clear();
        self.solves.clear();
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

    /// A state of what the module being edited trains, to be drawn beside its settings.
    fn example(&mut self, ctx: &mut Ctx) -> Task<Msg> {
        self.scramble.clear();
        if matches!(self.acts(ctx), Kind::Steps | Kind::Blind) { self.next(ctx) } else { Task::none() }
    }

    /// A training goes on with the module it is at, or the first after it that has something to train.
    fn go_on(&mut self, mut course: Course, ctx: &mut Ctx) -> Task<Msg> {
        while let Some(m) = course.modules.get(course.at).map(|m| m.id.clone()) {
            let task = self.start(&m, ctx);
            course.since = qbix_core::clock::now();
            if self.zen {
                self.course = Some(course);
                return task;
            }
            course.told.push(None);
            course.at += 1;
        }
        // Nothing was left to do: it ends there, on what was done.
        self.recap = course.told.iter().any(Option::is_some);
        self.course = self.recap.then_some(course);
        Task::none()
    }

    /// What the module just left came to, kept for the training it is a part of.
    fn tell(&mut self, ctx: &Ctx) {
        let (Some(c), Some(m)) = (&mut self.course, &ctx.store.settings.module) else { return };
        let times: Vec<f64> = if m.kind == "recognition" { self.tries.iter().map(|x| x.1 as f64).collect() } else { self.solves.iter().filter_map(|id| ctx.store.get(*id)?.value()).collect() };
        let tries = self.known + self.missed;
        c.told.push(if tries > 0 { Some(tf("{0} found of {1}", &[&self.known, &tries])) } else if !times.is_empty() { Some(tf("mean {0}", &[&fmt_time(Some(times.iter().sum::<f64>() / times.len() as f64))])) } else {
            (self.made > 0).then(|| qbix_core::i18n::plural(self.made, "{0} try", "{0} tries"))
        });
        c.spent += c.since.elapsed();
    }

    /// Out of the training page: nothing of it runs, nor is being edited.
    pub fn leave(&mut self, ctx: &mut Ctx) {
        self.draft = None;
        self.quit(ctx);
    }

    /// Out of any module, as of any training running: what is shown is the tab's again.
    fn quit(&mut self, ctx: &mut Ctx) {
        self.course = None;
        (self.module, self.recap, self.zen, self.editing) = (None, false, false, false);
        if ctx.store.settings.module.take().is_some() {
            self.session = None;
            self.current = None;
            self.scramble.clear();
        }
    }

    /// A try more, of the module running too, or the time since the one before.
    fn count(&mut self, ctx: &mut Ctx) {
        self.made += 1;
        let Some((id, minutes)) = ctx.store.settings.module.as_ref().filter(|_| self.zen).map(|m| (m.id.clone(), m.minutes)) else { return };
        let by = if minutes { self.counted_at.elapsed().min(WALKED_AWAY).as_secs() as u32 } else { 1 };
        self.counted_at = qbix_core::clock::now();
        self.done += by;
        routine::add(&mut ctx.store, &id, by as i32);
    }

    /// A try of the training running deleted: it counts for nothing any more, but the time it took.
    fn discount(&mut self, id: i64, ctx: &mut Ctx) {
        let Some(i) = self.solves.iter().position(|x| *x == id) else { return };
        self.solves.remove(i);
        self.made = self.made.saturating_sub(1);
        if self.module == Some("learn") { routine::learn_untried(&mut ctx.store) }
        if let Some(m) = ctx.store.settings.module.as_ref().filter(|m| self.zen && !m.minutes).map(|m| m.id.clone()) {
            self.done = self.done.saturating_sub(1);
            routine::add(&mut ctx.store, &m, -1);
        }
    }

    /// Whether the module running has had what it asks for.
    fn reached(&self, ctx: &Ctx) -> bool { self.zen && ctx.store.settings.module.as_ref().is_some_and(|m| m.goal > 0 && self.done >= m.amount()) }

    /// Whether a state is planned in the head, then said found or missed, rather than solved against the time.
    fn planned(&self, ctx: &Ctx) -> bool { self.module == Some("cross") || (self.zen && self.acts(ctx) == Kind::Steps && ctx.store.settings.pref("training.check") == Some("on")) }

    /// The module running is done for today: its figures, and the next one only when it is asked for.
    fn finish(&mut self, ctx: &Ctx) -> Task<Msg> {
        self.tell(ctx);
        self.module = None;
        self.zen = false;
        self.current = None;
        self.scramble.clear();
        self.timer.reset();
        // The figures, and what follows when something does: the next module is never started unasked.
        (self.recap, self.ended) = (true, false);
        self.depth += 1;
        Task::none()
    }

    pub fn step(&mut self, dt: f32, now: Instant, ctx: &mut Ctx) -> (bool, Task<Msg>) {
        self.now = now;
        let mut moving = false;
        // Out of sight a while (the app left, its window hidden), the time stands still; at rest, a frame a second is one.
        if dt > 1.5 { self.stand_still(Duration::from_secs_f32(dt)) }
        for s in [&mut self.menu, &mut self.focus, &mut self.hold, &mut self.ready, &mut self.fill] {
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
        self.follow(ctx);
        (moving || self.timer.needs_ticks(), task)
    }

    /// Nothing of the training was seen for `away`: none of its times ran.
    fn stand_still(&mut self, away: Duration) {
        (self.shown_at, self.answered_at, self.counted_at) = (self.shown_at + away, self.answered_at + away, self.counted_at + away);
        if let Some(c) = &mut self.course { c.since += away }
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
        (self.revealed, self.answered_at, self.took) = (true, now, Some((ms, out)));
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

    /// What counts by itself (a memo, a state planned) has its time as its answer is asked for.
    fn counted(&mut self, now: Instant, ctx: &Ctx) {
        if self.took.is_some() || self.scramble.is_empty() || !(self.acts(ctx) == Kind::Blind || self.planned(ctx)) { return }
        let took = (now.saturating_duration_since(self.shown_at).as_millis() as u64, false);
        self.took = Some(took);
        if self.acts(ctx) == Kind::Blind { self.counts.push(took) }
    }

    /// A state planned, found or missed: said again after going back to it, it is not another one.
    fn said_found(&mut self, now: Instant, found: bool, ctx: &Ctx) {
        self.counted(now, ctx);
        let Some(took) = &mut self.took else { return };
        took.1 = !found;
        if self.judged.is_none() { self.counts.push(*took) }
    }

    /// The next recognition case, or the end of the daily module once it has had its count.
    fn recog_next(&mut self, ctx: &mut Ctx) -> Task<Msg> {
        if self.module == Some("recog") && routine::done(&ctx.store, "recog") { return self.finish(ctx) }
        self.next(ctx)
    }

    /// The last recognition kept, on its figures as when it ended (for the captures).
    pub fn recap_last(&mut self, ctx: &Ctx) {
        self.tries = ctx.store.recognition.last().map_or_else(Vec::new, |s| s.tries.clone());
        self.recap = !self.tries.is_empty();
    }

    /// Where all that moves goes, from what is going on. Nothing does once a time runs: what was around the try has left
    /// as it was held, and comes back after it.
    fn follow(&mut self, ctx: &Ctx) {
        let phase = self.timer.phase;
        let held = self.timer.held(self.now).powi(2);
        if phase == Phase::Running {
            for (s, at) in [(&mut self.hold, 0.0), (&mut self.ready, 0.0), (&mut self.focus, 1.0)] { s.set(at) }
        } else {
            self.hold.to((phase == Phase::Holding) as u8 as f32);
            self.ready.to((phase == Phase::Ready) as u8 as f32);
            if held > 0.0 && held >= self.focus.value { self.focus.set(held) } else { self.focus.to(0.0) }
        }
        // On a page that comes in, in a window of another size, it is already as it is to be.
        let place = (self.zen || self.module.is_some() || self.recap).then_some((self.depth, ctx.width, ctx.height));
        match self.left(ctx) {
            Some(share) => self.fill.set(share),
            None if self.placed != place => self.fill.set(1.0),
            None => self.fill.to(1.0),
        }
        self.placed = place;
    }

    /// How much of the colour is left under a training that runs: a hold empties it until the try is over, a case shown for
    /// some seconds as they go; none where neither does.
    fn left(&self, ctx: &Ctx) -> Option<f32> {
        if self.recap { return None }
        if self.timed(ctx) {
            return match self.timer.phase {
                Phase::Idle | Phase::Stopped | Phase::Inspecting => None,
                Phase::Running => Some(0.0),
                _ => Some(1.0 - self.timer.held(self.now)),
            };
        }
        let seconds = Self::seconds(ctx);
        let recognition = self.acts(ctx) == Kind::Recognition && (self.zen || self.module.is_some());
        (recognition && !self.revealed && seconds > 0).then(|| 1.0 - ((self.now - self.shown_at).as_secs_f32() / seconds as f32).clamp(0.0, 1.0))
    }

    /// Whether a try is being timed: the whole window then stops it.
    pub fn running(&self) -> bool { self.timer.phase == Phase::Running }
    pub fn let_go(&mut self) { self.timer.cancel() }
    /// Whether a training is on, with nothing over it: Space is its own.
    pub fn pad(&self) -> bool { (self.zen || self.module.is_some()) && !self.open && !self.editing && !self.recap }
    pub fn busy(&self) -> bool { self.timer.needs_ticks() }

    /// How soon a time that counts changes, when nothing moves: the try's, or the module's when it goes by the minute.
    pub fn beat(&self, ctx: &Ctx) -> Option<Duration> {
        if self.running() { return Some(qbix_core::timer::BEAT) }
        if (self.zen || self.module.is_some()) && self.counts(ctx) && self.took.is_none() && !self.scramble.is_empty() { return Some(Duration::from_millis(100)) }
        (self.zen && ctx.store.settings.module.as_ref().is_some_and(|m| m.minutes) && self.now - self.counted_at < WALKED_AWAY).then_some(Duration::from_secs(1))
    }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        let now = qbix_core::clock::now();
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
            Msg::Press if self.menu_open || matches!(self.acts(ctx), Kind::Daily | Kind::Modules) || self.counts(ctx) => {}
            // No case, or no state yet: no time to start.
            Msg::Press if self.timer.phase == Phase::Idle && (self.waiting || self.scramble.is_empty()) => {}
            Msg::Press => {
                // After a solve, a press only goes on to the next case: it is seen before a hold starts its time.
                if self.goes_on() {
                    task = self.next(ctx);
                } else {
                    self.picked = None;
                    if let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) }
                }
            }
            Msg::Release => {
                if let Some(stop) = self.timer.release(now) { task = self.stopped(stop, ctx) }
            }
            // The state asked for is on its way: asked again, or judged, it would be the one before.
            Msg::Next | Msg::Found(_) if self.waiting && !self.scramble.is_empty() => {}
            // A press meant for the case whose time just ran out does not skip its answer.
            Msg::Next if self.acts(ctx) == Kind::Recognition && self.took.is_some_and(|x| x.1) && now - self.answered_at < Duration::from_millis(400) => {}
            Msg::Next if self.acts(ctx) == Kind::Recognition => task = self.recog_next(ctx),
            Msg::Next => {
                // A memo has no time to stop: the next one asked says it is done.
                self.counted(now, ctx);
                if self.acts(ctx) == Kind::Blind && !self.scramble.is_empty() && self.judged.replace(true).is_none() {
                    self.count(ctx);
                    ctx.changed();
                }
                task = self.next(ctx)
            }
            Msg::Reveal => {
                self.counted(now, ctx);
                self.revealed = !self.revealed;
                task = self.solve(ctx);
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
            Msg::Pool(mut ids) => {
                // Those chosen for the other puzzles stay.
                let puzzle = Self::puzzle(ctx);
                ids.extend(std::mem::take(ctx.store.settings.picked_mut()).into_iter().filter(|id| catalog().case(id).is_some_and(|c| c.puzzle() != puzzle)));
                ctx.store.settings.set_picked(ids);
                self.session = None;
                ctx.changed();
                self.current = None;
                task = self.next(ctx);
            }
            // Those chosen, learned or not: while the learned ones only are trained, the others wait among them.
            Msg::ToggleSet(set) => {
                let only_learned = Self::only_learned(ctx);
                let of: Vec<&str> = catalog().cases_of_set(&set).filter(|c| !only_learned || ctx.store.is_learned(&c.id)).map(|c| c.id.as_str()).collect();
                let mut pool = std::mem::take(ctx.store.settings.picked_mut());
                let mut missing: HashSet<&str> = of.iter().copied().collect();
                for id in &pool { missing.remove(id.as_str()); }
                if missing.is_empty() {
                    let gone: HashSet<&str> = of.into_iter().collect();
                    pool.retain(|id| !gone.contains(id.as_str()))
                } else { pool.extend(of.into_iter().filter(|id| missing.contains(id)).map(String::from)) }
                return self.update(Msg::Pool(pool), ctx);
            }
            Msg::ToggleCase(id) => {
                let mut pool = std::mem::take(ctx.store.settings.picked_mut());
                if let Some(i) = pool.iter().position(|x| *x == id) { pool.remove(i); } else { pool.push(id) }
                return self.update(Msg::Pool(pool), ctx);
            }
            Msg::RandomAuf => {
                let off = ctx.store.settings.pref("training.auf") == Some("off");
                ctx.store.settings.set_pref("training.auf", if off { "on" } else { "off" });
                ctx.changed();
            }
            // The one it tells already: the last one again.
            Msg::Show(id) => self.picked = (self.picked != Some(id)).then_some(id),
            Msg::Penalty(i, p) if self.acts(ctx) == Kind::Average => {
                if let Some(x) = routine::today_mut(&mut ctx.store).avg.get_mut(i as usize) { x.1 = p }
                ctx.changed();
            }
            Msg::Penalty(id, p) => {
                ctx.store.set_penalty(id, p);
                ctx.changed();
                self.refresh_stats(ctx);
            }
            Msg::Delete(i) if self.acts(ctx) == Kind::Average => {
                let avg = &mut routine::today_mut(&mut ctx.store).avg;
                if (i as usize) < avg.len() { avg.remove(i as usize); }
                routine::settle(&mut ctx.store);
                // The last one gone, its scramble is to be solved again.
                if self.picked.take().is_none() { self.revealed = false }
                self.ended = false;
                ctx.changed();
            }
            Msg::Delete(id) => {
                (self.picked, self.last) = (None, self.last.filter(|l| *l != id));
                ctx.store.remove(id);
                self.discount(id, ctx);
                ctx.changed();
                self.refresh_stats(ctx);
                ctx.toast(t("Solve deleted"));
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
                    (self.judged, self.took, self.picked) = (p.judged, p.took, None);
                    self.timer.reset();
                    // What was still being worked out for the case left comes too late for this one.
                    self.asked += 1;
                    (self.waiting, self.ended) = (false, false);
                    // Its answer stays as long as the first time.
                    (self.shown_at, self.answered_at, self.armed) = (now + swap::STANDS, now, false);
                    task = self.solve(ctx);
                }
            }
            Msg::Scrambled(asked, s) => {
                if asked == self.asked {
                    (self.scramble, self.waiting) = (s, false);
                    self.shown_at = now + swap::STANDS;
                    // Its solutions asked for before it came.
                    task = self.solve(ctx);
                }
            }
            Msg::Solutions(asked, r) => if asked == self.asked { self.solutions = Some(r) },
            Msg::Recognised if self.acts(ctx) == Kind::Blind => return self.update(Msg::Reveal, ctx),
            Msg::Recognised => task = self.recognised(now, false, ctx),
            Msg::Module(m) => {
                routine::toggle(&mut ctx.store, &m);
                ctx.changed();
            }
            Msg::Start(m) => {
                if self.recap { self.depth += 1 }
                if let Some(m) = m.or_else(|| routine::next(&ctx.store)) { task = self.start(&m, ctx) }
            }
            Msg::ModuleEdit(id) => {
                let m = id.and_then(|id| modules::find(&ctx.store, &id)).map_or_else(|| Module::new(&Self::puzzle(ctx)), Module::own);
                self.quit(ctx);
                ctx.store.settings.module = Some(m);
                self.editing = true;
                task = self.example(ctx);
            }
            Msg::ModuleDraft(m) => {
                if self.editing {
                    // Another training: another example of it.
                    let other = ctx.store.settings.module.as_ref().is_some_and(|x| x.kind != m.kind);
                    ctx.store.settings.module = Some(*m);
                    if other { task = self.example(ctx) }
                }
                self.current = None;
            }
            Msg::ModuleSave => {
                if let Some(mut m) = ctx.store.settings.module.clone().filter(|_| self.editing) {
                    m.name = m.name.trim().to_string();
                    if m.name.is_empty() { m.name = t(Self::name_of(Self::kind(ctx))) }
                    self.quit(ctx);
                    // Made while a training was: the last of its modules.
                    if let Some(d) = &mut self.draft { d.modules.push(m.id.clone()) }
                    modules::save(&mut ctx.store, m);
                    routine::settle(&mut ctx.store);
                    ctx.changed();
                }
                self.open = false;
            }
            Msg::ModuleCancel => {
                // One never kept leaves nothing behind it.
                if let Some(id) = ctx.store.settings.module.as_ref().map(|m| m.id.clone()) && !modules::exists(&ctx.store, &id) && routine::in_daily(&ctx.store, &id) { routine::toggle(&mut ctx.store, &id) }
                self.quit(ctx);
                self.open = false;
            }
            Msg::ModuleDelete(id) => {
                self.leave(ctx);
                self.open = false;
                modules::remove(&mut ctx.store, &id);
                ctx.changed();
            }
            Msg::Run(id) => {
                let Some(training) = ctx.store.settings.trainings.iter().find(|x| x.id == id).cloned() else { return Task::none() };
                let modules = training.parts(&ctx.store);
                // Its modules all deleted since: it is made again.
                if modules.is_empty() { return self.update(Msg::TrainingEdit(Some(id)), ctx) }
                if self.recap { self.depth -= 1 }
                task = self.go_on(Course { training, modules, at: 0, since: now, spent: Duration::ZERO, told: vec![] }, ctx);
            }
            Msg::Onward => if let Some(mut c) = self.course.take_if(|c| c.next().is_some()) {
                c.at += 1;
                self.depth += 1;
                task = self.go_on(c, ctx);
            }
            Msg::TrainingEdit(id) => {
                self.leave(ctx);
                self.draft = Some(id.and_then(|id| ctx.store.settings.trainings.iter().find(|x| x.id == id).cloned()).unwrap_or_else(Training::new));
            }
            Msg::TrainingDraft(d) => self.draft = Some(*d),
            Msg::TrainingSave => {
                if let Some(mut d) = self.draft.take() {
                    d.name = d.name.trim().to_string();
                    if d.name.is_empty() { d.name = t("Training") }
                    modules::save_training(&mut ctx.store, d);
                    ctx.changed();
                }
            }
            Msg::TrainingCancel => self.draft = None,
            Msg::TrainingDelete(id) => {
                self.draft = None;
                ctx.store.settings.trainings.retain(|x| x.id != id);
                ctx.changed();
            }
            Msg::Begin => {
                self.zen = true;
                if self.recap { self.depth -= 1 }
                (self.open, self.recap, self.ended) = (false, false, false);
                (self.known, self.missed) = (0, 0);
                self.tries.clear();
                self.counts.clear();
                self.solves.clear();
                (self.done, self.made, self.counted_at) = (0, 0, now);
                task = self.next(ctx);
                self.past.clear();
            }
            // Its last try made, what is left of it is its figures.
            Msg::Stop if self.ended => task = self.finish(ctx),
            Msg::Stop => {
                // A recognition left with cases done ends on its figures.
                // So does a module of which something was done.
                let figures = (self.zen || self.module.is_some()) && ((self.acts(ctx) == Kind::Recognition && !self.tries.is_empty()) || !(self.solves.is_empty() && self.counts.is_empty()) && ctx.store.settings.module.is_some() || self.known + self.missed > 0 || self.course.as_ref().is_some_and(|c| !c.told.is_empty()));
                if figures {
                    self.tell(ctx);
                    self.depth += !self.recap as i32;
                }
                self.ended = false;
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
                self.said_found(now, found, ctx);
                // Said again after going back to it, the last word is the one kept.
                match self.judged.replace(found) {
                    Some(true) => self.known -= 1,
                    Some(false) => self.missed -= 1,
                    None => self.count(ctx),
                }
                if found { self.known += 1 } else { self.missed += 1 }
                ctx.changed();
                task = self.next(ctx);
            }
            Msg::Found(found) => {
                self.said_found(now, found, ctx);
                if let Some(was) = self.judged.replace(found) {
                    let d = routine::today_mut(&mut ctx.store);
                    d.found = (d.found + found as u32).saturating_sub(was as u32);
                } else if let Some(moves) = routine::cross_answered(&mut ctx.store, found) { ctx.toast(tf("Next step: cross + 1 in {0} moves", &[&moves])) }
                ctx.changed();
                task = if routine::done(&ctx.store, "cross") { self.finish(ctx) } else { self.next(ctx) };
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
        self.follow(ctx);
        task
    }

    pub fn key(&mut self, event: keyboard::Event, ctx: &mut Ctx) -> Task<Msg> {
        let now = qbix_core::clock::now();
        let mut task = Task::none();
        match event {
            keyboard::Event::KeyPressed { repeat: true, .. } => {}
            keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. } => {
                if self.menu_open { return self.update(Msg::Menu(false), ctx) }
                if self.editing && !self.open { return self.update(Msg::ModuleCancel, ctx) }
                if self.draft.is_some() && !self.editing { return self.update(Msg::TrainingCancel, ctx) }
                if let Some(s) = self.setup.as_ref().filter(|_| !(self.zen || self.recap || self.module.is_some())) {
                    // The question before, else out of the setup; there is nothing behind it the first time.
                    let puzzle = Self::puzzle(ctx);
                    return match s.questions(&puzzle).into_iter().rev().find(|x| *x < s.step) {
                        Some(step) => self.update(Msg::SetupStep(step), ctx),
                        None if routine::plan(&ctx.store, &puzzle).is_some() => self.update(Msg::SetupOpenClose, ctx),
                        None => Task::none(),
                    };
                }
                if self.timer.phase == Phase::Running { if let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) } } else if matches!(self.timer.phase, Phase::Holding | Phase::Ready) { self.timer.cancel() } else if self.open || !(self.zen || self.recap || self.module.is_some()) { self.open = false } else { return self.update(Msg::Stop, ctx) }
            }
            // Between two modules of a training, the next one.
            keyboard::Event::KeyPressed { key: Key::Named(Named::Space | Named::Enter), .. } if self.recap && self.course.as_ref().is_some_and(|c| c.next().is_some()) => return self.update(Msg::Onward, ctx),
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
                } else if matches!(self.acts(ctx), Kind::Recognition | Kind::Blind) {
                    match &key {
                        Key::Character(c) if c == "h" && self.acts(ctx) == Kind::Blind => return self.update(Msg::Reveal, ctx),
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
        self.follow(ctx);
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
        let due = self.due(ctx).len();
        let setting_up = self.module.is_none() && !self.zen && !self.recap && self.setting_up(ctx);
        let editing = self.editing || self.draft.is_some();
        let body = move |ui: &mut Ui, out: &mut Vec<Msg>| match (acts, self.module) {
            _ if setting_up => self.setup_view(ui, ctx, out),
            _ if self.editing => self.editor_view(ui, ctx, out),
            _ if let Some(d) = &self.draft => self.training_editor(ui, ctx, d, out),
            _ if self.recap => self.recap_view(ui, ctx, out),
            (Kind::Modules, _) => self.modules_view(ui, ctx, out),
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
                _ if self.recap => Some((self.ended_as(ctx), None, String::new())),
                Some((m, name)) => {
                    let (n, of) = routine::progress(&ctx.store, m);
                    let count = if m == "recog" && routine::recog_goal(&ctx.store).0 { format!("{} / {} min", n / 60, of / 60) } else { format!("{n} / {of}") };
                    Some((t(name), Some(n as f32 / of.max(1) as f32), count))
                }
                None if let Some(m) = ctx.store.settings.module.as_ref().filter(|_| zen) => {
                    let since = if m.minutes { (self.now - self.counted_at).min(WALKED_AWAY).as_secs() as u32 } else { 0 };
                    let (n, of) = (self.done + since, m.amount());
                    let count = match (m.goal, m.minutes) { (0, false) => n.to_string(), (_, true) => format!("{}:{:02} / {} min", n / 60, n % 60, m.goal), _ => format!("{n} / {of}") };
                    // In a training of several, which of them it is.
                    let name = self.course.as_ref().map_or_else(|| m.title(), |c| format!("{}/{} · {}", c.at + 1, c.modules.len(), m.title()));
                    Some((name, (m.goal > 0).then(|| (n as f32 / of as f32).min(1.0)), count))
                }
                None if zen => {
                    let count = match acts {
                        // A phone's line has no room for the mean beside a long name.
                        Kind::Recognition if ctx.phone => qbix_core::i18n::plural(self.tries.len(), "{0} case", "{0} cases"),
                        Kind::Recognition => Self::recog_count(&self.tries),
                        Kind::Review => qbix_core::i18n::plural(self.round(ctx).len(), "{0} case", "{0} cases"),
                        _ => qbix_core::i18n::plural(self.made, "{0} try", "{0} tries"),
                    };
                    Some((t(Self::name_of(acts)), None, count))
                }
                None => None,
            };
            if let Some((name, ratio, count)) = progress { self.top_line(ui, ctx, name, ratio, count, out) }
            body(ui, out)
        });
        view.chrome = a;
        if self.module.is_some() || zen || self.recap {
            view.solo = true;
            view.depth = self.depth;
            view.block = self.block(ctx);
            if self.menu.value > 0.002 {
                let (m, phone) = (self.menu.value, ctx.phone);
                view.overlay = Some(piece(move |ui, out| shell::popover(ui, phone, m, Msg::Menu(false), 76.0, 40.0, out, |ui, out| {
                    egui::Frame::new().inner_margin(8).show(ui, |ui| {
                        if !phone { ui.set_width(280.0) }
                        self.live_options(ui, ctx, out)
                    });
                })));
            }
            return view;
        }
        // A page of settings is all on the ground, what starts it at its foot; the day done, there is nothing to start.
        view.block = Block { start: setting_up || editing || kind != Kind::Daily || routine::chosen(&ctx.store).is_empty() || routine::next(&ctx.store).is_some(), ..Block::default() };
        // The setup before the training there is not yet, a step after the other; opened again, it is a page of it. So are a
        // training edited, then a module made for it.
        view.depth = if setting_up {
            let step = self.setup.as_ref().map_or(0, |s| s.step) as i32;
            if routine::plan(&ctx.store, &Self::puzzle(ctx)).is_none() { step - 10 } else { step + 1 }
        } else { self.draft.is_some() as i32 + self.editing as i32 };
        // Its title on the page's own line; before it, unless the page has it large by the name, what leaves it.
        if editing {
            let (title, leave) = match &self.draft {
                Some(d) if !self.editing => (if ctx.store.settings.trainings.iter().any(|x| x.id == d.id) { "Edit the training" } else { "New training" }, Msg::TrainingCancel),
                _ => (if ctx.store.settings.module.as_ref().is_some_and(|m| modules::exists(&ctx.store, &m.id)) { "Edit the module" } else { "New module" }, Msg::ModuleCancel),
            };
            view.title = t(title);
            view.lead = Some(piece(move |ui, out| Self::lead(ui, t(title), Some(leave), out)));
        }
        if !setting_up && !editing && kind == Kind::Daily {
            let store = &ctx.store;
            let chosen = routine::chosen(store);
            if !chosen.is_empty() {
                let left = chosen.iter().filter(|m| !routine::done(store, m)).count();
                view.title = if left == 0 { t("Done for today") } else if left == chosen.len() { t("Today's training") } else { qbix_core::i18n::plural(left, "Last step", "{0} steps left") };
                let (streak, _) = routine::streak(store);
                view.say = Some(if streak > 0 { qbix_core::i18n::plural(streak as usize, "{0} day in a row", "{0} days in a row") } else { t("A new streak starts today") });
            }
        }
        if !setting_up && !editing { view.tabs = vec![(t("Daily"), Msg::Kind(Kind::Daily), kind == Kind::Daily), (t("Modules"), Msg::Kind(Kind::Modules), kind == Kind::Modules), (t("Cases"), Msg::Kind(Kind::Cases), kind == Kind::Cases), (t("Steps"), Msg::Kind(Kind::Steps), kind == Kind::Steps), (t("Recognition"), Msg::Kind(Kind::Recognition), kind == Kind::Recognition), (if due > 0 { format!("{} · {due}", t("Review")) } else { t("Review") }, Msg::Kind(Kind::Review), kind == Kind::Review), (t("Blind"), Msg::Kind(Kind::Blind), kind == Kind::Blind)] }
        let puzzle = Self::puzzle(ctx);
        // A module being edited keeps its puzzle: its cases are of it.
        if setting_up || (!editing && matches!(acts, Kind::Cases | Kind::Recognition | Kind::Review | Kind::Modules)) {
            let (label, menu_open) = (t(&qbix_core::puzzles::puzzle(&puzzle).label), self.menu_open);
            view.tools.push(piece(move |ui, out| if crate::picker::button(ui, label, menu_open, a) { out.push(Msg::Menu(!menu_open)) }));
        }
        if !setting_up && kind == Kind::Daily {
            let open = self.open && self.pane == Pane::Daily;
            view.tools.push(piece(move |ui, out| {
                let r = press(if open { Look::Tonal } else { kit::tool_look() }, vec![Bit::Icon(icon::SETTINGS, 18.0, fade(if open { acc_ink() } else { ink3() }, a))]).width(W::Fixed(kit::tool_size())).height(kit::tool_size()).padding(0.0, 0.0).opacity(a).show(ui);
                if kit::hint(r, t("Settings")).clicked() { out.push(Msg::Drawer(Some(Pane::Daily))) }
            }));
        }
        if !setting_up && !editing && matches!(acts, Kind::Cases | Kind::Recognition | Kind::Review) {
            let open = self.open && self.pane == Pane::ByCase;
            view.tools.push(piece(move |ui, out| {
                let r = press(if open { Look::Tonal } else { kit::tool_look() }, vec![Bit::Icon(icon::CHART, 18.0, fade(if open { acc_ink() } else { ink3() }, a))]).width(W::Fixed(kit::tool_size())).height(kit::tool_size()).padding(0.0, 0.0).opacity(a).show(ui);
                if kit::hint(r, t(if acts == Kind::Recognition { "Progress" } else { "By case" })).clicked() { out.push(Msg::Drawer(Some(Pane::ByCase))) }
            }));
        }
        // Kept while the setup opens from it: it closes as it does.
        if !matches!(acts, Kind::Steps | Kind::Blind | Kind::Average | Kind::Modules) { view.drawer = Some(self.drawer(ctx)) }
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
                            if press(Look::Tab { on }, vec![Bit::Text(t(&p.label), 14.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), Bit::Fill]).width(W::Fixed(w)).height(36.0).padding(10.0, 0.0).show(ui).clicked() { out.push(Msg::Puzzle(p.id.clone())) }
                        }
                    });
                })
            }));
        }
        view
    }

    /// A deeper page's title, after what goes back from it.
    fn lead(ui: &mut Ui, title: String, back: Option<Msg>, out: &mut Vec<Msg>) {
        ui.spacing_mut().item_spacing.x = 12.0;
        if let Some(m) = back && press(Look::Soft, vec![Bit::Icon(icon::CHEVRON_LEFT, 18.0, ink())]).width(W::Fixed(40.0)).height(40.0).padding(0.0, 0.0).id("lead-back").show(ui).clicked() { out.push(m) }
        tx1(ui, title, 24.0, 600, ink());
    }

    /// Whether a try's case is told with its solution.
    fn is_told(&self, ctx: &Ctx, alone: bool) -> bool { self.revealed || alone || Self::solution_shown(ctx) }

    /// Whether the training running is a try timed by hand: the time, then what there is to press.
    fn timed(&self, ctx: &Ctx) -> bool { !self.recap && !self.counts(ctx) && (self.zen || self.module.is_some()) }

    /// Whether a step's solutions show: asked for, or its try made, where there are some to work out.
    fn answered(&self, ctx: &Ctx) -> bool { self.revealed && steps::has_solutions(self.target(ctx).0) }

    /// The setup, a question at a time: how the puzzle is solved, what to learn in that method, how long a day. Its
    /// answers make the daily training, which is then changed as any.
    fn setup_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let s = self.setup.clone().unwrap_or_else(|| Setup::new(ctx));
        let puzzle = Self::puzzle(ctx);
        let method = qbix_core::methods::get(&puzzle, &s.method);
        let groups = method.map(|m| qbix_core::methods::sets(m, &puzzle)).unwrap_or_default();
        let steps = s.questions(&puzzle);
        let at = steps.iter().position(|x| *x == s.step).unwrap_or(0);
        let (next, last) = (steps.get(at + 1).copied(), at + 1 == steps.len());
        let start = if last { (t("Set up my training"), !s.kept().is_empty(), Msg::SetupDone) } else { (t("Continue"), !s.method.is_empty(), Msg::SetupStep(next.unwrap_or(2))) };
        let first_time = routine::plan(&ctx.store, &puzzle).is_none();
        let p = t(&qbix_core::puzzles::puzzle(&puzzle).label);
        let (title, sub) = match s.step {
            0 => (tf("How do you solve the {0}?", &[&p]), t("Your training follows its steps.")),
            1 => (t("What do you want to learn?"), t("Two new cases a day, in this order.")),
            _ => (t("How do you want to train?"), t("You can change each part afterwards.")),
        };
        let ask = Ask { title, sub, step: tf("Step {0} of {1}", &[&(at + 1), &steps.len()]), back: (at > 0).then(|| Msg::SetupStep(steps[at - 1])), leave: if first_time { (t("Skip"), Msg::SetupSkip) } else { (t("Cancel"), Msg::SetupOpenClose) } };
        let head = |ui: &mut Ui, out: &mut Vec<Msg>| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), egui::Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if let Some(m) = ask.back && press(Look::Soft, vec![Bit::Icon(icon::CHEVRON_LEFT, 18.0, ink())]).width(W::Fixed(40.0)).height(40.0).padding(0.0, 0.0).id("setup-back").show(ui).clicked() { out.push(m) }
                kit::label(ui, ask.step);
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| if kit::button(Look::Soft, None, ask.leave.0, true).height(40.0).show(ui).clicked() { out.push(ask.leave.1) });
            });
            kit::h2(ui, ask.title);
            kit::small(ui, ask.sub);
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
                        for set in sets { if kit::option(ui, t(&set.label), Self::learned_of(ctx, set), s.sets.contains(&set.id)) { out.push(Msg::SetupSet(set.id.clone())) } }
                    }
                }
                _ => {
                    kit::label(ui, t("Time a day"));
                    let times: Vec<(String, bool)> = ["5 min", "15 min", "30 min"].iter().enumerate().map(|(i, x)| (x.to_string(), s.time == i as u8)).collect();
                    if let Some(i) = kit::segments_of(ui, &times, true) { out.push(Msg::SetupTime(i as u8)) }
                    ui.add_space(12.0);
                    kit::label(ui, t("What to train"));
                    for (m, name) in s.offered() {
                        let (what, can) = s.about(m);
                        if kit::option(ui, t(name), t(what), can && s.modules.contains(m)) && can { out.push(Msg::SetupModule(m)) }
                    }
                }
            }
        };
        Self::config(ui, ctx, "setup", out, Some(start), None, |ui, out| {
            kit::column(ui, 0.0, |ui| head(ui, out));
            kit::column(ui, 0.0, |ui| choices(ui, out));
        });
    }

    /// How much of a set is learned already.
    fn learned_of(ctx: &Ctx, set: &qbix_core::catalog::Set) -> String {
        let learned = catalog().cases_of_set(&set.id).filter(|c| ctx.store.is_learned(&c.id)).count();
        if learned == 0 { qbix_core::i18n::plural(set.count, "{0} case", "{0} cases") } else if learned >= set.count { t("Learned") } else { tf("{0} of {1} learned", &[&learned, &set.count]) }
    }

    /// A training's settings, all on the ground: one column read from the top, in the middle of a large window, which has
    /// room for what is `beside` it; what starts it at their foot, in the same place and as wide on every page.
    fn config(ui: &mut Ui, ctx: &Ctx, id: &str, out: &mut Vec<Msg>, start: Option<(String, bool, Msg)>, beside: Option<Beside>, settings: impl FnOnce(&mut Ui, &mut Vec<Msg>)) {
        const COLUMN: f32 = 600.0;
        let room = kit::rest(ui);
        // What cannot start yet says why, in ink: the accent is for what can be pressed.
        if let Some((label, enabled, m)) = start {
            block::start(ui, |ui| {
                let r = ui.max_rect();
                let r = if ctx.phone { r } else { Rect::from_center_size(r.center(), vec2(r.width().min(COLUMN), r.height())) };
                kit::place(ui, r, Align::Min, |ui| if kit::button(if enabled { Look::Primary } else { Look::Soft }, None, label, false).width(W::Fill).height(50.0).enabled(enabled).show(ui).clicked() { out.push(m) });
            });
        }
        let list = |ui: &mut Ui, id: &str, out: &mut Vec<Msg>, add: &mut dyn FnMut(&mut Ui, &mut Vec<Msg>)| kit::scroll(ui, id, |ui| egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), bottom: 8, ..Margin::ZERO }).show(ui, |ui| kit::column(ui, 32.0, |ui| add(ui, out))));
        let two = !ctx.phone && ctx.width >= 1240.0 && ctx.height >= 640.0;
        // The two columns, as wide as each other, and the bar of what scrolls beside the first.
        let (gap, w) = (72.0, ((room.width() - 72.0) / 2.0).min(COLUMN - 60.0));
        let half = |i: f32| Rect::from_min_size(pos2(room.center().x + (w + gap) * (i - 1.0) + gap / 2.0, room.top() + 8.0), vec2(w + kit::bar_room() as f32, room.height() - 8.0));
        let mut settings = Some(settings);
        let mut first = |ui: &mut Ui, out: &mut Vec<Msg>| if let Some(f) = settings.take() { f(ui, out) };
        match beside {
            Some(Beside::Listed(more)) => {
                let (other, mut more) = (format!("{id}-more"), Some(more));
                let mut second = |ui: &mut Ui, out: &mut Vec<Msg>| if let Some(f) = more.take() { f(ui, out) };
                if two {
                    kit::place(ui, half(0.0), Align::Min, |ui| list(ui, id, out, &mut first));
                    kit::place(ui, half(1.0), Align::Min, |ui| list(ui, &other, out, &mut second));
                    return;
                }
                Self::alone(ui, ctx, id, room, |ui| kit::column(ui, 32.0, |ui| { first(ui, out); second(ui, out) }));
            }
            Some(Beside::Shown(shown)) if two => {
                Self::alone(ui, ctx, id, half(0.0).with_max_x(half(0.0).left() + w), |ui| kit::column(ui, 32.0, |ui| first(ui, out)));
                shown(ui, half(1.0));
            }
            _ => { Self::alone(ui, ctx, id, room, |ui| kit::column(ui, 32.0, |ui| first(ui, out))); }
        }
    }

    /// One column in `room`: a phone's from the top, else in its middle; what does not fit scrolls.
    fn alone(ui: &mut Ui, ctx: &Ctx, id: &str, room: Rect, add: impl FnOnce(&mut Ui)) {
        let framed = |ui: &mut Ui| egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), bottom: 8, ..Margin::ZERO }).show(ui, add);
        if ctx.phone { return kit::place(ui, room, Align::Min, |ui| kit::scroll(ui, id, |ui| { framed(ui); })).0 }
        let w = room.width().min(600.0);
        // The scroll's bar beside it.
        let column = Rect::from_min_size(pos2(room.center().x - w / 2.0, room.top()), vec2(w + kit::bar_room() as f32, room.height()));
        kit::place(ui, column, Align::Min, |ui| kit::middle(ui, (id, "middle"), |ui| kit::scroll_upto(ui, id, room.height().max(0.0), |ui| { framed(ui); })));
    }

    /// What is trained as it will be shown: a case after the other, at the pace chosen where there is one, its name under it,
    /// or the state of a step.
    fn preview(&self, ui: &mut Ui, ctx: &Ctx, room: Rect, ids: &[String]) {
        let side = room.width().min(room.height() - 48.0).min(460.0);
        let at = Rect::from_center_size(room.center() - vec2(0.0, 20.0), vec2(side, side));
        if matches!(self.acts(ctx), Kind::Steps | Kind::Blind) {
            let Some(picture) = self.turned(ctx, 3, self.scramble.clone()) else { return };
            crate::swap::swap(ui, "preview", &self.scramble, None, |ui| kit::place(ui, at, Align::Center, |ui| picture(ui, at.size())));
            return;
        }
        // None two times in a row, each for as long as it will be. By the clock: at rest, the page's own time does not move.
        let turn = if self.acts(ctx) == Kind::Recognition && Self::seconds(ctx) > 0 { Self::seconds(ctx) as f32 + Self::pause(ctx).as_secs_f32() } else { 4.0 };
        let gone = (qbix_core::clock::now() - self.shown_at).as_secs_f32();
        let Some(c) = ids.get((gone / turn) as usize * 7 % ids.len().max(1)).and_then(|id| catalog().case(id)) else { return };
        let shown = Self::shown(ctx);
        crate::swap::swap(ui, "preview", (&c.id, shown.solid, shown.hints), None, |ui| {
            let cube = kit::place(ui, at, Align::Center, |ui| kit::middle(ui, "preview-case", |ui| diagram::case_in(ui, c, at.size(), shown).rect)).0;
            crate::press::label_at(ui.painter(), pos2(at.center().x, cube.bottom() + 28.0), egui::Align2::CENTER_CENTER, c.said(), 18.0, 600, ink2());
        });
        ui.ctx().request_repaint_after(Duration::from_secs_f32(turn - gone % turn + 0.02));
    }

    /// Cases: what the round draws from, its order, its options; started, a case at a time.
    fn cases_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let choice = self.choice(ctx);
        let (pool, learned, recommended) = (&*choice.pool, &choice.given.learned, &choice.given.recommended);
        let start = if pool.is_empty() { (t("Choose cases first"), false, Msg::Begin) } else { (tf("Train {0}", &[&qbix_core::i18n::plural(pool.len(), "{0} case", "{0} cases")]), true, Msg::Begin) };
        Self::config(ui, ctx, "cases", out, Some(start), Some(Beside::Shown(Box::new(|ui, room| self.preview(ui, ctx, room, pool)))), |ui, out| {
            let (is_learned, is_recommended) = (!pool.is_empty() && pool == learned, !pool.is_empty() && pool == recommended);
            let what = if pool.is_empty() { t("None chosen") } else if is_learned { tf("{0} · learned", &[&qbix_core::i18n::plural(pool.len(), "{0} case", "{0} cases")]) } else if is_recommended { tf("{0} · recommended", &[&qbix_core::i18n::plural(pool.len(), "{0} case", "{0} cases")]) } else { qbix_core::i18n::plural(pool.len(), "{0} case", "{0} cases") };
            if kit::pick(ui, t("Cases"), what) { out.push(Msg::Drawer(Some(Pane::Choose))) }
            self.order_and_auf(ui, ctx, out);
        });
    }

    /// The order the cases come in, what each try gives, and how cases are drawn.
    fn order_and_auf(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let order = ctx.store.settings.order();
        kit::sec(ui, t("Draw order"), None, |ui| {
            let orders = [("random", "Random"), ("least", "Least practised first"), ("slowest", "Slowest first"), ("due", "Due for review")];
            let items: Vec<(String, bool)> = orders.iter().map(|&(id, label)| (t(label), order == id || (id == "random" && !["least", "slowest", "due"].contains(&order)))).collect();
            if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Order(orders[i].0.into())) }
        });
        kit::sec(ui, t("Each try"), None, |ui| {
            let (setup, solution) = (Self::setup_shown(ctx), Self::solution_shown(ctx));
            let flip = |key: &'static str, on: bool| Msg::Set(key, if on { "off" } else { "on" }.into());
            let options = [("Setup", setup, flip("training.setup", setup)), ("Random AUF", ctx.store.settings.pref("training.auf") != Some("off"), Msg::RandomAuf), ("Solution", solution, flip("training.solution", solution))];
            if let Some(i) = kit::pills(ui, &options.each_ref().map(|o| (t(o.0), o.1))) { out.push(options[i].2.clone()) }
        });
        Self::view_settings(ui, ctx, out);
    }

    /// Review: the cases due today, how many of each set, the largest first; started, each one as in Cases.
    fn review_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let due = self.round(ctx);
        if due.is_empty() {
            let learned = !self.choice(ctx).given.learned.is_empty();
            let (title, sub) = if learned { (t("Nothing to review today"), t("Every learned case is fresh. Come back tomorrow.")) } else { (t("Nothing to review today"), t("The cases you learned come back here when they are due, sooner when they go badly.")) };
            let room = ui.available_rect_before_wrap();
            Self::config(ui, ctx, "review-none", out, Some((t("Choose cases"), true, Msg::Kind(Kind::Cases))), None, |_, _| {});
            kit::place(ui, room, Align::Min, |ui| kit::middle(ui, "review-none", |ui| kit::empty(ui, title, sub)));
            return;
        }
        let start = (tf("Review {0}", &[&qbix_core::i18n::plural(due.len(), "{0} case", "{0} cases")]), true, Msg::Begin);
        Self::config(ui, ctx, "review", out, Some(start), Some(Beside::Shown(Box::new(|ui, room| self.preview(ui, ctx, room, &due)))), |ui, _| {
            let by_set = Self::by_set(due.iter().filter_map(|id| catalog().case(id)));
            let top = by_set.first().map_or(1, |x| x.1) as f32;
            kit::sec(ui, t("Cases"), None, |ui| kit::column(ui, 8.0, |ui| for (set, n) in by_set { kit::share(ui, ("due", &set), t(&set), n.to_string(), n as f32 / top, 16.0) }));
        });
    }

    /// Recognition's pace: how long each case shows, and its answer after it.
    fn pace(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let seconds = Self::seconds(ctx);
        kit::column(ui, 16.0, |ui| {
            let text = if seconds == 0 { t("No limit") } else { format!("{seconds} s") };
            if let Some(s) = kit::slider(ui, t("Time per case"), text, seconds as f32, 0.0..=20.0, 1.0) { out.push(Msg::Seconds(s as u32)) }
            // Without a limit, the next case waits to be asked for.
            fold(ui, "pause", seconds > 0, |ui| {
                if seconds == 0 { return }
                let pause = Self::pause(ctx).as_secs_f32();
                if let Some(s) = kit::slider(ui, t("Time between cases"), format!("{pause:.1} s"), pause, 0.0..=10.0, 0.5) { out.push(Msg::Set("training.pause", s.to_string())) }
            });
        });
    }

    /// Recognition: the time each case is shown, the cases; started, flash cards.
    fn recognition_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let choice = self.choice(ctx);
        let pool = &*choice.pool;
        let start = if pool.is_empty() { (t("Choose cases first"), false, Msg::Begin) } else { (t("Start"), true, Msg::Begin) };
        Self::config(ui, ctx, "recognition", out, Some(start), Some(Beside::Shown(Box::new(|ui, room| self.preview(ui, ctx, room, pool)))), |ui, out| {
            if kit::pick(ui, t("Cases"), qbix_core::i18n::plural(pool.len(), "{0} case", "{0} cases")) { out.push(Msg::Drawer(Some(Pane::Choose))) }
            Self::pace(ui, ctx, out);
            Self::view_settings(ui, ctx, out);
        });
    }

    /// Steps: the step and its exact number of moves; started, a state at a time.
    fn steps_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        Self::config(ui, ctx, "steps", out, Some((t("Start"), true, Msg::Begin)), Some(Beside::Shown(Box::new(|ui, room| self.preview(ui, ctx, room, &[])))), |ui, out| self.step_choice(ui, ctx, out));
    }

    /// The step trained, by method, and its number of moves.
    fn step_choice(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        self.step_list(ui, ctx, out);
        let (spec, n) = self.target(ctx);
        fold(ui, "moves", spec.moves, |ui| {
            if spec.moves.is_empty() { return }
            kit::sec(ui, t("Exact number of moves"), None, |ui| {
                let items: Vec<(String, bool)> = spec.moves.iter().map(|m| (m.to_string(), *m == n)).collect();
                if let Some(i) = kit::segments_of(ui, &items, true) { out.push(Msg::Moves(spec.moves[i])) }
            });
        });
    }

    /// The steps, a line of them a method.
    fn step_list(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (spec, _) = self.target(ctx);
        kit::sec(ui, t("Step"), None, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for method in ["CFOP", "ZZ", "Roux", "Petrus"] {
                let specs: Vec<&steps::Spec> = steps::specs().iter().filter(|s| s.method == method).collect();
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.allocate_ui(vec2(52.0, if kit::touched(ui) { 38.0 } else { 32.0 }), |ui| {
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
    }

    /// Blind: a scramble's cube, the lettering; started, scrambles to memorise and their memo.
    fn blind_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let room = ui.available_rect_before_wrap();
        Self::config(ui, ctx, "blind", out, Some((t("Start"), true, Msg::Begin)), None, |_, _| {});
        // The cube and what the letters are, in the middle of the page.
        let (w, lines) = (room.width().min(600.0), 68.0);
        let side = (w * 0.78).min(room.height() - lines - 64.0).min(420.0);
        let top = room.center().y - (side + 28.0 + lines) / 2.0;
        if side > 80.0 && let Some(picture) = self.turned(ctx, 3, self.scramble.clone()) {
            let at = Rect::from_min_size(pos2(room.center().x - side / 2.0, top), vec2(side, side));
            crate::swap::swap(ui, "preview", &self.scramble, None, |ui| kit::place(ui, at, Align::Center, |ui| picture(ui, at.size())));
        }
        let at = Rect::from_min_size(pos2(room.center().x - w / 2.0, top + side.max(0.0) + 28.0), vec2(w, lines));
        kit::place(ui, at, Align::Min, |ui| kit::stats(ui, vec![(t("Lettering"), "Speffz".into()), (t("Edge buffer"), "UF".into()), (t("Corner buffer"), "UFR".into())]));
    }

    /// A case to solve: its setup at the top, its cube without its colours until it is told (from the start while it is
    /// learned `alone`, or without its setup), then its name and its algorithm.
    fn case_stage(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>, alone: bool) {
        let Some(c) = self.current.as_deref().and_then(|id| catalog().case(id)) else {
            let (title, sub) = if self.acts(ctx) == Kind::Review { (t("Nothing to review today"), t("The cases you learned come back here when they are due, sooner when they go badly.")) } else { (t("Choose your cases"), t("Train the cases you learned, whole sets, or those you are slowest at.")) };
            return kit::middle(ui, "no-case", |ui| kit::empty(ui, title, sub));
        };
        let (told, setup) = (self.is_told(ctx, alone), Self::setup_shown(ctx));
        // Turned by the random AUF as its moves would have it.
        let shown = diagram::Shown { untold: !told && setup, ..Self::shown(ctx) };
        let mut own = vec![];
        if !alone && !Self::solution_shown(ctx) { own.push(((icon::EYE, if self.revealed { "Hide case" } else { "Reveal case" }), Msg::Reveal)) }
        self.stage(ui, ctx, out, Shows {
            moves: setup.then(|| self.scramble.clone()),
            picture: Some(Box::new(move |ui: &mut Ui, room: egui::Vec2| { diagram::scrambled(ui, c, &self.scramble, room, shown); })),
            key: egui::util::hash((&self.scramble, shown)),
            name: if told { c.said() } else { String::new() },
            lines: if told { vec![(String::new(), self.alg_told(ctx, c))] } else { vec![] },
            room: 2,
            time: None,
            own,
            next: self.goes_on_to(ctx, "Next case"),
            hint: kit::pad_hint(ui, Phase::Idle),
        });
    }

    /// The button that goes on to the next one, or to the end after the last.
    fn goes_on_to(&self, ctx: &Ctx, next: &'static str) -> (crate::board::Tool<'static>, Msg) { (if self.goes_on() && self.last_one(ctx) { (icon::CHECK, "Finish") } else { (icon::NEXT, next) }, Msg::Next) }

    /// A case's algorithm as it stands, turned by its AUF: that turn undone first.
    fn alg_told(&self, ctx: &Ctx, c: &Case) -> String {
        let alg = Self::alg_of(ctx, c);
        if self.auf.is_empty() { return alg }
        // On a last layer, a first turn of the whole cube about U is a turn of the top: one turn shown.
        let ll = matches!(c.stage.as_str(), "OLL" | "PLL" | "COLL" | "ZBLL" | "OLLCP" | "ELL" | "CLL" | "Parity");
        match qbix_core::alg::lead_auf(&alg, &self.auf, ll) { (lead, rest) if lead.is_empty() => rest, (lead, rest) => format!("({lead}) {rest}") }
    }

    /// A step to solve: its scramble, the state on a cube turned by a drag, its shortest solutions on demand.
    fn steps_zen(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let own = if steps::has_solutions(self.target(ctx).0) { vec![((icon::EYE, if self.revealed { "Hide" } else { "Solutions" }), Msg::Reveal)] } else { vec![] };
        let (next, hint) = (self.goes_on_to(ctx, "New state"), kit::pad_hint(ui, Phase::Idle));
        self.state_stage(ui, ctx, out, own, next, None, hint);
    }

    /// A state planned in the head (the daily cross + 1, a step): its time counts until it is said found or not.
    fn cross_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let mut own = if steps::has_solutions(self.target(ctx).0) { vec![((icon::EYE, if self.revealed { "Hide" } else { "Show the shortest solutions" }), Msg::Reveal)] } else { vec![] };
        own.push(((icon::CLOSE, "Missed"), Msg::Found(false)));
        self.state_stage(ui, ctx, out, own, ((icon::CHECK, "Found"), Msg::Found(true)), Some(self.count_said()), String::new());
    }

    /// The state of a step: what is asked under it, and its solutions.
    #[allow(clippy::too_many_arguments)]
    fn state_stage(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>, own: Vec<(crate::board::Tool<'static>, Msg)>, next: (crate::board::Tool<'static>, Msg), time: Option<String>, hint: String) {
        let (spec, n) = self.target(ctx);
        let name = if self.module.is_some() { tf("Cross + 1 in {0} moves", &[&n]) } else if spec.moves.is_empty() { t(spec.label) } else { tf("{0} in {1} moves", &[&t(spec.label), &n]) };
        let lines = match &self.solutions {
            _ if !self.answered(ctx) => vec![],
            // As many as leave the cube its room.
            Some(list) => list.iter().take(if crate::board::upright(ctx) || crate::board::low(ctx) { 2 } else { 4 }).map(|(m, _)| (String::new(), steps::held(m))).collect(),
            None => vec![(t("Searching the shortest solutions…"), String::new())],
        };
        self.stage(ui, ctx, out, Shows {
            moves: Some(self.scramble.clone()),
            picture: self.turned(ctx, 3, self.scramble.clone()),
            key: egui::util::hash(&self.scramble),
            name, lines, room: 0, time, own, next, hint,
        });
    }

    /// A cube of `n` once scrambled, turned by a drag; none while its moves are on their way.
    fn turned<'a>(&'a self, _: &Ctx, n: usize, setup: String) -> Option<Picture<'a>> { (!self.scramble.is_empty()).then(|| Box::new(move |ui: &mut Ui, room: egui::Vec2| { diagram::turnable(ui, n, &setup, room); }) as Picture) }

    /// What the time that counts by itself says: how long it has been, or was.
    fn count_said(&self) -> String {
        match self.took {
            Some((ms, _)) => fmt_solve(ms, Penalty::None),
            None if self.scramble.is_empty() || self.waiting => "0.0".into(),
            None => format!("{:.1}", self.now.saturating_duration_since(self.shown_at).as_secs_f32()),
        }
    }

    /// A scramble to memorise: its cube, the time it takes, then its memo.
    fn blind_zen(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let mut lines = vec![];
        if self.revealed && !self.scramble.is_empty() {
            let m = qbix_core::bld::memo(&self.scramble);
            for (name, part) in [("Edges", &m.edges), ("Corners", &m.corners)] { lines.push((t(name), qbix_core::bld::pairs(&part.targets).join(" "))) }
            // What is not in the letters, when there is some.
            for (name, part) in [("Edges flipped in place", &m.edges), ("Corners twisted in place", &m.corners)] { if !part.turned.is_empty() { lines.push((t(name), part.turned.iter().collect())) } }
            if m.edges.parity || m.corners.parity { lines.push((t("Parity"), t("Yes"))) }
        }
        let mut cube = qbix_core::cube::Cube::solved(3);
        cube.apply(&self.scramble);
        let setup = format!("{} {}", self.scramble, qbix_core::alg::upright(&cube).unwrap_or_default());
        let hint = t(if kit::touched(ui) { "Tap when memorised" } else { "Any key when memorised" });
        self.stage(ui, ctx, out, Shows {
            moves: Some(self.scramble.clone()),
            picture: self.turned(ctx, 3, setup),
            key: egui::util::hash(&self.scramble),
            name: String::new(), lines, room: 2,
            time: Some(self.count_said()),
            own: vec![((icon::EYE, if self.revealed { "Hide memo" } else { "Reveal memo" }), Msg::Reveal)],
            next: ((icon::NEXT, "Next scramble"), Msg::Next),
            hint,
        });
    }

    /// After a try, a press brings the next case instead of starting a time: what the pad says and lights.
    pub fn goes_on(&self) -> bool { self.timer.phase == Phase::Stopped && self.revealed }

    /// Whether the try just made was the last one asked: what comes next is the end.
    fn last_one(&self, ctx: &Ctx) -> bool { self.ended || self.reached(ctx) }

    fn alg_of(ctx: &Ctx, c: &Case) -> String { ctx.store.learned.get(&c.id).and_then(|v| v.first().map(|a| qbix_core::alg::triggers(a))).or_else(|| c.algorithms.first().map(|x| x.display())).unwrap_or_default() }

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
        let sub = match pane {
            Pane::Sets(_) | Pane::Daily => None,
            // Those of a review are due, not chosen.
            Pane::ByCase if self.acts(ctx) == Kind::Review => Some(qbix_core::i18n::plural(self.round(ctx).len(), "{0} case", "{0} cases")),
            _ => Some(qbix_core::i18n::plural(self.choice(ctx).pool.len(), "{0} case chosen", "{0} cases chosen")),
        };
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
                Self::list(ui, "sets", |ui| {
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

    /// What a pane lists, as wide as what stands over it: its bar shows in the pane's margin.
    fn list<R>(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
        let mut room = kit::rest(ui);
        room.max.x += kit::bar_room() as f32;
        kit::place(ui, room, Align::Min, |ui| kit::scroll(ui, id, |ui| egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), ..Margin::ZERO }).show(ui, add).inner)).0
    }

    /// The cases to train, chosen by set: of each set its learned cases only, or all of them; or at once every learned
    /// case, or the slowest.
    fn choose_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let choice = self.choice(ctx);
        let (pool, learned, recommended) = (&*choice.pool, &choice.given.learned, &choice.given.recommended);
        let only_learned = Self::only_learned(ctx);
        let same = |b: &[String]| !b.is_empty() && pool.len() == b.len() && b.iter().all(|x| choice.has(x));
        kit::with_foot(
            ui,
            "choose-clear",
            16.0,
            out,
            |ui, out| if kit::button(Look::Soft, None, t("Clear the choice"), false).width(W::Fill).enabled(!pool.is_empty()).show(ui).clicked() { out.push(Msg::Pool(vec![])) },
            |ui, out| {
                let whole = |ui: &mut Ui, out: &mut Vec<Msg>| kit::column(ui, 8.0, |ui| {
                    let items = [(t("Learned"), only_learned), (t("All cases"), !only_learned)];
                    if let Some(i) = kit::segments_of(ui, &items, true) { out.push(Msg::Set("training.pick", if i == 0 { "learned" } else { "all" }.into())) }
                    ui.add_space(4.0);
                    if kit::option(ui, t("All learned cases"), qbix_core::i18n::plural(learned.len(), "{0} case", "{0} cases"), same(learned)) && !learned.is_empty() { out.push(Msg::Pool(learned.clone())) }
                    if kit::option(ui, t("Recommended"), if recommended.is_empty() { t("No recommendation yet") } else { t("Your slowest learned cases") }, same(recommended)) && !recommended.is_empty() { out.push(Msg::Pool(recommended.clone())) }
                });
                let rows = |ui: &mut Ui, out: &mut Vec<Msg>| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (heading, sets) in &choice.groups {
                        ui.add_space(18.0);
                        kit::label(ui, heading.as_str());
                        ui.add_space(8.0);
                        ui.spacing_mut().item_spacing.y = 8.0;
                        for &(s, chosen, of) in sets {
                            let (on, partial) = (chosen == of, chosen > 0 && chosen < of);
                            // One line: the set and how many of its cases are chosen, a press taking or leaving
                            // them all; beside it, a button of its own opens them, to choose some.
                            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), egui::Sense::hover());
                            if !ui.is_rect_visible(row) { continue }
                            let (card, open) = (Rect::from_min_max(row.min, pos2(row.right() - 48.0 - 8.0, row.bottom())), Rect::from_min_max(pos2(row.right() - 48.0, row.top()), row.max));
                            let bits = vec![
                                Bit::Text(t(&s.label), 15.0, if on { 600 } else { 500 }, on_chosen(on, ink2())),
                                Bit::Fill,
                                Bit::Text(format!("{chosen}/{of}"), 13.0, 500, if on { acc_mute() } else if partial { acc_ink() } else { ink3() }),
                            ];
                            if press(Look::Chip { on }, bits).padding(14.0, 0.0).id(("set", s.id.as_str())).show_at(ui, card).clicked() { out.push(Msg::ToggleSet(s.id.clone())) }
                            let r = press(Look::Soft, vec![Bit::Icon(icon::CHEVRON_RIGHT, 18.0, ink())]).padding(0.0, 0.0).id(("open-set", s.id.as_str())).show_at(ui, open);
                            if kit::hint(r, t("Choose its cases")).clicked() { out.push(Msg::Drawer(Some(Pane::Set(s.id.as_str())))) }
                        }
                    }
                };
                let way = Some(vec2(if only_learned { -1.0 } else { 1.0 }, 0.0));
                ui.spacing_mut().item_spacing.y = 16.0;
                // In a low window, what stands over the sets would leave them no room: it goes along with them.
                if ui.available_height() < 380.0 {
                    return Self::list(ui, "choose", |ui| {
                        whole(ui, out);
                        crate::swap::swap(ui, "choose", only_learned, way, |ui| rows(ui, out))
                    });
                }
                whole(ui, out);
                crate::swap::swap(ui, "choose", only_learned, way, |ui| Self::list(ui, "choose", |ui| rows(ui, out)));
            },
        );
    }

    /// A set's cases, each chosen or not by a press on its tile; the whole set at once over them.
    fn set_view(&self, ui: &mut Ui, ctx: &Ctx, id: &'static str, out: &mut Vec<Msg>) {
        let choice = self.choice(ctx);
        let only_learned = Self::only_learned(ctx);
        let given = |c: &Case| !only_learned || ctx.store.is_learned(&c.id);
        let (chosen, of) = (catalog().cases_of_set(id).filter(|c| given(c) && choice.has(&c.id)).count(), catalog().cases_of_set(id).filter(|c| given(c)).count());
        // The learned cases alone, or all: as in the choice of the sets, what shows is what is trained.
        ui.spacing_mut().item_spacing.y = 14.0;
        let items = [(t("Learned"), only_learned), (t("All cases"), !only_learned)];
        if let Some(i) = kit::segments_of(ui, &items, true) { out.push(Msg::Set("training.pick", if i == 0 { "learned" } else { "all" }.into())) }
        crate::swap::swap(ui, "set-cases", only_learned, Some(vec2(if only_learned { -1.0 } else { 1.0 }, 0.0)), |ui| if of == 0 { kit::middle(ui, "set-cases", |ui| kit::empty(ui, t("No learned case in this set"), t("Choose among all cases to pick from every one."))) } else { Self::list(ui, "set-cases", |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;
            if kit::option(ui, t("The whole set"), tf("{0} of {1} chosen", &[&chosen, &of]), chosen == of) { out.push(Msg::ToggleSet(id.to_string())) }
            // By group, as the algorithms show them: a case is found by its shape. Every tile as wide as the
            // others, a short group's too: as many a row as fit at 100.
            let groups: Vec<(String, Vec<&Case>)> = catalog().groups(id).into_iter().map(|(g, cs)| (g, cs.into_iter().filter(|c| given(c)).collect::<Vec<_>>())).filter(|(_, cs)| !cs.is_empty()).collect();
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
                            let on = choice.has(&c.id);
                            let size = (w - 24.0).min(120.0);
                            let (rect, _) = ui.allocate_exact_size(vec2(w, 12.0 + size + 8.0 + 24.0 + 10.0), egui::Sense::hover());
                            // Hundreds of them: only those in sight are drawn.
                            if !ui.is_rect_visible(rect) { continue }
                            if press(if on { Look::Tonal } else { Look::Chip { on } }, vec![]).padding(0.0, 0.0).id(("pick-case", c.id.as_str())).show_at(ui, rect).clicked() { out.push(Msg::ToggleCase(c.id.clone())) }
                            let pic = egui::Rect::from_min_size(pos2(rect.center().x - size / 2.0, rect.top() + 12.0), vec2(size, size));
                            diagram::draw_case(ui, pic, c);
                            // A learned case is marked as the algorithms mark it.
                            kit::case_name(ui, &c.id, pos2(rect.center().x, pic.bottom() + 20.0), &c.said(), w, ctx.store.is_learned(&c.id));
                        }
                    });
                });
            }
        }) });
    }

    /// Whether a set adds its learned cases only to those trained.
    fn only_learned(ctx: &Ctx) -> bool { ctx.store.settings.pref("training.pick") != Some("all") }

    fn by_case_view(&self, ui: &mut Ui, ctx: &Ctx) {
        let mut rows: Vec<(&Case, Option<&CaseStats>)> = self.round(ctx).iter().filter_map(|id| catalog().case(id)).map(|c| (c, self.stats.get(&c.id))).collect();
        if rows.is_empty() { return kit::middle(ui, "by-case", |ui| kit::empty(ui, t("No attempt yet"), t("Each case's figures show here once trained."))) }
        rows.sort_by(|a, b| b.1.and_then(|s| s.mean).unwrap_or(f64::MAX).total_cmp(&a.1.and_then(|s| s.mean).unwrap_or(f64::MAX)));
        Self::list(ui, "by-case", |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (c, s) in rows {
                kit::line(c.said()).lead(move |ui| { diagram::case(ui, c, 40.0); }).sub(s.map_or_else(|| t("Not trained yet"), |s| tf("{0} attempts · best {1}", &[&s.count, &fmt_time(s.best)]))).value(fmt_time(s.and_then(|s| s.mean))).show(ui);
            }
        });
    }

    /// What a module of the day asks for.
    fn asks(module: &str) -> &'static str { match module { "learn" => "Two new cases a day", "recog" => "Name the case before the time runs out", "avg" => "Full solves, apart from the timer's", _ => "Plan the cross and a first pair" } }

    /// The daily training: today's parts in their order, what each asks for and how far it is; the start at the foot is the
    /// next one's. What they are is set up in the setup, changed in the settings' pane.
    fn daily_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) { crate::swap::swap(ui, "daily", routine::chosen(&ctx.store).is_empty(), None, |ui| self.day(ui, ctx, out)) }

    fn day(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let store = &ctx.store;
        let chosen = routine::chosen(store);
        if chosen.is_empty() {
            return Self::config(ui, ctx, "daily", out, Some((t("Set up the training"), true, Msg::SetupOpen)), None, |ui, out| kit::sec(ui, t("Choose your modules"), None, |ui| kit::column(ui, 8.0, |ui| {
                for (m, name) in routine::MODULES { if kit::option(ui, t(name), t(Self::asks(m)), false) { out.push(Msg::Module(m.into())) } }
                for m in &store.settings.modules { if kit::option(ui, m.title(), Self::summary(m), false) { out.push(Msg::Module(m.id.clone())) } }
            })));
        }
        let next = routine::next(store);
        let begun = chosen.iter().any(|m| routine::progress(store, m).0 > 0);
        let start = next.as_ref().map(|m| (t(if begun { "Continue" } else { "Start" }), true, Msg::Start(Some(m.clone()))));
        let [yesterday, week, _] = routine::evolution(store);
        let mean = routine::today(store).average().filter(|_| routine::done(store, "avg"));
        let average = chosen.iter().any(|m| m == "avg") && (mean.is_some() || yesterday.is_some() || week.is_some());
        Self::config(ui, ctx, "daily", out, start, None, |ui, out| {
            let keys: Vec<egui::Id> = chosen.iter().map(|m| egui::Id::unique(("part", m))).collect();
            kit::column(ui, 8.0, |ui| shelf(ui, "daily-parts", &keys, |ui, i| if self.part(ui, ctx, &chosen[i], next.as_ref() == Some(&chosen[i])) { out.push(Msg::Start(Some(chosen[i].clone()))) }));
            if average { kit::sec(ui, tf("Ao{0} of the day", &[&routine::avg_n(store)]), None, |ui| kit::stats(ui, vec![(t("Today"), fmt_time(mean)), (t("Yesterday"), fmt_time(yesterday)), (t("Last 7 days"), fmt_time(week))])) }
        });
    }

    /// A part of today's training: what it is and asks for today, how far it is; the `next` one has the page's colour. Pressed,
    /// it starts.
    fn part(&self, ui: &mut Ui, ctx: &Ctx, m: &str, next: bool) -> bool {
        let store = &ctx.store;
        let own = modules::find(store, m);
        let (n, of) = routine::progress(store, m);
        let done = n >= of;
        let (minutes, goal) = routine::recog_goal(store);
        let detail = match m {
            "learn" => {
                let set = routine::today(store).learn_cases.first().and_then(|c| catalog().case(c)).filter(|c| n > 0 || c.puzzle() == Self::puzzle(ctx)).map(|c| c.set.clone()).or_else(|| routine::learn_set(store, &Self::puzzle(ctx)));
                format!("{}{}", t("Two new cases"), set.and_then(|s| catalog().set(&s)).map_or_else(String::new, |s| format!(" · {}", t(&s.label))))
            }
            "recog" => format!("{} · {}", if minutes { format!("{goal} min") } else { qbix_core::i18n::plural(goal as usize, "{0} case", "{0} cases") }, if routine::recog_sets(store).is_empty() { t("cases you learned") } else { routine::recog_sets(store).iter().filter_map(|s| catalog().set(s)).map(|s| t(&s.label)).collect::<Vec<_>>().join(", ") }),
            "avg" => format!("Ao{} · {}", routine::avg_n(store), t("full solves")),
            _ if let Some(own) = &own => Self::summary(own),
            _ => tf("{0} states in {1} moves", &[&routine::cross_count(store), &routine::cross_moves(store)]),
        };
        let count = if (m == "recog" && minutes) || own.as_ref().is_some_and(|m| m.minutes) { format!("{} / {} min", n / 60, of / 60) } else { format!("{n} / {of}") };
        let glyph = match m { _ if done => icon::CHECK, "learn" => icon::PLUS, "recog" => icon::EYE, "avg" => icon::TIMER, _ => own.as_ref().map_or(icon::TARGET, Self::glyph) };
        let lines = Bit::Lines(vec![(routine::name(store, m), 17.0, 600, if next { on_acc() } else if done { ink3() } else { ink() }), (detail, 13.0, 400, if next { acc_mute() } else { ink3() })], 2.0);
        let mark = if next { on_acc() } else if done { ok() } else { acc_ink() };
        let bits = vec![Bit::Icon(glyph, 20.0, mark), lines, Bit::Fill, Bit::Text(count, 15.0, 600, if next { on_acc() } else { ink3() })];
        press(Look::Chip { on: next }, bits).width(W::Fill).height(72.0).padding(20.0, 0.0).spacing(16.0).id(("part", m)).show(ui).clicked()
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
        Self::list(ui, "daily-settings", |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            if kit::pick(ui, t("Plan"), plan_label) { out.push(Msg::SetupOpen) }
            ui.add_space(16.0);
            for (m, name) in routine::MODULES {
                let on = chosen.iter().any(|x| x == m);
                if kit::option(ui, t(name), t(Self::asks(m)), on) { out.push(Msg::Module(m.into())) }
                fold(ui, ("daily-options", m), on, |ui| {
                    match m {
                        _ if !on => {}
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
                    if on { ui.add_space(4.0) }
                });
            }
            // The modules made here, then those that come with the app.
            ui.add_space(8.0);
            kit::label(ui, t("Modules"));
            for m in store.settings.modules.iter().cloned().chain(modules::ready(&Self::puzzle(ctx)).into_iter().map(|r| r.0)) {
                if kit::option(ui, m.title(), Self::summary(&m), chosen.contains(&m.id)) { out.push(Msg::Module(m.id)) }
            }
        });
    }

    /// The solves of the module just run as they are now: one deleted is out, a penalty counts.
    fn solved(&self, ctx: &Ctx) -> Vec<training::RecogTry> { self.solves.iter().filter_map(|id| ctx.store.get(*id)).filter_map(|s| Some((s.case_id.map_or_else(String::new, |c| c.to_string()), s.value()? as u64, false))).collect() }

    /// The modules of a training, how far it is among them, and what each came to.
    fn course_list(ui: &mut Ui, c: &Course) {
        let s = c.spent.as_secs();
        kit::sec(ui, format!("{} · {}:{:02}", tf("{0} of {1}", &[&(c.at + 1).min(c.modules.len()), &c.modules.len()]), s / 60, s % 60), None, |ui| kit::rows(ui, |ui| for (i, m) in c.modules.iter().enumerate() {
            // A narrow column has its name and what it came to.
            let line = if ui.available_width() < 260.0 { kit::line(m.title()) } else { kit::line(m.title()).sub(Self::summary(m)) };
            match c.told.get(i) {
                Some(Some(told)) => line.value(told.clone()).right(|ui| { kit::icon_label(ui, icon::CHECK, 16.0, ok()); }).show(ui),
                Some(None) => line.value(t("Passed")).show(ui),
                None => line.show(ui),
            };
        }));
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

    /// What a module trains, as an icon.
    fn glyph(m: &Module) -> char { match m.kind.as_str() { "recognition" => icon::EYE, "steps" => icon::TARGET, "blind" => icon::LAYERS, _ => icon::TIMER } }

    /// The trainings made here, then the modules: those made here and those that come with the app, each started by a
    /// press; beside it, a button of its own opens its settings (a copy of a module that came with the app).
    fn modules_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (own, trainings) = (&ctx.store.settings.modules, &ctx.store.settings.trainings);
        let card = |ui: &mut Ui, out: &mut Vec<Msg>, id: &str, glyph: char, name: String, about: String, edit: &str, (start, change): (Msg, Msg)| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let lines = Bit::Lines(vec![(name, 15.0, 600, ink()), (about, 13.0, 400, ink3())], 2.0);
                if press(Look::Chip { on: false }, vec![Bit::Icon(glyph, 18.0, acc_ink()), lines, Bit::Fill]).width(W::Fixed(ui.available_width() - 52.0)).height(None).padding(14.0, 12.0).id(("module", id)).show(ui).clicked() { out.push(start) }
                let r = press(Look::Soft, vec![Bit::Icon(icon::PENCIL, 16.0, ink2())]).width(W::Fixed(44.0)).height(44.0).padding(0.0, 0.0).id(("module-edit", id)).show(ui);
                if kit::hint(r, t(edit)).clicked() { out.push(change) }
            });
        };
        let row = move |ui: &mut Ui, out: &mut Vec<Msg>, m: &Module, about: String| card(ui, out, &m.id, Self::glyph(m), m.title(), about, if m.id.starts_with("ready:") { "Make it mine" } else { "Edit" }, (Msg::Start(Some(m.id.clone())), Msg::ModuleEdit(Some(m.id.clone()))));
        let ready = Beside::Listed(Box::new(move |ui, out| kit::sec(ui, t("Ready to go"), None, |ui| kit::column(ui, 8.0, |ui| for (m, about) in modules::ready(&Self::puzzle(ctx)) { row(ui, out, &m, t(about)) }))));
        Self::config(ui, ctx, "modules", out, Some((t("Create a module"), true, Msg::ModuleEdit(None))), Some(ready), |ui, out| {
            kit::sec(ui, t("My trainings"), None, |ui| {
                kit::column(ui, 8.0, |ui| {
                    if trainings.is_empty() { kit::small(ui, t("Several modules in one go, one after the other, in the order you want.")); }
                    for x in trainings {
                        let parts = x.parts(&ctx.store);
                        let about = format!("{} · {}", qbix_core::i18n::plural(parts.len(), "{0} module", "{0} modules"), parts.iter().map(Module::title).collect::<Vec<_>>().join(", "));
                        card(ui, out, &x.id, icon::LIST, x.name.clone(), about, "Edit", (Msg::Run(x.id.clone()), Msg::TrainingEdit(Some(x.id.clone()))));
                    }
                    if kit::button(Look::Soft, Some(icon::PLUS), t("Create a training"), false).width(W::Fill).height(48.0).show(ui).clicked() { out.push(Msg::TrainingEdit(None)) }
                });
            });
            kit::sec(ui, t("My modules"), None, |ui| {
                if own.is_empty() { kit::small(ui, t("Yours will be here: made from nothing, or from one of those below.")); }
                kit::column(ui, 8.0, |ui| for m in own { row(ui, out, m, Self::summary(m)) });
            });
        });
    }

    /// What tells a training's modules apart whatever their order: which it is, and which time it comes.
    fn part_keys(d: &Training) -> Vec<egui::Id> { d.modules.iter().enumerate().map(|(i, m)| egui::Id::unique(("training-part", m, d.modules[..i].iter().filter(|x| *x == m).count()))).collect() }

    /// A training being made or changed: its name, its modules in their order, and those it can take, one made on the spot
    /// among them.
    fn training_editor(&self, ui: &mut Ui, ctx: &Ctx, d: &Training, out: &mut Vec<Msg>) {
        let kept = ctx.store.settings.trainings.iter().any(|x| x.id == d.id);
        let save = if d.modules.is_empty() { (t("Add a module first"), false, Msg::TrainingSave) } else { (t("Save"), true, Msg::TrainingSave) };
        let change = |out: &mut Vec<Msg>, f: &dyn Fn(&mut Training)| {
            let mut new = d.clone();
            f(&mut new);
            out.push(Msg::TrainingDraft(Box::new(new)));
        };
        let add = Beside::Listed(Box::new(move |ui, out| {
            kit::sec(ui, t("Add a module"), None, |ui| {
                kit::column(ui, 8.0, |ui| {
                    if kit::button(Look::Soft, Some(icon::PLUS), t("Create a module"), false).width(W::Fill).height(48.0).show(ui).clicked() { out.push(Msg::ModuleEdit(None)) }
                    for m in ctx.store.settings.modules.iter().cloned().chain(modules::ready(&Self::puzzle(ctx)).into_iter().map(|r| r.0)) {
                        let lines = Bit::Lines(vec![(m.title(), 15.0, 500, ink()), (Self::summary(&m), 13.0, 400, ink3())], 2.0);
                        if press(Look::Chip { on: false }, vec![Bit::Icon(Self::glyph(&m), 18.0, acc_ink()), lines, Bit::Fill, Bit::Icon(icon::PLUS, 16.0, ink3())]).width(W::Fill).height(None).padding(14.0, 12.0).id(("training-add", m.id.as_str())).show(ui).clicked() { change(out, &|d| d.modules.push(m.id.clone())) }
                    }
                });
            });
            if kept && kit::button(Look::Danger, Some(icon::TRASH), t("Delete this training"), false).width(W::Fill).show(ui).clicked() { out.push(Msg::TrainingDelete(d.id.clone())) }
        }));
        Self::config(ui, ctx, "training-editor", out, Some(save), Some(add), |ui, out| {
            kit::sec(ui, t("Name"), None, |ui| {
                let mut name = d.name.clone();
                if kit::field(ui, &t("Training"), &mut name).changed() { change(out, &|d| d.name = name.chars().take(40).collect()) }
            });
            fold(ui, "training-parts", d.modules.is_empty(), |ui| if !d.modules.is_empty() {
                kit::sec(ui, t("Its modules, in this order"), None, |ui| {
                    kit::rows(ui, |ui| shelf(ui, "training-parts", &Self::part_keys(d), |ui, i| {
                        let Some(m) = modules::find(&ctx.store, &d.modules[i]) else { return };
                        let tool = |ui: &mut Ui, glyph: char, tip: &str, on: bool| {
                            let r = press(Look::Soft, vec![Bit::Icon(glyph, 16.0, if on { ink2() } else { fade(ink3(), 0.4) })]).width(W::Fixed(40.0)).height(40.0).padding(0.0, 0.0).enabled(on).id(("training-part", tip, i)).show(ui);
                            kit::hint(r, t(tip)).clicked()
                        };
                        let (mut up, mut gone) = (false, false);
                        kit::line(format!("{}. {}", i + 1, m.title())).sub(Self::summary(&m)).right(|ui| {
                            up = tool(ui, icon::CHEVRON_UP, "Move up", i > 0);
                            gone = tool(ui, icon::CLOSE, "Remove", true);
                        }).show(ui);
                        if up { change(out, &|d| d.modules.swap(i - 1, i)) }
                        if gone { change(out, &|d| { d.modules.remove(i); }) }
                    }));
                });
            });
        });
    }

    /// A module's settings, all of them: its name, what it trains and on what, how it goes, what ends it, and whether
    /// it is part of the daily training.
    fn editor_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(m) = &ctx.store.settings.module else { return };
        let pools = self.pools(ctx, m);
        let of = &pools[FROM.iter().position(|f| f.0 == m.from).unwrap_or(0)];
        let empty = m.has_cases() && m.from == "picked" && of.is_empty();
        let save = if empty { (t("Choose cases first"), false, Msg::ModuleSave) } else { (t("Save"), true, Msg::ModuleSave) };
        let change = |out: &mut Vec<Msg>, f: &dyn Fn(&mut Module)| {
            let mut new = m.clone();
            f(&mut new);
            out.push(Msg::ModuleDraft(Box::new(new)));
        };
        // How it goes, and what ends it.
        let how = Beside::Listed(Box::new(move |ui, out| {
            fold(ui, "module-kind", m.kind.as_str(), |ui| match m.kind.as_str() {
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
            });
            kit::sec(ui, t("What ends it"), None, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                let items = [(t("Tries"), m.goal > 0 && !m.minutes), (t("Minutes"), m.goal > 0 && m.minutes), (t("No end"), m.goal == 0)];
                if let Some(i) = kit::segments_of(ui, &items, true) { change(out, &|m| (m.goal, m.minutes) = [(20, false), (5, true), (0, false)][i]) }
                fold(ui, "module-goal", m.goal > 0, |ui| {
                    if m.goal == 0 { return }
                    let text = if m.minutes { format!("{} min", m.goal) } else { qbix_core::i18n::plural(m.goal as usize, "{0} try", "{0} tries") };
                    if let Some(v) = kit::slider(ui, t("How much"), text, m.goal as f32, 1.0..=if m.minutes { 60.0 } else { 100.0 }, 1.0) { change(out, &|m| m.goal = v as u32) }
                });
            });
            let daily = routine::in_daily(&ctx.store, &m.id);
            if kit::option(ui, t("In the daily training"), t("One of the parts of each day"), daily) { out.push(Msg::Module(m.id.clone())) }
            if modules::exists(&ctx.store, &m.id) && kit::button(Look::Danger, Some(icon::TRASH), t("Delete this module"), false).width(W::Fill).show(ui).clicked() { out.push(Msg::ModuleDelete(m.id.clone())) }
        }));
        Self::config(ui, ctx, "module-editor", out, Some(save), Some(how), |ui, out| {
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
            fold(ui, "module-cases", m.has_cases(), |ui| {
                if !m.has_cases() { return }
                kit::sec(ui, t("Cases"), None, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    let items: Vec<(String, bool)> = FROM.iter().map(|f| (t(f.1), f.0 == m.from)).collect();
                    if let Some(i) = kit::pills(ui, &items) { change(out, &|m| m.from = FROM[i].0.into()) }
                    let n = qbix_core::i18n::plural(of.len(), "{0} case", "{0} cases");
                    fold(ui, "module-from", m.from == "picked", |ui| if m.from != "picked" { kit::small(ui, tf("{0} now", &[&n])); } else if kit::pick(ui, t("Choose cases"), n) { out.push(Msg::Drawer(Some(Pane::Choose))) });
                });
            });
        });
    }

    /// The session just made, the last one kept, beside those before; nothing when it is no recognition (`kept`).
    fn compared(&self, ctx: &Ctx, tries: &[training::RecogTry], r: &training::Recognition, kept: bool) -> std::rc::Rc<Compared> {
        if !kept { return Default::default() }
        self.compared.get(ctx, tries.len(), || {
            let mut before = ctx.store.recognition.iter();
            before.next_back();
            Compared {
                changes: training::recog_changes(before, tries).into_iter().filter_map(|(id, by)| Some((catalog().case(id)?.id.as_str(), by))).collect(),
                sessions: training::recog_curve(ctx.store.recognition.iter(), |c| r.groups.iter().any(|g| g.0 == c.set)),
            }
        })
    }

    /// Recognition as it goes over the sessions, whenever it is asked: the mean of each, then the groups and the cases
    /// to improve by their last tries.
    fn recog_progress(&self, ui: &mut Ui, ctx: &Ctx) {
        let puzzle = Self::puzzle(ctx);
        let progress = self.progress.get(ctx, puzzle.clone(), || {
            let r = training::recognition(&training::recog_now(ctx.store.recognition.iter(), &puzzle))?;
            Some((r, Compared { changes: vec![], sessions: training::recog_curve(ctx.store.recognition.iter(), |c| c.puzzle() == puzzle) }))
        });
        let Some((r, by)) = &*progress else {
            return kit::middle(ui, "recog-progress", |ui| kit::empty(ui, t("No attempt yet"), t("Each case's figures show here once trained.")));
        };
        kit::scroll(ui, "recog-progress", |ui| {
            egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), ..Margin::ZERO }).show(ui, |ui| kit::column(ui, 28.0, |ui| {
                kit::stats(ui, vec![(t("Mean"), fmt_time(Some(r.mean))), (t("Median"), fmt_time(Some(r.median))), (t("Best"), fmt_time(Some(r.best)))]);
                Self::recog_curve(ui, &by.sessions, &by.changes, 120.0);
                Self::groups_list(ui, r, &by.changes);
                if !r.slow.is_empty() { Self::slow_list(ui, r, &by.changes) }
            }));
        });
    }

    /// The mean of these changes (ms) in words, and whether it is for the better; none without one.
    fn change(list: impl Iterator<Item = f64>) -> Option<(String, bool)> {
        let d = qbix_core::time::mean(&list.map(Some).collect::<Vec<_>>())?;
        Some((tf(if d <= 0.0 { "{0} s faster than before" } else { "{0} s slower than before" }, &[&fmt_time(Some(d.abs()))]), d <= 0.0))
    }

    /// The mean of these changes (ms) as a figure, and its colour; none without one.
    fn gain(list: impl Iterator<Item = f64>) -> Option<(String, fn() -> Color)> {
        let (by, order) = qbix_core::time::change(qbix_core::time::mean(&list.map(Some).collect::<Vec<_>>())?, 0.0);
        Some((by, kit::change_colour(order)))
    }

    /// The changes of a group's cases.
    fn of_group<'a>(changes: &'a [(&str, f64)], &(set, group, ..): &'a Group) -> impl Iterator<Item = f64> + 'a {
        changes.iter().filter(move |x| catalog().case(x.0).is_some_and(|c| c.set == set && c.group == group)).map(|x| x.1)
    }

    /// A group's name, after its set's where they are of several.
    fn group_name(r: &training::Recognition, &(set, group, ..): &Group) -> String {
        if r.groups.iter().all(|g| g.0 == set) { t(group) } else { format!("{} · {}", catalog().set(set).map_or_else(String::new, |s| t(&s.label)), t(group)) }
    }

    /// The sessions' means one after the other, and how this one goes against those before; nothing at a first one.
    fn recog_curve(ui: &mut Ui, means: &[Option<f64>], changes: &[(&str, f64)], height: f32) {
        let change = Self::change(changes.iter().map(|x| x.1));
        if means.len() < 2 && change.is_none() { return }
        let mut aside = |ui: &mut Ui| if let Some((text, better)) = &change { tx1(ui, text.clone(), 13.0, 600, if *better { ok() } else { bad() }); };
        kit::sec(ui, t("Progress"), Some(&mut aside), |ui| if means.len() > 1 { crate::charts::trend(ui, &crate::charts::Trend::of(means, means), true, height, |i| fmt_time(means[i])) });
    }

    /// The groups from the fastest to the slowest, each a bar as long as its mean, its name in it; those slower than the
    /// mean of all have the colour whole. As tall as `tall` lets them all be seen
    /// (0: as they come); under how many tries each is of, what it gained or lost where `changes` knows.
    fn groups_list(ui: &mut Ui, r: &training::Recognition, changes: &[(&str, f64)]) {
        let longest = r.groups.last().map_or(1.0, |g| g.2.max(1.0));
        let (h, small, large) = (42.0, 15.0, 17.0);
        // At a bar's right, its time, then how many tries it is of, and what it gained or lost under them.
        let room = ui.available_width() - 72.0 - 76.0;
        let shade = |group: &Group| if group.2 > r.mean { 1.0 } else { SHADES[2] };
        let names: Vec<_> = r.groups.iter().map(|g| crate::press::galley1(ui, Self::group_name(r, g), small, 600, on_shade(shade(g)), room - 32.0)).collect();
        // What each has before its share of the rest: enough for every name to hold in its bar, all of them still in order.
        let least = r.groups.iter().zip(&names).map(|(g, name)| {
            let share = (g.2 / longest) as f32;
            (name.size().x + 32.0 - room * share) / (1.0 - share).max(0.05)
        }).fold(0.0, f32::max).min(room * 0.7);
        kit::sec(ui, t("Groups, fastest first"), None, |ui| kit::rows(ui, |ui| for (group, name) in r.groups.iter().zip(names) {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
            if !ui.is_rect_visible(rect) { continue }
            let bar = Rect::from_min_size(rect.min, vec2((least + (room - least) * (group.2 / longest) as f32).max(name.size().x + 32.0), h));
            crate::shape::pebble(ui.painter(), bar, shade_of(shade(group)));
            ui.painter().galley(pos2(bar.left() + 16.0, bar.center().y - name.size().y / 2.0), name, egui::Color32::WHITE);
            let label = |at, side, s: String, size, weight, colour| crate::press::label_at(ui.painter(), at, side, s, size, weight, colour);
            label(pos2(bar.right() + 12.0, rect.center().y), egui::Align2::LEFT_CENTER, fmt_time(Some(group.2)), large, 600, ink());
            let tries = qbix_core::i18n::plural(group.3, "{0} try", "{0} tries");
            match Self::gain(Self::of_group(changes, group)) {
                Some((by, colour)) => {
                    label(rect.right_center() + vec2(0.0, 1.0), egui::Align2::RIGHT_BOTTOM, tries, 13.0, 500, ink3());
                    label(rect.right_center() + vec2(0.0, 1.0), egui::Align2::RIGHT_TOP, by, 13.0, 600, colour());
                }
                None => { label(rect.right_center(), egui::Align2::RIGHT_CENTER, tries, 14.0, 500, ink3()); }
            }
        }));
    }

    /// The cases slower than the mean, the slowest first; under each, what it gained or lost where `changes` knows.
    fn slow_list(ui: &mut Ui, r: &training::Recognition, changes: &[(&str, f64)]) {
        let time = |ms: f64| fmt_time(Some(ms));
        kit::sec(ui, t("Cases to improve"), None, |ui| kit::rows(ui, |ui| for &(c, mean, n) in r.slow.iter().take(8) {
            let change = Self::change(changes.iter().filter(|x| x.0 == c.id).map(|x| x.1));
            let sub = change.map_or_else(|| tf("{0} s over the mean", &[&time(mean - r.mean)]), |c| c.0);
            kit::line(c.said()).lead(move |ui| { diagram::case(ui, c, 44.0); }).sub(format!("{} · {sub}", qbix_core::i18n::plural(n, "{0} try", "{0} tries"))).right(move |ui| { tx1(ui, time(mean), 15.0, 600, ink()); }).show(ui);
        }));
    }

    /// What was done today of each part of the daily training.
    fn day_list(ui: &mut Ui, ctx: &Ctx) {
        let d = routine::today(&ctx.store);
        if d.learn + d.recog + d.tried == 0 { return }
        kit::rows(ui, |ui| {
            if d.learn > 0 {
                let cases = d.learn_cases.iter().filter_map(|c| catalog().case(c)).map(Case::said).collect::<Vec<_>>().join(", ");
                kit::line(t("Learn new cases")).sub(cases).value(if d.learn >= routine::LEARN_TRIES { t("Learned") } else { format!("{} / {}", d.learn, routine::LEARN_TRIES) }).show(ui);
            }
            if d.recog > 0 { kit::line(t("Recognition")).sub(qbix_core::i18n::plural(d.recog as usize, "{0} case", "{0} cases")).value(tf("mean {0}", &[&fmt_solve(d.recog_ms / d.recog as u64, Default::default())])).show(ui); }
            if d.tried > 0 { kit::line(t("Cross + 1")).sub(tf("{0} moves", &[&d.cross_moves])).value(tf("{0} found of {1}", &[&d.found, &d.tried])).show(ui); }
        });
    }

    /// Whether what changes does it at once: a time runs, or has just stopped.
    fn cuts(&self) -> bool { self.focus.value > 0.5 }

    /// The day's average: a scramble, the cube it makes, the time.
    fn average_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let hint = kit::pad_hint(ui, Phase::Idle);
        self.stage(ui, ctx, out, Shows {
            moves: Some(self.scramble.clone()),
            picture: Self::cube(ctx).and_then(|n| self.turned(ctx, n, self.scramble.clone())),
            key: egui::util::hash(&self.scramble),
            name: String::new(), lines: vec![], room: 0, time: None, own: vec![],
            next: self.goes_on_to(ctx, "New scramble"),
            hint,
        });
    }

    /// What a recognition session counts: its cases, and their mean once one was timed.
    fn recog_count(tries: &[training::RecogTry]) -> String {
        let cases = qbix_core::i18n::plural(tries.len(), "{0} case", "{0} cases");
        let Some(r) = training::recognition(tries) else { return cases };
        format!("{cases} · {}", tf("mean {0}", &[&fmt_time(Some(r.mean))]))
    }

    /// Recognition: the case, its time running from when it shows (or its seconds running out), then its name, its algorithm
    /// and the time it took. With a smart cube, it is first set up on it.
    fn recog_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(c) = self.current.as_deref().and_then(|id| catalog().case(id)) else { return };
        let (seconds, elapsed, waits, shown) = (Self::seconds(ctx) as f32, (self.now.saturating_duration_since(self.shown_at)).as_secs_f32(), self.waits(ctx), Self::shown(ctx));
        let time = if self.revealed { None } else { Some(if waits { "0.0".into() } else { format!("{:.1}", if seconds > 0.0 { (seconds - elapsed).max(0.0) } else { elapsed }) }) };
        let hint = if self.smart(ctx) { t("Solve it: the cube stops the time") } else if kit::touched(ui) { t("Tap once it is solved") } else { t("Space once it is solved") };
        self.stage(ui, ctx, out, Shows {
            moves: waits.then(|| self.scramble.clone()),
            picture: Some(Box::new(move |ui: &mut Ui, room: egui::Vec2| { diagram::case_in(ui, c, room, shown); })),
            key: egui::util::hash((self.asked, &c.id, shown)),
            name: if self.revealed { format!("{}{}", c.said(), c.detail().map_or_else(String::new, |d| format!(" · {}", qbix_core::i18n::said(d)))) } else if waits { t("Set the case up on your cube") } else { String::new() },
            lines: if self.revealed { vec![(String::new(), Self::alg_of(ctx, c))] } else { vec![] },
            room: 2, time, own: vec![],
            next: if self.revealed { ((icon::NEXT, "Next case"), Msg::Next) } else { ((icon::CHECK, "Done"), Msg::Recognised) },
            hint,
        });
    }

    /// What a running training lets change without leaving it, behind its icon: how its cases are drawn and, where they are
    /// solved, whether their setup and their solution show.
    fn live_options(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (shown, solved) = (Self::shown(ctx), self.acts(ctx) != Kind::Recognition);
        ui.spacing_mut().item_spacing.y = 8.0;
        if self.current.as_deref().and_then(|id| catalog().case(id)).is_none_or(|c| crate::cube3d::top_view(&c.stage)) {
            kit::label(ui, t("Case view"));
            if let Some(m) = Self::view_choice(ui, shown.solid, true) { out.push(m) }
        }
        if shown.solid && kit::option(ui, t("Hidden stickers"), "", shown.hints) { out.push(Self::hints_toggle(shown.hints)) }
        if !solved { return }
        for (name, key, on) in [("Setup", "training.setup", Self::setup_shown(ctx)), ("Solution", "training.solution", Self::solution_shown(ctx))] { if kit::option(ui, t(name), "", on) { out.push(Msg::Set(key, if on { "off" } else { "on" }.into())) } }
    }

    /// Whether the last layer's cases show in 3D rather than from above.
    fn solid(ctx: &Ctx) -> bool { ctx.store.settings.pref("training.view") != Some("top") }

    /// How a training draws its cases: in 3D or from above, with the far sides' stickers that matter or not.
    fn shown(ctx: &Ctx) -> diagram::Shown { diagram::Shown { solid: Self::solid(ctx), hints: ctx.store.settings.pref("training.hidden") == Some("on"), close: true, ..Default::default() } }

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
            fold(ui, "hidden", shown.solid, |ui| if shown.solid && kit::option(ui, t("Hidden stickers"), t("The stickers of the far sides that matter, beside the cube"), shown.hints) { out.push(Self::hints_toggle(shown.hints)) });
        });
    }

    /// The choice between a case in 3D and from above; the message that changes it, when pressed.
    fn view_choice(ui: &mut Ui, solid: bool, fill: bool) -> Option<Msg> {
        let items = [("3D".to_string(), solid), (t("Top view"), !solid)];
        kit::segments_of(ui, &items, fill).map(|i| Msg::Set("training.view", if i == 0 { "3d" } else { "top" }.into()))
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
        let ago = |s| qbix_core::clock::now() - Duration::from_secs(s);
        let frame = |page: &mut Page, ctx: &mut Ctx, dt: f32| page.step(dt, qbix_core::clock::now(), ctx).0;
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

    /// A page over a store of its own, with these settings, these cases picked and these learned.
    fn made(prefs: &[(&str, &str)], picked: &[&str], learned: &[&str]) -> (Ctx, Page) {
        let mut store = qbix_core::store::Store::memory();
        store.settings.set_picked(picked.iter().map(|x| x.to_string()).collect());
        for id in learned { store.set_learned(id, true, vec![]) }
        for (k, v) in prefs { store.settings.set_pref(k, *v) }
        let ctx = Ctx::new(store);
        let page = Page::new(&ctx);
        (ctx, page)
    }

    fn solve(page: &mut Page, ctx: &mut Ctx, ms: u64) {
        let _ = page.stopped(Stop { ms, penalty: Penalty::None }, ctx);
        page.timer.phase = Phase::Stopped;
    }

    /// At random, a run is not the one before, and each case comes as often as the others.
    #[test]
    fn cases_come_at_random() {
        for n in [2, 3, 4, 8] {
            let ids: Vec<&str> = catalog().cases_of_set("oll").take(n).map(|c| c.id.as_str()).collect();
            let (mut ctx, mut page) = made(&[("training.kind", "cases"), ("training.pick", "all")], &ids, &[]);
            let _ = page.update(Msg::Begin, &mut ctx);
            let mut seen = vec![0; n];
            let mut order = vec![];
            for _ in 0..1200 {
                let i = ids.iter().position(|x| Some(*x) == page.current.as_deref()).unwrap();
                assert!(order.last() != Some(&i));
                order.push(i);
                seen[i] += 1;
                let _ = page.next(&mut ctx);
            }
            assert!(seen.iter().all(|&x| (x as f32 - 1200.0 / n as f32).abs() < 90.0), "{n} cases: {seen:?}");
            // With more than two, the hundreds that follow one another are not the same.
            assert!(n == 2 || order[..100] != order[n * 24..n * 24 + 100] && order[..100] != order[100..200], "{n} cases: {:?}", &order[..32]);
        }
    }

    /// The slowest first, then the others: none waits for ever. Recognition, which has no order, does not take that one.
    #[test]
    fn every_case_comes_whatever_the_order() {
        let ids: Vec<&str> = catalog().cases_of_set("pll").take(6).map(|c| c.id.as_str()).collect();
        for (kind, order) in [("cases", "slowest"), ("cases", "due"), ("cases", "least"), ("recognition", "slowest")] {
            let (mut ctx, mut page) = made(&[("training.kind", kind)], &ids, &ids);
            let c = Context::new("333", "standard", "case");
            for (i, id) in ids.iter().enumerate() { for _ in 0..3 { ctx.store.add(None, &c, NewSolve { time_ms: 1000 + 200 * i as u64, case_id: Some(id.to_string()), ..Default::default() }); } }
            ctx.store.settings.set_order(order);
            page.refresh_stats(&ctx);
            let _ = page.update(Msg::Begin, &mut ctx);
            let mut came = vec![];
            for _ in 0..if kind == "cases" { 12 } else { 60 } {
                let i = ids.iter().position(|x| Some(*x) == page.current.as_deref()).unwrap();
                came.push(i);
                if kind == "cases" { solve(&mut page, &mut ctx, 1000 + 200 * i as u64) } else { let _ = page.update(Msg::Recognised, &mut ctx); }
                let _ = page.next(&mut ctx);
            }
            if order == "slowest" && kind == "cases" { assert_eq!(came, [5, 4, 3, 2, 1, 0, 5, 4, 3, 2, 1, 0]) }
            for i in 0..6 { assert!(came.contains(&i), "{kind} {order}: {came:?}") }
        }
    }

    /// A case still due, done badly, comes back before those that are not.
    #[test]
    fn a_case_due_comes_before_the_others() {
        let ids = ["PLL T", "PLL H", "PLL Z", "PLL Y"];
        let (mut ctx, mut page) = made(&[("training.kind", "cases")], &ids, &ids);
        let c = Context::new("333", "standard", "case");
        for id in &ids[2..] { ctx.store.add(None, &c, NewSolve { time_ms: 1000, case_id: Some(id.to_string()), ..Default::default() }); }
        ctx.store.settings.set_order("due");
        page.refresh_stats(&ctx);
        let _ = page.update(Msg::Begin, &mut ctx);
        for _ in 0..8 {
            assert!(["PLL T", "PLL H"].contains(&page.current.as_deref().unwrap()));
            let _ = page.stopped(Stop { ms: 1000, penalty: Penalty::Dnf }, &mut ctx);
            let _ = page.next(&mut ctx);
        }
    }

    /// Another puzzle: its own cases, its own session, the choice made for the first one kept.
    #[test]
    fn a_puzzle_trains_its_own_cases() {
        let small: Vec<&str> = catalog().cases.iter().filter(|c| c.puzzle() == "222").take(2).map(|c| c.id.as_str()).collect();
        let (mut ctx, mut page) = made(&[("training.kind", "cases"), ("training.pick", "all"), ("training.plan.222", "")], &["PLL T", "PLL Y"], &[]);
        let _ = page.update(Msg::Begin, &mut ctx);
        solve(&mut page, &mut ctx, 1000);
        let _ = page.update(Msg::Stop, &mut ctx);
        let _ = page.update(Msg::Puzzle("222".into()), &mut ctx);
        assert!(page.choice(&ctx).pool.is_empty());
        let _ = page.update(Msg::Pool(small.iter().map(|x| x.to_string()).collect()), &mut ctx);
        let _ = page.update(Msg::Begin, &mut ctx);
        solve(&mut page, &mut ctx, 1000);
        let _ = page.update(Msg::Stop, &mut ctx);
        let _ = page.update(Msg::Puzzle("333".into()), &mut ctx);
        assert_eq!(*page.choice(&ctx).pool, ["PLL T", "PLL Y"]);
        let _ = page.update(Msg::Begin, &mut ctx);
        solve(&mut page, &mut ctx, 1000);
        // The server refuses a session whose cases are not its puzzle's, and what is in it.
        assert_eq!(ctx.store.solves.iter().count(), 3);
        for s in ctx.store.solves.iter() {
            let (puzzle, session) = (catalog().case(&s.case_id.unwrap()).unwrap().puzzle(), ctx.store.session_row(s.session_id.unwrap()).unwrap());
            assert!(s.puzzle_id == puzzle && session.puzzle_id == puzzle && session.case_ids.iter().all(|c| catalog().case(c).unwrap().puzzle() == puzzle));
        }
        // The new cases of the day begun on a puzzle are solves of that one, whatever is chosen since.
        let (mut ctx, mut page) = made(&[("training.kind", "daily"), ("daily.modules", "learn")], &[], &[]);
        for puzzle in ["333", "222"] {
            let _ = page.update(Msg::Puzzle(puzzle.into()), &mut ctx);
            let _ = page.update(Msg::Start(Some("learn".into())), &mut ctx);
            solve(&mut page, &mut ctx, 1000);
            let _ = page.update(Msg::Stop, &mut ctx);
        }
        assert!(ctx.store.solves.iter().count() == 2 && ctx.store.solves.iter().all(|s| s.puzzle_id == "333"));
    }

    /// Learning goes on past midnight, on the new day's cases, and ends whatever was gone back to.
    #[test]
    fn learning_goes_on_to_its_end() {
        let (mut ctx, mut page) = made(&[("training.kind", "daily"), ("daily.modules", "learn")], &[], &[]);
        let _ = page.update(Msg::Start(Some("learn".into())), &mut ctx);
        solve(&mut page, &mut ctx, 1000);
        let _ = page.next(&mut ctx);
        let today = qbix_core::date::today();
        let day = ctx.store.routine.remove(&today).unwrap();
        ctx.store.routine.insert(today - 1, day);
        solve(&mut page, &mut ctx, 1000);
        let _ = page.next(&mut ctx);
        assert!(page.current.is_some() && routine::today(&ctx.store).learn == 1);
        // A try deleted is given back.
        solve(&mut page, &mut ctx, 1000);
        let id = page.last.unwrap();
        let _ = page.update(Msg::Delete(id), &mut ctx);
        assert_eq!(routine::today(&ctx.store).learn, 1);
        for _ in 0..24 {
            let _ = page.next(&mut ctx);
            solve(&mut page, &mut ctx, 1000);
        }
        assert!(page.ended && routine::done(&ctx.store, "learn"));
        let _ = page.update(Msg::Back, &mut ctx);
        solve(&mut page, &mut ctx, 1000);
        let _ = page.next(&mut ctx);
        assert!(page.recap && page.module.is_none());
    }

    /// Gone back to, a state judged is not counted twice: what is said last is kept.
    #[test]
    fn what_is_judged_again_counts_once() {
        let (mut ctx, mut page) = made(&[("training.kind", "modules")], &[], &[]);
        let _ = page.update(Msg::Start(Some("ready:cross".into())), &mut ctx);
        for found in [true, true, false] {
            let _ = page.update(Msg::Scrambled(page.asked, "R U F".into()), &mut ctx);
            let _ = page.update(Msg::Found(found), &mut ctx);
            let _ = page.update(Msg::Back, &mut ctx);
        }
        assert_eq!((page.known, page.missed, page.done), (0, 1, 1));
        let _ = page.update(Msg::Start(Some("ready:memo".into())), &mut ctx);
        for _ in 0..3 {
            let _ = page.update(Msg::Scrambled(page.asked, "R U F".into()), &mut ctx);
            let _ = page.update(Msg::Next, &mut ctx);
            let _ = page.update(Msg::Back, &mut ctx);
        }
        assert_eq!((page.made, page.done), (1, 1));
        // The daily one too.
        let (mut ctx, mut page) = made(&[("training.kind", "daily"), ("daily.modules", "cross")], &[], &[]);
        let _ = page.update(Msg::Start(Some("cross".into())), &mut ctx);
        for found in [false, true] {
            let _ = page.update(Msg::Scrambled(page.asked, "R U F".into()), &mut ctx);
            let _ = page.update(Msg::Found(found), &mut ctx);
            let _ = page.update(Msg::Back, &mut ctx);
        }
        let day = routine::today(&ctx.store);
        assert_eq!((day.found, day.tried), (1, 1));
    }

    /// Gone back to, a recognition case shows the time it took, not the last one's.
    #[test]
    fn a_case_gone_back_to_has_its_own_time() {
        let (mut ctx, mut page) = made(&[("training.kind", "recognition")], &["PLL T", "PLL H"], &["PLL T", "PLL H"]);
        let _ = page.update(Msg::Begin, &mut ctx);
        for s in [5, 9] {
            page.shown_at = qbix_core::clock::now() - Duration::from_secs(s);
            let _ = page.update(Msg::Recognised, &mut ctx);
            let _ = page.update(Msg::Next, &mut ctx);
            assert!(page.took.is_none());
        }
        let _ = page.update(Msg::Back, &mut ctx);
        let _ = page.update(Msg::Back, &mut ctx);
        assert_eq!(page.took.map(|x| x.0 / 1000), Some(5));
    }

    /// A try deleted is no longer one of the module's.
    #[test]
    fn a_try_deleted_is_given_back() {
        let (mut ctx, mut page) = made(&[("training.kind", "modules")], &[], &[]);
        let _ = page.update(Msg::Start(Some("ready:pll-sprint".into())), &mut ctx);
        for _ in 0..3 {
            solve(&mut page, &mut ctx, 1000);
            let _ = page.next(&mut ctx);
        }
        let _ = page.update(Msg::Back, &mut ctx);
        let id = page.last.unwrap();
        let _ = page.update(Msg::Delete(id), &mut ctx);
        assert_eq!((page.done, page.made, page.solves.len(), routine::progress(&ctx.store, "ready:pll-sprint").0), (2, 2, 2, 2));
    }

    /// With no case left, or its state not there yet, a press starts no time.
    #[test]
    fn no_time_without_a_case() {
        let (mut ctx, mut page) = made(&[("training.kind", "review"), ("training.plan.333", "")], &[], &["PLL T"]);
        let _ = page.update(Msg::Begin, &mut ctx);
        solve(&mut page, &mut ctx, 1000);
        let _ = page.update(Msg::Next, &mut ctx);
        assert!(page.zen && page.current.is_none());
        let _ = page.update(Msg::Press, &mut ctx);
        assert_eq!(page.timer.phase, Phase::Idle);
        let _ = page.update(Msg::Stop, &mut ctx);
        let _ = page.update(Msg::Kind(Kind::Steps), &mut ctx);
        let _ = page.update(Msg::Begin, &mut ctx);
        let _ = page.update(Msg::Press, &mut ctx);
        assert_eq!(page.timer.phase, Phase::Idle);
        let _ = page.update(Msg::Scrambled(page.asked, "R U F".into()), &mut ctx);
        let _ = page.update(Msg::Press, &mut ctx);
        assert_eq!(page.timer.phase, Phase::Holding);
    }

    /// The Review tab tells the cases of the puzzle it shows, as the page does.
    #[test]
    fn the_review_tab_counts_the_puzzle_s_cases() {
        let small: Vec<&str> = catalog().cases.iter().filter(|c| c.puzzle() == "222").take(3).map(|c| c.id.as_str()).collect();
        let (mut ctx, mut page) = made(&[("training.kind", "review"), ("training.plan.333", ""), ("training.plan.222", "")], &[], &small);
        let tab = |page: &Page, ctx: &Ctx| page.view(ctx).tabs[5].0.clone();
        assert_eq!((tab(&page, &ctx), page.round(&ctx).len()), (t("Review"), 0));
        let _ = page.update(Msg::Puzzle("222".into()), &mut ctx);
        assert_eq!((tab(&page, &ctx), page.round(&ctx).len()), (format!("{} · 3", t("Review")), 3));
    }

    /// Memos by the minute are told by how many there were, the one its time ended on too, and its clock goes on at rest.
    #[test]
    fn memos_by_the_minute_are_all_told() {
        let (mut ctx, mut page) = made(&[("training.kind", "modules")], &[], &[]);
        ctx.store.settings.modules.push(Module { id: "own:9".into(), name: "Memo".into(), kind: "blind".into(), puzzle: "333".into(), goal: 1, minutes: true, ..Default::default() });
        ctx.store.settings.trainings.push(Training { id: "training:9".into(), name: "T".into(), modules: vec!["own:9".into()] });
        let _ = page.update(Msg::Run("training:9".into()), &mut ctx);
        for i in 0..60 {
            let _ = page.update(Msg::Scrambled(page.asked, "R U F".into()), &mut ctx);
            assert!(page.beat(&ctx).is_some());
            if i == 59 { page.counted_at = qbix_core::clock::now() - Duration::from_secs(90) }
            let _ = page.update(Msg::Next, &mut ctx);
        }
        assert!(page.recap && page.course.as_ref().unwrap().told[0].as_deref().is_some_and(|x| x.contains("60")));
    }

    /// Another page shown a while: the case that runs is as it was.
    #[test]
    fn a_training_waits_while_another_page_shows() {
        let (mut ctx, mut page) = made(&[("training.kind", "recognition"), ("training.seconds", "4")], &["PLL T", "PLL H"], &["PLL T", "PLL H"]);
        let _ = page.update(Msg::Begin, &mut ctx);
        let ago = qbix_core::clock::now() - Duration::from_secs(60);
        (page.now, page.shown_at) = (ago, ago);
        let case = page.current.clone();
        let _ = page.enter(&mut ctx);
        let _ = page.step(0.01, qbix_core::clock::now(), &mut ctx);
        assert!(!page.revealed && page.current == case && page.tries.is_empty());
    }

    /// Escape, as a phone's back, goes back through the setup opened again, then out of it.
    #[test]
    fn escape_leaves_the_setup() {
        let (mut ctx, mut page) = made(&[("training.plan.333", "pll")], &[], &[]);
        let escape = keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), modifiers: Default::default(), repeat: false };
        let _ = page.update(Msg::SetupOpen, &mut ctx);
        let _ = page.update(Msg::SetupStep(2), &mut ctx);
        for step in [1, 0] {
            let _ = page.key(escape.clone(), &mut ctx);
            assert_eq!(page.setup.as_ref().map(|s| s.step), Some(step));
        }
        let _ = page.key(escape.clone(), &mut ctx);
        assert!(page.setup.is_none());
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

    /// A training of several modules: made with one created on the spot, run in one go, each module after the other, one
    /// with nothing to train passed, ending on what each came to.
    #[test]
    fn a_training_runs_its_modules_one_after_the_other() {
        let mut ctx = Ctx::new(qbix_core::store::Store::memory());
        for (k, v) in [("training.kind", "modules"), ("training.plan.333", "")] { ctx.store.settings.set_pref(k, v) }
        let mut page = Page::new(&ctx);
        let _ = page.update(Msg::TrainingEdit(None), &mut ctx);
        let _ = page.update(Msg::ModuleEdit(None), &mut ctx);
        let mut m = ctx.store.settings.module.clone().unwrap();
        (m.name, m.from, m.goal, m.cases) = ("Mine".into(), "picked".into(), 1, vec!["PLL T".into(), "PLL H".into()]);
        let _ = page.update(Msg::ModuleDraft(Box::new(m)), &mut ctx);
        let _ = page.update(Msg::ModuleSave, &mut ctx);
        let mut d = page.draft.clone().unwrap();
        let mine = d.modules[0].clone();
        assert_eq!(d.modules.len(), 1);
        // Nothing learned: the second has no case, and is passed.
        d.modules = vec![mine.clone(), "ready:flash".into(), "ready:cross".into()];
        let _ = page.update(Msg::TrainingDraft(Box::new(d)), &mut ctx);
        let _ = page.update(Msg::TrainingSave, &mut ctx);
        let kept = ctx.store.settings.trainings[0].clone();
        assert!(page.draft.is_none() && !kept.name.is_empty() && kept.modules.len() == 3);

        let _ = page.update(Msg::Run(kept.id.clone()), &mut ctx);
        assert!(page.zen && ctx.store.settings.module.as_ref().unwrap().id == mine);
        let _ = page.update(Msg::Recognised, &mut ctx);
        let _ = page.update(Msg::Next, &mut ctx);
        // Done: nothing starts until it is asked for.
        assert!(page.recap && !page.zen && page.course.as_ref().unwrap().told[0].is_some());
        let space = keyboard::Event::KeyPressed { key: Key::Named(Named::Space), modifiers: Default::default(), repeat: false };
        let _ = page.key(space, &mut ctx);
        let c = page.course.as_ref().unwrap();
        assert!(page.zen && page.planned(&ctx) && c.at == 2 && c.told[1].is_none());
        // Left before any of it was done: what was done before still shows.
        let _ = page.update(Msg::Stop, &mut ctx);
        let c = page.course.as_ref().unwrap();
        assert!(page.recap && c.next().is_none() && c.told.len() == 3 && c.told[2].is_none());
        let _ = page.update(Msg::Stop, &mut ctx);
        assert!(!page.recap && page.course.is_none() && ctx.store.settings.module.is_none());
        // Its own module deleted: the training goes on without it.
        let _ = page.update(Msg::ModuleDelete(mine), &mut ctx);
        assert_eq!(ctx.store.settings.trainings[0].modules, ["ready:flash", "ready:cross"]);
        let _ = page.update(Msg::TrainingDelete(kept.id), &mut ctx);
        assert!(ctx.store.settings.trainings.is_empty());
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
