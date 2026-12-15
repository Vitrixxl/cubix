//! The host: what the stores ship. A window, the GPU, touch and keys, around the app (native/ui) that it runs as
//! WebAssembly and that can be replaced over the air (`app.rs`). Each frame it hands the app egui's input, and draws
//! the meshes the app sends back.
mod app;

use egui::ViewportId;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct Host {
    dir: PathBuf,
    app: app::App,
    build: u64,
    painter: egui_wgpu::winit::Painter,
    window: Option<(Arc<Window>, egui_winit::State)>,
    /// How long the app's last frame took, in µs, shown when `QBIX_FPS` is set.
    took: Option<u64>,
    repaint_at: Option<Instant>,
    /// Whether the app wants the keyboard (a text field has the focus).
    keyboard: bool,
}

const ROOT: ViewportId = ViewportId::ROOT;

impl Host {
    fn redraw(&mut self) {
        let Some((window, state)) = &mut self.window else { return };
        let raw = state.take_egui_input(window);
        let input = serde_json::to_vec(&serde_json::json!({ "raw": raw, "took": self.took.unwrap_or(0) })).expect("the input is JSON");
        let started = Instant::now();
        let frame = self.app.frame(&input).and_then(|bytes| qbix_ui::wire::read(&bytes).ok_or_else(|| "the app sent something else than a frame".into()));
        if let Some(took) = &mut self.took {
            *took = started.elapsed().as_micros() as u64;
        }
        let mut frame = match frame {
            Ok(frame) => frame,
            Err(e) if self.build > app::shipped_build() => {
                eprintln!("qbix: the app {} failed ({e}); back to the one shipped", self.build);
                self.app = app::fall_back(&self.dir, self.build);
                self.build = app::shipped_build();
                window.request_redraw();
                return;
            }
            Err(e) => panic!("the app shipped failed: {e}"),
        };
        self.painter.paint_and_update_textures(ROOT, frame.pixels_per_point, [0.0, 0.0, 0.0, 1.0], &frame.primitives, &mut frame.textures, Vec::new(), window);
        if !frame.copied.is_empty() {
            state.set_clipboard_text(frame.copied);
        }
        if frame.keyboard != self.keyboard {
            self.keyboard = frame.keyboard;
            window.set_ime_allowed(frame.keyboard);
        }
        self.repaint_at = match frame.repaint {
            Some(d) if d.is_zero() => {
                window.request_redraw();
                None
            }
            Some(d) => Some(Instant::now() + d),
            None => None,
        };
    }
}

impl ApplicationHandler for Host {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let window = match &self.window {
            Some((window, _)) => window.clone(),
            None => {
                // `QBIX_BARE`: no title bar, for the captures (shot.sh), where the compositor has none to offer.
                let attributes = Window::default_attributes().with_title("Qbix").with_inner_size(winit::dpi::LogicalSize::new(1280.0, 820.0)).with_decorations(std::env::var_os("QBIX_BARE").is_none());
                let window = Arc::new(event_loop.create_window(attributes).expect("a window"));
                let state = egui_winit::State::new(egui::Context::default(), ROOT, &window, Some(window.scale_factor() as f32), None, None);
                self.window = Some((window.clone(), state));
                window
            }
        };
        pollster::block_on(self.painter.set_window(ROOT, Some(window.clone()))).expect("a GPU surface");
        window.request_redraw();
    }

    /// Android takes the surface away while the app is in the background.
    fn suspended(&mut self, _: &ActiveEventLoop) { let _ = pollster::block_on(self.painter.set_window(ROOT, None)); }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match &event {
            WindowEvent::CloseRequested => return event_loop.exit(),
            WindowEvent::RedrawRequested => return self.redraw(),
            WindowEvent::Resized(size) => {
                if let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) {
                    self.painter.on_window_resized(ROOT, w, h);
                }
                if let Some((window, _)) = &self.window {
                    window.request_redraw();
                }
            }
            _ => {}
        }
        if let Some((window, state)) = &mut self.window
            && state.on_window_event(window, &event).repaint
        {
            window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        match self.repaint_at {
            Some(at) if at <= Instant::now() => {
                self.repaint_at = None;
                if let Some((window, _)) = &self.window {
                    window.request_redraw();
                }
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

pub fn run(event_loop: EventLoop<()>) {
    let dir = app::dir();
    let (app, build) = app::load(&dir);
    app::fetch(dir.clone(), build);
    // The 3×3 scramble tables, ready by the first frame most of the time.
    std::thread::spawn(scrambler::prepare);
    let config = egui_wgpu::WgpuConfiguration::default();
    let painter = pollster::block_on(egui_wgpu::winit::Painter::new(egui::Context::default(), config, false, Default::default()));
    let took = (std::env::var_os("QBIX_FPS").is_some() || option_env!("QBIX_FPS").is_some()).then_some(0);
    let mut host = Host { dir, app, build, painter, window: None, took, repaint_at: None, keyboard: false };
    event_loop.run_app(&mut host).expect("the event loop runs");
}

/// The Android app's entry: the downloaded apps go in the app's private folder.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    if let Some(dir) = app.internal_data_path() {
        // SAFETY: set once, before any other thread starts.
        unsafe { std::env::set_var("QBIX_DATA_DIR", dir) };
    }
    run(EventLoop::builder().with_android_app(app).build().expect("an event loop"));
}
