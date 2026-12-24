//! The training's settings on a desktop's window: side by side over all of it, a case or a state drawn as the training
//! will show it, and what they come to in large on the page's colour, over what starts it. A phone, or a window too small
//! for that, has them one under the other (`Page::config`).
use super::*;

/// What stands on the page's colour: how much, large; what of; and what more there is to say of it.
pub(super) struct Sum {
    pub figure: String,
    pub of: String,
    pub said: String,
}

/// Where a module's cases can come from.
const FROM: [(&str, &str); 4] = [("learned", "Learned"), ("slowest", "Slowest"), ("due", "Due for review"), ("picked", "My choice")];
/// The room between two columns, and between two things of a grid.
const GAP: f32 = 48.0;
const CLOSE: f32 = 10.0;
/// How tall the label over a block is, with what keeps it from it.
const LABEL: f32 = 26.0;

/// `n` said without its number, which is written apart: "cases", "tries".
pub(super) fn unit(n: usize, one: &str, many: &str) -> String { qbix_core::i18n::plural(n, one, many).replacen(&n.to_string(), "", 1).trim().to_string() }

/// `room` cut in columns, each as wide as its portion.
fn cut<const N: usize>(room: Rect, portions: [f32; N]) -> [Rect; N] {
    let one = (room.width() - GAP * (N - 1) as f32) / portions.iter().sum::<f32>();
    let mut x = room.left();
    portions.map(|p| {
        let r = Rect::from_min_size(pos2(x, room.top()), vec2(one * p, room.height()));
        x = r.right() + GAP;
        r
    })
}

/// Things one under the other in a column of the window, which scrolls where they are too many for it.
fn tall_column(ui: &mut Ui, id: &str, spacing: f32, add: impl FnOnce(&mut Ui)) { kit::scroll(ui, id, |ui| kit::column(ui, spacing, add)) }

/// `n` cells `h` tall, `cols` to a line.
fn grid(ui: &mut Ui, n: usize, cols: usize, h: f32, mut cell: impl FnMut(&mut Ui, usize, Rect)) {
    let lines = n.div_ceil(cols);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), lines as f32 * (h + CLOSE) - CLOSE), egui::Sense::hover());
    let w = (rect.width() - CLOSE * (cols - 1) as f32) / cols as f32;
    for i in 0..n { cell(ui, i, Rect::from_min_size(rect.min + vec2((i % cols) as f32 * (w + CLOSE), (i / cols) as f32 * (h + CLOSE)), vec2(w, h))) }
}

/// One of several to choose from: its name, what it says, and how many of it there are.
fn tile(ui: &mut Ui, at: Rect, id: &str, on: bool, name: String, sub: String, count: Option<String>) -> bool {
    let mut lines = vec![(name, 16.0, 600, if on { ink() } else { ink2() })];
    if !sub.is_empty() { lines.push((sub, 13.0, 400, if on { acc_mute() } else { ink3() })) }
    let mut bits = vec![Bit::Lines(lines, 2.0), Bit::Fill];
    if let Some(n) = count { bits.extend([Bit::Text(n, 22.0, 600, if on { ink() } else { ink3() })]) }
    press(Look::Chip { on }, bits).radius(14.0).padding(18.0, 0.0).id(("tile", id)).show_at(ui, at).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A quantity, large, and the line it slides on.
fn dial(ui: &mut Ui, size: f32, title: String, text: String, value: f32, range: std::ops::RangeInclusive<f32>, step: f32) -> Option<f32> {
    kit::sec(ui, title.clone(), None, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        tx1(ui, text, size, 600, ink());
        kit::slide(ui, &title, value, range, step)
    })
}

/// How many cases of each set, the largest first, each a bar.
fn bars(ui: &mut Ui, ids: &[String]) {
    let mut by_set: Vec<(&str, usize)> = vec![];
    for c in ids.iter().filter_map(|id| catalog().case(id)) {
        match by_set.iter_mut().find(|x| x.0 == c.set_label) { Some(x) => x.1 += 1, None => by_set.push((&c.set_label, 1)) }
    }
    by_set.sort_by(|a, b| b.1.cmp(&a.1));
    let mut by_set: Vec<(String, usize)> = by_set.into_iter().map(|(s, n)| (t(s), n)).collect();
    // The most there is room for, the others together.
    let most = (ui.available_height() / 52.0).max(1.0) as usize;
    if by_set.len() > most {
        let rest: usize = by_set[most - 1..].iter().map(|x| x.1).sum();
        by_set.truncate(most - 1);
        by_set.push((t("Others"), rest));
    }
    let top = by_set.iter().map(|x| x.1).max().unwrap_or(1) as f32;
    let h = (ui.available_height() / by_set.len().max(1) as f32 - 6.0).clamp(44.0, 64.0);
    kit::column(ui, 6.0, |ui| for (i, (set, n)) in by_set.into_iter().enumerate() {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
        let shade = SHADES[i.min(2)];
        // As long as its share, and as its name at least.
        let name = crate::press::galley1(ui, set, 17.0, 600, on_shade(shade), rect.width() - 88.0);
        let bar = Rect::from_min_size(rect.min, vec2(((rect.width() - 56.0) * (0.3 + 0.7 * n as f32 / top)).max(name.size().x + 32.0), h));
        ui.painter().rect_filled(bar, 0.0, shade_of(shade));
        ui.painter().galley(pos2(bar.left() + 16.0, bar.center().y - name.size().y / 2.0), name, egui::Color32::WHITE);
        crate::press::label_at(ui.painter(), pos2(bar.right() + 12.0, bar.center().y), egui::Align2::LEFT_CENTER, n, 20.0, 600, ink2());
    });
}

