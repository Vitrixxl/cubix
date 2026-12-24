//! The charts: the session's trend, the days practised, how the times spread. Drawn where the `Ui` puts the next
//! widget, as wide as it is.
use crate::theme::*;
use egui::epaint::{CornerRadius, PathShape, PathStroke};
use egui::{Align2, FontId, Pos2, Rect, Sense, Ui, pos2, vec2};

fn room(ui: &mut Ui, height: f32) -> Rect { ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover()).0 }

/// A small muted text of a chart.
fn label(ui: &Ui, at: Pos2, anchor: Align2, s: String) { ui.painter().text(at, anchor, s, FontId::new(12.0, text(500)), ink3().into()); }

/// What a trend draws of its times, worked out once: its scale, its best, its line. A chart is a thousand points wide at
/// most, whatever the solves: past two a column, the line keeps the lowest and the highest of each, as it would be seen.
#[derive(Default)]
pub struct Trend {
    n: usize,
    lo: f64,
    hi: f64,
    best: Option<(usize, f64)>,
    dots: Vec<(usize, f64)>,
    line: Vec<(usize, f64)>,
}

impl Trend {
    pub fn of(times: &[Option<f64>], averages: &[Option<f64>]) -> Self {
        let placed = |list: &[Option<f64>]| -> Vec<(usize, f64)> { list.iter().enumerate().filter_map(|(i, t)| Some((i, (*t)?))).collect() };
        let kept = placed(times);
        let n = times.len();
        if kept.len() < 2 { return Self::default() }
        // The scale leaves out the slowest tenth, so one bad solve does not flatten the rest.
        let mut sorted: Vec<f64> = kept.iter().map(|x| x.1).collect();
        sorted.sort_unstable_by(f64::total_cmp);
        // Nor the fastest fiftieth: a timer stopped by mistake would do the same from below.
        let lo = sorted[sorted.len() / 50];
        let hi = sorted[((sorted.len() as f64 * 0.9) as usize).min(sorted.len() - 1)].max(lo + 1.0);
        let best = kept.iter().copied().min_by(|a, b| a.1.total_cmp(&b.1));
        const COLUMNS: usize = 1000;
        let mut line = placed(averages);
        if line.len() > 2 * COLUMNS {
            line = line.chunk_by(|a, b| a.0 * COLUMNS / n == b.0 * COLUMNS / n).flat_map(|column| {
                let by = |a: &&(usize, f64), b: &&(usize, f64)| a.1.total_cmp(&b.1);
                let (low, high) = (*column.iter().min_by(by).unwrap(), *column.iter().max_by(by).unwrap());
                if low.0 <= high.0 { [low, high] } else { [high, low] }
            }).collect();
        }
        // The solves as dots, while they are few enough to tell apart: past that, the line alone reads better.
        let dots = if n <= 400 { kept.into_iter().filter(|d| Some(d.0) != best.map(|b| b.0)).collect() } else { vec![] };
        Self { n, lo, hi, best, dots, line }
    }
}

