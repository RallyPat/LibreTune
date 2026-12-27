//! The sounds of [`crate::alerts`], made here rather than recorded: a WAV
//! file in memory, for whatever plays it.

use crate::alerts::Level;

const RATE: u32 = 44_100;

/// One note: its pitch (0 is silence) and length in seconds.
type Note = (f32, f32);

/// Two soft notes going up: look when you can.
const WARNING: &[Note] = &[(880., 0.14), (0., 0.05), (1174.7, 0.22)];

/// Six quick ones, high and higher by turns, where the ear is sharpest and
/// an engine makes the least noise: look now.
const DANGER: &[Note] = &[
    (1568., 0.09),
    (0., 0.03),
    (2093., 0.09),
    (0., 0.05),
    (1568., 0.09),
    (0., 0.03),
    (2093., 0.09),
    (0., 0.05),
    (1568., 0.09),
    (0., 0.03),
    (2093., 0.09),
];

/// The sound for `level` as a WAV file (16-bit mono), at `volume` from 0 to
/// 100.
pub fn wav(level: Level, volume: u32) -> Vec<u8> {
    let samples = samples(level, volume);
    let bytes = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes()); // PCM
    out.extend(1u16.to_le_bytes()); // one channel
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    out
}

fn samples(level: Level, volume: u32) -> Vec<i16> {
    let notes = match level {
        Level::Warning => WARNING,
        Level::Danger => DANGER,
    };
    // Loudness is heard as roughly the square root of the level.
    let gain = (volume.min(100) as f32 / 100.).powi(2) * 0.9;
    // A little silence at the end: some players cut the last few
    // milliseconds off.
    let tail: &[Note] = &[(0., 0.08)];
    let mut out = Vec::new();
    for &(pitch, seconds) in notes.iter().chain(tail) {
        let n = (seconds * RATE as f32) as usize;
        // 8 ms in and out, so a note doesn't click.
        let ramp = 0.008 * RATE as f32;
        out.extend((0..n).map(|i| {
            if pitch == 0. {
                return 0;
            }
            let phase = std::f32::consts::TAU * pitch * i as f32 / RATE as f32;
            let wave = (phase.sin() + 0.3 * (2. * phase).sin()) / 1.3;
            let edge = (i.min(n - i) as f32 / ramp).min(1.);
            (wave * edge * gain * i16::MAX as f32) as i16
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{samples, wav};
    use crate::alerts::Level;

    #[test]
    fn a_wav_says_how_long_it_is() {
        for level in [Level::Warning, Level::Danger] {
            let w = wav(level, 70);
            let word = |at: usize| u32::from_le_bytes(w[at..at + 4].try_into().unwrap()) as usize;
            assert_eq!((&w[..4], &w[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
            assert_eq!(word(4) + 8, w.len());
            assert_eq!(word(40) + 44, w.len());
            // Over well before a danger sounds again.
            let seconds = word(40) as f64 / 2. / word(24) as f64;
            assert!((0.3..1.5).contains(&seconds), "{seconds}");
        }
    }

    #[test]
    fn the_volume_scales_it_and_nothing_jumps() {
        let peak = |volume| {
            samples(Level::Danger, volume)
                .iter()
                .map(|s| s.unsigned_abs())
                .max()
                .unwrap()
        };
        assert_eq!(peak(0), 0);
        assert!(peak(30) < peak(60) && peak(60) < peak(100));
        assert_eq!(peak(100), peak(500), "no louder than full");
        assert!(peak(100) < 32_000, "no clipping");
        let s = samples(Level::Warning, 100);
        assert_eq!((s[0], *s.last().unwrap()), (0, 0));
    }
}
