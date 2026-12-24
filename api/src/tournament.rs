//! Tournaments and battles: two players race on the same scrambles, a solve at a time. The faster one takes the solve (a DNF
//! loses to any time; a tie, or two DNFs, gives nothing); `points` solves take a set, `sets` sets the match.
//!
//! A tournament is a single-elimination bracket. Players register until it starts, at its date (or when its organiser
//! starts it); they are then drawn at random, byes going to the first drawn when they are not a power of two. A round opens
//! once every match of the one before is over: everyone waits for everyone. A tournament without a group is open to every
//! account and run by the administration; a group's is run by its owner and admins, for its members. A battle is a single
//! match launched in a conversation: in a group, against one member or whoever accepts it; between two friends, against the
//! other. Battles and a group's tournaments show in their conversation as cards.
//!
//! The HTTP routes live under /api/tournaments and /api/matches. Matches are played on the app's socket (live.rs, channel
//! "match"): the players' solves, their timers' phases, and whoever watches. Everything is kept in the database as it
//! happens, so a match survives a restart; who is connected is not.

use crate::{
    AppState,
    accounts::{DAY_MS, count, now, shuffle, signed_in},
    api::string,
    db::{all, exec, one, required},
    duel::{PENALTIES, PHASES},
    error::{ApiError, Result, fail},
    live::{Client, Outbox, message},
    practice,
    social::{self, Card},
    stats,
    value::{Value, hundredths, json},
};
use rusqlite::{Connection, Params, params};
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

const UNKNOWN_TOURNAMENT: &str = "Unknown tournament";
const UNKNOWN_MATCH: &str = "Unknown match";

/// A player's time on a solve: none while not solved yet, `Some(None)` for a DNF.
type Time = Option<Option<f64>>;

/// Where a match stands after its solves.
#[derive(Default)]
struct Score {
    sets: [i64; 2],
    /// Solves won in the set under way.
    points: [i64; 2],
    /// The seat that won the match.
    winner: Option<usize>,
    /// Who took each solve counted, none for a tie.
    solves: Vec<Option<usize>>,
}

/// The score of solves given in order, each as both players' times. Counting stops at the first solve still open, and once
/// the match is won.
fn score(points: i64, sets: i64, solves: &[[Time; 2]]) -> Score {
    let mut score = Score::default();
    for solve in solves {
        let ([Some(a), Some(b)], None) = (solve, score.winner) else { break };
        let taken = match (a, b) {
            (Some(a), Some(b)) if a < b => Some(0),
            (Some(a), Some(b)) if b < a => Some(1),
            (Some(_), None) => Some(0),
            (None, Some(_)) => Some(1),
            _ => None,
        };
        score.solves.push(taken);
        let Some(seat) = taken else { continue };
        score.points[seat] += 1;
        if score.points[seat] >= points {
            score.sets[seat] += 1;
            score.points = [0; 2];
            if score.sets[seat] >= sets {
                score.winner = taken;
            }
        }
    }
    score
}

/// The single-elimination bracket of `players` (in draw order): how many rounds, and the pairs of the first one, each slot's
/// two seats, byes going to the first drawn. Its size is the power of two at or above the count.
fn bracket(players: &[String]) -> (i64, Vec<[Option<&str>; 2]>) {
    let size = players.len().max(2).next_power_of_two();
    let seat = |i: usize| players.get(i).map(String::as_str);
    (size.trailing_zeros().into(), (0..size / 2).map(|k| [seat(k), seat(size - 1 - k)]).collect())
}

/// What a match of two seats becomes: played (`ready`) with both, won by the one there (a bye), or `empty`.
fn outcome<'a>(a: Option<&'a str>, b: Option<&'a str>, empty: &'static str) -> (&'static str, Option<&'a str>) {
    match (a, b) {
        (Some(_), Some(_)) => ("ready", None),
        (None, None) => (empty, None),
        _ => ("done", a.or(b)),
    }
}

/// Whether a match is to be played or under way.
fn playing(row: &Value) -> bool {
    row["status"] == "ready" || row["status"] == "live"
}

const MATCHES: &str = "SELECT m.*,a.username a_name,a.avatar a_avatar,b.username b_name,b.avatar b_avatar,t.name tournament_name,
  g.name group_name,c.username creator_name,(SELECT conversation_id FROM social_messages x WHERE x.match_id=m.id LIMIT 1) conversation_id
 FROM matches m
 LEFT JOIN users a ON a.id=m.player_a LEFT JOIN users b ON b.id=m.player_b LEFT JOIN users c ON c.id=m.created_by
 LEFT JOIN tournaments t ON t.id=m.tournament_id LEFT JOIN social_groups g ON g.id=m.group_id";

fn match_row(db: &Connection, id: i64) -> Result<Value> {
    required(db, &format!("{MATCHES} WHERE m.id=?"), [id], UNKNOWN_MATCH)
}

/// The account's seat in the match.
fn seat_of(row: &Value, uid: &str) -> Option<usize> {
    ["player_a", "player_b"].iter().position(|seat| row[*seat] == uid)
}

fn ids(db: &Connection, sql: &str, params: impl Params) -> Result<Vec<i64>> {
    Ok(all(db, sql, params)?.iter().filter_map(|row| row["id"].as_i64()).collect())
}

fn players_of(row: &Value) -> Vec<String> {
    ["player_a", "player_b"].iter().filter_map(|seat| row[*seat].as_str().map(str::to_owned)).collect()
}

fn solves(db: &Connection, id: i64) -> Result<Vec<Value>> {
    all(db, "SELECT * FROM match_solves WHERE match_id=? ORDER BY number", [id])
}

fn match_score(row: &Value, solves: &[Value]) -> Score {
    let time = |solve: &Value, ms: &str, penalty: &str| {
        let ms = solve[ms].as_i64()?;
        Some(stats::effective_ms(ms as f64, solve[penalty].as_str().unwrap_or("none")))
    };
    let times: Vec<_> = solves.iter().map(|solve| [time(solve, "a_ms", "a_penalty"), time(solve, "b_ms", "b_penalty")]).collect();
    score(row["points"].as_i64().unwrap_or(1), row["sets"].as_i64().unwrap_or(1), &times)
}

/// A match as the apps show it; `full` adds every solve with its scramble.
fn match_view(db: &Connection, row: &Value, full: bool) -> Result<Value> {
    Ok(match_value(row, &solves(db, row["id"].as_i64().unwrap_or(0))?, full))
}

/// Matches with their solves, all loaded at once: `sql` selects them (from `MATCHES`).
pub fn match_list(db: &Connection, sql: &str, params: impl Params) -> Result<Vec<Value>> {
    let matches = all(db, &format!("{MATCHES} {sql}"), params)?;
    let ids = Value::list(matches.iter().map(|m| m["id"].clone())).to_string();
    let mut solves: HashMap<i64, Vec<Value>> = HashMap::new();
    for solve in all(db, "SELECT match_id,a_ms,a_penalty,b_ms,b_penalty FROM match_solves WHERE match_id IN (SELECT value FROM json_each(?)) ORDER BY match_id,number", [ids])? {
        solves.entry(solve["match_id"].as_i64().unwrap_or(0)).or_default().push(solve);
    }
    let of = |m: &Value| solves.get(&m["id"].as_i64()?).map(Vec::as_slice);
    Ok(matches.iter().map(|m| match_value(m, of(m).unwrap_or(&[]), false)).collect())
}

