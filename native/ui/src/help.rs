//! The guides (src/client/lib/guides.ts, exported to core/data/guides.json): their list on the left, the one open on
//! the right, in the interface's language. A phone has the list, then the guide.
use crate::ctx::{Ctx, Memo};
use crate::icon;
use crate::kit::{self, tx};
use crate::page::{View, piece};
use crate::press::{Bit, Look, W, press};
use crate::spring::Spring;
use crate::task::Task;
use crate::theme::*;
use crate::words;
use egui::{Id, Margin, Rect, Ui, UiBuilder, pos2, vec2};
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
    /// How many guides were opened, the one before with where it was as it was left (in heights of the page), and
    /// where the one open comes from: 1 from under it, -1 from over it.
    turns: u32,
    left: Option<String>,
    way: f32,
    /// A phone: a guide is open over the list.
    reading: bool,
    query: String,
    /// The last words looked for, which stay while the list comes back.
    sought: String,
    found: Memo<(String, &'static str), Vec<(&'static Guide, String)>>,
}

const SHORTCUTS: &str = "shortcuts";
/// The least a column of text is wide, the most, and what is between two.
const COLUMN: f32 = 440.0;
const WIDEST: f32 = 620.0;
const BETWEEN: f32 = 56.0;

impl Page {
    // QBIX_QUERY looks for words from the start, for the captures.
    pub fn new() -> Self {
        let query = std::env::var("QBIX_QUERY").unwrap_or_default();
        Self { open: "overviewGuide".into(), turns: 0, left: None, way: 1.0, reading: false, sought: query.clone(), query, found: Default::default() }
    }

    pub fn update(&mut self, msg: Msg, _ctx: &mut Ctx) -> Task<Msg> {
        match msg {
            Msg::Open(id) => {
                if id != self.open {
                    let place = |id: &str| guides().iter().position(|g| g.id == id).unwrap_or(usize::MAX);
                    self.way = if place(&id) > place(&self.open) { 1.0 } else { -1.0 };
                    self.left = Some(std::mem::replace(&mut self.open, id));
                    self.turns += 1;
                }
                self.reading = true;
            }
            Msg::Query(q) => {
                if !q.trim().is_empty() { self.sought = q.clone() }
                self.query = q
            }
            Msg::Back => self.reading = false,
        }
        Task::none()
    }

