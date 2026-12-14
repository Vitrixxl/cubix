//! The profile: who you are, your records, your activity and your awards (Overview); every event's figures and history
//! (Statistics); what you learned and trained (Training); every award (Awards); your races (Battles). A guest is asked
//! to sign in here, the device keeping its solves until then.
use crate::charts::{Heat, Trend};
use crate::ctx::{Ctx, spawn};
use crate::icon::{self, icon};
use crate::page::{Drawer, View};
use crate::picker;
use crate::press::{Look, press};
use crate::shell;
use crate::spring::Spring;
use crate::theme::*;
use crate::ui::{self, tx};
use iced::widget::{Space, canvas, column, container, row};
use iced::{Alignment, Element, Length, Padding, Task};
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
    /// A daily goal's target, moved by so many steps.
    Goal(&'static str, i32),
    Drawer(bool),
    /// The order of the statistics' solves: `new`, `old`, `fast` or `slow`.
    Sort(&'static str),
    /// A solve of the statistics, opened.
    Solve(i64),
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
    history: canvas::Cache,
    heat: canvas::Cache,
    spread: canvas::Cache,
    /// The solve the statistics show in the drawer.
    pub solve: Option<i64>,
}

impl Page {
    /// Draws its charts again, in the theme's new colours.
    pub fn restyle(&mut self) { self.history.clear(); self.heat.clear(); self.spread.clear(); }

    pub fn new() -> Self {
        Self { config: None, web: None, with: "google", name: String::new(), busy: false, error: None, menu: Spring::smooth(0.0), menu_open: false, category: "speed", award: None, open: false, summary: None, revision: u64::MAX, history: canvas::Cache::new(), heat: canvas::Cache::new(), spread: canvas::Cache::new(), solve: None }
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
            self.history.clear();
            self.heat.clear();
            self.spread.clear();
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
                self.history.clear();
                self.spread.clear();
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
            Msg::Goal(key, steps) => {
                qbix_core::goals::step(&mut ctx.store, key, steps);
                ctx.changed();
            }
            Msg::Drawer(open) => self.open = open,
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
        let body: Element<'a, Msg> = match tab {
            Tab::Overview => self.overview(ctx),
            Tab::Statistics => self.statistics(ctx),
            Tab::Training => self.training(ctx),
            Tab::Awards => self.awards(ctx),
            Tab::Battles => self.battles(ctx),
            Tab::Analysis => self.analysis(ctx),
        };
        let mut view = View::new(t("Profile"), body);
        view.tabs = [(Tab::Overview, "Overview"), (Tab::Statistics, "Statistics"), (Tab::Training, "Training"), (Tab::Awards, "Awards"), (Tab::Battles, "Battles"), (Tab::Analysis, "Analysis")].into_iter().map(|(k, n)| (t(n), Msg::Tab(k), k == tab)).collect();
        if tab == Tab::Statistics {
            let c = Self::context(ctx);
            view.tools.push(picker::button(c.label(), self.menu_open, 1.0, Msg::Menu(!self.menu_open)));
            if self.menu.value > 0.002 {
                let right = if ctx.phone { 20.0 } else { 40.0 + 360.0 * ctx.drawer };
                view.overlay = Some(shell::popover(ctx.phone, ui::scroll(picker::menu(&c, Msg::Pick, if ctx.phone { Length::Fill } else { Length::Fixed(470.0) })).width(if ctx.phone { Length::Fill } else { Length::Fixed(490.0) }).height(Length::Shrink), self.menu.value, Msg::Menu(false), 76.0, right));
            }
        }
        if let Some(a) = self.award.as_ref().filter(|_| self.solve.is_none()).and_then(|id| self.summary.as_ref()?.awards.iter().find(|a| &a.id == id)) {
            view.drawer = Some(Drawer { open: self.open, key: a.id.clone(), title: a.title.clone(), sub: Some(a.group.clone()), back: None, close: Msg::Drawer(false), body: award_detail(a) });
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

    fn sign_in<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let mut col = column![ui::body(t("Qbix works offline and without an account. An account only syncs your data between devices."))].spacing(10);
        match &self.config {
            None => col = col.push(ui::small(tf("Connecting to {0}…", &[&ctx.store.settings.server]))),
            Some(c) => {
                if c.google.is_some() { col = col.push(ui::button(Look::Primary, None, t("Continue with Google"), false).width(Length::Fill).on_press_maybe((!self.busy).then_some(Msg::Web("google")))) }
                if c.wca { col = col.push(ui::button(if c.google.is_some() { Look::Soft } else { Look::Primary }, None, t("Continue with WCA"), false).width(Length::Fill).on_press_maybe((!self.busy).then_some(Msg::Web("wca")))) }
                if self.web.is_some() { col = col.push(row![container(ui::small(t("Finish signing in in your browser, then come back here."))).width(Length::Fill), ui::button(Look::Ghost, None, t("Cancel"), true).on_press(Msg::WebCancel)].spacing(8).align_y(Alignment::Center)) }
                if c.dev { col = col.push(row![ui::field(&t("Username"), &self.name, Msg::Name).on_submit(Msg::SignIn).width(Length::Fill), ui::button(Look::Soft, None, if self.busy { t("Signing in…") } else { t("Test sign-in") }, false).on_press_maybe((self.name.len() >= 3 && !self.busy).then_some(Msg::SignIn))].spacing(8).align_y(Alignment::Center)) }
            }
        }
        if let Some(e) = &self.error { col = col.push(tx(e.clone(), 13.0, 500, bad())) }
        col.push(ui::small(t("Everything you do as a guest is kept and attached to your account when you sign in."))).into()
    }

    fn overview<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let summary = self.summary.as_ref();
        let xp = summary.map_or(0, |s| s.xp);
        let (lvl, into, span) = achievements::level(xp);
        let name = ctx.username();
        let wca = ctx.store.user.as_ref().and_then(|u| u.wca_id.clone()).map_or_else(|| t("WCA ID not linked"), |id| format!("WCA {id}"));
        let who = row![
            ui::avatar(&name, 64.0),
            column![
                tx(name.clone(), 20.0, 600, ink()),
                ui::small(if ctx.store.signed_in() { wca } else { t("Guest · the data stays on this device") }),
                row![tx(tf("Level {0}", &[&lvl]), 15.0, 600, ink()), container(ui::bar(into as f32 / span as f32, acc(), 4.0)).width(if ctx.phone { 90 } else { 170 }), ui::small(format!("{into} / {span} XP"))].spacing(10).align_y(Alignment::Center),
            ]
            .spacing(3),
        ]
        .spacing(16)
        .align_y(Alignment::Center);

        let c = ctx.store.settings.context.clone();
        let main = column![who, goals(ctx), records(ctx, &c), streak(ctx)].spacing(32);

        let mut days: HashMap<i64, usize> = HashMap::new();
        for s in &ctx.store.solves {
            *days.entry(date::day(s.at())).or_default() += 1;
        }
        let active = days.len();
        let heat = canvas(Heat { days, today: date::today(), cache: &self.heat }).width(Length::Fill).height(118);
        let recent: Vec<&Award> = summary.map_or_else(Vec::new, |s| {
            let mut v: Vec<&Award> = s.awards.iter().filter(|a| a.unlocked).collect();
            v.sort_by_key(|a| std::cmp::Reverse(a.unlocked_at.unwrap_or(0)));
            let mut next: Vec<&Award> = s.awards.iter().filter(|a| !a.unlocked && a.ratio > 0.0).collect();
            next.sort_by(|a, b| b.ratio.total_cmp(&a.ratio));
            v.truncate(3);
            v.extend(next.into_iter().take(4 - v.len().min(4)));
            v
        });
        let mut side = column![].spacing(32);
        if !ctx.store.signed_in() { side = side.push(ui::sec(t("Account"), None, self.sign_in(ctx))) }
        side = side.push(ui::sec(t("Activity"), ui::aside(qbix_core::i18n::plural(active, "{0} day practised", "{0} days practised")), heat));
        side = side.push(ui::sec(t("Badges"), ui::aside(tf("{0} of {1}", &[&summary.map_or(0, |s| s.unlocked), &summary.map_or(0, |s| s.awards.len())])), ui::rows(recent.into_iter().map(|a| self.award_row(a)).collect())));
        ui::cols(ctx.phone, main, side)
    }

    /// An award in a list: its medal once won, what it asks, how far it is.
    fn award_row<'a>(&'a self, a: &'a Award) -> Element<'a, Msg> {
        let line = ui::line(a.title.clone()).lead(ui::medal(a.unlocked.then_some("gold"))).sub(a.detail.clone()).on(Some(Msg::Award(a.id.clone())));
        if a.unlocked { line.value(format!("{} XP", a.xp)).into() } else { line.right(container(ui::bar(a.ratio as f32, acc(), 4.0)).width(70)).into() }
    }

    fn statistics<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let c = Self::context(ctx);
        let solves: Vec<&Solve> = ctx.store.solves_in(&c).filter(|s| s.case_id.is_none()).collect();
        if solves.is_empty() { return container(ui::empty(icon::CHART, t("No times yet"), tf("Your {0} solves will be counted here.", &[&c.label()]))).center(Length::Fill).into() }
        let values: Vec<Option<f64>> = solves.iter().map(|s| s.value()).collect();
        let best_of = |n: usize| rolling(&values, n).into_iter().flatten().reduce(f64::min);
        // Bests and current, a line per measure.
        let cell = |v: String, strong: bool| tx(v, 14.0, if strong { 600 } else { 400 }, if strong { ink() } else { ink3() }).width(Length::Fill);
        let mut table = column![ui::rule(), container(row![tx("", 12.0, 500, ink3()).width(Length::Fill), tx(t("Best"), 12.0, 500, ink3()).width(Length::Fill), tx(t("Current"), 12.0, 500, ink3()).width(Length::Fill)]).padding([8, 0]), ui::rule()];
        let last = values.last().copied().flatten();
        for (label, b, now) in [(t("Single"), best(&values), last), ("Ao5".to_string(), best_of(5), last_average(&values, 5)), ("Ao12".to_string(), best_of(12), last_average(&values, 12)), ("Ao50".to_string(), best_of(50), last_average(&values, 50)), ("Ao100".to_string(), best_of(100), last_average(&values, 100))] {
            table = table.push(container(row![tx(label, 14.0, 400, ink()).width(Length::Fill), cell(fmt_time(b), true), cell(fmt_time(now), false)]).padding([11, 0])).push(ui::rule());
        }
        let dnf = values.iter().filter(|v| v.is_none()).count();
        let n = values.len();
        let kept: Vec<f64> = values.iter().flatten().copied().collect();
        let chart = canvas(OwnedTrend { times: values.clone(), averages: rolling(&values, if n > 200 { 50 } else { 12.min(n.max(3)) }), cache: &self.history }).width(Length::Fill).height(if ctx.phone { 150 } else { 170 });
        let median = { let mut s = kept.clone(); s.sort_by(f64::total_cmp); s.get(s.len() / 2).copied() };
        let spread = canvas(crate::charts::Spread { times: kept, cache: &self.spread }).width(Length::Fill).height(if ctx.phone { 110 } else { 170 });
        // Sessions, newest first.
        let mut sessions: Vec<(i64, Vec<&Solve>)> = vec![];
        for s in &solves {
            let key = s.session_id.unwrap_or(0);
            match sessions.iter_mut().find(|x| x.0 == key) {
                Some(x) => x.1.push(s),
                None => sessions.push((key, vec![s])),
            }
        }
        sessions.reverse();
        let list = ui::rows(sessions.into_iter().take(30).map(|(id, list)| {
            let v: Vec<Option<f64>> = list.iter().map(|s| s.value()).collect();
            ui::line(crate::timer::session_title(&ctx.store, Some(id))).sub(format!("{} · {}", date::short(list[0].at()), qbix_core::i18n::plural(list.len(), "{0} solve", "{0} solves"))).value(format!("{} · {}", fmt_time(best(&v)), fmt_time(mean(&v)))).into()
        }).collect());

        // Every solve, in the order its headers ask for: pressing one sorts by it, pressing it again turns it round.
        let sort = ctx.store.settings.pref("profile.sort").unwrap_or("new");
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
        let (ao5, ao12) = (rolling(&values, 5), rolling(&values, 12));
        let record = best(&values);
        // ponytail: the first 300 of the order are listed, a row a solve; a list drawing only what shows if more are wanted.
        const SHOWN: usize = 300;
        let wide = !ctx.phone;
        let head = |label: String, first: &'static str, second: &'static str| -> Element<'a, Msg> {
            let on = sort == first || sort == second;
            let glyph = if sort == second { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN };
            press(Look::Ghost, row![tx(label, 12.0, 600, if on { ink() } else { ink3() }), icon(glyph, 12.0, if on { ink() } else { iced::Color::TRANSPARENT })].spacing(4).align_y(Alignment::Center)).height(30).padding([0, 8]).radius(8.0).on_press(Msg::Sort(if sort == first { second } else { first })).into()
        };
        let plain = |label: String| tx(label, 12.0, 600, ink3()).width(Length::Fill);
        let mut heads = row![container(head(t("Date"), "new", "old")).width(Length::FillPortion(3)), container(head(t("Time"), "fast", "slow")).width(Length::FillPortion(2)), plain("Ao5".into()).width(Length::FillPortion(2))].align_y(Alignment::Center);
        if wide { heads = heads.push(plain("Ao12".into()).width(Length::FillPortion(2))) }
        let lines: Vec<Element<'a, Msg>> = order.iter().take(SHOWN).map(|&i| {
            let s = solves[i];
            let time = tx(qbix_core::time::fmt_solve(s.time_ms, s.penalty), 15.0, 600, if values[i].is_some() && values[i] == record { ok() } else { ink() });
            let dim = |v: Option<f64>| tx(fmt_time(v), 14.0, 400, ink3()).width(Length::FillPortion(2));
            let when = row![tx(format!("{}", i + 1), 13.0, 400, ink3()).width(44), tx(if wide { date::with_time(s.at()) } else { date::short(s.at()) }, 14.0, 400, ink2())].align_y(Alignment::Center);
            let mut r = row![container(when).width(Length::FillPortion(3)).padding([0, 8]), container(time).width(Length::FillPortion(2)).padding([0, 8]), dim(ao5[i])].align_y(Alignment::Center);
            if wide { r = r.push(dim(ao12[i])) }
            column![press(if self.open && self.solve == Some(s.id) { Look::Tab { on: true } } else { Look::Ghost }, r).width(Length::Fill).height(40).padding(0).radius(8.0).on_press(Msg::Solve(s.id)), ui::rule()].into()
        }).collect();
        let count = if n > SHOWN { tf("{0} of {1}", &[&SHOWN, &n]) } else { n.to_string() };
        let solves_head = row![tx(t("Solves"), 13.0, 600, ink3()), Space::new().width(Length::Fill), tx(count, 13.0, 500, ink3())].align_y(Alignment::Center);
        let range = format!("{} – {}", fmt_time(best(&values)), fmt_time(values.iter().flatten().copied().reduce(f64::max)));
        let history = ui::sec(t("History"), ui::aside(range), chart);
        let distribution = ui::sec(t("Distribution"), ui::aside(format!("{} {} · {} {}", t("mean"), fmt_time(mean(&values)), t("median"), fmt_time(median))), spread);
        let bests = ui::sec(format!("{} · {}", t("Bests and current"), c.label()), None, table);
        let volume = ui::sec(t("Volume"), None, ui::stats(vec![(t("Solves"), n.to_string()), (t("Mean"), fmt_time(mean(&values))), ("DNF".into(), format!("{:.1}%", dnf as f64 * 100.0 / n as f64))]));
        let sessions = ui::sec(t("Sessions"), ui::aside(format!("{} · {}", t("best"), t("mean"))), list);
        if ctx.phone {
            let all = column![solves_head, heads, ui::rule(), column(lines)].spacing(6);
            return ui::scroll(column![history, bests, distribution, volume, all, sessions].spacing(32).padding(Padding { right: 10.0, bottom: 16.0, ..Padding::ZERO })).height(Length::Fill).into();
        }
        // The desktop: the charts over the solves, which take the height left and scroll alone; the figures aside.
        let all = column![solves_head, heads, ui::rule(), ui::scroll(container(column(lines)).padding(Padding { right: 12.0, ..Padding::ZERO })).height(Length::Fill)].spacing(6).height(Length::Fill);
        let main = column![row![container(history).width(Length::FillPortion(3)), container(distribution).width(Length::FillPortion(2))].spacing(32), all].spacing(28).height(Length::Fill);
        let side = column![bests, volume, sessions].spacing(32);
        row![container(main).padding(Padding { top: 10.0, ..Padding::ZERO }).width(Length::Fill).height(Length::Fill), ui::pane(ui::scroll(container(side).padding(ui::PANE)).height(Length::Fill)).width(400)].spacing(32).height(Length::Fill).into()
    }

    fn training<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let stats = qbix_core::training::stats(&ctx.store);
        let puzzle = ctx.store.settings.pref("algs.puzzle").unwrap_or("333").to_string();
        let mut lines: Vec<Element<'a, Msg>> = vec![];
        for s in catalog().sets_of(&puzzle) {
            let ids: Vec<&str> = catalog().cases_of_set(&s.id).map(|c| c.id.as_str()).collect();
            let learned = ids.iter().filter(|i| ctx.store.is_learned(i)).count();
            let trained: Vec<&qbix_core::training::CaseStats> = ids.iter().filter_map(|i| stats.get(*i)).collect();
            let attempts: usize = trained.iter().map(|x| x.count).sum();
            if learned == 0 && attempts == 0 && lines.len() >= 8 { continue }
            let means: Vec<Option<f64>> = trained.iter().map(|x| x.mean).collect();
            let sub = format!("{}{}", tf("{0} of {1} learned", &[&learned, &ids.len()]), if attempts > 0 { format!(" · {}", tf("{0} attempts · mean {1}", &[&attempts, &fmt_time(mean(&means))])) } else { String::new() });
            lines.push(ui::line(t(&s.label)).sub(sub).right(container(ui::bar(learned as f32 / ids.len().max(1) as f32, if learned == ids.len() { ok() } else { acc() }, 4.0)).width(if ctx.phone { 70 } else { 110 })).into());
        }
        let tries: usize = stats.values().map(|s| s.count).sum();
        let due = qbix_core::training::due_cases(&ctx.store, &stats, qbix_core::store::now_ms() as i64).len();
        let mut slow: Vec<(&qbix_core::catalog::Case, f64)> = stats.iter().filter_map(|(id, s)| Some((catalog().case(id)?, s.mean?))).filter(|(c, _)| c.puzzle() == puzzle).collect();
        slow.sort_by(|a, b| b.1.total_cmp(&a.1));
        let slowest: Element<'a, Msg> = if slow.is_empty() { ui::small(t("Each case's figures show here once trained.")).into() } else {
            ui::rows(slow.into_iter().take(6).map(|(c, m)| ui::line(c.title().to_string()).lead(crate::diagram::case(c, 40.0, crate::diagram::cache_of(&format!("small:{}", c.id)))).sub(t(&c.set_label)).value(fmt_time(Some(m))).into()).collect())
        };
        let main = column![ui::sec(t("Cases learned"), None, ui::rows(lines)), ui::sec(t("Training numbers"), None, ui::stats(vec![(t("Tries"), tries.to_string()), (t("Cases trained"), stats.len().to_string()), (t("Due for review"), due.to_string())]))].spacing(32);
        ui::cols(ctx.phone, main, ui::sec(t("Slowest cases"), None, slowest))
    }

    /// The level, a medal per category (bronze, silver, gold by the share of its awards won), then the chosen
    /// category's awards.
    fn awards<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let Some(summary) = &self.summary else { return Space::new().into() };
        let (lvl, into, span) = achievements::level(summary.xp);
        let level = row![tx(lvl.to_string(), 48.0, 600, ink()), column![row![tx(format!("{} XP", summary.xp), 15.0, 600, ink()), Space::new().width(Length::Fill), ui::small(tf("{0} XP to level {1}", &[&(span - into), &(lvl + 1)]))].align_y(Alignment::Center), ui::bar(into as f32 / span as f32, acc(), 4.0)].spacing(8).width(Length::Fill)].spacing(14).align_y(Alignment::Center);
        let cats: [(&'static str, &str); 5] = [("knowledge", "Knowledge"), ("speed", "Speed"), ("average", "Average"), ("volume", "Volume"), ("dedication", "Dedication")];
        let medals = ui::rows(cats.iter().map(|&(id, name)| {
            let list: Vec<&Award> = summary.awards.iter().filter(|a| a.category == id).collect();
            let won = list.iter().filter(|a| a.unlocked).count();
            let share = won as f32 / list.len().max(1) as f32;
            let tier = if won == 0 { None } else if share >= 1.0 { Some("gold") } else if share >= 0.5 { Some("silver") } else { Some("bronze") };
            let next = list.iter().filter(|a| !a.unlocked).max_by(|a, b| a.ratio.total_cmp(&b.ratio));
            let sub = format!("{}{}", tf("{0} of {1}", &[&won, &list.len()]), next.map_or_else(String::new, |a| format!(" · {} {}", t("next:"), a.title)));
            let mut line = ui::line(t(name)).lead(ui::medal(tier)).sub(sub).right(container(ui::bar(next.map_or(1.0, |a| a.ratio as f32), acc(), 4.0)).width(if ctx.phone { 60 } else { 90 }));
            if id != self.category { line = line.on(Some(Msg::Category(id))) }
            line.into()
        }).collect());
        let mut groups: Vec<(String, Vec<&Award>)> = vec![];
        for a in summary.awards.iter().filter(|a| a.category == self.category) {
            match groups.iter_mut().find(|g| g.0 == a.group) {
                Some(g) => g.1.push(a),
                None => groups.push((a.group.clone(), vec![a])),
            }
        }
        let mut side = column![].spacing(32);
        for (group, list) in groups {
            let done = list.iter().filter(|a| a.unlocked).count();
            side = side.push(ui::sec(format!("{} · {group}", t(cats.iter().find(|c| c.0 == self.category).map_or("", |c| c.1))), ui::aside(format!("{done}/{}", list.len())), ui::rows(list.into_iter().map(|a| self.award_row(a)).collect())));
        }
        ui::cols(ctx.phone, column![ui::sec(t("Level"), None, level), ui::sec(t("Medals"), ui::aside(t("Bronze · silver · gold")), medals)].spacing(32), side)
    }

    /// The solves turned on a smart cube, cut into their CFOP stages: each stage's mean, then each solve.
    fn analysis<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let solves: Vec<(&Solve, Vec<qbix_core::analysis::Step>)> = ctx.store.solves.iter().rev().filter(|s| s.puzzle_id == "333" && s.case_id.is_none()).filter_map(|s| {
            let turns = qbix_core::analysis::read(s.solution.as_deref()?)?;
            Some((s, qbix_core::analysis::cfop(s.scramble.as_deref()?, &turns)?))
        }).take(50).collect();
        if solves.is_empty() { return container(ui::empty(icon::ACTIVITY, t("No smart cube solve yet"), t("Solve on a connected cube from the timer: each solve is cut into its cross, F2L pairs, OLL and PLL."))).center(Length::Fill).into() }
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
        let stack = |parts: [f64; 4], height: f32| -> Element<'a, Msg> { row(parts.into_iter().enumerate().map(|(i, v)| container(Space::new()).width(Length::FillPortion((v.max(1.0) / 10.0) as u16 + 1)).height(height).style(move |_| container::Style { background: Some(hue(STAGES[i].1).into()), border: iced::border::rounded(2), ..Default::default() }).into())).spacing(2).into() };
        let count = solves.len() as f64;
        let mut mean_of = [(0.0, 0.0, 0.0); 4];
        for (_, steps) in &solves {
            for (i, v) in sums(steps).into_iter().enumerate() {
                mean_of[i].0 += v.0 / count;
                mean_of[i].1 += v.1 / count;
                mean_of[i].2 += v.2 / count;
            }
        }
        let legend = row(STAGES.iter().enumerate().map(|(i, s)| column![row![container(Space::new()).width(7).height(7).style(move |_| container::Style { background: Some(hue(STAGES[i].1).into()), border: iced::border::rounded(2), ..Default::default() }), tx(t(s.0), 12.0, 400, ink3())].spacing(5).align_y(Alignment::Center), tx(fmt_time(Some(mean_of[i].0)), 15.0, 600, ink())].spacing(1).width(Length::Fill).into()));
        let mut table = column![ui::rule(), container(row![tx(t("Stage"), 12.0, 500, ink3()).width(Length::Fill), tx(t("Moves"), 12.0, 500, ink3()).width(60), tx(t("Time"), 12.0, 500, ink3()).width(60), tx(t("Recognition"), 12.0, 500, ink3()).width(84)]).padding([8, 0]), ui::rule()];
        for (i, s) in STAGES.iter().enumerate() {
            table = table.push(container(row![tx(t(s.0), 14.0, 400, ink()).width(Length::Fill), tx(format!("{:.0}", mean_of[i].1), 14.0, 600, ink()).width(60), tx(fmt_time(Some(mean_of[i].0)), 14.0, 400, ink3()).width(60), tx(fmt_time(Some(mean_of[i].2)), 14.0, 400, ink3()).width(84)]).padding([11, 0])).push(ui::rule());
        }
        let list = ui::rows(solves.iter().take(30).map(|(s, steps)| {
            let turns: usize = steps.iter().map(|x| x.turns).sum();
            let tps = turns as f64 / (s.time_ms.max(1) as f64 / 1000.0);
            ui::line(crate::timer::fmt_solve_of(s)).sub(format!("{} · {}", tf("{0} moves", &[&turns]), tf("{0} TPS", &[&format!("{tps:.1}")]))).right(container(stack(sums(steps).map(|v| v.0), 8.0)).width(if ctx.phone { 90 } else { 120 })).into()
        }).collect());
        let main = ui::sec(t("Average per stage"), ui::aside(qbix_core::i18n::plural(solves.len(), "{0} smart cube solve", "{0} smart cube solves")), column![stack(mean_of.map(|v| v.0), 8.0), legend, table].spacing(12));
        ui::cols(ctx.phone, main, ui::sec(t("Solves"), None, list))
    }

    fn battles<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let list = crate::challenges::Page::records(ctx);
        if list.is_empty() { return container(ui::empty(icon::TROPHY, t("No race yet"), t("Face someone in Challenges: your races show here."))).center(Length::Fill).into() }
        let (w, l) = (list.iter().filter(|r| r.result == "win").count(), list.iter().filter(|r| r.result == "loss").count());
        let total = list.len();
        let rows = ui::rows(list.into_iter().map(|r| {
            let (word, colour) = match r.result.as_str() { "win" => (t("Won"), ok()), "loss" => (t("Lost"), bad()), _ => (t("Draw"), ink3()) };
            ui::line(r.opponent.clone()).lead(ui::avatar(&r.opponent, 36.0)).sub(format!("{} · {} vs {} · {}", crate::challenges::label_of(&r.event), fmt_time(qbix_core::time::average_of(&r.mine)), fmt_time(qbix_core::time::average_of(&r.theirs)), date::short(r.at))).right(tx(word, 14.0, 700, colour)).into()
        }).collect());
        let col = column![ui::stats(vec![(t("Duels won"), w.to_string()), (t("Duels lost"), l.to_string()), (t("Duels"), total.to_string())]), ui::sec(t("History"), None, rows)].spacing(32).max_width(820);
        ui::scroll(container(col).width(Length::Fill).padding(Padding { top: 8.0, right: 12.0, bottom: 24.0, left: 0.0 })).height(Length::Fill).into()
    }
}

