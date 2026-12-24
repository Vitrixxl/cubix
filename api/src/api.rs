//! The API's routes answered in JSON: who asks, under which limits, and what they get.

use crate::{
    AppState,
    accounts::{self, Key, by_username, now, public},
    activity::Actor,
    catalog::List,
    coaching, connect, daily,
    db::{all, cell, exec, one, required},
    error::{ApiError, Result, fail},
    google,
    http::{Reply, Req, Res, answer, error_answer, query},
    journey, practice, release, social, stats, survey, sync, tournament,
    traffic::{Bucket, key, route_path},
    value::{Map, Value, hundredths, json, parse},
    wca, wca_auth,
};
use hyper::header;
use rusqlite::{Connection, params};
use std::{
    cell::Cell,
    collections::HashMap,
    sync::{Mutex, PoisonError},
};
use tokio::sync::Semaphore;

/// The text at `key`, of `min` to `max` characters.
pub fn string<'a>(body: &'a Value, key: &str, min: usize, max: usize) -> Result<&'a str> {
    body[key].as_str().filter(|s| (min..=max).contains(&s.chars().count())).ok_or_else(ApiError::validation)
}

/// The text at `key`, one of these.
pub fn choice<'a>(body: &'a Value, key: &str, allowed: &[&str]) -> Result<&'a str> {
    string(body, key, 0, 32).ok().filter(|s| allowed.contains(s)).ok_or_else(ApiError::validation)
}

/// The text at `key`; none when it is absent or null.
fn optional<'a>(body: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match &body[key] {
        Value::Null => Ok(None),
        value => value.as_str().map(Some).ok_or_else(ApiError::validation),
    }
}

/// A text as edited: absent, cleared (`null` or blank: `Some(None)`) or trimmed, of at most `max` characters.
fn edit<'a>(body: &'a Value, key: &str, max: usize) -> Result<Option<Option<&'a str>>> {
    match body.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(_) => string(body, key, 0, max).map(|s| Some(Some(s.trim()).filter(|s| !s.is_empty()))),
    }
}

/// The most characters of a solve's note, of its turns, and of a session's name.
const COMMENT: usize = 500;
const SOLUTION: usize = 10_000;
const NAME: usize = 60;

/// A row's id in a path: a whole number from 1.
pub fn row_id(text: &str) -> Option<u64> {
    text.parse().ok().filter(|id| *id > 0 && !text.starts_with('+'))
}

/// A learned case as clients read it: its algorithms as a list.
pub fn learned_row(mut row: Value) -> Value {
    row["algs"] = parse(row["algs"].text().as_bytes()).unwrap_or_else(|| json!([]));
    row
}

/// A solve as the API gives it, its splits a list rather than the table's JSON text.
pub fn solve_row(mut row: Value) -> Result<Value> {
    if !row["splits"].is_null() {
        row["splits"] = sync::json_column(&row["splits"], "null")?;
    }
    Ok(row)
}

fn session_row(mut row: Value) -> Result<Value> {
    row["case_ids"] = sync::json_column(&row["case_ids"], "[]")?;
    Ok(row)
}

/// A solve timed in phases (src/client/lib/phases.ts): absent, or when each phase but the last ended, in milliseconds
/// from the start, rising and within the solve, 1 to 7 of them; kept as JSON text.
fn splits(body: &Value, time: f64) -> Result<Option<String>> {
    if body["splits"].is_null() {
        return Ok(None);
    }
    let list = body["splits"].items();
    let mut last = 0.;
    let split = |v: &Value| {
        let at = v.as_f64().filter(|at| *at > last && *at < time)?;
        last = at;
        Some(at.round() as i64)
    };
    let splits: Option<Vec<i64>> = list.iter().map(split).collect();
    let splits = splits.filter(|s| (1..=7).contains(&s.len())).ok_or_else(ApiError::validation)?;
    Ok(Some(json!(splits).to_string()))
}

/// A Fewest Moves solve's move count (0 to 200), a Multi-Blind one's cubes solved and attempted (2 to 40, as the app
/// offers them); each absent or null, and refused on another solve mode.
fn result(body: &Value, mode: &str) -> Result<[Option<i64>; 3]> {
    let count = |key: &str, low: i64, high: i64| match &body[key] {
        Value::Null => Ok(None),
        v => v.as_f64().filter(|f| f.fract() == 0. && (low as f64..=high as f64).contains(f)).map(|f| Some(f as i64)).ok_or_else(ApiError::validation),
    };
    let moves = count("moves", 0, 200)?;
    let attempted = count("cubesAttempted", 2, 40)?;
    let solved = count("cubesSolved", 0, attempted.unwrap_or(0))?;
    let fits = (moves.is_none() || mode == "fewest-moves") && (attempted.is_none() || mode == "multi-blind") && solved.is_some() == attempted.is_some();
    if fits { Ok([moves, solved, attempted]) } else { Err(ApiError::validation()) }
}

/// The most solves an account keeps, years of daily practice; the server's card is shared.
const MAX_SOLVES: i64 = 200_000;

/// Attempts counted by key (a client signing in, an account deleting itself), over a quarter of an hour.
#[derive(Default)]
pub struct Attempts(Mutex<HashMap<String, (u32, i64)>>);

impl Attempts {
    /// Counts an attempt under `key`: past `most` within 15 minutes, it is refused.
    pub fn count(&self, key: String, most: u32) -> Result<()> {
        let now = now();
        let mut attempts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        attempts.retain(|_, (_, until)| *until >= now);
        if attempts.len() >= 10_000 && !attempts.contains_key(&key) {
            // Full: the oldest entry goes. Refusing new keys would let a flood of names lock everyone out.
            let oldest = attempts.iter().min_by_key(|(_, (_, until))| *until).map(|(key, _)| key.clone());
            oldest.and_then(|key| attempts.remove(&key));
        }
        let (count, _) = attempts.entry(key).or_insert((0, now + 15 * 60_000));
        *count += 1;
        if *count > most { fail(429, "Too many attempts. Try again in 15 minutes.") } else { Ok(()) }
    }
}

