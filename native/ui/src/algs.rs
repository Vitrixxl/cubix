//! The algorithms: a puzzle's method, its steps as the page's tabs, each step's cases drawn in a grid. A case opens in
//! the drawer: its picture, its algorithm, learned or not, played on a 3D cube, its other algorithms. A step without
//! cases (an intuitive one) explains itself, with its moves.
use crate::ctx::Ctx;
use crate::diagram::{self, Player, Turned};
use crate::icon;
use crate::kit::{self, tx, tx1};
use crate::page::{Drawer, View, piece};
use crate::press::{Bit, Look, W, press};
use crate::shell;
use crate::spring::Spring;
use crate::task::Task;
use crate::theme::*;
use egui::{Align, Margin, Rect, Sense, Ui, pos2, vec2};
use qbix_core::catalog::{Case, catalog};
use qbix_core::methods::{self, Method, Step};
use qbix_core::{t, tf};

#[derive(Debug, Clone)]
pub enum Msg {
    Menu(bool),
    Puzzle(String),
    Method(String),
    Step(usize),
    Set(String),
    Case(String),
    Drawer(Option<Pane>),
    Learned(String, bool),
    Choose(String, String),
    Play,
    Back,
    Forward,
    Restart,
    Speed,
    Drag(f32, f32),
    DragEnd,
    Query(String),
    /// Train these cases (the app takes it to the training).
    Train(Vec<String>),
    /// Practise an intuitive step (the cross…).
    TrainSteps(String),
    /// An intuitive step marked mastered, or not.
    Mastered(String, bool),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pane {
    Case,
    Algs,
}

pub struct Page {
    case: Option<String>,
    pane: Pane,
    open: bool,
    player: Option<Player>,
    menu: Spring,
    menu_open: bool,
    query: String,
}

/// A case's algorithm as the player turns it: the learned one first.
fn chosen<'a>(ctx: &'a Ctx, c: &'a Case) -> Option<String> {
    ctx.store.learned.get(&c.id).and_then(|a| a.first().cloned()).or_else(|| c.algorithms.first().map(|a| a.executable()))
}

impl Page {
    pub fn new() -> Self { Self { case: None, pane: Pane::Case, open: false, player: None, menu: Spring::smooth(0.0), menu_open: false, query: String::new() } }

    fn puzzle(ctx: &Ctx) -> String { ctx.store.settings.pref("algs.puzzle").unwrap_or("333").to_string() }