fn match_value(row: &Value, solves: &[Value], full: bool) -> Value {
    let score = match_score(row, solves);
    let player = |id: &str, name: &str, avatar: &str| (!row[id].is_null()).then(|| social::person(row, id, name, avatar));
    let won = [0, 1].map(|seat| score.solves.iter().filter(|w| **w == Some(seat)).count());
    let mut value = json!({
        "id": row["id"],
        "tournamentId": row["tournament_id"],
        "tournament": row["tournament_name"],
        "groupId": row["group_id"],
        "group": row["group_name"],
        // The conversation whose card shows the battle.
        "conversationId": row["conversation_id"],
        "round": row["round"],
        "slot": row["slot"],
        "event": row["event"],
        "points": row["points"],
        "sets": row["sets"],
        "status": row["status"],
        "winner": row["winner"],
        "forfeit": row["forfeit"] == 1,
        "players": [player("player_a", "a_name", "a_avatar"), player("player_b", "b_name", "b_avatar")],
        // Sets won, solves won in the set under way, and solves won in all.
        "score": {"sets": score.sets, "points": score.points, "solves": won},
        "solved": solves.len(),
        "createdBy": row["created_by"],
        "creator": row["creator_name"],
        "createdAt": row["created_at"],
        "startedAt": row["started_at"],
        "finishedAt": row["finished_at"],
    });
    if full {
        value["solves"] = Value::list(solves.iter().enumerate().map(|(i, solve)| {
            let side = |ms: &str, penalty: &str| (!solve[ms].is_null()).then(|| json!({"ms": solve[ms], "penalty": solve[penalty]}));
            json!({"number": solve["number"], "scramble": solve["scramble"], "results": [side("a_ms", "a_penalty"), side("b_ms", "b_penalty")],
                "winner": score.solves.get(i).copied().flatten()})
        }));
    }
    value
}

/// Whether the account may see the match: a group's for its members, a battle between two friends for them, an open
/// tournament's for everyone signed in.
fn visible(db: &Connection, row: &Value, uid: &str) -> Result<()> {
    let seen = match row["group_id"].as_i64() {
        Some(group) => social::member(db, group, uid, false).is_ok(),
        None => !row["tournament_id"].is_null() || seat_of(row, uid).is_some(),
    };
    if seen { Ok(()) } else { fail(404, UNKNOWN_MATCH) }
}

/// These accounts and the members of the group, each once.
fn with_members(db: &Connection, mut users: Vec<String>, group: &Value) -> Result<Vec<String>> {
    if let Some(group) = group.as_i64() {
        users.extend(social::members(db, group)?);
        users.sort_unstable();
        users.dedup();
    }
    Ok(users)
}

/// Tells the players of a match, and the members of its group (whose conversation shows it), where it now stands.
fn announce(db: &Connection, state: &AppState, row: &Value, status: &str) -> Result<()> {
    let players = players_of(row);
    let users = with_members(db, players.clone(), &row["group_id"])?;
    let event = json!({"match": row["id"], "status": status, "players": players, "tournament": row["tournament_name"], "round": row["round"], "group": row["group_name"], "groupId": row["group_id"]});
    social::notify(db, state, &users, "match", event);
    Ok(())
}

/// Closes a match: its winner (a seat), whether it was given rather than raced; a tournament's goes on.
fn finish(db: &Connection, state: &AppState, row: &Value, winner: usize, forfeit: bool) -> Result<()> {
    let winner = &row[["player_a", "player_b"][winner]];
    let sql = "UPDATE matches SET status='done',winner=?,forfeit=?,finished_at=? WHERE id=? AND status IN ('ready','live')";
    exec(db, sql, params![winner, forfeit, now(), row["id"]])?;
    announce(db, state, row, "done")?;
    if let Some(id) = row["tournament_id"].as_i64() {
        advance(db, state, id)?;
        return changed(db, state, &tournament_row(db, id)?);
    }
    group_changed(db, state, row)
}

/// Tells the group of a battle or a tournament that it changed.
fn group_changed(db: &Connection, state: &AppState, row: &Value) -> Result<()> {
    row["group_id"].as_i64().map_or(Ok(()), |group| social::changed(db, state, group, false))
}

/// Sends the match as it stands to whoever has it open.
fn publish(db: &Connection, state: &AppState, id: i64) -> Result<()> {
    if state.matches.open(id) {
        state.matches.publish(id, match_view(db, &match_row(db, id)?, true)?);
    }
    Ok(())
}

/// Recounts a match after a change of its solves, and closes it once someone won.
fn settle(db: &Connection, state: &AppState, id: i64) -> Result<()> {
    let row = match_row(db, id)?;
    if let Some(winner) = match_score(&row, &solves(db, id)?).winner.filter(|_| playing(&row)) {
        finish(db, state, &row, winner, false)?;
    }
    publish(db, state, id)
}

/// What a player does in a match, from its socket; wrong or late moves are ignored.
fn play(db: &Connection, state: &AppState, id: i64, seat: usize, body: &Value) -> Result<()> {
    let row = match_row(db, id)?;
    if !playing(&row) {
        return Ok(());
    }
    let solves = solves(db, id)?;
    let last = solves.last();
    let number = body["number"].as_i64().unwrap_or(0);
    let side = ["a", "b"][seat];
    let (mine, penalty_of) = (["a_ms", "b_ms"][seat], ["a_penalty", "b_penalty"][seat]);
    let open = |solve: &Value| solve["a_ms"].is_null() || solve["b_ms"].is_null();
    let current = last.filter(|solve| solve["number"] == number);
    match body["type"].text() {
        // The scramble of the next solve, from the first player's app (or the second's when the first is away).
        "scramble" => {
            let text = body["text"].text().trim();
            let next = number == solves.len() as i64 + 1 && !last.is_some_and(open);
            if !(1..=2000).contains(&text.len()) || !next || match_score(&row, &solves).winner.is_some() {
                return Ok(());
            }
            // Ties and two DNFs take nothing, so two accounts could race for ever: past twice the most solves a match can
            // need, no more scrambles (the players forfeit, or the organiser decides).
            let (points, sets) = (row["points"].as_i64().unwrap_or(0), row["sets"].as_i64().unwrap_or(0));
            if number > 2 * (2 * points - 1) * (2 * sets - 1) + 10 {
                return Ok(());
            }
            exec(db, "INSERT OR IGNORE INTO match_solves(match_id,number,scramble) VALUES(?,?,?)", params![id, number, text])?;
            if row["status"] == "ready" {
                exec(db, "UPDATE matches SET status='live',started_at=? WHERE id=?", [now(), id])?;
                announce(db, state, &row, "live")?;
            }
            publish(db, state, id)
        }
        "solve" => {
            let ms = body["ms"].as_f64().filter(|ms| *ms > 0. && *ms < 3_600_000.);
            let (Some(ms), Some(_)) = (ms, current.filter(|solve| solve[mine].is_null())) else { return Ok(()) };
            let sql = format!("UPDATE match_solves SET {side}_ms=?,{side}_penalty='none' WHERE match_id=? AND number=?");
            exec(db, &sql, [hundredths(ms) as i64, id, number])?;
            settle(db, state, id)
        }
        // A penalty on the player's own latest solve, while the match is on.
        "penalty" => {
            let penalty = body["penalty"].text();
            if !PENALTIES.contains(&penalty) || !current.is_some_and(|solve| !solve[mine].is_null()) {
                return Ok(());
            }
            exec(db, &format!("UPDATE match_solves SET {penalty_of}=? WHERE match_id=? AND number=?"), params![penalty, id, number])?;
            settle(db, state, id)
        }
        // A solve taken back to redo it on the same scramble, until the other player solved it too.
        "cancel" => {
            if !current.is_some_and(open) {
                return Ok(());
            }
            exec(db, &format!("UPDATE match_solves SET {side}_ms=NULL,{side}_penalty=NULL WHERE match_id=? AND number=?"), [id, number])?;
            publish(db, state, id)
        }
        "forfeit" => {
            finish(db, state, &row, 1 - seat, true)?;
            publish(db, state, id)
        }
        _ => Ok(()),
    }
}

