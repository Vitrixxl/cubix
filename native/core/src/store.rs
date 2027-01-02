//! What the app keeps on the device: the account, its sessions, solves and learned cases in the API's own shapes, the
//! changes waiting to go up (the outbox) and the device's settings. One JSON file, written away from the interface
//! (keep.rs), and read by several threads at once.
//!
//! Rows have a local id; those that reached the server also have its id (`server_id`). A guest's rows stay local and
//! go up, once, when an account signs in.
use crate::date::Stamp;
use crate::puzzles::Context;
use crate::rows::{Row, Rows, Shared, Word};
use crate::time::{Penalty, effective};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

fn standard() -> Word { "standard".into() }
fn normal() -> Word { "normal".into() }
fn cube() -> Word { "333".into() }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Solve {
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<i64>,
    #[serde(default)]
    pub session_id: Option<i64>,
    #[serde(default)]
    pub case_id: Option<Word>,
    pub time_ms: u64,
    pub penalty: Penalty,
    #[serde(default)]
    pub scramble: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub solution: Option<String>,
    #[serde(default)]
    pub memo_ms: Option<u64>,
    #[serde(default)]
    pub splits: Option<Vec<u64>>,
    #[serde(default)]
    pub moves: Option<u32>,
    #[serde(default)]
    pub cubes_solved: Option<u32>,
    #[serde(default)]
    pub cubes_attempted: Option<u32>,
    #[serde(default = "cube")]
    pub puzzle_id: Word,
    #[serde(default = "standard")]
    pub solve_mode: Word,
    #[serde(default = "normal")]
    pub scramble_type: Word,
    pub created_at: Stamp,
}

impl Solve {
    /// The solve's result in milliseconds (None: DNF). Fewest Moves counts its moves, Multi-Blind its points.
    pub fn value(&self) -> Option<f64> {
        match self.solve_mode.as_str() {
            "fewest-moves" => if self.penalty == Penalty::Dnf { None } else { self.moves.map(|m| m as f64 * 1000.0) },
            "multi-blind" => {
                let (s, a) = (self.cubes_solved? as i64, self.cubes_attempted? as i64);
                let points = s - (a - s);
                if self.penalty == Penalty::Dnf || points < 0 || (points == 0 && s < 2) { None } else { effective(self.time_ms, self.penalty) }
            }
            _ => effective(self.time_ms, self.penalty),
        }
    }
    pub fn context(&self) -> Context { Context::new(&self.puzzle_id, &self.solve_mode, &self.scramble_type) }
    pub fn at(&self) -> i64 { self.created_at.0 }
    pub fn class(&self) -> Class { Class { puzzle: self.puzzle_id, solve_mode: self.solve_mode, scramble_type: self.scramble_type, case: self.case_id.is_some() } }
}

/// What a solve is of: its context, and whether it is a case's drill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Class {
    pub puzzle: Word,
    pub solve_mode: Word,
    pub scramble_type: Word,
    pub case: bool,
}

impl Class {
    /// A context's solves, the drills apart.
    pub fn of(c: &Context) -> Self { Class { puzzle: Word::new(&c.puzzle), solve_mode: Word::new(&c.solve_mode), scramble_type: Word::new(&c.scramble_type), case: false } }
    pub fn context(&self) -> Context { Context::new(&self.puzzle, &self.solve_mode, &self.scramble_type) }
    /// The same context, a drill or not.
    fn beside(self, other: Class) -> bool { Class { case: other.case, ..self } == other }
}

/// So many solves summed up: how many, those with a result, their best, their sum.
#[derive(Clone, Copy, Debug)]
pub struct Tally {
    pub count: usize,
    pub timed: usize,
    pub best: f64,
    pub sum: f64,
}

impl Default for Tally {
    fn default() -> Self { Tally { count: 0, timed: 0, best: f64::INFINITY, sum: 0.0 } }
}

impl Tally {
    fn one(s: &Solve) -> Self {
        let v = s.value();
        Tally { count: 1, timed: v.is_some() as usize, best: v.unwrap_or(f64::INFINITY), sum: v.unwrap_or(0.0) }
    }
    fn with(self, t: &Tally) -> Self { Tally { count: self.count + t.count, timed: self.timed + t.timed, best: self.best.min(t.best), sum: self.sum + t.sum } }
    pub fn best(&self) -> Option<f64> { (self.timed > 0).then_some(self.best) }
    pub fn mean(&self) -> Option<f64> { (self.timed > 0).then(|| self.sum / self.timed as f64) }
}

/// What a block of solves holds, for what is asked of tens of thousands of them at once: most blocks need not be read.
pub struct Digest {
    ids: (i64, i64),
    sessions: Vec<i64>,
    cases: Vec<Word>,
    classes: Vec<(Class, Tally)>,
    /// The local days, as they come: each its first solve's moment and how many it has.
    days: Vec<(i64, i64, usize)>,
}

