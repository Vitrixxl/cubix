//! Coaching: players apply to coach (the administration approves them), coaches publish a profile and their weekly hours,
//! players book one of the slots those hours offer, talk with their coach and meet them in a video call. Payment comes
//! later: a booking is confirmed at once and keeps the price shown when it was made.
//!
//! The HTTP routes live under /api/coaching. The app's socket (live.rs, channel "coaching") pushes chat messages and booking
//! changes to every open app of an account, and relays the WebRTC signalling of a session's call between its coach and
//! student; the media itself goes peer to peer.
//!
//! Pictures and videos sent in a conversation are posted raw to /api/coaching/conversations/{id}/media (`upload`) and kept
//! as files beside the database; only the two parties of the conversation fetch them back (`media`).

use crate::{
    AppState,
    accounts::{DAY_MS, count, now, parse_uuid, signed_in, uuid},
    api::string,
    db::{all, cell, exec, one, required},
    error::{ApiError, Result, fail},
    http::{Reply, Req, Res, accepts, answer, error_answer, file, percent_decode, set, store},
    journey,
    live::{Client, Outbox, message},
    practice, social, stats,
    value::{Value, json, parse},
    ws::Message,
};
use hyper::header;
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use rusqlite::{Connection, params};
use std::{
    collections::{HashMap, HashSet},
    env, fs, io,
    os::unix::ffi::OsStrExt as _,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

const MINUTE: i64 = 60_000;
/// Slots are offered from an hour ahead, four weeks out.
const NOTICE: i64 = 60 * MINUTE;
const HORIZON_DAYS: i64 = 28;
const CANCELLATION_POLICY: &str = "24h-v1";

/// Whether a session starting at `starts` can still be cancelled.
fn cancellable(starts: i64, at: i64) -> bool {
    starts.saturating_sub(at) > DAY_MS
}

/// The session lengths a coach may choose, in minutes.
const LENGTHS: [i64; 5] = [30, 45, 60, 90, 120];

fn length(value: &Value) -> Option<i64> {
    value.as_i64().filter(|minutes| LENGTHS.contains(minutes))
}

/// The call opens a quarter of an hour before the session and stays open half an hour after it.
const EARLY: i64 = 15 * MINUTE;
const LATE: i64 = 30 * MINUTE;
const UNKNOWN_COACH: &str = "Unknown coach";
const UNKNOWN_BOOKING: &str = "Unknown session";
const UNKNOWN_CONVERSATION: &str = "Unknown conversation";
const UNKNOWN_MEDIA: &str = "Unknown picture or video";
const UNKNOWN_PERSON: &str = "Unknown person";

/// The largest video a message carries; pictures stop at `IMAGE_MAX`.
pub const MEDIA_MAX: usize = 64 << 20;
const IMAGE_MAX: u64 = 10 << 20;
pub const AVATAR_MAX: usize = 2 << 20;
/// What an account may keep on the server's card in pictures and videos, in all and sent over a day, and the free space
/// under which uploads stop, kept for the database.
const MEDIA_QUOTA: i64 = 500 << 20;
const MEDIA_DAY_QUOTA: i64 = 200 << 20;
const MEDIA_FLOOR: u64 = 1 << 30;
/// The sessions to come a student may hold with one coach.
const MAX_UPCOMING: i64 = 3;

/// A list of short distinct words (events, languages).
fn words<'a>(body: &'a Value, key: &str, items: usize, max: usize) -> Result<Vec<&'a str>> {
    let Some(value) = body.get(key) else { return Ok(Vec::new()) };
    let list = value.as_array().filter(|list| list.len() <= items).ok_or_else(ApiError::validation)?;
    let mut words = Vec::new();
    for item in list {
        let word = item.as_str().map(str::trim).filter(|word| (1..=max).contains(&word.chars().count())).ok_or_else(ApiError::validation)?;
        if !words.contains(&word) {
            words.push(word);
        }
    }
    Ok(words)
}

fn events(body: &Value) -> Result<Vec<&str>> {
    let list = words(body, "events", 24, 16)?;
    let named = |event: &&str| event.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if list.iter().all(named) { Ok(list) } else { Err(ApiError::validation()) }
}

/// A boolean, true when absent.
fn on(body: &Value, key: &str) -> Result<bool> {
    body.get(key).map_or(Some(true), Value::as_bool).ok_or_else(ApiError::validation)
}

/// A JSON list stored as text.
fn parsed(value: &Value) -> Value {
    parse(value.text().as_bytes()).unwrap_or_else(|| json!([]))
}

fn ice_servers() -> Value {
    let own = env::var("CUBIX_ICE_SERVERS").ok().and_then(|text| parse(text.as_bytes())).filter(|list| list.as_array().is_some());
    own.unwrap_or_else(|| json!([{"urls": ["stun:stun.l.google.com:19302", "stun:stun1.l.google.com:19302"]}]))
}

/// A coach with their rating and how much they have coached.
const COACHES: &str = "SELECT c.*,u.username,u.avatar,
 (SELECT avg(rating) FROM coach_reviews r WHERE r.coach_id=c.user_id) rating,
 (SELECT count(*) FROM coach_reviews r WHERE r.coach_id=c.user_id) reviews,
 (SELECT count(*) FROM coach_bookings b WHERE b.coach_id=c.user_id AND b.status='booked' AND b.ends_at<=?1) sessions,
 (SELECT count(DISTINCT student_id) FROM coach_bookings b WHERE b.coach_id=c.user_id AND b.status='booked') students
 FROM coaches c JOIN users u ON u.id=c.user_id";

/// The public face of a coach.
fn coach_view(row: &Value) -> Value {
    json!({
        "id": row["user_id"],
        "username": row["username"],
        "headline": row["headline"],
        "bio": row["bio"],
        "events": parsed(&row["events"]),
        "languages": parsed(&row["languages"]),
        "priceCents": row["price_cents"],
        "sessionMinutes": row["session_minutes"],
        "timezone": row["timezone"],
        "accepting": row["accepting"] == 1,
        "active": row["active"] == 1,
        "rating": row["rating"],
        "reviews": row["reviews"],
        "sessions": row["sessions"],
        "students": row["students"],
        "since": row["created_at"],
        "avatar": avatar_url(&row["avatar"]),
        "newStudents": row["new_students"] == 1,
    })
}

/// `coach_view` with what only the coach sees: their hours as they entered them.
fn own_view(row: &Value) -> Value {
    let mut value = coach_view(row);
    value["windows"] = parsed(&row["windows"]);
    value["daysOff"] = parsed(&row["days_off"]);
    value["overrides"] = parsed(&row["overrides"]);
    value
}

fn coach_row(db: &Connection, id: &str) -> Result<Option<Value>> {
    one(db, &format!("{COACHES} WHERE c.user_id=?2"), params![now(), id])
}

/// The caller's own coach profile, while the administration keeps it active.
fn own_coach(db: &Connection, uid: &str) -> Result<Value> {
    coach_row(db, uid)?.filter(|coach| coach["active"] == 1).ok_or_else(|| ApiError::new(403, "Only coaches can do this."))
}

/// The coach `id` while the administration keeps them active.
fn active_coach(db: &Connection, id: &str) -> Result<Value> {
    coach_row(db, id)?.filter(|coach| coach["active"] == 1).ok_or_else(|| ApiError::new(404, UNKNOWN_COACH))
}

/// One weekly opening: a weekday (0 = Monday) and minutes of the day, repeated from `from` until `until` (the whole days,
/// both included) or for good.
struct Window {
    weekday: i64,
    start: i64,
    end: i64,
    from: Option<Date>,
    until: Option<Date>,
}

fn date(value: &Value) -> Option<Date> {
    value.as_str()?.parse().ok()
}

/// `start` and `end` of an hour range: quarter hours of one day, the end after the start.
fn minutes_of_day(value: &Value) -> Option<(i64, i64)> {
    let (start, end) = (value["start"].as_i64()?, value["end"].as_i64()?);
    (start % 15 == 0 && end % 15 == 0 && 0 <= start && start < end && end <= 1440).then_some((start, end))
}

/// A date given as YYYY-MM-DD, or nothing when the key is absent or null.
fn optional_date(value: &Value, key: &str) -> Result<Option<Date>> {
    match &value[key] {
        Value::Null => Ok(None),
        day => date(day).map(Some).ok_or_else(ApiError::validation),
    }
}

fn windows(coach: &Value) -> Vec<Window> {
    let window = |w: &Value| {
        let (weekday, start, end) = (w["weekday"].as_i64()?, w["start"].as_i64()?, w["end"].as_i64()?);
        Some(Window { weekday, start, end, from: date(&w["from"]), until: date(&w["until"]) })
    };
    parsed(&coach["windows"]).items().iter().filter_map(window).collect()
}

/// One day's exception to the weekly hours: extra hours (`open`) or hours taken back, in minutes of that day.
struct Override {
    date: Date,
    start: i64,
    end: i64,
    open: bool,
}

fn overrides(coach: &Value) -> Vec<Override> {
    let change = |o: &Value| Some(Override { date: date(&o["date"])?, start: o["start"].as_i64()?, end: o["end"].as_i64()?, open: o["open"].as_bool()? });
    parsed(&coach["overrides"]).items().iter().filter_map(change).collect()
}

