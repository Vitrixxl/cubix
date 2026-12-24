//! What makes a copy of the store cost nothing, so that it can be written, summed up or sent away from the interface:
//! `Rows` (a long list in blocks shared between its copies until one of them changes), `Shared` (the same for one
//! value) and `Word` (a word met in thousands of rows, kept once).
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashSet;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

/// A number no other state of anything has had: two copies of the same one hold the same thing.
fn version() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}

/// What a list is made of: rows known by an id, and what is worked out once of each block of them (`Digest`), for the
/// questions that need not read every row.
pub trait Row: Clone + PartialEq + Send + Sync + 'static {
    type Id: Eq + std::hash::Hash + Clone + PartialEq + Send + Serialize + serde::de::DeserializeOwned;
    type Digest: Send + Sync;
    fn id(&self) -> Self::Id;
    fn digest(rows: &[Self]) -> Self::Digest;
    /// Whether a block may hold the row `id`, as its digest tells.
    fn may_hold(_: &Self::Digest, _: &Self::Id) -> bool { true }
}

pub struct Block<T: Row> {
    rows: Vec<T>,
    digest: OnceLock<T::Digest>,
}

impl<T: Row> Clone for Block<T> {
    fn clone(&self) -> Self {
        // A row is about to be added: the room for it, not twice the block's.
        let mut rows = Vec::with_capacity(self.rows.len() + 8);
        rows.extend_from_slice(&self.rows);
        Block { rows, digest: OnceLock::new() }
    }
}

impl<T: Row> Block<T> {
    fn new(rows: Vec<T>) -> Arc<Self> { Arc::new(Block { rows, digest: OnceLock::new() }) }
    fn digest(&self) -> &T::Digest { self.digest.get_or_init(|| T::digest(&self.rows)) }
}

/// How many rows a block holds: few enough that changing one of them, which copies the block, takes a moment.
const BLOCK: usize = 256;

pub struct Rows<T: Row> {
    blocks: Vec<Arc<Block<T>>>,
    /// Where each block begins.
    starts: Vec<usize>,
    len: usize,
    version: u64,
}

impl<T: Row> Default for Rows<T> {
    fn default() -> Self { Rows { blocks: vec![], starts: vec![], len: 0, version: version() } }
}

impl<T: Row> Clone for Rows<T> {
    fn clone(&self) -> Self { Rows { blocks: self.blocks.clone(), starts: self.starts.clone(), len: self.len, version: self.version } }
}

impl<T: Row + std::fmt::Debug> std::fmt::Debug for Rows<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.debug_list().entries(self.iter()).finish() }
}

type Inside<'a, T> = fn(&'a Arc<Block<T>>) -> std::slice::Iter<'a, T>;
pub type Iter<'a, T> = std::iter::FlatMap<std::slice::Iter<'a, Arc<Block<T>>>, std::slice::Iter<'a, T>, Inside<'a, T>>;

