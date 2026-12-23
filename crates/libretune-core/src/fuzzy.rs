//! Fuzzy matching for "find anything" searches (the new tab, later the
//! command palette): the query's letters must appear in the text in order,
//! not necessarily together, so "vetb" finds "VE Table" and "igntab" finds
//! "Ignition Table". Spaces in the query are ignored.
//!
//! A match may skip letters inside a word ("tb" in "Table") but only moves
//! on to a later word at its first letter, so "idle" finds "Idle settings"
//! and "Closed-loop idle", not "Dwell Table" (d…l…e). The query as one piece
//! anywhere in the text ("able" in "Table") matches too, worth less.
//!
//! A match is scored so the likely one comes first: letters that start a
//! word, letters that follow each other, and a match near the start count
//! for more; letters skipped between matches count against it. Of the ways
//! the letters can line up, the best scoring one is kept, with where its
//! letters are (to highlight them).

/// One way the query lines up with a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// Higher is better; only comparable for the same query.
    pub score: i32,
    /// Byte ranges of `text` that matched, merged where they touch.
    pub ranges: Vec<std::ops::Range<usize>>,
}

const MATCHED: i32 = 16;
const WORD_START: i32 = 24;
const FIRST_LETTER: i32 = 12;
const RUN: i32 = 20;
const SAME_CASE: i32 = 1;
/// Per letter skipped between two matched letters.
const GAP: i32 = 2;
/// Per letter before the first matched letter, up to `LEAD_MAX`.
const LEAD: i32 = 1;
const LEAD_MAX: i32 = 12;
/// A match only as one piece inside a word, not by word starts.
const INSIDE: i32 = 30;

/// The best way `query` lines up with `text`, or None when its letters
/// aren't all in `text` in order. An empty query matches nothing.
pub fn find(query: &str, text: &str) -> Option<Match> {
    let query: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).collect();
    if query.is_empty() {
        return None;
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let n = chars.len();
    let m = query.len();
    if m > n {
        return None;
    }
    let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
    let lower: Vec<char> = chars.iter().map(|&(_, c)| fold(c)).collect();
    let wanted: Vec<char> = query.iter().map(|&c| fold(c)).collect();
    // A quick pass: are the letters there at all, in order?
    let mut at = 0;
    for &q in &wanted {
        at += lower[at..].iter().position(|&c| c == q)? + 1;
    }
    // What a letter matched at `j` earns, wherever the one before it was.
    let earn = |i: usize, j: usize| -> i32 {
        let mut s = MATCHED;
        if word_start(&chars, j) {
            s += WORD_START;
        }
        if j == 0 {
            s += FIRST_LETTER;
        }
        if chars[j].1 == query[i] {
            s += SAME_CASE;
        }
        s
    };
    const NONE: i32 = i32::MIN / 4;
    // best[i][j]: the best score for query[..=i] with query[i] at text j;
    // from[i][j]: where query[i - 1] was for that score.
    let mut best = vec![vec![NONE; n]; m];
    let mut from = vec![vec![usize::MAX; n]; m];
    let starts: Vec<bool> = (0..n).map(|j| word_start(&chars, j)).collect();
    for j in 0..n {
        if lower[j] == wanted[0] && starts[j] {
            let lead = (j as i32 * LEAD).min(LEAD_MAX);
            best[0][j] = earn(0, j) - lead;
        }
    }
    for i in 1..m {
        // The best of best[i-1][k] + GAP·k over k < j - 1 (a gap of
        // j - k - 1 letters costs GAP each), kept as j moves right: over
        // every k (for a letter that starts a word), and over the k in the
        // same word as j (for one inside a word).
        let mut far: (i32, usize) = (NONE, usize::MAX);
        let mut far_in_word: (i32, usize) = (NONE, usize::MAX);
        for j in i..n {
            if starts[j] {
                far_in_word = (NONE, usize::MAX);
            }
            if j >= 2 {
                let k = j - 2;
                let v = best[i - 1][k];
                if v > NONE {
                    let lifted = (v + GAP * k as i32, k);
                    if lifted.0 > far.0 {
                        far = lifted;
                    }
                    let same_word = !starts[k + 1..=j].iter().any(|&s| s);
                    if same_word && lifted.0 > far_in_word.0 {
                        far_in_word = lifted;
                    }
                }
            }
            if lower[j] != wanted[i] {
                continue;
            }
            let far = if starts[j] { far } else { far_in_word };
            let mut pick: (i32, usize) = (NONE, usize::MAX);
            let next_to = best[i - 1][j - 1];
            if next_to > NONE {
                pick = (next_to + RUN, j - 1);
            }
            if far.0 > NONE {
                let gapped = far.0 - GAP * (j as i32 - 1);
                if gapped > pick.0 {
                    pick = (gapped, far.1);
                }
            }
            if pick.0 > NONE {
                best[i][j] = pick.0 + earn(i, j);
                from[i][j] = pick.1;
            }
        }
    }
    let (end, &score) = best[m - 1]
        .iter()
        .enumerate()
        .max_by_key(|&(j, s)| (*s, std::cmp::Reverse(j)))?;
    if score <= NONE {
        return inside_a_word(&lower, &wanted, &chars);
    }
    let mut at = vec![0; m];
    let mut j = end;
    for i in (0..m).rev() {
        at[i] = j;
        if i > 0 {
            j = from[i][j];
        }
    }
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    for j in at {
        let start = chars[j].0;
        let end = start + chars[j].1.len_utf8();
        match ranges.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => ranges.push(start..end),
        }
    }
    Some(Match { score, ranges })
}

