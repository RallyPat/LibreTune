//! Discord's local RPC over IPC: the wire format, where the pipe lives,
//! and a blocking client that speaks it.
//!
//! Rich Presence is not an internet API. The Discord desktop client runs a
//! small server on a local named pipe (Windows) or Unix socket (Linux and
//! macOS), and the application hands it a `SET_ACTIVITY` frame. Nothing here
//! needs a bot, a token, or an account link, and nothing leaves the machine
//! through Discord's API from our side.
//!
//! The framing is fixed: every message is a little-endian `u32` opcode, a
//! little-endian `u32` byte length, then that many bytes of JSON. The
//! handshake is opcode 0 with `{"v":1,"client_id":"…"}`; the client answers
//! with a `READY` frame, and everything after that is opcode 1.
//!
//! Reference: <https://docs.discord.com/developers/topics/rpc>

use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
// Only the Unix socket path needs a duration (its read timeout); the
// Windows named-pipe client has none that `std` can set.
#[cfg(unix)]
use std::time::Duration;

use serde_json::{json, Value};

/// Opcodes of the IPC protocol (the first word of every frame).
pub const OP_HANDSHAKE: u32 = 0;
pub const OP_FRAME: u32 = 1;
pub const OP_CLOSE: u32 = 2;
pub const OP_PING: u32 = 3;
pub const OP_PONG: u32 = 4;

/// RPC version the handshake asks for. Discord has only ever had `1`.
const RPC_VERSION: u32 = 1;

/// How many numbered pipes to try. The docs describe the endpoint as
/// `discord-ipc-{n}` without a bound; every client in the wild probes
/// `0..9`.
const MAX_PIPE_INDEX: u32 = 9;

/// Largest frame the client will read back. Discord's own frames are small
/// (the `READY` payload is a few hundred bytes); a length far beyond this is
/// a desynchronised stream, not a message.
const MAX_INBOUND_FRAME_BYTES: usize = 64 * 1024;

/// A frame: an opcode and its JSON body.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub opcode: u32,
    pub body: Value,
}

impl Frame {
    /// A handshake body for `client_id`.
    pub fn handshake(client_id: &str) -> Self {
        Frame {
            opcode: OP_HANDSHAKE,
            body: json!({ "v": RPC_VERSION, "client_id": client_id }),
        }
    }

    /// Serialize the frame as the bytes that go on the wire.
    pub fn encode(&self) -> Result<Vec<u8>, serde_json::Error> {
        let body = serde_json::to_vec(&self.body)?;
        let mut out = Vec::with_capacity(8 + body.len());
        out.extend_from_slice(&self.opcode.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        Ok(out)
    }
}

/// A frame that failed its header or body. The message is fit for the log,
/// never for the user.
#[derive(Debug)]
pub struct FrameError {
    pub message: String,
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FrameError {}

impl From<io::Error> for FrameError {
    fn from(e: io::Error) -> Self {
        FrameError {
            message: e.to_string(),
        }
    }
}

impl From<serde_json::Error> for FrameError {
    fn from(e: serde_json::Error) -> Self {
        FrameError {
            message: e.to_string(),
        }
    }
}

/// Read one frame from `reader`. Returns `None` on a clean end of stream
/// (Discord closed the pipe) and an error for a truncated or oversized frame.
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Option<Frame>, FrameError> {
    let mut header = [0u8; 8];
    match reader.read_exact(&mut header) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if len > MAX_INBOUND_FRAME_BYTES {
        return Err(FrameError {
            message: format!("frame of {len} bytes exceeds the {MAX_INBOUND_FRAME_BYTES} byte cap"),
        });
    }
    let mut body = vec![0u8; len];
    // A header followed by nothing is a truncated frame, not a clean close:
    // the stream was cut mid-message.
    reader.read_exact(&mut body).map_err(|e| FrameError {
        message: if e.kind() == io::ErrorKind::UnexpectedEof {
            format!("frame body truncated: wanted {len} bytes")
        } else {
            e.to_string()
        },
    })?;
    let parsed = serde_json::from_slice(&body)?;
    Ok(Some(Frame {
        opcode,
        body: parsed,
    }))
}

/// The Unix socket candidates, in the order Discord's own client resolves
/// them: `XDG_RUNTIME_DIR`, then `TMPDIR`, `TMP`, `TEMP`, then `/tmp`. We
/// have to try the same directories in the same order, because we cannot
/// know which one the running client picked. Ten pipe numbers per directory.
#[cfg_attr(windows, allow(dead_code))]
fn socket_candidates(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Some(dir) = env(var) {
            if !dir.is_empty() {
                dirs.push(PathBuf::from(dir));
            }
        }
    }
    dirs.push(PathBuf::from("/tmp"));
    // A variable set twice to the same directory (TMP and TEMP on some
    // unix shells) would otherwise be probed twice.
    dirs.dedup();

