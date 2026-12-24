//! One-on-one races: players queue for an event, get paired with someone of a similar level among those searching, then
//! race an Ao5 on the same five scrambles. There is no rating: the level each player sends is the average of their recent
//! solves on that event, and the range accepted around it widens the longer they wait. The server pairs, relays timers and
//! chat, and keeps the score; the scrambles come from the first player.

use crate::{
    accounts::uuid,
    activity,
    api::string,
    live::{Client, Outbox, message},
    practice, stats,
    value::{Value, hundredths, json},
    ws::Message,
};
use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

const ROUNDS: usize = 5;
/// Levels within 15% of each other are paired at once; the range widens by 3% per second of waiting.
const RANGE: f64 = 0.15;
const RANGE_PER_SECOND: f64 = 0.03;
/// After this long anyone searching the same event will do.
const ANYONE_AFTER: Duration = Duration::from_secs(30);
/// Players without a level meet each other at once, and anyone else after this long.
const UNKNOWN_AFTER: Duration = Duration::from_secs(10);
/// Players searching at once, every event together: far above real use, and it bounds the pairing done each second under
/// the arena's lock (quadratic within an event).
const QUEUE_MAX: usize = 512;

pub const PHASES: [&str; 4] = ["idle", "holding", "ready", "running"];
pub const PENALTIES: [&str; 3] = ["none", "+2", "dnf"];

struct Waiting {
    id: String,
    name: String,
    /// The account behind the socket, when it signed in.
    user: Option<String>,
    event: String,
    level: Option<f64>,
    since: Instant,
    tx: Outbox,
}

#[derive(Clone)]
struct Solve {
    ms: f64,
    penalty: &'static str,
}

struct Seat {
    id: String,
    name: String,
    user: Option<String>,
    level: Option<f64>,
    /// None once the player has left.
    tx: Option<Outbox>,
    results: Results,
    rematch: bool,
}

type Results = [Option<Solve>; ROUNDS];

/// Times are written with a decimal (`9001.0`): the stored games read as they always did.
fn results(results: &Results) -> Value {
    let solve = |s: &Solve| json!({"ms": Value::Number(format!("{:.1}", s.ms).into()), "penalty": s.penalty});
    Value::list(results.iter().map(|r| r.as_ref().map(solve)))
}

struct Race {
    id: String,
    event: String,
    seats: [Seat; 2],
    scrambles: Vec<String>,
    game: u32,
    /// Whether the current game, once over, went to the administration's statistics.
    recorded: bool,
}

impl Race {
    /// The round being raced: the first one someone has not finished.
    fn round(&self) -> usize {
        (0..ROUNDS).find(|&r| self.seats.iter().any(|s| s.results[r].is_none())).unwrap_or(ROUNDS)
    }

    fn over(&self) -> bool {
        self.round() == ROUNDS
    }

    fn send(&self, seat: usize, value: Value) {
        if let Some(tx) = &self.seats[seat].tx {
            let _ = tx.send(message("duel", value));
        }
    }

    fn broadcast(&self, value: Value) {
        let told = message("duel", value);
        for tx in self.seats.iter().filter_map(|seat| seat.tx.as_ref()) {
            let _ = tx.send(told.clone());
        }
    }

    /// The finished game for the statistics, once: when a rematch starts or someone leaves.
    fn record(&mut self) -> Option<activity::Game> {
        if !self.over() || self.recorded {
            return None;
        }
        self.recorded = true;
        let players = [0, 1].map(|seat| {
            let s = &self.seats[seat];
            let times: Vec<_> = s.results.iter().map(|r| r.as_ref().and_then(|r| stats::effective_ms(r.ms, r.penalty))).collect();
            activity::Player { user: s.user.clone(), name: s.name.clone(), results: results(&s.results), ao5: stats::average(&times) }
        });
        // Lower wins, a DNF average loses to any time, two DNFs draw.
        let winner = match (players[0].ao5, players[1].ao5) {
            (Some(a), Some(b)) if a < b => Some(0),
            (Some(a), Some(b)) if b < a => Some(1),
            (Some(_), None) => Some(0),
            (None, Some(_)) => Some(1),
            _ => None,
        };
        Some(activity::Game { race: self.id.clone(), game: self.game, event: self.event.clone(), players, winner })
    }

