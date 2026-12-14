//! Qbix, native: iced on wgpu, one code for the desktop and Android.
mod algs;
mod ble;
mod challenges;
mod charts;
mod ctx;
mod cube3d;
mod devices;
mod diagram;
mod gallery;
mod surface;
mod help;
mod icon;
mod page;
mod picker;
mod press;
mod profile;
mod settings;
mod shell;
mod social;
mod spring;
mod theme;
mod timer;
mod tournaments;
mod training;
mod ui;

use ctx::{Ctx, SyncState, ToastAction};
use iced::keyboard;
use iced::{Element, Size, Subscription, Task, window};
use qbix_core::api::ApiError;
use qbix_core::store::Store;
use qbix_core::sync;
use shell::Section;
use spring::Spring;
use std::time::{Duration, Instant};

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

#[derive(Debug, Clone)]
enum Message {
    /// The system's light or dark mode, at start and whenever it changes.
    SystemTheme(iced::theme::Mode),
    Live(LiveIn),
    Ble(BleIn),
    Devices(devices::Msg),
    Challenges(challenges::Msg),
    Social(social::Msg),
    Go(Section),
    /// A phone's menu of the section's pages, opened or closed.
    SubMenu(shell::Menu),
    /// A choice made in that menu.
    Pick(Box<Message>),
    Frame(Instant),
    Key(keyboard::Event),
    Resized(Size),
    Dropped(std::path::PathBuf),
    /// Android: a slow beat that lets the window's queued input through.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    Wake,
    Toast(ToastAction),
    /// The build the server offers.
    Latest(Option<u64>),
    Installed(bool),
    SyncTick,
    Pushed(Vec<String>, Result<sync::PushResult, ApiError>),
    Pulled(Result<sync::Page, ApiError>),
    Timer(timer::Msg),
    Algs(algs::Msg),
    Training(training::Msg),
    Profile(profile::Msg),
    Settings(settings::Msg),
    Help(help::Msg),
    Gallery(gallery::Message),
}

struct App {
    ctx: Ctx,
    section: Section,
    sub_menu: shell::Menu,
    timer: timer::Page,
    algs: algs::Page,
    training: training::Page,
    profile: profile::Page,
    challenges: challenges::Page,
    social: social::Page,
    devices: devices::Page,
    /// The radio runs once the smart cubes were asked for.
    radio: bool,
    settings: settings::Page,
    help: help::Page,
    gallery: Option<gallery::Gallery>,
    // The shell's motion.
    drawer: Spring,
    menu: Spring,
    content: Spring,
    drawer_key: String,
    /// A section was just entered: its page is not a change of page.
    entered: bool,
    /// The page shown (its place among the section's pages) and where the entering one slides from.
    tab: usize,
    slide: iced::Vector,
    /// The section just left, sliding out, and the place the shown one takes in the shell's stack.
    from: Option<Section>,
    flip: bool,
    /// The prefs before the message being handled: what the page left by a change of tab is drawn from.
    before: std::collections::BTreeMap<String, String>,
    enter: Spring,
    toast: Spring,
    toast_text: Option<(String, Option<ToastAction>)>,
    toast_until: Option<Instant>,
    last_frame: Option<Instant>,
    moving: bool,
    // The synchronisation.
    syncing: bool,
    single: bool,
    pull_due: bool,
}

