//! Segment text, priority and the one-row layout.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use talaria_core::review::{LabelTone, PrLabel};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::document::DocumentFigures;
use super::{Connection, RunMode, StatusPalette, Tone, TurnState};
use crate::history::sanitize;
use crate::live::LiveSection;

/// The separator drawn between two segments: a space, a box drawing, a space.
const SEPARATOR: &str = " │ ";
/// The width of a folder path, in columns.
const FOLDER_WIDTH: usize = 32;
/// The width of a branch name, in columns.
const BRANCH_WIDTH: usize = 24;
/// The mark that ends a cut text.
const ELLIPSIS: char = '…';
// Five visible model characters and an ellipsis carry more information than a token fragment.
const MIN_ABBREVIATED_MODEL_COLUMNS: usize = 6;
/// The label after a fallback model's name. A shortened name keeps it whole, so a fallback model
/// never reads like a configured model of the same name.
const FALLBACK_LABEL: &str = " (fallback)";
/// The prefix of a path that was cut.
const CUT_PREFIX: &str = "…/";
/// One minute, in milliseconds.
const MINUTE_MS: i64 = 60_000;
/// One day, in milliseconds.
const DAY_MS: i64 = 86_400_000;
/// Weekday names from 1 January 1970, a Thursday.
const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];

/// The focused session: its identifier and its human-facing title.
#[derive(Clone, Debug)]
pub struct SessionRef {
    /// The session identifier.
    pub id: String,
    /// The title, when the session has one.
    pub title: Option<String>,
}

/// The token counts of the focused session.
#[derive(Clone, Copy, Debug)]
pub struct TokenUsage {
    /// Tokens read.
    pub input_tokens: u64,
    /// Tokens written.
    pub output_tokens: u64,
}

/// Everything the line shows, handed over by the caller.
#[derive(Clone, Debug, Default)]
pub struct StatusInputs {
    /// The current notice shown before the other status information.
    pub notice: Option<NoticeLine>,
    /// The number of current warnings and errors.
    pub warning_count: u32,
    /// Workflow routing is enabled for the foreground session.
    pub hivecode: bool,
    /// Its workflows and swarms start without a question.
    pub session_yes: bool,
    /// The connected host alias, without the display prefix, when the host should be shown.
    pub host_alias: Option<String>,
    /// The connected profile's custom label or named profile slug. Unlabeled default is hidden.
    pub profile: Option<String>,
    /// The foreground session's active workflow run, as its agent count.
    pub workflow_run: Option<String>,
    /// The attach state of the link.
    pub connection: Connection,
    /// The model in use, with its provider path.
    pub model: Option<String>,
    /// The model answering in place of `model`, when Hermes has fallen back to another one.
    pub fallback_model: Option<String>,
    /// The configured reasoning effort.
    pub reasoning_effort: Option<String>,
    /// The effort actually sent on the wire.
    pub reasoning_effort_wire: Option<String>,
    /// Whether the current model offers effort levels, when known.
    pub effort_offered: Option<bool>,
    /// The working folder on the gateway's machine.
    pub working_dir: Option<String>,
    /// The client's own home folder, used to write `~`.
    pub home_dir: Option<String>,
    /// The branch of the working folder.
    pub branch: Option<String>,
    /// The context use, in percent.
    pub context_percent: Option<i64>,
    /// Whether the context figure is an estimate.
    pub context_estimated: bool,
    /// The window plan's allowance used, in basis points (hundredths of a percent).
    pub plan_used_bp: Option<i64>,
    /// When the window plan's allowance resets.
    pub plan_resets_at: Option<ZonedTime>,
    /// When the prompt cache goes cold.
    pub cache_warm_until: Option<ZonedTime>,
    /// The wall-clock time the line is drawn for, in milliseconds since 1970. Times at or before
    /// it are not shown.
    pub wall_ms: i64,
    /// The session cost in dollars.
    pub cost_usd: Option<f64>,
    /// The cost status reported with the cost.
    pub cost_status: Option<String>,
    /// Prompts waiting for the operator.
    pub needs_you: u32,
    /// First key bound to the action that visits waiting requests.
    pub attention_key: Option<String>,
    /// Background rows whose turn failed.
    pub failed: u32,
    /// Background rows whose turn is done.
    pub done: u32,
    /// Sessions working on a turn.
    pub working: u32,
    /// Whether the client is live or replaying.
    pub mode: RunMode,
    /// The focused session.
    pub session: Option<SessionRef>,
    /// The state of the focused session's turn.
    pub turn: TurnState,
    /// Outstanding prompts of the focused session.
    pub pending_prompts: u32,
    /// Sub-agents running.
    pub subagents_active: u32,
    /// Sub-agents in a terminal state.
    pub subagents_terminal: u32,
    /// The token counts, when they have been observed.
    pub usage_tokens: Option<TokenUsage>,
    /// What the status command gets beside the line's own values.
    pub figures: DocumentFigures,
    /// The approvals segment, when the permissions state shows one (#237).
    pub approvals: Option<ApprovalsSegment>,
    /// The foreground folder's pull-request label, when its branch has one (#245).
    pub pull_request: Option<PrLabel>,
    /// The microphone segment, when voice has something to show.
    pub voice: Option<VoiceSegment>,
}

