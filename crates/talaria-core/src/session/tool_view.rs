//! A pure view of one tool cell. Issue 221. The cell is not changed.
//!
//! The transcript preserves the recorded status. Conversation receipts also check the
//! result body because Hermes can omit `is_error` on a failed completion.

use serde_json::{Map, Value};
use std::path::{Component, Path};
use unicode_segmentation::UnicodeSegmentation;

use super::text::strip_terminal_escapes;
use super::tool_runs::{Folding, finished_runs, server_tool, was_stopped};
use super::{ApprovalsOffSource, ToolApprovalOrigin, ToolCell, ToolProgress, ToolStatus};
use crate::diff::{DiffModel, parse_diff};

/// What the screen shows for one tool cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolView {
    /// Short name, such as `Shell` or a label.
    pub title: String,
    /// What the call acted on. Absent for a label title and for a quiet tool.
    pub subject: Option<String>,
    /// Running, succeeded, failed, unfinished or unknown.
    pub outcome: OutcomeView,
    /// How long the call took, in Hermes's wording.
    pub duration: Option<String>,
    /// Progress wording, when the cell has progress.
    pub progress: Option<String>,
    /// Cleaned output, when the cell has a result.
    pub output: Option<OutputView>,
    /// Parsed diff, when the cell has one.
    pub diff: Option<DiffModel>,
    /// Quiet tools draw no body.
    pub quiet: bool,
    /// What a question row restored from history asked, and the answers it records. Empty for
    /// every other cell, a live question included: its prompt cell already shows both.
    pub questions: Vec<AskedQuestion>,
    /// Concise approval provenance note when Hermes reported one on `tool.complete` or when a
    /// terminal command ran while approvals were confirmed off.
    pub provenance: Option<String>,
}

/// One question a restored question row asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskedQuestion {
    /// The question, on one line.
    pub question: String,
    /// The answer, `no answer` when it was skipped or left unanswered, or `None` when the row
    /// does not record it.
    pub answer: Option<String>,
}

/// How the header states the outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutcomeView {
    /// The call is still running.
    Running,
    /// Hermes did not mark the call as an error.
    Succeeded {
        /// Optional headline, such as `exit 1` for a tool that is not a shell.
        headline: Option<String>,
    },
    /// Hermes marked the call as an error.
    Failed {
        /// First line of the failure, possibly prefixed with the exit code.
        headline: String,
        /// The whole failure text when it is long or has more than one line.
        detail: Option<String>,
    },
    /// The turn ended while the call was still running.
    Unfinished,
    /// Somebody stopped the call. Hermes says so in the result and reports no error.
    Stopped,
    /// A tool row restored from history, with no outcome.
    Unknown,
}

/// Cleaned output of one call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputView {
    /// Output after escape and carriage-return cleanup.
    pub text: String,
    /// Logical lines in `text`.
    pub lines: usize,
    /// The gateway cut the result at 32,768 characters.
    pub cut_by_hermes: bool,
    /// Integer exit code, when the result had one.
    pub exit_code: Option<i64>,
    /// The terminal tool's own truncation note.
    pub tool_note: Option<String>,
}

/// Result keys that hold a tool's output text, in the order they are tried.
const OUTPUT_KEYS: [&str; 6] = [
    "output",
    "stdout",
    "output_preview",
    "content",
    "result",
    "message",
];
/// Result keys that explain a failure, in the order they are tried.
const FAILURE_KEYS: [&str; 5] = [
    "user_summary",
    "error",
    "exit_code_meaning",
    "message",
    "reason",
];
/// Tools whose cells draw no body.
const QUIET: [&str; 3] = ["clarify", "todo_list", "todo"];
/// A failure text longer than this, or on several lines, is also kept whole as the detail.
const DETAIL_CHARS: usize = 60;

/// Talaria's title for a Hermes tool name.
fn title_of(name: &str) -> String {
    let known = match name {
        "terminal" => "Shell",
        "execute_code" => "Code",
        "read_file" => "Read",
        "write_file" => "Write",
        "patch" => "Edit",
        "search_files" => "Search",
        "web_search" => "Web search",
        "web_extract" => "Fetch",
        "delegate_task" => "Delegate",
        "skill_view" | "skill_manage" => "Skill",
        "memory" => "Memory",
        "clarify" => "Question",
        "todo_list" | "todo" => "Tasks",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_owned();
    }
    let spaced = name.trim().replace('_', " ");
    let mut chars = spaced.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "Tool".to_owned(),
    }
}

/// The title from the first label with non-blank `text`, plus how many labels follow it.
fn label_title(labels: &[Value]) -> Option<String> {
    let (index, text) = labels.iter().enumerate().find_map(|(index, label)| {
        label
            .get("text")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(|text| (index, text))
    })?;
    let more = labels.len() - index - 1;
    Some(if more > 0 {
        format!("{text} +{more}")
    } else {
        text.to_owned()
    })
}

/// One line: line breaks become spaces, trimmed, empty meaning none.
fn one_line(text: &str) -> Option<String> {
    let line = text
        .replace("\r\n", " ")
        .replace(['\n', '\r'], " ")
        .trim()
        .to_owned();
    (!line.is_empty()).then_some(line)
}

/// The first non-blank line of a string argument.
fn first_line_of(args: Option<&Value>, key: &str) -> Option<String> {
    let text = args?.get(key)?.as_str()?;
    text.lines().find_map(one_line)
}

