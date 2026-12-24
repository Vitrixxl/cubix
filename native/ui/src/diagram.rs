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
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let names: Vec<_> = cases.iter().take_while(|k| k.set == c.set).filter_map(name).filter(|n| !t.contains_key(n)).take(cores).collect();
        let drawn: Vec<_> = std::thread::scope(|s| names.iter().map(|n| s.spawn(|| crate::pictures::picture(n))).collect::<Vec<_>>().into_iter().map(|w| w.join().ok().flatten()).collect());
        t.extend(names.iter().zip(drawn).map(|(n, image)| (*n, image.map(|image| ui.ctx().load_texture(*n, image, egui::TextureOptions::LINEAR)))));
        t[wanted].clone()
    })
}

/// How a case is drawn: in 3D even when its stage reads from above (`solid`), and with the stickers of the sides
/// turned away that matter to it (`hints`).
#[derive(Clone, Copy, Default, PartialEq)]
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
    let top = cube3d::top_view(&c.stage) && !shown.solid;
    if !ui.is_rect_visible(rect) { return }
    let size = rect.width().min(rect.height());
    match c.size() {
        // A catalogue's case in 3D: its picture made once, kept while it stays in sight.
        Some(_) if !top && let Some(id) = catalog().case(&c.id).filter(|k| std::ptr::eq(*k, c)).map(|k| k.id.as_str()) => {
            let mut shapes = ui.ctx().memory_mut(|m| m.caches.cache::<egui::cache::FrameCache<Vec<egui::Shape>, Pictures>>().get((id, size.to_bits(), shown.hints, shown.room, crate::theme::revision())).clone());
            for s in &mut shapes {
                s.translate(rect.center().to_vec2());
            }
            ui.painter().extend(shapes);
        }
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
    let cube = case_cube(c.size().unwrap_or(3), moves);
    let mask = Mask::for_stage(&c.stage);
    if cube3d::top_view(&c.stage) && !shown.solid { cube3d::draw_top(ui.painter(), rect, &cube, &cube3d::CASE, mask) } else { cube3d::draw(ui.painter(), rect, &cube, &cube3d::CASE, mask, &View3::hinted(shown.hints, shown.room)) }
}

/// The 3D pictures of the cases in sight, by case, size and hints, drawn around the origin: a grid of F2L cases is
/// dozens of them, each hundreds of faces worked out from its setup. egui forgets those a frame did not draw.
#[derive(Default)]
struct Pictures;

impl egui::cache::ComputerMut<(&'static str, u32, bool, bool, u64), Vec<egui::Shape>> for Pictures {
    fn compute(&mut self, (id, size, hints, room, _): (&'static str, u32, bool, bool, u64)) -> Vec<egui::Shape> {
        let Some(c) = catalog().case(id) else { return vec![] };
        let cube = case_cube(c.size().unwrap_or(3), &c.setup);
        let side = f32::from_bits(size);
        cube3d::shapes(Rect::from_center_size(egui::Pos2::ZERO, vec2(side, side)), &cube, &cube3d::CASE, Mask::for_stage(&c.stage), &View3::hinted(hints, room))
    }
}

/// A picture of a cube after moves, with a mask (a method step's algorithms): from above when `top`.
pub fn moves(ui: &mut Ui, setup: &str, n: usize, mask: Mask, top: bool, size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    if ui.is_rect_visible(rect) {
        let (cube, scheme) = (case_cube(n, setup), &cube3d::CASE);
        if top { cube3d::draw_top(ui.painter(), rect, &cube, scheme, mask) } else { cube3d::draw(ui.painter(), rect, &cube, scheme, mask, &View3::default()) }
    }
    response
}

/// A 3×3 in the WCA colours after `setup`, turned whole by a drag to see its other sides; a new setup brings it back
/// to the usual angle. As large as `room` lets it be.
pub fn turnable(ui: &mut Ui, setup: &str, room: egui::Vec2) -> egui::Response {
    let (rect, response) = fit(ui, room, cube3d::REACH, Sense::drag());
    let id = response.id.with("angle");
    let (mut yaw, mut pitch) = ui.data(|d| d.get_temp::<(f32, f32, String)>(id)).filter(|a| a.2 == setup).map_or((View3::default().yaw, View3::default().pitch), |a| (a.0, a.1));
    let d = response.drag_delta();
    if d != egui::Vec2::ZERO {
        let k = 3.0 / rect.width().max(1.0);
        yaw += d.x * k;
        pitch = (pitch + d.y * k).clamp(-1.3, 1.3);
    }
    ui.data_mut(|data| data.insert_temp(id, (yaw, pitch, setup.to_string())));
    if ui.is_rect_visible(rect) {
        let mut cube = Cube::solved(3);
        cube.apply(&alg::expand(setup));
        cube3d::draw(ui.painter(), rect, &cube, &cube3d::WCA, Mask::Full, &View3 { yaw, pitch, ..View3::default() });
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
    about: std::rc::Rc<Vec<Vec<u8>>>,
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
        let about = std::rc::Rc::new(cube3d::subject(&start));
        Self { start, moves, at: 0, progress: 0.0, playing: false, speed: 1.0, mask, about, scheme: cube3d::CASE, yaw: Spring::smooth(view.yaw), pitch: Spring::smooth(view.pitch) }
    }

    pub fn play(&mut self) {
        if self.at >= self.moves.len() {
            self.at = 0;
            self.progress = 0.0;
        }
        self.playing = !self.playing;
    }

    pub fn forward(&mut self) {
        self.playing = false;
        if self.progress > 0.0 { self.progress = 0.0; self.at = (self.at + 1).min(self.moves.len()) } else if self.at < self.moves.len() { self.at += 1 }
    }

    pub fn back(&mut self) {
        self.playing = false;
        self.progress = 0.0;
        self.at = self.at.saturating_sub(1);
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

    fn state(&self) -> (Cube, View3) {
        let mut cube = self.start.clone();
        for m in &self.moves[..self.at.min(self.moves.len())] {
            cube.apply(m);
        }
        let mut view = View3 { yaw: self.yaw.value, pitch: self.pitch.value, about: Some(self.about.clone()), ..View3::default() };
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
        let (cube, view) = self.state();
        let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::drag());
        cube3d::draw(ui.painter(), rect, &cube, &self.scheme, self.mask, &view);
        let grab = if response.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab };
        let response = response.on_hover_cursor(grab);
        if response.drag_stopped() { return Some(Turned::Release) }
        let d = response.drag_delta();
        let k = 3.0 / rect.width().max(1.0);
        (d != egui::Vec2::ZERO).then(|| Turned::Drag(d.x * k, d.y * k))
    }
}