/// Per-account allowances for writes a free account could otherwise repeat at will (solves, messages): buckets as
/// traffic.rs keeps per client.
#[derive(Default)]
pub struct Allowances {
    buckets: Mutex<HashMap<String, Bucket>>,
    /// How many solves an account may still add before its solves are counted again.
    room: Mutex<HashMap<String, i64>>,
}

impl Allowances {
    /// Takes a token from the bucket `key` (a kind and an account), which holds `cap` refilled over `seconds`.
    pub fn allow(&self, key: String, cap: f64, seconds: f64) -> bool {
        let mut buckets = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
        if buckets.len() >= 10_000 && !buckets.contains_key(&key) {
            // An hour idle refills every bucket: forgetting it changes nothing.
            buckets.retain(|_, bucket| now() - bucket.at <= 3_600_000);
        }
        buckets.entry(key).or_insert_with(|| Bucket::new(cap)).allow(cap, seconds)
    }

    /// Whether `uid` may keep one more solve of the `most` an account holds. Counting them reads the account's whole index,
    /// on the connection that writes: it is done once, then again when the room it found is used up, so a solve deleted or
    /// rolled back since is seen before anything is refused.
    fn solve(&self, db: &Connection, uid: &str, most: i64) -> Result<bool> {
        let mut room = self.room.lock().unwrap_or_else(PoisonError::into_inner);
        if room.get(uid).is_none_or(|left| *left <= 0) {
            if room.len() >= 10_000 {
                room.clear();
            }
            room.insert(uid.into(), most - accounts::count(db, "SELECT count(*) FROM solves WHERE user_id=?", [uid])?);
        }
        Ok(room.get_mut(uid).is_some_and(|left| {
            *left -= 1;
            *left >= 0
        }))
    }

    /// Gives back what writes took that were then undone.
    pub fn give_back(&self, key: &str, tokens: u32) {
        if let Some(bucket) = self.buckets.lock().unwrap_or_else(PoisonError::into_inner).get_mut(key) {
            bucket.tokens += f64::from(tokens);
        }
    }
}

/// A shared solve's id, 10 random letters and digits (59 bits), the link's only key.
fn shared_id() -> String {
    const LETTERS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    (0..10).map(|_| LETTERS[accounts::random_below(LETTERS.len())] as char).collect()
}

/// The public link to a solve of `uid`'s: a copy of it as it is now, with its owner's name; sharing it again unchanged
/// gives the same link.
fn share_solve(db: &Connection, uid: &str, solve: &str) -> Result<Value> {
    let columns = "s.time_ms,s.penalty,s.scramble,s.solution,s.comment,s.memo_ms,s.moves,s.cubes_solved,s.cubes_attempted,s.puzzle_id,s.cube_size,s.solve_mode,s.scramble_type,s.created_at,u.username";
    let sql = format!("SELECT {columns} FROM solves s JOIN users u ON u.id=s.user_id WHERE s.id=? AND s.user_id=?");
    let row = required(db, &sql, [solve, uid], "Unknown solve")?;
    if !practice::is_puzzle(row["puzzle_id"].text()) {
        return fail(404, "Unknown solve");
    }
    // Only Fewest Moves and Multi-Blind have these: a timed solve's copy stays as it was.
    let members = row.into_object().unwrap_or_default().into_members();
    let kept = members.into_iter().filter(|(key, value)| !value.is_null() || !matches!(key.as_ref(), "moves" | "cubes_solved" | "cubes_attempted"));
    let copy = Value::from(Map::from_sorted(kept.collect())).to_string();
    let same = cell(db, "SELECT id FROM shared_solves WHERE solve_id=? AND solve=?", [solve, &copy])?;
    if !same.is_null() {
        return Ok(json!({"token": same}));
    }
    let id = shared_id();
    exec(db, "INSERT INTO shared_solves(id,user_id,solve_id,solve) VALUES(?,?,?,?)", [&id, uid, solve, &copy])?;
    Ok(json!({"token": id}))
}

/// A shared solve, as it was shared, for anyone holding its link.
pub fn shared_solve(db: &Connection, id: &str) -> Result<Value> {
    let row = required(db, "SELECT solve FROM shared_solves WHERE id=?", [id], "Unknown solve")?;
    sync::json_column(&row["solve"], "")
}

/// The body's `username`, lower-cased: 3–24 letters, numbers or underscores.
fn username(body: &Value) -> Result<String> {
    // Each letter's one lower-case letter: a Turkish `İ` is an `i`, without the dot a text would keep.
    let name: String = string(body, "username", 3, 24)?.trim().chars().filter_map(|c| c.to_lowercase().next()).collect();
    let valid = name.len() >= 3 && name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_');
    if valid { Ok(name) } else { fail(400, "Use 3–24 letters, numbers or underscores for your username.") }
}

/// Whether development and tests may sign in with a bare username.
fn dev_login() -> bool {
    std::env::var("CUBIX_DEV_LOGIN").is_ok_and(|v| v == "1")
}

fn google_client() -> Option<String> {
    std::env::var("CUBIX_GOOGLE_CLIENT_ID").ok().filter(|id| !id.is_empty())
}

