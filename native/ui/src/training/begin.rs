//! A phone's training before it begins, and once it is over. Before: its cases drawn, and on the dock how many they are; how
//! they are asked is in a sheet of its own. After: each case as it went, the slowest first, and on the dock what they come to
//! and what to train now; all the figures in a sheet.
use super::*;
use crate::sketch::{Choice, Sketch, choices};

const GAP: f32 = 8.0;

/// What a training came to, for a phone's dock: the figure, what it is of, how it goes against before.
struct Came {
    figure: String,
    of: String,
    by: Option<(String, fn() -> Color)>,
}

impl Page {
    /// How many, large on the page's colour `edge` is the top of, and what is said of them under it.
    pub(super) fn counted(ui: &Ui, edge: f32, size: f32, n: String, said: String) {
        let x = ui.max_rect().left();
        let y = edge + 24.0 + size * 0.37;
        kit::digits(ui, pos2(x, y), &n, size, false, ink);
        block::over(edge + 40.0, || {
            let g = crate::press::galley(ui, said, 17.0, 500, ink3(), ui.max_rect().width());
            ui.painter().galley(pos2(x, y + size * 0.37 + 14.0), g, egui::Color32::WHITE);
        });
    }

    /// What kind of training it is, as large as the number it stands across from.
    pub(super) fn told_by(ui: &Ui, edge: f32, size: f32, kind: Kind) {
        let tall = size * 0.66;
        block::over(edge + 40.0, || kit::icon_at(ui.painter(), pos2(ui.max_rect().right() - tall / 2.0 - 4.0, edge + 24.0 + size * 0.37), Self::glyph_of(kind), tall, ink()));
    }

