//! Google sign-in: the web app's Google button yields an ID token, a JWT Google signs; it is checked here with Google's
//! public keys, for this app's client ID (CUBIX_GOOGLE_CLIENT_ID, public too). No secret is involved.

use crate::{
    accounts::now,
    error::{ApiError, Result},
    http::{fetch, text},
    value::{Value, parse},
};
use aws_lc_rs::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use base64ct::{Base64UrlUnpadded, Encoding as _};
use hyper::header::CACHE_CONTROL;
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::Duration,
};

const CERTS: &str = "https://www.googleapis.com/oauth2/v3/certs";

type Key = RsaPublicKeyComponents<Vec<u8>>;

/// Google's keys by id, until their Cache-Control max-age; fetched again at most once a minute for an id they lack.
#[derive(Default)]
struct Keys {
    keys: HashMap<String, Key>,
    until: i64,
    fetched: i64,
    failed: i64,
}

static KEYS: Mutex<Option<Keys>> = Mutex::new(None);

fn refused() -> ApiError {
    ApiError::new(401, "Google sign-in failed. Please try again.")
}

fn unreachable() -> ApiError {
    ApiError::new(503, "Google cannot be reached. Please try again.")
}

/// Whether `signature` is that of `message` by the key named `id`. Blocks on the network when the key is not held.
fn signed(id: &str, message: &str, signature: &[u8]) -> Result<bool> {
    let asked = now();
    let mut held = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
    let held = held.get_or_insert_default();
    let current = now() < held.until;
    if !current || (!held.keys.contains_key(id) && now() - held.fetched >= 60_000) {
        // A fetch that failed while this sign-in waited for its turn answers it too: else each waits ten seconds more.
        if held.failed >= asked {
            return Err(unreachable());
        }
        let Some(keys) = fetch_keys(CERTS) else {
            held.failed = now();
            return Err(unreachable());
        };
        *held = keys;
    }
    let key = held.keys.get(id).ok_or_else(refused)?;
    Ok(key.verify(&RSA_PKCS1_2048_8192_SHA256, message.as_bytes(), signature).is_ok())
}

fn fetch_keys(from: &str) -> Option<Keys> {
    let res = fetch(from, Duration::from_secs(10), None, None).filter(|res| res.status == 200)?;
    let number = |text: &Value| {
        let bytes = Base64UrlUnpadded::decode_vec(text.text()).ok()?;
        Some(bytes[bytes.iter().position(|b| *b != 0)?..].to_vec())
    };
    let set = parse(&res.body)?;
    let keys = set["keys"].items().iter();
    let keys = keys.filter_map(|key| Some((key["kid"].text().to_owned(), Key { n: number(&key["n"])?, e: number(&key["e"])? }))).collect();
    let age = text(&res.headers, CACHE_CONTROL).split(',').find_map(|part| part.trim().strip_prefix("max-age=")?.parse().ok());
    Some(Keys { keys, fetched: now(), until: now() + age.unwrap_or(3600) * 1000, failed: 0 })
}

/// What an ID token says of its account.
#[derive(Debug)]
pub struct Claims {
    pub sub: String,
    pub name: String,
    pub email: String,
}