impl<T: Row> Rows<T> {
    pub fn iter(&self) -> Iter<'_, T> { self.blocks.iter().flat_map((|b| b.rows.iter()) as Inside<'_, T>) }
    pub fn len(&self) -> usize { self.len }
    pub fn is_empty(&self) -> bool { self.len == 0 }
    /// The same number: the same rows, whatever happened to either copy since.
    pub fn version(&self) -> u64 { self.version }
    pub fn last(&self) -> Option<&T> { self.blocks.last().and_then(|b| b.rows.last()) }
    pub fn get(&self, i: usize) -> Option<&T> {
        let b = self.starts.partition_point(|&s| s <= i).checked_sub(1)?;
        self.blocks[b].rows.get(i - self.starts[b])
    }

    /// The blocks: what is worked out of each, and its rows.
    pub fn blocks(&self) -> impl Iterator<Item = (&T::Digest, &[T])> { self.blocks.iter().map(|b| (b.digest(), b.rows.as_slice())) }
    /// What is worked out of each block.
    pub fn digests(&self) -> impl DoubleEndedIterator<Item = &T::Digest> { self.blocks.iter().map(|b| b.digest()) }
    /// The rows of the blocks whose digest says they are worth reading.
    pub fn within<'a>(&'a self, worth: impl Fn(&T::Digest) -> bool + 'a) -> impl DoubleEndedIterator<Item = &'a T> { self.blocks.iter().filter(move |b| worth(b.digest())).flat_map(|b| b.rows.iter()) }

    /// Where the row `id` is, the newest looked at first.
    pub fn place(&self, id: &T::Id) -> Option<usize> { (0..self.blocks.len()).rev().filter(|&b| T::may_hold(self.blocks[b].digest(), id)).find_map(|b| Some(self.starts[b] + self.blocks[b].rows.iter().rposition(|r| r.id() == *id)?)) }
    pub fn find(&self, id: &T::Id) -> Option<&T> { self.blocks.iter().rev().filter(|b| T::may_hold(b.digest(), id)).find_map(|b| b.rows.iter().rev().find(|r| r.id() == *id)) }

    pub fn partition_point(&self, before: impl Fn(&T) -> bool) -> usize {
        let b = self.blocks.partition_point(|b| b.rows.last().is_some_and(&before));
        self.blocks.get(b).map_or(self.len, |k| self.starts[b] + k.rows.partition_point(before))
    }

    /// The block changed: its own from now on, with nothing worked out of it.
    fn open(&mut self, b: usize) -> &mut Vec<T> {
        self.version = version();
        let block = Arc::make_mut(&mut self.blocks[b]);
        block.digest = OnceLock::new();
        &mut block.rows
    }

    fn count(&mut self, from: usize) {
        self.blocks.retain(|b| !b.rows.is_empty());
        self.starts.truncate(from);
        self.len = match from { 0 => 0, b => self.starts[b - 1] + self.blocks[b - 1].rows.len() };
        for b in &self.blocks[from..] {
            self.starts.push(self.len);
            self.len += b.rows.len();
        }
    }

    pub fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        let b = self.starts.partition_point(|&s| s <= i).checked_sub(1).filter(|_| i < self.len)?;
        let i = i - self.starts[b];
        self.open(b).get_mut(i)
    }
    pub fn find_mut(&mut self, id: &T::Id) -> Option<&mut T> {
        let i = self.place(id)?;
        self.get_mut(i)
    }
    pub fn last_mut(&mut self) -> Option<&mut T> { self.get_mut(self.len.checked_sub(1)?) }

    pub fn push(&mut self, row: T) { self.insert(self.len, row) }

    pub fn insert(&mut self, i: usize, row: T) {
        // Past the last one of a full block: a new one, the others left as they are.
        if i == self.len && self.blocks.last().is_none_or(|b| b.rows.len() >= BLOCK) {
            self.version = version();
            self.blocks.push(Block::new(vec![row]));
            return self.count(self.blocks.len() - 1);
        }
        let b = self.starts.partition_point(|&s| s <= i) - 1;
        let at = i - self.starts[b];
        let rows = self.open(b);
        rows.insert(at, row);
        if rows.len() > 2 * BLOCK {
            let half = rows.split_off(BLOCK);
            self.blocks.insert(b + 1, Block::new(half));
        }
        self.count(b);
    }

    pub fn remove(&mut self, i: usize) -> T {
        assert!(i < self.len, "row {i} of {}", self.len);
        let b = self.starts.partition_point(|&s| s <= i) - 1;
        let at = i - self.starts[b];
        let row = self.open(b).remove(at);
        self.count(b);
        row
    }

    /// Keeps the rows `keep` says; a block that keeps them all stays as it is.
    pub fn retain(&mut self, keep: impl Fn(&T) -> bool) {
        for b in 0..self.blocks.len() {
            if !self.blocks[b].rows.iter().all(&keep) { self.open(b).retain(&keep) }
        }
        self.count(0);
    }

    pub fn clear(&mut self) { if self.len > 0 { *self = Rows::default() } }

    /// From lists read apart, one after the other.
    pub fn of(parts: impl IntoIterator<Item = Vec<T>>) -> Self {
        let mut out = Rows::default();
        for part in parts {
            let mut rows = part.into_iter();
            loop {
                let block: Vec<T> = rows.by_ref().take(BLOCK).collect();
                if block.is_empty() { break }
                out.blocks.push(Block::new(block));
            }
        }
        out.count(0);
        out
    }

    /// Lists read apart, put end to end.
    pub fn join(parts: Vec<Self>) -> Self {
        let mut out = Rows { blocks: parts.into_iter().flat_map(|p| p.blocks).collect(), ..Rows::default() };
        out.count(0);
        out
    }

    /// What changed since `was`, an earlier copy: the rows added or altered as they are now, and those altered or gone as
    /// they were. Only the blocks no longer shared are read.
    pub fn changes<'a>(&'a self, was: &'a Self) -> (Vec<&'a T>, Vec<&'a T>) {
        if self.version == was.version { return (vec![], vec![]) }
        let apart = |of: &'a Self, from: &Self| -> Vec<&'a T> {
            let shared: HashSet<*const Block<T>> = from.blocks.iter().map(Arc::as_ptr).collect();
            of.blocks.iter().filter(|b| !shared.contains(&Arc::as_ptr(b))).flat_map(|b| b.rows.iter()).collect()
        };
        let (now, before) = (apart(self, was), apart(was, self));
        let by: std::collections::HashMap<T::Id, &T> = before.iter().map(|r| (r.id(), *r)).collect();
        let same: HashSet<T::Id> = now.iter().filter(|r| by.get(&r.id()) == Some(r)).map(|r| r.id()).collect();
        (now.into_iter().filter(|r| !same.contains(&r.id())).collect(), before.into_iter().filter(|r| !same.contains(&r.id())).collect())
    }
}