    /// Escape, or a phone's back: the list of guides.
    pub fn escape(&mut self) { self.reading = false }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        if ctx.phone {
            // A phone shows the list, then the guide alone, a screen deeper, with its way back.
            if !self.reading { return View::new(t("Help"), move |ui: &mut Ui, out: &mut Vec<Msg>| kit::scroll(ui, "guides", |ui| self.list(ui, ctx, out))) }
            let mut view = View::new(t("Help"), move |ui: &mut Ui, _: &mut Vec<Msg>| self.guide(ui, &self.open, self.turns));
            view.depth = 1;
            view.lead = Some(piece(|ui, out| {
                ui.spacing_mut().item_spacing.x = 4.0;
                // The arrow itself on the page's margin.
                ui.add_space(-12.0);
                if press(Look::Ghost, vec![Bit::Icon(icon::BACK, 20.0, ink())]).width(W::Fixed(44.0)).height(44.0).radius(12.0).padding(0.0, 0.0).show(ui).clicked() { out.push(Msg::Back) }
                // Whole, in the size it has room for.
                let name = guides().iter().find(|g| g.id == self.open).map_or_else(|| t("Help"), |g| t(&g.name));
                let of = |size: f32| crate::press::galley(ui, name.clone(), size, 600, ink(), f32::INFINITY);
                let words = of((24.0 * ui.available_width() / of(24.0).size().x).min(24.0));
                let (rect, _) = ui.allocate_exact_size(words.size(), egui::Sense::hover());
                ui.painter().galley(rect.min, words, egui::Color32::WHITE);
            }));
            return view;
        }
        View::new(t("Help"), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            let room = kit::rest(ui);
            let pane = Rect::from_min_size(room.min, vec2(330.0_f32.min(room.width() * 0.42), room.height()));
            kit::place(ui, pane, egui::Align::Min, |ui| kit::scroll(ui, "guides", |ui| egui::Frame::new().inner_margin(kit::PANE).show(ui, |ui| self.list(ui, ctx, out))));
            let page = Rect::from_min_max(pos2(pane.right() + 36.0, room.top()), room.max);
            // Another guide pushes the one read out of the page, whole, and takes its place: from under it when it is
            // further down the list.
            let key = Id::unique(("guide-turn", self.turns));
            if self.turns == 0 || crate::turn::arrives() { ui.data_mut(|d| { d.insert_temp(key, Spring::smooth(1.0)); }) }
            let e = kit::glide(ui.ctx(), key, 0.0, Some(1.0), Spring::smooth).clamp(0.0, 1.0);
            let at = |ui: &mut Ui, id: &str, turn: u32, y: f32| ui.scope_builder(UiBuilder::new().max_rect(page.translate(vec2(0.0, y.round()))), |ui| {
                ui.set_clip_rect(page.intersect(ui.clip_rect()));
                self.guide(ui, id, turn)
            });
            if let Some(left) = self.left.as_deref().filter(|_| e < 1.0) { at(ui, left, self.turns - 1, -self.way * e * page.height()); }
            at(ui, &self.open, self.turns, self.way * (1.0 - e) * page.height());
        })
    }

    /// The guides, a line each: the one open marked on the desktop, where it shows beside the list. Over them, a field
    /// looking for words in their text: while it has some, the passages found take the list's place.
    fn list(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        ui.spacing_mut().item_spacing.y = 14.0;
        let mut q = self.query.clone();
        if kit::field(ui, &t("Search the guides"), &mut q).changed() { out.push(Msg::Query(q)) }
        // The one goes out whole before the other comes.
        let looking = !self.query.trim().is_empty();
        let key = Id::unique("guides-looking");
        if crate::turn::arrives() { ui.data_mut(|d| { d.insert_temp(key, Spring::quick(looking as u8 as f32)); }) }
        let k = kit::glide(ui.ctx(), key, 0.0, Some(looking as u8 as f32), Spring::quick).clamp(0.0, 1.0);
        ui.multiply_opacity((k * 2.0 - 1.0).abs());
        if k > 0.5 {
            let query = self.sought.trim();
            let found = self.found.get(ctx, (query.to_string(), qbix_core::i18n::language()), || found(query));
            if found.is_empty() { kit::small(ui, qbix_core::tf("Nothing in the guides for “{0}”", &[&query])); }
            kit::column(ui, 8.0, |ui| {
                for (i, (g, passage)) in found.iter().enumerate() {
                    if result(ui, i, &t(&g.name), passage, query) { out.push(Msg::Open(g.id.clone())) }
                }
            });
            return;
        }
        kit::rows(ui, |ui| {
            let mut entries: Vec<(&str, String)> = guides().iter().map(|g| (g.id.as_str(), t(&g.name))).collect();
            if !ctx.phone { entries.push((SHORTCUTS, t("Keyboard shortcuts"))) }
            for (id, name) in entries {
                if if ctx.phone { kit::line(name).on(true).show(ui) } else { kit::option(ui, name, "", id == self.open) } { out.push(Msg::Open(id.to_string())) }
            }
        });
    }

    /// The guide `id`, the one opened at `turn`: it begins at its top each time.
    fn guide(&self, ui: &mut Ui, id: &str, turn: u32) {
        let phone = kit::phone();
        let query = self.query.trim();
        kit::scroll(ui, &format!("guide-{turn}"), |ui| {
            egui::Frame::new().inner_margin(if phone { Margin { bottom: 30, ..Margin::ZERO } } else { kit::PANE }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 18.0;
                if id == SHORTCUTS {
                    ui.set_max_width(ui.available_width().min(WIDEST));
                    kit::h2(ui, t("Keyboard shortcuts"));
                    kit::rows(ui, |ui| {
                        for (k, what) in [("Space", "Hold, then release to start"), ("Any key", "Stop the solve"), ("Esc", "Cancel a hold, close a panel or a menu"), ("Ctrl Z", "Bring back a deleted solve"), ("S", "Open or close the session"), ("E", "Choose the puzzle"), ("N", "New scramble (in the training: the next case)"), ("H", "Show the case and its algorithm (training)")] {
                            kit::line(t(what)).right(move |ui| { kit::kbd(ui, t(k)); }).show(ui);
                        }
                    });
                    return;
                }
                let Some(g) = guides().iter().find(|g| g.id == id).or(guides().first()) else {
                    kit::small(ui, t("No guide"));
                    return;
                };
                // A phone has the guide's name over it.
                if !phone || g.heading != g.name { kit::h2(ui, t(&g.heading)); }
                columns(ui, g, query);
            });
        });
    }
}

