//! The same app run as WebAssembly (`--wasm`), beside the one compiled in: it hears the same things at the same moments of
//! the same clock, on a folder of its own that began the same. Its frames are timed, and its triangles set beside the
//! other's: they are the same (but for where each keeps its letters, and a rounding), save for a frame or two where something came back
//! from a thread. QBIX_SEED has both draw the same scrambles.
use crate::gpu::Gpu;
use egui::epaint::{Mesh, Primitive};
use egui::{ClippedPrimitive, RawInput};
use qbix_ui::engine::Given;
use qbix_vm::Vm;
use std::path::Path;
use std::time::Instant;

pub struct Twin {
    vm: Vm,
    /// Its letters are its own, in the order it made them.
    gpu: Gpu,
    /// Frames, and those drawn as the other's.
    frames: usize,
    same: usize,
    /// How long since they last drew the same.
    apart: usize,
}

/// What its frame took, in all: the interface, the triangles, both ways across.
pub struct Took {
    pub ms: f64,
    pub instructions: u64,
}

impl Twin {
    pub fn new(wasm: &str, folder: &Path) -> Self {
        let bytes = std::fs::read(wasm).unwrap_or_else(|e| crate::fail(&format!("{wasm}: {e}")));
        // Compiled once for each build of it: seconds.
        let kept = Path::new(wasm).with_extension("cwasm");
        let newer = |a: &Path, b: &Path| Some(a.metadata().ok()?.modified().ok()? >= b.metadata().ok()?.modified().ok()?);
        let begun = Instant::now();
        if !(newer(&kept, Path::new(wasm)) == Some(true) && newer(&kept, &std::env::current_exe().unwrap_or_default()) == Some(true)) {
            let c = qbix_vm::compile(&bytes).unwrap_or_else(|e| crate::fail(&format!("{wasm}: {e:?}")));
            println!("wasm: {:.1} MB compiled in {:.1} s to {:.1} MB", bytes.len() as f64 / 1e6, begun.elapsed().as_secs_f64(), c.len() as f64 / 1e6);
            std::fs::write(&kept, &c).unwrap_or_else(|e| crate::fail(&e.to_string()));
        }
        let begun = Instant::now();
        // SAFETY: what `compile` gave, now or by this same program before.
        let mut vm = unsafe { Vm::open(&kept, folder, |_| {}) }.unwrap_or_else(|e| crate::fail(&format!("{wasm}: {e:?}")));
        println!("wasm: opened in {:.1} ms, {:.0} MB of memory", begun.elapsed().as_secs_f64() * 1000.0, vm.memory() as f64 / 1e6);
        vm.lost();
        Self { vm, gpu: Gpu::new(), frames: 0, same: 0, apart: 0 }
    }

    pub fn frame(&mut self, raw: RawInput, other: &[ClippedPrimitive], count: &crate::count::Instructions) -> Took {
        let given = Given { raw, came: vec![], seen: true, may_stay: false };
        let (begun, ran) = (Instant::now(), count.read());
        let mut frame = self.vm.frame(&given).unwrap_or_else(|e| crate::fail(&format!("wasm: {e:?}")));
        let took = Took { ms: begun.elapsed().as_secs_f64() * 1000.0, instructions: count.read() - ran };
        self.gpu.textures(&mut frame.drawn.textures);
        self.frames += 1;
        let alike = |a: &Mesh, b: &Mesh| a.indices == b.indices && a.vertices.len() == b.vertices.len() && a.vertices.iter().zip(&b.vertices).all(|(a, b)| (a.pos - b.pos).abs().max_elem() < 0.01 && a.color.to_array().iter().zip(b.color.to_array()).all(|(a, b)| a.abs_diff(b) < 2));
        let same = self.vm.layer().len() == other.len() && self.vm.layer().iter().zip(other).all(|(a, b)| a.clip_rect == b.clip_rect && matches!((&a.primitive, &b.primitive), (Primitive::Mesh(a), Primitive::Mesh(b)) if alike(a, b)));
        if same { (self.same, self.apart) = (self.same + 1, 0) } else { self.apart += 1 }
        took
    }

    /// Its window as it is.
    pub fn picture(&mut self, size: [u32; 2], scale: f32) -> image::RgbaImage {
        self.gpu.draw(self.vm.layer(), size, scale);
        self.gpu.picture()
    }

    pub fn said(&self) -> String { format!("wasm: {} frames, {} drawn the same{}, {:.0} MB of memory", self.frames, self.same, if self.apart == 0 { ", the last among them".into() } else { format!(", none of the last {}", self.apart) }, self.vm.memory() as f64 / 1e6) }
}
