//! The community, on one page: what waits for an answer, one's groups, one's friends, each pressed to talk; the field
//! that finds a cuber, or names a new group, is on a phone's dock. What a group has besides its talk (members, battles,
//! tournaments) is in its sheet. Coaching (finding a coach, booking a session) is a page of its own where there is any.
//! Everything comes from the API; the socket's "social" events reload what changed.
use crate::ctx::{Ctx, spawn};
use crate::icon;
use crate::kit::{self, tx1};
use crate::page::{Drawer, View, piece};
use crate::press::{Bit, Look, W, press};
use crate::spring::Spring;
use crate::shelf::lines;
use crate::swap;
use crate::task::Task;
use crate::theme::*;
use crate::tournaments::{n, s};
use egui::{Align, Margin, Rect, Ui, pos2, vec2};
use qbix_core::api::{ApiError, encode};
use qbix_core::{date, t, tf};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tab {
    People,
    Coaching,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tab(Tab),
    Me(Result<Value, ApiError>),
    Conversations(Result<Value, ApiError>),
    Open(i64),
    /// Back to the list, from the conversation a phone shows alone.
    Close,
    Messages(i64, Result<Value, ApiError>),
    Draft(String),
    Send,
    /// A message that did not go, sent again.
    Again(u64),
    /// The answer to a message sent: its conversation, its key.
    Sent(i64, u64, Result<Value, ApiError>),
    Search(String),
    Found(String, Result<Value, ApiError>),
    AddFriend(String),
    Accept(String),
    Remove(String),
    /// A friend removed (asked first, unlike a request declined).
    Unfriend(String),
    Done(Result<Value, ApiError>),
    Group(i64),
    GroupLoaded(i64, Result<Value, ApiError>),
    Join(i64),
    /// The field names a new group, or finds a cuber again; it is written in at once.
    Naming(bool),
    Finding,
    NewGroup(String),
    CreateGroup,
    Coaches(Result<Value, ApiError>),
    Bookings(Result<Value, ApiError>),
    Coach(String),
    Slots(String, Result<Value, ApiError>),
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
    Group(i64, Option<Result<Value, String>>),
    Coach(String, Option<Result<Value, String>>),
}

/// A message on its way: in its conversation as soon as it is written, marked if it did not go.
struct Outgoing {
    key: u64,
    conversation: i64,
    body: String,
    /// The last message there when it was sent: it is one that comes after.
    after: i64,
    /// On its way now: those of a conversation go one after the other, or they could cross.
    going: bool,
    failed: bool,
}

pub struct Page {
    /// Whose page it is: another account's begins anew.
    account: String,
    me: Option<Result<Value, String>>,
    conversations: Option<Result<Vec<Value>, String>>,
    open_chat: Option<i64>,
    messages: Option<Result<Vec<Value>, String>>,
    /// What is being written in each conversation.
    drafts: HashMap<i64, String>,
    outgoing: Vec<Outgoing>,
    /// The messages sent from here, by the key they were first shown under.
    keys: HashMap<i64, u64>,
    query: String,
    found: Option<Result<Vec<Value>, String>>,
    /// Who a request was made about, until the server answers.
    asked: HashSet<String>,
    group_name: String,
    /// The field is for a new group's name, and is to be written in.
    naming: bool,
    write: std::cell::Cell<bool>,
    coaches: Option<Result<Vec<Value>, String>>,
    bookings: Option<Result<Vec<Value>, String>>,
    note: String,
    side: Option<Side>,
    open: bool,
    invite: String,
    tournament: String,
}

/// Whether the server offers coaching (hidden on the production server for now, as the web has it).
pub fn coaching_shown(ctx: &Ctx) -> bool { !ctx.store.settings.server.contains("cubix.vitrixxl.fr") }

impl Page {
    pub fn new() -> Self { Self { account: String::new(), me: None, conversations: None, open_chat: None, messages: None, drafts: HashMap::new(), outgoing: vec![], keys: HashMap::new(), query: String::new(), found: None, asked: HashSet::new(), group_name: String::new(), naming: false, write: Default::default(), coaches: None, bookings: None, note: String::new(), side: None, open: false, invite: String::new(), tournament: String::new() } }

    fn tab(ctx: &Ctx) -> Tab {
        match ctx.store.settings.pref("social.tab") {
            Some("coaching") if coaching_shown(ctx) => Tab::Coaching,
            _ => Tab::People,
        }
    }

