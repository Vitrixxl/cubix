//! How the app is compiled, wherever it is: what is compiled one way is only run by an engine set the same.
use wasmtime::{Config, Engine, OptLevel};

/// What a thread of the app may stack.
const STACK: usize = 1 << 20;

fn config() -> Config {
    let mut config = Config::new();
    config.cranelift_opt_level(OptLevel::Speed).wasm_threads(true).shared_memory(true).max_wasm_stack(STACK);
    // Where an instruction came from is looked at by nobody here.
    config.generate_address_map(false).native_unwind_info(false).wasm_backtrace_max_frames(None);
    config
}

/// What runs the app here, and compiles it for this processor.
pub fn engine() -> Engine { Engine::new(&config()).expect("wasmtime runs here") }

/// Compiles an app for the processors of `target` (aarch64-linux-android…), any of them.
#[cfg(feature = "cross")]
pub fn compile_for(target: &str, wasm: &[u8]) -> wasmtime::Result<Vec<u8>> {
    let mut config = config();
    config.target(target)?;
    if target.starts_with("x86_64") {
        // What Android asks of every such processor.
        // SAFETY: looked for again as the app is opened: a processor without them does not run it.
        unsafe { for flag in ["has_sse3", "has_ssse3", "has_sse41", "has_sse42", "has_popcnt"] { config.cranelift_flag_enable(flag); } }
    }
    Engine::new(&config)?.precompile_module(wasm)
}
