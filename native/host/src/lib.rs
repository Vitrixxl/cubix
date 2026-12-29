//! The host: the app (native/ui) in a window of its own. winit gives the window, touch and keys, egui-winit turns
//! them into egui's input, the app draws its frame, egui-wgpu puts it on the GPU. What the stores ship.
#[cfg(target_os = "linux")]
pub mod card;
#[cfg(windows)]
#[path = "card/windows.rs"]
pub mod card;
mod program;
/// Where the program is one file in the person's own folder.
#[cfg(any(target_os = "linux", windows))]
pub mod updates;

use egui::{TextureId, ViewportId};
use program::{Program, Shown};
use qbix_ui::engine::Given;
use std::collections::HashSet;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

const ROOT: ViewportId = ViewportId::ROOT;

/// The least between two frames when the first changed nothing: not painted, it did not wait for the screen, and a mouse
/// tells of itself up to eight thousand times a second.
const PACE: Duration = Duration::from_millis(8);

/// The least between two frames of a window that nobody sees: its time still counts, what it does comes to an end.
const UNSEEN: Duration = Duration::from_secs(1);

/// What is asked of the window from any thread.
#[derive(Debug)]
pub enum Wake {
    /// A frame, after a delay (the app's work coming back).
    Frame(Duration),
    /// The newer build that came is to take the app's place.
    #[cfg(feature = "vm")]
    Renew,
    /// The program ends, for the one that took its place to run.
    #[cfg(any(target_os = "linux", windows))]
    Leave,
}