    pub fn enter(&mut self, ctx: &Ctx) -> Task<Msg> {
        let account = ctx.store.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        if self.account != account { *self = Self { account, ..Self::new() } }
        if !ctx.store.signed_in() { return Task::none() }
        let get = |path: &'static str, m: fn(Result<Value, ApiError>) -> Msg| {
            let api = ctx.api();
            Task::perform(spawn(move || api.get::<Value>(path)), m)
        };
        let mut tasks = vec![get("social/me", Msg::Me), get("social/conversations", Msg::Conversations)];
        if Self::tab(ctx) == Tab::Coaching { tasks.extend([get("coaching/coaches", Msg::Coaches), get("coaching/bookings", Msg::Bookings)]) }
        // Reading a conversation tells the server it was seen.
        if let Some(id) = self.open_chat && Self::tab(ctx) == Tab::People { tasks.push(self.load_messages(ctx, id)) }
        if let Some(Side::Group(id, _)) = &self.side && self.open { tasks.push(self.load_group(ctx, *id)) }
        Task::batch(tasks)
    }

    fn load_group(&self, ctx: &Ctx, id: i64) -> Task<Msg> {
        let api = ctx.api();
        Task::perform(spawn(move || api.get::<Value>(&format!("social/groups/{id}"))), move |r| Msg::GroupLoaded(id, r))
    }

    /// Sends the next message of a conversation, once the one before has its answer.
    fn send(&mut self, ctx: &Ctx, conversation: i64) -> Task<Msg> {
        if self.outgoing.iter().any(|o| o.conversation == conversation && o.going) { return Task::none() }
        let Some(o) = self.outgoing.iter_mut().find(|o| o.conversation == conversation && !o.failed) else { return Task::none() };
        o.going = true;
        let key = o.key;
        let (api, id, body) = (ctx.api(), o.conversation, o.body.clone());
        Task::perform(spawn(move || api.post::<Value>(&format!("social/conversations/{id}/messages"), &json!({ "body": body }))), move |r| Msg::Sent(id, key, r))
    }

    /// The message `key` was sent as `id`: it stays the one shown.
    fn arrived(&mut self, key: u64, id: i64) {
        self.keys.insert(id, key);
        self.outgoing.retain(|o| o.key != key);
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

    /// An event of the socket's "social" channel, while the page is shown: what it touches is read again.
    pub fn live(&mut self, _v: &Value, ctx: &Ctx) -> Task<Msg> { self.enter(ctx) }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        let call = |ctx: &Ctx, method: &'static str, path: String, body: Value| {
            let api = ctx.api();
            Task::perform(spawn(move || api.send::<Value>(method, &path, &body)), Msg::Done)
        };
        match msg {
            Msg::Tab(tab) => {
                ctx.store.settings.set_pref("social.tab", match tab { Tab::People => "people", Tab::Coaching => "coaching" });
                ctx.changed();
                self.open = false;
                return self.enter(ctx);
            }
            Msg::Me(r) => {
                keep(&mut self.me, r);
                self.asked.clear();
            }
            Msg::Conversations(r) => keep(&mut self.conversations, list(r)),
            Msg::Open(id) => {
                if self.open_chat != Some(id) { self.messages = None }
                self.open_chat = Some(id);
                self.open = false;
                if Self::tab(ctx) != Tab::People { ctx.store.settings.set_pref("social.tab", "people") }
                // Who was looked for is found.
                (self.query, self.found) = (String::new(), None);
                // One just begun is not in the list, which says who it is with.
                return if self.conversation(id).is_none() { self.enter(ctx) } else { self.load_messages(ctx, id) };
            }
            Msg::Close => self.open_chat = None,
            Msg::Messages(id, r) => if self.open_chat == Some(id) {
                let me = ctx.store.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                // The list can bring a message sent from here before the answer to its sending does.
                for m in r.iter().filter_map(|v| v.as_array()).flatten() {
                    if s(m, "senderId") != me || self.keys.contains_key(&n(m, "id")) { continue }
                    // One whose answer was lost seemed not to go, and is there.
                    let same = self.outgoing.iter().filter(|o| o.conversation == id && n(m, "id") > o.after && o.body == s(m, "body")).min_by_key(|o| o.failed).map(|o| o.key);
                    if let Some(key) = same { self.arrived(key, n(m, "id")) }
                }
                let mut now = list(r);
                // An answer asked for before the last ones came does not take them back.
                if let (Ok(now), Some(Ok(was))) = (&mut now, &self.messages) {
                    let last = now.last().map_or(0, |m| n(m, "id"));
                    now.extend(was.iter().filter(|m| n(m, "id") > last).cloned());
                }
                keep(&mut self.messages, now);
                // They are read now, as the server was told.
                if let Some(Ok(all)) = &mut self.conversations && let Some(c) = all.iter_mut().find(|c| n(c, "id") == id) { c["unread"] = json!(0) }
            },
            Msg::Draft(d) => if let Some(id) = self.open_chat { self.drafts.insert(id, d.chars().take(1000).collect()); },
            Msg::Send => {
                let Some(id) = self.open_chat else { return Task::none() };
                let body = self.drafts.get(&id).map(|d| d.trim().to_string()).unwrap_or_default();
                if body.is_empty() { return Task::none() }
                self.drafts.remove(&id);
                let after = self.messages.as_ref().and_then(|m| m.as_ref().ok()).and_then(|m| m.last()).map_or(0, |m| n(m, "id"));
                let key = qbix_core::store::now_ms() + self.outgoing.len() as u64;
                self.outgoing.push(Outgoing { key, conversation: id, body, after, going: false, failed: false });
                return self.send(ctx, id);
            }
            Msg::Again(key) => if let Some(o) = self.outgoing.iter_mut().find(|o| o.key == key && o.failed) {
                o.failed = false;
                let id = o.conversation;
                return self.send(ctx, id);
            },
            Msg::Sent(id, key, r) => {
                let sent = self.outgoing.iter_mut().find(|o| o.key == key);
                match (sent, r) {
                    (Some(o), Err(_)) => (o.going, o.failed) = (false, true),
                    (Some(_), Ok(m)) => {
                        self.arrived(key, n(&m, "id"));
                        if self.open_chat == Some(id) && let Some(Ok(all)) = &mut self.messages { all.push(m) }
                    }
                    // The list brought it before its answer.
                    (None, _) => {}
                }
                return self.send(ctx, id);
            }
            Msg::Search(q) => {
                self.query = q;
                let q = self.query.trim().to_string();
                if q.len() >= 2 {
                    let (api, asked) = (ctx.api(), encode(&q));
                    return Task::perform(spawn(move || api.get::<Value>(&format!("social/users?q={asked}"))), move |r| Msg::Found(q.clone(), r));
                }
                self.found = None;
            }
            // An answer to what was typed before is late.
            Msg::Found(q, r) => if self.query.trim() == q { self.found = Some(list(r).map_err(|e| e.message())) },
            Msg::AddFriend(name) => {
                self.asked.insert(name.clone());
                return call(ctx, "POST", "social/friends".into(), json!({ "username": name }));
            }
            Msg::Accept(id) => {
                self.asked.insert(id.clone());
                return call(ctx, "POST", format!("social/friends/{id}/accept"), json!({}));
            }
            Msg::Remove(id) | Msg::Unfriend(id) => {
                self.asked.insert(id.clone());
                return call(ctx, "DELETE", format!("social/friends/{id}"), json!({}));
            }
            Msg::Done(r) => {
                if r.is_err() { self.asked.clear() }
                match r {
                    Ok(_) => ctx.toast(t("Done")),
                    Err(e) => ctx.toast(e.message()),
                }
                return self.enter(ctx);
            }
            Msg::Group(id) => {
                if !matches!(&self.side, Some(Side::Group(was, _)) if *was == id) { self.side = Some(Side::Group(id, None)) }
                self.open = true;
                return self.load_group(ctx, id);
            }
            Msg::GroupLoaded(of, r) => if let Some(Side::Group(id, group)) = &mut self.side && of == *id { keep(group, r) },
            Msg::Join(id) => return call(ctx, "POST", format!("social/groups/{id}/join"), json!({})),
            Msg::Naming(on) => {
                (self.naming, self.query, self.found) = (on, String::new(), None);
                self.write.set(on);
            }
            Msg::Finding => {
                self.naming = false;
                self.write.set(true);
            }
            Msg::NewGroup(name) => self.group_name = name.chars().take(40).collect(),
            Msg::CreateGroup => {
                let name = self.group_name.trim().to_string();
                if name.len() < 2 { return Task::none() }
                self.group_name.clear();
                self.naming = false;
                return call(ctx, "POST", "social/groups".into(), json!({ "name": name, "description": "" }));
            }
            Msg::Coaches(r) => keep(&mut self.coaches, list(r)),
            Msg::Bookings(r) => keep(&mut self.bookings, list(r)),
            Msg::Coach(id) => {
                self.side = Some(Side::Coach(id.clone(), None));
                self.open = true;
                let api = ctx.api();
                let path = format!("coaching/coaches/{id}/slots");
                return Task::perform(spawn(move || api.get::<Value>(&path)), move |r| Msg::Slots(id, r));
            }
            Msg::Slots(of, r) => if let Some(Side::Coach(id, slots)) = &mut self.side && of == *id { *slots = Some(r.map_err(|e| e.message())) },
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

    /// Escape, or Android's back: the drawer, else the conversation a phone shows alone, else what the field was used for.
    pub fn escape(&mut self, ctx: &Ctx) {
        if self.open { self.open = false } else if ctx.phone && self.open_chat.is_some() && Self::tab(ctx) == Tab::People { self.open_chat = None } else { (self.naming, self.query, self.found) = (false, String::new(), None) }
    }

    /// Whether the field is on the dock: a phone's, but where its page is not the only one.
    fn docked(ctx: &Ctx) -> bool { ctx.phone && !coaching_shown(ctx) }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let tab = Self::tab(ctx);
        let mut view = View::new(t("Social"), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            if !ctx.store.signed_in() { return kit::middle(ui, "no-account", |ui| kit::empty(ui, t("Friends, groups and messages need an account"), t("Sign in from the profile to talk with other cubers, join groups and find a coach."))) }
            let mut show = |ui: &mut Ui| match tab {
                Tab::People => self.people_view(ui, ctx, out),
                Tab::Coaching => self.coaching_view(ui, ctx, out),
            };
            // On a phone the two are one page, its title staying.
            if ctx.phone { swap::swap(ui, "social", tab == Tab::Coaching, Some(vec2(if tab == Tab::Coaching { 1.0 } else { -1.0 }, 0.0)), show) } else { show(ui) }
        });
        if ctx.store.signed_in() && tab == Tab::People && let Some(id) = self.open_chat.filter(|_| ctx.phone) {
            // A phone has a conversation in the whole page, a step deeper than the people; what is written is on its dock.
            view.depth = 1;
            view.title = self.name_of(id);
            let name = view.title.clone();
            view.lead = Some(piece(move |ui: &mut Ui, out: &mut Vec<Msg>| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // The arrow itself on the page's margin.
                ui.add_space(-11.0);
                if press(Look::Ghost, vec![Bit::Icon(icon::BACK, 18.0, ink3())]).width(W::Fixed(40.0)).padding(0.0, 0.0).show(ui).clicked() { out.push(Msg::Close) }
                let (room, _) = ui.allocate_exact_size(vec2(ui.available_width() - 50.0, 40.0), egui::Sense::hover());
                let g = crate::press::galley1(ui, name, 24.0, 600, ink(), room.width());
                ui.painter().galley(pos2(room.left(), room.center().y - g.size().y / 2.0), g, egui::Color32::WHITE);
                self.about(ui, id, out);
            }));
            if self.writable(id) { view.tools.push(piece(move |ui: &mut Ui, out: &mut Vec<Msg>| {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), egui::Sense::hover());
                kit::place(ui, r.shrink2(vec2(0.0, 2.0)), Align::Min, |ui| message_field(ui, self.drafts.get(&id).cloned().unwrap_or_default(), Msg::Draft, Msg::Send, out));
            })) }
        } else {
            if coaching_shown(ctx) {
                let both = [(Tab::People, "Friends"), (Tab::Coaching, "Coaching")].into_iter().map(|(k, name)| (t(name), Msg::Tab(k), k == tab)).collect();
                if ctx.phone { view.panes = both } else { view.tabs = both }
            }
            if ctx.store.signed_in() && Self::docked(ctx) { view.tools.push(piece(move |ui: &mut Ui, out: &mut Vec<Msg>| self.seek(ui, out))) }
        }
        // The sheet a conversation was opened from goes away over it.
        if let Some(side) = &self.side {
            let (title, key) = match side {
                Side::Group(id, Some(Ok(v))) => (s(v, "name"), format!("group:{id}")),
                // Its name is known before what it holds.
                Side::Group(id, _) => (self.me.as_ref().and_then(|m| m.as_ref().ok()).and_then(|m| m["groups"].as_array()?.iter().find(|g| n(g, "id") == *id)).map_or_else(|| t("Group"), |g| s(g, "name")), format!("group:{id}")),
                Side::Coach(id, _) => (self.coach(id).map_or_else(|| t("Coach"), |c| s(c, "username")), format!("coach:{id}")),
            };
            let body = piece(move |ui: &mut Ui, out: &mut Vec<Msg>| match side {
                Side::Group(id, group) => swap::fold(ui, ("group", *id), shown(group), |ui| match group {
                    None => swap::waiting(ui, t("Loading…")),
                    Some(Err(e)) => failed(ui, "group-error", t("Group"), e, Msg::Group(*id), out),
                    Some(Ok(v)) => self.group_view(ui, v, &self.account, out),
                }),
                Side::Coach(id, slots) => self.coach_view(ui, id, self.coach(id), slots.as_ref(), out),
            });
            view.drawer = Some(Drawer { wide: false, open: self.open, key, title, sub: None, back: None, from: None, close: Msg::Drawer(false), body });
        }
        view
    }

    fn coach(&self, id: &str) -> Option<&Value> { self.coaches.as_ref().and_then(|c| c.as_ref().ok()).and_then(|c| c.iter().find(|x| s(x, "id") == id)) }

    fn conversation(&self, id: i64) -> Option<&Value> { self.conversations.as_ref().and_then(|c| c.as_ref().ok()).and_then(|c| c.iter().find(|x| n(x, "id") == id)) }

    fn conversation_name(c: &Value) -> String { c["with"]["username"].as_str().or(c["group"]["name"].as_str()).unwrap_or("?").to_string() }

    /// Who a conversation is with: a new one is not in the list yet, its messages say it.
    fn name_of(&self, id: i64) -> String { self.conversation(id).map(Self::conversation_name).unwrap_or_default() }

    fn writable(&self, id: i64) -> bool { self.conversation(id).is_none_or(|c| c["open"].as_bool() != Some(false)) }

    /// What there is to do with who a conversation is with: a group has more than its talk, a friend can be left.
    fn about(&self, ui: &mut Ui, id: i64, out: &mut Vec<Msg>) {
        let Some(c) = self.conversation(id) else { return };
        let (g, tip, m) = match (c["group"]["id"].as_i64(), c["with"]["id"].as_str()) {
            (Some(group), _) => (icon::USERS, t("The group"), Msg::Group(group)),
            (_, Some(friend)) if self.writable(id) => (icon::USER_MINUS, t("Remove this friend"), Msg::Unfriend(friend.into())),
            _ => return,
        };
        if kit::hint(press(Look::Soft, vec![Bit::Icon(g, 18.0, ink2())]).width(W::Fixed(44.0)).height(44.0).padding(0.0, 0.0).id("about").show(ui), tip).clicked() { out.push(m) }
    }

    /// The field: a cuber to find, or the name of a new group and what makes it.
    fn seek(&self, ui: &mut Ui, out: &mut Vec<Msg>) {
        const SIDE: f32 = 44.0;
        let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), SIDE), egui::Sense::hover());
        let (away, ready) = (self.naming || !self.query.is_empty(), self.group_name.trim().chars().count() >= 2);
        let leave = Rect::from_min_size(room.min, vec2(SIDE, SIDE));
        let make = Rect::from_min_max(pos2(room.right() - crate::press::width(ui, &t("Create"), 14.0, 600) - 36.0, room.top()), room.max);
        let at = Rect::from_min_max(pos2(if away { leave.right() + 8.0 } else { room.left() }, room.top() + 2.0), pos2(if self.naming { make.left() - 8.0 } else { room.right() }, room.bottom() - 2.0));
        let mut text = if self.naming { self.group_name.clone() } else { self.query.clone() };
        let (g, what) = if self.naming { (icon::USERS, t("The group's name")) } else { (icon::SEARCH, t("Find a cuber by username")) };
        // Drawn before what comes beside it, it is the same field all along: the keyboard stays.
        let r = kit::place(ui, at, Align::Min, |ui| kit::icon_field(ui, g, &what, &mut text)).0;
        if self.write.take() { r.request_focus() }
        if r.changed() { out.push(if self.naming { Msg::NewGroup(text) } else { Msg::Search(text) }) }
        if self.naming && ready && r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { out.push(Msg::CreateGroup) }
        if away && press(Look::Soft, vec![Bit::Icon(icon::CLOSE, 17.0, ink2())]).padding(0.0, 0.0).id("seek-away").show_at(ui, leave).clicked() { out.push(Msg::Naming(false)) }
        if self.naming && kit::button(Look::Primary, None, t("Create"), false).enabled(ready).id("seek-create").show_at(ui, make).clicked() { out.push(Msg::CreateGroup) }
    }

    /// Whether the account knows no one yet, and no one it.
    fn alone(&self) -> bool { matches!(&self.me, Some(Ok(me)) if ["friends", "incoming", "outgoing", "groups", "invitations"].iter().all(|k| me[*k].as_array().is_none_or(Vec::is_empty))) }

    fn people_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        if ctx.phone {
            match self.open_chat {
                Some(id) => self.thread(ui, ctx, id, out),
                None => self.people(ui, ctx, out),
            }
            return;
        }
        // The people, then the conversation in all the room they leave.
        let room = kit::rest(ui);
        let list = (room.width() * 0.3).clamp(290.0, 460.0);
        let top = room.top() + 10.0;
        if self.alone() && self.open_chat.is_none() { return kit::place(ui, room.with_min_y(top), Align::Min, |ui| self.people(ui, ctx, out)).0 }
        kit::place(ui, Rect::from_min_max(pos2(room.left(), top), pos2(room.left() + list, room.bottom())), Align::Min, |ui| self.people(ui, ctx, out));
        kit::place(ui, Rect::from_min_max(pos2(room.left() + list + 40.0, top), room.max), Align::Min, |ui| match self.open_chat {
            // Nothing to choose from until they are there.
            None => kit::middle(ui, "no-thread", |ui| {
                let there = self.conversations.as_ref().is_some_and(|c| c.as_ref().is_ok_and(|c| !c.is_empty())) as u8 as f32;
                ui.multiply_opacity(kit::glide(ui.ctx(), egui::Id::unique("no-thread"), there, Some(there), Spring::smooth).clamp(0.0, 1.0));
                kit::empty(ui, t("Choose a conversation"), t("Your messages with friends and groups."))
            }),
            Some(id) => self.thread(ui, ctx, id, out),
        });
    }

    /// Everyone there is: who waits for an answer, the groups, the friends; or who was looked for, in their place.
    fn people(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let looking = !self.naming && self.query.trim().chars().count() >= 2;
        // A conversation is part of who it is with: they come together.
        let there = if matches!(self.conversations, None) { 0 } else { shown(&self.me) };
        let alone = self.alone();
        if !Self::docked(ctx) {
            ui.allocate_ui(vec2(ui.available_width().min(460.0), 44.0), |ui| self.seek(ui, out));
            ui.add_space(12.0);
        }
        swap::fold(ui, "people", (there, looking, alone), |ui| match &self.me {
            _ if there == 0 => kit::middle(ui, "me", |ui| swap::waiting(ui, t("Loading…"))),
            Some(Err(e)) => failed(ui, "me-error", t("Social"), e, Msg::Tab(Tab::People), out),
            Some(Ok(me)) if looking => self.found_view(ui, me, out),
            Some(Ok(_)) if alone => self.nobody(ui, out),
            Some(Ok(me)) => self.everyone(ui, me, out),
            None => {}
        });
    }

    /// No one yet: the two ways to begin, in all the room.
    fn nobody(&self, ui: &mut Ui, out: &mut Vec<Msg>) {
        let room = kit::rest(ui);
        let (gap, foot, wide) = (8.0, if kit::phone() { crate::block::float() } else { 12.0 }, room.width() > 640.0);
        // One over the other on a phone, against its dock; side by side where there is room.
        let size = if wide { vec2((room.width() - gap) / 2.0, (room.height() - foot).min(420.0)) } else { vec2(room.width(), ((room.height() - foot - gap) / 2.0).min(360.0)) };
        let top = if wide { room.top() } else { room.bottom() - foot - 2.0 * size.y - gap };
        let tall = size.y;
        for (i, (name, m)) in [(t("New group"), Msg::Naming(true)), (t("Add a friend"), Msg::Finding)].into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(room.left(), top) + if wide { vec2(i as f32 * (size.x + gap), 0.0) } else { vec2(0.0, i as f32 * (size.y + gap)) }, size);
            if kit::plot(ui, r, ("nobody", i), &name).clicked() { out.push(m) }
            let (p, at, d) = (ui.painter(), pos2(r.center().x, r.center().y - 16.0), (tall * 0.26).clamp(34.0, 64.0));
            // A group is several, a friend is one and oneself; the last place is free.
            let n = if i == 0 { 4 } else { 2 };
            for j in 0..n {
                let x = at.x + (j as f32 - (n - 1) as f32 / 2.0) * d * 0.78;
                p.circle_filled(pos2(x, at.y), d / 2.0 + 3.0, sunken());
                if j + 1 == n {
                    p.circle_filled(pos2(x, at.y), d / 2.0, acc());
                    kit::icon_at(p, pos2(x, at.y), icon::PLUS, d * 0.42, on_acc());
                } else {
                    p.circle_filled(pos2(x, at.y), d / 2.0, mix(sunken(), hue(j + i * 3), 0.3));
                    kit::icon_at(p, pos2(x, at.y), icon::USER, d * 0.42, mix(hue(j + i * 3), ink(), 0.2));
                }
            }
            crate::press::label_at(p, pos2(r.center().x, at.y + d / 2.0 + 18.0), egui::Align2::CENTER_TOP, &name, 17.0, 600, ink());
        }
    }

    /// Who waits for an answer, the groups, the friends.
    fn everyone(&self, ui: &mut Ui, me: &Value, out: &mut Vec<Msg>) {
        let chats: &[Value] = self.conversations.as_ref().and_then(|c| c.as_ref().ok()).map_or(&[], |c| c);
        let of = |k: &str| me[k].as_array().cloned().unwrap_or_default();
        whole_scroll(ui, "people", |ui| {
            ui.spacing_mut().item_spacing.y = 24.0;
            // Each answered where it is asked.
            let (asking, invited) = (of("incoming"), of("invitations"));
            let keys: Vec<String> = asking.iter().map(|p| s(p, "id")).chain(invited.iter().map(|g| format!("group:{}", n(g, "id")))).collect();
            swap::fold(ui, "asking", keys.is_empty(), |ui| if !keys.is_empty() {
                lines(ui, "asking", 6.0, &keys, |ui, i| {
                    let group = i.checked_sub(asking.len()).map(|i| &invited[i]);
                    let name = group.map_or_else(|| s(&asking[i], "username"), |g| s(g, "name"));
                    let (said, yes) = match group { Some(g) => (tf("invited by {0}", &[&s(g, "invitedBy")]), t("Join")), None => (t("Wants to be your friend"), t("Accept")) };
                    let (who, round, free, mut answer) = (name.clone(), if group.is_some() { 14.0 } else { 22.0 }, !self.asked.contains(&keys[i]), None);
                    kit::line(name).lead(move |ui| { kit::tile(ui, 44.0, round, Color::TRANSPARENT, |p, r| kit::seal(p, r, round, &who)); }).sub(said).right(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if kit::hint(press(Look::Soft, vec![Bit::Icon(icon::CLOSE, 17.0, ink2())]).width(W::Fixed(44.0)).height(44.0).padding(0.0, 0.0).enabled(free).show(ui), t("Decline")).clicked() { answer = Some(false) }
                        if kit::button(Look::Primary, None, yes, false).height(44.0).enabled(free).show(ui).clicked() { answer = Some(true) }
                    }).show(ui);
                    out.extend(answer.map(|yes| match (group, yes) {
                        (Some(g), true) => Msg::Join(n(g, "id")),
                        (Some(g), false) => Msg::Leave(n(g, "id")),
                        (None, true) => Msg::Accept(keys[i].clone()),
                        (None, false) => Msg::Remove(keys[i].clone()),
                    }));
                });
            });
            let groups = of("groups");
            kit::sec(ui, t("Groups"), None, |ui| swap::fold(ui, "groups", groups.len(), |ui| self.groups(ui, &groups, chats, out)));
            // The last one talked with first; then who was never written to, by name.
            let chat = |id: &str| chats.iter().find(|c| c["with"]["id"] == id);
            let at = |c: Option<&Value>| c.filter(|c| !c["lastMessage"].is_null()).map_or(0, |c| n(c, "updatedAt"));
            let mut friends: Vec<(String, String, Option<&Value>, bool)> = of("friends").iter().map(|f| (s(f, "id"), s(f, "username"), chat(&s(f, "id")), true)).collect();
            friends.sort_by_key(|f| (std::cmp::Reverse(at(f.2)), f.1.to_lowercase()));
            // What was said with one who is a friend no more is still there to read.
            friends.extend(chats.iter().filter(|c| c["open"] == false && !c["lastMessage"].is_null()).map(|c| (s(&c["with"], "id"), Self::conversation_name(c), Some(c), false)));
            let sent = of("outgoing");
            let ids: Vec<String> = friends.iter().map(|f| f.0.clone()).chain(sent.iter().map(|p| s(p, "id"))).collect();
            kit::sec(ui, t("Friends"), None, |ui| swap::fold(ui, "friend-rows", ids.is_empty(), |ui| {
                if ids.is_empty() {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), egui::Sense::hover());
                    if open_place(ui, r, icon::USER_PLUS, &t("Add a friend")) { out.push(Msg::Finding) }
                    return;
                }
                lines(ui, "friends", 6.0, &ids, |ui, i| {
                    let Some((id, name, c, still)) = friends.get(i) else { return Self::person(ui, &sent[i - friends.len()], Some(t("Request sent · waiting")), |_| {}) };
                    let (who, unread, last) = (name.clone(), c.map_or(0, |c| n(c, "unread")), at(*c));
                    let mut line = kit::line(name.clone()).lead(move |ui| { kit::avatar(ui, &who, 44.0); }).plain();
                    if let Some(said) = if *still { c.and_then(last_said) } else { Some(t("You are no longer friends")) } { line = line.sub(said) }
                    if unread > 0 { line = line.right(move |ui| count(ui, unread)) } else if c.is_some_and(|c| self.open_chat == Some(n(c, "id"))) { line = line.right(|ui| { kit::icon_label(ui, icon::CHECK, 14.0, ink3()); }) } else if last > 0 { line = line.value(date::ago(last)) }
                    if line.show(ui) { out.push(c.map_or_else(|| Msg::Chat(id.clone()), |c| Msg::Open(n(c, "id")))) }
                });
            }));
        });
    }

    /// The groups, two by two: each what was last said there, how much of it was not read. The place after them is for a
    /// new one.
    fn groups(&self, ui: &mut Ui, groups: &[Value], chats: &[Value], out: &mut Vec<Msg>) {
        const GAP: f32 = 8.0;
        const TALL: f32 = 116.0;
        // Alone on its line, the free place is a line.
        let free = if groups.len() % 2 == 0 { 64.0 } else { 0.0 };
        let whole = groups.len().div_ceil(2) as f32 * (TALL + GAP) + free - if free > 0.0 { 0.0 } else { GAP };
        let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), whole), egui::Sense::hover());
        let w = (room.width() - GAP) / 2.0;
        let place = |i: usize| Rect::from_min_size(room.min + vec2((w + GAP) * (i % 2) as f32, (TALL + GAP) * (i / 2) as f32), vec2(w, TALL));
        for (i, g) in groups.iter().enumerate() {
            let (r, name) = (place(i), s(g, "name"));
            if !ui.is_rect_visible(r) { continue }
            let c = chats.iter().find(|c| c["group"]["id"] == g["id"]);
            if kit::plot(ui, r, ("group", n(g, "id")), &name).clicked() { out.push(c.map_or_else(|| Msg::Group(n(g, "id")), |c| Msg::Open(n(c, "id")))) }
            let p = ui.painter();
            kit::seal(p, Rect::from_min_size(r.min + vec2(14.0, 14.0), vec2(40.0, 40.0)), 13.0, &name);
            let unread = c.map_or(0, |c| n(c, "unread"));
            let end = pos2(r.right() - 16.0, r.top() + 34.0);
            if unread > 0 { count_at(ui, end, unread) } else {
                let at = crate::press::label_at(p, end, egui::Align2::RIGHT_CENTER, n(g, "members").to_string(), 13.0, 600, ink3());
                kit::icon_at(p, pos2(at.left() - 11.0, end.y), icon::USERS, 13.0, ink3());
            }
            let cut = r.width() - 32.0;
            let title = crate::press::galley1(ui, name, 15.0, 600, ink(), cut);
            p.galley(pos2(r.left() + 16.0, r.bottom() - 52.0), title, egui::Color32::WHITE);
            let said = c.and_then(last_said).unwrap_or_else(|| qbix_core::i18n::plural(n(g, "members") as usize, "{0} member", "{0} members"));
            let said = crate::press::galley1(ui, said, 13.0, if unread > 0 { 500 } else { 400 }, if unread > 0 { ink() } else { ink3() }, cut);
            p.galley(pos2(r.left() + 16.0, r.bottom() - 31.0), said, egui::Color32::WHITE);
        }
        let r = if free > 0.0 { Rect::from_min_max(pos2(room.left(), room.bottom() - free), room.max) } else { place(groups.len()) };
        if open_place(ui, r, icon::PLUS, &t("New group")) { out.push(Msg::Naming(true)) }
    }

    /// A conversation: its messages, what is written under them.
    fn thread(&self, ui: &mut Ui, ctx: &Ctx, id: i64, out: &mut Vec<Msg>) {
        let me = ctx.store.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        let writable = self.writable(id);
        ui.spacing_mut().item_spacing.y = 12.0;
        if !ctx.phone {
            let (name, k) = swap::said(ui, "thread-name", self.name_of(id));
            egui::Sides::new().show(ui, |ui| tx1(ui, name, 20.0, 600, fade(ink(), k)), |ui| self.about(ui, id, out));
        }
        kit::with_foot(
            ui,
            "thread-input",
            12.0,
            out,
            |ui, out| {
                // A phone's is on its dock.
                if writable && ctx.phone { return }
                if writable { message_field(ui, self.drafts.get(&id).cloned().unwrap_or_default(), Msg::Draft, Msg::Send, out) } else { kit::small(ui, t("You are no longer friends: this conversation is closed.")); }
                // Clear of the colour under it.
                ui.add_space(if ctx.phone { 2.0 } else { 10.0 });
            },
            |ui, out| swap::fold(ui, "thread", (id, shown(&self.messages)), |ui| match &self.messages {
                None => kit::middle(ui, "thread-loading", |ui| swap::waiting(ui, t("Loading…"))),
                Some(Err(e)) => failed(ui, "thread-error", t("Messages"), e, Msg::Open(id), out),
                Some(Ok(msgs)) => kit::scroll_of(ui, &format!("thread:{id}"), true, |ui| {
                    egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), ..Margin::ZERO }).show(ui, |ui| {
                        let sending: Vec<&Outgoing> = self.outgoing.iter().filter(|o| o.conversation == id).collect();
                        let keys: Vec<u64> = msgs.iter().map(|m| n(m, "id")).map(|i| self.keys.get(&i).copied().unwrap_or(i as u64)).chain(sending.iter().map(|o| o.key)).collect();
                        let wide = if ctx.phone { ui.available_width() * 0.76 } else { (ui.available_width() * 0.62).min(620.0) };
                        lines(ui, ("messages", id), 6.0, &keys, |ui, i| {
                            let Some(m) = msgs.get(i) else {
                                let o = sending[i - msgs.len()];
                                if bubble(ui, keys[i], true, wide, Some(if o.failed { t("Not sent · press to try again") } else { t("Sending…") }), o.body.clone(), o.failed) { out.push(Msg::Again(o.key)) }
                                return;
                            };
                            let mine = s(m, "senderId") == me;
                            let body = if m.get("match").is_some_and(|x| !x.is_null()) { tf("A battle: {0}", &[&crate::challenges::label_of(&s(&m["match"], "event"))]) } else if m.get("tournament").is_some_and(|x| !x.is_null()) { tf("Tournament: {0}", &[&s(&m["tournament"], "name")]) } else { s(m, "body") };
                            let head = if mine { date::ago(n(m, "createdAt")) } else { format!("{} · {}", m["sender"]["username"].as_str().unwrap_or(""), date::ago(n(m, "createdAt"))) };
                            bubble(ui, keys[i], mine, wide, Some(head), body, false);
                        });
                    });
                }),
            }),
        );
    }

    fn person(ui: &mut Ui, p: &Value, sub: Option<String>, actions: impl FnOnce(&mut Ui)) {
        let name = s(p, "username");
        let who = name.clone();
        let mut l = kit::line(name).lead(move |ui| { kit::avatar(ui, &who, 44.0); }).right(actions);
        if let Some(sub) = sub { l = l.sub(sub) }
        l.show(ui);
    }

    fn found_view(&self, ui: &mut Ui, me: &Value, out: &mut Vec<Msg>) {
        let found = match &self.found {
            None => return swap::waiting(ui, t("Loading…")),
            Some(Err(e)) => return again(ui, e, Msg::Search(self.query.clone()), out),
            Some(Ok(found)) => found,
        };
        swap::fold(ui, "found", found.is_empty(), |ui| {
            if found.is_empty() { return kit::middle(ui, "no-one", |ui| kit::empty(ui, t("No one found"), t("A username begins with what you type."))) }
            let ids: Vec<String> = found.iter().map(|f| s(f, "id")).collect();
            let [friends, outgoing, incoming] = ["friends", "outgoing", "incoming"].map(|k| me[k].as_array().map_or_else(Vec::new, |l| l.iter().map(|p| s(p, "id")).collect()));
            whole_scroll(ui, "found", |ui| {
                lines(ui, "found", 6.0, &ids, |ui, i| {
                    let name = s(&found[i], "username");
                    let (friend, asked) = (friends.contains(&ids[i]), outgoing.contains(&ids[i]) || self.asked.contains(&name));
                    if friend {
                        let who = name.clone();
                        if kit::line(name).lead(move |ui| { kit::avatar(ui, &who, 44.0); }).sub(t("Friend")).right(|ui| { kit::icon_label(ui, icon::CHAT, 18.0, ink3()); }).plain().show(ui) { out.push(Msg::Chat(ids[i].clone())) }
                        return;
                    }
                    let (asks, mut pressed) = (incoming.contains(&ids[i]), false);
                    Self::person(ui, &found[i], None, |ui| {
                        if asked { kit::small(ui, t("Request sent")); } else { pressed = kit::button(Look::Primary, (!asks).then_some(icon::USER_PLUS), t(if asks { "Accept" } else { "Add" }), false).show(ui).clicked() }
                    });
                    if pressed { out.push(if asks { Msg::Accept(ids[i].clone()) } else { Msg::AddFriend(name) }) }
                });
            });
        });
    }

    fn group_view(&self, ui: &mut Ui, g: &Value, me: &str, out: &mut Vec<Msg>) {
        let id = n(g, "id");
        let admin = matches!(g["role"].as_str(), Some("owner" | "admin"));
        kit::scroll(ui, "group", |ui| {
            egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), bottom: 12, ..Margin::ZERO }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 28.0;
                let about = s(g, "description");
                if !about.is_empty() { kit::body(ui, about); }
                // Battles: challenging the group, then those waiting or being played, then those done, the latest first.
                kit::sec(ui, t("Group battle"), None, |ui| {
                    let battles: Vec<Value> = g["battles"].as_array().cloned().unwrap_or_default().into_iter().take(12).collect();
                    let keys: Vec<i64> = std::iter::once(0).chain(battles.iter().map(|b| n(b, "id"))).collect();
                    lines(ui, ("battles", id), 6.0, &keys, |ui, i| {
                        if i == 0 {
                            let mut challenge = false;
                            kit::line(t("Challenge the group")).sub(t("A battle on the timer's event")).right(|ui| challenge = kit::button(Look::Soft, None, t("Challenge"), true).show(ui).clicked()).show(ui);
                            if challenge { out.push(Msg::Battle(id)) }
                            return;
                        }
                        let b = &battles[i - 1];
                        let p = |i: usize| b["players"][i]["username"].as_str().unwrap_or("—").to_string();
                        let status = s(b, "status");
                        let mut pressed = None;
                        kit::line(format!("{} vs {}", p(0), p(1))).sub(crate::challenges::label_of(&s(b, "event"))).right(|ui| match status.as_str() {
                            // One's own, or one meant for someone else.
                            "waiting" if b["createdBy"] == me || b["players"][1]["id"].as_str().is_some_and(|x| x != me) => { kit::small(ui, t("Waiting…")); }
                            "waiting" => if kit::button(Look::Primary, None, t("Accept"), true).show(ui).clicked() { pressed = Some(Msg::AcceptBattle(keys[i])) },
                            "ready" | "live" => if kit::button(Look::Primary, None, t("Play"), true).show(ui).clicked() { pressed = Some(Msg::Play(keys[i])) },
                            "cancelled" => { kit::small(ui, t("Match cancelled")); }
                            _ => { kit::small(ui, t("Finished")); }
                        }).show(ui);
                        out.extend(pressed);
                    });
                });
                let tournaments = g["tournaments"].as_array().cloned().unwrap_or_default();
                if !tournaments.is_empty() || admin {
                    kit::sec(ui, t("Group tournament"), None, |ui| {
                        ui.spacing_mut().item_spacing.y = 12.0;
                        let ids: Vec<i64> = tournaments.iter().map(|x| n(x, "id")).collect();
                        if !ids.is_empty() {
                            lines(ui, ("group-tournaments", id), 6.0, &ids, |ui, i| {
                                let status = match tournaments[i]["status"].as_str().unwrap_or("") { "open" => t("Open for registration"), "running" => t("Running now"), "cancelled" => t("Cancelled"), _ => t("Finished") };
                                kit::line(s(&tournaments[i], "name")).sub(status).show(ui);
                            });
                        }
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
                    let ids: Vec<String> = members.iter().map(|m| s(m, "id")).collect();
                    lines(ui, ("members", id), 6.0, &ids, |ui, i| {
                        let name = s(&members[i], "username");
                        let who = name.clone();
                        kit::line(name).lead(move |ui| { kit::avatar(ui, &who, 30.0); }).value(role(&members[i])).show(ui);
                    });
                    field_row(ui, &t("Invite a cuber by username"), self.invite.clone(), (icon::PLUS, t("Invite")), self.invite.len() >= 3, Msg::Invite, Msg::SendInvite(id), out);
                });
                if g["role"].as_str() != Some("owner") && kit::button(Look::Danger, None, t("Leave the group"), true).show(ui).clicked() { out.push(Msg::Leave(id)) }
            });
        });
    }

    fn coaching_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        kit::split(
            ui,
            ctx.phone,
            "coaching",
            0.0,
            out,
            |ui, out| {
                kit::sec(ui, t("Coaches"), None, |ui| swap::fold(ui, "coaches", shown(&self.coaches), |ui| match &self.coaches {
                    None => swap::waiting(ui, t("Loading…")),
                    Some(Err(e)) => again(ui, e, Msg::Tab(Tab::Coaching), out),
                    Some(Ok(list)) => {
                        let ids: Vec<String> = list.iter().map(|c| s(c, "id")).collect();
                        lines(ui, "coaches", 6.0, &ids, |ui, i| {
                            let c = &list[i];
                            let events = c["events"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(crate::challenges::label_of).collect::<Vec<_>>().join(", ")).unwrap_or_default();
                            let (price, stars) = (format!("{:.0} €", n(c, "priceCents") as f64 / 100.0), c["rating"].as_f64());
                            let name = s(c, "username");
                            let who = name.clone();
                            let rate = move |ui: &mut Ui| {
                                tx1(ui, price, 14.0, 500, ink());
                                if let Some(stars) = stars {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    kit::icon_label(ui, icon::STAR, 13.0, ink3());
                                    tx1(ui, format!("{stars:.1}"), 14.0, 400, ink3());
                                }
                            };
                            if kit::line(name).lead(move |ui| { kit::avatar(ui, &who, 36.0); }).sub(format!("{} · {events}", s(c, "headline"))).right(rate).on(true).show(ui) { out.push(Msg::Coach(ids[i].clone())) }
                        });
                    }
                }));
            },
            |ui, out| {
                let empty = self.bookings.as_ref().is_some_and(|b| b.as_ref().is_ok_and(Vec::is_empty));
                kit::sec(ui, t("My bookings"), None, |ui| swap::fold(ui, "bookings", (shown(&self.bookings), empty), |ui| match &self.bookings {
                    None => swap::waiting(ui, t("Loading…")),
                    Some(Err(e)) => again(ui, e, Msg::Tab(Tab::Coaching), out),
                    Some(Ok(_)) if empty => { kit::small(ui, t("No session booked yet.")); }
                    Some(Ok(list)) => {
                        ui.spacing_mut().item_spacing.y = 10.0;
                        let (ids, now) = (list.iter().map(|b| s(b, "id")).collect::<Vec<_>>(), qbix_core::store::now_ms() as i64);
                        let ahead = |b: &Value| b["status"] == "booked" && n(b, "startsAt") > now;
                        lines(ui, "bookings", 6.0, &ids, |ui, i| {
                            let b = &list[i];
                            let line = kit::line(b["with"]["username"].as_str().unwrap_or("")).sub(date::with_time(n(b, "startsAt")));
                            if b["status"] != "booked" {
                                line.value(t("Cancelled")).show(ui);
                                return;
                            }
                            let mut cancel = false;
                            let line = if ahead(b) { line.right(|ui| cancel = kit::button(Look::Soft, None, t("Cancel"), true).show(ui).clicked()) } else { line.value(if n(b, "endsAt") > now { t("Running now") } else { t("Done") }) };
                            let opened = line.on(true).show(ui);
                            if cancel { out.push(Msg::Cancel(ids[i].clone())) } else if opened { out.push(Msg::Open(n(b, "conversationId"))) }
                        });
                        if list.iter().any(ahead) { kit::small(ui, t("Free cancellation up to 24 hours before the session.")); }
                    }
                }));
            },
        );
    }

    fn coach_view(&self, ui: &mut Ui, id: &str, coach: Option<&Value>, slots: Option<&Result<Value, String>>, out: &mut Vec<Msg>) {
        kit::scroll(ui, "coach", |ui| {
            egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), bottom: 12, ..Margin::ZERO }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 18.0;
                if let Some(c) = coach {
                    let mut job = egui::text::LayoutJob::simple(s(c, "bio"), egui::FontId::new(15.0, text(400)), ink().into(), ui.available_width());
                    for section in &mut job.sections { section.format.line_height = Some(15.0 * 1.5) }
                    ui.add(egui::Label::new(job).selectable(false));
                }
                let mut note = self.note.clone();
                if kit::field(ui, &t("A note for your coach"), &mut note).changed() { out.push(Msg::Note(note)) }
                swap::fold(ui, ("slots", id), slots.map(Result::is_ok), |ui| match slots {
                    None => swap::waiting(ui, t("Loading the free slots…")),
                    Some(Err(e)) => again(ui, e, Msg::Coach(id.to_string()), out),
                    Some(Ok(v)) => {
                        let slots: Vec<i64> = v["slots"].as_array().map(|a| a.iter().take(24).map(|x| n(x, "start")).collect()).unwrap_or_default();
                        kit::sec(ui, tf("Free slots · {0} minutes", &[&n(v, "sessionMinutes")]), None, |ui| lines(ui, ("slots", id), 6.0, &slots, |ui, i| {
                            let mut book = false;
                            kit::line(date::with_time(slots[i])).right(|ui| book = kit::button(Look::Primary, None, t("Book"), true).show(ui).clicked()).show(ui);
                            if book { out.push(Msg::Book(id.to_string(), slots[i])) }
                        }));
                        kit::small(ui, t("Free cancellation up to 24 hours before the session."));
                    }
                });
            });
        });
    }
}