/// What leaves a page for the one it came from.
fn back(ui: &mut Ui, at: Rect) -> bool { press(Look::Soft, vec![Bit::Icon(icon::CHEVRON_LEFT, 20.0, ink())]).radius(14.0).padding(0.0, 0.0).id("wide-back").show_at(ui, at).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() }

impl Page {
    pub(super) fn wide(ctx: &Ctx) -> bool { !ctx.phone && ctx.width >= 1240.0 && ctx.height >= 760.0 }

    fn sum_size(ctx: &Ctx) -> f32 { ((ctx.height - 560.0) * 0.36).clamp(72.0, 160.0) }
    /// How high the colour stands over the controls to hold what the settings come to.
    pub(super) fn sum_rest(ctx: &Ctx) -> f32 { Self::sum_size(ctx) * 0.74 + 44.0 }

    /// The page's foot, on its colour: what the settings come to, and what starts it. Answers the room over it.
    fn bench(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>, sum: Sum, (label, enabled, m): (String, bool, Msg)) -> Rect {
        let room = kit::rest(ui);
        let (edge, size) = (room.bottom() - Self::sum_rest(ctx), Self::sum_size(ctx));
        // A word is less tall than a number: what hangs under its line keeps off the button.
        let full = if sum.figure.chars().any(char::is_alphabetic) { size * 0.66 } else { size };
        // On the figure's own line.
        let foot = edge + 26.0 + size * 0.74;
        let y = foot - full * 0.37;
        kit::digits(ui, pos2(room.left(), y), &sum.figure, full, false, ink);
        let x = room.left() + kit::digits_width(ui, &sum.figure, full, false) + 28.0;
        block::over(y, || {
            let of = crate::press::galley1(ui, sum.of, 28.0, 600, ink(), room.right() - x);
            let said = crate::press::galley1(ui, sum.said, 17.0, 500, ink3(), room.right() - x);
            let foot = foot + 5.0;
            ui.painter().galley(pos2(x, foot - said.size().y - of.size().y), of, egui::Color32::WHITE);
            ui.painter().galley(pos2(x, foot - said.size().y), said, egui::Color32::WHITE);
        });
        block::start(ui, |ui| if kit::button(if enabled { Look::Primary } else { Look::Soft }, None, label, false).width(W::Fixed(340.0)).height(50.0).enabled(enabled).show(ui).clicked() { out.push(m) });
        Rect::from_min_max(room.min + vec2(0.0, 8.0), pos2(room.right(), edge - 28.0))
    }

    /// A case, or a state, as the training will show it: at the pace chosen where there is one, then how cases are drawn.
    fn preview(&self, ui: &mut Ui, ctx: &Ctx, room: Rect, ids: &[String], out: &mut Vec<Msg>) {
        let acts = self.acts(ctx);
        let cases = !matches!(acts, Kind::Steps | Kind::Blind);
        let shown = Self::shown(ctx);
        let foot = if cases { 44.0 + CLOSE + 56.0 } else { 0.0 };
        kit::place(ui, Rect::from_min_size(room.min, vec2(room.width(), LABEL)), Align::Min, |ui| kit::sec(ui, t("Preview"), None, |_| {}));
        let under = Rect::from_min_max(pos2(room.left(), room.bottom() - foot - 52.0), pos2(room.right(), room.bottom() - foot - 12.0));
        let stage = Rect::from_min_max(room.min + vec2(0.0, LABEL), pos2(room.right(), under.top()));
        let said = |ui: &Ui, s: String, colour: Color| crate::press::label_at(ui.painter(), under.center(), egui::Align2::CENTER_CENTER, s, 17.0, 600, colour);
        if !cases {
            if self.scramble.is_empty() { return }
            kit::place(ui, stage, Align::Center, |ui| kit::middle(ui, "preview", |ui| diagram::turnable(ui, &self.scramble, stage.size())));
            let moves = crate::press::galley(ui, self.scramble.clone(), 15.0, 500, ink3(), under.width());
            ui.painter().galley(under.center() - moves.size() / 2.0, moves, egui::Color32::WHITE);
            return;
        }
        // A case after the other, none two times in a row, each for as long as it will be.
        let (seconds, pause) = if acts == Kind::Recognition { (Self::seconds(ctx) as f32, Self::pause(ctx).as_secs_f32()) } else { (0.0, 0.0) };
        let timed = seconds > 0.0;
        let turn = if timed { seconds + pause } else { 4.0 };
        let gone = (self.now - self.shown_at).as_secs_f32();
        let (i, at) = ((gone / turn) as usize, gone % turn);
        match ids.get(i * 7 % ids.len().max(1)).and_then(|id| catalog().case(id)) {
            Some(c) => {
                kit::place(ui, stage, Align::Center, |ui| kit::middle(ui, "preview", |ui| { diagram::case_in(ui, c, stage.size(), shown); }));
                if timed && at < seconds {
                    let w = under.width().min(stage.height()) * 0.8;
                    let bar = |share: f32, colour: Color| crate::surface::fill(ui.painter(), Rect::from_min_size(under.center() - vec2(w / 2.0, 3.0), vec2((w * share).max(6.0), 6.0)), 3.0, colour);
                    bar(1.0, track());
                    bar(1.0 - at / seconds, acc());
                } else { said(ui, c.title().to_string(), if timed { acc_ink() } else { ink2() }); }
                if timed { ui.ctx().request_repaint() } else { ui.ctx().request_repaint_after(Duration::from_secs_f32(turn - at + 0.02)) }
            }
            None => kit::place(ui, stage, Align::Center, |ui| kit::middle(ui, "preview", |ui| kit::empty(ui, t("Choose your cases"), t("Train the cases you learned, whole sets, or those you are slowest at.")))).0,
        }
        kit::place(ui, Rect::from_min_max(pos2(room.left(), room.bottom() - foot), room.max), Align::Min, |ui| {
            ui.spacing_mut().item_spacing.y = CLOSE;
            if let Some(m) = Self::view_choice(ui, shown.solid, true) { out.push(m) }
            if !shown.solid { return }
            grid(ui, 1, 1, 56.0, |ui, _, r| if tile(ui, r, "hidden", shown.hints, t("Hidden stickers"), t("The stickers of the far sides that matter, beside the cube"), None) { out.push(Self::hints_toggle(shown.hints)) });
        });
    }

