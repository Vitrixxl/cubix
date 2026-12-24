//! The WCA's sign-in (OAuth 2, its `public` scope): signing in with a WCA account, or linking one to the account signed
//! in, so that the WCA ID a profile shows is the one the WCA vouches for. CUBIX_WCA_CLIENT_ID and CUBIX_WCA_CLIENT_SECRET
//! name the application registered on worldcubeassociation.org/oauth/applications, its redirect URI
//! <origin>/api/auth/wca/callback.
//!
//! The app asks `auth/wca/start` for the WCA's page (its `state` kept here with the account to link and a `nonce` the page
//! keeps); the WCA sends the browser back to `auth/wca/callback`, which reads the person and leaves them under a one-time
//! ticket in the app's address (`?wcaAuth=`); the app redeems it at `auth/wca/finish` with the same nonce (and, to link,
//! the same account): only then a session, or the WCA ID linked. A ticket sent to someone else, or a link started by
//! someone else, opens nothing.

use crate::{
    AppState,
    accounts::{self, Key, now, public, random_token, signed_in},
    api::string,
    db::{exec, one, required},
    error::{ApiError, Result, fail},
    http::{Req, Res, fetch, percent_encode, query, redirect, well_escaped},
    value::{Map, Value, json, parse},
    wca::{DOWN, is_id},
};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use hyper::{StatusCode, http::uri::Authority};
use rusqlite::params;
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// A sign-in under way, or its outcome, lasts ten minutes.
const LIFE_MS: i64 = 10 * 60_000;

pub struct WcaAuth {
    site: String,
    client: String,
    secret: String,
    /// ponytail: kept in memory, a restart drops the sign-ins under way (they start again); a table if the API ever runs
    /// twice.
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    pending: HashMap<String, Pending>,
    done: HashMap<String, Outcome>,
}

#[derive(Clone)]
struct Pending {
    /// The account to link, if the sign-in is for that.
    user: Option<String>,
    redirect: String,
    back: String,
    nonce: String,
    at: i64,
}

/// The person the WCA's sign-in came back with, or why it failed.
struct Outcome {
    pending: Pending,
    me: Result<Person>,
    at: i64,
}

/// The WCA's account, without a WCA ID before a first competition.
struct Person {
    account: String,
    wca_id: Option<String>,
    name: String,
}

impl WcaAuth {
    /// As the environment sets it up.
    pub fn new() -> Self {
        let set = |name| std::env::var(name).unwrap_or_default();
        Self::with("https://www.worldcubeassociation.org", set("CUBIX_WCA_CLIENT_ID"), set("CUBIX_WCA_CLIENT_SECRET"))
    }

    pub fn with(site: &str, client: String, secret: String) -> Self {
        Self { site: site.into(), client, secret, kept: Mutex::default() }
    }

    pub fn configured(&self) -> bool {
        !self.client.is_empty() && !self.secret.is_empty()
    }

    /// The sign-ins under way, without what has expired.
    fn kept(&self) -> MutexGuard<'_, Kept> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.pending.retain(|_, pending| now() - pending.at <= LIFE_MS);
        kept.done.retain(|_, outcome| now() - outcome.at <= LIFE_MS);
        kept
    }

    /// The account whose sign-in gave `code`.
    fn me(&self, code: &str, redirect: &str) -> Result<Person> {
        let down = || ApiError::new(502, DOWN);
        let wait = Duration::from_secs(25);
        let form = [("grant_type", "authorization_code"), ("code", code), ("redirect_uri", redirect), ("client_id", &self.client), ("client_secret", &self.secret)];
        let grant = fetch(&format!("{}/oauth/token", self.site), wait, None, Some(&form)).ok_or_else(down)?;
        let grant = parse(&grant.body).filter(|_| grant.status == 200).unwrap_or_default();
        let token = grant["access_token"].text();
        if token.is_empty() {
            return fail(400, "The WCA refused the sign-in. Try again.");
        }
        let answer = fetch(&format!("{}/api/v0/me", self.site), wait, Some(token), None).filter(|answer| answer.status == 200);
        let answer = answer.and_then(|answer| parse(&answer.body)).ok_or_else(down)?;
        let me = &answer["me"];
        let account = me["id"].as_i64().filter(|id| *id != 0).ok_or_else(down)?;
        let wca_id = me["wca_id"].as_str().filter(|id| is_id(id)).map(str::to_owned);
        Ok(Person { account: account.to_string(), wca_id, name: me["name"].text().into() })
    }
}

