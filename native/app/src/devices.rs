//! The smart cubes: finding one, connecting it (its address asked when it cannot be read), and the cube as it turns,
//! live. Once connected, the timer and the training follow it.
use crate::ble::Command;
use crate::ctx::Ctx;
use crate::cube3d::{self, Mask, View3};
use crate::icon;
use crate::page::View;
use crate::press::{Look, press};
use crate::theme::*;
use crate::ui::{self, tx};
use iced::widget::canvas::{self, Cache, Frame, Geometry};
use iced::widget::{column, container, row};
use iced::{Alignment, Element, Length, Rectangle, Renderer, Task, Theme, mouse};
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
    cache: Cache,
    drawn: u64,
}

struct Live<'a> {
    cube: &'a qbix_core::cube::Cube,
    cache: &'a Cache,
}

impl<M> canvas::Program<M> for Live<'_> {
    type State = ();
    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        vec![self.cache.draw(renderer, bounds.size(), |f: &mut Frame| cube3d::draw(f, bounds.size(), self.cube, &cube3d::WCA, Mask::Full, &View3::default()))]
    }
}

impl Page {
    /// Draws its charts again, in the theme's new colours.
    pub fn restyle(&mut self) { self.cache.clear(); }

    pub fn new() -> Self { Self { mac: String::new(), cache: Cache::new(), drawn: u64::MAX } }

    pub fn refresh(&mut self, ctx: &Ctx) {
        if self.drawn != ctx.smart.revision {
            self.drawn = ctx.smart.revision;
            self.cache.clear();
        }
    }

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
        let sm = &ctx.smart;
        // The cube connected, live; or what to do to connect one.
        let main: Element<'a, Msg> = if let (Some(name), Some(cube)) = (&sm.name, &sm.cube) {
            let battery = sm.battery.map_or_else(|| "–".to_string(), |b| format!("{b}%"));
            let last: String = sm.turns.iter().rev().take(12).rev().map(|t| t.0.as_str()).collect::<Vec<_>>().join(" ");
            let card = ui::card(row![
                canvas::Canvas::new(Live { cube, cache: &self.cache }).width(130).height(130),
                column![tx(name.clone(), 18.0, 600, ink()), ui::small(tf("Connected · battery {0}", &[&battery])), row![ui::button(Look::Soft, None, t("Reset to solved"), true).on_press(Msg::Solved), ui::button(Look::Danger, None, t("Disconnect"), true).on_press(Msg::Disconnect)].spacing(8)].spacing(6),
            ].spacing(18).align_y(Alignment::Center)).width(Length::Fill);
            let mut battery_line = ui::line(t("Battery")).value(battery);
            if let Some(b) = sm.battery { battery_line = battery_line.right(container(ui::bar(b as f32 / 100.0, acc(), 4.0)).width(80)) }
            column![
                card,
                ui::sec(t("Live"), None, ui::rows(vec![ui::line(t("Last moves")).sub(if last.is_empty() { t("Turn the cube: it follows here.") } else { last }).into(), ui::line(t("Orientation")).value(t("White up · green front")).into(), battery_line.into(), ui::line(t("Turns")).value(sm.turns.len().to_string()).into()])),
                ui::small(t("While a cube is connected, the Timer and Training start and stop by themselves and record the solution.")),
            ]
            .spacing(24)
            .into()
        } else {
            let mut col = column![ui::empty(icon::BLUETOOTH, t("Connect a smart cube"), t("Turn the cube on, then search: it shows in the list.")), ui::button(Look::Primary, Some(icon::BLUETOOTH), if sm.scanning { t("Searching…") } else { t("Search for cubes") }, false).on_press(Msg::Scan)].spacing(18).align_x(Alignment::Center);
            if let Some(c) = &sm.connecting { col = col.push(ui::small(tf("Connecting to {0}…", &[c]))) }
            if let Some(e) = &sm.error { col = col.push(tx(e.clone(), 13.0, 500, bad())) }
            // A phone: the card takes the height the lists leave, its button in the lower half.
            let card = ui::card(col).width(Length::Fill).padding([40, 16]).center_x(Length::Fill);
            if ctx.phone { card.center_y(Length::Fill).into() } else { card.into() }
        };
        let nearby: Element<'a, Msg> = if sm.found.is_empty() { ui::small(if sm.scanning { t("Searching…") } else { t("No cube found yet.") }).into() } else {
            ui::rows(sm.found.iter().map(|(id, name)| ui::line(name.clone()).right(ui::button(Look::Primary, None, t("Connect"), true).on_press(Msg::Connect(id.clone()))).into()).collect())
        };
        let again = press(Look::Ghost, tx(t("Scan again"), 13.0, 500, ink3())).height(24).padding([0, 6]).on_press(Msg::Scan);
        let mut side = column![ui::sec(t("Nearby"), Some(again.into()), nearby)].spacing(32);
        // A cube that needs its identifier: asked for, the one seen before offered.
        if let Some((name, guess)) = &sm.need_mac {
            let mut id = column![row![ui::field("AB:12:34:56:78:9A", &self.mac, Msg::Mac).on_submit(Msg::SendMac).width(Length::Fill), ui::button(Look::Primary, None, t("Connect"), false).on_press(Msg::SendMac)].spacing(8).align_y(Alignment::Center)].spacing(8);
            if let Some(g) = guess { id = id.push(ui::pills(vec![(g.clone(), Msg::Mac(g.clone()), self.mac == *g)])) }
            id = id.push(ui::small(tf("{0} needs its identifier to connect: it is written in the cube's app, or under its battery cover.", &[name])));
            side = side.push(ui::sec(t("Cube ID"), None, id));
        }
        side = side.push(ui::sec(t("Compatible cubes"), None, ui::small("GAN, MoYu, QiYi, Giiker / Xiaomi, GoCube, Rubik's Connected.")));
        if ctx.phone && sm.name.is_none() { return View::new(t("Devices"), column![side, main].spacing(24)) }
        View::new(t("Devices"), ui::cols(ctx.phone, main, side))
    }
}
