//! The community: conversations with friends and groups, friends (requests, search), groups (members, their
//! tournaments and battles, invitations), and coaching (finding a coach, booking a session, your sessions). Everything
//! comes from the API; the socket's "social" events reload what changed.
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
    pub fn new() -> Self { Self { account: String::new(), me: None, conversations: None, open_chat: None, messages: None, drafts: HashMap::new(), outgoing: vec![], keys: HashMap::new(), query: String::new(), found: None, asked: HashSet::new(), group_name: String::new(), coaches: None, bookings: None, note: String::new(), side: None, open: false, invite: String::new(), tournament: String::new() } }

    fn tab(ctx: &Ctx) -> Tab {
        match ctx.store.settings.pref("social.tab") {
            Some("friends") => Tab::Friends,
            Some("groups") => Tab::Groups,
            Some("coaching") if coaching_shown(ctx) => Tab::Coaching,
            _ => Tab::Messages,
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
        if let Some(id) = self.open_chat && Self::tab(ctx) == Tab::Messages { tasks.push(self.load_messages(ctx, id)) }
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
            Msg::Me(r) => {
                keep(&mut self.me, r);
                self.asked.clear();
            }
            Msg::Conversations(r) => keep(&mut self.conversations, list(r)),
            Msg::Open(id) => {
                if self.open_chat != Some(id) { self.messages = None }
                self.open_chat = Some(id);
                self.open = false;
                if Self::tab(ctx) != Tab::Messages { ctx.store.settings.set_pref("social.tab", "messages") }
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
            Msg::NewGroup(name) => self.group_name = name.chars().take(40).collect(),
            Msg::CreateGroup => {
                let name = self.group_name.trim().to_string();
                if name.len() < 2 { return Task::none() }
                self.group_name.clear();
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

    /// Escape, or Android's back: the drawer, else the conversation a phone shows alone.
    pub fn escape(&mut self, ctx: &Ctx) { if self.open { self.open = false } else if ctx.phone && Self::tab(ctx) == Tab::Messages { self.open_chat = None } }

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
        // A phone has a conversation in the whole page, a step deeper than the list.
        if ctx.phone && ctx.store.signed_in() && tab == Tab::Messages && let Some(id) = self.open_chat {
            view.depth = 1;
            view.title = self.name_of(id);
            let name = view.title.clone();
            view.lead = Some(piece(move |ui: &mut Ui, out: &mut Vec<Msg>| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // The arrow itself on the page's margin.
                ui.add_space(-11.0);
                if press(Look::Ghost, vec![Bit::Icon(icon::BACK, 18.0, ink3())]).width(W::Fixed(40.0)).padding(0.0, 0.0).show(ui).clicked() { out.push(Msg::Close) }
                tx1(ui, name, 24.0, 600, ink());
            }));
        } else {
            let mut tabs = vec![(Tab::Messages, "Messages"), (Tab::Friends, "Friends"), (Tab::Groups, "Groups")];
            if coaching_shown(ctx) { tabs.push((Tab::Coaching, "Coaching")) }
            let unread = self.unread();
            view.tabs = tabs.into_iter().map(|(k, name)| (if k == Tab::Messages && unread > 0 { format!("{} · {unread}", t(name)) } else { t(name) }, Msg::Tab(k), k == tab)).collect();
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

    fn messages_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        if ctx.phone {
            match self.open_chat {
                Some(id) => self.thread(ui, ctx, id, out),
                None => self.conversation_list(ui, ctx, out),
            }
            return;
        }
        // The list, then the conversation in all the room it leaves.
        let room = kit::rest(ui);
        let list = (room.width() * 0.3).clamp(270.0, 460.0);
        let top = room.top() + 10.0;
        kit::place(ui, Rect::from_min_max(pos2(room.left(), top), pos2(room.left() + list, room.bottom())), Align::Min, |ui| self.conversation_list(ui, ctx, out));
        kit::place(ui, Rect::from_min_max(pos2(room.left() + list + 40.0, top), room.max), Align::Min, |ui| match self.open_chat {
            // Nothing to choose from until they are there.
            None => kit::middle(ui, "no-thread", |ui| {
                let there = (shown(&self.conversations) == 2) as u8 as f32;
                ui.multiply_opacity(kit::glide(ui.ctx(), egui::Id::unique("no-thread"), there, Some(there), Spring::smooth).clamp(0.0, 1.0));
                kit::empty(ui, t("Choose a conversation"), t("Your messages with friends and groups."))
            }),
            Some(id) => self.thread(ui, ctx, id, out),
        });
    }

    fn conversation_list(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let list = &self.conversations;
        swap::fold(ui, "conversations", (shown(list), list.as_ref().is_some_and(|l| l.as_ref().is_ok_and(Vec::is_empty))), |ui| match list {
            None => kit::middle(ui, "conversations-loading", |ui| swap::waiting(ui, t("Loading…"))),
            Some(Err(e)) => failed(ui, "conversations-error", t("Messages"), e, Msg::Tab(Tab::Messages), out),
            Some(Ok(list)) if list.is_empty() => kit::middle(ui, "no-conversation", |ui| kit::empty(ui, t("No conversation yet"), t("Add friends or join a group to talk."))),
            Some(Ok(list)) => kit::scroll(ui, "conversations", |ui| {
                egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), bottom: 12, ..Margin::ZERO }).show(ui, |ui| {
                    let mut aside = |ui: &mut Ui| kit::aside(ui, if ctx.online { t("Syncing live") } else { t("Offline") });
                    kit::sec(ui, t("Conversations"), Some(&mut aside), |ui| {
                        let ids: Vec<i64> = list.iter().map(|c| n(c, "id")).collect();
                        lines(ui, "conversations", 6.0, &ids, |ui, i| {
                            let c = &list[i];
                            let id = ids[i];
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
                        });
                    });
                });
            }),
        })
    }

    /// A conversation: its messages, what is written under them.
    fn thread(&self, ui: &mut Ui, ctx: &Ctx, id: i64, out: &mut Vec<Msg>) {
        let me = ctx.store.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        let writable = self.conversation(id).is_none_or(|c| c["open"].as_bool() != Some(false));
        ui.spacing_mut().item_spacing.y = 12.0;
        if !ctx.phone {
            let (name, k) = swap::said(ui, "thread-name", self.name_of(id));
            tx1(ui, name, 13.0, 600, fade(ink3(), k));
        }
        kit::with_foot(
            ui,
            "thread-input",
            12.0,
            out,
            |ui, out| {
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
        let mut l = kit::line(name).lead(move |ui| { kit::avatar(ui, &who, 36.0); }).right(actions);
        if let Some(sub) = sub { l = l.sub(sub) }
        l.show(ui);
    }

    /// The people of `me["list"]`, and their ids.
    fn people(me: &Value, list: &str) -> (Vec<Value>, Vec<String>) {
        let all = me[list].as_array().cloned().unwrap_or_default();
        let ids = all.iter().map(|p| s(p, "id")).collect();
        (all, ids)
    }

    /// What is shown of the account's friends and groups, once they are there.
    fn with_me(&self, ui: &mut Ui, id: &str, out: &mut Vec<Msg>, tab: Tab, add: impl FnOnce(&mut Ui, &Value, &mut Vec<Msg>)) {
        swap::fold(ui, id, shown(&self.me), |ui| match &self.me {
            None => kit::middle(ui, "me", |ui| swap::waiting(ui, t("Loading…"))),
            Some(Err(e)) => failed(ui, "me-error", t(if tab == Tab::Groups { "Groups" } else { "Friends" }), e, Msg::Tab(tab), out),
            Some(Ok(me)) => add(ui, me, out),
        })
    }

    fn friends_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        self.with_me(ui, "friends", out, Tab::Friends, |ui, me, out| {
            ui.spacing_mut().item_spacing.y = 20.0;
            let w = if ctx.phone { ui.available_width() } else { ui.available_width().min(520.0) };
            let mut query = self.query.clone();
            let r = ui.allocate_ui(vec2(w, 40.0), |ui| kit::field(ui, &t("Find a cuber by username"), &mut query)).inner;
            if r.changed() { out.push(Msg::Search(query)) }
            // Who is looked for is shown in place of one's friends, which come back once the field is empty.
            let looking = self.query.trim().len() >= 2;
            swap::fold(ui, "friends-below", looking, |ui| if looking { self.found_view(ui, me, out) } else { self.friend_lists(ui, ctx, me, out) });
        });
    }

    fn found_view(&self, ui: &mut Ui, me: &Value, out: &mut Vec<Msg>) {
        let found = match &self.found {
            None => return swap::waiting(ui, t("Loading…")),
            Some(Err(e)) => return again(ui, e, Msg::Search(self.query.clone()), out),
            Some(Ok(found)) => found,
        };
        swap::fold(ui, "found", found.is_empty(), |ui| {
            if found.is_empty() {
                kit::small(ui, t("No one found"));
                return;
            }
            let ids: Vec<String> = found.iter().map(|f| s(f, "id")).collect();
            let (friends, outgoing) = (Self::people(me, "friends").1, Self::people(me, "outgoing").1);
            kit::scroll(ui, "found", |ui| {
                egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), bottom: 20, ..Margin::ZERO }).show(ui, |ui| lines(ui, "found", 6.0, &ids, |ui, i| {
                    let name = s(&found[i], "username");
                    let (friend, asked) = (friends.contains(&ids[i]), outgoing.contains(&ids[i]) || self.asked.contains(&name));
                    let mut add = false;
                    Self::person(ui, &found[i], None, |ui| {
                        if friend || asked { kit::small(ui, if friend { t("Friend") } else { t("Request sent") }); } else { add = kit::button(Look::Primary, Some(icon::USER_PLUS), t("Add"), true).show(ui).clicked() }
                    });
                    if add { out.push(Msg::AddFriend(name)) }
                }));
            });
        });
    }

    fn friend_lists(&self, ui: &mut Ui, ctx: &Ctx, me: &Value, out: &mut Vec<Msg>) {
        let (friends, ids) = Self::people(me, "friends");
        let count = qbix_core::i18n::plural(friends.len(), "{0} friend", "{0} friends");
        let (mut requests, mut asking) = Self::people(me, "incoming");
        let incoming = requests.len();
        let (outgoing, asked) = Self::people(me, "outgoing");
        requests.extend(outgoing);
        asking.extend(asked);
        kit::split(
            ui,
            ctx.phone,
            "friends",
            0.0,
            out,
            |ui, out| {
                let mut aside = |ui: &mut Ui| kit::aside(ui, count.clone());
                kit::sec(ui, t("Friends"), Some(&mut aside), |ui| swap::fold(ui, "friend-rows", friends.is_empty(), |ui| {
                    if friends.is_empty() {
                        kit::small(ui, t("Find a cuber by their username to add them."));
                        return;
                    }
                    lines(ui, "friends", 6.0, &ids, |ui, i| {
                        let mut pressed = None;
                        Self::person(ui, &friends[i], None, |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let side = if ctx.phone { 44.0 } else { 36.0 };
                            let b = |ui: &mut Ui, g| press(Look::Ghost, vec![Bit::Icon(g, 17.0, ink3())]).width(W::Fixed(side)).height(side).padding(0.0, 0.0).enabled(!self.asked.contains(&ids[i])).show(ui).clicked();
                            if b(ui, icon::CHAT) { pressed = Some(Msg::Chat(ids[i].clone())) }
                            if b(ui, icon::CLOSE) { pressed = Some(Msg::Unfriend(ids[i].clone())) }
                        });
                        out.extend(pressed);
                    });
                }));
            },
            |ui, out| {
                kit::sec(ui, t("Requests"), None, |ui| swap::fold(ui, "request-rows", requests.is_empty(), |ui| {
                    if requests.is_empty() {
                        kit::small(ui, t("No request waiting."));
                        return;
                    }
                    lines(ui, "requests", 6.0, &asking, |ui, i| {
                        if i >= incoming { return Self::person(ui, &requests[i], Some(t("Request sent · waiting")), |_| {}) }
                        let (mut pressed, free) = (None, !self.asked.contains(&asking[i]));
                        Self::person(ui, &requests[i], Some(t("Wants to be your friend")), |ui| {
                            if kit::button(Look::Soft, None, t("Decline"), true).enabled(free).show(ui).clicked() { pressed = Some(Msg::Remove(asking[i].clone())) }
                            if kit::button(Look::Primary, None, t("Accept"), true).enabled(free).show(ui).clicked() { pressed = Some(Msg::Accept(asking[i].clone())) }
                        });
                        out.extend(pressed);
                    });
                }));
            },
        );
    }

    fn groups_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        self.with_me(ui, "groups", out, Tab::Groups, |ui, me, out| {
            let groups = me["groups"].as_array().cloned().unwrap_or_default();
            let invitations = me["invitations"].as_array().cloned().unwrap_or_default();
            let of = |all: &[Value]| all.iter().map(|g| n(g, "id")).collect::<Vec<i64>>();
            let (ids, invited) = (of(&groups), of(&invitations));
            kit::split(
                ui,
                ctx.phone,
                "groups",
                0.0,
                out,
                |ui, out| {
                    kit::sec(ui, t("Your groups"), None, |ui| {
                        ui.spacing_mut().item_spacing.y = 14.0;
                        swap::fold(ui, "group-rows", groups.is_empty(), |ui| {
                            if groups.is_empty() {
                                kit::small(ui, t("You are in no group yet: create one, or accept an invitation."));
                                return;
                            }
                            lines(ui, "groups", 6.0, &ids, |ui, i| {
                                let g = &groups[i];
                                if kit::line(s(g, "name")).sub(format!("{} · {}", qbix_core::i18n::plural(n(g, "members") as usize, "{0} member", "{0} members"), role(g))).on(true).show(ui) { out.push(Msg::Group(ids[i])) }
                            });
                        });
                        field_row(ui, &t("The group's name"), self.group_name.clone(), (icon::PLUS, t("Create a group")), self.group_name.trim().len() >= 2, Msg::NewGroup, Msg::CreateGroup, out);
                    });
                },
                |ui, out| {
                    kit::sec(ui, t("Invitations"), None, |ui| swap::fold(ui, "invitation-rows", invitations.is_empty(), |ui| {
                        if invitations.is_empty() {
                            kit::small(ui, t("No invitation waiting."));
                            return;
                        }
                        lines(ui, "invitations", 6.0, &invited, |ui, i| {
                            let mut join = false;
                            kit::line(s(&invitations[i], "name")).sub(tf("invited by {0}", &[&s(&invitations[i], "invitedBy")])).right(|ui| join = kit::button(Look::Primary, None, t("Join"), true).show(ui).clicked()).show(ui);
                            if join { out.push(Msg::Join(invited[i])) }
                        });
                    }));
                },
            );
        });
    }

    fn group_view(&self, ui: &mut Ui, g: &Value, me: &str, out: &mut Vec<Msg>) {
        let id = n(g, "id");
        let admin = matches!(g["role"].as_str(), Some("owner" | "admin"));
        kit::scroll(ui, "group", |ui| {
            egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), bottom: 12, ..Margin::ZERO }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 28.0;
                kit::column(ui, 12.0, |ui| {
                    let about = s(g, "description");
                    if !about.is_empty() { kit::body(ui, about); }
                    if kit::button(Look::Primary, None, t("Open conversation"), false).width(W::Fill).show(ui).clicked() { out.push(Msg::Open(n(g, "conversationId"))) }
                });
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
        ctx.store.settings.set_pref("social.tab", "messages");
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
        ctx.store.settings.set_pref("social.tab", "friends");
        assert_eq!(p.enter(&ctx).0.len(), shown - 1);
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