    let mut out = Vec::with_capacity(dirs.len() * (MAX_PIPE_INDEX as usize + 1));
    for dir in dirs {
        for n in 0..=MAX_PIPE_INDEX {
            out.push(dir.join(format!("discord-ipc-{n}")));
        }
    }
    out
}

/// Every pipe path to try, in order, as Discord's own clients do.
pub fn pipe_paths() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        (0..=MAX_PIPE_INDEX)
            .map(|n| PathBuf::from(format!(r"\\.\pipe\discord-ipc-{n}")))
            .collect()
    }
    #[cfg(not(windows))]
    {
        socket_candidates(&|var| std::env::var(var).ok())
    }
}

/// The trait a stream needs for [`IpcClient`], boxed so the Windows and
/// Unix clients can share the one [`connect`] signature. `Send` because the
/// client is moved onto a blocking thread for every write.
pub trait ReadAndWrite: Read + Write + Send {}
impl<T: Read + Write + Send> ReadAndWrite for T {}

/// The boxed stream every client is built over.
pub type Stream = Box<dyn ReadAndWrite + Send>;

/// A connected client: the stream, and when the handshake happened.
///
/// The I/O is blocking on purpose. A named pipe is a synchronous object, the
/// caller runs the client on a blocking thread, and the alternative —
/// tokio's `NamedPipeClient` — is Windows-only, which would split this
/// module in two for no gain.
pub struct IpcClient<S> {
    stream: S,
    connected_at_ms: u64,
}

impl<S> fmt::Debug for IpcClient<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The stream is a pipe handle; only the connect time is worth
        // printing.
        f.debug_struct("IpcClient")
            .field("connected_at_ms", &self.connected_at_ms)
            .finish()
    }
}

impl<S: Read + Write> IpcClient<S> {
    /// Perform the handshake over an already-open stream and wait for
    /// `READY`. Returns the `READY` payload so the caller can read the
    /// client information if it wants to.
    pub fn handshake(
        mut stream: S,
        client_id: &str,
        connected_at_ms: u64,
    ) -> Result<(Self, Value), FrameError> {
        stream.write_all(&Frame::handshake(client_id).encode()?)?;
        stream.flush()?;

        // Discord replies with READY, or an ERROR frame naming a bad
        // client id. Either way the first frame back decides.
        loop {
            match read_frame(&mut stream)? {
                Some(frame) if frame.opcode == OP_FRAME => {
                    let cmd = frame.body.get("cmd").and_then(Value::as_str).unwrap_or("");
                    let evt = frame.body.get("evt").and_then(Value::as_str).unwrap_or("");
                    if cmd == "DISPATCH" && evt == "READY" {
                        let data = frame.body.get("data").cloned().unwrap_or(Value::Null);
                        return Ok((
                            Self {
                                stream,
                                connected_at_ms,
                            },
                            data,
                        ));
                    }
                    if evt == "ERROR" || cmd == "ERROR" {
                        return Err(FrameError {
                            message: format!("Discord refused the handshake: {}", frame.body),
                        });
                    }
                    // Some other event before READY; keep reading.
                }
                Some(_) => continue,
                None => {
                    return Err(FrameError {
                        message: "Discord closed the pipe during the handshake".into(),
                    })
                }
            }
        }
    }

