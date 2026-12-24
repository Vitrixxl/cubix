//! The web administration is opened with a token generated inside the container (`cubix-api admin-token`), whose SHA-256
//! alone is stored in `admin_access`. Sessions opened with it name its `version`, so replacing or revoking the token ends
//! them at once.
//!
//! `CUBIX_ADMIN_PASSWORD` no longer opens the administration: it only authorizes the mobile APK and over-the-air uploads
//! that `scripts/deploy.ts` sends (see release.rs).

use crate::{
    AppState,
    accounts::{DAY_MS, digest, now, random, random_token},
    activity::Actor,
    admin_data::{self, Query, user_id},
    api::string,
    coaching,
    db::{exec, one},
    error::{ApiError, Result, fail},
    http::{Req, Res, accepts, answer, error_answer, plain, query, set, text},
    tournament,
    value::{Value, json, parse},
    ws::{self, Closed, Message, Ws},
};
use argon2::Argon2;
use hyper::{StatusCode, header};
use rusqlite::{Connection, params};
use std::{net::IpAddr, time::Duration};
use tokio::{
    sync::{Semaphore, broadcast::error::RecvError, watch},
    time::{Instant, interval_at, sleep_until},
};

pub struct Admin {
    /// The salt and the Argon2 hash of `CUBIX_ADMIN_PASSWORD`, for mobile uploads only.
    upload: Option<([u8; 16], [u8; 32])>,
    /// Argon2 runs at most two at a time, so a burst of guesses cannot exhaust memory.
    permits: Semaphore,
    sockets: Semaphore,
    /// An administrator signed out.
    revoked: watch::Sender<()>,
}

/// The largest body of an administration request.
pub const BODY_MAX: usize = 4096;
const DISABLED: &str = "Run `cubix-api admin-token` in the container to enable administration";

/// Replaces the admin token: returns the new one, stores only its digest and signs every admin session out. Used by
/// `cubix-api admin-token`, possibly while the server runs.
pub fn rotate(db: &Connection) -> Result<String> {
    // 256 random bits, hexadecimal so the token is URL-safe.
    let token = format!("cbx_admin_{}", random_token());
    let tx = db.unchecked_transaction()?;
    db.execute_batch("DELETE FROM admin_access; DELETE FROM admin_tokens;")?;
    exec(db, "INSERT INTO admin_access(id,digest,version,created_at) VALUES(1,?,?,?)", params![digest(&token), random_token(), now()])?;
    tx.commit()?;
    Ok(token)
}

/// Disables the administration: no token, no admin session. Returns whether a token existed.
pub fn disable(db: &Connection) -> Result<bool> {
    let tx = db.unchecked_transaction()?;
    let deleted = exec(db, "DELETE FROM admin_access", [])?;
    exec(db, "DELETE FROM admin_tokens", [])?;
    tx.commit()?;
    Ok(deleted > 0)
}

/// The admin token's digest and version, once there is one.
async fn access(state: &'static AppState) -> Result<Option<Value>> {
    state.db.read(|db| one(db, "SELECT digest,version FROM admin_access WHERE id=1", [])).await
}

/// A comparison whose time does not depend on where the inputs differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |all, (x, y)| all | (x ^ y)) == 0
}

/// A refused admin request answers 503 instead while the administration is disabled. Only refusals look it up: a valid
/// session implies the token it was opened with.
async fn refused(state: &'static AppState, refusal: ApiError) -> ApiError {
    if matches!(access(state).await, Ok(None)) { ApiError::new(503, DISABLED) } else { refusal }
}

/// Argon2id, 19 MiB, two passes, one lane.
fn argon(password: &str, salt: &[u8]) -> std::result::Result<[u8; 32], argon2::Error> {
    let mut hash = [0; 32];
    Argon2::default().hash_password_into(password.as_bytes(), salt, &mut hash).map(|()| hash)
}

impl Admin {
    pub fn new() -> std::result::Result<Self, String> {
        let password = std::env::var("CUBIX_ADMIN_PASSWORD").unwrap_or_default();
        if (1..12).contains(&password.len()) {
            return Err("CUBIX_ADMIN_PASSWORD must contain at least 12 characters".into());
        }
        Self::with(&password).map_err(|error| error.to_string())
    }