/// Tools whose subject is the file they act on, taken from the `path` argument.
const FILE_TOOLS: [&str; 3] = ["read_file", "write_file", "patch"];
/// A path longer than this many characters loses its middle in the subject.
const PATH_SUBJECT_CHARS: usize = 100;

/// `text` cut to at most `max` columns by replacing its middle with `…`, so the last path
/// segment (the file name) stays visible. `width` measures one grapheme cluster in columns. With
/// no `/` the end is kept, so a file extension survives.
#[must_use]
pub fn shorten_middle(text: &str, max: usize, width: impl Fn(&str) -> usize) -> String {
    let clusters: Vec<&str> = text.graphemes(true).collect();
    let widths: Vec<usize> = clusters.iter().map(|cluster| width(cluster)).collect();
    if widths.iter().sum::<usize>() <= max {
        return text.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let budget = max - 1;
    let name_start = clusters
        .iter()
        .rposition(|cluster| matches!(*cluster, "/" | "\\"))
        .map_or(0, |at| at + 1);
    // The tail starts at the separator before the file name, or at the whole text.
    let mut tail_start = name_start.saturating_sub(1);
    let mut tail_width: usize = widths[tail_start..].iter().sum();
    while tail_width > budget && tail_start < clusters.len() {
        tail_width -= widths[tail_start];
        tail_start += 1;
    }
    let mut head_end = 0;
    let mut head_width = 0;
    while head_end < tail_start && head_width + widths[head_end] + tail_width <= budget {
        head_width += widths[head_end];
        head_end += 1;
    }
    let mut out: String = clusters[..head_end].concat();
    out.push('\u{2026}');
    out.push_str(&clusters[tail_start..].concat());
    out
}

fn path_subject(args: Option<&Value>) -> Option<String> {
    let path = one_line(args?.get("path")?.as_str()?)?;
    Some(shorten_middle(&path, PATH_SUBJECT_CHARS, |_| 1))
}

fn subject_of(cell: &ToolCell) -> Option<String> {
    let context = || cell.context.as_deref().and_then(one_line);
    match cell.name.as_str() {
        "terminal" => first_line_of(cell.args.as_ref(), "command").or_else(context),
        "execute_code" => first_line_of(cell.args.as_ref(), "code").or_else(context),
        // Hermes's own preview of the call is cut at a fixed width and can lose the file name.
        name if FILE_TOOLS.contains(&name) => path_subject(cell.args.as_ref()).or_else(context),
        _ => context(),
    }
}

/// Escapes removed, `\r\n` as `\n`, each line as a terminal would leave it after its last
/// lone `\r`, and no trailing blank lines.
fn clean_output(text: &str) -> String {
    let stripped = strip_terminal_escapes(text).replace("\r\n", "\n");
    let mut lines: Vec<&str> = stripped
        .split('\n')
        .map(|line| line.rsplit('\r').next().unwrap_or(line))
        .collect();
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

fn count_lines(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.matches('\n').count() + usize::from(!text.ends_with('\n'))
    }
}

fn hex4(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<u32> {
    let mut value = 0;
    for _ in 0..4 {
        value = value * 16 + chars.next()?.to_digit(16)?;
    }
    Some(value)
}

/// The body of a JSON string that may be cut anywhere: decoding stops at the first unescaped
/// quote or at the end, and an escape cut short at the end is dropped.
fn lenient_json_string(body: &str) -> String {
    let mut out = String::new();
    let mut chars = body.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => break,
            '\\' => match chars.next() {
                None => break,
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('b') => out.push('\u{8}'),
                Some('f') => out.push('\u{c}'),
                Some('u') => {
                    let Some(unit) = hex4(&mut chars) else { break };
                    if (0xD800..0xDC00).contains(&unit) {
                        let mut ahead = chars.clone();
                        let low = (ahead.next() == Some('\\') && ahead.next() == Some('u'))
                            .then(|| hex4(&mut ahead))
                            .flatten()
                            .filter(|low| (0xDC00..0xE000).contains(low));
                        match low {
                            Some(low) => {
                                chars = ahead;
                                let joined = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                                out.push(char::from_u32(joined).unwrap_or('\u{fffd}'));
                            }
                            None => out.push('\u{fffd}'),
                        }
                    } else {
                        out.push(char::from_u32(unit).unwrap_or('\u{fffd}'));
                    }
                }
                Some(other) => out.push(other),
            },
            other => out.push(other),
        }
    }
    out
}

/// What the result string holds, read once.
#[derive(Default)]
struct Parsed {
    object: Option<Map<String, Value>>,
    /// Output text before cleanup.
    output: Option<String>,
    exit_code: Option<i64>,
    tool_note: Option<String>,
    cut: bool,
    /// A cut result whose inner text was decoded as output: what explained a failure was cut.
    decoded: bool,
    /// The failure text for a result that is not a JSON object, or a cut kept as it is.
    raw: Option<String>,
}

fn string_field(map: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| map.get(*key).and_then(Value::as_str))
        .map(str::to_owned)
}

