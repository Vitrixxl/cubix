//! The challenges: a race against someone at your level (Duel, live on the app's socket), the tournaments, the
//! scramble of the day everyone solves (Daily), and the WCA's rankings, records, competitions and people.
use crate::ctx::{Ctx, spawn};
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
use egui::{Align, Align2, Pos2, Rect, Ui, pos2, vec2};
use qbix_core::api::ApiError;
use qbix_core::daily::{self, Board, Buckets, Day};
use qbix_core::time::{Penalty, average_of, effective, fmt_solve, fmt_time};
use qbix_core::timer::{Phase, Stop, Timer};
use qbix_core::{date, t, tf};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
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
    /// A day before to tell, or today again; what the server says of it.
    Look(Option<String>),
    Past((String, String), Result<Board, ApiError>),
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
    /// Whether a side has won a solve: by the lower time, a DNF loses to any.
    fn won(&self, seat: usize, i: usize) -> bool {
        let made = |seat: usize| self.results[seat].get(i).copied().flatten().map(|(ms, p)| effective(ms as u64, p));
        match (made(seat), made(1 - seat)) {
            (Some(Some(x)), Some(Some(y))) => x < y,
            (Some(Some(_)), Some(None)) => true,
            _ => false,
        }
    }
    fn wins(&self, seat: usize) -> usize { (0..5).filter(|i| self.won(seat, *i)).count() }
    /// How many solves one is ahead of the other.
    fn lead(&self) -> f32 { self.wins(self.seat) as f32 - self.wins(1 - self.seat) as f32 }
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
    /// The day before that is told in today's place, and the fields of those already told.
    look: Option<String>,
    past: HashMap<String, Board>,
    /// The column of the field one's own time is in, on its way from one to another.
    slot: Cell<Spring>,
    field: RefCell<Field>,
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
            look: None,
            past: HashMap::new(),
            slot: Cell::new(Spring::smooth(0.0)),
            field: Default::default(),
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
                self.look = None;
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
        self.look = None;
        self.past.clear();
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

    /// Whether the daily tells a day before.
    fn looks_back(&self, ctx: &Ctx) -> bool { Self::tab(ctx) == Tab::Daily && self.look.is_some() }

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
                if self.chat_open || talks(ctx) { r.read = r.chat.len() }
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
            // A day before is only looked at: what would begin a solve goes back to today's.
            Msg::Press if self.looks_back(ctx) => self.look = None,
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
            Msg::Look(day) => {
                self.look = day.filter(|d| *d != self.day);
                let Some(day) = self.look.clone().filter(|d| !self.past.contains_key(d)) else { return Task::none() };
                let (api, key) = (ctx.api(), (Self::daily_event(ctx), day));
                let path = format!("daily/{}?day={}", key.0, key.1);
                return Task::perform(spawn(move || api.get::<Board>(&path)), move |r| Msg::Past(key, r));
            }
            Msg::Past((event, day), r) => match r {
                Ok(b) => if event == Self::daily_event(ctx) { self.past.insert(day, b); },
                Err(e) => ctx.toast(e.message()),
            },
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
                if self.looks_back(ctx) { return self.update(Msg::Look(None), ctx) }
                if self.timer.phase == Phase::Running { if let Some(stop) = self.timer.press(now) { task = self.stopped(stop, ctx) } } else if matches!(self.timer.phase, Phase::Holding | Phase::Ready) { self.timer.cancel() } else if Self::tab(ctx) == Tab::Wca { return self.update(Msg::Wca(crate::wca::Msg::Close), ctx) } else if self.chat_open { self.chat_open = false } else if Self::tab(ctx) == Tab::Duel && matches!(&self.duel, Duel::Racing(r) if r.over()) { return self.update(Msg::Leave, ctx) }
            }
            keyboard::Event::KeyPressed { key: Key::Named(Named::Space), .. } if self.looks_back(ctx) => self.look = None,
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
            // A match is a page of its own, over the list.
            if v.depth == 0 {
                v.title = t("Challenges");
                v.tabs = self.tabs(tab);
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
        view.chrome = a;
        view.tabs = self.tabs(tab);
        let event = Self::event(ctx);
        match (tab, &self.duel) {
            // The lobby: one's own side, the other's in the hollow it leaves; the one gives way to the other, then the
            // other to the one, while an opponent is looked for.
            (Tab::Duel, Duel::Lobby | Duel::Searching { .. }) => {
                view.title = t("Duel");
                view.block = self.lobby_block(ctx);
            }
            // A duel being played: one's own side is the page's panel, the other's is beside it or over it.
            (Tab::Duel, Duel::Racing(r)) => {
                view.title = if r.over() { t("Finished") } else { tf("Solve {0} of 5", &[&(r.round() + 1).min(5)]) };
                view.block = facing_block(ctx, r.lead(), &puzzle_of(&r.event));
                // It is a step deeper than the lobby, which is left by ending it.
                view.depth = 1;
                view.tabs.clear();
                let (title, unread) = (view.title.clone(), r.chat.len() - r.read);
                view.lead = Some(piece(move |ui: &mut Ui, out: &mut Vec<Msg>| {
                    ui.multiply_opacity(a);
                    let phone = kit::phone();
                    let (title, k) = swap::said(ui, "race-title", title);
                    tx1(ui, title, if phone { 24.0 } else { 28.0 }, 600, fade(ink(), k));
                    if talks(ctx) { return }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let mut bits = vec![Bit::Icon(icon::CHAT, 19.0, ink())];
                        if unread > 0 { bits.push(Bit::Text(unread.to_string(), 14.0, 700, ink())) }
                        if press(if unread > 0 { Look::Tonal } else { Look::Soft }, bits).padding(12.0, 0.0).id("race-chat").show(ui).clicked() { out.push(Msg::ChatOpen(true)) }
                    });
                }));
                if !talks(ctx) { view.drawer = Some(crate::page::Drawer { wide: false, open: self.chat_open, key: "race-chat".into(), title: t("Chat"), sub: None, back: None, close: Msg::ChatOpen(false), body: piece(move |ui: &mut Ui, out: &mut Vec<Msg>| self.chat_view(ui, r, None, out)) }) }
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
            view.tools.push(piece(move |ui, out| {
                let k = kit::glide(ui.ctx(), egui::Id::unique("pick-event"), 1.0, Some(if searching { 0.4 } else { 1.0 }), Spring::smooth).clamp(0.0, 1.0);
                if crate::picker::button(ui, label, open, a * k) && !searching { out.push(Msg::Menu(!open)) }
            }));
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

    fn tabs(&self, tab: Tab) -> Vec<(String, Msg, bool)> { [(Tab::Duel, "Duel"), (Tab::Tournaments, "Tournaments"), (Tab::Daily, "Daily"), (Tab::Wca, "WCA")].into_iter().map(|(k, n)| (t(n), Msg::Tab(k), k == tab)).collect() }

    fn duel_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        match &self.duel {
            Duel::Lobby => self.lobby_view(ui, ctx, None, out),
            Duel::Searching { since, searching } => self.lobby_view(ui, ctx, Some((*since, *searching)), out),
            Duel::Racing(r) => self.race_view(ui, ctx, r, out),
        }
    }

    /// The lobby; `search` is since when an opponent is looked for, and how many others look for one. Two sides that face
    /// each other: one's own with what one comes with and the button, whoever the other will be in the hollow it leaves.
    fn lobby_view(&self, ui: &mut Ui, ctx: &Ctx, search: Option<(Instant, i64)>, out: &mut Vec<Msg>) {
        let records = Self::records(ctx);
        let (room, l) = (kit::rest(ui), self.sides(ctx));
        // Who is there, or how the search goes: beside the button, or on the other's side where the button takes the width.
        let (said, more) = match search {
            Some((since, searching)) => {
                let gone = (self.now - since).as_secs();
                (t(if l.upright { "Searching…" } else { "Looking for an opponent…" }), if l.upright { format!("{}:{:02}", gone / 60, gone % 60) } else { format!("{}:{:02} · {}", gone / 60, gone % 60, qbix_core::i18n::plural(searching as usize, "{0} other cuber searching", "{0} other cubers searching")) })
            }
            None if !ctx.online => (t("Connecting…"), String::new()),
            None if self.lobby_count > 0 => (qbix_core::i18n::plural(self.lobby_count as usize, "{0} cuber searching", "{0} cubers searching"), String::new()),
            // Beside the button alone: under the sign that no one is known yet, it says so itself.
            None => (if l.upright { String::new() } else { t("Finds an opponent in a few seconds") }, String::new()),
        };
        // The clock is written as it goes on; the rest goes and comes.
        let ((said, more), seen) = kit::changed(ui.ctx(), egui::Id::unique("lobby-said"), (said.clone(), more.is_empty()), (said, more));
        let lines = |size: f32| [(said.clone(), size, 600, fade(ink(), seen)), (more.clone(), size - 3.0, 500, fade(ink3(), seen))].into_iter().filter(|l| !l.0.is_empty());
        let tall = |ui: &Ui, size: f32, wide: f32| lines(size).map(|(s, size, w, c)| crate::press::galley(ui, s, size, w, c, wide).size().y).sum::<f32>();
        let say = |ui: &mut Ui, size: f32| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (s, size, w, c) in lines(size) { tx(ui, s, size, w, c); }
        };
        let lists = l.lists && !records.is_empty();
        let (theirs, pad) = (Self::hollow(), block::pad(false).x);
        let inside = theirs.shrink2(vec2(pad, 0.0));
        let size = if ctx.phone { 15.0 } else { 18.0 };
        let written = if l.upright && theirs.is_positive() { tall(ui, size, inside.width()) } else { 0.0 };
        Self::other_side(ui, theirs, if lists { theirs.height() * 0.6 } else { written });
        on_tone(2, || {
            if lists { kit::place(ui, inside.with_min_y(theirs.top() + theirs.height() * 0.4), Align::Min, |ui| Self::past(ui, &records, pad, shade_of(TONES[2]))); }
            if written > 0.0 { kit::place(ui, inside.with_min_y(theirs.bottom() - pad - written), Align::Center, |ui| say(ui, size)); }
        });
        self.my_side(ui, ctx, room, &l);
        // The duels played, over both; without any one's records are on one's own side.
        if l.upright && !records.is_empty() {
            let over = Rect::from_min_max(room.min, pos2(room.right(), block::tab().top().min(block::edge())));
            kit::place(ui, over, Align::Min, |ui| Self::past(ui, &records, 16.0, ground()));
        }
        block::start(ui, |ui| {
            let row = ui.max_rect();
            let (look, name, m) = if search.is_some() { (Look::Soft, t("Cancel"), Msg::Leave) } else { (Look::Primary, t("Find an opponent"), Msg::FaceOff) };
            let wide = if l.upright { row.width() } else { 300.0 };
            if swap::button(ui, "find", look, name, &[], false).width(W::Fixed(wide)).height(row.height()).show(ui).clicked() { out.push(m) }
            if !l.upright {
                let at = Rect::from_min_max(pos2(row.left() + wide + 24.0, row.top()), row.max);
                let h = tall(ui, 18.0, at.width());
                kit::place(ui, at.with_min_y(at.center().y - h / 2.0), Align::Min, |ui| say(ui, 18.0));
            }
        });
    }

    /// The duels played, the latest first, going out softly in `under` over the last `foot` of the room.
    fn past(ui: &mut Ui, records: &[Record], foot: f32, under: Color) {
        let of = |result: &str| records.iter().filter(|r| r.result == result).count();
        kit::row(ui, 8.0, |ui| {
            kit::label(ui, t("Duel history"));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| kit::aside(ui, format!("{} – {}", of("win"), of("loss"))));
        });
        let room = ui.available_rect_before_wrap();
        let end = kit::scroll(ui, "duels", |ui| {
            kit::rows(ui, |ui| for r in records.iter().take(30) {
                let (word, colour) = match r.result.as_str() {
                    "win" => (t("You won"), ok()),
                    "loss" => (t("You lost"), bad()),
                    _ => (t("Draw"), ink3()),
                };
                let who = r.opponent.clone();
                kit::line(r.opponent.clone()).lead(move |ui| { kit::avatar(ui, &who, 36.0); }).sub(format!("{} · {} vs {}", date::short(r.at), fmt_time(average_of(&r.mine)), fmt_time(average_of(&r.theirs)))).right(move |ui| { tx1(ui, word, 14.0, 700, colour); }).show(ui);
            });
            ui.add_space(foot);
            ui.min_rect().bottom()
        });
        crate::shape::dim(&ui.painter().with_clip_rect(room.expand(1.0)), room, end, under);
    }

    /// The sides of the lobby as the window lets them be.
    fn sides(&self, ctx: &Ctx) -> Sides {
        let (upright, low) = (upright(ctx), ctx.height < 480.0);
        let pad = block::pad(low);
        // The arm under the other's side holds the button, as far from its foot as from its sides.
        let button = if low { 46.0 } else { 54.0 };
        let arm = button + 2.0 * pad.y;
        let told = Self::records(ctx).is_empty() || !upright;
        // On the desktop, up to the page's top.
        let tall = if upright { ctx.height * if told { 0.56 } else { 0.38 } } else { let (over, under) = shell_room(ctx, true); ctx.height - over - under };
        let by = if let Duel::Searching { since, .. } = &self.duel { ((self.now - *since).as_secs_f32() * 1.9).sin() * 0.03 } else { 0.0 };
        let whole = ctx.width - 2.0 * (kit::margin() - block::pad(false).x);
        // Two halves on the desktop; on a phone one's own has room for a time.
        let still = whole * if ctx.phone { 0.62 } else { 0.5 } - block::gap() / 2.0;
        let mine = still + whole * by;
        // One's level is whole on one's side, wherever the search has its edge.
        let wide: f32 = fmt_time(Self::level(ctx)).chars().map(|c| if c.is_ascii_digit() { 0.54 } else { 0.26 }).sum();
        let figures = if !told { 0.0 } else if low { 44.0 } else { 62.0 * grown(ctx) };
        let left = tall - arm - pad.y - 48.0 * grown(ctx) - figures - if low { 20.0 } else { 40.0 };
        let size = (left / 0.8).min((whole * if ctx.phone { 0.59 } else { 0.47 } - 2.0 * pad.x) / wide).min(ctx.height * 0.36).max(40.0);
        Sides { upright, low, tall, arm, still, mine, size, figures, lists: !upright && tall - arm > 300.0 }
    }

    /// One's own side: an arm along the foot of the page, and all that stands over it at the left.
    fn lobby_block(&self, ctx: &Ctx) -> Block {
        let l = self.sides(ctx);
        let pad = block::pad(l.low).y;
        // What the shell leaves under the page's floor: the button, and the gap over it.
        let under = if l.low { 8.0 } else { 16.0 };
        Block { start: true, tab: Some(block::Tab { side: block::Side::Top, from: 0.0, size: l.mine, out: l.tall - l.arm, round: block::round() }), ..Block::tall(pad - under) }
    }

    /// Where the other's side is: in the hollow one's own leaves at its right, as far from it everywhere.
    fn hollow() -> Rect {
        let (panel, tab, gap) = (block::panel(), block::tab(), block::gap());
        let side = Rect::from_min_max(pos2(tab.right() + gap, tab.top()), pos2(panel.right(), panel.top() - gap));
        if tab.is_positive() && side.height() > 2.0 * gap { side } else { Rect::NOTHING }
    }

    /// The other's side, whoever that will be: a sign for who is not known yet, over the `foot` that is kept for what is
    /// written there.
    fn other_side(ui: &Ui, side: Rect, foot: f32) {
        if !side.is_positive() { return }
        let p = block::painter(ui);
        crate::surface::fill(&p, side, block::round(), shade_of(TONES[2]));
        let room = side.with_max_y(side.bottom() - foot);
        let size = (room.height() * 0.62).min(room.width() * 0.9).min(300.0);
        crate::press::label_at(&p, room.center(), Align2::CENTER_CENTER, "?", size, 700, shade_of(1.0));
    }

    /// What one comes with: one's level, large, then the event's records.
    fn my_side(&self, ui: &mut Ui, ctx: &Ctx, room: Rect, l: &Sides) {
        let (tab, panel, pad) = (block::tab(), block::panel(), block::pad(l.low));
        if !tab.is_positive() { return }
        let level = Self::level(ctx);
        let all = Rect::from_min_max(pos2(room.left(), tab.top() + pad.y), pos2(tab.right() - pad.x, panel.bottom() - l.arm));
        // It comes with the side it lies on.
        let seen = (tab.height() / (l.tall - l.arm).max(1.0) * 2.0 - 1.0).clamp(0.0, 1.0);
        on_block_if(true, || {
            let p = ui.painter().clone();
            let name = if ctx.phone { 18.0 } else { 20.0 * grown(ctx) };
            crate::press::label_at(&p, all.left_top() + vec2(0.0, clear() - (ASCENT - CAPITAL) * name), Align2::LEFT_TOP, t("You"), name, 600, fade(ink(), seen));
            let foot = all.bottom() - l.figures;
            let under = crate::press::galley(ui, if level.is_some() { t("your level") } else { t("Five solves make your level.") }, 16.0 * grown(ctx), 500, fade(ink3(), seen), all.width());
            let (digits, gap) = (l.size * 0.74, if l.low { 6.0 } else { 12.0 });
            // In the middle of what the name and the records leave.
            let y = (all.top() + 24.0 + foot - digits - gap - under.size().y) / 2.0;
            kit::digits_on(ui, pos2(all.left(), y + digits / 2.0), &fmt_time(level), l.size, fade(ink(), seen));
            p.galley(pos2(all.left(), y + digits + gap), under, egui::Color32::WHITE);
            if l.figures == 0.0 { return }
            let c = qbix_core::puzzles::event(&Self::event(ctx)).map_or_else(|| ctx.store.settings.context.clone(), |e| qbix_core::puzzles::Context::new(&e.puzzle, &e.solve_mode, "normal"));
            let bests = self.bests.get(ctx, c.clone(), move |s| crate::profile::bests(s, &c)).map_or([None; 3], |b| *b);
            let w = (l.still - 2.0 * pad.x) / 3.0;
            let long = bests.iter().map(|v| crate::press::width(ui, &fmt_time(*v), l.figures * 0.6, 600)).fold(1.0, f32::max);
            let size = l.figures * 0.6 * ((w - 12.0) / long).min(1.0);
            for (i, (name, v)) in [t("Single"), "Ao5".into(), "Ao12".into()].into_iter().zip(bests).enumerate() {
                kit::figure_of(ui, Rect::from_min_size(pos2(all.left() + w * i as f32, foot), vec2(w, l.figures)), &name, &fmt_time(v), size, seen);
            }
        });
    }

    fn race_view(&self, ui: &mut Ui, ctx: &Ctx, r: &Race, out: &mut Vec<Msg>) {
        let (me, made, over) = (r.seat, r.made(r.seat), r.over());
        let other = r.players.get(1 - me).cloned().unwrap_or_default();
        let ao5 = |seat: usize| average_of(&r.values(seat)).filter(|_| r.values(seat).len() == 5);
        let here = r.present[1 - me];
        let state = match r.other_phase.as_str() {
            _ if over => format!("Ao5 {}", fmt_time(ao5(1 - me))),
            _ if !here => t("Away"),
            "running" => t("solving"),
            "holding" | "ready" => t("about to start"),
            _ => String::new(),
        };
        let sides = [(me, t("You"), if over { format!("Ao5 {}", fmt_time(ao5(me))) } else { String::new() }), (1 - me, other.clone(), state)].map(|(seat, name, state)| Player {
            name,
            state,
            won: r.wins(seat),
            times: (0..5).map(|i| ((i + 1).to_string(), r.results[seat].get(i).copied().flatten().map_or("–".to_string(), |(ms, p)| fmt_solve(ms as u64, p)), r.won(seat, i))).collect(),
        });
        let verdict = over.then(|| match (ao5(me), ao5(1 - me)) {
            (Some(x), Some(y)) if x < y => (t("You won"), ok as fn() -> Color),
            (Some(x), Some(y)) if x > y => (t("You lost"), bad as fn() -> Color),
            (Some(_), None) => (t("You won"), ok as fn() -> Color),
            (None, Some(_)) => (t("You lost"), bad as fn() -> Color),
            _ => (t("Draw"), ink as fn() -> Color),
        });
        let last = r.results[me].get(made.wrapping_sub(1)).copied().flatten();
        // The solve just made is shown before the server has counted it.
        let shown = self.sent.filter(|s| s.0 == made).map(|s| fmt_solve(s.1.ms, s.1.penalty)).or(last.map(|(ms, p)| fmt_solve(ms as u64, p)));
        let fixable = last.filter(|_| !self.timing() && self.sent.is_none());
        let ahead = made > r.round();
        let mut scramble = false;
        let said = if !here && !self.timing() {
            t("Your opponent left the race")
        } else if over {
            if r.rematch[1 - me] { t("Your opponent asks for a rematch") } else { String::new() }
        } else if ahead {
            tf("{0} is still solving…", &[&other])
        } else {
            scramble = r.scrambles.len() > made;
            r.scrambles.get(made).cloned().unwrap_or_else(|| t("Waiting for the scrambles…"))
        };
        let hint = if over || ahead || !here || r.scrambles.is_empty() { String::new() } else { kit::pad_hint(ui, self.timer.phase) };
        let a = self.chrome();
        let f = Facing { id: "duel", lead: r.lead(), sides, said, scramble, puzzle: puzzle_of(&r.event), hint, time: self.time_shown(shown), verdict, phase: self.timer.phase, focus: self.focus.value, hold: self.hold.value, ready: self.ready.value };
        facing(ui, ctx, f, (!over).then_some((Msg::Press, Msg::Release)), out, |ui, hint, out| {
            if over {
                if swap::button(ui, "rematch", Look::Primary, if r.rematch[me] { t("Waiting…") } else { t("Rematch") }, &[t("Waiting…"), t("Rematch")], false).height(44.0).enabled(!r.rematch[me] && here).show(ui).clicked() { out.push(Msg::Rematch) }
                if kit::button(Look::Soft, None, t("Back to the lobby"), false).height(44.0).show(ui).clicked() { out.push(Msg::Leave) }
                return;
            }
            fixes(ui, "race", hint, fixable.map(|l| l.1), a, Msg::DuelPenalty, (if here { Look::Danger } else { Look::Soft }, if here { t("Forfeit") } else { t("Back to the lobby") }, Msg::Leave), out)
        }, |ui, foot, out| self.chat_view(ui, r, Some(foot), out));
    }

    fn time_shown(&self, rest: Option<String>) -> String { if self.timing() { fmt_time(Some(self.timer.elapsed(self.now) as f64)) } else { rest.unwrap_or_else(|| "0.00".into()) } }

    /// What the two say to each other during a race: in the ui's room, the field to write in at `foot`; on a phone, in its
    /// sheet, under it.
    fn chat_view(&self, ui: &mut Ui, r: &Race, foot: Option<Rect>, out: &mut Vec<Msg>) {
        let said = |ui: &mut Ui| kit::scroll_of(ui, "race-chat", true, |ui| {
            let from = r.chat.len().saturating_sub(40);
            let keys: Vec<usize> = (from..r.chat.len()).collect();
            let wide = (ui.available_width() * 0.8).min(300.0);
            lines(ui, "race-chat", 6.0, &keys, |ui, i| { crate::social::bubble(ui, keys[i] as u64, r.chat[from + i].0 == r.seat, wide, None, r.chat[from + i].1.clone(), false); });
        });
        let field = |ui: &mut Ui, out: &mut Vec<Msg>| crate::social::message_field(ui, self.chat.clone(), Msg::Chat, Msg::SendChat, out);
        match foot {
            Some(foot) => {
                said(ui);
                kit::place(ui, foot, Align::Min, |ui| field(ui, out));
            }
            None => kit::with_foot(ui, "race-chat", 12.0, out, field, |ui, _| said(ui)),
        }
    }

    /// The daily's measures, the timer's own (`timer.rs`, `rest`): the panel as high, the time as large and in its place, the
    /// figures and the line at the foot. What the field stands on is where the last solves are there.
    fn rest(&self, ctx: &Ctx) -> Rest {
        let (upright, low) = (upright(ctx), !ctx.phone && ctx.height < 560.0);
        let (pad, gap) = (block::pad(ctx.height < 480.0), block::gap());
        let room = ctx.width - 2.0 * kit::margin();
        let there = self.peopled();
        // The longest scrambles have more of the height.
        let puzzle = Self::daily_event(ctx);
        let long = matches!(puzzle.as_str(), "666" | "777" | "minx");
        // As many as fit where they stand, sharing what is left of it.
        let share = |whole: f32, about: f32| {
            let of = ((whole + gap) / (about + gap)).round().clamp(3.0, 12.0);
            (of as usize, (whole + gap) / of - gap)
        };
        if upright {
            let (over, under) = shell_room(ctx, true);
            let big = (room / 2.08).min(ctx.height * 0.21);
            let least = big * 0.74 + FOOT + 18.0 + pad.y + 8.0;
            let (of, each) = share(room + 2.0 * pad.x, if ctx.phone { 40.0 } else { 58.0 });
            // The scramble's lines, the figures: the columns have what they leave, some of it the panel's in a small window.
            let left = ctx.height - over - under - pad.y - gap - 10.0 - if long { 132.0 } else if ctx.phone { 96.0 } else { 108.0 } - 16.0 - 50.0 - 20.0;
            let high = (ctx.height * if ctx.phone { 0.36 } else { 0.42 }).min(if there { left - 84.0 } else { f32::INFINITY }).max(least);
            return Rest { big, high, beside: false, low, wide: room, figures: 50.0, there, of, each, least: 34.0, most: (left - high).clamp(34.0, 190.0), apart: false };
        }
        let (over, under) = shell_room(ctx, true);
        let figures = 54.0 * grown(ctx);
        let high = (ctx.height - over - under - pad.y - moves_room(ctx, &puzzle)).max(150.0);
        // The time fills the panel's width, and the field has the other half.
        let aside = if low { (room * 0.38).max(290.0) } else { (room - gap) * 0.5 };
        let (of, each) = share(high + pad.y, if low { 46.0 } else { 70.0 * grown(ctx) });
        let wide = room - if there { aside + gap } else { 0.0 };
        // Without a field, the figures have that half of the panel.
        let apart = !there && !low;
        let free = high - FOOT - if low { 14.0 } else if apart { APART } else { figures + APART };
        let big = if low { (free * 0.86).min(wide * 0.26) } else { (free * 0.68).min(ctx.height * 0.36).min(if apart { room * 0.5 - 24.0 } else { wide } / 2.24) };
        Rest { big: big.max(60.0), high, beside: true, low, wide, figures, there, of, each, least: aside, most: aside, apart }
    }

    /// Whether the field has its room: someone is in it, or may be, for as long as it is on its way.
    fn peopled(&self) -> bool { self.look.is_some() || match &self.daily_board { None => true, Some(b) => b.as_ref().is_ok_and(|b| b.buckets.counts.iter().any(|c| *c > 0)) } }

    /// What the page tells now: the field of today or of the day before looked at, the time that is one's own in it, and
    /// where that stands.
    fn tells(&self) -> Told<'_> {
        if let Some(day) = &self.look {
            let own = self.daily_history.iter().flatten().find(|d| d.day == *day);
            // Its place is known before its field is.
            let place = own.map(|d| daily::Place { rank: d.rank, beats: if d.total > 1 { 100.0 * d.total.saturating_sub(d.rank) as f64 / (d.total - 1) as f64 } else { 100.0 }, time_ms: d.time_ms, penalty: d.penalty, verified: false, cancellable: false });
            let board = self.past.get(day);
            return Told { board, place: board.and_then(|b| b.mine.clone()).or(place), total: board.map(|b| b.total).or(own.map(|d| d.total)), unranked: false };
        }
        let board = self.daily_board.as_ref().and_then(|b| b.as_ref().ok());
        // The try just made, then the one that is ranked.
        let place = board.filter(|_| !self.placing).and_then(|b| {
            let (new, ranked) = (b.placed.as_ref().filter(|_| self.daily_last.is_some()), b.mine.as_ref());
            Some((new.or(ranked).or(b.placed.as_ref())?.clone(), new.is_some() && ranked.is_some() && b.ranked != Some(true)))
        });
        let unranked = place.as_ref().is_some_and(|p| p.1);
        Told { board, place: place.map(|p| p.0), total: board.map(|b| b.total), unranked }
    }

    /// The field in columns; the one before while a day's is on its way.
    fn field(&self, told: &Told, l: &Rest) -> Field {
        let mut kept = self.field.borrow_mut();
        if told.board.is_some() || self.look.is_none() || kept.columns.len() != l.of { *kept = field(told, l.of, if l.beside { " s" } else { "" }) }
        kept.clone()
    }

    /// The panel under the daily, one with the column one's own time is in; emptied by the hold, back once the solve is over.
    fn daily_block(&self, ctx: &Ctx) -> Block {
        let (l, gap) = (self.rest(ctx), block::gap());
        let live = match self.timer.phase {
            Phase::Idle | Phase::Stopped | Phase::Inspecting => None,
            Phase::Running => Some(0.0),
            _ => Some(1.0 - self.timer.held(self.now)),
        };
        let f = self.field(&self.tells(), &l);
        let tab = f.mine.filter(|_| l.there).map(|i| {
            let slot = self.slot.get().value.clamp(0.0, l.of as f32 - 1.0);
            block::Tab { side: if l.beside { block::Side::Right } else { block::Side::Top }, from: slot * (l.each + gap), size: l.each, out: (l.long(f.columns[i].share) + gap) * self.chrome(), round: l.round() }
        });
        Block { live, tab, aside: if l.beside && l.there { l.most + gap } else { 0.0 }, ..Block::tall(l.high) }
    }

    /// The daily is the timer's page: the day's scramble on the ground, the panel with one's time, one's place as the averages
    /// are there. Where the last solves would be stands the day's field, one's own column one with the panel; the days before
    /// are on the line at its foot.
    fn daily_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (l, told, phase, gap) = (self.rest(ctx), self.tells(), self.timer.phase, block::gap());
        let pad = block::pad(ctx.height < 480.0);
        let day = self.look.clone().unwrap_or_else(|| self.day.clone());
        let key = (day.clone(), Self::daily_event(ctx));
        let scramble = self.scramble.get(ctx, key.clone(), move |_| daily::scramble(&key.0, &key.1));
        // The first one comes a few frames after the page.
        let came = kit::glide(ui.ctx(), egui::Id::unique("daily-scramble"), 0.0, Some(scramble.is_some() as u8 as f32), Spring::quick).clamp(0.0, 1.0);
        let scramble = scramble.map(|s| s.to_string()).unwrap_or_default();
        let a = self.chrome();
        let room = kit::rest(ui);
        let (began, ended) = kit::hold(ui, room, "daily-pad");
        if began { out.push(Msg::Press) }
        if ended { out.push(Msg::Release) }
        let (edge, upright) = (room.bottom() - l.high, !l.beside);
        let risen = (block::panel().height() / (l.high + pad.y)).clamp(0.0, 1.0);
        // Where the window stands up the figures are on the ground, over the columns.
        let over = edge - if l.there { gap + l.most } else { 0.0 };
        let figures = Rect::from_min_max(pos2(room.left(), over - 20.0 - 50.0), pos2(room.right(), over - 20.0));
        let top = room.top() + if ctx.phone { 10.0 } else { 6.0 };
        moves(ui, ctx, "daily-moves", Rect::from_min_max(pos2(room.left(), top), pos2(room.right(), if upright { figures.top() - 16.0 } else { edge - pad.y + 6.0 })), scramble, true, a * came, a < 0.5);
        self.columns(ui, &l, &told, room, a);
        let foot = Rect::from_min_size(pos2(room.left(), room.bottom() - FOOT), vec2(l.wide, FOOT));
        if upright && a > 0.01 { ui.scope(|ui| {
            ui.multiply_opacity(a);
            self.figures(ui, &told, figures, 3, risen);
        }); }
        let on = ((risen - 0.55) / 0.45).clamp(0.0, 1.0) * a;
        let mut left = foot.left() - 24.0;
        if on > 0.01 && phase != Phase::Running { on_block_if(true, || ui.scope(|ui| {
            ui.multiply_opacity(on);
            ui.set_clip_rect(foot.expand(8.0).with_min_y(edge));
            left = self.days(ui, ctx, foot, upright, out);
            if upright { return }
            if l.low {
                let from = room.left() + l.big * 2.35;
                self.figures(ui, &told, Rect::from_min_max(pos2(from, edge + 4.0), pos2(foot.right().min(from + 420.0), foot.top() - 12.0)), 2, risen)
            } else if l.apart {
                self.figures(ui, &told, Rect::from_min_max(pos2(room.center().x + gap / 2.0, edge), pos2(foot.right(), foot.top() - APART)), 2, risen)
            } else {
                self.figures(ui, &told, Rect::from_min_size(pos2(foot.left(), foot.top() - APART - l.figures), vec2(l.wide, l.figures)), 4, risen)
            }
        })); }
        let digits = self.time_shown(told.place.as_ref().map(|p| fmt_solve(p.time_ms as u64, p.penalty)).or(self.daily_last.filter(|_| self.look.is_none()).map(|s| fmt_solve(s.ms, s.penalty))));
        let at = if l.beside {
            let under = foot.top() - if l.low { 14.0 } else if l.apart { APART } else { l.figures + APART };
            Timed { big: l.big, rest: pos2(room.left(), (edge + under) / 2.0), wide: if l.low { l.big * 2.2 } else if l.apart { room.width() * 0.5 - 24.0 } else { l.wide }, run: pos2(ui.ctx().viewport_rect().center().x, (edge + room.bottom()) / 2.0), most: room.width(), foot: false }
        } else {
            let y = foot.top() - 18.0;
            Timed { big: l.big, rest: pos2(room.left(), y), wide: room.width(), run: pos2(ui.ctx().viewport_rect().center().x, y), most: room.width(), foot: true }
        };
        let under = timed(ui, "daily-time", digits, phase, self.focus.value, at, || mix(mix(ink(), bad(), self.hold.value), ok(), self.ready.value));
        // What is said of it is on the line at the foot: before the days where the window stands up, after them else. While a
        // solve runs it is under the time, in the middle.
        let said = self.said(ui, ctx, &told, &day);
        let (said, k) = kit::relay(ui.ctx(), egui::Id::unique("daily-said"), said.clone(), said, matches!(phase, Phase::Running | Phase::Ready) || risen < 0.02);
        let f = self.focus.value.clamp(0.0, 1.0);
        let (size, weight) = (if ctx.phone { 17.0 } else { 16.0 }, if upright { 600 } else { 500 });
        let most = if phase == Phase::Running { room.width() } else if upright { left - 16.0 - foot.left() } else { foot.right() - left - 24.0 };
        // Beside the days, a long one has two lines.
        let whole = crate::press::width(ui, &said, size, weight);
        let size = if whole <= most { size } else { (size - 2.0).min(size * 1.9 * most.max(40.0) / whole) };
        let words = crate::press::galley(ui, said, size, weight, Color::WHITE, most.max(40.0));
        // Alone on the line, but for what asks the server again, it begins it.
        let rest = pos2(if upright { foot.left() } else if l.apart { (left + 16.0).max(foot.left()) } else { foot.right() - words.size().x }, foot.center().y - words.size().y / 2.0);
        let run = pos2(room.center().x - words.size().x / 2.0, if upright { rest.y } else { under + 20.0 });
        let place = rest + (run - rest) * f;
        block::split(&block::painter(ui), |p| { p.galley_with_override_text_color(place, words.clone(), fade(if told.place.is_some() { ink2() } else { ink3() }, k).into()); });
    }

    /// What there is to say: how to time a solve while one is held, what is awaited or went wrong, how to be ranked, or the
    /// day told.
    fn said(&self, ui: &Ui, ctx: &Ctx, told: &Told, day: &str) -> String {
        if self.timing() { return kit::pad_hint(ui, self.timer.phase) }
        if self.look.is_some() { return date::short_of(day) }
        if self.soon() || self.placing { return String::new() }
        match &self.daily_board {
            None => t("Loading the day's field…"),
            Some(Err(e)) => e.clone(),
            Some(Ok(_)) if told.unranked => t("Not ranked"),
            Some(Ok(_)) if told.place.is_some() => date::short_of(day),
            Some(Ok(b)) if ctx.store.signed_in() => t(if b.total == 0 { "No one yet: be the first." } else { "Only your first try counts." }),
            _ => t("Sign in to be ranked; your attempts are placed among the field."),
        }
    }

    /// One's place among how many, how many of them it beats, the best of one's days: `per` to a line.
    fn figures(&self, ui: &Ui, told: &Told, rect: Rect, per: usize, risen: f32) {
        let best = self.daily_history.iter().flatten().filter_map(|d| effective(d.time_ms as u64, d.penalty)).reduce(f64::min);
        let none = || "–".to_string();
        let place = told.place.as_ref();
        let mut all = vec![(t("Rank"), place.map_or_else(none, |p| format!("#{}", p.rank))), (t("Players"), told.total.map_or_else(none, |n| n.max(place.map_or(0, |p| p.rank)).to_string())), (t("Beaten"), place.map_or_else(none, |p| format!("{:.0} %", p.beats))), (t("Best"), fmt_time(best))];
        all.truncate(if per == 3 { 3 } else { 4 });
        let rows = all.len().div_ceil(per);
        let each = vec2(rect.width() / per as f32, rect.height() / rows as f32);
        let size = (each.y * if rows > 1 { 0.46 } else { 0.6 }).min(54.0);
        let long = all.iter().map(|(_, v)| crate::press::width(ui, v, size, 600)).fold(1.0, f32::max);
        let size = size * ((each.x - 20.0) / long).min(1.0);
        for (i, (name, v)) in all.into_iter().enumerate() {
            let (v, seen) = kit::relay(ui.ctx(), egui::Id::unique(("daily-figure", i)), v.clone(), v, risen < 0.1);
            kit::figure_of(ui, Rect::from_min_size(rect.min + vec2(each.x * (i % per) as f32, each.y * (i / per) as f32), each), &name, &v, size, seen);
        }
    }

    /// The days on the line at the foot, a round button each: the one pressed is told in today's place. Today is at its end,
    /// at its right under a thumb. Where the server does not answer, what asks it again is there alone. Answers where the line
    /// is free from, or up to where the days are at its right.
    fn days(&self, ui: &mut Ui, ctx: &Ctx, line: Rect, upright: bool, out: &mut Vec<Msg>) -> f32 {
        let step = FOOT + 8.0;
        let place = |i: usize| Rect::from_min_size(pos2(if upright { line.right() - FOOT - step * i as f32 } else { line.left() + step * i as f32 }, line.top()), egui::Vec2::splat(FOOT));
        let end = |n: usize| if n == 0 { if upright { line.right() + 16.0 } else { line.left() - 24.0 } } else if upright { place(n - 1).left() } else { place(n - 1).right() };
        if matches!(self.daily_board, Some(Err(_))) && self.look.is_none() {
            let r = press(Look::Soft, vec![Bit::Icon(icon::REFRESH, 19.0, ink2())]).padding(0.0, 0.0).id("daily-again").show_at(ui, place(0));
            if kit::hint(r, t("Try again")).clicked() { out.push(Msg::Tab(Tab::Daily)) }
            return end(1);
        }
        let past: Vec<&Day> = self.daily_history.iter().flatten().filter(|d| d.day != self.day).collect();
        let known = !past.is_empty() as u8 as f32;
        let k = kit::glide(ui.ctx(), egui::Id::unique("daily-past"), known, Some(known), Spring::quick).clamp(0.0, 1.0);
        if past.is_empty() { return end(0) }
        let mine = self.daily_board.iter().flatten().find_map(|b| b.mine.as_ref()).map(|p| fmt_solve(p.time_ms as u64, p.penalty));
        // A phone keeps some of the line for what is said, more of it where that is a sentence.
        let of = if ctx.phone { if mine.is_some() { 4 } else { 3 } } else { ((line.width() * 0.55 / step) as usize).clamp(3, 8) };
        let all: Vec<(String, Option<String>)> = std::iter::once((self.day.clone(), mine)).chain(past.iter().map(|d| (d.day.clone(), Some(fmt_solve(d.time_ms as u64, d.penalty))))).take(of).collect();
        let n = all.len();
        for (i, (day, time)) in all.into_iter().enumerate() {
            let on = self.look.as_ref().unwrap_or(&self.day) == &day;
            let name = day.rsplit('-').next().unwrap_or_default().trim_start_matches('0').to_string();
            let r = press(if on { Look::Primary } else { Look::Soft }, vec![Bit::Text(name, 15.0, 600, if on { on_acc() } else { ink2() })]).padding(0.0, 0.0).opacity(k).id(("daily-day", i)).show_at(ui, place(i));
            let r = kit::hint(r, time.map_or_else(|| date::short_of(&day), |time| format!("{} · {time}", date::short_of(&day))));
            if r.clicked() && !on { out.push(Msg::Look(Some(day))) }
        }
        end(n)
    }

    /// The day's field where the timer has its last solves: a column for each time, as long as they are many there, those one
    /// beats brighter than those one does not. They stand over the panel where the window stands up, and lie beside it else.
    /// One's own is the panel's: it goes over the others, as far from what is left of them as they are from each other.
    fn columns(&self, ui: &mut Ui, l: &Rest, told: &Told, room: Rect, a: f32) {
        let f = self.field(told, l);
        let (gap, id, ctx) = (block::gap(), egui::Id::unique("daily-columns"), ui.ctx().clone());
        // Their places are there while they are on their way, once that lasts.
        let some = f.columns.iter().any(|c| c.count > 0) || self.look.is_none() && self.daily_board.is_none() && !self.soon();
        let there = kit::glide(&ctx, id.with("there"), some as u8 as f32, Some(some as u8 as f32), Spring::quick).clamp(0.0, 1.0);
        // Where one's own is, on its way from a day's to another's.
        let mut slot = self.slot.get();
        let shown = block::tab().is_positive();
        if let Some(i) = f.mine { if shown && !crate::turn::arrives() { slot.to(i as f32) } else { slot.set(i as f32) } }
        let dt = ui.input(|i| i.stable_dt).min(1.0 / 20.0);
        let mut moving = slot.step(dt);
        self.slot.set(slot);
        let mut lengths: Vec<Spring> = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        let fresh = crate::turn::arrives() || lengths.len() != l.of;
        lengths.resize(l.of, Spring::smooth(0.0));
        for (s, c) in lengths.iter_mut().zip(&f.columns) {
            if fresh { s.set(c.share) } else if some { s.to(c.share) }
            moving |= s.step(dt);
        }
        if moving { ctx.request_repaint() }
        ui.data_mut(|d| d.insert_temp(id, lengths.clone()));
        let a = a * there;
        if a < 0.01 || !some { return }
        let (all, tab, pad) = (block::painter(ui), block::tab(), block::pad(false).x);
        let (clear, clip) = (tab.expand(gap - 0.5), all.clip_rect());
        let edge = room.bottom() - l.high;
        // As the last solves are written there.
        let size = if l.beside { (l.each * 0.33).clamp(17.0, 34.0) } else if kit::phone() { 13.0 } else { 16.0 };
        let long = f.columns.iter().map(|c| crate::press::width(ui, &c.label, size, 600)).fold(1.0, f32::max);
        let size = size * ((l.each - 6.0) / long).min(1.0).max(if l.beside { 1.0 } else { 0.0 });
        for (i, (c, s)) in f.columns.iter().zip(&lengths).enumerate() {
            let (at, long) = ((l.each + gap) * i as f32, l.long(s.value.max(0.0)));
            let r = if l.beside { Rect::from_min_size(pos2(room.right() + pad - l.most, edge + at), vec2(long, l.each)) } else { Rect::from_min_size(pos2(room.left() - pad + at, edge - gap - long), vec2(l.each, long)) };
            let mine = if shown && f.mine.is_some() { (1.0 - (slot.value - i as f32).abs()).clamp(0.0, 1.0) } else { 0.0 };
            // Those slower than one's own are beaten.
            let tone = if c.count == 0 { 0.06 } else if f.mine.is_none_or(|m| i > m) { TONES[2] } else { 0.18 };
            let tone = kit::glide(&ctx, id.with(("tone", i)), tone, Some(tone), Spring::smooth);
            let colour = fade(shade_of(if l.beside { 0.1 } else { tone }), a);
            let round = l.round();
            let pebble = |r: Rect, colour: Color| {
                if !tab.is_positive() || !clear.intersects(r) { return crate::surface::fill(&all, r, round, colour) }
                let parts = if l.beside { [clip.with_max_y(clear.top()), clip.with_min_y(clear.bottom()), Rect::NOTHING] } else { [clip.with_max_x(clear.left()), clip.with_min_x(clear.right()), Rect::from_min_max(pos2(clear.left(), clip.top()), pos2(clear.right(), clear.top()))] };
                for part in parts { if part.intersects(r) { crate::surface::fill(&all.with_clip_rect(part), r, round, colour) } }
            };
            pebble(r, colour);
            // Lying down, it is as long as the panel's half and filled by how many they are.
            if l.beside && mine < 1.0 && s.value > 0.002 {
                // Never ending under what is written: past the time, short of how many they are, or whole.
                let (from, to) = (l.round() * 0.8 + crate::press::width(ui, &c.label, size, 600) + size * 0.8, r.width() - pad - crate::press::width(ui, &many(c.count), size * 0.74, 500) - size * 0.8);
                let full = r.with_max_x(r.left() + if s.value > 0.995 { r.width() } else { from + (to - from).max(0.0) * s.value });
                pebble(full, fade(shade_of(tone), a * (1.0 - mine)));
            }
            // What time it is of, and, where it lies down, how many they are.
            let ink = |k: f32| fade(mix(mix(shade_of(tone), on_shade(tone), if c.count == 0 { 0.5 } else { k }), on_block_if(true, if k < 1.0 { ink2 } else { ink }), mine), a);
            let ((label, count), k) = kit::changed(&ctx, id.with(("said", i)), c.label.clone(), (c.label.clone(), c.count));
            if l.beside {
                let side = l.round() * 0.8;
                crate::press::label_at(&all, pos2(r.left() + side, r.center().y), Align2::LEFT_CENTER, label, size, 600, fade(ink(1.0), k));
                crate::press::label_at(&all, pos2(r.right() - pad, r.center().y), Align2::RIGHT_CENTER, many(count), size * 0.74, 500, fade(ink(0.72), k));
            } else {
                crate::press::label_at(&all, pos2(r.center().x, r.bottom() - l.least / 2.0), Align2::CENTER_CENTER, label, size, 600, fade(ink(1.0), k));
            }
        }
    }
}

