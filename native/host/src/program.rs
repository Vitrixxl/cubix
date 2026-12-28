//! The app in the window: given what the window heard, it gives what to draw. A phone's host (the `vm` feature) has none of
//! it compiled in: it runs it as WebAssembly, the build that came with it or a newer one from the site. A desktop's is
//! compiled into it.
#[cfg(not(feature = "vm"))]
mod own;
#[cfg(feature = "vm")]
mod run;

#[cfg(not(feature = "vm"))]
pub use own::Program;
#[cfg(feature = "vm")]
pub use run::Program;

use egui::{ClippedPrimitive, PlatformOutput, ScreenshotCallback, TexturesDelta};
use std::time::Duration;

/// What a frame shows.
pub struct Shown<'a> {
    pub pixels_per_point: f32,
    /// None when the screen stays as it is.
    pub triangles: Option<&'a [ClippedPrimitive]>,
    pub textures: TexturesDelta,
    pub platform: PlatformOutput,
    pub next: Option<Duration>,
    pub pictures: Vec<ScreenshotCallback>,
}
