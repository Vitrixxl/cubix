//! The training's figures (src/client/lib/trainingPicks.ts): each case's attempts, its pace, when it is due again
//! (spaced repetition), and the learned cases slower than their set's usual.
use crate::rows::{Rows, Word};
use crate::store::{Solve, Store};
use crate::time::{best, last_average, mean};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct CaseStats {
    pub count: usize,
    pub best: Option<f64>,
    pub mean: Option<f64>,
    pub ao5: Option<f64>,
    pub ao12: Option<f64>,
    pub last: Option<f64>,
    pub last_at: Option<i64>,
    /// When it is due for review (ms since 1970).
    pub due: i64,
}

/// Days until a case done well when due comes back, box after box.
const REVIEW_DAYS: [i64; 7] = [1, 3, 7, 14, 30, 60, 120];
const PACE: usize = 12;

/// When a case is due again, replayed from its attempts in order (None: a DNF). Done well when due (no DNF, at most a
/// fifth slower than its pace), it moves up a box; done badly, back to the first, due at once. Never trained: due.
pub fn due(attempts: &[(Option<f64>, i64)]) -> i64 {
    let mut box_ = 0usize;
    let mut due = i64::MIN;
    let mut recent: Vec<f64> = vec![];
    for &(time, at) in attempts {
        let pace = if recent.is_empty() { f64::INFINITY } else { recent.iter().sum::<f64>() / recent.len() as f64 };
        if at >= due {
            match time {
                Some(t) if t <= pace * 1.2 => {
                    let day = crate::date::day(at);
                    let start = crate::date::day_start(day + REVIEW_DAYS[box_.min(REVIEW_DAYS.len() - 1)]);
                    box_ += 1;
                    due = start;
                }
                _ => {
                    box_ = 0;
                    due = at;
                }
            }
        }
        if let Some(t) = time {
            recent.push(t);
            if recent.len() > PACE { recent.remove(0); }
        }
    }
    if due == i64::MIN { 0 } else { due }
}

/// Every trained case's figures, from the training solves (standard mode). Kept from one time to the next, only the cases
/// tried since are worked out again.
#[derive(Clone, Default)]
pub struct Stats {
    of: HashMap<String, CaseStats>,
    /// The solves they are the figures of.
    solves: Rows<Solve>,
}

impl std::ops::Deref for Stats {
    type Target = HashMap<String, CaseStats>;
    fn deref(&self) -> &Self::Target { &self.of }
}

impl Stats {
    pub fn fresh(&self, store: &Store) -> bool { self.solves.version() == store.solves.version() }

    pub fn refresh(&mut self, store: &Store) {
        if self.fresh(store) { return }
        let (now, before) = store.solves.changes(&self.solves);
        let mut cases: Vec<Word> = now.into_iter().chain(before).filter_map(|s| s.case_id).collect();
        cases.sort_unstable();
        cases.dedup();
        if cases.len() > 40 { self.of = stats(store) } else {
            for c in cases { match stats_on(store, &c) { Some(s) => { self.of.insert(c.to_string(), s); } None => { self.of.remove(&*c); } } }
        }
        self.solves = store.solves.clone();
    }
}

fn figures(attempts: &[(Option<f64>, i64)]) -> CaseStats {
    let values: Vec<Option<f64>> = attempts.iter().map(|a| a.0).collect();
    CaseStats { count: values.len(), best: best(&values), mean: mean(&values), ao5: last_average(&values, 5), ao12: last_average(&values, 12), last: values.last().copied().flatten(), last_at: attempts.last().map(|a| a.1), due: due(attempts) }
}

/// A case's figures, None before its first try.
pub fn stats_on(store: &Store, case: &str) -> Option<CaseStats> {
    let attempts: Vec<(Option<f64>, i64)> = store.solves_on(case).map(|s| (s.value(), s.at())).collect();
    (!attempts.is_empty()).then(|| figures(&attempts))
}

