//! The guides (src/client/lib/guides.ts, exported to core/data/guides.json): their list on the left, the one open on
//! the right, in the interface's language.
use crate::ctx::Ctx;
use crate::icon;
use crate::kit::{self, tx};
use crate::page::{View, piece};
use crate::press::{Bit, Look, W, press};
use crate::task::Task;
use crate::theme::*;
use egui::{Margin, Ui, vec2};
use qbix_core::t;
use serde::Deserialize;
use serde_json::Value;
use std::sync::OnceLock;

#[derive(Deserialize)]
struct Guide {
    id: String,
    name: String,
    heading: String,
    blocks: Vec<Value>,
}

fn guides() -> &'static [Guide] {
    static G: OnceLock<Vec<Guide>> = OnceLock::new();
    G.get_or_init(|| serde_json::from_str(include_str!("../../core/data/guides.json")).unwrap_or_default())
}

#[derive(Debug, Clone)]
pub enum Msg {
    Open(String),
    /// Words looked for in the guides' text.
    Query(String),
    /// A phone: back to the list of guides.
    Back,
}

pub struct Page {
    open: String,
    /// A phone: a guide is open over the list.
    reading: bool,
    query: String,
}

impl Page {
    // QBIX_QUERY looks for words from the start, for the captures.
    pub fn new() -> Self { Self { open: "overviewGuide".into(), reading: false, query: std::env::var("QBIX_QUERY").unwrap_or_default() } }

    pub fn update(&mut self, msg: Msg, _ctx: &mut Ctx) -> Task<Msg> {
        match msg {
            Msg::Open(id) => {
                self.open = id;
                self.reading = true;
            }
            Msg::Query(q) => self.query = q,
            Msg::Back => self.reading = false,
        }
        Task::none()
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let phone = ctx.phone;
        // The guides, a line each: the one open marked on the desktop, where it shows beside the list.
        // Over it, a field looking for words in their text: while it has some, the passages found take the list's place.
        let query = self.query.trim();
        let list = move |ui: &mut Ui, out: &mut Vec<Msg>| {
            ui.spacing_mut().item_spacing.y = 14.0;
            let mut q = self.query.clone();
            if kit::field(ui, &t("Search the guides"), &mut q).changed() { out.push(Msg::Query(q)) }
            if !query.is_empty() {
                let found = found(query);
                if found.is_empty() { kit::small(ui, qbix_core::tf("Nothing in the guides for “{0}”", &[&query])); }
                kit::column(ui, 8.0, |ui| {
                    for (i, (g, passage)) in found.into_iter().enumerate() {
                        if result(ui, i, &t(&g.name), &passage, query) { out.push(Msg::Open(g.id.clone())) }
                    }
                });
                return;
            }
            kit::small(ui, qbix_core::i18n::plural(guides().len(), "{0} guide, in the language of the app.", "{0} guides, in the language of the app."));
            kit::rows(ui, |ui| {
                let mut entries: Vec<(&str, String)> = guides().iter().map(|g| (g.id.as_str(), t(&g.name))).collect();
                if !phone { entries.push(("shortcuts", t("Keyboard shortcuts"))) }
                for (id, name) in entries {
                    let mut line = kit::line(name).on(true);
                    if id == self.open && !phone { line = line.right(|ui| { kit::icon_label(ui, icon::CHECK, 14.0, ink3()); }) }
                    if line.show(ui) { out.push(Msg::Open(id.to_string())) }
                }
            });
        };
        let content = move |ui: &mut Ui| {
            kit::scroll(ui, "guide", |ui| {
                egui::Frame::new().inner_margin(Margin { right: 16, bottom: 30, ..Margin::ZERO }).show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(620.0));
                    if self.open == "shortcuts" {
                        ui.spacing_mut().item_spacing.y = 16.0;
                        kit::h2(ui, t("Keyboard shortcuts"));
                        kit::rows(ui, |ui| {
                            for (k, what) in [("Space", "Hold, then release to start"), ("Any key", "Stop the solve"), ("Esc", "Cancel a hold, close a panel or a menu"), ("Ctrl Z", "Bring back a deleted solve"), ("S", "Open or close the session"), ("E", "Choose the puzzle"), ("N", "New scramble (in the training: the next case)"), ("H", "Show the case and its algorithm (training)")] {
                                kit::line(t(what)).right(move |ui| { kit::kbd(ui, t(k)); }).show(ui);
                            }
                        });
                        return;
                    }
                    match guides().iter().find(|g| g.id == self.open).or(guides().first()) {
                        Some(g) => {
                            ui.spacing_mut().item_spacing.y = 12.0;
                            kit::h2(ui, t(&g.heading));
                            // The passage looked for brought into view once, when the guide opens on it.
                            let mut jump = !query.is_empty() && ui.data(|d| d.get_temp::<(String, String)>(egui::Id::unique("help-jumped"))) != Some((g.id.clone(), query.to_string()));
                            for b in &g.blocks {
                                if block(ui, b, query) && jump {
                                    ui.scroll_to_cursor(Some(egui::Align::Center));
                                    ui.data_mut(|d| d.insert_temp(egui::Id::unique("help-jumped"), (g.id.clone(), query.to_string())));
                                    jump = false;
                                }
                            }
                        }
                        None => {
                            kit::small(ui, t("No guide"));
                        }
                    }
                });
            });
        };
        if phone {
            // A phone shows the list, then the guide alone, with its way back.
            if !self.reading { return View::new(t("Help"), move |ui: &mut Ui, out: &mut Vec<Msg>| kit::scroll(ui, "guides", |ui| list(ui, out))) }
            let mut view = View::new(t("Help"), move |ui: &mut Ui, _: &mut Vec<Msg>| content(ui));
            view.lead = Some(piece(|ui, out| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if press(Look::Ghost, vec![Bit::Icon(icon::BACK, 18.0, ink3())]).width(W::Fixed(36.0)).height(36.0).radius(9.0).padding(0.0, 0.0).show(ui).clicked() { out.push(Msg::Back) }
                kit::tx1(ui, t("Help"), 24.0, 600, ink());
            }));
            return view;
        }
        View::new(t("Help"), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            let room = kit::rest(ui);
            let pane = egui::Rect::from_min_size(room.min, vec2(340.0, room.height()));
            crate::surface::fill(ui.painter(), pane, 20.0, sunken());
            kit::place(ui, pane, egui::Align::Min, |ui| kit::scroll(ui, "guides", |ui| egui::Frame::new().inner_margin(Margin { top: 16, right: 10, bottom: 16, left: 14 }).show(ui, |ui| list(ui, out))));
            kit::place(ui, egui::Rect::from_min_max(egui::pos2(pane.right() + 32.0, room.top() + 10.0), room.max), egui::Align::Min, content);
        })
    }
}

