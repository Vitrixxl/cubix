//! The community: friends (a request, then a friendship once accepted), conversations between two friends or within a group,
//! and groups, which their owner and admins run. Groups also hold tournaments, and any conversation battles (tournament.rs):
//! each shows in its conversation as a card, a message that carries it.
//!
//! The HTTP routes live under /api/social. What changes reaches the open apps of the accounts concerned on their socket
//! (live.rs), as `{"channel": "social", "type": …}` events.

use crate::{
    AppState,
    accounts::{DAY_MS, count, now},
    api::string,
    coaching::avatar_url,
    db::{all, exec, one, required},
    error::{ApiError, Result, fail},
    live::message,
    tournament,
    value::{Value, json},
};
use rusqlite::{Connection, Params, params};
use std::collections::HashMap;

const UNKNOWN_USER: &str = "Unknown player";
const UNKNOWN_GROUP: &str = "Unknown group";
const UNKNOWN_CONVERSATION: &str = "Unknown conversation";
/// Messages a page of a conversation holds.
const PAGE: i64 = 100;
/// A request or an invitation turned down (or taken back) is not made again for a week, so nobody is asked over and over.
const DECLINE_MS: i64 = 7 * DAY_MS;
/// The groups an account may own: plenty for clubs, not a flood of them.
const MAX_GROUPS: i64 = 20;

/// A message (or a battle's card) within its sender's allowance of 30 a minute.
pub fn message_allowed(state: &AppState, uid: &str) -> Result<()> {
    if state.allowances.allow(format!("messages:{uid}"), 30., 60.) { Ok(()) } else { fail(429, "You are sending messages too quickly. Wait a moment.") }
}

/// Remembers that `user` was asked by `asker` (a friend request, else "") or to join `group` (else 0) and that it ended
/// unanswered.
fn decline(db: &Connection, user: &str, asker: &str, group: i64) -> Result<()> {
    exec(db, "INSERT OR REPLACE INTO social_declines(user_id,asker_id,group_id,at) VALUES(?,?,?,?)", params![user, asker, group, now()])?;
    Ok(())
}

/// Whether `user` turned down `asker`'s request, or an invitation to `group`, within the week.
fn declined(db: &Connection, user: &str, asker: &str, group: i64) -> Result<bool> {
    let sql = "SELECT 1 FROM social_declines WHERE user_id=? AND asker_id=? AND group_id=? AND at>=?";
    Ok(one(db, sql, params![user, asker, group, now() - DECLINE_MS])?.is_some())
}

/// Forgets declines older than the week (hourly, with the request log).
pub fn prune(db: &Connection) -> Result<()> {
    exec(db, "DELETE FROM social_declines WHERE at<?", [now() - DECLINE_MS])?;
    Ok(())
}

/// Tells every open app of these accounts. What the event changes for each of them travels with it, so that their apps need
/// not ask for it again: the community (`me`, as `GET /api/social/me`) or the competition (`competition`, as
/// `GET /api/competition`). If it cannot be read, the event goes without it and the app asks.
pub fn notify(db: &Connection, state: &AppState, users: &[impl AsRef<str>], kind: &str, mut value: Value) {
    value.set("type", kind);
    let own = match kind {
        "request" | "accepted" | "friends" | "invitation" | "groups" | "group" => Some(("me", me as fn(&Connection, &str) -> Result<Value>)),
        "match" | "tournament" => Some(("competition", tournament::current as _)),
        _ => None,
    };
    let Some((key, read)) = own else {
        let text = message("social", value);
        return users.iter().for_each(|user| state.coaching.tell(user.as_ref(), &text));
    };
    for user in users.iter().map(AsRef::as_ref).filter(|user| state.coaching.open(user)) {
        let mut value = value.clone();
        if let Ok(own) = read(db, user) {
            value.set(key, own);
        }
        state.coaching.tell(user, &message("social", value));
    }
}

/// Everything the community page opens with: friends, requests, groups, invitations and unread messages.
fn me(db: &Connection, uid: &str) -> Result<Value> {
    let (joined, invited) = groups(db, uid)?;
    let mut value = friends(db, uid)?;
    value["groups"] = joined.into();
    value["invitations"] = invited.into();
    value["unread"] = unread(db, uid)?.into();
    Ok(value)
}

/// A player as the community shows them, from a row with their id, name and avatar under these names.
pub fn person(row: &Value, id: &str, name: &str, avatar: &str) -> Value {
    json!({"id": row[id], "username": row[name], "avatar": avatar_url(&row[avatar])})
}

fn player(row: &Value) -> Value {
    person(row, "id", "username", "avatar")
}

