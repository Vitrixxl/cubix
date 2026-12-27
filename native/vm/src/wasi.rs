//! What the app's standard library asks of a system (WASI, preview 1): the clock, chance, its variables, one folder and
//! what is said on its error output. Nothing else is there: the network and the device are asked for by name
//! (`qbix_core::host`).
use crate::memory::{Errno, FAULT, Memory};
use crate::{Run, dead};
use std::collections::HashMap;
use std::fs::{self, File, Metadata};
use std::io::{ErrorKind, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use wasmtime::{Caller, Linker};

const BAD_FILE: Errno = Errno(8);
const INVALID: Errno = Errno(28);
const NOT_THERE: Errno = Errno(76);

impl From<std::io::Error> for Errno {
    fn from(e: std::io::Error) -> Self {
        Errno(match e.kind() {
            ErrorKind::NotFound => 44,
            ErrorKind::PermissionDenied => 2,
            ErrorKind::AlreadyExists => 20,
            ErrorKind::InvalidInput => 28,
            ErrorKind::IsADirectory => 31,
            ErrorKind::NotADirectory => 54,
            ErrorKind::DirectoryNotEmpty => 55,
            ErrorKind::StorageFull => 51,
            ErrorKind::ReadOnlyFilesystem => 69,
            ErrorKind::Interrupted => 27,
            _ => 29,
        })
    }
}

/// The app's folder as it names it, and as its first file.
pub const FOLDER: &str = "/data";
const ROOT: u32 = 3;

enum Open {
    File(File),
    Folder(PathBuf),
}

/// What the app has of the system.
pub struct System {
    folder: PathBuf,
    variables: Vec<u8>,
    count: u32,
    open: Mutex<(u32, HashMap<u32, Arc<Open>>)>,
    begun: Instant,
    chance: File,
}

/// Where the app's clock begins: it looks at moments before it was opened.
const BEFORE: Duration = Duration::from_secs(30 * 86_400);

impl System {
    pub fn new(folder: &Path) -> std::io::Result<Self> {
        fs::create_dir_all(folder)?;
        // Those that say how the app is to be shown, and in what language.
        let mut own: Vec<(String, String)> = std::env::vars().filter(|(k, _)| (k.starts_with("QBIX_") || k.starts_with("LC_") || k == "LANG") && k != "QBIX_DATA_DIR").collect();
        own.push(("QBIX_DATA_DIR".into(), FOLDER.into()));
        let variables = own.iter().flat_map(|(k, v)| format!("{k}={v}\0").into_bytes()).collect();
        let open = HashMap::from([(ROOT, Arc::new(Open::Folder(folder.into())))]);
        Ok(Self { folder: folder.into(), variables, count: own.len() as u32, open: Mutex::new((ROOT, open)), begun: Instant::now(), chance: File::open("/dev/urandom")? })
    }

    fn get(&self, fd: u32) -> Result<Arc<Open>, Errno> { self.open.lock().map_err(|_| BAD_FILE)?.1.get(&fd).cloned().ok_or(BAD_FILE) }

    fn keep(&self, open: Open) -> Result<u32, Errno> {
        let mut all = self.open.lock().map_err(|_| BAD_FILE)?;
        all.0 += 1;
        let fd = all.0;
        all.1.insert(fd, Arc::new(open));
        Ok(fd)
    }

    /// A path of the app's, from an open folder: never out of it.
    fn path(&self, fd: u32, path: &str) -> Result<PathBuf, Errno> {
        let Open::Folder(from) = &*self.get(fd)? else { return Err(Errno(54)) };
        if !Path::new(path).components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) { return Err(NOT_THERE) }
        debug_assert!(from.starts_with(&self.folder));
        Ok(from.join(path))
    }
}

/// Runs `f` on an open file.
fn on_file<T>(s: &System, fd: u32, f: impl FnOnce(&File) -> Result<T, Errno>) -> Result<T, Errno> { match &*s.get(fd)? { Open::File(file) => f(file), Open::Folder(_) => Err(Errno(31)) } }

/// Runs `f` on each of the app's pieces of memory in turn, until one is not filled: how much was moved.
fn pieces(m: &Memory, list: u32, n: u32, mut f: impl FnMut(&mut [u8]) -> Result<usize, Errno>) -> Result<u32, Errno> {
    let mut moved = 0;
    for i in 0..n {
        let at = list.checked_add(i * 8).ok_or(FAULT)?;
        let piece = m.room(m.u32(at)?, m.u32(at + 4)? as usize)?;
        let len = piece.len();
        let done = f(piece)?;
        moved += done as u32;
        if done < len { break }
    }
    Ok(moved)
}

fn kind(folder: bool) -> u8 { if folder { 3 } else { 4 } }

fn put_about(m: &Memory, to: u32, about: &Metadata) -> Result<(), Errno> {
    let mut out = [0u8; 64];
    out[16] = kind(about.is_dir());
    out[24..32].copy_from_slice(&1u64.to_le_bytes());
    out[32..40].copy_from_slice(&about.len().to_le_bytes());
    let changed = about.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64);
    for at in [40, 48, 56] { out[at..at + 8].copy_from_slice(&changed.to_le_bytes()) }
    m.write(to, &out)
}

