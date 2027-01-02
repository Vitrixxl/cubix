//! The challenges: a race against someone at your level (Duel, live on the app's socket), the tournaments, the
//! scramble of the day everyone solves (Daily), and the WCA's rankings, records, competitions and people.
use crate::ctx::{Ctx, spawn};
use crate::faces::Face;
use crate::icon;
use crate::kit::{self, tx, tx1};
use crate::page::{View, piece};
use crate::block::{self, Block};
use crate::press::{Bit, Look, W, press};
use crate::shell;
use crate::spring::Spring;
use crate::shelf::lines;
use crate::swap;
use crate::task::Task;
use crate::task::keyboard::{self, Key, key::Named};
use crate::theme::*;
use crate::tournaments;
use egui::{Align, Margin, Rect, Ui, pos2, vec2};
use qbix_core::api::ApiError;
use qbix_core::daily::{self, Board, Day};
use qbix_core::time::{Penalty, average_of, effective, fmt_solve, fmt_time};
use qbix_core::timer::{Phase, Stop, Timer};
use qbix_core::{date, t, tf};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tab {
    Duel,
    Tournaments,
    Daily,
    Wca,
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
    /// The chat of a phone, which has it in a sheet.
    ChatOpen(bool),
    DuelPenalty(Penalty),
    /// The scrambles drawn for a race, and which of its games they are for.
    Scrambled(String, i64, Vec<String>),
    // Daily: the event and the day they are of; the first tries the server took, or refused for good.
    Board((String, String), Vec<First>, Result<Board, ApiError>),
    History((String, String), Result<Vec<Day>, ApiError>),
    Wca(crate::wca::Msg),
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

/// The first try of a day, the one that is ranked: kept until the server has it, whatever comes after it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct First {
    user: String,
    event: String,
    day: String,
    ms: u64,
    penalty: Penalty,
}

#[derive(Default)]
struct Race {
    id: String,
    event: String,
    /// Whether its scrambles are drawn here, and the last of its games they were drawn for: a rematch is another.
    host: bool,
    drawn: i64,
    seat: usize,
    players: Vec<String>,
    scrambles: Vec<String>,
    results: [Vec<Option<(f64, Penalty)>>; 2],
    rematch: [bool; 2],
    present: [bool; 2],
    other_phase: String,
    chat: Vec<(usize, String)>,
    /// How many of its lines were seen.
    read: usize,
    /// When it was recorded, once over.
    kept: Option<i64>,
}

impl Race {
    /// How many of its solves a side has made.
    fn made(&self, seat: usize) -> usize { self.results[seat].iter().take_while(|r| r.is_some()).count() }
    /// The solve being raced: the first one that either has still to make. The server takes no other.
    fn round(&self) -> usize { self.made(0).min(self.made(1)) }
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
    chat_open: bool,
    /// What the socket said of the race while a time ran.
    held: Vec<Value>,
    /// The solve just made, until the server has it: its round and its time.
    sent: Option<(usize, Stop)>,
    /// Whose field and tournaments are shown: another account's are read anew.
    account: String,
    // Daily.
    /// The day shown: its scramble, its field, what a try is sent for.
    day: String,
    daily_board: Option<Result<Board, String>>,
    daily_history: Option<Vec<Day>>,
    daily_last: Option<Stop>,
    /// The last try is being placed among the field.
    placing: bool,
    /// When the field was asked for.
    asked: Instant,
    pub wca: crate::wca::Page,
    pub tournaments: tournaments::Page,
    /// The records shown over a phone's duel card while there is no duel yet.
    bests: crate::ctx::Ahead<qbix_core::puzzles::Context, [Option<f64>; 3]>,
    /// The day's scramble, by the day and the event: a whole cube is solved to find it.
    scramble: crate::ctx::Ahead<(String, String), String>,
}

/// The WCA's id of the event chosen (Blindfolded's 333bf for the 3×3's blindfolded mode).
fn wca_event(ctx: &Ctx) -> &'static str { qbix_core::puzzles::event(&Page::event(ctx)).map_or("333", |e| e.id.as_str()) }

pub fn label_of(event: &str) -> String { qbix_core::puzzles::event(event).map_or_else(|| event.to_string(), |e| t(&e.label)) }