impl Row for Solve {
    type Id = i64;
    type Digest = Digest;
    fn id(&self) -> i64 { self.id }
    fn may_hold(d: &Digest, id: &i64) -> bool { (d.ids.0..=d.ids.1).contains(id) }
    fn digest(rows: &[Solve]) -> Digest {
        let mut d = Digest { ids: (i64::MAX, i64::MIN), sessions: vec![], cases: vec![], classes: vec![], days: vec![] };
        let (mut days, mut last) = (crate::date::Days::default(), 0);
        for s in rows {
            d.ids = (d.ids.0.min(s.id), d.ids.1.max(s.id));
            if let Some(id) = s.session_id && d.sessions.last() != Some(&id) && !d.sessions.contains(&id) { d.sessions.push(id) }
            if let Some(c) = s.case_id && !d.cases.contains(&c) { d.cases.push(c) }
            let class = s.class();
            if d.classes.get(last).is_none_or(|k| k.0 != class) {
                last = d.classes.iter().position(|k| k.0 == class).unwrap_or_else(|| {
                    d.classes.push((class, Tally::default()));
                    d.classes.len() - 1
                });
            }
            d.classes[last].1 = d.classes[last].1.with(&Tally::one(s));
            let day = days.of(s.at());
            match d.days.iter_mut().rev().find(|x| x.0 == day) { Some(x) => x.2 += 1, None => d.days.push((day, s.at(), 1)) }
        }
        d
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<i64>,
    /// "playground" (the timer) or "training".
    pub mode: String,
    #[serde(default)]
    pub case_ids: Vec<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default = "cube")]
    pub puzzle_id: Word,
    #[serde(default = "standard")]
    pub solve_mode: Word,
    #[serde(default = "normal")]
    pub scramble_type: Word,
    pub created_at: Stamp,
}

/// The ids a block of sessions goes from and to.
impl Row for Session {
    type Id = i64;
    type Digest = (i64, i64);
    fn id(&self) -> i64 { self.id }
    fn digest(rows: &[Session]) -> (i64, i64) { rows.iter().fold((i64::MAX, i64::MIN), |(a, b), s| (a.min(s.id), b.max(s.id))) }
    fn may_hold(d: &(i64, i64), id: &i64) -> bool { (d.0..=d.1).contains(id) }
}

impl Session {
    pub fn context(&self) -> Context { Context::new(&self.puzzle_id, &self.solve_mode, &self.scramble_type) }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub username: String,
    #[serde(rename = "isGuest", default)]
    pub is_guest: bool,
    #[serde(rename = "createdAt", default)]
    pub created_at: String,
    #[serde(rename = "wcaId", default)]
    pub wca_id: Option<String>,
}

/// A change waiting to reach the server: the API call it becomes, and the local row it is about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Op {
    pub id: String,
    /// session, session-name, solve, penalty, comment, solution, delete, learned, learning-order, journey.
    pub kind: String,
    pub local: i64,
    pub body: Value,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// It was handed to the network: the server may have it, whatever came back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sent: bool,
}

impl Op {
    /// Whether the server may know of it: not before it was sent, nor once it was refused.
    fn may_be_there(&self) -> bool { self.sent && self.error.is_none() }
}

impl Row for Op {
    type Id = String;
    type Digest = ();
    fn id(&self) -> String { self.id.clone() }
    fn digest(_: &[Op]) {}
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub context: Context,
    /// The scramble type each puzzle was last practised with on the timer.
    pub inspection: bool,
    pub language: String,
    /// The server the account lives on.
    pub server: String,
    /// The timer: hold this long before it starts (ms); the time shown while running (or a placeholder).
    pub hold_ms: u64,
    pub hide_running: bool,
    /// Sounds at the inspection's 8 and 12 seconds.
    pub inspection_voice: bool,
    /// The training: how the cases come (random, the least practised first, the slowest first, due for review).
    pub training_order: String,
    pub training_cases: BTreeMap<String, Vec<String>>,
    /// Cube colours, the default scheme otherwise (white top, green front).
    pub cube_colours: Option<[String; 6]>,
    pub smart_cube: Option<String>,
    pub reminders: bool,
    pub onboarded: bool,
    /// Where each page was left (the method shown, the set chosen…), by key.
    pub prefs: Prefs,
    /// The training modules made here.
    pub modules: Vec<crate::modules::Module>,
    /// The trainings made here, each of several modules.
    pub trainings: Vec<crate::modules::Training>,
    /// Which of all this, chosen to train, the account has too (choices.rs).
    pub agreed: crate::choices::Agreed,
    /// The module running, or being edited: its settings stand over the training's own.
    #[serde(skip)]
    pub module: Option<crate::modules::Module>,
}

/// Where each page was left: kept whole before each message, for the page it may leave.
pub type Prefs = Shared<BTreeMap<String, String>>;

impl Settings {
    pub fn pref(&self, key: &str) -> Option<&str> {
        if let Some(m) = self.module.as_ref().filter(|_| crate::modules::owns(key)) { return m.prefs.get(key).map(String::as_str) }
        self.prefs.get(key).map(String::as_str)
    }
    pub fn set_pref(&mut self, key: &str, value: impl Into<String>) {
        let prefs = match &mut self.module { Some(m) if crate::modules::owns(key) => &mut m.prefs, _ => &mut self.prefs };
        prefs.insert(key.into(), value.into());
    }

    /// How the training's cases come.
    pub fn order(&self) -> &str { if self.module.is_some() { self.pref("training.order").unwrap_or("random") } else { &self.training_order } }
    pub fn set_order(&mut self, order: impl Into<String>) { if self.module.is_some() { self.set_pref("training.order", order) } else { self.training_order = order.into() } }

    /// The cases chosen to train, learned or not.
    pub fn picked(&self) -> &[String] { self.module.as_ref().map(|m| &m.cases).or_else(|| self.training_cases.get("picked")).map_or(&[], Vec::as_slice) }
    pub fn picked_mut(&mut self) -> &mut Vec<String> { match &mut self.module { Some(m) => &mut m.cases, None => self.training_cases.entry("picked".into()).or_default() } }
    pub fn set_picked(&mut self, cases: Vec<String>) { *self.picked_mut() = cases }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            context: Context::default(),
            inspection: false,
            language: String::new(),
            server: "https://cubix.vitrixxl.fr".into(),
            hold_ms: 300,
            hide_running: false,
            inspection_voice: false,
            training_order: "random".into(),
            training_cases: BTreeMap::new(),
            cube_colours: None,
            smart_cube: None,
            reminders: false,
            onboarded: false,
            prefs: Prefs::default(),
            modules: Vec::new(),
            trainings: Vec::new(),
            agreed: Default::default(),
            module: None,
        }
    }
}