/// What the server gave as a list.
fn list(r: Result<Value, ApiError>) -> Result<Vec<Value>, ApiError> { r.map(|v| v.as_array().cloned().unwrap_or_default()) }

/// Takes what the server answered; what is already there stays when it could not be read again.
pub fn keep<T>(kept: &mut Option<Result<T, String>>, r: Result<T, ApiError>) { if r.is_ok() || !matches!(kept, Some(Ok(_))) { *kept = Some(r.map_err(|e| e.message())) } }

/// What is shown of something asked of the server: that it is awaited, what went wrong, or it.
pub fn shown<T>(x: &Option<Result<T, String>>) -> u8 { x.as_ref().map_or(0, |r| 1 + r.is_ok() as u8) }

/// A page that could not be read: what the server said, and asking it again.
pub fn failed<M>(ui: &mut Ui, id: &str, title: String, e: &str, retry: M, out: &mut Vec<M>) {
    kit::middle(ui, id, |ui| {
        ui.spacing_mut().item_spacing.y = 14.0;
        kit::empty(ui, title, e);
        if kit::button(Look::Soft, Some(icon::REFRESH), t("Try again"), false).show(ui).clicked() { out.push(retry) }
    })
}

/// A part of a page that could not be read.
fn again(ui: &mut Ui, e: &str, retry: Msg, out: &mut Vec<Msg>) {
    kit::column(ui, 10.0, |ui| {
        kit::small(ui, e);
        if kit::button(Look::Soft, Some(icon::REFRESH), t("Try again"), true).show(ui).clicked() { out.push(retry) }
    })
}

