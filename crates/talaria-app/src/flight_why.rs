//! Inspect the active failure without submitting a command or touching the gateway.
use std::{path::Path, time::Duration};

use flight_recorder::{
    BundleFiles, FlightMode, FlightWriter,
    query::{self, EventBatches, Recording, Window},
};
use talaria_core::session::CellId;

use crate::app::{AppEffect, AppMessage, AppState};

const INCOMPLETE: &str = "The recording of this turn is incomplete.";
const UNREADABLE: &str = "Talaria could not read the recording of this turn.";
const REPORT_TOKENS: usize = 6_000;

/// A session ID can recur on a different host, profile or attachment.
struct Owner {
    source: u64,
    profile: String,
    session: String,
}

impl Owner {
    fn current(state: &AppState) -> Option<Self> {
        Some(Self {
            source: state.source_epoch,
            profile: state.profile.clone(),
            session: state.opened.as_ref()?.session_id.clone(),
        })
    }

    fn matches(&self, state: &AppState) -> bool {
        self.source == state.source_epoch
            && self.profile == state.profile
            && state
                .opened
                .as_ref()
                .is_some_and(|opened| opened.session_id == self.session)
    }
}

struct Viewer {
    owner: Owner,
    notice: CellId,
    request: u64,
    text: String,
}

#[derive(Default)]
pub(crate) struct State {
    start: Option<(Owner, u64)>,
    viewer: Option<Viewer>,
    next_request: u64,
}

impl State {
    pub(crate) fn text(&self) -> Option<&str> {
        self.viewer.as_ref().map(|v| v.text.as_str())
    }

    pub(crate) fn close(&mut self) {
        self.viewer = None;
    }

    pub(crate) fn reset_source(&mut self) {
        self.start = None;
        self.close();
    }

    pub(crate) fn reply(&mut self, request: u64, text: String) -> Vec<AppEffect> {
        if let Some(viewer) = &mut self.viewer
            && viewer.request == request
        {
            viewer.text = text;
            return vec![AppEffect::Redraw];
        }
        Vec::new()
    }
}

pub(crate) fn clear_stale(state: &mut AppState) {
    if let Some(viewer) = &state.flight_why.viewer
        && (!viewer.owner.matches(state)
            || state.switching
            || state.session_gone
            || state.link_failed
            || state
                .opened
                .as_ref()
                .and_then(|o| o.state.failure_notice_id())
                != Some(viewer.notice))
    {
        state.flight_why.close();
    }
}

pub(crate) fn started(state: &mut AppState, seq: Option<u64>) {
    state.flight_why.start = Owner::current(state).zip(seq);
}

pub(crate) fn settled(state: &mut AppState, failure: Option<(CellId, Option<u64>)>) {
    let start = state.flight_why.start.take();
    if let Some((notice, to)) = failure {
        let from = start
            .filter(|(owner, _)| owner.matches(state))
            .map(|(_, seq)| seq);
        if let Some(opened) = &mut state.opened {
            opened.state.record_failure_window(notice, from, to);
        }
    }
}

pub(crate) fn open(state: &mut AppState, notice: CellId) -> Vec<AppEffect> {
    let Some(owner) = Owner::current(state) else {
        return Vec::new();
    };
    let Some(recording) = state
        .opened
        .as_ref()
        .and_then(|o| o.state.failed_turn())
        .and_then(|failed| failed.recording.as_deref())
    else {
        return Vec::new();
    };
    let why = &mut state.flight_why;
    if why.viewer.is_some() {
        return Vec::new();
    }
    why.next_request += 1;
    let request = why.next_request;
    why.viewer = Some(Viewer {
        owner,
        notice,
        request,
        text: "Reading the failed turn…".into(),
    });
    vec![
        AppEffect::FlightWhy(Work {
            request,
            bounds: recording.from_seq.zip(recording.to_seq),
        }),
        AppEffect::Redraw,
    ]
}

