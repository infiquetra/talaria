//! The only module that writes escape sequences: start-up probe, inline viewport,
//! scrollback commits, overlays and terminal restore.
//!
//! The scroll-region history insertion technique follows OpenAI Codex's
//! `codex-rs/tui/src/insert_history.rs` (`openai/codex`, Apache-2.0); this module is an
//! independent implementation and copies no Codex source code.
//!
//! Every move after start-up is written relative to the cursor, which stays parked on the
//! viewport's last row. A multiplexer can resize the screen before the program hears of it;
//! the terminal keeps the cursor on its content line, so a relative write made in that window
//! still lands next to the live region, where an absolute one would land on the wrong row.

use std::fmt;
use std::io::{self, IsTerminal, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError, TryLockError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossterm::queue;
use crossterm::style::{PrintStyledContent, SetStyle, StyledContent};
use flight_recorder::{
    CastEvent, CellStyle, Event, FlightRedactor, FlightWriter, PinReason, ScreenSnapshot, Severity,
};
use ratatui::backend::{Backend, CrosstermBackend, IntoCrossterm};
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use talaria_core::session::Cell;
use talaria_core::{BlockKind, SeatState};

use crate::history::{CellLines, render_zoned_cells, sanitize_line, wrap_lines};
pub use crate::history::{ScrollbackZone, ZonedLines};
use crate::live::{FrameStats, LiveView, max_live_height};

mod full_screen;
mod recorded;
mod recording;

pub use full_screen::FullScreen;
pub use recorded::{MAX_COLS, MAX_ROWS, RecordedScreen};
use recording::HistoryTail;
pub use recording::{CastScreen, ScreenCast};

/// The character every escape sequence starts with.
const ESCAPE: char = '\x1b';
const SYNC_BEGIN: &[u8] = b"\x1b[?2026h";
const SYNC_END: &[u8] = b"\x1b[?2026l";
const PASTE_ON: &[u8] = b"\x1b[?2004h";
const PASTE_OFF: &[u8] = b"\x1b[?2004l";
// Button/wheel events and extended coordinates. No pointer-motion reporting.
const MOUSE_ON: &[u8] = b"\x1b[?1000h\x1b[?1006h";
const MOUSE_OFF: &[u8] = b"\x1b[?1006l\x1b[?1000l";
/// Report when the window comes to the front and when it leaves it.
const FOCUS_ON: &[u8] = b"\x1b[?1004h";
const FOCUS_OFF: &[u8] = b"\x1b[?1004l";
const HIDE_CURSOR: &[u8] = b"\x1b[?25l";
const SHOW_CURSOR: &[u8] = b"\x1b[?25h";
/// Kitty keyboard protocol: push the disambiguate-escape-codes flag, and pop it.
const FLAGS_PUSH: &[u8] = b"\x1b[>1u";
const FLAGS_POP: &[u8] = b"\x1b[<1u";
const ALTERNATE_ON: &[u8] = b"\x1b[?1049h";
const ALTERNATE_OFF: &[u8] = b"\x1b[?1049l";
const RESET_REGION: &[u8] = b"\x1b[r";
const RESET_STYLE: &[u8] = b"\x1b[0m";
const CLEAR_BELOW: &[u8] = b"\x1b[J";
const CLEAR_LINE: &[u8] = b"\x1b[K";
const CLEAR_SCREEN: &[u8] = b"\x1b[2J";
/// FinalTerm / Ghostty / Kitty / WezTerm semantic prompt/output zone markers (`OSC 133`).
const OSC133_PROMPT_START: &[u8] = b"\x1b]133;A\x07";
const OSC133_PROMPT_END: &[u8] = b"\x1b]133;B\x07";
const OSC133_OUTPUT_START: &[u8] = b"\x1b]133;C\x07";
/// ConEmu / Ghostty / Kitty / Windows Terminal tab progress states (`OSC 9;4`).
const OSC9_PROGRESS_CLEAR: &[u8] = b"\x1b]9;4;0\x07";
const OSC9_PROGRESS_WORKING: &[u8] = b"\x1b]9;4;3\x07";
const OSC9_PROGRESS_PAUSED: &[u8] = b"\x1b]9;4;4\x07";
const OSC9_PROGRESS_ERROR: &[u8] = b"\x1b]9;4;2;100\x07";

/// After a probe deadline passes with no end marker, input is drained until it has been quiet
/// this long, for at most [`DRAIN_LIMIT`].
const DRAIN_QUIET: Duration = Duration::from_millis(50);
const DRAIN_LIMIT: Duration = Duration::from_millis(250);

/// How long the key reader waits for an event before it checks its stop flag.
const INPUT_POLL: Duration = Duration::from_millis(25);
/// How long the event library may look when it is asked. It counts the last part of a millisecond
/// down without sleeping, so a longer wait is ours, and with no time at all it does not look.
const LIBRARY_LOOK: Duration = Duration::from_micros(200);

/// What the terminal said it can do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerminalCaps {
    pub synchronized_output: bool,
    pub keyboard_enhancement: bool,
}

/// The state and kind words accepted by the terminal's status protocol.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatusSupport {
    pub idle: bool,
    pub working: bool,
    pub done: bool,
    pub blocked: bool,
    pub error: bool,
    pub permission: bool,
    pub question: bool,
    pub auth: bool,
}

/// The start-up probe's answers. `cursor` is (column, row), 0-based.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProbeReply {
    pub caps: TerminalCaps,
    pub cursor: Option<(u16, u16)>,
    /// The OSC 11 background and OSC 10 foreground answers; `None` when unanswered.
    pub colors: crate::theme::TerminalColors,
    /// Accepted status words, or `None` when the probe was unanswered.
    pub status: Option<StatusSupport>,
}

/// Full start-up probe results, including optional terminal capabilities such as confirmed
/// bracketed-paste support (`DECRQM ?2004$p`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartupProbe {
    pub reply: ProbeReply,
    /// True only when the terminal affirmatively answered `DECRQM ?2004$p` with status 1 (set),
    /// 2 (reset/supported), or 3 (permanently set).
    pub bracketed_paste: bool,
}

/// The eight queries, written once at start-up: cursor position, keyboard flags, the
/// synchronized output and bracketed paste mode reports, the background and foreground colours
/// (OSC 11 and 10), status, and device attributes, which every terminal answers and so marks
/// the end of the reply. A terminal that does not know a query skips it, so extra queries cost
/// no extra wait.
pub const PROBE_QUERY: &[u8] =
    b"\x1b[6n\x1b[?u\x1b[?2026$p\x1b[?2004$p\x1b]11;?\x1b\\\x1b]10;?\x1b\\\x1b]7501;?\x07\x1b[c";

/// Encode a supported state, falling back to idle only for an unlisted done or error state.
pub fn status_record(state: SeatState, support: StatusSupport) -> Option<Vec<u8>> {
    let word = match state {
        SeatState::Idle if support.idle => "idle",
        SeatState::Working if support.working => "working",
        SeatState::Done if support.done => "done",
        SeatState::Error if support.error => "error",
        SeatState::Done | SeatState::Error if support.idle => "idle",
        SeatState::Blocked(_) if support.blocked => "blocked",
        _ => return None,
    };
    let kind = match state {
        SeatState::Blocked(Some(BlockKind::Permission)) if support.permission => ":kind=permission",
        SeatState::Blocked(Some(BlockKind::Question)) if support.question => ":kind=question",
        SeatState::Blocked(Some(BlockKind::Auth)) if support.auth => ":kind=auth",
        _ => "",
    };
    Some(format!("\x1b]7501;state={word}:app=talaria{kind}\x07").into_bytes())
}

/// Clear the status owned by this terminal application.
pub fn clear_status_record() -> &'static [u8] {
    b"\x1b]7501;state=clear\x07"
}

/// Host terminal marker capabilities resolved once at startup (zero environment reads inside
/// `terminal.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerminalFeatures {
    /// Emit `OSC 133` semantic prompt/output zone markers around committed inline turns.
    pub semantic_prompts: bool,
    /// Emit `OSC 9;4` tab/dock progress indicators on discrete `SeatState` transitions.
    pub tab_progress: bool,
}

impl TerminalFeatures {
    /// Resolve marker support from startup environment values and `[terminal]` configuration.
    ///
    /// Suppresses both `OSC 133` and `OSC 9;4` when `TERM=dumb` or inside a terminal
    /// multiplexer (`in_multiplexer` or `TERM` naming `tmux`/`screen`).
    #[must_use]
    pub fn resolve(term: Option<&str>, in_multiplexer: bool, semantic_prompts: bool) -> Self {
        let dumb = term.is_some_and(|t| t.trim().eq_ignore_ascii_case("dumb"));
        let mux_term = term.is_some_and(is_multiplexer_term);
        if dumb || in_multiplexer || mux_term {
            Self {
                semantic_prompts: false,
                tab_progress: false,
            }
        } else {
            Self {
                semantic_prompts,
                tab_progress: true,
            }
        }
    }
}

fn is_multiplexer_term(term: &str) -> bool {
    let t = term.trim().to_ascii_lowercase();
    t == "tmux"
        || t.starts_with("tmux-")
        || t.starts_with("tmux.")
        || t == "screen"
        || t.starts_with("screen-")
        || t.starts_with("screen.")
}

/// Encode the `OSC 9;4` tab/dock progress sequence for `state`.
#[must_use]
pub fn progress_record(state: SeatState) -> &'static [u8] {
    match state {
        SeatState::Working => OSC9_PROGRESS_WORKING,
        SeatState::Blocked(_) => OSC9_PROGRESS_PAUSED,
        SeatState::Error => OSC9_PROGRESS_ERROR,
        SeatState::Idle | SeatState::Done => OSC9_PROGRESS_CLEAR,
    }
}

/// Clear the `OSC 9;4` tab/dock progress indicator.
#[must_use]
pub fn clear_progress_record() -> &'static [u8] {
    OSC9_PROGRESS_CLEAR
}

/// One control sequence (`ESC [` …) read from a probe reply.
struct Sequence {
    /// Bytes after `ESC [`, final byte included.
    len: usize,
    private: bool,
    dollar: bool,
    params: Vec<u32>,
    final_byte: u8,
}

enum Scan {
    Complete(Sequence),
    /// The bytes ran out inside the sequence.
    Incomplete,
    /// Not a sequence this parser reads.
    Invalid,
}

/// Read one sequence from the bytes after `ESC [`.
fn scan_sequence(rest: &[u8]) -> Scan {
    let private = rest.first() == Some(&b'?');
    let mut at = usize::from(private);
    let mut params = Vec::new();
    let mut current: Option<u32> = None;
    let mut dollar = false;
    loop {
        let Some(&byte) = rest.get(at) else {
            return Scan::Incomplete;
        };
        match byte {
            b'0'..=b'9' if !dollar => {
                let digit = u32::from(byte - b'0');
                current = Some(
                    current
                        .unwrap_or(0)
                        .saturating_mul(10)
                        .saturating_add(digit),
                );
            }
            b';' if !dollar => params.push(current.take().unwrap_or(0)),
            b'$' if !dollar => dollar = true,
            0x40..=0x7e => {
                params.extend(current);
                return Scan::Complete(Sequence {
                    len: at + 1,
                    private,
                    dollar,
                    params,
                    final_byte: byte,
                });
            }
            _ => return Scan::Invalid,
        }
        at += 1;
    }
}

/// How far one OSC reply (`ESC ]` …) runs in a probe reply.
enum Osc {
    /// Ended by BEL or `ESC \`; the length includes the terminator.
    Complete(usize),
    /// Cut off by another escape sequence; the length stops before it.
    Broken(usize),
    /// The bytes end before a terminator.
    Incomplete,
}

fn osc_reply(bytes: &[u8]) -> Osc {
    for (index, &byte) in bytes.iter().enumerate().skip(2) {
        match byte {
            0x07 => return Osc::Complete(index + 1),
            0x1b if bytes.get(index + 1) == Some(&b'\\') => return Osc::Complete(index + 2),
            0x1b => return Osc::Broken(index),
            _ => {}
        }
    }
    Osc::Incomplete
}

fn parse_status_support(bytes: &[u8]) -> Option<StatusSupport> {
    let payload = bytes.strip_prefix(b"\x1b]7501;")?;
    let payload = payload
        .strip_suffix(b"\x07")
        .or_else(|| payload.strip_suffix(b"\x1b\\"))?;
    let payload = std::str::from_utf8(payload).ok()?;
    let separator = if payload.starts_with("? : ") {
        " : "
    } else {
        ":"
    };
    let mut fields = payload.split(separator);
    if fields.next()? != "?" {
        return None;
    }
    let states = fields.next()?.strip_prefix("states=")?;
    let kinds = fields.next()?.strip_prefix("kinds=")?;
    if fields.next().is_some() {
        return None;
    }
    let mut support = StatusSupport::default();
    for word in states.split(',') {
        match word {
            "idle" => support.idle = true,
            "working" => support.working = true,
            "done" => support.done = true,
            "blocked" => support.blocked = true,
            "error" => support.error = true,
            _ => {}
        }
    }
    for word in kinds.split(',') {
        match word {
            "permission" => support.permission = true,
            "question" => support.question = true,
            "auth" => support.auth = true,
            _ => {}
        }
    }
    Some(support)
}

fn clamp_u16(value: u32) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

/// Parse a probe reply, including optional capabilities such as confirmed bracketed-paste
/// support (`DECRQM ?2004$p`). The flag is true when the end marker was seen; without it every
/// answer counts as unsupported and the cursor as unknown.
pub fn parse_probe_reply_full(bytes: &[u8]) -> (StartupProbe, bool) {
    let mut found = StartupProbe::default();
    let mut at = 0;
    while at + 1 < bytes.len() {
        if bytes[at] == 0x1b && bytes[at + 1] == b']' {
            match osc_reply(&bytes[at..]) {
                Osc::Complete(len) => {
                    if let Some(status) = parse_status_support(&bytes[at..at + len]) {
                        found.reply.status = Some(status);
                    }
                    if let Some((index, color)) =
                        crate::theme::detect::parse_osc_color(&bytes[at..at + len])
                    {
                        match index {
                            10 => found.reply.colors.foreground = Some(color),
                            11 => found.reply.colors.background = Some(color),
                            _ => {}
                        }
                    }
                    at += len;
                }
                Osc::Broken(len) => at += len,
                Osc::Incomplete => break,
            }
            continue;
        }
        if bytes[at] != 0x1b || bytes[at + 1] != b'[' {
            at += 1;
            continue;
        }
        let sequence = match scan_sequence(&bytes[at + 2..]) {
            Scan::Complete(sequence) => sequence,
            Scan::Incomplete => break,
            Scan::Invalid => {
                at += 1;
                continue;
            }
        };
        at += 2 + sequence.len;
        match (sequence.private, sequence.dollar, sequence.final_byte) {
            (false, false, b'R') if sequence.params.len() == 2 => {
                let row = clamp_u16(sequence.params[0].saturating_sub(1));
                let column = clamp_u16(sequence.params[1].saturating_sub(1));
                found.reply.cursor = Some((column, row));
            }
            (true, false, b'u') => found.reply.caps.keyboard_enhancement = true,
            (true, true, b'y') if sequence.params.first() == Some(&2026) => {
                found.reply.caps.synchronized_output =
                    matches!(sequence.params.get(1), Some(1..=3));
            }
            (true, true, b'y') if sequence.params.first() == Some(&2004) => {
                found.bracketed_paste = matches!(sequence.params.get(1), Some(1..=3));
            }
            (_, false, b'c') => return (found, true),
            _ => {}
        }
    }
    (StartupProbe::default(), false)
}

/// Parse a probe reply. The flag is true when the end marker was seen; without it every answer
/// counts as unsupported and the cursor as unknown.
pub fn parse_probe_reply(bytes: &[u8]) -> (ProbeReply, bool) {
    let (full, complete) = parse_probe_reply_full(bytes);
    (full.reply, complete)
}

fn timespec(duration: Duration) -> Timespec {
    Timespec {
        tv_sec: duration.as_secs().try_into().unwrap_or(i64::MAX),
        tv_nsec: duration.subsec_nanos().into(),
    }
}

/// Wait until `fd` can be read or `timeout` passes. True when it can be read (end of file
/// counts).
fn wait_readable(fd: BorrowedFd<'_>, timeout: Duration) -> io::Result<bool> {
    let timeout = timespec(timeout);
    let mut fds = [PollFd::new(&fd, PollFlags::IN)];
    loop {
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) => return Ok(false),
            Ok(_) => return Ok(!fds[0].revents().is_empty()),
            Err(Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
        }
    }
}

/// One read. `None` when nothing was there after all.
fn read_some(fd: BorrowedFd<'_>, chunk: &mut [u8]) -> io::Result<Option<usize>> {
    loop {
        match rustix::io::read(fd, &mut *chunk) {
            Ok(count) => return Ok(Some(count)),
            Err(Errno::INTR) => continue,
            Err(Errno::AGAIN) => return Ok(None),
            Err(error) => return Err(error.into()),
        }
    }
}

/// The time left until `end`, or `None` once it has passed.
fn left_until(end: Instant) -> Option<Duration> {
    end.checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
}

/// Separate only recognized probe replies from terminal input.
fn split_probe_input(bytes: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut replies = Vec::new();
    let mut input = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        // An unfinished private probe reply must not become composer text after a timeout.
        if rest.starts_with(b"\x1b[?") {
            match scan_sequence(&rest[2..]) {
                Scan::Incomplete => break,
                Scan::Invalid => {
                    if let Some(next) = rest[2..].iter().position(|byte| *byte == 0x1b) {
                        at += 2 + next;
                        continue;
                    }
                }
                Scan::Complete(_) => {}
            }
        }
        if rest.starts_with(b"\x1b]10;")
            || rest.starts_with(b"\x1b]11;")
            || rest.starts_with(b"\x1b]7501;")
        {
            match osc_reply(rest) {
                Osc::Incomplete => break,
                Osc::Broken(len) => {
                    at += len;
                    continue;
                }
                Osc::Complete(_) => {}
            }
        }
        let length = if rest.starts_with(b"\x1b[") {
            match scan_sequence(&rest[2..]) {
                Scan::Complete(sequence)
                    if matches!(
                        (sequence.private, sequence.dollar, sequence.final_byte),
                        (false, false, b'R') if sequence.params.len() == 2
                    ) || matches!(
                        (sequence.private, sequence.dollar, sequence.final_byte),
                        (true, false, b'u') | (_, false, b'c')
                    ) || matches!(
                        (sequence.private, sequence.dollar, sequence.final_byte),
                        (true, true, b'y') if matches!(sequence.params.first(), Some(2026 | 2004))
                    ) =>
                {
                    Some(2 + sequence.len)
                }
                _ => None,
            }
        } else if rest.starts_with(b"\x1b]") {
            match osc_reply(rest) {
                Osc::Complete(len)
                    if rest.starts_with(b"\x1b]7501;")
                        || crate::theme::detect::parse_osc_color(&rest[..len])
                            .is_some_and(|(index, _)| index == 10 || index == 11) =>
                {
                    Some(len)
                }
                _ => None,
            }
        } else {
            None
        };
        if let Some(len) = length {
            replies.extend_from_slice(&rest[..len]);
            at += len;
        } else {
            input.push(bytes[at]);
            at += 1;
        }
    }
    (replies, input)
}

