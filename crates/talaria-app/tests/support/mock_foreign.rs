// Conversations of other programs, their imports and the copies. Included by `mock_gateway.rs`.
//
// Opt-in: without a log these requests are unknown, as on an older gateway. The rules are those of
// the gateway: one import for each log, a receipt for each request id, an id and a title only
// once, a folder in an import only when it is there, and an import in the list of live sessions
// only while somebody has it open.

/// One log of another program.
#[derive(Clone, Debug)]
pub struct ForeignLog {
    pub id: String,
    /// `claude` or `codex`.
    pub source: String,
    pub title: String,
    pub cwd: Option<String>,
    /// The texts, the first one of the person.
    pub turns: Vec<String>,
    /// The turns that are above the ones in `turns`. A log above the limits has many.
    pub earlier: u64,
}

#[derive(Default)]
struct ForeignSide {
    logs: Vec<ForeignLog>,
    unreadable: u64,
    /// The folders that are there.
    folders: Vec<String>,
    archives: Vec<ForeignArchive>,
    copies: Vec<ForeignCopy>,
    /// The ids of deleted copies. The gateway never gives one out again.
    deleted: Vec<String>,
    /// Who has an import open without its messages: the subscription and the import.
    looks: Vec<(String, String)>,
    looked: usize,
}

struct ForeignArchive {
    log: String,
    session_id: String,
    title: String,
    source: String,
    cwd: Option<String>,
    turns: Vec<String>,
}

/// One session that an import made.
#[derive(Clone, Debug)]
pub struct ForeignCopy {
    pub request_id: String,
    /// The whole request without the profile.
    pub params: Value,
    pub profile: Option<String>,
}

impl ForeignCopy {
    pub fn session(&self) -> &Value {
        &self.params["payload"]["sessions"][0]
    }
}

impl MockGateway {
    pub fn add_foreign_log(&self, log: ForeignLog) {
        lock(&self.shared).foreign.logs.push(log);
    }

    pub fn set_foreign_unreadable(&self, count: u64) {
        lock(&self.shared).foreign.unreadable = count;
    }

    /// A folder that an import finds.
    pub fn add_foreign_folder(&self, folder: &str) {
        lock(&self.shared).foreign.folders.push(folder.to_owned());
    }

    /// The import of a log, as if a person had made it before. Gives its session id.
    pub fn import_foreign_log(&self, log: &str) -> String {
        foreign_import(&mut lock(&self.shared), log).expect("the log is known")
    }

    /// The sessions that `session.mutate` with `import` made, in order.
    pub fn foreign_copies(&self) -> Vec<ForeignCopy> {
        lock(&self.shared).foreign.copies.clone()
    }

    /// Delete every copy, as a person does in Hermes.
    pub fn delete_foreign_copies(&self) {
        let mut state = lock(&self.shared);
        for copy in std::mem::take(&mut state.foreign.copies) {
            let id = copy.session()["id"].as_str().expect("an id").to_owned();
            state.sess.sessions.remove(&id);
            state.foreign.deleted.push(id);
        }
    }

    /// Another program has this import open, so it is in the list.
    pub fn hold_foreign_import_open(&self, archive: &str) {
        let look = ("another-program".to_owned(), archive.to_owned());
        lock(&self.shared).foreign.looks.push(look);
    }

    /// How many imports are open only to look at them.
    pub fn foreign_looks(&self) -> usize {
        lock(&self.shared).foreign.looks.len()
    }
}

/// The id of the import of the `number`th log.
pub fn foreign_archive_id(number: usize) -> String {
    format!("20261228_1015{number:02}_abcdef1234{number:02}")
}

/// The gateway shows an open import with next to nothing about it.
fn foreign_snapshot(state: &State, archive: &ForeignArchive) -> Value {
    let mut snapshot = state.sess.resume_snapshot.clone();
    snapshot["session_id"] = json!(archive.session_id);
    snapshot["stored_session_id"] = json!(archive.session_id);
    snapshot["info"] = json!({"desktop_protocol": "hermes-gateway-v1"});
    snapshot
}

