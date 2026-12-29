//! The app compiled into the host.
use super::Shown;
use crate::Wake;
use egui::ClippedPrimitive;
use qbix_ui::engine::{Engine, Given};
use winit::event_loop::EventLoopProxy;

pub struct Program {
    engine: Engine,
    /// The last frame's.
    triangles: Vec<ClippedPrimitive>,
}

impl Program {
    pub fn new(proxy: EventLoopProxy<Wake>) -> Self {
        #[cfg(any(target_os = "linux", windows))]
        {
            let proxy = proxy.clone();
            if let Some(u) = crate::updates::Updates::new(move || { let _ = proxy.send_event(Wake::Leave); }) { qbix_ui::system::set_updates(Box::new(u)) }
        }
        Self { engine: Engine::new(move |delay| { let _ = proxy.send_event(Wake::Frame(delay)); }), triangles: vec![] }
    }

    pub fn context(&self) -> &egui::Context { self.engine.context() }

    /// A frame of the app.
    pub fn frame(&mut self, given: Given) -> Option<Shown<'_>> {
        let made = self.engine.frame(given);
        let paints = made.triangles.is_some();
        if let Some(t) = made.triangles { self.triangles = t }
        Some(Shown { pixels_per_point: made.pixels_per_point, triangles: paints.then_some(&self.triangles[..]), textures: made.textures, platform: made.platform, next: made.next, pictures: made.pictures })
    }

    /// The screen no longer shows the last frame.
    pub fn lost(&mut self) { self.engine.lost() }

    /// The app leaves the screen, and may be ended there: what it holds is written.
    pub fn rest(&mut self) { self.engine.app.rest() }

    /// The program ends: the app closes, its folder written.
    pub fn close(self) {}
}
