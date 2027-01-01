//! What was missed in a training, made up for once it is over: each algorithm done some times, then every one of those
//! cases once, as the training asked for them. What the training came to is found again after it.
use super::wide::{Sum, dial, unit};
use super::*;
use std::cell::Cell;

/// How many times each algorithm is done, as long as no other number is chosen.
const TIMES: u32 = 5;
const MOST: u32 = 20;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Stage {
    /// Offered, at the training's end.
    Asked,
    /// Its algorithms: the case it is at, and how many times that one was done.
    Algs(usize, u32),
    /// Its cases, once each.
    Cases,
}

pub(super) struct CatchUp {
    stage: Stage,
    /// The cases missed, as they came.
    cases: Vec<String>,
    /// What trains them: "cases" or "recognition".
    kind: &'static str,
    /// Whether the training it follows has an end of its own to show.
    figures: bool,
    /// That training, put aside once this one begins.
    after: Option<After>,
}

/// A training that is over, as its end tells it.
struct After {
    module: Option<Module>,
    course: Option<Course>,
    tries: Vec<training::RecogTry>,
    solves: Vec<i64>,
    known: usize,
    missed: usize,
    done: u32,
    made: usize,
}

impl Page {
    fn catch_stage(&self) -> Option<Stage> { self.catch.as_ref().map(|c| c.stage) }
    pub(super) fn catch_asked(&self) -> bool { self.catch_stage() == Some(Stage::Asked) }
    pub(super) fn catch_algs(&self) -> bool { matches!(self.catch_stage(), Some(Stage::Algs(..))) }
    /// The cases asked for once each, when it is at them.
    pub(super) fn catch_cases(&self) -> Option<&Vec<String>> { self.catch.as_ref().filter(|c| c.stage == Stage::Cases).map(|c| &c.cases) }

    fn catch_times(ctx: &Ctx) -> u32 { ctx.store.settings.pref("catchup.times").and_then(|n| n.parse().ok()).filter(|n| (1..=MOST).contains(n)).unwrap_or(TIMES) }

    /// The cases missed since the training began, each of them once: said so, out of time, or not finished.
    pub(super) fn missed_cases(&self, ctx: &Ctx) -> Vec<String> {
        let recognised = self.tries.iter().filter(|x| x.2).map(|x| x.0.clone());
        let solved = self.solves.iter().filter_map(|id| ctx.store.get(*id)).filter(|s| s.penalty == Penalty::Dnf).filter_map(|s| s.case_id.map(|c| c.to_string()));
        let mut list: Vec<String> = vec![];
        for id in recognised.chain(solved) { if !list.contains(&id) && catalog().case(&id).is_some() { list.push(id) } }
        list
    }

    /// A training is over: what was missed in it, if anything, is offered before what it came to (`figures`).
    pub(super) fn catch_offer(&mut self, figures: bool, ctx: &Ctx) {
        let cases = self.missed_cases(ctx);
        let kind = if self.tries.is_empty() { "cases" } else { "recognition" };
        self.catch = (!cases.is_empty()).then(|| CatchUp { stage: Stage::Asked, cases, kind, figures, after: None });
    }

    /// It begins: what the training came to is put aside, its settings are this one's.
    pub(super) fn catch_begin(&mut self, ctx: &mut Ctx) {
        let Some(c) = self.catch.as_mut().filter(|c| c.stage == Stage::Asked) else { return };
        let settings = &mut ctx.store.settings;
        let mut prefs = match &settings.module { Some(m) => m.prefs.clone(), None => settings.prefs.iter().filter(|(k, _)| modules::owns(k)).map(|(k, v)| (k.clone(), v.clone())).collect() };
        // Once each, whatever the order was.
        for key in ["training.order", "training.recog-order"] { prefs.remove(key); }
        let puzzle = catalog().case(&c.cases[0]).map_or("333", |x| x.puzzle()).to_string();
        let module = Module { kind: c.kind.into(), puzzle, from: "picked".into(), cases: c.cases.clone(), goal: c.cases.len() as u32, prefs, ..Module::default() };
        let was = settings.module.replace(module);
        c.after.get_or_insert_with(|| After {
            module: was,
            course: self.course.take(),
            tries: std::mem::take(&mut self.tries),
            solves: std::mem::take(&mut self.solves),
            known: self.known,
            missed: self.missed,
            done: self.done,
            made: self.made,
        });
        c.stage = Stage::Algs(0, 0);
        (self.zen, self.recap, self.open, self.revealed, self.session) = (true, false, false, false, None);
        self.still();
        self.depth += 1;
    }

