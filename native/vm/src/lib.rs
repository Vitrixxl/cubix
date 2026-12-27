//! Runs the app compiled to WebAssembly (native/guest) as the host would its own: the same frames, asked for in the same
//! way (`Vm::frame`), in the same window.
//!
//! It is compiled for the processor before it runs (`compile`), once: what a frame takes is close to what the app compiled
//! into the host takes, and what keeps a processor busy for long is the host's own (`qbix_core::heavy`). It has a memory of
//! its own and nothing of the device but what `qbix_core::host` and `wasi` give it. Its threads are the system's, each with
//! an instance of the module over that one memory (wasi-threads).
mod memory;
pub mod updates;
mod wasi;

use egui::ColorImage;
use memory::Memory;
use qbix_ui::engine::Given;
use qbix_ui::frame::{self, Drawn, Layer};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use wasmtime::{Caller, Config, Engine, Error, InstancePre, Linker, Module, OptLevel, Result, SharedMemory, Store, TypedFunc};

/// What a thread of the app may stack, and what its host's thread has for it and for what it asks.
const STACK: usize = 1 << 20;
const THREAD: usize = 4 << 20;

type Wake = dyn Fn(Duration) + Send + Sync;

/// What the threads of one app share.
struct Shared {
    memory: Memory,
    system: wasi::System,
    wake: Box<Wake>,
    /// How the threads begin; set once the app is linked.
    threads: OnceLock<InstancePre<Run>>,
    last: AtomicU32,
    /// The app is over: closed, or one of its threads failed, whose locks nobody lets go of.
    over: AtomicBool,
}

/// What each thread has of its own.
pub struct Run {
    shared: Arc<Shared>,
    /// The answer to what it asked last, until it takes it.
    answer: Vec<u8>,
}

/// Said where the person who looks for it finds it.
pub fn log(text: &str) {
    #[cfg(target_os = "android")]
    {
        #[link(name = "log")]
        unsafe extern "C" {
            fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
        }
        let text = std::ffi::CString::new(text.replace('\0', " ")).unwrap_or_default();
        // SAFETY: two NUL-terminated strings that live through the call; 6 is ANDROID_LOG_ERROR.
        unsafe { __android_log_write(6, c"qbix".as_ptr(), text.as_ptr()) };
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("qbix: {text}");
}

/// A thread of an app that is over ends at the first thing it asks.
fn dead(run: &Run) -> Result<()> { if run.shared.over.load(Relaxed) { Err(Error::msg("the app is over")) } else { Ok(()) } }

fn fault(e: memory::Errno) -> Error { Error::msg(format!("an address that is not the app's ({})", e.0)) }

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut config = Config::new();
        config.cranelift_opt_level(OptLevel::Speed).wasm_threads(true).shared_memory(true).max_wasm_stack(STACK);
        // Where an instruction came from is looked at by nobody here.
        config.generate_address_map(false).native_unwind_info(false).wasm_backtrace_max_frames(None);
        Engine::new(&config).expect("wasmtime runs here")
    })
}

/// Compiles an app for this processor: seconds of all its cores. What it gives is read by `Vm::open` alone, on this device.
pub fn compile(wasm: &[u8]) -> Result<Vec<u8>> { engine().precompile_module(wasm) }

fn spawn(shared: &Arc<Shared>, start: i32) -> Option<i32> {
    let id = (shared.last.fetch_add(1, Relaxed) % 0x1fff_ffff + 1) as i32;
    let shared = shared.clone();
    std::thread::Builder::new().name("app".into()).stack_size(THREAD).spawn(move || {
        let run = || -> Result<()> {
            let mut store = Store::new(engine(), Run { shared: shared.clone(), answer: vec![] });
            let instance = shared.threads.get().ok_or_else(|| Error::msg("not linked"))?.instantiate(&mut store)?;
            instance.get_typed_func::<(i32, i32), ()>(&mut store, "wasi_thread_start")?.call(&mut store, (id, start))
        };
        if let Err(e) = run() && !shared.over.swap(true, Relaxed) {
            log(&format!("a thread of the app failed: {e:?}"));
            (shared.wake)(Duration::ZERO);
        }
    }).ok()?;
    Some(id)
}

fn link() -> Result<Linker<Run>> {
    let mut linker = Linker::new(engine());
    wasi::add(&mut linker)?;
    linker.func_wrap("wasi", "thread-spawn", |caller: Caller<'_, Run>, start: i32| -> i32 { spawn(&caller.data().shared, start).unwrap_or(-1) })?;
    linker.func_wrap("qbix", "call", |mut caller: Caller<'_, Run>, name: u32, name_len: u32, args: u32, args_len: u32| -> Result<i32> {
        dead(caller.data())?;
        let shared = caller.data().shared.clone();
        let (name, args) = (shared.memory.text(name, name_len).map_err(fault)?, shared.memory.read(args, args_len as usize).map_err(fault)?);
        let Some(answer) = qbix_core::host::answer(name, args).or_else(|| qbix_ui::system::answer(name, args)) else { return Ok(-1) };
        let len = answer.len() as i32;
        caller.data_mut().answer = answer;
        Ok(len)
    })?;
    linker.func_wrap("qbix", "take", |mut caller: Caller<'_, Run>, to: u32| -> Result<()> {
        let answer = std::mem::take(&mut caller.data_mut().answer);
        caller.data().shared.memory.write(to, &answer).map_err(fault)
    })?;
    linker.func_wrap("qbix", "wake", |caller: Caller<'_, Run>, ms: u32| (caller.data().shared.wake)(Duration::from_millis(ms.into())))?;
    Ok(linker)
}

