//! For WebAssembly with threads (wasm32-wasip1-threads), whose own way to wait (`wasm_atomic`) is not in stable Rust: the
//! standard library's, which has it. As `unix.rs` does with a mutex and a condition of the system's.
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Instant;

pub struct ThreadParker {
    parked: Mutex<bool>,
    changed: Condvar,
}

impl ThreadParker {
    fn lock(&self) -> MutexGuard<'_, bool> { self.parked.lock().unwrap_or_else(PoisonError::into_inner) }
}

impl super::ThreadParkerT for ThreadParker {
    type UnparkHandle = UnparkHandle;

    const IS_CHEAP_TO_CONSTRUCT: bool = true;

    #[inline]
    fn new() -> ThreadParker { ThreadParker { parked: Mutex::new(false), changed: Condvar::new() } }

    #[inline]
    unsafe fn prepare_park(&self) { *self.lock() = true; }

    #[inline]
    unsafe fn timed_out(&self) -> bool { *self.lock() }

    #[inline]
    unsafe fn park(&self) {
        let mut parked = self.lock();
        while *parked { parked = self.changed.wait(parked).unwrap_or_else(PoisonError::into_inner) }
    }

    #[inline]
    unsafe fn park_until(&self, timeout: Instant) -> bool {
        let mut parked = self.lock();
        while *parked {
            let left = timeout.saturating_duration_since(Instant::now());
            if left.is_zero() { return false }
            parked = self.changed.wait_timeout(parked, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }

    #[inline]
    unsafe fn unpark_lock(&self) -> UnparkHandle {
        // SAFETY: the thread parked here does not go on, nor end, before the lock is let go of (`unpark`), and this with it.
        let own: &'static ThreadParker = unsafe { &*(self as *const ThreadParker) };
        UnparkHandle { parked: own.lock(), changed: &own.changed }
    }
}

pub struct UnparkHandle {
    parked: MutexGuard<'static, bool>,
    changed: &'static Condvar,
}

impl super::UnparkHandleT for UnparkHandle {
    #[inline]
    unsafe fn unpark(mut self) {
        *self.parked = false;
        // Told while the lock is held: once it is let go of, the condition may be gone with its thread.
        self.changed.notify_one();
    }
}

#[inline]
pub fn thread_yield() { thread::yield_now(); }