    /// An algorithm was done once more: as many times as asked, the next one; after the last one, the cases.
    pub(super) fn catch_done(&mut self, ctx: &mut Ctx) -> Task<Msg> {
        let times = Self::catch_times(ctx);
        let Some(CatchUp { stage, cases, .. }) = &mut self.catch else { return Task::none() };
        let Stage::Algs(i, n) = *stage else { return Task::none() };
        *stage = if n + 1 < times { Stage::Algs(i, n + 1) } else if i + 1 < cases.len() { Stage::Algs(i + 1, 0) } else { Stage::Cases };
        if *stage != Stage::Cases { return Task::none() }
        self.depth += 1;
        self.update(Msg::Begin, ctx)
    }

    /// One time less: pressed once too often.
    pub(super) fn catch_back(&mut self, ctx: &Ctx) {
        let times = Self::catch_times(ctx);
        if let Some(CatchUp { stage: Stage::Algs(i, n), .. }) = &mut self.catch {
            if *n > 0 { *n -= 1 } else if *i > 0 { (*i, *n) = (*i - 1, times - 1) }
        }
    }

    /// Every case came once: those missed again are offered again, else all is made up for.
    pub(super) fn catch_over(&mut self, ctx: &mut Ctx) {
        let missed = self.missed_cases(ctx);
        let Some(c) = self.catch.as_mut().filter(|_| !missed.is_empty()) else {
            ctx.toast(t("Every missed case is made up for"));
            return self.catch_leave(ctx);
        };
        (c.stage, c.cases) = (Stage::Asked, missed);
        (self.zen, self.recap, self.ended) = (false, true, false);
        self.still();
        self.depth += 1;
    }

    /// Not now, left on its way or over: back to what the training came to, where there is something to tell.
    pub(super) fn catch_leave(&mut self, ctx: &mut Ctx) {
        let Some(c) = self.catch.take() else { return };
        if let Some(a) = c.after {
            ctx.store.settings.module = a.module;
            (self.course, self.tries, self.solves) = (a.course, a.tries, a.solves);
            (self.known, self.missed, self.done, self.made, self.session) = (a.known, a.missed, a.done, a.made, None);
        }
        (self.zen, self.recap, self.ended) = (false, c.figures, false);
        self.still();
        self.depth += 1;
        if !c.figures { self.leave(ctx) }
    }

    /// Nothing asked for, nothing timed.
    fn still(&mut self) {
        self.timer.reset();
        (self.current, self.last, self.tried) = (None, None, None);
        self.scramble.clear();
        self.past.clear();
        // What was still being worked out comes too late.
        self.asked += 1;
    }

    /// How far it is, for its top line: what it is, the share done, in words.
    pub(super) fn catch_progress(&self, ctx: &Ctx) -> Option<(String, Option<f32>, String)> {
        let c = self.catch.as_ref()?;
        let of = c.cases.len();
        let (n, share) = match c.stage {
            Stage::Asked => return None,
            Stage::Algs(i, n) => (i + 1, (i as f32 + n as f32 / Self::catch_times(ctx) as f32) / of as f32),
            Stage::Cases => (self.done as usize, self.done as f32 / of as f32),
        };
        Some((t("Catch-up"), Some(share.min(1.0)), format!("{n} / {of}")))
    }

    /// Whether there is a time to take back.
    pub(super) fn catch_begun(&self) -> bool { matches!(self.catch_stage(), Some(Stage::Algs(i, n)) if i > 0 || n > 0) }

    /// The offer: what was missed, and how many times each algorithm is done.
    pub(super) fn catch_ask(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(c) = &self.catch else { return };
        let (n, times) = (c.cases.len(), Self::catch_times(ctx));
        let buttons = vec![(t("Not now"), Look::Soft, Msg::Stop), (t("Train them"), Look::Primary, Msg::CatchUp)];
        let (text, chosen) = (qbix_core::i18n::plural(times as usize, "{0} time", "{0} times"), Cell::new(None));
        let plan = || if times == 1 { t("Each algorithm once, then every case once.") } else { tf("Each algorithm {0} times, then every case once.", &[&times]) };
        if ctx.phone {
            Self::ending(ui, "catch-up", buttons, out, |ui| {
                kit::column(ui, 6.0, |ui| {
                    kit::h2(ui, qbix_core::i18n::plural(n, "Train the case you missed?", "Train the {0} cases you missed?"));
                    tx(ui, plan(), 15.0, 400, ink2());
                });
                chosen.set(kit::slider(ui, t("Each algorithm"), text, times as f32, 1.0..=MOST as f32, 1.0));
                Self::catch_tiles(ui, 0.0, &c.cases);
            });
        } else {
            let sum = Sum { figure: n.to_string(), of: unit(n, "{0} case missed", "{0} cases missed"), said: plan() };
            let (size, range) = ((ctx.height * 0.1).clamp(40.0, 96.0), 1.0..=MOST as f32);
            let parts: Vec<super::ending::Part> = vec![
                Box::new(|ui, _| chosen.set(if Self::low(ctx) { kit::slider(ui, t("Each algorithm"), text, times as f32, range, 1.0) } else { dial(ui, size, t("Each algorithm"), text, times as f32, range, 1.0) })),
                Box::new(|ui, tall| Self::catch_tiles(ui, tall, &c.cases)),
            ];
            self.ended(ui, ctx, qbix_core::i18n::plural(n, "Train the case you missed?", "Train the {0} cases you missed?"), sum, buttons, out, parts, vec![]);
        }
        if let Some(v) = chosen.get() { out.push(Msg::Set("catchup.times", (v as u32).to_string())) }
    }

