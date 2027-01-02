//! The charts: a line of times, the days practised, how the times spread. Drawn where the `Ui` puts the next widget, as
//! wide as it is. One whose times change goes from what it showed to what it shows; each says what is under the pointer
//! or the finger.
use crate::spring::Spring;
use crate::theme::*;
use egui::epaint::{PathShape, PathStroke};
use egui::{Align2, FontId, Id, Pos2, Rect, Sense, Ui, pos2, vec2};
use std::sync::{Arc, Mutex};

fn room(ui: &mut Ui, height: f32) -> Rect { ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover()).0 }

/// A small muted text of a chart, and how much of it is seen.
#[derive(Clone, PartialEq)]
struct Word(usize, String, f32);

impl Word {
    fn draw(&self, ui: &Ui, at: Pos2, anchor: Align2) { ui.painter().text(at, anchor, &self.1, FontId::new(12.0, text(500)), fade(ink3(), self.2).into()); }

    /// Those that change go, then the new ones come; the same word in the same place stays.
    fn across(from: &[Word], to: &[Word], k: f32) -> Vec<Word> {
        let kept = |w: &Word, others: &[Word]| others.iter().any(|o| o.0 == w.0 && o.1 == w.1);
        let gone = from.iter().filter(|w| !kept(w, to)).map(|w| Word(w.0, w.1.clone(), w.2 * (1.0 - k * 2.0).max(0.0)));
        gone.chain(to.iter().map(|w| Word(w.0, w.1.clone(), if kept(w, from) { 1.0 } else { (k * 2.0 - 1.0).max(0.0) }))).filter(|w| w.2 > 0.0).collect()
    }
}

/// What a chart draws, worked out: it can be anywhere between two of them.
trait Drawing: Clone + PartialEq + Send + 'static {
    fn between(&self, to: &Self, k: f32) -> Self;
}

struct Moving<T> {
    from: T,
    to: T,
    k: Spring,
    at: u64,
    width: f32,
}

/// `now` as the chart `id` shows it: on its way from what it showed before, or as it is (none).
fn moving<T: Drawing>(ui: &Ui, id: Id, width: f32, now: &T) -> Option<T> {
    let (frame, dt) = (ui.ctx().cumulative_frame_nr(), ui.input(|i| i.stable_dt).min(1.0 / 20.0));
    let kept = ui.data_mut(|d| d.get_temp_mut_or_insert_with(id.with("moving"), || Arc::new(Mutex::new(Moving { from: now.clone(), to: now.clone(), k: Spring::smooth(1.0), at: 0, width }))).clone());
    let mut m = kept.lock().unwrap();
    let fresh = crate::turn::arrives() || m.at + 1 < frame || (m.width - width).abs() > 0.5;
    if m.to != *now {
        let before = if m.k.settled() { std::mem::replace(&mut m.to, now.clone()) } else { let shown = m.from.between(&m.to, m.k.value.clamp(0.0, 1.0)); m.to = now.clone(); shown };
        m.from = before;
        m.k.set(0.0);
        m.k.to(1.0);
    }
    if fresh { m.k.set(1.0) }
    (m.at, m.width) = (frame, width);
    if !m.k.step(dt) { return None }
    ui.ctx().request_repaint();
    Some(m.from.between(now, m.k.value.clamp(0.0, 1.0)))
}

/// A place read in a chart: under the pointer; on a phone where a finger slides along it, then where it was left. A finger
/// that goes up or down scrolls the page; a touch in the same place, or out of the chart, lets it go.
fn reading(ui: &Ui, id: Id, r: Rect) -> Option<Pos2> {
    #[derive(Clone, Copy, Default)]
    struct Finger {
        from: Option<Pos2>,
        slides: bool,
        held: Option<Pos2>,
    }
    let response = ui.interact(r, id, Sense::click());
    if !crate::system::android() { return response.contains_pointer().then(|| ui.input(|i| i.pointer.hover_pos())).flatten() }
    let key = id.with("finger");
    let mut f: Finger = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let (pressed, down, at) = ui.input(|i| (i.pointer.any_pressed(), i.pointer.any_down(), i.pointer.interact_pos()));
    let over = response.contains_pointer();
    if pressed {
        f.from = at.filter(|_| over);
        f.slides = false;
        if !over { f.held = None }
    }
    if down && f.from.is_some() { crate::kit::grips(ui.ctx()) }
    if let (true, Some(from), Some(p)) = (down, f.from, at) {
        let d = p - from;
        if !f.slides && d.x.abs() > 8.0 && d.x.abs() > d.y.abs() * 1.5 {
            f.slides = true;
            // The page under it no longer scrolls.
            ui.ctx().set_dragged_id(id);
        }
        // Gone up or down first, it scrolls.
        if !f.slides && d.y.abs() > 8.0 { f.from = None }
        if f.slides { f.held = Some(r.clamp(p)) }
    }
    if response.clicked() && !f.slides { f.held = at.filter(|p| f.held.is_none_or(|h| (h.x - p.x).abs() > 12.0 || (h.y - p.y).abs() > 12.0)) }
    if !down { f.from = None }
    ui.data_mut(|d| { d.insert_temp(key, f); });
    f.held
}

