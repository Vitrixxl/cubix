//! The app's socket, /api/live: one per open app, signed in or not. It carries every live feature, each message naming its
//! channel in both directions:
//!
//!   - "live": the connection itself: the app's `auth` first, the server's `ready`;
//!   - "sync": the account's practice data: uploads and pulls answered by `requestId`, changes streamed as they happen;
//!   - "coaching": chat messages, bookings, presence and the signalling of calls;
//!   - "social": the community's events (server to app only);
//!   - "duel": the one-on-one races, their queue included;
//!   - "match": the battles and tournament matches open on screen, each named by its id;
//!   - "api": the API's own requests, for the native app (`calls` in its `auth`): on a poor line, one message each way
//!     instead of a connection, its handshakes and its headers.
//!
//! The server pings every socket; browsers answer protocol pings themselves, even in a background tab whose timers are
//! throttled, so an open app needs no message of its own to stay connected.

use crate::{
    AppState,
    accounts::{self, public},
    api::{Caller, SYNC_MAX, string},
    coaching, duel,
    error::{ApiError, fail},
    http::{GZIP_MIN, Req, Res, Sent, pack_up, plain, text, well_escaped},
    pack, sync, tournament,
    traffic::{Bucket, key},
    value::{Value, hex, json, parse},
    web, ws,
    ws::{Closed, Message, Ws},
};
use flate2::read::MultiGzDecoder;
use hyper::{
    HeaderMap, StatusCode, Uri,
    header::{self, HeaderValue},
};
use std::{
    collections::HashMap,
    io::Read as _,
    net::IpAddr,
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::{
    sync::{
        Notify, Semaphore,
        mpsc::{self, UnboundedReceiver, UnboundedSender},
    },
    time::{Instant, interval_at, sleep_until, timeout},
};

/// What goes out to a socket, in the order it was sent: senders never wait for the peer.
pub type Outbox = UnboundedSender<Message>;

/// A message of `channel`.
pub fn message(channel: &'static str, mut value: Value) -> Message {
    value.set("channel", channel);
    Message::Text(value.to_bytes().into())
}

/// The sockets of each account, woken when its practice data changes. Wake-ups coalesce: a burst of changes makes at most
/// one message per socket.
#[derive(Default)]
pub struct Hub(Mutex<HashMap<String, Vec<Arc<Notify>>>>);

impl Hub {
    fn sockets(&self) -> MutexGuard<'_, HashMap<String, Vec<Arc<Notify>>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, user: &str, wake: Arc<Notify>) {
        self.sockets().entry(user.into()).or_default().push(wake);
    }

    fn remove(&self, user: &str, wake: &Arc<Notify>) {
        let mut sockets = self.sockets();
        if let Some(own) = sockets.get_mut(user) {
            own.retain(|other| !Arc::ptr_eq(other, wake));
            if own.is_empty() {
                sockets.remove(user);
            }
        }
    }

    /// The account's practice data changed: every device of it reads what is new.
    pub fn notify(&self, user: &str) {
        for wake in self.sockets().get(user).into_iter().flatten() {
            wake.notify_one();
        }
    }
}

/// How often the server pings each socket. One that sends nothing, not even a pong, for three of these is gone.
static PING: LazyLock<Duration> = LazyLock::new(|| {
    let seconds = std::env::var("CUBIX_PING_SECONDS").ok().and_then(|v| v.parse::<u16>().ok()).filter(|n| *n > 0);
    Duration::from_secs(seconds.unwrap_or(30).into())
});

/// The largest message of each channel; a socket's limit is the largest of them, a batch of practice uploads.
const SMALL: usize = 16384;
/// Offers and answers carry a whole session description: a few kilobytes, rarely more than 16.
const COACHING: usize = 65536;

/// How many messages may wait for a socket: at a race's or a match's pace, minutes of them.
const LATE: usize = 1000;

/// Caps on open sockets. Apps without an account (duels and matches need none) may hold half of them, so a flood of those
/// from many addresses leaves room for accounts; a household or a club behind one address still opens a few tabs each.
const MAX: usize = 8192;
const MAX_ANONYMOUS: usize = 4096;
const MAX_PER_IP: usize = 64;
const MAX_ANONYMOUS_PER_IP: usize = 8;

