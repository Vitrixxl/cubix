//! The daily scramble: the same scramble for everyone, per puzzle, drawn by the clients from the UTC date
//! (src/client/lib/daily.ts). Each account has one ranked attempt a day per event; anyone may see the field.

use crate::{
    accounts::{DAY_MS, now},
    activity::{day, parse_iso},
    api::{Caller, choice},
    db::{all, exec, one},
    error::{ApiError, Result, fail},
    stats::{effective, effective_ms},
    value::{Value, hundredths, json},
};
use rusqlite::{Connection, params};
use std::collections::HashMap;

/// The puzzles with a daily scramble, and the fastest time taken as plausible (ms), under the world records. 333oh: the
/// one-handed daily of the apps before the dailies went by puzzle.
pub fn floor(event: &str) -> Option<f64> {
    Some(match event {
        "222" => 400.,
        "333" => 2500.,
        "444" => 14000.,
        "555" => 28000.,
        "666" => 50000.,
        "777" => 80000.,
        "sq1" => 3000.,
        "pyram" | "skewb" => 600.,
        "minx" => 20000.,
        "clock" => 1300.,
        "333oh" => 5000.,
        _ => return None,
    })
}

const MAX_MS: f64 = 3_600_000.;

/// The rank of a time among `times` (DNF last) and the share of the others it beats, in percent. `own` says whether the
/// time is one of `times` (the player's own result) or only placed against them.
fn place(times: &[Option<f64>], time: Option<f64>, own: bool) -> Value {
    let rank = |t: Option<f64>| t.unwrap_or(f64::INFINITY);
    let faster = times.iter().filter(|o| rank(**o) < rank(time)).count();
    let slower = times.iter().filter(|o| rank(**o) > rank(time)).count();
    // Its own result may have been cancelled since the field was read.
    let others = times.len().saturating_sub(own as usize);
    let beats = match time {
        None => 0.,
        Some(_) if others > 0 => (slower as f64 * 1000. / others as f64).round() / 10.,
        Some(_) => 100.,
    };
    json!({"rank": faster + 1, "beats": beats})
}

/// The bucket widths a histogram picks from (ms).
const WIDTHS: [f64; 15] = [100., 200., 250., 500., 1000., 2000., 2500., 5000., 10000., 15000., 20000., 30000., 60000., 120_000., 300_000.];

/// The finished times as a histogram of round widths, from the fastest to the 95th percentile; the slower ones fall in
/// the last bucket.
fn buckets(times: &[Option<f64>]) -> Value {
    let mut done: Vec<f64> = times.iter().flatten().copied().collect();
    done.sort_by(f64::total_cmp);
    let Some(&low) = done.first() else { return json!({"from": 0, "width": 0, "counts": []}) };
    let high = done[(0.95 * (done.len() - 1) as f64).ceil() as usize];
    let width = WIDTHS.into_iter().find(|w| w * 16. >= high - low).unwrap_or(WIDTHS[WIDTHS.len() - 1]);
    let from = (low / width).floor() * width;
    let bucket = |time: f64| ((time - from) / width) as usize;
    let mut counts = vec![0; bucket(high) + 1];
    let last = counts.len() - 1;
    for time in done {
        counts[bucket(time).min(last)] += 1;
    }
    json!({"from": from, "width": width, "counts": counts})
}

/// How long after it is recorded a ranked attempt may be cancelled (a false start, a stop missed), once a day per event:
/// long enough to see a mistake, too short and too rare to fish for a better time.
const CANCEL_MS: i64 = 2 * 60_000;

/// The fewest turns a connected cube must have recorded for a result to count as verified.
/// ponytail: the moves are kept but not replayed against the day's state; port dailyPattern here to check them.
const VERIFIED_MOVES: usize = 10;

/// Another time of the player's: `mine`, their ranked one, or `placed`, only compared.
fn timed(mut place: Value, time: Value, penalty: Value) -> Value {
    place["timeMs"] = time;
    place["penalty"] = penalty;
    place
}

/// The results of a day on an event, as they count.
struct Field {
    /// Only the verified ones when asked so.
    times: Vec<Option<f64>>,
    total: usize,
    verified: usize,
}

/// Read straight from the statement: a day may hold thousands of results.
/// ponytail: the whole field is read per request; a cached histogram when a day holds tens of thousands.
fn field(db: &Connection, day: &str, event: &str, only_verified: bool) -> Result<Field> {
    let mut stmt = db.prepare_cached("SELECT time_ms,penalty,verified FROM daily_results WHERE day=? AND event=?")?;
    let mut rows = stmt.query([day, event])?;
    let mut field = Field { times: Vec::new(), total: 0, verified: 0 };
    while let Some(row) = rows.next()? {
        let verified = row.get(2)?;
        field.total += 1;
        field.verified += verified as usize;
        if verified || !only_verified {
            field.times.push(effective_ms(row.get(0)?, row.get_ref(1)?.as_str().map_err(ApiError::internal)?));
        }
    }
    Ok(field)
}