    /// Send `SET_ACTIVITY` for this process. `activity` is the activity
    /// object; `pid` and the command envelope are filled in here.
    pub fn set_activity(&mut self, pid: u32, activity: &Value) -> Result<(), FrameError> {
        self.write_frame(&Frame {
            opcode: OP_FRAME,
            body: json!({
                "cmd": "SET_ACTIVITY",
                "nonce": uuid::Uuid::new_v4().to_string(),
                "args": { "pid": pid, "activity": activity },
            }),
        })
    }

    /// Send `SET_ACTIVITY`, then read whatever Discord answered, and report
    /// the ERROR frames. One blocking call so the caller moves the client
    /// onto a blocking thread once per update, not twice.
    ///
    /// The drain is bounded by the read timeout set on the stream when it
    /// was opened ([`open_stream`]), so a silent Discord costs one timeout
    /// and not a parked thread.
    pub fn set_activity_and_drain(
        &mut self,
        pid: u32,
        activity: &Value,
    ) -> Result<Vec<String>, FrameError> {
        self.set_activity(pid, activity)?;
        Ok(self.drain())
    }

    /// Clear the activity, so a clean shutdown does not leave a stale
    /// status on the profile until Discord times it out.
    pub fn clear_activity(&mut self, pid: u32) -> Result<(), FrameError> {
        self.set_activity(pid, &Value::Null)
    }

    /// Ask whether the peer is still there. Discord answers PONG.
    pub fn ping(&mut self) -> Result<(), FrameError> {
        self.write_frame(&Frame {
            opcode: OP_PING,
            body: json!({}),
        })
    }

    /// Epoch milliseconds at the time of the handshake, for the activity's
    /// elapsed timer.
    pub fn connected_at_ms(&self) -> u64 {
        self.connected_at_ms
    }

    /// Tell Discord we are going away, politely.
    pub fn close(&mut self) -> Result<(), FrameError> {
        self.write_frame(&Frame {
            opcode: OP_CLOSE,
            body: json!({}),
        })
    }

    /// Read the reply to the frame just sent, and any ERROR frames behind
    /// it. Discord answers `SET_ACTIVITY` with the echoed activity and
    /// occasionally an ERROR; none need acting on, but a reply must be read
    /// so the pipe never fills.
    ///
    /// Stops at the first reply, at a clean close, or — where the platform
    /// has a read timeout — when no more bytes arrive. Returns the ERROR
    /// frames so the caller can log them.
    pub fn drain(&mut self) -> Vec<String> {
        let mut errors = Vec::new();
        let mut got_reply = false;
        while !got_reply {
            match read_frame(&mut self.stream) {
                Ok(Some(frame)) => {
                    got_reply = true;
                    let evt = frame.body.get("evt").and_then(Value::as_str).unwrap_or("");
                    if evt == "ERROR" {
                        errors.push(frame.body.to_string());
                    }
                }
                Ok(None) => break,
                // A read timeout on Unix, or any other read fault: nothing
                // more is coming for this frame.
                Err(_) => break,
            }
        }
        errors
    }

    fn write_frame(&mut self, frame: &Frame) -> Result<(), FrameError> {
        let bytes = frame.encode()?;
        self.stream.write_all(&bytes)?;
        self.stream.flush()?;
        Ok(())
    }
}

