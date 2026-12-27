//! The algorithm catalogue (data/catalog.json): sets of cases for every puzzle, each case with the setup that shows
//! it and its algorithms.
use crate::i18n::said;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

/// What else data/catalog.json says of it is left out as the app is built (build.rs).
#[derive(Clone, Debug, Deserialize)]
pub struct Alg {
    pub alg: String,
    #[serde(default)]
    pub votes: Option<i32>,
    /// A video of it, on YouTube.
    #[serde(default)]
    pub youtube: Option<String>,
    #[serde(default)]
    #[serde(rename = "gen")]
    pub generator: Option<String>,
    /// The turn of the top to make before the algorithm, from the case as its setup shows it.
    #[serde(default)]
    pub pre_auf: Option<String>,
}

impl Alg {
    /// As the player reads it, its triggers in brackets: "(U) F (R U R' U') F'".
    pub fn display(&self) -> String {
        let alg = crate::alg::triggers(&self.alg);
        self.pre_auf.as_ref().map_or(alg.clone(), |p| format!("({p}) {alg}"))
    }
    /// As it is turned.
    pub fn executable(&self) -> String { self.pre_auf.as_ref().map_or_else(|| self.alg.clone(), |p| format!("{p} {}", self.alg)) }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Case {
    pub id: String,
    pub name: String,
    pub stage: String,
    pub set: String,
    pub set_label: String,
    pub group: String,
    #[serde(default)]
    pub subgroup: Option<String>,
    pub setup: String,
    #[serde(default, rename = "setups_alt")]
    pub setups_alt: Vec<String>,
    pub algorithms: Vec<Alg>,
    #[serde(default, rename = "puzzle_id")]
    puzzle_id: Option<String>,
    #[serde(default, rename = "cube_size")]
    cube_size: Option<usize>,
    #[serde(default)]
    pub probability: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    /// The catalogue's picture of a case of another puzzle.
    #[serde(default)]
    pub diagram: Option<String>,
}

const BRACKETS: [char; 4] = ['(', ')', '[', ']'];

/// Whether `text` holds `q` (in lower case already), its capitals aside, and its brackets where `q` has none. Asked of
/// every algorithm of a step at each letter of a search, it copies nothing.
fn holds(text: &str, q: &str) -> bool {
    let bare = !q.contains(BRACKETS);
    let read = |s: &str, q: &str| {
        let mut chars = s.chars().filter(|c| !bare || !BRACKETS.contains(c)).flat_map(char::to_lowercase);
        q.chars().all(|c| chars.next() == Some(c))
    };
    q.is_empty() || text.char_indices().any(|(i, _)| read(&text[i..], q))
}

impl Case {
    /// Whether its id, its name (in the interface's language too) or one of its algorithms holds `query` (brackets
    /// aside), case aside.
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        let moves = q.replace(BRACKETS, "");
        holds(&self.id, &q) || holds(&self.name, &q) || (moves.len() > 2 && self.algorithms.iter().any(|a| holds(&a.alg, &moves))) || (crate::i18n::language() != "en" && said(&self.name).to_lowercase().contains(&q))
    }

    /// The algorithm whose video is shown beside `alg`: itself, or the first of the case's that has one, when it has none.
    pub fn video(&self, alg: &str) -> Option<&Alg> {
        let filmed = || self.algorithms.iter().filter(|a| a.youtube.is_some());
        filmed().find(|a| a.executable() == alg).or_else(|| filmed().next())
    }

    pub fn puzzle(&self) -> &str { self.puzzle_id.as_deref().unwrap_or_else(|| cube(self.cube_size)) }
    pub fn size(&self) -> Option<usize> { if self.puzzle_id.is_some() { None } else { Some(self.cube_size.unwrap_or(3)) } }

    /// Ids built from the set ("Square-1 SHAPE 3") say less than the name.
    fn built(&self) -> bool { self.id != self.name && (self.id.strip_suffix(&self.name).is_some_and(|set| set.ends_with(' ')) || ["Square-1 ", "Pyraminx ", "Skewb ", "Megaminx "].iter().any(|p| self.id.starts_with(p))) }
    /// "OLL 21", "PLL T", or the name where the id is built.
    pub fn title(&self) -> &str { if self.built() { &self.name } else { &self.id } }
    /// The same in the interface's language.
    pub fn said(&self) -> String { said(self.title()) }
    /// "21", "T".
    pub fn short(&self) -> &str { if self.built() { &self.name } else { self.id.split_once(' ').map_or(&self.id, |(_, r)| r) } }
    /// The name beside the id ("H Shape"), none when it is the id.
    pub fn detail(&self) -> Option<&str> { (self.name != self.id && !self.built()).then_some(self.name.as_str()) }
    /// Whether that name says more than the short one ("T Perm" beside "T" does not).
    pub fn named(&self) -> bool { self.detail().is_some_and(|d| d.strip_suffix(" Perm") != Some(self.short())) }
}