impl Page {
    pub fn new() -> Self {
        Self {
            timer: Timer::new(false),
            now: qbix_core::clock::now(),
            menu: Spring::dialog(0.0),
            menu_open: false,
            focus: Spring::smooth(0.0),
            hold: Spring::quick(0.0),
            ready: Spring::quick(0.0),
            duel: Duel::Lobby,
            lobby_count: 0,
            chat: String::new(),
            chat_open: false,
            held: vec![],
            sent: None,
            account: String::new(),
            day: daily::today(),
            daily_board: None,
            daily_history: None,
            daily_last: None,
            placing: false,
            asked: qbix_core::clock::now(),
            wca: crate::wca::Page::new(),
            tournaments: tournaments::Page::new(),
            bests: Default::default(),
            scramble: Default::default(),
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

    /// The races kept on the device, read again only once they changed: pages show them at each frame.
    pub fn records(ctx: &Ctx) -> Rc<Vec<Record>> {
        thread_local!(static READ: RefCell<(String, Rc<Vec<Record>>)> = Default::default());
        let kept = ctx.store.settings.pref("duels").unwrap_or_default();
        READ.with_borrow_mut(|read| {
            if read.0 != kept { *read = (kept.into(), Rc::new(serde_json::from_str(kept).unwrap_or_default())) }
            read.1.clone()
        })
    }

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

    /// The duels' lobby follows how many are there: asked for as it opens, and once the socket is up.
    pub fn watch(&self, ctx: &Ctx) {
        if let (Some(live), true, Tab::Duel, Duel::Lobby) = (&ctx.live, ctx.online, Self::tab(ctx), &self.duel) { live.send("duel", json!({ "type": "watch", "event": Self::event(ctx) })) }
    }

    pub fn enter(&mut self, ctx: &Ctx) -> Task<Msg> {
        let account = ctx.store.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        if self.account != account {
            self.account = account;
            self.forget();
            // A match may be opened from the messages, just before.
            let play = self.tournaments.play.take();
            self.tournaments = tournaments::Page::new();
            self.tournaments.play = play;
        }
        match Self::tab(ctx) {
            Tab::Duel => {
                self.watch(ctx);
                Task::none()
            }
            Tab::Daily => {
                let today = daily::today();
                if self.day != today {
                    self.day = today;
                    self.forget();
                }
                self.load_daily(ctx, None)
            }
            Tab::Wca => self.wca.enter(ctx, wca_event(ctx)).map(Msg::Wca),
            Tab::Tournaments => self.tournaments.refresh(ctx).map(Msg::Tournaments),
        }
    }

    /// What is known of another day, or of another event's.
    fn forget(&mut self) {
        self.daily_board = None;
        self.daily_history = None;
        self.daily_last = None;
        self.placing = false;
    }

    fn firsts(ctx: &Ctx) -> Vec<First> { ctx.store.settings.pref("daily.first").and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default() }

    fn keep_firsts(ctx: &mut Ctx, all: &[First]) {
        ctx.store.settings.set_pref("daily.first", serde_json::to_string(all).unwrap_or_default());
        ctx.changed();
    }

    /// Reads the day's field, with `attempt` placed in it; the first tries not sent yet go before.
    fn load_daily(&mut self, ctx: &Ctx, attempt: Option<Stop>) -> Task<Msg> {
        self.asked = qbix_core::clock::now();
        let key = (Self::daily_event(ctx), self.day.clone());
        let signed = ctx.store.signed_in();
        let user = ctx.store.user.as_ref().filter(|_| signed).map(|u| u.id.clone()).unwrap_or_default();
        let firsts: Vec<First> = Self::firsts(ctx).into_iter().filter(|f| signed && f.user == user).collect();
        let (api, (event, day)) = (ctx.api(), key.clone());
        let board = Task::perform(
            spawn(move || {
                let (mut done, mut ranked) = (vec![], None);
                for f in firsts {
                    let r = api.post::<Board>(&format!("daily/{}", f.event), &json!({ "day": f.day, "timeMs": f.ms, "penalty": f.penalty }));
                    let own = f.event == event && f.day == day;
                    let same = attempt.is_none_or(|s| (s.ms, s.penalty) == (f.ms, f.penalty));
                    if r.as_ref().err().is_none_or(ApiError::refused) { done.push(f) }
                    if own && (same || r.is_err()) { ranked = Some(r) }
                }
                let path = format!("daily/{event}?day={day}");
                let board = ranked.unwrap_or_else(|| match attempt {
                    Some(s) => api.get(&format!("{path}&time={}&penalty={}", s.ms, serde_json::to_value(s.penalty).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default())),
                    None => api.get(&path),
                });
                (done, board)
            }),
            { let key = key.clone(); move |(done, board)| Msg::Board(key, done, board) },
        );
        if !signed || attempt.is_some() { return board }
        let (api, event) = (ctx.api(), key.0.clone());
        Task::batch([board, Task::perform(spawn(move || api.get::<Vec<Day>>(&format!("daily/{event}/history"))), move |r| Msg::History(key, r))])
    }

    /// Whether the day shown is over. Who was scrambling as it ended has five minutes to solve it, and a result stays a minute.
    fn day_over(&self, now_ms: i64) -> bool { !self.timing() && !self.placing && self.now.saturating_duration_since(self.asked).as_secs() >= 60 && self.day < daily::day_of(now_ms - 5 * 60_000) }

    pub fn step(&mut self, dt: f32, now: Instant, ctx: &mut Ctx) -> (bool, Task<Msg>) {
        self.now = now;
        let mut moving = false;
        for s in [&mut self.menu, &mut self.focus, &mut self.hold, &mut self.ready] {
            moving |= s.step(dt);
        }
        let mut task = Task::none();
        if let Some(stop) = self.timer.tick(now) { task = self.stopped(stop, ctx) }
        if !self.timing() && !self.held.is_empty() {
            let told: Vec<Task<Msg>> = std::mem::take(&mut self.held).iter().map(|v| self.told(v, ctx)).collect();
            task = Task::batch(std::iter::once(task).chain(told));
        }
        if Self::tab(ctx) == Tab::Daily && self.day_over(qbix_core::store::now_ms() as i64) { task = Task::batch([task, self.enter(ctx)]) }
        self.follow(ctx);
        (moving || self.timer.needs_ticks() || matches!(self.duel, Duel::Searching { .. }), task)
    }

    pub fn timing(&self) -> bool { matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready) }

    pub fn running(&self) -> bool { self.timer.phase == Phase::Running || self.tournaments.running() }

    /// Whether the field is awaited, but not for long enough to say so.
    fn soon(&self) -> bool { self.daily_board.is_none() && self.now.saturating_duration_since(self.asked).as_secs_f32() < 0.3 }

    /// Whether the page is a timer's pad, with nothing over it: Space is the timer's.
    pub fn pad(&self, ctx: &Ctx) -> bool { (Self::tab(ctx) == Tab::Daily || self.racing()) && !self.menu_open && !self.chat_open }

    pub fn let_go(&mut self, ctx: &Ctx) {
        self.timer.cancel();
        if let Some(p) = &mut self.tournaments.play { p.let_go(ctx) }
    }

    pub fn busy(&self) -> bool { self.timer.needs_ticks() || !self.timing() && !self.held.is_empty() || matches!(self.duel, Duel::Searching { .. }) || self.soon() }

    /// How soon a time that counts changes, when nothing moves.
    pub fn beat(&self) -> Option<std::time::Duration> { self.running().then_some(qbix_core::timer::BEAT) }

    /// Whether the race waits for a solve of one's own: it has its scrambles, both are there and have made the solves
    /// before, and the last one made has been counted.
    fn racing(&self) -> bool { matches!(&self.duel, Duel::Racing(r) if !r.scrambles.is_empty() && r.present[1 - r.seat] && r.made(r.seat) == r.round() && r.round() < 5 && self.sent.is_none_or(|s| s.0 != r.round())) }

    /// The socket is down: an opponent is found and a race goes on only while it is up.
    pub fn down(&mut self, ctx: &mut Ctx) -> Task<Msg> {
        self.tournaments.connection(false, ctx);
        self.live(&json!({ "type": "closed" }), ctx)
    }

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
                    self.sent = Some((r.round(), stop));
                }
                Task::none()
            }
            Tab::Daily => {
                // The first attempt of the day is the ranked one; the others are placed among the field.
                let rank = self.daily_board.as_ref().and_then(|b| b.as_ref().ok()).is_none_or(|b| b.mine.is_none());
                if let Some(user) = ctx.store.user.as_ref().filter(|_| rank && ctx.store.signed_in()).map(|u| u.id.clone()) {
                    let first = First { user, event: Self::daily_event(ctx), day: self.day.clone(), ms: stop.ms, penalty: stop.penalty };
                    let mut all = Self::firsts(ctx);
                    if !all.iter().any(|f| (&f.user, &f.event, &f.day) == (&first.user, &first.event, &first.day)) {
                        all.push(first);
                        Self::keep_firsts(ctx, &all);
                    }
                }
                self.daily_last = Some(stop);
                self.placing = true;
                self.load_daily(ctx, Some(stop))
            }
            _ => Task::none(),
        }
    }

    /// A message of the duel's channel. Nothing moves while a time runs: what comes meanwhile is told once it has stopped.
    pub fn live(&mut self, v: &Value, ctx: &mut Ctx) -> Task<Msg> {
        if self.timing() && matches!(self.duel, Duel::Racing(_)) {
            self.held.push(v.clone());
            return Task::none();
        }
        self.told(v, ctx)
    }

    /// The community's news, while the page is shown: a tournament or one of its matches changed.
    pub fn social(&mut self, v: &Value, ctx: &Ctx) -> Task<Msg> {
        if Self::tab(ctx) != Tab::Tournaments || !matches!(v["type"].as_str(), Some("match" | "tournament")) { return Task::none() }
        self.tournaments.refresh(ctx).map(Msg::Tournaments)
    }

    fn told(&mut self, v: &Value, ctx: &mut Ctx) -> Task<Msg> {
        match v["type"].as_str().unwrap_or("") {
            // One may have given up the search before the server answered.
            "queued" => if !matches!(self.duel, Duel::Lobby) { self.duel = Duel::Searching { since: qbix_core::clock::now(), searching: 0 } },
            "queue" | "waiting" => {
                let n = v["searching"].as_i64().unwrap_or(0);
                match &mut self.duel {
                    Duel::Searching { searching, .. } => *searching = n,
                    _ => self.lobby_count = n,
                }
            }
            "match" if matches!(self.duel, Duel::Lobby) => {}
            "match" => {
                let players = v["players"].as_array().map(|p| p.iter().map(|x| x["name"].as_str().or(x.as_str()).unwrap_or("?").to_string()).collect()).unwrap_or_default();
                let seat = v["seat"].as_u64().unwrap_or(0) as usize;
                self.duel = Duel::Racing(Box::new(Race { seat, players, results: [vec![None; 5], vec![None; 5]], present: [true, true], id: v["race"].as_str().unwrap_or("").into(), event: v["event"].as_str().unwrap_or("333").into(), host: v["host"].as_bool() == Some(true), ..Default::default() }));
                self.timer.reset();
                self.sent = None;
                ctx.toast(t("Opponent found"));
            }
            "state" => {
                if let Duel::Racing(r) = &mut self.duel {
                    r.scrambles = v["scrambles"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default();
                    let theirs = r.made(1 - r.seat);
                    for seat in 0..2 {
                        r.results[seat] = v["results"][seat].as_array().map(|a| a.iter().map(|x| x.as_object().map(|o| (o.get("ms").and_then(Value::as_f64).unwrap_or(0.0), serde_json::from_value(o.get("penalty").cloned().unwrap_or(json!("none"))).unwrap_or_default()))).collect()).unwrap_or_else(|| vec![None; 5]);
                        r.rematch[seat] = v["rematch"][seat].as_bool().unwrap_or(false);
                        r.present[seat] = v["present"][seat].as_bool().unwrap_or(true);
                    }
                    // Their solve is made: they are at rest, though an app may not say so.
                    if r.made(1 - r.seat) != theirs { r.other_phase.clear() }
                    if self.sent.is_some_and(|s| s.0 < r.made(r.seat)) { self.sent = None }
                    if r.results.iter().all(|x| x.iter().all(Option::is_none)) {
                        r.kept = None;
                        self.sent = None;
                        self.timer.reset();
                    }
                    if r.over() {
                        // Again when a penalty changes: the record is the one kept then.
                        let at = *r.kept.get_or_insert_with(|| qbix_core::store::now_ms() as i64);
                        let (mine, theirs) = (r.values(r.seat), r.values(1 - r.seat));
                        let (a, b) = (average_of(&mine), average_of(&theirs));
                        let result = match (a, b) {
                            (Some(x), Some(y)) if x < y => "win",
                            (Some(x), Some(y)) if x > y => "loss",
                            (Some(_), None) => "win",
                            (None, Some(_)) => "loss",
                            _ => "draw",
                        };
                        let rec = Record { at, event: r.event.clone(), opponent: r.players.get(1 - r.seat).cloned().unwrap_or_default(), mine, theirs, result: result.into() };
                        let mut list = Self::records(ctx).to_vec();
                        match list.iter_mut().find(|x| x.at == at) {
                            Some(x) => *x = rec,
                            None => list.insert(0, rec),
                        }
                        list.truncate(200);
                        let list = serde_json::to_string(&list).unwrap_or_default();
                        if ctx.store.settings.pref("duels") != Some(&list) {
                            ctx.store.settings.set_pref("duels", list);
                            ctx.changed();
                        }
                    }
                    let game = v["game"].as_i64().unwrap_or(1);
                    if r.host && r.scrambles.is_empty() && r.drawn != game {
                        r.drawn = game;
                        let (id, event) = (r.id.clone(), r.event.clone());
                        return Task::perform(spawn(move || (0..5).map(|i| qbix_core::scramble(&event, qbix_core::store::now_ms() ^ (i * 7_919))).collect::<Vec<_>>()), move |list| Msg::Scrambled(id, game, list));
                    }
                }
            }
            "timer" => if let Duel::Racing(r) = &mut self.duel { r.other_phase = v["phase"].as_str().unwrap_or("idle").into() },
            "left" => {
                if let Duel::Racing(r) = &mut self.duel { r.present[1 - r.seat] = false }
                ctx.toast(t("Your opponent left the race"));
            }
            "chat" => if let Duel::Racing(r) = &mut self.duel {
                r.chat.push((v["seat"].as_u64().unwrap_or(0) as usize, v["text"].as_str().unwrap_or("").into()));
                if self.chat_open || !ctx.phone { r.read = r.chat.len() }
            },
            // The server has taken it as leaving: a race is over, one being decided or looked for is lost.
            "closed" => match &mut self.duel {
                Duel::Racing(r) if r.over() => r.present = [false; 2],
                Duel::Lobby => {}
                _ => {
                    self.duel = Duel::Lobby;
                    self.timer.reset();
                    ctx.toast(t("Connection lost."));
                }
            },
            _ => {}
        }
        Task::none()
    }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        let now = qbix_core::clock::now();
        self.now = now;
        let mut task = Task::none();
        match msg {
            Msg::Tab(tab) => {
                ctx.store.settings.set_pref("challenges.tab", match tab { Tab::Duel => "duel", Tab::Tournaments => "tournaments", Tab::Daily => "daily", Tab::Wca => "wca" });
                ctx.changed();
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
                self.forget();
                return self.enter(ctx);
            }
            Msg::Press => {
                if Self::tab(ctx) == Tab::Daily || self.racing() { if let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) } }
            }
            Msg::Release => {
                if let Some(stop) = self.timer.release(now) { task = self.stopped(stop, ctx) }
            }
            Msg::FaceOff => {
                let Some(live) = ctx.live.as_ref().filter(|_| ctx.online) else {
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
                self.chat_open = false;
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
            Msg::ChatOpen(open) => {
                self.chat_open = open;
                if let Duel::Racing(r) = &mut self.duel { r.read = r.chat.len() }
            }
            Msg::DuelPenalty(p) => {
                if let (Duel::Racing(r), Some(live)) = (&self.duel, &ctx.live) {
                    let round = r.made(r.seat).saturating_sub(1);
                    if let Some(Some((_, cur))) = r.results[r.seat].get(round) {
                        let p = if *cur == p { Penalty::None } else { p };
                        live.send("duel", json!({ "type": "penalty", "round": round, "penalty": p }));
                    }
                }
            }
            Msg::Scrambled(race, game, list) => if let (Duel::Racing(r), Some(live)) = (&self.duel, &ctx.live) && (&r.id, r.drawn) == (&race, game) { live.send("duel", json!({ "type": "scrambles", "list": list })) },
            Msg::Board(key, done, r) => {
                if !done.is_empty() {
                    let mut all = Self::firsts(ctx);
                    all.retain(|f| !done.contains(f));
                    Self::keep_firsts(ctx, &all);
                }
                if let Ok(b) = &r && b.ranked == Some(true) { ctx.toast(t("Your time is ranked")) }
                // Of the event or the day left since.
                if key != (Self::daily_event(ctx), self.day.clone()) { return Task::none() }
                self.placing = false;
                match r {
                    // The field stays when a try could not be placed in it.
                    Err(e) if matches!(self.daily_board, Some(Ok(_))) => ctx.toast(e.message()),
                    r => self.daily_board = Some(r.map_err(|e| e.message())),
                }
            }
            Msg::History(key, Ok(days)) => if key == (Self::daily_event(ctx), self.day.clone()) { self.daily_history = Some(days) },
            Msg::History(_, Err(_)) => {}
            Msg::Wca(m) => return self.wca.update(m, ctx, wca_event(ctx)).map(Msg::Wca),
            Msg::Tournaments(m) => return self.tournaments.update(m, ctx).map(Msg::Tournaments),
        }
        self.follow(ctx);
        task
    }

    pub fn key(&mut self, event: keyboard::Event, ctx: &mut Ctx) -> Task<Msg> {
        let now = qbix_core::clock::now();
        let mut task = Task::none();
        let timed = Self::tab(ctx) == Tab::Daily || self.racing();
        match event {
            keyboard::Event::KeyPressed { repeat: true, .. } => {}
            keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. } => {
                if self.menu_open { return self.update(Msg::Menu(false), ctx) }
                if self.timer.phase == Phase::Running { if let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) } } else if matches!(self.timer.phase, Phase::Holding | Phase::Ready) { self.timer.cancel() } else if Self::tab(ctx) == Tab::Wca { return self.update(Msg::Wca(crate::wca::Msg::Close), ctx) } else if self.chat_open { self.chat_open = false } else if Self::tab(ctx) == Tab::Duel && matches!(&self.duel, Duel::Racing(r) if r.over()) { return self.update(Msg::Leave, ctx) }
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

    /// How far a phone's daily has gone from its rest to the solve that runs.
    fn gone(&self) -> f32 {
        match self.timer.phase {
            Phase::Running => 1.0,
            Phase::Holding | Phase::Ready => self.timer.held(self.now).max(self.focus.value).clamp(0.0, 1.0),
            _ => self.focus.value.clamp(0.0, 1.0),
        }
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let tab = Self::tab(ctx);
        let a = self.chrome();
        if tab == Tab::Tournaments {
            let mut v = self.tournaments.view(ctx).map(Msg::Tournaments);
            // A match is a page of its own, over the list.
            if v.depth == 0 {
                v.title = t(if ctx.phone { "Tournaments" } else { "Challenges" });
                v.tabs = self.tabs(tab);
                v.faces = Some(Box::new(|| self.faces()));
            }
            return v;
        }
        let mut view = View::new(t("Challenges"), move |ui: &mut Ui, out: &mut Vec<Msg>| match tab {
            Tab::Duel => self.duel_view(ui, ctx, out),
            Tab::Daily => self.daily_view(ui, ctx, out),
            Tab::Wca | Tab::Tournaments => {}
        });
        // The WCA's page: its body and its dialog, the event chosen at the top for its rankings alone.
        if tab == Tab::Wca {
            let w = self.wca.view(ctx, wca_event(ctx)).map(Msg::Wca);
            view.body = w.body;
            view.drawer = w.drawer;
        }
        view.chrome = if ctx.phone && tab == Tab::Daily { (1.0 - 2.0 * self.gone()).max(0.0) } else { a };
        view.tabs = self.tabs(tab);
        if ctx.phone && let Some(t) = view.tabs.iter().find(|t| t.2) { view.title = t.0.clone() }
        view.faces = Some(Box::new(|| self.faces()));
        let event = Self::event(ctx);
        match (tab, &self.duel) {
            // The lobby: one's own side, the other's in the hollow it leaves; the one gives way to the other, then the
            // other to the one, while an opponent is looked for.
            (Tab::Duel, Duel::Lobby | Duel::Searching { .. }) => {
                view.title = t("Duel");
                view.block = if Self::low(ctx) { Block { start: true, ..Block::tall(Self::side(ctx)) } } else { Block { start: true, hill: (Self::side(ctx) - Self::shore(ctx), self.border(ctx)), ..Block::tall(Self::shore(ctx)) } };
            }
            // A duel being played has its score in its own two halves.
            (Tab::Duel, Duel::Racing(r)) => {
                view.title = if r.over() { t("Finished") } else { tf("Solve {0} of 5", &[&(r.round() + 1).min(5)]) };
                view.block = Block::none();
                // It is a step deeper than the lobby, which is left by ending it.
                view.depth = 1;
                view.tabs.clear();
                let (title, unread) = (view.title.clone(), r.chat.len() - r.read);
                view.lead = Some(piece(move |ui: &mut Ui, out: &mut Vec<Msg>| {
                    ui.multiply_opacity(a);
                    let phone = kit::phone();
                    let (title, k) = swap::said(ui, "race-title", title);
                    tx1(ui, title, if phone { 24.0 } else { 28.0 }, 600, fade(ink(), k));
                    if !phone { return }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let mut bits = vec![Bit::Icon(icon::CHAT, 19.0, ink())];
                        if unread > 0 { bits.push(Bit::Text(unread.to_string(), 14.0, 700, ink())) }
                        if press(if unread > 0 { Look::Tonal } else { Look::Soft }, bits).padding(12.0, 0.0).id("race-chat").show(ui).clicked() { out.push(Msg::ChatOpen(true)) }
                    });
                }));
                if ctx.phone { view.drawer = Some(crate::page::Drawer { wide: false, open: self.chat_open, key: "race-chat".into(), title: t("Chat"), sub: None, back: None, from: None, close: Msg::ChatOpen(false), body: piece(move |ui: &mut Ui, out: &mut Vec<Msg>| self.chat_view(ui, r, out)) }) }
            }
            (Tab::Daily, _) => {
                if ctx.phone { view.title = String::new() }
                view.block = self.daily_block(ctx);
            }
            _ => {}
        }
        // While an opponent is looked for, the event stays said but is not to be changed.
        let searching = tab == Tab::Duel && matches!(self.duel, Duel::Searching { .. });
        let can_pick = (!matches!(self.duel, Duel::Racing(_)) || tab != Tab::Duel) && (tab != Tab::Wca || ctx.store.settings.pref("wca.tab").is_none_or(|t| t == "rankings"));
        if can_pick {
            let label = if tab == Tab::Daily { label_of(&Self::daily_event(ctx)) } else { label_of(&event) };
            let open = self.menu_open;
            // A phone's duel has it beside its button.
            if ctx.phone && tab != Tab::Duel { view.more = Some((t("Event"), label, Msg::Menu(true))) } else if !ctx.phone { view.tools.push(piece(move |ui, out| {
                let k = kit::glide(ui.ctx(), egui::Id::unique("pick-event"), 1.0, Some(if searching { 0.4 } else { 1.0 }), Spring::smooth).clamp(0.0, 1.0);
                if crate::picker::button(ui, label, open, a * k) && !searching { out.push(Msg::Menu(!open)) }
            })) }
        }
        if self.menu.value > 0.002 {
            let events: Vec<&qbix_core::puzzles::Event> = qbix_core::puzzles::events().iter().filter(|e| !e.puzzle.starts_with('r') && (tab != Tab::Daily || e.solve_mode == "standard") && (tab != Tab::Duel || !qbix_core::puzzles::attempt_mode(&e.solve_mode))).collect();
            let (m, phone) = (self.menu.value, ctx.phone);
            let right = if phone { 20.0 } else { 40.0 };
            view.overlay = Some(piece(move |ui, out| {
                shell::popover(ui, phone, m, Msg::Menu(false), 76.0, right, out, |ui, out| {
                    let w = if phone { (ui.available_width() - 22.0) / 2.0 } else { 210.0 };
                    egui::Frame::new().inner_margin(8).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 10.0;
                        kit::label(ui, t("Event"));
                        let per = events.len().div_ceil(2);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for half in [&events[..per], &events[per..]] {
                                ui.allocate_ui(vec2(w, 0.0), |ui| {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        for e in half {
                                            let on = e.id == event;
                                            if press(Look::Tab { on }, vec![Bit::Text(t(&e.label), 14.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), Bit::Fill]).width(W::Fixed(w)).height(36.0).padding(10.0, 0.0).show(ui).clicked() { out.push(Msg::Event(e.id.clone())) }
                                        }
                                    });
                                });
                            }
                        });
                    });
                })
            }));
        }
        if self.timer.phase == Phase::Running { view.overlay = Some(whole_pad(Msg::Press)) }
        view
    }

    /// What a phone's menu shows of each.
    fn faces(&self) -> Vec<Face> { vec![Face::Race, Face::Bracket, Face::Date(self.day.rsplit('-').next().and_then(|d| d.parse().ok()).unwrap_or(1)), Face::Podium] }

    fn tabs(&self, tab: Tab) -> Vec<(String, Msg, bool)> { [(Tab::Duel, "Duel"), (Tab::Tournaments, "Tournaments"), (Tab::Daily, "Daily"), (Tab::Wca, "WCA")].into_iter().map(|(k, n)| (t(n), Msg::Tab(k), k == tab)).collect() }

    fn duel_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        match &self.duel {
            Duel::Lobby => self.lobby_view(ui, ctx, None, out),
            Duel::Searching { since, searching } => self.lobby_view(ui, ctx, Some((*since, *searching)), out),
            Duel::Racing(r) => self.race_view(ui, r, out),
        }
    }

    /// The lobby; `search` is since when an opponent is looked for, and how many others look for one.
    fn lobby_view(&self, ui: &mut Ui, ctx: &Ctx, search: Option<(Instant, i64)>, out: &mut Vec<Msg>) {
        let records = Self::records(ctx);
        let (w, l) = (records.iter().filter(|r| r.result == "win").count(), records.iter().filter(|r| r.result == "loss").count());
        let phone = ctx.phone;
        // Who is there, or how the search goes; on a phone its button lies on the page's colour.
        let find = |ui: &mut Ui, out: &mut Vec<Msg>| {
            // What is played is chosen beside it, until an opponent is looked for.
            if phone && search.is_none() {
                let (pressed, rest) = crate::picker::before(ui, label_of(&Self::event(ctx)), self.menu_open);
                if pressed { out.push(Msg::Menu(!self.menu_open)) }
                if kit::button(Look::Primary, None, t("Find an opponent"), false).id("find-one").show_at(ui, rest).clicked() { out.push(Msg::FaceOff) }
                return;
            }
            let (look, name, m) = if search.is_some() { (Look::Soft, t("Cancel"), Msg::Leave) } else { (Look::Primary, t("Find an opponent"), Msg::FaceOff) };
            let b = swap::button(ui, "find", look, name, &[], false).width(if phone { W::Fill } else { W::Fixed(340.0) }).height(ui.available_height().min(54.0));
            if b.show(ui).clicked() { out.push(m) }
        };
        let card = |ui: &mut Ui| swap::fold(ui, "lobby", search.is_some(), |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;
            ui.set_max_width(ui.available_width().min(460.0));
            if let Some((since, searching)) = search {
                let gone = (self.now - since).as_secs();
                tx(ui, t("Looking for an opponent…"), 20.0, 600, ink());
                kit::small(ui, format!("{}:{:02} · {}", gone / 60, gone % 60, qbix_core::i18n::plural(searching as usize, "{0} other cuber searching", "{0} other cubers searching")));
            } else {
                let (now, k) = swap::said(ui, "lobby-count", if !ctx.online { t("Connecting…") } else if self.lobby_count > 0 { qbix_core::i18n::plural(self.lobby_count as usize, "{0} cuber searching", "{0} cubers searching") } else { t("Finds an opponent in a few seconds") });
                tx(ui, now, if phone { 16.0 } else { 18.0 }, 500, fade(ink2(), k));
            }
        });
        let past = |ui: &mut Ui| {
            let mut aside = |ui: &mut Ui| kit::aside(ui, format!("{w} {} · {l} {}", t("won"), t("lost")));
            kit::sec(ui, t("Duel history"), Some(&mut aside), |ui| {
                if records.is_empty() {
                    kit::small(ui, t("Your duels will be listed here."));
                    return;
                }
                kit::rows(ui, |ui| {
                    for r in records.iter().take(30) {
                        let (word, colour) = match r.result.as_str() {
                            "win" => (t("Won"), ok()),
                            "loss" => (t("Lost"), bad()),
                            _ => (t("Draw"), ink3()),
                        };
                        let who = r.opponent.clone();
                        kit::line(r.opponent.clone()).lead(move |ui| { kit::avatar(ui, &who, 36.0); }).sub(format!("{} · {} vs {}", date::short(r.at), fmt_time(average_of(&r.mine)), fmt_time(average_of(&r.theirs)))).right(move |ui| { tx1(ui, word, 14.0, 700, colour); }).show(ui);
                    }
                });
            });
        };
        let c = qbix_core::puzzles::event(&Self::event(ctx)).map_or_else(|| ctx.store.settings.context.clone(), |e| qbix_core::puzzles::Context::new(&e.puzzle, &e.solve_mode, "normal"));
        let room = kit::rest(ui);
        let edge = room.bottom() - Self::side(ctx);
        // Whoever the other will be has the room the duels played leave.
        let alone = records.is_empty() && (!phone || edge - room.top() > 290.0);
        let mut there = Rect::NOTHING;
        if !Self::low(ctx) {
            Self::my_side(ui, ctx, edge);
            there = self.other_side(ui, ctx, room.bottom(), alone);
            let size = if phone { there.height().min(there.width() * 1.5) * 0.62 } else if alone { there.height() * 0.46 } else { (Self::side(ctx) - Self::shore(ctx)) * 0.72 };
            let at = if phone || alone { there.center() } else { pos2(there.right() - 90.0, room.bottom() - Self::shore(ctx) - 24.0 - (Self::side(ctx) - Self::shore(ctx)) / 2.0) };
            crate::press::label_at(&block::painter(ui), at, egui::Align2::CENTER_CENTER, "?", size.min(300.0), 700, shade_of(1.0));
        }
        let over = Rect::from_min_max(room.min, pos2(room.right(), edge - if !phone { 24.0 } else if alone { 116.0 } else { 12.0 }));
        // Without a duel yet, the event's records say what one comes with, where they fit whole.
        let bests = |ui: &mut Ui| if over.bottom() - ui.cursor().top() > 98.0 { crate::profile::records(ui, &c, self.bests.get(ctx, c.clone(), { let c = c.clone(); move |s| crate::profile::bests(s, &c) }).map_or([None; 3], |b| *b)) };
        if phone {
            kit::place(ui, over, Align::Min, |ui| kit::scroll(ui, "duels", |ui| {
                ui.spacing_mut().item_spacing.y = 22.0;
                kit::column(ui, 0.0, card);
                if records.is_empty() { bests(ui) } else { past(ui) }
            }));
        } else {
            // Who is there, then what one comes with; the duels played on the other's side.
            let beside = if Self::low(ctx) { room.right() - 440.0 } else { there.left() + 32.0 };
            kit::place(ui, Rect::from_min_max(over.min, pos2(beside - 72.0, over.bottom())), Align::Min, |ui| {
                ui.spacing_mut().item_spacing.y = 32.0;
                ui.add_space(4.0);
                kit::column(ui, 0.0, card);
                ui.allocate_ui(vec2(ui.available_width().min(560.0), 0.0), bests);
            });
            if !records.is_empty() { on_tone(if Self::low(ctx) { 3 } else { 2 }, || kit::place(ui, Rect::from_min_max(pos2(beside, over.top() + 14.0), over.max), Align::Min, |ui| kit::scroll(ui, "duels", past))); }
        }
        block::start(ui, |ui| {
            let row = ui.max_rect();
            find(ui, out);
            // A low window has the level beside the button, on the colour that is there anyway.
            if !Self::low(ctx) { return }
            let (x, level) = (row.left() + 368.0, fmt_time(Self::level(ctx)));
            kit::digits(ui, pos2(x, row.center().y), &level, 48.0, false, ink);
            crate::press::label_at(ui.painter(), pos2(x + kit::digits_width(ui, &level, 48.0, false) + 14.0, row.center().y + 17.0), egui::Align2::LEFT_BOTTOM, t("your level"), 15.0, 500, ink3());
        });
    }

    fn race_view(&self, ui: &mut Ui, r: &Race, out: &mut Vec<Msg>) {
        let (me, made, over) = (r.seat, r.made(r.seat), r.over());
        let other = r.players.get(1 - me).cloned().unwrap_or_default();
        // A solve is won by the lower time; a DNF loses to any time.
        let won = |seat: usize, i: usize| {
            let (x, y) = (r.values(seat).get(i).copied().flatten(), r.values(1 - seat).get(i).copied().flatten());
            let both = r.results[0].get(i).copied().flatten().is_some() && r.results[1].get(i).copied().flatten().is_some();
            both && match (x, y) {
                (Some(x), Some(y)) => x < y,
                (Some(_), None) => true,
                _ => false,
            }
        };
        let ao5 = |seat: usize| average_of(&r.values(seat)).filter(|_| r.values(seat).len() == 5);
        let state = match r.other_phase.as_str() {
            _ if !r.present[1 - me] => t("Away"),
            "running" => t("solving"),
            "holding" | "ready" => t("about to start"),
            _ => String::new(),
        };
        let sides = [me, 1 - me].map(|seat| {
            let name = if seat == me { t("You") } else { other.clone() };
            (name, if seat == me { String::new() } else { state.clone() }, (0..5).filter(|&k| won(seat, k)).count(), (0..5).map(|i| (r.results[seat].get(i).copied().flatten().map_or("–".to_string(), |(ms, p)| fmt_solve(ms as u64, p)), won(seat, i))).collect())
        });
        race(
            ui,
            out,
            |ui, small| score(ui, "duel", sides, small),
            |ui, out| swap::swap(ui, "race-stage", over, Some(vec2(1.0, 0.0)), |ui| {
                if over {
                    let (x, y) = (ao5(me), ao5(1 - me));
                    let (verdict, colour) = match (x, y) {
                        (Some(x), Some(y)) if x < y => (t("You won"), ok()),
                        (Some(x), Some(y)) if x > y => (t("You lost"), bad()),
                        (Some(_), None) => (t("You won"), ok()),
                        (None, Some(_)) => (t("You lost"), bad()),
                        _ => (t("Draw"), ink()),
                    };
                    let here = r.present[1 - me];
                    ending(ui, "race-over", verdict, colour, format!("Ao5 {} vs {}", fmt_time(x), fmt_time(y)), if !here { t("Your opponent left the race") } else if r.rematch[1 - me] { t("Your opponent asks for a rematch") } else { String::new() }, |ui| {
                        if kit::button(Look::Soft, None, t("Back to the lobby"), false).show(ui).clicked() { out.push(Msg::Leave) }
                        if swap::button(ui, "rematch", Look::Primary, if r.rematch[me] { t("Waiting…") } else { t("Rematch") }, &[t("Waiting…"), t("Rematch")], false).enabled(!r.rematch[me] && here).show(ui).clicked() { out.push(Msg::Rematch) }
                    });
                    return;
                }
                let last = r.results[me].get(made.wrapping_sub(1)).copied().flatten();
                // The solve just made is shown before the server has counted it.
                let shown = self.sent.filter(|s| s.0 == made).map(|s| fmt_solve(s.1.ms, s.1.penalty)).or(last.map(|(ms, p)| fmt_solve(ms as u64, p)));
                let fixable = last.filter(|_| !self.timing() && self.sent.is_none());
                let mut fixed = vec![];
                let (here, ahead) = (r.present[1 - me], made > r.round());
                let scramble = if !here && !self.timing() { t("Your opponent left the race") } else if ahead { tf("{0} is still solving…", &[&other]) } else { r.scrambles.get(made).cloned().unwrap_or_else(|| t("Waiting for the scrambles…")) };
                let pressed = stage(ui, "race-pad", Stage { scramble, all: &r.scrambles, time: self.time_shown(shown), running: self.timing(), colour: time_colour(&self.focus, &self.hold, &self.ready), hint: if ahead || !here || r.scrambles.is_empty() { String::new() } else { kit::pad_hint(ui, self.timer.phase) } }, self.chrome(), |ui| {
                    for (label, p) in [("+2", Penalty::Plus2), ("DNF", Penalty::Dnf)] {
                        let on = fixable.is_some_and(|l| l.1 == p);
                        if press(if on { Look::Tonal } else { Look::Soft }, vec![Bit::Text(label.into(), 13.0, 600, if on { acc_ink() } else { ink() })]).height(fix_height()).padding(12.0, 0.0).enabled(fixable.is_some()).id(("race-fix", label)).show(ui).clicked() { fixed.push(Msg::DuelPenalty(p)) }
                    }
                    if kit::button(if here { Look::Danger } else { Look::Soft }, None, if here { t("Forfeit") } else { t("Back to the lobby") }, true).height(fix_height()).show(ui).clicked() { fixed.push(Msg::Leave) }
                });
                pad_presses(pressed, fixed, Msg::Press, Msg::Release, out);
            }),
            |ui, out| self.chat_view(ui, r, out),
        );
    }

    fn time_shown(&self, rest: Option<String>) -> String { if self.timing() { fmt_time(Some(self.timer.elapsed(self.now) as f64)) } else { rest.unwrap_or_else(|| "0.00".into()) } }

    /// What the two say to each other during a race.
    fn chat_view(&self, ui: &mut Ui, r: &Race, out: &mut Vec<Msg>) {
        ui.spacing_mut().item_spacing.y = 8.0;
        if !kit::phone() { kit::label(ui, t("Chat")); }
        kit::with_foot(ui, "race-chat", 12.0, out, |ui, out| crate::social::message_field(ui, self.chat.clone(), Msg::Chat, Msg::SendChat, out), |ui, _| {
            kit::scroll_of(ui, "race-chat", true, |ui| {
                let from = r.chat.len().saturating_sub(40);
                let keys: Vec<usize> = (from..r.chat.len()).collect();
                let wide = (ui.available_width() * 0.8).min(300.0);
                lines(ui, "race-chat", 6.0, &keys, |ui, i| { crate::social::bubble(ui, keys[i] as u64, r.chat[from + i].0 == r.seat, wide, None, r.chat[from + i].1.clone(), false); });
            });
        });
    }

    /// Whether the window is so low that a page keeps to what it is for.
    fn low(ctx: &Ctx) -> bool { !ctx.phone && ctx.height < 540.0 }

    /// How high one's side of a duel stands over the controls.
    fn side(ctx: &Ctx) -> f32 { if Self::low(ctx) { 40.0 } else { Self::level_size(ctx) * 0.74 + if ctx.phone { 116.0 } else { 160.0 } } }

    /// How high the colour stands past one's side, where the other's comes down.
    fn shore(ctx: &Ctx) -> f32 { Self::side(ctx) * 0.36 }

    /// How far across the window one's side goes: to and fro while an opponent is looked for.
    fn border(&self, ctx: &Ctx) -> f32 {
        let by = if let Duel::Searching { since, .. } = &self.duel { ((self.now - *since).as_secs_f32() * 1.9).sin() * 0.03 } else { 0.0 };
        by + if ctx.phone { 0.72 } else { 0.5 }
    }

    /// How large one's level is written there: whole on one's side.
    fn level_size(ctx: &Ctx) -> f32 {
        let (size, side) = if ctx.phone { ((ctx.height * 0.125).clamp(70.0, 110.0), ctx.width * 0.69 - 32.0) } else { ((ctx.height * 0.2).clamp(72.0, 190.0), ctx.width * 0.47 - 80.0) };
        let wide: f32 = fmt_time(Self::level(ctx)).chars().map(|c| if c.is_ascii_digit() { 0.54 } else { 0.26 }).sum();
        size.min(side / wide)
    }

    /// The other's side of the lobby, whoever that will be: what one's own leaves of the window, against its right. On the
    /// desktop it goes up to the top, narrower over one's own. Answers the room in it.
    fn other_side(&self, ui: &Ui, ctx: &Ctx, floor: f32, up: bool) -> Rect {
        let window = ui.ctx().viewport_rect();
        let gap = if ctx.phone { 12.0 } else { 24.0 };
        let (low, high) = (floor - Self::shore(ctx) - gap, floor - Self::side(ctx) - gap);
        let (p, r, c) = (block::painter(ui), crate::shape::soft(), shade_of(TONES[2]));
        let from = window.left() + window.width() * self.border(ctx) + gap;
        let top = if ctx.phone { if up { high - 96.0 } else { high + gap } } else { high };
        // It floats, as one's own does.
        let (side, off) = (window.right() - block::float(), block::float());
        let body = Rect::from_min_max(pos2(from, top), pos2(side, low));
        let q = r.min(body.height() / 2.0) as u8;
        p.rect_filled(body, egui::CornerRadius { nw: q, sw: q, ne: if ctx.phone { q } else { 0 }, se: q }, c);
        if ctx.phone { return body }
        // Its way up, narrower: hollow where it widens.
        let up = Rect::from_min_max(pos2(from + (side - from) * 0.31, window.top() + off), pos2(side, top + r + 1.0));
        p.rect_filled(up, egui::CornerRadius { sw: 0, se: 0, ne: r as u8, nw: r as u8 }, c);
        crate::shape::fillet(&p, pos2(up.left(), top), r, vec2(-1.0, -1.0), c);
        Rect::from_min_max(up.min, body.max)
    }

    /// One's own side in the lobby: one's level, large.
    fn my_side(ui: &Ui, ctx: &Ctx, edge: f32) {
        let (x, level, size) = (ui.max_rect().left(), Self::level(ctx), Self::level_size(ctx));
        on_block_if(true, || {
            let at = |y: f32, s: String, z: f32, w: u16, c: Color| { crate::press::label_at(ui.painter(), pos2(x, y), egui::Align2::LEFT_TOP, s, z, w, c); };
            at(edge + 26.0, t("You"), 18.0, 600, ink());
            kit::digits_on(ui, pos2(x, edge + 62.0 + size * 0.37), &fmt_time(level), size, ink());
            at(edge + 72.0 + size * 0.74, if level.is_some() { t("your level") } else { t("Five solves make your level.") }, 16.0, 500, ink3());
        });
    }

    /// The day's own time, as large as the timer's.
    fn daily_rest(ctx: &Ctx) -> (f32, f32) {
        if !ctx.phone { let big = (ctx.height * 0.26).clamp(72.0, 260.0); return (big, big * 0.74 + if Self::low(ctx) { 70.0 } else { 100.0 }) }
        let big = (ctx.height * 0.16).clamp(84.0, 136.0);
        (big, big * 0.74 + 206.0)
    }

    /// The colour under the daily: emptied by the hold, back once the solve is over.
    fn daily_block(&self, ctx: &Ctx) -> Block {
        let tall = Block::tall(Self::daily_rest(ctx).1);
        let live = |share: f32| Block { live: Some(share), ..tall };
        // A phone's dock stays where it is, and goes out once what lies on it has.
        if ctx.phone {
            let gone = self.gone();
            return if gone > 0.0 { Block { live: Some(1.0), seen: block::going(2.0 * gone - 1.0), ..tall } } else { tall };
        }
        match self.timer.phase {
            Phase::Idle | Phase::Stopped | Phase::Inspecting => tall,
            Phase::Running => live(0.0),
            _ => live(1.0 - self.timer.held(self.now)),
        }
    }

    /// The daily, laid out as the timer: the day's scramble; its field as steps on the colour's edge, one's
    /// own the full colour; one's time and place on it, then the days before.
    fn daily_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (day, phone, low) = (self.day.clone(), ctx.phone, Self::low(ctx));
        let key = (day.clone(), Self::daily_event(ctx));
        let scramble = self.scramble.get(ctx, key.clone(), move |_| daily::scramble(&key.0, &key.1));
        // The first one comes a few frames after the page.
        let there = kit::glide(ui.ctx(), egui::Id::unique("daily-scramble"), 0.0, Some(scramble.is_some() as u8 as f32), Spring::smooth).clamp(0.0, 1.0);
        let scramble = scramble.map(|s| s.to_string()).unwrap_or_default();
        let a = if phone { (1.0 - 2.0 * self.gone()).max(0.0) } else { self.chrome() };
        let room = kit::rest(ui);
        let (began, ended) = kit::hold(ui, room, "daily-pad");
        if began { out.push(Msg::Press) }
        if ended { out.push(Msg::Release) }
        let (big, high) = Self::daily_rest(ctx);
        let edge = room.bottom() - high;
        let ((), used) = kit::place(ui, Rect::from_min_max(room.min, pos2(room.right(), edge)), Align::Min, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.add_space(if phone { 14.0 } else if low { 0.0 } else { 6.0 });
            tx(ui, tf("{0} · same scramble for everyone", &[&date::short_of(&day)]), 15.0, 500, fade(acc_ink(), a));
            // A long one is written smaller, so that it stays over the colour.
            let left = edge - ui.cursor().top() - 8.0;
            let first = match (phone, scramble.len() > 180) { (true, true) => 14.5, (true, false) => 20.0, (false, true) => 18.0, _ => 26.0 };
            let lay = |size: f32| {
                let mut job = egui::text::LayoutJob::simple(scramble.replace(' ', "\u{2002}"), egui::FontId::new(size, crate::theme::text(500)), fade(ink2(), a * there).into(), ui.available_width());
                for section in &mut job.sections { section.format.line_height = Some(size * if low { 1.3 } else { 1.5 }) }
                ui.fonts_mut(|f| f.layout_job(job))
            };
            let g = [first, 20.0, 17.0, 14.5, 12.5, 11.0].into_iter().filter(|s| *s <= first).map(lay).find(|g| g.size().y <= left).unwrap_or_else(|| lay(11.0));
            ui.add(egui::Label::new(g).selectable(false));
        });
        let board = self.daily_board.as_ref();
        // The try just made, then the one that is ranked.
        let place = board.and_then(|b| b.as_ref().ok()).filter(|_| !self.placing).and_then(|b| {
            let (new, ranked) = (b.placed.as_ref().filter(|_| self.daily_last.is_some()), b.mine.as_ref());
            Some((new.or(ranked).or(b.placed.as_ref())?, b, new.is_some() && ranked.is_some() && b.ranked != Some(true)))
        });
        // The field, standing on the edge.
        if a > 0.02 {
            let steps = edge - (room.top() + used.y + 24.0);
            let mine = place.and_then(|(p, ..)| effective(p.time_ms as u64, p.penalty));
            field_steps(ui, board.and_then(|b| b.as_ref().ok()).filter(|_| steps > 70.0), mine, steps, a)
        }
        let running = self.timing();
        let digits = self.time_shown(place.map(|(p, ..)| fmt_solve(p.time_ms as u64, p.penalty)).or(self.daily_last.map(|s| fmt_solve(s.ms, s.penalty))));
        // The days before have their side of a wide window.
        let beside = (room.width() * 0.4).min(460.0);
        let wide = if phone || running { room.width() } else { room.width() - beside - 32.0 };
        let size = big.min(100.0 * wide / kit::digits_width(ui, &digits, 100.0, running).max(1.0));
        let y = edge + if low { 14.0 } else { 26.0 } + big * 0.37;
        if !running { kit::digits_ready(ui, [big, size]) }
        kit::digits(ui, pos2(room.left(), y), &digits, size, running, || mix(mix(ink(), bad(), self.hold.value), ok(), self.ready.value));
        let said = match (board, place) {
            _ if running => kit::pad_hint(ui, self.timer.phase),
            _ if self.soon() || self.placing => String::new(),
            (None, _) => t("Loading the day's field…"),
            (Some(Err(e)), _) => e.clone(),
            (_, Some((p, b, unranked))) => format!("#{} / {} · {:.0}% {}{}", p.rank, b.total.max(p.rank), p.beats, t("of the field beaten"), if unranked { format!(" · {}", t("Not ranked")) } else { String::new() }),
            _ if ctx.store.signed_in() => t("Only your first try counts."),
            _ => t("Sign in to be ranked; your attempts are placed among the field."),
        };
        let (said, k) = swap::said(ui, "daily-said", said);
        let y = y + big * 0.37 + if low { 6.0 } else { 12.0 };
        block::over(y + 10.0, || {
            let g = crate::press::galley(ui, said, if phone { 16.0 } else { 18.0 }, 500, fade(if place.is_some() { ink() } else { ink3() }, k), if phone { room.width() } else { wide });
            ui.painter().galley(pos2(room.left(), y), g, egui::Color32::WHITE);
        });
        if a < 0.02 { return }
        // The days before: three under it on a phone, a line each beside it on the desktop. They come once they are known.
        let known = self.daily_history.is_some() || !ctx.store.signed_in();
        let a = a * kit::glide(ui.ctx(), egui::Id::unique("daily-past"), known as u8 as f32, Some(known as u8 as f32), Spring::smooth).clamp(0.0, 1.0);
        let past = self.daily_history.iter().flatten().filter(|d| d.day != day).map(|d| (format!("{} · #{}", date::short_of(&d.day), d.rank), fmt_solve(d.time_ms as u64, d.penalty)));
        if phone {
            let foot = Rect::from_min_max(pos2(room.left(), room.bottom() - 92.0), room.max);
            block::over(foot.center().y, || kit::place(ui, foot, Align::Min, |ui| {
                ui.multiply_opacity(a);
                let past: Vec<(String, String)> = past.take(3).collect();
                if past.is_empty() { tx(ui, kit::pad_hint(ui, self.timer.phase), 15.0, 500, ink3()); } else { kit::stats(ui, past) }
            }));
            return;
        }
        let h = 40.0;
        let past: Vec<(String, String)> = past.take((((high - 52.0) / h).max(0.0) as usize).min(7)).collect();
        block::over(edge + 40.0, || {
            let p = ui.painter();
            let x = egui::Rangef::new(room.right() - beside, room.right());
            if past.is_empty() {
                crate::press::label_at(p, pos2(x.max, edge + 34.0), egui::Align2::RIGHT_TOP, kit::pad_hint(ui, self.timer.phase), 16.0, 500, fade(ink3(), a));
                return;
            }
            crate::press::label_at(p, pos2(x.min, edge + 24.0), egui::Align2::LEFT_TOP, t("Previous days"), 15.0, 600, fade(ink3(), a));
            for (i, (day, time)) in past.into_iter().enumerate() {
                let y = edge + 52.0 + h * i as f32;
                p.hline(x, y, egui::Stroke::new(1.0, fade(line2(), a)));
                crate::press::label_at(p, pos2(x.min, y + h / 2.0), egui::Align2::LEFT_CENTER, day, 17.0, 500, fade(ink3(), a));
                crate::press::label_at(p, pos2(x.max, y + h / 2.0), egui::Align2::RIGHT_CENTER, time, 23.0, 600, fade(ink(), a));
            }
        });
    }
}