impl StatusInputs {
    /// When a time the line shows passes, in milliseconds since 1970: the earlier of the prompt
    /// cache's end and the plan's reset that are still to come. The line changes then with no new
    /// event, so the caller wakes once for it rather than redrawing on a timer.
    pub fn next_change_ms(&self) -> Option<i64> {
        let reset = self.plan_used_bp.and(self.plan_resets_at);
        [self.cache_warm_until, reset]
            .into_iter()
            .flatten()
            .map(|time| time.at_ms)
            .filter(|at| *at > self.wall_ms)
            .min()
    }
}

/// A moment the line shows as a local clock time, with the local zone's offset in force at that
/// moment rather than now, so a time past a daylight-saving change reads as the clock will.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZonedTime {
    /// Milliseconds since 1970, in UTC.
    pub at_ms: i64,
    /// The local zone's offset from UTC at that moment, in minutes east.
    pub minutes_east: i32,
}

/// The current notice text and its display tone.
#[derive(Clone, Debug)]
pub struct NoticeLine {
    /// The notice text.
    pub text: String,
    /// The tone used to draw the notice.
    pub tone: Tone,
}

/// Map a notice level to its status-line tone.
pub fn notice_tone(level: &str) -> Tone {
    match level {
        "warn" => Tone::Warning,
        "error" => Tone::Error,
        "success" => Tone::Success,
        "info" => Tone::Text,
        _ => Tone::Muted,
    }
}

/// The approvals segment text and tone, handed over by the caller.
#[derive(Clone, Debug)]
pub struct ApprovalsSegment {
    /// The full segment text, for example `approvals: smart`.
    pub text: String,
    /// The tone the segment is drawn with.
    pub tone: Tone,
}

/// The microphone segment text and tone, handed over by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceSegment {
    /// The full segment text, for example `REC 0:00`.
    pub text: String,
    /// The tone the segment is drawn with.
    pub tone: Tone,
}

/// The segment the external command contributes.
#[derive(Clone, Debug)]
pub struct ExternalSegment {
    /// The text to show.
    pub text: String,
    /// The tone to draw it in.
    pub tone: Tone,
}

/// The segments of the status line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Segment {
    /// Workflow routing for this session.
    Hivecode,
    /// The connected host alias.
    Host,
    /// The connected Hermes profile, when it is not the default one.
    Profile,
    /// The attach state.
    Connection,
    /// Prompts waiting for the operator.
    NeedsYou,
    /// The model and its effort.
    Model,
    /// The context use.
    Context,
    /// The window plan's allowance.
    Plan,
    /// How long the prompt cache stays warm.
    Cache,
    /// The working folder and branch.
    Folder,
    /// Sessions working on a turn.
    Working,
    /// The session cost.
    Cost,
    /// The external command's text.
    External,
    /// The approvals state (#237).
    Approvals,
    /// Workflows and swarms of this session start without a question.
    SessionYes,
    /// Background rows whose turn failed.
    Failed,
    /// Background rows whose turn is done.
    Done,
    /// The foreground folder's pull-request label (#245).
    PullRequest,
    /// The microphone.
    Voice,
}

impl Segment {
    /// Every segment, from the one dropped last to the one dropped first.
    pub const ALL: [Segment; 19] = [
        Segment::Connection,
        Segment::NeedsYou,
        Segment::Voice,
        Segment::SessionYes,
        Segment::Approvals,
        Segment::Failed,
        Segment::Model,
        Segment::Profile,
        Segment::Host,
        Segment::Context,
        Segment::Plan,
        Segment::Folder,
        Segment::Working,
        Segment::Done,
        Segment::Cost,
        Segment::Cache,
        Segment::PullRequest,
        Segment::External,
        Segment::Hivecode,
    ];

    /// Smaller priorities are retained longer.
    pub fn priority(self) -> u8 {
        match self {
            Segment::Connection => 1,
            Segment::NeedsYou => 2,
            Segment::Voice => 3,
            Segment::SessionYes => 4,
            Segment::Approvals => 5,
            Segment::Failed => 6,
            Segment::Model => 7,
            Segment::Profile => 8,
            Segment::Host => 9,
            Segment::Context => 10,
            Segment::Plan => 11,
            Segment::Folder => 12,
            Segment::Working => 13,
            Segment::Done => 14,
            Segment::Cost => 15,
            Segment::Cache => 16,
            Segment::PullRequest => 17,
            Segment::External => 18,
            Segment::Hivecode => 19,
        }
    }