/// Every trained case's figures.
pub fn stats(store: &Store) -> HashMap<String, CaseStats> {
    let mut by: HashMap<Word, Vec<(Option<f64>, i64)>> = HashMap::new();
    let standard = Word::new("standard");
    for s in store.solves.iter().filter(|s| s.solve_mode == standard) {
        if let Some(c) = s.case_id { by.entry(c).or_default().push((s.value(), s.at())) }
    }
    by.into_iter().map(|(id, attempts)| (id.to_string(), figures(&attempts))).collect()
}

/// The learned cases due for review now, in catalogue order.
pub fn due_cases(store: &Store, stats: &HashMap<String, CaseStats>, now: i64) -> Vec<String> {
    let cat = crate::catalog::catalog();
    let mut due: Vec<usize> = store.learned.keys().filter(|id| stats.get(*id).map_or(0, |s| s.due) <= now).filter_map(|id| cat.place(id)).collect();
    due.sort_unstable();
    due.into_iter().map(|i| cat.cases[i].id.clone()).collect()
}

/// The learned cases trained at least three times and slower than their set's usual, the slowest against it first:
/// (case, its mean, the set's usual).
pub fn recommend(store: &Store, stats: &HashMap<String, CaseStats>, limit: usize) -> Vec<(String, f64, f64)> {
    let cat = crate::catalog::catalog();
    let mut by_set: HashMap<&str, Vec<(&str, f64)>> = HashMap::new();
    for (id, s) in stats {
        if !store.is_learned(id) || s.count < 3 { continue }
        let (Some(c), Some(m)) = (cat.case(id), s.mean) else { continue };
        by_set.entry(c.set.as_str()).or_default().push((id.as_str(), m));
    }
    let mut out = vec![];
    for list in by_set.values() {
        if list.len() < 2 { continue }
        let usual = list.iter().map(|r| r.1).sum::<f64>() / list.len() as f64;
        out.extend(list.iter().filter(|r| r.1 > usual).map(|r| (r.0.to_string(), r.1, usual)));
    }
    out.sort_by(|a, b| (b.1 / b.2).total_cmp(&(a.1 / a.2)));
    out.truncate(limit);
    out
}

/// A recognition try: the case, how long it took (ms), whether it was missed: its seconds ran out, or it was said so.
pub type RecogTry = (String, u64, bool);

/// A recognition session, kept once a case of it is done.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecogSession {
    /// When it began (ms since 1970).
    pub at: i64,
    pub tries: Vec<RecogTry>,
}

impl crate::rows::Row for RecogSession {
    type Id = i64;
    type Digest = ();
    fn id(&self) -> i64 { self.at }
    fn digest(_: &[Self]) {}
}

/// How many of a case's last tries say how fast it usually goes.
const USUAL: usize = 5;

/// Each case's last tries over `sessions`, the newest first.
fn recent<'a>(sessions: impl DoubleEndedIterator<Item = &'a RecogSession>) -> HashMap<&'a str, Vec<&'a RecogTry>> {
    let mut by: HashMap<&str, Vec<&RecogTry>> = HashMap::new();
    for x in sessions.rev().flat_map(|s| s.tries.iter().rev()) {
        let kept = by.entry(&x.0).or_default();
        if kept.len() < USUAL { kept.push(x) }
    }
    by
}

/// How a puzzle's cases go now: each one's last tries.
pub fn recog_now<'a>(sessions: impl DoubleEndedIterator<Item = &'a RecogSession>, puzzle: &str) -> Vec<RecogTry> {
    let mut by: Vec<_> = recent(sessions).into_iter().filter(|(id, _)| crate::catalog::catalog().case(id).is_some_and(|c| c.puzzle() == puzzle)).collect();
    by.sort_unstable_by_key(|k| k.0);
    by.into_iter().flat_map(|(_, tries)| tries.into_iter().cloned()).collect()
}

/// The mean of each of the last sessions over the cases kept by `of`, oldest first; those with less than three of
/// them say too little and are left out.
pub fn recog_curve<'a>(sessions: impl DoubleEndedIterator<Item = &'a RecogSession>, of: impl Fn(&crate::catalog::Case) -> bool) -> Vec<Option<f64>> {
    let mut out: Vec<Option<f64>> = sessions.rev().filter_map(|s| {
        let times: Vec<Option<f64>> = s.tries.iter().filter(|x| crate::catalog::catalog().case(&x.0).is_some_and(&of)).map(|x| Some(x.1 as f64)).collect();
        (times.len() >= 3).then(|| mean(&times))
    }).take(30).collect();
    out.reverse();
    out
}

