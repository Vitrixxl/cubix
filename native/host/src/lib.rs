//! The host: the app (native/ui) in a window of its own. winit gives the window, touch and keys, egui-winit turns
//! them into egui's input, the app draws its frame, egui-wgpu puts it on the GPU. What the stores ship.
use egui::ViewportId;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

const ROOT: ViewportId = ViewportId::ROOT;

/// A frame asked for, from any thread (the app's work coming back), after a delay.
#[derive(Debug)]
pub struct Wake(Duration);

struct Host {
    app: qbix_ui::App,
    egui: egui::Context,
    painter: egui_wgpu::winit::Painter,
    window: Option<(Arc<Window>, egui_winit::State)>,
    repaint_at: Option<Instant>,
    /// `QBIX_INPUT`: the pointer's moves and presses played into the app, for the captures (shot.sh's compositor has
    /// no pointer). "1.0 move 150,190; 1.1 down 150,190; 1.6 up 700,500; 2.5 right 300,250; 3 wheel 300,250; 4 space
    /// 0,0; 4.5 unspace 0,0": seconds after start.
    script: Vec<(f64, egui::Event)>,
    started: Instant,
}

/// `QBIX_INPUT` read: each step's time and the events it makes.
fn script() -> Vec<(f64, egui::Event)> {
    let Ok(text) = std::env::var("QBIX_INPUT") else { return vec![] };
    let mut out = vec![];
    for step in text.split(';') {
        let words: Vec<&str> = step.split_whitespace().collect();
        let [at, what, xy] = words[..] else { continue };
        let (Ok(at), Some((x, y))) = (at.parse::<f64>(), xy.split_once(',')) else { continue };
        let pos = egui::pos2(x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
        let button = |button, pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE };
        out.push((at, egui::Event::PointerMoved(pos)));
        match what {
            "down" => out.push((at, button(egui::PointerButton::Primary, true))),
            "up" => out.push((at, button(egui::PointerButton::Primary, false))),
            // The space bar held (the timer's), then let go.
            "space" | "unspace" => out.push((at, egui::Event::Key { key: egui::Key::Space, physical_key: None, pressed: what == "space", repeat: false, modifiers: egui::Modifiers::NONE })),
            "right" => out.extend([(at, button(egui::PointerButton::Secondary, true)), (at + 0.05, button(egui::PointerButton::Secondary, false))]),
            // Three notches of the wheel down (content up), one every tenth of a second.
            "wheel" => out.extend((0..3).map(|k| (at + k as f64 * 0.1, egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, -3.0), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown }))),
            _ => {}
        }
    }
    out
}

impl Host {
    fn redraw(&mut self) {
        let Some((window, state)) = &mut self.window else { return };
        let mut raw = state.take_egui_input(window);
        let now = self.started.elapsed().as_secs_f64();
        while self.script.first().is_some_and(|s| s.0 <= now) { raw.events.push(self.script.remove(0).1) }
        let pending = !self.script.is_empty();
        let app = &mut self.app;
        let full = self.egui.run_ui(raw, |ui| app.ui(ui));
        state.handle_platform_output(window, full.platform_output);
        let primitives = self.egui.tessellate(full.shapes, full.pixels_per_point);
        let mut textures = full.textures_delta;
        self.painter.paint_and_update_textures(ROOT, full.pixels_per_point, [0.0, 0.0, 0.0, 1.0], &primitives, &mut textures, Vec::new(), window);
        if let Some(delay) = full.viewport_output.get(&ROOT).map(|v| v.repaint_delay) { self.ask(delay) }
        if pending { self.ask(Duration::from_millis(16)) }
    }

    /// A frame in `delay`: now, at a time, or never (`Duration::MAX`).
    fn ask(&mut self, delay: Duration) {
        if delay.is_zero() {
            if let Some((window, _)) = &self.window { window.request_redraw() }
        } else if let Some(at) = Instant::now().checked_add(delay) {
            self.repaint_at = Some(self.repaint_at.map_or(at, |t| t.min(at)));
        }
    }
}

