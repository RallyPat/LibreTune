//! A CAN bus as heard through an SLCAN adapter: the newest frames, which
//! bytes of each changed since its ID's last frame, and every ID's count
//! and rate.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

/// How many frames [`Monitor`] keeps; older ones are dropped.
pub const KEPT: usize = 10_000;

/// One frame off the bus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CanFrame {
    /// Since the capture started.
    pub timestamp_ms: u64,
    /// Hex, as the adapter sends it: 3 digits, or 8 for an extended ID.
    pub id: String,
    pub extended: bool,
    pub remote: bool,
    /// The data bytes in hex, two digits each, no spaces.
    pub data: String,
}

impl CanFrame {
    pub fn bytes(&self) -> Vec<u8> {
        self.data
            .as_bytes()
            .chunks(2)
            .filter_map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
            .collect()
    }

    /// The ID as shown: `0x360`, or `0x18DAF110` extended.
    pub fn id_label(&self) -> String {
        let id = self.id.trim_start_matches('0');
        let width = if self.extended { 8 } else { 3 };
        format!("0x{:0>width$}", id.to_ascii_uppercase())
    }
}

/// A frame kept, with what's known of it against its ID's last frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub frame: CanFrame,
    /// Bit `i` set: byte `i` differs from the ID's frame before.
    pub changed: u8,
    /// Milliseconds since that frame (`None` for an ID's first).
    pub since_ms: Option<u64>,
}

/// What one ID has sent.
#[derive(Debug, Clone, PartialEq)]
pub struct IdStats {
    pub label: String,
    pub count: u64,
    pub first_ms: u64,
    pub last_ms: u64,
    pub last: Vec<u8>,
}

impl IdStats {
    /// Frames a second, over the time it has been heard.
    pub fn rate_hz(&self) -> Option<f64> {
        let span = self.last_ms.saturating_sub(self.first_ms);
        (self.count > 1 && span > 0).then(|| (self.count - 1) as f64 * 1000.0 / span as f64)
    }
}

/// The bus so far.
#[derive(Debug, Default)]
pub struct Monitor {
    kept: VecDeque<Heard>,
    ids: BTreeMap<String, IdStats>,
    /// Every frame heard, the dropped ones too.
    pub total: u64,
}

