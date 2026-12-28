//! The profile: who you are, your records, your activity and your awards (Overview); every event's figures and history
//! (Statistics); what you learned and trained (Training); every award (Awards); your races (Battles). A guest is asked
//! to sign in here, the device keeping its solves until then.
use crate::block::{self, Side};
use crate::ctx::{Ahead, Ctx, Memo, spawn};
use crate::icon;
use crate::kit::{self, tx, tx1};
use crate::page::{Drawer, View, piece};
use crate::picker;
use crate::press::{Bit, Look, W, press};
use crate::shell;
use crate::spring::Spring;
use crate::swap::{Closing, fold, swap};
use crate::task::Task;
use crate::theme::*;
use egui::{Align, Margin, Rect, Ui, pos2, vec2};
use qbix_core::account::{self, Auth, Config};
use qbix_core::achievements::{self, Award, Summary};
use qbix_core::api::ApiError;
use qbix_core::catalog::catalog;
use qbix_core::puzzles::Context;
use qbix_core::store::{Class, Solve, Store};
use qbix_core::time::{best, fmt_time, last_average, mean, rolling};
use qbix_core::{date, t, tf};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tab {
    Overview,
    Statistics,
    Training,
    Awards,
    Battles,
    Analysis,
}

/// What a phone's statistics keep a press away, in the drawer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum List {
    Sessions,
    Solves,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tab(Tab),
    Menu(bool),
    Pick(Context),
    Name(String),
    SignIn,
    Config(Result<Config, ApiError>),
    SignedIn(Result<Auth, ApiError>),
    /// Signing in on the server's page, with Google or the WCA.
    Web,
    WebStarted(Result<account::AppSignIn, ApiError>),
    /// What came of the wait for that page, told by its code.
    WebEnded(String, Result<Option<Auth>, ApiError>),
    WebCancel,
    /// The sign-in page's address, for a browser the app could not open or another one.
    WebCopy,
    Category(&'static str),
    Award(String),
    Drawer(bool),
    Year(crate::wrapped::Msg),
    /// The order of the statistics' solves: `new`, `old`, `fast` or `slow`.
    Sort(&'static str),
    /// The chart a phone's statistics show: `history` or `distribution`.
    Chart(&'static str),
    List(List),
    /// A solve of the statistics, opened.
    Solve(i64),
    /// A solve's quick actions, from its row: a penalty given or taken back, deleting it (the timer does them).
    Penalty(i64, qbix_core::time::Penalty),
    Delete(i64),
}

pub struct Page {
    config: Option<Config>,
    /// A sign-in waiting on its page: its code, and what tells the thread that waits for it to give up.
    web: Option<(String, Arc<AtomicBool>)>,
    /// No browser could be opened for it: the person opens its page themselves.
    unopened: bool,
    name: String,
    busy: bool,
    error: Option<String>,
    menu: Spring,
    menu_open: bool,
    category: &'static str,
    award: Option<String>,
    pub open: bool,
    /// The awards as last counted.
    summary: Option<Arc<Summary>>,
    awarded: Ahead<(), Summary>,
    /// The solve the statistics show in the drawer.
    pub solve: Option<i64>,
    /// The list it holds, or went back to from a solve.
    pub list: Option<List>,
    figures: Ahead<(Context, String), Figures>,
    lived: Ahead<(Context, i64), Life>,
    cut: Ahead<(), Analysis>,
    /// The training tab's, for a puzzle: each set's line (name, what is learned and trained, the share learned, all
    /// of it), the tries, the cases trained, those due, the slowest cases with their means.
    trained: Memo<(String, i64), TrainedFigures>,
    /// Where the awards of the category chosen come from: its place among the others, against the one before.
    toward: f32,
    /// The year told, over the whole window while it is open.
    pub wrapped: crate::wrapped::Page,
}

/// How tall digits are, of their size.
const DIGIT: f32 = 0.7;

/// The awards' categories: their id, their name.
const CATEGORIES: [(&str, &str); 5] = [("knowledge", "Knowledge"), ("speed", "Speed"), ("average", "Average"), ("volume", "Volume"), ("dedication", "Dedication")];

/// A record: its time, the month it was beaten in, the moment.
type Climbed = (f64, String, i64);

type TrainedFigures = (Vec<(String, [String; 2], String, f32, bool)>, usize, usize, usize, Vec<(&'static qbix_core::catalog::Case, f64)>);

/// The overview's: the solves of each day, the days in a row (now, at best), then, of the timer's event, its records and
/// how they came (one a month they were beaten in, the last ones); the solves of each month of the last twelve.
struct Life {
    of: Context,
    days: HashMap<i64, usize>,
    streak: (u32, u32),
    bests: [Option<f64>; 3],
    climb: Vec<Climbed>,
    year: Vec<(String, usize)>,
}

impl Life {
    fn of(store: &Store, c: &Context) -> Self {
        let days = store.days();
        let this = date::month(qbix_core::store::now_ms() as i64).0;
        let mut counts = [0usize; 12];
        for (day, _, n) in &days {
            let back = this - date::month_of(*day);
            if (0..12).contains(&back) { counts[11 - back as usize] += n }
        }
        let year = counts.into_iter().enumerate().map(|(i, n)| (date::month_name((this - 11 + i as i64).rem_euclid(12) as usize), n)).collect();
        // The records as they were beaten, the last of each month, six months of them at most.
        let mut climb: Vec<(i64, Climbed)> = vec![];
        for s in store.records(standard(c)) {
            let (k, name) = date::month(s.at());
            let step = (s.value().unwrap_or(0.0), name, s.at());
            match climb.last_mut() {
                Some(m) if m.0 == k => m.1 = step,
                _ => climb.push((k, step)),
            }
        }
        let climb = climb.split_off(climb.len().saturating_sub(6)).into_iter().map(|m| m.1).collect();
        Self { of: c.clone(), days: days.into_iter().map(|d| (d.0, d.2)).collect(), streak: achievements::streak(store), bests: bests(store, c), climb, year }
    }
}

/// The statistics of an event: how many solves, their mean and their DNFs, the bests and current averages, the sessions
/// (the 30 newest: their name, their first solve, their count, best and mean), the charts, and the solves listed, in the
/// order asked for: each with its place, its Ao5 and its Ao12. They stay on the page until the next ones are there, so
/// they know what they are of.
struct Figures {
    of: Context,
    sort: String,
    n: usize,
    dnf: usize,
    record: Option<f64>,
    mean: Option<f64>,
    measures: [(String, Option<f64>, Option<f64>); 5],
    sessions: Vec<(String, i64, usize, Option<f64>, Option<f64>)>,
    rows: Vec<(usize, Solve, Option<f64>, Option<f64>)>,
    /// The history's line is an average of `window` solves; what is told of each: its time, its penalty, when, that average.
    history: crate::charts::Trend,
    window: usize,
    told: Vec<(u64, qbix_core::time::Penalty, i64, Option<f64>)>,
    spread: crate::charts::Spread,
}

/// How many solves, in words.
fn solves_said(n: usize) -> String { qbix_core::i18n::plural(n, "{0} solve", "{0} solves") }

/// ponytail: the first 300 of the order are listed, a row a solve; a list drawing only what shows if more are wanted.
const SHOWN: usize = 300;

impl Figures {
    fn of(store: &Store, c: &Context, sort: &str) -> Self {
        let solves: Vec<&Solve> = store.solves_in(c).filter(|s| s.case_id.is_none()).collect();
        let values: Vec<Option<f64>> = solves.iter().map(|s| s.value()).collect();
        let (ao5, ao12) = (rolling(&values, 5), rolling(&values, 12));
        let best_of = |n: usize| rolling(&values, n).into_iter().flatten().reduce(f64::min);
        let last = values.last().copied().flatten();
        let measures = [(t("Single"), best(&values), last), ("Ao5".to_string(), ao5.iter().flatten().copied().reduce(f64::min), last_average(&values, 5)), ("Ao12".to_string(), ao12.iter().flatten().copied().reduce(f64::min), last_average(&values, 12)), ("Ao50".to_string(), best_of(50), last_average(&values, 50)), ("Ao100".to_string(), best_of(100), last_average(&values, 100))];
        let n = values.len();
        // Sessions, newest first.
        let mut groups: Vec<(i64, Vec<usize>)> = vec![];
        let mut place: HashMap<i64, usize> = HashMap::new();
        for (i, s) in solves.iter().enumerate() {
            let key = s.session_id.unwrap_or(0);
            let g = *place.entry(key).or_insert_with(|| {
                groups.push((key, vec![]));
                groups.len() - 1
            });
            groups[g].1.push(i);
        }
        let sessions = groups.iter().rev().take(30).map(|(id, list)| {
            let v: Vec<Option<f64>> = list.iter().map(|&i| values[i]).collect();
            (crate::timer::session_title(store, Some(*id)), solves[list[0]].at(), list.len(), best(&v), mean(&v))
        }).collect();
        // Every solve, in the order its headers ask for: pressing one sorts by it, pressing it again turns it round.
        let mut order: Vec<usize> = (0..n).collect();
        match sort {
            "old" => {}
            "fast" | "slow" => {
                // A DNF has no time: last either way.
                order.sort_by(|a, b| match (values[*a], values[*b]) {
                    (Some(x), Some(y)) => if sort == "fast" { x.total_cmp(&y) } else { y.total_cmp(&x) },
                    (x, y) => y.is_some().cmp(&x.is_some()),
                });
            }
            _ => order.reverse(),
        }
        let rows = order.into_iter().take(SHOWN).map(|i| (i, solves[i].clone(), ao5[i], ao12[i])).collect();
        let window = if n > 200 { 50 } else { 12.min(n.max(3)) };
        let averages = rolling(&values, window);
        let history = crate::charts::Trend::of(&values, &averages);
        let told = solves.iter().zip(averages).map(|(s, a)| (s.time_ms, s.penalty, s.at(), a)).collect();
        Self { of: c.clone(), sort: sort.to_string(), n, dnf: values.iter().filter(|v| v.is_none()).count(), record: best(&values), mean: mean(&values), measures, sessions, rows, history, window, told, spread: crate::charts::Spread::of(&values) }
    }

    /// How many solves there are, those listed told apart where they are not all.
    fn count(&self) -> String { if self.n > SHOWN { tf("{0} of {1}", &[&SHOWN, &self.n]) } else { self.n.to_string() } }

    fn volume(&self) -> [(String, String); 3] { [(t("Solves"), self.n.to_string()), (t("Mean"), fmt_time(self.mean)), ("DNF".into(), format!("{:.1}%", self.dnf as f64 * 100.0 / self.n as f64))] }

    /// From the fastest to the slowest.
    fn range(&self) -> String { format!("{} – {}", fmt_time(self.record), fmt_time(self.spread.ends().1)) }

    /// The mean, whose column is of the whole colour, and the median where there is `room` for both.
    fn middle(&self, ui: &Ui, room: f32) -> String {
        let mean = format!("{} {}", t("mean"), fmt_time(self.mean));
        let both = format!("{mean} · {} {}", t("median"), fmt_time(self.spread.median()));
        if crate::press::width(ui, &both, 13.0, 500) < room { both } else { mean }
    }

    /// From the first solve's day to the last one's.
    fn period(&self) -> String {
        let [from, to] = [self.told.first(), self.told.last()].map(|x| x.map_or_else(String::new, |x| date::short(x.2)));
        if from == to { from } else { format!("{from} – {to}") }
    }

    /// What the history's line is, where it is an average that has a name.
    fn average(&self) -> Option<String> { (self.window >= 12).then(|| format!("Ao{}", self.window)) }

    /// The times of a column end at the same place, as wide as the longest: their figures lie under one another.
    fn widest(&self, ui: &Ui) -> f32 { crate::press::width(ui, &fmt_time(self.spread.ends().1), 15.0, 600).max(15.0 * 2.6) }

    /// Its history, each time told where it is read.
    fn trend(&self, ui: &mut Ui, high: f32) {
        crate::charts::trend(ui, &self.history, true, high, |i| {
            let (ms, penalty, at, average) = self.told[i];
            let ao = average.and_then(|a| Some(format!(" · {} {}", self.average()?, fmt_time(Some(a))))).unwrap_or_default();
            format!("{}{ao} · {}", qbix_core::time::fmt_solve(ms, penalty), date::short(at))
        })
    }
}

/// The four stages of CFOP, each with its hue: the same in the bars, the legend and every solve.
const STAGES: [(&str, usize); 4] = [("Cross", 0), ("F2L", 6), ("OLL", 2), ("PLL", 5)];

/// The last fifty solves turned on a smart cube, cut into those stages: the mean of each (its time, its moves, its
/// recognition), then the solves, each with its time, its moves, its turns a second and its stages' times.
struct Analysis {
    count: usize,
    mean: [(f64, f64, f64); 4],
    solves: Vec<(String, usize, f64, [f64; 4])>,
}

impl Analysis {
    fn of(store: &Store) -> Self {
        let solves: Vec<(&Solve, Vec<qbix_core::analysis::Step>)> = store.solves.iter().rev().filter(|s| s.puzzle_id == "333" && s.case_id.is_none()).filter_map(|s| {
            let turns = qbix_core::analysis::read(s.solution.as_deref()?)?;
            Some((s, qbix_core::analysis::cfop(s.scramble.as_deref()?, &turns)?))
        }).take(50).collect();
        let stage_of = |name: &str| STAGES.iter().position(|s| name.starts_with(s.0)).unwrap_or(1);
        let sums = |steps: &[qbix_core::analysis::Step]| -> [(f64, f64, f64); 4] {
            let mut out = [(0.0, 0.0, 0.0); 4];
            for st in steps {
                let o = &mut out[stage_of(&st.name)];
                o.0 += st.ms.unwrap_or(0) as f64;
                o.1 += st.turns as f64;
                o.2 += st.recognition.unwrap_or(0) as f64;
            }
            out
        };
        let count = solves.len();
        let mut mean = [(0.0, 0.0, 0.0); 4];
        for (_, steps) in &solves {
            for (i, v) in sums(steps).into_iter().enumerate() {
                mean[i].0 += v.0 / count as f64;
                mean[i].1 += v.1 / count as f64;
                mean[i].2 += v.2 / count as f64;
            }
        }
        let solves = solves.iter().take(30).map(|(s, steps)| {
            let turns: usize = steps.iter().map(|x| x.turns).sum();
            (crate::timer::fmt_solve_of(s), turns, turns as f64 / (s.time_ms.max(1) as f64 / 1000.0), sums(steps).map(|v| v.0))
        }).collect();
        Self { count, mean, solves }
    }
}

impl Page {
    pub fn new() -> Self {
        Self { config: None, web: None, unopened: false, name: String::new(), busy: false, error: None, menu: Spring::dialog(0.0), menu_open: false, category: "speed", award: None, open: false, summary: None, awarded: Default::default(), solve: None, list: None, figures: Default::default(), lived: Default::default(), cut: Default::default(), trained: Default::default(), toward: 1.0, wrapped: Default::default() }
    }

    fn tab(ctx: &Ctx) -> Tab {
        match ctx.store.settings.pref("profile.tab") {
            Some("statistics") => Tab::Statistics,
            Some("training") => Tab::Training,
            Some("awards") => Tab::Awards,
            Some("battles") => Tab::Battles,
            Some("analysis") => Tab::Analysis,
            _ => Tab::Overview,
        }
    }

    fn context(ctx: &Ctx) -> Context {
        ctx.store.settings.pref("profile.context").and_then(|s| serde_json::from_str(s).ok()).unwrap_or_else(|| ctx.store.settings.context.clone())
    }

    /// The page shown: its figures read again, the server's sign-in options asked once.
    pub fn enter(&mut self, ctx: &Ctx) -> Task<Msg> {
        self.refresh(ctx);
        self.wrapped.leave();
        let mut tasks = vec![];
        if !ctx.store.signed_in() && self.config.is_none() {
            let api = ctx.api();
            tasks.push(Task::perform(spawn(move || account::config(&api)), Msg::Config));
        }
        Task::batch(tasks)
    }

    pub fn refresh(&mut self, ctx: &Ctx) { self.summary = self.awarded.get(ctx, (), achievements::compute) }

    /// What the page opens on, worked out before it is asked for.
    pub fn prepare(&self, ctx: &Ctx) {
        self.awarded.ask(ctx, (), achievements::compute);
        self.wrapped.prepare(ctx);
        let c = ctx.store.settings.context.clone();
        self.lived.ask(ctx, (c.clone(), date::today()), move |s| Life::of(s, &c));
        let (c, sort) = (Self::context(ctx), Self::sort(ctx).to_string());
        self.figures.ask(ctx, (c.clone(), sort.clone()), move |s| Figures::of(s, &c, &sort));
    }

    /// The solve open was deleted: its drawer closes, or is the list again.
    pub fn let_go(&mut self, ctx: &Ctx) { if self.open && self.solve.is_some_and(|id| ctx.store.get(id).is_none()) { self.leave_solve() } }

    /// Back from a solve to the list it was opened from; the drawer closes without one.
    fn leave_solve(&mut self) { if self.list.is_some() && self.solve.is_some() { self.solve = None } else { self.open = false } }

    fn sort(ctx: &Ctx) -> &str { ctx.store.settings.pref("profile.sort").unwrap_or("new") }

    pub fn step_motion(&mut self, dt: f32) -> bool { self.menu.step(dt) | self.wrapped.step(dt) }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        match msg {
            Msg::Tab(tab) => {
                ctx.store.settings.set_pref("profile.tab", match tab { Tab::Overview => "overview", Tab::Statistics => "statistics", Tab::Training => "training", Tab::Awards => "awards", Tab::Battles => "battles", Tab::Analysis => "analysis" });
                ctx.changed();
                self.open = false;
                return self.enter(ctx);
            }
            Msg::Menu(open) => {
                self.menu_open = open;
                self.menu.to(open as u8 as f32);
            }
            Msg::Pick(c) => {
                ctx.store.settings.set_pref("profile.context", serde_json::to_string(&c).unwrap_or_default());
                ctx.changed();
            }
            Msg::Sort(by) => {
                ctx.store.settings.set_pref("profile.sort", by);
                ctx.changed();
            }
            Msg::Chart(which) => {
                ctx.store.settings.set_pref("profile.chart", which);
                ctx.changed();
            }
            Msg::List(list) => {
                self.list = Some(list);
                self.solve = None;
                self.award = None;
                self.open = true;
            }
            Msg::Name(n) => {
                self.name = n.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(24).collect();
                self.error = None;
            }
            Msg::SignIn => {
                if self.name.len() < 3 || self.busy { return Task::none() }
                self.busy = true;
                let (api, name) = (ctx.api(), self.name.clone());
                return Task::perform(spawn(move || account::dev_login(&api, &name)), Msg::SignedIn);
            }
            Msg::Web => {
                self.busy = true;
                self.error = None;
                let api = ctx.api();
                return Task::perform(spawn(move || account::app_start(&api)), Msg::WebStarted);
            }
            Msg::WebStarted(r) => {
                self.busy = false;
                match r {
                    Ok(s) => {
                        self.unopened = !crate::system::open_page(&account::app_page(&ctx.store.settings.server, &s.code, &look()));
                        let (api, code, given_up) = (ctx.api(), s.code.clone(), Arc::new(AtomicBool::new(false)));
                        self.web = Some((s.code, given_up.clone()));
                        // Its page has shown that it is done, and goes, once its session is here.
                        return Task::perform(spawn(move || {
                            let r = account::app_wait(&api, &code, &given_up).inspect(|auth| if auth.is_some() { crate::system::close_page() });
                            (code, r)
                        }), |(code, r)| Msg::WebEnded(code, r));
                    }
                    Err(e) => self.error = Some(e.message()),
                }
            }
            Msg::WebEnded(code, r) => if self.web.take_if(|w| w.0 == code).is_some() {
                match r {
                    Ok(Some(auth)) => return self.update(Msg::SignedIn(Ok(auth)), ctx),
                    Ok(None) => {}
                    Err(e) => self.error = Some(e.message()),
                }
            },
            Msg::WebCancel => self.give_up(),
            Msg::WebCopy => if let Some((code, _)) = &self.web {
                ctx.toast(t("Link copied"));
                return Task::copy(account::app_page(&ctx.store.settings.server, code, &look()));
            },
            Msg::Config(r) => self.config = r.ok(),
            Msg::SignedIn(r) => {
                self.busy = false;
                match r {
                    Ok(auth) if !auth.user.is_guest => {
                        // Signed in another way meanwhile.
                        self.give_up();
                        let name = auth.user.username.clone();
                        ctx.store.sign_in(auth.user, auth.token);
                        ctx.pull = true;
                        ctx.changed();
                        ctx.toast(tf("Signed in as {0}", &[&name]));
                    }
                    Ok(_) => self.error = Some(t("Sign in with a registered account.")),
                    Err(e) => self.error = Some(e.message()),
                }
            }
            Msg::Category(c) => {
                let place = |c: &str| CATEGORIES.iter().position(|x| x.0 == c);
                self.toward = if place(c) < place(self.category) { -1.0 } else { 1.0 };
                self.category = c;
            }
            Msg::Award(id) => {
                self.award = Some(id);
                self.solve = None;
                self.list = None;
                self.open = true;
            }
            Msg::Solve(id) => {
                // From the page rather than from a list: there is none to go back to.
                if !self.open { self.list = None }
                // Pressed again, the open solve closes.
                self.open = !(self.open && self.solve == Some(id));
                self.solve = Some(id);
            }
            Msg::Drawer(open) => self.open = open,
            Msg::Year(m) => {
                self.open = false;
                return self.wrapped.update(m, ctx).map(Msg::Year);
            }
            Msg::Penalty(..) | Msg::Delete(_) => {}
        }
        Task::none()
    }

    pub fn escape(&mut self) {
        if self.menu_open {
            self.menu_open = false;
            self.menu.to(0.0);
        } else {
            self.leave_solve();
        }
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        if let Some(view) = self.wrapped.view(ctx) { return view.map(Msg::Year) }
        let tab = Self::tab(ctx);
        let mut view = View::new(t("Profile"), move |ui: &mut Ui, out: &mut Vec<Msg>| match tab {
            Tab::Overview => self.overview(ui, ctx, out),
            Tab::Statistics => self.statistics(ui, ctx, out),
            Tab::Training => self.training(ui, ctx),
            Tab::Awards => self.awards(ui, ctx, out),
            Tab::Battles => self.battles(ui, ctx),
            Tab::Analysis => self.analysis(ui, ctx),
        });
        view.tabs = [(Tab::Overview, "Overview"), (Tab::Statistics, "Statistics"), (Tab::Training, "Training"), (Tab::Awards, "Awards"), (Tab::Battles, "Battles"), (Tab::Analysis, "Analysis")].into_iter().map(|(k, n)| (t(n), Msg::Tab(k), k == tab)).collect();
        // A phone's overview opens on who one is and one's record, its statistics on the figures: they need no other title.
        if ctx.phone && matches!(tab, Tab::Overview | Tab::Statistics) { view.title = String::new() }
        if tab == Tab::Statistics {
            let c = Self::context(ctx);
            let (label, open) = (c.label(), self.menu_open);
            view.tools.push(piece(move |ui, out| if picker::button(ui, label, open, 1.0) { out.push(Msg::Menu(!open)) }));
            if self.menu.value > 0.002 {
                let (m, phone) = (self.menu.value, ctx.phone);
                let right = if phone { 20.0 } else { 40.0 };
                view.overlay = Some(piece(move |ui, out| {
                    shell::popover(ui, phone, m, Msg::Menu(false), 76.0, right, out, |ui, out| if let Some(next) = picker::menu(ui, &c, if phone { None } else { Some(470.0) }) { out.push(Msg::Pick(next)) })
                }));
            }
        }
        if let Some(a) = self.award.as_ref().filter(|_| self.solve.is_none()).and_then(|id| self.summary.as_ref()?.awards.iter().find(|a| &a.id == id)) {
            view.drawer = Some(Drawer { wide: false, open: self.open, key: a.id.clone(), title: a.title.clone(), sub: Some(a.group.clone()), back: None, close: Msg::Drawer(false), body: { let a = a.clone(); piece(move |ui, _| award_detail(ui, &a)) } });
        }
        if let Some(list) = self.list.filter(|_| self.solve.is_none())
            && let Some(f) = self.counted(ctx)
        {
            let (title, sub) = match list {
                List::Sessions => (t("Sessions"), f.of.label()),
                List::Solves => (t("Solves"), format!("{} · {}", f.of.label(), f.count())),
            };
            let body = piece(move |ui: &mut Ui, out: &mut Vec<Msg>| match list {
                List::Sessions => {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    egui::Sides::new().show(ui, |_| {}, |ui| kit::aside(ui, best_and_mean()));
                    kit::scroll(ui, "sessions-list", |ui| session_rows(ui, &f, block::gap()));
                }
                List::Solves => {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let sort = Self::sort(ctx);
                    solve_heads(ui, &f, sort, true, out);
                    kit::rule(ui);
                    swap(ui, "solves-list", (&f.of, &f.sort), None, |ui| kit::scroll(ui, "all-statistics", |ui| self.solve_rows(ui, &f, true, out)));
                }
            });
            view.drawer = Some(Drawer { wide: false, open: self.open, key: format!("{list:?}"), title, sub: Some(sub), back: None, close: Msg::Drawer(false), body });
        }
        view
    }

    /// One's record on the page's panel, what else is one's own under it: the averages, the days in a row, all there is. The
    /// months it was beaten in are tabs of the panel, the newest first: beside it from its top down, or over it from its right
    /// end back where the window stands up. The one pressed takes the colour, and the panel tells it.
    ///
    /// `left` is what the window has left for all of it; answers whether it takes just that.
    fn record(ui: &mut Ui, ctx: &Ctx, Life { of: c, streak: days, bests: [_, ao5, ao12], climb, .. }: &Life, left: f32) -> bool {
        let (id, gap, pad) = (egui::Id::unique("record"), block::gap(), block::pad(false));
        let upright = ctx.phone || ctx.width < 1000.0 && ctx.width <= ctx.height;
        // The tabs come once there are two of them, which signing in brings.
        let many = (climb.len() > 1) as u8 as f32;
        let there = kit::glide(ui.ctx(), id.with("there"), many, Some(many), Spring::smooth).clamp(0.0, 1.0);
        let wide = ui.available_width() - 2.0 * (kit::margin() - pad.x);
        let aside = if upright { 0.0 } else { (wide - gap) / 2.0 };
        let over = if upright { if ctx.phone { 56.0 } else { 64.0 } } else { 0.0 };
        let on = wide - (aside + gap) * there * (aside > 0.0) as u8 as f32 - 2.0 * pad.x;

        let days_of = |n: u32| qbix_core::i18n::plural(n as usize, "{0} day", "{0} days");
        let averages = [("Ao5".to_string(), fmt_time(*ao5)), ("Ao12".to_string(), fmt_time(*ao12))];
        let rest = [(t("Streak"), days_of(days.0)), (t("Best streak"), days_of(days.1)), (t("Solves"), crate::wca::grouped(ctx.store.solves.len() as i64))];
        // All of them on a line where they have room, else the averages on their own.
        let lines: Vec<Vec<(String, String)>> = if on < 600.0 { vec![averages.to_vec(), rest.to_vec()] } else { vec![[&averages[..], &rest].concat()] };
        const SAID: f32 = 34.0;
        let one = if ctx.phone { 60.0 } else { 80.0 };
        // As large as the longest of them lets them all be: the digits keep their size from one to the next.
        let long = climb.iter().map(|x| kit::digits_width(ui, &fmt_time(Some(x.0)), 1000.0, false) / 1000.0).fold(1.9, f32::max);
        let most = (ctx.height * 0.3).min(on / long);
        // The digits are as large as the panel is tall for them, and the panel as tall as the window lets it be.
        let least = 2.0 * pad.y + SAID + one * lines.len() as f32;
        let left = left - (over + gap) * there * upright as u8 as f32;
        let tall = left.clamp(least + 60.0, least + 180.0);
        // Down to the floor where what is left would show nothing whole of what comes after.
        let tall = if (tall..tall + 170.0).contains(&left) { left } else { tall };
        let size = ((tall - least) / DIGIT).min(most);
        // What the digits leave, the figures under them grow into.
        let one = (one + (tall - least - size * DIGIT) / (lines.len() + 1) as f32).min(one * if lines.len() > 1 { 1.35 } else { 1.12 });
        let figures = one * lines.len() as f32;
        let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), tall + (over + gap) * there * upright as u8 as f32), egui::Sense::hover());
        let panel = Rect::from_min_size(pos2(whole.left() + kit::margin() - pad.x, whole.bottom() - tall), vec2(on + 2.0 * pad.x, tall));

        // The last ones there is room for; those there are not yet keep their places.
        let of = if upright { 5 } else { (((tall + gap) / (44.0 + gap)) as usize).clamp(2, 6) };
        let tab = if upright { vec2((wide + gap) / of as f32 - gap, over) } else { vec2(aside, (tall + gap) / of as f32 - gap) };
        let last = climb.len().saturating_sub(1);
        let at = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(last).clamp(climb.len().saturating_sub(of), last);
        let slot = kit::glide(ui.ctx(), id.with("slot"), (last - at) as f32, Some((last - at) as f32), Spring::smooth).clamp(0.0, of as f32 - 1.0);
        let round = tab.y / 2.0;
        let place = |i: f32| Rect::from_min_size(if upright { pos2(panel.right() - tab.x - (tab.x + gap) * i, panel.top() - gap - tab.y) } else { pos2(panel.right() + gap, panel.top() + (tab.y + gap) * i) }, tab);
        let own = if upright { block::Tab { side: Side::Top, from: (of as f32 - 1.0 - slot) * (tab.x + gap), size: tab.x, out: (tab.y + gap) * there, round } } else { block::Tab { side: Side::Right, from: slot * (tab.y + gap), size: tab.y, out: (tab.x + gap) * there, round } };
        let p = ui.painter().clone();
        crate::shape::panel(&p, panel, block::round(), (there > 0.01).then_some(own), gap, shade_of(1.0));

        if there > 0.01 {
            let clear = own.rect(panel).expand(gap - 0.5);
            // Brighter as they are newer, as the timer's.
            let tone = |i: usize| 0.36 - 0.24 * i as f32 / (of - 1) as f32;
            let shown: Vec<&Climbed> = climb.iter().rev().take(of).collect();
            for i in shown.len()..of { crate::shape::beside(&p, place(i as f32), round, own.side, clear, fade(shade_of(0.06), there)) }
            // All as large as the longest lets them be.
            let size = if upright { 17.0 } else { (tab.y * 0.36).clamp(17.0, 22.0) };
            let long = shown.iter().map(|x| crate::press::width(ui, &fmt_time(Some(x.0)), size, 600)).fold(1.0, f32::max);
            let size = size * ((tab.x - if upright { 14.0 } else { 120.0 }) / long).min(1.0);
            for (i, (time, month, _)) in shown.iter().enumerate() {
                let r = place(i as f32);
                let button = ui.interact(r.expand2(if upright { vec2(gap / 2.0, 4.0) } else { vec2(0.0, gap / 2.0) }), id.with(("tab", i)), egui::Sense::click());
                let told = (1.0 - (slot - i as f32).abs()).clamp(0.0, 1.0);
                let near = kit::glide(ui.ctx(), id.with(("near", i)), 0.0, Some(((button.hovered() && !crate::system::android()) || button.has_focus()) as u8 as f32), Spring::quick).clamp(0.0, 1.0) * (1.0 - told);
                let shade = tone(i) + 0.1 * near;
                crate::shape::beside(&p, r, round, own.side, clear, fade(shade_of(shade), there));
                let (time, month) = (fmt_time(Some(*time)), month.as_str());
                let main = fade(mix(on_shade(tone(i)), on_tone(0, ink), told), there);
                let less = fade(mix(mix(shade_of(tone(i)), on_shade(tone(i)), 0.72), on_tone(0, ink2), told), there);
                if upright {
                    crate::press::label_at(&p, r.center() - vec2(0.0, 11.0), egui::Align2::CENTER_CENTER, month, 12.0, 500, less);
                    crate::press::label_at(&p, r.center() + vec2(0.0, 7.0), egui::Align2::CENTER_CENTER, &time, size, 600, main);
                } else {
                    crate::press::label_at(&p, pos2(r.left() + pad.x, r.center().y), egui::Align2::LEFT_CENTER, &time, size, 600, main);
                    crate::press::label_at(&p, pos2(r.right() - pad.x, r.center().y), egui::Align2::RIGHT_CENTER, month, 15.0, 500, less);
                }
                button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{month} {time}")));
                if button.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { ui.data_mut(|d| { d.insert_temp(id, last - i); }) }
            }
        }

        on_tone(0, || {
            let inner = panel.shrink2(pad);
            let foot = inner.bottom() - figures + (one - one * 0.36 * 1.5) / 2.0;
            // One goes, then the next one comes.
            let told = climb.get(at);
            // Before the first one, what the timer shows at rest, faint.
            let digits = fmt_time(Some(told.map_or(0.0, |x| x.0)));
            let said = match told {
                None => tf("Your {0} solves will be counted here.", &[&c.label()]),
                Some((_, _, when)) => format!("{} · {}", tf("Your {0} record", &[&c.label()]), date::ago(*when)),
            };
            let ((digits, said), k) = kit::changed(ui.ctx(), id.with("said"), (at, c.clone()), (digits, said));
            kit::digits_on(ui, pos2(inner.left(), inner.top() + size * DIGIT / 2.0), &digits, size, fade(ink(), if climb.is_empty() { 0.4 } else { k }));
            let words = crate::press::galley(ui, said, 17.0, 500, fade(ink2(), k), inner.width());
            p.galley(pos2(inner.left(), inner.top() + size * DIGIT + 12.0), words, egui::Color32::WHITE);
            for (i, line) in lines.iter().enumerate() {
                let r = Rect::from_min_size(pos2(inner.left(), foot + one * i as f32), vec2(inner.width(), one));
                kit::place(ui, r, Align::Min, |ui| kit::figures(ui, line, line.len(), one));
            }
        });
        (left - tall).abs() < 1.0
    }

    /// The last twelve months, a column each; the one pressed says how many solves it has.
    fn months(ui: &mut Ui, ctx: &Ctx, year: &[(String, usize)]) {
        let id = egui::Id::unique("year-month");
        let picked = ui.data(|d| d.get_temp::<usize>(id));
        let (most, total) = (year.iter().map(|m| m.1).max().unwrap_or(0), year.iter().map(|m| m.1).sum::<usize>());
        let top = year.iter().position(|m| m.1 == most).unwrap_or(0);
        let grouped = |n: usize| crate::wca::grouped(n as i64);
        ui.spacing_mut().item_spacing.y = 4.0;
        let (title, sub) = match picked {
            Some(i) => (tf("{0} solves", &[&grouped(year[i].1)]), year[i].0.clone()),
            None => (tf("{0} solves in a year", &[&grouped(total)]), if most > 0 { tf("The most in {0}", &[&year[top].0]) } else { String::new() }),
        };
        fold(ui, "months-said", picked, |ui| {
            tx(ui, title, if ctx.phone { 28.0 } else { 32.0 }, 600, ink());
            // A year without a solve keeps its line.
            tx(ui, if sub.is_empty() { " ".into() } else { sub }, 16.0, 500, acc_ink());
        });
        ui.add_space(16.0);
        let next = crate::charts::months(ui, id.with("chart"), year, picked, if ctx.phone { 150.0 } else { 190.0 });
        if next != picked { ui.data_mut(|d| match next { Some(i) => { d.insert_temp(id, i); } None => d.remove::<usize>(id) }) }
    }

    /// The sign-in's page is no more waited for.
    fn give_up(&mut self) { if let Some((_, given_up)) = self.web.take() { given_up.store(true, Ordering::Relaxed) } }

    /// A guest's way in, a pebble as wide as the page's panel: what an account is for, and what opens the server's page to sign in on (a bare
    /// username on a test server).
    fn sign_in(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let phone = ctx.phone;
        egui::Frame::new().fill(sunken().into()).corner_radius(block::round()).inner_margin(egui::Margin::symmetric(block::pad(false).x as i8, 20)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 14.0;
            // Before it is asked for, then while the page is there.
            fold(ui, "sign-in", (self.web.is_some(), self.unopened), |ui| {
                let (title, sub) = match (&self.web, self.unopened) {
                    (None, _) => (t("Your times on all your devices"), t("Qbix works without an account too. What you do as a guest is kept.")),
                    (_, false) => (t("Signing in…"), t("On the page that just opened.")),
                    (_, true) => (t("No browser could be opened"), t("Copy the link, open it in your browser, then come back here.")),
                };
                let words = |ui: &mut Ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    tx(ui, title, if phone { 18.0 } else { 20.0 }, 600, ink());
                    tx(ui, sub, 14.0, 500, ink3());
                };
                // The server says how one signs in there; without an answer, that it is awaited.
                let offers = self.config.as_ref().is_none_or(|c| c.google.is_some() || c.wca);
                let (high, wide) = (50.0, |name: &str, more: f32| crate::press::width(ui, name, 15.0, 600) + more);
                let list: Vec<(Look, Option<char>, String, f32, Msg)> = if self.web.is_some() {
                    let (cancel, copy) = (t("Cancel"), t("Copy the link"));
                    let (a, b) = (wide(&cancel, 48.0), wide(&copy, 48.0));
                    vec![(Look::Ghost, None, copy, b, Msg::WebCopy), (Look::Soft, None, cancel, a, Msg::WebCancel)]
                } else if offers {
                    let name = t("Sign in");
                    let w = wide(&name, 88.0);
                    vec![(Look::Primary, Some(icon::LOG_IN), name, w, Msg::Web)]
                } else {
                    vec![]
                };
                let enabled = !self.busy && self.config.is_some();
                let n = list.len() as f32;
                let mut buttons = |ui: &mut Ui, share: Option<f32>| for (look, glyph, name, w, m) in list.iter().cloned() {
                    if kit::button(look, glyph, name, false).width(W::Fixed(share.unwrap_or(w))).height(high).enabled(enabled).show(ui).clicked() { out.push(m) }
                };
                if phone {
                    ui.vertical(words);
                    if n > 0.0 {
                        let share = (ui.available_width() - 8.0 * (n - 1.0)) / n;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            buttons(ui, Some(share))
                        });
                    }
                } else {
                    let taken: f32 = list.iter().map(|b| b.3 + 8.0).sum();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let room = (ui.available_width() - taken - 16.0).max(120.0);
                        ui.allocate_ui(vec2(room, high), |ui| ui.vertical(|ui| {
                            ui.set_width(room);
                            words(ui)
                        }));
                        ui.add_space((ui.available_width() - taken + 8.0).max(0.0));
                        buttons(ui, None)
                    });
                }
            });
            let dev = self.config.as_ref().is_some_and(|c| c.dev);
            fold(ui, "sign-in-name", dev, |ui| if dev {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let mut name = self.name.clone();
                    let label = if self.busy { t("Signing in…") } else { t("Test sign-in") };
                    // The button as wide whatever it says: the field beside it does not move.
                    let wide = [t("Signing in…"), t("Test sign-in")].map(|s| crate::press::galley(ui, s, 14.0, 600, ink(), f32::INFINITY).size().x).into_iter().fold(0.0, f32::max) + 32.0;
                    let w = (ui.available_width() - wide - 8.0).min(320.0);
                    let r = ui.allocate_ui(vec2(w, 40.0), |ui| kit::field(ui, &t("Username"), &mut name)).inner;
                    if r.changed() { out.push(Msg::Name(name)) }
                    let ready = self.name.len() >= 3 && !self.busy;
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && ready { out.push(Msg::SignIn) }
                    if kit::button(Look::Soft, None, label, false).width(wide).enabled(ready).show(ui).clicked() { out.push(Msg::SignIn) }
                });
            });
            fold(ui, "sign-in-error", &self.error, |ui| if let Some(e) = &self.error { tx(ui, e.clone(), 14.0, 500, bad()); });
        });
    }

    fn overview(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let c = ctx.store.settings.context.clone();
        let life = self.lived.get(ctx, (c.clone(), date::today()), move |s| Life::of(s, &c));
        swap(ui, "overview", life.is_some(), None, |ui| if let Some(life) = life { self.life(ui, ctx, &life, out) });
    }

    fn life(&self, ui: &mut Ui, ctx: &Ctx, life: &Life, out: &mut Vec<Msg>) {
        let Life { days, year, .. } = life;
        let summary = self.summary.as_ref();
        let xp = summary.map_or(0, |s| s.xp);
        let (lvl, into, span) = achievements::level(xp);
        let name = ctx.username();
        let wca = ctx.store.user.as_ref().and_then(|u| u.wca_id.clone()).map_or_else(|| t("WCA ID not linked"), |id| format!("WCA {id}"));
        let active = days.len();
        let recent: Vec<&Award> = summary.map_or_else(Vec::new, |s| {
            let mut v: Vec<&Award> = s.awards.iter().filter(|a| a.unlocked).collect();
            v.sort_by_key(|a| std::cmp::Reverse(a.unlocked_at.unwrap_or(0)));
            let mut next: Vec<&Award> = s.awards.iter().filter(|a| !a.unlocked && a.ratio > 0.0).collect();
            next.sort_by(|a, b| b.ratio.total_cmp(&a.ratio));
            v.truncate(3);
            v.extend(next.into_iter().take(4 - v.len().min(4)));
            v
        });
        let signed_in = ctx.store.signed_in();
        let room = ui.available_height();
        kit::wide_scroll_of(ui, "overview", |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let from = ui.cursor().top();
            // Between two groups, against `block::gap` within one.
            let apart = if ctx.phone { 32.0 } else { 40.0 };
            // The level, its bar under it: across a phone, at the right of the desktop.
            let level = |ui: &mut Ui| {
                egui::Sides::new().show(ui, |ui| tx1(ui, tf("Level {0}", &[&lvl]), 15.0, 600, ink()), |ui| tx1(ui, format!("{into} / {span} XP"), 14.0, 500, ink3()));
                ui.add_space(6.0);
                kit::bar(ui, into as f32 / span as f32, shade_of(1.0), 8.0);
            };
            kit::inset(ui, |ui| {
                if !ctx.phone { ui.add_space(8.0) }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    kit::avatar(ui, &name, 52.0);
                    ui.vertical(|ui| {
                        ui.set_width(if ctx.phone { ui.available_width() } else { 300.0 });
                        ui.spacing_mut().item_spacing.y = 2.0;
                        tx(ui, name.clone(), 20.0, 600, ink());
                        kit::small(ui, if signed_in { wca } else { t("Guest · the data stays on this device") });
                    });
                    if !ctx.phone {
                        ui.add_space((ui.available_width() - 420.0 - 14.0).max(0.0));
                        ui.vertical(|ui| level(ui));
                    }
                });
                if ctx.phone {
                    ui.add_space(12.0);
                    level(ui);
                }
                ui.add_space(if ctx.phone { 16.0 } else { 20.0 });
                if self.wrapped.is_told(ctx) {
                    if self.wrapped.invite(ui, ctx) { out.push(Msg::Year(crate::wrapped::Msg::Open)) }
                    ui.add_space(block::gap());
                }
            });
            fold(ui, "account", signed_in, |ui| if !signed_in {
                past(ui, |ui| self.sign_in(ui, ctx, out));
                ui.add_space(block::gap());
                ui.allocate_space(vec2(1.0, 0.0));
            });
            let whole = Self::record(ui, ctx, life, room - (ui.cursor().top() - from));
            ui.add_space(apart);
            kit::inset(ui, |ui| Self::months(ui, ctx, year));
            ui.add_space(apart);
            kit::inset(ui, |ui| {
                ui.spacing_mut().item_spacing.y = apart;
                let mut aside = |ui: &mut Ui| kit::aside(ui, qbix_core::i18n::plural(active, "{0} day practised", "{0} days practised"));
                kit::sec(ui, t("Activity"), Some(&mut aside), |ui| crate::charts::heat(ui, days, date::today(), if ctx.phone { 118.0 } else { 170.0 }));
                routine(ui, ctx);
                let mut aside = |ui: &mut Ui| kit::aside(ui, tf("{0} of {1}", &[&summary.map_or(0, |s| s.unlocked), &summary.map_or(0, |s| s.awards.len())]));
                kit::sec(ui, t("Badges"), Some(&mut aside), |ui| self.award_cards(ui, &recent, out));
                ui.add_space(0.0);
            });
            ((), whole)
        });
    }

    /// Awards as cards, as many a row as fit whatever there are, so that a group's stand under another's: each its medal
    /// once won, what it asks, how far it is.
    fn award_cards(&self, ui: &mut Ui, list: &[&Award], out: &mut Vec<Msg>) {
        const WIDE: f32 = 270.0;
        let gap = block::gap();
        let across = ((ui.available_width() + gap) / (WIDE + gap)) as usize;
        kit::grid(ui, list.len().max(across), WIDE, gap, |i, ui| {
            let Some(a) = list.get(i) else { return };
            let pressed = kit::card_button(ui, ("award", &a.id), self.open && self.award.as_ref() == Some(&a.id), |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    kit::medal(ui, a.unlocked.then_some("gold"));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        crate::words::label(ui, &a.title, 15.0, 600, ink(), true);
                        crate::words::label(ui, &a.detail, 13.0, 400, ink3(), true);
                    });
                });
                // As tall, won or not.
                let (foot, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), egui::Sense::hover());
                if a.unlocked { crate::press::label_at(ui.painter(), foot.left_center(), egui::Align2::LEFT_CENTER, format!("{} XP", a.xp), 13.0, 600, ok()); } else { kit::place(ui, Rect::from_center_size(foot.center(), vec2(foot.width(), 4.0)), Align::Min, |ui| kit::bar(ui, a.ratio as f32, acc(), 4.0)); }
            });
            if pressed { out.push(Msg::Award(a.id.clone())) }
        });
    }

    /// The statistics of the event chosen, once they are worked out.
    fn counted(&self, ctx: &Ctx) -> Option<Arc<Figures>> {
        let (c, sort) = (Self::context(ctx), Self::sort(ctx).to_string());
        self.figures.get(ctx, (c.clone(), sort.clone()), move |s| Figures::of(s, &c, &sort))
    }

    fn statistics(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let figures = self.counted(ctx);
        // Nothing before the first ones are worked out, then the figures, or that there are none.
        let key = figures.as_ref().map(|f| (f.n == 0).then(|| f.of.clone()));
        swap(ui, "statistics", key, None, |ui| match &figures {
            None => {}
            Some(f) if f.n == 0 => kit::middle(ui, "no-stats", |ui| kit::empty(ui, t("No times yet"), tf("Your {0} solves will be counted here.", &[&f.of.label()]))),
            Some(f) if ctx.phone => Self::board(ui, ctx, f, out),
            Some(f) => self.figures_of(ui, ctx, f, Self::sort(ctx), out),
        });
    }

    /// A phone's statistics, whole in its window: the bests and what is current, what was counted, one of the two charts,
    /// as tall as the room left, and the sessions and the solves a press away. A window too low for them scrolls.
    fn board(ui: &mut Ui, ctx: &Ctx, f: &Figures, out: &mut Vec<Msg>) {
        const GAP: f32 = 16.0;
        const FOOT: f32 = 46.0;
        let room = ui.available_height();
        let spread = ctx.store.settings.pref("profile.chart") == Some("distribution");
        kit::wide_scroll(ui, "statistics", |ui| {
            let from = ui.cursor().top();
            ui.spacing_mut().item_spacing.y = GAP;
            kit::band(ui, 0, block::pad(false).y, |ui| swap(ui, "bests", &f.of, None, |ui| bests_table(ui, f, ((room - 330.0) / 8.0).clamp(30.0, 44.0))));
            kit::inset(ui, |ui| {
                ui.spacing_mut().item_spacing.y = GAP;
                kit::figures(ui, &f.volume(), 3, 60.0);
                let charts = [("history", "History"), ("distribution", "Distribution")];
                if let Some(i) = kit::segments_of(ui, &charts.map(|(id, name)| (t(name), (id == "distribution") == spread)), true) { out.push(Msg::Chart(charts[i].0)) }
                swap(ui, "chart", spread, None, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    // What it is of, then the time it covers.
                    let (of, over) = if spread { (f.middle(ui, ui.available_width() - crate::press::width(ui, &f.range(), 13.0, 500) - 16.0), f.range()) } else { (f.average().unwrap_or_default(), f.period()) };
                    egui::Sides::new().show(ui, |ui| kit::aside(ui, of), |ui| kit::aside(ui, over));
                    let high = (room - (ui.cursor().top() - from) - 2.0 * GAP - FOOT).clamp(96.0, 340.0);
                    if f.n < 2 {
                        ui.allocate_ui(vec2(ui.available_width(), high), |ui| kit::middle(ui, "no-trend", |ui| kit::small(ui, t("Two solves draw a trend"))));
                    } else if spread {
                        crate::charts::spread(ui, &f.spread, high, solves_said)
                    } else {
                        f.trend(ui, high)
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = block::gap();
                    let w = (ui.available_width() - block::gap()) / 2.0;
                    for (glyph, name, list) in [(icon::LAYERS, "Sessions", List::Sessions), (icon::LIST, "Solves", List::Solves)] {
                        if press(Look::Soft, vec![Bit::Icon(glyph, 16.0, ink()), Bit::Text(t(name), 14.0, 600, ink())]).width(w).height(FOOT).padding(12.0, 0.0).spacing(8.0).show(ui).clicked() { out.push(Msg::List(list)) }
                    }
                });
            });
        });
    }

    /// The statistics of an event that has solves where the window is wide enough for their table, the headers saying the
    /// order `asked` for. Another event chosen, the charts go from the first's to the second's and the words change places,
    /// once they are worked out.
    fn figures_of(&self, ui: &mut Ui, ctx: &Ctx, figures: &Arc<Figures>, asked: &str, out: &mut Vec<Msg>) {
        let f = &**figures;
        let Figures { of: c, sort, spread, .. } = f;
        let pad = block::pad(false);
        // The solves' table, on a card: what its lines say begins where the panel's words do.
        let heads = |ui: &mut Ui, out: &mut Vec<Msg>| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::Frame::new().inner_margin(Margin { left: 16, right: 16, top: 18, bottom: 4 }).show(ui, |ui| {
                egui::Sides::new().show(ui, |ui| tx1(ui, t("Solves"), 13.0, 600, ink3()), |ui| swap(ui, "solves-count", c, None, |ui| tx1(ui, f.count(), 13.0, 500, ink3())));
            });
            solve_heads(ui, f, asked, false, out);
            kit::rule(ui);
        };
        let history = |ui: &mut Ui, high: f32| {
            let mut aside = |ui: &mut Ui| swap(ui, "history-range", c, None, |ui| kit::aside(ui, f.range()));
            kit::sec(ui, t("History"), Some(&mut aside), |ui| f.trend(ui, high));
        };
        let distribution = |ui: &mut Ui, high: f32| {
            let said = f.middle(ui, ui.available_width() - crate::press::width(ui, &t("Distribution"), 13.0, 600) - 16.0);
            let mut aside = |ui: &mut Ui| swap(ui, "distribution-means", c, None, |ui| kit::aside(ui, said.clone()));
            kit::sec(ui, t("Distribution"), Some(&mut aside), |ui| crate::charts::spread(ui, spread, high, solves_said));
        };
        let volume = |ui: &mut Ui| kit::figures(ui, &f.volume(), 3, 60.0);
        let sessions = |ui: &mut Ui| { egui::Sides::new().show(ui, |ui| tx1(ui, t("Sessions"), 13.0, 600, ink3()), |ui| kit::aside(ui, best_and_mean())); };
        // One column where the window is too narrow for two.
        if ctx.width < 1140.0 {
            // Where the window is low, the panel is as tall as it.
            let left = ui.available_height() - 2.0 * pad.y;
            let row = ((left - 34.0) / 4.5).clamp(32.0, 44.0);
            let whole = (bests_tall(row) - left).abs() < 1.0;
            kit::wide_scroll_of(ui, "statistics", |ui| {
                ui.spacing_mut().item_spacing.y = 32.0;
                kit::band(ui, 0, pad.y, |ui| swap(ui, "bests", c, None, |ui| bests_table(ui, f, row)));
                kit::inset(ui, |ui| halves(ui, |ui| history(ui, 170.0), |ui| distribution(ui, 170.0)));
                fold(ui, "statistics-rest", (c, sort), |ui| {
                    ui.spacing_mut().item_spacing.y = 32.0;
                    kit::inset(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 24.0;
                        volume(ui);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 8.0;
                            sessions(ui);
                            session_rows(ui, f, block::gap());
                        });
                    });
                    past(ui, |ui| egui::Frame::new().fill(sunken().into()).corner_radius(block::round()).inner_margin(Margin { left: 8, right: 8, top: 0, bottom: 14 }).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        heads(ui, out);
                        self.solve_rows(ui, figures, false, out);
                    }));
                });
                ui.add_space(0.0);
                ((), whole)
            });
            return;
        }
        // The desktop: what is best and current on the page's panel, the charts beside it; under them the solves and the
        // sessions, each on a card that scrolls alone. All as far from each other, the two of a line as tall.
        let (room, gap) = (kit::rest(ui).expand2(vec2(pad.x, 0.0)), block::gap());
        let row = (room.height() * 0.068).clamp(34.0, 48.0);
        let side = room.with_min_x(room.right() - 424.0);
        let main = room.with_max_x(side.left() - gap);
        let split = room.top() + 2.0 * pad.y + bests_tall(row);
        kit::place(ui, side.with_max_y(split), Align::Min, |ui| kit::on_colour(ui, |ui| swap(ui, "bests", c, None, |ui| bests_table(ui, f, row))));
        let charts = Rect::from_min_max(main.min + pad, pos2(main.right() - pad.x, split));
        kit::place(ui, charts, Align::Min, |ui| {
            // Under their names, down to the panel's foot.
            let high = charts.height() - 26.0;
            let w = ui.available_width() - 2.0 * pad.x;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0 * pad.x;
                ui.allocate_ui(vec2(w * 0.6, charts.height()), |ui| history(ui, high));
                ui.allocate_ui(vec2(w * 0.4, charts.height()), |ui| distribution(ui, high));
            });
        });
        let card = |ui: &mut Ui, at: Rect, sides: f32, add: &mut dyn FnMut(&mut Ui)| {
            crate::surface::fill(ui.painter(), at, block::round(), sunken());
            // What scrolls in it ends before its corners turn.
            kit::place(ui, Rect::from_min_max(at.min + vec2(sides, 0.0), at.max - vec2(sides, 14.0)), Align::Min, add);
        };
        let ends = |ui: &mut Ui, id: &str, add: &mut dyn FnMut(&mut Ui)| {
            let room = ui.available_rect_before_wrap();
            let end = kit::scroll(ui, id, |ui| { add(ui); ui.min_rect().bottom() });
            crate::shape::dim(ui.painter(), room, end, sunken());
        };
        card(ui, main.with_min_y(split + gap), 8.0, &mut |ui| {
            heads(ui, out);
            swap(ui, "solves-list", (c, sort), None, |ui| ends(ui, "all-statistics", &mut |ui| self.solve_rows(ui, figures, false, out)));
        });
        // Its lines' own room makes up the rest of the panel's.
        card(ui, side.with_min_y(split + gap), pad.x - 18.0, &mut |ui| fold(ui, "statistics-side", c, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            egui::Frame::new().inner_margin(Margin { left: 18, right: 18, top: 10, bottom: 0 }).show(ui, |ui| {
                volume(ui);
                sessions(ui);
            });
            ends(ui, "statistics-side", &mut |ui| session_rows(ui, f, 0.0));
        }));
    }

    /// A row a solve: the pointer over it tints it and shows what is done to a solve at once.
    fn solve_rows(&self, ui: &mut Ui, figures: &Arc<Figures>, phone: bool, out: &mut Vec<Msg>) {
        let Figures { of, sort, record, rows, .. } = &**figures;
        let ends = 8.0 + figures.widest(ui);
        let closing = Closing::of(ui, Arc::as_ptr(figures) as u64, (of, sort), rows.iter().map(|r| r.1.id));
        for (row, (i, s, ao5, ao12)) in rows.iter().enumerate() {
            let on = self.open && self.solve == Some(s.id);
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), egui::Sense::click());
            if row == closing.at { closing.gone(ui, rect) }
            // A row scrolled out of sight takes its room and nothing more.
            if !ui.is_rect_visible(rect) {
                kit::rule(ui);
                continue;
            }
            let begins = Closing::begins(ui);
            let over = ui.rect_contains_pointer(rect) && !crate::system::android();
            let (h, p) = crate::press::springs(ui, response.id, over, response.is_pointer_button_down_on());
            let rect = rect.translate(vec2(0.0, closing.shift(row)));
            let seen = closing.seen(row);
            let fill = if on { raised() } else { fade(mix(track(), line2(), p), h.max(p) * 0.7) };
            crate::shape::pebble(ui.painter(), rect.shrink2(vec2(6.0, 0.0)), fill);
            let inner = rect.shrink2(vec2(8.0, 0.0));
            let total: f32 = PORTIONS.iter().sum();
            let mut x = inner.left();
            for (k, part) in PORTIONS.iter().enumerate() {
                let w = inner.width() * part / total;
                let y = rect.center().y;
                let p = ui.painter();
                let number = |x: f32, s: String, size: f32, weight: u16, colour: Color| {
                    // What follows a time (the + of a penalty) hangs after it.
                    let bare = s.trim_end_matches('+');
                    let r = crate::press::label_at(p, pos2(x + ends, y), egui::Align2::RIGHT_CENTER, bare, size, weight, fade(colour, seen));
                    if bare.len() < s.len() { crate::press::label_at(p, pos2(r.right(), y), egui::Align2::LEFT_CENTER, "+", size, weight, fade(colour, seen)); }
                };
                match k {
                    0 => {
                        // A phone leaves its place out: the averages have the room.
                        let (at, day) = if phone { (8.0, date::short(s.at())) } else { (52.0, date::with_time(s.at())) };
                        if !phone { crate::press::label_at(p, pos2(x + 8.0, y), egui::Align2::LEFT_CENTER, format!("{}", i + 1), 13.0, 400, fade(ink3(), seen)); }
                        crate::press::label_at(p, pos2(x + at, y), egui::Align2::LEFT_CENTER, day, 14.0, 400, fade(ink2(), seen));
                    }
                    1 => number(x, qbix_core::time::fmt_solve(s.time_ms, s.penalty), 15.0, 600, if record.is_some() && s.value() == *record { ok() } else { ink() }),
                    2 => number(x, fmt_time(*ao5), 14.0, 400, ink3()),
                    _ => number(x, fmt_time(*ao12), 14.0, 400, fade(ink3(), if inner.right() - 184.0 < x + ends { 1.0 - h } else { 1.0 })),
                }
                x += w;
            }
            // Its quick actions, at its end.
            let mut acted = false;
            if !phone && h > 0.02 {
                let actions = Rect::from_min_max(pos2(inner.right() - 180.0, rect.top() + 6.0), pos2(inner.right() - 4.0, rect.bottom() - 6.0));
                let mut row = ui.new_child(egui::UiBuilder::new().max_rect(actions).layout(egui::Layout::right_to_left(Align::Center)));
                row.multiply_opacity(h);
                row.spacing_mut().item_spacing.x = 4.0;
                if press(Look::Ghost, vec![Bit::Icon(icon::TRASH, 15.0, bad())]).width(W::Fixed(28.0)).height(28.0).padding(0.0, 0.0).id(("delete", s.id)).show(&mut row).clicked() {
                    closing.doom(s.id);
                    out.push(Msg::Delete(s.id));
                    acted = true;
                }
                for (label, pen) in [("DNF", qbix_core::time::Penalty::Dnf), ("+2", qbix_core::time::Penalty::Plus2)] {
                    let set = s.penalty == pen;
                    if press(if set { Look::Tonal } else { Look::Soft }, vec![Bit::Text(label.into(), 12.0, 600, if set { acc_ink() } else { ink2() })]).height(28.0).padding(10.0, 0.0).id((label, s.id)).show(&mut row).clicked() {
                        out.push(Msg::Penalty(s.id, pen));
                        acted = true;
                    }
                }
            }
            if closing.doomed(s.id) || self.solve == Some(s.id) { closing.keep(ui, s.id, begins, rect) }
            if response.clicked() && !acted { out.push(Msg::Solve(s.id)) }
            kit::rule(ui);
        }
    }

    fn training(&self, ui: &mut Ui, ctx: &Ctx) {
        let puzzle = ctx.store.settings.pref("algs.puzzle").unwrap_or("333").to_string();
        let figures = self.trained.get(ctx, (puzzle.clone(), date::today()), || {
            let stats = ctx.stats();
            let mut sets: Vec<(String, [String; 2], String, f32, bool)> = vec![];
            for s in catalog().sets_of(&puzzle) {
                let ids: Vec<&str> = catalog().cases_of_set(&s.id).map(|c| c.id.as_str()).collect();
                let learned = ids.iter().filter(|i| ctx.store.is_learned(i)).count();
                let trained: Vec<&qbix_core::training::CaseStats> = ids.iter().filter_map(|i| stats.get(*i)).collect();
                let attempts: usize = trained.iter().map(|x| x.count).sum();
                if learned == 0 && attempts == 0 && sets.len() >= 8 { continue }
                let means: Vec<Option<f64>> = trained.iter().map(|x| x.mean).collect();
                let tried = if attempts > 0 { tf("{0} attempts · mean {1}", &[&attempts, &fmt_time(mean(&means))]) } else { t("Not trained yet") };
                sets.push((t(&s.label), [tf("{0} of {1} learned", &[&learned, &ids.len()]), format!("{learned}/{}", ids.len())], tried, learned as f32 / ids.len().max(1) as f32, learned == ids.len()));
            }
            let tries: usize = stats.values().map(|s| s.count).sum();
            let due = qbix_core::training::due_cases(&ctx.store, &stats, qbix_core::store::now_ms() as i64).len();
            let mut slow: Vec<(&'static qbix_core::catalog::Case, f64)> = stats.iter().filter_map(|(id, s)| Some((catalog().case(id)?, s.mean?))).filter(|(c, _)| c.puzzle() == puzzle).collect();
            slow.sort_by(|a, b| b.1.total_cmp(&a.1));
            (sets, tries, stats.len(), due, slow)
        });
        let (sets, tries, trained, due, slow) = &*figures;
        // The slowest cases as bars, as long as their time; each set as a band as full as it is learned.
        let slowest = |ui: &mut Ui| {
            if slow.is_empty() { return drop(kit::small(ui, t("Each case's figures show here once trained."))) }
            // As many as a desktop's window is tall enough for.
            let shown = &slow[..slow.len().min(if ctx.phone { 7 } else { (((ctx.height - 220.0) / 62.0) as usize).clamp(7, 20) })];
            let (hi, lo) = (shown[0].1, shown[shown.len() - 1].1 * 0.45);
            let w = ui.available_width();
            ui.spacing_mut().item_spacing.y = 6.0;
            for (i, &(c, m)) in shown.iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(vec2(w, 56.0), egui::Sense::hover());
                let pic = Rect::from_center_size(pos2(rect.left() + 27.0, rect.center().y), vec2(60.0, 60.0));
                crate::diagram::draw_case(ui, if crate::cube3d::top_view(&c.stage) { pic.shrink(7.0) } else { pic }, c);
                let k = if i == 0 { 1.0 } else { SHADES[2] };
                let room = w - 66.0 - 62.0;
                let bar = Rect::from_min_size(pos2(rect.left() + 66.0, rect.top() + 4.0), vec2(room * (0.4 + 0.6 * ((m - lo) / (hi - lo).max(1.0)) as f32), 48.0));
                crate::shape::pebble(ui.painter(), bar, shade_of(k));
                let name = crate::press::galley1(ui, c.said(), 16.0, 600, on_shade(k), bar.width() - 36.0);
                ui.painter().galley(pos2(bar.left() + 20.0, bar.center().y - name.size().y / 2.0), name, egui::Color32::WHITE);
                crate::press::label_at(ui.painter(), pos2(bar.right() + 10.0, bar.center().y), egui::Align2::LEFT_CENTER, fmt_time(Some(m)), 16.0, 600, if i == 0 { acc_ink() } else { ink3() });
            }
        };
        // Across a phone; two side by side on the desktop.
        let set = |ui: &mut Ui, i: usize| {
            let (label, learned, tried, ratio, _) = &sets[i];
            ui.spacing_mut().item_spacing.y = 6.0;
            // The two figures alone beside a long name.
            let long = crate::press::width(ui, label, 16.0, 600) + crate::press::width(ui, &learned[0], 15.0, 600) + 16.0 > ui.available_width() - 40.0;
            kit::share(ui, ("set", label), label.clone(), learned[long as usize].clone(), *ratio, 20.0);
            kit::small(ui, tried.clone());
            ui.add_space(8.0);
        };
        let figures = |ui: &mut Ui| kit::figures(ui, &[(t("Tries"), crate::wca::grouped(*tries as i64)), (t("Cases trained"), trained.to_string()), (t("Due"), due.to_string())], 3, if ctx.phone { 68.0 } else { 88.0 });
        if ctx.phone {
            return kit::wide_scroll(ui, "profile-training", |ui| {
                ui.spacing_mut().item_spacing.y = 32.0;
                kit::band(ui, 0, 0.0, figures);
                kit::inset(ui, |ui| kit::sec(ui, t("Slowest cases"), None, slowest));
                kit::inset(ui, |ui| kit::sec(ui, t("Cases learned"), None, |ui| for i in 0..sets.len() { set(ui, i) }));
                ui.add_space(0.0);
            });
        }
        // The panel, and what was learned under it; the slowest cases beside them, their name on the line of the panel's words.
        let top = block::pad(false).y - 4.0;
        columns(ui, "profile-training", aside_width(ctx), |ui| {
            ui.spacing_mut().item_spacing.y = 32.0;
            kit::band(ui, 0, 6.0, figures);
            kit::inset(ui, |ui| kit::sec(ui, t("Cases learned"), None, |ui| kit::grid(ui, sets.len(), 340.0, block::gap(), |i, ui| set(ui, i))));
            ui.add_space(0.0);
        }, |ui| {
            ui.add_space(top);
            kit::inset(ui, |ui| kit::sec(ui, t("Slowest cases"), None, slowest));
            ui.add_space(24.0);
        });
    }

    /// The level, a medal per category (bronze, silver, gold by the share of its awards won), then the chosen
    /// category's awards, which take the rest of a desktop's page.
    fn awards(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(summary) = &self.summary else { return };
        let phone = ctx.phone;
        // Between two groups, against `block::gap` within one.
        let apart = if phone { 32.0 } else { 24.0 };
        // A window too low for both scrolls them as one, as a phone does.
        if phone || ui.available_height() < 460.0 {
            kit::wide_scroll(ui, "awards", |ui| {
                ui.spacing_mut().item_spacing.y = apart;
                kit::band(ui, 0, if phone { 18.0 } else { block::pad(false).y }, |ui| level(ui, summary));
                kit::inset(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = apart;
                    let before = out.len();
                    self.medals(ui, ctx, summary, out);
                    let picked = out.len() > before;
                    let top = ui.cursor().min;
                    fold(ui, "awards-list", self.category, |ui| self.award_groups(ui, summary, out));
                    // Chosen from over them, they come up to be read.
                    if picked && top.y > ui.clip_rect().center().y { ui.scroll_to_rect(Rect::from_min_size(top, vec2(10.0, ui.clip_rect().height() - 20.0)), Some(Align::Min)) }
                    ui.add_space(0.0);
                });
            });
            return;
        }
        let room = kit::rest(ui);
        let panel = room.expand2(vec2(block::pad(false).x, 0.0)).with_max_y(room.top() + LEVEL + 2.0 * block::pad(false).y);
        kit::place(ui, panel, Align::Min, |ui| kit::on_colour(ui, |ui| level(ui, summary)));
        kit::place(ui, room.with_min_y(panel.bottom() + apart), Align::Min, |ui| {
            ui.spacing_mut().item_spacing.y = apart;
            self.medals(ui, ctx, summary, out);
            swap(ui, "awards-list", self.category, Some(vec2(self.toward, 0.0)), |ui| {
                kit::wide_scroll(ui, &format!("awards-{}", self.category), |ui| kit::inset(ui, |ui| {
                    self.award_groups(ui, summary, out);
                    ui.add_space(24.0);
                }))
            });
        });
    }

    /// A medal per category (bronze, silver, gold by the share of its awards won), the one shown marked.
    fn medals(&self, ui: &mut Ui, ctx: &Ctx, summary: &Summary, out: &mut Vec<Msg>) {
        let phone = ctx.phone;
        ui.vertical(|ui| {
            let mut aside = |ui: &mut Ui| kit::aside(ui, t("Bronze · silver · gold"));
            kit::sec(ui, t("Medals"), Some(&mut aside), |ui| {
                // What each has to win next, on as many lines as the longest takes: the cards stay as tall.
                let whats = CATEGORIES.map(|(id, _)| {
                    let next = summary.awards.iter().filter(|a| a.category == id && !a.unlocked).max_by(|a, b| a.ratio.total_cmp(&b.ratio));
                    next.map_or_else(|| t("All won"), |a| format!("{} {}", t("next:"), a.title))
                });
                let tallest = std::cell::OnceCell::new();
                // A card a category, its medal by the share of its awards won; the one shown is marked.
                kit::grid(ui, CATEGORIES.len(), 190.0, block::gap(), |i, ui| {
                    let (id, name) = CATEGORIES[i];
                    let list: Vec<&Award> = summary.awards.iter().filter(|a| a.category == id).collect();
                    let won = list.iter().filter(|a| a.unlocked).count();
                    let share = won as f32 / list.len().max(1) as f32;
                    let tier = if won == 0 { None } else if share >= 1.0 { Some("gold") } else if share >= 0.5 { Some("silver") } else { Some("bronze") };
                    let next = list.iter().filter(|a| !a.unlocked).max_by(|a, b| a.ratio.total_cmp(&b.ratio));
                    let what = &whats[i];
                    let count = tf("{0} of {1}", &[&won, &list.len()]);
                    let pressed = kit::card_button(ui, ("medal", id), id == self.category, |ui| {
                        let said = |ui: &mut Ui| {
                            ui.spacing_mut().item_spacing.y = 10.0;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                kit::medal(ui, tier);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    tx1(ui, t(name), 15.0, 600, ink());
                                    // A phone's cards are lower: the awards are reached sooner.
                                    kit::tx(ui, if phone { format!("{count} · {what}") } else { count.clone() }, 13.0, 400, ink3());
                                });
                            });
                            kit::bar(ui, next.map_or(1.0, |a| a.ratio as f32), if next.is_none() { ok() } else { acc() }, 4.0);
                            if !phone {
                                let laid = |ui: &Ui, s: &str| crate::press::galley(ui, s, 13.0, 400, ink3(), ui.available_width());
                                let tall = *tallest.get_or_init(|| whats.iter().map(|w| laid(ui, w).size().y).fold(0.0, f32::max));
                                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), tall), egui::Sense::hover());
                                let g = laid(ui, what);
                                ui.painter().galley(rect.min, g, ink3().into());
                            }
                        };
                        // The one shown is on a shade of the colour.
                        if id == self.category { on_tone(2, || said(ui)) } else { said(ui) }
                    });
                    if pressed { out.push(Msg::Category(id)) }
                });
            });
        });
    }

    /// The awards of the category chosen, by group.
    fn award_groups(&self, ui: &mut Ui, summary: &Summary, out: &mut Vec<Msg>) {
        let mut groups: Vec<(&str, Vec<&Award>)> = vec![];
        for a in summary.awards.iter().filter(|a| a.category == self.category) {
            match groups.iter_mut().find(|g| g.0 == a.group) {
                Some(g) => g.1.push(a),
                None => groups.push((&a.group, vec![a])),
            }
        }
        ui.spacing_mut().item_spacing.y = 32.0;
        for (group, list) in groups {
            let (done, total) = (list.iter().filter(|a| a.unlocked).count(), list.len());
            let mut aside = |ui: &mut Ui| kit::aside(ui, format!("{done}/{total}"));
            kit::sec(ui, format!("{} · {group}", t(CATEGORIES.iter().find(|c| c.0 == self.category).map_or("", |c| c.1))), Some(&mut aside), |ui| self.award_cards(ui, &list, out));
        }
    }

    /// The solves turned on a smart cube, cut into their CFOP stages: each stage's mean, then each solve.
    fn analysis(&self, ui: &mut Ui, ctx: &Ctx) {
        let cut = self.cut.get(ctx, (), Analysis::of);
        swap(ui, "analysis", cut.is_some(), None, |ui| if let Some(cut) = cut { Self::cut(ui, ctx, &cut) });
    }

    fn cut(ui: &mut Ui, ctx: &Ctx, Analysis { count, mean: mean_of, solves }: &Analysis) {
        if solves.is_empty() {
            kit::middle(ui, "no-analysis", |ui| kit::empty(ui, t("No smart cube solve yet"), t("Solve on a connected cube from the timer: each solve is cut into its cross, F2L pairs, OLL and PLL.")));
            return;
        }
        // The stages side by side, each as long as its share, 3 apart.
        let stack = |ui: &mut Ui, parts: [f64; 4], height: f32| {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
            let weights = parts.map(|v| ((v.max(1.0) / 10.0) as u16 + 1) as f32);
            let total: f32 = weights.iter().sum();
            let room = rect.width() - 9.0;
            let mut x = rect.left();
            for (i, w) in weights.iter().enumerate() {
                let wide = room * w / total;
                crate::surface::fill(ui.painter(), Rect::from_min_size(pos2(x, rect.top()), vec2(wide, height)), height / 2.0, hue(STAGES[i].1));
                x += wide + 3.0;
            }
        };
        let phone = ctx.phone;
        // Where the window is wide enough, the solves take the other half of it, in columns.
        let side = if ctx.width >= 1240.0 { 0.0 } else { aside_width(ctx) };
        let stages = |ui: &mut Ui| {
            // On what they were solved, where there is room to say it.
            let full = qbix_core::i18n::plural(*count, "{0} smart cube solve", "{0} smart cube solves");
            let room = ui.available_width() - crate::press::width(ui, &t("Average per stage"), 13.0, 600) - 16.0;
            let said = if crate::press::width(ui, &full, 13.0, 500) > room { solves_said(*count) } else { full };
            let mut aside = |ui: &mut Ui| kit::aside(ui, said.clone());
            kit::sec(ui, t("Average per stage"), Some(&mut aside), |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                stack(ui, mean_of.map(|v| v.0), 8.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                // The stage with its hue, then what is counted of it, each column ending under its name, which has the room
                // it takes before the next one's.
                let heads = [t("Stage"), t("Moves"), t("Time"), t("Recognition")];
                let mut ends = [0.0, 0.52, 0.74, 1.0].map(|k| ui.available_width() * k);
                for k in [2, 1] { ends[k] = f32::min(ends[k], ends[k + 1] - crate::press::width(ui, &heads[k + 1], 12.0, 500) - 16.0) }
                let line = |ui: &mut Ui, h: f32, dot: Option<Color>, cells: [(String, u16, Color); 4]| {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
                    let y = rect.center().y;
                    if let Some(c) = dot { crate::surface::fill(ui.painter(), Rect::from_center_size(pos2(rect.left() + 4.0, y), vec2(8.0, 8.0)), 4.0, c) }
                    for (k, (s, w, c)) in cells.into_iter().enumerate() {
                        let (x, anchor) = if k == 0 { (rect.left() + if dot.is_some() { 18.0 } else { 0.0 }, egui::Align2::LEFT_CENTER) } else { (rect.left() + ends[k], egui::Align2::RIGHT_CENTER) };
                        crate::press::label_at(ui.painter(), pos2(x, y), anchor, s, if dot.is_none() { 12.0 } else { 15.0 }, w, c);
                    }
                    kit::rule(ui);
                };
                line(ui, 34.0, None, heads.map(|h| (h, 500, ink3())));
                for (i, s) in STAGES.iter().enumerate() {
                    line(ui, 46.0, Some(hue(s.1)), [(t(s.0), 500, ink()), (format!("{:.0}", mean_of[i].1), 500, ink3()), (fmt_time(Some(mean_of[i].0)), 600, ink()), (fmt_time(Some(mean_of[i].2)), 500, ink3())]);
                }
            });
        };
        let each = |ui: &mut Ui| {
            kit::sec(ui, t("Solves"), None, |ui| {
                kit::grid(ui, solves.len(), 300.0, block::gap(), |i, ui| {
                    let (time, turns, tps, parts) = &solves[i];
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let parts = *parts;
                    kit::line(time.clone()).sub(format!("{} · {}", tf("{0} moves", &[turns]), tf("{0} TPS", &[&format!("{tps:.1}")]))).right(move |ui| { ui.allocate_ui(vec2(if phone { 90.0 } else { 120.0 }, 8.0), |ui| stack(ui, parts, 8.0)); }).show(ui);
                });
            });
        };
        // Side by side, or one after the other on a phone.
        if phone {
            return kit::wide_scroll(ui, "analysis", |ui| kit::inset(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 32.0;
                stages(ui);
                each(ui);
                ui.add_space(0.0);
            }));
        }
        let within = |ui: &mut Ui, add: &dyn Fn(&mut Ui)| {
            ui.add_space(8.0);
            kit::inset(ui, add);
            ui.add_space(24.0);
        };
        columns(ui, "analysis", side, |ui| within(ui, &stages), |ui| within(ui, &each));
    }

    fn battles(&self, ui: &mut Ui, ctx: &Ctx) {
        let list = crate::challenges::Page::records(ctx);
        if list.is_empty() {
            kit::middle(ui, "no-battles", |ui| kit::empty(ui, t("No race yet"), t("Face someone in Challenges: your races show here.")));
            return;
        }
        let (w, l) = (list.iter().filter(|r| r.result == "win").count(), list.iter().filter(|r| r.result == "loss").count());
        let total = list.len();
        kit::wide_scroll(ui, "battles", |ui| {
            ui.spacing_mut().item_spacing.y = 32.0;
            let figures = [(t("Duels won"), w.to_string()), (t("Duels lost"), l.to_string()), (t("Duels"), total.to_string())];
            kit::band(ui, 0, if ctx.phone { 0.0 } else { 6.0 }, |ui| kit::figures(ui, &figures, 3, if ctx.phone { 68.0 } else { 88.0 }));
            kit::inset(ui, |ui| kit::sec(ui, t("History"), None, |ui| kit::grid(ui, list.len(), 380.0, block::gap(), |i, ui| {
                let r = &list[i];
                ui.spacing_mut().item_spacing.y = 0.0;
                let (word, colour) = match r.result.as_str() {
                    "win" => (t("Won"), ok()),
                    "loss" => (t("Lost"), bad()),
                    _ => (t("Draw"), ink3()),
                };
                let who = r.opponent.clone();
                kit::line(r.opponent.clone()).lead(move |ui| { kit::avatar(ui, &who, 36.0); }).sub(format!("{} · {} vs {} · {}", crate::challenges::label_of(&r.event), fmt_time(qbix_core::time::average_of(&r.mine)), fmt_time(qbix_core::time::average_of(&r.theirs)), date::short(r.at))).right(move |ui| { tx1(ui, word, 14.0, 700, colour); }).show(ui);
            })));
            ui.add_space(0.0);
        });
    }
}