/// The standard solves of a puzzle solved one way, whatever their scrambles' kind is called.
fn standard<'a>(ctx: &'a Ctx, c: &Context) -> Vec<&'a Solve> {
    ctx.store.solves.iter().filter(|s| s.puzzle_id == c.puzzle && s.solve_mode == c.solve_mode && s.scramble_type == "normal" && s.case_id.is_none()).collect()
}

/// The records of an event: its best single, Ao5 and Ao12.
pub fn records<'a, M: 'a>(ctx: &Ctx, c: &Context) -> Element<'a, M> {
    let times: Vec<Option<f64>> = standard(ctx, c).into_iter().map(Solve::value).collect();
    let best_of = |n: usize| rolling(&times, n).into_iter().flatten().reduce(f64::min);
    ui::sec(format!("{} · {}", t("Records"), c.label()), None, ui::stats(vec![(t("Single"), fmt_time(best(&times))), ("Ao5".into(), fmt_time(best_of(5))), ("Ao12".into(), fmt_time(best_of(12)))]))
}

/// The daily goals: how far today is, and the two buttons that move each target.
fn goals<'a>(ctx: &Ctx) -> Element<'a, Msg> {
    use qbix_core::goals::{GOALS, target, today};
    let done = today(&ctx.store);
    let lines = GOALS.iter().zip(done).map(|(&(key, name, _), n)| {
        let goal = target(&ctx.store, key);
        let step = |sign: &'static str, steps: i32| press(Look::Soft, tx(sign, 17.0, 600, ink())).width(36).height(36).radius(10.0).padding(0).on_press_maybe((steps > 0 || goal > 0).then_some(Msg::Goal(key, steps)));
        let bar: Element<'a, Msg> = if goal > 0 { ui::bar(n as f32 / goal as f32, if n >= goal { ok() } else { acc() }, 4.0) } else { Space::new().into() };
        ui::line(t(name)).sub(if goal > 0 { tf("{0} of {1} today", &[&n, &goal]) } else { tf("{0} today · no goal", &[&n]) }).right(row![container(bar).width(if ctx.phone { 56 } else { 110 }), step("−", -1), step("+", 1)].spacing(8).align_y(Alignment::Center)).into()
    }).collect();
    ui::sec(t("Daily goals"), None, ui::rows(lines))
}