/// Says `what` over `by` in a bubble that follows from one place to the next; without any it leaves from where it was.
fn tell(ui: &Ui, id: Id, what: Option<(Rect, String)>) {
    let keys = [id.with("x"), id.with("y")];
    let what = what.map(|(by, s)| {
        let c = by.center();
        let at = pos2(crate::kit::glide(ui.ctx(), keys[0], c.x, Some(c.x), Spring::quick), crate::kit::glide(ui.ctx(), keys[1], c.y, Some(c.y), Spring::quick));
        (Rect::from_center_size(at, by.size()), s)
    });
    // The next time it comes straight where it is asked.
    if what.is_none() { ui.data_mut(|d| for k in keys { d.remove::<Spring>(k); }) }
    crate::shell::bubble(ui.ctx(), id, what, true, crate::surface::Material { fill: raised(), radius: 10.0, shadow: 0.4, blur: 16.0 }, ink());
}

/// A line of times, worked out once: its places from 0 to 1, across and up. A chart is a thousand points wide at most,
/// whatever the solves: past two a column, the line keeps the lowest and the highest of each, as it would be seen.
#[derive(Clone, PartialEq, Default)]
pub struct Trend {
    /// How many times it is of.
    n: usize,
    /// Their rolling average.
    line: Vec<Pos2>,
    /// Each time, and how much of it is seen: while they are few enough to tell apart.
    dots: Vec<(Pos2, f32)>,
    best: Option<Pos2>,
    /// Its scale, from the fastest time up.
    scale: Vec<Word>,
}

impl Trend {
    pub fn of(times: &[Option<f64>], averages: &[Option<f64>]) -> Self {
        let mut sorted: Vec<f64> = times.iter().flatten().copied().collect();
        if sorted.len() < 2 { return Self::default() }
        // The scale leaves out the slowest tenth, so one bad solve does not flatten the rest.
        sorted.sort_unstable_by(f64::total_cmp);
        // Nor the fastest fiftieth: a timer stopped by mistake would do the same from below.
        let lo = sorted[sorted.len() / 50];
        let hi = sorted[((sorted.len() as f64 * 0.9) as usize).min(sorted.len() - 1)].max(lo + 1.0);
        let n = times.len();
        let at = |i: usize, t: f64| pos2(i as f32 / (n - 1).max(1) as f32, ((t.clamp(lo, hi) - lo) / (hi - lo)) as f32);
        let best = times.iter().enumerate().filter_map(|(i, t)| t.map(|t| (i, t))).min_by(|a, b| a.1.total_cmp(&b.1));
        // Past a few, the line alone reads better than the times.
        let dots = if n > 400 { vec![] } else { times.iter().enumerate().filter(|(i, _)| Some(*i) != best.map(|b| b.0)).filter_map(|(i, t)| t.map(|t| (at(i, t), 1.0))).collect() };
        const COLUMNS: usize = 1000;
        let mut line: Vec<(usize, f64)> = averages.iter().enumerate().filter_map(|(i, a)| Some((i, (*a)?))).collect();
        if line.len() > 2 * COLUMNS {
            line = line.chunk_by(|a, b| a.0 * COLUMNS / n == b.0 * COLUMNS / n).flat_map(|column| {
                let by = |a: &&(usize, f64), b: &&(usize, f64)| a.1.total_cmp(&b.1);
                let (low, high) = (*column.iter().min_by(by).unwrap(), *column.iter().max_by(by).unwrap());
                if low.0 <= high.0 { [low, high] } else { [high, low] }
            }).collect();
        }
        let line = line.into_iter().map(|(i, a)| at(i, a)).collect();
        let scale = [lo, (lo + hi) / 2.0, hi].iter().enumerate().map(|(i, v)| Word(i, qbix_core::time::fmt_time(Some(*v)), 1.0)).collect();
        Self { n, line, dots, best: best.map(|(i, t)| at(i, t)), scale }
    }

