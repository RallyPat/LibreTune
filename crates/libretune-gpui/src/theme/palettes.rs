//! The themes beside Graphite and Ink: each a night and a day palette, whole
//! (nothing taken from Graphite), as in `docs/gpui/lt.css`.

use super::Palette;

/// Carbon, night (`.lt.carbon`): true black, no tint. Only the data has colour.
pub const CARBON_NIGHT: Palette = Palette {
    bg: "#000000",
    chrome: "#0a0a0a",
    panel: "#0f0f0f",
    raised: "#1a1a1a",
    overlay: "#1f1f1f",
    border: "#262626",
    border_strong: "#404040",
    text: "#f2f2f2",
    muted: "#a3a3a3",
    faint: "#7d7d7d",
    on_accent: "#0a0a0a",
    accent: "#ededed",
    accent_hover: "#ffffff",
    ok: "#46b882",
    warn: "#e3a64a",
    danger: "#f0604d",
    heat: [
        "#13263b", "#163540", "#1a4344", "#295041", "#465a3a", "#635d33", "#7e5a2f", "#96502c",
    ],
    div: [
        "#1f3f6e", "#24456f", "#273f5c", "#1c1f24", "#25211c", "#5b4126", "#7a4c22", "#94541f",
    ],
    series: [
        "#ededed", "#e3a64a", "#46b882", "#c38bf0", "#ef7a8e", "#5b9cff",
    ],
    cell_text: "#f5f5f5",
    live_ring: "#ffd23f",
    line_alpha: 0.3,
    tint_alpha: 0.15,
    dark: true,
};

/// Carbon, day (`.lt.carbon.day`).
pub const CARBON_DAY: Palette = Palette {
    bg: "#f2f2f2",
    chrome: "#fafafa",
    panel: "#ffffff",
    raised: "#f0f0f0",
    overlay: "#ffffff",
    border: "#dedede",
    border_strong: "#c2c2c2",
    text: "#111111",
    muted: "#555555",
    faint: "#707070",
    on_accent: "#ffffff",
    accent: "#1a1a1a",
    accent_hover: "#000000",
    ok: "#1b8757",
    warn: "#96610f",
    danger: "#c23a27",
    heat: [
        "#e6eef7", "#dfeeef", "#e2f0e0", "#eef1d8", "#f6edcc", "#f8e1bd", "#f6d0a8", "#f0bd94",
    ],
    div: [
        "#cfe0f7", "#dbe7f6", "#e7eef6", "#f1f2f4", "#f6efe4", "#f4dfc2", "#f0cc9f", "#eab67c",
    ],
    series: [
        "#1a1a1a", "#b4740f", "#1f9a63", "#8d4fd1", "#cc3f5c", "#2f6fe4",
    ],
    cell_text: "#141414",
    live_ring: "#d9480f",
    line_alpha: 0.07,
    tint_alpha: 0.09,
    dark: false,
};

/// Slate, night (`.lt.slate`): a softer grey night, for eyes that find black harsh.
pub const SLATE_NIGHT: Palette = Palette {
    bg: "#262b33",
    chrome: "#2b3039",
    panel: "#303641",
    raised: "#3a414d",
    overlay: "#3d4552",
    border: "#434b58",
    border_strong: "#596374",
    text: "#eceff4",
    muted: "#b4bdca",
    faint: "#929daf",
    on_accent: "#14222b",
    accent: "#8ec5dc",
    accent_hover: "#a9d5e7",
    ok: "#8fcf9b",
    warn: "#ebc26f",
    danger: "#f28f86",
    heat: [
        "#2f465f", "#305262", "#335d60", "#40655a", "#576a50", "#6d6a4b", "#7f6648", "#8d5e49",
    ],
    div: [
        "#2f568a", "#335880", "#365270", "#343f4f", "#40403f", "#634f3b", "#7c5936", "#8f5f34",
    ],
    series: [
        "#8ec5dc", "#ebc26f", "#8fcf9b", "#cba8ee", "#f09bab", "#7fa9f0",
    ],
    cell_text: "#f4f6f9",
    live_ring: "#ffffff",
    line_alpha: 0.16,
    tint_alpha: 0.17,
    dark: true,
};