/// Read full probe replies and return any ordinary input consumed before the end marker.
/// Bytes after the marker remain in the descriptor for the normal key reader.
pub fn read_probe_reply_full_with_input(
    fd: impl AsFd,
    deadline: Duration,
) -> io::Result<(StartupProbe, Vec<u8>)> {
    let fd = fd.as_fd();
    let end = Instant::now() + deadline;
    let mut bytes = Vec::new();
    let mut last_escape = None;
    let mut chunk = [0u8; 1];
    let mut complete = false;
    while let Some(left) = left_until(end) {
        if !wait_readable(fd, left)? {
            continue;
        }
        match read_some(fd, &mut chunk)? {
            Some(0) => break,
            Some(_) => {
                bytes.push(chunk[0]);
                if chunk[0] == 0x1b {
                    last_escape = Some(bytes.len() - 1);
                }
            }
            None => continue,
        }
        if chunk[0] == b'c'
            && let Some(start) = last_escape
            && bytes[start..].starts_with(b"\x1b[")
            && let Scan::Complete(sequence) = scan_sequence(&bytes[start + 2..])
            && !sequence.dollar
            && sequence.final_byte == b'c'
        {
            complete = true;
            break;
        }
    }
    if !complete {
        let drain_end = Instant::now() + DRAIN_LIMIT;
        while let Some(left) = left_until(drain_end) {
            if !wait_readable(fd, left.min(DRAIN_QUIET))? {
                break;
            }
            match read_some(fd, &mut chunk)? {
                Some(0) => break,
                Some(_) => bytes.push(chunk[0]),
                None => {}
            }
        }
    }
    let (replies, input) = split_probe_input(&bytes);
    let reply = if complete {
        parse_probe_reply_full(&replies).0
    } else {
        StartupProbe::default()
    };
    Ok((reply, input))
}

/// Read replies and return any ordinary input consumed before the end marker.
/// Bytes after the marker remain in the descriptor for the normal key reader.
pub fn read_probe_reply_with_input(
    fd: impl AsFd,
    deadline: Duration,
) -> io::Result<(ProbeReply, Vec<u8>)> {
    read_probe_reply_full_with_input(fd, deadline).map(|(full, input)| (full.reply, input))
}

/// Read the probe answers, discarding ordinary input. Use `read_probe_reply_with_input` when
/// the input will be handed to a key reader.
pub fn read_probe_reply(fd: impl AsFd, deadline: Duration) -> io::Result<ProbeReply> {
    read_probe_reply_with_input(fd, deadline).map(|(reply, _)| reply)
}

static PROBE_INPUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Write the probe query and read the full reply including bracketed-paste confirmation.
///
/// Call order, always: [`TerminalGuard::acquire`] (raw mode must already be on, or the replies
/// echo), then this, then [`terminal_size`], [`InlineTerminal::new`] and [`spawn_input`]. Nothing
/// queries the terminal after this.
pub fn probe_startup_full(deadline: Duration) -> Result<StartupProbe, TerminalError> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    if !stdin.is_terminal() || !stdout.is_terminal() {
        return Err(TerminalError::NotATerminal);
    }
    stdout
        .write_all(PROBE_QUERY)
        .and_then(|()| stdout.flush())
        .map_err(TerminalError::Io)?;
    let (reply, input) =
        read_probe_reply_full_with_input(&stdin, deadline).map_err(TerminalError::Io)?;
    PROBE_INPUT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .extend(input);
    Ok(reply)
}

/// Write the probe query and read the reply.
///
/// Call order, always: [`TerminalGuard::acquire`] (raw mode must already be on, or the replies
/// echo), then this, then [`terminal_size`], [`InlineTerminal::new`] and [`spawn_input`]. Nothing
/// queries the terminal after this.
pub fn probe_startup(deadline: Duration) -> Result<ProbeReply, TerminalError> {
    probe_startup_full(deadline).map(|full| full.reply)
}

/// The terminal size as (columns, rows).
pub fn terminal_size() -> io::Result<(u16, u16)> {
    crossterm::terminal::size()
}

#[derive(Debug)]
pub enum TerminalError {
    NotATerminal,
    Io(io::Error),
}

impl fmt::Display for TerminalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotATerminal => f.write_str("standard input or output is not a terminal"),
            Self::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for TerminalError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::NotATerminal => None,
            Self::Io(error) => Some(error),
        }
    }
}

/// The link the panic hook restores through. The hook is installed once per process and reads
/// the link of the most recent guard.
#[derive(Clone)]
struct PanicTarget {
    link: RestoreLink,
    flight: Option<Weak<FlightWriter>>,
}

static PANIC_TARGET: Mutex<Option<PanicTarget>> = Mutex::new(None);
static PANIC_HOOK: Once = Once::new();

fn install_panic_hook(link: &RestoreLink, flight: Option<&Arc<FlightWriter>>) {
    *PANIC_TARGET.lock().unwrap_or_else(PoisonError::into_inner) = Some(PanicTarget {
        link: link.clone(),
        flight: flight.map(Arc::downgrade),
    });
    PANIC_HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let target = match PANIC_TARGET.try_lock() {
                Ok(slot) => slot.clone(),
                Err(TryLockError::Poisoned(slot)) => slot.into_inner().clone(),
                Err(TryLockError::WouldBlock) => None,
            };
            if let Some(target) = target {
                target.link.restore_on_panic(&mut io::stdout());
                let _ = crossterm::terminal::disable_raw_mode();
                if let Some(flight) = target.flight.and_then(|writer| writer.upgrade()) {
                    let deadline = Instant::now() + Duration::from_millis(250);
                    let backtrace = std::backtrace::Backtrace::capture();
                    let mut event = Event::new("runtime.panic");
                    event.severity = Severity::Error;
                    event.pin = Some(PinReason::Panic);
                    // A panic payload can include unchecked application data.
                    event.attrs = serde_json::json!({
                        "message": "Talaria panicked",
                        "location": info.location().map(|location| format!(
                            "{}:{}:{}", location.file(), location.line(), location.column()
                        )),
                        "backtrace": (backtrace.status() == std::backtrace::BacktraceStatus::Captured)
                            .then(|| backtrace.to_string()),
                    });
                    let pinned = flight.record_panic_event(
                        FlightRedactor::event(event, flight.mode()),
                        deadline.saturating_duration_since(Instant::now()),
                    );
                    if pinned
                        && let Some(id) = flight.path().and_then(|path| path.file_name())
                    {
                        eprintln!("Inspect this flight with talaria flight summary {}", id.to_string_lossy());
                    }
                }
            }
            previous(info);
        }));
    });
}

/// Raw mode and the panic hook, restored on drop.
pub struct TerminalGuard {
    link: RestoreLink,
    stdout_nonblocking: bool,
}

impl TerminalGuard {
    pub fn acquire() -> Result<Self, TerminalError> {
        Self::acquire_with_flight(None)
    }

    /// Give the panic hook access without extending the recorder's lifetime.
    pub fn acquire_with_flight(flight: Option<&Arc<FlightWriter>>) -> Result<Self, TerminalError> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(TerminalError::NotATerminal);
        }
        let stdout_nonblocking = rustix::fs::fcntl_getfl(io::stdout())
            .map_err(|error| TerminalError::Io(error.into()))?
            .contains(rustix::fs::OFlags::NONBLOCK);
        crossterm::terminal::enable_raw_mode().map_err(TerminalError::Io)?;
        let link = RestoreLink::detached();
        install_panic_hook(&link, flight);
        Ok(Self {
            link,
            stdout_nonblocking,
        })
    }

    pub fn link(&self) -> RestoreLink {
        self.link.clone()
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = self.link.restore_into(&mut io::stdout());
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

/// What the restore sequence needs to know, kept current by the terminal.
#[derive(Clone, Copy, Debug, Default)]
struct RestoreState {
    /// An inline terminal exists.
    active: bool,
    /// A viewport was placed (false while the screen is too small).
    placed: bool,
    top: u16,
    /// `top` is the viewport's real first row.
    anchored: bool,
    overlay_open: bool,
    mouse: bool,
    flags_pushed: bool,
    in_sync: bool,
    restored: bool,
}

const ZONE_NONE: u8 = 0;
const ZONE_PROMPT_PENDING: u8 = 1;
const ZONE_OUTPUT_OPEN: u8 = 2;
const ZONE_MASK: u8 = 0x03;
/// A normal terminal writer holds exclusive ownership of an in-flight `OSC 133` zone transition.
const ZONE_IN_FLIGHT: u8 = 0x04;
/// Terminal restore (`restore_into` or `restore_on_panic`, including `WouldBlock`) has been claimed.
const ZONE_RESTORE_CLAIMED: u8 = 0x08;

fn close_open_zone_bytes(open_zone: u8) -> &'static [u8] {
    match open_zone {
        ZONE_OUTPUT_OPEN => b"\x1b]133;D;1\x07",
        ZONE_PROMPT_PENDING => b"\x1b]133;C\x07\x1b]133;D;1\x07",
        _ => b"",
    }
}

/// The restore sequence for this state.
fn restore_sequence(
    state: &RestoreState,
    clear_status: bool,
    clear_progress: bool,
    open_zone: u8,
) -> Vec<u8> {
    let mut bytes = Vec::new();
    if clear_status {
        bytes.extend_from_slice(clear_status_record());
    }
    if clear_progress {
        bytes.extend_from_slice(clear_progress_record());
    }
    if state.in_sync {
        bytes.extend_from_slice(SYNC_END);
    }
    if state.overlay_open {
        bytes.extend_from_slice(ALTERNATE_OFF);
    }
    bytes.extend_from_slice(close_open_zone_bytes(open_zone));
    if state.mouse {
        bytes.extend_from_slice(MOUSE_OFF);
    }
    if state.placed && !state.anchored {
        // The cursor is on the viewport's first row; its row number is not known.
        bytes.extend_from_slice(b"\x1b7");
        bytes.extend_from_slice(RESET_REGION);
        bytes.extend_from_slice(b"\x1b8");
        if !state.overlay_open {
            bytes.extend_from_slice(b"\r");
            bytes.extend_from_slice(CLEAR_LINE);
            bytes.extend_from_slice(b"\x1b7\x1b[B");
            bytes.extend_from_slice(CLEAR_BELOW);
            bytes.extend_from_slice(b"\x1b8");
        }
    } else {
        bytes.extend_from_slice(RESET_REGION);
    }
    if state.placed && state.anchored {
        push_move(&mut bytes, 0, state.top);
        if state.top == 0 {
            bytes.extend_from_slice(CLEAR_LINE);
            push_move(&mut bytes, 0, 1);
        }
        bytes.extend_from_slice(CLEAR_BELOW);
        if state.top == 0 {
            push_move(&mut bytes, 0, 0);
        }
    }
    bytes.extend_from_slice(PASTE_OFF);
    if state.flags_pushed {
        bytes.extend_from_slice(FLAGS_POP);
    }
    bytes.extend_from_slice(RESET_STYLE);
    bytes.extend_from_slice(SHOW_CURSOR);
    bytes
}

/// What the panic hook writes when the state is locked by the panicking code.
fn minimal_restore(clear_status: bool, clear_progress: bool, open_zone: u8) -> Vec<u8> {
    [
        if clear_status {
            clear_status_record()
        } else {
            b""
        },
        if clear_progress {
            clear_progress_record()
        } else {
            b""
        },
        close_open_zone_bytes(open_zone),
        RESET_REGION,
        MOUSE_OFF,
        PASTE_OFF,
        RESET_STYLE,
        SHOW_CURSOR,
    ]
    .concat()
}

#[derive(Default)]
struct SharedRestoreState {
    state: Mutex<RestoreState>,
    /// Kept outside the mutex so a panic can clear status while that mutex is held.
    status_written: AtomicBool,
    /// Kept outside the mutex so a panic can clear `OSC 9;4` progress while that mutex is held.
    progress_written: AtomicBool,
    /// Kept outside the mutex so a panic can end the focus reports while that mutex is held.
    focus_reported: AtomicBool,
    /// Single unified atomic ownership word for `OSC 133` turn zones and restore claims:
    /// low 2 bits = visible open zone (`ZONE_NONE` / `ZONE_PROMPT_PENDING` / `ZONE_OUTPUT_OPEN`),
    /// bit 2 = `ZONE_IN_FLIGHT` (normal writer owns the active zone transition),
    /// bit 3 = `ZONE_RESTORE_CLAIMED` (published on every restore path, including `WouldBlock`).
    zone_state: AtomicU8,
}

/// The shared state the restore routine runs from.
#[derive(Clone)]
pub struct RestoreLink {
    shared: Arc<SharedRestoreState>,
}

impl RestoreLink {
    pub fn detached() -> Self {
        Self {
            shared: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, RestoreState> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// What ends the focus reports, when they are on.
    fn focus_off(&self) -> &'static [u8] {
        if self.shared.focus_reported.swap(false, Ordering::SeqCst) {
            FOCUS_OFF
        } else {
            b""
        }
    }

    fn is_restore_claimed(&self) -> bool {
        (self.shared.zone_state.load(Ordering::SeqCst) & ZONE_RESTORE_CLAIMED) != 0
    }

    /// Atomically claim terminal restoration for `OSC 133` zones and publish `ZONE_RESTORE_CLAIMED`
    /// to every in-flight writer (status, progress, and zone batches).
    ///
    /// Returns the visible zone that this restore path must close (`ZONE_NONE` if no zone is open,
    /// if restore was already claimed by an earlier `WouldBlock` panic fallback, or if a normal
    /// zone-mutating write currently holds `ZONE_IN_FLIGHT` and will emit the single close marker
    /// when its write finishes).
    fn claim_restore_zone(&self) -> u8 {
        let mut owned_zone = ZONE_NONE;
        let _ = self
            .shared
            .zone_state
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |cur| {
                if (cur & ZONE_RESTORE_CLAIMED) != 0 {
                    owned_zone = ZONE_NONE;
                    return Some(cur);
                }
                if (cur & ZONE_IN_FLIGHT) != 0 {
                    owned_zone = ZONE_NONE;
                    Some(ZONE_IN_FLIGHT | ZONE_RESTORE_CLAIMED)
                } else {
                    owned_zone = cur & ZONE_MASK;
                    Some(ZONE_RESTORE_CLAIMED)
                }
            });
        owned_zone
    }

    /// Acquire exclusive in-flight ownership of the `OSC 133` zone state for a zone-mutating write.
    /// Returns `None` if restore has already been claimed (meaning restore owns closing any open
    /// zone and this writer must not emit new zone bytes).
    fn begin_zone_write(&self) -> Option<u8> {
        let mut prior_zone = ZONE_NONE;
        self.shared
            .zone_state
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |cur| {
                if (cur & ZONE_RESTORE_CLAIMED) != 0 {
                    return None;
                }
                debug_assert_eq!(cur & ZONE_IN_FLIGHT, 0);
                prior_zone = cur & ZONE_MASK;
                Some(prior_zone | ZONE_IN_FLIGHT)
            })
            .ok()
            .map(|_| prior_zone)
    }

    /// Release exclusive in-flight zone ownership and publish `effective_zone`.
    ///
    /// If restore was claimed while this write held `ZONE_IN_FLIGHT`, restore emitted zero
    /// `OSC 133` bytes and delegated closing `effective_zone` to this writer; the returned zone
    /// must be closed immediately by this writer (`ZONE_NONE` when nothing needs closing).
    fn end_zone_write(&self, effective_zone: u8) -> u8 {
        let effective_zone = effective_zone & ZONE_MASK;
        let mut close_now = ZONE_NONE;
        let _ = self
            .shared
            .zone_state
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |cur| {
                if (cur & ZONE_RESTORE_CLAIMED) != 0 {
                    close_now = effective_zone;
                    Some(ZONE_RESTORE_CLAIMED)
                } else {
                    close_now = ZONE_NONE;
                    Some(effective_zone)
                }
            });
        close_now
    }

    /// Mark the restore as done and return the state to write it from, unless it was already
    /// done or there is nothing to restore.
    fn claim(&self, state: &mut RestoreState) -> Option<RestoreState> {
        if state.restored || !state.active {
            return None;
        }
        state.restored = true;
        Some(*state)
    }

    /// Write the restore sequence once. `Ok(false)` means nothing was written.
    pub fn restore_into(&self, w: &mut dyn io::Write) -> io::Result<bool> {
        let claimed = {
            let mut state = self.lock();
            self.claim(&mut state).map(|snapshot| {
                let open_zone = self.claim_restore_zone();
                let clear_status = self.shared.status_written.swap(false, Ordering::SeqCst);
                let clear_progress = self.shared.progress_written.swap(false, Ordering::SeqCst);
                (snapshot, clear_status, clear_progress, open_zone)
            })
        };
        let Some((state, clear_status, clear_progress, open_zone)) = claimed else {
            return Ok(false);
        };
        w.write_all(self.focus_off())?;
        w.write_all(&restore_sequence(
            &state,
            clear_status,
            clear_progress,
            open_zone,
        ))?;
        w.flush()?;
        Ok(true)
    }

    /// The panic hook's restore. True when it wrote something.
    pub fn restore_on_panic(&self, w: &mut dyn io::Write) -> bool {
        let plan = match self.shared.state.try_lock() {
            Ok(mut state) => self.claim(&mut state).map(|snapshot| {
                let open_zone = self.claim_restore_zone();
                let clear_status = self.shared.status_written.swap(false, Ordering::SeqCst);
                let clear_progress = self.shared.progress_written.swap(false, Ordering::SeqCst);
                restore_sequence(&snapshot, clear_status, clear_progress, open_zone)
            }),
            Err(TryLockError::Poisoned(state)) => {
                self.claim(&mut state.into_inner()).map(|snapshot| {
                    let open_zone = self.claim_restore_zone();
                    let clear_status = self.shared.status_written.swap(false, Ordering::SeqCst);
                    let clear_progress = self.shared.progress_written.swap(false, Ordering::SeqCst);
                    restore_sequence(&snapshot, clear_status, clear_progress, open_zone)
                })
            }
            Err(TryLockError::WouldBlock) => {
                let open_zone = self.claim_restore_zone();
                let clear_status = self.shared.status_written.swap(false, Ordering::SeqCst);
                let clear_progress = self.shared.progress_written.swap(false, Ordering::SeqCst);
                Some(minimal_restore(clear_status, clear_progress, open_zone))
            }
        };
        let Some(bytes) = plan else {
            return false;
        };
        if w.write_all(&[self.focus_off(), &bytes].concat()).is_ok() {
            let _ = w.flush();
        }
        true
    }
}

