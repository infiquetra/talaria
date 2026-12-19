//! Headless print mode, including an optional schema correction in the same session.

use serde_json::Value;
use std::path::Path;
use talaria_workflow::hermes::check_schema;

pub mod input;
pub mod output;
pub mod run;
pub mod service;
pub mod stream;
pub mod stream_input;
pub mod stream_service;
pub mod wire;

/// How the answer is printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Text,
    Json,
    StreamJson,
}

/// The headless options one run needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintOptions {
    pub prompt_arg: Option<String>,
    pub format: OutputFormat,
    pub timeout: Option<std::time::Duration>,
    /// One non-cache token limit for the entire invocation.
    pub budget_tokens: Option<u64>,
    /// A schema checked before opening either a local or a remote gateway.
    pub json_schema: Option<Value>,
    pub no_correction: bool,
}

/// Parse and compile a local schema before gateway selection. Keep the checked
/// document for both the prompt and validation, even if the file later changes.
pub fn read_schema(path: &Path) -> Result<Value, String> {
    let bytes =
        std::fs::read(path).map_err(|error| format!("could not read schema file ({error})"))?;
    let schema = serde_json::from_slice(&bytes).map_err(|error| {
        format!(
            "invalid JSON at line {}, column {}",
            error.line(),
            error.column()
        )
    })?;
    check_schema(&schema).map_err(|_| "invalid JSON Schema document".to_owned())?;
    Ok(schema)
}