/// Tournaments with their group, winner and count of players; `extra` adds columns.
fn tournaments(extra: &str) -> String {
    format!(
        "SELECT t.*,g.name group_name,w.username winner_name,w.avatar winner_avatar,
          (SELECT count(*) FROM tournament_players p WHERE p.tournament_id=t.id) players{extra}
         FROM tournaments t LEFT JOIN social_groups g ON g.id=t.group_id LEFT JOIN users w ON w.id=t.winner_id"
    )
}

fn tournament_row(db: &Connection, id: i64) -> Result<Value> {
    required(db, &format!("{} WHERE t.id=?", tournaments("")), [id], UNKNOWN_TOURNAMENT)
}

/// `tournaments`' columns for the account ?2: whether it is registered, and its match to play (only one under way has any).
const MINE: &str = ",EXISTS(SELECT 1 FROM tournament_players p WHERE p.tournament_id=t.id AND p.user_id=?2) registered,
      (SELECT id FROM matches m WHERE t.status='running' AND m.tournament_id=t.id AND m.status IN ('ready','live') AND (m.player_a=?2 OR m.player_b=?2)) my_match";

/// A tournament, for the account `uid` ("" for none).
fn view(db: &Connection, t: &Value, uid: &str) -> Result<Value> {
    let mut value = json!({
        "id": t["id"],
        "name": t["name"],
        "description": t["description"],
        "event": t["event"],
        "groupId": t["group_id"],
        "group": t["group_name"],
        "startsAt": t["starts_at"],
        "points": t["points"],
        "sets": t["sets"],
        "maxPlayers": t["max_players"],
        "status": t["status"],
        "round": t["round"],
        "rounds": t["rounds"],
        "players": t["players"],
        "winner": (!t["winner_id"].is_null()).then(|| social::person(t, "winner_id", "winner_name", "winner_avatar")),
        "createdAt": t["created_at"],
        "startedAt": t["started_at"],
        "finishedAt": t["finished_at"],
    });
    let mine = match t.get("registered") {
        // Read along with the list (`MINE`).
        Some(registered) => Some((registered == &1, t["my_match"].clone())),
        None if uid.is_empty() => None,
        None => {
            let registered = one(db, "SELECT 1 FROM tournament_players WHERE tournament_id=? AND user_id=?", params![t["id"], uid])?.is_some();
            Some((registered, playing_in(db, &t["id"], uid)?))
        }
    };
    if let Some((registered, playing)) = mine {
        value["registered"] = registered.into();
        value["myMatch"] = playing;
    }
    Ok(value)
}

/// The player's match to play now in a tournament, if any.
fn playing_in(db: &Connection, tournament: &Value, uid: &str) -> Result<Value> {
    let sql = "SELECT id FROM matches WHERE tournament_id=?1 AND status IN ('ready','live') AND (player_a=?2 OR player_b=?2)";
    crate::db::cell(db, sql, params![tournament, uid])
}

/// The tournaments of these ids (a JSON list), as a conversation's cards show them to `uid` ("" for none).
pub fn cards(db: &Connection, ids: &str, uid: &str) -> Result<Vec<Value>> {
    let sql = |extra| format!("{} WHERE t.id IN (SELECT value FROM json_each(?1))", tournaments(extra));
    let rows = if uid.is_empty() { all(db, &sql(""), [ids])? } else { all(db, &sql(MINE), [ids, uid])? };
    rows.iter().map(|t| view(db, t, uid)).collect()
}

/// The tournaments of a group, or every account's: the coming and running ones first, by date, then the past.
pub fn list(db: &Connection, group: Option<i64>, uid: &str) -> Result<Value> {
    // Every account's tournaments come with those of the account's groups.
    let scope = match group {
        Some(_) => "t.group_id IS ?1",
        None => "(t.group_id IS NULL OR t.group_id IN (SELECT group_id FROM group_members WHERE user_id=?2 AND role!='invited'))",
    };
    let order = "ORDER BY CASE WHEN t.status IN ('open','running') THEN 0 ELSE 1 END,CASE WHEN t.status IN ('open','running') THEN t.starts_at ELSE -t.starts_at END";
    // The ones shown first, then what is counted and joined for each.
    let sql = format!("{} WHERE t.id IN (SELECT t.id FROM tournaments t WHERE {scope} {order} LIMIT 100) {order}", tournaments(MINE));
    let rows = all(db, &sql, params![group, uid])?;
    Ok(rows.iter().map(|t| view(db, t, uid)).collect::<Result<Vec<_>>>()?.into())
}

/// Whether the account runs this tournament: the owner or an admin of its group.
fn organises(db: &Connection, t: &Value, uid: &str) -> bool {
    t["group_id"].as_i64().is_some_and(|group| social::member(db, group, uid, true).is_ok())
}

/// A tournament with its entrants and matches, for the account `uid` ("" for the administration).
pub fn detail(db: &Connection, id: i64, uid: &str) -> Result<Value> {
    let t = tournament_row(db, id)?;
    if !uid.is_empty() && t["group_id"].as_i64().is_some_and(|group| social::member(db, group, uid, false).is_err()) {
        return fail(404, UNKNOWN_TOURNAMENT);
    }
    let mut value = view(db, &t, uid)?;
    let sql = "SELECT p.seed,p.registered_at,p.withdrawn,u.id,u.username,u.avatar FROM tournament_players p JOIN users u ON u.id=p.user_id
         WHERE p.tournament_id=? ORDER BY p.seed IS NULL,p.seed,p.registered_at";
    value["entrants"] = Value::list(all(db, sql, [id])?.iter().map(|p| {
        let mut person = social::person(p, "id", "username", "avatar");
        person["seed"] = p["seed"].clone();
        person["registeredAt"] = p["registered_at"].clone();
        person["withdrawn"] = (p["withdrawn"] == 1).into();
        person
    }));
    value["matches"] = match_list(db, "WHERE m.tournament_id=? ORDER BY m.round,m.slot", [id])?.into();
    value["canManage"] = (!uid.is_empty() && organises(db, &t, uid)).into();
    Ok(value)
}

/// The most players a tournament takes, and the limit of one made without saying.
const MAX_PLAYERS: i64 = 100;

fn number(body: &Value, key: &str, min: i64, max: i64) -> Result<i64> {
    body[key].as_i64().filter(|n| (min..=max).contains(n)).ok_or_else(ApiError::validation)
}

/// The format shared by tournaments and battles: the event, solves to take a set, sets to take the match.
fn format(body: &Value) -> Result<(&str, i64, i64)> {
    let event = string(body, "event", 1, 16)?;
    if !practice::is_event(event) {
        return Err(ApiError::validation());
    }
    Ok((event, number(body, "points", 1, 15)?, number(body, "sets", 1, 9)?))
}

