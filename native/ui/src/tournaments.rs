//! The tournaments (open, running, finished: registering, the bracket's matches) and a match played live on the app's
//! socket (channel "match"): both players solve the same scrambles, each solve won takes a point, points take sets,
//! sets the match. The match view is shared by the tournaments and the groups' battles.
use crate::challenges::{Facing, Player, facing, facing_block, fixes, puzzle_of};
use crate::ctx::{Ctx, spawn};
use crate::icon;
use crate::kit::{self, tx1};
use crate::page::{Drawer, View, piece};
use crate::press::{Bit, Look, W, press};
use crate::social::{failed, keep, shown};
use crate::spring::Spring;
use crate::shelf::lines;
use crate::swap;
use crate::task::Task;
use crate::task::keyboard::{self, Key, key::Named};
use crate::theme::*;
use egui::{Margin, Ui};
use qbix_core::api::ApiError;
use qbix_core::time::{Penalty, fmt_solve, fmt_time};
use qbix_core::timer::{Phase, Stop, Timer};
use qbix_core::{date, t, tf};
use serde_json::{Value, json};
use std::time::Instant;

#[derive(Debug, Clone)]
pub enum Msg {
    Loaded(Result<Value, ApiError>),
    Open(i64),
    Detail(i64, Result<Value, ApiError>),
    Register(i64, bool),
    Withdraw(i64),
    Done(Result<Value, ApiError>),
    Drawer(bool),
    Play(i64),
    CloseMatch,
    Press,
    Release,
    Penalty(Penalty),
    Forfeit,
    Scrambled(i64, i64, String),
    /// The list asked for again.
    Again,
}

pub fn s(v: &Value, k: &str) -> String { v.get(k).and_then(Value::as_str).unwrap_or("").to_string() }
pub fn n(v: &Value, k: &str) -> i64 { v.get(k).and_then(Value::as_i64).unwrap_or(0) }

/// A match open: its state as the socket last said, and the player's timer.
pub struct Play {
    pub id: i64,
    pub state: Option<Value>,
    pub seat: Option<usize>,
    timer: Timer,
    hold: Spring,
    ready: Spring,
    focus: Spring,
    other: String,
    asked: i64,
    now: Instant,
    pub error: Option<String>,
    /// What the socket said while a time ran.
    held: Vec<Value>,
    /// The solve just made, until the server has it: its number and its time. Sent again if the socket fell meanwhile.
    sent: Option<(i64, Stop)>,
    lost: bool,
}

impl Play {
    pub fn new(id: i64, ctx: &Ctx) -> Self {
        let play = Self { id, state: None, seat: None, timer: Timer::new(false), hold: Spring::quick(0.0), ready: Spring::quick(0.0), focus: Spring::smooth(0.0), other: String::new(), asked: 0, now: qbix_core::clock::now(), error: None, held: vec![], sent: None, lost: false };
        play.join(ctx);
        play
    }

    fn join(&self, ctx: &Ctx) { if let Some(live) = &ctx.live { live.send("match", json!({ "type": "join", "match": self.id })) } }

    /// The socket is up again, or down.
    fn connection(&mut self, up: bool, ctx: &Ctx) {
        self.lost = !up || self.sent.is_some();
        // The scramble given last may be lost with it: it is given again if it is still awaited.
        self.asked = 0;
        if up { self.join(ctx) }
    }

    pub fn leave(&self, ctx: &Ctx) {
        if let Some(live) = &ctx.live { live.send("match", json!({ "type": "leave", "match": self.id })) }
    }

    fn solves(&self) -> Vec<Value> { self.state.as_ref().and_then(|s| s["solves"].as_array().cloned()).unwrap_or_default() }

    /// The solve being played: its number, and whether this player has done it.
    fn current(&self) -> Option<(i64, bool)> {
        let seat = self.seat?;
        let last = self.solves().last().cloned()?;
        let mine = !last["results"][seat].is_null();
        let open = last["results"][0].is_null() || last["results"][1].is_null();
        open.then(|| (n(&last, "number"), mine))
    }

    fn playing(&self) -> bool { self.state.as_ref().is_some_and(|s| matches!(s["status"].as_str(), Some("ready" | "live"))) }

    /// A message of the match channel; a scramble to draw when this player's app gives the next one. Nothing moves while
    /// a time runs: what comes meanwhile is told once it has stopped.
    pub fn live(&mut self, v: &Value, ctx: &Ctx) -> Option<(i64, i64, String)> {
        if v["match"].as_i64() != Some(self.id) && v["match"]["id"].as_i64() != Some(self.id) { return None }
        if self.timing() {
            self.held.push(v.clone());
            return None;
        }
        self.told(v, ctx)
    }

    /// What was held while a time ran, once none does.
    fn late(&mut self, ctx: &Ctx) -> Option<(i64, i64, String)> {
        if self.timing() || self.held.is_empty() { return None }
        std::mem::take(&mut self.held).iter().filter_map(|v| self.told(v, ctx)).last()
    }