/// The two sides of the lobby: how high one's own stands from the panel's foot, and how much of that its arm has; how wide it
/// is over it, at rest and now; how large one's level is written, how tall the records under it are; whether the other's
/// side lists the duels played.
struct Sides {
    upright: bool,
    low: bool,
    tall: f32,
    arm: f32,
    still: f32,
    mine: f32,
    size: f32,
    figures: f32,
    lists: bool,
}

/// What is left between what lies on the panel, as in the timer.
const APART: f32 = 30.0;

/// The daily's measures: the first ones are the timer's. `there`: the field has its room; how many columns it has, how
/// wide each is, how long the least and the most of them are. `apart`: without a field, the figures have its half.
struct Rest {
    big: f32,
    high: f32,
    beside: bool,
    low: bool,
    wide: f32,
    figures: f32,
    there: bool,
    of: usize,
    each: f32,
    least: f32,
    most: f32,
    apart: bool,
}

impl Rest {
    /// How long a column is that has `share` of the most there are.
    fn long(&self, share: f32) -> f32 { self.least + (self.most - self.least) * share }
    /// How round their ends are: all alike, the least of them half a circle.
    fn round(&self) -> f32 { self.each.min(self.least) / 2.0 }
}

/// What the daily tells of a day.
struct Told<'a> {
    board: Option<&'a Board>,
    place: Option<daily::Place>,
    /// How many are in it, once known.
    total: Option<u32>,
    unranked: bool,
}

