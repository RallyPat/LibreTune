//! SLCAN capture: read CAN frames from a Lawicel-compatible USB serial CAN
//! adapter. Separate from the ECU connection; it opens its own port.

use serde::Serialize;
use std::io::{Read, Write};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock,
};
use std::time::{Duration, Instant};

use crate::events::Event;
use crate::{Backend, BackendResult};

/// How many frames [`Backend::slcan_status`] keeps; older ones are dropped.
const MAX_FRAMES: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CanFrame {
    pub timestamp_ms: u64,
    pub id: String,
    pub extended: bool,
    pub remote: bool,
    pub data: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlcanStatus {
    pub running: bool,
    pub port: Option<String>,
    pub frames: Vec<CanFrame>,
}

struct Capture {
    stop: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    port: String,
    frames: Arc<Mutex<Vec<CanFrame>>>,
}

/// One adapter capture per process.
static CAPTURE: OnceLock<Mutex<Option<Capture>>> = OnceLock::new();

fn capture() -> &'static Mutex<Option<Capture>> {
    CAPTURE.get_or_init(|| Mutex::new(None))
}

/// The SLCAN command that sets a CAN bitrate given in kbit/s.
fn bitrate_command(bitrate: &str) -> Option<&'static str> {
    Some(match bitrate {
        "1000" => "S8",
        "800" => "S7",
        "500" => "S6",
        "250" => "S5",
        "125" => "S4",
        "100" => "S3",
        "50" => "S2",
        "20" => "S1",
        "10" => "S0",
        _ => return None,
    })
}

/// Parse one SLCAN line (without its `\r`): `tIIILDD..`, `TIIIIIIIILDD..`,
/// or the remote-frame forms `r`/`R`.
pub fn parse_frame(raw: &[u8], timestamp_ms: u64) -> Option<CanFrame> {
    // SLCAN is plain ASCII. Anything else is line noise, and the byte-offset
    // slicing below would panic on a multi-byte character.
    if !raw.is_ascii() {
        return None;
    }
    let s = std::str::from_utf8(raw).ok()?;
    let (extended, remote, offset) = match s.as_bytes().first()? {
        b't' => (false, false, 1),
        b'T' => (true, false, 1),
        b'r' => (false, true, 1),
        b'R' => (true, true, 1),
        _ => return None,
    };
    if s.len() < offset + 4 {
        return None;
    }
    let id_len = if extended { 8 } else { 3 };
    if s.len() < offset + id_len + 1 {
        return None;
    }
    let id = s[offset..offset + id_len].to_string();
    if !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let dlc = s[offset + id_len..offset + id_len + 1]
        .parse::<usize>()
        .ok()?;
    let data_len = if remote { 0 } else { dlc * 2 };
    if dlc > 8 || s.len() != offset + id_len + 1 + data_len {
        return None;
    }
    let data = s[offset + id_len + 1..].to_ascii_uppercase();
    if !data.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(CanFrame {
        timestamp_ms,
        id,
        extended,
        remote,
        data,
    })
}

/// Read SLCAN lines from `serial` until `stop` is raised or the port fails,
/// keeping and emitting each frame. Closes the CAN channel at the end.
fn read_frames(
    mut serial: impl Read + Write,
    stop: &AtomicBool,
    frames: &Mutex<Vec<CanFrame>>,
    emit: impl Fn(CanFrame),
) {
    let start = Instant::now();
    let mut buf = [0u8; 256];
    let mut line = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        match serial.read(&mut buf) {
            Ok(n) => {
                for &b in &buf[..n] {
                    if b == b'\r' {
                        if let Some(frame) = parse_frame(&line, start.elapsed().as_millis() as u64)
                        {
                            if let Ok(mut f) = frames.lock() {
                                f.push(frame.clone());
                                if f.len() > MAX_FRAMES {
                                    f.remove(0);
                                }
                            }
                            emit(frame);
                        }
                        line.clear();
                    } else if line.len() < 80 {
                        line.push(b);
                    }
                }
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => break,
        }
    }
    let _ = serial.write_all(b"C\r");
}

impl Backend {
    /// Open the SLCAN adapter on `port`, set the CAN bitrate (kbit/s), open
    /// the CAN channel and stream frames as [`Event::SlcanFrame`].
    pub fn slcan_start(&self, port: String, baud_rate: u32, bitrate: String) -> BackendResult<()> {
        if baud_rate == 0 {
            return Err("Serial baud rate must be greater than zero".into());
        }
        let speed = bitrate_command(&bitrate).ok_or("Unsupported SLCAN bitrate")?;
        let mut slot = capture().lock().map_err(|_| "SLCAN state unavailable")?;
        if slot
            .as_ref()
            .is_some_and(|capture| capture.running.load(Ordering::Relaxed))
        {
            return Err("SLCAN capture is already running".into());
        }
        *slot = None;
        let mut serial = serialport::new(&port, baud_rate)
            .timeout(Duration::from_millis(100))
            .open()
            .map_err(|e| e.to_string())?;
        serial
            .write_all(format!("{speed}\rO\r").as_bytes())
            .map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let running = Arc::new(AtomicBool::new(true));
        let frames = Arc::new(Mutex::new(Vec::new()));
        let (thread_stop, thread_running, thread_frames) =
            (stop.clone(), running.clone(), frames.clone());
        let host = Arc::clone(&self.host);
        std::thread::spawn(move || {
            read_frames(serial, &thread_stop, &thread_frames, |frame| {
                host.emit(Event::SlcanFrame(frame))
            });
            thread_running.store(false, Ordering::Relaxed);
        });
        *slot = Some(Capture {
            stop,
            running,
            port,
            frames,
        });
        Ok(())
    }

