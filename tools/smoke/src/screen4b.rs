//! Pure readers for capability and integration screens.

use crate::wording4b::*;

#[derive(Debug, PartialEq, Eq)]
pub struct McpRow {
    pub name: String,
    pub state: String,
}
#[derive(Debug, PartialEq, Eq)]
pub struct CatalogueRow {
    pub name: String,
    pub transport: String,
}
#[derive(Debug, PartialEq, Eq)]
pub struct CapabilityRow {
    pub name: String,
    pub enabled: Option<bool>,
    pub source: Option<String>,
    pub tools: Option<usize>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct CronRow {
    pub name: String,
    pub schedule: String,
    pub state: String,
}
#[derive(Debug, PartialEq, Eq)]
pub struct PlatformRow {
    pub name: String,
    pub state: String,
}
#[derive(Debug, PartialEq, Eq)]
pub enum FieldState {
    Set,
    NotSet,
    Stored(String),
}

fn row(line: &str) -> &str {
    let line = line.trim();
    line.strip_prefix(ROW_SELECTION_MARKS)
        .unwrap_or(line)
        .trim()
}

fn columns(line: &str) -> Vec<&str> {
    line.split("  ")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

fn title_line(line: &str) -> &str {
    let line = line.trim();
    line.strip_prefix("Keyboard only · ")
        .or_else(|| line.strip_prefix(MEMORY_SETTINGS_TAB))
        .or_else(|| line.strip_prefix(MEMORY_LEARNED_TAB))
        .unwrap_or(line)
}

pub fn overlay_title_found(text: &str, title_fmt: &str, profile: &str) -> bool {
    let title = title_fmt.replace("<name>", profile);
    text.lines().any(|line| {
        // Both tabs keep the overlay open, but /memory-settings must land on Settings.
        if title_fmt == MEMORY_TITLE_FMT && line.trim().starts_with("Tab:") {
            return line.trim().strip_prefix(MEMORY_SETTINGS_TAB) == Some(title.as_str());
        }
        let line = title_line(line);
        if title_fmt == CRON_TITLE_FMT
            && let Some(inbox) = line.strip_prefix(CRON_INBOX_PREFIX)
        {
            return inbox
                .split_once(" unread · profile ")
                .is_some_and(|(count, name)| {
                    !count.is_empty()
                        && count.bytes().all(|byte| byte.is_ascii_digit())
                        && name == profile
                });
        }
        columns(line).first() == Some(&title.as_str())
    })
}

pub fn mcp_rows(text: &str) -> Vec<McpRow> {
    text.lines()
        .filter_map(|line| {
            let c = columns(row(line));
            if c.len() >= 3 && MCP_KINDS.contains(&c[1]) {
                Some(McpRow {
                    name: c[0].into(),
                    state: c[2].into(),
                })
            } else if c.len() == 2
                && MCP_STATE_PREFIXES
                    .iter()
                    .any(|state| c[1].starts_with(*state))
            {
                Some(McpRow {
                    name: c[0].into(),
                    state: c[1].into(),
                })
            } else {
                None
            }
        })
        .collect()
}

pub fn catalogue_rows(text: &str) -> Vec<CatalogueRow> {
    text.lines()
        .filter_map(|line| {
            let c = columns(row(line));
            if c.len() >= 2 && c[1] == MCP_REMOTE {
                Some(CatalogueRow {
                    name: c[0].into(),
                    transport: c[1].into(),
                })
            } else {
                None
            }
        })
        .collect()
}

pub fn catalogue_transport_found(text: &str) -> bool {
    text.contains(MCP_BAD_TRANSPORT)
}

/// The Servers page without a tab strip, either at rest or with the browse filter active.
pub(crate) fn mcp_servers_only(text: &str, filtered: bool) -> bool {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.chars().all(|c| matches!(c, '─' | '═' | '-')));
    let title = MCP_TITLE_FMT.replace("<name>", "fixture");
    let (filter, empty) = if filtered {
        (
            format!("Keyboard only · filter: {MCP_FILTER}"),
            format!("No server matches \"{MCP_FILTER}\"."),
        )
    } else {
        (
            "Keyboard only · type to filter".to_owned(),
            format!(
                "{} Ctrl+N adds one.",
                MCP_EMPTY_FMT.replace("<name>", "fixture")
            ),
        )
    };
    if lines.next() != Some(title.as_str()) || lines.next() != Some(filter.as_str()) {
        return false;
    }
    let body = lines.next();
    let rows = mcp_rows(text);
    let valid = if rows.is_empty() {
        body == Some(empty.as_str())
    } else {
        body != Some(empty.as_str())
            && (!filtered
                || rows
                    .iter()
                    .all(|row| row.name.to_lowercase().contains(MCP_FILTER)))
    };
    valid
        && lines
            .next_back()
            .is_some_and(|line| line.starts_with("Enter tools · "))
        && !text.contains("Catalogue")
        && !text.contains("Hermes's catalogue")
        && !text.contains("Could not load")
        && !catalogue_transport_found(text)
}

pub fn capabilities_tab_rows(text: &str) -> Vec<CapabilityRow> {
    text.lines()
        .filter_map(|line| {
            let line = row(line);
            let (enabled, rest) = if let Some(s) = line.strip_prefix(CAPABILITIES_ON) {
                (true, s)
            } else {
                (false, line.strip_prefix(CAPABILITIES_OFF)?)
            };
            let c = columns(rest.trim());
            let name = *c.first()?;
            if name.is_empty() {
                return None;
            }
            let tools = c.iter().skip(1).find_map(|s| {
                s.strip_suffix(CAPABILITIES_TOOLS_SUFFIX)
                    .and_then(|n| n.parse().ok())
            });
            let source = c
                .iter()
                .skip(1)
                .find(|s| CAPABILITIES_SOURCES.contains(s))
                .map(|s| (*s).to_string());
            Some(CapabilityRow {
                name: name.into(),
                enabled: Some(enabled),
                source,
                tools,
            })
        })
        .collect()
}

pub fn capabilities_categories(text: &str) -> Vec<String> {
    let mut previous = None;
    let mut categories = Vec::new();
    for line in text.lines() {
        if !capabilities_tab_rows(line).is_empty() {
            if let Some(category) = previous.take() {
                categories.push(category);
            }
        } else {
            let s = line.trim();
            previous = if !s.is_empty() && !s.contains("  ") && !s.starts_with('>') {
                Some(s.to_string())
            } else {
                None
            };
        }
    }
    categories
}

pub fn memory_sections(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            MEMORY_SECTIONS
                .iter()
                .find(|section| {
                    line == **section
                        || line
                            .strip_prefix(**section)
                            .is_some_and(|rest| rest.starts_with("  "))
                })
                .map(|s| (*s).to_string())
        })
        .collect()
}