/// A column of the field: how many are in it, how much of the most that is, the time it is of.
#[derive(Clone, Debug, Default)]
struct Column {
    share: f32,
    count: u32,
    label: String,
}

/// The field in columns, and the one of one's own time.
#[derive(Clone, Debug, Default)]
struct Field {
    columns: Vec<Column>,
    mine: Option<usize>,
}

/// The server's field in `of` columns: several of its steps in one where they are more, the times around it where they are
/// less. Empty while it is not known, or while no one is in it.
fn field(told: &Told, of: usize, unit: &str) -> Field {
    let empty = Field { columns: vec![Column::default(); of], mine: None };
    let Some(b) = told.board.filter(|b| b.buckets.counts.iter().any(|c| *c > 0) && b.buckets.width > 0.0) else { return empty };
    let Buckets { from, width, counts: all } = &b.buckets;
    // Each begins on a round time: 12 rather than 11 where they are of two seconds.
    let at = |by: usize, i: usize| ((from / width).round() as usize + i) / by;
    let by = (1..).find(|by| at(*by, all.len() - 1) - at(*by, 0) < of).unwrap_or(1);
    let (first, step) = (at(by, 0), width * by as f64);
    let mut counts = vec![0; at(by, all.len() - 1) - first + 1];
    for (i, c) in all.iter().enumerate() { counts[at(by, i) - first] += c }
    // In the middle, but never under no time at all.
    let before = ((of - counts.len()) / 2).min(first);
    let last = before + counts.len() - 1;
    // A handful does not stand as high as a crowd.
    let most = counts.iter().copied().max().unwrap_or(1).max(4) as f32;
    let columns = (0..of).map(|i| {
        let count = i.checked_sub(before).and_then(|i| counts.get(i)).copied().unwrap_or(0);
        // The slowest of a large field are all in its last step.
        let label = seconds(step * (first - before + i) as f64, unit) + if i == last && b.total.saturating_sub(b.dnf) > 20 { "+" } else { "" };
        Column { share: count as f32 / most, count, label }
    }).collect();
    let mine = told.place.as_ref().and_then(|p| effective(p.time_ms as u64, p.penalty)).map(|ms| ((ms / step).floor() as usize).saturating_sub(first - before).min(last));
    Field { columns, mine }
}

