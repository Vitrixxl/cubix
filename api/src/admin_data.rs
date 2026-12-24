//! Administration data behind the admin session (see admin.rs): overview, persistent request log, IPs, accounts, and the two
//! account actions. Every timestamp is milliseconds since the Unix epoch; every `day` is a UTC `YYYY-MM-DD`.

use crate::{
    AppState, VERSION,
    accounts::{DAY_MS, count, digest, now},
    activity::{self, KINDS, ROW_COLUMNS},
    coaching,
    db::{all, exec, has_column, one, required},
    error::{ApiError, Result, fail},
    release,
    stats::EFFECTIVE_MS_SQL,
    tournament,
    value::{Value, json, parse},
};
use rusqlite::{Connection, params, params_from_iter};
use std::collections::HashMap;
use tokio::sync::Mutex;

const UNKNOWN: &str = "Unknown account";
/// `/requests` counts its matching rows up to this many; beyond, `totalCapped` is set.
const COUNT_CAP: i64 = 10_000;

/// ISO-8601 text columns as milliseconds since the epoch.
fn ms(expr: &str) -> String {
    format!("CAST(round((julianday({expr})-2440587.5)*86400000) AS INTEGER)")
}

/// SQLite's 0 and 1 as booleans.
fn flags(rows: &mut [Value], keys: &[&'static str]) {
    for row in rows {
        for key in keys {
            row[*key] = (row[*key] == 1).into();
        }
    }
}

/// Validated query parameters: bounded in number and length, typed on access.
pub struct Query<'a>(&'a HashMap<String, String>);

impl<'a> Query<'a> {
    pub fn new(query: &'a HashMap<String, String>) -> Result<Self> {
        let bounded = query.len() <= 16 && query.iter().all(|(k, v)| k.len() <= 20 && v.len() <= 100);
        if bounded { Ok(Self(query)) } else { Err(ApiError::validation()) }
    }

    fn text(&self, key: &str) -> Option<&'a str> {
        self.0.get(key).map(|v| v.trim()).filter(|v| !v.is_empty())
    }

    fn optional_int(&self, key: &str, min: i64, max: i64) -> Result<Option<i64>> {
        let number = |v: &str| v.parse().ok().filter(|v| (min..=max).contains(v)).ok_or_else(ApiError::validation);
        self.text(key).map(number).transpose()
    }

    fn int(&self, key: &str, default: i64, min: i64, max: i64) -> Result<i64> {
        Ok(self.optional_int(key, min, max)?.unwrap_or(default))
    }

    fn choice(&self, key: &str, allowed: &[&'static str], default: &'static str) -> Result<&'static str> {
        let Some(v) = self.text(key) else { return Ok(default) };
        allowed.iter().find(|a| **a == v).copied().ok_or_else(ApiError::validation)
    }

    /// `page` from 0 and `limit` (1–200, 50 by default).
    fn page(&self) -> Result<(i64, i64)> {
        Ok((self.int("page", 0, 0, 100_000)?, self.int("limit", 50, 1, 200)?))
    }

    /// `DESC` unless `order=asc`, or the given default.
    fn direction(&self, descending: bool) -> Result<&'static str> {
        let order = self.choice("order", &["asc", "desc"], if descending { "desc" } else { "asc" })?;
        Ok(if order == "desc" { "DESC" } else { "ASC" })
    }
}

/// Account ids are UUIDs; older or imported ones stay short and plain.
pub fn user_id(value: &str) -> Result<String> {
    let plain = (1..=64).contains(&value.len()) && value.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
    if plain { Ok(value.to_owned()) } else { fail(404, UNKNOWN) }
}

/// Removes an account and everything it owns, inside the caller's transaction: its solves and sessions (counted), then the
/// rest. Finished duels stay for the opponent under the name `deleted`; request log rows lose the account id, except the
/// audit rows of administrator actions on it.
fn purge(db: &Connection, user: &str) -> Result<(usize, usize)> {
    let solves = exec(db, "DELETE FROM solves WHERE user_id=?", [user])?;
    let sessions = exec(db, "DELETE FROM sessions WHERE user_id=?", [user])?;
    for sql in [
        "DELETE FROM learned_cases WHERE user_id=?",
        "DELETE FROM learning_group_orders WHERE user_id=?",
        "DELETE FROM personal_entries WHERE user_id=?",
        "DELETE FROM shared_solves WHERE user_id=?",
        "DELETE FROM sync_receipts WHERE user_id=?",
        // Last: the deletions above journal their changes here.
        "DELETE FROM sync_changes WHERE user_id=?",
        "DELETE FROM auth_tokens WHERE user_id=?",
        "DELETE FROM user_activity WHERE user_id=?",
        "DELETE FROM traffic_daily_users WHERE user_id=?",
        "DELETE FROM social_declines WHERE asker_id=?",
        "UPDATE duel_games SET player1_id=NULL,player1_name='deleted' WHERE player1_id=?",
        "UPDATE duel_games SET player2_id=NULL,player2_name='deleted' WHERE player2_id=?",
        "UPDATE request_log SET user_id=NULL WHERE user_id=? AND kind NOT IN ('admin','account')",
        // Its groups go to who has been there the longest, an admin first: they are the others' too, with all that was
        // written there. One without anybody else goes with it.
        "UPDATE social_groups SET owner_id=coalesce((SELECT m.user_id FROM group_members m WHERE m.group_id=social_groups.id AND m.role IN ('admin','member')
            ORDER BY m.role='member',m.joined_at,m.user_id LIMIT 1),owner_id) WHERE owner_id=?",
        "UPDATE group_members SET role='owner' WHERE role IN ('admin','member') AND user_id=(SELECT g.owner_id FROM social_groups g WHERE g.id=group_id)
            AND group_id IN (SELECT group_id FROM group_members WHERE user_id=? AND role='owner')",
        "DELETE FROM users WHERE id=?",
    ] {
        exec(db, sql, [user])?;
    }
    Ok((solves, sessions))
}

