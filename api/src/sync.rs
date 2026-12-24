//! Durable, idempotent uploads and an incremental, account-scoped change feed.
//! Every mutation bumps the owner's cursor; live sockets stream its changed entities to other devices.

use crate::{
    AppState,
    accounts::{DAY_MS, digest, now},
    api::{self, Caller, learned_row, row_id, solve_row, string},
    db::{add_column, all, cell, exec, has_column, one},
    error::{ApiError, Result, fail},
    http::Reply,
    pack, practice,
    value::{Map, Value, parse},
};
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use std::collections::HashMap;

const TABLES: [&str; 5] = ["sessions", "solves", "learned_cases", "learning_group_orders", "personal_entries"];

pub fn migrate(db: &Connection) -> Result<()> {
    let fresh = one(db, "SELECT name FROM sqlite_master WHERE name='sync_changes'", [])?.is_none();
    db.execute_batch(
        "BEGIN IMMEDIATE;
        CREATE TABLE IF NOT EXISTS sync_receipts (
          user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
          operation_id TEXT NOT NULL, payload TEXT NOT NULL, result TEXT NOT NULL,
          PRIMARY KEY(user_id,operation_id));
        CREATE TABLE IF NOT EXISTS sync_changes (
          seq INTEGER PRIMARY KEY AUTOINCREMENT, user_id TEXT NOT NULL,
          kind TEXT NOT NULL, entity_id INTEGER NOT NULL, deleted INTEGER NOT NULL DEFAULT 0,
          UNIQUE(user_id,kind,entity_id));
        CREATE INDEX IF NOT EXISTS idx_sync_owner ON sync_changes(user_id,seq);",
    )?;
    for table in TABLES {
        for (event, row, deleted) in [("INSERT", "NEW", 0), ("UPDATE", "NEW", 0), ("DELETE", "OLD", 1)] {
            db.execute_batch(&format!(
                "CREATE TRIGGER IF NOT EXISTS sync_{table}_{event} AFTER {event} ON {table}
              WHEN {row}.user_id IS NOT NULL BEGIN
              INSERT OR REPLACE INTO sync_changes(user_id,kind,entity_id,deleted) VALUES({row}.user_id,'{table}',{row}.id,{deleted}); END;"
            ))?;
        }
        if fresh {
            db.execute_batch(&format!("INSERT INTO sync_changes(user_id,kind,entity_id) SELECT user_id,'{table}',id FROM {table} WHERE user_id IS NOT NULL;"))?;
        }
    }
    // Receipts expire (`prune`); those written before they had a date get theirs from the upgrade.
    if !has_column(db, "sync_receipts", "at")? {
        add_column(db, "sync_receipts", "at", "INTEGER NOT NULL DEFAULT 0")?;
        exec(db, "UPDATE sync_receipts SET at=?", [now()])?;
    }
    // Receipts are part of the database too; canonicalize only context fields, never user text. Payloads are digests
    // since receipts were made compact: only the older ones are JSON.
    db.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_sync_receipts_at ON sync_receipts(at);
        UPDATE sync_receipts SET payload=json_set(payload,'$.body.scrambleType','normal')
        WHERE CASE WHEN json_valid(payload) THEN json_extract(payload,'$.body.scrambleType') END IN ('competition','random-moves');
        UPDATE sync_receipts SET result=json_set(result,'$.scramble_type','normal')
        WHERE json_extract(result,'$.scramble_type') IN ('competition','random-moves');
        COMMIT;",
    )?;
    Ok(())
}

/// Latest change sequence owned by a user; devices compare it with their local cursor.
pub fn cursor(db: &Connection, uid: &str) -> Result<i64> {
    Ok(cell(db, "SELECT coalesce(max(seq),0) FROM sync_changes WHERE user_id=?||''", [uid])?.as_i64().unwrap_or(0))
}

/// Reads a JSON column, `fallback` when it is null; a malformed one is an internal error.
pub fn json_column(value: &Value, fallback: &str) -> Result<Value> {
    parse(value.as_str().unwrap_or(fallback).as_bytes()).ok_or_else(|| ApiError::internal("a stored JSON text is malformed"))
}

/// The most changes of a page, and of a packed one (pack.rs): at a sixth of the weight, a year of solves comes in two
/// round trips rather than twenty.
const ROWS: usize = 500;
const PACKED_ROWS: usize = 5000;