fn many(count: u32) -> String { if count == 0 { String::new() } else { qbix_core::i18n::plural(count as usize, "{0} player", "{0} players") } }

/// A round time as short as it can be told, `unit` after its seconds: "12 s", "12.5 s", "1:20".
fn seconds(ms: f64, unit: &str) -> String {
    let ms = ms.round() as u64;
    let (whole, rest) = (ms / 1000, ms % 1000);
    let part = if rest == 0 { String::new() } else if rest % 100 == 0 { format!(".{}", rest / 100) } else { format!(".{:02}", rest / 10) };
    if whole >= 60 { format!("{}:{:02}{part}", whole / 60, whole % 60) } else { format!("{whole}{part}{unit}") }
}

/// Whether the window stands up: a phone, or a tablet with no room for two sides beside each other.
fn upright(ctx: &Ctx) -> bool { ctx.phone || ctx.height >= 560.0 && ctx.width < 1000.0 && ctx.width <= ctx.height }

/// What the shell has over a page and under its panel (`tabs`: the section's pages have a line of their own on a tablet
/// that stands up).
fn shell_room(ctx: &Ctx, tabs: bool) -> (f32, f32) {
    if ctx.phone { return (40.0, 134.0) }
    if ctx.height < 480.0 { return (56.0, 60.0) }
    (80.0 + if tabs && ctx.width < 900.0 && ctx.height > ctx.width { 54.0 } else { 0.0 }, 76.0)
}

