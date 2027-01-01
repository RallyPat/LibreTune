//! The virtual ECU itself: a [`CommunicationChannel`] that answers the real
//! serial protocol.
//!
//! Wire semantics follow Speeduino's `comms.cpp` / `comms_legacy.cpp`: the
//! `Q`/`S`/`A` handshake, `p`/`M`/`b` page read/write/burn, and the
//! `r`+0x30 realtime window, in both the plain and CRC-enveloped framings.
//! Because it is a real channel, [`crate::protocol::Connection`] talks to it
//! with the same code path it uses for a serial port — the simulator is not
//! a special case anywhere above this module.

use super::engine::{EngineMode, SimEngine};
use super::starting_tune;
use super::ve_model::{self, VeContext};
use crate::ecu::EcuMemory;
use crate::ini::{EcuDefinition, Endianness};
use crate::protocol::{CommandBuilder, CommunicationChannel, EnvelopeOrder, Packet, ResponseCode};
use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Return codes, taken from the decoder that reads them rather than
/// redefined here.
///
/// Speeduino's own `SERIAL_RC_*` numbering and msEnvelope §15.2 disagree in
/// places, and [`ResponseCode`] is what LibreTune actually decodes with. A
/// simulator answering a different number would let a client's error
/// handling look correct while being wrong.
const RC_OK: u8 = ResponseCode::Ok.as_byte();
const RC_BURN_OK: u8 = ResponseCode::OkBurn.as_byte();
const RC_CRC_ERR: u8 = ResponseCode::CrcMismatch.as_byte();
const RC_RANGE_ERR: u8 = ResponseCode::OutOfRange.as_byte();
/// Distinct from [`RC_OK`], which answering an unknown command with `0x00`
/// would be indistinguishable from.
const RC_UNKNOWN_ERR: u8 = ResponseCode::UnrecognizedCommand.as_byte();
/// How long an incomplete frame may sit *without progress* before it is
/// discarded, mirroring Speeduino's `SERIAL_TIMEOUT`. Without it a client
/// that abandons a frame mid-write desynchronises every later command,
/// because the leftover bytes stay glued to the front of the next one.
///
/// Every write that adds bytes restarts the clock, so this is an idle
/// timeout rather than a budget for the whole frame: a large frame arriving
/// in steady chunks is not a stalled one, however long it takes in total.
const FRAME_TIMEOUT: Duration = Duration::from_millis(400);
/// Speeduino's `r` sub-command for "send output channels".
const SUBCMD_OUTPUT_CHANNELS: u8 = 0x30;

/// Page RAM plus its flash image.
///
/// Writes land in RAM; `burn` commits RAM to flash; `reboot` restores RAM
/// from flash. That is what makes "you forgot to burn" reproducible in the
/// simulator instead of only on real hardware.
struct PageMemory {
    ram: EcuMemory,
    flash: EcuMemory,
}

impl PageMemory {
    fn new(def: &EcuDefinition) -> Self {
        Self {
            ram: EcuMemory::from_definition(def),
            flash: EcuMemory::from_definition(def),
        }
    }

    /// A [`PageMemory::new`] carrying a plausible starting tune.
    ///
    /// Blank flash is not a tune: its veTable has degenerate axes and 0 %
    /// cells, which makes the AFR the model reports meaningless and gives
    /// AutoTune nothing it will accept. Fuel and spark are switched on and
    /// the spark map filled too ([`starting_tune`]), so the menus they
    /// gate open and there is a map to look at. Seeding both RAM and flash means a
    /// reboot lands back on the same starting tune, exactly as real
    /// hardware would.
    fn seeded(def: &EcuDefinition) -> Self {
        let mut memory = Self::new(def);
        let ve = ve_model::seed_ve_table(def, &mut memory.ram);
        let outputs = starting_tune::enable_outputs(def, &mut memory.ram);
        let spark = starting_tune::seed_ignition_table(def, &mut memory.ram);
        if ve || outputs || spark {
            for page in 0..memory.ram.page_count() {
                if let Some(data) = memory.ram.get_page(page) {
                    let copy = data.to_vec();
                    memory.flash.load_page(page, copy);
                }
            }
        }
        memory
    }

    fn read(&self, page: u8, offset: u16, count: u16) -> Vec<u8> {
        let mut out = self
            .ram
            .read_bytes(page, offset, count)
            .map(<[u8]>::to_vec)
            .unwrap_or_default();
        // A read past the end of a page zero-pads rather than failing: the
        // firmware answers a fixed-size block whatever the request.
        out.resize(count as usize, 0);
        out
    }

    /// Whether the write landed. A refused write must not be acknowledged as
    /// success, or a client silently believes memory it never changed.
    fn write(&mut self, page: u8, offset: u16, value: &[u8]) -> bool {
        self.ram.write_bytes(page, offset, value)
    }

    fn burn(&mut self, page: u8) {
        if let Some(data) = self.ram.get_page(page) {
            let copy = data.to_vec();
            self.flash.load_page(page, copy);
        }
    }

    /// Write at most `left` of `page`'s changed bytes to flash; returns how
    /// many more it could have written.
    fn burn_some(&mut self, page: u8, mut left: usize) -> usize {
        let Some(ram) = self.ram.get_page(page).map(<[u8]>::to_vec) else {
            return left;
        };
        for (at, byte) in ram.into_iter().enumerate() {
            let at = at as u16;
            if left > 0 && self.flash.read_bytes(page, at, 1) != Some(&[byte]) {
                self.flash.write_bytes(page, at, &[byte]);
                left -= 1;
            }
        }
        left
    }

    fn reboot(&mut self) {
        for page in 0..self.flash.page_count() {
            if let Some(data) = self.flash.get_page(page) {
                let copy = data.to_vec();
                self.ram.load_page(page, copy);
            }
        }
    }
}

/// State shared between the simulator handle and every channel opened on it.
struct Pipe {
    cmd_buf: VecDeque<u8>,
    rsp_buf: VecDeque<u8>,
    /// Simulates an unplugged cable: reads and writes fail while set.
    dropped: bool,
    /// Firmware second counter — byte 0 of the realtime frame.
    secl: u8,
    memory: PageMemory,
    och_block: Vec<u8>,
    /// Whether the first realtime request has been answered, which is what
    /// resets `secl` to a known origin (comms.cpp's `firstCommsRequest`).
    first_och_done: bool,
    engine: Option<SimEngine>,
    /// Retained so each tick can re-resolve the `[VeAnalyze]`-bound veTable
    /// against current page memory.
    definition: Option<EcuDefinition>,
    envelope: EnvelopeOrder,
    /// What `Q` and `S` answer. Taken from the definition so a handshake
    /// against the very INI the simulator was built from succeeds; a
    /// hardcoded signature would only ever match Speeduino.
    signature: String,
    version: String,
    /// The command this ECU answers with its signature. Speeduino asks with
    /// `Q` and uses `S` for the version; the rusEFI family asks with `S`.
    /// Taken from the INI so the simulator matches whichever it was built
    /// from.
    query_cmd: u8,
    /// Whether `%2o`/`%2c`/`%2i` command parameters are little-endian. The
    /// rusEFI family declares `endianness = little` and sends them that way;
    /// Speeduino and MS2/MS3 send them big-endian.
    cmd_le: bool,
    /// Whether realtime requests advance the engine off the wall clock.
    /// Permanently disabled once a caller drives time explicitly, so tests
    /// never race the clock.
    auto_tick: bool,
    last_auto_tick: Option<Instant>,
    /// Wire page identifiers, indexed by logical page.
    ///
    /// An INI's `pageIdentifier` entries are literal byte strings, not
    /// numbers — the bundled demo declares `\x00\x00`, `\x00\x01`,
    /// `\x00\x02`, an MS3 `\$tsCanId\x04` — so the bytes on the wire are
    /// compared with the INI's as they are, whatever its `endianness`.
    page_ids: Vec<Vec<u8>>,
    /// The most bytes one read may ask for (the INI's `blockingFactor`); the
    /// firmwares refuse a longer one.
    read_limit: u16,
    /// Whether pages are read with `r` and written with `w`, as MegaSquirt's
    /// INIs declare it.
    ms_pages: bool,
    /// The table number `r` asks realtime data with: Speeduino's 0x30, or
    /// what the INI's `ochGetCommand` has in its place.
    och_table: u8,
    /// What happens to the coming framed answers, for tests. See
    /// [`EcuSimulator::script_answers`].
    fates: VecDeque<AnswerFate>,
    /// An answer held back by [`AnswerFate::Late`].
    held: Vec<u8>,
    /// Codes the coming burns are refused with. See
    /// [`EcuSimulator::refuse_burns`].
    burn_refusals: VecDeque<u8>,
    /// Pages whose every burn is refused, and the code it is refused with.
    never_burned: HashMap<u8, u8>,
    /// Pages that can't be read. See [`EcuSimulator::set_page_unreadable`].
    unreadable: std::collections::HashSet<u8>,
    /// Every page burned, in order.
    burned: Vec<u8>,
    /// How many bytes one go writes to flash, when that isn't all of them.
    /// See [`EcuSimulator::write_flash_slowly`].
    flash_step: Option<usize>,
    /// Speeduino's flag for a burn it hasn't finished: one for all pages.
    burn_pending: bool,
    /// Which framing this ECU answers, taken from the definition.
    framing: Framing,
    /// Set once a frame has validated, which is what fixes [`Pipe::envelope`]
    /// to the order actually in use.
    ///
    /// Until then the order is a guess, so a frame that fails to validate is
    /// left alone rather than consumed: "complete" is only meaningful once
    /// the length field's byte order is known, and a wrong guess turns the
    /// first seven bytes of a 256-byte frame into a whole one.
    order_latched: bool,
    /// When the current incomplete frame last made progress. Reset by every
    /// write that adds bytes, so [`FRAME_TIMEOUT`] measures silence.
    partial_since: Option<Instant>,
    /// A scripted diagnostic logger, when a test has set one up. See
    /// [`EcuSimulator::script_tooth_logger`].
    logger: Option<ScriptedLogger>,
    /// A scripted text console, when a test has set one up. See
    /// [`EcuSimulator::script_console`].
    console: Option<ScriptedConsole>,
    /// The trigger wheel the rusEFI family's logger commands (`l`) read,
    /// when the definition declares those loggers.
    trigger: Option<super::trigger::SimTrigger>,
    /// When the last of those commands came: what a read covers.
    last_logger_cmd: Option<Instant>,
    /// Sensor calibration tables uploaded with `t`, by table id (0 coolant,
    /// 1 intake air, 2 O2), as the wire bytes the firmware stores.
    calibration: HashMap<u8, Vec<u8>>,
}

