//! The smart cubes: finding one, connecting it (its address asked when it cannot be read), then, a screen deeper, the
//! cube as it turns, live. Once connected, the timer and the training follow it.
use crate::ble::Command;
use crate::block::{self, Block};
use crate::ctx::Ctx;
use crate::cube3d::{self, Mask, View3};
use crate::icon;
use crate::kit::{self, tx};
use crate::page::View;
use crate::press::{Bit, Look, W, press};
use crate::spring::Spring;
use crate::task::Task;
use crate::theme::*;
use egui::{Id, Pos2, Rect, Sense, Ui, UiBuilder, vec2};
use qbix_core::cube::Cube;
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
        // Without a radio, the search starts one (`App::update`), which is told of it once it runs.
        if matches!(msg, Msg::Scan) { (ctx.smart.scanning, ctx.smart.error) = (true, None) }
        let Some(ble) = ctx.ble.clone() else { return Task::none() };
        match msg {
            Msg::Scan => ble.send(Command::Scan),
            Msg::Connect(id) => ble.send(Command::Connect(id)),
            Msg::Mac(m) => self.mac = m,
            Msg::SendMac => ble.send(Command::Mac(self.mac.clone())),
            Msg::Disconnect => ble.send(Command::Disconnect),
            Msg::Solved => {
                ctx.smart.cube = Some(Cube::solved(3));
                ctx.smart.revision += 1;
            }
        }
        Task::none()
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let sm = &ctx.smart;
        // The cube connected is a screen of its own, over the search it was found by.
        if let (Some(name), Some(cube)) = (&sm.name, &sm.cube) {
            let mut view = View::new(t("Devices"), move |ui: &mut Ui, out: &mut Vec<Msg>| kit::split(ui, ctx.phone, "device", 0.0, out, |ui, out| Self::connected(ui, ctx, name, cube, out), |ui, _| Self::live(ui, ctx)));
            view.depth = 1;
            return view;
        }
        let mut view = View::new(t("Devices"), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            kit::split(ui, ctx.phone, "devices", 0.0, out, |ui, out| Self::search(ui, ctx, out), |ui, out| self.near(ui, ctx, out));
            // A phone's button is under the thumb.
            block::start(ui, |ui| Self::button(ui, ctx, out));
        });
        view.block = Block { start: ctx.phone, ..Block::default() };
        view
    }

    /// What a page of the cubes opens on: the cube, large, what is said of it under it, then what is done with it.
    fn show(ui: &mut Ui, ctx: &Ctx, cube: &Cube, scheme: &[Color; 6], add: impl FnOnce(&mut Ui)) {
        let draw = |ui: &mut Ui, size: f32| {
            let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
            let state = (cube, size.to_bits(), scheme.map(egui::Color32::from));
            crate::drawn::paint(ui, rect.center(), "device", state, || cube3d::shapes(Rect::from_center_size(Pos2::ZERO, rect.size()), cube, scheme, Mask::Full, &View3::default()));
        };
        kit::card(ui, |ui| {
            // Beside the words in a phone lying down, which has no height for one over the other.
            if beside(ctx) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    draw(ui, 110.0);
                    kit::column(ui, 6.0, add);
                });
                return;
            }
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.add_space(6.0);
                draw(ui, if ctx.phone { 150.0 } else { (ctx.height * 0.34).min(ui.available_width() * 0.8).min(340.0) });
                ui.add_space(10.0);
                add(ui);
                ui.add_space(6.0);
            });
        });
    }

    fn button(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (label, k) = said(ui, "search-button", t(if ctx.smart.scanning { "Searching…" } else { "Search for cubes" }));
        let bits = vec![Bit::Icon(icon::BLUETOOTH, 17.0, on_acc()), Bit::Text(label, 15.0, 600, fade(on_acc(), k))];
        let b = press(Look::Primary, bits).spacing(8.0).radius(14.0).id("search-cubes");
        let b = if ctx.phone { b.width(W::Fill).height(54.0) } else { b.width(if beside(ctx) { W::Fill } else { W::Fixed(260.0) }).height(44.0) };
        if b.show(ui).clicked() { out.push(Msg::Scan) }
    }

    /// No cube yet: a pale one, what to do, and how the search or the connection goes.
    fn search(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let sm = &ctx.smart;
        let pale = cube3d::WCA.map(|c| mix(sunken(), c, 0.3));
        Self::show(ui, ctx, &Cube::solved(3), &pale, |ui| {
            tx(ui, t("Connect a smart cube"), 18.0, 600, ink());
            let now = match (&sm.error, &sm.connecting) {
                (Some(e), _) => e.clone(),
                (_, Some(c)) => tf("Connecting to {0}…", &[c]),
                _ => t("Turn the cube on, then search: it shows in the list."),
            };
            let (now, k) = said(ui, "search-said", now);
            tx(ui, now.clone(), 14.0, 400, fade(if sm.error.as_ref() == Some(&now) { bad() } else { ink3() }, k));
            if !ctx.phone {
                ui.add_space(10.0);
                Self::button(ui, ctx, out);
            }
        });
    }

    /// The cubes the radio sees, the identifier one of them needs, those that connect.
    fn near(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let sm = &ctx.smart;
        ui.spacing_mut().item_spacing.y = 32.0;
        kit::sec(ui, t("Nearby"), None, |ui| kit::rows(ui, |ui| {
            for (id, name) in &sm.found {
                unfold(ui, ("found", id), true, |ui| {
                    let (label, k) = said(ui, ("connect", id), t(if sm.connecting.as_ref() == Some(name) { "Connecting…" } else { "Connect" }));
                    kit::line(name.clone()).right(|ui| {
                        // One at a time.
                        let b = press(Look::Primary, vec![Bit::Text(label, 14.0, 600, fade(on_acc(), k))]).width(W::Fixed(136.0)).height(40.0).padding(0.0, 0.0).enabled(sm.connecting.is_none());
                        if b.show(ui).clicked() { out.push(Msg::Connect(id.clone())) }
                    }).show(ui);
                });
            }
            unfold(ui, "none-found", sm.found.is_empty(), |ui| {
                let (now, k) = said(ui, "none-found-said", t(if sm.scanning { "Searching…" } else { "No cube found yet." }));
                kit::panel(ui, |ui| tx(ui, now, 15.0, 400, fade(ink3(), k)));
            });
        }));
        // A cube that needs its identifier: asked for, the one seen before offered.
        if let Some((name, guess)) = &sm.need_mac {
            unfold(ui, ("cube-id", name), true, |ui| kit::sec(ui, t("Cube ID"), None, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let mut mac = self.mac.clone();
                    let w = ui.available_width() - 144.0;
                    let r = ui.allocate_ui(vec2(w, 40.0), |ui| kit::field(ui, "AB:12:34:56:78:9A", &mut mac)).inner;
                    if r.changed() { out.push(Msg::Mac(mac)) }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { out.push(Msg::SendMac) }
                    if kit::button(Look::Primary, None, t("Connect"), false).width(W::Fixed(136.0)).enabled(sm.connecting.is_none()).show(ui).clicked() { out.push(Msg::SendMac) }
                });
                if let Some(g) = guess && kit::pills(ui, &[(g.clone(), self.mac == *g)]).is_some() { out.push(Msg::Mac(g.clone())) }
                kit::small(ui, tf("{0} needs its identifier to connect: it is written in the cube's app, or under its battery cover.", &[name]));
            }));
        }
        kit::sec(ui, t("Compatible cubes"), None, |ui| kit::small(ui, "GAN, MoYu, QiYi, Giiker / Xiaomi, GoCube, Rubik's Connected."));
    }

    /// The cube connected, as it is in the hands.
    fn connected(ui: &mut Ui, ctx: &Ctx, name: &str, cube: &Cube, out: &mut Vec<Msg>) {
        Self::show(ui, ctx, cube, &cube3d::WCA, |ui| {
            tx(ui, name, 18.0, 600, ink());
            let battery = ctx.smart.battery.map_or_else(|| "–".to_string(), |b| format!("{b}%"));
            tx(ui, tf("Connected · battery {0}", &[&battery]), 14.0, 400, ink3());
            ui.add_space(10.0);
            let mut buttons = |ui: &mut Ui, small: bool| {
                if kit::button(Look::Soft, None, t("Reset to solved"), small).height(40.0).show(ui).clicked() { out.push(Msg::Solved) }
                if kit::button(Look::Danger, None, t("Disconnect"), small).height(40.0).show(ui).clicked() { out.push(Msg::Disconnect) }
            };
            if beside(ctx) { ui.horizontal_wrapped(|ui| { ui.spacing_mut().item_spacing = vec2(8.0, 6.0); buttons(ui, true) }); } else { kit::centre_row(ui, "device-buttons", 8.0, |ui| buttons(ui, false)) }
        });
    }

    fn live(ui: &mut Ui, ctx: &Ctx) {
        let sm = &ctx.smart;
        let last: String = sm.turns.iter().rev().take(12).rev().map(|t| t.0.as_str()).collect::<Vec<_>>().join(" ");
        kit::sec(ui, t("Live"), None, |ui| {
            kit::rows(ui, |ui| {
                kit::line(t("Last moves")).sub(if last.is_empty() { t("Turn the cube: it follows here.") } else { last }).show(ui);
                kit::line(t("Orientation")).value(t("White up · green front")).show(ui);
                let mut battery = kit::line(t("Battery")).value(sm.battery.map_or_else(|| "–".to_string(), |b| format!("{b}%")));
                if let Some(b) = sm.battery { battery = battery.right(move |ui| { ui.allocate_ui(vec2(80.0, 4.0), |ui| kit::bar(ui, b as f32 / 100.0, acc(), 4.0)); }) }
                battery.show(ui);
                kit::line(t("Turns")).value(sm.turns.len().to_string()).show(ui);
            });
            kit::small(ui, t("While a cube is connected, the Timer and Training start and stop by themselves and record the solution."));
        });
    }
}

