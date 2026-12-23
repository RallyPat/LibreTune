//! LibreTune's look, from the design system in `docs/gpui/lt.css`.
//!
//! `lt.css` is the source of truth: the palettes here are its tokens, and a
//! test fails when the two drift apart. A palette is turned into a gpui-kit
//! theme (so its own components pick it up) and also kept as a global for
//! LibreTune's own views, which need tokens gpui-kit has no slot for
//! (heatmap ramps, chart series, cell text).

use gpui_kit::component::theme::{ThemeConfig, ThemeSet};
use gpui_kit::{Hsla, Rgba};

mod palettes;
pub use palettes::*;

/// One palette of the design system: every colour token of an `lt.css`
/// block, as `#rrggbb`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub bg: &'static str,
    pub chrome: &'static str,
    pub panel: &'static str,
    pub raised: &'static str,
    pub overlay: &'static str,
    pub border: &'static str,
    pub border_strong: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub faint: &'static str,
    pub on_accent: &'static str,
    pub accent: &'static str,
    pub accent_hover: &'static str,
    pub ok: &'static str,
    pub warn: &'static str,
    pub danger: &'static str,
    /// Low → high heatmap ramp.
    pub heat: [&'static str; 8],
    /// Below → above average (diverging) ramp.
    pub div: [&'static str; 8],
    pub series: [&'static str; 6],
    pub cell_text: &'static str,
    pub live_ring: &'static str,
    /// Opacity of the black lines between table cells (`--cell-line`).
    pub line_alpha: f32,
    /// Opacity of the accent / meaning tints (`--accent-tint` etc.).
    pub tint_alpha: f32,
    pub dark: bool,
}

/// The Vivid table colours (`.lt.vivid`): blue to red, as tuners know them,
/// toned down so every theme's numbers stay readable on them.
pub const VIVID_NIGHT: [&str; 8] = [
    "#204688", "#14597b", "#126868", "#1c6e45", "#3e6d1d", "#786411", "#9a5319", "#af392c",
];

/// Vivid by day (`.lt.vivid.day`).
pub const VIVID_DAY: [&str; 8] = [
    "#a9c6f5", "#97d5f2", "#8fe0dc", "#97e6b4", "#b9e78c", "#f7dc6a", "#f8bd82", "#f3a197",
];

/// Graphite, night: the default (`.lt`).
pub const GRAPHITE_NIGHT: Palette = Palette {
    bg: "#0e1012",
    chrome: "#131518",
    panel: "#16191c",
    raised: "#1d2125",
    overlay: "#20252a",
    border: "#272c32",
    border_strong: "#3a414a",
    text: "#e7e9ec",
    muted: "#9ba2ac",
    faint: "#717a85",
    on_accent: "#0a1424",
    accent: "#5b9cff",
    accent_hover: "#7aafff",
    ok: "#46b882",
    warn: "#e3a64a",
    danger: "#e5604f",
    heat: [
        "#1c2a3a", "#1d3644", "#1f4249", "#2a4f48", "#3f5a43", "#5a6040", "#77613d", "#8f5a3a",
    ],
    div: [
        "#1f3f6e", "#24456f", "#273f5c", "#1d2633", "#2a2620", "#5b4126", "#7a4c22", "#94541f",
    ],
    series: [
        "#5b9cff", "#e3a64a", "#46b882", "#c38bf0", "#ef7a8e", "#5cc6d0",
    ],
    cell_text: "#f2f4f6",
    live_ring: "#ffffff",
    line_alpha: 0.18,
    tint_alpha: 0.16,
    dark: true,
};

/// Graphite, day (`.lt.day`).
pub const GRAPHITE_DAY: Palette = Palette {
    bg: "#eef0f3",
    chrome: "#f6f7f9",
    panel: "#ffffff",
    raised: "#f2f4f6",
    overlay: "#ffffff",
    border: "#dde1e6",
    border_strong: "#c5ccd4",
    text: "#15181c",
    muted: "#56606c",
    faint: "#6f7984",
    on_accent: "#ffffff",
    accent: "#2f6fe4",
    accent_hover: "#2a62cc",
    ok: "#1f9a63",
    warn: "#a86f16",
    danger: "#c8432f",
    heat: [
        "#e8eef6", "#e2eef0", "#e4efe3", "#eef0dc", "#f5ecd3", "#f7e2c4", "#f5d3b0", "#f0c39d",
    ],
    div: [
        "#cfe0f7", "#dbe7f6", "#e7eef6", "#f1f2f4", "#f6efe4", "#f4dfc2", "#f0cc9f", "#eab67c",
    ],
    series: [
        "#2f6fe4", "#b4740f", "#1f9a63", "#8d4fd1", "#cc3f5c", "#178f9a",
    ],
    cell_text: "#1b1f24",
    live_ring: "#15181c",
    line_alpha: 0.07,
    tint_alpha: 0.12,
    dark: false,
};

/// Ink, night (`.lt.ink`): Graphite night with a cooler ground and a teal accent.
pub const INK_NIGHT: Palette = Palette {
    bg: "#0a0d12",
    chrome: "#0e1218",
    panel: "#11161d",
    raised: "#171d27",
    overlay: "#1b2230",
    border: "#212a37",
    border_strong: "#313c4c",
    text: "#e2e7ee",
    muted: "#93a0b2",
    faint: "#6d7a8e",
    on_accent: "#04201c",
    accent: "#3cc5b4",
    accent_hover: "#5dd3c4",
    ok: "#3cc58a",
    warn: "#eea43b",
    series: [
        "#3cc5b4", "#e3a64a", "#46b882", "#c38bf0", "#ef7a8e", "#5b9cff",
    ],
    tint_alpha: 0.15,
    ..GRAPHITE_NIGHT
};

/// Ink, day (`.lt.ink.day`).
pub const INK_DAY: Palette = Palette {
    bg: "#edf1f4",
    chrome: "#f5f8fa",
    panel: "#ffffff",
    raised: "#eef3f6",
    overlay: "#ffffff",
    border: "#d6dee5",
    border_strong: "#bfcad4",
    text: "#111820",
    muted: "#4f5d6c",
    faint: "#6a7888",
    on_accent: "#ffffff",
    accent: "#138a7d",
    accent_hover: "#0f766b",
    ok: "#1f9a63",
    warn: "#a86f16",
    series: [
        "#138a7d", "#b4740f", "#1f9a63", "#8d4fd1", "#cc3f5c", "#2f6fe4",
    ],
    ..GRAPHITE_DAY
};

/// An accent chosen by the user (the "seed"), with the colours derived from it.
#[derive(Debug, Clone, PartialEq)]
pub struct Accent {
    pub accent: String,
    pub hover: String,
    pub on_accent: String,
}

impl Accent {
    /// The accent for `seed` (`#rrggbb`) in a night or day palette: hover is a
    /// step lighter at night and darker by day; text on it is dark or white,
    /// whichever reads better.
    pub fn derive(seed: &str, dark: bool) -> Option<Self> {
        let seed = normalize_hex(seed)?;
        let c = rgba_from_hex(&seed);
        let hover = if dark {
            mix(c, 1.0, 0.2)
        } else {
            mix(c, 0.0, 0.14)
        };
        let luminance = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
        Some(Self {
            on_accent: if luminance > 0.45 {
                "#0a1424".into()
            } else {
                "#ffffff".into()
            },
            hover: to_hex(hover),
            accent: seed,
        })
    }
}

impl Palette {
    /// Every colour token with its `lt.css` name (without the leading `--`).
    #[cfg(test)]
    pub fn tokens(&self) -> Vec<(String, &'static str)> {
        let mut out: Vec<(String, &'static str)> = [
            ("bg", self.bg),
            ("chrome", self.chrome),
            ("panel", self.panel),
            ("raised", self.raised),
            ("overlay", self.overlay),
            ("border", self.border),
            ("border-strong", self.border_strong),
            ("text", self.text),
            ("muted", self.muted),
            ("faint", self.faint),
            ("on-accent", self.on_accent),
            ("accent", self.accent),
            ("accent-hover", self.accent_hover),
            ("ok", self.ok),
            ("warn", self.warn),
            ("danger", self.danger),
            ("cell-text", self.cell_text),
            ("live-ring", self.live_ring),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        out.extend(
            self.heat
                .iter()
                .enumerate()
                .map(|(i, v)| (format!("heat-{i}"), *v)),
        );
        out.extend(
            self.div
                .iter()
                .enumerate()
                .map(|(i, v)| (format!("div-{i}"), *v)),
        );
        out.extend(
            self.series
                .iter()
                .enumerate()
                .map(|(i, v)| (format!("series-{}", i + 1), *v)),
        );
        out
    }

    /// A token as a GPUI colour.
    pub fn color(hex: &str) -> Hsla {
        rgba_from_hex(hex).into()
    }

    /// `hex` at the palette's tint opacity, as `#rrggbbaa`.
    fn tint(&self, hex: &str) -> String {
        with_alpha(hex, self.tint_alpha)
    }

    /// Whether borders are meant to be seen as lines in their own right.
    fn strong_borders(&self) -> bool {
        contrast(self.border_strong, self.bg) > 4.5
    }

    /// Text drawn on a meaning colour (ok / warn / danger backgrounds).
    fn on_meaning(&self) -> &'static str {
        if self.dark {
            self.bg
        } else {
            "#ffffff"
        }
    }

    /// This palette as a gpui-kit theme, so gpui-kit's own components
    /// (buttons, inputs, lists, tabs, menus...) draw with it.
    /// The code editor's colors (the Lua tab): the page's background, a
    /// faint band on the line being edited, and syntax in the palette's
    /// accent and chart colours.
    fn highlight(&self) -> serde_json::Value {
        let p = self;
        let color = |c: &str| serde_json::json!({ "color": c });
        serde_json::json!({
            "editor.background": p.bg,
            "editor.foreground": p.text,
            "editor.gutter.background": p.bg,
            "editor.active_line.background": with_alpha(p.text, 0.05),
            "editor.line_number": p.faint,
            "editor.active_line_number": p.muted,
            "editor.invisible": p.faint,
            "syntax": {
                "comment": { "color": p.faint, "font_style": "italic" },
                "comment.doc": { "color": p.faint, "font_style": "italic" },
                "keyword": color(p.accent),
                "string": color(p.series[2]),
                "string.escape": color(p.series[2]),
                "number": color(p.series[5]),
                "boolean": color(p.series[5]),
                "constant": color(p.series[5]),
                "function": color(p.series[3]),
                "constructor": color(p.series[3]),
                "operator": color(p.muted),
                "punctuation": color(p.muted),
                "punctuation.bracket": color(p.muted),
                "punctuation.delimiter": color(p.muted),
                "property": color(p.text),
                "variable": color(p.text),
                "variable.special": color(p.accent),
                "type": color(p.series[4]),
            },
        })
    }

    pub fn theme_config(&self, name: &str, accent: Option<&Accent>, font_size: f32) -> ThemeConfig {
        let p = self;
        let pairs: Vec<(&str, String)> = vec![
            ("background", p.bg.to_string()),
            ("foreground", p.text.to_string()),
            ("border", p.border.to_string()),
            ("window.border", p.border.to_string()),
            (
                "overlay",
                (if p.dark { "#0000008c" } else { "#0f172a4d" }).to_string(),
            ),
            ("caret", p.text.to_string()),
            ("ring", p.accent.to_string()),
            ("selection.background", with_alpha(p.accent, 0.32)),
            ("accent.background", p.raised.to_string()),
            ("accent.foreground", p.text.to_string()),
            ("muted.background", p.raised.to_string()),
            ("muted.foreground", p.muted.to_string()),
            ("primary.background", p.accent.to_string()),
            ("primary.hover.background", p.accent_hover.to_string()),
            ("primary.active.background", p.accent_hover.to_string()),
            ("primary.foreground", p.on_accent.to_string()),
            ("secondary.background", p.raised.to_string()),
            ("secondary.hover.background", p.overlay.to_string()),
            ("secondary.active.background", p.overlay.to_string()),
            ("secondary.foreground", p.text.to_string()),
            ("popover.background", p.overlay.to_string()),
            ("popover.foreground", p.text.to_string()),
            ("input.border", p.border_strong.to_string()),
            ("danger.background", p.danger.to_string()),
            ("danger.foreground", p.on_meaning().to_string()),
            ("success.background", p.ok.to_string()),
            ("success.foreground", p.on_meaning().to_string()),
            ("warning.background", p.warn.to_string()),
            ("warning.foreground", p.on_meaning().to_string()),
            ("info.background", p.accent.to_string()),
            ("info.foreground", p.on_accent.to_string()),
            ("sidebar.background", p.chrome.to_string()),
            ("sidebar.foreground", p.text.to_string()),
            ("sidebar.border", p.border.to_string()),
            ("sidebar.accent.background", p.raised.to_string()),
            ("sidebar.accent.foreground", p.text.to_string()),
            ("sidebar.primary.background", p.accent.to_string()),
            ("sidebar.primary.foreground", p.on_accent.to_string()),
            ("title_bar.background", p.chrome.to_string()),
            ("title_bar.border", p.border.to_string()),
            ("status_bar.background", p.chrome.to_string()),
            ("status_bar.border", p.border.to_string()),
            ("tab_bar.background", p.chrome.to_string()),
            ("tab_bar.segmented.background", p.raised.to_string()),
            ("tab.background", p.chrome.to_string()),
            ("tab.foreground", p.muted.to_string()),
            ("tab.active.background", p.panel.to_string()),
            ("tab.active.foreground", p.text.to_string()),
            ("list.background", p.panel.to_string()),
            ("list.even.background", p.panel.to_string()),
            ("list.head.background", p.chrome.to_string()),
            ("list.hover.background", p.raised.to_string()),
            ("list.active.background", p.tint(p.accent)),
            ("list.active.border", p.accent.to_string()),
            ("list.highlight.foreground", p.accent.to_string()),
            ("table.background", p.panel.to_string()),
            ("table.head.foreground", p.muted.to_string()),
            ("table.row.border", p.border.to_string()),
            ("group_box.background", p.panel.to_string()),
            ("group_box.foreground", p.text.to_string()),
            ("accordion.background", p.panel.to_string()),
            ("description_list_label.background", p.chrome.to_string()),
            ("description_list_label.foreground", p.muted.to_string()),
            ("link", p.accent.to_string()),
            ("link.hover", p.accent_hover.to_string()),
            ("link.active", p.accent.to_string()),
            ("drag_border", p.accent.to_string()),
            ("drop_target.background", p.tint(p.accent)),
            ("progress_bar.background", p.accent.to_string()),
            ("slider.bar.background", p.accent.to_string()),
            (
                "slider.thumb.background",
                knob(p.accent, p.on_accent).to_string(),
            ),
            ("switch.background", p.raised.to_string()),
            ("skeleton.background", p.raised.to_string()),
            ("scrollbar.background", "#00000000".to_string()),
            ("scrollbar.thumb.background", p.border_strong.to_string()),
            ("scrollbar.thumb.hover.background", p.faint.to_string()),
            ("chart.1", p.series[0].to_string()),
            ("chart.2", p.series[1].to_string()),
            ("chart.3", p.series[2].to_string()),
            ("chart.4", p.series[3].to_string()),
            ("chart.5", p.series[4].to_string()),
            ("chart.grid", p.border.to_string()),
            ("chart.bullish", p.ok.to_string()),
            ("chart.bearish", p.danger.to_string()),
        ];
        let mut colors: serde_json::Map<String, serde_json::Value> = pairs
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.into()))
            .collect();
        if let Some(a) = accent {
            let tint = with_alpha(&a.accent, p.tint_alpha);
            let knob = knob(&a.accent, &a.on_accent).to_string();
            for (key, value) in [
                ("ring", &a.accent),
                ("primary.background", &a.accent),
                ("primary.hover.background", &a.hover),
                ("primary.active.background", &a.hover),
                ("primary.foreground", &a.on_accent),
                ("info.background", &a.accent),
                ("info.foreground", &a.on_accent),
                ("sidebar.primary.background", &a.accent),
                ("sidebar.primary.foreground", &a.on_accent),
                ("list.active.border", &a.accent),
                ("list.highlight.foreground", &a.accent),
                ("link", &a.accent),
                ("link.hover", &a.hover),
                ("link.active", &a.accent),
                ("drag_border", &a.accent),
                ("progress_bar.background", &a.accent),
                ("slider.bar.background", &a.accent),
                ("slider.thumb.background", &knob),
                ("chart.1", &a.accent),
                ("list.active.background", &tint),
                ("drop_target.background", &tint),
            ] {
                colors.insert(key.into(), value.clone().into());
            }
            colors.insert(
                "selection.background".into(),
                with_alpha(&a.accent, 0.32).into(),
            );
        }
        // gpui-kit mixes its buttons' fills from the border colour, which
        // turns grey and heavy where borders are strong (Contrast).
        if p.strong_borders() {
            let accent = accent.map_or(p.accent, |a| &a.accent);
            for (key, value) in [
                ("button.background", p.panel.to_string()),
                ("button.hover.background", p.raised.to_string()),
                ("button.active.background", p.tint(accent)),
            ] {
                colors.insert(key.into(), value.into());
            }
        }
        let set = serde_json::json!({
            "name": "LibreTune",
            "themes": [{
                "name": name,
                "mode": if p.dark { "dark" } else { "light" },
                "font.size": font_size,
                "font.family": text::UI_FONT,
                "mono_font.family": text::NUM_FONT,
                "mono_font.size": text::CELL,
                "radius": 6,
                "radius.lg": 8,
                "colors": colors,
                "highlight": p.highlight(),
            }],
        });
        let mut set: ThemeSet =
            serde_json::from_value(set).expect("the generated theme matches gpui-kit's schema");
        set.themes.remove(0)
    }
}