fn parse_result(result: &str) -> Parsed {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(result) else {
        return Parsed {
            output: Some(result.to_owned()),
            raw: Some(result.to_owned()),
            ..Parsed::default()
        };
    };
    let cut = map.get("truncated") == Some(&Value::Bool(true));
    let inner = string_field(&map, &["output", "error"]);
    if cut && let Some(inner) = inner {
        let decoded = OUTPUT_KEYS.iter().find_map(|key| {
            inner
                .strip_prefix(&format!("{{\"{key}\": \""))
                .map(lenient_json_string)
        });
        return match decoded {
            Some(text) => Parsed {
                object: Some(map),
                output: Some(text),
                cut,
                decoded: true,
                ..Parsed::default()
            },
            None => Parsed {
                object: Some(map),
                output: Some(inner.clone()),
                cut,
                raw: Some(inner),
                ..Parsed::default()
            },
        };
    }
    Parsed {
        output: string_field(&map, &OUTPUT_KEYS),
        exit_code: map.get("exit_code").and_then(|code| {
            if code.is_i64() || code.is_u64() {
                code.as_i64()
            } else {
                None
            }
        }),
        tool_note: map
            .get("truncation_note")
            .and_then(Value::as_str)
            .map(str::to_owned),
        cut,
        object: Some(map),
        ..Parsed::default()
    }
}

fn nonempty(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(text) => !text.trim().is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

/// Only the top-level error describes this call. A batch also fails when
/// every item has an error. Nested errors in successful content are data.
fn result_error(map: &Map<String, Value>) -> Option<&Value> {
    if let Some(error) = map.get("error").filter(|value| nonempty(value)) {
        return Some(error);
    }
    let items = map.get("results")?.as_array()?;
    let (first, rest) = items.split_first()?;
    let error = first.get("error").filter(|value| nonempty(value))?;
    rest.iter()
        .all(|item| item.get("error").is_some_and(nonempty))
        .then_some(error)
}

fn empty_marker_value(rest: &str) -> bool {
    let Some(value) = rest.trim_start().strip_prefix(':') else {
        return false;
    };
    let value = value.trim_start();
    for token in ["null", "false", "0", "\"\"", "[]", "{}"] {
        if let Some((prefix, tail)) = value.split_at_checked(token.len())
            && prefix.eq_ignore_ascii_case(token)
        {
            let tail = tail.trim_start();
            return tail.is_empty() || tail.starts_with([',', '}', ']']);
        }
    }
    false
}

/// Hermes can return plain text for executor errors, even for a shell call.
fn has_failure_marker(text: &str) -> bool {
    if text.trim_start().starts_with("Error") {
        return true;
    }
    // Hermes allows a marker to start in the first 500 characters and reads
    // ahead to 600 so an empty value across the boundary still counts as empty.
    let head = text
        .char_indices()
        .nth(600)
        .map_or(text, |(end, _)| &text[..end]);
    for (i, ch) in head.char_indices().take(500) {
        if ch == '"'
            && let Some((key, rest)) = head[i + 1..].split_once('"')
            && (key.eq_ignore_ascii_case("error") || key.eq_ignore_ascii_case("failed"))
            && !empty_marker_value(rest)
        {
            return true;
        }
    }
    false
}

/// Keep the grouping decision and the conversation's failure preview in sync.
fn result_failed(object: Option<&Map<String, Value>>, raw: Option<&str>) -> bool {
    let Some(map) = object else {
        return raw.is_some_and(has_failure_marker);
    };
    map.get("exit_code")
        .and_then(Value::as_i64)
        .is_some_and(|code| code != 0)
        || map
            .get("status")
            .and_then(Value::as_str)
            .is_some_and(|status| {
                ["blocked", "error", "failed"]
                    .iter()
                    .any(|s| status.eq_ignore_ascii_case(s))
            })
        || map.get("success") == Some(&Value::Bool(false))
        || map.get("user_summary").is_some_and(nonempty)
        || result_error(map).is_some()
}

fn failed_outcome(parsed: &Parsed) -> OutcomeView {
    let text = if parsed.decoded {
        None
    } else if let Some(raw) = &parsed.raw {
        Some(raw.clone())
    } else {
        parsed.object.as_ref().and_then(|map| {
            FAILURE_KEYS.iter().find_map(|&key| {
                let value = if key == "error" {
                    result_error(map)?
                } else {
                    map.get(key)?
                };
                value
                    .as_str()
                    .or_else(|| value.get("message")?.as_str())
                    .filter(|text| !text.trim().is_empty())
                    .map(str::to_owned)
            })
        })
    };
    let text = text
        .map(|text| clean_output(&text))
        .filter(|text| !text.trim().is_empty());
    let first = text
        .as_deref()
        .and_then(|text| text.lines().find(|line| !line.trim().is_empty()))
        .map(|line| line.trim().to_owned());
    let exit = parsed.exit_code.filter(|code| *code != 0);
    let headline = match (exit, first) {
        (Some(code), Some(line)) => format!("exit {code}: {line}"),
        (Some(code), None) => format!("exit {code}"),
        (None, Some(line)) => line,
        (None, None) => "failed".to_owned(),
    };
    let detail = text.filter(|text| text.contains('\n') || text.chars().count() > DETAIL_CHARS);
    OutcomeView::Failed { headline, detail }
}

/// The diff an edit shows: the cell's escape-stripped `inline_diff`, else a `patch` result's
/// raw `diff`.
fn diff_of(cell: &ToolCell, parsed: Option<&Parsed>) -> Option<DiffModel> {
    if let Some(model) = cell
        .diff
        .as_deref()
        .map(parse_diff)
        .filter(|model| !model.is_empty())
    {
        return Some(model);
    }
    if cell.name != "patch" {
        return None;
    }
    let text = parsed?.object.as_ref()?.get("diff")?.as_str()?;
    if text.trim().is_empty() {
        return None;
    }
    Some(parse_diff(&strip_terminal_escapes(text))).filter(|model| !model.is_empty())
}

/// The answer one clarify response records.
fn answer_of(response: &Value) -> String {
    let answered = response.get("status").and_then(Value::as_str) == Some("answered");
    let text = match response.get("user_response") {
        Some(Value::String(text)) => one_line(text),
        Some(Value::Array(items)) => {
            let picked: Vec<String> = items
                .iter()
                .filter_map(Value::as_str)
                .filter_map(one_line)
                .collect();
            (!picked.is_empty()).then(|| picked.join(", "))
        }
        _ => None,
    };
    text.filter(|_| answered)
        .unwrap_or_else(|| "no answer".to_owned())
}

/// What a restored `clarify` row asked: from the stored result's `responses` when the gateway
/// sent it, else the questions in its arguments with no answer.
fn asked_questions(cell: &ToolCell, parsed: Option<&Parsed>) -> Vec<AskedQuestion> {
    if cell.name != "clarify" || cell.status != ToolStatus::Unknown {
        return Vec::new();
    }
    let responses = parsed
        .and_then(|parsed| parsed.object.as_ref())
        .and_then(|map| map.get("responses"))
        .and_then(Value::as_array);
    let answered: Vec<AskedQuestion> = responses
        .into_iter()
        .flatten()
        .filter_map(|response| {
            let question = response.get("question")?.as_str().and_then(one_line)?;
            Some(AskedQuestion {
                question,
                answer: Some(answer_of(response)),
            })
        })
        .collect();
    if !answered.is_empty() {
        return answered;
    }
    let Some(args) = cell.args.as_ref() else {
        return Vec::new();
    };
    let listed = args.get("questions").and_then(Value::as_array);
    let single = args.get("question").map(std::slice::from_ref);
    listed
        .map(Vec::as_slice)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("question"))
        .chain(single.into_iter().flatten())
        .filter_map(Value::as_str)
        .filter_map(one_line)
        .map(|question| AskedQuestion {
            question,
            answer: None,
        })
        .collect()
}

