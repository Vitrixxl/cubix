//! What is trained, try after try: its last times as a curve, as the timer shows its solves, and how far the one just made
//! is from the one before.
use super::*;
use crate::curve::Curve;
use qbix_core::time::change;
use std::rc::Rc;

/// A try: the solve it is, and its time; none for a DNF, or a case whose seconds ran out.
type Try = (i64, Option<f64>);

/// How far the last of `tries` is from the one before it that has a time, both in ms.
fn since(tries: &[Try]) -> Option<(f64, f64)> {
    let (last, before) = tries.split_last()?;
    Some((last.1?, before.iter().rev().find_map(|x| x.1)?))
}

impl Page {
    /// Every try of what is trained now, the oldest first: of this case, of this step, or the day's average so far.
    fn history(&self, ctx: &Ctx) -> Rc<Vec<Try>> {
        let (acts, case) = (self.acts(ctx), self.current.clone().unwrap_or_default());
        let context = (acts == Kind::Steps).then(|| self.steps_context(ctx));
        self.tries_of.get(ctx, (acts, case.clone(), context.clone()), || match (acts, context) {
            (Kind::Average, _) => routine::today(&ctx.store).avg.iter().enumerate().map(|(i, &(ms, p))| (i as i64, qbix_core::time::effective(ms, p))).collect(),
            (_, Some(c)) => ctx.store.solves_in(&c).map(|s| (s.id, s.value())).collect(),
            (Kind::Recognition, _) => ctx.store.recognition.iter().flat_map(|s| &s.tries).filter(|x| x.0 == case).map(|x| (0, (!x.2).then_some(x.1 as f64))).collect(),
            _ => ctx.store.solves_on(&case).map(|s| (s.id, s.value())).collect(),
        })
    }

    /// The tries to show: up to the one on the screen when there is one (`true`), else all of them.
    pub(super) fn tries_shown(&self, ctx: &Ctx) -> (Vec<Try>, bool) {
        let all = self.history(ctx);
        if matches!(self.acts(ctx), Kind::Average | Kind::Recognition) { return (all.to_vec(), self.revealed) }
        match self.last.and_then(|id| all.iter().position(|x| x.0 == id)) { Some(i) => (all[..=i].to_vec(), true), None => (all.to_vec(), false) }
    }

    /// How far the try just made is from the one before: said, in the colour of what it is.
    pub(super) fn change_of(tries: &[Try], just: bool) -> Option<(String, fn() -> Color)> {
        let (now, was) = since(tries).filter(|_| just)?;
        let (by, order) = change(now, was);
        Some((by, kit::change_colour(order)))
    }

    /// Where the steps stand on the colour, a `share` of its width, beside what is said of a try from `x` on: none where
    /// the window has no room for both.
    pub(super) fn steps_room(ctx: &Ctx, room: Rect, share: f32, x: f32, edge: f32, bottom: f32) -> Option<Rect> {
        let w = (room.width() * share).clamp(340.0, 720.0);
        (!ctx.phone && !Self::low(ctx) && room.right() - w - 40.0 - x >= 280.0).then(|| Rect::from_min_max(pos2(room.right() - w, edge + 24.0), pos2(room.right(), bottom)))
    }

    /// The last tries as a curve in `r`, the newest at the right under a ball: the colour's own edge, or a line on it
    /// (`told`), what they come to said over it.
    pub(super) fn evolution(&self, ui: &Ui, r: Rect, tries: &[Try], just: bool, told: bool, a: f32) {
        if a < 0.02 || tries.is_empty() { return }
        let p = if told { ui.painter().clone() } else { block::painter(ui) };
        let mut r = r;
        if told {
            let values: Vec<Option<f64>> = tries.iter().map(|x| x.1).collect();
            // Of a single one, its step says it all.
            let said = if tries.len() < 2 { qbix_core::i18n::plural(1, "{0} try", "{0} tries") } else { format!("{} · {}", tf("mean {0}", &[&fmt_time(qbix_core::time::mean(&values))]), tf("{0} attempts · best {1}", &[&tries.len(), &fmt_time(qbix_core::time::best(&values))])) };
            crate::press::label_at(&p, r.right_top(), egui::Align2::RIGHT_TOP, said, 14.0, 500, fade(ink3(), a));
            r.min.y += 28.0;
            // It takes two to make a line.
            if tries.len() < 2 { return }
        }
        let size = if told || kit::phone() { 14.0 } else { 17.0 };
        let n = (r.width() / if told { 72.0 } else { 62.0 }).floor().clamp(4.0, 12.0) as usize;
        let from = tries.len().saturating_sub(n);
        let (lo, hi) = tries[from..].iter().filter_map(|x| x.1).fold((f64::MAX, 0.0f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
        // How they compare: a fifth between the fastest and the slowest fills the room, less keeps them close.
        let hi = hi.max(lo * 1.2);
        // The one just made bends the line down, or up, from the one before.
        let share = |v: Option<f64>| v.map_or(1.0, |v| ((v - lo) / (hi - lo).max(1.0)).clamp(0.0, 1.0) as f32);
        let (last, before) = (tries.len() - 1, tries.len().checked_sub(2).map_or(0.0, |i| share(tries[i].1)));
        let g = if just { kit::glide(ui.ctx(), egui::Id::unique(("evolution", tries[last].0, tries.len())), 0.0, Some(1.0), Spring::smooth) } else { 1.0 };
        let (left, right) = (r.left() + size * 1.5 + if told { 0.0 } else { kit::margin() }, r.right() - size * 2.4 - if told { 0.0 } else { kit::margin() });
        // Under the lowest there is room for what is said of it.
        let (top, low) = (r.top() + size + 14.0, r.bottom() - if told { size + 18.0 } else { 10.0 });
        let step = (right - left) / (n - 1) as f32;
        let points: Vec<egui::Pos2> = (from..tries.len()).map(|i| {
            let k = share(tries[i].1);
            let k = if i == last { before + (k - before) * g } else { k };
            pos2(right - step * (last - i) as f32, low - (low - top).max(0.0) * k)
        }).collect();
        let curve = Curve::through(points.iter().copied());
        let at = points.len() - 1;
        if told { curve.line(&p, egui::Rangef::new(points[0].x, points[at].x), 3.0, fade(mix(shade_of(1.0), ink(), 0.7), a)) } else { curve.fill(&p, r.x_range(), crate::curve::floor(), fade(shade_of(1.0), a)) }
        let k = |i: usize| a * if i == at { g.clamp(0.0, 1.0) } else { 1.0 };
        crate::curve::tell(&p, r.shrink2(vec2(if told { 0.0 } else { kit::margin() }, 0.0)), &curve, &points, at, size, told, |i| tries[from + i].1.map_or_else(|| "DNF".into(), |v| fmt_time(Some(v))), k, |_| None);
        if told { p.circle_filled(points[at], 7.0, fade(ink(), a)); } else { crate::curve::ball(&p, points[at], a) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_try_is_told_against_the_one_before_that_has_a_time() {
        assert_eq!(since(&[]), None);
        assert_eq!(since(&[(1, Some(900.0))]), None);
        assert_eq!(since(&[(1, Some(900.0)), (2, None), (3, Some(700.0))]), Some((700.0, 900.0)));
        assert_eq!(since(&[(1, Some(900.0)), (2, None)]), None);
    }
}
