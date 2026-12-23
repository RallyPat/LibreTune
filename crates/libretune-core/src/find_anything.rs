//! Ranking for "find anything" (the command palette, ⌘K): which of many
//! things a query means, best first, and how to show them in groups.
//!
//! Each thing is a [`Candidate`]: what it's called, where it is, the names
//! it goes by in the INI, and other words about it (units, help). A query
//! finds a candidate, in order of what's worth most:
//!
//! 1. by its title, the letters in order ([`crate::fuzzy`]): "vetb" finds
//!    "VE Table";
//! 2. by where it is and its title together: "idle target" finds "Target
//!    RPM" under "Idle";
//! 3. by an INI name: "injflow" finds "Injector size" (`injectorFlow`);
//! 4. by its other words, each word of the query starting a word there:
//!    "kpa" finds the fields in kPa. Worth least, and only from three
//!    letters on, so short queries stay sharp.
//!
//! Something used lately counts for a little more, the latest most. With
//! no query, only what was used lately is found, latest first.

use std::ops::Range;

use crate::fuzzy;

/// One thing the search can find.
#[derive(Debug, Clone, Copy)]
pub struct Candidate<'a> {
    pub title: &'a str,
    /// Where it is ("Idle › Closed-loop idle"), empty when nowhere.
    pub group: &'a str,
    /// The INI names it goes by (a constant, a table's map).
    pub names: &'a [String],
    /// Other words: units, help.
    pub words: &'a [String],
    /// How lately it was used: 0 is the latest. None: not lately.
    pub recent: Option<usize>,
}

/// A candidate the query found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Its place in the candidates given.
    pub index: usize,
    /// Higher is better; only comparable for the same query.
    pub score: i32,
    /// The title's letters that matched, as byte ranges, to highlight.
    pub marks: Vec<Range<usize>>,
    /// Found by an INI name or another word, not the title: that text.
    pub via: Option<String>,
}

/// Found by where it is, not the title alone.
const BY_GROUP: i32 = 20;
/// Found by an INI name.
const BY_NAME: i32 = 40;
/// What a find by other words is worth.
const BY_WORDS: i32 = 8;
/// The latest used thing's extra; each older one gets less.
const RECENT: i32 = 30;
const RECENT_STEP: i32 = 3;
/// Other words are searched from this many letters on.
const WORDS_FROM: usize = 3;

/// Every candidate `query` finds, best first; equals keep their order.
pub fn rank(query: &str, candidates: &[Candidate]) -> Vec<Hit> {
    let query = query.trim();
    let mut hits: Vec<Hit> = if query.is_empty() {
        candidates
            .iter()
            .enumerate()
            .filter_map(|(index, c)| {
                c.recent.map(|r| Hit {
                    index,
                    score: -(r as i32),
                    marks: Vec::new(),
                    via: None,
                })
            })
            .collect()
    } else {
        candidates
            .iter()
            .enumerate()
            .filter_map(|(index, c)| {
                let (score, marks, via) = find(query, c)?;
                let lately = c
                    .recent
                    .map_or(0, |r| (RECENT - RECENT_STEP * r as i32).max(RECENT_STEP));
                Some(Hit {
                    index,
                    score: score + lately,
                    marks,
                    via,
                })
            })
            .collect()
    };
    hits.sort_by(|a, b| b.score.cmp(&a.score).then(a.index.cmp(&b.index)));
    hits
}

/// How `query` finds `c`, if it does: its score, the title's marks, and
/// the text it was found by when not the title.
fn find(query: &str, c: &Candidate) -> Option<(i32, Vec<Range<usize>>, Option<String>)> {
    // Shorter titles first among equals, as a file finder does.
    let short = |score: i32| score - c.title.chars().count() as i32 / 4;
    if let Some(m) = fuzzy::find(query, c.title) {
        return Some((short(m.score), m.ranges, None));
    }
    if !c.group.is_empty() {
        let joined = format!("{} {}", c.group, c.title);
        let offset = c.group.len() + 1;
        if let Some(m) = fuzzy::find(query, &joined) {
            let marks = m
                .ranges
                .into_iter()
                .filter(|r| r.start >= offset)
                .map(|r| r.start - offset..r.end - offset)
                .collect();
            return Some((short(m.score) - BY_GROUP, marks, None));
        }
    }
    if let Some((name, m)) = c
        .names
        .iter()
        .filter_map(|n| fuzzy::find(query, n).map(|m| (n, m)))
        .max_by_key(|(_, m)| m.score)
    {
        return Some((short(m.score) - BY_NAME, Vec::new(), Some(name.clone())));
    }
    if query.chars().filter(|c| !c.is_whitespace()).count() < WORDS_FROM {
        return None;
    }
    let wanted: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let found = c.words.iter().find(|w| {
        let lower = w.to_lowercase();
        wanted.iter().all(|q| starts_a_word(&lower, q))
    })?;
    Some((BY_WORDS, Vec::new(), Some(found.clone())))
}

