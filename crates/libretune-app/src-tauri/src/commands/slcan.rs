//! SLCAN capture for USB serial CAN adapters.
use serde::Serialize;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock,
};
use std::time::Instant;

#[derive(Clone, Serialize)]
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
static CAPTURE: OnceLock<Mutex<Option<Capture>>> = OnceLock::new();
fn capture() -> &'static Mutex<Option<Capture>> {
    CAPTURE.get_or_init(|| Mutex::new(None))
}

/// Open a Lawicel compatible SLCAN adapter, set bitrate, enter CAN mode and stream frames.
#[tauri::command]
pub fn slcan_start(
    app: tauri::AppHandle,
    port: String,
    baud_rate: u32,
    bitrate: String,
) -> Result<(), String> {
    if baud_rate == 0 {
        return Err("Serial baud rate must be greater than zero".into());
    }
    let mut slot = capture().lock().map_err(|_| "SLCAN state unavailable")?;
    if slot
        .as_ref()
        .is_some_and(|capture| capture.running.load(Ordering::Relaxed))
    {
        return Err("SLCAN capture is already running".into());
    }
    *slot = None;
    let mut serial = serialport::new(&port, baud_rate)
        .timeout(std::time::Duration::from_millis(100))
        .open()
        .map_err(|e| e.to_string())?;
    let speed = match bitrate.as_str() {
        "1000" => "S8",
        "800" => "S7",
        "500" => "S6",
        "250" => "S5",
        "125" => "S4",
        "100" => "S3",
        "50" => "S2",
        "20" => "S1",
        "10" => "S0",
        _ => return Err("Unsupported SLCAN bitrate".into()),
    };
    use std::io::{Read, Write};
    serial
        .write_all(format!("{speed}\rO\r").as_bytes())
        .map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let running = Arc::new(AtomicBool::new(true));
    let thread_stop = stop.clone();
    let thread_running = running.clone();
    let frames = Arc::new(Mutex::new(Vec::new()));
    let thread_frames = frames.clone();
    std::thread::spawn(move || {
        let start = Instant::now();
        let mut buf = [0u8; 256];
        let mut line = Vec::new();
        while !thread_stop.load(Ordering::Relaxed) {
            match serial.read(&mut buf) {
                Ok(n) => {
                    for &b in &buf[..n] {
                        if b == b'\r' {
                            if let Some(frame) =
                                parse_frame(&line, start.elapsed().as_millis() as u64)
                            {
                                if let Ok(mut f) = thread_frames.lock() {
                                    f.push(frame.clone());
                                    if f.len() > 10000 {
                                        f.remove(0);
                                    }
                                }
                                let _ = tauri::Emitter::emit(&app, "slcan:frame", frame);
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
fn parse_frame(raw: &[u8], timestamp_ms: u64) -> Option<CanFrame> {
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

#[tauri::command]
pub fn slcan_stop() -> Result<(), String> {
    if let Some(c) = capture()
        .lock()
        .map_err(|_| "SLCAN state unavailable")?
        .take()
    {
        c.stop.store(true, Ordering::Relaxed);
    }
    Ok(())
}
#[tauri::command]
pub fn slcan_status() -> Result<SlcanStatus, String> {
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