    /// Left to right position, 0 first.
    pub fn position(self) -> u8 {
        match self {
            Segment::Connection => 0,
            Segment::Host => 1,
            Segment::Profile => 2,
            Segment::Model => 3,
            Segment::Hivecode => 4,
            Segment::Approvals => 5,
            Segment::SessionYes => 6,
            Segment::Folder => 7,
            Segment::Context => 8,
            Segment::Plan => 9,
            Segment::Cache => 10,
            Segment::Cost => 11,
            Segment::NeedsYou => 12,
            Segment::Failed => 13,
            Segment::Working => 14,
            Segment::Done => 15,
            Segment::PullRequest => 16,
            Segment::Voice => 17,
            Segment::External => 18,
        }
    }
}

/// The pieces of one status line.
#[derive(Clone, Debug)]
pub struct LinePlan {
    /// The current notice, when it has visible text.
    pub notice: Option<(String, Tone)>,
    /// The current warning count, when nonzero.
    pub warnings: Option<(String, Tone)>,
    /// Unread startup issues are independent of the live notice log.
    pub startup: Option<(String, Tone)>,
    /// The segments, left to right.
    pub pieces: Vec<(Segment, String, Tone)>,
}

impl LinePlan {
    /// The line as one string: a leading blank, then the pieces joined by the separator.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (index, (text, _)) in self.parts().enumerate() {
            if index == 0 {
                out.push(' ');
            } else {
                out.push_str(SEPARATOR);
            }
            out.push_str(text);
        }
        out
    }

    /// The display width of the line.
    pub fn width(&self) -> usize {
        let (text, count) = self.parts().fold((0, 0usize), |(width, count), (text, _)| {
            (width + UnicodeWidthStr::width(text), count + 1)
        });
        if count == 0 {
            0
        } else {
            1 + text + UnicodeWidthStr::width(SEPARATOR) * (count - 1)
        }
    }

    fn parts(&self) -> impl Iterator<Item = (&str, Tone)> {
        self.notice
            .iter()
            .chain(self.warnings.iter())
            .chain(self.startup.iter())
            .map(|(text, tone)| (text.as_str(), *tone))
            .chain(
                self.pieces
                    .iter()
                    .map(|(_, text, tone)| (text.as_str(), *tone)),
            )
    }
}

/// The line for `inputs` at `cols` columns, with the external segment when there is one.
pub fn plan(inputs: &StatusInputs, external: Option<&ExternalSegment>, cols: u16) -> LinePlan {
    plan_status(inputs, external, cols, false, None)
}

