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
    /// A phone: back to the list of guides.
    Back,
}

pub struct Page {
    open: String,
    /// A phone: a guide is open over the list.
    reading: bool,
}

impl Page {
    pub fn new() -> Self { Self { open: "overviewGuide".into(), reading: false } }

    pub fn update(&mut self, msg: Msg, _ctx: &mut Ctx) -> Task<Msg> {
        match msg {
            Msg::Open(id) => {
                self.open = id;
                self.reading = true;
            }
            Msg::Back => self.reading = false,
        }
        Task::none()
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let phone = ctx.phone;
        // The guides, a line each: the one open marked on the desktop, where it shows beside the list.
        let list = move |ui: &mut Ui, out: &mut Vec<Msg>| {
            ui.spacing_mut().item_spacing.y = 14.0;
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
                    ui.set_max_width(620.0);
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
                            for b in &g.blocks { block(ui, b) }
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

fn paragraph(ui: &mut Ui, s: String) {
    let mut job = egui::text::LayoutJob::simple(s, egui::FontId::new(16.0, text(400)), mix(ink(), ink3(), 0.25).into(), ui.available_width());
    for section in &mut job.sections { section.format.line_height = Some(16.0 * 1.6) }
    ui.add(egui::Label::new(job).selectable(false));
}

fn block(ui: &mut Ui, b: &Value) {
    if let Some(h) = b.get("h").and_then(Value::as_str) {
        ui.add_space(16.0);
        tx(ui, t(h), 17.0, 600, ink());
        return;
    }
    if let Some(p) = b.get("p").and_then(Value::as_array) { return paragraph(ui, inline(p)) }
    if let Some(items) = b.get("ol").and_then(Value::as_array) {
        kit::column(ui, 10.0, |ui| {
            for (i, s) in items.iter().enumerate() {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    ui.allocate_ui(vec2(22.0, 20.0), |ui| tx(ui, format!("{}.", i + 1), 16.0, 400, ink3()));
                    ui.vertical(|ui| paragraph(ui, t(s.as_str().unwrap_or(""))));
                });
            }
        });
        return;
    }
    if let (Some(q), Some(a)) = (b.get("q").and_then(Value::as_str), b.get("a").and_then(Value::as_str)) {
        kit::column(ui, 4.0, |ui| {
            tx(ui, t(q), 16.0, 600, ink());
            paragraph(ui, t(a));
        });
        return;
    }
    if let Some(cards) = b.get("cards").and_then(Value::as_array) {
        kit::column(ui, 14.0, |ui| {
            for c in cards {
                kit::column(ui, 4.0, |ui| {
                    tx(ui, t(c.get("h").and_then(Value::as_str).unwrap_or("")), 16.0, 600, ink());
                    paragraph(ui, t(c.get("p").and_then(Value::as_str).unwrap_or("")));
                });
            }
        });
    }
}
