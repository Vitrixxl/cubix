//! Personal setup: the puzzles and methods the player can solve, and the best time they already had on each.

use crate::{
    accounts::DAY_MS,
    api::string,
    db::{cell, exec, one, required},
    error::{ApiError, Result},
    practice::is_puzzle,
    value::{Map, Value, parse},
    wca::is_id,
};
use rusqlite::{Connection, params};
use std::{collections::HashMap, sync::LazyLock};

static METHODS: LazyLock<Value> = LazyLock::new(|| parse(include_bytes!("../../data/method-ids.json")).expect("method-ids.json"));

fn check(valid: bool) -> Result<()> {
    if valid { Ok(()) } else { Err(ApiError::validation()) }
}

fn list(value: &Value) -> Result<&[Value]> {
    value.as_array().map(Vec::as_slice).ok_or_else(ApiError::validation)
}

/// A list of at most 11 puzzles, each once.
fn puzzles(value: &Value) -> Result<&[Value]> {
    let puzzles = list(value)?;
    check(puzzles.len() <= 11)?;
    for (i, puzzle) in puzzles.iter().enumerate() {
        check(puzzle.as_str().is_some_and(|p| !puzzles[..i].contains(puzzle) && is_puzzle(p)))?;
    }
    Ok(puzzles)
}

/// `vouched`: the WCA's sign-in is set up, and says whose a WCA ID is.
pub fn put(db: &Connection, uid: &str, body: &Value, vouched: bool) -> Result<Value> {
    let key = string(body, "key", 1, 64)?;
    // The profile is the one entry left: personal goals were retired.
    check(key == "profile")?;
    let mut v = body.get("value").ok_or_else(ApiError::validation)?.clone();
    check(v.to_bytes().len() <= 2048 && v["kind"] == "profile")?;
    // The level is optional: older profiles kept one, setup no longer asks for it.
    check(v.get("level").is_none_or(|level| matches!(level.text(), "new" | "beginner" | "intermediate" | "advanced")))?;
    let priority = v.get("priority").ok_or_else(ApiError::validation)?;
    check(priority.is_null() || priority.as_str().is_some_and(is_puzzle))?;
    let at = string(&v, "completedAt", 24, 24)?;
    check(cell(db, "SELECT strftime('%Y-%m-%dT%H:%M:%fZ',?,'+0 days')", [at])? == at)?;
    let known = puzzles(&v["knownPuzzles"])?;
    if let Some(method) = v.get("priorityMethod") {
        check(METHODS[priority.text()].items().contains(method))?;
    }
    let learning = v.get("learningPuzzles").map(puzzles).transpose()?;
    if let Some(learning) = learning {
        check(if priority.is_null() { learning.is_empty() } else { learning.contains(priority) })?;
    }
    for (field, puzzles) in [("knownMethods", Some(known)), ("learningMethods", learning)] {
        let Some(methods) = v.get(field) else { continue };
        let (methods, puzzles) = methods.as_object().zip(puzzles).ok_or_else(ApiError::validation)?;
        for (puzzle, methods) in methods.iter() {
            check(puzzles.iter().any(|p| p == puzzle))?;
            let (methods, available) = (list(methods)?, list(&METHODS[puzzle])?);
            for (i, id) in methods.iter().enumerate() {
                check(available.contains(id) && !methods[..i].contains(id))?;
            }
        }
    }
    // The best single they had before Qbix, per known puzzle, in milliseconds: optional.
    if let Some(bests) = v.get("bests") {
        for (puzzle, ms) in bests.as_object().ok_or_else(ApiError::validation)?.iter() {
            check(known.iter().any(|p| p == puzzle) && ms.as_i64().is_some_and(|ms| (1..DAY_MS).contains(&ms)))?;
        }
    }
    // The 3×3 the player mains: any name, 60 characters at most.
    if let Some(cube) = v.get("mainCube") {
        check(cube.as_str().is_some_and(|name| !name.trim().is_empty() && name.chars().count() <= 60))?;
    }
    // Their WCA ID: 2009ZEMD01. Once the WCA's sign-in is set up, only the one it vouches for (wca_auth.rs), any other
    // left out rather than refused (a device's queued change must still go through); before, as they gave it.
    if let Some(id) = v.get("wcaId") {
        check(id.as_str().is_some_and(is_id))?;
        if vouched && cell(db, "SELECT wca_id FROM users WHERE id=?", [uid])? != *id {
            v.as_object_mut().and_then(|v| v.remove("wcaId"));
        }
    }
    // Separate statements keep the change-feed trigger's REPLACE policy effective on updates.
    let text = v.to_string();
    if one(db, "SELECT id FROM personal_entries WHERE user_id=? AND key=?", [uid, key])?.is_some() {
        exec(db, "UPDATE personal_entries SET value=?,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE user_id=? AND key=?", params![text, uid, key])?;
    } else {
        exec(db, "INSERT INTO personal_entries(user_id,key,value) VALUES(?,?,?)", params![uid, key, text])?;
    }
    let mut row = required(db, "SELECT * FROM personal_entries WHERE user_id=? AND key=?", [uid, key], "Unknown entry")?;
    row["value"] = v;
    Ok(row)
}