fn plan_status(
    inputs: &StatusInputs,
    external: Option<&ExternalSegment>,
    cols: u16,
    keep_model: bool,
    startup: Option<&str>,
) -> LinePlan {
    let warnings = (inputs.warning_count > 0).then(|| {
        let suffix = if inputs.warning_count == 1 {
            "warning"
        } else {
            "warnings"
        };
        (format!("{} {suffix}", inputs.warning_count), Tone::Muted)
    });
    let warnings_width = warnings.as_ref().map_or(0, |(text, _)| text.width() + 3);
    // An open microphone keeps its room, whatever else the line has to say.
    let microphone = microphone_width(inputs);
    let floor = model_floor(inputs).max(microphone);
    let startup = startup
        .filter(|label| label.width() + warnings_width + 4 + floor <= usize::from(cols))
        .map(|label| (label.to_owned(), Tone::Warning));
    let notice = inputs.notice.as_ref().and_then(|notice| {
        if cols == 0 {
            return None;
        }
        let text = sanitize(&notice.text);
        let mut cap = usize::from(cols / 2);
        if keep_model || startup.is_some() || microphone > 0 {
            let startup_width = startup.as_ref().map_or(0, |(text, _)| text.width() + 3);
            cap = cap
                .min(usize::from(cols).saturating_sub(4 + warnings_width + startup_width + floor));
        }
        let text = if UnicodeWidthStr::width(text.as_ref()) > cap {
            cut_to_width(text.as_ref(), cap)
        } else {
            text.into_owned()
        };
        (!text.is_empty()).then_some((text, notice.tone))
    });
    let mut pieces: Vec<(Segment, String, Tone)> = Vec::new();
    add(&mut pieces, Segment::Connection, connection_segment(inputs));
    add(&mut pieces, Segment::Host, host_segment(inputs));
    add(&mut pieces, Segment::Profile, profile_segment(inputs));
    add(&mut pieces, Segment::Model, model_segment(inputs));
    add(&mut pieces, Segment::Hivecode, hivecode_segment(inputs));
    add(&mut pieces, Segment::Approvals, approvals_segment(inputs));
    let yes = inputs
        .session_yes
        .then(|| ("session yes".into(), Tone::Warning));
    add(&mut pieces, Segment::SessionYes, yes);
    add(&mut pieces, Segment::Folder, folder_segment(inputs));
    add(&mut pieces, Segment::Context, context_segment(inputs));
    add(&mut pieces, Segment::Plan, plan_segment(inputs));
    add(&mut pieces, Segment::Cache, cache_segment(inputs));
    add(&mut pieces, Segment::Cost, cost_segment(inputs));
    add(&mut pieces, Segment::NeedsYou, needs_you_segment(inputs));
    add(&mut pieces, Segment::Failed, failed_segment(inputs));
    add(&mut pieces, Segment::Working, working_segment(inputs));
    add(&mut pieces, Segment::Done, done_segment(inputs));
    add(
        &mut pieces,
        Segment::PullRequest,
        pull_request_segment(inputs),
    );
    add(
        &mut pieces,
        Segment::Voice,
        inputs
            .voice
            .as_ref()
            .map(|voice| (sanitize(&voice.text).into_owned(), voice.tone)),
    );
    add(&mut pieces, Segment::External, external_segment(external));

    // One blank column on the left is reserved, so the line never reaches the last column.
    let prefix_count = usize::from(notice.is_some())
        + usize::from(warnings.is_some())
        + usize::from(startup.is_some());
    let prefix_width: usize = notice
        .iter()
        .chain(warnings.iter())
        .chain(startup.iter())
        .map(|(text, _)| UnicodeWidthStr::width(text.as_str()))
        .sum();
    let available = usize::from(cols.saturating_sub(1))
        .saturating_sub(prefix_width + 3 * prefix_count.saturating_sub(1))
        .saturating_sub(if prefix_count > 0 { 3 } else { 0 });
    loop {
        if pieces.is_empty() {
            break;
        }
        let need: usize = pieces
            .iter()
            .map(|(_, text, _)| UnicodeWidthStr::width(text.as_str()))
            .sum();
        let need = need + 3 * pieces.len().saturating_sub(1);
        if need <= available {
            // Fit the count first. Its optional key must never displace a segment or be clipped.
            if let Some(key) = inputs
                .attention_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && let Some((_, count, _)) = pieces
                    .iter_mut()
                    .find(|(id, _, _)| *id == Segment::NeedsYou)
            {
                let hint = format!(" · {}", sanitize(key));
                if hint.width() <= available - need {
                    count.push_str(&hint);
                }
            }
            break;
        }
        if pieces.len() == 1 {
            let (segment, text, tone) = pieces.remove(0);
            let cut = if segment == Segment::Model {
                compact_model(inputs, available)
            } else {
                cut_to_width(&text, available)
            };
            if !cut.is_empty() {
                pieces.push((segment, cut, tone));
            }
            break;
        }
        // Whole segments go, lowest priority first.
        let index = pieces
            .iter()
            .enumerate()
            .max_by_key(|(_, (segment, _, _))| match segment {
                Segment::Voice if microphone > 0 => 0,
                Segment::Model if keep_model => 1,
                _ => 1 + keep_priority(*segment, inputs),
            })
            .map(|(index, _)| index)
            .expect("at least two pieces");
        let (segment, text, _) = &mut pieces[index];
        if *segment == Segment::Model {
            let room = available.saturating_sub(need - text.width());
            if room >= model_floor(inputs) {
                *text = compact_model(inputs, room);
                break;
            }
        }
        pieces.remove(index);
    }

    pieces.sort_by_key(|(segment, _, _)| segment.position());
    LinePlan {
        notice,
        warnings,
        startup,
        pieces,
    }
}

/// The columns an open microphone needs, or 0. Only an open one is drawn as a warning.
fn microphone_width(inputs: &StatusInputs) -> usize {
    inputs
        .voice
        .as_ref()
        .filter(|voice| voice.tone == Tone::Warning)
        .map_or(0, |voice| sanitize(&voice.text).width())
}

/// A running workflow keeps its segment about as long as the failed count.
fn keep_priority(segment: Segment, inputs: &StatusInputs) -> u8 {
    if segment == Segment::Hivecode && inputs.workflow_run.is_some() {
        Segment::Failed.priority()
    } else {
        segment.priority()
    }
}

fn host_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    let alias = sanitize(inputs.host_alias.as_deref()?.trim());
    (!alias.is_empty()).then(|| (format!("@{alias}"), Tone::Accent))
}

/// Names the profile the prompts go to. The default profile is the unmarked case.
fn profile_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    let name = sanitize(inputs.profile.as_deref()?.trim());
    (!name.is_empty()).then(|| (format!("profile {name}"), Tone::Accent))
}