/// The day's field for an event (only its verified results when `verified`): its histogram, its size, the caller's ranked
/// result if any (placed among them when the view leaves it out), and where `placed` would stand.
fn board(db: &Connection, day: &str, event: &str, user: &str, placed: Option<(f64, &str)>, verified: bool) -> Result<Value> {
    let Field { times, total, verified: verified_total } = field(db, day, event, verified)?;
    let own = one(db, "SELECT time_ms,penalty,verified,created_at FROM daily_results WHERE day=? AND event=? AND user_id=?", [day, event, user])?;
    let mine = own.map(|own| {
        let is_verified = own["verified"] != 0;
        let mut mine = timed(place(&times, effective(&own), !verified || is_verified), own["time_ms"].clone(), own["penalty"].clone());
        mine["verified"] = is_verified.into();
        mine["cancellable"] = cancellable(db, day, event, user, own["created_at"].text()).into();
        mine
    });
    let placed = placed.map(|(ms, penalty)| timed(place(&times, effective_ms(ms, penalty), false), ms.into(), penalty.into()));
    Ok(json!({
        "day": day, "event": event, "total": times.len(), "dnf": times.iter().filter(|t| t.is_none()).count(), "buckets": buckets(&times),
        "verifiedTotal": verified_total, "allTotal": total, "mine": mine, "placed": placed,
    }))
}

/// Whether the ranked attempt recorded at `at` may still be cancelled.
fn cancellable(db: &Connection, day: &str, event: &str, user: &str, at: &str) -> bool {
    parse_iso(at).is_some_and(|at| now() - at <= CANCEL_MS)
        && one(db, "SELECT 1 FROM daily_cancelled WHERE day=? AND event=? AND user_id=?", [day, event, user]).is_ok_and(|used| used.is_none())
}

/// The account's results on an event, newest first, each with its rank in that day's field (the verified field when
/// `verified`, then only its verified results), over the last 120 days.
fn history(db: &Connection, event: &str, user: &str, verified: bool) -> Result<Value> {
    let only = if verified { " AND verified=1" } else { "" };
    let sql = format!("SELECT day,time_ms,penalty,verified FROM daily_results WHERE event=? AND user_id=? AND day>=?{only} ORDER BY day DESC");
    // ponytail: the field of every day is read; a stored rank per result if the history grows past months of large fields.
    let entry = |row: &Value| {
        let times = field(db, row["day"].text(), event, verified)?.times;
        let mut entry = timed(place(&times, effective(row), true), row["time_ms"].clone(), row["penalty"].clone());
        entry["day"] = row["day"].clone();
        entry["verified"] = (row["verified"] != 0).into();
        entry["total"] = times.len().into();
        Ok(entry)
    };
    let own = all(db, &sql, params![event, user, day(now() - 120 * DAY_MS)])?;
    Ok(own.iter().map(entry).collect::<Result<Vec<_>>>()?.into())
}

/// Whether a text is a real date, `2026-12-31`.
fn is_day(text: &str) -> bool {
    text.len() == 10 && parse_iso(&format!("{text}T00:00:00.000Z")).is_some_and(|at| day(at) == text)
}

const PENALTIES: [&str; 3] = ["none", "+2", "dnf"];

