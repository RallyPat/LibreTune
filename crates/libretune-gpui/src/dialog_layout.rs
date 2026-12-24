//! How an INI dialog fills the width it has: which panels stand beside each
//! other, which stack, and where a long list of settings runs on in a second
//! column. Worked out from the page and one width, without drawing, so it is
//! the same for every ECU's dialogs and tested without a window.
//!
//! - A table, curve or graph takes the room; the settings beside it keep the
//!   width they need.
//! - Panels in a row get equal columns, or the short ones are stacked beside
//!   the long one, whichever makes the page shorter.
//! - Short panels over a table share a row, so the table gets more of the
//!   height.
//! - A long list of settings runs on in more columns where they fit.
//! - An output's pin and its test button share one row.

use libretune_backend::dialog_page::{Control, Field, Item, Light, Panel, Readout, TextStyle};
use libretune_backend::ini_meta::GaugeInfo;

/// The space between columns and between stacked panels.
pub const GAP: f32 = 16.;
/// The narrowest a setting's label and its control share a row in.
pub const FIELD_COL: f32 = 430.;
/// The widest a setting's row gets: past it the label is far from its
/// control.
pub const FIELD_MAX: f32 = 720.;
/// The narrowest column of gauges, lights, text or buttons.
const PLAIN_COL: f32 = 300.;
/// The narrowest a table or curve is worth having something beside it.
const WIDE_MIN: f32 = 560.;
/// The narrowest an output's name, pin and test button fit in.
const PIN_COL: f32 = 440.;
/// A page of a few settings, centred in the window.
const PAGE_MIN: f32 = 720.;
/// Live values and lights run on in this many columns where they fit, even
/// when the INI asks for one.
const MANY: usize = 4;
/// A column of settings has at least about this many, where more than one
/// fits.
const SHORT: usize = 4;
/// A page gets a second column's width past this many settings.
const LONG: usize = 8;

/// One row of a list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Row<'a> {
    Item(&'a Item),
    /// An output or input: its pin, and the button that tests it.
    Pin(&'a Field, Option<&'a Item>),
}