impl App {
    fn new() -> (Self, Task<Message>) {
        let store = Store::open(&qbix_core::store::default_dir());
        theme::apply_settings(&store.settings);
        let language = if store.settings.language.is_empty() { qbix_core::i18n::system_language().to_string() } else { store.settings.language.clone() };
        qbix_core::i18n::set_language(&language);
        let ctx = Ctx::new(store);
        let (timer, task) = timer::Page::new(&ctx);
        let training = training::Page::new(&ctx);
        let gallery = std::env::args().any(|a| a == "--gallery").then(gallery::Gallery::default);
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
        let mut app = Self {
            ctx,
            section,
            // QBIX_MENU opens a phone's menu from the start, for the captures.
            sub_menu: match std::env::var("QBIX_MENU").as_deref() { Ok("pages") => shell::Menu::Pages, Ok("sections") => shell::Menu::Sections, _ => shell::Menu::Closed },
            timer,
            algs: algs::Page::new(),
            training,
            profile: profile::Page::new(),
            challenges: challenges::Page::new(),
            social: social::Page::new(),
            devices: devices::Page::new(),
            radio: section == Section::Devices,
            settings: settings::Page::new(),
            help: help::Page::new(),
            gallery,
            drawer: Spring::smooth(0.0),
            menu: Spring::smooth(if std::env::var_os("QBIX_MENU").is_some() { 1.0 } else { 0.0 }),
            content: Spring::smooth(1.0),
            drawer_key: String::new(),
            tab: 0,
            entered: true,
            slide: if std::env::var("QBIX_FROM").as_deref() == Ok("x") { iced::Vector::new(1.0, 0.0) } else { iced::Vector::new(0.0, 1.0) },
            // QBIX_FROM stops a page change part way, the timer on its way out, for the captures.
            from: std::env::var_os("QBIX_FROM").map(|_| Section::Timer),
            flip: false,
            before: Default::default(),
            enter: Spring::smooth(if std::env::var_os("QBIX_FROM").is_some() { 0.4 } else { 1.0 }),
            toast: Spring::smooth(0.0),
            toast_text: None,
            toast_until: None,
            last_frame: None,
            moving: true,
            syncing: false,
            single: false,
            pull_due: true,
        };
        // Development: open a case to capture it.
        // QBIX_PAST ("key=value") stops a change of page of the section part way, the page left drawn with that pref.
        if let Some((k, v)) = std::env::var("QBIX_PAST").ok().as_deref().and_then(|p| p.split_once('=')) {
            let mut past = app.ctx.store.settings.prefs.clone();
            past.insert(k.into(), v.into());
            (app.ctx.store.settings.past, app.from) = (Some(past), Some(app.section));
        }
        // QBIX_SOLVE opens the last solve in the statistics, for the captures.
        if std::env::var_os("QBIX_SOLVE").is_some() { (app.profile.solve, app.profile.open) = (app.ctx.store.solves.last().map(|s| s.id), true) }
        if let Ok(id) = std::env::var("QBIX_CASE") {
            app.ctx.store.settings.set_pref("algs.step.cfop", std::env::var("QBIX_STEP").unwrap_or_else(|_| "2".into()));
            app.algs.show(&id, &app.ctx);
        }
        let first = match app.section {
            // QBIX_MODULE starts a module of the daily training, for the captures.
            Section::Training => match std::env::var("QBIX_MODULE").ok().and_then(|m| qbix_core::routine::MODULES.iter().find(|x| x.0 == m)) {
                Some(m) => app.training.update(training::Msg::Start(Some(m.0)), &mut app.ctx).map(Message::Training),
                None => app.training.enter(&mut app.ctx).map(Message::Training),
            },
            Section::Profile => app.profile.enter(&app.ctx).map(Message::Profile),
            Section::Social => app.social.enter(&app.ctx).map(Message::Social),
            Section::Challenges => app.challenges.enter(&app.ctx).map(Message::Challenges),
            _ => Task::none(),
        };
        // A build made to be served asks the server whether it offers a newer one.
        let server = app.ctx.store.settings.server.clone();
        let latest = if ctx::build() > 0 { Task::perform(ctx::spawn(move || qbix_core::api::latest_build(&server)), Message::Latest) } else { Task::none() };
        (app, Task::batch([task.map(Message::Timer), first, latest, Task::done(Message::SyncTick), iced::system::theme().map(Message::SystemTheme)]))
    }

    fn springs(&mut self) -> [&mut Spring; 5] { [&mut self.drawer, &mut self.content, &mut self.enter, &mut self.toast, &mut self.menu] }

