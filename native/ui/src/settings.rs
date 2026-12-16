//! The settings: the account (its name, signing out, deleting it, the server), the language, the timer, the training,
//! and the data (exporting every solve).
use crate::ctx::{Ctx, spawn};
use crate::icon;
use crate::kit::{self, tx};
use crate::page::{View, piece};
use crate::press::{Look, W, press};
use crate::shell;
use crate::spring::Spring;
use crate::task::Task;
use crate::theme::*;
use egui::{Ui, vec2};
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
        let mut view = View::new(t("Settings"), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            // Two equal columns on the desktop, the second in its pane; one after the other on a phone.
            kit::split(ui, ctx.phone, "settings", 0.0, out, |ui, out| self.left(ui, ctx, out), |ui, out| self.right(ui, ctx, out));
        });
        if self.confirm.value > 0.002 {
            let m = self.confirm.value;
            view.overlay = Some(piece(move |ui, out| {
                shell::dialog(
                    ui,
                    m,
                    Msg::AskDelete(false),
                    460.0,
                    out,
                    |ui, _| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        kit::tx(ui, t("Delete your account?"), 19.0, 700, ink());
                        kit::tx(ui, t("Every solve, learned case and message goes, on every device. This cannot be undone."), 14.0, 400, ink2());
                    },
                    |ui, out| {
                        if kit::button(Look::Alarm, None, t("Delete for good"), false).height(36.0).radius(9.0).show(ui).clicked() { out.push(Msg::Delete) }
                        if kit::button(Look::Outline, None, t("Cancel"), false).height(36.0).radius(9.0).show(ui).clicked() { out.push(Msg::AskDelete(false)) }
                    },
                )
            }));
        }
        view
    }

    fn left(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let s = &ctx.store.settings;
        ui.spacing_mut().item_spacing.y = 32.0;
        kit::sec(ui, t("Account"), None, |ui| {
            kit::rows(ui, |ui| {
                if ctx.store.signed_in() {
                    let name = self.username.clone().unwrap_or_else(|| ctx.username());
                    let ready = self.username.as_ref().is_some_and(|n| n.len() >= 3);
                    stacked(ui, t("Username"), None, |ui| field_row(ui, &t("Username"), name, t("Change"), ready, Msg::Username, Msg::SaveUsername, out));
                    self.server_line(ui, ctx, out);
                    kit::line(t("Sign out")).sub(t("Your data stays on this device.")).right(|ui| if kit::button(Look::Soft, Some(icon::LOG_OUT), t("Sign out"), true).show(ui).clicked() { out.push(Msg::SignOut) }).show(ui);
                    kit::line(t("Delete account")).sub(t("Removes your synced data, for good, on every device.")).right(|ui| if kit::button(Look::Danger, None, t("Delete"), true).show(ui).clicked() { out.push(Msg::AskDelete(true)) }).show(ui);
                } else {
                    kit::line(t("Not signed in")).sub(t("Your solves stay on this device. Sign in from the profile to keep them everywhere.")).show(ui);
                    self.server_line(ui, ctx, out);
                }
            });
        });
        let mode = s.pref("theme.mode").unwrap_or("system");
        let accent = s.pref("theme.accent").unwrap_or("blue");
        kit::sec(ui, t("Appearance"), None, |ui| {
            kit::rows(ui, |ui| {
                stacked(ui, t("Language"), Some(t("Follows the system by default")), |ui| {
                    let items: Vec<(String, bool)> = i18n::LANGUAGES.iter().map(|(id, name)| (name.to_string(), i18n::language() == *id)).collect();
                    if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Language(i18n::LANGUAGES[i].0.to_string())) }
                });
                kit::line(t("Mode")).right(|ui| {
                    let items: Vec<(String, bool)> = crate::theme::MODES.iter().map(|(id, name)| (t(name), mode == *id)).collect();
                    if let Some(i) = kit::segments(ui, &items) { out.push(Msg::Mode(crate::theme::MODES[i].0)) }
                }).show(ui);
                // The accents, each a disc of its colour, the one in use ringed.
                kit::line(t("Accent")).right(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (i, (id, name, _, _)) in crate::theme::ACCENTS.iter().enumerate() {
                        let on = accent == *id || (i == 0 && !crate::theme::ACCENTS.iter().any(|a| a.0 == accent));
                        let colour = crate::theme::swatch(id);
                        let disc = crate::press::Bit::Paint(vec2(28.0, 28.0), Box::new(move |p: &egui::Painter, r: egui::Rect| {
                            p.circle_filled(r.center(), 9.0, colour);
                            if on { p.circle_stroke(r.center(), 13.25, egui::Stroke::new(1.5, ink())); }
                        }));
                        let r = press(Look::Ghost, vec![disc]).width(W::Fixed(28.0)).height(28.0).radius(14.0).padding(0.0, 0.0).id(("accent", i)).show(ui);
                        if kit::hint(r, t(name)).clicked() { out.push(Msg::Accent(id)) }
                    }
                }).show(ui);
            });
        });
        let phases = s.pref("timer.phases").unwrap_or("1").to_string();
        kit::sec(ui, t("Timer"), None, |ui| {
            kit::rows(ui, |ui| {
                toggle(ui, "WCA inspection", "15 s, +2 after 15 s, DNF after 17 s, beeps at 8 and 12 s", s.inspection, Msg::Inspection, out);
                toggle(ui, "Hide the time while solving", "The time shows once the solve is over", s.hide_running, Msg::HideRunning, out);
                kit::line(t("Hold before start")).right(|ui| {
                    let holds = [0u64, 150, 300, 550];
                    let items: Vec<(String, bool)> = holds.iter().map(|ms| (if *ms == 0 { "0".to_string() } else { format!("{:.2}", *ms as f64 / 1000.0) }, s.hold_ms == *ms)).collect();
                    if let Some(i) = kit::segments(ui, &items) { out.push(Msg::Hold(holds[i])) }
                }).show(ui);
                kit::line(t("Phases")).sub(t("Cross, F2L, LL…")).right(|ui| {
                    let items: Vec<(String, bool)> = (1u8..=4).map(|n| (n.to_string(), phases == n.to_string())).collect();
                    if let Some(i) = kit::segments(ui, &items) { out.push(Msg::Phases(i as u8 + 1)) }
                }).show(ui);
            });
        });
        if let Some(e) = &self.error { tx(ui, e.clone(), 13.0, 500, bad()); }
    }

    fn server_line(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let server = self.server.clone().unwrap_or_else(|| ctx.store.settings.server.clone());
        stacked(ui, t("Server"), Some(t("Where your account lives")), |ui| field_row(ui, "https://", server, t("Use"), self.server.is_some(), Msg::Server, Msg::SaveServer, out));
    }

    fn right(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let s = &ctx.store.settings;
        ui.spacing_mut().item_spacing.y = 32.0;
        let order = s.training_order.as_str();
        kit::sec(ui, t("Training"), None, |ui| {
            kit::rows(ui, |ui| {
                toggle(ui, "Random AUF", "Adds a random U turn before the case", s.pref("training.auf") != Some("off"), Msg::RandomAuf, out);
                stacked(ui, t("Draw order"), None, |ui| {
                    let orders = [("random", "Random"), ("least", "Least practised first"), ("slowest", "Slowest first"), ("due", "Due for review")];
                    let items: Vec<(String, bool)> = orders.iter().map(|&(id, label)| (t(label), order == id || (id == "random" && !["least", "slowest", "due"].contains(&order)))).collect();
                    if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Order(orders[i].0)) }
                });
            });
        });
        kit::sec(ui, t("Data"), None, |ui| {
            kit::rows(ui, |ui| {
                kit::line(t("Export all solves")).sub(qbix_core::i18n::plural(ctx.store.solves.len(), "{0} solve", "{0} solves")).right(|ui| {
                    if kit::button(Look::Soft, None, "CSV", true).show(ui).clicked() { out.push(Msg::Export("csv")) }
                    if kit::button(Look::Soft, None, "JSON", true).show(ui).clicked() { out.push(Msg::Export("json")) }
                }).show(ui);
                stacked(ui, t("Import"), Some(format!("{}, Qbix", qbix_core::import::APPS.join(", "))), |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    field_row(ui, "/home/…/cstimer.txt", self.import_path.clone(), t("Import"), !self.import_path.trim().is_empty(), Msg::ImportPath, Msg::Import, out);
                    kit::small(ui, t("Give the file's path, or drop it on the window. Duplicates are skipped and the sessions in the file are kept."));
                });
            });
        });
        kit::sec(ui, t("About"), None, |ui| {
            kit::rows(ui, |ui| {
                kit::line(t("Licences")).sub("Hanken Grotesk (OFL) · Lucide (ISC)").show(ui);
                if ctx.update {
                    kit::line(t("Version")).sub(t("A new version is available")).right(|ui| if kit::button(Look::Primary, None, t("Update"), true).show(ui).clicked() { out.push(Msg::Update) }).show(ui);
                } else {
                    // A served build says when it was made: what tells two of them apart.
                    let build = crate::ctx::build();
                    let made = if build > 0 { format!("{} · {}", env!("CARGO_PKG_VERSION"), qbix_core::date::with_time(build as i64 * 60_000)) } else { env!("CARGO_PKG_VERSION").to_string() };
                    kit::line(t("Version")).value(made).show(ui);
                }
            });
        });
    }
}

