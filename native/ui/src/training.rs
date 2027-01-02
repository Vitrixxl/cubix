//! The training: cases in a round (those picked, learned, whole sets or the recommended ones), the steps of a method
//! (the cross, an EOLine… at a set number of moves, with their optimal solutions), recognition as flash cards, and the
//! review of the cases due (spaced repetition). The cases' figures and the choice wait in the drawer.
use crate::block::{self, Block};
use crate::ctx::Ctx;
use crate::diagram;
use crate::faces::Face;
use crate::icon;
use crate::kit::{self, tx, tx1};
use crate::page::{Drawer, View, piece};
use crate::press::{Bit, Look, W, press};
use crate::shell;
use crate::shelf::{follow, shelf};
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
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

mod advice;
mod begin;
mod catchup;
mod ending;
mod evolution;
mod swap;
mod whole;
mod wide;

use swap::{lying, swap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    /// The algorithms of what was missed, done again and again: never a tab of its own.
    CatchUp,
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// What the end of a training advises is trained.
    Advised(Box<Module>),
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
    /// A recognition case said missed, or not after all.
    Missed,
    /// What was missed is trained; one of its algorithms done once more.
    CatchUp,
    CatchDone,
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
    /// A phone's: how the cases are asked; all the figures of the training just done.
    Options,
    Figures,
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
    tried: Option<usize>,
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
    /// How many times each case came since the training began.
    came: HashMap<String, usize>,
    /// What was missed in the training just over, offered or under way.
    catch: Option<catchup::CatchUp>,
    /// The recognition try on the screen, among `tries`.
    tried: Option<usize>,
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
    open: bool,
    pane: Pane,
    menu: Spring,
    menu_open: bool,
    focus: Spring,
    hold: Spring,
    ready: Spring,
    /// How high the colour stands under a training that runs, what lies on it going with it, and how much of it is left as
    /// a hold or a count empties it; the page and the window they were last set for.
    high: Spring,
    fill: Spring,
    placed: Option<(i32, f32, f32)>,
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
    tries_of: crate::ctx::Memo<(Kind, String, Option<Context>), Vec<(i64, Option<f64>)>>,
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
    /// When each began, and its mean.
    sessions: Vec<(i64, f64)>,
}

/// How many trainings are shown beside each other.
const LAST: usize = 8;

/// How tall a list's title is, with what keeps it from it.
const LABEL: f32 = 28.0;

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

/// When recognition shows a case's algorithm: once it is answered, to check it; never; or with the case.
#[derive(Clone, Copy, PartialEq)]
enum Check { After, Never, Before }

/// What lies on the colour with a time (`Page::board`).
struct Board {
    digits: String,
    running: bool,
    /// What all of it is about: another one, and it changes whole.
    key: u64,
    /// The tries shown beside the words, the last one just made or not, and how far it is from the one before.
    tries: Vec<(i64, Option<f64>)>,
    just: bool,
    change: Option<(String, fn() -> Color)>,
    /// How much of the width the tries have; the last cases, whichever they were, have it in their place (`lately`).
    share: f32,
    lately: bool,
    /// Where the words end, on a phone.
    foot: f32,
    /// What to do next, and whether it is what a press does now; with a button beside it (`mark`), which has its room.
    hint: Option<(String, bool)>,
    mark: bool,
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
    by_set: Vec<(String, usize)>,
}

impl Choice {
    fn has(&self, case: &str) -> bool { catalog().place(case).is_some_and(|i| self.chosen[i]) }
}

