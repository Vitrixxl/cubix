//! The training's settings on a desktop's window: side by side over all of it, a case or a state drawn as the training
//! will show it (under them on a tablet standing up), and what they come to in large on the page's colour, over what
//! starts it. A phone, or a window too small
//! for that, has them one under the other (`Page::config`).
use super::*;
use crate::flow::Flow;

/// What stands on the page's colour: how much, large; what of; and what more there is to say of it.
pub(super) struct Sum {
    pub figure: String,
    pub of: String,
    pub said: String,
}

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

/// Whether the window stands up, a tablet's: too narrow for three columns.
fn standing(ctx: &Ctx) -> bool { ctx.width < 1240.0 }

/// `cut`, but in a window standing up the last column goes under the others, which have `over` of the height.
fn panes<const N: usize>(ctx: &Ctx, room: Rect, portions: [f32; N], over: f32) -> [Rect; N] {
    if !standing(ctx) { return cut(room, portions) }
    let y = room.top() + (room.height() - 36.0) * over;
    let mut most = portions;
    most[N - 1] = 0.0;
    // As if the last one took no width, nor the gap before it.
    let mut all = cut(Rect::from_min_max(room.min, pos2(room.right() + GAP, y)), most);
    all[N - 1] = Rect::from_min_max(pos2(room.left(), y + 36.0), room.max);
    all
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

/// A tile about to be drawn at `at`: chosen, it is joined to the one before it on its line, if that one is too.
fn joined(ui: &Ui, id: egui::Id, at: Rect, on: bool) {
    let k = kit::glide(ui.ctx(), id.with("joined"), on as u8 as f32, Some(on as u8 as f32), crate::spring::Spring::smooth).clamp(0.0, 1.0);
    // Kept from one tile to the next of a frame: where it is, how much of the colour it has, its place under what is drawn.
    let (key, now) = (egui::Id::unique("tile-before"), ui.ctx().cumulative_frame_nr());
    let before = ui.data(|d| d.get_temp::<(u64, Rect, f32, egui::layers::ShapeIdx)>(key));
    if let Some((_, left, was, under)) = before.filter(|(f, r, ..)| *f == now && (r.top() - at.top()).abs() < 0.5 && (at.left() - r.right() - CLOSE).abs() < 1.0) {
        ui.painter().set(under, crate::shape::neck(ui.ctx(), left, at, was.min(k), acc()));
    }
    let under = ui.painter().add(egui::Shape::Noop);
    ui.data_mut(|d| d.insert_temp(key, (now, at, k, under)));
}

/// One of several to choose from: its name, what it says, and how many of it there are.
fn tile(ui: &mut Ui, at: Rect, id: &str, on: bool, name: String, sub: String, count: Option<String>) -> bool {
    // Closer and smaller where a long word would not hold.
    let (size, most, pad) = if at.width() < 190.0 { (14.0, 18.0, 12.0) } else { (16.0, 22.0, 18.0) };
    let mut lines = vec![(name, size, 600, on_chosen(on, ink2()))];
    if !sub.is_empty() { lines.push((sub, 13.0, 400, if on { acc_mute() } else { ink3() })) }
    let mut bits = vec![Bit::Lines(lines, 2.0), Bit::Fill];
    if let Some(n) = count { bits.extend([Bit::Text(n, most, 600, on_chosen(on, ink3()))]) }
    joined(ui, egui::Id::unique(("tile", id)), at, on);
    press(Look::Chip { on }, bits).padding(pad, 0.0).id(("tile", id)).show_at(ui, at).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Tiles of which one is chosen, the colour going from the one to the other as a liquid does (flow.rs).
struct Pick(Flow);

impl Pick {
    fn of(ui: &mut Ui, id: &str, draw: impl FnOnce(&mut Ui, &Pick)) {
        let pick = Pick(Flow::begin(ui, ("pick", id)));
        draw(ui, &pick);
        pick.0.end(ui);
    }

    /// One of them: its name, what it says, how many of it there are; whether it was pressed.
    #[allow(clippy::too_many_arguments)]
    fn tile(&self, ui: &mut Ui, at: Rect, id: &str, on: bool, name: String, sub: String, count: Option<String>) -> bool {
        // Closer and smaller where a long word would not hold.
        let (size, most, pad) = if at.width() < 190.0 { (14.0, 18.0, 12.0) } else { (16.0, 22.0, 18.0) };
        let pad = crate::press::inset(at.width(), at.height().min(at.width()), pad);
        let (pressed, words) = self.under(ui, at, id, on);
        let write = |g: std::sync::Arc<egui::Galley>, at: egui::Pos2, off: Color, on: Color| words.write(ui.painter(), at, g, off, on);
        let laid = |s: String, size: f32, weight: u16, wide: f32| crate::words::laid(ui.ctx(), &s, size, weight, crate::words::Fit::Wrap(wide));
        let count = count.map(|n| laid(n, most, 600, f32::INFINITY));
        let wide = at.width() - 2.0 * pad - count.as_ref().map_or(0.0, |n| n.size().x + 7.0);
        let (name, sub) = (laid(name, size, 600, wide), (!sub.is_empty()).then(|| laid(sub, 13.0, 400, wide)));
        let tall = name.size().y + sub.as_ref().map_or(0.0, |s| s.size().y + 2.0);
        let (x, y, under) = (at.left() + pad, at.center().y - tall / 2.0, at.center().y + tall / 2.0);
        write(name, pos2(x, y), ink(), on_acc());
        if let Some(sub) = sub { let at = pos2(x, under - sub.size().y); write(sub, at, ink3(), acc_mute()) }
        if let Some(n) = count { let at = pos2(at.right() - pad - n.size().x, at.center().y - n.size().y / 2.0); write(n, at, ink3(), on_acc()) }
        pressed
    }

    /// One that is a figure alone, in its middle or at its left.
    fn figure(&self, ui: &mut Ui, at: Rect, id: usize, on: bool, figure: String, left: bool) -> bool {
        let (pressed, words) = self.under(ui, at, id, on);
        let g = crate::words::laid(ui.ctx(), &figure, 26.0, 600, crate::words::Fit::Line);
        let x = if left { at.left() + crate::press::inset(at.width(), at.height().min(at.width()), 18.0) } else { at.center().x - g.size().x / 2.0 };
        let y = at.center().y - g.size().y / 2.0;
        words.write(ui.painter(), pos2(x, y), g, ink3(), on_acc());
        pressed
    }

    /// The tile under what is written: a little lighter under the pointer; whether it was pressed.
    fn under(&self, ui: &mut Ui, at: Rect, id: impl std::hash::Hash + std::fmt::Debug, on: bool) -> (bool, crate::flow::Ink) {
        let ink = self.0.tile(&id, at, on);
        (press(Look::Tab { on: false }, vec![]).padding(0.0, 0.0).id((self.0.id(), id)).show_at(ui, at).on_hover_cursor(egui::CursorIcon::PointingHand).clicked(), ink)
    }
}

/// A quantity, large, and the line it slides on.
pub(super) fn dial(ui: &mut Ui, size: f32, title: String, text: String, value: f32, range: std::ops::RangeInclusive<f32>, step: f32) -> Option<f32> {
    kit::sec(ui, title.clone(), None, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // Smaller where a word would be cut, in the room it has as large.
        let long = crate::press::galley(ui, text.clone(), size, 600, ink(), f32::INFINITY).size();
        let (at, _) = ui.allocate_exact_size(vec2(ui.available_width(), long.y), egui::Sense::hover());
        crate::press::label_at(ui.painter(), at.left_center(), egui::Align2::LEFT_CENTER, text, size * (at.width() / long.x.max(1.0)).min(1.0), 600, ink());
        kit::slide(ui, &title, value, range, step)
    })
}

/// How many cases of each set, the largest first, each a bar.
fn bars(ui: &mut Ui, by_set: &[(String, usize)]) {
    // The most there is room for, the others together.
    let by_set = Page::upto(by_set.to_vec(), (ui.available_height() / 52.0).max(1.0) as usize);
    let top = by_set.iter().map(|x| x.1).max().unwrap_or(1) as f32;
    let h = follow(ui, "bars-height", (ui.available_height() / by_set.len().max(1) as f32 - 6.0).clamp(44.0, 64.0));
    let keys: Vec<egui::Id> = by_set.iter().map(|x| egui::Id::unique(("bar", &x.0))).collect();
    kit::column(ui, 6.0, |ui| shelf(ui, "bars", &keys, |ui, i| {
        let (set, n) = &by_set[i];
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
        let shade = SHADES[i.min(2)];
        // As long as its share, and as its name at least.
        let name = crate::press::galley1(ui, t(set), 17.0, 600, on_shade(shade), rect.width() - 88.0);
        let bar = Rect::from_min_size(rect.min, vec2(follow(ui, ("bar-width", set), ((rect.width() - 56.0) * (0.3 + 0.7 * *n as f32 / top)).max(name.size().x + 32.0)), h));
        crate::shape::pebble(ui.painter(), bar, shade_of(follow(ui, ("bar-shade", set), shade)));
        ui.painter().galley(pos2(bar.left() + 16.0, bar.center().y - name.size().y / 2.0), name, egui::Color32::WHITE);
        crate::press::label_at(ui.painter(), pos2(bar.right() + 12.0, bar.center().y), egui::Align2::LEFT_CENTER, n.to_string(), 20.0, 600, ink2());
    }));
}

/// What leaves a page for the one it came from.
fn back(ui: &mut Ui, at: Rect) -> bool { press(Look::Soft, vec![Bit::Icon(icon::CHEVRON_LEFT, 20.0, ink())]).padding(0.0, 0.0).id("wide-back").show_at(ui, at).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() }

impl Page {
    pub(super) fn wide(ctx: &Ctx) -> bool { !ctx.phone && ctx.height >= 760.0 && (ctx.width >= 1240.0 || ctx.height > ctx.width) }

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
        // What it comes to changes as a whole when it is another thing that is said; a number on its way does not.
        let word = |s: &str| s.chars().filter(|c| !c.is_ascii_digit()).collect::<String>();
        let at = Rect::from_min_max(pos2(room.left(), edge), room.max);
        let x = room.left() + kit::digits_width(ui, &sum.figure, full, false) + 28.0;
        kit::place(ui, at, Align::Min, |ui| {
            crate::swap::swap(ui, "sum-figure", word(&sum.figure), None, |ui| kit::digits(ui, pos2(room.left(), y), &sum.figure, full, false, ink));
            let x = follow(ui, ("sum-x", word(&sum.figure)), x);
            block::over(y, || crate::swap::swap(ui, "sum-words", word(&sum.of) + &word(&sum.said), None, |ui| {
                let of = crate::press::galley1(ui, sum.of, 28.0, 600, ink(), room.right() - x);
                let said = crate::press::galley1(ui, sum.said, 17.0, 500, ink3(), room.right() - x);
                let foot = foot + 5.0;
                ui.painter().galley(pos2(x, foot - said.size().y - of.size().y), of, egui::Color32::WHITE);
                ui.painter().galley(pos2(x, foot - said.size().y), said, egui::Color32::WHITE);
            }));
        });
        block::start(ui, |ui| if kit::button(if enabled { Look::Primary } else { Look::Soft }, None, label, false).width(W::Fixed(340.0)).height(50.0).enabled(enabled).show(ui).clicked() { out.push(m) });
        Rect::from_min_max(room.min + vec2(0.0, 8.0), pos2(room.right(), edge - 28.0))
    }

    /// A case, or a state, as the training will show it: at the pace chosen where there is one, then how cases are drawn.
    fn preview(&self, ui: &mut Ui, ctx: &Ctx, room: Rect, ids: &[String], out: &mut Vec<Msg>) {
        let acts = self.acts(ctx);
        let cases = !matches!(acts, Kind::Steps | Kind::Blind);
        let shown = Self::shown(ctx);
        // How cases are drawn: a line for each choice, or both on one across a window standing up.
        let foot = if !cases { 0.0 } else if standing(ctx) { 56.0 } else { 44.0 + CLOSE + 56.0 };
        kit::place(ui, Rect::from_min_size(room.min, vec2(room.width(), LABEL)), Align::Min, |ui| kit::sec(ui, t("Preview"), None, |_| {}));
        let under = Rect::from_min_max(pos2(room.left(), room.bottom() - foot - 52.0), pos2(room.right(), room.bottom() - foot - 12.0));
        let stage = Rect::from_min_max(room.min + vec2(0.0, LABEL), pos2(room.right(), under.top()));
        // Another case, another state, or another way to draw it: the one goes, the other comes.
        let whole = Rect::from_min_max(stage.min, under.max);
        if !cases {
            kit::place(ui, whole, Align::Min, |ui| crate::swap::swap(ui, "preview", &self.scramble, None, |ui| {
                if self.scramble.is_empty() { return }
                kit::place(ui, stage, Align::Center, |ui| kit::middle(ui, "preview", |ui| diagram::turnable(ui, 3, &self.scramble, stage.size())));
                let moves = crate::press::galley(ui, self.scramble.clone(), 15.0, 500, ink3(), under.width());
                ui.painter().galley(under.center() - moves.size() / 2.0, moves, egui::Color32::WHITE);
            }));
            return;
        }
        // A case after the other, none two times in a row, each for as long as it will be.
        let (seconds, pause) = if acts == Kind::Recognition { (Self::seconds(ctx) as f32, Self::pause(ctx).as_secs_f32()) } else { (0.0, 0.0) };
        let timed = seconds > 0.0;
        let turn = if timed { seconds + pause } else { 4.0 };
        // By the clock: at rest, the page's own time does not move.
        let gone = (qbix_core::clock::now() - self.shown_at).as_secs_f32();
        let (i, at) = ((gone / turn) as usize, gone % turn);
        let case = ids.get(i * 7 % ids.len().max(1)).and_then(|id| catalog().case(id));
        kit::place(ui, whole, Align::Min, |ui| crate::swap::swap(ui, "preview", (case.map(|c| &c.id), shown.solid, shown.hints), None, |ui| {
            kit::place(ui, stage, Align::Center, |ui| kit::middle(ui, "preview", |ui| match case {
                Some(c) => { diagram::case_in(ui, c, stage.size(), shown); }
                None => kit::empty(ui, t("Choose your cases"), t("Train the cases you learned, whole sets, or those you are slowest at.")),
            }));
        }));
        if let Some(c) = case {
            let asks = timed && at < seconds;
            kit::place(ui, under, Align::Min, |ui| crate::swap::swap(ui, "preview-said", (&c.id, asks), None, |ui| {
                if !asks {
                    crate::press::label_at(ui.painter(), under.center(), egui::Align2::CENTER_CENTER, c.said(), 17.0, 600, if timed { acc_ink() } else { ink2() });
                    return;
                }
                let w = under.width().min(stage.height()) * 0.8;
                let bar = |share: f32, colour: Color| crate::surface::fill(ui.painter(), Rect::from_min_size(under.center() - vec2(w / 2.0, 3.0), vec2((w * share).max(6.0), 6.0)), 3.0, colour);
                bar(1.0, track());
                bar(1.0 - at / seconds, acc());
            }));
            if asks { ui.ctx().request_repaint() } else { ui.ctx().request_repaint_after(Duration::from_secs_f32(turn - at + 0.02)) }
        }
        let foot = Rect::from_min_max(pos2(room.left(), room.bottom() - foot), room.max);
        let [view, hidden] = if standing(ctx) { cut(foot, [1.0, 1.8]) } else { [foot, Rect::from_min_max(pos2(foot.left(), foot.bottom() - 56.0), foot.max)] };
        kit::place(ui, view, if standing(ctx) { Align::Center } else { Align::Min }, |ui| if let Some(m) = Self::view_choice(ui, shown.solid, true) { out.push(m) });
        kit::place(ui, hidden, Align::Min, |ui| crate::swap::swap(ui, "hidden", shown.solid, None, |ui| {
            if !shown.solid { return }
            grid(ui, 1, 1, 56.0, |ui, _, r| if tile(ui, r, "hidden", shown.hints, t("Hidden stickers"), t("The stickers of the far sides that matter, beside the cube"), None) { out.push(Self::hints_toggle(shown.hints)) });
        }));
    }

    /// The cases trained: what chooses them, then how many of each set.
    fn chosen_cases(ui: &mut Ui, choice: &Choice, out: &mut Vec<Msg>) {
        kit::sec(ui, t("Cases"), None, |ui| {
            ui.spacing_mut().item_spacing.y = 16.0;
            if kit::pick(ui, t("Choose cases"), qbix_core::i18n::plural(choice.pool.len(), "{0} case", "{0} cases")) { out.push(Msg::Drawer(Some(Pane::Choose))) }
            bars(ui, &choice.by_set);
        });
    }

    /// The order cases come in, and what each try gives: in tiles where there is room, else in a line.
    fn order_wide(ui: &mut Ui, ctx: &Ctx, tall: bool, out: &mut Vec<Msg>) {
        let order = ctx.store.settings.order();
        kit::sec(ui, t("Draw order"), None, |ui| {
            let orders = [("random", "Random"), ("least", "Least practised first"), ("slowest", "Slowest first"), ("due", "Due for review")];
            let known = orders.iter().any(|o| o.0 == order);
            Pick::of(ui, "order", |ui, pick| grid(ui, 4, 2, if tall || standing(ctx) { 56.0 } else { 44.0 }, |ui, i, r| {
                let (id, name) = orders[i];
                if pick.tile(ui, r, id, order == id || (i == 0 && !known), t(name), String::new(), None) { out.push(Msg::Order(id.into())) }
            }));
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
        Pick::of(ui, "steps", |ui, pick| for method in ["CFOP", "ZZ", "Roux", "Petrus"] {
            let specs: Vec<&steps::Spec> = steps::specs().iter().filter(|s| s.method == method).collect();
            kit::sec(ui, method, None, |ui| grid(ui, specs.len(), cols, h, |ui, i, r| if pick.tile(ui, r, specs[i].id, specs[i].id == spec.id, t(specs[i].label), String::new(), None) { out.push(Msg::Target(specs[i].id.to_string())) }));
        });
    }

    fn moves_wide(&self, ui: &mut Ui, ctx: &Ctx, h: f32, out: &mut Vec<Msg>) {
        let (spec, n) = self.target(ctx);
        fold(ui, "moves", spec.moves, |ui| if !spec.moves.is_empty() { kit::sec(ui, t("Exact number of moves"), None, |ui| Pick::of(ui, "moves", |ui, pick| grid(ui, spec.moves.len(), spec.moves.len(), h, |ui, i, r| {
            if pick.figure(ui, r, i, spec.moves[i] == n, spec.moves[i].to_string(), false) { out.push(Msg::Moves(spec.moves[i])) }
        }))) });
    }

    pub(super) fn cases_wide(&self, ui: &mut Ui, ctx: &Ctx, start: (String, bool, Msg), out: &mut Vec<Msg>) {
        let choice = self.choice(ctx);
        let ids = &choice.pool;
        let order = match ctx.store.settings.order() { "least" => "Least practised first", "slowest" => "Slowest first", "due" => "Due for review", _ => "Random" };
        let sum = Sum { figure: ids.len().to_string(), of: unit(ids.len(), "{0} case", "{0} cases"), said: t(order) };
        let room = Self::bench(ui, ctx, out, sum, start);
        let [a, b, c] = panes(ctx, room, [1.0, 1.0, 1.1], 0.5);
        kit::place(ui, a, Align::Min, |ui| Self::chosen_cases(ui, &choice, out));
        kit::place(ui, b, Align::Min, |ui| tall_column(ui, "cases-order", 28.0, |ui| Self::order_wide(ui, ctx, b.height() > 420.0, out)));
        self.preview(ui, ctx, c, ids, out);
    }

    pub(super) fn recognition_wide(&self, ui: &mut Ui, ctx: &Ctx, start: (String, bool, Msg), out: &mut Vec<Msg>) {
        let choice = self.choice(ctx);
        let ids = &choice.pool;
        let seconds = Self::seconds(ctx);
        let pace = if seconds == 0 { t("No limit") } else { format!("{seconds} s") };
        let sum = Sum { figure: ids.len().to_string(), of: unit(ids.len(), "{0} case", "{0} cases"), said: format!("{} · {pace}", t("Time per case")) };
        let room = Self::bench(ui, ctx, out, sum, start);
        let [a, b, c] = panes(ctx, room, [1.0, 1.0, 1.1], 0.5);
        kit::place(ui, a, Align::Min, |ui| Self::chosen_cases(ui, &choice, out));
        // Both times as large as what is under them lets them be; in a low window, all of it in lines, as on a phone.
        let gap = if b.height() < 620.0 { 28.0 } else { 40.0 };
        let size = (b.height() - 360.0 - 3.0 * gap) / 2.0;
        kit::place(ui, b, Align::Min, |ui| if size >= 30.0 {
            kit::column(ui, gap, |ui| {
                Self::pace_wide(ui, ctx, size.min(b.height() * 0.16).min(84.0), out);
                Self::recog_check_wide(ui, ctx, out);
                Self::recog_order_wide(ui, ctx, out);
            })
        } else {
            tall_column(ui, "recognition-how", 18.0, |ui| {
                Self::pace(ui, ctx, out);
                Self::recog_check(ui, ctx, out);
                Self::recog_order(ui, ctx, out);
            })
        });
        self.preview(ui, ctx, c, ids, out);
    }

    fn recog_order_wide(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        kit::sec(ui, t("Draw order"), None, |ui| {
            let orders = Self::recog_orders(ctx);
            Pick::of(ui, "recog-order", |ui, pick| grid(ui, 2, 2, 56.0, |ui, i, r| if pick.tile(ui, r, ["random", "slowest"][i], orders[i].1, orders[i].0.clone(), String::new(), None) { out.push(orders[i].2.clone()) }));
        });
    }

    fn recog_check_wide(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        kit::sec(ui, t("Verification"), None, |ui| {
            let (checks, said) = Self::recog_checks(ctx);
            Pick::of(ui, "recog-check", |ui, pick| grid(ui, 3, 3, 56.0, |ui, i, r| if pick.tile(ui, r, ["after", "never", "before"][i], checks[i].1, checks[i].0.clone(), String::new(), None) { out.push(checks[i].2.clone()) }));
            kit::small(ui, said);
        });
    }

    /// Recognition's pace, in large.
    fn pace_wide(ui: &mut Ui, ctx: &Ctx, size: f32, out: &mut Vec<Msg>) {
        let seconds = Self::seconds(ctx);
        if let Some(s) = dial(ui, size, t("Time per case"), if seconds == 0 { t("No limit") } else { format!("{seconds} s") }, seconds as f32, 0.0..=20.0, 1.0) { out.push(Msg::Seconds(s as u32)) }
        // Without a limit, the next case waits to be asked for; without an answer to look at, it does not wait.
        let pauses = seconds > 0 && !Self::direct(ctx);
        fold(ui, "pause", pauses, |ui| {
            if !pauses { return }
            let pause = Self::pause(ctx).as_secs_f32();
            if let Some(s) = dial(ui, size, t("Time between cases"), format!("{pause:.1} s"), pause, 0.0..=10.0, 0.5) { out.push(Msg::Set("training.pause", s.to_string())) }
        });
    }

    pub(super) fn steps_config_wide(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (spec, n) = self.target(ctx);
        let sum = if spec.moves.is_empty() { Sum { figure: t(spec.label), of: spec.method.into(), said: String::new() } } else { Sum { figure: n.to_string(), of: unit(n as usize, "{0} move", "{0} moves"), said: format!("{} · {}", t(spec.label), spec.method) } };
        let room = Self::bench(ui, ctx, out, sum, (t("Start"), true, Msg::Begin));
        let [a, c] = panes(ctx, room, [2.0, 1.1], 0.6);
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
        let [a, c] = panes(ctx, room, [2.0, 1.1], 0.5);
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
        let [a, c] = panes(ctx, room, [2.0, 1.1], 0.5);
        kit::place(ui, a, Align::Min, |ui| kit::sec(ui, t("Cases"), None, |ui| bars(ui, &Self::by_set(due.iter().filter_map(|id| catalog().case(id))))));
        self.preview(ui, ctx, c, due, out);
    }

    /// A day without a training yet: what it can be made of, one of them making it at once, or the setup.
    pub(super) fn day_wide(ui: &mut Ui, ctx: &Ctx, start: (String, bool, Msg), out: &mut Vec<Msg>) {
        let sum = Sum { figure: "0".into(), of: unit(0, "{0} module", "{0} modules"), said: t("A few minutes a day, a step at a time.") };
        let room = Self::bench(ui, ctx, out, sum, start);
        let own = &ctx.store.settings.modules;
        let cols = ((room.width() + CLOSE) / (320.0 + CLOSE)).floor().clamp(2.0, 4.0) as usize;
        // As tall as the window has room for them.
        let lines = routine::MODULES.len().div_ceil(cols) + own.len().div_ceil(cols);
        let h = ((room.height() - 2.0 * LABEL - 34.0) / lines as f32 - CLOSE).clamp(96.0, 140.0);
        kit::place(ui, room, Align::Min, |ui| tall_column(ui, "day-empty", 34.0, |ui| {
            kit::sec(ui, t("Choose your modules"), None, |ui| grid(ui, routine::MODULES.len(), cols, h, |ui, i, r| {
                let (m, name) = routine::MODULES[i];
                if tile(ui, r, m, false, t(name), t(Self::asks(m)), None) { out.push(Msg::Module(m.into())) }
            }));
            if !own.is_empty() { kit::sec(ui, t("My modules"), None, |ui| grid(ui, own.len(), cols, h, |ui, i, r| if tile(ui, r, &own[i].id, false, own[i].title(), Self::summary(&own[i]), None) { out.push(Msg::Module(own[i].id.clone())) })) }
        }));
    }

    /// The setup's question, what there is to choose from across the window, and what it comes to at its foot.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn setup_wide(&self, ui: &mut Ui, ctx: &Ctx, s: &Setup, groups: &[(&str, Vec<&qbix_core::catalog::Set>)], ask: Ask, start: (String, bool, Msg), out: &mut Vec<Msg>) {
        let puzzle = Self::puzzle(ctx);
        let time = ["5 min", "15 min", "30 min"];
        let cases = groups.iter().flat_map(|g| &g.1).filter(|x| s.sets.contains(&x.id)).map(|x| x.count).sum::<usize>();
        let sum = match s.step {
            0 => Sum { figure: qbix_core::methods::get(&puzzle, &s.method).map_or_else(String::new, |m| t(&m.name)), of: String::new(), said: String::new() },
            1 => Sum { figure: cases.to_string(), of: unit(cases, "{0} case", "{0} cases"), said: String::new() },
            _ => Sum { figure: time[s.time.min(2) as usize].into(), of: t("Time a day"), said: s.offered().filter(|m| s.kept().contains(&m.0)).map(|m| t(m.1)).collect::<Vec<_>>().join(" · ") },
        };
        let room = Self::bench(ui, ctx, out, sum, start);
        // The question, large, between what goes back and what leaves.
        let x = room.left() + if ask.back.is_some() { 72.0 } else { 0.0 };
        if ask.back.is_some() && back(ui, Rect::from_min_size(room.min, vec2(52.0, 52.0))) { out.extend(ask.back) }
        let leave = Rect::from_min_size(pos2(room.right() - 140.0, room.top()), vec2(140.0, 52.0));
        if press(Look::Soft, vec![Bit::Text(ask.leave.0, 16.0, 600, ink2())]).padding(0.0, 0.0).id("setup-leave").show_at(ui, leave).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { out.push(ask.leave.1) }
        let title = crate::press::galley1(ui, ask.title, if standing(ctx) { 26.0 } else { 30.0 }, 600, ink(), leave.left() - x - 24.0);
        let sub = crate::press::galley1(ui, format!("{} · {}", ask.step, ask.sub), 16.0, 500, ink3(), leave.left() - x - 24.0);
        let under = room.top() + title.size().y + 2.0;
        ui.painter().galley(pos2(x, room.top()), title, egui::Color32::WHITE);
        ui.painter().galley(pos2(x, under), sub, egui::Color32::WHITE);
        let body = Rect::from_min_max(room.min + vec2(0.0, 52.0 + 40.0), room.max);
        kit::place(ui, body, Align::Min, |ui| match s.step {
            // The methods side by side, each with what it is and its steps in their order.
            0 => {
                let methods = qbix_core::methods::solving(&puzzle);
                let cols = methods.len().clamp(1, if standing(ctx) { 2 } else { 4 });
                let w = (body.width() - CLOSE * (cols - 1) as f32) / cols as f32 - 60.0;
                let about: Vec<_> = methods.iter().map(|m| crate::press::galley(ui, t(&m.summary), 16.0, 500, if m.id == s.method { acc_mute() } else { ink3() }, w)).collect();
                let steps = |m: &'static qbix_core::methods::Method| m.steps.iter().filter(|x| x.title != "Going further");
                let said = 72.0 + about.iter().map(|g| g.size().y).fold(0.0, f32::max) + 24.0;
                let most = methods.iter().map(|m| steps(m).count()).max().unwrap_or(0) as f32;
                let h = (body.height() / methods.len().div_ceil(cols).max(1) as f32 - CLOSE).clamp(76.0, said + 30.0 * most + 14.0);
                tall_column(ui, "setup-methods", 0.0, |ui| grid(ui, methods.len(), cols, h, |ui, i, r| {
                    let (m, on) = (methods[i], methods[i].id == s.method);
                    if press(Look::Chip { on }, vec![]).padding(0.0, 0.0).id(("tile", &m.id)).show_at(ui, r).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { out.push(Msg::SetupMethod(m.id.clone())) }
                    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
                    let x = r.left() + 30.0;
                    p.galley(pos2(x, r.top() + 24.0), crate::press::galley1(ui, t(&m.name), 26.0, 600, on_chosen(on, ink2()), w), egui::Color32::WHITE);
                    p.galley(pos2(x, r.top() + 62.0), about[i].clone(), egui::Color32::WHITE);
                    for (n, step) in steps(m).enumerate() {
                        let y = r.top() + said + 15.0 + 30.0 * n as f32;
                        if y + 15.0 > r.bottom() { break }
                        crate::press::label_at(&p, pos2(x, y), egui::Align2::LEFT_CENTER, (n + 1).to_string(), 15.0, 600, if on { acc_mute() } else { ink3() });
                        let name = crate::press::galley1(ui, t(&step.title), 15.0, 500, on_chosen(on, ink2()), w - 26.0);
                        p.galley(pos2(x + 26.0, y - name.size().y / 2.0), name, egui::Color32::WHITE);
                    }
                }));
            }
            // The sets of each step of the method, as many to a line as the window holds.
            1 => {
                let cols = ((body.width() + CLOSE) / (320.0 + CLOSE)).floor().clamp(2.0, 6.0) as usize;
                let lines: usize = groups.iter().map(|g| g.1.len().div_ceil(cols)).sum();
                let h = ((body.height() - (LABEL + 24.0) * groups.len() as f32) / lines.max(1) as f32 - CLOSE).clamp(60.0, 84.0);
                tall_column(ui, "setup-sets", 24.0, |ui| for (step, sets) in groups {
                    kit::sec(ui, t(step), None, |ui| grid(ui, sets.len(), cols, h, |ui, i, r| if tile(ui, r, &sets[i].id, s.sets.contains(&sets[i].id), t(&sets[i].label), Self::learned_of(ctx, sets[i]), None) { out.push(Msg::SetupSet(sets[i].id.clone())) }));
                })
            }
            _ => {
                let [a, b] = cut(body, [1.0, 2.0]);
                let offered: Vec<_> = s.offered().collect();
                let h = ((body.height() - LABEL) / 3.0 - CLOSE).clamp(64.0, if standing(ctx) { 170.0 } else { 120.0 });
                kit::place(ui, a, Align::Min, |ui| kit::sec(ui, t("Time a day"), None, |ui| Pick::of(ui, "setup-time", |ui, pick| grid(ui, 3, 1, h, |ui, i, r| {
                    if pick.figure(ui, r, i, s.time == i as u8, time[i].into(), true) { out.push(Msg::SetupTime(i as u8)) }
                }))));
                kit::place(ui, b, Align::Min, |ui| kit::sec(ui, t("What to train"), None, |ui| grid(ui, offered.len(), 2, h, |ui, i, r| {
                    let (m, name) = offered[i];
                    let (what, can) = s.about(m);
                    if tile(ui, r, m, can && s.modules.contains(m), t(name), t(what), None) && can { out.push(Msg::SetupModule(m)) }
                })));
            }
        });
    }

    /// A module's settings: what it trains and on what, how it goes and what ends it, what that looks like.
    pub(super) fn editor_wide(&self, ui: &mut Ui, ctx: &Ctx, m: &Module, out: &mut Vec<Msg>) {
        let pools = self.pools(ctx, m);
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
        let [a, b, c] = panes(ctx, body, [1.0, 1.0, 1.1], 0.6);
        // Its name, in large, then what is done of the whole module.
        if back(ui, Rect::from_min_size(room.min, vec2(52.0, 52.0))) { out.push(Msg::ModuleCancel) }
        kit::place(ui, Rect::from_min_max(room.min + vec2(64.0, 0.0), pos2(if standing(ctx) { room.right() - 372.0 } else { b.right() }, room.top() + 52.0)), Align::Min, |ui| {
            let mut name = m.name.clone();
            if kit::field_of(ui, &t(Self::name_of(Self::kind(ctx))), &mut name, 22.0, Margin::symmetric(18, 11)).changed() { change(out, &|m| m.name = name.chars().take(40).collect()) }
        });
        let kept = modules::exists(&ctx.store, &m.id);
        let daily = Rect::from_min_max(pos2(if standing(ctx) { room.right() - 360.0 } else { c.left() }, room.top()), pos2(c.right() - if kept { 62.0 } else { 0.0 }, room.top() + 52.0));
        if tile(ui, daily, "daily", routine::in_daily(&ctx.store, &m.id), t("In the daily training"), String::new(), None) { out.push(Msg::Module(m.id.clone())) }
        if kept {
            let r = press(Look::Danger, vec![Bit::Icon(icon::TRASH, 18.0, bad())]).padding(0.0, 0.0).id("module-delete").show_at(ui, Rect::from_min_size(pos2(c.right() - 52.0, room.top()), vec2(52.0, 52.0)));
            if kit::hint(r, t("Delete this module")).clicked() { out.push(Msg::ModuleDelete(m.id.clone())) }
        }

        let tall = a.height() > 560.0;
        kit::place(ui, a, Align::Min, |ui| tall_column(ui, "module-what", 28.0, |ui| {
            // The steps and the blind are the 3×3's.
            let kinds: Vec<(&str, &str, &str)> = [("recognition", "Recognition", "Name the case before the time runs out"), ("cases", "Cases", "Solve each case against the time"), ("steps", "Steps", "A cross, a block or a pair at a time"), ("blind", "Blind", "Memorise a scramble, then check the letters")].into_iter().filter(|k| m.puzzle == "333" || matches!(k.0, "recognition" | "cases")).collect();
            // As they are whatever the kind, and with room for what chooses the cases: nothing moves as one is taken for another.
            let one = tall;
            let h = ((a.height() - 2.0 * LABEL - 28.0 - 60.0) / if one { 8.0 } else { 4.0 } - CLOSE).clamp(48.0, if one { 72.0 } else { 84.0 });
            kit::sec(ui, t("What it trains"), None, |ui| Pick::of(ui, "module-kind", |ui, pick| grid(ui, kinds.len(), if one { 1 } else { 2 }, h, |ui, i, r| if pick.tile(ui, r, kinds[i].0, kinds[i].0 == m.kind, t(kinds[i].1), if h < if one { 60.0 } else { 76.0 } || !(one || a.width() > 380.0) { String::new() } else { t(kinds[i].2) }, None) { change(out, &|m| m.kind = kinds[i].0.into()) })));
            fold(ui, "module-cases", if m.has_cases() { "cases" } else { &m.kind }, |ui| if m.has_cases() {
                kit::sec(ui, t("Cases"), None, |ui| {
                    ui.spacing_mut().item_spacing.y = CLOSE;
                    Pick::of(ui, "module-from", |ui, pick| grid(ui, 4, if one { 1 } else { 2 }, h, |ui, i, r| if pick.tile(ui, r, FROM[i].0, i == from, t(FROM[i].1), String::new(), Some(pools[i].len().to_string())) {
                        change(out, &|m| m.from = FROM[i].0.into());
                        // Nothing chosen yet: that comes first.
                        if i == 3 && pools[3].is_empty() { out.push(Msg::Drawer(Some(Pane::Choose))) }
                    }));
                    fold(ui, "module-from", from == 3, |ui| if from == 3 && kit::pick(ui, t("Choose cases"), qbix_core::i18n::plural(pools[3].len(), "{0} case", "{0} cases")) { out.push(Msg::Drawer(Some(Pane::Choose))) });
                });
            } else if m.kind == "steps" { self.step_list(ui, ctx, out) });
        }));
        kit::place(ui, b, Align::Min, |ui| tall_column(ui, "module-how", if tall { 30.0 } else { 18.0 }, |ui| {
            let size = (b.height() * 0.085).clamp(30.0, 60.0);
            fold(ui, "module-kind", &m.kind, |ui| match m.kind.as_str() {
                "recognition" if tall => kit::column(ui, 30.0, |ui| {
                    Self::pace_wide(ui, ctx, size, out);
                    Self::recog_check_wide(ui, ctx, out);
                    Self::recog_order_wide(ui, ctx, out);
                }),
                // Closer in a low window, for what ends it to keep its room.
                "recognition" => kit::column(ui, 18.0, |ui| {
                    Self::pace(ui, ctx, out);
                    Self::recog_check(ui, ctx, out);
                    Self::recog_order(ui, ctx, out);
                }),
                "cases" => Self::order_wide(ui, ctx, tall, out),
                "steps" => {
                    self.moves_wide(ui, ctx, 56.0, out);
                    let check = ctx.store.settings.pref("training.check") == Some("on");
                    kit::sec(ui, t("How it goes"), None, |ui| Pick::of(ui, "module-check", |ui, pick| grid(ui, 2, 2, 56.0, |ui, i, r| if pick.tile(ui, r, ["timed", "head"][i], check == (i == 1), t(["Against the time", "In the head"][i]), String::new(), None) { out.push(Msg::Set("training.check", if i == 1 { "on" } else { "off" }.into())) })));
                }
                _ => {}
            });
            kit::sec(ui, t("What ends it"), None, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                let items = [(t("Tries"), m.goal > 0 && !m.minutes), (t("Minutes"), m.goal > 0 && m.minutes), (t("No end"), m.goal == 0)];
                if let Some(i) = kit::segments_of(ui, &items, true) { change(out, &|m| (m.goal, m.minutes) = [(20, false), (5, true), (0, false)][i]) }
                fold(ui, "module-goal", m.goal > 0, |ui| {
                    if m.goal == 0 { return }
                    let (text, most) = if m.minutes { (format!("{} min", m.goal), 60.0) } else { (qbix_core::i18n::plural(m.goal as usize, "{0} try", "{0} tries"), 100.0) };
                    let slid = if tall { dial(ui, size, t("How much"), text, m.goal as f32, 1.0..=most, 1.0) } else { kit::slider(ui, t("How much"), text, m.goal as f32, 1.0..=most, 1.0) };
                    if let Some(v) = slid { change(out, &|m| m.goal = v as u32) }
                });
            });
        }));
        self.preview(ui, ctx, c, &pools[from], out);
    }

    /// The trainings and the modules, a card each, as many to a line as the window holds.
    pub(super) fn modules_wide(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let settings = &ctx.store.settings;
        // One card more, what makes a new one.
        let add = |ui: &mut Ui, at: Rect, id: &str, name: &str| press(Look::Soft, vec![Bit::Icon(icon::PLUS, 18.0, ink2()), Bit::Text(t(name), 16.0, 600, ink2())]).id(("wide-add", id)).show_at(ui, at).on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        let edit = |ui: &mut Ui, card: Rect, id: &str, tip: &str| {
            let r = press(Look::Ghost, vec![Bit::Icon(icon::PENCIL, 16.0, ink3())]).padding(0.0, 0.0).id(("wide-edit", id)).show_at(ui, Rect::from_min_size(pos2(card.right() - 52.0, card.top() + 12.0), vec2(40.0, 40.0)));
            kit::hint(r, t(tip)).clicked()
        };
        kit::wide_scroll(ui, "modules-wide", |ui| {
            // From where the other pages begin.
            ui.add_space(8.0);
            kit::inset(ui, |ui| kit::column(ui, 34.0, |ui| {
                let cols = ((ui.available_width() + CLOSE) / (320.0 + CLOSE)).floor().clamp(2.0, 6.0) as usize;
                let trainings = &settings.trainings;
                let parts: Vec<Vec<Module>> = trainings.iter().map(|x| x.parts(&ctx.store)).collect();
                // Its modules in their order: four of them, then how many more.
                let lines = parts.iter().map(Vec::len).max().unwrap_or(0).clamp(2, 5);
                kit::sec(ui, t("My trainings"), None, |ui| {
                    if trainings.is_empty() { kit::small(ui, t("Several modules in one go, one after the other, in the order you want.")); }
                    grid(ui, trainings.len() + 1, cols, if trainings.is_empty() { 76.0 } else { 76.0 + 24.0 * lines as f32 }, |ui, i, r| {
                        let Some(x) = trainings.get(i) else { if add(ui, r, "training", "Create a training") { out.push(Msg::TrainingEdit(None)) } return };
                        let response = ui.interact(r, egui::Id::unique(("wide-training", &x.id)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &x.name));
                        let (over, down) = crate::press::springs(ui, response.id, response.hovered(), response.is_pointer_button_down_on());
                        crate::shape::pebble(ui.painter(), r, mix(shade_of(TONES[1]), ink(), 0.05 * over + 0.08 * down));
                        on_tone(1, || {
                            let name = crate::press::galley1(ui, x.name.clone(), 21.0, 600, ink(), r.width() - 84.0);
                            ui.painter().galley(pos2(r.left() + 26.0, r.top() + 20.0), name, egui::Color32::WHITE);
                            for (n, m) in parts[i].iter().take(lines).enumerate() {
                                let more = n + 1 == lines && parts[i].len() > lines;
                                let said = if more { format!("+ {}", parts[i].len() - n) } else { m.title() };
                                let y = r.top() + 70.0 + 24.0 * n as f32;
                                if !more { crate::press::label_at(ui.painter(), pos2(r.left() + 26.0, y), egui::Align2::LEFT_CENTER, (n + 1).to_string(), 14.0, 600, ink3()); }
                                let line = crate::press::galley1(ui, said, 14.0, 500, ink2(), r.width() - 64.0);
                                ui.painter().galley(pos2(r.left() + 46.0, y - line.size().y / 2.0), line, egui::Color32::WHITE);
                            }
                            if edit(ui, r, &x.id, "Edit") { out.push(Msg::TrainingEdit(Some(x.id.clone()))) } else if response.clicked() { out.push(Msg::Run(x.id.clone())) }
                        });
                    });
                });
                let mut card = |ui: &mut Ui, r: Rect, m: &Module, about: String, tip: &str| {
                    let lines = Bit::Lines(vec![(m.title(), 16.0, 600, ink()), (about, 13.0, 400, ink3())], 2.0);
                    // What is said keeps clear of the pencil.
                    let bits = vec![Bit::Icon(Self::glyph(m), 20.0, acc_ink()), lines, Bit::Fill, Bit::Paint(vec2(34.0, 1.0), Box::new(|_, _| {}))];
                    let pressed = press(Look::Chip { on: false }, bits).padding(18.0, 0.0).spacing(12.0).id(("wide-module", m.id.as_str())).show_at(ui, r).on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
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
            ui.add_space(24.0);
        });
    }

    /// What tells a training's modules apart whatever their order: which it is, and which time it comes.
    pub(super) fn part_keys(d: &Training) -> Vec<egui::Id> { d.modules.iter().enumerate().map(|(i, m)| egui::Id::unique(("training-part", m, d.modules[..i].iter().filter(|x| *x == m).count()))).collect() }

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
        let [a, c] = panes(ctx, Rect::from_min_max(room.min + vec2(0.0, 78.0), room.max), [1.0, 1.4], 0.42);
        let kept = ctx.store.settings.trainings.iter().any(|x| x.id == d.id);
        if back(ui, Rect::from_min_size(room.min, vec2(52.0, 52.0))) { out.push(Msg::TrainingCancel) }
        kit::place(ui, Rect::from_min_max(room.min + vec2(64.0, 0.0), pos2(room.right() - if kept { 62.0 } else { 0.0 }, room.top() + 52.0)), Align::Min, |ui| {
            let mut name = d.name.clone();
            if kit::field_of(ui, &t("Training"), &mut name, 22.0, Margin::symmetric(18, 11)).changed() { change(out, &|d| d.name = name.chars().take(40).collect()) }
        });
        if kept {
            let r = press(Look::Danger, vec![Bit::Icon(icon::TRASH, 18.0, bad())]).padding(0.0, 0.0).id("training-delete").show_at(ui, Rect::from_min_size(pos2(room.right() - 52.0, room.top()), vec2(52.0, 52.0)));
            if kit::hint(r, t("Delete this training")).clicked() { out.push(Msg::TrainingDelete(d.id.clone())) }
        }
        kit::place(ui, a, Align::Min, |ui| kit::sec(ui, t("Its modules, in this order"), None, |ui| {
            fold(ui, "training-empty", n == 0, |ui| if n == 0 { kit::small(ui, t("Several modules in one go, one after the other, in the order you want.")); });
            let h = follow(ui, "training-part-height", ((ui.available_height() + 6.0) / n.max(1) as f32 - 6.0).clamp(64.0, 96.0));
            let keys = Self::part_keys(d);
            kit::scroll(ui, "training-parts", |ui| egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), ..Margin::ZERO }).show(ui, |ui| kit::column(ui, 6.0, |ui| shelf(ui, "training-parts", &keys, |ui, i| {
                let Some(m) = &parts[i] else { return };
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
                // The first to run of the colour, each after it a shade less: as a day's training.
                let tone = i.min(3);
                crate::shape::pebble(ui.painter(), r, shade_of(follow(ui, ("training-part-tone", keys[i]), TONES[tone])));
                on_tone(tone, || {
                    crate::press::label_at(ui.painter(), pos2(r.left() + 28.0, r.center().y), egui::Align2::LEFT_CENTER, (i + 1).to_string(), 30.0, 600, ink());
                    let w = r.width() - 70.0 - 122.0;
                    let (name, sub) = (crate::press::galley1(ui, m.title(), 18.0, 600, ink(), w), crate::press::galley1(ui, Self::summary(m), 13.0, 500, ink3(), w));
                    let y = r.center().y - (name.size().y + sub.size().y + 1.0) / 2.0;
                    let under = y + name.size().y + 1.0;
                    ui.painter().galley(pos2(r.left() + 66.0, y), name, egui::Color32::WHITE);
                    ui.painter().galley(pos2(r.left() + 66.0, under), sub, egui::Color32::WHITE);
                    let tool = |ui: &mut Ui, x: f32, glyph: char, tip: &str| {
                        let r = press(Look::Soft, vec![Bit::Icon(glyph, 16.0, ink())]).padding(0.0, 0.0).id(("wide-part", tip, i)).show_at(ui, Rect::from_center_size(pos2(x, r.center().y), vec2(40.0, 40.0)));
                        kit::hint(r, t(tip)).clicked()
                    };
                    if i > 0 && tool(ui, r.right() - 84.0, icon::CHEVRON_UP, "Move up") { change(out, &|d| d.modules.swap(i - 1, i)) }
                    if tool(ui, r.right() - 38.0, icon::CLOSE, "Remove") { change(out, &|d| { d.modules.remove(i); }) }
                });
            }))));
        }));
        kit::place(ui, c, Align::Min, |ui| kit::sec(ui, t("Add a module"), None, |ui| {
            kit::scroll(ui, "training-add", |ui| egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), ..Margin::ZERO }).show(ui, |ui| {
                let all: Vec<Module> = ctx.store.settings.modules.iter().cloned().chain(modules::ready(&Self::puzzle(ctx)).into_iter().map(|r| r.0)).collect();
                let cols = ((ui.available_width() + CLOSE) / (320.0 + CLOSE)).floor().clamp(2.0, 4.0) as usize;
                grid(ui, all.len() + 1, cols, 80.0, |ui, i, r| {
                    let Some(m) = i.checked_sub(1).map(|i| &all[i]) else {
                        if press(Look::Soft, vec![Bit::Icon(icon::PLUS, 18.0, ink2()), Bit::Text(t("Create a module"), 16.0, 600, ink2())]).id("training-new-module").show_at(ui, r).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { out.push(Msg::ModuleEdit(None)) }
                        return;
                    };
                    let lines = Bit::Lines(vec![(m.title(), 16.0, 600, ink()), (Self::summary(m), 13.0, 400, ink3())], 2.0);
                    if press(Look::Chip { on: false }, vec![Bit::Icon(Self::glyph(m), 20.0, acc_ink()), lines, Bit::Fill, Bit::Icon(icon::PLUS, 18.0, ink3())]).padding(18.0, 0.0).spacing(12.0).id(("wide-take", m.id.as_str())).show_at(ui, r).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { change(out, &|d| d.modules.push(m.id.clone())) }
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
        let mut ctx = Ctx::new(Default::default());
        assert_eq!(panes(&ctx, room, [1.0, 1.0, 2.0], 0.5), [a, b, c]);
        ctx.width = 800.0;
        let [a, b, c] = panes(&ctx, room, [1.0, 1.0, 2.0], 0.5);
        assert_eq!((a.left(), b.right(), a.width(), c.left(), c.right(), c.bottom(), a.height()), (40.0, 1040.0, b.width(), 40.0, 1040.0, 480.0, c.height()));
        assert_eq!((unit(1, "{0} try", "{0} tries"), unit(21, "{0} try", "{0} tries")), ("try".to_string(), "tries".to_string()));
    }
}