fn push_move(bytes: &mut Vec<u8>, column: u16, row: u16) {
    bytes.extend_from_slice(
        format!("\x1b[{};{}H", u32::from(row) + 1, u32::from(column) + 1).as_bytes(),
    );
}

/// A state change that takes effect once the bytes before it were written.
#[derive(Clone, Copy)]
enum Mark {
    SyncOn,
    SyncOff,
    OverlayOn,
    OverlayOff,
    Recovered,
    ZoneClosed,
    ZonePromptPending,
    ZoneOutputOpen,
}

impl Mark {
    fn is_zone(self) -> bool {
        matches!(
            self,
            Self::ZoneClosed | Self::ZonePromptPending | Self::ZoneOutputOpen
        )
    }
}

fn effective_zone_at(prior_zone: u8, marks: &[(usize, Mark)], written: usize) -> u8 {
    let mut zone = prior_zone & ZONE_MASK;
    for &(at, mark) in marks {
        if at > written {
            break;
        }
        match mark {
            Mark::ZoneClosed => zone = ZONE_NONE,
            Mark::ZonePromptPending => zone = ZONE_PROMPT_PENDING,
            Mark::ZoneOutputOpen => zone = ZONE_OUTPUT_OPEN,
            Mark::SyncOn | Mark::SyncOff | Mark::OverlayOn | Mark::OverlayOff | Mark::Recovered => {
            }
        }
    }
    zone
}

/// Holds exclusive `ZONE_IN_FLIGHT` ownership across a zone-mutating write and guarantees
/// single-writer closing on both normal completion and same-thread unwind.
struct ZoneWriteGuard<'a, W: io::Write> {
    link: &'a RestoreLink,
    out: &'a mut W,
    zone: u8,
    written: usize,
    active: bool,
}

impl<'a, W: io::Write> ZoneWriteGuard<'a, W> {
    fn new(link: &'a RestoreLink, out: &'a mut W, prior_zone: u8) -> Self {
        Self {
            link,
            out,
            zone: prior_zone,
            written: 0,
            active: true,
        }
    }

    fn untracked(link: &'a RestoreLink, out: &'a mut W) -> Self {
        Self {
            link,
            out,
            zone: ZONE_NONE,
            written: 0,
            active: false,
        }
    }

    /// A flush can fail or unwind after the sink has accepted complete markers.
    /// Publish each accepted boundary to the guard before another fallible call.
    fn write_batch(&mut self, batch: &Batch) -> io::Result<()> {
        let prior = self.zone;
        while self.written < batch.bytes.len() {
            match self.out.write(&batch.bytes[self.written..]) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(count) => {
                    self.written += count;
                    if self.active {
                        self.zone = effective_zone_at(prior, &batch.marks, self.written);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        if self.written > 0 {
            self.out.flush()?;
        }
        Ok(())
    }
}

impl<W: io::Write> Drop for ZoneWriteGuard<'_, W> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let close_now = self.link.end_zone_write(self.zone);
        if close_now != ZONE_NONE {
            let close = close_open_zone_bytes(close_now);
            if !close.is_empty() {
                let _ = self.out.write_all(close);
                let _ = self.out.flush();
            }
        }
    }
}

/// The bytes of one operation, written in one go.
#[derive(Default)]
struct Batch {
    bytes: Vec<u8>,
    marks: Vec<(usize, Mark)>,
}

impl Batch {
    fn put(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    fn mark(&mut self, mark: Mark) {
        self.marks.push((self.bytes.len(), mark));
    }

    fn end_output(&mut self, pending_prompt: bool, exit_code: u8) {
        if pending_prompt {
            self.put(OSC133_OUTPUT_START);
            self.mark(Mark::ZoneOutputOpen);
        }
        self.put(format!("\x1b]133;D;{exit_code}\x07").as_bytes());
        self.mark(Mark::ZoneClosed);
    }

    fn move_to(&mut self, column: u16, row: u16) {
        push_move(&mut self.bytes, column, row);
    }

    /// The row's spans with their styles.
    fn styled_row(&mut self, row: &Line<'_>) -> io::Result<()> {
        for span in &row.spans {
            let style = row.style.patch(span.style);
            if style == Style::default() {
                self.put(span.content.as_bytes());
            } else {
                let content = StyledContent::new(style.into_crossterm(), span.content.as_ref());
                queue!(self.bytes, PrintStyledContent(content))?;
            }
        }
        Ok(())
    }
}

/// The style a buffer cell is written with.
fn cell_style(cell: &ratatui::buffer::Cell) -> Style {
    let mut style = Style::default().add_modifier(cell.modifier);
    if cell.fg != Color::Reset {
        style = style.fg(cell.fg);
    }
    if cell.bg != Color::Reset {
        style = style.bg(cell.bg);
    }
    style
}

/// The overlay's previous frame, and whether the next frame must clear the screen first.
struct Overlay {
    previous: Buffer,
    clear: bool,
    cursor: Option<(u16, u16)>,
}

/// A fixed viewport at the bottom of the terminal with native scrollback above it.
///
/// Finished lines are written once into the terminal's own scrollback; only the live region,
/// the viewport, is redrawn. The cursor stays hidden and is parked at column 0 of the
/// viewport's first row after every operation: a terminal keeps the cursor on its cell when its
/// size changes, so after a resize the cursor is still where the live region starts.
pub struct InlineTerminal<W: io::Write> {
    out: W,
    link: RestoreLink,
    caps: TerminalCaps,
    features: TerminalFeatures,
    status: Option<StatusSupport>,
    /// Whether `OSC 7501` status reporting is enabled (`[herdr] report_state`).
    status_reporting: bool,
    /// The latest requested state, including requests received while released.
    last_seat: Option<SeatState>,
    /// Bytes of the last written status record, for deduplication.
    last_status: Option<Vec<u8>>,
    /// Bytes of the last written `OSC 9;4` progress record, for deduplication.
    last_progress: Option<&'static [u8]>,
    /// Whether the startup probe confirmed bracketed paste support (`DECRQM ?2004$p`).
    bracketed_paste_supported: bool,
    /// Whether an `OSC 133;C` output zone is open on the main scrollback right now.
    output_zone_open: bool,
    /// Whether an `OSC 133;A`/`B` prompt was written and has not yet emitted `C` or `D`.
    prompt_pending: bool,
    /// O(1) incremental effective `output_zone_open` after any queued scrollback chunks drain.
    queued_output_zone_open: bool,
    /// O(1) incremental effective `prompt_pending` after any queued scrollback chunks drain.
    queued_prompt_pending: bool,
    /// Turn-tracking bit for direct [`Self::commit`] calls.
    in_turn: bool,
    cols: u16,
    rows: u16,
    /// The viewport's first row, 0-based. Exact while `anchored`; after a resize it is the row
    /// the common terminals move it to, kept for `viewport` and never used to address the screen.
    top: u16,
    /// The row the cursor is on. Moves are written relative to it, so a write made before
    /// Talaria hears of a resize still lands next to the live region.
    cursor: u16,
    /// The live region's height: the last drawn one, or the one asked for at start.
    height: u16,
    /// Rows known to be in history, or unknown when startup may have inherited history.
    scrolled: Option<u32>,
    /// Live rows pushed above row zero by a shrink, awaiting recovery on a grow.
    spilled: u16,
    /// False while the screen is too small to hold a viewport.
    placed: bool,
    /// The last live frame drawn.
    previous: Buffer,
    /// Spare live frame, reset before drawing so shorter lines leave no old cells.
    spare: Buffer,
    frame_revision: u64,
    /// The next live frame paints every cell.
    repaint: bool,
    /// An opposite-polarity theme owns the active rows while native history stays transparent.
    live_canvas: Option<Style>,
    history_background: Option<crate::theme::Rgb>,
    /// The next live frame clears from the viewport top down before it paints.
    clear: bool,
    overlay: Option<Overlay>,
    /// Persistent alternate-screen owner, independent of a temporary picker or pager.
    workspace: Option<Overlay>,
    /// One row that stays below every full-screen view, one cell high.
    standing: Option<Buffer>,
    /// Lines held while an overlay is open or the screen is too small, sanitized, not wrapped.
    queued: Vec<ZonedLines>,
    /// The finished rows above the live region, kept only while the screen is recorded.
    tail: Option<HistoryTail>,
    /// A write failed; the next write starts by undoing whatever it left open.
    dirty: bool,
    /// `restore` ran; nothing more is written.
    closed: bool,
    released: bool,
    mouse: bool,
    /// Focus reports are wanted while this terminal is in use.
    focus_reports: bool,
    held_alert: Option<(u8, Vec<u8>)>,
    /// True while `top` is the viewport's real first row. A resize ends that: the terminal moves
    /// the screen by rules of its own, so from then on rows are reached only from the cursor.
    anchored: bool,
    /// A resize arrived while an overlay or workspace covered the main screen.
    covered_resize: bool,
    /// Test-only scheduling barrier fired right after `begin_zone_write` in `finish_output_zone`.
    #[cfg(test)]
    before_finish_write: Option<Box<dyn FnOnce() + Send>>,
}

impl<W: io::Write> InlineTerminal<W> {
    /// Ask the terminal to copy text to its clipboard.
    pub fn copy_to_clipboard(&mut self, text: &str) -> io::Result<()> {
        self.out
            .write_all(crate::providers::osc52(text).as_bytes())?;
        self.out.flush()
    }

    /// Switch on bracketed paste, hide the cursor, push keyboard flags when the terminal has the
    /// protocol, and place the viewport from the probe's cursor.
    pub fn new(
        w: W,
        size: (u16, u16),
        live_height: u16,
        probe: ProbeReply,
        link: RestoreLink,
    ) -> io::Result<Self> {
        let (cols, rows) = size;
        let mut term = Self {
            out: w,
            link,
            caps: probe.caps,
            features: TerminalFeatures::default(),
            status: probe.status,
            status_reporting: true,
            last_seat: None,
            last_status: None,
            last_progress: None,
            bracketed_paste_supported: false,
            output_zone_open: false,
            prompt_pending: false,
            queued_output_zone_open: false,
            queued_prompt_pending: false,
            in_turn: false,
            cols,
            rows,
            top: 0,
            cursor: probe
                .cursor
                .map_or(0, |(_, row)| row.min(rows.saturating_sub(1))),
            height: live_height.max(1),
            scrolled: match probe.cursor {
                Some((_, row)) if row < rows.saturating_sub(1) => Some(0),
                _ => None,
            },
            spilled: 0,
            placed: false,
            previous: Buffer::empty(Rect::new(0, 0, cols, 0)),
            spare: Buffer::default(),
            frame_revision: 0,
            repaint: true,
            live_canvas: None,
            history_background: None,
            clear: true,
            overlay: None,
            workspace: None,
            standing: None,
            queued: Vec::new(),
            tail: None,
            dirty: false,
            closed: false,
            released: false,
            mouse: false,
            focus_reports: false,
            held_alert: None,
            anchored: true,
            covered_resize: false,
            #[cfg(test)]
            before_finish_write: None,
        };
        let pushed = term.caps.keyboard_enhancement;
        term.link.lock().active = true;
        term.link.lock().flags_pushed = pushed;

        let mut batch = Batch::default();
        batch.put(PASTE_ON);
        batch.put(HIDE_CURSOR);
        if pushed {
            batch.put(FLAGS_PUSH);
        }
        if rows >= 3 {
            term.height = term.height.clamp(1, max_live_height(rows));
            term.top = match probe.cursor {
                Some((column, row)) if column != 0 => {
                    term.newline(&mut batch);
                    row.saturating_add(1).min(rows - 1)
                }
                Some((_, row)) => row.min(rows - 1),
                None => {
                    term.jump(&mut batch, 0, rows - 1);
                    rows - 1
                }
            };
            term.placed = true;
            // Start-up knows the geometry exactly: place by absolute address.
            if term.top + term.height > rows {
                term.jump(&mut batch, 0, rows - 1);
                term.make_room(&mut batch);
            }
            term.jump(&mut batch, 0, term.top);
        }
        term.send(batch)?;
        crate::markdown::warm_up();
        Ok(term)
    }

    /// Configure host terminal marker features resolved once at startup.
    pub fn set_features(&mut self, features: TerminalFeatures) {
        self.features = features;
    }

    /// Host terminal marker features configured on this terminal.
    #[must_use]
    pub fn features(&self) -> TerminalFeatures {
        self.features
    }

    /// Enable or disable `OSC 7501` status records independently of `OSC 9;4` tab progress.
    pub fn set_status_reporting(&mut self, enabled: bool) {
        self.status_reporting = enabled;
    }

    /// Ask the terminal to say when its window comes to the front and when it leaves it. It is
    /// asked to stop whenever another program gets the terminal, and at the end.
    pub fn report_focus(&mut self) -> io::Result<()> {
        self.focus_reports = true;
        self.start_focus_reports()
    }

    fn start_focus_reports(&mut self) -> io::Result<()> {
        if !self.focus_reports || self.closed || self.link.is_restore_claimed() {
            return Ok(());
        }
        self.link
            .shared
            .focus_reported
            .store(true, Ordering::SeqCst);
        self.out.write_all(FOCUS_ON)?;
        self.out.flush()
    }

    /// Remember the finished rows above the live region from now on, so that a recording can
    /// show the whole screen.
    pub fn remember_history(&mut self) {
        self.tail = Some(HistoryTail::new(self.rows));
    }

    /// The terminal capabilities confirmed by the latest startup or reacquire probe.
    #[must_use]
    pub fn caps(&self) -> TerminalCaps {
        self.caps
    }

    /// Record whether the startup or reacquire probe confirmed bracketed paste (`DECRQM ?2004$p`).
    pub fn set_bracketed_paste_supported(&mut self, supported: bool) {
        self.bracketed_paste_supported = supported;
    }

    /// Whether bracketed paste (`PASTE_ON`) is both confirmed by the terminal and currently active.
    #[must_use]
    pub fn bracketed_paste_active(&self) -> bool {
        self.bracketed_paste_supported && !self.closed && !self.released
    }

    /// Render the cells and commit their lines.
    pub fn commit(&mut self, cells: &[Cell], render: &dyn CellLines) -> io::Result<()> {
        if cells.is_empty() {
            return Ok(());
        }
        if self.features.semantic_prompts {
            let chunks = render_zoned_cells(cells, render, self.cols, &mut self.in_turn, None);
            return self.commit_zoned(chunks);
        }
        let lines = cells
            .iter()
            .flat_map(|cell| render.lines(cell, self.cols))
            .collect();
        self.commit_lines(lines)
    }

    /// Enter a persistent workspace, retaining any temporary overlay above it.
    pub fn enter_workspace(&mut self) -> io::Result<()> {
        if self.closed || self.workspace.is_some() {
            return Ok(());
        }
        if self.overlay.is_none() {
            self.open_overlay()?;
            self.workspace = self.overlay.take();
        } else {
            self.workspace = Some(Overlay {
                previous: Buffer::empty(self.full_area()),
                clear: true,
                cursor: None,
            });
        }
        Ok(())
    }

    /// Return inline and commit pending output once. An open temporary overlay keeps
    /// owning the alternate screen until it, too, closes.
    pub fn leave_workspace(&mut self) -> io::Result<()> {
        let Some(workspace) = self.workspace.take() else {
            return Ok(());
        };
        if self.overlay.is_some() {
            return Ok(());
        }
        self.overlay = Some(workspace);
        self.close_overlay()?;
        // Even a terminal too short for an inline viewport must retain orderly-quit output.
        if !self.placed && !self.queued.is_empty() {
            let chunks = std::mem::take(&mut self.queued);
            let mut batch = self.begin();
            let enabled = self.features.semantic_prompts;
            for chunk in chunks {
                let rows = wrap_lines(chunk.lines, self.cols.max(1));
                if rows.is_empty() {
                    if enabled && let ScrollbackZone::OutputEnd { exit_code } = chunk.zone {
                        self.push_empty_output_end(&mut batch, exit_code);
                    }
                    continue;
                }
                for (index, row) in rows.iter().enumerate() {
                    if index == 0 && enabled {
                        self.push_zone_prefix(&mut batch, chunk.zone);
                    }
                    batch.styled_row(row)?;
                    if index + 1 == rows.len() && enabled {
                        self.push_zone_suffix(&mut batch, chunk.zone);
                    }
                    batch.put(b"\r\n");
                }
            }
            self.sync_queued_zone_from_live();
            self.send(batch)?;
        }
        Ok(())
    }

    /// Diff a workspace frame using the same full-screen writer as temporary overlays.
    /// A temporary overlay retains foreground ownership until it closes.
    pub fn draw_workspace(
        &mut self,
        render: impl FnOnce(Rect, &mut Buffer),
    ) -> io::Result<FrameStats> {
        self.draw_workspace_with_mouse(false, render)
    }

    /// Capture the mouse for an active question in the workspace footer.
    pub fn draw_workspace_with_mouse(
        &mut self,
        mouse: bool,
        render: impl FnOnce(Rect, &mut Buffer),
    ) -> io::Result<FrameStats> {
        if self.overlay.is_some() {
            return Ok(FrameStats::default());
        }
        let Some(workspace) = self.workspace.take() else {
            return Ok(FrameStats::default());
        };
        self.overlay = Some(workspace);
        // The workspace has a status line of its own.
        let standing = self.standing.take();
        let result = self.draw_navigation_overlay(mouse, render);
        self.standing = standing;
        self.workspace = self.overlay.take();
        result
    }

    /// A preview changes only the managed viewport. Newly finished history keeps the applied theme.
    pub fn set_inline_theme(&mut self, canvas: Option<(Style, crate::theme::Rgb)>, preview: bool) {
        self.live_canvas = canvas.map(|(style, _)| style);
        if !preview {
            self.history_background = canvas.map(|(_, background)| background);
        }
    }

    /// Write the lines into the scrollback above the viewport, once. Every span is sanitized
    /// and never split on a newline. While an overlay is open or the screen is too small, the
    /// lines wait and are written when that ends.
    pub fn commit_lines(&mut self, lines: Vec<Line<'static>>) -> io::Result<()> {
        if self.closed || lines.is_empty() {
            return Ok(());
        }
        self.commit_zoned(vec![ZonedLines {
            zone: ScrollbackZone::Plain,
            lines,
        }])
    }

    /// Write lines that only the person at the terminal may see: a recording shows that rows
    /// were withheld in their place.
    pub fn commit_withheld(&mut self, chunks: Vec<ZonedLines>) -> io::Result<()> {
        if let Some(tail) = &mut self.tail {
            tail.withheld = true;
        }
        let result = self.commit_zoned(chunks);
        if let Some(tail) = &mut self.tail {
            tail.withheld = false;
        }
        result
    }