/// A new tournament: the administration's (no group, by none) or a group's, by one of its organisers.
pub fn create(db: &Connection, state: &AppState, body: &Value, group: Option<i64>, by: Option<&str>) -> Result<Value> {
    let (name, description) = (social::trimmed(body, "name", 2, 60)?, social::optional(body, "description", 500)?);
    let (event, points, sets) = format(body)?;
    let starts = number(body, "startsAt", now() - 60_000, now() + 365 * DAY_MS)?;
    let limit = if body["maxPlayers"].is_null() { MAX_PLAYERS } else { number(body, "maxPlayers", 2, MAX_PLAYERS)? };
    // An organiser runs a few tournaments at once; the administration's are not counted.
    if let Some(by) = by
        && count(db, "SELECT count(*) n FROM tournaments WHERE created_by=? AND status IN ('open','running')", [by])? >= 5
    {
        return fail(409, "You already run 5 tournaments. Wait until one is over to make another.");
    }
    exec(
        db,
        "INSERT INTO tournaments(name,description,event,group_id,created_by,starts_at,points,sets,max_players,created_at) VALUES(?,?,?,?,?,?,?,?,?,?)",
        params![name, description, event, group, by, starts, points, sets, limit, now()],
    )?;
    let id = db.last_insert_rowid();
    if let Some(group) = group {
        social::notify(db, state, &social::members(db, group)?, "tournament", json!({"tournament": id, "group": group, "created": true}));
        // Its card in the group's conversation, from its organiser.
        if let Some(by) = by {
            let author = required(db, "SELECT id,username,avatar FROM users WHERE id=?", [by], UNKNOWN_TOURNAMENT)?;
            let card = Card { tournament: Some(id), ..Card::default() };
            social::post(db, state, &social::group_conversation(db, group)?, &author, "", &card)?;
        }
    }
    detail(db, id, by.unwrap_or(""))
}

fn register(db: &Connection, state: &AppState, id: i64, uid: &str, join: bool) -> Result<Value> {
    let t = tournament_row(db, id)?;
    if t["group_id"].as_i64().is_some_and(|group| social::member(db, group, uid, false).is_err()) {
        return fail(404, UNKNOWN_TOURNAMENT);
    }
    if t["status"] != "open" {
        return fail(409, "Registration is closed: the tournament has started.");
    }
    if join {
        // Asked again (its answer lost), a registration stands, even in a tournament now full.
        let registered = one(db, "SELECT 1 FROM tournament_players WHERE tournament_id=? AND user_id=?", params![id, uid])?.is_some();
        if !registered && t["max_players"].as_i64().is_some_and(|limit| t["players"].as_i64().unwrap_or(0) >= limit) {
            return fail(409, "The tournament is full.");
        }
        exec(db, "INSERT OR IGNORE INTO tournament_players(tournament_id,user_id,registered_at) VALUES(?,?,?)", params![id, uid, now()])?;
    } else {
        exec(db, "DELETE FROM tournament_players WHERE tournament_id=? AND user_id=?", params![id, uid])?;
    }
    changed(db, state, &t)?;
    detail(db, id, uid)
}

fn entrants(db: &Connection, id: i64) -> Result<Vec<String>> {
    social::user_ids(db, "SELECT user_id FROM tournament_players WHERE tournament_id=?", [id])
}

/// Tells those who follow a tournament (its players, and its group) that it changed.
fn changed(db: &Connection, state: &AppState, t: &Value) -> Result<()> {
    let users = with_members(db, entrants(db, t["id"].as_i64().unwrap_or(0))?, &t["group_id"])?;
    social::notify(db, state, &users, "tournament", json!({"tournament": t["id"]}));
    Ok(())
}

/// Starts a tournament: draws its players into the bracket, or cancels it with fewer than two.
pub fn start(db: &Connection, state: &AppState, id: i64) -> Result<()> {
    let t = tournament_row(db, id)?;
    if t["status"] != "open" {
        return fail(409, "This tournament has already started.");
    }
    let mut players = entrants(db, id)?;
    let at = now();
    if players.len() < 2 {
        exec(db, "UPDATE tournaments SET status='cancelled',finished_at=? WHERE id=?", [at, id])?;
        return changed(db, state, &t);
    }
    shuffle(&mut players);
    let (rounds, pairs) = bracket(&players);
    let tx = db.unchecked_transaction()?;
    for (seed, player) in players.iter().enumerate() {
        exec(db, "UPDATE tournament_players SET seed=? WHERE tournament_id=? AND user_id=?", params![seed as i64 + 1, id, player])?;
    }
    for round in 1..=rounds {
        for (slot, pair) in pairs.iter().enumerate().take(pairs.len() >> (round - 1)) {
            let [a, b] = if round == 1 { *pair } else { [None; 2] };
            // A bye: the player goes through at once.
            let (status, winner) = outcome(a, b, "waiting");
            exec(
                db,
                "INSERT INTO matches(tournament_id,group_id,round,slot,event,points,sets,player_a,player_b,status,winner,created_at,finished_at)
                 VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)",
                params![id, t["group_id"], round, slot as i64, t["event"], t["points"], t["sets"], a, b, status, winner, at, (status == "done").then_some(at)],
            )?;
        }
    }
    exec(db, "UPDATE tournaments SET status='running',round=1,rounds=?,started_at=? WHERE id=?", [rounds, at, id])?;
    tx.commit()?;
    ready(db, state, id, 1)?;
    advance(db, state, id)?;
    changed(db, state, &t)
}

/// Tells the players of a round's matches that theirs can be played.
fn ready(db: &Connection, state: &AppState, id: i64, round: i64) -> Result<()> {
    let matches = all(db, &format!("{MATCHES} WHERE m.tournament_id=? AND m.round=? AND m.status='ready'"), [id, round])?;
    matches.iter().try_for_each(|m| announce(db, state, m, "ready"))
}

/// Opens the next round once every match of the current one is over, and closes the tournament after its final. Its callers
/// tell those who follow the tournament (`changed`), once.
fn advance(db: &Connection, state: &AppState, id: i64) -> Result<()> {
    loop {
        let t = tournament_row(db, id)?;
        if t["status"] != "running" {
            return Ok(());
        }
        let (round, rounds) = (t["round"].as_i64().unwrap_or(1), t["rounds"].as_i64().unwrap_or(1));
        let matches = all(db, "SELECT * FROM matches WHERE tournament_id=? AND round=? ORDER BY slot", [id, round])?;
        if matches.iter().any(|m| m["status"] != "done" && m["status"] != "cancelled") {
            return Ok(());
        }
        if round >= rounds {
            let winner = matches.first().map_or(&Value::Null, |m| &m["winner"]);
            exec(db, "UPDATE tournaments SET status='finished',winner_id=?,finished_at=? WHERE id=?", params![winner, now(), id])?;
            return Ok(());
        }
        let withdrawn = social::user_ids(db, "SELECT user_id FROM tournament_players WHERE tournament_id=? AND withdrawn=1", [id])?;
        let gone = |player: Option<&str>| player.is_some_and(|player| withdrawn.iter().any(|id| id == player));
        for pair in matches.chunks(2) {
            let slot = pair[0]["slot"].as_i64().unwrap_or(0) / 2;
            let (a, b) = (pair[0]["winner"].as_str(), pair.get(1).and_then(|m| m["winner"].as_str()));
            // A player who gave up stays in the bracket, the match given to the other.
            let (status, winner, forfeit) = match (gone(a), gone(b)) {
                (true, false) if b.is_some() => ("done", b, true),
                (false, true) if a.is_some() => ("done", a, true),
                (false, false) => {
                    let (status, winner) = outcome(a, b, "cancelled");
                    (status, winner, false)
                }
                _ => ("cancelled", None, false),
            };
            exec(
                db,
                "UPDATE matches SET player_a=?,player_b=?,status=?,winner=?,forfeit=?,finished_at=? WHERE tournament_id=? AND round=? AND slot=?",
                params![a, b, status, winner, forfeit, (status != "ready").then(now), id, round + 1, slot],
            )?;
        }
        exec(db, "UPDATE tournaments SET round=? WHERE id=?", [round + 1, id])?;
        ready(db, state, id, round + 1)?;
    }
}

