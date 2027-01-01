//! The database: one connection writes, four read beside it. Each has a thread of its own, so no SQL ever holds a task
//! of the network.

use crate::{
    error::{ApiError, Result},
    value::{Key, Map, Value},
};
use rusqlite::{Connection, Params, TransactionBehavior, types::ValueRef};
use std::{
    cell::RefCell,
    collections::HashSet,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::{Arc, Mutex, Once, PoisonError, mpsc},
};
use tokio::sync::oneshot;

type Job = Box<dyn FnOnce(&Connection) + Send>;

#[derive(Clone)]
pub struct Db {
    writer: mpsc::Sender<Job>,
    readers: mpsc::Sender<Job>,
}

/// How many reads run at once beside the writer.
const READERS: usize = 4;

/// Every connection's page cache (8 MB at most) and temporary tables and sorts in memory. No mmap: mapped, the database
/// counted in full against the container's memory at each of the five connections.
const TUNING: &str = "PRAGMA cache_size=-8000; PRAGMA temp_store=MEMORY; PRAGMA busy_timeout=5000;";

/// Every statement of the program stays prepared: their texts are constants, values go as parameters.
/// With its statistics (sqlite_stat4), SQLite still plans one again at each run when a value could change its plan: that
/// was a fifth of the server's work. The statements most requests run, whose plan is always the same, keep it: `=?||''`
/// hides the value.
const STATEMENTS: usize = 1024;

/// SQLite counts its memory under one lock for the whole process, which the readers spent their time waiting for. Nothing
/// reads the count.
fn stop_counting() {
    static ONCE: Once = Once::new();
    // Refused, and no worse than before, if SQLite was already in use.
    ONCE.call_once(|| {
        // SAFETY: this option takes one int, and SQLite itself refuses it once started.
        unsafe { rusqlite::ffi::sqlite3_config(rusqlite::ffi::SQLITE_CONFIG_MEMSTATUS, 0) };
    });
}

fn connect(path: &Path, pragmas: &str) -> Result<Connection> {
    stop_counting();
    let db = Connection::open(path)?;
    db.set_prepared_statement_cache_capacity(STATEMENTS);
    db.execute_batch(TUNING)?;
    db.execute_batch(pragmas)?;
    Ok(db)
}

/// A queue of jobs, each run by the first of these connections that is free.
fn lane(name: &str, connections: Vec<Connection>) -> Result<mpsc::Sender<Job>> {
    let (tx, rx) = mpsc::channel::<Job>();
    let rx = Arc::new(Mutex::new(rx));
    for db in connections {
        let rx = rx.clone();
        let run = move || {
            loop {
                let job = rx.lock().unwrap_or_else(PoisonError::into_inner).recv();
                let Ok(job) = job else { return };
                // A job that panics fails its own request (its answer never comes), not the ones after it.
                let _ = catch_unwind(AssertUnwindSafe(|| job(&db)));
                // Nor does the transaction it was in: left open, it would hold back every write after it, lost at the next stop.
                if !db.is_autocommit() {
                    let _ = db.execute_batch("ROLLBACK");
                }
            }
        };
        std::thread::Builder::new().name(name.into()).spawn(run).map_err(ApiError::internal)?;
    }
    Ok(tx)
}

async fn run<T: Send + 'static>(lane: &mpsc::Sender<Job>, f: impl FnOnce(&Connection) -> T + Send + 'static) -> Result<T> {
    let (tx, rx) = oneshot::channel();
    let job: Job = Box::new(move |db| {
        let _ = tx.send(f(db));
    });
    lane.send(job).map_err(ApiError::internal)?;
    rx.await.map_err(|_| ApiError::internal("a database job panicked"))
}

/// The database at `path`, made first if there is none, brought to today's schema.
pub fn open(path: &Path) -> Result<Connection> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(ApiError::internal)?;
    }
    let mut db = connect(path, "")?;
    // A transaction takes the right to write as it begins, waiting for it: one that reads first is refused at once when it
    // comes to write while another process does (`cubix-api backup` beside the server).
    db.set_transaction_behavior(TransactionBehavior::Immediate);
    migrate(&db)?;
    Ok(db)
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let db = open(path)?;
        // Not of `migrate`, which commands run beside the server: a file just received has no message yet.
        crate::coaching::sweep_media(&db)?;
        let readers = (0..READERS).map(|_| connect(path, "PRAGMA query_only=1;")).collect::<Result<_>>()?;
        Ok(Self { writer: lane("sqlite-write", vec![db])?, readers: lane("sqlite-read", readers)? })
    }

    /// Runs `f` with the writing connection to itself, after the calls before it.
    pub async fn call<T: Send + 'static>(&self, f: impl FnOnce(&Connection) -> Result<T> + Send + 'static) -> Result<T> {
        run(&self.writer, f).await?
    }

    /// Runs `f` on a read-only connection, beside the writer and the other reads: it sees everything committed before it
    /// starts, and any write fails.
    pub async fn read<T: Send + 'static>(&self, f: impl FnOnce(&Connection) -> Result<T> + Send + 'static) -> Result<T> {
        run(&self.readers, f).await?
    }
}