    /// Write zone-tagged chunks into the scrollback above the viewport, once.
    ///
    /// When `features.semantic_prompts` is enabled and the terminal is inline, wraps prompt chunks
    /// in `OSC 133;A`/`B`, opens `OSC 133;C` once per turn, and closes with `OSC 133;D;<exit>` on
    /// [`ScrollbackZone::OutputEnd`]. While an overlay or workspace owns the screen, no `OSC 133`
    /// bytes are written; chunks queue in order until the inline screen returns.
    pub fn commit_zoned(&mut self, chunks: Vec<ZonedLines>) -> io::Result<()> {
        if self.closed || chunks.is_empty() {
            return Ok(());
        }
        let mut prepared = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            let mut lines: Vec<Line<'static>> =
                chunk.lines.into_iter().map(sanitize_line).collect();
            if let Some(background) = self.history_background {
                for line in &mut lines {
                    crate::theme::native_history_line(line, background);
                }
            }
            if lines.is_empty() && !matches!(chunk.zone, ScrollbackZone::OutputEnd { .. }) {
                continue;
            }
            prepared.push(ZonedLines {
                zone: chunk.zone,
                lines,
            });
        }
        if prepared.is_empty() {
            return Ok(());
        }
        if self.released || self.overlay.is_some() || self.workspace.is_some() || !self.placed {
            for chunk in &prepared {
                self.advance_queued_zone(chunk.zone, !chunk.lines.is_empty());
                if let Some(tail) = &mut self.tail {
                    tail.waits(&chunk.lines);
                }
            }
            self.queued.extend(prepared);
            return Ok(());
        }
        let wrapped: Vec<ZonedLines> = prepared
            .into_iter()
            .map(|chunk| ZonedLines {
                zone: chunk.zone,
                lines: if chunk.lines.is_empty() {
                    Vec::new()
                } else {
                    wrap_lines(chunk.lines, self.cols)
                },
            })
            .collect();
        let has_rows = wrapped.iter().any(|chunk| !chunk.lines.is_empty());
        if !has_rows {
            for chunk in wrapped {
                if let ScrollbackZone::OutputEnd { exit_code } = chunk.zone {
                    self.finish_output_zone(exit_code)?;
                }
            }
            return Ok(());
        }
        if let Some(tail) = &mut self.tail {
            for chunk in &wrapped {
                tail.wrote(&chunk.lines);
            }
        }
        let mut batch = self.begin();
        self.sync_on(&mut batch);
        self.insert_zoned_chunks(&mut batch, &wrapped)?;
        self.park(&mut batch);
        self.sync_off(&mut batch);
        self.send(batch).map(drop)
    }

    /// Close any open `OSC 133;C` output zone (or emit a zero-row `C`/`D` pair for a pending
    /// prompt) without adding rows or redrawing the live region. Queues in O(1) while covered by
    /// an overlay or workspace.
    pub fn finish_output_zone(&mut self, exit_code: u8) -> io::Result<()> {
        self.in_turn = false;
        if self.closed || !self.features.semantic_prompts {
            return Ok(());
        }
        if self.released || self.overlay.is_some() || self.workspace.is_some() || !self.placed {
            if self.queued_output_zone_open {
                if let Some(last) = self.queued.last_mut()
                    && last.zone == ScrollbackZone::Output
                {
                    last.zone = ScrollbackZone::OutputEnd { exit_code };
                } else {
                    self.queued.push(ZonedLines {
                        zone: ScrollbackZone::OutputEnd { exit_code },
                        lines: Vec::new(),
                    });
                }
                self.queued_output_zone_open = false;
                self.queued_prompt_pending = false;
            } else if self.queued_prompt_pending {
                self.queued.push(ZonedLines {
                    zone: ScrollbackZone::OutputEnd { exit_code },
                    lines: Vec::new(),
                });
                self.queued_prompt_pending = false;
            }
            return Ok(());
        }
        if !self.output_zone_open && !self.prompt_pending {
            return Ok(());
        }
        let Some(prior_zone) = self.link.begin_zone_write() else {
            self.output_zone_open = false;
            self.prompt_pending = false;
            self.sync_queued_zone_from_live();
            return Ok(());
        };
        if prior_zone == ZONE_NONE {
            let _ = self.link.end_zone_write(ZONE_NONE);
            self.output_zone_open = false;
            self.prompt_pending = false;
            self.sync_queued_zone_from_live();
            return Ok(());
        }
        let mut guard = ZoneWriteGuard::new(&self.link, &mut self.out, prior_zone);
        let mut batch = Batch::default();
        batch.end_output(prior_zone == ZONE_PROMPT_PENDING, exit_code);
        #[cfg(test)]
        if let Some(hook) = self.before_finish_write.take() {
            hook();
        }
        let result = guard.write_batch(&batch);
        self.output_zone_open = guard.zone == ZONE_OUTPUT_OPEN;
        self.prompt_pending = guard.zone == ZONE_PROMPT_PENDING;
        drop(guard);
        self.sync_queued_zone_from_live();
        result
    }

    fn sync_queued_zone_from_live(&mut self) {
        if self.queued.is_empty() {
            self.queued_output_zone_open = self.output_zone_open;
            self.queued_prompt_pending = self.prompt_pending;
        }
    }

    fn advance_queued_zone(&mut self, zone: ScrollbackZone, has_lines: bool) {
        match zone {
            ScrollbackZone::Plain => {}
            ScrollbackZone::Prompt => {
                if has_lines {
                    self.queued_output_zone_open = false;
                    self.queued_prompt_pending = true;
                }
            }
            ScrollbackZone::Output => {
                if has_lines {
                    self.queued_output_zone_open = true;
                    self.queued_prompt_pending = false;
                }
            }
            ScrollbackZone::OutputEnd { .. } => {
                self.queued_output_zone_open = false;
                self.queued_prompt_pending = false;
            }
        }
    }

    fn push_empty_output_end(&mut self, batch: &mut Batch, exit_code: u8) {
        if self.output_zone_open || self.prompt_pending {
            batch.end_output(!self.output_zone_open, exit_code);
            self.output_zone_open = false;
            self.prompt_pending = false;
        }
    }

    fn push_zone_prefix(&mut self, batch: &mut Batch, zone: ScrollbackZone) {
        match zone {
            ScrollbackZone::Plain => {}
            ScrollbackZone::Prompt => {
                self.push_empty_output_end(batch, 0);
                batch.put(OSC133_PROMPT_START);
            }
            ScrollbackZone::Output | ScrollbackZone::OutputEnd { .. } => {
                if !self.output_zone_open {
                    batch.put(OSC133_OUTPUT_START);
                    batch.mark(Mark::ZoneOutputOpen);
                    self.output_zone_open = true;
                }
                self.prompt_pending = false;
            }
        }
    }

    fn push_zone_suffix(&mut self, batch: &mut Batch, zone: ScrollbackZone) {
        match zone {
            ScrollbackZone::Plain | ScrollbackZone::Output => {}
            ScrollbackZone::Prompt => {
                batch.put(OSC133_PROMPT_END);
                batch.mark(Mark::ZonePromptPending);
                self.prompt_pending = true;
            }
            ScrollbackZone::OutputEnd { exit_code } => {
                if self.output_zone_open {
                    batch.end_output(false, exit_code);
                    self.output_zone_open = false;
                }
                self.prompt_pending = false;
            }
        }
    }

    /// Redraw the live region, writing only the cells that changed. Nothing changed, nothing
    /// written.
    pub fn draw_live(&mut self, view: &LiveView<'_>) -> io::Result<FrameStats> {
        self.draw_live_with_mouse(view, false)
    }

    /// An inline question uses real screen coordinates for its pointer targets.
    pub fn draw_live_with_mouse(
        &mut self,
        view: &LiveView<'_>,
        mouse: bool,
    ) -> io::Result<FrameStats> {
        if self.closed || self.released || self.overlay.is_some() || self.workspace.is_some() {
            return Ok(FrameStats::default());
        }
        self.set_mouse(mouse && self.placed)?;
        if !self.placed {
            return Ok(FrameStats::default());
        }
        let rects = view.layout(self.cols, max_live_height(self.rows));
        let wanted = rects
            .iter()
            .fold(0u16, |sum, rect| sum.saturating_add(rect.height))
            .max(1);
        let area = Rect::new(0, 0, self.cols, wanted);
        let mut frame = std::mem::take(&mut self.spare);
        if frame.area == area {
            frame.reset();
        } else {
            frame = Buffer::empty(area);
        }
        let mut gap = None;
        for (section, rect) in view.sections.iter().zip(&rects) {
            if rect.height > 0 {
                if section.is_composer_gap() {
                    gap = Some((section, *rect));
                } else {
                    section.render(*rect, &mut frame);
                }
            }
        }
        if let Some(canvas) = self.live_canvas {
            for cell in &mut frame.content {
                if cell.bg == Color::Reset {
                    cell.bg = canvas.bg.unwrap_or(Color::Reset);
                }
                if cell.fg == Color::Reset {
                    cell.fg = canvas.fg.unwrap_or(Color::Reset);
                }
            }
        }
        // Clear the spacer after the contrast fill so it keeps the terminal background.
        if let Some((section, rect)) = gap {
            section.render(rect, &mut frame);
        }
        let resized = wanted != self.height || self.previous.area != area;
        let reanchor = mouse && !self.anchored;
        if !resized && !self.repaint && !reanchor && frame == self.previous {
            self.spare = frame;
            return Ok(FrameStats::default());
        }

        let mut batch = self.begin();
        self.sync_on(&mut batch);
        if reanchor {
            // Resize preserves the parked cursor but its absolute row depends on the
            // emulator. Only the opt-in pointer pane needs an exact address. Clear the
            // old live area from that cursor and reserve fresh rows below the history.
            Self::clear_at_cursor(&mut batch);
            self.height = wanted;
            self.place_at_bottom(&mut batch);
            self.park(&mut batch);
        } else if resized {
            let growing = wanted > self.height;
            self.height = wanted;
            if growing {
                self.make_room(&mut batch);
            }
            self.repaint = true;
            self.clear = true;
        }
        if self.clear {
            self.clear_from_top_relative(&mut batch);
        }
        let changed = if self.repaint {
            Buffer::empty(area).diff(&frame)
        } else {
            self.previous.diff(&frame)
        };
        self.write_cells(&mut batch, changed.into_iter())?;
        self.park(&mut batch);
        self.sync_off(&mut batch);
        self.spare = std::mem::replace(&mut self.previous, frame);
        self.repaint = false;
        self.clear = false;
        let bytes = self.send(batch)?;
        self.frame_revision = self.frame_revision.wrapping_add(1);
        Ok(FrameStats {
            drew: bytes > 0,
            bytes,
        })
    }

    /// Follow a size change without asking the terminal where the cursor went, and without
    /// assuming how the terminal rearranged its screen.
    ///
    /// Terminals differ: some pull rows back from scrollback on a grow, some add blank rows;
    /// some wrap long rows on a narrowing, some cut them. All keep the cursor on its cell, and
    /// the cursor is parked on the viewport's first row. So this clears from the cursor's row
    /// down, makes room for the live region below it with newlines, and leaves the painting to
    /// the caller's next `draw_live`. Rows above the cursor are history and are never cleared.
    /// The row arithmetic that follows only keeps `viewport` close for the common terminals.
    pub fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        if self.closed || (cols, rows) == (self.cols, self.rows) {
            return Ok(());
        }
        if let Some(tail) = &mut self.tail {
            tail.resize(rows);
        }
        if self.released {
            self.cols = cols;
            self.rows = rows;
            self.placed = false;
            self.forget_frames();
            return Ok(());
        }
        if !self.placed {
            self.cols = cols;
            self.rows = rows;
            self.forget_frames();
            if rows >= 3 && self.overlay.is_none() && self.workspace.is_none() {
                let mut batch = self.begin();
                self.sync_on(&mut batch);
                self.place_at_bottom(&mut batch);
                self.write_queue(&mut batch)?;
                self.park(&mut batch);
                self.sync_off(&mut batch);
                return self.send(batch).map(drop);
            }
            return Ok(());
        }

        let below = self.rows - (self.top + self.height);
        let wrapped = self.wrapped_extra(cols);
        if rows < self.rows {
            let height_pushed = (self.rows - rows).saturating_sub(below);
            if let Some(scrolled) = &mut self.scrolled {
                *scrolled = scrolled.saturating_add(u32::from(height_pushed));
            }
            self.spilled = self
                .spilled
                .saturating_add(height_pushed.saturating_sub(self.top));
            self.top -= self.top.min(height_pushed);
            self.cursor -= self.cursor.min(height_pushed);
        } else {
            let grown = rows - self.rows;
            let pulled = match &mut self.scrolled {
                Some(scrolled) => {
                    let pulled = grown.min(u16::try_from(*scrolled).unwrap_or(u16::MAX));
                    *scrolled -= u32::from(pulled);
                    pulled
                }
                None => grown,
            };
            let recovered = self.spilled.min(pulled);
            self.spilled -= recovered;
            self.top += pulled - recovered;
            self.cursor += pulled;
        }
        self.spilled = self
            .spilled
            .saturating_add(wrapped.saturating_sub(self.top));
        self.top -= self.top.min(wrapped);
        self.cursor = self.cursor.min(rows.saturating_sub(1));
        self.cols = cols;
        self.rows = rows;
        self.forget_frames();
        if rows < 3 {
            self.placed = false;
            self.update_link();
            return Ok(());
        }
        self.height = self.height.clamp(1, max_live_height(rows));
        if self.top + self.height > rows {
            self.top = rows - self.height;
        }
        self.repaint = true;
        self.clear = true;
        // The terminal kept the cursor on the viewport's first row; where that row is now is
        // not known. `top` above is only the common terminals' answer, kept for `viewport`.
        self.anchored = false;
        self.cursor = self.top;
        if self.overlay.is_some() || self.workspace.is_some() {
            self.covered_resize = true;
            self.update_link();
            return Ok(());
        }

        let mut batch = self.begin();
        self.sync_on(&mut batch);
        Self::clear_at_cursor(&mut batch);
        self.reserve(&mut batch);
        self.sync_off(&mut batch);
        self.clear = false;
        self.send(batch).map(drop)
    }

    /// Enter and clear the alternate screen. Until it closes, commits wait and the live region
    /// is not drawn.
    pub fn open_overlay(&mut self) -> io::Result<()> {
        if self.closed || self.overlay.is_some() {
            return Ok(());
        }
        let mut batch = self.begin();
        self.sync_on(&mut batch);
        if self.workspace.is_none() {
            if self.placed && !self.released {
                // No live rows stay on the main screen while it is covered, so a resize that
                // happens meanwhile has nothing of the live region to move or wrap.
                self.clear_from_top_relative(&mut batch);
            }
            batch.put(ALTERNATE_ON);
            batch.mark(Mark::OverlayOn);
        }
        batch.put(CLEAR_SCREEN);
        self.sync_off(&mut batch);
        self.overlay = Some(Overlay {
            previous: Buffer::empty(self.full_area()),
            clear: false,
            cursor: None,
        });
        self.send(batch).map(drop)
    }

    /// Render a full-screen frame and write the cells that changed.
    pub fn draw_overlay(
        &mut self,
        render: impl FnOnce(Rect, &mut Buffer),
    ) -> io::Result<FrameStats> {
        self.draw_overlay_with_cursor(|area, buffer| {
            render(area, buffer);
            None
        })
    }

    /// Render an overlay and show its insertion cursor only inside the screen bounds.
    pub fn draw_overlay_with_cursor(
        &mut self,
        render: impl FnOnce(Rect, &mut Buffer) -> Option<(u16, u16)>,
    ) -> io::Result<FrameStats> {
        self.draw_overlay_frame(false, render)
    }

    /// Present a view that accepts pointer navigation when enabled by the user.
    pub fn draw_navigation_overlay(
        &mut self,
        mouse: bool,
        render: impl FnOnce(Rect, &mut Buffer),
    ) -> io::Result<FrameStats> {
        self.draw_overlay_frame(mouse, |area, buf| {
            render(area, buf);
            None
        })
    }

    fn set_mouse(&mut self, enabled: bool) -> io::Result<()> {
        if self.mouse == enabled {
            return Ok(());
        }
        // Cleanup must cover a partially written enable sequence.
        if enabled {
            self.link.lock().mouse = true;
        }
        self.out
            .write_all(if enabled { MOUSE_ON } else { MOUSE_OFF })?;
        self.out.flush()?;
        self.mouse = enabled;
        self.link.lock().mouse = enabled;
        Ok(())
    }

    fn draw_overlay_frame(
        &mut self,
        mouse: bool,
        render: impl FnOnce(Rect, &mut Buffer) -> Option<(u16, u16)>,
    ) -> io::Result<FrameStats> {
        if self.closed || self.released {
            return Ok(FrameStats::default());
        }
        if self.overlay.is_some() {
            self.set_mouse(mouse)?;
        }
        let Some(mut overlay) = self.overlay.take() else {
            return Ok(FrameStats::default());
        };
        let area = self.full_area();
        let view = self.view_area();
        let mut frame = Buffer::empty(view);
        let cursor = render(view, &mut frame).filter(|&(x, y)| view.contains((x, y).into()));
        if let Some(row) = &self.standing {
            frame.resize(area);
            let y = area.bottom().saturating_sub(1);
            for x in 0..area.width {
                frame[(x, y)] = row.cell((x, 0)).cloned().unwrap_or_default();
            }
        }
        if overlay.previous.area != area {
            overlay.previous = Buffer::empty(area);
            overlay.clear = true;
        }
        if !overlay.clear && frame == overlay.previous && cursor == overlay.cursor {
            self.overlay = Some(overlay);
            return Ok(FrameStats::default());
        }

        let mut batch = self.begin();
        self.sync_on(&mut batch);
        if overlay.clear {
            batch.put(CLEAR_SCREEN);
        }
        let blank;
        let base = if overlay.clear {
            blank = Buffer::empty(area);
            &blank
        } else {
            &overlay.previous
        };
        let drawn = CrosstermBackend::new(&mut batch.bytes).draw(base.diff(&frame).into_iter());
        let positioned = match cursor {
            Some((x, y)) => {
                let result = CrosstermBackend::new(&mut batch.bytes).set_cursor_position((x, y));
                batch.put(SHOW_CURSOR);
                result
            }
            None => {
                batch.put(HIDE_CURSOR);
                Ok(())
            }
        };
        self.sync_off(&mut batch);
        overlay.previous = frame;
        overlay.clear = false;
        overlay.cursor = cursor;
        self.overlay = Some(overlay);
        drawn?;
        positioned?;
        let bytes = self.send(batch)?;
        self.frame_revision = self.frame_revision.wrapping_add(1);
        Ok(FrameStats {
            drew: bytes > 0,
            bytes,
        })
    }