pub fn trimmed<'a>(body: &'a Value, key: &str, min: usize, max: usize) -> Result<&'a str> {
    let text = string(body, key, 0, max)?.trim();
    if text.chars().count() < min { Err(ApiError::validation()) } else { Ok(text) }
}

/// Optional trimmed text of at most `max` characters: empty when absent or null.
pub fn optional<'a>(body: &'a Value, key: &str, max: usize) -> Result<&'a str> {
    if body[key].is_null() { Ok("") } else { trimmed(body, key, 0, max) }
}

/// The `user_id` column of a query.
pub fn user_ids(db: &Connection, sql: &str, params: impl Params) -> Result<Vec<String>> {
    Ok(all(db, sql, params)?.iter().filter_map(|row| row["user_id"].as_str().map(str::to_owned)).collect())
}

/// An account by its username.
fn account(db: &Connection, name: &str) -> Result<Value> {
    required(db, "SELECT id,username,avatar FROM users WHERE username=? COLLATE NOCASE", [name.trim()], UNKNOWN_USER)
}

fn account_by_id(db: &Connection, id: &str) -> Result<Value> {
    required(db, "SELECT id,username,avatar FROM users WHERE id=?", [id], UNKNOWN_USER)
}

/// Where two accounts stand: friends, a request one way or the other, or nothing.
pub fn relation(db: &Connection, uid: &str, other: &str) -> Result<&'static str> {
    let sql = "SELECT user_id,status FROM friends WHERE (user_id=?1 AND friend_id=?2) OR (user_id=?2 AND friend_id=?1)";
    Ok(match one(db, sql, [uid, other])? {
        None => "none",
        Some(row) if row["status"] == "accepted" => "friend",
        Some(row) if row["user_id"] == uid => "outgoing",
        Some(_) => "incoming",
    })
}

fn friends(db: &Connection, uid: &str) -> Result<Value> {
    let sql = "SELECT f.user_id,f.status,f.created_at,f.accepted_at,u.id,u.username,u.avatar FROM friends f
         JOIN users u ON u.id=CASE WHEN f.user_id=?1 THEN f.friend_id ELSE f.user_id END
         WHERE f.user_id=?1 OR f.friend_id=?1 ORDER BY u.username COLLATE NOCASE";
    let (mut friends, mut incoming, mut outgoing) = (Vec::new(), Vec::new(), Vec::new());
    for row in all(db, sql, [uid])? {
        let mut person = player(&row);
        if row["status"] == "accepted" {
            person["since"] = row["accepted_at"].clone();
            friends.push(person);
        } else {
            person["at"] = row["created_at"].clone();
            if row["user_id"] == uid { outgoing.push(person) } else { incoming.push(person) }
        }
    }
    Ok(json!({"friends": friends, "incoming": incoming, "outgoing": outgoing}))
}

/// Asks `other` to be friends; when they already asked, the friendship is made.
fn befriend(db: &Connection, state: &AppState, user: &Value, other: &Value) -> Result<Value> {
    let (uid, oid) = (user["id"].text(), other["id"].text());
    if uid == oid {
        return fail(400, "That is you.");
    }
    match relation(db, uid, oid)? {
        "friend" => return fail(409, "You are already friends."),
        "outgoing" => return fail(409, "Your request is waiting for an answer."),
        "incoming" => return accept(db, state, user, oid),
        _ => {}
    }
    if declined(db, oid, uid, 0)? {
        return fail(409, "This player was asked recently. Try again in a few days.");
    }
    exec(db, "INSERT INTO friends(user_id,friend_id,status,created_at) VALUES(?,?,'pending',?)", params![uid, oid, now()])?;
    notify(db, state, &[oid], "request", json!({"from": player(user)}));
    notify(db, state, &[uid], "friends", json!({}));
    Ok(json!({"relation": "outgoing"}))
}

fn accept(db: &Connection, state: &AppState, user: &Value, other: &str) -> Result<Value> {
    let uid = user["id"].text();
    let sql = "UPDATE friends SET status='accepted',accepted_at=? WHERE user_id=? AND friend_id=? AND status='pending'";
    if exec(db, sql, params![now(), other, uid])? == 0 {
        return fail(404, "No request from this player.");
    }
    notify(db, state, &[other], "accepted", json!({"by": player(user)}));
    notify(db, state, &[uid], "friends", json!({}));
    Ok(json!({"relation": "friend"}))
}

