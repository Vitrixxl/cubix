//! The algorithms: a puzzle's method, its steps as the page's tabs, each step's cases drawn in a grid. A case opens in
//! a dialog: its picture, its algorithm, learned or not, played on a 3D cube, its other algorithms. A step without
//! cases (an intuitive one) explains itself, with its moves.
use crate::block::{self, Block};
use crate::ctx::{Ctx, Memo};
use crate::diagram::{self, Player, Turned};
use crate::icon;
use crate::kit::{self, tx, tx1};
use crate::page::{View, piece};
use crate::press::{Bit, Look, W, press};
use crate::shell;
use crate::spring::Spring;
use crate::task::Task;
use crate::theme::*;
use egui::{Align, Margin, Rect, Sense, Ui, pos2, vec2};
use qbix_core::catalog::{Case, catalog};
use qbix_core::methods::{self, Method, Step};
use qbix_core::time::fmt_time;
use qbix_core::training::CaseStats;
use qbix_core::{t, tf};

#[derive(Debug, Clone)]
pub enum Msg {
    Menu(bool),
    Puzzle(String),
    Method(String),
    Step(usize),
    Set(String),
    Case(String),
    /// The case's dialog closed.
    Close,
    Learned(String, bool),
    Choose(String, String),
    Play,
    Back,
    Forward,
    Restart,
    /// The player stopped after this many moves (a move of the written algorithm pressed).
    Seek(usize),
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
    /// The cases chosen together (drawn round with the pointer, or pressed with Ctrl): all of them, or one more or
    /// one less.
    Select(Vec<String>),
    Toggle(String),
    /// The menu a right press opens, where, on which cases; or closed.
    Context(Option<(f32, f32, Vec<String>)>),
    /// Cases marked learned, or new, together.
    LearnAll(Vec<String>, bool),
}

pub struct Page {
    case: Option<String>,
    /// The case's dialog, coming and going.
    shown: Spring,
    open: bool,
    player: Option<Player>,
    menu: Spring,
    menu_open: bool,
    query: String,
    selected: Vec<String>,
    /// The right press's menu, kept while it leaves.
    context: Option<(egui::Pos2, Vec<String>)>,
    context_m: Spring,
    context_open: bool,
    /// How many of each step's cases are learned, for the puzzle and its method shown.
    learned: Memo<(String, String), Vec<(usize, usize)>>,
    /// Each case's tries, for its pace.
    stats: Memo<(), std::collections::HashMap<String, CaseStats>>,
}

/// The room between two cases of a grid.
const GAP: f32 = 4.0;

/// A case's algorithm as the player turns it: the learned one first.
fn chosen<'a>(ctx: &'a Ctx, c: &'a Case) -> Option<String> {
    ctx.store.learned.get(&c.id).and_then(|a| a.first().cloned()).or_else(|| c.algorithms.first().map(|a| a.executable()))
}

