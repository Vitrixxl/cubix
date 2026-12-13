//! The challenges: a race against someone at your level (Duel, live on the app's socket), the tournaments, the
//! scramble of the day everyone solves (Daily), and the WCA's rankings, records, competitions and people.
use crate::ctx::{Ctx, spawn};
use crate::icon::{self, icon};
use crate::page::{Drawer, View};
use crate::press::{Look, press};
use crate::shell;
use crate::spring::Spring;
use crate::theme::*;
use crate::tournaments;
use crate::ui::{self, tx};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{Space, column, container, mouse_area, row, text};
use iced::{Alignment, Color, Element, Length, Padding, Task};
use qbix_core::api::{ApiError, encode};
use qbix_core::daily::{self, Board, Day};
use qbix_core::time::{Penalty, average_of, effective, fmt_solve, fmt_time};
use qbix_core::timer::{Phase, Stop, Timer};
use qbix_core::{date, t, tf};
use serde_json::{Value, json};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tab {
    Duel,
    Tournaments,
    Daily,
    Wca,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WcaTab {
    Rankings,
    Records,
    Competitions,
    People,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tab(Tab),
    Menu(bool),
    Event(String),
    Press,
    Release,
    // Duel.
    FaceOff,
    Leave,
    Rematch,
    Chat(String),
    SendChat,
    DuelPenalty(Penalty),
    Scrambled(Vec<String>),
    // Daily.
    Board(Result<Board, ApiError>),
    History(Result<Vec<Day>, ApiError>),
    // WCA.
    Wca(WcaTab),
    WcaKind(&'static str),
    WcaRegion(String),
    WcaQuery(String),
    WcaSearch,
    WcaPage(i64),
    WcaLoaded(String, Result<Value, ApiError>),
    WcaOpen(String),
    Drawer(bool),
    Tournaments(tournaments::Msg),
}

/// A finished race, kept on the device.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Record {
    pub at: i64,
    pub event: String,
    pub opponent: String,
    pub mine: Vec<Option<f64>>,
    pub theirs: Vec<Option<f64>>,
    pub result: String,
}

#[derive(Default)]
struct Race {
    seat: usize,
    players: Vec<String>,
    scrambles: Vec<String>,
    results: [Vec<Option<(f64, Penalty)>>; 2],
    rematch: [bool; 2],
    present: [bool; 2],
    other_phase: String,
    chat: Vec<(usize, String)>,
    kept: bool,
}

impl Race {
    fn round(&self) -> usize { self.results[self.seat].iter().take_while(|r| r.is_some()).count() }
    fn over(&self) -> bool { self.results.iter().all(|r| r.len() == 5 && r.iter().all(Option::is_some)) }
    fn values(&self, seat: usize) -> Vec<Option<f64>> { self.results[seat].iter().map(|r| r.and_then(|(ms, p)| effective(ms as u64, p))).collect() }
}

enum Duel {
    Lobby,
    Searching { since: Instant, searching: i64 },
    Racing(Box<Race>),
}

pub struct Page {
    timer: Timer,
    now: Instant,
    menu: Spring,
    menu_open: bool,
    focus: Spring,
    hold: Spring,
    ready: Spring,
    duel: Duel,
    lobby_count: i64,
    chat: String,
    // Daily.
    daily_board: Option<Result<Board, String>>,
    daily_history: Vec<Day>,
    daily_last: Option<Stop>,
    // WCA.
    wca: WcaTab,
    wca_kind: &'static str,
    wca_region: String,
    wca_query: String,
    wca_page: i64,
    wca_data: Option<Result<Value, String>>,
    wca_open: Option<(String, Option<Result<Value, String>>)>,
    open: bool,
    pub tournaments: tournaments::Page,
}

pub fn label_of(event: &str) -> String { qbix_core::puzzles::event(event).map_or_else(|| event.to_string(), |e| t(&e.label)) }

impl Page {
    pub fn new() -> Self {
        Self {
            timer: Timer::new(false),
            now: Instant::now(),
            menu: Spring::smooth(0.0),
            menu_open: false,
            focus: Spring::smooth(0.0),
            hold: Spring::quick(0.0),
            ready: Spring::quick(0.0),
            duel: Duel::Lobby,
            lobby_count: 0,
            chat: String::new(),
            daily_board: None,
            daily_history: vec![],
            daily_last: None,
            wca: WcaTab::Rankings,
            wca_kind: "single",
            wca_region: "world".into(),
            wca_query: String::new(),
            wca_page: 1,
            wca_data: None,
            wca_open: None,
            open: false,
            tournaments: tournaments::Page::new(),
        }
    }

    fn tab(ctx: &Ctx) -> Tab {
        match ctx.store.settings.pref("challenges.tab") {
            Some("tournaments") => Tab::Tournaments,
            Some("daily") => Tab::Daily,
            Some("wca") => Tab::Wca,
            _ => Tab::Duel,
        }
    }

    fn event(ctx: &Ctx) -> String { ctx.store.settings.pref("challenges.event").unwrap_or("333").to_string() }

    /// The daily scramble's event: a puzzle (the 3×3's for an event of another mode).
    fn daily_event(ctx: &Ctx) -> String { qbix_core::puzzles::event(&Self::event(ctx)).map_or_else(|| "333".into(), |e| if e.puzzle.starts_with('r') { "333".into() } else { e.puzzle.clone() }) }

    pub fn records(ctx: &Ctx) -> Vec<Record> { ctx.store.settings.pref("duels").and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default() }

    /// The level the duel pairs on: the mean of the last twelve timer solves of the event, best and worst aside.
    fn level(ctx: &Ctx) -> Option<f64> {
        let e = qbix_core::puzzles::event(&Self::event(ctx))?;
        let c = qbix_core::puzzles::Context::new(&e.puzzle, &e.solve_mode, "normal");
        let mut times: Vec<f64> = ctx.store.solves_in(&c).rev().take(12).filter_map(|s| s.value()).collect();
        if times.len() < 5 { return None }
        times.sort_by(f64::total_cmp);
        let mid = &times[1..times.len() - 1];
        Some(mid.iter().sum::<f64>() / mid.len() as f64)
    }

    pub fn enter(&mut self, ctx: &Ctx) -> Task<Msg> {
        match Self::tab(ctx) {
            Tab::Duel => {
                if let (Some(live), Duel::Lobby) = (&ctx.live, &self.duel) { live.send("duel", json!({ "type": "watch", "event": Self::event(ctx) })) }
                Task::none()
            }
            Tab::Daily => self.load_daily(ctx, None, false),
            Tab::Wca => self.load_wca(ctx),
            Tab::Tournaments => self.tournaments.enter(ctx).map(Msg::Tournaments),
        }
    }

    fn load_daily(&mut self, ctx: &Ctx, attempt: Option<Stop>, rank: bool) -> Task<Msg> {
        let (api, event, day) = (ctx.api(), Self::daily_event(ctx), daily::today());
        let signed = ctx.store.signed_in();
        let board = Task::perform(
            spawn(move || {
                let path = format!("daily/{event}");
                match attempt {
                    Some(s) if rank && signed => api.post::<Board>(&path, &json!({ "day": day, "timeMs": s.ms, "penalty": s.penalty })),
                    Some(s) => api.get(&format!("{path}?day={day}&time={}&penalty={}", s.ms, serde_json::to_value(s.penalty).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default())),
                    None => api.get(&format!("{path}?day={day}")),
                }
            }),
            Msg::Board,
        );
        if !signed || attempt.is_some() { return board }
        let (api, event) = (ctx.api(), Self::daily_event(ctx));
        Task::batch([board, Task::perform(spawn(move || api.get::<Vec<Day>>(&format!("daily/{event}/history"))), Msg::History)])
    }

    fn wca_path(&self, ctx: &Ctx) -> String {
        let event = qbix_core::puzzles::event(&Self::event(ctx)).map_or("333", |e| e.id.as_str()).to_string();
        let region = encode(&self.wca_region);
        match self.wca {
            WcaTab::Rankings => format!("wca/rankings/{event}/{}?region={region}&page={}", self.wca_kind, self.wca_page),
            WcaTab::Records => format!("wca/records?region={region}"),
            WcaTab::Competitions => format!("wca/competitions?status=upcoming&page={}{}", self.wca_page, if self.wca_query.trim().is_empty() { String::new() } else { format!("&q={}", encode(self.wca_query.trim())) }),
            WcaTab::People => format!("wca/search?q={}", encode(self.wca_query.trim())),
        }
    }

    fn load_wca(&mut self, ctx: &Ctx) -> Task<Msg> {
        if self.wca == WcaTab::People && self.wca_query.trim().len() < 2 {
            self.wca_data = None;
            return Task::none();
        }
        let path = self.wca_path(ctx);
        self.wca_data = None;
        let api = ctx.api();
        let key = path.clone();
        Task::perform(spawn(move || api.get_within::<Value>(&path, 30)), move |r| Msg::WcaLoaded(key.clone(), r))
    }

    pub fn step(&mut self, dt: f32, now: Instant, ctx: &mut Ctx) -> (bool, Task<Msg>) {
        self.now = now;
        let mut moving = false;
        for s in [&mut self.menu, &mut self.focus, &mut self.hold, &mut self.ready] {
            moving |= s.step(dt);
        }
        let mut task = Task::none();
        if let Some(stop) = self.timer.tick(now) { task = self.stopped(stop, ctx) }
        self.follow(ctx);
        (moving || self.timer.needs_ticks() || matches!(self.duel, Duel::Searching { .. }), task)
    }

    pub fn busy(&self) -> bool { matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready) || matches!(self.duel, Duel::Searching { .. }) }

    fn follow(&mut self, ctx: &Ctx) {
        let phase = self.timer.phase;
        self.hold.to((phase == Phase::Holding) as u8 as f32);
        self.ready.to((phase == Phase::Ready) as u8 as f32);
        self.focus.to((phase == Phase::Running) as u8 as f32);
        if let (Duel::Racing(r), Some(live)) = (&self.duel, &ctx.live) {
            let name = match phase {
                Phase::Holding => "holding",
                Phase::Ready => "ready",
                Phase::Running => "running",
                _ => "idle",
            };
            let _ = r;
            thread_local!(static LAST: std::cell::RefCell<String> = std::cell::RefCell::new(String::new()));
            LAST.with(|l| {
                if *l.borrow() != name {
                    *l.borrow_mut() = name.into();
                    live.send("duel", json!({ "type": "timer", "phase": name }));
                }
            });
        }
    }

    fn stopped(&mut self, stop: Stop, ctx: &mut Ctx) -> Task<Msg> {
        match Self::tab(ctx) {
            Tab::Duel => {
                if let (Duel::Racing(r), Some(live)) = (&self.duel, &ctx.live) {
                    live.send("duel", json!({ "type": "solve", "round": r.round(), "ms": stop.ms.max(10), "penalty": stop.penalty }));
                }
                Task::none()
            }
            Tab::Daily => {
                // The first attempt of the day is the ranked one; the others are placed among the field.
                let rank = self.daily_board.as_ref().and_then(|b| b.as_ref().ok()).is_none_or(|b| b.mine.is_none());
                self.daily_last = Some(stop);
                self.load_daily(ctx, Some(stop), rank)
            }
            _ => Task::none(),
        }
    }

    /// A message of the duel's channel.
    pub fn live(&mut self, v: &Value, ctx: &mut Ctx) -> Task<Msg> {
        match v["type"].as_str().unwrap_or("") {
            "queued" => self.duel = Duel::Searching { since: Instant::now(), searching: 0 },
            "queue" | "waiting" => {
                let n = v["searching"].as_i64().unwrap_or(0);
                match &mut self.duel {
                    Duel::Searching { searching, .. } => *searching = n,
                    _ => self.lobby_count = n,
                }
            }
            "match" => {
                let players = v["players"].as_array().map(|p| p.iter().map(|x| x["name"].as_str().or(x.as_str()).unwrap_or("?").to_string()).collect()).unwrap_or_default();
                let seat = v["seat"].as_u64().unwrap_or(0) as usize;
                self.duel = Duel::Racing(Box::new(Race { seat, players, results: [vec![None; 5], vec![None; 5]], present: [true, true], ..Default::default() }));
                self.timer.reset();
                ctx.toast(t("Opponent found"));
                if v["host"].as_bool() == Some(true) {
                    let event = v["event"].as_str().unwrap_or("333").to_string();
                    return Task::perform(spawn(move || (0..5).map(|i| qbix_core::scramble(&event, qbix_core::store::now_ms() ^ (i * 7_919))).collect::<Vec<_>>()), Msg::Scrambled);
                }
            }
            "state" => {
                if let Duel::Racing(r) = &mut self.duel {
                    r.scrambles = v["scrambles"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default();
                    for seat in 0..2 {
                        r.results[seat] = v["results"][seat].as_array().map(|a| a.iter().map(|x| x.as_object().map(|o| (o.get("ms").and_then(Value::as_f64).unwrap_or(0.0), serde_json::from_value(o.get("penalty").cloned().unwrap_or(json!("none"))).unwrap_or_default()))).collect()).unwrap_or_else(|| vec![None; 5]);
                        r.rematch[seat] = v["rematch"][seat].as_bool().unwrap_or(false);
                        r.present[seat] = v["present"][seat].as_bool().unwrap_or(true);
                    }
                    if r.results.iter().all(|x| x.iter().all(Option::is_none)) {
                        r.kept = false;
                        self.timer.reset();
                    }
                    if r.over() && !r.kept {
                        r.kept = true;
                        let (mine, theirs) = (r.values(r.seat), r.values(1 - r.seat));
                        let (a, b) = (average_of(&mine), average_of(&theirs));
                        let result = match (a, b) {
                            (Some(x), Some(y)) if x < y => "win",
                            (Some(x), Some(y)) if x > y => "loss",
                            (Some(_), None) => "win",
                            (None, Some(_)) => "loss",
                            _ => "draw",
                        };
                        let rec = Record { at: qbix_core::store::now_ms() as i64, event: Self::event(ctx), opponent: r.players.get(1 - r.seat).cloned().unwrap_or_default(), mine, theirs, result: result.into() };
                        let mut list = Self::records(ctx);
                        list.insert(0, rec);
                        list.truncate(200);
                        ctx.store.settings.set_pref("duels", serde_json::to_string(&list).unwrap_or_default());
                        ctx.changed();
                    }
                }
            }
            "timer" => if let Duel::Racing(r) = &mut self.duel { r.other_phase = v["phase"].as_str().unwrap_or("idle").into() },
            "left" => {
                if let Duel::Racing(r) = &mut self.duel { r.present[1 - r.seat] = false }
                ctx.toast(t("Your opponent left the race"));
            }
            "chat" => if let Duel::Racing(r) = &mut self.duel { r.chat.push((v["seat"].as_u64().unwrap_or(0) as usize, v["text"].as_str().unwrap_or("").into())) },
            _ => {}
        }
        Task::none()
    }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        let now = Instant::now();
        self.now = now;
        let mut task = Task::none();
        match msg {
            Msg::Tab(tab) => {
                ctx.store.settings.set_pref("challenges.tab", match tab { Tab::Duel => "duel", Tab::Tournaments => "tournaments", Tab::Daily => "daily", Tab::Wca => "wca" });
                ctx.changed();
                self.open = false;
                self.timer.reset();
                return self.enter(ctx);
            }
            Msg::Menu(open) => {
                self.menu_open = open;
                self.menu.to(open as u8 as f32);
            }
            Msg::Event(e) => {
                ctx.store.settings.set_pref("challenges.event", e);
                ctx.changed();
                self.menu_open = false;
                self.menu.to(0.0);
                self.daily_board = None;
                self.daily_last = None;
                self.wca_page = 1;
                return self.enter(ctx);
            }
            Msg::Press => {
                let racing = matches!(&self.duel, Duel::Racing(r) if !r.scrambles.is_empty() && r.round() < 5);
                if Self::tab(ctx) == Tab::Daily || racing { if let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) } }
            }
            Msg::Release => {
                if let Some(stop) = self.timer.release(now) { task = self.stopped(stop, ctx) }
            }
            Msg::FaceOff => {
                let Some(live) = &ctx.live else {
                    ctx.toast(t("The server cannot be reached. Check your connection."));
                    return Task::none();
                };
                let mut body = json!({ "type": "queue", "event": Self::event(ctx) });
                if let Some(l) = Self::level(ctx) { body["level"] = json!(l) }
                live.send("duel", body);
                self.duel = Duel::Searching { since: now, searching: 0 };
            }
            Msg::Leave => {
                if let Some(live) = &ctx.live { live.send("duel", json!({ "type": "leave" })) }
                self.duel = Duel::Lobby;
                self.timer.reset();
                return self.enter(ctx);
            }
            Msg::Rematch => if let Some(live) = &ctx.live { live.send("duel", json!({ "type": "rematch" })) },
            Msg::Chat(s) => self.chat = s.chars().take(300).collect(),
            Msg::SendChat => {
                if let Some(live) = &ctx.live && !self.chat.trim().is_empty() {
                    live.send("duel", json!({ "type": "chat", "text": self.chat.trim() }));
                    self.chat.clear();
                }
            }
            Msg::DuelPenalty(p) => {
                if let (Duel::Racing(r), Some(live)) = (&self.duel, &ctx.live) {
                    let round = r.round().saturating_sub(1);
                    if let Some(Some((_, cur))) = r.results[r.seat].get(round) {
                        let p = if *cur == p { Penalty::None } else { p };
                        live.send("duel", json!({ "type": "penalty", "round": round, "penalty": p }));
                    }
                }
            }
            Msg::Scrambled(list) => if let Some(live) = &ctx.live { live.send("duel", json!({ "type": "scrambles", "list": list })) },
            Msg::Board(r) => {
                if let Ok(b) = &r && b.ranked == Some(true) { ctx.toast(t("Your time is ranked")) }
                self.daily_board = Some(r.map_err(|e| e.message()));
            }
            Msg::History(r) => self.daily_history = r.unwrap_or_default(),
            Msg::Wca(tab) => {
                self.wca = tab;
                self.wca_page = 1;
                return self.load_wca(ctx);
            }
            Msg::WcaKind(k) => {
                self.wca_kind = k;
                self.wca_page = 1;
                return self.load_wca(ctx);
            }
            Msg::WcaRegion(r) => {
                self.wca_region = r;
                self.wca_page = 1;
                return self.load_wca(ctx);
            }
            Msg::WcaQuery(q) => self.wca_query = q,
            Msg::WcaSearch => {
                self.wca_page = 1;
                return self.load_wca(ctx);
            }
            Msg::WcaPage(p) => {
                self.wca_page = p.max(1);
                return self.load_wca(ctx);
            }
            Msg::WcaLoaded(key, r) => {
                if self.wca_open.as_ref().is_some_and(|o| o.0 == key) {
                    self.wca_open = Some((key, Some(r.map_err(|e| e.message()))));
                } else if key == self.wca_path(ctx) {
                    self.wca_data = Some(r.map_err(|e| e.message()));
                }
            }
            Msg::WcaOpen(path) => {
                self.wca_open = Some((path.clone(), None));
                self.open = true;
                let api = ctx.api();
                let key = path.clone();
                return Task::perform(spawn(move || api.get_within::<Value>(&path, 30)), move |r| Msg::WcaLoaded(key.clone(), r));
            }
            Msg::Drawer(open) => self.open = open,
            Msg::Tournaments(m) => return self.tournaments.update(m, ctx).map(Msg::Tournaments),
        }
        self.follow(ctx);
        task
    }

    pub fn key(&mut self, event: keyboard::Event, ctx: &mut Ctx) -> Task<Msg> {
        let now = Instant::now();
        let mut task = Task::none();
        let timed = Self::tab(ctx) == Tab::Daily || matches!(&self.duel, Duel::Racing(r) if !r.scrambles.is_empty() && r.round() < 5);
        match event {
            keyboard::Event::KeyPressed { repeat: true, .. } => {}
            keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. } => {
                if self.menu_open { return self.update(Msg::Menu(false), ctx) }
                if self.timer.phase == Phase::Running { if let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) } } else if matches!(self.timer.phase, Phase::Holding | Phase::Ready) { self.timer.cancel() } else { self.open = false }
            }
            keyboard::Event::KeyPressed { key, .. } if timed => {
                if self.timer.phase == Phase::Running || key == Key::Named(Named::Space) { if let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) } }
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

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let tab = Self::tab(ctx);
        let a = self.chrome();
        if tab == Tab::Tournaments {
            let mut v = self.tournaments.view(ctx).map(Msg::Tournaments);
            v.title = t("Challenges");
            v.tabs = self.tabs(tab);
            return v;
        }
        let body: Element<'a, Msg> = match tab {
            Tab::Duel => self.duel_view(ctx),
            Tab::Daily => self.daily_view(ctx),
            Tab::Wca => self.wca_view(ctx),
            Tab::Tournaments => Space::new().into(),
        };
        let mut view = View::new(t("Challenges"), body);
        view.chrome = a;
        view.tabs = self.tabs(tab);
        let event = Self::event(ctx);
        let can_pick = !matches!(self.duel, Duel::Racing(_) | Duel::Searching { .. }) || tab != Tab::Duel;
        if can_pick {
            let label = if tab == Tab::Daily { label_of(&Self::daily_event(ctx)) } else { label_of(&event) };
            view.tools.push(crate::picker::button(label, self.menu_open, a, Msg::Menu(!self.menu_open)));
        }
        if self.menu.value > 0.002 {
            let events: Vec<&qbix_core::puzzles::Event> = qbix_core::puzzles::events().iter().filter(|e| !e.puzzle.starts_with('r') && (tab != Tab::Daily || e.solve_mode == "standard") && (tab != Tab::Duel || !qbix_core::puzzles::attempt_mode(&e.solve_mode))).collect();
            let per = events.len().div_ceil(2);
            let item = |e: &qbix_core::puzzles::Event| {
                let on = e.id == event;
                press(Look::Tab { on }, tx(t(&e.label), 14.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() })).width(Length::Fill).height(36).radius(8.0).padding([0, 10]).on_press(Msg::Event(e.id.clone())).into()
            };
            let w = if ctx.phone { 150 } else { 210 };
            let grid = row![column(events[..per].iter().map(|e| item(e))).spacing(2).width(w), column(events[per..].iter().map(|e| item(e))).spacing(2).width(w)].spacing(6);
            let right = if ctx.phone { 20.0 } else { 40.0 + 360.0 * ctx.drawer };
            view.overlay = Some(shell::popover(ctx.phone, ui::scroll(column![ui::label(t("Event")), grid].spacing(10).padding(8)).width(2 * w + 30).height(Length::Shrink), self.menu.value, Msg::Menu(false), 76.0, right));
        }
        if let Some((_, data)) = &self.wca_open && tab == Tab::Wca {
            let (title, body) = self.wca_detail(data.as_ref());
            view.drawer = Some(Drawer { open: self.open, key: self.wca_open.as_ref().map(|o| o.0.clone()).unwrap_or_default(), title, sub: None, back: None, close: Msg::Drawer(false), body });
        }
        view
    }

    fn tabs(&self, tab: Tab) -> Vec<(String, Msg, bool)> { [(Tab::Duel, "Duel"), (Tab::Tournaments, "Tournaments"), (Tab::Daily, "Daily"), (Tab::Wca, "WCA")].into_iter().map(|(k, n)| (t(n), Msg::Tab(k), k == tab)).collect() }

    fn time_big<'a>(&'a self, ctx: &Ctx, rest: String) -> Element<'a, Msg> {
        let running = matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready);
        let digits = if running { fmt_time(Some(self.timer.elapsed(self.now) as f64)) } else { rest };
        let base = if self.timer.phase == Phase::Running && is_dark() { acc() } else { ink() };
        text(digits).size(if ctx.phone { 60.0 } else { 84.0 }).font(display(600)).color(mix(mix(base, bad(), self.hold.value), ok(), self.ready.value)).line_height(1.0).into()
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

    /// The card a timed solve happens in: the whole card is the pad.
    fn pad<'a>(&'a self, content: impl Into<Element<'a, Msg>>) -> Element<'a, Msg> {
        mouse_area(ui::card(content).width(Length::Fill).padding([24, 16]).center_x(Length::Fill)).on_press(Msg::Press).on_release(Msg::Release).into()
    }

    fn duel_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let a = self.chrome();
        match &self.duel {
            Duel::Lobby | Duel::Searching { .. } => {
                let records = Self::records(ctx);
                let (w, l) = (records.iter().filter(|r| r.result == "win").count(), records.iter().filter(|r| r.result == "loss").count());
                let about = format!("{} · {}", label_of(&Self::event(ctx)), Self::level(ctx).map_or_else(|| t("no level yet"), |l| tf("your level: Ao5 around {0}", &[&fmt_time(Some(l))])));
                let mut col = column![ui::small(about)].spacing(14).align_x(Alignment::Center);
                if let Duel::Searching { since, searching } = &self.duel {
                    let gone = (self.now - *since).as_secs();
                    col = col.push(tx(t("Looking for an opponent…"), 17.0, 600, ink())).push(ui::small(format!("{}:{:02} · {}", gone / 60, gone % 60, qbix_core::i18n::plural(*searching as usize, "{0} other cuber searching", "{0} other cubers searching")))).push(ui::button(Look::Soft, None, t("Cancel"), false).on_press(Msg::Leave));
                } else {
                    let find = ui::button(Look::Primary, None, t("Find an opponent"), false).on_press(Msg::FaceOff);
                    col = col.push(container(tx(t("A live match against a cuber of your level. Both of you get the same 5 scrambles. The best Ao5 wins."), 15.0, 400, ink()).align_x(Alignment::Center)).max_width(340)).push(if ctx.phone { find.width(Length::Fill).height(50) } else { find });
                    col = col.push(ui::small(if ctx.live.is_none() { t("Connecting…") } else if self.lobby_count > 0 { qbix_core::i18n::plural(self.lobby_count as usize, "{0} cuber searching", "{0} cubers searching") } else { t("finds an opponent in a few seconds") }));
                }
                let card = ui::card(col).width(Length::Fill).padding(if ctx.phone { [16, 14] } else { [28, 16] }).center_x(Length::Fill);
                let history: Element<'a, Msg> = if records.is_empty() { ui::small(t("Your duels will be listed here.")).into() } else {
                    ui::rows(records.iter().take(30).map(|r| {
                        let (word, colour) = match r.result.as_str() { "win" => (t("Won"), ok()), "loss" => (t("Lost"), bad()), _ => (t("Draw"), ink3()) };
                        ui::line(r.opponent.clone()).lead(ui::avatar(&r.opponent, 36.0)).sub(format!("{} · {} vs {}", date::short(r.at), fmt_time(average_of(&r.mine)), fmt_time(average_of(&r.theirs)))).right(tx(word, 14.0, 700, colour)).into()
                    }).collect())
                };
                let past = ui::sec(t("Duel history"), ui::aside(format!("{w} {} · {l} {}", t("won"), t("lost"))), history);
                // Without a duel yet, the event's records and last solves fill the page over the card, which stays under the thumb.
                if ctx.phone && records.is_empty() {
                    let c = qbix_core::puzzles::event(&Self::event(ctx)).map_or_else(|| ctx.store.settings.context.clone(), |e| qbix_core::puzzles::Context::new(&e.puzzle, &e.solve_mode, "normal"));
                    column![crate::profile::records(ctx, &c), crate::profile::last_solves(ctx, &c), past, card].spacing(16).into()
                } else if ctx.phone { column![ui::scroll(container(past).padding(Padding { right: 8.0, ..Padding::ZERO })).height(Length::Fill), card].spacing(12).into() } else { ui::cols(false, card, past) }
            }
            Duel::Racing(r) => {
                let me = r.seat;
                let round = r.round();
                let over = r.over();
                // A solve is won by the lower time; a DNF loses to any time.
                let won = |seat: usize, i: usize| {
                    let (x, y) = (r.values(seat).get(i).copied().flatten(), r.values(1 - seat).get(i).copied().flatten());
                    let both = r.results[0].get(i).copied().flatten().is_some() && r.results[1].get(i).copied().flatten().is_some();
                    both && match (x, y) { (Some(x), Some(y)) => x < y, (Some(_), None) => true, _ => false }
                };
                let who = |seat: usize| -> Element<'a, Msg> {
                    let name = r.players.get(seat).cloned().unwrap_or_default();
                    let state = if seat != me { match r.other_phase.as_str() { "running" => t("solving"), "holding" | "ready" => t("about to start"), _ => String::new() } } else { String::new() };
                    column![ui::avatar(&name, 36.0), tx((0..5).filter(|&i| won(seat, i)).count().to_string(), 44.0, 600, ink()), tx(if state.is_empty() { name } else { format!("{name} · {state}") }, 14.0, 400, ink3())].spacing(4).align_x(Alignment::Center).width(Length::Fill).into()
                };
                let vs = row![who(me), tx(if over { t("Finished") } else { tf("Solve {0} of 5", &[&(round + 1).min(5)]) }, 13.0, 500, ink3()), who(1 - me)].align_y(Alignment::Center);
                let cell = |seat: usize, i: usize| -> Element<'a, Msg> {
                    let v = r.results[seat].get(i).copied().flatten();
                    tx(v.map_or("–".into(), |(ms, p)| fmt_solve(ms as u64, p)), 14.0, if seat == me { 600 } else { 400 }, if won(seat, i) { ok() } else if seat == me { ink() } else { ink3() }).width(Length::Fill).into()
                };
                let mut table = column![ui::rule(), container(row![tx("#", 12.0, 500, ink3()).width(30), tx(t("You"), 12.0, 500, ink3()).width(Length::Fill), tx(r.players.get(1 - me).cloned().unwrap_or_default(), 12.0, 500, ink3()).width(Length::Fill)]).padding([8, 0]), ui::rule()];
                for i in 0..5 { table = table.push(container(row![tx((i + 1).to_string(), 14.0, 400, ink3()).width(30), cell(me, i), cell(1 - me, i)]).padding([11, 0])).push(ui::rule()) }
                let avg = |seat: usize| fmt_time(average_of(&r.values(seat)).filter(|_| r.values(seat).len() == 5));
                let stage: Element<'a, Msg> = if over {
                    let (x, y) = (average_of(&r.values(me)), average_of(&r.values(1 - me)));
                    let (verdict, colour) = match (x, y) {
                        (Some(x), Some(y)) if x < y => (t("You won"), ok()),
                        (Some(x), Some(y)) if x > y => (t("You lost"), bad()),
                        (Some(_), None) => (t("You won"), ok()),
                        (None, Some(_)) => (t("You lost"), bad()),
                        _ => (t("Draw"), ink()),
                    };
                    ui::card(column![
                        tx(verdict, 24.0, 600, colour),
                        ui::small(format!("Ao5 {} vs {}", avg(me), avg(1 - me))),
                        ui::small(if r.rematch[1 - me] { t("Your opponent asks for a rematch") } else { String::new() }),
                        row![ui::button(Look::Soft, None, t("Back to the lobby"), false).on_press(Msg::Leave), ui::button(Look::Primary, None, if r.rematch[me] { t("Waiting…") } else { t("Rematch") }, false).on_press_maybe((!r.rematch[me] && r.present[1 - me]).then_some(Msg::Rematch))].spacing(8),
                    ].spacing(10).align_x(Alignment::Center)).width(Length::Fill).padding([24, 16]).center_x(Length::Fill).into()
                } else {
                    let scramble = r.scrambles.get(round.min(4)).cloned().unwrap_or_else(|| t("Waiting for the scrambles…"));
                    let last = r.results[me].get(round.saturating_sub(1)).copied().flatten().filter(|_| round > 0 && self.timer.phase != Phase::Running);
                    let fix = |label: &'static str, p: Penalty| {
                        let on = last.is_some_and(|l| l.1 == p);
                        press(if on { Look::Tonal } else { Look::Soft }, tx(label, 13.0, 600, if on { acc_ink() } else { ink() })).height(32).padding([0, 12]).on_press_maybe(last.map(|_| Msg::DuelPenalty(p)))
                    };
                    self.pad(column![
                        tx(scramble.replace(' ', "\u{2004}"), 16.0, 600, fade(ink(), a.max(0.3))).align_x(Alignment::Center),
                        self.time_big(ctx, last.map_or("0.00".into(), |(ms, p)| fmt_solve(ms as u64, p))),
                        tx(self.pad_hint(ctx), 13.0, 400, ink3()),
                        row![fix("+2", Penalty::Plus2), fix("DNF", Penalty::Dnf), ui::button(Look::Danger, None, t("Forfeit"), true).on_press(Msg::Leave)].spacing(8),
                    ].spacing(12).align_x(Alignment::Center))
                };
                let bubbles = column(r.chat.iter().rev().take(12).rev().map(|(s, m)| {
                    let mine = *s == me;
                    container(container(tx(m.clone(), 15.0, 400, if mine { on_acc() } else { ink() })).padding([8, 12]).max_width(260).style(move |_| container::Style { background: Some(if mine { acc() } else { track() }.into()), border: iced::border::rounded(14), ..Default::default() })).width(Length::Fill).align_x(if mine { Alignment::End } else { Alignment::Start }).into()
                }))
                .spacing(6);
                let chat = column![bubbles, row![ui::field(&t("Message"), &self.chat, Msg::Chat).on_submit(Msg::SendChat).width(Length::Fill), press(Look::Primary, icon(icon::SEND, 15.0, on_acc())).width(44).height(40).padding(0).on_press(Msg::SendChat)].spacing(8).align_y(Alignment::Center)].spacing(14);
                ui::cols(ctx.phone, column![vs, table, stage].spacing(24), ui::sec(t("Chat"), None, chat))
            }
        }
    }

    fn daily_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let a = self.chrome();
        let event = Self::daily_event(ctx);
        let day = daily::today();
        let scramble = daily::scramble(&day, &event);
        let mut col = column![
            ui::small(tf("{0} · same scramble for everyone", &[&day])),
            tx(scramble.replace(' ', "\u{2004}"), 16.0, 600, fade(ink(), a.max(0.3))).align_x(Alignment::Center),
            self.time_big(ctx, self.daily_last.map_or("0.00".into(), |s| fmt_solve(s.ms, s.penalty))),
            tx(self.pad_hint(ctx), 13.0, 400, ink3()),
        ]
        .spacing(12)
        .align_x(Alignment::Center);
        let mut side = column![].spacing(32);
        match &self.daily_board {
            None => side = side.push(ui::small(t("Loading the day's field…"))),
            Some(Err(e)) => side = side.push(ui::small(e.clone())),
            Some(Ok(b)) => {
                let place = b.mine.as_ref().or(b.placed.as_ref());
                col = col.push(match place {
                    Some(p) => Element::from(container(ui::stats(vec![(if b.mine.is_some() { t("Your time") } else { t("This attempt") }, fmt_solve(p.time_ms as u64, p.penalty)), (t("Rank today"), format!("#{} / {}", p.rank, b.total.max(p.rank))), (t("Beaten"), p.beats.to_string())])).padding(ui::padding_top(8.0))),
                    None => ui::small(if ctx.store.signed_in() { t("Only your first try counts.") } else { t("Sign in to be ranked; your attempts are placed among the field.") }).into(),
                });
                side = side.push(ui::sec(t("Today's field"), ui::aside(qbix_core::i18n::plural(b.total as usize, "{0} cuber", "{0} cubers")), histogram(b, place.and_then(|p| effective(p.time_ms as u64, p.penalty)))));
            }
        }
        let mut main = column![self.pad(col)].spacing(32);
        if !self.daily_history.is_empty() {
            main = main.push(ui::sec(t("Previous days"), None, ui::rows(self.daily_history.iter().rev().take(7).map(|d| ui::line(d.day[5..].to_string()).value(format!("{} · #{}", fmt_solve(d.time_ms as u64, d.penalty), d.rank)).into()).collect())));
        }
        ui::cols(ctx.phone, main, side)
    }

    fn wca_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let sub: Vec<(String, Msg, bool)> = [(WcaTab::Rankings, "Rankings"), (WcaTab::Records, "Records"), (WcaTab::Competitions, "Competitions"), (WcaTab::People, "People")].into_iter().map(|(k, n)| (t(n), Msg::Wca(k), k == self.wca)).collect();
        let mut head = column![if ctx.phone { ui::pills(sub) } else { row![ui::segments(sub)].into() }].spacing(12);
        let mut filters = column![].spacing(8);
        if self.wca == WcaTab::Rankings { filters = filters.push(ui::pills(vec![(t("Single"), Msg::WcaKind("single"), self.wca_kind == "single"), (t("Average"), Msg::WcaKind("average"), self.wca_kind == "average")])) }
        if matches!(self.wca, WcaTab::Rankings | WcaTab::Records) {
            let regions = [("world", "World"), ("europe", "Europe"), ("north-america", "North America"), ("asia", "Asia"), ("oceania", "Oceania"), ("south-america", "South America"), ("africa", "Africa"), ("FR", "France")];
            filters = filters.push(ui::pills(regions.iter().map(|(id, n)| (t(n), Msg::WcaRegion(id.to_string()), self.wca_region == *id)).collect()));
            head = head.push(filters);
        }
        if matches!(self.wca, WcaTab::People | WcaTab::Competitions) { head = head.push(ui::field(&t(if self.wca == WcaTab::People { "Name or WCA ID" } else { "A competition's name" }), &self.wca_query, Msg::WcaQuery).on_submit(Msg::WcaSearch).width(if ctx.phone { Length::Fill } else { Length::Fixed(420.0) })) }
        let body: Element<'a, Msg> = match &self.wca_data {
            None if self.wca == WcaTab::People => container(ui::empty(icon::SEARCH, t("Find a cuber"), t("Type at least two letters of a name, or a WCA ID."))).center(Length::Fill).into(),
            None => container(ui::small(t("Loading…"))).center(Length::Fill).into(),
            Some(Err(e)) => container(ui::empty(icon::WIFI_OFF, t("The WCA cannot be reached."), e.clone())).center(Length::Fill).into(),
            Some(Ok(v)) => self.wca_list(ctx, v),
        };
        column![head, body].spacing(18).height(Length::Fill).into()
    }

    fn wca_list<'a>(&'a self, ctx: &'a Ctx, v: &'a Value) -> Element<'a, Msg> {
        let event = qbix_core::puzzles::event(&Self::event(ctx)).map_or("333", |e| e.id.as_str()).to_string();
        let flag = |c: &str| -> String { if c.len() == 2 && c.chars().all(|x| x.is_ascii_uppercase()) { c.chars().map(|x| char::from_u32(0x1f1a5 + x as u32).unwrap_or(' ')).collect() } else { String::new() } };
        let person_row = |id: String, name: String, country: String, right: String, left: String| -> Element<'a, Msg> {
            column![press(Look::Ghost, row![tx(left, 14.0, 400, ink3()).width(40), tx(format!("{} {name}", flag(&country)), 14.0, 600, ink()).width(Length::Fill), tx(right, 14.0, 400, ink3()), icon(icon::CHEVRON_RIGHT, 14.0, ink3())].spacing(12).align_y(Alignment::Center)).width(Length::Fill).height(42).radius(0.0).padding(0).on_press(Msg::WcaOpen(format!("wca/persons/{id}"))), ui::rule()].into()
        };
        let s = |x: &Value, k: &str| x.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let n = |x: &Value, k: &str| x.get(k).and_then(Value::as_i64).unwrap_or(0);
        let list: Element<'a, Msg> = match self.wca {
            WcaTab::Rankings => {
                let rows = v["rows"].as_array().cloned().unwrap_or_default();
                let pages = n(v, "pages");
                column![
                    column(std::iter::once(ui::rule()).chain(rows.iter().map(|r| person_row(s(r, "id"), s(r, "name"), s(r, "country"), wca_result(&event, self.wca_kind, n(r, "best")), n(r, "rank").to_string())))),
                    row![press(Look::Soft, icon(icon::CHEVRON_LEFT, 16.0, ink2())).width(40).padding(0).on_press_maybe((self.wca_page > 1).then(|| Msg::WcaPage(self.wca_page - 1))), ui::small(tf("Page {0} of {1}", &[&self.wca_page, &pages])), press(Look::Soft, icon(icon::CHEVRON_RIGHT, 16.0, ink2())).width(40).padding(0).on_press_maybe((self.wca_page < pages).then(|| Msg::WcaPage(self.wca_page + 1)))].spacing(10).align_y(Alignment::Center),
                ]
                .spacing(14)
                .into()
            }
            WcaTab::Records => column(v.as_array().cloned().unwrap_or_default().into_iter().map(|r| {
                let ev = s(&r, "event");
                let held = |k: &str| r.get(k).map(|h| (wca_result(&ev, k, n(h, "best")), h["holders"].as_array().map(|a| a.iter().map(|x| s(x, "name")).collect::<Vec<_>>().join(", ")).unwrap_or_default()));
                let cell = |x: Option<(String, String)>| -> Element<'a, Msg> { x.map_or_else(|| Element::from(Space::new().width(Length::Fill)), |(v, who)| column![tx(v, 15.0, 600, ink()), ui::small(who)].spacing(1).width(Length::Fill).into()) };
                column![container(row![tx(label_of(&ev), 15.0, 500, ink()).width(if ctx.phone { 96 } else { 180 }), cell(held("single")), cell(held("average"))].spacing(16).align_y(Alignment::Center)).padding([9, 0]), ui::rule()].into()
            }))
            .into(),
            WcaTab::Competitions => column(v["items"].as_array().cloned().unwrap_or_default().into_iter().map(|c| ui::item(None, s(&c, "name"), Some(format!("{} {} · {} → {}", flag(&s(&c, "country")), s(&c, "city"), s(&c, "start"), s(&c, "end"))), Some(Msg::WcaOpen(format!("wca/competitions/{}", s(&c, "id"))))))).into(),
            WcaTab::People => column(v.as_array().cloned().unwrap_or_default().into_iter().map(|p| person_row(s(&p, "id"), s(&p, "name"), s(&p, "country"), s(&p, "id"), String::new()))).into(),
        };
        ui::scroll(container(container(list).max_width(820)).width(Length::Fill).padding(Padding { right: 12.0, bottom: 20.0, ..Padding::ZERO })).height(Length::Fill).into()
    }

    fn wca_detail<'a>(&'a self, data: Option<&'a Result<Value, String>>) -> (String, Element<'a, Msg>) {
        let s = |x: &Value, k: &str| x.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        match data {
            None => (t("Loading…"), ui::small(String::new()).into()),
            Some(Err(e)) => (t("The WCA cannot be reached."), ui::small(e.clone()).into()),
            Some(Ok(v)) if v.get("records").is_some() => {
                let mut rows = column![row![ui::small(t("Event")).width(Length::Fill), ui::small(t("Single")).width(76), ui::small(t("Average")).width(76)]].spacing(10);
                if let Some(map) = v["records"].as_object() {
                    for ev in qbix_core::puzzles::events().iter().map(|e| e.id.as_str()).chain(["333bf", "333fm", "333mbf"]) {
                        let Some(r) = map.get(ev) else { continue };
                        let best = |k: &str| r.get(k).and_then(|x| x.get("best")).and_then(Value::as_i64).map_or("–".into(), |b| wca_result(ev, k, b));
                        rows = rows.push(row![tx(label_of(ev), 14.0, 500, ink()).width(Length::Fill), tx(best("single"), 14.0, 600, ink()).width(76), tx(best("average"), 14.0, 400, ink3()).width(76)].align_y(Alignment::Center));
                    }
                }
                let medals = &v["medals"];
                let n = |x: &Value, k: &str| x.get(k).and_then(Value::as_i64).unwrap_or(0);
                (s(v, "name"), column![ui::small(format!("{} · {} · {}", s(v, "id"), s(v, "countryName"), tf("{0} competitions", &[&n(v, "competitions")]))), ui::stats(vec![(t("gold"), n(medals, "gold").to_string()), (t("silver"), n(medals, "silver").to_string()), (t("bronze"), n(medals, "bronze").to_string())]), ui::scroll(rows).height(Length::Fill)].spacing(20).height(Length::Fill).into())
            }
            Some(Ok(v)) => {
                let events = v["events"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(label_of).collect::<Vec<_>>().join(", ")).unwrap_or_default();
                (s(v, "name"), column![ui::small(format!("{} · {} → {}", s(v, "city"), s(v, "start"), s(v, "end"))), ui::body(s(v, "venue")), ui::small(s(v, "address")), ui::label(t("Events")), ui::small(events), ui::small(s(v, "url"))].spacing(12).into())
            }
        }
    }
}