/// The standard solves of a puzzle solved one way, whatever their scrambles' kind is called.
fn standard(c: &Context) -> Class { Class::of(&Context::new(&c.puzzle, &c.solve_mode, "normal")) }

/// The records of an event: its best single, Ao5 and Ao12.
pub fn bests(store: &Store, c: &Context) -> [Option<f64>; 3] {
    let times: Vec<Option<f64>> = store.solves_in(&standard(c).context()).filter(|s| s.case_id.is_none()).map(Solve::value).collect();
    let best_of = |n: usize| rolling(&times, n).into_iter().flatten().reduce(f64::min);
    [best(&times), best_of(5), best_of(12)]
}

/// How wide the second column is: 400, or half the room (0) where that would leave too little to the first.
fn aside_width(ctx: &Ctx) -> f32 { if ctx.width < 1000.0 { 0.0 } else { 400.0 } }

/// How tall `level` is.
const LEVEL: f32 = 50.0;

/// The level, how far it is from the next one.
fn level(ui: &mut Ui, summary: &Summary) {
    let (now, into, span) = achievements::level(summary.xp);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), LEVEL), egui::Sense::hover());
    let p = ui.painter();
    crate::press::label_at(p, rect.left_top() - vec2(0.0, 3.0), egui::Align2::LEFT_TOP, t("Level"), 13.0, 500, ink3());
    let digits = kit::digits_width(ui, &now.to_string(), 46.0, false);
    kit::digits_on(ui, pos2(rect.left(), rect.bottom() - 46.0 * DIGIT / 2.0), &now.to_string(), 46.0, ink());
    // Beside it, its bar on the digits' foot.
    let left = rect.left() + digits.max(crate::press::width(ui, &t("Level"), 13.0, 500)) + 24.0;
    let xp = crate::press::label_at(p, pos2(left, rect.bottom() - 16.0), egui::Align2::LEFT_BOTTOM, format!("{} XP", crate::wca::grouped(summary.xp as i64)), 16.0, 600, ink());
    let left_to = crate::press::galley1(ui, tf("{0} XP to level {1}", &[&(span - into), &(now + 1)]), 14.0, 500, ink3(), rect.right() - xp.right() - 16.0);
    p.galley(pos2(rect.right() - left_to.size().x, xp.bottom() - left_to.size().y), left_to, egui::Color32::WHITE);
    kit::place(ui, Rect::from_min_max(pos2(left, rect.bottom() - 8.0), rect.max), Align::Min, |ui| kit::bar(ui, into as f32 / span as f32, acc(), 8.0));
}

