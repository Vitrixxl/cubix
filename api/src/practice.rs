//! Stable puzzle / scramble / solve-mode labels, shared with the shared puzzle registry.

use crate::{
    db::{all, exec},
    error::{ApiError, Result, fail},
    http::Reply,
    value::{Value, parse},
};
use rusqlite::Connection;
use std::{collections::HashMap, sync::LazyLock};

static REGISTRY: LazyLock<Value> = LazyLock::new(|| parse(include_bytes!("../../data/puzzles.json")).expect("puzzles.json"));

fn puzzle(id: &str) -> Result<&'static Value> {
    REGISTRY["puzzles"].items().iter().find(|p| p["id"] == id).ok_or_else(ApiError::validation)
}

/// Whether the registry still has this puzzle: rows of a retired one stay in the database, unlisted.
pub fn is_puzzle(id: &str) -> bool {
    puzzle(id).is_ok()
}

/// The puzzles of the registry, by their ids.
pub fn puzzles() -> impl Iterator<Item = &'static str> {
    REGISTRY["puzzles"].items().iter().map(|puzzle| puzzle["id"].text())
}

/// A puzzle's name (`3×3`); none once it is retired.
pub fn puzzle_label(id: &str) -> &str {
    puzzle(id).map_or("", |puzzle| puzzle["label"].text())
}

/// Whether a timed event of the registry (`333`, `333oh`…) has this id, as duels and tournaments race on: Fewest Moves
/// and Multi-Blind are no race.
pub fn is_event(id: &str) -> bool {
    let event = REGISTRY["events"].items().iter().find(|e| e["id"] == id);
    event.is_some_and(|e| e["solveMode"] != "fewest-moves" && e["solveMode"] != "multi-blind")
}

/// The text at `key`, absent, or a validation error for any other value.
fn supplied<'a>(value: &'a Value, key: &str) -> Result<Option<&'a str>> {
    value.get(key).map(|v| v.as_str().ok_or_else(ApiError::validation)).transpose()
}

pub fn normal(kind: &str) -> &str {
    match kind {
        "competition" | "random-moves" => "normal",
        _ => kind,
    }
}

fn cube(size: i64) -> String {
    size.to_string().repeat(3)
}

pub fn puzzle_of(value: &Value) -> String {
    value["puzzle_id"].as_str().map_or_else(|| cube(value["cube_size"].as_i64().unwrap_or(3)), str::to_owned)
}

#[derive(Debug, PartialEq)]
pub struct Context {
    pub puzzle: String,
    pub solve_mode: String,
    pub scramble_type: String,
}

impl Context {
    pub fn of(value: &Value) -> Self {
        let kind = value["scramble_type"].as_str().unwrap_or_else(|| {
            let training = value["mode"] == "training" || value["algorithms"].as_array().is_some() || !value["case_id"].text().is_empty();
            if training { "case" } else { "normal" }
        });
        Self {
            puzzle: puzzle_of(value),
            solve_mode: value["solve_mode"].as_str().unwrap_or("standard").into(),
            scramble_type: normal(kind).into(),
        }
    }

    /// `fallback` is the session or case the body inherits from.
    pub fn from_body(body: &Value, fallback: Option<&Value>, training: bool) -> Result<Self> {
        let size = |v: &Value| v.as_i64().filter(|s| (2..=7).contains(s)).ok_or_else(ApiError::validation);
        let legacy_size = body.get("cubeSize").map(size).transpose()?;
        let inherited = fallback.map(Self::of);
        let id = match (supplied(body, "puzzle")?, legacy_size, &inherited) {
            (Some(id), ..) => id.to_owned(),
            (None, Some(size), _) => cube(size),
            (None, None, Some(inherited)) => inherited.puzzle.clone(),
            (None, None, None) => "333".into(),
        };
        let info = puzzle(&id)?;
        if legacy_size.is_some_and(|size| info["cubeSize"] != size) {
            return fail(400, "Puzzle and cube size do not match.");
        }
        let mode = supplied(body, "solveMode")?.or(inherited.as_ref().map(|c| c.solve_mode.as_str())).unwrap_or("standard");
        let kind = supplied(body, "scrambleType")?.or(inherited.as_ref().map(|c| c.scramble_type.as_str()));
        let kind = normal(kind.unwrap_or(if training { "case" } else { "normal" }));
        validate_mode(mode)?;
        if if training { kind != "case" } else { !info["scrambles"].items().iter().any(|v| v == kind) } {
            return fail(400, "Scramble type and puzzle do not match.");
        }
        Ok(Self { solve_mode: mode.into(), scramble_type: kind.into(), puzzle: id })
    }