    fn update(&mut self, message: Message) -> Task<Message> {
        let before = theme::revision();
        if let Message::Pick(m) = message {
            self.menu.to(0.0);
            self.moving = true;
            return self.update(*m);
        }
        // Any message may start a motion of a page's own (a cube turned back to its angle, a menu): one frame finds out.
        if !matches!(message, Message::Frame(_)) {
            self.moving = true;
            self.before = self.ctx.store.settings.prefs.clone();
        }
        let task = match message {
            Message::Pick(_) => Task::none(),
            Message::SubMenu(open) => {
                // A menu closing keeps what it shows until it is gone.
                if open != shell::Menu::Closed { self.sub_menu = open }
                self.menu.to(if open == shell::Menu::Closed { 0.0 } else { 1.0 });
                self.moving = true;
                Task::none()
            }
            Message::SystemTheme(mode) => {
                theme::set_system_dark(mode == iced::theme::Mode::Dark);
                theme::apply_settings(&self.ctx.store.settings);
                Task::none()
            }
            Message::Gallery(m) => {
                if let Some(g) = &mut self.gallery { g.update(m) }
                Task::none()
            }
            Message::Go(s) => {
                if s == Section::Devices { self.radio = true }
                if s != self.section {
                    // The sections in the navigation's order: along the bottom of a phone, down the desktop's rail.
                    let place = |x: Section| shell::MAIN.iter().map(|m| m.0).chain(shell::REST.iter().map(|r| r.0)).position(|y| y == x).unwrap_or(0) as f32;
                    let way = (place(s) - place(self.section)).signum();
                    self.slide = if self.ctx.phone { iced::Vector::new(way, 0.0) } else { iced::Vector::new(0.0, way) };
                    self.from = Some(self.section);
                    self.ctx.store.settings.past = None;
                    self.flip = !self.flip;
                    self.section = s;
                    self.entered = true;
                    self.enter.set(0.0);
                    self.enter.to(1.0);
                    // The new page's drawer, when it was left open, slides in again.
                    self.drawer.set(0.0);
                    if s == Section::Training { return self.training.enter(&mut self.ctx).map(Message::Training) }
                    if s == Section::Profile { return self.profile.enter(&self.ctx).map(Message::Profile) }
                    if s == Section::Social { return self.social.enter(&self.ctx).map(Message::Social) }
                    if s == Section::Challenges { return self.challenges.enter(&self.ctx).map(Message::Challenges) }
                }
                Task::none()
            }
            Message::Frame(at) => {
                let dt = self.last_frame.map_or(1.0 / 120.0, |l| (at - l).as_secs_f32());
                self.last_frame = Some(at);
                let mut moving = false;
                for s in self.springs() {
                    moving |= s.step(dt);
                }
                let (page_moving, task) = self.timer.step(dt, at, &mut self.ctx);
                moving |= page_moving;
                moving |= self.algs.step_motion(dt);
                moving |= self.profile.step_motion(dt);
                moving |= self.settings.step_motion(dt);
                let (training_moving, training_task) = self.training.step(dt, at, &mut self.ctx);
                moving |= training_moving;
                let (challenges_moving, challenges_task) = self.challenges.step(dt, at, &mut self.ctx);
                moving |= challenges_moving | self.challenges.tournaments.step(dt, at, &self.ctx);
                if self.toast_until.is_some_and(|u| at >= u) {
                    self.toast_until = None;
                    self.toast.to(0.0);
                }
                moving |= self.toast_until.is_some();
                self.moving = moving;
                Task::batch([task.map(Message::Timer), training_task.map(Message::Training), challenges_task.map(Message::Challenges)])
            }
            // Android's back button closes the round button's menu, else the drawer open, else what Escape closes.
            Message::Key(keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::BrowserBack), modified_key, physical_key, location, modifiers, text, repeat }) => {
                let close = self.page(self.section).drawer.filter(|d| d.open).map(|d| d.close);
                if self.menu.target > 0.5 {
                    self.update(Message::SubMenu(shell::Menu::Closed))
                } else if let Some(close) = close {
                    self.update(close)
                } else {
                    self.update(Message::Key(keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), modified_key, physical_key, location, modifiers, text, repeat }))
                }
            }
            Message::Key(event) => match self.section {
                Section::Timer => self.timer.key(event, &mut self.ctx).map(Message::Timer),
                Section::Training => self.training.key(event, &mut self.ctx).map(Message::Training),
                Section::Challenges if self.challenges.tournaments.play.is_some() => {
                    self.challenges.tournaments.key(&event, &self.ctx);
                    Task::none()
                }
                Section::Challenges => self.challenges.key(event, &mut self.ctx).map(Message::Challenges),
                _ => {
                    if let keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), .. } = event {
                        match self.section {
                            Section::Algs => self.algs.escape(),
                            Section::Profile => self.profile.escape(),
                            Section::Social => self.social.escape(),
                            Section::Challenges => {}
                            _ => {}
                        }
                    }
                    Task::none()
                }
            },
            Message::Wake => Task::none(),
            Message::Dropped(path) => {
                self.settings.import_file(&path.to_string_lossy(), &mut self.ctx);
                Task::none()
            }
            Message::Resized(size) => {
                self.ctx.width = size.width;
                self.ctx.height = size.height;
                self.ctx.phone = size.width < 720.0;
                ui::set_phone(self.ctx.phone);
                Task::none()
            }
            Message::Toast(ToastAction::UndoDelete) => {
                self.timer.undo(&mut self.ctx);
                self.toast_until = Some(Instant::now());
                Task::none()
            }
            Message::Latest(build) => {
                if build.is_some_and(|b| b > ctx::build()) {
                    self.ctx.update = true;
                    self.ctx.toast_with(qbix_core::t("A new version is available"), ToastAction::Update);
                }
                Task::none()
            }
            Message::Toast(ToastAction::Update) | Message::Settings(settings::Msg::Update) => {
                self.ctx.toast(qbix_core::t("Downloading the update…"));
                let url = format!("{}/download/qbix.apk", self.ctx.store.settings.server.trim_end_matches('/'));
                Task::perform(ctx::spawn(move || ctx::install(&url)), Message::Installed)
            }
            Message::Installed(ok) => {
                if !ok { self.ctx.toast(qbix_core::t("The update could not be installed")) }
                Task::none()
            }
            Message::Timer(m) => self.timer.update(m, &mut self.ctx).map(Message::Timer),
            Message::Algs(algs::Msg::Train(ids)) => {
                self.ctx.store.settings.set_pref("training.kind", "cases");
                let task = self.training.update(training::Msg::Pool(ids), &mut self.ctx).map(Message::Training);
                Task::batch([task, self.update(Message::Go(Section::Training))])
            }
            Message::Algs(algs::Msg::TrainSteps(kind)) => {
                self.ctx.store.settings.set_pref("training.steps", kind);
                self.ctx.store.settings.set_pref("training.kind", "steps");
                self.update(Message::Go(Section::Training))
            }
            Message::Devices(m) => self.devices.update(m, &mut self.ctx).map(Message::Devices),
            Message::Ble(BleIn::Started(h)) => {
                self.ctx.ble = Some(h);
                Task::none()
            }
            Message::Ble(BleIn::Report(r)) => {
                self.smart(r);
                Task::none()
            }
            Message::Social(social::Msg::Play(id)) => {
                self.ctx.store.settings.set_pref("challenges.tab", "tournaments");
                self.challenges.tournaments.play = Some(tournaments::Play::new(id, &self.ctx));
                self.update(Message::Go(Section::Challenges))
            }
            Message::Social(m) => self.social.update(m, &mut self.ctx).map(Message::Social),
            Message::Challenges(m) => self.challenges.update(m, &mut self.ctx).map(Message::Challenges),
            Message::Live(LiveIn::Connected(sender)) => {
                self.ctx.live = Some(sender);
                if self.section == Section::Challenges { self.challenges.enter(&self.ctx).map(Message::Challenges) } else { Task::none() }
            }
            Message::Live(LiveIn::Event(qbix_core::live::Event::Message(v))) => match v["channel"].as_str().unwrap_or("") {
                "duel" => self.challenges.live(&v, &mut self.ctx).map(Message::Challenges),
                "match" => self.challenges.tournaments.live(&v, &self.ctx).map(|m| Message::Challenges(challenges::Msg::Tournaments(m))),
                "social" => self.social.live(&v, &self.ctx).map(Message::Social),
                "sync" => {
                    self.pull_due = true;
                    Task::none()
                }
                _ => Task::none(),
            },
            Message::Live(LiveIn::Event(_)) => Task::none(),
            Message::Settings(m) => {
                let task = self.settings.update(m, &mut self.ctx).map(Message::Settings);
                let s = &self.ctx.store.settings;
                self.timer.set_inspection(s.inspection, s.hold_ms);
                task
            }
            Message::Help(m) => self.help.update(m, &mut self.ctx).map(Message::Help),
            Message::Profile(m) => self.profile.update(m, &mut self.ctx).map(Message::Profile),
            Message::Training(m) => self.training.update(m, &mut self.ctx).map(Message::Training),
            Message::Algs(m) => self.algs.update(m, &mut self.ctx).map(Message::Algs),
            Message::SyncTick => {
                self.pull_due = true;
                Task::none()
            }
            Message::Pushed(ids, result) => {
                self.syncing = false;
                match result {
                    Ok(r) => {
                        sync::pushed(&mut self.ctx.store, r);
                        self.single = false;
                        self.ctx.changed();
                    }
                    Err(e) => self.sync_failed(&ids, e),
                }
                Task::none()
            }
            Message::Pulled(result) => {
                self.syncing = false;
                match result {
                    Ok(page) => {
                        let more = page.more;
                        sync::merge(&mut self.ctx.store, page);
                        self.pull_due = more;
                        self.ctx.sync = SyncState::Synced;
                        self.ctx.changed();
                    }
                    Err(e) => self.sync_failed(&[], e),
                }
                Task::none()
            }
        };
        // A new theme: the drawings kept in the old colours are drawn again.
        if theme::revision() != before {
            self.timer.restyle();
            self.profile.restyle();
            self.devices.restyle();
        }
        self.after();
        Task::batch([task, self.sync()])
    }

    /// What the radio said: the smart cube's state follows it.
    fn smart(&mut self, r: ble::Report) {
        use qbix_core::smart::Event;
        let sm = &mut self.ctx.smart;
        sm.revision += 1;
        match r {
            ble::Report::Unavailable(e) => sm.error = Some(e),
            ble::Report::Found { id, name } => if !sm.found.iter().any(|f| f.0 == id) { sm.found.push((id, name)) },
            ble::Report::Connecting(name) => {
                sm.connecting = Some(name);
                sm.error = None;
            }
            ble::Report::NeedMac { name, guess } => {
                sm.connecting = None;
                sm.need_mac = Some((name, guess));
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
                self.timer.smart_turn(&turn, at, &mut self.ctx);
            }
            ble::Report::Cube(Event::Battery(b)) => sm.battery = Some(b),
            ble::Report::Cube(Event::Orientation(_)) => sm.revision -= 1,
            ble::Report::Disconnected(e) => {
                let was = sm.name.take();
                sm.cube = None;
                sm.connecting = None;
                sm.error = e.clone();
                if let Some(name) = was { self.ctx.toast(e.unwrap_or_else(|| qbix_core::tf("{0} disconnected", &[&name]))) }
            }
        }
    }

    fn sync_failed(&mut self, ids: &[String], e: ApiError) {
        if e.expired() {
            self.ctx.sync = SyncState::SignIn;
        } else if e.refused() {
            if ids.len() > 1 { self.single = true } else { sync::refused(&mut self.ctx.store, ids, e.message()) }
            self.ctx.sync = SyncState::Error(e.message());
            self.ctx.changed();
        } else {
            self.ctx.sync = SyncState::Offline;
        }
    }

    /// Starts the next synchronisation step, if one is due and none runs.
    fn sync(&mut self) -> Task<Message> {
        if std::mem::take(&mut self.ctx.pull) {
            self.pull_due = true;
            self.ctx.sync = SyncState::Synced;
        }
        if self.syncing || !self.ctx.store.signed_in() || self.ctx.sync == SyncState::SignIn { return Task::none() }
        if matches!(self.ctx.sync, SyncState::Offline | SyncState::Error(_)) && !self.pull_due { return Task::none() }
        let api = self.ctx.api();
        if let Some(push) = sync::next_push(&mut self.ctx.store, self.single) {
            self.syncing = true;
            self.ctx.sync = SyncState::Syncing;
            let ids = push.ids.clone();
            return Task::perform(ctx::spawn(move || api.post::<sync::PushResult>("sync", &push.body)), move |r| Message::Pushed(ids.clone(), r));
        }
        if self.pull_due {
            self.pull_due = false;
            self.syncing = true;
            self.ctx.sync = SyncState::Syncing;
            let path = sync::pull_path(&self.ctx.store);
            return Task::perform(ctx::spawn(move || api.get::<sync::Page>(&path)), Message::Pulled);
        }
        Task::none()
    }

    /// The page's drawer (whether it is open, and what it shows) and which of the section's pages is shown.
    fn page_drawer(&self) -> (bool, String, usize) {
        fn of<M>(v: page::View<'_, M>) -> (bool, String, usize) {
            let tab = v.tabs.iter().position(|t| t.2).unwrap_or(0);
            let (open, key) = v.drawer.map_or((false, String::new()), |d| (d.open, d.key));
            (open, key, tab)
        }
        of(self.page(self.section))
    }

    /// After every message: the shell's springs follow the page, the toast shows what the page said.
    fn after(&mut self) {
        match self.section {
            Section::Devices => self.devices.refresh(&self.ctx),
            Section::Profile => self.profile.refresh(&self.ctx),
            Section::Training => self.training.refresh_stats(&self.ctx),
            _ => {}
        }
        let (open, key, tab) = self.page_drawer();
        // Another page of the same section slides in from its side.
        if tab != self.tab {
            if !self.entered { self.from = Some(self.section); self.flip = !self.flip; self.ctx.store.settings.past = Some(std::mem::take(&mut self.before)); self.slide = iced::Vector::new(if tab > self.tab { 1.0 } else { -1.0 }, 0.0); self.enter.set(0.0); self.enter.to(1.0) }
            self.tab = tab;
        }
        self.entered = false;
        self.drawer.to(if open { 1.0 } else { 0.0 });
        if key != self.drawer_key {
            if self.drawer.value > 0.05 && !self.drawer_key.is_empty() {
                self.content.set(0.0);
                self.content.to(1.0);
            }
            self.drawer_key = key;
        }
        self.ctx.drawer = self.drawer.value.max(0.0);
        if let Some(t) = self.ctx.toast.take() {
            self.toast_text = Some(t);
            self.toast.to(1.0);
            self.toast_until = Some(Instant::now() + Duration::from_secs(5));
        }
        let shell_moving = [&self.drawer, &self.content, &self.enter, &self.toast, &self.menu].iter().any(|s| !s.settled());
        self.moving |= shell_moving || self.toast_until.is_some() || self.timer.busy() || self.training.busy() || self.challenges.busy() || self.challenges.tournaments.busy();
        if !self.moving { self.last_frame = None }
    }

    fn page(&self, section: Section) -> page::View<'_, Message> {
        match section {
        Section::Timer => self.timer.view(&self.ctx).map(Message::Timer),
        Section::Algs => self.algs.view(&self.ctx).map(Message::Algs),
        Section::Training => self.training.view(&self.ctx).map(Message::Training),
        Section::Profile => {
            let mut view = self.profile.view(&self.ctx).map(Message::Profile);
            // A solve of the statistics opens as the timer shows it: its verdict, its comment, deleting it.
            if let Some(s) = self.profile.solve.and_then(|id| self.ctx.store.get(id)) {
                view.drawer = Some(page::Drawer { open: self.profile.open, key: format!("solve:{}", s.id), title: timer::fmt_solve_of(s), sub: Some(qbix_core::date::with_time(s.at())), back: None, close: Message::Profile(profile::Msg::Drawer(false)), body: self.timer.solve_view(s.id, &self.ctx).map(Message::Timer) });
            }
            view
        }
        Section::Settings => self.settings.view(&self.ctx).map(Message::Settings),
        Section::Challenges => self.challenges.view(&self.ctx).map(Message::Challenges),
        Section::Social => self.social.view(&self.ctx).map(Message::Social),
        Section::Help => self.help.view(&self.ctx).map(Message::Help),
        Section::Devices => self.devices.view(&self.ctx).map(Message::Devices),
        }
    }

    fn view(&self) -> Element<'_, Message> {
        if let Some(g) = &self.gallery { return g.view().map(Message::Gallery) }
        let view = self.page(self.section);
        // The page left: another section, or the same one as its prefs had it (another of its pages).
        let leaving = self.from.filter(|_| self.enter.value < 1.0).map(|s| {
            qbix_core::store::read_past(true);
            let body = self.page(s).body;
            qbix_core::store::read_past(false);
            body
        });
        let pending = self.ctx.store.outbox.len();
        let frame = shell::frame(shell::Frame {
            section: self.section,
            view,
            leaving,
            flip: self.flip,
            motion: shell::Motion { drawer: self.drawer.value, content: self.content.value, enter: self.enter.value, toast: self.toast.value, menu: self.menu.value, slide: self.slide },
            phone: self.ctx.phone,
            height: self.ctx.height,
            toast: self.toast_text.clone().map(|(text, action)| (text, action.map(|a| (qbix_core::t(if a == ToastAction::Update { "Update" } else { "Undo" }), Message::Toast(a))))),
            go: Message::Go,
            sync: shell::sync_badge(&self.ctx.sync, pending),
            menu: if self.menu.value > 0.002 { self.sub_menu } else { shell::Menu::Closed },
            user: self.ctx.username(),
            signed_in: self.ctx.store.signed_in(),
            on_menu: Message::SubMenu,
            pick: |m| Message::Pick(Box::new(m)),
        });
        // While a solve runs the whole window is the pad: a press stops it wherever it lands, on a faded button too.
        if self.section == Section::Training && self.training.running() {
            return iced::widget::stack![frame, iced::widget::mouse_area(iced::widget::Space::new().width(iced::Length::Fill).height(iced::Length::Fill)).on_press(Message::Training(training::Msg::Press)).on_release(Message::Training(training::Msg::Release))].into();
        }
        if self.section == Section::Timer && self.timer.running() {
            return iced::widget::stack![frame, iced::widget::mouse_area(iced::widget::Space::new().width(iced::Length::Fill).height(iced::Length::Fill)).on_press(Message::Timer(timer::Msg::Press)).on_release(Message::Timer(timer::Msg::Release))].into();
        }
        frame
    }

    fn subscription(&self) -> Subscription<Message> {
        let dropped = iced::event::listen_with(|e, _, _| match e {
            iced::Event::Window(window::Event::FileDropped(p)) => Some(Message::Dropped(p)),
            _ => None,
        });
        let mut subs = vec![dropped, iced::system::theme_changes().map(Message::SystemTheme), keyboard::listen().map(Message::Key), window::resize_events().map(|(_, s)| Message::Resized(s)), Subscription::run(ticks)];
        if self.moving {
            #[cfg(not(target_os = "android"))]
            subs.push(window::frames().map(Message::Frame));
            // On Android the window's frames stop until the next touch: a beat of its own drives the motion.
            #[cfg(target_os = "android")]
            subs.push(Subscription::run(android_frames));
        }
        #[cfg(target_os = "android")]
        subs.push(Subscription::run(android_wake));
        subs.push(Subscription::run_with((self.ctx.store.settings.server.clone(), self.ctx.store.token.clone()), live_stream));
        if self.radio || self.ctx.store.settings.smart_cube.is_some() { subs.push(Subscription::run(radio_stream)) }
        Subscription::batch(subs)
    }
}

