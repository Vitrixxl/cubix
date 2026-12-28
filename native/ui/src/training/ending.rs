//! The end of a training, on the board its tries were on: on the panel what it came to, where the time was, with its figures
//! and what follows; the rest of it on the ground, beside the panel, or over it where the window stands up.
use super::*;
use super::tries::said;
use crate::board::{self, VERDICT};

/// What a training came to: large, where the time was, and what that is.
struct Sum {
    figure: String,
    said: String,
}

/// What it says besides: its figures, then all there is to tell of it, on the ground.
struct End<'a> {
    sum: Sum,
    numbers: Vec<(String, String)>,
    then: (String, Msg),
    tells: Box<dyn FnOnce(&mut Ui) + 'a>,
}

impl Page {
    /// Its name at the top of its end, by what leaves it.
    pub(super) fn ended_as(&self, ctx: &Ctx) -> String {
        if let Some(c) = &self.course { return c.training.name.clone() }
        if let Some(m) = &ctx.store.settings.module { return m.title() }
        if Self::kind(ctx) == Kind::Recognition { return t("Recognition") }
        if routine::next(&ctx.store).is_none() && !routine::chosen(&ctx.store).is_empty() { t("Done for today") } else { t("Training") }
    }

    /// What some tries came to, or what was found of the states planned, or how many there were; and their figures.
    fn sum_of(&self, ctx: &Ctx, tries: &[training::RecogTry]) -> (Sum, Vec<(String, String)>) {
        let judged = self.known + self.missed;
        let mean_of = |list: &[(u64, bool)]| { let v: Vec<Option<f64>> = list.iter().map(|x| Some(x.0 as f64)).collect(); vec![(t("Mean"), qbix_core::time::mean(&v)), (t("Best"), qbix_core::time::best(&v))] };
        if judged > 0 { return (Sum { figure: format!("{}/{judged}", self.known), said: t("Found") }, said(mean_of(&self.counts))) }
        if let Some(r) = training::recognition(tries) {
            let last = if r.out > 0 { (t("Time ran out"), r.out.to_string()) } else { (t("Worst"), fmt_time(Some(r.worst))) };
            let numbers = vec![(t("Tries"), r.count.to_string()), (t("Best"), fmt_time(Some(r.best))), (t("Median"), fmt_time(Some(r.median))), last];
            return (Sum { figure: fmt_time(Some(r.mean)), said: t("Mean") }, numbers);
        }
        let n = if ctx.store.settings.module.as_ref().is_some_and(|m| m.minutes) { self.made } else { self.done as usize };
        (Sum { figure: n.to_string(), said: qbix_core::i18n::plural(n, "{0} try", "{0} tries").replacen(&n.to_string(), "", 1).trim().to_string() }, said(if self.counts.is_empty() { vec![] } else { mean_of(&self.counts) }))
    }

    /// What tries tell on the ground: how the sessions go, their groups, the cases to improve.
    fn tells_of(&self, ui: &mut Ui, ctx: &Ctx, tries: &[training::RecogTry], kept: bool) {
        let Some(r) = training::recognition(tries) else { return Self::each_try(ui, &self.counts) };
        let by = self.compared(ctx, tries, &r, kept);
        Self::recog_curve(ui, &by.sessions, &by.changes, if ctx.phone { 120.0 } else { 150.0 });
        if by.sessions.len() < 2 && tries.len() >= 8 {
            let spread = crate::charts::Spread::of(&tries.iter().map(|x| Some(x.1 as f64)).collect::<Vec<_>>());
            kit::sec(ui, t("Distribution"), None, |ui| crate::charts::spread(ui, &spread, 150.0, |n| qbix_core::i18n::plural(n, "{0} try", "{0} tries")));
        }
        // The two side by side where each has the room it takes.
        if ui.available_width() >= 760.0 && !r.groups.is_empty() && !r.slow.is_empty() {
            let (room, w) = (ui.available_rect_before_wrap(), (ui.available_width() - 40.0) / 2.0);
            let at = |i: f32| Rect::from_min_size(room.min + vec2((w + 40.0) * i, 0.0), vec2(w, f32::INFINITY));
            let a = kit::place(ui, at(0.0), Align::Min, |ui| Self::groups_list(ui, &r, &by.changes)).1;
            let b = kit::place(ui, at(1.0), Align::Min, |ui| Self::slow_list(ui, &r, &by.changes)).1;
            ui.advance_cursor_after_rect(Rect::from_min_size(room.min, vec2(room.width(), a.y.max(b.y))));
        } else {
            if !r.groups.is_empty() { Self::groups_list(ui, &r, &by.changes) }
            if !r.slow.is_empty() { Self::slow_list(ui, &r, &by.changes) }
        }
        if !kept { Self::each_try(ui, &tries.iter().map(|x| (x.1, x.2)).collect::<Vec<_>>()) }
    }

