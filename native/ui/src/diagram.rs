//! A case's picture (from above, in 3D, or the catalogue's own for the other puzzles) and the player that turns an
//! algorithm on a 3D cube, move by move, the cube turned by a drag.
use crate::cube3d::{self, Mask, View3};
use crate::spring::Spring;
use egui::{Rect, Sense, Ui, vec2};
use qbix_core::alg;
use qbix_core::catalog::{Case, catalog};
use qbix_core::cube::Cube;
use std::collections::HashMap;

/// The catalogue's picture of a case of another puzzle ("/cases/sq1-shape-1.svg"), drawn once. A grid asks for dozens in one
/// frame, each a few milliseconds of drawing: the cases after it in its set are drawn along with it, one a core.
fn picture(ui: &Ui, c: &Case) -> Option<egui::TextureHandle> {
    thread_local! {
        static TEXTURES: std::cell::RefCell<HashMap<&'static str, Option<egui::TextureHandle>>> = std::cell::RefCell::new(HashMap::new());
    }
    let name = |c: &'static Case| Some(c.diagram.as_deref()?.rsplit('/').next()?.trim_end_matches(".svg"));
    let cases = &catalog().cases[catalog().place(&c.id)?..];
    let wanted = name(&cases[0])?;
    TEXTURES.with_borrow_mut(|t| {
        if let Some(known) = t.get(wanted) { return known.clone() }
        let cores = qbix_core::host::cores();
        let names: Vec<_> = cases.iter().take_while(|k| k.set == c.set).filter_map(name).filter(|n| !t.contains_key(n)).take(cores).collect();
        let drawn: Vec<_> = std::thread::scope(|s| names.iter().map(|n| s.spawn(|| crate::pictures::picture(n))).collect::<Vec<_>>().into_iter().map(|w| w.join().ok().flatten()).collect());
        t.extend(names.iter().zip(drawn).map(|(n, image)| (*n, image.map(|image| ui.ctx().load_texture(*n, image, egui::TextureOptions::LINEAR)))));
        t[wanted].clone()
    })
}

/// How a case is drawn: in 3D even when its stage reads from above (`solid`), and with the stickers of the sides
/// turned away that matter to it (`hints`).
#[derive(Clone, Copy, Default, PartialEq, Hash)]
pub struct Shown {
    pub solid: bool,
    pub hints: bool,
    /// Where the hidden stickers can be asked for: the cube keeps their room, so that it stays as large with them.
    pub room: bool,
}

/// The square of a picture that reaches `reach` of it, as large as `room` lets that reach be; only the reach is taken.
fn fit(ui: &mut Ui, room: egui::Vec2, reach: egui::Vec2, sense: Sense) -> (Rect, egui::Response) {
    let size = (room / reach).min_elem();
    let (slot, response) = ui.allocate_exact_size(reach * size, sense);
    (Rect::from_center_size(slot.center(), vec2(size, size)), response)
}

/// What a case's picture reaches of its square: all of it, but for a cube in 3D keeping the hidden stickers' room.
fn reach(c: &Case, shown: Shown) -> egui::Vec2 {
    let solid = c.size().is_some() && (shown.solid || !cube3d::top_view(&c.stage));
    if solid && shown.room { cube3d::REACH_ROOM } else { vec2(1.0, 1.0) }
}

/// A case's picture at `size`.
pub fn case(ui: &mut Ui, c: &Case, size: f32) -> egui::Response { case_in(ui, c, vec2(size, size), Shown::default()) }

/// A case's picture as large as `room` lets it be, drawn as `shown`.
pub fn case_in(ui: &mut Ui, c: &Case, room: egui::Vec2, shown: Shown) -> egui::Response {
    let (rect, response) = fit(ui, room, reach(c, shown), Sense::hover());
    draw_case_in(ui, rect, c, shown);
    response
}

/// A case's picture drawn in `rect`.
pub fn draw_case(ui: &Ui, rect: Rect, c: &Case) { draw_case_in(ui, rect, c, Shown::default()) }