/// Sign-in moved to Google: the accounts of username and password sign-in go with everything they own, once, while the users
/// table still has their password column, which goes with them.
pub fn purge_legacy(db: &Connection) -> Result<()> {
    if !has_column(db, "users", "password_hash")? {
        return Ok(());
    }
    let tx = db.unchecked_transaction()?;
    for row in all(db, "SELECT id FROM users", [])? {
        purge(db, row["id"].text())?;
    }
    db.execute_batch("ALTER TABLE users DROP COLUMN password_hash")?;
    Ok(tx.commit()?)
}

/// The overview's counts, read again at most every `TOTALS_MS` however often the administration's page asks (twice a second
/// while requests come in), and when they were.
#[derive(Default)]
pub struct Totals(Mutex<(i64, Value)>);

const TOTALS_MS: i64 = 10_000;

pub async fn overview(state: &'static AppState) -> Result<Value> {
    let (live, started, dropped) = (state.traffic.live_ips(), state.traffic.started, state.traffic.log.dropped());
    let mut data = {
        let mut kept = state.totals.0.lock().await;
        if kept.1.is_null() || now() - kept.0 >= TOTALS_MS {
            state.traffic.log.settle().await;
            let read = state.db.read(totals).await?;
            *kept = (now(), read);
        }
        kept.1.clone()
    };
    data["ips"]["live"] = live.into();
    let db = data["db"].take();
    if let Some(data) = data.as_object_mut() {
        data.remove("db");
    }
    data["server"] = json!({
        "now": now(),
        "startedAt": started,
        "uptimeMs": now() - started,
        "version": VERSION,
        "build": release::build_number(),
        "commit": release::commit(),
        "db": db,
        "log": {
            "retentionDays": activity::RETENTION_DAYS,
            "maxRows": activity::MAX_ROWS,
            "maxImportantRows": activity::MAX_IMPORTANT_ROWS,
            "trafficDays": activity::TRAFFIC_DAYS,
            "dropped": dropped,
        },
    });
    Ok(data)
}

/// Each day's place in a series of them.
fn places(days: &[String]) -> HashMap<&str, usize> {
    days.iter().enumerate().map(|(i, day)| (day.as_str(), i)).collect()
}