pub fn migrate(db: &Connection) -> Result<()> {
    // NORMAL, the usual setting of a WAL: a commit does not wait for the disk, a checkpoint does.
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")?;
    db.execute_batch(include_str!("schema.sql"))?;
    // Profile and social features were retired: accounts only sync practice data now.
    for name in ["is_private", "display_name", "bio"] {
        if has_column(db, "users", name)? {
            db.execute_batch(&format!("ALTER TABLE users DROP COLUMN {name}"))?;
        }
    }
    db.execute_batch("DROP TABLE IF EXISTS chat_messages; DROP TABLE IF EXISTS friendships;")?;
    // Their indexes on (user_id) and (user_id,cube_size,created_at) went with query-indexes.sql's, which cover them.
    for table in ["sessions", "solves"] {
        add_column(db, table, "user_id", "TEXT REFERENCES users(id)")?;
        add_column(db, table, "cube_size", "INTEGER NOT NULL DEFAULT 3 CHECK(cube_size BETWEEN 2 AND 7)")?;
    }
    // Free-text notes on a solve arrived after the first accounts.
    add_column(db, "solves", "comment", "TEXT")?;
    // The turns of a solve, as a smart cube records them, arrived with smart cubes.
    add_column(db, "solves", "solution", "TEXT")?;
    // Blindfolded solves keep their memorisation time, within the solve's.
    add_column(db, "solves", "memo_ms", "INTEGER")?;
    // Solves timed in phases keep when each phase but the last ended, as a JSON list.
    add_column(db, "solves", "splits", "TEXT")?;
    // Fewest Moves keeps its move count, Multi-Blind its cubes solved and attempted.
    add_column(db, "solves", "moves", "INTEGER")?;
    add_column(db, "solves", "cubes_solved", "INTEGER")?;
    add_column(db, "solves", "cubes_attempted", "INTEGER")?;
    // One day's extra hours or hours taken back arrived after the weekly hours.
    add_column(db, "coaches", "overrides", "TEXT NOT NULL DEFAULT '[]'")?;
    // Coaches may keep to the students they have; accounts may show a picture.
    add_column(db, "coaches", "new_students", "INTEGER NOT NULL DEFAULT 1")?;
    add_column(db, "users", "avatar", "TEXT")?;
    // Timer sessions may carry a name given by the player (null: the default, date and event).
    add_column(db, "sessions", "name", "TEXT")?;
    // The algorithm a case was learned with arrived after learned cases.
    add_column(db, "learned_cases", "alg", "TEXT")?;
    // Several algorithms per case arrived after one: the single choice becomes a list of one.
    if !has_column(db, "learned_cases", "algs")? {
        db.execute_batch(
            "BEGIN; ALTER TABLE learned_cases ADD COLUMN algs TEXT; UPDATE learned_cases SET algs=json_array(alg) WHERE alg IS NOT NULL; COMMIT;",
        )?;
    }
    // How far a case still being learned has come: discovered, then guided.
    add_column(db, "learned_cases", "stage", "INTEGER NOT NULL DEFAULT 0")?;
    // A coach may offer to move a session.
    add_column(db, "coach_bookings", "proposed_start", "INTEGER")?;
    add_column(db, "coach_bookings", "proposed_end", "INTEGER")?;
    // The policy and acceptance time are recorded only for bookings made with explicit consent.
    add_column(db, "coach_bookings", "cancellation_policy", "TEXT")?;
    add_column(db, "coach_bookings", "cancellation_policy_accepted_at", "INTEGER")?;
    // Battles and tournaments shown as cards in the community's conversations.
    add_column(db, "social_messages", "match_id", "INTEGER REFERENCES matches(id) ON DELETE CASCADE")?;
    add_column(db, "social_messages", "tournament_id", "INTEGER REFERENCES tournaments(id) ON DELETE CASCADE")?;
    // Giving up a tournament under way arrived with the tournament's own screen.
    add_column(db, "tournament_players", "withdrawn", "INTEGER NOT NULL DEFAULT 0")?;
    // Every tournament has a limit of at most 100 players; older ones had none or up to 256. ponytail: the old column
    // keeps its looser CHECK and NULL, rebuild the table if that ever matters; the API validates new values.
    exec(db, "UPDATE tournaments SET max_players=100 WHERE max_players IS NULL OR max_players>100", [])?;
    db.execute_batch("CREATE INDEX IF NOT EXISTS idx_social_messages_match ON social_messages(match_id) WHERE match_id IS NOT NULL")?;
    // Pictures and videos in coaching conversations arrived after the first messages.
    for (column, kind) in [("media_id", "TEXT"), ("media_type", "TEXT"), ("media_size", "INTEGER"), ("media_name", "TEXT")] {
        add_column(db, "coach_messages", column, kind)?;
    }
    db.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS idx_coach_messages_media ON coach_messages(media_id) WHERE media_id IS NOT NULL")?;
    // What each account sent in pictures and videos, for its allowance (`coaching::quota`).
    db.execute_batch("CREATE INDEX IF NOT EXISTS idx_coach_messages_sender_media ON coach_messages(sender_id,created_at) WHERE media_id IS NOT NULL")?;
    // Daily results made on a connected cube are verified, their moves kept.
    add_column(db, "daily_results", "verified", "INTEGER NOT NULL DEFAULT 0")?;
    add_column(db, "daily_results", "solution", "TEXT")?;
    crate::practice::migrate(db)?;
    crate::sync::migrate(db)?;
    crate::activity::migrate(db)?;
    // Installed after context migrations so existing databases get the same indexes.
    db.execute_batch(include_str!("query-indexes.sql"))?;
    db.execute_batch("PRAGMA optimize=0x10002;")?;
    // Personal goals were retired: what is left of them goes, not the profile nor what each chose to train (journey.rs).
    exec(db, "DELETE FROM personal_entries WHERE key!='profile' AND key NOT LIKE 'choice:%'", [])?;
    // Sign-in moved to Google: an account is its Google subject (none for those of the seed and the dev sign-in).
    add_column(db, "users", "google_sub", "TEXT")?;
    db.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS idx_users_google ON users(google_sub) WHERE google_sub IS NOT NULL")?;
    // The WCA's sign-in: an account's WCA account, and the WCA ID it vouches for (wca_auth.rs).
    add_column(db, "users", "wca_user_id", "TEXT")?;
    add_column(db, "users", "wca_id", "TEXT")?;
    db.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS idx_users_wca ON users(wca_user_id) WHERE wca_user_id IS NOT NULL")?;
    // What Google says of the account at each sign-in, for the administration: its address and its name.
    add_column(db, "users", "email", "TEXT")?;
    add_column(db, "users", "name", "TEXT")?;
    crate::admin_data::purge_legacy(db)?;
    // A shared solve was once its solve's token, read live: each becomes a copy (shared_solves), its link kept.
    if has_column(db, "solves", "share_token")? {
        db.execute_batch(
            "INSERT OR IGNORE INTO shared_solves(id,user_id,solve_id,solve)
				SELECT s.share_token,s.user_id,s.id,json_object('comment',s.comment,'created_at',s.created_at,'cube_size',s.cube_size,
					'memo_ms',s.memo_ms,'penalty',s.penalty,'puzzle_id',s.puzzle_id,'scramble',s.scramble,'scramble_type',s.scramble_type,
					'solution',s.solution,'solve_mode',s.solve_mode,'time_ms',s.time_ms,'username',u.username)
				FROM solves s JOIN users u ON u.id=s.user_id WHERE s.share_token IS NOT NULL;
				DROP INDEX IF EXISTS idx_solves_share;
				ALTER TABLE solves DROP COLUMN share_token;",
        )?;
    }
    times_to_hundredths(db)
}

