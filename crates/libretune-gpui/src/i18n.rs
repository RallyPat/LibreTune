//! The app's language (Settings › Appearance › Language), at parity with
//! main: the menus, the top bar and a few dialogs are translated; the rest
//! is English for now, and so are labels a language hasn't translated yet.
//!
//! The strings are main's locale files (`libretune-app/src/i18n/locales`),
//! embedded at build time, with GPUI's own labels on top
//! (`libretune-gpui/locales/<language>/{menu,common}.json`: main's tests want every
//! language of its files to have the same keys, so they stay apart). The language comes from Settings, else the system's, else
//! English; changing it rebuilds the menus and redraws every window.

use std::sync::OnceLock;

use gpui_kit::*;
use libretune_core::i18n::{plain_label, Catalog, LANGUAGES};

macro_rules! main_files {
    ($($lang:literal),*) => {
        &[$(
            ($lang, "common", include_str!(concat!("../../libretune-app/src/i18n/locales/", $lang, "/common.json"))),
            ($lang, "menu", include_str!(concat!("../../libretune-app/src/i18n/locales/", $lang, "/menu.json"))),
            ($lang, "dialog", include_str!(concat!("../../libretune-app/src/i18n/locales/", $lang, "/dialog.json"))),
            ($lang, "errors", include_str!(concat!("../../libretune-app/src/i18n/locales/", $lang, "/errors.json"))),
        )*]
    };
}

macro_rules! own_files {
    ($($lang:literal),*) => {
        &[$(
            ($lang, "menu", include_str!(concat!("../locales/", $lang, "/menu.json"))),
            ($lang, "common", include_str!(concat!("../locales/", $lang, "/common.json"))),
        )*]
    };
}

/// Main's locale files: (language, namespace, JSON).
const MAIN: &[(&str, &str, &str)] = main_files!("en", "pt-BR", "hu-HU");
/// GPUI's own labels, added on top of main's.
const OWN: &[(&str, &str, &str)] = own_files!("en", "pt-BR", "hu-HU");

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut c = Catalog::default();
        for (lang, ns, json) in MAIN.iter().chain(OWN) {
            if let Err(e) = c.add(lang, ns, json) {
                eprintln!("[i18n] locale file: {e}");
            }
        }
        c
    })
}

/// The language in use (a code from `LANGUAGES`).
pub struct Language(pub &'static str);

impl Global for Language {}

/// The language in use, English before one is set.
pub fn language(cx: &App) -> &'static str {
    cx.try_global::<Language>().map_or("en", |l| l.0)
}

/// Use the language chosen in Settings (`None`: follow the system).
pub fn init(chosen: Option<&str>, cx: &mut App) {
    let system = sys_locale::get_locale();
    let code = libretune_core::i18n::pick_language(chosen, system.as_deref());
    cx.set_global(Language(code));
}

/// Switch to `code` now: the menus are rebuilt and every window redrawn.
pub fn switch(code: &'static str, cx: &mut App) {
    cx.set_global(Language(code));
    crate::keys::refresh_menus(cx);
    cx.refresh_windows();
}

/// The string for `key` (`namespace:dotted.path`) in `lang`, with main's
/// menu marks (`&`, a tab and the shortcut) taken out.
pub fn tr(lang: &str, key: &str) -> String {
    plain_label(catalog().get(lang, key))
}

/// [`t`] with `{{name}}` places filled from `values`.
pub fn tf(cx: &App, key: &str, values: &[(&str, &str)]) -> SharedString {
    libretune_core::i18n::fill(&tr(language(cx), key), values).into()
}

/// The string for `key` in the language in use.
pub fn t(cx: &App, key: &str) -> SharedString {
    tr(language(cx), key).into()
}

/// The menus' English items, as (menu title, item), for the tests that
/// check what the manual names.
#[cfg(test)]
pub fn english_menus() -> Vec<(String, String)> {
    let keys = catalog().keys();
    keys.filter_map(|k| {
        let (menu, item) = k.strip_prefix("menu:")?.split_once('.')?;
        // Main's file also has items this app doesn't show.
        let shown = menu == "tools" || include_str!("app_menus.rs").contains(k);
        (item != "title" && shown).then(|| (tr("en", &format!("menu:{menu}.title")), tr("en", k)))
    })
    .collect()
}

/// How much of the app's English `lang` has its own words for, 0–1.
pub fn coverage(lang: &str) -> f32 {
    let c = catalog();
    let (mut all, mut has) = (0usize, 0usize);
    for key in c.keys() {
        all += 1;
        has += usize::from(c.has(lang, key));
    }
    if all == 0 {
        1.0
    } else {
        has as f32 / all as f32
    }
}

/// The languages offered: code, the language's own name, its English name.
pub fn languages() -> &'static [(&'static str, &'static str, &'static str)] {
    LANGUAGES
}

#[cfg(test)]
mod tests {
    use super::{catalog, tr, MAIN, OWN};
    use libretune_core::i18n::Catalog;
    use libretune_core::i18n::LANGUAGES;

    #[test]
    fn every_locale_file_reads_and_every_language_is_offered() {
        for (lang, ns, json) in MAIN.iter().chain(OWN) {
            assert!(
                serde_json::from_str::<serde_json::Value>(json).is_ok(),
                "{lang}/{ns}"
            );
        }
        for (code, _, _) in LANGUAGES {
            assert!(MAIN.iter().any(|(l, _, _)| l == code), "{code}");
            assert!(OWN.iter().any(|(l, _, _)| l == code), "{code}");
        }
        assert!(catalog().keys().count() > 100);
    }

    #[test]
    fn gpui_s_own_labels_are_in_every_language() {
        // As main's tests ask of its files: the same keys in each language.
        // (GPUI's own files; main's are for main's tests to check.)
        let keys = |lang: &str| {
            let mut c = Catalog::default();
            for (_, ns, json) in OWN.iter().filter(|(l, _, _)| *l == lang) {
                c.add("en", ns, json).unwrap();
            }
            let mut k: Vec<String> = c.keys().map(str::to_string).collect();
            k.sort();
            k
        };
        let english = keys("en");
        assert!(english.len() > 60);
        for (code, _, _) in LANGUAGES {
            assert_eq!(keys(code), english, "{code}");
        }
    }

    #[test]
    fn menu_labels_come_without_marks_and_fall_back_to_english() {
        assert_eq!(tr("en", "menu:file.burnToEcu"), "Burn to ECU");
        assert_eq!(tr("pt-BR", "menu:ecu.addMarker"), "Adicionar Marcador");
        // main's pt-BR has no "Review" on the load audit: English shows.
        assert_eq!(tr("pt-BR", "dialog:loadAudit.review"), "Review");
        assert_eq!(tr("hu-HU", "menu:edit.title"), "Szerkeszt");
    }

    #[test]
    fn the_translations_keep_the_english_places() {
        // A `{{name}}` English fills must be in every translation of it.
        for key in catalog().keys() {
            let en = catalog().get("en", key);
            for (code, _, _) in LANGUAGES {
                if !catalog().has(code, key) {
                    continue;
                }
                let other = catalog().get(code, key);
                for place in en.split("{{").skip(1).filter_map(|p| p.split("}}").next()) {
                    assert!(
                        other.contains(&format!("{{{{{place}}}}}")),
                        "{code} {key} lacks {{{{{place}}}}}"
                    );
                }
            }
        }
    }
}