/// The hours a coach is open on a day, in minutes of that day, sorted and apart: the weekly openings in force that day and
/// its extra hours, less the hours taken back. None on a day off.
fn hours_on(day: Date, openings: &[Window], changes: &[Override], off: &HashSet<String>) -> Vec<(i64, i64)> {
    if off.contains(&day.to_string()) {
        return Vec::new();
    }
    let weekday = i64::from(day.weekday().to_monday_zero_offset());
    let weekly = openings.iter().filter(|w| w.weekday == weekday && w.from.is_none_or(|from| from <= day) && w.until.is_none_or(|until| day <= until));
    let extra = changes.iter().filter(|o| o.open && o.date == day);
    let mut open: Vec<_> = weekly.map(|w| (w.start, w.end)).chain(extra.map(|o| (o.start, o.end))).collect();
    open.sort_unstable();
    let mut merged: Vec<(i64, i64)> = Vec::new();
    for (start, end) in open {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    for o in changes.iter().filter(|o| !o.open && o.date == day) {
        let around = |(start, end): (i64, i64)| [(start, end.min(o.start)), (start.max(o.end), end)];
        merged = merged.into_iter().flat_map(around).filter(|(start, end)| start < end).collect();
    }
    merged
}

/// A session, `[start, end)` in milliseconds.
pub type Slot = (i64, i64);

/// The sessions of each of these coaches still to come or under way, those they take with another coach included, which no
/// new booking may overlap.
fn busy(db: &Connection, coaches: &[&str], from: i64) -> Result<HashMap<String, Vec<Slot>>> {
    let sql = "SELECT coach_id id,starts_at,ends_at FROM coach_bookings WHERE coach_id IN (SELECT value FROM json_each(?1)) AND status='booked' AND ends_at>?2
         UNION ALL SELECT student_id,starts_at,ends_at FROM coach_bookings WHERE student_id IN (SELECT value FROM json_each(?1)) AND status='booked' AND ends_at>?2";
    let mut busy: HashMap<_, Vec<Slot>> = HashMap::new();
    for row in all(db, sql, params![json!(coaches).to_string(), from])? {
        let times = |key: &str| row[key].as_i64().unwrap_or(0);
        busy.entry(row["id"].text().to_owned()).or_default().push((times("starts_at"), times("ends_at")));
    }
    Ok(busy)
}

/// The slots a coach offers now, over the next `days`: none while they take no booking.
fn offered(db: &Connection, coach: &Value, at: i64, days: i64) -> Result<Vec<Slot>> {
    if coach["accepting"] != 1 {
        return Ok(Vec::new());
    }
    let busy = busy(db, &[coach["user_id"].text()], at)?;
    Ok(free_slots(coach, busy.values().next().map_or(&[], Vec::as_slice), at, days))
}

/// The free slots of a coach from `from` for `days` days: each day's open hours (`hours_on`), cut into sessions, on the
/// coach's own clock (so a change of daylight saving time keeps their hours), minus booked sessions and anything sooner than
/// the notice. Sorted.
pub fn free_slots(coach: &Value, busy: &[Slot], from: i64, days: i64) -> Vec<Slot> {
    let (Ok(zone), Ok(start)) = (TimeZone::get(coach["timezone"].as_str().unwrap_or("UTC")), Timestamp::from_millisecond(from)) else { return Vec::new() };
    let minutes = length(&coach["session_minutes"]).unwrap_or(60);
    let (openings, changes) = (windows(coach), overrides(coach));
    let off: HashSet<String> = parsed(&coach["days_off"]).items().iter().filter_map(|day| day.as_str().map(str::to_owned)).collect();
    let (earliest, latest) = (from + NOTICE, from + days * DAY_MS);
    let mut day = start.to_zoned(zone.clone()).date();
    let mut slots = Vec::new();
    for _ in 0..=days {
        for (open, close) in hours_on(day, &openings, &changes, &off) {
            for m in (open..=close - minutes).step_by(minutes as usize).filter(|m| (0..1440).contains(m)) {
                let Ok(at) = day.at((m / 60) as i8, (m % 60) as i8, 0, 0).to_zoned(zone.clone()) else { continue };
                let start = at.timestamp().as_millisecond();
                let end = start + minutes * MINUTE;
                if start >= earliest && start < latest && !busy.iter().any(|taken| taken.0 < end && start < taken.1) {
                    slots.push((start, end));
                }
            }
        }
        let Ok(next) = day.tomorrow() else { break };
        day = next;
    }
    slots.sort_unstable();
    slots.dedup();
    slots
}

const BOOKINGS: &str = "SELECT b.*,cu.username coach_name,su.username student_name,cu.avatar coach_avatar,su.avatar student_avatar,r.rating,r.comment review_comment,
 cv.id conversation_id FROM coach_bookings b JOIN users cu ON cu.id=b.coach_id JOIN users su ON su.id=b.student_id
 LEFT JOIN coach_reviews r ON r.booking_id=b.id
 LEFT JOIN coach_conversations cv ON cv.coach_id=b.coach_id AND cv.student_id=b.student_id";

/// The other party of a session or a conversation row (with `coach_*` and `student_*` columns).
fn party(row: &Value, uid: &str) -> Value {
    if row["coach_id"] == uid {
        social::person(row, "student_id", "student_name", "student_avatar")
    } else {
        social::person(row, "coach_id", "coach_name", "coach_avatar")
    }
}

/// The account's role in a session or a conversation row.
fn role(row: &Value, uid: &str) -> &'static str {
    if row["coach_id"] == uid { "coach" } else { "student" }
}

/// A session as one of its two parties sees it.
fn booking_view(row: &Value, uid: &str) -> Value {
    json!({
        "id": row["id"],
        "role": role(row, uid),
        "coachId": row["coach_id"],
        "coachName": row["coach_name"],
        "studentId": row["student_id"],
        "studentName": row["student_name"],
        "with": party(row, uid),
        "startsAt": row["starts_at"],
        "endsAt": row["ends_at"],
        "status": row["status"],
        "note": row["note"],
        "priceCents": row["price_cents"],
        "createdAt": row["created_at"],
        "cancelledAt": row["cancelled_at"],
        "cancelledByMe": row["cancelled_by"] == uid,
        "review": (!row["rating"].is_null()).then(|| json!({"rating": row["rating"], "comment": row["review_comment"]})),
        "conversationId": row["conversation_id"],
        "proposal": (!row["proposed_start"].is_null()).then(|| json!({"start": row["proposed_start"], "end": row["proposed_end"]})),
    })
}

fn booking_row(db: &Connection, id: &str, uid: &str) -> Result<Value> {
    required(db, &format!("{BOOKINGS} WHERE b.id=?1 AND (b.coach_id=?2 OR b.student_id=?2)"), [id, uid], UNKNOWN_BOOKING)
}

const CONVERSATIONS: &str = "SELECT cv.*,cu.username coach_name,su.username student_name,cu.avatar coach_avatar,su.avatar student_avatar,
 last.body last_body,last.created_at last_at,last.sender_id last_sender,last.media_type last_media,
 (SELECT count(*) FROM coach_messages m WHERE m.conversation_id=cv.id AND m.sender_id!=?1 AND m.read_at IS NULL) unread,
 EXISTS(SELECT 1 FROM coach_bookings b WHERE b.coach_id=cv.coach_id AND b.student_id=cv.student_id) booked
 FROM coach_conversations cv JOIN users cu ON cu.id=cv.coach_id JOIN users su ON su.id=cv.student_id
 LEFT JOIN coach_messages last ON last.id=(SELECT m.id FROM coach_messages m WHERE m.conversation_id=cv.id ORDER BY m.id DESC LIMIT 1)";

fn conversation_view(row: &Value, uid: &str) -> Value {
    let last = || json!({"body": row["last_body"], "media": row["last_media"], "at": row["last_at"], "mine": row["last_sender"] == uid});
    json!({
        "id": row["id"],
        "role": role(row, uid),
        "coachId": row["coach_id"],
        "studentId": row["student_id"],
        "with": party(row, uid),
        "lastMessage": (!row["last_at"].is_null()).then(last),
        "unread": row["unread"],
        "updatedAt": row["updated_at"],
        // Messages open once the student booked the coach.
        "open": row["booked"] == 1,
        // The coach's private notes on the student never reach the student.
        "note": (row["coach_id"] == uid).then_some(&row["note"]),
    })
}

fn conversation_row(db: &Connection, id: &str, uid: &str) -> Result<Value> {
    let id: i64 = id.parse().map_err(|_| ApiError::validation())?;
    required(db, &format!("{CONVERSATIONS} WHERE cv.id=?2 AND (cv.coach_id=?1 OR cv.student_id=?1)"), params![uid, id], UNKNOWN_CONVERSATION)
}

/// The conversation of a coach and a student, created on first need: its id.
fn conversation_between(db: &Connection, coach: &str, student: &str) -> Result<Value> {
    exec(db, "INSERT OR IGNORE INTO coach_conversations(coach_id,student_id,updated_at) VALUES(?,?,?)", params![coach, student, now()])?;
    cell(db, "SELECT id FROM coach_conversations WHERE coach_id=? AND student_id=?", [coach, student])
}

fn unread(db: &Connection, uid: &str) -> Result<i64> {
    let sql = "SELECT count(*) n FROM coach_messages m JOIN coach_conversations cv ON cv.id=m.conversation_id
         WHERE (cv.coach_id=?1 OR cv.student_id=?1) AND m.sender_id!=?1 AND m.read_at IS NULL";
    count(db, sql, [uid])
}

fn application_view(row: &Value) -> Value {
    json!({
        "id": row["id"],
        "userId": row["user_id"],
        "username": row["username"],
        "email": row["email"],
        "events": parsed(&row["events"]),
        "experience": row["experience"],
        "message": row["message"],
        "status": row["status"],
        "createdAt": row["created_at"],
        "decidedAt": row["decided_at"],
    })
}

/// Tells every open app of the account.
fn notify(state: &AppState, user: &str, value: Value) {
    state.coaching.tell(user, &message("coaching", value));
}

/// Tells the apps of both parties of a session that their bookings changed.
fn notify_parties(state: &AppState, row: &Value) {
    for key in ["coach_id", "student_id"] {
        notify(state, row[key].text(), json!({"type": "bookings"}));
    }
}