/// The app's socket, open again when the server or the account changes.
fn live_stream(key: &(String, Option<String>)) -> impl iced::futures::Stream<Item = Message> + use<> {
    let (tx, rx) = iced::futures::channel::mpsc::unbounded();
    let events = tx.clone();
    let sender = qbix_core::live::connect(&key.0, key.1.clone(), 0, move |e| events.unbounded_send(Message::Live(LiveIn::Event(e))).is_ok());
    let _ = tx.unbounded_send(Message::Live(LiveIn::Connected(sender)));
    rx
}

#[cfg(target_os = "android")]
fn android_frames() -> impl iced::futures::Stream<Item = Message> {
    use iced::futures::StreamExt;
    let (mut tx, rx) = iced::futures::channel::mpsc::channel(1);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(8));
            if tx.is_closed() { break }
            let _ = tx.try_send(());
        }
    });
    rx.map(|_| Message::Frame(Instant::now()))
}

#[cfg(target_os = "android")]
fn android_wake() -> impl iced::futures::Stream<Item = Message> {
    use iced::futures::StreamExt;
    let (mut tx, rx) = iced::futures::channel::mpsc::channel(1);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(60));
            if tx.is_closed() { break }
            let _ = tx.try_send(());
        }
    });
    rx.map(|_| Message::Wake)
}

