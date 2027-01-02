//! The profile: who you are, your records, your activity and your awards (Overview); every event's figures and history
//! (Statistics); what you learned and trained (Training); every award (Awards); your races (Battles). A guest is asked
//! to sign in here, the device keeping its solves until then.
use crate::ctx::{Ahead, Ctx, Memo, spawn};
use crate::faces::Face;
use crate::icon;
use crate::kit::{self, tx, tx1};
use crate::page::{Drawer, View, piece};
use crate::picker;
use crate::press::{Bit, Look, W, press};
use crate::shell;
use crate::shape::Row;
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

    /// The level reached, and how far it is on its way to the next.
    pub fn level(&self) -> (u32, f32) {
        let (level, into, span) = achievements::level(self.summary.as_ref().map_or(0, |s| s.xp));
        (level, into as f32 / span.max(1) as f32)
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
        view.faces = Some(Box::new(move || {
            let (level, share) = self.level();
            let times: Vec<f64> = ctx.store.solves_in(&ctx.store.settings.context).rev().filter(|s| s.case_id.is_none()).filter_map(Solve::value).take(12).collect();
            let (got, all) = self.summary.as_ref().map_or((0, 0), |s| (s.awards.iter().filter(|a| a.unlocked).count(), s.awards.len()));
            let races = crate::challenges::Page::records(ctx);
            let of = |what: &str| races.iter().filter(|r| r.result == what).count();
            vec![Face::Level(level, share), Face::Times(times.into_iter().rev().collect()), Face::Icon(icon::DUMBBELL), Face::Share(got, all, Some(icon::STAR)), Face::Score(of("win"), of("loss")), Face::Stairs]
        }));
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
            view.drawer = Some(Drawer { wide: false, open: self.open, key: a.id.clone(), title: a.title.clone(), sub: Some(a.group.clone()), back: None, from: None, close: Msg::Drawer(false), body: { let a = a.clone(); piece(move |ui, _| award_detail(ui, &a)) } });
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
                    kit::scroll(ui, "sessions-list", |ui| session_rows(ui, &f));
                }
                List::Solves => {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let sort = Self::sort(ctx);
                    solve_heads(ui, &f, sort, true, out);
                    kit::rule(ui);
                    swap(ui, "solves-list", (&f.of, &f.sort), None, |ui| kit::scroll(ui, "all-statistics", |ui| self.solve_rows(ui, &f, true, out)));
                }
            });
            view.drawer = Some(Drawer { wide: false, open: self.open, key: format!("{list:?}"), title, sub: Some(sub), back: None, from: None, close: Msg::Drawer(false), body });
        }
        view
    }

    /// One's record, large, then how one came to it: a step a month it was beaten in, each higher than the last. Pressed,
    /// a step says its own.
    /// `big` is the size of its digits, `high` the room of the steps.
    fn record_steps(ui: &mut Ui, c: &Context, climb: &[Climbed], big: f32, high: f32) {
        let id = egui::Id::unique("record-step");
        let last = climb.len().saturating_sub(1);
        let at = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(last).min(last);
        kit::inset(ui, |ui| fold(ui, "record-said", (at, c), |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), big * 0.74 + 4.0), egui::Sense::hover());
            let digits = fmt_time(climb.get(at).map(|x| x.0));
            let size = big.min(100.0 * rect.width() / kit::digits_width(ui, &digits, 100.0, false).max(1.0));
            kit::digits_on(ui, pos2(rect.left(), rect.center().y), &digits, size, ink());
            let said = match climb.get(at) {
                None => tf("Your {0} solves will be counted here.", &[&c.label()]),
                Some((_, _, when)) => format!("{} · {}", tf("Your {0} record", &[&c.label()]), date::ago(*when)),
            };
            tx(ui, said, 17.0, 500, acc_ink());
        }));
        // The steps come up under the record once there are two, which signing in brings.
        fold(ui, "record-climb", climb.len() < 2, |ui| if climb.len() < 2 {
            ui.add_space(24.0);
            ui.allocate_space(vec2(1.0, 0.0));
        } else {
            ui.add_space(18.0);
            Self::climbed(ui, climb, at, high);
        });
    }

    /// The records of `climb`, a step each, the ball on the one told.
    fn climbed(ui: &mut Ui, climb: &[Climbed], at: usize, high: f32) {
        let (id, last) = (egui::Id::unique("record-step"), climb.len() - 1);
        let n = climb.len();
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), high), egui::Sense::click());
        // From the page's margin to the window's side, where the last one stands.
        let places = Row::new(rect.left() + kit::margin(), rect.right() - crate::block::float(), n);
        let of = |i: usize| { let (a, b) = places.at(i as f32); (a + b) / 2.0 };
        // The lowest has room for its two lines.
        let low = (62.0 / (high - 34.0)).max(0.3);
        let tall_of = |i: f32| (high - 34.0) * (low + (1.0 - low) * i / last as f32);
        let p = ui.painter();
        for (i, (v, month, _)) in climb.iter().enumerate() {
            let k = 0.26 + 0.74 * (i as f32 / last as f32).powf(1.25);
            let tall = tall_of(i as f32);
            let step = places.bar(p, i as f32, rect.bottom() - tall, rect.bottom(), shade_of(k));
            let y = Row::head(step);
            crate::press::label_at(p, pos2(step.center().x, y - 4.0), egui::Align2::CENTER_CENTER, fmt_time(Some(*v)), (places.wide() * 0.24).clamp(13.0, 22.0), 600, on_shade(k));
            crate::press::label_at(p, pos2(step.center().x, y + 16.0), egui::Align2::CENTER_CENTER, month, 13.0, 500, fade(on_shade(k), 0.8));
        }
        // Going on under the controls, the last one fills their round corner.
        let (seen, end) = (ui.clip_rect().bottom(), places.at(last as f32));
        if rect.bottom() >= seen && rect.bottom() - tall_of(last as f32) < seen {
            crate::block::painter(ui).rect_filled(egui::Rect::from_min_max(pos2(end.0, seen - 1.0), pos2(end.1, seen + 42.0)), 0.0, shade_of(1.0));
        }
        // Whose record is told: a ball on its step.
        let x = kit::glide(ui.ctx(), id.with("x"), at as f32, Some(at as f32), |v| Spring::with(v, 300.0, 0.7));
        let y = rect.bottom() - tall_of(x);
        let hop = (std::f32::consts::PI * (x - x.floor())).sin() * 12.0;
        let (a, b) = (of(x as usize), of((x as usize + 1).min(last)));
        p.circle_filled(pos2(a + (b - a) * x.fract(), y - 15.0 - hop), 9.0, ink());
        let near = |q: egui::Pos2| (0..n).min_by(|&i, &j| (of(i) - q.x).abs().total_cmp(&(of(j) - q.x).abs()));
        if r.clicked() && let Some(i) = r.interact_pointer_pos().and_then(near) { ui.data_mut(|d| { d.insert_temp(id, i); }) }
        r.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    /// The last twelve months, each a disc as large as it has solves; the one pressed says them.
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
        ui.add_space(10.0);
        let per = if ctx.phone { 4 } else { 12 };
        let w = ui.available_width() / per as f32;
        let h = w.min(104.0) + 22.0;
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), h * (12 / per) as f32), egui::Sense::click());
        let p = ui.painter();
        for (i, (name, n)) in year.iter().enumerate() {
            let cell = Rect::from_min_size(rect.min + vec2(w * (i % per) as f32, h * (i / per) as f32), vec2(w, h));
            let full = (h - 24.0) / 2.0;
            // As much ink as solves: the disc's area, not its width.
            let radius = if most == 0 || *n == 0 { 3.0 } else { (full * (*n as f32 / most as f32).sqrt()).max(5.0) };
            let on = picked == Some(i);
            let k = kit::glide(ui.ctx(), id.with(i), 0.0, Some(on as u8 as f32), Spring::quick).clamp(0.0, 1.0);
            let c = pos2(cell.center().x, cell.top() + full);
            p.circle_filled(c, radius, mix(if *n == 0 { track() } else { shade_of(1.0) }, ink(), k));
            let name_in = radius > 22.0;
            crate::press::label_at(p, if name_in { c } else { pos2(c.x, c.y + radius + 4.0) }, if name_in { egui::Align2::CENTER_CENTER } else { egui::Align2::CENTER_TOP }, name, 13.0, 600, if name_in { if on && is_dark() { ground() } else if on { shade_of(1.0) } else { on_shade(1.0) } } else { ink3() });
        }
        if r.clicked() && let Some(q) = r.interact_pointer_pos() {
            let i = ((q.x - rect.left()) / w) as usize + per * ((q.y - rect.top()) / h) as usize;
            ui.data_mut(|d| if i < 12 && picked != Some(i) { d.insert_temp(id, i); } else { d.remove::<usize>(id); });
        }
        r.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    /// The sign-in's page is no more waited for.
    fn give_up(&mut self) { if let Some((_, given_up)) = self.web.take() { given_up.store(true, Ordering::Relaxed) } }

    /// A guest's way in, a pebble of its own: what an account is for, and what opens the server's page to sign in on (a bare
    /// username on a test server).
    fn sign_in(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let phone = ctx.phone;
        egui::Frame::new().fill(sunken().into()).corner_radius(if phone { 30 } else { 40 }).inner_margin(egui::Margin::symmetric(if phone { 20 } else { 34 }, if phone { 20 } else { 26 })).show(ui, |ui| {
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

    fn life(&self, ui: &mut Ui, ctx: &Ctx, Life { of: c, days, streak: streak_days, bests, climb, year }: &Life, out: &mut Vec<Msg>) {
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
        let [_, ao5, ao12] = *bests;
        let signed_in = ctx.store.signed_in();
        let room = ui.available_height();
        kit::melting_scroll(ui, "overview", |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let from = ui.cursor().top();
            let (mut big, mut high) = (150.0, 300.0);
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
                        ui.set_width(if ctx.phone { ui.available_width() } else { 360.0 });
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
                ui.add_space(if ctx.phone { 20.0 } else { 32.0 });
                if self.wrapped.invite(ui, ctx) { out.push(Msg::Year(crate::wrapped::Msg::Open)) }
                // A phone's record and its steps share what the figures under them leave of the window (243 with their gaps):
                // these are seen whole.
                if ctx.phone {
                    let left = room - (ui.cursor().top() - from) - 243.0;
                    (big, high) = ((left * 0.43).clamp(72.0, 128.0), (left * 0.68).clamp(124.0, 290.0));
                }
                fold(ui, "account", signed_in, |ui| if !signed_in {
                    self.sign_in(ui, ctx, out);
                    ui.add_space(30.0);
                    ui.allocate_space(vec2(1.0, 0.0));
                });
            });
            Self::record_steps(ui, c, climb, big, high);
            // The last step goes on into what else is one's own: the averages, the days in a row.
            kit::shore(ui, |ui| {
                let days_of = |n: u32| qbix_core::i18n::plural(n as usize, "{0} day", "{0} days");
                let averages = [("Ao5".to_string(), fmt_time(ao5)), ("Ao12".to_string(), fmt_time(ao12))];
                let days = [(t("Streak"), days_of(streak_days.0)), (t("Best streak"), days_of(streak_days.1)), (t("Solves"), crate::wca::grouped(ctx.store.solves.len() as i64))];
                if ctx.phone {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    kit::figures(ui, &averages, 2, 84.0);
                    kit::figures(ui, &days, 3, 68.0);
                } else {
                    kit::figures(ui, &[&averages[..], &days].concat(), 5, 128.0);
                }
                ui.add_space(20.0);
                routine(ui, ctx);
            });
            ui.add_space(34.0);
            kit::inset(ui, |ui| Self::months(ui, ctx, year));
            ui.add_space(26.0);
            kit::inset(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 32.0;
                let practised = |ui: &mut Ui| {
                    let mut aside = |ui: &mut Ui| kit::aside(ui, qbix_core::i18n::plural(active, "{0} day practised", "{0} days practised"));
                    kit::sec(ui, t("Activity"), Some(&mut aside), |ui| crate::charts::heat(ui, days, date::today(), if ctx.phone { 118.0 } else { 170.0 }));
                };
                let mut badges = |ui: &mut Ui| {
                    let mut aside = |ui: &mut Ui| kit::aside(ui, tf("{0} of {1}", &[&summary.map_or(0, |s| s.unlocked), &summary.map_or(0, |s| s.awards.len())]));
                    kit::sec(ui, t("Badges"), Some(&mut aside), |ui| self.award_cards(ui, &recent, out));
                };
                if ctx.phone {
                    practised(ui);
                    badges(ui);
                } else {
                    halves(ui, practised, badges);
                }
                ui.add_space(0.0);
            });
        });
    }

    /// Awards as cards, as many a row as fit whatever there are, so that a group's stand under another's: each its medal
    /// once won, what it asks, how far it is.
    fn award_cards(&self, ui: &mut Ui, list: &[&Award], out: &mut Vec<Msg>) {
        const WIDE: f32 = 290.0;
        let across = ((ui.available_width() + 10.0) / (WIDE + 10.0)) as usize;
        kit::grid(ui, list.len().max(across), WIDE, 10.0, |i, ui| {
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
                if a.unlocked { tx1(ui, format!("{} XP", a.xp), 13.0, 600, ok()); } else { kit::bar(ui, a.ratio as f32, acc(), 4.0); }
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
        const GAP: f32 = 12.0;
        const FOOT: f32 = 46.0;
        let room = ui.available_height();
        let spread = ctx.store.settings.pref("profile.chart") == Some("distribution");
        kit::wide_scroll(ui, "statistics", |ui| {
            let from = ui.cursor().top();
            ui.spacing_mut().item_spacing.y = GAP;
            kit::inset(ui, |ui| swap(ui, "bests", &f.of, None, |ui| gaps(ui, f, (room * 0.36).clamp(210.0, 290.0))));
            kit::inset(ui, |ui| {
                ui.spacing_mut().item_spacing.y = GAP;
                kit::figures(ui, &f.volume(), 3, 60.0);
                let charts = [("history", "History"), ("distribution", "Distribution")];
                if let Some(i) = kit::segments_of(ui, &charts.map(|(id, name)| (t(name), (id == "distribution") == spread)), true) { out.push(Msg::Chart(charts[i].0)) }
                swap(ui, "chart", spread, None, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    // What it is of, then the time it covers.
                    let (of, over) = if spread { (format!("{} {}", t("median"), fmt_time(f.spread.median())), f.range()) } else { (f.average().unwrap_or_default(), f.period()) };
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
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let w = (ui.available_width() - 8.0) / 2.0;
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
        let Figures { of: c, sort, mean, spread, .. } = f;
        // The solves' table: a card of its own, its rows reaching its edges.
        let table = |ui: &mut Ui, out: &mut Vec<Msg>, scroll: bool| {
            egui::Frame::new().fill(sunken().into()).corner_radius(kit::CARD).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::Frame::new().inner_margin(Margin { left: 16, right: 16, top: 14, bottom: 4 }).show(ui, |ui| {
                    egui::Sides::new().show(ui, |ui| tx1(ui, t("Solves"), 13.0, 600, ink3()), |ui| swap(ui, "solves-count", c, None, |ui| tx1(ui, f.count(), 13.0, 500, ink3())));
                });
                solve_heads(ui, f, asked, false, out);
                kit::rule(ui);
                if scroll { swap(ui, "solves-list", (c, sort), None, |ui| kit::scroll(ui, "all-statistics", |ui| self.solve_rows(ui, figures, false, out))) } else { self.solve_rows(ui, figures, false, out) }
            });
        };
        let history = |ui: &mut Ui| {
            let mut aside = |ui: &mut Ui| swap(ui, "history-range", c, None, |ui| kit::aside(ui, f.range()));
            kit::sec(ui, t("History"), Some(&mut aside), |ui| f.trend(ui, 170.0));
        };
        let distribution = |ui: &mut Ui| {
            let mut aside = |ui: &mut Ui| swap(ui, "distribution-means", c, None, |ui| kit::aside(ui, format!("{} {} · {} {}", t("mean"), fmt_time(*mean), t("median"), fmt_time(spread.median()))));
            kit::sec(ui, t("Distribution"), Some(&mut aside), |ui| crate::charts::spread(ui, spread, 170.0, solves_said));
        };
        let numbers = |ui: &mut Ui| swap(ui, "bests", c, None, |ui| {
            kit::sec(ui, format!("{} · {}", t("Bests and current"), c.label()), None, |ui| {
                kit::rule(ui);
                bests_table(ui, f, true, 46.0)
            });
        });
        let volume = |ui: &mut Ui| kit::sec(ui, t("Volume"), None, |ui| kit::stats(ui, f.volume().to_vec()));
        let sessions = |ui: &mut Ui| {
            let mut aside = |ui: &mut Ui| kit::aside(ui, best_and_mean());
            kit::sec(ui, t("Sessions"), Some(&mut aside), |ui| session_rows(ui, f));
        };
        // One column where the window is too narrow for two.
        if ctx.width < 1140.0 {
            kit::wide_scroll(ui, "statistics", |ui| {
                ui.spacing_mut().item_spacing.y = 30.0;
                kit::band(ui, 0, 20.0, numbers);
                kit::inset(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 32.0;
                    halves(ui, history, distribution);
                    fold(ui, "statistics-rest", (c, sort), |ui| {
                        ui.spacing_mut().item_spacing.y = 32.0;
                        volume(ui);
                        sessions(ui);
                        table(ui, out, false);
                    });
                    ui.add_space(0.0);
                });
            });
            return;
        }
        // The desktop: the charts over the solves, which take the height left and scroll alone; the figures aside.
        let room = kit::rest(ui);
        let pane = Rect::from_min_max(pos2(room.right() - 400.0, room.top()), room.max);
        let main = Rect::from_min_max(pos2(room.left(), room.top() + 10.0), pos2(pane.left() - 32.0, room.bottom()));
        kit::place(ui, main, Align::Min, |ui| {
            ui.spacing_mut().item_spacing.y = 28.0;
            let w = ui.available_width();
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 32.0;
                ui.allocate_ui(vec2((w - 32.0) * 0.6, 220.0), |ui| history(ui));
                ui.allocate_ui(vec2((w - 32.0) * 0.4, 220.0), |ui| distribution(ui));
            });
            ui.add_space(12.0);
            table(ui, out, true);
        });
        kit::place(ui, pane, Align::Min, |ui| kit::scroll(ui, "statistics-side", |ui| egui::Frame::new().inner_margin(kit::PANE).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 32.0;
            kit::on_colour(ui, numbers);
            fold(ui, "statistics-side", c, |ui| {
                ui.spacing_mut().item_spacing.y = 32.0;
                volume(ui);
                sessions(ui);
            });
        })));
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
        let figures = |ui: &mut Ui| kit::stats(ui, vec![(t("Tries"), tries.to_string()), (t("Cases trained"), trained.to_string()), (t("Due"), due.to_string())]);
        if ctx.phone {
            return kit::wide_scroll(ui, "profile-training", |ui| {
                ui.spacing_mut().item_spacing.y = 26.0;
                kit::band(ui, 0, 18.0, |ui| kit::sec(ui, t("Training numbers"), None, figures));
                kit::inset(ui, |ui| kit::sec(ui, t("Slowest cases"), None, slowest));
                ui.vertical(|ui| {
                    kit::inset(ui, |ui| {
                        kit::label(ui, t("Cases learned"));
                        for i in 0..sets.len() { set(ui, i) }
                    });
                });
            });
        }
        kit::split(ui, false, "profile-training", aside_width(ctx), &mut (), |ui, _| {
            ui.spacing_mut().item_spacing.y = 32.0;
            kit::on_colour(ui, |ui| kit::sec(ui, t("Training numbers"), None, figures));
            kit::sec(ui, t("Cases learned"), None, |ui| kit::grid(ui, sets.len(), 340.0, 14.0, |i, ui| set(ui, i)));
        }, |ui, _| kit::sec(ui, t("Slowest cases"), None, slowest));
    }

    /// The level, a medal per category (bronze, silver, gold by the share of its awards won), then the chosen
    /// category's awards, which take the rest of a desktop's page.
    fn awards(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(summary) = &self.summary else { return };
        let phone = ctx.phone;
        // A window too low for both scrolls them as one, as a phone does.
        if phone || ui.available_height() < 460.0 {
            let picked = std::cell::Cell::new(false);
            let all = |ui: &mut Ui| {
                ui.spacing_mut().item_spacing.y = 32.0;
                let before = out.len();
                self.medals(ui, ctx, summary, out);
                picked.set(out.len() > before);
                let top = ui.cursor().min;
                fold(ui, "awards-list", self.category, |ui| self.award_groups(ui, summary, out));
                // Chosen from over them, they come up to be read.
                if picked.get() && top.y > ui.clip_rect().center().y { ui.scroll_to_rect(Rect::from_min_size(top, vec2(10.0, ui.clip_rect().height() - 20.0)), Some(Align::Min)) }
                ui.add_space(0.0);
            };
            if phone { kit::wide_scroll(ui, "awards", |ui| kit::inset(ui, all)) } else { kit::scroll(ui, "awards", |ui| egui::Frame::new().inner_margin(kit::PANE).show(ui, all).inner) }
            return;
        }
        ui.spacing_mut().item_spacing.y = 24.0;
        egui::Frame::new().inner_margin(Margin { top: 10, right: 10, ..Margin::ZERO }).show(ui, |ui| self.medals(ui, ctx, summary, out));
        swap(ui, "awards-list", self.category, Some(vec2(self.toward, 0.0)), |ui| {
            kit::scroll(ui, &format!("awards-{}", self.category), |ui| egui::Frame::new().inner_margin(Margin { top: 0, ..kit::PANE }).show(ui, |ui| self.award_groups(ui, summary, out)))
        });
    }

    /// The level and the medals, the one of the category shown marked.
    fn medals(&self, ui: &mut Ui, ctx: &Ctx, summary: &Summary, out: &mut Vec<Msg>) {
        let phone = ctx.phone;
        let (lvl, into, span) = achievements::level(summary.xp);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 24.0;
            kit::sec(ui, t("Level"), None, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    tx1(ui, lvl.to_string(), 48.0, 600, ink());
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        ui.add_space(12.0);
                        egui::Sides::new().show(ui, |ui| tx1(ui, format!("{} XP", crate::wca::grouped(summary.xp as i64)), 15.0, 600, ink()), |ui| tx1(ui, tf("{0} XP to level {1}", &[&(span - into), &(lvl + 1)]), 13.0, 400, ink3()));
                        kit::bar(ui, into as f32 / span as f32, acc(), 4.0);
                    });
                });
            });
            let mut aside = |ui: &mut Ui| kit::aside(ui, t("Bronze · silver · gold"));
            kit::sec(ui, t("Medals"), Some(&mut aside), |ui| {
                // What each has to win next, on as many lines as the longest takes: the cards stay as tall.
                let whats = CATEGORIES.map(|(id, _)| {
                    let next = summary.awards.iter().filter(|a| a.category == id && !a.unlocked).max_by(|a, b| a.ratio.total_cmp(&b.ratio));
                    next.map_or_else(|| t("All won"), |a| format!("{} {}", t("next:"), a.title))
                });
                let tallest = std::cell::OnceCell::new();
                // A card a category, its medal by the share of its awards won; the one shown is marked.
                kit::grid(ui, CATEGORIES.len(), 190.0, if phone { 6.0 } else { 10.0 }, |i, ui| {
                    let (id, name) = CATEGORIES[i];
                    let list: Vec<&Award> = summary.awards.iter().filter(|a| a.category == id).collect();
                    let won = list.iter().filter(|a| a.unlocked).count();
                    let share = won as f32 / list.len().max(1) as f32;
                    let tier = if won == 0 { None } else if share >= 1.0 { Some("gold") } else if share >= 0.5 { Some("silver") } else { Some("bronze") };
                    let next = list.iter().filter(|a| !a.unlocked).max_by(|a, b| a.ratio.total_cmp(&b.ratio));
                    let what = &whats[i];
                    let count = tf("{0} of {1}", &[&won, &list.len()]);
                    let pressed = kit::card_button(ui, ("medal", id), id == self.category, |ui| {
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
        // The stages side by side, each as long as its share, 2 apart.
        let stack = |ui: &mut Ui, parts: [f64; 4], height: f32| {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
            let weights = parts.map(|v| ((v.max(1.0) / 10.0) as u16 + 1) as f32);
            let total: f32 = weights.iter().sum();
            let room = rect.width() - 6.0;
            let mut x = rect.left();
            for (i, w) in weights.iter().enumerate() {
                let wide = room * w / total;
                crate::surface::fill(ui.painter(), Rect::from_min_size(pos2(x, rect.top()), vec2(wide, height)), 2.0, hue(STAGES[i].1));
                x += wide + 2.0;
            }
        };
        let phone = ctx.phone;
        // Where the window is wide enough, the solves take the other half of it, in columns.
        let side = if ctx.width >= 1240.0 { 0.0 } else { aside_width(ctx) };
        kit::split(
            ui,
            phone,
            "analysis",
            side,
            &mut (),
            |ui, _| {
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
                        if let Some(c) = dot { crate::surface::fill(ui.painter(), Rect::from_center_size(pos2(rect.left() + 4.0, y), vec2(8.0, 8.0)), 2.0, c) }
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
            },
            |ui, _| {
                kit::sec(ui, t("Solves"), None, |ui| {
                    kit::grid(ui, solves.len(), 300.0, 6.0, |i, ui| {
                        let (time, turns, tps, parts) = &solves[i];
                        let parts = *parts;
                        kit::line(time.clone()).sub(format!("{} · {}", tf("{0} moves", &[turns]), tf("{0} TPS", &[&format!("{tps:.1}")]))).right(move |ui| { ui.allocate_ui(vec2(if phone { 90.0 } else { 120.0 }, 8.0), |ui| stack(ui, parts, 8.0)); }).show(ui);
                    });
                });
            },
        );
    }

    fn battles(&self, ui: &mut Ui, ctx: &Ctx) {
        let list = crate::challenges::Page::records(ctx);
        if list.is_empty() {
            kit::middle(ui, "no-battles", |ui| kit::empty(ui, t("No race yet"), t("Face someone in Challenges: your races show here.")));
            return;
        }
        let (w, l) = (list.iter().filter(|r| r.result == "win").count(), list.iter().filter(|r| r.result == "loss").count());
        let total = list.len();
        kit::scroll(ui, "battles", |ui| {
            egui::Frame::new().inner_margin(Margin { top: 8, right: kit::bar_room(), bottom: 24, left: 0 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 32.0;
                kit::stats(ui, vec![(t("Duels won"), w.to_string()), (t("Duels lost"), l.to_string()), (t("Duels"), total.to_string())]);
                kit::sec(ui, t("History"), None, |ui| kit::grid(ui, list.len(), 380.0, 6.0, |i, ui| {
                    let r = &list[i];
                    let (word, colour) = match r.result.as_str() {
                        "win" => (t("Won"), ok()),
                        "loss" => (t("Lost"), bad()),
                        _ => (t("Draw"), ink3()),
                    };
                    let who = r.opponent.clone();
                    kit::line(r.opponent.clone()).lead(move |ui| { kit::avatar(ui, &who, 36.0); }).sub(format!("{} · {} vs {} · {}", crate::challenges::label_of(&r.event), fmt_time(qbix_core::time::average_of(&r.mine)), fmt_time(qbix_core::time::average_of(&r.theirs)), date::short(r.at))).right(move |ui| { tx1(ui, word, 14.0, 700, colour); }).show(ui);
                }));
            });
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

/// The best of each measure and what it is now, a pill from the one up to the other: the shorter, the nearer one is to one's
/// best. All of them on one scale, the fastest at the foot.
fn gaps(ui: &mut Ui, f: &Figures, tall: f32) {
    const GAP: f32 = 8.0;
    /// The room of a time over a pill or under it, and of a name.
    const WORDS: f32 = 26.0;
    let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), tall), egui::Sense::hover());
    let all: Vec<(&String, f64, Option<f64>)> = f.measures.iter().filter_map(|(name, best, now)| Some((name, (*best)?, *now))).collect();
    if all.is_empty() { return }
    let lo = all.iter().map(|x| x.1).fold(f64::MAX, f64::min);
    let hi = all.iter().map(|x| x.2.unwrap_or(x.1).max(x.1)).fold(0.0, f64::max).max(lo * 1.05);
    let w = (room.width() - GAP * (all.len() - 1) as f32) / all.len() as f32;
    // A pill is round at both ends, even where the two times are one.
    let round = (w * 0.34).min(15.0);
    let (top, foot) = (room.top() + WORDS + 10.0 + round, room.bottom() - 2.0 * WORDS - 8.0 - round);
    let y = |v: f64| foot - (foot - top) * ((v - lo) / (hi - lo)) as f32;
    let p = ui.painter();
    for (i, (name, best, now)) in all.into_iter().enumerate() {
        let x = room.left() + (w + GAP) * i as f32;
        let (track, middle) = (Rect::from_min_max(pos2(x, room.top()), pos2(x + w, room.bottom() - WORDS + 2.0)), x + w / 2.0);
        crate::surface::fill(p, track, (w / 2.0).min(30.0), sunken());
        let (up, down) = (y(now.unwrap_or(best).max(best)), y(best));
        let arrives = kit::glide(ui.ctx(), egui::Id::unique(("gap", name)), down, Some(up), crate::spring::Spring::smooth);
        crate::surface::fill(p, Rect::from_min_max(pos2(middle - round, arrives - round), pos2(middle + round, down + round)), round, fade(acc(), 0.32));
        p.circle_filled(pos2(middle, down), round, acc());
        if now.is_some() { p.circle_filled(pos2(middle, arrives), round * 0.42, acc()); }
        let write = |y: f32, side: egui::Align2, s: String, size: f32, weight: u16, c: Color| {
            let size = (size * (w - 6.0) / crate::press::width(ui, &s, size, weight).max(1.0)).min(size);
            crate::press::label_at(p, pos2(middle, y), side, s, size, weight, c);
        };
        if let Some(now) = now { write(arrives - round - 5.0, egui::Align2::CENTER_BOTTOM, fmt_time(Some(now)), 14.0, 500, ink2()) }
        write(down + round + 5.0, egui::Align2::CENTER_TOP, fmt_time(Some(best)), 17.0, 600, ink());
        write(room.bottom(), egui::Align2::CENTER_BOTTOM, name.clone(), 13.0, 500, ink3());
    }
}

/// The best of each measure beside what it is now, a line `row` tall each: three columns, the two of times ending under
/// their names. `ruled`, the last one is underlined as the others; otherwise the event is named over them, if it holds.
fn bests_table(ui: &mut Ui, f: &Figures, ruled: bool, row: f32) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let line = |ui: &mut Ui, h: f32, rule: bool, cells: [(String, f32, u16, Color); 3]| {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
        for (i, (s, size, weight, colour)) in cells.into_iter().enumerate() {
            let x = [0.0, 0.62, 1.0][i];
            crate::press::label_at(ui.painter(), pos2(rect.left() + rect.width() * x, rect.center().y), if i == 0 { egui::Align2::LEFT_CENTER } else { egui::Align2::RIGHT_CENTER }, s, size, weight, colour);
        }
        if rule { kit::rule(ui) }
    };
    let (best, event) = (t("Best"), f.of.label());
    let named = !ruled && crate::press::width(ui, &event, 14.0, 600) + crate::press::width(ui, &best, 12.0, 500) + 12.0 < ui.available_width() * 0.62;
    line(ui, 34.0, true, [(if named { event } else { String::new() }, 14.0, 600, ink()), (best, 12.0, 500, ink3()), (t("Current"), 12.0, 500, ink3())]);
    for (i, (label, b, now)) in f.measures.iter().enumerate() { line(ui, row, ruled || i + 1 < f.measures.len(), [(label.clone(), 16.0, 500, ink2()), (fmt_time(*b), 21.0, 600, ink()), (fmt_time(*now), 17.0, 500, ink3())]) }
}

/// What the two times of a session's line are.
fn best_and_mean() -> String { format!("{} · {}", t("best"), t("mean")) }

fn session_rows(ui: &mut Ui, f: &Figures) {
    kit::rows(ui, |ui| {
        for (title, first, count, b, m) in &f.sessions {
            kit::line(title.clone()).sub(format!("{} · {}", date::short(*first), solves_said(*count))).value(format!("{} · {}", fmt_time(*b), fmt_time(*m))).show(ui);
        }
    });
}

/// The daily training: the days it was done in full in a row, and how far today is.
fn routine(ui: &mut Ui, ctx: &Ctx) {
    use qbix_core::routine::{chosen, done, streak};
    let (current, longest) = streak(&ctx.store);
    let days_of = |n: u32| qbix_core::i18n::plural(n as usize, "{0} day", "{0} days");
    let modules = chosen(&ctx.store);
    kit::sec(ui, t("Daily training"), None, |ui| kit::stats(ui, vec![(t("Current"), days_of(current)), (t("Longest"), days_of(longest)), (t("Today"), format!("{} / {}", modules.iter().filter(|m| done(&ctx.store, m)).count(), modules.len()))]));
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