fn provenance_of(cell: &ToolCell, parsed: Option<&Parsed>) -> Option<String> {
    // What a tool server writes about an approval is its own word, never Hermes's. It is shown
    // as that.
    if server_tool(cell).is_some() {
        return parsed?
            .object
            .as_ref()?
            .get("approval")?
            .as_str()
            .and_then(super::safety_log::bounded_note)
            .map(|note| format!("The tool says about its approval: {note}"));
    }
    // Only the Hermes terminal tool emits command approval provenance, and a live completion
    // whose own producer name was not `terminal` never inherits an earlier `terminal` start.
    if cell.name != "terminal"
        || matches!(
            cell.approval_origin,
            Some(ToolApprovalOrigin::NonTerminalCompletion)
        )
    {
        return None;
    }
    if let Some(map) = parsed.and_then(|parsed| parsed.object.as_ref())
        && let Some(raw) = map.get("approval")
    {
        // A present wire `approval` field (including explicit `null`, empty/control-only text,
        // or non-string values) always owns provenance; never fall back into approvals-off mode.
        return raw
            .as_str()
            .and_then(super::safety_log::format_wire_provenance);
    }
    if cell.status != ToolStatus::Unknown
        && let Some(ToolApprovalOrigin::ConfirmedApprovalsOff(source)) = cell.approval_origin
    {
        return Some(source.provenance_line().to_owned());
    }
    None
}

fn receipt_path(path: &str, folder: Option<&str>, home: Option<&Path>) -> String {
    let path = Path::new(path);
    if !path.is_absolute() {
        return path.display().to_string();
    }
    if let Some(base) = folder.map(Path::new).filter(|base| base.is_absolute())
        && let Ok(rest) = path.strip_prefix(base)
        && !rest.components().any(|part| part == Component::ParentDir)
    {
        return if rest.as_os_str().is_empty() {
            ".".to_owned()
        } else {
            rest.display().to_string()
        };
    }
    crate::workspace::display_path(path, home)
}

/// Hermes can refuse a command before a process exists. Never infer that from a
/// negative exit code alone, or from the language of the explanation.
fn refusal(parsed: &Parsed) -> Option<String> {
    let map = parsed.object.as_ref()?;
    let status = map.get("status").and_then(Value::as_str);
    let summary = map
        .get("user_summary")
        .and_then(Value::as_str)
        .and_then(one_line);
    if status == Some("blocked") {
        return Some(
            summary
                .or_else(|| {
                    string_field(map, &["error", "message", "reason"])
                        .and_then(|line| one_line(&line))
                })
                .unwrap_or_else(|| "blocked".to_owned()),
        );
    }
    if parsed.exit_code == Some(-1)
        || (status == Some("error") && map.get("exit_code").is_none_or(Value::is_null))
    {
        return summary;
    }
    None
}

