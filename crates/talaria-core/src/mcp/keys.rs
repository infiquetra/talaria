//! The keys that the texts of `/mcp` name.

/// The label of the key bound to each action. An action without a key has none, and no text
/// offers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyLabels {
    /// `mcp_next_tab`: the next field of a form, or the other tab.
    pub next_tab: Option<String>,
    /// `mcp_reload`.
    pub reload: Option<String>,
    /// `mcp_add`.
    pub add: Option<String>,
    /// `mcp_test`.
    pub test: Option<String>,
    /// `mcp_toggle`.
    pub toggle: Option<String>,
    /// `mcp_tools_all`.
    pub tools_all: Option<String>,
    /// `mcp_set_key`.
    pub set_key: Option<String>,
    /// `mcp_sign_in`.
    pub sign_in: Option<String>,
    /// `mcp_remove`.
    pub remove: Option<String>,
    /// `mcp_apply`.
    pub apply: Option<String>,
    /// `mcp_save`.
    pub save: Option<String>,
    /// `mcp_open_link`.
    pub open_link: Option<String>,
    /// `mcp_copy`.
    pub copy: Option<String>,
    /// `mcp_paste_redirect`.
    pub paste_redirect: Option<String>,
}

impl Default for KeyLabels {
    fn default() -> Self {
        let label = |text: &str| Some(text.to_owned());
        Self {
            next_tab: label("Tab"),
            reload: label("Ctrl+R"),
            add: label("Ctrl+N"),
            test: label("Ctrl+T"),
            toggle: label("Ctrl+E"),
            tools_all: label("Ctrl+A"),
            set_key: label("Ctrl+K"),
            sign_in: label("Ctrl+O"),
            remove: label("Ctrl+D"),
            apply: label("Ctrl+Y"),
            save: label("Ctrl+S"),
            open_link: label("o"),
            copy: label("c"),
            paste_redirect: label("p"),
        }
    }
}

impl KeyLabels {
    /// A label as the texts with a small `ctrl+r` write it. Only the default key is written small.
    pub(super) fn small(&self, of: fn(&Self) -> &Option<String>) -> Option<String> {
        let label = of(self).as_ref()?;
        Some(if of(&Self::default()).as_ref() == Some(label) {
            label.to_lowercase()
        } else {
            label.clone()
        })
    }
}

/// The part of a text that names a key. It is empty when the action has none.
pub(super) fn with(key: &Option<String>, before: &str, after: &str) -> String {
    match key {
        Some(key) => format!("{before}{key}{after}"),
        None => String::new(),
    }
}

/// A bottom line. It leaves out the actions that have no key.
pub(super) fn hints(parts: &[(Option<&str>, &str)]) -> String {
    let parts: Vec<_> = parts
        .iter()
        .filter_map(|(key, what)| key.map(|key| format!("{key} {what}")))
        .collect();
    parts.join(" · ")
}