/// What becomes of one framed answer. See [`EcuSimulator::script_answers`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerFate {
    /// It arrives, as it normally does.
    Sent,
    /// It never arrives. The command itself was carried out.
    Lost,
    /// It arrives only once the next command is in, right before that
    /// command's own answer.
    Late,
}

/// The rusEFI family's text console: `E` runs a command, and its output
/// waits, as `msg` entries, for the next `G` read.
#[derive(Debug, Default)]
struct ScriptedConsole {
    /// Each command's output lines, by the command's text.
    replies: HashMap<String, Vec<String>>,
    /// Output waiting for a `G` read.
    pending: String,
    /// The commands run, in order.
    ran: Vec<String>,
}

/// The tooth logger as Speeduino declares it: `H` starts it, `h` stops it,
/// and each `T` read hands back the next buffer.
#[derive(Debug, Default)]
struct ScriptedLogger {
    buffers: VecDeque<Vec<u8>>,
    running: bool,
    reads: usize,
}

impl Pipe {
    fn new(def: Option<&EcuDefinition>) -> Self {
        let engine = def.map(SimEngine::new);
        Self {
            cmd_buf: VecDeque::new(),
            rsp_buf: VecDeque::new(),
            dropped: false,
            secl: 0,
            memory: def
                .map(PageMemory::seeded)
                .unwrap_or_else(|| PageMemory::new(&EcuDefinition::default())),
            och_block: engine
                .as_ref()
                .map(|e| e.och_block().to_vec())
                .unwrap_or_default(),
            first_och_done: false,
            engine,
            definition: def.cloned(),
            // Only a starting hint: [`take_frame`] re-latches this from
            // whichever order actually validates on the wire, because the
            // client itself probes both during the handshake.
            envelope: def
                .map(|d| match d.endianness {
                    Endianness::Little => EnvelopeOrder::LittleEndian,
                    Endianness::Big => EnvelopeOrder::BigEndian,
                })
                .unwrap_or(EnvelopeOrder::BigEndian),
            signature: def
                .map(|d| d.signature.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| EcuSimulator::DEFAULT_SIGNATURE.to_string()),
            cmd_le: def
                .map(|d| d.endianness == Endianness::Little)
                .unwrap_or(false),
            query_cmd: def
                .and_then(|d| d.protocol.query_command.bytes().next())
                .unwrap_or(b'Q'),
            version: def
                .map(|d| d.version_info.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| EcuSimulator::DEFAULT_VERSION.to_string()),
            auto_tick: true,
            last_auto_tick: None,
            page_ids: def
                .map(|d| d.protocol.page_identifiers.clone())
                .unwrap_or_default(),
            read_limit: def
                .map(|d| d.protocol.blocking_factor.min(u32::from(u16::MAX)) as u16)
                .filter(|n| *n > 0)
                .unwrap_or(u16::MAX),
            ms_pages: def.is_some_and(|d| {
                d.protocol
                    .page_read_commands
                    .iter()
                    .any(|c| c.starts_with("r%2i"))
            }),
            och_table: def
                .and_then(|d| d.protocol.och_get_command.as_deref())
                .and_then(|c| CommandBuilder::new(true).build_och_command(c, 0, 0).ok())
                .filter(|c| c.first() == Some(&b'r'))
                .and_then(|c| c.get(2).copied())
                .unwrap_or(SUBCMD_OUTPUT_CHANNELS),
            fates: VecDeque::new(),
            held: Vec::new(),
            burn_refusals: VecDeque::new(),
            never_burned: HashMap::new(),
            unreadable: Default::default(),
            burned: Vec::new(),
            flash_step: None,
            burn_pending: false,
            framing: Framing::of(def),
            order_latched: false,
            partial_since: None,
            logger: None,
            console: None,
            trigger: def
                .filter(|d| {
                    d.diagnostic_loggers
                        .iter()
                        .any(|l| l.data_read_command.starts_with("l\\x"))
                })
                .map(|_| Default::default()),
            last_logger_cmd: None,
            calibration: HashMap::new(),
        }
    }

    /// Logical page for the identifier in a command's second and third byte,
    /// or `None` when the dialect declares identifiers and this is not one
    /// of them.
    fn resolve_page(&self, cmd: &[u8]) -> Option<u8> {
        // An INI that declares no identifiers addresses pages by index.
        if self.page_ids.is_empty() {
            return u8::try_from(param_u16(cmd, 1, self.cmd_le)?).ok();
        }
        let id = cmd.get(1..3)?;
        let number = param_u16(cmd, 1, self.cmd_le)?;
        let index = self.page_ids.iter().position(|known| match known[..] {
            // Written as one byte, it is sent as a number like any other.
            [byte] => u16::from(byte) == number,
            _ => known == id,
        })?;
        u8::try_from(index).ok()
    }

    /// `(page, offset, count)` of a page read or write, or `None` for a page
    /// this ECU doesn't have.
    fn page_offset_count(&self, cmd: &[u8]) -> Option<(u8, u16, u16)> {
        Some((
            self.resolve_page(cmd)?,
            param_u16(cmd, 3, self.cmd_le)?,
            param_u16(cmd, 5, self.cmd_le)?,
        ))
    }

    /// [`Self::page_offset_count`] of a read, `None` when it asks for more
    /// than fits in one answer.
    fn page_read(&self, cmd: &[u8]) -> Option<(u8, u16, u16)> {
        self.page_offset_count(cmd)
            .filter(|(_, _, count)| *count <= self.read_limit)
    }

    /// Drop an incomplete frame that stopped arriving, so the next command
    /// starts from a clean buffer.
    fn expire_partial_frame(&mut self) {
        let stale = self
            .partial_since
            .is_some_and(|since| since.elapsed() >= FRAME_TIMEOUT);
        if stale {
            self.cmd_buf.clear();
            self.partial_since = None;
        }
    }

    fn ve_context(&self) -> Option<VeContext> {
        ve_model::ve_context(self.definition.as_ref()?, &self.memory.ram)
    }

    /// The first realtime request after boot resets `secl`, so a tuner's
    /// stay-alive counter starts from a known origin.
    fn on_och_request(&mut self) {
        if self.first_och_done {
            return;
        }
        self.first_och_done = true;
        self.secl = 0;
        if let Some(engine) = self.engine.as_mut() {
            engine.reset_secl();
            self.och_block.clear();
            self.och_block.extend_from_slice(engine.och_block());
        }
    }

    /// Show in the live data whether a burn is still being written, then do
    /// the main loop's next go at it: Speeduino's `saveAllPages`.
    fn show_and_carry_on_burning(&mut self) {
        let Some(step) = self.flash_step else {
            return;
        };
        let flag = self.definition.as_ref().and_then(|d| {
            let c = d.output_channels.get("burnPending")?;
            Some((usize::from(c.offset), c.bit_position?))
        });
        if let Some((byte, bit)) = flag {
            if let Some(b) = self.och_block.get_mut(byte) {
                *b = *b & !(1 << bit) | u8::from(self.burn_pending) << bit;
            }
        }
        if self.burn_pending {
            let mut left = step;
            for page in 0..self.memory.ram.page_count() {
                left = self.memory.burn_some(page, step);
                if left == 0 {
                    break;
                }
            }
            self.burn_pending = left == 0;
        }
    }