/// A player gives up: before the start, their registration goes; once under way, their match under way goes to their opponent
/// and every later one too.
fn withdraw(db: &Connection, state: &AppState, id: i64, uid: &str) -> Result<Value> {
    let t = tournament_row(db, id)?;
    required(db, "SELECT 1 FROM tournament_players WHERE tournament_id=? AND user_id=?", params![id, uid], UNKNOWN_TOURNAMENT)?;
    match t["status"].text() {
        "open" => return register(db, state, id, uid, false),
        "running" => give_up(db, state, &t, uid)?,
        _ => return fail(409, "This tournament is over."),
    }
    detail(db, id, uid)
}

fn give_up(db: &Connection, state: &AppState, t: &Value, uid: &str) -> Result<()> {
    exec(db, "UPDATE tournament_players SET withdrawn=1 WHERE tournament_id=? AND user_id=?", params![t["id"], uid])?;
    let Some(playing) = playing_in(db, &t["id"], uid)?.as_i64() else { return changed(db, state, t) };
    let row = match_row(db, playing)?;
    finish(db, state, &row, 1 - seat_of(&row, uid).unwrap_or(0), true)?;
    publish(db, state, playing)
}

/// An account leaves a group (or, by none, goes with everything it owns) and what it plays there: its app would stay in a
/// competition it can no longer open, and its opponents would wait for it for ever.
pub fn leave(db: &Connection, state: &AppState, uid: &str, group: Option<i64>) -> Result<()> {
    if group.is_none() {
        for own in ids(db, "SELECT id FROM social_groups WHERE owner_id=?", [uid])? {
            close(db, state, own)?;
        }
    }
    let sql = "SELECT t.* FROM tournament_players p JOIN tournaments t ON t.id=p.tournament_id
         WHERE p.user_id=?1 AND p.withdrawn=0 AND t.status IN ('open','running') AND (?2 IS NULL OR t.group_id=?2)";
    for t in all(db, sql, params![uid, group])? {
        if t["status"] == "running" {
            give_up(db, state, &t, uid)?;
        } else {
            exec(db, "DELETE FROM tournament_players WHERE tournament_id=? AND user_id=?", params![t["id"], uid])?;
            changed(db, state, &t)?;
        }
    }
    let sql = format!("{MATCHES} WHERE m.tournament_id IS NULL AND m.status IN ('waiting','ready','live') AND (m.player_a=?1 OR m.player_b=?1) AND (?2 IS NULL OR m.group_id=?2)");
    for battle in all(db, &sql, params![uid, group])? {
        if battle["status"] == "live" {
            finish(db, state, &battle, 1 - seat_of(&battle, uid).unwrap_or(0), true)?;
            publish(db, state, battle["id"].as_i64().unwrap_or(0))?;
        } else {
            call_off(db, state, &battle)?;
        }
    }
    Ok(())
}

/// A group about to be deleted: its tournaments and battles stop first, so that the players' apps let them go.
pub fn close(db: &Connection, state: &AppState, group: i64) -> Result<()> {
    for t in ids(db, "SELECT id FROM tournaments WHERE group_id=? AND status IN ('open','running')", [group])? {
        cancel(db, state, t)?;
    }
    let sql = format!("{MATCHES} WHERE m.group_id=? AND m.tournament_id IS NULL AND m.status IN ('waiting','ready','live')");
    all(db, &sql, [group])?.iter().try_for_each(|battle| call_off(db, state, battle))
}

fn call_off(db: &Connection, state: &AppState, battle: &Value) -> Result<()> {
    exec(db, "UPDATE matches SET status='cancelled',finished_at=? WHERE id=?", params![now(), battle["id"]])?;
    announce(db, state, battle, "cancelled")?;
    group_changed(db, state, battle)?;
    publish(db, state, battle["id"].as_i64().unwrap_or(0))
}

/// What would wait for ever, looked for when the server starts: players gone without giving up what they played (before
/// `leave` did it for them), and rounds over but not closed (the server stopped between the two).
fn mend(db: &Connection, state: &AppState) -> Result<()> {
    let sql = "SELECT p.user_id,t.group_id FROM tournaments t JOIN tournament_players p ON p.tournament_id=t.id
         WHERE t.status IN ('open','running') AND t.group_id IS NOT NULL AND p.withdrawn=0
         UNION SELECT u.id,m.group_id FROM matches m JOIN users u ON u.id IN (m.player_a,m.player_b)
         WHERE m.status IN ('waiting','ready','live') AND m.tournament_id IS NULL AND m.group_id IS NOT NULL";
    for row in all(db, sql, [])? {
        if let (Some(uid), Some(group)) = (row["user_id"].as_str(), row["group_id"].as_i64())
            && social::member(db, group, uid, false).is_err()
        {
            leave(db, state, uid, Some(group))?;
        }
    }
    // A deleted account leaves its seat empty.
    let sql = format!("{MATCHES} WHERE m.status IN ('ready','live') AND (m.player_a IS NULL OR m.player_b IS NULL) OR m.status='waiting' AND m.tournament_id IS NULL AND m.player_a IS NULL");
    for row in all(db, &sql, [])? {
        match ["player_a", "player_b"].iter().position(|seat| !row[*seat].is_null()) {
            Some(seat) if playing(&row) => finish(db, state, &row, seat, true)?,
            _ => call_off(db, state, &row)?,
        }
    }
    ids(db, "SELECT id FROM tournaments WHERE status='running'", [])?.into_iter().try_for_each(|id| advance(db, state, id))
}

/// What the account is in the middle of, which the app keeps it in until it is over or given up: a battle ready or under
/// way, else a tournament under way it is still in.
pub fn current(db: &Connection, uid: &str) -> Result<Value> {
    let battle = "SELECT id FROM matches WHERE tournament_id IS NULL AND status IN ('ready','live') AND (player_a=?1 OR player_b=?1) ORDER BY id DESC LIMIT 1";
    let tournament = "SELECT t.id FROM tournaments t JOIN tournament_players p ON p.tournament_id=t.id AND p.user_id=?1
         WHERE t.status='running' AND p.withdrawn=0 AND NOT EXISTS (SELECT 1 FROM matches m WHERE m.tournament_id=t.id
           AND m.status IN ('done','cancelled') AND (m.player_a=?1 OR m.player_b=?1) AND (m.winner IS NULL OR m.winner!=?1))
         ORDER BY t.started_at LIMIT 1";
    Ok(json!({"match": crate::db::cell(db, battle, [uid])?, "tournament": crate::db::cell(db, tournament, [uid])?}))
}

/// Cancels a tournament that has not finished: its matches stop where they are.
pub fn cancel(db: &Connection, state: &AppState, id: i64) -> Result<()> {
    let t = tournament_row(db, id)?;
    if t["status"] != "open" && t["status"] != "running" {
        return fail(409, "This tournament is over.");
    }
    let stopped = ids(db, "SELECT id FROM matches WHERE tournament_id=? AND status NOT IN ('done','cancelled')", [id])?;
    exec(db, "UPDATE tournaments SET status='cancelled',finished_at=? WHERE id=?", [now(), id])?;
    exec(db, "UPDATE matches SET status='cancelled' WHERE tournament_id=? AND status NOT IN ('done','cancelled')", [id])?;
    stopped.into_iter().try_for_each(|id| publish(db, state, id))?;
    changed(db, state, &t)
}

/// Gives a match to one of its players (a no-show, a player gone): `winner` is their account.
pub fn award(db: &Connection, state: &AppState, id: i64, winner: &str) -> Result<Value> {
    let row = match_row(db, id)?;
    let seat = seat_of(&row, winner).ok_or_else(ApiError::validation)?;
    if !playing(&row) {
        return fail(409, "This match cannot be decided now.");
    }
    finish(db, state, &row, seat, true)?;
    publish(db, state, id)?;
    match_view(db, &match_row(db, id)?, true)
}