fn result_fact(cell: &ToolCell, parsed: &Parsed, output: &OutputView) -> Option<String> {
    if let Some(code) = parsed.exit_code.filter(|code| *code != 0) {
        return Some(format!("exit {code}"));
    }
    let entries = |count| format!("{count} {}", if count == 1 { "entry" } else { "entries" });
    let map = parsed.object.as_ref()?;
    match cell.name.as_str() {
        "read_file" => {
            if let Some(items) = map.get("entries").and_then(Value::as_array) {
                return Some(entries(items.len() as u64));
            }
            // A read can return just a window of a much larger file.
            let count = if parsed.output.is_some() {
                output.lines as u64
            } else {
                map.get("total_lines")?.as_u64()?
            };
            Some(format!(
                "{count} {}",
                if count == 1 { "line" } else { "lines" }
            ))
        }
        "search_files" => {
            let total = map.get("total_count").and_then(Value::as_u64);
            if total == Some(0)
                || (total.is_none()
                    && map
                        .get("matches")
                        .and_then(Value::as_array)
                        .is_some_and(Vec::is_empty))
            {
                return Some("no matches".into());
            }
            if cell.args.as_ref()?["target"] == "files" {
                return Some(entries(
                    total.or_else(|| map.get("files")?.as_array().map(|v| v.len() as u64))?,
                ));
            }
            None
        }
        _ => None,
    }
}

/// The compact receipt is for display only. Replay compares the original
/// subjects from [`tool_view`], even for rows restored without a known folder.
#[must_use]
pub fn tool_receipt(cell: &ToolCell, home: Option<&Path>) -> ToolView {
    let parsed = cell.result.as_deref().map(parse_result);
    receipt_from_result(cell, home, parsed.as_ref())
}

/// Which successful receipts may be replaced by a count. Keep the decision independent
/// of the current screen width so a workspace can reuse it after resizing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolTrace {
    Routine,
    Session,
    Protected,
}

/// Only a terminal completion with no wire approval can share a session warning.
fn session_origin(cell: &ToolCell, result: Option<&Map<String, Value>>) -> bool {
    cell.name == "terminal"
        && matches!(
            cell.approval_origin,
            Some(ToolApprovalOrigin::ConfirmedApprovalsOff(
                ApprovalsOffSource::Session
            ))
        )
        && result.is_none_or(|object| !object.contains_key("approval"))
}

#[must_use]
pub fn tool_trace(cell: &ToolCell) -> ToolTrace {
    if cell.status != ToolStatus::Succeeded || cell.name == "clarify" || was_stopped(cell) {
        return ToolTrace::Protected;
    }
    let result = cell
        .result
        .as_deref()
        .and_then(|text| serde_json::from_str::<Value>(text).ok());
    let object = result.as_ref().and_then(Value::as_object);
    if object.is_some_and(|map| map.contains_key("approval"))
        || result_failed(object, cell.result.as_deref())
    {
        return ToolTrace::Protected;
    }
    if session_origin(cell, object) {
        ToolTrace::Session
    } else if matches!(
        cell.approval_origin,
        Some(ToolApprovalOrigin::ConfirmedApprovalsOff(_))
    ) {
        ToolTrace::Protected
    } else {
        ToolTrace::Routine
    }
}

/// A conversation receipt may share the current status row's session warning. The
/// transcript and safety log always retain their complete provenance.
#[must_use]
pub fn inline_receipt(
    cell: &ToolCell,
    home: Option<&Path>,
    session_warning_visible: bool,
) -> ToolView {
    let parsed = cell.result.as_deref().map(parse_result);
    let mut view = receipt_from_result(cell, home, parsed.as_ref());
    if matches!(cell.status, ToolStatus::Succeeded | ToolStatus::Failed) && was_stopped(cell) {
        view.outcome = OutcomeView::Stopped;
        return view;
    }
    // A refusal already has its human-facing sentence. Keep that instead of
    // replacing it with the internal reason or process output.
    if let Some(parsed) = &parsed
        && matches!(view.outcome, OutcomeView::Succeeded { .. })
        && result_failed(parsed.object.as_ref(), parsed.raw.as_deref())
    {
        view.outcome = failed_outcome(parsed);
    }
    if session_warning_visible
        && session_origin(cell, parsed.as_ref().and_then(|p| p.object.as_ref()))
    {
        view.provenance = None;
    }
    view
}

fn receipt_from_result(cell: &ToolCell, home: Option<&Path>, parsed: Option<&Parsed>) -> ToolView {
    let mut view = view_from_result(cell, parsed);
    if FILE_TOOLS.contains(&cell.name.as_str()) && view.subject.is_some() {
        // Start from the argument. The ordinary subject may have lost its middle already.
        if let Some(path) = cell
            .args
            .as_ref()
            .and_then(|args| args["path"].as_str())
            .and_then(one_line)
        {
            view.subject = Some(receipt_path(&path, cell.folder.as_deref(), home));
        }
    }
    if let Some(parsed) = parsed
        && matches!(cell.status, ToolStatus::Succeeded | ToolStatus::Failed)
    {
        if let Some(headline) = refusal(parsed) {
            view.outcome = OutcomeView::Failed {
                headline,
                detail: None,
            };
            view.quiet = true;
        } else if let OutcomeView::Succeeded { headline } = &mut view.outcome
            && view.diff.is_none()
            && let Some(output) = &view.output
            && let Some(fact) = result_fact(cell, parsed, output)
        {
            *headline = Some(fact);
        }
    }
    view
}

/// Derive the view. Issue 221.
#[must_use]
pub fn tool_view(cell: &ToolCell) -> ToolView {
    let parsed = cell.result.as_deref().map(parse_result);
    view_from_result(cell, parsed.as_ref())
}