struct Host {
    app: Program,
    painter: egui_wgpu::winit::Painter,
    window: Option<(Arc<Window>, egui_winit::State)>,
    repaint_at: Option<Instant>,
    /// Whether the window can be seen.
    shown: bool,
    /// When each of the events the next frame is given came.
    came: Vec<Instant>,
    /// The next frame was asked for here: one that the system asks for is painted, whatever it shows.
    asked: bool,
    /// Until when a pointer that only moves waits for its frame.
    paced: Instant,
    /// The pictures (letters, faces) that the GPU does not have yet: a frame may have no surface to go to.
    textures: egui::TexturesDelta,
    /// Those that it has: another app's take their place.
    known: HashSet<TextureId>,
    /// The last frame painted never got to the screen.
    missed: Arc<AtomicBool>,
    /// Tells the app what winit does not of the system: its dark mode, what its bars cover of the window.
    system: Box<dyn Fn()>,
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
        let begun = Instant::now();
        // The frame says itself when the next one is due.
        self.repaint_at = None;
        let mut raw = state.take_egui_input(window);
        let now = self.started.elapsed().as_secs_f64();
        while self.script.first().is_some_and(|s| s.0 <= now) { raw.events.push(self.script.remove(0).1) }
        self.came.resize(raw.events.len(), begun);
        let given = Given { raw, came: std::mem::take(&mut self.came), seen: self.shown, may_stay: std::mem::take(&mut self.asked) && self.textures.is_empty() };
        let Some(Shown { pixels_per_point, triangles, textures, platform, next, pictures }) = self.app.frame(given) else { return self.renewed() };
        state.handle_platform_output(window, platform);
        self.known.extend(textures.set.keys());
        for id in &textures.free { self.known.remove(id); }
        self.textures.append(textures);
        let least = if !self.shown {
            UNSEEN
        } else if let Some(triangles) = triangles {
            self.painter.paint_and_update_textures(ROOT, pixels_per_point, [0.0, 0.0, 0.0, 1.0], triangles, &mut self.textures, pictures, window);
            if self.missed.swap(false, Ordering::Relaxed) {
                self.app.lost();
                PACE
            } else {
                #[cfg(any(target_os = "linux", windows))]
                updates::shown();
                Duration::ZERO
            }
        } else {
            PACE
        };
        self.paced = begun + least;
        if let Some(delay) = next { self.ask(begun, delay.max(least)) }
        if !self.script.is_empty() { self.ask(begun, Duration::from_millis(16)) }
    }

    /// A frame `delay` after a moment: now, at a time, or never (`Duration::MAX`).
    fn ask(&mut self, from: Instant, delay: Duration) {
        match from.checked_add(delay) {
            Some(at) if at <= Instant::now() => self.ask_now(),
            Some(at) => self.repaint_at = Some(self.repaint_at.map_or(at, |t| t.min(at))),
            None => {}
        }
    }

    /// Another app is in this one's place: the window is its own from its first frame.
    fn renewed(&mut self) {
        if let Some(state) = self.painter.render_state() {
            let mut renderer = state.renderer.write();
            for id in self.known.drain() { renderer.free_texture(&id) }
        }
        self.textures.clear();
        self.came.clear();
        if let Some((window, state)) = &mut self.window {
            *state = Self::heard(&self.app, window);
            Self::letters(state, &self.painter);
        }
        self.ask_now();
    }

    /// What turns the window's events into egui's, for the app that runs.
    fn heard(app: &Program, window: &Arc<Window>) -> egui_winit::State { egui_winit::State::new(app.context().clone(), ROOT, window, Some(window.scale_factor() as f32), None, None) }

    /// The letters' texture may grow as wide as the largest digits of a large screen need: full, it is made again.
    fn letters(state: &mut egui_winit::State, painter: &egui_wgpu::winit::Painter) { if let Some(side) = painter.max_texture_side() { state.set_max_texture_side(side.min(4096)) } }

    fn ask_now(&mut self) {
        self.asked = true;
        if let Some((window, _)) = &self.window { window.request_redraw() }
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
                // The program's own icon (desktop/build.sh), which Windows gives no window by itself.
                #[cfg(windows)]
                let attributes = {
                    use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
                    let icon = |side| winit::window::Icon::from_resource(1, Some(winit::dpi::PhysicalSize::new(side, side))).ok();
                    attributes.with_window_icon(icon(32)).with_taskbar_icon(icon(64))
                };
                let window = Arc::new(event_loop.create_window(attributes).expect("a window"));
                let state = Self::heard(&self.app, &window);
                self.window = Some((window.clone(), state));
                window
            }
        };
        if let Err(e) = pollster::block_on(self.painter.set_window(ROOT, Some(window.clone()))) {
            #[cfg(any(target_os = "linux", windows))]
            card::start_again();
            panic!("no card draws the window: {e}");
        }
        if let Some((_, state)) = &mut self.window { Self::letters(state, &self.painter) }
        self.shown = true;
        self.app.lost();
        (self.system)();
        window.request_redraw();
    }

    /// Android takes the surface away while the app is in the background, and may end it there.
    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.shown = false;
        self.app.rest();
        let _ = pollster::block_on(self.painter.set_window(ROOT, None));
    }

    /// The window goes while its display is still there: on Wayland, the card's driver would look for one that is no more.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        let _ = pollster::block_on(self.painter.set_window(ROOT, None));
        self.window = None;
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, wake: Wake) {
        match wake {
            Wake::Frame(delay) => self.ask(Instant::now(), delay),
            #[cfg(feature = "vm")]
            Wake::Renew => if self.app.renew() { self.renewed() },
            #[cfg(any(target_os = "linux", windows))]
            Wake::Leave => _event_loop.exit(),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let at = made();
        match &event {
            WindowEvent::CloseRequested => return event_loop.exit(),
            WindowEvent::RedrawRequested => return self.redraw(),
            WindowEvent::Resized(size) => {
                // A window put away on Windows has no size.
                self.shown = size.width > 0 && size.height > 0;
                if let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) { self.painter.on_window_resized(ROOT, w, h) }
                (self.system)();
                self.ask_now();
            }
            WindowEvent::Occluded(hidden) => {
                self.shown = !hidden;
                self.ask_now();
            }
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Focused(true) => (self.system)(),
            _ => {}
        }
        // Only the pointer and the keys leave the window as it is on the screen: the rest paints it again.
        let moves = matches!(event, WindowEvent::CursorMoved { .. } | WindowEvent::Touch(winit::event::Touch { phase: winit::event::TouchPhase::Moved, .. }));
        if !moves && !matches!(event, WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } | WindowEvent::Touch(_) | WindowEvent::KeyboardInput { .. } | WindowEvent::ModifiersChanged(_)) { self.app.lost() }
        let Some((window, state)) = &mut self.window else { return };
        let repaint = state.on_window_event(window, &event).repaint;
        self.came.resize(state.egui_input().events.len(), at);
        if repaint && moves { self.ask(self.paced, Duration::ZERO) } else if repaint { self.ask_now() }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        match self.repaint_at {
            Some(at) if at <= Instant::now() => {
                self.repaint_at = None;
                self.ask_now();
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

/// When the event being told was made.
fn made() -> Instant {
    // Android says when the screen was touched, which the app may hear of late: a frame was being drawn.
    #[cfg(target_os = "android")]
    if let Some(at) = winit::platform::android::activity::event_age().and_then(|age| Instant::now().checked_sub(age)) { return at }
    Instant::now()
}

/// The app's life, `system` telling it what winit does not of the system (`Host`).
pub fn run(event_loop: EventLoop<Wake>, system: impl Fn() + 'static) {
    let proxy: EventLoopProxy<Wake> = event_loop.create_proxy();
    let again = proxy.clone();
    // One frame waiting for the screen and no more: what is pressed shows on the next one.
    let mut config = egui_wgpu::WgpuConfiguration::default().with_surface_config(egui_wgpu::SurfaceConfig::LOW_LATENCY);
    // No more is asked of the card than it has, which an older driver would refuse whole: the app draws with far less.
    if let egui_wgpu::WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup {
        // OpenGL finds no card for the window there unless it knows of its display.
        #[cfg(target_os = "linux")]
        { setup.display_handle = Some(Box::new(event_loop.owned_display_handle())); }
        let usual = setup.device_descriptor.clone();
        setup.device_descriptor = Arc::new(move |adapter| {
            let mut asked = usual(adapter);
            asked.required_limits = asked.required_limits.or_worse_values_from(&adapter.limits());
            asked
        });
    }
    // A frame that found no surface is painted again, at once when the surface only had to be made anew.
    let (missed, usual) = (Arc::new(AtomicBool::new(false)), config.on_surface_status);
    config.on_surface_status = Arc::new({
        let missed = missed.clone();
        move |status| {
            missed.store(true, Ordering::Relaxed);
            let then = usual(status);
            if !matches!(then, egui_wgpu::SurfaceErrorAction::SkipFrame) { let _ = again.send_event(Wake::Frame(Duration::ZERO)); }
            then
        }
    });
    let app = Program::new(proxy);
    let painter = pollster::block_on(egui_wgpu::winit::Painter::new(app.context().clone(), config, false, Default::default()));
    let now = Instant::now();
    let mut host = Host { app, painter, window: None, repaint_at: None, shown: true, came: vec![], asked: false, paced: now, textures: Default::default(), known: HashSet::new(), missed, system: Box::new(system), script: script(), started: now };
    // The loop takes its display with it, which what is left of the card's still needs.
    #[cfg(target_os = "linux")]
    let _display = event_loop.owned_display_handle();
    event_loop.run_app(&mut host).expect("the event loop runs");
    host.textures.clear();
    host.app.close();
    drop(host.painter);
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
    qbix_ui::system::set_activity(app.activity_as_ptr() as usize);
    if let Some(dir) = app.internal_data_path() {
        // SAFETY: set once, before any other thread starts.
        unsafe { std::env::set_var("QBIX_DATA_DIR", dir) };
    }
    // The system's dark mode and its bars: asked again when the settings change (winit tells it as the scale's), when the
    // window does and on coming back.
    qbix_ui::system::read_system();
    run(EventLoop::with_user_event().with_android_app(app).build().expect("an event loop"), qbix_ui::system::read_system);
}