/// The mean of each of the last sessions as `recog_curve` has them, `most` of them, with when it began; oldest first.
pub fn recog_past<'a>(sessions: impl DoubleEndedIterator<Item = &'a RecogSession>, most: usize, of: impl Fn(&crate::catalog::Case) -> bool) -> Vec<(i64, f64)> {
    let mut out: Vec<(i64, f64)> = sessions.rev().filter_map(|s| Some((s.at, recog_curve(std::iter::once(s), &of).first().copied()??))).take(most).collect();
    out.reverse();
    out
}

/// A case that stands out of some tries: how long it took (ms), and whether it was missed.
#[derive(Clone, Copy, Debug)]
pub struct Weak {
    pub case: &'static crate::catalog::Case,
    pub ms: f64,
    pub missed: bool,
}

/// The cases to work on after some tries, `most` of them: those missed, then those well over what the others take, the
/// slowest first; and how long the others take. None where nothing stands out.
pub fn weak(tries: &[RecogTry], most: usize) -> (Vec<Weak>, f64) {
    let mut all = each(tries);
    all.sort_by(|a, b| a.ms.total_cmp(&b.ms));
    let Some(usual) = all.get(all.len() / 2).map(|w| w.ms) else { return (vec![], 0.0) };
    let (mut weak, others): (Vec<Weak>, Vec<Weak>) = all.into_iter().partition(|w| w.missed || w.ms > usual * 1.3);
    if others.is_empty() && weak.len() < 2 { return (vec![], usual) }
    weak.sort_by(slowest);
    weak.truncate(most);
    (weak, if others.is_empty() { 0.0 } else { others.iter().map(|w| w.ms).sum::<f64>() / others.len() as f64 })
}

/// Those missed, then the slowest.
fn slowest(a: &Weak, b: &Weak) -> std::cmp::Ordering { b.missed.cmp(&a.missed).then(b.ms.total_cmp(&a.ms)) }

/// Each case of some tries, with how long it took on average and whether it was missed: those first, then the slowest.
pub fn each(tries: &[RecogTry]) -> Vec<Weak> {
    let mut cases: Vec<(Weak, f64)> = vec![];
    for (id, ms, missed) in tries {
        let Some(case) = crate::catalog::catalog().case(id) else { continue };
        match cases.iter_mut().find(|k| k.0.case.id == case.id) {
            Some((w, n)) => { w.ms += *ms as f64; w.missed |= missed; *n += 1.0 }
            None => cases.push((Weak { case, ms: *ms as f64, missed: *missed }, 1.0)),
        }
    }
    let mut all: Vec<Weak> = cases.into_iter().map(|(w, n)| Weak { ms: w.ms / n, ..w }).collect();
    all.sort_by(slowest);
    all
}

/// How long each case usually takes to be recognised now (ms): the mean of its last tries.
pub fn recog_usual<'a>(sessions: impl DoubleEndedIterator<Item = &'a RecogSession>) -> HashMap<&'a str, f64> {
    recent(sessions).into_iter().map(|(id, v)| (id, v.iter().map(|k| k.1 as f64).sum::<f64>() / v.len() as f64)).collect()
}

/// What each try gained (negative) or lost (ms) against how fast its case usually went before: the cases met for the
/// first time say nothing.
pub fn recog_changes<'a, 'b>(before: impl DoubleEndedIterator<Item = &'b RecogSession>, tries: &'a [RecogTry]) -> Vec<(&'a str, f64)> {
    let usual = recog_usual(before);
    tries.iter().filter_map(|x| usual.get(x.0.as_str()).map(|m| (x.0.as_str(), x.1 as f64 - m))).collect()
}

