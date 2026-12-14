//! The session's trend, drawn on a canvas cached until their data changes.
use crate::theme::*;
use iced::mouse;
use iced::widget::canvas::{self, Cache, Frame, Geometry, Path, Stroke};
use iced::{Point, Rectangle, Renderer, Size, Theme};

/// The solves as dots, their rolling average as a line, the best one in green.
pub struct Trend<'a> {
    pub times: &'a [Option<f64>],
    pub averages: &'a [Option<f64>],
    /// Its scale written at the left: three times, a faint line across at each.
    pub axis: bool,
    pub cache: &'a Cache,
}

impl<Message> canvas::Program<Message> for Trend<'_> {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        vec![self.cache.draw(renderer, bounds.size(), |frame: &mut Frame| {
            let kept: Vec<f64> = self.times.iter().flatten().copied().collect();
            if kept.len() < 2 { return }
            // The scale leaves out the slowest tenth, so one bad solve does not flatten the rest.
            let mut sorted = kept.clone();
            sorted.sort_by(f64::total_cmp);
            // Nor the fastest fiftieth: a timer stopped by mistake would do the same from below.
            let lo = sorted[sorted.len() / 50];
            let hi = sorted[((sorted.len() as f64 * 0.9) as usize).min(sorted.len() - 1)].max(lo + 1.0);
            let (w, h) = (frame.width(), frame.height());
            let n = self.times.len();
            let left = if self.axis { 52.0 } else { 4.0 };
            let x = |i: usize| left + (w - left - 4.0) * i as f32 / (n - 1).max(1) as f32;
            let y = |t: f64| 5.0 + (h - 10.0) * (1.0 - ((t.clamp(lo, hi) - lo) / (hi - lo)) as f32);
            if self.axis {
                for v in [lo, (lo + hi) / 2.0, hi] {
                    frame.fill(&Path::rectangle(Point::new(left, y(v).round()), Size::new(w - left, 1.0)), line());
                    frame.fill_text(label(qbix_core::time::fmt_time(Some(v)), Point::new(0.0, y(v)), iced::alignment::Vertical::Center));
                }
            }
            let best = self.times.iter().enumerate().filter_map(|(i, t)| t.map(|t| (i, t))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|b| b.0);
            // The solves as dots, while they are few enough to tell apart: past that, the line alone reads better.
            for (i, t) in self.times.iter().enumerate().filter(|_| n <= 400) {
                let Some(t) = t else { continue };
                if Some(i) == best { continue }
                frame.fill(&Path::circle(Point::new(x(i), y(*t)), 2.0), fade(acc(), 0.22));
            }
            let line = Path::new(|p| {
                let mut started = false;
                for (i, a) in self.averages.iter().enumerate() {
                    let Some(a) = a else { continue };
                    let pt = Point::new(x(i), y(*a));
                    if started { p.line_to(pt) } else { p.move_to(pt) }
                    started = true;
                }
            });
            frame.stroke(&line, Stroke::default().with_color(acc()).with_width(2.0).with_line_cap(canvas::LineCap::Round).with_line_join(canvas::LineJoin::Round));
            if let Some(i) = best {
                let at = Point::new(x(i), y(self.times[i].unwrap()));
                frame.fill(&Path::circle(at, 3.2), ok());
            }
        })]
    }
}

/// The days practised, week by week: one column a week, Monday on top, darker for more solves.
pub struct Heat<'a> {
    /// Solves per day, by day number (`date::day`).
    pub days: std::collections::HashMap<i64, usize>,
    pub today: i64,
    pub cache: &'a Cache,
}