    /// Each of some tries in its order, the best with the page's colour whole, one missed without any.
    fn each_try(ui: &mut Ui, tries: &[(u64, bool)]) {
        if tries.is_empty() { return }
        let best = tries.iter().filter(|x| !x.1).map(|x| x.0).min();
        kit::sec(ui, t("Tries"), None, |ui| kit::grid(ui, tries.len(), 92.0, block::gap(), |i, ui| {
            let (ms, missed) = tries[i];
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), egui::Sense::hover());
            let shade = if Some(ms) == best { 1.0 } else { SHADES[1] };
            crate::shape::pebble(ui.painter(), rect, if missed { sunken() } else { shade_of(shade) });
            crate::press::label_at(ui.painter(), rect.center(), egui::Align2::CENTER_CENTER, fmt_solve(ms, Penalty::None), 17.0, 600, if missed { ink3() } else { on_shade(shade) });
        }));
    }

    /// The end shown: of a training of several, of a module, of a recognition, or of a part of the day.
    pub(super) fn recap_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let short = |n: String| if ctx.phone && n.chars().count() > 10 { t("Next") } else { tf("Next: {0}", &[&n]) };
        let module = ctx.store.settings.module.as_ref();
        let solved = self.solved(ctx);
        let kept = module.is_none_or(|m| m.kind == "recognition");
        let tries = if kept { &self.tries } else { &solved };
        let (mut sum, mut numbers) = self.sum_of(ctx, tries);
        if let Some(c) = &self.course {
            // The module just left, but when nothing was done of it: then how far the training is.
            let last = module.filter(|_| c.told.get(c.at).is_some_and(Option::is_some));
            if last.is_none() { (sum, numbers) = (Sum { figure: format!("{}/{}", c.told.iter().filter(|x| x.is_some()).count(), c.modules.len()), said: t("Modules") }, vec![]) }
            let then = match c.next() { Some(m) => (short(m.title()), Msg::Onward), None => (t("Start again"), Msg::Run(c.training.id.clone())) };
            return self.ended(ui, ctx, End { sum, numbers, then, tells: Box::new(|ui| {
                Self::course_list(ui, c);
                if last.is_some() { self.tells_of(ui, ctx, tries, kept) }
            }) }, out);
        }
        // What follows in the daily training, or the same again.
        let daily = Self::kind(ctx) == Kind::Daily || module.is_some() && ctx.store.settings.prefs.get("training.kind").is_none_or(|k| k == "daily");
        let then = match routine::next(&ctx.store).filter(|_| daily) {
            Some(m) => (short(routine::name(&ctx.store, &m)), Msg::Start(Some(m))),
            None if daily => (t("Done"), Msg::Stop),
            None => (t("Start again"), Msg::Begin),
        };
        if module.is_some() || Self::kind(ctx) == Kind::Recognition { return self.ended(ui, ctx, End { sum, numbers, then, tells: Box::new(|ui| self.tells_of(ui, ctx, tries, kept)) }, out) }
        // Of the day: how many of its parts are done, the days in a row, its average beside those before.
        let (store, chosen) = (&ctx.store, routine::chosen(&ctx.store));
        let (streak, _) = routine::streak(store);
        let done = chosen.iter().filter(|m| routine::done(store, m)).count();
        let sum = Sum { figure: format!("{done}/{}", chosen.len()), said: if streak > 0 { qbix_core::i18n::plural(streak as usize, "{0} day in a row", "{0} days in a row") } else { t("Today") } };
        let [yesterday, week, month] = routine::evolution(store);
        let average = chosen.iter().any(|m| m == "avg") || !routine::today(store).avg.is_empty();
        let mut numbers = if average { said(vec![(format!("Ao{}", routine::avg_n(store)), routine::today(store).average()), (t("Yesterday"), yesterday), (t("Last 7 days"), week), (t("Last 30 days"), month)]) } else { vec![] };
        // The days before have long names, more than a low window has room for.
        if board::low(ctx) { numbers.truncate(2) }
        self.ended(ui, ctx, End { sum, numbers, then, tells: Box::new(|ui| {
            Self::day_list(ui, ctx);
            self.tells_of(ui, ctx, &self.tries, true);
        }) }, out);
    }

    /// An end laid out as a try is.
    fn ended(&self, ui: &mut Ui, ctx: &Ctx, end: End, out: &mut Vec<Msg>) {
        let (l, pad, room) = (self.board(ctx), block::pad(ctx.height < 480.0), kit::rest(ui));
        self.fit(ctx, room, &l);
        let edge = room.bottom() - l.high;
        let verdict = Rect::from_min_size(pos2(room.left(), room.bottom() - VERDICT), vec2(l.wide, VERDICT));
        let numbers = end.numbers;
        // On the ground: beside the panel down to its foot, or over it and its first figures.
        let few: Vec<_> = numbers.iter().take(3).cloned().collect();
        let figures = Rect::from_min_max(pos2(room.left(), edge - 20.0 - l.figures), pos2(room.right(), edge - 20.0));
        let place = if l.lies { Rect::from_min_max(pos2(room.left() + l.wide + 2.0 * pad.x + block::gap(), edge + 4.0), pos2(room.right(), room.bottom() + pad.y)) } else { Rect::from_min_max(pos2(room.left(), room.top() + 8.0), pos2(room.right(), if few.is_empty() { edge - 16.0 } else { figures.top() - 16.0 })) };
        kit::place(ui, place, Align::Min, |ui| {
            // Down to the panel's foot, past the page's own room.
            ui.set_clip_rect(ui.ctx().viewport_rect());
            let foot = kit::scroll(ui, "ending", |ui| egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), bottom: 8, ..Margin::ZERO }).show(ui, |ui| kit::column(ui, 28.0, end.tells)).response.rect.bottom());
            crate::shape::dim(ui.painter(), place, foot, ground());
        });
        if !l.lies && !few.is_empty() { board::figures(ui, figures, &few, 3, true) }
        l.time(ui, room, edge, verdict, &end.sum.figure, (0.0, 0.0, 1.0), true, ink);
        l.say(ui, room, verdict, verdict, end.sum.said, 0.0, l.wide - 250.0, None, ink2);
        on_block_if(true, || {
            if l.lies && !numbers.is_empty() { let (rect, per) = l.averages(verdict, edge); board::figures(ui, rect, &numbers, per, true) }
            let (name, m) = end.then;
            let w = (crate::press::width(ui, &name, 15.0, 600) + 44.0).clamp(132.0, l.wide - if l.lies { 120.0 } else { 90.0 });
            let at = if l.lies { Rect::from_min_size(verdict.min, vec2(w, VERDICT)) } else { Rect::from_min_max(pos2(verdict.right() - w, verdict.top()), verdict.max) };
            if press(Look::Primary, vec![Bit::Text(name, 15.0, 600, on_acc())]).padding(0.0, 0.0).id("ended-then").show_at(ui, at).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { out.push(m) }
        });
    }
}