    /// Stop the capture, if one runs. Its frames are dropped.
    pub fn slcan_stop(&self) -> BackendResult<()> {
        if let Some(c) = capture()
            .lock()
            .map_err(|_| "SLCAN state unavailable")?
            .take()
        {
            c.stop.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Whether a capture runs, on which port, and the frames kept so far.
    pub fn slcan_status(&self) -> BackendResult<SlcanStatus> {
        let g = capture().lock().map_err(|_| "SLCAN state unavailable")?;
        Ok(match g.as_ref() {
            Some(c) => SlcanStatus {
                running: c.running.load(Ordering::Relaxed),
                port: Some(c.port.clone()),
                frames: c
                    .frames
                    .lock()
                    .map_err(|_| "SLCAN frames unavailable")?
                    .clone(),
            },
            None => SlcanStatus {
                running: false,
                port: None,
                frames: vec![],
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A serial port that yields `input`, then times out like an idle port
    /// and asks the reader to stop. Records what was written to it.
    struct FakePort<'a> {
        input: Cursor<Vec<u8>>,
        written: Vec<u8>,
        stop: &'a AtomicBool,
    }

    impl Read for FakePort<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.input.read(buf)? {
                0 => {
                    self.stop.store(true, Ordering::Relaxed);
                    Err(std::io::ErrorKind::TimedOut.into())
                }
                n => Ok(n),
            }
        }
    }

    impl Write for FakePort<'_> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.written.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn standard_extended_and_remote_frames_parse() {
        let f = parse_frame(b"t1A02beef", 7).unwrap();
        assert_eq!(
            f,
            CanFrame {
                timestamp_ms: 7,
                id: "1A0".into(),
                extended: false,
                remote: false,
                data: "BEEF".into(),
            }
        );
        let f = parse_frame(b"T18DAF1100", 0).unwrap();
        assert!(f.extended && !f.remote);
        assert_eq!((f.id.as_str(), f.data.as_str()), ("18DAF110", ""));
        let f = parse_frame(b"r7DF8", 0).unwrap();
        assert!(f.remote && !f.extended);
        assert_eq!((f.id.as_str(), f.data.as_str()), ("7DF", ""));
    }

    #[test]
    fn malformed_lines_are_skipped() {
        for line in [
            &b""[..],
            b"z1230",
            b"t12",
            b"tXYZ0",
            b"t1239",
            b"t1232ab",
            b"t1231zz",
            b"\xff\xfe",
        ] {
            assert_eq!(parse_frame(line, 0), None, "{line:?}");
        }
    }

    /// Line noise can form valid UTF-8 with multi-byte characters. Slicing
    /// such a line by byte offsets panicked, which killed the reader thread
    /// before it could clear its running flag: the capture then reported
    /// "already running" forever and could not be restarted.
    #[test]
    fn a_line_with_non_ascii_characters_is_skipped_not_a_panic() {
        for line in ["t1é2", "té000", "t12é", "T1234567é", "t1231é"] {
            assert_eq!(parse_frame(line.as_bytes(), 0), None, "{line:?}");
        }
    }

    #[test]
    fn the_reader_keeps_and_emits_frames_and_closes_the_channel() {
        let frames = Mutex::new(Vec::new());
        let emitted = Mutex::new(Vec::new());
        let stop = AtomicBool::new(false);
        let mut port = FakePort {
            input: Cursor::new(b"t1231aa\rgarbage\rt4560\r".to_vec()),
            written: Vec::new(),
            stop: &stop,
        };

        read_frames(&mut port, &stop, &frames, |f| {
            emitted.lock().unwrap().push(f)
        });

        let kept: Vec<String> = frames
            .lock()
            .unwrap()
            .iter()
            .map(|f| f.id.clone())
            .collect();
        assert_eq!(kept, ["123", "456"]);
        assert_eq!(*emitted.lock().unwrap(), *frames.lock().unwrap());
        assert_eq!(port.written, b"C\r", "the CAN channel is closed at the end");
    }

    #[test]
    fn bitrates_map_to_slcan_speed_commands() {
        assert_eq!(bitrate_command("500"), Some("S6"));
        assert_eq!(bitrate_command("1000"), Some("S8"));
        assert_eq!(bitrate_command("10"), Some("S0"));
        assert_eq!(bitrate_command("33"), None);
    }

    #[test]
    fn bad_settings_are_refused_before_any_port_is_opened() {
        let session = Backend::for_test();
        let err = session
            .slcan_start("/dev/does-not-exist".into(), 0, "500".into())
            .unwrap_err();
        assert!(err.to_string().contains("baud rate"), "{err}");
        let err = session
            .slcan_start("/dev/does-not-exist".into(), 115_200, "33".into())
            .unwrap_err();
        assert!(
            err.to_string().contains("Unsupported SLCAN bitrate"),
            "{err}"
        );
        assert!(!session.slcan_status().unwrap().running);
    }
}