/// A list that a phone scrolls in all its width, to right over its dock.
fn whole_scroll(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    if kit::phone() { kit::wide_scroll(ui, id, |ui| kit::inset(ui, |ui| egui::Frame::new().inner_margin(Margin { bottom: 16, ..Margin::ZERO }).show(ui, add))); } else { kit::scroll(ui, id, |ui| egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), bottom: 16, ..Margin::ZERO }).show(ui, add)); }
}

/// What was last said in a conversation, and by whom in a group.
fn last_said(c: &Value) -> Option<String> {
    let m = c["lastMessage"].as_object()?;
    let text = |k: &str| m.get(k).and_then(Value::as_str);
    let said = match text("card") { Some("tournament") => t("A tournament"), Some(_) => t("A battle"), None => text("body")?.split_whitespace().take(24).collect::<Vec<_>>().join(" ") };
    Some(match text("from") {
        _ if m.get("mine") == Some(&Value::Bool(true)) => tf("You: {0}", &[&said]),
        Some(from) if !c["group"].is_null() => tf("{0}: {1}", &[&from, &said]),
        _ => said,
    })
}

/// How many messages were not read, full of the page's colour.
fn count(ui: &mut Ui, n: i64) {
    let (r, _) = ui.allocate_exact_size(vec2(count_width(ui, n), 24.0), egui::Sense::hover());
    count_at(ui, r.right_center(), n)
}
fn count_width(ui: &Ui, n: i64) -> f32 { (crate::press::width(ui, &n.to_string(), 13.0, 700) + 14.0).max(24.0) }
fn count_at(ui: &Ui, end: egui::Pos2, n: i64) {
    let r = Rect::from_min_size(end - vec2(count_width(ui, n), 12.0), vec2(count_width(ui, n), 24.0));
    crate::surface::fill(ui.painter(), r, 12.0, acc());
    crate::press::label_at(ui.painter(), r.center(), egui::Align2::CENTER_CENTER, n.to_string(), 13.0, 700, on_acc());
}