/// The radio of smart cubes, in its thread.
fn radio_stream() -> impl iced::futures::Stream<Item = Message> {
    let (tx, rx) = iced::futures::channel::mpsc::unbounded();
    let reports = tx.clone();
    let handle = ble::start(move |r| reports.unbounded_send(Message::Ble(BleIn::Report(r))).is_ok());
    let _ = tx.unbounded_send(Message::Ble(BleIn::Started(handle)));
    rx
}

/// A beat every 45 seconds: the account's changes are pulled then.
fn ticks() -> impl iced::futures::Stream<Item = Message> {
    use iced::futures::StreamExt;
    let (mut tx, rx) = iced::futures::channel::mpsc::channel(1);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(45));
            if tx.try_send(()).is_err() && tx.is_closed() { break }
        }
    });
    rx.map(|_| Message::SyncTick)
}

/// A quick start on the desktop: only Vulkan is set up, on the integrated card, and a sleeping NVIDIA card is left
/// asleep (waking it takes about a second). Where that finds no card, the app starts again with every driver.
#[cfg(not(target_os = "android"))]
fn quick_graphics() -> bool {
    let quick = std::env::var_os("QBIX_GPU").is_none() && ["WGPU_BACKEND", "WGPU_POWER_PREF", "VK_LOADER_DRIVERS_DISABLE", "VK_DRIVER_FILES", "VK_ICD_FILENAMES"].iter().all(|k| std::env::var_os(k).is_none());
    if quick {
        // SAFETY: set at the very start, before any other thread exists.
        unsafe {
            std::env::set_var("WGPU_BACKEND", "vulkan");
            std::env::set_var("WGPU_POWER_PREF", "low");
            std::env::set_var("VK_LOADER_DRIVERS_DISABLE", "*nvidia*");
        }
    }
    quick
}