fn is_origin(text: &str) -> bool {
    let site = ["https://", "http://"].iter().find_map(|scheme| text.strip_prefix(scheme));
    site.is_some_and(|site| !site.contains('@') && site.parse::<Authority>().is_ok())
}

/// Whether an address is a path of the app: never another site's, nor one with a space or a control character a browser
/// drops ("/\t/evil.com" is "//evil.com").
fn is_path(back: &str) -> bool {
    let path = back.split(['?', '#']).next().unwrap_or("");
    back.starts_with('/') && !back.starts_with("//") && !back.chars().any(|c| c <= ' ' || c == '\x7f' || c == '\\') && well_escaped(path)
}

/// The WCA's sign-in page for `origin` (the app's, where the WCA sends the browser back), the app coming back on `back`;
/// with `link`, for the account `token` opens.
pub async fn start(state: &'static AppState, client: &str, token: String, body: &Value) -> Result<Value> {
    let auth = &state.wca_auth;
    if !auth.configured() {
        return fail(404, "Not found");
    }
    state.attempts.count(format!("wca@{client}"), 30)?;
    let origin = string(body, "origin", 8, 200)?;
    let back = string(body, "back", 1, 512)?;
    let nonce = string(body, "nonce", 16, 128)?;
    if !is_origin(origin) || !is_path(back) {
        return Err(ApiError::validation());
    }
    let user = if body["link"] == true {
        let user = state.db.read(move |db| signed_in(db, &token)).await?;
        Some(user["id"].text().to_owned())
    } else {
        None
    };
    let redirect = format!("{origin}/api/auth/wca/callback");
    let key = random_token();
    let params = [("client_id", auth.client.as_str()), ("redirect_uri", &redirect), ("response_type", "code"), ("scope", "public"), ("state", &key)];
    let params = params.map(|(name, value)| format!("{name}={}", percent_encode(value))).join("&");
    let url = format!("{}/oauth/authorize?{params}", auth.site);
    auth.kept().pending.insert(key, Pending { user, redirect, back: back.into(), nonce: nonce.into(), at: now() });
    Ok(json!({"url": url}))
}

/// The WCA sends the browser back here; the person waits under a ticket the app finds in its address, nothing written
/// until the app redeems it (`finish`).
pub async fn callback(state: &'static AppState, req: Req) -> Res {
    let auth = &state.wca_auth;
    let mut query = query(req.query());
    let pending = query.get("state").and_then(|key| auth.kept().pending.remove(key));
    // An unknown sign-in keeps nothing here: the app's ticket "expired" is unknown too.
    let Some(pending) = pending else { return redirect(StatusCode::FOUND, "/?wcaAuth=expired") };
    let me = match query.remove("code").filter(|code| !code.is_empty()) {
        None => fail(400, "The WCA sign-in was cancelled."),
        Some(code) => {
            let to = pending.redirect.clone();
            let me = tokio::task::spawn_blocking(move || auth.me(&code, &to)).await;
            me.unwrap_or_else(|error| Err(ApiError::internal(error)))
        }
    };
    let ticket = random_token();
    let and = if pending.back.contains('?') { '&' } else { '?' };
    let back = format!("{}{and}wcaAuth={ticket}", pending.back);
    auth.kept().done.insert(ticket, Outcome { pending, me, at: now() });
    redirect(StatusCode::FOUND, &back)
}

