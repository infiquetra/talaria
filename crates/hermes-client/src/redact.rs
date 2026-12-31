//! Redaction, URL cleaning and the secret scan.
//!
//! [`Redactor`] is a pure function over one decoded frame plus the map from open server-request
//! ids to their methods. Nothing it returns holds a withheld value. The rules are those of the
//! frame log format (`docs/formats/frame-log.md`): a method deny-set, a key-name net, URLs by
//! position, the ticket subprotocol, and answers to server requests by correlation.

use std::collections::{HashMap, VecDeque};

use serde_json::{Map, Value};

use flight_recorder::redact::{
    MAX_EMBEDDED_JSON_BYTES, MAX_EMBEDDED_JSON_DEPTH, TICKET_PREFIX, clean_url, is_free_text_key,
    may_hold_unparsed_url, parse_embedded_json,
};
pub use flight_recorder::redact::{
    REDACTED, ScanHit, is_loopback_host, is_suspicious_key, redact_url, scan_for_secrets,
    scan_literals,
};

use crate::record::RecordError;

/// The most open server requests the redactor remembers. The oldest is dropped first.
const OPEN_REQUEST_LIMIT: usize = 1_024;

/// Each method and the keys withheld at any depth below its `params`.
const DENY_SET: &[(&str, &[&str])] = &[
    ("clarify.respond", &["answer"]),
    ("clarify.lock", &["answer"]),
    ("clarify", &["answers"]),
    ("sudo.respond", &["password"]),
    ("secret.respond", &["value"]),
    ("terminal.read.respond", &["text"]),
    ("model.save_key", &["api_key"]),
    ("mcp.servers.set_api_key", &["value"]),
    ("mcp.servers.oauth.callback", &["code", "state"]),
    ("connection.respond", &["env"]),
    ("config.set", &["value"]),
    ("vault.add", &["secret"]),
    ("vault.update", &["secret"]),
    ("mcp.servers.add", &["config"]),
    ("plugins.manage", &["values"]),
    ("diagnostics.share_nous", &["extra_files"]),
    ("vault.unlock", &["password"]),
    (
        "client.hello",
        &["session_epochs", "session_profiles", "watermarks"],
    ),
    ("groups.members.update", &["target"]),
    ("groups.peer.reachable", &["profiles"]),
    ("session.create", &["api_key", "client_env"]),
    ("session.resume", &["api_key"]),
    ("file.attach", &["path", "data_url", "name"]),
    ("image.attach", &["path"]),
    (
        "image.attach_bytes",
        &["content_base64", "data", "filename", "ext"],
    ),
    ("image.detach", &["path"]),
    (
        "pdf.attach",
        &["content_base64", "data", "filename", "path"],
    ),
    ("media.attach", &["path"]),
    (
        "media.attach_bytes",
        &["content_base64", "data", "filename", "ext"],
    ),
    ("prompt.submit", &["path", "reply_to"]),
    ("prompt.replace_queued", &["path", "reply_to"]),
    ("session.steer", &["attachments"]),
    ("session.redirect", &["attachments"]),
    ("request.answer", &["result"]),
];

/// The calls whose answers hold what another program wrote on this computer, or a whole
/// conversation at once. An error of these calls keeps its code only.
const PRIVATE_ANSWERS: [&str; 5] = [
    "session.foreign.list",
    "session.foreign.preview",
    "session.foreign.import",
    "session.history",
    "session.export",
];

/// The `source` that Hermes writes on a session it imported from another program.
const OTHER_PROGRAMS: [&str; 2] = ["claude-code", "codex-cli"];

/// The words of a listed session. Its ids and counts are kept.
const LISTED_WORDS: [&str; 8] = [
    "title",
    "root_title",
    "preview",
    "last_reply",
    "cwd",
    "workspace",
    "git_branch",
    "excerpt",
];

/// The reason written when the text of another program was withheld.
const OTHER_PROGRAM: &str = "other-program";

/// The reason written when the path of an instruction file was withheld.
const INSTRUCTION_FILE: &str = "instruction-file";

/// The two keys of an `approval` answer that are kept.
const APPROVAL_KEYS: [&str; 2] = ["choice", "all"];