/// Two columns of a desktop's page, the second `side` wide (half the room when 0), each a scroll of its own as wide as the
/// panel on it (`kit::band`), what lies on the ground keeping its margins (`kit::inset`).
fn columns(ui: &mut Ui, id: &str, side: f32, main: impl FnOnce(&mut Ui), aside: impl FnOnce(&mut Ui)) {
    let (room, between) = (kit::rest(ui), 2.0 * block::pad(false).x + block::gap());
    let side = if side > 0.0 { side } else { (room.width() - between) / 2.0 };
    let (left, right) = (room.with_max_x(room.right() - side - between), room.with_min_x(room.right() - side));
    kit::place(ui, left, Align::Min, |ui| kit::wide_scroll(ui, &format!("{id}-main"), main));
    kit::place(ui, right, Align::Min, |ui| kit::wide_scroll(ui, &format!("{id}-side"), aside));
}

/// What goes past the page's margins in a `kit::wide_scroll`, as far as the panel does: a pebble whose words keep them.
fn past<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R { egui::Frame::new().inner_margin(Margin::symmetric((kit::margin() - block::pad(false).x) as i8, 0)).show(ui, add).inner }

/// Two things side by side, sharing the width.
fn halves(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    let w = (ui.available_width() - 64.0) / 2.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 64.0;
        let half = |ui: &mut Ui, add: Box<dyn FnOnce(&mut Ui) + '_>| {
            ui.vertical(|ui| {
                ui.set_width(w);
                add(ui)
            });
        };
        half(ui, Box::new(left));
        half(ui, Box::new(right));
    });
}