fn foreign_import(state: &mut State, log: &str) -> Option<String> {
    if let Some(known) = state.foreign.archives.iter().find(|item| item.log == log) {
        return Some(known.session_id.clone());
    }
    let found = state.foreign.logs.iter().find(|item| item.id == log)?.clone();
    let session_id = foreign_archive_id(state.foreign.archives.len());
    let archive = ForeignArchive {
        log: log.to_owned(),
        session_id: session_id.clone(),
        title: found.title,
        source: match found.source.as_str() {
            "claude" => "claude-code",
            _ => "codex-cli",
        }
        .to_owned(),
        cwd: found
            .cwd
            .filter(|folder| state.foreign.folders.contains(folder)),
        turns: found.turns,
    };
    let snapshot = foreign_snapshot(state, &archive);
    state.sess.sessions.insert(session_id.clone(), snapshot);
    state.foreign.archives.push(archive);
    Some(session_id)
}

fn foreign_role(index: usize) -> &'static str {
    if index.is_multiple_of(2) {
        "user"
    } else {
        "assistant"
    }
}

fn foreign_error(code: i64, message: &str, reason: Option<&str>) -> Value {
    let mut error = json!({"code": code, "message": message});
    if let Some(reason) = reason {
        error["data"] = json!({"reason": reason});
    }
    error
}

/// Answer a request about these conversations. False when it is about something else.
fn plan_foreign(
    state: &mut State,
    method: &str,
    id: &Value,
    params: &Value,
    outgoing: &mut Vec<(Option<Duration>, String, Meta)>,
) -> bool {
    let is_import = method == "session.mutate" && params["operation"] == "import";
    let is_read = matches!(method, "session.history" | "session.export")
        && state
            .foreign
            .archives
            .iter()
            .any(|item| Some(item.session_id.as_str()) == params["session_id"].as_str());
    let is_message = method == "prompt.submit"
        && state
            .foreign
            .archives
            .iter()
            .any(|item| Some(item.session_id.as_str()) == params["session_id"].as_str());
    if is_message {
        let error = foreign_error(4001, "session_read_only", Some("session_read_only"));
        let text = json!({"jsonrpc": "2.0", "id": id, "error": error}).to_string();
        outgoing.push((None, text, reply_meta(id, method)));
        return true;
    }
    let is_look = method == "session.resume"
        && params["omit_messages"] == true
        && state
            .foreign
            .archives
            .iter()
            .any(|item| Some(item.session_id.as_str()) == params["session_id"].as_str());
    let is_end_of_look = method == "session.detach"
        && state
            .foreign
            .looks
            .iter()
            .any(|(look, _)| Some(look.as_str()) == params["subscription_id"].as_str());
    if !is_import
        && !is_read
        && !is_look
        && !is_end_of_look
        && !method.starts_with("session.foreign.")
    {
        return false;
    }
    if state.foreign.logs.is_empty() && state.foreign.archives.is_empty() {
        let error = foreign_error(-32601, "unknown method", None);
        let text = json!({"jsonrpc": "2.0", "id": id, "error": error}).to_string();
        outgoing.push((None, text, reply_meta(id, method)));
        return true;
    }
    if let Some(schema) = param_schema(method)
        && let Some(known) = schema.get("properties").and_then(Value::as_object)
    {
        let fields: Vec<String> = params
            .as_object()
            .into_iter()
            .flatten()
            .map(|(key, _)| key.clone())
            .filter(|key| key != "profile" && !known.contains_key(key))
            .collect();
        if !fields.is_empty() {
            state.sess.violations.push(Violation {
                method: method.to_owned(),
                reason: "invalid_params".to_owned(),
                fields,
            });
        }
    }
    let behavior = next_behavior(state, method);
    let mut delay = None;
    match &behavior {
        Behavior::DropAfterFrame => {
            state.kill_after = true;
            return true;
        }
        Behavior::Silent => return true,
        Behavior::Delay(wait) => delay = Some(*wait),
        Behavior::FailCode {
            code,
            message,
            reason,
        } => {
            let error = foreign_error(*code, message, reason.as_deref());
            let text = json!({"jsonrpc": "2.0", "id": id, "error": error}).to_string();
            outgoing.push((None, text, reply_meta(id, method)));
            return true;
        }
        _ => {}
    }
    let answer = match method {
        "session.foreign.list" => Ok(foreign_list(state, params)),
        "session.foreign.preview" => foreign_preview(state, params),
        "session.foreign.import" => {
            let log = params["id"].as_str().unwrap_or_default().to_owned();
            let is_known = state.foreign.archives.iter().any(|item| item.log == log);
            foreign_import(state, &log)
                .map(|session| json!({"session_id": session, "already_imported": is_known}))
                .ok_or_else(foreign_unknown)
        }
        "session.resume" => {
            state.foreign.looked += 1;
            let look = format!("look-{}", state.foreign.looked);
            let id = params["session_id"].as_str().unwrap_or_default().to_owned();
            state.foreign.looks.push((look.clone(), id));
            Ok(json!({
                "session_id": params["session_id"],
                "stored_session_id": params["session_id"],
                "messages": [],
                "messages_omitted": true,
                "subscription_id": look,
                "info": {"desktop_protocol": "hermes-gateway-v1"},
            }))
        }
        "session.detach" => {
            let look = params["subscription_id"].as_str().unwrap_or_default();
            state.foreign.looks.retain(|(open, _)| open != look);
            Ok(json!({
                "session_id": params["session_id"],
                "subscription_id": params["subscription_id"],
                "detached": true,
            }))
        }
        "session.history" => Ok(foreign_history(state, params, "text", 0)),
        "session.export" => {
            let content = foreign_history(state, params, "content", 0);
            Ok(json!({
                "session_id": params["session_id"],
                "content": content.to_string(),
                "filename": "session.json",
                "mime_type": "application/json",
            }))
        }
        _ => foreign_copy(state, params),
    };
    if matches!(behavior, Behavior::DropBeforeReply) {
        state.kill_after = true;
        return true;
    }
    let text = match answer {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
    };
    outgoing.push((delay, text.to_string(), reply_meta(id, method)));
    true
}