/// The days practised in a row, now and at best, and every solve counted.
pub fn streak<'a, M: 'a>(ctx: &Ctx) -> Element<'a, M> {
    let (current, longest) = achievements::streak(&ctx.store);
    let days_of = |n: u32| qbix_core::i18n::plural(n as usize, "{0} day", "{0} days");
    ui::sec(t("Streak"), None, ui::stats(vec![(t("Current"), days_of(current)), (t("Longest"), days_of(longest)), (t("Solves"), ctx.store.solves.len().to_string())]))
}

/// The last solves of an event, the newest first, taking the height left: what fills a phone's page above its actions.
pub fn last_solves<'a, M: Clone + 'a>(ctx: &Ctx, c: &Context) -> Element<'a, M> {
    let solves = standard(ctx, c);
    let count = solves.len();
    let lines: Vec<Element<'a, M>> = solves.into_iter().rev().take(30).map(|s| ui::line(fmt_time(s.value())).value(date::ago(s.at())).into()).collect();
    let body: Element<'a, M> = if lines.is_empty() { container(ui::small(t("No solve yet"))).height(Length::Fill).into() } else { ui::scroll(container(ui::rows(lines)).padding(Padding { right: 8.0, ..Padding::ZERO })).height(Length::Fill).into() };
    ui::sec(t("Last solves"), ui::aside(count.to_string()), body)
}

