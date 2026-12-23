//! The user's appearance choices (theme, night/day, density, text size,
//! accent) and applying them to the running app.
//!
//! Saved as `appearance.json` in the app's data folder. These are UI-only
//! preferences, like the React app's local storage, so they live here rather
//! than in the backend's settings.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{px, App, Global, Pixels, WindowAppearance};
use serde::{Deserialize, Serialize};

use crate::theme::{self, text, Accent, Colors, Metrics, Palette, COMFORTABLE, COMPACT};

/// A theme: a night and a day palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Variant {
    #[default]
    Graphite,
    Ink,
    Carbon,
    Slate,
    Ember,
    Lager,
    Cobalt,
    Dusk,
    Pine,
    Contrast,
}

impl Variant {
    /// Every theme, in the picker's order.
    pub const ALL: [Variant; 10] = [
        Variant::Graphite,
        Variant::Ink,
        Variant::Carbon,
        Variant::Slate,
        Variant::Ember,
        Variant::Lager,
        Variant::Cobalt,
        Variant::Dusk,
        Variant::Pine,
        Variant::Contrast,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Graphite => "Graphite",
            Variant::Ink => "Ink",
            Variant::Carbon => "Carbon",
            Variant::Slate => "Slate",
            Variant::Ember => "Ember",
            Variant::Lager => "Lager",
            Variant::Cobalt => "Cobalt",
            Variant::Dusk => "Dusk",
            Variant::Pine => "Pine",
            Variant::Contrast => "Contrast",
        }
    }

    /// What it is like, or what it is for.
    pub fn hint(self) -> &'static str {
        match self {
            Variant::Graphite => "Neutral greys and a clear blue.",
            Variant::Ink => "Cooler, blue-tinted, with teal.",
            Variant::Carbon => "True black, no tint. Only the data has colour.",
            Variant::Slate => "A softer grey night, for eyes that find black harsh.",
            Variant::Ember => "Warm and dim, like old instrument lighting. For driving at night.",
            Variant::Lager => "Amber gold on asphalt grey, with cool steel.",
            Variant::Cobalt => "Deep indigo and a bright, clear blue.",
            Variant::Dusk => "Plum greys and an orchid accent.",
            Variant::Pine => "Green greys with a moss accent.",
            Variant::Contrast => "For bright sun, and for red-green colour blindness.",
        }
    }

    /// The (night, day) palettes.
    pub fn palettes(self) -> (Palette, Palette) {
        match self {
            Variant::Graphite => (theme::GRAPHITE_NIGHT, theme::GRAPHITE_DAY),
            Variant::Ink => (theme::INK_NIGHT, theme::INK_DAY),
            Variant::Carbon => (theme::CARBON_NIGHT, theme::CARBON_DAY),
            Variant::Slate => (theme::SLATE_NIGHT, theme::SLATE_DAY),
            Variant::Ember => (theme::EMBER_NIGHT, theme::EMBER_DAY),
            Variant::Lager => (theme::LAGER_NIGHT, theme::LAGER_DAY),
            Variant::Cobalt => (theme::COBALT_NIGHT, theme::COBALT_DAY),
            Variant::Dusk => (theme::DUSK_NIGHT, theme::DUSK_DAY),
            Variant::Pine => (theme::PINE_NIGHT, theme::PINE_DAY),
            Variant::Contrast => (theme::CONTRAST_NIGHT, theme::CONTRAST_DAY),
        }
    }
}

/// Night, day, or whatever the system uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    System,
    Night,
    Day,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    Small,
    #[default]
    Default,
    Large,
    Larger,
}

impl TextSize {
    pub const ALL: [TextSize; 4] = [
        TextSize::Small,
        TextSize::Default,
        TextSize::Large,
        TextSize::Larger,
    ];

    /// One size bigger (`steps` > 0) or smaller, stopping at the ends.
    pub fn step(self, steps: i32) -> Self {
        let at = Self::ALL.iter().position(|t| *t == self).unwrap_or(1) as i32;
        Self::ALL[(at + steps).clamp(0, Self::ALL.len() as i32 - 1) as usize]
    }

    pub fn label(self) -> &'static str {
        match self {
            TextSize::Small => "Small",
            TextSize::Default => "Default",
            TextSize::Large => "Large",
            TextSize::Larger => "Larger",
        }
    }

    pub fn scale(self) -> f32 {
        match self {
            TextSize::Small => 0.93,
            TextSize::Default => 1.0,
            TextSize::Large => 1.1,
            TextSize::Larger => 1.2,
        }
    }
}

/// The colours a table's values take, low to high.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TableColours {
    /// The theme's own: soft, so the numbers and marks stand out.
    #[default]
    Calm,
    /// Blue to red, the same in every theme.
    Vivid,
}