    /// The cases missed, each its picture and its name: as large as `tall` lets them all be, else as many to a line as fit.
    fn catch_tiles(ui: &mut Ui, tall: f32, cases: &[String]) {
        const CLOSE: f32 = 8.0;
        // Under the picture, the name.
        const NAME: f32 = 30.0;
        kit::sec(ui, t("Cases"), None, |ui| {
            let full = ui.available_width();
            let wide = |per: f32| ((full - CLOSE * (per - 1.0)) / per).floor().min(240.0);
            let most = ((full + CLOSE) / (100.0 + CLOSE)).floor().max(1.0);
            let fits = |per: f32| (cases.len() as f32 / per).ceil() * (wide(per) + NAME + CLOSE) <= tall - LABEL;
            let per = (1..most as usize).map(|n| n as f32).find(|n| fits(*n)).unwrap_or(most);
            let w = wide(per);
            let size = w - 24.0;
            let h = w + NAME;
            let (room, _) = ui.allocate_exact_size(vec2(full, cases.len().div_ceil(per as usize) as f32 * (h + CLOSE) - CLOSE), egui::Sense::hover());
            for (i, c) in cases.iter().filter_map(|id| catalog().case(id)).enumerate() {
                let at = Rect::from_min_size(room.min + vec2((i % per as usize) as f32 * (w + CLOSE), (i / per as usize) as f32 * (h + CLOSE)), vec2(w, h));
                if !ui.is_rect_visible(at) { continue }
                crate::shape::pebble(ui.painter(), at, sunken());
                let picture = Rect::from_min_size(pos2(at.center().x - size / 2.0, at.top() + 12.0), vec2(size, size));
                diagram::draw_case(ui, picture, c);
                kit::case_name(ui, &c.id, pos2(at.center().x, picture.bottom() + 20.0), &c.said(), w, false);
            }
        });
    }

    /// An algorithm to do again and again: its case, how many times it was done, what it is. The whole window counts one.
    pub(super) fn catch_view(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some((Stage::Algs(i, n), c)) = self.catch.as_ref().and_then(|c| match c.stage { Stage::Algs(i, _) => Some((c.stage, catalog().case(c.cases.get(i)?)?)), _ => None }) else { return };
        let shown = Self::shown(ctx);
        self.live_options(ui, ctx, c, false, out);
        let ui = &mut Self::under(ui, "stage");
        let room = kit::rest(ui);
        let edge = ui.ctx().viewport_rect().bottom() - self.high.value;
        let over = Rect::from_min_max(pos2(room.left(), room.top() + 8.0), pos2(room.right(), edge - 14.0));
        let (over, room) = if self.whole(ctx) { self.whole_rooms(ctx, room, edge) } else { (over, room) };
        swap(ui, "picture", (i, &c.id, shown.solid, shown.hints), over.center().y, false, |ui| kit::place(ui, over, Align::Center, |ui| kit::middle(ui, "catch-case", |ui| { diagram::case_in(ui, c, over.size(), shown); })));
        let hint = t(if kit::touched(ui) { "Tap anywhere each time you have done it" } else { "Press Space each time you have done it" });
        let (times, key) = (Self::catch_times(ctx), egui::util::hash((i, "catch-up")));
        if self.whole(ctx) { return self.whole_algs(ui, ctx, room, c, (n, times), super::whole::Time { digits: n.to_string(), running: false, of: Some(format!("/ {times}")), change: None, key }, hint) }
        let board = Board { digits: format!("{n}/{times}"), running: false, key, tries: vec![], just: false, change: None, share: 0.24, lately: false, foot: room.bottom(), hint: Some((hint, true)), mark: false };
        self.board(ui, ctx, room, edge, board, ink, |ui| Self::named(ui, ctx, c.said(), Self::alg_of(ctx, c)));
    }
}