    /// How high the line is at `x`.
    fn height(&self, x: f32) -> Option<f32> {
        let after = self.line.partition_point(|p| p.x < x);
        let (a, b) = (self.line.get(after.saturating_sub(1))?, self.line.get(after).or(self.line.last())?);
        (x >= self.line[0].x - 0.02).then(|| if b.x > a.x { a.y + (b.y - a.y) * ((x - a.x) / (b.x - a.x)).clamp(0.0, 1.0) } else { a.y })
    }
}

impl Drawing for Trend {
    fn between(&self, to: &Self, k: f32) -> Self {
        // Both through as many places, each going from its own on the first line to its own on the second.
        let line = if self.line.is_empty() || to.line.is_empty() { to.line.clone() } else {
            let n = self.line.len().max(to.line.len()).max(120);
            let on = |l: &[Pos2], j: usize| {
                let t = j as f32 / (n - 1) as f32 * (l.len() - 1) as f32;
                let i = (t as usize).min(l.len() - 1);
                l[i].lerp(l[(i + 1).min(l.len() - 1)], t - i as f32)
            };
            (0..n).map(|j| on(&self.line, j).lerp(on(&to.line, j), k)).collect()
        };
        let dots = self.dots.iter().map(|d| (d.0, d.1 * (1.0 - k))).chain(to.dots.iter().map(|d| (d.0, d.1 * k))).collect();
        let best = match (self.best, to.best) { (Some(a), Some(b)) => Some(a.lerp(b, k)), (_, b) => b };
        Self { n: to.n, line, dots, best, scale: Word::across(&self.scale, &to.scale, k) }
    }
}

/// The solves as dots, their rolling average as a line, the best one in green; with `axis`, its scale written at the
/// left: three times, a faint line across at each. `said` is what is told of a time where it is read.
pub fn trend(ui: &mut Ui, t: &Trend, axis: bool, height: f32, said: impl Fn(usize) -> String) {
    let r = room(ui, height);
    let id = ui.scope_id().with("trend");
    let left = if axis { 52.0 } else { 4.0 };
    let at = |p: Pos2| pos2(r.left() + left + (r.width() - left - 4.0) * p.x, r.top() + 5.0 + (r.height() - 10.0) * (1.0 - p.y));
    let on_way = moving(ui, id, r.width(), t);
    let now = on_way.as_ref().unwrap_or(t);
    let p = ui.painter();
    if axis {
        for w in &now.scale { w.draw(ui, pos2(r.left(), at(pos2(0.0, w.0 as f32 / 2.0)).y), Align2::LEFT_CENTER) }
        for i in 0..if t.n > 0 { 3 } else { 0 } { p.rect_filled(Rect::from_min_size(pos2(r.left() + left, at(pos2(0.0, i as f32 / 2.0)).y.round()), vec2(r.width() - left, 1.0)), 0.0, line()); }
    }
    // A few times have no line yet, or a short one: they are what is seen. Many are a haze behind it.
    let few = (1.0 - now.n as f32 / 100.0).max(0.0);
    for (d, a) in &now.dots { p.circle_filled(at(*d), 2.0 + 1.5 * few, fade(acc(), (0.22 + 0.6 * few) * a)); }
    if now.line.len() > 1 { p.add(PathShape::line(now.line.iter().map(|q| at(*q)).collect(), PathStroke::new(2.0, acc()))); }
    if let Some(b) = now.best { p.circle_filled(at(b), 3.2, ok()); }
    // Where it is read: the solve there, on the line.
    let read = reading(ui, id, r).filter(|_| t.n > 1).map(|q| ((((q.x - r.left() - left) / (r.width() - left - 4.0)).clamp(0.0, 1.0) * (t.n - 1) as f32).round() as usize, q));
    let told = read.map(|(i, q)| {
        let x = i as f32 / (t.n - 1) as f32;
        let on = at(pos2(x, now.height(x).unwrap_or(0.0)));
        ui.painter().rect_filled(Rect::from_min_max(pos2(on.x - 0.5, r.top()), pos2(on.x + 0.5, r.bottom())), 0.0, line2());
        if now.height(x).is_some() { ui.painter().circle_filled(on, 4.5, ink()); }
        // Clear of the finger.
        let y = if crate::system::android() { on.y.min(q.y - 34.0) } else { on.y };
        (Rect::from_center_size(pos2(on.x, y), vec2(9.0, 9.0)), said(i))
    });
    tell(ui, id, told);
}