    pub fn with(password: &str) -> std::result::Result<Self, argon2::Error> {
        let salt = random();
        let upload = if password.is_empty() { None } else { Some((salt, argon(password, &salt)?)) };
        Ok(Self { upload, permits: Semaphore::new(2), sockets: Semaphore::new(32), revoked: watch::channel(()).0 })
    }

    pub fn upload_configured(&self) -> bool {
        self.upload.is_some()
    }

    /// Checks `CUBIX_ADMIN_PASSWORD` for the mobile uploads of `scripts/deploy.ts`, never for the web administration.
    pub async fn verify_upload(&self, password: String) -> Result<bool> {
        let Some((salt, hash)) = self.upload else { return Ok(false) };
        let Ok(_permit) = self.permits.try_acquire() else { return fail(429, "Try again shortly") };
        let given = tokio::task::spawn_blocking(move || argon(&password, &salt)).await.map_err(ApiError::internal)?;
        Ok(given.is_ok_and(|given| same(&given, &hash)))
    }
}

/// The session's token.
fn cookie(req: &Req) -> Option<&str> {
    let token = req.header(header::COOKIE).split(';').find_map(|item| item.trim().strip_prefix("cubix_admin="))?;
    (token.len() == 64 && token.bytes().all(|c| c.is_ascii_hexdigit())).then_some(token)
}

fn cookie_header(req: &Req, value: &str, age: i64) -> String {
    let secure = if req.header(header::ORIGIN).starts_with("https://") { "; Secure" } else { "" };
    format!("cubix_admin={value}; Path=/api/admin; HttpOnly; SameSite=Strict; Max-Age={age}{secure}")
}

fn same_origin(req: &Req) -> Result<()> {
    let Some(origin) = req.head.headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return Ok(()) };
    let authority = origin.strip_prefix("https://").or_else(|| origin.strip_prefix("http://"));
    let host = Some(req.header(header::HOST)).filter(|host| !host.is_empty());
    if authority == host { Ok(()) } else { fail(403, "Origin not allowed") }
}

pub async fn dispatch(state: &'static AppState, mut req: Req) -> Res {
    let body = match req.read(BODY_MAX).await {
        Ok(body) => body,
        Err(res) => return res,
    };
    let (mut cookie, mut actor) = (None, None);
    let result = respond(state, &req, &body, &mut cookie, &mut actor).await;
    let mut res = answer(accepts(&req.head.headers, "gzip"), result.map(Into::into)).await;
    if let Some(cookie) = cookie {
        set(&mut res, header::SET_COOKIE, &cookie);
    }
    if let Some(actor) = actor {
        res.extensions_mut().insert(actor);
    }
    res
}