/// The page of a race, in the window without a scroll: the score, the stage in all the room under it; what else there is
/// to read beside them on the desktop. In a low window the score goes to the side, the stage keeps the height.
pub fn race<S: ?Sized>(ui: &mut Ui, state: &mut S, score: impl FnOnce(&mut Ui, bool), stage: impl FnOnce(&mut Ui, &mut S), side: impl FnOnce(&mut Ui, &mut S)) {
    let room = kit::rest(ui);
    let gap = if kit::phone() { 16.0 } else { 20.0 };
    let room = Rect::from_min_max(room.min, pos2(room.right(), room.bottom() - if kit::phone() { 4.0 } else { 0.0 }));
    let low = !kit::phone() && room.height() < 420.0;
    let main = if kit::phone() { room } else { Rect::from_min_max(room.min, pos2(room.right() - if low { room.width() * 0.4 } else { (room.width() * 0.3).clamp(280.0, 460.0) } - 32.0, room.bottom())) };
    let aside = Rect::from_min_max(pos2(main.right() + 32.0, room.top()), room.max);
    let ((), used) = kit::place(ui, if low { aside } else { main }, Align::Min, |ui| score(ui, room.height() < 620.0));
    let (left, beside) = if low { (main, Rect::from_min_max(pos2(aside.left(), aside.top() + used.y + gap), aside.max)) } else { (Rect::from_min_max(pos2(main.left(), main.top() + used.y + gap), main.max), aside) };
    kit::place(ui, left, Align::Min, |ui| {
        // What takes its place slides within it, clear of what is beside.
        if !kit::phone() { ui.shrink_clip_rect(left) }
        stage(ui, state)
    });
    // The words of a chat need some height.
    if !kit::phone() && beside.height() > 120.0 { kit::place(ui, beside, Align::Min, |ui| side(ui, state)); }
}

