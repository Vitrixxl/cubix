//! The account's synchronisation: the outbox goes up a batch at a time (POST /sync), the changes since the device's
//! cursor come down with its answer, or alone (GET /sync), packed (pack.rs) when the server knows how. The interface runs
//! the calls away from its thread; these functions say what to send and fold the answers into the store.
use crate::api::{Api, ApiError, Body};
use crate::date::Stamp;
use crate::rows::Word;
use crate::store::{Op, Session, Solve, Store};
use crate::time::to_hundredths;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// A batch of operations ready to go up, as /sync takes them.
#[derive(Clone, Debug)]
pub struct Push {
    pub ids: Vec<String>,
    pub body: Value,
}

/// The next batch: the outbox's first operations (a hundred at most) whose rows the server knows, in order. `single`
/// sends one alone (after a batch was refused, to find the one at fault).
pub fn next_push(store: &mut Store, single: bool) -> Option<Push> {
    let mut ids = vec![];
    let mut ops = vec![];
    let mut first = vec![];
    let mut pending_sessions = HashSet::new();
    let mut pending_solves = HashSet::new();
    let mut orphans = vec![];
    for (i, op) in store.outbox.iter().enumerate().filter(|(_, o)| o.error.is_none()) {
        if ops.len() == if single { 1 } else { 100 } { break }
        let resolved = resolve(store, op, &pending_sessions, &pending_solves);
        match resolved {
            Resolved::Ready(method, path, body) => {
                if op.kind == "session" { pending_sessions.insert(op.local); }
                if op.kind == "solve" { pending_solves.insert(op.local); }
                if !op.sent { first.push((i, (op.kind == "solve").then(|| body.clone()))) }
                ids.push(op.id.clone());
                ops.push(json!({ "id": op.id, "method": method, "path": path, "body": body, "createdAt": op.created_at }));
            }
            // Its row goes up in this batch, or was refused: it waits, and holds nothing else back.
            Resolved::Later => {}
            Resolved::Never => orphans.push(op.id.clone()),
        }
    }
    // Sent again, an operation is the same to the letter, whatever became of its row: the server knows it by that.
    for (i, body) in first {
        let Some(op) = store.outbox.get_mut(i) else { continue };
        op.sent = true;
        if let Some(body) = body { op.body = body }
    }
    // Changes to a row neither here nor on the server: nothing to send.
    if !orphans.is_empty() { store.outbox.retain(|o| !orphans.contains(&o.id)) }
    (!ops.is_empty()).then(|| Push { ids, body: json!({ "operations": ops }) })
}