/// Text sizes in pixels, from `lt.css` (`--fs-body`, `.t-label`, ...).
/// Use these, not gpui's rem helpers (`text_xs` is 12 px: too small).
/// Fonts and text sizes, from `lt.css` and the canvas screens. Sizes are px
/// at the default text size; the user's text-size setting scales them. The
/// whole scale is here; later milestones use the sizes the frame doesn't.
#[allow(dead_code)]
pub mod text {
    /// UI text (`--font-ui`), bundled in `assets/fonts`.
    pub const UI_FONT: &str = "Inter";
    /// Numbers, values and cells (`--font-num`), bundled in `assets/fonts`.
    pub const NUM_FONT: &str = "IBM Plex Mono";

    /// Page headings (`.t-display`, the canvas's page `h1`).
    pub const DISPLAY: f32 = 20.0;
    /// Panel titles (`.t-title`).
    pub const TITLE: f32 = 15.0;
    /// Section titles (`.t-section`).
    pub const SECTION: f32 = 13.5;
    /// Body text (`--fs-body`; compact is a pixel smaller).
    pub const BODY: f32 = 13.0;
    /// Tree rows (`.ti`), field rows (`.fr`), menu items (`.mi`).
    pub const ROW: f32 = 13.0;
    /// Buttons, tabs, fields, selects, notes, page subtitles (`.btn`, `.tab`).
    pub const CONTROL: f32 = 12.5;
    /// Small buttons, segments, pills, chips, the status bar, card labels
    /// (`.btn.sm`, `.seg`, `.pill`, `.card .lab`).
    pub const SMALL: f32 = 12.0;
    /// Field and readout labels (`.t-label`).
    pub const LABEL: f32 = 12.0;
    /// Captions and help text (`.t-caption`).
    pub const CAPTION: f32 = 11.5;
    /// Overlines, tags, keys, the title bar's second line (`.t-over`, `.tag`).
    pub const TINY: f32 = 11.0;
    /// Table cells (`--fs-cell`).
    pub const CELL: f32 = 13.0;
    /// Big readouts (`.t-num-xl`).
    pub const NUM_XL: f32 = 44.0;
    /// Medium readouts (`.t-num-lg`).
    pub const NUM_LG: f32 = 24.0;
}