fn totals(db: &Connection) -> Result<Value> {
    let days = activity::last_days(30);
    let (today, week, month) = (&days[29], &days[23], &days[0]);
    let day_start = now() / DAY_MS * DAY_MS;
    let week_start = day_start - 6 * DAY_MS;
    let row = |sql: &str| Ok::<_, ApiError>(one(db, sql, [])?.unwrap_or_default());
    // Counts since a moment are range counts, each served by an index.
    let number = |sql: &str| count(db, sql, []);
    let since = |sql: &str, day: &str| count(db, sql, [day]);
    let after = |sql: &str, at: i64| count(db, sql, [at]);
    let users = row("SELECT count(*) total,count(*) registered,0 guests FROM users")?;
    let created = "SELECT count(*) n FROM users WHERE created_at>=?";
    let active = "SELECT count(DISTINCT user_id) n FROM user_activity WHERE day>=?";
    let solved = "SELECT count(*) n FROM solves WHERE created_at>=?";
    let ips = "SELECT count(DISTINCT ip) n FROM traffic_daily WHERE day>=?";
    let duels = "SELECT count(*) n FROM duel_games WHERE ended_at>=?";
    let (social, coaching) = ("SELECT count(*) n FROM social_messages WHERE created_at>=?", "SELECT count(*) n FROM coach_messages WHERE created_at>=?");
    let traffic = "SELECT coalesce(sum(requests),0) requests,coalesce(sum(errors),0) errors,coalesce(sum(server_errors),0) serverErrors,coalesce(sum(limited),0) limited,count(*) ips FROM traffic_daily WHERE day=?";
    let traffic = one(db, traffic, [today])?.unwrap_or_default();
    let empty = |day: &String| json!({"day": day, "requests": 0, "ips": 0, "errors": 0, "serverErrors": 0, "limited": 0, "signups": 0, "registrations": 0, "active": 0, "solves": 0, "duels": 0});
    let mut series: Vec<Value> = days.iter().map(empty).collect();
    let place = places(&days);
    let mut merge = |rows: Vec<Value>| {
        for row in rows {
            let (Some(&i), Some(row)) = (place.get(row["day"].text()), row.into_object()) else { continue };
            for (key, value) in row.into_members() {
                series[i].set(key, value);
            }
        }
    };
    for sql in [
        "SELECT day,sum(requests) requests,count(*) ips,sum(errors) errors,sum(server_errors) serverErrors,sum(limited) limited FROM traffic_daily WHERE day>=? GROUP BY day",
        "SELECT substr(created_at,1,10) day,count(*) signups,count(*) registrations FROM users WHERE created_at>=? GROUP BY 1",
        "SELECT day,count(*) active FROM user_activity WHERE day>=? GROUP BY day",
        "SELECT substr(created_at,1,10) day,count(*) solves FROM solves WHERE created_at>=? GROUP BY 1",
    ] {
        merge(all(db, sql, [month])?);
    }
    merge(all(db, "SELECT date(ended_at/1000,'unixepoch') day,count(*) duels FROM duel_games WHERE ended_at>=? GROUP BY 1", [day_start - 29 * DAY_MS])?);
    let size = row("SELECT (SELECT page_count FROM pragma_page_count())*(SELECT page_size FROM pragma_page_size()) bytes,(SELECT freelist_count FROM pragma_freelist_count())*(SELECT page_size FROM pragma_page_size()) free")?;
    let log = row("SELECT (SELECT count(*) FROM request_log) rows,(SELECT count(*) FROM request_log WHERE important=1) important,(SELECT min(at) FROM request_log) oldestAt")?;
    Ok(json!({
        "users": {
            "total": users["total"], "registered": users["registered"], "guests": users["guests"],
            "new": {"today": since(created, today)?, "d7": since(created, week)?, "d30": since(created, month)?},
            "active": {"today": since(active, today)?, "d7": since(active, week)?, "d30": since(active, month)?},
        },
        "solves": {"total": number("SELECT count(*) n FROM solves")?, "today": since(solved, today)?, "d7": since(solved, week)?},
        "requests": {"today": traffic["requests"], "errorsToday": traffic["errors"], "serverErrorsToday": traffic["serverErrors"], "rateLimitedToday": traffic["limited"]},
        "ips": {"today": traffic["ips"], "d7": since(ips, week)?, "d30": since(ips, month)?},
        "duels": {"total": number("SELECT count(*) n FROM duel_games")?, "today": after(duels, day_start)?, "d7": after(duels, week_start)?},
        "community": {
            "dailyToday": since("SELECT count(*) n FROM daily_results WHERE day=?", today)?,
            "daily7d": since("SELECT count(*) n FROM daily_results WHERE day>=?", week)?,
            "messagesToday": after(social, day_start)? + after(coaching, day_start)?,
            "messages7d": after(social, week_start)? + after(coaching, week_start)?,
            "matchesToday": after("SELECT count(*) n FROM matches WHERE status='done' AND finished_at>=?", day_start)?,
            "matches": number("SELECT count(*) n FROM matches WHERE status='done'")?,
            "groups": number("SELECT count(*) n FROM social_groups")?,
            "friendships": number("SELECT count(*) n FROM friends WHERE status='accepted'")?,
            "tournamentsOpen": number("SELECT count(*) n FROM tournaments WHERE status IN ('open','running')")?,
            "tournaments": number("SELECT count(*) n FROM tournaments")?,
            "bookingsUpcoming": after("SELECT count(*) n FROM coach_bookings WHERE status='booked' AND starts_at>=?", now())?,
            "coaches": number("SELECT count(*) n FROM coaches WHERE active=1")?,
            "sharedSolves": number("SELECT count(*) n FROM shared_solves")?,
            "google": number("SELECT count(*) n FROM users WHERE google_sub IS NOT NULL")?,
            "wca": number("SELECT count(*) n FROM users WHERE wca_user_id IS NOT NULL")?,
        },
        "series": series,
        "db": {"bytes": size["bytes"], "freeBytes": size["free"], "logRows": log["rows"], "importantLogRows": log["important"], "oldestLogAt": log["oldestAt"]},
    }))
}