    fn state(&self) -> Value {
        let each = |f: fn(&Seat) -> Value| Value::list(self.seats.iter().map(f));
        json!({
            "type": "state",
            "game": self.game,
            "scrambles": self.scrambles,
            "results": each(|s| results(&s.results)),
            "rematch": each(|s| s.rematch.into()),
            "present": each(|s| s.tx.is_some().into()),
        })
    }
}

/// An app on the duel's lobby, told how many search its event, and again when that changes.
struct Watcher {
    event: String,
    tx: Outbox,
    last: Option<usize>,
}

#[derive(Default)]
struct Inner {
    /// Those searching, by event, longest waiting first.
    queue: HashMap<String, Vec<Waiting>>,
    /// The lobbies open, by socket.
    watchers: HashMap<String, Watcher>,
    races: HashMap<String, Race>,
    /// Race and seat of each player in a race.
    seats: HashMap<String, (String, usize)>,
}

/// The queue and the races under way.
pub struct Arena {
    inner: Mutex<Inner>,
    log: activity::Log,
}

/// How far apart two levels are, if they may meet now: a ratio, 0 for equal levels. An account signed in on two devices
/// searches on both, but never meets itself.
fn gap(a: &Waiting, b: &Waiting, now: Instant) -> Option<f64> {
    if a.user.is_some() && a.user == b.user {
        return None;
    }
    let waited = now.saturating_duration_since(a.since.min(b.since));
    match (a.level, b.level) {
        (Some(x), Some(y)) => {
            let gap = x.max(y) / x.min(y) - 1.;
            (gap <= RANGE + RANGE_PER_SECOND * waited.as_secs_f64() || waited >= ANYONE_AFTER).then_some(gap)
        }
        (None, None) => Some(0.),
        // Behind every known level that could have matched.
        _ => (waited >= UNKNOWN_AFTER).then_some(f64::MAX),
    }
}

impl Inner {
    fn searching(&self) -> usize {
        self.queue.values().map(Vec::len).sum()
    }

    fn race_of(&mut self, id: &str) -> Option<(&mut Race, usize)> {
        let (race, seat) = self.seats.get(id)?;
        self.races.get_mut(race).map(|race| (race, *seat))
    }

    /// Pairs the players waiting longest with the closest level they may meet.
    fn pair(&mut self) {
        let (now, mut pairs) = (Instant::now(), Vec::new());
        for queue in self.queue.values_mut() {
            queue.sort_by_key(|w| w.since);
            let mut i = 0;
            while i < queue.len() {
                let others = (0..queue.len()).filter(|&j| j != i);
                let near = others.filter_map(|j| gap(&queue[i], &queue[j], now).map(|gap| (j, gap)));
                let Some((j, _)) = near.min_by(|a, b| a.1.total_cmp(&b.1)) else {
                    i += 1;
                    continue;
                };
                // The later one goes first, so the earlier one's place stays right.
                let second = queue.remove(i.max(j));
                pairs.push((queue.remove(i.min(j)), second));
            }
        }
        self.queue.retain(|_, queue| !queue.is_empty());
        for (first, second) in pairs {
            self.start(first, second);
        }
    }

    /// A race between two players taken out of the queue.
    fn start(&mut self, first: Waiting, second: Waiting) {
        let (id, event) = (uuid(), first.event.clone());
        let seat = |w: Waiting| Seat { id: w.id, name: w.name, user: w.user, level: w.level, tx: Some(w.tx), results: Results::default(), rematch: false };
        let race = Race { id: id.clone(), event, seats: [seat(first), seat(second)], scrambles: Vec::new(), game: 1, recorded: false };
        let players = Value::list(race.seats.iter().map(|s| json!({"name": s.name, "level": s.level})));
        for (seat, player) in race.seats.iter().enumerate() {
            self.seats.insert(player.id.clone(), (id.clone(), seat));
            race.send(seat, json!({"type": "match", "race": id, "seat": seat, "host": seat == 0, "event": race.event, "players": players}));
        }
        race.broadcast(race.state());
        self.races.insert(id, race);
    }