/// A case drawn over the time, as large as the room it is given.
type Picture<'a> = Box<dyn FnOnce(&mut Ui, egui::Vec2) + 'a>;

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
            came: HashMap::new(),
            catch: None,
            tried: None,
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
            open: false,
            pane: Pane::Choose,
            menu: Spring::dialog(0.0),
            menu_open: false,
            focus: Spring::smooth(0.0),
            hold: Spring::quick(0.0),
            ready: Spring::quick(0.0),
            high: Spring::dialog(0.0),
            fill: Spring::dialog(1.0),
            placed: None,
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
        if self.catch_algs() { return Kind::CatchUp }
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
                by_set: Self::by_set(picked.iter().map(|&i| &cat.cases[i])),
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

    /// `list` in as many lines as there is room for, the last ones together.
    fn upto(mut list: Vec<(String, usize)>, most: usize) -> Vec<(String, usize)> {
        if list.len() > most {
            let rest: usize = list[most - 1..].iter().map(|x| x.1).sum();
            list.truncate(most - 1);
            list.push(("Others".into(), rest));
        }
        list
    }

    /// The cases this round draws from: the pool, or the cases due for a review.
    fn round(&self, ctx: &Ctx) -> std::rc::Rc<Vec<String>> {
        if let Some(cases) = self.catch_cases() { return cases.clone().into() }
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
            self.past.push(Past { current: self.current.clone(), scramble: self.scramble.clone(), auf: self.auf.clone(), revealed: self.revealed, solutions: self.solutions.clone(), last: self.last, judged: self.judged, took: self.took, tried: self.tried });
        }
        (self.judged, self.took, self.tried) = (None, None, None);
        self.revealed = false;
        self.solutions = None;
        self.timer.reset();
        self.last = None;
        // Its time runs from when it stands there.
        self.shown_at = qbix_core::clock::now() + swap::STANDS;
        self.armed = false;
        self.asked += 1;
        self.waiting = matches!(self.acts(ctx), Kind::Average | Kind::Blind | Kind::Steps);
        if matches!(self.acts(ctx), Kind::Daily | Kind::Modules | Kind::CatchUp) {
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
        *self.came.entry(round[pick].clone()).or_default() += 1;
        let c = catalog().case(&round[pick]).unwrap();
        let random_auf = ctx.store.settings.pref("training.auf") != Some("off");
        let (s, auf) = qbix_core::scramble::case(c, seed(self.asked));
        (self.scramble, self.auf) = if random_auf { (s, auf) } else { (qbix_core::alg::expand(&c.setup), String::new()) };
        Task::none()
    }

    /// Which case of the round comes next, in the order chosen: at random, the least practised first, the slowest
    /// first, or the soonest due. Never the one just done, when there is another.
    /// Recognition's are the slowest to be recognised, or come at random.
    fn draw(&self, round: &[String], ctx: &Ctx) -> usize {
        let mut rng = qbix_core::Rng::new(seed(self.asked));
        let recognition = self.acts(ctx) == Kind::Recognition;
        let order = if self.module.is_some() { "random" } else if !recognition { ctx.store.settings.order() } else if Self::slowest_recognised(ctx) { "slowest" } else { "random" };
        // Its times are not what a case's figures are made of.
        let usual = if recognition && order == "slowest" { training::recog_usual(ctx.store.recognition.iter()) } else { HashMap::new() };
        let now = qbix_core::store::now_ms() as i64;
        let rank = |i: usize| {
            // Those that came already wait for the others: the two slowest would take turns for ever.
            let (stat, came) = (self.stats.get(&round[i]), self.came.get(&round[i]).copied().unwrap_or(0));
            let mean = if recognition { usual.get(round[i].as_str()).copied() } else { stat.and_then(|s| s.mean) };
            match order {
                "least" => (false, stat.map_or(0, |s| s.count), 0),
                // A case never timed has no mean: it comes first.
                "slowest" => (false, came, mean.map_or(i64::MIN, |m| -(m as i64))),
                // One still due, done badly, comes back before those that are not.
                "due" => { let due = stat.map_or(0, |s| s.due); (due > now, came, due) }
                // Those to make up for come once each.
                _ => (false, if self.catch.is_some() { came } else { 0 }, 0),
            }
        };
        // As a training begins none was done: the one that stood there before may be the first.
        (0..round.len()).filter(|&i| self.came.is_empty() || self.current.as_ref() != Some(&round[i])).min_by_key(|&i| (rank(i), rng.next())).unwrap_or(0)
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
        self.solves.clear();
        self.current = None;
        self.scramble.clear();
        self.past.clear();
        self.came.clear();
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
        (self.module, self.recap, self.zen, self.editing, self.catch) = (None, false, false, false, None);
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
        // What is made up for is no module of the day's.
        // Nor is what an end advised, which has no name of its own.
        if self.catch.is_none() && !id.is_empty() { routine::add(&mut ctx.store, &id, by as i32) }
    }

    /// A try of the training running deleted: it counts for nothing any more, but the time it took.
    fn discount(&mut self, id: i64, ctx: &mut Ctx) {
        let Some(i) = self.solves.iter().position(|x| *x == id) else { return };
        self.solves.remove(i);
        self.made = self.made.saturating_sub(1);
        if self.module == Some("learn") { routine::learn_untried(&mut ctx.store) }
        if let Some(m) = ctx.store.settings.module.as_ref().filter(|m| self.zen && !m.minutes).map(|m| m.id.clone()) {
            self.done = self.done.saturating_sub(1);
            if self.catch.is_none() { routine::add(&mut ctx.store, &m, -1) }
        }
    }

    /// Whether the module running has had what it asks for.
    fn reached(&self, ctx: &Ctx) -> bool { self.zen && ctx.store.settings.module.as_ref().is_some_and(|m| m.goal > 0 && self.done >= m.amount()) }

    /// Whether a state is planned in the head, then said found or missed, rather than solved against the time.
    fn planned(&self, ctx: &Ctx) -> bool { self.module == Some("cross") || (self.zen && self.acts(ctx) == Kind::Steps && ctx.store.settings.pref("training.check") == Some("on")) }

    /// The module running is done for today: its figures, and the next one only when it is asked for.
    fn finish(&mut self, ctx: &mut Ctx) -> Task<Msg> {
        if self.catch.is_some() {
            self.catch_over(ctx);
            return Task::none();
        }
        self.tell(ctx);
        self.module = None;
        self.zen = false;
        self.current = None;
        self.scramble.clear();
        self.timer.reset();
        // The figures, and what follows when something does: the next module is never started unasked.
        (self.recap, self.ended) = (true, false);
        self.depth += 1;
        self.catch_offer(true, ctx);
        Task::none()
    }

    pub fn step(&mut self, dt: f32, now: Instant, ctx: &mut Ctx) -> (bool, Task<Msg>) {
        self.now = now;
        let mut moving = false;
        // Out of sight a while (the app left, its window hidden), the time stands still; at rest, a frame a second is one.
        if dt > 1.5 { self.stand_still(Duration::from_secs_f32(dt)) }
        for s in [&mut self.menu, &mut self.focus, &mut self.hold, &mut self.ready, &mut self.high, &mut self.fill] {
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

    /// When recognition shows a case's algorithm.
    fn check(ctx: &Ctx) -> Check {
        match ctx.store.settings.pref("training.recog-check") { Some("never") => Check::Never, Some("before") => Check::Before, _ => Check::After }
    }

    /// Whether a case recognised goes straight to the next one: there is nothing to look at after it.
    fn direct(ctx: &Ctx) -> bool { Self::check(ctx) != Check::After }

    /// A press that comes as a case does was meant for the one before.
    fn too_soon(&self, now: Instant, ctx: &Ctx) -> bool { Self::direct(ctx) && now < self.shown_at + Duration::from_millis(250) }

    /// The cube once a case is set up on a solved one.
    fn case_state(scramble: &str) -> qbix_core::cube::Cube {
        let mut cube = qbix_core::cube::Cube::solved(3);
        cube.apply(scramble);
        cube
    }

    /// A recognition case stopped, or missed (`out`: said so, or its seconds are gone): its time is counted, then its answer
    /// shows or, where nothing is checked, the next one comes.
    fn recognised(&mut self, now: Instant, out: bool, ctx: &mut Ctx) -> Task<Msg> {
        let Some(case) = self.current.clone().filter(|_| !self.revealed) else { return Task::none() };
        let most = match Self::seconds(ctx) { 0 => u64::MAX, s => s as u64 * 1000 };
        let ms = ((now - self.shown_at).as_millis() as u64).min(most);
        (self.revealed, self.answered_at, self.took) = (true, now, Some((ms, out)));
        // Kept with those before from its first case on: a session cut short is not lost.
        if self.tries.is_empty() { ctx.store.recognition.push(training::RecogSession { at: qbix_core::store::now_ms() as i64, tries: vec![] }) }
        self.tried = Some(self.tries.len());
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
        if Self::direct(ctx) { return self.recog_next(ctx) }
        Task::none()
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
        let high = self.rest(ctx, self.module);
        // On a page that comes in, in a window of another size, all is already in its place.
        let place = (self.zen || self.module.is_some() || self.recap).then_some((self.depth, ctx.width, ctx.height));
        if place.is_none() || self.placed != place || phase == Phase::Running { self.high.set(high) } else { self.high.to(high) }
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
        if self.timed(ctx, self.module) {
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
        (self.zen && ctx.store.settings.module.as_ref().is_some_and(|m| m.minutes) && self.now - self.counted_at < WALKED_AWAY).then_some(Duration::from_secs(1))
    }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        let now = qbix_core::clock::now();
        self.now = now;
        let mut task = Task::none();
        match msg {
            Msg::Kind(k) => {
                self.leave(ctx);
                ctx.store.settings.set_pref("training.kind", match k { Kind::Daily | Kind::Average | Kind::CatchUp => "daily", Kind::Cases => "cases", Kind::Steps => "steps", Kind::Recognition => "recognition", Kind::Review => "review", Kind::Blind => "blind", Kind::Modules => "modules" });
                ctx.changed();
                self.current = None;
                self.scramble.clear();
                task = self.enter(ctx);
            }
            Msg::Press if !self.zen && self.module.is_none() => {}
            Msg::Press if self.menu_open || matches!(self.acts(ctx), Kind::Recognition | Kind::Daily | Kind::Modules | Kind::CatchUp) || self.planned(ctx) => {}
            // No case, or no state yet: no time to start.
            Msg::Press if self.timer.phase == Phase::Idle && (self.waiting || self.scramble.is_empty()) => {}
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
            // The state asked for is on its way: asked again, or judged, it would be the one before.
            Msg::Next | Msg::Found(_) if self.waiting && !self.scramble.is_empty() => {}
            // A press meant for the case whose time just ran out does not skip its answer.
            Msg::Next if self.acts(ctx) == Kind::Recognition && self.took.is_some_and(|x| x.1) && now - self.answered_at < Duration::from_millis(400) => {}
            Msg::Next if self.acts(ctx) == Kind::Recognition => task = self.recog_next(ctx),
            Msg::Next => {
                // A memo has no time to stop: the next one asked says it is done.
                if self.acts(ctx) == Kind::Blind && !self.scramble.is_empty() && self.judged.replace(true).is_none() {
                    self.count(ctx);
                    ctx.changed();
                }
                task = self.next(ctx)
            }
            Msg::Reveal => {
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
                    self.discount(id, ctx);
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
            Msg::Back if self.catch_algs() => self.catch_back(ctx),
            Msg::Back => {
                if let Some(p) = self.past.pop() {
                    // The one left was not done: it is still to come.
                    if let Some(n) = self.current.as_ref().and_then(|c| self.came.get_mut(c)) { *n = n.saturating_sub(1) }
                    (self.current, self.scramble, self.auf, self.revealed, self.solutions, self.last) = (p.current, p.scramble, p.auf, p.revealed, p.solutions, p.last);
                    (self.judged, self.took, self.tried) = (p.judged, p.took, p.tried);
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
                    // Its solutions asked for before it came.
                    task = self.solve(ctx);
                }
            }
            Msg::Solutions(asked, r) => if asked == self.asked { self.solutions = Some(r) },
            Msg::Recognised | Msg::Missed if !self.revealed && self.too_soon(now, ctx) => {}
            Msg::Recognised => task = self.recognised(now, false, ctx),
            // Nothing is shown after the case: it is said before.
            Msg::Missed if !self.revealed && self.acts(ctx) == Kind::Recognition && Self::direct(ctx) => task = self.recognised(now, true, ctx),
            Msg::Missed => if let Some(x) = self.tried.and_then(|i| self.tries.get_mut(i)) {
                x.2 = !x.2;
                if let Some(s) = ctx.store.recognition.last_mut() { s.tries.clone_from(&self.tries) }
                ctx.changed();
            }
            Msg::CatchUp => self.catch_begin(ctx),
            Msg::Advised(m) => {
                let over = self.recap;
                self.quit(ctx);
                self.depth -= over as i32;
                ctx.store.settings.module = Some(*m);
                task = self.update(Msg::Begin, ctx);
            }
            Msg::CatchDone => task = self.catch_done(ctx),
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
                self.solves.clear();
                self.came.clear();
                (self.done, self.made, self.counted_at) = (0, 0, now);
                task = self.next(ctx);
                self.past.clear();
            }
            // Its last try made, what is left of it is its figures.
            Msg::Stop if self.ended => task = self.finish(ctx),
            Msg::Stop if self.catch.is_some() => self.catch_leave(ctx),
            Msg::Stop => {
                // Left with cases missed, they are offered first.
                let missed = (self.zen || self.module.is_some()) && !self.missed_cases(ctx).is_empty();
                // A recognition left with cases done ends on its figures.
                // So does a module of which something was done.
                let figures = (self.zen || self.module.is_some()) && ((self.acts(ctx) == Kind::Recognition && !self.tries.is_empty()) || !self.solves.is_empty() && ctx.store.settings.module.is_some() || self.known + self.missed > 0 || self.course.as_ref().is_some_and(|c| !c.told.is_empty()));
                if figures { self.tell(ctx) }
                if figures || missed { self.depth += !self.recap as i32 }
                self.ended = false;
                (self.module, self.recap, self.zen) = (None, figures || missed, false);
                if missed { self.catch_offer(figures, ctx) }
                if !self.recap { self.leave(ctx) }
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
                if let Some(was) = self.judged.replace(found) {
                    let d = routine::today_mut(&mut ctx.store);
                    d.found = (d.found + found as u32).saturating_sub(was as u32);
                } else if let Some(moves) = routine::cross_answered(&mut ctx.store, found) { ctx.toast(tf("Next step: cross + 1 in {0} moves", &[&moves])) }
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
                (self.revealed, self.ended) = (false, false);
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
            // What was missed, offered.
            keyboard::Event::KeyPressed { key: Key::Named(Named::Space | Named::Enter), .. } if self.recap && self.catch_asked() => return self.update(Msg::CatchUp, ctx),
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
                } else if self.acts(ctx) == Kind::Recognition {
                    match &key {
                        Key::Named(Named::Space) | Key::Named(Named::Enter) => return self.update(if self.revealed { Msg::Next } else { Msg::Recognised }, ctx),
                        Key::Character(c) if c == "x" && (self.revealed || Self::direct(ctx)) => return self.update(Msg::Missed, ctx),
                        _ => {}
                    }
                } else if self.catch_algs() {
                    if matches!(key, Key::Named(Named::Space | Named::Enter)) { return self.update(Msg::CatchDone, ctx) }
                } else if key == Key::Character("x".into()) && self.revealed && matches!(self.acts(ctx), Kind::Cases | Kind::Review) {
                    return self.update(Msg::Penalty(Penalty::Dnf), ctx);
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
            Kind::Modules => "Custom",
            Kind::CatchUp => "Catch-up",
        }
    }

    /// The same where there is room to say what is done in it: a phone's title, and the list it is chosen from.
    fn called(ctx: &Ctx, kind: Kind) -> String { t(match kind { Kind::Cases if ctx.phone => "Solve cases", Kind::Blind if ctx.phone => "Blindfolded", k => Self::name_of(k) }) }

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
            _ if self.recap && self.catch_asked() => self.catch_ask(ui, ctx, out),
            _ if self.catch_algs() => self.catch_view(ui, ctx, out),
            _ if self.recap && let Some(c) = &self.course => self.course_recap(ui, ctx, c, out),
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
        let mut view = View::new(if ctx.phone && kind != Kind::Daily { Self::called(ctx, kind) } else { t("Training") }, move |ui: &mut Ui, out: &mut Vec<Msg>| {
            let progress: Option<(String, Option<f32>, String)> = match module {
                _ if let Some(p) = self.catch_progress(ctx) => Some(p),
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
            let Some((name, ratio, count)) = progress else { return body(ui, out) };
            // A recognition is pressed anywhere, to the window's very edges, but on its buttons, laid over this: done, then
            // the next case. So is an algorithm done again and again.
            let pressed = match acts { Kind::Recognition => Some(if self.revealed { Msg::Next } else { Msg::Recognised }), Kind::CatchUp => Some(Msg::CatchDone), _ => None };
            if let Some(m) = pressed.filter(|_| !self.recap) {
                let window = ui.ctx().viewport_rect();
                let mut whole = ui.new_child(egui::UiBuilder::new().max_rect(window));
                whole.set_clip_rect(window);
                if whole.interact(window, egui::Id::unique("recog-pad"), egui::Sense::click()).clicked() { out.push(m) }
            }
            ui.spacing_mut().item_spacing.y = 16.0;
            ui.horizontal(|ui| {
                ui.multiply_opacity(a);
                ui.spacing_mut().item_spacing.x = 12.0;
                if press(Look::Soft, vec![Bit::Icon(icon::CLOSE, 20.0, ink())]).width(W::Fixed(44.0)).height(44.0).padding(0.0, 0.0).show(ui).clicked() { out.push(Msg::Stop) }
                let back = !self.past.is_empty() || self.catch_begun();
                let r = press(Look::Soft, vec![Bit::Icon(icon::BACK, 18.0, if back { ink() } else { ink3() })]).width(W::Fixed(44.0)).height(44.0).padding(0.0, 0.0).enabled(back).show(ui);
                if kit::hint(r, t("Back to the one before")).clicked() { out.push(Msg::Back) }
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), egui::Sense::hover());
                let count = crate::press::galley(ui, count, 13.0, 500, ink3(), f32::INFINITY);
                let room = (line.width() - count.size().x - 12.0).max(20.0);
                // On a phone's line the bar lies under both: beside them it would take the name's room.
                let (y, under) = if ctx.phone && ratio.is_some() { (line.center().y - 6.0, true) } else { (line.center().y, false) };
                let wide = crate::press::galley(ui, name.clone(), 15.0, 600, ink(), f32::INFINITY).size().x;
                // A long name is written a little smaller before it is cut.
                let name = crate::press::galley1(ui, name, 15.0 * (room / wide.max(1.0)).clamp(0.84, 1.0), 600, ink(), room);
                let from = line.left() + name.size().x + 12.0;
                ui.painter().galley(pos2(line.left(), y - name.size().y / 2.0), name, egui::Color32::WHITE);
                let end = line.right() - count.size().x;
                ui.painter().galley(pos2(end, y - count.size().y / 2.0), count, egui::Color32::WHITE);
                if let Some(r) = ratio {
                    let (y, left, right) = if under { (line.center().y + 12.0, line.left(), line.right()) } else { (y, from, end - 12.0) };
                    kit::place(ui, Rect::from_min_max(pos2(left, y - 2.0), pos2(right.max(left), y + 2.0)), Align::Min, |ui| kit::short_bar(ui, right - left, r, acc()));
                }
            });
            body(ui, out)
        });
        view.chrome = a;
        if self.module.is_some() || zen || self.recap {
            view.solo = true;
            view.depth = self.depth;
            // As high as what lies on it, which goes with it (`follow`), less what a hold or a count has emptied.
            view.block = if self.whole(ctx) { Block::none() } else if ctx.phone && self.timed(ctx, self.module) {
                // A phone's dock stays around what lies on it, and goes out once that has.
                Block { live: Some(1.0), seen: block::going(1.0 - self.fill.value), ..Block::tall(self.high.value) }
            } else { Block { live: Some(self.fill.value), ..Block::tall(self.high.value) } };
            if self.recap && ctx.phone { view.drawer = Some(self.drawer(ctx)) }
            return view;
        }
        let wide = Self::wide(ctx);
        // A phone with nothing to review has nothing to begin.
        let idle = ctx.phone && !setting_up && !editing && kind == Kind::Review && due == 0;
        view.block = if idle || wide && kind == Kind::Modules && !editing && !setting_up { Block::default() } else { Block { start: true, ..Block::tall(if wide && (setting_up || editing || kind != Kind::Daily || routine::chosen(&ctx.store).is_empty()) { Self::sum_rest(ctx) } else if !setting_up && !editing && kind == Kind::Review { Self::review_rest(ctx) } else { 0.0 }) } };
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
            if !wide { view.lead = Some(piece(move |ui, out| Self::lead(ui, t(title), Some(leave), out))) }
        }
        if !setting_up && !editing && kind == Kind::Daily {
            let store = &ctx.store;
            let chosen = routine::chosen(store);
            if !chosen.is_empty() {
                let left = chosen.iter().filter(|m| !routine::done(store, m)).count();
                view.title = if left == 0 { t("Done for today") } else if left == chosen.len() { t("Today's training") } else { qbix_core::i18n::plural(left, "Last step", "{0} steps left") };
                let (streak, _) = routine::streak(store);
                view.say = Some(if streak > 0 { qbix_core::i18n::plural(streak as usize, "{0} day in a row", "{0} days in a row") } else { t("A new streak starts today") });
                view.block = Block::default();
            }
        }
        if !setting_up && !editing {
            if ctx.phone && kind == Kind::Modules { view.panes = [("Modules", "modules"), ("Trainings", "trainings")].into_iter().map(|(name, tab)| (t(name), Msg::Set("custom.tab", tab.into()), Self::trains(ctx) == (tab == "trainings"))).collect() }
            view.tabs = vec![(t("Daily"), Msg::Kind(Kind::Daily), kind == Kind::Daily), (t("Custom"), Msg::Kind(Kind::Modules), kind == Kind::Modules), (Self::called(ctx, Kind::Cases), Msg::Kind(Kind::Cases), kind == Kind::Cases), (t("Steps"), Msg::Kind(Kind::Steps), kind == Kind::Steps), (t("Recognition"), Msg::Kind(Kind::Recognition), kind == Kind::Recognition), (if due > 0 { format!("{} · {due}", t("Review")) } else { t("Review") }, Msg::Kind(Kind::Review), kind == Kind::Review), (Self::called(ctx, Kind::Blind), Msg::Kind(Kind::Blind), kind == Kind::Blind)];
            view.faces = Some(Box::new(move || {
                let store = &ctx.store;
                let parts = routine::chosen(store).iter().map(|m| routine::done(store, m)).collect();
                vec![Face::Day(parts, routine::streak(store).0), Face::Blocks, Face::Solve, Face::Phases, Face::Recognise, Face::Count(due), Face::Blind]
            }));
        }
        let puzzle = Self::puzzle(ctx);
        // A module being edited keeps its puzzle: its cases are of it.
        if setting_up || (!editing && matches!(acts, Kind::Cases | Kind::Recognition | Kind::Review | Kind::Modules)) {
            let (label, menu_open) = (t(&qbix_core::puzzles::puzzle(&puzzle).label), self.menu_open);
            // A phone's setup has it beside its button.
            if !ctx.phone { view.tools.push(piece(move |ui, out| if crate::picker::button(ui, label, menu_open, a) { out.push(Msg::Menu(!menu_open)) })) } else if !setting_up { view.more = Some((t("Puzzle"), label, Msg::Menu(true))) }
        }
        let round = |glyph: char, pane: Pane, tip: &'static str| -> crate::page::Piece<'a, Msg> {
            let open = self.open && self.pane == pane;
            piece(move |ui, out| {
                let r = press(if open { Look::Tonal } else { kit::tool_look() }, vec![Bit::Icon(glyph, 18.0, fade(if open { acc_ink() } else { ink3() }, a))]).width(W::Fixed(kit::tool_size())).height(kit::tool_size()).padding(0.0, 0.0).opacity(a).show(ui);
                if kit::hint(r, t(tip)).clicked() { out.push(Msg::Drawer(Some(pane))) }
            })
        };
        if !setting_up && kind == Kind::Daily { view.aside.push(round(icon::SETTINGS, Pane::Daily, "Settings")) }
        if !setting_up && !editing && matches!(acts, Kind::Cases | Kind::Recognition | Kind::Review) {
            if ctx.phone && acts != Kind::Review { view.aside.push(round(icon::SLIDERS, Pane::Options, "Options")) }
            view.aside.push(round(icon::CHART, Pane::ByCase, if acts == Kind::Recognition { "Progress" } else { "By case" }));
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

    /// The colour of each part of the daily training: none once done, all of it for the next one (or for all, the day
    /// done), then a shade less for each that follows.
    fn tones(&self, ctx: &Ctx, chosen: &[String]) -> Vec<Option<usize>> {
        let next = routine::next(&ctx.store);
        let mut after = 0;
        chosen.iter().map(|m| {
            if next.is_none() { return Some(0) }
            if next.as_ref() == Some(m) { return Some(0) }
            if routine::done(&ctx.store, m) { return None }
            after += 1;
            Some(after.min(3))
        }).collect()
    }

    /// Whether a try's case or solution is told under its time.
    fn told(&self, ctx: &Ctx, alone: bool) -> bool { self.revealed || alone || Self::solution_shown(ctx) }

    /// Whether the training running is a try timed by hand: the time, then what there is to press.
    fn timed(&self, ctx: &Ctx, module: Option<&str>) -> bool { !self.recap && !self.planned(ctx) && matches!((self.acts(ctx), module), (Kind::Average, _) | (_, Some("learn")) | (Kind::Cases | Kind::Review | Kind::Steps, None)) }

    /// How high the colour stands under a training that runs, from the window's bottom: what is said and pressed is on
    /// it, what is looked at over it.
    fn rest(&self, ctx: &Ctx, module: Option<&str>) -> f32 {
        let phone = ctx.phone;
        // What is left under what lies there, as the shell leaves it: past the system's bar.
        let foot = block::foot() + block::pad();
        if self.recap { return if phone { Self::over_rest(ctx) } else { Self::ended_rest(ctx) } }
        if self.whole(ctx) { return foot + self.whole_rest(ctx) }
        if self.timed(ctx, module) {
            let alone = module == Some("learn") && routine::today(&ctx.store).learn < routine::LEARN_ALONE;
            let words = match self.acts(ctx) {
                Kind::Average => 0.0,
                Kind::Steps => if self.answered(ctx) && !Self::beside(ctx) { self.listed() } else { 0.0 },
                // The case's name, its algorithm on as many lines as it takes.
                _ => if let Some(c) = self.current.as_deref().and_then(|id| catalog().case(id)).filter(|_| self.told(ctx, alone)) {
                    let (long, wide) = (self.alg_told(ctx, c).chars().count() as f32 * if phone { 11.6 } else { 13.0 }, (ctx.width - 2.0 * kit::margin()).max(100.0));
                    32.0 + (long / wide).ceil().max(1.0) * if phone { 28.0 } else { 33.0 }
                } else { 0.0 },
            };
            // On the desktop what is told stands beside the time.
            return if phone { foot + self.foot(ctx) + 40.0 + self.digits(ctx) * 0.74 + 30.0 + words } else { foot + self.foot(ctx) + 26.0 + self.digits(ctx) * 0.74 + 30.0 + if self.acts(ctx) == Kind::Steps { words } else if Self::narrow(ctx) && self.acts(ctx) != Kind::Average { 60.0 } else { 0.0 } };
        }
        match (self.acts(ctx), module) {
            (Kind::Blind, _) => foot + 56.0 + if !self.revealed { block::pad() } else if Self::low(ctx) { 110.0 } else { 218.0 },
            // Planned: what is asked, its solutions, found or not.
            _ if module == Some("cross") || self.planned(ctx) => foot + 56.0 + 10.0 + 32.0 + 58.0 + if self.answered(ctx) && !Self::beside(ctx) { self.listed() } else { 0.0 },
            _ => foot + self.digits(ctx) * 0.74 + 30.0 + 16.0,
        }
    }

    /// How high the room is of what there is to press under a try: what the last one is worth, then what comes next, always
    /// in the same place. The desktop keeps it whole before there is a try too: its time never moves.
    fn foot(&self, ctx: &Ctx) -> f32 {
        if self.acts(ctx) == Kind::Average || Self::low(ctx) { 44.0 } else if ctx.phone { 52.0 + if self.tried(ctx) { 8.0 + 44.0 } else { 0.0 } } else { 44.0 + 8.0 + 44.0 }
    }

    /// Whether nothing is trained nor made here, which a choice made on another device would change meanwhile.
    pub fn settled(&self, ctx: &Ctx) -> bool { ctx.store.settings.module.is_none() && self.module.is_none() && self.draft.is_none() && self.setup.is_none() && !self.zen && !self.editing }

    /// Whether there is a last try to judge.
    fn tried(&self, ctx: &Ctx) -> bool { if self.acts(ctx) == Kind::Average { self.revealed && !routine::today(&ctx.store).avg.is_empty() } else { self.last.and_then(|id| ctx.store.get(id)).is_some() } }

    /// Whether a step's solutions show: asked for, or its try made, where there are some to work out.
    fn answered(&self, ctx: &Ctx) -> bool { self.revealed && steps::has_solutions(self.target(ctx).0) }

    /// How high the solutions found are, one under the other.
    fn listed(&self) -> f32 { if self.solutions.as_ref().is_some_and(Vec::is_empty) { return 44.0 } self.solutions.as_ref().map_or(30.0, |list| list.len().min(4) as f32 * 56.0) + 14.0 }

    /// A window lower than a page is made for, a phone on its side: smaller digits, one row to press, no options to change.
    fn low(ctx: &Ctx) -> bool { !ctx.phone && ctx.height < 520.0 }

    /// A window where the buttons under a time reach beneath the words beside it, a tablet upright: the words end above them.
    fn narrow(ctx: &Ctx) -> bool { !ctx.phone && !Self::low(ctx) && ctx.width < 1000.0 }

    /// How large a try's time is written.
    fn digits(&self, ctx: &Ctx) -> f32 {
        let alone = self.acts(ctx) == Kind::Average;
        if Self::low(ctx) { return if alone { 96.0 } else { 64.0 } }
        if ctx.phone { if alone { (ctx.height * 0.176).clamp(92.0, 152.0) } else { (ctx.height * 0.115).clamp(64.0, 100.0) } } else {
            // What is told stands beside them: a window higher than wide, a tablet, keeps it its room.
            if alone { (ctx.height * 0.26).clamp(130.0, 260.0) } else { (ctx.height * 0.19).clamp(110.0, 190.0) }.min(ctx.width * 0.16)
        }
    }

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
        if Self::wide(ctx) { return self.setup_wide(ui, ctx, &s, &groups, ask, start, out) }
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
        Self::config_of(ui, "setup", out, ctx.phone.then(|| (p, self.menu_open)), start, |ui, out| {
            kit::column(ui, 0.0, |ui| head(ui, out));
            kit::column(ui, 0.0, |ui| choices(ui, out));
        });
    }

    /// How much of a set is learned already.
    fn learned_of(ctx: &Ctx, set: &qbix_core::catalog::Set) -> String {
        let learned = catalog().cases_of_set(&set.id).filter(|c| ctx.store.is_learned(&c.id)).count();
        if learned == 0 { qbix_core::i18n::plural(set.count, "{0} case", "{0} cases") } else if learned >= set.count { t("Learned") } else { tf("{0} of {1} learned", &[&learned, &set.count]) }
    }

    /// A training's settings, one column read from the top, and what starts it at their foot, under the thumb.
    fn config(ui: &mut Ui, id: &str, out: &mut Vec<Msg>, start: (String, bool, Msg), settings: impl FnOnce(&mut Ui, &mut Vec<Msg>)) { Self::config_of(ui, id, out, None, start, settings) }

    /// The same, the puzzle it is of chosen beside the button, when told: its name, and whether its menu is open.
    fn config_of(ui: &mut Ui, id: &str, out: &mut Vec<Msg>, of: Option<(String, bool)>, start: (String, bool, Msg), settings: impl FnOnce(&mut Ui, &mut Vec<Msg>)) {
        // What cannot start yet says why, in ink: the accent is for what can be pressed.
        let button = |ui: &mut Ui, out: &mut Vec<Msg>| {
            let (label, enabled, m) = start;
            let mut line = ui.max_rect();
            if let Some((name, open)) = of {
                let (pressed, rest) = crate::picker::before(ui, name, open);
                if pressed { out.push(Msg::Menu(!open)) }
                line = rest;
            }
            ui.scope_builder(egui::UiBuilder::new().max_rect(line), |ui| {
                if kit::button(if enabled { Look::Primary } else { Look::Soft }, None, label, false).width(W::Fill).height(if kit::phone() { block::LINE } else { 50.0 }).enabled(enabled).show(ui).clicked() { out.push(m) }
            });
        };
        let settings = |ui: &mut Ui, out: &mut Vec<Msg>| egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), bottom: 8, ..Margin::ZERO }).show(ui, |ui| kit::column(ui, 32.0, |ui| settings(ui, out)));
        let room = kit::rest(ui);
        // The button on the page's colour, among the controls; a phone's settings from the top.
        if kit::phone() {
            let over = Rect::from_min_max(room.min, room.max - vec2(0.0, block::float()));
            kit::place(ui, over, Align::Min, |ui| kit::scroll(ui, id, |ui| settings(ui, out)));
            block::start(ui, |ui| button(ui, out));
            return;
        }
        // A desktop's in the middle of the window, one column, its button right under it; what does not fit scrolls.
        let w = room.width().min(600.0);
        let column = |r: Rect| Rect::from_min_size(pos2(r.center().x - w / 2.0, r.top()), vec2(w, r.height()));
        // The scroll's bar beside it.
        let mut beside = column(room);
        beside.max.x += kit::bar_room() as f32;
        kit::place(ui, beside, Align::Min, |ui| kit::middle(ui, (id, "middle"), |ui| kit::scroll_upto(ui, id, (room.height() - 40.0).max(160.0).min(room.height().max(0.0)), |ui| settings(ui, out))));
        block::start(ui, |ui| {
            let r = column(ui.max_rect());
            kit::place(ui, r, Align::Min, |ui| button(ui, out));
        });
    }

    /// Cases: what the round draws from, its order, its options; started, a case at a time.
    fn cases_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let choice = self.choice(ctx);
        let (pool, learned, recommended) = (&*choice.pool, &choice.given.learned, &choice.given.recommended);
        let start = if pool.is_empty() { (t("Choose cases first"), false, Msg::Begin) } else { (tf("Train {0}", &[&qbix_core::i18n::plural(pool.len(), "{0} case", "{0} cases")]), true, Msg::Begin) };
        if Self::wide(ctx) { return self.cases_wide(ui, ctx, start, out) }
        if ctx.phone { return self.gallery(ui, pool, start.0, out) }
        Self::config(ui, "cases", out, start, |ui, out| {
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
        kit::sec(ui, t("On the screen"), None, |ui| Self::shows(ui, ctx, out));
        Self::view_settings(ui, ctx, out);
    }

    /// How high the number of cases due stands over the controls.
    /// A phone's is on its button.
    fn review_rest(ctx: &Ctx) -> f32 { if ctx.phone { 0.0 } else if Self::low(ctx) { 72.0 } else { Self::review_size(ctx) + 76.0 } }
    fn review_size(ctx: &Ctx) -> f32 { if Self::low(ctx) { 64.0 } else { (ctx.height * 0.17).clamp(90.0, 150.0) } }

    /// Review: the cases due today; started, each one as in Cases.
    fn review_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let due = self.round(ctx);
        let start = if due.is_empty() { (t("Nothing to review today"), false, Msg::Begin) } else { (tf("Review {0}", &[&qbix_core::i18n::plural(due.len(), "{0} case", "{0} cases")]), true, Msg::Begin) };
        if Self::wide(ctx) { return self.review_wide(ui, ctx, &due, start, out) }
        // How many, large on the page's colour; what they are made of over it.
        let (n, room) = (due.len(), ui.available_height());
        let said = if n == 0 { t("Every learned case is fresh. Come back tomorrow.") } else { qbix_core::i18n::plural(n, "case to review today", "cases to review today") };
        if ctx.phone && n == 0 { return kit::middle(ui, "no-review", |ui| kit::empty(ui, t("Nothing to review today"), said)) }
        if !ctx.phone {
            let edge = ui.available_rect_before_wrap().bottom() - Self::review_rest(ctx);
            let (size, low) = (Self::review_size(ctx), Self::low(ctx));
            // Over its button, wherever that is.
            let x = ui.max_rect().center().x - ui.max_rect().width().min(600.0) / 2.0;
            let y = edge + if low { 12.0 } else { 24.0 } + size * 0.37;
            kit::digits(ui, pos2(x, y), &n.to_string(), size, false, ink);
            block::over(edge + 40.0, || {
                let g = crate::press::galley(ui, said, 17.0, 500, ink3(), ui.max_rect().width());
                // Under the figure, or beside it where the window is low.
                let at = if low { pos2(x + kit::digits_width(ui, &n.to_string(), size, false) + 20.0, y + size * 0.37 + 4.0 - g.size().y) } else { pos2(x, y + size * 0.37 + 14.0) };
                ui.painter().galley(at, g, egui::Color32::WHITE);
            });
        }
        // What they are made of keeps over the colour.
        let over = Rect::from_min_max(ui.max_rect().min, pos2(ui.max_rect().right(), ui.available_rect_before_wrap().bottom() - Self::review_rest(ctx) - if ctx.phone { 0.0 } else { 14.0 }));
        kit::place(ui, over, Align::Min, |ui| Self::config(ui, "review", out, start, |ui, _| {
            // Where they come from: their sets, the largest first.
            // As many as there is room for; none in a low window, which the number fills.
            let most = (room - Self::review_rest(ctx) - 10.0) / 52.0;
            let by_set = if most < 1.0 { vec![] } else { Self::upto(Self::by_set(due.iter().filter_map(|id| catalog().case(id))), most.clamp(2.0, 7.0) as usize) };
            let top = by_set.iter().map(|x| x.1).max().unwrap_or(1) as f32;
            kit::column(ui, 6.0, |ui| for (set, n) in by_set {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), egui::Sense::hover());
                // As long as its share, and as its name at least.
                let name = crate::press::galley1(ui, t(&set), 16.0, 600, on_shade(SHADES[2]), rect.width() - 72.0);
                let bar = Rect::from_min_size(rect.min, vec2(((rect.width() - 44.0) * (0.34 + 0.66 * n as f32 / top)).max(name.size().x + 28.0), rect.height()));
                crate::shape::pebble(ui.painter(), bar, shade_of(SHADES[2]));
                ui.painter().galley(pos2(bar.left() + 14.0, bar.center().y - name.size().y / 2.0), name, egui::Color32::WHITE);
                crate::press::label_at(ui.painter(), pos2(bar.right() + 10.0, bar.center().y), egui::Align2::LEFT_CENTER, n.to_string(), 16.0, 600, ink3());
            });
        }));
    }

    /// Recognition's pace: how long each case shows, and its answer after it.
    fn pace(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let seconds = Self::seconds(ctx);
        kit::column(ui, 16.0, |ui| {
            let text = if seconds == 0 { t("No limit") } else { format!("{seconds} s") };
            if let Some(s) = kit::slider(ui, t("Time per case"), text, seconds as f32, 0.0..=20.0, 1.0) { out.push(Msg::Seconds(s as u32)) }
            // Without a limit, the next case waits to be asked for; without an answer to look at, it does not wait.
            let pauses = seconds > 0 && !Self::direct(ctx);
            fold(ui, "pause", pauses, |ui| {
                if !pauses { return }
                let pause = Self::pause(ctx).as_secs_f32();
                if let Some(s) = kit::slider(ui, t("Time between cases"), format!("{pause:.1} s"), pause, 0.0..=10.0, 0.5) { out.push(Msg::Set("training.pause", s.to_string())) }
            });
        });
    }

    /// Whether recognition asks first for the cases that take the longest to be recognised.
    fn slowest_recognised(ctx: &Ctx) -> bool { ctx.store.settings.pref("training.recog-order") == Some("slowest") }

    /// The order recognition's cases come in: their names, and the message that takes each.
    fn recog_orders(ctx: &Ctx) -> [(String, bool, Msg); 2] {
        let slowest = Self::slowest_recognised(ctx);
        [("random", "Random", !slowest), ("slowest", "Slowest first", slowest)].map(|(id, name, on)| (t(name), on, Msg::Set("training.recog-order", id.into())))
    }

    fn recog_order(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        kit::sec(ui, t("Draw order"), None, |ui| {
            let orders = Self::recog_orders(ctx);
            let items: Vec<(String, bool)> = orders.iter().map(|o| (o.0.clone(), o.1)).collect();
            if let Some(i) = kit::segments_of(ui, &items, true) { out.push(orders[i].2.clone()) }
        });
    }

    /// When a case's algorithm is looked at: the choices, what the one taken does, and the messages that take them.
    fn recog_checks(ctx: &Ctx) -> ([(String, bool, Msg); 3], String) {
        let check = Self::check(ctx);
        let all = [("after", "With", Check::After), ("never", "Without", Check::Never), ("before", "Algorithm first", Check::Before)];
        let said = match check {
            Check::After => "The algorithm shows after each case.",
            Check::Never => "Each case goes straight to the next one.",
            Check::Before => "The algorithm shows with each case.",
        };
        (all.map(|(id, name, c)| (t(name), c == check, Msg::Set("training.recog-check", id.into()))), t(said))
    }

    fn recog_check(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        kit::sec(ui, t("Verification"), None, |ui| {
            let (checks, _) = Self::recog_checks(ctx);
            let tips = ["The algorithm shows after each case.", "Each case goes straight to the next one.", "The algorithm shows with each case."];
            use crate::sketch::{Choice, Sketch, choices};
            let all = checks.iter().zip(tips).zip([Sketch::After, Sketch::Never, Sketch::Before]).map(|((c, tip), sketch)| Choice { name: c.0.clone(), tip: t(tip), on: c.1, sketch }).collect();
            if let Some(i) = choices(ui, 3, all) { out.push(checks[i].2.clone()) }
        });
    }

    /// Recognition: the time each case is shown, their order, the cases; started, flash cards.
    fn recognition_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        if ctx.phone {
            let pool = self.choice(ctx).pool.clone();
            return self.gallery(ui, &pool, tf("Recognise {0}", &[&qbix_core::i18n::plural(pool.len(), "{0} case", "{0} cases")]), out);
        }
        let pool = self.choice(ctx).pool.len();
        let start = if pool == 0 { (t("Choose cases first"), false, Msg::Begin) } else { (t("Start"), true, Msg::Begin) };
        if Self::wide(ctx) { return self.recognition_wide(ui, ctx, start, out) }
        Self::config(ui, "recognition", out, start, |ui, out| {
            Self::pace(ui, ctx, out);
            Self::recog_check(ui, ctx, out);
            Self::view_settings(ui, ctx, out);
            Self::recog_order(ui, ctx, out);
            if kit::pick(ui, t("Cases"), qbix_core::i18n::plural(pool, "{0} case", "{0} cases")) { out.push(Msg::Drawer(Some(Pane::Choose))) }
        });
    }

    /// Steps: the step and its exact number of moves; started, a state at a time.
    fn steps_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        if Self::wide(ctx) { return self.steps_config_wide(ui, ctx, out) }
        Self::config(ui, "steps", out, (t("Start"), true, Msg::Begin), |ui, out| self.step_choice(ui, ctx, out));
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

    /// Blind: the lettering; started, scrambles to memorise and their memo.
    fn blind_config(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        if Self::wide(ctx) { return self.blind_wide(ui, ctx, out) }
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
        // The case itself, turned by the random AUF as its moves would have: always without its setup, else once shown.
        let told = self.told(ctx, alone);
        let drawn = (told || !Self::setup_shown(ctx)) && !self.scramble.is_empty();
        let shown = Self::shown(ctx);
        let picture: Option<Picture> = drawn.then(|| Box::new(move |ui: &mut Ui, room: egui::Vec2| { diagram::scrambled(ui, c, &self.scramble, room, shown); }) as Picture);
        if !alone { self.live_options(ui, ctx, c, true, out) }
        let mut list = vec![];
        if !alone && !Self::solution_shown(ctx) { list.push((Look::Soft, Some(icon::EYE), if self.revealed { t("Hide case") } else { t("Reveal case") }, Msg::Reveal)) }
        list.push((if self.goes_on() { Look::Primary } else { Look::Soft }, None, t(if self.goes_on() && self.last_one(ctx) { "Finish" } else { "Next case" }), Msg::Next));
        self.stage(ui, ctx, out, picture, |ui| if told { Self::named(ui, ctx, c.said(), self.alg_told(ctx, c)) }, list);
    }

    /// A case told: its name, then its algorithm, large enough to be read while the cube is in the hands.
    fn named(ui: &mut Ui, ctx: &Ctx, name: String, alg: String) {
        let size = if ctx.phone || Self::low(ctx) || ui.available_width() < 420.0 { 22.0 } else if ui.available_width() < 620.0 { 28.0 } else { 36.0 };
        Self::named_in(ui, name, alg, size)
    }

    fn named_in(ui: &mut Ui, name: String, alg: String, size: f32) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            tx(ui, name, 18.0, 600, ink3());
            tx(ui, alg, size, 600, ink());
        });
    }

    /// A case's algorithm as it stands, turned by its AUF: that turn undone first.
    fn alg_told(&self, ctx: &Ctx, c: &Case) -> String {
        let alg = Self::alg_of(ctx, c);
        if self.auf.is_empty() { return alg }
        // On a last layer, a first turn of the whole cube about U is a turn of the top: one turn shown.
        let ll = matches!(c.stage.as_str(), "OLL" | "PLL" | "COLL" | "ZBLL" | "OLLCP" | "ELL" | "CLL" | "Parity");
        match qbix_core::alg::lead_auf(&alg, &self.auf, ll) { (lead, rest) if lead.is_empty() => rest, (lead, rest) => format!("({lead}) {rest}") }
    }

    /// What there is to press after a try, side by side, sharing the width of a phone.
    fn actions(ui: &mut Ui, list: Vec<(Look, Option<char>, String, Msg)>, out: &mut Vec<Msg>) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let w = if kit::phone() { (ui.available_width() - 8.0 * (list.len() - 1) as f32) / list.len() as f32 } else { 190.0 };
            for (look, glyph, name, m) in list {
                if kit::button(look, glyph, name, false).width(W::Fixed(w)).height(if kit::phone() { 52.0 } else { 44.0 }).show(ui).clicked() { out.push(m) }
            }
        });
    }

    /// A step to solve: the state on a cube under the time, its shortest solutions on demand.
    fn steps_zen(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (spec, _) = self.target(ctx);
        // The state to solve over the time, as large as the room lets it be, as a case is: turned by a drag.
        let (beside, answered) = (Self::beside(ctx), self.answered(ctx));
        let picture: Option<Picture> = (!self.scramble.is_empty()).then(|| Box::new(move |ui: &mut Ui, room: egui::Vec2| self.state_cube(ui, room, beside && answered)) as Picture);
        let mut list = vec![];
        if steps::has_solutions(spec) { list.push((Look::Soft, Some(icon::EYE), if self.revealed { t("Hide") } else { t("Solutions") }, Msg::Reveal)) }
        list.push((if self.goes_on() { Look::Primary } else { Look::Soft }, None, t(if self.goes_on() && self.last_one(ctx) { "Finish" } else { "New state" }), Msg::Next));
        self.stage(ui, ctx, out, picture, |ui| if answered && !beside { self.solutions_list(ui) }, list);
    }

    /// Whether the window is wide enough for the solutions to stand beside the cube, which then keeps its size.
    fn beside(ctx: &Ctx) -> bool { !ctx.phone && ctx.width - (ctx.height - 300.0) > 700.0 }

    /// A state on a cube, as large as `room` lets it be, with its solutions on its right when `told`.
    fn state_cube(&self, ui: &mut Ui, room: egui::Vec2, told: bool) {
        let right = ui.max_rect().right();
        let cube = diagram::turnable(ui, 3, &self.scramble, room).rect;
        if !told { return }
        let slot = Rect::from_min_max(pos2(cube.right() + 24.0, cube.top()), pos2(right.min(cube.right() + 384.0), cube.bottom()));
        // Its own layer of the layout: what stands beside the cube does not count in the room under it.
        let mut side = ui.new_child(egui::UiBuilder::new().max_rect(slot).layout(egui::Layout::top_down(Align::Center)));
        kit::middle(&mut side, "solutions", |ui| self.solutions_list(ui));
    }

    /// The shortest solutions of the state, or that they are searched.
    fn solutions_list(&self, ui: &mut Ui) {
        let room = ui.available_height();
        match &self.solutions {
            // Beside a small cube, the first ones alone, without their rows.
            Some(list) if room < 200.0 && !kit::phone() => for (m, _) in list.iter().take(((room / 30.0) as usize).clamp(1, 4)) { tx1(ui, steps::held(m), 17.0, 600, ink()); },
            Some(list) => { ui.allocate_ui(vec2(ui.available_width().min(420.0), 0.0), |ui| kit::rows(ui, |ui| for (m, slot) in list.iter().take(4) { kit::alg_line(steps::held(m)).value(slot.clone()).show(ui); })); }
            None => { kit::small(ui, t("Searching the shortest solutions…")); }
        }
    }

    /// A scramble to memorise: the cube in the middle, its memo once asked, the next one under the thumb.
    fn blind_zen(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        self.focus(
            ui,
            ctx,
            out,
            |ui, room| {
                if !self.scramble.is_empty() {
                    let mut cube = qbix_core::cube::Cube::solved(3);
                    cube.apply(&self.scramble);
                    let setup = format!("{} {}", self.scramble, qbix_core::alg::upright(&cube).unwrap_or_default());
                    diagram::turnable(ui, 3, &setup, room);
                }
            },
            |ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                if self.revealed && !self.scramble.is_empty() {
                    let m = qbix_core::bld::memo(&self.scramble);
                    let turned = |p: &qbix_core::bld::Part| if p.turned.is_empty() { t("None") } else { p.turned.iter().collect::<String>() };
                    let part = |ui: &mut Ui, name: String, p: &qbix_core::bld::Part| {
                        kit::small(ui, name);
                        tx(ui, qbix_core::bld::pairs(&p.targets).join(" · "), 18.0, 600, ink());
                    };
                    let both = [(t("Edges"), &m.edges), (t("Corners"), &m.corners)];
                    if Self::low(ctx) { ui.columns_const(|uis: &mut [Ui; 2]| for (ui, (name, p)) in uis.iter_mut().zip(both) { part(ui, name, p) }) } else { for (name, p) in both { part(ui, name, p) } }
                    kit::small(ui, format!("{} {} · {} {} · {} {}", t("Edges flipped in place"), turned(&m.edges), t("Corners twisted in place"), turned(&m.corners), t("Parity"), if m.edges.parity || m.corners.parity { t("Yes") } else { t("No") }));
                }
            },
            56.0,
            |ui, out| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let w = (ui.available_width().min(460.0) - 10.0) / 2.0;
                    if kit::button(Look::Soft, Some(icon::EYE), if self.revealed { t("Hide memo") } else { t("Reveal memo") }, false).width(W::Fixed(w)).height(56.0).show(ui).clicked() { out.push(Msg::Reveal) }
                    if kit::button(Look::Primary, None, t("Next scramble"), false).width(W::Fixed(w)).height(56.0).show(ui).clicked() { out.push(Msg::Next) }
                });
            },
        );
    }

    /// After a try, a press brings the next case instead of starting a time: what the pad says and lights.
    pub fn goes_on(&self) -> bool { self.timer.phase == Phase::Stopped && self.revealed }

    /// Whether the try just made was the last one asked: what comes next is the end.
    fn last_one(&self, ctx: &Ctx) -> bool { self.ended || self.reached(ctx) }

    fn next_hint(&self, ui: &Ui, ctx: &Ctx) -> String {
        // A recognition is pressed anywhere, which nothing else would say.
        if self.acts(ctx) == Kind::Recognition && kit::touched(ui) { return t(if self.last_one(ctx) { "Tap anywhere to finish" } else { "Tap anywhere for the next one" }) }
        t(match (self.last_one(ctx), kit::touched(ui)) {
            (false, true) => "Tap for the next one",
            (false, false) => "Press Space for the next one",
            (true, true) => "Tap to finish",
            (true, false) => "Press Space to finish",
        })
    }

    fn pad_hint(&self, ui: &Ui, ctx: &Ctx) -> String { if self.goes_on() { self.next_hint(ui, ctx) } else { kit::pad_hint(ui, self.timer.phase) } }

    /// What the last try is worth, a penalty or nothing.
    fn judged(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let average = self.acts(ctx) == Kind::Average;
        let Some(penalty) = (if average { routine::today(&ctx.store).avg.last().map(|x| x.1) } else { self.last.and_then(|id| ctx.store.get(id)).map(|s| s.penalty) }) else { return };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            // A case not finished is a case missed.
            let missed = if matches!(self.acts(ctx), Kind::Cases | Kind::Review) { t("Missed") } else { "DNF".into() };
            for (label, p) in [("+2".to_string(), Penalty::Plus2), (missed, Penalty::Dnf)] {
                let on = penalty == p;
                let w = (crate::press::width(ui, &label, 14.0, 600) + 20.0).max(64.0);
                if press(if on { Look::Primary } else { Look::Soft }, vec![Bit::Text(label, 14.0, 600, if on { on_acc() } else { ink2() })]).width(W::Fixed(w)).height(44.0).padding(0.0, 0.0).show(ui).clicked() { out.push(if average { Msg::AvgPenalty(p) } else { Msg::Penalty(p) }) }
            }
            let w = if kit::phone() { W::Fixed(ui.available_width()) } else { W::Shrink };
            if press(Look::Soft, vec![Bit::Text(t("Delete last try"), 14.0, 600, ink2())]).width(w).height(44.0).show(ui).clicked() { out.push(if average { Msg::AvgDelete } else { Msg::Delete }) }
        });
    }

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
            Pane::Options => t("Options"),
            Pane::Figures => t("Progress"),
        };
        let sub = match pane {
            Pane::Sets(_) | Pane::Daily | Pane::Options | Pane::Figures => None,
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
            Pane::Options => self.options_sheet(ui, ctx, out),
            Pane::Figures => self.figures_sheet(ui, ctx),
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
        Drawer { wide: matches!(pane, Pane::Set(_)), open: self.open, key: format!("{:?}", self.pane), title, sub, back, from: None, close: Msg::Drawer(None), body }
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
            "choose-foot",
            16.0,
            out,
            |ui, out| kit::row(ui, 8.0, |ui| {
                if kit::button(Look::Soft, None, t("Clear"), false).height(48.0).padding(20.0, 0.0).enabled(!pool.is_empty()).show(ui).clicked() { out.push(Msg::Pool(vec![])) }
                Self::confirm(ui, &choice, out);
            }),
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

    /// What ends the choice of the cases, kept as it is made: back to the training, on them.
    fn confirm(ui: &mut Ui, choice: &Choice, out: &mut Vec<Msg>) {
        if kit::button(Look::Primary, None, t("Confirm the choice"), false).width(W::Fill).height(48.0).enabled(!choice.pool.is_empty()).show(ui).clicked() { out.push(Msg::Drawer(None)) }
    }

    /// A set's cases, each chosen or not by a press on its tile; the whole set at once over them.
    fn set_view(&self, ui: &mut Ui, ctx: &Ctx, id: &'static str, out: &mut Vec<Msg>) {
        let choice = self.choice(ctx);
        kit::with_foot(ui, "set-foot", 16.0, out, |ui, out| Self::confirm(ui, &choice, out), |ui, out| Self::set_cases(ui, ctx, id, &choice, out));
    }

    fn set_cases(ui: &mut Ui, ctx: &Ctx, id: &'static str, choice: &Choice, out: &mut Vec<Msg>) {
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

    /// The daily training: today's parts in their order, what each asks for and how far it is, the streak over them;
    /// the start at the foot. What they are is set up in the setup, changed in the settings' pane.
    fn daily_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) { crate::swap::swap(ui, "daily", routine::chosen(&ctx.store).is_empty(), None, |ui| self.day(ui, ctx, out)) }

    fn day(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let store = &ctx.store;
        let chosen = routine::chosen(store);
        if chosen.is_empty() {
            let start = (t("Set up the training"), true, Msg::SetupOpen);
            if Self::wide(ctx) { return Self::day_wide(ui, ctx, start, out) }
            return Self::config(ui, "daily", out, start, |ui, _| kit::column(ui, 8.0, |ui| {
                kit::h2(ui, t("Choose your modules"));
                kit::small(ui, t("A few minutes a day, a step at a time."));
            }));
        }
        // The page is the list: the parts done, folded; the next one, large; those that follow, each a shade less.
        let tones = self.tones(ctx, &chosen);
        let all = routine::next(store).is_none();
        let [yesterday, week, _] = routine::evolution(store);
        let mean = routine::today(store).average().filter(|_| routine::done(store, "avg"));
        let average = chosen.iter().any(|m| m == "avg") && (mean.is_some() || yesterday.is_some() || week.is_some());
        // The next one's name, as large as it is, on as many lines as it takes.
        let lines = |m: &str| if ctx.phone { crate::press::galley(ui, routine::name(store, m), 28.0, 600, ink(), ui.available_width() - 2.0 * (kit::margin() + 24.0)).size().y } else { 0.0 };
        let least: Vec<f32> = chosen.iter().zip(&tones).map(|(m, tone)| match tone { None => 60.0, Some(0) if !all => 190.0 + (lines(m) - 38.0).max(0.0), _ => 84.0 }).collect();
        let figures = if average { 132.0 } else { 0.0 };
        let need: f32 = least.iter().sum::<f32>() + figures;
        // What the window leaves is shared by those to come, the next one more than the others.
        let share = |i: usize| match tones[i] { None => 0.0, Some(0) if !all => 1.8, _ => 1.0 };
        let spare = ((ui.available_height() - need) / (0..chosen.len()).map(share).sum::<f32>().max(1.0)).clamp(0.0, 90.0);
        let mut parts: Vec<(String, Option<usize>, f32)> = chosen.iter().enumerate().map(|(i, m)| {
            (m.clone(), tones[i], least[i] + spare * share(i))
        }).collect();
        // One taken away, in the settings, folds where it was; one more unfolds in its place.
        let (kept, now) = (egui::Id::unique("daily-parts"), ui.ctx().cumulative_frame_nr());
        let before: Option<Vec<(String, Option<usize>)>> = ui.data(|d| d.get_temp::<(u64, Vec<(String, Option<usize>)>)>(kept)).filter(|b| b.0 + 1 >= now && !crate::turn::arrives()).map(|b| b.1);
        for (i, (m, tone)) in before.iter().flatten().enumerate() { if !chosen.contains(m) { parts.insert(i.min(parts.len()), (m.clone(), *tone, 0.0)) } }
        kit::wide_scroll(ui, "daily", |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            parts.retain(|(m, tone, h)| {
                let id = ("part-h", m);
                if before.as_ref().is_some_and(|b| !b.iter().any(|x| x.0 == *m)) { follow(ui, id, 0.0); }
                let now = follow(ui, id, *h).max(0.0);
                if *h == 0.0 && now < 0.5 { return false }
                ui.scope(|ui| {
                    // Not whole yet, or not any more: it does not go over the next one.
                    if now < h.max(60.0) - 0.5 { ui.set_clip_rect(ui.clip_rect().intersect(Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), now)))) }
                    if self.part(ui, ctx, m, *tone, all, now) { out.push(Msg::Start(Some(m.clone()))) }
                });
                true
            });
            let h = follow(ui, "part-figures", if average { figures } else { 0.0 });
            if h > 0.5 {
                let tone = tones.last().copied().flatten().unwrap_or(3);
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
                let shade = follow(ui, "figures-tone", TONES[tone]);
                let rect = rect.shrink2(vec2(kit::margin(), 4.0));
                crate::shape::pebble(ui.painter(), rect, shade_of(shade));
                on_tone(tone, || kit::place(ui, rect.shrink2(vec2(24.0, 12.0)), Align::Min, |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(rect));
                    ui.spacing_mut().item_spacing.y = 8.0;
                    tx(ui, tf("Ao{0} of the day", &[&routine::avg_n(store)]), 15.0, 600, ink());
                    kit::stats(ui, vec![(t("Today"), fmt_time(mean)), (t("Yesterday"), fmt_time(yesterday)), (t("Last 7 days"), fmt_time(week))]);
                }));
            }
        });
        ui.data_mut(|d| d.insert_temp(kept, (now, parts.into_iter().map(|p| (p.0, p.1)).collect::<Vec<_>>())));
    }

    /// A part of today's training, a pebble across the page: what it is and asks for today, how far it is. The next to do
    /// stands out, its button in it; pressing one starts it.
    fn part(&self, ui: &mut Ui, ctx: &Ctx, m: &str, tone: Option<usize>, all: bool, h: f32) -> bool {
        let store = &ctx.store;
        let own = modules::find(store, m);
        let (n, of) = routine::progress(store, m);
        let finished = n >= of;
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
        let count = if (m == "recog" && minutes) || own.is_some_and(|m| m.minutes) { format!("{} / {} min", n / 60, of / 60) } else { format!("{n} / {of}") };
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
        let r = ui.interact(rect, egui::Id::unique(("part", m)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, routine::name(store, m)));
        let (over, down) = crate::press::springs(ui, r.id, r.hovered() && !crate::system::android(), r.is_pointer_button_down_on());
        let mut pressed = r.clicked();
        let shade = follow(ui, ("part-tone", m), tone.map_or(0.0, |i| TONES[i]));
        let next = tone == Some(0) && !all;
        let draw = |ui: &mut Ui| {
            let ground = if tone.is_none() { mix(sunken(), shade_of(1.0), shade) } else { shade_of(shade) };
            crate::shape::pebble(ui.painter(), rect.shrink2(vec2(kit::margin(), 4.0)), mix(ground, ink(), 0.04 * over + 0.08 * down));
            // The next one says more, one done less: its words change as it does.
            kit::place(ui, rect, Align::Min, |ui| crate::swap::swap(ui, ("part-words", m), (next, tone.is_none()), None, |ui| {
                let inset = kit::margin() + if ctx.phone { 24.0 } else { 36.0 };
                let (left, right) = (rect.left() + inset, rect.right() - inset);
                let p = ui.painter().clone();
                let counted = |y: f32, colour: Color| if finished {
                    kit::icon_at(&p, pos2(right - 9.0, y), icon::CHECK, 20.0, colour);
                    26.0
                } else { crate::press::label_at(&p, pos2(right, y), egui::Align2::RIGHT_CENTER, &count, 15.0, 600, colour).width() };
                if next {
                    // Large, its button under it, as far from the top as from the bottom of its band.
                    let name = crate::press::galley(ui, routine::name(store, m), if ctx.phone { 28.0 } else { 34.0 }, 600, ink(), right - left);
                    let what = crate::press::galley(ui, detail, 16.0, 500, ink3(), right - left - 70.0);
                    let all = name.size().y + 4.0 + what.size().y + 16.0 + 48.0;
                    let y = rect.top() + ((rect.height() - all) / 2.0).max(8.0);
                    let (a, b) = (y + name.size().y + 4.0, y + name.size().y + 4.0 + what.size().y + 16.0);
                    ui.painter().galley(pos2(left, y), name, egui::Color32::WHITE);
                    counted(a + what.size().y / 2.0, ink3());
                    ui.painter().galley(pos2(left, a), what, egui::Color32::WHITE);
                    let begun = routine::chosen(store).iter().any(|m| routine::progress(store, m).0 > 0);
                    let label = t(if n > 0 { "Continue" } else if begun { "Next" } else { "Start" });
                    let w = if ctx.phone { right - left } else { 240.0 };
                    pressed |= press(Look::Primary, vec![Bit::Text(label, 16.0, 600, on_acc())]).id(("part-go", m)).show_at(ui, Rect::from_min_size(pos2(left, b), vec2(w, 48.0))).clicked();
                } else if tone.is_none() {
                    // Done: folded to its name.
                    crate::press::label_at(&p, pos2(left, rect.center().y), egui::Align2::LEFT_CENTER, routine::name(store, m), 17.0, 500, ink3());
                    counted(rect.center().y, ok());
                } else {
                    let w = counted(rect.center().y, if finished { ink() } else { ink2() });
                    let name = crate::press::galley1(ui, routine::name(store, m), 18.0, 600, ink(), right - left - w - 14.0);
                    let what = crate::press::galley1(ui, detail, 14.0, 500, ink3(), right - left - w - 14.0);
                    let y = rect.center().y - (name.size().y + 1.0 + what.size().y) / 2.0;
                    let under = y + name.size().y + 1.0;
                    ui.painter().galley(pos2(left, y), name, egui::Color32::WHITE);
                    ui.painter().galley(pos2(left, under), what, egui::Color32::WHITE);
                }
            }));
        };
        match tone { Some(i) => on_tone(i, || draw(ui)), None => draw(ui) }
        pressed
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

    /// The end of a training: what it tells, then its buttons (a name, its look and what it does each), always in sight.
    /// In the middle of a desktop's window, the buttons under the thumb on a phone; what does not fit scrolls.
    fn ending(ui: &mut Ui, id: &str, buttons: Vec<(String, Look, Msg)>, out: &mut Vec<Msg>, tells: impl FnOnce(&mut Ui)) {
        let room = kit::rest(ui);
        // The buttons lie on the page's colour, what is told stops over it.
        kit::place(ui, room, Align::Min, |ui| kit::with_foot(ui, (id, "foot"), block::pad() + 10.0, out, |ui, out| lying(ui, |ui| kit::row(ui, 8.0, |ui| {
            let w = (ui.available_width() - 8.0 * (buttons.len() - 1) as f32) / buttons.len() as f32;
            for (name, look, m) in buttons {
                if kit::button(look, None, name, false).width(W::Fixed(w)).height(50.0).show(ui).clicked() { out.push(m) }
            }
        })), |ui, _| kit::scroll(ui, id, |ui| egui::Frame::new().inner_margin(Margin { bottom: 8, ..Margin::ZERO }).show(ui, |ui| kit::column(ui, 28.0, tells)))));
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
        if !ctx.phone {
            let (kept, solved) = (m.kind == "recognition", self.solved(ctx));
            return self.module_end(ui, ctx, m.title(), if kept { &self.tries } else { &solved }, kept, buttons, out);
        }
        let (kept, solved) = (m.kind == "recognition", self.solved(ctx));
        self.over(ui, ctx, m.title(), if kept { &self.tries } else { &solved }, kept, false, buttons, out);
    }

    /// The solves of the module just run as they are now: one deleted is out, a penalty counts.
    fn solved(&self, ctx: &Ctx) -> Vec<training::RecogTry> { self.solves.iter().filter_map(|id| ctx.store.get(*id)).filter_map(|s| Some((s.case_id.map_or_else(String::new, |c| c.to_string()), s.value()? as u64, false))).collect() }

    /// Between two modules of a training, and at its end: each of them and what it came to, then the figures of the one
    /// just run. The next one starts when it is asked for: one may need to breathe, or to take the cube up again.
    fn course_recap(&self, ui: &mut Ui, ctx: &Ctx, c: &Course, out: &mut Vec<Msg>) {
        let short = |n: String| if ctx.phone && n.chars().count() > 10 { t("Next") } else { tf("Next: {0}", &[&n]) };
        let buttons = match c.next() {
            Some(m) => vec![(t("Stop here"), Look::Soft, Msg::Stop), (short(m.title()), Look::Primary, Msg::Onward)],
            None => vec![(t("Done"), Look::Soft, Msg::Stop), (t("Start again"), Look::Primary, Msg::Run(c.training.id.clone()))],
        };
        // The module just left, but when nothing was done of it.
        let last = ctx.store.settings.module.as_ref().filter(|_| c.told.get(c.at).is_some_and(Option::is_some));
        if !ctx.phone { return self.course_end(ui, ctx, c, last, buttons, out) }
        let (kept, solved) = (last.is_some_and(|m| m.kind == "recognition"), self.solved(ctx));
        self.over(ui, ctx, last.map_or_else(|| c.training.name.clone(), Module::title), if kept { &self.tries } else { &solved }, kept, c.next().is_some(), buttons, out);
    }

    /// The modules of a training, how far it is among them, and what each came to.
    fn course_list(ui: &mut Ui, c: &Course) {
        let s = c.spent.as_secs();
        kit::sec(ui, format!("{} · {}:{:02}", tf("{0} of {1}", &[&(c.at + 1).min(c.modules.len()), &c.modules.len()]), s / 60, s % 60), None, |ui| kit::rows(ui, |ui| for (i, m) in c.modules.iter().enumerate() {
            let line = kit::line(m.title()).sub(Self::summary(m));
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
        if Self::wide(ctx) { return self.modules_wide(ui, ctx, out) }
        if ctx.phone { return self.custom(ui, ctx, out) }
        let (own, trainings) = (&ctx.store.settings.modules, &ctx.store.settings.trainings);
        Self::config(ui, "modules", out, (t("Create a module"), true, Msg::ModuleEdit(None)), |ui, out| {
            let card = |ui: &mut Ui, out: &mut Vec<Msg>, id: &str, glyph: char, name: String, about: String, edit: &str, (start, change): (Msg, Msg)| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let lines = Bit::Lines(vec![(name, 15.0, 600, ink()), (about, 13.0, 400, ink3())], 2.0);
                    if press(Look::Chip { on: false }, vec![Bit::Icon(glyph, 18.0, acc_ink()), lines, Bit::Fill]).width(W::Fixed(ui.available_width() - 52.0)).height(None).padding(14.0, 12.0).id(("module", id)).show(ui).clicked() { out.push(start) }
                    let r = press(Look::Soft, vec![Bit::Icon(icon::PENCIL, 16.0, ink2())]).width(W::Fixed(44.0)).height(44.0).padding(0.0, 0.0).id(("module-edit", id)).show(ui);
                    if kit::hint(r, t(edit)).clicked() { out.push(change) }
                });
            };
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
            let mut row = |ui: &mut Ui, m: &Module, about: String| card(ui, out, &m.id, Self::glyph(m), m.title(), about, if m.id.starts_with("ready:") { "Make it mine" } else { "Edit" }, (Msg::Start(Some(m.id.clone())), Msg::ModuleEdit(Some(m.id.clone()))));
            kit::sec(ui, t("My modules"), None, |ui| {
                if own.is_empty() { kit::small(ui, t("Yours will be here: made from nothing, or from one of those below.")); }
                kit::column(ui, 8.0, |ui| for m in own { row(ui, m, Self::summary(m)) });
            });
            kit::sec(ui, t("Ready to go"), None, |ui| {
                kit::column(ui, 8.0, |ui| for (m, about) in modules::ready(&Self::puzzle(ctx)) { row(ui, &m, t(about)) });
            });
        });
    }

    /// A training being made or changed: its name, its modules in their order, and those it can take, one made on the spot
    /// among them.
    fn training_editor(&self, ui: &mut Ui, ctx: &Ctx, d: &Training, out: &mut Vec<Msg>) {
        if Self::wide(ctx) { return self.training_wide(ui, ctx, d, out) }
        let kept = ctx.store.settings.trainings.iter().any(|x| x.id == d.id);
        let save = if d.modules.is_empty() { (t("Add a module first"), false, Msg::TrainingSave) } else { (t("Save"), true, Msg::TrainingSave) };
        Self::config(ui, "training-editor", out, save, |ui, out| {
            let change = |out: &mut Vec<Msg>, f: &dyn Fn(&mut Training)| {
                let mut new = d.clone();
                f(&mut new);
                out.push(Msg::TrainingDraft(Box::new(new)));
            };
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
        });
    }

    /// A module's settings, all of them: its name, what it trains and on what, how it goes, what ends it, and whether
    /// it is part of the daily training.
    fn editor_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(m) = &ctx.store.settings.module else { return };
        if Self::wide(ctx) { return self.editor_wide(ui, ctx, m, out) }
        let pools = self.pools(ctx, m);
        let of = &pools[FROM.iter().position(|f| f.0 == m.from).unwrap_or(0)];
        let empty = m.has_cases() && m.from == "picked" && of.is_empty();
        let save = if empty { (t("Choose cases first"), false, Msg::ModuleSave) } else { (t("Save"), true, Msg::ModuleSave) };
        Self::config(ui, "module-editor", out, save, |ui, out| {
            let change = |out: &mut Vec<Msg>, f: &dyn Fn(&mut Module)| {
                let mut new = m.clone();
                f(&mut new);
                out.push(Msg::ModuleDraft(Box::new(new)));
            };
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
            fold(ui, "module-kind", m.kind.as_str(), |ui| match m.kind.as_str() {
                "recognition" => {
                    Self::pace(ui, ctx, out);
                    Self::recog_check(ui, ctx, out);
                    Self::view_settings(ui, ctx, out);
                    Self::recog_order(ui, ctx, out);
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
        });
    }

    /// The end of a recognition: its figures, then done or again.
    fn recog_recap(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let buttons = vec![(t("Done"), Look::Soft, Msg::Stop), (t("Start again"), Look::Primary, Msg::Begin)];
        if !ctx.phone { return self.module_end(ui, ctx, t("Recognition"), &self.tries, true, buttons, out) }
        self.over(ui, ctx, t("Recognition"), &self.tries, true, false, buttons, out);
    }

    /// The times of some tries: their ends, each with its case, their middle, and how many were missed.
    fn times(tries: &[training::RecogTry], r: &training::Recognition) -> Vec<(String, String)> {
        let time = |ms: f64| fmt_time(Some(ms));
        // Of several cases, which one it was.
        let of = |name: &str, ms: f64| {
            let case = tries.iter().find(|x| x.1 as f64 == ms).and_then(|x| catalog().case(&x.0)).filter(|c| tries.iter().any(|x| x.0 != c.id));
            case.map_or_else(|| t(name), |c| format!("{} · {}", t(name), c.said()))
        };
        vec![(of("Best", r.best), time(r.best)), (of("Slowest", r.worst), time(r.worst)), (t("Median"), time(r.median)), (t("Missed"), format!("{} / {}", r.out, r.count))]
    }

    /// The session just made, as it was kept, beside those before; nothing when it is no recognition (`kept`).
    fn compared(&self, ctx: &Ctx, tries: &[training::RecogTry], r: &training::Recognition, kept: bool) -> std::rc::Rc<Compared> {
        if !kept { return Default::default() }
        self.compared.get(ctx, tries.len(), || {
            // What was missed in it may have been made up for since.
            let mut before = ctx.store.recognition.iter();
            while before.next_back().is_some_and(|s| s.tries != tries) {}
            Compared {
                changes: training::recog_changes(before, tries).into_iter().filter_map(|(id, by)| Some((catalog().case(id)?.id.as_str(), by))).collect(),
                sessions: training::recog_past(ctx.store.recognition.iter(), LAST, |c| r.groups.iter().any(|g| g.0 == c.set)),
            }
        })
    }

    /// Recognition as it goes over the sessions, whenever it is asked: the mean of each, then the groups and the cases
    /// to improve by their last tries.
    fn recog_progress(&self, ui: &mut Ui, ctx: &Ctx) {
        let puzzle = Self::puzzle(ctx);
        let progress = self.progress.get(ctx, puzzle.clone(), || {
            let r = training::recognition(&training::recog_now(ctx.store.recognition.iter(), &puzzle))?;
            Some((r, Compared { changes: vec![], sessions: training::recog_past(ctx.store.recognition.iter(), LAST, |c| c.puzzle() == puzzle) }))
        });
        let Some((r, by)) = &*progress else {
            return kit::middle(ui, "recog-progress", |ui| kit::empty(ui, t("No attempt yet"), t("Each case's figures show here once trained.")));
        };
        kit::scroll(ui, "recog-progress", |ui| {
            egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), ..Margin::ZERO }).show(ui, |ui| kit::column(ui, 28.0, |ui| {
                kit::stats(ui, vec![(t("Mean"), fmt_time(Some(r.mean))), (t("Median"), fmt_time(Some(r.median))), (t("Best"), fmt_time(Some(r.best)))]);
                Self::past_bars(ui, &by.sessions, 120.0);
                Self::groups_list(ui, 0.0, r, &by.changes);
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

    /// The groups from the fastest to the slowest, each a bar as long as its mean, its name in it; those slower than the
    /// mean of all have the colour whole. As tall as `tall` lets them all be seen
    /// (0: as they come); under how many tries each is of, what it gained or lost where `changes` knows.
    fn groups_list(ui: &mut Ui, tall: f32, r: &training::Recognition, changes: &[(&str, f64)]) {
        let longest = r.groups.last().map_or(1.0, |g| g.2.max(1.0));
        let h = if tall > 0.0 { ((tall - LABEL + 6.0) / r.groups.len() as f32 - 6.0).floor().clamp(28.0, 60.0) } else { 42.0 };
        let (small, large) = if h < 46.0 { (15.0, 17.0) } else { (17.0, 20.0) };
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
                // One line alone holds: what it gained says more.
                Some((by, colour)) if h < 38.0 => { label(rect.right_center(), egui::Align2::RIGHT_CENTER, by, 14.0, 600, colour()); }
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

    fn recap_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let title = if routine::next(&ctx.store).is_none() && !routine::chosen(&ctx.store).is_empty() { t("Done for today") } else { t("Training") };
        // What follows today, started only when asked.
        let buttons = Self::then_next(ctx);
        if !ctx.phone { return self.day_end(ui, ctx, title, buttons, out) }
        self.over(ui, ctx, title, &self.tries, true, routine::next(&ctx.store).is_some(), buttons, out);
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

    /// The room left under what is over it, whose foot it follows: a scramble on one more line, a row of choices on one less
    /// push nothing at once.
    fn under<'a>(ui: &'a mut Ui, id: &str) -> Ui {
        let (room, id) = (kit::rest(ui), egui::Id::unique(("training-top", id)));
        if crate::turn::arrives() { ui.data_mut(|d| { d.remove::<Spring>(id); }) }
        let top = kit::glide(ui.ctx(), id, room.top(), Some(room.top()), Spring::dialog);
        ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(room.left(), top), room.max)).layout(egui::Layout::top_down(Align::Min)))
    }

    /// Whether what changes does it at once: a time runs, or has just stopped.
    fn cuts(&self) -> bool { self.focus.value > 0.5 }

    /// A try laid out as on the timer: the scramble at the top, what is looked at in the room under it, and on the page's
    /// colour the time, what is told of it, what there is to press (`list`). All of it is the pad. What lies on the colour
    /// goes and comes with it as a hold empties it and a stop fills it again: the time alone stays, never moving.
    fn stage(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>, picture: Option<Picture>, told: impl FnOnce(&mut Ui), list: Vec<(Look, Option<char>, String, Msg)>) {
        let a = self.chrome();
        let running = matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready);
        let average = self.acts(ctx) == Kind::Average;
        let last = if average { routine::today(&ctx.store).avg.last().filter(|_| self.revealed).map(|&(ms, p)| fmt_solve(ms, p)) } else { self.last.and_then(|id| ctx.store.get(id)).map(|s| fmt_solve(s.time_ms, s.penalty)) };
        let mut ui = Self::under(ui, "stage");
        let top = ui.cursor().min;
        // The case is drawn in place of the moves that make it, when its setup is not shown. A step's state comes with
        // its moves: they are what scrambles the cube.
        self.scrambled(&mut ui, ctx, picture.is_none() || self.acts(ctx) == Kind::Steps || Self::setup_shown(ctx), a);
        ui.add_space(8.0);
        let ui = &mut Self::under(&mut ui, "picture");
        let room = kit::rest(ui);
        // Where the colour's edge is, and where it is going: what stands over it is as large as it will be.
        let bottom = ui.ctx().viewport_rect().bottom();
        let (edge, to) = (bottom - self.high.value, bottom - self.high.target);
        let one = if list.is_empty() { 0.0 } else if ctx.phone { 52.0 } else { 44.0 };
        let next = Rect::from_min_max(pos2(room.left(), room.bottom() - one), room.max);
        // What the last try is worth: over what comes next, or after it where the window is low.
        let judge = if Self::low(ctx) && one > 0.0 { Rect::from_min_max(pos2(room.left() + list.len() as f32 * 198.0 + 8.0, next.top()), next.max) } else { Rect::from_min_max(pos2(room.left(), next.top() - if one > 0.0 { 8.0 } else { 0.0 } - 44.0), pos2(room.right(), next.top())) };
        let tried = self.tried(ctx);
        let (began, ended) = kit::hold(ui, Rect::from_min_max(top, pos2(room.right(), if tried { judge.top() } else { next.top() } - 8.0)), "module-pad");
        // How what is trained has gone: on the colour beside the time or, where that has no room, steps on its edge, as the
        // timer's, which leave as the try is held.
        let (tries, just) = self.tries_shown(ctx);
        let share = Self::steps_room(ctx, room, 0.36, Self::aside(ctx, room, self.digits(ctx)), edge, room.bottom()).map(|_| 0.36);
        let standing = if share.is_none() && !tries.is_empty() && to - room.top() > 220.0 { ((to - room.top()) * 0.26).clamp(72.0, 130.0) } else { 0.0 };
        swap(ui, "steps", (self.asked, standing > 0.0), edge, self.cuts(), |ui| if standing > 0.0 {
            // On a phone, between the page's margins.
            let (window, side) = (ui.ctx().viewport_rect(), if ctx.phone { kit::margin() } else { 0.0 });
            self.evolution(ui, Rect::from_min_max(pos2(window.left() + (side - 8.0).max(0.0), edge - standing), pos2(window.right() - side, edge)), &tries, just, false, a);
        });
        let over = Rect::from_min_max(room.min, pos2(room.right(), edge - 14.0 - standing));
        if began { out.push(Msg::Press) }
        if ended { out.push(Msg::Release) }
        // A step's cube is turned by a drag, and the pad has nothing of what is pressed there: a tap on it goes on too. Only
        // one begun once the try was over: the press that stops it lands there as well.
        let id = egui::Id::unique("training-cube-tap");
        let (over_already, mut begun) = ui.data(|d| d.get_temp::<(bool, bool)>(id)).unwrap_or_default();
        let (pressed, clicked, at) = ui.input(|i| (i.pointer.any_pressed(), i.pointer.any_click(), i.pointer.interact_pos()));
        if pressed { begun = over_already && !began && at.is_some_and(|p| over.contains(p) && ui.ctx().layer_id_at(p) == Some(ui.layer_id())) }
        if clicked && std::mem::take(&mut begun) { out.push(Msg::Press) }
        ui.data_mut(|d| d.insert_temp(id, (self.acts(ctx) == Kind::Steps && self.goes_on(), begun)));
        let shown = Self::shown(ctx);
        swap(ui, "picture", (picture.is_some(), &self.scramble, shown.solid, shown.hints, self.revealed, self.solutions.is_some()), over.center().y, false, |ui| if let Some(picture) = picture.filter(|_| over.height() > 40.0) {
            kit::place(ui, over, Align::Center, |ui| {
                ui.multiply_opacity(a);
                kit::middle(ui, "stage-picture", |ui| picture(ui, over.size()))
            });
        });
        let digits = if running { fmt_time(Some(self.timer.elapsed(self.now) as f64)) } else { last.clone().unwrap_or_else(|| "0.00".into()) };
        let board = Board { digits, running, key: egui::util::hash((self.asked, last, self.timer.phase == Phase::Stopped, self.revealed, Self::solution_shown(ctx), self.solutions.is_some())), tries: if share.is_some() { tries.clone() } else { vec![] }, change: Self::change_of(&tries, just && !running), share: 0.36, lately: false, foot: if tried { judge.top() } else { next.top() }, hint: Some((self.pad_hint(ui, ctx), self.goes_on())), just, mark: false };
        self.board(ui, ctx, room, edge, board, || mix(mix(ink(), bad(), self.hold.value), ok(), self.ready.value), told);
        lying(ui, |ui| swap(ui, "foot", (tried, self.revealed), 0.0, self.cuts(), |ui| {
            if tried { kit::place(ui, judge, Align::Min, |ui| self.judged(ui, ctx, out)); }
            if one > 0.0 { kit::place(ui, next, Align::Min, |ui| Self::actions(ui, list, out)); }
        }));
    }

    /// The time on the page's colour and what lies there with it: how what is trained has gone, how far this try is from the
    /// one before, what is `told` of it, and what to do next. Under the time or, on the desktop, beside it.
    #[allow(clippy::too_many_arguments)]
    fn board(&self, ui: &mut Ui, ctx: &Ctx, room: Rect, edge: f32, b: Board, colour: impl Fn() -> Color, told: impl FnOnce(&mut Ui)) -> Option<Rect> {
        let (full, cut) = (self.digits(ctx), self.cuts());
        // A long time in smaller digits, in the same room.
        let size = full.min(100.0 * room.width() / kit::digits_width(ui, &b.digits, 100.0, b.running).max(1.0));
        let y = edge + 26.0 + full * 0.37;
        swap(ui, "digits", b.key, edge, cut, |ui| kit::digits(ui, pos2(room.left(), y), &b.digits, size, b.running, colour));
        // The words after a try keep off a time longer than most; while it runs nothing moves, they only leave it the room.
        let (aside, end) = (Self::aside(ctx, room, full), room.left() + kit::digits_width(ui, &b.digits, size, b.running) + 24.0);
        let hidden = !ctx.phone && b.running && end > aside;
        let aside = if b.running { aside } else { aside.max(end) };
        let steps = Self::steps_room(ctx, room, b.share, aside, edge, room.bottom()).filter(|_| b.lately || !b.tries.is_empty());
        let words = if ctx.phone { Rect::from_min_max(pos2(room.left(), y + full * 0.37 + 12.0), pos2(room.right(), b.foot - 12.0)) } else { Rect::from_min_max(pos2(aside, edge + 24.0), pos2(steps.map_or(room.right(), |r| r.left() - 40.0), room.bottom())) };
        // On a phone they come from behind the buttons as the colour rises.
        let clip = Rect::from_min_max(ui.clip_rect().min, pos2(f32::INFINITY, if ctx.phone { b.foot - 6.0 } else { f32::INFINITY })).intersect(ui.clip_rect());
        let used = lying(ui, |ui| swap(ui, "words", b.key, edge, cut, |ui| {
            if let Some(r) = steps { if b.lately { self.lately(ui, ctx, r, true) } else { self.evolution(ui, r, &b.tries, b.just, true, 1.0) } }
            // At the end of a phone's line, over what is told of the try on the desktop.
            if ctx.phone && let Some((by, colour)) = &b.change && kit::digits_width(ui, &b.digits, size, false) + 120.0 < room.width() {
                crate::press::label_at(ui.painter(), pos2(room.right(), y + size * 0.37 + 4.0), egui::Align2::RIGHT_BOTTOM, by, 21.0, 600, colour());
            }
            kit::place(ui, words, Align::Min, |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(clip));
                ui.spacing_mut().item_spacing.y = 8.0;
                if !ctx.phone && !Self::low(ctx) && let Some((by, colour)) = &b.change { tx(ui, tf("{0} vs the last one", &[by]), if ui.available_width() < 420.0 { 21.0 } else { 26.0 }, 600, colour()); }
                told(ui);
            }).1.y
        }));
        // What to press is read whatever is under it: a time runs without its colour.
        let Some((text, strong)) = b.hint.filter(|_| !hidden && (used < 1.0 || !Self::low(ctx))) else { return None };
        let at = words.min + vec2(0.0, if used > 1.0 { used + if b.mark { 18.0 } else { 8.0 } } else { 0.0 });
        let size = crate::press::galley(ui, text.clone(), 15.0, if strong { 600 } else { 500 }, ink(), words.width()).size();
        swap(ui, "hint", (&text, (at.y - edge).round() as i32), edge, cut, |ui| block::split(&ui.painter().with_clip_rect(clip), |p| {
            let g = crate::press::galley(ui, text.clone(), 15.0, if strong { 600 } else { 500 }, if strong { acc_ink() } else { ink3() }, words.width());
            p.galley(at, g, egui::Color32::WHITE);
        }));
        Some(Rect::from_min_size(at, size))
    }

    /// Where the words beside a time of `size` begin on the desktop.
    fn aside(ctx: &Ctx, room: Rect, size: f32) -> f32 { room.left() + (size * 2.75).min(ctx.width * 0.42) }

    /// The scramble of what is trained, at the top of the page, where it is `shown`.
    fn scrambled(&self, ui: &mut Ui, ctx: &Ctx, shown: bool, a: f32) {
        if shown { ui.add_space(4.0) }
        let text = if self.scramble.is_empty() { t("Generating a scramble") } else { self.scramble.replace(' ', "\u{2002}") };
        let size = if ctx.phone || Self::low(ctx) { 20.0 } else { 26.0 };
        swap(ui, "scramble", (&self.scramble, shown), 0.0, false, |ui| {
            if !shown { return }
            let mut job = egui::text::LayoutJob::simple(text, egui::FontId::new(size, crate::theme::text(500)), fade(ink2(), a).into(), ui.available_width());
            for section in &mut job.sections { section.format.line_height = Some(size * 1.5) }
            ui.add(egui::Label::new(job).selectable(false));
        });
    }

    /// The day's average: a scramble, the time, what it is worth.
    fn average_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) { self.stage(ui, ctx, out, None, |_| {}, vec![]) }

    /// What a module without a timer fills the window with: its scramble, what to look at as large as the room lets it be;
    /// on the page's colour a few words, the answers under the thumb.
    #[allow(clippy::too_many_arguments)]
    fn focus(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>, picture: impl FnOnce(&mut Ui, egui::Vec2), under: impl FnOnce(&mut Ui), foot_h: f32, foot: impl FnOnce(&mut Ui, &mut Vec<Msg>)) {
        self.scrambled(ui, ctx, true, 1.0);
        ui.add_space(8.0);
        let ui = &mut Self::under(ui, "picture");
        let room = kit::rest(ui);
        let edge = ui.ctx().viewport_rect().bottom() - self.high.value;
        let over = Rect::from_min_max(room.min, pos2(room.right(), edge - 14.0));
        let told = (self.revealed, self.solutions.is_some());
        swap(ui, "picture", (&self.scramble, told), over.center().y, false, |ui| kit::place(ui, over, Align::Center, |ui| kit::middle(ui, "focus-middle", |ui| picture(ui, over.size()))));
        let foot_rect = Rect::from_min_max(pos2(room.left(), room.bottom() - foot_h), room.max);
        let words = Rect::from_min_max(pos2(room.left(), edge + 20.0), pos2(room.right(), foot_rect.top() - 8.0));
        lying(ui, |ui| {
            swap(ui, "words", (&self.scramble, told), edge, false, |ui| kit::place(ui, words, Align::Min, under));
            swap(ui, "foot", self.revealed, 0.0, false, |ui| kit::place(ui, foot_rect, Align::Min, |ui| foot(ui, out)));
        });
    }

    /// Two answers side by side, each as wide as the other.
    fn answers(ui: &mut Ui, no: Msg, yes: Msg, yes_name: String, out: &mut Vec<Msg>) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let w = (ui.available_width().min(460.0) - 10.0) / 2.0;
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
        let done = if kit::touched(ui) { t("Tap anywhere once it is solved") } else { t("Space once it is solved") };
        self.live_options(ui, ctx, c, false, out);
        let ui = &mut Self::under(ui, "stage");
        let room = kit::rest(ui);
        let edge = ui.ctx().viewport_rect().bottom() - self.high.value;
        let over = Rect::from_min_max(pos2(room.left(), room.top() + 8.0), pos2(room.right(), edge - 14.0));
        let (over, room) = if self.whole(ctx) { self.whole_rooms(ctx, room, edge) } else { (over, room) };
        swap(ui, "picture", (self.asked, &c.id, shown.solid, shown.hints), over.center().y, false, |ui| kit::place(ui, over, Align::Center, |ui| kit::middle(ui, "recog-case", |ui| { diagram::case_in(ui, c, over.size(), shown); })));
        // Its time on the page's colour: the one it took once answered, else the one that runs (or is left).
        let waits = smart && !self.armed && !self.revealed;
        let digits = if self.revealed { self.took.map_or("–".into(), |(ms, missed)| if missed { "–".into() } else { fmt_solve(ms, Default::default()) }) } else if seconds > 0 { format!("{:.1}", (seconds as f32 - elapsed).max(0.0)) } else if waits { "0.0".into() } else { format!("{elapsed:.1}") };
        // Answered: how this case has gone, and how far this time is from the one before.
        let (tries, just) = if self.revealed { self.tries_shown(ctx) } else { (vec![], false) };
        let change = Self::change_of(&tries, just);
        let hint = if !self.revealed { (!waits).then(|| (if smart { t("Solve it: the cube stops the time") } else { done }, false)) } else { Some((self.next_hint(ui, ctx), true)) };
        let key = egui::util::hash((self.asked, self.revealed, waits));
        if self.whole(ctx) { return self.whole_recog(ui, ctx, room, c, whole::Time { digits, running: !self.revealed, of: None, change, key }, hint.map(|h| h.0), out) }
        // What says it missed: once it is answered or, where nothing shows after it, as it runs.
        let direct = !waits && !self.revealed && Self::direct(ctx);
        let missed = if direct { Some(false) } else { self.tried.and_then(|i| self.tries.get(i)).map(|x| x.2).filter(|_| self.revealed) };
        // Each goes straight to the next: how long the last ones took stands where a case's own times do.
        let board = Board { digits, running: !self.revealed, key, tries, just, change, share: 0.24, lately: direct, foot: room.bottom(), hint, mark: missed.is_some() };
        let hint = self.board(ui, ctx, room, edge, board, ink, |ui| if self.revealed || (direct && Self::check(ctx) == Check::Before) {
            Self::named(ui, ctx, format!("{}{}", c.said(), c.detail().map_or_else(String::new, |d| format!(" · {}", qbix_core::i18n::said(d)))), Self::alg_of(ctx, c));
        } else if waits {
            tx(ui, t("Set the case up on your cube"), 15.0, 500, ink3());
            tx(ui, self.scramble.clone(), 20.0, 600, ink());
        });
        // Beside what is next, what says it missed: in the corner where nothing is said of it.
        if let Some(missed) = missed {
            let size = vec2(crate::press::width(ui, &t("Missed"), 14.0, 600) + 36.0, 36.0);
            let at = match hint {
                Some(h) => pos2(h.right() + 20.0, (h.center().y - size.y / 2.0).min(room.bottom() - size.y)),
                None => room.max - size,
            };
            let r = lying(ui, |ui| press(if missed { Look::Primary } else { Look::Soft }, vec![Bit::Text(t("Missed"), 14.0, 600, if missed { on_acc() } else { ink2() })]).padding(0.0, 0.0).id("missed").show_at(ui, Rect::from_min_size(at, size)));
            if r.clicked() { out.push(Msg::Missed) }
        }
        // The next one comes by itself, once this has run out.
        if self.revealed && seconds > 0 {
            let left = 1.0 - (self.now - self.answered_at).as_secs_f32() / Self::pause(ctx).as_secs_f32().max(0.01);
            let bar = Rect::from_min_size(pos2(room.left(), room.bottom() - 6.0), vec2(room.width() * left.clamp(0.0, 1.0), 6.0));
            lying(ui, |ui| crate::surface::fill(ui.painter(), bar, 3.0, ink()));
        }
    }

    /// What a running training lets change without leaving it: how its cases are drawn and, where they are solved,
    /// whether their setup and their solution show. One row, each press as tall as the others, from the left on a
    /// phone as the scramble is; gone with the rest while a time runs.
    fn live_options(&self, ui: &mut Ui, ctx: &Ctx, c: &Case, solved: bool, out: &mut Vec<Msg>) {
        if Self::low(ctx) { return }
        let shown = Self::shown(ctx);
        let top_view = crate::cube3d::top_view(&c.stage);
        let mut chips = vec![];
        if shown.solid { chips.push((t("Hidden stickers"), shown.hints, Self::hints_toggle(shown.hints))) }
        if solved {
            for (name, key, on) in [(t("Setup"), "training.setup", Self::setup_shown(ctx)), (t("Solution"), "training.solution", Self::solution_shown(ctx))] { chips.push((name, on, Msg::Set(key, if on { "off" } else { "on" }.into()))) }
        }
        let chip = |ui: &mut Ui, (name, on, m): (String, bool, Msg), w: Option<f32>, out: &mut Vec<Msg>| {
            let p = press(Look::Chip { on }, vec![Bit::Text(name, 14.0, 500, on_chosen(on, ink2()))]).height(if ctx.phone { 44.0 } else { 40.0 });
            if if let Some(w) = w { p.width(W::Fixed(w)).padding(0.0, 0.0) } else { p.padding(14.0, 0.0) }.show(ui).clicked() { out.push(m) }
        };
        ui.add_space(8.0);
        // They go as a try begins, and they alone: what follows them, the time too, keeps its own.
        swap(ui, "options", (top_view, shown.solid), 0.0, false, |ui| ui.scope(|ui| {
            ui.multiply_opacity(self.chrome());
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            if !ctx.phone {
                ui.horizontal_wrapped(|ui| {
                    if top_view && let Some(m) = Self::view_choice(ui, shown.solid, false) { out.push(m) }
                    for x in chips { chip(ui, x, None, out) }
                });
                return;
            }
            // From one margin to the other: how the case is drawn on a line, the rest shares the next.
            let full = ui.available_width();
            if top_view {
                let beside = (shown.solid).then(|| chips.remove(0));
                ui.horizontal(|ui| {
                    let Some(x) = beside else { return out.extend(Self::view_choice(ui, shown.solid, true)) };
                    let most = full - 8.0 - crate::press::width(ui, &x.0, 14.0, 500) - 28.0;
                    let used = ui.scope(|ui| {
                        ui.set_max_width(most);
                        out.extend(Self::view_choice(ui, shown.solid, false))
                    }).response.rect.width();
                    chip(ui, x, Some(full - 8.0 - used), out)
                });
            }
            let n = chips.len() as f32;
            ui.horizontal(|ui| for x in chips { chip(ui, x, (n > 1.0).then(|| (full - 8.0 * (n - 1.0)) / n), out) });
        }));
    }

    /// Whether the last layer's cases show in 3D rather than from above.
    fn solid(ctx: &Ctx) -> bool { ctx.store.settings.pref("training.view") != Some("top") }

    /// How a training draws its cases: in 3D or from above, with the far sides' stickers that matter or not.
    fn shown(ctx: &Ctx) -> diagram::Shown { diagram::Shown { solid: Self::solid(ctx), hints: ctx.store.settings.pref("training.hidden") == Some("on"), room: true, ..Default::default() } }

    fn hints_toggle(on: bool) -> Msg { Msg::Set("training.hidden", if on { "off" } else { "on" }.into()) }

    /// Whether a case's setup is given to make it on the cube, or the case drawn instead.
    fn setup_shown(ctx: &Ctx) -> bool { ctx.store.settings.pref("training.setup") != Some("off") }

    /// Whether a case's algorithm shows from the start of its try, not once revealed.
    fn solution_shown(ctx: &Ctx) -> bool { ctx.store.settings.pref("training.solution") == Some("on") }

    /// How cases are drawn: in 3D or from above, and, in 3D, the far sides' stickers that matter.
    fn view_settings(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let shown = Self::shown(ctx);
        use crate::sketch::{Choice, Sketch, choices};
        kit::sec(ui, t("Case view"), None, |ui| {
            let mut all = vec![
                Choice { name: "3D".into(), tip: String::new(), on: shown.solid, sketch: Sketch::Solid },
                Choice { name: t("Top view"), tip: String::new(), on: !shown.solid, sketch: Sketch::Top },
            ];
            // Those of the far sides belong to the cube in 3D.
            if shown.solid { all.push(Choice { name: t("Hidden stickers"), tip: t("The stickers of the far sides that matter, beside the cube"), on: shown.hints, sketch: Sketch::Stickers }) }
            match choices(ui, 3, all) {
                Some(2) => out.push(Self::hints_toggle(shown.hints)),
                Some(i) => out.push(Msg::Set("training.view", if i == 0 { "3d" } else { "top" }.into())),
                None => {}
            }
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
        let (beside, answered) = (Self::beside(ctx), self.answered(ctx));
        self.focus(
            ui,
            ctx,
            out,
            |ui, room| if self.scramble.is_empty() { ui.add_space(room.y) } else { self.state_cube(ui, room, beside && answered) },
            |ui| {
                ui.spacing_mut().item_spacing.y = 14.0;
                tx(ui, asked, 19.0, 600, ink());
                if answered && !beside { self.solutions_list(ui) }
            },
            56.0 + 10.0 + 32.0,
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 10.0;
                if steps::has_solutions(spec) && kit::button(Look::Ghost, Some(icon::EYE), if self.revealed { t("Hide") } else { t("Show the shortest solutions") }, true).padding(0.0, 0.0).show(ui).clicked() { out.push(Msg::Reveal) } else if !steps::has_solutions(spec) { ui.add_space(42.0) }
                Self::answers(ui, Msg::Found(false), Msg::Found(true), t("Found"), out);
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

    /// The slowest to be recognised first, as they go now, whatever the time they are solved in; each of them before one
    /// comes again, however many they are; from the slowest again when another training begins.
    #[test]
    fn recognition_asks_for_the_slowest_first() {
        let ids: Vec<&str> = catalog().cases_of_set("oll").map(|c| c.id.as_str()).collect();
        let (mut ctx, mut page) = made(&[("training.kind", "recognition"), ("training.recog-order", "slowest")], &ids, &ids);
        // The first of the catalogue are the slowest to be solved, the last ones to be recognised; the very last never was.
        let c = Context::new("333", "standard", "case");
        for (i, id) in ids.iter().enumerate() { ctx.store.add(None, &c, NewSolve { time_ms: 90_000 - 1000 * i as u64, case_id: Some(id.to_string()), ..Default::default() }); }
        let tries = ids[..ids.len() - 1].iter().enumerate().map(|(i, id)| (id.to_string(), 1000 + 100 * i as u64, false)).collect();
        ctx.store.recognition.push(training::RecogSession { at: 1, tries });
        page.refresh_stats(&ctx);
        let slowest: Vec<&str> = ids.iter().rev().copied().collect();
        // A case stands on the page before the training begins.
        let _ = page.enter(&mut ctx);
        let _ = page.update(Msg::Begin, &mut ctx);
        for id in &slowest {
            assert_eq!(page.current.as_deref(), Some(*id));
            let _ = page.update(Msg::Recognised, &mut ctx);
            let _ = page.next(&mut ctx);
        }
        // Gone back to, then on again: the one left is still to come.
        let second = page.current.clone();
        let _ = page.update(Msg::Back, &mut ctx);
        let _ = page.next(&mut ctx);
        assert_eq!(page.current, second);
        // At random, unless it is asked for.
        ctx.store.settings.set_pref("training.recog-order", "random");
        let _ = page.update(Msg::Stop, &mut ctx);
        let _ = page.update(Msg::Begin, &mut ctx);
        let came: Vec<String> = (0..12).map(|_| { let id = page.current.clone().unwrap(); let _ = page.next(&mut ctx); id }).collect();
        assert!(came != slowest[..12]);
    }

    /// What was missed in a recognition is offered at its end: its algorithms as many times as chosen, each of its cases
    /// once, those missed again offered again; then what the recognition came to, as it was.
    /// Checked, a case shows its answer before the next one; not checked, or its algorithm shown with it, it goes straight on.
    #[test]
    fn a_recognition_is_checked_or_goes_straight_on() {
        let ids = ["PLL T", "PLL H", "PLL Z"];
        let before = |page: &mut Page, ms: u64| page.shown_at = qbix_core::clock::now() - Duration::from_millis(ms);
        for check in ["never", "before"] {
            let (mut ctx, mut page) = made(&[("training.kind", "recognition"), ("training.recog-check", check)], &ids, &ids);
            let _ = page.update(Msg::Begin, &mut ctx);
            let first = page.current.clone();
            // A press as the case comes is not for it.
            for m in [Msg::Recognised, Msg::Missed] { let _ = page.update(m, &mut ctx); }
            assert!(page.tries.is_empty() && page.current == first);
            before(&mut page, 2000);
            let _ = page.update(Msg::Recognised, &mut ctx);
            assert!(!page.revealed && page.current != first && page.tries.len() == 1 && !page.tries[0].2);
            // Missed is said as it runs, and its time is the one it took.
            before(&mut page, 3000);
            let _ = page.update(Msg::Missed, &mut ctx);
            assert!(!page.revealed && page.tries.len() == 2 && page.tries[1].2 && (3000..3900).contains(&page.tries[1].1), "{:?}", page.tries);
            // Gone back to, a case shows its answer, and is judged there.
            let _ = page.update(Msg::Back, &mut ctx);
            assert!(page.revealed && page.current.as_ref() == Some(&page.tries[1].0));
            let _ = page.update(Msg::Missed, &mut ctx);
            assert!(!page.tries[1].2 && ctx.store.recognition.last().unwrap().tries == page.tries);
            // Out of time, the next one comes at once too.
            page.answered_at = qbix_core::clock::now() - Duration::from_secs(1);
            let _ = page.update(Msg::Next, &mut ctx);
            ctx.store.settings.set_pref("training.seconds", "4");
            before(&mut page, 4100);
            let _ = page.step(0.016, qbix_core::clock::now(), &mut ctx);
            assert!(!page.revealed && page.tries.len() == 3 && (page.tries[2].1, page.tries[2].2) == (4000, true));
        }
    }

    /// An end advises what was slow: a training of its own, whose end leads back to the tab as it was.
    #[test]
    fn an_end_advises_what_was_slow() {
        let ids = ["PLL T", "PLL H", "PLL Z", "PLL Ua"];
        let (mut ctx, mut page) = made(&[("training.kind", "recognition"), ("training.seconds", "0")], &ids, &ids);
        let _ = page.update(Msg::Begin, &mut ctx);
        for (id, ms) in ids.iter().zip([1000, 1100, 1200, 6000]) { page.tries.push((id.to_string(), ms, false)); }
        ctx.store.recognition.push(training::RecogSession { at: 1, tries: page.tries.clone() });
        let _ = page.update(Msg::Stop, &mut ctx);
        assert!(page.recap && page.catch.is_none());
        let r = training::recognition(&page.tries).unwrap();
        let m = page.advice(&ctx, &page.tries, &r, true).unwrap().module;
        assert_eq!((m.kind.as_str(), m.cases.as_slice(), m.goal), ("recognition", &["PLL Ua".to_string()][..], 3));
        let _ = page.update(Msg::Advised(Box::new(m)), &mut ctx);
        assert!(page.zen && !page.recap && page.tries.is_empty() && page.current.as_deref() == Some("PLL Ua"));
        for _ in 0..3 { for m in [Msg::Recognised, Msg::Next] { let _ = page.update(m, &mut ctx); } }
        assert!(page.recap && page.tries.len() == 3);
        let _ = page.update(Msg::Stop, &mut ctx);
        assert!(!page.recap && !page.zen && ctx.store.settings.module.is_none() && ctx.store.settings.picked().len() == 4);
        assert!(routine::today(&ctx.store).modules.is_empty());
    }

    #[test]
    fn what_was_missed_is_made_up_for() {
        let ids = ["OLL 21", "OLL 22", "OLL 23", "OLL 24"];
        let (mut ctx, mut page) = made(&[("training.kind", "recognition"), ("catchup.times", "3")], &ids, &ids);
        let _ = page.update(Msg::Begin, &mut ctx);
        let mut missed = vec![];
        for n in 0..6 {
            let _ = page.update(Msg::Recognised, &mut ctx);
            // Two of them, the second one said so, taken back and said again.
            if n < 2 { missed.push(page.current.clone().unwrap()); for _ in 0..1 + 2 * n { let _ = page.update(Msg::Missed, &mut ctx); } }
            let _ = page.update(Msg::Next, &mut ctx);
        }
        // Gone back to, the one before is the one said missed.
        let _ = page.update(Msg::Back, &mut ctx);
        for _ in 0..2 { let _ = page.update(Msg::Missed, &mut ctx); }
        assert_eq!(page.tries.iter().filter(|x| x.2).count(), 2);
        let tries = page.tries.clone();
        let _ = page.update(Msg::Stop, &mut ctx);
        assert!(page.recap && page.catch_asked() && page.missed_cases(&ctx) == missed);
        let _ = page.update(Msg::CatchUp, &mut ctx);
        assert!(page.zen && page.acts(&ctx) == Kind::CatchUp);
        // Nothing of a try hears anything there; one pressed once too often is taken back.
        for m in [Msg::Press, Msg::Release, Msg::CatchDone, Msg::Back] { let _ = page.update(m, &mut ctx); }
        for _ in 0..5 { let _ = page.update(Msg::CatchDone, &mut ctx); }
        assert!(page.catch_algs() && page.timer.phase == Phase::Idle);
        let _ = page.update(Msg::CatchDone, &mut ctx);
        // Each of them once, as a recognition: the last one missed again, offered alone.
        assert_eq!(page.acts(&ctx), Kind::Recognition);
        let mut came = vec![];
        for n in 0..2 {
            came.push(page.current.clone().unwrap());
            let _ = page.update(Msg::Recognised, &mut ctx);
            if n == 1 { let _ = page.update(Msg::Missed, &mut ctx); }
            let _ = page.update(Msg::Next, &mut ctx);
        }
        assert!(page.catch_asked() && page.missed_cases(&ctx) == came[1..]);
        came.sort();
        missed.sort();
        assert_eq!(came, missed);
        let _ = page.update(Msg::CatchUp, &mut ctx);
        for _ in 0..3 { let _ = page.update(Msg::CatchDone, &mut ctx); }
        for m in [Msg::Recognised, Msg::Next] { let _ = page.update(m, &mut ctx); }
        // Over: the recognition's own end, its settings its own again, nothing of it among the day's modules.
        assert!(page.recap && page.catch.is_none() && page.tries == tries && ctx.store.settings.module.is_none());
        assert!(ctx.store.recognition.len() == 3 && routine::today(&ctx.store).modules.is_empty());
        let _ = page.update(Msg::Stop, &mut ctx);
        assert!(!page.recap && !page.zen);
        // Nothing missed, nothing offered.
        let _ = page.update(Msg::Begin, &mut ctx);
        for m in [Msg::Recognised, Msg::Stop] { let _ = page.update(m, &mut ctx); }
        assert!(page.recap && page.catch.is_none());
    }

    /// A case solved is missed when it is not finished: made up for by solving it again. Declined, or left on its way, the
    /// training is over as it would have been; a module's end, and the one after it, are found again.
    #[test]
    fn a_solve_not_finished_is_made_up_for() {
        let ids = ["PLL T", "PLL Y"];
        let (mut ctx, mut page) = made(&[("training.kind", "cases"), ("catchup.times", "1")], &ids, &ids);
        let miss = |page: &mut Page, ctx: &mut Ctx| {
            solve(page, ctx, 1000);
            let _ = page.update(Msg::Penalty(Penalty::Dnf), ctx);
        };
        let _ = page.update(Msg::Begin, &mut ctx);
        miss(&mut page, &mut ctx);
        for leave in [vec![Msg::Stop, Msg::Stop], vec![Msg::Stop, Msg::CatchUp, Msg::Stop]] {
            for m in leave { let _ = page.update(m, &mut ctx); }
            assert!(!page.zen && !page.recap && page.catch.is_none() && ctx.store.settings.module.is_none());
            let _ = page.update(Msg::Begin, &mut ctx);
            miss(&mut page, &mut ctx);
        }
        for m in [Msg::Stop, Msg::CatchUp, Msg::CatchDone] { let _ = page.update(m, &mut ctx); }
        assert!(page.acts(&ctx) == Kind::Cases && page.timer.phase == Phase::Idle);
        solve(&mut page, &mut ctx, 900);
        let _ = page.next(&mut ctx);
        assert!(!page.zen && !page.recap && ctx.store.settings.module.is_none() && ctx.store.solves.iter().count() == 4);
        // In a training of several modules.
        let module = Module { id: "own:1".into(), name: "T".into(), kind: "cases".into(), puzzle: "333".into(), from: "picked".into(), cases: vec!["PLL T".into()], goal: 1, ..Module::default() };
        ctx.store.settings.modules = vec![module.clone(), Module { id: "own:2".into(), ..module }];
        ctx.store.settings.trainings = vec![Training { id: "training:1".into(), name: "Both".into(), modules: vec!["own:1".into(), "own:2".into()] }];
        let _ = page.update(Msg::Run("training:1".into()), &mut ctx);
        miss(&mut page, &mut ctx);
        let _ = page.next(&mut ctx);
        assert!(page.recap && page.catch_asked());
        for m in [Msg::CatchUp, Msg::CatchDone] { let _ = page.update(m, &mut ctx); }
        solve(&mut page, &mut ctx, 900);
        let _ = page.next(&mut ctx);
        assert!(page.recap && page.solves.len() == 1 && ctx.store.settings.module.as_ref().is_some_and(|m| m.id == "own:1"));
        let _ = page.update(Msg::Onward, &mut ctx);
        assert!(page.zen && ctx.store.settings.module.as_ref().is_some_and(|m| m.id == "own:2"));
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
        let _ = page.update(Msg::Delete, &mut ctx);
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
        let _ = page.update(Msg::Delete, &mut ctx);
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