/// Slate, day (`.lt.slate.day`).
pub const SLATE_DAY: Palette = Palette {
    bg: "#e6e9ee",
    chrome: "#eff1f5",
    panel: "#f8f9fb",
    raised: "#e9ecf1",
    overlay: "#ffffff",
    border: "#d0d6df",
    border_strong: "#b3bcc9",
    text: "#242a35",
    muted: "#505b6c",
    faint: "#667082",
    on_accent: "#ffffff",
    accent: "#2f6e8c",
    accent_hover: "#275d77",
    ok: "#2c7a4b",
    warn: "#8a5d10",
    danger: "#b8423a",
    heat: [
        "#dde7f1", "#d9e8ea", "#dbe9de", "#e5ebd8", "#eee8d0", "#f1dfc6", "#efd2b8", "#eac4aa",
    ],
    div: [
        "#cfe0f7", "#dbe7f6", "#e7eef6", "#f1f2f4", "#f6efe4", "#f4dfc2", "#f0cc9f", "#eab67c",
    ],
    series: [
        "#2f6e8c", "#a56a12", "#2c7a4b", "#7d55b5", "#b84863", "#3565c4",
    ],
    cell_text: "#232933",
    live_ring: "#242a35",
    line_alpha: 0.08,
    tint_alpha: 0.13,
    dark: false,
};

/// Ember, night (`.lt.ember`): warm and dim, like old instrument lighting. For driving at night.
pub const EMBER_NIGHT: Palette = Palette {
    bg: "#0f0a08",
    chrome: "#150e0b",
    panel: "#19110d",
    raised: "#241914",
    overlay: "#2a1d17",
    border: "#33241c",
    border_strong: "#51392c",
    text: "#f3dcc8",
    muted: "#b99c87",
    faint: "#8c7261",
    on_accent: "#230e02",
    accent: "#f58a3c",
    accent_hover: "#ffa361",
    ok: "#8fb35c",
    warn: "#f0d35e",
    danger: "#ff5b4a",
    heat: [
        "#1c1410", "#2e1b11", "#422113", "#552514", "#682a15", "#7a3217", "#8a3c18", "#994819",
    ],
    div: [
        "#23405c", "#28425a", "#2b3b49", "#25221f", "#2c1f17", "#53331d", "#74401b", "#934d1a",
    ],
    series: [
        "#f58a3c", "#f0d35e", "#8fb35c", "#c9a0d8", "#f08a8a", "#7fb0b8",
    ],
    cell_text: "#fbe9d9",
    live_ring: "#fff3e0",
    line_alpha: 0.25,
    tint_alpha: 0.16,
    dark: true,
};

/// Ember, day (`.lt.ember.day`).
pub const EMBER_DAY: Palette = Palette {
    bg: "#efece8",
    chrome: "#f6f4f1",
    panel: "#fdfcfb",
    raised: "#f1eeea",
    overlay: "#ffffff",
    border: "#ddd7d0",
    border_strong: "#c4bbb1",
    text: "#231a14",
    muted: "#65564a",
    faint: "#7b6c60",
    on_accent: "#ffffff",
    accent: "#a65300",
    accent_hover: "#8a4500",
    ok: "#4d7a26",
    warn: "#7d6400",
    danger: "#b8172f",
    heat: [
        "#f6efe6", "#f7ead9", "#f8e4cb", "#f8dcbc", "#f7d3ac", "#f5c99d", "#f2bf90", "#edb384",
    ],
    div: [
        "#cfe0f7", "#dbe7f6", "#e7eef6", "#f1f2f4", "#f6efe4", "#f4dfc2", "#f0cc9f", "#eab67c",
    ],
    series: [
        "#a65300", "#8a6a00", "#4d7a26", "#8550a5", "#b83c5a", "#2c7480",
    ],
    cell_text: "#241b15",
    live_ring: "#231a14",
    line_alpha: 0.08,
    tint_alpha: 0.11,
    dark: false,
};