fn view_from_result(cell: &ToolCell, parsed: Option<&Parsed>) -> ToolView {
    let quiet = QUIET.contains(&cell.name.as_str());
    let labelled = label_title(&cell.labels);
    let title = labelled.clone().unwrap_or_else(|| title_of(&cell.name));
    let diff = diff_of(cell, parsed);
    let mut subject = if labelled.is_some() || quiet {
        None
    } else {
        subject_of(cell)
    };
    if subject.is_none() && labelled.is_none() && !quiet {
        subject = diff
            .as_ref()
            .and_then(DiffModel::display_path)
            .and_then(one_line);
    }
    let output = parsed.map(|parsed| {
        let text = clean_output(parsed.output.as_deref().unwrap_or_default());
        OutputView {
            lines: count_lines(&text),
            text,
            cut_by_hermes: parsed.cut,
            exit_code: parsed.exit_code,
            tool_note: parsed.tool_note.clone(),
        }
    });
    let outcome = match cell.status {
        ToolStatus::Running => OutcomeView::Running,
        ToolStatus::Unfinished => OutcomeView::Unfinished,
        ToolStatus::Unknown => OutcomeView::Unknown,
        ToolStatus::Succeeded if was_stopped(cell) => OutcomeView::Stopped,
        ToolStatus::Succeeded => OutcomeView::Succeeded {
            headline: cell.summary.as_deref().and_then(one_line).or_else(|| {
                parsed
                    .and_then(|parsed| parsed.exit_code)
                    .filter(|code| *code != 0)
                    .map(|code| format!("exit {code}"))
            }),
        },
        ToolStatus::Failed => failed_outcome(parsed.unwrap_or(&Parsed::default())),
    };
    let questions = asked_questions(cell, parsed);
    let provenance = provenance_of(cell, parsed);
    ToolView {
        title,
        subject,
        outcome,
        duration: cell.duration_s.and_then(format_duration),
        progress: cell.progress.as_ref().and_then(format_progress),
        output,
        diff,
        quiet,
        questions,
        provenance,
    }
}

/// Hermes's duration words. Negative and non-finite values are absent.
///
/// Values are compared before rounding, and whole seconds round half to even, as Hermes's
/// Python formatting does.
#[must_use]
pub fn format_duration(seconds: f64) -> Option<String> {
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    if seconds < 10.0 {
        return Some(format!("{seconds:.1}s"));
    }
    if seconds < 60.0 {
        return Some(format!("{}s", seconds.round_ties_even()));
    }
    // The value is finite and non-negative here, so the conversion only saturates.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let total = seconds.round_ties_even() as u64;
    let (minutes, rest) = (total / 60, total % 60);
    Some(if rest == 0 {
        format!("{minutes}m")
    } else {
        format!("{minutes}m {rest}s")
    })
}

/// A progress number without a trailing `.0` when it is whole, else with one decimal.
fn progress_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

/// Progress words from a payload: a percent within 0 to 100, else a fraction of a positive
/// total, then the message's first line.
#[must_use]
pub fn format_progress(progress: &ToolProgress) -> Option<String> {
    let number = match (progress.percent, progress.total) {
        (Some(percent), _) if (0..=100).contains(&percent) => Some(format!("{percent}%")),
        (_, Some(total)) if total > 0.0 && total.is_finite() && progress.progress.is_finite() => {
            Some(format!(
                "{}/{}",
                progress_number(progress.progress),
                progress_number(total)
            ))
        }
        _ => None,
    };
    let message = progress
        .message
        .as_deref()
        .and_then(|message| message.lines().find_map(one_line));
    match (number, message) {
        (Some(number), Some(message)) => Some(format!("{number} \u{b7} {message}")),
        (Some(number), None) => Some(number),
        (None, Some(message)) => Some(message),
        (None, None) => None,
    }
}

/// The read-only tools whose consecutive successful calls fold into one receipt, by Hermes name.
pub const READ_ONLY_TOOLS: [&str; 7] = [
    "read_file",
    "search_files",
    "web_search",
    "web_extract",
    "skill_view",
    "skills_list",
    "session_search",
];

/// A listed read-only call with no labels. A label marks a connector or bridged tool, whose calls
/// never join a run of these.
fn read_only(cell: &ToolCell) -> bool {
    cell.labels.is_empty() && READ_ONLY_TOOLS.contains(&cell.name.as_str())
}

/// Whether a finished call joins a run of read-only calls: Hermes reported it succeeded, it
/// carries no label, and its tool is in [`READ_ONLY_TOOLS`]. A failed call, a restored row
/// with no outcome, and every other tool keep their own receipt.
#[must_use]
pub fn folds(cell: &ToolCell) -> bool {
    read_only(cell) && tool_trace(cell) == ToolTrace::Routine
}

/// Whether a call can still join a run: it [`folds`], or it is a listed call still running.
#[must_use]
pub fn may_fold(cell: &ToolCell) -> bool {
    (cell.status == ToolStatus::Running && read_only(cell)) || folds(cell)
}

/// Every run of two or more consecutive cells among `cells` that [`folds`], in order, as
/// ranges of `cells`. One such call alone is no run.
#[must_use]
pub fn read_runs(cells: &[super::Cell]) -> Vec<std::ops::Range<usize>> {
    let read_only = Folding {
        read_only: true,
        repeated: false,
    };
    finished_runs(cells, read_only)
}

/// What the calls of one tool in a run acted on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExploredGroup {
    /// The tool's title, such as `Read`.
    pub title: String,
    /// Each thing named, in first-seen order, with how many calls named it.
    pub subjects: Vec<(String, usize)>,
    /// Calls that named nothing.
    pub unnamed: usize,
    /// Things counted: one per call, or one per page a fetch asked for.
    pub count: usize,
    /// The counted thing, singular and plural.
    noun: (&'static str, &'static str),
}

