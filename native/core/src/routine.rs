//! The daily training: the modules chosen (learning new cases, recognition, an average, cross + 1), what each asks
//! for a day, how far today is, and the days it was all done in a row.
// ponytail: kept on this device only (the server's personal entries only take the profile); a synced table if the
// training must follow the account.
use crate::catalog::catalog;
use crate::store::Store;
use crate::time::{Penalty, average_of, effective};
use serde::{Deserialize, Serialize};

/// The modules, in the order they are done: their key and their name.
pub const MODULES: [(&str, &str); 4] = [("learn", "Learn new cases"), ("recog", "Recognition"), ("avg", "Average"), ("cross", "Cross + 1")];
/// Learning: the tries on the new cases alone, then the tries among the set's known cases.
pub const LEARN_ALONE: u32 = 10;
pub const LEARN_TRIES: u32 = 25;
/// Cross + 1: the moves it can ask for, and the perfect days in a row that add one.
pub const CROSS_MOVES: [u32; 4] = [4, 5, 6, 7];
pub const CROSS_DAYS: usize = 3;

/// What was done on one day.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    /// Learning: the tries done, and the cases being learned.
    pub learn: u32,
    pub learn_cases: Vec<String>,
    /// Recognition: the cards answered, those known, and the time spent on them (ms).
    pub recog: u32,
    pub recog_known: u32,
    pub recog_ms: u64,
    /// The average's times.
    pub avg: Vec<(u64, Penalty)>,
    /// Cross + 1: the states found, tried and asked for, and their number of moves.
    pub found: u32,
    pub tried: u32,
    pub cross_goal: u32,
    pub cross_moves: u32,
    /// The other modules (modules.rs): the tries done of each, or the seconds spent on it.
    pub modules: std::collections::BTreeMap<String, u32>,
    /// Every module chosen that day was done.
    pub full: bool,
}

impl Day {
    /// The day's average, once it has three times.
    pub fn average(&self) -> Option<f64> { average_of(&self.avg.iter().map(|&(ms, p)| effective(ms, p)).collect::<Vec<_>>()) }
}

fn number(store: &Store, key: &str, or: u32) -> u32 { store.settings.pref(key).and_then(|v| v.parse().ok()).unwrap_or(or) }

/// The modules chosen: the four of the day first, in the order they are done, then the others as they were added.
pub fn chosen(store: &Store) -> Vec<String> {
    let list: Vec<&str> = store.settings.pref("daily.modules").unwrap_or("").split(',').collect();
    MODULES.iter().map(|m| m.0).filter(|m| list.contains(m)).chain(list.iter().copied().filter(|m| crate::modules::exists(store, m))).map(String::from).collect()
}

/// Whether a module is in the daily training.
pub fn in_daily(store: &Store, module: &str) -> bool { store.settings.pref("daily.modules").unwrap_or("").split(',').any(|m| m == module) }

/// A module's name.
pub fn name(store: &Store, module: &str) -> String { MODULES.iter().find(|m| m.0 == module).map(|m| crate::i18n::t(m.1)).or_else(|| crate::modules::find(store, module).map(|m| m.title())).unwrap_or_default() }

/// So much more of a module done today, or less: a try deleted.
pub fn add(store: &mut Store, module: &str, by: i32) {
    let n = today_mut(store).modules.entry(module.into()).or_default();
    *n = n.saturating_add_signed(by);
    settle(store);
}

pub fn toggle(store: &mut Store, module: &str) {
    let mut list: Vec<String> = store.settings.pref("daily.modules").unwrap_or("").split(',').filter(|m| !m.is_empty()).map(String::from).collect();
    if list.iter().any(|m| m == module) { list.retain(|m| m != module) } else { list.push(module.into()) }
    store.settings.set_pref("daily.modules", list.join(","));
    settle(store);
}