fn beside(ctx: &Ctx) -> bool { !ctx.phone && ctx.height < 480.0 }

/// Words that change in their place: those shown fade out whole, then the new ones come. What to show, and how much of it.
fn said(ui: &Ui, id: impl std::hash::Hash + std::fmt::Debug, now: String) -> (String, f32) {
    let key = Id::unique(("said", id));
    let shown = ui.data(|d| d.get_temp::<String>(key)).filter(|_| !crate::turn::arrives()).unwrap_or_else(|| now.clone());
    let k = kit::glide(ui.ctx(), key.with("k"), 1.0, Some((shown == now) as u8 as f32), |v| Spring::with(v, 900.0, 1.0)).clamp(0.0, 1.0);
    let shown = if k < 0.05 { now } else { shown };
    ui.data_mut(|d| { d.insert_temp(key, shown.clone()); });
    (shown, k)
}

/// What comes among other things opens its room under them as it appears, and closes it as it goes.
fn unfold(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, on: bool, add: impl FnOnce(&mut Ui)) {
    let key = Id::unique(("unfold", id));
    let on = on as u8 as f32;
    if crate::turn::arrives() { ui.data_mut(|d| { d.insert_temp(key, Spring::smooth(on)); }) }
    let k = kit::glide(ui.ctx(), key, 0.0, Some(on), Spring::smooth).clamp(0.0, 1.0);
    if k <= 0.002 { return }
    let gap = ui.spacing().item_spacing.y;
    let (room, tall) = (ui.available_rect_before_wrap(), ui.data(|d| d.get_temp::<f32>(key.with("tall"))));
    let mut inside = ui.new_child(UiBuilder::new().max_rect(room).id_salt(key));
    let shown = Rect::from_min_size(room.min, vec2(room.width(), tall.unwrap_or(0.0) * k));
    if k < 1.0 { inside.set_clip_rect(shown.intersect(ui.clip_rect())) }
    inside.multiply_opacity(k);
    add(&mut inside);
    let now = inside.min_rect().height();
    if tall.is_none_or(|t| (t - now).abs() > 0.5) {
        ui.data_mut(|d| { d.insert_temp(key.with("tall"), now); });
        ui.ctx().request_discard("what unfolds was measured");
    }
    ui.allocate_exact_size(vec2(room.width(), now * k), Sense::hover());
    ui.add_space(-gap * (1.0 - k));
}
