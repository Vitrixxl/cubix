//! The training modules: what is trained, how, and how much of it before it ends. A few come with the app; the others
//! are made by the one who trains, every setting of the training theirs. A module that runs (or is being edited) lays
//! its settings over the training's own, which are found again untouched after it. A training made here is some of them,
//! run one after the other.
use crate::catalog::catalog;
use crate::store::Store;
use crate::training::CaseStats;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Module {
    pub id: String,
    pub name: String,
    /// "cases", "recognition", "steps" or "blind".
    pub kind: String,
    pub puzzle: String,
    /// Where its cases come from: "picked" (`cases`), or as they stand when it runs: "learned", "slowest", "due".
    pub from: String,
    pub cases: Vec<String>,
    /// How much of it ends it: tries, or minutes (0: until it is left).
    pub goal: u32,
    pub minutes: bool,
    /// The training's settings it runs with (`training.seconds`, `training.steps`…).
    pub prefs: BTreeMap<String, String>,
}

/// A training made here: modules, in the order they run (one may come back).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Training {
    pub id: String,
    pub name: String,
    pub modules: Vec<String>,
}

impl Training {
    pub fn new() -> Self { Self { id: format!("training:{}", crate::store::now_ms()), ..Self::default() } }
    /// Its modules as they are now.
    pub fn parts(&self, store: &Store) -> Vec<Module> { self.modules.iter().filter_map(|id| find(store, id)).collect() }
}

/// A module that comes with the app.
struct Ready {
    id: &'static str,
    name: &'static str,
    about: &'static str,
    kind: &'static str,
    /// "learned" or "slowest", else the set it is on (none for a kind without cases).
    from: &'static str,
    goal: u32,
    prefs: &'static [(&'static str, &'static str)],
}

const READY: [Ready; 11] = [
    Ready { id: "ready:weak", name: "Weak spots", about: "Your slowest learned cases", kind: "cases", from: "slowest", goal: 20, prefs: &[] },
    Ready { id: "ready:flash", name: "Flash recognition", about: "All your learned cases, 3 seconds each", kind: "recognition", from: "learned", goal: 30, prefs: &[("training.seconds", "3")] },
    Ready { id: "ready:f2l", name: "F2L drill", about: "The 41 pairs, the least practised first", kind: "cases", from: "f2l", goal: 20, prefs: &[("training.order", "least")] },
    Ready { id: "ready:oll", name: "OLL recognition", about: "The 57 cases from above, 4 seconds each", kind: "recognition", from: "oll", goal: 30, prefs: &[("training.seconds", "4"), ("training.view", "top")] },
    Ready { id: "ready:pll", name: "PLL recognition", about: "The 21 cases, 3 seconds each", kind: "recognition", from: "pll", goal: 21, prefs: &[("training.seconds", "3")] },
    Ready { id: "ready:pll-sprint", name: "PLL sprint", about: "The 21 cases against the clock, the least practised first", kind: "cases", from: "pll", goal: 21, prefs: &[("training.order", "least")] },
    Ready { id: "ready:cross", name: "Cross in the head", about: "Plan the whole cross before the first turn", kind: "steps", from: "", goal: 10, prefs: &[("training.steps", "cross-5"), ("training.check", "on")] },
    Ready { id: "ready:xcross", name: "XCross in the head", about: "Plan the cross and a first pair", kind: "steps", from: "", goal: 10, prefs: &[("training.steps", "xcross-5"), ("training.check", "on")] },
    Ready { id: "ready:eoline", name: "EOLine (ZZ)", about: "Orient the edges and place the line, timed", kind: "steps", from: "", goal: 10, prefs: &[("training.steps", "eoline-6")] },
    Ready { id: "ready:block", name: "First block (Roux)", about: "Build the first block, timed", kind: "steps", from: "", goal: 10, prefs: &[("training.steps", "fb-7")] },
    Ready { id: "ready:memo", name: "Blind memo", about: "Memorise a scramble, then check the letters", kind: "blind", from: "", goal: 5, prefs: &[] },
];

impl Ready {
    /// On every puzzle: those that only follow what is learned. The others are the 3×3's.
    fn any_puzzle(&self) -> bool { matches!(self.from, "learned" | "slowest") }
    fn module(&self, puzzle: &str) -> Module {
        let picked = !self.any_puzzle();
        // Every case of its set, learned or not.
        let all = picked.then_some(("training.pick", "all"));
        Module {
            id: self.id.into(),
            name: self.name.into(),
            kind: self.kind.into(),
            puzzle: if picked { "333" } else { puzzle }.into(),
            from: if picked { "picked" } else { self.from }.into(),
            cases: catalog().cases_of_set(self.from).map(|c| c.id.clone()).collect(),
            goal: self.goal,
            minutes: false,
            prefs: self.prefs.iter().copied().chain(all).map(|(k, v)| (k.into(), v.into())).collect(),
        }
    }
}