/// Lager, night (`.lt.lager`): amber gold on asphalt grey, with cool steel.
pub const LAGER_NIGHT: Palette = Palette {
    bg: "#121314",
    chrome: "#181a1b",
    panel: "#1c1e20",
    raised: "#25282a",
    overlay: "#2a2d30",
    border: "#303437",
    border_strong: "#4a5054",
    text: "#f7f3ea",
    muted: "#aaa9a4",
    faint: "#7f8080",
    on_accent: "#1f1300",
    accent: "#f7a11b",
    accent_hover: "#ffb84a",
    ok: "#5fbf83",
    warn: "#f5e663",
    danger: "#f4624e",
    heat: [
        "#232a31", "#2b343c", "#363d40", "#45443b", "#584a33", "#6b502a", "#7c5622", "#8d5b1a",
    ],
    div: [
        "#1f3f6e", "#24456f", "#273f5c", "#22282e", "#2b2824", "#5b4126", "#7a4c22", "#94541f",
    ],
    series: [
        "#f7a11b", "#9fb4c4", "#5fbf83", "#c9a0ea", "#f0808c", "#62c3cf",
    ],
    cell_text: "#fbf8f1",
    live_ring: "#ffffff",
    line_alpha: 0.24,
    tint_alpha: 0.16,
    dark: true,
};

/// Lager, day (`.lt.lager.day`).
pub const LAGER_DAY: Palette = Palette {
    bg: "#f1f0ed",
    chrome: "#f9f8f6",
    panel: "#ffffff",
    raised: "#f3f2ef",
    overlay: "#ffffff",
    border: "#dfddd8",
    border_strong: "#c4c1ba",
    text: "#1b1a18",
    muted: "#595750",
    faint: "#73716a",
    on_accent: "#ffffff",
    accent: "#9a5700",
    accent_hover: "#7f4800",
    ok: "#237a4b",
    warn: "#756200",
    danger: "#bf2f22",
    heat: [
        "#e9edf0", "#eeeeea", "#f3eedd", "#f8edcd", "#fbe7b8", "#fcdda0", "#fad188", "#f6c36f",
    ],
    div: [
        "#cfe0f7", "#dbe7f6", "#e7eef6", "#f1f2f4", "#f6efe4", "#f4dfc2", "#f0cc9f", "#eab67c",
    ],
    series: [
        "#9a5700", "#4f6b7e", "#237a4b", "#8550b8", "#c03a55", "#1c7f8c",
    ],
    cell_text: "#1d1c19",
    live_ring: "#1b1a18",
    line_alpha: 0.08,
    tint_alpha: 0.12,
    dark: false,
};

/// Cobalt, night (`.lt.cobalt`): deep indigo and a bright, clear blue.
pub const COBALT_NIGHT: Palette = Palette {
    bg: "#0c0e26",
    chrome: "#1a1d55",
    panel: "#14173a",
    raised: "#1f2350",
    overlay: "#252a5e",
    border: "#2b3068",
    border_strong: "#454c94",
    text: "#eceeff",
    muted: "#a6acd8",
    faint: "#7d84b8",
    on_accent: "#090c2a",
    accent: "#8499ff",
    accent_hover: "#a3b3ff",
    ok: "#46c39a",
    warn: "#f0b14c",
    danger: "#ff7466",
    heat: [
        "#1a2470", "#1e3581", "#1f478a", "#20598a", "#2c6680", "#4b6d6c", "#71694f", "#8c6038",
    ],
    div: [
        "#1f48a0", "#234a90", "#263f74", "#212648", "#2e2738", "#5b4030", "#7a4c26", "#945420",
    ],
    series: [
        "#8499ff", "#f0b14c", "#46c39a", "#d592f0", "#ff8a9c", "#54cbe0",
    ],
    cell_text: "#f4f5ff",
    live_ring: "#ffffff",
    line_alpha: 0.22,
    tint_alpha: 0.18,
    dark: true,
};

/// Cobalt, day (`.lt.cobalt.day`).
pub const COBALT_DAY: Palette = Palette {
    bg: "#eceffb",
    chrome: "#f5f7fe",
    panel: "#ffffff",
    raised: "#f0f2fc",
    overlay: "#ffffff",
    border: "#d5daf0",
    border_strong: "#b7bfe2",
    text: "#15184a",
    muted: "#4b5182",
    faint: "#676d9c",
    on_accent: "#ffffff",
    accent: "#3138ad",
    accent_hover: "#252b8c",
    ok: "#147a55",
    warn: "#8f5a0c",
    danger: "#c23230",
    heat: [
        "#d8defa", "#d6e4fb", "#d5ebf8", "#daf0ee", "#e6f1dc", "#f4edcb", "#f8e1b9", "#f5d0a5",
    ],
    div: [
        "#cfe0f7", "#dbe7f6", "#e7eef6", "#f1f2f4", "#f6efe4", "#f4dfc2", "#f0cc9f", "#eab67c",
    ],
    series: [
        "#3138ad", "#b06c0c", "#147a55", "#9340b8", "#c93a5c", "#10829c",
    ],
    cell_text: "#171a42",
    live_ring: "#15184a",
    line_alpha: 0.08,
    tint_alpha: 0.11,
    dark: false,
};