/// A setting whose control is too wide for the line's right, a card: its title, what it says, the control under them.
fn stacked(ui: &mut Ui, title: String, sub: Option<String>, control: impl FnOnce(&mut Ui)) {
    kit::panel(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            tx(ui, title, 15.0, 500, ink());
            if let Some(sub) = sub { tx(ui, sub, 13.0, 400, ink3()); }
        });
        control(ui);
    });
}

/// An on/off setting: chosen or not by its own look.
fn toggle(ui: &mut Ui, title: &str, sub: &str, on: bool, m: Msg, out: &mut Vec<Msg>) {
    if kit::option(ui, t(title), t(sub), on) { out.push(m) }
}

/// A field and the button that saves it (Enter does too).
#[allow(clippy::too_many_arguments)]
fn field_row(ui: &mut Ui, placeholder: &str, value: String, button: String, ready: bool, edit: fn(String) -> Msg, save: Msg, out: &mut Vec<Msg>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let mut text = value;
        let w = ui.available_width() - crate::press::galley(ui, button.clone(), 14.0, 600, ink(), f32::INFINITY).size().x - 32.0 - 8.0;
        let r = ui.allocate_ui(vec2(w, 40.0), |ui| kit::field(ui, placeholder, &mut text)).inner;
        if r.changed() { out.push(edit(text)) }
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { out.push(save.clone()) }
        if kit::button(Look::Soft, None, button, false).enabled(ready).show(ui).clicked() { out.push(save) }
    });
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