impl ApplicationHandler<Wake> for Host {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let window = match &self.window {
            Some((window, _)) => window.clone(),
            None => {
                // `QBIX_BARE`: no title bar, for the captures (shot.sh), where the compositor has none to offer.
                let attributes = Window::default_attributes().with_title("Qbix").with_inner_size(winit::dpi::LogicalSize::new(1440.0, 900.0)).with_min_inner_size(winit::dpi::LogicalSize::new(360.0, 600.0)).with_decorations(std::env::var_os("QBIX_BARE").is_none());
                // The window's class on Linux, which the launcher and the window rules match.
                #[cfg(target_os = "linux")]
                let attributes = winit::platform::wayland::WindowAttributesExtWayland::with_name(attributes, "qbix", "qbix");
                let window = Arc::new(event_loop.create_window(attributes).expect("a window"));
                let state = egui_winit::State::new(self.egui.clone(), ROOT, &window, Some(window.scale_factor() as f32), None, None);
                self.window = Some((window.clone(), state));
                window
            }
        };
        pollster::block_on(self.painter.set_window(ROOT, Some(window.clone()))).expect("a GPU surface");
        window.request_redraw();
    }

    /// Android takes the surface away while the app is in the background, and may end it there.
    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.app.rest();
        let _ = pollster::block_on(self.painter.set_window(ROOT, None));
    }

    fn user_event(&mut self, _: &ActiveEventLoop, wake: Wake) { self.ask(wake.0) }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match &event {
            WindowEvent::CloseRequested => return event_loop.exit(),
            WindowEvent::RedrawRequested => return self.redraw(),
            WindowEvent::Resized(size) => {
                if let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) { self.painter.on_window_resized(ROOT, w, h) }
                if let Some((window, _)) = &self.window { window.request_redraw() }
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
                if let Some((window, _)) = &self.window { window.request_redraw() }
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

pub fn run(event_loop: EventLoop<Wake>) {
    // What the app opens on is read while the GPU gets ready.
    qbix_ui::begin();
    let egui = egui::Context::default();
    // The app's threads ask for frames through egui; the loop hears them as `Wake`.
    let proxy: EventLoopProxy<Wake> = event_loop.create_proxy();
    egui.set_request_repaint_callback(move |info| {
        let _ = proxy.send_event(Wake(info.delay));
    });
    let painter = pollster::block_on(egui_wgpu::winit::Painter::new(egui.clone(), egui_wgpu::WgpuConfiguration::default(), false, Default::default()));
    let mut host = Host { app: qbix_ui::App::new(), egui, painter, window: None, repaint_at: None, script: script(), started: Instant::now() };
    event_loop.run_app(&mut host).expect("the event loop runs");
}

/// The Android app's entry: the app's files in its private folder.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    // A panic is told to the system's log: the process has no stderr there.
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
    }
    std::panic::set_hook(Box::new(|info| {
        let text = std::ffi::CString::new(format!("{info}")).unwrap_or_default();
        // SAFETY: two NUL-terminated strings that live through the call; 6 is ANDROID_LOG_ERROR.
        unsafe { __android_log_write(6, c"qbix".as_ptr(), text.as_ptr()) };
    }));
    qbix_ui::set_activity(app.activity_as_ptr() as usize);
    if let Some(dir) = app.internal_data_path() {
        // SAFETY: set once, before any other thread starts.
        unsafe { std::env::set_var("QBIX_DATA_DIR", dir) };
    }
    // The system's dark mode: read at start, then watched (Android tells winit, which does not pass it on).
    let watched = app.clone();
    std::thread::spawn(move || {
        use winit::platform::android::activity::ndk::configuration::UiModeNight;
        loop {
            qbix_ui::system_dark(watched.config().ui_mode_night() == UiModeNight::Yes);
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    run(EventLoop::with_user_event().with_android_app(app).build().expect("an event loop"));
}