/// What an account signed out of leaves here, for when it signs in again, of what its server does not have: the changes
/// not gone up yet, with the rows they are about, and what is kept on this device alone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Left {
    pub sessions: Vec<Session>,
    pub solves: Vec<Solve>,
    pub outbox: Vec<Op>,
    pub routine: BTreeMap<i64, crate::routine::Day>,
    pub recognition: Vec<crate::training::RecogSession>,
}

/// A copy costs next to nothing (rows.rs): one is given to whatever works away from the interface.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub settings: Shared<Settings>,
    pub user: Option<User>,
    pub token: Option<String>,
    /// Oldest first.
    pub sessions: Rows<Session>,
    /// Oldest first (by `created_at`, then as they came).
    pub solves: Rows<Solve>,
    /// Learned cases and the algorithms they were learned with (empty: none chosen).
    pub learned: Shared<BTreeMap<String, Vec<String>>>,
    /// The daily training, by local day (kept on this device).
    pub routine: Shared<BTreeMap<i64, crate::routine::Day>>,
    /// The recognition sessions, oldest first (kept on this device, as the daily training).
    pub recognition: Rows<crate::training::RecogSession>,
    /// The order of the learning groups of each track (F2L, OLL, PLL).
    pub group_order: Shared<BTreeMap<String, Vec<String>>>,
    /// The account's personal entries (the onboarding's answers, what it chose to train…), by key.
    pub journey: Shared<BTreeMap<String, Value>>,
    pub outbox: Rows<Op>,
    pub cursor: i64,
    /// What each account signed out of here left, by its id.
    #[serde(skip_serializing_if = "nobody")]
    pub left: Shared<BTreeMap<String, Left>>,
    /// The current timer session of each context, by its key. A session lasts while the app is used: opened again after
    /// five minutes (`AWAY`), another starts; two devices open at once each keep their own.
    #[serde(skip)]
    pub current: BTreeMap<String, i64>,
    pub(crate) next: i64,
    /// The first journal to read after this file (keep.rs); 0 in a file a version without journals wrote.
    #[serde(skip_serializing_if = "none")]
    pub(crate) journal: u64,
    #[serde(skip)]
    pub(crate) keeper: crate::keep::Keeper,
    #[serde(skip)]
    pub revision: u64,
}

fn none(n: &u64) -> bool { *n == 0 }
fn nobody(left: &Shared<BTreeMap<String, Left>>) -> bool { left.is_empty() }

pub fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) }

/// A fresh identifier for an operation, unique enough across devices.
fn op_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(now_ms());
    let a = h.finish();
    h.write_u64(a);
    format!("{:016x}{:016x}", a, h.finish())
}

/// Where the app keeps its file: `QBIX_DATA_DIR`, or the user's data directory.
pub fn default_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("QBIX_DATA_DIR") { return dir.into() }
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")));
    base.unwrap_or_else(|| ".".into()).join("qbix")
}

/// How long the app is away, closed or out of sight, before what is timed next is another session, in milliseconds.
pub const AWAY: u64 = 5 * 60 * 1000;
const USED: &str = "timer.used";

pub fn context_key(c: &Context) -> String { format!("{}:{}:{}", c.puzzle, c.solve_mode, c.scramble_type) }

/// A text as the server takes it: longer, it would refuse the row it is in.
fn cut(text: Option<String>, most: usize) -> Option<String> { text.map(|t| t.trim().chars().take(most).collect::<String>()).filter(|t| !t.is_empty()) }
fn named(name: Option<String>) -> Option<String> { cut(name, 60) }
fn commented(comment: Option<String>) -> Option<String> { cut(comment, 500) }

/// What a new solve holds besides its time.
#[derive(Clone, Debug, Default)]
pub struct NewSolve {
    pub time_ms: u64,
    pub penalty: Penalty,
    pub scramble: Option<String>,
    pub case_id: Option<String>,
    pub memo_ms: Option<u64>,
    pub splits: Option<Vec<u64>>,
    pub moves: Option<u32>,
    pub cubes: Option<(u32, u32)>,
    pub solution: Option<String>,
    pub comment: Option<String>,
    pub at: Option<i64>,
}

impl Store {
    /// Reads the store in `dir`, or starts an empty one there; a file it cannot read is kept aside, not overwritten.
    pub fn open(dir: &Path) -> Self { crate::keep::open(dir) }

    /// From the file's bytes. The solves, nearly all of it, are read by as many threads as there are cores: they are cut
    /// where a row ends and the next begins, which no text of a row can look like (its quotes are escaped).
    pub(crate) fn read(bytes: &[u8]) -> Option<Self> {
        let mut store = Self::read_apart(bytes).or_else(|| serde_json::from_slice(bytes).ok())?;
        // Kept in time by every version, but for one written by hand or by a clock gone wrong.
        if !store.solves.iter().is_sorted_by_key(|s| s.created_at) {
            let mut all: Vec<Solve> = store.solves.iter().cloned().collect();
            all.sort_by_key(|s| s.created_at);
            store.solves = all.into_iter().collect();
        }
        Some(store)
    }

