//! Attach to the local Hermes gateway and exchange typed messages.
//!
//! This crate finds the gateway, mints one ticket, opens the session socket,
//! and finishes the opening exchange. It does not create a session.
//!
//! Consumers continue on the same socket with [`Connection::into_parts`].
//! Automated callers select [`EnsurePolicy::Never`] when discovering a gateway.
//! [`Client::start`] consumes the connection parts once. Calls and the unbounded
//! inbound stream then share one actor; reconnect through [`Client::replace_connection`].
//! [`liveness::Link`] manages heartbeat, reconnect, and replay on that same client.
//! On a [`liveness::LinkEvent::Gap`], rebuild the session from a fresh snapshot
//! and install its cursor with [`liveness::Link::resync`]. Replayed inbound events
//! retain the original parameter object in [`InboundEvent::raw`].

#![forbid(unsafe_code)]

pub mod archived_api;
pub mod audio_api;
pub mod capabilities_api;
pub mod channel;
pub mod config_api;
pub mod connect;
pub mod control_verbs;
pub mod cron_api;
pub mod delegation_api;
pub mod discovery;
pub mod gateway_api;
pub mod hooks_api;
pub mod kanban;
pub mod learning_api;
pub mod liveness;
pub mod mcp_api;
pub mod memory_api;
pub mod messaging_api;
pub mod model_roles_api;
pub mod profiles_api;
pub mod providers_api;
pub mod recent_api;
pub mod record;
pub mod redact;
pub mod remote;
pub mod replay;
pub mod replay_source;
pub mod rest;
pub mod rpc;
pub mod search_api;
pub mod session_costs_api;
pub mod ticket;
pub mod voice_api;

pub use channel::{
    ChannelStats, Client, ClientClosed, CloseReason, ClosedConnection, Decoded, Generation,
    Inbound, InboundEvent, InboundStream, MalformedFrame, MalformedKind, ReplyFrame, RespondError,
    Responder, ServerRequest, ServerRequestPolicy, decode_frame, write_frame,
};
pub use config_api::{
    ConfigField, ConfigSchema, FieldKind, config_defaults, config_read, config_schema, config_write,
};
pub use connect::{
    Closed, ConnectError, ConnectOptions, Connection, ConnectionParts, ExpectedIdentity, Handshake,
    HandshakeError, HandshakeOptions, HandshakeTimings, connect, connect_with, format_failure,
    handshake, handshake_with, ws_url,
};
pub use delegation_api::{
    DelegationRouting, RouteEntry, RoutesInFile, config_without_routes, delegation_routing,
    save_named_routes, save_profile_routes, select_delegation_way,
};
pub use discovery::{
    DiscoverOptions, DiscoveryError, Endpoint, EnsureError, EnsurePolicy, ExitKind, GatewayState,
    NodeKind, NodeProblem, PointerProblem, ProfileHome, ProfileId, ProfileLookupError, ReadVerb,
    ReportedState, ServedProfile, control_query, default_home, discover, discover_with, home_hash,
};
pub use messaging_api::{
    ApproveReply, ApprovedWire, EnvWire, HomeChannelWire, PairingReply, PendingWire,
    PlatformUpdate, PlatformWire, PlatformsReply, TestReply, UpdateReply, approve_pairing,
    list_pairing, list_platforms, revoke_pairing, test_platform, update_platform,
};
pub use model_roles_api::{
    AssignScope, AssignmentReply, AuxiliaryModels, AuxiliaryTask, EffortField, MainRoute,
    MoaConfig, MoaPreset, MoaSlot, ModelAssignment, ModelInfo, NamedPreset, RouteFields, StaleAux,
    assign_model, auxiliary_models, moa_config, model_info, model_options, save_moa,
};
pub use record::{
    FRAME_LOG_VERSION, GatewayIdentity, RecordError, RecordSummary, Recorder, RecorderOptions,
};
pub use redact::{
    REDACTED, Redacted, Redaction, Redactor, ScanHit, is_suspicious_key, local_forbidden_literals,
    redact_url, scan_for_secrets, scan_literals,
};
pub use replay_source::{
    FrameLogHeader, ReplayError, ReplayFrame, ReplayItem, ReplaySource, Speed,
};
pub use rest::{
    Method, NativeHttpMinter, RequestOpts, RestClient, RestError, RestOptions, TicketMinter,
};
pub use rpc::{
    APPROVAL_RESPOND_TIMEOUT, CallError, CallOptions, DEFAULT_CALL_TIMEOUT, FrameClass, RpcError,
    classify, default_timeout, encode_request,
};
pub use ticket::{
    Purpose, Scope, ScopeError, Ticket, TicketError, TicketOptions, mint_ticket, mint_ticket_with,
};
pub mod webhooks_api;