/// Recognition's daily amount: so many minutes (true) or so many cases.
pub fn recog_goal(store: &Store) -> (bool, u32) {
    let v = store.settings.pref("daily.recog.goal").unwrap_or("c20");
    (v.starts_with('m'), v[1..].parse().unwrap_or(20))
}
/// The sets recognition draws from (none: the app chooses).
pub fn recog_sets(store: &Store) -> Vec<String> { store.settings.pref("daily.recog.sets").unwrap_or("").split(',').filter(|s| !s.is_empty()).map(String::from).collect() }
/// The sets the training setup chose to learn on a puzzle, in order; None until it was set up there.
pub fn plan(store: &Store, puzzle: &str) -> Option<Vec<String>> { store.settings.pref(&format!("training.plan.{puzzle}")).map(|v| v.split(',').filter(|s| !s.is_empty()).map(String::from).collect()) }
pub fn avg_n(store: &Store) -> u32 { number(store, "daily.avg.n", 5) }
pub fn cross_count(store: &Store) -> u32 { number(store, "daily.cross.count", 5) }
pub fn cross_moves(store: &Store) -> u32 { number(store, "daily.cross.moves", 5).clamp(CROSS_MOVES[0], CROSS_MOVES[3]) }

pub fn today(store: &Store) -> Day { store.routine.get(&crate::date::today()).cloned().unwrap_or_default() }
pub fn today_mut(store: &mut Store) -> &mut Day { store.routine.entry(crate::date::today()).or_default() }

/// How far a module is today, and what it asks for (recognition by the minute counts seconds).
pub fn progress(store: &Store, module: &str) -> (u32, u32) {
    let d = today(store);
    match module {
        "learn" => (d.learn, LEARN_TRIES),
        "recog" => match recog_goal(store) {
            (true, n) => ((d.recog_ms / 1000) as u32, n * 60),
            (false, n) => (d.recog, n),
        },
        "avg" => (d.avg.len() as u32, avg_n(store)),
        "cross" => (d.tried, cross_count(store)),
        _ => (d.modules.get(module).copied().unwrap_or(0), crate::modules::find(store, module).map_or(1, |m| m.amount())),
    }
}

pub fn done(store: &Store, module: &str) -> bool { let (n, of) = progress(store, module); n >= of }

/// The first module chosen that is not done today.
pub fn next(store: &Store) -> Option<String> { chosen(store).into_iter().find(|m| !done(store, m)) }

/// Says whether today is complete, after anything changed.
pub fn settle(store: &mut Store) {
    let full = !chosen(store).is_empty() && next(store).is_none();
    if full || store.routine.contains_key(&crate::date::today()) { today_mut(store).full = full }
}

/// The days the training was done in full in a row (today or yesterday counts as current), and the longest run.
pub fn streak(store: &Store) -> (u32, u32) { crate::achievements::runs(store.routine.iter().filter(|(_, d)| d.full).map(|(day, _)| *day).collect()) }

/// The set new cases are learned in: the one chosen while it has some left, else the plan's first set under way, then
/// its first set left, else the puzzle's first set under way, then its first set left.
pub fn learn_set(store: &Store, puzzle: &str) -> Option<String> {
    let cat = catalog();
    let open = |set: &str| cat.cases_of_set(set).any(|c| !store.is_learned(&c.id));
    let begun = |set: &str| cat.cases_of_set(set).any(|c| store.is_learned(&c.id));
    let plan = plan(store, puzzle).unwrap_or_default();
    store.settings.pref("daily.learn.set").filter(|s| open(s)).map(String::from)
        .or_else(|| plan.iter().find(|s| open(s) && begun(s)).or_else(|| plan.iter().find(|s| open(s))).cloned())
        .or_else(|| cat.sets_of(puzzle).find(|s| open(&s.id) && begun(&s.id)).map(|s| s.id.clone()))
        .or_else(|| cat.sets_of(puzzle).find(|s| open(&s.id)).map(|s| s.id.clone()))
}