    /// The cases trained: what chooses them, then how many of each set.
    fn chosen_cases(ui: &mut Ui, ids: &[String], out: &mut Vec<Msg>) {
        kit::sec(ui, t("Cases"), None, |ui| {
            ui.spacing_mut().item_spacing.y = 16.0;
            if kit::pick(ui, t("Choose cases"), qbix_core::i18n::plural(ids.len(), "{0} case", "{0} cases")) { out.push(Msg::Drawer(Some(Pane::Choose))) }
            bars(ui, ids);
        });
    }

    /// The order cases come in, and what each try gives: in tiles where there is room, else in a line.
    fn order_wide(ui: &mut Ui, ctx: &Ctx, tall: bool, out: &mut Vec<Msg>) {
        let order = ctx.store.settings.order();
        kit::sec(ui, t("Draw order"), None, |ui| {
            let orders = [("random", "Random"), ("least", "Least practised first"), ("slowest", "Slowest first"), ("due", "Due for review")];
            let known = orders.iter().any(|o| o.0 == order);
            grid(ui, 4, 2, if tall { 56.0 } else { 44.0 }, |ui, i, r| {
                let (id, name) = orders[i];
                if tile(ui, r, id, order == id || (i == 0 && !known), t(name), String::new(), None) { out.push(Msg::Order(id.into())) }
            });
        });
        let (setup, solution, auf) = (Self::setup_shown(ctx), Self::solution_shown(ctx), ctx.store.settings.pref("training.auf") != Some("off"));
        let flip = |key: &'static str, on: bool| Msg::Set(key, if on { "off" } else { "on" }.into());
        let options = [
            ("Show the setup", "The moves that make the case; without them, the case is drawn", setup, flip("training.setup", setup)),
            ("Random AUF", "Adds a random U turn before the case", auf, Msg::RandomAuf),
            ("Show the solution", "The case's algorithm under the time, from the start of each try", solution, flip("training.solution", solution)),
        ];
        kit::sec(ui, t("Each try"), None, |ui| {
            if tall { return grid(ui, 3, 1, 72.0, |ui, i, r| { let (name, sub, on, m) = &options[i]; if tile(ui, r, name, *on, t(name), t(sub), None) { out.push(m.clone()) } }) }
            let items: Vec<(String, bool)> = options.iter().map(|o| (t(o.0), o.2)).collect();
            if let Some(i) = kit::pills(ui, &items) { out.push(options[i].3.clone()) }
        });
    }

    /// The steps, by method, and how many moves the state asks for.
    fn steps_wide(&self, ui: &mut Ui, ctx: &Ctx, cols: usize, h: f32, out: &mut Vec<Msg>) {
        let (spec, _) = self.target(ctx);
        for method in ["CFOP", "ZZ", "Roux", "Petrus"] {
            let specs: Vec<&steps::Spec> = steps::specs().iter().filter(|s| s.method == method).collect();
            kit::sec(ui, method, None, |ui| grid(ui, specs.len(), cols, h, |ui, i, r| if tile(ui, r, specs[i].id, specs[i].id == spec.id, t(specs[i].label), String::new(), None) { out.push(Msg::Target(specs[i].id.to_string())) }));
        }
    }

    fn moves_wide(&self, ui: &mut Ui, ctx: &Ctx, h: f32, out: &mut Vec<Msg>) {
        let (spec, n) = self.target(ctx);
        if spec.moves.is_empty() { return }
        kit::sec(ui, t("Exact number of moves"), None, |ui| grid(ui, spec.moves.len(), spec.moves.len(), h, |ui, i, r| {
            let on = spec.moves[i] == n;
            if press(Look::Chip { on }, vec![Bit::Text(spec.moves[i].to_string(), 26.0, 600, if on { ink() } else { ink3() })]).radius(14.0).id(("moves", i)).show_at(ui, r).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { out.push(Msg::Moves(spec.moves[i])) }
        }));
    }

