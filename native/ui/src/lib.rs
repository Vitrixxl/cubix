//! Qbix, native: egui on wgpu, one code for the desktop, Android and the iPhone. The host (native/host) gives it a
//! window and calls `App::ui` each frame.
//!
//! Each page keeps its state and answers messages (`update`), as with iced: a frame draws the pages from their
//! state, collects the messages of what was pressed, then hands them to `update`; work away from the interface
//! (`Task`) comes back as messages too.
mod algs;
mod ble;
mod block;
mod blur;
mod challenges;
mod charts;
mod ctx;
mod cube3d;
mod devices;
mod diagram;
mod drawn;
pub mod engine;
mod faces;
mod flow;
pub mod frame;
mod help;
mod intro;
mod icon;
mod kit;
mod letters;
mod lifted;
mod page;
mod picker;
mod pictures;
mod profile;
mod press;
mod shelf;
mod sketch;
mod shell;
mod social;
mod spring;
mod settings;
mod shape;
mod surface;
mod swap;
pub mod system;
mod task;
mod theme;
mod timer;
mod tournaments;
mod training;
mod turn;
mod wca;
mod words;
mod wrapped;

use ctx::{Ctx, SyncState, ToastAction};
use egui::{Ui, Vec2};
use qbix_core::api::ApiError;
use qbix_core::store::Store;
use qbix_core::sync;
use shell::Section;
use spring::Spring;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use task::{Job, Task, keyboard};

#[derive(Debug, Clone)]
enum LiveIn {
    Connected(qbix_core::live::Sender),
    Event(qbix_core::live::Event),
}

#[derive(Debug, Clone)]
enum BleIn {
    Started(ble::Handle),
    Report(ble::Report),
}

/// How long what is chosen to train stays as it is before the account is told.
const SETTLES: Duration = Duration::from_millis(600);

/// How long after the site was asked for a newer build it is asked again.
const ASK_AGAIN: Duration = Duration::from_secs(600);

/// What there is to do where the next build only comes to an app opened again (`system::stuck`).
const REOPEN: &str = "Close Qbix and open it again to get the new version";

/// The builds the site offers: the one this app's host runs in its place, and the one to install.
#[derive(Clone, Copy, Debug)]
struct Offered {
    run: Option<u64>,
    installed: Option<u64>,
}

impl Offered {
    /// What is newer than `build`. An APK newer than the build to run is for what only it brings, a change of the host.
    fn over(self, build: u64) -> Self {
        let installed = self.installed.filter(|b| *b > build);
        Self { run: self.run.filter(|b| *b > build && Some(*b) >= installed), installed }
    }
}

#[derive(Debug, Clone)]
enum Message {
    /// The system's dark mode, at start and whenever it changes.
    SystemTheme(bool),
    Live(LiveIn),
    Ble(BleIn),
    Go(Section),
    /// What was held (a key, a finger) starts nothing.
    LetGo,
    /// A phone's menu of the section's pages, opened or closed.
    SubMenu(shell::Menu),
    /// A choice made in that menu.
    Pick(Box<Message>),
    Frame(Instant),
    Key(keyboard::Event),
    Resized(Vec2),
    Dropped(std::path::PathBuf),
    /// What was pressed or let go of, with when it was.
    At(Instant, Box<Message>),
    Toast(ToastAction),
    ToastClose,
    /// What the server offers.
    Latest(Offered),
    /// The build that came by itself, or the one to install since it could not, if any: it is offered.
    Came(Option<u64>),
    /// How far its download is, in hundredths.
    Fetched(u8),
    Installed(bool),
    SyncTick,
    /// An exchange with the server is over: the session it was made in, the operations it sent up, if any, and what came
    /// of it.
    Synced(Option<String>, Vec<String>, Result<sync::Answer, ApiError>),
    Timer(timer::Msg),
    Settings(settings::Msg),
    Help(help::Msg),
    Devices(devices::Msg),
    Profile(profile::Msg),
    Challenges(challenges::Msg),
    Algs(algs::Msg),
    Social(social::Msg),
    Training(training::Msg),
    /// What deletes asked first, answered: done, or left.
    Confirm(bool),
    /// Ctrl+K's search over the whole app: opened or closed, what is typed, the result taken (its messages, in turn).
    Palette(bool),
    PaletteQuery(String),
    Run(Vec<Message>),
    /// A case opened in the algorithms, wherever it was found.
    OpenCase(String),
    /// A change could not be written on the device, and why.
    Unsaved(String),
}

/// What the search finds: its icon, its name, what it is, and what opens it.
type Found = (char, String, String, Vec<Message>);

pub struct App {
    ctx: Ctx,
    section: Section,
    sub_menu: shell::Menu,
    timer: timer::Page,
    settings: settings::Page,
    help: help::Page,
    devices: devices::Page,
    profile: profile::Page,
    challenges: challenges::Page,
    algs: algs::Page,
    social: social::Page,
    training: training::Page,
    /// The radio runs once the smart cubes were asked for.
    radio: bool,
    // The shell's motion.
    /// The colour under every page, as it stands.
    stand: block::Standing,
    drawer: Spring,
    menu: Spring,
    /// The section left with its drawer open, which goes away over the next one.
    drawer_of: Option<Section>,
    /// A section was just entered: its page is not a change of page.
    entered: bool,
    /// The page shown: whether it has the window for itself, how deep it is in its section, its place among the pages
    /// there; and the change from the one left.
    place: (bool, i32, usize),
    turn: turn::Turn,
    before: turn::Before,
    /// Where the section just entered comes from: 1 from the right, -1 from the left.
    way: f32,
    enter: Spring,
    /// The page a finger is taking the window from, how far to a side it has to go for the next one; whether what this
    /// press does is settled already.
    swipe: Option<Swipe>,
    settled: bool,
    /// Where a finger that had taken one page to its end goes on from.
    grip: Option<f32>,
    /// Where it was in the last moments, and when; where it came down.
    track: Vec<(f64, f32)>,
    began: Option<egui::Pos2>,
    /// The field written in, and whether a phone's keyboard would be over it.
    written: Option<(egui::Id, bool)>,
    /// When the app went out of sight, until it is back; when it was last said to be used (`used`).
    left: Option<u64>,
    used: u64,
    /// The intro's time, in seconds, and whether it stands still there (QBIX_INTRO, for the captures).
    intro: f32,
    intro_still: bool,
    toast: Spring,
    toast_text: Option<(String, Option<ToastAction>)>,
    /// A deletion waiting for its confirmation: the question, then what it does; the dialog's motion; set while it is
    /// done, once confirmed.
    ask: Option<Box<Message>>,
    /// What the dialog says, kept while it leaves after the answer.
    said: [String; 3],
    asking: Spring,
    confirmed: bool,
    /// Ctrl+K's search: what is looked for while it is open, what it was last, shown while it leaves, what had the
    /// keyboard before it, the result the arrows are on, its motion.
    palette: Option<String>,
    sought: String,
    palette_from: Option<egui::Id>,
    palette_at: usize,
    palette_m: Spring,
    /// What the search finds (`found`), for what is typed and the algorithms' puzzle.
    searched: ctx::Memo<(String, String), Vec<Found>>,
    toast_until: Option<Instant>,
    /// When each of the next frame's events came, in their order, as the window saw them.
    came: Vec<Instant>,
    last_frame: Option<Instant>,
    moving: bool,
    // The synchronisation.
    syncing: bool,
    /// How many operations go up one by one: a batch of them was refused, for one or more of them.
    single: usize,
    /// An account just signed in: all it has comes down before anything goes up, which may be there already.
    behind: bool,
    pull_due: bool,
    /// What is chosen to train as it was last compared with the account's (the settings, the account's entries); changed
    /// since, when it is compared again.
    agreed: (u64, u64),
    agree_at: Option<((u64, u64), Instant)>,
    /// The account's cursor as the socket last said it: past this device's, there is something to read.
    news: i64,
    /// The socket went down since it was last up: what was said meanwhile is not known.
    fell: bool,
    /// The site has not been asked yet whether it offers a newer build.
    build_due: bool,
    /// When it is asked again, by an app left open for days.
    build_next: Option<Instant>,
    /// The build asked for from the settings, while it comes by itself.
    coming: Option<u64>,
    // The runtime: messages coming back from threads, and what wakes the window for them.
    tx: Sender<Message>,
    rx: Receiver<Message>,
    queue: std::collections::VecDeque<Message>,
    egui: Option<egui::Context>,
    /// The socket's server and account, and the generation that tells an old socket's events from the current's.
    live: Option<(String, Option<String>)>,
    live_generation: Arc<AtomicU64>,
    radio_started: bool,
    dark: Option<bool>,
    size: Vec2,
    /// Whether the screen is so fine that a letter is drawn at one place in its pixel (`look`).
    fine: bool,
}

impl Default for App {
    fn default() -> Self { Self::new() }
}

/// The store being read since the program began, and what else the first pages wait for.
static BEGUN: std::sync::Mutex<Option<std::thread::JoinHandle<Store>>> = std::sync::Mutex::new(None);

/// Keeps the person's data for this app while what is returned is kept; None when another one is open on them.
pub fn alone() -> Option<qbix_core::keep::Alone> { qbix_core::keep::alone(&qbix_core::store::default_dir(), Duration::from_secs(5)) }

/// Begins reading what the app opens on, while the host gets its window ready. `App::new` does it if nothing did.
pub fn begin() {
    let mut begun = BEGUN.lock().unwrap_or_else(|e| e.into_inner());
    if begun.is_some() { return }
    *begun = Some(std::thread::spawn(|| {
        let store = Store::open(&qbix_core::store::default_dir());
        // A first scramble, for the tables the others are found with: they take a moment.
        let context = store.settings.context.clone();
        std::thread::spawn(move || qbix_core::scramble::practice(&context, 0));
        store
    }));
    // The cases, the methods, the guides: read once, by the first page that asks for them otherwise.
    std::thread::spawn(|| {
        qbix_core::catalog::catalog();
        qbix_core::methods::solving("333");
        help::matching("");
    });
}

/// A page on its way under a finger: the one it leaves, the next one and the side that is on (1 to the right).
#[derive(Clone, Copy)]
struct Swipe {
    from: Section,
    to: Section,
    way: f32,
    /// Where the finger would be with the page left in its place.
    from_x: f32,
    /// The finger has it; let go too soon, it comes back.
    held: bool,
    back: bool,
}

