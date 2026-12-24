//! The tournaments (open, running, finished: registering, the bracket's matches) and a match played live on the app's
//! socket (channel "match"): both players solve the same scrambles, each solve won takes a point, points take sets,
//! sets the match. The match view is shared by the tournaments and the groups' battles.
use crate::ctx::{Ctx, spawn};
use crate::icon;
use crate::kit::{self, tx, tx1};
use crate::page::{Drawer, View, piece};
use crate::press::{Look, W, press};
use crate::spring::Spring;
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
    Detail(Result<Value, ApiError>),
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
    other: String,
    asked: i64,
    now: Instant,
    pub error: Option<String>,
}

impl Play {
    pub fn new(id: i64, ctx: &Ctx) -> Self {
        if let Some(live) = &ctx.live { live.send("match", json!({ "type": "join", "match": id })) }
        Self { id, state: None, seat: None, timer: Timer::new(false), hold: Spring::quick(0.0), ready: Spring::quick(0.0), other: String::new(), asked: 0, now: qbix_core::clock::now(), error: None }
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

    /// A message of the match channel; a scramble to draw when this player's app gives the next one.
    pub fn live(&mut self, v: &Value, ctx: &Ctx) -> Option<(i64, i64, String)> {
        if v["match"].as_i64() != Some(self.id) && v["match"]["id"].as_i64() != Some(self.id) { return None }
        match v["type"].as_str().unwrap_or("") {
            "state" => {
                let m = v["match"].clone();
                let me = ctx.store.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                self.seat = m["players"].as_array().and_then(|p| p.iter().position(|x| x["id"].as_str() == Some(&me)));
                self.state = Some(m);
                self.error = None;
                if self.timer.phase == Phase::Stopped && self.current().is_none_or(|c| !c.1) { self.timer.reset() }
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
        let moving = self.hold.step(dt) | self.ready.step(dt);
        if let Some(stop) = self.timer.tick(now) { self.stopped(stop, ctx) }
        moving || self.timer.needs_ticks()
    }

    fn stopped(&mut self, stop: Stop, ctx: &Ctx) {
        if let Some((number, _)) = self.current() {
            self.send(ctx, json!({ "type": "solve", "number": number, "ms": stop.ms.max(10) }));
            if stop.penalty != Penalty::None { self.send(ctx, json!({ "type": "penalty", "number": number, "penalty": stop.penalty })) }
        }
        self.timer_phase(ctx);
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
        self.send(ctx, json!({ "type": "timer", "phase": phase }));
    }

    pub fn press(&mut self, ctx: &Ctx) {
        if self.current().is_some_and(|c| !c.1) || self.timer.phase == Phase::Running {
            if let Some(stop) = self.timer.press(qbix_core::clock::now()) { self.stopped(stop, ctx) }
            self.timer_phase(ctx);
        }
    }

    pub fn release(&mut self, ctx: &Ctx) {
        if let Some(stop) = self.timer.release(qbix_core::clock::now()) { self.stopped(stop, ctx) }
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
            keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. } => self.timer.cancel(),
            keyboard::Event::KeyReleased { key: Key::Named(Named::Space), .. } => self.release(ctx),
            _ => {}
        }
    }

    pub fn busy(&self) -> bool { self.timer.needs_ticks() }

    /// The match: the score, the stage (the pad to solve on), the solves played. `close` leaves it; the messages
    /// of the pad and the fixes are the caller's.
    pub fn view<M: Clone>(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<M>, press_m: M, release_m: M, penalty_m: impl Fn(Penalty) -> M, forfeit: M, close: M) {
        let Some(m) = &self.state else {
            kit::middle(ui, "joining", |ui| {
                ui.spacing_mut().item_spacing.y = 16.0;
                kit::small(ui, self.error.clone().unwrap_or_else(|| t("Joining the match…")));
                if kit::button(Look::Soft, None, t("Back"), false).show(ui).clicked() { out.push(close) }
            });
            return;
        };
        let players: Vec<String> = (0..2).map(|i| m["players"][i]["username"].as_str().unwrap_or("?").to_string()).collect();
        let score = &m["score"];
        let (sets, points) = (|i: usize| score["sets"][i].as_i64().unwrap_or(0), |i: usize| score["points"][i].as_i64().unwrap_or(0));
        let status = m["status"].as_str().unwrap_or("");
        let solves = self.solves();
        let current = self.current();
        let scramble = solves.last().filter(|_| current.is_some()).map(|l| s(l, "scramble")).unwrap_or_default();
        let running = matches!(self.timer.phase, Phase::Running | Phase::Holding | Phase::Ready);
        let mine = self.seat.and_then(|seat| solves.last().map(|l| l["results"][seat].clone())).filter(|r| !r.is_null());
        let shown = if running { fmt_time(Some(self.timer.elapsed(self.now) as f64)) } else { mine.as_ref().map_or("0.00".into(), |r| fmt_solve(r["ms"].as_f64().unwrap_or(0.0) as u64, serde_json::from_value(r["penalty"].clone()).unwrap_or_default())) };
        let last = solves.iter().rev().find(|x| x["winner"].as_i64().is_some()).map_or_else(|| "–".to_string(), |x| {
            let w = x["winner"].as_i64().unwrap_or(0) as usize;
            format!("{} · {}", players[w.min(1)], x["results"][w].as_object().map_or_else(String::new, |r| fmt_solve(r.get("ms").and_then(Value::as_f64).unwrap_or(0.0) as u64, serde_json::from_value(r.get("penalty").cloned().unwrap_or(json!("none"))).unwrap_or_default())))
        });
        let result = |x: &Value, k: usize| x["results"][k].as_object().map_or("–".into(), |r| fmt_solve(r.get("ms").and_then(Value::as_f64).unwrap_or(0.0) as u64, serde_json::from_value(r.get("penalty").cloned().unwrap_or(json!("none"))).unwrap_or_default()));
        let phone = ctx.phone;
        kit::cols(
            ui,
            phone,
            "match",
            out,
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 24.0;
                let (mut back, mut quit) = (false, false);
                egui::Sides::new().show(
                    ui,
                    |ui| back = kit::button(Look::Ghost, Some(icon::BACK), t("Back"), true).show(ui).clicked(),
                    |ui| quit = self.seat.is_some() && matches!(status, "ready" | "live") && kit::button(Look::Danger, None, t("Forfeit"), true).show(ui).clicked(),
                );
                if back { out.push(close.clone()) }
                if quit { out.push(forfeit.clone()) }
                // The score: each player's points in the set being played, their last times; then the match's length.
                // One's own side first, on the page's colour.
                let mine_first = self.seat.unwrap_or(0).min(1);
                let from = solves.len().saturating_sub(5);
                crate::challenges::score(ui, [mine_first, 1 - mine_first].map(|p| {
                    let state = if Some(p) != self.seat && self.other == "running" { t("solving") } else { String::new() };
                    (players[p].clone(), state, points(p).max(0) as usize, solves[from..].iter().map(|x| (result(x, p), x["winner"].as_i64() == Some(p as i64))).collect())
                }));
                kit::small(ui, format!("{} · {}", crate::challenges::label_of(&s(m, "event")), tf("first to {0}", &[&n(m, "points")])));
                kit::stats(ui, vec![(t("Sets"), format!("{} – {}", sets(0), sets(1))), (t("Solve"), solves.len().max(1).to_string()), (t("Last point"), last.clone())]);
                match status {
                    "done" | "cancelled" => {
                        let winner = s(m, "winner");
                        let me = ctx.store.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                        kit::pad_card(ui, "match-over", Margin::symmetric(16, 28), |ui| { tx(ui, if status == "cancelled" { t("Match cancelled") } else if winner == me { t("You won the match") } else if self.seat.is_some() { t("You lost the match") } else { t("Match over") }, 24.0, 600, ink()); });
                    }
                    _ if self.seat.is_none() => {
                        kit::pad_card(ui, "match-watch", Margin::symmetric(16, 28), |ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            tx(ui, t("You are watching this match."), 15.0, 500, ink());
                            kit::small(ui, t("Both timers and the score follow live."));
                        });
                    }
                    _ => {
                        let hint = match self.timer.phase {
                            Phase::Holding => t("Keep holding…"),
                            Phase::Ready => t("Release to start"),
                            Phase::Running => t("Any key to stop"),
                            _ if current.is_some_and(|c| !c.1) => t("Hold Space, release to start"),
                            _ => t("Waiting for the next scramble…"),
                        };
                        let base = if self.timer.phase == Phase::Running && is_dark() { acc() } else { ink() };
                        let mut fixes = vec![];
                        let (began, ended) = kit::pad_card(ui, "match-pad", Margin::symmetric(16, 24), |ui| {
                            ui.spacing_mut().item_spacing.y = 12.0;
                            ui.add(egui::Label::new(kit::rich(scramble.replace(' ', "\u{2004}"), 16.0, 600, ink())).wrap().halign(egui::Align::Center).selectable(false));
                            tx1(ui, shown.clone(), if phone { 60.0 } else { 84.0 }, 600, mix(mix(base, bad(), self.hold.value), ok(), self.ready.value));
                            tx(ui, hint, 13.0, 400, ink3());
                            if mine.is_some() && current.is_some() {
                                kit::centre_row(ui, "match-fixes", 8.0, |ui| {
                                    if kit::button(Look::Soft, None, "+2", true).show(ui).clicked() { fixes.push(Penalty::Plus2) }
                                    if kit::button(Look::Soft, None, "DNF", true).show(ui).clicked() { fixes.push(Penalty::Dnf) }
                                });
                            } else {
                                ui.add_space(32.0);
                            }
                        });
                        if began { out.push(press_m.clone()) }
                        if ended { out.push(release_m.clone()) }
                        out.extend(fixes.into_iter().map(&penalty_m));
                    }
                }
                if let Some(e) = &self.error { tx(ui, e.clone(), 13.0, 500, bad()); }
            },
            |ui, _| {
                let mut aside = |ui: &mut Ui| kit::aside(ui, format!("{} · {}", players[0], players[1]));
                // The solves played, the latest first: each player's time, the point's winner in green.
                kit::sec(ui, t("Solves"), Some(&mut aside), |ui| {
                    kit::panel(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (k, (i, x)) in solves.iter().enumerate().rev().take(12).enumerate() {
                            if k > 0 { kit::rule(ui) }
                            let w = x["winner"].as_i64();
                            kit::cells(ui, 42.0, &[0.15, 1.0, 1.0], |k, ui| {
                                match k {
                                    0 => tx1(ui, (i + 1).to_string(), 14.0, 400, ink3()),
                                    _ => tx1(ui, result(x, k - 1), 14.0, 500, if w == Some(k as i64 - 1) { ok() } else { ink() }),
                                };
                            });
                        }
                    });
                });
            },
        );
    }
}