    fn told(&mut self, v: &Value, ctx: &Ctx) -> Option<(i64, i64, String)> {
        match v["type"].as_str().unwrap_or("") {
            "state" => {
                let m = v["match"].clone();
                let me = ctx.store.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                self.seat = m["players"].as_array().and_then(|p| p.iter().position(|x| x["id"].as_str() == Some(&me)));
                self.state = Some(m);
                self.error = None;
                // Their solve is made, or they are gone: they are at rest, though an app may not say so.
                if let (Some(seat), Some(m)) = (self.seat, &self.state) && (self.solves().last().is_none_or(|l| !l["results"][1 - seat.min(1)].is_null()) || m["present"][1 - seat.min(1)] == false) { self.other.clear() }
                match (self.sent, self.current()) {
                    (Some((number, stop)), Some((now, false))) if number == now => if std::mem::take(&mut self.lost) { self.tell(number, stop, ctx) },
                    _ => self.sent = None,
                }
                if self.sent.is_none() && self.timer.phase == Phase::Stopped && self.current().is_none_or(|c| !c.1) { self.timer.reset() }
                // The first player's app gives the next scramble (the second's when the first is away).
                let present = self.state.as_ref().map(|s| [s["present"][0].as_bool().unwrap_or(true), s["present"][1].as_bool().unwrap_or(true)]).unwrap_or([true, true]);
                let giver = if present[0] { 0 } else { 1 };
                if self.playing() && self.current().is_none() && self.seat == Some(giver) {
                    let next = self.solves().len() as i64 + 1;
                    if self.asked < next {
                        self.asked = next;
                        let event = self.state.as_ref().map(|s| s["event"].as_str().unwrap_or("333").to_string()).unwrap_or_default();
                        return Some((self.id, next, event));
                    }
                }
            }
            "timer" => if v["seat"].as_u64().map(|x| x as usize) != self.seat { self.other = v["phase"].as_str().unwrap_or("idle").into() },
            "error" => self.error = v["message"].as_str().map(String::from),
            _ => {}
        }
        None
    }

    fn send(&self, ctx: &Ctx, body: Value) {
        if let Some(live) = &ctx.live {
            let mut body = body;
            body["match"] = json!(self.id);
            live.send("match", body);
        }
    }

    pub fn step(&mut self, dt: f32, now: Instant, ctx: &Ctx) -> bool {
        self.now = now;
        let moving = self.hold.step(dt) | self.ready.step(dt) | self.focus.step(dt);
        let was = self.timer.phase;
        if let Some(stop) = self.timer.tick(now) { self.stopped(stop, ctx) } else if self.timer.phase != was { self.timer_phase(ctx) }
        moving || self.timer.needs_ticks()
    }

    fn stopped(&mut self, stop: Stop, ctx: &Ctx) {
        if let Some((number, _)) = self.current() {
            self.tell(number, stop, ctx);
            self.sent = Some((number, stop));
        }
        self.timer_phase(ctx);
    }

    fn tell(&self, number: i64, stop: Stop, ctx: &Ctx) {
        self.send(ctx, json!({ "type": "solve", "number": number, "ms": stop.ms.max(10) }));
        if stop.penalty != Penalty::None { self.send(ctx, json!({ "type": "penalty", "number": number, "penalty": stop.penalty })) }
    }

    fn timer_phase(&mut self, ctx: &Ctx) {
        let phase = match self.timer.phase {
            Phase::Holding => "holding",
            Phase::Ready => "ready",
            Phase::Running => "running",
            _ => "idle",
        };
        self.hold.to((self.timer.phase == Phase::Holding) as u8 as f32);
        self.ready.to((self.timer.phase == Phase::Ready) as u8 as f32);
        self.focus.to((self.timer.phase == Phase::Running) as u8 as f32);
        self.send(ctx, json!({ "type": "timer", "phase": phase }));
    }

    pub fn press(&mut self, ctx: &Ctx) {
        if self.current().is_some_and(|c| !c.1) && self.sent.is_none() || self.timer.phase == Phase::Running {
            if let Some(stop) = self.timer.press(qbix_core::clock::now()) { self.stopped(stop, ctx) }
            self.timer_phase(ctx);
        }
    }

    pub fn release(&mut self, ctx: &Ctx) {
        if let Some(stop) = self.timer.release(qbix_core::clock::now()) { self.stopped(stop, ctx) }
        self.timer_phase(ctx);
    }

    pub fn let_go(&mut self, ctx: &Ctx) {
        if !matches!(self.timer.phase, Phase::Holding | Phase::Ready) { return }
        self.timer.cancel();
        self.timer_phase(ctx);
    }