/// What a race's stage shows.
pub struct Stage<'a> {
    pub scramble: String,
    /// The scrambles it will show, each in the room of the longest: the time stays in its place from one to the next.
    pub all: &'a [String],
    pub time: String,
    pub running: bool,
    pub colour: Color,
    pub hint: String,
}


/// How tall the small buttons of a stage are: a finger's where it is touched.
pub fn fix_height() -> f32 { if kit::phone() || crate::system::android() { 40.0 } else { 32.0 } }

pub fn time_colour(focus: &Spring, hold: &Spring, ready: &Spring) -> Color {
    let base = if is_dark() { mix(ink(), acc(), focus.value) } else { ink() };
    mix(mix(base, bad(), hold.value), ok(), ready.value)
}

/// The card a race's solve is timed on, all of it the pad, as tall as the room left: whether it was pressed, or let go.
pub fn stage(ui: &mut Ui, id: &str, s: Stage, a: f32, fixes: impl FnOnce(&mut Ui)) -> (bool, bool) {
    let tall = ui.available_height();
    let edge = if tall < 300.0 { 14.0 } else { 24.0 };
    kit::pad_card(ui, id, Margin::symmetric(16, edge as i8), |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), (tall - 2.0 * edge).max(180.0)), egui::Sense::hover());
        let gap = if tall < 340.0 { 8.0 } else { 16.0 };
        let big = (rect.height() * 0.3).clamp(52.0, 200.0).min(rect.width() * 0.24);
        // Under the scramble: the time, what to do, the buttons.
        let under = big * 0.86 + 18.0 + fix_height() + 3.0 * gap;
        let lay = |text: &str, size: f32| {
            let mut job = egui::text::LayoutJob::simple(text.replace(' ', "\u{2004}"), egui::FontId::new(size, crate::theme::text(600)), fade(ink(), a.max(0.3)).into(), rect.width());
            job.halign = Align::Center;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let tallest = |size: f32| s.all.iter().map(|x| lay(x, size).size().y).fold(lay(&s.scramble, size).size().y, f32::max);
        let most = if rect.height() > 460.0 { 26.0 } else if rect.height() > 340.0 { 20.0 } else { 16.0 };
        let size = [most, 20.0, 16.0, 14.0, 12.0, 10.5].into_iter().filter(|x| *x <= most).find(|x| tallest(*x) <= rect.height() - under).unwrap_or(10.5);
        let high = tallest(size);
        let mut y = rect.top() + ((rect.height() - under - high) / 2.0).max(0.0);
        let g = lay(&s.scramble, size);
        ui.painter().galley(pos2(rect.center().x, y + (high - g.size().y) / 2.0), g, egui::Color32::WHITE);
        y += high + gap;
        let w = kit::digits_width(ui, &s.time, big, s.running);
        if !s.running { kit::digits_ready(ui, [big; 2]) }
        kit::digits(ui, pos2(rect.center().x - w / 2.0, y + big * 0.43), &s.time, big, s.running, || s.colour);
        y += big * 0.86 + gap;
        crate::press::label_at(ui.painter(), pos2(rect.center().x, y + 9.0), egui::Align2::CENTER_CENTER, s.hint, 14.0, 500, ink3());
        y += 18.0 + gap;
        kit::place(ui, Rect::from_min_max(pos2(rect.left(), y), rect.max), Align::Min, |ui| {
            ui.multiply_opacity(a);
            kit::centre_row(ui, (id, "fixes"), 8.0, fixes)
        });
    })
}