/// The cases learned today, drawn once for the day: two unknown cases of one group of the `learn_set`.
pub fn learn_cases(store: &mut Store, puzzle: &str) -> Vec<String> {
    let (cat, d) = (catalog(), today(store));
    // Those of another puzzle are drawn again, unless they were begun.
    if d.learn_cases.first().and_then(|c| cat.case(c)).is_some_and(|c| d.learn > 0 || c.puzzle() == puzzle) { return d.learn_cases }
    let set = learn_set(store, puzzle);
    let Some(set) = set else { return vec![] };
    let cases: Vec<String> = cat.groups(&set).into_iter().map(|(_, cases)| cases.into_iter().filter(|c| !store.is_learned(&c.id)).take(2).map(|c| c.id.clone()).collect::<Vec<_>>()).find(|g| !g.is_empty()).unwrap_or_default();
    today_mut(store).learn_cases = cases.clone();
    cases
}

/// What a learning try draws from: the new cases alone at first, then the set's known cases with them, the new ones
/// three times as likely.
pub fn learn_pool(store: &Store) -> Vec<String> {
    let d = today(store);
    if d.learn < LEARN_ALONE { return d.learn_cases }
    let Some(set) = d.learn_cases.first().and_then(|c| catalog().case(c)).map(|c| c.set.clone()) else { return vec![] };
    let mut pool: Vec<String> = catalog().cases_of_set(&set).filter(|c| store.is_learned(&c.id) && !d.learn_cases.contains(&c.id)).map(|c| c.id.clone()).collect();
    for _ in 0..3 { pool.extend(d.learn_cases.iter().cloned()) }
    pool
}

/// A learning try done: at the last one the new cases are learned. Says whether the module is over.
pub fn learn_tried(store: &mut Store) -> bool {
    let d = today_mut(store);
    d.learn += 1;
    let (n, cases) = (d.learn, d.learn_cases.clone());
    if n == LEARN_TRIES {
        for c in cases {
            let algs = store.learned.get(&c).cloned().unwrap_or_default();
            store.set_learned(&c, true, algs);
        }
    }
    settle(store);
    n >= LEARN_TRIES
}

/// A learning try deleted, given back; not once the cases are learned.
pub fn learn_untried(store: &mut Store) {
    let d = today_mut(store);
    if d.learn < LEARN_TRIES { d.learn = d.learn.saturating_sub(1) }
}

/// The cases recognition shows: those of the sets chosen, else the learned ones, else the plan's first set, else the
/// puzzle's.
pub fn recog_pool(store: &Store, puzzle: &str) -> Vec<String> {
    let cat = catalog();
    let sets = recog_sets(store);
    let of_sets: Vec<String> = cat.cases.iter().filter(|c| sets.contains(&c.set) && c.puzzle() == puzzle).map(|c| c.id.clone()).collect();
    if !of_sets.is_empty() { return of_sets }
    let learned: Vec<String> = cat.cases.iter().filter(|c| c.puzzle() == puzzle && store.is_learned(&c.id)).map(|c| c.id.clone()).collect();
    if !learned.is_empty() { return learned }
    let first = plan(store, puzzle).and_then(|p| p.into_iter().next()).or_else(|| cat.sets_of(puzzle).next().map(|s| s.id.clone()));
    first.map_or_else(Vec::new, |s| cat.cases_of_set(&s).map(|c| c.id.clone()).collect())
}

/// A cross + 1 answered. At the day's last one, if the last days it was done were all perfect at this number of
/// moves, it asks for one more from now on: returns that number.
pub fn cross_answered(store: &mut Store, found: bool) -> Option<u32> {
    let (moves, count) = (cross_moves(store), cross_count(store));
    let d = today_mut(store);
    d.tried += 1;
    d.found += found as u32;
    (d.cross_goal, d.cross_moves) = (count, moves);
    let ended = d.tried == count;
    settle(store);
    let perfect = store.routine.values().rev().filter(|d| d.tried > 0).take(CROSS_DAYS).filter(|d| d.cross_moves == moves && d.tried >= d.cross_goal && d.found == d.tried).count();
    if !ended || perfect < CROSS_DAYS || moves >= CROSS_MOVES[3] { return None }
    store.settings.set_pref("daily.cross.moves", (moves + 1).to_string());
    Some(moves + 1)
}