/// Whether a race has its chat on the other's side; else it is in a sheet.
fn talks(ctx: &Ctx) -> bool { !ctx.phone && ctx.height >= 480.0 }

/// The puzzle of an event (the 3×3 of its blindfolded one).
pub fn puzzle_of(event: &str) -> String { qbix_core::puzzles::event(event).map_or_else(|| event.into(), |e| e.puzzle.clone()) }

/// How much larger than in a usual window the words of a page are in a tall one, as in the timer.
fn grown(ctx: &Ctx) -> f32 { if upright(ctx) { 1.0 } else { (ctx.height / 900.0).clamp(1.0, 1.6) } }

/// How much of a wide page's height a puzzle's scramble has, over the panel, as in the timer.
fn moves_room(ctx: &Ctx, puzzle: &str) -> f32 {
    if matches!(puzzle, "666" | "777" | "minx") { return ctx.height * if puzzle == "777" { 0.3 } else { 0.26 } }
    let (low, grown) = (ctx.height < 480.0, grown(ctx));
    // About how long it is on one line.
    let length = match puzzle { "444" => 2300.0, "555" => 3000.0, "sq1" => 1300.0, "clock" => 1200.0, _ => 1040.0 };
    let lines = (length * 0.8 * grown / (ctx.width - 2.0 * kit::margin())).ceil().clamp(1.0, 3.0);
    lines * if low { 34.0 } else { 46.0 } * grown + 6.0 + block::pad(low).y
}

