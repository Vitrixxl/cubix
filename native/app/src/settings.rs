//! The settings: the account (its name, signing out, deleting it, the server), the language, the timer, the training,
//! and the data (exporting every solve).
use crate::ctx::{Ctx, spawn};
use crate::icon;
use crate::page::View;
use crate::press::{Look, press, switch};
use crate::shell;
use crate::spring::Spring;
use crate::theme::*;
use crate::ui::{self, tx};
use iced::widget::{Space, column, container, row};
use iced::{Alignment, Element, Length, Padding, Task};
use qbix_core::api::ApiError;
use qbix_core::store::User;
use qbix_core::{account, i18n, t, tf};

#[derive(Debug, Clone)]
pub enum Msg {
    Language(String),
    Mode(&'static str),
    Accent(&'static str),
    Inspection,
    HideRunning,
    Hold(u64),
    Phases(u8),
    RandomAuf,
    /// How the training's cases come: random, least, slowest, due.
    Order(&'static str),
    /// Handled by the app: installs the build the server offers.
    Update,
    Server(String),
    SaveServer,
    Username(String),
    SaveUsername,
    Renamed(Result<User, ApiError>),
    SignOut,
    SignedOut,
    AskDelete(bool),
    Delete,
    Deleted(Result<serde_json::Value, ApiError>),
    Export(&'static str),
    ImportPath(String),
    Import,
}

pub struct Page {
    import_path: String,
    server: Option<String>,
    username: Option<String>,
    error: Option<String>,
    confirm: Spring,
    confirming: bool,
}

impl Page {
    pub fn new() -> Self { Self { import_path: String::new(), server: None, username: None, error: None, confirm: Spring::smooth(0.0), confirming: false } }

    pub fn step_motion(&mut self, dt: f32) -> bool { self.confirm.step(dt) }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        match msg {
            Msg::Language(l) => {
                i18n::set_language(&l);
                ctx.store.settings.language = l;
                ctx.changed();
            }
            Msg::Mode(m) => {
                ctx.store.settings.set_pref("theme.mode", m);
                crate::theme::apply_settings(&ctx.store.settings);
                ctx.changed();
            }
            Msg::Accent(a) => {
                ctx.store.settings.set_pref("theme.accent", a);
                crate::theme::apply_settings(&ctx.store.settings);
                ctx.changed();
            }
            Msg::Inspection => {
                ctx.store.settings.inspection = !ctx.store.settings.inspection;
                ctx.changed();
            }
            Msg::HideRunning => {
                ctx.store.settings.hide_running = !ctx.store.settings.hide_running;
                ctx.changed();
            }
            Msg::Hold(ms) => {
                ctx.store.settings.hold_ms = ms;
                ctx.changed();
            }
            Msg::Phases(n) => {
                ctx.store.settings.set_pref("timer.phases", n.to_string());
                ctx.changed();
            }
            Msg::RandomAuf => {
                let off = ctx.store.settings.pref("training.auf") == Some("off");
                ctx.store.settings.set_pref("training.auf", if off { "on" } else { "off" });
                ctx.changed();
            }
            Msg::Order(o) => {
                ctx.store.settings.training_order = o.into();
                ctx.changed();
            }
            Msg::Update => {}
            Msg::Server(s) => self.server = Some(s),
            Msg::SaveServer => {
                if let Some(s) = self.server.take() {
                    let s = s.trim().trim_end_matches('/').to_string();
                    if s.starts_with("http://") || s.starts_with("https://") {
                        if ctx.store.signed_in() && s != ctx.store.settings.server {
                            ctx.store.sign_out();
                            ctx.toast(t("Signed out: the account lives on the other server"));
                        }
                        ctx.store.settings.server = s;
                        ctx.changed();
                    } else {
                        self.error = Some(t("A server's address starts with https://"));
                    }
                }
            }
            Msg::Username(s) => self.username = Some(s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(24).collect()),
            Msg::SaveUsername => {
                if let Some(name) = self.username.clone().filter(|n| n.len() >= 3) {
                    let api = ctx.api();
                    return Task::perform(spawn(move || account::set_username(&api, &name)), Msg::Renamed);
                }
            }
            Msg::Renamed(r) => match r {
                Ok(user) => {
                    self.username = None;
                    ctx.store.user = Some(user);
                    ctx.changed();
                    ctx.toast(t("Username changed"));
                }
                Err(e) => self.error = Some(e.message()),
            },
            Msg::SignOut => {
                let api = ctx.api();
                ctx.store.sign_out();
                ctx.sync = crate::ctx::SyncState::Local;
                ctx.changed();
                ctx.toast(t("Signed out"));
                return Task::perform(spawn(move || account::logout(&api)), |_| Msg::SignedOut);
            }
            Msg::SignedOut => {}
            Msg::AskDelete(on) => {
                self.confirming = on;
                self.confirm.to(on as u8 as f32);
            }
            Msg::Delete => {
                let api = ctx.api();
                self.confirming = false;
                self.confirm.to(0.0);
                return Task::perform(spawn(move || account::delete_account(&api)), Msg::Deleted);
            }
            Msg::Deleted(r) => match r {
                Ok(_) => {
                    ctx.store.sign_out();
                    ctx.sync = crate::ctx::SyncState::Local;
                    ctx.changed();
                    ctx.toast(t("Your account was deleted"));
                }
                Err(e) => self.error = Some(e.message()),
            },
            Msg::ImportPath(p) => self.import_path = p,
            Msg::Import => {
                let path = self.import_path.trim().trim_start_matches("file://").to_string();
                self.import_file(&path, ctx);
            }
            Msg::Export(kind) => match export(ctx, kind) {
                Ok(path) => ctx.toast(tf("Saved in {0}", &[&path])),
                Err(e) => ctx.toast(e),
            },
        }
        Task::none()
    }

    /// Reads another timer's export (or Qbix's) and adds its solves.
    pub fn import_file(&mut self, path: &str, ctx: &mut Ctx) {
        let text = match std::fs::read(path) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => return ctx.toast(e.to_string()),
        };
        let fallback = ctx.store.settings.context.event_id();
        match qbix_core::import::read(&text, &fallback) {
            Ok(import) => {
                let added = qbix_core::import::apply(&mut ctx.store, &import);
                ctx.changed();
                let skipped: usize = import.skipped.values().sum();
                ctx.toast(if skipped > 0 { tf("{0}: {1} solves imported, {2} left out", &[&import.app, &added, &skipped]) } else { tf("{0}: {1} solves imported", &[&import.app, &added]) });
                self.import_path.clear();
            }
            Err(e) => ctx.toast(e),
        }
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let s = &ctx.store.settings;
        // A setting whose control is too wide for the line's right: its title, what it says, the control under them.
        let stacked = |title: String, sub: Option<String>, control: Element<'a, Msg>| -> Element<'a, Msg> {
            let mut words = column![tx(title, 15.0, 500, ink())].spacing(1);
            if let Some(sub) = sub { words = words.push(tx(sub, 13.0, 400, ink3())) }
            column![container(column![words, control].spacing(8)).padding([10, 0]), ui::rule()].into()
        };
        let toggle = |title: &str, sub: &str, on: bool, m: Msg| -> Element<'a, Msg> { ui::line(t(title)).sub(t(sub)).right(switch(on, m)).into() };

        let server = self.server.clone().unwrap_or_else(|| s.server.clone());
        let server_line = stacked(t("Server"), Some(t("Where your account lives")), row![ui::field("https://", &server, Msg::Server).on_submit(Msg::SaveServer).width(Length::Fill), ui::button(Look::Soft, None, t("Use"), false).on_press_maybe(self.server.as_ref().map(|_| Msg::SaveServer))].spacing(8).align_y(Alignment::Center).into());
        let account = if ctx.store.signed_in() {
            let name = self.username.clone().unwrap_or_else(|| ctx.username());
            vec![
                stacked(t("Username"), None, row![ui::field(&t("Username"), &name, Msg::Username).on_submit(Msg::SaveUsername).width(Length::Fill), ui::button(Look::Soft, None, t("Change"), false).on_press_maybe(self.username.as_ref().filter(|n| n.len() >= 3).map(|_| Msg::SaveUsername))].spacing(8).align_y(Alignment::Center).into()),
                server_line,
                ui::line(t("Sign out")).sub(t("Your data stays on this device.")).right(ui::button(Look::Soft, Some(icon::LOG_OUT), t("Sign out"), true).on_press(Msg::SignOut)).into(),
                ui::line(t("Delete account")).sub(t("Removes your synced data, for good, on every device.")).right(ui::button(Look::Danger, None, t("Delete"), true).on_press(Msg::AskDelete(true))).into(),
            ]
        } else {
            vec![ui::line(t("Not signed in")).sub(t("Your solves stay on this device. Sign in from the profile to keep them everywhere.")).into(), server_line]
        };

        let mode = s.pref("theme.mode").unwrap_or("system");
        let accent = s.pref("theme.accent").unwrap_or("blue");
        // The accents, each a disc of its colour, the one in use ringed.
        let accents = row(crate::theme::ACCENTS.iter().enumerate().map(|(i, (id, name, _, _))| {
            let on = accent == *id || (i == 0 && !crate::theme::ACCENTS.iter().any(|a| a.0 == accent));
            let colour = crate::theme::swatch(id);
            let dot = container(Space::new()).width(18).height(18).style(move |_| container::Style { background: Some(colour.into()), border: iced::border::rounded(9), ..Default::default() });
            let ring = container(dot).width(28).height(28).center(28).style(move |_| container::Style { border: iced::Border { radius: 14.0.into(), width: if on { 1.5 } else { 0.0 }, color: ink() }, ..Default::default() });
            ui::hint(press(Look::Ghost, ring).width(28).height(28).radius(14.0).padding(0).on_press(Msg::Accent(id)), t(name), iced::widget::tooltip::Position::Top)
        }))
        .spacing(4);
        let appearance = vec![
            stacked(t("Language"), Some(t("Follows the system by default")), ui::pills(i18n::LANGUAGES.iter().map(|(id, name)| (name.to_string(), Msg::Language(id.to_string()), i18n::language() == *id)).collect())),
            ui::line(t("Mode")).right(ui::segments(crate::theme::MODES.iter().map(|(id, name)| (t(name), Msg::Mode(id), mode == *id)).collect())).into(),
            ui::line(t("Accent")).right(accents).into(),
        ];
        let phases = s.pref("timer.phases").unwrap_or("1").to_string();
        let timer = vec![
            toggle("WCA inspection", "15 s, +2 after 15 s, DNF after 17 s, beeps at 8 and 12 s", s.inspection, Msg::Inspection),
            toggle("Hide the time while solving", "The time shows once the solve is over", s.hide_running, Msg::HideRunning),
            ui::line(t("Hold before start")).right(ui::segments([0u64, 150, 300, 550].iter().map(|ms| (if *ms == 0 { "0".to_string() } else { format!("{:.2}", *ms as f64 / 1000.0) }, Msg::Hold(*ms), s.hold_ms == *ms)).collect())).into(),
            ui::line(t("Phases")).sub(t("Cross, F2L, LL…")).right(ui::segments((1u8..=4).map(|n| (n.to_string(), Msg::Phases(n), phases == n.to_string())).collect())).into(),
        ];
        let order = s.training_order.as_str();
        let training = vec![
            toggle("Random AUF", "Adds a random U turn before the case", s.pref("training.auf") != Some("off"), Msg::RandomAuf),
            stacked(t("Draw order"), None, ui::pills([("random", "Random"), ("least", "Least practised first"), ("slowest", "Slowest first"), ("due", "Due for review")].iter().map(|&(id, label)| (t(label), Msg::Order(id), order == id || (id == "random" && !["least", "slowest", "due"].contains(&order)))).collect())),
        ];
        let data = vec![
            ui::line(t("Export all solves")).sub(qbix_core::i18n::plural(ctx.store.solves.len(), "{0} solve", "{0} solves")).right(row![ui::button(Look::Soft, None, "CSV".into(), true).on_press(Msg::Export("csv")), ui::button(Look::Soft, None, "JSON".into(), true).on_press(Msg::Export("json"))].spacing(8)).into(),
            stacked(t("Import"), Some(format!("{}, Qbix", qbix_core::import::APPS.join(", "))), column![row![ui::field("/home/…/cstimer.txt", &self.import_path, Msg::ImportPath).on_submit(Msg::Import).width(Length::Fill), ui::button(Look::Soft, None, t("Import"), false).on_press_maybe((!self.import_path.trim().is_empty()).then_some(Msg::Import))].spacing(8).align_y(Alignment::Center), ui::small(t("Give the file's path, or drop it on the window. Duplicates are skipped and the sessions in the file are kept."))].spacing(8).into()),
        ];
        let about = vec![ui::line(t("Licences")).sub("Hanken Grotesk (OFL) · Lucide (ISC)".into()).into(), if ctx.update { ui::line(t("Version")).sub(t("A new version is available")).right(ui::button(Look::Primary, None, t("Update"), true).on_press(Msg::Update)).into() } else { ui::line(t("Version")).value(env!("CARGO_PKG_VERSION").to_string()).into() }];

        let mut left = column![ui::sec(t("Account"), None, ui::rows(account)), ui::sec(t("Appearance"), None, ui::rows(appearance)), ui::sec(t("Timer"), None, ui::rows(timer))].spacing(32);
        if let Some(e) = &self.error { left = left.push(tx(e.clone(), 13.0, 500, bad())) }
        let right = column![ui::sec(t("Training"), None, ui::rows(training)), ui::sec(t("Data"), None, ui::rows(data)), ui::sec(t("About"), None, ui::rows(about))].spacing(32);
        // Two equal columns on the desktop, a hairline between them; one after the other on a phone.
        let body: Element<'a, Msg> = if ctx.phone { ui::scroll(column![left, right].spacing(32).padding(Padding { right: 10.0, bottom: 16.0, ..Padding::ZERO })).height(Length::Fill).into() } else {
            row![ui::scroll(container(left).padding(Padding { top: 10.0, right: 16.0, bottom: 24.0, left: 0.0 })).height(Length::Fill), ui::pane(ui::scroll(container(right).padding(ui::PANE)).height(Length::Fill)).width(Length::Fill)].spacing(24).height(Length::Fill).into()
        };
        let mut view = View::new(t("Settings"), body);
        if self.confirm.value > 0.002 {
            let content = column![ui::h2(t("Delete your account?")), ui::body(t("Every solve, learned case and message goes, on every device. This cannot be undone.")), row![Space::new().width(Length::Fill), ui::button(Look::Soft, None, t("Cancel"), false).on_press(Msg::AskDelete(false)), ui::button(Look::Danger, None, t("Delete for good"), false).on_press(Msg::Delete)].spacing(8)].spacing(18);
            view.overlay = Some(shell::dialog(content, self.confirm.value, Msg::AskDelete(false), 460.0));
        }
        view
    }
}

/// Writes every solve to the Downloads folder (the data folder where there is none).
fn export(ctx: &Ctx, kind: &str) -> Result<String, String> {
    let dir = std::env::var_os("XDG_DOWNLOAD_DIR").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join("Downloads"))).filter(|d| d.is_dir()).unwrap_or_else(qbix_core::store::default_dir);
    let day = qbix_core::date::iso(qbix_core::store::now_ms() as i64)[..10].to_string();
    let path = dir.join(format!("qbix-{}-{day}.{kind}", ctx.username().to_lowercase()));
    let text = if kind == "json" {
        serde_json::to_string_pretty(&serde_json::json!({ "app": "Qbix", "sessions": ctx.store.sessions, "solves": ctx.store.solves })).map_err(|e| e.to_string())?
    } else {
        let mut out = String::from("date,puzzle,mode,scramble_type,time_ms,penalty,time,scramble,comment\n");
        for s in &ctx.store.solves {
            let q = |v: &str| format!("\"{}\"", v.replace('"', "\"\""));
            out.push_str(&format!("{},{},{},{},{},{},{},{},{}\n", s.created_at, s.puzzle_id, s.solve_mode, s.scramble_type, s.time_ms, serde_json::to_value(s.penalty).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(), qbix_core::time::fmt_solve(s.time_ms, s.penalty), q(s.scramble.as_deref().unwrap_or("")), q(s.comment.as_deref().unwrap_or(""))));
        }
        out
    };
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}