/// Everything the user can choose about the look.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub variant: Variant,
    pub mode: Mode,
    pub density: Density,
    pub text_size: TextSize,
    /// The accent seed (`#rrggbb`); `None` keeps the theme's own.
    pub accent: Option<String>,
    pub table_colours: TableColours,
}

impl Look {
    pub fn path(app_data: &Path) -> PathBuf {
        app_data.join("appearance.json")
    }

    /// The saved look, or the default when there is none or it can't be read.
    pub fn load(app_data: &Path) -> Self {
        std::fs::read_to_string(Self::path(app_data))
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, app_data: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(app_data)?;
        let json = serde_json::to_string_pretty(self).expect("a Look always serializes");
        std::fs::write(Self::path(app_data), json)
    }

    /// Whether this look is drawn dark, given the system's appearance.
    pub fn is_night(&self, system: WindowAppearance) -> bool {
        match self.mode {
            Mode::Night => true,
            Mode::Day => false,
            Mode::System => matches!(
                system,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        }
    }

    /// The (night, day) palettes of the chosen theme.
    pub fn palettes(&self) -> (Palette, Palette) {
        self.variant.palettes()
    }

    /// The colours this look would have with `variant`, at night or by day
    /// (for the Settings window's previews).
    pub fn colors_for(&self, variant: Variant, night: bool) -> Colors {
        let (n, d) = variant.palettes();
        let accent = self
            .accent
            .as_deref()
            .and_then(|seed| Accent::derive(seed, night));
        self.with_tables(Colors::new(if night { &n } else { &d }, accent.as_ref()))
    }

    fn with_tables(&self, colors: Colors) -> Colors {
        match self.table_colours {
            TableColours::Calm => colors,
            TableColours::Vivid => colors.vivid(),
        }
    }

    pub fn metrics(&self) -> Metrics {
        match self.density {
            Density::Comfortable => COMFORTABLE,
            Density::Compact => COMPACT,
        }
    }

    /// Body text size in px: compact is a step smaller (`--fs-body`), then
    /// the user's text size scales everything.
    pub fn body_px(&self) -> f32 {
        let base = match self.density {
            Density::Comfortable => text::BODY,
            Density::Compact => text::BODY - 1.0,
        };
        base * self.text_size.scale()
    }
}

/// What LibreTune's own views draw with: the resolved look. Set by [`apply`].
#[derive(Debug, Clone)]
pub struct Lt {
    pub look: Look,
    pub colors: Colors,
    pub metrics: Metrics,
}

impl Global for Lt {}

impl Lt {
    pub fn get(cx: &App) -> &Lt {
        cx.global::<Lt>()
    }

    /// A text size from [`text`], scaled by the user's text size.
    pub fn text(&self, base: f32) -> Pixels {
        px(base * self.look.text_size.scale())
    }