fn now(s: &System, clock: u32) -> Result<Duration, Errno> {
    match clock {
        0 => SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_err(|_| INVALID),
        1 => Ok(BEFORE + s.begun.elapsed()),
        _ => Err(INVALID),
    }
}

fn number(m: &Memory, from: u32) -> Result<u64, Errno> { Ok(u64::from_le_bytes(m.read(from, 8)?.try_into().map_err(|_| FAULT)?)) }

/// Waits as long as the first of the clocks it is given says: all that a thread that sleeps asks.
fn wait(s: &System, m: &Memory, asked: u32, told: u32, n: u32, count: u32) -> Result<(), Errno> {
    let mut first: Option<(Duration, u64)> = None;
    for i in 0..n {
        let at = asked + i * 48;
        if m.read(at + 8, 1)?[0] != 0 { return Err(Errno(58)) }
        let (clock, mut lasts) = (m.u32(at + 16)?, Duration::from_nanos(number(m, at + 24)?));
        if m.read(at + 40, 1)?[0] & 1 == 1 { lasts = lasts.saturating_sub(now(s, clock)?) }
        if first.is_none_or(|f| lasts < f.0) { first = Some((lasts, number(m, at)?)) }
    }
    let (lasts, who) = first.ok_or(INVALID)?;
    std::thread::sleep(lasts);
    let mut event = [0u8; 32];
    event[..8].copy_from_slice(&who.to_le_bytes());
    m.write(told, &event)?;
    m.put_u32(count, 1)
}

/// The entries of a folder from the `from`th on, as many as fit.
fn list(m: &Memory, folder: &Path, room: u32, len: u32, from: u64, used: u32) -> Result<(), Errno> {
    let mut names: Vec<(String, bool)> = [".", ".."].map(|n| (n.to_string(), true)).into();
    let mut own: Vec<(String, bool)> = fs::read_dir(folder)?.flatten().filter_map(|e| Some((e.file_name().into_string().ok()?, e.file_type().ok()?.is_dir()))).collect();
    own.sort();
    names.extend(own);
    let mut out = vec![];
    for (i, (name, folder)) in names.iter().enumerate().skip(from as usize) {
        out.extend((i as u64 + 1).to_le_bytes());
        out.extend((i as u64 + 1).to_le_bytes());
        out.extend((name.len() as u32).to_le_bytes());
        out.extend([kind(*folder), 0, 0, 0]);
        out.extend(name.as_bytes());
        if out.len() >= len as usize { break }
    }
    out.truncate(len as usize);
    m.write(room, &out)?;
    m.put_u32(used, out.len() as u32)
}

type Asked<'a> = Caller<'a, Run>;

