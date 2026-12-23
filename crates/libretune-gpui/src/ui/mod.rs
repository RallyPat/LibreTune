//! LibreTune's UI components: the design system in code.
//!
//! Every reusable piece of UI lives here, one file per kind. Views build
//! from these instead of styling their own controls, so a page looks like
//! the rest of the app. Each component names its `docs/gpui/lt.css` class in
//! its doc comment; a new kind of control is added here and to `lt.css`
//! together. Sizes come from `theme::text`, scaled by the user's text-size
//! setting through [`Lt`](crate::look::Lt).
//!
//! | File | Components | `lt.css` |
//! |---|---|---|
//! | `button.rs` | [`button()`], [`primary_button`], [`held_button`], [`icon_button`], [`icon_path_button`], [`tile`], [`tile_card`] | `.btn.page`, `.btn.primary.page`, `.btn.on`, `.btn.ghost.icon.page`, `.tile`, `.tile.static` |
//! | `field.rs` | [`search_field`], [`number_field`], [`text_field`], [`segmented`], [`switch`], [`select_button`], [`slider_field`], [`choice_row`] | `.search`, `.field`, `.seg`, `.switch`, `.select`, `.slider`, `.choice` |
//! | `layout.rs` | [`page_heading`], [`group_heading`], [`section_box`], [`divided`], [`list_row`], [`setting_row`], [`section_header`], [`field_row`], [`toolbar_row`], [`toolbar_divider`] | `h1`, `.group-h`, `.sec`, `.sec > .row`, `.lrow`, `.sec > header`, `.fr`, `.toolbar`, `.toolbar .vsep` |
//! | `feedback.rs` | [`note`], [`warn_note`], [`tag`] ([`Tone`]), [`dot`], [`light`], [`busy_badge`] | `.note`, `.note.warn`, `.tag.lg`, `.light`, `.tab .busy` |
//! | `keycap.rs` | [`keycaps`] | `.kbd-key.lg` |
//! | `palette.rs` | [`pick_frame`], [`pick_group`], [`pick_row`], [`key_hint`] | `.pick`, `.pick-group`, `.pick-row`, `.key-hint` |
//! | `grid.rs` | [`grid_frame`], [`grid_row`], [`grid_head`], [`grid_corner`], [`grid_cell`] ([`CellLook`]), [`grid_editor`], [`grid_trail`] | `.grid`, `.trail`, `th`, `td.sel/.live/.lock/.mod/.bad/.pending/.editing/.few/.rej`, `.h0`–`.h7` |
//! | `gauge.rs` | [`number_card`], [`missing_card`], [`bar_card`], [`dial_card`], [`graph_card`], [`trend_card`], [`gauge_plain`], [`trend_plain`] ([`Reading`], [`Scale`], [`History`], [`TrendLine`], [`Level`]), [`indicator`] | `.gauge`, `.gauge .bar/.dial/.spark/.trend`, `.gauge.plain`, `.gauge-light` |
//! | `pen.rs` | [`pen::Pen`]: canvas drawing (boxes, arcs, bands, lines, text) for the graphics above | — |
//! | `plot.rs` | [`curve_plot`] ([`PlotData`]), [`line_plot`] ([`LinePlot`], [`PlotLine`], [`LineLook`]), [`step_plot`] ([`StepPlot`]), [`series_plot`] ([`SeriesPlot`], [`Series`], [`SeriesMark`]), [`line_key`], [`band_key`], [`window_grip`] | `.plot`, `.lplot`, `.stepplot`, `.splot`, `.lkey`, `.grip` |
//! | `surface.rs` | [`table_surface`] ([`SurfaceLook`]), [`surface_marks`] ([`Picked`]), [`surface_info`] | `.surface`, `.surface-info` |
//! | `motion.rs` | [`motion::sliding`], [`motion::reveal`], [`motion::appear`], [`motion::fade_in`], [`motion::fade_text`], [`motion::ring_in`], [`motion::found`], [`motion::spinner`] | motion: `.slide`, `.reveal`, `.appear`, `.fade`, `.spinner` |
//! | `data.rs` | [`chip`], [`data_head`], [`data_number`], [`link_chip`], [`live_value`], [`spread_bars`], [`stat_tile`], [`stretch_strip`] ([`Stretch`]), [`progress`] | `.chip.page`, `.dt th`, `.dt td.num`, `.linkchip`, `.live`, `.spread`, `.stat`, `.strip`, `.progress` |
//! | `steps.rs` | [`step_mark`], [`step_row`] ([`StepMark`]), [`progress_ring`] | `.mk`, `.gs`, `.ring` |
//! | `side.rs` | [`side_edge`], [`side_toggle`], [`slice_toggle`] ([`SideColumn`], [`SideDrag`]) | `.side`, `.side .edge` |
//! | `chrome.rs` | [`bar_button`], [`bar_separator`], [`menu_row`], [`menu_row_keyed`], [`menu_heading`] | the title bar's `.bt`, `.menu-item`, `.menu-head` |
//!
//! Toasts and the error dialog are in `notify.rs`: they are app services
//! (placed on a window, timed), not elements.
//!
//! Previews: a component gallery (every component in every state, night and
//! day) is planned as a debug-only page, `LIBRETUNE_DEBUG_OPEN=Components`.
//! Each file will add a `preview` function, so a component's preview lives
//! next to it.

mod button;
mod chrome;
mod data;
mod feedback;
mod field;
mod gauge;
mod grid;
mod keycap;
mod layout;
mod menu;
pub mod motion;
mod palette;
pub mod pen;
mod plot;
mod side;
mod steps;
mod surface;

pub use button::*;
pub use chrome::*;
pub use data::*;
pub use feedback::*;
pub use field::*;
pub use gauge::*;
pub use grid::*;
pub use keycap::*;
pub use layout::*;
pub use menu::*;
pub use palette::*;
pub use plot::*;
pub use side::*;
pub use steps::*;
pub use surface::*;