pub fn pull(db: &Connection, uid: &str, after: i64, learning_groups: bool, journey: bool) -> Result<Value> {
    page(db, uid, after, ROWS, learning_groups, journey)
}

fn page(db: &Connection, uid: &str, after: i64, limit: usize, learning_groups: bool, journey: bool) -> Result<Value> {
    let rows = all(db, "SELECT * FROM sync_changes WHERE user_id=?||'' AND seq>?+0 ORDER BY seq LIMIT ?+0", params![uid, after, limit as i64])?;
    let cursor = rows.last().and_then(|row| row["seq"].as_i64()).unwrap_or(after);
    let more = rows.len() == limit;
    // Older clients interpret unknown entities as solves. Only opted-in clients receive orders and entries.
    let told = |table: &str| match table {
        "learning_group_orders" => learning_groups,
        "personal_entries" => journey,
        _ => true,
    };
    // At most one indexed lookup per entity kind, rather than a query per change.
    // JSON binds the bounded page's IDs without generating hundreds of SQL variants.
    let mut entities = HashMap::new();
    for table in TABLES.into_iter().filter(|table| told(table)) {
        let changed = rows.iter().filter(|row| row["kind"] == table && row["deleted"] == 0);
        let ids = Value::list(changed.map(|row| &row["entity_id"]));
        if ids.items().is_empty() {
            continue;
        }
        // "+" keeps the owner out of the choice of an index: with it, SQLite plans the statement again at each page.
        let sql = format!("SELECT * FROM {table} WHERE id IN (SELECT value FROM json_each(?1)) AND +user_id=?2");
        for value in all(db, &sql, params![ids.to_string(), uid])? {
            entities.insert((table, value["id"].as_i64()), value);
        }
    }
    let mut changes = Vec::with_capacity(rows.len());
    for row in &rows {
        let table = row["kind"].text();
        if !told(table) {
            continue;
        }
        let value = match entities.remove(&(table, row["entity_id"].as_i64())) {
            Some(value) => entity(table, value)?,
            None => Value::Null,
        };
        changes.push(Map::from_iter([("id", row["entity_id"].clone()), ("kind", table.into()), ("value", value)]));
    }
    Ok(Map::from_iter([("changes", Value::from(changes)), ("cursor", cursor.into()), ("more", more.into())]).into())
}

/// A row as the clients read it: its JSON columns as what they hold.
fn entity(table: &str, mut row: Value) -> Result<Value> {
    match table {
        "sessions" => row["case_ids"] = json_column(&row["case_ids"], "[]")?,
        "solves" => return solve_row(row),
        "learned_cases" => return Ok(learned_row(row)),
        "learning_group_orders" => row["groups"] = json_column(&row["groups"], "[]")?,
        "personal_entries" => row["value"] = json_column(&row["value"], "null")?,
        _ => {}
    }
    Ok(row)
}

/// The native app's sync, one answer for both ways: the ids of what it just uploaded (`result`, `push`'s; null when it
/// only pulls), then every change since its cursor, its own included.
pub fn packed(db: &Connection, uid: &str, after: i64, result: &Value) -> Result<Reply> {
    let page = page(db, uid, after, PACKED_ROWS, true, true)?;
    let ids: Vec<i64> = result["results"].items().iter().map(|r| r["value"]["id"].as_i64().unwrap_or(0)).collect();
    Ok(Reply::Packed(pack::page(&ids, &page)))
}

/// How long an upload's receipt answers its retries; a device offline longer resends as new.
const RECEIPT_DAYS: i64 = 30;

/// What a receipt keeps of an operation's answer for its retries: the id a device maps its local row to, and a learning
/// order's groups. The rows themselves come back through the change feed.
fn compact(value: &Value) -> Value {
    let Some(row) = value.as_object() else { return Value::Null };
    Map::from_iter(["id", "track", "groups"].into_iter().filter_map(|key| Some((key, row.get(key)?)))).into()
}

/// Forgets expired receipts (hourly, with the request log).
pub fn prune(db: &Connection) -> Result<()> {
    exec(db, "DELETE FROM sync_receipts WHERE at<?", [now() - RECEIPT_DAYS * DAY_MS])?;
    Ok(())
}