/// Keeps every stored time to the hundredth, as the API takes them (`hundredths`): the solves' times and memorisations,
/// the daily results and the battles' solves. Run at each start, it changes only what is left; the solves changed reach
/// each device through their sync triggers.
pub fn times_to_hundredths(db: &Connection) -> Result<()> {
    db.execute_batch(
        "UPDATE solves SET time_ms=time_ms-time_ms%10 WHERE time_ms%10!=0;
		UPDATE solves SET memo_ms=memo_ms-memo_ms%10 WHERE memo_ms%10!=0;
		UPDATE daily_results SET time_ms=time_ms-time_ms%10 WHERE time_ms%10!=0;
		UPDATE daily_cancelled SET time_ms=time_ms-time_ms%10 WHERE time_ms%10!=0;
		UPDATE match_solves SET a_ms=a_ms-a_ms%10 WHERE a_ms%10!=0;
		UPDATE match_solves SET b_ms=b_ms-b_ms%10 WHERE b_ms%10!=0;",
    )?;
    Ok(())
}

/// The column names met, each kept once for the life of the program: they are those of its own statements.
fn column_name(name: &str) -> &'static str {
    thread_local!(static NAMES: RefCell<HashSet<&'static str>> = RefCell::default());
    NAMES.with_borrow_mut(|names| {
        names.get(name).copied().unwrap_or_else(|| {
            let name: &'static str = Box::leak(name.into());
            names.insert(name);
            name
        })
    })
}