/// Signs in with Google (its ID token); it creates the account the first time.
async fn google_sign_in(state: &'static AppState, client: &str, body: &Value) -> Result<Value> {
    let credential = string(body, "credential", 1, 4096)?.to_owned();
    // Each sign-in may create an account: thirty per client every 15 minutes (a family or a class behind one address).
    state.attempts.count(format!("google@{client}"), 30)?;
    let verify = move || google::verify(&credential, &google_client().unwrap_or_default());
    let claims = tokio::task::spawn_blocking(verify).await.map_err(ApiError::internal)??;
    let open = move |db: &Connection| {
        let response = accounts::open(db, Key::Google(&claims.sub), &accounts::name(&claims.name))?;
        // Kept up to date at each sign-in, for the administration only.
        exec(db, "UPDATE users SET email=nullif(?,''),name=nullif(?,'') WHERE google_sub=?", [&claims.email, &claims.name, &claims.sub])?;
        Ok(response)
    };
    state.db.call(open).await
}

/// The API's JSON bodies stay under `BODY_MAX`; a signed-in sync push may carry `SYNC_MAX`. Bodies above `SMALL_BODY` are
/// read and decoded a few at a time (`LARGE_BODIES`): decoded JSON takes many times its size, `[0,0,…]` about 20.
const BODY_MAX: usize = 256 * 1024;
pub const SYNC_MAX: usize = 2 * 1024 * 1024;
const SMALL_BODY: u64 = 64 * 1024;

static LARGE_BODIES: Semaphore = Semaphore::const_new(4);

pub async fn dispatch(state: &'static AppState, mut req: Req) -> Res {
    let (mut limit, mut _slot) = (BODY_MAX, None);
    // A body in chunks has no announced length.
    let length = req.length();
    if length.is_none_or(|n| n > SMALL_BODY) {
        // Only an account sends a large body: strangers never hold one of the few slots.
        // ponytail: one pool for every account; a slot per account if a signed-in one ever hogs them.
        let token = req.header(header::AUTHORIZATION).to_owned();
        if let Err(error) = state.db.read(move |db| accounts::signed_in(db, &token)).await {
            return error_answer(&error);
        }
        if length.is_none_or(|n| n > BODY_MAX as u64) && req.method() == "POST" && route_path(req.path()) == b"sync" {
            limit = SYNC_MAX;
        }
        _slot = LARGE_BODIES.acquire().await.ok();
    }
    let body = match req.read(limit).await {
        Ok(body) => body,
        Err(res) => return res,
    };
    let zip = crate::http::accepts(&req.head.headers, "gzip");
    let mut actor = None;
    let result = respond(state, &req, &body, &mut actor).await;
    if let (Ok(Reply::Json(value)), None) = (&result, &actor)
        && let Some(user) = value["user"]["id"].as_str()
    {
        // Sign-in returns the account it opened.
        actor = Some(Actor { user: user.into(), token: None, seen: true });
    }
    let mut res = answer(zip, result).await;
    // The account a request concerns, for the request log and the activity.
    if let Some(actor) = actor {
        res.extensions_mut().insert(actor);
    }
    res
}