    /// Leave the alternate screen, clear the live region, write the lines that waited, and
    /// leave the live region for the caller's next `draw_live` to paint.
    pub fn close_overlay(&mut self) -> io::Result<()> {
        if self.closed || self.overlay.is_none() {
            return Ok(());
        }
        self.set_mouse(false)?;
        self.overlay = None;
        if let Some(workspace) = &mut self.workspace {
            workspace.clear = true;
            return Ok(());
        }
        let mut batch = self.begin();
        self.sync_on(&mut batch);
        batch.put(HIDE_CURSOR);
        batch.put(ALTERNATE_OFF);
        batch.mark(Mark::OverlayOff);
        if self.placed && !self.covered_resize {
            if self.anchored {
                self.clear_from_top_absolute(&mut batch);
            } else {
                // Leaving the alternate screen put the cursor back on the viewport's first row.
                self.cursor = self.top;
                Self::clear_at_cursor(&mut batch);
                self.reserve(&mut batch);
            }
            self.write_queue(&mut batch)?;
        } else if self.rows >= 3 {
            // The main screen changed size while it was covered: nothing says where history
            // ends now, so take the bottom rows and scroll what is there into history.
            self.place_at_bottom(&mut batch);
            self.write_queue(&mut batch)?;
        }
        self.covered_resize = false;
        self.park(&mut batch);
        self.sync_off(&mut batch);
        self.forget_frames();
        self.repaint = true;
        self.clear = false;
        self.send(batch).map(drop)
    }

    /// Undo every mode this terminal set, once. Later calls, and any call after the link has
    /// restored, write nothing.
    pub fn restore(&mut self) -> io::Result<()> {
        if self.workspace.is_some() {
            self.close_overlay()?;
            self.leave_workspace()?;
        }
        self.closed = true;
        self.output_zone_open = false;
        self.prompt_pending = false;
        self.queued_output_zone_open = false;
        self.queued_prompt_pending = false;
        self.link.restore_into(&mut self.out).map(drop)
    }

    /// Height 0 while the screen is too small.
    pub fn viewport(&self) -> Rect {
        if self.placed {
            Rect::new(0, self.top, self.cols, self.height)
        } else {
            Rect::new(0, 0, self.cols, 0)
        }
    }

    /// The area an open full-screen view draws in: the screen, less the standing row.
    pub fn screen_area(&self) -> Rect {
        if self.overlay.is_some() {
            self.view_area()
        } else {
            self.full_area()
        }
    }

    fn full_area(&self) -> Rect {
        Rect::new(0, 0, self.cols, self.rows)
    }

    /// A screen of one or two rows gives none away: there the standing row covers the last one.
    fn view_area(&self) -> Rect {
        Rect::new(0, 0, self.cols, self.view_rows(self.rows))
    }

    /// The rows a full-screen view has on a screen of `rows` rows.
    pub fn view_rows(&self, rows: u16) -> u16 {
        rows - u16::from(self.standing.is_some() && rows >= 3)
    }

    /// Keep `row` below every full-screen view until it changes, or give the views the whole
    /// screen back. Views find it in [`Self::screen_area`]; the workspace and the inline screen
    /// have a status line and never show it. Returns whether it changed: a view that skips
    /// equal frames must then draw again.
    pub fn set_standing_row(&mut self, row: Option<Buffer>) -> bool {
        let changed = self.standing != row;
        self.standing = row;
        changed
    }

    /// The last rendered live region, workspace or temporary overlay.
    pub fn active_buffer(&self) -> &Buffer {
        self.overlay
            .as_ref()
            .or(self.workspace.as_ref())
            .map_or(&self.previous, |overlay| &overlay.previous)
    }

    /// Changes only after an actual live or overlay frame was written.
    pub fn frame_revision(&self) -> u64 {
        self.frame_revision
    }

    pub fn flight_snapshot(&self, reason: &str, withhold: bool) -> ScreenSnapshot {
        let mut screen = ScreenSnapshot {
            cols: self.cols,
            rows: self.rows,
            reason: reason.into(),
            lines: vec![String::new(); usize::from(self.rows)],
            styles: Vec::new(),
        };
        if withhold {
            if let Some(first) = screen.lines.first_mut() {
                first.push_str(flight_recorder::redact::REDACTED);
            }
            return screen;
        }
        let buffer = self.active_buffer();
        let top = if self.overlay.is_some() || self.workspace.is_some() {
            0
        } else {
            self.viewport().y
        };
        for y in 0..buffer.area.height.min(self.rows.saturating_sub(top)) {
            let row = top + y;
            let line = &mut screen.lines[usize::from(row)];
            let mut col = 0;
            while col < buffer.area.width {
                let cell = &buffer[(buffer.area.x + col, buffer.area.y + y)];
                let symbol = cell.symbol();
                let width = symbol.cell_width().max(1).min(buffer.area.width - col);
                line.extend(symbol.chars().filter(|ch| !ch.is_control()));
                let foreground = cell_rgb(cell.fg, [255, 255, 255]);
                let background = cell_rgb(cell.bg, [0, 0, 0]);
                let bold = cell.modifier.contains(Modifier::BOLD);
                if let Some(run) = screen.styles.last_mut()
                    && run.row == row
                    && run.foreground == foreground
                    && run.background == background
                    && run.bold == bold
                {
                    run.width += width;
                } else {
                    screen.styles.push(CellStyle {
                        col,
                        row,
                        width,
                        foreground,
                        background,
                        bold,
                    });
                }
                col += width;
            }
            line.truncate(line.trim_end().len());
        }
        screen
    }

    /// What a recording may show of the screen as it is now: the last drawn frame, and above
    /// the live region the finished rows.
    pub fn cast_screen(&self, withhold: bool) -> CastScreen {
        let snapshot = self.flight_snapshot("frame", withhold);
        let hidden = withhold || flight_lines_sensitive(&snapshot.lines);
        let screen = CastScreen {
            cols: snapshot.cols,
            rows: snapshot.rows,
            lines: snapshot.lines,
            hidden,
        };
        let covered = self.overlay.is_some() || self.workspace.is_some() || !self.placed;
        match &self.tail {
            Some(tail) if !hidden && !covered => {
                screen.with_history(tail.visible(self.top, self.cols))
            }
            _ => screen,
        }
    }

    /// After a size change no earlier frame can be diffed against.
    fn forget_frames(&mut self) {
        self.previous = Buffer::empty(Rect::new(0, 0, self.cols, 0));
        self.spare = Buffer::default();
        let screen = self.full_area();
        if let Some(overlay) = &mut self.overlay {
            overlay.previous = Buffer::empty(screen);
            overlay.clear = true;
        }
        if let Some(workspace) = &mut self.workspace {
            workspace.previous = Buffer::empty(screen);
            workspace.clear = true;
        }
    }

    /// A new batch, starting with the recovery bytes when the last write failed.
    fn begin(&mut self) -> Batch {
        let mut batch = Batch::default();
        if self.dirty {
            if self.link.lock().in_sync {
                batch.put(SYNC_END);
                batch.mark(Mark::SyncOff);
            }
            batch.put(RESET_REGION);
            batch.put(RESET_STYLE);
            if self.anchored || !self.placed || self.overlay.is_some() || self.workspace.is_some() {
                batch.move_to(0, self.cursor);
            } else {
                // Neither the cursor nor the viewport's row is known: take the bottom rows.
                batch.move_to(0, self.rows - 1);
                for _ in 0..self.height {
                    batch.put(b"\n");
                }
                self.top = self.rows - self.height;
                self.cursor = self.rows - 1;
                self.anchored = true;
            }
            batch.mark(Mark::Recovered);
        }
        batch
    }

    fn sync_on(&self, batch: &mut Batch) {
        if self.caps.synchronized_output {
            batch.put(SYNC_BEGIN);
            batch.mark(Mark::SyncOn);
        }
    }

    fn sync_off(&self, batch: &mut Batch) {
        if self.caps.synchronized_output {
            batch.put(SYNC_END);
            batch.mark(Mark::SyncOff);
        }
    }

    /// Put the hidden cursor on column 0 of the viewport's first row.
    fn park(&mut self, batch: &mut Batch) {
        if self.placed {
            self.go(batch, 0, self.top);
        }
    }

    /// Clear from the cursor's row to the end of the screen without knowing which row it is.
    /// The erase starts one row down, so it never starts at the origin (tmux would save the
    /// screen to history), and the saved cursor brings it back even from the last row.
    fn clear_at_cursor(batch: &mut Batch) {
        batch.put(b"\r");
        batch.put(CLEAR_LINE);
        batch.put(b"\x1b7\x1b[B");
        batch.put(CLEAR_BELOW);
        batch.put(b"\x1b8");
    }

    /// Make sure `height` rows exist from the cursor's row down: a newline at the last row
    /// scrolls history up, anywhere else it only moves. The cursor ends where it started.
    fn reserve(&self, batch: &mut Batch) {
        if self.height > 1 {
            for _ in 1..self.height {
                batch.put(b"\n");
            }
            batch.put(format!("\x1b[{}A", self.height - 1).as_bytes());
        }
    }

    /// Move to the row and column relative to the cursor's row.
    fn go(&mut self, batch: &mut Batch, column: u16, row: u16) {
        if row < self.cursor {
            batch.put(format!("\x1b[{}A", self.cursor - row).as_bytes());
        } else if row > self.cursor {
            batch.put(format!("\x1b[{}B", row - self.cursor).as_bytes());
        }
        if column == 0 {
            batch.put(b"\r");
        } else {
            batch.put(format!("\x1b[{}G", u32::from(column) + 1).as_bytes());
        }
        self.cursor = row;
    }

    /// Move to the row and column by absolute address.
    fn jump(&mut self, batch: &mut Batch, column: u16, row: u16) {
        batch.move_to(column, row);
        self.cursor = row;
    }

    /// Extra rows the last drawn live frame wraps into when the screen narrows to `cols`.
    fn wrapped_extra(&self, cols: u16) -> u16 {
        if cols == 0 || cols >= self.cols {
            return 0;
        }
        let area = self.previous.area;
        let height = area.height.min(self.height);
        let mut extra: u16 = 0;
        for y in 0..height {
            let last = (0..area.width)
                .rev()
                .find(|&x| self.previous[(x, y)] != ratatui::buffer::Cell::EMPTY)
                .map_or(0, |x| x + 1);
            if last > cols {
                extra = extra.saturating_add((last - 1) / cols);
            }
        }
        extra
    }

    // tmux saves the visible screen to history when erase-below starts at the origin.
    fn clear_from_top_relative(&mut self, batch: &mut Batch) {
        self.go(batch, 0, self.top);
        if !self.anchored {
            Self::clear_at_cursor(batch);
        } else if self.top == 0 {
            batch.put(CLEAR_LINE);
            if self.rows > 1 {
                self.go(batch, 0, 1);
                batch.put(CLEAR_BELOW);
                self.go(batch, 0, 0);
            }
        } else {
            batch.put(CLEAR_BELOW);
        }
    }

    fn clear_from_top_absolute(&mut self, batch: &mut Batch) {
        self.jump(batch, 0, self.top);
        if self.top == 0 {
            batch.put(CLEAR_LINE);
            if self.rows > 1 {
                self.jump(batch, 0, 1);
                batch.put(CLEAR_BELOW);
                self.jump(batch, 0, 0);
            }
        } else {
            batch.put(CLEAR_BELOW);
        }
    }

    /// A newline at column 0; at the last row it scrolls the screen.
    fn newline(&mut self, batch: &mut Batch) {
        batch.put(b"\r\n");
        if self.rows > 0
            && self.cursor >= self.rows - 1
            && let Some(scrolled) = &mut self.scrolled
        {
            *scrolled = scrolled.saturating_add(1);
        }
        self.cursor = (self.cursor + 1).min(self.rows.saturating_sub(1));
    }

    /// Write cells at their viewport positions, moving relative to the cursor.
    fn write_cells<'a>(
        &mut self,
        batch: &mut Batch,
        cells: impl Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
    ) -> io::Result<()> {
        let mut at: Option<(u16, u16)> = None;
        let mut current: Option<Style> = None;
        for (x, y, cell) in cells {
            if at != Some((x, y)) {
                self.go(batch, x, self.top + y);
            }
            let style = cell_style(cell);
            if current != Some(style) {
                batch.put(RESET_STYLE);
                if style != Style::default() {
                    queue!(batch.bytes, SetStyle(style.into_crossterm()))?;
                }
                current = Some(style);
            }
            batch.put(cell.symbol().as_bytes());
            at = Some((x + cell.symbol().cell_width().max(1), y));
        }
        if current.is_some() {
            batch.put(RESET_STYLE);
        }
        Ok(())
    }

    /// Write the last live frame again, row by row below the cursor, with newlines.
    fn repaint_live_rows(&mut self, batch: &mut Batch) -> io::Result<()> {
        let frame = std::mem::replace(&mut self.previous, Buffer::empty(Rect::default()));
        let area = frame.area;
        for y in 0..self.height {
            self.newline(batch);
            if y >= area.height {
                continue;
            }
            let last = (0..area.width)
                .rev()
                .find(|&x| frame[(x, y)] != ratatui::buffer::Cell::EMPTY)
                .map_or(0, |x| x + 1);
            let mut style: Option<Style> = None;
            let mut x = 0;
            while x < last {
                let cell = &frame[(x, y)];
                let wanted = cell_style(cell);
                if style != Some(wanted) {
                    batch.put(RESET_STYLE);
                    if wanted != Style::default() {
                        queue!(batch.bytes, SetStyle(wanted.into_crossterm()))?;
                    }
                    style = Some(wanted);
                }
                batch.put(cell.symbol().as_bytes());
                x += cell.symbol().cell_width().max(1);
            }
            batch.put(RESET_STYLE);
        }
        self.previous = frame;
        Ok(())
    }

    /// Make the viewport fit below its top by scrolling the whole screen up with newlines at
    /// the last row. Content above moves into scrollback; nothing is erased.
    fn make_room(&mut self, batch: &mut Batch) {
        if !self.anchored {
            self.go(batch, 0, self.top);
            for _ in 1..self.height {
                batch.put(b"\n");
            }
            if self.top + self.height > self.rows {
                let room = self.top + self.height - self.rows;
                if let Some(scrolled) = &mut self.scrolled {
                    *scrolled = scrolled.saturating_add(u32::from(room));
                }
                self.top = self.rows - self.height;
            }
            self.cursor = self.top + self.height - 1;
            return;
        }
        if self.top + self.height > self.rows {
            let room = self.top + self.height - self.rows;
            if let Some(scrolled) = &mut self.scrolled {
                *scrolled = scrolled.saturating_add(u32::from(room));
            }
            self.go(batch, 0, self.rows - 1);
            for _ in 0..room {
                batch.put(b"\n");
            }
            self.top = self.rows - self.height;
        }
    }

    /// Place the viewport at the bottom of a screen that has just become big enough.
    fn place_at_bottom(&mut self, batch: &mut Batch) {
        if let Some(tail) = &mut self.tail {
            // The rows from the old top down are blank and scroll up with the history.
            tail.wrote_unknown(self.rows - self.top.min(self.rows));
        }
        self.height = self.height.clamp(1, max_live_height(self.rows));
        if let Some(scrolled) = &mut self.scrolled {
            *scrolled = scrolled.saturating_add(u32::from(self.height));
        }
        self.jump(batch, 0, self.rows - 1);
        for _ in 0..self.height {
            batch.put(b"\n");
        }
        self.top = self.rows - self.height;
        self.placed = true;
        self.anchored = true;
        self.repaint = true;
        self.clear = true;
    }

    /// Write the lines that waited, once, in order.
    fn write_queue(&mut self, batch: &mut Batch) -> io::Result<()> {
        let chunks = std::mem::take(&mut self.queued);
        if chunks.is_empty() {
            return Ok(());
        }
        let wrapped: Vec<ZonedLines> = chunks
            .into_iter()
            .map(|chunk| ZonedLines {
                zone: chunk.zone,
                lines: if chunk.lines.is_empty() {
                    Vec::new()
                } else {
                    wrap_lines(chunk.lines, self.cols)
                },
            })
            .collect();
        if let Some(tail) = &mut self.tail {
            tail.wrote_waiting(self.cols);
        }
        self.insert_zoned_chunks(batch, &wrapped)?;
        self.sync_queued_zone_from_live();
        Ok(())
    }

    /// The insertion itself, relative to the cursor: from the viewport's top row, clear the
    /// live region, write each chunk's rows with any enabled `OSC 133` zone markers (a newline
    /// at the last row scrolls the oldest row into scrollback), then write the live rows again
    /// below them.
    fn insert_zoned_chunks(&mut self, batch: &mut Batch, chunks: &[ZonedLines]) -> io::Result<()> {
        let total_rows: usize = chunks.iter().map(|chunk| chunk.lines.len()).sum();
        let enabled = self.features.semantic_prompts;
        if total_rows == 0 {
            if enabled {
                for chunk in chunks {
                    if let ScrollbackZone::OutputEnd { exit_code } = chunk.zone {
                        self.push_empty_output_end(batch, exit_code);
                    }
                }
            }
            self.sync_queued_zone_from_live();
            return Ok(());
        }
        let count = u16::try_from(total_rows).unwrap_or(u16::MAX);
        self.spilled = 0;
        self.clear_from_top_relative(batch);
        let mut wrote_any = false;
        for chunk in chunks {
            if chunk.lines.is_empty() {
                if enabled && let ScrollbackZone::OutputEnd { exit_code } = chunk.zone {
                    self.push_empty_output_end(batch, exit_code);
                }
                continue;
            }
            for (index, row) in chunk.lines.iter().enumerate() {
                if wrote_any {
                    self.newline(batch);
                }
                batch.put(RESET_STYLE);
                batch.put(CLEAR_LINE);
                if index == 0 && enabled {
                    self.push_zone_prefix(batch, chunk.zone);
                }
                batch.styled_row(row)?;
                if index + 1 == chunk.lines.len() && enabled {
                    self.push_zone_suffix(batch, chunk.zone);
                }
                wrote_any = true;
            }
        }
        batch.put(RESET_STYLE);
        self.top = self.top.saturating_add(count).min(self.rows - self.height);
        self.sync_queued_zone_from_live();
        self.repaint_live_rows(batch)
    }

    /// Copy the viewport position into the restore link.
    fn update_link(&self) {
        let mut state = self.link.lock();
        state.top = self.top;
        state.placed = self.placed;
        state.anchored = self.anchored;
    }

    /// Write the batch. The state it planned is kept whatever happens; on an error the batch is
    /// dropped, not retried, and the next write starts by recovering.
    fn send(&mut self, batch: Batch) -> io::Result<usize> {
        let has_zone_marks = batch.marks.iter().any(|(_, mark)| mark.is_zone());
        let mut guard = if has_zone_marks {
            let Some(prior_zone) = self.link.begin_zone_write() else {
                return Ok(0);
            };
            ZoneWriteGuard::new(&self.link, &mut self.out, prior_zone)
        } else {
            if self.link.is_restore_claimed() {
                return Ok(0);
            }
            ZoneWriteGuard::untracked(&self.link, &mut self.out)
        };
        let mut result = if self.link.is_restore_claimed() {
            Ok(())
        } else {
            guard.write_batch(&batch)
        };
        // Reacquisition sends the reset and then the held output. Retry only the
        // unaccepted suffix (or the flush), never the probe or the entire queue.
        if self.released
            && result
                .as_ref()
                .is_err_and(|error| error.kind() == io::ErrorKind::WouldBlock)
            && !self.link.is_restore_claimed()
        {
            let stdout = io::stdout();
            let mut fds = [PollFd::new(&stdout, PollFlags::OUT)];
            let timeout = timespec(Duration::from_millis(250));
            if !stdout.is_terminal() || matches!(poll(&mut fds, Some(&timeout)), Ok(1)) {
                result = guard.write_batch(&batch);
            }
        }
        let written = guard.written;
        let mut recovered = false;
        {
            let mut state = self.link.lock();
            for &(at, mark) in &batch.marks {
                if at > written {
                    break;
                }
                match mark {
                    Mark::SyncOn => state.in_sync = true,
                    Mark::SyncOff => state.in_sync = false,
                    Mark::OverlayOn => state.overlay_open = true,
                    Mark::OverlayOff => state.overlay_open = false,
                    Mark::Recovered => recovered = true,
                    Mark::ZoneClosed | Mark::ZonePromptPending | Mark::ZoneOutputOpen => {}
                }
            }
            state.top = self.top;
            state.placed = self.placed;
            state.anchored = self.anchored;
        }
        drop(guard);
        if recovered {
            self.dirty = false;
        }
        match result {
            Ok(()) => Ok(written),
            Err(error) => {
                self.dirty = true;
                self.repaint = true;
                self.clear = true;
                Err(error)
            }
        }
    }
}

