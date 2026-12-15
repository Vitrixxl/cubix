//! The solving methods (src/shared/methods.ts, exported to data/methods.json by data/export-methods.ts): each step of
//! a method, its explanation, the catalogue's sets holding its cases and the algorithms the catalogue does not hold.
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Debug, Deserialize)]
pub struct MethodAlg {
    pub name: String,
    pub alg: String,
    #[serde(default)]
    pub alternatives: Vec<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub setup: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Step {
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub sets: Vec<String>,
    #[serde(default)]
    pub algs: Vec<MethodAlg>,
    #[serde(default)]
    pub mask: Option<String>,
    #[serde(default)]
    pub tips: Vec<String>,
    #[serde(default)]
    pub missing: Option<String>,
    #[serde(default)]
    pub train: Option<String>,
    #[serde(default)]
    pub help: Vec<MethodAlg>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Method {
    pub id: String,
    pub name: String,
    pub level: String,
    pub summary: String,
    pub steps: Vec<Step>,
}

#[derive(Deserialize)]
struct All {
    methods: HashMap<String, Vec<Method>>,
    bld: HashMap<String, Vec<Method>>,
}

fn all() -> &'static All {
    static A: OnceLock<All> = OnceLock::new();
    A.get_or_init(|| serde_json::from_str(include_str!("../data/methods.json")).expect("methods.json"))
}

/// The methods of a puzzle, then its blindfolded ones.
pub fn of(puzzle: &str) -> Vec<&'static Method> { all().methods.get(puzzle).into_iter().flatten().chain(all().bld.get(puzzle).into_iter().flatten()).collect() }

pub fn get(puzzle: &str, id: &str) -> Option<&'static Method> { of(puzzle).into_iter().find(|m| m.id == id) }

/// The methods a puzzle is solved with, sighted.
pub fn solving(puzzle: &str) -> Vec<&'static Method> { all().methods.get(puzzle).into_iter().flatten().collect() }

/// The catalogue's sets of a method, by its steps: each set a step names, with those of the same stage beside it in
/// the catalogue's order (2-Look OLL with OLL, F2L Advanced with F2L). A set belongs to the first step that has it;
/// steps without sets are left out.
pub fn sets(method: &'static Method, puzzle: &str) -> Vec<(&'static str, Vec<&'static crate::catalog::Set>)> {
    let cat = crate::catalog::catalog();
    let mut taken: Vec<&str> = vec![];
    let mut out = vec![];
    for step in &method.steps {
        let stages: Vec<&str> = step.sets.iter().filter_map(|id| cat.set(id)).map(|s| s.stage.as_str()).collect();
        let sets: Vec<&'static crate::catalog::Set> = cat.sets.iter().filter(|s| s.puzzle() == puzzle && (step.sets.contains(&s.id) || stages.contains(&s.stage.as_str())) && !taken.contains(&s.id.as_str())).collect();
        if sets.is_empty() { continue }
        taken.extend(sets.iter().map(|s| s.id.as_str()));
        out.push((step.title.as_str(), sets));
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn gathers_a_methods_sets_by_step() {
        let cfop = super::get("333", "cfop").unwrap();
        let sets: Vec<(&str, Vec<&str>)> = super::sets(cfop, "333").into_iter().map(|(step, sets)| (step, sets.into_iter().map(|s| s.id.as_str()).collect())).collect();
        assert_eq!(sets[0], ("F2L", vec!["f2l", "f2l-advanced", "f2l-expert"]));
        assert_eq!(sets[1], ("OLL", vec!["2look-oll", "oll"]));
        assert_eq!(sets[2], ("PLL", vec!["2look-pll", "pll"]));
        assert_eq!(sets[3].0, "Going further");
        assert!(sets[3].1.contains(&"zbls") && !sets[3].1.contains(&"oll"));
    }

    #[test]
    fn reads_the_methods() {
        let cfop = super::get("333", "cfop").unwrap();
        assert_eq!(cfop.steps[2].sets, ["oll"]);
        assert!(super::of("333").iter().any(|m| m.id == "m2"));
        for m in super::of("333") {
            for s in &m.steps {
                for set in &s.sets {
                    assert!(crate::catalog::catalog().set(set).is_some(), "{set}");
                }
            }
        }
    }
}