/// Dusk, night (`.lt.dusk`): plum greys and an orchid accent.
pub const DUSK_NIGHT: Palette = Palette {
    bg: "#131017",
    chrome: "#18141d",
    panel: "#1d1823",
    raised: "#272030",
    overlay: "#2b2435",
    border: "#342b40",
    border_strong: "#4c405c",
    text: "#ebe5f1",
    muted: "#a99db6",
    faint: "#81758f",
    on_accent: "#22102b",
    accent: "#cf9be8",
    accent_hover: "#dfb6f2",
    ok: "#55bf90",
    warn: "#e6b054",
    danger: "#f2685a",
    heat: [
        "#1f2a4a", "#2c2f55", "#3b335d", "#4c375f", "#5e3b5a", "#6f4050", "#7f4842", "#8d5234",
    ],
    div: [
        "#243f74", "#2a4472", "#2c3d5f", "#24243a", "#2d2529", "#5b4028", "#7a4c26", "#925525",
    ],
    series: [
        "#cf9be8", "#e6b054", "#55bf90", "#6fa8f5", "#f2849a", "#5cc6d0",
    ],
    cell_text: "#f5f1f9",
    live_ring: "#ffffff",
    line_alpha: 0.2,
    tint_alpha: 0.16,
    dark: true,
};

/// Dusk, day (`.lt.dusk.day`).
pub const DUSK_DAY: Palette = Palette {
    bg: "#f0edf3",
    chrome: "#f7f5f9",
    panel: "#ffffff",
    raised: "#f3f0f6",
    overlay: "#ffffff",
    border: "#dfd9e5",
    border_strong: "#c8bfd1",
    text: "#1d1723",
    muted: "#5d5268",
    faint: "#766b81",
    on_accent: "#ffffff",
    accent: "#8a3fa8",
    accent_hover: "#75328f",
    ok: "#1c8658",
    warn: "#94600f",
    danger: "#c03a2c",
    heat: [
        "#e6eaf8", "#eae6f7", "#f0e3f4", "#f5e2ee", "#f8e3e4", "#f9e2d6", "#f7dbc5", "#f2d0b2",
    ],
    div: [
        "#cfe0f7", "#dbe7f6", "#e7eef6", "#f1f2f4", "#f6efe4", "#f4dfc2", "#f0cc9f", "#eab67c",
    ],
    series: [
        "#8a3fa8", "#b4740f", "#1f9a63", "#2f6fe4", "#cc3f5c", "#178f9a",
    ],
    cell_text: "#1f1925",
    live_ring: "#1d1723",
    line_alpha: 0.07,
    tint_alpha: 0.1,
    dark: false,
};

/// Pine, night (`.lt.pine`): green greys with a moss accent.
pub const PINE_NIGHT: Palette = Palette {
    bg: "#0b100e",
    chrome: "#101614",
    panel: "#141b18",
    raised: "#1c2521",
    overlay: "#202a26",
    border: "#26322d",
    border_strong: "#3a4a43",
    text: "#e4ebe7",
    muted: "#98a9a1",
    faint: "#6f8178",
    on_accent: "#0e1a06",
    accent: "#a3c76d",
    accent_hover: "#b8d78a",
    ok: "#3fbfa0",
    warn: "#e8b04d",
    danger: "#ec6a57",
    heat: [
        "#14302f", "#173c34", "#204738", "#33513a", "#4a5a39", "#615f38", "#785e35", "#8a5532",
    ],
    div: [
        "#1f3f6e", "#24456f", "#273f5c", "#1c2729", "#28261e", "#5b4126", "#7a4c22", "#94541f",
    ],
    series: [
        "#a3c76d", "#e8b04d", "#3fbfa0", "#c38bf0", "#ef7a8e", "#5b9cff",
    ],
    cell_text: "#f1f6f3",
    live_ring: "#ffffff",
    line_alpha: 0.2,
    tint_alpha: 0.15,
    dark: true,
};

