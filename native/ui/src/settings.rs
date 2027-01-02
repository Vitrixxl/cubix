//! The settings: the account (its name, signing out, deleting it, the server), the language, the timer, the training,
//! and the data (exporting every solve).
use crate::ctx::{Ctx, Search, spawn};
use crate::icon;
use crate::kit::{self, tx};
use crate::page::{View, piece};
use crate::press::{Look, W};
use crate::shell;
use crate::spring::Spring;
use crate::task::Task;
use crate::theme::*;
use egui::{Ui, vec2};
use qbix_core::api::ApiError;
use qbix_core::store::{Store, User};
use qbix_core::{account, i18n, t, tf};

#[derive(Debug, Clone)]
pub enum Msg {
    Language(String),
    Mode(&'static str),
    Pair(&'static str),
    /// Handled by the app: installs the build the server offers; looks for one.
    Update,
    Look,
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
    /// The file explorer opened, to pick a file to import; then what was picked.
    Pick,
    Picked(Option<(String, Vec<u8>)>),
    /// What a file to import holds, once read; where the export was written.
    Read(Result<qbix_core::import::Import, String>),
    Exported(Result<String, String>),
}

pub struct Page {
    server: Option<String>,
    username: Option<String>,
    error: Option<String>,
    confirm: Spring,
    confirming: bool,
}

impl Page {
    pub fn new() -> Self { Self { server: None, username: None, error: None, confirm: Spring::dialog(0.0), confirming: false } }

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
            Msg::Pair(a) => {
                ctx.store.settings.set_pref("theme.pair", a);
                crate::theme::apply_settings(&ctx.store.settings);
                ctx.changed();
            }
            Msg::Update | Msg::Look => {}
            Msg::Server(s) => (self.server, self.error) = (Some(s), None),
            Msg::SaveServer => {
                if let Some(s) = &self.server {
                    let s = s.trim().trim_end_matches('/').to_string();
                    if s.starts_with("http://") || s.starts_with("https://") {
                        self.server = None;
                        if ctx.store.signed_in() && s != ctx.store.settings.server {
                            ctx.store.sign_out();
                            ctx.sync = crate::ctx::SyncState::Local;
                            ctx.toast(t("Signed out: the account lives on the other server"));
                        }
                        ctx.store.settings.server = s;
                        ctx.changed();
                    } else {
                        // What was written stays, to be put right.
                        self.error = Some(t("A server's address starts with https://"));
                    }
                }
            }
            Msg::Username(s) => (self.username, self.error) = (Some(s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(24).collect()), None),
            Msg::SaveUsername => {
                if let Some(name) = self.username.clone().filter(|n| n.len() >= 3) {
                    let api = ctx.api();
                    return Task::perform(spawn(move || account::set_username(&api, &name)), Msg::Renamed);
                }
            }
            Msg::Renamed(r) => match r {
                // Signed out of since: the account does not come back with its new name.
                Ok(_) if !ctx.store.signed_in() => {}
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
            // The dialog leaves as it is pressed again: once is enough.
            Msg::Delete if !self.confirming => {}
            Msg::Delete => {
                let api = ctx.api();
                self.confirming = false;
                self.confirm.to(0.0);
                return Task::perform(spawn(move || account::delete_account(&api)), Msg::Deleted);
            }
            Msg::Deleted(r) => match r {
                Ok(_) => {
                    ctx.store.forget();
                    ctx.sync = crate::ctx::SyncState::Local;
                    ctx.changed();
                    ctx.toast(t("Your account was deleted"));
                }
                Err(e) => self.error = Some(e.message()),
            },
            Msg::Pick => return Task::perform(crate::ctx::spawn(crate::system::pick_file), Msg::Picked),
            Msg::Picked(Some((_, bytes))) => return Self::import(ctx, move || Ok(bytes)),
            Msg::Picked(None) => {}
            Msg::Read(Ok(import)) => {
                let added = qbix_core::import::apply(&mut ctx.store, &import);
                ctx.changed();
                let skipped: usize = import.skipped.values().sum();
                ctx.toast(if skipped > 0 { tf("{0}: {1} solves imported, {2} left out", &[&import.app, &added, &skipped]) } else { tf("{0}: {1} solves imported", &[&import.app, &added]) });
            }
            // Thousands of solves take a while to write: a thread does it, from a copy.
            Msg::Export(kind) => {
                let (store, name) = (ctx.store.clone(), ctx.username());
                return Task::perform(spawn(move || export(&store, &name, kind)), Msg::Exported);
            }
            Msg::Exported(Ok(path)) => ctx.toast(tf("Saved in {0}", &[&path])),
            Msg::Exported(Err(e)) | Msg::Read(Err(e)) => ctx.toast(e),
        }
        Task::none()
    }

    /// Escape, or a phone's back: the question asked is left.
    pub fn escape(&mut self) {
        self.confirming = false;
        self.confirm.to(0.0);
    }

    /// Reads another timer's export (or Qbix's), away from the interface; its solves are added once it is read.
    pub fn import_file(&self, path: std::path::PathBuf, ctx: &Ctx) -> Task<Msg> { Self::import(ctx, move || std::fs::read(path).map_err(|e| e.to_string())) }

    fn import(ctx: &Ctx, bytes: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static) -> Task<Msg> {
        let fallback = ctx.store.settings.context.event_id();
        Task::perform(spawn(move || qbix_core::import::read(&String::from_utf8_lossy(&bytes()?), &fallback)), Msg::Read)
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let mut view = View::new(t("Settings"), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            // Two columns on the desktop, about as tall as each other; one after the other on a phone.
            let column = |parts: [fn(&Self, &mut Ui, &Ctx, &mut Vec<Msg>); 2]| move |ui: &mut Ui, out: &mut Vec<Msg>| {
                ui.spacing_mut().item_spacing.y = if ctx.phone { 32.0 } else { 28.0 };
                for part in parts { part(self, ui, ctx, out) }
            };
            let [first, second] = if ctx.phone { [[Self::looks as _, Self::account as _], [Self::data as _, Self::about as _]] } else { [[Self::looks as _, Self::data as _], [Self::account as _, Self::about as _]] };
            kit::split(ui, ctx.phone, "settings", 0.0, out, column(first), column(second));
        });
        if self.confirm.value > 0.002 {
            let m = self.confirm.value;
            view.overlay = Some(piece(move |ui, out| {
                shell::confirm(
                    ui,
                    ctx.phone,
                    m,
                    t("Delete your account?"),
                    t("Every solve, learned case and message goes, on every device. This cannot be undone."),
                    t("Delete for good"),
                    Msg::Delete,
                    Msg::AskDelete(false),
                    out,
                )
            }));
        }
        view
    }