fn award_detail<'a>(a: &'a Award) -> Element<'a, Msg> {
    column![
        row![ui::medal(a.unlocked.then_some("gold")), column![tx(a.badge.clone(), 20.0, 600, ink()), ui::small(format!("{} XP", a.xp))].spacing(1)].spacing(12).align_y(Alignment::Center),
        ui::body(a.description.clone()),
        ui::bar(a.ratio as f32, if a.unlocked { ok() } else { acc() }, 4.0),
        ui::small(a.detail.clone()),
        tx(if a.unlocked { a.unlocked_at.map_or_else(|| t("Unlocked"), |at| tf("Unlocked on {0}", &[&date::short(at)])) } else { tf("{0}% of the way", &[&((a.ratio * 100.0).round() as i32)]) }, 14.0, 600, if a.unlocked { ok() } else { ink3() }),
    ]
    .spacing(14)
    .into()
}

struct OwnedTrend<'a> {
    times: Vec<Option<f64>>,
    averages: Vec<Option<f64>>,
    cache: &'a canvas::Cache,
}

impl canvas::Program<Msg> for OwnedTrend<'_> {
    type State = ();
    fn draw(&self, state: &(), renderer: &iced::Renderer, theme: &iced::Theme, bounds: iced::Rectangle, cursor: iced::mouse::Cursor) -> Vec<canvas::Geometry> {
        canvas::Program::<Msg>::draw(&Trend { times: &self.times, averages: &self.averages, axis: true, cache: self.cache }, state, renderer, theme, bounds, cursor)
    }
}