    /// Advance the engine by the wall-clock time since the last request, so
    /// ordinary polling animates the model. Without this the simulator would
    /// replay one stale frame forever, since the engine has no clock of its
    /// own.
    fn auto_tick(&mut self) {
        if !self.auto_tick {
            return;
        }
        let ctx = self.ve_context();
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        engine.set_ve_context(ctx);
        let now = Instant::now();
        let dt = now.duration_since(self.last_auto_tick.unwrap_or(now));
        engine.tick(dt);
        self.och_block.clear();
        self.och_block.extend_from_slice(engine.och_block());
        self.last_auto_tick = Some(now);
    }
}

/// Which framing this ECU speaks.
///
/// Sniffing the wire cannot answer this. A fragment of a frame is
/// indistinguishable from a bare command — `0x41` is both the burst command
/// `A` and the high byte of a big-endian length of `0x4100` — and a length
/// prefix of `01 00` is a complete one-byte frame little-endian while still
/// being the start of a 256-byte one big-endian. The INI already says which
/// dialect it is, so ask it instead of guessing.
///
/// There is deliberately no "decide later" state. A single buffered `0x41`
/// is both the complete command `A` and the length prefix of a 65-byte
/// little-endian frame, and no rule over the bytes alone separates them —
/// so an ECU whose dialect is unknown is a contradiction, not a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Framing {
    /// `messageEnvelopeFormat` names msEnvelope: every request is a frame.
    Enveloped,
    /// No envelope format declared: bare commands only. Also the default for
    /// a simulator built without a definition, which stands in for the
    /// Speeduino its default signature names.
    Plain,
}

impl Framing {
    fn of(def: Option<&EcuDefinition>) -> Self {
        match def {
            Some(def) if def.protocol.uses_modern_protocol() => Framing::Enveloped,
            _ => Framing::Plain,
        }
    }

    fn allows_frames(self) -> bool {
        self == Framing::Enveloped
    }

    fn allows_plain(self) -> bool {
        self == Framing::Plain
    }
}

/// Whether `b` starts a plain-protocol command this ECU understands.
fn is_command_byte(b: u8) -> bool {
    matches!(
        b,
        b'Q' | b'S' | b'A' | b'p' | b'M' | b'b' | b'r' | b'R' | b'C' | b'B' | b'k' | b'O' | b'w'
    )
}

/// Total byte length of the plain-protocol command at the front of `buf`, or
/// `None` when too few bytes have arrived to even tell.
fn plain_command_len(buf: &VecDeque<u8>, cmd_le: bool) -> Option<usize> {
    match *buf.front()? {
        // cmd + %2i + %2o + %2c, and 'r' + canId + subcmd + %2o + %2c.
        b'p' | b'r' | b'R' | b'k' => Some(7),
        // 'O' + %2o + %2c
        b'O' => Some(5),
        // cmd + %2i
        b'b' | b'B' => Some(3),
        // cmd + %2i + %2o + %2c + %v
        b'M' | b'C' | b'w' => {
            if buf.len() < 7 {
                return None;
            }
            let count = if cmd_le {
                u16::from_le_bytes([buf[5], buf[6]])
            } else {
                u16::from_be_bytes([buf[5], buf[6]])
            } as usize;
            Some(7 + count)
        }
        // 'Q' / 'S' / 'A' and anything unrecognized.
        _ => Some(1),
    }
}

/// Decode a two-byte command parameter at `at`, honouring the dialect's
/// command-parameter byte order.
fn param_u16(bytes: &[u8], at: usize, cmd_le: bool) -> Option<u16> {
    let pair = [*bytes.get(at)?, *bytes.get(at + 1)?];
    Some(if cmd_le {
        u16::from_le_bytes(pair)
    } else {
        u16::from_be_bytes(pair)
    })
}

/// `(offset, len)` from an `r` command: `['r', canId, table, offset, len]`.
/// Byte 1 is the CAN id, discarded exactly as the firmware discards it.
fn parse_och_window(bytes: &[u8], table: u8, cmd_le: bool) -> Option<(u16, u16)> {
    if *bytes.get(2)? != table {
        return None;
    }
    Some((param_u16(bytes, 3, cmd_le)?, param_u16(bytes, 5, cmd_le)?))
}

/// `(offset, len)` from an `O%2o%2c` command — the realtime request the
/// rusEFI family's INIs declare via `ochGetCommand`.
fn parse_och_get(bytes: &[u8], cmd_le: bool) -> Option<(u16, u16)> {
    Some((param_u16(bytes, 1, cmd_le)?, param_u16(bytes, 3, cmd_le)?))
}

/// Window `len` bytes at `offset` out of the realtime block, zero-padding
/// past the end. An out-of-range window must never panic the channel.
fn och_window(block: &[u8], offset: u16, len: u16) -> Vec<u8> {
    let len = len as usize;
    let start = (offset as usize).min(block.len());
    let end = start.saturating_add(len).min(block.len());
    let mut out = block[start..end].to_vec();
    out.resize(len, 0);
    out
}

/// Dispatch one command, returning the response payload without any
/// envelope.
///
/// `enveloped` selects the status-byte convention. Under msEnvelope_1.0
/// every response payload is `rc(1) || data`, so the CRC framing prefixes a
/// return code on all of them; the plain framing carries none, and there
/// writes and burns are unacknowledged entirely.
fn respond(cmd: &[u8], pipe: &mut Pipe, enveloped: bool) -> Vec<u8> {
    let ok = |body: Vec<u8>| -> Vec<u8> {
        if enveloped {
            let mut v = vec![RC_OK];
            v.extend(body);
            v
        } else {
            body
        }
    };
    // The plain framing has no status byte at all, so a refusal there is
    // simply silence — the same thing the firmware does.
    let status = |code: u8| -> Vec<u8> {
        if enveloped {
            vec![code]
        } else {
            Vec::new()
        }
    };
    let cmd_byte = cmd.first().copied().unwrap_or(0);
    // The INI's own query command wins: answering `S` with a version string
    // would fail every rusEFI-family handshake, which asks with `S`.
    if cmd_byte == pipe.query_cmd {
        return ok(pipe.signature.as_bytes().to_vec());
    }
    if let Some(logger) = pipe.logger.as_mut() {
        match cmd_byte {
            b'H' => {
                logger.running = true;
                return ok(Vec::new());
            }
            b'h' => {
                logger.running = false;
                return ok(Vec::new());
            }
            b'T' => {
                logger.reads += 1;
                return ok(logger.buffers.pop_front().unwrap_or_default());
            }
            _ => {}
        }
    }
    if let Some(console) = pipe.console.as_mut() {
        match cmd_byte {
            b'E' => {
                let line = String::from_utf8_lossy(&cmd[1..]).trim().to_string();
                let name = line.split_whitespace().next().unwrap_or("").to_string();
                let lines = console
                    .replies
                    .get(&line)
                    .or_else(|| console.replies.get(&name))
                    .cloned()
                    .unwrap_or_else(|| vec![format!("unknown command [{line}]")]);
                for l in lines {
                    console.pending.push_str(&format!("msg`{l}`"));
                }
                console.ran.push(line);
                return ok(Vec::new());
            }
            b'G' => return ok(std::mem::take(&mut console.pending).into_bytes()),
            _ => {}
        }
    }
    if cmd_byte == b'l' && pipe.trigger.is_some() {
        if let Some(&sub) = cmd.get(1) {
            pipe.auto_tick();
            let now = Instant::now();
            let elapsed_us = pipe
                .last_logger_cmd
                .map_or(0.0, |t| now.duration_since(t).as_secs_f64() * 1e6);
            pipe.last_logger_cmd = Some(now);
            let rpm = pipe.engine.as_ref().map_or(0.0, |e| f64::from(e.rpm()));
            if let Some(body) = pipe
                .trigger
                .as_mut()
                .and_then(|t| t.answer(sub, elapsed_us, rpm))
            {
                return ok(body);
            }
        }
    }
    match cmd_byte {
        b'Q' => ok(pipe.signature.as_bytes().to_vec()),
        b'S' => ok(pipe.version.as_bytes().to_vec()),
        // Speeduino's 'A' is a whole-frame realtime request, and it is also
        // the default burst command when an INI declares none. Answering one
        // byte would starve any client that falls back to it.
        b'A' => {
            pipe.on_och_request();
            pipe.auto_tick();
            pipe.show_and_carry_on_burning();
            if pipe.och_block.is_empty() {
                ok(vec![pipe.secl])
            } else {
                ok(pipe.och_block.clone())
            }
        }
        b'p' | b'R' => match pipe.page_read(cmd) {
            Some((page, ..)) if pipe.unreadable.contains(&page) => status(RC_RANGE_ERR),
            Some((page, offset, count)) => ok(pipe.memory.read(page, offset, count)),
            None => status(RC_RANGE_ERR),
        },
        b'r' if pipe.ms_pages && pipe.page_read(cmd).is_some() => {
            let (page, offset, count) = pipe.page_read(cmd).expect("checked above");
            ok(pipe.memory.read(page, offset, count))
        }
        b'M' | b'C' | b'w' if cmd_byte != b'w' || pipe.ms_pages => {
            let wrote = pipe
                .page_offset_count(cmd)
                .and_then(|(page, offset, count)| {
                    // The declared range has to actually be there. Falling
                    // back to an empty slice acknowledged a truncated write
                    // as success while storing nothing, which is exactly the
                    // client bug a simulator exists to catch.
                    let value = cmd.get(7..7 + count as usize)?;
                    Some(pipe.memory.write(page, offset, value))
                })
                .unwrap_or(false);
            if enveloped {
                vec![if wrote { RC_OK } else { RC_RANGE_ERR }]
            } else {
                Vec::new()
            }
        }
        b'b' | b'B' => {
            if let Some(code) = pipe.burn_refusals.pop_front() {
                return status(code);
            }
            let page = pipe.resolve_page(cmd);
            if let Some(code) = page.and_then(|p| pipe.never_burned.get(&p)) {
                return status(*code);
            }
            let burned = page
                .map(|page| {
                    match pipe.flash_step {
                        // As Speeduino's `savePage`: the flag says whether
                        // this page is done, whatever another one left.
                        Some(step) => {
                            pipe.burn_pending = pipe.memory.burn_some(page, step) == 0;
                        }
                        None => pipe.memory.burn(page),
                    }
                    pipe.burned.push(page);
                })
                .is_some();
            if enveloped {
                vec![if burned { RC_BURN_OK } else { RC_RANGE_ERR }]
            } else {
                Vec::new()
            }
        }
        // Speeduino's calibration upload on the CRC protocol: `t`, a canId
        // byte, the table id, a big-endian offset and length, then the
        // bytes, which land in that table at that offset. (The legacy upload
        // streams raw bytes with no framing, which this simulator does not
        // take apart.)
        b't' if enveloped => {
            let stored = store_calibration_chunk(cmd, &mut pipe.calibration).is_some();
            vec![if stored { RC_OK } else { RC_RANGE_ERR }]
        }
        // `k` with only a table id asks for that calibration table's CRC32,
        // which the client compares with what it sent.
        b'k' if cmd.len() == 3 => match pipe.calibration.get(&cmd[2]) {
            Some(table) => {
                let mut hasher = crc32fast::Hasher::new();
                hasher.update(table);
                ok(hasher.finalize().to_be_bytes().to_vec())
            }
            None => status(RC_RANGE_ERR),
        },
        b'k' => match pipe.page_offset_count(cmd) {
            Some((page, offset, count)) => {
                let mut hasher = crc32fast::Hasher::new();
                hasher.update(&pipe.memory.read(page, offset, count));
                ok(hasher.finalize().to_be_bytes().to_vec())
            }
            None => status(RC_RANGE_ERR),
        },
        // Test buttons and the like: Speeduino's `E` and the rusEFI family's
        // `Z`, each with what to do in the bytes after it.
        b'E' | b'Z' if enveloped => ok(Vec::new()),
        b'O' => match parse_och_get(cmd, pipe.cmd_le) {
            Some((_, len)) if len > pipe.read_limit => status(RC_RANGE_ERR),
            Some((offset, len)) => {
                pipe.on_och_request();
                pipe.auto_tick();
                pipe.show_and_carry_on_burning();
                ok(och_window(&pipe.och_block, offset, len))
            }
            None => ok(Vec::new()),
        },
        b'r' => match parse_och_window(cmd, pipe.och_table, pipe.cmd_le) {
            Some((_, len)) if len > pipe.read_limit => status(RC_RANGE_ERR),
            Some((offset, len)) => {
                pipe.on_och_request();
                pipe.auto_tick();
                pipe.show_and_carry_on_burning();
                ok(och_window(&pipe.och_block, offset, len))
            }
            None => ok(Vec::new()),
        },
        _ => status(RC_UNKNOWN_ERR),
    }
}