pub async fn requests(state: &'static AppState, query: &Query<'_>) -> Result<Value> {
    let (page, limit) = query.page()?;
    let (mut clauses, mut args): (Vec<String>, Vec<Value>) = Default::default();
    let mut only = |clause: &str, values: &[Value]| {
        clauses.push(clause.into());
        args.extend_from_slice(values);
    };
    if let Some(flag) = query.text("important") {
        let important = match flag {
            "1" | "true" => 1,
            "0" | "false" => 0,
            _ => return Err(ApiError::validation()),
        };
        only("l.important=?", &[important.into()]);
    }
    if let Some(kind) = query.text("kind") {
        if !KINDS.contains(&kind) {
            return Err(ApiError::validation());
        }
        only("l.kind=?", &[kind.into()]);
    }
    if let Some(status) = query.text("status") {
        if status == "error" {
            only("l.status>=400", &[]);
        } else if let Some(hundreds) = status.strip_suffix("xx").filter(|h| matches!(*h, "1" | "2" | "3" | "4" | "5")) {
            let base = hundreds.parse::<i64>().unwrap_or(0) * 100;
            only("l.status BETWEEN ? AND ?", &[base.into(), (base + 99).into()]);
        } else {
            let code = query.optional_int("status", 100, 599)?;
            only("l.status=?", &[code.into()]);
        }
    }
    if let Some(method) = query.text("method") {
        if method.len() > 10 || !method.bytes().all(|c| c.is_ascii_alphabetic()) {
            return Err(ApiError::validation());
        }
        only("l.method=?", &[method.to_ascii_uppercase().into()]);
    }
    for (key, clause) in [("ip", "instr(l.ip,?)>0"), ("path", "instr(l.path,?)>0")] {
        if let Some(value) = query.text(key) {
            only(clause, &[value.into()]);
        }
    }
    if let Some(user) = query.text("user") {
        only("(l.user_id=? OR l.user_id=(SELECT id FROM users WHERE username=? COLLATE NOCASE))", &[user.into(), user.into()]);
    }
    for (key, clause) in [("from", "l.at>=?"), ("to", "l.at<?"), ("before", "l.id<?")] {
        if let Some(value) = query.optional_int(key, 0, i64::MAX / 2)? {
            only(clause, &[value.into()]);
        }
    }
    let filter = if clauses.is_empty() { String::new() } else { format!("WHERE {}", clauses.join(" AND ")) };
    state.traffic.log.settle().await;
    let read = move |db: &Connection| {
        // Counting stops past the cap: a broad filter over the whole log stays cheap.
        let sql = format!("SELECT count(*) n FROM (SELECT 1 FROM request_log l {filter} LIMIT {})", COUNT_CAP + 1);
        let total = count(db, &sql, params_from_iter(&args))?;
        let sql = format!("SELECT {ROW_COLUMNS} FROM request_log l LEFT JOIN users u ON u.id=l.user_id {filter} ORDER BY l.id DESC LIMIT ? OFFSET ?");
        args.extend([limit.into(), (page * limit).into()]);
        let rows = Value::list(all(db, &sql, params_from_iter(&args))?.into_iter().map(activity::row));
        Ok(json!({"rows": rows, "total": total.min(COUNT_CAP), "totalCapped": total > COUNT_CAP, "page": page, "limit": limit, "kinds": KINDS}))
    };
    state.db.read(read).await
}

pub async fn ips(state: &'static AppState, query: &Query<'_>) -> Result<Value> {
    let (page, limit) = query.page()?;
    let days = query.int("days", 7, 1, activity::TRAFFIC_DAYS)?;
    let sort = query.choice("sort", &["requests", "errors", "serverErrors", "limited", "lastSeen", "firstSeen", "ip", "users"], "requests")?;
    let direction = query.direction(sort != "ip")?;
    let column = match sort {
        "lastSeen" => "lastSeenAt",
        "firstSeen" => "firstSeenAt",
        "users" => "userCount",
        other => other,
    };
    let (q, user) = (query.text("q").unwrap_or("").to_owned(), query.text("user").map(str::to_owned));
    state.traffic.log.settle().await;
    let read = move |db: &Connection| {
        let since = activity::day(now() - (days - 1) * DAY_MS);
        let scope = "day>=?1 AND instr(ip,?2)>0 AND (?3 IS NULL OR ip IN (SELECT ip FROM traffic_daily_users WHERE day>=?1 AND user_id IN (SELECT id FROM users WHERE id=?3 OR username=?3 COLLATE NOCASE)))";
        let sql = format!("SELECT count(DISTINCT ip) ips,coalesce(sum(requests),0) requests,coalesce(sum(errors),0) errors,coalesce(sum(limited),0) limited FROM traffic_daily WHERE {scope}");
        let totals = one(db, &sql, params![since, q, user])?.unwrap_or_default();
        let sql = format!(
            "SELECT t.*,coalesce(c.userCount,0) userCount FROM
                (SELECT ip,sum(requests) requests,sum(errors) errors,sum(server_errors) serverErrors,sum(limited) limited,min(first_at) firstSeenAt,max(last_at) lastSeenAt,count(*) activeDays
                 FROM traffic_daily WHERE {scope} GROUP BY ip) t
                LEFT JOIN (SELECT ip,count(DISTINCT user_id) userCount FROM traffic_daily_users WHERE day>=?1 GROUP BY ip) c USING(ip)
                ORDER BY {column} {direction},ip LIMIT ?4 OFFSET ?5"
        );
        let mut rows = all(db, &sql, params![since, q, user, limit, page * limit])?;
        // The accounts seen from the page's IPs, at most 20 each, in one query.
        let mut users: HashMap<String, Vec<Value>> = HashMap::new();
        if !rows.is_empty() {
            let sql = "SELECT ip,id,username,isGuest FROM (SELECT t.ip,u.id,u.username,(0) isGuest,
                    row_number() OVER (PARTITION BY t.ip ORDER BY u.username) n
                    FROM (SELECT DISTINCT ip,user_id FROM traffic_daily_users WHERE day>=?1 AND ip IN (SELECT value FROM json_each(?2))) t JOIN users u ON u.id=t.user_id)
                    WHERE n<=20 ORDER BY ip,n";
            let page = Value::list(rows.iter().map(|row| row["ip"].clone())).to_string();
            let mut seen = all(db, sql, [&since, &page])?;
            flags(&mut seen, &["isGuest"]);
            for mut user in seen {
                let ip = user.as_object_mut().and_then(|user| user.remove("ip")).unwrap_or_default();
                users.entry(ip.text().into()).or_default().push(user);
            }
        }
        for row in &mut rows {
            row["users"] = users.remove(row["ip"].text()).unwrap_or_default().into();
        }
        Ok(json!({"days": days, "since": since, "rows": rows, "total": totals["ips"], "totals": totals, "page": page, "limit": limit}))
    };
    state.db.read(read).await
}