fn foreign_unknown() -> Value {
    foreign_error(
        -32602,
        "Session no longer available. Refresh the list and try again",
        None,
    )
}

fn foreign_list(state: &State, params: &Value) -> Value {
    let offset = params["offset"].as_u64().unwrap_or(0) as usize;
    let limit = params["limit"].as_u64().unwrap_or(50) as usize;
    let logs: Vec<&ForeignLog> = state
        .foreign
        .logs
        .iter()
        .filter(|log| Some(log.source.as_str()) == params["source"].as_str())
        .collect();
    let rows: Vec<Value> = logs
        .iter()
        .skip(offset)
        .take(limit)
        .map(|log| {
            json!({
                "id": log.id,
                "source": log.source,
                "label": log.source,
                "title": log.title,
                "cwd": log.cwd,
                "mtime": 1_792_700_000.0,
                "turn_count": log.earlier + log.turns.len() as u64,
                "excerpt": log.turns.first(),
            })
        })
        .collect();
    let next = offset + limit;
    json!({
        "sessions": rows,
        "next_offset": (next < logs.len()).then_some(next),
        "host": "build-host",
        "unreadable": state.foreign.unreadable,
    })
}

fn foreign_preview(state: &State, params: &Value) -> Result<Value, Value> {
    let log = state
        .foreign
        .logs
        .iter()
        .find(|log| Some(log.id.as_str()) == params["id"].as_str())
        .ok_or_else(foreign_unknown)?;
    let first = log.turns.len().saturating_sub(40);
    let messages: Vec<Value> = log.turns[first..]
        .iter()
        .enumerate()
        .map(|(index, text)| {
            let shown: String = text.chars().take(8_000).collect();
            json!({"role": foreign_role(first + index), "content": shown})
        })
        .collect();
    let total = log.earlier + log.turns.len() as u64;
    Ok(json!({
        "id": log.id,
        "source": log.source,
        "title": log.title,
        "cwd": log.cwd,
        "messages": messages,
        "total": total,
        "truncated": total > 40,
        "already_imported": state
            .foreign
            .archives
            .iter()
            .find(|item| item.log == log.id)
            .map(|item| item.session_id.clone()),
    }))
}

fn foreign_history(state: &State, params: &Value, key: &str, skipped: usize) -> Value {
    let turns = state
        .foreign
        .archives
        .iter()
        .find(|item| Some(item.session_id.as_str()) == params["session_id"].as_str())
        .map(|item| item.turns.as_slice())
        .unwrap_or_default();
    let messages: Vec<Value> = turns
        .iter()
        .enumerate()
        .skip(skipped)
        .map(|(index, text)| {
            // The history of the gateway shows a file of the person and not the text around it.
            let text = if key == "text" && index.is_multiple_of(2) && text.starts_with("AUDIO ") {
                "[Audio attached at: /tmp/audio.wav]"
            } else {
                text
            };
            let mut row = json!({"role": foreign_role(index)});
            row[key] = json!(text);
            row
        })
        .collect();
    json!({"count": messages.len(), "messages": messages})
}