fn hivecode_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    let run = inputs.workflow_run.as_deref().map(sanitize);
    match (inputs.hivecode, run) {
        (true, None) => Some(("hyper".into(), Tone::Accent)),
        (true, Some(run)) => Some((format!("hyper · {run}"), Tone::Accent)),
        (false, Some(run)) => Some((format!("workflow · {run}"), Tone::Accent)),
        (false, None) => None,
    }
}

fn add(pieces: &mut Vec<(Segment, String, Tone)>, segment: Segment, part: Option<(String, Tone)>) {
    if let Some((text, tone)) = part {
        pieces.push((segment, text, tone));
    }
}

/// The connection segment: hidden while the link is up.
fn connection_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    let (text, tone) = match inputs.connection {
        Connection::Connected => return None,
        Connection::Disconnected => ("disconnected", Tone::Error),
        Connection::Connecting => ("connecting…", Tone::Warning),
        Connection::Reconnecting => ("reconnecting…", Tone::Warning),
        Connection::AuthFailed => ("auth failed", Tone::Error),
    };
    Some((text.to_string(), tone))
}

/// The model segment: the name after the last slash, then the effort. While Hermes answers with
/// a fallback model, the segment names that model instead, in the warning tone, without the
/// configured model's effort.
fn model_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    if let Some(fallback) = fallback_name(inputs) {
        let text = format!("{fallback}{FALLBACK_LABEL}");
        return Some((sanitize(&text).into_owned(), Tone::Warning));
    }
    let name = model_name(inputs)?;
    let effort = inputs
        .reasoning_effort
        .as_deref()
        .map(str::trim)
        .filter(|effort| !effort.is_empty())
        .map(str::to_lowercase);
    let wire = inputs
        .reasoning_effort_wire
        .as_deref()
        .map(str::trim)
        .filter(|wire| !wire.is_empty())
        .map(str::to_lowercase);

    let mut text = String::from(name);
    if let Some(effort) = effort {
        text.push(' ');
        text.push_str(&effort);
        // The arrow appears only when the wire level differs from the effort.
        if inputs.effort_offered == Some(false) && effort != "none" {
            text.push_str(" (not offered)");
        } else if let Some(wire) = wire
            && wire != effort
        {
            text.push('→');
            text.push_str(&wire);
        }
    }
    Some((sanitize(&text).into_owned(), Tone::Muted))
}

/// The name of the model answering: the fallback model while there is one.
fn model_name(inputs: &StatusInputs) -> Option<&str> {
    fallback_name(inputs).or_else(|| short_model(inputs.model.as_deref()?))
}

fn fallback_name(inputs: &StatusInputs) -> Option<&str> {
    short_model(inputs.fallback_model.as_deref()?)
}

/// The part of a model name after its provider path.
fn short_model(model: &str) -> Option<&str> {
    let name = model.rsplit('/').next()?.trim();
    (!name.is_empty()).then_some(name)
}

/// The narrowest the model segment is shortened to before it goes: a few columns of the name,
/// and a fallback model's label whole.
fn model_floor(inputs: &StatusInputs) -> usize {
    let name = sanitize(model_name(inputs).unwrap_or_default()).width();
    let label = if fallback_name(inputs).is_some() {
        FALLBACK_LABEL.width()
    } else {
        0
    };
    name.min(MIN_ABBREVIATED_MODEL_COLUMNS) + label
}

/// The model segment in `width` columns. A fallback model's name is shortened in front of its
/// label; below the floor the word `fallback` alone still says which kind of model answers.
fn compact_model(inputs: &StatusInputs, width: usize) -> String {
    let name = sanitize(model_name(inputs).unwrap_or_default());
    if fallback_name(inputs).is_none() {
        return crate::tool_cell::cut_to(&name, width);
    }
    if width < model_floor(inputs) {
        return crate::tool_cell::cut_to("fallback", width);
    }
    let name = crate::tool_cell::cut_to(&name, width - FALLBACK_LABEL.width());
    format!("{name}{FALLBACK_LABEL}")
}

/// The approvals segment: the text and tone the caller handed over, when there is one.
fn approvals_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    let approvals = inputs.approvals.as_ref()?;
    let text = sanitize(approvals.text.trim()).into_owned();
    if text.is_empty() {
        return None;
    }
    Some((text, approvals.tone))
}