/// Answers an admin request, with the session's cookie to set, and the account acted on, if any.
async fn respond(state: &'static AppState, req: &Req, bytes: &[u8], set_cookie: &mut Option<String>, actor: &mut Option<Actor>) -> Result<Value> {
    let (path, method) = (req.path(), req.method());
    if method != "GET" && method != "HEAD" {
        same_origin(req)?;
    }
    let body = || parse(bytes).ok_or_else(ApiError::validation);
    if path == "/api/admin/login" && method == "POST" {
        let Some(access) = access(state).await? else { return fail(503, DISABLED) };
        // Attempts share the admin rate limit (traffic.rs); failures are logged as important.
        let body = body()?;
        let supplied = string(&body, "token", 1, 256)?;
        if !same(digest(supplied.trim()).as_bytes(), access["digest"].text().as_bytes()) {
            return fail(401, "Incorrect admin token");
        }
        let token = random_token();
        let (key, expires) = (digest(&token), now() + DAY_MS);
        let open = move |db: &Connection| {
            exec(db, "DELETE FROM admin_tokens WHERE expires_at<=? OR password_version!=?", params![now(), access["version"]])?;
            exec(db, "INSERT INTO admin_tokens(token_hash,expires_at,password_version) VALUES(?,?,?)", params![key, expires, access["version"]])
        };
        state.db.call(open).await?;
        *set_cookie = Some(cookie_header(req, &token, 86400));
        return Ok(json!({"expiresAt": expires}));
    }
    let Some(token) = cookie(req) else {
        return Err(refused(state, ApiError::new(401, "Admin sign-in required")).await);
    };
    let expires = match session(state, token).await {
        Ok(expires) => expires,
        Err(error) => return Err(refused(state, error).await),
    };
    if path == "/api/admin/session" && method == "GET" {
        return Ok(json!({"expiresAt": expires}));
    }
    if path == "/api/admin/logout" && method == "POST" {
        let key = digest(token);
        state.db.call(move |db| exec(db, "DELETE FROM admin_tokens WHERE token_hash=?", [key])).await?;
        state.admin.revoked.send_replace(());
        *set_cookie = Some(cookie_header(req, "", 0));
        return Ok(json!({"ok": true}));
    }
    let parts: Vec<&str> = path.trim_start_matches("/api/admin/").split('/').collect();
    let number = |text: &str| text.parse::<i64>().map_err(|_| ApiError::validation());
    match (method, &parts[..]) {
        ("GET", ["overview"]) => admin_data::overview(state).await,
        ("GET", [list @ ("requests" | "ips" | "users")]) => {
            let query = query(req.query());
            let query = Query::new(&query)?;
            match *list {
                "requests" => admin_data::requests(state, &query).await,
                "ips" => admin_data::ips(state, &query).await,
                _ => admin_data::users(state, &query).await,
            }
        }
        ("GET", ["users", id]) => admin_data::user(state, user_id(id)?).await,
        ("GET", ["coaching"]) => state.db.read(coaching::admin_overview).await,
        ("POST", ["coaching", "applications", id, decision @ ("approve" | "reject")]) => {
            let (id, approve) = (number(id)?, *decision == "approve");
            state.db.call(move |db| coaching::decide(db, id, approve)).await
        }
        ("POST", ["coaching", "coaches", id, change @ ("enable" | "disable")]) => {
            let (id, active) = (user_id(id)?, *change == "enable");
            state.db.call(move |db| coaching::set_active(db, &id, active)).await
        }
        // Tournaments open to every account: the administration creates and runs them.
        ("GET", ["tournaments"]) => state.db.read(tournament::admin_list).await,
        ("GET", ["tournaments", id]) => {
            let id = number(id)?;
            state.db.read(move |db| tournament::detail(db, id, "")).await
        }
        ("POST", ["tournaments"]) => {
            let body = body()?;
            state.db.call(move |db| tournament::create(db, state, &body, None, None)).await
        }
        ("POST", ["tournaments", id, change @ ("start" | "cancel")]) => {
            let (id, start) = (number(id)?, *change == "start");
            let change = move |db: &Connection| {
                if start { tournament::start(db, state, id)? } else { tournament::cancel(db, state, id)? }
                tournament::detail(db, id, "")
            };
            state.db.call(change).await
        }
        ("DELETE", ["tournaments", id]) => {
            let id = number(id)?;
            state.db.call(move |db| tournament::delete(db, state, id)).await
        }
        ("POST", ["matches", id, "award"]) => {
            let (id, body) = (number(id)?, body()?);
            state.db.call(move |db| tournament::award(db, state, id, string(&body, "winner", 1, 64)?)).await
        }
        ("POST", ["users", id, "revoke"]) | ("DELETE", ["users", id]) => {
            let id = user_id(id)?;
            let value = if method == "POST" { admin_data::revoke(state, id.clone()).await? } else { admin_data::delete(state, id.clone()).await? };
            // The log names the account acted on, without counting it as the account's activity.
            *actor = Some(Actor { user: id, token: None, seen: false });
            Ok(value)
        }
        _ => fail(404, "Unknown admin route"),
    }
}

/// When the session `token` opens ends. Only sessions opened with the current admin token are valid.
async fn session(state: &'static AppState, token: &str) -> Result<i64> {
    let token = digest(token);
    let sql = "SELECT t.expires_at FROM admin_tokens t JOIN admin_access a ON a.version=t.password_version WHERE t.token_hash=? AND t.expires_at>?";
    let row = state.db.read(move |db| one(db, sql, params![token, now()])).await?;
    row.and_then(|row| row["expires_at"].as_i64()).ok_or(ApiError::new(401, "Admin session expired"))
}