/// GET daily/<event>[?day=&time=&penalty=&verified=1] for anyone; GET daily/<event>/history[?verified=1] the account's
/// past results; POST daily/<event> {day, timeMs, penalty, solution} records the signed-in account's ranked attempt: the
/// first of the day, whose penalty may change afterwards (a later attempt is placed, not recorded); DELETE
/// daily/<event>?day= cancels it, once a day per event and within `CANCEL_MS` of its recording.
pub fn route(db: &Connection, method: &str, parts: &[&str], query: &HashMap<String, String>, body: &Value, caller: &Caller) -> Result<Value> {
    let (event, past) = match parts {
        [_, event] => (*event, false),
        [_, event, "history"] if method == "GET" => (*event, true),
        _ => return fail(404, "Not found"),
    };
    let Some(floor) = floor(event) else { return fail(404, "Not found") };
    let (today, yesterday) = (day(now()), day(now() - DAY_MS));
    let asked = |key| query.get(key).map(String::as_str);
    let verified = asked("verified") == Some("1");
    if (method != "GET" || past) && caller.user.is_none() {
        return fail(403, "Sign in to be ranked.");
    }
    let uid = caller.id();
    match method {
        "GET" if past => history(db, event, uid, verified),
        "GET" => {
            let day = asked("day").unwrap_or(&today);
            if !is_day(day) || *day > *today || day == "0001-01-01" {
                return Err(ApiError::validation());
            }
            let placed = match asked("time") {
                None => None,
                Some(time) => {
                    let ms = time.parse().ok().filter(|ms| (0. ..=MAX_MS).contains(ms));
                    let penalty = asked("penalty").filter(|p| !p.is_empty()).unwrap_or("none");
                    Some((ms.filter(|_| PENALTIES.contains(&penalty)).ok_or_else(ApiError::validation)?, penalty))
                }
            };
            board(db, day, event, uid, placed, verified)
        }
        "DELETE" => {
            let day = asked("day").filter(|day| *day == today || *day == yesterday).ok_or_else(ApiError::validation)?;
            let own = one(db, "SELECT time_ms,penalty,created_at FROM daily_results WHERE day=? AND event=? AND user_id=?", [day, event, uid])?;
            let Some(own) = own else { return fail(404, "No ranked attempt to cancel.") };
            if !cancellable(db, day, event, uid, own["created_at"].text()) {
                return fail(409, "This time can no longer be cancelled: once a day, within two minutes of the solve.");
            }
            let tx = db.unchecked_transaction()?;
            exec(db, "INSERT INTO daily_cancelled(day,event,user_id,time_ms,penalty) VALUES(?,?,?,?,?)", params![day, event, uid, own["time_ms"], own["penalty"]])?;
            exec(db, "DELETE FROM daily_results WHERE day=? AND event=? AND user_id=?", [day, event, uid])?;
            tx.commit()?;
            board(db, day, event, uid, None, false)
        }
        "POST" => {
            let day = choice(body, "day", &[&today, &yesterday])?;
            let penalty = if body.get("penalty").is_some() { choice(body, "penalty", &PENALTIES)? } else { "none" };
            let ms = body["timeMs"].as_f64().filter(|ms| ms.fract() == 0. && (0. ..=MAX_MS).contains(ms) && (penalty == "dnf" || *ms >= floor));
            let Some(ms) = ms.map(hundredths) else { return fail(400, "This time is not plausible.") };
            // A connected cube's turns make the result verified; the keyboard's and the screen's are not.
            let solution = body["solution"].as_str().filter(|s| s.len() <= 4000);
            let turns = solution.map_or(0, |s| s.split_whitespace().count());
            let recorded = params![day, event, uid, ms, penalty, turns >= VERIFIED_MOVES, solution.filter(|_| turns > 0)];
            let inserted = exec(
                db,
                "INSERT INTO daily_results(day,event,user_id,time_ms,penalty,verified,solution) VALUES(?,?,?,?,?,?,?) ON CONFLICT DO NOTHING",
                recorded,
            )?;
            // The ranked attempt again, with another penalty (a +2 or a DNF given after the solve).
            let again = "UPDATE daily_results SET penalty=? WHERE day=? AND event=? AND user_id=? AND time_ms=?";
            let ranked = inserted > 0 || exec(db, again, params![penalty, day, event, uid, ms])? > 0;
            let mut out = board(db, day, event, uid, Some((ms, penalty)), false)?;
            out["ranked"] = ranked.into();
            Ok(out)
        }
        _ => fail(404, "Not found"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::memory;

    #[test]
    fn a_time_has_its_place_and_its_bucket() {
        let times = [Some(9000.), Some(10000.), Some(12000.), None];
        assert_eq!(place(&times, times[1], true).to_string(), r#"{"beats":66.7,"rank":2}"#);
        assert_eq!(place(&times, None, true).to_string(), r#"{"beats":0,"rank":4}"#);
        assert_eq!(place(&times, Some(8000.), false).to_string(), r#"{"beats":100,"rank":1}"#);
        assert_eq!(place(&[Some(8000.)], Some(8000.), true).to_string(), r#"{"beats":100,"rank":1}"#);
        // The result cancelled just before its field was read.
        assert_eq!(place(&[], Some(8000.), true).to_string(), r#"{"beats":100,"rank":1}"#);
        assert_eq!(buckets(&times).to_string(), r#"{"counts":[1,0,0,0,0,1,0,0,0,0,0,0,0,0,0,1],"from":9000,"width":200}"#);
        assert_eq!(buckets(&[None]).to_string(), r#"{"counts":[],"from":0,"width":0}"#);
    }

    fn players(ids: &[&str]) -> Connection {
        let db = memory();
        for id in ids {
            exec(&db, "INSERT INTO users(id,username,created_at) VALUES(?1,?1,'2026-01-01')", [id]).unwrap();
        }
        db
    }

    fn call(db: &Connection, who: &str, method: &str, path: &str, query: &[(&str, &str)], body: Value) -> Result<Value> {
        let query = query.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        route(db, method, &path.split('/').collect::<Vec<_>>(), &query, &body, &Caller::of(who))
    }

    #[test]
    fn an_account_has_one_ranked_attempt_a_day() {
        let (db, today) = (players(&["a", "b"]), day(now()));
        let post = |who: &str, ms: i64, penalty: &str| call(&db, who, "POST", "daily/333", &[], json!({"day": today, "timeMs": ms, "penalty": penalty}));
        assert_eq!(post("a", 1000, "none").unwrap_err().message, "This time is not plausible.");
        let first = post("a", 10000, "none").unwrap();
        assert!(first["ranked"] == true && first["mine"]["rank"] == 1);
        // A second attempt is placed, not recorded; the first takes a penalty.
        let second = post("a", 8000, "none").unwrap();
        assert!(second["ranked"] == false && second["total"] == 1 && second["placed"]["rank"] == 1);
        let penalised = post("a", 10000, "+2").unwrap();
        assert!(penalised["ranked"] == true && penalised["mine"]["penalty"] == "+2");
        let other = post("b", 11000, "none").unwrap();
        assert!(other["mine"]["rank"] == 1 && other["mine"]["beats"].as_f64() == Some(100.));
        // A guest sees the field and where a time would stand.
        let seen = call(&db, "", "GET", "daily/333", &[("time", "11500")], Value::Null).unwrap();
        assert!(seen["total"] == 2 && seen["mine"].is_null() && seen["placed"]["rank"] == 2 && seen["placed"]["beats"].as_f64() == Some(50.));
        assert_eq!(call(&db, "", "GET", "daily/333bf", &[], Value::Null).unwrap_err().status, 404);
        for bad in ["2026-02-30", "2026-1-1", "9999-01-01", "", "0001-01-01"] {
            assert_eq!(call(&db, "", "GET", "daily/333", &[("day", bad)], Value::Null).unwrap_err().status, 422, "{bad}");
        }
    }

    #[test]
    fn results_are_verified_cancelled_and_remembered() {
        let (db, today, yesterday) = (players(&["a", "b", "c"]), day(now()), day(now() - DAY_MS));
        let post = |who: &str, ms: i64, solution: Option<&str>| call(&db, who, "POST", "daily/333", &[], json!({"day": today, "timeMs": ms, "solution": solution}));
        let cancel = |who: &str| call(&db, who, "DELETE", "daily/333", &[("day", &today)], Value::Null);
        // a: smart cube, verified; b: keyboard, not; c: too few turns to count.
        post("a", 9000, Some("R U R' U' F2 D L' B2 U2 R D' F")).unwrap();
        post("b", 8000, None).unwrap();
        post("c", 7000, Some("R U")).unwrap();
        let view = call(&db, "b", "GET", "daily/333", &[("verified", "1")], Value::Null).unwrap();
        assert!(view["total"] == 1 && view["allTotal"] == 3 && view["verifiedTotal"] == 1);
        assert!(view["mine"]["verified"] == false && view["mine"]["rank"] == 1);
        let mine = &call(&db, "a", "GET", "daily/333", &[], Value::Null).unwrap()["mine"];
        assert!(mine["rank"] == 3 && mine["verified"] == true && mine["cancellable"] == true);
        // Cancelled once: the attempt goes, a new one ranks, a second cancel is refused.
        let cancelled = cancel("b").unwrap();
        assert!(cancelled["mine"].is_null() && cancelled["total"] == 2);
        assert!(post("b", 12000, None).unwrap()["ranked"] == true);
        assert_eq!(cancel("b").unwrap_err().status, 409);
        // Too late: two minutes after the recording.
        exec(&db, "UPDATE daily_results SET created_at=strftime('%Y-%m-%dT%H:%M:%fZ','now','-3 minutes') WHERE user_id='a'", []).unwrap();
        assert_eq!(cancel("a").unwrap_err().status, 409);
        assert_eq!(cancel("").unwrap_err().status, 403);
        // History: each day with its rank, the verified view keeping only verified days.
        for (who, ms) in [("a", 10000), ("b", 9000)] {
            exec(&db, "INSERT INTO daily_results(day,event,user_id,time_ms,penalty,verified) VALUES(?,'333',?,?,'none',0)", params![yesterday, who, ms]).unwrap();
        }
        let past = |query: &[(&str, &str)]| call(&db, "a", "GET", "daily/333/history", query, Value::Null).unwrap();
        let days = past(&[]);
        assert!(days.items().len() == 2 && days[0]["day"] == today && days[1]["day"] == yesterday);
        assert!(days[1]["rank"] == 2 && days[1]["total"] == 2 && days[0]["verified"] == true);
        let days = past(&[("verified", "1")]);
        assert!(days.items().len() == 1 && days[0]["rank"] == 1 && days[0]["total"] == 1);
        assert_eq!(call(&db, "", "GET", "daily/333/history", &[], Value::Null).unwrap_err().status, 403);
    }
}