/// The puzzle a cube of that size is.
fn cube(size: Option<usize>) -> &'static str { ["222", "333", "444", "555", "666", "777"].get(size.unwrap_or(3).saturating_sub(2)).copied().unwrap_or("333") }

#[derive(Clone, Debug, Deserialize)]
pub struct Set {
    pub id: String,
    pub label: String,
    pub stage: String,
    pub description: String,
    pub count: usize,
    #[serde(default, rename = "puzzle_id")]
    puzzle_id: Option<String>,
    #[serde(default, rename = "cube_size")]
    cube_size: Option<usize>,
}

impl Set {
    pub fn puzzle(&self) -> &str { self.puzzle_id.as_deref().unwrap_or_else(|| cube(self.cube_size)) }
    /// What it holds, in the interface's language: a large cube's set is the 3×3's, once the cube is one.
    pub fn about(&self) -> String {
        match self.description.strip_prefix("After centers and edges are reduced: ") {
            Some(of_the_3x3) => crate::tf("After centers and edges are reduced: {0}", &[&crate::t(of_the_3x3)]),
            None => crate::t(&self.description),
        }
    }
}

#[derive(Deserialize)]
struct Raw {
    sets: Vec<Set>,
    cases: Vec<Case>,
}

pub struct Catalog {
    pub sets: Vec<Set>,
    pub cases: Vec<Case>,
    by_id: HashMap<String, usize>,
    /// Each set's cases, in the catalogue's order (a set's cases are not all side by side in it).
    by_set: HashMap<String, Vec<usize>>,
}

pub fn catalog() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| {
        let raw: Raw = serde_json::from_str(&crate::packed::text(include_bytes!(concat!(env!("OUT_DIR"), "/catalog.z")))).expect("data/catalog.json");
        let by_id = raw.cases.iter().enumerate().map(|(i, c)| (c.id.clone(), i)).collect();
        let mut by_set: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, c) in raw.cases.iter().enumerate() {
            by_set.entry(c.set.clone()).or_default().push(i);
        }
        Catalog { sets: raw.sets, cases: raw.cases, by_id, by_set }
    })
}

impl Catalog {
    pub fn case(&self, id: &str) -> Option<&Case> { self.by_id.get(id).map(|&i| &self.cases[i]) }
    /// Where a case is in the catalogue's order.
    pub fn place(&self, id: &str) -> Option<usize> { self.by_id.get(id).copied() }
    pub fn set(&self, id: &str) -> Option<&Set> { self.sets.iter().find(|s| s.id == id) }
    pub fn sets_of<'a>(&'a self, puzzle: &'a str) -> impl Iterator<Item = &'a Set> { self.sets.iter().filter(move |s| s.puzzle() == puzzle) }
    pub fn cases_of_set<'a>(&'a self, set: &str) -> impl Iterator<Item = &'a Case> + use<'a> { self.by_set.get(set).into_iter().flatten().map(|&i| &self.cases[i]) }
    /// The stages of a puzzle's sets, in their order.
    pub fn stages(&self, puzzle: &str) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for s in self.sets_of(puzzle) {
            if !out.contains(&s.stage) { out.push(s.stage.clone()) }
        }
        out
    }
    /// The groups of a set's cases, in order, with their cases.
    pub fn groups<'a>(&'a self, set: &str) -> Vec<(String, Vec<&'a Case>)> {
        let mut out: Vec<(String, Vec<&Case>)> = vec![];
        for c in self.cases_of_set(set) {
            match out.iter_mut().find(|g| g.0 == c.group) {
                Some(g) => g.1.push(c),
                None => out.push((c.group.clone(), vec![c])),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_catalogue() {
        let c = super::catalog();
        assert!(c.cases.len() > 4000);
        let sune = c.case("OLL 27").unwrap();
        assert_eq!(sune.set, "oll");
        assert!(sune.matches("oll 27") && sune.matches("r u r' u r u2 r'") && !sune.matches("pll"));
        assert!(sune.matches("(R U R') [U] R U2") && sune.matches(" OLL 27 ") && sune.matches("") && !sune.matches("r u r' u r u2 r' u"));
        // Only the third of this case's algorithms is filmed: the first shows its video, the case's.
        let line = c.case("OLL 55").unwrap();
        let video = |i: usize| line.video(&line.algorithms[i].executable()).unwrap().executable();
        assert!(line.algorithms[0].youtube.is_none() && video(0) == line.algorithms[2].executable() && video(2) == video(0));
        assert!(sune.video("nobody's").is_some());
        assert!(c.sets_of("333").any(|s| s.id == "pll"));
        assert!(c.sets_of("444").any(|s| s.id == "4x4-parity"));
        for case in c.cases.iter().filter(|c| c.size().is_some()) {
            let mut cube = crate::cube::Cube::solved(case.size().unwrap());
            assert!(cube.apply(&crate::alg::expand(&case.setup)), "{}: {}", case.id, case.setup);
        }
    }
}