/// While a solve runs the whole window is the pad: a press stops it wherever it lands, on a faded button too, which it
/// does not press.
pub fn whole_pad<'a, M: 'a>(stop: M) -> crate::page::Piece<'a, M> {
    piece(move |ui: &mut Ui, out: &mut Vec<M>| {
        ui.interact(ui.ctx().viewport_rect(), egui::Id::unique("whole-pad"), egui::Sense::click());
        if ui.input(|i| i.pointer.any_pressed()) { out.push(stop) }
    })
}

/// What a stage's presses ask for: a button pressed in it is not a press of the pad.
pub fn pad_presses<M>(pressed: (bool, bool), fixed: Vec<M>, press: M, release: M, out: &mut Vec<M>) {
    if !fixed.is_empty() { return out.extend(fixed) }
    if pressed.0 { out.push(press) }
    if pressed.1 { out.push(release) }
}

/// How a race ended, in the stage's place: the verdict, the two results, a word more, what to do next.
pub fn ending(ui: &mut Ui, id: &str, verdict: String, colour: Color, results: String, more: String, buttons: impl FnOnce(&mut Ui)) {
    let tall = ui.available_height();
    egui::Frame::new().fill(sunken().into()).corner_radius(kit::CARD).inner_margin(16).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), (tall - 32.0).max(120.0)), egui::Sense::hover());
        kit::place(ui, room, Align::Min, |ui| kit::middle(ui, id, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            tx(ui, verdict, if tall > 300.0 { 34.0 } else { 26.0 }, 600, colour);
            tx(ui, results, 15.0, 500, ink2());
            let (more, k) = swap::said(ui, (id, "more"), more);
            tx(ui, if more.is_empty() { " ".into() } else { more }, 14.0, 500, fade(ink3(), k));
            kit::centre_row(ui, (id, "buttons"), 8.0, buttons)
        }));
    });
}

