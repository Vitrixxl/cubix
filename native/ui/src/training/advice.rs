//! The end of a training says what to do now: what stands out of it is made a training of its own, started by a press, with
//! what else it could be beside it. And how it went: its mean against those of the trainings before, each under its day.
use super::evolution::{Stood, shades, stand};
use super::*;
use std::cell::Cell;

/// The most cases it is about, and how many times each comes.
const MOST: usize = 6;
const ROUNDS: u32 = 3;
/// What is written under a case's picture: its name, its time.
const WORDS: f32 = 42.0;

/// What to train after a training: what it is, why, the cases, how much of it, and what runs it; then what else.
pub(super) struct Advice {
    title: String,
    why: String,
    cases: Vec<training::Weak>,
    about: String,
    pub(super) module: Module,
    more: Vec<(String, String, Module)>,
}

impl Page {
    /// A training of these cases, each `ROUNDS` times, with the settings of the one just done.
    fn advised(ctx: &Ctx, name: String, kind: &str, cases: Vec<String>) -> Module {
        let settings = &ctx.store.settings;
        let mut prefs = match &settings.module { Some(m) => m.prefs.clone(), None => settings.prefs.iter().filter(|(k, _)| modules::owns(k)).map(|(k, v)| (k.clone(), v.clone())).collect() };
        // All of them, each once before one comes again.
        for (key, value) in [("training.pick", "all"), ("training.order", "slowest"), ("training.recog-order", "slowest")] { prefs.insert(key.into(), value.into()); }
        Module { name, kind: kind.into(), puzzle: Self::puzzle(ctx), from: "picked".into(), goal: cases.len() as u32 * ROUNDS, cases, prefs, ..Module::default() }
    }

    /// What the tries just made advise: none of those without cases.
    pub(super) fn advice(&self, ctx: &Ctx, tries: &[training::RecogTry], r: &training::Recognition, kept: bool) -> Option<Advice> {
        let kind = if kept { "recognition" } else { "cases" };
        let time = |ms: f64| fmt_time(Some(ms));
        let (cases, others) = training::weak(tries, MOST);
        let ids = |list: &[training::Weak]| list.iter().map(|w| w.case.id.clone()).collect::<Vec<_>>();
        let about = |m: &Module, each: f64| tf("{0} tries, about {1} min", &[&m.goal, &((m.goal as f64 * (each + 1500.0) / 60_000.0).ceil().max(1.0) as u32)]);
        let mut more = vec![];
        // The group that takes the longest, whole.
        if let Some(g) = r.groups.last().filter(|g| r.groups.len() > 1 && g.2 > r.mean * 1.15) {
            let of: Vec<String> = catalog().cases_of_set(g.0).filter(|c| c.group == g.1 && (!Self::only_learned(ctx) || ctx.store.is_learned(&c.id))).map(|c| c.id.clone()).collect();
            let name = Self::group_name(r, g);
            if of.len() > 1 { more.push((tf("Group: {0}", &[&name]), format!("{} · {}", qbix_core::i18n::plural(of.len(), "{0} case", "{0} cases"), time(g.2)), Self::advised(ctx, name, kind, of))) }
        }
        if cases.is_empty() {
            // All alike: a little faster than they go now.
            let mut all: Vec<String> = vec![];
            for x in tries { if !all.contains(&x.0) && catalog().case(&x.0).is_some() { all.push(x.0.clone()) } }
            if !kept || all.len() < 3 { return None }
            let seconds = (r.mean / 1000.0).floor().clamp(1.0, 20.0) as u32;
            let mut module = Self::advised(ctx, t("Against the clock"), kind, all);
            module.goal = module.goal.min(30);
            module.prefs.insert("training.seconds".into(), seconds.to_string());
            return Some(Advice { title: t("Against the clock"), why: tf("Your times are close to each other: {0} s a case, then the next one.", &[&seconds]), cases, about: about(&module, seconds as f64 * 1000.0), module, more });
        }
        let title = qbix_core::i18n::plural(cases.len(), "Your slowest case", "Your {0} slowest cases");
        let mean = cases.iter().map(|w| w.ms).sum::<f64>() / cases.len() as f64;
        let missed = cases.iter().filter(|w| w.missed).count();
        let why = if missed == cases.len() { t("Missed in this training") } else if others > 0.0 && mean > others { tf("{0} on average, against {1} for the others", &[&time(mean), &time(others)]) } else { tf("{0} on average", &[&time(mean)]) };
        // The same ones, the other way.
        let (other, name) = if kept { ("cases", t("Solve against the time")) } else { ("recognition", t("Recognise only")) };
        more.push((name, qbix_core::i18n::plural(cases.len(), "{0} case", "{0} cases"), Self::advised(ctx, title.clone(), other, ids(&cases))));
        let module = Self::advised(ctx, title.clone(), kind, ids(&cases));
        Some(Advice { about: about(&module, mean), title, why, cases, module, more })
    }