impl Page {
    pub fn new() -> Self { Self { case: None, shown: Spring::dialog(0.0), open: false, player: None, menu: Spring::dialog(0.0), menu_open: false, query: String::new(), selected: vec![], context: None, context_m: Spring::dialog(0.0), context_open: false, learned: Default::default(), stats: Default::default() } }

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
        self.shown.to(self.open as u8 as f32);
        self.context_m.to(self.context_open as u8 as f32);
        let mut moving = self.menu.step(dt) | self.shown.step(dt) | self.context_m.step(dt);
        if let Some(p) = &mut self.player { moving |= p.step(dt) }
        moving
    }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        // A selection is of the cases shown: another step, set, puzzle or method lets it go.
        if matches!(msg, Msg::Step(_) | Msg::Set(_) | Msg::Puzzle(_) | Msg::Method(_)) {
            self.selected.clear();
            self.context_open = false;
        }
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
            Msg::Select(ids) => self.selected = ids,
            Msg::Toggle(id) => {
                if let Some(i) = self.selected.iter().position(|x| *x == id) { self.selected.remove(i); } else { self.selected.push(id) }
            }
            Msg::Context(c) => {
                self.context_open = c.is_some();
                if let Some((x, y, ids)) = c { self.context = Some((egui::pos2(x, y), ids)) }
            }
            Msg::LearnAll(ids, on) => {
                for id in ids {
                    let algs = ctx.store.learned.get(&id).cloned().unwrap_or_default();
                    ctx.store.set_learned(&id, on, algs);
                }
                self.context_open = false;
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
                if self.open && self.case.as_deref() == Some(&id) {
                    self.open = false;
                } else {
                    self.show(&id, ctx);
                }
            }
            Msg::Close => self.open = false,
            Msg::Learned(id, on) => {
                let algs = ctx.store.learned.get(&id).cloned().unwrap_or_default();
                ctx.store.set_learned(&id, on, algs);
                ctx.changed();
            }
            Msg::Choose(id, alg) => {
                ctx.store.set_learned(&id, true, vec![alg]);
                ctx.changed();
                self.load_player(ctx);
            }
            Msg::Play => if let Some(p) = &mut self.player { p.play() },
            Msg::Back => if let Some(p) = &mut self.player { p.back() },
            Msg::Forward => if let Some(p) = &mut self.player { p.forward() },
            Msg::Restart => if let Some(p) = &mut self.player { p.restart() },
            Msg::Seek(n) => if let Some(p) = &mut self.player { p.seek(n) },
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
        if self.context_open {
            self.context_open = false;
        } else if !self.selected.is_empty() && !self.open {
            self.selected.clear();
        } else if self.menu_open {
            self.menu_open = false;
            self.menu.to(0.0);
        } else {
            self.open = false;
        }
    }

    /// How many of a step's cases are learned, and how many they are.
    fn learned_of(ctx: &Ctx, step: &Step) -> (usize, usize) {
        let ids = || step.sets.iter().flat_map(|s| catalog().cases_of_set(s));
        (ids().filter(|c| ctx.store.is_learned(&c.id)).count(), ids().count())
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let puzzle = Self::puzzle(ctx);
        let method = Self::method(ctx);
        let label = format!("{}{}", t(&qbix_core::puzzles::puzzle(&puzzle).label), method.map_or_else(String::new, |m| format!(" · {}", t(&m.name))));
        let step_i = Self::step_index(ctx);
        let body_puzzle = puzzle.clone();
        let cases = Self::step(ctx).is_some_and(|s| !s.sets.is_empty());
        let shown = Self::set(ctx).filter(|_| cases).and_then(|s| catalog().set(&s));
        let title = shown.map(|s| t(&s.label)).or_else(|| Self::step(ctx).map(|s| t(&s.title))).unwrap_or_else(|| t("Algs"));
        let mut view = View::new(title, move |ui: &mut Ui, out: &mut Vec<Msg>| match (method, Self::step(ctx)) {
            (Some(_), Some(step)) if !step.sets.is_empty() => self.cases(ui, ctx, step, out),
            (Some(_), Some(step)) => self.explain(ui, ctx, step, &body_puzzle, out),
            _ => kit::middle(ui, "no-method", |ui| kit::empty(ui, t("No method yet"), t("This puzzle's algorithms are coming."))),
        });
        if let Some(m) = method {
            let learned = self.learned.get(ctx, (puzzle.clone(), m.id.clone()), || m.steps.iter().map(|s| Self::learned_of(ctx, s)).collect());
            view.tabs = m.steps.iter().zip(learned.iter()).enumerate().map(|(i, (s, &(l, n)))| {
                let done = n == 0 && ctx.store.settings.pref(&format!("course.{puzzle}.{}", s.title)) == Some("1");
                let name = if n > 0 && !ctx.phone && m.steps.len() < 7 { format!("{} {l}/{n}", t(&s.title)) } else if done { format!("{} ✓", t(&s.title)) } else { t(&s.title) };
                (name, Msg::Step(i), i == step_i)
            }).collect();
        }
        // Cubes lie on the ground, and their colours are the only ones there: the page's own is for what is learned.
        view.block = Block { start: ctx.phone && cases, ..Block::none() };
        if let Some(set) = shown {
            let ids = || catalog().cases_of_set(&set.id);
            view.say = Some(tf("{0} of {1} learned", &[&ids().filter(|c| ctx.store.is_learned(&c.id)).count(), &ids().count()]));
        }
        let (menu_open, phone) = (self.menu_open, ctx.phone);
        view.tools = vec![piece(move |ui, out| if crate::picker::button(ui, label, menu_open, 1.0) { out.push(Msg::Menu(!menu_open)) })];
        // The menu of methods, and the case opened, each over the page as it comes and goes: in a dialog on the
        // desktop, in the sheet that rises from the bottom on a phone.
        let (m, shown) = (self.menu.value, self.shown.value);
        let opened = self.case.as_deref().and_then(|id| catalog().case(id));
        if phone && let Some(c) = opened {
            let detail = c.detail().map_or_else(|| format!("{} · {}", t(&c.set_label), t(&c.group)), |d| format!("{d} · {}", t(&c.set_label)));
            let body = piece(move |ui: &mut Ui, out: &mut Vec<Msg>| {
                kit::with_foot(
                    ui,
                    "case-foot",
                    14.0,
                    out,
                    |ui, out| if kit::button(Look::Primary, None, t("Train this case"), false).width(W::Fill).height(54.0).radius(12.0).show(ui).clicked() { out.push(Msg::Train(vec![c.id.clone()])) },
                    |ui, out| {
                        // The cube on the ground; what is one's own of the case (its time, its algorithm) on the page's
                        // colour, then what else there is to know of it.
                        kit::wide_scroll(ui, "case", |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            kit::inset(ui, |ui| ui.vertical_centered(|ui| self.player_view(ui, c, 250.0, 0.0, out)));
                            ui.add_space(18.0);
                            kit::band(ui, 0, 20.0, |ui| {
                                ui.spacing_mut().item_spacing.y = 12.0;
                                self.pace_view(ui, ctx, c);
                                self.algorithm_view(ui, ctx, c, out);
                            });
                            ui.add_space(22.0);
                            kit::inset(ui, |ui| self.rest_view(ui, ctx, c, out));
                        })
                    },
                )
            });
            view.drawer = Some(crate::page::Drawer { wide: false, open: self.open, key: c.id.clone(), title: c.title().to_string(), sub: Some(detail), back: None, close: Msg::Close, body });
        }
        let case = opened.filter(|_| !phone && shown > 0.002);
        let context_m = self.context_m.value;
        let context = self.context.clone().filter(|_| context_m > 0.002);
        if m > 0.002 || case.is_some() || context.is_some() {
            let right = if phone { 20.0 } else { 40.0 + 44.0 };
            view.overlay = Some(piece(move |ui, out| {
                if m > 0.002 { shell::popover(ui, phone, m, Msg::Menu(false), 76.0, right, out, |ui, out| self.menu_view(ui, ctx, &puzzle, out)) }
                if let Some(c) = case { self.case_dialog(ui, ctx, c, shown, out) }
                if let Some((at, ids)) = context { shell::menu_at(ui, context_m, at, Msg::Context(None), out, |ui, out| Self::context_view(ui, ctx, &ids, out)) }
            }));
        }
        view
    }

    /// What a right press offers for the cases it was on: train them, mark them learned or new, open the one.
    fn context_view(ui: &mut Ui, ctx: &Ctx, ids: &[String], out: &mut Vec<Msg>) {
        let n = ids.len();
        let learned = ids.iter().filter(|id| ctx.store.is_learned(id)).count();
        let item = |ui: &mut Ui, g: char, name: String, colour: Color| press(Look::Tab { on: false }, vec![Bit::Icon(g, 15.0, colour), Bit::Text(name, 14.0, 500, ink()), Bit::Fill]).width(W::Fill).height(36.0).radius(8.0).padding(10.0, 0.0).spacing(10.0).show(ui).clicked();
        if n > 1 {
            egui::Frame::new().inner_margin(Margin { left: 10, right: 10, top: 6, bottom: 6 }).show(ui, |ui| kit::label(ui, qbix_core::i18n::plural(n, "{0} case", "{0} cases")));
        }
        if n == 1 && item(ui, icon::EYE, t("Open"), ink3()) {
            out.push(Msg::Context(None));
            out.push(Msg::Case(ids[0].clone()));
        }
        if item(ui, icon::TARGET, if n == 1 { t("Train this case") } else { tf("Train these {0} cases", &[&n]) }, acc_ink()) {
            out.push(Msg::Context(None));
            out.push(Msg::Train(ids.to_vec()));
        }
        if learned < n && item(ui, icon::CHECK, t("Mark as learned"), ok()) { out.push(Msg::LearnAll(ids.to_vec(), true)) }
        if learned > 0 && item(ui, icon::RESET, t("Mark as new"), ink3()) { out.push(Msg::LearnAll(ids.to_vec(), false)) }
        if n > 1 && item(ui, icon::CLOSE, t("Let them go"), ink3()) {
            out.push(Msg::Context(None));
            out.push(Msg::Select(vec![]));
        }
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

    /// A case in a grid: its diagram, as large as its place, and its name under it, on the page's colour once learned.
    #[allow(clippy::too_many_arguments)]
    fn card<'c>(&self, ui: &mut Ui, ctx: &Ctx, c: &'c Case, w: f32, named: bool, rects: &mut Vec<(&'c str, Rect)>, out: &mut Vec<Msg>) {
        let on = self.selected.contains(&c.id) || (self.open && self.case.as_deref() == Some(c.id.as_str()));
        let size = w - if ctx.phone { 10.0 } else { 20.0 };
        // One line, cut where too long: every tile of a grid is as tall as the others.
        let detail = named.then(|| crate::press::galley1(ui, c.detail().unwrap_or_default(), 12.0, 500, ink3(), w - 4.0));
        let h = 6.0 + size + 4.0 + 24.0 + detail.as_ref().map_or(0.0, |d| 3.0 + d.size().y) + 8.0;
        let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        rects.push((&c.id, rect));
        if !ui.is_rect_visible(rect) { return }
        let response = press(if on { Look::Chip { on } } else { Look::Tab { on } }, vec![]).radius(12.0).padding(0.0, 0.0).id(("case", c.id.as_str())).show_at(ui, rect);
        // Ctrl adds it to the cases chosen or takes it out; a right press opens their menu (its own, outside them).
        let command = ui.input(|i| i.modifiers.command);
        let pressed = response.clicked() && !command;
        if response.clicked() && command { out.push(Msg::Toggle(c.id.clone())) }
        if response.secondary_clicked() && !ctx.phone && let Some(p) = response.interact_pointer_pos() {
            let ids = if self.selected.contains(&c.id) { self.selected.clone() } else { vec![c.id.clone()] };
            if ids.len() == 1 { out.push(Msg::Select(vec![])) }
            out.push(Msg::Context(Some((p.x, p.y, ids))));
        }
        let pic = Rect::from_min_size(pos2(rect.center().x - size / 2.0, rect.top() + 6.0), vec2(size, size));
        // A cube in 3D keeps a fifth of its square around it, a drawing from above none.
        diagram::draw_case(ui, if crate::cube3d::top_view(&c.stage) { pic.shrink(size * 0.06) } else { pic.expand(size * 0.05) }, c);
        kit::case_name(ui, &c.id, pos2(rect.center().x, pic.bottom() + 16.0), if self.query.trim().is_empty() { c.short() } else { c.title() }, w, ctx.store.is_learned(&c.id));
        if let Some(d) = detail { ui.painter().galley(pos2(rect.center().x - d.size().x / 2.0, pic.bottom() + 31.0), d, egui::Color32::WHITE) }
        if pressed { out.push(Msg::Case(c.id.clone())) }
    }

    /// Cases side by side, `w` wide each, wrapped onto as many rows as they take.
    fn grid<'c>(&self, ui: &mut Ui, ctx: &Ctx, cases: &[&'c Case], w: f32, rects: &mut Vec<(&'c str, Rect)>, out: &mut Vec<Msg>) {
        // A line under every name when one of them has a name of its own.
        let named = cases.iter().any(|c| c.named());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, 6.0);
            for c in cases { self.card(ui, ctx, c, w, named, rects, out) }
        });
    }

    fn cases(&self, ui: &mut Ui, ctx: &Ctx, step: &'static Step, out: &mut Vec<Msg>) {
        let set = Self::set(ctx).unwrap_or_default();
        // A phone's row holds four cases, five where a drawing from above and a short name are all they say.
        let across = if catalog().cases_of_set(&set).any(|c| !crate::cube3d::top_view(&c.stage) || c.named()) { 4.0 } else { 5.0 };
        let w = if ctx.phone { ((ctx.width - 2.0 * kit::margin() - GAP * (across - 1.0)) / across).floor().max(48.0) } else { 112.0 };
        // Training takes the cases learned, or the whole set while none is.
        // The cases chosen together first, when there are.
        let learning = catalog().cases_of_set(&set).any(|c| ctx.store.is_learned(&c.id));
        let train_label = if !self.selected.is_empty() { qbix_core::i18n::plural(self.selected.len(), "Train the {0} case chosen", "Train the {0} cases chosen") } else if learning { t("Train the learned cases") } else { t("Send set to Training") };
        let train_ids = || if !self.selected.is_empty() { self.selected.clone() } else { catalog().cases_of_set(&set).filter(|c| !learning || ctx.store.is_learned(&c.id)).map(|c| c.id.clone()).collect() };
        // A search looks among the step's cases (its sets' all), in their groups, named after their set when it has
        // several.
        let query = self.query.trim();
        let groups: Vec<(String, Vec<&Case>)> = if query.is_empty() {
            catalog().groups(&set)
        } else {
            step.sets.iter().flat_map(|s| {
                let label = catalog().set(s).map_or_else(String::new, |x| t(&x.label));
                catalog().groups(s).into_iter().map(move |(g, cs)| (if step.sets.len() > 1 { format!("{label} · {}", t(&g)) } else { t(&g) }, cs)).collect::<Vec<_>>()
            }).map(|(g, cs)| (g, cs.into_iter().filter(|c| c.matches(query)).collect::<Vec<_>>())).filter(|(_, cs)| !cs.is_empty()).collect()
        };
        let found: usize = groups.iter().map(|g| g.1.len()).sum();
        let about = if query.is_empty() { catalog().set(&set).map_or_else(String::new, |s| t(&s.description)) } else { qbix_core::i18n::plural(found, "{0} case", "{0} cases") };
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
                if !query.is_empty() { kit::small(ui, about.clone()); }
            } else {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let room = ui.available_width() - 280.0 - 10.0 - crate::press::galley(ui, train_label.clone(), 14.0, 600, ink(), f32::INFINITY).size().x - 32.0 - 10.0;
                    ui.allocate_ui(vec2(room, 40.0), |ui| {
                        ui.set_min_width(room);
                        ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| kit::small(ui, about.clone()))
                    });
                    search_field(ui, 280.0, out);
                    if kit::button(Look::Primary, None, train_label.clone(), false).show(ui).clicked() { out.push(Msg::Train(train_ids())) }
                });
            }
            if step.sets.len() > 1 && query.is_empty() {
                let sets: Vec<&qbix_core::catalog::Set> = step.sets.iter().filter_map(|s| catalog().set(s)).collect();
                let items: Vec<(String, bool)> = sets.iter().map(|s| (t(&s.label), s.id == set)).collect();
                if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Set(sets[i].id.clone())) }
            }
            if found == 0 {
                kit::middle(ui, "nothing", |ui| kit::empty(ui, t("Nothing found"), t("Try a case's name (Sune, T, OLL 21) or a few moves.")));
                return;
            }
            let many = groups.len() > 1;
            kit::wide_scroll(ui, "cases", |ui| {
                egui::Frame::new().inner_margin(Margin { bottom: if phone { 10 } else { 20 }, ..Margin::ZERO }).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    // On the desktop, a press and a drag from anywhere draws a frame: the cases it touches are chosen
                    // (Ctrl keeps those chosen before). Behind the tiles, as tall as they were last time: their
                    // presses stay theirs.
                    let band_id = ui.make_persistent_id("cases-band");
                    let top = ui.cursor().min;
                    let last_h: f32 = ui.data(|d| d.get_temp(band_id.with("h"))).unwrap_or(0.0);
                    let back = (!phone).then(|| ui.interact(Rect::from_min_size(top, vec2(ui.available_width(), last_h.max(40.0))), band_id, Sense::click_and_drag()));
                    let mut rects: Vec<(&str, Rect)> = vec![];
                    for (i, (group, cases)) in groups.iter().enumerate() {
                        if many {
                            if i > 0 { ui.add_space(6.0) }
                            // The group's name on a band as full as it is learned.
                            let known = cases.iter().filter(|c| ctx.store.is_learned(&c.id)).count();
                            kit::share(ui, (&set, group), if query.is_empty() { t(group) } else { group.clone() }, tf("{0} of {1}", &[&known, &cases.len()]), known as f32 / cases.len().max(1) as f32, kit::margin());
                        }
                        kit::inset(ui, |ui| self.grid(ui, ctx, cases, w, &mut rects, out));
                    }
                    let h = ui.cursor().min.y - top.y;
                    if (h - last_h).abs() > 0.5 { ui.data_mut(|d| d.insert_temp(band_id.with("h"), h)); }
                    if let Some(back) = back {
                        // Where the frame began, from the top of the tiles: it holds while the list scrolls.
                        if back.drag_started() && let Some(p) = ui.input(|i| i.pointer.press_origin()).or(back.interact_pointer_pos()) {
                            let kept = if ui.input(|i| i.modifiers.command) { self.selected.clone() } else { vec![] };
                            ui.data_mut(|d| d.insert_temp(band_id.with("start"), (p - top, kept)));
                        }
                        if (back.dragged() || back.drag_stopped())
                            && let Some((from, kept)) = ui.data(|d| d.get_temp::<(egui::Vec2, Vec<String>)>(band_id.with("start")))
                            && let Some(now) = ui.ctx().pointer_latest_pos()
                        {
                            let band = Rect::from_two_pos(top + from, now);
                            let mut chosen = kept;
                            for (id, r) in &rects {
                                if r.intersects(band) && !chosen.iter().any(|c| c == id) { chosen.push(id.to_string()) }
                            }
                            if chosen != self.selected { out.push(Msg::Select(chosen)) }
                            if back.dragged() {
                                ui.painter().rect(band, 4.0, fade(acc(), 0.12), egui::Stroke::new(1.0, acc()), egui::StrokeKind::Inside);
                                ui.ctx().request_repaint();
                            }
                        }
                        // A press on nothing lets the cases go; a right press there opens their menu.
                        if back.clicked() && !self.selected.is_empty() { out.push(Msg::Select(vec![])) }
                        if back.secondary_clicked() && !self.selected.is_empty() && let Some(p) = back.interact_pointer_pos() { out.push(Msg::Context(Some((p.x, p.y, self.selected.clone())))) }
                    }
                });
            });
        };
        body(ui, out);
        if !phone { return }
        block::start(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let w = ui.available_width() - 8.0 - crate::press::galley(ui, t("Train"), 16.0, 600, ink(), f32::INFINITY).size().x - 44.0;
                let mut query = self.query.clone();
                if ui.allocate_ui(vec2(w, 46.0), |ui| kit::field(ui, &t("Search"), &mut query)).inner.changed() { out.push(Msg::Query(query)) }
                if press(Look::Primary, vec![Bit::Text(t("Train"), 16.0, 600, on_acc())]).height(46.0).padding(22.0, 0.0).radius(12.0).show(ui).clicked() { out.push(Msg::Train(train_ids())) }
            });
        });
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
                        diagram::moves(ui, &setup, n, mask, matches!(mask, crate::cube3d::Mask::Oll | crate::cube3d::Mask::Pll), 84.0);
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

    /// A case: its cube, played; its algorithm in full, large; whether it is learned; its other algorithms, to make
    /// one the main one. Side by side on the desktop, one over the other on a phone.
    fn case_dialog(&self, ui: &mut Ui, ctx: &Ctx, c: &'static Case, m: f32, out: &mut Vec<Msg>) {
        let wide = !ctx.phone;
        let detail = c.detail().map_or_else(|| format!("{} · {}", t(&c.set_label), t(&c.group)), |d| format!("{d} · {}", t(&c.set_label)));
        shell::dialog(
            ui,
            m,
            Msg::Close,
            if wide { 920.0 } else { 440.0 },
            out,
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 4.0;
                tx(ui, c.title().to_string(), 22.0, 700, ink());
                tx(ui, detail, 14.0, 500, ink3());
                ui.add_space(14.0);
                if wide {
                    // The cube's column as tall as the words beside it, as far as the window shows them (their height is
                    // the last frame's): the cube in its middle, the controls at its foot.
                    let id = egui::Id::unique("case-about-height");
                    let about_h: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
                    let room = about_h.min(ctx.height - 220.0);
                    let mut ah = about_h;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 28.0;
                        ui.allocate_ui_with_layout(vec2(320.0, 0.0), egui::Layout::top_down(Align::Center), |ui| {
                            ui.set_width(320.0);
                            self.player_view(ui, c, 300.0, room, out);
                        });
                        ah = ui.vertical(|ui| self.about_view(ui, ctx, c, out)).response.rect.height();
                    });
                    if (ah - about_h).abs() > 0.5 {
                        ui.data_mut(|d| d.insert_temp(id, ah));
                        ui.ctx().request_repaint();
                    }
                } else {
                    ui.vertical_centered(|ui| self.player_view(ui, c, 220.0, 0.0, out));
                    ui.add_space(14.0);
                    self.about_view(ui, ctx, c, out);
                }
            },
            |ui, out| {
                if kit::button(Look::Primary, None, t("Train this case"), false).height(36.0).radius(9.0).show(ui).clicked() { out.push(Msg::Train(vec![c.id.clone()])) }
                if kit::button(Look::Outline, None, t("Close"), false).height(36.0).radius(9.0).show(ui).clicked() { out.push(Msg::Close) }
            },
        );
    }

    /// The case on its cube, played move by move, turned by a drag; its controls under it.
    /// In a column `room` tall (none: as tall as it is), the cube in the middle of it and the controls at its foot.
    fn player_view(&self, ui: &mut Ui, c: &Case, size: f32, room: f32, out: &mut Vec<Msg>) {
        ui.spacing_mut().item_spacing.y = 12.0;
        let Some(p) = &self.player else {
            diagram::case(ui, c, size.min(200.0));
            return;
        };
        let around = ((room - size - 48.0) / 2.0).max(0.0);
        ui.add_space(around);
        let turned = p.view(ui, size);
        ui.add_space(around);
        match turned {
            Some(Turned::Drag(x, y)) => out.push(Msg::Drag(x, y)),
            Some(Turned::Release) => out.push(Msg::DragEnd),
            None => {}
        }
        kit::centre_row(ui, "player", 4.0, |ui| {
            let b = |ui: &mut Ui, g, m: Msg, out: &mut Vec<Msg>| if press(Look::Ghost, vec![Bit::Icon(g, 17.0, ink3())]).width(W::Fixed(36.0)).height(36.0).radius(9.0).padding(0.0, 0.0).show(ui).clicked() { out.push(m) };
            b(ui, icon::RESET, Msg::Restart, out);
            b(ui, icon::PREVIOUS, Msg::Back, out);
            if kit::button(Look::Primary, Some(if p.playing { icon::PAUSE } else { icon::PLAY }), if p.playing { t("Pause") } else { t("Play") }, false).show(ui).clicked() { out.push(Msg::Play) }
            b(ui, icon::NEXT, Msg::Forward, out);
            if kit::button(Look::Soft, None, format!("{}×", p.speed), true).show(ui).clicked() { out.push(Msg::Speed) }
        });
    }

    /// What there is to know of a case beside its cube: its algorithm, its probability, its status, its other
    /// algorithms.
    fn about_view(&self, ui: &mut Ui, ctx: &Ctx, c: &Case, out: &mut Vec<Msg>) {
        ui.spacing_mut().item_spacing.y = 20.0;
        // What is one's own of it on the page's colour, as in a phone's sheet.
        kit::on_colour(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            self.pace_view(ui, ctx, c);
            self.algorithm_view(ui, ctx, c, out);
        });
        self.rest_view(ui, ctx, c, out);
    }

    /// How long the case takes, large, beside what the others of its set do; nothing until it was trained.
    fn pace_view(&self, ui: &mut Ui, ctx: &Ctx, c: &Case) {
        let stats = self.stats.get(ctx, (), || qbix_core::training::stats(&ctx.store));
        let Some(mine) = stats.get(&c.id).and_then(|s| s.mean) else { return };
        let others: Vec<f64> = catalog().cases_of_set(&c.set).filter_map(|x| stats.get(&x.id)?.mean).collect();
        let size = 76.0;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size * 0.74 + 4.0), Sense::hover());
        kit::digits_on(ui, pos2(rect.left(), rect.center().y), &fmt_time(Some(mine)), size, ink());
        let all = fmt_time(Some(others.iter().sum::<f64>() / others.len() as f64));
        crate::press::label_at(ui.painter(), pos2(rect.right(), rect.bottom()), egui::Align2::RIGHT_BOTTOM, tf("mean {0}", &[&all]), 16.0, 500, ink3());
    }

    fn algorithm_view(&self, ui: &mut Ui, ctx: &Ctx, c: &Case, out: &mut Vec<Msg>) {
        let current = chosen(ctx, c).unwrap_or_default();
        // The algorithm in full, its moves wrapping: the one just played on the accent, those before it muted.
        kit::sec(ui, t("Algorithm"), None, |ui| {
            // As it is written, its brackets kept: the move being played on the accent, those before it muted.
            let written = c.algorithms.iter().find(|a| a.executable() == current).map_or_else(|| qbix_core::alg::triggers(&current), |a| a.display());
            let at = self.player.as_ref().map(|p| (p.at, p.moves.len()));
            // A move pressed takes the cube to the moment it is done.
            // The move under the pointer lights up in the accent.
            let (size, width) = (22.0, ui.available_width());
            let (pos, galley, response) = egui::Label::new(written_job(&written, at, None, size, width)).selectable(false).sense(egui::Sense::click()).layout_in_ui(ui);
            let moves = written_moves(&written);
            let count = moves.iter().flatten().max().map_or(0, |m| m + 1);
            let move_at = |p: egui::Pos2| {
                let i = galley.cursor_from_pos(p - pos).index.0;
                moves.get(i).copied().flatten().or_else(|| i.checked_sub(1).and_then(|j| moves.get(j).copied().flatten()))
            };
            let live = at.is_some_and(|(_, len)| len == count);
            let hovered = if live { response.hover_pos().and_then(move_at) } else { None };
            let shown = match hovered {
                Some(h) => ui.fonts_mut(|f| f.layout_job(written_job(&written, at, Some(h), size, width))),
                None => galley.clone(),
            };
            ui.painter().galley(pos, shown, egui::Color32::WHITE);
            if live {
                let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                if response.clicked() && let Some(m) = response.interact_pointer_pos().and_then(move_at) { out.push(Msg::Seek(m + 1)) }
            }
            if let Some(p) = &c.probability { kit::small(ui, tf("Probability {0}", &[p])); }
            if let Some(n) = &c.notes { kit::small(ui, t(n)); }
        });
    }

    fn rest_view(&self, ui: &mut Ui, ctx: &Ctx, c: &Case, out: &mut Vec<Msg>) {
        let learned = ctx.store.is_learned(&c.id);
        let current = chosen(ctx, c).unwrap_or_default();
        ui.spacing_mut().item_spacing.y = 22.0;
        // How to set the case up on a solved cube, white on top as the algorithm starts.
        if !c.setup.trim().is_empty() {
            kit::sec(ui, t("Setup"), None, |ui| {
                tx(ui, qbix_core::alg::expand(&c.setup), if ctx.phone { 16.0 } else { 17.0 }, 500, ink2());
            });
        }
        kit::sec(ui, t("Status"), None, |ui| {
            let items = [(t("New"), !learned), (t("Learned"), learned)];
            ui.allocate_ui(vec2(220.0, 40.0), |ui| if let Some(i) = kit::segments_of(ui, &items, true) { out.push(Msg::Learned(c.id.clone(), i == 1)) });
        });
        if c.algorithms.len() > 1 {
            kit::sec(ui, t("Other algorithms"), None, |ui| {
                // In the dialog, a scroll of their own; in a phone's sheet, the sheet's scroll.
                let mut list = |ui: &mut Ui| {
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
                };
                // Whole: the dialog scrolls when it does not fit the window.
                list(ui)
            });
        }
    }
}