/// Store one `t` chunk (see [`respond`]); `None` if the command is short.
fn store_calibration_chunk(cmd: &[u8], tables: &mut HashMap<u8, Vec<u8>>) -> Option<()> {
    let table = *cmd.get(2)?;
    let offset = u16::from_be_bytes([*cmd.get(3)?, *cmd.get(4)?]) as usize;
    let len = u16::from_be_bytes([*cmd.get(5)?, *cmd.get(6)?]) as usize;
    let data = cmd.get(7..7 + len)?;
    let stored = tables.entry(table).or_default();
    if stored.len() < offset + len {
        stored.resize(offset + len, 0);
    }
    stored[offset..offset + len].copy_from_slice(data);
    Some(())
}

/// What the front of the input buffer turned out to be.
enum Framed {
    /// A complete frame whose CRC checked out, in the order that validated.
    Enveloped {
        payload: Vec<u8>,
        order: EnvelopeOrder,
    },
    /// A complete frame whose CRC did not check out. Consumed and refused —
    /// never dispatched, or a corrupted write would mutate RAM and be
    /// acknowledged as success.
    BadCrc(EnvelopeOrder),
    /// A bare command in the plain framing.
    Plain(Vec<u8>),
    /// Not enough bytes yet to decide.
    NeedMore,
}

/// Take whatever is at the front of the input buffer.
///
/// A complete, CRC-valid envelope wins outright in either byte order, which
/// is the only discriminator that cannot be fooled: guessing from the first
/// byte cannot distinguish the command letter `A` from the high byte of
/// length `0x4100`, and guessing the order wrongly parses a length of 1 as
/// 256 and waits forever. Once a frame has validated, the session is framed
/// for good — a partially arrived frame is then never mistaken for a bare
/// command.
fn take_frame(pipe: &mut Pipe) -> Framed {
    if pipe.cmd_buf.is_empty() {
        return Framed::NeedMore;
    }

    if pipe.framing.allows_frames() {
        // Once a frame has validated the order is known and only it is
        // tried; before that both are candidates, and only a full CRC match
        // decides between them.
        let orders: &[EnvelopeOrder] = if pipe.order_latched {
            &[pipe.envelope]
        } else if pipe.envelope == EnvelopeOrder::BigEndian {
            &[EnvelopeOrder::BigEndian, EnvelopeOrder::LittleEndian]
        } else {
            &[EnvelopeOrder::LittleEndian, EnvelopeOrder::BigEndian]
        };
        let bytes = pipe.cmd_buf.make_contiguous();
        for order in orders {
            let Ok(packet) = Packet::from_bytes_ordered(bytes, *order, false) else {
                continue;
            };
            // A zero-length payload carries no command, and its CRC32 is
            // zero — so six zero bytes of line noise decode as a "valid"
            // frame. Committing the session on that would be wrong twice
            // over: wrong framing, and wrong byte order.
            if packet.payload.is_empty() {
                continue;
            }
            let total = packet.encoded_size();
            let _ = pipe.cmd_buf.drain(..total);
            return Framed::Enveloped {
                payload: packet.payload,
                order: *order,
            };
        }
    }

    if pipe.framing.allows_plain() {
        let first = pipe.cmd_buf[0];
        if is_command_byte(first) {
            let cmd_le = pipe.cmd_le;
            // The dialect is known to be plain, so there is nothing a
            // command letter could be confused with and commands may be
            // pipelined freely.
            match plain_command_len(&pipe.cmd_buf, cmd_le) {
                Some(len) if len <= pipe.cmd_buf.len() => {
                    return Framed::Plain(pipe.cmd_buf.drain(..len).collect());
                }
                _ => return Framed::NeedMore,
            }
        }
    }

    // A frame that is complete and corrupt has to be consumed and refused,
    // or it stalls the link until the idle timeout drops it silently. Only
    // once the order is latched, though: before that, "complete" is a guess,
    // and guessing wrong eats the head of a valid frame still arriving.
    if pipe.framing.allows_frames() && pipe.order_latched {
        let order = pipe.envelope;
        let bytes = pipe.cmd_buf.make_contiguous();
        if bytes.len() >= 2 {
            let total = 2 + order.read_u16(&bytes[..2]) as usize + 4;
            if bytes.len() >= total {
                let _ = pipe.cmd_buf.drain(..total);
                return Framed::BadCrc(order);
            }
        }
    }

    Framed::NeedMore
}

/// Drain buffered commands, dispatch them, and queue their responses.
fn process(pipe: &Arc<Mutex<Pipe>>) {
    let mut p = pipe.lock().unwrap_or_else(|e| e.into_inner());
    if p.dropped {
        return;
    }
    // Keep draining: a client that pipelines several frames before reading
    // must get an answer to every one of them, not just the first.
    while !p.cmd_buf.is_empty() {
        match take_frame(&mut p) {
            Framed::Enveloped { payload, order } => {
                p.envelope = order;
                p.order_latched = true;
                let response = respond(&payload, &mut p, true);
                let framed = Packet::new(response).to_bytes_ordered(order);
                let late = std::mem::take(&mut p.held);
                p.rsp_buf.extend(late);
                match p.fates.pop_front().unwrap_or(AnswerFate::Sent) {
                    AnswerFate::Sent => p.rsp_buf.extend(framed),
                    AnswerFate::Lost => {}
                    AnswerFate::Late => p.held = framed,
                }
            }
            Framed::BadCrc(order) => {
                let framed = Packet::new(vec![RC_CRC_ERR]).to_bytes_ordered(order);
                p.rsp_buf.extend(framed);
            }
            Framed::Plain(cmd) => {
                let out = respond(&cmd, &mut p, false);
                p.rsp_buf.extend(out);
            }
            Framed::NeedMore => {
                if p.partial_since.is_none() {
                    p.partial_since = Some(Instant::now());
                }
                return;
            }
        }
        p.partial_since = None;
    }
}