#[derive(Default, Clone, Copy, PartialEq, Debug)]
struct Count {
    all: usize,
    anonymous: usize,
}

/// The open sockets, in all and by client address (`traffic::key`).
#[derive(Default)]
struct Sockets(Mutex<(Count, HashMap<IpAddr, Count>)>);

static SOCKETS: LazyLock<Sockets> = LazyLock::new(Sockets::default);

/// A socket counted, or one signed in without an account; it counts until dropped.
struct Place<'a> {
    sockets: &'a Sockets,
    ip: IpAddr,
    anonymous: bool,
}

impl Sockets {
    /// Counts a new socket of `ip` or, with `anonymous`, one of its sockets signed in without an account; none when that
    /// would go over a cap.
    fn open(&self, ip: IpAddr, anonymous: bool) -> Option<Place<'_>> {
        let (total, ips) = &mut *self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let own = ips.get(&ip).copied().unwrap_or_default();
        if anonymous {
            if total.anonymous >= MAX_ANONYMOUS || own.anonymous >= MAX_ANONYMOUS_PER_IP {
                return None;
            }
            total.anonymous += 1;
            ips.entry(ip).or_default().anonymous += 1;
        } else {
            if total.all >= MAX || own.all >= MAX_PER_IP {
                return None;
            }
            total.all += 1;
            ips.entry(ip).or_default().all += 1;
        }
        Some(Place { sockets: self, ip, anonymous })
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let (total, ips) = &mut *self.sockets.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(own) = ips.get_mut(&self.ip) else { return };
        if self.anonymous {
            own.anonymous -= 1;
            total.anonymous -= 1;
        } else {
            own.all -= 1;
            total.all -= 1;
        }
        if *own == Count::default() {
            ips.remove(&self.ip);
        }
    }
}

pub async fn upgrade(state: &'static AppState, mut req: Req) -> Res {
    let Some(place) = SOCKETS.open(key(req.ip), false) else {
        let mut res = plain(StatusCode::SERVICE_UNAVAILABLE, "Too many connections\n");
        res.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("30"));
        res.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        return res;
    };
    let (res, upgrade) = match ws::upgrade(&mut req) {
        Ok(upgraded) => upgraded,
        Err(res) => return res,
    };
    // What its calls carry of the request that opened it.
    let mut headers = HeaderMap::new();
    if let Some(agent) = req.head.headers.get(header::USER_AGENT) {
        headers.insert(header::USER_AGENT, agent.clone());
    }
    let ip = req.ip;
    tokio::spawn(async move {
        let _place = place;
        // Until it signs in, a socket may send only its small `auth` message: no large frame is buffered nor decoded.
        if let Some(ws) = Ws::open(upgrade, SMALL).await {
            run(state, ws, ip, headers).await;
        }
    });
    res
}

/// One open app, in the rooms it is in: it leaves them all when dropped.
pub struct Client {
    pub state: &'static AppState,
    /// The socket in the coaching rooms, the duels and the matches.
    pub id: String,
    /// "Bearer …" and its account; "" and none for an app without an account.
    pub token: String,
    pub user: Option<Value>,
    pub tx: Outbox,
    /// The matches open, with the account's seat in each, none to watch.
    pub matches: HashMap<i64, Option<usize>>,
    /// Its practice data changed.
    wake: Arc<Notify>,
}

impl Client {
    pub fn new(state: &'static AppState) -> (Self, UnboundedReceiver<Message>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let client = Self { state, id: accounts::uuid(), token: String::new(), user: None, tx, matches: HashMap::new(), wake: Arc::default() };
        (client, rx)
    }

    /// The account's id, "" for none.
    pub fn uid(&self) -> &str {
        self.user.as_ref().map_or("", |user| user["id"].text())
    }

    pub fn send(&self, channel: &'static str, value: Value) {
        // Its socket gone, a message is lost with it.
        let _ = self.tx.send(message(channel, value));
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if self.user.is_some() {
            self.state.hub.remove(self.uid(), &self.wake);
            self.state.coaching.remove(self.uid(), &self.id);
        }
        self.state.duel.leave(&self.id);
        self.state.duel.watch(&self.id, "", None);
        for id in self.matches.keys() {
            self.state.matches.leave(*id, &self.id);
        }
    }
}

