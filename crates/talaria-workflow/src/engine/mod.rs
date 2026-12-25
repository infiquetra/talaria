//! Sandboxed JavaScript workflows with deterministic host-result delivery.

mod meta;
mod runtime;
mod scan;
mod syntax;
mod types;

pub(crate) use meta::parse_plan_script;
pub use meta::parse_script;
pub(crate) use runtime::{ask_key, turn_id};
pub use runtime::{run, spawn};
pub use syntax::{SyntaxIssue, check_syntax};
pub use types::*;