    /// Body text: a pixel smaller when compact (`--fs-body`).
    pub fn body(&self) -> Pixels {
        px(self.look.body_px())
    }
}

/// Where the look is saved: the app's data folder. Set once at startup.
pub struct AppData(pub PathBuf);

impl Global for AppData {}

/// Change the look, save it, and apply it. Saving is best-effort: a look that
/// can't be written still applies for this session.
pub fn change(cx: &mut App, edit: impl FnOnce(&mut Look)) {
    let mut look = Lt::get(cx).look.clone();
    edit(&mut look);
    if look == Lt::get(cx).look {
        return;
    }
    if let Some(AppData(dir)) = cx.try_global::<AppData>() {
        if let Err(e) = look.save(dir) {
            eprintln!("could not save the appearance: {e}");
        }
    }
    let system = cx.window_appearance();
    apply(look, system, cx);
}

/// Apply `look` to the whole app: gpui-kit's theme (for its components) and
/// [`Lt`] (for ours). Every window redraws.
pub fn apply(look: Look, system: WindowAppearance, cx: &mut App) {
    let (night, day) = look.palettes();
    let night_accent = look
        .accent
        .as_deref()
        .and_then(|seed| Accent::derive(seed, true));
    let day_accent = look
        .accent
        .as_deref()
        .and_then(|seed| Accent::derive(seed, false));
    let font_size = look.body_px();
    let night_config =
        Rc::new(night.theme_config("LibreTune Night", night_accent.as_ref(), font_size));
    let day_config = Rc::new(day.theme_config("LibreTune Day", day_accent.as_ref(), font_size));
    Theme::update(cx, |theme| {
        theme.dark_theme = night_config;
        theme.light_theme = day_config;
    });
    let is_night = look.is_night(system);
    let colors = if is_night {
        Colors::new(&night, night_accent.as_ref())
    } else {
        Colors::new(&day, day_accent.as_ref())
    };
    let colors = look.with_tables(colors);
    let metrics = look.metrics();
    cx.set_global(Lt {
        look,
        colors,
        metrics,
    });
    Theme::change(
        if is_night {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    crate::notify::place_toasts(cx);
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::{Density, Look, Mode, TableColours, TextSize, Variant};
    use crate::theme::{text, COMPACT, INK_NIGHT};
    use gpui_kit::WindowAppearance;

    #[test]
    fn the_default_look_is_graphite_following_the_system() {
        let look = Look::default();
        assert_eq!(
            (look.variant, look.mode, look.density, look.text_size),
            (
                Variant::Graphite,
                Mode::System,
                Density::Comfortable,
                TextSize::Default
            )
        );
        assert!(look.is_night(WindowAppearance::Dark));
        assert!(!look.is_night(WindowAppearance::Light));
        assert_eq!(look.body_px(), text::BODY);
    }

    #[test]
    fn text_size_steps_stop_at_the_ends() {
        assert_eq!(TextSize::Default.step(1), TextSize::Large);
        assert_eq!(TextSize::Default.step(-1), TextSize::Small);
        assert_eq!(TextSize::Larger.step(1), TextSize::Larger);
        assert_eq!(TextSize::Small.step(-5), TextSize::Small);
        assert!(TextSize::ALL.iter().all(|t| !t.label().is_empty()));
    }

    #[test]
    fn every_theme_is_in_the_picker_once_and_has_its_own_palettes() {
        for (i, a) in Variant::ALL.iter().enumerate() {
            assert!(a.hint().ends_with('.'), "{a:?}");
            let saved = serde_json::to_string(a).unwrap();
            assert_eq!(saved, format!("\"{}\"", a.name().to_lowercase()));
            for b in &Variant::ALL[i + 1..] {
                assert_ne!(a.name(), b.name());
                assert_ne!(a.palettes().0, b.palettes().0);
                assert_ne!(a.palettes().1, b.palettes().1);
            }
        }
    }

    #[test]
    fn vivid_table_colours_change_only_the_heatmap() {
        // A look saved before the choice existed keeps the theme's.
        let old: Look = serde_json::from_str(r#"{"variant":"pine"}"#).unwrap();
        assert_eq!(old.table_colours, TableColours::Calm);
        let vivid = Look {
            table_colours: TableColours::Vivid,
            ..old.clone()
        };
        let saved = serde_json::to_string(&vivid).unwrap();
        assert_eq!(serde_json::from_str::<Look>(&saved).unwrap(), vivid);
        for night in [true, false] {
            let a = old.colors_for(Variant::Pine, night);
            let b = vivid.colors_for(Variant::Pine, night);
            assert_ne!(a.heat, b.heat);
            assert_eq!((a.div, a.panel, a.accent), (b.div, b.panel, b.accent));
        }
    }

    #[test]
    fn a_fixed_mode_ignores_the_system() {
        let night = Look {
            mode: Mode::Night,
            ..Look::default()
        };
        let day = Look {
            mode: Mode::Day,
            ..Look::default()
        };
        assert!(night.is_night(WindowAppearance::Light));
        assert!(!day.is_night(WindowAppearance::VibrantDark));
    }

    #[test]
    fn density_and_text_size_set_the_body_size() {
        let compact = Look {
            density: Density::Compact,
            ..Look::default()
        };
        assert_eq!(compact.metrics(), COMPACT);
        assert_eq!(compact.body_px(), text::BODY - 1.0);
        let larger = Look {
            text_size: TextSize::Larger,
            ..Look::default()
        };
        assert!((larger.body_px() - text::BODY * 1.2).abs() < 1e-4);
        let ink = Look {
            variant: Variant::Ink,
            ..Look::default()
        };
        assert_eq!(ink.palettes().0, INK_NIGHT);
    }

    #[test]
    fn a_look_survives_a_save_and_load() {
        let dir = std::env::temp_dir().join(format!("lt-look-{}", std::process::id()));
        let look = Look {
            variant: Variant::Ink,
            mode: Mode::Day,
            density: Density::Compact,
            text_size: TextSize::Large,
            accent: Some("#e5604f".into()),
            table_colours: TableColours::Vivid,
        };
        look.save(&dir).unwrap();
        assert_eq!(Look::load(&dir), look);
        std::fs::write(Look::path(&dir), "{ not json").unwrap();
        assert_eq!(
            Look::load(&dir),
            Look::default(),
            "an unreadable file falls back to the default"
        );
        std::fs::write(Look::path(&dir), r#"{"variant":"ink"}"#).unwrap();
        assert_eq!(
            Look::load(&dir).variant,
            Variant::Ink,
            "missing fields take their defaults"
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(Look::load(&dir), Look::default());
    }
}