pub fn add(linker: &mut Linker<Run>) -> wasmtime::Result<()> {
    const WASI: &str = "wasi_snapshot_preview1";
    /// A function of WASI's: its arguments, then what it does with the system and the app's memory.
    macro_rules! wasi {
        ($($name:ident($($a:ident: $t:ty),*) = |$s:ident, $m:ident| $body:expr;)*) => {$(
            linker.func_wrap(WASI, stringify!($name), |caller: Asked<'_>, $($a: $t),*| -> wasmtime::Result<i32> {
                dead(caller.data())?;
                let ($s, $m) = (&caller.data().shared.system, &caller.data().shared.memory);
                let _ = &$s;
                let did: Result<(), Errno> = (|| $body)();
                Ok(did.map_or_else(|e| e.0, |()| 0))
            })?;
        )*};
    }
    wasi! {
        random_get(to: u32, len: u32) = |s, m| Ok((&s.chance).read_exact(m.room(to, len as usize)?)?);
        environ_sizes_get(count: u32, size: u32) = |s, m| { m.put_u32(count, s.count)?; m.put_u32(size, s.variables.len() as u32) };
        environ_get(list: u32, to: u32) = |s, m| {
            m.write(to, &s.variables)?;
            let starts = std::iter::once(0).chain(s.variables.iter().enumerate().filter(|(_, b)| **b == 0).map(|(i, _)| i as u32 + 1));
            for (i, start) in (0..s.count).zip(starts) { m.put_u32(list + i * 4, to + start)? }
            Ok(())
        };
        clock_time_get(clock: u32, _within: u64, to: u32) = |s, m| m.write(to, &(now(s, clock)?.as_nanos() as u64).to_le_bytes());
        fd_close(fd: u32) = |s, _m| s.open.lock().map_err(|_| BAD_FILE)?.1.remove(&fd).map(|_| ()).ok_or(BAD_FILE);
        fd_fdstat_get(fd: u32, to: u32) = |s, m| {
            let mut out = [0xffu8; 24];
            out[..8].fill(0);
            out[0] = if fd < ROOT { 2 } else { kind(matches!(&*s.get(fd)?, Open::Folder(_))) };
            m.write(to, &out)
        };
        fd_filestat_get(fd: u32, to: u32) = |s, m| match &*s.get(fd)? { Open::File(f) => put_about(m, to, &f.metadata()?), Open::Folder(p) => put_about(m, to, &fs::metadata(p)?) };
        fd_filestat_set_size(fd: u32, size: u64) = |s, _m| on_file(s, fd, |f| Ok(f.set_len(size)?));
        fd_prestat_get(fd: u32, to: u32) = |_s, m| if fd == ROOT { m.write(to, &[0; 4])?; m.put_u32(to + 4, FOLDER.len() as u32) } else { Err(BAD_FILE) };
        fd_prestat_dir_name(fd: u32, to: u32, len: u32) = |_s, m| if fd == ROOT { m.write(to, FOLDER.as_bytes().get(..len as usize).ok_or(INVALID)?) } else { Err(BAD_FILE) };
        fd_read(fd: u32, list: u32, n: u32, done: u32) = |s, m| { let read = on_file(s, fd, |mut f| pieces(m, list, n, |to| Ok(f.read(to)?)))?; m.put_u32(done, read) };
        fd_write(fd: u32, list: u32, n: u32, done: u32) = |s, m| {
            let written = if fd < ROOT {
                let mut said = vec![];
                let len = pieces(m, list, n, |from| { said.extend_from_slice(from); Ok(from.len()) })?;
                crate::log(String::from_utf8_lossy(&said).trim_end());
                len
            } else {
                on_file(s, fd, |mut f| pieces(m, list, n, |from| Ok(f.write(from)?)))?
            };
            m.put_u32(done, written)
        };
        fd_seek(fd: u32, by: i64, from: u32, to: u32) = |s, m| {
            let from = match from { 0 => std::io::SeekFrom::Start(by as u64), 1 => std::io::SeekFrom::Current(by), 2 => std::io::SeekFrom::End(by), _ => return Err(INVALID) };
            let at = on_file(s, fd, |mut f| Ok(f.seek(from)?))?;
            m.write(to, &at.to_le_bytes())
        };
        fd_sync(fd: u32) = |s, _m| match &*s.get(fd)? { Open::File(f) => Ok(f.sync_all()?), Open::Folder(p) => Ok(File::open(p)?.sync_all()?) };
        fd_readdir(fd: u32, room: u32, len: u32, from: u64, used: u32) = |s, m| match &*s.get(fd)? { Open::Folder(p) => list(m, p, room, len, from, used), Open::File(_) => Err(Errno(54)) };
        path_create_directory(fd: u32, path: u32, len: u32) = |s, m| Ok(fs::create_dir(s.path(fd, m.text(path, len)?)?)?);
        path_filestat_get(fd: u32, _follow: u32, path: u32, len: u32, to: u32) = |s, m| put_about(m, to, &fs::metadata(s.path(fd, m.text(path, len)?)?)?);
        path_rename(fd: u32, path: u32, len: u32, to_fd: u32, to: u32, to_len: u32) = |s, m| Ok(fs::rename(s.path(fd, m.text(path, len)?)?, s.path(to_fd, m.text(to, to_len)?)?)?);
        path_unlink_file(fd: u32, path: u32, len: u32) = |s, m| Ok(fs::remove_file(s.path(fd, m.text(path, len)?)?)?);
        path_open(fd: u32, _follow: u32, path: u32, len: u32, how: u32, rights: u64, _inherited: u64, flags: u32, to: u32) = |s, m| {
            let path = s.path(fd, m.text(path, len)?)?;
            let (create, folder, exclusive, truncate) = (how & 1 != 0, how & 2 != 0, how & 4 != 0, how & 8 != 0);
            let open = if path.is_dir() {
                Open::Folder(path)
            } else if folder {
                return Err(Errno(if path.exists() { 54 } else { 44 }));
            } else {
                let (read, write, append) = (rights & 1 << 1 != 0, rights & 1 << 6 != 0, flags & 1 != 0);
                Open::File(File::options().read(read).write(write && !append).append(append).create(create).create_new(create && exclusive).truncate(truncate).open(path)?)
            };
            m.put_u32(to, s.keep(open)?)
        };
        poll_oneoff(asked: u32, told: u32, n: u32, count: u32) = |s, m| wait(s, m, asked, told, n, count);
        sched_yield() = |_s, _m| { std::thread::yield_now(); Ok(()) };
    }
    linker.func_wrap(WASI, "proc_exit", |_: Asked<'_>, code: i32| -> wasmtime::Result<()> { Err(wasmtime::Error::msg(format!("the app ended ({code})"))) })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_never_leaves_the_folder() {
        let folder = std::env::temp_dir().join(format!("qbix-wasi-{}", std::process::id()));
        let s = System::new(&folder).unwrap();
        assert_eq!(s.path(ROOT, "qbix.json"), Ok(folder.join("qbix.json")));
        assert_eq!(s.path(ROOT, "./ota/a"), Ok(folder.join("./ota/a")));
        for out in ["../x", "a/../../x", "/etc/passwd", "a/.."] { assert_eq!(s.path(ROOT, out), Err(NOT_THERE), "{out}") }
        assert_eq!(s.path(9, "a"), Err(BAD_FILE));
        fs::remove_dir(&folder).unwrap();
    }
}