/// An app that runs.
pub struct Vm {
    store: Store<Run>,
    room: TypedFunc<u32, u32>,
    frame: TypedFunc<(), u32>,
    lost: TypedFunc<(), ()>,
    rest: TypedFunc<(), ()>,
    close: TypedFunc<(), ()>,
    picture_room: TypedFunc<u32, u32>,
    picture: TypedFunc<(u32, u32, u32), ()>,
    layer: Layer,
    /// The pictures of the window that the app asked for, once they are there.
    pictures: Arc<Mutex<Vec<(u32, Arc<ColorImage>)>>>,
}

/// A frame of an app that runs, but for its triangles (`Vm::layer`).
pub struct Frame {
    pub drawn: Drawn,
    /// Who asked for a picture of the window.
    pub pictures: Vec<egui::ScreenshotCallback>,
}

impl Vm {
    /// Opens an app on its folder. `wake` asks for a frame after a delay, from any thread.
    ///
    /// # Safety
    ///
    /// The file at `compiled` is what `compile` gave, as it gave it, and stays so: it is run as it is.
    pub unsafe fn open(compiled: &Path, folder: &Path, wake: impl Fn(Duration) + Send + Sync + 'static) -> Result<Vm> {
        // Its pages come from the file as they are used, and leave memory first where it is short. A system that runs no file
        // of the app's own is given a copy.
        // SAFETY: the caller's word.
        let module = unsafe { Module::deserialize_file(engine(), compiled) }.or_else(|_| unsafe { Module::deserialize(engine(), std::fs::read(compiled)?) })?;
        let ty = module.imports().find_map(|i| i.ty().memory().filter(|m| m.is_shared()).cloned()).ok_or_else(|| Error::msg("an app without a shared memory"))?;
        let memory = SharedMemory::new(engine(), ty)?;
        let shared = Arc::new(Shared { memory: Memory(memory.clone()), system: wasi::System::new(folder)?, wake: Box::new(wake), threads: OnceLock::new(), last: AtomicU32::new(0), over: AtomicBool::new(false) });
        let mut store = Store::new(engine(), Run { shared: shared.clone(), answer: vec![] });
        let mut linker = link()?;
        linker.define(&store, "env", "memory", memory)?;
        let ready = linker.instantiate_pre(&module)?;
        let instance = ready.instantiate(&mut store)?;
        let _ = shared.threads.set(ready);
        let version = instance.get_typed_func::<(), u32>(&mut store, "qbix_version")?.call(&mut store, ())?;
        if version != frame::VERSION { return Err(Error::msg(format!("an app for another host ({version}, not {})", frame::VERSION))) }
        macro_rules! find { ($name:literal) => { instance.get_typed_func(&mut store, $name)? }; }
        instance.get_typed_func::<(), ()>(&mut store, "_initialize")?.call(&mut store, ())?;
        instance.get_typed_func::<(), ()>(&mut store, "qbix_open")?.call(&mut store, ())?;
        Ok(Vm { room: find!("qbix_room"), frame: find!("qbix_frame"), lost: find!("qbix_lost"), rest: find!("qbix_rest"), close: find!("qbix_close"), picture_room: find!("qbix_picture_room"), picture: find!("qbix_picture"), store, layer: vec![], pictures: Default::default() })
    }

    /// A frame. After an error the app is over.
    pub fn frame(&mut self, given: &Given) -> Result<Frame> {
        dead(self.store.data())?;
        let pictures = std::mem::take(&mut *self.pictures.lock().unwrap_or_else(|e| e.into_inner()));
        for (asked, image) in pictures {
            let to = self.picture_room.call(&mut self.store, image.pixels().len() as u32)?;
            let bytes: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_array()).collect();
            self.store.data().shared.memory.write(to, &bytes).map_err(fault)?;
            self.picture.call(&mut self.store, (asked, image.width() as u32, image.height() as u32))?;
        }
        let heard = frame::given(given);
        let to = self.room.call(&mut self.store, heard.len() as u32)?;
        self.store.data().shared.memory.write(to, &heard).map_err(fault)?;
        let place = self.frame.call(&mut self.store, ())?;
        dead(self.store.data())?;
        if place == 0 { return Err(Error::msg("the app does not read what it heard")) }
        let shared = self.store.data().shared.clone();
        let memory = &shared.memory;
        let said = memory.read(memory.u32(place).map_err(fault)?, memory.u32(place + 4).map_err(fault)? as usize).map_err(fault)?;
        let drawn = frame::drawn(said, |from, len| memory.read(from, len).ok(), &mut self.layer).ok_or_else(|| Error::msg("a frame that is not one"))?;
        let pictures = drawn.pictures.iter().map(|&asked| {
            let (to, shared) = (self.pictures.clone(), shared.clone());
            egui::ScreenshotCallback::new(move |image| {
                to.lock().unwrap_or_else(|e| e.into_inner()).push((asked, image));
                (shared.wake)(Duration::ZERO);
            })
        }).collect();
        Ok(Frame { drawn, pictures })
    }

    /// The triangles of the last frame that was painted.
    pub fn layer(&self) -> &Layer { &self.layer }

    /// The screen no longer shows the last frame.
    pub fn lost(&mut self) { let _ = self.lost.call(&mut self.store, ()); }

    /// The app leaves the screen: what it holds is written now.
    pub fn rest(&mut self) { let _ = self.rest.call(&mut self.store, ()); }

    /// Closes the app: another may open its folder, once this returns.
    pub fn close(mut self) { let _ = self.close.call(&mut self.store, ()); }

    /// How much memory the app has, in bytes.
    pub fn memory(&self) -> usize { self.store.data().shared.memory.0.data_size() }
}

impl Drop for Vm {
    fn drop(&mut self) { self.store.data().shared.over.store(true, Relaxed) }
}