    pub fn penalty(&mut self, p: Penalty, ctx: &Ctx) {
        let Some(seat) = self.seat else { return };
        if let Some(last) = self.solves().last() {
            let cur = last["results"][seat]["penalty"].as_str().unwrap_or("none");
            let p = if serde_json::to_value(p).ok().and_then(|v| v.as_str().map(String::from)).as_deref() == Some(cur) { Penalty::None } else { p };
            self.send(ctx, json!({ "type": "penalty", "number": n(last, "number"), "penalty": p }));
        }
    }

    pub fn forfeit(&self, ctx: &Ctx) { self.send(ctx, json!({ "type": "forfeit" })) }

    pub fn scramble(&self, ctx: &Ctx, number: i64, text: String) { self.send(ctx, json!({ "type": "scramble", "number": number, "text": text })) }

    pub fn key(&mut self, event: &keyboard::Event, ctx: &Ctx) {
        match event {
            keyboard::Event::KeyPressed { repeat: false, key, .. } if self.timer.phase == Phase::Running || *key == Key::Named(Named::Space) => self.press(ctx),
            keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. } => self.let_go(ctx),
            keyboard::Event::KeyReleased { key: Key::Named(Named::Space), .. } => self.release(ctx),
            _ => {}
        }
    }

    fn timing(&self) -> bool { matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready) }

    /// How much of what is around the solve shows.
    fn chrome(&self) -> f32 { (1.0 - self.focus.value).clamp(0.0, 1.0) }

    /// Who plays it, once known.
    fn title(&self) -> String { self.state.as_ref().map_or_else(|| t("Match"), |m| format!("{} vs {}", m["players"][0]["username"].as_str().unwrap_or("?"), m["players"][1]["username"].as_str().unwrap_or("?"))) }

    fn puzzle(&self) -> String { puzzle_of(self.state.as_ref().and_then(|m| m["event"].as_str()).unwrap_or("333")) }

    /// How many points one's own side is ahead.
    fn lead(&self) -> f32 {
        let Some(m) = &self.state else { return 0.0 };
        let points = |i: usize| if matches!(m["status"].as_str(), Some("done" | "cancelled")) { tally(m)[i] } else { m["score"]["points"][i].as_i64().unwrap_or(0) };
        let mine = self.seat.unwrap_or(0).min(1);
        (points(mine) - points(1 - mine)) as f32
    }

    /// The match: the two sides, one's own the pad to solve on, the solves played. The messages of the pad and the fixes are
    /// the caller's.
    pub fn view<M: Clone>(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<M>, press_m: M, release_m: M, penalty_m: impl Fn(Penalty) -> M, forfeit: M, close: M) {
        swap::fold(ui, "match", self.state.is_some(), |ui| {
            let Some(m) = &self.state else {
                return kit::middle(ui, "joining", |ui| match &self.error {
                    Some(e) => kit::empty(ui, t("Match"), e.clone()),
                    None => swap::waiting(ui, t("Joining the match…")),
                });
            };
            self.playing_view(ui, ctx, m, out, press_m, release_m, penalty_m, forfeit, close)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn playing_view<M: Clone>(&self, ui: &mut Ui, ctx: &Ctx, m: &Value, out: &mut Vec<M>, press_m: M, release_m: M, penalty_m: impl Fn(Penalty) -> M, forfeit: M, close: M) {
        let players: Vec<String> = (0..2).map(|i| m["players"][i]["username"].as_str().unwrap_or("?").to_string()).collect();
        let score = &m["score"];
        let status = m["status"].as_str().unwrap_or("");
        // The points are those of the set being played: once the match is over, what it ended on.
        let sets = |i: usize| score["sets"][i].as_i64().unwrap_or(0);
        let points = |i: usize| if matches!(status, "done" | "cancelled") { tally(m)[i] } else { score["points"][i].as_i64().unwrap_or(0) };
        let solves = self.solves();
        let current = self.current();
        let time = |r: &Value| r.as_object().map(|r| fmt_solve(r.get("ms").and_then(Value::as_f64).unwrap_or(0.0) as u64, serde_json::from_value(r.get("penalty").cloned().unwrap_or(json!("none"))).unwrap_or_default()));
        let result = |x: &Value, k: usize| time(&x["results"][k]).unwrap_or_else(|| "–".into());
        let (over, watching) = (matches!(status, "done" | "cancelled"), self.seat.is_none());
        // One's own side first, on the page's colour: the points of the set being played, the last times.
        let mine_first = self.seat.unwrap_or(0).min(1);
        let from = solves.len().saturating_sub(5);
        let mut rules = format!("{} · {}", crate::challenges::label_of(&s(m, "event")), tf("first to {0}", &[&n(m, "points")]));
        if n(m, "sets") > 1 { rules += &format!(" · {} {} – {}", t("Sets"), sets(mine_first), sets(1 - mine_first)) }
        let sides = [mine_first, 1 - mine_first].map(|p| {
            let state = if Some(p) == self.seat { String::new() } else if m["present"][p].as_bool() == Some(false) && !over { t("Away") } else if self.other == "running" { t("solving") } else { String::new() };
            let mut times: Vec<(String, String, bool)> = solves.iter().enumerate().skip(from).map(|(i, x)| ((i + 1).to_string(), result(x, p), x["winner"].as_i64() == Some(p as i64))).collect();
            for i in times.len()..5 { times.push(((from + i + 1).to_string(), "–".into(), false)) }
            Player { name: players[p].clone(), state, won: points(p).max(0) as usize, times }
        });
        let verdict = over.then(|| {
            let me = ctx.store.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
            if status == "cancelled" { (t("Match cancelled"), ink as fn() -> Color) } else if watching { (t("Match over"), ink as fn() -> Color) } else if s(m, "winner") == me { (t("You won"), ok as fn() -> Color) } else { (t("You lost"), bad as fn() -> Color) }
        });
        let hint = match self.timer.phase {
            _ if over || watching => String::new(),
            Phase::Idle | Phase::Stopped if current.is_none_or(|c| c.1) || self.sent.is_some() => t("Waiting for the next scramble…"),
            phase => kit::pad_hint(ui, phase),
        };
        // One's last time stays until the next begins; it is corrected while its solve is not over.
        let made = Some(mine_first).and_then(|seat| solves.iter().rev().find(|l| !l["results"][seat].is_null()).map(|l| &l["results"][seat]));
        let shown = if self.timing() { fmt_time(Some(self.timer.elapsed(self.now) as f64)) } else { self.sent.map(|x| fmt_solve(x.1.ms, x.1.penalty)).or(made.and_then(time)).unwrap_or_else(|| "0.00".into()) };
        let fixable = made.filter(|_| current.is_some_and(|c| c.1) && !self.timing()).map(|r| serde_json::from_value(r["penalty"].clone()).unwrap_or_default());
        let said = if over { String::new() } else { solves.last().map(|l| s(l, "scramble")).unwrap_or_default() };
        let a = self.chrome();
        let f = Facing { id: "match", lead: self.lead(), sides, scramble: !said.is_empty(), said, puzzle: self.puzzle(), hint, time: shown, verdict, phase: self.timer.phase, focus: self.focus.value, hold: self.hold.value, ready: self.ready.value };
        facing(ui, ctx, f, (!over && !watching).then_some((press_m, release_m)), out, |ui, hint, out| {
            if over { if kit::button(Look::Soft, None, t("Back"), false).height(44.0).show(ui).clicked() { out.push(close) } } else if watching { tx1(ui, t("You are watching this match."), 16.0, 500, ink2()); } else { fixes(ui, "match", hint, fixable, a, penalty_m, (Look::Danger, t("Forfeit"), forfeit), out) }
        }, |ui, foot, _| {
            // The solves played before the last five, the latest first: each player's time, the point's winner in full ink.
            kit::scroll(ui, "match-solves", |ui| {
                let keys: Vec<usize> = (0..from).rev().take(40).collect();
                lines(ui, "match-solves", 0.0, &keys, |ui, k| {
                    let x = &solves[keys[k]];
                    let w = x["winner"].as_i64();
                    kit::cells(ui, 40.0, &[0.3, 1.0, 1.0], |c, ui| {
                        if c == 0 { tx1(ui, (keys[k] + 1).to_string(), 14.0, 500, ink3()); return }
                        let p = if c == 1 { mine_first } else { 1 - mine_first };
                        tx1(ui, result(x, p), 16.0, 600, if w == Some(p as i64) { ink() } else { ink3() });
                    });
                });
            });
            crate::press::label_at(ui.painter(), foot.left_center(), egui::Align2::LEFT_CENTER, rules, 15.0, 500, ink3());
        });
        if let Some(e) = &self.error { ctx_error(ui, e) }
    }
}

/// What the server refused, over the foot of the match.
fn ctx_error(ui: &Ui, e: &str) {
    let room = ui.max_rect();
    crate::press::label_at(ui.painter(), egui::pos2(room.center().x, room.bottom() - 12.0), egui::Align2::CENTER_BOTTOM, e, 13.0, 500, bad());
}

pub struct Page {
    list: Option<Result<Vec<Value>, String>>,
    /// The tournament opened, and what is known of it.
    detail: Option<(i64, Option<Result<Value, String>>)>,
    open: bool,
    /// The one being registered to, or left.
    busy: Option<i64>,
    pub play: Option<Play>,
}

impl Page {
    pub fn new() -> Self { Self { list: None, detail: None, open: false, busy: None, play: None } }

    pub fn enter(&mut self, ctx: &Ctx) -> Task<Msg> {
        if !ctx.store.signed_in() { return Task::none() }
        let api = ctx.api();
        Task::perform(spawn(move || api.get::<Value>("tournaments")), Msg::Loaded)
    }

    fn reload_detail(&self, ctx: &Ctx, id: i64) -> Task<Msg> {
        let api = ctx.api();
        Task::perform(spawn(move || api.get::<Value>(&format!("tournaments/{id}"))), move |r| Msg::Detail(id, r))
    }

    /// The list read again, and the tournament opened.
    pub fn refresh(&mut self, ctx: &Ctx) -> Task<Msg> {
        let open = self.detail.as_ref().filter(|_| self.open).map(|d| d.0);
        Task::batch([self.enter(ctx), open.map_or_else(Task::none, |id| self.reload_detail(ctx, id))])
    }

    /// The socket is up again, or down.
    pub fn connection(&mut self, up: bool, ctx: &Ctx) { if let Some(p) = &mut self.play { p.connection(up, ctx) } }

    /// The scramble this player's app has to give next.
    fn scramble(next: Option<(i64, i64, String)>) -> Task<Msg> {
        let Some((id, number, event)) = next else { return Task::none() };
        Task::perform(spawn(move || qbix_core::scramble(&event, qbix_core::store::now_ms() ^ number as u64)), move |s| Msg::Scrambled(id, number, s))
    }

    pub fn step(&mut self, dt: f32, now: Instant, ctx: &Ctx) -> (bool, Task<Msg>) {
        let Some(p) = &mut self.play else { return (false, Task::none()) };
        let moving = p.step(dt, now, ctx);
        (moving, Self::scramble(p.late(ctx)))
    }

    pub fn live(&mut self, v: &Value, ctx: &Ctx) -> Task<Msg> { Self::scramble(self.play.as_mut().and_then(|p| p.live(v, ctx))) }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        match msg {
            Msg::Again => return self.enter(ctx),
            Msg::Loaded(r) => {
                self.busy = None;
                keep(&mut self.list, r.map(|v| v.as_array().cloned().unwrap_or_default()));
            }
            Msg::Open(id) => {
                self.open = true;
                if self.detail.as_ref().is_none_or(|d| d.0 != id) { self.detail = Some((id, None)) }
                return self.reload_detail(ctx, id);
            }
            Msg::Detail(id, r) => if let Some((open, detail)) = &mut self.detail && *open == id { keep(detail, r) },
            Msg::Register(id, _) if self.busy == Some(id) => {}
            Msg::Register(id, on) => {
                self.busy = Some(id);
                let api = ctx.api();
                return Task::perform(spawn(move || api.send::<Value>(if on { "POST" } else { "DELETE" }, &format!("tournaments/{id}/register"), &json!({}))), Msg::Done);
            }
            Msg::Withdraw(id) => {
                self.busy = Some(id);
                let api = ctx.api();
                return Task::perform(spawn(move || api.post::<Value>(&format!("tournaments/{id}/withdraw"), &json!({}))), Msg::Done);
            }
            Msg::Done(r) => {
                if let Err(e) = r {
                    self.busy = None;
                    ctx.toast(e.message())
                }
                let mut tasks = vec![self.enter(ctx)];
                if let Some((id, _)) = &self.detail { tasks.push(self.reload_detail(ctx, *id)) }
                return Task::batch(tasks);
            }
            Msg::Drawer(o) => self.open = o,
            Msg::Play(id) => {
                self.open = false;
                self.play = Some(Play::new(id, ctx));
            }
            Msg::CloseMatch => {
                if let Some(p) = self.play.take() { p.leave(ctx) }
                return self.enter(ctx);
            }
            Msg::Press => if let Some(p) = &mut self.play { p.press(ctx) },
            Msg::Release => if let Some(p) = &mut self.play { p.release(ctx) },
            Msg::Penalty(pen) => if let Some(p) = &mut self.play { p.penalty(pen, ctx) },
            Msg::Forfeit => if let Some(p) = &self.play { p.forfeit(ctx) },
            Msg::Scrambled(id, number, text) => if let Some(p) = &self.play && p.id == id { p.scramble(ctx, number, text) },
        }
        Task::none()
    }

    /// Escape, or Android's back, leaves the match while no time runs: it goes on, and is come back to.
    pub fn key(&mut self, event: &keyboard::Event, ctx: &mut Ctx) -> Task<Msg> {
        let escape = matches!(event, keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. });
        match &mut self.play {
            Some(p) if !escape || p.timing() => p.key(event, ctx),
            Some(_) => return self.update(Msg::CloseMatch, ctx),
            None => {}
        }
        Task::none()
    }

    pub fn busy(&self) -> bool { self.play.as_ref().is_some_and(|p| p.timer.needs_ticks() || !p.timing() && !p.held.is_empty()) }

    pub fn running(&self) -> bool { self.play.as_ref().is_some_and(|p| p.timer.phase == Phase::Running) }
    pub fn timing(&self) -> bool { self.play.as_ref().is_some_and(Play::timing) }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        if let Some(p) = &self.play {
            let mut view = View::new(p.title(), move |ui: &mut Ui, out: &mut Vec<Msg>| p.view(ui, ctx, out, Msg::Press, Msg::Release, Msg::Penalty, Msg::Forfeit, Msg::CloseMatch));
            view.depth = 1;
            if p.state.is_some() { view.block = facing_block(ctx, p.lead(), &p.puzzle()) }
            view.chrome = p.chrome();
            view.lead = Some(piece(move |ui: &mut Ui, out: &mut Vec<Msg>| {
                ui.multiply_opacity(p.chrome());
                ui.spacing_mut().item_spacing.x = 6.0;
                // The arrow itself on the page's margin.
                ui.add_space(-11.0);
                if press(Look::Ghost, vec![Bit::Icon(icon::BACK, 18.0, ink3())]).width(W::Fixed(40.0)).padding(0.0, 0.0).show(ui).clicked() && !p.timing() { out.push(Msg::CloseMatch) }
                let (title, k) = swap::said(ui, "match-title", p.title());
                tx1(ui, title, if ctx.phone { 24.0 } else { 28.0 }, 600, fade(ink(), k));
            }));
            if self.running() { view.overlay = Some(crate::challenges::whole_pad(Msg::Press)) }
            return view;
        }
        let mut view = View::new(t("Tournaments"), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            if !ctx.store.signed_in() { return kit::middle(ui, "no-account", |ui| kit::empty(ui, t("Tournaments need an account"), t("Sign in from the profile to register and play your matches."))) }
            let empty = matches!(&self.list, Some(Ok(l)) if l.is_empty());
            swap::fold(ui, "tournaments", (shown(&self.list), empty), |ui| match &self.list {
                None => kit::middle(ui, "loading", |ui| swap::waiting(ui, t("Loading…"))),
                Some(Err(e)) => failed(ui, "error", t("The tournaments could not be loaded"), e, Msg::Again, out),
                Some(Ok(_)) if empty => kit::middle(ui, "none", |ui| kit::empty(ui, t("No tournament yet"), t("A group's organisers start tournaments; join a group in Social."))),
                Some(Ok(list)) => {
                    let of = |status: &str| list.iter().filter(|x| x["status"] == status).collect::<Vec<_>>();
                    let (running, open, finished) = (of("running"), of("open"), of("finished"));
                    let ahead = |ui: &mut Ui, out: &mut Vec<Msg>| {
                        if !running.is_empty() || open.is_empty() && finished.is_empty() { self.section(ui, "Running now", &running, out) }
                        if !open.is_empty() { self.section(ui, "Open for registration", &open, out) }
                    };
                    // Those to play, then those played beside them, or after them; alone, either has all the width.
                    if finished.is_empty() || running.is_empty() && open.is_empty() {
                        kit::wide_scroll(ui, "tournaments", |ui| kit::inset(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 32.0;
                            if finished.is_empty() { ahead(ui, out) } else { self.section(ui, "Finished", &finished, out) }
                            ui.add_space(0.0);
                        }));
                        return;
                    }
                    kit::split(ui, ctx.phone, "tournaments", 0.0, out, |ui, out| {
                        ui.spacing_mut().item_spacing.y = 32.0;
                        ahead(ui, out)
                    }, |ui, out| self.section(ui, "Finished", &finished, out));
                }
            });
        });
        if let Some((id, d)) = &self.detail {
            let id = *id;
            // Its name is known before the rest.
            let known = self.list.as_ref().and_then(|l| l.as_ref().ok()).and_then(|l| l.iter().find(|x| n(x, "id") == id));
            let title = d.as_ref().and_then(|d| d.as_ref().ok()).or(known).map_or_else(|| t("Tournament"), |v| s(v, "name"));
            view.drawer = Some(Drawer { wide: false, open: self.open, key: id.to_string(), title, sub: None, back: None, close: Msg::Drawer(false), body: piece(move |ui, out| swap::fold(ui, ("tournament", id), shown(d), |ui| match d {
                None => swap::waiting(ui, t("Loading…")),
                Some(Err(e)) => failed(ui, "tournament-error", t("Tournament"), e, Msg::Open(id), out),
                Some(Ok(v)) => self.detail_view(ui, v, ctx.store.user.as_ref().map_or("", |u| &u.id), out),
            })) });
        }
        view
    }

    /// The tournaments of one kind.
    fn section(&self, ui: &mut Ui, title: &str, items: &[&Value], out: &mut Vec<Msg>) {
        kit::sec(ui, t(title), None, |ui| {
            let ids: Vec<i64> = items.iter().map(|x| n(x, "id")).collect();
            lines(ui, ("tournaments", title), 6.0, &ids, |ui, i| {
                let (x, id) = (items[i], ids[i]);
                let status = x["status"].as_str().unwrap_or("");
                let sub = format!("{} · {} · {}", crate::challenges::label_of(&s(x, "event")), qbix_core::i18n::plural(n(x, "players") as usize, "{0} player", "{0} players"), if status == "open" { tf("starts {0}", &[&date::with_time(n(x, "startsAt"))]) } else if status == "running" { tf("round {0} of {1}", &[&n(x, "round"), &n(x, "rounds")]) } else { x["winner"]["username"].as_str().map_or_else(|| t("Finished"), |w| tf("won by {0}", &[&w])) });
                let registered = x["registered"].as_bool() == Some(true);
                let mine = x["myMatch"].as_i64();
                if let Some(m) = mine { return to_play(ui, id, m, &s(x, "name"), &sub, out) }
                let mut pressed = false;
                let mut line = kit::line(s(x, "name")).sub(sub).on(true);
                if status == "open" {
                    line = line.right(|ui| pressed = register(ui, ("register", id), registered, true, self.busy == Some(id)).show(ui).clicked());
                } else if registered {
                    line = line.right(|ui| { tx1(ui, t("Registered"), 13.0, 500, ok()); });
                }
                let opened = line.show(ui);
                match pressed {
                    true if registered && kit::phone() => out.push(Msg::Open(id)),
                    true => out.push(Msg::Register(id, !registered)),
                    _ if opened => out.push(Msg::Open(id)),
                    _ => {}
                }
            });
        });
    }

    fn detail_view(&self, ui: &mut Ui, v: &Value, me: &str, out: &mut Vec<Msg>) {
        let id = n(v, "id");
        let status = s(v, "status");
        let registered = v["registered"].as_bool() == Some(true);
        let entrants = v["entrants"].as_array().cloned().unwrap_or_default();
        let matches = v["matches"].as_array().cloned().unwrap_or_default();
        kit::scroll(ui, "tournament", |ui| egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), bottom: 12, ..Margin::ZERO }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 18.0;
            kit::small(ui, format!("{} · {} · {}", crate::challenges::label_of(&s(v, "event")), tf("first to {0} points", &[&n(v, "points")]), s(v, "group")));
            let about = s(v, "description");
            if !about.is_empty() { kit::body(ui, about); }
            if status == "open" {
                if register(ui, ("register-here", id), registered, false, self.busy == Some(id)).width(W::Fill).show(ui).clicked() { out.push(Msg::Register(id, !registered)) }
            } else if status == "running" && still_in(v, me) && kit::button(Look::Danger, None, t("Withdraw"), true).enabled(self.busy != Some(id)).show(ui).clicked() {
                out.push(Msg::Withdraw(id))
            }
            // The bracket: each round's matches in boxes, the winner in ink, a match being played ringed by the accent.
            let rounds = matches.iter().map(|m| n(m, "round")).max().unwrap_or(0);
            for round in 1..=rounds {
                let name = if round == rounds { t("Final") } else if round + 1 == rounds { t("Semi-finals") } else { format!("{} {round}", t("Round")) };
                kit::sec(ui, name, None, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    for m in matches.iter().filter(|m| n(m, "round") == round) {
                        let [a, b] = tally(m);
                        let live = matches!(m["status"].as_str(), Some("ready" | "live"));
                        let player = |i: usize, mine: i64, theirs: i64| {
                            let won = m["winner"].as_str().map_or(mine > theirs, |w| m["players"][i]["id"] == w);
                            (m["players"][i]["username"].as_str().unwrap_or("—").to_string(), 14.0, if won { 600 } else { 400 }, if won { ink() } else { ink3() })
                        };
                        let (p0, p1) = (player(0, a, b), player(1, b, a));
                        let scores = Bit::Lines(vec![(a.to_string(), 14.0, 600, p0.3), (b.to_string(), 14.0, 600, p1.3)], 4.0);
                        let r = press(Look::Ghost, vec![Bit::Lines(vec![p0, p1], 4.0), Bit::Fill, scores]).width(W::Fill).height(None).padding(12.0, 8.0).id(("match", n(m, "id"))).show(ui);
                        ui.painter().rect_stroke(r.rect, crate::surface::radius(10.0), egui::Stroke::new(if live { 1.5 } else { 1.0 }, if live { acc() } else { line() }), egui::StrokeKind::Inside);
                        if r.clicked() { out.push(Msg::Play(n(m, "id"))) }
                    }
                });
            }
            let shown: Vec<String> = entrants.iter().take(40).map(|e| s(e, "username")).collect();
            kit::sec(ui, qbix_core::i18n::plural(entrants.len(), "{0} player", "{0} players"), None, |ui| lines(ui, ("entrants", id), 6.0, &shown, |ui, i| {
                let who = shown[i].clone();
                kit::line(who.clone()).lead(move |ui| { kit::avatar(ui, &who, 30.0); }).show(ui);
            }));
        }));
    }
}