impl<'a, T: Row> IntoIterator for &'a Rows<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;
    fn into_iter(self) -> Iter<'a, T> { self.iter() }
}

impl<T: Row> FromIterator<T> for Rows<T> {
    fn from_iter<I: IntoIterator<Item = T>>(rows: I) -> Self { Rows::of([rows.into_iter().collect()]) }
}

impl<T: Row + Serialize> Serialize for Rows<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = s.serialize_seq(Some(self.len))?;
        for r in self { seq.serialize_element(r)? }
        seq.end()
    }
}

impl<'de, T: Row + Deserialize<'de>> Deserialize<'de> for Rows<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> { Ok(Rows::of([Vec::deserialize(d)?])) }
}

/// A value shared between the store's copies until one of them changes it.
pub struct Shared<T>(Arc<T>, u64);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self { Shared(self.0.clone(), self.1) }
}

impl<T> Shared<T> {
    /// The same number: the same value.
    pub fn version(&self) -> u64 { self.1 }
}
impl<T: Default> Default for Shared<T> {
    fn default() -> Self { T::default().into() }
}
impl<T> From<T> for Shared<T> {
    fn from(v: T) -> Self { Shared(Arc::new(v), version()) }
}
impl<T> Deref for Shared<T> {
    type Target = T;
    fn deref(&self) -> &T { &self.0 }
}
impl<T: Clone> DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.1 = version();
        Arc::make_mut(&mut self.0)
    }
}
impl<T: std::fmt::Debug> std::fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.0.fmt(f) }
}
impl<T: Serialize> Serialize for Shared<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { self.0.serialize(s) }
}
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Shared<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> { Ok(T::deserialize(d)?.into()) }
}

/// A word met in thousands of rows (a puzzle, a way of solving, a case): kept once for the whole run, copied and compared
/// as a pointer. For the few words there are of a kind, never for what one writes.
#[derive(Clone, Copy, PartialOrd, Ord)]
pub struct Word(&'static &'static str);

impl Word {
    pub fn new(word: &str) -> Word {
        // The last words met are found without the lock: a file read is the same few, tens of thousands of times.
        thread_local! { static MET: std::cell::RefCell<Vec<Option<Word>>> = const { std::cell::RefCell::new(vec![]) }; }
        let b = word.as_bytes();
        let end = b.len().wrapping_sub(1);
        let at = |i: usize| b.get(i).copied().unwrap_or(0) as usize;
        let slot = (b.len() + 31 * at(end) + 131 * at(end.wrapping_sub(1)) + 7 * at(0) + 17 * at(4)) % 1024;
        MET.with_borrow_mut(|met| {
            if met.is_empty() { met.resize(1024, None) }
            match met[slot] {
                Some(w) if *w.0 == word => w,
                _ => *met[slot].insert(Self::keep(word)),
            }
        })
    }

    fn keep(word: &str) -> Word {
        static ALL: Mutex<Option<std::collections::HashMap<&'static str, Word>>> = Mutex::new(None);
        let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
        let all = all.get_or_insert_default();
        if let Some(w) = all.get(word) { return *w }
        let text: &'static str = Box::leak(word.to_string().into_boxed_str());
        let w = Word(Box::leak(Box::new(text)));
        all.insert(text, w);
        w
    }

    pub fn as_str(&self) -> &'static str { self.0 }
}

