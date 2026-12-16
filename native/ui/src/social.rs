//! The community: conversations with friends and groups, friends (requests, search), groups (members, their
//! tournaments and battles, invitations), and coaching (finding a coach, booking a session, your sessions). Everything
//! comes from the API; the socket's "social" events reload what changed.
use crate::ctx::{Ctx, spawn};
use crate::icon;
use crate::kit::{self, tx, tx1};
use crate::page::{Drawer, View, piece};
use crate::press::{Bit, Look, W, press};
use crate::task::Task;
use crate::theme::*;
use crate::tournaments::{n, s};
use egui::{Align, Margin, Rect, Ui, pos2, vec2};
use qbix_core::api::{ApiError, encode};
use qbix_core::{date, t, tf};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tab {
    Messages,
    Friends,
    Groups,
    Coaching,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tab(Tab),
    Me(Result<Value, ApiError>),
    Conversations(Result<Value, ApiError>),
    Open(i64),
    Messages(i64, Result<Value, ApiError>),
    Draft(String),
    Send,
    Sent(Result<Value, ApiError>),
    Search(String),
    Found(Result<Value, ApiError>),
    AddFriend(String),
    Accept(String),
    Remove(String),
    /// A friend removed (asked first, unlike a request declined).
    Unfriend(String),
    Done(Result<Value, ApiError>),
    Group(i64),
    GroupLoaded(Result<Value, ApiError>),
    Join(i64),
    NewGroup(String),
    CreateGroup,
    Coaches(Result<Value, ApiError>),
    Bookings(Result<Value, ApiError>),
    Coach(String),
    Slots(Result<Value, ApiError>),
    Book(String, i64),
    Note(String),
    Cancel(String),
    Drawer(bool),
    Chat(String),
    Invite(String),
    SendInvite(i64),
    Leave(i64),
    Battle(i64),
    TournamentName(String),
    CreateTournament(i64),
    AcceptBattle(i64),
    /// Play a match (the app takes it to the match's page).
    Play(i64),
}

enum Side {
    Group(Option<Result<Value, String>>),
    Coach(String, Option<Result<Value, String>>),
}

pub struct Page {
    me: Option<Result<Value, String>>,
    conversations: Option<Result<Vec<Value>, String>>,
    open_chat: Option<i64>,
    messages: Option<Result<Vec<Value>, String>>,
    draft: String,
    query: String,
    found: Vec<Value>,
    group_name: String,
    coaches: Option<Result<Vec<Value>, String>>,
    bookings: Vec<Value>,
    note: String,
    side: Option<Side>,
    open: bool,
    invite: String,
    tournament: String,
}

/// Whether the server offers coaching (hidden on the production server for now, as the web has it).
pub fn coaching_shown(ctx: &Ctx) -> bool { !ctx.store.settings.server.contains("cubix.vitrixxl.fr") }

impl Page {
    pub fn new() -> Self { Self { me: None, conversations: None, open_chat: None, messages: None, draft: String::new(), query: String::new(), found: vec![], group_name: String::new(), coaches: None, bookings: vec![], note: String::new(), side: None, open: false, invite: String::new(), tournament: String::new() } }

    fn tab(ctx: &Ctx) -> Tab {
        match ctx.store.settings.pref("social.tab") {
            Some("friends") => Tab::Friends,
            Some("groups") => Tab::Groups,
            Some("coaching") if coaching_shown(ctx) => Tab::Coaching,
            _ => Tab::Messages,
        }
    }

