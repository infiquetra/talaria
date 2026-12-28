//! The standard-input document sent to the external command.

use serde::Serialize;

use super::segments::StatusInputs;
use super::{Connection, RunMode, TurnState};

/// The figures only the status command gets; the built-in line does not draw them from here.
/// A figure that is not known is `None`, never a zero.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DocumentFigures {
    /// Tokens Hermes read from the prompt cache.
    pub cache_read_tokens: Option<u64>,
    /// The share of the prompt tokens that came from the cache, in whole percent.
    pub cache_hit_pct: Option<u64>,
    /// How full the context is.
    pub context: Option<ContextFigures>,
    /// The plan's allowance.
    pub plan: Option<PlanFigures>,
    /// The average length of the session's latest model calls, in seconds.
    pub avg_call_latency_s: Option<f64>,
    /// What the last turn cost, in US dollars, and how Hermes knows it.
    pub last_turn_cost: Option<(f64, &'static str)>,
}

/// How full the context is. The three figures belong to one reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextFigures {
    /// Whole percent, 0 to 100, as the built-in line shows it.
    pub percent: u64,
    /// Tokens in use.
    pub used: u64,
    /// The size of the context window in tokens.
    pub max: u64,
}

/// One allowance of the plan, the one Hermes chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanFigures {
    /// How much of it is used, in whole percent rounded down, as the built-in line shows it.
    pub used_percent: u64,
    /// Hermes's name of the window it counts, for example `day`.
    pub window: Option<String>,
    /// When it starts again, in seconds since 1970.
    pub resets_at: Option<i64>,
}

/// The fields of the document, in order. The first nine are those of version 2.
pub const DOCUMENT_FIELDS: [&str; 20] = [
    "version",
    "mode",
    "connection",
    "session",
    "turn",
    "pending_prompts",
    "subagents",
    "usage",
    "working_dir",
    "cache_read_tokens",
    "cache_hit_pct",
    "context_percent",
    "context_used",
    "context_max",
    "plan_used_percent",
    "plan_window",
    "plan_resets_at",
    "avg_call_latency_s",
    "last_turn_cost_usd",
    "last_turn_cost_status",
];

/// The document the command reads on its standard input.
#[derive(Clone, Debug, Serialize)]
pub struct StatusDocument {
    /// Always `3` for this document shape.
    pub version: u32,
    /// Whether the client is live or replaying.
    pub mode: RunMode,
    /// The attach state of the link.
    pub connection: Connection,
    /// The focused session.
    pub session: SessionDocument,
    /// The state of the focused session's turn.
    pub turn: TurnState,
    /// Outstanding prompts of the focused session only.
    pub pending_prompts: u32,
    /// The sub-agent counts.
    pub subagents: SubagentCounts,
    /// The token counts, when they have been observed.
    pub usage: Option<UsageCounts>,
    /// The session's working folder, copied unchanged, or null when none is set.
    pub working_dir: Option<String>,
    /// Tokens read from the prompt cache since Hermes built the session's agent.
    pub cache_read_tokens: Option<u64>,
    /// The share of the prompt tokens that came from the cache, in whole percent.
    pub cache_hit_pct: Option<u64>,
    /// How full the context is, in whole percent. Null together with the next two.
    pub context_percent: Option<u64>,
    /// Tokens in the context.
    pub context_used: Option<u64>,
    /// The size of the context window in tokens.
    pub context_max: Option<u64>,
    /// How much of the plan's allowance is used, in whole percent rounded down.
    pub plan_used_percent: Option<u64>,
    /// The window that allowance counts.
    pub plan_window: Option<String>,
    /// When that allowance starts again, in seconds since 1970.
    pub plan_resets_at: Option<i64>,
    /// The average length of whole model calls, in seconds, over the last ten at most.
    pub avg_call_latency_s: Option<f64>,
    /// What the last turn cost, in US dollars.
    pub last_turn_cost_usd: Option<f64>,
    /// How that cost is known: `actual`, `estimated` or `included`. Null together with it.
    pub last_turn_cost_status: Option<&'static str>,
}

/// The focused session in the document.
#[derive(Clone, Debug, Serialize)]
pub struct SessionDocument {
    /// The session identifier.
    pub id: String,
    /// The title, or null.
    pub title: Option<String>,
}

/// The sub-agent counts in the document.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct SubagentCounts {
    /// Sub-agents running.
    pub active: u32,
    /// Sub-agents in a terminal state.
    pub terminal: u32,
}

/// The token counts in the document.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct UsageCounts {
    /// Tokens read.
    pub input_tokens: u64,
    /// Tokens written.
    pub output_tokens: u64,
}

impl StatusDocument {
    /// The document for `inputs`, or `None` without a session.
    pub fn from_inputs(inputs: &StatusInputs) -> Option<StatusDocument> {
        let session = inputs.session.as_ref()?;
        let figures = &inputs.figures;
        let context = figures.context;
        let plan = figures.plan.as_ref();
        let cost = figures.last_turn_cost.filter(|(usd, _)| usd.is_finite());
        Some(StatusDocument {
            version: 3,
            mode: inputs.mode,
            connection: inputs.connection,
            session: SessionDocument {
                id: session.id.clone(),
                title: session.title.clone(),
            },
            turn: inputs.turn,
            pending_prompts: inputs.pending_prompts,
            subagents: SubagentCounts {
                active: inputs.subagents_active,
                terminal: inputs.subagents_terminal,
            },
            usage: inputs.usage_tokens.map(|usage| UsageCounts {
                input_tokens: usage.input_tokens,
                output_tokens: usage.output_tokens,
            }),
            working_dir: inputs.working_dir.clone(),
            cache_read_tokens: figures.cache_read_tokens,
            cache_hit_pct: figures.cache_hit_pct,
            context_percent: context.map(|context| context.percent),
            context_used: context.map(|context| context.used),
            context_max: context.map(|context| context.max),
            plan_used_percent: plan.map(|plan| plan.used_percent),
            plan_window: plan.and_then(|plan| plan.window.clone()),
            plan_resets_at: plan.and_then(|plan| plan.resets_at),
            avg_call_latency_s: figures
                .avg_call_latency_s
                .filter(|seconds| seconds.is_finite()),
            last_turn_cost_usd: cost.map(|(usd, _)| usd),
            last_turn_cost_status: cost.map(|(_, status)| status),
        })
    }

    /// The document as compact JSON and a newline.
    pub fn encode(&self) -> Vec<u8> {
        // The document holds only strings and finite numbers, so it cannot fail to serialise.
        let mut bytes = serde_json::to_vec(self).expect("the document holds only plain values");
        bytes.push(b'\n');
        bytes
    }
}