/// The members of a conversation: its two friends, or its group's members (invited ones excepted).
fn participants(db: &Connection, conversation: &Value) -> Result<Vec<String>> {
    if let Some(group) = conversation["group_id"].as_i64() {
        return members(db, group);
    }
    Ok(["user_a", "user_b"].iter().filter_map(|key| conversation[*key].as_str().map(str::to_owned)).collect())
}

/// Fails unless the two accounts are friends: only friends write to each other.
pub fn require_friend(db: &Connection, uid: &str, other: &str) -> Result<()> {
    if relation(db, uid, other)? == "friend" { Ok(()) } else { fail(403, "You can write to your friends only.") }
}

/// A conversation the account belongs to.
pub fn conversation(db: &Connection, id: i64, uid: &str) -> Result<Value> {
    let row = required(db, "SELECT * FROM social_conversations WHERE id=?", [id], UNKNOWN_CONVERSATION)?;
    if participants(db, &row)?.iter().any(|p| p == uid) { Ok(row) } else { fail(404, UNKNOWN_CONVERSATION) }
}

/// The conversation of two friends, created on first need.
pub fn direct(db: &Connection, a: &str, b: &str) -> Result<i64> {
    let (a, b) = if a > b { (b, a) } else { (a, b) };
    exec(db, "INSERT OR IGNORE INTO social_conversations(user_a,user_b,updated_at) VALUES(?,?,?)", params![a, b, now()])?;
    let row = required(db, "SELECT id FROM social_conversations WHERE user_a=? AND user_b=?", [a, b], UNKNOWN_CONVERSATION)?;
    Ok(row["id"].as_i64().unwrap_or(0))
}

const CONVERSATIONS: &str = "SELECT c.id,c.group_id,c.user_a,c.user_b,c.updated_at,g.name group_name,
  u.id other_id,u.username other_name,u.avatar other_avatar,
  lm.body last_body,lm.sender_id last_sender,lm.created_at last_at,ls.username last_sender_name,
  lm.match_id last_match,lm.tournament_id last_tournament,
  (SELECT count(*) FROM social_messages x WHERE x.conversation_id=c.id AND x.sender_id!=?1
    AND x.id>COALESCE((SELECT message_id FROM social_reads r WHERE r.conversation_id=c.id AND r.user_id=?1),0)) unread,
  f.user_id IS NOT NULL friends
 FROM social_conversations c
 LEFT JOIN social_groups g ON g.id=c.group_id
 LEFT JOIN users u ON c.group_id IS NULL AND u.id=CASE WHEN c.user_a=?1 THEN c.user_b ELSE c.user_a END
 LEFT JOIN social_messages lm ON lm.id=(SELECT max(id) FROM social_messages WHERE conversation_id=c.id)
 LEFT JOIN users ls ON ls.id=lm.sender_id
 LEFT JOIN friends f ON u.id IS NOT NULL AND f.status='accepted' AND ((f.user_id=?1 AND f.friend_id=u.id) OR (f.user_id=u.id AND f.friend_id=?1))
 WHERE (c.user_a=?1 OR c.user_b=?1 OR c.group_id IN (SELECT group_id FROM group_members WHERE user_id=?1 AND role!='invited'))";

fn conversation_row(row: &Value, uid: &str) -> Value {
    let group = !row["group_id"].is_null();
    let last = (!row["last_body"].is_null()).then(|| {
        json!({"body": row["last_body"], "at": row["last_at"], "mine": row["last_sender"] == uid, "from": row["last_sender_name"],
            "card": attachment(&row["last_match"], &row["last_tournament"])})
    });
    json!({
        "id": row["id"],
        "kind": if group { "group" } else { "direct" },
        "with": (!group).then(|| person(row, "other_id", "other_name", "other_avatar")),
        "group": group.then(|| json!({"id": row["group_id"], "name": row["group_name"]})),
        "lastMessage": last,
        "unread": row["unread"],
        "updatedAt": row["updated_at"],
        // Two players may write while they are friends; a group's members always.
        "open": group || row["friends"] == 1,
    })
}

fn conversation_view(db: &Connection, id: i64, uid: &str) -> Result<Value> {
    let row = required(db, &format!("{CONVERSATIONS} AND c.id=?2"), params![uid, id], UNKNOWN_CONVERSATION)?;
    Ok(conversation_row(&row, uid))
}

/// Messages of others the account has not read, in all its conversations.
fn unread(db: &Connection, uid: &str) -> Result<i64> {
    // How far each conversation was read comes first: only what came after it is looked at, never the whole chat.
    let sql = "SELECT count(*) n FROM social_conversations c LEFT JOIN social_reads r ON r.conversation_id=c.id AND r.user_id=?1
         JOIN social_messages m ON m.conversation_id=c.id AND m.id>COALESCE(r.message_id,0)
         WHERE m.sender_id!=?1
           AND (c.user_a=?1 OR c.user_b=?1 OR c.group_id IN (SELECT group_id FROM group_members WHERE user_id=?1 AND role!='invited'))";
    count(db, sql, [uid])
}