/// The days practised, week by week: one column a week, Monday on top, darker for more solves.
pub fn heat(ui: &mut Ui, days: &std::collections::HashMap<i64, usize>, today: i64, height: f32) {
    let r = room(ui, height);
    let gap = 3.0;
    // As many weeks as the width holds, their cells stretched so that the last one ends at the edge.
    let high = (r.height() - gap * 6.0) / 7.0;
    let weeks = (((r.width() + gap) / (high + gap)).floor() as usize).max(1);
    let wide = (r.width() - gap * (weeks as f32 - 1.0)) / weeks as f32;
    // Days since the common era: the first one (day 1) was a Monday.
    let weekday = (today - 1).rem_euclid(7);
    let last_monday = today - weekday;
    let most = days.values().copied().max().unwrap_or(1).max(1) as f32;
    let cell = |w: usize, d: usize| Rect::from_min_size(pos2(r.left() + w as f32 * (wide + gap), r.top() + d as f32 * (high + gap)), vec2(wide, high));
    let day_of = |w: usize, d: usize| last_monday - 7 * (weeks - 1 - w) as i64 + d as i64;
    // The day read: its count is told.
    let at = |p: Pos2| -> Option<i64> {
        let (w, d) = (((p.x - r.left()) / (wide + gap)).floor(), ((p.y - r.top()) / (high + gap)).floor());
        (w >= 0.0 && d >= 0.0 && (w as usize) < weeks && d < 7.0).then(|| day_of(w as usize, d as usize)).filter(|day| *day <= today)
    };
    let id = ui.scope_id().with("heat-day");
    let picked = reading(ui, id, r).and_then(at);
    let mut told = None;
    for w in 0..weeks {
        for d in 0..7 {
            let day = day_of(w, d);
            if day > today { continue }
            let n = days.get(&day).copied().unwrap_or(0);
            let colour = if n == 0 { track() } else { mix(track(), acc(), 0.3 + 0.7 * (n as f32 / most).sqrt()) };
            let rect = cell(w, d);
            ui.painter().rect_filled(rect, crate::surface::radius(high.min(wide) * 0.34), colour);
            if picked == Some(day) {
                ui.painter().rect_stroke(rect.expand(1.0), crate::surface::radius(high.min(wide) * 0.34 + 1.0), egui::Stroke::new(1.5, ink()), egui::StrokeKind::Outside);
                told = Some((rect, n, day));
            }
        }
    }
    // Over the day: its solves and its date.
    tell(ui, id, told.map(|(rect, n, day)| (rect, format!("{} · {}", qbix_core::i18n::plural(n, "{0} solve", "{0} solves"), qbix_core::date::of_day(day)))));
}

/// Times in order, for the chart of how they spread and what is read off it.
#[derive(Default)]
pub struct Spread {
    sorted: Vec<f64>,
    mean: f64,
}

impl Spread {
    pub fn of(times: &[Option<f64>]) -> Self {
        let mut sorted: Vec<f64> = times.iter().flatten().copied().collect();
        sorted.sort_unstable_by(f64::total_cmp);
        Self { mean: sorted.iter().sum::<f64>() / sorted.len() as f64, sorted }
    }
    /// The middle time, or halfway between the two that are.
    pub fn median(&self) -> Option<f64> {
        let n = self.sorted.len();
        Some((self.sorted.get(n.saturating_sub(1) / 2)? + self.sorted.get(n / 2)?) / 2.0)
    }
    pub fn ends(&self) -> (Option<f64>, Option<f64>) { (self.sorted.first().copied(), self.sorted.last().copied()) }
}