/// Open the first Discord pipe that answers and shake hands on it. `Err`
/// carries the reason the last candidate gave, so a log line says something
/// useful even when every pipe is missing.
pub fn connect(client_id: &str, connected_at_ms: u64) -> Result<IpcClient<Stream>, FrameError> {
    let paths = pipe_paths();
    let mut last: Option<FrameError> = None;
    for path in &paths {
        match open_stream(path) {
            Ok(stream) => {
                // A pipe that exists but refuses the handshake is Discord's
                // answer, not a missing client: stop here.
                return IpcClient::handshake(stream, client_id, connected_at_ms)
                    .map(|(client, _)| client);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| FrameError {
        message: "Discord is not running (no IPC pipe answered)".into(),
    }))
}

#[cfg(windows)]
fn open_stream(path: &Path) -> Result<Stream, FrameError> {
    // The docs write the path `\\?\pipe\...`; the Win32 `\\.\pipe\...` form
    // is what every client opens, and `OpenOptions::open` accepts it.
    //
    // No read timeout: a named pipe has none that `std` can set, and the
    // client only ever reads a reply to a frame it just sent (see
    // [`IpcClient::set_activity_and_drain`]), so a read parks only until
    // Discord answers. A Discord that hangs mid-reply parks one blocking
    // thread, never the async task that owns it.
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map(|file| Box::new(file) as Stream)
        .map_err(|e| FrameError {
            message: format!("{}: {e}", path.display()),
        })
}

/// How long a drain waits for a reply before giving up on it, where the
/// platform has a read timeout (Unix). Discord answers `SET_ACTIVITY`
/// within a few milliseconds.
#[cfg(unix)]
const READ_TIMEOUT: Duration = Duration::from_millis(250);

#[cfg(unix)]
fn open_stream(path: &Path) -> Result<Stream, FrameError> {
    use std::os::unix::net::UnixStream;
    let stream = UnixStream::connect(path).map_err(|e| FrameError {
        message: format!("{}: {e}", path.display()),
    })?;
    stream
        .set_read_timeout(Some(READ_TIMEOUT))
        .map_err(|e| FrameError {
            message: format!(
                "{}: could not set the socket read timeout: {e}",
                path.display()
            ),
        })?;
    Ok(Box::new(stream))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A stream over an in-memory buffer, for the framing tests.
    pub(crate) struct Duplex {
        pub incoming: io::Cursor<Vec<u8>>,
        pub outgoing: Vec<u8>,
    }

    impl Read for Duplex {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.incoming.read(buf)
        }
    }

    impl Write for Duplex {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.outgoing.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Encode a frame the way Discord would, for feeding a `Duplex`.
    pub(crate) fn wire(opcode: u32, body: &Value) -> Vec<u8> {
        Frame {
            opcode,
            body: body.clone(),
        }
        .encode()
        .unwrap()
    }

    /// A client whose handshake has already been answered, and the `READY`
    /// payload it received.
    pub(crate) fn ready_client(incoming: Vec<u8>) -> (IpcClient<Duplex>, Value) {
        let mut all = wire(OP_FRAME, &json!({"cmd": "DISPATCH", "evt": "READY"}));
        all.extend_from_slice(&incoming);
        let (client, ready) = IpcClient::handshake(
            Duplex {
                incoming: io::Cursor::new(all),
                outgoing: Vec::new(),
            },
            "42",
            1_000,
        )
        .unwrap();
        (client, ready)
    }

    /// The first frame the client sent after its handshake.
    pub(crate) fn first_sent(client: &IpcClient<Duplex>) -> Frame {
        let mut cursor = io::Cursor::new(client.stream.outgoing.clone());
        let handshake = read_frame(&mut cursor).unwrap().unwrap();
        assert_eq!(handshake.opcode, OP_HANDSHAKE, "handshake goes first");
        read_frame(&mut cursor).unwrap().unwrap()
    }

    #[test]
    fn frame_encodes_header_and_body() {
        let bytes = Frame::handshake("12345").encode().unwrap();
        assert_eq!(&bytes[0..4], &OP_HANDSHAKE.to_le_bytes());
        let len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        assert_eq!(len, bytes.len() - 8);
        let body: Value = serde_json::from_slice(&bytes[8..]).unwrap();
        assert_eq!(body, json!({"v": 1, "client_id": "12345"}));
    }

    #[test]
    fn read_frame_round_trips() {
        let bytes = wire(
            OP_FRAME,
            &json!({"cmd": "DISPATCH", "evt": "READY", "data": {"v": 1}}),
        );
        let mut cursor = io::Cursor::new(bytes);
        let frame = read_frame(&mut cursor).unwrap().unwrap();
        assert_eq!(frame.opcode, OP_FRAME);
        assert_eq!(frame.body["evt"], "READY");
        assert!(read_frame(&mut cursor).unwrap().is_none(), "clean EOF");
    }

    #[test]
    fn read_frame_rejects_an_oversized_length() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&OP_FRAME.to_le_bytes());
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(read_frame(&mut io::Cursor::new(bytes)).is_err());
    }

    #[test]
    fn read_frame_rejects_a_truncated_body() {
        let full = wire(OP_FRAME, &json!({"a": 1}));
        assert!(read_frame(&mut io::Cursor::new(&full[..full.len() - 2])).is_err());
    }

    #[test]
    fn handshake_sends_then_waits_for_ready() {
        let ready = wire(
            OP_FRAME,
            &json!({"cmd": "DISPATCH", "evt": "READY", "data": {"user": {"username": "x"}}}),
        );
        let stream = Duplex {
            incoming: io::Cursor::new(ready),
            outgoing: Vec::new(),
        };
        let (client, ready_data) = IpcClient::handshake(stream, "42", 1_000).unwrap();
        // The READY payload's `data` is what the caller gets.
        assert_eq!(ready_data["user"]["username"], "x");
        assert_eq!(client.connected_at_ms(), 1_000);
        let mut cursor = io::Cursor::new(client.stream.outgoing.clone());
        let sent = read_frame(&mut cursor).unwrap().unwrap();
        assert_eq!(sent.opcode, OP_HANDSHAKE);
        assert_eq!(sent.body["client_id"], "42");
        assert_eq!(sent.body["v"], 1);
    }

    #[test]
    fn handshake_surfaces_a_refusal() {
        let refusal = wire(
            OP_FRAME,
            &json!({"cmd": "AUTHORIZE", "evt": "ERROR", "data": {"code": 4000}}),
        );
        let err = IpcClient::handshake(
            Duplex {
                incoming: io::Cursor::new(refusal),
                outgoing: Vec::new(),
            },
            "bad",
            0,
        )
        .unwrap_err();
        assert!(err.to_string().contains("refused"), "{err}");
    }

    #[test]
    fn handshake_fails_on_a_closed_pipe() {
        let err = IpcClient::handshake(
            Duplex {
                incoming: io::Cursor::new(Vec::new()),
                outgoing: Vec::new(),
            },
            "42",
            0,
        )
        .unwrap_err();
        assert!(err.to_string().contains("closed"), "{err}");
    }

    #[test]
    fn set_activity_wraps_pid_and_command() {
        let (mut client, _) = ready_client(Vec::new());
        client
            .set_activity(777, &json!({"type": 0, "details": "Tuning"}))
            .unwrap();
        let sent = first_sent(&client);
        assert_eq!(sent.opcode, OP_FRAME);
        assert_eq!(sent.body["cmd"], "SET_ACTIVITY");
        assert_eq!(sent.body["args"]["pid"], 777);
        assert_eq!(sent.body["args"]["activity"]["details"], "Tuning");
        assert!(sent.body["nonce"].is_string());
    }

    #[test]
    fn clear_activity_sends_null() {
        let (mut client, _) = ready_client(Vec::new());
        client.clear_activity(1).unwrap();
        let sent = first_sent(&client);
        assert_eq!(sent.body["cmd"], "SET_ACTIVITY");
        assert!(sent.body["args"]["activity"].is_null());
    }

    #[test]
    fn drain_collects_the_error_that_answers_a_command() {
        // Discord answers each SET_ACTIVITY with one frame. When that
        // answer is an ERROR, drain surfaces it.
        let reply = wire(
            OP_FRAME,
            &json!({"cmd": "SET_ACTIVITY", "evt": "ERROR", "data": {"code": 4006}}),
        );
        let (mut client, _) = ready_client(reply);
        let errors = client.drain();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("4006"));
    }

    #[test]
    fn drain_stops_after_one_reply() {
        // A second frame behind the reply belongs to the next command and
        // must be left in the pipe for it.
        let frames = [
            wire(OP_FRAME, &json!({"cmd": "SET_ACTIVITY", "nonce": "a"})),
            wire(OP_FRAME, &json!({"cmd": "SET_ACTIVITY", "evt": "ERROR"})),
        ]
        .concat();
        let (mut client, _) = ready_client(frames);
        assert!(
            client.drain().is_empty(),
            "the ERROR is not this command's reply"
        );
    }

    #[test]
    fn drain_tolerates_no_reply_at_all() {
        let (mut client, _) = ready_client(Vec::new());
        assert!(client.drain().is_empty());
    }

    #[test]
    fn socket_candidates_follow_discords_directory_order() {
        let env = |var: &str| match var {
            "XDG_RUNTIME_DIR" => Some("/run/user/1000".into()),
            "TMPDIR" => Some("/tmp-alt".into()),
            _ => None,
        };
        let paths = socket_candidates(&env);
        let dirs: Vec<String> = paths
            .iter()
            .map(|p| p.parent().unwrap().display().to_string())
            .collect();
        assert_eq!(dirs[0], "/run/user/1000", "XDG_RUNTIME_DIR comes first");
        assert_eq!(dirs[10], "/tmp-alt", "then TMPDIR");
        assert_eq!(dirs[20], "/tmp", "then the /tmp fallback");
        assert_eq!(paths.len(), 30, "three directories, ten pipe numbers each");
        assert_eq!(paths[0].file_name().unwrap(), "discord-ipc-0");
        assert_eq!(paths[9].file_name().unwrap(), "discord-ipc-9");
    }

    #[test]
    fn socket_candidates_dedup_a_directory_named_twice() {
        let env = |var: &str| match var {
            "TMPDIR" => Some("/tmp".into()),
            _ => None,
        };
        let paths = socket_candidates(&env);
        assert_eq!(
            paths.len(),
            10,
            "TMPDIR=/tmp and the /tmp fallback are one directory"
        );
    }

    #[test]
    fn socket_candidates_skip_empty_variables_and_dedup() {
        let env = |var: &str| match var {
            "TMP" => Some(String::new()),
            "TEMP" => Some("/tmp".into()),
            _ => None,
        };
        let paths = socket_candidates(&env);
        assert!(paths
            .iter()
            .all(|p| p.parent().unwrap() == Path::new("/tmp")));
        assert_eq!(paths.len(), 10, "one directory, ten pipe numbers");
    }

    #[cfg(windows)]
    #[test]
    fn pipe_paths_on_windows_are_the_named_pipes() {
        let paths = pipe_paths();
        assert_eq!(paths.len(), 10);
        assert_eq!(paths[0].display().to_string(), r"\\.\pipe\discord-ipc-0");
    }

    #[test]
    fn connect_without_discord_reports_it_plainly() {
        // No test can rely on a Discord client being installed, and none
        // should try: a placeholder id against a real client would show up
        // on the developer's profile. This only pins the error's shape.
        // (If Discord happens to be running, the handshake is still refused
        // for the placeholder id, so the result is an Err either way.)
        let err = connect("0", 0).unwrap_err();
        assert!(!err.to_string().is_empty());
    }
}