async fn respond(state: &'static AppState, req: &Req, bytes: &[u8], actor: &mut Option<Actor>) -> Result<Reply> {
    let path = String::from_utf8(route_path(req.path())).map_err(|_| ApiError::validation())?;
    let body = if bytes.is_empty() { json!({}) } else { parse(bytes).ok_or_else(ApiError::validation)? };
    let mut query = query(req.query());
    let token = req.header(header::AUTHORIZATION).to_owned();
    let client = || key(req.ip).to_string();
    match (req.method(), path.as_str()) {
        ("POST", "auth/google") => return google_sign_in(state, &client(), &body).await.map(Reply::from),
        ("POST", "auth/dev") => {
            if !dev_login() {
                return fail(404, "Not found");
            }
            let name = username(&body)?;
            return state.db.call(move |db| accounts::open(db, Key::Name, &name)).await.map(Reply::from);
        }
        // The WCA's sign-in (wca_auth.rs): its page asked, then its outcome redeemed.
        ("POST", "auth/wca/start") => return wca_auth::start(state, &client(), token, &body).await.map(Reply::from),
        ("POST", "auth/wca/finish") => return wca_auth::finish(state, token, &body).await.map(Reply::from),
        // The native app's sign-in through the browser (connect.rs): a code, the page's session left under it, the app
        // taking it.
        ("POST", "auth/app/start") => return connect::start(state, &client()).map(Reply::from),
        ("POST", "auth/app/approve") => return connect::approve(state, token, &body).await.map(Reply::from),
        ("POST", "auth/app/finish") => return connect::finish(state, &body).map(Reply::from),
        // The account deleted by its owner: everything it holds goes at once (`admin_data::purge`).
        ("POST", "account/delete") => {
            let user = state.db.read(move |db| accounts::signed_in(db, &token)).await?;
            let id = user["id"].text();
            state.attempts.count(format!("delete:{id}"), 10)?;
            crate::admin_data::delete(state, id.to_owned()).await?;
            return Ok(json!({"ok": true}).into());
        }
        // The research survey's answers (survey.rs), anonymous and outside the accounts.
        ("GET", "survey") => return survey::read(state).await.map(Reply::from),
        ("POST", "survey") => return survey::save(state, &client(), &body).await.map(Reply::from),
        ("GET", "health") => return Ok(json!({"ok": true}).into()),
        // What the sign-in dialog offers: Google with this client ID, the WCA, and the dev sign-in.
        ("GET", "auth/config") => return Ok(json!({"google": google_client(), "wca": state.wca_auth.configured(), "dev": dev_login()}).into()),
        ("GET", "mobile/release") => return tokio::task::spawn_blocking(release::info).await.map(Reply::from).map_err(ApiError::internal),
        ("GET", "moves") => return Ok(Reply::Kept(state.catalog.page(List::Moves, ""))),
        ("GET", "sets") => return Ok(Reply::Kept(state.catalog.page(List::Sets, &practice::filter(&query)?.puzzle))),
        ("GET", "cases") => return Ok(Reply::Kept(state.catalog.page(List::Cases, &practice::filter(&query)?.puzzle))),
        ("GET", path) => {
            let under = |prefix| path.strip_prefix(prefix).filter(|id: &&str| !id.contains('/'));
            // A solve shared by its link: what it was, by whom, for anyone holding the link.
            if let Some(id) = under("shared/").filter(|id| !id.is_empty()) {
                let id = id.to_owned();
                return state.db.read(move |db| shared_solve(db, &id)).await.map(Reply::from);
            }
            // The WCA's rankings, records, competitions and people, proxied and cached (wca.rs).
            if let Some(rest) = path.strip_prefix("wca/") {
                return wca::route(state, &client(), rest, &query).await;
            }
            if let Some(id) = under("cases/") {
                return state.catalog.case(id).map_or_else(|| fail(404, "Unknown case"), |case| Ok(case.into()));
            }
        }
        _ => {}
    }
    let method = req.method().to_owned();
    let reads = method == "GET";
    // The page that goes with an upload is read once the writer is free again: a year of solves takes it long to pack.
    let packs = !reads && path == "sync" && query.remove("packed").is_some_and(|v| v == "1");
    let after = query.get("after").and_then(|after| after.parse().ok()).unwrap_or(0);
    let run = move |db: &Connection| {
        // Looked up before the route runs, so a sign-out still names its account.
        let caller = Caller::new(db, &token)?;
        let uid = caller.id();
        // Other devices of the same account learn about committed practice changes immediately: whenever the request moved
        // the account's change feed.
        let cursor = || if uid.is_empty() || reads { Ok(0) } else { sync::cursor(db, uid) };
        let before = cursor()?;
        let result = route(db, state, &method, &path, &query, &body, &caller);
        if result.is_ok() {
            let after = cursor()?;
            if after != before {
                state.hub.notify(uid);
            }
        }
        let actor = (!uid.is_empty()).then(|| Actor { user: uid.into(), token: caller.token_hash.clone(), seen: true });
        Ok((actor, result))
    };
    // GET routes only read: they run on a read-only connection, beside the writer (a stray write fails there).
    let (who, result) = if reads { state.db.read(run).await? } else { state.db.call(run).await? };
    *actor = who;
    match (result, actor) {
        (Ok(Reply::Json(pushed)), Some(who)) if packs => {
            let uid = who.user.clone();
            state.db.read(move |db| sync::packed(db, &uid, after, &pushed)).await
        }
        (result, _) => result,
    }
}

/// Who sends a request: the digest of its bearer token and the account that token opens, resolved once per request.
#[derive(Default)]
pub struct Caller {
    token_hash: Option<String>,
    pub user: Option<Value>,
    /// The tokens its new solves took.
    pub taken: Cell<u32>,
}

impl Caller {
    pub fn new(db: &Connection, authorization: &str) -> Result<Self> {
        let token_hash = accounts::bearer_hash(authorization);
        let user = token_hash.as_ref().map_or(Ok(None), |hash| accounts::by_token_hash(db, hash))?;
        Ok(Self { token_hash, user, ..Self::default() })
    }

    /// The account's id, "" for none.
    pub fn id(&self) -> &str {
        self.user.as_ref().map_or("", |user| user["id"].text())
    }

    /// The account of that id, named after it; none for "".
    #[cfg(test)]
    pub fn of(id: &str) -> Self {
        Self { user: (!id.is_empty()).then(|| json!({"id": id, "username": id})), ..Self::default() }
    }
}

fn session(db: &Connection, id: f64, uid: &str) -> Result<Value> {
    required(db, "SELECT * FROM sessions WHERE id=? AND user_id=?", params![id, uid], "Unknown session")
}

/// A whole number from 1 to `max` in the query.
fn query_int(query: &HashMap<String, String>, key: &str, default: i64, max: i64) -> Result<i64> {
    let Some(text) = query.get(key) else { return Ok(default) };
    text.parse().ok().filter(|n| (1..=max).contains(n)).ok_or_else(ApiError::validation)
}