/// The `solves.created_at` of seven days ago.
const WEEK_AGO: &str = "strftime('%Y-%m-%dT%H:%M:%fZ','now','-7 days')";

/// One account row, as listed and in its detail. `filter` follows `FROM users u`.
fn user_rows(db: &Connection, filter: &str, order: &str, args: &[Value]) -> Result<Vec<Value>> {
    let sql = format!(
        "SELECT u.id,u.username,(0) isGuest,{created} createdAt,u.last_seen_at lastSeenAt,
          (SELECT count(*) FROM solves s WHERE s.user_id=u.id) solves,
          (SELECT count(*) FROM solves s WHERE s.user_id=u.id AND s.created_at>={WEEK_AGO}) solves7d,
          (SELECT count(*) FROM learned_cases l WHERE l.user_id=u.id AND l.learned=1) learnedCases,
          (SELECT count(*) FROM duel_games d WHERE d.player1_id=u.id)+(SELECT count(*) FROM duel_games d WHERE d.player2_id=u.id) duels,
          (SELECT count(*) FROM auth_tokens t WHERE t.user_id=u.id AND t.expires_at>unixepoch('subsec')*1000) activeSessions,
          {last} lastSolveAt
        FROM users u {filter} ORDER BY {order}",
        created = ms("u.created_at"),
        last = ms("(SELECT max(s.created_at) FROM solves s WHERE s.user_id=u.id)"),
    );
    let mut rows = all(db, &sql, params_from_iter(args))?;
    flags(&mut rows, &["isGuest"]);
    Ok(rows)
}

pub async fn users(state: &'static AppState, query: &Query<'_>) -> Result<Value> {
    let (page, limit) = query.page()?;
    // Guests were retired: none is left to list.
    let kind = if query.choice("filter", &["all", "registered", "guests"], "all")? == "guests" { "0" } else { "1" };
    let sort = query.choice("sort", &["created", "lastSeen", "solves", "solves7d", "username"], "created")?;
    let direction = query.direction(sort != "username")?;
    let q: Value = query.text("q").unwrap_or("").to_lowercase().into();
    let order = match sort {
        "lastSeen" => format!("u.last_seen_at IS NULL,u.last_seen_at {direction},u.id"),
        "solves" => format!("solves {direction},u.created_at DESC,u.id"),
        "solves7d" => format!("solves7d {direction},lastSolveAt DESC,u.id"),
        "username" => format!("u.username COLLATE NOCASE {direction},u.id"),
        _ => format!("u.created_at {direction},u.id"),
    };
    state.traffic.log.settle().await;
    let read = move |db: &Connection| {
        let counts = one(db, "SELECT count(*) \"all\",count(*) registered,0 guests FROM users", [])?;
        let scope = format!("WHERE {kind} AND (?='' OR instr(lower(u.username),?)>0 OR instr(lower(u.email),?)>0 OR u.id=?)");
        let search = [q.clone(), q.clone(), q.clone(), q];
        let args = [&search[..], &[limit.into(), (page * limit).into()]].concat();
        let (total, rows) = if sort == "solves7d" {
            // Only the accounts that solved this week, ranked through the solves index: the per-account counts are computed
            // for the page alone.
            let recent = format!("SELECT s.user_id FROM solves s JOIN users u ON u.id=s.user_id {scope} AND s.created_at>={WEEK_AGO} GROUP BY s.user_id");
            let total = count(db, &format!("SELECT count(*) n FROM ({recent})"), params_from_iter(&search))?;
            let page = format!("JOIN ({recent} ORDER BY count(*) {direction},max(s.created_at) DESC LIMIT ? OFFSET ?) r ON r.user_id=u.id");
            (total, user_rows(db, &page, &order, &args)?)
        } else {
            let total = count(db, &format!("SELECT count(*) n FROM users u {scope}"), params_from_iter(&search))?;
            (total, user_rows(db, &scope, &format!("{order} LIMIT ? OFFSET ?"), &args)?)
        };
        Ok(json!({"counts": counts, "total": total, "rows": rows, "page": page, "limit": limit}))
    };
    state.db.read(read).await
}

pub async fn user(state: &'static AppState, id: String) -> Result<Value> {
    state.traffic.log.settle().await;
    state.db.read(move |db| detail(db, &id)).await
}