/// A written algorithm's words, each split into its moves (with their place among the written moves) and the marks
/// around them: `(R` is `(` then the move `R`.
fn written_parts(alg: &str) -> Vec<Vec<(String, Option<usize>)>> {
    let mut n = 0;
    alg.split_whitespace()
        .map(|word| {
            let chars: Vec<char> = word.chars().collect();
            let (mut parts, mut i) = (vec![], 0);
            while i < chars.len() {
                let start = i;
                while i < chars.len() && chars[i].is_ascii_digit() { i += 1 }
                if i < chars.len() && "UDFBRLudfbrlMESxyz".contains(chars[i]) {
                    i += 1;
                    if i < chars.len() && chars[i] == 'w' { i += 1 }
                    while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '\'') { i += 1 }
                    parts.push((chars[start..i].iter().collect(), Some(n)));
                    n += 1;
                } else {
                    i = start + 1;
                    parts.push((chars[start..i].iter().collect(), None));
                }
            }
            parts
        })
        .collect()
}

/// Each character of a written algorithm as `written_job` lays it out, and the move it belongs to.
fn written_moves(alg: &str) -> Vec<Option<usize>> {
    let mut out = vec![];
    for (w, word) in written_parts(alg).iter().enumerate() {
        if w > 0 { out.push(None) }
        for (part, at) in word { out.extend(part.chars().map(|_| *at)) }
    }
    out
}

