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
    pub(super) fn ended_rest(ctx: &Ctx) -> f32 { block::foot() + block::pad() + if Self::low(ctx) { 44.0 } else { 84.0 } + 26.0 + Self::ended_size(ctx) * 0.74 + 30.0 }

    /// What a training came to, in a figure: the mean of its times, what was found, or how much of it was done.
    fn sum_of(&self, ctx: &Ctx, tries: &[training::RecogTry], kept: bool) -> Sum {
        let judged = self.known + self.missed;
        if judged > 0 { return Sum { figure: self.known.to_string(), of: tf("{0} found of {1}", &[&"", &judged]).trim().to_string(), said: String::new() } }
        if let Some(r) = training::recognition(tries) { return Sum { figure: fmt_time(Some(r.mean)), of: t("Mean"), said: std::iter::once(qbix_core::i18n::plural(r.count, "{0} try", "{0} tries")).chain(Self::change(self.compared(ctx, tries, &r, kept).changes.iter().map(|x| x.1)).map(|c| c.0)).collect::<Vec<_>>().join(" · ") } }
        let n = if ctx.store.settings.module.as_ref().is_some_and(|m| m.minutes) { self.made } else { self.done as usize };
        Sum { figure: n.to_string(), of: unit(n, "{0} try", "{0} tries"), said: String::new() }
    }

    /// What the day's training came to: how many of its parts are done, the days in a row.
    fn sum_of_day(&self, ctx: &Ctx) -> Sum {
        let chosen = routine::chosen(&ctx.store);
        if chosen.is_empty() { return self.sum_of(ctx, &self.tries, true) }
        let (streak, _) = routine::streak(&ctx.store);
        let done = chosen.iter().filter(|m| routine::done(&ctx.store, m)).count();
        Sum { figure: format!("{done}/{}", chosen.len()), of: t("Today"), said: if streak > 0 { qbix_core::i18n::plural(streak as usize, "{0} day in a row", "{0} days in a row") } else { t("A new streak starts today") } }
    }

    /// The figures of tries, a column each: what to train now (pressed, it is left in `told`; none, nothing is advised), how
    /// they go beside the trainings before, their groups.
    fn parts_of<'a>(&'a self, ctx: &'a Ctx, tries: &'a [training::RecogTry], kept: bool, told: Option<&'a std::cell::Cell<Option<Msg>>>) -> Vec<Part<'a>> {
        let Some(r) = training::recognition(tries).map(std::rc::Rc::new) else { return vec![] };
        let by = self.compared(ctx, tries, &r, kept);
        let mut parts: Vec<Part> = vec![];
        if let Some((told, a)) = told.zip(self.advice(ctx, tries, &r, kept)) { parts.push(Box::new(move |ui, tall| self.advice_card(ui, ctx, tall, &a, told))) }
        {
            let (r, by) = (r.clone(), by.clone());
            parts.push(Box::new(move |ui, tall| Self::times_large(ui, tall, tries, &r, &by)));
        }
        if r.groups.len() > 1 { parts.push(Box::new(move |ui, tall| Self::groups_list(ui, tall, &r, &by.changes))) }
        parts
    }

    /// How a training goes beside those before it and, over it, its times.
    fn times_large(ui: &mut Ui, tall: f32, tries: &[training::RecogTry], r: &training::Recognition, by: &Compared) {
        let past = by.sessions.len() > 1;
        // The bars have half of the height, and their title.
        let high = (tall * 0.5 - LABEL).clamp(110.0, 320.0);
        let one = if past { (tall - high - LABEL - 28.0 - 8.0) / 2.0 } else { tall * 0.28 }.clamp(68.0, 124.0);
        kit::figures(ui, &Self::times(tries, r), 2, one);
        Self::past_bars(ui, &by.sessions, high);
    }

    /// The end of a module, or of a recognition: `kept` with those before.
    pub(super) fn module_end(&self, ui: &mut Ui, ctx: &Ctx, title: String, tries: &[training::RecogTry], kept: bool, buttons: Vec<(String, Look, Msg)>, out: &mut Vec<Msg>) {
        let told = std::cell::Cell::new(None);
        let parts = self.parts_of(ctx, tries, kept, Some(&told));
        // Without cases to tell apart, its tries themselves, as steps.
        let steps = if parts.len() == 1 { tries.iter().enumerate().map(|(i, x)| (i as i64, (!x.2).then_some(x.1 as f64))).collect() } else { vec![] };
        self.ended(ui, ctx, title, self.sum_of(ctx, tries, kept), buttons, out, parts, steps);
        out.extend(told.take());
    }

    /// The end of a training of several: its modules and what each came to, then the figures of the one just run.
    pub(super) fn course_end(&self, ui: &mut Ui, ctx: &Ctx, c: &Course, last: Option<&Module>, buttons: Vec<(String, Look, Msg)>, out: &mut Vec<Msg>) {
        let solved = self.solved(ctx);
        let kept = last.is_some_and(|m| m.kind == "recognition");
        let tries = if kept { &self.tries } else { &solved };
        // Not on its way through its modules: what comes next is known.
        let told = std::cell::Cell::new(None);
        let mut parts: Vec<Part> = vec![Box::new(|ui, _| Self::course_list(ui, c))];
        if last.is_some() { parts.extend(self.parts_of(ctx, tries, kept, c.next().is_none().then_some(&told))) }
        // What the module just run came to, else how far the training is.
        let done = c.told.iter().filter(|x| x.is_some()).count();
        let sum = match last {
            Some(m) => { let s = self.sum_of(ctx, tries, kept); Sum { said: [m.title(), s.said].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "), ..s } }
            None => Sum { figure: format!("{done}/{}", c.modules.len()), of: unit(c.modules.len(), "{0} module", "{0} modules"), said: String::new() },
        };
        self.ended(ui, ctx, c.training.name.clone(), sum, buttons, out, parts, vec![]);
        out.extend(told.take());
    }

    /// The end of a part of the daily training.
    pub(super) fn day_end(&self, ui: &mut Ui, ctx: &Ctx, title: String, buttons: Vec<(String, Look, Msg)>, out: &mut Vec<Msg>) {
        let told = std::cell::Cell::new(None);
        let mut parts = self.parts_of(ctx, &self.tries, true, Some(&told));
        parts.push(Box::new(|ui, _| {
            Self::day_list(ui, ctx);
            self.figures(ui, ctx);
        }));
        let avg = &routine::today(&ctx.store).avg;
        let steps = if self.tries.is_empty() { avg.iter().enumerate().map(|(i, &(ms, p))| (i as i64, qbix_core::time::effective(ms, p))).collect() } else { vec![] };
        self.ended(ui, ctx, title, self.sum_of_day(ctx), buttons, out, parts, steps);
        out.extend(told.take());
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