pub fn cron_rows(text: &str) -> Vec<CronRow> {
    text.lines()
        .filter_map(|line| {
            let c = columns(row(line));
            if c.len() >= 3 && (c[2] == CRON_STATES[1] || c[2].starts_with(CRON_STATES[0])) {
                Some(CronRow {
                    name: c[0].into(),
                    schedule: c[1].into(),
                    state: c[2].into(),
                })
            } else {
                None
            }
        })
        .collect()
}

pub fn cron_empty_found(text: &str, profile: &str) -> bool {
    let empty = CRON_EMPTY_FMT.replace("<name>", profile);
    text.contains(&empty) || text.contains(&empty.replace("ctrl+n", "Ctrl+N"))
}

pub fn platform_rows(text: &str) -> Vec<PlatformRow> {
    text.lines()
        .filter_map(|line| {
            let line = row(line);
            let c = columns(line);
            let c = if c.len() == 1 {
                line.split_once(" · ")
                    .map_or(c, |(name, state)| vec![name, state])
            } else {
                c
            };
            if c.len() == 2
                && PLATFORM_STATES.iter().any(|state| {
                    c[1] == *state
                        || c[1].strip_prefix(*state).is_some_and(|tail| {
                            tail.starts_with(':')
                                || tail.starts_with(" · ")
                                || tail.starts_with(" (")
                        })
                })
            {
                Some(PlatformRow {
                    name: c[0].into(),
                    state: c[1].into(),
                })
            } else {
                None
            }
        })
        .collect()
}

pub fn field_state(text: &str, field: &str) -> Option<FieldState> {
    for line in text.lines() {
        let visible = row(line);
        if let Some((label, state)) = visible.split_once(": ")
            && (label == field || label.contains(&format!("({field})")))
        {
            return match state.trim() {
                FIELD_SET => Some(FieldState::Set),
                FIELD_NOT_SET => Some(FieldState::NotSet),
                value => [FIELD_SET, FIELD_NOT_SET].iter().find_map(|prefix| {
                    value
                        .strip_prefix(&format!("{prefix} "))
                        .map(|stored| FieldState::Stored(stored.trim().into()))
                }),
            };
        }
        let c = columns(line.trim());
        if c.len() < 2 {
            continue;
        }
        let label = c[0];
        if label != field && !label.contains(&format!("({field})")) {
            continue;
        }
        let state = c[1];
        if matches!(state, FIELD_SET | FIELD_NOT_SET) && c.len() > 2 {
            return Some(FieldState::Stored(c[2..].join("  ")));
        }
        if state == FIELD_NOT_SET {
            return Some(FieldState::NotSet);
        }
        if state == FIELD_SET {
            return Some(FieldState::Set);
        }
        for state_prefix in [FIELD_SET, FIELD_NOT_SET] {
            if let Some(value) = state
                .strip_prefix(state_prefix)
                .and_then(|rest| rest.strip_prefix(' '))
            {
                return Some(FieldState::Stored(value.into()));
            }
        }
    }
    None
}