    /// Tells everyone searching how many others search the same event, and each lobby how many search its event when that
    /// changed (a lobby searching itself has the count above).
    fn status(&mut self) {
        let mut searching = HashSet::new();
        for queue in self.queue.values() {
            let told = message("duel", json!({"type": "queue", "searching": queue.len() - 1}));
            for w in queue {
                let _ = w.tx.send(told.clone());
                searching.insert(&w.id);
            }
        }
        // Written once for all the lobbies of an event.
        let mut told: HashMap<String, Message> = HashMap::new();
        for (id, w) in &mut self.watchers {
            let count = self.queue.get(&w.event).map_or(0, Vec::len);
            if !searching.contains(id) && w.last != Some(count) {
                w.last = Some(count);
                if !told.contains_key(&w.event) {
                    told.insert(w.event.clone(), message("duel", json!({"type": "waiting", "event": w.event, "searching": count})));
                }
                let _ = w.tx.send(told[&w.event].clone());
            }
        }
    }
}

impl Arena {
    pub fn new(log: activity::Log) -> Self {
        Self { inner: Mutex::default(), log }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A lobby opened on an event, or closed ("").
    pub fn watch(&self, id: &str, event: &str, tx: Option<Outbox>) {
        let mut inner = self.inner();
        let Some(tx) = tx.filter(|_| !event.is_empty()) else {
            inner.watchers.remove(id);
            return;
        };
        inner.watchers.insert(id.into(), Watcher { event: event.into(), tx, last: None });
        inner.status();
    }

    fn tick(&self) {
        let mut inner = self.inner();
        inner.pair();
        inner.status();
    }

    fn queue(&self, waiting: Waiting) {
        self.leave(&waiting.id);
        let mut inner = self.inner();
        if inner.searching() >= QUEUE_MAX {
            return;
        }
        let _ = waiting.tx.send(message("duel", json!({"type": "queued"})));
        inner.queue.entry(waiting.event.clone()).or_default().push(waiting);
        inner.pair();
        inner.status();
    }

    /// Out of the queue, or out of a race: the opponent is told and the race ends once both are gone.
    pub fn leave(&self, id: &str) {
        let mut inner = self.inner();
        inner.queue.retain(|_, queue| {
            queue.retain(|w| w.id != id);
            !queue.is_empty()
        });
        let Some((race_id, seat)) = inner.seats.remove(id) else { return };
        let Some(race) = inner.races.get_mut(&race_id) else { return };
        let game = race.record();
        race.seats[seat].tx = None;
        race.seats[seat].rematch = false;
        race.send(1 - seat, json!({"type": "left"}));
        race.broadcast(race.state());
        if race.seats.iter().all(|s| s.tx.is_none()) {
            inner.races.remove(&race_id);
        }
        drop(inner);
        self.keep(game);
    }

    /// The server stops: the games over whose players are still there, which are kept once one leaves, are kept now.
    pub fn stop(&self) {
        let games: Vec<_> = self.inner().races.values_mut().map(Race::record).collect();
        games.into_iter().for_each(|game| self.keep(game));
    }

    fn keep(&self, game: Option<activity::Game>) {
        if let Some(game) = game {
            self.log.duel(game);
        }
    }

    /// A message of a player in a race; wrong or late messages are ignored.
    fn play(&self, id: &str, body: &Value) {
        let mut inner = self.inner();
        let Some((race, seat)) = inner.race_of(id) else { return };
        let game = race.play(seat, body);
        drop(inner);
        self.keep(game);
    }
}

impl Race {
    /// Returns the game to keep, once a rematch starts.
    fn play(&mut self, seat: usize, body: &Value) -> Option<activity::Game> {
        let other = 1 - seat;
        let round = body["round"].as_u64().map(|r| r as usize).filter(|r| *r < ROUNDS);
        let penalty = PENALTIES.into_iter().find(|p| body["penalty"] == *p);
        match body["type"].text() {
            "scrambles" => {
                let scramble = |v: &Value| v.as_str().filter(|s| (1..=2000).contains(&s.len())).map(str::to_owned);
                let list = body["list"].items().iter().map(scramble).collect::<Option<Vec<_>>>()?;
                if seat != 0 || !self.scrambles.is_empty() || list.len() != ROUNDS {
                    return None;
                }
                self.scrambles = list;
            }
            "timer" => {
                let phase = body["phase"].as_str().filter(|phase| PHASES.contains(phase))?;
                if !self.scrambles.is_empty() {
                    self.send(other, json!({"type": "timer", "phase": phase}));
                }
                return None;
            }
            "solve" => {
                let ms = body["ms"].as_f64().filter(|ms| *ms > 0. && *ms < 3_600_000.);
                let (round, ms, penalty) = (round?, ms?, penalty?);
                if self.scrambles.is_empty() || round != self.round() || self.seats[seat].results[round].is_some() {
                    return None;
                }
                self.seats[seat].results[round] = Some(Solve { ms: hundredths(ms), penalty });
            }
            "penalty" => self.seats[seat].results[round?].as_mut()?.penalty = penalty?,
            // A solve can be taken back while the round is open, to redo it on the same scramble.
            "cancel" => {
                let round = round?;
                if self.seats[other].results[round].is_some() {
                    return None;
                }
                self.seats[seat].results[round].take()?;
                self.send(other, json!({"type": "timer", "phase": "idle"}));
            }
            "chat" => {
                let text = body["text"].text().trim();
                if (1..=300).contains(&text.chars().count()) {
                    self.broadcast(json!({"type": "chat", "seat": seat, "text": text}));
                }
                return None;
            }
            "rematch" => {
                if !self.over() || self.seats[other].tx.is_none() {
                    return None;
                }
                self.seats[seat].rematch = true;
                if self.seats.iter().all(|s| s.rematch) {
                    let game = self.record();
                    self.game += 1;
                    self.recorded = false;
                    self.scrambles.clear();
                    for s in &mut self.seats {
                        s.rematch = false;
                        s.results = Results::default();
                    }
                    self.broadcast(self.state());
                    return game;
                }
            }
            _ => return None,
        }
        self.broadcast(self.state());
        None
    }
}

/// Pairs players whose range widened while they waited, and keeps their search counts current.
pub async fn run(arena: &'static Arena) {
    let mut interval = tokio::time::interval(Duration::from_secs(1));
    loop {
        interval.tick().await;
        arena.tick();
    }
}

/// A player's message: a search, leaving, or a move of the race.
pub fn received(client: &Client, body: &Value) {
    let arena = &client.state.duel;
    match body["type"].text() {
        "queue" => {
            // An event of the registry only: made-up ones would each open a queue of their own.
            let Some(event) = string(body, "event", 1, 16).ok().filter(|event| practice::is_event(event)) else { return };
            // Signed-in players race under their username, guests under a short name of their socket. The account's id goes
            // to the statistics only.
            let (name, user) = match &client.user {
                Some(user) => (user["username"].text().to_owned(), Some(client.uid().to_owned())),
                None => (format!("guest-{}", &client.id[..4]), None),
            };
            let level = body["level"].as_f64().filter(|l| *l > 0. && *l < 3_600_000.);
            arena.queue(Waiting { id: client.id.clone(), name, user, event: event.into(), level, since: Instant::now(), tx: client.tx.clone() });
        }
        "leave" => arena.leave(&client.id),
        "watch" => {
            let event = body["event"].text();
            if event.is_empty() || practice::is_event(event) {
                arena.watch(&client.id, event, Some(client.tx.clone()));
            }
        }
        _ => arena.play(&client.id, body),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppState;
    use tokio::sync::mpsc::{self, UnboundedReceiver};

    fn waiting(level: Option<f64>, waited: u64) -> Waiting {
        let since = Instant::now().checked_sub(Duration::from_secs(waited)).unwrap();
        Waiting { id: uuid(), name: String::new(), user: None, event: "333".into(), level, since, tx: mpsc::unbounded_channel().0 }
    }

    fn sent(rx: &mut UnboundedReceiver<Message>) -> Vec<Value> {
        let text = |message| if let Message::Text(text) = message { crate::value::parse(&text).unwrap() } else { panic!() };
        std::iter::from_fn(|| rx.try_recv().ok()).map(text).collect()
    }

    #[test]
    fn the_range_widens_with_waiting() {
        let now = Instant::now();
        for (i, (a, b, want)) in [
            ((Some(10_000.), 0), (Some(11_000.), 0), true),
            ((Some(10_000.), 0), (Some(20_000.), 0), false),
            ((Some(10_000.), 34), (Some(20_000.), 0), true),
            ((Some(10_000.), 31), (Some(60_000.), 0), true),
            ((None, 0), (None, 0), true),
            ((None, 0), (Some(9_000.), 0), false),
            ((None, 11), (Some(9_000.), 0), true),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(gap(&waiting(a.0, a.1), &waiting(b.0, b.1), now).is_some(), want, "{i}");
        }
    }

    #[test]
    fn an_account_never_meets_itself() {
        let mut inner = Inner::default();
        let mine = [40, 0].map(|waited| Waiting { user: Some("u1".into()), ..waiting(None, waited) });
        let first = mine[0].id.clone();
        inner.queue.insert("333".into(), mine.into());
        inner.pair();
        assert_eq!(inner.searching(), 2);
        // Someone else meets the device that has waited longest.
        inner.queue.get_mut("333").unwrap().push(waiting(None, 0));
        inner.pair();
        assert!(inner.searching() == 1 && inner.seats.contains_key(&first));
    }

    #[test]
    fn the_closest_level_first() {
        let mut inner = Inner::default();
        let queue = vec![waiting(Some(10_000.), 2), waiting(Some(30_000.), 1), waiting(Some(10_500.), 0)];
        let (slow, close) = (queue[1].id.clone(), queue[2].id.clone());
        inner.queue.insert("333".into(), queue);
        inner.pair();
        assert!(inner.searching() == 1 && inner.queue["333"][0].id == slow && inner.seats.contains_key(&close));
    }

    #[test]
    fn only_known_events_queue_each_in_its_own_queue() {
        let state = AppState::test();
        let [(a, _), (b, mut heard), (c, _), (other, _)] = [(); 4].map(|()| Client::new(state));
        for event in [json!("abc"), json!("333x"), json!(""), json!(333)] {
            received(&other, &json!({"type": "queue", "event": event}));
        }
        assert_eq!(state.duel.inner().searching(), 0);
        for (client, event) in [(&a, "222"), (&b, "444"), (&c, "222")] {
            received(client, &json!({"type": "queue", "event": event}));
        }
        let inner = state.duel.inner();
        assert!(inner.seats.contains_key(&a.id) && inner.seats.contains_key(&c.id) && inner.queue.len() == 1 && inner.queue["444"][0].id == b.id);
        assert_eq!(sent(&mut heard).last().unwrap()["searching"], 0);
        drop(inner);
    }

    #[test]
    fn the_queue_is_capped() {
        let state = AppState::test();
        let crowd = (0..QUEUE_MAX).map(|_| Waiting { user: Some("u1".into()), ..waiting(None, 0) });
        state.duel.inner().queue.insert("333".into(), crowd.collect());
        let (client, _rx) = Client::new(state);
        received(&client, &json!({"type": "queue", "event": "222"}));
        assert!(state.duel.inner().searching() == QUEUE_MAX && !state.duel.inner().queue.contains_key("222"));
    }

    #[test]
    fn a_lobby_hears_how_many_search_its_event_when_it_changes() {
        let state = AppState::test();
        let [(lobby, mut heard), (other, _), (third, _)] = [(); 3].map(|()| Client::new(state));
        received(&lobby, &json!({"type": "watch", "event": "nope"}));
        received(&lobby, &json!({"type": "watch", "event": "444"}));
        assert_eq!(sent(&mut heard), [json!({"channel": "duel", "type": "waiting", "event": "444", "searching": 0})]);
        received(&other, &json!({"type": "queue", "event": "444"}));
        assert_eq!(sent(&mut heard), [json!({"channel": "duel", "type": "waiting", "event": "444", "searching": 1})]);
        // Unchanged: nothing more; another event's queue is not its count.
        state.duel.tick();
        received(&third, &json!({"type": "queue", "event": "222"}));
        received(&lobby, &json!({"type": "watch", "event": ""}));
        received(&other, &json!({"type": "leave"}));
        assert!(sent(&mut heard).is_empty() && state.duel.inner().watchers.is_empty());
    }

    /// A whole race: scrambles from the host, five rounds, a solve taken back, then a rematch.
    #[test]
    fn a_race_keeps_the_score() {
        let state = AppState::test();
        let [(a, mut heard), (b, mut other)] = [(); 2].map(|()| Client::new(state));
        for client in [&a, &b] {
            received(client, &json!({"type": "queue", "event": "333", "level": 9000}));
        }
        let start = sent(&mut heard);
        let found = start.iter().find(|m| m["type"] == "match").unwrap();
        assert!(found["seat"] == 0 && found["host"] == true && found["players"][1]["level"] == 9000);
        // Only the host's scrambles count, and a solve waits for them.
        received(&a, &json!({"type": "solve", "round": 0, "ms": 9001.7, "penalty": "none"}));
        received(&b, &json!({"type": "scrambles", "list": ["a", "b", "c", "d", "e"]}));
        assert!(sent(&mut heard).is_empty());
        received(&a, &json!({"type": "scrambles", "list": ["a", "b", "c", "d", "e"]}));
        for round in 0..5 {
            received(&a, &json!({"type": "solve", "round": round, "ms": 9009.7, "penalty": "none"}));
            if round == 0 {
                received(&a, &json!({"type": "cancel", "round": 0}));
                received(&a, &json!({"type": "solve", "round": 0, "ms": 8000, "penalty": "+2"}));
            }
            received(&b, &json!({"type": "solve", "round": round, "ms": 9500, "penalty": "none"}));
        }
        let last = sent(&mut heard).pop().unwrap();
        assert_eq!(last["results"][0].to_string(), r#"[{"ms":8000.0,"penalty":"+2"},{"ms":9000.0,"penalty":"none"},{"ms":9000.0,"penalty":"none"},{"ms":9000.0,"penalty":"none"},{"ms":9000.0,"penalty":"none"}]"#);
        received(&a, &json!({"type": "rematch"}));
        received(&b, &json!({"type": "rematch"}));
        let again = sent(&mut heard).pop().unwrap();
        assert!(again["game"] == 2 && again["scrambles"].items().is_empty() && again["results"][0][0].is_null());
        sent(&mut other);
        drop(a);
        let left = sent(&mut other);
        assert!(left[0]["type"] == "left" && left[1]["present"] == json!([false, true]));
        drop(b);
        assert!(state.duel.inner().races.is_empty());
    }

    /// A game over is kept when the server stops with both players still there, and once only.
    #[tokio::test]
    async fn a_stop_keeps_the_games_over() {
        let dir = crate::db::tests::TempDir::new();
        let state = AppState::test_with(&dir, |_| {});
        let [(a, _), (b, _)] = [(); 2].map(|()| Client::new(state));
        for client in [&a, &b] {
            received(client, &json!({"type": "queue", "event": "333"}));
        }
        received(&a, &json!({"type": "scrambles", "list": ["a", "b", "c", "d", "e"]}));
        let kept = async || {
            state.duel.stop();
            state.traffic.log.flush().await;
            state.db.read(|db| crate::db::cell(db, "SELECT count(*) FROM duel_games", [])).await.unwrap()
        };
        for round in 0..5 {
            assert_eq!(kept().await, 0);
            for client in [&a, &b] {
                received(client, &json!({"type": "solve", "round": round, "ms": 9000, "penalty": "none"}));
            }
        }
        assert_eq!(kept().await, 1);
        drop(a);
        assert_eq!(kept().await, 1);
    }
}