const MESSAGES: &str = "SELECT m.id,m.sender_id,m.body,m.created_at,m.match_id,m.tournament_id,u.username,u.avatar
 FROM social_messages m JOIN users u ON u.id=m.sender_id";

/// What a message carries besides its words: a battle (`match`), a tournament, or nothing.
fn attachment(battle: &Value, tournament: &Value) -> Option<&'static str> {
    if battle.is_null() { (!tournament.is_null()).then_some("tournament") } else { Some("match") }
}

/// Messages, each with its card as it stands now when it carries one (the tournament as the account `uid` sees it; "" for
/// none). The cards of a whole page take two queries.
fn message_rows(db: &Connection, rows: &[Value], uid: &str) -> Result<Vec<Value>> {
    let ids = |key: &str| Value::list(rows.iter().filter_map(|row| row[key].as_i64()));
    let by_id = |cards: Vec<Value>| cards.into_iter().filter_map(|card| Some((card["id"].as_i64()?, card))).collect::<HashMap<_, _>>();
    let (battles, tournaments) = (ids("match_id"), ids("tournament_id"));
    let mut cards = [HashMap::new(), HashMap::new()];
    if !battles.items().is_empty() {
        cards[0] = by_id(tournament::match_list(db, "WHERE m.id IN (SELECT value FROM json_each(?))", [battles.to_string()])?);
    }
    if !tournaments.items().is_empty() {
        cards[1] = by_id(tournament::cards(db, &tournaments.to_string(), uid)?);
    }
    let shown = rows.iter().map(|row| {
        let mut value = json!({"id": row["id"], "senderId": row["sender_id"], "sender": person(row, "sender_id", "username", "avatar"), "body": row["body"], "createdAt": row["created_at"]});
        for (key, column, cards) in [("match", "match_id", &cards[0]), ("tournament", "tournament_id", &cards[1])] {
            if let Some(id) = row[column].as_i64() {
                value.set(key, cards.get(&id).cloned());
            }
        }
        value
    });
    Ok(shown.collect())
}

/// What a message holds besides words: a battle or a tournament; its words may then be empty.
#[derive(Default)]
pub struct Card {
    pub battle: Option<i64>,
    pub tournament: Option<i64>,
}

/// Writes in a conversation and brings the message to the open apps of its members.
pub fn post(db: &Connection, state: &AppState, conversation: &Value, user: &Value, body: &str, card: &Card) -> Result<Value> {
    let (id, uid, at) = (conversation["id"].as_i64(), user["id"].text(), now());
    let sql = "INSERT INTO social_messages(conversation_id,sender_id,body,created_at,match_id,tournament_id) VALUES(?,?,?,?,?,?)";
    exec(db, sql, params![id, uid, body, at, card.battle, card.tournament])?;
    let message = db.last_insert_rowid();
    exec(db, "UPDATE social_conversations SET updated_at=? WHERE id=?", params![at, id])?;
    read(db, id, uid, message)?;
    let row = required(db, &format!("{MESSAGES} WHERE m.id=?"), [message], UNKNOWN_CONVERSATION)?;
    let message = message_rows(db, &[row], "")?.remove(0);
    let title = match conversation["group_id"].as_i64() {
        Some(group) => crate::db::cell(db, "SELECT name FROM social_groups WHERE id=?", [group])?,
        None => user["username"].clone(),
    };
    notify(db, state, &participants(db, conversation)?, "message", json!({"conversation": id, "message": message, "title": title}));
    Ok(message)
}

/// Marks a conversation read up to `message`; nothing is written when it already was, which the apps often say again.
fn read(db: &Connection, conversation: Option<i64>, uid: &str, message: i64) -> Result<()> {
    let sql = "INSERT INTO social_reads(conversation_id,user_id,message_id) VALUES(?1,?2,?3)
         ON CONFLICT(conversation_id,user_id) DO UPDATE SET message_id=excluded.message_id WHERE excluded.message_id>message_id";
    exec(db, sql, params![conversation, uid, message])?;
    Ok(())
}

/// The account's place in a group: owner, admin, member or invited; an error when it has none.
fn role(db: &Connection, group: i64, uid: &str) -> Result<String> {
    let row = required(db, "SELECT role FROM group_members WHERE group_id=? AND user_id=?", params![group, uid], UNKNOWN_GROUP)?;
    Ok(row["role"].text().into())
}

