//! How the store is kept on the device, away from the interface.
//!
//! `qbix.json` holds everything, as every version of the app reads it. Writing it whole takes longer than a frame once
//! there are thousands of solves, and a solve must not wait for it: each change goes, alone, to a journal beside it
//! (`qbix-3.journal`, a line a change, on the disk within a millisecond). The file is written again, and the journal
//! thrown away, once that one is long, as the app leaves the screen and as it closes. Opened again, the app reads the
//! file, then the journals it does not hold yet: the one its `journal` names, and those after.
//!
//! A version of the app without journals reads the file alone, and writes it back without that name: the solves of a
//! journal left there are then added to it, if they are not there.
use crate::routine::Day;
use crate::rows::{Row, Rows, Shared};
use crate::store::{Left, Op, Session, Settings, Solve, Store, User, now_ms};
use crate::training::RecogSession;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What changed between two states of the store: a line of the journal. What is said twice comes to the same.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Change {
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    account: Option<(Option<User>, Option<String>)>,
    #[serde(skip_serializing_if = "Edit::none")]
    sessions: Edit<Session>,
    #[serde(skip_serializing_if = "Edit::none")]
    solves: Edit<Solve>,
    #[serde(skip_serializing_if = "Edit::none")]
    recognition: Edit<RecogSession>,
    #[serde(skip_serializing_if = "Edit::none")]
    outbox: Edit<Op>,
    #[serde(skip_serializing_if = "Option::is_none")]
    learned: Option<Shared<BTreeMap<String, Vec<String>>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    routine: Option<Shared<BTreeMap<i64, Day>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    group_order: Option<Shared<BTreeMap<String, Vec<String>>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    journey: Option<Shared<BTreeMap<String, Value>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    left: Option<Shared<BTreeMap<String, Left>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<i64>,
}

/// The rows of a list put in it (added, or altered) and out of it.
#[derive(Serialize, Deserialize)]
#[serde(bound(serialize = "T: Serialize", deserialize = "T: serde::de::DeserializeOwned"))]
struct Edit<T: Row> {
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    put: Vec<T>,
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    out: Vec<T::Id>,
}

impl<T: Row> Default for Edit<T> {
    fn default() -> Self { Edit { put: vec![], out: vec![] } }
}

impl<T: Row> Edit<T> {
    fn none(&self) -> bool { self.put.is_empty() && self.out.is_empty() }

    fn between(was: &Rows<T>, now: &Rows<T>) -> Self {
        let (put, before) = now.changes(was);
        let kept: HashSet<T::Id> = put.iter().map(|r| r.id()).collect();
        Edit { out: before.iter().map(|r| r.id()).filter(|id| !kept.contains(id)).collect(), put: put.into_iter().cloned().collect() }
    }

    /// Done to a list whose rows are in the order `after` says a new one comes after another: a row altered keeps its
    /// place, unless it moved in that order.
    fn apply(self, to: &mut Rows<T>, after: impl Fn(&T, &T) -> bool) {
        for id in &self.out {
            if let Some(i) = to.place(id) { to.remove(i); }
        }
        for row in self.put {
            match to.place(&row.id()) {
                Some(i) if to.get(i).is_some_and(|r| after(&row, r) && after(r, &row)) => if let Some(r) = to.get_mut(i) { *r = row },
                at => {
                    if let Some(i) = at { to.remove(i); }
                    to.insert(to.partition_point(|r| after(&row, r)), row);
                }
            }
        }
    }
}

impl Change {
    fn between(was: &Store, now: &Store) -> Change {
        fn part<T>(was: &Shared<T>, now: &Shared<T>) -> Option<Shared<T>> where Shared<T>: Clone { (was.version() != now.version()).then(|| now.clone()) }
        // The settings also hold what is not kept (the module running): changed there alone, they are the same.
        let settings = |s: &Settings| serde_json::to_value(s).unwrap_or_default();
        Change {
            settings: (was.settings.version() != now.settings.version()).then(|| settings(&now.settings)).filter(|v| *v != settings(&was.settings)),
            account: ((&was.user, &was.token) != (&now.user, &now.token)).then(|| (now.user.clone(), now.token.clone())),
            sessions: Edit::between(&was.sessions, &now.sessions),
            solves: Edit::between(&was.solves, &now.solves),
            recognition: Edit::between(&was.recognition, &now.recognition),
            outbox: Edit::between(&was.outbox, &now.outbox),
            learned: part(&was.learned, &now.learned),
            routine: part(&was.routine, &now.routine),
            group_order: part(&was.group_order, &now.group_order),
            journey: part(&was.journey, &now.journey),
            left: part(&was.left, &now.left),
            cursor: (was.cursor != now.cursor).then_some(now.cursor),
            next: (was.next != now.next).then_some(now.next),
        }
    }

    fn rows(&self) -> usize { self.sessions.put.len() + self.solves.put.len() + self.outbox.put.len() + self.recognition.put.len() + self.sessions.out.len() + self.solves.out.len() + self.outbox.out.len() }