/// A part of a page, drawn under the one before it.
#[derive(Debug, Clone, PartialEq)]
pub enum Block<'a> {
    /// Rows in one column or more, read down each column in turn.
    Rows(Vec<Vec<Row<'a>>>),
    /// Command buttons, named for what they do.
    Commands(Vec<&'a Item>),
    Gauges(Vec<&'a GaugeInfo>),
    /// Live values in this many columns at most.
    Readouts(usize, Vec<Reading<'a>>),
    /// Lights in this many columns at most.
    Lights(usize, Vec<&'a Light>),
    /// A table, curve or graph; or the wideband helper.
    Wide(&'a Item),
    /// A panel over the full width.
    Panel(&'a Panel),
    /// Panels in columns, each column's one under another.
    Columns(Vec<Column<'a>>),
}

/// A live value: an INI `runtimeValue` or a readout panel's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reading<'a> {
    Live(&'a Item),
    Readout(&'a Readout),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column<'a> {
    pub width: f32,
    pub panels: Vec<&'a Panel>,
}

fn blank(item: &Item) -> bool {
    matches!(item, Item::Text { text, .. } if text.trim().is_empty())
}

fn wide(item: &Item) -> bool {
    match item {
        Item::Table { .. } | Item::Curve { .. } | Item::Graph { .. } => true,
        Item::Panel(p) => p.items.iter().any(wide),
        _ => false,
    }
}

fn has_settings(panel: &Panel) -> bool {
    panel.items.iter().any(|i| match i {
        Item::Field(_) | Item::Presets { .. } => true,
        Item::Panel(p) => has_settings(p),
        _ => false,
    })
}

/// A panel that only lists what is on which pin (three or more), with or
/// without buttons to test them, however the INI nests it.
fn pins(panel: &Panel) -> Option<Vec<Row<'_>>> {
    fn walk<'a>(panel: &'a Panel, out: &mut Vec<Row<'a>>) -> bool {
        let mut items = panel.items.iter().filter(|i| !blank(i)).peekable();
        while let Some(item) = items.next() {
            match item {
                Item::Field(f) if matches!(f.control, Control::Shown { .. }) => {
                    let test = items.next_if(|i| matches!(i, Item::Command { .. }));
                    out.push(Row::Pin(f, test));
                }
                Item::Panel(p) if p.title.is_none() => {
                    if !walk(p, out) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }
    let mut out = Vec::new();
    (walk(panel, &mut out) && out.len() >= 3).then_some(out)
}

/// How many columns of `min` fit in `width`.
fn fitting(width: f32, min: f32) -> usize {
    ((((width + GAP) / (min + GAP)).floor()) as usize).max(1)
}

/// `rows` in as many columns as fit and are worth it, of about one height.
/// A heading stays with the row under it.
fn columned(rows: Vec<Row<'_>>, width: f32, min: f32, long: usize) -> Vec<Vec<Row<'_>>> {
    let rows = trimmed(rows);
    let count = rows.iter().filter(|r| !is_text(r)).count();
    let columns = fitting(width, min).min(count.div_ceil(long)).clamp(1, 4);
    if columns == 1 {
        return vec![rows];
    }
    let total: f32 = rows.iter().map(|r| row_height(r, min)).sum();
    let each = total / columns as f32;
    let mut out: Vec<Vec<Row>> = vec![Vec::new()];
    let (mut height, mut rows) = (0., rows.into_iter().peekable());
    while let Some(row) = rows.next() {
        let h = row_height(&row, min);
        // Break before the row that would leave this column further from
        // its share than stopping here, a heading with the row under it.
        let last = out.last().and_then(|c| c.last());
        let with_next = match rows.peek() {
            Some(next) if is_text(&row) => h + row_height(next, min),
            _ => h,
        };
        if out.len() < columns
            && height > 0.
            && last.is_some_and(|last| may_part(last, &row))
            && height + with_next / 2. > each
        {
            out.push(Vec::new());
            height = 0.;
        }
        height += h;
        if let Some(column) = out.last_mut() {
            column.push(row);
        }
    }
    out.into_iter()
        .map(trimmed)
        .filter(|c| !c.is_empty())
        .collect()
}

/// Whether a column may end between these rows: at a gap the INI leaves,
/// before a heading or between two settings. A line of text stays with the
/// rows on either side, as it may be about either.
fn may_part(above: &Row, below: &Row) -> bool {
    let gap = |r: &Row| matches!(r, Row::Item(i) if blank(i));
    let heading = matches!(
        below,
        Row::Item(Item::Text {
            style: TextStyle::Heading,
            ..
        })
    );
    gap(above) || (!is_text(above) && (heading || !is_text(below)))
}

fn is_text(row: &Row) -> bool {
    matches!(row, Row::Item(Item::Text { .. }))
}

/// Without the INI's spacers at either end, and one where it has several.
fn trimmed(rows: Vec<Row<'_>>) -> Vec<Row<'_>> {
    let spacer = |r: &Row| matches!(r, Row::Item(i) if blank(i));
    let mut out: Vec<Row> = Vec::with_capacity(rows.len());
    for row in rows {
        if spacer(&row) && out.last().is_none_or(spacer) {
            continue;
        }
        out.push(row);
    }
    while out.last().is_some_and(spacer) {
        out.pop();
    }
    out
}

/// The panel's parts at this width, top to bottom.
pub fn blocks(panel: &Panel, width: f32) -> Vec<Block<'_>> {
    if let Some(rows) = pins(panel) {
        return vec![Block::Rows(columned(rows, width, PIN_COL, 6))];
    }
    fn flush<'a>(rows: &mut Vec<Row<'a>>, out: &mut Vec<Block<'a>>, width: f32) {
        if rows.iter().any(|r| !matches!(r, Row::Item(i) if blank(i))) {
            let taken = std::mem::take(rows);
            out.push(Block::Rows(columned(taken, width, FIELD_COL, SHORT)));
        }
        rows.clear();
    }
    let mut out: Vec<Block> = Vec::new();
    let mut rows: Vec<Row> = Vec::new();
    let mut items = panel.items.iter().peekable();
    while let Some(item) = items.next() {
        match item {
            Item::Panel(child) if child.beside => {
                flush(&mut rows, &mut out, width);
                let mut run = vec![child];
                while let Some(Item::Panel(next)) =
                    items.next_if(|i| matches!(i, Item::Panel(p) if p.beside))
                {
                    run.push(next);
                }
                out.extend(beside(run, width));
            }
            Item::Panel(child) => {
                flush(&mut rows, &mut out, width);
                out.push(Block::Panel(child));
            }
            Item::Gauge(first) => {
                flush(&mut rows, &mut out, width);
                let mut run = vec![first];
                while let Some(Item::Gauge(next)) = items.next_if(|i| matches!(i, Item::Gauge(_))) {
                    run.push(next);
                }
                out.push(Block::Gauges(run));
            }
            Item::Table { .. } | Item::Curve { .. } | Item::Graph { .. } | Item::Wideband => {
                flush(&mut rows, &mut out, width);
                out.push(Block::Wide(item));
            }
            Item::Readouts { columns, readouts } => {
                flush(&mut rows, &mut out, width);
                out.push(Block::Readouts(
                    usize::from(*columns).max(MANY),
                    readouts.iter().map(Reading::Readout).collect(),
                ));
            }
            Item::Live { .. } => {
                flush(&mut rows, &mut out, width);
                let mut run = vec![Reading::Live(item)];
                while let Some(next) = items.next_if(|i| matches!(i, Item::Live { .. })) {
                    run.push(Reading::Live(next));
                }
                out.push(Block::Readouts(MANY, run));
            }
            Item::Lights { columns, lights } => {
                flush(&mut rows, &mut out, width);
                out.push(Block::Lights(
                    usize::from(*columns).max(MANY),
                    lights.iter().collect(),
                ));
            }
            Item::Indicator(first) => {
                flush(&mut rows, &mut out, width);
                let mut run = vec![first];
                while let Some(Item::Indicator(next)) =
                    items.next_if(|i| matches!(i, Item::Indicator(_)))
                {
                    run.push(next);
                }
                out.push(Block::Lights(MANY, run));
            }
            Item::Field(f)
                if matches!(f.control, Control::Shown { .. })
                    && matches!(items.peek(), Some(Item::Command { .. })) =>
            {
                rows.push(Row::Pin(f, items.next()));
            }
            Item::Command { .. } => {
                flush(&mut rows, &mut out, width);
                let mut run = vec![item];
                while let Some(next) =
                    items.next_if(|i| matches!(i, Item::Command { .. }) || blank(i))
                {
                    if !blank(next) {
                        run.push(next);
                    }
                }
                out.push(Block::Commands(run));
            }
            other => rows.push(Row::Item(other)),
        }
    }
    flush(&mut rows, &mut out, width);
    share_over_tables(out, width)
}

fn has_table(block: &Block) -> bool {
    match block {
        Block::Wide(_) => true,
        Block::Panel(p) => p.items.iter().any(wide),
        Block::Columns(columns) => columns
            .iter()
            .any(|c| c.panels.iter().any(|p| p.items.iter().any(wide))),
        _ => false,
    }
}

/// Short panels stacked over a table share a row where they fit, for the
/// table to have their height.
fn share_over_tables(blocks: Vec<Block<'_>>, width: f32) -> Vec<Block<'_>> {
    let mut out: Vec<Block> = Vec::new();
    for block in blocks {
        if has_table(&block) {
            let mut over: Vec<&Panel> = Vec::new();
            while let Some(Block::Panel(p)) = out.last() {
                if p.items.iter().any(wide) {
                    break;
                }
                over.insert(0, p);
                out.pop();
            }
            if !over.is_empty() {
                out.extend(beside(over, width));
            }
        }
        out.push(block);
    }
    out
}

/// Panels the INI puts in a row, arranged for the width.
fn beside(run: Vec<&Panel>, width: f32) -> Vec<Block<'_>> {
    fn stacked(run: Vec<&Panel>) -> Vec<Block<'_>> {
        run.into_iter().map(Block::Panel).collect()
    }
    if run.len() == 1 {
        return stacked(run);
    }
    let is_wide = |p: &Panel| p.items.iter().any(wide);
    let narrow: Vec<&Panel> = run.iter().copied().filter(|p| !is_wide(p)).collect();
    let min = |p: &Panel| {
        if has_settings(p) {
            FIELD_COL
        } else {
            PLAIN_COL
        }
    };
    let widest = |ps: &[&Panel]| ps.iter().map(|p| min(p)).fold(0., f32::max);
    if narrow.len() < run.len() {
        // The settings keep their width; what has a table takes the rest.
        let wides: Vec<&Panel> = run.iter().copied().filter(|p| is_wide(p)).collect();
        if narrow.is_empty() {
            return if fitting(width, WIDE_MIN) >= wides.len() {
                vec![equal(wides, width)]
            } else {
                stacked(wides)
            };
        }
        let side = widest(&narrow);
        let rest = width - side - GAP;
        if rest < WIDE_MIN {
            return stacked(run);
        }
        let first = !is_wide(run[0]);
        let side = Column {
            width: side,
            panels: narrow,
        };
        let rest = Column {
            width: rest,
            panels: wides,
        };
        return vec![Block::Columns(if first {
            vec![side, rest]
        } else {
            vec![rest, side]
        })];
    }
    let fit = fitting(width, widest(&run)).min(run.len());
    if fit == 1 && fitting(width, PLAIN_COL) == 1 {
        return stacked(run);
    }
    // In order into the shortest column, for every count that fits…
    let mut best = pile(&run, width, fit);
    let mut best_height = columns_height(&best);
    // …or the longest alone with the others piled beside it, when that
    // makes a clearly shorter page.
    if let Some(long) = longest(&run, width / fit as f32) {
        let others: Vec<&Panel> = run
            .iter()
            .copied()
            .filter(|p| !std::ptr::eq(*p, long))
            .collect();
        let side = widest(&others);
        let rest = width - side - GAP;
        if rest >= min(long) {
            let first = !std::ptr::eq(run[0], long);
            let side = Column {
                width: side,
                panels: others,
            };
            let rest = Column {
                width: rest,
                panels: vec![long],
            };
            let columns = if first {
                vec![side, rest]
            } else {
                vec![rest, side]
            };
            let height = columns_height(&columns);
            if height < best_height * 0.85 {
                best_height = height;
                best = columns;
            }
        }
    }
    let one = run
        .iter()
        .map(|p| panel_height(p, width) + GAP)
        .sum::<f32>();
    if best.len() < 2 || one <= best_height {
        return stacked(run);
    }
    vec![Block::Columns(best)]
}

fn equal(panels: Vec<&Panel>, width: f32) -> Block<'_> {
    let count = panels.len() as f32;
    let each = (width - GAP * (count - 1.)) / count;
    Block::Columns(
        panels
            .into_iter()
            .map(|p| Column {
                width: each,
                panels: vec![p],
            })
            .collect(),
    )
}

/// Panels in `count` equal columns, each into the shortest so far.
fn pile<'a>(run: &[&'a Panel], width: f32, count: usize) -> Vec<Column<'a>> {
    let each = (width - GAP * (count as f32 - 1.)) / count as f32;
    let mut columns: Vec<Column> = (0..count)
        .map(|_| Column {
            width: each,
            panels: Vec::new(),
        })
        .collect();
    let mut heights = vec![0f32; count];
    for &panel in run {
        let at = (0..count)
            .min_by(|a, b| heights[*a].total_cmp(&heights[*b]))
            .unwrap_or(0);
        heights[at] += panel_height(panel, each) + GAP;
        columns[at].panels.push(panel);
    }
    columns
}

fn longest<'a>(run: &[&'a Panel], width: f32) -> Option<&'a Panel> {
    run.iter()
        .copied()
        .max_by(|a, b| panel_height(a, width).total_cmp(&panel_height(b, width)))
}

fn columns_height(columns: &[Column]) -> f32 {
    columns
        .iter()
        .map(|c| {
            c.panels
                .iter()
                .map(|p| panel_height(p, c.width) + GAP)
                .sum::<f32>()
        })
        .fold(0., f32::max)
}

/// About how tall a row is; only compared, never drawn from.
fn row_height(row: &Row, width: f32) -> f32 {
    match row {
        Row::Item(Item::Text { text, .. }) => {
            if text.trim().is_empty() {
                4.
            } else {
                12. + 19. * text_lines(text, width)
            }
        }
        // The control drops under its label in a narrow column.
        Row::Item(Item::Field(_) | Item::Presets { .. }) if width < FIELD_COL - 2. => 72.,
        _ => 44.,
    }
}

fn text_lines(text: &str, width: f32) -> f32 {
    (text.chars().count() as f32 * 7. / (width - 32.).max(100.)).ceil()
}

/// About how tall a panel is at this width, its title included.
pub fn panel_height(panel: &Panel, width: f32) -> f32 {
    let title = if panel.title.is_some() { 44. } else { 8. };
    title
        + blocks(panel, width)
            .iter()
            .map(|b| block_height(b, width))
            .sum::<f32>()
}

pub fn block_height(block: &Block, width: f32) -> f32 {
    let in_rows = |count: usize, columns: usize, min: f32, each: f32| {
        count.div_ceil(fitting(width, min).min(columns).max(1)) as f32 * each
    };
    match block {
        Block::Rows(columns) => {
            let each = width / columns.len() as f32;
            columns
                .iter()
                .map(|c| c.iter().map(|r| row_height(r, each)).sum::<f32>())
                .fold(0., f32::max)
        }
        Block::Commands(run) => in_rows(run.len(), 6, 180., 40.) + 12.,
        Block::Gauges(run) => in_rows(run.len(), 4, 200., 90.),
        Block::Readouts(columns, run) => in_rows(run.len(), *columns, 120., 54.),
        Block::Lights(columns, run) => in_rows(run.len(), *columns, 132., 36.) + 12.,
        Block::Wide(Item::Graph { .. }) => 190.,
        Block::Wide(_) => 540.,
        Block::Panel(p) => panel_height(p, width),
        Block::Columns(columns) => columns_height(columns),
    }
}

/// About how much of the page's height goes to what is above and below its
/// tables, for a table to leave room for.
pub fn around_tables(panel: &Panel, width: f32) -> f32 {
    blocks(panel, width)
        .iter()
        .map(|block| match block {
            Block::Wide(_) => 0.,
            Block::Panel(p) if p.items.iter().any(wide) => {
                let title = if p.title.is_some() { 44. } else { 0. };
                title + GAP + around_tables(p, width)
            }
            // What stands beside a table takes none of its height.
            Block::Columns(columns) if has_table(block) => columns
                .iter()
                .filter(|c| c.panels.iter().any(|p| p.items.iter().any(wide)))
                .flat_map(|c| c.panels.iter().map(move |p| (p, c.width)))
                .map(|(p, w)| {
                    let title = if p.title.is_some() { 44. } else { 0. };
                    title + around_tables(p, w)
                })
                .sum(),
            other => block_height(other, width) + GAP,
        })
        .sum()
}

/// The width the page is worth, of the `room` there is: all of it for a
/// table, else what its settings fill, so a small dialog stays together in
/// the middle.
pub fn page_width(body: &Panel, room: f32) -> f32 {
    fn need(panel: &Panel) -> f32 {
        if panel.items.iter().any(wide) {
            return f32::INFINITY;
        }
        let columns = |n: usize, long: usize, each: f32| {
            let n = n.div_ceil(long).clamp(1, 3) as f32;
            n * each + (n - 1.) * GAP
        };
        if let Some(rows) = pins(panel) {
            return columns(rows.len(), 6, 640.);
        }
        let settings = panel
            .items
            .iter()
            .filter(|i| matches!(i, Item::Field(_)))
            .count();
        let (mut stacked, mut row, mut count) = (columns(settings, LONG, 520.), 0., 0);
        for item in &panel.items {
            match item {
                Item::Panel(p) if p.beside => {
                    row += need(p) + GAP;
                    count += 1;
                }
                Item::Panel(p) => stacked = stacked.max(need(p)),
                _ => {}
            }
        }
        // Three columns of settings are as many as read well.
        if count > 1 {
            stacked = stacked.max((row - GAP).min(3. * 520. + 2. * GAP));
        } else {
            stacked = stacked.max(row - GAP);
        }
        stacked
    }
    need(body).max(PAGE_MIN).min(room)
}

#[cfg(test)]
mod tests {
    use super::{blocks, page_width, Block, Item, Panel, Row, FIELD_COL};
    use libretune_backend::dialog_page::{Control, Field, TextStyle};

    fn field(name: &str) -> Item {
        Item::Field(Field {
            label: name.into(),
            name: name.into(),
            help: None,
            enabled: true,
            power_cycle: false,
            control: Control::Check {
                on: false,
                flip: false,
            },
        })
    }

    fn fields(n: usize) -> Vec<Item> {
        (0..n).map(|i| field(&format!("f{i}"))).collect()
    }

    fn pin(name: &str) -> Item {
        let Item::Field(f) = field(name) else {
            unreachable!()
        };
        Item::Field(Field {
            control: Control::Shown { text: "1D".into() },
            ..f
        })
    }

    fn test_button() -> Item {
        Item::Command {
            label: "Test".into(),
            command: "cmd".into(),
            enabled: true,
        }
    }

    fn text(s: &str) -> Item {
        Item::Text {
            text: s.into(),
            style: TextStyle::Plain,
        }
    }

    fn table() -> Item {
        Item::Table {
            name: "t".into(),
            title: "T".into(),
        }
    }

    fn panel(name: &str, beside: bool, items: Vec<Item>) -> Panel {
        Panel {
            name: name.into(),
            title: None,
            position: None,
            beside,
            items,
        }
    }

    fn page(panels: Vec<Panel>) -> Panel {
        panel("page", false, panels.into_iter().map(Item::Panel).collect())
    }

    /// The columns' widths and what is in them.
    fn columns(blocks: &[Block]) -> Vec<(f32, Vec<String>)> {
        let [Block::Columns(columns)] = blocks else {
            panic!("{blocks:?}")
        };
        columns
            .iter()
            .map(|c| (c.width, c.panels.iter().map(|p| p.name.clone()).collect()))
            .collect()
    }

    #[test]
    fn a_table_takes_the_room_beside_its_settings() {
        let pwm = page(vec![
            panel("left", true, fields(9)),
            panel("table", true, vec![table()]),
        ]);
        assert_eq!(
            columns(&blocks(&pwm, 1312.)),
            [
                (FIELD_COL, vec!["left".to_string()]),
                (1312. - FIELD_COL - 16., vec!["table".to_string()])
            ]
        );
        assert_eq!(page_width(&pwm, 2400.), 2400.);
        assert_eq!(super::around_tables(&pwm, 1312.), 0.);
        let below = panel("p", false, vec![field("name"), table()]);
        assert_eq!(super::around_tables(&below, 1312.), 44. + 16.);
        // Too narrow for both: one under the other.
        assert!(matches!(
            blocks(&pwm, 900.)[..],
            [Block::Panel(_), Block::Panel(_)]
        ));
    }

    #[test]
    fn short_panels_over_a_table_share_a_row() {
        let notes = || panel("notes", false, vec![text("Stop the engine."); 3]);
        let ve = page(vec![
            notes(),
            panel("settings", false, fields(2)),
            panel("table", false, vec![table()]),
            panel("after", false, fields(1)),
            panel("last", false, fields(1)),
        ]);
        let wide = blocks(&ve, 1600.);
        assert_eq!(
            columns(&wide[..1]),
            [
                (792., vec!["notes".to_string()]),
                (792., vec!["settings".to_string()])
            ]
        );
        // What comes after the table stays as it was.
        assert_eq!(wide.len(), 4);
        // The row counts once, by its tallest panel.
        let one = super::around_tables(
            &page(vec![notes(), panel("t", false, vec![table()])]),
            1600.,
        );
        let two = page(vec![
            notes(),
            panel("s", false, fields(2)),
            panel("t", false, vec![table()]),
        ]);
        assert_eq!(super::around_tables(&two, 1600.), one + super::GAP);
        // Too narrow to share: one under the other.
        assert_eq!(blocks(&ve, 700.).len(), 5);
    }

    #[test]
    fn short_panels_pile_beside_a_long_one() {
        let bank = |n: &str| panel(n, true, vec![text("a"), text("b"), text("c")]);
        let trims = page(vec![
            bank("bank1"),
            panel("settings", true, fields(24)),
            bank("bank2"),
        ]);
        let shape = columns(&blocks(&trims, 1312.));
        assert_eq!(shape[0], (300., vec!["bank1".into(), "bank2".into()]));
        assert_eq!(shape[1].1, ["settings"]);
        // Panels of one height keep a column each.
        let even = page(vec![
            panel("a", true, fields(5)),
            panel("b", true, fields(6)),
        ]);
        let shape = columns(&blocks(&even, 1000.));
        assert_eq!(shape.len(), 2);
        assert_eq!(shape[0].0, shape[1].0);
    }

    #[test]
    fn a_pin_and_its_test_share_a_row_however_they_are_nested() {
        let pair = |n: &str| panel(n, true, vec![pin(n), test_button()]);
        let outputs = page((0..18).map(|i| pair(&format!("p{i}"))).collect());
        let blocks = blocks(&outputs, 1312.);
        let [Block::Rows(columns)] = &blocks[..] else {
            panic!("{blocks:?}")
        };
        assert_eq!(
            columns.iter().map(Vec::len).collect::<Vec<_>>(),
            [9, 9],
            "as many as fit"
        );
        assert!(columns
            .iter()
            .flatten()
            .all(|r| matches!(r, Row::Pin(_, Some(_)))));
    }

    #[test]
    fn a_long_list_runs_on_in_columns_and_keeps_headings_with_their_rows() {
        let mut items = fields(8);
        items.push(Item::Text {
            text: "Heading".into(),
            style: TextStyle::Heading,
        });
        items.extend(fields(8));
        items.extend([text(""), text(""), text("")]);
        let long = panel("p", false, items);
        let rows = |width: f32| {
            let blocks = blocks(&long, width);
            let [Block::Rows(columns)] = &blocks[..] else {
                panic!("{blocks:?}")
            };
            columns.iter().map(Vec::len).collect::<Vec<_>>()
        };
        assert_eq!(rows(1000.), [8, 9], "the heading starts the second");
        // A note under a setting stays with it.
        let mut items = fields(4);
        items.extend([text("a note"), text("on two lines")]);
        items.extend(fields(4));
        let noted = panel("p", false, items);
        let [Block::Rows(columns)] = &blocks(&noted, 1000.)[..] else {
            panic!()
        };
        assert_eq!(columns.iter().map(Vec::len).collect::<Vec<_>>(), [7, 3]);
        assert_eq!(rows(600.), [17], "one column, no trailing spacers");
        assert_eq!(page_width(&long, 2400.), 2. * 520. + 16.);
        assert_eq!(page_width(&panel("s", false, fields(3)), 2400.), 720.);
        assert_eq!(page_width(&long, 640.), 640., "never past the window");
    }

    #[test]
    fn every_item_is_placed_once() {
        fn count(panel: &Panel) -> usize {
            panel
                .items
                .iter()
                .map(|i| match i {
                    Item::Panel(p) => count(p),
                    Item::Text { text, .. } if text.is_empty() => 0,
                    _ => 1,
                })
                .sum()
        }
        fn placed(blocks: &[Block], width: f32) -> usize {
            blocks
                .iter()
                .map(|b| match b {
                    Block::Rows(c) => c
                        .iter()
                        .flatten()
                        .map(|r| match r {
                            Row::Pin(_, Some(_)) => 2,
                            _ => 1,
                        })
                        .sum(),
                    Block::Commands(c) => c.len(),
                    Block::Gauges(g) => g.len(),
                    Block::Readouts(_, r) => r.len(),
                    Block::Lights(_, l) => l.len(),
                    Block::Wide(_) => 1,
                    Block::Panel(p) => placed(&super::blocks(p, width), width),
                    Block::Columns(c) => c
                        .iter()
                        .flat_map(|c| c.panels.iter().map(move |p| (p, c.width)))
                        .map(|(p, w)| placed(&super::blocks(p, w), w))
                        .sum(),
                })
                .sum()
        }
        let mixed = panel(
            "page",
            false,
            vec![
                field("top"),
                Item::Panel(panel("a", true, fields(20))),
                Item::Panel(panel("b", true, vec![pin("x"), test_button(), text("t")])),
                Item::Panel(panel("c", true, vec![table()])),
                Item::Panel(panel(
                    "d",
                    false,
                    vec![test_button(), text(""), test_button()],
                )),
                table(),
                field("last"),
            ],
        );
        for width in [280., 500., 800., 1100., 1400., 2600.] {
            assert_eq!(
                placed(&blocks(&mixed, width), width),
                count(&mixed),
                "at {width}"
            );
        }
    }
}
