//! The app's translations: the languages, the lookup and English fallback.
//!
//! The strings are the locale files main's i18n uses (`common`, `menu`,
//! `dialog`, `errors`; nested JSON, one file per namespace and language).
//! A key is `namespace:dotted.path`, as in i18next. A string missing from
//! a language falls back to English, then to the key itself, so a new label
//! shows in English until it is translated.
//!
//! Only the app's own words are translated: INI text and channel names are
//! the ECU's content and are shown as they come.

use std::collections::HashMap;

/// The languages offered: code, the language's own name, its English name.
pub const LANGUAGES: &[(&str, &str, &str)] = &[
    ("en", "English", "English"),
    ("pt-BR", "Português (Brasil)", "Portuguese"),
    ("hu-HU", "Magyar", "Hungarian"),
];

/// English: the source language and the fallback.
pub const SOURCE: &str = "en";

/// The language to use: the one chosen in Settings, else the system's when
/// it is offered (matched on the whole tag, then on the language alone:
/// `pt-PT` gets `pt-BR`), else English.
pub fn pick_language(chosen: Option<&str>, system: Option<&str>) -> &'static str {
    let offered = |tag: &str| -> Option<&'static str> {
        let tag = tag.replace('_', "-");
        let tag = tag.split('.').next().unwrap_or_default();
        LANGUAGES
            .iter()
            .find(|(code, _, _)| code.eq_ignore_ascii_case(tag))
            .or_else(|| {
                let lang = tag.split('-').next().unwrap_or_default();
                LANGUAGES.iter().find(|(code, _, _)| {
                    code.split('-')
                        .next()
                        .is_some_and(|c| c.eq_ignore_ascii_case(lang))
                })
            })
            .map(|(code, _, _)| *code)
    };
    chosen
        .filter(|c| !c.is_empty())
        .and_then(offered)
        .or_else(|| system.and_then(offered))
        .unwrap_or(SOURCE)
}

/// Every language's strings, flattened to `namespace:dotted.path` keys.
#[derive(Debug, Default, Clone)]
pub struct Catalog {
    strings: HashMap<String, HashMap<String, String>>,
}

impl Catalog {
    /// Add one locale file (`json`) as `namespace` of `language`.
    pub fn add(&mut self, language: &str, namespace: &str, json: &str) -> Result<(), String> {
        let value: serde_json::Value =
            serde_json::from_str(json).map_err(|e| format!("{language}/{namespace}: {e}"))?;
        let into = self.strings.entry(language.to_string()).or_default();
        flatten(&format!("{namespace}:"), &value, into);
        Ok(())
    }

    /// The string for `key` in `language`, else in English, else the key.
    pub fn get<'a>(&'a self, language: &str, key: &'a str) -> &'a str {
        self.find(language, key)
            .or_else(|| self.find(SOURCE, key))
            .unwrap_or(key)
    }

    /// Whether `language` has its own string for `key` (no fallback).
    pub fn has(&self, language: &str, key: &str) -> bool {
        self.find(language, key).is_some()
    }

    /// Every key English has.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.strings
            .get(SOURCE)
            .into_iter()
            .flat_map(|s| s.keys().map(String::as_str))
    }

    fn find(&self, language: &str, key: &str) -> Option<&str> {
        self.strings
            .get(language)
            .and_then(|s| s.get(key))
            .map(String::as_str)
    }
}

fn flatten(prefix: &str, value: &serde_json::Value, into: &mut HashMap<String, String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                let sep = if prefix.ends_with(':') { "" } else { "." };
                flatten(&format!("{prefix}{sep}{k}"), v, into);
            }
        }
        serde_json::Value::String(s) => {
            into.insert(prefix.to_string(), s.clone());
        }
        _ => {}
    }
}

/// A menu label as main writes it (`"&Save Tune\tCtrl+S"`: `&` before the
/// access key, the shortcut after a tab), without those marks: native menus
/// show their own shortcuts. `&&` is a literal `&`.
pub fn plain_label(label: &str) -> String {
    let label = label.split('\t').next().unwrap_or_default();
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            if chars.peek() == Some(&'&') {
                chars.next();
                out.push('&');
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Fill `{{name}}` places in `text` from `values`; unknown ones are left.
pub fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut out = text.to_string();
    for (name, value) in values {
        out = out.replace(&format!("{{{{{name}}}}}"), value);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{fill, pick_language, plain_label, Catalog};

    fn catalog() -> Catalog {
        let mut c = Catalog::default();
        c.add(
            "en",
            "menu",
            r#"{"file":{"title":"&File","saveTune":"&Save Tune\tCtrl+S"},"help":{"about":"&About"}}"#,
        )
        .unwrap();
        c.add("hu-HU", "menu", r#"{"file":{"title":"&Fájl"}}"#)
            .unwrap();
        c
    }

    #[test]
    fn a_missing_string_falls_back_to_english_then_the_key() {
        let c = catalog();
        assert_eq!(c.get("hu-HU", "menu:file.title"), "&Fájl");
        assert_eq!(c.get("hu-HU", "menu:help.about"), "&About");
        assert_eq!(c.get("pt-BR", "menu:file.saveTune"), "&Save Tune\tCtrl+S");
        assert_eq!(c.get("en", "menu:nothing.here"), "menu:nothing.here");
        assert!(c.has("hu-HU", "menu:file.title") && !c.has("hu-HU", "menu:help.about"));
        assert_eq!(c.keys().count(), 3);
        assert!(Catalog::default().add("en", "x", "{").is_err());
    }

    #[test]
    fn menu_marks_are_taken_out() {
        assert_eq!(plain_label("&Save Tune\tCtrl+S"), "Save Tune");
        assert_eq!(plain_label("E&xit"), "Exit");
        assert_eq!(plain_label("Fish && Chips"), "Fish & Chips");
        assert_eq!(plain_label("Plain"), "Plain");
    }

    #[test]
    fn places_are_filled() {
        assert_eq!(
            fill(
                "Partial sync ({{done}}/{{total}})",
                &[("done", "3"), ("total", "5")]
            ),
            "Partial sync (3/5)"
        );
        assert_eq!(fill("{{x}} stays", &[]), "{{x}} stays");
    }

    #[test]
    fn the_language_is_the_chosen_one_then_the_systems_then_english() {
        assert_eq!(pick_language(Some("hu-HU"), Some("pt-BR")), "hu-HU");
        assert_eq!(pick_language(None, Some("pt_BR.UTF-8")), "pt-BR");
        assert_eq!(pick_language(Some(""), Some("pt-PT")), "pt-BR");
        assert_eq!(pick_language(None, Some("hu")), "hu-HU");
        assert_eq!(pick_language(Some("xx"), Some("pl-PL")), "en");
        assert_eq!(pick_language(None, None), "en");
    }
}