/// The claims of an RS256 ID token Google signed for `client`, unexpired.
pub fn verify(token: &str, client: &str) -> Result<Claims> {
    let parts: Vec<&str> = token.split('.').collect();
    let &[head, body, signature] = &parts[..] else { return Err(refused()) };
    let read = |part| Base64UrlUnpadded::decode_vec(part).map_err(|_| refused());
    let (header, claims) = (parse(&read(head)?).ok_or_else(refused)?, parse(&read(body)?).ok_or_else(refused)?);
    let signature = read(signature)?;
    if client.is_empty() || header["alg"] != "RS256" || !signed(header["kid"].text(), &token[..head.len() + 1 + body.len()], &signature)? {
        return Err(refused());
    }
    let ours = matches!(claims["iss"].text(), "accounts.google.com" | "https://accounts.google.com") && claims["aud"] == client;
    let current = claims["exp"].as_f64().is_some_and(|exp| ((now() / 1000) as f64) < exp);
    let text = |key: &str| claims[key].text().to_owned();
    let claims = Claims { sub: text("sub"), name: text("name"), email: text("email") };
    if ours && current && !claims.sub.is_empty() { Ok(claims) } else { Err(refused()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::fake;

    /// A key made for this test, its private half thrown away: these tokens are all it ever signed.
    const N: &str = "vkZXCwAz3aCsYJXbGB3gsLBq0PNGU6Z1mxujGxME5kYDLTsJcPgybXyqKMreX7wuyzZywqeSW1Hy1ucUsX7vMmlBjeNRcdbxREfAvP0C5et6ABoLmpW3aLL6TBW1RAFQUHoOm3OdrosBEjsUTViPPGwdYytssHaYi63IF5L2Y9-LR3W5nFQz1hlRCB1FJiH02Jhk3WxFtkmiUqPtPGlIrHVlAu54MDtTcWefz7hJ_y5iO2-O90fTbtJcuM2_6PvtU682eN4Ud68bYh5nbnIZ0VdQv2Bu0QnOpdcnjovipO4eqCMsXQi46ArcLCttVjNU7yuti4m02mORpceCyWDcWQ";
    const VALID: &str = "eyJhbGciOiJSUzI1NiIsImtpZCI6ImsifQ.eyJpc3MiOiJodHRwczovL2FjY291bnRzLmdvb2dsZS5jb20iLCJhdWQiOiJhcHAiLCJzdWIiOiI0MiIsIm5hbWUiOiJMw6luYSBNYXJ0aW4iLCJleHAiOjk5OTk5OTk5OTk5fQ.kRuIDjl3CKztY7GxqnmgGdsc2njF1aXstosKixjcfI2MaqbHt133ACvwxiM0axAcqL0Ac-tD-f17dBX1kQ8JDkm4Tb1lC516beLyQCYM45y8PT3ktVDhWnshxUAbJZrzURoO7dggHwuoZ1HUPxtLF3ixSFAdVH5QIM-F8uzdZO747lsDOCLY8vxyoocqGG8UonBlgM5GWFBGJVtj8S0wf0uydRpQFE6bhCiDQGFLM4nHTULo32R1IXJRECXuk-G4LUJmDhsgWC6sUAgt9vsf-Vo6xrWkgpmWu2sCopmbmbCwZafE_JgNJTNJTo7NqRKtwfkD84It2eFuArZZxjRJmQ";
    const FOR_ANOTHER_APP: &str = "eyJhbGciOiJSUzI1NiIsImtpZCI6ImsifQ.eyJpc3MiOiJodHRwczovL2FjY291bnRzLmdvb2dsZS5jb20iLCJhdWQiOiJvdGhlciIsInN1YiI6IjQyIiwibmFtZSI6IkzDqW5hIE1hcnRpbiIsImV4cCI6OTk5OTk5OTk5OTl9.Na9XULSmG-xqKxo6bMWHqEOCRVnmvA7DxFSmPKfNrjARh4fhCYpMLeWAcSKC9G4pDej47hkwOqLO4vF07lU0HhCT0i5yu4jy_R-ssxXTKADWe_ZO34x734fTLeiNf9D7frZO0jl9A-_0NUS9pd7tYna2WJJh8AxbX70rVLU8kLOiqPEqrDBAC4sr_jPGi8Y3EhzbNDn6kddlCV-XdaMDMjO6iQmdFEJyY-tt-Ojypi9QV1lS095gQbj_GtJTbB3-EtvgC-tJ5E9T8147Ql6_KWUT7XFRbn5V8MlAkKk0anoOYpJmQFP0ncHmCfmvBxpniM-itJKxghPXlr4vZFD17Q";
    const EXPIRED: &str = "eyJhbGciOiJSUzI1NiIsImtpZCI6ImsifQ.eyJpc3MiOiJodHRwczovL2FjY291bnRzLmdvb2dsZS5jb20iLCJhdWQiOiJhcHAiLCJzdWIiOiI0MiIsIm5hbWUiOiJMw6luYSBNYXJ0aW4iLCJleHAiOjE3MDAwMDAwMDB9.aF2ayVZ7XTx9ElycCcjKdTlZNxXSByYBGnPoLvwwYIiGtgDQF8gTbEcBQFtPj0KV-r4OEfbfCY-aU9A8s5ezj_ID2yKlLdVxx1rU_My7HzYZ1mOFgZoOy0SxqhWfcAF6tnTbAyF3LTedoHmC9fWtNblZB-7YN7qMNRfAMiY0e-VEEgxEY33v3nX-TSZ-kMj_IUDx_pG-l8RJIIORPGu9BUPuZmn_p6w8tVsUiFeX1GBBHGToiYF-tWL2CWvMNcNxgxLj3DSMrANRoYcAHJEeXEXkr9OiLQbTLPiErUX34oqZztgA6x2eHizxwxQpSrUHEBl7ug2EQeF2I5YE7wkpDw";

    #[test]
    fn only_google_s_tokens_for_this_app_are_taken() {
        let key = Key { n: Base64UrlUnpadded::decode_vec(N).unwrap(), e: vec![1, 0, 1] };
        *KEYS.lock().unwrap() = Some(Keys { keys: HashMap::from([("k".into(), key)]), until: i64::MAX, fetched: now(), failed: 0 });
        let claims = verify(VALID, "app").unwrap();
        assert_eq!((claims.sub.as_str(), claims.name.as_str(), claims.email.as_str()), ("42", "Léna Martin", ""));
        let tampered = format!("{}x{}", &VALID[..40], &VALID[41..]);
        for bad in [FOR_ANOTHER_APP, EXPIRED, &tampered, "a.b", "", "..", "a.b.c.d"] {
            assert_eq!(verify(bad, "app").unwrap_err().status, 401, "{bad}");
        }
        assert!(verify(VALID, "").is_err());
        // The keys have expired, and the fetch of a sign-in before this one has just failed: no second wait.
        *KEYS.lock().unwrap() = Some(Keys { failed: i64::MAX, ..Keys::default() });
        assert_eq!(verify(VALID, "app").unwrap_err().status, 503);
    }

    #[test]
    fn google_s_keys_are_read_as_it_gives_them() {
        // The keys as Google lists them, one of them unreadable; then nothing.
        let list = format!(r#"{{"keys":[{{"kid":"k","n":"{N}","e":"AQAB","alg":"RS256","kty":"RSA"}},{{"kid":"bad","n":"!","e":"AQAB"}}]}}"#);
        let site = fake(move |path, _| (path == "/certs").then(|| list.clone()));
        let kept = fetch_keys(&format!("{}/certs", site.origin)).unwrap();
        assert_eq!((kept.keys.len(), kept.until - kept.fetched >= 3_599_000), (1, true));
        let signed = VALID.rsplit_once('.').unwrap();
        let signature = Base64UrlUnpadded::decode_vec(signed.1).unwrap();
        assert!(kept.keys["k"].verify(&RSA_PKCS1_2048_8192_SHA256, signed.0.as_bytes(), &signature).is_ok());
        assert!(fetch_keys(&site.origin).is_none());
    }
}
