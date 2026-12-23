//! A project's change history: every change to the tune, in order, as the
//! bytes it changed on the ECU's pages, with where it came from.
//!
//! Changes are found by comparing the pages with how they were last seen
//! ([`History::record`]), so every way of changing the tune is covered
//! without each one reporting it. A run of changes from one source to one
//! thing (a table, a dialog) within [`PAUSE`] is one entry. Burns,
//! connects and named checkpoints are markers between entries.
//!
//! Undo, redo and "go back to this entry" all move one cursor along the
//! same list and return the bytes to write. Changing the tune after going
//! back drops the entries that were ahead, as an editor's undo does.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Changes closer together than this (milliseconds), from the same source
/// to the same thing, make one entry.
pub const PAUSE: i64 = 15_000;

/// Entries kept; the oldest go first.
pub const KEPT: usize = 2_000;

/// The pages, by number.
pub type Pages = BTreeMap<u8, Vec<u8>>;

/// Where a change came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Edited by hand.
    You,
    AutoTune,
    /// The AI assistant's proposals, applied.
    Assistant,
    /// A tune file loaded over the project's.
    Loaded,
    /// Reset to the definition's defaults, or a generated base map.
    Reset,
    /// Read from the ECU when connecting.
    Ecu,
    /// Found changed when the project opened.
    Outside,
}

/// A point in the history that isn't a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "name")]
pub enum Mark {
    /// Written to the ECU's flash: what the engine runs after a key-off.
    Burned,
    Connected,
    Disconnected,
    /// Named by the user (were restore points).
    Checkpoint(String),
}

/// Bytes that changed on one page: `before` → `after`, from `offset`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub page: u8,
    pub offset: u16,
    #[serde(with = "hex_bytes")]
    pub before: Vec<u8>,
    #[serde(with = "hex_bytes")]
    pub after: Vec<u8>,
}