enum Resolved {
    Ready(&'static str, String, Value),
    Later,
    Never,
}

fn resolve(store: &Store, op: &Op, pending_sessions: &HashSet<i64>, pending_solves: &HashSet<i64>) -> Resolved {
    let solve_id = |local: i64| match store.server_solve(local) {
        Some(id) => Ok(id),
        None if pending_solves.contains(&local) || store.outbox.iter().any(|o| o.kind == "solve" && o.local == local) => Err(Resolved::Later),
        None if local > 0 => Ok(local),
        None => Err(Resolved::Never),
    };
    let session_id = |local: i64| match store.session_row(local).and_then(|s| s.server_id) {
        Some(id) => Ok(id),
        None if pending_sessions.contains(&local) || store.outbox.iter().any(|o| o.kind == "session" && o.local == local) => Err(Resolved::Later),
        None if local > 0 => Ok(local),
        None => Err(Resolved::Never),
    };
    match op.kind.as_str() {
        "session" => Resolved::Ready("POST", "sessions".into(), op.body.clone()),
        "session-name" => match session_id(op.local) {
            Ok(id) => Resolved::Ready("PATCH", format!("sessions/{id}"), op.body.clone()),
            Err(r) => r,
        },
        "solve" => {
            let session = match op.body["sessionId"].as_i64().map(session_id) {
                Some(Ok(id)) => json!(id),
                Some(Err(Resolved::Later)) => return Resolved::Later,
                // Of no session, or of one that is gone: the solve goes up all the same.
                _ => Value::Null,
            };
            let mut body = op.body.clone();
            body["sessionId"] = session;
            Resolved::Ready("POST", "solves".into(), body)
        }
        "penalty" | "comment" | "solution" => match solve_id(op.local) {
            Ok(id) => Resolved::Ready("PATCH", format!("solves/{id}"), op.body.clone()),
            Err(r) => r,
        },
        // Its row is gone: the server's id was put in the operation.
        "delete" => match op.body.as_i64().map_or_else(|| solve_id(op.local), Ok) {
            Ok(id) => Resolved::Ready("DELETE", format!("solves/{id}"), Value::Null),
            Err(r) => r,
        },
        "learned" => Resolved::Ready("PUT", "learned".into(), op.body.clone()),
        "learning-order" => Resolved::Ready("PUT", "learning-group-order".into(), op.body.clone()),
        "journey" => Resolved::Ready("PUT", "journey".into(), op.body.clone()),
        _ => Resolved::Never,
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct PushResult {
    pub results: Vec<PushValue>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PushValue {
    pub id: String,
    #[serde(default)]
    pub value: Value,
}

/// The server took the batch: rows learn their server ids, the operations leave the outbox.
pub fn pushed(store: &mut Store, result: PushResult) {
    for r in result.results {
        let Some(i) = store.outbox.iter().position(|o| o.id == r.id) else { continue };
        let op = store.outbox.remove(i);
        let server = r.value.get("id").and_then(Value::as_i64);
        match op.kind.as_str() {
            "session" => if let (Some(s), Some(id)) = (store.sessions.find_mut(&op.local), server) { s.server_id = Some(id) },
            "solve" => if let Some(id) = server {
                if let Some(s) = store.solves.find_mut(&op.local) {
                    s.server_id = Some(id);
                } else if let Some(i) = store.outbox.iter().position(|o| o.kind == "delete" && o.local == op.local) && let Some(o) = store.outbox.get_mut(i) {
                    // Deleted here while it went up: this is what to delete there.
                    o.body = json!(id);
                }
            },
            _ => {}
        }
    }
}

/// What was refused is tried again: the server may take it since (once a run of the app).
pub fn retry(store: &mut Store) {
    let refused: Vec<usize> = store.outbox.iter().enumerate().filter(|(_, o)| o.error.is_some()).map(|(i, _)| i).collect();
    for i in refused { if let Some(op) = store.outbox.get_mut(i) { op.error = None } }
}

/// The batch of one operation was refused: it is marked, and the others go on.
pub fn refused(store: &mut Store, ids: &[String], message: String) {
    if let [id] = ids && let Some(op) = store.outbox.find_mut(id) {
        (op.error, op.sent) = (Some(message), false);
        let (solve, local) = (op.kind == "solve", op.local);
        // Deleted here meanwhile, and never there: nothing is left to say of it.
        if solve && store.get(local).is_none() { store.outbox.retain(|o| o.local != local) }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Page {
    pub changes: Vec<Change>,
    pub cursor: i64,
    #[serde(default)]
    pub more: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Change {
    pub kind: String,
    pub id: i64,
    pub value: Option<Value>,
}

/// What an exchange with the server brings: the ids of what went up, and the changes since the device's cursor (none from
/// an older server when something went up: they are asked for next).
#[derive(Clone, Debug, Default)]
pub struct Answer {
    pub pushed: Option<PushResult>,
    pub page: Option<Page>,
}

/// One exchange, away from the interface's thread: `push` goes up, if there is one, and the changes after `cursor` come
/// down.
pub fn exchange(api: &Api, cursor: i64, push: Option<&Push>) -> Result<Answer, ApiError> {
    let ask = |packed: u8| {
        let path = format!("sync?after={cursor}&learningGroups=1&journey=1&packed={packed}");
        // A page of a year's solves takes its time on a poor line.
        push.map_or_else(|| api.read(&path, 60), |p| api.sync(&path, &p.body))
    };
    let body = ask(1)?;
    match read(&body, push) {
        // A packed page that cannot be read is asked for again, plain.
        Err(_) if body.packed => read(&ask(0)?, push),
        answer => answer,
    }
}

fn read(body: &Body, push: Option<&Push>) -> Result<Answer, ApiError> {
    if body.packed {
        let (ids, page) = crate::pack::read(&body.bytes).map_err(|_| ApiError::Network("an unreadable page".into()))?;
        let results = |p: &Push| p.ids.iter().cloned().zip(&ids).map(|(id, n)| PushValue { id, value: if *n > 0 { json!({ "id": n }) } else { Value::Null } }).collect();
        return Ok(Answer { pushed: push.map(|p| PushResult { results: results(p) }), page: serde_json::from_value(page).ok() });
    }
    Ok(if push.is_some() { Answer { pushed: Some(body.json()?), page: None } } else { Answer { pushed: None, page: Some(body.json()?) } })
}

/// Folds a page of the server's changes into the store; a row with a change still waiting to go up keeps it.
pub fn merge(store: &mut Store, page: Page) {
    if page.cursor < store.cursor { return }
    // Looked up once for the whole page: which rows wait to go up, and which of those here the page is about.
    let mut waits: HashSet<(bool, i64)> = store.outbox.iter().filter(|o| o.kind != "learned").map(|o| (o.kind.starts_with("session"), o.local)).collect();
    let edited: HashSet<i64> = store.outbox.iter().filter(|o| matches!(o.kind.as_str(), "penalty" | "comment" | "solution")).map(|o| o.local).collect();
    let deleted: HashSet<i64> = store.outbox.iter().filter(|o| o.kind == "delete").filter_map(|o| o.body.as_i64()).collect();
    let mut changes = page.changes;
    // Sessions first: solves refer to them.
    changes.sort_by_key(|c| c.kind == "solves");
    let mut sessions: HashMap<i64, i64> = store.sessions.iter().filter_map(|s| Some((s.server_id?, s.id))).collect();
    let asked: HashSet<i64> = changes.iter().filter(|c| c.kind == "solves").map(|c| c.id).collect();
    let mut solves: HashMap<i64, (i64, Stamp)> = if asked.is_empty() { HashMap::new() } else { store.solves.iter().map(|s| (s.server_id.unwrap_or(s.id), (s.id, s.created_at))).filter(|s| asked.contains(&s.0)).collect() };
    // The solves the server has no id for yet, by what tells one from another; looked up if it has some not here.
    let mut waiting: Option<HashMap<Twin, (i64, Stamp)>> = None;
    let (mut found, mut left) = (HashSet::new(), HashSet::new());
    for change in changes {
        match change.kind.as_str() {
            "sessions" => {
                let local = sessions.get(&change.id).copied().unwrap_or(change.id);
                if waits.contains(&(true, local)) { continue }
                // What this version cannot read is not a deletion: what is here stays.
                let Ok(row) = change.value.map(serde_json::from_value::<Session>).transpose() else { continue };
                if let Some(i) = store.sessions.place(&local) { store.sessions.remove(i); }
                sessions.remove(&change.id);
                if let Some(mut s) = row {
                    s.id = local;
                    s.server_id = Some(change.id);
                    sessions.insert(change.id, local);
                    let i = store.sessions.partition_point(|x| x.created_at <= s.created_at);
                    store.sessions.insert(i, s);
                }
            }
            "solves" => {
                let Ok(row) = change.value.map(serde_json::from_value::<Solve>).transpose() else { continue };
                // Deleted here, which the server is about to be told.
                if row.is_some() && deleted.contains(&change.id) { continue }
                let mut here = solves.get(&change.id).copied();
                // One that waits to go up is there already: a file imported on two devices, an answer that was lost.
                if here.is_none() && let Some(s) = &row && let Some(mine) = waiting.get_or_insert_with(|| store.solves.iter().filter(|s| s.server_id.is_none()).map(|s| (twin(s), (s.id, s.created_at))).collect()).remove(&twin(s)) {
                    found.insert(mine.0);
                    if !edited.contains(&mine.0) { waits.remove(&(false, mine.0)); }
                    if let Some(i) = store.place_of(mine.0, mine.1) && let Some(s) = store.solves.get_mut(i) {
                        s.server_id = Some(change.id);
                        left.extend(s.session_id);
                    }
                    here = Some(mine);
                }
                let local = here.map_or(change.id, |h| h.0);
                let place = |store: &Store| here.and_then(|(id, at)| store.place_of(id, at));
                match row {
                    Some(mut s) => {
                        if waits.contains(&(false, local)) { continue }
                        s.id = local;
                        s.server_id = Some(change.id);
                        if let Some(sid) = s.session_id { s.session_id = Some(sessions.get(&sid).copied().unwrap_or(sid)) }
                        solves.insert(change.id, (local, s.created_at));
                        match place(store) {
                            // What this device sent up comes back as it is: nothing changes.
                            Some(i) if store.solves.get(i) == Some(&s) => {}
                            Some(i) if here.is_some_and(|h| h.1 == s.created_at) => if let Some(row) = store.solves.get_mut(i) { *row = s },
                            i => {
                                if let Some(i) = i { store.solves.remove(i); }
                                store.insert(s);
                            }
                        }
                    }
                    None => {
                        // A deletion on another device wins over an edit waiting here.
                        if let Some(i) = place(store) { store.solves.remove(i); }
                        solves.remove(&change.id);
                        if waits.contains(&(false, local)) { store.outbox.retain(|o| !(o.local == local && matches!(o.kind.as_str(), "penalty" | "comment" | "solution" | "delete"))) }
                    }
                }
            }
            "learned_cases" => {
                let Some(v) = change.value else { continue };
                let Some(case) = v.get("case_id").and_then(Value::as_str).map(String::from) else { continue };
                if store.outbox.iter().any(|o| o.kind == "learned" && o.body["caseId"] == json!(case)) { continue }
                if v.get("learned").and_then(Value::as_i64) == Some(1) {
                    let algs: Vec<String> = v.get("algs").and_then(|a| serde_json::from_value(a.clone()).ok()).or_else(|| v.get("alg").and_then(Value::as_str).map(|a| vec![a.to_string()])).unwrap_or_default();
                    store.learned.insert(case, algs);
                } else {
                    store.learned.remove(&case);
                }
            }
            "learning_group_orders" => {
                let Some(v) = change.value else { continue };
                let (Some(track), Some(groups)) = (v.get("track").and_then(Value::as_str), v.get("groups").and_then(|g| serde_json::from_value::<Vec<String>>(g.clone()).ok())) else { continue };
                if store.outbox.iter().any(|o| o.kind == "learning-order" && o.body["track"] == json!(track)) { continue }
                store.group_order.insert(track.into(), groups);
            }
            "personal_entries" => {
                let Some(v) = change.value else { continue };
                let Some(key) = v.get("key").and_then(Value::as_str) else { continue };
                if store.outbox.iter().any(|o| o.kind == "journey" && o.body["key"] == json!(key)) { continue }
                store.journey.insert(key.into(), v.get("value").cloned().unwrap_or(Value::Null));
            }
            _ => {}
        }
    }
    if !found.is_empty() {
        store.outbox.retain(|o| !(o.kind == "solve" && found.contains(&o.local)));
        // They are in the server's sessions now: one that was only theirs, and is not there, goes.
        for id in left {
            if store.session_row(id).is_some_and(|s| s.server_id.is_none()) && store.solves_of(id).next().is_none() { store.delete_session(id) }
        }
    }
    store.cursor = page.cursor;
}

/// What makes two solves the same one, whatever their ids: the event, the moment and the time, as the server keeps it.
type Twin = (i64, u64, Word, Word);
fn twin(s: &Solve) -> Twin { (s.at(), to_hundredths(s.time_ms), s.puzzle_id, s.solve_mode) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::puzzles::Context;
    use crate::store::{NewSolve, User};

    #[test]
    fn pushes_in_order_and_merges() {
        let mut s = Store::memory();
        s.sign_in(User { id: "u".into(), username: "dev".into(), is_guest: false, created_at: String::new(), wca_id: None }, "t".into());
        let c = Context::default();
        let session = s.session(&c);
        let solve = s.add(Some(session), &c, NewSolve { time_ms: 9_000, ..Default::default() });
        // The solve waits for its session's id.
        let push = next_push(&mut s, false).unwrap();
        assert_eq!(push.ids.len(), 1);
        pushed(&mut s, PushResult { results: vec![PushValue { id: push.ids[0].clone(), value: json!({ "id": 40 }) }] });
        let push = next_push(&mut s, false).unwrap();
        assert_eq!(push.body["operations"][0]["body"]["sessionId"], 40);
        pushed(&mut s, PushResult { results: vec![PushValue { id: push.ids[0].clone(), value: json!({ "id": 900 }) }] });
        assert!(s.outbox.is_empty());
        assert_eq!(s.server_solve(solve), Some(900));
        // Another device's solve, and the deletion of ours.
        let page: Page = serde_json::from_value(json!({ "cursor": 5, "changes": [
            { "kind": "solves", "id": 901, "value": { "id": 901, "session_id": 40, "case_id": null, "time_ms": 8000, "penalty": "+2", "scramble": "R", "created_at": "2026-11-22T10:00:00.000Z", "puzzle_id": "333", "solve_mode": "standard", "scramble_type": "normal" } },
            { "kind": "solves", "id": 900, "value": null },
            { "kind": "learned_cases", "id": 1, "value": { "id": 1, "case_id": "OLL 27", "learned": 1, "algs": ["R U R' U R U2 R'"] } }
        ] })).unwrap();
        merge(&mut s, page);
        assert!(s.get(solve).is_none());
        assert_eq!(s.get(901).unwrap().session_id, Some(session));
        assert!(s.is_learned("OLL 27"));
        assert_eq!(s.cursor, 5);
    }

    #[test]
    fn an_answer_is_read_packed_or_plain() {
        let push = Push { ids: ["a", "b", "c"].map(String::from).to_vec(), body: Value::Null };
        // The ids go to the operations in their order; one that made nothing has none.
        let packed = Body { packed: true, bytes: include_bytes!("../../../tests/fixtures/sync-page.bin").to_vec() };
        let answer = read(&packed, Some(&push)).unwrap();
        assert_eq!(answer.pushed.unwrap().results.iter().map(|r| (r.id.as_str(), r.value["id"].as_i64())).collect::<Vec<_>>(), [("a", Some(901)), ("b", None), ("c", Some(902))]);
        // The same page, whichever way it came, leaves the same store.
        let plain = Body { packed: false, bytes: include_bytes!("../../../tests/fixtures/sync-page.json").to_vec() };
        let fold = |body: &Body| {
            let mut s = Store::memory();
            merge(&mut s, read(body, None).unwrap().page.unwrap());
            assert_eq!((s.cursor, s.sessions.len()), (80600, 3));
            serde_json::to_value(&s).unwrap()
        };
        assert_eq!(fold(&packed), fold(&plain));
        // An older server answers an upload with its results alone, and a page that is not one is no refusal.
        let old = Body { packed: false, bytes: br#"{"results":[{"id":"a","value":{"id":4,"time_ms":1}}]}"#.to_vec() };
        let answer = read(&old, Some(&push)).unwrap();
        assert!(answer.page.is_none() && answer.pushed.unwrap().results[0].value["id"] == 4);
        assert!(!read(&Body { packed: false, bytes: b"<html>Sign in to the hotel".to_vec() }, None).unwrap_err().refused());
    }

    #[test]
    fn a_full_page_replaces_the_rows_already_here() {
        let mut s = Store::memory();
        s.sign_in(User { id: "u".into(), username: "dev".into(), is_guest: false, created_at: String::new(), wca_id: None }, "t".into());
        let c = Context::default();
        let mine = s.add(None, &c, NewSolve { time_ms: 9_000, ..Default::default() });
        let push = next_push(&mut s, false).unwrap();
        pushed(&mut s, PushResult { results: vec![PushValue { id: push.ids[0].clone(), value: json!({ "id": 950 }) }] });
        let page = |ms: i64| serde_json::from_value::<Page>(json!({ "cursor": ms, "changes": (900..1100).map(|id| json!({ "kind": "solves", "id": id, "value": { "id": id, "time_ms": ms, "penalty": "none", "created_at": crate::date::iso(id * 1000) } })).collect::<Vec<_>>() })).unwrap();
        for ms in [1000, 2000] {
            merge(&mut s, page(ms));
            assert_eq!((s.solves.len(), s.solves.iter().all(|x| x.time_ms as i64 == ms), s.get(mine).unwrap().server_id), (200, true, Some(950)));
        }
    }

    #[test]
    fn a_row_told_twice_in_a_page_is_there_once() {
        let mut s = Store::memory();
        let solve = |id: i64, ms: i64| json!({ "kind": "solves", "id": id, "value": { "id": id, "session_id": 40, "case_id": null, "time_ms": ms, "penalty": "none", "scramble": "R", "created_at": "2026-11-22T10:00:00.000Z", "puzzle_id": "333", "solve_mode": "standard", "scramble_type": "normal" } });
        let page = |cursor: i64, changes: Value| serde_json::from_value::<Page>(json!({ "cursor": cursor, "changes": changes })).unwrap();
        merge(&mut s, page(1, json!([solve(901, 8_000), solve(902, 7_000), solve(901, 8_500), solve(902, 7_100), { "kind": "solves", "id": 902, "value": null }])));
        assert_eq!((s.solves.len(), s.get(901).unwrap().time_ms), (1, 8_500));
        merge(&mut s, page(2, json!([solve(901, 8_600)])));
        assert_eq!((s.solves.len(), s.get(901).unwrap().time_ms), (1, 8_600));
        merge(&mut s, page(3, json!([{ "kind": "solves", "id": 901, "value": null }, solve(901, 9_000)])));
        assert_eq!((s.solves.len(), s.get(901).unwrap().time_ms), (1, 9_000));
        // Told as it is here, nothing changes; made at another time, it goes in its place.
        merge(&mut s, page(4, json!([solve(902, 7_000), solve(903, 6_000)])));
        let before = s.state();
        merge(&mut s, page(5, json!([solve(902, 7_000)])));
        assert_eq!(s.state(), before);
        let mut later = solve(901, 9_100);
        later["value"]["created_at"] = json!("2026-11-23T10:00:00.000Z");
        merge(&mut s, page(6, json!([later, solve(902, 7_200)])));
        assert_eq!(s.solves.iter().map(|x| (x.id, x.time_ms)).collect::<Vec<_>>(), [(902, 7_200), (903, 6_000), (901, 9_100)]);
    }

    #[test]
    fn a_refused_session_holds_nothing_else_back() {
        let mut s = Store::memory();
        s.sign_in(User { id: "u".into(), username: "dev".into(), is_guest: false, created_at: String::new(), wca_id: None }, "t".into());
        let (odd, usual) = (Context::new("333", "standard", "xcross-4"), Context::default());
        let (a, b) = (s.session(&odd), s.session(&usual));
        s.add(Some(a), &odd, NewSolve { time_ms: 1_000, ..Default::default() });
        let kept = s.add(Some(b), &usual, NewSolve { time_ms: 9_000, ..Default::default() });
        // The first session is refused, alone; the second goes up, then its solve.
        let push = next_push(&mut s, true).unwrap();
        refused(&mut s, &push.ids, "no".into());
        let push = next_push(&mut s, false).unwrap();
        assert_eq!(push.ids.len(), 1);
        pushed(&mut s, PushResult { results: vec![PushValue { id: push.ids[0].clone(), value: json!({ "id": 40 }) }] });
        let push = next_push(&mut s, false).unwrap();
        assert_eq!((push.ids.len(), &push.body["operations"][0]["body"]["sessionId"]), (1, &json!(40)));
        pushed(&mut s, PushResult { results: vec![PushValue { id: push.ids[0].clone(), value: json!({ "id": 900 }) }] });
        assert_eq!(s.server_solve(kept), Some(900));
        // Its own solve waits for it, unlost, until the session is tried again and taken.
        assert!(next_push(&mut s, false).is_none());
        assert_eq!(s.outbox.len(), 2);
        retry(&mut s);
        assert_eq!(next_push(&mut s, false).unwrap().body["operations"][0]["path"], "sessions");
        // A change to a row that is nowhere leaves.
        s.outbox.clear();
        s.outbox.push(crate::store::Op { id: "x".into(), kind: "delete".into(), local: -99, body: Value::Null, created_at: String::new(), error: None, sent: false });
        assert!(next_push(&mut s, false).is_none() && s.outbox.is_empty());
    }

    /// What go-api does of a batch and of a pull: receipts by the operation's id, times to the hundredth, a row dated by
    /// its operation, the changes in the order they were made.
    #[derive(Default)]
    struct Server {
        rows: std::collections::BTreeMap<i64, (&'static str, Value)>,
        changes: std::collections::BTreeMap<i64, (&'static str, i64)>,
        receipts: HashMap<String, (Value, Value)>,
        seq: i64,
    }

    impl Server {
        fn changed(&mut self, kind: &'static str, id: i64) {
            self.changes.retain(|_, c| *c != (kind, id));
            self.seq += 1;
            self.changes.insert(self.seq, (kind, id));
        }

        fn exchange(&mut self, after: i64, push: Option<&Push>) -> Answer {
            let ops: Vec<Value> = push.map_or(vec![], |p| p.body["operations"].as_array().unwrap().clone());
            let mut results = vec![];
            for op in ops {
                let id = op["id"].as_str().unwrap().to_string();
                if let Some((was, value)) = self.receipts.get(&id) {
                    assert_eq!(*was, op, "sent again as another");
                    results.push(PushValue { id, value: value.clone() });
                    continue;
                }
                let (path, body) = (op["path"].as_str().unwrap(), &op["body"]);
                let row = path.split_once('/').map(|p| p.1.parse::<i64>().unwrap());
                let value = match (op["method"].as_str().unwrap(), row) {
                    ("POST", _) => {
                        let (id, kind) = (self.seq + 1000, if path == "solves" { "solves" } else { "sessions" });
                        let row = if kind == "solves" { json!({ "id": id, "session_id": body["sessionId"], "time_ms": body["timeMs"].as_u64().unwrap() / 10 * 10, "penalty": body["penalty"], "comment": body["comment"], "created_at": op["createdAt"] }) } else { json!({ "id": id, "mode": body["mode"], "name": body["name"], "created_at": op["createdAt"] }) };
                        assert!(body["sessionId"].as_i64().is_none_or(|s| self.rows.contains_key(&s)), "a session it has");
                        self.rows.insert(id, (kind, row));
                        self.changed(kind, id);
                        json!({ "id": id })
                    }
                    ("PATCH", Some(id)) => {
                        if let Some(row) = self.rows.get_mut(&id) {
                            for (k, v) in body.as_object().unwrap() { row.1[k] = v.clone() }
                            self.changed("solves", id);
                        }
                        Value::Null
                    }
                    ("DELETE", Some(id)) => {
                        if self.rows.remove(&id).is_some() { self.changed("solves", id) }
                        Value::Null
                    }
                    _ => Value::Null,
                };
                self.receipts.insert(id.clone(), (op.clone(), value.clone()));
                results.push(PushValue { id, value });
            }
            let changes = self.changes.range(after + 1..).map(|(_, (kind, id))| Change { kind: kind.to_string(), id: *id, value: self.rows.get(id).map(|r| r.1.clone()) }).collect();
            Answer { pushed: push.map(|_| PushResult { results }), page: Some(Page { changes, cursor: self.seq, more: false }) }
        }

        fn solves(&self) -> Vec<Seen> {
            let mut all: Vec<Seen> = self.rows.values().filter(|r| r.0 == "solves").map(|r| serde_json::from_value::<Solve>(r.1.clone()).unwrap()).map(|s| seen(&s)).collect();
            all.sort();
            all
        }
    }

    /// A solve as anyone sees it, whatever its ids.
    type Seen = (u64, i64, String, Option<String>);
    fn seen(s: &Solve) -> Seen { (s.time_ms, s.at(), format!("{:?}", s.penalty), s.comment.clone()) }
    fn all(s: &Store) -> Vec<Seen> {
        let mut all: Vec<Seen> = s.solves.iter().map(seen).collect();
        all.sort();
        all
    }
    fn fold(s: &mut Store, a: Answer) {
        if let Some(r) = a.pushed { pushed(s, r) }
        if let Some(p) = a.page { merge(s, p) }
    }
    fn settle(s: &mut Store, server: &mut Server) {
        while let Some(p) = next_push(s, false) {
            let a = server.exchange(s.cursor, Some(&p));
            fold(s, a);
        }
        let a = server.exchange(s.cursor, None);
        fold(s, a);
    }
    fn me(id: &str) -> User { User { id: id.into(), username: id.into(), is_guest: false, created_at: String::new(), wca_id: None } }
    fn timed(s: &mut Store, ms: u64) -> i64 {
        let c = Context::default();
        let session = s.session(&c);
        s.add(Some(session), &c, NewSolve { time_ms: ms, at: Some(1_700_000_000_000 + ms as i64 * 100), ..Default::default() })
    }

    /// Two devices of an account that time, edit, delete and undo as it comes, whose answers are lost one time in four and
    /// come while something else is done: both end with what the server has, no solve lost, none there twice.
    #[test]
    fn whatever_happens_nothing_is_lost_nor_doubled() {
        use crate::time::Penalty;
        for seed in 0..60 {
            let (mut server, mut rng) = (Server::default(), crate::Rng::new(seed));
            let mut devices = [Store::memory(), Store::memory()];
            for d in &mut devices { d.sign_in(me("u"), "t".into()) }
            let mut gone: [Option<Solve>; 2] = [None, None];
            // What became of each solve, the devices that deleted it and how many times each took it back.
            let mut there: HashMap<u64, (bool, HashSet<usize>, [usize; 2])> = HashMap::new();
            let mut time = 5000;
            let mut act = |d: &mut Store, w: usize, gone: &mut Option<Solve>, rng: &mut crate::Rng| {
                let any = (!d.solves.is_empty()).then(|| d.solves.get(rng.below(d.solves.len())).unwrap().id);
                match (rng.below(6), any) {
                    (0, Some(id)) => {
                        let s = d.remove(id).unwrap();
                        let known = there.get_mut(&s.time_ms).unwrap();
                        known.0 = false;
                        known.1.insert(w);
                        *gone = Some(s);
                    }
                    (1, _) => if let Some(s) = gone.take() {
                        let known = there.get_mut(&s.time_ms).unwrap();
                        known.0 = true;
                        known.2[w] += 1;
                        d.restore(s);
                    },
                    (2, Some(id)) => d.set_penalty(id, [Penalty::None, Penalty::Plus2, Penalty::Dnf][rng.below(3)]),
                    (3, Some(id)) => d.set_comment(id, Some(format!("note {}", rng.below(99)))),
                    _ => {
                        time += 10;
                        timed(d, time);
                        there.insert(time, (true, HashSet::new(), [0; 2]));
                    }
                }
            };
            for _ in 0..120 {
                let w = rng.below(2);
                let d = &mut devices[w];
                if rng.below(3) > 0 {
                    act(d, w, &mut gone[w], &mut rng);
                    continue;
                }
                let push = next_push(d, false);
                let answer = server.exchange(d.cursor, push.as_ref());
                if rng.below(2) == 0 { act(d, w, &mut gone[w], &mut rng) }
                if rng.below(4) > 0 { fold(d, answer) }
            }
            for _ in 0..2 { for d in &mut devices { settle(d, &mut server) } }
            assert_eq!(all(&devices[0]), server.solves(), "seed {seed}");
            assert_eq!(all(&devices[1]), server.solves(), "seed {seed}");
            assert!(devices.iter().all(|d| d.outbox.is_empty()), "seed {seed}");
            for (time, (kept, by, back)) in there {
                let n = server.solves().iter().filter(|s| s.0 == time).count();
                // Deleted by both, one may not have known of the other's undoing; taken back by both at once, each brings its own.
                if by.len() < 2 { assert_eq!(n, kept as usize, "seed {seed}, {time}") } else { assert!(n <= 1 + back[0].min(back[1]), "seed {seed}, {time}: {n}") }
            }
        }
    }

    #[test]
    fn a_guests_solves_keep_their_dates_and_are_not_doubled() {
        let mut server = Server::default();
        let mut first = Store::memory();
        for i in 0..150 { timed(&mut first, 9000 + i * 7); }
        let was: Vec<(i64, u64)> = first.solves.iter().map(|s| (s.at(), s.time_ms / 10 * 10)).collect();
        first.sign_in(me("u"), "t".into());
        settle(&mut first, &mut server);
        assert_eq!(first.solves.iter().map(|s| (s.at(), s.time_ms)).collect::<Vec<_>>(), was);
        // Another device, that had the same ones and one more before it signed in: all comes down, then what is new goes up.
        let mut other = Store::memory();
        for i in 0..150 { timed(&mut other, 9000 + i * 7); }
        other.sign_in(me("u"), "t".into());
        let extra = timed(&mut other, 60_000);
        other.set_comment(extra, Some("mine".into()));
        let a = server.exchange(0, None);
        fold(&mut other, a);
        assert_eq!((other.solves.len(), other.outbox.iter().filter(|o| o.kind == "solve").count()), (151, 1));
        settle(&mut other, &mut server);
        settle(&mut first, &mut server);
        assert_eq!((all(&first).len(), all(&first)), (151, all(&other)));
    }

    #[test]
    fn what_an_account_left_comes_back_with_it() {
        let (mut one, mut two) = (Server::default(), Server::default());
        let mut s = Store::memory();
        s.sign_in(me("one"), "t".into());
        let (edited, deleted) = (timed(&mut s, 9000), timed(&mut s, 9100));
        settle(&mut s, &mut one);
        // Offline, or its session over: an edit, a deletion and a new solve that did not go up.
        s.set_comment(edited, Some("kept".into()));
        s.remove(deleted);
        timed(&mut s, 9200);
        s.recognition.push(crate::training::RecogSession { at: 5, ..Default::default() });
        // Another account, straight away or after signing out: nothing of the first is its own.
        s.sign_in(me("two"), "t2".into());
        assert_eq!((s.solves.len(), s.outbox.len(), s.recognition.len(), s.cursor), (0, 0, 0, 0));
        timed(&mut s, 7000);
        settle(&mut s, &mut two);
        s.sign_out();
        assert!(s.solves.is_empty() && s.left.contains_key("one") && !s.left.contains_key("two"));
        s.sign_in(me("one"), "t3".into());
        let a = one.exchange(0, None);
        fold(&mut s, a);
        settle(&mut s, &mut one);
        assert_eq!((all(&s), s.recognition.len(), s.left.len()), (one.solves(), 1, 0));
        assert_eq!(all(&s).iter().map(|x| (x.0, x.3.as_deref())).collect::<Vec<_>>(), [(9000, Some("kept")), (9200, None)]);
        assert_eq!(two.solves().len(), 1);
        // An account deleted leaves nothing.
        timed(&mut s, 9300);
        s.forget();
        assert!(s.left.is_empty() && s.solves.is_empty());
    }

    #[test]
    fn a_row_it_cannot_read_is_not_a_deletion() {
        let mut s = Store::memory();
        s.sign_in(me("u"), "t".into());
        let page = |cursor: i64, penalty: &str| serde_json::from_value::<Page>(json!({ "cursor": cursor, "changes": [{ "kind": "solves", "id": 7, "value": { "id": 7, "time_ms": 8000, "penalty": penalty, "created_at": "2026-11-22T10:00:00.000Z" } }] })).unwrap();
        merge(&mut s, page(1, "none"));
        merge(&mut s, page(2, "+4"));
        assert_eq!((s.solves.len(), s.cursor), (1, 2));
    }

    #[test]
    fn a_deleted_solve_does_not_show_again_meanwhile() {
        let mut server = Server::default();
        let (mut mine, mut other) = (Store::memory(), Store::memory());
        for d in [&mut mine, &mut other] { d.sign_in(me("u"), "t".into()) }
        let id = timed(&mut mine, 9000);
        settle(&mut mine, &mut server);
        settle(&mut other, &mut server);
        let theirs = other.solves.last().unwrap().id;
        other.set_comment(theirs, Some("edited".into()));
        settle(&mut other, &mut server);
        // The deletion waits; what comes down is older than it.
        mine.remove(id);
        let a = server.exchange(mine.cursor, None);
        fold(&mut mine, a);
        assert!(mine.solves.is_empty());
        settle(&mut mine, &mut server);
        settle(&mut other, &mut server);
        assert!(server.solves().is_empty() && mine.solves.is_empty() && other.solves.is_empty());
    }

    #[test]
    fn a_batch_sent_again_is_the_same_whatever_happened_since() {
        let mut server = Server::default();
        let mut s = Store::memory();
        s.sign_in(me("u"), "t".into());
        timed(&mut s, 9000);
        settle(&mut s, &mut server);
        let session = s.solves.last().unwrap().session_id.unwrap();
        let id = timed(&mut s, 9100);
        let push = next_push(&mut s, false);
        server.exchange(s.cursor, push.as_ref());
        // The answer was lost, then the solve was altered and its session deleted: the server refuses another body under an id it knows.
        s.set_comment(id, Some("new".into()));
        s.delete_session(session);
        settle(&mut s, &mut server);
        assert!(server.solves().is_empty() && s.solves.is_empty() && s.outbox.is_empty());
    }

    #[test]
    fn a_refused_solve_deleted_meanwhile_leaves_nothing() {
        let mut s = Store::memory();
        s.sign_in(me("u"), "t".into());
        let id = s.add(None, &Context::default(), NewSolve { time_ms: 9000, ..Default::default() });
        let push = next_push(&mut s, true).unwrap();
        s.remove(id);
        assert_eq!(s.outbox.len(), 2);
        refused(&mut s, &push.ids, "no".into());
        assert!(s.outbox.is_empty());
        // Refused while it was here, then deleted: as if it never went.
        let id = s.add(None, &Context::default(), NewSolve { time_ms: 9000, ..Default::default() });
        let push = next_push(&mut s, true).unwrap();
        refused(&mut s, &push.ids, "no".into());
        s.remove(id);
        assert!(s.outbox.is_empty());
    }
}