fn cell_rgb(color: Color, default: [u8; 3]) -> [u8; 3] {
    crate::theme::rgb_of(color).map_or(default, |rgb| [rgb.0, rgb.1, rgb.2])
}

/// Render the projection for cast playback. Redact complete rows before serializing
/// or inserting terminal controls, including credentials split at a cell wrap.
pub fn flight_cast_output(screen: &ScreenSnapshot) -> CastEvent {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(CLEAR_SCREEN);
    if flight_lines_sensitive(&screen.lines) {
        push_move(&mut bytes, 0, 0);
        bytes.extend_from_slice(flight_recorder::redact::REDACTED.as_bytes());
    } else {
        for (row, line) in (0..screen.rows).zip(&screen.lines) {
            if !line.is_empty() {
                push_move(&mut bytes, 0, row);
                bytes.extend_from_slice(line.as_bytes());
            }
        }
    }
    CastEvent::Output(String::from_utf8_lossy(&bytes).into_owned())
}

/// Emit finished transcript rows for playback even when they went directly to native history.
pub fn flight_cast_scrollback(rows: &[Line<'static>], screen_rows: u16) -> CastEvent {
    let mut lines: Vec<String> = rows
        .iter()
        .map(|row| {
            sanitize_line(row.clone())
                .spans
                .into_iter()
                .map(|span| span.content.into_owned())
                .collect()
        })
        .collect();
    if flight_lines_sensitive(&lines) {
        lines = vec![flight_recorder::redact::REDACTED.into()];
    }
    let mut bytes = Vec::new();
    push_move(&mut bytes, 0, screen_rows.saturating_sub(1));
    for line in lines {
        bytes.extend_from_slice(b"\r\n");
        bytes.extend_from_slice(line.as_bytes());
    }
    CastEvent::Output(String::from_utf8_lossy(&bytes).into_owned())
}

fn flight_lines_sensitive(lines: &[String]) -> bool {
    ["\n", ""].iter().any(|separator| {
        let text = lines.join(separator);
        flight_recorder::redact::redact_text(&text) != text
    })
}

/// The reader thread; dropping it stops and joins it.
pub struct InputThread {
    stop: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    acknowledged: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl InputThread {
    pub fn stop(self) {
        drop(self);
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }
}

impl Drop for InputThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.resume();
        let deadline = Instant::now() + Duration::from_millis(100);
        while !self.is_finished() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        if self.is_finished()
            && let Some(handle) = self.handle.take()
        {
            let _ = handle.join();
        }
    }
}

fn stdin_hung_up() -> bool {
    let stdin = io::stdin();
    if !stdin.is_terminal() {
        return true;
    }
    let fd = stdin.as_fd();
    let timeout = timespec(Duration::ZERO);
    let mut fds = [PollFd::new(&fd, PollFlags::IN)];
    match poll(&mut fds, Some(&timeout)) {
        Ok(0) => false,
        Ok(_) => fds[0]
            .revents()
            .intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL),
        Err(Errno::INTR) => false,
        Err(_) => true,
    }
}

fn buffered_input_needs_more(bytes: &[u8]) -> bool {
    let starts = bytes
        .windows(6)
        .filter(|part| *part == b"\x1b[200~")
        .count();
    let ends = bytes
        .windows(6)
        .filter(|part| *part == b"\x1b[201~")
        .count();
    if starts > ends {
        return true;
    }
    if std::str::from_utf8(bytes).is_err_and(|error| error.error_len().is_none()) {
        return true;
    }
    let Some(start) = bytes.iter().rposition(|byte| *byte == 0x1b) else {
        return false;
    };
    let tail = &bytes[start..];
    tail == b"\x1b"
        || (tail.starts_with(b"\x1b[")
            && !tail[2..].iter().any(|byte| (0x40..=0x7e).contains(byte)))
        || (tail.starts_with(b"\x1bO") && tail.len() < 3)
}

fn probe_event(event: termwiz::input::InputEvent) -> Option<crossterm::event::Event> {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use termwiz::input::{InputEvent, KeyCode as InputCode, Modifiers};
    match event {
        InputEvent::Paste(text) => Some(Event::Paste(text)),
        InputEvent::Key(key) => {
            let mut modifiers = KeyModifiers::NONE;
            for (source, target) in [
                (Modifiers::SHIFT, KeyModifiers::SHIFT),
                (Modifiers::ALT, KeyModifiers::ALT),
                (Modifiers::CTRL, KeyModifiers::CONTROL),
                (Modifiers::SUPER, KeyModifiers::SUPER),
            ] {
                if key.modifiers.contains(source) {
                    modifiers |= target;
                }
            }
            let code = match key.key {
                InputCode::Char(ch) => {
                    if ch.is_uppercase() && modifiers.is_empty() {
                        modifiers |= KeyModifiers::SHIFT;
                    }
                    KeyCode::Char(ch)
                }
                InputCode::Backspace => KeyCode::Backspace,
                InputCode::Tab if modifiers.contains(KeyModifiers::SHIFT) => KeyCode::BackTab,
                InputCode::Tab => KeyCode::Tab,
                InputCode::Enter => KeyCode::Enter,
                InputCode::Escape => KeyCode::Esc,
                InputCode::LeftArrow | InputCode::ApplicationLeftArrow => KeyCode::Left,
                InputCode::RightArrow | InputCode::ApplicationRightArrow => KeyCode::Right,
                InputCode::UpArrow | InputCode::ApplicationUpArrow => KeyCode::Up,
                InputCode::DownArrow | InputCode::ApplicationDownArrow => KeyCode::Down,
                InputCode::PageUp | InputCode::KeyPadPageUp => KeyCode::PageUp,
                InputCode::PageDown | InputCode::KeyPadPageDown => KeyCode::PageDown,
                InputCode::Home | InputCode::KeyPadHome => KeyCode::Home,
                InputCode::End | InputCode::KeyPadEnd => KeyCode::End,
                InputCode::Insert => KeyCode::Insert,
                InputCode::Delete => KeyCode::Delete,
                InputCode::Function(number) => KeyCode::F(number),
                _ => return None,
            };
            Some(Event::Key(KeyEvent::new(code, modifiers)))
        }
        _ => None,
    }
}

/// Decode CSI-u keys, including Unicode and key release events that the fallback parser does
/// not handle. Ordinary input is otherwise decoded by the same streaming fallback parser.
fn enhanced_probe_key(sequence: &[u8]) -> Option<crossterm::event::Event> {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
    let text = std::str::from_utf8(sequence.strip_prefix(b"\x1b[")?.strip_suffix(b"u")?).ok()?;
    let mut parts = text.split(';');
    let mut codes = parts.next()?.split(':');
    let number = codes.next()?.parse::<u32>().ok()?;
    let mut flags = parts.next().unwrap_or("1").split(':');
    let mask = flags.next()?.parse::<u8>().ok()?.saturating_sub(1);
    let kind = match flags.next().unwrap_or("1") {
        "2" => KeyEventKind::Repeat,
        "3" => KeyEventKind::Release,
        _ => KeyEventKind::Press,
    };
    let mut modifiers = KeyModifiers::NONE;
    for (bit, flag) in [
        (1, KeyModifiers::SHIFT),
        (2, KeyModifiers::ALT),
        (4, KeyModifiers::CONTROL),
        (8, KeyModifiers::SUPER),
        (16, KeyModifiers::HYPER),
        (32, KeyModifiers::META),
    ] {
        if mask & bit != 0 {
            modifiers |= flag;
        }
    }
    let mut state = KeyEventState::NONE;
    if mask & 64 != 0 {
        state |= KeyEventState::CAPS_LOCK;
    }
    if mask & 128 != 0 {
        state |= KeyEventState::NUM_LOCK;
    }
    if (57399..=57427).contains(&number) {
        state |= KeyEventState::KEYPAD;
    }
    let mut code = match number {
        27 => KeyCode::Esc,
        13 => KeyCode::Enter,
        9 if modifiers.contains(KeyModifiers::SHIFT) => KeyCode::BackTab,
        9 => KeyCode::Tab,
        127 => KeyCode::Backspace,
        57358 => KeyCode::CapsLock,
        57359 => KeyCode::ScrollLock,
        57360 => KeyCode::NumLock,
        57361 => KeyCode::PrintScreen,
        57362 => KeyCode::Pause,
        57363 => KeyCode::Menu,
        57376..=57398 => KeyCode::F((number - 57363) as u8),
        57399..=57408 => KeyCode::Char(char::from_digit(number - 57399, 10)?),
        57409 => KeyCode::Char('.'),
        57410 => KeyCode::Char('/'),
        57411 => KeyCode::Char('*'),
        57412 => KeyCode::Char('-'),
        57413 => KeyCode::Char('+'),
        57414 => KeyCode::Enter,
        57415 => KeyCode::Char('='),
        57416 => KeyCode::Char(','),
        57417 => KeyCode::Left,
        57418 => KeyCode::Right,
        57419 => KeyCode::Up,
        57420 => KeyCode::Down,
        57421 => KeyCode::PageUp,
        57422 => KeyCode::PageDown,
        57423 => KeyCode::Home,
        57424 => KeyCode::End,
        57425 => KeyCode::Insert,
        57426 => KeyCode::Delete,
        57427 => KeyCode::KeypadBegin,
        _ => KeyCode::Char(char::from_u32(number)?),
    };
    if modifiers.contains(KeyModifiers::SHIFT)
        && let Some(shifted) = codes
            .next()
            .and_then(|value| value.parse::<u32>().ok())
            .and_then(char::from_u32)
    {
        code = KeyCode::Char(shifted);
        modifiers.remove(KeyModifiers::SHIFT);
    }
    Some(Event::Key(KeyEvent::new_with_kind_and_state(
        code, modifiers, kind, state,
    )))
}

fn decode_probe_events(input: &[u8]) -> Vec<crossterm::event::Event> {
    let mut parser = termwiz::input::InputParser::new();
    let mut events = Vec::new();
    let mut start = 0;
    let mut at = 0;
    let mut pasting = false;
    while at < input.len() {
        if input[at..].starts_with(b"\x1b[200~") {
            pasting = true;
            at += 6;
            continue;
        }
        if input[at..].starts_with(b"\x1b[201~") {
            pasting = false;
            at += 6;
            continue;
        }
        if !pasting
            && input[at..].starts_with(b"\x1b[")
            && let Some(end) = input[at + 2..]
                .iter()
                .position(|byte| (0x40..=0x7e).contains(byte))
                .map(|end| at + 2 + end)
            && input[end] == b'u'
            && let Some(event) = enhanced_probe_key(&input[at..=end])
        {
            events.extend(
                parser
                    .parse_as_vec(&input[start..at], false)
                    .into_iter()
                    .filter_map(probe_event),
            );
            events.push(event);
            at = end + 1;
            start = at;
        } else {
            at += 1;
        }
    }
    events.extend(
        parser
            .parse_as_vec(&input[start..], false)
            .into_iter()
            .filter_map(probe_event),
    );
    events
}

pub(crate) fn push_sgr(out: &mut String, params: &str) {
    out.push_str("\x1b[");
    out.push_str(params);
    out.push('m');
}

#[cfg(test)]
mod size_watch_tests {
    use super::{LATE_REPORT, SizeWatch};
    use crossterm::event::Event;
    use std::time::Instant;

    const OLD: (u16, u16) = (80, 24);
    const NEW: (u16, u16) = (100, 30);

    fn resize((cols, rows): (u16, u16)) -> Event {
        Event::Resize(cols, rows)
    }

    #[test]
    fn a_size_nobody_reported_is_told_once() {
        let mut watch = SizeWatch::new(Some(OLD));
        let at = Instant::now();
        assert_eq!(watch.changed(Some(OLD), || Some(OLD), at), None);
        assert_eq!(watch.changed(Some(NEW), || Some(NEW), at), Some(NEW));
        assert_eq!(watch.changed(Some(NEW), || panic!("read again"), at), None);
        // The library reports it late.
        assert!(!watch.passes(&resize(NEW), at));
        // The same size again is a wish of the terminal to be drawn again.
        assert!(watch.passes(&resize(NEW), at));
    }

    #[test]
    fn a_size_the_library_reported_is_not_told_again() {
        let mut watch = SizeWatch::new(Some(OLD));
        let at = Instant::now();
        assert_eq!(watch.changed(Some(OLD), || Some(OLD), at), None);
        assert!(watch.passes(&resize(NEW), at));
        assert_eq!(watch.changed(Some(NEW), || Some(NEW), at), None);
    }

    #[test]
    fn a_size_that_cannot_be_read_changes_nothing() {
        let mut watch = SizeWatch::new(Some(OLD));
        let at = Instant::now();
        assert_eq!(watch.changed(None, || Some(NEW), at), None);
        assert_eq!(watch.changed(Some((0, 0)), || Some(NEW), at), None);
        assert_eq!(watch.changed(Some(NEW), || None, at), None);
        // It is asked for again the next time.
        assert_eq!(watch.changed(Some(NEW), || Some(NEW), at), Some(NEW));
        assert!(watch.passes(&Event::FocusGained, at));
    }

    #[test]
    fn a_change_before_the_report_of_the_last_one_waits_for_both_reports() {
        const NEXT: (u16, u16) = (101, 30);
        let mut watch = SizeWatch::new(Some(OLD));
        let at = Instant::now();
        assert_eq!(watch.changed(Some(NEW), || Some(NEW), at), Some(NEW));
        assert_eq!(watch.changed(Some(NEXT), || Some(NEXT), at), Some(NEXT));
        // The library reads the size when it looks at the signal, so both say the last one.
        assert!(!watch.passes(&resize(NEXT), at));
        assert!(!watch.passes(&resize(NEXT), at));
        assert!(watch.passes(&resize(NEXT), at));
    }

    #[test]
    fn a_late_report_is_dropped_when_the_library_was_first_with_the_next_size() {
        const NEXT: (u16, u16) = (101, 30);
        let mut watch = SizeWatch::new(Some(OLD));
        let at = Instant::now();
        assert_eq!(watch.changed(Some(NEW), || Some(NEW), at), Some(NEW));
        assert!(watch.passes(&resize(NEXT), at));
        assert!(!watch.passes(&resize(NEXT), at));
        assert_eq!(watch.changed(Some(NEXT), || Some(NEXT), at), None);
    }

    #[test]
    fn a_wish_to_be_drawn_again_counts_when_the_report_never_came() {
        let mut watch = SizeWatch::new(Some(OLD));
        let at = Instant::now();
        assert_eq!(watch.changed(Some(NEW), || Some(NEW), at), Some(NEW));
        assert!(watch.passes(&resize(NEW), at + LATE_REPORT));
    }
}

#[cfg(test)]
mod probe_input_tests {
    use super::decode_probe_events;
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

    #[test]
    fn buffered_keys_keep_modifiers_kinds_and_literal_paste() {
        let events = decode_probe_events(b"\x1b[233;5u\x1b[97;1:3u\x1b[200~\x1b[233u\x1b[201~");
        assert_eq!(
            events,
            vec![
                Event::Key(KeyEvent::new(KeyCode::Char('é'), KeyModifiers::CONTROL)),
                Event::Key(KeyEvent::new_with_kind(
                    KeyCode::Char('a'),
                    KeyModifiers::NONE,
                    KeyEventKind::Release
                )),
                Event::Paste("\x1b[233u".into()),
            ]
        );
    }
}

fn take_probe_events(stop: &AtomicBool, paused: &AtomicBool) -> Vec<crossterm::event::Event> {
    let mut input =
        std::mem::take(&mut *PROBE_INPUT.lock().unwrap_or_else(PoisonError::into_inner));
    if input.is_empty() {
        return Vec::new();
    }
    let stdin = io::stdin();
    while buffered_input_needs_more(&input)
        && !stop.load(Ordering::SeqCst)
        && !paused.load(Ordering::SeqCst)
    {
        match wait_readable(stdin.as_fd(), INPUT_POLL) {
            Ok(true) => {
                let mut byte = [0u8; 1];
                match read_some(stdin.as_fd(), &mut byte) {
                    Ok(Some(1)) => input.push(byte[0]),
                    Ok(None) => {}
                    _ => break,
                }
            }
            Ok(false) if input.last() == Some(&0x1b) => break,
            Ok(false) => {}
            Err(_) => break,
        }
    }
    if paused.load(Ordering::SeqCst) {
        PROBE_INPUT
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .splice(0..0, input);
        return Vec::new();
    }
    decode_probe_events(&input)
}