pub struct Page {
    list: Option<Result<Vec<Value>, String>>,
    detail: Option<Result<Value, String>>,
    open: bool,
    busy: bool,
    pub play: Option<Play>,
    drawer: Spring,
}

impl Page {
    pub fn new() -> Self { Self { list: None, detail: None, open: false, busy: false, play: None, drawer: Spring::dialog(0.0) } }

    pub fn enter(&mut self, ctx: &Ctx) -> Task<Msg> {
        if !ctx.store.signed_in() { return Task::none() }
        let api = ctx.api();
        Task::perform(spawn(move || api.get::<Value>("tournaments")), Msg::Loaded)
    }

    fn reload_detail(&self, ctx: &Ctx, id: i64) -> Task<Msg> {
        let api = ctx.api();
        Task::perform(spawn(move || api.get::<Value>(&format!("tournaments/{id}"))), Msg::Detail)
    }

    pub fn step(&mut self, dt: f32, now: Instant, ctx: &Ctx) -> bool {
        let mut moving = self.drawer.step(dt);
        if let Some(p) = &mut self.play { moving |= p.step(dt, now, ctx) }
        moving
    }

    pub fn live(&mut self, v: &Value, ctx: &Ctx) -> Task<Msg> {
        if let Some(p) = &mut self.play && let Some((id, number, event)) = p.live(v, ctx) {
            return Task::perform(spawn(move || qbix_core::scramble(&event, qbix_core::store::now_ms() ^ number as u64)), move |s| Msg::Scrambled(id, number, s));
        }
        Task::none()
    }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        match msg {
            Msg::Loaded(r) => self.list = Some(r.map(|v| v.as_array().cloned().unwrap_or_default()).map_err(|e| e.message())),
            Msg::Open(id) => {
                self.open = true;
                self.detail = None;
                return self.reload_detail(ctx, id);
            }
            Msg::Detail(r) => self.detail = Some(r.map_err(|e| e.message())),
            Msg::Register(id, on) => {
                self.busy = true;
                let api = ctx.api();
                return Task::perform(spawn(move || api.send::<Value>(if on { "POST" } else { "DELETE" }, &format!("tournaments/{id}/register"), &json!({}))), Msg::Done);
            }
            Msg::Withdraw(id) => {
                let api = ctx.api();
                return Task::perform(spawn(move || api.post::<Value>(&format!("tournaments/{id}/withdraw"), &json!({}))), Msg::Done);
            }
            Msg::Done(r) => {
                self.busy = false;
                if let Err(e) = r { ctx.toast(e.message()) }
                let id = self.detail.as_ref().and_then(|d| d.as_ref().ok()).map(|d| n(d, "id"));
                let mut tasks = vec![self.enter(ctx)];
                if let Some(id) = id { tasks.push(self.reload_detail(ctx, id)) }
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

    pub fn key(&mut self, event: &keyboard::Event, ctx: &Ctx) {
        if let Some(p) = &mut self.play { p.key(event, ctx) } else if matches!(event, keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. }) { self.open = false }
    }

    pub fn busy(&self) -> bool { self.play.as_ref().is_some_and(Play::busy) }

    pub fn running(&self) -> bool { self.play.as_ref().is_some_and(|p| p.timer.phase == Phase::Running) }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        if let Some(p) = &self.play { return View::new(t("Tournaments"), move |ui: &mut Ui, out: &mut Vec<Msg>| p.view(ui, ctx, out, Msg::Press, Msg::Release, Msg::Penalty, Msg::Forfeit, Msg::CloseMatch)) }
        let mut view = View::new(t("Tournaments"), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            if !ctx.store.signed_in() { return kit::middle(ui, "no-account", |ui| kit::empty(ui, t("Tournaments need an account"), t("Sign in from the profile to register and play your matches."))) }
            match &self.list {
                None => kit::middle(ui, "loading", |ui| { kit::small(ui, t("Loading…")); }),
                Some(Err(e)) => kit::middle(ui, "error", |ui| kit::empty(ui, t("The tournaments could not be loaded"), e.clone())),
                Some(Ok(list)) if list.is_empty() => kit::middle(ui, "none", |ui| kit::empty(ui, t("No tournament yet"), t("A group's organisers start tournaments; join a group in Social."))),
                Some(Ok(list)) => kit::scroll(ui, "tournaments", |ui| {
                    egui::Frame::new().inner_margin(Margin { right: 12, bottom: 20, ..Margin::ZERO }).show(ui, |ui| {
                        ui.set_max_width(820.0);
                        ui.spacing_mut().item_spacing.y = 32.0;
                        for (status, title) in [("running", "Running now"), ("open", "Open for registration"), ("finished", "Finished")] {
                            let items: Vec<&Value> = list.iter().filter(|x| x["status"] == status).collect();
                            if items.is_empty() { continue }
                            kit::sec(ui, t(title), None, |ui| {
                                kit::rows(ui, |ui| {
                                    for x in items {
                                        let sub = format!("{} · {} · {}", crate::challenges::label_of(&s(x, "event")), qbix_core::i18n::plural(n(x, "players") as usize, "{0} player", "{0} players"), if status == "open" { tf("starts {0}", &[&date::with_time(n(x, "startsAt"))]) } else if status == "running" { tf("round {0} of {1}", &[&n(x, "round"), &n(x, "rounds")]) } else { x["winner"]["username"].as_str().map_or_else(String::new, |w| tf("won by {0}", &[&w])) });
                                        let (id, registered) = (n(x, "id"), x["registered"].as_bool() == Some(true));
                                        let mine = x["myMatch"].as_i64();
                                        let mut pressed = false;
                                        let mut line = kit::line(s(x, "name")).sub(sub).on(true);
                                        if mine.is_some() {
                                            line = line.right(|ui| pressed = kit::button(Look::Primary, None, t("Play your match"), true).show(ui).clicked());
                                        } else if status == "open" {
                                            line = line.right(|ui| pressed = kit::button(if registered { Look::Soft } else { Look::Primary }, None, if registered { t("Unregister") } else { t("Register") }, true).enabled(!self.busy).show(ui).clicked());
                                        } else if registered {
                                            line = line.right(|ui| { tx1(ui, t("Registered"), 13.0, 500, ok()); });
                                        }
                                        let opened = line.show(ui);
                                        match (pressed, mine) {
                                            (true, Some(m)) => out.push(Msg::Play(m)),
                                            (true, None) => out.push(Msg::Register(id, !registered)),
                                            _ if opened => out.push(Msg::Open(id)),
                                            _ => {}
                                        }
                                    }
                                });
                            });
                        }
                    });
                }),
            }
        });
        if let Some(d) = &self.detail {
            let title = match d {
                Err(_) => t("Tournament"),
                Ok(v) => s(v, "name"),
            };
            view.drawer = Some(Drawer { wide: false, open: self.open, key: d.as_ref().map(|v| n(v, "id").to_string()).unwrap_or_default(), title, sub: None, back: None, close: Msg::Drawer(false), body: piece(move |ui, out| match d {
                Err(e) => { kit::small(ui, e.clone()); }
                Ok(v) => self.detail_view(ui, v, out),
            }) });
        }
        view
    }

    fn detail_view(&self, ui: &mut Ui, v: &Value, out: &mut Vec<Msg>) {
        let id = n(v, "id");
        let status = s(v, "status");
        let registered = v["registered"].as_bool() == Some(true);
        let entrants = v["entrants"].as_array().cloned().unwrap_or_default();
        let matches = v["matches"].as_array().cloned().unwrap_or_default();
        kit::scroll(ui, "tournament", |ui| {
            ui.spacing_mut().item_spacing.y = 18.0;
            kit::small(ui, format!("{} · {} · {}", crate::challenges::label_of(&s(v, "event")), tf("first to {0} points", &[&n(v, "points")]), s(v, "group")));
            kit::body(ui, s(v, "description"));
            if status == "open" {
                if kit::button(if registered { Look::Soft } else { Look::Primary }, None, if registered { t("Unregister") } else { t("Register") }, false).width(W::Fill).enabled(!self.busy).show(ui).clicked() { out.push(Msg::Register(id, !registered)) }
            } else if status == "running" && registered && kit::button(Look::Danger, None, t("Withdraw"), true).show(ui).clicked() {
                out.push(Msg::Withdraw(id))
            }
            // The bracket: each round's matches in boxes, the winner in ink, a match being played ringed by the accent.
            let rounds = matches.iter().map(|m| n(m, "round")).max().unwrap_or(0);
            for round in 1..=rounds {
                let name = if round == rounds { t("Final") } else if round + 1 == rounds { t("Semi-finals") } else { format!("{} {round}", t("Round")) };
                kit::sec(ui, name, None, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    for m in matches.iter().filter(|m| n(m, "round") == round) {
                        let sc = &m["score"]["sets"];
                        let (a, b) = (sc[0].as_i64().unwrap_or(0), sc[1].as_i64().unwrap_or(0));
                        let live = matches!(m["status"].as_str(), Some("ready" | "live"));
                        let player = |i: usize, mine: i64, theirs: i64| {
                            let won = mine > theirs;
                            (m["players"][i]["username"].as_str().unwrap_or("—").to_string(), 14.0, if won { 600 } else { 400 }, if won { ink() } else { ink3() })
                        };
                        let (p0, p1) = (player(0, a, b), player(1, b, a));
                        let scores = crate::press::Bit::Lines(vec![(a.to_string(), 14.0, 600, p0.3), (b.to_string(), 14.0, 600, p1.3)], 4.0);
                        let r = press(Look::Ghost, vec![crate::press::Bit::Lines(vec![p0, p1], 4.0), crate::press::Bit::Fill, scores]).width(W::Fill).height(None).padding(12.0, 8.0).id(("match", n(m, "id"))).show(ui);
                        ui.painter().rect_stroke(r.rect, crate::surface::radius(10.0), egui::Stroke::new(if live { 1.5 } else { 1.0 }, if live { acc() } else { line() }), egui::StrokeKind::Inside);
                        if r.clicked() { out.push(Msg::Play(n(m, "id"))) }
                    }
                });
            }
            kit::sec(ui, qbix_core::i18n::plural(entrants.len(), "{0} player", "{0} players"), None, |ui| {
                kit::rows(ui, |ui| {
                    for e in entrants.iter().take(40) {
                        let name = s(e, "username");
                        let who = name.clone();
                        kit::line(name).lead(move |ui| { kit::avatar(ui, &who, 30.0); }).show(ui);
                    }
                });
            });
        });
    }
}
