//! The community: conversations with friends and groups, friends (requests, search), groups (members, their
//! tournaments and battles, invitations), and coaching (finding a coach, booking a session, your sessions). Everything
//! comes from the API; the socket's "social" events reload what changed.
use crate::ctx::{Ctx, spawn};
use crate::icon::{self, icon};
use crate::page::{Drawer, View};
use crate::press::{Look, press};
use crate::theme::*;
use crate::tournaments::{n, s};
use crate::ui::{self, tx};
use iced::widget::{Space, column, container, row, text};
use iced::{Alignment, Element, Length, Padding, Task};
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
            Msg::Remove(id) => return call(ctx, "DELETE", format!("social/friends/{id}"), json!({})),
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
        let body: Element<'a, Msg> = if !ctx.store.signed_in() {
            container(ui::empty(icon::USERS, t("Friends, groups and messages need an account"), t("Sign in from the profile to talk with other cubers, join groups and find a coach."))).center(Length::Fill).into()
        } else {
            match tab {
                Tab::Messages => self.messages_view(ctx),
                Tab::Friends => self.friends_view(ctx),
                Tab::Groups => self.groups_view(ctx),
                Tab::Coaching => self.coaching_view(ctx),
            }
        };
        let mut view = View::new(t("Social"), body);
        let mut tabs = vec![(Tab::Messages, "Messages"), (Tab::Friends, "Friends"), (Tab::Groups, "Groups")];
        if coaching_shown(ctx) { tabs.push((Tab::Coaching, "Coaching")) }
        let unread = self.unread();
        view.tabs = tabs.into_iter().map(|(k, name)| (if k == Tab::Messages && unread > 0 { format!("{} · {unread}", t(name)) } else { t(name) }, Msg::Tab(k), k == tab)).collect();
        if let Some(side) = &self.side {
            let (title, key, body): (String, String, Element<'a, Msg>) = match side {
                Side::Group(g) => match g {
                    None => (t("Group"), "group".into(), ui::small(t("Loading…")).into()),
                    Some(Err(e)) => (t("Group"), "group".into(), ui::small(e.clone()).into()),
                    Some(Ok(v)) => (s(v, "name"), format!("group:{}", n(v, "id")), self.group_view(v)),
                },
                Side::Coach(id, slots) => {
                    let coach = self.coaches.as_ref().and_then(|c| c.as_ref().ok()).and_then(|c| c.iter().find(|x| s(x, "id") == *id));
                    (coach.map_or_else(|| t("Coach"), |c| s(c, "username")), format!("coach:{id}"), self.coach_view(id, coach, slots.as_ref()))
                }
            };
            view.drawer = Some(Drawer { open: self.open, key, title, sub: None, back: None, close: Msg::Drawer(false), body });
        }
        view
    }

    fn conversation_name(c: &Value) -> String { c["with"]["username"].as_str().or(c["group"]["name"].as_str()).unwrap_or("?").to_string() }

    fn messages_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let list: Element<'a, Msg> = match &self.conversations {
            None => ui::small(t("Loading…")).into(),
            Some(Err(e)) => ui::small(e.clone()).into(),
            Some(Ok(list)) if list.is_empty() => container(ui::empty(icon::CHAT, t("No conversation yet"), t("Add friends or join a group to talk."))).padding(ui::padding_top(40.0)).center_x(Length::Fill).into(),
            Some(Ok(list)) => ui::scroll(container(ui::sec(t("Conversations"), ui::aside(t("Syncing live")), ui::rows(list.iter().map(|c| {
                let id = n(c, "id");
                let name = Self::conversation_name(c);
                let last = c["lastMessage"].as_object().map(|m| if m.get("card").and_then(Value::as_str).is_some() { t("A battle") } else { m.get("body").and_then(Value::as_str).unwrap_or("").chars().take(60).collect() }).unwrap_or_default();
                let unread = n(c, "unread");
                let mut line = ui::line(name.clone()).lead(ui::avatar(&name, 36.0)).sub(last).on(Some(Msg::Open(id)));
                if unread > 0 { line = line.right(ui::chip(unread.to_string(), ink(), acc_tint())) } else if self.open_chat == Some(id) { line = line.right(icon(icon::CHECK, 14.0, ink3())) }
                line.into()
            }).collect()))).padding(Padding { right: 12.0, ..Padding::ZERO })).height(Length::Fill).into(),
        };
        let thread: Element<'a, Msg> = match (&self.open_chat, &self.messages) {
            (None, _) => container(ui::empty(icon::CHAT, t("Choose a conversation"), t("Your messages with friends and groups."))).center(Length::Fill).into(),
            (Some(_), None) => container(ui::small(t("Loading…"))).center(Length::Fill).into(),
            (Some(_), Some(Err(e))) => container(ui::small(e.clone())).center(Length::Fill).into(),
            (Some(id), Some(Ok(msgs))) => {
                let me = ctx.store.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                let conv = self.conversations.as_ref().and_then(|c| c.as_ref().ok()).and_then(|c| c.iter().find(|x| n(x, "id") == *id));
                let bubbles = column(msgs.iter().map(|m| {
                    let mine = s(m, "senderId") == me;
                    let body = if m.get("match").is_some_and(|x| !x.is_null()) { tf("A battle: {0}", &[&crate::challenges::label_of(&s(&m["match"], "event"))]) } else if m.get("tournament").is_some_and(|x| !x.is_null()) { tf("Tournament: {0}", &[&s(&m["tournament"], "name")]) } else { s(m, "body") };
                    let fg = if mine { on_acc() } else { ink() };
                    let head = if mine { date::ago(n(m, "createdAt")) } else { format!("{} · {}", m["sender"]["username"].as_str().unwrap_or(""), date::ago(n(m, "createdAt"))) };
                    let bubble = container(column![tx(head, 11.0, 400, fade(fg, 0.7)), text(body).size(15.0).font(crate::theme::text(400)).color(fg)].spacing(1)).padding([8, 12]).max_width(if ctx.phone { 270 } else { 300 }).style(move |_| container::Style { background: Some((if mine { acc() } else { track() }).into()), border: iced::border::rounded(14), ..Default::default() });
                    container(bubble).width(Length::Fill).align_x(if mine { Alignment::End } else { Alignment::Start }).into()
                }))
                .spacing(6);
                let writable = conv.is_none_or(|c| c["open"].as_bool() != Some(false));
                let input: Element<'a, Msg> = if writable { row![ui::field(&t("Message"), &self.draft, Msg::Draft).on_submit(Msg::Send).width(Length::Fill), press(Look::Primary, icon(icon::SEND, 15.0, on_acc())).width(44).height(40).padding(0).on_press(Msg::Send)].spacing(8).align_y(Alignment::Center).into() } else { ui::small(t("You are no longer friends: this conversation is closed.")).into() };
                let mut head = row![].spacing(6).align_y(Alignment::Center);
                if ctx.phone { head = head.push(press(Look::Ghost, icon(icon::BACK, 17.0, ink3())).width(36).height(36).radius(9.0).padding(0).on_press(Msg::Tab(Tab::Messages))) }
                head = head.push(tx(conv.map(Self::conversation_name).unwrap_or_default(), if ctx.phone { 17.0 } else { 13.0 }, 600, if ctx.phone { ink() } else { ink3() }));
                column![head, ui::scroll(bubbles.padding(Padding { right: 12.0, ..Padding::ZERO })).height(Length::Fill).anchor_bottom(), input].spacing(12).height(Length::Fill).into()
            }
        };
        if ctx.phone {
            if self.open_chat.is_some() { thread } else { list }
        } else {
            let vr = container(Space::new()).width(1).height(Length::Fill).style(|_| container::Style { background: Some(line().into()), ..Default::default() });
            column![ui::rule(), row![container(list).padding(Padding { top: 24.0, right: 20.0, ..Padding::ZERO }).width(Length::Fill).height(Length::Fill), vr, container(thread).padding(Padding { top: 24.0, left: 32.0, ..Padding::ZERO }).width(440).height(Length::Fill)].height(Length::Fill)].height(Length::Fill).into()
        }
    }

    fn friends_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let Some(Ok(me)) = &self.me else { return container(ui::small(self.me.as_ref().and_then(|m| m.as_ref().err().cloned()).unwrap_or_else(|| t("Loading…")))).center(Length::Fill).into() };
        let person = |p: &Value, sub: Option<String>, actions: Element<'a, Msg>| -> Element<'a, Msg> {
            let mut l = ui::line(s(p, "username")).lead(ui::avatar(&s(p, "username"), 36.0)).right(actions);
            if let Some(sub) = sub { l = l.sub(sub) }
            l.into()
        };
        let mut search = column![ui::field(&t("Find a cuber by username"), &self.query, Msg::Search).width(if ctx.phone { Length::Fill } else { Length::Fixed(520.0) })].spacing(8);
        if !self.found.is_empty() {
            search = search.push(container(ui::rows(self.found.iter().map(|f| person(f, None, ui::button(Look::Primary, Some(icon::USER_PLUS), t("Add"), true).on_press(Msg::AddFriend(s(f, "username"))).into())).collect())).max_width(520));
        }
        let mut requests: Vec<Element<'a, Msg>> = vec![];
        for p in me["incoming"].as_array().cloned().unwrap_or_default() {
            let id = s(&p, "id");
            requests.push(person(&p, Some(t("Wants to be your friend")), row![ui::button(Look::Soft, None, t("Decline"), true).on_press(Msg::Remove(id.clone())), ui::button(Look::Primary, None, t("Accept"), true).on_press(Msg::Accept(id))].spacing(8).into()));
        }
        for p in me["outgoing"].as_array().cloned().unwrap_or_default() {
            requests.push(person(&p, Some(t("Request sent · waiting")), Space::new().into()));
        }
        let friends = me["friends"].as_array().cloned().unwrap_or_default();
        let count = qbix_core::i18n::plural(friends.len(), "{0} friend", "{0} friends");
        let list: Element<'a, Msg> = if friends.is_empty() { ui::small(t("Find a cuber by their username to add them.")).into() } else {
            ui::rows(friends.iter().map(|p| {
                let id = s(p, "id");
                let b = |g, m: Msg| press(Look::Ghost, icon(g, 17.0, ink3())).width(36).height(36).radius(9.0).padding(0).on_press(m);
                person(p, None, row![b(icon::CHAT, Msg::Chat(id.clone())), b(icon::CLOSE, Msg::Remove(id))].spacing(2).into())
            }).collect())
        };
        let requests: Element<'a, Msg> = if requests.is_empty() { ui::small(t("No request waiting.")).into() } else { ui::rows(requests) };
        column![search, ui::cols(ctx.phone, ui::sec(t("Friends"), ui::aside(count), list), ui::sec(t("Requests"), None, requests))].spacing(20).height(Length::Fill).into()
    }

    fn groups_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let Some(Ok(me)) = &self.me else { return container(ui::small(t("Loading…"))).center(Length::Fill).into() };
        let groups = me["groups"].as_array().cloned().unwrap_or_default();
        let mine: Element<'a, Msg> = if groups.is_empty() { ui::small(t("You are in no group yet: create one, or accept an invitation.")).into() } else {
            ui::rows(groups.iter().map(|g| ui::line(s(g, "name")).sub(format!("{} · {}", qbix_core::i18n::plural(n(g, "members") as usize, "{0} member", "{0} members"), t(&s(g, "role")))).on(Some(Msg::Group(n(g, "id")))).into()).collect())
        };
        let create = row![ui::field(&t("The group's name"), &self.group_name, Msg::NewGroup).on_submit(Msg::CreateGroup).width(Length::Fill), ui::button(Look::Soft, Some(icon::PLUS), t("Create a group"), false).on_press_maybe((self.group_name.trim().len() >= 2).then_some(Msg::CreateGroup))].spacing(8).align_y(Alignment::Center);
        let invitations = me["invitations"].as_array().cloned().unwrap_or_default();
        let invited: Element<'a, Msg> = if invitations.is_empty() { ui::small(t("No invitation waiting.")).into() } else {
            ui::rows(invitations.iter().map(|g| ui::line(s(g, "name")).sub(tf("invited by {0}", &[&s(g, "invitedBy")])).right(ui::button(Look::Primary, None, t("Join"), true).on_press(Msg::Join(n(g, "id")))).into()).collect())
        };
        ui::cols(ctx.phone, ui::sec(t("Your groups"), None, column![mine, create].spacing(14)), ui::sec(t("Invitations"), None, invited))
    }

    fn group_view<'a>(&'a self, g: &'a Value) -> Element<'a, Msg> {
        let id = n(g, "id");
        let admin = matches!(g["role"].as_str(), Some("owner" | "admin"));
        let mut col = column![].spacing(28);
        let about = s(g, "description");
        let mut top = column![].spacing(12);
        if !about.is_empty() { top = top.push(ui::body(about)) }
        top = top.push(ui::button(Look::Primary, None, t("Open conversation"), false).width(Length::Fill).on_press(Msg::Open(n(g, "conversationId"))));
        col = col.push(top);
        // Battles: challenging the group, then those waiting, being played or done.
        let mut battles: Vec<Element<'a, Msg>> = vec![ui::line(t("Challenge the group")).sub(t("A battle on the timer's event")).right(ui::button(Look::Soft, None, t("Challenge"), true).on_press(Msg::Battle(id))).into()];
        for b in g["battles"].as_array().cloned().unwrap_or_default().iter().rev().take(12) {
            let p = |i: usize| b["players"][i]["username"].as_str().unwrap_or("—").to_string();
            let status = s(b, "status");
            let mid = n(b, "id");
            let action: Element<'a, Msg> = match status.as_str() {
                "waiting" => ui::button(Look::Primary, None, t("Accept"), true).on_press(Msg::AcceptBattle(mid)).into(),
                "ready" | "live" => ui::button(Look::Primary, None, t("Play"), true).on_press(Msg::Play(mid)).into(),
                _ => ui::small(t(&status)).into(),
            };
            battles.push(ui::line(format!("{} vs {}", p(0), p(1))).sub(crate::challenges::label_of(&s(b, "event"))).right(action).into());
        }
        col = col.push(ui::sec(t("Group battle"), None, ui::rows(battles)));
        let tournaments = g["tournaments"].as_array().cloned().unwrap_or_default();
        if !tournaments.is_empty() || admin {
            let mut inner = column![].spacing(12);
            if !tournaments.is_empty() { inner = inner.push(ui::rows(tournaments.iter().map(|x| ui::line(s(x, "name")).sub(t(&s(x, "status"))).into()).collect())) }
            if admin {
                inner = inner.push(row![ui::field(&t("Its name"), &self.tournament, Msg::TournamentName).on_submit(Msg::CreateTournament(id)).width(Length::Fill), ui::button(Look::Soft, Some(icon::PLUS), t("Create"), false).on_press_maybe((self.tournament.trim().len() >= 2).then_some(Msg::CreateTournament(id)))].spacing(8).align_y(Alignment::Center));
                inner = inner.push(ui::small(t("It opens for registration now and starts in 15 minutes, on the timer's event, first to 3 points.")));
            }
            col = col.push(ui::sec(t("Group tournament"), None, inner));
        }
        let members = g["members"].as_array().cloned().unwrap_or_default();
        let invite = row![ui::field(&t("Invite a cuber by username"), &self.invite, Msg::Invite).on_submit(Msg::SendInvite(id)).width(Length::Fill), ui::button(Look::Soft, Some(icon::PLUS), t("Invite"), false).on_press_maybe((self.invite.len() >= 3).then_some(Msg::SendInvite(id)))].spacing(8).align_y(Alignment::Center);
        col = col.push(ui::sec(t("Members"), ui::aside(qbix_core::i18n::plural(members.len(), "{0} member", "{0} members")), column![ui::rows(members.iter().map(|m| ui::line(s(m, "username")).lead(ui::avatar(&s(m, "username"), 30.0)).value(t(&s(m, "role"))).into()).collect()), invite].spacing(12)));
        if g["role"].as_str() != Some("owner") { col = col.push(row![ui::button(Look::Danger, None, t("Leave the group"), true).on_press(Msg::Leave(id))]) }
        ui::scroll(col.padding(Padding { right: 10.0, ..Padding::ZERO })).height(Length::Fill).into()
    }

    fn coaching_view<'a>(&'a self, ctx: &'a Ctx) -> Element<'a, Msg> {
        let coaches: Element<'a, Msg> = match &self.coaches {
            None => ui::small(t("Loading…")).into(),
            Some(Err(e)) => ui::small(e.clone()).into(),
            Some(Ok(list)) => ui::rows(list.iter().map(|c| {
                let events = c["events"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(crate::challenges::label_of).collect::<Vec<_>>().join(", ")).unwrap_or_default();
                let price = format!("{:.0} € · ★ {:.1}", n(c, "priceCents") as f64 / 100.0, c["rating"].as_f64().unwrap_or(0.0));
                ui::line(s(c, "username")).lead(ui::avatar(&s(c, "username"), 36.0)).sub(format!("{} · {events}", s(c, "headline"))).value(price).on(Some(Msg::Coach(s(c, "id")))).into()
            }).collect()),
        };
        let bookings: Vec<Element<'a, Msg>> = self.bookings.iter().map(|b| {
            let who = b["with"]["username"].as_str().unwrap_or("").to_string();
            let line = ui::line(who).sub(date::with_time(n(b, "startsAt")));
            if b["status"] == "booked" { line.right(ui::button(Look::Soft, None, t("Cancel"), true).on_press(Msg::Cancel(s(b, "id")))).on(Some(Msg::Open(n(b, "conversationId")))).into() } else { line.value(t(&s(b, "status"))).into() }
        }).collect();
        let mine: Element<'a, Msg> = if bookings.is_empty() { ui::small(t("No session booked yet.")).into() } else { column![ui::rows(bookings), ui::small(t("Free cancellation up to 24 hours before the session."))].spacing(10).into() };
        ui::cols(ctx.phone, ui::sec(t("Coaches"), None, coaches), ui::sec(t("My bookings"), None, mine))
    }

    fn coach_view<'a>(&'a self, id: &'a str, coach: Option<&'a Value>, slots: Option<&'a Result<Value, String>>) -> Element<'a, Msg> {
        let mut col = column![].spacing(18);
        if let Some(c) = coach { col = col.push(text(s(c, "bio")).size(15.0).font(crate::theme::text(400)).color(ink()).line_height(1.5)) }
        col = col.push(ui::field(&t("A note for your coach"), &self.note, Msg::Note));
        match slots {
            None => col = col.push(ui::small(t("Loading the free slots…"))),
            Some(Err(e)) => col = col.push(ui::small(e.clone())),
            Some(Ok(v)) => {
                let lines = v["slots"].as_array().cloned().unwrap_or_default().into_iter().take(24).map(|slot| {
                    let start = n(&slot, "start");
                    ui::line(date::with_time(start)).right(ui::button(Look::Primary, None, t("Book"), true).on_press(Msg::Book(id.to_string(), start))).into()
                }).collect();
                col = col.push(ui::sec(tf("Free slots · {0} minutes", &[&n(v, "sessionMinutes")]), None, ui::rows(lines)));
                col = col.push(ui::small(t("Free cancellation up to 24 hours before the session.")));
            }
        }
        ui::scroll(col.padding(Padding { right: 10.0, ..Padding::ZERO })).height(Length::Fill).into()
    }
}