    /// None for a puzzle that is not a cube.
    pub fn cube_size(&self) -> Option<i64> {
        puzzle(&self.puzzle).ok()?["cubeSize"].as_i64()
    }
}

fn validate_mode(mode: &str) -> Result<()> {
    let known = REGISTRY["solveModes"].items().iter().any(|m| m["id"] == mode);
    if known { Ok(()) } else { Err(ApiError::validation()) }
}

pub struct Filter {
    pub puzzle: String,
    pub solve_mode: String,
    pub scramble_type: Option<String>,
}

pub fn filter(query: &HashMap<String, String>) -> Result<Filter> {
    let id = match query.get("puzzle") {
        Some(id) => id.clone(),
        None => {
            let size = query.get("cubeSize").map_or(Ok(3), |s| s.parse());
            cube(size.ok().filter(|s| (2..=7).contains(s)).ok_or_else(ApiError::validation)?)
        }
    };
    let info = puzzle(&id)?;
    let mode = query.get("solveMode").map_or("standard", String::as_str);
    validate_mode(mode)?;
    let kind = query.get("scrambleType").map(|kind| normal(kind).to_owned());
    if kind.as_ref().is_some_and(|k| k != "case" && !info["scrambles"].items().iter().any(|v| v == k)) {
        return Err(ApiError::validation());
    }
    Ok(Filter { puzzle: id, solve_mode: mode.into(), scramble_type: kind })
}

/// The catalogue's cases or sets of the filter's puzzle, written from where they are: thousands of them.
pub fn catalog(values: &Value, filter: &Filter) -> Reply {
    let mut out = vec![b'['];
    for value in values.items().iter().filter(|value| puzzle_of(value) == filter.puzzle) {
        if out.len() > 1 {
            out.push(b',');
        }
        value.write(&mut out);
    }
    out.push(b']');
    Reply::Text(out)
}

pub fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch("BEGIN IMMEDIATE")?;
    let result = ["sessions", "solves"].into_iter().try_for_each(|table| migrate_table(db, table));
    if result.is_ok() {
        db.execute_batch("COMMIT")?;
    } else {
        let _ = db.execute_batch("ROLLBACK");
    }
    result
}

fn migrate_table(db: &Connection, table: &str) -> Result<()> {
    let columns = all(db, &format!("PRAGMA table_info({table})"), [])?;
    if !columns.iter().any(|c| c["name"] == "puzzle_id") {
        // Promote numeric cube size to a puzzle identifier before making cube_size nullable.
        db.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN puzzle_id TEXT NOT NULL DEFAULT '333';
                    UPDATE {table} SET puzzle_id=CAST(cube_size AS TEXT)||CAST(cube_size AS TEXT)||CAST(cube_size AS TEXT);
                    DROP INDEX IF EXISTS idx_{table}_cube;
                    ALTER TABLE {table} DROP COLUMN cube_size;
                    ALTER TABLE {table} ADD COLUMN cube_size INTEGER CHECK(cube_size BETWEEN 2 AND 7);
                    UPDATE {table} SET cube_size=CAST(substr(puzzle_id,1,1) AS INTEGER);
                    ALTER TABLE {table} ADD COLUMN solve_mode TEXT NOT NULL DEFAULT 'standard';
                    ALTER TABLE {table} ADD COLUMN scramble_type TEXT NOT NULL DEFAULT 'normal';"
        ))?;
        let training = if table == "sessions" { "mode='training'" } else { "case_id IS NOT NULL AND case_id<>''" };
        exec(db, &format!("UPDATE {table} SET scramble_type='case' WHERE {training}"), [])?;
    }
    // Replace the old column default too: even an INSERT omitting the field must store normal.
    if columns.iter().any(|c| c["name"] == "scramble_type" && c["dflt_value"] == "'random-moves'") {
        db.execute_batch(&format!(
            "DROP INDEX IF EXISTS idx_{table}_practice;
                    ALTER TABLE {table} RENAME COLUMN scramble_type TO legacy_scramble_type;
                    ALTER TABLE {table} ADD COLUMN scramble_type TEXT NOT NULL DEFAULT 'normal';
                    UPDATE {table} SET scramble_type=CASE WHEN legacy_scramble_type IN ('competition','random-moves') THEN 'normal' ELSE legacy_scramble_type END;
                    ALTER TABLE {table} DROP COLUMN legacy_scramble_type;"
        ))?;
    } else {
        exec(db, &format!("UPDATE {table} SET scramble_type='normal' WHERE scramble_type IN ('competition','random-moves')"), [])?;
    }
    db.execute_batch(&format!("CREATE INDEX IF NOT EXISTS idx_{table}_practice ON {table}(user_id,puzzle_id,solve_mode,scramble_type,created_at)"))?;
    Ok(())
}