/// Why a request is no WebSocket handshake.
fn rejection(req: &Req) -> Option<(StatusCode, &'static str)> {
    let header = |name| text(&req.head.headers, name).to_lowercase();
    let why = if req.method() != "GET" {
        return Some((StatusCode::METHOD_NOT_ALLOWED, "Request method must be `GET`"));
    } else if !header(header::CONNECTION).contains("upgrade") {
        "Connection header did not include 'upgrade'"
    } else if header(header::UPGRADE) != "websocket" {
        "`Upgrade` header did not include 'websocket'"
    } else if !req.head.headers.contains_key(header::SEC_WEBSOCKET_KEY) {
        "`Sec-WebSocket-Key` header missing"
    } else if header(header::SEC_WEBSOCKET_VERSION) != "13" {
        "`Sec-WebSocket-Version` header did not include '13'"
    } else {
        return None;
    };
    Some((StatusCode::BAD_REQUEST, why))
}

pub async fn upgrade(state: &'static AppState, mut req: Req) -> Res {
    if let Some((status, why)) = rejection(&req) {
        return plain(status, why);
    }
    let opened = async {
        same_origin(&req)?;
        let Some(token) = cookie(&req) else { return fail(401, "Admin sign-in required") };
        let expires = session(state, token).await?;
        let Ok(place) = state.admin.sockets.try_acquire() else { return fail(429, "Too many admin connections") };
        Ok((token.to_owned(), expires, place))
    };
    let (token, expires, place) = match opened.await {
        Ok(opened) => opened,
        Err(error) => return error_answer(&error),
    };
    let (ip, upgraded) = (req.ip, ws::upgrade(&mut req));
    let (res, upgrade) = match upgraded {
        Ok(upgraded) => upgraded,
        Err(res) => return res,
    };
    tokio::spawn(async move {
        let _place = place;
        if let Some(mut ws) = Ws::open(upgrade, BODY_MAX).await
            && let Some((code, reason)) = live(&mut ws, state, &token, expires, ip).await
        {
            ws.close(code, &reason).await;
        }
    });
    res
}

