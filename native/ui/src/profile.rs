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
    figures: Memo<(Context, String), Figures>,
    /// The overview's: the solves of each day, the days in a row (now, at best), the timer's event's records.
    activity: Memo<(Context, i64), (HashMap<i64, usize>, (u32, u32), [Option<f64>; 3])>,
    /// The training tab's, for a puzzle: each set's line (name, what is learned and trained, the share learned, all
    /// of it), the tries, the cases trained, those due, the slowest cases with their means.
    trained: Memo<(String, i64), TrainedFigures>,
}

type TrainedFigures = (Vec<(String, String, String, f32, bool)>, usize, usize, usize, Vec<(&'static qbix_core::catalog::Case, f64)>);

/// The statistics of an event, worked out once per change: every solve's time and its Ao5 and Ao12, the bests and
/// current averages, the median, the sessions (the 30 newest: their first solve, their count, best and mean), the
/// order the list is sorted in, and the line of the history.
struct Figures {
    values: Vec<Option<f64>>,
    measures: [(String, Option<f64>, Option<f64>); 5],
    kept: Vec<f64>,
    median: Option<f64>,
    sessions: Vec<(i64, usize, usize, Option<f64>, Option<f64>)>,
    order: Vec<usize>,
    ao5: Vec<Option<f64>>,
    ao12: Vec<Option<f64>>,
    averages: Vec<Option<f64>>,
}

impl Figures {
    fn of(solves: &[&Solve], sort: &str) -> Self {
        let values: Vec<Option<f64>> = solves.iter().map(|s| s.value()).collect();
        let (ao5, ao12) = (rolling(&values, 5), rolling(&values, 12));
        let best_of = |n: usize| rolling(&values, n).into_iter().flatten().reduce(f64::min);
        let last = values.last().copied().flatten();
        let measures = [(t("Single"), best(&values), last), ("Ao5".to_string(), ao5.iter().flatten().copied().reduce(f64::min), last_average(&values, 5)), ("Ao12".to_string(), ao12.iter().flatten().copied().reduce(f64::min), last_average(&values, 12)), ("Ao50".to_string(), best_of(50), last_average(&values, 50)), ("Ao100".to_string(), best_of(100), last_average(&values, 100))];
        let n = values.len();
        let kept: Vec<f64> = values.iter().flatten().copied().collect();
        let median = {
            let mut s = kept.clone();
            s.sort_by(f64::total_cmp);
            s.get(s.len() / 2).copied()
        };
        // Sessions, newest first.
        let mut groups: Vec<(i64, Vec<usize>)> = vec![];
        let mut at: HashMap<i64, usize> = HashMap::new();
        for (i, s) in solves.iter().enumerate() {
            let key = s.session_id.unwrap_or(0);
            let g = *at.entry(key).or_insert_with(|| {
                groups.push((key, vec![]));
                groups.len() - 1
            });
            groups[g].1.push(i);
        }
        let sessions = groups.iter().rev().take(30).map(|(id, list)| {
            let v: Vec<Option<f64>> = list.iter().map(|&i| values[i]).collect();
            (*id, list[0], list.len(), best(&v), mean(&v))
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
        let averages = rolling(&values, if n > 200 { 50 } else { 12.min(n.max(3)) });
        Self { values, measures, kept, median, sessions, order, ao5, ao12, averages }
    }
}

impl Page {
    pub fn new() -> Self {
        Self { config: None, web: None, with: "google", name: String::new(), busy: false, error: None, menu: Spring::smooth(0.0), menu_open: false, category: "speed", award: None, open: false, summary: None, revision: u64::MAX, solve: None, figures: Default::default(), activity: Default::default(), trained: Default::default() }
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
                        if !crate::ctx::open_url(&account::app_page(&ctx.store.settings.server, &s.code, self.with)) { self.error = Some(t("No browser could be opened.")) }
                        self.web = Some((s.code.clone(), std::time::Instant::now()));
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
            Msg::Category(c) => self.category = c,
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
        if tab == Tab::Statistics {
            let c = Self::context(ctx);
            let (label, open) = (c.label(), self.menu_open);
            view.tools.push(piece(move |ui, out| if picker::button(ui, label, open, 1.0) { out.push(Msg::Menu(!open)) }));
            if self.menu.value > 0.002 {
                let (m, phone) = (self.menu.value, ctx.phone);
                let right = if phone { 20.0 } else { 40.0 + 360.0 * ctx.drawer };
                view.overlay = Some(piece(move |ui, out| {
                    shell::popover(ui, phone, m, Msg::Menu(false), 76.0, right, out, |ui, out| kit::scroll(ui, "profile-pick", |ui| if let Some(next) = picker::menu(ui, &c, if phone { None } else { Some(470.0) }) { out.push(Msg::Pick(next)) }))
                }));
            }
        }
        if let Some(a) = self.award.as_ref().filter(|_| self.solve.is_none()).and_then(|id| self.summary.as_ref()?.awards.iter().find(|a| &a.id == id)) {
            view.drawer = Some(Drawer { wide: false, open: self.open, key: a.id.clone(), title: a.title.clone(), sub: Some(a.group.clone()), back: None, close: Msg::Drawer(false), body: piece(move |ui, _| award_detail(ui, a)) });
        }
        view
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
        match &self.config {
            None => {
                kit::small(ui, tf("Connecting to {0}…", &[&ctx.store.settings.server]));
            }
            Some(c) => {
                if c.google.is_some() && kit::button(Look::Primary, None, t("Continue with Google"), false).width(W::Fill).enabled(!self.busy).show(ui).clicked() { out.push(Msg::Web("google")) }
                if c.wca && kit::button(if c.google.is_some() { Look::Soft } else { Look::Primary }, None, t("Continue with WCA"), false).width(W::Fill).enabled(!self.busy).show(ui).clicked() { out.push(Msg::Web("wca")) }
                if self.web.is_some() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let w = ui.available_width() - 80.0;
                        ui.allocate_ui(vec2(w, 32.0), |ui| kit::small(ui, t("Finish signing in in your browser, then come back here.")));
                        if kit::button(Look::Ghost, None, t("Cancel"), true).show(ui).clicked() { out.push(Msg::WebCancel) }
                    });
                }
                if c.dev {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let mut name = self.name.clone();
                        let w = ui.available_width() - 130.0;
                        let r = ui.allocate_ui(vec2(w, 40.0), |ui| kit::field(ui, &t("Username"), &mut name)).inner;
                        if r.changed() { out.push(Msg::Name(name)) }
                        let ready = self.name.len() >= 3 && !self.busy;
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && ready { out.push(Msg::SignIn) }
                        if kit::button(Look::Soft, None, if self.busy { t("Signing in…") } else { t("Test sign-in") }, false).enabled(ready).show(ui).clicked() { out.push(Msg::SignIn) }
                    });
                }
            }
        }
        if let Some(e) = &self.error { tx(ui, e.clone(), 13.0, 500, bad()); }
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
        kit::cols(
            ui,
            ctx.phone,
            "overview",
            out,
            |ui, _| {
                ui.spacing_mut().item_spacing.y = 32.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    kit::avatar(ui, &name, 64.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        tx(ui, name.clone(), 20.0, 600, ink());
                        kit::small(ui, if ctx.store.signed_in() { wca } else { t("Guest · the data stays on this device") });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            tx1(ui, tf("Level {0}", &[&lvl]), 15.0, 600, ink());
                            kit::short_bar(ui, if ctx.phone { 90.0 } else { 170.0 }, into as f32 / span as f32, acc());
                            kit::small(ui, format!("{into} / {span} XP"));
                        });
                    });
                });
                records(ui, &c, *bests);
                streak(ui, ctx, *streak_days);
                routine(ui, ctx);
            },
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 32.0;
                if !ctx.store.signed_in() { kit::sec(ui, t("Account"), None, |ui| self.sign_in(ui, ctx, out)); }
                let mut aside = |ui: &mut Ui| kit::aside(ui, qbix_core::i18n::plural(active, "{0} day practised", "{0} days practised"));
                kit::sec(ui, t("Activity"), Some(&mut aside), |ui| crate::charts::heat(ui, days, date::today(), 118.0));
                let mut aside = |ui: &mut Ui| kit::aside(ui, tf("{0} of {1}", &[&summary.map_or(0, |s| s.unlocked), &summary.map_or(0, |s| s.awards.len())]));
                kit::sec(ui, t("Badges"), Some(&mut aside), |ui| self.award_cards(ui, &recent, out));
            },
        );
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
        let solves: Vec<&Solve> = ctx.store.solves_in(&c).filter(|s| s.case_id.is_none()).collect();
        if solves.is_empty() {
            kit::middle(ui, "no-stats", |ui| kit::empty(ui, t("No times yet"), tf("Your {0} solves will be counted here.", &[&c.label()])));
            return;
        }
        let sort = ctx.store.settings.pref("profile.sort").unwrap_or("new");
        let figures = self.figures.get(ctx, (c.clone(), sort.to_string()), || Figures::of(&solves, sort));
        let Figures { values, measures, kept, median, sessions, order, ao5, ao12, averages } = &*figures;
        let dnf = values.iter().filter(|v| v.is_none()).count();
        let n = values.len();
        let record = best(&values);
        // ponytail: the first 300 of the order are listed, a row a solve; a list drawing only what shows if more are wanted.
        const SHOWN: usize = 300;
        let wide = !ctx.phone;
        let portions: &[f32] = if wide { &[3.0, 2.0, 2.0, 2.0] } else { &[3.0, 2.0, 2.0] };
        let heads = |ui: &mut Ui, out: &mut Vec<Msg>| {
            egui::Frame::new().inner_margin(Margin::symmetric(8, 0)).show(ui, |ui| kit::cells(ui, 34.0, portions, |i, ui| {
                let head = |ui: &mut Ui, label: String, first: &'static str, second: &'static str, out: &mut Vec<Msg>| {
                    let on = sort == first || sort == second;
                    let glyph = if sort == second { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN };
                    if press(Look::Ghost, vec![Bit::Text(label, 12.0, 600, if on { ink() } else { ink3() }), Bit::Icon(glyph, 12.0, if on { ink() } else { Color::TRANSPARENT })]).height(30.0).padding(8.0, 0.0).radius(8.0).spacing(4.0).show(ui).clicked() { out.push(Msg::Sort(if sort == first { second } else { first })) }
                };
                match i {
                    0 => head(ui, t("Date"), "new", "old", out),
                    1 => head(ui, t("Time"), "fast", "slow", out),
                    2 => { ui.add_space(8.0); tx1(ui, "Ao5", 12.0, 600, ink3()); }
                    _ => { ui.add_space(8.0); tx1(ui, "Ao12", 12.0, 600, ink3()); }
                }
            }));
        };
        // A row a solve, across the card: the pointer over it tints it and shows what is done to a solve at once.
        let lines = |ui: &mut Ui, out: &mut Vec<Msg>| {
            for &i in order.iter().take(SHOWN) {
                let s = solves[i];
                let on = self.open && self.solve == Some(s.id);
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), egui::Sense::click());
                // A row scrolled out of sight takes its room and nothing more.
                if !ui.is_rect_visible(rect) {
                    kit::rule(ui);
                    continue;
                }
                let over = ui.rect_contains_pointer(rect) && !cfg!(target_os = "android");
                let (h, p) = crate::press::springs(ui, response.id, over, response.is_pointer_button_down_on());
                let fill = if on { raised() } else { fade(mix(track(), line2(), p), h.max(p) * 0.7) };
                ui.painter().rect_filled(rect, 0.0, fill);
                let inner = rect.shrink2(vec2(8.0, 0.0));
                let total: f32 = portions.iter().sum();
                let mut x = inner.left();
                for (k, part) in portions.iter().enumerate() {
                    let w = inner.width() * part / total;
                    let y = rect.center().y;
                    let p = ui.painter();
                    match k {
                        0 => {
                            crate::press::label_at(p, pos2(x + 8.0, y), egui::Align2::LEFT_CENTER, format!("{}", i + 1), 13.0, 400, ink3());
                            crate::press::label_at(p, pos2(x + 52.0, y), egui::Align2::LEFT_CENTER, if wide { date::with_time(s.at()) } else { date::short(s.at()) }, 14.0, 400, ink2());
                        }
                        1 => { crate::press::label_at(p, pos2(x + 8.0, y), egui::Align2::LEFT_CENTER, qbix_core::time::fmt_solve(s.time_ms, s.penalty), 15.0, 600, if values[i].is_some() && values[i] == record { ok() } else { ink() }); }
                        2 => { crate::press::label_at(p, pos2(x + 8.0, y), egui::Align2::LEFT_CENTER, fmt_time(ao5[i]), 14.0, 400, ink3()); }
                        _ => if !(wide && over) { crate::press::label_at(p, pos2(x + 8.0, y), egui::Align2::LEFT_CENTER, fmt_time(ao12[i]), 14.0, 400, ink3()); },
                    }
                    x += w;
                }
                // Its quick actions, over the last column.
                let mut acted = false;
                if wide && over {
                    let actions = Rect::from_min_max(pos2(inner.right() - 180.0, rect.top() + 6.0), pos2(inner.right() - 4.0, rect.bottom() - 6.0));
                    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(actions).layout(egui::Layout::right_to_left(Align::Center)));
                    row.spacing_mut().item_spacing.x = 4.0;
                    if press(Look::Ghost, vec![Bit::Icon(icon::TRASH, 15.0, bad())]).width(W::Fixed(28.0)).height(28.0).radius(8.0).padding(0.0, 0.0).id(("delete", s.id)).show(&mut row).clicked() {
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
                if response.clicked() && !acted { out.push(Msg::Solve(s.id)) }
                kit::rule(ui);
            }
        };
        let count = if n > SHOWN { tf("{0} of {1}", &[&SHOWN, &n]) } else { n.to_string() };
        let solves_head = |ui: &mut Ui| {
            egui::Frame::new().inner_margin(Margin { left: 16, right: 16, top: 14, bottom: 4 }).show(ui, |ui| egui::Sides::new().show(ui, |ui| tx1(ui, t("Solves"), 13.0, 600, ink3()), |ui| tx1(ui, count.clone(), 13.0, 500, ink3())));
        };
        // The solves' table: a card of its own, its rows reaching its edges.
        let table = |ui: &mut Ui, out: &mut Vec<Msg>, scroll: bool| {
            egui::Frame::new().fill(sunken().into()).stroke(egui::Stroke::new(1.0, line())).corner_radius(14).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                solves_head(ui);
                heads(ui, out);
                kit::rule(ui);
                if scroll { kit::scroll(ui, "all-statistics", |ui| lines(ui, out)) } else { lines(ui, out) }
            });
        };
        let range = format!("{} – {}", fmt_time(best(&values)), fmt_time(values.iter().flatten().copied().reduce(f64::max)));
        let history = |ui: &mut Ui| {
            let mut aside = |ui: &mut Ui| kit::aside(ui, range.clone());
            kit::sec(ui, t("History"), Some(&mut aside), |ui| crate::charts::trend(ui, &values, &averages, true, if ctx.phone { 150.0 } else { 170.0 }));
        };
        let distribution = |ui: &mut Ui| {
            let mut aside = |ui: &mut Ui| kit::aside(ui, format!("{} {} · {} {}", t("mean"), fmt_time(mean(&values)), t("median"), fmt_time(*median)));
            kit::sec(ui, t("Distribution"), Some(&mut aside), |ui| crate::charts::spread(ui, &kept, if ctx.phone { 110.0 } else { 170.0 }));
        };
        let side = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.y = 32.0;
            kit::sec(ui, format!("{} · {}", t("Bests and current"), c.label()), None, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                kit::rule(ui);
                kit::cells(ui, 34.0, &[1.0, 1.0, 1.0], |i, ui| {
                    tx1(ui, ["", &t("Best"), &t("Current")][i].to_string(), 12.0, 500, ink3());
                });
                kit::rule(ui);
                for (label, b, now) in measures {
                    kit::cells(ui, 42.0, &[1.0, 1.0, 1.0], |i, ui| {
                        match i {
                            0 => tx1(ui, label.clone(), 14.0, 400, ink()),
                            1 => tx1(ui, fmt_time(*b), 14.0, 600, ink()),
                            _ => tx1(ui, fmt_time(*now), 14.0, 400, ink3()),
                        };
                    });
                    kit::rule(ui);
                }
            });
            kit::sec(ui, t("Volume"), None, |ui| kit::stats(ui, vec![(t("Solves"), n.to_string()), (t("Mean"), fmt_time(mean(&values))), ("DNF".into(), format!("{:.1}%", dnf as f64 * 100.0 / n as f64))]));
            let mut aside = |ui: &mut Ui| kit::aside(ui, format!("{} · {}", t("best"), t("mean")));
            kit::sec(ui, t("Sessions"), Some(&mut aside), |ui| {
                kit::rows(ui, |ui| {
                    for &(id, first, count, b, m) in sessions {
                        kit::line(crate::timer::session_title(&ctx.store, Some(id))).sub(format!("{} · {}", date::short(solves[first].at()), qbix_core::i18n::plural(count, "{0} solve", "{0} solves"))).value(format!("{} · {}", fmt_time(b), fmt_time(m))).show(ui);
                    }
                });
            });
        };
        if ctx.phone {
            kit::scroll(ui, "statistics", |ui| {
                egui::Frame::new().inner_margin(Margin { right: 10, bottom: 16, ..Margin::ZERO }).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 32.0;
                    history(ui);
                    side(ui);
                    distribution(ui);
                    table(ui, out, false);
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
        crate::surface::fill(ui.painter(), pane, 20.0, sunken());
        kit::place(ui, pane, Align::Min, |ui| kit::scroll(ui, "statistics-side", |ui| egui::Frame::new().inner_margin(kit::PANE).show(ui, |ui| side(ui))));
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
        let phone = ctx.phone;
        kit::cols(
            ui,
            phone,
            "profile-training",
            &mut (),
            |ui, _| {
                ui.spacing_mut().item_spacing.y = 32.0;
                // A card a set: how much of it is learned, how it was trained.
                kit::sec(ui, t("Cases learned"), None, |ui| {
                    kit::grid(ui, sets.len(), 220.0, 10.0, |i, ui| {
                        let (label, learned, tried, ratio, done) = &sets[i];
                        kit::panel(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 8.0;
                            egui::Sides::new().show(ui, |ui| tx1(ui, label.clone(), 15.0, 600, ink()), |ui| tx1(ui, format!("{}%", (ratio * 100.0).round()), 13.0, 600, if *done { ok() } else { ink3() }));
                            kit::bar(ui, *ratio, if *done { ok() } else { acc() }, 4.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                kit::small(ui, learned.clone());
                                kit::small(ui, tried.clone());
                            });
                        });
                    });
                });
                kit::sec(ui, t("Training numbers"), None, |ui| kit::stats(ui, vec![(t("Tries"), tries.to_string()), (t("Cases trained"), trained.to_string()), (t("Due for review"), due.to_string())]));
            },
            |ui, _| {
                kit::sec(ui, t("Slowest cases"), None, |ui| {
                    if slow.is_empty() {
                        kit::small(ui, t("Each case's figures show here once trained."));
                    } else {
                        kit::rows(ui, |ui| {
                            for &(c, m) in slow.iter().take(6) {
                                kit::line(c.title().to_string()).lead(move |ui| { crate::diagram::case(ui, c, 40.0); }).sub(t(&c.set_label)).value(fmt_time(Some(m))).show(ui);
                            }
                        });
                    }
                });
            },
        );
    }

    /// The level, a medal per category (bronze, silver, gold by the share of its awards won), then the chosen
    /// category's awards.
    fn awards(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(summary) = &self.summary else { return };
        let (lvl, into, span) = achievements::level(summary.xp);
        let cats: [(&'static str, &str); 5] = [("knowledge", "Knowledge"), ("speed", "Speed"), ("average", "Average"), ("volume", "Volume"), ("dedication", "Dedication")];
        let mut groups: Vec<(String, Vec<&Award>)> = vec![];
        for a in summary.awards.iter().filter(|a| a.category == self.category) {
            match groups.iter_mut().find(|g| g.0 == a.group) {
                Some(g) => g.1.push(a),
                None => groups.push((a.group.clone(), vec![a])),
            }
        }
        let phone = ctx.phone;
        kit::cols(
            ui,
            phone,
            "awards",
            out,
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 32.0;
                kit::sec(ui, t("Level"), None, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        tx1(ui, lvl.to_string(), 48.0, 600, ink());
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 8.0;
                            egui::Sides::new().show(ui, |ui| tx1(ui, format!("{} XP", summary.xp), 15.0, 600, ink()), |ui| kit::small(ui, tf("{0} XP to level {1}", &[&(span - into), &(lvl + 1)])));
                            kit::bar(ui, into as f32 / span as f32, acc(), 4.0);
                        });
                    });
                });
                let mut aside = |ui: &mut Ui| kit::aside(ui, t("Bronze · silver · gold"));
                kit::sec(ui, t("Medals"), Some(&mut aside), |ui| {
                    // A card a category, its medal by the share of its awards won; the one shown is marked.
                    kit::grid(ui, cats.len(), 200.0, 10.0, |i, ui| {
                        let (id, name) = cats[i];
                        let list: Vec<&Award> = summary.awards.iter().filter(|a| a.category == id).collect();
                        let won = list.iter().filter(|a| a.unlocked).count();
                        let share = won as f32 / list.len().max(1) as f32;
                        let tier = if won == 0 { None } else if share >= 1.0 { Some("gold") } else if share >= 0.5 { Some("silver") } else { Some("bronze") };
                        let next = list.iter().filter(|a| !a.unlocked).max_by(|a, b| a.ratio.total_cmp(&b.ratio));
                        let pressed = kit::card_button(ui, ("medal", id), id == self.category, |ui| {
                            ui.spacing_mut().item_spacing.y = 10.0;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                kit::medal(ui, tier);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    tx1(ui, t(name), 15.0, 600, ink());
                                    kit::small(ui, tf("{0} of {1}", &[&won, &list.len()]));
                                });
                            });
                            kit::bar(ui, next.map_or(1.0, |a| a.ratio as f32), if next.is_none() { ok() } else { acc() }, 4.0);
                            let what = next.map_or_else(|| t("All won"), |a| format!("{} {}", t("next:"), a.title));
                            ui.add(egui::Label::new(kit::rich(what, 13.0, 400, ink3())).truncate().selectable(false));
                        });
                        if pressed { out.push(Msg::Category(id)) }
                    });
                });
            },
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 32.0;
                for (group, list) in groups {
                    let done = list.iter().filter(|a| a.unlocked).count();
                    let total = list.len();
                    let mut aside = |ui: &mut Ui| kit::aside(ui, format!("{done}/{total}"));
                    kit::sec(ui, format!("{} · {group}", t(cats.iter().find(|c| c.0 == self.category).map_or("", |c| c.1))), Some(&mut aside), |ui| self.award_cards(ui, &list, out));
                }
            },
        );
    }

    /// The solves turned on a smart cube, cut into their CFOP stages: each stage's mean, then each solve.
    fn analysis(&self, ui: &mut Ui, ctx: &Ctx) {
        let solves: Vec<(&Solve, Vec<qbix_core::analysis::Step>)> = ctx.store.solves.iter().rev().filter(|s| s.puzzle_id == "333" && s.case_id.is_none()).filter_map(|s| {
            let turns = qbix_core::analysis::read(s.solution.as_deref()?)?;
            Some((s, qbix_core::analysis::cfop(s.scramble.as_deref()?, &turns)?))
        }).take(50).collect();
        if solves.is_empty() {
            kit::middle(ui, "no-analysis", |ui| kit::empty(ui, t("No smart cube solve yet"), t("Solve on a connected cube from the timer: each solve is cut into its cross, F2L pairs, OLL and PLL.")));
            return;
        }
        // The four stages, each with its hue: the same in the bars, the legend and every solve.
        const STAGES: [(&str, usize); 4] = [("Cross", 0), ("F2L", 6), ("OLL", 2), ("PLL", 5)];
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
        let count = solves.len() as f64;
        let mut mean_of = [(0.0, 0.0, 0.0); 4];
        for (_, steps) in &solves {
            for (i, v) in sums(steps).into_iter().enumerate() {
                mean_of[i].0 += v.0 / count;
                mean_of[i].1 += v.1 / count;
                mean_of[i].2 += v.2 / count;
            }
        }
        let phone = ctx.phone;
        kit::cols(
            ui,
            phone,
            "analysis",
            &mut (),
            |ui, _| {
                let mut aside = |ui: &mut Ui| kit::aside(ui, qbix_core::i18n::plural(solves.len(), "{0} smart cube solve", "{0} smart cube solves"));
                kit::sec(ui, t("Average per stage"), Some(&mut aside), |ui| {
                    ui.spacing_mut().item_spacing.y = 12.0;
                    stack(ui, mean_of.map(|v| v.0), 8.0);
                    kit::cells(ui, 40.0, &[1.0, 1.0, 1.0, 1.0], |i, ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                let (dot, _) = ui.allocate_exact_size(vec2(7.0, 7.0), egui::Sense::hover());
                                crate::surface::fill(ui.painter(), dot, 2.0, hue(STAGES[i].1));
                                tx1(ui, t(STAGES[i].0), 12.0, 400, ink3());
                            });
                            tx1(ui, fmt_time(Some(mean_of[i].0)), 15.0, 600, ink());
                        });
                    });
                    ui.spacing_mut().item_spacing.y = 0.0;
                    kit::rule(ui);
                    let widths = [1.0, 0.0, 0.0, 0.0];
                    let fixed = |ui: &mut Ui, cells: [(String, u16, Color); 4], h: f32| {
                        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
                        let xs = [rect.left(), rect.right() - 204.0, rect.right() - 144.0, rect.right() - 84.0];
                        for (k, (s, w, c)) in cells.into_iter().enumerate() {
                            crate::press::label_at(ui.painter(), pos2(xs[k], rect.center().y), egui::Align2::LEFT_CENTER, s, if h < 40.0 { 12.0 } else { 14.0 }, w, c);
                        }
                        let _ = widths;
                    };
                    fixed(ui, [(t("Stage"), 500, ink3()), (t("Moves"), 500, ink3()), (t("Time"), 500, ink3()), (t("Recognition"), 500, ink3())], 34.0);
                    kit::rule(ui);
                    for (i, s) in STAGES.iter().enumerate() {
                        fixed(ui, [(t(s.0), 400, ink()), (format!("{:.0}", mean_of[i].1), 600, ink()), (fmt_time(Some(mean_of[i].0)), 400, ink3()), (fmt_time(Some(mean_of[i].2)), 400, ink3())], 42.0);
                        kit::rule(ui);
                    }
                });
            },
            |ui, _| {
                kit::sec(ui, t("Solves"), None, |ui| {
                    kit::rows(ui, |ui| {
                        for (s, steps) in solves.iter().take(30) {
                            let turns: usize = steps.iter().map(|x| x.turns).sum();
                            let tps = turns as f64 / (s.time_ms.max(1) as f64 / 1000.0);
                            let parts = sums(steps).map(|v| v.0);
                            kit::line(crate::timer::fmt_solve_of(s)).sub(format!("{} · {}", tf("{0} moves", &[&turns]), tf("{0} TPS", &[&format!("{tps:.1}")]))).right(move |ui| { ui.allocate_ui(vec2(if phone { 90.0 } else { 120.0 }, 8.0), |ui| stack(ui, parts, 8.0)); }).show(ui);
                        }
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
            egui::Frame::new().inner_margin(Margin { top: 8, right: 12, bottom: 24, left: 0 }).show(ui, |ui| {
                ui.set_max_width(820.0);
                ui.spacing_mut().item_spacing.y = 32.0;
                kit::stats(ui, vec![(t("Duels won"), w.to_string()), (t("Duels lost"), l.to_string()), (t("Duels"), total.to_string())]);
                kit::sec(ui, t("History"), None, |ui| {
                    kit::rows(ui, |ui| {
                        for r in list {
                            let (word, colour) = match r.result.as_str() {
                                "win" => (t("Won"), ok()),
                                "loss" => (t("Lost"), bad()),
                                _ => (t("Draw"), ink3()),
                            };
                            let who = r.opponent.clone();
                            kit::line(r.opponent.clone()).lead(move |ui| { kit::avatar(ui, &who, 36.0); }).sub(format!("{} · {} vs {} · {}", crate::challenges::label_of(&r.event), fmt_time(qbix_core::time::average_of(&r.mine)), fmt_time(qbix_core::time::average_of(&r.theirs)), date::short(r.at))).right(move |ui| { tx1(ui, word, 14.0, 700, colour); }).show(ui);
                        }
                    });
                });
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

/// The last solves of an event, the newest first, taking the height left: what fills a phone's page above its actions.
pub fn last_solves(ui: &mut Ui, ctx: &Ctx, c: &Context) {
    let solves = standard(ctx, c);
    let count = solves.len();
    let mut aside = |ui: &mut Ui| kit::aside(ui, count.to_string());
    kit::sec(ui, t("Last solves"), Some(&mut aside), |ui| {
        if solves.is_empty() {
            kit::small(ui, t("No solve yet"));
            return;
        }
        kit::scroll(ui, "last-solves", |ui| {
            egui::Frame::new().inner_margin(Margin { right: 8, ..Margin::ZERO }).show(ui, |ui| kit::rows(ui, |ui| for s in solves.into_iter().rev().take(30) { kit::line(fmt_time(s.value())).value(date::ago(s.at())).show(ui); }));
        });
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