/// Sees a change of the window's size that the event library did not report.
///
/// The library reads keys and the signal for a new size from one wait, and it returns with the
/// first of them. The other one can then stay unread until something else happens. So the reader
/// compares the size itself each time it wakes, which costs one call to the system.
struct SizeWatch {
    /// What the terminal said last.
    seen: Option<(u16, u16)>,
    /// What the application was told last.
    told: Option<(u16, u16)>,
    /// Set when the application was told a size before the library reported it.
    ahead: Option<Ahead>,
}

/// Reports of the library that are still to come for sizes the application knows already.
struct Ahead {
    size: (u16, u16),
    /// A second change can come before the report of the first one, and each brings its own.
    reports: u32,
    until: Instant,
}

/// How long after a change its report is still taken for a late one. The system can deliver the
/// signal late on a busy machine. After that the same size again is a wish of the terminal to be
/// drawn again.
const LATE_REPORT: Duration = Duration::from_secs(1);

impl SizeWatch {
    fn new(told: Option<(u16, u16)>) -> Self {
        Self {
            seen: None,
            told,
            ahead: None,
        }
    }

    /// The size to tell when the terminal has `now`. `read` asks for the size in the way the
    /// rest of the application does, and only when something changed.
    fn changed(
        &mut self,
        now: Option<(u16, u16)>,
        read: impl FnOnce() -> Option<(u16, u16)>,
        at: Instant,
    ) -> Option<(u16, u16)> {
        let now = now.filter(|(cols, rows)| *cols > 0 && *rows > 0)?;
        if self.seen == Some(now) {
            return None;
        }
        let size = read().filter(|(cols, rows)| *cols > 0 && *rows > 0)?;
        self.seen = Some(now);
        if self.told.replace(size) == Some(size) {
            return None;
        }
        let before = self
            .ahead
            .as_ref()
            .filter(|ahead| at < ahead.until)
            .map_or(0, |ahead| ahead.reports);
        self.ahead = Some(Ahead {
            size,
            reports: before + 1,
            until: at + LATE_REPORT,
        });
        Some(size)
    }

    /// Whether an event of the library goes on. A new size does once.
    fn passes(&mut self, event: &crossterm::event::Event, at: Instant) -> bool {
        let crossterm::event::Event::Resize(cols, rows) = event else {
            return true;
        };
        let size = (*cols, *rows);
        self.told = Some(size);
        let Some(ahead) = self.ahead.as_mut().filter(|ahead| at < ahead.until) else {
            return true;
        };
        if ahead.size != size {
            // The library was first this time. What is still to come says this size too.
            ahead.size = size;
            return true;
        }
        let is_late = ahead.reports > 0;
        ahead.reports = ahead.reports.saturating_sub(1);
        !is_late
    }
}

/// The size of the terminal that the keys come from.
fn input_size() -> Option<(u16, u16)> {
    let size = rustix::termios::tcgetwinsize(io::stdin()).ok()?;
    Some((size.ws_col, size.ws_row))
}

/// Wait until the terminal has something to read. A signal ends the wait early: it can be the one
/// for a new size.
fn input_waits(timeout: Duration) -> io::Result<bool> {
    let stdin = io::stdin();
    let fd = stdin.as_fd();
    let mut fds = [PollFd::new(&fd, PollFlags::IN)];
    match poll(&mut fds, Some(&timespec(timeout))) {
        Ok(0) | Err(Errno::INTR) => Ok(false),
        Ok(_) => Ok(true),
        Err(error) => Err(error.into()),
    }
}

/// Whether to ask the event library though nothing is there to read. `quiet` counts the looks
/// since its last event. It can still hold events of its last read, and one look can end before
/// it has seen them. A signal for the size that did not change, with which a terminal asks to be
/// drawn again, reaches only the library, so it is asked now and then too.
const fn asks_library(quiet: u32) -> bool {
    quiet < 3 || quiet.is_multiple_of(10)
}

/// Start the key reader. `None` when standard input is not a terminal. The closure
/// returns false to stop the thread.
pub fn spawn_input<F>(forward: F) -> Option<InputThread>
where
    F: FnMut(crossterm::event::Event) -> bool + Send + 'static,
{
    spawn_input_at(terminal_size().ok(), forward)
}

/// [`spawn_input`] for an application that was laid out for `size`. A size that changed since
/// then is the first event.
pub fn spawn_input_at<F>(size: Option<(u16, u16)>, mut forward: F) -> Option<InputThread>
where
    F: FnMut(crossterm::event::Event) -> bool + Send + 'static,
{
    if !io::stdin().is_terminal() {
        return None;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicBool::new(false));
    let paused = Arc::new(AtomicBool::new(false));
    let acknowledged = Arc::new(AtomicBool::new(false));
    let handle = {
        let stop = Arc::clone(&stop);
        let finished = Arc::clone(&finished);
        let paused = Arc::clone(&paused);
        let acknowledged = Arc::clone(&acknowledged);
        thread::spawn(move || {
            let mut watch = SizeWatch::new(size);
            let mut quiet = 0_u32;
            while !stop.load(Ordering::SeqCst) {
                if paused.load(Ordering::SeqCst) {
                    acknowledged.store(true, Ordering::SeqCst);
                    thread::park();
                    quiet = 0;
                    continue;
                }
                acknowledged.store(false, Ordering::SeqCst);
                for event in take_probe_events(&stop, &paused) {
                    if !forward(event) {
                        finished.store(true, Ordering::SeqCst);
                        return;
                    }
                }
                if stdin_hung_up() {
                    break;
                }
                if let Some((cols, rows)) =
                    watch.changed(input_size(), || terminal_size().ok(), Instant::now())
                    && !forward(crossterm::event::Event::Resize(cols, rows))
                {
                    break;
                }
                // One read can bring several events, so the next look after an event is at once.
                let wait = if quiet == 0 {
                    Duration::ZERO
                } else {
                    INPUT_POLL
                };
                let Ok(has_input) = input_waits(wait) else {
                    break;
                };
                if !has_input && !asks_library(quiet) {
                    quiet = quiet.saturating_add(1);
                    continue;
                }
                match crossterm::event::poll(LIBRARY_LOOK) {
                    Ok(true) => match crossterm::event::read() {
                        Ok(event) => {
                            quiet = 0;
                            if watch.passes(&event, Instant::now()) && !forward(event) {
                                break;
                            }
                        }
                        Err(_) => break,
                    },
                    Ok(false) => quiet = quiet.saturating_add(1),
                    Err(_) => break,
                }
            }
            finished.store(true, Ordering::SeqCst);
        })
    };
    Some(InputThread {
        stop,
        finished,
        paused,
        acknowledged,
        handle: Some(handle),
    })
}

// Hand off input and terminal ownership without stopping the application.

impl InputThread {
    /// Stop polling for keys; returns once the thread stopped polling.
    pub fn pause(&self) -> io::Result<()> {
        self.paused.store(true, Ordering::SeqCst);
        let start = Instant::now();
        while !self.acknowledged.load(Ordering::SeqCst) && !self.is_finished() {
            if start.elapsed() >= Duration::from_millis(100) {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "input reader did not pause",
                ));
            }
            thread::yield_now();
        }
        Ok(())
    }

    /// Poll for keys again.
    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        if let Some(handle) = &self.handle {
            handle.thread().unpark();
        }
    }
}

impl TerminalGuard {
    /// Leave raw mode, for handing the terminal to another program.
    pub fn leave_raw(&self) -> io::Result<()> {
        crossterm::terminal::disable_raw_mode()
    }

    /// Re-enter raw mode, before any probe.
    pub fn enter_raw(&self) -> io::Result<()> {
        // A child can stop terminal output and change the shared file description.
        // Resume transmission before restoring blocking writes or sending the reset.
        let stdout = io::stdout();
        rustix::termios::tcflow(&stdout, rustix::termios::Action::OOn)?;
        let mut flags = rustix::fs::fcntl_getfl(&stdout)?;
        if flags.contains(rustix::fs::OFlags::NONBLOCK) != self.stdout_nonblocking {
            flags.set(rustix::fs::OFlags::NONBLOCK, self.stdout_nonblocking);
            rustix::fs::fcntl_setfl(&stdout, flags)?;
        }
        crossterm::terminal::enable_raw_mode()
    }
}

impl<W: io::Write> InlineTerminal<W> {
    /// Clear the live region, restore modes, and hold later output.
    pub fn release(&mut self) -> io::Result<()> {
        if self.released || self.closed {
            return Ok(());
        }
        self.set_mouse(false)?;
        let mut batch = self.begin();
        if self.overlay.is_some() || self.workspace.is_some() {
            batch.put(ALTERNATE_OFF);
            batch.mark(Mark::OverlayOff);
        }
        if self.placed {
            self.clear_from_top_relative(&mut batch);
        }
        if self.placed && !self.anchored {
            // Resetting the scroll region homes the cursor; the saved cursor brings it back.
            batch.put(b"\x1b7");
            batch.put(RESET_REGION);
            batch.put(b"\x1b8");
        } else {
            batch.put(RESET_REGION);
            if self.placed {
                // Resetting the scroll region homes the cursor; start the child after history.
                self.jump(&mut batch, 0, self.top);
            }
        }
        batch.put(self.link.focus_off());
        batch.put(PASTE_OFF);
        if self.caps.keyboard_enhancement {
            batch.put(FLAGS_POP);
        }
        batch.put(RESET_STYLE);
        batch.put(SHOW_CURSOR);
        self.send(batch)?;
        self.link.lock().flags_pushed = false;
        self.released = true;
        Ok(())
    }

    /// Reset modes a child may have left, probe, place the viewport, write held output.
    pub fn reacquire(
        &mut self,
        probe: &mut dyn FnMut() -> io::Result<ProbeReply>,
    ) -> io::Result<()> {
        if !self.released || self.closed {
            return Ok(());
        }
        // Invalidate previously probed capabilities before any fallible write so an early
        // reacquisition error never leaves stale startup capabilities on the terminal or composer.
        self.caps = TerminalCaps::default();
        self.status = None;
        self.bracketed_paste_supported = false;
        self.link.lock().flags_pushed = false;
        // Refresh this screen's saved cursor before forcing an alternate-screen exit.
        // Some terminals restore it even when the child has already left alternate mode.
        let mut reset = Batch::default();
        reset.put(b"\x1b7\x1b[?1049l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l");
        self.send(reset)?;
        let reply = probe().unwrap_or_default();
        self.caps = reply.caps;
        self.status = reply.status;
        self.link.lock().flags_pushed = self.caps.keyboard_enhancement;
        let mut batch = Batch::default();
        batch.put(PASTE_ON);
        batch.put(HIDE_CURSOR);
        if self.caps.keyboard_enhancement {
            batch.put(FLAGS_PUSH);
        }
        if self.rows >= 3 {
            self.height = self.height.clamp(1, max_live_height(self.rows));
            let old_top = self.top;
            self.cursor = reply
                .cursor
                .map_or(self.rows - 1, |(_, row)| row.min(self.rows - 1));
            self.top = self.cursor;
            if reply.cursor.is_some_and(|(column, _)| column != 0) {
                self.jump(&mut batch, 0, self.cursor);
                self.newline(&mut batch);
                self.top = self.cursor;
            }
            if let Some(tail) = &mut self.tail {
                // What another program left on the screen is not known.
                tail.wrote_unknown(self.top.saturating_sub(old_top));
            }
            self.placed = true;
            self.anchored = true;
            self.covered_resize = false;
            self.make_room(&mut batch);
            self.jump(&mut batch, 0, self.top);
        }
        self.forget_frames();
        self.repaint = true;
        self.clear = true;
        if self.overlay.is_some() || self.workspace.is_some() {
            batch.put(ALTERNATE_ON);
            batch.mark(Mark::OverlayOn);
        } else if self.placed {
            self.write_queue(&mut batch)?;
            self.park(&mut batch);
        }
        if let Err(error) = self.send(batch) {
            self.caps = TerminalCaps::default();
            self.status = None;
            self.bracketed_paste_supported = false;
            return Err(error);
        }
        self.released = false;
        self.start_focus_reports()?;
        if let Some((_, bytes)) = self.held_alert.take() {
            self.out.write_all(&bytes)?;
            self.out.flush()?;
        }
        self.write_seat_record(true)?;
        self.write_progress_record(true)?;
        Ok(())
    }

    /// Report a changed supported state, or retain it until the terminal is reacquired.
    pub fn report_seat(&mut self, state: SeatState) -> io::Result<()> {
        if self.closed {
            return Ok(());
        }
        self.last_seat = Some(state);
        if self.released {
            return Ok(());
        }
        self.write_seat_record(false)?;
        self.write_progress_record(false)
    }

    /// Take the reported state and progress back while the program is stopped. A stopped program
    /// does nothing, whatever it last reported. [`Self::reacquire`] writes both again. For a child
    /// that has the terminal, such as an editor, the state stays true and is left alone.
    pub fn withdraw_reports(&mut self) -> io::Result<()> {
        let shared = &self.link.shared;
        if shared.status_written.swap(false, Ordering::SeqCst) {
            self.out.write_all(clear_status_record())?;
        }
        if shared.progress_written.swap(false, Ordering::SeqCst) {
            self.out.write_all(clear_progress_record())?;
        }
        self.out.flush()
    }

    fn write_seat_record(&mut self, resend: bool) -> io::Result<()> {
        if !self.status_reporting {
            return Ok(());
        }
        let Some((state, support)) = self.last_seat.zip(self.status) else {
            return Ok(());
        };
        let Some(bytes) = status_record(state, support) else {
            return Ok(());
        };
        if !resend && self.last_status.as_ref() == Some(&bytes) {
            return Ok(());
        }
        self.link
            .shared
            .status_written
            .store(true, Ordering::SeqCst);
        if self.link.is_restore_claimed() {
            self.link
                .shared
                .status_written
                .store(false, Ordering::SeqCst);
            return Ok(());
        }
        let write_result = self.out.write_all(&bytes).and_then(|()| self.out.flush());
        if self.link.is_restore_claimed() {
            let _ = self.out.write_all(clear_status_record());
            let _ = self.out.flush();
            self.link
                .shared
                .status_written
                .store(false, Ordering::SeqCst);
            return write_result;
        }
        write_result?;
        self.last_status = Some(bytes);
        Ok(())
    }

    fn write_progress_record(&mut self, resend: bool) -> io::Result<()> {
        if !self.features.tab_progress {
            return Ok(());
        }
        let Some(state) = self.last_seat else {
            return Ok(());
        };
        let bytes = progress_record(state);
        if self.last_progress.is_none() && bytes == OSC9_PROGRESS_CLEAR {
            return Ok(());
        }
        if !resend && self.last_progress == Some(bytes) {
            return Ok(());
        }
        self.link
            .shared
            .progress_written
            .store(true, Ordering::SeqCst);
        if self.link.is_restore_claimed() {
            self.link
                .shared
                .progress_written
                .store(false, Ordering::SeqCst);
            return Ok(());
        }
        let write_result = self.out.write_all(bytes).and_then(|()| self.out.flush());
        if self.link.is_restore_claimed() {
            let _ = self.out.write_all(clear_progress_record());
            let _ = self.out.flush();
            self.link
                .shared
                .progress_written
                .store(false, Ordering::SeqCst);
            return write_result;
        }
        write_result?;
        self.last_progress = Some(bytes);
        Ok(())
    }

    /// Re-assert modes and repaint in place, without moving the viewport.
    pub fn reassert_modes(&mut self) -> io::Result<()> {
        if self.released || self.closed {
            return Ok(());
        }
        self.out
            .write_all(b"\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l")?;
        self.out.write_all(PASTE_ON)?;
        // Off and on again, so that the terminal says anew where it is.
        self.out.write_all(self.link.focus_off())?;
        self.start_focus_reports()?;
        if self.mouse {
            self.out.write_all(MOUSE_ON)?;
        }
        self.out.write_all(HIDE_CURSOR)?;
        if self.caps.keyboard_enhancement {
            self.out.write_all(FLAGS_POP)?;
            self.out.write_all(FLAGS_PUSH)?;
        }
        self.forget_frames();
        self.repaint = true;
        self.out.flush()
    }

    /// Write alert bytes, or keep the most urgent one while released.
    pub fn alert(&mut self, bytes: Vec<u8>, urgency: u8) -> io::Result<()> {
        if self.closed {
            return Ok(());
        }
        if self.released {
            if self
                .held_alert
                .as_ref()
                .is_none_or(|(previous, _)| urgency >= *previous)
            {
                self.held_alert = Some((urgency, bytes));
            }
            return Ok(());
        }
        self.out.write_all(&bytes)?;
        self.out.flush()
    }

    /// Whether the terminal is currently released.
    pub fn is_released(&self) -> bool {
        self.released
    }
}

/// Bell plus desktop notification bytes for one alert text.
pub fn alert_bytes(text: &str, bell: bool, desktop: bool, in_tmux: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    if bell {
        bytes.push(0x07);
    }
    if desktop {
        let body = talaria_core::attention::sanitize_alert_field(text, 120);
        let payload = format!("\x1b]9;Talaria: {body}\x07");
        if in_tmux {
            bytes.extend_from_slice(b"\x1bPtmux;");
            bytes.extend_from_slice(payload.replace('\u{1b}', "\x1b\x1b").as_bytes());
            bytes.extend_from_slice(b"\x1b\\");
        } else {
            bytes.extend_from_slice(payload.as_bytes());
        }
    }
    bytes
}

/// Discard child input before probing again, after the caller has re-entered raw mode.
pub fn probe_reacquire_full(deadline: Duration) -> io::Result<StartupProbe> {
    rustix::termios::tcflush(io::stdin(), rustix::termios::QueueSelector::IFlush)?;
    probe_startup_full(deadline).map_err(|_| io::Error::other("terminal probe failed"))
}

/// Discard child input before probing again, after the caller has re-entered raw mode.
pub fn probe_reacquire(deadline: Duration) -> io::Result<ProbeReply> {
    probe_reacquire_full(deadline).map(|full| full.reply)
}

#[cfg(test)]
mod reacquire_tests {
    use super::*;

    #[derive(Clone)]
    struct Emulator(Arc<Mutex<vt100::Parser>>);

