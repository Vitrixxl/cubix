//! The profile: who you are, your records, your activity and your awards (Overview); every event's figures and history
//! (Statistics); what you learned and trained (Training); every award (Awards); your races (Battles). A guest is asked
//! to sign in here, the device keeping its solves until then.
use crate::ctx::{Ctx, Memo, spawn};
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
use qbix_core::store::Solve;
use qbix_core::time::{best, fmt_time, last_average, mean, rolling};
use qbix_core::{date, t, tf};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tab {
    Overview,
    Statistics,
    Training,
    Awards,
    Battles,
    Analysis,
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
    /// Signing in through the browser, with Google or the WCA.
    Web(&'static str),
    WebStarted(Result<account::AppSignIn, ApiError>),
    WebPolled(Result<Option<Auth>, ApiError>),
    WebCancel,
    /// The sign-in page's address, for a browser the app could not open or another one.
    WebCopy,
    Category(&'static str),
    Award(String),
    Drawer(bool),
    /// The order of the statistics' solves: `new`, `old`, `fast` or `slow`.
    Sort(&'static str),
    /// A solve of the statistics, opened.
    Solve(i64),
    /// A solve's quick actions, from its row: a penalty given or taken back, deleting it (the timer does them).
    Penalty(i64, qbix_core::time::Penalty),
    Delete(i64),
}

pub struct Page {
    config: Option<Config>,
    /// A sign-in waiting in the browser: its code, and when it was started.
    web: Option<(String, std::time::Instant)>,
    /// No browser could be opened for it: the person opens its page themselves.
    unopened: bool,
    with: &'static str,
    name: String,
    busy: bool,
    error: Option<String>,
    menu: Spring,
    menu_open: bool,
    category: &'static str,
    award: Option<String>,
    pub open: bool,
    summary: Option<Summary>,
    revision: u64,
    /// The solve the statistics show in the drawer.
    pub solve: Option<i64>,
    figures: Memo<Context, Figures>,
    /// The order the statistics list their solves in: the first ones, by their places in the figures.
    order: Memo<(Context, String), Vec<usize>>,
    /// The overview's: the solves of each day, the days in a row (now, at best), the timer's event's records.
    activity: Memo<(Context, i64), (HashMap<i64, usize>, (u32, u32), [Option<f64>; 3])>,
    /// The training tab's, for a puzzle: each set's line (name, what is learned and trained, the share learned, all
    /// of it), the tries, the cases trained, those due, the slowest cases with their means.
    trained: Memo<(String, i64), TrainedFigures>,
    /// The records of the timer's event, one a month they were beaten in, the last ones; the solves of each month of the
    /// last twelve.
    climb: Memo<Context, Vec<Climbed>>,
    year: Memo<i64, Vec<(String, usize)>>,
    /// What the solves of a smart cube say, cut into their stages.
    stages: Memo<(), Stages>,
    /// Where the awards of the category chosen come from: its place among the others, against the one before.
    toward: f32,
}

/// Of each stage of a solve (cross, F2L, OLL, PLL): its time, its moves, its recognition, the last two in means only.
struct Stages {
    mean: [(f64, f64, f64); 4],
    /// The last ones: their places in the store, their moves, the time of each stage.
    solves: Vec<(usize, usize, [f64; 4])>,
}

/// The awards' categories: their id, their name.
const CATEGORIES: [(&str, &str); 5] = [("knowledge", "Knowledge"), ("speed", "Speed"), ("average", "Average"), ("volume", "Volume"), ("dedication", "Dedication")];

/// A record: its time, the month it was beaten in, the moment.
type Climbed = (f64, String, i64);

type TrainedFigures = (Vec<(String, String, String, f32, bool)>, usize, usize, usize, Vec<(&'static qbix_core::catalog::Case, f64)>);

/// The statistics of an event, worked out once per change: its solves, by their places in the store, each one's time and
/// its Ao5 and Ao12, the bests and current averages, the mean and the median, the sessions (the 30 newest: their first
/// solve, their count, best and mean), and the line of the history, an average of `window` solves.
struct Figures {
    at: Vec<usize>,
    values: Vec<Option<f64>>,
    measures: [(String, Option<f64>, Option<f64>); 5],
    /// The times kept, the fastest first.
    sorted: Vec<f64>,
    mean: Option<f64>,
    sessions: Vec<(i64, usize, usize, Option<f64>, Option<f64>)>,
    ao5: Vec<Option<f64>>,
    ao12: Vec<Option<f64>>,
    window: usize,
    averages: Vec<Option<f64>>,
    trend: crate::charts::Trend,
}

impl Figures {
    fn of(store: &qbix_core::store::Store, c: &Context) -> Self {
        let at: Vec<usize> = store.solves.iter().enumerate().filter(|(_, s)| s.puzzle_id == c.puzzle && s.solve_mode == c.solve_mode && s.scramble_type == c.scramble_type && s.case_id.is_none()).map(|(i, _)| i).collect();
        let solves: Vec<&Solve> = at.iter().map(|&i| &store.solves[i]).collect();
        let values: Vec<Option<f64>> = solves.iter().map(|s| s.value()).collect();
        let (ao5, ao12) = (rolling(&values, 5), rolling(&values, 12));
        let best_of = |n: usize| rolling(&values, n).into_iter().flatten().reduce(f64::min);
        let last = values.last().copied().flatten();
        let measures = [(t("Single"), best(&values), last), ("Ao5".to_string(), ao5.iter().flatten().copied().reduce(f64::min), last_average(&values, 5)), ("Ao12".to_string(), ao12.iter().flatten().copied().reduce(f64::min), last_average(&values, 12)), ("Ao50".to_string(), best_of(50), last_average(&values, 50)), ("Ao100".to_string(), best_of(100), last_average(&values, 100))];
        let n = values.len();
        let mut sorted: Vec<f64> = values.iter().flatten().copied().collect();
        sorted.sort_by(f64::total_cmp);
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
            (*id, list[0], list.len(), best(&v), mean(&v))
        }).collect();
        let window = if n > 200 { 50 } else { 12.min(n.max(3)) };
        let averages = rolling(&values, window);
        let trend = crate::charts::Trend::of(&values, &averages);
        Self { mean: mean(&values), at, values, measures, sorted, sessions, ao5, ao12, window, averages, trend }
    }

    /// The first `shown` solves in the order their headers ask for: pressing one sorts by it, pressing it again turns it
    /// round.
    fn order(&self, sort: &str, shown: usize) -> Vec<usize> {
        let n = self.values.len();
        let mut order: Vec<usize> = match sort {
            "old" => (0..n.min(shown)).collect(),
            "fast" | "slow" => {
                let mut all: Vec<usize> = (0..n).collect();
                // A DNF has no time: last either way.
                all.sort_by(|a, b| match (self.values[*a], self.values[*b]) {
                    (Some(x), Some(y)) => if sort == "fast" { x.total_cmp(&y) } else { y.total_cmp(&x) },
                    (x, y) => y.is_some().cmp(&x.is_some()),
                });
                all
            }
            _ => (0..n).rev().take(shown).collect(),
        };
        order.truncate(shown);
        order
    }
}

impl Page {
    pub fn new() -> Self {
        Self { config: None, web: None, unopened: false, with: "google", name: String::new(), busy: false, error: None, menu: Spring::dialog(0.0), menu_open: false, category: "speed", award: None, open: false, summary: None, revision: u64::MAX, solve: None, figures: Default::default(), order: Default::default(), activity: Default::default(), trained: Default::default(), climb: Default::default(), year: Default::default(), stages: Default::default(), toward: 1.0 }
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
        let mut tasks = vec![];
        if !ctx.store.signed_in() && self.config.is_none() {
            let api = ctx.api();
            tasks.push(Task::perform(spawn(move || account::config(&api)), Msg::Config));
        }
        Task::batch(tasks)
    }

    pub fn refresh(&mut self, ctx: &Ctx) {
        if self.revision != ctx.store.revision {
            self.summary = Some(achievements::compute(&ctx.store));
            self.revision = ctx.store.revision;
            // The solve open was deleted: its drawer closes.
            if self.solve.is_some_and(|id| ctx.store.get(id).is_none()) { self.open = false }
        }
    }

    pub fn step_motion(&mut self, dt: f32) -> bool { self.menu.step(dt) }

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
            Msg::Web(with) => {
                self.busy = true;
                self.error = None;
                self.with = with;
                let api = ctx.api();
                return Task::perform(spawn(move || account::app_start(&api)), Msg::WebStarted);
            }
            Msg::WebStarted(r) => {
                self.busy = false;
                match r {
                    Ok(s) => {
                        self.unopened = !crate::ctx::open_url(&account::app_page(&ctx.store.settings.server, &s.code, self.with));
                        self.web = Some((s.code.clone(), qbix_core::clock::now()));
                        return self.poll(ctx, s.code);
                    }
                    Err(e) => self.error = Some(e.message()),
                }
            }
            // Asked again every two seconds, until the page has signed in or its ten minutes are over.
            Msg::WebPolled(r) => {
                let Some((code, since)) = self.web.clone() else { return Task::none() };
                match r {
                    Ok(Some(auth)) => {
                        self.web = None;
                        return self.update(Msg::SignedIn(Ok(auth)), ctx);
                    }
                    Ok(None) | Err(ApiError::Network(_)) if since.elapsed().as_secs() < 600 && !ctx.store.signed_in() => return self.poll(ctx, code),
                    Ok(None) | Err(ApiError::Network(_)) => self.web = None,
                    Err(e) => {
                        self.web = None;
                        self.error = Some(e.message());
                    }
                }
            }
            Msg::WebCancel => self.web = None,
            Msg::WebCopy => if let Some((code, _)) = &self.web {
                ctx.toast(t("Link copied"));
                return Task::copy(account::app_page(&ctx.store.settings.server, code, self.with));
            },
            Msg::Config(r) => self.config = r.ok(),
            Msg::SignedIn(r) => {
                self.busy = false;
                match r {
                    Ok(auth) if !auth.user.is_guest => {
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
                self.open = true;
            }
            Msg::Solve(id) => {
                // Pressed again, the open solve closes.
                self.open = !(self.open && self.solve == Some(id));
                self.solve = Some(id);
            }
            Msg::Drawer(open) => self.open = open,
            Msg::Penalty(..) | Msg::Delete(_) => {}
        }
        Task::none()
    }

    pub fn escape(&mut self) {
        if self.menu_open {
            self.menu_open = false;
            self.menu.to(0.0);
        } else {
            self.open = false;
        }
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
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
        // A phone's overview opens on who one is and one's record: it needs no other title.
        if tab == Tab::Overview && ctx.phone { view.title = String::new() }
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
            view.drawer = Some(Drawer { wide: false, open: self.open, key: a.id.clone(), title: a.title.clone(), sub: Some(a.group.clone()), back: None, close: Msg::Drawer(false), body: piece(move |ui, _| award_detail(ui, a)) });
        }
        view
    }

    /// The records of an event as they were beaten, the last of each month, six months of them at most.
    fn climb(ctx: &Ctx, c: &Context) -> Vec<Climbed> {
        let mut out: Vec<(i64, Climbed)> = vec![];
        let mut record = f64::MAX;
        for s in standard(ctx, c) {
            let Some(v) = s.value().filter(|v| *v < record) else { continue };
            record = v;
            let (k, name) = date::month(s.at());
            match out.last_mut() {
                Some(m) if m.0 == k => m.1 = (v, name, s.at()),
                _ => out.push((k, (v, name, s.at()))),
            }
        }
        out.split_off(out.len().saturating_sub(6)).into_iter().map(|m| m.1).collect()
    }

    /// The solves of each of the last twelve months, this one last.
    fn year(ctx: &Ctx) -> Vec<(String, usize)> {
        let this = date::month(qbix_core::store::now_ms() as i64).0;
        let mut counts = [0usize; 12];
        for s in &ctx.store.solves {
            let back = this - date::month(s.at()).0;
            if (0..12).contains(&back) { counts[11 - back as usize] += 1 }
        }
        counts.into_iter().enumerate().map(|(i, n)| (date::month_name((this - 11 + i as i64).rem_euclid(12) as usize), n)).collect()
    }

    /// One's record, large, then how one came to it: a step a month it was beaten in, each higher than the last. Pressed,
    /// a step says its own.
    fn record_steps(ui: &mut Ui, ctx: &Ctx, c: &Context, climb: &[Climbed]) {
        let id = egui::Id::unique("record-step");
        let last = climb.len().saturating_sub(1);
        let at = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(last).min(last);
        let big = if ctx.phone { (ctx.height * 0.15).clamp(84.0, 128.0) } else { 150.0 };
        kit::inset(ui, |ui| fold(ui, "record-said", at, |ui| {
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
            Self::climbed(ui, ctx, climb, at);
        });
    }

    /// The records of `climb`, a step each, the ball on the one told.
    fn climbed(ui: &mut Ui, ctx: &Ctx, climb: &[Climbed], at: usize) {
        let (id, last) = (egui::Id::unique("record-step"), climb.len() - 1);
        let n = climb.len();
        let high = if ctx.phone { (ctx.height * 0.3).clamp(180.0, 290.0) } else { 300.0 };
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), high), egui::Sense::click());
        let wide = rect.width() / n as f32;
        // The lowest has room for its two lines.
        let low = (62.0 / (high - 34.0)).max(0.3);
        let tall_of = |i: f32| (high - 34.0) * (low + (1.0 - low) * i / last as f32);
        let p = ui.painter();
        for (i, (v, month, _)) in climb.iter().enumerate() {
            let k = 0.26 + 0.74 * (i as f32 / last as f32).powf(1.25);
            let tall = tall_of(i as f32);
            let step = Rect::from_min_max(pos2((rect.left() + wide * i as f32).round(), rect.bottom() - tall), pos2((rect.left() + wide * (i + 1) as f32).round(), rect.bottom() + 1.0));
            p.rect_filled(step, 0.0, shade_of(k));
            crate::press::label_at(p, pos2(step.center().x, step.top() + 12.0), egui::Align2::CENTER_TOP, fmt_time(Some(*v)), (wide * 0.24).clamp(13.0, 20.0), 600, on_shade(k));
            crate::press::label_at(p, pos2(step.center().x, step.top() + 36.0), egui::Align2::CENTER_TOP, month, 13.0, 500, fade(on_shade(k), 0.75));
        }
        // Whose record is told: a ball on its step.
        let x = kit::glide(ui.ctx(), id.with("x"), at as f32, Some(at as f32), |v| Spring::with(v, 300.0, 0.7));
        let y = rect.bottom() - tall_of(x);
        let hop = (std::f32::consts::PI * (x - x.floor())).sin() * 12.0;
        p.circle_filled(pos2(rect.left() + wide * (x + 0.5), y - 15.0 - hop), 9.0, ink());
        if r.clicked() && let Some(q) = r.interact_pointer_pos() { ui.data_mut(|d| { d.insert_temp(id, (((q.x - rect.left()) / wide) as usize).min(last)); }) }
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

    /// A guest's way in: Google or the WCA through the browser, a bare username on a test server.
    fn poll(&self, ctx: &Ctx, code: String) -> Task<Msg> {
        let api = ctx.api();
        Task::perform(spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(2));
            account::app_finish(&api, &code)
        }), Msg::WebPolled)
    }

    fn sign_in(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        ui.spacing_mut().item_spacing.y = 10.0;
        kit::body(ui, t("Qbix works offline and without an account. An account only syncs your data between devices."));
        // What the server offers, then what the browser is asked, come in under one another, and take along what follows.
        fold(ui, "sign-in-ways", self.config.is_some(), |ui| {
            let Some(c) = &self.config else { return drop(kit::small(ui, tf("Connecting to {0}…", &[&ctx.store.settings.server]))) };
            if c.google.is_some() && kit::button(Look::Primary, None, t("Continue with Google"), false).width(W::Fill).enabled(!self.busy).show(ui).clicked() { out.push(Msg::Web("google")) }
            if c.wca && kit::button(if c.google.is_some() { Look::Soft } else { Look::Primary }, None, t("Continue with WCA"), false).width(W::Fill).enabled(!self.busy).show(ui).clicked() { out.push(Msg::Web("wca")) }
        });
        fold(ui, "sign-in-web", (self.web.is_some(), self.unopened), |ui| if self.web.is_some() {
            kit::small(ui, if self.unopened { t("No browser could be opened. Copy the link, open it in your browser, then come back here.") } else { t("Finish signing in in your browser, then come back here.") });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if kit::button(Look::Soft, None, t("Copy the link"), !ctx.phone).show(ui).clicked() { out.push(Msg::WebCopy) }
                if kit::button(Look::Ghost, None, t("Cancel"), !ctx.phone).show(ui).clicked() { out.push(Msg::WebCancel) }
            });
        });
        let dev = self.config.as_ref().is_some_and(|c| c.dev);
        fold(ui, "sign-in-name", dev, |ui| if dev {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let mut name = self.name.clone();
                let label = if self.busy { t("Signing in…") } else { t("Test sign-in") };
                // The button as wide whatever it says: the field beside it does not move.
                let wide = [t("Signing in…"), t("Test sign-in")].map(|s| crate::press::galley(ui, s, 14.0, 600, ink(), f32::INFINITY).size().x).into_iter().fold(0.0, f32::max) + 32.0;
                let w = ui.available_width() - wide - 8.0;
                let r = ui.allocate_ui(vec2(w, 40.0), |ui| kit::field(ui, &t("Username"), &mut name)).inner;
                if r.changed() { out.push(Msg::Name(name)) }
                let ready = self.name.len() >= 3 && !self.busy;
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && ready { out.push(Msg::SignIn) }
                if kit::button(Look::Soft, None, label, false).width(wide).enabled(ready).show(ui).clicked() { out.push(Msg::SignIn) }
            });
        });
        fold(ui, "sign-in-error", &self.error, |ui| if let Some(e) = &self.error { tx(ui, e.clone(), 13.0, 500, bad()); });
        kit::small(ui, t("Everything you do as a guest is kept and attached to your account when you sign in."));
    }

    fn overview(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let summary = self.summary.as_ref();
        let xp = summary.map_or(0, |s| s.xp);
        let (lvl, into, span) = achievements::level(xp);
        let name = ctx.username();
        let wca = ctx.store.user.as_ref().and_then(|u| u.wca_id.clone()).map_or_else(|| t("WCA ID not linked"), |id| format!("WCA {id}"));
        let c = ctx.store.settings.context.clone();
        let activity = self.activity.get(ctx, (c.clone(), date::today()), || {
            let mut days: HashMap<i64, usize> = HashMap::new();
            for s in &ctx.store.solves {
                *days.entry(date::day(s.at())).or_default() += 1;
            }
            (days, achievements::streak(&ctx.store), bests(ctx, &c))
        });
        let (days, streak_days, bests) = &*activity;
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
        let climb = self.climb.get(ctx, c.clone(), || Self::climb(ctx, &c));
        let year = self.year.get(ctx, date::today(), || Self::year(ctx));
        let [_, ao5, ao12] = *bests;
        let signed_in = ctx.store.signed_in();
        kit::wide_scroll(ui, "overview", |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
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
                ui.add_space(32.0);
                fold(ui, "account", signed_in, |ui| if !signed_in {
                    // A desktop's buttons stay the size of what they say, not the window's. In a block of its own: the section's is already as
                    // wide as its line, and egui never makes one narrower than what it holds.
                    kit::sec(ui, t("Account"), None, |ui| ui.vertical(|ui| {
                        if !ctx.phone { ui.set_max_width(480.0) }
                        self.sign_in(ui, ctx, out)
                    }));
                    ui.add_space(30.0);
                    ui.allocate_space(vec2(1.0, 0.0));
                });
            });
            Self::record_steps(ui, ctx, &c, &climb);
            // The last step goes on into what else is one's own: the averages, the days in a row.
            kit::band(ui, 0, 18.0, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let averages = |ui: &mut Ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (label, v) in [("Ao5", ao5), ("Ao12", ao12)] {
                        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), if ctx.phone { 58.0 } else { 92.0 }), egui::Sense::hover());
                        crate::press::label_at(ui.painter(), rect.left_center(), egui::Align2::LEFT_CENTER, label, if ctx.phone { 17.0 } else { 20.0 }, 500, ink3());
                        crate::press::label_at(ui.painter(), rect.right_center(), egui::Align2::RIGHT_CENTER, fmt_time(v), if ctx.phone { 36.0 } else { 56.0 }, 600, ink());
                        ui.painter().hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, line2()));
                    }
                };
                let days = |ui: &mut Ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    streak(ui, ctx, *streak_days);
                    ui.add_space(16.0);
                    routine(ui, ctx);
                };
                if ctx.phone {
                    averages(ui);
                    ui.add_space(24.0);
                    days(ui);
                } else {
                    halves(ui, averages, |ui| { ui.add_space(14.0); days(ui) });
                }
            });
            ui.add_space(34.0);
            kit::inset(ui, |ui| Self::months(ui, ctx, &year));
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

    /// Awards as cards, as many a row as fit: each its medal once won, what it asks, how far it is.
    fn award_cards(&self, ui: &mut Ui, list: &[&Award], out: &mut Vec<Msg>) {
        kit::grid(ui, list.len(), 220.0, 10.0, |i, ui| {
            let a = list[i];
            let pressed = kit::card_button(ui, ("award", &a.id), self.open && self.award.as_ref() == Some(&a.id), |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    kit::medal(ui, a.unlocked.then_some("gold"));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add(egui::Label::new(kit::rich(a.title.clone(), 15.0, 600, ink())).truncate().selectable(false));
                        ui.add(egui::Label::new(kit::rich(a.detail.clone(), 13.0, 400, ink3())).truncate().selectable(false));
                    });
                });
                if a.unlocked { tx1(ui, format!("{} XP", a.xp), 13.0, 600, ok()); } else { kit::bar(ui, a.ratio as f32, acc(), 4.0); }
            });
            if pressed { out.push(Msg::Award(a.id.clone())) }
        });
    }

    fn statistics(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let c = Self::context(ctx);
        let figures = self.figures.get(ctx, c.clone(), || Figures::of(&ctx.store, &c));
        let none = figures.values.is_empty();
        swap(ui, "statistics", none, None, |ui| if none {
            kit::middle(ui, "no-stats", |ui| kit::empty(ui, t("No times yet"), tf("Your {0} solves will be counted here.", &[&c.label()])));
        } else {
            self.figures_of(ui, ctx, &c, &figures, out)
        });
    }

    /// The statistics of an event that has solves. Another one chosen, the charts go from the first's to the second's and
    /// the words change places.
    fn figures_of(&self, ui: &mut Ui, ctx: &Ctx, c: &Context, figures: &Figures, out: &mut Vec<Msg>) {
        let Figures { at, values, measures, sorted, mean: average, sessions, ao5, ao12, window, averages, trend } = figures;
        // ponytail: the first 300 of the order are listed, a row a solve; a list drawing only what shows if more are wanted.
        const SHOWN: usize = 300;
        let sort = ctx.store.settings.pref("profile.sort").unwrap_or("new");
        let order = self.order.get(ctx, (c.clone(), sort.to_string()), || figures.order(sort, SHOWN));
        let solve = |i: usize| &ctx.store.solves[at[i]];
        let n = values.len();
        let (record, slowest) = (sorted.first().copied(), sorted.last().copied());
        let wide = !ctx.phone;
        let portions: &[f32] = if wide { &[3.0, 2.0, 2.0, 2.0] } else { &[3.0, 2.0, 2.0] };
        // The times of a column end at the same place, as wide as the longest: their figures lie under one another.
        let widest = |ui: &Ui, size: f32| crate::press::galley(ui, fmt_time(slowest), size, 600, ink(), f32::INFINITY).size().x.max(size * 2.6);
        let heads = |ui: &mut Ui, out: &mut Vec<Msg>| {
            let ends = 8.0 + widest(ui, 15.0);
            egui::Frame::new().inner_margin(Margin::symmetric(8, 0)).show(ui, |ui| kit::cells(ui, if wide { 34.0 } else { 40.0 }, portions, |i, ui| {
                let head = |ui: &mut Ui, label: String, first: &'static str, second: &'static str, out: &mut Vec<Msg>| {
                    let on = sort == first || sort == second;
                    let glyph = if sort == second { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN };
                    if press(Look::Ghost, vec![Bit::Text(label, 12.0, 600, if on { ink() } else { ink3() }), Bit::Icon(glyph, 12.0, if on { ink() } else { Color::TRANSPARENT })]).height(if wide { 30.0 } else { 40.0 }).padding(8.0, 0.0).radius(8.0).spacing(4.0).show(ui).clicked() { out.push(Msg::Sort(if sort == first { second } else { first })) }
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
        };
        // A row a solve, across the card: the pointer over it tints it and shows what is done to a solve at once.
        let lines = |ui: &mut Ui, out: &mut Vec<Msg>| {
            let ends = 8.0 + widest(ui, 15.0);
            let closing = Closing::of(ui, ctx.store.revision, (c, sort), order.iter().map(|&i| solve(i).id));
            for (row, &i) in order.iter().enumerate() {
                let s = solve(i);
                let on = self.open && self.solve == Some(s.id);
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), egui::Sense::click());
                if row == closing.at { closing.gone(ui, rect) }
                // A row scrolled out of sight takes its room and nothing more.
                if !ui.is_rect_visible(rect) {
                    kit::rule(ui);
                    continue;
                }
                let begins = Closing::begins(ui);
                let over = ui.rect_contains_pointer(rect) && !crate::ctx::android();
                let (h, p) = crate::press::springs(ui, response.id, over, response.is_pointer_button_down_on());
                let rect = rect.translate(vec2(0.0, closing.shift(row)));
                let seen = closing.seen(row);
                let fill = if on { raised() } else { fade(mix(track(), line2(), p), h.max(p) * 0.7) };
                ui.painter().rect_filled(rect, 0.0, fill);
                let inner = rect.shrink2(vec2(8.0, 0.0));
                let total: f32 = portions.iter().sum();
                let mut x = inner.left();
                for (k, part) in portions.iter().enumerate() {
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
                            crate::press::label_at(p, pos2(x + 8.0, y), egui::Align2::LEFT_CENTER, format!("{}", i + 1), 13.0, 400, fade(ink3(), seen));
                            crate::press::label_at(p, pos2(x + 52.0, y), egui::Align2::LEFT_CENTER, if wide { date::with_time(s.at()) } else { date::short(s.at()) }, 14.0, 400, fade(ink2(), seen));
                        }
                        1 => number(x, qbix_core::time::fmt_solve(s.time_ms, s.penalty), 15.0, 600, if values[i].is_some() && values[i] == record { ok() } else { ink() }),
                        2 => number(x, fmt_time(ao5[i]), 14.0, 400, ink3()),
                        _ => number(x, fmt_time(ao12[i]), 14.0, 400, fade(ink3(), if inner.right() - 184.0 < x + ends { 1.0 - h } else { 1.0 })),
                    }
                    x += w;
                }
                // Its quick actions, at its end.
                let mut acted = false;
                if wide && h > 0.02 {
                    let actions = Rect::from_min_max(pos2(inner.right() - 180.0, rect.top() + 6.0), pos2(inner.right() - 4.0, rect.bottom() - 6.0));
                    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(actions).layout(egui::Layout::right_to_left(Align::Center)));
                    row.multiply_opacity(h);
                    row.spacing_mut().item_spacing.x = 4.0;
                    if press(Look::Ghost, vec![Bit::Icon(icon::TRASH, 15.0, bad())]).width(W::Fixed(28.0)).height(28.0).radius(8.0).padding(0.0, 0.0).id(("delete", s.id)).show(&mut row).clicked() {
                        closing.doom(s.id);
                        out.push(Msg::Delete(s.id));
                        acted = true;
                    }
                    for (label, pen) in [("DNF", qbix_core::time::Penalty::Dnf), ("+2", qbix_core::time::Penalty::Plus2)] {
                        let set = s.penalty == pen;
                        if press(if set { Look::Tonal } else { Look::Soft }, vec![Bit::Text(label.into(), 12.0, 600, if set { acc_ink() } else { ink2() })]).height(28.0).radius(8.0).padding(10.0, 0.0).id((label, s.id)).show(&mut row).clicked() {
                            out.push(Msg::Penalty(s.id, pen));
                            acted = true;
                        }
                    }
                }
                if closing.doomed(s.id) || self.solve == Some(s.id) { closing.keep(ui, s.id, begins, rect) }
                if response.clicked() && !acted { out.push(Msg::Solve(s.id)) }
                kit::rule(ui);
            }
        };
        let count = if n > SHOWN { tf("{0} of {1}", &[&SHOWN, &n]) } else { n.to_string() };
        // The solves' table: a card of its own, its rows reaching its edges.
        let table = |ui: &mut Ui, out: &mut Vec<Msg>, scroll: bool| {
            egui::Frame::new().fill(sunken().into()).corner_radius(16).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::Frame::new().inner_margin(Margin { left: 16, right: 16, top: 14, bottom: 4 }).show(ui, |ui| {
                    egui::Sides::new().show(ui, |ui| tx1(ui, t("Solves"), 13.0, 600, ink3()), |ui| swap(ui, "solves-count", c, None, |ui| tx1(ui, count.clone(), 13.0, 500, ink3())));
                });
                heads(ui, out);
                kit::rule(ui);
                if scroll { swap(ui, "solves-list", (c, sort), None, |ui| kit::scroll(ui, "all-statistics", |ui| lines(ui, out))) } else { lines(ui, out) }
            });
        };
        let history = |ui: &mut Ui| {
            let mut aside = |ui: &mut Ui| swap(ui, "history-range", c, None, |ui| kit::aside(ui, format!("{} – {}", fmt_time(record), fmt_time(slowest))));
            kit::sec(ui, t("History"), Some(&mut aside), |ui| crate::charts::line_of(ui, trend, true, if ctx.phone { 150.0 } else { 170.0 }, |i| {
                let ao = averages[i].filter(|_| *window >= 12).map_or_else(String::new, |a| format!(" · Ao{window} {}", fmt_time(Some(a))));
                format!("{}{ao} · {}", qbix_core::time::fmt_solve(solve(i).time_ms, solve(i).penalty), date::short(solve(i).at()))
            }));
        };
        let distribution = |ui: &mut Ui| {
            let mut aside = |ui: &mut Ui| swap(ui, "distribution-means", c, None, |ui| kit::aside(ui, format!("{} {} · {} {}", t("mean"), fmt_time(*average), t("median"), fmt_time(sorted.get(sorted.len() / 2).copied()))));
            kit::sec(ui, t("Distribution"), Some(&mut aside), |ui| crate::charts::spread(ui, sorted, average.unwrap_or(0.0), if ctx.phone { 110.0 } else { 170.0 }));
        };
        let narrow = ctx.width < 1140.0;
        let numbers = |ui: &mut Ui| swap(ui, "bests", c, None, |ui| {
            kit::sec(ui, format!("{} · {}", t("Bests and current"), c.label()), None, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                // Three columns, the two of times ending under their names.
                let line = |ui: &mut Ui, h: f32, cells: [(String, f32, u16, Color); 3]| {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
                    for (i, (s, size, weight, colour)) in cells.into_iter().enumerate() {
                        let x = [0.0, 0.62, 1.0][i];
                        crate::press::label_at(ui.painter(), pos2(rect.left() + rect.width() * x, rect.center().y), if i == 0 { egui::Align2::LEFT_CENTER } else { egui::Align2::RIGHT_CENTER }, s, size, weight, colour);
                    }
                    kit::rule(ui);
                };
                kit::rule(ui);
                line(ui, 34.0, [(String::new(), 12.0, 500, ink3()), (t("Best"), 12.0, 500, ink3()), (t("Current"), 12.0, 500, ink3())]);
                for (label, b, now) in measures { line(ui, 46.0, [(label.clone(), 16.0, 500, ink2()), (fmt_time(*b), 21.0, 600, ink()), (fmt_time(*now), 17.0, 500, ink3())]) }
            });
        });
        let volume = |ui: &mut Ui| kit::sec(ui, t("Volume"), None, |ui| kit::stats(ui, vec![(t("Solves"), n.to_string()), (t("Mean"), fmt_time(*average)), ("DNF".into(), format!("{:.1}%", (n - sorted.len()) as f64 * 100.0 / n as f64))]));
        let sessions = |ui: &mut Ui| {
            let mut aside = |ui: &mut Ui| kit::aside(ui, format!("{} · {}", t("best"), t("mean")));
            kit::sec(ui, t("Sessions"), Some(&mut aside), |ui| kit::rows(ui, |ui| {
                for &(id, first, count, b, m) in sessions {
                    kit::line(crate::timer::session_title(&ctx.store, Some(id))).sub(format!("{} · {}", date::short(solve(first).at()), qbix_core::i18n::plural(count, "{0} solve", "{0} solves"))).value(format!("{} · {}", fmt_time(b), fmt_time(m))).show(ui);
                }
            }));
        };
        // One column on a phone, and where the window is too narrow for two.
        if narrow {
            kit::wide_scroll(ui, "statistics", |ui| {
                ui.spacing_mut().item_spacing.y = 30.0;
                kit::band(ui, 0, 20.0, numbers);
                kit::inset(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 32.0;
                    if ctx.phone {
                        history(ui);
                        distribution(ui);
                    } else {
                        halves(ui, history, distribution);
                    }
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

    fn training(&self, ui: &mut Ui, ctx: &Ctx) {
        let puzzle = ctx.store.settings.pref("algs.puzzle").unwrap_or("333").to_string();
        let figures = self.trained.get(ctx, (puzzle.clone(), date::today()), || {
            let stats = qbix_core::training::stats(&ctx.store);
            let mut sets: Vec<(String, String, String, f32, bool)> = vec![];
            for s in catalog().sets_of(&puzzle) {
                let ids: Vec<&str> = catalog().cases_of_set(&s.id).map(|c| c.id.as_str()).collect();
                let learned = ids.iter().filter(|i| ctx.store.is_learned(i)).count();
                let trained: Vec<&qbix_core::training::CaseStats> = ids.iter().filter_map(|i| stats.get(*i)).collect();
                let attempts: usize = trained.iter().map(|x| x.count).sum();
                if learned == 0 && attempts == 0 && sets.len() >= 8 { continue }
                let means: Vec<Option<f64>> = trained.iter().map(|x| x.mean).collect();
                let tried = if attempts > 0 { tf("{0} attempts · mean {1}", &[&attempts, &fmt_time(mean(&means))]) } else { t("Not trained yet") };
                sets.push((t(&s.label), tf("{0} of {1} learned", &[&learned, &ids.len()]), tried, learned as f32 / ids.len().max(1) as f32, learned == ids.len()));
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
                ui.painter().rect_filled(bar, 0.0, shade_of(k));
                let name = crate::press::galley1(ui, c.title().to_string(), 16.0, 600, on_shade(k), bar.width() - 24.0);
                ui.painter().galley(pos2(bar.left() + 14.0, bar.center().y - name.size().y / 2.0), name, egui::Color32::WHITE);
                crate::press::label_at(ui.painter(), pos2(bar.right() + 10.0, bar.center().y), egui::Align2::LEFT_CENTER, fmt_time(Some(m)), 16.0, 600, if i == 0 { acc_ink() } else { ink3() });
            }
        };
        // Across a phone; two side by side on the desktop.
        let set = |ui: &mut Ui, i: usize| {
            let (label, learned, tried, ratio, _) = &sets[i];
            ui.spacing_mut().item_spacing.y = 6.0;
            kit::share(ui, ("set", label), label.clone(), learned.clone(), *ratio, if ctx.phone { kit::margin() } else { 16.0 });
            let said = |ui: &mut Ui| kit::small(ui, tried.clone());
            if ctx.phone { kit::inset(ui, said); } else { said(ui); }
            ui.add_space(8.0);
        };
        let figures = |ui: &mut Ui| kit::stats(ui, vec![(t("Tries"), tries.to_string()), (t("Cases trained"), trained.to_string()), (t("Due"), due.to_string())]);
        if ctx.phone {
            return kit::wide_scroll(ui, "profile-training", |ui| {
                ui.spacing_mut().item_spacing.y = 26.0;
                kit::band(ui, 0, 18.0, |ui| kit::sec(ui, t("Training numbers"), None, figures));
                kit::inset(ui, |ui| kit::sec(ui, t("Slowest cases"), None, slowest));
                ui.vertical(|ui| {
                    kit::inset(ui, |ui| kit::label(ui, t("Cases learned")));
                    for i in 0..sets.len() { set(ui, i) }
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
                // A card a category, its medal by the share of its awards won; the one shown is marked.
                kit::grid(ui, CATEGORIES.len(), 180.0, if phone { 6.0 } else { 10.0 }, |i, ui| {
                    let (id, name) = CATEGORIES[i];
                    let list: Vec<&Award> = summary.awards.iter().filter(|a| a.category == id).collect();
                    let won = list.iter().filter(|a| a.unlocked).count();
                    let share = won as f32 / list.len().max(1) as f32;
                    let tier = if won == 0 { None } else if share >= 1.0 { Some("gold") } else if share >= 0.5 { Some("silver") } else { Some("bronze") };
                    let next = list.iter().filter(|a| !a.unlocked).max_by(|a, b| a.ratio.total_cmp(&b.ratio));
                    let what = next.map_or_else(|| t("All won"), |a| format!("{} {}", t("next:"), a.title));
                    let count = tf("{0} of {1}", &[&won, &list.len()]);
                    let cut = |ui: &mut Ui, s: String| ui.add(egui::Label::new(kit::rich(s, 13.0, 400, ink3())).truncate().selectable(false));
                    let pressed = kit::card_button(ui, ("medal", id), id == self.category, |ui| {
                        ui.spacing_mut().item_spacing.y = 10.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            kit::medal(ui, tier);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                tx1(ui, t(name), 15.0, 600, ink());
                                // A phone's cards are lower: the awards are reached sooner.
                                cut(ui, if phone { format!("{count} · {what}") } else { count.clone() });
                            });
                        });
                        kit::bar(ui, next.map_or(1.0, |a| a.ratio as f32), if next.is_none() { ok() } else { acc() }, 4.0);
                        if !phone { cut(ui, what); }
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
        // The four stages, each with its hue: the same in the bars, the legend and every solve.
        const STAGES: [(&str, usize); 4] = [("Cross", 0), ("F2L", 6), ("OLL", 2), ("PLL", 5)];
        let stages = self.stages.get(ctx, (), || {
            let mut mean = [(0.0, 0.0, 0.0); 4];
            let mut solves = vec![];
            for (i, s) in ctx.store.solves.iter().enumerate().rev().filter(|(_, s)| s.puzzle_id == "333" && s.case_id.is_none()) {
                let Some(steps) = s.solution.as_deref().and_then(qbix_core::analysis::read).zip(s.scramble.as_deref()).and_then(|(turns, scramble)| qbix_core::analysis::cfop(scramble, &turns)) else { continue };
                let mut time = [0.0; 4];
                for st in &steps {
                    let k = STAGES.iter().position(|x| st.name.starts_with(x.0)).unwrap_or(1);
                    time[k] += st.ms.unwrap_or(0) as f64;
                    mean[k].1 += st.turns as f64;
                    mean[k].2 += st.recognition.unwrap_or(0) as f64;
                }
                for (m, t) in mean.iter_mut().zip(time) { m.0 += t }
                solves.push((i, steps.iter().map(|x| x.turns).sum(), time));
                if solves.len() == 50 { break }
            }
            let n = solves.len().max(1) as f64;
            Stages { mean: mean.map(|m| (m.0 / n, m.1 / n, m.2 / n)), solves }
        });
        let Stages { mean: mean_of, solves } = &*stages;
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
                let mut aside = |ui: &mut Ui| kit::aside(ui, qbix_core::i18n::plural(solves.len(), "{0} smart cube solve", "{0} smart cube solves"));
                kit::sec(ui, t("Average per stage"), Some(&mut aside), |ui| {
                    ui.spacing_mut().item_spacing.y = 12.0;
                    stack(ui, mean_of.map(|v| v.0), 8.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // The stage with its hue, then what is counted of it, each column ending under its name.
                    let line = |ui: &mut Ui, h: f32, dot: Option<Color>, cells: [(String, u16, Color); 4]| {
                        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
                        let y = rect.center().y;
                        if let Some(c) = dot { crate::surface::fill(ui.painter(), Rect::from_center_size(pos2(rect.left() + 4.0, y), vec2(8.0, 8.0)), 2.0, c) }
                        for (k, (s, w, c)) in cells.into_iter().enumerate() {
                            let (x, anchor) = if k == 0 { (rect.left() + if dot.is_some() { 18.0 } else { 0.0 }, egui::Align2::LEFT_CENTER) } else { (rect.left() + rect.width() * [0.0, 0.52, 0.74, 1.0][k], egui::Align2::RIGHT_CENTER) };
                            crate::press::label_at(ui.painter(), pos2(x, y), anchor, s, if dot.is_none() { 12.0 } else { 15.0 }, w, c);
                        }
                        kit::rule(ui);
                    };
                    line(ui, 34.0, None, [(t("Stage"), 500, ink3()), (t("Moves"), 500, ink3()), (t("Time"), 500, ink3()), (t("Recognition"), 500, ink3())]);
                    for (i, s) in STAGES.iter().enumerate() {
                        line(ui, 46.0, Some(hue(s.1)), [(t(s.0), 500, ink()), (format!("{:.0}", mean_of[i].1), 500, ink3()), (fmt_time(Some(mean_of[i].0)), 600, ink()), (fmt_time(Some(mean_of[i].2)), 500, ink3())]);
                    }
                });
            },
            |ui, _| {
                kit::sec(ui, t("Solves"), None, |ui| {
                    kit::grid(ui, solves.len(), 300.0, 6.0, |i, ui| {
                        let (at, turns, parts) = solves[i];
                        let s = &ctx.store.solves[at];
                        let tps = turns as f64 / (s.time_ms.max(1) as f64 / 1000.0);
                        kit::line(crate::timer::fmt_solve_of(s)).sub(format!("{} · {}", tf("{0} moves", &[&turns]), tf("{0} TPS", &[&format!("{tps:.1}")]))).right(move |ui| { ui.allocate_ui(vec2(if phone { 90.0 } else { 120.0 }, 8.0), |ui| stack(ui, parts, 8.0)); }).show(ui);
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
fn standard<'a>(ctx: &'a Ctx, c: &Context) -> Vec<&'a Solve> {
    ctx.store.solves.iter().filter(|s| s.puzzle_id == c.puzzle && s.solve_mode == c.solve_mode && s.scramble_type == "normal" && s.case_id.is_none()).collect()
}

/// The records of an event: its best single, Ao5 and Ao12.
pub fn bests(ctx: &Ctx, c: &Context) -> [Option<f64>; 3] {
    let times: Vec<Option<f64>> = standard(ctx, c).into_iter().map(Solve::value).collect();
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

/// The daily training: the days it was done in full in a row, and how far today is.
fn routine(ui: &mut Ui, ctx: &Ctx) {
    use qbix_core::routine::{chosen, done, streak};
    let (current, longest) = streak(&ctx.store);
    let days_of = |n: u32| qbix_core::i18n::plural(n as usize, "{0} day", "{0} days");
    let modules = chosen(&ctx.store);
    kit::sec(ui, t("Daily training"), None, |ui| kit::stats(ui, vec![(t("Current"), days_of(current)), (t("Longest"), days_of(longest)), (t("Today"), format!("{} / {}", modules.iter().filter(|m| done(&ctx.store, m)).count(), modules.len()))]));
}

/// The days practised in a row, now and at best, and every solve counted.
pub fn streak(ui: &mut Ui, ctx: &Ctx, (current, longest): (u32, u32)) {
    let days_of = |n: u32| qbix_core::i18n::plural(n as usize, "{0} day", "{0} days");
    kit::sec(ui, t("Streak"), None, |ui| kit::stats(ui, vec![(t("Current"), days_of(current)), (t("Longest"), days_of(longest)), (t("Solves"), ctx.store.solves.len().to_string())]));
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
