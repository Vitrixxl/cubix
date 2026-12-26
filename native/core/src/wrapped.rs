//! A year told: what a person's solves of it come to, for the pages the profile opens on it at its end.
use crate::date::{self, Days};
use crate::puzzles::Context;
use crate::store::{Class, Solve, Store};
use crate::time::{best, rolling};
use std::collections::HashMap;

/// With fewer solves there is nothing to tell.
pub const LEAST: usize = 20;
/// How many times a step of the year's progress is made of, at least, and how many steps there are, at most.
const STEP: usize = 25;
const STEPS: usize = 10;

pub struct Year {
    pub year: i64,
    /// Every solve, a training's too, and the time the cube was in hand (ms).
    pub solves: usize,
    pub ms: u64,
    /// How many solves each day practised has, each month, each hour of the day.
    pub days: HashMap<i64, usize>,
    pub months: [usize; 12],
    pub hours: [usize; 24],
    /// The most days in a row: how many, the last one.
    pub streak: (usize, i64),
    /// The event timed the most.
    pub event: Option<Event>,
    /// The puzzles, by their ids, the most solved first.
    pub puzzles: Vec<(String, usize)>,
    /// The cases trained, by their ids: how many tries each, those of recognition too, the most first.
    pub cases: Vec<(String, usize)>,
}

/// An event over the year.
pub struct Event {
    pub context: Context,
    pub count: usize,
    pub best: Solve,
    /// The best averages of 5, 12 and 100.
    pub averages: [Option<f64>; 3],
    /// The usual time (the median) of each stretch of the year, as many solves in each, the first one first; none where
    /// there are too few. A time forgotten running does not weigh on it, as it would on a mean.
    pub steps: Vec<f64>,
}

/// The year to tell on a day: the one that ends from December on, until then the one before.
pub fn year_told(day: i64) -> i64 {
    let month = date::month_of(day);
    if month % 12 == 11 { month / 12 } else { month / 12 - 1 }
}

/// The longest run of days that follow one another: how many, the last one.
fn longest(days: &HashMap<i64, usize>) -> (usize, i64) {
    let mut days: Vec<i64> = days.keys().copied().collect();
    days.sort_unstable();
    let (mut run, mut most) = (0, (0, 0));
    for (i, d) in days.iter().enumerate() {
        run = if i > 0 && days[i - 1] == d - 1 { run + 1 } else { 1 };
        // The last of those as long.
        if run >= most.0 { most = (run, *d) }
    }
    most
}

fn median(times: &[f64]) -> f64 {
    let mut t = times.to_vec();
    t.sort_unstable_by(f64::total_cmp);
    (t[(t.len() - 1) / 2] + t[t.len() / 2]) / 2.0
}

fn most_first<K: Ord>(counts: HashMap<K, usize>) -> Vec<(K, usize)> {
    let mut all: Vec<(K, usize)> = counts.into_iter().collect();
    all.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    all
}

impl Year {
    /// What there is to tell of `year`; none with too few solves.
    pub fn of(store: &Store, year: i64) -> Option<Self> {
        let mut clock = Days::default();
        let mut out = Self { year, solves: 0, ms: 0, days: HashMap::new(), months: [0; 12], hours: [0; 24], streak: (0, 0), event: None, puzzles: vec![], cases: vec![] };
        let (mut events, mut puzzles, mut cases) = (HashMap::<Class, Vec<&Solve>>::new(), HashMap::<String, usize>::new(), HashMap::<String, usize>::new());
        for s in store.solves.iter() {
            let day = clock.of(s.at());
            let month = date::month_of(day);
            if month / 12 != year { continue }
            out.solves += 1;
            out.ms += s.time_ms;
            *out.days.entry(day).or_default() += 1;
            out.months[(month % 12) as usize] += 1;
            out.hours[clock.hour(s.at())] += 1;
            *puzzles.entry(s.puzzle_id.to_string()).or_default() += 1;
            match &s.case_id { Some(c) => *cases.entry(c.to_string()).or_default() += 1, None => events.entry(s.class()).or_default().push(s) }
        }
        if out.solves < LEAST { return None }
        for r in store.recognition.iter().filter(|r| date::month_of(date::day(r.at)) / 12 == year) {
            for x in &r.tries { *cases.entry(x.0.clone()).or_default() += 1 }
        }
        out.streak = longest(&out.days);
        (out.puzzles, out.cases) = (most_first(puzzles), most_first(cases));
        out.event = events.into_iter().max_by_key(|(c, list)| (list.len(), std::cmp::Reverse(c.context().label()))).and_then(|(c, list)| Event::of(c.context(), &list));
        Some(out)
    }