    pub(super) fn cases_wide(&self, ui: &mut Ui, ctx: &Ctx, start: (String, bool, Msg), out: &mut Vec<Msg>) {
        let ids = Self::pool(ctx);
        let order = match ctx.store.settings.order() { "least" => "Least practised first", "slowest" => "Slowest first", "due" => "Due for review", _ => "Random" };
        let sum = Sum { figure: ids.len().to_string(), of: unit(ids.len(), "{0} case", "{0} cases"), said: t(order) };
        let room = Self::bench(ui, ctx, out, sum, start);
        let [a, b, c] = cut(room, [1.0, 1.0, 1.1]);
        kit::place(ui, a, Align::Min, |ui| Self::chosen_cases(ui, &ids, out));
        kit::place(ui, b, Align::Min, |ui| tall_column(ui, "cases-order", 28.0, |ui| Self::order_wide(ui, ctx, b.height() > 420.0, out)));
        self.preview(ui, ctx, c, &ids, out);
    }

    pub(super) fn recognition_wide(&self, ui: &mut Ui, ctx: &Ctx, start: (String, bool, Msg), out: &mut Vec<Msg>) {
        let ids = Self::pool(ctx);
        let seconds = Self::seconds(ctx);
        let pace = if seconds == 0 { t("No limit") } else { format!("{seconds} s") };
        let sum = Sum { figure: ids.len().to_string(), of: unit(ids.len(), "{0} case", "{0} cases"), said: format!("{} · {pace}", t("Time per case")) };
        let room = Self::bench(ui, ctx, out, sum, start);
        let [a, b, c] = cut(room, [1.0, 1.0, 1.1]);
        kit::place(ui, a, Align::Min, |ui| Self::chosen_cases(ui, &ids, out));
        kit::place(ui, b, Align::Min, |ui| kit::column(ui, 40.0, |ui| Self::pace_wide(ui, ctx, (b.height() * 0.16).clamp(48.0, 84.0), out)));
        self.preview(ui, ctx, c, &ids, out);
    }

    /// Recognition's pace, in large.
    fn pace_wide(ui: &mut Ui, ctx: &Ctx, size: f32, out: &mut Vec<Msg>) {
        let seconds = Self::seconds(ctx);
        if let Some(s) = dial(ui, size, t("Time per case"), if seconds == 0 { t("No limit") } else { format!("{seconds} s") }, seconds as f32, 0.0..=20.0, 1.0) { out.push(Msg::Seconds(s as u32)) }
        // Without a limit, the next case waits to be asked for.
        if seconds == 0 { return }
        let pause = Self::pause(ctx).as_secs_f32();
        if let Some(s) = dial(ui, size, t("Time between cases"), format!("{pause:.1} s"), pause, 0.0..=10.0, 0.5) { out.push(Msg::Set("training.pause", s.to_string())) }
    }

    pub(super) fn steps_config_wide(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (spec, n) = self.target(ctx);
        let sum = if spec.moves.is_empty() { Sum { figure: t(spec.label), of: spec.method.into(), said: String::new() } } else { Sum { figure: n.to_string(), of: unit(n as usize, "{0} move", "{0} moves"), said: format!("{} · {}", t(spec.label), spec.method) } };
        let room = Self::bench(ui, ctx, out, sum, (t("Start"), true, Msg::Begin));
        let [a, c] = cut(room, [2.0, 1.1]);
        // Five lines of steps, their methods' names, then the moves.
        let gap = if a.height() < 470.0 { 12.0 } else { 22.0 };
        let h = ((a.height() - 5.0 * LABEL - 4.0 * gap - CLOSE - 14.0) / 6.0).clamp(34.0, 72.0);
        kit::place(ui, a, Align::Min, |ui| tall_column(ui, "steps", gap, |ui| {
            self.steps_wide(ui, ctx, 3, h, out);
            self.moves_wide(ui, ctx, h, out);
        }));
        self.preview(ui, ctx, c, &[], out);
    }

    pub(super) fn blind_wide(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let sum = Sum { figure: t("Blind"), of: "Speffz".into(), said: format!("{} UF · {} UFR", t("Edge buffer"), t("Corner buffer")) };
        let room = Self::bench(ui, ctx, out, sum, (t("Start"), true, Msg::Begin));
        let [a, c] = cut(room, [2.0, 1.1]);
        // What a memo is: the letters of the state shown.
        if !self.scramble.is_empty() {
            let memo = qbix_core::bld::memo(&self.scramble);
            let size = (a.height() * 0.085).clamp(26.0, 46.0);
            kit::place(ui, a, Align::Min, |ui| kit::column(ui, 36.0, |ui| {
                for (name, part) in [("Edges", &memo.edges), ("Corners", &memo.corners)] { kit::sec(ui, t(name), None, |ui| tx(ui, qbix_core::bld::pairs(&part.targets).join("  "), size, 600, ink())); }
            }));
        }
        self.preview(ui, ctx, c, &[], out);
    }