pub fn route(db: &Connection, state: &AppState, method: &str, path: &str, query: &HashMap<String, String>, body: &Value, caller: &Caller) -> Result<Reply> {
    if method == "POST" && path == "auth/logout" {
        if let Some(hash) = &caller.token_hash {
            exec(db, "DELETE FROM auth_tokens WHERE token_hash=?", [hash])?;
        }
        return Ok(json!({"ok": true}).into());
    }
    let parts: Vec<&str> = path.split('/').collect();
    // The daily scramble's field is open to guests; ranking asks for an account.
    if parts[0] == "daily" && parts.len() > 1 {
        return daily::route(db, method, &parts, query, body, caller).map(Reply::from);
    }
    let Some(user) = &caller.user else { return fail(401, "Please sign in again.") };
    let uid = caller.id();
    match parts[0] {
        "coaching" => return coaching::route(db, state, method, &parts[1..], query, body, user).map(Reply::from),
        "social" => return social::route(db, state, method, &parts[1..], query, body, user).map(Reply::from),
        "tournaments" | "matches" | "competition" => return tournament::route(db, state, method, &parts, body, user).map(Reply::from),
        _ => {}
    }
    let value = match (method, &parts[..]) {
        // The account's new username (a Google account starts with one made from its name), free of any other account's.
        ("POST", ["account", "username"]) => {
            let name = username(body)?;
            if by_username(db, &name)?.is_some_and(|taken| taken["id"] != uid) {
                return fail(409, "This username is taken.");
            }
            exec(db, "UPDATE users SET username=? WHERE id=?", [&name, uid])?;
            let mut user = user.clone();
            user["username"] = name.into();
            json!({"user": public(&user)})
        }
        ("GET" | "POST", ["sync"]) => {
            let after = query.get("after").map_or(Ok(0), |after| after.parse().map_err(|_| ApiError::validation()))?;
            if after < 0 {
                return Err(ApiError::validation());
            }
            let on = |key| query.get(key).is_some_and(|v| v == "1");
            if method == "GET" && !on("packed") {
                return sync::pull(db, uid, after, on("learningGroups"), on("journey")).map(Reply::from);
            }
            let result = if method == "POST" { sync::push(db, state, uid, caller, body)? } else { Value::Null };
            if on("packed") {
                return sync::packed(db, uid, after, &result);
            }
            result
        }
        ("GET", ["auth", "me"]) => public(user),
        ("GET", ["stats"]) => training_stats(db, uid, &practice::filter(query)?)?,
        ("GET", ["cases", case, "stats"]) => {
            let mode = practice::filter(query)?.solve_mode;
            let sql = "SELECT id,session_id,time_ms,penalty,comment,created_at FROM solves WHERE case_id=? AND user_id=? AND solve_mode=? ORDER BY created_at,id";
            stats::history(case, &all(db, sql, [*case, uid, &mode])?)
        }
        ("POST", ["sessions"]) => new_session(db, state, uid, body)?,
        ("PATCH", ["sessions", id]) => {
            let name = edit(body, "name", NAME)?.ok_or_else(ApiError::validation)?;
            session_row(required(db, "UPDATE sessions SET name=? WHERE id=? AND user_id=? RETURNING *", params![name, id, uid], "Unknown session")?)?
        }
        ("GET", ["sessions", id]) => {
            let Ok(id) = id.parse::<f64>() else { return fail(404, "Unknown session") };
            let mut session = session_row(session(db, id, uid)?)?;
            // The session's latest solves: one session may hold an account's whole history.
            let sql = "SELECT * FROM (SELECT * FROM solves WHERE session_id=? AND user_id=? ORDER BY created_at DESC,id DESC LIMIT 1000) ORDER BY created_at,id";
            let solves = all(db, sql, params![id, uid])?.into_iter().map(solve_row).collect::<Result<Vec<_>>>()?;
            session["solves"] = solves.into();
            session
        }
        ("GET", ["solves"]) => {
            let mode = query.get("mode").map_or("playground", String::as_str);
            if mode != "training" && mode != "playground" {
                return Err(ApiError::validation());
            }
            // Rows carry up to 12,500 characters of text each: a page stays in the tens of megabytes.
            let limit = query_int(query, "limit", 500, 1000)?;
            let filter = practice::filter(query)?;
            // Keep the optional filter out of an OR so SQLite can seek by scramble type.
            let scramble = if filter.scramble_type.is_some() { "AND s.scramble_type=?4" } else { "" };
            let sql = format!(
                "SELECT s.* FROM solves s LEFT JOIN sessions se ON se.id=s.session_id WHERE s.user_id=?1 AND s.puzzle_id=?2 AND s.solve_mode=?3 {scramble} AND COALESCE(se.mode,CASE WHEN s.case_id IS NULL THEN 'playground' ELSE 'training' END)=?5 ORDER BY s.created_at DESC,s.id DESC LIMIT ?6"
            );
            all(db, &sql, params![uid, filter.puzzle, filter.solve_mode, filter.scramble_type, mode, limit])?.into()
        }
        ("POST", ["solves"]) => new_solve(db, state, uid, body, caller)?,
        ("PATCH", ["solves", id]) => {
            // Either field may be edited on its own; the other keeps its value.
            let penalty = body.get("penalty").map(|_| choice(body, "penalty", &PENALTIES)).transpose()?;
            let (comment, solution) = (edit(body, "comment", COMMENT)?, edit(body, "solution", SOLUTION)?);
            if penalty.is_none() && comment.is_none() && solution.is_none() {
                return Err(ApiError::validation());
            }
            let sql = "UPDATE solves SET penalty=COALESCE(?,penalty),comment=CASE WHEN ? THEN ? ELSE comment END,solution=CASE WHEN ? THEN ? ELSE solution END WHERE id=? AND user_id=? RETURNING *";
            let values = params![penalty, comment.is_some(), comment.flatten(), solution.is_some(), solution.flatten(), id, uid];
            solve_row(required(db, sql, values, "Unknown solve")?)?
        }
        ("POST", ["solves", id, "share"]) => {
            if !state.allowances.allow(format!("shares:{uid}"), 30., 60.) {
                return fail(429, "Too many links at once. Try again in a minute.");
            }
            share_solve(db, uid, id)?
        }
        ("DELETE", ["solves", id]) => {
            solve_row(required(db, "DELETE FROM solves WHERE id=? AND user_id=? RETURNING *", [*id, uid], "Unknown solve")?)?
        }
        ("PUT", ["journey"]) => journey::put(db, uid, body, state.wca_auth.configured())?,
        ("PUT", ["learning-group-order"]) => order_groups(db, state, uid, body)?,
        ("GET", ["learned"]) => {
            let rows = all(db, "SELECT case_id FROM learned_cases WHERE user_id=?||'' AND learned=1 ORDER BY case_id", [uid])?;
            Value::list(rows.into_iter().map(|mut row| row["case_id"].take()))
        }
        ("GET", ["algorithm-choices"]) => algorithm_choices(db, query)?,
        ("PUT", ["learned"]) => learn(db, state, uid, body)?,
        _ => return fail(404, "Not found"),
    };
    Ok(value.into())
}