/// The sign-in a ticket holds, once, for the page that started it (its nonce) and, to link, the account that asked: a
/// session, or the WCA ID linked.
pub async fn finish(state: &'static AppState, token: String, body: &Value) -> Result<Value> {
    let (ticket, nonce) = (string(body, "ticket", 1, 128)?, string(body, "nonce", 16, 128)?);
    let outcome = state.wca_auth.kept().done.remove(ticket);
    let ours = |outcome: &Outcome| verify_slices_are_equal(outcome.pending.nonce.as_bytes(), nonce.as_bytes()).is_ok();
    let Some(Outcome { pending, me, .. }) = outcome.filter(ours) else {
        return fail(400, "The WCA sign-in expired. Try again.");
    };
    let me = me?;
    state.db.call(move |db| sign_in(db, &token, pending.user, me)).await
}

/// The account the WCA's person `me` opens (created the first time), or the account it is linked to, which `token` must
/// open.
fn sign_in(db: &rusqlite::Connection, token: &str, link: Option<String>, me: Person) -> Result<Value> {
    let Some(uid) = link else {
        let mut response = accounts::open(db, Key::Wca(&me.account), &accounts::name(&me.name))?;
        // Its WCA ID comes with a first competition: kept up to date at each sign-in.
        exec(db, "UPDATE users SET wca_id=?,name=coalesce(name,nullif(?,'')) WHERE wca_user_id=?", params![me.wca_id, me.name, me.account])?;
        response["user"]["wcaId"] = me.wca_id.into();
        return Ok(response);
    };
    if signed_in(db, token).ok().is_none_or(|user| user["id"] != uid) {
        return fail(403, "Sign in to the account the WCA is linked to.");
    }
    if one(db, "SELECT id FROM users WHERE wca_user_id=? AND id!=?", [&me.account, &uid])?.is_some() {
        return fail(409, "This WCA account is linked to another Qbix account.");
    }
    exec(db, "UPDATE users SET wca_user_id=?,wca_id=? WHERE id=?", params![me.account, me.wca_id, uid])?;
    let user = required(db, "SELECT * FROM users WHERE id=?", [uid], "Unknown account")?;
    Ok(Map::from_iter([("user", public(&user)), ("wcaId", me.wca_id.into())]).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        db::tests::TempDir,
        http::{
            tests::{fake, request},
            text,
        },
    };

    const NONCE: &str = "nonce-of-this-page";

    struct Page(&'static AppState);

    impl Page {
        /// Starts a sign-in, comes back with `code` and redeems the ticket with `finisher`'s token and nonce.
        async fn sign_in(&self, token: &str, code: &str, link: bool, finisher: &str, nonce: &str) -> Result<Value> {
            let body = json!({"origin": "https://qbix.test", "back": "/profile?tab=wca", "link": link, "nonce": NONCE});
            let page = start(self.0, "ip", token.into(), &body).await.unwrap();
            let asked = query(page["url"].text().split_once('?').unwrap().1);
            assert_eq!((asked["redirect_uri"].as_str(), asked["scope"].as_str()), ("https://qbix.test/api/auth/wca/callback", "public"));
            let res = callback(self.0, request("GET", &format!("/api/auth/wca/callback?code={code}&state={}", asked["state"]), &[], "")).await;
            let ticket = text(res.headers(), "location").strip_prefix("/profile?tab=wca&wcaAuth=").unwrap().to_owned();
            let body = json!({"ticket": ticket, "nonce": nonce});
            let result = finish(self.0, finisher.into(), &body).await;
            assert!(finish(self.0, finisher.into(), &body).await.is_err(), "a ticket redeemed twice");
            result
        }
    }

    #[tokio::test]
    async fn a_wca_account_signs_in_or_is_linked() {
        // The WCA: a code per person, its token, then the person.
        let person = |code: &str| match code {
            "feliks" => Some(r#"{"me":{"id":1,"wca_id":"2009ZEMD01","name":"Feliks Zemdegs"}}"#.to_owned()),
            "newbie" => Some(r#"{"me":{"id":2,"wca_id":null,"name":"Sam Lee"}}"#.to_owned()),
            "odd" => Some("[]".to_owned()),
            _ => None,
        };
        let site = fake(move |path, sent| match path {
            "/oauth/token" => {
                let known = sent["client_secret"] == "secret" && sent["redirect_uri"] == "https://qbix.test/api/auth/wca/callback" && person(&sent["code"]).is_some();
                known.then(|| json!({"access_token": sent["code"]}).to_string())
            }
            "/api/v0/me" => person(sent["authorization"].strip_prefix("Bearer ")?),
            _ => None,
        });
        let dir = TempDir::new();
        let state = AppState::test_with(&dir, |state| state.wca_auth = WcaAuth::with(&site.origin, "qbix".into(), "secret".into()));
        let page = Page(state);
        // A first sign-in creates the account, a second opens it again; a WCA account without a WCA ID signs in too.
        let first = page.sign_in("", "feliks", false, "", NONCE).await.unwrap();
        assert!(first["user"]["username"] == "feliks_zemdegs" && first["user"]["wcaId"] == "2009ZEMD01" && !first["token"].text().is_empty());
        let again = page.sign_in("", "feliks", false, "", NONCE).await.unwrap();
        assert_eq!(again["user"]["id"], first["user"]["id"]);
        assert!(page.sign_in("", "newbie", false, "", NONCE).await.unwrap()["user"]["wcaId"].is_null());
        assert_eq!(page.sign_in("", "nobody", false, "", NONCE).await.unwrap_err().status, 400);
        // An answer that is no person is the WCA's failure, not ours.
        assert_eq!(page.sign_in("", "odd", false, "", NONCE).await.unwrap_err().status, 502);
        // Linked to an account signed in another way; never to a second account.
        let other = state.db.call(|db| accounts::open(db, Key::Google("g"), "sam")).await.unwrap();
        let bearer = |session: &Value| format!("Bearer {}", session["token"].text());
        let (mine, theirs) = (bearer(&other), bearer(&first));
        assert_eq!(page.sign_in(&mine, "feliks", true, &mine, NONCE).await.unwrap_err().status, 409);
        state.db.call(|db| exec(db, "UPDATE users SET wca_user_id=NULL,wca_id=NULL", [])).await.unwrap();
        // A ticket sent to another page (another nonce), a link finished by another account: nothing opened nor linked.
        assert_eq!(page.sign_in("", "feliks", false, "", "another-page-nonce").await.unwrap_err().status, 400);
        assert_eq!(page.sign_in(&mine, "feliks", true, &theirs, NONCE).await.unwrap_err().status, 403);
        assert_eq!(state.db.call(|db| accounts::count(db, "SELECT count(wca_user_id) FROM users", [])).await.unwrap(), 0);
        let linked = page.sign_in(&mine, "feliks", true, &mine, NONCE).await.unwrap();
        assert!(linked["wcaId"] == "2009ZEMD01" && linked.get("token").is_none() && linked["user"]["id"] == other["user"]["id"]);
        // A forged state signs nobody in and keeps nothing.
        let res = callback(state, request("GET", "/api/auth/wca/callback?code=feliks&state=forged", &[], "")).await;
        assert_eq!(text(res.headers(), "location"), "/?wcaAuth=expired");
        assert!(state.wca_auth.kept().done.is_empty());
    }

    #[test]
    fn the_browser_only_comes_back_to_the_app() {
        assert!(is_path("/") && is_path("/profile?tab=wca") && is_origin("https://qbix.test") && is_origin("http://localhost:5181"));
        for bad in ["//evil.test", "https://evil.test", "/\t/evil.test", "/\0/evil.test", "/ /evil.test", "/\\evil.test", "", "/%zz"] {
            assert!(!is_path(bad), "{bad:?}");
        }
        for bad in ["javascript:x", "https://", "https://a/b", "https://me@a", "https://a?b", "ftp://a"] {
            assert!(!is_origin(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn nothing_without_the_wca_set_up() {
        assert_eq!(start(AppState::test(), "ip", String::new(), &json!({})).await.unwrap_err().status, 404);
    }
}
