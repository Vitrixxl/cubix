//! Daily copies of the database, beside it in `backups/` (CUBIX_BACKUP_DIR, `off` to disable): `cubix-YYYY-MM-DD.db`, the
//! last seven kept. `cubix-api backup [path]` makes one at once, for an off-site copy.

use rusqlite::{Connection, OpenFlags};
use std::{
    fs,
    os::unix::fs::{DirBuilderExt as _, PermissionsExt as _},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const KEPT: usize = 7;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Where the daily copies go, none when disabled.
fn directory(db: &Path) -> Option<PathBuf> {
    match std::env::var_os("CUBIX_BACKUP_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) if dir == "off" => None,
        Some(dir) => Some(dir.into()),
        None => Some(db.parent().unwrap_or(Path::new(".")).join("backups")),
    }
}

/// Writes a consistent copy of the database to `target`, through a connection of its own: in WAL mode VACUUM INTO only
/// reads a snapshot, so the app's connections keep reading and writing meanwhile. The copy is written under a temporary
/// name, then renamed, so `target` is never a half-written file.
fn copy(db: &Path, target: &Path) -> Result<()> {
    if let Some(dir) = target.parent() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    // A copy that fails, on a full disk, leaves its journal too.
    let (temporary, journal) = (target.with_added_extension("tmp"), target.with_added_extension("tmp-journal"));
    let clean = || [&temporary, &journal].map(fs::remove_file);
    // VACUUM INTO refuses an existing file: one a crash left behind is useless anyway.
    let _ = clean();
    let connection = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    connection.busy_timeout(Duration::from_secs(10))?;
    if let Err(error) = connection.execute("VACUUM INTO ?", [temporary.to_string_lossy()]) {
        let _ = clean();
        return Err(error.into());
    }
    // Password hashes and session tokens: the owner's only.
    fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))?;
    fs::rename(temporary, target)?;
    Ok(())
}

/// Today's copy's name, at the server's time.
fn today() -> String {
    name(&jiff::Zoned::now().date().to_string())
}

fn name(day: &str) -> String {
    format!("cubix-{day}.db")
}

fn is_daily(name: &str) -> bool {
    let day = name.strip_prefix("cubix-").and_then(|name| name.strip_suffix(".db"));
    day.is_some_and(|day| day.len() == 10 && day.parse::<jiff::civil::Date>().is_ok())
}

/// Writes the day's copy into `dir`, then keeps only the last seven daily copies. Other files, a manual snapshot among
/// them, are left alone.
fn daily(db: &Path, dir: &Path, name: &str) -> Result<()> {
    copy(db, &dir.join(name))?;
    let mut daily = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.file_name().to_str().is_some_and(is_daily) {
            daily.push(entry.path());
        }
    }
    // The dates sort by name.
    daily.sort();
    for old in &daily[..daily.len().saturating_sub(KEPT)] {
        fs::remove_file(old)?;
    }
    Ok(())
}

/// A copy a day, the first ten minutes after the start so that a restart loop does not write one each time.
pub async fn run(db: PathBuf) {
    let Some(dir) = directory(&db) else { return };
    tokio::time::sleep(Duration::from_secs(600)).await;
    loop {
        let (started, name) = (Instant::now(), today());
        let (db, dir, file) = (db.clone(), dir.clone(), name.clone());
        match tokio::task::spawn_blocking(move || daily(&db, &dir, &file)).await {
            Ok(Ok(())) => println!("Backup: {name} in {:?}", Duration::from_millis(started.elapsed().as_millis() as u64)),
            Ok(Err(error)) => eprintln!("Backup: {error}"),
            Err(error) => eprintln!("Backup: {error}"),
        }
        tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
    }
}

/// `cubix-api backup [path]`: a copy to `path`, or the day's copy in the backup directory.
pub fn command(db: &Path, path: Option<&str>) -> Result<()> {
    let written = match path {
        Some(path) => {
            copy(db, Path::new(path))?;
            path.into()
        }
        None => {
            let dir = directory(db).ok_or("CUBIX_BACKUP_DIR is off: give the copy's path")?;
            daily(db, &dir, &today())?;
            dir.join(today())
        }
    };
    println!("Backup written to {}", written.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{exec, open, tests::TempDir};

    #[test]
    fn the_last_seven_daily_copies_are_kept_and_nothing_else_goes() {
        let root = TempDir::new();
        let path = root.file("cubix.db");
        let db = open(&path).unwrap();
        db.execute_batch("CREATE TABLE backup_probe(x); INSERT INTO backup_probe VALUES (42);").unwrap();
        let dir = directory(&path).unwrap();
        assert_eq!(dir, root.file("backups"));
        fs::create_dir(&dir).unwrap();
        for other in ["manual-snapshot.db", "cubix-latest.db", "cubix-2020-01-01.db.tmp"] {
            fs::write(dir.join(other), "keep").unwrap();
        }
        // What a copy killed halfway left goes with the next one of its day.
        for end in [".tmp", ".tmp-journal"] {
            fs::write(dir.join(format!("cubix-2026-10-01.db{end}")), "half").unwrap();
        }
        for day in 1..=9 {
            daily(&path, &dir, &name(&format!("2026-10-0{day}"))).unwrap();
        }
        let mut names: Vec<_> = fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        let kept = (3..=9).map(|day| format!("cubix-2026-10-0{day}.db"));
        let want: Vec<_> = ["cubix-2020-01-01.db.tmp".to_owned()].into_iter().chain(kept).chain(["cubix-latest.db".into(), "manual-snapshot.db".into()]).collect();
        assert_eq!(names, want);
        // A copy is a database of its own.
        let last = dir.join("cubix-2026-10-09.db");
        assert_eq!(fs::metadata(&last).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(exec(&open(&last).unwrap(), "UPDATE backup_probe SET x=x WHERE x=42", []).unwrap(), 1);
        assert!(!is_daily("cubix-2026-02-30.db") && is_daily(&today()));
    }
}