const PENALTIES: [&str; 3] = ["none", "+2", "dnf"];

/// Every trained case's summary. The puzzle's whole training history: read into times, without an object per solve.
fn training_stats(db: &Connection, uid: &str, filter: &practice::Filter) -> Result<Value> {
    let sql = "SELECT case_id,time_ms,penalty,created_at FROM solves WHERE case_id IS NOT NULL AND user_id=? AND puzzle_id=? AND solve_mode=? ORDER BY case_id,created_at,id";
    let mut stmt = db.prepare_cached(sql)?;
    let mut rows = stmt.query([uid, &filter.puzzle, &filter.solve_mode])?;
    let (mut out, mut case, mut last_at, mut times) = (Vec::new(), String::new(), String::new(), Vec::new());
    while let Some(row) = rows.next()? {
        let text = |i| row.get_ref(i)?.as_str().map_err(ApiError::internal);
        let id = text(0)?;
        if id != case && !times.is_empty() {
            out.push(stats::summary(&case, &times, &last_at));
            times.clear();
        }
        for (kept, new) in [(&mut case, id), (&mut last_at, text(3)?)] {
            kept.clear();
            kept.push_str(new);
        }
        times.push(stats::effective_ms(row.get(1)?, text(2)?));
    }
    if !times.is_empty() {
        out.push(stats::summary(&case, &times, &last_at));
    }
    Ok(out.into())
}

fn new_session(db: &Connection, state: &AppState, uid: &str, body: &Value) -> Result<Value> {
    let mode = choice(body, "mode", &["training", "playground"])?;
    let empty = json!([]);
    let cases = body.get("caseIds").unwrap_or(&empty);
    // Each id is the catalogue's: a longer list only repeats them.
    let list = cases.as_array().filter(|list| list.len() <= state.catalog.len() && list.iter().all(|id| id.as_str().is_some()));
    let list = list.ok_or_else(ApiError::validation)?;
    let context = practice::Context::from_body(body, None, mode == "training")?;
    if !list.iter().all(|id| state.catalog.case(id.text()).is_some_and(|case| practice::puzzle_of(case) == context.puzzle)) {
        return fail(400, "Case and cube do not match.");
    }
    let name = edit(body, "name", NAME)?.flatten();
    let sql = "INSERT INTO sessions(mode,case_ids,user_id,cube_size,puzzle_id,solve_mode,scramble_type,name) VALUES(?,?,?,?,?,?,?,?) RETURNING *";
    let values = params![mode, cases.to_string(), uid, context.cube_size(), context.puzzle, context.solve_mode, context.scramble_type, name];
    session_row(required(db, sql, values, "Unknown session")?)
}

fn new_solve(db: &Connection, state: &AppState, uid: &str, body: &Value, caller: &Caller) -> Result<Value> {
    let number = |key: &str| match &body[key] {
        Value::Null => Ok(None),
        v => v.as_f64().map(Some).ok_or_else(ApiError::validation),
    };
    let session_id = number("sessionId")?;
    let case_id = optional(body, "caseId")?;
    if case_id.is_some_and(|id| id.len() > 100) {
        return Err(ApiError::validation());
    }
    let time = number("timeMs")?.filter(|ms| *ms >= 0.).ok_or_else(ApiError::validation)?;
    let penalty = if body.get("penalty").is_some() { choice(body, "penalty", &PENALTIES)? } else { "none" };
    // As long as a Multi-Blind attempt's 40 scrambles.
    let scramble = if body["scramble"].is_null() { None } else { Some(string(body, "scramble", 0, 4000)?) };
    let (comment, solution) = (edit(body, "comment", COMMENT)?.flatten(), edit(body, "solution", SOLUTION)?.flatten());
    // Blindfolded: the memorisation, absent or within the solve.
    let memo = number("memoMs")?;
    if memo.is_some_and(|ms| !(0. ..=time).contains(&ms)) {
        return Err(ApiError::validation());
    }
    let splits = splits(body, time)?;
    let session = session_id.map(|id| session(db, id, uid)).transpose()?;
    let case = case_id.and_then(|id| state.catalog.case(id));
    let training = case_id.is_some_and(|id| !id.is_empty());
    let context = practice::Context::from_body(body, session.as_ref().or(case), training)?;
    if session.as_ref().is_some_and(|session| practice::Context::of(session) != context) || case.is_some_and(|case| practice::puzzle_of(case) != context.puzzle) {
        return fail(400, "Case, cube and practice context do not match.");
    }
    if session.is_some_and(|session| (session["mode"] == "training") != training) {
        return fail(400, "Case and session mode do not match.");
    }
    if training && case.is_none() {
        return fail(400, "Unknown case");
    }
    let [moves, solved, attempted] = result(body, &context.solve_mode)?;
    // A thousand a minute lets an import through (a hundred per sync request), not a flood.
    if !state.allowances.allow(format!("solves:{uid}"), 1000., 60.) {
        return fail(429, "Too many solves at once. Try again in a minute.");
    }
    caller.taken.set(caller.taken.get() + 1);
    if !state.allowances.solve(db, uid, MAX_SOLVES)? {
        return fail(409, "This account holds 200,000 solves, the most it can keep. Delete old ones to add more.");
    }
    let sql = "INSERT INTO solves(session_id,case_id,time_ms,penalty,scramble,comment,solution,memo_ms,splits,moves,cubes_solved,cubes_attempted,user_id,cube_size,puzzle_id,solve_mode,scramble_type) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?) RETURNING *";
    let values = params![
        session_id,
        case_id,
        hundredths(time),
        penalty,
        scramble,
        comment,
        solution,
        memo.map(hundredths),
        splits,
        moves,
        solved,
        attempted,
        uid,
        context.cube_size(),
        context.puzzle,
        context.solve_mode,
        context.scramble_type
    ];
    solve_row(required(db, sql, values, "Unknown solve")?)
}