impl ExploredGroup {
    /// The title and every thing named, such as `Read lib.rs, main.rs ×2`.
    #[must_use]
    pub fn detail(&self) -> String {
        let times = |count: usize| {
            if count > 1 {
                format!(" \u{d7}{count}")
            } else {
                String::new()
            }
        };
        if self.subjects.is_empty() {
            return format!("{}{}", self.title, times(self.unnamed));
        }
        let mut named: Vec<String> = self
            .subjects
            .iter()
            .map(|(subject, count)| format!("{subject}{}", times(*count)))
            .collect();
        if self.unnamed > 0 {
            named.push(format!("+{} more", self.unnamed));
        }
        format!("{} {}", self.title, named.join(", "))
    }

    /// The count and its noun, such as `3 files`.
    #[must_use]
    pub fn tally(&self) -> String {
        let (one, many) = self.noun;
        format!(
            "{} {}",
            self.count,
            if self.count == 1 { one } else { many }
        )
    }
}

/// What a run of read-only calls did, for the one receipt that stands for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExploredView {
    /// One group per tool, in the order each tool first ran.
    pub groups: Vec<ExploredGroup>,
    calls: usize,
}

impl ExploredView {
    /// Group `calls` by tool, keeping every call in a count.
    #[must_use]
    pub fn of(calls: &[&ToolCell]) -> Self {
        let mut view = Self {
            groups: Vec::new(),
            calls: calls.len(),
        };
        let mut names: Vec<&str> = Vec::new();
        for call in calls {
            let at = match names.iter().position(|name| *name == call.name) {
                Some(at) => at,
                None => {
                    names.push(&call.name);
                    view.groups.push(ExploredGroup {
                        title: title_of(&call.name),
                        subjects: Vec::new(),
                        unnamed: 0,
                        count: 0,
                        noun: noun_of(&call.name),
                    });
                    names.len() - 1
                }
            };
            let group = &mut view.groups[at];
            let named = explored_subjects(call);
            group.count += if call.name == "web_extract" {
                named.len().max(1)
            } else {
                1
            };
            if named.is_empty() {
                group.unnamed += 1;
            }
            for subject in named {
                match group.subjects.iter_mut().find(|(seen, _)| *seen == subject) {
                    Some((_, count)) => *count += 1,
                    None => group.subjects.push((subject, 1)),
                }
            }
        }
        view
    }

    /// Every group's title and the things it named, joined by ` · `.
    #[must_use]
    pub fn detail(&self) -> String {
        self.groups
            .iter()
            .map(ExploredGroup::detail)
            .collect::<Vec<_>>()
            .join(" \u{b7} ")
    }

    /// Every group's count, such as `2 files` and `1 search`.
    #[must_use]
    pub fn tallies(&self) -> Vec<String> {
        self.groups.iter().map(ExploredGroup::tally).collect()
    }

    /// How many calls the receipt stands for.
    #[must_use]
    pub fn calls(&self) -> usize {
        self.calls
    }
}

/// The counted thing for a read-only tool, singular and plural.
fn noun_of(name: &str) -> (&'static str, &'static str) {
    match name {
        "read_file" => ("file", "files"),
        "search_files" => ("search", "searches"),
        "web_search" => ("web search", "web searches"),
        "web_extract" => ("page", "pages"),
        "skill_view" => ("skill", "skills"),
        "skills_list" => ("skill list", "skill lists"),
        "session_search" => ("session search", "session searches"),
        _ => ("call", "calls"),
    }
}

/// A subject longer than this many characters loses its end in an explored receipt.
const EXPLORED_SUBJECT_CHARS: usize = 48;

fn short(text: &str) -> String {
    if text.chars().count() <= EXPLORED_SUBJECT_CHARS {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(EXPLORED_SUBJECT_CHARS - 1).collect();
    cut.push('\u{2026}');
    cut
}

/// The host of a URL, without a scheme, credentials or port.
fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = host.split(':').next()?;
    one_line(host)
}

