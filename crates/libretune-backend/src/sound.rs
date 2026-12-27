//! Plays a short sound with what the system has, so LibreTune needs no audio
//! library: `afplay` on macOS, the sound server's or ALSA's player on Linux,
//! and `PlaySound` on Windows. A computer without any of them only gets an
//! error to show.

use libretune_core::alert_tones;
use libretune_core::alerts::Level;

/// Play an alert's sound and wait until it's over (under a second). Call it
/// off the UI thread, and never from a test.
pub fn play(level: Level, volume: u32) -> Result<(), String> {
    play_wav(&alert_tones::wav(level, volume))
}

#[cfg(target_os = "windows")]
fn play_wav(wav: &[u8]) -> Result<(), String> {
    use std::ffi::c_void;
    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(sound: *const c_void, module: *mut c_void, flags: u32) -> i32;
    }
    const SND_NODEFAULT: u32 = 0x0002;
    const SND_MEMORY: u32 = 0x0004;
    // SAFETY: with SND_MEMORY the first argument is a WAV file in memory,
    // and without SND_ASYNC the call returns only when it is done with it.
    let played = unsafe {
        PlaySoundW(
            wav.as_ptr().cast(),
            std::ptr::null_mut(),
            SND_MEMORY | SND_NODEFAULT,
        )
    };
    match played {
        0 => Err("Windows couldn't play the sound. Is there a sound device?".into()),
        _ => Ok(()),
    }
}

/// The players to try, in order, each with the arguments before the file.
#[cfg(target_os = "macos")]
const PLAYERS: &[(&str, &[&str])] = &[("/usr/bin/afplay", &[])];
#[cfg(all(unix, not(target_os = "macos")))]
const PLAYERS: &[(&str, &[&str])] = &[("pw-play", &[]), ("paplay", &[]), ("aplay", &["-q"])];

#[cfg(unix)]
fn play_wav(wav: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut file = tempfile::Builder::new()
        .prefix("libretune-alert-")
        .suffix(".wav")
        .tempfile()
        .map_err(|e| format!("Couldn't write the sound: {e}"))?;
    file.write_all(wav)
        .and_then(|()| file.flush())
        .map_err(|e| format!("Couldn't write the sound: {e}"))?;
    let mut failed = None;
    for (player, args) in PLAYERS {
        let run = Command::new(player)
            .args(*args)
            .arg(file.path())
            // The AppImage's own libraries are not for the system's programs.
            .env_remove("LD_LIBRARY_PATH")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        match run {
            Ok(status) if status.success() => return Ok(()),
            Ok(_) => {
                failed = Some(format!(
                    "{player} couldn't play the sound. Is there a sound device?"
                ))
            }
            Err(_) => {}
        }
    }
    Err(failed.unwrap_or_else(|| {
        "No program to play sounds was found. Install pipewire-bin, pulseaudio-utils or alsa-utils."
            .into()
    }))
}