    fn looks(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let s = &ctx.store.settings;
        let mode = s.pref("theme.mode").unwrap_or("system");
        let pair = s.pref("theme.pair").unwrap_or("");
        kit::sec(ui, t("Appearance"), None, |ui| {
            kit::rows(ui, |ui| {
                stacked(ui, t("Language"), Some(t("Follows the system by default")), |ui| {
                    let items: Vec<(String, bool)> = i18n::LANGUAGES.iter().map(|(id, name)| (name.to_string(), i18n::language() == *id)).collect();
                    if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Language(i18n::LANGUAGES[i].0.to_string())) }
                });
                let mut modes = |ui: &mut Ui, fill: bool| {
                    let items: Vec<(String, bool)> = crate::theme::MODES.iter().map(|(id, name)| (t(name), mode == *id)).collect();
                    if let Some(i) = kit::segments_of(ui, &items, fill) { out.push(Msg::Mode(crate::theme::MODES[i].0)) }
                };
                // Beside its name where there is room for both, under it on a phone.
                if ctx.phone { stacked(ui, t("Mode"), None, |ui| modes(ui, true)) } else { kit::line(t("Mode")).right(|ui| modes(ui, false)).show(ui); }
                stacked(ui, t("Colours"), None, |ui| mixes(ui, pair, out));
            });
        });
    }

    fn account(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        kit::sec(ui, t("Account"), None, |ui| {
            kit::rows(ui, |ui| {
                if ctx.store.signed_in() {
                    let name = self.username.clone().unwrap_or_else(|| ctx.username());
                    let ready = self.username.as_ref().is_some_and(|n| n.len() >= 3);
                    stacked(ui, t("Username"), None, |ui| field_row(ui, &t("Username"), name, t("Change"), ready, Msg::Username, Msg::SaveUsername, out));
                    self.server_line(ui, ctx, out);
                    kit::line(t("Sign out")).sub(t("Your data stays in your account.")).right(|ui| if kit::button(Look::Soft, Some(icon::LOG_OUT), t("Sign out"), true).show(ui).clicked() { out.push(Msg::SignOut) }).show(ui);
                    kit::line(t("Delete account")).sub(t("Removes your synced data, for good, on every device.")).right(|ui| if kit::button(Look::Danger, None, t("Delete"), true).show(ui).clicked() { out.push(Msg::AskDelete(true)) }).show(ui);
                } else {
                    kit::line(t("Not signed in")).sub(t("Your solves stay on this device. Sign in from the profile to keep them everywhere.")).show(ui);
                    self.server_line(ui, ctx, out);
                }
            });
            if let Some(e) = &self.error { tx(ui, e.clone(), 13.0, 500, bad()); }
        });
    }

    fn server_line(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let server = self.server.clone().unwrap_or_else(|| ctx.store.settings.server.clone());
        stacked(ui, t("Server"), Some(t("Where your account lives")), |ui| field_row(ui, "https://", server, t("Use"), self.server.is_some(), Msg::Server, Msg::SaveServer, out));
    }

    fn data(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        kit::sec(ui, t("Data"), None, |ui| {
            kit::rows(ui, |ui| {
                kit::line(t("Export all solves")).sub(qbix_core::i18n::plural(ctx.store.solves.len(), "{0} solve", "{0} solves")).right(|ui| {
                    if kit::button(Look::Soft, None, "CSV", true).show(ui).clicked() { out.push(Msg::Export("csv")) }
                    if kit::button(Look::Soft, None, "JSON", true).show(ui).clicked() { out.push(Msg::Export("json")) }
                }).show(ui);
                stacked(ui, t("Import"), Some(format!("{}, Qbix", qbix_core::import::APPS.join(", "))), |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    if kit::button(Look::Primary, Some(icon::UPLOAD), t("Choose a file"), false).width(W::Fill).show(ui).clicked() { out.push(Msg::Pick) }
                    kit::small(ui, t(if ctx.phone { "Duplicates are skipped and the sessions in the file are kept." } else { "Or drop it on the window. Duplicates are skipped and the sessions in the file are kept." }));
                });
            });
        });
    }

    fn about(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        kit::sec(ui, t("About"), None, |ui| {
            kit::rows(ui, |ui| {
                kit::line(t("Licences")).sub("Onest, Noto Emoji (OFL) · Lucide (ISC)").show(ui);
                let (number, build) = (env!("CARGO_PKG_VERSION"), crate::system::build());
                // A served build says when it was made: what tells two of them apart.
                let made = || format!("{number} · {}", qbix_core::date::with_time(build as i64 * 60_000));
                if !ctx.served && ctx.update.is_none() {
                    // One that a package brought is the system's to update.
                    if build > 0 { kit::line(t("Version")).sub(t("Updated with your system")).value(made()).show(ui) } else { kit::line(t("Version")).value(number).show(ui) };
                    return;
                }
                let said = match (ctx.update, ctx.search) {
                    (Some(u), _) => u.coming().map_or_else(|| t(u.told()), |coming| format!("{} {coming} %", t("Downloading the update…"))),
                    (_, Search::Newest) => t("You have the latest version"),
                    (_, Search::Lost) => t("The site does not answer, try again"),
                    (_, Search::Failed) if crate::system::stuck() => t(crate::REOPEN),
                    (_, Search::Failed) => match crate::system::locked() {
                        Some(folder) => format!("{} {}", t("Qbix may not write in its folder. Allow it to, then try again:"), folder.display()),
                        None => t("The update could not be installed"),
                    },
                    _ => made(),
                };
                stacked(ui, t("Version"), Some(said), |ui| {
                    let whole = |b: crate::press::Press, ui: &mut Ui| b.width(W::Fill).show(ui).clicked();
                    match ctx.update {
                        // As tall as the button it stands for.
                        Some(u) if u.coming().is_some() => {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.add_space(16.0);
                            kit::bar(ui, f32::from(u.coming().unwrap_or(0)) / 100.0, acc(), 8.0);
                            ui.add_space(16.0);
                        }
                        Some(u) => if whole(kit::button(Look::Primary, None, t(u.action()), false), ui) { out.push(Msg::Update) },
                        None if ctx.search == Search::Asking => { whole(kit::at_work(ui, icon::REFRESH, t("Searching…")), ui); }
                        None => if whole(kit::button(Look::Soft, Some(icon::REFRESH), t("Look for an update"), false), ui) { out.push(Msg::Look) },
                    }
                });
            });
        });
    }
}