/// The routes under /api/coaching/, `parts` after it.
pub fn route(db: &Connection, state: &AppState, method: &str, parts: &[&str], query: &HashMap<String, String>, body: &Value, user: &Value) -> Result<Value> {
    let uid = user["id"].text();
    let booking = |id: &str| Ok(booking_view(&booking_row(db, id, uid)?, uid));
    match (method, parts) {
        ("GET", ["me"]) => {
            let sql = "SELECT a.*,u.username FROM coach_applications a JOIN users u ON u.id=a.user_id WHERE a.user_id=? ORDER BY a.id DESC LIMIT 1";
            Ok(json!({
                "coach": coach_row(db, uid)?.as_ref().map(own_view),
                "application": one(db, sql, [uid])?.as_ref().map(application_view),
                "unread": unread(db, uid)?,
                "iceServers": ice_servers(),
                "lengths": LENGTHS,
            }))
        }
        ("POST", ["application"]) => apply(db, uid, body),
        ("GET", ["coaches"]) => coaches(db),
        ("GET", ["coaches", id]) => coach_page(db, id, uid),
        ("GET", ["coaches", id, "slots"]) => {
            let coach = active_coach(db, id)?;
            let days = query.get("days").map_or(Some(HORIZON_DAYS), |days| days.parse().ok().filter(|days| (1..=HORIZON_DAYS).contains(days)));
            let days = days.ok_or_else(ApiError::validation)?;
            // Someone new sees no slot while the coach keeps to the students they have.
            let welcome = coach["new_students"] == 1 || coached(db, id, uid)?;
            let slots = if welcome { offered(db, &coach, now(), days)? } else { Vec::new() };
            Ok(json!({
                "timezone": coach["timezone"],
                "sessionMinutes": coach["session_minutes"],
                "priceCents": coach["price_cents"],
                "accepting": coach["accepting"] == 1,
                "welcome": welcome,
                "slots": Value::list(slots.iter().map(|(start, end)| json!({"start": start, "end": end}))),
            }))
        }
        ("PUT", ["profile"]) => {
            own_coach(db, uid)?;
            let price = body.get("priceCents").map_or(Some(0), Value::as_i64).filter(|price| (0..=100_000).contains(price)).ok_or_else(ApiError::validation)?;
            let (events, languages) = (json!(events(body)?).to_string(), json!(words(body, "languages", 10, 24)?).to_string());
            let (headline, bio) = (social::optional(body, "headline", 80)?, social::optional(body, "bio", 2000)?);
            exec(
                db,
                "UPDATE coaches SET headline=?,bio=?,events=?,languages=?,price_cents=?,accepting=?,new_students=? WHERE user_id=?",
                params![headline, bio, events, languages, price, on(body, "accepting")?, on(body, "newStudents")?, uid],
            )?;
            Ok(own_view(&own_coach(db, uid)?))
        }
        ("PUT", ["availability"]) => set_availability(db, uid, body),
        ("GET", ["bookings"]) => {
            let rows = all(db, &format!("{BOOKINGS} WHERE b.coach_id=?1 OR b.student_id=?1 ORDER BY b.starts_at DESC LIMIT 500"), [uid])?;
            Ok(Value::list(rows.iter().map(|row| booking_view(row, uid))))
        }
        ("POST", ["bookings"]) => book(db, state, uid, body),
        ("POST", ["bookings", id, "cancel"]) => {
            let (row, at) = (booking_row(db, id, uid)?, now());
            if row["status"] != "booked" {
                return fail(409, "This session is already cancelled.");
            }
            if row["ends_at"].as_i64().unwrap_or(0) <= at {
                return fail(409, "This session is over.");
            }
            if !cancellable(row["starts_at"].as_i64().unwrap_or(0), at) {
                return fail(409, "Sessions cannot be cancelled in the final 24 hours before they start.");
            }
            let sql = "UPDATE coach_bookings SET status='cancelled',cancelled_at=?,cancelled_by=?,proposed_start=NULL,proposed_end=NULL WHERE id=?";
            exec(db, sql, params![at, uid, id])?;
            notify_parties(state, &row);
            booking(id)
        }
        // The coach offers another time for a coming session (or takes the offer back with `start: null`).
        ("POST", ["bookings", id, "propose"]) => {
            let row = booking_row(db, id, uid)?;
            if row["coach_id"] != uid {
                return fail(403, "Only the coach offers another time.");
            }
            let (starts, ends) = (row["starts_at"].as_i64().unwrap_or(0), row["ends_at"].as_i64().unwrap_or(0));
            if row["status"] != "booked" || ends <= now() {
                return fail(409, "This session can no longer be moved.");
            }
            let mut offer = None;
            if !body["start"].is_null() {
                let start = body["start"].as_i64().ok_or_else(ApiError::validation)?;
                let end = start.saturating_add(ends - starts);
                if start < now() + NOTICE {
                    return fail(422, "Offer a time at least an hour from now.");
                }
                if start == starts {
                    return fail(422, "That is the time of the session already.");
                }
                clash(db, &row, start, end)?;
                offer = Some((start, end));
            }
            exec(db, "UPDATE coach_bookings SET proposed_start=?,proposed_end=? WHERE id=?", params![offer.map(|o| o.0), offer.map(|o| o.1), id])?;
            notify_parties(state, &row);
            booking(id)
        }
        // The student takes the time the coach offered, or keeps the session where it was.
        ("POST", ["bookings", id, "answer"]) => {
            let row = booking_row(db, id, uid)?;
            if row["student_id"] != uid {
                return fail(403, "Only the student answers an offer.");
            }
            let (Some(start), Some(end)) = (row["proposed_start"].as_i64(), row["proposed_end"].as_i64()) else {
                return fail(409, "The coach took this offer back.");
            };
            if row["status"] != "booked" {
                return fail(409, "This session is cancelled.");
            }
            // In one statement: a read beside it never sees the session moved and still offered.
            let mut sql = "UPDATE coach_bookings SET proposed_start=NULL,proposed_end=NULL WHERE id=?";
            if body["accept"].as_bool().ok_or_else(ApiError::validation)? {
                // It took place, and may be reviewed: it no longer moves.
                if row["ends_at"].as_i64().unwrap_or(0) <= now() {
                    return fail(409, "This session is over.");
                }
                if start <= now() {
                    return fail(409, "This time has passed.");
                }
                clash(db, &row, start, end)?;
                sql = "UPDATE coach_bookings SET starts_at=proposed_start,ends_at=proposed_end,proposed_start=NULL,proposed_end=NULL WHERE id=?";
            }
            exec(db, sql, [id])?;
            notify_parties(state, &row);
            booking(id)
        }
        ("POST", ["bookings", id, "review"]) => {
            let row = booking_row(db, id, uid)?;
            if row["student_id"] != uid {
                return fail(403, "Only the student reviews a session.");
            }
            if row["status"] != "booked" || row["ends_at"].as_i64().is_none_or(|ends| ends > now()) {
                return fail(409, "You can review a session once it is over.");
            }
            let rating = body["rating"].as_i64().filter(|n| (1..=5).contains(n)).ok_or_else(ApiError::validation)?;
            exec(
                db,
                "INSERT INTO coach_reviews(booking_id,coach_id,student_id,rating,comment,created_at) VALUES(?,?,?,?,?,?)
                 ON CONFLICT(booking_id) DO UPDATE SET rating=excluded.rating,comment=excluded.comment,created_at=excluded.created_at",
                params![id, row["coach_id"], uid, rating, social::optional(body, "comment", 1000)?, now()],
            )?;
            booking(id)
        }
        ("GET", ["conversations"]) => {
            let rows = all(db, &format!("{CONVERSATIONS} WHERE cv.coach_id=?1 OR cv.student_id=?1 ORDER BY cv.updated_at DESC LIMIT 300"), [uid])?;
            Ok(Value::list(rows.iter().map(|row| conversation_view(row, uid))))
        }
        // A player who booked a coach (a session not cancelled) opens their conversation; coaches answer in the ones opened
        // with them.
        ("POST", ["conversations"]) => {
            let id = string(body, "coachId", 1, 64)?;
            if id == uid {
                return fail(422, "You cannot message yourself.");
            }
            let coach = active_coach(db, id)?;
            if !coached(db, id, uid)? {
                return Err(ApiError::new(403, format!("Book a session with {} to write to them.", coach["username"].as_str().unwrap_or("this coach"))));
            }
            let conversation = conversation_between(db, id, uid)?;
            Ok(conversation_view(&conversation_row(db, &conversation.to_string(), uid)?, uid))
        }
        ("GET", ["conversations", id, "messages"]) => {
            let conversation = conversation_row(db, id, uid)?;
            let before = query.get("before").map_or(Ok(i64::MAX), |before| before.parse().map_err(|_| ApiError::validation()))?;
            let sql = format!("SELECT {MESSAGE} FROM coach_messages WHERE conversation_id=? AND id<? ORDER BY id DESC LIMIT 200");
            Ok(Value::list(all(db, &sql, params![conversation["id"], before])?.iter().rev().map(message_view)))
        }
        ("POST", ["conversations", id, "messages"]) => {
            let conversation = writable(db, id, uid)?;
            let text = social::trimmed(body, "body", 1, 2000)?;
            social::message_allowed(state, uid)?;
            post(db, state, &conversation, user, text, None)
        }
        ("POST", ["conversations", id, "read"]) => {
            let conversation = conversation_row(db, id, uid)?;
            let id = &conversation["id"];
            let read = exec(db, "UPDATE coach_messages SET read_at=? WHERE conversation_id=? AND sender_id!=? AND read_at IS NULL", params![now(), id, uid])?;
            let unread = unread(db, uid)?;
            if read > 0 {
                // The account's other apps take the new count as it is.
                notify(state, uid, json!({"type": "read", "conversation": id, "unread": unread}));
            }
            Ok(json!({"ok": true, "read": read, "unread": unread}))
        }
        ("PUT", ["conversations", id, "note"]) => {
            let conversation = conversation_row(db, id, uid)?;
            if conversation["coach_id"] != uid {
                return fail(403, "Only the coach keeps notes.");
            }
            exec(db, "UPDATE coach_conversations SET note=? WHERE id=?", params![social::optional(body, "note", 20000)?, conversation["id"]])?;
            Ok(conversation_view(&conversation_row(db, id, uid)?, uid))
        }
        ("GET", ["dashboard"]) => dashboard(db, uid),
        ("GET", ["people", id]) => person(db, uid, id),
        _ => fail(404, "Not found"),
    }
}