/// The day's average beside those before: yesterday's, and the mean of the last 7 and 30 days'.
pub fn evolution(store: &Store) -> [Option<f64>; 3] {
    let today = crate::date::today();
    let over = |days: i64| crate::time::mean(&store.routine.range(today - days..today).map(|(_, d)| d.average()).collect::<Vec<_>>());
    [over(1), over(7), over(30)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_of_training() {
        let mut s = Store::memory();
        let now = crate::date::today();
        toggle(&mut s, "cross");
        toggle(&mut s, "avg");
        assert_eq!(chosen(&s), ["avg", "cross"]);
        assert_eq!(next(&s).as_deref(), Some("avg"));
        // Two perfect days before today, at five moves.
        for back in [2, 1] {
            s.routine.insert(now - back, Day { found: 5, tried: 5, cross_goal: 5, cross_moves: 5, avg: vec![(10_000, Penalty::None); 5], full: true, ..Day::default() });
        }
        for i in 0..5 {
            assert_eq!(cross_answered(&mut s, true), (i == 4).then_some(6));
        }
        assert_eq!(cross_moves(&s), 6);
        assert_eq!(next(&s).as_deref(), Some("avg"));
        for ms in [9000, 9000, 9000, 9000, 20_000] { today_mut(&mut s).avg.push((ms, Penalty::None)) }
        settle(&mut s);
        assert_eq!(today(&s).average(), Some(9000.0));
        assert_eq!(evolution(&s), [Some(10_000.0); 3]);
        assert_eq!(streak(&s), (3, 3));

        // Learning: two unknown cases of one group, alone, then among the set's known ones; learned at the end.
        let cases = learn_cases(&mut s, "333");
        assert_eq!(cases.len(), 2);
        let (a, b) = (catalog().case(&cases[0]).unwrap(), catalog().case(&cases[1]).unwrap());
        assert_eq!((&a.set, &a.group), (&b.set, &b.group));
        assert_eq!(learn_pool(&s), cases);
        for i in 1..=LEARN_TRIES { assert_eq!(learn_tried(&mut s), i == LEARN_TRIES) }
        // Done again, it is over at once.
        assert!(learn_tried(&mut s));
        assert_eq!(learn_pool(&s).len(), 6);
        assert!(s.is_learned(&cases[0]) && s.is_learned(&cases[1]));
        assert!(!recog_pool(&s, "333").is_empty());
        // Every number of moves the cross + 1 asks for can be drawn.
        let spec = crate::steps::spec("xcross").unwrap();
        for n in CROSS_MOVES { assert!(!crate::steps::scramble(spec, n, &mut crate::Rng::new(n as u64)).is_empty()) }
    }

    /// Another puzzle chosen: the day's cases are its own, unless they were begun.
    #[test]
    fn the_cases_learned_are_the_puzzle_s() {
        let mut s = Store::memory();
        let puzzle = |cases: &[String]| catalog().case(&cases[0]).unwrap().puzzle().to_string();
        assert_eq!(puzzle(&learn_cases(&mut s, "333")), "333");
        assert_eq!(puzzle(&learn_cases(&mut s, "222")), "222");
        learn_tried(&mut s);
        assert_eq!(puzzle(&learn_cases(&mut s, "333")), "222");
        learn_untried(&mut s);
        assert_eq!((today(&s).learn, puzzle(&learn_cases(&mut s, "333")).as_str()), (0, "333"));
    }
}