impl App {
    pub fn new() -> Self {
        begin();
        let begun = BEGUN.lock().unwrap_or_else(|e| e.into_inner()).take();
        let mut store = begun.and_then(|t| t.join().ok()).unwrap_or_else(|| Store::open(&qbix_core::store::default_dir()));
        // As the system was when the app last ran, until it says how it is: the first pictures are not of the other mode.
        theme::set_system_dark(store.settings.pref("theme.system") == Some("dark"));
        theme::apply_settings(&store.settings);
        let language = if store.settings.language.is_empty() { qbix_core::i18n::system_language().to_string() } else { store.settings.language.clone() };
        qbix_core::i18n::set_language(&language);
        // Its translations are read while the window opens, not by the first text drawn.
        std::thread::spawn(|| qbix_core::t(""));
        store.take_up(qbix_core::store::now_ms());
        let ctx = Ctx::new(store);
        let (timer, task) = timer::Page::new(&ctx);
        let training = training::Page::new(&ctx);
        let section = match std::env::var("QBIX_SECTION").as_deref() {
            Ok("training") => Section::Training,
            Ok("algs") => Section::Algs,
            Ok("challenges") => Section::Challenges,
            Ok("social") => Section::Social,
            Ok("profile") => Section::Profile,
            Ok("settings") => Section::Settings,
            Ok("help") => Section::Help,
            Ok("devices") => Section::Devices,
            _ => Section::Timer,
        };
        let (tx, rx) = channel();
        let still = std::env::var("QBIX_INTRO").ok().and_then(|v| v.parse::<f32>().ok());
        let intro = still.unwrap_or(0.0);
        let mut app = Self {
            ctx,
            section,
            // QBIX_MENU opens a phone's menu from the start, for the captures.
            sub_menu: match std::env::var("QBIX_MENU").as_deref() {
                Ok("pages") => shell::Menu::Pages,
                Ok("sections") => shell::Menu::Sections,
                _ => shell::Menu::Closed,
            },
            timer,
            settings: settings::Page::new(),
            help: help::Page::new(),
            devices: devices::Page::new(),
            profile: profile::Page::new(),
            challenges: challenges::Page::new(),
            algs: algs::Page::new(),
            social: social::Page::new(),
            training,
            radio: section == Section::Devices,
            stand: block::Standing::new(),
            drawer: Spring::dialog(0.0),
            menu: Spring::dialog(if std::env::var_os("QBIX_MENU").is_some() { 1.0 } else { 0.0 }),
            drawer_of: None,
            place: (false, 0, 0),
            entered: true,
            // Under the intro the page waits a little low, and rises into place as it opens.
            turn: turn::Turn::new(),
            before: Default::default(),
            way: 0.0,
            left: None,
            swipe: None,
            grip: None,
            track: vec![],
            began: None,
            settled: false,
            written: None,
            used: 0,
            enter: Spring::smooth(if intro < intro::REVEAL { 0.0 } else { 1.0 }),
            intro,
            intro_still: still.is_some(),
            toast: Spring::dialog(0.0),
            toast_text: None,
            ask: None,
            said: Default::default(),
            asking: Spring::dialog(0.0),
            // QBIX_PALETTE opens Ctrl+K's search on its words, for the captures.
            palette: std::env::var("QBIX_PALETTE").ok(),
            sought: String::new(),
            palette_from: None,
            palette_at: 0,
            searched: Default::default(),
            palette_m: Spring::dialog(if std::env::var_os("QBIX_PALETTE").is_some() { 1.0 } else { 0.0 }),
            confirmed: false,
            toast_until: None,
            came: vec![],
            last_frame: None,
            moving: true,
            syncing: false,
            single: 0,
            behind: false,
            pull_due: false,
            agreed: (0, 0),
            agree_at: None,
            news: 0,
            fell: false,
            // A build made to be served asks the server whether it offers a newer one.
            build_due: system::looks(),
            build_next: None,
            coming: None,
            tx,
            rx,
            queue: Default::default(),
            egui: None,
            live: None,
            live_generation: Arc::new(AtomicU64::new(0)),
            radio_started: false,
            dark: None,
            size: Vec2::ZERO,
            fine: false,
        };
        if let Ok(id) = std::env::var("QBIX_CASE") {
            app.ctx.store.settings.set_pref("algs.step.cfop", std::env::var("QBIX_STEP").unwrap_or_else(|_| "2".into()));
            app.algs.show(&id, &app.ctx);
        }
        // QBIX_UPDATE offers a newer build, so much of it here (0 to 100, anything else for none), or lets the settings
        // look for one as a build that is served does (look), for the captures.
        if let Ok(here) = std::env::var("QBIX_UPDATE") && here != "look" {
            app.ctx.update = Some(ctx::Update { build: 1, here: here.parse().ok() });
            app.ctx.toast_with(qbix_core::t(if app.ctx.update.is_some_and(|u| u.coming().is_some()) { "Downloading the update…" } else { "A new version is available" }), ToastAction::Update);
        }
        // QBIX_SOLVE opens the last solve in the statistics, for the captures.
        if std::env::var_os("QBIX_SOLVE").is_some() { (app.profile.solve, app.profile.open) = (app.ctx.store.solves.last().map(|s| s.id), true) }
        let first = app.enter_section();
        app.run(first);
        app.run(task.map(Message::Timer));
        app.profile.prepare(&app.ctx);
        let (tx, wake) = (app.tx.clone(), app.ctx.wake.clone());
        app.ctx.store.on_trouble(move |e| {
            let _ = tx.send(Message::Unsaved(e.to_string()));
            if let Some(w) = wake.get() { w.request_repaint() }
        });
        // The socket says whether anything changed since this device was last here; one that holds nothing yet reads at once.
        if app.ctx.store.cursor == 0 { app.run(Task::done(Message::SyncTick)) } else if app.ctx.store.signed_in() { app.ctx.sync = SyncState::Syncing }
        // Linux says its dark mode through the desktop portal: once now, then at each change.
        #[cfg(target_os = "linux")]
        {
            let (tx, wake) = (app.tx.clone(), app.ctx.wake.clone());
            // A window at rest draws nothing until it is woken.
            let tell = move |dark: bool| tx.send(Message::SystemTheme(dark)).is_ok_and(|()| {
                if let Some(w) = wake.get() { w.request_repaint() }
                true
            });
            std::thread::spawn(move || {
                use futures_util::StreamExt;
                let dark = |p: mundy::Preferences| p.color_scheme == mundy::ColorScheme::Dark;
                if let Some(p) = mundy::Preferences::once_blocking(mundy::Interest::ColorScheme, Duration::from_millis(300)) { tell(dark(p)); }
                let stream = mundy::Preferences::stream(mundy::Interest::ColorScheme);
                futures_util::pin_mut!(stream);
                while let Some(p) = pollster::block_on(stream.next()) {
                    if !tell(dark(p)) { break }
                }
            });
        }
        // A beat every 45 seconds, the first sooner: the account's changes are pulled then, if no socket tells of them.
        let beat = app.tx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(5));
            while beat.send(Message::SyncTick).is_ok() {
                std::thread::sleep(Duration::from_secs(45));
            }
        });
        app
    }

    /// The app leaves the screen: what it holds is written now, whole.
    pub fn rest(&mut self) {
        let now = qbix_core::store::now_ms();
        self.left = Some(now);
        self.used(now);
        self.ctx.store.rest()
    }

    /// Keeps when the app was last used, for the sessions to be taken up if it opens again soon.
    fn used(&mut self, now: u64) {
        self.used = now;
        self.ctx.store.used(now);
        self.ctx.store.save();
    }

    /// Waits until the device has everything (the bench, before it copies the file).
    pub fn flush(&self) -> std::io::Result<()> { self.ctx.store.flush() }

    /// Sets egui up for the app, before the first frame: its faces and its look.
    pub fn setup(&mut self, ctx: &egui::Context) {
        ctx.set_fonts(theme::fonts());
        self.look(ctx);
        let _ = self.ctx.wake.set(ctx.clone());
        self.egui = Some(ctx.clone());
    }

    /// egui's own look, which follows the theme.
    fn look(&mut self, ctx: &egui::Context) {
        let fine = kit::fine(ctx);
        self.fine = fine;
        ctx.all_styles_mut(|style| {
            style.visuals = if theme::is_dark() { egui::Visuals::dark() } else { egui::Visuals::light() };
            // Where a quarter of a pixel is too small to be seen, a letter is drawn once, not at four places in its pixel.
            style.visuals.text_options.subpixel_binning = !fine;
            style.visuals.panel_fill = theme::ground().into();
            style.visuals.selection.bg_fill = theme::fade(theme::acc(), 0.3).into();
            style.visuals.text_cursor.stroke = egui::Stroke::new(2.0, theme::acc());
            style.interaction.selectable_labels = false;
            style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        });
    }

    /// Runs what a message asked for: messages now go to the queue, work goes to a thread and comes back as one.
    fn run(&mut self, task: Task<Message>) {
        for job in task.0 {
            match job {
                Job::Done(m) => self.queue.push_back(m),
                Job::Copy(text) => {
                    if let Some(e) = &self.egui { e.copy_text(text) }
                }
                Job::Work(work) => {
                    let (tx, wake) = (self.tx.clone(), self.egui.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(work());
                        if let Some(w) = wake { w.request_repaint() }
                    });
                }
            }
        }
    }

    /// When the events the next frame is given came: a solve is timed on its presses, not on the frames that answer them.
    pub fn came(&mut self, at: Vec<Instant>) { self.came = at }

    /// Whether a phone's menu is there, which says who is here.
    fn who(&self) -> bool { self.ctx.phone && self.sub_menu == shell::Menu::Sections && self.menu.value > 0.002 }

    /// On a phone a finger that goes to a side takes the page with it, the one of the section beside coming right after, in
    /// the navigation's order: they are where the finger is. Let go past the half, or flung, the next one goes on to its
    /// place at the speed it had; else the page comes back. Taken again on its way, or held past its end, it goes on.
    fn slide(&mut self, ui: &Ui, window: egui::Rect) {
        const ASIDE: f32 = 0.16;
        /// What a finger goes before it is known where to, and the speed of one that flings, in points a second.
        const SLOP: f32 = 10.0;
        const FLUNG: f32 = 200.0;
        let (down, from, at, time, taken) = ui.input(|i| (i.pointer.primary_down(), i.pointer.press_origin(), i.pointer.latest_pos(), i.time, i.events.iter().any(|e| matches!(e, egui::Event::Touch { phase: egui::TouchPhase::Cancel, .. }))));
        let wide = window.width();
        // Down, to a side and up again before a frame could follow it (a phone that stalls): flung all the same, and nothing
        // held on the page it was on.
        let (began, known) = (self.began.take(), self.settled || self.grip.is_some());
        if down { self.began = from } else if !known && self.swipe.is_none() && let Some((a, b)) = ui.input(|i| {
            let at = |ends: bool| i.events.iter().rev().find_map(|e| match e { egui::Event::Touch { phase, pos, .. } if (*phase == egui::TouchPhase::End) == ends && (ends || *phase == egui::TouchPhase::Start) => Some(*pos), _ => None });
            began.or(at(false)).zip(at(true))
        }) {
            let by = b - a;
            let aside = a.x < window.left() + wide * ASIDE || a.x > window.right() - wide * ASIDE;
            if !taken && !aside && by.x.abs() > 4.0 * SLOP && by.x.abs() > by.y.abs() * 1.3 { return self.turn_page(ui, by.x, b.x, false) }
        }
        if !down { (self.settled, self.grip) = (false, None) }
        let by = self.grip.map(|x| egui::pos2(x, 0.0)).or(from).zip(at).map_or(Vec2::ZERO, |(a, b)| egui::vec2(b.x - a.x, if self.grip.is_some() { 0.0 } else { b.y - a.y }));
        // Lifted, it is nowhere: it was there last.
        let x = at.map(|p| p.x).or(self.track.last().map(|t| t.1)).unwrap_or(0.0);
        // How fast it goes: by where it was a moment ago, whether or not it moved in the last frame, as it does not in the
        // one that lifts it.
        if !down && self.swipe.is_none_or(|s| !s.held) { self.track.clear() } else { self.track.push((time, x)) }
        let old = self.track.iter().rposition(|t| time - t.0 > 0.1).unwrap_or(0);
        self.track.drain(..old);
        let speed = self.track.first().filter(|t| time - t.0 > 0.004).map_or(0.0, |t| (x - t.1) / (time - t.0) as f32);
        // From a side it is the system's own gesture, which goes back or puts the keyboard away.
        let aside = self.grip.is_none() && from.is_none_or(|p| p.x < window.left() + wide * ASIDE || p.x > window.right() - wide * ASIDE);
        // Whether this press goes to a side, once it is known.
        let goes = down && !self.settled && !aside && by.x.abs() >= if self.grip.is_some() { 0.5 } else { SLOP } && by.x.abs() > by.y.abs() * 1.3;
        if let Some(mut s) = self.swipe {
            // Something else took the page elsewhere.
            if s.to != self.section { return self.swipe = None }
            let far = self.enter.value;
            if s.held {
                let now = (s.from_x - x) * s.way / wide;
                if taken || !down {
                    let flung = -speed * s.way;
                    let on = !taken && if flung.abs() > FLUNG { flung > 0.0 } else { far > 0.5 };
                    (s.held, s.back) = (false, !on);
                    self.enter = Spring::with(far, 150.0, 1.0);
                    self.enter.fling(if on { 1.0 } else { 0.0 }, if taken { 0.0 } else { (flung / wide).clamp(-6.0, 6.0) });
                } else if now >= 1.0 || now < -0.02 {
                    // All there, or back where it was: the finger goes on from here.
                    self.swipe = None;
                    (self.grip, self.settled) = (Some(x), false);
                    if now < 0.0 { self.back_to(s.from) } else { self.enter.set(1.0) }
                    return ui.ctx().request_repaint();
                } else {
                    self.enter.set(now.clamp(0.0, 0.9999));
                }
                self.swipe = Some(s);
            } else if goes {
                // Taken again where it is.
                self.settled = true;
                self.enter.set(far.clamp(0.0, 0.9999));
                self.swipe = Some(Swipe { held: true, back: false, from_x: x + far * wide * s.way, ..s });
            } else if s.back && far <= 0.002 {
                // All of the page left is seen again: it is there.
                self.swipe = None;
                self.back_to(s.from);
            } else if !s.back && self.enter.settled() {
                self.swipe = None;
            }
            self.moving = true;
            return ui.ctx().request_repaint();
        }
        if !down || self.settled || !self.ctx.phone || !kit::touched(ui) { return }
        if self.grip.is_none() && by.x.abs() < SLOP && by.y.abs() < SLOP { return }
        if self.grip.is_some() && !goes { return }
        self.settled = true;
        if goes { self.turn_page(ui, by.x, x, true) }
    }

    /// Begins to take the page to a side, as a finger now at `x` has gone `by`; not `held`, it is on its way at once.
    fn turn_page(&mut self, ui: &Ui, by: f32, x: f32, held: bool) {
        let free = match self.section { Section::Timer => self.timer.idles(), _ => !self.timing() };
        let still = self.drawer.value < 0.01 && self.menu.value < 0.01 && self.asking.value < 0.01 && self.palette.is_none() && self.enter.settled();
        if !free || !still || !self.ctx.phone || !kit::touched(ui) || self.place.0 || kit::gripped(ui.ctx()) { return }
        // The sections behind the three points are after the last one.
        let all: Vec<Section> = shell::phone_order().collect();
        let (here, way) = (all.iter().position(|s| *s == self.section).unwrap_or(all.len()) as i32, if by < 0.0 { 1 } else { -1 });
        let Some(next) = usize::try_from(here + way).ok().and_then(|i| all.get(i)).copied() else { return };
        self.timer.let_go();
        // What one writes in stays with the page left.
        ui.ctx().memory_mut(|m| if let Some(id) = m.focused() { m.surrender_focus(id) });
        self.swipe = Some(Swipe { from: self.section, to: next, way: way as f32, from_x: x, held, back: false });
        self.queue.push_back(Message::Go(next));
        ui.ctx().request_repaint();
    }

    /// The page a finger left is there again, whole.
    fn back_to(&mut self, section: Section) {
        self.section = section;
        (self.entered, self.place) = (false, self.page_state().1);
        self.turn.leave(turn::Reach::Page, Vec2::ZERO);
        self.enter.set(1.0);
    }

    /// How much of a phone's foot the keyboard covers, when what one writes in would be under it. Android says nothing of it
    /// to an app that draws itself: it is taken to be as tall as the tallest usual ones.
    fn lift(&mut self, ui: &Ui, window: egui::Rect) -> f32 {
        const TALL: f32 = 0.42;
        let ctx = ui.ctx();
        let field = ctx.memory(|m| m.focused()).filter(|_| system::android() && self.ctx.phone && ctx.text_edit_focused());
        match field {
            None => self.written = None,
            Some(id) if self.written.is_none_or(|w| w.0 != id) => if let Some(r) = ctx.read_response(id) {
                self.written = Some((id, r.rect.bottom() + system::keyboard() > window.bottom() - window.height() * TALL - 16.0));
            },
            _ => {}
        }
        // At once: the keyboard has its own way of coming, nothing follows it there.
        let high = if self.written.is_some_and(|w| w.1) { window.height() * TALL } else { 0.0 };
        system::set_keyboard(high);
        high
    }

    /// One frame: what came back from threads, the window's input, the page drawn, what was pressed.
    pub fn ui(&mut self, ui: &mut Ui) {
        if self.egui.is_none() { self.setup(ui.ctx()) }
        // Another screen, or a page made larger: a window often opens at a scale that its screen then corrects.
        if self.fine != kit::fine(ui.ctx()) { self.look(ui.ctx()) }
        words::begin(ui.ctx());
        drawn::begin();
        self.follow(ui);
        self.subscriptions();
        let now = qbix_core::clock::now();
        let (whole, safe) = (ui.ctx().viewport_rect(), ui.ctx().content_rect());
        self.slide(ui, whole);
        let bar = if system::android() { system::bars(ui.ctx())[3] } else { (whole.bottom() - safe.bottom()).max(0.0) };
        // The page's own foot goes over the keyboard for a field of the page; a sheet over it goes there itself.
        let covered = self.lift(ui, whole);
        block::set_float(self.ctx.phone, whole.height(), if self.drawer.target > 0.5 { bar } else { bar.max(covered) });
        let size = ui.max_rect().size();
        if size != self.size {
            // A menu lies where the window it was opened in had room for it: another may not show it at all.
            if self.size != Vec2::ZERO && self.menu.target > 0.0 { self.queue.push_back(Message::SubMenu(shell::Menu::Closed)) }
            self.size = size;
            self.queue.push_back(Message::Resized(size));
        }
        // The window says it, or the platform did (Linux's comes from the portal, in `new`).
        let told = system::told_dark().or_else(|| ui.input(|i| i.raw.system_theme).map(|t| t == egui::Theme::Dark).filter(|_| !cfg!(target_os = "linux")));
        if let Some(dark) = told
            && self.dark != Some(dark)
        {
            self.dark = Some(dark);
            self.queue.push_back(Message::SystemTheme(dark));
        }
        let events = ui.input(|i| i.events.clone());
        // While a time starts or counts every key is its own: what had the focus gives it up, and Tab takes it nowhere.
        if self.timing() {
            ui.ctx().memory_mut(|m| {
                m.move_focus(egui::FocusDirection::None);
                if let Some(id) = m.focused() { m.surrender_focus(id) }
            })
        }
        let came = Some(std::mem::take(&mut self.came)).filter(|c| c.len() == events.len());
        let when = |i: usize| came.as_ref().map_or(now, |c| c[i]);
        // The window left, or a touch the system took: nothing will say that what is held is let go of. A key's own release
        // may come with it (X11, Windows), which is not one's.
        let cancelled = events.iter().any(|e| matches!(e, egui::Event::Touch { phase: egui::TouchPhase::Cancel, .. }));
        let taken = cancelled || events.iter().any(|e| matches!(e, egui::Event::WindowFocused(false)) || matches!(e, egui::Event::PointerGone) && ui.input(|i| i.pointer.any_down()));
        // Taken from a side as one writes, it was the gesture that puts a phone's keyboard away, of which nothing else is said:
        // the field is left with it, and the page goes back to its foot.
        let side = ui.input(|i| i.pointer.press_origin()).is_some_and(|p| p.x < whole.left() + 48.0 || p.x > whole.right() - 48.0);
        if cancelled && side && self.written.is_some() { ui.ctx().memory_mut(|m| if let Some(id) = m.focused() { m.surrender_focus(id) }) }
        // egui would believe the finger still down.
        if cancelled { ui.input_mut(|i| i.pointer = Default::default()) }
        // Tab gives the keys to a button: where Space is a timer's, it takes them back.
        if events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Space, pressed: true, .. })) && !ui.ctx().text_edit_focused() && self.ask.is_none() && match self.section {
            Section::Timer => self.timer.pad(&self.ctx),
            Section::Training => self.training.pad(),
            Section::Challenges => self.challenges.pad(&self.ctx),
            _ => false,
        } && let Some(id) = ui.memory(|m| m.focused()) { ui.memory_mut(|m| m.surrender_focus(id)) }
        // Keys typed in a field are the field's, but for a phone's back and those that open the search and move in what it
        // found; a button reached with Tab has what presses it alone.
        let typing = ui.ctx().text_edit_focused();
        let reached = !typing && ui.ctx().egui_wants_keyboard_input();
        let moves = |k: egui::Key| k == egui::Key::BrowserBack || self.palette.is_some() && matches!(k, egui::Key::ArrowUp | egui::Key::ArrowDown | egui::Key::Enter | egui::Key::Escape);
        let presses = |k: egui::Key| matches!(k, egui::Key::Space | egui::Key::Enter | egui::Key::ArrowUp | egui::Key::ArrowDown | egui::Key::ArrowLeft | egui::Key::ArrowRight);
        if typing { ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Key { key, .. } if moves(*key)))) }
        for (i, event) in events.iter().enumerate() {
            if let egui::Event::Key { key, pressed, repeat, modifiers, .. } = *event {
                if typing && !moves(key) && !(key == egui::Key::K && modifiers.command) || reached && presses(key) || taken && !pressed { continue }
                // The page is left, and the field with it: the keyboard would stay on the screen.
                if key == egui::Key::BrowserBack { ui.ctx().memory_mut(|m| if let Some(id) = m.focused() { m.surrender_focus(id) }) }
                let key = keyboard::of(key);
                let key = Message::Key(if pressed { keyboard::Event::KeyPressed { key, modifiers: keyboard::Modifiers { command: modifiers.command, alt: modifiers.alt }, repeat } } else { keyboard::Event::KeyReleased { key } });
                self.queue.push_back(Message::At(when(i), Box::new(key)));
            }
        }
        if taken { self.queue.push_back(Message::LetGo) }
        for file in ui.input(|i| i.raw.dropped_files.clone()) {
            self.queue.push_back(Message::Dropped(file.path().to_path_buf()))
        }
        if self.moving || self.beat().is_some() || self.toast_until.is_some_and(|u| now >= u) || self.agree_at.is_some_and(|a| now >= a.1) { self.queue.push_back(Message::Frame(now)) }
        self.drain();
        if self.section == Section::Profile || self.who() { self.profile.refresh(&self.ctx) }

        // The year told has colours of its own, for as long as it is there.
        match self.profile.wrapped.wears().filter(|_| self.section == Section::Profile) {
            Some(mix) => theme::apply(mix, self.ctx.store.settings.pref("theme.mode").unwrap_or("system")),
            None => theme::apply_settings(&self.ctx.store.settings),
        }
        let mut out = Vec::new();
        self.draw(ui, &mut out);
        self.before.draw(ui.ctx());
        // The page may have asked its colour elsewhere: it goes there.
        self.moving |= self.stand.restless();
        // A mouse or a touchpad never starts a time nor stops one, wherever it presses: a key, a finger or a cube does. After
        // a try, it goes on to the next case.
        if !events.iter().any(|e| matches!(e, egui::Event::Touch { .. })) && !ui.input(|i| i.any_touches()) {
            let goes = self.section == Section::Training && self.training.goes_on();
            out.retain(|m| !m.releases() && (goes || !m.presses()));
        }
        // What a press did counts from the press, the rest from when it was let go.
        let button = |down: bool| events.iter().rposition(|e| matches!(e, egui::Event::PointerButton { pressed, .. } if *pressed == down)).map(when);
        let (pressed, released) = (button(true), button(false));
        self.queue.extend(out.into_iter().map(|m| match if m.presses() { pressed } else { released.or(pressed) } {
            Some(at) => Message::At(at, Box::new(m)),
            None => m,
        }));
        self.drain();
        if self.moving { return ui.ctx().request_repaint() }
        // Nothing moves and no time runs: what would make a page's arrival stumble is done now.
        if self.beat().is_none_or(|b| b >= Duration::from_secs(1)) {
            words::room(ui.ctx());
            if letters::ready(ui.ctx()) { ui.ctx().request_repaint() }
        }
        // At rest, a frame only when something is due: the time that counts, the end of what the app had to say.
        let gone = qbix_core::clock::now() - now;
        for due in [self.beat(), self.toast_until.map(|u| u - now), self.agree_at.map(|a| a.1 - now)].into_iter().flatten() { ui.ctx().request_repaint_after(due.saturating_sub(gone)) }
    }

    /// Whether the next frame is due now, for something on the page moves.
    pub fn moving(&self) -> bool { self.moving }

    /// Whether a time is being started, or counts, on the page shown.
    fn timing(&self) -> bool {
        match self.section {
            Section::Timer => self.timer.running() || self.timer.busy(),
            Section::Training => self.training.running() || self.training.busy(),
            Section::Challenges => self.challenges.timing() || self.challenges.tournaments.timing(),
            _ => false,
        }
    }

    /// How soon a time shown changes by itself.
    fn beat(&self) -> Option<Duration> { [self.timer.beat(&self.ctx), (self.section == Section::Training).then(|| self.training.beat(&self.ctx)).flatten(), self.challenges.beat()].into_iter().flatten().min() }

    fn drain(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            self.queue.push_back(m)
        }
        let before = (theme::revision(), qbix_core::i18n::language());
        let signed_in = self.ctx.store.signed_in();
        while let Some(m) = self.queue.pop_front() {
            let task = self.update(m);
            self.run(task);
        }
        // A new theme: egui's own look follows.
        if (theme::revision(), qbix_core::i18n::language()) != before && let Some(e) = self.egui.clone() {
            self.before.keep(&e, qbix_core::i18n::language() != before.1);
            self.look(&e);
        }
        // The settings of an account signed out of are others: they take their place at once.
        if signed_in != self.ctx.store.signed_in() && self.section == Section::Settings && let Some(e) = &self.egui { self.before.keep(e, true) }
    }

    /// The app's socket, open again when the server or the account changes; the radio, once asked for.
    fn subscriptions(&mut self) {
        let key = (self.ctx.store.settings.server.clone(), self.ctx.store.token.clone());
        if self.live.as_ref() != Some(&key) {
            let generation = self.live_generation.fetch_add(1, Ordering::Relaxed) + 1;
            let (current, tx, wake) = (self.live_generation.clone(), self.tx.clone(), self.egui.clone());
            let sender = qbix_core::live::connect(&key.0, key.1.clone(), self.ctx.store.cursor, move |e| {
                let live = current.load(Ordering::Relaxed) == generation && tx.send(Message::Live(LiveIn::Event(e))).is_ok();
                if let Some(w) = &wake { w.request_repaint() }
                live
            });
            self.queue.push_back(Message::Live(LiveIn::Connected(sender)));
            (self.live, self.ctx.online, self.news) = (Some(key), false, 0);
        }
        if !self.radio_started && (self.radio || self.ctx.store.settings.smart_cube.is_some()) {
            self.radio_started = true;
            let (tx, wake) = (self.tx.clone(), self.egui.clone());
            let handle = ble::start(move |r| {
                let ok = tx.send(Message::Ble(BleIn::Report(r))).is_ok();
                if let Some(w) = &wake { w.request_repaint() }
                ok
            });
            self.queue.push_back(Message::Ble(BleIn::Started(handle)));
        }
    }

    /// What a section asks for as it is entered (its figures read again, what it shows loaded).
    fn enter_section(&mut self) -> Task<Message> {
        match self.section {
            // QBIX_MODULE starts a module (of the daily training, or by its id), QBIX_EDIT opens one's settings, for the captures.
            Section::Training => match std::env::var("QBIX_MODULE").ok() {
                Some(m) if self.entered => self.training.update(training::Msg::Start(Some(m)), &mut self.ctx).map(Message::Training),
                None if self.entered && let Ok(id) = std::env::var("QBIX_EDIT") => self.training.update(training::Msg::ModuleEdit(Some(id)), &mut self.ctx).map(Message::Training),
                // QBIX_ZEN starts the tab's training, for the captures.
                None if self.entered && std::env::var_os("QBIX_ZEN").is_some() => self.training.update(training::Msg::Begin, &mut self.ctx).map(Message::Training),
                // QBIX_RECAP shows the end of the last recognition, for the captures.
                None if self.entered && std::env::var_os("QBIX_RECAP").is_some() => {
                    self.training.recap_last(&self.ctx);
                    Task::none()
                }
                // QBIX_PANE=daily|choose|cases|set:<set> opens the daily training's settings, the cases' choice, their figures or a set's cases, for the captures.
                None if self.entered && let Ok(pane) = std::env::var("QBIX_PANE") => self.training.update(training::Msg::Drawer(Some(match pane.as_str() {
                    "choose" => training::Pane::Choose,
                    "cases" => training::Pane::ByCase,
                    p if let Some(set) = p.strip_prefix("set:").and_then(|id| qbix_core::catalog::catalog().sets.iter().find(|s| s.id == id)) => training::Pane::Set(set.id.as_str()),
                    _ => training::Pane::Daily,
                })), &mut self.ctx).map(Message::Training),
                // QBIX_SETUP opens the training's setup at a step, for the captures.
                None if self.entered && let Some(step) = std::env::var("QBIX_SETUP").ok().and_then(|s| s.parse().ok()) => self.training.update(training::Msg::SetupStep(step), &mut self.ctx).map(Message::Training),
                _ => self.training.enter(&mut self.ctx).map(Message::Training),
            },
            // QBIX_YEAR=3 opens the year told on a page, for the captures.
            Section::Profile if self.entered && std::env::var_os("QBIX_YEAR").is_some() => self.profile.update(profile::Msg::Year(wrapped::Msg::Open), &mut self.ctx).map(Message::Profile),
            Section::Profile => self.profile.enter(&self.ctx).map(Message::Profile),
            Section::Challenges => self.challenges.enter(&self.ctx).map(Message::Challenges),
            Section::Social => self.social.enter(&self.ctx).map(Message::Social),
            _ => Task::none(),
        }
    }

    fn springs(&mut self) -> [&mut Spring; 6] { [&mut self.drawer, &mut self.enter, &mut self.toast, &mut self.menu, &mut self.asking, &mut self.palette_m] }

    /// What Ctrl+K finds for `q`: the sections, the cases (the algorithms' puzzle's first), the guides that hold it.
    fn found(&self, q: &str) -> std::rc::Rc<Vec<Found>> {
        let (q, puzzle) = (q.trim(), self.ctx.store.settings.pref("algs.puzzle").unwrap_or("333"));
        self.searched.get(&self.ctx, (q.to_string(), puzzle.to_string()), || Self::search(q, puzzle))
    }

    fn search(q: &str, puzzle: &str) -> Vec<Found> {
        let low = q.to_lowercase();
        let mut out: Vec<Found> = vec![];
        let sections = shell::MAIN.iter().map(|&(s, g, n)| (s, g, n)).chain(shell::REST.iter().map(|&(s, g, n, _)| (s, g, n)));
        for (s, g, name) in sections {
            if low.is_empty() || qbix_core::t(name).to_lowercase().contains(&low) { out.push((g, qbix_core::t(name), qbix_core::t("Page"), vec![Message::Go(s)])) }
        }
        if low.is_empty() { return out }
        if ["wrapped", &qbix_core::t("Your year").to_lowercase(), &qbix_core::wrapped::year_told(qbix_core::date::today()).to_string()].iter().any(|n| n.contains(&low)) {
            out.push((icon::STAR, qbix_core::t("Your year"), qbix_core::t("Page"), vec![Message::Go(Section::Profile), Message::Profile(profile::Msg::Year(wrapped::Msg::Open))]));
        }
        let mut cases: Vec<&qbix_core::catalog::Case> = qbix_core::catalog::catalog().cases.iter().filter(|c| c.matches(q)).collect();
        cases.sort_by_key(|c| c.puzzle() != puzzle);
        for c in cases.into_iter().take(8) {
            let what = [qbix_core::t(&c.set_label), c.detail().map(qbix_core::i18n::said).unwrap_or_default()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
            out.push((icon::GRID, c.said(), what, vec![Message::OpenCase(c.id.clone())]));
        }
        for (id, name) in help::matching(q).into_iter().take(5) {
            out.push((icon::HELP, name, qbix_core::t("Guide"), vec![Message::Go(Section::Help), Message::Help(help::Msg::Query(q.to_string())), Message::Help(help::Msg::Open(id))]));
        }
        out
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        if let Message::At(at, m) = message { return qbix_core::clock::at(at, || self.update(*m)) }
        if let Message::Pick(m) = message {
            self.menu.to(0.0);
            self.moving = true;
            return self.update(*m);
        }
        // What deletes something is asked first, in a dialog.
        if let Some(said) = deletion(&message)
            && !std::mem::take(&mut self.confirmed)
        {
            self.said = said.map(qbix_core::t);
            self.ask = Some(Box::new(message));
            self.asking.to(1.0);
            self.moving = true;
            return Task::none();
        }
        if let Message::Confirm(yes) = message {
            self.asking.to(0.0);
            self.moving = true;
            let Some(m) = self.ask.take().filter(|_| yes) else { return Task::none() };
            self.confirmed = true;
            return self.update(*m);
        }
        // Any message may start a motion of a page's own: one frame finds out.
        if !matches!(message, Message::Frame(_)) { self.moving = true }
        let task = match message {
            Message::Pick(_) | Message::Confirm(_) | Message::At(..) => Task::none(),
            Message::SubMenu(open) => {
                // A menu closing keeps what it shows until it is gone.
                if open != shell::Menu::Closed { self.sub_menu = open }
                self.menu.to(if open == shell::Menu::Closed { 0.0 } else { 1.0 });
                Task::none()
            }
            Message::SystemTheme(dark) => {
                let mode = if dark { "dark" } else { "light" };
                if self.ctx.store.settings.pref("theme.system") != Some(mode) {
                    self.ctx.store.settings.set_pref("theme.system", mode);
                    self.ctx.changed();
                }
                theme::set_system_dark(dark);
                theme::apply_settings(&self.ctx.store.settings);
                Task::none()
            }
            Message::LetGo => {
                self.timer.let_go();
                self.training.let_go();
                self.challenges.let_go(&self.ctx);
                self.moving = true;
                Task::none()
            }
            Message::Go(s) => {
                if s == Section::Devices { self.radio = true }
                // What an earlier search found is not known any more.
                if s == Section::Settings && self.ctx.search != ctx::Search::Asking { self.ctx.search = ctx::Search::Idle }
                if s != self.section {
                    self.timer.leave();
                    // The sections in the navigation's order, along the bottom of the window.
                    let place = |x: Section| shell::MAIN.iter().map(|m| m.0).chain(shell::REST.iter().map(|r| r.0)).position(|y| y == x).unwrap_or(0) as f32;
                    self.way = (place(s) - place(self.section)).signum();
                    self.drawer_of = (self.drawer.value > 0.0).then_some(self.section);
                    self.section = s;
                    self.entered = true;
                    // The new page's drawer, when it was left open, slides in again.
                    if self.page_state().0 {
                        self.drawer.set(0.0);
                        self.drawer_of = None;
                    }
                    self.enter_section()
                } else {
                    Task::none()
                }
            }
            Message::Frame(at) => {
                let now = qbix_core::store::now_ms();
                // Back from out of sight: what is timed next is another session if that was long ago.
                if let Some(left) = self.left.take() && now.saturating_sub(left) >= qbix_core::store::AWAY { self.timer.afresh(&mut self.ctx) }
                // A computer's window closes without a word: the minute is known.
                if now.saturating_sub(self.used) >= 60_000 && !self.ctx.store.current.is_empty() { self.used(now) }
                let dt = self.last_frame.map_or(1.0 / 120.0, |l| (at - l).as_secs_f32());
                self.last_frame = Some(at);
                let mut moving = false;
                for s in self.springs() {
                    moving |= s.step(dt);
                }
                let (page_moving, task) = self.timer.step(dt, at, &mut self.ctx);
                moving |= page_moving | self.stand.step(dt);
                moving |= self.settings.step_motion(dt);
                moving |= self.profile.step_motion(dt);
                moving |= self.algs.step_motion(dt);
                // Out of its page nothing of a training goes on: its cases would come and be missed unseen.
                let (training_moving, training_task) = if self.section == Section::Training { self.training.step(dt, at, &mut self.ctx) } else { (false, Task::none()) };
                moving |= training_moving;
                let (challenges_moving, challenges_task) = self.challenges.step(dt, at, &mut self.ctx);
                let (match_moving, match_task) = self.challenges.tournaments.step(dt, at, &self.ctx);
                moving |= challenges_moving | match_moving;
                if self.intro < intro::END && !self.intro_still {
                    self.intro += dt.min(1.0 / 20.0);
                    if self.intro >= intro::REVEAL { self.enter.to(1.0) }
                    moving = true;
                }
                // Not seen while a solve runs, it is told after it.
                if self.timer.running() || self.training.running() || self.challenges.running() { self.toast_until = self.toast_until.map(|u| u + Duration::from_secs_f32(dt)) }
                if self.toast_until.is_some_and(|u| at >= u) {
                    self.toast_until = None;
                    self.toast.to(0.0);
                }
                self.moving = moving;
                Task::batch([task.map(Message::Timer), training_task.map(Message::Training), challenges_task.map(Message::Challenges), match_task.map(|m| Message::Challenges(challenges::Msg::Tournaments(m)))])
            }
            // A deletion's question takes the keys: Escape or back leaves it, Enter confirms it.
            Message::Key(keyboard::Event::KeyPressed { key, .. }) if self.ask.is_some() => match key {
                keyboard::Key::Named(keyboard::key::Named::Escape | keyboard::key::Named::BrowserBack) => self.update(Message::Confirm(false)),
                keyboard::Key::Named(keyboard::key::Named::Enter) => self.update(Message::Confirm(true)),
                _ => Task::none(),
            },
            Message::Key(_) if self.ask.is_some() => Task::none(),
            // So does a menu of the shell's.
            Message::Key(event) if self.menu.target > 0.5 => match event {
                keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape | keyboard::key::Named::BrowserBack), .. } => self.update(Message::SubMenu(shell::Menu::Closed)),
                _ => Task::none(),
            },
            // Ctrl+K opens the search over the whole app, and closes it; while it is open it takes the keys. A solve that
            // runs is stopped by it as by any key.
            Message::Key(keyboard::Event::KeyPressed { key: keyboard::Key::Character(c), modifiers, .. }) if c == "k" && modifiers.command && !self.timing() => self.update(Message::Palette(self.palette.is_none())),
            Message::Key(keyboard::Event::KeyPressed { key, .. }) if self.palette.is_some() => {
                use keyboard::key::Named as N;
                let n = self.found(self.palette.as_deref().unwrap_or("")).len();
                match key {
                    keyboard::Key::Named(N::Escape | N::BrowserBack) => self.update(Message::Palette(false)),
                    keyboard::Key::Named(N::ArrowDown) => {
                        self.palette_at = (self.palette_at + 1).min(n.saturating_sub(1));
                        Task::none()
                    }
                    keyboard::Key::Named(N::ArrowUp) => {
                        self.palette_at = self.palette_at.saturating_sub(1);
                        Task::none()
                    }
                    keyboard::Key::Named(N::Enter) => match self.found(self.palette.as_deref().unwrap_or("")).get(self.palette_at).cloned() {
                        Some((.., run)) => self.update(Message::Run(run)),
                        None => Task::none(),
                    },
                    _ => Task::none(),
                }
            }
            Message::Key(_) if self.palette.is_some() => Task::none(),
            Message::Palette(open) => {
                let _ = self.update(Message::LetGo);
                if open {
                    (self.palette, self.palette_at) = (Some(String::new()), 0);
                    self.palette_from = self.egui.as_ref().and_then(|e| e.memory(|m| m.focused()));
                } else if let Some(q) = self.palette.take() {
                    // It leaves as it was, and the keyboard goes back where it was.
                    self.sought = q;
                    if let Some(e) = &self.egui {
                        e.memory_mut(|m| match self.palette_from.take() { Some(id) => m.request_focus(id), None => m.surrender_focus(palette_field()) })
                    }
                }
                self.palette_m.to(open as u8 as f32);
                self.moving = true;
                Task::none()
            }
            Message::PaletteQuery(q) => {
                if self.palette.is_some() { (self.palette, self.palette_at) = (Some(q), 0) }
                Task::none()
            }
            // Already on its way out, a result is not opened a second time.
            Message::Run(_) if self.palette.is_none() => Task::none(),
            Message::Run(messages) => {
                self.palette_from = None;
                let mut tasks = vec![self.update(Message::Palette(false))];
                for m in messages { tasks.push(self.update(m)) }
                Task::batch(tasks)
            }
            Message::OpenCase(id) => {
                let task = self.update(Message::Go(Section::Algs));
                self.algs.show(&id, &self.ctx);
                task
            }
            // Android's back button does as the drawer's own arrow, or closes the drawer open, else what Escape closes.
            Message::Key(keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::BrowserBack), modifiers, repeat }) => {
                let leave = self.page(self.section).drawer.filter(|d| d.open).map(|d| d.back.unwrap_or(d.close));
                if let Some(leave) = leave {
                    self.update(leave)
                } else {
                    self.update(Message::Key(keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), modifiers, repeat }))
                }
            }
            // Behind an open drawer nothing begins nor changes: it has the keys that close it, and the one that brings a
            // solve back.
            Message::Key(keyboard::Event::KeyPressed { ref key, modifiers, .. }) if !self.timing() && !matches!(key, keyboard::Key::Named(keyboard::key::Named::Escape)) && !matches!(key, keyboard::Key::Character(c) if c == "s" || c == "z" && modifiers.command) && self.page_state().0 => Task::none(),
            Message::Key(event) => match self.section {
                Section::Timer => self.timer.key(event, &mut self.ctx).map(Message::Timer),
                Section::Training => self.training.key(event, &mut self.ctx).map(Message::Training),
                // The year told has the keys that go from a page to the next, and the one that leaves it.
                Section::Profile if self.profile.wrapped.is_open() => wrapped::Page::key(&event).map_or_else(Task::none, |m| self.update(Message::Profile(profile::Msg::Year(m)))),
                Section::Challenges if self.challenges.tournaments.play.is_some() => self.challenges.tournaments.key(&event, &mut self.ctx).map(|m| Message::Challenges(challenges::Msg::Tournaments(m))),
                Section::Challenges => self.challenges.key(event, &mut self.ctx).map(Message::Challenges),
                _ => {
                    if let keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), .. } = event
                    {
                        match self.section {
                            Section::Profile => self.profile.escape(),
                            Section::Algs => self.algs.escape(),
                            Section::Social => self.social.escape(&self.ctx),
                            Section::Settings => self.settings.escape(),
                            Section::Help => self.help.escape(),
                            _ => {}
                        }
                    }
                    Task::none()
                }
            },
            Message::Dropped(path) => self.settings.import_file(path, &self.ctx).map(Message::Settings),
            Message::Resized(size) => {
                self.ctx.width = size.x;
                self.ctx.height = size.y;
                self.ctx.phone = size.x < 720.0;
                kit::set_phone(self.ctx.phone);
                Task::none()
            }
            Message::Toast(ToastAction::UndoDelete) => {
                self.timer.undo(&mut self.ctx);
                self.toast_until = Some(qbix_core::clock::now());
                Task::none()
            }
            Message::ToastClose => {
                self.toast_until = Some(qbix_core::clock::now());
                Task::none()
            }
            Message::Settings(settings::Msg::Look) => {
                if self.ctx.update.is_some() || self.ctx.search == ctx::Search::Asking { return Task::none() }
                self.ctx.search = ctx::Search::Asking;
                self.ask_site(None, Duration::from_millis(700))
            }
            Message::Latest(offered) => {
                let asked = std::mem::take(&mut self.ctx.search) == ctx::Search::Asking;
                let answered = offered.run.or(offered.installed).is_some();
                let Offered { run, installed } = offered.over(system::build());
                // One that this app's host runs comes by itself, and is offered once it is here: a press, and it is in this
                // one's place. Left alone, it is there the next time.
                if let Some(build) = run && system::downloaded(build).is_none_or(|here| here < 100) {
                    let server = self.ctx.store.settings.server.clone();
                    // Asked for, it is told how far it is.
                    if asked { (self.coming, self.ctx.update) = (run, Some(ctx::Update { build, here: Some(0) })) }
                    return Task::perform(ctx::spawn(move || system::come(&server, build)), move |here| Message::Came(if here { run } else { installed }));
                }
                let Some(build) = run.or(installed) else {
                    if asked { self.ctx.search = if answered { ctx::Search::Newest } else { ctx::Search::Lost } }
                    return Task::none()
                };
                self.offer(build, asked);
                // The app was left while it came: it is followed again.
                if self.ctx.update.is_some_and(|u| u.coming().is_some()) { self.install() } else { Task::none() }
            }
            Message::Came(build) => {
                let asked = self.coming.take().is_some();
                if let Some(build) = build { self.offer(build, asked) } else if asked { (self.ctx.update, self.ctx.search) = (None, ctx::Search::Failed) }
                Task::none()
            }
            Message::Unsaved(e) => {
                self.ctx.toast(format!("{}: {e}", qbix_core::t("This change could not be saved")));
                Task::none()
            }
            Message::Toast(ToastAction::Update) | Message::Settings(settings::Msg::Update) => {
                // One download at a time.
                if self.ctx.update.is_some_and(|u| u.coming().is_some()) { Task::none() } else { self.install() }
            }
            Message::Fetched(here) => {
                if let Some(u) = &mut self.ctx.update { u.here = Some(here) }
                Task::none()
            }
            Message::Installed(ok) => {
                // The installer may be left without installing: the file is kept, and offered again.
                if let Some(u) = self.ctx.update { self.offer(u.build, false) }
                if !ok { if system::stuck() { self.ctx.toast(qbix_core::t(REOPEN)) } else { self.ctx.toast_with(qbix_core::t("The update could not be installed"), ToastAction::Update) } }
                Task::none()
            }
            Message::Timer(m) => self.timer.update(m, &mut self.ctx).map(Message::Timer),
            // A solve's quick actions in the statistics are the timer's, with its undo.
            Message::Profile(profile::Msg::Penalty(id, p)) => self.update(Message::Timer(timer::Msg::Penalty(id, p))),
            Message::Profile(profile::Msg::Delete(id)) => self.update(Message::Timer(timer::Msg::Delete(id))),
            Message::Profile(m) => self.profile.update(m, &mut self.ctx).map(Message::Profile),
            Message::Challenges(m) => self.challenges.update(m, &mut self.ctx).map(Message::Challenges),
            Message::Algs(algs::Msg::Train(ids)) => {
                self.training.leave(&mut self.ctx);
                self.ctx.store.settings.set_pref("training.kind", "cases");
                // A case found by the search may be of another puzzle than the one shown.
                if let Some(c) = ids.first().and_then(|id| qbix_core::catalog::catalog().case(id)) { self.ctx.store.settings.set_pref("algs.puzzle", c.puzzle()) }
                // A set sent before any of its cases is learned is trained whole.
                if ids.iter().any(|id| !self.ctx.store.is_learned(id)) { self.ctx.store.settings.set_pref("training.pick", "all") }
                let task = self.training.update(training::Msg::Pool(ids), &mut self.ctx).map(Message::Training);
                Task::batch([task, self.update(Message::Go(Section::Training))])
            }
            Message::Algs(algs::Msg::TrainSteps(kind)) => {
                self.training.leave(&mut self.ctx);
                self.ctx.store.settings.set_pref("training.steps", kind);
                self.ctx.store.settings.set_pref("training.kind", "steps");
                self.update(Message::Go(Section::Training))
            }
            Message::Algs(m) => self.algs.update(m, &mut self.ctx).map(Message::Algs),
            Message::Social(social::Msg::Play(id)) => {
                self.ctx.store.settings.set_pref("challenges.tab", "tournaments");
                self.challenges.tournaments.play = Some(tournaments::Play::new(id, &self.ctx));
                self.update(Message::Go(Section::Challenges))
            }
            Message::Social(m) => self.social.update(m, &mut self.ctx).map(Message::Social),
            Message::Training(m) => self.training.update(m, &mut self.ctx).map(Message::Training),
            Message::Help(m) => self.help.update(m, &mut self.ctx).map(Message::Help),
            Message::Devices(m) => {
                // A radio that was off, or not there, is looked for again.
                if matches!(m, devices::Msg::Scan) && self.ctx.ble.is_none() { (self.radio, self.radio_started) = (true, false) }
                self.devices.update(m, &mut self.ctx).map(Message::Devices)
            }
            Message::Settings(m) => self.settings.update(m, &mut self.ctx).map(Message::Settings),
            Message::Ble(BleIn::Started(h)) => {
                if self.ctx.smart.scanning { h.send(ble::Command::Scan) }
                self.ctx.ble = Some(h);
                Task::none()
            }
            Message::Ble(BleIn::Report(r)) => self.smart(r),
            Message::Live(LiveIn::Connected(sender)) => {
                self.ctx.live = Some(sender);
                Task::none()
            }
            Message::Live(LiveIn::Event(qbix_core::live::Event::Ready(v))) => {
                self.ctx.online = true;
                self.news = v["cursor"].as_i64().unwrap_or(0);
                // Nothing came since: it is up to date.
                if self.ctx.store.signed_in() && self.news <= self.ctx.store.cursor && !self.syncing && !self.pull_due && matches!(self.ctx.sync, SyncState::Syncing | SyncState::Offline) { self.ctx.sync = SyncState::Synced }
                self.challenges.tournaments.connection(true, &self.ctx);
                if self.section == Section::Challenges { self.challenges.watch(&self.ctx) }
                // The pages that follow what it says read again after a fall.
                let page = if std::mem::take(&mut self.fell) && matches!(self.section, Section::Challenges | Section::Social) { self.enter_section() } else { Task::none() };
                Task::batch([page, self.ask_build(v["build"].as_u64())])
            }
            Message::Live(LiveIn::Event(qbix_core::live::Event::Closed)) => {
                let up = std::mem::take(&mut self.ctx.online);
                self.fell |= up;
                // The first beat will not wait for a socket that does not open.
                self.pull_due |= self.ctx.sync == SyncState::Syncing && !self.syncing;
                let duel = if up { self.challenges.down(&mut self.ctx).map(Message::Challenges) } else { Task::none() };
                Task::batch([duel, self.ask_build(None)])
            }
            Message::Live(LiveIn::Event(qbix_core::live::Event::Message(v))) => match v["channel"].as_str().unwrap_or("") {
                "duel" => self.challenges.live(&v, &mut self.ctx).map(Message::Challenges),
                "match" => self.challenges.tournaments.live(&v, &self.ctx).map(|m| Message::Challenges(challenges::Msg::Tournaments(m))),
                // Read again as one comes back to the page.
                "social" if self.section == Section::Social => self.social.live(&v, &self.ctx).map(Message::Social),
                "social" if self.section == Section::Challenges => self.challenges.social(&v, &self.ctx).map(Message::Challenges),
                "sync" => {
                    self.news = v["cursor"].as_i64().unwrap_or(i64::MAX);
                    Task::none()
                }
                _ => Task::none(),
            },
            Message::SyncTick => {
                self.pull_due |= !self.ctx.online || self.ctx.sync != SyncState::Synced;
                Task::none()
            }
            Message::Synced(session, ids, result) => {
                self.syncing = false;
                match result {
                    // Signed out meanwhile, or another account signed in: nothing of it is about the rows here.
                    _ if session.is_none() || session != self.ctx.store.token => {}
                    Ok(answer) => {
                        if let Some(r) = answer.pushed {
                            sync::pushed(&mut self.ctx.store, r);
                            self.single = self.single.saturating_sub(1);
                        }
                        if let Some(page) = answer.page {
                            (self.pull_due, self.behind) = (page.more, page.more);
                            sync::merge(&mut self.ctx.store, page);
                            self.ctx.sync = SyncState::Synced;
                            if let Some(live) = &self.ctx.live { live.holds(self.ctx.store.cursor) }
                        } else {
                            // An older server says what changed only when asked.
                            self.pull_due = true;
                        }
                        self.ctx.changed();
                    }
                    Err(e) => self.sync_failed(&ids, e),
                }
                Task::none()
            }
        };
        self.after();
        Task::batch([task, self.sync(), self.ask_again()])
    }

    /// What the radio said: the smart cube's state follows it.
    fn smart(&mut self, r: ble::Report) -> Task<Message> {
        use qbix_core::smart::Event;
        let sm = &mut self.ctx.smart;
        sm.revision += 1;
        match r {
            ble::Report::Unavailable(e) => {
                (sm.error, sm.scanning) = (Some(e), false);
                self.ctx.ble = None;
            }
            ble::Report::Found { id, name } => {
                if !sm.found.iter().any(|f| f.0 == id) { sm.found.push((id, name)) }
            }
            ble::Report::Connecting(name) => {
                // The identifier asked for stays while it is tried.
                if sm.need_mac.as_ref().is_some_and(|n| n.0 != name) { sm.need_mac = None }
                sm.connecting = Some(name);
                sm.error = None;
            }
            ble::Report::NeedMac { name, guess } => {
                if sm.need_mac.is_some() { sm.error = Some(qbix_core::t("The cube did not answer")) }
                sm.connecting = None;
                // The identifier offered stays offered after a try that failed.
                sm.need_mac = Some((name, guess.or(sm.need_mac.take().and_then(|n| n.1))));
            }
            ble::Report::Connected { name, .. } => {
                sm.connecting = None;
                sm.need_mac = None;
                sm.scanning = false;
                sm.turns.clear();
                self.ctx.toast(qbix_core::tf("{0} connected", &[&name]));
                self.ctx.store.settings.smart_cube = Some(name.clone());
                self.ctx.smart.name = Some(name);
            }
            ble::Report::Cube(Event::Facelets(f)) => sm.cube = Some(qbix_core::smart::cube_of(&f)),
            ble::Report::Cube(Event::Move { turn, at }) => {
                if let Some(c) = &mut sm.cube { c.apply(&turn); }
                sm.turns.push((turn.clone(), at));
                if self.section == Section::Timer { return self.timer.smart_turn(&turn, at, &mut self.ctx).map(Message::Timer) }
            }
            ble::Report::Cube(Event::Battery(b)) => sm.battery = Some(b),
            // Its gyroscope serves nothing yet: the radio keeps it.
            ble::Report::Cube(Event::Orientation(_)) => {}
            ble::Report::Disconnected(e) => {
                let was = sm.name.take();
                sm.cube = None;
                sm.connecting = None;
                sm.error = e.clone();
                if let Some(name) = was { self.ctx.toast(e.unwrap_or_else(|| qbix_core::tf("{0} disconnected", &[&name]))) }
            }
        }
        Task::none()
    }

    fn sync_failed(&mut self, ids: &[String], e: ApiError) {
        if e.expired() {
            self.ctx.sync = SyncState::SignIn;
        } else if e.refused() {
            if ids.len() > 1 {
                self.single = ids.len();
            } else {
                sync::refused(&mut self.ctx.store, ids, e.message());
                self.single = self.single.saturating_sub(1);
            }
            // The rest of the batch does not wait for the next beat.
            self.pull_due |= self.single > 0;
            self.ctx.sync = SyncState::Error(e.message());
            self.ctx.changed();
        } else {
            self.ctx.sync = SyncState::Offline;
        }
    }

    /// What is chosen to train is the account's too (choices.rs): told once it has settled, a slider moved being many
    /// choices; taken only while nothing is trained here, which it would change under the one who trains.
    fn agree(&mut self) {
        let store = &self.ctx.store;
        let now = (store.settings.version(), store.journey.version());
        let current = store.signed_in() && self.ctx.sync == SyncState::Synced && !self.syncing && !self.behind && !self.pull_due && self.news <= store.cursor;
        if now == self.agreed || !current || !self.training.settled(&self.ctx) {
            self.agree_at = None;
            return;
        }
        let at = qbix_core::clock::now();
        match self.agree_at {
            Some((seen, due)) if seen == now && at >= due => {}
            Some((seen, _)) if seen == now => return,
            _ => {
                self.agree_at = Some((now, at + SETTLES));
                return;
            }
        }
        self.agree_at = None;
        if qbix_core::choices::agree(&mut self.ctx.store) { self.ctx.changed() }
        self.agreed = (self.ctx.store.settings.version(), self.ctx.store.journey.version());
    }

    /// Starts the next synchronisation step, if one is due and none runs.
    fn sync(&mut self) -> Task<Message> {
        self.agree();
        if std::mem::take(&mut self.ctx.pull) {
            (self.pull_due, self.behind, self.single) = (true, true, 0);
            self.ctx.sync = SyncState::Synced;
        }
        if self.syncing || !self.ctx.store.signed_in() || self.ctx.sync == SyncState::SignIn { return Task::none() }
        let due = self.pull_due || self.news > self.ctx.store.cursor;
        if matches!(self.ctx.sync, SyncState::Offline | SyncState::Error(_)) && !due { return Task::none() }
        let push = if self.behind { None } else { sync::next_push(&mut self.ctx.store, self.single > 0) };
        if push.is_none() && !due { return Task::none() }
        // Whatever goes up, the changes come down with its answer; what is refused leaves them due. News from now on ask
        // for them again.
        (self.pull_due, self.news) = (due && push.is_some(), 0);
        self.syncing = true;
        self.ctx.sync = SyncState::Syncing;
        // That they may be on the server from now on is kept too.
        if push.is_some() { self.ctx.changed() }
        let (api, cursor) = (self.ctx.api(), self.ctx.store.cursor);
        let (session, ids) = (api.token.clone(), push.as_ref().map(|p| p.ids.clone()).unwrap_or_default());
        Task::perform(ctx::spawn(move || sync::exchange(&api, cursor, push.as_ref())), move |r| Message::Synced(session, ids, r))
    }

    /// Asks the site whether it offers a newer build, once; `installed` is the one to install, when the socket said it.
    fn ask_build(&mut self, installed: Option<u64>) -> Task<Message> {
        if !std::mem::take(&mut self.build_due) || self.ctx.update.is_some() { return Task::none() }
        self.build_next = Some(qbix_core::clock::now() + ASK_AGAIN);
        self.ask_site(installed, Duration::ZERO)
    }

    /// Asks it again, now and then, for an app that is left open for days.
    fn ask_again(&mut self) -> Task<Message> {
        if self.build_next.is_none_or(|at| qbix_core::clock::now() < at) { return Task::none() }
        (self.build_next, self.build_due) = (None, true);
        self.ask_build(None)
    }

    /// Asks the site which builds it offers. An answer takes `least` to come: one asked for is seen being looked for.
    fn ask_site(&self, installed: Option<u64>, least: Duration) -> Task<Message> {
        let (server, quiet) = (self.ctx.store.settings.server.clone(), system::quiet());
        Task::perform(ctx::spawn(move || {
            let begun = Instant::now();
            let offered = if qbix_core::api::SYSTEM.is_some() && system::build() > 0 {
                // The desktop's program, which takes this one's place; the page to download it from where it cannot.
                let program = qbix_core::api::program_build(&server);
                Offered { run: program.filter(|_| quiet), installed: program.filter(|_| !quiet) }
            } else {
                Offered {
                    run: if quiet { qbix_core::api::run_build(&server, frame::VERSION) } else { None },
                    installed: installed.or_else(|| qbix_core::api::latest_build(&server)),
                }
            };
            std::thread::sleep(least.saturating_sub(begun.elapsed()));
            offered
        }), Message::Latest)
    }

    /// How far the build asked for from the settings is, while it comes by itself.
    fn follow(&mut self, ui: &Ui) {
        let Some(build) = self.coming else { return };
        if let (Some(u), Some(here)) = (&mut self.ctx.update, system::downloaded(build).filter(|h| *h < 100)) { u.here = Some(here) }
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }

    /// Says that a newer build is served, and how much of it is here: where it was asked for, or wherever one is.
    fn offer(&mut self, build: u64, asked: bool) {
        let update = ctx::Update { build, here: system::downloaded(build) };
        self.ctx.update = Some(update);
        if asked && self.section == Section::Settings { return }
        self.ctx.toast_with(qbix_core::t(update.told()), ToastAction::Update);
    }

    /// Downloads the build offered if it is not here, and shows it to the system's installer.
    fn install(&mut self) -> Task<Message> {
        let Some(u) = &mut self.ctx.update else { return Task::none() };
        let build = u.build;
        if u.here != Some(100) {
            u.here = u.here.or(Some(0));
            self.ctx.toast_with(qbix_core::t("Downloading the update…"), ToastAction::Update);
        }
        let (server, tx, egui) = (self.ctx.store.settings.server.clone(), self.tx.clone(), self.egui.clone());
        let told = move |here| {
            let _ = tx.send(Message::Fetched(here));
            if let Some(e) = &egui { e.request_repaint() }
        };
        Task::perform(ctx::spawn(move || system::install(&server, build, told)), Message::Installed)
    }

    /// Whether the page's drawer is open, which of the section's pages is shown (`place`).
    fn page_state(&self) -> (bool, (bool, i32, usize)) {
        let v = self.page(self.section);
        let tab = v.tabs.iter().position(|t| t.2).unwrap_or(v.page);
        (v.drawer.is_some_and(|d| d.open), (v.solo, v.depth, tab))
    }

    /// After every message: the shell's springs follow the page, the toast shows what the page said.
    fn after(&mut self) {
        match self.section {
            Section::Profile => self.profile.let_go(&self.ctx),
            Section::Training => self.training.refresh_stats(&self.ctx),
            _ => {}
        }
        let (open, place) = self.page_state();
        let was = std::mem::replace(&mut self.place, place);
        // Another section comes in from its side, as another page of the same one does; a training that takes the whole
        // window rises over it, and goes back down.
        use turn::Reach;
        let side = |on: bool| Vec2::new(if on { 1.0 } else { -1.0 }, 0.0);
        let change = if self.entered {
            Some((if was.0 || place.0 { Reach::Window } else { Reach::Page }, Vec2::new(self.way, 0.0)))
        } else if place.0 != was.0 {
            Some((Reach::Window, Vec2::new(0.0, if place.0 { 1.0 } else { -1.0 })))
        } else if place.1 != was.1 {
            Some((if place.0 { Reach::Window } else { Reach::Page }, side(place.1 > was.1)))
        } else {
            (place.2 != was.2).then(|| (Reach::Body, side(place.2 > was.2)))
        };
        if let Some((reach, way)) = change.filter(|c| c.1 != Vec2::ZERO) {
            self.turn.leave(reach, way);
            // A dock that changes its height for the next page's takes a little longer: it is what is looked at.
            self.enter = if self.ctx.phone && reach < Reach::Window { Spring::with(0.0, 140.0, 0.95) } else { Spring::smooth(0.0) };
            // Under a finger, it goes as that does.
            let swiped = self.swipe.filter(|s| s.to == self.section);
            self.turn.held(swiped.is_some());
            if swiped.is_none_or(|s| !s.held) { self.enter.to(1.0) }
            // Chosen from a phone's menu, the dock grown over the page: it goes with the page left.
            if self.ctx.phone { self.menu.set(0.0) }
        }
        self.entered = false;
        if open && self.drawer.value == 0.0 {
            // A case that grows into its sheet is looked at on its way.
            let grows = self.ctx.phone && self.page(self.section).drawer.is_some_and(|d| d.from.is_some());
            self.drawer = if grows { Spring::with(0.0, 150.0, 0.92) } else { Spring::dialog(0.0) };
        }
        self.drawer.to(if open { 1.0 } else { 0.0 });
        if let Some(t) = self.ctx.toast.take() {
            // A download is told until it ends, or its cross is pressed.
            let lasts = t.1 == Some(ToastAction::Update) && self.ctx.update.is_some_and(|u| u.coming().is_some());
            self.toast_until = (!lasts).then(|| qbix_core::clock::now() + Duration::from_secs(5));
            self.toast_text = Some(t);
            self.toast.to(1.0);
        }
        let shell_moving = [&self.drawer, &self.enter, &self.toast, &self.menu].iter().any(|s| !s.settled());
        self.moving |= shell_moving || self.stand.restless() || self.timer.busy() || self.training.busy() || self.challenges.busy() || self.challenges.tournaments.busy();
        if !self.moving && self.beat().is_none() { self.last_frame = None }
    }

    fn page(&self, section: Section) -> page::View<'_, Message> {
        match section {
            Section::Timer => self.timer.view(&self.ctx).map(Message::Timer),
            Section::Settings => self.settings.view(&self.ctx).map(Message::Settings),
            Section::Help => self.help.view(&self.ctx).map(Message::Help),
            Section::Algs => self.algs.view(&self.ctx).map(Message::Algs),
            Section::Social => self.social.view(&self.ctx).map(Message::Social),
            Section::Training => self.training.view(&self.ctx).map(Message::Training),
            Section::Challenges => self.challenges.view(&self.ctx).map(Message::Challenges),
            Section::Profile => {
                let mut view = self.profile.view(&self.ctx).map(Message::Profile);
                // A solve of the statistics opens as the timer shows it: its verdict, its comment, deleting it.
                if let Some(s) = self.profile.solve.filter(|_| self.profile.open || self.drawer.value > 0.0).and_then(|id| self.timer.open_solve(&self.ctx, id)) {
                    let id = s.id;
                    let body = page::map_piece(page::piece(move |ui: &mut Ui, out: &mut Vec<timer::Msg>| self.timer.solve_view(ui, id, &self.ctx, out)), Message::Timer);
                    view.drawer = Some(page::Drawer { wide: false, open: self.profile.open, key: format!("solve:{id}"), title: timer::fmt_solve_of(s), sub: Some(qbix_core::date::with_time(s.at())), back: self.profile.list.map(|l| Message::Profile(profile::Msg::List(l))), from: None, close: Message::Profile(profile::Msg::Drawer(false)), body });
                }
                view
            }
            Section::Devices => self.devices.view(&self.ctx).map(Message::Devices),
        }
    }

    fn draw(&self, ui: &mut Ui, out: &mut Vec<Message>) {
        let mut view = self.page(self.section);
        // The drawer of the section just left goes away, where the page was changed from it.
        if let Some(left) = self.drawer_of.filter(|_| self.drawer.value > 0.0 && !view.drawer.as_ref().is_some_and(|d| d.open)) {
            view.drawer = self.page(left).drawer.map(|d| page::Drawer { open: false, ..d });
        }
        // Ctrl+K's search, over the page and what it shows over itself.
        if self.palette_m.value > 0.002 {
            let (m, under) = (self.palette_m.value, view.overlay.take());
            let (open, query) = (self.palette.is_some(), self.palette.as_ref().unwrap_or(&self.sought).clone());
            let found = self.found(&query);
            let at = self.palette_at;
            let top = ui.max_rect().top() + ui.max_rect().height() * 0.14;
            // The field stays where it is: what is found scrolls under it.
            let list = shell::dialog_room(ui.max_rect(), Some(top)) - 60.0;
            view.overlay = Some(page::piece(move |ui: &mut Ui, out: &mut Vec<Message>| {
                if let Some(under) = under { under(ui, out) }
                shell::dialog_at(
                    ui,
                    m,
                    Message::Palette(false),
                    600.0,
                    Some(top),
                    out,
                    |ui, out| {
                        ui.spacing_mut().item_spacing.y = 12.0;
                        let mut q = query.clone();
                        let r = egui::Frame::new().fill(theme::sunken().into()).corner_radius(24).stroke(egui::Stroke::new(1.5, theme::acc())).inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                kit::icon_label(ui, icon::SEARCH, 17.0, theme::ink3());
                                ui.add(egui::TextEdit::singleline(&mut q).id(palette_field()).hint_text(kit::rich(qbix_core::t("Search the app: a case, a page, a guide…"), 16.0, 400, theme::ink3())).font(egui::FontId::new(16.0, theme::text(400))).text_color(theme::ink().into()).frame(egui::Frame::NONE).desired_width(f32::INFINITY))
                            }).inner
                        }).inner;
                        // At once: what is typed as it opens is looked for too.
                        if open && !r.has_focus() { r.request_focus() }
                        if r.changed() { out.push(Message::PaletteQuery(q)) }
                        if found.is_empty() {
                            kit::small(ui, qbix_core::t("Nothing found"));
                            return;
                        }
                        let tall = (found.len() as f32 * 44.0 - 2.0).min(list);
                        ui.allocate_ui(egui::vec2(ui.available_width(), tall), |ui| kit::scroll(ui, "palette-found", |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for (i, (g, name, what, run)) in found.iter().cloned().enumerate() {
                                let on = i == at;
                                let bits = vec![press::Bit::Icon(g, 16.0, if on { theme::acc_ink() } else { theme::ink3() }), press::Bit::Text(name, 15.0, 600, theme::ink()), press::Bit::Fill, press::Bit::Text(what, 13.0, 400, theme::ink3())];
                                let row = press::press(press::Look::Tab { on }, bits).width(press::W::Fill).height(42.0).padding(12.0, 0.0).spacing(12.0).id(("palette", i)).show(ui);
                                // Brought in sight as it is chosen: asked at every frame, it would keep the window drawing.
                                if on && ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or_insert_with(egui::Id::unique("palette-at"), || 0), at) != at) { row.scroll_to_me(None) }
                                if row.clicked() { out.push(Message::Run(run)) }
                            }
                        }));
                    },
                    |ui, _| {
                        kit::small(ui, qbix_core::t("Arrows to move · Enter to open · Esc to close"));
                    },
                );
            }));
        }
        // A deletion's question over the page, and over what it shows over itself.
        if self.asking.value > 0.002 {
            let (m, said, under, phone) = (self.asking.value, self.said.clone(), view.overlay.take(), self.ctx.phone);
            view.overlay = Some(page::piece(move |ui: &mut Ui, out: &mut Vec<Message>| {
                if let Some(under) = under { under(ui, out) }
                let [question, detail, action] = said;
                shell::confirm(ui, phone, m, question, detail, action, Message::Confirm(true), Message::Confirm(false), out);
            }));
        }
        let pending = self.ctx.store.outbox.len();
        let frame = shell::Frame {
            section: self.section,
            swiped: self.swipe.filter(|s| s.to == self.section).map(|s| s.from),
            view,
            turn: &self.turn,
            motion: shell::Motion { drawer: self.drawer.value, enter: self.enter.value, toast: self.toast.value, menu: self.menu.value, menu_open: self.menu.target > 0.5 },
            phone: self.ctx.phone,
            stand: &self.stand,
            toast: self.toast_text.clone().map(|(text, action)| shell::Told {
                text,
                share: self.ctx.update.filter(|_| action == Some(ToastAction::Update)).and_then(|u| u.coming()),
                action: action.map(|a| (qbix_core::t(match (a, self.ctx.update) { (ToastAction::UndoDelete, _) => "Undo", (_, Some(u)) => u.action(), _ => "Update" }), Message::Toast(a))),
            }),
            toast_close: Message::ToastClose,
            go: Message::Go,
            sync: shell::sync_badge(&self.ctx.sync, pending),
            menu: if self.menu.value > 0.002 { self.sub_menu } else { shell::Menu::Closed },
            me: if self.who() {
                let c = &self.ctx.store.settings.context;
                let record = self.ctx.store.tally_in(c).best().map(|b| (c.label(), qbix_core::time::fmt_time(Some(b))));
                shell::Me { name: self.ctx.username(), level: self.profile.level(), record, cube: self.ctx.smart.name.clone().filter(|_| self.ctx.smart.cube.is_some()) }
            } else { shell::Me::default() },
            signed_in: self.ctx.store.signed_in(),
            on_menu: Message::SubMenu,
            pick: |m| Message::Pick(Box::new(m)),
        };
        shell::frame(ui, frame, out);
        // While a solve runs the whole window is the pad: a press stops it wherever it lands, on a faded button too.
        let (pressed, released) = ui.input(|i| (i.pointer.any_pressed(), i.pointer.any_released()));
        if self.section == Section::Timer && self.timer.running() {
            out.retain(|m| !matches!(m, Message::Timer(timer::Msg::Press | timer::Msg::Release)));
            if pressed { out.push(Message::Timer(timer::Msg::Press)) }
            if released { out.push(Message::Timer(timer::Msg::Release)) }
        }
        if self.section == Section::Training && self.training.running() {
            out.retain(|m| !matches!(m, Message::Training(training::Msg::Press | training::Msg::Release)));
            if pressed { out.push(Message::Training(training::Msg::Press)) }
            if released { out.push(Message::Training(training::Msg::Release)) }
        }
        // The intro over it all: nothing under it takes a press until it opens.
        if self.intro < intro::END {
            if self.intro < intro::REVEAL { out.clear() }
            intro::paint(ui.ctx(), self.intro, self.ctx.phone);
        }
    }
}

