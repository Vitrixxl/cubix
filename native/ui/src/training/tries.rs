//! What is trained, try after try: its last times, as the timer has its solves, with the averages they make and how far the
//! one told is from the one before it.
use super::*;
use crate::board::Time;
use qbix_core::time::{best, change, last_average, mean};
use std::rc::Rc;

/// A try: what it is known by among those of what is trained, its time (none for a DNF, a case whose seconds ran out, a
/// state missed), what is written of it, when it was.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Try {
    pub id: i64,
    pub value: Option<f64>,
    pub said: String,
    pub at: i64,
}

impl Try {
    fn of(s: &qbix_core::store::Solve) -> Self { Self { id: s.id, value: s.value(), said: crate::timer::fmt_solve_of(s), at: s.at() } }
    fn counted(id: usize, (ms, missed): (u64, bool), at: i64) -> Self { Self { id: id as i64, value: (!missed).then_some(ms as f64), said: if missed { "–".into() } else { fmt_solve(ms, Penalty::None) }, at } }
}

/// Times as they are written, each under its name.
pub(super) fn said(list: Vec<(String, Option<f64>)>) -> Vec<(String, String)> { list.into_iter().map(|(name, v)| (name, fmt_time(v))).collect() }

impl Page {
    /// Every try of what is trained now, the oldest first: of this case, of this step, the day's average so far, or the states
    /// planned and the memos of this training, which are not kept.
    pub(super) fn history(&self, ctx: &Ctx) -> Rc<Vec<Try>> {
        let (acts, case) = (self.acts(ctx), self.current.clone().unwrap_or_default());
        let planned = self.planned(ctx);
        let context = (acts == Kind::Steps && !planned).then(|| self.steps_context(ctx));
        self.tries_of.get(ctx, (acts, case.clone(), context.clone(), self.counts.len()), || match (acts, context) {
            _ if planned || acts == Kind::Blind => self.counts.iter().enumerate().map(|(i, &c)| Try::counted(i, c, 0)).collect(),
            (Kind::Average, _) => routine::today(&ctx.store).avg.iter().enumerate().map(|(i, &(ms, p))| Try { id: i as i64, value: qbix_core::time::effective(ms, p), said: fmt_solve(ms, p), at: 0 }).collect(),
            (_, Some(c)) => ctx.store.solves_in(&c).map(Try::of).collect(),
            (Kind::Recognition, _) => ctx.store.recognition.iter().flat_map(|s| s.tries.iter().map(|x| (s.at, x))).filter(|(_, x)| x.0 == case).enumerate().map(|(i, (at, x))| Try::counted(i, (x.1, x.2), at)).collect(),
            _ => ctx.store.solves_on(&case).map(Try::of).collect(),
        })
    }

    /// The place among `tries` of the one the panel tells: the one picked, else the one just made, else the last there was.
    pub(super) fn told(&self, tries: &[Try]) -> Option<usize> {
        let place = |id: Option<i64>| id.and_then(|id| tries.iter().rposition(|x| x.id == id));
        place(self.picked).or_else(|| place(self.last)).or_else(|| tries.len().checked_sub(1))
    }

    /// Whether the try told is one of this training's, to be judged: the others are only told.
    pub(super) fn judges(&self, ctx: &Ctx, told: &Try) -> bool { self.picked == Some(told.id) || self.acts(ctx) == Kind::Average || self.solves.contains(&told.id) }

    /// How far the try told is from the one before it that has a time, or when it was, said in the colour of what it is.
    pub(super) fn worth(&self, ctx: &Ctx, tries: &[Try], told: usize) -> (String, fn() -> Color) {
        let t = &tries[told];
        // One of another day: when it was.
        if t.at > 0 && !self.solves.contains(&t.id) && !(self.acts(ctx) == Kind::Recognition && self.revealed && self.picked.is_none()) { return (qbix_core::date::ago(t.at), ink2) }
        let before = tries[..told].iter().rev().find_map(|x| x.value);
        t.value.zip(before).map_or_else(|| (String::new(), ink3 as fn() -> Color), |(now, was)| { let (by, order) = change(now, was); (by, kit::change_colour(order)) })
    }

    /// The averages of what is trained, as they were at the try told: the day's beside the days before, else of five and of
    /// twelve, the best, the mean of all.
    pub(super) fn numbers(&self, ctx: &Ctx, tries: &[Try], told: Option<usize>) -> Vec<(String, String)> {
        let values: Vec<Option<f64>> = tries[..told.map_or(0, |i| i + 1)].iter().map(|x| x.value).collect();
        if self.acts(ctx) == Kind::Average {
            let [yesterday, week, _] = routine::evolution(&ctx.store);
            return said(vec![(format!("Ao{}", routine::avg_n(&ctx.store)), routine::today(&ctx.store).average()), (t("Yesterday"), yesterday), (t("Last 7 days"), week), (t("Best"), best(&values))]);
        }
        said(vec![("Ao5".into(), last_average(&values, 5)), ("Ao12".into(), last_average(&values, 12)), (t("Best"), best(&values)), (t("Mean"), mean(&values))])
    }

    /// The last tries' tabs, the colour on the one told.
    pub(super) fn follow_tabs(&self, ui: &Ui, ctx: &Ctx, tries: &[Try], told: Option<usize>, l: &crate::board::Row) {
        let shown = tries.iter().enumerate().rev().take(l.of).map(|(i, x)| Time::new(x.id, x.said.clone(), x.value, i.checked_sub(1).and_then(|i| tries[i].value), String::new())).collect();
        let place = told.map_or(0, |i| tries.len() - 1 - i);
        self.tabs.follow(ui, l, (self.acts(ctx), &self.current), shown, if place < l.of { place } else { 0 }, self.risen.get() < 0.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_tells_the_try_picked_or_the_last_one() {
        let mut p = Page::new(&Ctx::new(Default::default()));
        let tries: Vec<Try> = [900, 800, 700].into_iter().enumerate().map(|(i, ms)| Try::counted(i, (ms, i == 1), 0)).collect();
        assert_eq!((p.told(&[]), p.told(&tries)), (None, Some(2)));
        p.last = Some(1);
        assert_eq!(p.told(&tries), Some(1));
        p.picked = Some(0);
        assert_eq!(p.told(&tries), Some(0));
        // One picked that is not there any more is not told.
        p.picked = Some(9);
        assert_eq!(p.told(&tries), Some(1));
        assert_eq!((tries[1].value, tries[1].said.as_str()), (None, "–"));
        // Against the one before that has a time.
        let ctx = Ctx::new(Default::default());
        assert_eq!((p.worth(&ctx, &tries, 2).0, p.worth(&ctx, &tries, 0).0), (change(700.0, 900.0).0, String::new()));
    }
}