/// The records of an event, as `bests` works them out.
pub fn records(ui: &mut Ui, c: &Context, [single, ao5, ao12]: [Option<f64>; 3]) {
    kit::sec(ui, format!("{} · {}", t("Records"), c.label()), None, |ui| kit::stats(ui, vec![(t("Single"), fmt_time(single)), ("Ao5".into(), fmt_time(ao5)), ("Ao12".into(), fmt_time(ao12))]));
}

/// How a line of the solves shares its width: the date, the time, its Ao5, its Ao12.
const PORTIONS: &[f32] = &[3.0, 2.0, 2.0, 2.0];

/// The solves' headers: pressing one sorts by it, pressing it again turns it round.
fn solve_heads(ui: &mut Ui, f: &Figures, asked: &str, phone: bool, out: &mut Vec<Msg>) {
    let ends = 8.0 + f.widest(ui);
    egui::Frame::new().inner_margin(Margin::symmetric(8, 0)).show(ui, |ui| kit::cells(ui, if phone { 40.0 } else { 34.0 }, PORTIONS, |i, ui| {
        let head = |ui: &mut Ui, label: String, first: &'static str, second: &'static str, out: &mut Vec<Msg>| {
            let on = asked == first || asked == second;
            let glyph = if asked == second { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN };
            if press(Look::Ghost, vec![Bit::Text(label, 12.0, 600, if on { ink() } else { ink3() }), Bit::Icon(glyph, 12.0, if on { ink() } else { Color::TRANSPARENT })]).height(if phone { 40.0 } else { 30.0 }).padding(8.0, 0.0).spacing(4.0).show(ui).clicked() { out.push(Msg::Sort(if asked == first { second } else { first })) }
        };
        let width = |ui: &Ui, s: &str| crate::press::galley(ui, s.to_string(), 12.0, 600, ink(), f32::INFINITY).size().x;
        match i {
            0 => head(ui, t("Date"), "new", "old", out),
            1 => {
                let label = t("Time");
                ui.add_space((ends - width(ui, &label) - 8.0).max(0.0));
                head(ui, label, "fast", "slow", out)
            }
            _ => { crate::press::label_at(ui.painter(), pos2(ui.max_rect().left() + ends, ui.max_rect().center().y), egui::Align2::RIGHT_CENTER, if i == 2 { "Ao5" } else { "Ao12" }, 12.0, 600, ink3()); }
        }
    }));
}

