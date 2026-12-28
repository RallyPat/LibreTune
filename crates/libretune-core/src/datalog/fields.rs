//! The fields of a text table (a CSV log, a dyno export), whatever the
//! country it was written in: `,`, `;` or tab between them, and a decimal
//! point or comma in the numbers.

/// What separates the fields of a table that opens with `header`. A tab or
/// `;` counts only when the first row under the header has it too: a name
/// may hold one.
pub(super) fn separator<'a>(header: &str, rows: impl IntoIterator<Item = &'a str>) -> char {
    let row = rows.into_iter().find(|r| !r.trim().is_empty());
    let has = |line: &str, sep| split(line, sep).len() > 1;
    ['\t', ';']
        .into_iter()
        .find(|sep| has(header, *sep) && row.is_none_or(|r| has(r, *sep)))
        .unwrap_or(',')
}

/// The fields of a line, without their quotes and the space around them. A
/// separator inside quotes belongs to its field.
pub(super) fn split(line: &str, sep: char) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    for ch in line.chars() {
        match ch {
            '"' => quoted = !quoted,
            c if c == sep && !quoted => {
                fields.push(field.trim().to_string());
                field.clear();
            }
            c => field.push(c),
        }
    }
    fields.push(field.trim().to_string());
    fields
}

/// A field's number. A comma is the decimal mark ("14,7"), unless a point
/// or another comma after it says it groups thousands ("1,234.5"). In a
/// file separated by commas a quoted "6,500" is grouped too.
pub(super) fn number(field: &str, sep: char) -> Option<f64> {
    let field = field.trim();
    let Some(comma) = field.rfind(',') else {
        return field.parse().ok();
    };
    let grouped = field.rfind('.').is_some_and(|point| point > comma)
        || field.matches(',').count() > 1
        || (sep == ',' && field.len() - comma == 4);
    if grouped {
        field.replace(',', "").parse().ok()
    } else {
        field.replace('.', "").replace(',', ".").parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::{number, separator, split};

    #[test]
    fn the_separator_is_the_one_both_header_and_rows_have() {
        assert_eq!(separator("Time,rpm", ["0,800"]), ',');
        assert_eq!(separator("Time;rpm;afr", ["", "0,05;800;14,7"]), ';');
        assert_eq!(separator("RPM, 1/min;Power, kW", ["3000;75,5"]), ';');
        assert_eq!(separator("Time\trpm", ["0\t800"]), '\t');
        // A name with a semicolon in a comma file.
        assert_eq!(separator("Time,afr; raw", ["0,14.7"]), ',');
        assert_eq!(separator("Time,\"a;b\"", []), ',');
    }

    #[test]
    fn numbers_are_read_with_either_decimal_mark() {
        assert_eq!(number("14.7", ','), Some(14.7));
        assert_eq!(number("14,7", ';'), Some(14.7));
        assert_eq!(number("-0,125", ';'), Some(-0.125));
        assert_eq!(number("1.234,5", ';'), Some(1234.5));
        assert_eq!(number("1,234.5", ';'), Some(1234.5));
        assert_eq!(number("1,234,567", ','), Some(1_234_567.0));
        assert_eq!(number("6,500", ','), Some(6500.0));
        assert_eq!(number("14,7", ','), Some(14.7));
        assert_eq!(number("Off", ';'), None);
        assert_eq!(number("", ';'), None);
    }

    #[test]
    fn quotes_keep_a_separator_in_its_field() {
        assert_eq!(
            split("1000, 50.5,\"a,b\",", ','),
            ["1000", "50.5", "a,b", ""]
        );
    }
}