    /// What can be read of a file that holds something this version does not know (a newer one's, a row gone wrong): what
    /// cannot is left out, a field or one row of a list, and the account's rows are asked for again.
    pub(crate) fn read_some(bytes: &[u8]) -> Option<Self> {
        let Value::Object(all) = serde_json::from_slice(bytes).ok()? else { return None };
        let fits = |name: &str, v: &Value| serde_json::from_value::<Store>(json!({ name: v })).is_ok();
        let kept = all.into_iter().filter_map(|(name, v)| {
            let v = match v {
                v if fits(&name, &v) => v,
                Value::Array(rows) => rows.into_iter().filter(|r| fits(&name, &json!([r]))).collect(),
                Value::Object(parts) => Value::Object(parts.into_iter().filter(|(k, p)| fits(&name, &json!({ k: p }))).collect()),
                _ => return None,
            };
            fits(&name, &v).then_some((name, v))
        }).collect();
        let mut store: Store = serde_json::from_value(Value::Object(kept)).ok()?;
        store.cursor = 0;
        Some(store)
    }

    pub(crate) fn read_apart(bytes: &[u8]) -> Option<Self> {
        const NEXT: &[u8] = br#"},{"id":"#;
        let first = |part: &[u8], what: &[u8]| part.windows(what.len()).position(|w| w == what);
        if bytes.len() < 200_000 { return None }
        let from = first(bytes, br#""solves":[{"#)? + 10;
        // Its end: from the file's, where little follows it.
        let to = from + bytes[from..].windows(11).rposition(|w| w == br#"],"learned""#)?;
        let n = crate::host::cores();
        let mut cuts = vec![from];
        for i in 1..n {
            let at = from + (to - from) * i / n;
            if let Some(end) = first(&bytes[at..to], NEXT) && at + end + 1 > cuts[cuts.len() - 1] { cuts.push(at + end + 1) }
        }
        cuts.push(to);
        let rows = |mut part: &[u8]| -> Option<Vec<Solve>> {
            let mut out = Vec::with_capacity(part.len() / 300);
            while !part.is_empty() {
                // Every part but the first begins with the comma after the last row before it.
                part = part.strip_prefix(b",").unwrap_or(part);
                let mut row = serde_json::Deserializer::from_slice(part).into_iter::<Solve>();
                out.push(row.next()?.ok()?);
                part = &part[row.byte_offset()..];
                if !part.is_empty() && part[0] != b',' { return None }
            }
            Some(out)
        };
        let rest = [&bytes[..from], &bytes[to..]].concat();
        let (parts, store) = std::thread::scope(|t| {
            let threads: Vec<_> = cuts.windows(2).map(|c| t.spawn(|| rows(&bytes[c[0]..c[1]]).map(|part| {
                let part = Rows::of([part]);
                // What is asked of them first, worked out here too.
                part.digests().for_each(drop);
                part
            }))).collect();
            let store: Option<Store> = serde_json::from_slice(&rest).ok();
            (threads.into_iter().map(|t| t.join().ok().flatten()).collect::<Option<Vec<_>>>(), store)
        });
        let mut store = store.filter(|s| s.solves.is_empty())?;
        store.solves = Rows::join(parts?);
        Some(store)
    }

    /// A store kept in memory only (tests, previews).
    pub fn memory() -> Self { Self::default() }

    /// Has it written, away from the interface: nothing waits, and nothing is lost if the app is killed the moment after
    /// (keep.rs). What could not be written is told through `on_trouble`.
    pub fn save(&mut self) {
        self.revision += 1;
        self.keeper.changed(self);
    }

    /// What there is to work figures out of, but the settings: the same numbers as long as nothing of it changed.
    pub fn state(&self) -> [u64; 7] { [self.solves.version(), self.sessions.version(), self.learned.version(), self.recognition.version(), self.routine.version(), self.group_order.version(), self.journey.version()] }

    /// Waits until everything is in the file.
    pub fn flush(&self) -> std::io::Result<()> { self.keeper.flush() }

    /// The app leaves the screen, and may be ended there without a word: the file is written now rather than soon.
    pub fn rest(&self) { self.keeper.rest() }

    /// Whom to tell what could not be written, from the thread that tried.
    pub fn on_trouble(&self, tell: impl Fn(std::io::Error) + Send + 'static) { self.keeper.on_trouble(Box::new(tell)) }

    pub fn signed_in(&self) -> bool { self.user.as_ref().is_some_and(|u| !u.is_guest) && self.token.is_some() }

    fn id(&mut self) -> i64 {
        self.next += 1;
        -self.next
    }

    fn queue(&mut self, kind: &str, local: i64, body: Value) { self.queue_at(kind, local, body, Stamp::now()) }

    /// A row goes up with the moment it was made, which the server gives it: a solve of last month stays last month's.
    fn queue_session(&mut self, s: &Session) { self.queue_at("session", s.id, Self::session_body(s), s.created_at) }
    pub(crate) fn queue_solve(&mut self, s: &Solve) { self.queue_at("solve", s.id, Self::solve_body(s), s.created_at) }

    fn queue_at(&mut self, kind: &str, local: i64, body: Value, at: Stamp) {
        if !self.signed_in() { return }
        // Only the latest learning mark of a case, order of a track or entry of a key needs to go up.
        let same = |op: &Op| match kind {
            "learned" => op.kind == kind && op.error.is_none() && op.body["caseId"] == body["caseId"],
            "learning-order" => op.kind == kind && op.body["track"] == body["track"],
            "journey" => op.kind == kind && op.body["key"] == body["key"],
            _ => false,
        };
        if matches!(kind, "learned" | "learning-order" | "journey") { self.outbox.retain(|op| !same(op)) }
        self.outbox.push(Op { id: op_id(), kind: kind.into(), local, body, created_at: crate::date::iso(at.0), error: None, sent: false });
    }

    fn session_body(s: &Session) -> Value {
        let mut body = json!({ "mode": s.mode, "caseIds": s.case_ids, "puzzle": s.puzzle_id, "solveMode": s.solve_mode, "scrambleType": s.scramble_type });
        if let Some(name) = &s.name { body["name"] = json!(name) }
        body
    }

    fn solve_body(s: &Solve) -> Value {
        let mut body = json!({ "sessionId": s.session_id, "caseId": s.case_id, "timeMs": s.time_ms, "penalty": s.penalty, "scramble": s.scramble, "comment": s.comment, "puzzle": s.puzzle_id, "solveMode": s.solve_mode, "scrambleType": s.scramble_type });
        if let Some(v) = &s.solution { body["solution"] = json!(v) }
        if let Some(v) = s.memo_ms { body["memoMs"] = json!(v) }
        if let Some(v) = &s.splits { body["splits"] = json!(v) }
        if let Some(v) = s.moves { body["moves"] = json!(v) }
        if let (Some(a), Some(b)) = (s.cubes_solved, s.cubes_attempted) {
            body["cubesSolved"] = json!(a);
            body["cubesAttempted"] = json!(b);
        }
        body
    }

    /// A new session of `mode` for `context`, made the current one of its context when it is the timer's.
    pub fn new_session(&mut self, mode: &str, context: &Context, case_ids: Vec<String>, name: Option<String>) -> i64 {
        let (id, name) = (self.id(), named(name));
        let session = Session { id, server_id: None, mode: mode.into(), case_ids, name, puzzle_id: Word::new(&context.puzzle), solve_mode: Word::new(&context.solve_mode), scramble_type: Word::new(&context.scramble_type), created_at: Stamp::now() };
        self.queue_session(&session);
        self.sessions.push(session);
        if mode == "playground" { self.current.insert(context_key(context), id); }
        id
    }

    /// A session that was lost, there again as it was but for its number.
    pub(crate) fn session_again(&mut self, lost: &Session) -> i64 {
        let session = Session { id: self.id(), server_id: None, ..lost.clone() };
        let id = session.id;
        self.queue_session(&session);
        self.sessions.insert(self.sessions.partition_point(|x| x.created_at <= session.created_at), session);
        id
    }

    /// Says that the app is used at `now`, and which sessions are on: the next launch takes them up (`take_up`) if it comes
    /// soon enough.
    pub fn used(&mut self, now: u64) { self.settings.set_pref(USED, json!({ "at": now, "sessions": self.current }).to_string()) }

    /// The app opens at `now`: the sessions left are on again, unless it was away too long.
    pub fn take_up(&mut self, now: u64) {
        #[derive(Deserialize)]
        struct Used { at: u64, sessions: BTreeMap<String, i64> }
        let Some(Used { at, sessions }) = self.settings.pref(USED).and_then(|s| serde_json::from_str(s).ok()) else { return };
        // Ended without a word, it was still used when its last solve was made.
        let last = sessions.values().filter_map(|s| self.solves_of(*s).next_back()).map(|s| s.at().max(0) as u64).max().unwrap_or(0);
        if now.saturating_sub(at.max(last)) < AWAY { self.current = sessions }
    }

    /// The timer session of `context` solves go to: this run's, made with its first solve.
    pub fn session(&mut self, context: &Context) -> i64 {
        match self.current_session(context) {
            Some(id) => id,
            None => self.new_session("playground", context, vec![], None),
        }
    }

    /// The timer session of `context` shown now: this run's; None before its first solve.
    pub fn current_session(&self, context: &Context) -> Option<i64> { self.current.get(&context_key(context)).copied().filter(|id| self.session_row(*id).is_some()) }

    pub fn sessions_of<'a>(&'a self, mode: &'a str, context: &'a Context) -> impl DoubleEndedIterator<Item = &'a Session> {
        let of = Class::of(context);
        self.sessions.iter().filter(move |s| s.mode == mode && s.puzzle_id == of.puzzle && s.solve_mode == of.solve_mode && s.scramble_type == of.scramble_type)
    }

    pub fn rename_session(&mut self, id: i64, name: Option<String>) {
        let name = named(name);
        if let Some(s) = self.sessions.find_mut(&id) {
            s.name = name.clone();
            self.queue("session-name", id, json!({ "name": name }));
        }
    }

    pub fn add(&mut self, session: Option<i64>, context: &Context, new: NewSolve) -> i64 {
        let id = self.id();
        let now = Stamp::now();
        // The clock was put back since the last one: what is timed now still comes after it.
        let last = self.solves.last().map_or(0, |s| s.created_at.0);
        let at = new.at.map_or(if (1..86_400_000).contains(&(last - now.0)) { Stamp(last + 1) } else { now }, Stamp);
        // Where phases end that are not in order, or not within the solve, are not kept: a file may say anything, and the
        // server refuses the whole solve for them.
        let splits = new.splits.filter(|s| (1..=7).contains(&s.len()) && s[0] > 0 && s.is_sorted_by(|a, b| a < b) && s[s.len() - 1] < new.time_ms);
        let solve = Solve {
            id,
            server_id: None,
            session_id: session,
            case_id: new.case_id.as_deref().map(Word::new),
            time_ms: new.time_ms,
            penalty: new.penalty,
            scramble: new.scramble,
            comment: commented(new.comment),
            solution: new.solution.filter(|s| s.chars().count() <= 10_000),
            memo_ms: new.memo_ms.map(|m| m.min(new.time_ms)),
            splits,
            moves: new.moves,
            cubes_solved: new.cubes.map(|c| c.0),
            cubes_attempted: new.cubes.map(|c| c.1),
            puzzle_id: Word::new(&context.puzzle),
            solve_mode: Word::new(&context.solve_mode),
            scramble_type: Word::new(&context.scramble_type),
            created_at: at,
        };
        self.queue_solve(&solve);
        self.insert(solve);
        id
    }

    /// Puts a solve in its place in time.
    pub fn insert(&mut self, solve: Solve) {
        let i = self.solves.partition_point(|s| s.created_at <= solve.created_at);
        self.solves.insert(i, solve);
    }

    /// Where the solve `id`, made at `at`, is: they are in the order they were made in.
    pub fn place_of(&self, id: i64, at: Stamp) -> Option<usize> {
        let from = self.solves.partition_point(|s| s.created_at < at);
        (from..self.solves.len()).map_while(|i| Some((i, self.solves.get(i).filter(|s| s.created_at == at)?.id))).find(|s| s.1 == id).map(|s| s.0).or_else(|| self.solves.place(&id))
    }

    pub fn session_row(&self, id: i64) -> Option<&Session> { self.sessions.find(&id) }

    /// The solves of a session, oldest first.
    pub fn solves_of(&self, session: i64) -> impl DoubleEndedIterator<Item = &Solve> { self.solves.within(move |d| d.sessions.contains(&session)).filter(move |s| s.session_id == Some(session)) }

    /// Every solve of a context (the timer's and the training's apart), oldest first.
    pub fn solves_in(&self, context: &Context) -> impl DoubleEndedIterator<Item = &Solve> {
        let class = Class::of(context);
        self.solves.within(move |d| d.classes.iter().any(|c| c.0.beside(class))).filter(move |s| s.class().beside(class))
    }

    /// Every try of a case, oldest first.
    pub fn solves_on(&self, case: &str) -> impl DoubleEndedIterator<Item = &Solve> {
        let case = Word::new(case);
        self.solves.within(move |d| d.cases.contains(&case)).filter(move |s| s.case_id == Some(case) && s.solve_mode == "standard")
    }

    /// The solves of the classes said, summed up: none of them is read for it.
    pub fn tally(&self, of: impl Fn(Class) -> bool) -> Tally { self.solves.digests().flat_map(|d| &d.classes).filter(|c| of(c.0)).fold(Tally::default(), |all, c| all.with(&c.1)) }

    /// The solves of a context summed up, as `solves_in` gives them.
    pub fn tally_in(&self, context: &Context) -> Tally {
        let class = Class::of(context);
        self.tally(move |c| c.beside(class))
    }

    /// Each session's solves summed up, with when its first was.
    pub fn by_session(&self) -> HashMap<i64, (Tally, i64)> {
        let mut by: HashMap<i64, (Tally, i64)> = HashMap::new();
        for s in &self.solves {
            if let Some(id) = s.session_id {
                let t = by.entry(id).or_insert((Tally::default(), s.at()));
                t.0 = t.0.with(&Tally::one(s));
            }
        }
        by
    }

    /// The `n`th solve of the classes said, from the first (1): the others' blocks are counted, not read.
    pub fn nth(&self, n: usize, of: impl Fn(Class) -> bool) -> Option<&Solve> {
        let mut left = n;
        self.solves.blocks().find_map(|(d, rows)| {
            let here: usize = d.classes.iter().filter(|c| of(c.0)).map(|c| c.1.count).sum();
            if here < left {
                left -= here;
                return None;
            }
            rows.iter().filter(|s| of(s.class())).nth(left - 1)
        })
    }

    /// The first solve of a class under `ms`: the blocks whose best is not are passed over.
    pub fn first_under(&self, class: Class, ms: f64) -> Option<&Solve> { self.solves.within(move |d| d.classes.iter().any(|c| c.0 == class && c.1.best < ms)).find(|s| s.class() == class && s.value().is_some_and(|v| v < ms)) }

    /// How the record of a class came down: each solve that beat all those before it.
    pub fn records(&self, class: Class) -> Vec<&Solve> {
        let (mut best, mut out) = (f64::INFINITY, vec![]);
        for (d, rows) in self.solves.blocks() {
            if !d.classes.iter().any(|c| c.0 == class && c.1.best < best) { continue }
            for s in rows.iter().filter(|s| s.class() == class) {
                if let Some(v) = s.value().filter(|v| *v < best) {
                    best = v;
                    out.push(s);
                }
            }
        }
        out
    }

    /// The local days practised, in order: each its first solve's moment and how many it has.
    pub fn days(&self) -> Vec<(i64, i64, usize)> {
        let mut all: Vec<(i64, i64, usize)> = self.solves.digests().flat_map(|d| d.days.iter().copied()).collect();
        // Stable: a day cut between two blocks keeps its first moment.
        all.sort_by_key(|d| d.0);
        all.dedup_by(|b, a| a.0 == b.0 && { a.2 += b.2; true });
        all
    }

    pub fn get(&self, id: i64) -> Option<&Solve> { self.solves.find(&id) }

    fn get_mut(&mut self, id: i64) -> Option<&mut Solve> { self.solves.find_mut(&id) }

    pub fn set_penalty(&mut self, id: i64, penalty: Penalty) {
        if let Some(s) = self.get_mut(id) {
            s.penalty = penalty;
            self.queue("penalty", id, json!({ "penalty": penalty }));
        }
    }

    pub fn set_comment(&mut self, id: i64, comment: Option<String>) {
        let comment = commented(comment);
        if let Some(s) = self.get_mut(id) {
            s.comment = comment.clone();
            self.queue("comment", id, json!({ "comment": comment }));
        }
    }

    pub fn set_solution(&mut self, id: i64, solution: Option<String>) {
        if let Some(s) = self.get_mut(id) {
            s.solution = solution.clone();
            self.queue("solution", id, json!({ "solution": solution }));
        }
    }

    pub fn remove(&mut self, id: i64) -> Option<Solve> {
        let solve = self.solves.remove(self.solves.place(&id)?);
        self.gone(&[(id, solve.server_id)]);
        Some(solve)
    }

    /// The solves taken out of the store, by their ids here and on the server, go from there too.
    fn gone(&mut self, solves: &[(i64, Option<i64>)]) {
        let ids: HashSet<i64> = solves.iter().map(|s| s.0).collect();
        // One the server cannot have just leaves the outbox. One that is going up, or went up without an answer, goes on:
        // its deletion follows, once the server has said its id.
        let never: HashSet<i64> = self.outbox.iter().filter(|op| op.kind == "solve" && ids.contains(&op.local) && !op.may_be_there()).map(|op| op.local).collect();
        if !never.is_empty() { self.outbox.retain(|op| !never.contains(&op.local)) }
        for (id, server) in solves.iter().filter(|s| !never.contains(&s.0)) { self.queue("delete", *id, json!(server.or((*id > 0).then_some(*id)))) }
    }

    /// Puts back a removed solve.
    pub fn restore(&mut self, mut solve: Solve) {
        let id = solve.id;
        if self.outbox.iter().any(|op| op.local == id && op.kind == "delete" && op.body.is_null()) {
            // Its deletion still waits for the solve to have gone up: it is called off.
            self.outbox.retain(|op| !(op.local == id && op.kind == "delete"));
        } else if self.signed_in() {
            // The server deleted it, or is about to: it comes back as another solve, which that deletion is not about.
            (solve.id, solve.server_id) = (self.id(), None);
            self.queue_solve(&solve);
        }
        // Back in its place, before the solves made in the same millisecond after it.
        let i = self.solves.partition_point(|s| s.created_at < solve.created_at);
        self.solves.insert(i, solve);
    }

    pub fn delete_session(&mut self, id: i64) {
        let solves: Vec<(i64, Option<i64>)> = self.solves_of(id).map(|s| (s.id, s.server_id)).collect();
        self.solves.retain(|s| s.session_id != Some(id));
        self.gone(&solves);
        self.outbox.retain(|op| !(op.local == id && matches!(op.kind.as_str(), "session" | "session-name") && !op.may_be_there()));
        self.sessions.retain(|s| s.id != id);
        self.current.retain(|_, v| *v != id);
    }

    pub fn is_learned(&self, case: &str) -> bool { self.learned.contains_key(case) }

    pub fn set_learned(&mut self, case: &str, learned: bool, algs: Vec<String>) {
        if learned { self.learned.insert(case.into(), algs.clone()); } else { self.learned.remove(case); }
        let mut body = json!({ "caseId": case, "learned": learned });
        if learned && !algs.is_empty() { body["algs"] = json!(algs) }
        self.queue("learned", 0, body);
    }

    pub fn set_group_order(&mut self, track: &str, groups: Vec<String>) {
        self.group_order.insert(track.into(), groups.clone());
        self.queue("learning-order", 0, json!({ "track": track, "groups": groups }));
    }

    pub fn set_journey(&mut self, key: &str, value: Value) {
        self.journey.insert(key.into(), value.clone());
        self.queue("journey", 0, json!({ "key": key, "value": value }));
    }

    /// An account signed in: the guest's rows go up with it, and the account's come down at the next pull.
    pub fn sign_in(&mut self, user: User, token: String) {
        if self.signed_in() && self.user.as_ref().is_some_and(|u| u.id != user.id) { self.sign_out() }
        let left = if self.left.contains_key(&user.id) { self.left.remove(&user.id) } else { None };
        self.user = Some(user);
        self.token = Some(token);
        if let Some(left) = left { self.back(left) }
        // The guest's sessions first: their solves refer to them.
        let queued: HashSet<i64> = self.outbox.iter().map(|op| op.local).collect();
        for s in self.sessions.clone().iter().filter(|s| s.server_id.is_none() && !queued.contains(&s.id)) { self.queue_session(s) }
        for s in self.solves.clone().iter().filter(|s| s.server_id.is_none() && !queued.contains(&s.id)) { self.queue_solve(s) }
        let learned: Vec<(String, Vec<String>)> = self.learned.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (case, algs) in learned {
            self.set_learned(&case, true, algs);
        }
    }

    /// What an account left when it signed out is here again.
    fn back(&mut self, left: Left) {
        for s in left.sessions {
            let i = self.sessions.partition_point(|x| x.created_at <= s.created_at);
            self.sessions.insert(i, s);
        }
        for s in left.solves { self.insert(s) }
        for op in left.outbox { self.outbox.push(op) }
        for (day, done) in left.routine { self.routine.entry(day).or_insert(done); }
        for r in left.recognition {
            let i = self.recognition.partition_point(|x| x.at <= r.at);
            self.recognition.insert(i, r);
        }
    }

    /// What the server does not have of this account.
    fn leaving(&self) -> Left {
        let about: HashSet<i64> = self.outbox.iter().map(|op| op.local).collect();
        let solves: Vec<Solve> = self.solves.iter().filter(|s| s.server_id.is_none() || about.contains(&s.id)).cloned().collect();
        let of: HashSet<i64> = solves.iter().filter_map(|s| s.session_id).collect();
        Left {
            sessions: self.sessions.iter().filter(|s| s.server_id.is_none() || about.contains(&s.id) || of.contains(&s.id)).cloned().collect(),
            solves,
            outbox: self.outbox.iter().cloned().collect(),
            routine: BTreeMap::clone(&self.routine),
            recognition: self.recognition.iter().cloned().collect(),
        }
    }

    fn clear_account(&mut self) {
        self.sessions.clear();
        self.solves.clear();
        self.learned.clear();
        self.routine.clear();
        self.recognition.clear();
        self.group_order.clear();
        self.journey.clear();
        self.outbox.clear();
        self.current.clear();
        self.cursor = 0;
    }

    /// Signs out: the account's rows leave the device (they are on the server), the settings stay. What is not there is
    /// put aside for when it signs in again.
    pub fn sign_out(&mut self) {
        if self.signed_in() && let Some(id) = self.user.as_ref().map(|u| u.id.clone()) {
            let left = self.leaving();
            if left != Left::default() { self.left.insert(id, left); }
        }
        self.forget();
    }

    /// The account is no more: nothing of it stays.
    pub fn forget(&mut self) {
        self.user = None;
        self.token = None;
        self.clear_account();
    }

    // The synchronisation's side (sync.rs drives the network).

    pub fn server_session(&self, local: Option<i64>) -> Option<Option<i64>> {
        match local {
            None => Some(None),
            Some(id) => self.session_row(id).map_or(if id > 0 { Some(Some(id)) } else { None }, |s| s.server_id.map(Some)),
        }
    }

    pub fn server_solve(&self, local: i64) -> Option<i64> { self.get(local).and_then(|s| s.server_id) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_goes_on_for_five_minutes() {
        let c = Context::new("333", "standard", "normal");
        let mut s = Store::default();
        let id = s.session(&c);
        s.used(1_000_000);
        let opened = |now: u64| {
            let mut next = s.clone();
            next.current.clear();
            next.take_up(now);
            next.current_session(&c)
        };
        assert_eq!(opened(1_000_000 + AWAY - 1), Some(id));
        assert_eq!(opened(1_000_000 + AWAY), None);
        // Ended without a word, its last solve says how late it was used.
        s.add(Some(id), &c, NewSolve { time_ms: 9000, at: Some(1_500_000), ..Default::default() });
        let mut next = s.clone();
        next.current.clear();
        next.take_up(1_500_000 + AWAY - 1);
        assert_eq!(next.current_session(&c), Some(id));
    }

    #[test]
    fn round_trips_and_undoes() {
        let dir = std::env::temp_dir().join(format!("qbix-store-{}", now_ms()));
        let mut s = Store::open(&dir);
        let c = Context::default();
        let session = s.session(&c);
        let a = s.add(Some(session), &c, NewSolve { time_ms: 12_340, scramble: Some("R U".into()), ..Default::default() });
        let b = s.add(Some(session), &c, NewSolve { time_ms: 11_000, penalty: Penalty::Plus2, ..Default::default() });
        let removed = s.remove(a).unwrap();
        s.restore(removed);
        assert_eq!(s.solves_of(session).map(|x| x.id).collect::<Vec<_>>(), [a, b]);
        s.save();
        s.flush().unwrap();
        let back = Store::open(&dir);
        assert_eq!(back.solves.len(), 2);
        assert_eq!(back.get(b).unwrap().penalty, Penalty::Plus2);
        assert_eq!(back.get(b).unwrap().value(), Some(13_000.0));
        assert!(back.outbox.is_empty(), "a guest queues nothing");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_guest_goes_up_on_sign_in() {
        let mut s = Store::memory();
        let c = Context::default();
        let session = s.session(&c);
        s.add(Some(session), &c, NewSolve { time_ms: 9_000, ..Default::default() });
        s.sign_in(User { id: "u".into(), username: "dev".into(), is_guest: false, created_at: String::new(), wca_id: None }, "t".into());
        assert_eq!(s.outbox.iter().map(|o| o.kind.as_str()).collect::<Vec<_>>(), ["session", "solve"]);
    }

    #[test]
    fn what_was_just_timed_is_the_last() {
        let (mut s, c) = (Store::memory(), Context::default());
        // The clock was two hours ahead, then was put right.
        s.add(None, &c, NewSolve { time_ms: 1000, at: Some(now_ms() as i64 + 7_200_000), ..Default::default() });
        let id = s.add(None, &c, NewSolve { time_ms: 2000, ..Default::default() });
        assert_eq!(s.solves.last().unwrap().id, id);
        // Years ahead, the dates are not dragged along.
        s.add(None, &c, NewSolve { time_ms: 1000, at: Some(now_ms() as i64 + 90_000_000_000), ..Default::default() });
        let id = s.add(None, &c, NewSolve { time_ms: 2000, ..Default::default() });
        assert!(s.get(id).unwrap().at() < now_ms() as i64 + 7_300_000);
    }

    #[test]
    fn a_session_deleted_takes_its_solves_out_of_the_outbox() {
        let (mut s, c) = (Store::memory(), Context::default());
        s.sign_in(User { id: "u".into(), username: "dev".into(), is_guest: false, created_at: String::new(), wca_id: None }, "t".into());
        let session = s.session(&c);
        for i in 0..600 { s.add(Some(session), &c, NewSolve { time_ms: 9000 + i, ..Default::default() }); }
        let kept = s.add(None, &c, NewSolve { time_ms: 1000, ..Default::default() });
        s.delete_session(session);
        assert_eq!((s.solves.len(), s.sessions.len(), s.outbox.iter().map(|o| o.local).collect::<Vec<_>>()), (1, 0, vec![kept]));
    }
}
