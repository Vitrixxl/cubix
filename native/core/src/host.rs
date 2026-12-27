//! What the app asks of the program that runs it.
//!
//! The app is compiled twice: into the program itself, and to WebAssembly (native/guest), which that program downloads
//! and runs when it is newer than what it holds (native/vm). In the second case the network, the device and the long
//! computations are the program's own, compiled for the processor: they are asked for here by name, their arguments and
//! their answer in bytes (`wire`). A name that this host does not know has no answer, and the app does without: a name is
//! never given another meaning, its next version has another one.
#[cfg(target_family = "wasm")]
mod asked {
    #[link(wasm_import_module = "qbix")]
    unsafe extern "C" {
        fn call(name: *const u8, name_len: usize, args: *const u8, args_len: usize) -> i32;
        fn take(to: *mut u8);
        fn wake(ms: u32);
    }

    /// Asks the host for `name`, on this thread, until it answers.
    pub fn ask(name: &str, args: &[u8]) -> Option<Vec<u8>> {
        // SAFETY: the host reads both slices within the call; `take` writes what `call` said the length of.
        unsafe {
            let len = usize::try_from(call(name.as_ptr(), name.len(), args.as_ptr(), args.len())).ok()?;
            let mut out = Vec::with_capacity(len);
            take(out.as_mut_ptr());
            out.set_len(len);
            Some(out)
        }
    }

    /// Asks for a frame after a delay, from any thread.
    pub fn frame_in(delay: std::time::Duration) {
        // SAFETY: a number, handed over.
        unsafe { wake(delay.as_millis().min(u32::MAX as u128) as u32) }
    }
}
#[cfg(target_family = "wasm")]
pub use asked::{ask, frame_in};

/// How many cores there are for what can be shared between them.
pub fn cores() -> usize {
    #[cfg(target_family = "wasm")]
    let n = ask("cores", &[]).and_then(|a| crate::wire::In(&a).u32()).map(|n| n as usize);
    #[cfg(not(target_family = "wasm"))]
    let n = std::thread::available_parallelism().ok().map(|n| n.get());
    n.unwrap_or(4).clamp(1, 8)
}

/// Answers the app that is run (native/vm): None for what is not known here.
#[cfg(not(target_family = "wasm"))]
pub fn answer(name: &str, args: &[u8]) -> Option<Vec<u8>> { crate::heavy::answer(name, args).or_else(|| crate::net::answer(name, args)).or_else(|| match name {
    "zone" => Some(crate::date::zone()),
    "cores" => Some(crate::wire::Out::new().u32(cores() as u32).done()),
    _ => None,
}) }