/// A tournament that waits for one's match, on the page's colour: what is yours there.
fn to_play(ui: &mut Ui, id: i64, m: i64, name: &str, sub: &str, out: &mut Vec<Msg>) {
    kit::on_colour(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        kit::tx(ui, name, 24.0, 600, ink());
        kit::tx(ui, sub, 15.0, 500, ink3());
        ui.add_space(18.0);
        kit::row(ui, 8.0, |ui| {
            let wide = if kit::phone() { W::Fixed(ui.available_width() - 52.0) } else { W::Fixed(220.0) };
            if kit::button(Look::Primary, None, t("Play your match"), false).height(44.0).width(wide).show(ui).clicked() { out.push(Msg::Play(m)) }
            let more = press(Look::Soft, vec![Bit::Icon(icon::CHEVRON_RIGHT, 18.0, ink2())]).width(W::Fixed(44.0)).height(44.0).padding(0.0, 0.0).id(("tournament-more", id)).show(ui);
            if kit::hint(more, t("Tournament")).clicked() { out.push(Msg::Open(id)) }
        });
    });
}

/// Whether one is still in a tournament: registered, neither gone from it nor beaten.
fn still_in(v: &Value, me: &str) -> bool {
    let of = |k: &str| v[k].as_array().into_iter().flatten();
    of("entrants").any(|e| e["id"] == me && e["withdrawn"] != true) && !of("matches").any(|m| matches!(m["status"].as_str(), Some("done" | "cancelled")) && [0, 1].iter().any(|i| m["players"][*i]["id"] == me) && m["winner"] != me)
}

