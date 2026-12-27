//! A frame of the app, from what the window heard to the triangles the graphics card is given: the same whether the app is
//! compiled into the host or run by it as WebAssembly (native/guest), which hands the triangles over (`frame`).
use crate::App;
use egui::epaint::{ClippedPrimitive, ClippedShape, Shape, textures::TexturesDelta};
use egui::{PlatformOutput, RawInput, ScreenshotCallback, ViewportCommand, ViewportId};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct Engine {
    pub app: App,
    egui: egui::Context,
    /// What the screen shows, its pixels to a point, when nothing of it moves: the same picture is not painted again.
    still: Option<(Vec<ClippedShape>, f32)>,
}

/// What the window heard since the last frame, and what became of that one.
pub struct Given {
    pub raw: RawInput,
    /// When each of its events came.
    pub came: Vec<Instant>,
    /// Whether the window can be seen: nothing is made of a frame that nobody sees.
    pub seen: bool,
    /// Whether the picture on the screen may stay, if it is the same: not one that the system asks for again.
    pub may_stay: bool,
}

/// What a frame comes to.
pub struct Made {
    pub pixels_per_point: f32,
    /// None when the screen stays as it is.
    pub triangles: Option<Vec<ClippedPrimitive>>,
    /// The pictures (letters, faces) changed since the last frame.
    pub textures: TexturesDelta,
    pub platform: PlatformOutput,
    /// When the next frame is due, if one is.
    pub next: Option<Duration>,
    /// Who asked for a picture of the window.
    pub pictures: Vec<ScreenshotCallback>,
}

/// Whether two shapes are the same picture. What the app keeps from a frame to the next (its texts, its triangles) is
/// told by where it is kept, without looking at it.
fn same(a: &Shape, b: &Shape) -> bool {
    match (a, b) {
        (Shape::Vec(a), Shape::Vec(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Shape::Mesh(a), Shape::Mesh(b)) => Arc::ptr_eq(a, b),
        (Shape::Text(a), Shape::Text(b)) => Arc::ptr_eq(&a.galley, &b.galley) && (a.pos, a.fallback_color, a.override_text_color, a.opacity_factor, a.angle, a.underline) == (b.pos, b.fallback_color, b.override_text_color, b.opacity_factor, b.angle, b.underline),
        _ => a == b,
    }
}

impl Engine {
    /// The app opened. `wake` asks for a frame after a delay, for what comes back from its threads.
    pub fn new(wake: impl Fn(Duration) + Send + Sync + 'static) -> Self {
        let egui = egui::Context::default();
        // A frame's own wishes are in what it gives.
        let here = std::thread::current().id();
        egui.set_request_repaint_callback(move |info| if std::thread::current().id() != here { wake(info.delay) });
        Self { app: App::new(), egui, still: None }
    }

    pub fn context(&self) -> &egui::Context { &self.egui }

    /// The screen no longer shows the last frame.
    pub fn lost(&mut self) { self.still = None }

    pub fn frame(&mut self, given: Given) -> Made {
        self.app.came(given.came);
        let app = &mut self.app;
        let full = self.egui.run_ui(given.raw, |ui| app.ui(ui));
        let view = full.viewport_output.get(&ViewportId::ROOT);
        let next = view.map(|v| v.repaint_delay).filter(|d| *d != Duration::MAX);
        // The pictures of the window the app asked for: this frame is painted, whatever the screen shows.
        let pictures: Vec<_> = view.into_iter().flat_map(|v| &v.commands).filter_map(|c| if let ViewportCommand::Screenshot(to) = c { Some(to.clone()) } else { None }).collect();
        let (shapes, ppp, moves, textures) = (full.shapes, full.pixels_per_point, self.app.moving(), full.textures_delta);
        let stays = !given.seen || given.may_stay && !moves && pictures.is_empty() && textures.is_empty() && self.still.as_ref().is_some_and(|(s, p)| *p == ppp && s.len() == shapes.len() && s.iter().zip(&shapes).all(|(a, b)| (a.clip_rect, a.transform_after_tessellation) == (b.clip_rect, b.transform_after_tessellation) && same(&a.shape, &b.shape)));
        let triangles = (!stays).then(|| {
            self.still = (!moves).then(|| (shapes.clone(), ppp));
            self.egui.tessellate(shapes, ppp)
        });
        Made { pixels_per_point: ppp, triangles, textures, platform: full.platform_output, next, pictures }
    }
}