impl PartialEq for Word {
    fn eq(&self, other: &Word) -> bool { std::ptr::eq(self.0, other.0) }
}
impl Eq for Word {}
impl std::hash::Hash for Word {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) { (self.0 as *const &str).hash(h) }
}
impl PartialEq<str> for Word {
    fn eq(&self, other: &str) -> bool { *self.0 == other }
}
impl PartialEq<&str> for Word {
    fn eq(&self, other: &&str) -> bool { *self.0 == *other }
}
impl PartialEq<String> for Word {
    fn eq(&self, other: &String) -> bool { *self.0 == other }
}
impl Deref for Word {
    type Target = str;
    fn deref(&self) -> &str { self.0 }
}
impl From<&str> for Word {
    fn from(s: &str) -> Word { Word::new(s) }
}
impl std::fmt::Debug for Word {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Debug::fmt(*self.0, f) }
}
impl std::fmt::Display for Word {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.0) }
}
impl Serialize for Word {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { s.serialize_str(self.0) }
}
impl<'de> Deserialize<'de> for Word {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl serde::de::Visitor<'_> for V {
            type Value = Word;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("a word") }
            fn visit_str<E>(self, s: &str) -> Result<Word, E> { Ok(Word::new(s)) }
        }
        d.deserialize_str(V)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Row for i64 {
        type Id = i64;
        type Digest = (i64, i64);
        fn id(&self) -> i64 { *self }
        fn digest(rows: &[i64]) -> (i64, i64) { (*rows.iter().min().unwrap(), *rows.iter().max().unwrap()) }
        fn may_hold(d: &(i64, i64), id: &i64) -> bool { (d.0..=d.1).contains(id) }
    }

    /// Whatever is done to it, it holds what a plain list would, and its copies keep what they had.
    #[test]
    fn a_list_like_any_other() {
        let (mut rows, mut plain): (Rows<i64>, Vec<i64>) = (Rows::default(), vec![]);
        let mut rng = crate::Rng::new(3);
        let mut below = |n: usize| (rng.next() % n.max(1) as u64) as usize;
        let mut kept = vec![];
        for step in 0..6000i64 {
            match below(10) {
                0..=5 => { rows.push(step); plain.push(step) }
                6 | 7 => { let i = below(plain.len() + 1); rows.insert(i, step); plain.insert(i, step) }
                8 if !plain.is_empty() => { let i = below(plain.len()); assert_eq!(rows.remove(i), plain.remove(i)) }
                9 if below(200) == 0 => { let k = 2 + below(9) as i64; rows.retain(|x| x % k != 0); plain.retain(|x| x % k != 0) }
                _ => {}
            }
            if step % 700 == 0 { kept.push((rows.clone(), plain.clone())) }
        }
        kept.push((rows, plain));
        assert!(kept.iter().filter(|k| k.1.len() > 2 * BLOCK).count() > 3);
        for (rows, plain) in &kept {
            assert_eq!(rows.len(), plain.len());
            assert!(rows.iter().eq(plain.iter()) && rows.iter().rev().eq(plain.iter().rev()));
            assert!((0..plain.len() + 2).all(|i| rows.get(i) == plain.get(i)));
            assert!(plain.iter().enumerate().all(|(i, id)| rows.place(id) == Some(i) && rows.find(id) == Some(id)));
            assert_eq!((rows.place(&-5), rows.last()), (None, plain.last()));
        }
        // From one copy to the next, the changes alone: applied to the first, they give the second.
        for pair in kept.windows(2) {
            let (put, out) = pair[1].0.changes(&pair[0].0);
            let mut ids: HashSet<i64> = pair[0].1.iter().copied().collect();
            out.iter().for_each(|x| { ids.remove(x); });
            ids.extend(put.into_iter().copied());
            assert_eq!(ids, pair[1].1.iter().copied().collect());
        }
        let sorted: Rows<i64> = (0..3000).map(|x| x * 2).collect();
        for x in [-1, 0, 1, 511, 512, 1024, 5997, 5998, 9000] { assert_eq!(sorted.partition_point(|r| *r < x), (0..3000).filter(|r| r * 2 < x).count()) }
        // A row added to a shared list leaves its other blocks shared: only the last one is read again.
        let mut more = sorted.clone();
        more.push(7000);
        assert_eq!(more.changes(&sorted), (vec![&7000], vec![]));
        assert!(more.version() != sorted.version() && sorted.clone().version() == sorted.version());
    }

    #[test]
    fn a_word_is_kept_once() {
        let (a, b) = (Word::new("one-handed"), std::thread::spawn(|| Word::new("one-handed")).join().unwrap());
        assert!(a == b && a == "one-handed" && a != Word::new("standard"));
        assert_eq!(serde_json::to_string(&a).unwrap(), "\"one-handed\"");
        assert_eq!(serde_json::from_str::<Word>("\"one\\u002dhanded\"").unwrap(), a);
    }
}