pub fn value(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null | ValueRef::Blob(_) => Value::Null,
        ValueRef::Integer(n) => Value::Int(n),
        ValueRef::Real(f) => Value::Float(f),
        ValueRef::Text(s) => Value::String(String::from_utf8_lossy(s).into_owned()),
    }
}

/// A result's columns: each name and its place, sorted by name; of two of one name, the last is read.
fn columns(names: Vec<&str>) -> Vec<(&'static str, usize)> {
    let mut columns: Vec<_> = names.into_iter().enumerate().map(|(i, name)| (column_name(name), i)).collect();
    columns.sort_unstable_by(|a, b| a.0.cmp(b.0).then(b.1.cmp(&a.1)));
    columns.dedup_by_key(|c| c.0);
    columns
}

/// Every row, as an object.
pub fn all(db: &Connection, sql: &str, params: impl Params) -> Result<Vec<Value>> {
    let mut stmt = db.prepare_cached(sql)?;
    let columns = columns(stmt.column_names().collect());
    let mut rows = stmt.query(params)?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let mut members = Vec::with_capacity(columns.len());
        for &(name, i) in &columns {
            members.push((Key::Borrowed(name), value(row.get_ref(i)?)));
        }
        out.push(Value::Object(Map::from_sorted(members)));
    }
    Ok(out)
}

/// The first row, if any.
pub fn one(db: &Connection, sql: &str, params: impl Params) -> Result<Option<Value>> {
    let mut stmt = db.prepare_cached(sql)?;
    let (columns, reads) = (columns(stmt.column_names().collect()), stmt.readonly());
    let mut rows = stmt.query(params)?;
    let Some(row) = rows.next()? else { return Ok(None) };
    let members = columns.iter().map(|&(name, i)| Ok((Key::Borrowed(name), value(row.get_ref(i)?)))).collect::<Result<_>>()?;
    // A write that returns its row is committed at its end: only there does it say that it could not be (a full disk).
    while !reads && rows.next()?.is_some() {}
    Ok(Some(Value::Object(Map::from_sorted(members))))
}

/// The first row, or a 404 with this message.
pub fn required(db: &Connection, sql: &str, params: impl Params, message: &'static str) -> Result<Value> {
    one(db, sql, params)?.ok_or(ApiError::new(404, message))
}

/// The first row's only column; null without a row.
pub fn cell(db: &Connection, sql: &str, params: impl Params) -> Result<Value> {
    let mut stmt = db.prepare_cached(sql)?;
    let mut rows = stmt.query(params)?;
    Ok(rows.next()?.map(|row| row.get_ref(0).map(value)).transpose()?.unwrap_or_default())
}

/// Runs one statement, kept prepared: how many rows it changed.
pub fn exec(db: &Connection, sql: &str, params: impl Params) -> Result<usize> {
    Ok(db.prepare_cached(sql)?.execute(params)?)
}

pub fn has_column(db: &Connection, table: &str, column: &str) -> Result<bool> {
    Ok(!cell(db, "SELECT 1 FROM pragma_table_info(?) WHERE name=?", [table, column])?.is_null())
}