/// A player asks to coach.
fn apply(db: &Connection, uid: &str, body: &Value) -> Result<Value> {
    if coach_row(db, uid)?.is_some_and(|coach| coach["active"] == 1) {
        return fail(409, "You are already a coach.");
    }
    if one(db, "SELECT id FROM coach_applications WHERE user_id=? AND status='pending'", [uid])?.is_some() {
        return fail(409, "Your application is already being reviewed.");
    }
    let email = string(body, "email", 3, 254)?.trim();
    let valid = email.split_once('@').is_some_and(|(name, domain)| !name.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.'));
    if !valid || email.contains(char::is_whitespace) {
        return fail(422, "Enter a valid e-mail address.");
    }
    let experience = social::optional(body, "experience", 1000)?;
    let message = social::optional(body, "message", 2000)?;
    if message.is_empty() {
        return fail(422, "Tell us a little about how you would coach.");
    }
    let events = json!(events(body)?).to_string();
    exec(
        db,
        "INSERT INTO coach_applications(user_id,email,events,experience,message,created_at) VALUES(?,?,?,?,?,?)",
        params![uid, email, events, experience, message, now()],
    )?;
    let sql = "SELECT a.*,u.username FROM coach_applications a JOIN users u ON u.id=a.user_id WHERE a.id=last_insert_rowid()";
    Ok(application_view(&required(db, sql, [], "Unknown application")?))
}

/// Every coach, the best rated first, with their next slot and how they practise.
fn coaches(db: &Connection) -> Result<Value> {
    let at = now();
    let rows = all(db, &format!("{COACHES} WHERE c.active=1 ORDER BY rating IS NULL, rating DESC, sessions DESC, u.username LIMIT 200"), [at])?;
    let ids: Vec<&str> = rows.iter().map(|row| row["user_id"].text()).collect();
    let (busy, mut practices) = (busy(db, &ids, at)?, practices(db, &ids, 1)?);
    Ok(Value::list(rows.iter().map(|row| {
        let id = row["user_id"].text();
        let taken = busy.get(id).map_or(&[][..], Vec::as_slice);
        let slots = if row["accepting"] == 1 { free_slots(row, taken, at, HORIZON_DAYS) } else { Vec::new() };
        let mut value = coach_view(row);
        value["nextSlot"] = slots.first().map(|slot| slot.0).into();
        value["openSlots"] = slots.len().into();
        value["practice"] = practices.remove(id).into();
        value
    })))
}

fn coach_page(db: &Connection, id: &str, uid: &str) -> Result<Value> {
    let coach = coach_row(db, id)?.filter(|coach| coach["active"] == 1 || id == uid).ok_or_else(|| ApiError::new(404, UNKNOWN_COACH))?;
    let reviews = "SELECT r.rating,r.comment,r.created_at at,u.username FROM coach_reviews r JOIN users u ON u.id=r.student_id
                 WHERE r.coach_id=? ORDER BY r.created_at DESC LIMIT 100";
    // How many gave each rating, from 1 to 5.
    let mut counts = [0; 5];
    for row in all(db, "SELECT rating,count(*) n FROM coach_reviews WHERE coach_id=? GROUP BY rating", [id])? {
        if let Some(count) = row["rating"].as_i64().and_then(|rating| counts.get_mut(usize::try_from(rating - 1).ok()?)) {
            *count = row["n"].as_i64().unwrap_or(0);
        }
    }
    let mut value = coach_view(&coach);
    value["reviewList"] = all(db, reviews, [id])?.into();
    value["ratingCounts"] = json!(counts);
    value["practice"] = practice(db, id)?;
    value["history"] = history(db, id)?;
    // The WCA ID the coach gave on their profile, linked to their WCA page.
    value["wcaId"] = cell(db, "SELECT json_extract(value,'$.wcaId') id FROM personal_entries WHERE user_id=? AND key='profile'", [id])?;
    Ok(value)
}

/// The time zone, session length, weekly hours, days off and one-day changes of the coach.
fn set_availability(db: &Connection, uid: &str, body: &Value) -> Result<Value> {
    own_coach(db, uid)?;
    let timezone = string(body, "timezone", 1, 64)?;
    if TimeZone::get(timezone).is_err() {
        return fail(422, "Unknown time zone.");
    }
    let minutes = length(&body["sessionMinutes"]).ok_or_else(ApiError::validation)?;
    let list = |key: &str, most: usize| body[key].as_array().filter(|list| list.len() <= most).ok_or_else(ApiError::validation);
    let mut openings = Vec::new();
    for w in list("windows", 200)? {
        let weekday = w["weekday"].as_i64().filter(|day| (0..7).contains(day)).ok_or_else(ApiError::validation)?;
        let (start, end) = minutes_of_day(w).ok_or_else(ApiError::validation)?;
        let (from, until) = (optional_date(w, "from")?, optional_date(w, "until")?);
        if from.zip(until).is_some_and(|(from, until)| from > until) {
            return Err(ApiError::validation());
        }
        let mut opening = json!({"weekday": weekday, "start": start, "end": end});
        for (key, day) in [("from", from), ("until", until)] {
            if let Some(day) = day {
                opening[key] = day.to_string().into();
            }
        }
        openings.push((weekday, start, opening));
    }
    openings.sort_by_key(|opening| (opening.0, opening.1));
    let mut changes = Vec::new();
    for o in body["overrides"].items().iter().take(10_000) {
        let (Some(day), Some((start, end)), Some(open)) = (date(&o["date"]), minutes_of_day(o), o["open"].as_bool()) else { return Err(ApiError::validation()) };
        let day = day.to_string();
        let change = json!({"date": day, "start": start, "end": end, "open": open});
        changes.push((day, start, change));
    }
    changes.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    // The apps send the days gone by too: past what is kept, the oldest go.
    changes.drain(..changes.len().saturating_sub(1000));
    let mut off = Vec::new();
    for day in list("daysOff", 10_000)? {
        off.push(date(day).ok_or_else(ApiError::validation)?.to_string());
    }
    off.sort_unstable();
    off.dedup();
    off.drain(..off.len().saturating_sub(400));
    let openings = Value::list(openings.into_iter().map(|opening| opening.2)).to_string();
    let changes = Value::list(changes.into_iter().map(|change| change.2)).to_string();
    let sql = "UPDATE coaches SET timezone=?,session_minutes=?,windows=?,days_off=?,overrides=? WHERE user_id=?";
    exec(db, sql, params![timezone, minutes, openings, json!(off).to_string(), changes, uid])?;
    Ok(own_view(&own_coach(db, uid)?))
}

/// A player books one of the coach's free slots.
fn book(db: &Connection, state: &AppState, uid: &str, body: &Value) -> Result<Value> {
    if body["cancellationPolicy"] != CANCELLATION_POLICY {
        return fail(422, "Please read and accept the cancellation policy before booking.");
    }
    let id = string(body, "coachId", 1, 64)?;
    let start = body["start"].as_i64().ok_or_else(ApiError::validation)?;
    let note = social::optional(body, "note", 1000)?;
    if id == uid {
        return fail(422, "You cannot book yourself.");
    }
    let coach = active_coach(db, id)?;
    if coach["accepting"] != 1 {
        return fail(409, "This coach is not taking bookings right now.");
    }
    if coach["new_students"] != 1 && !coached(db, id, uid)? {
        return Err(ApiError::new(403, format!("{} is not taking new students right now.", coach["username"].as_str().unwrap_or("This coach"))));
    }
    let at = now();
    let slot = offered(db, &coach, at, HORIZON_DAYS)?.into_iter().find(|slot| slot.0 == start);
    let (starts, ends) = slot.ok_or_else(|| ApiError::new(409, "This slot is no longer available."))?;
    let taken = "SELECT id FROM coach_bookings WHERE (student_id=?1 OR coach_id=?1) AND status='booked' AND starts_at<?3 AND ?2<ends_at";
    if one(db, taken, params![uid, starts, ends])?.is_some() {
        return fail(409, "You already have a session at that time.");
    }
    // One student cannot take all of a coach's hours.
    let upcoming = "SELECT count(*) n FROM coach_bookings WHERE coach_id=? AND student_id=? AND status='booked' AND ends_at>?";
    if count(db, upcoming, params![id, uid, at])? >= MAX_UPCOMING {
        return fail(409, "You already have 3 sessions to come with this coach.");
    }
    let booking = uuid();
    let tx = db.unchecked_transaction()?;
    exec(
        db,
        "INSERT INTO coach_bookings(id,coach_id,student_id,starts_at,ends_at,note,price_cents,created_at,cancellation_policy,cancellation_policy_accepted_at) VALUES(?,?,?,?,?,?,?,?,?,?)",
        params![booking, id, uid, starts, ends, note, coach["price_cents"].as_i64().unwrap_or(0), at, CANCELLATION_POLICY, at],
    )?;
    conversation_between(db, id, uid)?;
    tx.commit()?;
    let row = booking_row(db, &booking, uid)?;
    notify_parties(state, &row);
    Ok(booking_view(&row, uid))
}

/// A message's columns.
const MESSAGE: &str = "id,sender_id,body,created_at,read_at,media_id,media_type,media_size,media_name";

fn message_view(row: &Value) -> Value {
    let media = || json!({"id": row["media_id"], "type": row["media_type"], "size": row["media_size"], "name": row["media_name"]});
    json!({
        "id": row["id"],
        "senderId": row["sender_id"],
        "body": row["body"],
        "createdAt": row["created_at"],
        "readAt": row["read_at"],
        "media": (!row["media_id"].is_null()).then(media),
    })
}

/// A picture or a video attached to a message: its file's name under the media directory, its type, size and original name.
struct Attachment {
    id: String,
    kind: &'static str,
    size: i64,
    name: String,
}

/// Adds a message to the conversation and brings it to the open apps of both parties.
fn post(db: &Connection, state: &AppState, conversation: &Value, user: &Value, text: &str, media: Option<&Attachment>) -> Result<Value> {
    let (at, id) = (now(), &conversation["id"]);
    let tx = db.unchecked_transaction()?;
    exec(
        db,
        "INSERT INTO coach_messages(conversation_id,sender_id,body,created_at,media_id,media_type,media_size,media_name) VALUES(?,?,?,?,?,?,?,?)",
        params![id, user["id"], text, at, media.map(|m| &m.id), media.map(|m| m.kind), media.map(|m| m.size), media.map(|m| &m.name)],
    )?;
    let posted = db.last_insert_rowid();
    exec(db, "UPDATE coach_conversations SET updated_at=? WHERE id=?", params![at, id])?;
    tx.commit()?;
    let posted = message_view(&required(db, &format!("SELECT {MESSAGE} FROM coach_messages WHERE id=?"), [posted], "Unknown message")?);
    let event = message("coaching", json!({"type": "message", "conversation": id, "message": posted, "from": user["username"]}));
    for key in ["coach_id", "student_id"] {
        state.coaching.tell(conversation[key].text(), &event);
    }
    Ok(posted)
}

/// `CUBIX_MEDIA_DIR`, or a `coaching-media` directory beside the database, so the files outlive the container.
fn media_dir() -> PathBuf {
    if let Some(dir) = env::var_os("CUBIX_MEDIA_DIR").filter(|dir| !dir.is_empty()) {
        return dir.into();
    }
    PathBuf::from(env::var_os("CUBIX_DB").unwrap_or_default()).with_file_name("coaching-media")
}

/// `CUBIX_AVATAR_DIR`, or an `avatars` directory beside the database.
fn avatar_dir() -> PathBuf {
    match env::var_os("CUBIX_AVATAR_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => dir.into(),
        None => media_dir().with_file_name("avatars"),
    }
}

/// The type of a picture or a video, read from its first bytes rather than taken from the sender's word.
fn sniff(bytes: &[u8]) -> Option<&'static str> {
    let at = |offset: usize, magic: &[u8]| bytes.get(offset..).is_some_and(|rest| rest.starts_with(magic));
    Some(match () {
        () if at(0, b"\xFF\xD8\xFF") => "image/jpeg",
        () if at(0, b"\x89PNG\r\n\x1a\n") => "image/png",
        () if at(0, b"GIF87a") || at(0, b"GIF89a") => "image/gif",
        () if at(0, b"RIFF") && at(8, b"WEBP") => "image/webp",
        () if at(4, b"ftypavif") => "image/avif",
        () if at(4, b"ftypqt  ") => "video/quicktime",
        // HEIC pictures come in the same box, and most browsers do not show them.
        () if at(4, b"ftyp") && ![&b"heic"[..], b"heix", b"mif1", b"msf1"].iter().any(|kind| at(8, kind)) => "video/mp4",
        () if at(0, b"\x1A\x45\xDF\xA3") => "video/webm",
        () => return None,
    })
}

/// Fails when `size` more bytes would take the sender past their allowance of pictures and videos. The index is named: left
/// to choose, SQLite read every message of the sender, or everyone's pictures.
fn quota(db: &Connection, uid: &str, size: i64) -> Result<()> {
    let sql = "SELECT coalesce(sum(media_size),0) total,coalesce(sum(CASE WHEN created_at>? THEN media_size END),0) day
         FROM coach_messages INDEXED BY idx_coach_messages_sender_media WHERE sender_id=? AND media_id IS NOT NULL";
    let sent = one(db, sql, params![now() - DAY_MS, uid])?.unwrap_or_default();
    if sent["total"].as_i64().unwrap_or(0) + size > MEDIA_QUOTA {
        return fail(413, "Your pictures and videos already take all the space an account has.");
    }
    if sent["day"].as_i64().unwrap_or(0) + size > MEDIA_DAY_QUOTA {
        return fail(413, "You have sent enough pictures and videos for today. Try again tomorrow.");
    }
    Ok(())
}

/// The free space on the disk that holds `path`, in bytes.
fn free_space(path: &Path) -> io::Result<u64> {
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: the structure is plain numbers the call fills in, and the path ends with a zero.
    let disk = unsafe {
        let mut disk: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut disk) != 0 {
            return Err(io::Error::last_os_error());
        }
        disk
    };
    Ok(disk.f_bavail as u64 * disk.f_frsize as u64)
}

/// `POST /api/coaching/conversations/{id}/media`: a picture or a video as the whole body, sent as a message of its own. Its
/// original name may come URI-encoded in `X-File-Name`.
pub async fn upload(state: &'static AppState, mut req: Req, id: String) -> Res {
    let zip = accepts(&req.head.headers, "gzip");
    let name = percent_decode(req.header("x-file-name"));
    let name = String::from_utf8_lossy(&name).trim().chars().filter(|c| !c.is_control()).take(120).collect();
    // Only a party to the conversation leaves a file on the disk, so they are checked before the body is read.
    let authorization = req.header(header::AUTHORIZATION).to_owned();
    let check = state.db.read(move |db| {
        let user = signed_in(db, &authorization)?;
        let conversation = writable(db, &id, user["id"].text())?;
        // The size is known once read; an account already at its allowance is refused before.
        quota(db, user["id"].text(), 1)?;
        Ok((user, conversation))
    });
    let (user, conversation) = match check.await {
        Ok(checked) => checked,
        Err(error) => return error_answer(&error),
    };
    let dir = media_dir();
    match fs::create_dir_all(&dir).and_then(|()| free_space(&dir)) {
        Err(error) => return error_answer(&ApiError::internal(error)),
        Ok(free) if free < MEDIA_FLOOR => return error_answer(&ApiError::new(507, "The server is short of space. Try again later.")),
        Ok(_) => {}
    }
    let mut media = Attachment { id: uuid(), kind: "", size: 0, name };
    let path = dir.join(format!("{}.new", media.id));
    let check = |head: &[u8], size: u64, _: &str| {
        media.kind = sniff(head).ok_or_else(|| ApiError::new(415, "Send a picture (JPEG, PNG, GIF, WebP, AVIF) or a video (MP4, MOV, WebM)."))?;
        if media.kind.starts_with("image/") && size > IMAGE_MAX { fail(413, "Pictures are limited to 10 MB.") } else { Ok(()) }
    };
    match store(&mut req, MEDIA_MAX, &path, check).await {
        Ok((size, _)) => media.size = size as i64,
        Err(refusal) => return refusal,
    }
    let sent = state.db.call(move |db| receive(db, state, &conversation, &user, &media, &dir));
    answer(zip, sent.await.map(Reply::from)).await
}