/// How tall `bests_table` is: its first line and its last keep no room over or under what they say.
fn bests_tall(row: f32) -> f32 { 24.0 + 4.0 * row + (row + 20.0) / 2.0 }

/// The best of each measure beside what it is now, a line `row` tall each: three columns, the two of times ending under
/// their names, the event over the first if it holds.
fn bests_table(ui: &mut Ui, f: &Figures, row: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), bests_tall(row)), egui::Sense::hover());
    let line = |y: f32, cells: [(String, f32, u16, Color); 3]| for (i, (s, size, weight, colour)) in cells.into_iter().enumerate() {
        let x = rect.left() + rect.width() * [0.0, 0.62, 1.0][i];
        crate::press::label_at(ui.painter(), pos2(x, y), if i == 0 { egui::Align2::LEFT_CENTER } else { egui::Align2::RIGHT_CENTER }, s, size, weight, colour);
    };
    let (best, event) = (t("Best"), f.of.label());
    let named = crate::press::width(ui, &event, 14.0, 600) + crate::press::width(ui, &best, 13.0, 500) + 12.0 < ui.available_width() * 0.62;
    line(rect.top() + 7.0, [(if named { event } else { String::new() }, 14.0, 600, ink()), (best, 13.0, 500, ink3()), (t("Current"), 13.0, 500, ink3())]);
    for (i, (label, b, now)) in f.measures.iter().enumerate() {
        let top = rect.top() + 24.0 + row * i as f32;
        ui.painter().rect_filled(Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), 1.0)), 0.0, crate::theme::line());
        line(top + row / 2.0, [(label.clone(), 16.0, 500, ink2()), (fmt_time(*b), 21.0, 600, ink()), (fmt_time(*now), 17.0, 500, ink3())]);
    }
}