/// Adds a column that older databases lack; `definition` is its type and constraints.
pub fn add_column(db: &Connection, table: &str, column: &str, definition: &str) -> Result<()> {
    if !has_column(db, table, column)? {
        db.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"))?;
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::value::json;

    /// A folder of its own, gone with the test.
    pub struct TempDir(pub std::path::PathBuf);
    impl TempDir {
        pub fn new() -> Self {
            let path = std::env::temp_dir().join(format!("cubix-test-{}", crate::accounts::uuid()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        pub fn file(&self, name: &str) -> std::path::PathBuf {
            self.0.join(name)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// An empty database, migrated.
    pub fn memory() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.set_prepared_statement_cache_capacity(STATEMENTS);
        migrate(&db).unwrap();
        db
    }

    /// Reads run on their own connections: they see what the writer committed, and cannot write.
    #[tokio::test]
    async fn readers_see_commits_and_cannot_write() {
        let dir = TempDir::new();
        let db = Db::open(&dir.file("cubix.db")).unwrap();
        db.call(|c| exec(c, "INSERT INTO users(id,username) VALUES('u','sam')", [])).await.unwrap();
        for _ in 0..=READERS {
            let row = db.read(|c| one(c, "SELECT username FROM users WHERE id='u'", [])).await.unwrap().unwrap();
            assert_eq!(row["username"], "sam");
            assert!(db.read(|c| exec(c, "UPDATE users SET username='x' WHERE id='u'", [])).await.is_err());
        }
        // A job that panics fails alone, and what it had begun goes with it.
        let halfway = |c: &Connection| -> Result<()> {
            c.execute_batch("BEGIN IMMEDIATE; INSERT INTO users(id,username) VALUES('v','max')")?;
            panic!("on purpose")
        };
        assert!(db.call(halfway).await.is_err());
        assert_eq!(db.call(|c| cell(c, "SELECT count(*) FROM users", [])).await.unwrap(), 1);
        // So does one within a transaction: what is written next is committed.
        let left_open = |c: &Connection| -> Result<()> {
            c.execute_batch("BEGIN IMMEDIATE; INSERT INTO users(id,username) VALUES('v','tim')")?;
            panic!("on purpose")
        };
        assert!(db.call(left_open).await.is_err());
        db.call(|c| exec(c, "INSERT INTO users(id,username) VALUES('w','zoe')", [])).await.unwrap();
        assert_eq!(db.read(|c| cell(c, "SELECT group_concat(id) FROM users", [])).await.unwrap(), "u,w");
    }

    /// A command beside the server (`cubix-api backup`) makes it wait, not fail.
    #[test]
    fn a_transaction_that_reads_first_waits_to_write() {
        let dir = TempDir::new();
        let path = dir.file("cubix.db");
        let (db, other) = (open(&path).unwrap(), open(&path).unwrap());
        other.execute_batch("BEGIN IMMEDIATE; INSERT INTO users(id,username) VALUES('u','sam')").unwrap();
        let writing = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            other.execute_batch("COMMIT").unwrap();
        });
        crate::accounts::open(&db, crate::accounts::Key::Name, "tim").unwrap();
        writing.join().unwrap();
        assert_eq!(cell(&db, "SELECT count(*) FROM users", []).unwrap(), 2);
    }

    /// A row is not given back for a write that could not be committed: here, a foreign key checked at the commit alone.
    #[test]
    fn a_returned_row_is_committed() {
        let db = memory();
        db.execute_batch("CREATE TABLE late(id INTEGER PRIMARY KEY, up INTEGER REFERENCES late(id) DEFERRABLE INITIALLY DEFERRED)").unwrap();
        let insert = |id: i64, up: i64| one(&db, "INSERT INTO late VALUES(?,?) RETURNING id", [id, up]);
        assert!(insert(1, 2).is_err());
        assert_eq!(insert(1, 1).unwrap().unwrap()["id"], 1);
        assert_eq!(cell(&db, "SELECT count(*) FROM late", []).unwrap(), 1);
    }

    /// Stored times are kept to the hundredth; a migration run again changes nothing more.
    #[test]
    fn times_are_kept_to_the_hundredth() {
        let db = memory();
        exec(&db, "INSERT INTO solves(time_ms,memo_ms) VALUES(12345,4567),(12340,NULL)", []).unwrap();
        for _ in 0..2 {
            times_to_hundredths(&db).unwrap();
        }
        let rows = all(&db, "SELECT time_ms,memo_ms FROM solves ORDER BY id", []).unwrap();
        assert_eq!(json!(rows).to_string(), r#"[{"memo_ms":4560,"time_ms":12340},{"memo_ms":null,"time_ms":12340}]"#);
        assert_eq!(crate::value::hundredths(12349.9), 12340.);
    }

    /// The planner reads the statistics ANALYZE leaves in sqlite_stat4, which only this build option writes.
    #[test]
    fn sqlite_is_built_with_stat4() {
        assert_eq!(cell(&memory(), "SELECT sqlite_compileoption_used('ENABLE_STAT4')", []).unwrap(), 1);
    }

    #[test]
    fn of_two_columns_of_one_name_the_last_is_read() {
        let row = one(&memory(), "SELECT 1 b, 2.5 a, 'x' b, x'00' c", []).unwrap().unwrap();
        assert_eq!(row.to_string(), r#"{"a":2.5,"b":"x","c":null}"#);
    }
}