/// A recognition session's figures. A case whose seconds ran out counts for those seconds.
pub struct Recognition {
    pub count: usize,
    /// How many were missed, or ran out of time.
    pub out: usize,
    pub mean: f64,
    pub median: f64,
    pub best: f64,
    pub worst: f64,
    pub deviation: f64,
    /// The groups seen (set, group), their mean and number of tries, the fastest first.
    pub groups: Vec<(&'static str, &'static str, f64, usize)>,
    /// The cases slower than the session's mean, their own and number of tries, the slowest first.
    pub slow: Vec<(&'static crate::catalog::Case, f64, usize)>,
}

/// The figures of a recognition session's tries. None without a try.
pub fn recognition(tries: &[RecogTry]) -> Option<Recognition> {
    if tries.is_empty() { return None }
    let mut times: Vec<f64> = tries.iter().map(|x| x.1 as f64).collect();
    times.sort_by(f64::total_cmp);
    let n = times.len();
    let mean_of = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let mean = mean_of(&times);
    let mut groups: Vec<(&str, &str, Vec<f64>)> = vec![];
    let mut cases: Vec<(&crate::catalog::Case, Vec<f64>)> = vec![];
    for (id, ms, _) in tries {
        let Some(c) = crate::catalog::catalog().case(id) else { continue };
        match groups.iter_mut().find(|g| g.0 == c.set && g.1 == c.group) { Some(g) => g.2.push(*ms as f64), None => groups.push((&c.set, &c.group, vec![*ms as f64])) }
        match cases.iter_mut().find(|k| k.0.id == c.id) { Some(k) => k.1.push(*ms as f64), None => cases.push((c, vec![*ms as f64])) }
    }
    let mut groups: Vec<_> = groups.into_iter().map(|(set, group, v)| (set, group, mean_of(&v), v.len())).collect();
    groups.sort_by(|a, b| a.2.total_cmp(&b.2));
    let mut slow: Vec<_> = cases.into_iter().map(|(c, v)| (c, mean_of(&v), v.len())).filter(|k| k.1 > mean).collect();
    slow.sort_by(|a, b| b.1.total_cmp(&a.1));
    Some(Recognition {
        count: n,
        out: tries.iter().filter(|x| x.2).count(),
        mean,
        median: (times[(n - 1) / 2] + times[n / 2]) / 2.0,
        best: times[0],
        worst: times[n - 1],
        deviation: (times.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n as f64).sqrt(),
        groups,
        slow,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn spaces_reviews() {
        let day = 86_400_000;
        let t0 = 1_790_000_000_000;
        assert_eq!(super::due(&[]), 0);
        // Done well: due a day later at the earliest, then three days after that.
        let one = super::due(&[(Some(2000.0), t0)]);
        assert!(one > t0 && one <= t0 + day);
        let two = super::due(&[(Some(2000.0), t0), (Some(1900.0), one + 1000)]);
        assert!(two > one + 2 * day && two <= one + 3 * day + 1000);
        // A DNF when due: due again at once.
        assert_eq!(super::due(&[(Some(2000.0), t0), (None, one + 5)]), one + 5);
    }

    /// Kept from try to try, the figures are those worked out from nothing.
    #[test]
    fn figures_follow_the_tries() {
        use crate::store::{NewSolve, Store};
        use crate::time::Penalty;
        let (mut store, mut kept, mut rng) = (Store::memory(), super::Stats::default(), crate::Rng::new(11));
        let c = crate::puzzles::Context::new("333", "standard", "case");
        for i in 0..900i64 {
            let case = format!("PLL {}", rng.below(60));
            let id = store.add(None, &c, NewSolve { time_ms: 900 + rng.below(3000) as u64, penalty: if rng.below(9) == 0 { Penalty::Dnf } else { Penalty::None }, case_id: (i % 7 > 0).then_some(case), at: Some(1_700_000_000_000 + i * 9_000_000), ..Default::default() });
            match rng.below(12) { 0 => { store.remove(id - rng.below(20) as i64 * -1); } 1 => store.set_penalty(id, Penalty::Plus2), _ => {} }
            if i % 3 == 0 {
                kept.refresh(&store);
                let all = super::stats(&store);
                assert_eq!(kept.len(), all.len());
                for (id, s) in &all { assert_eq!(format!("{s:?}"), format!("{:?}", kept[id])) }
            }
        }
    }

    #[test]
    fn lists_the_learned_cases_due_in_catalogue_order() {
        let mut store = crate::store::Store::memory();
        // "OLL 10" sorts before "OLL 9" by name, after it in the catalogue.
        for id in ["PLL T", "OLL 10", "OLL 9", "OLL 21", "not a case"] {
            store.set_learned(id, true, vec![]);
        }
        let mut stats = std::collections::HashMap::new();
        stats.insert("OLL 21".to_string(), super::CaseStats { due: i64::MAX, ..Default::default() });
        assert_eq!(super::due_cases(&store, &stats, 1), ["OLL 9", "OLL 10", "PLL T"]);
    }

    #[test]
    fn follows_recognition_from_session_to_session() {
        use super::{RecogSession, recog_changes, recog_curve, recog_now};
        let session = |list: &[(&str, u64)]| RecogSession { at: 0, tries: list.iter().map(|x| (x.0.to_string(), x.1, false)).collect() };
        // Seven old tries of a case: only its last five say how fast it goes.
        let past = [session(&[("PLL T", 90_000), ("PLL T", 90_000)]), session(&[("PLL T", 4000), ("PLL T", 4000), ("PLL T", 4000)]), session(&[("PLL T", 4000), ("PLL T", 4000), ("OLL 21", 1000)])];
        let now = session(&[("PLL T", 3000), ("OLL 21", 1500), ("OLL 22", 9000)]);
        assert_eq!(recog_changes(past.iter(), &now.tries), [("PLL T", -1000.0), ("OLL 21", 500.0)]);
        assert_eq!(recog_now(past.iter(), "333").len(), 6);
        assert!(recog_now(past.iter(), "222").is_empty());
        // The first has too few tries; the last too few of the set asked for.
        assert_eq!(recog_curve(past.iter(), |c| c.stage == "PLL"), [Some(4000.0)]);
        assert_eq!(recog_curve(past.iter(), |_| true), [Some(4000.0), Some(3000.0)]);
    }

    #[test]
    fn what_stands_out_is_what_to_work_on() {
        let of = |id: &str, ms, out| (id.to_string(), ms, out);
        let tries = [of("PLL T", 1000, false), of("PLL H", 1100, false), of("OLL 21", 1200, false), of("OLL 22", 3000, false), of("OLL 23", 5000, false), of("OLL 24", 900, true)];
        let (weak, others) = super::weak(&tries, 6);
        assert_eq!(weak.iter().map(|w| (w.case.id.as_str(), w.missed)).collect::<Vec<_>>(), [("OLL 24", true), ("OLL 23", false), ("OLL 22", false)]);
        assert_eq!(others, 1100.0);
        assert!(super::weak(&tries[..3], 6).0.is_empty() && super::weak(&[], 6).0.is_empty());
        let at = |at, ms| super::RecogSession { at, tries: vec![of("PLL T", ms, false); 3] };
        assert_eq!(super::recog_past([at(1, 1000), at(2, 2000), at(3, 3000)].iter(), 2, |_| true), [(2, 2000.0), (3, 3000.0)]);
    }

    #[test]
    fn sums_up_a_recognition_session() {
        assert!(super::recognition(&[]).is_none());
        let of = |id: &str, ms, out| (id.to_string(), ms, out);
        let r = super::recognition(&[of("PLL T", 1000, false), of("OLL 21", 2000, false), of("PLL T", 3000, false), of("OLL 21", 8000, true)]).unwrap();
        assert_eq!((r.count, r.out, r.mean, r.median, r.best, r.worst), (4, 1, 3500.0, 2500.0, 1000.0, 8000.0));
        assert_eq!(r.groups.iter().map(|g| (g.2, g.3)).collect::<Vec<_>>(), [(2000.0, 2), (5000.0, 2)]);
        assert_eq!(r.slow.iter().map(|k| (k.0.id.as_str(), k.1)).collect::<Vec<_>>(), [("OLL 21", 5000.0)]);
    }
}