/// The solves as dots, their rolling average as a line, the best one in green; with `axis`, its scale written at the
/// left: three times, a faint line across at each.
pub fn trend(ui: &mut Ui, of: &Trend, axis: bool, height: f32) {
    let r = room(ui, height);
    let Trend { n, lo, hi, best, dots, line } = of;
    let Some(best) = best else { return };
    let (lo, hi) = (*lo, *hi);
    let (w, h) = (r.width(), r.height());
    let left = if axis { 52.0 } else { 4.0 };
    let x = |i: usize| r.left() + left + (w - left - 4.0) * i as f32 / (n - 1).max(1) as f32;
    let y = |t: f64| r.top() + 5.0 + (h - 10.0) * (1.0 - ((t.clamp(lo, hi) - lo) / (hi - lo)) as f32);
    let at = |&(i, t): &(usize, f64)| pos2(x(i), y(t));
    let p = ui.painter();
    if axis {
        for v in [lo, (lo + hi) / 2.0, hi] {
            p.rect_filled(Rect::from_min_size(pos2(r.left() + left, y(v).round()), vec2(w - left, 1.0)), 0.0, crate::theme::line());
            label(ui, pos2(r.left(), y(v)), Align2::LEFT_CENTER, qbix_core::time::fmt_time(Some(v)));
        }
    }
    for d in dots { p.circle_filled(at(d), 2.0, fade(acc(), 0.22)); }
    if line.len() > 1 { p.add(PathShape::line(line.iter().map(at).collect(), PathStroke::new(2.0, acc()))); }
    p.circle_filled(at(best), 3.2, ok());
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
    // The day under the pointer, or the one touched last (a touch again, or elsewhere, lets it go): its count is told.
    let at = |p: Pos2| -> Option<i64> {
        let (w, d) = (((p.x - r.left()) / (wide + gap)).floor(), ((p.y - r.top()) / (high + gap)).floor());
        (w >= 0.0 && d >= 0.0 && (w as usize) < weeks && d < 7.0).then(|| day_of(w as usize, d as usize)).filter(|day| *day <= today)
    };
    let id = ui.scope_id().with("heat-day");
    let response = ui.interact(r, id, Sense::click());
    if response.clicked() {
        let touched = response.interact_pointer_pos().and_then(at);
        let held = ui.data(|d| d.get_temp::<i64>(id));
        ui.data_mut(|d| match touched { Some(t) if Some(t) != held => { d.insert_temp(id, t); } _ => { d.remove::<i64>(id); } });
    }
    let over = if crate::ctx::android() { None } else { response.hover_pos().and_then(at) };
    let picked = over.or_else(|| ui.data(|d| d.get_temp::<i64>(id)));
    let mut told = None;
    for w in 0..weeks {
        for d in 0..7 {
            let day = day_of(w, d);
            if day > today { continue }
            let n = days.get(&day).copied().unwrap_or(0);
            let colour = if n == 0 { track() } else { mix(track(), acc(), 0.3 + 0.7 * (n as f32 / most).sqrt()) };
            let rect = cell(w, d);
            ui.painter().rect_filled(rect, CornerRadius::same(2), colour);
            if picked == Some(day) {
                ui.painter().rect_stroke(rect.expand(1.0), CornerRadius::same(3), egui::Stroke::new(1.5, ink()), egui::StrokeKind::Outside);
                told = Some((rect, n, day));
            }
        }
    }
    // Over the day: its solves and its date, in a bubble.
    let told = told.map(|(rect, n, day)| (rect, format!("{} · {}", qbix_core::i18n::plural(n, "{0} solve", "{0} solves"), qbix_core::date::of_day(day))));
    crate::shell::bubble(ui.ctx(), id, told, true, crate::surface::Material { fill: raised(), radius: 10.0, shadow: 0.4, blur: 16.0 }, ink());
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
    pub fn median(&self) -> Option<f64> { self.sorted.get(self.sorted.len() / 2).copied() }
    pub fn ends(&self) -> (Option<f64>, Option<f64>) { (self.sorted.first().copied(), self.sorted.last().copied()) }
}

/// How the times spread: a bar for each slice of time between the best and the slowest kept (the slowest twentieth
/// left out, as one bad solve would flatten the rest), the slice of the mean in the accent.
pub fn spread(ui: &mut Ui, Spread { sorted, mean }: &Spread, height: f32) {
    let r = room(ui, height);
    if sorted.len() < 2 { return }
    let lo = sorted[sorted.len() / 50];
    let hi = sorted[((sorted.len() as f64 * 0.95) as usize).min(sorted.len() - 1)].max(lo + 1.0);
    let (w, h) = (r.width(), r.height() - 20.0);
    let bins = ((w / 22.0) as usize).clamp(6, 28);
    let slot = |t: f64| ((((t.max(lo) - lo) / (hi - lo)) * bins as f64) as usize).min(bins - 1);
    // In order, each slice is a run of them.
    let shown = &sorted[..sorted.partition_point(|t| *t <= hi)];
    let up_to: Vec<usize> = (0..bins).map(|i| shown.partition_point(|t| slot(*t) <= i)).collect();
    let counts: Vec<usize> = (0..bins).map(|i| up_to[i] - if i > 0 { up_to[i - 1] } else { 0 }).collect();
    let most = counts.iter().copied().max().unwrap_or(1).max(1) as f32;
    let mean = slot(*mean);
    let wide = (w - 3.0 * (bins as f32 - 1.0)) / bins as f32;
    for (i, c) in counts.iter().enumerate() {
        let tall = if *c == 0 { 2.0 } else { (h * *c as f32 / most).max(3.0) };
        let colour = if *c == 0 { track() } else if i == mean { acc() } else { fade(acc(), 0.38) };
        ui.painter().rect_filled(Rect::from_min_size(pos2(r.left() + i as f32 * (wide + 3.0), r.top() + h - tall), vec2(wide, tall)), CornerRadius::same(3), colour);
    }
    let fmt = |v: f64| qbix_core::time::fmt_time(Some(v));
    let under = r.top() + h + 6.0;
    label(ui, pos2(r.left(), under), Align2::LEFT_TOP, fmt(lo));
    label(ui, pos2(r.center().x, under), Align2::CENTER_TOP, fmt((lo + hi) / 2.0));
    label(ui, pos2(r.right(), under), Align2::RIGHT_TOP, fmt(hi));
}
