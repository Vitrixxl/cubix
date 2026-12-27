//! The time the app counts and moves by: the machine's, or one held still and moved on by hand, so that the bench
//! (native/bench) films a motion frame by frame, the same every time.
use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How far the held clock has gone since it was, in nanoseconds; `FREE` while the machine's is followed.
static HELD: AtomicU64 = AtomicU64::new(FREE);
static SINCE: OnceLock<Instant> = OnceLock::new();
const FREE: u64 = u64::MAX;

thread_local! {
    /// The moment what this thread does counts from, while `at` runs.
    static AT: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub fn now() -> Instant {
    if let Some(at) = AT.get() { return at }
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

/// How far the clock held has gone, in nanoseconds, if it is held: for another one to be held there (`hold_at`).
pub fn held() -> Option<u64> { Some(HELD.load(Ordering::Relaxed)).filter(|gone| *gone != FREE) }

/// Holds the clock where another one is.
pub fn hold_at(gone: u64) {
    SINCE.get_or_init(Instant::now);
    HELD.store(gone, Ordering::Relaxed);
}

/// Runs `f` as of a moment just gone: what a press does counts from when it was made, not from the frame that answers it.
pub fn at<R>(moment: Instant, f: impl FnOnce() -> R) -> R {
    let before = AT.replace(Some(moment.min(now())));
    let r = f();
    AT.set(before);
    r
}

pub fn advance(by: Duration) { HELD.fetch_add(by.as_nanos() as u64, Ordering::Relaxed); }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_counts_from_when_it_was_made() {
        let now = Instant::now();
        let then = now - Duration::from_millis(12);
        assert_eq!(at(then, super::now), then);
        assert_eq!(at(then, || at(now + Duration::from_secs(9), super::now)), then, "never after what it is in");
        assert!(super::now() >= now);
    }
}