/// Fails unless the account is in the group, or runs it when `organise`.
pub fn member(db: &Connection, group: i64, uid: &str, organise: bool) -> Result<String> {
    let role = role(db, group, uid)?;
    match role.as_str() {
        "invited" => fail(404, UNKNOWN_GROUP),
        "member" if organise => fail(403, "Only the group's owner and admins can do that."),
        _ => Ok(role),
    }
}

pub fn members(db: &Connection, group: i64) -> Result<Vec<String>> {
    user_ids(db, "SELECT user_id FROM group_members WHERE group_id=? AND role!='invited'", [group])
}

/// The groups the account is in, and those it is invited to.
fn groups(db: &Connection, uid: &str) -> Result<(Vec<Value>, Vec<Value>)> {
    let sql = "SELECT g.*,m.role,(SELECT count(*) FROM group_members x WHERE x.group_id=g.id AND x.role!='invited') members,
         i.username invited_by FROM social_groups g JOIN group_members m ON m.group_id=g.id AND m.user_id=?
         LEFT JOIN users i ON i.id=m.invited_by ORDER BY g.name COLLATE NOCASE";
    let (mut joined, mut invited) = (Vec::new(), Vec::new());
    for row in all(db, sql, [uid])? {
        let mut group = json!({"id": row["id"], "name": row["name"], "description": row["description"], "members": row["members"], "role": row["role"], "createdAt": row["created_at"]});
        if row["role"] == "invited" {
            group["invitedBy"] = row["invited_by"].clone();
            invited.push(group);
        } else {
            joined.push(group);
        }
    }
    Ok((joined, invited))
}

fn group(db: &Connection, id: i64, uid: &str) -> Result<Value> {
    let role = member(db, id, uid, false)?;
    let row = required(db, "SELECT * FROM social_groups WHERE id=?", [id], UNKNOWN_GROUP)?;
    let sql = "SELECT m.role,m.joined_at,u.id,u.username,u.avatar FROM group_members m JOIN users u ON u.id=m.user_id WHERE m.group_id=?
         ORDER BY CASE m.role WHEN 'owner' THEN 0 WHEN 'admin' THEN 1 WHEN 'member' THEN 2 ELSE 3 END,u.username COLLATE NOCASE";
    let people = all(db, sql, [id])?.into_iter().map(|row| {
        let mut person = player(&row);
        person["role"] = row["role"].clone();
        person["joinedAt"] = row["joined_at"].clone();
        person
    });
    Ok(json!({
        "id": id,
        "name": row["name"],
        "description": row["description"],
        "ownerId": row["owner_id"],
        "createdAt": row["created_at"],
        "role": role,
        "conversationId": crate::db::cell(db, "SELECT id FROM social_conversations WHERE group_id=?", [id])?,
        "members": Value::list(people),
        "tournaments": tournament::list(db, Some(id), uid)?,
        "battles": tournament::battles(db, id)?,
    }))
}

fn create_group(db: &Connection, state: &AppState, user: &Value, body: &Value) -> Result<Value> {
    let uid = user["id"].text();
    let (name, description) = (trimmed(body, "name", 2, 40)?, optional(body, "description", 300)?);
    if count(db, "SELECT count(*) n FROM social_groups WHERE owner_id=?", [uid])? >= MAX_GROUPS {
        return fail(409, "You already own 20 groups, the most an account can. Delete one to make another.");
    }
    let at = now();
    let tx = db.unchecked_transaction()?;
    exec(db, "INSERT INTO social_groups(name,description,owner_id,created_at) VALUES(?,?,?,?)", params![name, description, uid, at])?;
    let id = db.last_insert_rowid();
    exec(db, "INSERT INTO group_members(group_id,user_id,role,joined_at) VALUES(?,?,'owner',?)", params![id, uid, at])?;
    exec(db, "INSERT INTO social_conversations(group_id,updated_at) VALUES(?,?)", [id, at])?;
    tx.commit()?;
    notify(db, state, &[uid], "groups", json!({}));
    // The friends picked as it was made are invited at once.
    for other in body["invite"].items().iter().filter_map(Value::as_str).take(50) {
        if relation(db, uid, other)? == "friend" {
            invite(db, state, id, user, other)?;
        }
    }
    group(db, id, uid)
}