/// The folder segment: the working folder and the branch.
fn folder_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    let folder = inputs
        .working_dir
        .as_deref()
        .map(str::trim)
        .filter(|folder| !folder.is_empty());
    let branch = inputs
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|branch| !branch.is_empty());
    if folder.is_none() && branch.is_none() {
        return None;
    }
    let mut text = String::new();
    if let Some(folder) = folder {
        text.push_str(&shorten_path(folder, inputs.home_dir.as_deref()));
    }
    if let Some(branch) = branch {
        let branch = sanitize(branch).into_owned();
        let branch = if UnicodeWidthStr::width(branch.as_str()) > BRANCH_WIDTH {
            cut_to_width(&branch, BRANCH_WIDTH)
        } else {
            branch
        };
        if text.is_empty() {
            text.push('(');
        } else {
            text.push_str(" (");
        }
        text.push_str(&branch);
        text.push(')');
    }
    Some((text, Tone::Muted))
}

/// The home-relative path, cut to [`FOLDER_WIDTH`] columns.
fn shorten_path(folder: &str, home: Option<&str>) -> String {
    let home = home
        .map(str::trim)
        .map(|home| home.trim_end_matches('/'))
        .filter(|home| !home.is_empty());
    let relative = match home {
        Some(home) if folder == home => "~".to_string(),
        Some(home) => match folder.strip_prefix(home) {
            Some(rest) if rest.starts_with('/') => format!("~{rest}"),
            _ => folder.to_string(),
        },
        None => folder.to_string(),
    };
    let text = sanitize(&relative).into_owned();
    if UnicodeWidthStr::width(text.as_str()) <= FOLDER_WIDTH {
        return text;
    }
    // The most trailing components that fit behind the cut prefix.
    let components: Vec<&str> = text.split('/').filter(|part| !part.is_empty()).collect();
    let Some((last, rest)) = components.split_last() else {
        return text;
    };
    let budget = FOLDER_WIDTH - UnicodeWidthStr::width(CUT_PREFIX);
    if UnicodeWidthStr::width(*last) > budget {
        return format!("{CUT_PREFIX}{}", cut_to_width(last, budget));
    }
    let mut kept: Vec<&str> = vec![last];
    let mut used = UnicodeWidthStr::width(CUT_PREFIX) + UnicodeWidthStr::width(*last);
    for component in rest.iter().rev() {
        let next = used + 1 + UnicodeWidthStr::width(*component);
        if next > FOLDER_WIDTH {
            break;
        }
        used = next;
        kept.push(component);
    }
    kept.reverse();
    format!("{CUT_PREFIX}{}", kept.join("/"))
}

/// The context segment: hidden until a figure is reported.
fn context_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    let percent = inputs.context_percent?;
    let mark = if inputs.context_estimated { "~" } else { "" };
    Some((format!("ctx {mark}{}%", percent.clamp(0, 100)), Tone::Muted))
}

/// The plan segment: the window plan's allowance used, then its reset while that is still to
/// come. Whole percent rounded down, so `100%` means the allowance is spent.
fn plan_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    let used = inputs.plan_used_bp?;
    let mut text = format!("plan {}%", used.clamp(0, 10_000) / 100);
    if let Some(reset) = inputs
        .plan_resets_at
        .filter(|reset| reset.at_ms > inputs.wall_ms)
    {
        text.push_str(" · resets ");
        text.push_str(&clock_time(reset, inputs.wall_ms));
    }
    Some((text, Tone::Muted))
}

/// The cache segment: shown until the prompt cache goes cold.
fn cache_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    let until = inputs
        .cache_warm_until
        .filter(|until| until.at_ms > inputs.wall_ms)?;
    Some((
        format!("cache warm until {}", clock_time(until, inputs.wall_ms)),
        Tone::Muted,
    ))
}

/// `time` as local `HH:MM` in its own offset, after its weekday when it is a day or more past
/// `wall_ms`, where the time alone would read as the next one.
fn clock_time(time: ZonedTime, wall_ms: i64) -> String {
    let local = time
        .at_ms
        .saturating_add(i64::from(time.minutes_east) * MINUTE_MS);
    let minute = local.div_euclid(MINUTE_MS);
    let clock = format!(
        "{:02}:{:02}",
        minute.div_euclid(60).rem_euclid(24),
        minute.rem_euclid(60)
    );
    if time.at_ms.saturating_sub(wall_ms) < DAY_MS {
        return clock;
    }
    let weekday = usize::try_from(local.div_euclid(DAY_MS).rem_euclid(7)).unwrap_or_default();
    format!("{} {clock}", WEEKDAYS[weekday])
}

/// The cost segment: hidden without a figure, and never a zero that was not reported.
fn cost_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    let usd = inputs.cost_usd?;
    if !usd.is_finite() || usd < 0.0 {
        return None;
    }
    let status = inputs
        .cost_status
        .as_deref()
        .map(|status| status.trim().to_lowercase());
    if matches!(status.as_deref(), Some("unknown") | Some("included")) {
        return None;
    }
    let mark = if status.as_deref() == Some("estimated") {
        "~"
    } else {
        ""
    };
    if usd > 0.0 && usd < 0.01 {
        return Some((format!("{mark}<$0.01"), Tone::Muted));
    }
    Some((format!("{mark}${usd:.2}"), Tone::Muted))
}