impl<Message> canvas::Program<Message> for Heat<'_> {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        vec![self.cache.draw(renderer, bounds.size(), |frame: &mut Frame| {
            let gap = 3.0;
            // As many weeks as the width holds, their cells stretched so that the last one ends at the edge.
            let high = (frame.height() - gap * 6.0) / 7.0;
            let weeks = (((frame.width() + gap) / (high + gap)).floor() as usize).max(1);
            let wide = (frame.width() - gap * (weeks as f32 - 1.0)) / weeks as f32;
            // Days since the common era: the first one (day 1) was a Monday.
            let weekday = (self.today - 1).rem_euclid(7);
            let last_monday = self.today - weekday;
            let most = self.days.values().copied().max().unwrap_or(1).max(1) as f32;
            for w in 0..weeks {
                for d in 0..7 {
                    let day = last_monday - 7 * (weeks - 1 - w) as i64 + d as i64;
                    if day > self.today { continue }
                    let n = self.days.get(&day).copied().unwrap_or(0) as f32;
                    let colour = if n == 0.0 { track() } else { mix(track(), acc(), 0.3 + 0.7 * (n / most).sqrt()) };
                    let p = Point::new(w as f32 * (wide + gap), d as f32 * (high + gap));
                    frame.fill(&Path::rounded_rectangle(p, Size::new(wide, high), 2.0.into()), colour);
                }
            }
        })]
    }
}


/// A small muted text of a chart.
fn label(content: String, position: Point, align_y: iced::alignment::Vertical) -> canvas::Text {
    canvas::Text { content, position, color: ink3(), size: 12.0.into(), font: text(500), align_y, ..canvas::Text::default() }
}

/// How the times spread: a bar for each slice of time between the best and the slowest kept (the slowest twentieth
/// left out, as one bad solve would flatten the rest), the slice of the mean in the accent.
pub struct Spread<'a> {
    pub times: Vec<f64>,
    pub cache: &'a Cache,
}

impl<Message> canvas::Program<Message> for Spread<'_> {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        vec![self.cache.draw(renderer, bounds.size(), |frame: &mut Frame| {
            if self.times.len() < 2 { return }
            let mut sorted = self.times.clone();
            sorted.sort_by(f64::total_cmp);
            // Nor the fastest fiftieth: a timer stopped by mistake would do the same from below.
            let lo = sorted[sorted.len() / 50];
            let hi = sorted[((sorted.len() as f64 * 0.95) as usize).min(sorted.len() - 1)].max(lo + 1.0);
            let (w, h) = (frame.width(), frame.height() - 20.0);
            let bins = ((w / 22.0) as usize).clamp(6, 28);
            let slot = |t: f64| ((((t.max(lo) - lo) / (hi - lo)) * bins as f64) as usize).min(bins - 1);
            let mut counts = vec![0usize; bins];
            for t in sorted.iter().filter(|t| **t <= hi) { counts[slot(*t)] += 1 }
            let most = counts.iter().copied().max().unwrap_or(1).max(1) as f32;
            let mean = slot(sorted.iter().sum::<f64>() / sorted.len() as f64);
            let wide = (w - 3.0 * (bins as f32 - 1.0)) / bins as f32;
            for (i, c) in counts.iter().enumerate() {
                let tall = if *c == 0 { 2.0 } else { (h * *c as f32 / most).max(3.0) };
                let colour = if *c == 0 { track() } else if i == mean { acc() } else { fade(acc(), 0.38) };
                frame.fill(&Path::rounded_rectangle(Point::new(i as f32 * (wide + 3.0), h - tall), Size::new(wide, tall), 3.0.into()), colour);
            }
            let fmt = |v: f64| qbix_core::time::fmt_time(Some(v));
            let under = Point::new(0.0, h + 6.0);
            frame.fill_text(label(fmt(lo), under, iced::alignment::Vertical::Top));
            frame.fill_text(canvas::Text { align_x: iced::alignment::Horizontal::Center.into(), ..label(fmt((lo + hi) / 2.0), Point::new(w / 2.0, under.y), iced::alignment::Vertical::Top) });
            frame.fill_text(canvas::Text { align_x: iced::alignment::Horizontal::Right.into(), ..label(fmt(hi), Point::new(w, under.y), iced::alignment::Vertical::Top) });
        })]
    }
}
