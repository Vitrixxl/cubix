//! The interface's languages: its texts are written in English and looked up in the translations the web and the
//! phone use (src/client/i18n), then in those only this app has (core/data/i18n), `{0}`-style placeholders filled after.
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

pub const LANGUAGES: [(&str, &str); 5] = [("en", "English"), ("fr", "Français"), ("es", "Español"), ("it", "Italiano"), ("de", "Deutsch")];

static CURRENT: RwLock<&'static str> = RwLock::new("en");

fn table(language: &str) -> Option<&'static HashMap<String, String>> {
    // The texts shared with the web, then those only this app has (core/data/i18n); each language read the first time
    // it is asked for, the others left unread.
    static TABLES: [OnceLock<HashMap<String, String>>; 4] = [const { OnceLock::new() }; 4];
    let sources: [(&str, &str, &str); 4] = [
        ("fr", include_str!("../../../src/client/i18n/fr.json"), include_str!("../data/i18n/fr.json")),
        ("es", include_str!("../../../src/client/i18n/es.json"), include_str!("../data/i18n/es.json")),
        ("it", include_str!("../../../src/client/i18n/it.json"), include_str!("../data/i18n/it.json")),
        ("de", include_str!("../../../src/client/i18n/de.json"), include_str!("../data/i18n/de.json")),
    ];
    let i = sources.iter().position(|s| s.0 == language)?;
    Some(TABLES[i].get_or_init(|| {
        let (_, shared, own) = sources[i];
        let mut table = serde_json::from_str::<HashMap<String, String>>(shared).unwrap_or_default();
        table.extend(serde_json::from_str::<HashMap<String, String>>(own).unwrap_or_default());
        table
    }))
}

pub fn set_language(language: &str) { *CURRENT.write().unwrap() = LANGUAGES.iter().find(|l| l.0 == language).map_or("en", |l| l.0) }

pub fn language() -> &'static str { *CURRENT.read().unwrap() }

/// The system's language, when it is one of the app's.
pub fn system_language() -> &'static str {
    let lang = std::env::var("LC_ALL").or_else(|_| std::env::var("LC_MESSAGES")).or_else(|_| std::env::var("LANG")).unwrap_or_default();
    LANGUAGES.iter().find(|l| lang.starts_with(l.0)).map_or("en", |l| l.0)
}

/// `text` in the interface's language.
pub fn t(text: &str) -> String { table(language()).and_then(|t| t.get(text)).cloned().unwrap_or_else(|| text.to_string()) }

/// `text` translated, then each `{0}`, `{1}`… replaced by its value (the first one also fills `{n}`).
pub fn tf(text: &str, values: &[&dyn std::fmt::Display]) -> String {
    let mut out = t(text);
    for (i, v) in values.iter().enumerate() {
        out = out.replace(&format!("{{{i}}}"), &v.to_string());
        if i == 0 { out = out.replace("{n}", &v.to_string()) }
    }
    out
}

/// A name of the catalogue in the interface's language: one with a number may be known without it ("Case {0}a").
pub fn said(name: &str) -> String {
    let Some(table) = table(language()) else { return name.into() };
    if let Some(x) = table.get(name) { return x.clone() }
    let Some(from) = name.find(|c: char| c.is_ascii_digit()) else { return name.into() };
    let to = name[from..].find(|c: char| !c.is_ascii_digit()).map_or(name.len(), |n| from + n);
    table.get(&format!("{}{{0}}{}", &name[..from], &name[to..])).map_or_else(|| name.into(), |x| x.replace("{0}", &name[from..to]))
}

/// "1 solve" or "{n} solves", translated.
pub fn plural(n: usize, one: &str, many: &str) -> String { if n == 1 { tf(one, &[&n]) } else { tf(many, &[&n]) } }

#[cfg(test)]
mod tests {
    #[test]
    fn translates() {
        super::set_language("fr");
        assert_eq!(super::t("Page {0} of {1}"), "Page {0} sur {1}");
        assert_eq!(super::tf("Page {0} of {1}", &[&2, &5]), "Page 2 sur 5");
        assert_eq!(super::t("no such text, anywhere"), "no such text, anywhere");
        // A text only this app has.
        assert_eq!(super::t("Draw order"), "Ordre de tirage");
        // A name with its number.
        assert_eq!(super::said("Star · 3 edges between the two corners"), "Étoile · 3 arêtes entre les deux coins");
        assert_eq!(super::said("F2L 12"), "F2L 12");
        super::set_language("en");
    }
}