fn inline(parts: &[Value]) -> String {
    parts
        .iter()
        .map(|p| match p {
            Value::String(s) => t(s),
            Value::Object(o) => o.get("text").or(o.get("strong")).and_then(Value::as_str).map(t).unwrap_or_default(),
            _ => String::new(),
        })
        .collect()
}

/// Where `q` is in `s`, case aside, as char indices.
fn spots(s: &str, q: &str) -> Vec<usize> {
    let low = |s: &str| s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect::<Vec<char>>();
    let (s, q) = (low(s), low(q));
    if q.is_empty() || q.len() > s.len() { return vec![] }
    (0..=s.len() - q.len()).filter(|&i| s[i..i + q.len()] == q[..]).collect()
}

/// `s` laid out at `size`, what matches `q` on the accent.
fn marked(s: &str, q: &str, size: f32, colour: Color, width: f32) -> egui::text::LayoutJob {
    let chars: Vec<char> = s.chars().collect();
    let n = q.chars().count();
    let mut job = egui::text::LayoutJob { wrap: egui::text::TextWrapping { max_width: width, ..Default::default() }, ..Default::default() };
    let plain = egui::TextFormat { font_id: egui::FontId::new(size, text(400)), color: colour.into(), line_height: Some(size * 1.6), ..Default::default() };
    let lit = egui::TextFormat { font_id: egui::FontId::new(size, text(600)), color: acc_ink().into(), background: fade(acc(), 0.18).into(), ..plain.clone() };
    let mut at = 0;
    for i in spots(s, q) {
        if i < at { continue }
        job.append(&chars[at..i].iter().collect::<String>(), 0.0, plain.clone());
        job.append(&chars[i..i + n].iter().collect::<String>(), 0.0, lit.clone());
        at = i + n;
    }
    job.append(&chars[at..].iter().collect::<String>(), 0.0, plain);
    job
}

/// A paragraph; true when it holds what is looked for.
fn paragraph(ui: &mut Ui, s: String, q: &str) -> bool {
    let job = marked(&s, q, 16.0, mix(ink(), ink3(), 0.25), ui.available_width());
    ui.add(egui::Label::new(job).selectable(false));
    !q.is_empty() && !spots(&s, q).is_empty()
}