/// A scramble on the ground, from side to side of `room` as the timer has it, or what is `said` in its place. `at_once`:
/// another takes its place unseen. Answers how low it goes.
#[allow(clippy::too_many_arguments)]
fn moves(ui: &Ui, ctx: &Ctx, id: &str, room: Rect, said: String, scramble: bool, a: f32, at_once: bool) -> f32 {
    let ((said, scramble), k) = kit::relay(ui.ctx(), egui::Id::unique(id), said.clone(), (said, scramble), at_once);
    if said.is_empty() { return room.top() }
    let long = said.len() > 180;
    let most = if ctx.phone { if long { 17.0 } else { 27.0 } } else if long { 26.0 } else if upright(ctx) { 38.0 } else { 32.0 } * grown(ctx);
    let g = if scramble { kit::moves(ui, &said, most, vec2(room.width(), room.height().max(20.0))) } else { crate::press::galley(ui, said, most * 0.8, 500, Color::WHITE, room.width()) };
    let y = room.top() + g.size().y;
    ui.painter().galley_with_override_text_color(room.min, g, fade(ink2(), a * k).into());
    y
}

/// Where a large time lies: at rest, its left and its middle and the width it has; as it runs, the middle it goes to and the
/// width it may take.
#[derive(Clone, Copy)]
struct Timed {
    big: f32,
    rest: Pos2,
    wide: f32,
    run: Pos2,
    most: f32,
    /// Those are where it ends, not its middle.
    foot: bool,
}

/// The large time of a page, as the timer's: one told gives its place to the next; one that runs goes to its middle, larger.
/// Answers how low it goes.
fn timed(ui: &Ui, id: &str, digits: String, phase: Phase, focus: f32, at: Timed, colour: impl Fn() -> Color) -> f32 {
    const GROWN: f32 = 1.14;
    let running = matches!(phase, Phase::Running | Phase::Holding | Phase::Ready);
    let was = egui::Id::unique((id, "ran"));
    let ran = ui.data(|d| d.get_temp::<bool>(was)).unwrap_or_default();
    ui.data_mut(|d| { d.insert_temp(was, phase == Phase::Running); });
    let (digits, shown) = kit::relay(ui.ctx(), egui::Id::unique(id), if running { String::new() } else { digits.clone() }, digits, phase == Phase::Running || ran);
    let f = focus.clamp(0.0, 1.0);
    let w = kit::digits_width_even(ui, &digits, 100.0, f);
    let size = (at.big * (1.0 + (GROWN - 1.0) * f)).min(100.0 * (at.wide + (at.most - at.wide) * f) / w.max(1.0));
    let up = if at.foot { size * 0.37 } else { 0.0 };
    let run = pos2(at.run.x - w * size / 200.0, at.run.y);
    let place = at.rest + (run - at.rest) * f - vec2(0.0, up);
    // On the move it is the largest it gets, made smaller.
    let from = if f > 0.0 || kit::fine(ui.ctx()) { at.big * GROWN } else { size };
    if f == 0.0 && !running { kit::digits_ready(ui, [at.big * GROWN, if kit::fine(ui.ctx()) { at.big * GROWN } else { at.big }]) }
    kit::digits_from(ui, place, &digits, from, size / from, f, || fade(colour(), shown));
    place.y + size * 0.37
}