    impl io::Write for Emulator {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().process(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn reacquire_keeps_history_after_completed_or_abandoned_child() {
        for child_left_alternate in [false, true] {
            let emulator = Emulator(Arc::new(Mutex::new(vt100::Parser::new(12, 40, 100))));
            emulator
                .0
                .lock()
                .unwrap()
                .process(b"\x1b7history-a\r\nhistory-b\r\nhistory-c\r\n");
            let mut terminal = InlineTerminal::new(
                emulator.clone(),
                (40, 12),
                3,
                ProbeReply {
                    cursor: Some((0, 3)),
                    ..ProbeReply::default()
                },
                RestoreLink::detached(),
            )
            .unwrap();
            terminal.release().unwrap();
            assert_eq!(
                emulator.0.lock().unwrap().screen().cursor_position(),
                (3, 0)
            );
            emulator.0.lock().unwrap().process(if child_left_alternate {
                b"\x1b[?1049hchild"
            } else {
                b"\x1b[?47hchild\x1b[?47l"
            });
            terminal
                .reacquire(&mut || {
                    let (row, column) = emulator.0.lock().unwrap().screen().cursor_position();
                    Ok(ProbeReply {
                        cursor: Some((column, row)),
                        ..ProbeReply::default()
                    })
                })
                .unwrap();
            let composer = crate::live::PlainTextSection::new("composer");
            terminal
                .draw_live(&LiveView {
                    sections: vec![&composer],
                })
                .unwrap();
            let parser = emulator.0.lock().unwrap();
            assert!(!parser.screen().alternate_screen());
            assert!(
                parser
                    .screen()
                    .contents()
                    .starts_with("history-a\nhistory-b\nhistory-c\n"),
                "child left alternate screen: {child_left_alternate}; screen: {:?}",
                parser.screen().contents()
            );
        }
    }

    #[test]
    fn restore_on_panic_clears_progress_even_when_state_mutex_is_held() {
        let link = RestoreLink::detached();
        let mut sink = Vec::new();
        let mut term =
            InlineTerminal::new(&mut sink, (80, 24), 2, ProbeReply::default(), link.clone())
                .expect("terminal");
        term.set_features(TerminalFeatures::resolve(
            Some("xterm-256color"),
            false,
            true,
        ));
        term.report_seat(SeatState::Working).expect("working");
        drop(term);

        // Hold the restore-state mutex so `restore_on_panic` must take the `WouldBlock`
        // minimal-restore path and still clear OSC 9;4 via the atomic `progress_written` flag.
        let _held = link.shared.state.lock().expect("lock state");
        let mut panic_out = Vec::new();
        assert!(link.restore_on_panic(&mut panic_out));
        assert!(
            panic_out
                .windows(clear_progress_record().len())
                .any(|w| w == clear_progress_record()),
            "minimal panic restore must clear OSC 9;4 progress: {panic_out:?}"
        );
    }

    #[test]
    fn restore_on_panic_would_block_publishes_restore_claimed_to_in_flight_progress_writer() {
        use std::sync::mpsc;
        use std::thread;

        struct PauseBeforeWrite {
            stream: Arc<Mutex<Vec<u8>>>,
            armed: Arc<Mutex<bool>>,
            entered_tx: Mutex<Option<mpsc::SyncSender<()>>>,
            resume_rx: Mutex<Option<mpsc::Receiver<()>>>,
        }

        impl io::Write for PauseBeforeWrite {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                if *self.armed.lock().unwrap() && buf == OSC9_PROGRESS_WORKING {
                    *self.armed.lock().unwrap() = false;
                    if let Some(tx) = self.entered_tx.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                    if let Some(rx) = self.resume_rx.lock().unwrap().take() {
                        let _ = rx.recv();
                    }
                }
                self.stream.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        // Case 1: Panic takes `WouldBlock` (mutex held) while writer is paused BEFORE writing
        // `working`. Writer emits `working`, observes `restore_claimed`, and emits trailing clear.
        let stream = Arc::new(Mutex::new(Vec::new()));
        let armed = Arc::new(Mutex::new(false));
        let (entered_tx, entered_rx) = mpsc::sync_channel(0);
        let (resume_tx, resume_rx) = mpsc::sync_channel(0);
        let link = RestoreLink::detached();
        let writer = PauseBeforeWrite {
            stream: Arc::clone(&stream),
            armed: Arc::clone(&armed),
            entered_tx: Mutex::new(Some(entered_tx)),
            resume_rx: Mutex::new(Some(resume_rx)),
        };
        let mut term =
            InlineTerminal::new(writer, (80, 24), 2, ProbeReply::default(), link.clone())
                .expect("terminal");
        term.set_features(TerminalFeatures::resolve(
            Some("xterm-ghostty"),
            false,
            true,
        ));
        stream.lock().unwrap().clear();
        *armed.lock().unwrap() = true;

        let panic_link = link.clone();
        let panic_stream = Arc::clone(&stream);
        let panic_thread = thread::spawn(move || {
            entered_rx.recv().expect("writer entered write");
            // Hold the restore-state mutex so `restore_on_panic` takes the `WouldBlock` fallback!
            let _held = panic_link.shared.state.lock().expect("hold mutex");
            let mut panic_bytes = Vec::new();
            assert!(panic_link.restore_on_panic(&mut panic_bytes));
            panic_stream.lock().unwrap().extend_from_slice(&panic_bytes);
            drop(_held);
            resume_tx.send(()).expect("resume writer");
        });

        term.report_seat(SeatState::Working)
            .expect("working during contended panic");
        panic_thread.join().expect("panic thread");
        term.restore()
            .expect("clean teardown after contended panic");

        let combined = stream.lock().unwrap().clone();
        let last_working = combined
            .windows(OSC9_PROGRESS_WORKING.len())
            .rposition(|w| w == OSC9_PROGRESS_WORKING)
            .expect("working written");
        let last_clear = combined
            .windows(OSC9_PROGRESS_CLEAR.len())
            .rposition(|w| w == OSC9_PROGRESS_CLEAR)
            .expect("trailing clear must follow working");
        assert!(
            last_clear > last_working,
            "contended panic must never leave tab progress in working state: {combined:?}"
        );

        // Case 2: Panic takes `WouldBlock` BEFORE `report_seat(Working)` enters `write_all`.
        // Writer sees `restore_claimed` and suppresses `working` completely.
        let link2 = RestoreLink::detached();
        let mut sink2 = Vec::new();
        let mut term2 = InlineTerminal::new(
            &mut sink2,
            (80, 24),
            2,
            ProbeReply::default(),
            link2.clone(),
        )
        .expect("terminal");
        term2.set_features(TerminalFeatures::resolve(
            Some("xterm-ghostty"),
            false,
            true,
        ));
        {
            let _held = link2.shared.state.lock().expect("hold mutex");
            let mut panic_bytes = Vec::new();
            assert!(link2.restore_on_panic(&mut panic_bytes));
        }
        term2.report_seat(SeatState::Working).expect("suppressed");
        drop(term2);
        assert!(
            !sink2
                .windows(OSC9_PROGRESS_WORKING.len())
                .any(|w| w == OSC9_PROGRESS_WORKING),
            "working must not be emitted after contended panic claimed restore: {sink2:?}"
        );
    }

    fn extract_osc133_markers(bytes: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        let mut i = 0;
        while i + 6 <= bytes.len() {
            if &bytes[i..i + 6] == b"\x1b]133;" {
                let start = i + 6;
                if let Some(rel_end) = bytes[start..].iter().position(|&b| b == 0x07) {
                    out.push(String::from_utf8_lossy(&bytes[start..start + rel_end]).into_owned());
                    i = start + rel_end + 1;
                    continue;
                }
            }
            i += 1;
        }
        out
    }

    fn finish_with_failure(reply: bool, short_write: bool, unwind: bool) {
        struct Sink {
            link: RestoreLink,
            bytes: Vec<u8>,
            armed: bool,
            short_write: bool,
            unwind: bool,
        }

        impl Sink {
            fn fail(&mut self) -> io::Error {
                self.armed = false;
                // Claim restore at the failure site, as the panic hook does before unwind.
                assert!(self.link.restore_on_panic(&mut self.bytes));
                assert!(!self.unwind, "injected output panic");
                io::Error::other("injected output error")
            }
        }

        impl Write for Sink {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                if self.armed && self.short_write {
                    if bytes.starts_with(OSC133_OUTPUT_START) {
                        self.bytes.extend_from_slice(OSC133_OUTPUT_START);
                        return Ok(OSC133_OUTPUT_START.len());
                    }
                    return Err(self.fail());
                }
                self.bytes.extend_from_slice(bytes);
                Ok(bytes.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                if self.armed {
                    return Err(self.fail());
                }
                Ok(())
            }
        }

        let link = RestoreLink::detached();
        let sink = Sink {
            link: link.clone(),
            bytes: Vec::new(),
            armed: false,
            short_write,
            unwind,
        };
        let mut term = InlineTerminal::new(sink, (80, 24), 3, ProbeReply::default(), link).unwrap();
        term.set_features(TerminalFeatures::resolve(Some("xterm"), false, true));
        term.commit_zoned(vec![ZonedLines {
            zone: ScrollbackZone::Prompt,
            lines: vec![Line::from("prompt")],
        }])
        .unwrap();
        if reply {
            term.commit_zoned(vec![ZonedLines {
                zone: ScrollbackZone::Output,
                lines: vec![Line::from("reply")],
            }])
            .unwrap();
        }
        term.out.armed = true;
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| term.finish_output_zone(0)));
        if unwind {
            assert!(result.is_err());
        } else {
            assert!(result.unwrap().is_err());
        }
        term.restore().unwrap();
        let end = if short_write { "D;1" } else { "D;0" };
        assert_eq!(
            extract_osc133_markers(&term.out.bytes),
            ["A", "B", "C", end],
            "reply={reply} short_write={short_write} unwind={unwind}"
        );
    }

    #[test]
    fn finish_output_zone_flush_error_keeps_the_accepted_end_marker() {
        for reply in [true, false] {
            finish_with_failure(reply, false, false);
        }
    }

    #[test]
    fn finish_output_zone_flush_panic_keeps_the_accepted_end_marker() {
        for reply in [true, false] {
            finish_with_failure(reply, false, true);
        }
    }

    #[test]
    fn finish_output_zone_short_write_after_start_only_needs_an_interrupted_end() {
        for unwind in [false, true] {
            finish_with_failure(false, true, unwind);
        }
    }

    #[test]
    fn panic_during_finish_output_zone_barrier_emits_exactly_one_end_marker() {
        use std::sync::mpsc;
        use std::thread;

        #[derive(Clone, Default)]
        struct SharedBuf(Arc<Mutex<Vec<u8>>>);

        impl io::Write for SharedBuf {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        // Cover both open output zone (`A B C` -> `D;0`) and pending prompt (`A B` -> `C D;0`),
        // under both uncontended panic restore and mutex-held `WouldBlock` panic fallback.
        for (with_output, hold_mutex) in
            [(true, false), (true, true), (false, false), (false, true)]
        {
            let link = RestoreLink::detached();
            let stream = SharedBuf::default();
            let mut term = InlineTerminal::new(
                stream.clone(),
                (80, 24),
                3,
                ProbeReply::default(),
                link.clone(),
            )
            .expect("terminal");
            term.set_features(TerminalFeatures::resolve(
                Some("xterm-256color"),
                false,
                true,
            ));
            term.commit_zoned(vec![ZonedLines {
                zone: ScrollbackZone::Prompt,
                lines: vec![Line::from("prompt")],
            }])
            .expect("prompt");
            if with_output {
                term.commit_zoned(vec![ZonedLines {
                    zone: ScrollbackZone::Output,
                    lines: vec![Line::from("reply")],
                }])
                .expect("output");
            }

            let (arrived_tx, arrived_rx) = mpsc::sync_channel(0);
            let (resume_tx, resume_rx) = mpsc::sync_channel(0);
            term.before_finish_write = Some(Box::new(move || {
                arrived_tx.send(()).expect("signal barrier");
                resume_rx.recv().expect("resume after panic");
            }));

            let panic_link = link.clone();
            let panic_stream = stream.clone();
            let panic_thread = thread::spawn(move || {
                arrived_rx
                    .recv()
                    .expect("entered finish_output_zone barrier");
                let held = hold_mutex.then(|| panic_link.shared.state.lock().expect("hold lock"));
                let mut panic_bytes = Vec::new();
                assert!(panic_link.restore_on_panic(&mut panic_bytes));
                panic_stream
                    .0
                    .lock()
                    .unwrap()
                    .extend_from_slice(&panic_bytes);
                drop(held);
                resume_tx.send(()).expect("release barrier");
                panic_bytes
            });

            term.finish_output_zone(0).expect("finish output zone");
            let panic_bytes = panic_thread.join().expect("panic thread");
            term.restore().expect("clean teardown after panic");

            assert!(
                extract_osc133_markers(&panic_bytes).is_empty(),
                "panic restore must defer OSC 133 close while finish_output_zone holds in-flight ownership (with_output={with_output}, hold_mutex={hold_mutex}): {panic_bytes:?}"
            );
            let combined = stream.0.lock().unwrap().clone();
            assert_eq!(
                extract_osc133_markers(&combined),
                vec!["A", "B", "C", "D;0"],
                "must emit exact balanced turn markers with 1 start and 1 end (with_output={with_output}, hold_mutex={hold_mutex}): {combined:?}"
            );
        }
    }

    #[test]
    fn panic_during_first_reply_batch_after_prompt_under_would_block_emits_single_zone() {
        use std::sync::mpsc;
        use std::thread;

        struct PauseOnOutput {
            stream: Arc<Mutex<Vec<u8>>>,
            armed: Arc<Mutex<bool>>,
            pause_after_write: bool,
            entered_tx: Mutex<Option<mpsc::SyncSender<()>>>,
            resume_rx: Mutex<Option<mpsc::Receiver<()>>>,
        }

        impl io::Write for PauseOnOutput {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                let trigger = *self.armed.lock().unwrap()
                    && buf
                        .windows(OSC133_OUTPUT_START.len())
                        .any(|w| w == OSC133_OUTPUT_START);
                if trigger && !self.pause_after_write {
                    *self.armed.lock().unwrap() = false;
                    if let Some(tx) = self.entered_tx.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                    if let Some(rx) = self.resume_rx.lock().unwrap().take() {
                        let _ = rx.recv();
                    }
                }
                self.stream.lock().unwrap().extend_from_slice(buf);
                if trigger && self.pause_after_write {
                    *self.armed.lock().unwrap() = false;
                    if let Some(tx) = self.entered_tx.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                    if let Some(rx) = self.resume_rx.lock().unwrap().take() {
                        let _ = rx.recv();
                    }
                }
                Ok(buf.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        for (pause_after_write, hold_mutex) in
            [(false, false), (true, false), (false, true), (true, true)]
        {
            let stream = Arc::new(Mutex::new(Vec::new()));
            let armed = Arc::new(Mutex::new(false));
            let (entered_tx, entered_rx) = mpsc::sync_channel(0);
            let (resume_tx, resume_rx) = mpsc::sync_channel(0);
            let link = RestoreLink::detached();
            let writer = PauseOnOutput {
                stream: Arc::clone(&stream),
                armed: Arc::clone(&armed),
                pause_after_write,
                entered_tx: Mutex::new(Some(entered_tx)),
                resume_rx: Mutex::new(Some(resume_rx)),
            };
            let mut term =
                InlineTerminal::new(writer, (80, 24), 3, ProbeReply::default(), link.clone())
                    .expect("terminal");
            term.set_features(TerminalFeatures::resolve(
                Some("xterm-ghostty"),
                false,
                true,
            ));
            // Emit the real preceding prompt (`A B`) first so `zone_state == ZONE_PROMPT_PENDING`.
            term.commit_zoned(vec![ZonedLines {
                zone: ScrollbackZone::Prompt,
                lines: vec![Line::from("prompt")],
            }])
            .expect("prompt");
            *armed.lock().unwrap() = true;

            let panic_link = link.clone();
            let panic_stream = Arc::clone(&stream);
            let panic_thread = thread::spawn(move || {
                entered_rx.recv().expect("writer paused on first output");
                let held = hold_mutex.then(|| panic_link.shared.state.lock().expect("hold lock"));
                let mut panic_bytes = Vec::new();
                assert!(panic_link.restore_on_panic(&mut panic_bytes));
                panic_stream.lock().unwrap().extend_from_slice(&panic_bytes);
                drop(held);
                resume_tx.send(()).expect("resume output batch");
            });

            term.commit_zoned(vec![ZonedLines {
                zone: ScrollbackZone::Output,
                lines: vec![Line::from("first reply")],
            }])
            .expect("first reply batch");
            panic_thread.join().expect("panic thread");
            term.restore().expect("clean teardown");

            let combined = stream.lock().unwrap().clone();
            assert_eq!(
                extract_osc133_markers(&combined),
                vec!["A", "B", "C", "D;1"],
                "panic during first reply after A B must emit single balanced zone (pause_after_write={pause_after_write}, hold_mutex={hold_mutex}): {combined:?}"
            );
        }
    }

    #[test]
    fn reacquire_early_write_error_invalidates_startup_capabilities_and_flags() {
        struct FailNextWrite {
            bytes: Arc<Mutex<Vec<u8>>>,
            fail: Arc<AtomicBool>,
        }

        impl io::Write for FailNextWrite {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                if self.fail.swap(false, Ordering::SeqCst) {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "simulated early reacquire reset error",
                    ));
                }
                self.bytes.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let bytes = Arc::new(Mutex::new(Vec::new()));
        let fail = Arc::new(AtomicBool::new(false));
        let link = RestoreLink::detached();
        let writer = FailNextWrite {
            bytes: Arc::clone(&bytes),
            fail: Arc::clone(&fail),
        };
        let mut term = InlineTerminal::new(
            writer,
            (80, 24),
            2,
            ProbeReply {
                caps: TerminalCaps {
                    synchronized_output: true,
                    keyboard_enhancement: true,
                },
                cursor: Some((0, 23)),
                ..ProbeReply::default()
            },
            link.clone(),
        )
        .expect("terminal");
        term.set_bracketed_paste_supported(true);
        assert!(term.caps().keyboard_enhancement);
        assert!(term.bracketed_paste_active());
        assert!(link.lock().flags_pushed);

        term.release().expect("release");
        assert!(term.is_released());
        assert!(!link.lock().flags_pushed);
        bytes.lock().unwrap().clear();

        // Fail the initial reset write inside `reacquire`, before the probe closure can run.
        fail.store(true, Ordering::SeqCst);
        let mut probe_calls = 0usize;
        let err = term
            .reacquire(&mut || {
                probe_calls += 1;
                Ok(ProbeReply::default())
            })
            .expect_err("initial reset write error must propagate");
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(probe_calls, 0, "probe must not run after reset write error");
        assert!(
            !term.caps().keyboard_enhancement,
            "stale startup keyboard_enhancement must be invalidated before initial reset write"
        );
        assert!(!term.caps().synchronized_output);
        assert!(!term.bracketed_paste_active());
        assert!(term.is_released());
        assert!(!link.lock().flags_pushed);

        term.restore().expect("restore after failed reacquire");
        let restored = bytes.lock().unwrap().clone();
        assert!(
            !restored.windows(FLAGS_POP.len()).any(|w| w == FLAGS_POP),
            "restore after failed reacquire must not emit duplicate FLAGS_POP: {restored:?}"
        );
    }
}