/// What it draws: a bar for each slice of time.
#[derive(Clone, PartialEq)]
struct Bars {
    /// How tall each is, from 0 to 1, how much of the accent it has.
    bars: Vec<(f32, f32)>,
    /// The fastest, the middle and the slowest time shown.
    scale: Vec<Word>,
}

impl Drawing for Bars {
    fn between(&self, to: &Self, k: f32) -> Self {
        let bars = to.bars.iter().enumerate().map(|(i, b)| self.bars.get(i).map_or(*b, |a| (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k))).collect();
        Self { bars, scale: Word::across(&self.scale, &to.scale, k) }
    }
}

/// How the times spread: a bar for each slice of time between the best and the slowest kept (the slowest twentieth
/// left out, as one bad solve would flatten the rest), the slice of the mean in the accent. `said` is how many
/// they are in a slice, where it is read.
pub fn spread(ui: &mut Ui, Spread { sorted, mean }: &Spread, height: f32, said: impl Fn(usize) -> String) {
    let r = room(ui, height);
    if sorted.len() < 2 { return }
    let id = ui.scope_id().with("spread");
    let lo = sorted[sorted.len() / 50];
    let hi = sorted[((sorted.len() as f64 * 0.95) as usize).min(sorted.len() - 1)].max(lo + 1.0);
    let (w, h) = (r.width(), r.height() - 20.0);
    let bins = ((w / 22.0) as usize).clamp(6, 28);
    // Where each slice begins among the times, and where the last one ends.
    let edge = |i: usize| lo + (hi - lo) * i as f64 / bins as f64;
    let starts: Vec<usize> = (0..=bins).map(|i| if i == 0 { 0 } else if i == bins { sorted.partition_point(|t| *t <= hi) } else { sorted.partition_point(|t| *t < edge(i)) }).collect();
    let count = |i: usize| starts[i + 1] - starts[i];
    let most = (0..bins).map(count).max().unwrap_or(1).max(1) as f32;
    let middle = (((mean.max(lo) - lo) / (hi - lo) * bins as f64) as usize).min(bins - 1);
    let fmt = |v: f64| qbix_core::time::fmt_time(Some(v));
    let now = Bars { bars: (0..bins).map(|i| (count(i) as f32 / most, if i == middle { 1.0 } else { 0.38 })).collect(), scale: [lo, (lo + hi) / 2.0, hi].iter().enumerate().map(|(i, v)| Word(i, fmt(*v), 1.0)).collect() };
    let shown = moving(ui, id, w, &now).unwrap_or(now);
    let wide = (w - 3.0 * (bins as f32 - 1.0)) / bins as f32;
    let read = reading(ui, id, r).map(|p| (((p.x - r.left()) / (wide + 3.0)).max(0.0) as usize).min(bins - 1));
    let mut told = None;
    for (i, (share, tint)) in shown.bars.iter().enumerate() {
        let tall = if *share <= 0.0 { 2.0 } else { (h * share).max(3.0) };
        let on = crate::kit::glide(ui.ctx(), id.with(i), 0.0, Some((read == Some(i)) as u8 as f32), Spring::quick).clamp(0.0, 1.0);
        let colour = if count(i) == 0 && *share <= 0.01 { track() } else { fade(acc(), *tint) };
        let bar = Rect::from_min_size(pos2(r.left() + i as f32 * (wide + 3.0), r.top() + h - tall), vec2(wide, tall));
        crate::surface::fill(ui.painter(), bar, wide / 2.0, mix(colour, ink(), on));
        if read == Some(i) { told = Some((bar, format!("{} – {} · {}", fmt(edge(i)), fmt(edge(i + 1)), said(count(i))))) }
    }
    let under = r.top() + h + 6.0;
    for word in &shown.scale { word.draw(ui, pos2([r.left(), r.center().x, r.right()][word.0], under), [Align2::LEFT_TOP, Align2::CENTER_TOP, Align2::RIGHT_TOP][word.0]) }
    tell(ui, id, told);
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_median_is_the_middle() {
        let of = |v: &[f64]| super::Spread::of(&v.iter().map(|x| Some(*x)).collect::<Vec<_>>()).median();
        assert_eq!((of(&[]), of(&[3.0]), of(&[4.0, 1.0]), of(&[9.0, 1.0, 2.0])), (None, Some(3.0), Some(2.5), Some(2.0)));
    }
}