/// Bytes to put on a page at an offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    pub page: u8,
    pub offset: u16,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum What {
    Edit {
        source: Source,
        /// What changed, in words ("VE Table", "Injection configuration").
        label: String,
        changes: Vec<Change>,
    },
    Mark {
        mark: Mark,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    /// When it started (Unix milliseconds).
    pub at: i64,
    /// When it last grew (Unix milliseconds).
    pub until: i64,
    pub what: What,
}

impl Entry {
    pub fn changes(&self) -> &[Change] {
        match &self.what {
            What::Edit { changes, .. } => changes,
            What::Mark { .. } => &[],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct History {
    /// What the history belongs to (the definition's signature and page
    /// sizes): another definition can't take these bytes back.
    pub fingerprint: String,
    entries: Vec<Entry>,
    /// How many of `entries` the tune is at; the rest can be redone.
    cursor: usize,
    /// The pages as last seen.
    #[serde(with = "hex_pages")]
    seen: Pages,
    next_id: u64,
    /// Whether the last entry can still grow (no tab switch or marker since).
    open: bool,
}

impl History {
    pub fn new(fingerprint: impl Into<String>, pages: Pages) -> Self {
        Self {
            fingerprint: fingerprint.into(),
            entries: Vec::new(),
            cursor: 0,
            seen: pages,
            next_id: 1,
            open: false,
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// How many entries the tune is at (the rest are ahead, to redo).
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The pages as last seen: what the history says the tune is.
    pub fn seen(&self) -> &Pages {
        &self.seen
    }

    /// The bytes that differ between how the pages were last seen and
    /// `pages`, without recording them.
    pub fn pending(&self, pages: &Pages) -> Vec<Change> {
        diff(&self.seen, pages)
    }

    /// Record what changed since the pages were last seen, as `source`'s
    /// work. `label` names what the changes touched. Returns whether
    /// anything had changed.
    pub fn record(
        &mut self,
        pages: &Pages,
        source: Source,
        now: i64,
        label: impl FnOnce(&[Change]) -> String,
    ) -> bool {
        let changes = diff(&self.seen, pages);
        // A page the tune doesn't have right now (being read from the
        // ECU) is remembered as it was.
        for (page, bytes) in pages {
            self.seen.insert(*page, bytes.clone());
        }
        if changes.is_empty() {
            return false;
        }
        let label = label(&changes);
        self.entries.truncate(self.cursor);
        let grows = self.open
            && self.entries.last().is_some_and(|e| {
                now - e.until < PAUSE
                    && matches!(&e.what, What::Edit { source: s, label: l, .. }
                        if *s == source && *l == label)
            });
        if grows {
            let last = self.entries.last_mut().expect("checked above");
            last.until = now;
            if let What::Edit { changes: old, .. } = &mut last.what {
                *old = merge(old, &changes);
            }
            // Edited back to where it started: nothing left to undo.
            if last.changes().is_empty() {
                self.entries.pop();
                self.open = false;
            }
        } else {
            self.push(
                now,
                What::Edit {
                    source,
                    label,
                    changes,
                },
            );
            self.open = true;
        }
        self.cursor = self.entries.len();
        true
    }

    /// Put a marker where the tune is now (before any entries to redo).
    pub fn mark(&mut self, mark: Mark, now: i64) {
        // Burned twice in a row says nothing more (a checkpoint does: it
        // has a name).
        let again = self.cursor > 0
            && !matches!(mark, Mark::Checkpoint(_))
            && matches!(&self.entries[self.cursor - 1].what, What::Mark { mark: m } if *m == mark);
        if again {
            self.open = false;
            return;
        }
        let id = self.take_id();
        self.entries.insert(
            self.cursor,
            Entry {
                id,
                at: now,
                until: now,
                what: What::Mark { mark },
            },
        );
        self.cursor += 1;
        self.open = false;
        self.trim();
    }

    /// The next change starts a new entry (the user moved to another tab).
    pub fn close(&mut self) {
        self.open = false;
    }

    /// The writes that undo the last change, if any.
    pub fn undo(&mut self) -> Option<Vec<Write>> {
        let at = self.entries[..self.cursor]
            .iter()
            .rposition(|e| !e.changes().is_empty())?;
        Some(self.go_to(at))
    }

    /// The writes that redo the next change, if any.
    pub fn redo(&mut self) -> Option<Vec<Write>> {
        let at = self.entries[self.cursor..]
            .iter()
            .position(|e| !e.changes().is_empty())?;
        Some(self.go_to(self.cursor + at + 1))
    }

    /// Whether there's a change to undo / to redo.
    pub fn can_undo(&self) -> bool {
        self.entries[..self.cursor]
            .iter()
            .any(|e| !e.changes().is_empty())
    }

    pub fn can_redo(&self) -> bool {
        self.entries[self.cursor..]
            .iter()
            .any(|e| !e.changes().is_empty())
    }

    /// The writes that take the tune to just after entry `id`; `None` when
    /// there's no such entry.
    pub fn back_to(&mut self, id: u64) -> Option<Vec<Write>> {
        let at = self.entries.iter().position(|e| e.id == id)?;
        Some(self.go_to(at + 1))
    }

    /// Move the cursor to `target` entries applied; the bytes to write.
    fn go_to(&mut self, target: usize) -> Vec<Write> {
        let mut writes = Vec::new();
        if target < self.cursor {
            for e in self.entries[target..self.cursor].iter().rev() {
                for c in e.changes() {
                    writes.push(Write {
                        page: c.page,
                        offset: c.offset,
                        bytes: c.before.clone(),
                    });
                }
            }
        } else {
            for e in &self.entries[self.cursor..target] {
                for c in e.changes() {
                    writes.push(Write {
                        page: c.page,
                        offset: c.offset,
                        bytes: c.after.clone(),
                    });
                }
            }
        }
        for w in &writes {
            if let Some(page) = self.seen.get_mut(&w.page) {
                let start = w.offset as usize;
                if let Some(dst) = page.get_mut(start..start + w.bytes.len()) {
                    dst.copy_from_slice(&w.bytes);
                }
            }
        }
        self.cursor = target;
        self.open = false;
        writes
    }

    fn push(&mut self, now: i64, what: What) {
        let id = self.take_id();
        self.entries.push(Entry {
            id,
            at: now,
            until: now,
            what,
        });
        self.trim();
    }

    fn take_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn trim(&mut self) {
        let over = self.entries.len().saturating_sub(KEPT);
        if over > 0 {
            self.entries.drain(..over);
            self.cursor = self.cursor.saturating_sub(over);
        }
    }
}

/// The runs of bytes that differ between `old` and `new`. A page only one
/// side has, or of another size, isn't compared: those come from a
/// different definition, which starts a new history.
pub fn diff(old: &Pages, new: &Pages) -> Vec<Change> {
    let mut changes = Vec::new();
    for (&page, before) in old {
        let Some(after) = new.get(&page) else {
            continue;
        };
        if before.len() != after.len() {
            continue;
        }
        let mut i = 0;
        while i < before.len() {
            if before[i] == after[i] {
                i += 1;
                continue;
            }
            let start = i;
            while i < before.len() && before[i] != after[i] {
                i += 1;
            }
            changes.push(Change {
                page,
                offset: start as u16,
                before: before[start..i].to_vec(),
                after: after[start..i].to_vec(),
            });
        }
    }
    changes
}

/// `first` then `then`, as one set of changes: each byte keeps its first
/// `before` and its last `after`; bytes back where they started drop out.
fn merge(first: &[Change], then: &[Change]) -> Vec<Change> {
    let mut bytes: BTreeMap<(u8, usize), (u8, u8)> = BTreeMap::new();
    for c in first.iter().chain(then) {
        for (i, (&b, &a)) in c.before.iter().zip(&c.after).enumerate() {
            bytes
                .entry((c.page, c.offset as usize + i))
                .and_modify(|e| e.1 = a)
                .or_insert((b, a));
        }
    }
    let mut out: Vec<Change> = Vec::new();
    for ((page, at), (b, a)) in bytes {
        if b == a {
            continue;
        }
        match out.last_mut() {
            Some(c) if c.page == page && c.offset as usize + c.after.len() == at => {
                c.before.push(b);
                c.after.push(a);
            }
            _ => out.push(Change {
                page,
                offset: at as u16,
                before: vec![b],
                after: vec![a],
            }),
        }
    }
    out
}

mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&to_hex(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        from_hex(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }

    pub fn to_hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn from_hex(s: &str) -> Result<Vec<u8>, String> {
        if !s.len().is_multiple_of(2) {
            return Err("odd number of hex digits".into());
        }
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|e| e.to_string()))
            .collect()
    }
}

mod hex_pages {
    use super::hex_bytes::{from_hex, to_hex};
    use super::Pages;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::collections::BTreeMap;

    pub fn serialize<S: Serializer>(pages: &Pages, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(pages.iter().map(|(p, b)| (p.to_string(), to_hex(b))))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Pages, D::Error> {
        let raw = BTreeMap::<String, String>::deserialize(d)?;
        raw.into_iter()
            .map(|(p, b)| {
                let page = p.parse::<u8>().map_err(serde::de::Error::custom)?;
                Ok((page, from_hex(&b).map_err(serde::de::Error::custom)?))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(bytes: &[u8]) -> Pages {
        [(0u8, bytes.to_vec())].into_iter().collect()
    }

    fn named(_: &[Change]) -> String {
        "VE Table".into()
    }

    #[test]
    fn edits_close_together_to_one_thing_are_one_entry() {
        let mut h = History::new("sig", pages(&[0, 0, 0, 0]));
        assert!(h.record(&pages(&[1, 0, 0, 0]), Source::You, 0, named));
        assert!(h.record(&pages(&[1, 0, 2, 0]), Source::You, 5_000, named));
        assert!(!h.record(&pages(&[1, 0, 2, 0]), Source::You, 6_000, named));
        assert_eq!(h.entries().len(), 1);
        // Bytes 0 and 2, not 1 in between.
        assert_eq!(h.entries()[0].changes().len(), 2);

        // A pause, another source, another thing or a tab switch starts
        // a new one.
        h.record(&pages(&[2, 0, 2, 0]), Source::You, 5_000 + PAUSE, named);
        h.record(
            &pages(&[3, 0, 2, 0]),
            Source::AutoTune,
            5_000 + PAUSE,
            named,
        );
        h.record(
            &pages(&[3, 1, 2, 0]),
            Source::AutoTune,
            5_000 + PAUSE,
            |_| "Other".into(),
        );
        h.close();
        h.record(
            &pages(&[3, 1, 2, 9]),
            Source::AutoTune,
            5_000 + PAUSE,
            |_| "Other".into(),
        );
        assert_eq!(h.entries().len(), 5);
    }

    #[test]
    fn undo_and_redo_walk_the_same_list_past_markers() {
        let mut h = History::new("sig", pages(&[0, 0]));
        h.record(&pages(&[5, 0]), Source::You, 0, named);
        h.mark(Mark::Burned, 1);
        h.record(&pages(&[5, 7]), Source::You, 2, |_| "Other".into());

        let w = h.undo().unwrap();
        assert_eq!(
            w,
            [Write {
                page: 0,
                offset: 1,
                bytes: vec![0]
            }]
        );
        assert_eq!(h.seen(), &pages(&[5, 0]));
        let w = h.undo().unwrap();
        assert_eq!(
            w,
            [Write {
                page: 0,
                offset: 0,
                bytes: vec![0]
            }]
        );
        assert!(h.undo().is_none());
        assert_eq!(h.cursor(), 0);

        h.redo().unwrap();
        assert_eq!(h.cursor(), 1);
        h.redo().unwrap();
        assert_eq!(h.cursor(), 3, "past the burn");
        assert!(h.redo().is_none());
        assert_eq!(h.seen(), &pages(&[5, 7]));
    }

    #[test]
    fn going_back_to_an_entry_undoes_everything_after_it() {
        let mut h = History::new("sig", pages(&[0, 0, 0]));
        h.record(&pages(&[1, 0, 0]), Source::You, 0, named);
        h.mark(Mark::Burned, 1);
        let burned = h.entries()[1].id;
        h.record(&pages(&[1, 2, 0]), Source::AutoTune, 2, named);
        h.record(&pages(&[1, 2, 3]), Source::You, 3, |_| "Other".into());

        let w = h.back_to(burned).unwrap();
        assert_eq!(
            w,
            [
                Write {
                    page: 0,
                    offset: 2,
                    bytes: vec![0]
                },
                Write {
                    page: 0,
                    offset: 1,
                    bytes: vec![0]
                },
            ]
        );
        assert_eq!(h.seen(), &pages(&[1, 0, 0]));
        assert!(h.can_redo());

        // A new change drops what was ahead.
        h.record(&pages(&[4, 0, 0]), Source::You, 4, named);
        assert!(!h.can_redo());
        assert_eq!(h.entries().len(), 3);
    }

    #[test]
    fn a_marker_while_back_keeps_the_changes_ahead() {
        let mut h = History::new("sig", pages(&[0]));
        h.record(&pages(&[1]), Source::You, 0, named);
        h.undo();
        h.mark(Mark::Connected, 1);
        assert!(h.can_redo());
        h.redo();
        assert_eq!(h.seen(), &pages(&[1]));
    }

    #[test]
    fn edited_back_to_the_start_leaves_nothing_to_undo() {
        let mut h = History::new("sig", pages(&[0]));
        h.record(&pages(&[1]), Source::You, 0, named);
        h.record(&pages(&[0]), Source::You, 1, named);
        assert!(h.entries().is_empty());
        assert!(!h.can_undo());
    }

    #[test]
    fn a_page_missing_for_a_while_is_compared_when_it_is_back() {
        let mut h = History::new("sig", pages(&[0]));
        h.record(&Pages::new(), Source::You, 0, named);
        assert!(h.record(&pages(&[3]), Source::Ecu, 1, named));
    }

    #[test]
    fn pages_of_another_size_are_not_compared() {
        let changes = diff(&pages(&[0, 0]), &pages(&[1, 1, 1]));
        assert!(changes.is_empty());
    }

    #[test]
    fn it_saves_and_reads_back() {
        let mut h = History::new("sig", pages(&[0, 255]));
        h.record(&pages(&[16, 255]), Source::Loaded, 0, |_| "tune.msq".into());
        h.mark(Mark::Checkpoint("Before the dyno".into()), 1);
        let json = serde_json::to_string(&h).unwrap();
        assert!(json.contains("\"before\":\"00\""), "{json}");
        let back: History = serde_json::from_str(&json).unwrap();
        assert_eq!(back, h);
    }

    #[test]
    fn the_same_marker_twice_in_a_row_is_kept_once() {
        let mut h = History::new("sig", pages(&[0]));
        h.mark(Mark::Burned, 0);
        h.mark(Mark::Burned, 1);
        h.mark(Mark::Checkpoint("a".into()), 2);
        h.mark(Mark::Checkpoint("a".into()), 3);
        assert_eq!(h.entries().len(), 3);
    }

    #[test]
    fn the_oldest_entries_go_first() {
        let mut h = History::new("sig", pages(&[0]));
        for i in 0..(KEPT + 5) {
            h.mark(Mark::Checkpoint(i.to_string()), i as i64);
        }
        assert_eq!(h.entries().len(), KEPT);
        assert_eq!(h.cursor(), KEPT);
        assert_eq!(h.entries()[0].id, 6);
    }
}
