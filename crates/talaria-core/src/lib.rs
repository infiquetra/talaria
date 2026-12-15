//! Domain state and pure reducers without input, output or terminal libraries.

pub mod alert_gate;
pub mod appearance;
pub mod attachments;
pub mod attention;
pub mod automation;
pub mod background;
pub mod capabilities;
pub mod checklist;
pub mod commands;
pub mod config_check;
pub mod configure;
pub mod connectors;
pub mod context;
pub mod cron;
pub mod diff;
pub mod directory;
pub mod doctor;
pub mod fleet;
pub mod fleet_attention;
pub mod fleet_view;
pub mod kanban;
pub mod layout;
pub mod mcp;
pub mod memory;
pub mod model_roles;
pub mod models;
pub mod mutation;
pub mod permissions;
pub mod profiles;
pub mod prompt_history;
pub mod providers;
pub mod queue;
pub mod review;
pub mod rewind;
pub mod seat_status;
pub mod session;
pub mod settings;
pub mod side;
pub mod subagents;
pub mod text;
pub mod usage_report;
pub mod workspace;

pub mod hivecode;
pub mod voice;

pub use seat_status::{BlockKind, SeatState};