/// One withheld value: where it was and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redaction {
    pub path: String,
    pub reason: String,
}

/// The result of redacting one text.
#[derive(Debug, Clone, PartialEq)]
pub struct Redacted {
    /// `None` when the text was not valid JSON.
    pub frame: Option<serde_json::Value>,
    pub redactions: Vec<Redaction>,
    pub parse_error: Option<String>,
}

/// The ids of open server requests, keyed by the id's JSON text, oldest first.
#[derive(Debug, Default)]
pub(crate) struct OpenRequests {
    methods: HashMap<String, String>,
    order: VecDeque<String>,
}

impl OpenRequests {
    pub(crate) fn remember(&mut self, id: &Value, method: &str) {
        let key = id.to_string();
        if self.methods.contains_key(&key) {
            // A re-delivered request keeps the method it had and becomes the newest.
            self.order.retain(|known| known != &key);
            self.order.push_back(key);
            return;
        }
        self.methods.insert(key.clone(), method.to_owned());
        self.order.push_back(key);
        while self.order.len() > OPEN_REQUEST_LIMIT {
            if let Some(oldest) = self.order.pop_front() {
                self.methods.remove(&oldest);
            }
        }
    }

    pub(crate) fn take(&mut self, id: &Value) -> Option<String> {
        let key = id.to_string();
        let method = self.methods.remove(&key)?;
        self.order.retain(|known| known != &key);
        Some(method)
    }
}

/// Redacts frames and remembers the method of each open server request.
pub struct Redactor {
    open: OpenRequests,
    /// The requests of Talaria whose answers are private, until they are answered.
    private: OpenRequests,
    substitutions: Vec<(String, String)>,
}

impl std::fmt::Debug for Redactor {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let pairs = self
            .substitutions
            .iter()
            .map(|(_, replacement)| format!("<redacted> -> {replacement}"))
            .collect::<Vec<_>>()
            .join(", ");
        formatter
            .debug_struct("Redactor")
            .field("substitutions", &format_args!("[{pairs}]"))
            .finish()
    }
}

impl Redactor {
    /// Needles under four characters are refused: they could be neither replaced reliably nor
    /// proved absent.
    pub fn new(substitutions: Vec<(String, String)>) -> Result<Redactor, RecordError> {
        if substitutions
            .iter()
            .any(|(needle, _)| needle.chars().count() < 4)
        {
            return Err(RecordError::NeedleTooShort);
        }
        let mut substitutions = substitutions;
        substitutions.sort_by_key(|(needle, _)| std::cmp::Reverse(needle.chars().count()));
        Ok(Redactor {
            open: OpenRequests::default(),
            private: OpenRequests::default(),
            substitutions,
        })
    }

    /// Redact a frame from the gateway. Learns server requests and forgets cancelled ones.
    pub fn redact_inbound(&mut self, text: &str) -> Redacted {
        self.redact(text, false)
    }

    /// Redact a frame from Talaria. Answers to server requests are withheld by correlation.
    pub fn redact_outbound(&mut self, text: &str) -> Redacted {
        self.redact(text, true)
    }

    /// Apply the substitutions, longest needle first, to one string.
    pub(crate) fn substitute(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for (needle, replacement) in &self.substitutions {
            if out.contains(needle.as_str()) {
                out = out.replace(needle.as_str(), replacement);
            }
        }
        out
    }

    fn redact(&mut self, text: &str, outbound: bool) -> Redacted {
        let parsed = serde_json::from_str::<Value>(text).or_else(|error| {
            // An inbound frame gets the same bare Infinity/NaN repair the live reader applies,
            // so the recording holds the frame the client acted on and a replay matches it.
            match crate::rpc::parse_frame_repaired(text.as_bytes()) {
                Some((frame, _)) if !outbound => Ok(frame),
                _ => Err(error),
            }
        });
        let frame: Value = match parsed {
            Ok(frame) => frame,
            Err(error) => {
                // serde_json's message is a position and an expectation; it never quotes input.
                return Redacted {
                    frame: None,
                    redactions: Vec::new(),
                    parse_error: Some(error.to_string()),
                };
            }
        };
        self.redact_decoded(frame, outbound)
    }