/// Control and row heights, from `lt.css` (`--h-control` ...).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub control: f32,
    pub row: f32,
    pub tree: f32,
    pub tab: f32,
    pub field_row: f32,
}

/// `.lt` (comfortable).
pub const COMFORTABLE: Metrics = Metrics {
    control: 28.0,
    row: 30.0,
    tree: 27.0,
    tab: 34.0,
    field_row: 40.0,
};
/// `.lt.compact`.
pub const COMPACT: Metrics = Metrics {
    control: 24.0,
    row: 25.0,
    tree: 24.0,
    tab: 30.0,
    field_row: 32.0,
};

/// A palette resolved to GPUI colours, with the user's accent applied. What
/// LibreTune's own views draw with (gpui-kit's components read [`Theme`]).
/// The whole `lt.css` set; the table, chart and dashboard milestones use the
/// tokens the frame doesn't.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct Colors {
    pub bg: Hsla,
    pub chrome: Hsla,
    pub panel: Hsla,
    pub raised: Hsla,
    pub overlay: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub on_accent: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_tint: Hsla,
    /// A switch's knob or a radio's dot on the accent.
    pub knob: Hsla,
    pub ok: Hsla,
    pub ok_tint: Hsla,
    pub warn: Hsla,
    pub warn_tint: Hsla,
    pub danger: Hsla,
    pub danger_tint: Hsla,
    pub heat: [Hsla; 8],
    /// Values between two heat colours blend them, instead of taking the
    /// nearer one.
    pub heat_blends: bool,
    pub div: [Hsla; 8],
    pub series: [Hsla; 6],
    pub cell_text: Hsla,
    pub live_ring: Hsla,
    pub cell_line: Hsla,
    /// Borders seen as lines in their own right (Contrast): not for fills.
    pub strong_borders: bool,
    pub dark: bool,
}