/// A WCA result as the WCA writes it (centiseconds; moves for Fewest Moves; cubes for Multi-Blind).
pub fn wca_result(event: &str, kind: &str, value: i64) -> String {
    match value {
        -1 => return "DNF".into(),
        -2 => return "DNS".into(),
        v if v <= 0 => return "–".into(),
        _ => {}
    }
    if event == "333fm" { return if kind == "single" { value.to_string() } else { format!("{:.2}", value as f64 / 100.0) } }
    if event == "333mbf" {
        let missed = value % 100;
        let seconds = (value / 100) % 100_000;
        let solved = 99 - value / 10_000_000 + missed;
        return format!("{solved}/{} {}:{:02}", solved + missed, seconds / 60, seconds % 60);
    }
    fmt_time(Some(value as f64 * 10.0))
}

/// The day's finished times as bars, the bar of `mine` in the accent.
fn histogram<'a>(b: &Board, mine: Option<f64>) -> Element<'a, Msg> {
    let counts = &b.buckets.counts;
    if counts.is_empty() { return ui::small(t("No one yet: be the first.")).into() }
    let most = *counts.iter().max().unwrap_or(&1) as f32;
    let at = mine.map(|m| (((m - b.buckets.from) / b.buckets.width.max(1.0)).floor().max(0.0) as usize).min(counts.len() - 1));
    row(counts.iter().enumerate().map(|(i, c)| {
        let h = 4.0 + 80.0 * *c as f32 / most.max(1.0);
        let colour: Color = if Some(i) == at { acc() } else { mix(track(), ink(), 0.12) };
        column![Space::new().height(Length::Fill), container(Space::new()).width(Length::Fill).height(h).style(move |_| container::Style { background: Some(colour.into()), border: iced::border::rounded(2), ..Default::default() })].width(Length::Fill).height(90).into()
    }))
    .spacing(3)
    .into()
}

