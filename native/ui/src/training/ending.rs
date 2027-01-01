//! The end of a training on a desktop's window: what it came to in large, on the page's colour, where the time was; over it,
//! side by side, its figures, its groups, the cases to improve, or its tries as steps on the colour's edge. A phone has them
//! one under the other (`Page::ending`).
use super::wide::{Sum, unit};
use super::*;

/// One of the columns of an end, told how tall it may be to be seen whole: 0 where it is one above another.
pub(super) type Part<'a> = Box<dyn FnOnce(&mut Ui, f32) + 'a>;

/// The room between two columns, and the least one is wide.
const GAP: f32 = 48.0;
const LEAST: f32 = 340.0;

impl Page {
    /// How large what it came to is written, and how high the colour stands for it: as under a try, whose place it takes.
    fn ended_size(ctx: &Ctx) -> f32 { if Self::low(ctx) { 64.0 } else { (ctx.height * 0.19).clamp(110.0, 190.0) } }
    pub(super) fn ended_rest(ctx: &Ctx) -> f32 { 24.0 + ctx.foot + if Self::low(ctx) { 44.0 } else { 96.0 } + 26.0 + Self::ended_size(ctx) * 0.74 + 30.0 }

    /// What a training came to, in a figure: the mean of its times, what was found, or how much of it was done.
    fn sum_of(&self, ctx: &Ctx, tries: &[training::RecogTry]) -> Sum {
        let judged = self.known + self.missed;
        if judged > 0 { return Sum { figure: self.known.to_string(), of: tf("{0} found of {1}", &[&"", &judged]).trim().to_string(), said: String::new() } }
        if let Some(r) = training::recognition(tries) { return Sum { figure: fmt_time(Some(r.mean)), of: t("Mean"), said: format!("{} · {}", qbix_core::i18n::plural(r.count, "{0} try", "{0} tries"), tf("best {0}", &[&fmt_time(Some(r.best))])) } }
        let n = if ctx.store.settings.module.as_ref().is_some_and(|m| m.minutes) { self.made } else { self.done as usize };
        Sum { figure: n.to_string(), of: unit(n, "{0} try", "{0} tries"), said: String::new() }
    }

    /// What the day's training came to: how many of its parts are done, the days in a row.
    fn sum_of_day(&self, ctx: &Ctx) -> Sum {
        let chosen = routine::chosen(&ctx.store);
        if chosen.is_empty() { return self.sum_of(ctx, &self.tries) }
        let (streak, _) = routine::streak(&ctx.store);
        let done = chosen.iter().filter(|m| routine::done(&ctx.store, m)).count();
        Sum { figure: format!("{done}/{}", chosen.len()), of: t("Today"), said: if streak > 0 { qbix_core::i18n::plural(streak as usize, "{0} day in a row", "{0} days in a row") } else { t("A new streak starts today") } }
    }