/// Starts every tournament whose date has come.
fn due(db: &Connection, state: &AppState) -> Result<()> {
    let due = ids(db, "SELECT id FROM tournaments WHERE status='open' AND starts_at<=?", [now()])?;
    due.into_iter().try_for_each(|id| start(db, state, id))
}

/// The administration's view: every tournament open to all, the latest first, with its entrants.
pub fn admin_list(db: &Connection) -> Result<Value> {
    let rows = all(db, &format!("{} WHERE t.group_id IS NULL ORDER BY t.starts_at DESC LIMIT 200", tournaments("")), [])?;
    Ok(rows.iter().map(|t| view(db, t, "")).collect::<Result<Vec<_>>>()?.into())
}

pub fn delete(db: &Connection, state: &AppState, id: i64) -> Result<Value> {
    let (t, users) = (tournament_row(db, id)?, entrants(db, id)?);
    if t["status"] == "running" {
        cancel(db, state, id)?;
    }
    exec(db, "DELETE FROM tournaments WHERE id=?", [id])?;
    social::notify(db, state, &users, "tournament", json!({"tournament": id, "deleted": true}));
    group_changed(db, state, &t)?;
    Ok(json!({"ok": true}))
}

/// A group's latest battles, the ones under way first.
pub fn battles(db: &Connection, group: i64) -> Result<Vec<Value>> {
    let order = "ORDER BY CASE WHEN m.status IN ('waiting','ready','live') THEN 0 ELSE 1 END,m.created_at DESC";
    // The ones shown first, then what is joined for each.
    match_list(db, &format!("WHERE m.id IN (SELECT m.id FROM matches m WHERE m.group_id=? AND m.tournament_id IS NULL {order} LIMIT 30) {order}"), [group])
}

/// A new battle, waiting for its opponent; its card goes to the conversation it was launched from.
fn battle(db: &Connection, state: &AppState, user: &Value, body: &Value) -> Result<Value> {
    let uid = user["id"].text();
    // Where it is launched: a conversation, a group's or two friends', or a group by its id.
    let conversation = if body.get("conversationId").is_some() {
        social::conversation(db, number(body, "conversationId", 1, i64::MAX)?, uid)?
    } else {
        let group = number(body, "groupId", 1, i64::MAX)?;
        social::member(db, group, uid, false)?;
        social::group_conversation(db, group)?
    };
    let group = conversation["group_id"].as_i64();
    let (event, points, sets) = format(body)?;
    let opponent = match group {
        Some(_) if body["opponentId"].is_null() => None,
        Some(group) => {
            let other = string(body, "opponentId", 1, 64)?;
            if other == uid || social::member(db, group, other, false).is_err() {
                return fail(422, "Pick a member of the group.");
            }
            Some(other)
        }
        // Between two friends, against the other.
        None => {
            let other = ["user_a", "user_b"].iter().find_map(|key| conversation[*key].as_str().filter(|user| *user != uid)).unwrap_or("");
            social::require_friend(db, uid, other)?;
            Some(other)
        }
    };
    // A battle is a card in the conversation: a message as far as its sender's allowance goes.
    social::message_allowed(state, uid)?;
    exec(
        db,
        "INSERT INTO matches(group_id,event,points,sets,player_a,player_b,status,created_by,created_at) VALUES(?,?,?,?,?,?,'waiting',?,?)",
        params![group, event, points, sets, uid, opponent, uid, now()],
    )?;
    let id = db.last_insert_rowid();
    social::post(db, state, &conversation, user, "", &Card { battle: Some(id), ..Card::default() })?;
    let row = match_row(db, id)?;
    let mut challenged = match (opponent, group) {
        (Some(opponent), _) => vec![opponent.to_owned()],
        (None, Some(group)) => social::members(db, group)?,
        (None, None) => Vec::new(),
    };
    challenged.retain(|other| other != uid);
    let event = json!({"match": id, "group": group, "groupName": row["group_name"], "conversation": conversation["id"], "from": row["creator_name"], "open": row["player_b"].is_null()});
    social::notify(db, state, &challenged, "battle", event);
    group_changed(db, state, &row)?;
    match_view(db, &row, false)
}

pub fn route(db: &Connection, state: &AppState, method: &str, parts: &[&str], body: &Value, user: &Value) -> Result<Value> {
    let uid = user["id"].text();
    let id = |text: &str| text.parse::<i64>().map_err(|_| ApiError::validation());
    match (method, parts) {
        ("GET", ["tournaments"]) => list(db, None, uid),
        // A group's tournament, by one of its organisers.
        ("POST", ["tournaments"]) => {
            let group = number(body, "groupId", 1, i64::MAX)?;
            social::member(db, group, uid, true)?;
            create(db, state, body, Some(group), Some(uid))
        }
        ("GET", ["tournaments", t]) => detail(db, id(t)?, uid),
        ("POST" | "DELETE", ["tournaments", t, "register"]) => register(db, state, id(t)?, uid, method == "POST"),
        ("POST", ["tournaments", t, "withdraw"]) => withdraw(db, state, id(t)?, uid),
        ("GET", ["competition"]) => current(db, uid),
        ("POST", ["tournaments", t, change @ ("start" | "cancel")]) => {
            let t = id(t)?;
            if !organises(db, &tournament_row(db, t)?, uid) {
                return fail(403, "Only the group's owner and admins run its tournaments.");
            }
            if *change == "start" { start(db, state, t)? } else { cancel(db, state, t)? }
            detail(db, t, uid)
        }
        ("POST", ["matches"]) => battle(db, state, user, body),
        ("GET", ["matches", m]) => {
            let row = match_row(db, id(m)?)?;
            visible(db, &row, uid)?;
            match_view(db, &row, true)
        }
        // A battle taken up: by the member challenged, or by anyone in the group when it is open to all.
        ("POST", ["matches", m, "accept"]) => {
            let m = id(m)?;
            let row = match_row(db, m)?;
            visible(db, &row, uid)?;
            let open = row["player_b"].is_null() || row["player_b"] == uid;
            if !row["tournament_id"].is_null() || row["status"] != "waiting" || row["player_a"] == uid || !open {
                return fail(409, "This battle cannot be accepted.");
            }
            exec(db, "UPDATE matches SET player_b=?,status='ready' WHERE id=?", params![uid, m])?;
            let row = match_row(db, m)?;
            announce(db, state, &row, "ready")?;
            group_changed(db, state, &row)?;
            match_view(db, &row, false)
        }
        // A battle withdrawn by its challenger, or declined by the member challenged, before it starts.
        ("DELETE", ["matches", m]) => {
            let row = match_row(db, id(m)?)?;
            let waiting = row["status"] == "waiting" || row["status"] == "ready";
            if !row["tournament_id"].is_null() || seat_of(&row, uid).is_none() || !waiting {
                return fail(409, "This battle cannot be called off.");
            }
            call_off(db, state, &row)?;
            Ok(json!({"ok": true}))
        }
        // A group's organisers give a match of its tournament to a player (a no-show).
        ("POST", ["matches", m, "award"]) => {
            let m = id(m)?;
            let row = match_row(db, m)?;
            let organised = match row["tournament_id"].as_i64() {
                Some(t) => organises(db, &tournament_row(db, t)?, uid),
                None => false,
            };
            if !organised {
                return fail(403, "Only the group's owner and admins decide its matches.");
            }
            award(db, state, m, string(body, "winner", 1, 64)?)
        }
        _ => fail(404, "Unknown tournament route"),
    }
}