/// The order a player learns a track's groups in.
fn order_groups(db: &Connection, state: &AppState, uid: &str, body: &Value) -> Result<Value> {
    let track = choice(body, "track", &["F2L", "OLL", "PLL"])?;
    let groups = body["groups"].items();
    let only_if_missing = match body.get("onlyIfMissing") {
        None => false,
        Some(v) => v.as_bool().ok_or_else(ApiError::validation)?,
    };
    let set = track.to_lowercase();
    let known = |name: &Value| state.catalog.cases.items().iter().any(|case| case["set"] == set && case["group"] == *name);
    if !(1..=100).contains(&groups.len()) || groups.iter().enumerate().any(|(i, name)| name.as_str().is_none() || groups[..i].contains(name) || !known(name)) {
        return Err(ApiError::validation());
    }
    let text = Value::list(groups).to_string();
    // Legacy device preferences may seed a track, but never replace an existing cloud order.
    let existing = one(db, "SELECT id FROM learning_group_orders WHERE user_id=? AND track=?", [uid, track])?;
    if existing.is_none() {
        exec(db, "INSERT INTO learning_group_orders(user_id,track,groups) VALUES(?,?,?)", [uid, track, &text])?;
    } else if !only_if_missing {
        exec(db, "UPDATE learning_group_orders SET groups=?,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE user_id=? AND track=?", [&text, uid, track])?;
    }
    let mut row = required(db, "SELECT * FROM learning_group_orders WHERE user_id=? AND track=?", [uid, track], "Unknown learning track")?;
    row["groups"] = sync::json_column(&row["groups"], "[]")?;
    Ok(row)
}

/// How many players learned each case, and with which of its algorithms.
fn algorithm_choices(db: &Connection, query: &HashMap<String, String>) -> Result<Value> {
    let cases: Vec<&str> = query.get("cases").map_or("", String::as_str).split(',').filter(|id| !id.is_empty()).collect();
    if !(1..=500).contains(&cases.len()) {
        return Err(ApiError::validation());
    }
    let ids = json!(cases).to_string();
    // Players who chose at least one algorithm, then how many chose each (a player may have several).
    let totals = "SELECT case_id,count(*) n FROM learned_cases WHERE learned=1 AND algs IS NOT NULL AND case_id IN (SELECT value FROM json_each(?)) GROUP BY case_id";
    let each = "SELECT l.case_id,j.value alg,count(*) n FROM learned_cases l, json_each(l.algs) j WHERE l.learned=1 AND l.algs IS NOT NULL AND l.case_id IN (SELECT value FROM json_each(?)) GROUP BY l.case_id,j.value";
    let mut algs: HashMap<String, Vec<(String, Value)>> = HashMap::new();
    for row in all(db, each, [&ids])? {
        algs.entry(row["case_id"].text().into()).or_default().push((row["alg"].text().into(), row["n"].clone()));
    }
    let total = |row: Value| {
        let case = row["case_id"].text().to_owned();
        let algs = Map::from_iter(algs.remove(&case).unwrap_or_default());
        (case, json!({"total": row["n"], "algs": algs}))
    };
    Ok(Map::from_iter(all(db, totals, [&ids])?.into_iter().map(total)).into())
}