/// While a solve runs the whole window is the pad: a press stops it wherever it lands, on a faded button too, which it
/// does not press.
pub fn whole_pad<'a, M: 'a>(stop: M) -> crate::page::Piece<'a, M> {
    piece(move |ui: &mut Ui, out: &mut Vec<M>| {
        ui.interact(ui.ctx().viewport_rect(), egui::Id::unique("whole-pad"), egui::Sense::click());
        if ui.input(|i| i.pointer.any_pressed()) { out.push(stop) }
    })
}

/// A side of a race: its name, what it does now, how many solves it has won, its solves (their names, their times, whether
/// each is won).
pub struct Player {
    pub name: String,
    pub state: String,
    pub won: usize,
    pub times: Vec<(String, String, bool)>,
}

/// What the page of a race tells: the two sides, one's own first, and how far that one is ahead; the scramble to solve or
/// what is said in its place (`scramble` tells which); how to begin; the time, or how it ended.
pub struct Facing {
    pub id: &'static str,
    pub lead: f32,
    pub sides: [Player; 2],
    pub said: String,
    pub scramble: bool,
    /// The puzzle it is of.
    pub puzzle: String,
    pub hint: String,
    pub time: String,
    pub verdict: Option<(String, fn() -> Color)>,
    pub phase: Phase,
    pub focus: f32,
    pub hold: f32,
    pub ready: f32,
}

/// How the page of a race is shared: the parts of a side from its top down (its name, the time, its solves, the buttons) and
/// what is left between them; how tall one's own is; how wide the other's is beside it, or how tall over it.
struct Faced {
    upright: bool,
    low: bool,
    pad: egui::Vec2,
    head: f32,
    figures: f32,
    between: f32,
    big: f32,
    mine: f32,
    theirs: f32,
}

/// How far a line of the app's face begins over its foot, and how tall its capitals are, to its size.
const ASCENT: f32 = 0.95;
const CAPITAL: f32 = 0.7;

/// How far under a side's margin its name is: on a phone, whose margins are narrow, clear of the round corner beside it.
fn clear() -> f32 { if kit::phone() { 8.0 } else { 0.0 } }

/// How tall the buttons at a side's foot are.
const FOOT: f32 = 44.0;

fn faced(ctx: &Ctx, lead: f32, puzzle: &str) -> Faced {
    let (upright, low) = (upright(ctx), ctx.height < 480.0);
    let (pad, gap, room) = (block::pad(low), block::gap(), ctx.width - 2.0 * kit::margin());
    let tight = ctx.phone && ctx.height < 720.0;
    let grown = grown(ctx);
    let (head, figures, between) = if low { (30.0, 40.0, 8.0) } else if tight { (34.0, 42.0, 10.0) } else if ctx.phone { (42.0, 50.0, 16.0) } else { (48.0 * grown, 62.0 * grown, 20.0 * grown) };
    let parts = 2.0 * pad.y + head + figures + FOOT + 3.0 * between;
    let (over, under) = shell_room(ctx, false);
    if upright {
        // The longest scrambles take some of the time's height.
        let long = matches!(puzzle, "555" | "666" | "777" | "minx");
        let big = (room / 2.08).min(ctx.height * if tight { 0.17 } else { 0.21 }) * if long && ctx.phone { 0.74 } else { 1.0 };
        let mine = parts + big * 0.74;
        // On a tablet the other's side has the chat, and the room the scramble leaves.
        let theirs = if ctx.phone { 2.0 * pad.y + head + between + figures } else { ctx.height - over - under - 110.0 - gap - mine };
        return Faced { upright, low, pad, head, figures, between, big, mine, theirs };
    }
    let whole = room + 2.0 * pad.x;
    let mine = ctx.height - over - under - moves_room(ctx, puzzle);
    // Two halves; one's own gains ground as one leads.
    let theirs = whole * if low { 0.4 } else { 0.47 } - lead.clamp(-3.0, 3.0) * whole * 0.012;
    // In a low window the time has the line of one's name too, which goes to its end.
    let free = mine - parts + if low { head + between } else { 0.0 };
    let big = (free / 0.74 * 0.84).min((whole - theirs - gap - 2.0 * pad.x) / 2.24).min(ctx.height * 0.36).max(48.0);
    Faced { upright, low, pad, head, figures, between, big, mine, theirs }
}

/// The panel under a race: one's own side.
pub fn facing_block(ctx: &Ctx, lead: f32, puzzle: &str) -> Block {
    let l = faced(ctx, lead, puzzle);
    Block { aside: if l.upright { 0.0 } else { l.theirs + block::gap() }, ..Block::tall(l.mine - l.pad.y) }
}

/// The page of a race: the scramble on the ground, then one's own side, the page's panel, with the time, and the other's
/// beside it, or over it where the window stands up. What they have in common is on the same lines. `pad` is what a press and
/// its end ask for; `foot` draws the buttons of one's own side, given how to begin where that is said there; `talk` has what
/// is left of the other's side, and the line at its foot.
pub fn facing<M: Clone>(ui: &mut Ui, ctx: &Ctx, f: Facing, pad: Option<(M, M)>, out: &mut Vec<M>, foot: impl FnOnce(&mut Ui, String, &mut Vec<M>), talk: impl FnOnce(&mut Ui, Rect, &mut Vec<M>)) {
    let l = faced(ctx, f.lead, &f.puzzle);
    let (room, panel, gap) = (kit::rest(ui), block::panel(), block::gap());
    let theirs = if l.upright { Rect::from_min_max(pos2(panel.left(), panel.top() - gap - l.theirs), pos2(panel.right(), panel.top() - gap)) } else { Rect::from_min_max(pos2(panel.right() + gap, panel.top()), pos2(room.right() + l.pad.x, panel.bottom())) };
    let a = (1.0 - f.focus).clamp(0.0, 1.0);
    // All of the page is the pad, but for the side one writes on.
    if let Some((press, release)) = pad {
        let (began, ended) = kit::hold(ui, room.expand2(l.pad), f.id);
        if began { out.push(press) }
        if ended { out.push(release) }
        if talks(ctx) { ui.interact(theirs, egui::Id::unique((f.id, "theirs")), egui::Sense::click()); }
    }
    let top = room.top() + if ctx.phone { 10.0 } else { 6.0 };
    let under = if l.upright { theirs.top() - 14.0 - if f.hint.is_empty() { 0.0 } else { 26.0 } } else { panel.top() - l.pad.y + 6.0 };
    let y = moves(ui, ctx, &format!("{}-moves", f.id), Rect::from_min_max(pos2(room.left(), top), pos2(room.right(), under)), f.said, f.scramble, a, a < 0.5);
    let hint = if l.upright {
        let (hint, k) = swap::said(ui, (f.id, "hint"), f.hint);
        crate::press::label_at(ui.painter(), pos2(room.left(), y + 8.0), Align2::LEFT_TOP, hint, 15.0, 500, fade(ink3(), k * a));
        String::new()
    } else { f.hint };
    let [me, other] = f.sides;
    // What lies on a panel goes no nearer to its sides than the page's words to the window's.
    let c = Rect::from_min_max(pos2(room.left(), panel.top() + l.pad.y), pos2(panel.right() - l.pad.x, panel.bottom() - l.pad.y));
    let row = Rect::from_min_max(pos2(c.left(), c.bottom() - FOOT), c.max);
    let solves = |c: Rect, foot: bool| { let y = c.bottom() - if foot { FOOT + l.between } else { 0.0 }; Rect::from_min_max(pos2(c.left(), y - l.figures), pos2(c.right(), y)) };
    let d = theirs.shrink2(l.pad);
    on_tone(2, || {
        crate::surface::fill(&block::painter(ui), theirs, block::round(), shade_of(TONES[2]));
        let line = solves(d, talks(ctx));
        player(ui, (f.id, 1), other, Rect::from_min_max(pos2(d.left(), d.top() + clear()), pos2(d.right(), d.top() + l.head)), false, line);
        if talks(ctx) {
            let between = Rect::from_min_max(pos2(d.left(), d.top() + l.head + l.between), pos2(d.right(), line.top() - l.between));
            kit::place(ui, between, Align::Min, |ui| talk(ui, Rect::from_min_max(pos2(d.left(), d.bottom() - FOOT), d.max), out));
        }
    });
    let line = solves(c, true);
    let (from, to) = (if l.low { c.top() } else { c.top() + l.head }, line.top());
    on_block_if(true, || {
        player(ui, (f.id, 0), me, Rect::from_min_max(pos2(c.left(), c.top() + clear()), pos2(c.right(), c.top() + l.head)), l.low, line);
        // The time, or how it ended.
        let over = f.verdict.is_some();
        let ((verdict, colour), k) = kit::changed(ui.ctx(), egui::Id::unique((f.id, "verdict")), over, f.verdict.unwrap_or((String::new(), ink)));
        if !verdict.is_empty() {
            let size = l.big * 0.62;
            let size = size * (c.width() / crate::press::width(ui, &verdict, size, 600).max(1.0)).min(1.0);
            crate::press::label_at(ui.painter(), pos2(c.left(), (from + to) / 2.0), Align2::LEFT_CENTER, verdict, size, 600, fade(colour(), k));
        } else {
            let at = Timed { big: l.big, rest: pos2(c.left(), (from + to) / 2.0), wide: c.width(), run: pos2(c.center().x, (from + to) / 2.0), most: c.width(), foot: false };
            timed(ui, &format!("{}-time", f.id), f.time, f.phase, f.focus, at, || fade(mix(mix(ink(), bad(), f.hold), ok(), f.ready), k));
        }
        if f.phase == Phase::Running { crate::press::label_at(ui.painter(), row.center(), Align2::CENTER_CENTER, kit::pad_hint(ui, f.phase), 16.0, 500, fade(ink3(), f.focus)); }
        kit::place(ui, row, Align::Min, |ui| swap::swap(ui, (f.id, "foot"), over, None, |ui| {
            ui.multiply_opacity(a);
            ui.allocate_ui_with_layout(row.size(), egui::Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                foot(ui, hint, out)
            })
        }));
    });
}