    fn apply(self, s: &mut Store) {
        if let Some(v) = self.settings.and_then(|v| serde_json::from_value::<Settings>(v).ok()) { s.settings = v.into() }
        if let Some((user, token)) = self.account { (s.user, s.token) = (user, token) }
        self.sessions.apply(&mut s.sessions, |new, r| r.created_at <= new.created_at);
        self.solves.apply(&mut s.solves, |new, r| r.created_at <= new.created_at);
        self.recognition.apply(&mut s.recognition, |new, r| r.at <= new.at);
        self.outbox.apply(&mut s.outbox, |_, _| true);
        if let Some(v) = self.learned { s.learned = v }
        if let Some(v) = self.routine { s.routine = v }
        if let Some(v) = self.group_order { s.group_order = v }
        if let Some(v) = self.journey { s.journey = v }
        if let Some(v) = self.left { s.left = v }
        if let Some(v) = self.cursor { s.cursor = v }
        if let Some(v) = self.next { s.next = v }
    }
}

fn journal(dir: &Path, n: u64) -> PathBuf { dir.join(format!("qbix-{n}.journal")) }

/// The journals in the folder, the oldest first.
fn journals(dir: &Path) -> Vec<u64> {
    let mut all: Vec<u64> = fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| f.file_name().to_str()?.strip_prefix("qbix-")?.strip_suffix(".journal")?.parse().ok()).collect();
    all.sort_unstable();
    all
}

/// A journal's changes. A line cut short, by a disk that was full or a machine that stopped, is passed over: it was never
/// said to be kept.
fn read(dir: &Path, n: u64) -> Vec<Change> { fs::read(journal(dir, n)).unwrap_or_default().split(|b| *b == b'\n').filter(|l| !l.is_empty()).filter_map(|l| serde_json::from_slice(l).ok()).collect() }

/// The solves the journals hold and a file written since without them does not: they are added to it, as new ones where
/// their numbers were given to others.
fn rescue(store: &mut Store, changes: Vec<Change>) {
    let mut found = Store::default();
    for c in changes { c.apply(&mut found) }
    let there: HashSet<(i64, u64)> = store.solves.iter().map(|s| (s.at(), s.time_ms)).collect();
    for s in found.solves.iter().filter(|s| !there.contains(&(s.at(), s.time_ms))) {
        let mut s = s.clone();
        let same = |s: &Session| found.session_row(s.id).is_some_and(|f| f.created_at == s.created_at);
        // Its session if it is there, one made again if not.
        if let Some(id) = s.session_id && !store.session_row(id).is_some_and(same) && let Some(lost) = found.session_row(id) {
            s.session_id = Some(match store.sessions.iter().find(|x| x.created_at == lost.created_at) { Some(x) => x.id, None => store.session_again(lost) });
        }
        if s.id < 0 {
            store.next += 1;
            s.id = -store.next;
        }
        if s.server_id.is_none() { store.queue_solve(&s) }
        store.insert(s);
    }
}

pub(crate) fn open(dir: &Path) -> Store {
    let (tx, rx) = channel();
    let (mut store, desk) = load(dir, tx.clone());
    let thread = std::thread::Builder::new().name("keep".into()).spawn(move || desk.work(rx)).ok();
    store.keeper = Keeper(Some(Arc::new(Hand { tx: Mutex::new(tx), thread: Mutex::new(thread) })));
    store
}

/// The store as the folder has it, and what will write it there.
fn load(dir: &Path, tx: Sender<Say>) -> (Store, Desk) {
    let path = dir.join("qbix.json");
    let spare = || dir.join(format!("qbix.unreadable-{}.json", now_ms()));
    let aside = || { let _ = fs::rename(&path, spare()); };
    let mut partial = false;
    let read_file = match fs::read(&path) {
        Ok(bytes) => Store::read(&bytes).or_else(|| {
            // Kept whole beside what can be read of it, which takes its place at once.
            let some = Store::read_some(&bytes);
            match some { Some(_) => { partial = fs::copy(&path, spare()).is_ok(); } None => aside() }
            some
        }),
        Err(e) => {
            // There, but not to be read: kept aside too, for nothing is written over it.
            if e.kind() != ErrorKind::NotFound { aside() }
            None
        }
    };
    let (known, mut store) = (read_file.is_some(), read_file.unwrap_or_default());
    let all = journals(dir);
    let last = all.last().copied().unwrap_or(0).max(store.journal);
    let changes: Vec<Change> = all.iter().filter(|n| **n >= store.journal).flat_map(|n| read(dir, *n)).collect();
    let behind = !changes.is_empty();
    // A file without a journal's name is an older version's, written since the journals.
    if known && store.journal == 0 { rescue(&mut store, changes) } else { for c in changes { c.apply(&mut store) } }
    let mut desk = Desk { dir: dir.into(), kept: store.clone(), store: store.clone(), number: last + 1, open: None, unkept: false, behind, due: None, whole: None, pace: PAUSE, tell: None, untold: None, said: 0, tx };
    // The file soon holds what the journals did, and its journal's name.
    if behind || known && store.journal == 0 { desk.due = Some(Instant::now() + PAUSE) }
    if partial { desk.due = Some(Instant::now()) }
    (store, desk)
}