    fn method(ctx: &Ctx) -> Option<&'static Method> {
        let p = Self::puzzle(ctx);
        let all = methods::of(&p);
        let id = ctx.store.settings.pref(&format!("algs.method.{p}")).map(String::from).unwrap_or_else(|| if p == "333" { "cfop".into() } else { all.first().map_or_else(String::new, |m| m.id.clone()) });
        all.iter().copied().find(|m| m.id == id).or_else(|| all.first().copied())
    }

    fn step_index(ctx: &Ctx) -> usize {
        let m = Self::method(ctx);
        let i: usize = m.and_then(|m| ctx.store.settings.pref(&format!("algs.step.{}", m.id))).and_then(|s| s.parse().ok()).unwrap_or_else(|| m.and_then(|m| m.steps.iter().position(|s| !s.sets.is_empty())).unwrap_or(0));
        i.min(m.map_or(0, |m| m.steps.len().saturating_sub(1)))
    }

    fn step(ctx: &Ctx) -> Option<&'static Step> { Self::method(ctx).and_then(|m| m.steps.get(Self::step_index(ctx))) }

    fn set(ctx: &Ctx) -> Option<String> {
        let step = Self::step(ctx)?;
        let chosen = ctx.store.settings.pref(&format!("algs.set.{}", step.title)).map(String::from);
        chosen.filter(|s| step.sets.contains(s)).or_else(|| step.sets.first().cloned())
    }

    /// Opens the page on a case (from the training or a search).
    pub fn show(&mut self, id: &str, ctx: &Ctx) {
        self.case = Some(id.to_string());
        self.pane = Pane::Case;
        self.open = true;
        self.load_player(ctx);
    }

    fn load_player(&mut self, ctx: &Ctx) {
        self.player = self.case.as_deref().and_then(|id| catalog().case(id)).and_then(|c| {
            let n = c.size()?;
            Some(Player::new(n, &c.setup, &chosen(ctx, c).unwrap_or_default(), crate::cube3d::Mask::for_stage(&c.stage)))
        });
    }

    pub fn step_motion(&mut self, dt: f32) -> bool {
        let mut moving = self.menu.step(dt);
        if let Some(p) = &mut self.player { moving |= p.step(dt) }
        moving
    }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        match msg {
            Msg::Menu(open) => {
                self.menu_open = open;
                self.menu.to(open as u8 as f32);
            }
            Msg::Puzzle(p) => {
                ctx.store.settings.set_pref("algs.puzzle", p);
                self.open = false;
                ctx.changed();
            }
            Msg::Method(m) => {
                let p = Self::puzzle(ctx);
                ctx.store.settings.set_pref(&format!("algs.method.{p}"), m);
                self.menu_open = false;
                self.menu.to(0.0);
                self.open = false;
                ctx.changed();
            }
            Msg::Step(i) => {
                if let Some(m) = Self::method(ctx) { ctx.store.settings.set_pref(&format!("algs.step.{}", m.id), i.to_string()) }
                self.query.clear();
                ctx.changed();
            }
            Msg::Set(s) => {
                if let Some(step) = Self::step(ctx) { ctx.store.settings.set_pref(&format!("algs.set.{}", step.title), s) }
                ctx.changed();
            }
            Msg::Case(id) => {
                if self.open && self.case.as_deref() == Some(&id) && self.pane == Pane::Case {
                    self.open = false;
                } else {
                    self.show(&id, ctx);
                }
            }
            Msg::Drawer(Some(p)) => {
                self.pane = p;
                self.open = true;
            }
            Msg::Drawer(None) => self.open = false,
            Msg::Learned(id, on) => {
                let algs = ctx.store.learned.get(&id).cloned().unwrap_or_default();
                ctx.store.set_learned(&id, on, algs);
                ctx.changed();
            }
            Msg::Choose(id, alg) => {
                ctx.store.set_learned(&id, true, vec![alg]);
                ctx.changed();
                self.load_player(ctx);
                self.pane = Pane::Case;
            }
            Msg::Play => if let Some(p) = &mut self.player { p.play() },
            Msg::Back => if let Some(p) = &mut self.player { p.back() },
            Msg::Forward => if let Some(p) = &mut self.player { p.forward() },
            Msg::Restart => if let Some(p) = &mut self.player { p.restart() },
            Msg::Speed => if let Some(p) = &mut self.player { p.speed = match p.speed { s if s < 0.75 => 1.0, s if s < 1.5 => 2.0, _ => 0.5 } },
            Msg::Drag(x, y) => if let Some(p) = &mut self.player { p.turn_view(x, y) },
            Msg::DragEnd => if let Some(p) = &mut self.player { p.settle_view() },
            Msg::Query(q) => self.query = q,
            Msg::Mastered(key, on) => {
                ctx.store.settings.set_pref(&key, if on { "1" } else { "" });
                ctx.changed();
            }
            Msg::Train(_) | Msg::TrainSteps(_) => {}
        }
        Task::none()
    }

    pub fn escape(&mut self) {
        if self.menu_open {
            self.menu_open = false;
            self.menu.to(0.0);
        } else {
            self.open = false;
        }
    }

    fn learned_of(ctx: &Ctx, sets: &[String]) -> (usize, usize) {
        let mut n = 0;
        let mut learned = 0;
        for s in sets {
            for c in catalog().cases_of_set(s) {
                n += 1;
                learned += ctx.store.is_learned(&c.id) as usize;
            }
        }
        (learned, n)
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let puzzle = Self::puzzle(ctx);
        let method = Self::method(ctx);
        let label = format!("{}{}", t(&qbix_core::puzzles::puzzle(&puzzle).label), method.map_or_else(String::new, |m| format!(" · {}", t(&m.name))));
        let step_i = Self::step_index(ctx);
        let body_puzzle = puzzle.clone();
        let mut view = View::new(t("Algs"), move |ui: &mut Ui, out: &mut Vec<Msg>| match (method, Self::step(ctx)) {
            (Some(_), Some(_)) if !self.query.trim().is_empty() => self.search(ui, ctx, &body_puzzle, out),
            (Some(_), Some(step)) if !step.sets.is_empty() => self.cases(ui, ctx, step, out),
            (Some(_), Some(step)) => self.explain(ui, ctx, step, &body_puzzle, out),
            _ => kit::middle(ui, "no-method", |ui| kit::empty(ui, t("No method yet"), t("This puzzle's algorithms are coming."))),
        });
        if let Some(m) = method {
            view.tabs = m.steps.iter().enumerate().map(|(i, s)| {
                let (l, n) = Self::learned_of(ctx, &s.sets);
                let done = n == 0 && ctx.store.settings.pref(&format!("course.{puzzle}.{}", s.title)) == Some("1");
                let name = if n > 0 && !ctx.phone && m.steps.len() < 7 { format!("{} {l}/{n}", t(&s.title)) } else if done { format!("{} ✓", t(&s.title)) } else { t(&s.title) };
                (name, Msg::Step(i), i == step_i)
            }).collect();
        }
        let (open, menu_open, phone, has_case) = (self.open, self.menu_open, ctx.phone, self.case.is_some());
        view.tools = vec![
            piece(move |ui, out| if crate::picker::button(ui, label, menu_open, 1.0) { out.push(Msg::Menu(!menu_open)) }),
            piece(move |ui, out| {
                let bits = vec![Bit::Icon(if phone { icon::PANEL_BOTTOM } else { icon::PANEL_RIGHT }, 18.0, if open { acc_ink() } else { ink3() })];
                if press(if open { Look::Tonal } else { kit::tool_look() }, bits).width(W::Fixed(kit::tool_size())).height(kit::tool_size()).radius(10.0).padding(0.0, 0.0).enabled(has_case).show(ui).clicked() { out.push(Msg::Drawer(if open { None } else { Some(Pane::Case) })) }
            }),
        ];
        view.drawer = self.drawer(ctx);
        if self.menu.value > 0.002 {
            let (m, right) = (self.menu.value, if phone { 20.0 } else { 40.0 + 360.0 * ctx.drawer + 44.0 });
            view.overlay = Some(piece(move |ui, out| shell::popover(ui, phone, m, Msg::Menu(false), 76.0, right, out, |ui, out| self.menu_view(ui, ctx, &puzzle, out))));
        }
        view
    }

    fn menu_view(&self, ui: &mut Ui, ctx: &Ctx, puzzle: &str, out: &mut Vec<Msg>) {
        let current = Self::method(ctx).map(|m| m.id.clone());
        egui::Frame::new().inner_margin(8).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                let (lw, rw) = if ctx.phone { (130.0, 180.0) } else { (170.0, 230.0) };
                ui.allocate_ui(vec2(lw, 0.0), |ui| {
                    kit::column(ui, 10.0, |ui| {
                        kit::label(ui, t("Puzzle"));
                        kit::column(ui, 2.0, |ui| {
                            for p in qbix_core::puzzles::puzzles().iter().filter(|p| p.relay.is_empty() && !methods::of(&p.id).is_empty()) {
                                let on = p.id == puzzle;
                                if press(Look::Tab { on }, vec![Bit::Text(t(&p.label), 14.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), Bit::Fill]).width(W::Fixed(lw)).height(36.0).radius(8.0).padding(10.0, 0.0).show(ui).clicked() { out.push(Msg::Puzzle(p.id.clone())) }
                            }
                        });
                    });
                });
                ui.allocate_ui(vec2(rw, 0.0), |ui| {
                    kit::column(ui, 10.0, |ui| {
                        kit::label(ui, t("Method"));
                        kit::column(ui, 2.0, |ui| {
                            for m in methods::of(puzzle) {
                                let on = current.as_deref() == Some(&m.id);
                                let lines = Bit::Lines(vec![(t(&m.name), 14.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), (t(&m.level), 12.0, 400, ink3())], 1.0);
                                if press(Look::Tab { on }, vec![lines, Bit::Fill]).width(W::Fixed(rw)).height(48.0).radius(8.0).padding(10.0, 0.0).show(ui).clicked() { out.push(Msg::Method(m.id.clone())) }
                            }
                        });
                    });
                });
            });
        });
    }

    /// A case in a grid: its diagram and its name in a tile. Once learned the tile says so at a glance: tinted and
    /// edged in green, a check in its corner, its name in full ink; a case still to learn stays plain, its name muted.
    fn card(&self, ui: &mut Ui, ctx: &Ctx, c: &Case, size: f32, named: bool, out: &mut Vec<Msg>) {
        let learned = ctx.store.is_learned(&c.id);
        let on = self.open && self.case.as_deref() == Some(c.id.as_str());
        let inner = size + 22.0;
        // One line each, cut where too long: every tile of a grid is as tall as the others.
        let name = crate::press::galley1(ui, c.title().to_string(), 13.0, if learned { 600 } else { 500 }, if learned { ink() } else { ink3() }, inner);
        let detail = named.then(|| crate::press::galley1(ui, c.detail().unwrap_or_default().to_string(), 12.0, 400, ink3(), inner));
        let h = 10.0 + size + 5.0 + name.size().y + detail.as_ref().map_or(0.0, |d| 5.0 + d.size().y) + 10.0;
        let (rect, _) = ui.allocate_exact_size(vec2(inner + 12.0, h), Sense::hover());
        if !ui.is_rect_visible(rect) { return }
        let pressed = press(Look::Chip { on }, vec![]).radius(12.0).padding(0.0, 0.0).id(("case", c.id.as_str())).show_at(ui, rect).clicked();
        if learned && !on { crate::surface::boxed(ui.painter(), rect, 16.8, fade(ok(), 0.09), fade(ok(), 0.45)) }
        let pic = Rect::from_min_size(pos2(rect.center().x - size / 2.0, rect.top() + 10.0), vec2(size, size));
        diagram::draw_case(ui, pic, c);
        let mut y = pic.bottom() + 5.0;
        ui.painter().galley(pos2(rect.center().x - name.size().x / 2.0, y), name.clone(), egui::Color32::WHITE);
        y += name.size().y + 5.0;
        if let Some(d) = detail { ui.painter().galley(pos2(rect.center().x - d.size().x / 2.0, y), d, egui::Color32::WHITE) }
        if learned {
            let at = pos2(rect.right() - 6.0 - 9.0, rect.top() + 10.0 + 9.0);
            ui.painter().circle_filled(at, 9.0, ok());
            kit::icon_at(ui.painter(), at, icon::CHECK, 11.0, sheet());
        }
        if pressed { out.push(Msg::Case(c.id.clone())) }
    }

    /// Tiles that wrap onto the next row, 8 apart.
    fn grid<'c>(&self, ui: &mut Ui, ctx: &Ctx, cases: impl IntoIterator<Item = &'c Case>, size: f32, out: &mut Vec<Msg>) {
        // A line under every name when one of them has a name of its own.
        let cases: Vec<&Case> = cases.into_iter().collect();
        let named = cases.iter().any(|c| c.detail().is_some());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for c in cases { self.card(ui, ctx, c, size, named, out) }
        });
    }

    fn cases(&self, ui: &mut Ui, ctx: &Ctx, step: &'static Step, out: &mut Vec<Msg>) {
        let set = Self::set(ctx).unwrap_or_default();
        // A phone's row holds four tiles exactly: none hangs alone under three.
        let size = if ctx.phone { ((ctx.width - 40.0 - 8.0 - 24.0) / 4.0 - 34.0).floor().max(36.0) } else { 86.0 };
        let ids: Vec<String> = catalog().cases_of_set(&set).map(|c| c.id.clone()).collect();
        let learning: Vec<String> = ids.iter().filter(|id| ctx.store.is_learned(id)).cloned().collect();
        let (total, known) = (ids.len(), learning.len());
        // Training takes the cases learned, or the whole set while none is.
        let train_label = if learning.is_empty() { t("Send set to Training") } else { t("Train the learned cases") };
        let train_ids = if learning.is_empty() { ids } else { learning };
        let about = format!("{} · {}", catalog().set(&set).map_or_else(String::new, |s| t(&s.description)), tf("{0} of {1} learned", &[&known, &total]));
        let search_field = |ui: &mut Ui, width: f32, out: &mut Vec<Msg>| {
            let mut query = self.query.clone();
            let r = ui.allocate_ui(vec2(width, 40.0), |ui| kit::field(ui, &t("Search by name or by moves"), &mut query)).inner;
            if r.changed() { out.push(Msg::Query(query)) }
        };
        let phone = ctx.phone;
        let body = |ui: &mut Ui, out: &mut Vec<Msg>| {
            ui.spacing_mut().item_spacing.y = 14.0;
            // On a phone the words stay at the top; what is pressed (the search, the training) goes to the foot.
            if phone {
                kit::small(ui, about.clone());
            } else {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let room = ui.available_width() - 280.0 - 10.0 - crate::press::galley(ui, train_label.clone(), 13.0, 600, ink(), f32::INFINITY).size().x - 24.0 - 10.0;
                    ui.allocate_ui(vec2(room, 40.0), |ui| {
                        ui.set_min_width(room);
                        ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| kit::small(ui, about.clone()))
                    });
                    search_field(ui, 280.0, out);
                    if kit::button(Look::Soft, None, train_label.clone(), true).show(ui).clicked() { out.push(Msg::Train(train_ids.clone())) }
                });
            }
            if step.sets.len() > 1 {
                let sets: Vec<&qbix_core::catalog::Set> = step.sets.iter().filter_map(|s| catalog().set(s)).collect();
                let items: Vec<(String, bool)> = sets.iter().map(|s| (t(&s.label), s.id == set)).collect();
                if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Set(sets[i].id.clone())) }
            }
            let groups = catalog().groups(&set);
            let many = groups.len() > 1;
            kit::scroll(ui, "cases", |ui| {
                egui::Frame::new().inner_margin(Margin { right: if phone { 8 } else { 14 }, bottom: if phone { 4 } else { 20 }, ..Margin::ZERO }).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    for (group, cases) in groups {
                        if many {
                            ui.add_space(14.0);
                            kit::label(ui, t(&group));
                        }
                        self.grid(ui, ctx, cases, size, out);
                    }
                });
            });
        };
        if !phone { return body(ui, out) }
        kit::with_foot(
            ui,
            "cases-foot",
            14.0,
            out,
            |ui, out| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let w = ui.available_width() - 8.0 - crate::press::galley(ui, t("Train"), 14.0, 600, ink(), f32::INFINITY).size().x - 32.0 - 22.0;
                    search_field(ui, w, out);
                    if kit::button(Look::Soft, Some(icon::TARGET), t("Train"), false).show(ui).clicked() { out.push(Msg::Train(train_ids.clone())) }
                });
            },
            |ui, out| body(ui, out),
        );
    }

    fn search(&self, ui: &mut Ui, ctx: &Ctx, puzzle: &str, out: &mut Vec<Msg>) {
        let found = catalog().search(puzzle, self.query.trim());
        let size = if ctx.phone { 70.0 } else { 86.0 };
        ui.spacing_mut().item_spacing.y = 18.0;
        ui.horizontal(|ui| {
            let field_w = if ctx.phone { 200.0 } else { 280.0 };
            let room = ui.available_width() - field_w - 8.0;
            ui.allocate_ui(vec2(room, 40.0), |ui| {
                ui.set_min_width(room);
                ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| kit::small(ui, qbix_core::i18n::plural(found.len(), "{0} case", "{0} cases")))
            });
            let mut query = self.query.clone();
            let r = ui.allocate_ui(vec2(field_w, 40.0), |ui| kit::field(ui, &t("Search by name or by moves"), &mut query)).inner;
            if r.changed() { out.push(Msg::Query(query)) }
        });
        if found.is_empty() {
            kit::middle(ui, "nothing", |ui| kit::empty(ui, t("Nothing found"), t("Try a case's name (Sune, T, OLL 21) or a few moves.")));
        } else {
            kit::scroll(ui, "found", |ui| self.grid(ui, ctx, found, size, out));
        }
    }

    /// A step without cases: what to do, its moves on cubes, its tips.
    fn explain(&self, ui: &mut Ui, ctx: &Ctx, step: &'static Step, puzzle: &str, out: &mut Vec<Msg>) {
        let n = qbix_core::puzzles::puzzle(puzzle).cube_size;
        let mask = crate::cube3d::Mask::for_name(step.mask.as_deref());
        let alg_card = |ui: &mut Ui, a: &'static qbix_core::methods::MethodAlg| {
            kit::panel(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    if let Some(n) = n {
                        let setup = a.setup.clone().unwrap_or_else(|| qbix_core::alg::invert(&a.alg));
                        diagram::moves(ui, &setup, n, mask, matches!(mask, crate::cube3d::Mask::Oll | crate::cube3d::Mask::Pll), false, 84.0);
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        tx(ui, a.alg.clone(), 16.0, 600, ink());
                        tx(ui, t(&a.name), 13.0, 400, ink3());
                        if let Some(note) = &a.note { kit::small(ui, t(note)); }
                        if !a.alternatives.is_empty() { kit::small(ui, format!("{} {}", t("Also:"), a.alternatives.join(" · "))); }
                    });
                });
            });
        };
        let prose = |ui: &mut Ui, s: String| {
            let mut job = egui::text::LayoutJob::simple(s, egui::FontId::new(16.0, text(400)), mix(ink(), ink3(), 0.25).into(), ui.available_width());
            for section in &mut job.sections { section.format.line_height = Some(16.0 * 1.6) }
            ui.add(egui::Label::new(job).selectable(false));
        };
        let key = format!("course.{puzzle}.{}", step.title);
        let mastered = ctx.store.settings.pref(&key) == Some("1");
        kit::cols(
            ui,
            ctx.phone,
            "explain",
            out,
            |ui, out| {
                ui.set_max_width(620.0);
                ui.spacing_mut().item_spacing.y = 12.0;
                prose(ui, t(&step.text));
                if !step.tips.is_empty() {
                    ui.add_space(14.0);
                    tx(ui, t("Tips"), 17.0, 600, ink());
                    for tip in &step.tips {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            tx1(ui, "•", 16.0, 400, ink3());
                            ui.vertical(|ui| prose(ui, t(tip)));
                        });
                    }
                }
                if let Some(m) = &step.missing { kit::small(ui, t(m)); }
                ui.add_space(10.0);
                kit::row(ui, 8.0, |ui| {
                    if step.train.as_deref() == Some("cross") && kit::button(Look::Primary, None, t("Practise in Training"), false).show(ui).clicked() { out.push(Msg::TrainSteps("cross-5".into())) }
                    let b = if mastered { kit::button(Look::Tonal, Some(icon::CHECK), t("Mastered"), false) } else { kit::button(Look::Soft, None, t("Mark as mastered"), false) };
                    if b.show(ui).clicked() { out.push(Msg::Mastered(key.clone(), !mastered)) }
                });
            },
            |ui, _| {
                ui.spacing_mut().item_spacing.y = 32.0;
                if !step.algs.is_empty() {
                    kit::sec(ui, t("Algorithms"), None, |ui| kit::rows(ui, |ui| for a in &step.algs { alg_card(ui, a) }));
                }
                if !step.help.is_empty() {
                    kit::sec(ui, t("Useful moves"), None, |ui| kit::rows(ui, |ui| for a in &step.help { alg_card(ui, a) }));
                }
            },
        );
    }

    fn drawer<'a>(&'a self, ctx: &'a Ctx) -> Option<Drawer<'a, Msg>> {
        let c = catalog().case(self.case.as_deref()?)?;
        let pane = self.pane;
        let (title, back) = match pane {
            Pane::Case => (c.title().to_string(), None),
            Pane::Algs => (t("Other algorithms"), Some(Msg::Drawer(Some(Pane::Case)))),
        };
        let sub = Some(c.detail().map_or_else(|| format!("{} · {}", t(&c.set_label), t(&c.group)), |d| format!("{d} · {}", t(&c.set_label))));
        let body = piece(move |ui: &mut Ui, out: &mut Vec<Msg>| match pane {
            Pane::Case => self.case_view(ui, ctx, c, out),
            Pane::Algs => self.algs_view(ui, ctx, c, out),
        });
        Some(Drawer { wide: false, open: self.open, key: format!("{}:{:?}", c.id, self.pane), title, sub, back, close: Msg::Drawer(None), body })
    }

    fn case_view(&self, ui: &mut Ui, ctx: &Ctx, c: &Case, out: &mut Vec<Msg>) {
        let learned = ctx.store.is_learned(&c.id);
        let alg = chosen(ctx, c).unwrap_or_default();
        let others = c.algorithms.len().saturating_sub(1);
        kit::with_foot(
            ui,
            "case-foot",
            14.0,
            out,
            |ui, out| if kit::button(Look::Primary, None, t("Train this case"), false).width(W::Fill).show(ui).clicked() { out.push(Msg::Train(vec![c.id.clone()])) },
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 14.0;
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 14.0;
                    match &self.player {
                        Some(p) => match p.view(ui, if ctx.phone { 200.0 } else { 236.0 }) {
                            Some(Turned::Drag(x, y)) => out.push(Msg::Drag(x, y)),
                            Some(Turned::Release) => out.push(Msg::DragEnd),
                            None => {}
                        },
                        None => {
                            diagram::case(ui, c, 200.0);
                        }
                    }
                    if let Some(p) = &self.player {
                        kit::centre_row(ui, "player", 4.0, |ui| {
                            let b = |ui: &mut Ui, g, m: Msg, out: &mut Vec<Msg>| if press(Look::Ghost, vec![Bit::Icon(g, 17.0, ink3())]).width(W::Fixed(36.0)).height(36.0).radius(9.0).padding(0.0, 0.0).show(ui).clicked() { out.push(m) };
                            b(ui, icon::RESET, Msg::Restart, out);
                            b(ui, icon::PREVIOUS, Msg::Back, out);
                            if kit::button(Look::Primary, Some(if p.playing { icon::PAUSE } else { icon::PLAY }), if p.playing { t("Pause") } else { t("Play") }, false).show(ui).clicked() { out.push(Msg::Play) }
                            b(ui, icon::NEXT, Msg::Forward, out);
                            if kit::button(Look::Soft, None, format!("{}×", p.speed), true).show(ui).clicked() { out.push(Msg::Speed) }
                        });
                    }
                    // The moves as tokens: the one just played on the accent, those before it muted.
                    match &self.player {
                        Some(p) => {
                            ui.add_space(4.0);
                            kit::centre_row(ui, "moves", 4.0, |ui| {
                                for (i, m) in p.moves.iter().enumerate() {
                                    let (now, done) = (i + 1 == p.at, i < p.at);
                                    egui::Frame::new().fill(if now { acc() } else { Color::TRANSPARENT }.into()).corner_radius(6).stroke(egui::Stroke::new(if now { 0.0 } else { 1.0 }, line())).inner_margin(Margin::symmetric(7, 4)).show(ui, |ui| tx1(ui, m.clone(), 14.0, 600, if now { on_acc() } else if done { ink3() } else { ink() }));
                                }
                            });
                        }
                        None => {
                            tx(ui, alg.clone(), 17.0, 600, ink());
                        }
                    }
                });
                kit::column(ui, 4.0, |ui| {
                    if let Some(p) = &c.probability { kit::small(ui, tf("Probability {0}", &[p])); }
                    if let Some(n) = &c.notes { kit::small(ui, t(n)); }
                });
                kit::sec(ui, t("Status"), None, |ui| {
                    egui::Frame::new().fill(track().into()).corner_radius(15).inner_margin(4).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for (label, value) in [(t("New"), false), (t("Learned"), true)] {
                                let on = learned == value;
                                if press(Look::Tab { on }, vec![Bit::Text(label, 14.0, 500, if on { ink() } else { ink3() })]).height(32.0).radius(8.0).padding(18.0, 0.0).show(ui).clicked() { out.push(Msg::Learned(c.id.clone(), value)) }
                            }
                        });
                    });
                });
                kit::rows(ui, |ui| if kit::line(t("Other algorithms")).sub(qbix_core::i18n::plural(others, "{0} more", "{0} more")).on(others > 0).show(ui) { out.push(Msg::Drawer(Some(Pane::Algs))) });
            },
        );
    }

    fn algs_view(&self, ui: &mut Ui, ctx: &Ctx, c: &Case, out: &mut Vec<Msg>) {
        let current = chosen(ctx, c).unwrap_or_default();
        ui.spacing_mut().item_spacing.y = 14.0;
        kit::small(ui, t("Choose the one you use: it is the one shown, played and trained."));
        kit::scroll(ui, "algorithms", |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for a in &c.algorithms {
                let on = a.executable() == current;
                let mut meta = vec![];
                if let Some(v) = a.votes { meta.push(tf("{0} votes", &[&v])) }
                meta.push(tf("{0} moves", &[&qbix_core::alg::move_count(&a.alg)]));
                if let Some(g) = &a.generator { meta.push(g.clone()) }
                let mut made = false;
                kit::alg_line(a.display()).sub(meta.join(" · ")).right(|ui| {
                    if on {
                        tx1(ui, t("Main"), 13.0, 500, ink3());
                    } else {
                        made = kit::button(Look::Soft, None, t("Make main"), true).show(ui).clicked();
                    }
                }).show(ui);
                if made { out.push(Msg::Choose(c.id.clone(), a.executable())) }
            }
        });
    }
}