/// The best singles a player gave at setup, by puzzle, in milliseconds, from their profile entry's value.
pub fn bests(entry: &Value) -> HashMap<String, f64> {
    let value = parse(entry.text().as_bytes()).unwrap_or_default();
    let bests = value["bests"].as_object().into_iter().flat_map(Map::iter);
    bests.filter_map(|(puzzle, ms)| Some((puzzle.to_owned(), ms.as_f64()?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db::tests::memory, value::json};

    /// The profile's WCA ID is checked like its other fields, and kept only when the WCA vouches for it.
    #[test]
    fn a_profile_keeps_its_wca_id() {
        let db = memory();
        exec(&db, "INSERT INTO users(id,username) VALUES('u','sam')", []).unwrap();
        let profile = |id: Value| json!({"key": "profile", "value": {"kind": "profile", "knownPuzzles": ["333"], "priority": null, "completedAt": "2026-10-10T08:00:00.000Z", "wcaId": id}});
        let kept = |vouched| put(&db, "u", &profile(json!("2009ZEMD01")), vouched).unwrap()["value"]["wcaId"].take();
        assert_eq!(kept(false), "2009ZEMD01");
        for id in [json!("2009zemd01"), json!("2009ZEMD1"), json!(""), json!(2009), Value::Null] {
            assert!(put(&db, "u", &profile(id), false).is_err());
        }
        assert!(kept(true).is_null());
        exec(&db, "UPDATE users SET wca_id='2009ZEMD01'", []).unwrap();
        assert_eq!(kept(true), "2009ZEMD01");
        assert_eq!(cell(&db, "SELECT json_extract(value,'$.wcaId') FROM personal_entries WHERE user_id='u'", []).unwrap(), "2009ZEMD01");
    }

    #[test]
    fn a_profile_is_checked() {
        let db = memory();
        exec(&db, "INSERT INTO users(id,username) VALUES('u','sam')", []).unwrap();
        let full = json!({"kind": "profile", "level": "new", "priority": "333", "priorityMethod": "cfop", "completedAt": "2026-10-10T08:00:00.000Z", "knownPuzzles": ["333", "222"],
            "learningPuzzles": ["333"], "knownMethods": {"333": ["cfop"], "222": []}, "learningMethods": {"333": ["roux", "zz"]}, "bests": {"333": 9000}, "mainCube": "GAN 12"});
        let save = |value: &Value| put(&db, "u", &json!({"key": "profile", "value": value}), false);
        save(&full).unwrap();
        assert_eq!(bests(&full.to_string().into()), HashMap::from([("333".to_owned(), 9000.)]));
        for (key, bad) in [
            ("kind", json!("goal")),
            ("level", json!("expert")),
            ("priority", json!("999")),
            ("priorityMethod", json!("ortega")),
            ("completedAt", json!("2026-02-30T08:00:00.000Z")),
            ("knownPuzzles", json!(["333", "333"])),
            ("learningPuzzles", json!(["222"])),
            ("knownMethods", json!({"444": []})),
            ("learningMethods", json!({"333": ["zz", "zz"]})),
            ("bests", json!({"333": 86_400_000})),
            ("bests", json!({"444": 9000})),
            ("mainCube", json!("  ")),
        ] {
            let mut value = full.clone();
            value[key] = bad;
            assert_eq!(save(&value).unwrap_err().status, 422, "{key}");
        }
    }
}
