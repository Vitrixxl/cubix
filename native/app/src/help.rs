//! The guides (src/client/lib/guides.ts, exported to core/data/guides.json): their list on the left, the one open on
//! the right, in the interface's language.
use crate::ctx::Ctx;
use crate::icon::{self, icon};
use crate::page::View;
use crate::press::{Look, press};
use crate::theme::*;
use crate::ui::{self, tx};
use iced::widget::{column, container, row, text};
use iced::{Alignment, Element, Length, Padding, Task};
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
        // The guides, a line each: the one open marked on the desktop, where it shows beside the list.
        let entry = |id: &str, name: String| -> Element<'a, Msg> {
            let on = id == self.open && !ctx.phone;
            let mut line = ui::line(name);
            if on { line = line.right(icon(icon::CHECK, 14.0, ink3())) }
            line.on(Some(Msg::Open(id.to_string()))).into()
        };
        let mut lines: Vec<Element<'a, Msg>> = guides().iter().map(|g| entry(&g.id, t(&g.name))).collect();
        if !ctx.phone { lines.push(entry("shortcuts", t("Keyboard shortcuts"))) }
        let count = qbix_core::i18n::plural(guides().len(), "{0} guide, in the language of the app.", "{0} guides, in the language of the app.");
        let list = column![ui::small(count), ui::rows(lines)].spacing(14);
        let content: Element<'a, Msg> = if self.open == "shortcuts" {
            let key = |k: &str, what: &str| -> Element<'a, Msg> { ui::line(t(what)).right(ui::kbd(k.to_string())).into() };
            column![
                ui::h2(t("Keyboard shortcuts")),
                ui::rows(vec![
                    key("Space", "Hold, then release to start"),
                    key(&t("Any key"), "Stop the solve"),
                    key("Esc", "Cancel a hold, close a panel or a menu"),
                    key("Ctrl Z", "Bring back a deleted solve"),
                    key("S", "Open or close the session"),
                    key("E", "Choose the puzzle"),
                    key("N", "New scramble (in the training: the next case)"),
                    key("H", "Show the case and its algorithm (training)"),
                ]),
            ]
            .spacing(16)
            .max_width(620)
            .into()
        } else {
            match guides().iter().find(|g| g.id == self.open).or(guides().first()) {
                Some(g) => {
                    let mut col = column![ui::h2(t(&g.heading))].spacing(12).max_width(620);
                    for b in &g.blocks {
                        col = col.push(block(b));
                    }
                    col.into()
                }
                None => ui::small(t("No guide")).into(),
            }
        };
        let content = ui::scroll(container(content).padding(Padding { right: 16.0, bottom: 30.0, ..Padding::ZERO })).height(Length::Fill);
        if ctx.phone {
            // A phone shows the list, then the guide alone, with its way back.
            if !self.reading { return View::new(t("Help"), ui::scroll(list).height(Length::Fill)) }
            let mut view = View::new(t("Help"), content);
            view.lead = Some(row![press(Look::Ghost, icon(icon::BACK, 18.0, ink3())).width(36).height(36).radius(9.0).padding(0).on_press(Msg::Back), tx(t("Help"), 24.0, 600, ink())].spacing(6).align_y(Alignment::Center).into());
            return view;
        }
        let vr = container(iced::widget::Space::new()).width(1).height(Length::Fill).style(|_| container::Style { background: Some(line().into()), ..Default::default() });
        let body = column![ui::rule(), row![container(ui::scroll(container(list).padding(Padding { right: 12.0, ..Padding::ZERO })).height(Length::Fill)).padding(Padding { top: 24.0, right: 20.0, ..Padding::ZERO }).width(340), vr, container(content).padding(Padding { top: 24.0, left: 32.0, ..Padding::ZERO }).width(Length::Fill)].height(Length::Fill)].height(Length::Fill);
        View::new(t("Help"), body)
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

fn paragraph<'a>(s: String) -> Element<'a, Msg> { text(s).size(16.0).font(crate::theme::text(400)).color(mix(ink(), ink3(), 0.25)).line_height(1.6).into() }

fn block<'a>(b: &Value) -> Element<'a, Msg> {
    if let Some(h) = b.get("h").and_then(Value::as_str) { return container(tx(t(h), 17.0, 600, ink())).padding(ui::padding_top(16.0)).into() }
    if let Some(p) = b.get("p").and_then(Value::as_array) { return paragraph(inline(p)) }
    if let Some(items) = b.get("ol").and_then(Value::as_array) {
        return column(items.iter().enumerate().map(|(i, s)| row![tx(format!("{}.", i + 1), 16.0, 400, ink3()).width(22), paragraph(t(s.as_str().unwrap_or("")))].spacing(12).into())).spacing(10).into();
    }
    if let (Some(q), Some(a)) = (b.get("q").and_then(Value::as_str), b.get("a").and_then(Value::as_str)) {
        return column![tx(t(q), 16.0, 600, ink()), paragraph(t(a))].spacing(4).into();
    }
    if let Some(cards) = b.get("cards").and_then(Value::as_array) {
        return column(cards.iter().map(|c| column![tx(t(c.get("h").and_then(Value::as_str).unwrap_or("")), 16.0, 600, ink()), paragraph(t(c.get("p").and_then(Value::as_str).unwrap_or("")))].spacing(4).into())).spacing(14).into();
    }
    ui::small(String::new()).into()
}
