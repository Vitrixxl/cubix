//! Qbix's logic for the native app, without any interface: puzzles, scrambles, the timer, times, the store and its
//! synchronisation with the API.
pub mod achievements;
pub mod account;
pub mod alg;
pub mod analysis;
pub mod api;
pub mod bld;
pub mod catalog;
pub mod choices;
pub mod clock;
pub mod cube;
pub mod daily;
pub mod date;
pub mod heavy;
pub mod host;
pub mod i18n;
pub mod import;
pub mod keep;
pub mod live;
pub mod methods;
pub mod modules;
pub mod net;
pub mod pack;
pub mod packed;
pub mod png;
pub mod puzzles;
pub mod routine;
pub mod rows;
pub mod scramble;
pub mod smart;
pub mod steps;
pub mod store;
pub mod sync;
pub mod time;
pub mod training;
pub mod wire;
pub mod wrapped;
pub mod timer;

pub use i18n::{t, tf};
pub use scrambler::Rng;

/// A competition scramble of `event`, drawn with `seed`.
pub fn scramble(event: &str, seed: u64) -> String {
    heavy::event(event, &mut scrambler::Rng::new(seed)).unwrap_or_default().trim().to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_event_scrambles() {
        for e in super::puzzles::events().iter().filter(|e| !e.puzzle.starts_with('r')) {
            assert!(!super::scramble(&e.id, 7).is_empty(), "{}", e.id);
        }
        let mut c = super::cube::Cube::solved(5);
        assert!(c.apply(&super::scramble("555", 3)));
    }
}
