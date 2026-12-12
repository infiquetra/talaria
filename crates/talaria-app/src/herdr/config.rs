//! Seat sidecar configuration (legacy pre-`hc` polling settings are retired).

/// Retained marker configuration for callers that still carry an optional Herdr slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HerdrConfig {
    /// Whether seat state reporting (OSC 7501 and the private sidecar) is enabled.
    pub report_state: bool,
    /// Whether `<hc from="...">...</hc>` bracketed pastes unwrap slash commands.
    pub allow_hc_slash_commands: bool,
}