    /// The hour with the most solves.
    pub fn hour(&self) -> usize { (0..24).rev().max_by_key(|h| self.hours[*h]).unwrap_or(0) }

    /// The day with the most solves, and how many.
    pub fn fullest(&self) -> (i64, usize) { self.days.iter().map(|d| (*d.0, *d.1)).max_by_key(|d| (d.1, d.0)).unwrap_or((0, 0)) }
}

impl Event {
    fn of(context: Context, solves: &[&Solve]) -> Option<Self> {
        let values: Vec<Option<f64>> = solves.iter().map(|s| s.value()).collect();
        let first = solves.iter().filter(|s| s.value().is_some()).min_by(|a, b| a.value().unwrap_or(0.0).total_cmp(&b.value().unwrap_or(0.0)))?;
        let times: Vec<f64> = values.iter().flatten().copied().collect();
        let n = (times.len() / STEP).min(STEPS);
        let steps = if n < 2 { vec![] } else { (0..n).map(|i| median(&times[times.len() * i / n..times.len() * (i + 1) / n])).collect() };
        Some(Self { context, count: solves.len(), best: (*first).clone(), averages: [5, 12, 100].map(|n| best(&rolling(&values, n))), steps })
    }

    /// How far the usual time at the end of the year is from what it was at its start, in ms: under 0, it is faster.
    pub fn gained(&self) -> Option<f64> { Some(self.steps.last()? - self.steps.first()?) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::NewSolve;
    use crate::time::Penalty;

    /// Noon of a day of 2026 (0 for the first of January), wherever the tests run.
    fn noon(day: i64) -> i64 { date::day_start(first() + day) + 12 * 3_600_000 }
    fn first() -> i64 { date::day(date::parse("2026-01-01T12:00:00Z").unwrap()) }

    #[test]
    fn a_year_is_told_from_its_december_on() {
        assert_eq!([0, 333, 334, 364, 365].map(|d| year_told(first() + d)), [2025, 2025, 2026, 2026, 2026]);
    }

    #[test]
    fn tells_a_year() {
        let (mut store, c) = (Store::memory(), Context::new("333", "standard", "normal"));
        let add = |store: &mut Store, day: i64, ms: u64, case: Option<&str>| store.add(None, &c, NewSolve { time_ms: ms, at: Some(noon(day)), case_id: case.map(String::from), ..Default::default() });
        // The year before, faster, is not of it.
        add(&mut store, -3, 5000, None);
        // Thirty at 20 s in March, then thirty at 15 s over three days in a row, one of them forgotten running.
        for _ in 0..30 { add(&mut store, 60, 20_000, None); }
        for i in 0..30 { add(&mut store, 100 + i % 3, if i == 7 { 900_000 } else { 15_000 }, None); }
        for _ in 0..4 { add(&mut store, 102, 2000, Some("PLL T")); }
        let last = add(&mut store, 102, 9000, Some("PLL Ua"));
        store.set_penalty(last, Penalty::Dnf);
        // A recognition's tries are a case's as well, but no solves.
        store.recognition.push(crate::training::RecogSession { at: noon(102), tries: vec![("PLL T".into(), 1500, false)] });
        let y = Year::of(&store, 2026).unwrap();
        assert_eq!((y.solves, y.days.len(), y.streak), (65, 4, (3, first() + 102)));
        assert_eq!((y.months.iter().sum::<usize>(), y.months[2], y.months[3], y.hours[12]), (65, 30, 35, 65));
        assert_eq!((y.hour(), y.fullest()), (12, (first() + 60, 30)));
        assert_eq!(y.cases, [("PLL T".to_string(), 5), ("PLL Ua".to_string(), 1)]);
        let e = y.event.unwrap();
        assert_eq!((e.count, e.best.time_ms, e.averages[0], e.averages[2]), (60, 15_000, Some(15_000.0), None));
        assert_eq!((e.steps.clone(), e.gained()), (vec![20_000.0, 15_000.0], Some(-5000.0)));
        assert!(Year::of(&store, 2025).is_none());
    }
}