    /// What is advised, in a card: why, the cases drawn with their times, what starts it; under it, what else could be. The
    /// cases are as large as `tall` lets all of it be seen (0: as they come).
    pub(super) fn advice_card(&self, ui: &mut Ui, ctx: &Ctx, tall: f32, a: &Advice, told: &Cell<Option<Msg>>) {
        // What is not the pictures: the title, the card's sides, what is said, what starts it, then the rest under it.
        let (lines, rest) = (a.cases.len().div_ceil(3).max(1) as f32, a.more.len() as f32 * 48.0);
        let fits = |rest: f32| (tall - LABEL - 48.0 - 54.0 - 52.0 - 32.0 - rest) / lines - WORDS - 8.0;
        let picture = if tall <= 0.0 { 88.0 } else if fits(rest) >= 52.0 { fits(rest) } else { fits(0.0) }.clamp(44.0, 104.0);
        // Where two lines of them have no room, one.
        let one = if tall <= 0.0 { ctx.height < 700.0 } else { lines > 1.0 && fits(0.0) < 56.0 };
        kit::sec(ui, t("Recommended training"), None, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            egui::Frame::new().fill(sunken().into()).corner_radius(kit::CARD).inner_margin(Margin::same(if kit::phone() { 18 } else { 24 })).show(ui, |ui| kit::column(ui, 16.0, |ui| {
                kit::column(ui, 4.0, |ui| {
                    tx(ui, a.title.clone(), 20.0, 600, ink());
                    tx(ui, a.why.clone(), 14.0, 400, ink2());
                });
                if !a.cases.is_empty() { Self::weak_tiles(ui, &a.cases, if one { 6 } else { 3 }, picture) }
                let start = vec![Bit::Text(t(match a.cases.len() { 0 => "Start", 1 => "Train it", _ => "Train them" }), 16.0, 600, on_acc()), Bit::Fill, Bit::Text(a.about.clone(), 13.0, 500, acc_mute())];
                if press(Look::Primary, start).width(W::Fill).height(52.0).padding(20.0, 0.0).id("advised").show(ui).clicked() { told.set(Some(Msg::Advised(Box::new(a.module.clone())))) }
            }));
            for (name, about, m) in &a.more { if kit::pick(ui, name.clone(), about.clone()) { told.set(Some(Msg::Advised(Box::new(m.clone())))) } }
        });
    }

    /// Cases side by side, `most` to a line: each drawn, `picture` large at most, its name, its time.
    fn weak_tiles(ui: &mut Ui, cases: &[training::Weak], most: usize, picture: f32) {
        const GAP: f32 = 8.0;
        let cols = cases.len().clamp(1, most);
        let w = ((ui.available_width() - GAP * (most - 1) as f32) / most as f32).floor();
        let picture = picture.min(w - if most > 3 { 2.0 } else { 16.0 });
        // Narrow ones are written smaller.
        let (name, size) = if most > 3 { (11.0, 13.0) } else { (13.0, 15.0) };
        let h = picture + WORDS;
        let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), cases.len().div_ceil(cols) as f32 * (h + GAP) - GAP), egui::Sense::hover());
        for (i, x) in cases.iter().enumerate() {
            let at = Rect::from_min_size(room.min + vec2((i % cols) as f32 * (w + GAP), (i / cols) as f32 * (h + GAP)), vec2(w, h));
            if !ui.is_rect_visible(at) { continue }
            diagram::draw_case(ui, Rect::from_min_size(pos2(at.center().x - picture / 2.0, at.top()), vec2(picture, picture)), x.case);
            crate::press::label_at(ui.painter(), pos2(at.center().x, at.bottom() - 36.0), egui::Align2::CENTER_TOP, x.case.said(), name, 500, ink3());
            let (time, colour) = if x.missed { (t("Missed"), bad()) } else { (fmt_time(Some(x.ms)), ink()) };
            crate::press::label_at(ui.painter(), pos2(at.center().x, at.bottom()), egui::Align2::CENTER_BOTTOM, time, size, 600, colour);
        }
    }

    /// The mean in large, what it is of, and how it goes against before.
    pub(super) fn mean_line(ui: &mut Ui, r: &training::Recognition, changes: &[(&str, f64)], kept: bool) {
        let large = if ui.available_width() < 340.0 { 58.0 } else { 76.0 };
        let (at, _) = ui.allocate_exact_size(vec2(ui.available_width(), large * 0.74 + 6.0), egui::Sense::hover());
        let figure = fmt_time(Some(r.mean));
        kit::digits_on(ui, pos2(at.left(), at.center().y), &figure, large, ink());
        let (x, foot) = (at.left() + kit::digits_width(ui, &figure, large, false) + 16.0, at.bottom() - 3.0);
        let of = if kept { qbix_core::i18n::plural(r.count, "mean of {0} case", "mean of {0} cases") } else { qbix_core::i18n::plural(r.count, "mean of {0} try", "mean of {0} tries") };
        let change = Self::change(changes.iter().map(|x| x.1));
        let room = at.right() - x;
        let line = |s: String, size, weight, colour, y: f32| { let g = crate::press::galley1(ui, s, size, weight, colour, room); let y = y - g.size().y; ui.painter().galley(pos2(x, y), g, egui::Color32::WHITE); y };
        let y = match change { Some((text, better)) => line(text, 13.5, 600, if better { ok() } else { bad() }, foot), None => foot };
        line(of, 15.0, 500, ink2(), y - 1.0);
    }

    /// The mean of each of the last trainings, a bar each, its day under its time and this one in full: the lower the faster.
    pub(super) fn past_bars(ui: &mut Ui, sessions: &[(i64, f64)], tall: f32) {
        if sessions.len() < 2 { return }
        let today = qbix_core::date::today();
        let last: Vec<Stood> = sessions.iter().enumerate().map(|(i, &(at, mean))| Stood {
            value: Some(mean),
            time: fmt_time(Some(mean)),
            by: Some(if i + 1 == sessions.len() { t("Now") } else if qbix_core::date::day(at) == today { qbix_core::date::time(at) } else { qbix_core::date::short(at).split(' ').take(2).collect::<Vec<_>>().join(" ") }),
        }).collect();
        let both = ui.available_width() >= 350.0;
        let mut aside = |ui: &mut Ui| if both { kit::aside(ui, t("lower is faster")) };
        kit::sec(ui, t("Mean of each training"), Some(&mut aside), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), tall), egui::Sense::hover());
            // As many as there is room for, from the left.
            let n = last.len().min(((rect.width() + 8.0) / 62.0) as usize).max(1);
            let wide = (rect.width() + 8.0).min(n as f32 * 104.0);
            let r = Rect::from_min_size(rect.min - vec2(8.0, 0.0), vec2(wide, tall));
            stand(ui.painter(), r, n, r.bottom(), &last[last.len() - n..], |age, k| shades(false, age, k), 1.0, 1.0);
        });
    }
}