/// A channel onto a running [`EcuSimulator`], usable anywhere a serial or
/// TCP channel is.
pub struct SimulatorChannel {
    pipe: Arc<Mutex<Pipe>>,
}

impl Read for SimulatorChannel {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        if p.dropped {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "simulated link is down",
            ));
        }
        if p.rsp_buf.is_empty() && !buf.is_empty() {
            // `Ok(0)` into a non-empty buffer means end of stream, and
            // `read_exact_timeout` turns that into an immediate timeout. The
            // link is fine — there is just nothing queued yet.
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "no simulated response queued",
            ));
        }
        let n = buf.len().min(p.rsp_buf.len());
        for slot in buf.iter_mut().take(n) {
            *slot = p.rsp_buf.pop_front().expect("length checked above");
        }
        Ok(n)
    }
}

impl Write for SimulatorChannel {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        {
            let mut p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
            if p.dropped {
                return Err(io::Error::new(
                    io::ErrorKind::NotConnected,
                    "simulated link is down",
                ));
            }
            // Before the new bytes land: an abandoned frame still sitting in
            // the buffer would otherwise stay glued to the front of this one.
            p.expire_partial_frame();
            if !buf.is_empty() {
                // This write is progress, so the idle clock restarts.
                p.partial_since = None;
            }
            p.cmd_buf.extend(buf);
        }
        process(&self.pipe);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl CommunicationChannel for SimulatorChannel {
    /// The simulator answers instantly, so there is nothing to time out.
    fn set_timeout(&mut self, _timeout: Duration) -> io::Result<()> {
        Ok(())
    }

    fn clear_input_buffer(&mut self) -> io::Result<()> {
        self.pipe
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rsp_buf
            .clear();
        Ok(())
    }

    fn clear_output_buffer(&mut self) -> io::Result<()> {
        self.pipe
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cmd_buf
            .clear();
        Ok(())
    }

    fn try_clone(&self) -> io::Result<Box<dyn CommunicationChannel>> {
        Ok(Box::new(SimulatorChannel {
            pipe: Arc::clone(&self.pipe),
        }))
    }

    fn bytes_to_read(&mut self) -> io::Result<u32> {
        Ok(self
            .pipe
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rsp_buf
            .len() as u32)
    }
}

/// A virtual ECU. Open channels onto it with [`Self::channel`].
pub struct EcuSimulator {
    pipe: Arc<Mutex<Pipe>>,
}

impl EcuSimulator {
    /// Answered by a simulator built without a definition, or when the INI
    /// declares no signature of its own.
    pub const DEFAULT_SIGNATURE: &'static str = "speeduino 202504-dev";
    pub const DEFAULT_VERSION: &'static str = "Speeduino 2025.04-dev";

    /// A handshake-only simulator with no pages and no engine: page commands
    /// are no-ops and realtime windows zero-fill. Use
    /// [`Self::from_definition`] once the INI geometry is known.
    pub fn new() -> Self {
        Self {
            pipe: Arc::new(Mutex::new(Pipe::new(None))),
        }
    }

    /// A simulator backed by `definition`: zero-filled RAM and flash per
    /// declared page, plus an engine writing the `[OutputChannels]` frame.
    pub fn from_definition(definition: &EcuDefinition) -> Self {
        Self {
            pipe: Arc::new(Mutex::new(Pipe::new(Some(definition)))),
        }
    }

    /// Open a channel onto this simulator.
    pub fn channel(&self) -> SimulatorChannel {
        SimulatorChannel {
            pipe: Arc::clone(&self.pipe),
        }
    }

    /// Back-date the incomplete-frame timer so the next request sees it as
    /// expired, instead of a test sleeping out the real timeout.
    #[cfg(test)]
    pub(crate) fn expire_frame_buffer_for_test(&self) {
        let mut pipe = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        pipe.partial_since = Instant::now().checked_sub(FRAME_TIMEOUT);
    }

    /// Age the incomplete-frame timer by `by`, simulating that much silence.
    ///
    /// Subtracting rather than assigning is what makes the idle timer
    /// testable: a timer that is refreshed on every write never accumulates
    /// these gaps, while one armed once and left alone does.
    #[cfg(test)]
    pub(crate) fn age_frame_timer_for_test(&self, by: Duration) {
        let mut pipe = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        pipe.partial_since = pipe.partial_since.and_then(|at| at.checked_sub(by));
    }

    /// Advance the engine by `dt` and refresh the realtime frame.
    ///
    /// The engine has no wall clock, so this call is what moves its
    /// simulated time. Calling it even once hands time-keeping to the caller
    /// and permanently disables the wall-clock auto-tick, so a test driving
    /// time by hand cannot race the clock.
    pub fn tick_engine(&self, dt: Duration) {
        let mut guard = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        let p = &mut *guard;
        p.auto_tick = false;
        let ctx = p.ve_context();
        if let Some(engine) = p.engine.as_mut() {
            engine.set_ve_context(ctx);
            engine.tick(dt);
            p.och_block.clear();
            p.och_block.extend_from_slice(engine.och_block());
        }
    }

    /// Force an operating mode — the only way to trigger a wide-open-throttle
    /// pull, which the state machine never enters on its own. The mode's
    /// targets load immediately and the state machine carries on from there.
    pub fn set_mode(&self, mode: EngineMode) {
        let mut p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(engine) = p.engine.as_mut() {
            engine.set_mode(mode);
        }
    }

    /// What becomes of the next framed answers, in order; the ones after
    /// them arrive as usual.
    pub fn script_answers(&self, fates: &[AnswerFate]) {
        let mut p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        p.fates = fates.iter().copied().collect();
    }

    /// Refuse the next burns, each with one of `codes`, and leave their pages
    /// out of flash. (The plain protocol has no answer to refuse with.)
    pub fn refuse_burns(&self, codes: &[u8]) {
        let mut p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        p.burn_refusals = codes.iter().copied().collect();
    }

    /// Refuse every burn of `page` with `code`.
    pub fn never_burn(&self, page: u8, code: u8) {
        let mut p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        p.never_burned.insert(page, code);
    }

    /// Refuse to read `page`, or read it again.
    pub fn set_page_unreadable(&self, page: u8, unreadable: bool) {
        let mut p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        match unreadable {
            true => p.unreadable.insert(page),
            false => p.unreadable.remove(&page),
        };
    }

    /// Write `bytes` changed bytes to flash at a time, as Speeduino does so
    /// the engine isn't kept waiting: a burn is answered after the first go,
    /// and the main loop does the rest (here: one go with each request for
    /// live data, which has the `burnPending` flag).
    pub fn write_flash_slowly(&self, bytes: usize) {
        let mut p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        p.flash_step = Some(bytes);
    }

    /// Every page burned so far, in order.
    pub fn burned_pages(&self) -> Vec<u8> {
        let p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        p.burned.clone()
    }

    /// Answer the tooth logger's commands (`H` start, `h` stop, `T` read)
    /// on a framed link: each read returns the next of `buffers`, then empty
    /// buffers once they run out. Without this the simulator has no logger
    /// and refuses those commands like any other unknown one.
    pub fn script_tooth_logger(&self, buffers: Vec<Vec<u8>>) {
        let mut p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        p.logger = Some(ScriptedLogger {
            buffers: buffers.into(),
            ..Default::default()
        });
    }

    /// Answer the rusEFI family's text console (`E` runs a command, `G`
    /// reads its output) on a framed link: each command, matched by its
    /// whole text or else its first word, prints `replies`' lines; any other
    /// prints "unknown command [...]" as the firmware does. Without this the
    /// simulator has no console and refuses both commands.
    pub fn script_console(&self, replies: &[(&str, &[&str])]) {
        let mut p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        p.console = Some(ScriptedConsole {
            replies: replies
                .iter()
                .map(|(cmd, lines)| {
                    (
                        cmd.to_string(),
                        lines.iter().map(|l| l.to_string()).collect(),
                    )
                })
                .collect(),
            ..Default::default()
        });
    }

    /// Make the scripted console print `line`, as a running Lua script's
    /// `print` does: it waits for the next `G` read.
    pub fn console_print(&self, line: &str) {
        let mut p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = p.console.as_mut() {
            c.pending.push_str(&format!("msg`{line}`"));
        }
    }

    /// The console commands run so far, in order.
    pub fn console_commands_run(&self) -> Vec<String> {
        let p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        p.console
            .as_ref()
            .map(|c| c.ran.clone())
            .unwrap_or_default()
    }

    /// Whether the scripted tooth logger was started and not yet stopped,
    /// and how many reads it has answered.
    pub fn tooth_logger_state(&self) -> (bool, usize) {
        let p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        p.logger
            .as_ref()
            .map(|l| (l.running, l.reads))
            .unwrap_or_default()
    }