    /// Cases in a grid that has all of `room`: as large as they can be, `most` of them at most on a line, in tiles whose
    /// colour is `tint`'s; `under`, what is written under each. What has no room is only counted in the last tile, unless it
    /// scrolls (`all`).
    #[allow(clippy::too_many_arguments)]
    fn cases_grid(ui: &mut Ui, room: Rect, cases: &[&'static Case], all: bool, tint: impl Fn(usize) -> Color, tall: f32, under: impl Fn(&egui::Painter, usize, Rect)) {
        let n = cases.len();
        if n == 0 || room.height() < 60.0 { return }
        let cols = match n { 1 => 1, 2..=4 => 2, 5..=9 => 3, _ => 4 };
        let w = ((room.width() - GAP * (cols - 1) as f32) / cols as f32).min(if n == 1 { 340.0 } else { f32::INFINITY });
        // As wide as it is tall, but for what is written under it; less where they would not all be seen.
        let rows = n.div_ceil(cols);
        let high = if all || n > 9 { w + tall } else { (w + tall).min((room.height() - GAP * (rows - 1) as f32) / rows as f32) }.max(64.0);
        let seen = if all { rows } else { rows.min(((room.height() + GAP) / (high + GAP)) as usize).max(1) };
        let shown = if seen < rows { seen * cols - 1 } else { n };
        let at = |i: usize| Rect::from_min_size(room.min + vec2((w + GAP) * (i % cols) as f32, (high + GAP) * (i / cols) as f32), vec2(w, high));
        for (i, c) in cases.iter().take(shown).enumerate() {
            let r = at(i);
            if !ui.is_rect_visible(r) { continue }
            crate::shape::pebble(ui.painter(), r, tint(i));
            let side = (w.min(high - tall) * if n <= 4 { 0.62 } else { 0.66 }).max(24.0);
            diagram::draw_case(ui, Rect::from_center_size(pos2(r.center().x, r.top() + (high - tall) / 2.0 + if tall > 0.0 { 5.0 } else { 0.0 }), vec2(side, side)), c);
            under(ui.painter(), i, r);
        }
        if shown < n {
            let r = at(shown);
            crate::shape::pebble(ui.painter(), r, sunken());
            crate::press::label_at(ui.painter(), r.center(), egui::Align2::CENTER_CENTER, format!("+{}", n - shown), 20.0, 600, ink2());
        }
    }

    /// The cases chosen, before they are trained; pressed, others are chosen. The dock says how many, and begins.
    pub(super) fn gallery(&self, ui: &mut Ui, ctx: &Ctx, pool: &[String], said: String, name: String, out: &mut Vec<Msg>) {
        let room = kit::rest(ui);
        let edge = room.bottom() - Self::review_rest(ctx);
        let over = Rect::from_min_max(room.min, pos2(room.right(), edge - 12.0));
        let cases: Vec<&'static Case> = pool.iter().filter_map(|id| catalog().case(id)).collect();
        if cases.is_empty() {
            kit::place(ui, over, Align::Min, |ui| kit::middle(ui, "no-pool", |ui| kit::empty(ui, t("Choose your cases"), String::new())));
        } else {
            let r = ui.interact(over, egui::Id::unique("gallery"), egui::Sense::click());
            Self::cases_grid(ui, over, &cases, false, |_| sunken(), 0.0, |_, _, _| {});
            if kit::hint(r.on_hover_cursor(egui::CursorIcon::PointingHand), t("Choose cases")).clicked() { out.push(Msg::Drawer(Some(Pane::Choose))) }
        }
        Self::counted(ui, edge, Self::review_size(ctx), cases.len().to_string(), said);
        Self::told_by(ui, edge, Self::review_size(ctx), Self::kind(ctx));
        block::start(ui, |ui| {
            let (name, m) = if cases.is_empty() { (t("Choose cases"), Msg::Drawer(Some(Pane::Choose))) } else { (name, Msg::Begin) };
            if kit::button(Look::Primary, None, name, false).width(W::Fill).height(50.0).show(ui).clicked() { out.push(m) }
        });
    }

    /// A phone's modules, two by two: a case of what each trains, its name, how much of it there is. One's own first, then
    /// those ready to go, then what puts several in a row.
    pub(super) fn modules_tiles(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        const TALL: f32 = 128.0;
        let (own, trainings) = (&ctx.store.settings.modules, &ctx.store.settings.trainings);
        // How long a case shows, and what ends it.
        let fact = |m: &Module| {
            let seconds = m.prefs.get("training.seconds").filter(|s| m.kind == "recognition" && *s != "0").map(|s| format!("{s} s"));
            let goal = (m.goal > 0).then(|| if m.minutes { format!("{} min", m.goal) } else { format!("× {}", m.goal) });
            [goal, seconds].into_iter().flatten().collect::<Vec<_>>().join(" · ")
        };
        struct Tile { id: String, glyph: char, case: Option<&'static Case>, name: String, fact: String, start: Msg, change: Option<Msg> }
        let of = |m: &Module| Tile { id: m.id.clone(), glyph: Self::glyph(m), case: m.cases.first().and_then(|c| catalog().case(c)), name: m.title(), fact: fact(m), start: Msg::Start(Some(m.id.clone())), change: Some(Msg::ModuleEdit(Some(m.id.clone()))) };
        let mine: Vec<Tile> = trainings.iter().map(|x| Tile { id: x.id.clone(), glyph: icon::LAYERS, case: None, name: x.name.clone(), fact: qbix_core::i18n::plural(x.modules.len(), "{0} module", "{0} modules"), start: Msg::Run(x.id.clone()), change: Some(Msg::TrainingEdit(Some(x.id.clone()))) }).chain(own.iter().map(of)).collect();
        let mut ready: Vec<Tile> = modules::ready(&Self::puzzle(ctx)).iter().map(|r| of(&r.0)).collect();
        ready.push(Tile { id: "create".into(), glyph: icon::PLUS, case: None, name: t("Create a training"), fact: String::new(), start: Msg::TrainingEdit(None), change: None });
        let grid = |ui: &mut Ui, all: Vec<Tile>, out: &mut Vec<Msg>| {
            let w = (ui.available_width() - GAP) / 2.0;
            let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), all.len().div_ceil(2) as f32 * (TALL + GAP) - GAP), egui::Sense::hover());
            for (i, x) in all.into_iter().enumerate() {
                let r = Rect::from_min_size(room.min + vec2((w + GAP) * (i % 2) as f32, (TALL + GAP) * (i / 2) as f32), vec2(w, TALL));
                if !ui.is_rect_visible(r) { continue }
                if press(Look::Chip { on: false }, vec![]).padding(0.0, 0.0).id(("module", &x.id)).show_at(ui, r).clicked() { out.push(x.start) }
                let at = r.left_top() + vec2(40.0, 40.0);
                match x.case { Some(c) => diagram::draw_case(ui, Rect::from_center_size(at, vec2(48.0, 48.0)), c), None => kit::icon_at(ui.painter(), at, x.glyph, 26.0, ink()) }
                let name = crate::press::galley(ui, x.name, 15.0, 600, ink(), w - 36.0);
                let fact = crate::press::galley1(ui, x.fact, 13.0, 500, ink3(), w - 36.0);
                let y = r.bottom() - 14.0 - if fact.size().x > 0.0 { fact.size().y + 2.0 } else { 0.0 };
                ui.painter().galley(pos2(r.left() + 18.0, y - name.size().y), name, egui::Color32::WHITE);
                ui.painter().galley(pos2(r.left() + 18.0, y + 2.0), fact, egui::Color32::WHITE);
                if let Some(m) = x.change {
                    let e = press(Look::Ghost, vec![Bit::Icon(icon::PENCIL, 16.0, ink3())]).padding(0.0, 0.0).id(("module-edit", &x.id)).show_at(ui, Rect::from_center_size(r.right_top() + vec2(-32.0, 32.0), vec2(44.0, 44.0)));
                    if kit::hint(e, t("Edit")).clicked() { out.push(m) }
                }
            }
        };
        if !mine.is_empty() { kit::sec(ui, t("My modules"), None, |ui| grid(ui, mine, out)) }
        kit::sec(ui, t("Ready to go"), None, |ui| grid(ui, ready, out));
    }

    /// How the cases are asked, in a sheet: each choice drawn.
    pub(super) fn options_sheet(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        kit::scroll(ui, "training-options", |ui| kit::column(ui, 24.0, |ui| if Self::kind(ctx) == Kind::Recognition {
            Self::pace(ui, ctx, out);
            Self::recog_check(ui, ctx, out);
            Self::view_settings(ui, ctx, out);
            Self::recog_order(ui, ctx, out);
        } else {
            self.order_and_auf(ui, ctx, out);
        }));
    }

    /// What is shown of a case, each choice drawn.
    pub(super) fn shows(ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let (setup, solution, auf) = (Self::setup_shown(ctx), Self::solution_shown(ctx), ctx.store.settings.pref("training.auf") != Some("off"));
        let set = |key: &'static str, on: bool| Msg::Set(key, if on { "off" } else { "on" }.into());
        let all = vec![
            Choice { name: t("Setup"), tip: t("The moves that make the case; without them, the case is drawn"), on: setup, sketch: Sketch::Moves },
            Choice { name: t("Random AUF"), tip: t("Adds a random U turn before the case"), on: auf, sketch: Sketch::Turn },
            Choice { name: t("Solution"), tip: t("The case's algorithm under the time, from the start of each try"), on: solution, sketch: Sketch::Answer },
        ];
        if let Some(i) = choices(ui, 3, all) { out.push([set("training.setup", setup), Msg::RandomAuf, set("training.solution", solution)][i].clone()) }
    }

    /// How high a phone's dock stands at the end of a training, as the shell leaves it.
    pub(super) fn over_rest(ctx: &Ctx) -> f32 { block::foot() + block::pad() + 50.0 + 10.0 + 54.0 + 20.0 + 22.0 + 12.0 + Self::over_size(ctx) * 0.74 + 26.0 }
    fn over_size(ctx: &Ctx) -> f32 { (ctx.height * 0.14).clamp(84.0, 128.0) }

    fn came(&self, ctx: &Ctx, tries: &[training::RecogTry], kept: bool) -> Came {
        let judged = self.known + self.missed;
        if judged > 0 { return Came { figure: self.known.to_string(), of: tf("{0} found of {1}", &[&"", &judged]).trim().to_string(), by: None } }
        if let Some(r) = training::recognition(tries) {
            let of = if kept { qbix_core::i18n::plural(r.count, "mean of {0} case", "mean of {0} cases") } else { qbix_core::i18n::plural(r.count, "mean of {0} try", "mean of {0} tries") };
            return Came { figure: fmt_time(Some(r.mean)), of, by: Self::gain(self.compared(ctx, tries, &r, kept).changes.iter().map(|x| x.1)) };
        }
        let n = if ctx.store.settings.module.as_ref().is_some_and(|m| m.minutes) { self.made } else { self.done as usize };
        Came { figure: n.to_string(), of: qbix_core::i18n::plural(n, "{0} try", "{0} tries").split_once(' ').map_or_else(String::new, |w| w.1.to_string()), by: None }
    }

    /// The end of a training on a phone: its `title`, each of its cases as it went (the ones to work on in the page's
    /// colour), and on the dock what they come to, what to train now (none when `onward`, where what comes next is known),
    /// its `buttons`, and the figures' sheet.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn over(&self, ui: &mut Ui, ctx: &Ctx, title: String, tries: &[training::RecogTry], kept: bool, onward: bool, buttons: Vec<(String, Look, Msg)>, out: &mut Vec<Msg>) {
        let room = kit::rest(ui);
        let edge = ui.ctx().viewport_rect().bottom() - Self::over_rest(ctx);
        let size = Self::over_size(ctx);
        let advice = training::recognition(tries).filter(|_| !onward).and_then(|r| self.advice(ctx, tries, &r, kept));
        let cases = training::each(tries);
        tx1(&mut ui.new_child(egui::UiBuilder::new().max_rect(room)), title, 24.0, 600, ink());
        let over = Rect::from_min_max(room.min + vec2(0.0, 46.0), pos2(room.right(), edge - 12.0));
        if cases.is_empty() {
            self.tries_grid(ui, over, tries);
        } else {
            let (drawn, work): (Vec<&'static Case>, usize) = (cases.iter().map(|w| w.case).collect(), advice.as_ref().map_or(0, |a| a.cases.len()));
            let worked = |i: usize| work > 0 && advice.as_ref().is_some_and(|a| a.cases.iter().any(|w| w.case.id == cases[i].case.id));
            let tint = |i: usize| if worked(i) { mix(ground(), acc(), 0.28) } else { sunken() };
            kit::place(ui, over, Align::Min, |ui| kit::scroll(ui, "over", |ui| {
                let n = drawn.len();
                let cols = match n { 1 => 1, 2..=4 => 2, 5..=9 => 3, _ => 4 };
                let w = ((over.width() - GAP * (cols - 1) as f32) / cols as f32).min(if n == 1 { 340.0 } else { f32::INFINITY });
                let (r, _) = ui.allocate_exact_size(vec2(over.width(), n.div_ceil(cols) as f32 * (w + 24.0 + GAP) - GAP), egui::Sense::hover());
                Self::cases_grid(ui, r, &drawn, true, tint, 24.0, |p, i, r| {
                    let c = &cases[i];
                    let y = r.bottom() - if n <= 4 { 20.0 } else { 14.0 };
                    if c.missed { return kit::icon_at(p, pos2(r.center().x, y - 8.0), icon::CLOSE, 18.0, bad()) }
                    crate::press::label_at(p, pos2(r.center().x, y), egui::Align2::CENTER_BOTTOM, fmt_time(Some(c.ms)), if n <= 4 { 20.0 } else { 16.0 }, 600, ink());
                });
            }));
        }
        let came = self.came(ctx, tries, kept);
        lying(ui, |ui| {
            let y = edge + 26.0 + size * 0.37;
            let fits = size.min(100.0 * room.width() * 0.7 / kit::digits_width(ui, &came.figure, 100.0, false).max(1.0));
            kit::digits_on(ui, pos2(room.left(), y), &came.figure, fits, ink());
            if let Some((by, colour)) = came.by { crate::press::label_at(ui.painter(), pos2(room.right(), y + size * 0.37 + 4.0), egui::Align2::RIGHT_BOTTOM, by, 21.0, 600, colour()); }
            crate::press::label_at(ui.painter(), pos2(room.left(), y + size * 0.37 + 12.0), egui::Align2::LEFT_TOP, came.of, 16.0, 500, ink3());
            // What to do now has the whole width; the rest shares the line under it, the figures at its end.
            let (mut first, mut rest): (Vec<_>, Vec<_>) = buttons.into_iter().partition(|b| b.1 == Look::Primary);
            if let Some(a) = advice {
                rest.extend(first.drain(..).map(|(n, _, m)| (n, Look::Soft, m)));
                let name = match a.cases.len() { 0 => t("Against the clock"), n => qbix_core::i18n::plural(n, "Work on your slowest case", "Work on your {0} slowest cases") };
                first.push((name, Look::Primary, Msg::Advised(Box::new(a.module))));
            }
            let foot = Rect::from_min_max(pos2(room.left(), room.bottom() - 50.0), room.max);
            for (name, look, m) in first { if kit::button(look, None, name, false).id("over-first").show_at(ui, foot.translate(vec2(0.0, -64.0)).with_min_y(foot.top() - 64.0)).clicked() { out.push(m) } }
            let w = (foot.width() - 50.0 - GAP * rest.len() as f32) / rest.len().max(1) as f32;
            for (i, (name, _, m)) in rest.into_iter().enumerate() {
                if kit::button(Look::Soft, None, name, false).id(("over", i)).show_at(ui, Rect::from_min_size(foot.min + vec2((w + GAP) * i as f32, 0.0), vec2(w, 50.0))).clicked() { out.push(m) }
            }
            let r = press(Look::Soft, vec![Bit::Icon(icon::CHART, 20.0, ink())]).padding(0.0, 0.0).id("over-figures").show_at(ui, Rect::from_min_max(pos2(foot.right() - 50.0, foot.top()), foot.max));
            if kit::hint(r, t("Progress")).clicked() { out.push(Msg::Drawer(Some(Pane::Figures))) }
        });
    }

    /// Tries of no case: their times, or those found and missed, as many tiles.
    fn tries_grid(&self, ui: &mut Ui, room: Rect, tries: &[training::RecogTry]) {
        let judged = (self.known + self.missed) as usize;
        let n = if tries.is_empty() { judged } else { tries.len() };
        let (cols, high) = (if tries.is_empty() { 5 } else { 3 }, 56.0);
        let w = (room.width() - GAP * (cols - 1) as f32) / cols as f32;
        for i in 0..n.min(cols * ((room.height() + GAP) / (high + GAP)) as usize) {
            let r = Rect::from_min_size(room.min + vec2((w + GAP) * (i % cols) as f32, (high + GAP) * (i / cols) as f32), vec2(w, high));
            crate::shape::pebble(ui.painter(), r, sunken());
            match tries.get(i) {
                Some(x) => { crate::press::label_at(ui.painter(), r.center(), egui::Align2::CENTER_CENTER, if x.2 { "DNF".into() } else { fmt_time(Some(x.1 as f64)) }, 18.0, 600, if x.2 { bad() } else { ink() }); }
                None => { let found = i < self.known as usize; kit::icon_at(ui.painter(), r.center(), if found { icon::CHECK } else { icon::CLOSE }, 22.0, if found { ok() } else { bad() }) }
            }
        }
    }

    /// All there is to read of the training just done, in a sheet.
    pub(super) fn figures_sheet(&self, ui: &mut Ui, ctx: &Ctx) {
        let solved = self.solved(ctx);
        let module = ctx.store.settings.module.as_ref();
        let kept = module.map_or(Self::kind(ctx) != Kind::Cases, |m| m.kind == "recognition");
        let tries = if kept { &self.tries } else { &solved };
        kit::scroll(ui, "figures", |ui| kit::column(ui, 26.0, |ui| {
            if let Some(c) = &self.course { Self::course_list(ui, c) }
            if let Some(r) = training::recognition(tries) {
                let by = self.compared(ctx, tries, &r, kept);
                Self::past_bars(ui, &by.sessions, 120.0);
                // Of one try, there is nothing to compare.
                if r.count > 1 { kit::figures(ui, &Self::times(tries, &r), 2, 68.0) }
                if r.groups.len() > 1 { Self::groups_list(ui, 0.0, &r, &by.changes) }
            }
            if module.is_none() && Self::kind(ctx) == Kind::Daily {
                Self::day_list(ui, ctx);
                self.figures(ui, ctx);
            }
        }));
    }
}