pub struct Work {
    request: u64,
    bounds: Option<(u64, u64)>,
}

impl Work {
    pub async fn run(self) -> AppMessage {
        let text = tokio::task::spawn_blocking(move || {
            let (from, to) = self.bounds.ok_or(INCOMPLETE)?;
            // The process installs a single weak writer for the entire invocation.
            let writer = hermes_client::record::flight().ok_or(UNREADABLE)?;
            read(&writer, from, to)
        })
        .await
        .unwrap_or(Err(UNREADABLE))
        .unwrap_or_else(str::to_owned);
        AppMessage::FlightWhy {
            request: self.request,
            text,
        }
    }
}

/// The recorder holds its activity marker exclusively for retention. Take a shared
/// lock on the actual event file for the lifetime of the recorder's batch reader.
struct SharedEvents<'a>(&'a Path);

impl BundleFiles for SharedEvents<'_> {
    fn open_file(&self, relative: &Path) -> std::io::Result<std::fs::File> {
        let file = self.0.open_file(relative)?;
        if relative == Path::new("events.jsonl") {
            file.try_lock_shared().map_err(std::io::Error::from)?;
        }
        Ok(file)
    }
}

fn read(writer: &FlightWriter, from: u64, to: u64) -> Result<String, &'static str> {
    if from >= to {
        return Err(INCOMPLETE);
    }
    if !writer.flush_within(Duration::from_secs(2)) {
        return Err(UNREADABLE);
    }
    let id = writer.id().ok_or(UNREADABLE)?;
    let root = writer.path().and_then(Path::parent).ok_or(UNREADABLE)?;
    let (dir, manifest) = query::select(root, Some(id)).map_err(|_| UNREADABLE)?;
    let mut events = Vec::new();
    // Release earlier turns batch by batch and stop at this card's notice. A queue
    // overflow consumes a sequence for flight.dropped, so also check the event name.
    let batches = EventBatches::open(&SharedEvents(&dir)).map_err(|_| UNREADABLE)?;
    'read: for batch in batches {
        for event in batch.map_err(|_| UNREADABLE)? {
            if event.seq < from {
                continue;
            }
            if event.seq != from + events.len() as u64 || event.event_name == "flight.dropped" {
                return Err(INCOMPLETE);
            }
            let last = event.seq == to;
            events.push(event);
            if last {
                break 'read;
            }
        }
    }
    if !events
        .first()
        .is_some_and(|e| e.event_name == "turn.started")
        || !events
            .last()
            .is_some_and(|e| e.seq == to && e.event_name == "app.notice")
    {
        return Err(INCOMPLETE);
    }
    let recording = Recording {
        dir,
        manifest,
        events,
        truncated_tail: false,
    };
    let indices = recording
        .slice(&Window {
            from_seq: Some(from),
            to_seq: Some(to),
            ..Window::default()
        })
        .map_err(|_| UNREADABLE)?;
    let mut text = format!("talaria flight slice {id} --from-seq {from} --to-seq {to}\n");
    if writer.mode() == FlightMode::Metadata {
        text.push_str("Metadata recording · structure and timing only.\n");
    }
    // The recorder budgets rows in order and can omit the end of a long turn. Reserve
    // the failure row first. Its text format has one line per event, with JSON-escaped
    // fields. Keep one report header and the correct omitted count for the middle.
    let (last, earlier) = indices.split_last().ok_or(INCOMPLETE)?;
    let notice = query::report(&recording, &[*last], 512, false).map_err(|_| UNREADABLE)?;
    let row = notice.lines().next_back().ok_or(UNREADABLE)?;
    // query::report measures four encoded bytes per token, including its own header.
    let remaining = REPORT_TOKENS.saturating_sub((text.len() + row.len() + 1).div_ceil(4));
    text.push_str(&query::report(&recording, earlier, remaining, false).map_err(|_| UNREADABLE)?);
    text.push_str(row);
    text.push('\n');
    Ok(text)
}