impl Message {
    /// Whether it is a timer's pad pressed: what else a pointer does is done as it is let go.
    fn presses(&self) -> bool {
        use challenges::Msg::Tournaments;
        matches!(self, Message::Timer(timer::Msg::Press) | Message::Training(training::Msg::Press) | Message::Challenges(challenges::Msg::Press | Tournaments(tournaments::Msg::Press)))
    }

    /// Whether it is one let go of: the time held for starts there.
    fn releases(&self) -> bool {
        use challenges::Msg::Tournaments;
        matches!(self, Message::Timer(timer::Msg::Release) | Message::Training(training::Msg::Release) | Message::Challenges(challenges::Msg::Release | Tournaments(tournaments::Msg::Release)))
    }
}

fn palette_field() -> egui::Id { egui::Id::unique("palette-field") }

/// The question a message that deletes something asks first, if it does.
fn deletion(m: &Message) -> Option<[&'static str; 3]> {
    Some(match m {
        Message::Timer(timer::Msg::Delete(_)) => ["Delete this solve?", "It leaves its session and your statistics, on every device.", "Delete"],
        Message::Timer(timer::Msg::DeleteSession(_)) => ["Delete this session and its solves?", "Its solves leave your statistics, on every device.", "Delete"],
        Message::Training(training::Msg::Delete | training::Msg::AvgDelete) => ["Delete the last try?", "It leaves the training's figures.", "Delete"],
        Message::Training(training::Msg::ModuleDelete(_)) => ["Delete this module?", "What you trained with it stays in your figures.", "Delete"],
        Message::Social(social::Msg::Unfriend(_)) => ["Remove this friend?", "You will no longer see each other's times. You can ask again later.", "Remove"],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};

    /// The app on a store of its own, which knows no server, drawn in a window that is not there.
    struct Window {
        app: App,
        egui: egui::Context,
        size: Vec2,
        scale: f32,
    }

    impl Window {
        fn new(section: Section, size: Vec2) -> Self {
            // The app takes the store being read: one test at a time gives it its own.
            static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            let mut store = Store::memory();
            (store.settings.server, store.settings.hold_ms, store.cursor) = ("http://127.0.0.1:9".into(), 0, 1);
            *BEGUN.lock().unwrap() = Some(std::thread::spawn(move || store));
            let mut app = App::new();
            drop(one);
            // Its first second is over.
            (app.intro, app.intro_still) = (intro::END, true);
            let mut w = Self { app, egui: egui::Context::default(), size, scale: 1.0 };
            w.frame([]);
            let _ = w.app.update(Message::Go(section));
            w.frame([]);
            w
        }

        fn frame(&mut self, events: impl IntoIterator<Item = Event>) {
            let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), events: events.into_iter().collect(), ..Default::default() };
            raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.scale);
            // What moves needs its time to: a frame's.
            std::thread::sleep(Duration::from_millis(10));
            let app = &mut self.app;
            self.egui.run_ui(raw, |ui| app.ui(ui)).textures_delta.clear();
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            for pressed in [true, false] { self.frame([Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]) }
        }

        fn press(&mut self, key: Key) { self.key(key, Modifiers::NONE) }

        /// Whether a time counts on the page shown.
        fn running(&self) -> bool {
            match self.app.section {
                Section::Timer => self.app.timer.running(),
                Section::Training => self.app.training.running(),
                _ => self.app.challenges.running(),
            }
        }

        fn click(&mut self, pressed: bool) {
            let pos = pos2(self.size.x / 2.0, self.size.y * 0.5);
            self.frame([Event::PointerMoved(pos), Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }])
        }

        /// A finger, which the window tells as a mouse too.
        fn touch(&mut self, pressed: bool) { self.touch_at(pos2(self.size.x / 2.0, self.size.y * 0.5), pressed) }

        fn touch_at(&mut self, pos: Pos2, pressed: bool) {
            let phase = if pressed { egui::TouchPhase::Start } else { egui::TouchPhase::End };
            self.frame([Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase, pos, force: None }, Event::PointerMoved(pos), Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }])
        }
    }

    const WIDE: Vec2 = vec2(1100.0, 700.0);

    #[test]
    fn any_key_stops_a_solve() {
        let mut w = Window::new(Section::Timer, WIDE);
        for (key, modifiers) in [(Key::Space, Modifiers::NONE), (Key::K, Modifiers::COMMAND), (Key::Tab, Modifiers::NONE), (Key::Enter, Modifiers::NONE), (Key::Space, Modifiers::NONE)] {
            w.press(Key::Space);
            assert!(w.app.timer.running(), "before {key:?}");
            // The timer hears no key in a solve's first moments.
            std::thread::sleep(Duration::from_millis(400));
            w.key(key, modifiers);
            assert!(!w.app.timer.running() && w.app.palette.is_none() && w.egui.memory(|m| m.focused()).is_none(), "after {key:?}");
        }
    }

    /// The timer, its inspection, the day's challenge and a training, each on its page: a mouse starts none of them, nor
    /// lets go of a key held, nor stops what runs; a finger and a key do.
    #[test]
    fn a_mouse_never_starts_nor_stops_a_time() {
        let space = |pressed| Event::Key { key: Key::Space, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        for (section, inspection) in [(Section::Timer, false), (Section::Timer, true), (Section::Challenges, false), (Section::Training, false)] {
            let mut w = Window::new(section, WIDE);
            w.app.ctx.store.settings.inspection = inspection;
            if section == Section::Challenges { w.app.ctx.store.settings.set_pref("challenges.tab", "daily") }
            if section == Section::Training { let _ = w.app.update(Message::Training(training::Msg::Start(Some("ready:pll-sprint".into())))); }
            // Its scramble comes from a thread.
            for _ in 0..60 { w.frame([]) }
            for _ in 0..3 { for pressed in [true, false] { w.click(pressed); assert!(!w.app.timing(), "{inspection}: a click, down {pressed}") } }
            // The same place hears a finger.
            w.touch(true);
            assert!(w.app.timing(), "a finger, on page {}", section as usize);
            if inspection { continue }
            w.frame([Event::PointerGone]);
            for _ in 0..3 { w.frame([]) }
            assert!(!w.app.timing());
            w.touch(false);
            w.frame([space(true)]);
            assert!(w.app.timing() && !w.running(), "a key held, on page {}", section as usize);
            for pressed in [true, false] { w.click(pressed); assert!(!w.running(), "a click let go of the key") }
            // Long enough for a page that waits for it.
            std::thread::sleep(Duration::from_millis(400));
            w.frame([space(false)]);
            assert!(w.running(), "the key starts it");
            std::thread::sleep(Duration::from_millis(400));
            for _ in 0..2 { for pressed in [true, false] { w.click(pressed); assert!(w.running(), "a click, down {pressed}, stopped it") } }
            w.press(Key::Enter);
            assert!(!w.app.timing(), "a key stops it");
            if section == Section::Training { continue }
            w.touch(true);
            std::thread::sleep(Duration::from_millis(400));
            w.touch(false);
            assert!(w.running(), "a finger starts it");
            std::thread::sleep(Duration::from_millis(400));
            w.touch(true);
            assert!(!w.running(), "a finger stops it");
        }
    }

    /// A recognition is pressed anywhere: its sides, its corners, the line of its buttons, which keep their own presses.
    #[test]
    fn a_recognition_is_pressed_anywhere() {
        for size in [vec2(392.0, 844.0), vec2(844.0, 390.0), WIDE] {
            let mut w = Window::new(Section::Training, size);
            let _ = w.app.update(Message::Training(training::Msg::Start(Some("ready:pll".into()))));
            // Once it has come in.
            for _ in 0..60 { w.frame([]) }
            // On a phone, no block of colour that would look like what to press.
            assert_eq!(block::edge() > size.y, size != WIDE);
            let places = [(0.5, 0.5), (0.005, 0.5), (0.995, 0.5), (0.5, 0.997), (0.003, 0.997), (0.995, 0.003), (0.6, 0.05), (0.97, 0.16), (0.5, 0.85)];
            for (n, (x, y)) in places.into_iter().enumerate() {
                // Done, then the next case.
                for _ in 0..2 {
                    for pressed in [true, false] { w.touch_at(pos2(size.x * x, size.y * y), pressed) }
                    assert_eq!(w.app.ctx.store.recognition.last().map_or(0, |s| s.tries.len()), n + 1, "pressed at {x}, {y} of {size}");
                }
            }
            // What leaves it, at the top left.
            for pressed in [true, false] { w.touch_at(pos2(if size.x < 400.0 { 42.0 } else { 62.0 }, if size == WIDE { 52.0 } else { 34.0 }), pressed) }
            assert!(!w.app.training.pad() && w.app.ctx.store.recognition.last().unwrap().tries.len() == places.len());
        }
    }

    #[test]
    fn a_hold_taken_away_starts_nothing() {
        let mut w = Window::new(Section::Timer, WIDE);
        // The system takes the touch for itself, then the next one is a tap.
        w.touch(true);
        assert!(w.app.timer.busy());
        w.frame([Event::PointerGone]);
        for _ in 0..3 { w.frame([]) }
        assert!(!w.app.timer.busy());
        w.touch(false);
        assert!(!w.app.timer.running());
        // The window loses the keyboard under a key held.
        w.frame([Event::Key { key: Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        assert!(w.app.timer.busy());
        w.frame([Event::WindowFocused(false)]);
        assert!(!w.app.timer.busy());
    }

    #[test]
    fn a_menu_has_the_keys_and_a_phones_back_leaves_a_field() {
        let mut w = Window::new(Section::Timer, vec2(390.0, 800.0));
        let _ = w.app.update(Message::SubMenu(shell::Menu::Sections));
        w.press(Key::Space);
        assert!(!w.app.timer.running() && w.app.menu.target > 0.5);
        w.press(Key::Escape);
        assert!(w.app.menu.target < 0.5);
        // Opened for a window, it does not stay for another.
        let _ = w.app.update(Message::SubMenu(shell::Menu::Sections));
        w.size = WIDE;
        w.frame([]);
        assert!(w.app.menu.target < 0.5);

        let mut w = Window::new(Section::Algs, WIDE);
        for _ in 0..60 {
            if w.egui.text_edit_focused() { break }
            w.press(Key::Tab)
        }
        assert!(w.egui.text_edit_focused());
        w.press(Key::BrowserBack);
        assert!(w.egui.memory(|m| m.focused()).is_none());
    }

    #[test]
    fn a_phones_menu_lets_the_navigation_under_it_be_pressed() {
        for page_menu in [false, true] {
            let mut w = Window::new(Section::Algs, vec2(390.0, 800.0));
            let _ = w.app.update(if page_menu { Message::Algs(algs::Msg::Menu(true)) } else { Message::SubMenu(shell::Menu::Sections) });
            for _ in 0..60 { w.frame([]) }
            // The timer, first of the navigation.
            for pressed in [true, false] { w.touch_at(pos2(49.0, 756.0), pressed) }
            w.frame([]);
            assert!(w.app.section == Section::Timer && w.app.menu.target < 0.5, "a page's menu: {page_menu}");
            // Back there, it is closed.
            let _ = w.app.update(Message::Go(Section::Algs));
            for _ in 0..60 { w.frame([]) }
            assert!(w.app.page(Section::Algs).overlay.is_none());
        }
    }

    #[test]
    fn a_finger_changes_the_page_from_the_middle_not_from_a_side() {
        for (from, to, goes) in [(6.0, 250.0, false), (384.0, 140.0, false), (300.0, 60.0, true)] {
            let mut w = Window::new(Section::Algs, vec2(390.0, 800.0));
            // Once the page is there.
            for _ in 0..80 { w.frame([]) }
            assert!(w.app.enter.settled());
            w.touch_at(pos2(from, 300.0), true);
            for i in 1..=8 {
                let pos = pos2(from + (to - from) * i as f32 / 8.0, 300.0);
                w.frame([Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase: egui::TouchPhase::Move, pos, force: None }, Event::PointerMoved(pos)])
            }
            w.touch_at(pos2(to, 300.0), false);
            for _ in 0..10 { w.frame([]) }
            assert_eq!(w.app.section != Section::Algs, goes, "from {from} to {to}");
        }
    }

    /// A page flung goes on, either way, however little it had come; one that stood still goes back.
    #[test]
    fn a_page_flung_goes_on_and_one_held_still_does_not() {
        for (to, still, goes) in [(220.0, false, Some(Section::Challenges)), (380.0, false, Some(Section::Training)), (220.0, true, None)] {
            let mut w = Window::new(Section::Algs, vec2(600.0, 800.0));
            for _ in 0..80 { w.frame([]) }
            w.touch_at(pos2(300.0, 300.0), true);
            for i in 1..=6 {
                let pos = pos2(300.0 + (to - 300.0) * i as f32 / 6.0, 300.0);
                w.frame([Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase: egui::TouchPhase::Move, pos, force: None }, Event::PointerMoved(pos)]);
                // A frame can come before the finger's next move.
                w.frame([]);
            }
            if still { for _ in 0..25 { w.frame([]) } }
            w.touch_at(pos2(to, 300.0), false);
            for _ in 0..80 { w.frame([]) }
            assert!(w.app.section == goes.unwrap_or(Section::Algs), "to {to}, still: {still}");
        }
    }

    /// On a phone a finger draws the colour of what a page shows to the other side, and the page stays; let go too soon, or
    /// going up, it changes nothing.
    #[test]
    fn a_finger_draws_the_colour_along_and_not_the_page() {
        for (by, goes) in [(vec2(150.0, 0.0), true), (vec2(14.0, 0.0), false), (vec2(0.0, -90.0), false)] {
            let mut w = Window::new(Section::Training, vec2(420.0, 800.0));
            // Its first choices are made.
            w.app.ctx.store.settings.set_pref("training.plan.333", String::new());
            let _ = w.app.update(Message::Training(training::Msg::Kind(training::Kind::Modules)));
            for _ in 0..80 { w.frame([]) }
            // Right over the dock, whose two lines they stand on.
            let (from, tab) = (pos2(120.0, 634.0), |w: &Window| w.app.ctx.store.settings.pref("custom.tab").map(str::to_string));
            w.touch_at(from, true);
            for i in 1..=8 {
                let pos = from + by * (i as f32 / 8.0);
                w.frame([Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase: egui::TouchPhase::Move, pos, force: None }, Event::PointerMoved(pos)])
            }
            assert!(tab(&w).is_none(), "before it is let go");
            w.touch_at(from + by, false);
            for _ in 0..60 { w.frame([]) }
            assert!(w.app.section == Section::Training && tab(&w).as_deref() == goes.then_some("trainings"), "by {by:?}: {:?}", tab(&w));
        }
    }

    /// A phone that stalls hears of a finger only once it is gone: it has turned the page, and started no time.
    #[test]
    fn a_page_is_flung_between_two_frames() {
        for apart in [false, true] {
            let mut w = Window::new(Section::Timer, vec2(400.0, 800.0));
            for _ in 0..80 { w.frame([]) }
            let (a, b) = (pos2(300.0, 300.0), pos2(120.0, 310.0));
            let touch = |phase, pos| Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase, pos, force: None };
            let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            let (down, up) = (vec![touch(egui::TouchPhase::Start, a), Event::PointerMoved(a), button(a, true)], vec![touch(egui::TouchPhase::Move, b), Event::PointerMoved(b), touch(egui::TouchPhase::End, b), button(b, false), Event::PointerGone]);
            if apart {
                w.frame(down);
                // As long as a hold takes.
                std::thread::sleep(Duration::from_millis(400));
                w.frame(up);
            } else { w.frame(down.into_iter().chain(up)) }
            assert!(!w.app.timer.running() && w.app.section == Section::Training, "apart: {apart}");
            for _ in 0..80 { w.frame([]) }
            assert!(!w.app.timer.running() && w.app.section == Section::Training && w.app.swipe.is_none());
        }
    }

    /// The page is where the finger is, comes back with it, and is left for the next one only past its half.
    #[test]
    fn a_page_goes_as_far_as_the_finger_does() {
        let mut w = Window::new(Section::Algs, vec2(400.0, 800.0));
        for _ in 0..80 { w.frame([]) }
        let go = |w: &mut Window, x: f32| {
            let pos = pos2(x, 300.0);
            w.frame([Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase: egui::TouchPhase::Move, pos, force: None }, Event::PointerMoved(pos)])
        };
        w.touch_at(pos2(300.0, 300.0), true);
        for x in [295.0, 280.0, 240.0, 200.0, 120.0, 220.0] {
            go(&mut w, x);
            // From where it was known to go to a side.
            let far = if x > 290.0 { 1.0 } else { (280.0 - x) / 400.0 };
            assert!((w.app.enter.value - far).abs() < 0.001, "at {x}: {} for {far}", w.app.enter.value);
        }
        assert!(w.app.section == Section::Challenges);
        // Past where it began, the one on the other side comes.
        for x in [290.0, 310.0, 330.0] { go(&mut w, x) }
        assert!(w.app.section == Section::Training);
        // It stands still before it is let go: not flung, and less than half of the way.
        for _ in 0..20 { w.frame([]) }
        w.touch_at(pos2(330.0, 300.0), false);
        for _ in 0..80 { w.frame([]) }
        assert!(w.app.section == Section::Algs && w.app.swipe.is_none() && w.app.enter.settled());
    }

    #[test]
    fn the_search_hears_what_is_typed_at_once_and_leaves_as_it_was() {
        let mut w = Window::new(Section::Settings, WIDE);
        w.key(Key::K, Modifiers::COMMAND);
        w.frame([Event::Text("oll".into())]);
        assert_eq!(w.app.palette.as_deref(), Some("oll"));
        w.press(Key::Escape);
        assert!(w.app.palette.is_none() && w.app.sought == "oll" && !w.egui.text_edit_focused());
        // On its way out, it opens nothing more.
        let _ = w.app.update(Message::Run(vec![Message::Go(Section::Help)]));
        assert!(w.app.section == Section::Settings);
    }

    /// A build offered is downloaded once, says how far it is, and is offered again when it was not installed.
    #[test]
    fn an_update_is_downloaded_once() {
        let mut app = Window::new(Section::Settings, vec2(392.0, 844.0)).app;
        let installed = |build| Message::Latest(Offered { run: None, installed: Some(build) });
        assert!(app.update(installed(0)).0.is_empty() && app.ctx.update.is_none());
        assert!(app.update(installed(7)).0.is_empty());
        assert_eq!(app.ctx.update, Some(ctx::Update { build: 7, here: None }));
        assert_eq!(app.update(Message::Toast(ToastAction::Update)).0.len(), 1);
        let _ = app.update(Message::Fetched(42));
        assert_eq!(app.ctx.update.and_then(|u| u.coming()), Some(42));
        assert!(app.toast_until.is_none(), "it is told until it ends");
        assert!(app.update(Message::Settings(settings::Msg::Update)).0.is_empty(), "it is on its way already");
        let _ = app.update(Message::Installed(false));
        assert_eq!(app.ctx.update, Some(ctx::Update { build: 7, here: None }));
        assert_eq!(app.toast_text.as_ref().and_then(|t| t.1), Some(ToastAction::Update), "it can be asked for again");
        assert!(app.toast_until.is_some());
    }

    /// A build that is run comes by itself, whether or not the APK is as new; the installer is for what it does not bring.
    #[test]
    fn a_build_that_runs_comes_before_one_to_install() {
        let over = |run, installed| { let o = Offered { run, installed }.over(5); (o.run, o.installed) };
        assert_eq!(over(Some(7), Some(5)), (Some(7), None), "an APK as old as this build is nothing new");
        assert_eq!(over(Some(7), Some(7)), (Some(7), Some(7)));
        assert_eq!(over(Some(6), Some(7)), (None, Some(7)), "the host itself changed: it is installed");
        assert_eq!(over(Some(5), Some(4)), (None, None));
        let mut app = Window::new(Section::Settings, vec2(392.0, 844.0)).app;
        assert_eq!(app.update(Message::Latest(Offered { run: Some(7), installed: None })).0.len(), 1);
        assert!(app.ctx.update.is_none(), "not a word before it is here");
        // It could not come, and there is no newer APK: nothing is offered that would bring nothing.
        assert!(app.update(Message::Came(None)).0.is_empty() && app.ctx.update.is_none());
        let _ = app.update(Message::Came(Some(7)));
        assert_eq!(app.ctx.update.map(|u| u.build), Some(7));
    }

    /// The settings' button says what the search comes to; a build it finds is put in place by the next press.
    #[test]
    fn a_newer_build_is_looked_for_from_the_settings() {
        use ctx::{Search, Update};
        use std::io::{Read, Write};
        // A site that offers `build`.
        let (site, build) = (std::net::TcpListener::bind("127.0.0.1:0").unwrap(), Arc::new(AtomicU64::new(0)));
        let (at, says) = (format!("http://{}", site.local_addr().unwrap()), build.clone());
        std::thread::spawn(move || for line in site.incoming() {
            let (mut line, said) = (line.unwrap(), format!("{{\"build\": {}}}", says.load(Ordering::Relaxed)));
            let _ = line.read(&mut [0; 2048]);
            let _ = write!(line, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}", said.len());
        });
        let mut w = Window::new(Section::Timer, vec2(392.0, 844.0));
        let look = |w: &mut Window| {
            for s in [Section::Timer, Section::Settings] { let _ = w.app.update(Message::Go(s)); }
            assert_eq!(w.app.ctx.search, Search::Idle, "what was found before is forgotten");
            let task = w.app.update(Message::Settings(settings::Msg::Look));
            assert!(w.app.ctx.search == Search::Asking && w.app.update(Message::Settings(settings::Msg::Look)).0.is_empty(), "one search at a time");
            w.app.run(task);
            for _ in 0..500 { if w.app.ctx.search == Search::Asking { w.frame([]) } }
        };
        look(&mut w);
        assert_eq!(w.app.ctx.search, Search::Lost);
        w.app.ctx.store.settings.server = at;
        look(&mut w);
        assert_eq!(w.app.ctx.search, Search::Newest);
        build.store(7, Ordering::Relaxed);
        look(&mut w);
        assert_eq!((w.app.ctx.search, w.app.ctx.update), (Search::Idle, Some(Update { build: 7, here: None })));
        assert!(w.app.toast_text.is_none(), "the page says it");
        assert_eq!(w.app.update(Message::Settings(settings::Msg::Update)).0.len(), 1);
        assert!(w.app.ctx.update.is_some_and(|u| u.coming().is_some()));

        // One that comes by itself is told how far it is, then offered; one that does not come can be looked for again.
        for (came, update, search) in [(Some(7), Some(Update { build: 7, here: None }), Search::Idle), (None, None, Search::Failed)] {
            (w.app.ctx.update, w.app.ctx.search) = (None, Search::Asking);
            assert_eq!(w.app.update(Message::Latest(Offered { run: Some(7), installed: None })).0.len(), 1);
            assert_eq!(w.app.ctx.update.and_then(|u| u.coming()), Some(0));
            assert!(w.app.update(Message::Settings(settings::Msg::Look)).0.is_empty() && w.app.update(Message::Settings(settings::Msg::Update)).0.is_empty(), "it is on its way already");
            let _ = w.app.update(Message::Came(came));
            assert_eq!((w.app.ctx.update, w.app.ctx.search, w.app.coming), (update, search, None));
        }
    }

    #[test]
    fn a_finer_screen_has_a_letter_drawn_once() {
        let mut w = Window::new(Section::Timer, WIDE);
        let places = |w: &Window| w.egui.global_style().visuals.text_options.subpixel_binning;
        assert!(places(&w));
        w.scale = 2.0;
        w.frame([]);
        assert!(!places(&w));
    }
}