/// A case learned, or how far it has come.
fn learn(db: &Connection, state: &AppState, uid: &str, body: &Value) -> Result<Value> {
    let case_id = string(body, "caseId", 1, 100)?;
    let learned = body["learned"].as_bool().ok_or_else(ApiError::validation)?;
    let Some(case) = state.catalog.case(case_id) else { return fail(400, "Unknown case") };
    // The algorithms the case was learned with, the catalogue's; `alg` alone is an older client's single choice.
    // Unlearning forgets them. `alg` keeps the first for those clients.
    let mut algs: Vec<&str> = match &body["algs"] {
        Value::Array(algs) => algs.iter().map(Value::as_str).collect::<Option<_>>().ok_or_else(ApiError::validation)?,
        Value::Null => optional(body, "alg")?.into_iter().collect(),
        _ => return Err(ApiError::validation()),
    };
    if !learned {
        algs.clear();
    }
    // How far a case not yet known has come (mastery.ts); a known case has none. An older client sends none.
    let stage = match &body["stage"] {
        Value::Null => 0,
        _ if learned => 0,
        stage => stage.as_i64().filter(|n| (0..=2).contains(n)).ok_or_else(ApiError::validation)?,
    };
    if algs.iter().any(|alg| !case["algorithms"].items().iter().any(|known| known["alg"] == *alg)) {
        return fail(400, "Unknown algorithm");
    }
    let mut unique: Vec<&str> = Vec::new();
    for alg in algs {
        if !unique.contains(&alg) {
            unique.push(alg);
        }
    }
    let (alg, list) = (unique.first(), (!unique.is_empty()).then(|| json!(unique).to_string()));
    // Two statements rather than UPSERT: an UPSERT's conflict clause would override the
    // INSERT OR REPLACE inside the sync journal trigger.
    let update = "UPDATE learned_cases SET learned=?,alg=?,algs=?,stage=?,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE user_id=? AND case_id=?";
    if exec(db, update, params![learned, alg, list, stage, uid, case_id])? == 0 {
        exec(db, "INSERT INTO learned_cases(user_id,case_id,learned,alg,algs,stage) VALUES(?,?,?,?,?,?)", params![uid, case_id, learned, alg, list, stage])?;
    }
    required(db, "SELECT * FROM learned_cases WHERE user_id=? AND case_id=?", [uid, case_id], "Unknown case").map(learned_row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{has_column, migrate, tests::memory};

    /// An account takes a new username: lower-cased, of the allowed characters, and never another account's.
    #[test]
    fn an_account_changes_its_username() {
        let (db, state) = (memory(), AppState::test());
        exec(&db, "INSERT INTO users(id,username) VALUES('u','sam'),('v','lena')", []).unwrap();
        let rename = |name: &str| match route(&db, state, "POST", "account/username", &HashMap::new(), &json!({"username": name}), &Caller::of("u"))? {
            Reply::Json(value) => Ok::<_, ApiError>(value["user"]["username"].text().to_owned()),
            _ => panic!("not JSON"),
        };
        assert_eq!(rename(" Sam_Cubes ").unwrap(), "sam_cubes");
        for bad in ["LENA", "no spaces", "ab", " ab "] {
            assert!(rename(bad).is_err(), "{bad}");
        }
        // Its own name again, in other letters, is no conflict.
        rename("SAM_cubes").unwrap();
        assert_eq!(cell(&db, "SELECT username FROM users WHERE id='u'", []).unwrap(), "sam_cubes");
        assert_eq!(rename("\u{130}smail").unwrap(), "ismail");
    }

    /// A shared solve is a copy made by its owner alone, under a short id: shared again unchanged it keeps its link,
    /// changed it gets a new one, and the copy outlives the solve; anyone reads it.
    #[test]
    fn a_shared_solve_is_a_copy() {
        let (db, state) = (memory(), AppState::test());
        db.execute_batch(
            r#"INSERT INTO users(id,username) VALUES('u','sam'),('v','lena');
            INSERT INTO solves(id,user_id,time_ms,penalty,scramble,comment,solution) VALUES(7,'u',12340,'+2','R U F','Nice','[{"move":"R","at":0}]')"#,
        )
        .unwrap();
        let share = |who: &str| match route(&db, state, "POST", "solves/7/share", &HashMap::new(), &json!({}), &Caller::of(who)) {
            Ok(Reply::Json(value)) => value["token"].text().to_owned(),
            Err(error) => error.status.to_string(),
            _ => panic!("not JSON"),
        };
        assert_eq!((share(""), share("v")), ("401".into(), "404".into()));
        let first = share("u");
        assert!(first.len() == 10 && first.bytes().all(|c| c.is_ascii_alphanumeric()), "{first}");
        assert_eq!(share("u"), first);
        exec(&db, "UPDATE solves SET comment='Lucky' WHERE id=7", []).unwrap();
        assert_ne!(share("u"), first);
        exec(&db, "DELETE FROM solves WHERE id=7", []).unwrap();
        let solve = shared_solve(&db, &first).unwrap();
        assert!(solve["username"] == "sam" && solve["comment"] == "Nice" && solve["scramble"] == "R U F" && solve["solution"] == r#"[{"move":"R","at":0}]"#);
        assert!(solve.get("id").is_none() && solve.get("moves").is_none() && solve["memo_ms"].is_null());
        assert_eq!(shared_solve(&db, "nothing").unwrap_err().status, 404);
    }

    /// The links made when a shared solve was its solve's token keep working, as copies.
    #[test]
    fn shared_solve_tokens_become_copies() {
        let db = memory();
        db.execute_batch(
            "ALTER TABLE solves ADD COLUMN share_token TEXT;
            CREATE UNIQUE INDEX idx_solves_share ON solves(share_token) WHERE share_token IS NOT NULL;
            INSERT INTO users(id,username) VALUES('u','sam');
            INSERT INTO solves(user_id,time_ms,share_token) VALUES('u',9000,'0123456789abcdef01234567')",
        )
        .unwrap();
        migrate(&db).unwrap();
        assert_eq!(shared_solve(&db, "0123456789abcdef01234567").unwrap()["username"], "sam");
        assert!(!has_column(&db, "solves", "share_token").unwrap());
    }

    #[test]
    fn attempts_are_counted_by_key() {
        let attempts = Attempts::default();
        for _ in 0..3 {
            attempts.count("a".into(), 3).unwrap();
        }
        assert_eq!(attempts.count("a".into(), 3).unwrap_err().status, 429);
        attempts.count("b".into(), 3).unwrap();
        let allowances = Allowances::default();
        assert_eq!([(); 3].map(|()| allowances.allow("a".into(), 2., 60.)), [true, true, false]);
    }

    /// An account keeps so many solves and no more, whatever was deleted or added between two counts.
    #[test]
    fn solves_are_counted_before_they_are_refused() {
        let db = memory();
        exec(&db, "INSERT INTO users(id,username) VALUES('u','sam'),('v','lena')", []).unwrap();
        let allowances = Allowances::default();
        let add = |uid: &str| {
            let fits = allowances.solve(&db, uid, 3).unwrap();
            if fits {
                exec(&db, "INSERT INTO solves(user_id,time_ms) VALUES(?,9000)", [uid]).unwrap();
            }
            fits
        };
        assert_eq!([(); 5].map(|()| add("u")), [true, true, true, false, false]);
        exec(&db, "DELETE FROM solves WHERE id=1", []).unwrap();
        assert_eq!([add("u"), add("u"), add("v")], [true, false, true]);
        // One taken into account but never kept (its request failed) leaves its place.
        assert!(allowances.solve(&db, "v", 3).unwrap());
        assert_eq!([(); 3].map(|()| add("v")), [true, true, false]);
    }
}