impl Colors {
    pub fn new(p: &Palette, accent: Option<&Accent>) -> Self {
        let c = Palette::color;
        let tint = |hex: &str| c(&with_alpha(hex, p.tint_alpha));
        let (acc, hover, on) = match accent {
            Some(a) => (a.accent.as_str(), a.hover.as_str(), a.on_accent.as_str()),
            None => (p.accent, p.accent_hover, p.on_accent),
        };
        let mut series = p.series.map(c);
        if accent.is_some() {
            series[0] = c(acc);
        }
        Self {
            bg: c(p.bg),
            chrome: c(p.chrome),
            panel: c(p.panel),
            raised: c(p.raised),
            overlay: c(p.overlay),
            border: c(p.border),
            border_strong: c(p.border_strong),
            text: c(p.text),
            muted: c(p.muted),
            faint: c(p.faint),
            on_accent: c(on),
            accent: c(acc),
            accent_hover: c(hover),
            accent_tint: tint(acc),
            knob: c(knob(acc, on)),
            ok: c(p.ok),
            ok_tint: tint(p.ok),
            warn: c(p.warn),
            warn_tint: tint(p.warn),
            danger: c(p.danger),
            danger_tint: tint(p.danger),
            heat: p.heat.map(c),
            heat_blends: false,
            div: p.div.map(c),
            series,
            cell_text: c(p.cell_text),
            live_ring: c(p.live_ring),
            cell_line: gpui_kit::black().opacity(p.line_alpha),
            strong_borders: p.strong_borders(),
            dark: p.dark,
        }
    }