/// Why the server closes a socket.
type Close = (u16, &'static str);
const INVALID: Close = (1008, "Invalid message");
const EXPIRED: Close = (4001, "Session expired");
const LIMITED: Close = (1008, "Message rate limit exceeded");
/// The peer is gone: nothing to tell it.
const GONE: Close = (0, "");

async fn run(state: &'static AppState, mut ws: Ws, ip: IpAddr, headers: HeaderMap) {
    let (client, outgoing) = Client::new(state);
    let socket = Socket { client, ip, headers, delivered: 0, calls: false, running: Arc::new(Semaphore::new(CALLS)), _anonymous: None };
    match socket.live(&mut ws, outgoing).await {
        Err(GONE) | Ok(()) => {}
        Err((code, reason)) => ws.close(code, reason).await,
    }
}

struct Socket {
    client: Client,
    ip: IpAddr,
    headers: HeaderMap,
    /// The practice cursor the app holds, for the changes streamed to it.
    delivered: i64,
    /// The native app: it makes its API requests here, and reads the changes itself once told of them.
    calls: bool,
    /// How many of its calls may still start.
    running: Arc<Semaphore>,
    _anonymous: Option<Place<'static>>,
}

/// Writes messages in one go; a peer that does not read them in time is gone.
async fn send(ws: &mut Ws, messages: &[u8]) -> std::result::Result<(), Close> {
    if ws.write(messages).await { Ok(()) } else { Err(GONE) }
}

/// A message as it is written.
fn framed(message: &Message) -> Vec<u8> {
    let mut frames = Vec::new();
    message.put(&mut frames);
    frames
}

/// The socket's next message, pings answered; else the socket ends.
async fn receive(ws: &mut Ws) -> std::result::Result<Message, Close> {
    match ws.next().await {
        Ok(message) => Ok(message),
        Err(Closed(why)) => {
            if let Some((code, reason)) = why {
                ws.close(code, &reason).await;
            }
            Err(GONE)
        }
    }
}

impl Socket {
    async fn live(mut self, ws: &mut Ws, mut outgoing: UnboundedReceiver<Message>) -> std::result::Result<(), Close> {
        let state = self.client.state;
        // The app says who it is at once, read here before anything else; afterwards any frame, a pong included, shows it
        // is still there.
        let first = timeout(Duration::from_secs(5), async {
            loop {
                match receive(ws).await? {
                    Message::Ping(payload) if !ws.pong(&payload).await => return Err(GONE),
                    Message::Ping(_) | Message::Pong => {}
                    Message::Text(text) => return Ok(text),
                    Message::Binary(_) => return Err(INVALID),
                }
            }
        });
        let first = first.await.unwrap_or(Err(GONE))?;
        let body = parse(&first).ok_or(INVALID)?;
        if body["channel"] != "live" || body["type"] != "auth" {
            return Err((1008, "Authentication expected"));
        }
        if !state.traffic.allow(self.ip, "/api/live", true) {
            return Err(LIMITED);
        }
        let ready = self.auth(&body).await?;
        send(ws, &framed(&message("live", ready))).await?;
        let member = self.client.user.is_some();
        // Sync and coaching, the large messages, are an account's only: others keep the small limit, so only an account's
        // large frames are ever buffered and decoded.
        if member {
            ws.limit = SYNC_MAX;
        }
        // A call starts with a burst of ICE candidates; then a few messages a second.
        let mut coaching_rate = Bucket::new(200.);
        // A burst of 30 messages, then a few a second: a solve takes a handful, chat a few more.
        let (mut duel_rate, mut match_rate) = (Bucket::new(30.), Bucket::new(30.));
        let wake = self.client.wake.clone();
        let mut ping = interval_at(Instant::now() + *PING, *PING);
        let idle = sleep_until(ws.heard + 3 * *PING);
        tokio::pin!(idle);
        loop {
            let received = tokio::select! {
                () = &mut idle => {
                    // Heard of since: a pong, or a part of a long upload on a poor line.
                    let until = ws.heard + 3 * *PING;
                    if until <= Instant::now() {
                        return Err((1001, "Idle"));
                    }
                    idle.as_mut().reset(until);
                    continue;
                }
                _ = ping.tick() => {
                    if !ws.ping().await {
                        return Err(GONE);
                    }
                    continue;
                }
                () = wake.notified(), if member => {
                    self.stream(ws).await?;
                    continue;
                }
                Some(message) = outgoing.recv() => {
                    // What waits behind it goes out in the same write.
                    let mut frames = framed(&message);
                    while frames.len() < SMALL && let Ok(next) = outgoing.try_recv() {
                        next.put(&mut frames);
                    }
                    send(ws, &frames).await?;
                    // It reads slower than it is written to: it opens again, and reads where everything stands.
                    if outgoing.len() > LATE {
                        return Err(GONE);
                    }
                    continue;
                }
                received = receive(ws) => received?,
            };
            let data = match received {
                Message::Text(text) => text,
                // A call too long for its text, gzipped.
                Message::Binary(bytes) if self.calls => unzip(&bytes, ws.limit).ok_or(INVALID)?.into(),
                Message::Binary(_) => return Err(INVALID),
                Message::Ping(payload) => {
                    if !ws.pong(&payload).await {
                        return Err(GONE);
                    }
                    continue;
                }
                Message::Pong => {
                    // An open app is an active account even between HTTP requests.
                    if member {
                        state.traffic.log.seen(self.client.uid().into());
                    }
                    continue;
                }
            };
            let body = parse(&data).ok_or(INVALID)?;
            let channel = body["channel"].text();
            let limit = match channel {
                "sync" | "api" => SYNC_MAX,
                "coaching" => COACHING,
                _ => SMALL,
            };
            if data.len() > limit {
                return Err((1009, "Message too big"));
            }
            drop(data);
            match channel {
                "sync" => self.sync(ws, &body).await?,
                "coaching" => {
                    if !coaching_rate.allow(200., 10.) {
                        return Err(LIMITED);
                    }
                    coaching::received(&self.client, &body).await;
                }
                // Over the allowance, a race's and a match's messages are dropped.
                "duel" if duel_rate.allow(30., 10.) => duel::received(&self.client, &body),
                "match" if match_rate.allow(30., 6.) => tournament::received(&mut self.client, body).await,
                "api" => self.call(&body),
                _ => {}
            }
        }
    }

    /// The app's first message: its token when it has an account, and the practice cursor it holds. Returns the answer.
    async fn auth(&mut self, body: &Value) -> std::result::Result<Value, Close> {
        let state = self.client.state;
        let client = &mut self.client;
        if !body["token"].is_null() {
            let token = format!("Bearer {}", string(body, "token", 1, 128).map_err(|_| INVALID)?);
            let bearer = token.clone();
            let user = state.db.read(move |db| accounts::auth(db, &bearer)).await;
            client.user = Some(user.ok().flatten().ok_or(EXPIRED)?);
            client.token = token;
        } else {
            self._anonymous = Some(SOCKETS.open(key(self.ip), true).ok_or((1013, "Too many connections"))?);
        }
        let mut ready = json!({"type": "ready"});
        self.calls = body["calls"] == 1;
        if self.calls {
            // Who it is, the app knows; the build of it the site offers saves it a request.
            ready.set("calls", 1);
            if let Some(build) = offered_build().await {
                ready.set("build", build);
            }
        } else {
            ready.set("user", client.user.as_ref().map(public));
        }
        if client.user.is_some() {
            let uid = client.uid().to_owned();
            state.traffic.log.seen(uid.clone());
            if !body["after"].is_null() {
                self.delivered = body["after"].as_i64().filter(|after| *after >= 0).ok_or(INVALID)?;
            }
            // Heard of from here on: a change between the cursor read and this would be missed.
            state.hub.add(&uid, client.wake.clone());
            state.coaching.add(&uid, &client.id, client.tx.clone());
            // The current cursor lets a reconnecting device pull immediately if it fell behind.
            let cursor = state.db.read(move |db| sync::cursor(db, &uid)).await.map_err(|_| EXPIRED)?;
            ready.set("cursor", cursor);
            // A device that fell behind reads what it missed itself, told by that cursor: only what comes after it is
            // streamed. The first native apps always said 0, and got the account's whole history at each solve.
            self.delivered = self.delivered.max(cursor);
        }
        Ok(ready)
    }

    /// The account's practice data changed: the next page of changes goes out.
    async fn stream(&mut self, ws: &mut Ws) -> std::result::Result<(), Close> {
        let (token, after, calls) = (self.client.token.clone(), self.delivered, self.calls);
        let page = self.client.state.db.read(move |db| {
            let user = accounts::signed_in(db, &token)?;
            let uid = user["id"].text();
            if calls { Ok(json!({"cursor": sync::cursor(db, uid)?})) } else { sync::pull(db, uid, after, true, true) }
        });
        let mut page = page.await.map_err(|_| EXPIRED)?;
        self.delivered = page["cursor"].as_i64().unwrap_or(0);
        if page["more"] == true {
            self.client.wake.notify_one();
        }
        if self.delivered <= after {
            return Ok(());
        }
        page.set("type", if calls { "news" } else { "changes" });
        if !calls {
            page.set("after", after);
        }
        send(ws, &framed(&message("sync", page))).await
    }

    /// An upload or a pull, answered under its `requestId`.
    async fn sync(&mut self, ws: &mut Ws, body: &Value) -> std::result::Result<(), Close> {
        let state = self.client.state;
        if !state.traffic.allow(self.ip, "/api/live", true) {
            return Err(LIMITED);
        }
        let id = string(body, "requestId", 1, 100).map_err(|_| INVALID)?;
        let pull = match body["type"].text() {
            "pull" => true,
            "push" => false,
            _ => return Err(INVALID),
        };
        let mut answer = json!({"type": "result", "requestId": id});
        if self.client.user.is_none() {
            answer.set("status", 403);
            answer.set("error", "Sign in to synchronize.");
            return send(ws, &framed(&message("sync", answer))).await;
        }
        let (token, body) = (self.client.token.clone(), body.clone());
        let result = state.db.call(move |db| {
            let caller = Caller::new(db, &token)?;
            let uid = caller.id();
            if uid.is_empty() {
                return fail(401, "Please sign in again.");
            }
            if pull {
                let after = body["after"].as_i64().filter(|after| *after >= 0).ok_or_else(ApiError::validation)?;
                return sync::pull(db, uid, after, true, true);
            }
            let result = sync::push(db, state, uid, &caller, &body)?;
            state.hub.notify(uid);
            Ok(result)
        });
        let mut expired = false;
        match result.await {
            Ok(value) => {
                if pull {
                    self.delivered = self.delivered.max(value["cursor"].as_i64().unwrap_or(0));
                }
                answer.set("value", value);
            }
            Err(error) => {
                expired = error.status == 401;
                answer.set("status", error.status);
                answer.set("error", error.message.as_ref());
            }
        }
        send(ws, &framed(&message("sync", answer))).await?;
        if expired { Err(EXPIRED) } else { Ok(()) }
    }

    /// An API request made on the socket, `{id, method, path, body, etag}`, through the same limits, log and routes as over
    /// HTTP. Its answer is a binary message: a line of JSON (`id`, `status`, `as` when its body is not plain JSON, `etag`),
    /// then the body. A body the app holds already, by its `etag`, is not sent again (304).
    fn call(&self, call: &Value) {
        let Some(id) = call["id"].as_i64().filter(|_| self.calls) else { return };
        let tx = self.client.tx.clone();
        let reply = move |mut head: Value, body: &[u8]| {
            head.set("id", id);
            let _ = tx.send(Message::Binary([&head.to_bytes(), &b"\n"[..], body].concat().into()));
        };
        let (method, path) = (call["method"].text(), call["path"].text());
        // What only reads, and the sync, whose uploads may be sent twice: lost with the socket, they are made again.
        if method != "GET" && (method != "POST" || !path.starts_with("sync?")) {
            return reply(json!({"status": 405}), b"");
        }
        // An app may leave as they are the few characters an address has to escape ("cases/OLL 21").
        let target = path.bytes().fold("/api/".to_owned(), |target, c| {
            if c.is_ascii() && !b" \"<>\\^`{|}".contains(&c) { target + (c as char).encode_utf8(&mut [0]) } else { format!("{target}%{c:02X}") }
        });
        let uri = Uri::try_from(target).ok().filter(|uri| well_escaped(uri.path()));
        let (Some(uri), Ok(method)) = (uri, method.parse()) else {
            return reply(json!({"status": 400}), b"");
        };
        let mut head = hyper::Request::new(()).into_parts().0;
        (head.uri, head.method, head.headers) = (uri, method, self.headers.clone());
        if let Ok(token) = HeaderValue::from_str(&self.client.token)
            && !token.is_empty()
        {
            head.headers.insert(header::AUTHORIZATION, token);
        }
        let sent = if call["body"].is_null() { Vec::new() } else { call["body"].to_bytes() };
        let req = Req { head, body: Sent::Held(sent.into()), ip: self.ip };
        let Ok(running) = self.running.clone().try_acquire_owned() else {
            return reply(json!({"status": 503}), b"");
        };
        let (state, reads, held) = (self.client.state, req.method() == "GET", call["etag"].clone());
        tokio::spawn(async move {
            let _running = running;
            // As over HTTP, a handler that panics ends its own request.
            let Ok(res) = tokio::spawn(crate::call(state, req)).await else {
                return reply(json!({"status": 500}), b"");
            };
            let mut head = json!({"status": res.status().as_u16()});
            let packed = text(res.headers(), header::CONTENT_TYPE) == pack::TYPE;
            let ok = res.status() == StatusCode::OK;
            let mut body = res.into_body().held();
            if packed {
                head.set("as", "pack");
                return reply(head, &body);
            }
            if reads && ok {
                let etag = hex(&aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &body).as_ref()[..8]);
                if held == etag {
                    return reply(json!({"status": 304}), b"");
                }
                head.set("etag", etag);
            }
            if body.len() > GZIP_MIN {
                head.set("as", "gzip");
                body = pack_up(body.into()).await.into();
            }
            reply(head, &body);
        });
    }
}