/// Pine, day (`.lt.pine.day`).
pub const PINE_DAY: Palette = Palette {
    bg: "#ebf0ec",
    chrome: "#f4f8f5",
    panel: "#ffffff",
    raised: "#eef3ef",
    overlay: "#ffffff",
    border: "#d6dfd9",
    border_strong: "#bccac1",
    text: "#131c17",
    muted: "#4d5d54",
    faint: "#64756b",
    on_accent: "#ffffff",
    accent: "#476f16",
    accent_hover: "#3b5d11",
    ok: "#13806a",
    warn: "#92600d",
    danger: "#c1402e",
    heat: [
        "#e2eef0", "#dfefe8", "#e2f1de", "#ebf2d6", "#f4eecb", "#f7e3bf", "#f4d5ad", "#eec69b",
    ],
    div: [
        "#cfe0f7", "#dbe7f6", "#e7eef6", "#f1f2f4", "#f6efe4", "#f4dfc2", "#f0cc9f", "#eab67c",
    ],
    series: [
        "#476f16", "#b4740f", "#13806a", "#8d4fd1", "#cc3f5c", "#2f6fe4",
    ],
    cell_text: "#16201a",
    live_ring: "#131c17",
    line_alpha: 0.07,
    tint_alpha: 0.12,
    dark: false,
};

/// Contrast, night (`.lt.contrast`): for bright sun, and for red-green colour blindness.
pub const CONTRAST_NIGHT: Palette = Palette {
    bg: "#000000",
    chrome: "#000000",
    panel: "#0a0a0a",
    raised: "#1c1c1c",
    overlay: "#1c1c1c",
    border: "#6e6e6e",
    border_strong: "#9a9a9a",
    text: "#ffffff",
    muted: "#d6d6d6",
    faint: "#b8b8b8",
    on_accent: "#00121f",
    accent: "#6cc4ff",
    accent_hover: "#9ad7ff",
    ok: "#2fd6a5",
    warn: "#ffc21a",
    danger: "#ff7d6b",
    heat: [
        "#0a2c62", "#193462", "#283b5e", "#374257", "#46484b", "#524d3b", "#5e522a", "#695714",
    ],
    div: [
        "#003f8f", "#174079", "#263f5f", "#262c36", "#302b22", "#54401c", "#6b4a12", "#805205",
    ],
    series: [
        "#6cc4ff", "#ffc21a", "#2fd6a5", "#f0a6d8", "#ff7d6b", "#e8e8e8",
    ],
    cell_text: "#ffffff",
    live_ring: "#ffffff",
    line_alpha: 0.55,
    tint_alpha: 0.24,
    dark: true,
};

/// Contrast, day (`.lt.contrast.day`).
pub const CONTRAST_DAY: Palette = Palette {
    bg: "#ffffff",
    chrome: "#ffffff",
    panel: "#ffffff",
    raised: "#ededed",
    overlay: "#ffffff",
    border: "#767676",
    border_strong: "#4d4d4d",
    text: "#000000",
    muted: "#333333",
    faint: "#474747",
    on_accent: "#ffffff",
    accent: "#0046b8",
    accent_hover: "#00358c",
    ok: "#005c63",
    warn: "#7a4300",
    danger: "#9c0030",
    heat: [
        "#c3d8f8", "#cfdef5", "#dce4f0", "#e8eaea", "#f1eedd", "#f6eec5", "#f9eba7", "#fbe784",
    ],
    div: [
        "#a9c8f7", "#c2d7f7", "#dbe5f5", "#f2f2f2", "#f8ecd6", "#f8dcae", "#f5c980", "#eeb450",
    ],
    series: [
        "#0046b8", "#8a5a00", "#005c63", "#7a3fa0", "#9c0030", "#000000",
    ],
    cell_text: "#000000",
    live_ring: "#000000",
    line_alpha: 0.35,
    tint_alpha: 0.14,
    dark: false,
};