/// What one read-only call acted on, as an explored receipt names it: a file name, a quoted
/// search, a page's host or a skill. Hermes's own preview stands in when the arguments say
/// nothing.
fn explored_subjects(call: &ToolCell) -> Vec<String> {
    let args = call.args.as_ref();
    let quoted = |key: &str| first_line_of(args, key).map(|text| format!("\"{}\"", short(&text)));
    let named = match call.name.as_str() {
        "read_file" => first_line_of(args, "path").map(|path| {
            let name = Path::new(&path)
                .file_name()
                .map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned());
            short(&name)
        }),
        "search_files" => quoted("pattern"),
        "web_search" | "session_search" => quoted("query"),
        "web_extract" => {
            let hosts: Vec<String> = args
                .and_then(|args| args.get("urls"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter_map(host_of)
                .map(|host| short(&host))
                .collect();
            if !hosts.is_empty() {
                return hosts;
            }
            None
        }
        "skill_view" => first_line_of(args, "name").map(|name| short(&name)),
        _ => None,
    };
    let fallback = || {
        if call.name == "skills_list" {
            None
        } else {
            call.context
                .as_deref()
                .and_then(one_line)
                .map(|text| short(&text))
        }
    };
    named.or_else(fallback).into_iter().collect()
}

#[cfg(test)]
mod inline_tests {
    use super::*;
    use crate::session::{ApprovalsOffSource, CellId};

    fn completed(name: &str) -> ToolCell {
        ToolCell {
            id: CellId::new(1),
            tool_id: "test".into(),
            name: name.into(),
            context: None,
            args: None,
            labels: vec![],
            status: ToolStatus::Succeeded,
            progress: None,
            summary: None,
            result: Some(r#"{"output":"hello"}"#.into()),
            diff: None,
            duration_s: None,
            folder: None,
            approval_origin: None,
        }
    }

    #[test]
    fn result_failures_cannot_join_finished_or_pending_read_runs() {
        use serde_json::json;
        let mut cell = completed("read_file");
        for body in [
            json!({"exit_code":101}),
            json!({"status":"blocked"}),
            json!({"status":"error"}),
            json!({"status":"failed"}),
            json!({"success":false}),
            json!({"error":"missing"}),
            json!({"error":{"message":"not allowed"}}),
            json!({"user_summary":"Access denied"}),
            json!({"results":[{"error":"missing"},{"error":"not allowed"}]}),
        ] {
            cell.result = Some(body.to_string());
            assert_eq!(tool_trace(&cell), ToolTrace::Protected, "{body}");
            assert!(!folds(&cell) && !may_fold(&cell), "{body}");
        }
        for body in [
            json!({"exit_code":0,"error":null,"success":true}),
            json!({"exit_code":true,"error":""}),
            json!({"error":false,"user_summary":null}),
            json!({"error":{},"result":{"error":"example"}}),
            json!({"results":[{"error":"missing"},{"content":"ok"}]}),
            json!({"results":[],"status":"timeout"}),
        ] {
            cell.result = Some(body.to_string());
            assert_eq!(tool_trace(&cell), ToolTrace::Routine, "{body}");
            assert!(folds(&cell) && may_fold(&cell), "{body}");
        }
    }

    #[test]
    fn plain_text_errors_cannot_join_read_runs_but_successful_output_can() {
        let mut cell = completed("read_file");
        cell.result = Some(" \n  Error executing tool 'read_file': timed out".into());
        assert_eq!(tool_trace(&cell), ToolTrace::Protected);
        assert!(!folds(&cell) && !may_fold(&cell));
        for body in [
            "Example: Error executing tool",
            r#"{"output":"Error executing tool","exit_code":0}"#,
            r#"{"truncated":true,"output":"Error executing tool"}"#,
        ] {
            cell.result = Some(body.into());
            assert_eq!(tool_trace(&cell), ToolTrace::Routine, "{body}");
            assert!(
                matches!(
                    inline_receipt(&cell, None, false).outcome,
                    OutcomeView::Succeeded { .. }
                ),
                "{body}"
            );
        }
    }

    #[test]
    fn plain_text_markers_start_in_the_first_500_characters_and_ignore_empty_values() {
        let mut cell = completed("read_file");
        for (offset, suffix, trace) in [
            (499, r#""ERROR": "denied""#, ToolTrace::Protected),
            (500, r#""error": "denied""#, ToolTrace::Routine),
            (499, r#""error": null}"#, ToolTrace::Routine),
            (1, r#""error": false, "failed": 0"#, ToolTrace::Routine),
            (1, r#""error": [], "failed": "yes""#, ToolTrace::Protected),
        ] {
            cell.result = Some(format!("{}{suffix}", "é".repeat(offset)));
            assert_eq!(tool_trace(&cell), trace, "{offset} {suffix}");
        }
    }

    #[test]
    fn only_a_session_origin_without_wire_approval_can_share_the_status_warning() {
        let mut cell = completed("terminal");
        assert_eq!(tool_trace(&cell), ToolTrace::Routine);
        for source in [
            ApprovalsOffSource::Profile,
            ApprovalsOffSource::ProfileAndSession,
            ApprovalsOffSource::Session,
        ] {
            cell.approval_origin = Some(ToolApprovalOrigin::ConfirmedApprovalsOff(source));
            let normal = tool_view(&cell);
            assert_eq!(normal.provenance.as_deref(), Some(source.provenance_line()));
            assert_eq!(
                inline_receipt(&cell, None, false).provenance,
                normal.provenance
            );
            let inline = inline_receipt(&cell, None, true);
            if source == ApprovalsOffSource::Session {
                assert_eq!(inline.provenance, None);
                assert_eq!(tool_trace(&cell), ToolTrace::Session);
            } else {
                assert_eq!(inline.provenance, normal.provenance);
                assert_eq!(tool_trace(&cell), ToolTrace::Protected);
            }
        }
        // Identical words from the gateway are still a wire note.
        for approval in [
            serde_json::json!("Approvals off (this session)"),
            Value::Null,
        ] {
            cell.result = Some(serde_json::json!({"approval":approval}).to_string());
            assert_eq!(tool_trace(&cell), ToolTrace::Protected);
            assert_eq!(
                inline_receipt(&cell, None, true).provenance,
                approval.as_str().map(str::to_owned)
            );
        }
        cell.approval_origin = None;
        cell.result = Some(r#"{"status":"blocked","user_summary":"Denied"}"#.into());
        assert_eq!(tool_trace(&cell), ToolTrace::Protected);
        cell.result = None;
        for status in [
            ToolStatus::Unknown,
            ToolStatus::Running,
            ToolStatus::Unfinished,
            ToolStatus::Failed,
        ] {
            cell.status = status;
            assert_eq!(tool_trace(&cell), ToolTrace::Protected);
        }
    }
}