    /// The figures of tries, a column each: their times and how they go over the sessions, their groups, the cases to improve.
    /// Their mean and how many they are go without saying where the colour says them (`said`).
    fn parts_of<'a>(&'a self, ctx: &'a Ctx, tries: &'a [training::RecogTry], kept: bool, said: bool) -> Vec<Part<'a>> {
        let Some(r) = training::recognition(tries).map(std::rc::Rc::new) else { return vec![] };
        let by = self.compared(ctx, tries, &r, kept);
        let mut parts: Vec<Part> = vec![];
        {
            let (r, by) = (r.clone(), by.clone());
            parts.push(Box::new(move |ui, tall| Self::times_large(ui, tall, tries, &r, &by, kept, said)));
        }
        if !r.groups.is_empty() {
            let (r, by) = (r.clone(), by.clone());
            parts.push(Box::new(move |ui, tall| Self::groups_list(ui, tall, &r, &by.changes)));
        }
        if !r.slow.is_empty() { parts.push(Box::new(move |ui, tall| Self::slow_large(ui, tall, &r, &by.changes))) }
        parts
    }

    /// The times of some tries, large, and under them, in what is left of `tall`, how the sessions go or, at a first one,
    /// how its times spread.
    fn times_large(ui: &mut Ui, tall: f32, tries: &[training::RecogTry], r: &training::Recognition, by: &Compared, kept: bool, said: bool) {
        let mut list = Self::times(r, kept);
        if said { list.drain(..2); }
        let across = if said { 2 } else { 3 };
        let lines = list.len().div_ceil(across) as f32;
        let one = ((tall * 0.4 + 8.0) / lines - 8.0).clamp(68.0, 124.0);
        kit::figures(ui, &list, across, one);
        // Under them, a gap of the column's and the chart's title.
        let high = (tall - lines * (one + 8.0) + 8.0 - 28.0 - LABEL).clamp(96.0, 480.0);
        if by.sessions.len() > 1 || !by.changes.is_empty() { return Self::recog_curve(ui, &by.sessions, &by.changes, high) }
        if tries.len() < 8 { return }
        let spread = crate::charts::Spread::of(&tries.iter().map(|x| Some(x.1 as f64)).collect::<Vec<_>>());
        kit::sec(ui, t("Distribution"), None, |ui| crate::charts::spread(ui, &spread, high, |n| qbix_core::i18n::plural(n, "{0} try", "{0} tries")));
    }

    /// The cases slower than the mean, the slowest first, each a tile: its picture, as large as `tall` lets them all be, its
    /// name, its time.
    fn slow_large(ui: &mut Ui, tall: f32, r: &training::Recognition, changes: &[(&str, f64)]) {
        const CLOSE: f32 = 10.0;
        let slow = &r.slow[..r.slow.len().min(8)];
        kit::sec(ui, t("Cases to improve"), None, |ui| {
            let cols = if ui.available_width() >= 400.0 { 2 } else { 1 };
            let lines = slow.len().div_ceil(cols) as f32;
            let h = ((tall - LABEL + CLOSE) / lines - CLOSE).floor().clamp(92.0, 176.0);
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), lines * (h + CLOSE) - CLOSE), egui::Sense::hover());
            let w = (rect.width() - CLOSE * (cols - 1) as f32) / cols as f32;
            let pad = 14.0 + h * 0.04;
            let picture = (h - 2.0 * pad).min(w * 0.42);
            let room = w - picture - 3.0 * pad;
            // All as large as the longest time lets them.
            let size = slow.iter().map(|k| (h * 0.2).clamp(20.0, 32.0) * (room / crate::press::width(ui, &fmt_time(Some(k.1)), (h * 0.2).clamp(20.0, 32.0), 600)).min(1.0)).fold(f32::INFINITY, f32::min);
            for (i, &(c, mean, n)) in slow.iter().enumerate() {
                let at = Rect::from_min_size(rect.min + vec2((i % cols) as f32 * (w + CLOSE), (i / cols) as f32 * (h + CLOSE)), vec2(w, h));
                if !ui.is_rect_visible(at) { continue }
                crate::shape::pebble(ui.painter(), at, sunken());
                diagram::draw_case(ui, Rect::from_center_size(pos2(at.left() + pad + picture / 2.0, at.center().y), vec2(picture, picture)), c);
                let line = |s: String, size, weight, colour| crate::press::galley1(ui, s, size, weight, colour, room);
                let last = match Self::gain(changes.iter().filter(|x| x.0 == c.id).map(|x| x.1)) {
                    Some((by, colour)) => line(by, 14.0, 600, colour()),
                    None => line(qbix_core::i18n::plural(n, "{0} try", "{0} tries"), 14.0, 500, ink3()),
                };
                let words = [line(c.said(), 16.0, 600, ink2()), line(fmt_time(Some(mean)), size, 600, ink()), last];
                let mut y = at.center().y - words.iter().map(|g| g.size().y).sum::<f32>() / 2.0;
                for g in words {
                    let next = y + g.size().y;
                    ui.painter().galley(pos2(at.left() + 2.0 * pad + picture, y), g, egui::Color32::WHITE);
                    y = next;
                }
            }
        });
    }

    /// The end of a module, or of a recognition: `kept` with those before.
    pub(super) fn module_end(&self, ui: &mut Ui, ctx: &Ctx, title: String, tries: &[training::RecogTry], kept: bool, buttons: Vec<(String, Look, Msg)>, out: &mut Vec<Msg>) {
        let parts = self.parts_of(ctx, tries, kept, self.known + self.missed == 0);
        // Without cases to tell apart, its tries themselves, as steps.
        let steps = if parts.len() == 1 { tries.iter().enumerate().map(|(i, x)| (i as i64, (!x.2).then_some(x.1 as f64))).collect() } else { vec![] };
        self.ended(ui, ctx, title, self.sum_of(ctx, tries), buttons, out, parts, steps);
    }

    /// The end of a training of several: its modules and what each came to, then the figures of the one just run.
    pub(super) fn course_end(&self, ui: &mut Ui, ctx: &Ctx, c: &Course, last: Option<&Module>, buttons: Vec<(String, Look, Msg)>, out: &mut Vec<Msg>) {
        let solved = self.solved(ctx);
        let kept = last.is_some_and(|m| m.kind == "recognition");
        let tries = if kept { &self.tries } else { &solved };
        let mut parts: Vec<Part> = vec![Box::new(|ui, _| Self::course_list(ui, c))];
        if last.is_some() { parts.extend(self.parts_of(ctx, tries, kept, self.known + self.missed == 0)) }
        // What the module just run came to, else how far the training is.
        let done = c.told.iter().filter(|x| x.is_some()).count();
        let sum = match last {
            Some(m) => { let s = self.sum_of(ctx, tries); Sum { said: [m.title(), s.said].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "), ..s } }
            None => Sum { figure: format!("{done}/{}", c.modules.len()), of: unit(c.modules.len(), "{0} module", "{0} modules"), said: String::new() },
        };
        self.ended(ui, ctx, c.training.name.clone(), sum, buttons, out, parts, vec![]);
    }

    /// The end of a part of the daily training.
    pub(super) fn day_end(&self, ui: &mut Ui, ctx: &Ctx, title: String, buttons: Vec<(String, Look, Msg)>, out: &mut Vec<Msg>) {
        let mut parts = self.parts_of(ctx, &self.tries, true, false);
        parts.push(Box::new(|ui, _| {
            Self::day_list(ui, ctx);
            self.figures(ui, ctx);
        }));
        let avg = &routine::today(&ctx.store).avg;
        let steps = if self.tries.is_empty() { avg.iter().enumerate().map(|(i, &(ms, p))| (i as i64, qbix_core::time::effective(ms, p))).collect() } else { vec![] };
        self.ended(ui, ctx, title, self.sum_of_day(ctx), buttons, out, parts, steps);
    }

    /// An end laid out: its title, its `parts` side by side under it, `steps` standing on the colour, there the `sum` and
    /// what to press, in the place it has under a try.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ended(&self, ui: &mut Ui, ctx: &Ctx, title: String, sum: Sum, buttons: Vec<(String, Look, Msg)>, out: &mut Vec<Msg>, parts: Vec<Part>, steps: Vec<(i64, Option<f64>)>) {
        let room = kit::rest(ui);
        let window = ui.ctx().viewport_rect();
        let edge = window.bottom() - Self::ended_rest(ctx);
        let name = crate::press::galley1(ui, title, 28.0, 600, ink(), room.width());
        ui.painter().galley(pos2(room.left(), window.top() + 46.0 - name.size().y / 2.0), name, egui::Color32::WHITE);
        let mut over = Rect::from_min_max(pos2(room.left(), window.top() + 92.0), pos2(room.right(), edge - 28.0));
        if !steps.is_empty() {
            let tall = (over.height() * 0.46).clamp(96.0, 300.0);
            self.evolution(ui, Rect::from_min_max(pos2(window.left(), edge - tall), pos2(window.right(), edge)), &steps, false, false, 1.0);
            over.max.y -= tall;
        }
        // As many columns as there is room for: the last one has what is left, and scrolls.
        let cols = parts.len().clamp(1, (((over.width() + GAP) / (LEAST + GAP)) as usize).max(1));
        let w = ((over.width() - GAP * (cols - 1) as f32) / cols as f32).min(820.0);
        let mut parts = parts.into_iter();
        for i in 0..cols {
            let at = Rect::from_min_size(pos2(over.left() + (w + GAP) * i as f32, over.top()), vec2(w, over.height()));
            let here: Vec<Part> = if i + 1 == cols { parts.by_ref().collect() } else { parts.by_ref().take(1).collect() };
            // One alone has the column's height to itself.
            let tall = if here.len() == 1 { at.height() } else { 0.0 };
            kit::place(ui, at, Align::Min, |ui| kit::scroll(ui, ["end-0", "end-1", "end-2", "end-3"][i.min(3)], |ui| {
                egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), ..Margin::ZERO }).show(ui, |ui| kit::column(ui, 28.0, |ui| for part in here { part(ui, tall) }));
            }));
        }
        let size = Self::ended_size(ctx);
        let y = edge + 26.0 + size * 0.37;
        lying(ui, |ui| {
            // A long time in smaller digits, in the same room.
            let size = size.min(100.0 * room.width() * 0.6 / kit::digits_width(ui, &sum.figure, 100.0, false).max(1.0));
            kit::digits_on(ui, pos2(room.left(), y), &sum.figure, size, ink());
            let x = room.left() + kit::digits_width(ui, &sum.figure, size, false) + 28.0;
            let foot = y + size * 0.37 + 5.0;
            let of = crate::press::galley1(ui, sum.of, 28.0, 600, ink(), room.right() - x);
            let said = crate::press::galley1(ui, sum.said, 17.0, 500, ink3(), room.right() - x);
            let under = if said.size().x > 0.0 { said.size().y } else { 0.0 };
            ui.painter().galley(pos2(x, foot - under - of.size().y), of, egui::Color32::WHITE);
            ui.painter().galley(pos2(x, foot - under), said, egui::Color32::WHITE);
            kit::place(ui, Rect::from_min_max(pos2(room.left(), room.bottom() - 50.0), room.max), Align::Min, |ui| ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (name, look, m) in buttons {
                    let wide = crate::press::galley(ui, name.clone(), 16.0, 600, ink(), f32::INFINITY).size().x + 48.0;
                    if kit::button(look, None, name, false).width(W::Fixed(wide.max(230.0))).height(50.0).show(ui).clicked() { out.push(m) }
                }
            }));
        });
    }
}
