//! Agent subprocess ownership and protocol transport.

mod client;
mod config;
mod fixture_trace;
pub(crate) mod manager;
mod powers;
pub mod server;
mod service;

pub(crate) use client::holds_credential;
pub(crate) use config::parse_section;

pub use client::replay_recording;
pub use config::{AcpAgentEntry, AcpConfig};
#[doc(hidden)]
pub use fixture_trace::{
    FixtureTraceGuard, event as trace_fixture_event, guard as trace_fixture_guard,
};
pub use server::{
    MAX_FRAME_BYTES, MAX_PENDING_SESSION_OPENS, MAX_RETAINED_SESSIONS, ServeOptions, ServeOutcome,
    serve_stdio, serve_streams,
};
pub use service::{AcpError, AcpService, PermissionResponder, ProbeReport, probe_agent};
