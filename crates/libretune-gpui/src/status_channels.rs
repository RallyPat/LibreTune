//! Choosing the status bar's live channels (Settings › Appearance). The
//! choice is the backend's `status_bar_channels` setting; empty means the
//! INI's own defaults (its front-page gauges).

use libretune_backend::channels::ChannelInfo;

/// The most channels the status bar takes.
pub const MAX: usize = 64;

/// The most channels listed to add at once; searching narrows the rest.
pub const LISTED: usize = 200;

/// The channels that can still be added: not chosen yet, and matching every
/// word of `query` in the name or the label (case ignored), in INI order.
pub fn available<'a>(
    all: &'a [ChannelInfo],
    chosen: &[String],
    query: &str,
) -> Vec<&'a ChannelInfo> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    all.iter()
        .filter(|c| !chosen.contains(&c.name))
        .filter(|c| {
            let text = format!(
                "{} {}",
                c.name.to_lowercase(),
                c.label.as_deref().unwrap_or("").to_lowercase()
            );
            words.iter().all(|w| text.contains(w.as_str()))
        })
        .collect()
}

/// `list` with the item at `index` moved by `by` places (−1 up, +1 down),
/// stopping at the ends.
pub fn moved(list: &[String], index: usize, by: isize) -> Vec<String> {
    let mut out = list.to_vec();
    if index < out.len() {
        let to = (index as isize + by).clamp(0, out.len() as isize - 1) as usize;
        let item = out.remove(index);
        out.insert(to, item);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: &str, label: &str) -> ChannelInfo {
        ChannelInfo {
            name: name.into(),
            label: (!label.is_empty()).then(|| label.into()),
            units: String::new(),
            scale: 1.0,
            translate: 0.0,
        }
    }

    #[test]
    fn available_leaves_out_the_chosen_and_matches_name_or_label() {
        let all = [
            info("RPMValue", "Engine speed"),
            info("coolant", "Coolant temp"),
            info("intake", "Intake air temp"),
            info("TPSValue", ""),
        ];
        let names =
            |v: Vec<&ChannelInfo>| v.into_iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        let chosen = vec!["coolant".to_string()];
        assert_eq!(
            names(available(&all, &chosen, "")),
            ["RPMValue", "intake", "TPSValue"]
        );
        assert_eq!(names(available(&all, &chosen, "TEMP")), ["intake"]);
        assert_eq!(names(available(&all, &chosen, "engine rpm")), ["RPMValue"]);
        assert!(available(&all, &chosen, "speed boost").is_empty());
    }

    #[test]
    fn moving_stops_at_the_ends() {
        let list: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        assert_eq!(moved(&list, 2, -1), ["a", "c", "b"]);
        assert_eq!(moved(&list, 0, -1), ["a", "b", "c"]);
        assert_eq!(moved(&list, 1, 5), ["a", "c", "b"]);
        assert_eq!(moved(&list, 9, 1), ["a", "b", "c"]);
    }
}
