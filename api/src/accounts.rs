use crate::{
    db::{cell, exec, one, required},
    error::{Result, fail},
    value::{Value, hex, json},
};
use rusqlite::{Connection, params};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DAY_MS: i64 = 86_400_000;

/// The milliseconds since the epoch.
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    // No token may ever be made without randomness.
    getrandom::fill(&mut bytes).expect("the system's randomness");
    bytes
}

/// 256 random bits in hexadecimal: session and admin tokens.
pub fn random_token() -> String {
    hex(&random::<32>())
}

/// A number under `n`, any of them as likely.
pub fn random_below(n: usize) -> usize {
    ((u128::from(u64::from_le_bytes(random())) * n as u128) >> 64) as usize
}

pub fn shuffle<T>(items: &mut [T]) {
    for i in (1..items.len()).rev() {
        items.swap(i, random_below(i + 1));
    }
}

/// A new version 4 UUID.
pub fn uuid() -> String {
    let mut bytes = random::<16>();
    bytes[6] = bytes[6] & 0x0F | 0x40;
    bytes[8] = bytes[8] & 0x3F | 0x80;
    hyphenated(&hex(&bytes))
}

fn hyphenated(digits: &str) -> String {
    [&digits[..8], &digits[8..12], &digits[12..16], &digits[16..20], &digits[20..]].join("-")
}

/// The hyphenated lower-case form of any accepted spelling of a UUID.
pub fn parse_uuid(text: &str) -> Option<String> {
    let text = text.strip_prefix("urn:uuid:").or_else(|| text.strip_prefix('{')?.strip_suffix('}')).unwrap_or(text);
    let digits: String = match text.len() {
        32 => text.into(),
        36 if text.bytes().enumerate().all(|(i, c)| (c == b'-') == [8, 13, 18, 23].contains(&i)) => text.replace('-', ""),
        _ => return None,
    };
    digits.bytes().all(|c| c.is_ascii_hexdigit()).then(|| hyphenated(&digits.to_ascii_lowercase()))
}

pub fn digest(token: &str) -> String {
    hex(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, token.as_bytes()).as_ref())
}

/// An account as its owner reads it; its WCA ID only as the WCA's sign-in vouches for it (wca_auth.rs).
pub fn public(user: &Value) -> Value {
    json!({"id": user["id"], "username": user["username"], "isGuest": false, "createdAt": user["created_at"], "wcaId": user["wca_id"]})
}

/// The digest under which the token of an `Authorization: Bearer …` header is stored.
pub fn bearer_hash(authorization: &str) -> Option<String> {
    authorization.strip_prefix("Bearer ").map(digest)
}

/// The account whose unexpired token has this digest.
pub fn by_token_hash(db: &Connection, hash: &str) -> Result<Option<Value>> {
    one(db, "SELECT u.* FROM users u JOIN auth_tokens t ON t.user_id=u.id WHERE t.token_hash=? AND t.expires_at>?", params![hash, now()])
}

pub fn auth(db: &Connection, authorization: &str) -> Result<Option<Value>> {
    bearer_hash(authorization).map_or(Ok(None), |hash| by_token_hash(db, &hash))
}

pub fn signed_in(db: &Connection, authorization: &str) -> Result<Value> {
    auth(db, authorization)?.map_or_else(|| fail(401, "Please sign in again."), Ok)
}

pub fn by_username(db: &Connection, name: &str) -> Result<Option<Value>> {
    one(db, "SELECT * FROM users WHERE username=? COLLATE NOCASE", [name])
}

pub fn issue(db: &Connection, user: &Value) -> Result<Value> {
    let token = random_token();
    exec(db, "DELETE FROM auth_tokens WHERE expires_at<=?", [now()])?;
    exec(
        db,
        "INSERT INTO auth_tokens(token_hash,user_id,expires_at,created_at) VALUES(?,?,?,?)",
        params![digest(&token), user["id"], now() + 30 * DAY_MS, now()],
    )?;
    Ok(json!({"token": token, "user": public(user)}))
}