/// What the two times of a session's line are.
fn best_and_mean() -> String { format!("{} · {}", t("best"), t("mean")) }

fn session_rows(ui: &mut Ui, f: &Figures, gap: f32) {
    kit::column(ui, gap, |ui| {
        for (title, first, count, b, m) in &f.sessions {
            kit::line(title.clone()).sub(format!("{} · {}", date::short(*first), solves_said(*count))).value(format!("{} · {}", fmt_time(*b), fmt_time(*m))).show(ui);
        }
    });
}

/// The daily training: how far today is, the days it was done in full in a row; nothing where there never was any.
fn routine(ui: &mut Ui, ctx: &Ctx) {
    use qbix_core::routine::{chosen, done, streak};
    let (current, longest) = streak(&ctx.store);
    let modules = chosen(&ctx.store);
    if modules.is_empty() && longest == 0 { return }
    let days_of = |n: u32| qbix_core::i18n::plural(n as usize, "{0} day", "{0} days");
    let did = modules.iter().filter(|m| done(&ctx.store, m)).count();
    kit::sec(ui, t("Daily training"), None, |ui| {
        kit::share(ui, "routine", t("Today"), format!("{did} / {}", modules.len()), did as f32 / modules.len().max(1) as f32, 20.0);
        kit::figures(ui, &[(t("Current"), days_of(current)), (t("Longest"), days_of(longest))], 2, 60.0);
    });
}