    pub(crate) fn redact_decoded(&mut self, mut frame: Value, outbound: bool) -> Redacted {
        if !outbound {
            self.learn(&frame);
        }
        let mut walk = Walk {
            redactions: Vec::new(),
            open: &mut self.open,
            substitutions: &self.substitutions,
            outbound,
            json_depth: 0,
        };
        match &mut frame {
            Value::Array(items) => {
                for (index, item) in items.iter_mut().enumerate() {
                    walk.other_program(item, &index.to_string(), &mut self.private);
                    walk.frame(item, &index.to_string());
                }
            }
            other => {
                walk.other_program(other, "", &mut self.private);
                walk.frame(other, "");
            }
        }
        let redactions = walk.redactions;
        let frame = self.substitute_value(frame);
        Redacted {
            frame: Some(frame),
            redactions,
            parse_error: None,
        }
    }

    /// Fill and empty the open-request map from one inbound frame (a batch is its elements).
    pub(crate) fn learn(&mut self, frame: &Value) {
        match frame {
            Value::Array(items) => items.iter().for_each(|item| self.learn_one(item)),
            other => self.learn_one(other),
        }
    }

    pub(crate) fn server_method(&self, id: &Value) -> Option<&str> {
        self.open.methods.get(&id.to_string()).map(String::as_str)
    }

    pub(crate) fn forget_answers(&mut self, frame: &Value) {
        match frame {
            Value::Array(items) => items.iter().for_each(|item| self.forget_answers(item)),
            Value::Object(object) => {
                let id = match object.get("method").and_then(Value::as_str) {
                    Some("request.answer") => frame.pointer("/params/id"),
                    None if object.contains_key("result") || object.contains_key("error") => {
                        object.get("id")
                    }
                    _ => None,
                };
                if let Some(id) = id {
                    self.open.take(id);
                }
            }
            _ => {}
        }
    }

    fn learn_one(&mut self, frame: &Value) {
        let Some(object) = frame.as_object() else {
            return;
        };
        if let Some((id, method)) = server_request(object) {
            self.open.remember(id, method);
        }
        if let Some(result) = object.get("result").and_then(Value::as_object)
            && let Some(entries) = result.get("open_requests").and_then(Value::as_array)
        {
            for entry in entries.iter().filter_map(Value::as_object) {
                if let Some((id, method)) = server_request(entry) {
                    self.open.remember(id, method);
                }
            }
        }
        // `request.cancel` arrives as an event frame; a top-level method of that name is not
        // what Hermes sends and clears nothing.
        if object.get("method").and_then(Value::as_str) == Some("event")
            && let Some(params) = object.get("params")
            && params.get("type").and_then(Value::as_str) == Some("request.cancel")
            && let Some(id) = params.get("payload").and_then(|payload| payload.get("id"))
        {
            self.open.take(id);
        }
    }

    fn substitute_value(&self, value: Value) -> Value {
        if self.substitutions.is_empty() {
            return value;
        }
        match value {
            Value::String(text) => Value::String(self.substitute(&text)),
            Value::Array(items) => Value::Array(
                items
                    .into_iter()
                    .map(|item| self.substitute_value(item))
                    .collect(),
            ),
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .map(|(key, item)| (self.substitute(&key), self.substitute_value(item)))
                    .collect(),
            ),
            other => other,
        }
    }
}

/// `(id, method)` when the object is a server request: an id, a string method, object params,
/// and no result.
fn server_request(object: &Map<String, Value>) -> Option<(&Value, &str)> {
    let id = object.get("id").filter(|id| !id.is_null())?;
    let method = object.get("method")?.as_str()?;
    object.get("params")?.as_object()?;
    if object.contains_key("result") {
        return None;
    }
    Some((id, method))
}

/// The keys a listed method withholds below its `params`.
pub(crate) fn deny_keys(method: &str) -> Option<&'static [&'static str]> {
    DENY_SET
        .iter()
        .find(|(listed, _)| *listed == method)
        .map(|(_, keys)| *keys)
}

/// The rules in force at one point of the walk: each withheld key and the method that named it.
type Rules = Vec<(&'static str, &'static str)>;

struct Walk<'a> {
    redactions: Vec<Redaction>,
    open: &'a mut OpenRequests,
    substitutions: &'a [(String, String)],
    outbound: bool,
    json_depth: usize,
}

