//! The tournaments (open, running, finished: registering, the bracket's matches) and a match played live on the app's
//! socket (channel "match"): both players solve the same scrambles, each solve won takes a point, points take sets,
//! sets the match. The match view is shared by the tournaments and the groups' battles.
use crate::ctx::{Ctx, spawn};
use crate::icon;
use crate::page::{Drawer, View};
use crate::press::{Look, press};
use crate::spring::Spring;
use crate::theme::*;
use crate::ui::{self, tx};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{Space, column, container, mouse_area, row, text};
use iced::{Alignment, Element, Length, Padding, Task};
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
        Self { id, state: None, seat: None, timer: Timer::new(false), hold: Spring::quick(0.0), ready: Spring::quick(0.0), other: String::new(), asked: 0, now: Instant::now(), error: None }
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
            if let Some(stop) = self.timer.press(Instant::now()) { self.stopped(stop, ctx) }
            self.timer_phase(ctx);
        }
    }

    pub fn release(&mut self, ctx: &Ctx) {
        if let Some(stop) = self.timer.release(Instant::now()) { self.stopped(stop, ctx) }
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

    pub fn view<'a, M: Clone + 'a>(&'a self, ctx: &'a Ctx, press_m: M, release_m: M, penalty_m: impl Fn(Penalty) -> M, forfeit: M, close: M) -> Element<'a, M> {
        let Some(m) = &self.state else { return container(column![ui::small(self.error.clone().unwrap_or_else(|| t("Joining the match…"))), ui::button(Look::Soft, None, t("Back"), false).on_press(close)].spacing(16).align_x(Alignment::Center)).center(Length::Fill).into() };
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
        // The score: each player's points in the set being played, the sets and the match's length between them.
        let side = |i: usize| column![tx(if Some(i) != self.seat && self.other == "running" { format!("{} · {}", players[i], t("solving")) } else { players[i].clone() }, 14.0, 400, ink3()), tx(points(i).to_string(), if ctx.phone { 44.0 } else { 60.0 }, 600, ink())].spacing(2).align_x(Alignment::Center).width(Length::Fill);
        let vs = row![side(0), tx(format!("{} · {}", crate::challenges::label_of(&s(m, "event")), tf("first to {0}", &[&n(m, "points")])), 13.0, 500, ink3()), side(1)].align_y(Alignment::Center);
        let last = solves.iter().rev().find(|x| x["winner"].as_i64().is_some()).map_or_else(|| "–".to_string(), |x| {
            let w = x["winner"].as_i64().unwrap_or(0) as usize;
            format!("{} · {}", players[w.min(1)], x["results"][w].as_object().map_or_else(String::new, |r| fmt_solve(r.get("ms").and_then(Value::as_f64).unwrap_or(0.0) as u64, serde_json::from_value(r.get("penalty").cloned().unwrap_or(json!("none"))).unwrap_or_default())))
        });
        let numbers = ui::stats(vec![(t("Sets"), format!("{} – {}", sets(0), sets(1))), (t("Solve"), solves.len().max(1).to_string()), (t("Last point"), last)]);
        let stage: Element<'a, M> = match status {
            "done" | "cancelled" => {
                let winner = s(m, "winner");
                let me = ctx.store.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                ui::card(tx(if status == "cancelled" { t("Match cancelled") } else if winner == me { t("You won the match") } else if self.seat.is_some() { t("You lost the match") } else { t("Match over") }, 24.0, 600, ink())).width(Length::Fill).padding([28, 16]).center_x(Length::Fill).into()
            }
            _ if self.seat.is_none() => ui::card(column![tx(t("You are watching this match."), 15.0, 500, ink()), ui::small(t("Both timers and the score follow live."))].spacing(4).align_x(Alignment::Center)).width(Length::Fill).padding([28, 16]).center_x(Length::Fill).into(),
            _ => {
                let hint = match self.timer.phase {
                    Phase::Holding => t("Keep holding…"),
                    Phase::Ready => t("Release to start"),
                    Phase::Running => t("Any key to stop"),
                    _ if current.is_some_and(|c| !c.1) => t("Hold Space, release to start"),
                    _ => t("Waiting for the next scramble…"),
                };
                let base = if self.timer.phase == Phase::Running && is_dark() { acc() } else { ink() };
                let fixes: Element<'a, M> = if mine.is_some() && current.is_some() { row![ui::button(Look::Soft, None, "+2".into(), true).on_press(penalty_m(Penalty::Plus2)), ui::button(Look::Soft, None, "DNF".into(), true).on_press(penalty_m(Penalty::Dnf))].spacing(8).into() } else { Space::new().height(32).into() };
                let inner = column![tx(scramble.replace(' ', "\u{2004}"), 16.0, 600, ink()).align_x(Alignment::Center), text(shown).size(if ctx.phone { 60.0 } else { 84.0 }).font(display(600)).color(mix(mix(base, bad(), self.hold.value), ok(), self.ready.value)).line_height(1.0), tx(hint, 13.0, 400, ink3()), fixes].spacing(12).align_x(Alignment::Center);
                mouse_area(ui::card(inner).width(Length::Fill).padding([24, 16]).center_x(Length::Fill)).on_press(press_m).on_release(release_m).into()
            }
        };
        // The solves played, the latest first: each player's time, the point's winner in green.
        let history: Vec<Element<'a, M>> = solves.iter().enumerate().rev().take(12).map(|(i, x)| {
            let w = x["winner"].as_i64();
            let cell = |k: usize| x["results"][k].as_object().map_or("–".into(), |r| fmt_solve(r.get("ms").and_then(Value::as_f64).unwrap_or(0.0) as u64, serde_json::from_value(r.get("penalty").cloned().unwrap_or(json!("none"))).unwrap_or_default()));
            column![container(row![tx((i + 1).to_string(), 14.0, 400, ink3()).width(30), tx(cell(0), 14.0, 500, if w == Some(0) { ok() } else { ink() }).width(Length::Fill), tx(cell(1), 14.0, 500, if w == Some(1) { ok() } else { ink() }).width(Length::Fill)]).padding([11, 0]), ui::rule()].into()
        }).collect();
        let mut head = row![ui::button(Look::Ghost, Some(icon::BACK), t("Back"), true).on_press(close), Space::new().width(Length::Fill)].align_y(Alignment::Center);
        if self.seat.is_some() && matches!(status, "ready" | "live") { head = head.push(ui::button(Look::Danger, None, t("Forfeit"), true).on_press(forfeit)) }
        let mut main = column![head, vs, numbers, stage].spacing(24);
        if let Some(e) = &self.error { main = main.push(tx(e.clone(), 13.0, 500, bad())) }
        ui::cols(ctx.phone, main, ui::sec(t("Solves"), ui::aside(format!("{} · {}", players[0], players[1])), ui::rows(history)))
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
    pub fn new() -> Self { Self { list: None, detail: None, open: false, busy: false, play: None, drawer: Spring::smooth(0.0) } }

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

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        if let Some(p) = &self.play { return View::new(t("Tournaments"), p.view(ctx, Msg::Press, Msg::Release, Msg::Penalty, Msg::Forfeit, Msg::CloseMatch)) }
        let body: Element<'a, Msg> = if !ctx.store.signed_in() {
            container(ui::empty(icon::TROPHY, t("Tournaments need an account"), t("Sign in from the profile to register and play your matches."))).center(Length::Fill).into()
        } else {
            match &self.list {
                None => container(ui::small(t("Loading…"))).center(Length::Fill).into(),
                Some(Err(e)) => container(ui::empty(icon::WIFI_OFF, t("The tournaments could not be loaded"), e.clone())).center(Length::Fill).into(),
                Some(Ok(list)) if list.is_empty() => container(ui::empty(icon::TROPHY, t("No tournament yet"), t("A group's organisers start tournaments; join a group in Social."))).center(Length::Fill).into(),
                Some(Ok(list)) => {
                    let mut col = column![].spacing(32).max_width(820);
                    for (status, title) in [("running", "Running now"), ("open", "Open for registration"), ("finished", "Finished")] {
                        let items: Vec<&Value> = list.iter().filter(|x| x["status"] == status).collect();
                        if items.is_empty() { continue }
                        let lines = items.into_iter().map(|x| {
                            let sub = format!("{} · {} · {}", crate::challenges::label_of(&s(x, "event")), qbix_core::i18n::plural(n(x, "players") as usize, "{0} player", "{0} players"), if status == "open" { tf("starts {0}", &[&date::with_time(n(x, "startsAt"))]) } else if status == "running" { tf("round {0} of {1}", &[&n(x, "round"), &n(x, "rounds")]) } else { x["winner"]["username"].as_str().map_or_else(String::new, |w| tf("won by {0}", &[&w])) });
                            let (id, registered) = (n(x, "id"), x["registered"].as_bool() == Some(true));
                            let mut line = ui::line(s(x, "name")).sub(sub).on(Some(Msg::Open(id)));
                            if let Some(m) = x["myMatch"].as_i64() { line = line.right(ui::button(Look::Primary, None, t("Play your match"), true).on_press(Msg::Play(m))) } else if status == "open" { line = line.right(ui::button(if registered { Look::Soft } else { Look::Primary }, None, if registered { t("Unregister") } else { t("Register") }, true).on_press_maybe((!self.busy).then_some(Msg::Register(id, !registered)))) } else if registered { line = line.right(tx(t("Registered"), 13.0, 500, ok())) }
                            line.into()
                        }).collect();
                        col = col.push(ui::sec(t(title), None, ui::rows(lines)));
                    }
                    ui::scroll(container(col).width(Length::Fill).padding(Padding { right: 12.0, bottom: 20.0, ..Padding::ZERO })).height(Length::Fill).into()
                }
            }
        };
        let mut view = View::new(t("Tournaments"), body);
        if let Some(d) = &self.detail {
            let (title, body): (String, Element<'a, Msg>) = match d {
                Err(e) => (t("Tournament"), ui::small(e.clone()).into()),
                Ok(v) => (s(v, "name"), self.detail_view(v)),
            };
            view.drawer = Some(Drawer { open: self.open, key: d.as_ref().map(|v| n(v, "id").to_string()).unwrap_or_default(), title, sub: None, back: None, close: Msg::Drawer(false), body });
        }
        view
    }

    fn detail_view<'a>(&'a self, v: &'a Value) -> Element<'a, Msg> {
        let id = n(v, "id");
        let status = s(v, "status");
        let registered = v["registered"].as_bool() == Some(true);
        let entrants = v["entrants"].as_array().cloned().unwrap_or_default();
        let matches = v["matches"].as_array().cloned().unwrap_or_default();
        let mut col = column![
            ui::small(format!("{} · {} · {}", crate::challenges::label_of(&s(v, "event")), tf("first to {0} points", &[&n(v, "points")]), s(v, "group"))),
            ui::body(s(v, "description")),
        ]
        .spacing(18);
        if status == "open" {
            col = col.push(ui::button(if registered { Look::Soft } else { Look::Primary }, None, if registered { t("Unregister") } else { t("Register") }, false).width(Length::Fill).on_press_maybe((!self.busy).then_some(Msg::Register(id, !registered))));
        } else if status == "running" && registered {
            col = col.push(row![ui::button(Look::Danger, None, t("Withdraw"), true).on_press(Msg::Withdraw(id))]);
        }
        // The bracket: each round's matches in boxes, the winner in ink, a match being played ringed by the accent.
        let rounds = matches.iter().map(|m| n(m, "round")).max().unwrap_or(0);
        for round in 1..=rounds {
            let name = if round == rounds { t("Final") } else if round + 1 == rounds { t("Semi-finals") } else { format!("{} {round}", t("Round")) };
            let boxes = matches.iter().filter(|m| n(m, "round") == round).map(|m| {
                let sc = &m["score"]["sets"];
                let (a, b) = (sc[0].as_i64().unwrap_or(0), sc[1].as_i64().unwrap_or(0));
                let live = matches!(m["status"].as_str(), Some("ready" | "live"));
                let player = |i: usize, mine: i64, theirs: i64| {
                    let won = mine > theirs;
                    row![tx(m["players"][i]["username"].as_str().unwrap_or("—").to_string(), 14.0, if won { 600 } else { 400 }, if won { ink() } else { ink3() }).width(Length::Fill), tx(mine.to_string(), 14.0, 600, if won { ink() } else { ink3() })]
                };
                container(press(Look::Ghost, column![player(0, a, b), player(1, b, a)].spacing(4)).width(Length::Fill).height(Length::Shrink).padding([8, 12]).on_press(Msg::Play(n(m, "id")))).style(move |_| container::Style { border: iced::Border { radius: 10.0.into(), width: if live { 1.5 } else { 1.0 }, color: if live { acc() } else { line() } }, ..Default::default() }).into()
            });
            col = col.push(ui::sec(name, None, column(boxes).spacing(8)));
        }
        col = col.push(ui::sec(qbix_core::i18n::plural(entrants.len(), "{0} player", "{0} players"), None, ui::rows(entrants.iter().take(40).map(|e| ui::line(s(e, "username")).lead(ui::avatar(&s(e, "username"), 30.0)).into()).collect())));
        ui::scroll(col).height(Length::Fill).into()
    }
}