    /// With the Vivid table colours in place of the theme's.
    pub fn vivid(mut self) -> Self {
        let ramp = if self.dark { VIVID_NIGHT } else { VIVID_DAY };
        self.heat = ramp.map(Palette::color);
        self.heat_blends = true;
        self
    }

    /// The live trail over a table's values: the accent, unless the
    /// values' colours would hide it.
    pub fn trail(&self) -> Hsla {
        if self.heat_blends {
            self.live_ring
        } else {
            self.accent
        }
    }

    /// The heat colour `t` of the way from the lowest value (0) to the
    /// highest (1).
    pub fn heat_at(&self, t: f32) -> Hsla {
        let last = self.heat.len() - 1;
        let t = if t.is_finite() { t.clamp(0., 1.) } else { 0.5 };
        let at = t * self.heat.len() as f32;
        if !self.heat_blends {
            return self.heat[(at as usize).min(last)];
        }
        // Each colour is plain in the middle of its eighth.
        let at = (at - 0.5).clamp(0., last as f32);
        let i = at as usize;
        let f = at - i as f32;
        let (a, b) = (self.heat[i].to_rgb(), self.heat[(i + 1).min(last)].to_rgb());
        let mix = |a: f32, b: f32| a + (b - a) * f;
        gpui_kit::Rgba {
            r: mix(a.r, b.r),
            g: mix(a.g, b.g),
            b: mix(a.b, b.b),
            a: 1.0,
        }
        .into()
    }
}