/// A case's picture drawn in `rect`: in 3D, or from above for the stages seen so (the last layer's) unless `solid`.
pub fn draw_case_in(ui: &Ui, rect: Rect, c: &Case, shown: Shown) {
    if !ui.is_rect_visible(rect) { return }
    let size = rect.width().min(rect.height());
    match c.size() {
        Some(_) => scrambled_in(ui, rect, c, &c.setup, shown),
        None => match picture(ui, c) {
            Some(t) => {
                let s = t.resolution_vec2();
                let k = (size / s.x).min(size / s.y);
                ui.painter().image(t.id(), Rect::from_center_size(rect.center(), s * k), Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
            None => crate::kit::icon_at(ui.painter(), rect.center(), crate::icon::BOX, size * 0.4, crate::theme::ink3()),
        },
    }
}

/// A case after other moves than its setup (a turn of the top before it), with its mask, drawn as `shown`, as large as
/// `room` lets it be.
pub fn scrambled(ui: &mut Ui, c: &Case, moves: &str, room: egui::Vec2, shown: Shown) -> egui::Response {
    let (rect, response) = fit(ui, room, reach(c, shown), Sense::hover());
    if c.size().is_none() { draw_case_in(ui, rect, c, shown) } else if ui.is_rect_visible(rect) { scrambled_in(ui, rect, c, moves, shown) }
    response
}

/// The cube a case's moves make, in the cases' colours whichever way the moves leave it held.
fn case_cube(n: usize, moves: &str) -> Cube {
    let mut cube = Cube::solved(n);
    cube.apply(&alg::expand(moves));
    cube.facing_front()
}

fn scrambled_in(ui: &Ui, rect: Rect, c: &Case, moves: &str, shown: Shown) {
    let mask = Mask::for_stage(&c.stage);
    let top = cube3d::top_view(&c.stage) && !shown.solid;
    crate::drawn::paint(ui, rect.center(), ("case", &c.id, sides(rect), shown), moves, || {
        let (cube, rect) = (case_cube(c.size().unwrap_or(3), moves), around(rect));
        if top { cube3d::top_shapes(rect, &cube, &cube3d::CASE, mask) } else { cube3d::shapes(rect, &cube, &cube3d::CASE, mask, &View3::hinted(shown.hints, shown.room)) }
    });
}

/// A picture's rectangle around the origin, where `drawn` has it made, and its size, which tells it from others: to a
/// thirty-second of a point, as a place that slides gives a size a hair off.
fn around(rect: Rect) -> Rect { Rect::from_center_size(egui::Pos2::ZERO, rect.size()) }
fn sides(rect: Rect) -> [i32; 2] { [rect.width(), rect.height()].map(|v| (v * 32.0).round() as i32) }

/// Draws in `rect` a cube after moves, with a mask (a method step's algorithms): from above when `top`.
pub fn draw_moves(ui: &Ui, rect: Rect, setup: &str, n: usize, mask: Mask, top: bool) {
    if !ui.is_rect_visible(rect) { return }
    crate::drawn::paint(ui, rect.center(), ("moves", setup, n, mask, top, sides(rect)), (), || {
        let (cube, scheme, rect) = (case_cube(n, setup), &cube3d::CASE, around(rect));
        if top { cube3d::top_shapes(rect, &cube, scheme, mask) } else { cube3d::shapes(rect, &cube, scheme, mask, &View3::default()) }
    });
}

/// A cube of `n` in the WCA colours after `setup`, turned whole by a drag to see its other sides; a new setup brings it back
/// to the usual angle. As large as `room` lets it be.
pub fn turnable(ui: &mut Ui, n: usize, setup: &str, room: egui::Vec2) -> egui::Response {
    let (rect, response) = fit(ui, room, cube3d::REACH, Sense::drag());
    let id = response.id.with("angle");
    let (mut yaw, mut pitch) = ui.data(|d| d.get_temp::<(f32, f32, String)>(id)).filter(|a| a.2 == setup).map_or((View3::default().yaw, View3::default().pitch), |a| (a.0, a.1));
    if response.is_pointer_button_down_on() { crate::kit::grips(ui.ctx()) }
    let d = response.drag_delta();
    if d != egui::Vec2::ZERO {
        let k = 3.0 / rect.width().max(1.0);
        yaw += d.x * k;
        pitch = (pitch + d.y * k).clamp(-1.3, 1.3);
    }
    ui.data_mut(|data| data.insert_temp(id, (yaw, pitch, setup.to_string())));
    if ui.is_rect_visible(rect) {
        crate::drawn::paint(ui, rect.center(), id, (n, setup, sides(rect), yaw.to_bits(), pitch.to_bits()), || {
            let mut cube = Cube::solved(n);
            cube.apply(&alg::expand(setup));
            cube3d::shapes(around(rect), &cube, &cube3d::WCA, Mask::Full, &View3 { yaw, pitch, ..View3::default() })
        });
    }
    let grab = if response.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab };
    response.on_hover_cursor(grab)
}

/// What the player's cube was turned by: a drag (its share of the cube's width each way), or its end.
pub enum Turned {
    Drag(f32, f32),
    Release,
}

/// An algorithm played on a cube: the case it starts from, its moves, where it is and how fast it goes.
pub struct Player {
    start: Cube,
    pub moves: Vec<String>,
    /// Moves done.
    pub at: usize,
    /// How far into the next move (0–1).
    progress: f32,
    pub playing: bool,
    pub speed: f32,
    mask: Mask,
    about: u64,
    scheme: [crate::theme::Color; 6],
    yaw: Spring,
    pitch: Spring,
}

impl Player {
    /// The player of `algorithm` on the cube `setup` makes (the case), at its start.
    pub fn new(n: usize, setup: &str, algorithm: &str, mask: Mask) -> Self {
        let start = case_cube(n, setup);
        let moves = alg::expand(algorithm).split_whitespace().map(String::from).filter(|m| alg::parse(m, n).is_some()).collect();
        let view = View3::default();
        let about = cube3d::subject(&start);
        Self { start, moves, at: 0, progress: 0.0, playing: false, speed: 1.0, mask, about, scheme: cube3d::CASE, yaw: Spring::smooth(view.yaw), pitch: Spring::smooth(view.pitch) }
    }

    /// The same the other way: from the cube as the algorithm leaves it, its moves undone one by one, back to the case.
    pub fn undone(mut self) -> Self {
        for m in &self.moves { self.start.apply(m); }
        self.moves = self.moves.iter().rev().map(|m| alg::invert_token(m)).collect();
        self
    }

    pub fn play(&mut self) {
        if self.at >= self.moves.len() {
            self.at = 0;
            self.progress = 0.0;
        }
        self.playing = !self.playing;
    }

    /// Stops after the `n` first moves.
    pub fn seek(&mut self, n: usize) {
        self.playing = false;
        self.progress = 0.0;
        self.at = n.min(self.moves.len());
    }

    pub fn restart(&mut self) {
        self.playing = false;
        self.progress = 0.0;
        self.at = 0;
    }

    /// Moves time on; whether it still moves.
    pub fn step(&mut self, dt: f32) -> bool {
        let turning = self.yaw.step(dt) | self.pitch.step(dt);
        if !self.playing { return turning }
        // A quarter turn in about a third of a second at speed 1, a little pause between moves.
        self.progress += dt * 2.6 * self.speed;
        if self.progress >= 1.18 {
            self.progress = 0.0;
            self.at += 1;
            if self.at >= self.moves.len() {
                self.playing = false;
                return turning;
            }
        }
        true
    }

    fn state(&self, (yaw, pitch): (f32, f32)) -> (Cube, View3) {
        let mut cube = self.start.clone();
        for m in &self.moves[..self.at.min(self.moves.len())] {
            cube.apply(m);
        }
        let mut view = View3 { yaw, pitch, about: Some(self.about), ..View3::default() };
        if self.at < self.moves.len() && self.progress > 0.0 && let Some(m) = alg::parse(&self.moves[self.at], cube.n) {
            let p = self.progress.min(1.0);
            // Eased in and out.
            let e = p * p * (3.0 - 2.0 * p);
            let quarters = match m.quarters { 3 => -1.0, q => q as f32 };
            view.turning = Some((m.axis, m.layers, quarters * std::f32::consts::FRAC_PI_2 * e));
        }
        (cube, view)
    }

    pub fn turn_view(&mut self, dyaw: f32, dpitch: f32) {
        self.yaw.set(self.yaw.value + dyaw);
        self.pitch.set((self.pitch.value + dpitch).clamp(-1.3, 1.3));
    }

    /// Back to the usual angle.
    pub fn settle_view(&mut self) {
        let v = View3::default();
        let turns = ((self.yaw.value - v.yaw) / std::f32::consts::TAU).round();
        self.yaw.to(v.yaw + turns * std::f32::consts::TAU);
        self.pitch.to(v.pitch);
    }

    /// The cube as it stands, `size` wide; turned by a drag.
    pub fn view(&self, ui: &mut Ui, size: f32) -> Option<Turned> {
        let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::drag());
        let (from, angle) = (crate::lifted::painted(ui), crate::lifted::turned(self.yaw.value, self.pitch.value));
        crate::drawn::paint(ui, rect.center(), ("player", size.to_bits()), (&self.start, &self.moves, self.at, [self.progress, angle.0, angle.1].map(f32::to_bits), self.mask), || {
            let (cube, view) = self.state(angle);
            cube3d::shapes(around(rect), &cube, &self.scheme, self.mask, &view)
        });
        crate::lifted::large(ui, from, rect);
        let grab = if response.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab };
        let response = response.on_hover_cursor(grab);
        if response.drag_stopped() { return Some(Turned::Release) }
        if response.is_pointer_button_down_on() { crate::kit::grips(ui.ctx()) }
    let d = response.drag_delta();
        let k = 3.0 / rect.width().max(1.0);
        (d != egui::Vec2::ZERO).then(|| Turned::Drag(d.x * k, d.y * k))
    }
}