/// A place left for something new: outlined, its sign and its name. True when pressed.
fn open_place(ui: &Ui, r: Rect, g: char, name: &str) -> bool {
    let response = ui.interact(r, egui::Id::unique(("open-place", name)), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let (h, down) = crate::press::springs(ui, response.id, response.hovered() && !crate::system::android(), response.is_pointer_button_down_on());
    let (p, round) = (ui.painter(), crate::shape::round(r.height().min(r.width())).min(28.0));
    crate::surface::fill(p, r, round, fade(track(), h.max(down) * 0.8));
    p.rect_stroke(r.shrink(0.75), crate::surface::radius(round), egui::Stroke::new(1.5, line2()), egui::StrokeKind::Inside);
    if r.height() > 90.0 {
        kit::icon_at(p, pos2(r.center().x, r.center().y - 12.0), g, 24.0, ink2());
        crate::press::label_at(p, pos2(r.center().x, r.center().y + 20.0), egui::Align2::CENTER_CENTER, name, 14.0, 600, ink2());
    } else {
        let at = crate::press::label_at(p, r.center() + vec2(13.0, 0.0), egui::Align2::CENTER_CENTER, name, 15.0, 600, ink2());
        kit::icon_at(p, pos2(at.left() - 16.0, r.center().y), g, 18.0, ink2());
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn role(x: &Value) -> String { match x["role"].as_str() { Some("owner") => t("Owner"), Some("admin") => t("Admin"), _ => t("Member") } }

/// What someone said, on the colour when it is one's own; true if one that did not go was pressed, to send it again.
pub fn bubble(ui: &mut Ui, key: u64, mine: bool, wide: f32, head: Option<String>, body: String, lost: bool) -> bool {
    let k = kit::glide(ui.ctx(), egui::Id::unique(("lost", key)), 0.0, Some(lost as u8 as f32), Spring::smooth).clamp(0.0, 1.0);
    let fg = if mine { mix(on_acc(), ink(), k) } else { ink() };
    // As wide as its words, against its side.
    let body = crate::press::galley(ui, body, 15.0, 400, fg, wide - 24.0);
    let head = head.map(|h| crate::press::galley(ui, h, 11.0, 400, fade(fg, 0.7), wide - 24.0));
    let (w, over) = head.as_ref().map_or((0.0, 0.0), |h| (h.size().x, h.size().y + 1.0));
    let size = vec2(w.max(body.size().x) + 24.0, over + body.size().y + 16.0);
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), egui::Sense::hover());
    let rect = Rect::from_min_size(pos2(if mine { line.right() - size.x } else { line.left() }, line.top()), size);
    ui.painter().rect_filled(rect, 20.0, if mine { mix(acc(), bad_soft2(), k) } else { track() });
    let at = rect.min + vec2(12.0, 8.0);
    if let Some(head) = head { ui.painter().galley(at, head, egui::Color32::WHITE); }
    ui.painter().galley(at + vec2(0.0, over), body, egui::Color32::WHITE);
    lost && ui.interact(rect, egui::Id::unique(("again", key)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Where a message is written, and what sends it (Enter does too).
pub fn message_field<M>(ui: &mut Ui, text: String, edit: fn(String) -> M, send: M, out: &mut Vec<M>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let mut text = text;
        let w = ui.available_width() - 52.0;
        let r = ui.allocate_ui(vec2(w, 40.0), |ui| kit::field(ui, &t("Message"), &mut text)).inner;
        if r.changed() { out.push(edit(text)) }
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        // The next one is written where this one was.
        if enter { r.request_focus() }
        if press(Look::Primary, vec![Bit::Icon(icon::SEND, 15.0, on_acc())]).width(W::Fixed(44.0)).padding(0.0, 0.0).show(ui).clicked() || enter { out.push(send) }
    });
}

/// A field and the button that does what it is for (Enter does too), under it where they do not fit side by side.
#[allow(clippy::too_many_arguments)]
fn field_row(ui: &mut Ui, placeholder: &str, value: String, button: (char, String), ready: bool, edit: fn(String) -> Msg, done: Msg, out: &mut Vec<Msg>) {
    let wide = |ui: &Ui, s: &str, size: f32, w: u16| crate::press::galley(ui, s.to_string(), size, w, ink(), f32::INFINITY).size().x;
    let left = ui.available_width() - wide(ui, &button.1, 14.0, 600) - 32.0 - 22.0 - 8.0;
    let beside = left >= wide(ui, placeholder, 15.0, 400) + 26.0;
    let row = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        let mut text = value;
        let r = ui.allocate_ui(vec2(if beside { left } else { ui.available_width() }, 40.0), |ui| kit::field(ui, placeholder, &mut text)).inner;
        if r.changed() { out.push(edit(text)) }
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && ready { out.push(done.clone()) }
        let b = kit::button(Look::Soft, Some(button.0), button.1, false).enabled(ready);
        if if beside { b } else { b.width(W::Fill) }.show(ui).clicked() { out.push(done) }
    };
    if beside { ui.horizontal(|ui| row(ui)); } else { ui.vertical(|ui| row(ui)); }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_in(id: &str) -> Ctx {
        let mut ctx = Ctx::new(qbix_core::store::Store::memory());
        ctx.store.settings.server = "http://127.0.0.1:9".into();
        ctx.store.settings.set_pref("social.tab", "people");
        ctx.store.user = Some(serde_json::from_value(json!({ "id": id, "username": id })).unwrap());
        ctx.store.token = Some("t".into());
        ctx
    }

    fn message(id: i64, who: &str, body: &str) -> Value { json!({ "id": id, "senderId": who, "body": body, "createdAt": 0 }) }

    /// A page with conversation 7 open and `messages` in it.
    fn talking(ctx: &mut Ctx, messages: Vec<Value>) -> Page {
        let mut p = Page::new();
        let _ = p.enter(ctx);
        p.conversations = Some(Ok(vec![json!({ "id": 7, "unread": 1 })]));
        p.open_chat = Some(7);
        let _ = p.update(Msg::Messages(7, Ok(json!(messages))), ctx);
        p
    }

    fn write(p: &mut Page, ctx: &mut Ctx, body: &str) -> usize {
        let _ = p.update(Msg::Draft(body.into()), ctx);
        p.update(Msg::Send, ctx).0.len()
    }

    fn said(p: &Page) -> Vec<i64> { p.messages.as_ref().unwrap().as_ref().unwrap().iter().map(|m| n(m, "id")).collect() }

    #[test]
    fn messages_go_one_after_the_other() {
        let mut ctx = signed_in("me");
        let mut p = talking(&mut ctx, vec![]);
        assert_eq!((write(&mut p, &mut ctx, "first"), write(&mut p, &mut ctx, "second")), (1, 0));
        let keys: Vec<u64> = p.outgoing.iter().map(|o| o.key).collect();
        assert_eq!(p.update(Msg::Sent(7, keys[0], Ok(message(1, "me", "first"))), &mut ctx).0.len(), 1, "the second one's turn");
        assert!(p.update(Msg::Sent(7, keys[1], Err(ApiError::Network(String::new()))), &mut ctx).0.is_empty());
        assert!(p.outgoing[0].failed && !p.outgoing[0].going);
        assert_eq!(p.update(Msg::Again(keys[1]), &mut ctx).0.len(), 1);
    }

    #[test]
    fn a_message_whose_answer_was_lost_is_shown_once() {
        let mut ctx = signed_in("me");
        let mut p = talking(&mut ctx, vec![message(1, "you", "hello")]);
        for _ in 0..2 { write(&mut p, &mut ctx, "ok"); }
        let keys: Vec<u64> = p.outgoing.iter().map(|o| o.key).collect();
        let _ = p.update(Msg::Sent(7, keys[0], Err(ApiError::Network(String::new()))), &mut ctx);
        // One there: the one on its way. Both there: the one that seemed lost too.
        let _ = p.update(Msg::Messages(7, Ok(json!([message(1, "you", "hello"), message(2, "me", "ok")]))), &mut ctx);
        assert_eq!(p.outgoing.iter().map(|o| o.key).collect::<Vec<_>>(), [keys[0]]);
        let _ = p.update(Msg::Messages(7, Ok(json!([message(1, "you", "hello"), message(2, "me", "ok"), message(3, "me", "ok")]))), &mut ctx);
        assert!(p.outgoing.is_empty());
    }

    #[test]
    fn an_older_list_does_not_take_a_message_back() {
        let mut ctx = signed_in("me");
        let mut p = talking(&mut ctx, vec![message(1, "you", "a"), message(2, "you", "b")]);
        let _ = p.update(Msg::Messages(7, Ok(json!([message(1, "you", "a")]))), &mut ctx);
        assert_eq!(said(&p), [1, 2]);
    }

    #[test]
    fn another_account_finds_nothing_of_the_one_before() {
        let mut ctx = signed_in("me");
        let mut p = talking(&mut ctx, vec![message(1, "you", "between us")]);
        let _ = p.update(Msg::Draft("not sent yet".into()), &mut ctx);
        let _ = p.enter(&ctx);
        assert!(p.messages.is_some() && !p.drafts.is_empty(), "the same one keeps it all");
        ctx.store.user = Some(serde_json::from_value(json!({ "id": "other", "username": "other" })).unwrap());
        let _ = p.enter(&ctx);
        assert!(p.messages.is_none() && p.conversations.is_none() && p.drafts.is_empty() && p.open_chat.is_none());
    }

    /// Reading a conversation marks it read: only the tab that shows it does.
    #[test]
    fn a_conversation_not_shown_is_not_read() {
        let mut ctx = signed_in("me");
        let mut p = talking(&mut ctx, vec![]);
        let shown = p.enter(&ctx).0.len();
        ctx.store.settings.set_pref("social.tab", "coaching");
        // The coaches and the sessions, asked for instead.
        assert_eq!(p.enter(&ctx).0.len(), shown - 1 + 2);
    }

    #[test]
    fn a_coachs_late_slots_are_not_anothers() {
        let mut ctx = signed_in("me");
        let mut p = Page::new();
        for id in ["a", "b"] { let _ = p.update(Msg::Coach(id.into()), &mut ctx); }
        let _ = p.update(Msg::Slots("a".into(), Ok(json!({ "slots": [] }))), &mut ctx);
        assert!(matches!(&p.side, Some(Side::Coach(id, None)) if id == "b"));
        let _ = p.update(Msg::Slots("b".into(), Ok(json!({ "slots": [] }))), &mut ctx);
        assert!(matches!(&p.side, Some(Side::Coach(_, Some(Ok(_))))));
    }
}