/// The folder kept for one app while it runs (`alone`).
pub struct Alone { _file: Option<File> }

/// Keeps the folder for this app, as long as what is returned is: two of them would each write the file as it has it,
/// without what the other did. None when another one has it, after `wait`: one being closed writes its file first. A
/// folder that cannot be locked is opened all the same.
pub fn alone(dir: &Path, wait: Duration) -> Option<Alone> {
    let until = Instant::now() + wait;
    let _ = fs::create_dir_all(dir);
    // Read as well, which nothing does: Windows locks no file opened to be added to alone.
    let Ok(file) = File::options().create(true).read(cfg!(windows)).append(true).open(dir.join("qbix.lock")) else { return Some(Alone { _file: None }) };
    loop {
        match file.try_lock() {
            Err(fs::TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            Err(fs::TryLockError::WouldBlock) => return None,
            done => return Some(Alone { _file: done.is_ok().then_some(file) }),
        }
    }
}

/// A journal past this length has the file written whole, soon after: hundreds of solves, still read in a moment as the
/// app opens. At each solve instead, years of them would be megabytes written again and again.
const LONG: u64 = 512 << 10;
/// How long after a change the file is written whole.
const PAUSE: Duration = Duration::from_secs(2);
/// More rows than this changed at once (an import, an account signed out of) go straight to the file.
const MANY: usize = 2000;

enum Say {
    Changed(Box<Store>),
    Trouble(Box<dyn Fn(io::Error) + Send>),
    /// The file is to be written now.
    Rest,
    Flush(Sender<io::Result<()>>),
    /// The thread writing the file is done.
    Written,
    Close,
}

/// The store's hold on the thread that writes it; none for its copies, and for a store in memory.
#[derive(Default)]
pub(crate) struct Keeper(Option<Arc<Hand>>);

struct Hand {
    tx: Mutex<Sender<Say>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Clone for Keeper {
    fn clone(&self) -> Self { Keeper(None) }
}
impl std::fmt::Debug for Keeper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("Keeper") }
}

impl Keeper {
    fn say(&self, say: Say) { if let Some(h) = &self.0 { let _ = h.tx.lock().unwrap_or_else(|e| e.into_inner()).send(say); } }
    pub fn changed(&self, store: &Store) { if self.0.is_some() { self.say(Say::Changed(Box::new(store.clone()))) } }
    pub fn rest(&self) { self.say(Say::Rest) }
    pub fn on_trouble(&self, tell: Box<dyn Fn(io::Error) + Send>) { self.say(Say::Trouble(tell)) }
    pub fn flush(&self) -> io::Result<()> {
        if self.0.is_none() { return Ok(()) }
        let (tx, rx) = channel();
        self.say(Say::Flush(tx));
        rx.recv().unwrap_or_else(|_| Err(io::Error::other("nothing writes the file any more")))
    }
}

/// The app closed: the file is written before the process ends.
impl Drop for Hand {
    fn drop(&mut self) {
        let _ = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(Say::Close);
        if let Some(t) = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take() { let _ = t.join(); }
    }
}

/// What the thread works on.
struct Desk {
    dir: PathBuf,
    /// The store as the disk has it, file and journals together, and as the app last gave it.
    kept: Store,
    store: Store,
    /// The journal written to: its number, and the file with its length once it has a line.
    number: u64,
    open: Option<(File, u64)>,
    /// A change could be put in no journal: only the file written whole keeps it.
    unkept: bool,
    /// The journals hold something the file does not; when it is to be written.
    behind: bool,
    due: Option<Instant>,
    /// The file being written: since when, and what is in it.
    whole: Option<(JoinHandle<io::Result<()>>, Instant, Store)>,
    /// How long to wait after a change: longer where writing takes long, for it to stay a small part of the time.
    pace: Duration,
    tell: Option<Box<dyn Fn(io::Error) + Send>>,
    untold: Option<io::Error>,
    /// The last of the store's states something was said of.
    said: u64,
    tx: Sender<Say>,
}