/// The needs-you segment: the operator is blocked.
fn needs_you_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    if inputs.needs_you == 0 {
        return None;
    }
    let word = if inputs.needs_you == 1 {
        "needs you"
    } else {
        "need you"
    };
    Some((format!("⚑ {} {word}", inputs.needs_you), Tone::Attention))
}

/// The working segment: sessions running a turn.
fn working_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    if inputs.working == 0 {
        return None;
    }
    Some((format!("{} working", inputs.working), Tone::Muted))
}

/// The failed segment: a background turn failed.
fn failed_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    if inputs.failed == 0 {
        return None;
    }
    Some((format!("✗ {} failed", inputs.failed), Tone::Error))
}

/// The done segment: a background turn is done.
fn done_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    if inputs.done == 0 {
        return None;
    }
    Some((format!("✓ {} done", inputs.done), Tone::Success))
}

/// The pull-request segment: the foreground folder's label, or nothing (#245).
fn pull_request_segment(inputs: &StatusInputs) -> Option<(String, Tone)> {
    let label = inputs.pull_request.as_ref()?;
    let text = sanitize(label.text.trim()).into_owned();
    if text.is_empty() {
        return None;
    }
    Some((text, label_tone(label.tone)))
}

/// The status-line tone for a pull-request label. The line has no accent tone, so a merged
/// pull request (`Accent`) draws in the terminal's own foreground.
fn label_tone(tone: LabelTone) -> Tone {
    match tone {
        LabelTone::Success => Tone::Success,
        LabelTone::Error => Tone::Error,
        LabelTone::Warning => Tone::Warning,
        LabelTone::Muted => Tone::Muted,
        LabelTone::Accent => Tone::Text,
    }
}

/// The external segment: the command's own text.
fn external_segment(external: Option<&ExternalSegment>) -> Option<(String, Tone)> {
    let external = external?;
    let text = external.text.trim();
    if text.is_empty() {
        return None;
    }
    Some((sanitize(text).into_owned(), external.tone))
}

/// Cut `text` to `available` columns, ending with an ellipsis.
fn cut_to_width(text: &str, available: usize) -> String {
    if available == 0 {
        return String::new();
    }
    let budget = available - 1;
    let mut out = String::new();
    let mut used = 0usize;
    for character in text.chars() {
        let width = UnicodeWidthChar::width(character).unwrap_or(0);
        if used + width > budget {
            break;
        }
        out.push(character);
        used += width;
    }
    out.push(ELLIPSIS);
    out
}

/// The one-row live section.
pub struct StatusSection<'a> {
    inputs: &'a StatusInputs,
    external: Option<&'a ExternalSegment>,
    palette: &'a StatusPalette,
    conversation: bool,
    conversation_hints: &'a [String],
    startup: Option<String>,
}

impl<'a> StatusSection<'a> {
    /// The section for `inputs`, with the external segment when there is one.
    pub fn new(
        inputs: &'a StatusInputs,
        external: Option<&'a ExternalSegment>,
        palette: &'a StatusPalette,
    ) -> Self {
        Self {
            inputs,
            external,
            palette,
            conversation: false,
            conversation_hints: &[],
            startup: None,
        }
    }

    /// Arrange chat metadata around the active model and context, with workspace details at the right.
    pub fn in_conversation(mut self) -> Self {
        self.conversation = true;
        self
    }

    /// Offer low-priority keys when the conversation row has free columns.
    pub fn with_conversation_hints(mut self, hints: &'a [String]) -> Self {
        self.conversation_hints = hints;
        self
    }

    /// The local shortcut and startup count are never sent to status commands.
    pub fn with_session_health(mut self, count: usize, key: Option<String>) -> Self {
        self.startup = (count > 0).then(|| {
            let suffix = if count == 1 { "issue" } else { "issues" };
            let mut label = format!("{count} startup {suffix}");
            if let Some(key) = key {
                label.push_str(" · ");
                label.push_str(&sanitize(&key));
            }
            label
        });
        self
    }

    fn line_plan(&self, width: u16) -> LinePlan {
        let keep_model = self.conversation && width <= 40 && model_name(self.inputs).is_some();
        plan_status(
            self.inputs,
            self.external,
            width,
            keep_model,
            self.startup.as_deref(),
        )
    }

    /// Only a complete approvals segment can stand in for an inline warning. The
    /// last remaining segment can itself be clipped on a narrow terminal.
    #[must_use]
    pub fn shows_approvals(&self, width: u16) -> bool {
        let Some((full, _)) = approvals_segment(self.inputs) else {
            return false;
        };
        self.line_plan(width)
            .pieces
            .iter()
            .any(|(kind, text, _)| *kind == Segment::Approvals && *text == full)
    }