/// The query as one piece inside the text, when it doesn't line up with
/// word starts: worth a run of letters, less `INSIDE`.
fn inside_a_word(lower: &[char], wanted: &[char], chars: &[(usize, char)]) -> Option<Match> {
    let at = lower.windows(wanted.len()).position(|w| w == wanted)?;
    let m = wanted.len() as i32;
    let lead = (at as i32 * LEAD).min(LEAD_MAX);
    let score = MATCHED * m + RUN * (m - 1) - lead - INSIDE;
    let last = chars[at + wanted.len() - 1];
    let piece = chars[at].0..last.0 + last.1.len_utf8();
    Some(Match {
        score,
        ranges: Vec::from([piece]),
    })
}

/// Whether the letter at `j` starts a word: the first letter, one after a
/// space or punctuation, a capital after a small letter (camelCase), or the
/// first digit of a number.
fn word_start(chars: &[(usize, char)], j: usize) -> bool {
    if j == 0 {
        return true;
    }
    let (prev, this) = (chars[j - 1].1, chars[j].1);
    (!prev.is_alphanumeric() && this.is_alphanumeric())
        || (prev.is_lowercase() && this.is_uppercase())
        || (!prev.is_ascii_digit() && this.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::find;

    fn score(q: &str, t: &str) -> i32 {
        find(q, t).map_or(i32::MIN, |m| m.score)
    }

    fn marked(q: &str, t: &str) -> Vec<&'static str> {
        let t: &'static str = Box::leak(t.to_string().into_boxed_str());
        find(q, t)
            .map(|m| m.ranges.into_iter().map(|r| &t[r]).collect())
            .unwrap_or_default()
    }

    #[test]
    fn letters_in_order_match_anywhere_and_case_and_spaces_do_not_matter() {
        assert!(find("vetb", "VE Table").is_some());
        assert!(find("igntab", "Ignition Table").is_some());
        assert!(find("ve tab", "VE Table").is_some());
        assert!(find("SPARK", "Spark Table").is_some());
        assert!(find("tbv", "VE Table").is_none());
        assert!(find("", "VE Table").is_none());
        assert!(find("xyz", "VE Table").is_none());
    }

    #[test]
    fn a_later_word_is_entered_at_its_first_letter_only() {
        // d…l…e across "Dwell Table" is no match for "idle".
        assert!(find("idle", "Dwell Table").is_none());
        assert!(find("idle", "Ignition Dwell Table").is_none());
        assert!(find("idle", "Closed-loop idle timing").is_some());
        // Inside one word, letters may be skipped.
        assert!(find("igntb", "Ignition Table").is_some());
        assert_eq!(marked("vetb", "VE Table"), ["VE", "T", "b"]);
        // One piece inside a word still matches, below word starts.
        assert_eq!(marked("able", "Table"), ["able"]);
        assert!(score("tab", "Dwell Table") > score("able", "Dwell Table"));
    }

    #[test]
    fn word_starts_and_runs_beat_scattered_letters() {
        // "at" in AFR Table: A of AFR then T of Table, not the "at" inside
        // "Spark Table"'s middle.
        assert!(score("at", "AFR Table") > score("at", "Data Log"));
        // A prefix run beats the same letters spread out.
        assert!(score("spark", "Spark Table") > score("spark", "Sensor Park"));
        assert!(score("idle", "Idle settings") > score("idle", "Fuel trim idle"));
        assert!(score("idle", "Fuel trim idle") > score("idle", "Injector deadtime limit lead"));
        // Initials find the words they start.
        assert!(score("ign", "Ignition Table") > score("ign", "Timing Signal"));
    }

    #[test]
    fn the_best_alignment_is_highlighted() {
        // Not the first "t" (in "Setup"): the one that starts "Table".
        assert_eq!(marked("vt", "VE Setup Table"), ["V", "T"]);
        assert_eq!(marked("vetab", "VE Table"), ["VE", "Tab"]);
        assert_eq!(marked("cltc", "cltCurve"), ["cltC"]);
        // Byte ranges stay right past letters wider than one byte.
        assert_eq!(marked("tc", "Temp °C Curve"), ["T", "C"]);
    }
}