    /// The calibration table `id` as uploaded with `t`, if one was.
    pub fn calibration_table(&self, id: u8) -> Option<Vec<u8>> {
        self.pipe
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .calibration
            .get(&id)
            .cloned()
    }

    /// Simulate the cable being unplugged (and plugged back in).
    pub fn set_link_dropped(&self, dropped: bool) {
        self.pipe.lock().unwrap_or_else(|e| e.into_inner()).dropped = dropped;
    }

    /// Advance the second counter, wrapping at 255 — in the engine that
    /// serves definition-backed realtime frames as well as the bare
    /// fallback counter, so the next `r`/`A` response reflects it either way.
    pub fn advance_secl(&self, delta: u8) {
        let mut p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        p.secl = p.secl.wrapping_add(delta);
        if let Some(engine) = p.engine.as_mut() {
            engine.advance_secl(delta);
            let block = engine.och_block().to_vec();
            p.och_block = block;
        }
    }

    /// Simulate a reboot: un-burned RAM writes are lost, burned bytes
    /// survive, and the next realtime request counts as the first again.
    pub fn reboot(&self) {
        let mut p = self.pipe.lock().unwrap_or_else(|e| e.into_inner());
        p.memory.reboot();
        p.secl = 0;
        p.first_och_done = false;
        p.last_auto_tick = None;
    }
}

impl Default for EcuSimulator {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ini::{DataType, Endianness, OutputChannel};

    fn definition() -> EcuDefinition {
        let mut def = EcuDefinition::default();
        def.endianness = Endianness::Little;
        def.page_sizes = vec![512, 16];
        def.n_pages = 2;
        def.protocol.och_block_size = 16;
        def.output_channels.insert(
            "rpm".to_string(),
            OutputChannel {
                name: "rpm".to_string(),
                data_type: DataType::U16,
                offset: 4,
                scale: 1.0,
                ..Default::default()
            },
        );
        def
    }

    /// Read up to `n` bytes, treating "nothing queued" as an empty read.
    ///
    /// The channel reports an empty response buffer as `WouldBlock`, not
    /// `Ok(0)` — `Ok(0)` is end of stream, and the connection's read loop
    /// turns that into an immediate timeout.
    /// The same fixture, but declaring the CRC envelope the way a modern
    /// INI does. Framing is a property of the dialect, so a test that speaks
    /// frames has to say so.
    fn enveloped_definition() -> EcuDefinition {
        let mut def = definition();
        def.protocol.message_envelope_format = Some("msEnvelope_1.0".to_string());
        // Page 0 has to hold the largest frame these tests send, or a write
        // is refused for being out of range and the framing assertion never
        // gets to run.
        def.page_sizes = vec![0x4100, 16];
        def
    }

    fn read_n(channel: &mut SimulatorChannel, n: usize) -> Vec<u8> {
        let mut buf = vec![0u8; n];
        match channel.read(&mut buf) {
            Ok(got) => {
                buf.truncate(got);
                buf
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Vec::new(),
            Err(error) => panic!("read failed: {error}"),
        }
    }

    #[test]
    fn a_scripted_tooth_logger_serves_its_buffers_in_order() {
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();
        let mut ask = |payload: &[u8]| {
            channel
                .write_all(&Packet::new(payload.to_vec()).to_bytes())
                .expect("frame accepted");
            Packet::from_bytes(&read_n(&mut channel, 64))
                .expect("framed reply")
                .payload
        };

        // No logger yet: refused like any unknown command.
        assert_eq!(ask(b"H"), vec![RC_UNKNOWN_ERR]);

        sim.script_tooth_logger(vec![vec![1, 2, 3, 4], vec![5, 6, 7, 8]]);
        assert_eq!(ask(b"H"), vec![RC_OK]);
        assert_eq!(sim.tooth_logger_state(), (true, 0));
        assert_eq!(ask(b"T\x00\x01\xFC\x00\x01\xFC"), vec![RC_OK, 1, 2, 3, 4]);
        assert_eq!(ask(b"T"), vec![RC_OK, 5, 6, 7, 8]);
        assert_eq!(ask(b"T"), vec![RC_OK], "then empty buffers");
        assert_eq!(ask(b"h"), vec![RC_OK]);
        assert_eq!(sim.tooth_logger_state(), (false, 3));
    }

    #[test]
    fn six_zero_bytes_do_not_latch_a_byte_order() {
        // A zero-length payload's CRC32 is zero, so `00 00 00 00 00 00`
        // decodes as a "valid" frame in either order. Latching on it fixes
        // the wrong byte order for the rest of the session.
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();

        channel
            .write_all(&[0, 0, 0, 0, 0, 0])
            .expect("noise is accepted");
        let _ = read_n(&mut channel, 64);
        // Noise is neither a frame nor a command, so it waits for the idle
        // timeout — exactly what the firmware does.
        sim.expire_frame_buffer_for_test();

        // The definition is little-endian, so big-endian is the order the
        // hint does *not* start on: it can only be reached by negotiation.
        let request = Packet::new(b"Q".to_vec()).to_bytes_ordered(EnvelopeOrder::BigEndian);
        channel.write_all(&request).expect("write succeeds");
        let packet =
            Packet::from_bytes_ordered(&read_n(&mut channel, 128), EnvelopeOrder::BigEndian, false)
                .expect("line noise must not fix the wrong byte order");
        assert_eq!(
            &packet.payload[1..],
            EcuSimulator::DEFAULT_SIGNATURE.as_bytes()
        );
    }

    #[test]
    fn uploaded_calibration_chunks_are_stored_and_their_crc_read_back() {
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();
        let mut send = |payload: Vec<u8>| -> Vec<u8> {
            channel
                .write_all(&Packet::new(payload).to_bytes())
                .expect("frame accepted");
            Packet::from_bytes(&read_n(&mut channel, 64))
                .expect("the answer is framed")
                .payload
        };
        let chunk = |table: u8, offset: u16, bytes: &[u8]| {
            let mut cmd = vec![b't', 0, table];
            cmd.extend(offset.to_be_bytes());
            cmd.extend((bytes.len() as u16).to_be_bytes());
            cmd.extend(bytes);
            cmd
        };

        // Chunks fill the table at their offsets, in whatever order.
        assert_eq!(send(chunk(2, 2, &[3, 4])), [RC_OK]);
        assert_eq!(send(chunk(2, 0, &[1, 2])), [RC_OK]);
        assert_eq!(sim.calibration_table(2), Some(vec![1, 2, 3, 4]));

        let crc = send(vec![b'k', 0, 2]);
        assert_eq!(crc[0], RC_OK);
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&[1, 2, 3, 4]);
        assert_eq!(crc[1..], hasher.finalize().to_be_bytes());

        // A chunk shorter than its length, or a table never uploaded, is
        // refused.
        let mut short = chunk(0, 0, &[9, 9]);
        short.pop();
        assert_eq!(send(short), [RC_RANGE_ERR]);
        assert_eq!(send(vec![b'k', 0, 0]), [RC_RANGE_ERR]);
        assert_eq!(sim.calibration_table(0), None);
    }

    #[test]
    fn a_corrupt_frame_is_refused_once_the_byte_order_is_known() {
        // After a frame has validated, "complete" is a fact and a bad CRC
        // must be answered rather than left to rot in the buffer.
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();

        channel
            .write_all(&Packet::new(b"Q".to_vec()).to_bytes())
            .expect("handshake accepted");
        let _ = read_n(&mut channel, 128);

        let mut frame = Packet::new(b"Q".to_vec()).to_bytes();
        let last = frame.len() - 1;
        frame[last] ^= 0xFF;
        channel.write_all(&frame).expect("frame accepted");

        let packet = Packet::from_bytes(&read_n(&mut channel, 64)).expect("the refusal is framed");
        assert_eq!(packet.payload, vec![RC_CRC_ERR]);
    }

    #[test]
    fn an_unvalidated_byte_order_never_decides_that_a_frame_is_complete() {
        // `01 00` is a complete one-byte frame little-endian and the start of
        // a 256-byte one big-endian. Before any frame has validated there is
        // no way to tell, so the head of a valid frame must not be eaten as a
        // corrupt short one.
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();

        let mut payload = vec![b'R'];
        payload.extend(0u16.to_le_bytes());
        payload.extend(0u16.to_le_bytes());
        payload.extend(1u16.to_le_bytes());
        payload.resize(256, 0);
        let frame = Packet::new(payload).to_bytes_ordered(EnvelopeOrder::BigEndian);
        assert_eq!(&frame[..2], &[0x01, 0x00], "the ambiguous length prefix");

        // Deliver the ambiguous head on its own; nothing may be consumed.
        channel.write_all(&frame[..7]).expect("head accepted");
        assert_eq!(
            read_n(&mut channel, 64),
            Vec::<u8>::new(),
            "a guessed byte order must not consume a frame still arriving"
        );

        channel.write_all(&frame[7..]).expect("tail accepted");
        let packet =
            Packet::from_bytes_ordered(&read_n(&mut channel, 128), EnvelopeOrder::BigEndian, false)
                .expect("the reassembled frame is answered");
        assert_eq!(packet.payload[0], RC_OK);
    }