    /// Draw the line into `buf` over `area`.
    ///
    /// The row is owned by the section: it is cleared first, so a line with nothing to show
    /// leaves blanks rather than what was there before, and the rest of the row is padded with
    /// blanks.
    pub fn render_into(&self, area: Rect, buf: &mut Buffer) {
        let region = buf.area.intersection(area);
        if region.width == 0 || region.height == 0 {
            return;
        }
        let row = region.y;
        // The section owns the whole row: what was there before is cleared first.
        for x in region.x..region.right() {
            buf[(x, row)].reset();
        }
        let line = self.line_plan(region.width);
        if self.conversation {
            self.draw_conversation(&line, region, buf);
            return;
        }
        if line.parts().next().is_none() {
            return;
        }
        let mut x = region.x;
        buf[(x, row)]
            .set_symbol(" ")
            .set_style(self.palette.style(Tone::Text));
        x += 1;
        for (index, (text, tone)) in line.parts().enumerate() {
            if x >= region.right() {
                break;
            }
            if index > 0 {
                let (next, _) = buf.set_stringn(
                    x,
                    row,
                    self.palette.separator(),
                    usize::from(region.right().saturating_sub(x)),
                    self.palette.style(Tone::Separator),
                );
                x = next;
            }
            if x >= region.right() {
                break;
            }
            let (next, _) = buf.set_stringn(
                x,
                row,
                text,
                usize::from(region.right().saturating_sub(x)),
                self.palette.style(tone),
            );
            x = next;
        }
    }

    fn draw_conversation(&self, plan: &LinePlan, area: Rect, buf: &mut Buffer) {
        let mut left = Vec::new();
        let mut right = Vec::new();
        let separator = Span::styled(" · ", self.palette.style(Tone::Separator));
        let push = |group: &mut Vec<Span<'_>>, span: Span<'_>| {
            if !group.is_empty() {
                group.push(separator.clone());
            }
            group.push(Span::styled(span.content.into_owned(), span.style));
        };
        for (text, tone) in plan
            .notice
            .iter()
            .chain(&plan.warnings)
            .chain(&plan.startup)
        {
            push(
                &mut left,
                Span::styled(text.as_str(), self.palette.style(*tone)),
            );
        }
        let mut context_end = None;
        for (segment, text, tone) in &plan.pieces {
            let right_aligned = matches!(
                segment,
                Segment::Folder | Segment::Cost | Segment::PullRequest | Segment::External
            );
            // A fallback model keeps its warning tone; the configured model takes the model style.
            let style = match segment {
                Segment::Model if *tone != Tone::Warning => self.palette.model_style(),
                _ => self.palette.style(*tone),
            };
            push(
                if right_aligned { &mut right } else { &mut left },
                Span::styled(text.as_str(), style),
            );
            if *segment == Segment::Context {
                context_end = Some(left.len());
            }
        }
        let right_width: usize = right.iter().map(Span::width).sum();
        let width = usize::from(area.width);
        let mut left_width: usize = left.iter().map(Span::width).sum();
        for hint in self.conversation_hints {
            let hint = Span::styled(hint.as_str(), self.palette.style(Tone::Muted));
            let hint_width = hint.width() + usize::from(!left.is_empty()) * separator.width();
            if left_width + hint_width + right_width + 3 <= width {
                push(&mut left, hint);
                left_width += hint_width;
            }
        }
        let gap = width.saturating_sub(left_width + right_width + 3);
        let track = context_end
            .zip(self.inputs.context_percent)
            .filter(|_| gap >= 16);
        if let Some((index, percent)) = track {
            let filled = usize::try_from((percent.clamp(0, 100) + 10) / 20).unwrap_or(0);
            left.splice(
                index..index,
                [
                    Span::raw("  "),
                    Span::styled("━".repeat(filled), self.palette.style(Tone::Accent)),
                    Span::styled("─".repeat(5 - filled), self.palette.style(Tone::Separator)),
                ],
            );
        }
        let mut row = vec![Span::raw(" ")];
        row.extend(left);
        if right_width > 0 {
            // Keep at least one space when unusually long diagnostics fill the row.
            let gap = gap.saturating_sub(usize::from(track.is_some()) * 7);
            row.push(Span::raw(" ".repeat(gap.max(1))));
            row.extend(right);
        }
        buf.set_line(area.x, area.y, &Line::from(row), area.width);
    }
}

impl LiveSection for StatusSection<'_> {
    fn height(&self, _width: u16) -> u16 {
        1
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        self.render_into(area, buf);
    }
}
