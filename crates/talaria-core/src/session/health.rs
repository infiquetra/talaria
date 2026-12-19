//! Startup diagnostics from the foreground session's snapshot.
use std::collections::HashSet;

use hermes_contract::schemas::CanonicalSnapshotInfo;
use serde_json::Value;

use super::SessionState;

/// Only displayable fields belong here. In particular, tool requirements
/// contain names, never environment values or gateway credential hints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartupProblem {
    Mcp { name: String, error: Option<String> },
    Toolset { name: String, env_vars: Vec<String> },
    Warning(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SessionHealth {
    problems: Vec<StartupProblem>,
    viewed: bool,
}

impl SessionHealth {
    pub(super) fn from_info(info: &CanonicalSnapshotInfo) -> Option<Box<Self>> {
        // The contract also decodes update_behind and update_command. Gateway
        // version differences are not startup problems or instructions to run.
        let mut problems = Vec::new();
        for server in info.mcp_servers.iter().flatten() {
            if server.status.as_deref() == Some("failed") {
                problems.push(StartupProblem::Mcp {
                    name: plain(&server.name),
                    error: server.error.as_deref().map(plain).filter(|s| !s.is_empty()),
                });
            }
        }
        if let Some(availability) = &info.tool_availability {
            let lazy = strings(availability.get("lazy_tools")).collect::<HashSet<_>>();
            let enabled = info.enabled_toolsets.as_deref();
            if let Some(items) = availability
                .get("unavailable_toolsets")
                .and_then(Value::as_array)
            {
                problems.extend(
                    items
                        .iter()
                        .filter_map(|item| toolset(item, enabled, &lazy)),
                );
            }
        }
        if let Some(warning) = info
            .config_warning
            .as_deref()
            .map(plain)
            .filter(|s| !s.is_empty())
        {
            problems.push(StartupProblem::Warning(warning));
        }
        (!problems.is_empty()).then(|| {
            Box::new(Self {
                problems,
                viewed: false,
            })
        })
    }
}

fn strings(value: Option<&Value>) -> impl Iterator<Item = &str> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn toolset(
    item: &Value,
    enabled: Option<&[String]>,
    lazy: &HashSet<&str>,
) -> Option<StartupProblem> {
    let id = item.get("id").and_then(Value::as_str);
    let name = item.get("name").and_then(Value::as_str).or(id)?;
    let key = id.unwrap_or(name);
    if enabled.is_some_and(|list| !list.iter().any(|ts| ts == key))
        || item.get("enabled").and_then(Value::as_bool) == Some(false)
        || item.get("lazy").and_then(Value::as_bool) == Some(true)
        || matches!(
            item.get("status").and_then(Value::as_str),
            Some("lazy" | "disabled")
        )
    {
        return None;
    }
    // Hermes includes lazy toolsets in unavailable_toolsets. Its lazy_tools
    // list names individual tools, so a toolset can contain both kinds.
    let mut tools = strings(item.get("tools")).peekable();
    if tools.peek().is_some() && tools.all(|tool| lazy.contains(tool)) {
        return None;
    }
    let name = plain(name);
    if name.is_empty() {
        return None;
    }
    let env_vars = strings(item.get("env_vars"))
        .filter(|s| environment_name(s))
        .map(str::to_owned)
        .collect();
    Some(StartupProblem::Toolset { name, env_vars })
}

fn environment_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|c| c == b'_' || c.is_ascii_alphabetic())
        && bytes.all(|c| c == b'_' || c.is_ascii_alphanumeric())
}

fn plain(text: &str) -> String {
    // Normalize the C1 forms of CSI, OSC and ST for the shared escape parser.
    let mut clean = if text.contains(['\u{9b}', '\u{9d}', '\u{9c}']) {
        let expanded = text
            .replace('\u{9b}', "\u{1b}[")
            .replace('\u{9d}', "\u{1b}]")
            .replace('\u{9c}', "\u{1b}\\");
        crate::side::clean_output(&expanded)
    } else {
        crate::side::clean_output(text)
    };
    clean.retain(|ch| ch.is_whitespace() || !crate::text::is_neutralized(ch));
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl SessionState {
    /// The report remains readable after the status chip has been dismissed.
    pub fn startup_problems(&self) -> &[StartupProblem] {
        self.startup_health.as_ref().map_or(&[], |h| &h.problems)
    }

    pub fn unread_startup_count(&self) -> usize {
        self.startup_health
            .as_ref()
            .filter(|h| !h.viewed)
            .map_or(0, |h| h.problems.len())
    }

    pub fn mark_startup_viewed(&mut self) {
        if let Some(health) = &mut self.startup_health {
            health.viewed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_health_accepts_only_whole_environment_names() {
        for good in ["_NAME", "KEY_2", "api_key"] {
            assert!(environment_name(good));
        }
        for invalid in ["", "1KEY", "KEY=value", "$KEY", "API KEY", "A\n", "A-B"] {
            assert!(!environment_name(invalid));
        }
    }

    #[test]
    fn session_health_removes_single_byte_control_sequences_and_their_contents() {
        assert_eq!(
            plain("\u{9d}title\u{9c}\u{9b}31mWarning\u{9b}0m"),
            "Warning"
        );
    }

    #[test]
    fn session_health_keeps_mixed_toolsets_and_filters_lazy_ones() {
        let item = serde_json::json!({"name":"test","tools":["later","missing"]});
        assert!(toolset(&item, None, &HashSet::from(["later"])).is_some());
        assert!(toolset(&item, None, &HashSet::from(["later", "missing"])).is_none());
        assert!(toolset(&item, Some(&[]), &HashSet::new()).is_none());
    }
}