/// Starts the tournaments whose date has come, every few seconds.
pub async fn run(state: &'static AppState) {
    if let Err(error) = state.db.call(|db| mend(db, state)).await {
        eprintln!("Tournaments: {}", error.message);
    }
    let mut interval = tokio::time::interval(Duration::from_secs(5));
    loop {
        interval.tick().await;
        if let Err(error) = state.db.call(|db| due(db, state)).await {
            eprintln!("Tournaments: {}", error.message);
        }
    }
}

struct Viewer {
    id: String,
    /// The player's seat, none for someone watching.
    seat: Option<usize>,
    tx: Outbox,
}

#[derive(Default)]
struct Room {
    viewers: Vec<Viewer>,
    /// The match as last sent, to send again when someone comes or goes.
    last: Value,
}

impl Room {
    /// Tells everyone here how the match stands, unless they know: someone who watches comes and goes unseen.
    fn send(&mut self, mut value: Value) {
        let present = [0, 1].map(|seat| self.viewers.iter().any(|viewer| viewer.seat == Some(seat)));
        value.set("present", json!(present));
        if value != self.last {
            self.last = value;
            self.tell(None, json!({"type": "state", "match": self.last}));
        }
    }

    /// A message to everyone here, written once, but the one it comes from.
    fn tell(&self, from: Option<&str>, value: Value) {
        let text = message("match", value);
        for viewer in self.viewers.iter().filter(|viewer| from != Some(&viewer.id)) {
            let _ = viewer.tx.send(text.clone());
        }
    }
}

/// Who has each match open.
#[derive(Default)]
pub struct Live(Mutex<HashMap<i64, Room>>);

impl Live {
    fn rooms(&self) -> MutexGuard<'_, HashMap<i64, Room>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn open(&self, id: i64) -> bool {
        self.rooms().contains_key(&id)
    }

    /// The match changed: everyone who has it open hears.
    fn publish(&self, id: i64, value: Value) {
        if let Some(room) = self.rooms().get_mut(&id) {
            room.send(value);
        }
    }

    fn join(&self, id: i64, viewer: Viewer, value: Value) {
        let mut rooms = self.rooms();
        let room = rooms.entry(id).or_default();
        // The same app opening the match again (in another tab, or once its player) hears its state again, in its seat.
        room.viewers.retain(|known| known.id != viewer.id);
        let (known, tx) = (room.last.clone(), viewer.tx.clone());
        room.viewers.push(viewer);
        room.send(value);
        // Nothing new for the others: told alone.
        if room.last == known {
            let _ = tx.send(message("match", json!({"type": "state", "match": known})));
        }
    }

    pub fn leave(&self, id: i64, viewer: &str) {
        let mut rooms = self.rooms();
        let Some(room) = rooms.get_mut(&id) else { return };
        let seat = room.viewers.iter().find(|known| known.id == viewer).and_then(|viewer| viewer.seat);
        room.viewers.retain(|known| known.id != viewer);
        if room.viewers.is_empty() {
            rooms.remove(&id);
            return;
        }
        room.send(room.last.clone());
        if let Some(seat) = seat {
            room.tell(None, json!({"type": "timer", "match": id, "seat": seat, "phase": "idle"}));
        }
    }

    /// A player's timer phase, to everyone else watching.
    fn relay(&self, id: i64, from: &str, seat: usize, phase: &str) {
        if let Some(room) = self.rooms().get(&id) {
            room.tell(Some(from), json!({"type": "timer", "match": id, "seat": seat, "phase": phase}));
        }
    }
}

