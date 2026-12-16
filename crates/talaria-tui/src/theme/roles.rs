//! Hermes skin keys per palette slot and inline role, in fallback order.

use super::{Polarity, Rgb, Skin, parse_color};

/// One role: its fallback key chain and whether it takes the semantic floor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleChain {
    /// The role name.
    pub role: &'static str,
    /// Skin keys, first parseable value wins.
    pub keys: &'static [&'static str],
    /// True for the semantic (higher-floor) roles.
    pub semantic: bool,
}

/// Every role chain of the binding table.
pub static CHAINS: &[RoleChain] = &[
    RoleChain {
        role: "primary",
        keys: &["ui_primary", "banner_title"],
        semantic: false,
    },
    RoleChain {
        role: "accent",
        keys: &["ui_accent", "banner_accent"],
        semantic: false,
    },
    RoleChain {
        role: "border",
        keys: &["input_rule", "ui_border", "banner_border"],
        semantic: false,
    },
    RoleChain {
        role: "prompt",
        keys: &["prompt", "banner_text"],
        semantic: false,
    },
    RoleChain {
        role: "muted",
        keys: &["banner_dim"],
        semantic: false,
    },
    RoleChain {
        role: "thinking",
        keys: &["ui_thinking", "banner_dim"],
        semantic: false,
    },
    RoleChain {
        role: "tool",
        keys: &["ui_tool", "ui_accent", "banner_accent"],
        semantic: false,
    },
    RoleChain {
        role: "ok",
        keys: &["ui_ok"],
        semantic: true,
    },
    RoleChain {
        role: "error",
        keys: &["ui_error"],
        semantic: true,
    },
    RoleChain {
        role: "diff added",
        keys: &["diff_added_word", "ui_ok"],
        semantic: true,
    },
    RoleChain {
        role: "diff removed",
        keys: &["diff_removed_word", "ui_error"],
        semantic: true,
    },
    RoleChain {
        role: "diff hunk",
        keys: &["session_border"],
        semantic: false,
    },
    RoleChain {
        role: "diff file",
        keys: &["session_label"],
        semantic: false,
    },
    RoleChain {
        role: "status text",
        keys: &["status_bar_text"],
        semantic: false,
    },
    RoleChain {
        role: "status muted",
        keys: &["status_bar_dim"],
        semantic: false,
    },
    RoleChain {
        role: "status success",
        keys: &["status_bar_good", "ui_ok"],
        semantic: true,
    },
    RoleChain {
        role: "status warning",
        keys: &["status_bar_warn", "ui_warn"],
        semantic: true,
    },
    RoleChain {
        role: "status error",
        keys: &["status_bar_critical", "status_bar_bad", "ui_error"],
        semantic: true,
    },
    RoleChain {
        role: "status attention",
        keys: &["status_bar_strong", "ui_accent"],
        semantic: true,
    },
];

/// The chain for one role, if it has one.
pub fn chain(role: &str) -> Option<&'static [&'static str]> {
    CHAINS
        .iter()
        .find(|entry| entry.role == role)
        .map(|entry| entry.keys)
}

/// Only the catalogue consumes panel colours and the extra text and status aliases.
pub(super) fn palette_keys(role: &str) -> &'static [&'static str] {
    match role {
        "background" => &["ui_bg", "status_bar_bg"],
        "surface" => &["ui_surface", "completion_menu_bg"],
        "foreground" => &["ui_text", "banner_text", "prompt", "status_bar_text"],
        "muted" => &["ui_muted", "banner_dim", "status_bar_dim"],
        "disabled" => &["ui_disabled", "status_bar_dim", "banner_dim"],
        "success" => &["ui_ok", "status_bar_good"],
        "warning" => &["ui_warn", "status_bar_warn"],
        "error" => &["ui_error", "status_bar_critical", "status_bar_bad"],
        "attention" => &["ui_attention", "status_bar_strong", "ui_accent", "ui_warn"],
        _ => chain(role).unwrap_or_default(),
    }
}

/// An overlay replaces the same key before trying the next alias.
pub(super) fn skin_color(skin: &Skin, polarity: Polarity, role: &str) -> Option<Rgb> {
    let overlay = match polarity {
        Polarity::Light => &skin.light_colors,
        Polarity::Dark => &skin.dark_colors,
    };
    palette_keys(role).iter().find_map(|key| {
        let value = overlay.get(*key).or_else(|| skin.colors.get(*key))?;
        parse_color(value)
    })
}