/// Whether `word` starts one of `text`'s words (both lower-case).
fn starts_a_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric())
    })
}

/// `hits` (best first) in groups by `kind`: the group with the best hit
/// first, each keeping at most `per_group` hits. Also how many hits there
/// were in all.
pub fn grouped<K: Copy + Eq>(
    hits: Vec<Hit>,
    kind: impl Fn(usize) -> K,
    per_group: usize,
) -> (Vec<(K, Vec<Hit>)>, usize) {
    let total = hits.len();
    let mut groups: Vec<(K, Vec<Hit>)> = Vec::new();
    for hit in hits {
        let k = kind(hit.index);
        match groups.iter_mut().find(|(g, _)| *g == k) {
            Some((_, list)) if list.len() < per_group => list.push(hit),
            Some(_) => {}
            None => groups.push((k, vec![hit])),
        }
    }
    (groups, total)
}

#[cfg(test)]
mod tests {
    use super::{grouped, rank, Candidate};

    fn c<'a>(title: &'a str, group: &'a str, names: &'a [String]) -> Candidate<'a> {
        Candidate {
            title,
            group,
            names,
            words: &[],
            recent: None,
        }
    }

    #[test]
    fn the_title_counts_most_then_the_place_then_the_ini_name() {
        let flow = vec!["injectorFlow".to_string()];
        let list = [
            c("Injector size", "Fuel › Injectors", &flow),
            c("Target RPM", "Idle › Closed-loop idle", &[]),
            c("Idle target table", "Idle", &[]),
        ];
        let hits = rank("idle target", &list);
        // The title wins over the place and title together.
        assert_eq!(hits.iter().map(|h| h.index).collect::<Vec<_>>(), [2, 1]);
        assert!(hits[0].score > hits[1].score);
        // Marks are in the title, also when the place matched too.
        assert_eq!(&list[1].title[hits[1].marks[0].clone()], "Target");

        let hits = rank("injflow", &list);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].via.as_deref(), Some("injectorFlow"));
        assert!(hits[0].marks.is_empty());
    }

    #[test]
    fn other_words_find_from_three_letters_and_at_word_starts() {
        let words = vec!["kPa".to_string(), "Manifold pressure at idle".to_string()];
        let list = [Candidate {
            title: "MAP sample",
            group: "",
            names: &[],
            words: &words,
            recent: None,
        }];
        assert_eq!(
            rank("pressure", &list)[0].via.as_deref(),
            Some("Manifold pressure at idle")
        );
        assert_eq!(rank("kpa", &list)[0].via.as_deref(), Some("kPa"));
        assert!(rank("ressure", &list).is_empty(), "inside a word");
        assert!(rank("pa", &list).is_empty(), "too short");
    }

    #[test]
    fn lately_used_rises_and_alone_fills_an_empty_query() {
        let list = [
            c("Injector dead time", "", &[]),
            Candidate {
                recent: Some(1),
                ..c("Injector opening", "", &[])
            },
            Candidate {
                recent: Some(0),
                ..c("Ignition table", "", &[])
            },
        ];
        let hits = rank("inj", &list);
        assert_eq!(hits[0].index, 1, "used lately");
        assert_eq!(
            rank("  ", &list)
                .iter()
                .map(|h| h.index)
                .collect::<Vec<_>>(),
            [2, 1]
        );
    }

    #[test]
    fn groups_follow_their_best_hit_and_keep_a_few() {
        let list = [
            c("Idle", "", &[]),
            c("Idle target", "", &[]),
            c("Idle valve", "", &[]),
            c("Idle advance", "", &[]),
        ];
        let kind = |i: usize| if i == 0 { 'c' } else { 'f' };
        let (groups, total) = grouped(rank("idle", &list), kind, 2);
        assert_eq!(total, 4);
        assert_eq!(groups[0].0, 'c');
        assert_eq!(groups[1].0, 'f');
        assert_eq!(groups[1].1.len(), 2);
    }
}
