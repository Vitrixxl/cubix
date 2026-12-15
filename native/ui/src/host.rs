//! What the app asks of the host: the work too heavy to interpret (scrambles), and later the device's services.
//! Compiled into the host (`QBIX_NATIVE`), the app does the same work itself.

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "qbix")]
unsafe extern "C" {
    #[link_name = "scramble"]
    fn host_scramble(event: *const u8, len: u32, out: *mut u8, cap: u32) -> u32;
}

/// A competition scramble of `event` (a WCA event id), empty if the event is unknown.
pub fn scramble(event: &str) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let mut out = vec![0u8; 8192];
        // SAFETY: the host writes at most `cap` bytes at `out`, and reads `len` at `event`.
        let n = unsafe { host_scramble(event.as_ptr(), event.len() as u32, out.as_mut_ptr(), out.len() as u32) };
        out.truncate(n as usize);
        String::from_utf8(out).unwrap_or_default()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::cell::RefCell;
        thread_local!(static RNG: RefCell<scrambler::Rng> = RefCell::new(scrambler::Rng::new(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64))));
        let mut out = String::new();
        RNG.with_borrow_mut(|rng| scrambler::event(event, rng, &mut out));
        out
    }
}