/// Runs `f`, undone however it ends but by its commit, a panic included: left open, a transaction would take in every
/// write after it, and none would ever be kept.
fn transact<T>(db: &Connection, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    let value = f()?;
    tx.commit()?;
    Ok(value)
}

pub fn push(db: &Connection, state: &AppState, uid: &str, caller: &Caller, body: &Value) -> Result<Value> {
    let operations = body["operations"].items();
    if operations.is_empty() || operations.len() > 100 {
        return Err(ApiError::validation());
    }
    // On the disk before the answer: the app then drops its copy to send. The other writes wait for a checkpoint, and a
    // power cut undoes them, their ids and their place in the feed given again to other rows.
    db.execute_batch("PRAGMA synchronous=FULL")?;
    let results = transact(db, || operations.iter().map(|op| apply(db, state, uid, caller, op)).collect::<Result<Vec<_>>>());
    db.execute_batch("PRAGMA synchronous=NORMAL")?;
    if results.is_err() {
        // Kept, a refused batch sent again every few seconds would never find the tokens it needs.
        state.allowances.give_back(&format!("solves:{uid}"), caller.taken.take());
    }
    Ok(Map::from_iter([("results", results?)]).into())
}

/// One operation and its answer, the same again when it is sent again.
fn apply(db: &Connection, state: &AppState, uid: &str, caller: &Caller, op: &Value) -> Result<Map> {
    let mut op = op.clone();
    if let Some(kind) = op["body"]["scrambleType"].as_str().map(practice::normal) {
        let kind = kind.to_owned();
        op["body"]["scrambleType"] = kind.into();
    }
    let id = string(&op, "id", 1, 100)?;
    let answer = |value: Value| Ok(Map::from_iter([("id", id.into()), ("value", value)]));
    let payload = digest(&op.to_string());
    if let Some(receipt) = one(db, "SELECT payload,result FROM sync_receipts WHERE user_id=? AND operation_id=?", [uid, id])? {
        // Receipts from before digests kept the whole operation.
        let recorded = receipt["payload"].text();
        let same = if recorded.starts_with('{') { json_column(&receipt["payload"], "")? == op } else { recorded == payload };
        if !same {
            return fail(409, "Operation ID already used with different data");
        }
        return answer(json_column(&receipt["result"], "")?);
    }
    let method = string(&op, "method", 3, 6)?;
    let path = string(&op, "path", 1, 100)?;
    let of = |table| path.strip_prefix(table).and_then(row_id).is_some();
    let (solve, session) = (of("solves/"), of("sessions/"));
    let known = match method {
        "POST" => matches!(path, "sessions" | "solves"),
        "PATCH" => solve || session,
        "DELETE" => solve,
        "PUT" => matches!(path, "learned" | "learning-group-order" | "journey"),
        _ => false,
    };
    if !known {
        return Err(ApiError::validation());
    }
    let mut value = match api::route(db, state, method, path, &HashMap::new(), &op["body"], caller) {
        Ok(Reply::Json(value)) => value,
        Ok(_) => Value::Null,
        // Deletion wins over a late offline edit from another device.
        Err(error) if error.status == 404 && (solve || session) => Value::Null,
        Err(error) => return Err(error),
    };
    if method == "POST" {
        let at = string(&op, "createdAt", 24, 24)?;
        if cell(db, "SELECT strftime('%Y-%m-%dT%H:%M:%fZ',?)", [at])? != at {
            return Err(ApiError::validation());
        }
        exec(db, &format!("UPDATE {path} SET created_at=? WHERE id=? AND user_id=?"), params![at, value["id"], uid])?;
        value["created_at"] = at.into();
    }
    exec(
        db,
        "INSERT INTO sync_receipts(user_id,operation_id,payload,result,at) VALUES(?,?,?,?,?)",
        params![uid, id, payload, compact(&value).to_string(), now()],
    )?;
    answer(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db::tests::memory, value::json};

    /// The database of one account, `u`, with a way to push one operation as it does.
    struct Device {
        db: Connection,
        state: &'static AppState,
    }

    impl Device {
        fn new() -> Self {
            let db = memory();
            exec(&db, "INSERT INTO users(id,username) VALUES('u','sam')", []).unwrap();
            Self { db, state: AppState::test() }
        }

        fn push(&self, op: Value) -> Result<Value> {
            let result = push(&self.db, self.state, "u", &Caller::of("u"), &json!({"operations": [op]}))?;
            Ok(result["results"][0]["value"].clone())
        }

        fn solve(&self, id: &str, body: Value) -> Result<Value> {
            self.push(json!({"id": id, "method": "POST", "path": "solves", "createdAt": "2026-10-10T08:00:00.000Z", "body": body}))
        }

        fn pulled(&self) -> Vec<Value> {
            let page = pull(&self.db, "u", 0, false, false).unwrap();
            page["changes"].items().iter().map(|change| change["value"].clone()).collect()
        }
    }

    /// A session's name travels through the sync push: given at creation, renamed, cleared, and pulled by other devices.
    #[test]
    fn session_names_sync() {
        let device = Device::new();
        let body = json!({"mode": "playground", "caseIds": [], "puzzle": "333", "name": " Morning "});
        let created = device.push(json!({"id": "a", "method": "POST", "path": "sessions", "createdAt": "2026-10-10T08:00:00.000Z", "body": body})).unwrap();
        assert_eq!(created["name"], "Morning");
        let path = format!("sessions/{}", created["id"]);
        let rename = |id: &str, name: Value| device.push(json!({"id": id, "method": "PATCH", "path": path, "body": {"name": name}}));
        assert_eq!(rename("b", json!("Comp prep")).unwrap()["name"], "Comp prep");
        assert!(rename("c", json!("x".repeat(61))).is_err());
        let pulled = device.pulled();
        assert!(pulled.len() == 1 && pulled[0]["name"] == "Comp prep");
        assert!(rename("d", Value::Null).unwrap()["name"].is_null());
        // Renaming a session another device deleted is not an error.
        assert!(device.push(json!({"id": "e", "method": "PATCH", "path": "sessions/999", "body": {"name": "Gone"}})).unwrap().is_null());
        for path in ["sessions/+1", "sessions/0", "sessions/x", "solves/1/share"] {
            assert_eq!(device.push(json!({"id": path, "method": "PATCH", "path": path, "body": {"name": "x"}})).unwrap_err().status, 422);
        }
    }

    /// Solves arriving through the sync push are held to the route's limits, and their receipts keep only a digest of the
    /// operation and the id it made, until they expire.
    #[test]
    fn receipts_are_compact() {
        let device = Device::new();
        let solve = |id: &str, scramble: &str| device.solve(id, json!({"timeMs": 9000, "scramble": scramble}));
        assert_eq!(solve("long", &("R ".repeat(2000) + "U")).unwrap_err().status, 422);
        let cases = vec!["PLL Aa"; device.state.catalog.cases.items().len() + 1];
        let training = json!({"id": "cases", "method": "POST", "path": "sessions", "createdAt": "2026-10-10T08:00:00.000Z", "body": {"mode": "training", "caseIds": cases}});
        assert_eq!(device.push(training).unwrap_err().status, 422);
        let first = solve("ok", &"R ".repeat(2000)).unwrap();
        let receipt = one(&device.db, "SELECT payload,result FROM sync_receipts WHERE operation_id='ok'", []).unwrap().unwrap();
        assert_eq!(receipt["payload"].text().len(), 64);
        assert_eq!(receipt["result"], json!({"id": first["id"]}).to_string());
        assert_eq!(solve("ok", &"R ".repeat(2000)).unwrap(), json!({"id": first["id"]}));
        assert_eq!(solve("ok", "U").unwrap_err().status, 409);
        exec(&device.db, "UPDATE sync_receipts SET at=?", [now() - 31 * DAY_MS]).unwrap();
        prune(&device.db).unwrap();
        assert_eq!(cell(&device.db, "SELECT count(*) FROM sync_receipts", []).unwrap(), 0);
    }

    /// A push that panics halfway leaves nothing behind it, an open transaction least of all.
    #[test]
    fn a_push_that_panics_is_undone() {
        let device = Device::new();
        let halfway = || transact(&device.db, || -> Result<()> { exec(&device.db, "UPDATE users SET username='x'", []).and_then(|_| panic!("on purpose")) });
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(halfway)).is_err());
        assert!(device.db.is_autocommit());
        assert_eq!(cell(&device.db, "SELECT username FROM users", []).unwrap(), "sam");
        assert!(device.solve("after", json!({"timeMs": 9000})).is_ok());
    }

    /// What the app is told is kept is on the disk; the writes after it go back to waiting for a checkpoint.
    #[test]
    fn a_push_waits_for_the_disk() {
        let device = Device::new();
        let level = || cell(&device.db, "PRAGMA synchronous", []).unwrap();
        device.db.execute_batch("CREATE TABLE levels(at INTEGER); CREATE TRIGGER told AFTER INSERT ON sync_receipts BEGIN INSERT INTO levels SELECT synchronous FROM pragma_synchronous; END;").unwrap();
        device.solve("a", json!({"timeMs": 9000})).unwrap();
        assert_eq!(cell(&device.db, "SELECT at FROM levels", []).unwrap(), 2);
        assert_eq!(level(), 1);
        assert!(device.solve("b", json!({"timeMs": -1})).is_err());
        assert_eq!(level(), 1);
    }

    /// A solve timed in phases keeps its splits, rising and within the solve, and other devices pull them as a list.
    #[test]
    fn splits_sync() {
        let device = Device::new();
        let solve = |id: String, splits: Value| device.solve(&id, json!({"timeMs": 10000., "splits": splits}));
        let bad = [json!([]), json!([3000, 2000]), json!([10000]), json!([0]), json!("1,2"), json!([1, 2, 3, 4, 5, 6, 7, 8])];
        for (i, splits) in bad.into_iter().enumerate() {
            assert_eq!(solve(format!("bad{i}"), splits).unwrap_err().status, 422);
        }
        solve("ok".into(), json!([1500.4, 6000, 8200])).unwrap();
        solve("none".into(), Value::Null).unwrap();
        let pulled = device.pulled();
        assert_eq!(pulled.len(), 2);
        assert_eq!(pulled[0]["splits"].to_string(), "[1500,6000,8200]");
        assert!(pulled[1]["splits"].is_null());
    }

    /// Fewest Moves solves keep their move count and Multi-Blind ones their cubes, each on its own event only, and both
    /// reach the other devices.
    #[test]
    fn fewest_moves_and_multi_blind_results_sync() {
        let device = Device::new();
        let n = std::cell::Cell::new(0);
        let solve = |mut body: Value| {
            n.set(n.get() + 1);
            body["timeMs"] = 1_800_000.into();
            body["puzzle"] = "333".into();
            device.solve(&n.get().to_string(), body)
        };
        let moves = solve(json!({"solveMode": "fewest-moves", "moves": 28, "solution": "R U x Rw2"})).unwrap();
        assert!(moves["moves"] == 28 && moves["cubes_attempted"].is_null());
        let cubes = solve(json!({"solveMode": "multi-blind", "cubesSolved": 3, "cubesAttempted": 4})).unwrap();
        assert!(cubes["cubes_solved"] == 3 && cubes["cubes_attempted"] == 4 && cubes["moves"].is_null());
        for bad in [
            json!({"solveMode": "standard", "moves": 28}),
            json!({"solveMode": "fewest-moves", "moves": 28.5}),
            json!({"solveMode": "fewest-moves", "moves": 201}),
            json!({"solveMode": "fewest-moves", "cubesSolved": 2, "cubesAttempted": 2}),
            json!({"solveMode": "multi-blind", "cubesSolved": 5, "cubesAttempted": 4}),
            json!({"solveMode": "multi-blind", "cubesSolved": 1, "cubesAttempted": 1}),
            json!({"solveMode": "multi-blind", "cubesAttempted": 4}),
            json!({"solveMode": "multi-blind", "cubesSolved": 2, "cubesAttempted": 41}),
        ] {
            let text = bad.to_string();
            assert_eq!(solve(bad).unwrap_err().status, 422, "{text}");
        }
        // No race (duel, tournament) on them; Clock is one again.
        assert!(!practice::is_event("333fm") && !practice::is_event("333mbf") && practice::is_event("clock"));
        let pulled = device.pulled();
        assert!(pulled.len() == 2 && pulled[0]["moves"] == 28 && pulled[1]["cubes_attempted"] == 4);
    }
}