/// What a player's controls ask of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Restart,
    Back,
    Play,
    Forward,
    Speed,
}

/// The speed that follows one as its button is pressed.
pub fn next_speed(now: f32) -> f32 { match now { s if s < 0.75 => 1.0, s if s < 1.5 => 2.0, _ => 0.5 } }

/// A player's controls, on a line in the middle of the room; the few that matter where it is narrow.
pub fn controls(ui: &mut Ui, plays: bool, speed: f32) -> Option<Control> {
    use crate::press::{Bit, Look, W, press};
    use crate::{icon, kit, theme::ink3};
    use qbix_core::t;
    let asked = std::cell::Cell::new(None);
    let round = |ui: &mut Ui, g, c: Control| {
        let side = kit::tool_size();
        if press(Look::Ghost, vec![Bit::Icon(g, if kit::phone() { 20.0 } else { 17.0 }, ink3())]).width(W::Fixed(side)).height(side).padding(0.0, 0.0).show(ui).clicked() { asked.set(Some(c)) }
    };
    let speeds = crate::press::width(ui, "0.5×", 13.0, 600) + 20.0;
    // As wide whatever they say: nothing beside them moves.
    let wide = [t("Play"), t("Pause")].iter().map(|s| crate::press::width(ui, s, 14.0, 600)).fold(0.0, f32::max) + 22.0 + 28.0;
    let brief = ui.available_width() < 3.0 * kit::tool_size() + wide + speeds + 4.0 * 4.0;
    kit::centre_row(ui, "player", 4.0, |ui| {
        if !brief { round(ui, icon::RESET, Control::Restart) }
        round(ui, icon::PREVIOUS, Control::Back);
        let tall = if kit::phone() { 44.0 } else { 40.0 };
        let sign = if plays { icon::PAUSE } else { icon::PLAY };
        if brief {
            if press(Look::Primary, vec![Bit::Icon(sign, 17.0, crate::theme::on_acc())]).width(W::Fixed(tall)).height(tall).padding(0.0, 0.0).show(ui).clicked() { asked.set(Some(Control::Play)) }
            return round(ui, icon::NEXT, Control::Forward);
        }
        if kit::button(Look::Primary, Some(sign), if plays { t("Pause") } else { t("Play") }, false).padding(14.0, 0.0).width(W::Fixed(wide)).height(tall).show(ui).clicked() { asked.set(Some(Control::Play)) }
        round(ui, icon::NEXT, Control::Forward);
        if kit::button(Look::Soft, None, format!("{speed}×"), true).padding(10.0, 0.0).width(W::Fixed(speeds)).height(if kit::phone() { 44.0 } else { 32.0 }).show(ui).clicked() { asked.set(Some(Control::Speed)) }
    });
    asked.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The other way, every case's algorithm leads from the cube it solves back to the case, as its picture shows it.
    #[test]
    fn an_algorithm_undone_makes_its_case() {
        for id in ["PLL T", "OLL 21", "F2L 1"] {
            let c = qbix_core::catalog::catalog().case(id).unwrap();
            let made = || Player::new(3, &c.setup, &c.algorithms[0].executable(), Mask::for_stage(&c.stage));
            let (case, back) = (made(), made().undone());
            let after = |p: &Player| { let mut cube = p.start.clone(); for m in &p.moves { cube.apply(m); } cube };
            assert!(after(&back).same_up_to_turning(&case.start) && back.start.same_up_to_turning(&after(&case)) && !back.start.same_up_to_turning(&case.start) && back.moves.len() == case.moves.len(), "{id}");
        }
    }
}