/// The mixes, each a page in small: its ground, the colour that stands on it, a pair of the first two layers as a case
/// draws it; the one in use framed, its name on its colour.
fn mixes(ui: &mut Ui, pair: &str, out: &mut Vec<Msg>) {
    let gap = 10.0;
    // As many a row as leave each room for its name, their rows all full.
    let per = [6, 4].into_iter().find(|&n| (ui.available_width() + gap) / n as f32 - gap >= 92.0).unwrap_or(3);
    let w = (ui.available_width() - gap * (per - 1) as f32) / per as f32;
    ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
    for chunk in crate::theme::MIXES.chunks(per) {
        ui.horizontal(|ui| for one in chunk {
            let on = crate::theme::mix_of(pair).id == one.id;
            let Duo { ground, colour, on: written, .. } = one.duo(is_dark());
            let (rect, r) = ui.allocate_exact_size(egui::vec2(w, w * if kit::phone() { 0.94 } else { 0.88 }), egui::Sense::click());
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, t(one.name)));
            let (_, down) = crate::press::springs(ui, r.id, false, r.is_pointer_button_down_on());
            let k = kit::glide(ui.ctx(), r.id.with("on"), on as u8 as f32, Some(on as u8 as f32), crate::spring::Spring::smooth).clamp(0.0, 1.0);
            let at = rect.shrink(3.0 + 3.0 * k + 1.5 * down);
            let p = ui.painter();
            let r_at = crate::shape::round(at.width().min(at.height())) * 0.8;
            if k > 0.01 { p.rect_stroke(rect.shrink(1.0), crate::surface::radius(r_at + 5.0), egui::Stroke::new(2.5, crate::theme::fade(ink(), k)), egui::StrokeKind::Inside); }
            // Its colour rises when it is chosen. The two are one tile cut in two: alone, the
            // colour is too low to have corners as round, and would lie over the frame.
            let edge = egui::emath::GuiRounding::round_to_pixels(at.bottom() - at.height() * (0.36 + 0.1 * k), ui.pixels_per_point());
            for (from, to, c) in [(at.top() - 1.0, edge, ground), (edge, at.bottom() + 1.0, colour)] {
                let half = egui::Rect::from_min_max(egui::pos2(at.left() - 1.0, from), egui::pos2(at.right() + 1.0, to));
                p.with_clip_rect(half.intersect(p.clip_rect())).rect_filled(at, crate::surface::radius(r_at), c);
            }
            // The three lie on the deep ground, by day too: white would be lost on a pale one.
            let tile = (edge - at.top()) * 0.3;
            let plate = egui::Rect::from_center_size(egui::pos2(at.center().x, (at.top() + edge) / 2.0), egui::vec2(3.0 * tile + 6.0, tile)).expand(tile * 0.26);
            p.rect_filled(plate, tile * 0.44, one.duo(true).ground);
            for (n, c) in [crate::cube3d::CASE[1], crate::cube3d::CASE[2], crate::cube3d::CASE[4]].into_iter().enumerate() {
                let centre = egui::pos2(at.center().x + (n as f32 - 1.0) * (tile + 3.0), (at.top() + edge) / 2.0);
                p.rect_filled(egui::Rect::from_center_size(centre, egui::vec2(tile, tile)), tile * 0.24, c);
            }
            let words = crate::press::galley1(ui, t(one.name), 13.0, 600, written, at.width() - 8.0);
            ui.painter().galley(egui::pos2(at.center().x - words.size().x / 2.0, (edge + at.bottom()) / 2.0 - words.size().y / 2.0), words, egui::Color32::WHITE);
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { out.push(Msg::Pair(one.id)) }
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
fn export(store: &Store, name: &str, kind: &str) -> Result<String, String> {
    let dir = std::env::var_os("XDG_DOWNLOAD_DIR").map(std::path::PathBuf::from).or_else(|| std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(|h| std::path::Path::new(&h).join("Downloads"))).filter(|d| d.is_dir()).unwrap_or_else(qbix_core::store::default_dir);
    let day = qbix_core::date::iso(qbix_core::store::now_ms() as i64)[..10].to_string();
    let path = dir.join(format!("qbix-{}-{day}.{kind}", name.to_lowercase()));
    let text = if kind == "json" {
        serde_json::to_string_pretty(&serde_json::json!({ "app": "Qbix", "sessions": store.sessions, "solves": store.solves })).map_err(|e| e.to_string())?
    } else {
        let mut out = String::from("date,puzzle,mode,scramble_type,time_ms,penalty,time,scramble,comment\n");
        for s in &store.solves {
            let q = |v: &str| format!("\"{}\"", v.replace('"', "\"\""));
            out.push_str(&format!("{},{},{},{},{},{},{},{},{}\n", s.created_at, s.puzzle_id, s.solve_mode, s.scramble_type, s.time_ms, serde_json::to_value(s.penalty).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(), qbix_core::time::fmt_solve(s.time_ms, s.penalty), q(s.scramble.as_deref().unwrap_or("")), q(s.comment.as_deref().unwrap_or(""))));
        }
        out
    };
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_in() -> Ctx {
        let mut store = Store::memory();
        store.settings.server = "http://127.0.0.1:9".into();
        (store.user, store.token) = (Some(user("one")), Some("t".into()));
        Ctx::new(store)
    }

    fn user(name: &str) -> User { User { id: "1".into(), username: name.into(), is_guest: false, created_at: String::new(), wca_id: None } }

    #[test]
    fn an_address_badly_written_stays_to_be_put_right() {
        let (mut ctx, mut page) = (signed_in(), Page::new());
        let _ = page.update(Msg::Server("example.test".into()), &mut ctx);
        let _ = page.update(Msg::SaveServer, &mut ctx);
        assert!(page.server.as_deref() == Some("example.test") && page.error.is_some() && ctx.store.signed_in());
        // Another server: signed out, nothing is said to be synced any more.
        ctx.sync = crate::ctx::SyncState::Syncing;
        let _ = page.update(Msg::Server(" http://127.0.0.1:8/ ".into()), &mut ctx);
        let _ = page.update(Msg::SaveServer, &mut ctx);
        assert!(page.server.is_none() && page.error.is_none() && ctx.store.settings.server == "http://127.0.0.1:8" && !ctx.store.signed_in());
        assert!(ctx.sync == crate::ctx::SyncState::Local);
    }

    #[test]
    fn an_account_is_deleted_once_and_does_not_come_back_renamed() {
        let (mut ctx, mut page) = (signed_in(), Page::new());
        let _ = page.update(Msg::AskDelete(true), &mut ctx);
        assert_eq!(page.update(Msg::Delete, &mut ctx).0.len(), 1);
        assert!(page.update(Msg::Delete, &mut ctx).0.is_empty());
        ctx.store.sign_out();
        let _ = page.update(Msg::Renamed(Ok(user("two"))), &mut ctx);
        assert!(ctx.store.user.is_none());
    }
}