    pub fn enter(&mut self, ctx: &Ctx) -> Task<Msg> {
        if !ctx.store.signed_in() { return Task::none() }
        let get = |path: &'static str, m: fn(Result<Value, ApiError>) -> Msg| {
            let api = ctx.api();
            Task::perform(spawn(move || api.get::<Value>(path)), m)
        };
        let mut tasks = vec![get("social/me", Msg::Me), get("social/conversations", Msg::Conversations)];
        if Self::tab(ctx) == Tab::Coaching { tasks.extend([get("coaching/coaches", Msg::Coaches), get("coaching/bookings", Msg::Bookings)]) }
        if let Some(id) = self.open_chat { tasks.push(self.load_messages(ctx, id)) }
        Task::batch(tasks)
    }

    fn load_messages(&self, ctx: &Ctx, id: i64) -> Task<Msg> {
        let api = ctx.api();
        let read = ctx.api();
        Task::perform(
            spawn(move || {
                let r = api.get::<Value>(&format!("social/conversations/{id}/messages"));
                let _ = read.post::<Value>(&format!("social/conversations/{id}/read"), &json!({}));
                r
            }),
            move |r| Msg::Messages(id, r),
        )
    }

    /// An event of the socket's "social" channel: what it touches is read again.
    pub fn live(&mut self, _v: &Value, ctx: &Ctx) -> Task<Msg> { self.enter(ctx) }

    pub fn unread(&self) -> i64 { self.conversations.as_ref().and_then(|c| c.as_ref().ok()).map_or(0, |c| c.iter().map(|x| n(x, "unread")).sum()) }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        let call = |ctx: &Ctx, method: &'static str, path: String, body: Value| {
            let api = ctx.api();
            Task::perform(spawn(move || api.send::<Value>(method, &path, &body)), Msg::Done)
        };
        match msg {
            Msg::Tab(tab) => {
                ctx.store.settings.set_pref("social.tab", match tab { Tab::Messages => "messages", Tab::Friends => "friends", Tab::Groups => "groups", Tab::Coaching => "coaching" });
                ctx.changed();
                self.open = false;
                return self.enter(ctx);
            }
            Msg::Me(r) => self.me = Some(r.map_err(|e| e.message())),
            Msg::Conversations(r) => self.conversations = Some(r.map(|v| v.as_array().cloned().unwrap_or_default()).map_err(|e| e.message())),
            Msg::Open(id) => {
                self.open_chat = Some(id);
                self.messages = None;
                if Self::tab(ctx) != Tab::Messages { ctx.store.settings.set_pref("social.tab", "messages") }
                return self.load_messages(ctx, id);
            }
            Msg::Messages(id, r) => if self.open_chat == Some(id) { self.messages = Some(r.map(|v| v.as_array().cloned().unwrap_or_default()).map_err(|e| e.message())) },
            Msg::Draft(d) => self.draft = d.chars().take(1000).collect(),
            Msg::Send => {
                let Some(id) = self.open_chat else { return Task::none() };
                let body = self.draft.trim().to_string();
                if body.is_empty() { return Task::none() }
                self.draft.clear();
                let api = ctx.api();
                return Task::perform(spawn(move || api.post::<Value>(&format!("social/conversations/{id}/messages"), &json!({ "body": body }))), Msg::Sent);
            }
            Msg::Sent(r) => {
                if let Err(e) = r { ctx.toast(e.message()) }
                if let Some(id) = self.open_chat { return self.load_messages(ctx, id) }
            }
            Msg::Search(q) => {
                self.query = q;
                if self.query.trim().len() >= 2 {
                    let (api, q) = (ctx.api(), encode(self.query.trim()));
                    return Task::perform(spawn(move || api.get::<Value>(&format!("social/users?q={q}"))), Msg::Found);
                }
                self.found.clear();
            }
            Msg::Found(r) => self.found = r.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default(),
            Msg::AddFriend(name) => return call(ctx, "POST", "social/friends".into(), json!({ "username": name })),
            Msg::Accept(id) => return call(ctx, "POST", format!("social/friends/{id}/accept"), json!({})),
            Msg::Remove(id) | Msg::Unfriend(id) => return call(ctx, "DELETE", format!("social/friends/{id}"), json!({})),
            Msg::Done(r) => {
                match r {
                    Ok(_) => ctx.toast(t("Done")),
                    Err(e) => ctx.toast(e.message()),
                }
                return self.enter(ctx);
            }
            Msg::Group(id) => {
                self.side = Some(Side::Group(None));
                self.open = true;
                let api = ctx.api();
                return Task::perform(spawn(move || api.get::<Value>(&format!("social/groups/{id}"))), Msg::GroupLoaded);
            }
            Msg::GroupLoaded(r) => self.side = Some(Side::Group(Some(r.map_err(|e| e.message())))),
            Msg::Join(id) => return call(ctx, "POST", format!("social/groups/{id}/join"), json!({})),
            Msg::NewGroup(name) => self.group_name = name.chars().take(60).collect(),
            Msg::CreateGroup => {
                let name = self.group_name.trim().to_string();
                if name.len() < 2 { return Task::none() }
                self.group_name.clear();
                return call(ctx, "POST", "social/groups".into(), json!({ "name": name, "description": "" }));
            }
            Msg::Coaches(r) => self.coaches = Some(r.map(|v| v.as_array().cloned().unwrap_or_default()).map_err(|e| e.message())),
            Msg::Bookings(r) => self.bookings = r.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default(),
            Msg::Coach(id) => {
                self.side = Some(Side::Coach(id.clone(), None));
                self.open = true;
                let api = ctx.api();
                return Task::perform(spawn(move || api.get::<Value>(&format!("coaching/coaches/{id}/slots"))), Msg::Slots);
            }
            Msg::Slots(r) => if let Some(Side::Coach(id, _)) = &self.side { self.side = Some(Side::Coach(id.clone(), Some(r.map_err(|e| e.message())))) },
            Msg::Book(coach, start) => {
                let note = self.note.trim().to_string();
                self.open = false;
                return call(ctx, "POST", "coaching/bookings".into(), json!({ "coachId": coach, "start": start, "note": note, "cancellationPolicy": "24h-v1" }));
            }
            Msg::Note(note) => self.note = note.chars().take(1000).collect(),
            Msg::Cancel(id) => return call(ctx, "POST", format!("coaching/bookings/{id}/cancel"), json!({})),
            Msg::Drawer(o) => self.open = o,
            Msg::Invite(name) => self.invite = name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(24).collect(),
            Msg::SendInvite(group) => {
                let name = std::mem::take(&mut self.invite);
                return call(ctx, "POST", format!("social/groups/{group}/invite"), json!({ "username": name }));
            }
            Msg::Leave(group) => {
                let me = ctx.store.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                self.open = false;
                return call(ctx, "DELETE", format!("social/groups/{group}/members/{me}"), json!({}));
            }
            Msg::Battle(group) => {
                let event = ctx.store.settings.context.event_id();
                return call(ctx, "POST", "matches".into(), json!({ "groupId": group, "event": event, "points": 3, "sets": 1 }));
            }
            Msg::TournamentName(n) => self.tournament = n.chars().take(60).collect(),
            Msg::CreateTournament(group) => {
                let name = std::mem::take(&mut self.tournament);
                let event = ctx.store.settings.context.event_id();
                let starts = qbix_core::store::now_ms() as i64 + 15 * 60_000;
                return call(ctx, "POST", "tournaments".into(), json!({ "groupId": group, "name": name, "description": "", "event": event, "points": 3, "sets": 1, "startsAt": starts, "maxPlayers": 16 }));
            }
            Msg::AcceptBattle(m) => return call(ctx, "POST", format!("matches/{m}/accept"), json!({})),
            Msg::Play(_) => {}
            Msg::Chat(user) => {
                let api = ctx.api();
                return Task::perform(spawn(move || api.post::<Value>("social/conversations", &json!({ "userId": user }))), |r| match r {
                    Ok(v) => Msg::Open(n(&v, "id")),
                    Err(e) => Msg::Done(Err(e)),
                });
            }
        }
        Task::none()
    }

    pub fn escape(&mut self) { self.open = false }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let tab = Self::tab(ctx);
        let mut view = View::new(t("Social"), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            if !ctx.store.signed_in() { return kit::middle(ui, "no-account", |ui| kit::empty(ui, t("Friends, groups and messages need an account"), t("Sign in from the profile to talk with other cubers, join groups and find a coach."))) }
            match tab {
                Tab::Messages => self.messages_view(ui, ctx, out),
                Tab::Friends => self.friends_view(ui, ctx, out),
                Tab::Groups => self.groups_view(ui, ctx, out),
                Tab::Coaching => self.coaching_view(ui, ctx, out),
            }
        });
        let mut tabs = vec![(Tab::Messages, "Messages"), (Tab::Friends, "Friends"), (Tab::Groups, "Groups")];
        if coaching_shown(ctx) { tabs.push((Tab::Coaching, "Coaching")) }
        let unread = self.unread();
        view.tabs = tabs.into_iter().map(|(k, name)| (if k == Tab::Messages && unread > 0 { format!("{} · {unread}", t(name)) } else { t(name) }, Msg::Tab(k), k == tab)).collect();
        if let Some(side) = &self.side {
            let (title, key) = match side {
                Side::Group(Some(Ok(v))) => (s(v, "name"), format!("group:{}", n(v, "id"))),
                Side::Group(_) => (t("Group"), "group".into()),
                Side::Coach(id, _) => (self.coach(id).map_or_else(|| t("Coach"), |c| s(c, "username")), format!("coach:{id}")),
            };
            let body = piece(move |ui: &mut Ui, out: &mut Vec<Msg>| match side {
                Side::Group(None) => {
                    kit::small(ui, t("Loading…"));
                }
                Side::Group(Some(Err(e))) => {
                    kit::small(ui, e.clone());
                }
                Side::Group(Some(Ok(v))) => self.group_view(ui, v, out),
                Side::Coach(id, slots) => self.coach_view(ui, id, self.coach(id), slots.as_ref(), out),
            });
            view.drawer = Some(Drawer { wide: false, open: self.open, key, title, sub: None, back: None, close: Msg::Drawer(false), body });
        }
        view
    }

    fn coach(&self, id: &str) -> Option<&Value> { self.coaches.as_ref().and_then(|c| c.as_ref().ok()).and_then(|c| c.iter().find(|x| s(x, "id") == id)) }

    fn conversation_name(c: &Value) -> String { c["with"]["username"].as_str().or(c["group"]["name"].as_str()).unwrap_or("?").to_string() }

    fn messages_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let list = |ui: &mut Ui, out: &mut Vec<Msg>| match &self.conversations {
            None => {
                kit::small(ui, t("Loading…"));
            }
            Some(Err(e)) => kit::middle(ui, "conversations-error", |ui| { kit::small(ui, e.clone()); }),
            Some(Ok(list)) if list.is_empty() => kit::middle(ui, "no-conversation", |ui| kit::empty(ui, t("No conversation yet"), t("Add friends or join a group to talk."))),
            Some(Ok(list)) => kit::scroll(ui, "conversations", |ui| {
                egui::Frame::new().inner_margin(Margin { right: 12, ..Margin::ZERO }).show(ui, |ui| {
                    let mut aside = |ui: &mut Ui| kit::aside(ui, t("Syncing live"));
                    kit::sec(ui, t("Conversations"), Some(&mut aside), |ui| {
                        kit::rows(ui, |ui| {
                            for c in list {
                                let id = n(c, "id");
                                let name = Self::conversation_name(c);
                                let last = c["lastMessage"].as_object().map(|m| if m.get("card").and_then(Value::as_str).is_some() { t("A battle") } else { m.get("body").and_then(Value::as_str).unwrap_or("").chars().take(60).collect() }).unwrap_or_default();
                                let unread = n(c, "unread");
                                let who = name.clone();
                                let mut line = kit::line(name).lead(move |ui| { kit::avatar(ui, &who, 36.0); }).sub(last).on(true);
                                if unread > 0 {
                                    line = line.right(move |ui| { kit::chip(ui, unread.to_string(), ink(), acc_tint()); });
                                } else if self.open_chat == Some(id) {
                                    line = line.right(|ui| { kit::icon_label(ui, icon::CHECK, 14.0, ink3()); });
                                }
                                if line.show(ui) { out.push(Msg::Open(id)) }
                            }
                        });
                    });
                });
            }),
        };
        let thread = |ui: &mut Ui, out: &mut Vec<Msg>| match (&self.open_chat, &self.messages) {
            (None, _) => kit::middle(ui, "no-thread", |ui| kit::empty(ui, t("Choose a conversation"), t("Your messages with friends and groups."))),
            (Some(_), None) => kit::middle(ui, "thread-loading", |ui| { kit::small(ui, t("Loading…")); }),
            (Some(_), Some(Err(e))) => kit::middle(ui, "thread-error", |ui| { kit::small(ui, e.clone()); }),
            (Some(id), Some(Ok(msgs))) => {
                let me = ctx.store.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                let conv = self.conversations.as_ref().and_then(|c| c.as_ref().ok()).and_then(|c| c.iter().find(|x| n(x, "id") == *id));
                let writable = conv.is_none_or(|c| c["open"].as_bool() != Some(false));
                ui.spacing_mut().item_spacing.y = 12.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ctx.phone && press(Look::Ghost, vec![Bit::Icon(icon::BACK, 17.0, ink3())]).width(W::Fixed(36.0)).height(36.0).radius(9.0).padding(0.0, 0.0).show(ui).clicked() { out.push(Msg::Tab(Tab::Messages)) }
                    tx1(ui, conv.map(Self::conversation_name).unwrap_or_default(), if ctx.phone { 17.0 } else { 13.0 }, 600, if ctx.phone { ink() } else { ink3() });
                });
                kit::with_foot(
                    ui,
                    "thread-input",
                    12.0,
                    out,
                    |ui, out| {
                        if !writable {
                            kit::small(ui, t("You are no longer friends: this conversation is closed."));
                            return;
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let mut draft = self.draft.clone();
                            let w = ui.available_width() - 52.0;
                            let r = ui.allocate_ui(vec2(w, 40.0), |ui| kit::field(ui, &t("Message"), &mut draft)).inner;
                            if r.changed() { out.push(Msg::Draft(draft)) }
                            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { out.push(Msg::Send) }
                            if press(Look::Primary, vec![Bit::Icon(icon::SEND, 15.0, on_acc())]).width(W::Fixed(44.0)).padding(0.0, 0.0).show(ui).clicked() { out.push(Msg::Send) }
                        });
                    },
                    |ui, _| {
                        kit::scroll_of(ui, "thread", true, |ui| {
                            egui::Frame::new().inner_margin(Margin { right: 12, ..Margin::ZERO }).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;
                                for m in msgs {
                                    let mine = s(m, "senderId") == me;
                                    let body = if m.get("match").is_some_and(|x| !x.is_null()) { tf("A battle: {0}", &[&crate::challenges::label_of(&s(&m["match"], "event"))]) } else if m.get("tournament").is_some_and(|x| !x.is_null()) { tf("Tournament: {0}", &[&s(&m["tournament"], "name")]) } else { s(m, "body") };
                                    let fg = if mine { on_acc() } else { ink() };
                                    let head = if mine { date::ago(n(m, "createdAt")) } else { format!("{} · {}", m["sender"]["username"].as_str().unwrap_or(""), date::ago(n(m, "createdAt"))) };
                                    ui.with_layout(egui::Layout::top_down(if mine { Align::Max } else { Align::Min }), |ui| {
                                        egui::Frame::new().fill(if mine { acc() } else { track() }.into()).corner_radius(14).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                                            ui.set_max_width(if ctx.phone { 246.0 } else { 276.0 });
                                            ui.spacing_mut().item_spacing.y = 1.0;
                                            ui.with_layout(egui::Layout::top_down(Align::Min), |ui| {
                                                tx(ui, head, 11.0, 400, fade(fg, 0.7));
                                                tx(ui, body, 15.0, 400, fg);
                                            });
                                        });
                                    });
                                }
                            });
                        });
                    },
                );
            }
        };
        if ctx.phone {
            if self.open_chat.is_some() { thread(ui, out) } else { list(ui, out) }
            return;
        }
        let room = kit::rest(ui);
        let pane = Rect::from_min_max(pos2(room.right() - 440.0, room.top()), room.max);
        kit::place(ui, Rect::from_min_max(pos2(room.left(), room.top() + 10.0), pos2(pane.left() - 24.0, room.bottom())), Align::Min, |ui| list(ui, out));
        crate::surface::fill(ui.painter(), pane, 20.0, sunken());
        kit::place(ui, Rect::from_min_max(pane.min + vec2(24.0, 22.0), pane.max - vec2(18.0, 22.0)), Align::Min, |ui| thread(ui, out));
    }

    fn person(ui: &mut Ui, p: &Value, sub: Option<String>, actions: impl FnOnce(&mut Ui)) {
        let name = s(p, "username");
        let who = name.clone();
        let mut l = kit::line(name).lead(move |ui| { kit::avatar(ui, &who, 36.0); }).right(actions);
        if let Some(sub) = sub { l = l.sub(sub) }
        l.show(ui);
    }

    fn friends_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(Ok(me)) = &self.me else {
            let text = self.me.as_ref().and_then(|m| m.as_ref().err().cloned()).unwrap_or_else(|| t("Loading…"));
            return kit::middle(ui, "me", |ui| { kit::small(ui, text); });
        };
        ui.spacing_mut().item_spacing.y = 20.0;
        kit::column(ui, 8.0, |ui| {
            let w = if ctx.phone { ui.available_width() } else { 520.0 };
            let mut query = self.query.clone();
            let r = ui.allocate_ui(vec2(w, 40.0), |ui| kit::field(ui, &t("Find a cuber by username"), &mut query)).inner;
            if r.changed() { out.push(Msg::Search(query)) }
            if !self.found.is_empty() {
                ui.allocate_ui(vec2(w, 0.0), |ui| {
                    kit::rows(ui, |ui| {
                        for f in &self.found {
                            let mut add = false;
                            Self::person(ui, f, None, |ui| add = kit::button(Look::Primary, Some(icon::USER_PLUS), t("Add"), true).show(ui).clicked());
                            if add { out.push(Msg::AddFriend(s(f, "username"))) }
                        }
                    });
                });
            }
        });
        let friends = me["friends"].as_array().cloned().unwrap_or_default();
        let count = qbix_core::i18n::plural(friends.len(), "{0} friend", "{0} friends");
        let incoming = me["incoming"].as_array().cloned().unwrap_or_default();
        let outgoing = me["outgoing"].as_array().cloned().unwrap_or_default();
        kit::cols(
            ui,
            ctx.phone,
            "friends",
            out,
            |ui, out| {
                let mut aside = |ui: &mut Ui| kit::aside(ui, count.clone());
                kit::sec(ui, t("Friends"), Some(&mut aside), |ui| {
                    if friends.is_empty() {
                        kit::small(ui, t("Find a cuber by their username to add them."));
                        return;
                    }
                    kit::rows(ui, |ui| {
                        for p in &friends {
                            let id = s(p, "id");
                            let mut pressed = None;
                            Self::person(ui, p, None, |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let b = |ui: &mut Ui, g| press(Look::Ghost, vec![Bit::Icon(g, 17.0, ink3())]).width(W::Fixed(36.0)).height(36.0).radius(9.0).padding(0.0, 0.0).show(ui).clicked();
                                if b(ui, icon::CHAT) { pressed = Some(Msg::Chat(id.clone())) }
                                if b(ui, icon::CLOSE) { pressed = Some(Msg::Unfriend(id.clone())) }
                            });
                            out.extend(pressed);
                        }
                    });
                });
            },
            |ui, out| {
                kit::sec(ui, t("Requests"), None, |ui| {
                    if incoming.is_empty() && outgoing.is_empty() {
                        kit::small(ui, t("No request waiting."));
                        return;
                    }
                    kit::rows(ui, |ui| {
                        for p in &incoming {
                            let id = s(p, "id");
                            let mut pressed = None;
                            Self::person(ui, p, Some(t("Wants to be your friend")), |ui| {
                                if kit::button(Look::Soft, None, t("Decline"), true).show(ui).clicked() { pressed = Some(Msg::Remove(id.clone())) }
                                if kit::button(Look::Primary, None, t("Accept"), true).show(ui).clicked() { pressed = Some(Msg::Accept(id.clone())) }
                            });
                            out.extend(pressed);
                        }
                        for p in &outgoing { Self::person(ui, p, Some(t("Request sent · waiting")), |_| {}) }
                    });
                });
            },
        );
    }

    fn groups_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(Ok(me)) = &self.me else { return kit::middle(ui, "me", |ui| { kit::small(ui, t("Loading…")); }) };
        let groups = me["groups"].as_array().cloned().unwrap_or_default();
        let invitations = me["invitations"].as_array().cloned().unwrap_or_default();
        kit::cols(
            ui,
            ctx.phone,
            "groups",
            out,
            |ui, out| {
                kit::sec(ui, t("Your groups"), None, |ui| {
                    ui.spacing_mut().item_spacing.y = 14.0;
                    if groups.is_empty() {
                        kit::small(ui, t("You are in no group yet: create one, or accept an invitation."));
                    } else {
                        kit::rows(ui, |ui| {
                            for g in &groups {
                                if kit::line(s(g, "name")).sub(format!("{} · {}", qbix_core::i18n::plural(n(g, "members") as usize, "{0} member", "{0} members"), t(&s(g, "role")))).on(true).show(ui) { out.push(Msg::Group(n(g, "id"))) }
                            }
                        });
                    }
                    field_row(ui, &t("The group's name"), self.group_name.clone(), (icon::PLUS, t("Create a group")), self.group_name.trim().len() >= 2, Msg::NewGroup, Msg::CreateGroup, out);
                });
            },
            |ui, out| {
                kit::sec(ui, t("Invitations"), None, |ui| {
                    if invitations.is_empty() {
                        kit::small(ui, t("No invitation waiting."));
                        return;
                    }
                    kit::rows(ui, |ui| {
                        for g in &invitations {
                            let mut join = false;
                            kit::line(s(g, "name")).sub(tf("invited by {0}", &[&s(g, "invitedBy")])).right(|ui| join = kit::button(Look::Primary, None, t("Join"), true).show(ui).clicked()).show(ui);
                            if join { out.push(Msg::Join(n(g, "id"))) }
                        }
                    });
                });
            },
        );
    }

    fn group_view(&self, ui: &mut Ui, g: &Value, out: &mut Vec<Msg>) {
        let id = n(g, "id");
        let admin = matches!(g["role"].as_str(), Some("owner" | "admin"));
        kit::scroll(ui, "group", |ui| {
            egui::Frame::new().inner_margin(Margin { right: 10, ..Margin::ZERO }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 28.0;
                kit::column(ui, 12.0, |ui| {
                    let about = s(g, "description");
                    if !about.is_empty() { kit::body(ui, about); }
                    if kit::button(Look::Primary, None, t("Open conversation"), false).width(W::Fill).show(ui).clicked() { out.push(Msg::Open(n(g, "conversationId"))) }
                });
                // Battles: challenging the group, then those waiting, being played or done.
                kit::sec(ui, t("Group battle"), None, |ui| {
                    kit::rows(ui, |ui| {
                        let mut challenge = false;
                        kit::line(t("Challenge the group")).sub(t("A battle on the timer's event")).right(|ui| challenge = kit::button(Look::Soft, None, t("Challenge"), true).show(ui).clicked()).show(ui);
                        if challenge { out.push(Msg::Battle(id)) }
                        for b in g["battles"].as_array().cloned().unwrap_or_default().iter().rev().take(12) {
                            let p = |i: usize| b["players"][i]["username"].as_str().unwrap_or("—").to_string();
                            let status = s(b, "status");
                            let mid = n(b, "id");
                            let mut pressed = None;
                            kit::line(format!("{} vs {}", p(0), p(1))).sub(crate::challenges::label_of(&s(b, "event"))).right(|ui| match status.as_str() {
                                "waiting" => if kit::button(Look::Primary, None, t("Accept"), true).show(ui).clicked() { pressed = Some(Msg::AcceptBattle(mid)) },
                                "ready" | "live" => if kit::button(Look::Primary, None, t("Play"), true).show(ui).clicked() { pressed = Some(Msg::Play(mid)) },
                                _ => { kit::small(ui, t(&status)); }
                            }).show(ui);
                            out.extend(pressed);
                        }
                    });
                });
                let tournaments = g["tournaments"].as_array().cloned().unwrap_or_default();
                if !tournaments.is_empty() || admin {
                    kit::sec(ui, t("Group tournament"), None, |ui| {
                        ui.spacing_mut().item_spacing.y = 12.0;
                        if !tournaments.is_empty() { kit::rows(ui, |ui| for x in &tournaments { kit::line(s(x, "name")).sub(t(&s(x, "status"))).show(ui); }) }
                        if admin {
                            field_row(ui, &t("Its name"), self.tournament.clone(), (icon::PLUS, t("Create")), self.tournament.trim().len() >= 2, Msg::TournamentName, Msg::CreateTournament(id), out);
                            kit::small(ui, t("It opens for registration now and starts in 15 minutes, on the timer's event, first to 3 points."));
                        }
                    });
                }
                let members = g["members"].as_array().cloned().unwrap_or_default();
                let mut aside = |ui: &mut Ui| kit::aside(ui, qbix_core::i18n::plural(members.len(), "{0} member", "{0} members"));
                kit::sec(ui, t("Members"), Some(&mut aside), |ui| {
                    ui.spacing_mut().item_spacing.y = 12.0;
                    kit::rows(ui, |ui| {
                        for m in &members {
                            let name = s(m, "username");
                            let who = name.clone();
                            kit::line(name).lead(move |ui| { kit::avatar(ui, &who, 30.0); }).value(t(&s(m, "role"))).show(ui);
                        }
                    });
                    field_row(ui, &t("Invite a cuber by username"), self.invite.clone(), (icon::PLUS, t("Invite")), self.invite.len() >= 3, Msg::Invite, Msg::SendInvite(id), out);
                });
                if g["role"].as_str() != Some("owner") && kit::button(Look::Danger, None, t("Leave the group"), true).show(ui).clicked() { out.push(Msg::Leave(id)) }
            });
        });
    }

    fn coaching_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        kit::cols(
            ui,
            ctx.phone,
            "coaching",
            out,
            |ui, out| {
                kit::sec(ui, t("Coaches"), None, |ui| match &self.coaches {
                    None => {
                        kit::small(ui, t("Loading…"));
                    }
                    Some(Err(e)) => {
                        kit::small(ui, e.clone());
                    }
                    Some(Ok(list)) => kit::rows(ui, |ui| {
                        for c in list {
                            let events = c["events"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(crate::challenges::label_of).collect::<Vec<_>>().join(", ")).unwrap_or_default();
                            let price = format!("{:.0} € · ★ {:.1}", n(c, "priceCents") as f64 / 100.0, c["rating"].as_f64().unwrap_or(0.0));
                            let name = s(c, "username");
                            let who = name.clone();
                            if kit::line(name).lead(move |ui| { kit::avatar(ui, &who, 36.0); }).sub(format!("{} · {events}", s(c, "headline"))).value(price).on(true).show(ui) { out.push(Msg::Coach(s(c, "id"))) }
                        }
                    }),
                });
            },
            |ui, out| {
                kit::sec(ui, t("My bookings"), None, |ui| {
                    if self.bookings.is_empty() {
                        kit::small(ui, t("No session booked yet."));
                        return;
                    }
                    ui.spacing_mut().item_spacing.y = 10.0;
                    kit::rows(ui, |ui| {
                        for b in &self.bookings {
                            let who = b["with"]["username"].as_str().unwrap_or("").to_string();
                            let line = kit::line(who).sub(date::with_time(n(b, "startsAt")));
                            if b["status"] == "booked" {
                                let mut cancel = false;
                                let opened = line.right(|ui| cancel = kit::button(Look::Soft, None, t("Cancel"), true).show(ui).clicked()).on(true).show(ui);
                                if cancel { out.push(Msg::Cancel(s(b, "id"))) } else if opened { out.push(Msg::Open(n(b, "conversationId"))) }
                            } else {
                                line.value(t(&s(b, "status"))).show(ui);
                            }
                        }
                    });
                    kit::small(ui, t("Free cancellation up to 24 hours before the session."));
                });
            },
        );
    }

    fn coach_view(&self, ui: &mut Ui, id: &str, coach: Option<&Value>, slots: Option<&Result<Value, String>>, out: &mut Vec<Msg>) {
        kit::scroll(ui, "coach", |ui| {
            egui::Frame::new().inner_margin(Margin { right: 10, ..Margin::ZERO }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 18.0;
                if let Some(c) = coach {
                    let mut job = egui::text::LayoutJob::simple(s(c, "bio"), egui::FontId::new(15.0, text(400)), ink().into(), ui.available_width());
                    for section in &mut job.sections { section.format.line_height = Some(15.0 * 1.5) }
                    ui.add(egui::Label::new(job).selectable(false));
                }
                let mut note = self.note.clone();
                if kit::field(ui, &t("A note for your coach"), &mut note).changed() { out.push(Msg::Note(note)) }
                match slots {
                    None => {
                        kit::small(ui, t("Loading the free slots…"));
                    }
                    Some(Err(e)) => {
                        kit::small(ui, e.clone());
                    }
                    Some(Ok(v)) => {
                        kit::sec(ui, tf("Free slots · {0} minutes", &[&n(v, "sessionMinutes")]), None, |ui| {
                            kit::rows(ui, |ui| {
                                for slot in v["slots"].as_array().cloned().unwrap_or_default().into_iter().take(24) {
                                    let start = n(&slot, "start");
                                    let mut book = false;
                                    kit::line(date::with_time(start)).right(|ui| book = kit::button(Look::Primary, None, t("Book"), true).show(ui).clicked()).show(ui);
                                    if book { out.push(Msg::Book(id.to_string(), start)) }
                                }
                            });
                        });
                        kit::small(ui, t("Free cancellation up to 24 hours before the session."));
                    }
                }
            });
        });
    }
}

/// A field and the button that does what it is for (Enter does too).
#[allow(clippy::too_many_arguments)]
fn field_row(ui: &mut Ui, placeholder: &str, value: String, button: (char, String), ready: bool, edit: fn(String) -> Msg, done: Msg, out: &mut Vec<Msg>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let mut text = value;
        let w = ui.available_width() - crate::press::galley(ui, button.1.clone(), 14.0, 600, ink(), f32::INFINITY).size().x - 32.0 - 22.0 - 8.0;
        let r = ui.allocate_ui(vec2(w, 40.0), |ui| kit::field(ui, placeholder, &mut text)).inner;
        if r.changed() { out.push(edit(text)) }
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && ready { out.push(done.clone()) }
        if kit::button(Look::Soft, Some(button.0), button.1, false).enabled(ready).show(ui).clicked() { out.push(done) }
    });
}