pub fn run() -> iced::Result {
    #[cfg(not(target_os = "android"))]
    let quick = quick_graphics();
    let result = start();
    #[cfg(not(target_os = "android"))]
    if quick && matches!(result, Err(iced::Error::GraphicsCreationFailed(_))) {
        use std::os::unix::process::CommandExt;
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).args(std::env::args_os().skip(1)).env("QBIX_GPU", "any").env_remove("WGPU_BACKEND").env_remove("WGPU_POWER_PREF").env_remove("VK_LOADER_DRIVERS_DISABLE").exec();
        }
    }
    result
}

fn start() -> iced::Result {
    #[cfg(not(target_os = "android"))]
    let window = window::Settings { size: Size::new(1440.0, 900.0), min_size: Some(Size::new(360.0, 600.0)), platform_specific: window::settings::PlatformSpecific { application_id: "qbix".into(), ..Default::default() }, ..Default::default() };
    #[cfg(target_os = "android")]
    let window = window::Settings::default();
    let mut app = iced::application(App::new, App::update, App::view).subscription(App::subscription).title("Qbix").window(window).antialiasing(true).default_font(theme::text(400));
    for font in theme::FONTS {
        app = app.font(font);
    }
    app.run()
}

/// The Android app's entry: the activity handed to iced, the app's files in its private folder.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: iced_winit::android::AndroidApp) {
    struct Keyboard(iced_winit::android::AndroidApp);
    impl iced_winit::android::Platform for Keyboard {
        fn show_keyboard(&self, _: iced::advanced::input_method::Purpose) { self.0.show_soft_input(true) }
        fn hide_keyboard(&self) { self.0.hide_soft_input(true) }
        fn read_clipboard(&self) -> Option<String> { None }
        fn write_clipboard(&self, _: String) {}
    }
    if let Some(dir) = app.internal_data_path() {
        // SAFETY: set once, before any other thread starts.
        unsafe { std::env::set_var("QBIX_DATA_DIR", dir) };
    }
    // The system's dark mode: read at start, then watched (Android tells winit, which does not pass it on).
    let watched = app.clone();
    std::thread::spawn(move || {
        use winit::platform::android::activity::ndk::configuration::UiModeNight;
        let mut last = None;
        loop {
            let dark = watched.config().ui_mode_night() == UiModeNight::Yes;
            if last != Some(dark) {
                last = Some(dark);
                iced_winit::android::set_system_theme(if dark { iced::theme::Mode::Dark } else { iced::theme::Mode::Light });
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
    iced_winit::android::init(app.clone(), Keyboard(app));
    let _ = run();
}