/// WCAG contrast between two colours (`#rrggbb`), 1 to 21.
fn contrast(a: &str, b: &str) -> f32 {
    let luminance = |hex: &str| {
        let c = rgba_from_hex(hex);
        let l = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * l(c.r) + 0.7152 * l(c.g) + 0.0722 * l(c.b)
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// What sits on an accent fill without being text (a switch's knob, a
/// radio's dot): white, or the accent's text colour when the accent is too
/// light for white to show.
fn knob<'a>(accent: &str, on_accent: &'a str) -> &'a str {
    if contrast("#ffffff", accent) < 2.0 {
        on_accent
    } else {
        "#ffffff"
    }
}

fn normalize_hex(hex: &str) -> Option<String> {
    let h = hex.trim().trim_start_matches('#');
    (h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("#{}", h.to_ascii_lowercase()))
}

/// `c` moved `amount` of the way toward white (`to` = 1) or black (`to` = 0).
fn mix(c: Rgba, to: f32, amount: f32) -> Rgba {
    let m = |v: f32| v + (to - v) * amount;
    Rgba {
        r: m(c.r),
        g: m(c.g),
        b: m(c.b),
        a: c.a,
    }
}

fn to_hex(c: Rgba) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
}

fn rgba_from_hex(hex: &str) -> Rgba {
    let h = hex.trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0) as f32 / 255.0;
    Rgba {
        r: byte(0),
        g: byte(2),
        b: byte(4),
        a: if h.len() >= 8 { byte(6) } else { 1.0 },
    }
}

