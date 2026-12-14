//! The daily goals: how many solves, training tries and newly learned cases a day asks for, and how far today is.
// ponytail: the targets live in this device's prefs (the server's personal entries only take the profile); synced
// entries if goals must follow the account.
use crate::store::Store;

/// Each goal: its key, its name, and the step its target moves by.
pub const GOALS: [(&str, &str, u32); 3] = [("solves", "Solves", 5), ("training", "Training cases", 5), ("learned", "Cases learned", 1)];

/// What a goal asks for each day (0: no goal).
pub fn target(store: &Store, key: &str) -> u32 { store.settings.pref(&format!("goal.{key}")).and_then(|v| v.parse().ok()).unwrap_or(0) }

/// Moves a goal's target by `steps` of its own step.
pub fn step(store: &mut Store, key: &str, steps: i32) {
    let by = GOALS.iter().find(|g| g.0 == key).map_or(1, |g| g.2) as i32;
    let n = (target(store, key) as i32 + steps * by).clamp(0, 995);
    store.settings.set_pref(&format!("goal.{key}"), n.to_string());
}

/// Today's count for each goal, in their order.
pub fn today(store: &Store) -> [u32; 3] {
    let day = crate::date::today();
    let mut n = [0; 3];
    for s in store.solves.iter().rev().take_while(|s| crate::date::day(s.at()) == day) {
        n[s.case_id.is_some() as usize] += 1;
    }
    n[2] = store.learned_on.values().filter(|d| **d == day).count() as u32;
    n
}

/// The goals set and reached today.
pub fn met(store: &Store) -> [bool; 3] {
    let n = today(store);
    std::array::from_fn(|i| { let t = target(store, GOALS[i].0); t > 0 && n[i] >= t })
}

#[cfg(test)]
mod tests {
    use crate::store::{NewSolve, Store};

    #[test]
    fn counts_today() {
        let mut s = Store::memory();
        super::step(&mut s, "solves", 1);
        super::step(&mut s, "learned", 2);
        super::step(&mut s, "training", -1);
        assert_eq!((super::target(&s, "solves"), super::target(&s, "learned"), super::target(&s, "training")), (5, 2, 0));
        let c = s.settings.context.clone();
        for i in 0..6 {
            s.add(None, &c, NewSolve { time_ms: 9000, case_id: (i == 0).then(|| "OLL 27".into()), ..Default::default() });
        }
        s.add(None, &c, NewSolve { time_ms: 9000, at: Some(crate::store::now_ms() as i64 - 3 * 86_400_000), ..Default::default() });
        s.set_learned("OLL 27", true, vec![]);
        s.set_learned("OLL 27", true, vec![]);
        assert_eq!(super::today(&s), [5, 1, 1]);
        assert_eq!(super::met(&s), [true, false, false]);
        s.set_learned("OLL 27", false, vec![]);
        assert_eq!(super::today(&s)[2], 0);
    }
}