impl Desk {
    fn work(mut self, rx: Receiver<Say>) {
        let mut next: Option<Say> = None;
        loop {
            let say = match (next.take(), self.due.filter(|_| self.whole.is_none())) {
                (Some(say), _) => say,
                (None, None) => match rx.recv() { Ok(say) => say, Err(_) => return },
                (None, Some(at)) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(say) => say,
                    Err(RecvTimeoutError::Timeout) => {
                        self.write();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                },
            };
            match say {
                Say::Changed(mut store) => {
                    // Several came while this one waited: the last holds them all.
                    while let Ok(more) = rx.try_recv() {
                        if let Say::Changed(s) = more { store = s } else {
                            next = Some(more);
                            break;
                        }
                    }
                    self.changed(*store);
                }
                Say::Trouble(tell) => {
                    if let Some(e) = self.untold.take() { tell(e) }
                    self.tell = Some(tell);
                }
                Say::Rest => if self.behind || self.unkept { self.due = Some(Instant::now()) },
                Say::Written => { let _ = self.finish(); }
                Say::Flush(to) => { let _ = to.send(self.settle()); }
                Say::Close => {
                    if let Err(e) = self.settle() { eprintln!("qbix.json: {e}") }
                    return;
                }
            }
        }
    }

    /// What could not be written is said, whatever is tried again after.
    fn trouble(&mut self, e: io::Error) {
        self.said = self.store.revision;
        eprintln!("qbix.json: {e}");
        match &self.tell { Some(tell) => tell(e), None => self.untold = Some(e) }
    }

    fn changed(&mut self, store: Store) {
        let change = Change::between(&self.kept, &store);
        self.store = store;
        let line = serde_json::to_string(&change).unwrap_or_default();
        if line == "{}" { return }
        if change.rows() > MANY {
            // No journal for so much: the file itself, at once.
            (self.unkept, self.due) = (true, Some(Instant::now()));
            return;
        }
        match self.append(line) {
            Ok(()) => (self.kept, self.unkept, self.behind) = (self.store.clone(), false, true),
            Err(e) => {
                self.unkept = true;
                self.trouble(e);
            }
        }
        if self.unkept || self.open.as_ref().is_some_and(|o| o.1 > LONG) { self.due.get_or_insert(Instant::now() + self.pace); }
    }

    /// A line in the journal, on the disk when it returns.
    fn append(&mut self, mut line: String) -> io::Result<()> {
        line.push('\n');
        if self.open.is_none() {
            fs::create_dir_all(&self.dir)?;
            let file = File::options().create(true).append(true).open(journal(&self.dir, self.number))?;
            let length = file.metadata()?.len();
            self.open = Some((file, length));
            settled(&self.dir);
        }
        let Some((file, length)) = &mut self.open else { return Ok(()) };
        if let Err(e) = file.write_all(line.as_bytes()).and_then(|()| file.sync_data()) {
            // What a full disk took of it is taken back, for the next line to begin where this one did.
            let _ = file.set_len(*length);
            return Err(e);
        }
        *length += line.len() as u64;
        Ok(())
    }

    /// Writes the file whole, on a thread of its own: the changes that come meanwhile go to a journal begun for them.
    fn write(&mut self) {
        self.due = None;
        self.number += 1;
        self.open = None;
        // The next changes are told from here, unless there are some no journal has: those would be lost with this file.
        if !self.unkept { self.kept = self.store.clone() }
        (self.behind, self.unkept) = (false, false);
        let (mut store, dir, tx) = (self.store.clone(), self.dir.clone(), self.tx.clone());
        store.journal = self.number;
        let thread = std::thread::spawn(move || {
            let done = whole(&dir, &store);
            let _ = tx.send(Say::Written);
            done
        });
        self.whole = Some((thread, Instant::now(), self.store.clone()));
    }

    /// The file's thread is done, or waited for: the journals it holds go, or it is tried again later.
    fn finish(&mut self) -> io::Result<()> {
        let Some((thread, since, store)) = self.whole.take() else { return Ok(()) };
        let done = thread.join().unwrap_or_else(|_| Err(io::Error::other("the file's thread ended")));
        match &done {
            Ok(()) => {
                self.pace = (since.elapsed() * 30).clamp(PAUSE, Duration::from_secs(60));
                if self.kept.revision < store.revision { self.kept = store }
                for n in journals(&self.dir).into_iter().filter(|n| *n < self.number) { let _ = fs::remove_file(journal(&self.dir, n)); }
            }
            Err(e) => {
                self.unkept = true;
                self.due = Some(Instant::now() + Duration::from_secs(30));
                // Tried again until it is done, said once a change.
                if self.said < self.store.revision { self.trouble(io::Error::new(e.kind(), e.to_string())) }
            }
        }
        done
    }

    /// Everything in the file, now.
    fn settle(&mut self) -> io::Result<()> {
        let _ = self.finish();
        if !self.behind && !self.unkept && self.due.is_none() { return Ok(()) }
        self.write();
        self.finish()
    }
}

/// The file written whole beside itself, then put in its place: it is the old one or the new one, never half of one.
fn whole(dir: &Path, store: &Store) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let (path, tmp) = (dir.join("qbix.json"), dir.join("qbix.json.tmp"));
    let mut out = BufWriter::with_capacity(1 << 18, File::create(&tmp)?);
    let done = serde_json::to_writer(&mut out, store).map_err(io::Error::from).and_then(|()| out.flush()).and_then(|()| out.get_ref().sync_all()).and_then(|()| fs::rename(&tmp, &path));
    match done { Ok(()) => settled(dir), Err(_) => { let _ = fs::remove_file(&tmp); } }
    done
}