/// Sends an uploaded file, `{id}.new` in `dir`, as a message. It takes its name here, on the writer as `sweep_media`: a
/// sweep between the upload and its message would remove it.
fn receive(db: &Connection, state: &AppState, conversation: &Value, user: &Value, media: &Attachment, dir: &Path) -> Result<Value> {
    let (uploaded, path) = (dir.join(format!("{}.new", media.id)), dir.join(&media.id));
    // Checked again with its size: uploads made side by side count each other.
    let sent = quota(db, user["id"].text(), media.size)
        .and_then(|()| fs::rename(&uploaded, &path).map_err(ApiError::internal))
        .and_then(|()| post(db, state, conversation, user, "", Some(media)));
    if sent.is_err() {
        let _ = (fs::remove_file(&uploaded), fs::remove_file(&path)); // under one name or the other
    }
    sent
}

/// `GET /api/coaching/media/{id}`: a picture or a video of a conversation, for its two parties only.
pub async fn media(state: &'static AppState, req: &Req, id: &str) -> Result<Res> {
    let unknown = || ApiError::new(404, UNKNOWN_MEDIA);
    // A UUID names the file: nothing else reaches the disk.
    let id = parse_uuid(id).ok_or_else(unknown)?;
    let path = media_dir().join(&id);
    let authorization = req.header(header::AUTHORIZATION).to_owned();
    let kind = state.db.read(move |db| {
        let user = signed_in(db, &authorization)?;
        let sql = "SELECT m.media_type FROM coach_messages m JOIN coach_conversations cv ON cv.id=m.conversation_id
                     WHERE m.media_id=?1 AND (cv.coach_id=?2 OR cv.student_id=?2)";
        required(db, sql, params![id, user["id"]], UNKNOWN_MEDIA)
    });
    let kind = kind.await?;
    let mut res = file(&path, "application/octet-stream").await.map_err(|_| unknown())?;
    if let Some(kind) = kind["media_type"].as_str() {
        set(&mut res, header::CONTENT_TYPE, kind);
    }
    Ok(res)
}

/// `PUT /api/coaching/avatar`: the account's picture as the whole body (the app sends it square and small); `DELETE` takes
/// it away. Answers the new picture's address.
pub async fn set_avatar(state: &'static AppState, mut req: Req) -> Res {
    let zip = accepts(&req.head.headers, "gzip");
    let authorization = req.header(header::AUTHORIZATION).to_owned();
    // Only an account has its picture read.
    let token = authorization.clone();
    if let Err(error) = state.db.read(move |db| signed_in(db, &token)).await {
        return error_answer(&error);
    }
    if req.length().is_some_and(|size| size > AVATAR_MAX as u64) {
        return error_answer(&ApiError::new(413, "Pictures are limited to 2 MB."));
    }
    let bytes = match req.read(AVATAR_MAX).await {
        Ok(bytes) => bytes,
        Err(refusal) => return refusal,
    };
    let picture = (req.method() != "DELETE").then_some(bytes);
    let replaced = state.db.call(move |db| {
        // Its type travels in its name, so serving it needs no lookup.
        let file = match &picture {
            None => None,
            Some(bytes) => {
                let kind = sniff(bytes).and_then(|kind| kind.strip_prefix("image/")).filter(|kind| *kind != "gif");
                let kind = kind.ok_or_else(|| ApiError::new(415, "Use a JPEG, PNG, WebP or AVIF picture."))?;
                Some((format!("{}.{kind}", uuid()), bytes))
            }
        };
        let user = signed_in(db, &authorization)?;
        let dir = avatar_dir();
        if let Some((name, bytes)) = &file {
            fs::create_dir_all(&dir).and_then(|()| fs::write(dir.join(name), bytes)).map_err(ApiError::internal)?;
        }
        let name = Value::from(file.map(|file| file.0));
        exec(db, "UPDATE users SET avatar=? WHERE id=?", params![name, user["id"]])?;
        if let Some(old) = user["avatar"].as_str() {
            forget_avatar(old);
        }
        Ok(json!({"avatar": avatar_url(&name)}))
    });
    answer(zip, replaced.await.map(Reply::from)).await
}

/// Removes an account's picture file.
pub fn forget_avatar(file: &str) {
    if !file.contains(['/', '\\']) {
        let _ = fs::remove_file(avatar_dir().join(file)); // already gone
    }
}

/// `GET /api/avatars/{file}`: a picture of an account, for anyone signed in or not, like its username.
pub async fn avatar(name: &str) -> Result<Res> {
    let kind = name.split_once('.').filter(|(id, _)| parse_uuid(id).is_some()).and_then(|(_, kind)| match kind {
        "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        "avif" => Some("image/avif"),
        _ => None,
    });
    let unknown = || ApiError::new(404, "Unknown picture");
    file(&avatar_dir().join(name), kind.ok_or_else(unknown)?).await.map_err(|_| unknown())
}

/// Where an account's picture is fetched from, or null without one.
pub fn avatar_url(file: &Value) -> Value {
    file.as_str().map(|file| format!("/api/avatars/{file}")).into()
}

/// Removes the files no message refers to any more: their conversation or one of its parties went, or the server stopped
/// during their upload.
pub fn sweep_media(db: &Connection) -> Result<()> {
    sweep(db, &media_dir())
}