/// Whom a sign-in vouches for, and so the column that names their account.
#[derive(Clone, Copy)]
pub enum Key<'a> {
    Google(&'a str),
    Wca(&'a str),
    /// The dev sign-in: the username alone.
    Name,
}

/// Signs into the account `key` names, created first under `username` (or the first free name it starts) when there is
/// none.
pub fn open(db: &Connection, key: Key, username: &str) -> Result<Value> {
    let tx = db.unchecked_transaction()?;
    let user = match key {
        Key::Google(sub) => one(&tx, "SELECT * FROM users WHERE google_sub=?", [sub])?,
        Key::Wca(id) => one(&tx, "SELECT * FROM users WHERE wca_user_id=?", [id])?,
        Key::Name => by_username(&tx, username)?,
    };
    let user = match user {
        Some(user) => user,
        None => {
            let mut name = username.to_owned();
            for n in 2.. {
                if by_username(&tx, &name)?.is_none() {
                    break;
                }
                name = format!("{}{n}", &username[..username.len().min(20)]);
            }
            let id = uuid();
            exec(&tx, "INSERT INTO users(id,username) VALUES(?,?)", [&id, &name])?;
            match key {
                Key::Google(sub) => exec(&tx, "UPDATE users SET google_sub=? WHERE id=?", [sub, &id])?,
                Key::Wca(wca) => exec(&tx, "UPDATE users SET wca_user_id=? WHERE id=?", [wca, &id])?,
                Key::Name => 0,
            };
            required(&tx, "SELECT * FROM users WHERE id=?", [id], "Unknown account")?
        }
    };
    let response = issue(&tx, &user)?;
    tx.commit()?;
    Ok(response)
}

/// A username from a person's name: its letters and digits, accents dropped, words joined by `_`; "cuber" when too little
/// is left.
pub fn name(text: &str) -> String {
    let mut out = String::new();
    for c in text.to_lowercase().chars() {
        match c {
            'a'..='z' | '0'..='9' => out.push(c),
            ' ' | '-' | '_' | '.' if !out.is_empty() && !out.ends_with('_') => out.push('_'),
            c => out.push_str(unaccented(c)),
        }
    }
    let name = out[..out.len().min(24)].trim_end_matches('_');
    if name.len() < 3 { "cuber".into() } else { name.into() }
}

/// The base letters of the accented Latin letters names use. ponytail: Latin only, other scripts give "cuber".
fn unaccented(c: char) -> &'static str {
    match c {
        'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => "a",
        'æ' => "ae",
        'ç' => "c",
        'è' | 'é' | 'ê' | 'ë' => "e",
        'ì' | 'í' | 'î' | 'ï' => "i",
        'ñ' => "n",
        'ò' | 'ó' | 'ô' | 'ö' | 'õ' | 'ø' => "o",
        'œ' => "oe",
        'ù' | 'ú' | 'û' | 'ü' => "u",
        'ý' | 'ÿ' => "y",
        'ß' => "ss",
        _ => "",
    }
}

/// How many rows a query counts.
pub fn count(db: &Connection, sql: &str, params: impl rusqlite::Params) -> Result<i64> {
    Ok(cell(db, sql, params)?.as_i64().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{has_column, migrate, tests::memory};

    #[test]
    fn names_become_usernames() {
        for (text, username) in [("Léna Martin", "lena_martin"), ("李", "cuber"), ("  Jean-Éric  ", "jean_eric"), ("a.b", "a_b"), ("Ab", "cuber")] {
            assert_eq!(name(text), username);
        }
        assert_eq!(name("Maximilian von Hohenzollern-Sigmaringen"), "maximilian_von_hohenzoll");
    }

    #[test]
    fn uuids_are_read_in_every_spelling() {
        let id = uuid();
        for text in [id.clone(), id.to_uppercase(), id.replace('-', ""), format!("urn:uuid:{id}"), format!("{{{id}}}")] {
            assert_eq!(parse_uuid(&text), Some(id.clone()));
        }
        for bad in ["", "x", &id[1..], &id.replace('-', "_"), &format!("{id}0"), &id.replacen('-', "", 1)] {
            assert_eq!(parse_uuid(bad), None, "{bad}");
        }
    }

    /// The accounts of password sign-in go, with their data, when a database from before Google sign-in opens; never again.
    #[test]
    fn legacy_accounts_are_purged() {
        let db = memory();
        db.execute_batch(
            "ALTER TABLE users ADD COLUMN password_hash TEXT;
            INSERT INTO users(id,username,password_hash) VALUES('u','sam','x');
            INSERT INTO solves(user_id,time_ms) VALUES('u',9000);",
        )
        .unwrap();
        migrate(&db).unwrap();
        assert_eq!(count(&db, "SELECT count(*) FROM users", []).unwrap() + count(&db, "SELECT count(*) FROM solves", []).unwrap(), 0);
        assert!(!has_column(&db, "users", "password_hash").unwrap());
        open(&db, Key::Google("42"), "sam").unwrap();
        assert_eq!(open(&db, Key::Google("42"), "other").unwrap()["user"]["username"], "sam");
        assert_eq!(open(&db, Key::Google("43"), "sam").unwrap()["user"]["username"], "sam2");
    }
}
