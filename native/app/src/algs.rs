//! The algorithms: a puzzle's method, its steps as the page's tabs, each step's cases drawn in a grid. A case opens in
//! the drawer: its picture, its algorithm, learned or not, played on a 3D cube, its other algorithms. A step without
//! cases (an intuitive one) explains itself, with its moves.
use crate::ctx::Ctx;
use crate::diagram::{self, Player};
use crate::icon::{self, icon};
use crate::page::{Drawer, View};
use crate::press::{Look, press};
use crate::shell;
use crate::spring::Spring;
use crate::theme::*;
use crate::ui::{self, tx};
use iced::widget::{Space, canvas, column, container, row, text};
use iced::{Alignment, Element, Length, Padding, Task};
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
        let body: Element<'a, Msg> = match (method, Self::step(ctx)) {
            (Some(_), Some(step)) if !self.query.trim().is_empty() => self.search(ctx, &puzzle, step),
            (Some(_), Some(step)) if !step.sets.is_empty() => self.cases(ctx, step),
            (Some(_), Some(step)) => self.explain(ctx, step, &puzzle),
            _ => container(ui::empty(icon::GRID, t("No method yet"), t("This puzzle's algorithms are coming."))).center(Length::Fill).into(),
        };
        let mut view = View::new(t("Algs"), body);
        if let Some(m) = method {
            view.tabs = m.steps.iter().enumerate().map(|(i, s)| {
                let (l, n) = Self::learned_of(ctx, &s.sets);
                let done = n == 0 && ctx.store.settings.pref(&format!("course.{puzzle}.{}", s.title)) == Some("1");
                let name = if n > 0 && !ctx.phone && m.steps.len() < 7 { format!("{} {l}/{n}", t(&s.title)) } else if done { format!("{} ✓", t(&s.title)) } else { t(&s.title) };
                (name, Msg::Step(i), i == step_i)
            }).collect();
        }
        view.tools = vec![
            crate::picker::button(label, self.menu_open, 1.0, Msg::Menu(!self.menu_open)),
            press(if self.open { Look::Tonal } else { ui::tool_look() }, icon(if ctx.phone { icon::PANEL_BOTTOM } else { icon::PANEL_RIGHT }, 18.0, if self.open { acc_ink() } else { ink3() })).width(ui::tool_size()).height(ui::tool_size()).radius(10.0).padding(0).on_press_maybe(self.case.as_ref().map(|_| Msg::Drawer(if self.open { None } else { Some(Pane::Case) }))).into(),
        ];
        view.drawer = self.drawer(ctx);
        if self.menu.value > 0.002 {
            let right = if ctx.phone { 20.0 } else { 40.0 + 360.0 * ctx.drawer + 44.0 };
            view.overlay = Some(shell::popover(ctx.phone, self.menu_view(ctx, &puzzle), self.menu.value, Msg::Menu(false), 76.0, right));
        }
        view
    }

    fn menu_view<'a>(&'a self, ctx: &'a Ctx, puzzle: &str) -> Element<'a, Msg> {
        let puzzles = qbix_core::puzzles::puzzles().iter().filter(|p| p.relay.is_empty() && !methods::of(&p.id).is_empty());
        let left = column(puzzles.map(|p| {
            let on = p.id == puzzle;
            press(Look::Tab { on }, row![tx(t(&p.label), 14.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), Space::new().width(Length::Fill)]).width(Length::Fill).height(36).radius(8.0).padding([0, 10]).on_press(Msg::Puzzle(p.id.clone())).into()
        }))
        .spacing(2)
        .width(if ctx.phone { 130 } else { 170 });
        let current = Self::method(ctx).map(|m| m.id.clone());
        let right = column(methods::of(puzzle).into_iter().map(|m| {
            let on = current.as_deref() == Some(&m.id);
            press(Look::Tab { on }, column![tx(t(&m.name), 14.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), tx(t(&m.level), 12.0, 400, ink3())].spacing(1).width(Length::Fill)).width(Length::Fill).height(48).radius(8.0).padding([0, 10]).on_press(Msg::Method(m.id.clone())).into()
        }))
        .spacing(2)
        .width(if ctx.phone { 180 } else { 230 });
        row![column![ui::label(t("Puzzle")), left].spacing(10), column![ui::label(t("Method")), right].spacing(10)].spacing(14).padding(8).into()
    }

    /// A case in a grid: its diagram and its name in a tile. Once learned the tile says so at a glance: tinted and
    /// edged in green, a check in its corner, its name in full ink; a case still to learn stays plain, its name muted.
    fn card<'a>(&'a self, ctx: &'a Ctx, c: &'a Case, size: f32) -> Element<'a, Msg> {
        let learned = ctx.store.is_learned(&c.id);
        let on = self.open && self.case.as_deref() == Some(c.id.as_str());
        let picture = diagram::case(c, size, diagram::cache_of(&format!("case:{}", c.id)));
        let name = tx(c.title().to_string(), 13.0, if learned { 600 } else { 500 }, if learned { ink() } else { ink3() });
        let detail = c.detail().map_or_else(|| Element::from(Space::new().height(0)), |d| tx(d.to_string(), 12.0, 400, ink3()).into());
        let mut tile = iced::widget::stack![column![picture, name, detail].spacing(5).align_x(Alignment::Center).width(size + 22.0)];
        if learned {
            let check = container(icon(icon::CHECK, 11.0, sheet())).width(18).height(18).center(18).style(|_| container::Style { background: Some(ok().into()), border: iced::border::rounded(9), ..Default::default() });
            tile = tile.push(container(check).width(size + 22.0).align_x(Alignment::End));
        }
        let tile = container(tile).padding([10, 6]).style(move |_| if learned && !on { container::Style { background: Some(fade(ok(), 0.09).into()), border: iced::Border { radius: 16.8.into(), width: 1.0, color: fade(ok(), 0.45) }, ..Default::default() } } else { container::Style::default() });
        press(Look::Chip { on }, tile).height(Length::Shrink).padding(0).radius(12.0).on_press(Msg::Case(c.id.clone())).into()
    }

    fn cases<'a>(&'a self, ctx: &'a Ctx, step: &'static Step) -> Element<'a, Msg> {
        let set = Self::set(ctx).unwrap_or_default();
        // A phone's row holds four tiles exactly: none hangs alone under three.
        let size = if ctx.phone { ((ctx.width - 40.0 - 8.0 - 24.0) / 4.0 - 34.0).floor().max(36.0) } else { 86.0 };
        let ids: Vec<String> = catalog().cases_of_set(&set).map(|c| c.id.clone()).collect();
        let learning: Vec<String> = ids.iter().filter(|id| ctx.store.is_learned(id)).cloned().collect();
        let (total, known) = (ids.len(), learning.len());
        // Training takes the cases learned, or the whole set while none is.
        let train_label = if learning.is_empty() { t("Send set to Training") } else { t("Train the learned cases") };
        let train_ids = if learning.is_empty() { ids } else { learning };
        let train = ui::button(Look::Soft, None, train_label, true).on_press(Msg::Train(train_ids.clone()));
        let search = ui::field(&t("Search by name or by moves"), &self.query, Msg::Query).width(if ctx.phone { Length::Fill } else { Length::Fixed(280.0) });
        let about = ui::small(format!("{} · {}", catalog().set(&set).map_or_else(String::new, |s| t(&s.description)), tf("{0} of {1} learned", &[&known, &total])));
        let mut col = column![].spacing(14);
        // On a phone the words stay at the top; what is pressed (the search, the training) goes to the foot.
        col = col.push(if ctx.phone { Element::from(about) } else { row![container(about).width(Length::Fill), search, train].spacing(10).align_y(Alignment::Center).into() });
        let foot = ctx.phone.then(|| row![ui::field(&t("Search by name or by moves"), &self.query, Msg::Query).width(Length::Fill), ui::button(Look::Soft, Some(icon::TARGET), t("Train"), false).on_press(Msg::Train(train_ids))].spacing(8).align_y(Alignment::Center));
        if step.sets.len() > 1 { col = col.push(ui::pills(step.sets.iter().filter_map(|s| catalog().set(s)).map(|s| (t(&s.label), Msg::Set(s.id.clone()), s.id == set)).collect())) }
        let groups = catalog().groups(&set);
        let many = groups.len() > 1;
        let mut grid = column![].spacing(10);
        for (group, cases) in groups {
            if many { grid = grid.push(container(ui::label(t(&group))).padding(ui::padding_top(14.0))) }
            grid = grid.push(row(cases.into_iter().map(|c| self.card(ctx, c, size))).spacing(8).wrap().vertical_spacing(8));
        }
        col = col.push(ui::scroll(grid.padding(Padding { right: if ctx.phone { 8.0 } else { 14.0 }, bottom: if ctx.phone { 4.0 } else { 20.0 }, ..Padding::ZERO })).height(Length::Fill));
        if let Some(foot) = foot { col = col.push(foot) }
        col.height(Length::Fill).into()
    }

    fn search<'a>(&'a self, ctx: &'a Ctx, puzzle: &str, _step: &'static Step) -> Element<'a, Msg> {
        let found = catalog().search(puzzle, self.query.trim());
        let size = if ctx.phone { 70.0 } else { 86.0 };
        let head = row![container(ui::small(qbix_core::i18n::plural(found.len(), "{0} case", "{0} cases"))).width(Length::Fill), ui::field(&t("Search by name or by moves"), &self.query, Msg::Query).width(if ctx.phone { 200 } else { 280 })].align_y(Alignment::Center);
        let grid: Element<'a, Msg> = if found.is_empty() { container(ui::empty(icon::SEARCH, t("Nothing found"), t("Try a case's name (Sune, T, OLL 21) or a few moves."))).center(Length::Fill).into() } else { ui::scroll(row(found.into_iter().map(|c| self.card(ctx, c, size))).spacing(8).wrap().vertical_spacing(8)).height(Length::Fill).into() };
        column![head, grid].spacing(18).height(Length::Fill).into()
    }

    /// A step without cases: what to do, its moves on cubes, its tips.
    fn explain<'a>(&'a self, ctx: &'a Ctx, step: &'static Step, puzzle: &str) -> Element<'a, Msg> {
        let n = qbix_core::puzzles::puzzle(puzzle).cube_size;
        let mask = crate::cube3d::Mask::for_name(step.mask.as_deref());
        let alg_card = |a: &'static qbix_core::methods::MethodAlg, key: String| -> Element<'a, Msg> {
            let picture: Element<'a, Msg> = match n {
                Some(n) => {
                    let setup = a.setup.clone().unwrap_or_else(|| qbix_core::alg::invert(&a.alg));
                    canvas(diagram::Moves { setup, n, mask, top: matches!(mask, crate::cube3d::Mask::Oll | crate::cube3d::Mask::Pll), wca: false, cache: diagram::cache_of(&key) }).width(84).height(84).into()
                }
                None => Space::new().width(0).into(),
            };
            let mut words = column![tx(a.alg.clone(), 16.0, 600, ink()), tx(t(&a.name), 13.0, 400, ink3())].spacing(2).width(Length::Fill);
            if let Some(note) = &a.note { words = words.push(ui::small(t(note))) }
            if !a.alternatives.is_empty() { words = words.push(ui::small(format!("{} {}", t("Also:"), a.alternatives.join(" · ")))) }
            column![container(row![picture, words].spacing(14).align_y(Alignment::Center)).padding([10, 0]), ui::rule()].into()
        };
        let prose = |s: String| text(s).size(16.0).font(crate::theme::text(400)).color(mix(ink(), ink3(), 0.25)).line_height(1.6);
        let mut words = column![prose(t(&step.text))].spacing(12).max_width(620);
        if !step.tips.is_empty() {
            words = words.push(container(tx(t("Tips"), 17.0, 600, ink())).padding(ui::padding_top(14.0)));
            for tip in &step.tips {
                words = words.push(row![tx("•", 16.0, 400, ink3()), prose(t(tip))].spacing(10));
            }
        }
        let mut side = column![].spacing(32);
        if !step.algs.is_empty() {
            side = side.push(ui::sec(t("Algorithms"), None, column(std::iter::once(ui::rule()).chain(step.algs.iter().enumerate().map(|(i, a)| alg_card(a, format!("step:{}:{}:{i}", puzzle, step.title)))))));
        }
        if !step.help.is_empty() {
            side = side.push(ui::sec(t("Useful moves"), None, column(std::iter::once(ui::rule()).chain(step.help.iter().enumerate().map(|(i, a)| alg_card(a, format!("help:{}:{}:{i}", puzzle, step.title)))))));
        }
        let mut col = words;
        if let Some(m) = &step.missing { col = col.push(ui::small(t(m))) }
        let key = format!("course.{puzzle}.{}", step.title);
        let mastered = ctx.store.settings.pref(&key) == Some("1");
        let mut actions = row![].spacing(8);
        if step.train.as_deref() == Some("cross") { actions = actions.push(ui::button(Look::Primary, None, t("Practise in Training"), false).on_press(Msg::TrainSteps("cross-5".into()))) }
        actions = actions.push(if mastered { ui::button(Look::Tonal, Some(icon::CHECK), t("Mastered"), false) } else { ui::button(Look::Soft, None, t("Mark as mastered"), false) }.on_press(Msg::Mastered(key, !mastered)));
        col = col.push(container(actions).padding(ui::padding_top(10.0)));
        ui::cols(ctx.phone, col, side)
    }

    fn drawer<'a>(&'a self, ctx: &'a Ctx) -> Option<Drawer<'a, Msg>> {
        let c = catalog().case(self.case.as_deref()?)?;
        let (title, back, body) = match self.pane {
            Pane::Case => (c.title().to_string(), None, self.case_view(ctx, c)),
            Pane::Algs => (t("Other algorithms"), Some(Msg::Drawer(Some(Pane::Case))), self.algs_view(ctx, c)),
        };
        let sub = Some(c.detail().map_or_else(|| format!("{} · {}", t(&c.set_label), t(&c.group)), |d| format!("{d} · {}", t(&c.set_label))));
        Some(Drawer { open: self.open, key: format!("{}:{:?}", c.id, self.pane), title, sub, back, close: Msg::Drawer(None), body })
    }

    fn case_view<'a>(&'a self, ctx: &'a Ctx, c: &'a Case) -> Element<'a, Msg> {
        let learned = ctx.store.is_learned(&c.id);
        let alg = chosen(ctx, c).unwrap_or_default();
        let picture: Element<'a, Msg> = match &self.player {
            Some(p) => p.view(if ctx.phone { 200.0 } else { 236.0 }, Msg::Drag, Msg::DragEnd),
            None => diagram::case(c, 200.0, diagram::cache_of(&format!("case:{}", c.id))),
        };
        let controls: Element<'a, Msg> = match &self.player {
            Some(p) => {
                let b = |g, m: Msg| press(Look::Ghost, icon(g, 17.0, ink3())).width(36).height(36).radius(9.0).padding(0).on_press(m);
                row![b(icon::RESET, Msg::Restart), b(icon::PREVIOUS, Msg::Back), ui::button(Look::Primary, Some(if p.playing { icon::PAUSE } else { icon::PLAY }), if p.playing { t("Pause") } else { t("Play") }, false).on_press(Msg::Play), b(icon::NEXT, Msg::Forward), ui::button(Look::Soft, None, format!("{}×", p.speed), true).on_press(Msg::Speed)].spacing(4).align_y(Alignment::Center).into()
            }
            None => Space::new().into(),
        };
        // The moves as tokens: the one just played on the accent, those before it muted.
        let moves: Element<'a, Msg> = match &self.player {
            Some(p) => row(p.moves.iter().enumerate().map(|(i, m)| {
                let (now, done) = (i + 1 == p.at, i < p.at);
                container(tx(m.clone(), 14.0, 600, if now { on_acc() } else if done { ink3() } else { ink() })).padding([4, 7]).style(move |_| container::Style { background: now.then(|| acc().into()), border: iced::Border { radius: 6.0.into(), width: if now { 0.0 } else { 1.0 }, color: line() }, ..Default::default() }).into()
            }))
            .spacing(4)
            .wrap()
            .vertical_spacing(4)
            .into(),
            None => tx(alg.clone(), 17.0, 600, ink()).into(),
        };
        let mut info = column![].spacing(4);
        if let Some(p) = &c.probability { info = info.push(ui::small(tf("Probability {0}", &[p]))) }
        if let Some(n) = &c.notes { info = info.push(ui::small(t(n))) }
        let others = c.algorithms.len().saturating_sub(1);
        column![
            container(picture).width(Length::Fill).center_x(Length::Fill),
            container(controls).width(Length::Fill).center_x(Length::Fill),
            container(moves).width(Length::Fill).center_x(Length::Fill).padding([4, 0]),
            info,
            ui::sec(t("Status"), None, row![ui::track(row![
                press(Look::Tab { on: !learned }, tx(t("New"), 14.0, 500, if learned { ink3() } else { ink() })).height(32).radius(8.0).padding([0, 18]).on_press(Msg::Learned(c.id.clone(), false)),
                press(Look::Tab { on: learned }, tx(t("Learned"), 14.0, 500, if learned { ink() } else { ink3() })).height(32).radius(8.0).padding([0, 18]).on_press(Msg::Learned(c.id.clone(), true)),
            ])]),
            ui::rows(vec![ui::line(t("Other algorithms")).sub(qbix_core::i18n::plural(others, "{0} more", "{0} more")).on((others > 0).then_some(Msg::Drawer(Some(Pane::Algs)))).into()]),
            ui::fill(),
            ui::button(Look::Primary, None, t("Train this case"), false).width(Length::Fill).on_press(Msg::Train(vec![c.id.clone()])),
        ]
        .spacing(14)
        .height(Length::Fill)
        .into()
    }

    fn algs_view<'a>(&'a self, ctx: &'a Ctx, c: &'a Case) -> Element<'a, Msg> {
        let current = chosen(ctx, c).unwrap_or_default();
        let list = column(c.algorithms.iter().map(|a| {
            let on = a.executable() == current;
            let mut meta = vec![];
            if let Some(v) = a.votes { meta.push(tf("{0} votes", &[&v])) }
            meta.push(tf("{0} moves", &[&qbix_core::alg::move_count(&a.alg)]));
            if let Some(g) = &a.generator { meta.push(g.clone()) }
            let right: Element<'a, Msg> = if on { tx(t("Main"), 13.0, 500, ink3()).into() } else { ui::button(Look::Soft, None, t("Make main"), true).on_press(Msg::Choose(c.id.clone(), a.executable())).into() };
            ui::alg_line(a.display()).sub(meta.join(" · ")).right(right).into()
        }));
        column![ui::small(t("Choose the one you use: it is the one shown, played and trained.")), ui::scroll(list).height(Length::Fill)].spacing(14).height(Length::Fill).into()
    }
}