fn sweep(db: &Connection, dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let (id, uploading) = name.to_str().map_or(("", false), |name| name.split_once('.').map_or((name, false), |(id, _)| (id, true)));
        if parse_uuid(id).is_none() {
            continue;
        }
        let kept = if uploading {
            let written = entry.metadata().and_then(|file| file.modified()).ok().and_then(|at| at.elapsed().ok());
            written.is_none_or(|age| age.as_millis() < DAY_MS as u128)
        } else {
            one(db, "SELECT 1 FROM coach_messages WHERE media_id=?", [id])?.is_some()
        };
        if !kept {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// Someone the caller coaches or is coached by: who they are, the sessions they had together, the coach's notes (for the
/// coach only) and how they practise.
fn person(db: &Connection, uid: &str, id: &str) -> Result<Value> {
    let unknown = || ApiError::new(404, UNKNOWN_PERSON);
    let sql = "SELECT * FROM coach_conversations WHERE (coach_id=?1 AND student_id=?2) OR (coach_id=?2 AND student_id=?1)";
    let conversation = one(db, sql, [uid, id])?.ok_or_else(unknown)?;
    if !coached(db, conversation["coach_id"].text(), conversation["student_id"].text())? {
        return Err(unknown());
    }
    let user = required(db, "SELECT id,username,avatar,created_at FROM users WHERE id=?", [id], UNKNOWN_PERSON)?;
    let coach = conversation["coach_id"] == uid;
    let sql = format!("{BOOKINGS} WHERE (b.coach_id=?1 AND b.student_id=?2) OR (b.coach_id=?2 AND b.student_id=?1) ORDER BY b.starts_at DESC LIMIT 100");
    let sessions = all(db, &sql, [uid, id])?;
    Ok(json!({
        "id": user["id"],
        "username": user["username"],
        "since": user["created_at"],
        "avatar": avatar_url(&user["avatar"]),
        "role": if coach { "student" } else { "coach" },
        "conversationId": conversation["id"],
        "note": coach.then_some(&conversation["note"]),
        "sessions": Value::list(sessions.iter().map(|row| booking_view(row, uid))),
        "practice": practice(db, id)?,
        "history": history(db, id)?,
    }))
}

/// The text of the instant `days` ago, as solves keep theirs, to compare with.
fn days_ago(days: i64) -> String {
    Timestamp::from_millisecond(now() - days * DAY_MS).map(|at| at.to_string()).unwrap_or_default()
}

/// What the coach follows a student's progress with: their solves per day over the last 53 weeks, their last 50 timer solves
/// per puzzle (oldest first, null for a DNF) with the last Ao12, and the cases they learned.
fn history(db: &Connection, id: &str) -> Result<Value> {
    let days = all(db, "SELECT substr(created_at,1,10) day,count(*) n FROM solves WHERE user_id=? AND created_at>=? GROUP BY day ORDER BY day", [id, &days_ago(371)])?;
    let mut puzzles = json!({});
    // The `+` keeps SQLite off the index by case, where a puzzle rarely solved is looked for among all the others.
    let sql = "SELECT time_ms,penalty FROM solves WHERE user_id=? AND +case_id IS NULL AND solve_mode='standard' AND puzzle_id=? ORDER BY created_at DESC,id DESC LIMIT 50";
    for puzzle in practice::puzzles() {
        let mut recent: Vec<_> = all(db, sql, [id, puzzle])?.iter().map(stats::effective).collect();
        if recent.is_empty() {
            continue;
        }
        let ao12 = recent.get(..12).and_then(stats::average);
        recent.reverse();
        puzzles.set(puzzle.to_owned(), json!({"ao12": ao12, "recent": recent}));
    }
    let learned = all(db, "SELECT case_id FROM learned_cases WHERE user_id=? AND learned=1", [id])?;
    Ok(json!({
        "days": Value::list(days.iter().map(|row| json!([row["day"], row["n"]]))),
        "puzzles": puzzles,
        "learned": Value::list(learned.iter().map(|row| &row["case_id"])),
    }))
}

/// How someone practises, their six most solved puzzles included.
fn practice(db: &Connection, id: &str) -> Result<Value> {
    Ok(practices(db, &[id], 6)?.remove(id).into())
}

/// How each of `ids` practises, in four queries however many they are: their solves, the days they solved on this month, the
/// cases they learned, and their timer solves per puzzle (the `top` most solved) with the best single and the last Ao5. A
/// best time they gave at sign-up stands while no solve beats it.
fn practices(db: &Connection, ids: &[&str], top: usize) -> Result<HashMap<String, Value>> {
    let list = json!(ids).to_string();
    let empty = json!({"solves": 0, "activeDays": 0, "lastAt": null, "learned": 0});
    let mut practices: HashMap<String, Value> = ids.iter().map(|id| ((*id).to_owned(), empty.clone())).collect();
    let mut fill = |rows: Vec<Value>| {
        for row in rows {
            if let Some(practice) = practices.get_mut(row["user_id"].text()) {
                for (key, value) in row.into_object().unwrap_or_default().into_members() {
                    if key != "user_id" {
                        practice.set(key, value);
                    }
                }
            }
        }
    };
    // Each counted apart: together, the days would be looked for in every solve rather than in this month's.
    let totals = "SELECT id user_id,(SELECT count(*) FROM solves WHERE user_id=u.id) solves,
         (SELECT count(DISTINCT substr(created_at,1,10)) FROM solves WHERE user_id=u.id AND created_at>=?2) activeDays,
         (SELECT max(created_at) FROM solves WHERE user_id=u.id) lastAt FROM users u WHERE id IN (SELECT value FROM json_each(?1))";
    fill(all(db, totals, [&list, &days_ago(30)])?);
    let learned = "SELECT user_id,count(*) learned FROM learned_cases WHERE user_id IN (SELECT value FROM json_each(?)) AND learned=1 GROUP BY user_id";
    fill(all(db, learned, [&list])?);
    let mut declared: HashMap<String, HashMap<String, f64>> = HashMap::new();
    for row in all(db, "SELECT user_id,value FROM personal_entries WHERE user_id IN (SELECT value FROM json_each(?)) AND key='profile'", [&list])? {
        declared.insert(row["user_id"].text().to_owned(), journey::bests(&row["value"]));
    }
    // Each puzzle's count and best, with its last five times (latest first), the most solved first. `+case_id` as in `history`.
    let ms = stats::EFFECTIVE_MS_SQL;
    let sql = format!(
        "SELECT user_id,puzzle_id,count(*) solves,min({ms}) best,
         (SELECT json_group_array(e ORDER BY created_at DESC,id DESC) FROM (SELECT {ms} e,created_at,id FROM solves r
           WHERE r.user_id=s.user_id AND r.puzzle_id=s.puzzle_id AND +r.case_id IS NULL AND r.solve_mode='standard' ORDER BY r.created_at DESC,r.id DESC LIMIT 5)) last
         FROM solves s WHERE user_id IN (SELECT value FROM json_each(?)) AND +case_id IS NULL AND solve_mode='standard'
         GROUP BY user_id,puzzle_id ORDER BY user_id,solves DESC,puzzle_id DESC"
    );
    let rows = all(db, &sql, [&list])?;
    for id in ids {
        let mut declared = declared.remove(*id).unwrap_or_default();
        let mut puzzles = Vec::new();
        for row in rows.iter().filter(|row| row["user_id"] == *id).take(top).filter(|row| practice::is_puzzle(row["puzzle_id"].text())) {
            let times: Vec<_> = parsed(&row["last"]).items().iter().map(Value::as_f64).collect();
            let best = [row["best"].as_f64(), declared.remove(row["puzzle_id"].text())].into_iter().flatten().reduce(f64::min);
            let ao5 = if times.len() == 5 { stats::average(&times) } else { None };
            puzzles.push(json!({"puzzle": row["puzzle_id"], "solves": row["solves"], "best": best, "ao5": ao5}));
        }
        // Puzzles known from sign-up but never timed here still show their best.
        let mut declared: Vec<_> = declared.into_iter().collect();
        declared.sort_by(|a, b| a.0.cmp(&b.0));
        let untimed = declared.into_iter().map(|(puzzle, best)| json!({"puzzle": puzzle, "solves": 0, "best": best, "ao5": null}));
        puzzles.extend(untimed.take(top - puzzles.len()));
        if let Some(practice) = practices.get_mut(*id) {
            practice["puzzles"] = puzzles.into();
        }
    }
    Ok(practices)
}

/// Whether the student has a session with the coach, past or to come, that was not cancelled: coaches closed to new students
/// still take theirs. A booking cancelled at once must not open messages, uploads and the student's practice for good.
fn coached(db: &Connection, coach: &str, student: &str) -> Result<bool> {
    Ok(one(db, "SELECT 1 FROM coach_bookings WHERE coach_id=? AND student_id=? AND status='booked' LIMIT 1", [coach, student])?.is_some())
}

/// A conversation the account may write in: only once its student booked the coach.
fn writable(db: &Connection, id: &str, uid: &str) -> Result<Value> {
    let conversation = conversation_row(db, id, uid)?;
    if !coached(db, conversation["coach_id"].text(), conversation["student_id"].text())? {
        return fail(403, "Messages open once a session is booked.");
    }
    Ok(conversation)
}

/// Fails when another session of the coach or of the student overlaps `start..end`.
fn clash(db: &Connection, booking: &Value, start: i64, end: i64) -> Result<()> {
    let sql = "SELECT coach_id FROM coach_bookings WHERE id!=?1 AND status='booked' AND starts_at<?4 AND ?3<ends_at AND (coach_id IN (?2,?5) OR student_id IN (?2,?5))";
    match one(db, sql, params![booking["id"], booking["coach_id"], start, end, booking["student_id"]])? {
        Some(_) => fail(409, "Another session already takes that time."),
        None => Ok(()),
    }
}

/// What a coach plans with: the coming weeks (sessions, hours, expected income, free slots), the next sessions and every
/// student.
fn dashboard(db: &Connection, uid: &str) -> Result<Value> {
    const WEEK: i64 = 7 * DAY_MS;
    let (coach, at) = (own_coach(db, uid)?, now());
    let booked = all(db, &format!("{BOOKINGS} WHERE b.coach_id=?1 AND b.status='booked' AND b.ends_at>?2 ORDER BY b.starts_at"), params![uid, at])?;
    let open = offered(db, &coach, at, HORIZON_DAYS)?;
    let weeks = (0..4).map(|week| {
        let (from, to) = (at + week * WEEK, at + (week + 1) * WEEK);
        let (mut sessions, mut minutes, mut income) = (0, 0, 0);
        for row in &booked {
            let number = |key: &str| row[key].as_i64().unwrap_or(0);
            let starts = number("starts_at");
            if (from..to).contains(&starts) {
                sessions += 1;
                minutes += (number("ends_at") - starts) / MINUTE;
                income += number("price_cents");
            }
        }
        let slots = open.iter().filter(|slot| (from..to).contains(&slot.0)).count();
        json!({"from": from, "to": to, "sessions": sessions, "minutes": minutes, "incomeCents": income, "openSlots": slots})
    });
    let mut students = all(
        db,
        "SELECT u.id,u.username,u.avatar,cv.id conversationId,cv.note,
          (SELECT count(*) FROM coach_bookings b WHERE b.coach_id=?1 AND b.student_id=u.id AND b.status='booked' AND b.ends_at<=?2) done,
          (SELECT count(*) FROM coach_bookings b WHERE b.coach_id=?1 AND b.student_id=u.id AND b.status='booked' AND b.ends_at>?2) upcoming,
          (SELECT min(starts_at) FROM coach_bookings b WHERE b.coach_id=?1 AND b.student_id=u.id AND b.status='booked' AND b.ends_at>?2) nextAt,
          (SELECT max(starts_at) FROM coach_bookings b WHERE b.coach_id=?1 AND b.student_id=u.id AND b.status='booked' AND b.ends_at<=?2) lastAt,
          (SELECT avg(rating) FROM coach_reviews r WHERE r.coach_id=?1 AND r.student_id=u.id) rating,
          (SELECT count(*) FROM coach_messages m WHERE m.conversation_id=cv.id AND m.sender_id!=?1 AND m.read_at IS NULL) unread
         FROM coach_conversations cv JOIN users u ON u.id=cv.student_id WHERE cv.coach_id=?1
         ORDER BY nextAt IS NULL, nextAt, cv.updated_at DESC",
        params![uid, at],
    )?;
    for student in &mut students {
        student["avatar"] = avatar_url(&student["avatar"]);
    }
    Ok(json!({
        "coach": own_view(&coach),
        "weeks": Value::list(weeks),
        "openSlots": open.len(),
        "upcoming": Value::list(booked.iter().take(30).map(|row| booking_view(row, uid))),
        "students": students,
    }))
}

/// The administration's view (`/api/admin/coaching`): every application, latest first, and every coach.
pub fn admin_overview(db: &Connection) -> Result<Value> {
    let applications = "SELECT a.*,u.username FROM coach_applications a JOIN users u ON u.id=a.user_id
         ORDER BY a.status!='pending', a.created_at DESC LIMIT 300";
    let applications = all(db, applications, [])?;
    let upcoming = all(db, "SELECT coach_id,count(*) n FROM coach_bookings WHERE status='booked' AND ends_at>? GROUP BY coach_id", [now()])?;
    let coaches = all(db, &format!("{COACHES} ORDER BY c.active DESC, u.username"), [now()])?;
    Ok(json!({
        "applications": Value::list(applications.iter().map(application_view)),
        "coaches": Value::list(coaches.iter().map(|coach| {
            let mut value = coach_view(coach);
            value["upcoming"] = upcoming.iter().find(|row| row["coach_id"] == coach["user_id"]).map_or(Value::Int(0), |row| row["n"].clone());
            value
        })),
        "pending": applications.iter().filter(|row| row["status"] == "pending").count(),
    }))
}

/// Approves (making the account a coach) or rejects a pending application.
pub fn decide(db: &Connection, id: i64, approve: bool) -> Result<Value> {
    let tx = db.unchecked_transaction()?;
    let application = required(db, "SELECT * FROM coach_applications WHERE id=?", [id], "Unknown application")?;
    if application["status"] != "pending" {
        return fail(409, "This application was already answered.");
    }
    exec(db, "UPDATE coach_applications SET status=?,decided_at=? WHERE id=?", params![if approve { "approved" } else { "rejected" }, now(), id])?;
    let user = &application["user_id"];
    if approve {
        enable(db, user.text(), application["events"].as_str().unwrap_or("[]"))?;
    }
    tx.commit()?;
    Ok(json!({"ok": true, "userId": user}))
}

fn enable(db: &Connection, user: &str, events: &str) -> Result<()> {
    let sql = "INSERT INTO coaches(user_id,events,created_at) VALUES(?,?,?) ON CONFLICT(user_id) DO UPDATE SET active=1";
    exec(db, sql, params![user, events, now()])?;
    Ok(())
}

/// Turns an account into a coach (or back), without an application.
pub fn set_active(db: &Connection, user: &str, active: bool) -> Result<Value> {
    required(db, "SELECT id FROM users WHERE id=?", [user], "Unknown account")?;
    if active {
        enable(db, user, "[]")?;
    } else {
        exec(db, "UPDATE coaches SET active=0 WHERE user_id=?", [user])?;
    }
    Ok(json!({"ok": true}))
}

/// Someone in a session's call, on the socket they joined from.
struct Member {
    user: String,
    name: String,
    socket: String,
    tx: Outbox,
}

impl Member {
    fn hear(&self, value: Value) {
        // Its socket gone, a message is lost with it.
        let _ = self.tx.send(message("coaching", value));
    }
}

struct Call {
    members: Vec<Member>,
    /// The two accounts of the session, so whoever waits hears when the other one opens or closes the app.
    parties: [String; 2],
}

/// The open apps of each account, and the calls under way.
#[derive(Default)]
pub struct Rooms(Mutex<Open>);

#[derive(Default)]
struct Open {
    /// Every open socket of each account.
    sockets: HashMap<String, HashMap<String, Outbox>>,
    /// The calls under way, by session.
    calls: HashMap<String, Call>,
}

impl Open {
    fn tell(&self, user: &str, message: &Message) {
        for tx in self.sockets.get(user).into_iter().flat_map(HashMap::values) {
            let _ = tx.send(message.clone());
        }
    }

    fn notify(&self, user: &str, value: Value) {
        self.tell(user, &message("coaching", value));
    }

    /// Takes a socket out of a call; the one left in hears why: "left" (on purpose) or "lost" (the app went away).
    fn leave(&mut self, booking: &str, socket: &str, reason: &str) {
        let Some(call) = self.calls.get_mut(booking) else { return };
        let Some(i) = call.members.iter().position(|member| member.socket == socket) else { return };
        let gone = call.members.remove(i);
        for member in &self.calls[booking].members {
            member.hear(json!({"type": "peer", "booking": booking, "present": false, "reason": reason}));
            self.notify(&member.user, json!({"type": "presence", "booking": booking, "user": gone.user, "inCall": false}));
        }
        if self.calls[booking].members.is_empty() {
            self.calls.remove(booking);
        }
    }

    /// Tells whoever waits in a call for `user` that their app opened or closed; an app that opens hears who waits.
    fn online(&self, user: &str, online: bool) {
        for (booking, call) in &self.calls {
            if !call.parties.iter().any(|party| party == user) || call.members.iter().any(|member| member.user == user) {
                continue;
            }
            for member in &call.members {
                member.hear(json!({"type": "online", "booking": booking, "online": online}));
                if online {
                    self.notify(user, json!({"type": "presence", "booking": booking, "user": member.name, "inCall": true}));
                }
            }
        }
    }
}

impl Rooms {
    fn lock(&self) -> MutexGuard<'_, Open> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the account has the app open somewhere.
    pub fn open(&self, user: &str) -> bool {
        self.lock().sockets.contains_key(user)
    }

    /// Sends a message, written once, to every open app of the account.
    pub fn tell(&self, user: &str, message: &Message) {
        self.lock().tell(user, message);
    }

    pub fn add(&self, user: &str, socket: &str, tx: Outbox) {
        let mut open = self.lock();
        let known = open.sockets.contains_key(user);
        open.sockets.entry(user.into()).or_default().insert(socket.into(), tx);
        if !known {
            open.online(user, true);
        }
    }

    pub fn remove(&self, user: &str, socket: &str) {
        let mut open = self.lock();
        let calls = open.calls.iter().filter(|(_, call)| call.members.iter().any(|member| member.socket == socket));
        let calls: Vec<String> = calls.map(|(booking, _)| booking.clone()).collect();
        for booking in calls {
            open.leave(&booking, socket, "lost");
        }
        let Some(sockets) = open.sockets.get_mut(user) else { return };
        sockets.remove(socket);
        if sockets.is_empty() {
            open.sockets.remove(user);
            open.online(user, false);
        }
    }

    /// Enters a session's call. The same account joining from another app takes its place there; whoever is already in learns
    /// that the other party arrived, and the newcomer whether someone waits, or else whether the other party (`other`) has
    /// the app open at all.
    fn join(&self, booking: &str, client: &Client, name: &str, other: &str) {
        let mut open = self.lock();
        let member = Member { user: client.uid().into(), name: name.into(), socket: client.id.clone(), tx: client.tx.clone() };
        let call = open.calls.entry(booking.into()).or_insert_with(|| Call { members: Vec::new(), parties: Default::default() });
        call.parties = [member.user.clone(), other.into()];
        for replaced in call.members.extract_if(.., |known| known.user == member.user).filter(|known| known.socket != member.socket) {
            replaced.hear(json!({"type": "ended", "booking": booking, "reason": "elsewhere"}));
        }
        for waiting in &call.members {
            waiting.hear(json!({"type": "peer", "booking": booking, "present": true}));
        }
        let peer = !call.members.is_empty();
        call.members.push(member);
        client.send("coaching", json!({"type": "joined", "booking": booking, "peer": peer, "online": open.sockets.contains_key(other)}));
        // The other party's apps hear that someone waits in the call, so they can offer to join.
        open.notify(other, json!({"type": "presence", "booking": booking, "user": name, "inCall": true}));
    }

    /// Passes an offer, answer or ICE candidate to the other party of the call.
    fn relay(&self, booking: &str, socket: &str, data: &Value) {
        let open = self.lock();
        let Some(call) = open.calls.get(booking) else { return };
        let Some(from) = call.members.iter().find(|member| member.socket == socket) else { return };
        for member in call.members.iter().filter(|member| member.user != from.user) {
            member.hear(json!({"type": "signal", "booking": booking, "data": data}));
        }
    }
}

/// Whether the account may be in the session's call now: one of its two parties, the session not cancelled, from a quarter
/// of an hour before it until half an hour after. Returns the other party.
fn callable(db: &Connection, booking: &str, uid: &str) -> Result<String> {
    let sql = "SELECT coach_id,student_id,starts_at,ends_at,status FROM coach_bookings WHERE id=?1 AND (coach_id=?2 OR student_id=?2)";
    let row = required(db, sql, [booking, uid], UNKNOWN_BOOKING)?;
    if row["status"] != "booked" {
        return fail(409, "This session was cancelled.");
    }
    let at = now();
    if at < row["starts_at"].as_i64().unwrap_or(0) - EARLY {
        return fail(409, "The call opens 15 minutes before the session.");
    }
    if at > row["ends_at"].as_i64().unwrap_or(0) + LATE {
        return fail(409, "This session is over.");
    }
    Ok(row[if row["coach_id"] == uid { "student_id" } else { "coach_id" }].text().to_owned())
}

/// The calls of an account's sessions: joining, leaving, and the offers, answers and ICE candidates relayed to the other
/// party.
pub async fn received(client: &Client, body: &Value) {
    let (state, kind) = (client.state, body["type"].text());
    let Ok(booking) = string(body, "booking", 1, 64) else { return };
    let ended = |reason: &str| client.send("coaching", json!({"type": "ended", "booking": booking, "reason": reason}));
    let Some(user) = &client.user else {
        if kind == "join" {
            ended("Please sign in again.");
        }
        return;
    };
    match kind {
        "join" => {
            let (id, uid) = (booking.to_owned(), client.uid().to_owned());
            match state.db.read(move |db| callable(db, &id, &uid)).await {
                Err(error) => ended(&error.message),
                Ok(other) => state.coaching.join(booking, client, user["username"].text(), &other),
            }
        }
        "leave" => state.coaching.lock().leave(booking, &client.id, "left"),
        "signal" if body["data"].as_object().is_some() => state.coaching.relay(booking, &client.id, &body["data"]),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::memory;

    /// A coach `c` open every hour of the week, and a student `s`.
    fn coached_db() -> Connection {
        let db = memory();
        let week = Value::list((0..7).map(|day| json!({"weekday": day, "start": 0, "end": 1440})));
        db.execute_batch("INSERT INTO users(id,username) VALUES('c','coach'),('s','student')").unwrap();
        exec(&db, "INSERT INTO coaches(user_id,windows,created_at) VALUES('c',?,0)", [week.to_string()]).unwrap();
        db
    }

    fn status<T>(result: Result<T>) -> u16 {
        result.err().map_or(200, |error| error.status)
    }

    /// A booking cancelled at once opens neither the conversation nor the student's practice; one kept does.
    #[test]
    fn a_cancelled_booking_grants_nothing() {
        let db = coached_db();
        let start = now() + 2 * DAY_MS;
        exec(&db, "INSERT INTO coach_conversations(id,coach_id,student_id,updated_at) VALUES(1,'c','s',0)", []).unwrap();
        let sql = "INSERT INTO coach_bookings(id,coach_id,student_id,starts_at,ends_at,status,created_at) VALUES('b','c','s',?,?,'cancelled',0)";
        exec(&db, sql, [start, start + 60 * MINUTE]).unwrap();
        let grants = || (["c", "s"].map(|uid| status(writable(&db, "1", uid))), status(person(&db, "c", "s")));
        assert_eq!(grants(), ([403, 403], 404));
        exec(&db, "UPDATE coach_bookings SET status='booked'", []).unwrap();
        assert_eq!(grants(), ([200, 200], 200));
    }

    /// A student holds at most three sessions to come with one coach.
    #[test]
    fn bookings_to_come_per_coach_are_capped() {
        let (db, state) = (coached_db(), AppState::test());
        let slots = free_slots(&coach_row(&db, "c").unwrap().unwrap(), &[], now(), 7);
        let book = |start: i64| book(&db, state, "s", &json!({"cancellationPolicy": CANCELLATION_POLICY, "coachId": "c", "start": start}));
        assert_eq!([0, 2, 4, 6].map(|i| status(book(slots[i].0))), [200, 200, 200, 409]);
    }

    #[test]
    fn cancellation_closes_exactly_twenty_four_hours_before_the_start() {
        let at = 1_800_000_000_000;
        assert!(cancellable(at + DAY_MS + 1, at));
        assert!([DAY_MS, DAY_MS - 1, 0, -1].iter().all(|early| !cancellable(at + early, at)));
    }

    fn coach(windows: &str, off: &str, zone: &str) -> Value {
        json!({"timezone": zone, "session_minutes": 60, "windows": windows, "days_off": off, "overrides": "[]"})
    }

    fn ms(text: &str) -> i64 {
        text.parse::<Timestamp>().unwrap().as_millisecond()
    }

    fn starts(slots: Vec<Slot>) -> Vec<String> {
        slots.iter().map(|slot| Timestamp::from_millisecond(slot.0).unwrap().to_string()).collect()
    }

    #[test]
    fn slots_follow_the_coach_clock() {
        // Monday 2026-10-05 08:00 UTC; Paris is UTC+2 until 25 October, then UTC+1.
        let coach = coach(r#"[{"weekday":0,"start":1080,"end":1200}]"#, "[]", "Europe/Paris");
        let slots = free_slots(&coach, &[], ms("2026-10-05T08:00:00Z"), 28);
        assert_eq!(slots[0], (ms("2026-10-05T16:00:00Z"), ms("2026-10-05T17:00:00Z")));
        assert_eq!(slots[1].0, ms("2026-10-05T17:00:00Z"));
        // After the change the same 18:00 is an hour later in UTC.
        assert!(slots.len() == 8 && slots.contains(&(ms("2026-10-26T17:00:00Z"), ms("2026-10-26T18:00:00Z"))));
    }

    #[test]
    fn notice_days_off_and_bookings_remove_slots() {
        let coach = coach(r#"[{"weekday":0,"start":1080,"end":1260}]"#, r#"["2026-10-12"]"#, "Europe/Paris");
        let busy = [(ms("2026-10-19T17:00:00Z"), ms("2026-10-19T18:00:00Z"))];
        // 5 Oct: 18:00 and 19:00 Paris are within the hour of notice; 20:00 stays. 12 Oct is off. 19 Oct loses 19:00.
        let slots = starts(free_slots(&coach, &busy, ms("2026-10-05T16:30:00Z"), 21));
        assert_eq!(slots, ["2026-10-05T18:00:00Z", "2026-10-19T16:00:00Z", "2026-10-19T18:00:00Z"]);
    }

    #[test]
    fn rules_in_force_extra_hours_and_hours_taken_back() {
        // Mondays 18:00–21:00 from 12 October until 26 October only; Tuesday 6 October gets 10:00–12:00 once; on Monday 19
        // October 19:00–20:00 is taken back; extra hours overlapping the rule do not double the slots.
        let mut coach = coach(r#"[{"weekday":0,"start":1080,"end":1260,"from":"2026-10-12","until":"2026-10-26"}]"#, "[]", "UTC");
        coach["overrides"] = r#"[{"date":"2026-10-06","start":600,"end":720,"open":true},{"date":"2026-10-19","start":1140,"end":1200,"open":false},{"date":"2026-10-12","start":1020,"end":1140,"open":true}]"#.into();
        let slots: Vec<String> = starts(free_slots(&coach, &[], ms("2026-10-05T00:00:00Z"), 35)).iter().map(|at| at[5..13].to_owned()).collect();
        assert_eq!(slots, ["10-06T10", "10-06T11", "10-12T17", "10-12T18", "10-12T19", "10-12T20", "10-19T18", "10-19T20", "10-26T18", "10-26T19", "10-26T20"]);
    }

    /// The hours a coach enters are kept sorted, their dates written one way; what makes no sense is refused.
    #[test]
    fn hours_are_checked_and_sorted() {
        let db = coached_db();
        let body = json!({"timezone": "europe/PARIS", "sessionMinutes": 45, "daysOff": ["2026-12-25", "20261224", "2026-12-25"],
            "windows": [{"weekday": 4, "start": 600, "end": 720}, {"weekday": 0, "start": 900, "end": 960, "from": "2026-10-05T10:30"}, {"weekday": 0, "start": 480, "end": 540}],
            "overrides": [{"date": "2026-10-19", "start": 600, "end": 660, "open": true}, {"date": "2026-10-06", "start": 600, "end": 660, "open": false}]});
        let kept = set_availability(&db, "c", &body).unwrap();
        assert_eq!(kept["windows"].to_string(), r#"[{"end":540,"start":480,"weekday":0},{"end":960,"from":"2026-10-05","start":900,"weekday":0},{"end":720,"start":600,"weekday":4}]"#);
        assert_eq!((kept["daysOff"].to_string(), kept["overrides"][0]["date"].text()), (r#"["2026-12-24","2026-12-25"]"#.into(), "2026-10-06"));
        for (key, bad) in [
            ("timezone", json!("Mars/Olympus")),
            ("sessionMinutes", json!(50)),
            ("daysOff", json!(["2026-02-29"])),
            ("windows", json!([{"weekday": 7, "start": 0, "end": 60}])),
            ("windows", json!([{"weekday": 1, "start": 10, "end": 60}])),
            ("windows", json!([{"weekday": 1, "start": 0, "end": 60, "from": "2026-10-06", "until": "2026-10-05"}])),
            ("overrides", json!([{"date": "2026-10-06", "start": 0, "end": 60}])),
        ] {
            let mut body = body.clone();
            body[key] = bad;
            assert_eq!(status(set_availability(&db, "c", &body)), 422, "{key}");
        }
        // Years of days gone by, which the apps send too: the latest are kept.
        let mut body = body.clone();
        body["daysOff"] = Value::list((0..500).map(|i| Value::from(format!("20{:02}-{:02}-{:02}", 10 + i / 336, i / 28 % 12 + 1, i % 28 + 1))));
        let kept = set_availability(&db, "c", &body).unwrap();
        assert_eq!((kept["daysOff"].items().len(), kept["daysOff"][399].text()), (400, "2011-06-24"));
    }

    #[test]
    fn files_are_known_by_their_first_bytes() {
        let kinds: [(&[u8], Option<&str>); 6] = [
            (b"\xFF\xD8\xFF\xE0", Some("image/jpeg")),
            (b"RIFF\0\0\0\0WEBPVP8 ", Some("image/webp")),
            (b"\0\0\0\x20ftypisom", Some("video/mp4")),
            (b"\0\0\0\x20ftypheic", None),
            (b"<svg>", None),
            (b"", None),
        ];
        assert!(kinds.iter().all(|(bytes, kind)| sniff(bytes) == *kind));
        assert!(free_space(&env::temp_dir()).unwrap() > 0);
    }

    /// The hour a coach spends learning from another one is not offered to their own students.
    #[test]
    fn a_coach_is_not_booked_during_their_own_lesson() {
        let (db, state) = (coached_db(), AppState::test());
        db.execute_batch("INSERT INTO users(id,username) VALUES('d','other'); INSERT INTO coaches(user_id,windows,created_at) SELECT 'd',windows,0 FROM coaches").unwrap();
        let start = free_slots(&coach_row(&db, "c").unwrap().unwrap(), &[], now(), 7)[5].0;
        let book = |uid: &str, coach: &str| book(&db, state, uid, &json!({"cancellationPolicy": CANCELLATION_POLICY, "coachId": coach, "start": start}));
        assert_eq!((status(book("c", "d")), status(book("s", "c"))), (200, 409));
        exec(&db, "UPDATE coach_bookings SET status='cancelled'", []).unwrap();
        assert_eq!(status(book("s", "c")), 200);
    }

    /// An offer moves a session to come, never one that took place.
    #[test]
    fn an_offer_ends_with_its_session() {
        let (db, state) = (coached_db(), AppState::test());
        let sql = "INSERT INTO coach_bookings(id,coach_id,student_id,starts_at,ends_at,created_at,proposed_start,proposed_end) VALUES('b','c','s',?1,?1+3600000,0,?2,?2+3600000)";
        let (at, later) = (now(), now() + 3 * DAY_MS);
        exec(&db, sql, [at - DAY_MS, later]).unwrap();
        let answer = |accept: bool| route(&db, state, "POST", &["bookings", "b", "answer"], &HashMap::new(), &json!({"accept": accept}), &json!({"id": "s"}));
        assert_eq!(status(answer(true)), 409);
        exec(&db, "UPDATE coach_bookings SET starts_at=?1,ends_at=?1+3600000", [at + DAY_MS]).unwrap();
        let moved = answer(true).unwrap();
        assert!(moved["startsAt"] == later && moved["endsAt"] == later + 60 * MINUTE && moved["proposal"].is_null());
        // Turned down, even too late, it only goes.
        exec(&db, "UPDATE coach_bookings SET starts_at=0,ends_at=1,proposed_start=2,proposed_end=3", []).unwrap();
        let kept = answer(false).unwrap();
        assert!(kept["startsAt"] == 0 && kept["proposal"].is_null());
    }

    /// An account deleted between an upload and its message leaves the picture alone; what nothing refers to goes.
    #[test]
    fn a_sweep_spares_the_uploads_under_way() {
        let (db, state, dir) = (coached_db(), AppState::test(), crate::db::tests::TempDir::new());
        exec(&db, "INSERT INTO coach_conversations(id,coach_id,student_id,updated_at) VALUES(1,'c','s',0)", []).unwrap();
        let conversation = json!({"id": 1, "coach_id": "c", "student_id": "s"});
        let media = |size: i64| Attachment { id: uuid(), kind: "image/png", size, name: String::new() };
        let (sent, forgotten, refused, stopped) = (media(3), media(3), media(MEDIA_QUOTA), media(3));
        let uploading = |media: &Attachment| dir.file(&format!("{}.new", media.id));
        for path in [uploading(&sent), dir.file(&forgotten.id), uploading(&refused), uploading(&stopped)] {
            fs::write(path, "png").unwrap();
        }
        let old = std::time::SystemTime::now() - std::time::Duration::from_millis(2 * DAY_MS as u64);
        fs::File::options().write(true).open(uploading(&stopped)).unwrap().set_modified(old).unwrap();
        sweep(&db, &dir.0).unwrap();
        assert!(uploading(&sent).exists() && !dir.file(&forgotten.id).exists() && !uploading(&stopped).exists());
        let receive = |media: &Attachment| status(receive(&db, state, &conversation, &json!({"id": "s", "username": "student"}), media, &dir.0));
        assert_eq!((receive(&sent), receive(&refused)), (200, 413));
        sweep(&db, &dir.0).unwrap();
        let left: Vec<_> = fs::read_dir(&dir.0).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(left, [sent.id]);
    }

    /// The coaches' list reads every coach's practice at once: what each one alone would show.
    #[test]
    fn practices_read_together() {
        let db = coached_db();
        db.execute_batch(
            r#"INSERT INTO solves(user_id,puzzle_id,time_ms,penalty,created_at) VALUES
            ('c','333',9000,'none','2026-01-01T00:00:01.000Z'),('c','333',8000,'none','2026-01-01T00:00:02.000Z'),
            ('c','333',10000,'+2','2026-01-01T00:00:03.000Z'),('c','333',11000,'dnf','2026-01-01T00:00:04.000Z'),
            ('c','333',7000,'none','2026-01-01T00:00:05.000Z'),('c','333',9500,'none','2026-01-01T00:00:06.000Z'),
            ('c','222',3000,'none','2026-01-01T00:00:07.000Z');
            INSERT INTO personal_entries(user_id,key,value) VALUES('s','profile','{"bests":{"444":40000}}');"#,
        )
        .unwrap();
        let both = practices(&db, &["c", "s"], 1).unwrap();
        // The most solved puzzle, its best single and the Ao5 of its last five (9500, 7000, DNF, 12000, 8000).
        let coach = &both["c"];
        assert!(coach["solves"] == 7 && coach["lastAt"] == "2026-01-01T00:00:07.000Z" && coach["puzzles"].items().len() == 1);
        assert_eq!(coach["puzzles"][0].to_string(), format!(r#"{{"ao5":{},"best":7000,"puzzle":"333","solves":6}}"#, 29500. / 3.));
        assert_eq!(both["s"].to_string(), r#"{"activeDays":0,"lastAt":null,"learned":0,"puzzles":[{"ao5":null,"best":40000,"puzzle":"444","solves":0}],"solves":0}"#);
        for id in ["c", "s"] {
            assert_eq!(practices(&db, &[id], 1).unwrap()[id], both[id]);
        }
    }

    /// Two parties of a session: who waits, who arrives, and what passes between them.
    #[tokio::test]
    async fn a_call_joins_its_two_parties() {
        let dir = crate::db::tests::TempDir::new();
        let state = AppState::test_with(&dir, |_| ());
        let at = now();
        let start = move |db: &Connection| {
            db.execute_batch("INSERT INTO users(id,username) VALUES('c','coach'),('s','student'),('x','other')")?;
            exec(db, "INSERT INTO coach_bookings(id,coach_id,student_id,starts_at,ends_at,created_at) VALUES('b','c','s',?,?,0)", [at + MINUTE, at + 61 * MINUTE])
        };
        state.db.call(start).await.unwrap();
        let app = |id: &str, name: &str| {
            let (mut client, rx) = Client::new(state);
            client.user = Some(json!({"id": id, "username": name}));
            state.coaching.add(id, &client.id, client.tx.clone());
            (client, rx)
        };
        let heard = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Message>| {
            let mut types = Vec::new();
            while let Ok(Message::Text(text)) = rx.try_recv() {
                types.push(parse(&text).unwrap()["type"].text().to_owned());
            }
            types.join(" ")
        };
        let join = json!({"type": "join", "booking": "b"});
        let (coach, mut to_coach) = app("c", "coach");
        received(&coach, &join).await;
        assert_eq!(heard(&mut to_coach), "joined");
        // The student opens the app: the coach waits, and hears them come.
        let (student, mut to_student) = app("s", "student");
        assert_eq!((heard(&mut to_coach), heard(&mut to_student)), ("online".into(), "presence".into()));
        received(&student, &join).await;
        received(&student, &json!({"type": "signal", "booking": "b", "data": {"sdp": "…"}})).await;
        assert_eq!((heard(&mut to_coach), heard(&mut to_student)), ("peer presence signal".into(), "joined".into()));
        // From another app, the coach's first one is let go.
        let (other, mut to_other) = app("c", "coach");
        received(&other, &join).await;
        assert_eq!((heard(&mut to_coach), heard(&mut to_other)), ("ended".into(), "joined".into()));
        drop(student);
        assert_eq!(heard(&mut to_other), "peer presence online");
        // Nobody else joins.
        let (stranger, mut to_stranger) = app("x", "other");
        received(&stranger, &join).await;
        assert_eq!(heard(&mut to_stranger), "ended");
    }
}