fn foreign_copy(state: &mut State, params: &Value) -> Result<Value, Value> {
    let mut request = params.clone();
    let profile = request
        .as_object_mut()
        .and_then(|object| object.remove("profile"))
        .and_then(|name| name.as_str().map(str::to_owned));
    let receipt = json!({"session_id": params["session_id"], "revision": 1, "status": "committed"});
    let session = &params["payload"]["sessions"][0];
    if let Some(known) = state
        .foreign
        .copies
        .iter()
        .find(|copy| copy.params["session_id"] == params["session_id"])
    {
        if known.params["request_id"] != params["request_id"] {
            return Err(foreign_error(4001, "revision_conflict", Some("revision_conflict")));
        }
        if known.params != request {
            return Err(foreign_error(4001, "admission_conflict", Some("admission_conflict")));
        }
        return Ok(receipt);
    }
    // The gateway trips over the record that the deleted session left, and says no more than this.
    if state
        .foreign
        .deleted
        .iter()
        .any(|id| Some(id.as_str()) == params["session_id"].as_str())
    {
        let text = "storage_unavailable";
        return Err(foreign_error(5001, text, Some(text)));
    }
    let title = &session["title"];
    let is_taken = state.foreign.copies.iter().any(|copy| copy.session()["title"] == *title)
        || state.foreign.archives.iter().any(|item| *title == item.title);
    if is_taken {
        return Err(foreign_error(-32603, "internal error", None));
    }
    let id = params["session_id"].as_str().unwrap_or_default().to_owned();
    if session["id"].as_str() != Some(&id) {
        return Err(foreign_error(-32602, "invalid params", Some("invalid_params")));
    }
    let mut snapshot = state.sess.resume_snapshot.clone();
    snapshot["session_id"] = json!(id);
    snapshot["info"]["title"] = title.clone();
    snapshot["info"]["source"] = json!("cli");
    if let Some(folder) = session["cwd"].as_str() {
        snapshot["info"]["cwd"] = json!(folder);
    }
    state.sess.sessions.insert(id, snapshot);
    state.foreign.copies.push(ForeignCopy {
        request_id: params["request_id"].as_str().unwrap_or_default().to_owned(),
        params: request,
        profile,
    });
    Ok(receipt)
}

/// Whether somebody has an import open.
fn is_foreign_open(state: &State, archive: &str) -> bool {
    let is_attached = state.sess.attaches.iter().any(|seen| {
        seen.session_id == archive
            && state
                .sess
                .live_subscriptions
                .contains(&seen.subscription_id)
    });
    is_attached || state.foreign.looks.iter().any(|(_, id)| id == archive)
}

/// The rows that imports and copies add to a list: an open import is live, a copy is stored.
fn foreign_rows(state: &State, params: &Value) -> Vec<Value> {
    let row = |id: &str, title: &str, source: &str, cwd: &Value, count: usize| {
        let mut row = list_row(id, title, Some(1_792_800_000.0), None, count as u64, false);
        row["source"] = json!(source);
        if params["picker"] == true {
            row["cwd"] = cwd.clone();
        }
        row
    };
    if params["scope"] == "live" {
        return state
            .foreign
            .archives
            .iter()
            .filter(|item| is_foreign_open(state, &item.session_id))
            .map(|item| {
                row(
                    &item.session_id,
                    &item.title,
                    &item.source,
                    &json!(item.cwd),
                    item.turns.len(),
                )
            })
            .collect();
    }
    let query = params["query"].as_str().unwrap_or_default();
    state
        .foreign
        .copies
        .iter()
        .map(ForeignCopy::session)
        .filter(|copy| copy["id"].as_str().is_some_and(|id| id.contains(query)))
        .map(|copy| {
            row(
                copy["id"].as_str().unwrap_or_default(),
                copy["title"].as_str().unwrap_or_default(),
                "cli",
                &copy["cwd"],
                copy["messages"].as_array().map_or(0, Vec::len),
            )
        })
        .collect()
}