/// The modules that come with the app for a puzzle, and what each says of itself.
pub fn ready(puzzle: &str) -> Vec<(Module, &'static str)> { READY.iter().filter(|r| puzzle == "333" || r.any_puzzle()).map(|r| (r.module(puzzle), r.about)).collect() }

/// Whether a setting of the training is a module's own.
pub fn owns(key: &str) -> bool { key.starts_with("training.") && key != "training.kind" && !key.starts_with("training.plan") }

/// A module by its id: one of those made here, or that come with the app.
pub fn find(store: &Store, id: &str) -> Option<Module> {
    let puzzle = store.settings.pref("algs.puzzle").unwrap_or("333");
    store.settings.modules.iter().find(|m| m.id == id).cloned().or_else(|| READY.iter().find(|r| r.id == id).map(|r| r.module(puzzle)))
}

pub fn exists(store: &Store, id: &str) -> bool { READY.iter().any(|r| r.id == id) || store.settings.modules.iter().any(|m| m.id == id) }

impl Module {
    /// A new one, from nothing.
    pub fn new(puzzle: &str) -> Self {
        let prefs = [("training.pick", "all"), ("training.seconds", "4")].map(|(k, v)| (k.to_string(), v.to_string())).into();
        Self { id: fresh(), kind: "recognition".into(), puzzle: puzzle.into(), from: "learned".into(), goal: 20, prefs, ..Self::default() }
    }

    /// This one as a module of one's own: itself when it is, a copy to change when it came with the app.
    pub fn own(mut self) -> Self {
        if self.id.starts_with("ready:") {
            self.id = fresh();
            self.name = crate::i18n::t(&self.name);
        }
        self
    }

    /// Its name as shown: those that come with the app are translated.
    pub fn title(&self) -> String { if self.id.starts_with("ready:") { crate::i18n::t(&self.name) } else { self.name.clone() } }

    pub fn has_cases(&self) -> bool { matches!(self.kind.as_str(), "cases" | "recognition") }

    /// What ends it, in tries or in seconds; one try is enough of one without an end (for a day's training).
    pub fn amount(&self) -> u32 { if self.goal == 0 { 1 } else if self.minutes { self.goal * 60 } else { self.goal } }

    /// The cases it draws from now.
    pub fn pool(&self, store: &Store, stats: &HashMap<String, CaseStats>, now: i64) -> Vec<String> {
        let here = |id: &str| catalog().case(id).is_some_and(|c| c.puzzle() == self.puzzle);
        let learned = || catalog().cases.iter().filter(|c| c.puzzle() == self.puzzle && store.is_learned(&c.id)).map(|c| c.id.clone()).collect::<Vec<_>>();
        match self.from.as_str() {
            "learned" => learned(),
            // Too little trained to tell: all of them, which will.
            "slowest" => Some(crate::training::recommend(store, stats, usize::MAX).into_iter().map(|r| r.0).filter(|id| here(id)).take(8).collect::<Vec<_>>()).filter(|v| !v.is_empty()).unwrap_or_else(learned),
            "due" => crate::training::due_cases(store, stats, now).into_iter().filter(|id| here(id)).collect(),
            _ => {
                let all = self.prefs.get("training.pick").is_some_and(|v| v == "all");
                self.cases.iter().filter(|id| here(id) && (all || store.is_learned(id))).cloned().collect()
            }
        }
    }
}

fn fresh() -> String { format!("own:{}", crate::store::now_ms()) }

/// Keeps a module made or changed here.
pub fn save(store: &mut Store, module: Module) {
    let list = &mut store.settings.modules;
    match list.iter_mut().find(|m| m.id == module.id) { Some(m) => *m = module, None => list.push(module) }
}

/// Forgets a module, and takes it out of the daily training and of those made here.
pub fn remove(store: &mut Store, id: &str) {
    store.settings.modules.retain(|m| m.id != id);
    for t in &mut store.settings.trainings { t.modules.retain(|m| m != id) }
    if crate::routine::in_daily(store, id) { crate::routine::toggle(store, id) }
}

/// Keeps a training made or changed here.
pub fn save_training(store: &mut Store, training: Training) {
    let list = &mut store.settings.trainings;
    match list.iter_mut().find(|t| t.id == training.id) { Some(t) => *t = training, None => list.push(training) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_modules_can_run() {
        let store = Store::memory();
        for (m, _) in ready("333") {
            if m.from == "picked" && m.has_cases() { assert!(m.pool(&store, &HashMap::new(), 0).len() > 20, "{}", m.id) }
            if let Some(step) = m.prefs.get("training.steps") { assert!(crate::steps::of_type(step).is_some(), "{step}") }
        }
        assert_eq!(ready("222").len(), 2);
    }

    #[test]
    fn a_module_lays_its_settings_over_the_others() {
        let mut store = Store::memory();
        store.settings.set_pref("training.seconds", "8");
        store.settings.set_pref("training.view", "top");
        store.settings.module = Some(Module::new("333"));
        assert_eq!((store.settings.pref("training.seconds"), store.settings.pref("training.view")), (Some("4"), None));
        store.settings.set_pref("training.seconds", "2");
        store.settings.set_order("slowest");
        store.settings.set_picked(vec!["PLL T".into()]);
        let mut m = store.settings.module.take().unwrap();
        assert_eq!((store.settings.pref("training.seconds"), store.settings.order()), (Some("8"), "random"));
        assert!(store.settings.picked().is_empty());
        assert_eq!((m.prefs["training.seconds"].as_str(), m.prefs["training.order"].as_str()), ("2", "slowest"));
        // Kept, put in the daily training, trained, then forgotten.
        (m.from, m.goal) = ("picked".into(), 2);
        let id = m.id.clone();
        assert_eq!(m.pool(&store, &HashMap::new(), 0), ["PLL T"]);
        save(&mut store, m);
        crate::routine::toggle(&mut store, "avg");
        crate::routine::toggle(&mut store, &id);
        assert_eq!(crate::routine::chosen(&store), ["avg", &id]);
        crate::routine::add(&mut store, &id, 1);
        assert_eq!(crate::routine::progress(&store, &id), (1, 2));
        crate::routine::add(&mut store, &id, 1);
        assert!(crate::routine::done(&store, &id));
        remove(&mut store, &id);
        assert!(find(&store, &id).is_none());
        assert_eq!(crate::routine::chosen(&store), ["avg"]);
    }
}