/// The live socket tells the administration when to refetch, without data: `changed` at most every 500 ms while requests
/// other than its own arrive, and each newly stored important request as `/api/admin/requests` lists it. Nothing is sent
/// while the subscription is paused. Returns the close frame to end with; none when the peer is gone.
async fn live(ws: &mut Ws, state: &'static AppState, token: &str, expires: i64, ip: IpAddr) -> Option<(u16, String)> {
    let end = |code, reason: &str| Some((code, reason.to_owned()));
    let (mut updates, mut important, mut revoked) = (state.traffic.subscribe(), state.traffic.log.subscribe(), state.admin.revoked.subscribe());
    let start = Instant::now();
    let deadline = start + Duration::from_millis((expires - now()).max(0) as u64);
    let mut heartbeat = interval_at(start + Duration::from_secs(30), Duration::from_secs(30));
    // Sign-outs in this process arrive on `revoked`; a token replaced or revoked by the CLI, or a session ended in the
    // database, is noticed by checking the session again while open.
    let mut recheck = interval_at(start + Duration::from_secs(1), Duration::from_secs(1));
    let (mut last_pong, mut next_send) = (start, start);
    let (mut streaming, mut pending) = (false, false);
    let changed = json!({"type": "changed"}).to_bytes();
    loop {
        let check = tokio::select! {
            () = sleep_until(deadline) => return end(4001, "Admin session expired"),
            Ok(()) = revoked.changed() => true,
            _ = recheck.tick() => true,
            _ = heartbeat.tick() => {
                if last_pong.elapsed() > Duration::from_secs(60) || !ws.ping().await {
                    return None;
                }
                false
            }
            Ok(()) = updates.changed() => {
                pending |= streaming;
                false
            }
            row = important.recv() => match row {
                Ok(row) if streaming && !ws.text(&json!({"type": "important", "data": row}).to_bytes()).await => return None,
                // No log any more: nothing else will come.
                Err(RecvError::Closed) => return None,
                _ => false,
            },
            () = sleep_until(next_send), if pending => {
                pending = false;
                if !ws.text(&changed).await {
                    return None;
                }
                next_send = Instant::now() + Duration::from_millis(500);
                false
            }
            message = ws.next() => {
                let message = match message {
                    Ok(message) => message,
                    Err(Closed(why)) => return why,
                };
                if !state.traffic.allow(ip, "/api/admin/live", true) {
                    return end(1008, "Message rate limit exceeded");
                }
                let text = match message {
                    Message::Pong => {
                        last_pong = Instant::now();
                        continue;
                    }
                    Message::Ping(payload) => {
                        if !ws.pong(&payload).await {
                            return None;
                        }
                        continue;
                    }
                    Message::Text(text) => text,
                    Message::Binary(_) => return end(1008, "Invalid message"),
                };
                let Some(body) = parse(&text) else { return end(1008, "Invalid message") };
                // `filters` remain part of the protocol, bounded, but views fetch their own data.
                let Some(filters) = body["filters"].as_object().filter(|filters| filters.iter().all(|(_, v)| v.as_str().is_some())) else {
                    return end(1008, "Invalid filters");
                };
                let bounded = filters.len() <= 8 && filters.iter().all(|(k, v)| k.len() <= 20 && v.text().len() <= 100);
                let Some(live) = body["live"].as_bool().filter(|_| bounded && body["type"] == "subscribe") else {
                    return end(1008, "Invalid subscription");
                };
                // Subscribing or resuming asks for one refetch, so nothing missed while paused.
                (streaming, pending) = (live, live);
                false
            }
        };
        if check && session(state, token).await.is_err() {
            return end(4001, "Admin session revoked");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        db::tests::TempDir,
        http::tests::{bytes, request},
    };

    #[tokio::test]
    async fn the_token_opens_sessions_until_replaced() {
        let dir = TempDir::new();
        let state = AppState::test_with(&dir, |_| {});
        let ask = async |method: &str, path: &str, headers: &[(&str, &str)], body: &str| {
            let mut res = dispatch(state, request(method, path, headers, body)).await;
            let cookie = text(res.headers(), header::SET_COOKIE).split(';').next().unwrap_or("").to_owned();
            (res.status().as_u16(), parse(&bytes(&mut res)).unwrap(), cookie)
        };
        let (status, refusal, _) = ask("GET", "/api/admin/session", &[], "").await;
        assert_eq!((status, refusal["error"].text()), (503, DISABLED));
        let token = state.db.call(rotate).await.unwrap();
        assert_eq!(ask("GET", "/api/admin/session", &[], "").await.0, 401);
        assert_eq!(ask("POST", "/api/admin/login", &[], r#"{"token":"wrong"}"#).await.0, 401);
        let login = json!({"token": token}).to_string();
        assert_eq!(ask("POST", "/api/admin/login", &[("origin", "https://evil.test"), ("host", "qbix.test")], &login).await.0, 403);
        let (status, _, cookie) = ask("POST", "/api/admin/login", &[], &login).await;
        assert_eq!((status, cookie.len()), (200, "cubix_admin=".len() + 64));
        let signed: &[(&str, &str)] = &[("cookie", &cookie)];
        assert_eq!(ask("GET", "/api/admin/session", signed, "").await.0, 200);
        assert_eq!(ask("GET", "/api/admin/nothing", signed, "").await.0, 404);
        // A new token ends the sessions of the one before.
        state.db.call(rotate).await.unwrap();
        assert_eq!(ask("GET", "/api/admin/session", signed, "").await.0, 401);
        assert!(state.db.call(disable).await.unwrap() && !state.db.call(disable).await.unwrap());
    }

    #[tokio::test]
    async fn the_upload_password_is_checked() {
        let admin = Admin::with("long enough password").unwrap();
        assert!(admin.verify_upload("long enough password".into()).await.unwrap());
        assert!(!admin.verify_upload("another password".into()).await.unwrap());
        assert!(!Admin::with("").unwrap().upload_configured());
    }
}