/// Invites an account to a group, unless it is in it or invited already.
fn invite(db: &Connection, state: &AppState, group: i64, by: &Value, other: &str) -> Result<()> {
    if one(db, "SELECT 1 FROM group_members WHERE group_id=? AND user_id=?", params![group, other])?.is_some() {
        return fail(409, "This player is already in the group, or invited.");
    }
    if declined(db, other, "", group)? {
        return fail(409, "This player was invited recently. Try again in a few days.");
    }
    exec(db, "INSERT INTO group_members(group_id,user_id,role,invited_by,joined_at) VALUES(?,?,'invited',?,?)", params![group, other, by["id"], now()])?;
    let row = required(db, "SELECT name FROM social_groups WHERE id=?", [group], UNKNOWN_GROUP)?;
    notify(db, state, &[other], "invitation", json!({"group": group, "name": row["name"], "from": by["username"]}));
    Ok(())
}

/// The conversation of a group.
pub fn group_conversation(db: &Connection, group: i64) -> Result<Value> {
    required(db, "SELECT * FROM social_conversations WHERE group_id=?", [group], UNKNOWN_CONVERSATION)
}

/// Tells the group's members (and the invited, with `invited`) that it changed.
pub fn changed(db: &Connection, state: &AppState, id: i64, invited: bool) -> Result<()> {
    let users = if invited { user_ids(db, "SELECT user_id FROM group_members WHERE group_id=?", [id])? } else { members(db, id)? };
    notify(db, state, &users, "group", json!({"group": id}));
    Ok(())
}