    #[test]
    fn a_declared_envelope_dialect_never_dispatches_a_bare_command() {
        // The whole point of taking framing from the INI: a fragment whose
        // first byte is `A` is a length prefix here, not the burst command,
        // and no amount of sniffing could tell them apart.
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();

        channel.write_all(&[b'A']).expect("fragment accepted");

        assert_eq!(
            read_n(&mut channel, 64),
            Vec::<u8>::new(),
            "a command letter is not a command in a framed dialect"
        );
    }

    #[test]
    fn a_frame_whose_length_prefix_is_a_command_letter_reassembles_across_writes() {
        // Regression for the fragmentation case: 0x4100 big-endian leads with
        // ASCII 'A'. Split so the first write contains nothing but that byte,
        // which is exactly when a sniffing simulator dispatches the wrong
        // protocol unit.
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();

        let count: u16 = 0x4100 - 7;
        let mut payload = vec![b'C'];
        payload.extend(0u16.to_le_bytes());
        payload.extend(0u16.to_le_bytes());
        payload.extend(count.to_le_bytes());
        payload.extend(std::iter::repeat_n(0x5Au8, count as usize));
        let frame = Packet::new(payload).to_bytes_ordered(EnvelopeOrder::BigEndian);
        assert_eq!(frame[0], b'A', "the length high byte must be the collision");

        for chunk in [&frame[..1], &frame[1..9], &frame[9..]] {
            channel.write_all(chunk).expect("chunk accepted");
        }

        let packet =
            Packet::from_bytes_ordered(&read_n(&mut channel, 64), EnvelopeOrder::BigEndian, false)
                .expect("one well-formed reply, not a fragment");
        assert_eq!(packet.payload, vec![RC_OK], "the write is acknowledged");
    }

    #[test]
    fn a_frame_arriving_in_steady_chunks_is_not_timed_out() {
        // The timer must measure silence, not total assembly time. Ageing it
        // between writes — rather than sleeping — is what makes the two
        // readings distinguishable: a timer refreshed on every write never
        // accumulates these gaps, one armed once and left alone does.
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();

        let gap = FRAME_TIMEOUT * 3 / 4;
        let frame = Packet::new(b"Q".to_vec()).to_bytes();
        let chunks: Vec<&[u8]> = frame.chunks(3).collect();
        assert!(
            gap * (chunks.len() as u32 - 1) > FRAME_TIMEOUT,
            "the gaps must add up past the timeout for this to prove anything"
        );
        for (index, chunk) in chunks.iter().enumerate() {
            if index > 0 {
                sim.age_frame_timer_for_test(gap);
            }
            channel.write_all(chunk).expect("chunk accepted");
        }

        let packet = Packet::from_bytes(&read_n(&mut channel, 128))
            .expect("the reassembled frame is answered");
        assert_eq!(
            &packet.payload[1..],
            EcuSimulator::DEFAULT_SIGNATURE.as_bytes()
        );
    }

    #[test]
    fn the_return_codes_are_the_ones_the_decoder_reads() {
        // Speeduino's own SERIAL_RC_* numbering and msEnvelope §15.2 disagree
        // in places. Answering a number the client decodes as something else
        // lets its error handling look correct while being wrong, and two
        // matching hardcoded constants could never reveal it.
        assert_eq!(ResponseCode::from_byte(RC_OK), ResponseCode::Ok);
        assert_eq!(ResponseCode::from_byte(RC_BURN_OK), ResponseCode::OkBurn);
        assert_eq!(
            ResponseCode::from_byte(RC_CRC_ERR),
            ResponseCode::CrcMismatch
        );
        assert_eq!(
            ResponseCode::from_byte(RC_RANGE_ERR),
            ResponseCode::OutOfRange
        );
        assert_eq!(
            ResponseCode::from_byte(RC_UNKNOWN_ERR),
            ResponseCode::UnrecognizedCommand
        );
        for success in [RC_OK, RC_BURN_OK] {
            assert!(!ResponseCode::from_byte(success).is_error());
        }
        for failure in [RC_CRC_ERR, RC_RANGE_ERR, RC_UNKNOWN_ERR] {
            assert!(ResponseCode::from_byte(failure).is_error());
        }
    }

    #[test]
    fn a_write_shorter_than_it_declares_is_refused() {
        // `cmd.get(..)` falling back to an empty slice acknowledged a
        // truncated write as success while storing nothing — the exact
        // client bug a simulator is meant to catch.
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();

        let mut payload = vec![b'C'];
        payload.extend(0u16.to_le_bytes()); // page 0
        payload.extend(0u16.to_le_bytes()); // offset 0
        payload.extend(3u16.to_le_bytes()); // declares three bytes
                                            // ...and carries none.
        channel
            .write_all(&Packet::new(payload).to_bytes())
            .expect("frame accepted");

        let packet = Packet::from_bytes(&read_n(&mut channel, 64)).expect("a frame comes back");
        assert_eq!(
            packet.payload,
            vec![RC_RANGE_ERR],
            "a write that carries no data must not be acknowledged"
        );
    }

    #[test]
    fn a_framed_dialect_ignores_a_fragment_that_reads_as_a_whole_command() {
        // `0x41` is the command `A` and also the length prefix of a 65-byte
        // little-endian frame. There is no rule over the bytes that tells
        // them apart, which is why the dialect comes from the INI and a
        // "decide later" mode does not exist.
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();

        let frame = Packet::new(vec![0x5Au8; 65]).to_bytes_ordered(EnvelopeOrder::LittleEndian);
        assert_eq!(frame[0], b'A', "the ambiguous first byte");

        channel.write_all(&frame[..1]).expect("fragment accepted");
        assert_eq!(
            read_n(&mut channel, 64),
            Vec::<u8>::new(),
            "a length prefix is not a command"
        );

        channel.write_all(&frame[1..]).expect("rest accepted");
        let response = read_n(&mut channel, 64);
        assert!(
            !response.is_empty(),
            "the frame must still be understood once complete"
        );
        Packet::from_bytes_ordered(&response, EnvelopeOrder::LittleEndian, false)
            .expect("answered in the framing it arrived in");
    }

    #[test]
    fn a_definition_without_an_envelope_format_speaks_plain_only() {
        let sim = EcuSimulator::from_definition(&definition());
        let mut channel = sim.channel();

        // A frame is not a request in this dialect; its first bytes are not
        // even command letters, so nothing is dispatched.
        channel
            .write_all(&Packet::new(b"Q".to_vec()).to_bytes())
            .expect("bytes accepted");
        assert_eq!(read_n(&mut channel, 64), Vec::<u8>::new());

        sim.expire_frame_buffer_for_test();
        channel.write_all(b"Q").expect("write succeeds");
        assert_eq!(
            read_n(&mut channel, 64),
            EcuSimulator::DEFAULT_SIGNATURE.as_bytes(),
            "the plain protocol is what this INI declares"
        );
    }

    #[test]
    fn an_empty_channel_reports_not_ready_rather_than_end_of_stream() {
        // `Ok(0)` into a non-empty buffer is EOF by contract, and
        // `read_exact_timeout` turns EOF into an immediate timeout instead of
        // polling again.
        let sim = EcuSimulator::new();
        let mut channel = sim.channel();

        let mut buf = [0u8; 8];
        let error = channel.read(&mut buf).expect_err("nothing is queued yet");

        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }

    #[test]
    fn an_unknown_command_is_refused_with_a_code_that_is_not_success() {
        // Answering `vec![0]` made "I do not know this command" identical to
        // `RC_OK`, so a client saw every typo as a successful no-op.
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();

        let request = Packet::new(b"\x01".to_vec()).to_bytes();
        channel.write_all(&request).expect("write succeeds");

        let response = read_n(&mut channel, 64);
        let packet = Packet::from_bytes(&response).expect("a frame comes back");
        assert_eq!(packet.payload, vec![RC_UNKNOWN_ERR]);
        assert_ne!(packet.payload[0], RC_OK);
    }

    #[test]
    fn a_write_outside_the_page_is_refused_instead_of_acknowledged() {
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();

        // Page 1 is 16 bytes; ask to write 32 at offset 0.
        let count: u16 = 32;
        let mut payload = vec![b'C'];
        payload.extend(1u16.to_le_bytes());
        payload.extend(0u16.to_le_bytes());
        payload.extend(count.to_le_bytes());
        payload.extend(std::iter::repeat_n(0x11u8, count as usize));
        channel
            .write_all(&Packet::new(payload).to_bytes())
            .expect("write succeeds");

        let response = read_n(&mut channel, 64);
        let packet = Packet::from_bytes(&response).expect("a frame comes back");
        assert_eq!(
            packet.payload,
            vec![RC_RANGE_ERR],
            "a refused write must not report success"
        );
    }

