//! The app's language (Settings › Appearance › Language), at parity with
//! main: the menus, the top bar and a few dialogs are translated; the rest
//! is English for now, and so are labels a language hasn't translated yet.
//!
//! The strings are in `libretune-gpui/locales/<language>/`, one JSON file a
//! namespace, embedded at build time. The language comes from Settings, else
//! the system's, else English; changing it rebuilds the menus and redraws
//! every window.

use std::sync::OnceLock;

use gpui_kit::*;
use libretune_core::i18n::{plain_label, Catalog, LANGUAGES};

macro_rules! locale_files {
    ($($lang:literal),*) => {
        &[$(
            ($lang, "common", include_str!(concat!("../locales/", $lang, "/common.json"))),
            ($lang, "menu", include_str!(concat!("../locales/", $lang, "/menu.json"))),
            ($lang, "dialog", include_str!(concat!("../locales/", $lang, "/dialog.json"))),
            ($lang, "errors", include_str!(concat!("../locales/", $lang, "/errors.json"))),
        )*]
    };
}

/// The locale files: (language, namespace, JSON).
const FILES: &[(&str, &str, &str)] = locale_files!("en", "pt-BR", "hu-HU");

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut c = Catalog::default();
        for (lang, ns, json) in FILES {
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

/// The string for `key` (`namespace:dotted.path`) in `lang`, with the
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
        // The file also has items this app doesn't show.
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
    use super::{catalog, tr, FILES};
    use libretune_core::i18n::LANGUAGES;

    #[test]
    fn every_locale_file_reads_and_every_language_is_offered() {
        for (lang, ns, json) in FILES {
            assert!(
                serde_json::from_str::<serde_json::Value>(json).is_ok(),
                "{lang}/{ns}"
            );
        }
        for (code, _, _) in LANGUAGES {
            assert!(FILES.iter().any(|(l, _, _)| l == code), "{code}");
        }
        assert!(catalog().keys().count() > 100);
    }

    #[test]
    fn the_menus_and_common_words_are_in_every_language() {
        // The dialogs may wait for a translator (English shows); a label
        // English doesn't have is a leftover.
        let c = catalog();
        for key in c.keys() {
            assert!(c.has("en", key), "{key} is not in English");
            if key.starts_with("menu:") || key.starts_with("common:") {
                for (code, _, _) in LANGUAGES {
                    assert!(c.has(code, key), "{code} lacks {key}");
                }
            }
        }
    }

    #[test]
    fn menu_labels_come_without_marks_and_fall_back_to_english() {
        assert_eq!(tr("en", "menu:file.burnToEcu"), "Burn to ECU");
        assert_eq!(tr("pt-BR", "menu:ecu.addMarker"), "Adicionar Marcador");
        // pt-BR has no "Review" on the load audit: English shows.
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
