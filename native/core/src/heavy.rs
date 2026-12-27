//! What keeps a processor busy for long (random states solved, the steps' searches), always compiled for it: run as
//! WebAssembly, the app asks its host for them (`host`), and works them out itself only where the host does not know them.
use crate::steps;
use scrambler::Rng;

/// Asks the host for text drawn with `rng`, which goes on from where the host left it.
#[cfg(target_family = "wasm")]
fn drawn(name: &str, args: &mut crate::wire::Out, rng: &mut Rng) -> Option<String> {
    let answer = crate::host::ask(name, &args.u64(rng.state()).done())?;
    let mut r = crate::wire::In(&answer);
    *rng = Rng::new(r.u64()?);
    r.text().map(String::from)
}

/// A competition scramble of `id`; None for an event that is not known.
pub fn event(id: &str, rng: &mut Rng) -> Option<String> {
    #[cfg(target_family = "wasm")]
    if let Some(s) = drawn("event/1", crate::wire::Out::new().text(id), rng) { return Some(s) }
    let mut out = String::new();
    scrambler::event(id, rng, &mut out).then_some(out)
}

/// A scramble of the 3×3's corners alone, or of its edges.
pub fn orbit(corners: bool, rng: &mut Rng) -> String {
    #[cfg(target_family = "wasm")]
    if let Some(s) = drawn("orbit/1", crate::wire::Out::new().yes(corners), rng) { return s }
    let mut out = String::new();
    scrambler::orbit(corners, rng, &mut out);
    out
}

/// The scramble of a state of the 3×3, in cubing.js's layout: the edges, their twists, the corners, theirs. Empty for one
/// that no turns reach.
pub fn pattern(edges: &[u8], eo: &[u8], corners: &[u8], co: &[u8]) -> String {
    #[cfg(target_family = "wasm")]
    if let Some(s) = crate::host::ask("pattern/1", &[edges, eo, corners, co].concat()).and_then(|b| String::from_utf8(b).ok()) { return s }
    let mut out = String::new();
    scrambler::pattern(edges, eo, corners, co, &mut out);
    out
}

/// `steps::scramble`.
pub fn step(s: &steps::Spec, count: u32, rng: &mut Rng) -> String {
    #[cfg(target_family = "wasm")]
    if let Some(s) = drawn("step/1", crate::wire::Out::new().text(s.id).u32(count), rng) { return s }
    steps::scramble_here(s, count, rng)
}

#[cfg(target_family = "wasm")]
fn pairs(name: &str, args: &[u8]) -> Option<Vec<(String, String)>> {
    let answer = crate::host::ask(name, args)?;
    let mut r = crate::wire::In(&answer);
    (0..r.u32()?).map(|_| Some((r.text()?.into(), r.text()?.into()))).collect()
}

/// `steps::solutions`.
pub fn solutions(scramble: &str, s: &steps::Spec, limit: usize) -> Vec<(String, String)> {
    #[cfg(target_family = "wasm")]
    if let Some(found) = pairs("solutions/1", &crate::wire::Out::new().text(scramble).text(s.id).u32(limit as u32).done()) { return found }
    steps::solutions_here(scramble, s, limit)
}

/// `steps::crosses`.
pub fn crosses(scramble: &str, count: usize) -> Vec<steps::Way> {
    #[cfg(target_family = "wasm")]
    if let Some(found) = pairs("crosses/1", &crate::wire::Out::new().text(scramble).u32(count as u32).done()) { return found }
    steps::crosses_here(scramble, count)
}

/// The same, for an app that asks for them.
#[cfg(not(target_family = "wasm"))]
pub fn answer(name: &str, args: &[u8]) -> Option<Vec<u8>> {
    use crate::wire::{In, Out};
    let mut r = In(args);
    let drawn = |seed: u64, draw: &dyn Fn(&mut Rng) -> Option<String>| {
        let mut rng = Rng::new(seed);
        let text = draw(&mut rng)?;
        Some(Out::new().u64(rng.state()).text(&text).done())
    };
    let listed = |all: Vec<(String, String)>| {
        let mut out = Out::new();
        out.u32(all.len() as u32);
        for (a, b) in &all { out.text(a).text(b); }
        out.done()
    };
    match name {
        "event/1" => {
            let id = r.text()?;
            drawn(r.u64()?, &|rng| event(id, rng))
        }
        "orbit/1" => {
            let corners = r.yes()?;
            drawn(r.u64()?, &|rng| Some(orbit(corners, rng)))
        }
        "pattern/1" => {
            let state: &[u8; 40] = args.try_into().ok()?;
            Some(pattern(&state[..12], &state[12..24], &state[24..32], &state[32..]).into_bytes())
        }
        "step/1" => {
            let (s, count) = (steps::spec(r.text()?)?, r.u32()?);
            drawn(r.u64()?, &|rng| Some(step(s, count, rng)))
        }
        "solutions/1" => {
            let (scramble, s) = (r.text()?, steps::spec(r.text()?)?);
            Some(listed(solutions(scramble, s, r.u32()? as usize)))
        }
        "crosses/1" => {
            let scramble = r.text()?;
            Some(listed(crosses(scramble, r.u32().filter(|n| (1..=3).contains(n))? as usize)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{In, Out};

    /// What the host answers is what the app would have worked out, and the draw goes on from the same place.
    #[test]
    fn the_host_s_are_the_app_s() {
        let (mut rng, mut same) = (Rng::new(5), Rng::new(5));
        let a = answer("event/1", &Out::new().text("333").u64(rng.state()).done()).unwrap();
        let mut r = In(&a);
        let state = r.u64().unwrap();
        assert_eq!(r.text().map(String::from), event("333", &mut same));
        rng = Rng::new(state);
        assert_eq!(rng.next(), same.next());
        let scramble = crate::scramble("333", 9);
        let a = answer("crosses/1", &Out::new().text(&scramble).u32(1).done()).unwrap();
        let mut r = In(&a);
        let ways: Vec<_> = (0..r.u32().unwrap()).map(|_| (r.text().unwrap().to_string(), r.text().unwrap().to_string())).collect();
        assert_eq!(ways, crosses(&scramble, 1));
        assert!(answer("event/1", &Out::new().text("999").u64(1).done()).is_none() && answer("unknown", &[]).is_none());
        assert!(answer("crosses/1", &Out::new().text(&scramble).u32(9).done()).is_none());
    }
}