/// A side of a race: its name and what it does now, at the `end` of its line or at its beginning, how many solves it has won
/// at that end, then its solves on `line`, those won in full ink.
fn player(ui: &Ui, id: (&str, usize), p: Player, head: Rect, end: bool, line: Rect) {
    let name = if kit::phone() || head.height() < 40.0 { 18.0 } else { 20.0 * head.height() / 48.0 };
    let (won, k) = swap::said(ui, (id, "won"), p.won.to_string());
    let large = head.height() / CAPITAL * 0.86;
    // Their capitals begin at the side's own margin, as far from its top as from its left.
    let score = crate::press::label_at(ui.painter(), pos2(head.right(), head.top() + 0.35 * large), Align2::RIGHT_CENTER, won, large, 600, fade(ink(), k));
    let (state, k) = swap::said(ui, (id, "state"), p.state);
    let small = name - 3.0;
    let state = crate::press::galley(ui, state, small, 500, fade(ink2(), k), f32::INFINITY);
    let left = score.left() - 16.0 - head.left() - if state.size().x > 0.0 { state.size().x + 12.0 } else { 0.0 };
    let who = crate::press::galley1(ui, p.name, name, 600, ink(), left.max(40.0));
    // On one line.
    let from = if end { score.left() - 16.0 - who.size().x - if state.size().x > 0.0 { state.size().x + 12.0 } else { 0.0 } } else { head.left() };
    let (x, foot) = (from + who.size().x + 12.0, head.top() + CAPITAL * name);
    ui.painter().galley(pos2(from, foot - ASCENT * name), who, egui::Color32::WHITE);
    ui.painter().galley(pos2(x, foot - ASCENT * small), state, egui::Color32::WHITE);
    let w = line.width() / p.times.len().max(1) as f32;
    // All as large as the longest lets them be, one that is not made yet as long as the usual.
    let long = p.times.iter().map(|x| crate::press::width(ui, &x.1, line.height() * 0.5, 600)).fold(crate::press::width(ui, "00.00", line.height() * 0.5, 600), f32::max);
    let size = line.height() * 0.5 * (w * 0.86 / long).min(1.0);
    for (i, (name, time, won)) in p.times.into_iter().enumerate() {
        let strong = kit::glide(ui.ctx(), egui::Id::unique((id, "strong", i)), won as u8 as f32, Some(won as u8 as f32), Spring::smooth).clamp(0.0, 1.0);
        let (time, k) = swap::said(ui, (id, "time", i), time);
        kit::figure_of(ui, Rect::from_min_size(line.min + vec2(w * i as f32, 0.0), vec2(w, line.height())), &name, &time, size, k * (0.6 + 0.4 * strong));
    }
}

/// The buttons at the foot of one's own side while a race goes on: +2 and DNF, put on the last solve and taken off it (`last`
/// is what it has, none when it is not to be corrected), then how to begin and what leaves the race at the end of the line.
#[allow(clippy::too_many_arguments)]
pub fn fixes<M>(ui: &mut Ui, id: &str, hint: String, last: Option<Penalty>, a: f32, correct: impl Fn(Penalty) -> M, quit: (Look, String, M), out: &mut Vec<M>) {
    for (label, p, w) in [("+2", Penalty::Plus2, 52.0), ("DNF", Penalty::Dnf, 60.0)] {
        let on = last == Some(p);
        if press(if on { Look::Primary } else { Look::Soft }, vec![Bit::Text(label.into(), 15.0, 600, if on { on_acc() } else { ink2() })]).width(W::Fixed(w)).height(FOOT).padding(0.0, 0.0).enabled(last.is_some()).opacity(a).id((id, label)).show(ui).clicked() { out.push(correct(p)) }
    }
    let (look, name, m) = quit;
    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
        if kit::button(look, None, name, false).height(FOOT).show(ui).clicked() { out.push(m) }
        let (hint, k) = swap::said(ui, (id, "foot-hint"), hint);
        // Two lines where one does not hold.
        let room = ui.available_rect_before_wrap();
        let room = Rect::from_min_max(room.min + vec2(16.0, 0.0), room.max - vec2(12.0, 0.0));
        let size = if crate::press::width(ui, &hint, 16.0, 500) <= room.width() { 16.0 } else { 13.0 };
        let h = crate::press::galley(ui, hint.as_str(), size, 500, ink3(), room.width()).size().y;
        kit::place(ui, room.with_min_y(room.center().y - h / 2.0), Align::Max, |ui| tx(ui, hint, size, 500, fade(ink3(), k)));
    });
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

    /// A field from the server: times from `from` seconds, `width` seconds a step.
    fn board(from: f64, width: f64, counts: &[u32], mine: Option<f64>) -> Board {
        let place = mine.map(|ms| json!({ "rank": 1, "beats": 0.0, "timeMs": ms, "penalty": "none" }));
        serde_json::from_value(json!({ "day": "", "total": counts.iter().sum::<u32>(), "buckets": { "from": from * 1000.0, "width": width * 1000.0, "counts": counts }, "mine": place, "placed": null })).unwrap()
    }

    #[test]
    fn the_field_stands_in_as_many_columns_as_there_is_room_for() {
        let of = |b: &Board, n: usize| field(&Told { board: Some(b), place: b.mine.clone(), total: Some(b.total), unranked: false }, n, " s");
        // Thirteen steps of a second in eight columns: two seconds each, from an even one; one's own time in its own.
        let b = board(11.0, 1.0, &[1, 4, 8, 8, 5, 8, 2, 1, 0, 1, 0, 0, 2], Some(12_150.0));
        let f = of(&b, 8);
        assert_eq!(f.columns.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["10 s", "12 s", "14 s", "16 s", "18 s", "20 s", "22 s+", "24 s"]);
        assert_eq!(f.columns.iter().map(|c| c.count).collect::<Vec<_>>(), [1, 12, 13, 10, 1, 1, 2, 0]);
        assert_eq!(f.mine, Some(1));
        // Alone, among the times around; one slower than all is with the slowest, one faster than all has its own.
        for (own, at) in [(12_150.0, 2), (99_000.0, 2), (11_950.0, 0), (400.0, 0)] {
            let f = of(&board(12.1, 0.1, &[1], Some(own)), 6);
            assert_eq!((f.columns.len(), f.mine, f.columns.iter().map(|c| c.count).sum::<u32>()), (6, Some(at), 1), "{own}");
        }
        // Nothing before no time at all; no one, no column has anyone.
        assert_eq!(of(&board(0.0, 60.0, &[3, 1], None), 6).columns[1].label, "1:00");
        assert!(of(&board(0.0, 0.0, &[], None), 6).columns.iter().all(|c| c.count == 0));
    }

    #[test]
    fn a_day_before_is_told_and_a_solve_goes_back_to_today() {
        let mut ctx = ctx();
        ctx.store.settings.set_pref("challenges.tab", "daily");
        let mut p = Page::new();
        p.daily_history = Some(vec![serde_json::from_value(json!({ "day": "2026-01-02", "rank": 3, "timeMs": 9000.0, "penalty": "none", "total": 11 })).unwrap()]);
        assert_eq!(p.update(Msg::Look(Some("2026-01-02".into())), &mut ctx).0.len(), 1, "its field is asked for");
        // Its place is known at once, its field when it comes; another event's is not shown.
        let told = p.tells();
        assert_eq!(told.place.map(|p| (p.rank, p.beats)), Some((3, 80.0)));
        let _ = p.update(Msg::Past(("222".into(), "2026-01-02".into()), Ok(board(8.0, 1.0, &[1], None))), &mut ctx);
        assert!(p.tells().board.is_none());
        let _ = p.update(Msg::Past(("333".into(), "2026-01-02".into()), Ok(board(8.0, 1.0, &[1], None))), &mut ctx);
        assert!(p.tells().board.is_some());
        assert!(p.update(Msg::Look(Some("2026-01-02".into())), &mut ctx).0.is_empty(), "known already");
        // A press does not time a scramble that is not today's.
        let _ = p.update(Msg::Press, &mut ctx);
        assert!(p.look.is_none() && !p.timing());
        let _ = p.update(Msg::Press, &mut ctx);
        assert!(p.timing());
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
