//! The native app's sign-in (native/): Google signs nobody in from a web view, so the app opens a page of its own,
//! `/connect`, which is not part of the web app, over itself with the engine of the person's browser: a window without
//! tabs on a desktop, a custom tab on Android; in the browser where it can do neither. The app says its colours and its
//! language in the page's address (`look`, `lang`). The app asks `auth/app/start` for a code and opens
//! `/connect?code=…`; the page signs in with Google, the WCA or (dev servers) a username, then hands the session it got to
//! the code (`auth/app/approve`); the app, asking `auth/app/finish` meanwhile, receives it once. The code is 256 random
//! bits only the app and the page it opened know, and lasts ten minutes.

use crate::{
    AppState,
    accounts::{now, public, random_token, signed_in},
    api::string,
    error::{Result, fail},
    http::{Res, held, with},
    value::{Value, json},
};
use hyper::{StatusCode, header};
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

const LIFE_MS: i64 = 10 * 60_000;

/// The sign-ins under way by code: when each started, and the session once the page left it.
/// ponytail: kept in memory, a restart drops them (they start again); a table if the API ever runs twice.
#[derive(Default)]
pub struct SignIns(Mutex<HashMap<String, (i64, Option<Value>)>>);

impl SignIns {
    /// Those that have not expired.
    fn pending(&self) -> MutexGuard<'_, HashMap<String, (i64, Option<Value>)>> {
        let mut pending = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        pending.retain(|_, (at, _)| now() - *at <= LIFE_MS);
        pending
    }

    fn start(&self) -> String {
        let code = random_token();
        self.pending().insert(code.clone(), (now(), None));
        code
    }

    fn approve(&self, code: &str, session: Value) -> Result<()> {
        match self.pending().get_mut(code) {
            Some((_, auth @ None)) => *auth = Some(session),
            _ => return fail(400, EXPIRED),
        }
        Ok(())
    }

    /// The session the page left, once; none until then.
    fn finish(&self, code: &str) -> Result<Option<Value>> {
        let mut pending = self.pending();
        match pending.get(code) {
            None => fail(400, EXPIRED),
            Some((_, None)) => Ok(None),
            Some(_) => Ok(pending.remove(code).and_then(|(_, auth)| auth)),
        }
    }
}

const EXPIRED: &str = "This sign-in expired. Start again from the app.";

/// A code for the app to open `/connect` with.
pub fn start(state: &AppState, client: &str) -> Result<Value> {
    state.attempts.count(format!("app@{client}"), 30)?;
    Ok(json!({"code": state.sign_ins.start()}))
}

/// The page signed in; the session it holds (`token`) is left under the code for the app.
pub async fn approve(state: &'static AppState, token: String, body: &Value) -> Result<Value> {
    let code = string(body, "code", 16, 128)?;
    let bearer = token.clone();
    let user = state.db.read(move |db| signed_in(db, &bearer)).await?;
    state.sign_ins.approve(code, json!({"token": token.strip_prefix("Bearer ").unwrap_or(&token), "user": public(&user)}))?;
    Ok(json!({"ok": true}))
}

/// The session the page left, once; `pending` until then.
pub fn finish(state: &AppState, body: &Value) -> Result<Value> {
    let session = state.sign_ins.finish(string(body, "code", 16, 128)?)?;
    Ok(session.unwrap_or_else(|| json!({"pending": true})))
}

/// The sign-in page itself, never cached, never framed. The sites it links to are told the site alone, without which
/// Google does not draw its button, never the address, which carries the code.
pub fn page() -> Res {
    with(held(StatusCode::OK, "text/html; charset=utf-8", include_str!("connect.html")), [(header::REFERRER_POLICY, "strict-origin")])
}

/// The page's face, the app's: Onest, cut to the letters of its languages (desktop/assets/fonts/source/Onest.woff2).
pub fn font() -> Res {
    held(StatusCode::OK, "font/woff2", &include_bytes!("connect.woff2")[..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_handed_once() {
        let sign_ins = SignIns::default();
        let code = sign_ins.start();
        assert!(sign_ins.finish(&code).unwrap().is_none());
        sign_ins.approve(&code, json!({"token": "t"})).unwrap();
        assert!(sign_ins.approve(&code, json!({"token": "other"})).is_err());
        assert_eq!(sign_ins.finish(&code).unwrap().unwrap()["token"], "t");
        assert_eq!(sign_ins.finish(&code).unwrap_err().message, EXPIRED);
        let old = sign_ins.start();
        sign_ins.0.lock().unwrap().get_mut(&old).unwrap().0 -= LIFE_MS + 1;
        assert!(sign_ins.approve(&old, Value::Null).is_err());
    }
}
