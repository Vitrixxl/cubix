//! The time the app counts and moves by: the machine's, or one held still and moved on by hand, so that the bench
//! (native/bench) films a motion frame by frame, the same every time.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How far the held clock has gone since it was, in nanoseconds; `FREE` while the machine's is followed.
static HELD: AtomicU64 = AtomicU64::new(FREE);
static SINCE: OnceLock<Instant> = OnceLock::new();
const FREE: u64 = u64::MAX;

pub fn now() -> Instant {
    match HELD.load(Ordering::Relaxed) {
        FREE => Instant::now(),
        gone => *SINCE.get_or_init(Instant::now) + Duration::from_nanos(gone),
    }
}

/// Holds the clock still, from now on moved by `advance` alone.
pub fn hold() {
    SINCE.get_or_init(Instant::now);
    HELD.store(0, Ordering::Relaxed);
}

pub fn advance(by: Duration) { HELD.fetch_add(by.as_nanos() as u64, Ordering::Relaxed); }