/// What a match stands at: the sets won by each, or the solves where a single set decides.
fn tally(m: &Value) -> [i64; 2] {
    let of = &m["score"][if n(m, "sets") > 1 { "sets" } else { "solves" }];
    [0, 1].map(|i| of[i].as_i64().unwrap_or(0))
}

/// What registers to a tournament, or leaves it. A phone's line only says that one is registered: its sheet is where one
/// leaves. Asked, it pales as long as the answer is awaited, slowly enough not to blink when it comes at once.
fn register(ui: &Ui, id: impl std::hash::Hash + std::fmt::Debug, registered: bool, small: bool, asked: bool) -> crate::press::Press {
    let k = kit::glide(ui.ctx(), egui::Id::unique(("asked", &id)), 1.0, Some(if asked { 0.55 } else { 1.0 }), Spring::smooth);
    let names = [t("Register"), t(if small && kit::phone() { "Registered" } else { "Unregister" })];
    swap::button(ui, id, if registered { Look::Soft } else { Look::Primary }, names[registered as usize].clone(), &names, small).opacity(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_beaten_or_gone_has_nothing_to_withdraw_from() {
        let v = |withdrawn: bool, winner: Value| json!({ "entrants": [{ "id": "a", "withdrawn": withdrawn }, { "id": "b", "withdrawn": false }], "matches": [{ "status": "done", "players": [{ "id": "a" }, { "id": "b" }], "winner": winner }, { "status": "ready", "players": [{ "id": "a" }, null], "winner": null }] });
        assert!(still_in(&v(false, json!("a")), "a") && !still_in(&v(false, json!("b")), "a") && !still_in(&v(true, json!("a")), "a") && !still_in(&v(false, json!("a")), "c"));
    }

    /// A scramble lost with the socket is given again once it is back.
    #[test]
    fn a_scramble_lost_is_given_again() {
        let mut ctx = Ctx::new(qbix_core::store::Store::memory());
        ctx.store.user = Some(serde_json::from_value(json!({ "id": "a", "username": "a" })).unwrap());
        let mut p = Play::new(7, &ctx);
        let state = json!({ "type": "state", "match": { "id": 7, "event": "333", "status": "ready", "players": [{ "id": "a" }, { "id": "b" }], "present": [true, true], "solves": [] } });
        assert_eq!(p.live(&state, &ctx).map(|x| x.1), Some(1));
        assert!(p.live(&state, &ctx).is_none(), "once is enough");
        p.connection(false, &ctx);
        p.connection(true, &ctx);
        assert_eq!(p.live(&state, &ctx).map(|x| x.1), Some(1));
    }

    #[test]
    fn a_player_whose_time_is_there_no_longer_solves() {
        let mut ctx = Ctx::new(qbix_core::store::Store::memory());
        ctx.store.user = Some(serde_json::from_value(json!({ "id": "a", "username": "a" })).unwrap());
        let mut p = Play::new(7, &ctx);
        let state = |theirs: Value| json!({ "type": "state", "match": { "id": 7, "status": "live", "players": [{ "id": "a" }, { "id": "b" }], "present": [true, true], "solves": [{ "number": 1, "results": [null, theirs] }] } });
        p.live(&state(Value::Null), &ctx);
        p.live(&json!({ "type": "timer", "match": 7, "seat": 1, "phase": "running" }), &ctx);
        assert_eq!(p.other, "running");
        p.live(&state(json!({ "ms": 9000, "penalty": "none" })), &ctx);
        assert_eq!(p.other, "");
    }
}
