//! What is trained, try after try: its last times as steps, as the timer shows its solves, and how far the one just made
//! is from the one before.
use super::*;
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

    /// The last tries as steps in `r`, the newest at the right in full, each its time and how far it is from the one
    /// before; on the page's colour (`told`), what they come to is said over them.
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
        }
        let n = (r.width() / if told { 88.0 } else { 72.0 }).floor().clamp(4.0, 12.0) as usize;
        let from = tries.len().saturating_sub(n);
        // Over the colour's edge, not on it.
        let foot = r.bottom() - if told { 0.0 } else { 12.0 };
        let last: Vec<Stood> = (from..tries.len()).map(|i| Stood {
            value: tries[i].1,
            time: tries[i].1.map_or_else(|| "DNF".into(), |v| fmt_time(Some(v))),
            by: since(&tries[..=i]).map(|(now, was)| change(now, was).0.replace(" s", "")),
        }).collect();
        // The one just made stands up as it comes in.
        let g = if just { kit::glide(ui.ctx(), egui::Id::unique(("evolution", tries[tries.len() - 1].0, tries.len())), 0.2, Some(1.0), Spring::smooth) } else { 1.0 };
        stand(&p, r, n, foot, &last, |age, k| shades(told, age, k), g, a);
    }
}

/// What a try is filled with and written in, `age` tries after it, `k` of those there is room for: on the page's colour
/// (`lying`) or over it.
pub(super) fn shades(lying: bool, age: usize, k: f32) -> (Color, Color) {
    match (lying, age) {
        (true, 0) => (acc(), on_acc()),
        (true, _) => (mix(shade_of(1.0), ink(), 0.24 - 0.16 * k), ink()),
        (false, 0) => (shade_of(1.0), on_shade(1.0)),
        (false, _) => (shade_of(0.52 - 0.34 * k), on_shade(0.52 - 0.34 * k)),
    }
}

/// A try standing among the last ones: its time, and what is said under it.
pub(super) struct Stood {
    pub value: Option<f64>,
    pub time: String,
    pub by: Option<String>,
}

/// The last `tries` standing in `r`, on `foot`, with room for `n` of them, each 8 points after the one before: the slower the higher, the newest at the right,
/// `g` of the way up. `colours`, from how many came since and the share of `n` it is: what it is filled with, and written in.
pub(super) fn stand(p: &egui::Painter, r: Rect, n: usize, foot: f32, tries: &[Stood], colours: impl Fn(usize, f32) -> (Color, Color), g: f32, a: f32) {
    let (lo, hi) = tries.iter().filter_map(|x| x.value).fold((f64::MAX, 0.0f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
    // How they compare: a fifth between the fastest and the slowest fills the room, less keeps them close.
    let hi = hi.max(lo * 1.2);
    let wide = r.width() / n as f32;
    for (i, x) in tries.iter().enumerate() {
        let age = tries.len() - 1 - i;
        let g = if age == 0 { g } else { 1.0 };
        let share = x.value.map_or(1.0, |v| 0.4 + 0.6 * ((v - lo) / (hi - lo).max(1.0)).clamp(0.0, 1.0) as f32);
        // As high at least as what is written in it, which a low one has in its middle.
        let least = if x.by.is_some() { 50.0 } else { 44.0 };
        let tall = (r.height() * share).max(least) * g;
        let right = r.right() - wide * age as f32;
        let step = Rect::from_min_max(pos2(right - wide + 8.0, (r.bottom() - tall).min(foot - least)), pos2(right, foot));
        // From what they stand on to the full colour, the older the fainter.
        let (fill, ink) = colours(age, age as f32 / n as f32);
        crate::surface::fill(p, step, step.width() / 2.0, fade(fill, a));
        let top = step.top() + ((step.height() - if x.by.is_some() { 33.0 } else { 18.0 }) / 2.0).min(13.0);
        crate::press::label_at(p, pos2(step.center().x, top), egui::Align2::CENTER_TOP, &x.time, (wide * 0.2).clamp(13.0, 17.0), 600, fade(ink, a * g));
        if let Some(by) = &x.by { crate::press::label_at(p, pos2(step.center().x, top + 18.0), egui::Align2::CENTER_TOP, by, 12.0, 500, fade(ink, 0.8 * a * g)); }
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