fn detail(db: &Connection, id: &str) -> Result<Value> {
    let Some(mut user) = user_rows(db, "WHERE u.id=?", "u.id", &[id.into()])?.pop() else { return fail(404, UNKNOWN) };
    let rows = |sql: &str| all(db, sql, [id]);
    let row = |sql: &str| Ok::<_, ApiError>(one(db, sql, [id])?.unwrap_or_default());
    let effective = EFFECTIVE_MS_SQL;
    let puzzles = rows(&format!(
        "SELECT puzzle_id puzzleId,solve_mode solveMode,count(*) solves,sum(penalty='dnf') dnf,sum(case_id IS NOT NULL) trainingSolves,
                min({effective}) bestMs,avg({effective}) meanMs,{} lastAt FROM solves WHERE user_id=? GROUP BY puzzle_id,solve_mode ORDER BY solves DESC,puzzle_id",
        ms("max(created_at)")
    ))?;
    let days = activity::last_days(90);
    let mut series: Vec<Value> = days.iter().map(|day| json!({"day": day, "requests": 0, "active": false, "solves": 0})).collect();
    let place = places(&days);
    for mut row in all(db, "SELECT day,requests FROM user_activity WHERE user_id=? AND day>=?", [id, &days[0]])? {
        if let Some(&i) = place.get(row["day"].text()) {
            series[i]["requests"] = row["requests"].take();
            series[i]["active"] = true.into();
        }
    }
    for mut row in all(db, "SELECT substr(created_at,1,10) day,count(*) solves FROM solves WHERE user_id=? AND created_at>=? GROUP BY 1", [id, &days[0]])? {
        if let Some(&i) = place.get(row["day"].text()) {
            series[i]["solves"] = row["solves"].take();
        }
    }
    let recent_solves = rows(&format!(
        "SELECT id,{} at,time_ms timeMs,penalty,{effective} effectiveMs,puzzle_id puzzleId,solve_mode solveMode,scramble_type scrambleType,case_id caseId
                FROM solves WHERE user_id=? ORDER BY created_at DESC,id DESC LIMIT 20",
        ms("created_at")
    ))?;
    let requests = rows(&format!("SELECT {ROW_COLUMNS} FROM request_log l LEFT JOIN users u ON u.id=l.user_id WHERE l.user_id=? ORDER BY l.id DESC LIMIT 20"))?;
    // Tokens themselves are never shown; a hash of their digest identifies each session.
    let sql = "SELECT token_hash,coalesce(created_at,expires_at-2592000000) createdAt,last_used_at lastUsedAt,expires_at expiresAt FROM auth_tokens WHERE user_id=? AND expires_at>? ORDER BY createdAt DESC";
    let mut sessions = all(db, sql, params![id, now()])?;
    for session in &mut sessions {
        let hash = session.as_object_mut().and_then(|session| session.remove("token_hash")).unwrap_or_default();
        session["id"] = digest(hash.text())[..12].into();
    }
    let mut duels = row("SELECT count(*) played,coalesce(sum((player1_id=?1 AND winner=0) OR (player2_id=?1 AND winner=1)),0) won,
                coalesce(sum((player1_id=?1 AND winner=1) OR (player2_id=?1 AND winner=0)),0) lost,coalesce(sum(winner IS NULL),0) drawn
                FROM duel_games WHERE player1_id=?1 OR player2_id=?1")?;
    duels["recent"] = rows("SELECT id,ended_at endedAt,event,
                CASE WHEN player1_id=?1 THEN player2_name ELSE player1_name END opponent,
                CASE WHEN player1_id=?1 THEN player2_id ELSE player1_id END opponentId,
                CASE WHEN player1_id=?1 THEN player1_ao5 ELSE player2_ao5 END ao5,
                CASE WHEN player1_id=?1 THEN player2_ao5 ELSE player1_ao5 END opponentAo5,
                CASE WHEN winner IS NULL THEN 'draw' WHEN (winner=0)=(player1_id=?1) THEN 'win' ELSE 'loss' END result
                FROM duel_games WHERE player1_id=?1 OR player2_id=?1 ORDER BY ended_at DESC,id DESC LIMIT 10")?
    .into();
    let ips = rows("SELECT ip,count(*) days,max(day) lastDay FROM traffic_daily_users WHERE user_id=? GROUP BY ip ORDER BY lastDay DESC,days DESC LIMIT 20")?;
    user["practiceSessions"] = count(db, "SELECT count(*) n FROM sessions WHERE user_id=?", [id])?.into();
    // How the account signs in, and what Google or the WCA said of it.
    let account = row("SELECT email,name,google_sub googleSub,wca_user_id wcaUserId,wca_id wcaId FROM users WHERE id=?")?;
    for (key, value) in account.into_object().unwrap_or_default().into_members() {
        user.set(key, value);
    }
    // Whether the account coaches (see coaching.rs): listed, or turned off by the administration.
    let coach = one(db, "SELECT active FROM coaches WHERE user_id=?", [id])?;
    user["coach"] = coach.map(|coach| if coach["active"] == 1 { "active" } else { "disabled" }).into();
    // The rest of what the app keeps of the account: its profile, the daily challenge, friends and groups, tournaments and
    // matches, coaching, shared solves and messages.
    let mut profile = row("SELECT value,updated_at updatedAt FROM personal_entries WHERE user_id=? AND key='profile'")?;
    if let Some(value) = parse(profile["value"].text().as_bytes()) {
        profile["value"] = value;
    } else {
        profile = Value::Null;
    }
    let mut daily = row(&format!("SELECT count(*) played,coalesce(sum(verified),0) verified,count(DISTINCT day) days,min({effective}) bestMs FROM daily_results WHERE user_id=?"))?;
    let mut recent = rows("SELECT day,event,time_ms timeMs,penalty,verified FROM daily_results WHERE user_id=? ORDER BY day DESC,event LIMIT 10")?;
    flags(&mut recent, &["verified"]);
    daily["recent"] = recent.into();
    let mut friends = rows("SELECT CASE WHEN f.user_id=?1 THEN f.friend_id ELSE f.user_id END id,u.username,f.status,f.user_id=?1 asked,coalesce(f.accepted_at,f.created_at) at
                FROM friends f JOIN users u ON u.id=CASE WHEN f.user_id=?1 THEN f.friend_id ELSE f.user_id END
                WHERE f.user_id=?1 OR f.friend_id=?1 ORDER BY f.status='accepted' DESC,at DESC LIMIT 50")?;
    flags(&mut friends, &["asked"]);
    let groups = rows("SELECT g.id,g.name,m.role,m.joined_at joinedAt,(SELECT count(*) FROM group_members o WHERE o.group_id=g.id AND o.role!='invited') members
                FROM group_members m JOIN social_groups g ON g.id=m.group_id WHERE m.user_id=? ORDER BY m.joined_at DESC LIMIT 50")?;
    let mut tournaments = rows("SELECT t.id,t.name,t.event,t.status,t.starts_at startsAt,p.withdrawn,t.winner_id=p.user_id won,
                (SELECT count(*) FROM tournament_players o WHERE o.tournament_id=t.id AND o.withdrawn=0) players
                FROM tournament_players p JOIN tournaments t ON t.id=p.tournament_id WHERE p.user_id=? ORDER BY t.starts_at DESC LIMIT 20")?;
    flags(&mut tournaments, &["withdrawn", "won"]);
    let mut matches = row("SELECT count(*) played,coalesce(sum(winner=?1),0) won,coalesce(sum(winner IS NOT NULL AND winner!=?1),0) lost
                FROM matches WHERE (player_a=?1 OR player_b=?1) AND status='done'")?;
    matches["recent"] = rows("SELECT m.id,m.event,m.status,m.tournament_id tournamentId,coalesce(m.finished_at,m.started_at,m.created_at) at,
                CASE WHEN m.player_a=?1 THEN m.player_b ELSE m.player_a END opponentId,o.username opponent,
                CASE WHEN m.status!='done' OR m.winner IS NULL THEN NULL WHEN m.winner=?1 THEN 'win' ELSE 'loss' END result
                FROM matches m LEFT JOIN users o ON o.id=CASE WHEN m.player_a=?1 THEN m.player_b ELSE m.player_a END
                WHERE m.player_a=?1 OR m.player_b=?1 ORDER BY at DESC,m.id DESC LIMIT 10")?
    .into();
    let mut bookings = rows("SELECT b.id,b.starts_at startsAt,b.ends_at endsAt,b.status,b.price_cents priceCents,b.coach_id=?1 asCoach,
                CASE WHEN b.coach_id=?1 THEN b.student_id ELSE b.coach_id END otherId,o.username other,r.rating
                FROM coach_bookings b LEFT JOIN users o ON o.id=CASE WHEN b.coach_id=?1 THEN b.student_id ELSE b.coach_id END
                LEFT JOIN coach_reviews r ON r.booking_id=b.id
                WHERE b.coach_id=?1 OR b.student_id=?1 ORDER BY b.starts_at DESC LIMIT 20")?;
    flags(&mut bookings, &["asCoach"]);
    let messages = row("SELECT (SELECT count(*) FROM social_messages WHERE sender_id=?1) social,(SELECT count(*) FROM coach_messages WHERE sender_id=?1) coaching,
                (SELECT max(created_at) FROM (SELECT created_at FROM social_messages WHERE sender_id=?1 UNION ALL SELECT created_at FROM coach_messages WHERE sender_id=?1)) lastAt,
                (SELECT count(*) FROM shared_solves WHERE user_id=?1) sharedSolves,
                (SELECT count(*) FROM coach_applications WHERE user_id=?1) coachApplications")?;
    Ok(json!({
        "profile": profile,
        "daily": daily,
        "friends": friends,
        "groups": groups,
        "tournaments": tournaments,
        "matches": matches,
        "bookings": bookings,
        "messages": messages,
        "user": user,
        "puzzles": puzzles,
        "activity": series,
        "recentSolves": recent_solves,
        "recentRequests": Value::list(requests.into_iter().map(activity::row)),
        "sessions": sessions,
        "duels": duels,
        "ips": ips,
    }))
}

/// Signs the account out everywhere; its open live sockets close on their next check.
pub async fn revoke(state: &'static AppState, id: String) -> Result<Value> {
    let revoke = move |db: &Connection| {
        required(db, "SELECT id FROM users WHERE id=?", [&id], UNKNOWN)?;
        let revoked = exec(db, "DELETE FROM auth_tokens WHERE user_id=?", [&id])?;
        state.hub.notify(&id);
        Ok(json!({"ok": true, "revoked": revoked}))
    };
    state.db.call(revoke).await
}

/// Deletes the account and everything it owns in one transaction (see `purge`).
pub async fn delete(state: &'static AppState, id: String) -> Result<Value> {
    // Requests already answered are stored first, so none re-adds the account's id afterwards.
    state.traffic.log.flush().await;
    let delete = move |db: &Connection| {
        // What it plays goes to its opponents. None of it may keep the account from going.
        if let Err(error) = tournament::leave(db, state, &id, None) {
            eprintln!("Deleting an account: {}", error.message);
        }
        let tx = db.unchecked_transaction()?;
        let account = required(db, "SELECT username,avatar FROM users WHERE id=?", [&id], UNKNOWN)?;
        let (solves, sessions) = purge(db, &id)?;
        tx.commit()?;
        // Pictures and videos of its coaching conversations went with it.
        coaching::sweep_media(db)?;
        if let Some(file) = account["avatar"].as_str() {
            coaching::forget_avatar(file);
        }
        state.hub.notify(&id);
        Ok(json!({"ok": true, "username": account["username"], "solves": solves, "sessions": sessions}))
    };
    state.db.call(delete).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{cell, tests::TempDir};

    /// Those who played against a deleted account are not left in a match against nobody.
    #[tokio::test]
    async fn a_deleted_account_leaves_its_matches() {
        let dir = TempDir::new();
        let state = AppState::test_with(&dir, |_| {});
        let begin = |db: &Connection| {
            db.execute_batch(
                "INSERT INTO users(id,username) VALUES('gone','gone'),('a','ana'),('b','bob'),('c','cleo');
                INSERT INTO tournaments(id,name,event,starts_at,points,sets,status,round,rounds,created_at) VALUES(1,'Cup','333',0,1,1,'running',1,2,0);
                INSERT INTO tournament_players(tournament_id,user_id,registered_at) VALUES(1,'gone',0),(1,'a',0),(1,'b',0),(1,'c',0);
                INSERT INTO matches(id,tournament_id,round,slot,event,points,sets,player_a,player_b,status,winner,created_by,created_at) VALUES
                    (1,1,1,0,'333',1,1,'gone','a','live',NULL,NULL,0),(2,1,1,1,'333',1,1,'b','c','done','b',NULL,0),(3,1,2,0,'333',1,1,NULL,NULL,'waiting',NULL,NULL,0),
                    (4,NULL,1,0,'333',1,1,'b','gone','live',NULL,'b',0),(5,NULL,1,0,'333',1,1,'gone','c','ready',NULL,'gone',0),
                    (6,NULL,1,0,'333',1,1,'gone',NULL,'waiting',NULL,'gone',0),(7,NULL,1,0,'333',1,1,'a','gone','waiting',NULL,'a',0),
                    (8,NULL,1,0,'333',1,1,'a','b','live',NULL,'a',0),(9,NULL,1,0,'333',1,1,'gone',NULL,'live',NULL,'gone',0);",
            )?;
            Ok(())
        };
        state.db.call(begin).await.unwrap();
        delete(state, "gone".into()).await.unwrap();
        let read = |db: &Connection| cell(db, "SELECT group_concat(id||' '||status||' '||ifnull(winner,'-'),', ') FROM (SELECT * FROM matches ORDER BY id)", []);
        let matches = state.db.read(read).await.unwrap();
        assert_eq!(
            matches,
            "1 done a, 2 done b, 3 ready -, 4 done b, 5 cancelled -, 6 cancelled -, 7 cancelled -, 8 live -, 9 done -"
        );
        assert_eq!(delete(state, "gone".into()).await.unwrap_err().status, 404);
    }

    /// A group is its members' too: it goes on without the account that made it.
    #[tokio::test]
    async fn a_deleted_account_leaves_its_groups_to_the_others() {
        let dir = TempDir::new();
        let state = AppState::test_with(&dir, |_| {});
        let begin = |db: &Connection| {
            db.execute_batch(
                "INSERT INTO users(id,username) VALUES('gone','gone'),('a','ana'),('b','bob'),('c','cleo');
                INSERT INTO social_groups(id,name,owner_id,created_at) VALUES(1,'Admin','gone',0),(2,'Eldest','gone',0),(3,'Alone','gone',0),(4,'Other','a',0);
                INSERT INTO group_members(group_id,user_id,role,joined_at) VALUES(1,'gone','owner',0),(1,'a','member',1),(1,'b','admin',2),
                    (2,'gone','owner',0),(2,'a','member',2),(2,'b','member',1),(3,'gone','owner',0),(3,'c','invited',1),(4,'a','owner',0),(4,'gone','member',1),(4,'b','admin',1);",
            )?;
            Ok(())
        };
        state.db.call(begin).await.unwrap();
        delete(state, "gone".into()).await.unwrap();
        let read = |db: &Connection| cell(db, "SELECT group_concat(group_id||' '||g.owner_id||' '||user_id||' '||role,', ') FROM (SELECT * FROM group_members ORDER BY group_id,user_id) m JOIN social_groups g ON g.id=m.group_id", []);
        assert_eq!(state.db.read(read).await.unwrap(), "1 b a member, 1 b b owner, 2 b a member, 2 b b owner, 4 a a owner, 4 a b admin");
    }
}
