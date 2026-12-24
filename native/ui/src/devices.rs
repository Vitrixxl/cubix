//! The smart cubes: finding one, connecting it (its address asked when it cannot be read), and the cube as it turns,
//! live. Once connected, the timer and the training follow it.
use crate::ble::Command;
use crate::ctx::Ctx;
use crate::cube3d::{self, Mask, View3};
use crate::icon;
use crate::kit::{self, tx};
use crate::page::View;
use crate::press::{Bit, Look, press};
use crate::task::Task;
use crate::theme::*;
use egui::{Pos2, Rect, Sense, Ui, vec2};
use qbix_core::{t, tf};

#[derive(Debug, Clone)]
pub enum Msg {
    Scan,
    Connect(String),
    Mac(String),
    SendMac,
    Disconnect,
    Solved,
}

pub struct Page {
    mac: String,
}

impl Page {
    pub fn new() -> Self { Self { mac: String::new() } }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        let Some(ble) = ctx.ble.clone() else { return Task::none() };
        match msg {
            Msg::Scan => {
                ctx.smart.scanning = true;
                ctx.smart.error = None;
                ble.send(Command::Scan);
            }
            Msg::Connect(id) => ble.send(Command::Connect(id)),
            Msg::Mac(m) => self.mac = m,
            Msg::SendMac => ble.send(Command::Mac(self.mac.clone())),
            Msg::Disconnect => ble.send(Command::Disconnect),
            Msg::Solved => {
                ctx.smart.cube = Some(qbix_core::cube::Cube::solved(3));
                ctx.smart.revision += 1;
            }
        }
        Task::none()
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let phone = ctx.phone;
        let connected = ctx.smart.name.is_some();
        View::new(t("Devices"), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            if phone && !connected {
                kit::scroll(ui, "devices", |ui| {
                    ui.spacing_mut().item_spacing.y = 24.0;
                    self.side(ui, ctx, out);
                    self.main(ui, ctx, out);
                });
            } else {
                kit::cols(ui, phone, "devices", out, |ui, out| self.main(ui, ctx, out), |ui, out| self.side(ui, ctx, out));
            }
        })
    }

    /// The cube connected, live; or what to do to connect one.
    fn main(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let sm = &ctx.smart;
        if let (Some(name), Some(cube)) = (&sm.name, &sm.cube) {
            let battery = sm.battery.map_or_else(|| "–".to_string(), |b| format!("{b}%"));
            let last: String = sm.turns.iter().rev().take(12).rev().map(|t| t.0.as_str()).collect::<Vec<_>>().join(" ");
            ui.spacing_mut().item_spacing.y = 24.0;
            kit::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 18.0;
                    let (rect, _) = ui.allocate_exact_size(vec2(130.0, 130.0), Sense::hover());
                    crate::drawn::paint(ui, rect.center(), "live", cube, || cube3d::shapes(Rect::from_center_size(Pos2::ZERO, rect.size()), cube, &cube3d::WCA, Mask::Full, &View3::default()));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        tx(ui, name.clone(), 18.0, 600, ink());
                        kit::small(ui, tf("Connected · battery {0}", &[&battery]));
                        kit::row(ui, 8.0, |ui| {
                            if kit::button(Look::Soft, None, t("Reset to solved"), true).show(ui).clicked() { out.push(Msg::Solved) }
                            if kit::button(Look::Danger, None, t("Disconnect"), true).show(ui).clicked() { out.push(Msg::Disconnect) }
                        });
                    });
                });
            });
            kit::sec(ui, t("Live"), None, |ui| {
                kit::rows(ui, |ui| {
                    kit::line(t("Last moves")).sub(if last.is_empty() { t("Turn the cube: it follows here.") } else { last }).show(ui);
                    kit::line(t("Orientation")).value(t("White up · green front")).show(ui);
                    let mut battery_line = kit::line(t("Battery")).value(battery);
                    if let Some(b) = sm.battery { battery_line = battery_line.right(move |ui| { ui.allocate_ui(vec2(80.0, 4.0), |ui| kit::bar(ui, b as f32 / 100.0, acc(), 4.0)); }) }
                    battery_line.show(ui);
                    kit::line(t("Turns")).value(sm.turns.len().to_string()).show(ui);
                });
            });
            kit::small(ui, t("While a cube is connected, the Timer and Training start and stop by themselves and record the solution."));
            return;
        }
        let card = |ui: &mut Ui, out: &mut Vec<Msg>| {
            egui::Frame::new().fill(sunken().into()).corner_radius(16).inner_margin(egui::Margin::symmetric(16, 40)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 18.0;
                    kit::empty(ui, t("Connect a smart cube"), t("Turn the cube on, then search: it shows in the list."));
                    if kit::button(Look::Primary, Some(icon::BLUETOOTH), if sm.scanning { t("Searching…") } else { t("Search for cubes") }, false).show(ui).clicked() { out.push(Msg::Scan) }
                    if let Some(c) = &sm.connecting { kit::small(ui, tf("Connecting to {0}…", &[c])); }
                    if let Some(e) = &sm.error { tx(ui, e.clone(), 13.0, 500, bad()); }
                });
            });
        };
        // A phone: the card takes the height the lists leave, its button in the lower half.
        if ctx.phone { kit::middle(ui, "devices-card", |ui| card(ui, out)) } else { card(ui, out) }
    }

    fn side(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let sm = &ctx.smart;
        ui.spacing_mut().item_spacing.y = 32.0;
        let mut again = |ui: &mut Ui| if press(Look::Ghost, vec![Bit::Text(t("Scan again"), 13.0, 500, ink3())]).height(24.0).padding(6.0, 0.0).show(ui).clicked() { out.push(Msg::Scan) };
        let mut found = Vec::new();
        kit::sec(ui, t("Nearby"), Some(&mut again), |ui| {
            if sm.found.is_empty() {
                kit::small(ui, if sm.scanning { t("Searching…") } else { t("No cube found yet.") });
            } else {
                kit::rows(ui, |ui| {
                    for (id, name) in &sm.found {
                        kit::line(name.clone()).right(|ui| if kit::button(Look::Primary, None, t("Connect"), true).show(ui).clicked() { found.push(Msg::Connect(id.clone())) }).show(ui);
                    }
                });
            }
        });
        out.extend(found);
        // A cube that needs its identifier: asked for, the one seen before offered.
        if let Some((name, guess)) = &sm.need_mac {
            kit::sec(ui, t("Cube ID"), None, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let mut mac = self.mac.clone();
                    let w = ui.available_width() - 110.0;
                    let r = ui.allocate_ui(vec2(w, 40.0), |ui| kit::field(ui, "AB:12:34:56:78:9A", &mut mac)).inner;
                    if r.changed() { out.push(Msg::Mac(mac)) }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { out.push(Msg::SendMac) }
                    if kit::button(Look::Primary, None, t("Connect"), false).show(ui).clicked() { out.push(Msg::SendMac) }
                });
                if let Some(g) = guess && kit::pills(ui, &[(g.clone(), self.mac == *g)]).is_some() { out.push(Msg::Mac(g.clone())) }
                kit::small(ui, tf("{0} needs its identifier to connect: it is written in the cube's app, or under its battery cover.", &[name]));
            });
        }
        kit::sec(ui, t("Compatible cubes"), None, |ui| kit::small(ui, "GAN, MoYu, QiYi, Giiker / Xiaomi, GoCube, Rubik's Connected."));
    }
}