/// Two sides, each its name, the solves it won, its times (those won in full ink): one's own on the page's colour,
/// which gains ground as one leads. `small` where the stage needs the room.
pub fn score(ui: &mut Ui, id: &str, sides: [(String, String, usize, Vec<(String, bool)>); 2], small: bool) {
    let phone = kit::phone();
    let (big, line, top) = if small { (68.0, 21.0, 45.0) } else if phone { (116.0, 27.0, 58.0) } else { (150.0, 27.0, 58.0) };
    let (under, text) = if small { (10.0, 16.0) } else { (24.0, 20.0) };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), top + big * 0.74 + under + 5.0 * line + 14.0), egui::Sense::hover());
    let lead = sides[0].2 as f32 - sides[1].2 as f32;
    let share = (0.5 + 0.06 * lead).clamp(0.32, 0.68);
    let share = kit::glide(ui.ctx(), egui::Id::unique((id, "score-share")), share, Some(share), Spring::smooth);
    let at = rect.left() + rect.width() * share;
    let gap = if phone { 4.0 } else { 6.0 };
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    for (i, (name, state, won, times)) in sides.into_iter().enumerate() {
        let side = if i == 0 { Rect::from_min_max(rect.min, pos2(at - gap, rect.bottom())) } else { Rect::from_min_max(pos2(at + gap, rect.top()), rect.max) };
        let draw = || {
            crate::shape::pebble(&p, side, shade_of(TONES[i * 2]));
            let x = side.left() + if phone { 24.0 } else { 34.0 };
            let g = crate::press::galley1(ui, name, 17.0, 600, ink(), side.width() - 48.0);
            p.galley(pos2(x, side.top() + if small { 11.0 } else { 18.0 }), g, egui::Color32::WHITE);
            let (won, k) = swap::said(ui, (id, "score", i), won.to_string());
            crate::press::label_at(&p, pos2(x - big * 0.03, side.top() + top - 6.0 + big * 0.37), egui::Align2::LEFT_CENTER, won, big, 600, fade(ink(), k));
            // What the other does now, where its next time will be.
            let next = times.iter().position(|x| x.0 == "–");
            for (k, (time, won)) in times.into_iter().enumerate() {
                let time = if Some(k) == next && !state.is_empty() { state.clone() } else { time };
                let (time, seen) = swap::said(ui, (id, "score", i, k), time);
                let strong = kit::glide(ui.ctx(), egui::Id::unique((id, "score-won", i, k)), won as u8 as f32, Some(won as u8 as f32), Spring::smooth).clamp(0.0, 1.0);
                crate::press::label_at(&p, pos2(x, side.top() + top + big * 0.74 + under + line * k as f32), egui::Align2::LEFT_TOP, time, text, 600, fade(mix(fade(ink3(), 0.75), ink(), strong), seen));
            }
        };
        on_tone(i * 2, draw)
    }
}