    pub(super) fn review_wide(&self, ui: &mut Ui, ctx: &Ctx, due: &[String], start: (String, bool, Msg), out: &mut Vec<Msg>) {
        let n = due.len();
        let sum = Sum { figure: n.to_string(), of: if n == 0 { t("Nothing to review today") } else { qbix_core::i18n::plural(n, "case to review today", "cases to review today") }, said: if n == 0 { t("Every learned case is fresh. Come back tomorrow.") } else { String::new() } };
        let room = Self::bench(ui, ctx, out, sum, start);
        if n == 0 { return }
        let [a, c] = cut(room, [2.0, 1.1]);
        kit::place(ui, a, Align::Min, |ui| kit::sec(ui, t("Cases"), None, |ui| bars(ui, due)));
        self.preview(ui, ctx, c, due, out);
    }

    /// A module's settings: what it trains and on what, how it goes and what ends it, what that looks like.
    pub(super) fn editor_wide(&self, ui: &mut Ui, ctx: &Ctx, m: &Module, out: &mut Vec<Msg>) {
        let pools = self.pools.get(ctx, m.clone(), || FROM.map(|(from, _)| Module { from: from.into(), ..m.clone() }.pool(&ctx.store, &self.stats, qbix_core::store::now_ms() as i64)));
        let from = FROM.iter().position(|f| f.0 == m.from).unwrap_or(0);
        let save = if m.has_cases() && m.from == "picked" && pools[3].is_empty() { (t("Choose cases first"), false, Msg::ModuleSave) } else { (t("Save"), true, Msg::ModuleSave) };
        let summary = Self::summary(m);
        let said = summary.rsplit_once(" · ").map_or(summary.as_str(), |x| x.0).to_string();
        let of = if m.minutes { "min".to_string() } else { unit(m.goal as usize, "{0} try", "{0} tries") };
        let sum = if m.goal == 0 { Sum { figure: t("No end"), of: said, said: String::new() } } else { Sum { figure: m.goal.to_string(), of, said } };
        let room = Self::bench(ui, ctx, out, sum, save);
        let change = |out: &mut Vec<Msg>, f: &dyn Fn(&mut Module)| {
            let mut new = m.clone();
            f(&mut new);
            out.push(Msg::ModuleDraft(Box::new(new)));
        };
        let body = Rect::from_min_max(room.min + vec2(0.0, 52.0 + 26.0), room.max);
        let [a, b, c] = cut(body, [1.0, 1.0, 1.1]);
        // Its name, in large, then what is done of the whole module.
        if back(ui, Rect::from_min_size(room.min, vec2(52.0, 52.0))) { out.push(Msg::ModuleCancel) }
        kit::place(ui, Rect::from_min_max(room.min + vec2(64.0, 0.0), pos2(b.right(), room.top() + 52.0)), Align::Min, |ui| {
            let mut name = m.name.clone();
            if kit::field_of(ui, &t(Self::name_of(Self::kind(ctx))), &mut name, 22.0, Margin::symmetric(18, 11)).changed() { change(out, &|m| m.name = name.chars().take(40).collect()) }
        });
        let kept = modules::exists(&ctx.store, &m.id);
        let daily = Rect::from_min_max(pos2(c.left(), room.top()), pos2(c.right() - if kept { 62.0 } else { 0.0 }, room.top() + 52.0));
        if tile(ui, daily, "daily", routine::in_daily(&ctx.store, &m.id), t("In the daily training"), String::new(), None) { out.push(Msg::Module(m.id.clone())) }
        if kept {
            let r = press(Look::Danger, vec![Bit::Icon(icon::TRASH, 18.0, bad())]).radius(14.0).padding(0.0, 0.0).id("module-delete").show_at(ui, Rect::from_min_size(pos2(c.right() - 52.0, room.top()), vec2(52.0, 52.0)));
            if kit::hint(r, t("Delete this module")).clicked() { out.push(Msg::ModuleDelete(m.id.clone())) }
        }

        let tall = body.height() > 560.0;
        kit::place(ui, a, Align::Min, |ui| tall_column(ui, "module-what", 28.0, |ui| {
            // The steps and the blind are the 3×3's.
            let kinds: Vec<(&str, &str, &str)> = [("recognition", "Recognition", "Name the case before the time runs out"), ("cases", "Cases", "Solve each case against the time"), ("steps", "Steps", "A cross, a block or a pair at a time"), ("blind", "Blind", "Memorise a scramble, then check the letters")].into_iter().filter(|k| m.puzzle == "333" || matches!(k.0, "recognition" | "cases")).collect();
            let one = tall && m.has_cases();
            let picking = if m.has_cases() && m.from == "picked" { 60.0 } else { 0.0 };
            let h = if one { ((a.height() - 2.0 * LABEL - 28.0 - picking) / 8.0 - CLOSE).clamp(48.0, 72.0) } else if m.has_cases() { ((a.height() - 2.0 * LABEL - 28.0 - picking) / 4.0 - CLOSE).clamp(48.0, 84.0) } else { 66.0 };
            kit::sec(ui, t("What it trains"), None, |ui| grid(ui, kinds.len(), if one { 1 } else { 2 }, h, |ui, i, r| if tile(ui, r, kinds[i].0, kinds[i].0 == m.kind, t(kinds[i].1), if h < 60.0 || !(one || a.width() > 380.0) { String::new() } else { t(kinds[i].2) }, None) { change(out, &|m| m.kind = kinds[i].0.into()) }));
            if m.has_cases() {
                kit::sec(ui, t("Cases"), None, |ui| {
                    ui.spacing_mut().item_spacing.y = CLOSE;
                    grid(ui, 4, if one { 1 } else { 2 }, h, |ui, i, r| if tile(ui, r, FROM[i].0, i == from, t(FROM[i].1), String::new(), Some(pools[i].len().to_string())) {
                        change(out, &|m| m.from = FROM[i].0.into());
                        // Nothing chosen yet: that comes first.
                        if i == 3 && pools[3].is_empty() { out.push(Msg::Drawer(Some(Pane::Choose))) }
                    });
                    if from == 3 && kit::pick(ui, t("Choose cases"), qbix_core::i18n::plural(pools[3].len(), "{0} case", "{0} cases")) { out.push(Msg::Drawer(Some(Pane::Choose))) }
                });
            } else if m.kind == "steps" { self.step_list(ui, ctx, out) }
        }));
        kit::place(ui, b, Align::Min, |ui| tall_column(ui, "module-how", if tall { 30.0 } else { 18.0 }, |ui| {
            let size = (b.height() * 0.085).clamp(30.0, 60.0);
            match m.kind.as_str() {
                "recognition" => Self::pace_wide(ui, ctx, size, out),
                "cases" => Self::order_wide(ui, ctx, tall, out),
                "steps" => {
                    self.moves_wide(ui, ctx, 56.0, out);
                    let check = ctx.store.settings.pref("training.check") == Some("on");
                    kit::sec(ui, t("How it goes"), None, |ui| grid(ui, 2, 2, 56.0, |ui, i, r| if tile(ui, r, ["timed", "head"][i], check == (i == 1), t(["Against the time", "In the head"][i]), String::new(), None) { out.push(Msg::Set("training.check", if i == 1 { "on" } else { "off" }.into())) }));
                }
                _ => {}
            }
            kit::sec(ui, t("What ends it"), None, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                let items = [(t("Tries"), m.goal > 0 && !m.minutes), (t("Minutes"), m.goal > 0 && m.minutes), (t("No end"), m.goal == 0)];
                if let Some(i) = kit::segments_of(ui, &items, true) { change(out, &|m| (m.goal, m.minutes) = [(20, false), (5, true), (0, false)][i]) }
                if m.goal == 0 { return }
                let (text, most) = if m.minutes { (format!("{} min", m.goal), 60.0) } else { (qbix_core::i18n::plural(m.goal as usize, "{0} try", "{0} tries"), 100.0) };
                let slid = if tall { dial(ui, size, t("How much"), text, m.goal as f32, 1.0..=most, 1.0) } else { kit::slider(ui, t("How much"), text, m.goal as f32, 1.0..=most, 1.0) };
                if let Some(v) = slid { change(out, &|m| m.goal = v as u32) }
            });
        }));
        self.preview(ui, ctx, c, &pools[from], out);
    }

    /// The trainings and the modules, a card each, as many to a line as the window holds.
    pub(super) fn modules_wide(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let settings = &ctx.store.settings;
        // One card more, what makes a new one.
        let add = |ui: &mut Ui, at: Rect, id: &str, name: &str| press(Look::Soft, vec![Bit::Icon(icon::PLUS, 18.0, ink2()), Bit::Text(t(name), 16.0, 600, ink2())]).radius(14.0).id(("wide-add", id)).show_at(ui, at).on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        let edit = |ui: &mut Ui, card: Rect, id: &str, tip: &str| {
            let r = press(Look::Ghost, vec![Bit::Icon(icon::PENCIL, 16.0, ink3())]).radius(12.0).padding(0.0, 0.0).id(("wide-edit", id)).show_at(ui, Rect::from_min_size(pos2(card.right() - 52.0, card.top() + 12.0), vec2(40.0, 40.0)));
            kit::hint(r, t(tip)).clicked()
        };
        kit::scroll(ui, "modules-wide", |ui| {
            egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), bottom: 24, ..Margin::ZERO }).show(ui, |ui| kit::column(ui, 34.0, |ui| {
                let cols = ((ui.available_width() + CLOSE) / (320.0 + CLOSE)).floor().clamp(2.0, 6.0) as usize;
                let trainings = &settings.trainings;
                let parts: Vec<Vec<Module>> = trainings.iter().map(|x| x.parts(&ctx.store)).collect();
                // Its modules in their order: four of them, then how many more.
                let lines = parts.iter().map(Vec::len).max().unwrap_or(0).clamp(2, 5);
                kit::sec(ui, t("My trainings"), None, |ui| {
                    if trainings.is_empty() { kit::small(ui, t("Several modules in one go, one after the other, in the order you want.")); }
                    grid(ui, trainings.len() + 1, cols, if trainings.is_empty() { 76.0 } else { 66.0 + 24.0 * lines as f32 }, |ui, i, r| {
                        let Some(x) = trainings.get(i) else { if add(ui, r, "training", "Create a training") { out.push(Msg::TrainingEdit(None)) } return };
                        let response = ui.interact(r, egui::Id::unique(("wide-training", &x.id)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &x.name));
                        let (over, down) = crate::press::springs(ui, response.id, response.hovered(), response.is_pointer_button_down_on());
                        crate::surface::fill(ui.painter(), r, 14.0, mix(shade_of(TONES[1]), ink(), 0.05 * over + 0.08 * down));
                        on_tone(1, || {
                            let name = crate::press::galley1(ui, x.name.clone(), 21.0, 600, ink(), r.width() - 84.0);
                            ui.painter().galley(pos2(r.left() + 20.0, r.top() + 16.0), name, egui::Color32::WHITE);
                            for (n, m) in parts[i].iter().take(lines).enumerate() {
                                let more = n + 1 == lines && parts[i].len() > lines;
                                let said = if more { format!("+ {}", parts[i].len() - n) } else { m.title() };
                                let y = r.top() + 66.0 + 24.0 * n as f32;
                                if !more { crate::press::label_at(ui.painter(), pos2(r.left() + 20.0, y), egui::Align2::LEFT_CENTER, n + 1, 14.0, 600, ink3()); }
                                let line = crate::press::galley1(ui, said, 14.0, 500, ink2(), r.width() - 64.0);
                                ui.painter().galley(pos2(r.left() + 40.0, y - line.size().y / 2.0), line, egui::Color32::WHITE);
                            }
                            if edit(ui, r, &x.id, "Edit") { out.push(Msg::TrainingEdit(Some(x.id.clone()))) } else if response.clicked() { out.push(Msg::Run(x.id.clone())) }
                        });
                    });
                });
                let mut card = |ui: &mut Ui, r: Rect, m: &Module, about: String, tip: &str| {
                    let lines = Bit::Lines(vec![(m.title(), 16.0, 600, ink()), (about, 13.0, 400, ink3())], 2.0);
                    // What is said keeps clear of the pencil.
                    let bits = vec![Bit::Icon(Self::glyph(m), 20.0, acc_ink()), lines, Bit::Fill, Bit::Paint(vec2(34.0, 1.0), Box::new(|_, _| {}))];
                    let pressed = press(Look::Chip { on: false }, bits).radius(14.0).padding(18.0, 0.0).spacing(12.0).id(("wide-module", m.id.as_str())).show_at(ui, r).on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                    if edit(ui, Rect::from_center_size(r.center(), vec2(r.width(), 64.0)), &m.id, tip) { out.push(Msg::ModuleEdit(Some(m.id.clone()))) } else if pressed { out.push(Msg::Start(Some(m.id.clone()))) }
                };
                let own = &settings.modules;
                let mut new = false;
                kit::sec(ui, t("My modules"), None, |ui| {
                    if own.is_empty() { kit::small(ui, t("Yours will be here: made from nothing, or from one of those below.")); }
                    grid(ui, own.len() + 1, cols, 80.0, |ui, i, r| match own.get(i) { Some(m) => card(ui, r, m, Self::summary(m), "Edit"), None => new = add(ui, r, "module", "Create a module") });
                });
                let ready = modules::ready(&Self::puzzle(ctx));
                kit::sec(ui, t("Ready to go"), None, |ui| grid(ui, ready.len(), cols, 80.0, |ui, i, r| card(ui, r, &ready[i].0, t(ready[i].1), "Make it mine")));
                if new { out.push(Msg::ModuleEdit(None)) }
            }));
        });
    }

    /// A training's modules in their order, each a band, beside those it can take.
    pub(super) fn training_wide(&self, ui: &mut Ui, ctx: &Ctx, d: &Training, out: &mut Vec<Msg>) {
        let parts: Vec<Option<Module>> = d.modules.iter().map(|id| modules::find(&ctx.store, id)).collect();
        let total = |minutes: bool| parts.iter().flatten().filter(|m| m.minutes == minutes).map(|m| m.goal as usize).sum::<usize>();
        let mut said = vec![];
        if total(false) > 0 { said.push(qbix_core::i18n::plural(total(false), "{0} try", "{0} tries")) }
        if total(true) > 0 { said.push(format!("{} min", total(true))) }
        let n = d.modules.len();
        let save = if n == 0 { (t("Add a module first"), false, Msg::TrainingSave) } else { (t("Save"), true, Msg::TrainingSave) };
        let room = Self::bench(ui, ctx, out, Sum { figure: n.to_string(), of: unit(n, "{0} module", "{0} modules"), said: said.join(" · ") }, save);
        let change = |out: &mut Vec<Msg>, f: &dyn Fn(&mut Training)| {
            let mut new = d.clone();
            f(&mut new);
            out.push(Msg::TrainingDraft(Box::new(new)));
        };
        let [a, c] = cut(Rect::from_min_max(room.min + vec2(0.0, 78.0), room.max), [1.0, 1.4]);
        let kept = ctx.store.settings.trainings.iter().any(|x| x.id == d.id);
        if back(ui, Rect::from_min_size(room.min, vec2(52.0, 52.0))) { out.push(Msg::TrainingCancel) }
        kit::place(ui, Rect::from_min_max(room.min + vec2(64.0, 0.0), pos2(room.right() - if kept { 62.0 } else { 0.0 }, room.top() + 52.0)), Align::Min, |ui| {
            let mut name = d.name.clone();
            if kit::field_of(ui, &t("Training"), &mut name, 22.0, Margin::symmetric(18, 11)).changed() { change(out, &|d| d.name = name.chars().take(40).collect()) }
        });
        if kept {
            let r = press(Look::Danger, vec![Bit::Icon(icon::TRASH, 18.0, bad())]).radius(14.0).padding(0.0, 0.0).id("training-delete").show_at(ui, Rect::from_min_size(pos2(room.right() - 52.0, room.top()), vec2(52.0, 52.0)));
            if kit::hint(r, t("Delete this training")).clicked() { out.push(Msg::TrainingDelete(d.id.clone())) }
        }
        kit::place(ui, a, Align::Min, |ui| kit::sec(ui, t("Its modules, in this order"), None, |ui| {
            if n == 0 {
                kit::small(ui, t("Several modules in one go, one after the other, in the order you want."));
                return;
            }
            let h = ((ui.available_height() + 6.0) / n as f32 - 6.0).clamp(64.0, 96.0);
            kit::scroll(ui, "training-parts", |ui| egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), ..Margin::ZERO }).show(ui, |ui| kit::column(ui, 6.0, |ui| for (i, m) in parts.iter().enumerate() {
                let Some(m) = m else { continue };
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
                // The first to run of the colour, each after it a shade less: as a day's training.
                let tone = i.min(3);
                ui.painter().rect_filled(r, 0.0, shade_of(TONES[tone]));
                on_tone(tone, || {
                    crate::press::label_at(ui.painter(), pos2(r.left() + 20.0, r.center().y), egui::Align2::LEFT_CENTER, i + 1, 30.0, 600, ink());
                    let w = r.width() - 64.0 - 112.0;
                    let (name, sub) = (crate::press::galley1(ui, m.title(), 18.0, 600, ink(), w), crate::press::galley1(ui, Self::summary(m), 13.0, 500, ink3(), w));
                    let y = r.center().y - (name.size().y + sub.size().y + 1.0) / 2.0;
                    let under = y + name.size().y + 1.0;
                    ui.painter().galley(pos2(r.left() + 60.0, y), name, egui::Color32::WHITE);
                    ui.painter().galley(pos2(r.left() + 60.0, under), sub, egui::Color32::WHITE);
                    let tool = |ui: &mut Ui, x: f32, glyph: char, tip: &str| {
                        let r = press(Look::Soft, vec![Bit::Icon(glyph, 16.0, ink())]).radius(12.0).padding(0.0, 0.0).id(("wide-part", tip, i)).show_at(ui, Rect::from_center_size(pos2(x, r.center().y), vec2(40.0, 40.0)));
                        kit::hint(r, t(tip)).clicked()
                    };
                    if i > 0 && tool(ui, r.right() - 82.0, icon::CHEVRON_UP, "Move up") { change(out, &|d| d.modules.swap(i - 1, i)) }
                    if tool(ui, r.right() - 36.0, icon::CLOSE, "Remove") { change(out, &|d| { d.modules.remove(i); }) }
                });
            })));
        }));
        kit::place(ui, c, Align::Min, |ui| kit::sec(ui, t("Add a module"), None, |ui| {
            kit::scroll(ui, "training-add", |ui| egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), ..Margin::ZERO }).show(ui, |ui| {
                let all: Vec<Module> = ctx.store.settings.modules.iter().cloned().chain(modules::ready(&Self::puzzle(ctx)).into_iter().map(|r| r.0)).collect();
                let cols = ((ui.available_width() + CLOSE) / (320.0 + CLOSE)).floor().clamp(2.0, 4.0) as usize;
                grid(ui, all.len() + 1, cols, 80.0, |ui, i, r| {
                    let Some(m) = i.checked_sub(1).map(|i| &all[i]) else {
                        if press(Look::Soft, vec![Bit::Icon(icon::PLUS, 18.0, ink2()), Bit::Text(t("Create a module"), 16.0, 600, ink2())]).radius(14.0).id("training-new-module").show_at(ui, r).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { out.push(Msg::ModuleEdit(None)) }
                        return;
                    };
                    let lines = Bit::Lines(vec![(m.title(), 16.0, 600, ink()), (Self::summary(m), 13.0, 400, ink3())], 2.0);
                    if press(Look::Chip { on: false }, vec![Bit::Icon(Self::glyph(m), 20.0, acc_ink()), lines, Bit::Fill, Bit::Icon(icon::PLUS, 18.0, ink3())]).radius(14.0).padding(18.0, 0.0).spacing(12.0).id(("wide-take", m.id.as_str())).show_at(ui, r).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { change(out, &|d| d.modules.push(m.id.clone())) }
                });
            }));
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_share_the_room_and_a_unit_has_no_number() {
        let room = Rect::from_min_size(pos2(40.0, 80.0), vec2(1000.0, 400.0));
        let [a, b, c] = cut(room, [1.0, 1.0, 2.0]);
        assert_eq!((a.left(), c.right(), b.left() - a.right(), c.width()), (40.0, 1040.0, GAP, 2.0 * a.width()));
        assert_eq!((unit(1, "{0} try", "{0} tries"), unit(21, "{0} try", "{0} tries")), ("try".to_string(), "tries".to_string()));
    }
}
