//! Packs the texts the app carries (the algorithm catalogue, the translations) for src/packed.rs to make again: a tenth of
//! their weight in the app run as WebAssembly, whose memory holds all that it carries for as long as it runs.
use flate2::{Compression, write::DeflateEncoder};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The interface's languages but English, which its texts are written in (src/i18n.rs).
const LANGUAGES: [&str; 4] = ["fr", "es", "it", "de"];
/// What src/catalog.rs reads nothing of: the catalogue's own, and an algorithm's.
const UNREAD: [&str; 3] = ["generated", "puzzles", "moves"];
const UNREAD_OF_AN_ALG: [&str; 4] = ["source", "recommended_by", "etm", "stm"];

fn read(path: &Path) -> String {
    println!("cargo:rerun-if-changed={}", path.display());
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Its length, then itself deflated.
fn pack(to: PathBuf, text: &str) {
    let mut out = DeflateEncoder::new((text.len() as u32).to_le_bytes().to_vec(), Compression::best());
    out.write_all(text.as_bytes()).unwrap();
    std::fs::write(to, out.finish().unwrap()).unwrap();
}

fn without(v: &mut Value, names: &[&str]) { for name in names { v.as_object_mut().unwrap().remove(*name); } }

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Asked as it runs: a deployment's checkout, gone after it, shares what is compiled here.
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let mut catalog: Value = serde_json::from_str(&read(&here.join("../../data/catalog.json"))).unwrap();
    without(&mut catalog, &UNREAD);
    for case in catalog["cases"].as_array_mut().unwrap() {
        for alg in case["algorithms"].as_array_mut().unwrap() { without(alg, &UNREAD_OF_AN_ALG) }
    }
    pack(out.join("catalog.z"), &catalog.to_string());
    // The English texts, once for all the languages, then each one's own in the same order: nothing where it has none.
    let languages = LANGUAGES.map(|l| {
        let mut texts: BTreeMap<String, String> = serde_json::from_str(&read(&here.join(format!("../../src/client/i18n/{l}.json")))).unwrap();
        texts.extend(serde_json::from_str::<BTreeMap<String, String>>(&read(&here.join(format!("data/i18n/{l}.json")))).unwrap());
        texts
    });
    let mut english: Vec<&str> = languages.iter().flat_map(|texts| texts.keys()).map(String::as_str).collect();
    english.sort_unstable();
    english.dedup();
    assert!(languages.iter().flatten().all(|(k, v)| !v.is_empty() && !k.contains('\0') && !v.contains('\0')), "a translation is empty, or holds what is between two of them");
    pack(out.join("english.z"), &english.join("\0"));
    for (l, texts) in LANGUAGES.iter().zip(&languages) { pack(out.join(format!("{l}.z")), &english.iter().map(|k| texts.get(*k).map_or("", String::as_str)).collect::<Vec<_>>().join("\0")) }
}