/// A written algorithm laid out to wrap at `width`, the move `at` (played so far, of how many played) on the accent
/// and those before it muted, when the moves played are the moves written one for one (no repeated group).
fn written_job(alg: &str, at: Option<(usize, usize)>, hover: Option<usize>, size: f32, width: f32) -> egui::text::LayoutJob {
    let words = written_parts(alg);
    let count = words.iter().flatten().filter(|p| p.1.is_some()).count();
    let at = at.filter(|&(_, len)| len == count).map(|(at, _)| at);
    let mut job = egui::text::LayoutJob { wrap: egui::text::TextWrapping { max_width: width, ..Default::default() }, ..Default::default() };
    let format = |colour: Color| egui::TextFormat { font_id: egui::FontId::new(size, text(600)), color: colour.into(), line_height: Some(size * 1.5), ..Default::default() };
    for (w, word) in words.iter().enumerate() {
        if w > 0 { job.append(" ", 0.0, format(ink())) }
        for (part, move_at) in word {
            let colour = match (move_at, at) {
                (Some(k), Some(at)) if k + 1 == at => acc_ink(),
                (Some(k), _) if hover == Some(*k) => mix(ink(), acc_ink(), 0.7),
                (Some(k), Some(at)) if *k < at => ink3(),
                (None, _) => ink2(),
                _ => ink(),
            };
            job.append(part, 0.0, format(colour));
        }
    }
    job
}

#[cfg(test)]
mod tests {
    #[test]
    fn written_moves_are_counted_past_their_brackets() {
        let parts = super::written_parts("(U) [R U R' U'] y2 r'2");
        let moves: Vec<&str> = parts.iter().flatten().filter(|p| p.1.is_some()).map(|p| p.0.as_str()).collect();
        assert_eq!(moves, ["U", "R", "U", "R'", "U'", "y2", "r'2"]);
        assert_eq!(parts[0].iter().map(|p| p.0.as_str()).collect::<String>(), "(U)");
        let chars = super::written_moves("(U) R2");
        assert_eq!(chars, [None, Some(0), None, None, Some(1), Some(1)]);
    }
}