pub fn route(db: &Connection, state: &AppState, method: &str, parts: &[&str], query: &HashMap<String, String>, body: &Value, user: &Value) -> Result<Value> {
    let uid = user["id"].text();
    let number = |text: &str| text.parse::<i64>().map_err(|_| ApiError::validation());
    let ok = || Ok(json!({"ok": true}));
    match (method, parts) {
        // Everything the community page opens with.
        ("GET", ["me"]) => me(db, uid),
        ("GET", ["users"]) => {
            // Letter by letter, each its one small letter: "İlker" finds "ilker".
            let q: String = query.get("q").map_or("", String::as_str).trim().chars().filter_map(|c| c.to_lowercase().next()).collect();
            if !(1..=24).contains(&q.chars().count()) {
                return Ok(json!([]));
            }
            // The name's own characters, LIKE's wildcards among them, then anything after.
            let pattern = q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_") + "%";
            let sql = "SELECT id,username,avatar FROM users WHERE id!=? AND username LIKE ? ESCAPE '\\' ORDER BY length(username),username LIMIT 12";
            Ok(Value::list(all(db, sql, [uid, &pattern])?.iter().map(|row| {
                let mut person = player(row);
                person["relation"] = relation(db, uid, row["id"].text()).unwrap_or("none").into();
                person
            })))
        }
        ("POST", ["friends"]) => {
            let other = account(db, string(body, "username", 1, 24)?)?;
            befriend(db, state, user, &other)
        }
        ("POST", ["friends", id, "accept"]) => accept(db, state, user, id),
        // Declines a request, takes one back, or ends a friendship.
        ("DELETE", ["friends", id]) => {
            let sql = "DELETE FROM friends WHERE (user_id=?1 AND friend_id=?2) OR (user_id=?2 AND friend_id=?1) RETURNING user_id,friend_id,status";
            let request = required(db, sql, [uid, id], UNKNOWN_USER)?;
            // A request declined or taken back: its asker waits before asking again.
            if request["status"] == "pending" {
                decline(db, request["friend_id"].text(), request["user_id"].text(), 0)?;
            }
            notify(db, state, &[uid, id], "friends", json!({}));
            Ok(json!({"relation": "none"}))
        }
        ("GET", ["conversations"]) => {
            let rows = all(db, &format!("{CONVERSATIONS} ORDER BY c.updated_at DESC"), [uid])?;
            Ok(Value::list(rows.iter().map(|row| conversation_row(row, uid))))
        }
        ("POST", ["conversations"]) => {
            let other = account_by_id(db, string(body, "userId", 1, 64)?)?;
            let other = other["id"].text();
            require_friend(db, uid, other)?;
            conversation_view(db, direct(db, uid, other)?, uid)
        }
        ("GET", ["conversations", id]) => {
            let id = number(id)?;
            conversation(db, id, uid)?;
            conversation_view(db, id, uid)
        }
        ("GET", ["conversations", id, "messages"]) => {
            let id = number(id)?;
            conversation(db, id, uid)?;
            let before = query.get("before").map_or(Ok(i64::MAX), |before| number(before))?;
            let mut rows = all(db, &format!("{MESSAGES} WHERE m.conversation_id=? AND m.id<? ORDER BY m.id DESC LIMIT ?"), [id, before, PAGE])?;
            rows.reverse();
            Ok(message_rows(db, &rows, uid)?.into())
        }
        ("POST", ["conversations", id, "messages"]) => {
            let row = conversation(db, number(id)?, uid)?;
            if let (None, Some(a), Some(b)) = (row["group_id"].as_i64(), row["user_a"].as_str(), row["user_b"].as_str()) {
                require_friend(db, uid, if a == uid { b } else { a })?;
            }
            let text = trimmed(body, "body", 1, 1000)?;
            message_allowed(state, uid)?;
            post(db, state, &row, user, text, &Card::default())
        }
        ("POST", ["conversations", id, "read"]) => {
            let id = number(id)?;
            conversation(db, id, uid)?;
            let last = count(db, "SELECT max(id) id FROM social_messages WHERE conversation_id=?", [id])?;
            read(db, Some(id), uid, last)?;
            Ok(json!({"unread": unread(db, uid)?}))
        }
        ("POST", ["groups"]) => create_group(db, state, user, body),
        ("GET", ["groups", id]) => group(db, number(id)?, uid),
        ("PUT", ["groups", id]) => {
            let id = number(id)?;
            member(db, id, uid, true)?;
            let (name, description) = (trimmed(body, "name", 2, 40)?, trimmed(body, "description", 0, 300)?);
            exec(db, "UPDATE social_groups SET name=?,description=? WHERE id=?", params![name, description, id])?;
            changed(db, state, id, true)?;
            group(db, id, uid)
        }
        ("DELETE", ["groups", id]) => {
            let id = number(id)?;
            if member(db, id, uid, true)? != "owner" {
                return fail(403, "Only the group's owner can delete it.");
            }
            let users = user_ids(db, "SELECT user_id FROM group_members WHERE group_id=?", [id])?;
            tournament::close(db, state, id)?;
            exec(db, "DELETE FROM social_groups WHERE id=?", [id])?;
            notify(db, state, &users, "groups", json!({"deleted": id}));
            ok()
        }
        ("POST", ["groups", id, "invite"]) => {
            let id = number(id)?;
            member(db, id, uid, true)?;
            // By username, or by account (`userId`) when picked among friends.
            let other = match body["userId"].as_str() {
                Some(other) => account_by_id(db, other)?,
                None => account(db, string(body, "username", 1, 24)?)?,
            };
            invite(db, state, id, user, other["id"].text())?;
            changed(db, state, id, false)?;
            group(db, id, uid)
        }
        ("POST", ["groups", id, "join"]) => {
            let id = number(id)?;
            if role(db, id, uid)? != "invited" {
                return fail(409, "You are already in this group.");
            }
            exec(db, "UPDATE group_members SET role='member',joined_at=? WHERE group_id=? AND user_id=?", params![now(), id, uid])?;
            // What the group wrote before they came is there to read, but nothing they missed.
            let read = "INSERT INTO social_reads(conversation_id,user_id,message_id)
                SELECT c.id,?2,coalesce((SELECT max(id) FROM social_messages m WHERE m.conversation_id=c.id),0) FROM social_conversations c WHERE c.group_id=?1
                ON CONFLICT(conversation_id,user_id) DO UPDATE SET message_id=excluded.message_id";
            exec(db, read, params![id, uid])?;
            changed(db, state, id, true)?;
            notify(db, state, &[uid], "groups", json!({}));
            group(db, id, uid)
        }
        ("POST", ["groups", id, "members", other, "role"]) => {
            let id = number(id)?;
            if member(db, id, uid, true)? != "owner" {
                return fail(403, "Only the group's owner can name admins.");
            }
            let next = string(body, "role", 1, 16)?;
            if next != "admin" && next != "member" {
                return Err(ApiError::validation());
            }
            if exec(db, "UPDATE group_members SET role=? WHERE group_id=? AND user_id=? AND role IN ('admin','member')", params![next, id, other])? == 0 {
                return fail(404, UNKNOWN_USER);
            }
            changed(db, state, id, false)?;
            group(db, id, uid)
        }
        // Leaving the group, declining an invitation, or (for its owner and admins) removing someone.
        ("DELETE", ["groups", id, "members", other]) => {
            let id = number(id)?;
            let (mine, theirs) = (role(db, id, uid)?, role(db, id, other)?);
            let own = *other == uid;
            if theirs == "owner" {
                return if own { fail(409, "The owner cannot leave: delete the group instead.") } else { fail(409, "The owner cannot be removed.") };
            }
            if !own && (matches!(mine.as_str(), "member" | "invited") || (mine == "admin" && theirs == "admin")) {
                return fail(403, "Only the group's owner and admins can remove members.");
            }
            exec(db, "DELETE FROM group_members WHERE group_id=? AND user_id=?", params![id, other])?;
            tournament::leave(db, state, other, Some(id))?;
            // An invitation declined or taken back: the group waits before inviting them again.
            if theirs == "invited" {
                decline(db, other, "", id)?;
            }
            // Once they are out: the others hear of the group as it is now.
            changed(db, state, id, true)?;
            notify(db, state, &[other], "groups", json!({"left": id}));
            if own { ok() } else { group(db, id, uid) }
        }
        _ => fail(404, "Unknown community route"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{cell, tests::memory};

    struct Club {
        db: Connection,
        state: &'static AppState,
    }

    impl Club {
        /// Ada's club, whose members are Ada, Bob and Cid; Ilker is not in it.
        fn new() -> Self {
            let db = memory();
            db.execute_batch(
                "INSERT INTO users(id,username) VALUES('a','ada'),('b','bob'),('c','cid'),('i','ilker');
                INSERT INTO social_groups(id,name,owner_id,created_at) VALUES(1,'Club','a',1);
                INSERT INTO group_members(group_id,user_id,role,joined_at) VALUES(1,'a','owner',1),(1,'b','member',1),(1,'c','member',1);
                INSERT INTO social_conversations(id,group_id,updated_at) VALUES(1,1,1);",
            )
            .unwrap();
            Self { db, state: AppState::test() }
        }

        fn ask(&self, user: &str, method: &str, path: &str, body: Value) -> Value {
            let user = required(&self.db, "SELECT * FROM users WHERE id=?", [user], UNKNOWN_USER).unwrap();
            let (path, query) = path.split_once('?').unwrap_or((path, ""));
            route(&self.db, self.state, method, &path.split('/').collect::<Vec<_>>(), &crate::http::query(query), &body, &user).unwrap()
        }
    }

    /// Someone out of a group: the others' apps are told of the group without them.
    #[test]
    fn a_group_is_told_as_it_is_without_who_left() {
        let club = Club::new();
        let (tx, mut heard) = tokio::sync::mpsc::unbounded_channel();
        club.state.coaching.add("a", "socket", tx);
        club.ask("a", "DELETE", "groups/1/members/b", json!({}));
        let crate::ws::Message::Text(text) = heard.try_recv().unwrap() else { panic!("not a text") };
        let event = crate::value::parse(&text).unwrap();
        assert!(event["type"] == "group" && event["me"]["groups"][0]["members"] == 2, "{event}");
    }

    /// Who joins a group reads what was written before, and has missed none of it.
    #[test]
    fn a_new_member_has_nothing_unread() {
        let club = Club::new();
        club.ask("a", "POST", "conversations/1/messages", json!({"body": "Hello"}));
        club.db.execute("INSERT INTO group_members(group_id,user_id,role,joined_at) VALUES(1,'i','invited',1)", []).unwrap();
        club.ask("i", "POST", "groups/1/join", json!({}));
        let left = |user| club.ask(user, "GET", "me", json!({}))["unread"].as_i64().unwrap();
        assert_eq!((left("i"), left("b")), (0, 1));
        club.ask("a", "POST", "conversations/1/messages", json!({"body": "Welcome"}));
        assert_eq!((left("i"), left("b")), (1, 2));
    }

    /// Unread messages are the others', after the last one read, in every conversation; reading again writes nothing.
    #[test]
    fn unread_messages_are_counted_after_the_last_read() {
        let club = Club::new();
        for (user, text) in [("a", "one"), ("b", "two"), ("a", "three")] {
            club.ask(user, "POST", "conversations/1/messages", json!({"body": text}));
        }
        let left = |user| club.ask(user, "GET", "me", json!({}))["unread"].as_i64().unwrap();
        assert_eq!((left("a"), left("b"), left("c"), left("i")), (0, 1, 3, 0));
        assert_eq!(club.ask("c", "POST", "conversations/1/read", json!({}))["unread"], 0);
        let changes = || cell(&club.db, "SELECT total_changes()", []).unwrap().as_i64();
        let before = changes();
        club.ask("c", "POST", "conversations/1/read", json!({}));
        assert_eq!((changes(), left("c")), (before, 0));
    }

    #[test]
    fn a_name_is_found_whatever_its_capitals() {
        let club = Club::new();
        assert_eq!(club.ask("a", "GET", "users?q=%C4%B0LK", json!({}))[0]["username"], "ilker");
    }
}