/// Whether this is an answer to one of the [`PRIVATE_ANSWERS`], by its shape alone. The request
/// can be missing from a recording whose queue was full.
fn is_private_answer(result: &Map<String, Value>) -> bool {
    let has = |key: &str| result.contains_key(key);
    has("sessions") && has("unreadable")
        || has("messages") && has("already_imported")
        || has("messages") && has("count") && !has("session_id")
        || has("content") && has("filename") && has("format")
}

impl Walk<'_> {
    /// Withhold what another program wrote: in the answers of the calls that read it, in the
    /// request that copies it, and in the listed sessions that Hermes made from it.
    fn other_program(&mut self, value: &mut Value, path: &str, private: &mut OpenRequests) {
        let Value::Object(frame) = value else {
            return;
        };
        let id = frame.get("id").filter(|id| !id.is_null()).cloned();
        if self.outbound {
            let method = frame.get("method").and_then(Value::as_str);
            if let (Some(id), Some(method)) = (&id, method) {
                private.take(id);
                if PRIVATE_ANSWERS.contains(&method) {
                    private.remember(id, method);
                }
            }
            let is_import = method == Some("session.mutate")
                && frame
                    .get("params")
                    .and_then(|params| params.get("operation"))
                    == Some(&Value::from("import"));
            if is_import
                && let Some(params) = frame.get_mut("params").and_then(Value::as_object_mut)
                && let Some(payload) = params.get_mut("payload")
            {
                self.withhold(payload, &join(path, "params.payload"), OTHER_PROGRAM.into());
            }
            return;
        }
        let is_answer = frame.contains_key("result") || frame.contains_key("error");
        let is_private = is_answer && id.is_some_and(|id| private.take(&id).is_some());
        if let Some(result) = frame.get_mut("result") {
            let path = join(path, "result");
            if is_private || result.as_object().is_some_and(is_private_answer) {
                self.withhold(result, &path, OTHER_PROGRAM.into());
            } else if let Some(Value::Array(rows)) = result.get_mut("sessions") {
                for (index, row) in rows.iter_mut().enumerate() {
                    self.listed_import(row, &join(&path, &format!("sessions.{index}")));
                }
            } else if let Some(Value::Array(files)) = result.get_mut("context_files") {
                for (index, file) in files.iter_mut().enumerate() {
                    // The label and the state say enough about a file.
                    if let Some(whole) = file.get_mut("path").filter(|whole| !whole.is_null()) {
                        let path = join(&path, &format!("context_files.{index}.path"));
                        self.withhold(whole, &path, INSTRUCTION_FILE.into());
                    }
                }
            }
        }
        if is_private && let Some(Value::Object(error)) = frame.get_mut("error") {
            for (key, child) in error.iter_mut().filter(|(key, _)| *key != "code") {
                let path = join(path, &format!("error.{}", escape(key)));
                self.withhold(child, &path, OTHER_PROGRAM.into());
            }
        }
    }

    fn listed_import(&mut self, row: &mut Value, path: &str) {
        let source = row.get("source").and_then(Value::as_str);
        if !source.is_some_and(|source| OTHER_PROGRAMS.contains(&source)) {
            return;
        }
        let Value::Object(row) = row else {
            return;
        };
        for (key, child) in row.iter_mut() {
            if LISTED_WORDS.contains(&key.as_str()) && !child.is_null() {
                self.withhold(child, &join(path, key), OTHER_PROGRAM.into());
            }
        }
    }

    /// A frame, or one element of a batch: outbound answers are handled here.
    fn frame(&mut self, value: &mut Value, path: &str) {
        if self.outbound
            && let Value::Object(map) = value
            && map.contains_key("id")
            && !map.contains_key("method")
            && (map.contains_key("result") || map.contains_key("error"))
        {
            let method = map.get("id").and_then(|id| self.open.take(id));
            for (key, child) in map.iter_mut() {
                let child_path = self.child_path(path, key);
                if key == "result" {
                    match method.as_deref() {
                        Some("approval") => {
                            self.approval_result(child, &child_path, "server-response:approval");
                        }
                        Some(other) => {
                            self.withhold(child, &child_path, format!("server-response:{other}"));
                        }
                        None => self.withhold(child, &child_path, "server-response:unknown".into()),
                    }
                } else {
                    self.value(child, &child_path, &Vec::new());
                }
            }
            return;
        }
        self.value(value, path, &Vec::new());
    }

    fn value(&mut self, value: &mut Value, path: &str, rules: &Rules) {
        match value {
            Value::Object(map) => self.object(map, path, rules),
            Value::Array(items) => {
                for (index, item) in items.iter_mut().enumerate() {
                    let child_path = join(path, &index.to_string());
                    self.value(item, &child_path, rules);
                }
            }
            Value::String(_) => match value.as_str().map(classify_string) {
                Some(StringEdit::Ticket) => self.withhold(value, path, "ticket".into()),
                Some(StringEdit::Replace(clean)) => {
                    *value = Value::String(clean);
                    self.note(path, "url-credential".into());
                }
                Some(StringEdit::Nested) => {
                    self.redact_embedded_json(value, path, rules);
                }
                None => {}
            },
            _ => {}
        }
    }

    /// Redact JSON that was stored as a string. The original text is kept when nothing inside
    /// it changes, so a nested object that holds no credential keeps its spelling.
    fn redact_embedded_json(&mut self, value: &mut Value, path: &str, rules: &Rules) -> bool {
        let decision = {
            let Some(text) = value.as_str() else {
                return false;
            };
            if self.json_depth >= MAX_EMBEDDED_JSON_DEPTH || text.len() > MAX_EMBEDDED_JSON_BYTES {
                if may_hold_unparsed_url(text) {
                    EmbeddedDecision::Withhold
                } else {
                    EmbeddedDecision::Leave
                }
            } else {
                match parse_embedded_json(text) {
                    Some(inner) => EmbeddedDecision::Walk(inner),
                    None => EmbeddedDecision::Leave,
                }
            }
        };
        match decision {
            EmbeddedDecision::Leave => false,
            EmbeddedDecision::Withhold => {
                self.withhold(value, path, "url-credential".into());
                true
            }
            EmbeddedDecision::Walk(mut inner) => {
                let notes = self.redactions.len();
                self.json_depth += 1;
                self.value(&mut inner, path, rules);
                self.json_depth -= 1;
                if self.redactions.len() == notes {
                    false
                } else {
                    *value = Value::String(inner.to_string());
                    true
                }
            }
        }
    }

    fn object(&mut self, map: &mut Map<String, Value>, path: &str, rules: &Rules) {
        // A file approval repeats a shorter preview in the command. Leave a replayable
        // approval without a diff, just like one from a gateway that supplies no preview.
        if !self.outbound && map.get("file_diff").is_some_and(Value::is_object) {
            map.insert("file_diff".into(), Value::Null);
            self.note(&join(path, "file_diff"), "file-approval".into());
            for key in ["command", "description"] {
                if let Some(text) = map.get_mut(key).filter(|v| v.is_string()) {
                    self.withhold(text, &join(path, key), "file-approval".into());
                }
            }
        }
        let method = map.get("method").and_then(Value::as_str).map(str::to_owned);
        let listed = method.as_deref().and_then(|method| {
            DENY_SET
                .iter()
                .find(|(name, _)| *name == method)
                .map(|(name, _)| *name)
        });
        // `request.answer` keeps `params.result` reduced to the approval keys when the request
        // it answers was an approval; the entry leaves the map either way.
        let mut answer_approval = false;
        if listed == Some("request.answer")
            && let Some(id) = map.get("params").and_then(|params| params.get("id"))
        {
            let remembered = if self.outbound {
                self.open.take(id)
            } else {
                None
            };
            answer_approval = remembered.as_deref() == Some("approval");
        }
        for (key, child) in map.iter_mut() {
            let child_path = self.child_path(path, key);
            if self.by_name(key, child, &child_path, rules) {
                continue;
            }
            if key == "params"
                && let Some(method) = listed
            {
                let mut inner = rules.clone();
                inner.extend(
                    deny_keys(method)
                        .unwrap_or(&[])
                        .iter()
                        .map(|k| (*k, method)),
                );
                if answer_approval && let Value::Object(params) = child {
                    self.answer_params(params, &child_path, &inner);
                } else {
                    self.value(child, &child_path, &inner);
                }
            } else {
                self.value(child, &child_path, rules);
            }
        }
    }

    /// Withhold `child` when its key is named by a rule in force, is free text, or is
    /// credential shaped. True when it was withheld.
    fn by_name(&mut self, key: &str, child: &mut Value, path: &str, rules: &Rules) -> bool {
        if let Some((_, method)) = rules.iter().rev().find(|(name, _)| *name == key) {
            self.withhold(child, path, format!("deny-set:{method}"));
        } else if is_free_text_key(key) {
            self.withhold(child, path, "free-text".into());
        } else if is_suspicious_key(key) {
            self.withhold(child, path, "suspicious-key".into());
        } else {
            return false;
        }
        true
    }

    /// The `params` of a `request.answer` for a remembered approval.
    fn answer_params(&mut self, params: &mut Map<String, Value>, path: &str, rules: &Rules) {
        for (key, child) in params.iter_mut() {
            let child_path = self.child_path(path, key);
            if key == "result" {
                self.approval_result(child, &child_path, "server-response:approval");
            } else if !self.by_name(key, child, &child_path, rules) {
                self.value(child, &child_path, rules);
            }
        }
    }

    /// Keep `choice` and `all`, withhold every other key.
    fn approval_result(&mut self, result: &mut Value, path: &str, reason: &str) {
        let Value::Object(map) = result else {
            self.withhold(result, path, reason.to_owned());
            return;
        };
        for (key, child) in map.iter_mut() {
            let child_path = self.child_path(path, key);
            if APPROVAL_KEYS.contains(&key.as_str()) {
                self.value(child, &child_path, &Vec::new());
            } else {
                self.withhold(child, &child_path, reason.to_owned());
            }
        }
    }

    fn withhold(&mut self, value: &mut Value, path: &str, reason: String) {
        *value = Value::String(REDACTED.to_owned());
        self.note(path, reason);
    }

    fn note(&mut self, path: &str, reason: String) {
        self.redactions.push(Redaction {
            path: path.to_owned(),
            reason,
        });
    }

    /// The path of `key` below `path`, written with the substituted key so it matches the frame.
    fn child_path(&self, path: &str, key: &str) -> String {
        let mut key = key.to_owned();
        for (needle, replacement) in self.substitutions {
            if key.contains(needle.as_str()) {
                key = key.replace(needle.as_str(), replacement);
            }
        }
        join(path, &escape(&key))
    }
}