/// The folder itself on the disk: a file made or renamed there stays so, should the machine stop.
fn settled(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = File::open(dir) { let _ = d.sync_all(); }
    #[cfg(not(unix))]
    let _ = dir;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::puzzles::Context;
    use crate::store::NewSolve;
    use crate::time::Penalty;

    /// A folder of its own, gone with the test.
    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("qbix-keep-{name}-{}-{}", std::process::id(), now_ms()));
            fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
        /// What a machine stopped now would find when started again.
        fn stopped(&self) -> Dir {
            static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let to = Dir::new(&format!("stopped{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
            for f in fs::read_dir(&self.0).unwrap().flatten() { let _ = fs::copy(f.path(), to.0.join(f.file_name())); }
            to
        }
        fn file(&self) -> PathBuf { self.0.join("qbix.json") }
        fn names(&self) -> Vec<String> {
            let mut all: Vec<String> = fs::read_dir(&self.0).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect();
            all.sort();
            all
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    /// Everything the disk is to keep of a store.
    fn said(s: &Store) -> Value {
        let mut v = serde_json::to_value(s).unwrap();
        v.as_object_mut().unwrap().remove("journal");
        v
    }
    fn plain(dir: &Path) -> (Store, Desk) { load(dir, channel().0) }
    fn solve(s: &mut Store, i: i64) -> i64 {
        let c = Context::default();
        let session = s.session(&c);
        s.add(Some(session), &c, NewSolve { time_ms: 9000 + i as u64, at: Some(1_760_000_000_000 + i * 60_000), scramble: Some("R U R\u{2019} U'".into()), ..Default::default() })
    }
    /// What `Store::save` hands over, without the thread.
    fn save(s: &mut Store, d: &mut Desk) {
        s.save();
        d.changed(s.clone());
    }

    /// A file as the versions before the journals wrote it, with what they left out.
    const OLD: &str = r#"{"settings":{"language":"fr","training_cases":{"picked":["PLL T"]},"prefs":{"timer.graph":"on"}},"user":null,"token":null,
        "sessions":[{"id":-1,"server_id":null,"mode":"playground","case_ids":[],"name":"Soir","puzzle_id":"333","solve_mode":"standard","scramble_type":"normal","created_at":"2025-11-02T10:00:00.000Z"}],
        "solves":[{"id":-2,"server_id":null,"session_id":-1,"case_id":null,"time_ms":12340,"penalty":"none","scramble":"R U","comment":"},{\"id\":7","puzzle_id":"333","solve_mode":"standard","scramble_type":"normal","created_at":"2025-11-02T10:00:01.500Z"},
        {"id":41,"server_id":41,"session_id":null,"case_id":"PLL T","time_ms":1800,"penalty":"+2","scramble":"","puzzle_id":"333","solve_mode":"standard","scramble_type":"case","created_at":"2025-11-02 10:05:00"}],
        "learned":{"PLL T":["R U R' U'"]},"outbox":[],"cursor":12,"next":2}"#;

    #[test]
    fn a_file_of_before_opens() {
        serde_json::from_str::<Store>(OLD).unwrap();
        let dir = Dir::new("old");
        fs::write(dir.file(), OLD).unwrap();
        let mut s = open(&dir.0);
        assert_eq!((s.solves.len(), s.sessions.len(), s.cursor, s.settings.language.as_str(), s.settings.pref("timer.graph")), (2, 1, 12, "fr", Some("on")));
        assert_eq!((s.get(41).unwrap().value(), s.get(41).unwrap().at(), s.get(-2).unwrap().comment.as_deref()), (Some(3800.0), crate::date::parse("2025-11-02T10:05:00.000Z").unwrap(), Some("},{\"id\":7")));
        // Written again, it is one those versions read: the same names, the dates as text, every solve in the file.
        s.set_penalty(-2, Penalty::Dnf);
        s.save();
        s.flush().unwrap();
        let v: Value = serde_json::from_slice(&fs::read(dir.file()).unwrap()).unwrap();
        assert_eq!((v["solves"][0]["created_at"].as_str(), v["solves"][0]["penalty"].as_str(), v["solves"][1]["puzzle_id"].as_str()), (Some("2025-11-02T10:00:01.500Z"), Some("dnf"), Some("333")));
        for (name, was) in serde_json::from_str::<Value>(OLD).unwrap().as_object().unwrap() { assert!(v.get(name).is_some_and(|now| now.is_array() == was.is_array() && now.is_object() == was.is_object()), "{name}") }
        assert_eq!(dir.names(), ["qbix.json"]);
    }

    /// Stopped after any change at all, whatever was being written: opened again, everything is there.
    #[test]
    fn nothing_said_kept_is_lost() {
        let dir = Dir::new("stop");
        let (mut s, mut d) = plain(&dir.0);
        let mut rng = crate::Rng::new(21);
        let mut ids = vec![];
        for i in 0..260i64 {
            match rng.below(12) {
                0 if ids.len() > 3 => { s.remove(ids.swap_remove(rng.below(ids.len()))); }
                1 if ids.len() > 3 => s.set_penalty(ids[rng.below(ids.len())], Penalty::Plus2),
                2 => s.set_learned(rng.pick(&["PLL T", "PLL Y", "OLL 21"]), rng.below(2) == 0, vec!["R U".into()]),
                3 => s.settings.set_pref("timer.graph", if i % 2 == 0 { "on" } else { "off" }),
                4 => s.recognition.push(RecogSession { at: 1_760_000_000_000 + i, ..Default::default() }),
                5 if ids.len() > 3 => { if let Some(x) = s.remove(ids[0]) { s.restore(x) } }
                // Not in the order of time: an import, a clock set back.
                6 => ids.push(solve(&mut s, i - 100)),
                _ => ids.push(solve(&mut s, i)),
            }
            save(&mut s, &mut d);
            // The file begun, and what it is stopped in the middle of.
            if i % 23 == 7 { d.write() }
            if i % 5 == 0 { assert_eq!(said(&plain(&dir.stopped().0).0), said(&s), "after {i}") }
            if i % 23 == 12 { d.finish().unwrap(); }
            if i % 23 == 13 { assert_eq!(said(&plain(&dir.stopped().0).0), said(&s), "written, {i}") }
        }
        d.settle().unwrap();
        assert_eq!(dir.names(), ["qbix.json"]);
        assert_eq!(said(&plain(&dir.0).0), said(&s));
        assert!(s.solves.len() > 100 && s.solves.iter().is_sorted_by_key(|x| x.at()));
    }

    #[test]
    fn stopped_in_the_middle_of_a_write() {
        let dir = Dir::new("middle");
        let (mut s, mut d) = plain(&dir.0);
        for i in 0..5 { solve(&mut s, i); save(&mut s, &mut d); }
        d.settle().unwrap();
        let first = fs::read(dir.file()).unwrap();
        solve(&mut s, 5);
        save(&mut s, &mut d);
        let whole_line = said(&s);
        // A line cut short, a file half written beside: the solves before are there, and the next ones follow.
        solve(&mut s, 6);
        save(&mut s, &mut d);
        let at = d.number;
        let line = fs::read(journal(&dir.0, at)).unwrap();
        fs::write(journal(&dir.0, at), &line[..line.len() - 9]).unwrap();
        fs::write(dir.0.join("qbix.json.tmp"), &first[..first.len() / 2]).unwrap();
        let cut = dir.stopped();
        let (mut again, mut desk) = plain(&cut.0);
        assert_eq!(said(&again), whole_line);
        solve(&mut again, 7);
        save(&mut again, &mut desk);
        assert_eq!(said(&plain(&cut.stopped().0).0), said(&again));
        desk.settle().unwrap();
        assert_eq!(cut.names(), ["qbix.json"]);
        // Stopped between the new file's arrival and the end of the journals it holds: what they say was done already,
        // and what came after it is not undone by them.
        fs::write(journal(&dir.0, at), &line).unwrap();
        let gone = s.solves.get(6).unwrap().id;
        d.write();
        let _ = std::mem::take(&mut d.whole).unwrap().0.join();
        s.remove(gone);
        save(&mut s, &mut d);
        assert_eq!(dir.names(), ["qbix-2.journal", "qbix-3.journal", "qbix.json"]);
        let there = dir.stopped();
        let (left, mut desk) = plain(&there.0);
        assert_eq!(said(&left), said(&s));
        assert!(left.get(gone).is_none());
        // A file never arrived: the one before, and both journals.
        fs::write(dir.file(), &first).unwrap();
        assert_eq!(said(&plain(&dir.stopped().0).0), said(&s));
        let _ = desk.settle();
    }

    /// Through the thread: what comes close together, and the app closed at once after.
    #[test]
    fn saves_close_together_and_closed() {
        let dir = Dir::new("close");
        let mut s = open(&dir.0);
        for i in 0..300 { solve(&mut s, i); s.save(); }
        s.save();
        let (last, all) = (s.solves.last().cloned(), said(&s));
        drop(s);
        assert_eq!(dir.names(), ["qbix.json"]);
        let again = open(&dir.0);
        assert_eq!((said(&again), again.solves.last().cloned()), (all, last));
        // Opened and closed with nothing changed, the file is left as it was.
        let before = fs::metadata(dir.file()).unwrap().modified().unwrap();
        drop(again);
        assert_eq!(fs::metadata(dir.file()).unwrap().modified().unwrap(), before);
    }

    #[test]
    fn many_rows_go_straight_to_the_file() {
        let dir = Dir::new("many");
        let (mut s, mut d) = plain(&dir.0);
        for i in 0..MANY as i64 { solve(&mut s, i); }
        save(&mut s, &mut d);
        assert!(d.due.is_some_and(|at| at <= Instant::now()) && dir.names().is_empty());
        // A solve while that file is written: its journal holds it, with all the file was to.
        d.write();
        let last = solve(&mut s, 9000);
        save(&mut s, &mut d);
        assert!(dir.names().contains(&"qbix-2.journal".to_string()) || d.unkept);
        d.finish().unwrap();
        assert!(d.kept.solves.len() >= MANY);
        d.settle().unwrap();
        let (again, _) = plain(&dir.0);
        assert_eq!(said(&again), said(&s));
        assert!(again.get(last).is_some());
    }

    /// No room on the disk: it is said each time something could not be kept, and all of it is written once there is some.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_disk_is_said() {
        let dir = Dir::new("full");
        let (mut s, mut d) = plain(&dir.0);
        let told = Arc::new(Mutex::new(vec![]));
        solve(&mut s, 0);
        save(&mut s, &mut d);
        d.settle().unwrap();
        let full = |name: &str| std::os::unix::fs::symlink("/dev/full", dir.0.join(name)).unwrap();
        full("qbix-2.journal");
        // Said even if it happened before the app listened.
        solve(&mut s, 1);
        save(&mut s, &mut d);
        assert_eq!(d.untold.as_ref().map(|e| e.kind()), Some(ErrorKind::StorageFull));
        let to = told.clone();
        d.tell = Some(Box::new(move |e| to.lock().unwrap().push(e.kind())));
        solve(&mut s, 2);
        save(&mut s, &mut d);
        assert_eq!(*told.lock().unwrap(), [ErrorKind::StorageFull]);
        full("qbix.json.tmp");
        assert!(d.settle().is_err() && d.unkept && d.due.is_some());
        // The file there is the one before, whole, not one cut short.
        assert_eq!(plain(&dir.stopped().0).0.solves.len(), 1);
        // Room again: everything goes, in the journal first.
        fs::remove_file(journal(&dir.0, 2)).unwrap();
        solve(&mut s, 3);
        save(&mut s, &mut d);
        assert!(!d.unkept);
        assert_eq!(said(&plain(&dir.stopped().0).0), said(&s));
        d.settle().unwrap();
        assert_eq!(said(&plain(&dir.0).0), said(&s));
    }

    /// The folder cannot be written in, through the thread and to the end: told, and told to who flushes.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_written_in_is_said() {
        let dir = Dir::new("shut");
        // A file where the folder should be: no right to give back, and true for root as well.
        let shut = dir.0.join("shut");
        fs::write(&shut, "").unwrap();
        let mut s = open(&shut);
        let (tx, rx) = channel();
        s.on_trouble(move |e| { let _ = tx.send(e); });
        solve(&mut s, 0);
        s.save();
        assert!(rx.recv_timeout(Duration::from_secs(20)).is_ok());
        assert!(s.flush().is_err());
        fs::remove_file(&shut).unwrap();
        s.flush().unwrap();
        assert_eq!(said(&open(&shut)), said(&s));
    }

    /// Back to a version without journals, and here again: what each of them recorded is there.
    #[test]
    fn an_older_version_in_between() {
        let dir = Dir::new("older");
        let (mut s, mut d) = plain(&dir.0);
        s.sign_in(User { id: "5".into(), username: "lena".into(), is_guest: false, created_at: String::new(), wca_id: None }, "token".into());
        for i in 0..3 { solve(&mut s, i); save(&mut s, &mut d); }
        d.settle().unwrap();
        // Stopped with a solve in the journal alone; the older version does not see it, and records two of its own.
        solve(&mut s, 3);
        save(&mut s, &mut d);
        let mut old: Value = serde_json::from_slice(&fs::read(dir.file()).unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("journal");
        let mut older: Store = serde_json::from_value(old).unwrap();
        assert!(older.solves.len() == 3 && older.journal == 0);
        for i in 10..12 { solve(&mut older, i); }
        fs::write(dir.file(), serde_json::to_vec(&older).unwrap()).unwrap();
        let (mut back, mut desk) = plain(&dir.0);
        let times: Vec<u64> = back.solves.iter().map(|x| x.time_ms).collect();
        assert_eq!(times, [9000, 9001, 9002, 9003, 9010, 9011]);
        let ids: HashSet<i64> = back.solves.iter().map(|x| x.id).collect();
        assert_eq!(ids.len(), 6);
        assert!(back.solves.iter().all(|x| x.session_id.is_some_and(|id| back.session_row(id).is_some())));
        assert_eq!(back.outbox.iter().filter(|op| op.kind == "solve").map(|op| op.local).collect::<HashSet<_>>(), ids);
        // Written once it has them, they are not added again.
        let more = solve(&mut back, 20);
        assert!(!ids.contains(&more));
        save(&mut back, &mut desk);
        assert_eq!(plain(&dir.stopped().0).0.solves.len(), 7);
        desk.settle().unwrap();
        assert_eq!((said(&plain(&dir.0).0), dir.names()), (said(&back), vec!["qbix.json".to_string()]));
    }

    /// Stopped before the first file with a journal's name is written: the session begun keeps its own date.
    #[test]
    fn a_session_rescued_keeps_its_date() {
        let dir = Dir::new("rescued");
        fs::write(dir.file(), OLD).unwrap();
        let (mut s, mut d) = plain(&dir.0);
        let c = Context::default();
        let session = s.session(&c);
        s.sessions.find_mut(&session).unwrap().created_at.0 -= 60_000;
        let began = s.session_row(session).unwrap().created_at;
        s.add(Some(session), &c, NewSolve { time_ms: 9000, ..Default::default() });
        save(&mut s, &mut d);
        let (back, _) = plain(&dir.0);
        assert_eq!((back.solves.len(), back.sessions.len(), back.sessions.last().unwrap().created_at), (3, 2, began));
        assert_eq!(back.solves.last().unwrap().session_id, Some(back.sessions.last().unwrap().id));
    }

    /// A file that cannot be read is kept aside, and what the journals hold is there.
    #[test]
    fn a_file_that_cannot_be_read() {
        let dir = Dir::new("bad");
        let (mut s, mut d) = plain(&dir.0);
        solve(&mut s, 0);
        save(&mut s, &mut d);
        d.settle().unwrap();
        solve(&mut s, 1);
        save(&mut s, &mut d);
        fs::write(dir.file(), "{\"solves\":[{").unwrap();
        let (back, _) = plain(&dir.0);
        assert_eq!(back.solves.len(), 1);
        assert!(dir.names().iter().any(|n| n.starts_with("qbix.unreadable-")));
    }

    /// A long file is read by several threads: it gives what one would.
    #[test]
    fn read_by_several() {
        let mut s = Store::memory();
        let mut rng = crate::Rng::new(4);
        for i in 0..9000 {
            let id = solve(&mut s, i - rng.below(40) as i64);
            if rng.below(30) == 0 { s.set_comment(id, Some(["},{\"id\":3", "]},\\\"[", "\u{e9}t\u{e9} \\"][rng.below(3)].into())) }
        }
        let text = serde_json::to_vec(&s).unwrap();
        let one: Store = serde_json::from_slice(&text).unwrap();
        let several = Store::read(&text).unwrap();
        assert!(Store::read_apart(&text).is_some());
        assert_eq!((said(&several), several.solves.len()), (said(&one), 9000));
        assert!(Store::read(&text[..text.len() - 40]).is_none());
        // Laid out by hand, it is read all the same.
        assert_eq!(said(&Store::read(&serde_json::to_vec_pretty(&s).unwrap()).unwrap()), said(&one));
    }

    /// One row, one setting this version cannot read: the rest is there, the file as it was beside it.
    #[test]
    fn a_file_with_something_newer_in_it() {
        let dir = Dir::new("newer");
        let newer = OLD.replace("\"penalty\":\"+2\"", "\"penalty\":\"+4\"").replace("\"language\":\"fr\"", "\"language\":{\"id\":\"fr\"}");
        fs::write(dir.file(), &newer).unwrap();
        let (s, mut d) = plain(&dir.0);
        assert_eq!((s.solves.len(), s.sessions.len(), s.learned.len(), s.settings.pref("timer.graph"), s.cursor), (1, 1, 1, Some("on"), 0));
        assert!(d.due.is_some_and(|at| at <= Instant::now()));
        d.settle().unwrap();
        assert_eq!(said(&plain(&dir.0).0), said(&s));
        let beside = dir.names().into_iter().find(|n| n.starts_with("qbix.unreadable-")).unwrap();
        assert_eq!(fs::read_to_string(dir.0.join(beside)).unwrap(), newer);
    }

    #[test]
    fn a_folder_is_one_apps_at_a_time() {
        let dir = Dir::new("alone");
        let first = alone(&dir.0, Duration::ZERO);
        assert!(first.is_some() && alone(&dir.0, Duration::from_millis(60)).is_none());
        // Closed while another one waits for it.
        let at = dir.0.clone();
        let second = std::thread::spawn(move || alone(&at, Duration::from_secs(20)).is_some());
        drop(first);
        assert!(second.join().unwrap());
    }

    /// A solve writes a line, not the file: that one waits for the journal to be long.
    #[test]
    fn the_file_is_not_written_at_each_solve() {
        let dir = Dir::new("long");
        let (mut s, mut d) = plain(&dir.0);
        for i in 0..5 { solve(&mut s, i); save(&mut s, &mut d); }
        assert!(d.due.is_none() && d.behind);
        d.open.as_mut().unwrap().1 = LONG;
        solve(&mut s, 5);
        save(&mut s, &mut d);
        assert!(d.due.is_some());
    }
}