pub fn refusal_found(text: &str, exact: &str) -> bool {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .contains(&exact.split_whitespace().collect::<Vec<_>>().join(" "))
}
pub fn write_banner_found(text: &str) -> bool {
    WRITE_BANNERS.iter().any(|banner| text.contains(banner))
}
pub fn consent_found(text: &str, profile: &str) -> bool {
    consent_message_found(text, profile) && consent_hint_found(text)
}
pub(crate) fn consent_message_found(text: &str, profile: &str) -> bool {
    [CONNECTORS_CONSENT_FMT, CONNECTORS_SIGNED_OUT_FMT]
        .iter()
        .any(|wording| refusal_found(text, &wording.replace("<p>", profile)))
}
pub(crate) fn consent_hint_found(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains(CONNECTORS_CONSENT_HINT) || lower.contains(CONNECTORS_MESSAGING_HINT)
}
pub(crate) fn turn_active(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    let thinking_after_composer = match lines.iter().rposition(|line| {
        let line = line.trim();
        let line = line
            .strip_prefix('│')
            .map(|inner| inner.strip_suffix('│').unwrap_or(inner).trim())
            .unwrap_or(line);
        line.starts_with(COMPOSER) || line.starts_with('›')
    }) {
        Some(idx) => lines[idx + 1..]
            .iter()
            .any(|line| line.contains("∴ thinking")),
        None => text.contains("∴ thinking"),
    };
    thinking_after_composer
        || lines
            .into_iter()
            .flat_map(|line| line.split(['│', '·']))
            .any(|part| {
                part.trim().split_once(' ').is_some_and(|(count, state)| {
                    state == "working" && count.parse::<u64>().is_ok_and(|n| n > 0)
                })
            })
}
pub(crate) fn overlay_open(text: &str) -> bool {
    let titles = [
        MCP_TITLE_FMT,
        CAPABILITIES_TITLE_FMT,
        MEMORY_TITLE_FMT,
        CRON_TITLE_FMT,
        MESSAGING_TITLE_FMT,
    ];
    text.lines().any(|line| {
        let line = title_line(line);
        line.starts_with(CRON_INBOX_PREFIX)
            || titles
                .iter()
                .any(|title| line.starts_with(title.split("<name>").next().unwrap_or(title)))
    }) || consent_hint_found(text)
}

pub fn idle_screen(text: &str) -> bool {
    !overlay_open(text) && !turn_active(text) && crate::screen::empty_composer(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_values_in_later_columns_are_never_treated_as_masked() {
        for state in [FIELD_SET, FIELD_NOT_SET] {
            assert_eq!(
                field_state(
                    &format!("{SIGNAL_URL_FIELD}  {state}  unexpected"),
                    SIGNAL_URL_FIELD
                ),
                Some(FieldState::Stored("unexpected".into()))
            );
        }
    }

    #[test]
    fn composer_can_have_a_footer_but_a_draft_is_never_idle() {
        assert!(idle_screen(">\nfooter"));
        assert!(!idle_screen(">\n> draft\nfooter"));
        assert!(!idle_screen("│ > ─ │\nfooter"));
        assert!(!idle_screen("│ > ││\nfooter"));
        assert!(!idle_screen("Enter continue · Esc back\n>"));
    }

    #[test]
    fn colon_fields_keep_trailing_values_visible() {
        for state in [FIELD_SET, FIELD_NOT_SET] {
            assert_eq!(
                field_state(
                    &format!("{SIGNAL_URL_FIELD}: {state}  set"),
                    SIGNAL_URL_FIELD
                ),
                Some(FieldState::Stored("set".into()))
            );
        }
    }

    #[test]
    fn documented_selection_and_narrow_rows_keep_their_identity() {
        assert_eq!(catalogue_rows("› deepwiki  remote")[0].name, MCP_FILTER);
        assert_eq!(
            mcp_rows("› docs  connected · 3 tools")[0].state,
            "connected · 3 tools"
        );
        assert_eq!(
            platform_rows("› Signal  retrying: waiting · 1 waiting to pair")[0].name,
            SIGNAL_ROW
        );
        assert_eq!(platform_rows("Matrix  restart needed").len(), 1);
    }
}
