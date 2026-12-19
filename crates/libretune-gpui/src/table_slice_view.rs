//! The slice under a table's grid: the picked cell's row across X and its
//! column across Y, side by side, with the rows and columns either side
//! faint and, in AutoTune, the proposed values dashed. For seeing a
//! table's shape where a grid of numbers hides it: a step, a dip, a cell
//! out of line with its neighbours. The table editor and AutoTune both
//! show it; the lines come from core `table_slice`.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::table_internals::TableData;
use libretune_core::display_units::UnitPrefs;
use libretune_core::table_grid;
use libretune_core::table_slice::{self, Second, SlicePlot};

use crate::look::Lt;
use crate::table_view::{axis_title, Shown};
use crate::theme::text;
use crate::ui::{line_key, line_plot, section_box, section_header, LineLook, LinePlot, PlotLine};

/// How tall each plot is, labels included.
const PLOT_H: f32 = 160.0;

/// The slice through `cell` (column, row), or a line saying to pick one
/// when there is none. `second` is a second line where it differs (the
/// same shape as the table): proposals taken, or the values before, with
/// its name in the key ("Proposed", "After", "When opened").
pub fn slice_section(
    data: &TableData,
    second: Option<(&[Vec<f64>], Second, &'static str)>,
    cell: Option<(usize, usize)>,
    prefs: &UnitPrefs,
    lt: &Lt,
) -> Div {
    let x = Shown::new(&data.x_format, prefs);
    let y = Shown::new(&data.y_format, prefs);
    let z = Shown::new(&data.z_format, prefs);
    let shown = |grid: &[Vec<f64>]| -> Vec<Vec<f64>> {
        grid.iter()
            .map(|row| row.iter().map(|v| z.value(*v)).collect())
            .collect()
    };
    let values = shown(&data.z_values);
    let other = second.map(|(grid, kind, _)| (shown(grid), kind));
    let second_word = second.map_or("", |(_, _, word)| word);
    let x_bins: Vec<f64> = data.x_bins.iter().map(|b| x.value(*b)).collect();
    let y_bins: Vec<f64> = data.y_bins.iter().map(|b| y.value(*b)).collect();
    let slice = cell.and_then(|cell| {
        table_slice::slice(
            &values,
            other.as_ref().map(|(g, k)| (g.as_slice(), *k)),
            &x_bins,
            &y_bins,
            cell,
        )
        .map(|s| (cell, s))
    });
    let Some(((c, r), slice)) = slice else {
        return section_box(lt).child(section_header("Slice", lt)).child(
            div()
                .px(px(16.))
                .py(px(12.))
                .text_size(lt.text(text::CONTROL))
                .text_color(lt.colors.muted)
                .child("Pick a cell to see its row and column as lines."),
        );
    };
    let with_units = |value: String, units: &SharedString| {
        if units.is_empty() {
            value
        } else {
            format!("{value} {units}")
        }
    };
    let x_at = with_units(table_grid::bin_label(x_bins[c], x.digits), &x.units);
    let y_at = with_units(table_grid::bin_label(y_bins[r], y.digits), &y.units);
    let has_second = slice.row.second.is_some() || slice.column.second.is_some();
    let key = h_flex()
        .gap(px(14.))
        .child(line_key("Now", LineLook::Now, lt))
        .when(has_second, |k| {
            k.child(line_key(second_word, LineLook::After, lt))
        })
        .child(line_key("Either side", LineLook::Faint, lt));
    let header = section_header(format!("Slice through {x_at} × {y_at}"), lt)
        .justify_between()
        .gap(px(12.))
        .child(key);
    let y_ticks: Vec<(f32, SharedString)> = slice
        .y_ticks
        .iter()
        .map(|(f, v)| (*f, table_grid::bin_label(*v, z.digits.max(1)).into()))
        .collect();
    let x_title = axis_title(&data.x_axis_name, &x.units);
    let y_title = axis_title(&data.y_axis_name, &y.units);
    let half = |label: String, plot: &SlicePlot, digits: u8, first: bool| {
        v_flex()
            .flex_1()
            .min_w_0()
            .px(px(12.))
            .pt(px(8.))
            .pb(px(4.))
            .gap(px(4.))
            .when(first, |h| h.border_r_1().border_color(lt.colors.border))
            .child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(lt.colors.muted)
                    .truncate()
                    .child(label),
            )
            .child(
                div()
                    .h(px(PLOT_H))
                    .child(line_plot(lines_of(plot, &y_ticks, digits), lt)),
            )
    };
    section_box(lt).flex_shrink_0().child(header).child(
        h_flex()
            .items_start()
            .child(half(
                format!("Row {y_at}, across {x_title}"),
                &slice.row,
                x.digits,
                true,
            ))
            .child(half(
                format!("Column {x_at}, across {y_title}"),
                &slice.column,
                y.digits,
                false,
            )),
    )
}

/// One plot's lines, faint ones first, and its ticks labelled.
fn lines_of(plot: &SlicePlot, y_ticks: &[(f32, SharedString)], x_digits: u8) -> LinePlot {
    let mut lines: Vec<PlotLine> = plot
        .either_side
        .iter()
        .map(|points| PlotLine {
            points: points.clone(),
            look: LineLook::Faint,
        })
        .collect();
    lines.push(PlotLine {
        points: plot.now.clone(),
        look: LineLook::Now,
    });
    if let Some(second) = &plot.second {
        lines.push(PlotLine {
            points: second.clone(),
            look: LineLook::After,
        });
    }
    LinePlot {
        lines,
        marker: Some(plot.marker),
        x_ticks: plot
            .x_ticks
            .iter()
            .map(|(f, v)| (*f, table_grid::bin_label(*v, x_digits).into()))
            .collect(),
        y_ticks: y_ticks.to_vec(),
    }
}