    #[test]
    fn an_abandoned_partial_frame_does_not_poison_the_next_command() {
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();

        // Latch into framed mode, then start a frame and walk away.
        channel
            .write_all(&Packet::new(b"Q".to_vec()).to_bytes())
            .expect("handshake accepted");
        let _ = read_n(&mut channel, 128);
        channel
            .write_all(&[0x00, 0x20, 0x51])
            .expect("stub accepted");
        assert_eq!(read_n(&mut channel, 16), Vec::<u8>::new());

        sim.expire_frame_buffer_for_test();

        channel
            .write_all(&Packet::new(b"Q".to_vec()).to_bytes())
            .expect("second handshake accepted");
        let packet =
            Packet::from_bytes(&read_n(&mut channel, 128)).expect("the next frame is answered");
        assert_eq!(
            &packet.payload[1..],
            EcuSimulator::DEFAULT_SIGNATURE.as_bytes(),
            "leftover bytes must not be glued onto the next frame"
        );
    }

    #[test]
    fn answers_the_signature_query_on_the_plain_protocol() {
        let sim = EcuSimulator::new();
        let mut channel = sim.channel();

        channel.write_all(b"Q").expect("write succeeds");

        let response = read_n(&mut channel, 64);
        assert_eq!(response, EcuSimulator::DEFAULT_SIGNATURE.as_bytes());
    }

    #[test]
    fn a_definition_backed_simulator_answers_that_definitions_signature() {
        // A hardcoded signature would fail the handshake for every ECU that
        // isn't Speeduino, silently taking demo mode down its fallback path.
        let mut def = definition();
        def.signature = "epicEFI 1.2.3".to_string();
        let sim = EcuSimulator::from_definition(&def);
        let mut channel = sim.channel();

        channel.write_all(b"Q").expect("write succeeds");

        let response = read_n(&mut channel, 64);
        assert_eq!(response, b"epicEFI 1.2.3");
    }

    #[test]
    fn page_writes_are_readable_back_at_the_same_offset() {
        // Page ids are two-byte command parameters, so they follow the
        // definition's endianness — little here, hence [page, 0].
        let sim = EcuSimulator::from_definition(&definition());
        let mut channel = sim.channel();

        // 'M': page 1, offset 2, count 3, then the value bytes.
        let mut write = vec![b'M', 1, 0, 2, 0, 3, 0];
        write.extend([0xAA, 0xBB, 0xCC]);
        channel.write_all(&write).expect("write succeeds");
        assert_eq!(
            read_n(&mut channel, 8),
            Vec::<u8>::new(),
            "writes are unacknowledged"
        );

        channel
            .write_all(&[b'p', 1, 0, 2, 0, 3, 0])
            .expect("write succeeds");
        assert_eq!(read_n(&mut channel, 3), vec![0xAA, 0xBB, 0xCC]);
    }

    #[test]
    fn a_reboot_loses_unburned_writes_but_keeps_burned_ones() {
        let sim = EcuSimulator::from_definition(&definition());
        let mut channel = sim.channel();

        channel
            .write_all(&[b'M', 0, 0, 0, 0, 1, 0, 0x11])
            .expect("write succeeds");
        channel.write_all(&[b'b', 0, 0]).expect("burn succeeds");
        channel
            .write_all(&[b'M', 0, 0, 1, 0, 1, 0, 0x22])
            .expect("write succeeds");

        sim.reboot();

        channel
            .write_all(&[b'p', 0, 0, 0, 0, 2, 0])
            .expect("read succeeds");
        assert_eq!(
            read_n(&mut channel, 2),
            vec![0x11, 0x00],
            "burned byte survives, un-burned one is lost"
        );
    }

    #[test]
    fn realtime_window_is_served_from_the_engine_and_zero_pads_past_the_end() {
        let sim = EcuSimulator::from_definition(&definition());
        sim.tick_engine(Duration::from_secs(2));
        let mut channel = sim.channel();

        // 'r': canId 0, subcmd 0x30, offset 0, len 20 (block is 16).
        channel
            .write_all(&[b'r', 0, 0x30, 0, 0, 20, 0])
            .expect("write succeeds");

        let frame = read_n(&mut channel, 20);
        assert_eq!(frame.len(), 20, "the window is always the requested length");
        assert_eq!(&frame[16..], &[0, 0, 0, 0], "past the block it zero-pads");
    }

    #[test]
    fn an_unknown_realtime_subcommand_is_answered_rather_than_panicking() {
        let sim = EcuSimulator::from_definition(&definition());
        let mut channel = sim.channel();

        channel
            .write_all(&[b'r', 0, 0x99, 0, 0, 4, 0])
            .expect("write succeeds");

        assert_eq!(read_n(&mut channel, 8), Vec::<u8>::new());
    }

    #[test]
    fn crc_enveloped_commands_are_answered_in_the_same_framing() {
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();

        let request = Packet::new(b"Q".to_vec()).to_bytes();
        channel.write_all(&request).expect("write succeeds");

        let response = read_n(&mut channel, 128);
        let packet = Packet::from_bytes(&response).expect("response is a valid packet");
        assert_eq!(
            packet.payload[0], RC_OK,
            "enveloped replies carry a return code"
        );
        assert_eq!(
            &packet.payload[1..],
            EcuSimulator::DEFAULT_SIGNATURE.as_bytes(),
            "the signature follows the return code"
        );
    }

    #[test]
    fn an_enveloped_payload_over_255_bytes_is_still_read_as_a_frame() {
        // The length field's high byte is only zero while payloads stay
        // small. A page-write chunk is thousands of bytes, so telling frames
        // apart by that byte misreads every real write as a command.
        let sim = EcuSimulator::from_definition(&enveloped_definition());
        let mut channel = sim.channel();
        let count: u16 = 300;
        let mut payload = vec![b'M', 0, 0];
        payload.extend(0u16.to_le_bytes());
        payload.extend(count.to_le_bytes());
        payload.extend(std::iter::repeat_n(0xABu8, count as usize));
        assert!(
            payload.len() > 255,
            "the payload must cross the byte boundary"
        );

        channel
            .write_all(&Packet::new(payload).to_bytes())
            .expect("write succeeds");

        let response = read_n(&mut channel, 64);
        let packet = Packet::from_bytes(&response).expect("a frame comes back");
        assert_eq!(packet.payload, vec![RC_OK], "the write is acknowledged");
    }

    #[test]
    fn the_rusefi_command_spellings_reach_the_same_handlers() {
        // The rusEFI family declares R/C/B where Speeduino uses p/M/b; an
        // INI-driven client sends whichever its definition names.
        let sim = EcuSimulator::from_definition(&definition());
        let mut channel = sim.channel();

        channel
            .write_all(&[b'C', 1, 0, 0, 0, 1, 0, 0x5A])
            .expect("write succeeds");
        channel
            .write_all(&[b'R', 1, 0, 0, 0, 1, 0])
            .expect("read succeeds");

        assert_eq!(read_n(&mut channel, 1), vec![0x5A]);
    }

    #[test]
    fn a_partial_command_waits_for_the_rest_instead_of_being_dispatched() {
        let sim = EcuSimulator::from_definition(&definition());
        let mut channel = sim.channel();

        // Half of a 'p' command.
        channel.write_all(&[b'p', 0, 0]).expect("write succeeds");
        assert_eq!(
            read_n(&mut channel, 8),
            Vec::<u8>::new(),
            "nothing dispatched yet"
        );

        channel.write_all(&[0, 0, 2, 0]).expect("write succeeds");
        assert_eq!(
            read_n(&mut channel, 2).len(),
            2,
            "completed command answers"
        );
    }

    #[test]
    fn a_dropped_link_fails_reads_and_writes_until_restored() {
        let sim = EcuSimulator::new();
        let mut channel = sim.channel();
        sim.set_link_dropped(true);

        assert!(
            channel.write_all(b"Q").is_err(),
            "writes fail while unplugged"
        );
        let mut buf = [0u8; 4];
        assert!(
            channel.read(&mut buf).is_err(),
            "reads fail while unplugged"
        );

        sim.set_link_dropped(false);
        assert!(
            channel.write_all(b"Q").is_ok(),
            "and recover when plugged back in"
        );
    }

    #[test]
    fn bytes_to_read_reports_what_is_waiting() {
        let sim = EcuSimulator::new();
        let mut channel = sim.channel();
        assert_eq!(channel.bytes_to_read().expect("query succeeds"), 0);

        channel.write_all(b"Q").expect("write succeeds");

        let waiting = channel.bytes_to_read().expect("query succeeds") as usize;
        assert_eq!(waiting, EcuSimulator::DEFAULT_SIGNATURE.len());
    }

    #[test]
    fn cloned_channels_share_one_simulator() {
        let sim = EcuSimulator::from_definition(&definition());
        let mut first = sim.channel();
        let mut second = first.try_clone().expect("clone succeeds");

        first
            .write_all(&[b'M', 0, 0, 0, 0, 1, 0, 0x7F])
            .expect("write succeeds");
        second
            .write_all(&[b'p', 0, 0, 0, 0, 1, 0])
            .expect("write succeeds");

        let mut buf = [0u8; 1];
        second.read_exact(&mut buf).expect("read succeeds");
        assert_eq!(buf[0], 0x7F, "the clone sees the first channel's write");
    }
}
