//! Pure readers for workflow screens and command output.
use crate::wording5::*;

pub fn overlay_title_found(text: &str, title_fmt: &str, profile: &str) -> bool {
    let title = title_fmt.replace("<name>", profile);
    text.lines().any(|line| {
        line.trim()
            .trim_start_matches(['┌', '╭'])
            .trim_end_matches(['─', '┐', '╮'])
            .trim()
            .split("  ")
            .next()
            == Some(title.as_str())
    })
}
pub fn workflows_empty(text: &str) -> bool {
    text.contains(WORKFLOWS_EMPTY)
}
pub fn hivecode_status(text: &str) -> bool {
    text.contains(HIVECODE_STATUS)
        || text.lines().any(|line| {
            line.split_once(HIVECODE_STATUS_INSTALLED_PREFIX)
                .and_then(|(_, rest)| rest.split_once(")."))
                .is_some_and(|(origin, _)| !origin.trim().is_empty())
        })
}
pub fn created_folder(text: &str) -> bool {
    text.lines().any(|l| l.trim().starts_with(CREATED_FOLDER))
}
pub fn created(text: &str) -> bool {
    text.lines()
        .filter(|l| l.trim().starts_with(CREATED) && !l.trim().starts_with(CREATED_FOLDER))
        .count()
        == BUILTINS.len()
}
pub fn unchanged(text: &str) -> bool {
    text.lines()
        .filter(|l| l.trim().starts_with(UNCHANGED))
        .count()
        == BUILTINS.len()
}
pub fn installed(text: &str) -> bool {
    let mut current = None;
    let mut found = std::collections::BTreeSet::new();
    for line in text.lines().map(str::trim) {
        if let Some(name) = BUILTINS
            .iter()
            .find(|name| line.starts_with(&format!("{name}:")))
        {
            current = Some(*name);
            if line == format!("{name}: {INSTALLED}") {
                found.insert(*name);
            }
        }
        if line == format!("installed: {INSTALLED}")
            && let Some(name) = current
        {
            found.insert(name);
        }
    }
    found.len() == BUILTINS.len()
}
pub fn missing_tiers(text: &str) -> bool {
    text.lines().any(|l| l.trim().starts_with(MISSING_TIERS))
}
pub fn empty_list(text: &str) -> bool {
    text.lines().any(|l| l.trim() == EMPTY_LIST)
}
pub fn idle_screen(text: &str) -> bool {
    !overlay_title_found(text, WORKFLOWS_TITLE, "")
        && !text.lines().any(|line| {
            line.trim_start_matches(['┌', '╭'])
                .starts_with(WORKFLOW_RUN_TITLE)
        })
        && !turn_active(text)
        && composer_found(text)
}
pub(crate) fn turn_active(text: &str) -> bool {
    crate::screen4b::turn_active(text)
}
pub(crate) fn composer_found(text: &str) -> bool {
    crate::screen::empty_composer(text)
}
pub(crate) fn toggle_on(text: &str) -> bool {
    text.lines().any(|l| {
        l.trim() == HIVECODE_BADGE
            || l.split(['·', '│'])
                .any(|part| part.trim() == HIVECODE_BADGE)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_split_pane_truncated_composer_hint_counts_as_empty_composer() {
        let narrow = "│ > Type a message. Enter sends, Shift+Enter ad │\nfooter";
        assert!(composer_found(narrow));
        assert!(idle_screen(narrow));
        assert!(!composer_found("│ > draft message │\nfooter"));
    }
}
