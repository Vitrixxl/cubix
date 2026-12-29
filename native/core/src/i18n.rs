//! The interface's languages: its texts are written in English and looked up in the translations the web and the
//! phone use (src/client/i18n), then in those only this app has (core/data/i18n), `{0}`-style placeholders filled after.
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub const LANGUAGES: [(&str, &str); 5] = [("en", "English"), ("fr", "Français"), ("es", "Español"), ("it", "Italiano"), ("de", "Deutsch")];

/// The interface's language, by its place in `LANGUAGES`: every text of every frame asks for it.
static CURRENT: AtomicUsize = AtomicUsize::new(0);

fn table(language: &str) -> Option<&'static HashMap<&'static str, &'static str>> {
    // Both files of a language as build.rs packed them: the English texts, then theirs in the same order. Each language is
    // read the first time it is asked for, the others left as they are.
    static ENGLISH: OnceLock<String> = OnceLock::new();
    static TABLES: [OnceLock<HashMap<&str, &str>>; 4] = [const { OnceLock::new() }; 4];
    macro_rules! packed { ($name:literal) => { include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".z")) as &[u8] }; }
    let sources = [("fr", packed!("fr")), ("es", packed!("es")), ("it", packed!("it")), ("de", packed!("de"))];
    let i = sources.iter().position(|s| s.0 == language)?;
    Some(TABLES[i].get_or_init(|| {
        let english = ENGLISH.get_or_init(|| crate::packed::text(packed!("english")));
        english.split('\0').zip(crate::packed::text(sources[i].1).leak().split('\0')).filter(|(_, theirs)| !theirs.is_empty()).collect()
    }))
}

pub fn set_language(language: &str) { CURRENT.store(LANGUAGES.iter().position(|l| l.0 == language).unwrap_or(0), Relaxed) }

pub fn language() -> &'static str { LANGUAGES[CURRENT.load(Relaxed)].0 }

/// The system's language, when it is one of the app's.
#[cfg(not(windows))]
pub fn system_language() -> &'static str {
    said_by(|name| std::env::var(name).ok())
}

/// Windows says the language of its own interface as a number, whose ten low bits are the language without its country.
#[cfg(windows)]
pub fn system_language() -> &'static str {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        safe fn GetUserDefaultUILanguage() -> u16;
    }
    match GetUserDefaultUILanguage() & 0x3ff { 0x0c => "fr", 0x0a => "es", 0x10 => "it", 0x07 => "de", _ => "en" }
}

/// One that is set to nothing says nothing: the next does.
#[cfg(any(test, not(windows)))]
fn said_by(var: impl Fn(&str) -> Option<String>) -> &'static str {
    let lang = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().filter_map(var).find(|v| !v.is_empty()).unwrap_or_default();
    LANGUAGES.iter().find(|l| lang.starts_with(l.0)).map_or("en", |l| l.0)
}

fn translated(text: &str) -> &str { table(language()).and_then(|t| t.get(text)).map_or(text, |theirs| theirs) }

/// `text` in the interface's language.
pub fn t(text: &str) -> String { translated(text).to_string() }

/// `text` translated, then each `{0}`, `{1}`… replaced by its value (the first one also fills `{n}`).
pub fn tf(text: &str, values: &[&dyn std::fmt::Display]) -> String {
    let mut left = translated(text);
    let mut out = String::with_capacity(left.len() + 16);
    while let Some(open) = left.find('{') {
        out.push_str(&left[..open]);
        left = &left[open..];
        let named = left.find('}').and_then(|end| {
            let name = &left[1..end];
            Some((end + 1, values.get(if name == "n" { 0 } else { name.parse().ok()? })?))
        });
        // What names no value is a brace like another.
        let taken = match named {
            Some((taken, v)) => {
                let _ = write!(out, "{v}");
                taken
            }
            None => {
                out.push('{');
                1
            }
        };
        left = &left[taken..];
    }
    out + left
}

/// A name of the catalogue in the interface's language: one with a number may be known without it ("Case {0}a").
pub fn said(name: &str) -> String {
    let Some(table) = table(language()) else { return name.into() };
    if let Some(x) = table.get(name) { return x.to_string() }
    let Some(from) = name.find(|c: char| c.is_ascii_digit()) else { return name.into() };
    let to = name[from..].find(|c: char| !c.is_ascii_digit()).map_or(name.len(), |n| from + n);
    table.get(&*format!("{}{{0}}{}", &name[..from], &name[to..])).map_or_else(|| name.into(), |x| x.replace("{0}", &name[from..to]))
}

/// "1 solve" or "{n} solves", translated.
pub fn plural(n: usize, one: &str, many: &str) -> String { if n == 1 { tf(one, &[&n]) } else { tf(many, &[&n]) } }

#[cfg(test)]
mod tests {
    #[test]
    fn a_variable_set_to_nothing_leaves_the_language_to_the_next() {
        let said = |set: &'static [(&str, &str)]| super::said_by(|name| set.iter().find(|v| v.0 == name).map(|v| v.1.into()));
        assert_eq!(said(&[("LC_ALL", ""), ("LANG", "fr_FR.UTF-8")]), "fr");
        assert_eq!(said(&[("LC_ALL", "de_DE"), ("LANG", "fr_FR.UTF-8")]), "de");
        assert_eq!(said(&[("LANG", "C")]), "en");
        assert_eq!(said(&[]), "en");
    }

    /// Every text of the files is there once unpacked, the app's own over the one it shares with the web.
    #[test]
    fn what_is_packed_is_what_the_files_say() {
        for l in super::LANGUAGES.iter().map(|l| l.0).filter(|l| *l != "en") {
            let read = |path: String| serde_json::from_str::<super::HashMap<String, String>>(&std::fs::read_to_string(format!("{}/{path}/{l}.json", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap();
            let mut said = read("../../src/client/i18n".into());
            said.extend(read("data/i18n".into()));
            let table = super::table(l).unwrap();
            assert!(said.len() > 4000 && said.len() == table.len() && said.iter().all(|(k, v)| table.get(k.as_str()) == Some(&v.as_str())), "{l}");
        }
    }

    #[test]
    fn translates() {
        super::set_language("fr");
        assert_eq!(super::t("Page {0} of {1}"), "Page {0} sur {1}");
        assert_eq!(super::tf("Page {0} of {1}", &[&2, &5]), "Page 2 sur 5");
        assert_eq!(super::tf("{n} of {0}, {1} {2} {", &[&"{1}", &5]), "{1} of {1}, 5 {2} {");
        assert_eq!(super::t("no such text, anywhere"), "no such text, anywhere");
        // A text only this app has.
        assert_eq!(super::t("Draw order"), "Ordre de tirage");
        // A name with its number.
        assert_eq!(super::said("Star · 3 edges between the two corners"), "Étoile · 3 arêtes entre les deux coins");
        assert_eq!(super::said("F2L 12"), "F2L 12");
        super::set_language("en");
    }
}