fn with_alpha(hex: &str, alpha: f32) -> String {
    format!(
        "{}{:02x}",
        &hex[..7],
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// The `#rrggbb` tokens of the CSS block that starts with `selector{`.
    fn css_block(css: &str, selector: &str) -> HashMap<String, String> {
        let start = css.find(&format!("{selector}{{")).expect("block present");
        let body = &css[start..start + css[start..].find('}').unwrap()];
        body.split(';')
            .filter_map(|decl| {
                let (name, value) = decl.split_once(':')?;
                let name = name.trim().rsplit("--").next()?.to_string();
                let value = value.trim();
                (decl.contains("--") && value.len() == 7 && value.starts_with('#'))
                    .then(|| (name, value.to_string()))
            })
            .collect()
    }

    fn assert_matches_css(palette: &Palette, selector: &str) {
        assert_matches_css_over(palette, &[selector]);
    }

    /// `selectors` are applied in order, later blocks overriding earlier ones
    /// (Ink is Graphite with some tokens replaced).
    fn assert_matches_css_over(palette: &Palette, selectors: &[&str]) {
        let css = include_str!("../../../docs/gpui/lt.css");
        let mut tokens = HashMap::new();
        for selector in selectors {
            tokens.extend(css_block(css, selector));
        }
        let selector = selectors.join(" + ");
        let ours: HashMap<String, String> = palette
            .tokens()
            .into_iter()
            .map(|(k, v)| (k, v.to_string()))
            .collect();
        for (name, value) in &tokens {
            assert_eq!(
                ours.get(name),
                Some(value),
                "--{name} in `{selector}` differs from lt.css"
            );
        }
        for name in ours.keys() {
            assert!(
                tokens.contains_key(name),
                "--{name} is not in `{selector}` of lt.css"
            );
        }
    }

    /// The themes with whole blocks in `lt.css`: class, night, day.
    const OTHERS: [(&str, Palette, Palette); 8] = [
        ("carbon", CARBON_NIGHT, CARBON_DAY),
        ("slate", SLATE_NIGHT, SLATE_DAY),
        ("ember", EMBER_NIGHT, EMBER_DAY),
        ("lager", LAGER_NIGHT, LAGER_DAY),
        ("cobalt", COBALT_NIGHT, COBALT_DAY),
        ("dusk", DUSK_NIGHT, DUSK_DAY),
        ("pine", PINE_NIGHT, PINE_DAY),
        ("contrast", CONTRAST_NIGHT, CONTRAST_DAY),
    ];

    #[test]
    fn night_palette_is_lt_css() {
        assert_matches_css(&GRAPHITE_NIGHT, ".lt");
    }

    #[test]
    fn day_palette_is_lt_css() {
        assert_matches_css(&GRAPHITE_DAY, ".lt.day");
    }

    #[test]
    fn ink_palettes_are_lt_css() {
        assert_matches_css_over(&INK_NIGHT, &[".lt", ".lt.ink"]);
        assert_matches_css_over(&INK_DAY, &[".lt", ".lt.day", ".lt.ink.day"]);
    }

    #[test]
    fn the_other_palettes_are_lt_css() {
        for (name, night, day) in OTHERS {
            assert_matches_css(&night, &format!(".lt.{name}"));
            assert_matches_css(&day, &format!(".lt.{name}.day"));
            assert!(night.dark && !day.dark, "{name}");
        }
    }

    #[test]
    fn the_other_palettes_are_readable() {
        for (name, night, day) in OTHERS {
            // Contrast is held to the stricter level.
            let strict = name == "contrast";
            let least = if strict { 7.0 } else { 4.5 };
            let cell = if strict { 6.5 } else { 4.5 };
            for p in [night, day] {
                let check = |what: &str, on: &str, min: f32| {
                    let ratio = contrast(what, on);
                    assert!(ratio >= min, "{name}: {what} on {on} is {ratio:.2}");
                };
                for ground in [p.bg, p.panel, p.raised] {
                    check(p.text, ground, 7.0);
                    check(p.muted, ground, least);
                    check(p.faint, ground, 3.0);
                }
                check(p.on_accent, p.accent, least);
                for meaning in [p.accent, p.ok, p.warn, p.danger] {
                    check(meaning, p.panel, least);
                }
                for fill in p.heat.iter().chain(&p.div) {
                    check(p.cell_text, fill, cell);
                }
                for line in p.series {
                    check(line, p.panel, 3.0);
                }
            }
        }
    }

    #[test]
    fn vivid_is_lt_css_and_readable_in_every_theme() {
        let css = include_str!("../../../docs/gpui/lt.css");
        for (ramp, selector) in [(VIVID_NIGHT, ".lt.vivid"), (VIVID_DAY, ".lt.vivid.day")] {
            let tokens: HashMap<String, String> = css_block(css, selector).into_iter().collect();
            for (i, colour) in ramp.iter().enumerate() {
                assert_eq!(tokens[&format!("heat-{i}")], *colour, "{selector}");
            }
        }
        let main = [
            ("graphite", GRAPHITE_NIGHT, GRAPHITE_DAY),
            ("ink", INK_NIGHT, INK_DAY),
        ];
        for (name, night, day) in main.into_iter().chain(OTHERS) {
            for (p, ramp) in [(night, VIVID_NIGHT), (day, VIVID_DAY)] {
                for fill in ramp {
                    let ratio = contrast(p.cell_text, fill);
                    assert!(ratio >= 4.5, "{name}: {fill} is {ratio:.2}");
                }
            }
        }
    }

    #[test]
    fn heat_is_banded_or_blended() {
        let calm = Colors::new(&GRAPHITE_NIGHT, None);
        for (i, colour) in calm.heat.iter().enumerate() {
            assert_eq!(calm.heat_at((i as f32 + 0.1) / 8.), *colour);
            assert_eq!(calm.heat_at((i as f32 + 0.9) / 8.), *colour);
        }
        assert_eq!(calm.heat_at(1.0), calm.heat[7]);
        assert_eq!(calm.heat_at(f32::NAN), calm.heat[4], "the middle");
        let vivid = calm.vivid();
        let near = |a: Hsla, b: Hsla| {
            let (a, b) = (a.to_rgb(), b.to_rgb());
            (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs() < 0.01
        };
        assert!(near(vivid.heat_at(0.), vivid.heat[0]));
        assert!(near(vivid.heat_at(1.), vivid.heat[7]));
        assert!(near(vivid.heat_at(2.5 / 8.), vivid.heat[2]));
        assert!(!near(vivid.heat_at(3. / 8.), vivid.heat_at(2.7 / 8.)));
    }

    #[test]
    fn a_knob_shows_on_a_light_accent() {
        assert_eq!(knob("#5b9cff", "#0a1424"), "#ffffff");
        assert_eq!(knob("#ededed", "#0a0a0a"), "#0a0a0a");
        for (name, night, day) in OTHERS {
            for p in [night, day] {
                let ratio = contrast(knob(p.accent, p.on_accent), p.accent);
                assert!(ratio >= 2.0, "{name}: {ratio:.2}");
            }
        }
    }

    #[test]
    fn palettes_become_valid_gpui_kit_themes() {
        let night = GRAPHITE_NIGHT.theme_config("n", None, 14.0);
        let day = INK_DAY.theme_config("d", None, 15.0);
        assert!(night.mode.is_dark());
        assert!(!day.mode.is_dark());
        assert_eq!(night.font_size, Some(14.0));
        assert_eq!(day.font_size, Some(15.0));
    }

    #[test]
    fn only_contrast_sets_its_own_button_fills() {
        let fill = |p: &Palette| {
            let colors = p.theme_config("t", None, 14.0).colors;
            serde_json::to_value(&colors).unwrap()["button.active.background"].clone()
        };
        assert_eq!(fill(&CONTRAST_DAY), "#0046b824");
        assert!(fill(&CONTRAST_NIGHT).is_string());
        assert!(fill(&GRAPHITE_NIGHT).is_null() && fill(&INK_DAY).is_null());
        for (name, night, day) in OTHERS.iter().filter(|(name, ..)| *name != "contrast") {
            assert!(fill(night).is_null() && fill(day).is_null(), "{name}");
        }
    }

    #[test]
    fn a_chosen_accent_replaces_the_palettes_own() {
        let accent = Accent::derive("#E5604F", true).unwrap();
        assert_eq!(accent.accent, "#e5604f");
        let config = GRAPHITE_NIGHT.theme_config("n", Some(&accent), 14.0);
        let json = serde_json::to_value(&config.colors).unwrap();
        assert_eq!(json["primary.background"], "#e5604f");
        assert_eq!(json["list.active.background"], "#e5604f29");
        let colors = Colors::new(&GRAPHITE_NIGHT, Some(&accent));
        assert_eq!(colors.accent, Palette::color("#e5604f"));
        assert_eq!(colors.series[0], colors.accent);
        assert_eq!(colors.ok, Palette::color(GRAPHITE_NIGHT.ok));
    }

    #[test]
    fn accent_hover_and_text_follow_the_seed() {
        let night = Accent::derive("#5b9cff", true).unwrap();
        let day = Accent::derive("5b9cff", false).unwrap();
        let lum = |h: &str| {
            let c = rgba_from_hex(h);
            c.r + c.g + c.b
        };
        assert!(lum(&night.hover) > lum("#5b9cff"), "lighter at night");
        assert!(lum(&day.hover) < lum("#5b9cff"), "darker by day");
        assert_eq!(
            Accent::derive("#ffe066", true).unwrap().on_accent,
            "#0a1424"
        );
        assert_eq!(
            Accent::derive("#1f3f6e", true).unwrap().on_accent,
            "#ffffff"
        );
        assert_eq!(Accent::derive("blue", true), None);
        assert_eq!(Accent::derive("#12345", true), None);
    }

    #[test]
    fn density_heights_are_lt_css() {
        assert_eq!(COMFORTABLE.control, css_px("--h-control:", "--h-control"));
        assert_eq!(COMFORTABLE.tree, css_px("--h-tree:", "--h-tree"));
        assert_eq!(COMFORTABLE.tab, css_px("--h-tab:", "--h-tab"));
        let compact = |token: &str| css_px(&format!(".lt.compact{{ {}", "--h-control"), token);
        assert_eq!(COMPACT.control, compact("--h-control"));
        assert_eq!(COMPACT.row, compact("--h-row"));
        assert_eq!(COMPACT.tree, compact("--h-tree"));
        assert_eq!(COMPACT.tab, compact("--h-tab"));
        assert_eq!(COMPACT.field_row, compact("--h-field-row"));
        assert_eq!(COMFORTABLE.row, css_px("--h-row:", "--h-row"));
        assert_eq!(
            COMFORTABLE.field_row,
            css_px("--h-field-row:", "--h-field-row")
        );
    }

    /// `property` (e.g. `font-size`) of the rule or token `selector` in lt.css, in px.
    fn css_px(selector: &str, property: &str) -> f32 {
        let css = include_str!("../../../docs/gpui/lt.css");
        let start = css
            .find(selector)
            .unwrap_or_else(|| panic!("{selector} in lt.css"));
        let rest = &css[start..];
        let at = rest.find(&format!("{property}:")).unwrap() + property.len() + 1;
        rest[at..rest[at..].find("px").unwrap() + at]
            .trim()
            .parse()
            .unwrap()
    }

    #[test]
    fn text_sizes_are_lt_css() {
        assert_eq!(text::BODY, css_px("--fs-body:", "--fs-body"));
        assert_eq!(text::CELL, css_px("--fs-cell:", "--fs-cell"));
        assert_eq!(text::DISPLAY, css_px(".t-display{", "font-size"));
        assert_eq!(text::TITLE, css_px(".t-title{", "font-size"));
        assert_eq!(text::SECTION, css_px(".t-section{", "font-size"));
        assert_eq!(text::LABEL, css_px(".t-label{", "font-size"));
        assert_eq!(text::CAPTION, css_px(".t-caption{", "font-size"));
        assert_eq!(text::TINY, css_px(".t-over{", "font-size"));
        assert_eq!(text::TINY, css_px(".tag{", "font-size"));
        assert_eq!(text::ROW, css_px(".ti{", "font-size"));
        assert_eq!(text::ROW, css_px(".mi{", "font-size"));
        assert_eq!(text::CONTROL, css_px(".btn{", "font-size"));
        assert_eq!(text::CONTROL, css_px(".tab{", "font-size"));
        assert_eq!(text::SMALL, css_px(".btn.sm{", "font-size"));
        assert_eq!(text::SMALL, css_px(".pill{", "font-size"));
        assert_eq!(text::SMALL, css_px(".card .lab{", "font-size"));
        assert_eq!(text::NUM_XL, css_px(".t-num-xl{", "font-size"));
        assert_eq!(text::NUM_LG, css_px(".t-num-lg{", "font-size"));
        let css = include_str!("../../../docs/gpui/lt.css");
        assert!(css.contains(&format!("--font-ui:{},", text::UI_FONT)));
        assert!(css.contains(&format!("--font-num:'{}',", text::NUM_FONT)));
    }

    #[test]
    fn hex_with_alpha() {
        assert_eq!(with_alpha("#5b9cff", 0.16), "#5b9cff29");
        let c = rgba_from_hex("#ff000080");
        assert_eq!((c.r, c.g, c.b), (1.0, 0.0, 0.0));
        assert!((c.a - 0.5).abs() < 0.01);
    }
}