fn award_detail(ui: &mut Ui, a: &Award) {
    ui.spacing_mut().item_spacing.y = 14.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        kit::medal(ui, a.unlocked.then_some("gold"));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            tx(ui, a.badge.clone(), 20.0, 600, ink());
            kit::small(ui, format!("{} XP", a.xp));
        });
    });
    kit::body(ui, a.description.clone());
    kit::bar(ui, a.ratio as f32, if a.unlocked { ok() } else { acc() }, 4.0);
    kit::small(ui, a.detail.clone());
    tx(ui, if a.unlocked { a.unlocked_at.map_or_else(|| t("Unlocked"), |at| tf("Unlocked on {0}", &[&date::short(at)])) } else { tf("{0}% of the way", &[&((a.ratio * 100.0).round() as i32)]) }, 14.0, 600, if a.unlocked { ok() } else { ink3() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_solve_goes_back_to_the_list_it_was_opened_from() {
        let (mut p, mut ctx) = (Page::new(), Ctx::new(Store::memory()));
        let shown = |p: &Page| (p.open, p.list, p.solve);
        for m in [Msg::List(List::Solves), Msg::Solve(1)] { let _ = p.update(m, &mut ctx); }
        assert_eq!(shown(&p), (true, Some(List::Solves), Some(1)));
        p.escape();
        assert_eq!(shown(&p), (true, Some(List::Solves), None));
        p.escape();
        assert!(!p.open);
        // Deleted, it is gone from the drawer, not the list.
        for m in [Msg::List(List::Solves), Msg::Solve(1)] { let _ = p.update(m, &mut ctx); }
        p.let_go(&ctx);
        assert_eq!(shown(&p), (true, Some(List::Solves), None));
        // Opened from the page itself, it closes.
        let _ = p.update(Msg::Drawer(false), &mut ctx);
        let _ = p.update(Msg::Solve(1), &mut ctx);
        assert_eq!(shown(&p), (true, None, Some(1)));
        p.escape();
        assert!(!p.open);
    }
}