/// Every passage of a guide, in the interface's language.
fn passages(g: &Guide) -> Vec<String> {
    let mut all = vec![];
    for b in &g.blocks {
        if let Some(h) = b.get("h").and_then(Value::as_str) { all.push(t(h)) }
        if let Some(p) = b.get("p").and_then(Value::as_array) { all.push(inline(p)) }
        if let Some(items) = b.get("ol").and_then(Value::as_array) { all.extend(items.iter().map(|s| t(s.as_str().unwrap_or("")))) }
        if let (Some(q), Some(a)) = (b.get("q").and_then(Value::as_str), b.get("a").and_then(Value::as_str)) { all.extend([t(q), t(a)]) }
        if let Some(cards) = b.get("cards").and_then(Value::as_array) {
            for c in cards { all.extend(["h", "p"].map(|k| t(c.get(k).and_then(Value::as_str).unwrap_or("")))) }
        }
    }
    all
}

/// The passages holding `q`, each cut around its first match, with their guide; at most 40.
fn found(q: &str) -> Vec<(&'static Guide, String)> {
    let mut out = vec![];
    for g in guides() {
        for p in passages(g) {
            let Some(&i) = spots(&p, q).first() else { continue };
            let chars: Vec<char> = p.chars().collect();
            let start = chars[..i.saturating_sub(40)].iter().rposition(|c| *c == ' ').map_or(0, |s| s + 1);
            let start = if i < 40 { 0 } else { start };
            let end = (i + q.chars().count() + 110).min(chars.len());
            let end = if end == chars.len() { end } else { chars[..end].iter().rposition(|c| *c == ' ').filter(|&e| e > i).unwrap_or(end) };
            let cut: String = chars[start..end].iter().collect();
            out.push((g, format!("{}{cut}{}", if start > 0 { "…" } else { "" }, if end < chars.len() { "…" } else { "" })));
            if out.len() == 40 { return out }
        }
    }
    out
}

/// The guides whose text holds `q`: their id and their name.
pub fn matching(q: &str) -> Vec<(String, String)> {
    guides().iter().filter(|g| t(&g.name).to_lowercase().contains(&q.to_lowercase()) || passages(g).iter().any(|p| !spots(p, q).is_empty())).map(|g| (g.id.clone(), t(&g.name))).collect()
}

/// A passage found, in its card under its guide's name; true when pressed.
fn result(ui: &mut Ui, i: usize, guide: &str, passage: &str, q: &str) -> bool {
    let under = ui.painter().add(egui::Shape::Noop);
    let inner = egui::Frame::new().inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        tx(ui, guide.to_string(), 13.0, 600, ink3());
        let job = marked(passage, q, 15.0, ink2(), ui.available_width());
        ui.add(egui::Label::new(job).selectable(false));
    });
    let r = ui.interact(inner.response.rect, egui::Id::unique(("help-found", i)), egui::Sense::click());
    let fill = if r.is_pointer_button_down_on() { mix(sunken(), ink(), 0.08) } else if r.hovered() { mix(sunken(), ink(), 0.04) } else { sunken() };
    ui.painter().set(under, egui::epaint::RectShape::new(inner.response.rect, 12.0, fill, egui::Stroke::new(1.0, line()), egui::StrokeKind::Inside));
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A block of a guide; true when it holds what is looked for.
fn block(ui: &mut Ui, b: &Value, q: &str) -> bool {
    if let Some(h) = b.get("h").and_then(Value::as_str) {
        ui.add_space(16.0);
        tx(ui, t(h), 17.0, 600, ink());
        return !q.is_empty() && !spots(&t(h), q).is_empty();
    }
    if let Some(p) = b.get("p").and_then(Value::as_array) { return paragraph(ui, inline(p), q) }
    let mut hit = false;
    if let Some(items) = b.get("ol").and_then(Value::as_array) {
        kit::column(ui, 10.0, |ui| {
            for (i, s) in items.iter().enumerate() {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    ui.allocate_ui(vec2(22.0, 20.0), |ui| tx(ui, format!("{}.", i + 1), 16.0, 400, ink3()));
                    ui.vertical(|ui| hit |= paragraph(ui, t(s.as_str().unwrap_or("")), q));
                });
            }
        });
        return hit;
    }
    if let (Some(qq), Some(a)) = (b.get("q").and_then(Value::as_str), b.get("a").and_then(Value::as_str)) {
        kit::column(ui, 4.0, |ui| {
            tx(ui, t(qq), 16.0, 600, ink());
            hit |= paragraph(ui, t(a), q);
        });
        return hit;
    }
    if let Some(cards) = b.get("cards").and_then(Value::as_array) {
        kit::column(ui, 14.0, |ui| {
            for c in cards {
                kit::column(ui, 4.0, |ui| {
                    tx(ui, t(c.get("h").and_then(Value::as_str).unwrap_or("")), 16.0, 600, ink());
                    hit |= paragraph(ui, t(c.get("p").and_then(Value::as_str).unwrap_or("")), q);
                });
            }
        });
    }
    hit
}