impl Monitor {
    pub fn push(&mut self, frame: CanFrame) {
        let bytes = frame.bytes();
        let label = frame.id_label();
        let (changed, since_ms) = match self.ids.get_mut(&label) {
            Some(stats) => {
                let mut changed = 0u8;
                for (i, b) in bytes.iter().enumerate().take(8) {
                    if stats.last.get(i) != Some(b) {
                        changed |= 1 << i;
                    }
                }
                let since = frame.timestamp_ms.saturating_sub(stats.last_ms);
                stats.count += 1;
                stats.last_ms = frame.timestamp_ms;
                stats.last = bytes;
                (changed, Some(since))
            }
            None => {
                self.ids.insert(
                    label.clone(),
                    IdStats {
                        label,
                        count: 1,
                        first_ms: frame.timestamp_ms,
                        last_ms: frame.timestamp_ms,
                        last: bytes,
                    },
                );
                (0, None)
            }
        };
        self.kept.push_back(Heard {
            frame,
            changed,
            since_ms,
        });
        if self.kept.len() > KEPT {
            self.kept.pop_front();
        }
        self.total += 1;
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The frames kept, oldest first.
    pub fn kept(&self) -> &VecDeque<Heard> {
        &self.kept
    }

    /// Every ID heard, in order.
    pub fn ids(&self) -> impl Iterator<Item = &IdStats> {
        self.ids.values()
    }

    /// Frames a second over the last second heard.
    pub fn rate_hz(&self) -> f64 {
        let Some(last) = self.kept.back() else {
            return 0.0;
        };
        let last = last.frame.timestamp_ms;
        self.kept
            .iter()
            .rev()
            .take_while(|h| h.frame.timestamp_ms + 1000 > last)
            .count() as f64
    }

    /// Indexes into [`Self::kept`], newest first, of the frames whose ID
    /// or bytes contain `query` (any case, spaces ignored) and, when
    /// given, of one ID only.
    pub fn matching(&self, query: &str, id: Option<&str>) -> Vec<usize> {
        let q: String = query
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_uppercase();
        let q = q.trim_start_matches("0X");
        (0..self.kept.len())
            .rev()
            .filter(|&i| {
                let h = &self.kept[i];
                let label = h.frame.id_label();
                id.is_none_or(|id| label == id)
                    && (q.is_empty()
                        || label[2..].contains(q)
                        || h.frame.data.to_ascii_uppercase().contains(q))
            })
            .collect()
    }
}

/// The frames as a text log: a line each.
pub fn to_text(frames: impl IntoIterator<Item = CanFrame>) -> String {
    let mut out = String::from("Timestamp (ms)  ID        Format    Type      Data\n");
    for f in frames {
        let bytes = f
            .bytes()
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        out.push_str(&format!(
            "{:>14}  {:0>8}  {:<8}  {:<8}  {}\n",
            f.timestamp_ms,
            f.id.to_ascii_uppercase(),
            if f.extended { "Extended" } else { "Standard" },
            if f.remote { "Remote" } else { "Data" },
            bytes
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ms: u64, id: &str, data: &str) -> CanFrame {
        CanFrame {
            timestamp_ms: ms,
            id: id.into(),
            extended: id.len() > 3,
            remote: false,
            data: data.into(),
        }
    }

    #[test]
    fn each_frame_knows_which_bytes_changed_since_its_id_last_sent() {
        let mut m = Monitor::default();
        m.push(frame(0, "360", "0C4A0062"));
        m.push(frame(5, "361", "00"));
        m.push(frame(20, "360", "0C4B0063"));
        let kept: Vec<_> = m.kept().iter().map(|h| (h.changed, h.since_ms)).collect();
        assert_eq!(kept, [(0, None), (0, None), (0b1010, Some(20))]);
        let ids: Vec<_> = m
            .ids()
            .map(|s| (s.label.clone(), s.count, s.rate_hz()))
            .collect();
        assert_eq!(
            ids,
            [
                ("0x360".to_string(), 2, Some(50.0)),
                ("0x361".into(), 1, None)
            ]
        );
        assert_eq!(m.rate_hz(), 3.0);
        assert_eq!(frame(0, "18DAF110", "").id_label(), "0x18DAF110");
        assert_eq!(frame(0, "07E", "").id_label(), "0x07E");
    }

    #[test]
    fn the_newest_ten_thousand_are_kept_and_can_be_searched() {
        let mut m = Monitor::default();
        for i in 0..(KEPT as u64 + 5) {
            m.push(frame(i, if i % 2 == 0 { "360" } else { "470" }, "AABB"));
        }
        assert_eq!(m.kept().len(), KEPT);
        assert_eq!(m.total, KEPT as u64 + 5);
        assert_eq!(m.kept()[0].frame.timestamp_ms, 5);
        let ones = m.matching("", Some("0x470"));
        assert_eq!(ones.len(), KEPT / 2);
        assert_eq!(
            m.kept()[ones[0]].frame.timestamp_ms,
            KEPT as u64 + 3,
            "newest first"
        );
        assert_eq!(m.matching("0x36", None).len(), KEPT / 2);
        assert_eq!(m.matching("aa bb", None).len(), KEPT);
        assert!(m.matching("CC", None).is_empty());
        m.clear();
        assert!(m.kept().is_empty() && m.total == 0);
    }

    #[test]
    fn frames_write_as_a_text_log() {
        let text = to_text([
            frame(1234, "360", "0C4A"),
            CanFrame {
                remote: true,
                ..frame(9, "18DAF110", "")
            },
        ]);
        assert_eq!(
            text,
            "Timestamp (ms)  ID        Format    Type      Data\n\
             \x20         1234  00000360  Standard  Data      0C 4A\n\
             \x20            9  18DAF110  Extended  Remote    \n"
        );
    }
}