/// The day's field as steps on the colour's edge, across the window: how many made each time, the one of `mine` of the
/// full colour. They rise as the field comes, and go down with it.
fn field_steps(ui: &Ui, b: Option<&Board>, mine: Option<f64>, room: f32, a: f32) {
    let id = egui::Id::unique("field-steps");
    let b = b.filter(|b| b.buckets.counts.iter().any(|c| *c > 0));
    let (mut steps, mut ends): (Vec<Spring>, (f64, f64)) = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    if let Some(b) = b {
        let (counts, most) = (&b.buckets.counts, b.buckets.counts.iter().copied().max().unwrap_or(1) as f32);
        steps.resize(counts.len(), Spring::smooth(0.0));
        ends = (b.buckets.from, b.buckets.width);
        for (s, c) in steps.iter_mut().zip(counts) { s.to(if *c == 0 { 0.0 } else { 0.12 + 0.88 * *c as f32 / most }) }
    } else {
        for s in &mut steps { s.to(0.0) }
    }
    let dt = ui.input(|i| i.stable_dt);
    let moving = steps.iter_mut().fold(false, |m, s| {
        if crate::turn::arrives() { s.set(s.target) }
        s.step(dt) | m
    });
    if moving { ui.ctx().request_repaint() }
    ui.data_mut(|d| d.insert_temp(id, (steps.clone(), ends)));
    let there = kit::glide(ui.ctx(), id.with("there"), b.is_some() as u8 as f32, Some(b.is_some() as u8 as f32), Spring::smooth).clamp(0.0, 1.0);
    if steps.is_empty() || there <= 0.0 { return }
    let n = steps.len();
    let at = mine.map(|m| (((m - ends.0) / ends.1.max(1.0)).floor().max(0.0) as usize).min(n - 1));
    // Pebbles floating over the colour, from margin to margin.
    let window = ui.max_rect();
    let gap = if window.width() / n as f32 > 40.0 { 10.0 } else { 4.0 };
    let (p, floor, wide) = (block::painter(ui), block::edge(), (window.width() + gap) / n as f32);
    for (i, s) in steps.iter().enumerate() {
        let foot = floor - crate::shape::lift() * 0.6;
        let tall = 4.0 * there + (room - 24.0 - crate::shape::lift()).max(0.0) * s.value.max(0.0);
        let r = Rect::from_min_max(pos2(window.left() + wide * i as f32, foot - tall), pos2(window.left() + wide * (i as f32 + 1.0) - gap, foot));
        let own = kit::glide(ui.ctx(), id.with(i), 0.0, Some((at == Some(i)) as u8 as f32), Spring::smooth).clamp(0.0, 1.0);
        crate::surface::fill(&p, r, (r.width() / 2.0).min(28.0), fade(mix(shade_of(0.3), shade_of(1.0), own), a));
    }
    // From how much to how much, at the two ends.
    for (x, side, v, i) in [(window.left() + 10.0, egui::Align2::LEFT_BOTTOM, ends.0, 0), (window.right() - 10.0, egui::Align2::RIGHT_BOTTOM, ends.0 + ends.1 * n as f64, n - 1)] {
        crate::press::label_at(&p, pos2(x, floor - 8.0), side, fmt_time(Some(v)), 13.0, 600, fade(if at == Some(i) { on_shade(1.0) } else { ink2() }, a * there));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::Job;

    fn ctx() -> Ctx { Ctx::new(qbix_core::store::Store::memory()) }

    /// The server's word on a race: how many solves each has made, all of 10 s.
    fn state(game: i64, made: [usize; 2], scrambles: usize) -> Value {
        let side = |n: usize| (0..5).map(|i| if i < n { json!({ "ms": 10_000, "penalty": "none" }) } else { Value::Null }).collect::<Vec<_>>();
        json!({ "type": "state", "game": game, "scrambles": vec!["R U"; scrambles], "results": [side(made[0]), side(made[1])], "present": [true, true], "rematch": [false, false] })
    }

    fn matched(ctx: &mut Ctx, seat: usize) -> Page {
        let mut p = Page::new();
        p.duel = Duel::Searching { since: qbix_core::clock::now(), searching: 0 };
        let task = p.told(&json!({ "type": "match", "race": "r", "event": "222", "seat": seat, "host": seat == 0, "players": [{ "name": "a" }, { "name": "b" }] }), ctx);
        assert!(task.0.is_empty(), "nothing to draw before the race's state");
        p
    }

    #[test]
    fn a_solve_waits_for_the_others_last_one() {
        let mut ctx = ctx();
        let mut p = matched(&mut ctx, 1);
        for (made, may) in [([0, 0], true), ([0, 1], false), ([1, 1], true), ([2, 1], true), ([2, 2], true), ([5, 5], false)] {
            p.told(&state(1, made, 5), &mut ctx);
            assert_eq!(p.racing(), may, "{made:?}");
        }
        p.told(&state(1, [1, 1], 5), &mut ctx);
        p.told(&json!({ "type": "left" }), &mut ctx);
        assert!(!p.racing(), "alone");
    }

    #[test]
    fn whoever_hosts_draws_each_games_scrambles_once() {
        let mut ctx = ctx();
        let mut p = matched(&mut ctx, 0);
        let mut drawn = |v: Value| p.told(&v, &mut ctx).0.into_iter().filter_map(|j| if let Job::Work(w) = j { Some(w()) } else { None }).collect::<Vec<_>>();
        assert!(matches!(&drawn(state(1, [0, 0], 0))[..], [Msg::Scrambled(race, 1, list)] if race == "r" && list.len() == 5));
        assert!(drawn(state(1, [0, 0], 0)).is_empty() && drawn(state(1, [5, 5], 5)).is_empty());
        assert!(matches!(&drawn(state(2, [0, 0], 0))[..], [Msg::Scrambled(_, 2, _)]), "a rematch");
        assert!(matched(&mut ctx, 1).told(&state(1, [0, 0], 0), &mut ctx).0.is_empty(), "a guest waits for them");
    }

    #[test]
    fn a_search_given_up_is_not_taken_up_again() {
        let mut ctx = ctx();
        let mut p = Page::new();
        for v in [json!({ "type": "queued" }), json!({ "type": "match", "race": "r", "seat": 0, "host": true }), state(1, [0, 0], 0)] {
            assert!(p.told(&v, &mut ctx).0.is_empty());
            assert!(matches!(p.duel, Duel::Lobby), "{v}");
        }
    }

    #[test]
    fn a_penalty_given_after_the_end_corrects_the_record() {
        let mut ctx = ctx();
        let mut p = matched(&mut ctx, 0);
        let mut end = state(1, [5, 5], 5);
        for i in 0..5 { end["results"][1][i]["ms"] = json!(9_000) }
        p.told(&end, &mut ctx);
        let of = |ctx: &Ctx| Page::records(ctx).iter().map(|r| (r.event.clone(), r.result.clone())).collect::<Vec<_>>();
        assert_eq!(of(&ctx), [("222".to_string(), "loss".to_string())]);
        for i in 0..2 { end["results"][1][i]["penalty"] = json!("dnf") }
        p.told(&end, &mut ctx);
        assert_eq!(of(&ctx), [("222".to_string(), "win".to_string())]);
    }

    #[test]
    fn a_late_field_of_another_event_or_day_is_not_shown() {
        let mut ctx = ctx();
        ctx.store.settings.set_pref("challenges.tab", "daily");
        ctx.store.settings.set_pref("challenges.event", "222");
        let mut p = Page::new();
        let board = || Ok(serde_json::from_value::<Board>(json!({ "day": "", "total": 3, "buckets": { "from": 0.0, "width": 1.0, "counts": [] }, "mine": null, "placed": null })).unwrap());
        for (event, day, shown) in [("333", p.day.clone(), false), ("222", "2020-01-01".into(), false), ("222", p.day.clone(), true)] {
            let _ = p.update(Msg::Board((event.into(), day), vec![], board()), &mut ctx);
            assert_eq!(p.daily_board.is_some(), shown, "{event}");
        }
    }

    #[test]
    fn the_day_goes_on_five_minutes_and_never_under_a_solve() {
        let mut p = Page::new();
        let midnight = 1_790_000_000_000 / 86_400_000 * 86_400_000;
        p.day = daily::day_of(midnight - 1);
        p.now = p.asked + std::time::Duration::from_secs(90);
        assert!(!p.day_over(midnight - 1) && !p.day_over(midnight + 4 * 60_000) && p.day_over(midnight + 5 * 60_000));
        p.timer.press(p.now);
        assert!(!p.day_over(midnight + 5 * 60_000), "a hold began");
    }

    #[test]
    fn the_first_try_is_kept_until_the_server_has_it() {
        let mut ctx = ctx();
        ctx.store.settings.server = "http://127.0.0.1:9".into();
        ctx.store.settings.set_pref("challenges.tab", "daily");
        ctx.store.user = Some(serde_json::from_value(json!({ "id": "me", "username": "me" })).unwrap());
        ctx.store.token = Some("t".into());
        let mut p = Page::new();
        for ms in [9_000, 5_000] {
            for job in p.stopped(Stop { ms, penalty: Penalty::None }, &mut ctx).0 {
                if let Job::Work(w) = job { let _ = p.update(w(), &mut ctx); }
            }
        }
        let first = Page::firsts(&ctx);
        assert_eq!(first.iter().map(|f| f.ms).collect::<Vec<_>>(), [9_000], "unreachable, the first one still waits");
        let _ = p.update(Msg::Board(("333".into(), p.day.clone()), first, Err(ApiError::Status(400, "no".into()))), &mut ctx);
        assert!(Page::firsts(&ctx).is_empty(), "taken, or refused for good");
    }
}