/// A match open on the app: joining it (or leaving it), then the player's timer and moves; whoever is not a player watches.
pub async fn received(client: &mut Client, body: Value) {
    let state = client.state;
    let Some(id) = body["match"].as_i64() else { return };
    let seat = client.matches.get(&id).copied();
    let result = match (body["type"].text(), seat) {
        ("join", _) => {
            let (token, app, tx) = (client.token.clone(), client.id.clone(), client.tx.clone());
            // Among the moves (`call`, not `read`): everyone is sent the match as read here, which must not be older than the
            // last move they saw.
            let join = state.db.call(move |db| {
                let user = signed_in(db, &token)?;
                let row = match_row(db, id)?;
                visible(db, &row, user["id"].text())?;
                let seat = seat_of(&row, user["id"].text());
                state.matches.join(id, Viewer { id: app, seat, tx }, match_view(db, &row, true)?);
                Ok(seat)
            });
            join.await.map(|seat| {
                client.matches.insert(id, seat);
            })
        }
        ("leave", Some(_)) => {
            state.matches.leave(id, &client.id);
            client.matches.remove(&id);
            return;
        }
        ("timer", Some(Some(seat))) => {
            if let Some(phase) = body["phase"].as_str().filter(|phase| PHASES.contains(phase)) {
                state.matches.relay(id, &client.id, seat, phase);
            }
            return;
        }
        (_, Some(Some(seat))) => state.db.call(move |db| play(db, state, id, seat, &body)).await,
        _ => return,
    };
    if let Err(error) = result {
        client.send("match", json!({"type": "error", "match": id, "message": error.message.as_ref()}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DNF: Time = Some(None);

    fn timed(ms: i32) -> Time {
        Some(Some(ms.into()))
    }

    #[test]
    fn solves_make_sets_and_sets_the_match() {
        // First to 2 solves takes a set, first to 2 sets the match.
        let solves = [[timed(9000), timed(9500)], [timed(9900), timed(9800)], [timed(8000), DNF], [timed(9000), timed(9000)], [DNF, DNF], [timed(8000), timed(8100)], [timed(8000), timed(8100)]];
        let s = score(2, 2, &solves);
        assert_eq!((s.solves, s.sets, s.winner), (vec![Some(0), Some(1), Some(0), None, None, Some(0), Some(0)], [2, 0], Some(0)));
        // Nothing after an unfinished solve, nor after the match is won.
        let s = score(2, 2, &[[timed(9000), None], [timed(1), timed(2)]]);
        assert_eq!((s.points, s.solves.len()), ([0, 0], 0));
        let s = score(1, 1, &[[timed(2), timed(1)], [timed(1), timed(2)]]);
        assert_eq!((s.winner, s.solves.len()), (Some(1), 1));
    }

    #[test]
    fn brackets_give_byes_to_the_first_drawn() {
        let names: Vec<String> = (0..5).map(|i| format!("p{i}")).collect();
        let (rounds, pairs) = bracket(&names);
        assert_eq!((rounds, pairs.len()), (3, 4));
        // Three byes, never two byes together.
        assert!(pairs.iter().filter(|p| p[1].is_none()).count() == 3 && pairs.iter().all(|p| p[0].is_some()));
        assert_eq!(pairs[3], [Some("p3"), Some("p4")]);
        assert_eq!(bracket(&names[..2]).0, 1);
    }

    /// A tournament of three, from its registrations to its winner.
    #[test]
    fn a_tournament_runs_to_its_winner() {
        let (db, state) = (crate::db::tests::memory(), AppState::test());
        for id in ["a", "b", "c"] {
            exec(&db, "INSERT INTO users(id,username) VALUES(?1,?1)", [id]).unwrap();
        }
        let body = json!({"name": "Winter open", "event": "333", "points": 1, "sets": 1, "startsAt": now()});
        let id = create(&db, state, &body, None, None).unwrap()["id"].as_i64().unwrap();
        for uid in ["a", "b", "c"] {
            assert_eq!(register(&db, state, id, uid, true).unwrap()["registered"], true);
        }
        due(&db, state).unwrap();
        // A bye and a match: the round waits for it.
        let first = detail(&db, id, "a").unwrap();
        assert_eq!((first["status"].text(), first["round"].as_i64(), first["rounds"].as_i64()), ("running", Some(1), Some(2)));
        let race = |winner: usize| {
            let row = one(&db, "SELECT id FROM matches WHERE status='ready'", []).unwrap().unwrap();
            let m = row["id"].as_i64().unwrap();
            play(&db, state, m, 0, &json!({"type": "scramble", "number": 1, "text": "R U"})).unwrap();
            for seat in [0, 1] {
                play(&db, state, m, seat, &json!({"type": "solve", "number": 1, "ms": if seat == winner { 8000 } else { 9000 }})).unwrap();
            }
            match_row(&db, m).unwrap()
        };
        assert_eq!(race(1)["status"], "done");
        let last = race(0);
        assert_eq!(last["winner"], last["player_a"]);
        let over = detail(&db, id, "a").unwrap();
        assert!(over["status"] == "finished" && over["winner"]["id"] == last["winner"]);
        assert_eq!(cancel(&db, state, id).unwrap_err().status, 409);
    }

    /// A group (1) whose owner is "o", with these members, and a tournament of theirs already started.
    fn cup(players: &[&str]) -> (Connection, &'static AppState, i64) {
        let (db, state) = (crate::db::tests::memory(), AppState::test());
        for id in players.iter().chain(&["o"]) {
            exec(&db, "INSERT INTO users(id,username) VALUES(?1,?1)", [id]).unwrap();
        }
        exec(&db, "INSERT INTO social_groups(id,name,owner_id,created_at) VALUES(1,'Club','o',1)", []).unwrap();
        for id in players {
            exec(&db, "INSERT INTO group_members(group_id,user_id,role,joined_at) VALUES(1,?,'member',1)", [id]).unwrap();
        }
        let body = json!({"name": "Club cup", "event": "333", "points": 1, "sets": 1, "startsAt": now(), "maxPlayers": players.len()});
        let id = create(&db, state, &body, Some(1), None).unwrap()["id"].as_i64().unwrap();
        for uid in players {
            register(&db, state, id, uid, true).unwrap();
        }
        // Registered again: still in, though the tournament is full.
        assert_eq!(register(&db, state, id, players[0], true).unwrap()["registered"], true);
        start(&db, state, id).unwrap();
        (db, state, id)
    }

    fn battle_of(db: &Connection, a: &str, b: &str, status: &str) -> i64 {
        let sql = "INSERT INTO matches(group_id,event,points,sets,player_a,player_b,status,created_by,created_at) VALUES(1,'333',1,1,?1,?2,?3,?1,1)";
        exec(db, sql, [a, b, status]).unwrap();
        db.last_insert_rowid()
    }

    fn held(db: &Connection, uid: &str) -> [Option<i64>; 2] {
        let current = current(db, uid).unwrap();
        ["match", "tournament"].map(|kind| current[kind].as_i64())
    }

    #[test]
    fn a_player_gone_gives_up_what_they_play() {
        let (db, state, id) = cup(&["a", "b", "c", "d"]);
        let (live, ready) = (battle_of(&db, "b", "a", "live"), battle_of(&db, "a", "c", "ready"));
        assert_eq!(held(&db, "a"), [Some(ready), Some(id)]);
        exec(&db, "DELETE FROM group_members WHERE user_id='a'", []).unwrap();
        leave(&db, state, "a", Some(1)).unwrap();
        assert_eq!(held(&db, "a"), [None, None]);
        let (won, off) = (match_row(&db, live).unwrap(), match_row(&db, ready).unwrap());
        assert!(won["winner"] == "b" && won["forfeit"] == 1 && off["status"] == "cancelled");
        // Their opponent is through; the round waits for the other match, whose player's account goes: the final opens.
        let other = one(&db, "SELECT player_a FROM matches WHERE tournament_id=? AND status='ready'", [id]).unwrap().unwrap();
        leave(&db, state, other["player_a"].text(), None).unwrap();
        let last = all(&db, "SELECT status,winner FROM matches WHERE tournament_id=? AND round=2", [id]).unwrap();
        assert!(last[0]["status"] == "ready" && tournament_row(&db, id).unwrap()["round"] == 2);
    }

    #[test]
    fn a_group_deleted_lets_its_players_go() {
        let (db, state, id) = cup(&["a", "b"]);
        let battle = battle_of(&db, "a", "b", "live");
        let (tx, _seen) = tokio::sync::mpsc::unbounded_channel();
        let open = ids(&db, "SELECT id FROM matches WHERE tournament_id=?", [id]).unwrap()[0];
        state.matches.join(open, Viewer { id: "app".into(), seat: None, tx }, Value::Null);
        // With its owner's account.
        leave(&db, state, "o", None).unwrap();
        assert_eq!((held(&db, "a"), held(&db, "b")), ([None; 2], [None; 2]));
        assert_eq!(match_row(&db, battle).unwrap()["status"], "cancelled");
        // Whoever has the match open sees it stop.
        assert_eq!(state.matches.rooms()[&open].last["status"], "cancelled");
    }

    #[test]
    fn a_server_that_stopped_takes_its_tournaments_up_again() {
        // The match was over, the tournament not closed yet.
        let (db, state, id) = cup(&["a", "b"]);
        exec(&db, "UPDATE matches SET status='done',winner='a' WHERE tournament_id=?", [id]).unwrap();
        mend(&db, state).unwrap();
        let t = tournament_row(&db, id).unwrap();
        assert!(t["status"] == "finished" && t["winner_id"] == "a");
        // An account deleted and a member gone, before they gave anything up.
        let (db, state, id) = cup(&["a", "b", "c", "d", "e"]);
        let battle = battle_of(&db, "a", "b", "live");
        exec(&db, "DELETE FROM users WHERE id='a'", []).unwrap();
        exec(&db, "DELETE FROM group_members WHERE user_id='c'", []).unwrap();
        mend(&db, state).unwrap();
        assert_eq!((held(&db, "c"), match_row(&db, battle).unwrap()["winner"].text()), ([None, None], "b"));
        assert!(all(&db, "SELECT 1 FROM matches WHERE tournament_id=? AND status='ready' AND (player_a IS NULL OR player_b IS NULL)", [id]).unwrap().is_empty());
        // Nothing left to do: the tournament is as the first pass left it.
        let before = detail(&db, id, "").unwrap().to_string();
        mend(&db, state).unwrap();
        assert_eq!(detail(&db, id, "").unwrap().to_string(), before);
    }

    #[test]
    fn a_watcher_who_becomes_a_player_takes_their_seat() {
        let (live, (tx, _seen)) = (Live::default(), tokio::sync::mpsc::unbounded_channel());
        for seat in [None, Some(1)] {
            live.join(7, Viewer { id: "app".into(), seat, tx: tx.clone() }, json!({"id": 7}));
        }
        assert_eq!(live.rooms()[&7].last["present"], json!([false, true]));
        assert_eq!(live.rooms()[&7].viewers.len(), 1);
    }

    /// Only whoever arrives hears a match that has not changed; a player's coming or going is told to all.
    #[test]
    fn who_watches_comes_and_goes_unseen() {
        let (live, state) = (Live::default(), json!({"id": 7}));
        let enter = |app: &str, seat| {
            let (tx, heard) = tokio::sync::mpsc::unbounded_channel();
            live.join(7, Viewer { id: app.into(), seat, tx }, state.clone());
            heard
        };
        let (first, second) = (enter("a", None), enter("b", None));
        assert_eq!((first.len(), second.len()), (1, 1));
        live.leave(7, "b");
        assert_eq!(first.len(), 1);
        let player = enter("c", Some(0));
        assert_eq!((first.len(), player.len()), (2, 1));
        live.leave(7, "c");
        assert!(first.len() > 2);
    }
}