/// How many calls of a socket are answered at once; one more is refused, and the app makes it over HTTP.
const CALLS: usize = 8;

/// The build of the native app the site offers (download/qbix.json, beside its APK), if any.
async fn offered_build() -> Option<Value> {
    let offer = parse(&tokio::fs::read(web::directory().join("download/qbix.json")).await.ok()?)?["build"].take();
    Some(offer).filter(|build| !build.is_null())
}

/// What a gzipped message holds, at most `limit` bytes of it.
fn unzip(data: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    MultiGzDecoder::new(data).take(limit as u64 + 1).read_to_end(&mut out).ok()?;
    (out.len() <= limit).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sockets_are_capped_by_address_and_ipv6_by_its_64() {
        let sockets = Sockets::default();
        let ip = |text: &str| key(text.parse().unwrap());
        let (a, other) = (ip("2001:db8:1:2::1"), ip("2001:db8:1:3::1"));
        assert_eq!(a, ip("2001:db8:1:2:ffff::9"));
        let mut own: Vec<_> = (0..MAX_PER_IP).map(|_| sockets.open(a, false).unwrap()).collect();
        assert!(sockets.open(a, false).is_none());
        let elsewhere = sockets.open(other, false).unwrap();
        let mut anonymous: Vec<_> = (0..MAX_ANONYMOUS_PER_IP).map(|_| sockets.open(a, true).unwrap()).collect();
        assert!(sockets.open(a, true).is_none());
        // A closed socket frees its place.
        own.pop();
        anonymous.pop();
        assert!(sockets.open(a, false).is_some() && sockets.open(a, true).is_some());
        // Everything closed, nothing is left behind.
        drop((own, anonymous, elsewhere));
        assert_eq!(*sockets.0.lock().unwrap(), Default::default());
        sockets.0.lock().unwrap().0.all = MAX;
        assert!(sockets.open(other, false).is_none());
    }

    #[test]
    fn a_gzipped_message_is_bounded() {
        let zipped = crate::http::gzip(&[b'a'; 1000]);
        assert_eq!(unzip(&zipped, 1000).unwrap().len(), 1000);
        assert!(unzip(&zipped, 999).is_none() && unzip(b"plain", 1000).is_none());
        // Written in several parts, it is whole; anything else behind it is refused.
        assert_eq!(unzip(&zipped.repeat(2), 2000).unwrap().len(), 2000);
        assert!(unzip(&zipped.repeat(2), 1999).is_none() && unzip(&[&zipped[..], b"tail"].concat(), 2000).is_none());
    }
}