/// A guide's text, its sections one under the other in as many columns as the room has place for, about as tall as each
/// other and none cut: a wide window shows most of a guide at once.
fn columns(ui: &mut Ui, g: &Guide, query: &str) {
    // The passage looked for is brought into view once, when the guide opens on it.
    let jumped = Id::unique("help-jumped");
    let mut jump = !query.is_empty() && ui.data(|d| d.get_temp::<(String, String)>(jumped)) != Some((g.id.clone(), query.to_string()));
    // A section: its title and what is under it.
    let begins: Vec<usize> = (0..g.blocks.len()).filter(|&i| i == 0 || g.blocks[i].get("h").is_some()).chain([g.blocks.len()]).collect();
    let sections: Vec<&[Value]> = begins.windows(2).map(|w| &g.blocks[w[0]..w[1]]).collect();
    let room = ui.available_rect_before_wrap();
    let n = (((room.width() + BETWEEN) / (COLUMN + BETWEEN)).floor() as usize).max(1);
    let wide = if n == 1 { room.width().min(WIDEST) } else { (room.width() - BETWEEN * (n - 1) as f32) / n as f32 };
    let draw = |ui: &mut Ui, s: &[Value], jump: &mut bool| {
        ui.spacing_mut().item_spacing.y = 12.0;
        for b in s {
            if block(ui, b, query) && *jump {
                ui.scroll_to_cursor(Some(egui::Align::Center));
                ui.data_mut(|d| d.insert_temp(jumped, (g.id.clone(), query.to_string())));
                *jump = false;
            }
        }
    };
    // How tall each is, measured out of sight the first time it is so wide.
    let key = Id::unique(("guide-heights", &g.id, wide as u32, qbix_core::i18n::language(), query));
    let tall = ui.data(|d| d.get_temp::<Vec<f32>>(key)).unwrap_or_else(|| {
        let mut out = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(room.min, vec2(wide, f32::INFINITY))).id_salt("measured").invisible());
        let tall: Vec<f32> = sections.iter().map(|s| out.scope(|ui| draw(ui, s, &mut false)).response.rect.height()).collect();
        ui.data_mut(|d| { d.insert_temp(key, tall.clone()); });
        tall
    });
    const GAP: f32 = 26.0;
    // Where each column begins, none taller than `most`.
    let fill = |most: f32| {
        let (mut begins, mut h) = (vec![0], 0.0);
        for (i, t) in tall.iter().enumerate() {
            if h > 0.0 && h + GAP + t > most {
                begins.push(i);
                h = 0.0;
            }
            h += t + if h > 0.0 { GAP } else { 0.0 };
        }
        begins
    };
    let (mut low, mut high) = (tall.iter().fold(0.0, |a: f32, b| a.max(*b)), tall.iter().map(|t| t + GAP).sum::<f32>());
    while high - low > 1.0 {
        let most = (low + high) / 2.0;
        if fill(most).len() <= n { high = most } else { low = most }
    }
    let mut begins = fill(high);
    begins.push(sections.len());
    let mut end = room.top();
    for (c, w) in begins.windows(2).enumerate() {
        let at = Rect::from_min_size(pos2(room.left() + (wide + BETWEEN) * c as f32, room.top()), vec2(wide, room.height()));
        let (_, used) = kit::place(ui, at, egui::Align::Min, |ui| {
            ui.spacing_mut().item_spacing.y = GAP;
            for s in &sections[w[0]..w[1]] { ui.scope(|ui| draw(ui, s, &mut jump)); }
        });
        end = end.max(room.top() + used.y);
    }
    ui.advance_cursor_after_rect(Rect::from_min_max(room.min, pos2(room.right(), end)));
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

/// `s` at `size`, in the width there is, what matches `q` on the accent.
fn marked(ui: &mut Ui, s: &str, q: &str, size: f32, colour: Color) {
    let width = ui.available_width();
    let g = words::made(ui.ctx(), (s, q, size.to_bits(), width.to_bits(), egui::Color32::from(colour), crate::theme::revision()), || parts(s, q, size, colour, width));
    ui.add(egui::Label::new(g).selectable(false));
}

fn parts(s: &str, q: &str, size: f32, colour: Color, width: f32) -> egui::text::LayoutJob {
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
    marked(ui, &s, q, 16.0, mix(ink(), ink3(), 0.25));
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
            for c in cards { all.extend(["h", "p"].iter().filter_map(|k| c.get(*k)).filter_map(Value::as_str).map(t)) }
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
    kit::card_button(ui, ("help-found", i), false, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        tx(ui, guide.to_string(), 13.0, 600, ink3());
        marked(ui, passage, q, 15.0, ink2());
    })
}

/// A block of a guide; true when it holds what is looked for.
fn block(ui: &mut Ui, b: &Value, q: &str) -> bool {
    if let Some(h) = b.get("h").and_then(Value::as_str) {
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
                    if let Some(h) = c.get("h").and_then(Value::as_str) { tx(ui, t(h), 16.0, 600, ink()); }
                    hit |= paragraph(ui, t(c.get("p").and_then(Value::as_str).unwrap_or("")), q);
                    // Moves, as they are written.
                    if let Some(moves) = c.get("examples").and_then(Value::as_array) { tx(ui, moves.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("    "), 16.0, 600, acc_ink()); }
                });
            }
        });
    }
    hit
}