fn join(path: &str, segment: &str) -> String {
    if path.is_empty() {
        segment.to_owned()
    } else {
        format!("{path}.{segment}")
    }
}

/// A `.` or `\` inside a key is written `\.` or `\\`.
fn escape(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for ch in key.chars() {
        if ch == '.' || ch == '\\' {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

enum StringEdit {
    Ticket,
    Replace(String),
    Nested,
}

enum EmbeddedDecision {
    Leave,
    Withhold,
    Walk(Value),
}

fn classify_string(text: &str) -> StringEdit {
    if text.contains(TICKET_PREFIX) {
        StringEdit::Ticket
    } else if let Some(clean) = clean_url(text).filter(|clean| clean != text) {
        StringEdit::Replace(clean)
    } else {
        StringEdit::Nested
    }
}

/// The home directory (`HOME`), the login name (`USER`, else `LOGNAME`) and the host name of
/// this machine, each left out when unset or under four characters.
pub fn local_forbidden_literals() -> Vec<String> {
    let mut literals = Vec::new();
    let mut add = |value: Option<String>| {
        if let Some(value) = value
            && value.chars().count() >= 4
            && !literals.contains(&value)
        {
            literals.push(value);
        }
    };
    add(std::env::var("HOME").ok());
    add(std::env::var("USER")
        .ok()
        .or_else(|| std::env::var("LOGNAME").ok()));
    let host = gethostname::gethostname().to_string_lossy().into_owned();
    // A host name is often written without its domain, so the short form is checked too.
    let short = host.split('.').next().map(str::to_owned);
    add(Some(host));
    add(short);
    literals
}

#[cfg(test)]
mod connector_link_tests {
    use super::{REDACTED, Redactor};
    use serde_json::json;

    #[test]
    fn file_diff_and_command_excerpt_stay_out_of_live_and_waiting_recordings() {
        let approval = json!({
            "kind": "approval", "choices": ["once", "deny"], "prompt_id": "write-1",
            "execution_generation": 2, "command": "write /private/file\n+private text",
            "file_diff": {"path": "/private/file", "diff": "+private text", "partial": true}
        });
        for (frame, path) in [
            (
                json!({"method":"event","params":{"type":"approval.request","payload":approval}}),
                "/params/payload",
            ),
            (
                json!({"id":1,"result":{"prompts":[approval]}}),
                "/result/prompts/0",
            ),
        ] {
            let redacted = Redactor::new(Vec::new())
                .unwrap()
                .redact_inbound(&frame.to_string());
            let frame = redacted.frame.unwrap();
            assert!(!frame.to_string().contains("private"));
            let prompt = frame.pointer(path).unwrap();
            assert!(prompt["file_diff"].is_null());
            assert_eq!(prompt["choices"], approval["choices"]);
        }
    }

    #[test]
    fn the_path_of_an_instruction_file_is_withheld_and_its_label_and_state_stay() {
        let frame = json!({"jsonrpc": "2.0", "id": 1, "result": {"context_files": [
            {"label": "AGENTS.md", "path": "/home/someone/client/AGENTS.md", "status": "loaded"},
            {"label": "SOUL.md", "path": "/home/someone/.hermes/SOUL.md", "status": "empty"},
        ]}});
        let redacted = Redactor::new(Vec::new())
            .expect("empty substitutions")
            .redact_inbound(&frame.to_string());
        let frame = redacted.frame.expect("valid JSON");
        assert!(!frame.to_string().contains("someone"), "{frame}");
        let files = &frame["result"]["context_files"];
        assert_eq!(files[0]["label"], "AGENTS.md");
        assert_eq!(files[1]["status"], "empty");
        assert_eq!(files[1]["path"], REDACTED);
        assert!(redacted.redactions.iter().any(|entry| {
            entry.path == "result.context_files.1.path" && entry.reason == "instruction-file"
        }));
    }

    #[test]
    fn connect_url_is_withheld_by_name_in_replies_and_events() {
        let link = "https://example.invalid/connect/synthetic-link-value";
        let frames = [
            json!({"jsonrpc": "2.0", "id": 1, "result": {"targets": [{"connect_url": link}]}}),
            json!({"jsonrpc": "2.0", "method": "event", "params": {
                "type": "connection.update", "payload": {"targets": [{"connect_url": link}]}
            }}),
        ];
        for frame in frames {
            let redacted = Redactor::new(Vec::new())
                .expect("empty substitutions")
                .redact_inbound(&frame.to_string());
            let encoded = redacted.frame.expect("valid JSON").to_string();
            assert!(!encoded.contains(link));
            assert!(encoded.contains(REDACTED));
            assert!(redacted.redactions.iter().any(|entry| {
                entry.path.ends_with("connect_url") && entry.reason == "free-text"
            }));
        }
    }
}

#[cfg(test)]
mod non_finite_repair_tests {
    use super::Redactor;
    use serde_json::json;

    #[test]
    fn an_inbound_reply_with_bare_infinity_is_recorded_as_the_frame_the_client_read() {
        let text = r#"{"jsonrpc":"2.0","id":7,"result":{"usage":{"cost":Infinity,"rate":NaN}}}"#;
        let redacted = Redactor::new(Vec::new())
            .expect("empty substitutions")
            .redact_inbound(text);
        assert_eq!(redacted.parse_error, None);
        assert_eq!(
            redacted.frame,
            Some(
                json!({"jsonrpc": "2.0", "id": 7, "result": {"usage": {"cost": null, "rate": null}}})
            )
        );
    }

    #[test]
    fn inbound_text_that_no_repair_can_read_still_records_a_parse_error() {
        let redacted = Redactor::new(Vec::new())
            .expect("empty substitutions")
            .redact_inbound(r#"{"id":7,"result":Infinite}"#);
        assert_eq!(redacted.frame, None);
        assert!(redacted.parse_error.is_some());
    }
}
