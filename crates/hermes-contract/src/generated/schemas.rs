// Hermes v1.0.0 commit 2e0157dd930767521e3f9ed1a7f61a7b59a0576d contract sha256 9e4f892b0dc2661890db30c8fffe491a62ac0581141a22fcd3ec444342196c05
#![allow(
    dead_code,
    clippy::derivable_impls,
    clippy::should_implement_trait,
    clippy::unit_arg
)]
#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

#[doc = "`A2aForwardParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct A2aForwardParams {
    pub agent: ::std::string::String,
    pub context_id: ::std::string::String,
    pub input_id: ::std::string::String,
    pub peer: ::std::string::String,
    pub tenant: ::std::string::String,
    pub text: ::std::string::String,
}
#[doc = "`A2aForwardResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct A2aForwardResult {
    pub admission_id: ::std::string::String,
    pub authority_epoch: i64,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub execution_generation: ::std::option::Option<i64>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub outcome: ::std::option::Option<::std::string::String>,
    #[serde(rename = "ref")]
    pub ref_: CanonicalSessionRef,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub result: ::std::option::Option<::serde_json::Value>,
    pub sequence: i64,
    pub session_id: ::std::string::String,
    pub status: Status,
}
#[doc = "`AccountOwner`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct AccountOwner {
    #[serde(rename = "type")]
    pub type_: AccountOwnerType,
}
#[doc = "`AccountOwnerType`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum AccountOwnerType {
    #[serde(rename = "account")]
    Account,
}
impl ::std::fmt::Display for AccountOwnerType {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Account => f.write_str("account"),
        }
    }
}
impl ::std::str::FromStr for AccountOwnerType {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "account" => Ok(Self::Account),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for AccountOwnerType {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for AccountOwnerType {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ActiveIdResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ActiveIdResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub active_id: ::std::option::Option<::std::string::String>,
}
#[doc = "One live child from ``agent/subagents/registry.py::list_active_subagents`` (the record\nis extended by the child runner — ``missed_steer`` etc. — so it stays open)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ActiveSubagent {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub delegation_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub depth: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub goal: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub owner_agent_session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub parent_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<::std::string::String>,
    pub subagent_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_count: ::std::option::Option<i64>,
}
#[doc = "``gateway/session_contract.py::AdmissionReceipt`` as ``dataclasses.asdict`` sends it."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct AdmissionStatus {
    pub admission_id: ::std::string::String,
    pub authority_epoch: i64,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub execution_generation: ::std::option::Option<i64>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub outcome: ::std::option::Option<::std::string::String>,
    #[serde(rename = "ref")]
    pub ref_: CanonicalSessionRef,
    pub sequence: i64,
    pub status: Status,
}
#[doc = "``methods_tools._plugin_rows`` + ``plugins_cmd_catalog.catalog_row_fields`` provenance."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct AgentPluginRow {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub catalog_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub catalog_sha: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub catalog_tier: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub catalog_version: ::std::option::Option<::std::string::String>,
    pub description: ::std::string::String,
    pub has_desktop_half: bool,
    pub install_dir: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub installed_sha: ::std::option::Option<::std::string::String>,
    pub key: ::std::string::String,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pinned_sha: ::std::option::Option<::std::string::String>,
    pub portable: bool,
    pub servers: ::std::vec::Vec<PluginServerRow>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub settings_schema: ::std::option::Option<::std::vec::Vec<PluginSettingField>>,
    pub source: ::std::string::String,
    pub status: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub tools: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub update_available: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub update_target: ::std::option::Option<::std::string::String>,
    pub version: ::std::string::String,
}
#[doc = "A session-authority local-viewer turn: one line the agent printed through ``_print_fn``\n(subagent completion, compaction, errors, budget notices), which main's classic CLI rendered\nthrough ``_agent_status_print``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct AgentPrintPayload {
    pub text: ::std::string::String,
}
#[doc = "`AgentProcessRow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct AgentProcessRow {
    pub command: ::std::string::String,
    pub session_id: ::std::string::String,
    pub status: ::std::string::String,
    pub uptime: i64,
}
#[doc = "`AgentsListParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct AgentsListParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`AgentsListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct AgentsListResult {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub processes: ::std::vec::Vec<AgentProcessRow>,
}
#[doc = "`Alias`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct Alias(::std::string::String);
impl ::std::ops::Deref for Alias {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<Alias> for ::std::string::String {
    fn from(value: Alias) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for Alias {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        static PATTERN: ::std::sync::LazyLock<::regress::Regex> =
            ::std::sync::LazyLock::new(|| {
                ::regress::Regex::new("^[a-z0-9][a-z0-9-]{0,31}$").unwrap()
            });
        if PATTERN.find(value).is_none() {
            return Err("doesn't match pattern \"^[a-z0-9][a-z0-9-]{0,31}$\"".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for Alias {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Alias {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for Alias {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`AmountUsd`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum AmountUsd {
    Number(f64),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for AmountUsd {
    fn default() -> Self {
        AmountUsd::Null
    }
}
impl ::std::convert::From<f64> for AmountUsd {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}
#[doc = "`Answer`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Answer {
    SetupNameAnswer(SetupNameAnswer),
    SetupThemeAnswer(SetupThemeAnswer),
    SetupLayoutAnswer(SetupLayoutAnswer),
    SetupConnectorsAnswer(SetupConnectorsAnswer),
    SetupPluginsAnswer(SetupPluginsAnswer),
    SetupTourAnswer(SetupTourAnswer),
    SetupBuildAnswer(SetupBuildAnswer),
    Null,
}
impl ::std::default::Default for Answer {
    fn default() -> Self {
        Answer::Null
    }
}
impl ::std::convert::From<SetupNameAnswer> for Answer {
    fn from(value: SetupNameAnswer) -> Self {
        Self::SetupNameAnswer(value)
    }
}
impl ::std::convert::From<SetupThemeAnswer> for Answer {
    fn from(value: SetupThemeAnswer) -> Self {
        Self::SetupThemeAnswer(value)
    }
}
impl ::std::convert::From<SetupLayoutAnswer> for Answer {
    fn from(value: SetupLayoutAnswer) -> Self {
        Self::SetupLayoutAnswer(value)
    }
}
impl ::std::convert::From<SetupConnectorsAnswer> for Answer {
    fn from(value: SetupConnectorsAnswer) -> Self {
        Self::SetupConnectorsAnswer(value)
    }
}
impl ::std::convert::From<SetupPluginsAnswer> for Answer {
    fn from(value: SetupPluginsAnswer) -> Self {
        Self::SetupPluginsAnswer(value)
    }
}
impl ::std::convert::From<SetupTourAnswer> for Answer {
    fn from(value: SetupTourAnswer) -> Self {
        Self::SetupTourAnswer(value)
    }
}
impl ::std::convert::From<SetupBuildAnswer> for Answer {
    fn from(value: SetupBuildAnswer) -> Self {
        Self::SetupBuildAnswer(value)
    }
}
#[doc = "`AppVersion`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct AppVersion(::std::string::String);
impl ::std::ops::Deref for AppVersion {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<AppVersion> for ::std::string::String {
    fn from(value: AppVersion) -> Self {
        value.0
    }
}
impl ::std::default::Default for AppVersion {
    fn default() -> Self {
        AppVersion("".to_string())
    }
}
impl ::std::str::FromStr for AppVersion {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 64usize {
            return Err("longer than 64 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for AppVersion {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for AppVersion {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for AppVersion {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`ApprovalAccessLevel`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ApprovalAccessLevel {
    #[serde(rename = "read")]
    Read,
    #[serde(rename = "read_write")]
    ReadWrite,
}
impl ::std::fmt::Display for ApprovalAccessLevel {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Read => f.write_str("read"),
            Self::ReadWrite => f.write_str("read_write"),
        }
    }
}
impl ::std::str::FromStr for ApprovalAccessLevel {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "read" => Ok(Self::Read),
            "read_write" => Ok(Self::ReadWrite),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ApprovalAccessLevel {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ApprovalAccessLevel {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``session_lifecycle._announce_cancelled_gateway_approvals`` (broadcast).\n\nOne frame for every pending approval dropped by an interrupt / reap / teardown (#106678) — the\ndeny-resolve is silent without it, so a reconnecting client's prompt looks lost rather than cancelled.\n``cancelled_count`` is the number of dropped entries; ``request_ids`` omits empty/missing ids, so the\ntwo can disagree when an entry has no request_id."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ApprovalCancelledPayload {
    pub cancelled_count: i64,
    pub reason: ::std::string::String,
    pub request_ids: ::std::vec::Vec<::std::string::String>,
    pub session_id: ::std::string::String,
    pub stored_session_id: ::std::string::String,
}
#[doc = "`ApprovalChoice`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ApprovalChoice {
    #[serde(rename = "once")]
    Once,
    #[serde(rename = "session")]
    Session,
    #[serde(rename = "always")]
    Always,
    #[serde(rename = "deny")]
    Deny,
}
impl ::std::fmt::Display for ApprovalChoice {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Once => f.write_str("once"),
            Self::Session => f.write_str("session"),
            Self::Always => f.write_str("always"),
            Self::Deny => f.write_str("deny"),
        }
    }
}
impl ::std::str::FromStr for ApprovalChoice {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "once" => Ok(Self::Once),
            "session" => Ok(Self::Session),
            "always" => Ok(Self::Always),
            "deny" => Ok(Self::Deny),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ApprovalChoice {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ApprovalChoice {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ApprovalKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ApprovalKind {
    #[serde(rename = "command")]
    Command,
    #[serde(rename = "access")]
    Access,
    #[serde(rename = "network")]
    Network,
}
impl ::std::fmt::Display for ApprovalKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Command => f.write_str("command"),
            Self::Access => f.write_str("access"),
            Self::Network => f.write_str("network"),
        }
    }
}
impl ::std::str::FromStr for ApprovalKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "command" => Ok(Self::Command),
            "access" => Ok(Self::Access),
            "network" => Ok(Self::Network),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ApprovalKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ApprovalKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ApprovalPendingParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ApprovalPendingParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`ApprovalPendingResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ApprovalPendingResult {
    pub approvals: ::std::vec::Vec<PendingApproval>,
}
#[doc = "`ApprovalReceivedParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ApprovalReceivedParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub request_id: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "`ApprovalReceivedResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ApprovalReceivedResult {
    pub acknowledged: bool,
}
#[doc = "``tui_gateway/server.py::_approval_request_payload`` — the command is redacted server-side.\n\n``kind`` selects the card; absent means ``command``. A sandbox asks for a folder with\n``access`` (``path``, and ``access`` read or read_write) and for a site with ``network``\n(``host``, and an optional display ``label``). ``risk`` is one short line shown under the\nfolder or site. On those two kinds ``once`` allows until the sandbox is switched off and\n``always`` saves the rule; a ``deny`` answer may carry the user's ``reason``.\n\nAn ``access`` request without a ``path`` and a ``network`` request without a ``host`` are\nrefused: the desktop answers with an error and shows no card. A card that outlives its turn\nstays on screen only while its sender lists it in ``approval.pending``: the desktop removes\na card that list does not name."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ApprovalRequestParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub access: ::std::option::Option<ApprovalAccessLevel>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub allow_permanent: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub allow_session: ::std::option::Option<bool>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub choices: ::std::vec::Vec<ApprovalChoice>,
    #[serde(default)]
    pub command: ::std::string::String,
    #[serde(default)]
    pub description: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub gateway_session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub host: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub kind: ::std::option::Option<ApprovalKind>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub label: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub path: ::std::option::Option<::std::string::String>,
    pub request_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub risk: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub smart_denied: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_name: ::std::option::Option<::std::string::String>,
}
#[doc = "``choice`` is one of the offered ``approval`` choices (once / session / always / deny); ``all``\nresolves every pending approval, ``request_id`` a specific one, neither the oldest. ``reason`` is\nwhy the user denied an ``access`` or ``network`` card; command approvals ignore it."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ApprovalRespondParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub all: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub choice: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub request_id: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`ApprovalRespondResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ApprovalRespondResult {
    pub resolved: i64,
}
#[doc = "``reason``: why the user denied an ``access`` or ``network`` card; command approvals ignore it."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ApprovalResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub all: ::std::option::Option<bool>,
    pub choice: ApprovalChoice,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
}
#[doc = "`Arch`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct Arch(::std::string::String);
impl ::std::ops::Deref for Arch {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<Arch> for ::std::string::String {
    fn from(value: Arch) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for Arch {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 32usize {
            return Err("longer than 32 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for Arch {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Arch {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for Arch {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`ArgumentMode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ArgumentMode {
    #[serde(rename = "options")]
    Options,
    #[serde(rename = "text")]
    Text,
    #[serde(rename = "mixed")]
    Mixed,
}
impl ::std::fmt::Display for ArgumentMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Options => f.write_str("options"),
            Self::Text => f.write_str("text"),
            Self::Mixed => f.write_str("mixed"),
        }
    }
}
impl ::std::str::FromStr for ArgumentMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "options" => Ok(Self::Options),
            "text" => Ok(Self::Text),
            "mixed" => Ok(Self::Mixed),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ArgumentMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ArgumentMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``methods_prompt.py::_attached_image_result``: the image is queued for the next turn."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct AttachedImageResult {
    pub attached: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub bytes: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub count: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub height: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub path: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub remainder: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub token_estimate: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub width: ::std::option::Option<i64>,
}
#[doc = "`Auth`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Auth {
    Boolean(bool),
    String(::std::string::String),
}
impl ::std::default::Default for Auth {
    fn default() -> Self {
        Auth::Boolean(false)
    }
}
impl ::std::fmt::Display for Auth {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match self {
            Self::Boolean(x) => x.fmt(f),
            Self::String(x) => x.fmt(f),
        }
    }
}
impl ::std::convert::From<bool> for Auth {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "A crash-interrupted turn was scheduled to continue right after this resume."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct AutoContinue {
    pub attempt: i64,
    pub interrupted_at: f64,
}
#[doc = "`AutoReloadCardKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum AutoReloadCardKind {
    #[serde(rename = "canonical")]
    Canonical,
    #[serde(rename = "distinct")]
    Distinct,
    #[serde(rename = "none")]
    None,
}
impl ::std::fmt::Display for AutoReloadCardKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Canonical => f.write_str("canonical"),
            Self::Distinct => f.write_str("distinct"),
            Self::None => f.write_str("none"),
        }
    }
}
impl ::std::str::FromStr for AutoReloadCardKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "canonical" => Ok(Self::Canonical),
            "distinct" => Ok(Self::Distinct),
            "none" => Ok(Self::None),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for AutoReloadCardKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for AutoReloadCardKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`Basis`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Basis {
    #[serde(rename = "system")]
    System,
    #[serde(rename = "page")]
    Page,
}
impl ::std::fmt::Display for Basis {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::System => f.write_str("system"),
            Self::Page => f.write_str("page"),
        }
    }
}
impl ::std::str::FromStr for Basis {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "system" => Ok(Self::System),
            "page" => Ok(Self::Page),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Basis {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Basis {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``agent/battery.py::battery_category`` colour bucket."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum BatteryCategory {
    #[serde(rename = "good")]
    Good,
    #[serde(rename = "warn")]
    Warn,
    #[serde(rename = "bad")]
    Bad,
    #[serde(rename = "critical")]
    Critical,
    #[serde(rename = "dim")]
    Dim,
}
impl ::std::fmt::Display for BatteryCategory {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Good => f.write_str("good"),
            Self::Warn => f.write_str("warn"),
            Self::Bad => f.write_str("bad"),
            Self::Critical => f.write_str("critical"),
            Self::Dim => f.write_str("dim"),
        }
    }
}
impl ::std::str::FromStr for BatteryCategory {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "good" => Ok(Self::Good),
            "warn" => Ok(Self::Warn),
            "bad" => Ok(Self::Bad),
            "critical" => Ok(Self::Critical),
            "dim" => Ok(Self::Dim),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for BatteryCategory {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for BatteryCategory {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`BillingAutoReload`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingAutoReload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub card: ::std::option::Option<BillingAutoReloadCard>,
    pub enabled: bool,
    pub reload_to_display: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reload_to_usd: ::std::option::Option<::std::string::String>,
    pub threshold_display: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub threshold_usd: ::std::option::Option<::std::string::String>,
}
#[doc = "Only ``distinct`` carries the payment-method identity."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingAutoReloadCard {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub brand: ::std::option::Option<::std::string::String>,
    pub kind: AutoReloadCardKind,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last4: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub payment_method_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`BillingAutoReloadParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingAutoReloadParams {
    #[serde(default)]
    pub enabled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::billing_auto_reload_params_threshold")]
    pub threshold: Threshold,
    #[serde(default = "defaults::billing_auto_reload_params_top_up_amount")]
    pub top_up_amount: TopUpAmount,
}
impl ::std::default::Default for BillingAutoReloadParams {
    fn default() -> Self {
        Self {
            enabled: Default::default(),
            profile: Default::default(),
            threshold: defaults::billing_auto_reload_params_threshold(),
            top_up_amount: defaults::billing_auto_reload_params_top_up_amount(),
        }
    }
}
#[doc = "``agent/billing_links.py::BillingBlock.to_dict`` (+ ``unverified`` from conversation_loop)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingBlock {
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub billing_url: ::std::option::Option<::std::string::String>,
    pub is_nous: bool,
    pub message: ::std::string::String,
    pub model: ::std::string::String,
    pub provider: ::std::string::String,
    pub provider_label: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub unverified: ::std::option::Option<bool>,
}
#[doc = "`BillingCardInfo`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingCardInfo {
    pub brand: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display: ::std::option::Option<::std::string::String>,
    pub last4: ::std::string::String,
    pub masked: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resolved_via: ::std::option::Option<::std::string::String>,
}
#[doc = "`BillingChargeParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingChargeParams {
    #[serde(default = "defaults::billing_charge_params_amount_usd")]
    pub amount_usd: AmountUsd,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub idempotency_key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for BillingChargeParams {
    fn default() -> Self {
        Self {
            amount_usd: defaults::billing_charge_params_amount_usd(),
            idempotency_key: Default::default(),
            profile: Default::default(),
        }
    }
}
#[doc = "``202 {chargeId}`` — money is not confirmed yet; poll ``billing.charge_status``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingChargeResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub actor: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub charge_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub code: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub idempotency_key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub payload:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub portal_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub recovery: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::billing_charge_result_retry_after")]
    pub retry_after: RetryAfter,
}
#[doc = "`BillingChargeStatusParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct BillingChargeStatusParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub charge_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "Single status read (pending | settled | failed); the caller drives the poll cadence."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingChargeStatusResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub actor: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::billing_charge_status_result_amount_usd")]
    pub amount_usd: AmountUsd,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub code: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub payload:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub portal_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub recovery: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::billing_charge_status_result_retry_after")]
    pub retry_after: RetryAfter,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub settled_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<::std::string::String>,
}
#[doc = "`BillingKeepGoingOnCreditsParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct BillingKeepGoingOnCreditsParams {
    #[serde(default)]
    pub enabled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`BillingMonthlyCap`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingMonthlyCap {
    pub is_default_ceiling: bool,
    pub limit_display: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub limit_usd: ::std::option::Option<::std::string::String>,
    pub spent_display: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub spent_this_month_usd: ::std::option::Option<::std::string::String>,
}
#[doc = "A write with no success payload beyond ``ok``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingMutationResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub actor: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub code: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub payload:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub portal_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub recovery: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::billing_mutation_result_retry_after")]
    pub retry_after: RetryAfter,
}
#[doc = "``_serialize_payment_method``: each kind emits only its own fields (a ``card`` never carries\n``email``; ``unknown`` carries what the server called it in ``raw_kind``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingPaymentMethod {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub brand: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub email: ::std::option::Option<::std::string::String>,
    pub kind: PaymentMethodKind,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last4: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub raw_kind: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resolved_via: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub wallet: ::std::option::Option<::std::string::String>,
}
#[doc = "``_billing_pending_change``: ``message`` + the raw NAS body in ``payload`` on success."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingPendingChangeResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub actor: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub code: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub payload:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub portal_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub recovery: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::billing_pending_change_result_retry_after")]
    pub retry_after: RetryAfter,
}
#[doc = "``_serialize_billing_state`` (money as strings); the ``except`` fallback emits only\n``ok / logged_in / free_tier_account / error``, so everything else is optional."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingStateResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub auto_reload: ::std::option::Option<BillingAutoReload>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub balance_display: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub balance_usd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub can_change_plan: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub can_charge: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub card: ::std::option::Option<BillingCardInfo>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub charge_presets: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub charge_presets_display: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cli_billing_enabled: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub free_tier_account: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub free_tier_model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub is_admin: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub keep_going_on_credits: ::std::option::Option<bool>,
    pub logged_in: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub max_usd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub min_usd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub monthly_cap: ::std::option::Option<BillingMonthlyCap>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub org_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub org_slug: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub payment_method: ::std::option::Option<BillingPaymentMethod>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plan_usage: ::std::option::Option<PlanUsage>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub portal_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub role: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage: ::std::option::Option<UsageModel>,
}
#[doc = "`BillingStepUpParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct BillingStepUpParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "``granted`` false when the server downscopes (also on every error envelope)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingStepUpResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub actor: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub code: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub granted: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub payload:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub portal_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub recovery: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::billing_step_up_result_retry_after")]
    pub retry_after: RetryAfter,
}
#[doc = "``methods_session`` billing.step_up on_verification."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BillingStepUpVerificationPayload {
    pub user_code: ::std::string::String,
    pub verification_url: ::std::string::String,
}
#[doc = "`Body`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Body {
    UnrestrictedBody(ConnectorPolicyUnrestrictedBody),
    DenyAllBody(ConnectorPolicyDenyAllBody),
    AllowBody(ConnectorPolicyAllowBody),
    DenyBody(ConnectorPolicyDenyBody),
}
impl ::std::convert::From<ConnectorPolicyUnrestrictedBody> for Body {
    fn from(value: ConnectorPolicyUnrestrictedBody) -> Self {
        Self::UnrestrictedBody(value)
    }
}
impl ::std::convert::From<ConnectorPolicyDenyAllBody> for Body {
    fn from(value: ConnectorPolicyDenyAllBody) -> Self {
        Self::DenyAllBody(value)
    }
}
impl ::std::convert::From<ConnectorPolicyAllowBody> for Body {
    fn from(value: ConnectorPolicyAllowBody) -> Self {
        Self::AllowBody(value)
    }
}
impl ::std::convert::From<ConnectorPolicyDenyBody> for Body {
    fn from(value: ConnectorPolicyDenyBody) -> Self {
        Self::DenyBody(value)
    }
}
#[doc = "``profile`` is the SENDER bot; it routes the call to that profile's connection."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct BotDeliveryListParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`BotDeliveryListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BotDeliveryListResult {
    pub deliveries: ::std::vec::Vec<BotDeliveryRow>,
    pub sender: ::std::string::String,
}
#[doc = "``bots/delivery_status.py::list_sender_deliveries``. ``since`` is the receipt's last\nwrite (epoch seconds); ``waiting_on`` is set for ``waiting_on_you``, ``reason`` (+ ``error``)\nfor ``failed`` — ``unknown_outcome`` means the target may have acted: never resend it."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BotDeliveryRow {
    pub delivery_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    pub preview: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    pub since: f64,
    pub state: BotDeliveryState,
    pub target: ::std::string::String,
    pub target_handle: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub waiting_on: ::std::option::Option<::std::string::String>,
}
#[doc = "`BotDeliveryState`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum BotDeliveryState {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "claimed")]
    Claimed,
    #[serde(rename = "working")]
    Working,
    #[serde(rename = "waiting_on_you")]
    WaitingOnYou,
    #[serde(rename = "failed")]
    Failed,
}
impl ::std::fmt::Display for BotDeliveryState {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Queued => f.write_str("queued"),
            Self::Claimed => f.write_str("claimed"),
            Self::Working => f.write_str("working"),
            Self::WaitingOnYou => f.write_str("waiting_on_you"),
            Self::Failed => f.write_str("failed"),
        }
    }
}
impl ::std::str::FromStr for BotDeliveryState {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "queued" => Ok(Self::Queued),
            "claimed" => Ok(Self::Claimed),
            "working" => Ok(Self::Working),
            "waiting_on_you" => Ok(Self::WaitingOnYou),
            "failed" => Ok(Self::Failed),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for BotDeliveryState {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for BotDeliveryState {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``profile`` here is the TARGET profile on this gateway (also what the desktop route wrapper adds)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BotRelayDeliverParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub from_connection: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub from_handle: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub from_profile: ::std::option::Option<::std::string::String>,
    pub id: ::std::string::String,
    pub message: ::std::string::String,
    pub profile: ::std::string::String,
}
#[doc = "A delivery's receipt from the target profile's authority (``gateway/session_bot.py``), the same\non the canonical door and across this relay bridge. It names its admission, unless ``refused``: a\nterminal ``failed`` receipt for a delivery that was never admitted (refused by the FIFO, or settled\nas not sent), which the relay settles as the sender's answer."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BotRelayDeliverResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub admission_id: ::std::option::Option<::std::string::String>,
    pub delivery_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    pub message: ::std::string::String,
    pub profile_home: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub refused: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reply: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub retry_admission_id: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    pub status: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub target_state: ::std::option::Option<BotRelayDeliverResultTargetState>,
}
#[doc = "`BotRelayDeliverResultTargetState`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum BotRelayDeliverResultTargetState {
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "working")]
    Working,
    #[serde(rename = "waiting_approval")]
    WaitingApproval,
    #[serde(rename = "waiting_clarify")]
    WaitingClarify,
    #[serde(rename = "paused")]
    Paused,
}
impl ::std::fmt::Display for BotRelayDeliverResultTargetState {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Idle => f.write_str("idle"),
            Self::Working => f.write_str("working"),
            Self::WaitingApproval => f.write_str("waiting_approval"),
            Self::WaitingClarify => f.write_str("waiting_clarify"),
            Self::Paused => f.write_str("paused"),
        }
    }
}
impl ::std::str::FromStr for BotRelayDeliverResultTargetState {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "idle" => Ok(Self::Idle),
            "working" => Ok(Self::Working),
            "waiting_approval" => Ok(Self::WaitingApproval),
            "waiting_clarify" => Ok(Self::WaitingClarify),
            "paused" => Ok(Self::Paused),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for BotRelayDeliverResultTargetState {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for BotRelayDeliverResultTargetState {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`BotRelayOutboxDrainParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct BotRelayOutboxDrainParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`BotRelayOutboxDrainResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BotRelayOutboxDrainResult {
    pub envelopes: ::std::vec::Vec<RelayEnvelope>,
}
#[doc = "`BotRelayReplyParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BotRelayReplyParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    pub id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reply: ::std::option::Option<::std::string::String>,
}
#[doc = "`BotRelayRosterSyncParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct BotRelayRosterSyncParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub agents: ::std::option::Option<::std::vec::Vec<RelayAgentRow>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`BotRelayRosterSyncResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BotRelayRosterSyncResult {
    pub count: i64,
}
#[doc = "`BrowserAction`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum BrowserAction {
    #[serde(rename = "status")]
    Status,
    #[serde(rename = "connect")]
    Connect,
    #[serde(rename = "disconnect")]
    Disconnect,
}
impl ::std::fmt::Display for BrowserAction {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Status => f.write_str("status"),
            Self::Connect => f.write_str("connect"),
            Self::Disconnect => f.write_str("disconnect"),
        }
    }
}
impl ::std::str::FromStr for BrowserAction {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "status" => Ok(Self::Status),
            "connect" => Ok(Self::Connect),
            "disconnect" => Ok(Self::Disconnect),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for BrowserAction {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for BrowserAction {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`BrowserManageParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BrowserManageParams {
    #[serde(default = "defaults::browser_manage_params_action")]
    pub action: BrowserAction,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub url: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for BrowserManageParams {
    fn default() -> Self {
        Self {
            action: defaults::browser_manage_params_action(),
            profile: Default::default(),
            session_id: Default::default(),
            url: Default::default(),
        }
    }
}
#[doc = "`BrowserManageResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BrowserManageResult {
    pub connected: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub messages: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub url: ::std::option::Option<::std::string::String>,
}
#[doc = "``methods_browser`` announce(); ``level``: info | warn | error."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct BrowserProgressPayload {
    pub level: ::std::string::String,
    pub message: ::std::string::String,
}
#[doc = "`Bucket`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Bucket {
    #[serde(rename = "50ms_to_100ms")]
    X50msTo100ms,
    #[serde(rename = "100ms_to_250ms")]
    X100msTo250ms,
    #[serde(rename = "250ms_to_1s")]
    X250msTo1s,
    #[serde(rename = "1s_to_5s")]
    X1sTo5s,
    #[serde(rename = "gte_5s")]
    Gte5s,
}
impl ::std::fmt::Display for Bucket {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::X50msTo100ms => f.write_str("50ms_to_100ms"),
            Self::X100msTo250ms => f.write_str("100ms_to_250ms"),
            Self::X250msTo1s => f.write_str("250ms_to_1s"),
            Self::X1sTo5s => f.write_str("1s_to_5s"),
            Self::Gte5s => f.write_str("gte_5s"),
        }
    }
}
impl ::std::str::FromStr for Bucket {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "50ms_to_100ms" => Ok(Self::X50msTo100ms),
            "100ms_to_250ms" => Ok(Self::X100msTo250ms),
            "250ms_to_1s" => Ok(Self::X250msTo1s),
            "1s_to_5s" => Ok(Self::X1sTo5s),
            "gte_5s" => Ok(Self::Gte5s),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Bucket {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Bucket {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`CanonicalApprovalParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalApprovalParams {
    pub choice: ::std::string::String,
    pub execution_generation: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub prompt_id: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "`CanonicalAttachedImageResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalAttachedImageResult {
    pub attached: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub bytes: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub count: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub height: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    pub mime: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub path: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub remainder: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub token_estimate: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub width: ::std::option::Option<i64>,
}
#[doc = "`CanonicalAttachment`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalAttachment {
    pub mime: ::std::string::String,
    pub path: ::std::string::String,
}
#[doc = "`CanonicalBotCancelParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalBotCancelParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub author_id: ::std::option::Option<::std::string::String>,
    pub id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "``gateway/session_bot_cancel.py``: ``cancelled`` (withdrawn before it ran, or its pending\nautomatic retry withdrawn), ``stopping`` (its running turn was told to stop), or ``finished``\n(nothing left to cancel); ``receipt_status`` is the delivery receipt's status after it."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalBotCancelResult {
    pub delivery_id: ::std::string::String,
    pub receipt_status: ::std::string::String,
    pub status: CanonicalBotCancelResultStatus,
}
#[doc = "`CanonicalBotCancelResultStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CanonicalBotCancelResultStatus {
    #[serde(rename = "cancelled")]
    Cancelled,
    #[serde(rename = "stopping")]
    Stopping,
    #[serde(rename = "finished")]
    Finished,
}
impl ::std::fmt::Display for CanonicalBotCancelResultStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Cancelled => f.write_str("cancelled"),
            Self::Stopping => f.write_str("stopping"),
            Self::Finished => f.write_str("finished"),
        }
    }
}
impl ::std::str::FromStr for CanonicalBotCancelResultStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "cancelled" => Ok(Self::Cancelled),
            "stopping" => Ok(Self::Stopping),
            "finished" => Ok(Self::Finished),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CanonicalBotCancelResultStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CanonicalBotCancelResultStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`CanonicalBotDeliverParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalBotDeliverParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub author:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    pub id: ::std::string::String,
    pub message: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub notification_category: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "A client naming itself: ``name`` matches ``[a-z0-9][a-z0-9._-]{0,63}``, ``version`` is 1-64\nprintable ASCII without spaces, ``kind`` is 1-32 characters (``desktop``, ``webapp``, ``tui`` and\n``mobile`` are known; another is kept off the label, not refused). Attribution only: on\n``session.create`` (owners advertising ``session-client-v1``) and in the per-connection hello\n(``client.capabilities`` ``client``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalClientIdentity {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub kind: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub version: ::std::option::Option<::std::string::String>,
}
#[doc = "The client a session's creator declared itself as (``session.create`` ``client``); ``kind`` only\nwhen it named one this owner knows."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalClientLabel {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub kind: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub version: ::std::option::Option<::std::string::String>,
}
#[doc = "`CanonicalConfigGetResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalConfigGetResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub branch: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub config:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub home: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mcp_rev: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mtime: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub options: ::std::option::Option<::std::vec::Vec<CanonicalConfigGetResultOptionsItem>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub prompt: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub providers: ::std::option::Option<::std::vec::Vec<ConfigProviderRef>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scope: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_progress: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::canonical_config_get_result_value")]
    pub value: Value,
}
impl ::std::default::Default for CanonicalConfigGetResult {
    fn default() -> Self {
        Self {
            branch: Default::default(),
            config: Default::default(),
            cwd: Default::default(),
            display: Default::default(),
            home: Default::default(),
            key: Default::default(),
            mcp_rev: Default::default(),
            model: Default::default(),
            mtime: Default::default(),
            options: Default::default(),
            prompt: Default::default(),
            provider: Default::default(),
            providers: Default::default(),
            scope: Default::default(),
            tool_progress: Default::default(),
            value: defaults::canonical_config_get_result_value(),
        }
    }
}
#[doc = "`CanonicalConfigGetResultOptionsItem`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CanonicalConfigGetResultOptionsItem {
    #[serde(rename = "normal")]
    Normal,
    #[serde(rename = "fast")]
    Fast,
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "cold")]
    Cold,
    #[serde(rename = "ultrafast")]
    Ultrafast,
}
impl ::std::fmt::Display for CanonicalConfigGetResultOptionsItem {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Normal => f.write_str("normal"),
            Self::Fast => f.write_str("fast"),
            Self::Auto => f.write_str("auto"),
            Self::Cold => f.write_str("cold"),
            Self::Ultrafast => f.write_str("ultrafast"),
        }
    }
}
impl ::std::str::FromStr for CanonicalConfigGetResultOptionsItem {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "normal" => Ok(Self::Normal),
            "fast" => Ok(Self::Fast),
            "auto" => Ok(Self::Auto),
            "cold" => Ok(Self::Cold),
            "ultrafast" => Ok(Self::Ultrafast),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CanonicalConfigGetResultOptionsItem {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CanonicalConfigGetResultOptionsItem {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Session controls (``busy`` / ``verbose`` / ``yolo`` / ``show_reasoning`` / ``service_tier``, which\nneed ``session_id``) and the TUI's profile preferences (``gateway/session_tui_config.py``;\n``session_id`` optional). ``model`` is recognised only to be refused with\n``use_session_mutation_model``: a model pick is the revision-fenced ``session.mutate`` operation,\nnever a config write."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalConfigSetParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub confirm_expensive_model: ::std::option::Option<bool>,
    pub key: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scope: ::std::option::Option<CanonicalConfigSetParamsScope>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::canonical_config_set_params_value")]
    pub value: ::serde_json::Value,
}
#[doc = "`CanonicalConfigSetParamsScope`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CanonicalConfigSetParamsScope {
    #[serde(rename = "session")]
    Session,
    #[serde(rename = "global")]
    Global,
}
impl ::std::fmt::Display for CanonicalConfigSetParamsScope {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Session => f.write_str("session"),
            Self::Global => f.write_str("global"),
        }
    }
}
impl ::std::str::FromStr for CanonicalConfigSetParamsScope {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "session" => Ok(Self::Session),
            "global" => Ok(Self::Global),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CanonicalConfigSetParamsScope {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CanonicalConfigSetParamsScope {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`CanonicalCorrectionAck`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalCorrectionAck {
    pub authority_epoch: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub delivered: ::std::option::Option<bool>,
    pub execution_generation: i64,
    pub status: CanonicalCorrectionAckStatus,
    pub text: ::std::string::String,
}
#[doc = "`CanonicalCorrectionAckStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CanonicalCorrectionAckStatus {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "redirected")]
    Redirected,
    #[serde(rename = "rejected")]
    Rejected,
}
impl ::std::fmt::Display for CanonicalCorrectionAckStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Queued => f.write_str("queued"),
            Self::Redirected => f.write_str("redirected"),
            Self::Rejected => f.write_str("rejected"),
        }
    }
}
impl ::std::str::FromStr for CanonicalCorrectionAckStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "queued" => Ok(Self::Queued),
            "redirected" => Ok(Self::Redirected),
            "rejected" => Ok(Self::Rejected),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CanonicalCorrectionAckStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CanonicalCorrectionAckStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`CanonicalCorrectionParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalCorrectionParams {
    pub execution_generation: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    pub text: ::std::string::String,
}
#[doc = "``session.steer`` / ``session.redirect``: the correction verdict, or ``{voice_stopped: true}``\nwhen the busy-time text was a bare stop phrase that ended the LOCAL voice chat."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum CanonicalCorrectionResult {
    CorrectionAck(CanonicalCorrectionAck),
    VoiceStopped(CanonicalVoiceStopped),
}
impl ::std::convert::From<CanonicalCorrectionAck> for CanonicalCorrectionResult {
    fn from(value: CanonicalCorrectionAck) -> Self {
        Self::CorrectionAck(value)
    }
}
impl ::std::convert::From<CanonicalVoiceStopped> for CanonicalCorrectionResult {
    fn from(value: CanonicalVoiceStopped) -> Self {
        Self::VoiceStopped(value)
    }
}
#[doc = "`CanonicalCreateParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalCreateParams {
    #[serde(default)]
    pub accept_hooks: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub api_key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub base_url: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub checkpoints: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub client: ::std::option::Option<CanonicalClientIdentity>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub client_env: ::std::option::Option<
        ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    >,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd_explicit: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub editor:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub follow_profile_config: ::std::option::Option<bool>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub ignore_rules: bool,
    #[serde(default)]
    pub ignore_user_config: bool,
    #[serde(default = "defaults::canonical_create_params_max_turns")]
    pub max_turns: MaxTurns,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub pass_session_id: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub project_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub request_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub row_cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub run_budget: ::std::option::Option<f64>,
    #[serde(default)]
    pub safe_mode: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub service_tier: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skills: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(default = "defaults::canonical_create_params_source")]
    pub source: Source,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub toolsets: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(default)]
    pub verbose: bool,
    #[serde(default)]
    pub yolo: bool,
}
impl ::std::default::Default for CanonicalCreateParams {
    fn default() -> Self {
        Self {
            accept_hooks: Default::default(),
            api_key: Default::default(),
            base_url: Default::default(),
            checkpoints: Default::default(),
            client: Default::default(),
            client_env: Default::default(),
            cwd: Default::default(),
            cwd_explicit: Default::default(),
            editor: Default::default(),
            follow_profile_config: Default::default(),
            hidden: Default::default(),
            ignore_rules: Default::default(),
            ignore_user_config: Default::default(),
            max_turns: defaults::canonical_create_params_max_turns(),
            model: Default::default(),
            pass_session_id: Default::default(),
            profile: Default::default(),
            project_id: Default::default(),
            provider: Default::default(),
            reasoning: Default::default(),
            request_id: Default::default(),
            row_cwd: Default::default(),
            run_budget: Default::default(),
            safe_mode: Default::default(),
            service_tier: Default::default(),
            skills: Default::default(),
            source: defaults::canonical_create_params_source(),
            title: Default::default(),
            toolsets: Default::default(),
            verbose: Default::default(),
            yolo: Default::default(),
        }
    }
}
#[doc = "`CanonicalEventsParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalEventsParams {
    #[serde(default)]
    pub last_seen: i64,
    #[serde(default)]
    pub last_sequence: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub replay_epoch: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`CanonicalEventsResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalEventsResult {
    pub count: i64,
    pub epoch: ::std::string::String,
    pub events: ::std::vec::Vec<CanonicalReplayEvent>,
    pub last_sequence: i64,
    pub latest_seq: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub open_requests: ::std::option::Option<::std::vec::Vec<OpenRequestEntry>>,
    pub replay_epoch: ::std::string::String,
    pub snapshot_required: bool,
    pub truncated: bool,
}
#[doc = "`CanonicalGroupsPeerInviteParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalGroupsPeerInviteParams {
    pub authority_epoch: i64,
    pub authority_gateway_id: ::std::string::String,
    pub home_install_id: ::std::string::String,
    pub member_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status_ttl_seconds: ::std::option::Option<f64>,
    #[serde(default = "defaults::canonical_groups_peer_invite_params_ttl_seconds")]
    pub ttl_seconds: f64,
}
#[doc = "`CanonicalGroupsPeerRegisterParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalGroupsPeerRegisterParams {
    pub catalog: ::serde_json::Map<::std::string::String, ::serde_json::Value>,
    pub grant: ::std::string::String,
    pub member_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
    pub target_profile: ::std::string::String,
    pub target_url: ::std::string::String,
}
#[doc = "`CanonicalGroupsPeerRevokeParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalGroupsPeerRevokeParams {
    pub grant: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`CanonicalInterruptParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalInterruptParams {
    pub execution_generation: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub hold_queue: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`CanonicalListParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalListParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cursor: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub include_hidden: bool,
    #[serde(default = "defaults::default_u64::<i64, 200>")]
    pub limit: i64,
    #[serde(default)]
    pub picker: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub query: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::canonical_list_params_scope")]
    pub scope: Scope,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub workspace: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for CanonicalListParams {
    fn default() -> Self {
        Self {
            cursor: Default::default(),
            include_hidden: Default::default(),
            limit: defaults::default_u64::<i64, 200>(),
            picker: Default::default(),
            profile: Default::default(),
            query: Default::default(),
            scope: defaults::canonical_list_params_scope(),
            title: Default::default(),
            workspace: Default::default(),
        }
    }
}
#[doc = "`CanonicalListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalListResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub next_cursor: ::std::option::Option<::std::string::String>,
    pub scope: Scope,
    pub sessions: ::std::vec::Vec<CanonicalSessionListRow>,
}
#[doc = "`CanonicalModelOverride`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalModelOverride {
    pub model: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning: ::std::option::Option<::std::string::String>,
}
#[doc = "`CanonicalPendingAdmission`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalPendingAdmission {
    pub admission_id: ::std::string::String,
    pub authority_epoch: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub automation: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub client: ::std::option::Option<CanonicalClientLabel>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub controls: ::std::option::Option<::std::vec::Vec<CanonicalPendingAdmissionControlsItem>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_kind: ::std::option::Option<::std::string::String>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub execution_generation: ::std::option::Option<i64>,
    pub input_id: ::std::string::String,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub outcome: ::std::option::Option<::std::string::String>,
    #[serde(rename = "ref")]
    pub ref_: CanonicalSessionRef,
    pub sequence: i64,
    pub status: Status,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub steering: ::std::option::Option<bool>,
    pub text: ::std::string::String,
}
#[doc = "`CanonicalPendingAdmissionControlsItem`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CanonicalPendingAdmissionControlsItem {
    #[serde(rename = "steer")]
    Steer,
    #[serde(rename = "replace")]
    Replace,
}
impl ::std::fmt::Display for CanonicalPendingAdmissionControlsItem {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Steer => f.write_str("steer"),
            Self::Replace => f.write_str("replace"),
        }
    }
}
impl ::std::str::FromStr for CanonicalPendingAdmissionControlsItem {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "steer" => Ok(Self::Steer),
            "replace" => Ok(Self::Replace),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CanonicalPendingAdmissionControlsItem {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CanonicalPendingAdmissionControlsItem {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`CanonicalPendingPrompt`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalPendingPrompt {
    pub choices: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub command: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub description: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub edit: ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    pub execution_generation: i64,
    pub kind: CanonicalPendingPromptKind,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub multi_select: ::std::option::Option<bool>,
    pub prompt_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub question: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub timeout_s: ::std::option::Option<i64>,
}
#[doc = "`CanonicalPendingPromptKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CanonicalPendingPromptKind {
    #[serde(rename = "approval")]
    Approval,
    #[serde(rename = "clarify")]
    Clarify,
}
impl ::std::fmt::Display for CanonicalPendingPromptKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Approval => f.write_str("approval"),
            Self::Clarify => f.write_str("clarify"),
        }
    }
}
impl ::std::str::FromStr for CanonicalPendingPromptKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "approval" => Ok(Self::Approval),
            "clarify" => Ok(Self::Clarify),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CanonicalPendingPromptKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CanonicalPendingPromptKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`CanonicalProfileRow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalProfileRow {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub canonical_session: ::std::option::Option<ProfileCanonicalSession>,
    #[serde(default)]
    pub description: ::std::string::String,
    #[serde(default)]
    pub display_name: ::std::string::String,
    #[serde(default)]
    pub has_avatar: bool,
    #[serde(default)]
    pub is_default: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_session: ::std::option::Option<ProfileCanonicalSession>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    pub path: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub previous_names: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub skill_count: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ui_meta:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub ui_meta_revisions: ::std::collections::HashMap<::std::string::String, i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub worker_session: ::std::option::Option<ProfileWorkerSession>,
}
#[doc = "`CanonicalProfilesParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalProfilesParams {
    #[serde(default = "defaults::default_bool::<true>")]
    pub include_sessions: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for CanonicalProfilesParams {
    fn default() -> Self {
        Self {
            include_sessions: defaults::default_bool::<true>(),
            profile: Default::default(),
        }
    }
}
#[doc = "`CanonicalProfilesResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalProfilesResult {
    #[serde(default = "defaults::default_bool::<true>")]
    pub bot_mode_protocol: bool,
    #[serde(default)]
    pub install_id: ::std::string::String,
    pub profiles: ::std::vec::Vec<CanonicalProfileRow>,
}
#[doc = "The edited prompt: admitted as a NEW admission (``submission_id``) at the FIFO tail."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalReplaceQueuedParams {
    pub admission_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub attachments: ::std::option::Option<::std::vec::Vec<CanonicalAttachment>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_kind: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    pub submission_id: ::std::string::String,
    pub text: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title_preview: ::std::option::Option<::std::string::String>,
}
#[doc = "`CanonicalReplayEvent`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalReplayEvent {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub admission_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub authority_epoch: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub execution_generation: ::std::option::Option<i64>,
    pub payload: ::serde_json::Map<::std::string::String, ::serde_json::Value>,
    pub replay_epoch: ::std::string::String,
    pub seq: i64,
    pub session_id: ::std::string::String,
    #[serde(rename = "type")]
    pub type_: ::std::string::String,
}
#[doc = "`CanonicalResumeParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct CanonicalResumeParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub api_key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cols: ::std::option::Option<i64>,
    #[serde(default)]
    pub defer_history: bool,
    #[serde(default)]
    pub display_projection: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub editor:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub latest: ::std::option::Option<CanonicalResumeParamsLatest>,
    #[serde(default)]
    pub omit_messages: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub workspace: ::std::option::Option<::std::string::String>,
}
#[doc = "`CanonicalResumeParamsLatest`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CanonicalResumeParamsLatest {
    #[serde(rename = "cli")]
    Cli,
    #[serde(rename = "tui")]
    Tui,
}
impl ::std::fmt::Display for CanonicalResumeParamsLatest {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Cli => f.write_str("cli"),
            Self::Tui => f.write_str("tui"),
        }
    }
}
impl ::std::str::FromStr for CanonicalResumeParamsLatest {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "cli" => Ok(Self::Cli),
            "tui" => Ok(Self::Tui),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CanonicalResumeParamsLatest {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CanonicalResumeParamsLatest {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`CanonicalRoomApproveParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalRoomApproveParams {
    pub choice: Choice,
    pub execution_generation: i64,
    pub member_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub request_id: ::std::string::String,
    pub room_id: ::std::string::String,
    pub task_id: ::std::string::String,
}
#[doc = "`CanonicalRoomAttemptParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalRoomAttemptParams {
    pub execution_generation: i64,
    pub member_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
    pub task_id: ::std::string::String,
}
#[doc = "`CanonicalRoomCreateParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalRoomCreateParams {
    pub members: ::std::vec::Vec<RoomMemberInput>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
}
#[doc = "`CanonicalSessionHandle`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalSessionHandle {
    pub authority_epoch: i64,
    pub execution_generation: i64,
    pub execution_state: ExecutionState,
    pub instance_id: ::std::string::String,
    #[serde(rename = "ref")]
    pub ref_: CanonicalSessionRef,
    pub revision: i64,
}
#[doc = "``gateway/session_local_inventory.py::snapshot_info``: ``local_session_info`` + the inventory."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalSessionInfo {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub api_mode: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub archived: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub branch: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub client: ::std::option::Option<CanonicalClientLabel>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub config_warning: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_length: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub credential_hint: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    pub desktop_protocol: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub edit_approval_policy: ::std::option::Option<CanonicalSessionInfoEditApprovalPolicy>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub enabled_toolsets: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub fast: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_active_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub launch_request:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    pub lazy: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mcp_servers: ::std::option::Option<::std::vec::Vec<McpServerStatus>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    pub profile_id: ::std::string::String,
    pub profile_name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub project: ::std::option::Option<ProjectRef>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning_effort: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning_effort_wire: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub release_date: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub service_tier: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skills: ::std::option::Option<
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    >,
    pub source: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub system_prompt: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_availability:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_availability_warnings: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_count: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tools: ::std::option::Option<
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    >,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub unknown_toolsets: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub update_behind: ::std::option::Option<::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub update_command: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage: ::std::option::Option<Usage>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub version: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub yolo: ::std::option::Option<bool>,
}
#[doc = "`CanonicalSessionInfoEditApprovalPolicy`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CanonicalSessionInfoEditApprovalPolicy {
    #[serde(rename = "ask")]
    Ask,
    #[serde(rename = "workspace_session")]
    WorkspaceSession,
    #[serde(rename = "session")]
    Session,
}
impl ::std::fmt::Display for CanonicalSessionInfoEditApprovalPolicy {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Ask => f.write_str("ask"),
            Self::WorkspaceSession => f.write_str("workspace_session"),
            Self::Session => f.write_str("session"),
        }
    }
}
impl ::std::str::FromStr for CanonicalSessionInfoEditApprovalPolicy {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "ask" => Ok(Self::Ask),
            "workspace_session" => Ok(Self::WorkspaceSession),
            "session" => Ok(Self::Session),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CanonicalSessionInfoEditApprovalPolicy {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CanonicalSessionInfoEditApprovalPolicy {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`CanonicalSessionInfoParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalSessionInfoParams {
    pub session_id: ::std::string::String,
}
#[doc = "`CanonicalSessionListRow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalSessionListRow {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub git_branch: ::std::option::Option<::std::string::String>,
    pub id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_active_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_reply: ::std::option::Option<::std::string::String>,
    pub message_count: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pinned: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub preview: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resolved_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub root_title: ::std::option::Option<::std::string::String>,
    pub running: bool,
    pub session_id: ::std::string::String,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub source: ::std::option::Option<::std::string::String>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub started_at: ::std::option::Option<f64>,
    pub title: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub workspace: ::std::option::Option<::std::string::String>,
}
#[doc = "`CanonicalSessionParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalSessionParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`CanonicalSessionRef`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalSessionRef {
    pub profile_id: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "`CanonicalShellExecParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalShellExecParams {
    pub command: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`CanonicalSnapshot`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalSnapshot {
    pub authority_epoch: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_messages: ::std::option::Option<::std::vec::Vec<TranscriptMessage>>,
    pub execution_generation: i64,
    pub info: CanonicalSnapshotInfo,
    pub last_sequence: i64,
    pub message_count: i64,
    pub messages: ::std::vec::Vec<TranscriptMessage>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub messages_omitted: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub open_requests: ::std::option::Option<::std::vec::Vec<OpenRequestEntry>>,
    pub pending: ::std::vec::Vec<CanonicalPendingAdmission>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pending_connection: ::std::option::Option<ConnectionRequestPayload>,
    pub prompts: ::std::vec::Vec<CanonicalPendingPrompt>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub queue_held: ::std::option::Option<bool>,
    pub replay_epoch: ::std::string::String,
    pub revision: i64,
    pub running: bool,
    pub session_id: ::std::string::String,
    pub stored_session_id: ::std::string::String,
    pub subscription_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub todo_state: ::std::option::Option<TodoState>,
}
#[doc = "`CanonicalSnapshotInfo`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalSnapshotInfo {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub api_mode: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub archived: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub branch: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub client: ::std::option::Option<CanonicalClientLabel>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub config_warning: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_length: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub credential_hint: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    pub desktop_protocol: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub edit_approval_policy: ::std::option::Option<CanonicalSnapshotInfoEditApprovalPolicy>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub enabled_toolsets: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub fast: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_active_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub launch_request:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub lazy: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mcp_servers: ::std::option::Option<::std::vec::Vec<McpServerStatus>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub project: ::std::option::Option<ProjectRef>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning_effort: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning_effort_wire: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub release_date: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub service_tier: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skills: ::std::option::Option<
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    >,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub system_prompt: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_availability:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_availability_warnings: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_count: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tools: ::std::option::Option<
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    >,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub unknown_toolsets: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub update_behind: ::std::option::Option<::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub update_command: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage: ::std::option::Option<Usage>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub version: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub yolo: ::std::option::Option<bool>,
}
#[doc = "`CanonicalSnapshotInfoEditApprovalPolicy`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CanonicalSnapshotInfoEditApprovalPolicy {
    #[serde(rename = "ask")]
    Ask,
    #[serde(rename = "workspace_session")]
    WorkspaceSession,
    #[serde(rename = "session")]
    Session,
}
impl ::std::fmt::Display for CanonicalSnapshotInfoEditApprovalPolicy {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Ask => f.write_str("ask"),
            Self::WorkspaceSession => f.write_str("workspace_session"),
            Self::Session => f.write_str("session"),
        }
    }
}
impl ::std::str::FromStr for CanonicalSnapshotInfoEditApprovalPolicy {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "ask" => Ok(Self::Ask),
            "workspace_session" => Ok(Self::WorkspaceSession),
            "session" => Ok(Self::Session),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CanonicalSnapshotInfoEditApprovalPolicy {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CanonicalSnapshotInfoEditApprovalPolicy {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`CanonicalSteerQueuedParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalSteerQueuedParams {
    pub admission_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`CanonicalSubmitParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalSubmitParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub api_text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub attachments: ::std::option::Option<::std::vec::Vec<CanonicalAttachment>>,
    #[serde(default)]
    pub clarify_batch: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_kind: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub finite: bool,
    #[serde(default, skip_serializing_if = "::std::ops::Not::not")]
    pub hermes_launched: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub input_id: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub interrupted: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model_override: ::std::option::Option<CanonicalModelOverride>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub queued: bool,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub submission_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub surface: ::std::option::Option<::std::string::String>,
    pub text: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title_preview: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub turn_author: ::std::option::Option<CanonicalTurnAuthor>,
    #[serde(default)]
    pub unattended: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub voice_context: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub voice_turn: bool,
}
#[doc = "``prompt.submit``: the admission receipt, or ``{voice_stopped: true}``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum CanonicalSubmitResult {
    AdmissionStatus(AdmissionStatus),
    CanonicalVoiceStopped(CanonicalVoiceStopped),
}
impl ::std::convert::From<AdmissionStatus> for CanonicalSubmitResult {
    fn from(value: AdmissionStatus) -> Self {
        Self::AdmissionStatus(value)
    }
}
impl ::std::convert::From<CanonicalVoiceStopped> for CanonicalSubmitResult {
    fn from(value: CanonicalVoiceStopped) -> Self {
        Self::CanonicalVoiceStopped(value)
    }
}
#[doc = "`CanonicalTurnAuthor`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct CanonicalTurnAuthor {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub id: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub is_bot: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub origin: ::std::option::Option<::std::string::String>,
}
#[doc = "A bare stop phrase typed while the session's voice chat is on: the chat ended, nothing was\nadmitted (TUI-26)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CanonicalVoiceStopped {
    pub voice_stopped: bool,
}
#[doc = "`CapabilityEntry`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CapabilityEntry {
    #[serde(default = "defaults::default_bool::<true>")]
    pub enabled: bool,
    pub name: ::std::string::String,
}
#[doc = "`Card`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct Card {
    #[serde(flatten, skip_serializing_if = "::std::option::Option::is_none")]
    pub subtype_0: ::std::option::Option<SetupNameCard>,
    #[serde(flatten, skip_serializing_if = "::std::option::Option::is_none")]
    pub subtype_1: ::std::option::Option<SetupThemeCard>,
    #[serde(flatten, skip_serializing_if = "::std::option::Option::is_none")]
    pub subtype_2: ::std::option::Option<SetupOptionsCard>,
    #[serde(flatten, skip_serializing_if = "::std::option::Option::is_none")]
    pub subtype_3: ::std::option::Option<SetupConnectorsCard>,
    #[serde(flatten, skip_serializing_if = "::std::option::Option::is_none")]
    pub subtype_4: ::std::option::Option<SetupPluginsCard>,
}
#[doc = "The desktop app a catalog plugin drives, from its ``hermes_platform`` declaration."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CatalogAppState {
    #[serde(rename = "present")]
    Present,
    #[serde(rename = "missing_app")]
    MissingApp,
    #[serde(rename = "app_not_running")]
    AppNotRunning,
    #[serde(rename = "unknown")]
    Unknown,
}
impl ::std::fmt::Display for CatalogAppState {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Present => f.write_str("present"),
            Self::MissingApp => f.write_str("missing_app"),
            Self::AppNotRunning => f.write_str("app_not_running"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}
impl ::std::str::FromStr for CatalogAppState {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "present" => Ok(Self::Present),
            "missing_app" => Ok(Self::MissingApp),
            "app_not_running" => Ok(Self::AppNotRunning),
            "unknown" => Ok(Self::Unknown),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CatalogAppState {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CatalogAppState {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "The non-secret Advanced choices the user approved on a catalog row; a Try again after the\noperation settled repeats them."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CatalogApproved {
    pub enable: bool,
    pub force: bool,
    #[serde(rename = "ref", skip_serializing_if = "::std::option::Option::is_none")]
    pub ref_: ::std::option::Option<::std::string::String>,
}
#[doc = "A named catalog plugin this OS runs. ``state`` is the pinned ``plugin.json`` app declaration judged\non this host; ``sentence`` names what is missing (empty when present or unknown); ``disclosure`` is the\ncatalog description's ``Disclosure:`` sentence (empty when it has none)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CatalogPluginPresence {
    pub disclosure: ::std::string::String,
    pub name: ::std::string::String,
    pub sentence: ::std::string::String,
    pub state: CatalogAppState,
    pub title: ::std::string::String,
}
#[doc = "The catalog's security scan of the pinned commit; read-only on the card."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CatalogScan {
    pub status: CatalogScanStatus,
    pub summary: ::std::string::String,
}
#[doc = "`CatalogScanStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CatalogScanStatus {
    #[serde(rename = "passed")]
    Passed,
    #[serde(rename = "warnings")]
    Warnings,
    #[serde(rename = "failed")]
    Failed,
}
impl ::std::fmt::Display for CatalogScanStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Passed => f.write_str("passed"),
            Self::Warnings => f.write_str("warnings"),
            Self::Failed => f.write_str("failed"),
        }
    }
}
impl ::std::str::FromStr for CatalogScanStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "passed" => Ok(Self::Passed),
            "warnings" => Ok(Self::Warnings),
            "failed" => Ok(Self::Failed),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CatalogScanStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CatalogScanStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "An MCP server an installed plugin brought that did not connect, with the raw reason."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CatalogServerError {
    pub error: ::std::string::String,
    pub name: ::std::string::String,
}
#[doc = "`CatalogTier`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CatalogTier {
    #[serde(rename = "official")]
    Official,
    #[serde(rename = "verified")]
    Verified,
    #[serde(rename = "community")]
    Community,
}
impl ::std::fmt::Display for CatalogTier {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Official => f.write_str("official"),
            Self::Verified => f.write_str("verified"),
            Self::Community => f.write_str("community"),
        }
    }
}
impl ::std::str::FromStr for CatalogTier {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "official" => Ok(Self::Official),
            "verified" => Ok(Self::Verified),
            "community" => Ok(Self::Community),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CatalogTier {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CatalogTier {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`Change`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Change {
    ToolsChange(ToolsChange),
    ConnectorChange(ConnectorChange),
}
impl ::std::convert::From<ToolsChange> for Change {
    fn from(value: ToolsChange) -> Self {
        Self::ToolsChange(value)
    }
}
impl ::std::convert::From<ConnectorChange> for Change {
    fn from(value: ConnectorChange) -> Self {
        Self::ConnectorChange(value)
    }
}
#[doc = "``change_watcher._CHANGE_WATCHES`` payload fn — ``{}`` for every watch except pet/groups/sessions/projects."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct ChangeSignalPayload(pub ::serde_json::Map<::std::string::String, ::serde_json::Value>);
impl ::std::ops::Deref for ChangeSignalPayload {
    type Target = ::serde_json::Map<::std::string::String, ::serde_json::Value>;
    fn deref(&self) -> &::serde_json::Map<::std::string::String, ::serde_json::Value> {
        &self.0
    }
}
impl ::std::convert::From<ChangeSignalPayload>
    for ::serde_json::Map<::std::string::String, ::serde_json::Value>
{
    fn from(value: ChangeSignalPayload) -> Self {
        value.0
    }
}
impl ::std::convert::From<::serde_json::Map<::std::string::String, ::serde_json::Value>>
    for ChangeSignalPayload
{
    fn from(value: ::serde_json::Map<::std::string::String, ::serde_json::Value>) -> Self {
        Self(value)
    }
}
#[doc = "`Choice`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Choice {
    #[serde(rename = "once")]
    Once,
    #[serde(rename = "deny")]
    Deny,
}
impl ::std::fmt::Display for Choice {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Once => f.write_str("once"),
            Self::Deny => f.write_str("deny"),
        }
    }
}
impl ::std::str::FromStr for Choice {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "once" => Ok(Self::Once),
            "deny" => Ok(Self::Deny),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Choice {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Choice {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ClarifyLockParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ClarifyLockParams {
    #[serde(default = "defaults::clarify_lock_params_answer")]
    pub answer: ::serde_json::Value,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub question_id: ::std::string::String,
    pub request_id: ::std::string::String,
}
#[doc = "``remaining`` lists the qids still unanswered; the lock that empties it resolves the request.\n``expired``: the wait already ended (timeout / cancel) — not an error."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ClarifyLockResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub remaining: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    pub status: ClarifyLockStatus,
}
#[doc = "`ClarifyLockStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ClarifyLockStatus {
    #[serde(rename = "ok")]
    Ok,
    #[serde(rename = "expired")]
    Expired,
}
impl ::std::fmt::Display for ClarifyLockStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Ok => f.write_str("ok"),
            Self::Expired => f.write_str("expired"),
        }
    }
}
impl ::std::str::FromStr for ClarifyLockStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "ok" => Ok(Self::Ok),
            "expired" => Ok(Self::Expired),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ClarifyLockStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ClarifyLockStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ClarifyQuestion`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ClarifyQuestion {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub choices: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(default)]
    pub multi_select: bool,
    pub qid: ::std::string::String,
    pub question: ::std::string::String,
}
#[doc = "``answers`` rides only on a reconnect replay (locks the server already accepted; null = skipped)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ClarifyRequestParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub answers: ::std::option::Option<
        ::std::collections::HashMap<
            ::std::string::String,
            ::std::option::Option<::std::string::String>,
        >,
    >,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub owner: ::std::option::Option<::std::string::String>,
    pub questions: ::std::vec::Vec<ClarifyQuestion>,
    pub session_id: ::std::string::String,
}
#[doc = "`ClarifyRespondParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ClarifyRespondParams {
    pub answer: ::std::string::String,
    pub execution_generation: i64,
    pub prompt_id: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "``{answers}`` for the whole set (early locks go through the ``clarify.lock`` RPC); a response\nwithout ``answers`` is cancel-all. ``outcome`` (optional): how the viewer's own panel ended, as\nmain's classic CLI reports it (``timed_out`` keeps the answers locked before its deadline)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ClarifyResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub answers: ::std::option::Option<
        ::std::collections::HashMap<
            ::std::string::String,
            ::std::option::Option<::std::string::String>,
        >,
    >,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub outcome: ::std::option::Option<ClarifyResultOutcome>,
}
#[doc = "`ClarifyResultOutcome`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ClarifyResultOutcome {
    #[serde(rename = "submitted")]
    Submitted,
    #[serde(rename = "timed_out")]
    TimedOut,
    #[serde(rename = "cancelled")]
    Cancelled,
}
impl ::std::fmt::Display for ClarifyResultOutcome {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Submitted => f.write_str("submitted"),
            Self::TimedOut => f.write_str("timed_out"),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}
impl ::std::str::FromStr for ClarifyResultOutcome {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "submitted" => Ok(Self::Submitted),
            "timed_out" => Ok(Self::TimedOut),
            "cancelled" => Ok(Self::Cancelled),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ClarifyResultOutcome {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ClarifyResultOutcome {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`Clear`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Clear {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for Clear {
    fn default() -> Self {
        Clear::Null
    }
}
impl ::std::convert::From<bool> for Clear {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "`CliExecParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CliExecParams {
    pub argv: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub timeout: ::std::option::Option<i64>,
}
#[doc = "`CliExecResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CliExecResult {
    pub blocked: bool,
    pub code: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub hint: ::std::option::Option<::std::string::String>,
    pub output: ::std::string::String,
}
#[doc = "`ClientActivityParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ClientActivityParams {
    #[serde(default)]
    pub away: bool,
    pub basis: Basis,
    #[serde(default = "defaults::default_bool::<true>")]
    pub can_alert: bool,
    pub idle_seconds: f64,
    pub sessions: ::std::vec::Vec<SessionsItem>,
}
#[doc = "`ClientCapabilitiesParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ClientCapabilitiesParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub client: ::std::option::Option<CanonicalClientIdentity>,
    #[serde(default)]
    pub desktop_local: bool,
    #[serde(
        default = "defaults::client_capabilities_params_device",
        skip_serializing_if = "crate::overrides::is_device_null"
    )]
    pub device: Device,
    #[serde(default)]
    pub server_requests: bool,
}
impl ::std::default::Default for ClientCapabilitiesParams {
    fn default() -> Self {
        Self {
            client: Default::default(),
            desktop_local: Default::default(),
            device: defaults::client_capabilities_params_device(),
            server_requests: Default::default(),
        }
    }
}
#[doc = "`ClientCapabilitiesResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ClientCapabilitiesResult {
    #[serde(default)]
    pub canonical_clarify_batch: bool,
    #[serde(default)]
    pub client_activity: bool,
    #[serde(default)]
    pub declines_not_shown: bool,
    #[serde(default)]
    pub device_bridge: bool,
    #[serde(default)]
    pub project_sessions_paging: bool,
    pub server_requests: ::std::vec::Vec<::std::string::String>,
}
#[doc = "What the reconnecting client holds, sent as its FIRST frame once ``gateway.ready`` (or\n``gateway.capabilities``) advertised ``resumed_handshake``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ClientHelloParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub capabilities: ::std::option::Option<ClientCapabilitiesParams>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub replay_epoch: ::std::option::Option<::std::string::String>,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub session_epochs: ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub session_profiles: ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub watermarks: ::std::collections::HashMap<::std::string::String, i64>,
}
#[doc = "`ClipboardPasteParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ClipboardPasteParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`CloneAll`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum CloneAll {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for CloneAll {
    fn default() -> Self {
        CloneAll::Null
    }
}
impl ::std::convert::From<bool> for CloneAll {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "`CloneChannels`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum CloneChannels {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for CloneChannels {
    fn default() -> Self {
        CloneChannels::Null
    }
}
impl ::std::convert::From<bool> for CloneChannels {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "`CloneConfig`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum CloneConfig {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for CloneConfig {
    fn default() -> Self {
        CloneConfig::Null
    }
}
impl ::std::convert::From<bool> for CloneConfig {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "`CommandCatalogMeta`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct CommandCatalogMeta {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub argument_mode: ::std::option::Option<ArgumentMode>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub desktop: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub desktop_subcommands: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub slash_exec: ::std::option::Option<bool>,
}
#[doc = "`CommandCategory`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CommandCategory {
    pub name: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub pairs: ::std::vec::Vec<::std::vec::Vec<::std::string::String>>,
}
#[doc = "`CommandDispatchParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CommandDispatchParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub arg: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "One structured directive: ``exec``/``plugin`` carry ``output``; ``alias`` a ``target``;\n``send``/``prefill``/``skill`` a ``message`` (UIs render ``display``, never ``message``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CommandDispatchResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub notice: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub output: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub target: ::std::option::Option<::std::string::String>,
    #[serde(rename = "type")]
    pub type_: DispatchType,
}
#[doc = "`CommandObserveParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CommandObserveParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub arg: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`CommandObserveResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CommandObserveResult {
    pub queued: bool,
}
#[doc = "`CommandResolveParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct CommandResolveParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`CommandResolveResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CommandResolveResult {
    pub canonical: ::std::string::String,
    pub category: ::std::string::String,
    pub description: ::std::string::String,
}
#[doc = "`CommandsCatalogParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct CommandsCatalogParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`CommandsCatalogResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct CommandsCatalogResult {
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub canon: ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub categories: ::std::vec::Vec<CommandCategory>,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub commands: ::std::collections::HashMap<::std::string::String, CommandCatalogMeta>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub pairs: ::std::vec::Vec<::std::vec::Vec<::std::string::String>>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub plugin_busy_commands: ::std::vec::Vec<::std::string::String>,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub plugin_commands: ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    #[serde(default)]
    pub plugin_discovery_error: ::std::string::String,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub retired: ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    #[serde(default)]
    pub skill_count: i64,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub skills: ::std::collections::HashMap<::std::string::String, SkillCatalogEntry>,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub sub:
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    #[serde(default)]
    pub warning: ::std::string::String,
}
#[doc = "``word`` is the token under the cursor (``@`` prefix = context reference); ``cwd`` /\n``session_id`` pick the directory the listing resolves against."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct CompletePathParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub word: ::std::option::Option<::std::string::String>,
}
#[doc = "``session_id`` binds skill completions to that session's profile and workspace (project skills);\n``profile`` scopes a session-less request (a new-chat draft)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct CompleteSlashParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
}
#[doc = "``replace_from`` is the column the accepted item replaces from."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct CompleteSlashResult {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub items: ::std::vec::Vec<CompletionItem>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub replace_from: ::std::option::Option<i64>,
}
#[doc = "One popover row; ``kind`` rides only on slash completions (command vs skill)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CompletionItem {
    #[serde(default)]
    pub display: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub kind: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub meta: ::std::string::String,
    pub text: ::std::string::String,
}
#[doc = "`CompletionItemsResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct CompletionItemsResult {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub items: ::std::vec::Vec<CompletionItem>,
}
#[doc = "``agent.manual_compression_feedback.summarize_manual_compression``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct CompressionSummary {
    #[serde(default)]
    pub aborted: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub fallback_used: ::std::option::Option<bool>,
    #[serde(default)]
    pub headline: ::std::string::String,
    #[serde(default)]
    pub noop: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub note: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub refused_would_grow: ::std::option::Option<bool>,
    #[serde(default)]
    pub token_line: ::std::string::String,
}
#[doc = "``key`` selects one getter from ``_CONFIG_GETTERS``; ``cwd`` feeds the ``project`` getter,\n``session_id`` lets ``reasoning`` / ``fast`` answer with the session's live pin."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConfigGetParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    pub key: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "Union of every getter's payload: ``value`` for the simple words, ``config`` for ``full``,\n``mtime`` / ``mcp_rev`` for the poller, ``model`` / ``provider`` / ``providers`` for ``provider``,\n``home`` / ``display`` for ``profile``, ``cwd`` / ``branch`` for ``project``, ``prompt``.\n``value`` is a bool only for ``daybreak`` (the on/off switch Desktop reads as ``value === true``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConfigGetResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub branch: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub config:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub home: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mcp_rev: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mtime: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub prompt: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub providers: ::std::option::Option<::std::vec::Vec<ConfigProviderRef>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_progress: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::config_get_result_value")]
    pub value: Value,
}
impl ::std::default::Default for ConfigGetResult {
    fn default() -> Self {
        Self {
            branch: Default::default(),
            config: Default::default(),
            cwd: Default::default(),
            display: Default::default(),
            home: Default::default(),
            mcp_rev: Default::default(),
            model: Default::default(),
            mtime: Default::default(),
            prompt: Default::default(),
            provider: Default::default(),
            providers: Default::default(),
            tool_progress: Default::default(),
            value: defaults::config_get_result_value(),
        }
    }
}
#[doc = "``hermes_cli/models.py::list_available_providers`` row."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConfigProviderRef {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub aliases: ::std::vec::Vec<::std::string::String>,
    #[serde(default)]
    pub authenticated: bool,
    pub id: ::std::string::String,
    pub label: ::std::string::String,
}
#[doc = "`ConfigSection`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConfigSection {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub rows: ::std::vec::Vec<::std::vec::Vec<::std::string::String>>,
    pub title: ::std::string::String,
}
#[doc = "``key`` picks the setter (``_CONFIG_SETTERS``, ``details_mode.<section>``, display toggles);\n``value`` is the raw word/string the setter normalises (falsy non-strings are reported back in\nthe error). ``scope`` applies to ``yolo`` / ``reasoning``; ``confirm_expensive_model`` to ``model``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConfigSetParams {
    #[serde(default)]
    pub confirm_expensive_model: bool,
    pub key: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scope: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::config_set_params_value")]
    pub value: ::serde_json::Value,
}
#[doc = "``{key, value}`` plus the setter's extras: model switches add ``warning`` /\n``confirm_required`` / ``confirm_message`` / ``scope`` / ``deferred``; ``focus`` adds\n``tool_progress``; ``cwd`` adds ``cwd`` / ``branch``; ``personality`` adds ``history_reset`` /\n``info``; ``yolo`` reports its ``scope``. ``value`` is a bool only for the display toggles."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConfigSetResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub branch: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub confirm_message: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub confirm_required: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub deferred: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub history_reset: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub info: ::std::option::Option<SessionLiveInfo>,
    pub key: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scope: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_progress: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::config_set_result_value")]
    pub value: Value,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub warning: ::std::option::Option<::std::string::String>,
}
#[doc = "`ConfigShowParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ConfigShowParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`ConfigShowResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ConfigShowResult {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub sections: ::std::vec::Vec<ConfigSection>,
}
#[doc = "`ConfirmExpensiveModel`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum ConfirmExpensiveModel {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for ConfirmExpensiveModel {
    fn default() -> Self {
        ConfirmExpensiveModel::Null
    }
}
impl ::std::convert::From<bool> for ConfirmExpensiveModel {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "``tools/connectors/contract.py::Actor``."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectionActor {
    #[serde(rename = "user")]
    User,
    #[serde(rename = "backend_watcher")]
    BackendWatcher,
    #[serde(rename = "clock")]
    Clock,
}
impl ::std::fmt::Display for ConnectionActor {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::User => f.write_str("user"),
            Self::BackendWatcher => f.write_str("backend_watcher"),
            Self::Clock => f.write_str("clock"),
        }
    }
}
impl ::std::str::FromStr for ConnectionActor {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "user" => Ok(Self::User),
            "backend_watcher" => Ok(Self::BackendWatcher),
            "clock" => Ok(Self::Clock),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectionActor {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectionActor {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "The card's answer: per-target outcomes and an optional Continue\n(``settled_by: \"continue\"``). Settlement is derived from target states afterwards."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ConnectionAnswer {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub said: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub settled_by: ::std::option::Option<ConnectionSettleReason>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub targets: ::std::vec::Vec<ConnectionAnswerTarget>,
}
#[doc = "What the card says about one row: ``tools/connectors/mcp.py::apply_answer``."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectionAnswerStatus {
    #[serde(rename = "approved")]
    Approved,
    #[serde(rename = "skipped")]
    Skipped,
}
impl ::std::fmt::Display for ConnectionAnswerStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Approved => f.write_str("approved"),
            Self::Skipped => f.write_str("skipped"),
        }
    }
}
impl ::std::str::FromStr for ConnectionAnswerStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "approved" => Ok(Self::Approved),
            "skipped" => Ok(Self::Skipped),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectionAnswerStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectionAnswerStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "One row's answer from the card. ``env`` carries the credential values an install asked for\nthrough ``required_env``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectionAnswerTarget {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub detail: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub env: ::std::option::Option<
        ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    >,
    pub name: ::std::string::String,
    pub status: ConnectionAnswerStatus,
}
#[doc = "``manage_connections`` action ``display``: the directory card, with these slugs pinned as Suggested."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectionDisplay {
    pub suggested: ::std::vec::Vec<::std::string::String>,
}
#[doc = "`ConnectionId`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct ConnectionId(::std::string::String);
impl ::std::ops::Deref for ConnectionId {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<ConnectionId> for ::std::string::String {
    fn from(value: ConnectionId) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for ConnectionId {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() < 1usize {
            return Err("shorter than 1 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for ConnectionId {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectionId {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for ConnectionId {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`ConnectionOperationParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectionOperationParams {
    pub op_id: ::std::string::String,
    pub owner: Owner,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "``methods_connectors._operation_view``: the operation's full snapshot."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectionOperationStatus {
    pub deadline_at: f64,
    pub op_id: ::std::string::String,
    pub seq: i64,
    pub settled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub settled_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub settled_by: ::std::option::Option<ConnectionSettleReason>,
    pub targets: ::std::vec::Vec<ConnectionOperationTarget>,
}
#[doc = "``Target.snapshot``: the link minted up front rides here, never in the model result. ``extra``\nkeys a leg records (``tools``, ``hint``) are typed here as they appear."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectionOperationTarget {
    pub action: ConnectionTargetAction,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub alias: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub already_installed: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub app_state: ::std::option::Option<CatalogAppState>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub approved: ::std::option::Option<CatalogApproved>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub attempt: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub connect_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub connection_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub description: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub detail: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub discovery_error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub enabled: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub has_desktop_half: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub hint: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub instructions: ::std::option::Option<::std::string::String>,
    pub kind: ConnectionTargetKind,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub launch: ::std::option::Option<ConnectionTargetLaunch>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub missing_env: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub phase: ::std::option::Option<InstallPhase>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub platforms: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub repo: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub required_env: ::std::option::Option<::std::vec::Vec<ConnectionTargetEnvField>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub requires_hermes: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resolved: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scan: ::std::option::Option<CatalogScan>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub server_errors: ::std::option::Option<::std::vec::Vec<CatalogServerError>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub sha: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skill: ::std::option::Option<::std::string::String>,
    pub state: ConnectionTargetState,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub subdir: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub target_profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tier: ::std::option::Option<CatalogTier>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tools: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub upstream_repo: ::std::option::Option<::std::string::String>,
}
#[doc = "``ConnectionOperation.request_payload``: opens the card; also the ``pending_connection`` resume\nsnapshot so a client that missed the event restores the card with the server's deadline."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectionRequestPayload {
    pub deadline_at: f64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display: ::std::option::Option<ConnectionDisplay>,
    pub op_id: ::std::string::String,
    pub seq: i64,
    pub targets: ::std::vec::Vec<ConnectionOperationTarget>,
    pub timeout_seconds: f64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_call_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`ConnectionRespondParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectionRespondParams {
    pub op_id: ::std::string::String,
    pub owner: Owner,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub result: ConnectionAnswer,
}
#[doc = "`ConnectionRespondResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectionRespondResult {
    pub settled: bool,
    pub status: ::std::string::String,
}
#[doc = "``tools/connectors/contract.py::SettleReason``."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectionSettleReason {
    #[serde(rename = "all_resolved")]
    AllResolved,
    #[serde(rename = "continue")]
    Continue,
    #[serde(rename = "deadline")]
    Deadline,
    #[serde(rename = "interrupt")]
    Interrupt,
}
impl ::std::fmt::Display for ConnectionSettleReason {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::AllResolved => f.write_str("all_resolved"),
            Self::Continue => f.write_str("continue"),
            Self::Deadline => f.write_str("deadline"),
            Self::Interrupt => f.write_str("interrupt"),
        }
    }
}
impl ::std::str::FromStr for ConnectionSettleReason {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "all_resolved" => Ok(Self::AllResolved),
            "continue" => Ok(Self::Continue),
            "deadline" => Ok(Self::Deadline),
            "interrupt" => Ok(Self::Interrupt),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectionSettleReason {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectionSettleReason {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectionTargetAction`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectionTargetAction {
    #[serde(rename = "authorize")]
    Authorize,
    #[serde(rename = "connect")]
    Connect,
    #[serde(rename = "enable")]
    Enable,
    #[serde(rename = "install")]
    Install,
    #[serde(rename = "reconnect")]
    Reconnect,
}
impl ::std::fmt::Display for ConnectionTargetAction {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Authorize => f.write_str("authorize"),
            Self::Connect => f.write_str("connect"),
            Self::Enable => f.write_str("enable"),
            Self::Install => f.write_str("install"),
            Self::Reconnect => f.write_str("reconnect"),
        }
    }
}
impl ::std::str::FromStr for ConnectionTargetAction {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "authorize" => Ok(Self::Authorize),
            "connect" => Ok(Self::Connect),
            "enable" => Ok(Self::Enable),
            "install" => Ok(Self::Install),
            "reconnect" => Ok(Self::Reconnect),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectionTargetAction {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectionTargetAction {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "One credential an MCP install still needs; the card renders a field per entry and sends the\nvalues back with the approval."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectionTargetEnvField {
    pub default: ::std::string::String,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub prompt: ::std::option::Option<::std::string::String>,
    pub required: bool,
    pub secret: bool,
}
#[doc = "`ConnectionTargetKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectionTargetKind {
    #[serde(rename = "connector")]
    Connector,
    #[serde(rename = "mcp")]
    Mcp,
    #[serde(rename = "plugin")]
    Plugin,
    #[serde(rename = "skill")]
    Skill,
}
impl ::std::fmt::Display for ConnectionTargetKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Connector => f.write_str("connector"),
            Self::Mcp => f.write_str("mcp"),
            Self::Plugin => f.write_str("plugin"),
            Self::Skill => f.write_str("skill"),
        }
    }
}
impl ::std::str::FromStr for ConnectionTargetKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "connector" => Ok(Self::Connector),
            "mcp" => Ok(Self::Mcp),
            "plugin" => Ok(Self::Plugin),
            "skill" => Ok(Self::Skill),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectionTargetKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectionTargetKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "What an MCP row will run (``stdio`` command line) or contact (``remote`` URL); scrubbed\ndisplay text, never env values or headers."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectionTargetLaunch {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub env: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    pub kind: ConnectionTargetLaunchKind,
    pub target: ::std::string::String,
}
#[doc = "`ConnectionTargetLaunchKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectionTargetLaunchKind {
    #[serde(rename = "remote")]
    Remote,
    #[serde(rename = "stdio")]
    Stdio,
}
impl ::std::fmt::Display for ConnectionTargetLaunchKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Remote => f.write_str("remote"),
            Self::Stdio => f.write_str("stdio"),
        }
    }
}
impl ::std::str::FromStr for ConnectionTargetLaunchKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "remote" => Ok(Self::Remote),
            "stdio" => Ok(Self::Stdio),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectionTargetLaunchKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectionTargetLaunchKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``tools/connectors/contract.py::TargetState``."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectionTargetState {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "initiated")]
    Initiated,
    #[serde(rename = "connected")]
    Connected,
    #[serde(rename = "skipped")]
    Skipped,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "expired")]
    Expired,
    #[serde(rename = "not_connected")]
    NotConnected,
}
impl ::std::fmt::Display for ConnectionTargetState {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Pending => f.write_str("pending"),
            Self::Initiated => f.write_str("initiated"),
            Self::Connected => f.write_str("connected"),
            Self::Skipped => f.write_str("skipped"),
            Self::Failed => f.write_str("failed"),
            Self::Expired => f.write_str("expired"),
            Self::NotConnected => f.write_str("not_connected"),
        }
    }
}
impl ::std::str::FromStr for ConnectionTargetState {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "pending" => Ok(Self::Pending),
            "initiated" => Ok(Self::Initiated),
            "connected" => Ok(Self::Connected),
            "skipped" => Ok(Self::Skipped),
            "failed" => Ok(Self::Failed),
            "expired" => Ok(Self::Expired),
            "not_connected" => Ok(Self::NotConnected),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectionTargetState {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectionTargetState {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``methods_connectors._connection_update``: one target transition (``target``/``from``/``to``/\n``actor``) or the settlement (none of those), with the full snapshot."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectionUpdatePayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub actor: ::std::option::Option<ConnectionActor>,
    pub deadline_at: f64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub detail: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub from: ::std::option::Option<ConnectionTargetState>,
    pub op_id: ::std::string::String,
    pub owner: Owner,
    pub seq: i64,
    pub settled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub settled_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub settled_by: ::std::option::Option<ConnectionSettleReason>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub target: ::std::option::Option<::std::string::String>,
    pub targets: ::std::vec::Vec<ConnectionOperationTarget>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub to: ::std::option::Option<ConnectionTargetState>,
}
#[doc = "`ConnectionWakeResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectionWakeResult {
    pub status: ::std::string::String,
}
#[doc = "`ConnectorAccountRow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorAccountRow {
    pub active: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub alias: ::std::option::Option<::std::string::String>,
    pub connection_id: ::std::string::String,
    pub connector: ::std::string::String,
    pub created_at: ::std::string::String,
    #[serde(default)]
    pub disabled: bool,
    pub label: ::std::string::String,
    pub status: ConnectorAccountStatus,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status_reason: ::std::option::Option<::std::string::String>,
    pub updated_at: ::std::string::String,
}
#[doc = "`ConnectorAccountStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorAccountStatus {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "active")]
    Active,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "expired")]
    Expired,
    #[serde(rename = "revoked")]
    Revoked,
    #[serde(rename = "inactive")]
    Inactive,
}
impl ::std::fmt::Display for ConnectorAccountStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Pending => f.write_str("pending"),
            Self::Active => f.write_str("active"),
            Self::Failed => f.write_str("failed"),
            Self::Expired => f.write_str("expired"),
            Self::Revoked => f.write_str("revoked"),
            Self::Inactive => f.write_str("inactive"),
        }
    }
}
impl ::std::str::FromStr for ConnectorAccountStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "pending" => Ok(Self::Pending),
            "active" => Ok(Self::Active),
            "failed" => Ok(Self::Failed),
            "expired" => Ok(Self::Expired),
            "revoked" => Ok(Self::Revoked),
            "inactive" => Ok(Self::Inactive),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorAccountStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorAccountStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorAccountsParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ConnectorAccountsParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub connector: ::std::option::Option<ConnectorAccountsParamsConnector>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`ConnectorAccountsParamsConnector`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct ConnectorAccountsParamsConnector(::std::string::String);
impl ::std::ops::Deref for ConnectorAccountsParamsConnector {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<ConnectorAccountsParamsConnector> for ::std::string::String {
    fn from(value: ConnectorAccountsParamsConnector) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for ConnectorAccountsParamsConnector {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        static PATTERN: ::std::sync::LazyLock<::regress::Regex> =
            ::std::sync::LazyLock::new(|| ::regress::Regex::new("^[a-z0-9][a-z0-9_-]*$").unwrap());
        if PATTERN.find(value).is_none() {
            return Err("doesn't match pattern \"^[a-z0-9][a-z0-9_-]*$\"".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorAccountsParamsConnector {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorAccountsParamsConnector {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for ConnectorAccountsParamsConnector {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`ConnectorAccountsRemoveParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorAccountsRemoveParams {
    pub connection_id: ConnectionId,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`ConnectorAccountsRemoveResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorAccountsRemoveResult {
    pub connection_id: ::std::string::String,
    pub connector: ::std::string::String,
    pub status: ::std::string::String,
}
#[doc = "`ConnectorAccountsRenameParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorAccountsRenameParams {
    pub alias: Alias,
    pub connection_id: ConnectionId,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`ConnectorAccountsResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorAccountsResult {
    pub accounts: ::std::vec::Vec<ConnectorAccountRow>,
}
#[doc = "`ConnectorCatalogRow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorCatalogRow {
    pub category: ::std::string::String,
    pub description: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub logo_url: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    pub slug: ::std::string::String,
}
#[doc = "`ConnectorChange`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorChange {
    pub connector: ::std::string::String,
    pub enabled: bool,
    #[serde(rename = "type")]
    pub type_: ConnectorChangeType,
}
#[doc = "`ConnectorChangeType`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorChangeType {
    #[serde(rename = "connector")]
    Connector,
}
impl ::std::fmt::Display for ConnectorChangeType {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Connector => f.write_str("connector"),
        }
    }
}
impl ::std::str::FromStr for ConnectorChangeType {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "connector" => Ok(Self::Connector),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorChangeType {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorChangeType {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorErrorReason`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorErrorReason {
    #[serde(rename = "INVALID_PARAMS")]
    InvalidParams,
    #[serde(rename = "NOT_OWNER")]
    NotOwner,
    #[serde(rename = "UNSUPPORTED_RUNTIME")]
    UnsupportedRuntime,
    #[serde(rename = "CONNECTOR_REQUEST_FAILED")]
    ConnectorRequestFailed,
    #[serde(rename = "INVALID_CONNECTOR_RESPONSE")]
    InvalidConnectorResponse,
    #[serde(rename = "UNKNOWN_TARGET")]
    UnknownTarget,
    #[serde(rename = "LINK_STILL_VALID")]
    LinkStillValid,
    #[serde(rename = "REISSUE_REFUSED")]
    ReissueRefused,
    #[serde(rename = "UNKNOWN_OPERATION")]
    UnknownOperation,
    #[serde(rename = "INVALID_ANSWER")]
    InvalidAnswer,
    #[serde(rename = "NEEDS_NOUS_AUTH")]
    NeedsNousAuth,
    #[serde(rename = "CONNECTOR_NOT_FOUND")]
    ConnectorNotFound,
    #[serde(rename = "TOOLS_UNAVAILABLE")]
    ToolsUnavailable,
    #[serde(rename = "CONNECTORS_UNAVAILABLE")]
    ConnectorsUnavailable,
    #[serde(rename = "CATALOG_UNAVAILABLE")]
    CatalogUnavailable,
    #[serde(rename = "ACCOUNTS_UNAVAILABLE")]
    AccountsUnavailable,
    #[serde(rename = "CONNECTION_NOT_FOUND")]
    ConnectionNotFound,
    #[serde(rename = "POLICY_UNAVAILABLE")]
    PolicyUnavailable,
    #[serde(rename = "POLICY_CONFLICT")]
    PolicyConflict,
    #[serde(rename = "FORBIDDEN_SCOPE")]
    ForbiddenScope,
    #[serde(rename = "ORG_REQUIRED")]
    OrgRequired,
    #[serde(rename = "ORG_ACCESS_DENIED")]
    OrgAccessDenied,
    #[serde(rename = "INVALID_POLICY")]
    InvalidPolicy,
    #[serde(rename = "ALIAS_TAKEN")]
    AliasTaken,
}
impl ::std::fmt::Display for ConnectorErrorReason {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::InvalidParams => f.write_str("INVALID_PARAMS"),
            Self::NotOwner => f.write_str("NOT_OWNER"),
            Self::UnsupportedRuntime => f.write_str("UNSUPPORTED_RUNTIME"),
            Self::ConnectorRequestFailed => f.write_str("CONNECTOR_REQUEST_FAILED"),
            Self::InvalidConnectorResponse => f.write_str("INVALID_CONNECTOR_RESPONSE"),
            Self::UnknownTarget => f.write_str("UNKNOWN_TARGET"),
            Self::LinkStillValid => f.write_str("LINK_STILL_VALID"),
            Self::ReissueRefused => f.write_str("REISSUE_REFUSED"),
            Self::UnknownOperation => f.write_str("UNKNOWN_OPERATION"),
            Self::InvalidAnswer => f.write_str("INVALID_ANSWER"),
            Self::NeedsNousAuth => f.write_str("NEEDS_NOUS_AUTH"),
            Self::ConnectorNotFound => f.write_str("CONNECTOR_NOT_FOUND"),
            Self::ToolsUnavailable => f.write_str("TOOLS_UNAVAILABLE"),
            Self::ConnectorsUnavailable => f.write_str("CONNECTORS_UNAVAILABLE"),
            Self::CatalogUnavailable => f.write_str("CATALOG_UNAVAILABLE"),
            Self::AccountsUnavailable => f.write_str("ACCOUNTS_UNAVAILABLE"),
            Self::ConnectionNotFound => f.write_str("CONNECTION_NOT_FOUND"),
            Self::PolicyUnavailable => f.write_str("POLICY_UNAVAILABLE"),
            Self::PolicyConflict => f.write_str("POLICY_CONFLICT"),
            Self::ForbiddenScope => f.write_str("FORBIDDEN_SCOPE"),
            Self::OrgRequired => f.write_str("ORG_REQUIRED"),
            Self::OrgAccessDenied => f.write_str("ORG_ACCESS_DENIED"),
            Self::InvalidPolicy => f.write_str("INVALID_POLICY"),
            Self::AliasTaken => f.write_str("ALIAS_TAKEN"),
        }
    }
}
impl ::std::str::FromStr for ConnectorErrorReason {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "INVALID_PARAMS" => Ok(Self::InvalidParams),
            "NOT_OWNER" => Ok(Self::NotOwner),
            "UNSUPPORTED_RUNTIME" => Ok(Self::UnsupportedRuntime),
            "CONNECTOR_REQUEST_FAILED" => Ok(Self::ConnectorRequestFailed),
            "INVALID_CONNECTOR_RESPONSE" => Ok(Self::InvalidConnectorResponse),
            "UNKNOWN_TARGET" => Ok(Self::UnknownTarget),
            "LINK_STILL_VALID" => Ok(Self::LinkStillValid),
            "REISSUE_REFUSED" => Ok(Self::ReissueRefused),
            "UNKNOWN_OPERATION" => Ok(Self::UnknownOperation),
            "INVALID_ANSWER" => Ok(Self::InvalidAnswer),
            "NEEDS_NOUS_AUTH" => Ok(Self::NeedsNousAuth),
            "CONNECTOR_NOT_FOUND" => Ok(Self::ConnectorNotFound),
            "TOOLS_UNAVAILABLE" => Ok(Self::ToolsUnavailable),
            "CONNECTORS_UNAVAILABLE" => Ok(Self::ConnectorsUnavailable),
            "CATALOG_UNAVAILABLE" => Ok(Self::CatalogUnavailable),
            "ACCOUNTS_UNAVAILABLE" => Ok(Self::AccountsUnavailable),
            "CONNECTION_NOT_FOUND" => Ok(Self::ConnectionNotFound),
            "POLICY_UNAVAILABLE" => Ok(Self::PolicyUnavailable),
            "POLICY_CONFLICT" => Ok(Self::PolicyConflict),
            "FORBIDDEN_SCOPE" => Ok(Self::ForbiddenScope),
            "ORG_REQUIRED" => Ok(Self::OrgRequired),
            "ORG_ACCESS_DENIED" => Ok(Self::OrgAccessDenied),
            "INVALID_POLICY" => Ok(Self::InvalidPolicy),
            "ALIAS_TAKEN" => Ok(Self::AliasTaken),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorErrorReason {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorErrorReason {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorPolicyAllowBody`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorPolicyAllowBody {
    pub connectors: ::std::vec::Vec<::std::string::String>,
    pub mode: ConnectorPolicyAllowBodyMode,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tags: ::std::option::Option<ConnectorPolicyTags>,
    pub tools:
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
}
#[doc = "`ConnectorPolicyAllowBodyMode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorPolicyAllowBodyMode {
    #[serde(rename = "allow")]
    Allow,
}
impl ::std::fmt::Display for ConnectorPolicyAllowBodyMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Allow => f.write_str("allow"),
        }
    }
}
impl ::std::str::FromStr for ConnectorPolicyAllowBodyMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "allow" => Ok(Self::Allow),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorPolicyAllowBodyMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorPolicyAllowBodyMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorPolicyDenyAllBody`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorPolicyDenyAllBody {
    pub mode: ConnectorPolicyDenyAllBodyMode,
}
#[doc = "`ConnectorPolicyDenyAllBodyMode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorPolicyDenyAllBodyMode {
    #[serde(rename = "deny-all")]
    DenyAll,
}
impl ::std::fmt::Display for ConnectorPolicyDenyAllBodyMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::DenyAll => f.write_str("deny-all"),
        }
    }
}
impl ::std::str::FromStr for ConnectorPolicyDenyAllBodyMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "deny-all" => Ok(Self::DenyAll),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorPolicyDenyAllBodyMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorPolicyDenyAllBodyMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorPolicyDenyBody`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorPolicyDenyBody {
    pub disabled_connectors: ::std::vec::Vec<::std::string::String>,
    pub mode: ConnectorPolicyDenyBodyMode,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tags: ::std::option::Option<ConnectorPolicyTags>,
    pub tools:
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
}
#[doc = "`ConnectorPolicyDenyBodyMode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorPolicyDenyBodyMode {
    #[serde(rename = "deny")]
    Deny,
}
impl ::std::fmt::Display for ConnectorPolicyDenyBodyMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Deny => f.write_str("deny"),
        }
    }
}
impl ::std::str::FromStr for ConnectorPolicyDenyBodyMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "deny" => Ok(Self::Deny),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorPolicyDenyBodyMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorPolicyDenyBodyMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorPolicyEffectiveAllow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorPolicyEffectiveAllow {
    pub connectors: ::std::vec::Vec<::std::string::String>,
    pub issued_at_ms: i64,
    pub mode: ConnectorPolicyEffectiveAllowMode,
    pub revision: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tags: ::std::option::Option<ConnectorPolicyTags>,
    pub tools:
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    pub version: i64,
}
#[doc = "`ConnectorPolicyEffectiveAllowMode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorPolicyEffectiveAllowMode {
    #[serde(rename = "allow")]
    Allow,
}
impl ::std::fmt::Display for ConnectorPolicyEffectiveAllowMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Allow => f.write_str("allow"),
        }
    }
}
impl ::std::str::FromStr for ConnectorPolicyEffectiveAllowMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "allow" => Ok(Self::Allow),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorPolicyEffectiveAllowMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorPolicyEffectiveAllowMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorPolicyEffectiveDeny`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorPolicyEffectiveDeny {
    pub disabled_connectors: ::std::vec::Vec<::std::string::String>,
    pub issued_at_ms: i64,
    pub mode: ConnectorPolicyEffectiveDenyMode,
    pub revision: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tags: ::std::option::Option<ConnectorPolicyTags>,
    pub tools:
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    pub version: i64,
}
#[doc = "`ConnectorPolicyEffectiveDenyAll`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorPolicyEffectiveDenyAll {
    pub issued_at_ms: i64,
    pub mode: ConnectorPolicyEffectiveDenyAllMode,
    pub revision: ::std::string::String,
    pub version: i64,
}
#[doc = "`ConnectorPolicyEffectiveDenyAllMode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorPolicyEffectiveDenyAllMode {
    #[serde(rename = "deny-all")]
    DenyAll,
}
impl ::std::fmt::Display for ConnectorPolicyEffectiveDenyAllMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::DenyAll => f.write_str("deny-all"),
        }
    }
}
impl ::std::str::FromStr for ConnectorPolicyEffectiveDenyAllMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "deny-all" => Ok(Self::DenyAll),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorPolicyEffectiveDenyAllMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorPolicyEffectiveDenyAllMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorPolicyEffectiveDenyMode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorPolicyEffectiveDenyMode {
    #[serde(rename = "deny")]
    Deny,
}
impl ::std::fmt::Display for ConnectorPolicyEffectiveDenyMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Deny => f.write_str("deny"),
        }
    }
}
impl ::std::str::FromStr for ConnectorPolicyEffectiveDenyMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "deny" => Ok(Self::Deny),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorPolicyEffectiveDenyMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorPolicyEffectiveDenyMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorPolicyEffectiveUnrestricted`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorPolicyEffectiveUnrestricted {
    pub issued_at_ms: i64,
    pub mode: ConnectorPolicyEffectiveUnrestrictedMode,
    pub revision: ::std::string::String,
    pub version: i64,
}
#[doc = "`ConnectorPolicyEffectiveUnrestrictedMode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorPolicyEffectiveUnrestrictedMode {
    #[serde(rename = "unrestricted")]
    Unrestricted,
}
impl ::std::fmt::Display for ConnectorPolicyEffectiveUnrestrictedMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Unrestricted => f.write_str("unrestricted"),
        }
    }
}
impl ::std::str::FromStr for ConnectorPolicyEffectiveUnrestrictedMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "unrestricted" => Ok(Self::Unrestricted),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorPolicyEffectiveUnrestrictedMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorPolicyEffectiveUnrestrictedMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorPolicyGetResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorPolicyGetResult {
    pub effective: Effective,
    pub layers: ::std::vec::Vec<ConnectorPolicyLayer>,
}
#[doc = "`ConnectorPolicyLayer`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorPolicyLayer {
    pub body: Body,
    pub kind: ConnectorPolicyLayerKind,
    pub revision: ::std::string::String,
}
#[doc = "`ConnectorPolicyLayerKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorPolicyLayerKind {
    #[serde(rename = "org")]
    Org,
    #[serde(rename = "role")]
    Role,
    #[serde(rename = "member")]
    Member,
}
impl ::std::fmt::Display for ConnectorPolicyLayerKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Org => f.write_str("org"),
            Self::Role => f.write_str("role"),
            Self::Member => f.write_str("member"),
        }
    }
}
impl ::std::str::FromStr for ConnectorPolicyLayerKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "org" => Ok(Self::Org),
            "role" => Ok(Self::Role),
            "member" => Ok(Self::Member),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorPolicyLayerKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorPolicyLayerKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorPolicySetParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorPolicySetParams {
    pub change: Change,
    pub expected_revision: ExpectedRevision,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`ConnectorPolicySetResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorPolicySetResult {
    pub effective: Effective,
    pub revision: ::std::string::String,
}
#[doc = "`ConnectorPolicyTags`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ConnectorPolicyTags {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub disable: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub enable: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "`ConnectorPolicyUnrestrictedBody`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorPolicyUnrestrictedBody {
    pub mode: ConnectorPolicyUnrestrictedBodyMode,
}
#[doc = "`ConnectorPolicyUnrestrictedBodyMode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorPolicyUnrestrictedBodyMode {
    #[serde(rename = "unrestricted")]
    Unrestricted,
}
impl ::std::fmt::Display for ConnectorPolicyUnrestrictedBodyMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Unrestricted => f.write_str("unrestricted"),
        }
    }
}
impl ::std::str::FromStr for ConnectorPolicyUnrestrictedBodyMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "unrestricted" => Ok(Self::Unrestricted),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorPolicyUnrestrictedBodyMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorPolicyUnrestrictedBodyMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorRow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorRow {
    pub connected: bool,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub connection_status: ::std::option::Option<ConnectorRowConnectionStatus>,
    pub connector: ::std::string::String,
    pub enabled: bool,
    pub gateway_disabled_tools: ::std::vec::Vec<::std::string::String>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub status_reason: ::std::option::Option<::std::string::String>,
}
#[doc = "`ConnectorRowConnectionStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorRowConnectionStatus {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "active")]
    Active,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "expired")]
    Expired,
    #[serde(rename = "revoked")]
    Revoked,
    #[serde(rename = "inactive")]
    Inactive,
}
impl ::std::fmt::Display for ConnectorRowConnectionStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Pending => f.write_str("pending"),
            Self::Active => f.write_str("active"),
            Self::Failed => f.write_str("failed"),
            Self::Expired => f.write_str("expired"),
            Self::Revoked => f.write_str("revoked"),
            Self::Inactive => f.write_str("inactive"),
        }
    }
}
impl ::std::str::FromStr for ConnectorRowConnectionStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "pending" => Ok(Self::Pending),
            "active" => Ok(Self::Active),
            "failed" => Ok(Self::Failed),
            "expired" => Ok(Self::Expired),
            "revoked" => Ok(Self::Revoked),
            "inactive" => Ok(Self::Inactive),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorRowConnectionStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorRowConnectionStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorToolFacet`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorToolFacet {
    #[serde(rename = "read")]
    Read,
    #[serde(rename = "write")]
    Write,
    #[serde(rename = "destructive")]
    Destructive,
    #[serde(rename = "unclassified")]
    Unclassified,
}
impl ::std::fmt::Display for ConnectorToolFacet {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Read => f.write_str("read"),
            Self::Write => f.write_str("write"),
            Self::Destructive => f.write_str("destructive"),
            Self::Unclassified => f.write_str("unclassified"),
        }
    }
}
impl ::std::str::FromStr for ConnectorToolFacet {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "read" => Ok(Self::Read),
            "write" => Ok(Self::Write),
            "destructive" => Ok(Self::Destructive),
            "unclassified" => Ok(Self::Unclassified),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorToolFacet {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorToolFacet {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorToolRow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorToolRow {
    pub categories: ::std::vec::Vec<::std::string::String>,
    pub deprecated: bool,
    pub description: ::std::string::String,
    pub facet: ConnectorToolFacet,
    pub hints: ::std::vec::Vec<::std::string::String>,
    pub name: ::std::string::String,
    pub no_auth: bool,
    pub slug: ::std::string::String,
}
#[doc = "`ConnectorToolsParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorToolsParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub refresh: bool,
    pub slug: ::std::string::String,
}
#[doc = "`ConnectorToolsResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorToolsResult {
    pub connector: ::std::string::String,
    pub etag: ::std::string::String,
    pub fetched_at: f64,
    pub source: ConnectorToolsSource,
    pub stale: bool,
    pub toolkit_version: ::std::string::String,
    pub tools: ::std::vec::Vec<ConnectorToolRow>,
}
#[doc = "`ConnectorToolsSource`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorToolsSource {
    #[serde(rename = "cache")]
    Cache,
    #[serde(rename = "network")]
    Network,
    #[serde(rename = "revalidated")]
    Revalidated,
}
impl ::std::fmt::Display for ConnectorToolsSource {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Cache => f.write_str("cache"),
            Self::Network => f.write_str("network"),
            Self::Revalidated => f.write_str("revalidated"),
        }
    }
}
impl ::std::str::FromStr for ConnectorToolsSource {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "cache" => Ok(Self::Cache),
            "network" => Ok(Self::Network),
            "revalidated" => Ok(Self::Revalidated),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorToolsSource {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorToolsSource {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorsCatalogResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorsCatalogResult {
    pub connectors: ::std::vec::Vec<ConnectorCatalogRow>,
}
#[doc = "`ConnectorsConnectParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorsConnectParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub alias: ::std::option::Option<ConnectorsConnectParamsAlias>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub connection_id: ::std::option::Option<ConnectorsConnectParamsConnectionId>,
    pub connectors: ::std::vec::Vec<ConnectorsItem>,
    pub owner: Owner,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub reconnect: bool,
}
#[doc = "`ConnectorsConnectParamsAlias`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct ConnectorsConnectParamsAlias(::std::string::String);
impl ::std::ops::Deref for ConnectorsConnectParamsAlias {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<ConnectorsConnectParamsAlias> for ::std::string::String {
    fn from(value: ConnectorsConnectParamsAlias) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for ConnectorsConnectParamsAlias {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        static PATTERN: ::std::sync::LazyLock<::regress::Regex> =
            ::std::sync::LazyLock::new(|| {
                ::regress::Regex::new("^[a-z0-9][a-z0-9-]{0,31}$").unwrap()
            });
        if PATTERN.find(value).is_none() {
            return Err("doesn't match pattern \"^[a-z0-9][a-z0-9-]{0,31}$\"".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorsConnectParamsAlias {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorsConnectParamsAlias {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for ConnectorsConnectParamsAlias {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`ConnectorsConnectParamsConnectionId`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct ConnectorsConnectParamsConnectionId(::std::string::String);
impl ::std::ops::Deref for ConnectorsConnectParamsConnectionId {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<ConnectorsConnectParamsConnectionId> for ::std::string::String {
    fn from(value: ConnectorsConnectParamsConnectionId) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for ConnectorsConnectParamsConnectionId {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() < 1usize {
            return Err("shorter than 1 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorsConnectParamsConnectionId {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorsConnectParamsConnectionId {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for ConnectorsConnectParamsConnectionId {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "``methods_connectors._reissue`` / ``managed._off_desktop_result``: the operation the connect opened; ``status``/``note`` ride along from the tool result."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorsConnectResult {
    pub deadline_at: f64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub note: ::std::option::Option<::std::string::String>,
    pub op_id: ::std::string::String,
    pub seq: i64,
    pub settled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub settled_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub settled_by: ::std::option::Option<ConnectionSettleReason>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<ConnectorsConnectResultStatus>,
    pub targets: ::std::vec::Vec<ConnectionOperationTarget>,
}
#[doc = "`ConnectorsConnectResultStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ConnectorsConnectResultStatus {
    #[serde(rename = "initiated")]
    Initiated,
    #[serde(rename = "settled")]
    Settled,
}
impl ::std::fmt::Display for ConnectorsConnectResultStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Initiated => f.write_str("initiated"),
            Self::Settled => f.write_str("settled"),
        }
    }
}
impl ::std::str::FromStr for ConnectorsConnectResultStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "initiated" => Ok(Self::Initiated),
            "settled" => Ok(Self::Settled),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorsConnectResultStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorsConnectResultStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ConnectorsItem`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct ConnectorsItem(::std::string::String);
impl ::std::ops::Deref for ConnectorsItem {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<ConnectorsItem> for ::std::string::String {
    fn from(value: ConnectorsItem) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for ConnectorsItem {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        static PATTERN: ::std::sync::LazyLock<::regress::Regex> =
            ::std::sync::LazyLock::new(|| ::regress::Regex::new("^[a-z0-9][a-z0-9_-]*$").unwrap());
        if PATTERN.find(value).is_none() {
            return Err("doesn't match pattern \"^[a-z0-9][a-z0-9_-]*$\"".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for ConnectorsItem {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ConnectorsItem {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for ConnectorsItem {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`ConnectorsListParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorsListParams {
    pub owner: Owner,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`ConnectorsListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ConnectorsListResult {
    pub available: bool,
    pub connectors: ::std::vec::Vec<ConnectorRow>,
}
#[doc = "`ContextCategory`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ContextCategory {
    pub color: ::std::string::String,
    pub id: ::std::string::String,
    pub label: ::std::string::String,
    pub tokens: i64,
}
#[doc = "One row of ``agent.context_file_sources.list_context_file_sources``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ContextFileSource {
    pub chars: i64,
    pub est_tokens: i64,
    pub label: ::std::string::String,
    pub loaded: bool,
    pub path: ::std::string::String,
    pub status: ::std::string::String,
}
#[doc = "`Continuity`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Continuity {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for Continuity {
    fn default() -> Self {
        Continuity::Null
    }
}
impl ::std::convert::From<bool> for Continuity {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "`CorrectionStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CorrectionStatus {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "redirected")]
    Redirected,
    #[serde(rename = "rejected")]
    Rejected,
}
impl ::std::fmt::Display for CorrectionStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Queued => f.write_str("queued"),
            Self::Redirected => f.write_str("redirected"),
            Self::Rejected => f.write_str("rejected"),
        }
    }
}
impl ::std::str::FromStr for CorrectionStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "queued" => Ok(Self::Queued),
            "redirected" => Ok(Self::Redirected),
            "rejected" => Ok(Self::Rejected),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CorrectionStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CorrectionStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`CreatedAt`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum CreatedAt {
    Integer(i64),
    Number(f64),
}
impl ::std::fmt::Display for CreatedAt {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match self {
            Self::Integer(x) => x.fmt(f),
            Self::Number(x) => x.fmt(f),
        }
    }
}
impl ::std::str::FromStr for CreatedAt {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if let Ok(v) = value.parse() {
            Ok(Self::Integer(v))
        } else if let Ok(v) = value.parse() {
            Ok(Self::Number(v))
        } else {
            Err("string conversion failed for all variants".into())
        }
    }
}
impl ::std::convert::TryFrom<&str> for CreatedAt {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CreatedAt {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::From<i64> for CreatedAt {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}
impl ::std::convert::From<f64> for CreatedAt {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}
#[doc = "`CronAction`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CronAction {
    #[serde(rename = "list")]
    List,
    #[serde(rename = "add")]
    Add,
    #[serde(rename = "remove")]
    Remove,
    #[serde(rename = "pause")]
    Pause,
    #[serde(rename = "resume")]
    Resume,
}
impl ::std::fmt::Display for CronAction {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::List => f.write_str("list"),
            Self::Add => f.write_str("add"),
            Self::Remove => f.write_str("remove"),
            Self::Pause => f.write_str("pause"),
            Self::Resume => f.write_str("resume"),
        }
    }
}
impl ::std::str::FromStr for CronAction {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "list" => Ok(Self::List),
            "add" => Ok(Self::Add),
            "remove" => Ok(Self::Remove),
            "pause" => Ok(Self::Pause),
            "resume" => Ok(Self::Resume),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CronAction {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CronAction {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`CronAdmissionParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CronAdmissionParams {
    pub admission_id: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "`CronCancelResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CronCancelResult {
    pub ok: bool,
}
#[doc = "``cron/job_args.py::_format_job``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CronJobRow {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub attach_to_session: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub base_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_from: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub continuity: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub deliver: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::default_bool::<true>")]
    pub enabled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub enabled_toolsets: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    pub job_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_delivery_error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_delivery_unverified: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_fire_error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_run_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_status: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub monitor_script: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub monitor_state: ::std::option::Option<::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub monitor_url: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub next_run_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub no_agent: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paused_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paused_reason: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub prompt_preview: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning_effort: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::cron_job_row_repeat")]
    pub repeat: Repeat,
    #[serde(default = "defaults::cron_job_row_schedule")]
    pub schedule: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub script: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skill: ::std::option::Option<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub skills: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub state: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub workdir: ::std::option::Option<::std::string::String>,
}
#[doc = "`CronManageParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CronManageParams {
    #[serde(default = "defaults::cron_manage_params_action")]
    pub action: CronAction,
    #[serde(default = "defaults::cron_manage_params_continuity")]
    pub continuity: Continuity,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub deliver: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::cron_manage_params_include_disabled")]
    pub include_disabled: IncludeDisabled,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub prompt: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::cron_manage_params_repeat")]
    pub repeat: Repeat,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub schedule: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for CronManageParams {
    fn default() -> Self {
        Self {
            action: defaults::cron_manage_params_action(),
            continuity: defaults::cron_manage_params_continuity(),
            deliver: Default::default(),
            include_disabled: defaults::cron_manage_params_include_disabled(),
            name: Default::default(),
            profile: Default::default(),
            prompt: Default::default(),
            repeat: defaults::cron_manage_params_repeat(),
            schedule: Default::default(),
        }
    }
}
#[doc = "Pass-through of ``tools/cronjob_tools.py::cronjob`` JSON: ``list`` → ``jobs``/``count``\n(+ ``scoped`` when profile-scoped); ``add`` → the created job's summary + ``job``; ``remove`` →\n``removed_job``; ``pause``/``resume`` → ``job``. A tool-level failure lands in ``error``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CronManageResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub count: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub deliver: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub gateway_running: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub guidance: ::std::option::Option<::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub job: ::std::option::Option<CronJobRow>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub job_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub jobs: ::std::option::Option<::std::vec::Vec<CronJobRow>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub next_run_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub removed_job: ::std::option::Option<CronRemovedJob>,
    #[serde(default = "defaults::cron_manage_result_repeat")]
    pub repeat: Repeat,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub schedule: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scoped: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skill: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skills: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub success: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub warning: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for CronManageResult {
    fn default() -> Self {
        Self {
            count: Default::default(),
            deliver: Default::default(),
            error: Default::default(),
            gateway_running: Default::default(),
            guidance: Default::default(),
            job: Default::default(),
            job_id: Default::default(),
            jobs: Default::default(),
            message: Default::default(),
            name: Default::default(),
            next_run_at: Default::default(),
            removed_job: Default::default(),
            repeat: defaults::cron_manage_result_repeat(),
            schedule: Default::default(),
            scoped: Default::default(),
            skill: Default::default(),
            skills: Default::default(),
            success: Default::default(),
            warning: Default::default(),
        }
    }
}
#[doc = "`CronRemovedJob`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CronRemovedJob {
    pub id: ::std::string::String,
    #[serde(default)]
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub schedule: ::std::option::Option<::std::string::String>,
}
#[doc = "`CronRunParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CronRunParams {
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub extra_prompt: ::std::option::Option<::std::string::String>,
    pub job_id: ::std::string::String,
    pub request_id: ::std::string::String,
}
#[doc = "``result`` is the ``run_job`` tuple once terminal; ``recover`` adds the frozen ``job`` and\nanswers ``status='missing'`` for a firing that was never admitted."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CronStatusResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub job: ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub job_flags:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub result: ::std::option::Option<::std::vec::Vec<::serde_json::Value>>,
    pub status: ::std::string::String,
}
#[doc = "`CronSubmitResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CronSubmitResult {
    pub admission_id: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "`CurrentSubscription`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CurrentSubscription {
    pub cancel_at_period_end: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cancellation_effective_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cancellation_effective_display: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub credits_remaining: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cycle_ends_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub monthly_credits: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pending_downgrade_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pending_downgrade_display: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pending_downgrade_tier_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tier_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tier_name: ::std::option::Option<::std::string::String>,
}
#[doc = "`Cwd`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct Cwd(::std::string::String);
impl ::std::ops::Deref for Cwd {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<Cwd> for ::std::string::String {
    fn from(value: Cwd) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for Cwd {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 512usize {
            return Err("longer than 512 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for Cwd {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Cwd {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for Cwd {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`DelegationPauseParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DelegationPauseParams {
    #[serde(default = "defaults::default_bool::<true>")]
    pub paused: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for DelegationPauseParams {
    fn default() -> Self {
        Self {
            paused: defaults::default_bool::<true>(),
            profile: Default::default(),
        }
    }
}
#[doc = "`DelegationPauseResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DelegationPauseResult {
    pub paused: bool,
}
#[doc = "`DelegationStatusResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DelegationStatusResult {
    pub active: ::std::vec::Vec<ActiveSubagent>,
    pub max_concurrent_children: i64,
    pub max_spawn_depth: i64,
    pub paused: bool,
}
#[doc = "`DesktopContract`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum DesktopContract {
    Integer(i64),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for DesktopContract {
    fn default() -> Self {
        DesktopContract::Null
    }
}
impl ::std::convert::From<i64> for DesktopContract {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}
#[doc = "`Device`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Device {
    UserDeviceDescriptor(UserDeviceDescriptor),
    UserDeviceOff(UserDeviceOff),
    Null,
}
impl ::std::default::Default for Device {
    fn default() -> Self {
        Device::Null
    }
}
impl ::std::convert::From<UserDeviceDescriptor> for Device {
    fn from(value: UserDeviceDescriptor) -> Self {
        Self::UserDeviceDescriptor(value)
    }
}
impl ::std::convert::From<UserDeviceOff> for Device {
    fn from(value: UserDeviceOff) -> Self {
        Self::UserDeviceOff(value)
    }
}
#[doc = "Ask before one tool call acts on the user's computer. ``mode: always`` answers at once with a\n``session`` grant; ``mode: ask`` shows a consent card (Allow once / Allow for this chat / Deny)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DeviceAuthorizeRequestParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub detail: ::std::option::Option<DeviceAuthorizeRequestParamsDetail>,
    pub device_id: ::std::string::String,
    pub session_id: ::std::string::String,
    pub summary: Summary,
    pub tool: Tool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_call_id: ::std::option::Option<DeviceAuthorizeRequestParamsToolCallId>,
}
#[doc = "`DeviceAuthorizeRequestParamsDetail`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct DeviceAuthorizeRequestParamsDetail(::std::string::String);
impl ::std::ops::Deref for DeviceAuthorizeRequestParamsDetail {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<DeviceAuthorizeRequestParamsDetail> for ::std::string::String {
    fn from(value: DeviceAuthorizeRequestParamsDetail) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for DeviceAuthorizeRequestParamsDetail {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 1000000usize {
            return Err("longer than 1000000 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for DeviceAuthorizeRequestParamsDetail {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for DeviceAuthorizeRequestParamsDetail {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for DeviceAuthorizeRequestParamsDetail {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`DeviceAuthorizeRequestParamsToolCallId`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct DeviceAuthorizeRequestParamsToolCallId(::std::string::String);
impl ::std::ops::Deref for DeviceAuthorizeRequestParamsToolCallId {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<DeviceAuthorizeRequestParamsToolCallId> for ::std::string::String {
    fn from(value: DeviceAuthorizeRequestParamsToolCallId) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for DeviceAuthorizeRequestParamsToolCallId {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 200usize {
            return Err("longer than 200 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for DeviceAuthorizeRequestParamsToolCallId {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for DeviceAuthorizeRequestParamsToolCallId {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for DeviceAuthorizeRequestParamsToolCallId {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "``grant`` to carry on each ``device.exec`` of this tool call, or ``denied``. A ``session`` grant\ncovers later calls in the same chat until it expires, the app restarts or the setting changes."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct DeviceAuthorizeResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub denied: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub expires_in_s: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub grant: ::std::option::Option<DeviceAuthorizeResultGrant>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<DeviceAuthorizeResultReason>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scope: ::std::option::Option<DeviceAuthorizeResultScope>,
}
#[doc = "`DeviceAuthorizeResultGrant`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct DeviceAuthorizeResultGrant(::std::string::String);
impl ::std::ops::Deref for DeviceAuthorizeResultGrant {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<DeviceAuthorizeResultGrant> for ::std::string::String {
    fn from(value: DeviceAuthorizeResultGrant) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for DeviceAuthorizeResultGrant {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 200usize {
            return Err("longer than 200 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for DeviceAuthorizeResultGrant {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for DeviceAuthorizeResultGrant {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for DeviceAuthorizeResultGrant {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`DeviceAuthorizeResultReason`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct DeviceAuthorizeResultReason(::std::string::String);
impl ::std::ops::Deref for DeviceAuthorizeResultReason {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<DeviceAuthorizeResultReason> for ::std::string::String {
    fn from(value: DeviceAuthorizeResultReason) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for DeviceAuthorizeResultReason {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 500usize {
            return Err("longer than 500 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for DeviceAuthorizeResultReason {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for DeviceAuthorizeResultReason {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for DeviceAuthorizeResultReason {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`DeviceAuthorizeResultScope`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum DeviceAuthorizeResultScope {
    #[serde(rename = "once")]
    Once,
    #[serde(rename = "session")]
    Session,
}
impl ::std::fmt::Display for DeviceAuthorizeResultScope {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Once => f.write_str("once"),
            Self::Session => f.write_str("session"),
        }
    }
}
impl ::std::str::FromStr for DeviceAuthorizeResultScope {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "once" => Ok(Self::Once),
            "session" => Ok(Self::Session),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for DeviceAuthorizeResultScope {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for DeviceAuthorizeResultScope {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`DeviceCancelRequestParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DeviceCancelRequestParams {
    pub device_id: ::std::string::String,
    pub exec_id: ExecId,
    pub session_id: ::std::string::String,
}
#[doc = "`DeviceCancelResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DeviceCancelResult {
    pub cancelled: bool,
}
#[doc = "Run one shell script on the user's computer with the device's POSIX shell (``bash -c``; ``-l``\nwhen ``login``), stdin from ``stdin``, combined stdout+stderr captured."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DeviceExecRequestParams {
    pub command: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<DeviceExecRequestParamsCwd>,
    pub device_id: ::std::string::String,
    pub exec_id: ExecId,
    pub grant: Grant,
    #[serde(default)]
    pub login: bool,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub stdin: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::default_nzu64::<::std::num::NonZeroU64, 180>")]
    pub timeout_s: ::std::num::NonZeroU64,
}
#[doc = "`DeviceExecRequestParamsCwd`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct DeviceExecRequestParamsCwd(::std::string::String);
impl ::std::ops::Deref for DeviceExecRequestParamsCwd {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<DeviceExecRequestParamsCwd> for ::std::string::String {
    fn from(value: DeviceExecRequestParamsCwd) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for DeviceExecRequestParamsCwd {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 4096usize {
            return Err("longer than 4096 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for DeviceExecRequestParamsCwd {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for DeviceExecRequestParamsCwd {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for DeviceExecRequestParamsCwd {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`DeviceExecResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DeviceExecResult {
    pub exit_code: i64,
    pub output: ::std::string::String,
    #[serde(default)]
    pub truncated: bool,
}
#[doc = "`DeviceId`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct DeviceId(::std::string::String);
impl ::std::ops::Deref for DeviceId {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<DeviceId> for ::std::string::String {
    fn from(value: DeviceId) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for DeviceId {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 64usize {
            return Err("longer than 64 characters".into());
        }
        if value.chars().count() < 8usize {
            return Err("shorter than 8 characters".into());
        }
        static PATTERN: ::std::sync::LazyLock<::regress::Regex> =
            ::std::sync::LazyLock::new(|| ::regress::Regex::new("^[A-Za-z0-9_-]+$").unwrap());
        if PATTERN.find(value).is_none() {
            return Err("doesn't match pattern \"^[A-Za-z0-9_-]+$\"".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for DeviceId {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for DeviceId {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for DeviceId {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`DeviceReleaseRequestParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DeviceReleaseRequestParams {
    pub device_id: ::std::string::String,
    pub grant: Grant,
    pub session_id: ::std::string::String,
}
#[doc = "`DeviceReleaseResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DeviceReleaseResult {
    #[serde(default = "defaults::default_bool::<true>")]
    pub released: bool,
}
impl ::std::default::Default for DeviceReleaseResult {
    fn default() -> Self {
        Self {
            released: defaults::default_bool::<true>(),
        }
    }
}
#[doc = "`DiagnosticsShareNousParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct DiagnosticsShareNousParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_context: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub extra_files: ::std::option::Option<
        ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    >,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub log_lines: ::std::option::Option<i64>,
}
#[doc = "Structured envelope: ``ok=False`` + ``error`` renders inline instead of failing the RPC."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DiagnosticsShareNousResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub expires_at: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub upload_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub view_url: ::std::option::Option<::std::string::String>,
}
#[doc = "``methods_projects._discover_repos_payload`` row: a git root with session totals."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DiscoveredRepo {
    #[serde(default)]
    pub label: ::std::string::String,
    #[serde(default = "defaults::discovered_repo_last_active")]
    pub last_active: f64,
    pub root: ::std::string::String,
    #[serde(default)]
    pub sessions: i64,
}
#[doc = "``apps/shared/src/slash.ts::parseCommandDispatch`` branches on this."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum DispatchType {
    #[serde(rename = "exec")]
    Exec,
    #[serde(rename = "alias")]
    Alias,
    #[serde(rename = "plugin")]
    Plugin,
    #[serde(rename = "send")]
    Send,
    #[serde(rename = "skill")]
    Skill,
    #[serde(rename = "prefill")]
    Prefill,
}
impl ::std::fmt::Display for DispatchType {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Exec => f.write_str("exec"),
            Self::Alias => f.write_str("alias"),
            Self::Plugin => f.write_str("plugin"),
            Self::Send => f.write_str("send"),
            Self::Skill => f.write_str("skill"),
            Self::Prefill => f.write_str("prefill"),
        }
    }
}
impl ::std::str::FromStr for DispatchType {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "exec" => Ok(Self::Exec),
            "alias" => Ok(Self::Alias),
            "plugin" => Ok(Self::Plugin),
            "send" => Ok(Self::Send),
            "skill" => Ok(Self::Skill),
            "prefill" => Ok(Self::Prefill),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for DispatchType {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for DispatchType {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "A persisted Docker sandbox kept on the previous default image; the user decides the switch."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplayImageSwitch {
    pub containers: i64,
    pub current_image: ::std::string::String,
    pub target_image: ::std::string::String,
}
#[doc = "`DisplayInstallDonePayload`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplayInstallDonePayload {
    pub code: i64,
    pub profile_key: ::std::string::String,
    pub status: DisplayStatus,
}
#[doc = "`DisplayInstallLogPayload`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplayInstallLogPayload {
    pub line: ::std::string::String,
    pub profile_key: ::std::string::String,
}
#[doc = "`DisplayInstallResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplayInstallResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub command: ::std::option::Option<::std::string::String>,
    pub profile_key: ::std::string::String,
    pub started: bool,
}
#[doc = "`DisplayInstallSudoParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplayInstallSudoParams {
    pub profile_key: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "``bots/desktop/lease.py::Lease`` as clients may see it: the holder's viewer id is a\ncapability and never leaves the gateway; ``viewer_hash`` lets the holder recognise itself."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplayLease {
    pub epoch: i64,
    pub holder: LeaseHolder,
    #[serde(default)]
    pub reason: ::std::string::String,
    pub since: f64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub viewer_hash: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub viewer_id: (),
}
#[doc = "`DisplayLeaseAcquireParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplayLeaseAcquireParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    pub viewer_id: ::std::string::String,
}
#[doc = "`DisplayLeasePayload`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplayLeasePayload {
    pub lease: DisplayLease,
    pub profile_key: ::std::string::String,
}
#[doc = "`DisplayLeaseReleaseParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct DisplayLeaseReleaseParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub force: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub viewer_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`DisplayLeaseResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplayLeaseResult {
    pub lease: DisplayLease,
}
#[doc = "`DisplayObserveParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct DisplayObserveParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub viewer_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`DisplayObserveResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplayObserveResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub blocker: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub browser: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display: ::std::option::Option<::std::string::String>,
    pub geometry: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub image_switch: ::std::option::Option<DisplayImageSwitch>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub install_command: ::std::option::Option<::std::string::String>,
    pub installed: bool,
    pub lease: DisplayLease,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub memory_available_mb: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub memory_limit_mb: ::std::option::Option<i64>,
    pub missing: ::std::vec::Vec<::std::string::String>,
    pub path: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pid: ::std::option::Option<i64>,
    #[serde(default = "defaults::display_observe_result_placement")]
    pub placement: ::std::string::String,
    pub profile: ::std::string::String,
    pub profile_key: ::std::string::String,
    pub running: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub socket: ::std::option::Option<::std::string::String>,
    pub supported: bool,
    pub ticket: ::std::string::String,
    pub viewer_id: ::std::string::String,
}
#[doc = "``bots/desktop/runtime.py::DesktopStatus`` plus the lease and the profile it speaks for."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplayStatus {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub blocker: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub browser: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display: ::std::option::Option<::std::string::String>,
    pub geometry: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub image_switch: ::std::option::Option<DisplayImageSwitch>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub install_command: ::std::option::Option<::std::string::String>,
    pub installed: bool,
    pub lease: DisplayLease,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub memory_available_mb: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub memory_limit_mb: ::std::option::Option<i64>,
    pub missing: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pid: ::std::option::Option<i64>,
    #[serde(default = "defaults::display_status_placement")]
    pub placement: ::std::string::String,
    pub profile: ::std::string::String,
    pub profile_key: ::std::string::String,
    pub running: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub socket: ::std::option::Option<::std::string::String>,
    pub supported: bool,
}
#[doc = "`DisplayStatusPayload`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplayStatusPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub blocker: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub browser: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display: ::std::option::Option<::std::string::String>,
    pub geometry: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub image_switch: ::std::option::Option<DisplayImageSwitch>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub install_command: ::std::option::Option<::std::string::String>,
    pub installed: bool,
    pub lease: DisplayLease,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub memory_available_mb: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub memory_limit_mb: ::std::option::Option<i64>,
    pub missing: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pid: ::std::option::Option<i64>,
    #[serde(default = "defaults::display_status_payload_placement")]
    pub placement: ::std::string::String,
    pub profile: ::std::string::String,
    pub profile_key: ::std::string::String,
    pub running: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub socket: ::std::option::Option<::std::string::String>,
    pub supported: bool,
}
#[doc = "`DisplayStopParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct DisplayStopParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub force: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`DisplayStopResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplayStopResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub blocker: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub browser: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display: ::std::option::Option<::std::string::String>,
    pub geometry: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub image_switch: ::std::option::Option<DisplayImageSwitch>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub install_command: ::std::option::Option<::std::string::String>,
    pub installed: bool,
    pub lease: DisplayLease,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub memory_available_mb: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub memory_limit_mb: ::std::option::Option<i64>,
    pub missing: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pid: ::std::option::Option<i64>,
    #[serde(default = "defaults::display_stop_result_placement")]
    pub placement: ::std::string::String,
    pub profile: ::std::string::String,
    pub profile_key: ::std::string::String,
    pub running: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub socket: ::std::option::Option<::std::string::String>,
    pub stopped: bool,
    pub supported: bool,
}
#[doc = "`DisplaySwitchSandboxImageParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplaySwitchSandboxImageParams {
    #[serde(default = "defaults::default_bool::<true>")]
    pub approve: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for DisplaySwitchSandboxImageParams {
    fn default() -> Self {
        Self {
            approve: defaults::default_bool::<true>(),
            profile: Default::default(),
        }
    }
}
#[doc = "`DisplaySwitchSandboxImageResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DisplaySwitchSandboxImageResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub blocker: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub browser: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display: ::std::option::Option<::std::string::String>,
    pub docker_image: ::std::string::String,
    pub geometry: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub image_switch: ::std::option::Option<DisplayImageSwitch>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub install_command: ::std::option::Option<::std::string::String>,
    pub installed: bool,
    pub lease: DisplayLease,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub memory_available_mb: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub memory_limit_mb: ::std::option::Option<i64>,
    pub missing: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pid: ::std::option::Option<i64>,
    #[serde(default = "defaults::display_switch_sandbox_image_result_placement")]
    pub placement: ::std::string::String,
    pub profile: ::std::string::String,
    pub profile_key: ::std::string::String,
    pub running: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub socket: ::std::option::Option<::std::string::String>,
    pub supported: bool,
}
#[doc = "``data_url`` is null while the screen is stopped or while a human holds the lease\n(``suppressed``): the frame may show what they are typing."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct DisplayThumbnailResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub data_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub suppressed: ::std::option::Option<::std::string::String>,
}
#[doc = "`Effective`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Effective {
    Unrestricted(ConnectorPolicyEffectiveUnrestricted),
    DenyAll(ConnectorPolicyEffectiveDenyAll),
    Allow(ConnectorPolicyEffectiveAllow),
    Deny(ConnectorPolicyEffectiveDeny),
}
impl ::std::convert::From<ConnectorPolicyEffectiveUnrestricted> for Effective {
    fn from(value: ConnectorPolicyEffectiveUnrestricted) -> Self {
        Self::Unrestricted(value)
    }
}
impl ::std::convert::From<ConnectorPolicyEffectiveDenyAll> for Effective {
    fn from(value: ConnectorPolicyEffectiveDenyAll) -> Self {
        Self::DenyAll(value)
    }
}
impl ::std::convert::From<ConnectorPolicyEffectiveAllow> for Effective {
    fn from(value: ConnectorPolicyEffectiveAllow) -> Self {
        Self::Allow(value)
    }
}
impl ::std::convert::From<ConnectorPolicyEffectiveDeny> for Effective {
    fn from(value: ConnectorPolicyEffectiveDeny) -> Self {
        Self::Deny(value)
    }
}
#[doc = "`EmptyRequestParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct EmptyRequestParams {
    pub session_id: ::std::string::String,
}
#[doc = "`EmptyResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct EmptyResult(pub ::serde_json::Map<::std::string::String, ::serde_json::Value>);
impl ::std::ops::Deref for EmptyResult {
    type Target = ::serde_json::Map<::std::string::String, ::serde_json::Value>;
    fn deref(&self) -> &::serde_json::Map<::std::string::String, ::serde_json::Value> {
        &self.0
    }
}
impl ::std::convert::From<EmptyResult>
    for ::serde_json::Map<::std::string::String, ::serde_json::Value>
{
    fn from(value: EmptyResult) -> Self {
        value.0
    }
}
impl ::std::convert::From<::serde_json::Map<::std::string::String, ::serde_json::Value>>
    for EmptyResult
{
    fn from(value: ::serde_json::Map<::std::string::String, ::serde_json::Value>) -> Self {
        Self(value)
    }
}
#[doc = "Session-level error event (``tui_gateway/session_registry.py`` and pre-turn refusals)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ErrorPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub code: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_surface: ::std::option::Option<ErrorSurface>,
    pub message: ::std::string::String,
}
#[doc = "``agent/error_surface.py::_surface`` — advisory {layer, code, retryable} (+ identity, + auth hint,\n+ ``resets_at`` epoch seconds when the provider named when its limit lifts, + ``usage_limit`` on a\nusage-window plan's limit, or ``org_id`` and an external ``billing_url`` on ``free_plan_limit``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ErrorSurface {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub billing_url: ::std::option::Option<::std::string::String>,
    pub code: ::std::string::String,
    pub layer: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub org_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resets_at: ::std::option::Option<f64>,
    pub retryable: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage_limit: ::std::option::Option<UsageLimit>,
}
#[doc = "`ExecId`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct ExecId(::std::string::String);
impl ::std::ops::Deref for ExecId {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<ExecId> for ::std::string::String {
    fn from(value: ExecId) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for ExecId {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 64usize {
            return Err("longer than 64 characters".into());
        }
        if value.chars().count() < 1usize {
            return Err("shorter than 1 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for ExecId {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ExecId {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for ExecId {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`ExecutionState`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ExecutionState {
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "waiting")]
    Waiting,
    #[serde(rename = "unknown")]
    Unknown,
    #[serde(rename = "terminal")]
    Terminal,
}
impl ::std::fmt::Display for ExecutionState {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Idle => f.write_str("idle"),
            Self::Running => f.write_str("running"),
            Self::Waiting => f.write_str("waiting"),
            Self::Unknown => f.write_str("unknown"),
            Self::Terminal => f.write_str("terminal"),
        }
    }
}
impl ::std::str::FromStr for ExecutionState {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "idle" => Ok(Self::Idle),
            "running" => Ok(Self::Running),
            "waiting" => Ok(Self::Waiting),
            "unknown" => Ok(Self::Unknown),
            "terminal" => Ok(Self::Terminal),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ExecutionState {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ExecutionState {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ExpectedRevision`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct ExpectedRevision(::std::string::String);
impl ::std::ops::Deref for ExpectedRevision {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<ExpectedRevision> for ::std::string::String {
    fn from(value: ExpectedRevision) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for ExpectedRevision {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        static PATTERN: ::std::sync::LazyLock<::regress::Regex> =
            ::std::sync::LazyLock::new(|| {
                ::regress::Regex::new("^[0-7][0-9A-HJKMNP-TV-Z]{25}$").unwrap()
            });
        if PATTERN.find(value).is_none() {
            return Err("doesn't match pattern \"^[0-7][0-9A-HJKMNP-TV-Z]{25}$\"".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for ExpectedRevision {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ExpectedRevision {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for ExpectedRevision {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "``agent.subagents.background.failed_delegations_for_session`` row: one failed task of an async delegation."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct FailedDelegation {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub completed_at: ::std::option::Option<f64>,
    pub delegation_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub dispatched_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub goal: ::std::string::String,
    pub status: ::std::string::String,
    #[serde(default)]
    pub task_index: i64,
}
#[doc = "``path`` when the file is gateway-visible, else ``data_url`` carries the bytes; ``name`` labels\nan uploaded file."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct FileAttachParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub data_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub path: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub staged_upload: ::std::option::Option<StagedFileUpload>,
}
#[doc = "`FileAttachResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct FileAttachResult {
    pub attached: bool,
    pub name: ::std::string::String,
    pub path: ::std::string::String,
    pub ref_path: ::std::string::String,
    pub ref_text: ::std::string::String,
    pub uploaded: bool,
}
#[doc = "``hermes_cli/foreign_sessions_browser.py::list_foreign_sessions`` — ``id`` is an opaque\nhandle, never a path."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ForeignSessionRow {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub excerpt: ::std::string::String,
    pub id: ::std::string::String,
    pub label: ::std::string::String,
    pub mtime: f64,
    pub source: ForeignSource,
    #[serde(default)]
    pub title: ::std::string::String,
    #[serde(default)]
    pub turn_count: i64,
}
#[doc = "`ForeignSource`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ForeignSource {
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "codex")]
    Codex,
}
impl ::std::fmt::Display for ForeignSource {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Claude => f.write_str("claude"),
            Self::Codex => f.write_str("codex"),
        }
    }
}
impl ::std::str::FromStr for ForeignSource {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "claude" => Ok(Self::Claude),
            "codex" => Ok(Self::Codex),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ForeignSource {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ForeignSource {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ForeignTurn`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ForeignTurn {
    pub content: ::std::string::String,
    pub role: ::std::string::String,
}
#[doc = "`Frames`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Frames {
    Variant0(::std::vec::Vec<::std::vec::Vec<::std::vec::Vec<::std::vec::Vec<i64>>>>),
    Variant1(::std::vec::Vec<::std::string::String>),
    Variant2,
}
impl ::std::default::Default for Frames {
    fn default() -> Self {
        Frames::Variant2
    }
}
impl ::std::convert::From<::std::vec::Vec<::std::vec::Vec<::std::vec::Vec<::std::vec::Vec<i64>>>>>
    for Frames
{
    fn from(
        value: ::std::vec::Vec<::std::vec::Vec<::std::vec::Vec<::std::vec::Vec<i64>>>>,
    ) -> Self {
        Self::Variant0(value)
    }
}
impl ::std::convert::From<::std::vec::Vec<::std::string::String>> for Frames {
    fn from(value: ::std::vec::Vec<::std::string::String>) -> Self {
        Self::Variant1(value)
    }
}
#[doc = "`FreeTierAckNoticeResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct FreeTierAckNoticeResult {
    pub acked: bool,
}
#[doc = "``hermes_cli/anon_challenge.py::BrowserChallenge.as_payload``: the ``free_tier.challenge``\nevent, and ``free_tier.status``'s ``challenge`` field for a client that connected after it."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct FreeTierChallengePayload {
    #[serde(default)]
    pub attempt: i64,
    pub expires_in: i64,
    pub message: ::std::string::String,
    pub required: bool,
    #[serde(rename = "type")]
    pub type_: ::std::string::String,
    pub url: ::std::string::String,
}
#[doc = "`FreeTierChallengeResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct FreeTierChallengeResult {
    pub accepted: bool,
}
#[doc = "`FreeTierChallengeResultParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct FreeTierChallengeResultParams {
    #[serde(default)]
    pub attempt: i64,
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub url: ::std::string::String,
}
#[doc = "`FreeTierClaimNudgeParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct FreeTierClaimNudgeParams {
    #[serde(default = "defaults::free_tier_claim_nudge_params_kind")]
    pub kind: Kind,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for FreeTierClaimNudgeParams {
    fn default() -> Self {
        Self {
            kind: defaults::free_tier_claim_nudge_params_kind(),
            profile: Default::default(),
        }
    }
}
#[doc = "`FreeTierClaimNudgeResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct FreeTierClaimNudgeResult {
    pub claimed: bool,
}
#[doc = "`FreeTierProvisionResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct FreeTierProvisionResult {
    pub enabled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_code: ::std::option::Option<::std::string::String>,
    pub has_guest: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub retry_after: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub retryable: ::std::option::Option<bool>,
}
#[doc = "``available`` = an identity exists AND the tier is on; whether inference runs on it is\n``setup.runtime_check.free_tier_route``'s question."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct FreeTierStatusResult {
    pub available: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub challenge: ::std::option::Option<FreeTierChallengePayload>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub connector_nudge_due_in: ::std::option::Option<i64>,
    pub enabled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_code: ::std::option::Option<::std::string::String>,
    pub has_guest: bool,
    pub label: ::std::string::String,
    pub model: ::std::string::String,
    pub notice_pending: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub nudge_due_in: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub retry_after: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub retryable: ::std::option::Option<bool>,
}
#[doc = "`GatewayCapabilitiesResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GatewayCapabilitiesResult {
    pub per_session_exclusive_submit: bool,
    #[serde(default)]
    pub resumed_handshake: bool,
}
#[doc = "``tui_gateway/entry.py`` (stdio) / ``tui_gateway/ws.py`` (WebSocket) first frame."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GatewayReadyPayload {
    pub change_events: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub heartbeat: ::std::option::Option<bool>,
    pub replay_epoch: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resumed_handshake: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_authority: ::std::option::Option<bool>,
    pub skin: SkinPayload,
    #[serde(default)]
    pub skin_etag: ::std::string::String,
}
#[doc = "``hermes_cli/goals.py::GoalContract.to_dict``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct GoalContractSnapshot {
    #[serde(default)]
    pub boundaries: ::std::string::String,
    #[serde(default)]
    pub constraints: ::std::string::String,
    #[serde(default)]
    pub outcome: ::std::string::String,
    #[serde(default)]
    pub stop_when: ::std::string::String,
    #[serde(default)]
    pub verification: ::std::string::String,
}
#[doc = "`GoalGateSnapshot`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GoalGateSnapshot {
    pub attempts: i64,
    pub command: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_exit_code: ::std::option::Option<i64>,
    pub max_retries: i64,
    pub timeout_seconds: i64,
}
#[doc = "``methods_session_control.py::_safe_goal_snapshot`` — the frontend-safe GoalState subset."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GoalSnapshot {
    pub contract: GoalContractSnapshot,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub created_at: ::std::option::Option<f64>,
    pub gates: ::std::vec::Vec<GoalGateSnapshot>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_verdict: ::std::option::Option<::std::string::String>,
    pub max_turns: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paused_reason: ::std::option::Option<::std::string::String>,
    pub status: ::std::string::String,
    pub subgoals: ::std::vec::Vec<::std::string::String>,
    pub title: ::std::string::String,
    pub turns_used: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub updated_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub wait_barrier: ::std::option::Option<GoalSnapshotWaitBarrier>,
}
#[doc = "`GoalSnapshotWaitBarrier`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum GoalSnapshotWaitBarrier {
    Until(WaitBarrierUntil),
    Target(WaitBarrierTarget),
}
impl ::std::convert::From<WaitBarrierUntil> for GoalSnapshotWaitBarrier {
    fn from(value: WaitBarrierUntil) -> Self {
        Self::Until(value)
    }
}
impl ::std::convert::From<WaitBarrierTarget> for GoalSnapshotWaitBarrier {
    fn from(value: WaitBarrierTarget) -> Self {
        Self::Target(value)
    }
}
#[doc = "`Grant`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct Grant(::std::string::String);
impl ::std::ops::Deref for Grant {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<Grant> for ::std::string::String {
    fn from(value: Grant) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for Grant {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 200usize {
            return Err("longer than 200 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for Grant {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Grant {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for Grant {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`GroupsApproveParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsApproveParams {
    pub choice: ApprovalChoice,
    pub execution_generation: i64,
    pub member_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub request_id: ::std::string::String,
    pub room_id: ::std::string::String,
    pub task_id: ::std::string::String,
}
#[doc = "``result`` is the local ``approval.respond`` answer or the peer's run-action receipt."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsApproveResult {
    #[serde(default = "defaults::default_bool::<true>")]
    pub approved: bool,
    pub result: ::serde_json::Map<::std::string::String, ::serde_json::Value>,
}
#[doc = "`GroupsAttachmentDownloadParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsAttachmentDownloadParams {
    pub attachment_id: ::std::string::String,
    pub event_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
}
#[doc = "`GroupsAttachmentUploadParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsAttachmentUploadParams {
    pub data_base64: ::std::string::String,
    pub kind: ::std::string::String,
    pub mime: ::std::string::String,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
    pub upload_id: ::std::string::String,
}
#[doc = "`GroupsCapabilitiesParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct GroupsCapabilitiesParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`GroupsCapabilitiesResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsCapabilitiesResult {
    pub authority_gateway_id: ::std::string::String,
    pub driver: bool,
    pub features: ::std::vec::Vec<::std::string::String>,
    pub max_log_limit: i64,
    pub methods: ::std::vec::Vec<::std::string::String>,
    pub persistent_process: bool,
    pub protocol_version: i64,
    pub room_link: RoomLinkStatus,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub seatable_profiles: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "``change_watcher._groups_changed_payload``: the rooms whose log, tasks or live status moved; absent\nwhen something process-wide moved (every open room re-reads). ``broadcast_id`` names one broadcast: the\nsame frame reaches a window once per open socket, and a copy needs no second read."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct GroupsChangedPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub broadcast_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub room_ids: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "`GroupsContextParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsContextParams {
    pub event_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub lead_member_id: ::std::option::Option<::std::string::String>,
    pub notes: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub purpose: ::std::string::String,
    pub room_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub routing: ::std::option::Option<GroupsContextParamsRouting>,
}
#[doc = "`GroupsContextParamsRouting`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum GroupsContextParamsRouting {
    #[serde(rename = "everyone")]
    Everyone,
    #[serde(rename = "lead")]
    Lead,
    #[serde(rename = "auto")]
    Auto,
}
impl ::std::fmt::Display for GroupsContextParamsRouting {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Everyone => f.write_str("everyone"),
            Self::Lead => f.write_str("lead"),
            Self::Auto => f.write_str("auto"),
        }
    }
}
impl ::std::str::FromStr for GroupsContextParamsRouting {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "everyone" => Ok(Self::Everyone),
            "lead" => Ok(Self::Lead),
            "auto" => Ok(Self::Auto),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for GroupsContextParamsRouting {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for GroupsContextParamsRouting {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`GroupsContextResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsContextResult {
    pub context: RoomContext,
    pub event: RoomEvent,
}
#[doc = "`GroupsContinueParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsContinueParams {
    pub discussion_event_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
}
#[doc = "`GroupsContinueResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsContinueResult {
    #[serde(default = "defaults::default_bool::<true>")]
    pub continued: bool,
    pub event: RoomEvent,
}
#[doc = "`GroupsCreateParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsCreateParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub authority_gateway_id: ::std::option::Option<::std::string::String>,
    pub members: ::std::vec::Vec<RoomMemberInput>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
}
#[doc = "`GroupsCreateResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsCreateResult {
    pub room: Room,
}
#[doc = "`GroupsDemoteParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsDemoteParams {
    pub observed_epoch: i64,
    pub observed_gateway_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
}
#[doc = "`GroupsDemoteResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsDemoteResult {
    pub authority_epoch: i64,
    pub authority_gateway_id: ::std::string::String,
    pub idempotent: bool,
    pub room_id: ::std::string::String,
}
#[doc = "`GroupsDisbandParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsDisbandParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cancel_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
}
#[doc = "`GroupsDisbandResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsDisbandResult {
    pub tombstone: RoomTombstone,
}
#[doc = "`GroupsDiscardParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsDiscardParams {
    pub execution_generation: i64,
    pub member_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
    pub task_id: ::std::string::String,
}
#[doc = "`GroupsDiscardResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsDiscardResult {
    #[serde(default = "defaults::default_bool::<true>")]
    pub discarded: bool,
    pub task: RoomTaskReceipt,
}
#[doc = "`GroupsListParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct GroupsListParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub include_disbanded: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub limit: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub offset: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`GroupsListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsListResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub next_offset: ::std::option::Option<i64>,
    pub rooms: ::std::vec::Vec<Room>,
}
#[doc = "`GroupsLogParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsLogParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub include_disbanded: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub limit: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub since_seq: ::std::option::Option<i64>,
}
#[doc = "``gateway/hosted_rooms.py::read_events`` page — also the ``page`` ``groups.replicate`` ingests."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsLogResult {
    pub authority: RoomAuthority,
    pub cursor: i64,
    pub events: ::std::vec::Vec<RoomEvent>,
    pub has_more: bool,
    pub latest_seq: i64,
}
#[doc = "`GroupsMembersUpdateParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsMembersUpdateParams {
    pub event_id: ::std::string::String,
    pub expected_revision: i64,
    pub members: ::std::vec::Vec<RoomMemberInput>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
}
#[doc = "`GroupsPeerInviteParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct GroupsPeerInviteParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub authority_epoch: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub authority_gateway_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub grant_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub home_install_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub member_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub room_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status_ttl_seconds: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ttl_seconds: ::std::option::Option<f64>,
}
#[doc = "`GroupsPeerInviteResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsPeerInviteResult {
    pub catalog: RoomLinkCatalog,
    pub endpoint: RoomLinkEndpoint,
    pub grant: ::std::string::String,
    pub target_profile: ::std::string::String,
}
#[doc = "`GroupsPeerRegisterParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsPeerRegisterParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cancellation_scope_id: ::std::option::Option<::std::string::String>,
    pub catalog: ::serde_json::Map<::std::string::String, ::serde_json::Value>,
    pub grant: ::std::string::String,
    pub member_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
    pub target_profile: ::std::string::String,
    pub target_url: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub trace_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`GroupsPeerRegisterResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsPeerRegisterResult {
    pub mode: ::std::string::String,
    #[serde(default = "defaults::default_bool::<true>")]
    pub registered: bool,
    pub target_install_id: ::std::string::String,
    pub target_profile: ::std::string::String,
    pub transport_security: ::std::string::String,
}
#[doc = "`GroupsPeerRevokeParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsPeerRevokeParams {
    pub grant: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`GroupsPeerRevokeResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsPeerRevokeResult {
    #[serde(default = "defaults::default_bool::<true>")]
    pub revoked: bool,
}
impl ::std::default::Default for GroupsPeerRevokeResult {
    fn default() -> Self {
        Self {
            revoked: defaults::default_bool::<true>(),
        }
    }
}
#[doc = "`GroupsPromoteParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsPromoteParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub confirm: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
}
#[doc = "`GroupsPromoteResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsPromoteResult {
    pub authority_epoch: i64,
    pub authority_gateway_id: ::std::string::String,
    pub claim_seq: i64,
    pub latest_seq: i64,
    pub previous_epoch: i64,
    pub previous_gateway_id: ::std::string::String,
    pub room_id: ::std::string::String,
}
#[doc = "`GroupsRenameParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsRenameParams {
    pub event_id: ::std::string::String,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
}
#[doc = "`GroupsRenameResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsRenameResult {
    pub room: Room,
}
#[doc = "`GroupsReplicaStateParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsReplicaStateParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
}
#[doc = "`GroupsReplicaStateResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsReplicaStateResult {
    pub authority: RoomAuthority,
    pub created_at: f64,
    pub event_bytes: i64,
    pub last_seq: i64,
    pub latest_seq: i64,
    pub members: ::std::vec::Vec<RoomMember>,
    pub name: ::std::string::String,
    pub room_id: ::std::string::String,
    pub updated_at: f64,
}
#[doc = "`GroupsReplicateParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsReplicateParams {
    pub members: ::std::vec::Vec<RoomMemberInput>,
    pub page: ::serde_json::Map<::std::string::String, ::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
    pub room_name: ::std::string::String,
}
#[doc = "`GroupsReplicateResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsReplicateResult {
    pub authority: RoomAuthority,
    pub caught_up: bool,
    pub ingested: i64,
    pub room_id: ::std::string::String,
    pub stored_seq: i64,
}
#[doc = "`GroupsRetryParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsRetryParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub execution_generation: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub member_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
    pub task_id: ::std::string::String,
}
#[doc = "`GroupsRetryResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsRetryResult {
    #[serde(default = "defaults::default_bool::<true>")]
    pub retried: bool,
    pub task: RoomTaskReceipt,
}
#[doc = "`GroupsSendParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsSendParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub event_id: ::std::option::Option<::std::string::String>,
    pub payload: ::serde_json::Map<::std::string::String, ::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
}
#[doc = "`GroupsSendResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsSendResult {
    #[serde(default = "defaults::default_bool::<true>")]
    pub accepted: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub client_event_id: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::default_bool::<true>")]
    pub driver_started: bool,
    pub event: RoomEvent,
}
#[doc = "`GroupsStateParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsStateParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub include_disbanded: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
}
#[doc = "``change_events``: this backend broadcasts ``groups.changed`` when the room moves, so a client's poll is\nonly a backstop (absent on older backends: keep polling at the old rate)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsStateResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub change_events: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context: ::std::option::Option<RoomContext>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub driver_status: ::std::option::Option<RoomDriverStatus>,
    pub room: Room,
}
#[doc = "`GroupsStopParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsStopParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cancel_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub room_id: ::std::string::String,
}
#[doc = "`GroupsStopResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GroupsStopResult {
    pub cancelled: i64,
}
#[doc = "`HandoffFailParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct HandoffFailParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "``failed`` false when the watcher already claimed the row; ``state`` is what it is now."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct HandoffFailResult {
    pub failed: bool,
    pub state: ::std::string::String,
}
#[doc = "`HandoffRequestParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct HandoffRequestParams {
    pub platform: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`HandoffRequestResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct HandoffRequestResult {
    pub home_name: ::std::string::String,
    pub platform: ::std::string::String,
    pub queued: bool,
    pub session_key: ::std::string::String,
}
#[doc = "``state`` is pending | running | completed | failed, or '' when nothing was requested."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct HandoffStateResult {
    pub error: ::std::string::String,
    pub platform: ::std::string::String,
    pub state: ::std::string::String,
}
#[doc = "`HeartbeatSnapshot`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct HeartbeatSnapshot {
    pub created_at: f64,
    pub fire_count: i64,
    pub interval_seconds: i64,
    pub last_fired_at: f64,
    pub prompt: ::std::string::String,
    pub status: ::std::string::String,
}
#[doc = "`Home`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct Home(::std::string::String);
impl ::std::ops::Deref for Home {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<Home> for ::std::string::String {
    fn from(value: Home) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for Home {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 512usize {
            return Err("longer than 512 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for Home {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Home {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for Home {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`Hostname`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct Hostname(::std::string::String);
impl ::std::ops::Deref for Hostname {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<Hostname> for ::std::string::String {
    fn from(value: Hostname) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for Hostname {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 512usize {
            return Err("longer than 512 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for Hostname {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Hostname {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for Hostname {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`I18nCatalogParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct I18nCatalogParams {
    pub lang: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::i18n_catalog_params_surface")]
    pub surface: LocaleSurface,
}
#[doc = "``messages`` is ONLY the pack + user-overlay layer for that surface (flat dotted keys); the\nclient merges it over its bundled ``en``/``<lang>``. ``lang`` is the canonical id the request\nresolved to (``pt-BR`` → ``pt-br``; an unknown id resolves to ``en`` with an empty layer)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct I18nCatalogResult {
    pub lang: ::std::string::String,
    pub messages: ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    pub surface: LocaleSurface,
}
#[doc = "`I18nLanguagesResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct I18nLanguagesResult {
    pub languages: ::std::vec::Vec<LanguageOption>,
}
#[doc = "``content_base64`` (or the ``data`` alias) carries the bytes; ``filename`` / ``ext`` only hint\nthe extension — magic bytes decide."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ImageAttachBytesParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub content_base64: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub data: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ext: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub filename: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`ImageAttachParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ImageAttachParams {
    pub path: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`ImageDetachParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ImageDetachParams {
    pub path: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`ImageDetachResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ImageDetachResult {
    pub count: i64,
    pub detached: bool,
}
#[doc = "`ImageGenerateParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ImageGenerateParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub aspect_ratio: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub max_bytes: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub probe: ::std::option::Option<::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub prompt: ::std::option::Option<::std::string::String>,
}
#[doc = "``probe`` answers ``{available}`` alone; ``image_data`` (data URL) is omitted when the\ndownload failed or exceeded ``max_bytes`` so callers fall back to ``image``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ImageGenerateResult {
    pub available: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub image: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub image_data: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub success: ::std::option::Option<bool>,
}
#[doc = "`ImageRenderParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ImageRenderParams {
    pub cols: i64,
    #[serde(default)]
    pub graphics: bool,
    pub path: ::std::string::String,
    pub rows: i64,
    #[serde(default = "defaults::image_render_params_terminal")]
    pub terminal: Terminal,
}
#[doc = "``mode`` follows ``display.inline_images``. ``kitty``: write ``transmit`` once, then paint\n``placeholder`` rows in ``color``. ``unicode``: paint ``cells`` (``[tr,tg,tb,ta, br,bg,bb,ba]``)\nas half-blocks. ``off``: inline images are disabled or the file is not a readable image."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ImageRenderResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cells: ::std::option::Option<::std::vec::Vec<::std::vec::Vec<::std::vec::Vec<i64>>>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub color: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cols: ::std::option::Option<i64>,
    pub mode: ImageRenderResultMode,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub placeholder: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rows: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub transmit: ::std::option::Option<::std::string::String>,
}
#[doc = "`ImageRenderResultMode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ImageRenderResultMode {
    #[serde(rename = "kitty")]
    Kitty,
    #[serde(rename = "unicode")]
    Unicode,
    #[serde(rename = "off")]
    Off,
}
impl ::std::fmt::Display for ImageRenderResultMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Kitty => f.write_str("kitty"),
            Self::Unicode => f.write_str("unicode"),
            Self::Off => f.write_str("off"),
        }
    }
}
impl ::std::str::FromStr for ImageRenderResultMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "kitty" => Ok(Self::Kitty),
            "unicode" => Ok(Self::Unicode),
            "off" => Ok(Self::Off),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ImageRenderResultMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ImageRenderResultMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "A scheduled job's finished (or still running) run session filed into the profile's Inbox."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct InboxItem {
    pub delivered_at: f64,
    pub job_id: ::std::string::String,
    pub job_name: ::std::string::String,
    pub preview: ::std::string::String,
    pub running: bool,
    pub session_id: ::std::string::String,
    pub unread: bool,
}
#[doc = "`InboxListParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct InboxListParams {
    #[serde(default = "defaults::default_u64::<i64, 50>")]
    pub limit: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for InboxListParams {
    fn default() -> Self {
        Self {
            limit: defaults::default_u64::<i64, 50>(),
            profile: Default::default(),
        }
    }
}
#[doc = "`InboxListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct InboxListResult {
    pub items: ::std::vec::Vec<InboxItem>,
    pub unread_count: i64,
}
#[doc = "`InboxReadParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct InboxReadParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::default_bool::<true>")]
    pub read: bool,
    pub session_id: ::std::string::String,
}
#[doc = "`InboxReadResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct InboxReadResult {
    pub session_id: ::std::string::String,
    pub unread: bool,
}
#[doc = "`IncludeDisabled`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum IncludeDisabled {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for IncludeDisabled {
    fn default() -> Self {
        IncludeDisabled::Null
    }
}
impl ::std::convert::From<bool> for IncludeDisabled {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "`IncludeSessions`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum IncludeSessions {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for IncludeSessions {
    fn default() -> Self {
        IncludeSessions::Null
    }
}
impl ::std::convert::From<bool> for IncludeSessions {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "``session_auto_continue._inflight_snapshot``: the live (or retained failed) turn a reconnecting\nclient rebuilds its bubbles from."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct InflightTurn {
    #[serde(default)]
    pub assistant: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub correction_offsets: ::std::option::Option<::std::vec::Vec<i64>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub corrections: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_kind: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_metadata:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_surface:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub recoverable: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub streaming: bool,
    #[serde(default)]
    pub user: ::std::string::String,
}
#[doc = "`InputDetectDropParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct InputDetectDropParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
}
#[doc = "``matched: false`` alone when the text is not a drop; an image drop is queued immediately\n(``is_image`` + ``count``), a file drop only yields the ``text`` to insert."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct InputDetectDropResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub count: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub height: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub is_image: ::std::option::Option<bool>,
    pub matched: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub path: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub token_estimate: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub width: ::std::option::Option<i64>,
}
#[doc = "`InsightsGetParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct InsightsGetParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub days: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`InsightsGetResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct InsightsGetResult {
    pub days: i64,
    pub messages: i64,
    pub sessions: i64,
}
#[doc = "The slow steps of an install, as ids; the desktop catalog card words them in its own language."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum InstallPhase {
    #[serde(rename = "downloading")]
    Downloading,
    #[serde(rename = "python_packages")]
    PythonPackages,
    #[serde(rename = "loading_tools")]
    LoadingTools,
}
impl ::std::fmt::Display for InstallPhase {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Downloading => f.write_str("downloading"),
            Self::PythonPackages => f.write_str("python_packages"),
            Self::LoadingTools => f.write_str("loading_tools"),
        }
    }
}
impl ::std::str::FromStr for InstallPhase {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "downloading" => Ok(Self::Downloading),
            "python_packages" => Ok(Self::PythonPackages),
            "loading_tools" => Ok(Self::LoadingTools),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for InstallPhase {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for InstallPhase {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`InterruptStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum InterruptStatus {
    #[serde(rename = "interrupted")]
    Interrupted,
    #[serde(rename = "not_interrupted")]
    NotInterrupted,
}
impl ::std::fmt::Display for InterruptStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Interrupted => f.write_str("interrupted"),
            Self::NotInterrupted => f.write_str("not_interrupted"),
        }
    }
}
impl ::std::str::FromStr for InterruptStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "interrupted" => Ok(Self::Interrupted),
            "not_interrupted" => Ok(Self::NotInterrupted),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for InterruptStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for InterruptStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`KanbanRunParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct KanbanRunParams {
    pub board: ::std::string::String,
    pub claim_lock: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub db: ::std::option::Option<::std::string::String>,
    pub run_id: i64,
    pub task_id: ::std::string::String,
}
#[doc = "`KanbanRunResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct KanbanRunResult {
    pub receipt: AdmissionStatus,
    pub session_id: ::std::string::String,
}
#[doc = "`Kind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Kind {
    #[serde(rename = "trial")]
    Trial,
    #[serde(rename = "connector")]
    Connector,
}
impl ::std::fmt::Display for Kind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Trial => f.write_str("trial"),
            Self::Connector => f.write_str("connector"),
        }
    }
}
impl ::std::str::FromStr for Kind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "trial" => Ok(Self::Trial),
            "connector" => Ok(Self::Connector),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Kind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Kind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::default::Default for Kind {
    fn default() -> Self {
        Kind::Trial
    }
}
#[doc = "``agent.i18n_languages.language_options`` row. ``source`` is ``bundled``, ``overlay`` or\n``plugin:<name>`` — the highest layer that supplies the language. ``surfaces`` are the surfaces some\nlayer has strings for; a renderer leaves out a language it does not bundle and that lacks its surface,\nsince picking it would only show English."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct LanguageOption {
    pub endonym: ::std::string::String,
    pub id: ::std::string::String,
    pub rtl: bool,
    pub source: ::std::string::String,
    pub surfaces: ::std::vec::Vec<LocaleSurface>,
}
#[doc = "`LastActive`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum LastActive {
    Number(f64),
    Integer(i64),
}
impl ::std::default::Default for LastActive {
    fn default() -> Self {
        LastActive::Number(0_f64)
    }
}
impl ::std::fmt::Display for LastActive {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match self {
            Self::Number(x) => x.fmt(f),
            Self::Integer(x) => x.fmt(f),
        }
    }
}
impl ::std::str::FromStr for LastActive {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if let Ok(v) = value.parse() {
            Ok(Self::Number(v))
        } else if let Ok(v) = value.parse() {
            Ok(Self::Integer(v))
        } else {
            Err("string conversion failed for all variants".into())
        }
    }
}
impl ::std::convert::TryFrom<&str> for LastActive {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for LastActive {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::From<f64> for LastActive {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}
impl ::std::convert::From<i64> for LastActive {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}
#[doc = "`LaunchMode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum LaunchMode {
    #[serde(rename = "last_used")]
    LastUsed,
    #[serde(rename = "primary")]
    Primary,
    #[serde(rename = "unknown")]
    Unknown,
}
impl ::std::fmt::Display for LaunchMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::LastUsed => f.write_str("last_used"),
            Self::Primary => f.write_str("primary"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}
impl ::std::str::FromStr for LaunchMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "last_used" => Ok(Self::LastUsed),
            "primary" => Ok(Self::Primary),
            "unknown" => Ok(Self::Unknown),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for LaunchMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for LaunchMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::default::Default for LaunchMode {
    fn default() -> Self {
        LaunchMode::Unknown
    }
}
#[doc = "`LearningAxis`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct LearningAxis {
    pub end: ::std::string::String,
    pub start: ::std::string::String,
}
#[doc = "`LearningBucketRow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct LearningBucketRow {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub category: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub color: ::std::option::Option<::std::string::String>,
    pub date: ::std::string::String,
    pub index: i64,
    pub label: ::std::string::String,
    pub memories: i64,
    pub nodes: ::std::vec::Vec<LearningNodeRow>,
    pub skills: i64,
    pub total: i64,
}
#[doc = "`LearningDetailResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct LearningDetailResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub content: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub kind: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub label: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    pub ok: bool,
}
#[doc = "`LearningEditParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct LearningEditParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub content: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub id: ::std::option::Option<::std::string::String>,
}
#[doc = "``agent.learning_graph_render.render_graph`` projection; ``grid`` rows are lists of\n``[text, styleKey, alpha?, hexOverride?]`` runs."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct LearningFrame {
    pub date: ::std::string::String,
    pub grid: ::std::vec::Vec<::std::vec::Vec<::serde_json::Value>>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub labels: ::std::vec::Vec<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    pub reveal: f64,
    pub visible: i64,
}
#[doc = "`LearningFramesParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct LearningFramesParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cols: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub frames: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rows: ::std::option::Option<i64>,
}
#[doc = "`LearningFramesResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct LearningFramesResult {
    pub axis: LearningAxis,
    pub buckets: ::std::vec::Vec<LearningBucketRow>,
    pub categories: ::std::vec::Vec<LearningLegendItem>,
    pub cols: i64,
    pub count: i64,
    pub frames: ::std::vec::Vec<LearningFrame>,
    pub legend: ::std::vec::Vec<LearningLegendItem>,
    pub rows: i64,
    pub summary: ::std::vec::Vec<::std::string::String>,
}
#[doc = "`LearningLegendItem`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct LearningLegendItem {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub color: ::std::option::Option<::std::string::String>,
    pub glyph: ::std::string::String,
    pub label: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub style: ::std::option::Option<::std::string::String>,
}
#[doc = "``agent.learning_mutations`` — ``ok: false`` carries the reason in ``message``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct LearningMutationResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    pub ok: bool,
}
#[doc = "`LearningNodeParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct LearningNodeParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub id: ::std::option::Option<::std::string::String>,
}
#[doc = "`LearningNodeRow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct LearningNodeRow {
    pub body: ::std::string::String,
    #[serde(rename = "fullLabel")]
    pub full_label: ::std::string::String,
    pub glyph: ::std::string::String,
    pub id: ::std::string::String,
    pub label: ::std::string::String,
    pub meta: ::std::string::String,
    pub style: ::std::string::String,
}
#[doc = "`LeaseHolder`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum LeaseHolder {
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "human")]
    Human,
}
impl ::std::fmt::Display for LeaseHolder {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Agent => f.write_str("agent"),
            Self::Human => f.write_str("human"),
        }
    }
}
impl ::std::str::FromStr for LeaseHolder {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "agent" => Ok(Self::Agent),
            "human" => Ok(Self::Human),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for LeaseHolder {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for LeaseHolder {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`LegacyPluginRow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct LegacyPluginRow {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub commands: ::std::option::Option<i64>,
    pub enabled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub hooks: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub key: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tools: ::std::option::Option<i64>,
    pub version: ::std::string::String,
}
#[doc = "`LiveSessionStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum LiveSessionStatus {
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "starting")]
    Starting,
    #[serde(rename = "waiting")]
    Waiting,
    #[serde(rename = "working")]
    Working,
    #[serde(rename = "streaming")]
    Streaming,
    #[serde(rename = "resuming")]
    Resuming,
}
impl ::std::fmt::Display for LiveSessionStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Idle => f.write_str("idle"),
            Self::Starting => f.write_str("starting"),
            Self::Waiting => f.write_str("waiting"),
            Self::Working => f.write_str("working"),
            Self::Streaming => f.write_str("streaming"),
            Self::Resuming => f.write_str("resuming"),
        }
    }
}
impl ::std::str::FromStr for LiveSessionStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "idle" => Ok(Self::Idle),
            "starting" => Ok(Self::Starting),
            "waiting" => Ok(Self::Waiting),
            "working" => Ok(Self::Working),
            "streaming" => Ok(Self::Streaming),
            "resuming" => Ok(Self::Resuming),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for LiveSessionStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for LiveSessionStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Needs a ``template`` or ``instructions`` / ``input``; a live ``session_id`` lends its model."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct LlmOneshotParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub input: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub instructions: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub max_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub task: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub temperature: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub template: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub variables:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
}
#[doc = "`LlmOneshotResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct LlmOneshotResult {
    pub text: ::std::string::String,
}
#[doc = "`LocaleSurface`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum LocaleSurface {
    #[serde(rename = "core")]
    Core,
    #[serde(rename = "tui")]
    Tui,
    #[serde(rename = "desktop")]
    Desktop,
}
impl ::std::fmt::Display for LocaleSurface {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Core => f.write_str("core"),
            Self::Tui => f.write_str("tui"),
            Self::Desktop => f.write_str("desktop"),
        }
    }
}
impl ::std::str::FromStr for LocaleSurface {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "core" => Ok(Self::Core),
            "tui" => Ok(Self::Tui),
            "desktop" => Ok(Self::Desktop),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for LocaleSurface {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for LocaleSurface {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``_safe_loop_snapshot`` — persisted LoopState fields, never its route."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct LoopSnapshot {
    pub awaiting_response: bool,
    pub created_at: f64,
    pub current_delay: f64,
    pub deferred_by_goal: bool,
    pub interval_seconds: f64,
    pub last_fired_at: f64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_stop_reason: ::std::option::Option<::std::string::String>,
    pub max_ticks: i64,
    pub mode: ::std::string::String,
    pub next_due_at: f64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paused_reason: ::std::option::Option<::std::string::String>,
    pub prompt: ::std::string::String,
    pub status: ::std::string::String,
    pub ticks_fired: i64,
    pub times: i64,
    pub until: ::std::string::String,
}
#[doc = "``machine_kind`` is ``Spark``, ``Mac``, ``PC`` or ``computer``. ``nvidia_platform`` is\n``products.nvidia_platform()``: ``rtx_spark``, ``dgx_spark``, ``discrete`` or null. ``locale`` is the OS\naccount's first UI language, null when the OS has none."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct MachineFactsResult {
    pub has_nvidia_gpu: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub locale: ::std::option::Option<::std::string::String>,
    pub machine: MachineInfo,
    pub machine_kind: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub nvidia_platform: ::std::option::Option<MachineFactsResultNvidiaPlatform>,
}
#[doc = "`MachineFactsResultNvidiaPlatform`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum MachineFactsResultNvidiaPlatform {
    #[serde(rename = "rtx_spark")]
    RtxSpark,
    #[serde(rename = "dgx_spark")]
    DgxSpark,
    #[serde(rename = "discrete")]
    Discrete,
}
impl ::std::fmt::Display for MachineFactsResultNvidiaPlatform {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::RtxSpark => f.write_str("rtx_spark"),
            Self::DgxSpark => f.write_str("dgx_spark"),
            Self::Discrete => f.write_str("discrete"),
        }
    }
}
impl ::std::str::FromStr for MachineFactsResultNvidiaPlatform {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "rtx_spark" => Ok(Self::RtxSpark),
            "dgx_spark" => Ok(Self::DgxSpark),
            "discrete" => Ok(Self::Discrete),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for MachineFactsResultNvidiaPlatform {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for MachineFactsResultNvidiaPlatform {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Measured hardware; a key that was not measured is absent."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct MachineInfo {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub container: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cpu_model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub gpu_class: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub native_arch: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub os_family: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub os_release: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ram_gb: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub vendor: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub wsl: ::std::option::Option<bool>,
}
#[doc = "`MaxTurns`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum MaxTurns {
    Integer(i64),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for MaxTurns {
    fn default() -> Self {
        MaxTurns::Null
    }
}
impl ::std::convert::From<i64> for MaxTurns {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}
#[doc = "`McpCatalogEntry`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpCatalogEntry {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub connector_slug: ::std::option::Option<::std::string::String>,
    pub description: ::std::string::String,
    pub enabled: bool,
    pub installed: bool,
    pub name: ::std::string::String,
    pub requires: ::std::vec::Vec<::std::string::String>,
    pub transport: ::std::string::String,
}
#[doc = "`McpCatalogResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpCatalogResult {
    pub servers: ::std::vec::Vec<McpCatalogEntry>,
}
#[doc = "`McpOauthCallbackParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpOauthCallbackParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub code: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub iss: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub state: ::std::option::Option<::std::string::String>,
}
#[doc = "`McpOauthCallbackResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpOauthCallbackResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_message: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`McpOauthCancelResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpOauthCancelResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_message: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<::std::string::String>,
}
#[doc = "``session_id`` is the OAuth flow id returned by ``oauth.start`` (not a gateway session)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpOauthFlowParams {
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`McpOauthPollResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpOauthPollResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub auth_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_message: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    pub status: McpOauthPollStatus,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tools: ::std::option::Option<::std::vec::Vec<McpProbeTool>>,
}
#[doc = "`McpOauthPollStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum McpOauthPollStatus {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "approved")]
    Approved,
    #[serde(rename = "error")]
    Error,
}
impl ::std::fmt::Display for McpOauthPollStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Pending => f.write_str("pending"),
            Self::Approved => f.write_str("approved"),
            Self::Error => f.write_str("error"),
        }
    }
}
impl ::std::str::FromStr for McpOauthPollStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "pending" => Ok(Self::Pending),
            "approved" => Ok(Self::Approved),
            "error" => Ok(Self::Error),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for McpOauthPollStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for McpOauthPollStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "With ``client_redirect_uri`` the CLIENT hosts the loopback and relays the code via\n``mcp.servers.oauth.callback``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpOauthStartParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub client_redirect_uri: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`McpOauthStartResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpOauthStartResult {
    pub auth_url: ::std::string::String,
    pub flow: ::std::string::String,
    pub ok: bool,
    pub session_id: ::std::string::String,
}
#[doc = "`McpProbeTool`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpProbeTool {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub annotations: ::std::option::Option<McpToolAnnotations>,
    pub description: ::std::string::String,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub schema_chars: ::std::option::Option<i64>,
}
#[doc = "`McpRuntimeStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum McpRuntimeStatus {
    #[serde(rename = "connected")]
    Connected,
    #[serde(rename = "disabled")]
    Disabled,
    #[serde(rename = "connecting")]
    Connecting,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "lazy")]
    Lazy,
    #[serde(rename = "configured")]
    Configured,
}
impl ::std::fmt::Display for McpRuntimeStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Connected => f.write_str("connected"),
            Self::Disabled => f.write_str("disabled"),
            Self::Connecting => f.write_str("connecting"),
            Self::Failed => f.write_str("failed"),
            Self::Lazy => f.write_str("lazy"),
            Self::Configured => f.write_str("configured"),
        }
    }
}
impl ::std::str::FromStr for McpRuntimeStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "connected" => Ok(Self::Connected),
            "disabled" => Ok(Self::Disabled),
            "connecting" => Ok(Self::Connecting),
            "failed" => Ok(Self::Failed),
            "lazy" => Ok(Self::Lazy),
            "configured" => Ok(Self::Configured),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for McpRuntimeStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for McpRuntimeStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`McpServerEntry`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpServerEntry {
    #[serde(default = "defaults::default_bool::<true>")]
    pub enabled: bool,
    pub name: ::std::string::String,
    #[serde(default = "defaults::mcp_server_entry_transport")]
    pub transport: ::std::string::String,
}
#[doc = "`McpServerNameParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpServerNameParams {
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "Safe projection of ``tools.mcp.manager.get_mcp_status`` rows."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpServerRuntimeRow {
    pub connected: bool,
    pub disabled: bool,
    pub name: ::std::string::String,
    #[serde(default)]
    pub needs_auth: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plugin: ::std::option::Option<::std::string::String>,
    pub source: McpServerSource,
    pub status: McpRuntimeStatus,
    pub tools: i64,
    pub transport: ::std::string::String,
}
#[doc = "`McpServerSource`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum McpServerSource {
    #[serde(rename = "config")]
    Config,
    #[serde(rename = "plugin")]
    Plugin,
}
impl ::std::fmt::Display for McpServerSource {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Config => f.write_str("config"),
            Self::Plugin => f.write_str("plugin"),
        }
    }
}
impl ::std::str::FromStr for McpServerSource {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "config" => Ok(Self::Config),
            "plugin" => Ok(Self::Plugin),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for McpServerSource {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for McpServerSource {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`McpServerStatus`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct McpServerStatus {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_count: ::std::option::Option<i64>,
}
#[doc = "``tui_gateway/mcp_rpc_helpers.summarize_server`` — a server's config without secret values."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpServerSummary {
    pub args: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub auth: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub command: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub description: ::std::option::Option<::std::string::String>,
    pub enabled: bool,
    pub env: ::std::vec::Vec<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub oauth_tokens_present: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plugin: ::std::option::Option<::std::string::String>,
    pub source: McpServerSource,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tools: ::std::option::Option<::serde_json::Value>,
    pub transport: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub url: ::std::option::Option<::std::string::String>,
}
#[doc = "``preset`` (a CLI preset name) and/or ``config`` (url/command/args/env/headers/auth/tools); a\n``bearer_token`` is written to the profile's .env, only the header template persists."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpServersAddParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub bearer_token: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub config:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub preset: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`McpServersAddResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpServersAddResult {
    pub name: ::std::string::String,
    pub ok: bool,
    pub server: McpServerSummary,
}
#[doc = "`McpServersListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpServersListResult {
    pub servers: ::std::vec::Vec<McpServerSummary>,
}
#[doc = "`McpServersRemoveResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpServersRemoveResult {
    pub ok: bool,
    pub removed: bool,
}
#[doc = "`McpServersSetApiKeyParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpServersSetApiKeyParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub env_var: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub value: ::std::string::String,
}
#[doc = "`McpServersSetApiKeyResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpServersSetApiKeyResult {
    pub env_var: ::std::string::String,
    pub name: ::std::string::String,
    pub ok: bool,
    pub server: McpServerSummary,
}
#[doc = "`McpServersStatusResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpServersStatusResult {
    pub checked_at: i64,
    pub servers: ::std::vec::Vec<McpServerRuntimeRow>,
}
#[doc = "`McpServersTestParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpServersTestParams {
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::ops::Not::not")]
    pub refresh: bool,
}
#[doc = "``ok: false`` carries ``error``; ``prompts`` / ``resources`` are only counted on success."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct McpServersTestResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    pub oauth_needed: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub oauth_tokens_present: ::std::option::Option<bool>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub prompts: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resources: ::std::option::Option<i64>,
    pub tools: ::std::vec::Vec<McpProbeTool>,
}
#[doc = "`McpToolAnnotations`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct McpToolAnnotations {
    #[serde(
        rename = "destructiveHint",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub destructive_hint: ::std::option::Option<bool>,
    #[serde(
        rename = "idempotentHint",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub idempotent_hint: ::std::option::Option<bool>,
    #[serde(
        rename = "openWorldHint",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub open_world_hint: ::std::option::Option<bool>,
    #[serde(
        rename = "readOnlyHint",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub read_only_hint: ::std::option::Option<bool>,
}
#[doc = "``prompt_turn._complete_turn_payload`` / ``session_auto_continue._emit_terminal_turn_error`` /\n``agent_callbacks._mirror_subagent_to_child`` (child watch mirror: ``text``, plus ``status`` for a completed child) /\n``compute_host_bridge`` (``text`` + ``status``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct MessageCompletePayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub billing: ::std::option::Option<BillingBlock>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_surface: ::std::option::Option<ErrorSurface>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub failure_reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub partial: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paused: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub persisted_turn: ::std::option::Option<PersistedTurn>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub recoverable: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rendered: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub response_previewed: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub response_reused: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub response_transformed: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<TurnStatus>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage: ::std::option::Option<Usage>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub warning: ::std::option::Option<::std::string::String>,
}
#[doc = "``message.delta``. A session-authority local-viewer turn also publishes ``text: null``: the\nreply segment boundary (the agent's ``stream_delta_callback(None)``, before tool lines) that\ncloses the classic CLI's reply box. Every other viewer ignores an empty chunk.\n\nA prompt turn stamps ``turn_id`` + ``segment`` (interim seals before it) + ``offset`` (UTF-16 code\nunits of that segment already sent): a client drops a re-sent chunk it already applied."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct MessageDeltaPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub offset: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rendered: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub segment: ::std::option::Option<i64>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub turn_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub verbose: ::std::option::Option<bool>,
}
#[doc = "``prompt_turn._interim_assistant_cb`` / ``agent_callbacks`` interim_assistant_callback."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct MessageInterimPayload {
    pub already_streamed: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub segment: ::std::option::Option<i64>,
    pub text: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub turn_id: ::std::option::Option<::std::string::String>,
}
#[doc = "``row_id`` is ``messages.id``; a not-yet-persisted live message names ``newest_role`` instead.\n``emoji`` null clears; the same emoji again retracts."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct MessageReactParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub author: ::std::option::Option<ReactionAuthor>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub emoji: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub newest_role: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub row_id: ::std::option::Option<i64>,
    pub session_id: ::std::string::String,
}
#[doc = "`MessageReactResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct MessageReactResult {
    pub reactions: ::std::vec::Vec<MessageReaction>,
    pub row_id: i64,
}
#[doc = "One persisted reaction row (``MessageRepository.set_reaction``); ``seen`` is\nstamped once announced."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct MessageReaction {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub at: ::std::option::Option<f64>,
    pub author: ::std::string::String,
    pub emoji: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub seen: ::std::option::Option<bool>,
}
#[doc = "``tools/react_to_message_tool.py``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct MessageReactionPayload {
    pub reactions: ::std::vec::Vec<MessageReaction>,
    pub role: ::std::string::String,
    pub row_id: i64,
}
#[doc = "``message.start``. Empty from the TUI gateway's emitters and for an ordinary admission;\n``gateway/session_authority._stamp_claim`` adds an automation admission's async-result card\n(``session_automation.admission_display``: a background-process completion) and its model\ntext, so a viewer that did not submit the turn paints the same header the submitter would."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct MessageStartPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_kind: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub notification_category: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub turn_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`MirrorCredentials`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum MirrorCredentials {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for MirrorCredentials {
    fn default() -> Self {
        MirrorCredentials::Null
    }
}
impl ::std::convert::From<bool> for MirrorCredentials {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "`MoaAggregatingPayload`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct MoaAggregatingPayload {
    pub aggregator: ::std::string::String,
}
#[doc = "`MoaPhasePayload`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct MoaPhasePayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub aggregator: ::std::option::Option<::std::string::String>,
    pub phase: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub refs_done: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub refs_total: ::std::option::Option<i64>,
}
#[doc = "`MoaProgressPayload`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct MoaProgressPayload {
    pub label: ::std::string::String,
    pub refs_done: i64,
    pub refs_total: i64,
}
#[doc = "``tool_progress._progress_moa_reference``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct MoaReferencePayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub count: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub index: ::std::option::Option<i64>,
    pub label: ::std::string::String,
    pub text: ::std::string::String,
}
#[doc = "`Mode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Mode {
    #[serde(rename = "bots")]
    Bots,
    #[serde(rename = "sessions")]
    Sessions,
}
impl ::std::fmt::Display for Mode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Bots => f.write_str("bots"),
            Self::Sessions => f.write_str("sessions"),
        }
    }
}
impl ::std::str::FromStr for Mode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "bots" => Ok(Self::Bots),
            "sessions" => Ok(Self::Sessions),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Mode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Mode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``hermes_cli/inventory.py::_apply_capabilities``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ModelCapabilities {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub can_disable_reasoning: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_window: ::std::option::Option<i64>,
    #[serde(default)]
    pub daybreak: bool,
    pub fast: bool,
    pub reasoning: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning_efforts: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(default)]
    pub ultrafast: bool,
}
#[doc = "`ModelDisconnectParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ModelDisconnectParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    pub slug: ::std::string::String,
}
#[doc = "`ModelDisconnectResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ModelDisconnectResult {
    pub disconnected: bool,
    pub name: ::std::string::String,
    pub slug: ::std::string::String,
}
#[doc = "One ``hermes_cli/inventory.py::build_models_payload`` provider row (the union of every field\nthe builder sets; ``pricing_pending`` / ``free_tier_pending`` mark the cached-only path)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ModelOptionProvider {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub aliases: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub api_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub auth_type: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub authenticated: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub capabilities: ::std::option::Option<
        ::std::collections::HashMap<::std::string::String, ModelCapabilities>,
    >,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub featured_models: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub free_tier: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub free_tier_pending: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub free_tier_row: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub is_current: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub is_user_defined: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub key_env: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub limit: ::std::option::Option<ProviderLimit>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub models: ::std::vec::Vec<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plan_usage: ::std::option::Option<PlanUsage>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pricing:
        ::std::option::Option<::std::collections::HashMap<::std::string::String, ModelPricing>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pricing_pending: ::std::option::Option<bool>,
    pub slug: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub total_models: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub unavailable_models: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage: ::std::option::Option<ProviderUsage>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage_basis: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage_basis_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage_free_models: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage_multipliers:
        ::std::option::Option<::std::collections::HashMap<::std::string::String, f64>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub warning: ::std::option::Option<::std::string::String>,
}
#[doc = "`ModelOptionsParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ModelOptionsParams {
    #[serde(default)]
    pub explicit_only: bool,
    #[serde(default, skip_serializing_if = "::std::ops::Not::not")]
    pub include_unconfigured: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::ops::Not::not")]
    pub refresh: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`ModelOptionsResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ModelOptionsResult {
    #[serde(default)]
    pub model: ::std::string::String,
    #[serde(default)]
    pub provider: ::std::string::String,
    pub providers: ::std::vec::Vec<ModelOptionProvider>,
}
#[doc = "``hermes_cli/inventory.py::_apply_pricing`` — formatted $/Mtok strings (``\"\"`` unknown,\n``\"free\"``); the sale fields are Nous Portal-only."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ModelPricing {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cache: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub discount_percent: ::std::option::Option<i64>,
    pub free: bool,
    pub input: ::std::string::String,
    pub output: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub was_input: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub was_output: ::std::option::Option<::std::string::String>,
}
#[doc = "`ModelSaveKeyParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ModelSaveKeyParams {
    pub api_key: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    pub slug: ::std::string::String,
}
#[doc = "`ModelSaveKeyResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ModelSaveKeyResult {
    pub provider: ModelOptionProvider,
}
#[doc = "`NoAlias`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum NoAlias {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for NoAlias {
    fn default() -> Self {
        NoAlias::Null
    }
}
impl ::std::convert::From<bool> for NoAlias {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "`NoSkills`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum NoSkills {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for NoSkills {
    fn default() -> Self {
        NoSkills::Null
    }
}
impl ::std::convert::From<bool> for NoSkills {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "``tui_gateway/model_switch.py`` capability-refresh notice."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct NoticePayload {
    pub message: ::std::string::String,
}
#[doc = "``scope`` names what ended. ``session``: the emitting session no longer needs the notice (it left the\nNous route, or its free model suppresses the line). ``account``: the account recovered, for every session\nof this backend/profile. A client showing one notice per key for many sessions withdraws only those claims\nand dismisses once no owner remains. Absent (older gateways): the notice is withdrawn outright."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct NotificationClearPayload {
    pub key: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scope: ::std::option::Option<NotificationClearPayloadScope>,
}
#[doc = "`NotificationClearPayloadScope`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum NotificationClearPayloadScope {
    #[serde(rename = "session")]
    Session,
    #[serde(rename = "account")]
    Account,
}
impl ::std::fmt::Display for NotificationClearPayloadScope {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Session => f.write_str("session"),
            Self::Account => f.write_str("account"),
        }
    }
}
impl ::std::str::FromStr for NotificationClearPayloadScope {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "session" => Ok(Self::Session),
            "account" => Ok(Self::Account),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for NotificationClearPayloadScope {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for NotificationClearPayloadScope {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``agent/credits_tracker.py::AgentNotice`` via notice_callback, and ``server._await_agent_ready``'s\nslow-build notice. ``level``: info | warn | error | success; ``kind``: sticky | ttl | agent.\n``detail``: the full text behind a short ``text`` (the low-disk auto-prune question): Desktop shows\nit in the toast's expandable body, the Ink TUI prints it into the transcript."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct NotificationShowPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub detail: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub key: ::std::option::Option<::std::string::String>,
    pub kind: ::std::string::String,
    pub level: ::std::string::String,
    pub text: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ttl_ms: ::std::option::Option<i64>,
}
#[doc = "``agent.billing_usage.UsageBar``: one dollar bar (``topup`` has no cap, so total == remaining)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct NousUsageBar {
    pub kind: NousUsageBarKind,
    pub remaining_usd: f64,
    #[serde(default = "defaults::nous_usage_bar_spent_usd")]
    pub spent_usd: f64,
    pub total_usd: f64,
}
#[doc = "`NousUsageBarKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum NousUsageBarKind {
    #[serde(rename = "plan")]
    Plan,
    #[serde(rename = "topup")]
    Topup,
}
impl ::std::fmt::Display for NousUsageBarKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Plan => f.write_str("plan"),
            Self::Topup => f.write_str("topup"),
        }
    }
}
impl ::std::str::FromStr for NousUsageBarKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "plan" => Ok(Self::Plan),
            "topup" => Ok(Self::Topup),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for NousUsageBarKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for NousUsageBarKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``agent.billing_usage.UsageModel`` in numbers: the classic CLI's two-bar Nous balance block."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct NousUsageDollars {
    pub available: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plan_bar: ::std::option::Option<NousUsageBar>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plan_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub renews_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub renews_display: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::nous_usage_dollars_status")]
    pub status: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub subscription_remaining_usd: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub topup_bar: ::std::option::Option<NousUsageBar>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub topup_remaining_usd: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub total_spendable_usd: ::std::option::Option<f64>,
}
#[doc = "`OkResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct OkResult {
    #[serde(default = "defaults::default_bool::<true>")]
    pub ok: bool,
}
impl ::std::default::Default for OkResult {
    fn default() -> Self {
        Self {
            ok: defaults::default_bool::<true>(),
        }
    }
}
#[doc = "A catalog plugin curated for the onboarding card (``onboarding: true``) that this OS runs.\n``app_state`` is the pinned ``plugin.json`` declaration judged on this host; ``sentence`` names what\nis missing (empty when present or unknown)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct OnboardingCatalogPlugin {
    pub app_state: CatalogAppState,
    pub description: ::std::string::String,
    pub name: ::std::string::String,
    pub platforms: ::std::vec::Vec<::std::string::String>,
    pub sentence: ::std::string::String,
    pub tier: CatalogTier,
    pub title: ::std::string::String,
}
#[doc = "``agent/onboarding_record.py::_transition``: the run ``run_id`` stopped being in progress.\n``stored_session_id`` is its chat at the compression tip. ``done``: the first-task card was answered;\n``skipped``: Skip setup; ``replaced``: a rerun opened a new run; ``deleted``: its chat was deleted."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct OnboardingEndedPayload {
    pub outcome: OnboardingOutcome,
    pub run_id: ::std::string::String,
    pub stored_session_id: ::std::string::String,
}
#[doc = "`OnboardingFactsSource`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum OnboardingFactsSource {
    #[serde(rename = "local")]
    Local,
    #[serde(rename = "remote")]
    Remote,
}
impl ::std::fmt::Display for OnboardingFactsSource {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Local => f.write_str("local"),
            Self::Remote => f.write_str("remote"),
        }
    }
}
impl ::std::str::FromStr for OnboardingFactsSource {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "local" => Ok(Self::Local),
            "remote" => Ok(Self::Remote),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for OnboardingFactsSource {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for OnboardingFactsSource {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`OnboardingOutcome`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum OnboardingOutcome {
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "skipped")]
    Skipped,
    #[serde(rename = "replaced")]
    Replaced,
    #[serde(rename = "deleted")]
    Deleted,
}
impl ::std::fmt::Display for OnboardingOutcome {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Done => f.write_str("done"),
            Self::Skipped => f.write_str("skipped"),
            Self::Replaced => f.write_str("replaced"),
            Self::Deleted => f.write_str("deleted"),
        }
    }
}
impl ::std::str::FromStr for OnboardingOutcome {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "done" => Ok(Self::Done),
            "skipped" => Ok(Self::Skipped),
            "replaced" => Ok(Self::Replaced),
            "deleted" => Ok(Self::Deleted),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for OnboardingOutcome {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for OnboardingOutcome {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``run``: onboarding opens on this launch (root config ``onboarding.run``, else a machine that\nnever used Hermes). ``eligible``: this is the desktop's local backend and the welcome trial or a\nconfigured provider can carry the first chat.\n``session_id``: the stored id of the onboarding chat still in progress, so a relaunch reopens it;\n``run_id``: that run's id, which ``onboarding.ended`` names."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct OnboardingRunStateResult {
    pub eligible: bool,
    pub run: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub run_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub started: bool,
    #[serde(default = "defaults::onboarding_run_state_result_step")]
    pub step: Step,
}
#[doc = "``mark_profile_offered`` also latches ``onboarding.seen.profile_build_offered`` in the root config,\nso the first chat after onboarding gets the plain intro instead of the profile offer."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct OnboardingSetRunParams {
    #[serde(default)]
    pub mark_profile_offered: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub restart: bool,
    pub run: bool,
    #[serde(default)]
    pub sessionless: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub step: ::std::option::Option<OnboardingSetRunParamsStep>,
}
#[doc = "`OnboardingSetRunParamsStep`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum OnboardingSetRunParamsStep {
    #[serde(rename = "preferences")]
    Preferences,
    #[serde(rename = "model")]
    Model,
}
impl ::std::fmt::Display for OnboardingSetRunParamsStep {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Preferences => f.write_str("preferences"),
            Self::Model => f.write_str("model"),
        }
    }
}
impl ::std::str::FromStr for OnboardingSetRunParamsStep {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "preferences" => Ok(Self::Preferences),
            "model" => Ok(Self::Model),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for OnboardingSetRunParamsStep {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for OnboardingSetRunParamsStep {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`OnboardingSkipParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct OnboardingSkipParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`OnboardingSkipResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct OnboardingSkipResult {
    pub skipped: bool,
}
#[doc = "``rerun``: start a new onboarding chat even when one is in progress (Settings, Run onboarding\nagain; it never claims the welcome trial). ``fresh_launch``: the app's once-per-launch start; a run\nthe app was closed on does not count, so its chat is deleted and the run starts over.\n``facts_source``: whether the backend runs on the user's own computer. ``locale``: the desktop's UI\nlanguage, preferred over the backend OS locale. ``assume_fresh``: as on ``onboarding.state``. A new\nrun on a first install claims the welcome trial before its chat exists; a failed claim is error\n5079 and leaves no guest and no chat. A claim that is blocked (another install took the trial) with\nno trial or provider to run on is error 5080 and opens no chat."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct OnboardingStartParams {
    #[serde(default)]
    pub assume_fresh: bool,
    #[serde(default = "defaults::onboarding_start_params_facts_source")]
    pub facts_source: OnboardingFactsSource,
    #[serde(default)]
    pub fresh_launch: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub locale: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub rerun: bool,
}
impl ::std::default::Default for OnboardingStartParams {
    fn default() -> Self {
        Self {
            assume_fresh: Default::default(),
            facts_source: defaults::onboarding_start_params_facts_source(),
            fresh_launch: Default::default(),
            locale: Default::default(),
            rerun: Default::default(),
        }
    }
}
#[doc = "``session_id`` is the runtime id the client attaches to; ``resumed`` is true when an onboarding\nchat already in progress was reopened instead of a new one started. ``run_id`` names the run in\n``onboarding.ended``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct OnboardingStartResult {
    pub resumed: bool,
    pub run_id: ::std::string::String,
    pub session_id: ::std::string::String,
    pub stored_session_id: ::std::string::String,
}
#[doc = "``assume_fresh``: the unpackaged desktop's ``--fresh-install`` launch; the backend treats this\nmachine as one that never used Hermes. Packaged builds never send it."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct OnboardingStateParams {
    #[serde(default)]
    pub assume_fresh: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub sessionless: bool,
}
#[doc = "One unanswered server→client request (``server_requests.Request.snapshot``); the reconnecting\nclient re-delivers it to its request handlers."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct OpenRequestEntry {
    pub id: ::std::string::String,
    pub method: ::std::string::String,
    pub params: ::serde_json::Map<::std::string::String, ::serde_json::Value>,
}
#[doc = "`Operation`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Operation {
    #[serde(rename = "open")]
    Open,
    #[serde(rename = "evaluate")]
    Evaluate,
    #[serde(rename = "close")]
    Close,
}
impl ::std::fmt::Display for Operation {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Open => f.write_str("open"),
            Self::Evaluate => f.write_str("evaluate"),
            Self::Close => f.write_str("close"),
        }
    }
}
impl ::std::str::FromStr for Operation {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "open" => Ok(Self::Open),
            "evaluate" => Ok(Self::Evaluate),
            "close" => Ok(Self::Close),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Operation {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Operation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`OptionalProjectResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct OptionalProjectResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub project: ::std::option::Option<ProjectInfo>,
}
#[doc = "`Order`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Order {
    #[serde(rename = "oldest")]
    Oldest,
    #[serde(rename = "latest")]
    Latest,
}
impl ::std::fmt::Display for Order {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Oldest => f.write_str("oldest"),
            Self::Latest => f.write_str("latest"),
        }
    }
}
impl ::std::str::FromStr for Order {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "oldest" => Ok(Self::Oldest),
            "latest" => Ok(Self::Latest),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Order {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Order {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::default::Default for Order {
    fn default() -> Self {
        Order::Oldest
    }
}
#[doc = "`Os`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Os {
    #[serde(rename = "windows")]
    Windows,
    #[serde(rename = "macos")]
    Macos,
    #[serde(rename = "linux")]
    Linux,
}
impl ::std::fmt::Display for Os {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Windows => f.write_str("windows"),
            Self::Macos => f.write_str("macos"),
            Self::Linux => f.write_str("linux"),
        }
    }
}
impl ::std::str::FromStr for Os {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "windows" => Ok(Self::Windows),
            "macos" => Ok(Self::Macos),
            "linux" => Ok(Self::Linux),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Os {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Os {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`OsVersion`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct OsVersion(::std::string::String);
impl ::std::ops::Deref for OsVersion {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<OsVersion> for ::std::string::String {
    fn from(value: OsVersion) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for OsVersion {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 512usize {
            return Err("longer than 512 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for OsVersion {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for OsVersion {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for OsVersion {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`Outcome`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Outcome {
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "closed")]
    Closed,
    #[serde(rename = "timeout")]
    Timeout,
    #[serde(rename = "refused")]
    Refused,
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "unsupported")]
    Unsupported,
}
impl ::std::fmt::Display for Outcome {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Done => f.write_str("done"),
            Self::Failed => f.write_str("failed"),
            Self::Closed => f.write_str("closed"),
            Self::Timeout => f.write_str("timeout"),
            Self::Refused => f.write_str("refused"),
            Self::Error => f.write_str("error"),
            Self::Unsupported => f.write_str("unsupported"),
        }
    }
}
impl ::std::str::FromStr for Outcome {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "done" => Ok(Self::Done),
            "failed" => Ok(Self::Failed),
            "closed" => Ok(Self::Closed),
            "timeout" => Ok(Self::Timeout),
            "refused" => Ok(Self::Refused),
            "error" => Ok(Self::Error),
            "unsupported" => Ok(Self::Unsupported),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Outcome {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Outcome {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`Owner`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Owner {
    SessionOwner(SessionOwner),
    AccountOwner(AccountOwner),
}
impl ::std::convert::From<SessionOwner> for Owner {
    fn from(value: SessionOwner) -> Self {
        Self::SessionOwner(value)
    }
}
impl ::std::convert::From<AccountOwner> for Owner {
    fn from(value: AccountOwner) -> Self {
        Self::AccountOwner(value)
    }
}
#[doc = "``tools/focus_pane_tool.py``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PaneRevealPayload {
    pub pane: ::std::string::String,
}
#[doc = "Client→server method params / server→client request params. Unknown keys are rejected."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct Params(pub ::serde_json::Map<::std::string::String, ::serde_json::Value>);
impl ::std::ops::Deref for Params {
    type Target = ::serde_json::Map<::std::string::String, ::serde_json::Value>;
    fn deref(&self) -> &::serde_json::Map<::std::string::String, ::serde_json::Value> {
        &self.0
    }
}
impl ::std::convert::From<Params>
    for ::serde_json::Map<::std::string::String, ::serde_json::Value>
{
    fn from(value: Params) -> Self {
        value.0
    }
}
impl ::std::convert::From<::serde_json::Map<::std::string::String, ::serde_json::Value>>
    for Params
{
    fn from(value: ::serde_json::Map<::std::string::String, ::serde_json::Value>) -> Self {
        Self(value)
    }
}
#[doc = "`ParentSessionId`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct ParentSessionId(::std::string::String);
impl ::std::ops::Deref for ParentSessionId {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<ParentSessionId> for ::std::string::String {
    fn from(value: ParentSessionId) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for ParentSessionId {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() < 1usize {
            return Err("shorter than 1 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for ParentSessionId {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ParentSessionId {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for ParentSessionId {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`PasteCollapseParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct PasteCollapseParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
}
#[doc = "`PasteCollapseResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PasteCollapseResult {
    pub lines: i64,
    pub path: ::std::string::String,
    pub placeholder: ::std::string::String,
}
#[doc = "`PaymentMethodKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum PaymentMethodKind {
    #[serde(rename = "card")]
    Card,
    #[serde(rename = "link")]
    Link,
    #[serde(rename = "unknown")]
    Unknown,
}
impl ::std::fmt::Display for PaymentMethodKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Card => f.write_str("card"),
            Self::Link => f.write_str("link"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}
impl ::std::str::FromStr for PaymentMethodKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "card" => Ok(Self::Card),
            "link" => Ok(Self::Link),
            "unknown" => Ok(Self::Unknown),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for PaymentMethodKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for PaymentMethodKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Host ``path`` or base64 ``content_base64`` / ``data``; ``first_page`` / ``last_page`` bound the\nrender (per-call page cap enforced server-side)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PdfAttachParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub content_base64: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub data: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub filename: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub first_page: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_page: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub path: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`PdfAttachResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PdfAttachResult {
    pub attached: bool,
    pub count: i64,
    pub filename: ::std::string::String,
    pub pages: ::std::vec::Vec<PdfPage>,
    pub pages_attached: i64,
    pub text: ::std::string::String,
}
#[doc = "`PdfPage`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PdfPage {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub height: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    pub page: i64,
    pub path: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub token_estimate: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub width: ::std::option::Option<i64>,
}
#[doc = "`PeerRouteStatus`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PeerRouteStatus {
    pub member_id: ::std::string::String,
    pub room_id: ::std::string::String,
    pub status: ::std::string::String,
}
#[doc = "One unresolved ``approval/gate.py`` gateway queue entry as ``server._approval_request_payload``\nrenders it (command redacted; ``choices`` precomputed). The key set is owned by the approval tool."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct PendingApproval {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub allow_permanent: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub allow_session: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub choices: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub command: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub description: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pattern_key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pattern_keys: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub request_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub smart_denied: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_name: ::std::option::Option<::std::string::String>,
}
#[doc = "Committed SQLite row addresses for the agent's current-turn suffix. Missing ids are\nunproven, never negative acknowledgements. ``complete`` permits retiring the whole local\nturn only when the original turn boundary, every row and final body are still accounted\nfor; compaction, redirects and partial writes conservatively leave it false. Row ids are\nscoped to the owning profile's store, as in ``SessionMessage.row_id``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PersistedTurn {
    pub complete: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub final_assistant_row_id: ::std::option::Option<i64>,
    pub row_ids: ::std::vec::Vec<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub submission_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub user_row_id: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub user_row_ids: ::std::option::Option<::std::vec::Vec<i64>>,
}
#[doc = "`PetCancelParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct PetCancelParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub token: ::std::option::Option<::std::string::String>,
}
#[doc = "`PetCancelResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetCancelResult {
    pub ok: bool,
}
#[doc = "``graphics`` opts into the kitty payload when the TTY speaks it; ``cols`` overrides the width."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetCellsParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cols: ::std::option::Option<i64>,
    #[serde(default)]
    pub graphics: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub state: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::pet_cells_params_terminal")]
    pub terminal: Terminal,
}
impl ::std::default::Default for PetCellsParams {
    fn default() -> Self {
        Self {
            cols: Default::default(),
            graphics: Default::default(),
            profile: Default::default(),
            state: Default::default(),
            terminal: defaults::pet_cells_params_terminal(),
        }
    }
}
#[doc = "Unicode: ``frames`` is frame → row → cell ``[tr,tg,tb,ta, br,bg,bb,ba]``; kitty (``graphics``\nset): ``frames`` are transmit escapes and ``placeholder`` the text grid."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetCellsResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub color: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cols: ::std::option::Option<i64>,
    #[serde(
        rename = "displayName",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub display_name: ::std::option::Option<::std::string::String>,
    pub enabled: bool,
    #[serde(
        rename = "frameMs",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub frame_ms: ::std::option::Option<f64>,
    #[serde(default = "defaults::pet_cells_result_frames")]
    pub frames: Frames,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub graphics: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "imageId",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub image_id: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub placeholder: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rows: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scale: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub slug: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub state: ::std::option::Option<::std::string::String>,
}
#[doc = "``change_watcher._pet_changed_payload`` — ``pet.info.meta``-shaped; ``{enabled: false}`` when off."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetChangedPayload {
    #[serde(
        rename = "displayName",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub display_name: ::std::option::Option<::std::string::String>,
    pub enabled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scale: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub slug: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "spritesheetRevision",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub spritesheet_revision: ::std::option::Option<::std::string::String>,
}
#[doc = "`PetDraft`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetDraft {
    #[serde(rename = "dataUri")]
    pub data_uri: ::std::string::String,
    pub index: i64,
}
#[doc = "`PetExportResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetExportResult {
    pub filename: ::std::string::String,
    pub ok: bool,
    #[serde(rename = "zipBase64")]
    pub zip_base64: ::std::string::String,
}
#[doc = "`PetGalleryEntry`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetGalleryEntry {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub curated: ::std::option::Option<bool>,
    #[serde(rename = "displayName")]
    pub display_name: ::std::string::String,
    #[serde(default)]
    pub generated: bool,
    pub installed: bool,
    pub slug: ::std::string::String,
    #[serde(rename = "spritesheetUrl", default)]
    pub spritesheet_url: ::std::string::String,
}
#[doc = "`PetGalleryParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct PetGalleryParams {
    #[serde(rename = "localOnly", default)]
    pub local_only: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`PetGalleryResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetGalleryResult {
    #[serde(default)]
    pub active: ::std::string::String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub pets: ::std::vec::Vec<PetGalleryEntry>,
}
#[doc = "``agent/pet/generate/imagegen.py::list_sprite_providers`` row."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetGenProvider {
    pub default: bool,
    pub label: ::std::string::String,
    pub name: ::std::string::String,
}
#[doc = "``prompt`` or a ``referenceImage`` data URL is required (the handler answers 4004 without one)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct PetGenerateParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub count: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub prompt: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "referenceImage",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub reference_image: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub style: ::std::option::Option<::std::string::String>,
}
#[doc = "``methods_session`` pet.generate: token-only init frame, then one per draft."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetGenerateProgressPayload {
    pub count: i64,
    #[serde(
        rename = "dataUri",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub data_uri: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub index: ::std::option::Option<i64>,
    pub token: ::std::string::String,
}
#[doc = "`PetGenerateResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetGenerateResult {
    pub drafts: ::std::vec::Vec<PetDraft>,
    pub ok: bool,
    pub token: ::std::string::String,
}
#[doc = "`PetGenerateStatusResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetGenerateStatusResult {
    pub available: bool,
    pub providers: ::std::vec::Vec<PetGenProvider>,
}
#[doc = "`PetHatchParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetHatchParams {
    #[serde(
        rename = "cancelToken",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub cancel_token: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub description: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub index: ::std::option::Option<i64>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub prompt: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub style: ::std::option::Option<::std::string::String>,
    pub token: ::std::string::String,
}
#[doc = "``methods_session`` pet.hatch ``_on_progress``: ``{event, detail}`` or the parsed row form."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetHatchProgressPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub detail: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub done: ::std::option::Option<::std::string::String>,
    pub event: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub state: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub total: ::std::option::Option<::std::string::String>,
}
#[doc = "The hatched pet is installed but NOT active (``pet.select`` adopts, ``pet.remove`` discards)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetHatchResult {
    #[serde(rename = "displayName")]
    pub display_name: ::std::string::String,
    pub ok: bool,
    pub pet: PetSpritePayload,
    pub slug: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub warnings: ::std::vec::Vec<::serde_json::Value>,
}
#[doc = "`PetInfoMetaResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetInfoMetaResult {
    #[serde(
        rename = "displayName",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub display_name: ::std::option::Option<::std::string::String>,
    pub enabled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scale: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub slug: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "spritesheetRevision",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub spritesheet_revision: ::std::option::Option<::std::string::String>,
}
#[doc = "``knownRevision``: the spritesheet revision the caller already holds (send-once bytes)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct PetInfoParams {
    #[serde(
        rename = "knownRevision",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub known_revision: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "``server._pet_sprite_payload`` behind ``enabled``; every sprite field is absent when the pet\ndisplay is off, ``spritesheetBase64`` is elided when ``spritesheetUnchanged``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetInfoResult {
    #[serde(
        rename = "displayName",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub display_name: ::std::option::Option<::std::string::String>,
    pub enabled: bool,
    #[serde(
        rename = "frameH",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub frame_h: ::std::option::Option<i64>,
    #[serde(
        rename = "frameW",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub frame_w: ::std::option::Option<i64>,
    #[serde(
        rename = "framesByRow",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub frames_by_row:
        ::std::option::Option<::std::collections::HashMap<::std::string::String, i64>>,
    #[serde(
        rename = "framesByState",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub frames_by_state:
        ::std::option::Option<::std::collections::HashMap<::std::string::String, i64>>,
    #[serde(
        rename = "framesPerState",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub frames_per_state: ::std::option::Option<i64>,
    #[serde(
        rename = "loopMs",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub loop_ms: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mime: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scale: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub slug: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "spritesheetBase64",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub spritesheet_base64: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "spritesheetRevision",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub spritesheet_revision: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "spritesheetUnchanged",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub spritesheet_unchanged: ::std::option::Option<bool>,
    #[serde(
        rename = "stateRows",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub state_rows: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "`PetRenameParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetRenameParams {
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub slug: ::std::string::String,
}
#[doc = "`PetScaleParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetScaleParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::pet_scale_params_scale")]
    pub scale: ::serde_json::Value,
}
impl ::std::default::Default for PetScaleParams {
    fn default() -> Self {
        Self {
            profile: Default::default(),
            scale: defaults::pet_scale_params_scale(),
        }
    }
}
#[doc = "`PetScaleResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetScaleResult {
    pub ok: bool,
    pub scale: f64,
}
#[doc = "`PetSlugParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetSlugParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub slug: ::std::string::String,
}
#[doc = "`PetSlugResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetSlugResult {
    #[serde(
        rename = "displayName",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub display_name: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    pub slug: ::std::string::String,
}
#[doc = "`PetSpritePayload`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct PetSpritePayload {
    #[serde(
        rename = "displayName",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub display_name: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "frameH",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub frame_h: ::std::option::Option<i64>,
    #[serde(
        rename = "frameW",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub frame_w: ::std::option::Option<i64>,
    #[serde(
        rename = "framesByRow",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub frames_by_row:
        ::std::option::Option<::std::collections::HashMap<::std::string::String, i64>>,
    #[serde(
        rename = "framesByState",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub frames_by_state:
        ::std::option::Option<::std::collections::HashMap<::std::string::String, i64>>,
    #[serde(
        rename = "framesPerState",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub frames_per_state: ::std::option::Option<i64>,
    #[serde(
        rename = "loopMs",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub loop_ms: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mime: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scale: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub slug: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "spritesheetBase64",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub spritesheet_base64: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "spritesheetRevision",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub spritesheet_revision: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "stateRows",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub state_rows: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "``url``: spritesheet source for a not-yet-installed pet."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetThumbParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub slug: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub url: ::std::option::Option<::std::string::String>,
}
#[doc = "`PetThumbResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PetThumbResult {
    #[serde(
        rename = "dataUri",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub data_uri: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    pub slug: ::std::string::String,
}
#[doc = "`PingParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct PingParams(pub ::serde_json::Map<::std::string::String, ::serde_json::Value>);
impl ::std::ops::Deref for PingParams {
    type Target = ::serde_json::Map<::std::string::String, ::serde_json::Value>;
    fn deref(&self) -> &::serde_json::Map<::std::string::String, ::serde_json::Value> {
        &self.0
    }
}
impl ::std::convert::From<PingParams>
    for ::serde_json::Map<::std::string::String, ::serde_json::Value>
{
    fn from(value: PingParams) -> Self {
        value.0
    }
}
impl ::std::convert::From<::serde_json::Map<::std::string::String, ::serde_json::Value>>
    for PingParams
{
    fn from(value: ::serde_json::Map<::std::string::String, ::serde_json::Value>) -> Self {
        Self(value)
    }
}
#[doc = "`PingResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PingResult {
    pub pong: bool,
}
#[doc = "``gateway/session_usage.py::plan_gauge``: a window plan's allowance for the status bar."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PlanGauge {
    pub id: ::std::string::String,
    pub label: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resets_at_ms: ::std::option::Option<i64>,
    pub used_bp: i64,
}
#[doc = "``hermes_cli/model_picker_usage.py::PickerUsage.to_payload`` — usage-window plan chrome."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PlanUsage {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub credits_pay: ::std::option::Option<bool>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub featured_model_ids: ::std::vec::Vec<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub gauges: ::std::vec::Vec<PlanUsageGauge>,
    pub kind: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paused_reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plan: ::std::option::Option<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub subscription_model_ids: ::std::vec::Vec<::std::string::String>,
}
#[doc = "One server allowance on ``ModelOptionProvider.plan_usage``, in the server's order. ``label`` is the\nserver's id (``day`` / ``week`` / ``month`` / ``top_tier`` have client words; any other id shows\n``title``). ``scope``: which models a full one stops (``all`` / ``top_tier``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PlanUsageGauge {
    pub label: ::std::string::String,
    pub left_fraction: f64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resets_at_ms: ::std::option::Option<i64>,
    #[serde(default = "defaults::plan_usage_gauge_scope")]
    pub scope: ::std::string::String,
    pub style: ::std::string::String,
    #[serde(default)]
    pub title: ::std::string::String,
}
#[doc = "What a plugin loaded mid-run does NOW vs later (``hermes_cli.plugins_activation``). ``activated_now``\nkinds (``{kind: [names]}``): ``gateway_commands`` (slash names), ``locales`` (``<lang>.<surface>``\nlanguage-pack layers), ``gateway_transforms`` / ``hooks`` (hook\nnames), ``callbacks`` (platforms / ``slack:<action_id>``) — live in the running gateway once it reloaded\n(``gateway_reloaded``). ``live_now``: the plugin's MCP servers (connected, with their tools, or the\nerror) and skills, usable in every open chat of the profile from its next turn — the chats also get a\nnote listing them. ``deferred`` kinds: ``tools`` (Python tool names) and ``prompt`` (section ids)\napply from the next session. ``missing_dependencies``: the plugin's declared Python requirements a\nrunning process cannot import (installed after it booted, or never); ``missing_in`` names which\nprocesses (``gateway``, ``backend`` = the Desktop / dashboard process) — only restarting them loads them.\n``activated_now.provider``: a model-provider plugin whose current tree serves new sessions. ``load_error``: a\nmodel-provider plugin's updated tree failed to import (the previous version keeps serving)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginActivation {
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub activated_now:
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub deferred:
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    pub key: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub live_now: ::std::option::Option<PluginLiveNow>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub load_error: ::std::option::Option<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub missing_dependencies: ::std::vec::Vec<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub missing_in: ::std::vec::Vec<PluginRestartTarget>,
    pub name: ::std::string::String,
}
#[doc = "`PluginCardDirectivePayload`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginCardDirectivePayload {
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub attrs: ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    pub name: ::std::string::String,
}
#[doc = "``gateway.session_completion_notes`` after a plugin card's note row committed."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginCardPayload {
    pub card_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub directive: ::std::option::Option<PluginCardDirectivePayload>,
    pub plugin_id: ::std::string::String,
    pub text: ::std::string::String,
}
#[doc = "The fields an install needs: the same ones the embedded catalog picker posts on a pick."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginCatalogLookupEntry {
    pub name: ::std::string::String,
    pub repo: ::std::string::String,
    pub sha: ::std::string::String,
    pub subdir: ::std::string::String,
    #[serde(default = "defaults::plugin_catalog_lookup_entry_tier")]
    pub tier: ::std::string::String,
}
#[doc = "`PluginCatalogLookupParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginCatalogLookupParams {
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "``found`` carries ``entry``. ``unknown`` covers a name the catalog doesn't list and one it removed;\n``unavailable`` means neither the live catalog nor the in-tree fallback could be read."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginCatalogLookupResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub entry: ::std::option::Option<PluginCatalogLookupEntry>,
    pub status: PluginCatalogLookupStatus,
}
#[doc = "`PluginCatalogLookupStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum PluginCatalogLookupStatus {
    #[serde(rename = "found")]
    Found,
    #[serde(rename = "invalid_name")]
    InvalidName,
    #[serde(rename = "unknown")]
    Unknown,
    #[serde(rename = "unavailable")]
    Unavailable,
}
impl ::std::fmt::Display for PluginCatalogLookupStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Found => f.write_str("found"),
            Self::InvalidName => f.write_str("invalid_name"),
            Self::Unknown => f.write_str("unknown"),
            Self::Unavailable => f.write_str("unavailable"),
        }
    }
}
impl ::std::str::FromStr for PluginCatalogLookupStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "found" => Ok(Self::Found),
            "invalid_name" => Ok(Self::InvalidName),
            "unknown" => Ok(Self::Unknown),
            "unavailable" => Ok(Self::Unavailable),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for PluginCatalogLookupStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for PluginCatalogLookupStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``hermes_cli.plugins_updates.CheckResult.to_json()`` — one plugin's read-only update check\n(``plugins.manage check``); ``update_available`` is None when the check could not tell."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginCheckRow {
    pub class: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub current: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub latest: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub min_hermes: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub needs_fixing: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub reason: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub update_available: ::std::option::Option<bool>,
}
#[doc = "`PluginLiveNow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct PluginLiveNow {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub mcp_servers: ::std::vec::Vec<PluginLiveServer>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub skills: ::std::vec::Vec<PluginLiveSkill>,
}
#[doc = "One plugin MCP server connected at activation: its callable tool names, or the reason it did not connect."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginLiveServer {
    pub connected: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub tools: ::std::vec::Vec<::std::string::String>,
}
#[doc = "One plugin skill usable now through ``skill_view`` (qualified ``<plugin>:<skill>``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginLiveSkill {
    #[serde(default)]
    pub description: ::std::string::String,
    pub name: ::std::string::String,
}
#[doc = "`PluginRestartTarget`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum PluginRestartTarget {
    #[serde(rename = "gateway")]
    Gateway,
    #[serde(rename = "backend")]
    Backend,
}
impl ::std::fmt::Display for PluginRestartTarget {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Gateway => f.write_str("gateway"),
            Self::Backend => f.write_str("backend"),
        }
    }
}
impl ::std::str::FromStr for PluginRestartTarget {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "gateway" => Ok(Self::Gateway),
            "backend" => Ok(Self::Backend),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for PluginRestartTarget {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for PluginRestartTarget {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Open: the plugin's handler owns every other key. ``session_id`` names the session the call\nacts in and passes that session's authorization first."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct PluginRpcParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "One security-scan finding (``hermes_cli.plugins_install_scan``) on a plugin tree the scan blocked."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginScanFinding {
    pub category: ::std::string::String,
    pub description: ::std::string::String,
    pub file: ::std::string::String,
    pub line: i64,
    pub pattern_id: ::std::string::String,
    pub severity: ::std::string::String,
}
#[doc = "`PluginServerRow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginServerRow {
    pub name: ::std::string::String,
    pub sentence: ::std::string::String,
    pub state: PluginServerState,
}
#[doc = "`PluginServerState`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum PluginServerState {
    #[serde(rename = "connected")]
    Connected,
    #[serde(rename = "app_not_running")]
    AppNotRunning,
    #[serde(rename = "hermes_not_connected")]
    HermesNotConnected,
    #[serde(rename = "endpoint_unavailable")]
    EndpointUnavailable,
    #[serde(rename = "no_interactive_session")]
    NoInteractiveSession,
    #[serde(rename = "version_too_old")]
    VersionTooOld,
    #[serde(rename = "missing_app")]
    MissingApp,
    #[serde(rename = "unsupported_gpu")]
    UnsupportedGpu,
    #[serde(rename = "unknown")]
    Unknown,
}
impl ::std::fmt::Display for PluginServerState {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Connected => f.write_str("connected"),
            Self::AppNotRunning => f.write_str("app_not_running"),
            Self::HermesNotConnected => f.write_str("hermes_not_connected"),
            Self::EndpointUnavailable => f.write_str("endpoint_unavailable"),
            Self::NoInteractiveSession => f.write_str("no_interactive_session"),
            Self::VersionTooOld => f.write_str("version_too_old"),
            Self::MissingApp => f.write_str("missing_app"),
            Self::UnsupportedGpu => f.write_str("unsupported_gpu"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}
impl ::std::str::FromStr for PluginServerState {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "connected" => Ok(Self::Connected),
            "app_not_running" => Ok(Self::AppNotRunning),
            "hermes_not_connected" => Ok(Self::HermesNotConnected),
            "endpoint_unavailable" => Ok(Self::EndpointUnavailable),
            "no_interactive_session" => Ok(Self::NoInteractiveSession),
            "version_too_old" => Ok(Self::VersionTooOld),
            "missing_app" => Ok(Self::MissingApp),
            "unsupported_gpu" => Ok(Self::UnsupportedGpu),
            "unknown" => Ok(Self::Unknown),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for PluginServerState {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for PluginServerState {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "One ``config_schema`` key of a plugin manifest, rendered by the Plugins hub\n(``hermes_cli.plugins_settings.plugin_settings_fields``). ``secret`` fields carry no value: ``env``\nnames the ``.env`` variable and ``has_value`` whether it is set."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginSettingField {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub choices: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub default: ::std::option::Option<::serde_json::Value>,
    pub description: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub env: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub has_value: ::std::option::Option<bool>,
    pub key: ::std::string::String,
    pub label: ::std::string::String,
    pub required: bool,
    #[serde(rename = "type")]
    pub type_: PluginSettingFieldType,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub value: ::std::option::Option<::serde_json::Value>,
}
#[doc = "`PluginSettingFieldType`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum PluginSettingFieldType {
    #[serde(rename = "string")]
    String,
    #[serde(rename = "number")]
    Number,
    #[serde(rename = "boolean")]
    Boolean,
    #[serde(rename = "enum")]
    Enum,
    #[serde(rename = "secret")]
    Secret,
    #[serde(rename = "json")]
    Json,
}
impl ::std::fmt::Display for PluginSettingFieldType {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::String => f.write_str("string"),
            Self::Number => f.write_str("number"),
            Self::Boolean => f.write_str("boolean"),
            Self::Enum => f.write_str("enum"),
            Self::Secret => f.write_str("secret"),
            Self::Json => f.write_str("json"),
        }
    }
}
impl ::std::str::FromStr for PluginSettingFieldType {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "string" => Ok(Self::String),
            "number" => Ok(Self::Number),
            "boolean" => Ok(Self::Boolean),
            "enum" => Ok(Self::Enum),
            "secret" => Ok(Self::Secret),
            "json" => Ok(Self::Json),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for PluginSettingFieldType {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for PluginSettingFieldType {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`PluginToolsetRow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginToolsetRow {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub default_platforms: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    pub description: ::std::string::String,
    pub key: ::std::string::String,
    pub label: ::std::string::String,
}
#[doc = "One plugin ``update_all`` tried. ``needs_review``: nothing changed because the update widens the\nplugin or its scan returned caution; the plugin's own ``update`` walks that review."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginUpdateAllRow {
    #[serde(default)]
    pub detail: ::std::string::String,
    pub name: ::std::string::String,
    pub status: PluginUpdateAllStatus,
}
#[doc = "`PluginUpdateAllSkip`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginUpdateAllSkip {
    pub name: ::std::string::String,
    pub reason: ::std::string::String,
}
#[doc = "`PluginUpdateAllStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum PluginUpdateAllStatus {
    #[serde(rename = "updated")]
    Updated,
    #[serde(rename = "current")]
    Current,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "needs_review")]
    NeedsReview,
}
impl ::std::fmt::Display for PluginUpdateAllStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Updated => f.write_str("updated"),
            Self::Current => f.write_str("current"),
            Self::Failed => f.write_str("failed"),
            Self::NeedsReview => f.write_str("needs_review"),
        }
    }
}
impl ::std::str::FromStr for PluginUpdateAllStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "updated" => Ok(Self::Updated),
            "current" => Ok(Self::Current),
            "failed" => Ok(Self::Failed),
            "needs_review" => Ok(Self::NeedsReview),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for PluginUpdateAllStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for PluginUpdateAllStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`PluginsAction`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum PluginsAction {
    #[serde(rename = "list")]
    List,
    #[serde(rename = "toggle")]
    Toggle,
    #[serde(rename = "install")]
    Install,
    #[serde(rename = "inspect")]
    Inspect,
    #[serde(rename = "install_desktop")]
    InstallDesktop,
    #[serde(rename = "remove_desktop")]
    RemoveDesktop,
    #[serde(rename = "update")]
    Update,
    #[serde(rename = "remove")]
    Remove,
    #[serde(rename = "settings")]
    Settings,
    #[serde(rename = "onboarding")]
    Onboarding,
    #[serde(rename = "presence")]
    Presence,
    #[serde(rename = "update_all")]
    UpdateAll,
    #[serde(rename = "auto_update")]
    AutoUpdate,
    #[serde(rename = "check")]
    Check,
}
impl ::std::fmt::Display for PluginsAction {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::List => f.write_str("list"),
            Self::Toggle => f.write_str("toggle"),
            Self::Install => f.write_str("install"),
            Self::Inspect => f.write_str("inspect"),
            Self::InstallDesktop => f.write_str("install_desktop"),
            Self::RemoveDesktop => f.write_str("remove_desktop"),
            Self::Update => f.write_str("update"),
            Self::Remove => f.write_str("remove"),
            Self::Settings => f.write_str("settings"),
            Self::Onboarding => f.write_str("onboarding"),
            Self::Presence => f.write_str("presence"),
            Self::UpdateAll => f.write_str("update_all"),
            Self::AutoUpdate => f.write_str("auto_update"),
            Self::Check => f.write_str("check"),
        }
    }
}
impl ::std::str::FromStr for PluginsAction {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "list" => Ok(Self::List),
            "toggle" => Ok(Self::Toggle),
            "install" => Ok(Self::Install),
            "inspect" => Ok(Self::Inspect),
            "install_desktop" => Ok(Self::InstallDesktop),
            "remove_desktop" => Ok(Self::RemoveDesktop),
            "update" => Ok(Self::Update),
            "remove" => Ok(Self::Remove),
            "settings" => Ok(Self::Settings),
            "onboarding" => Ok(Self::Onboarding),
            "presence" => Ok(Self::Presence),
            "update_all" => Ok(Self::UpdateAll),
            "auto_update" => Ok(Self::AutoUpdate),
            "check" => Ok(Self::Check),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for PluginsAction {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for PluginsAction {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`PluginsListParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct PluginsListParams(pub ::serde_json::Map<::std::string::String, ::serde_json::Value>);
impl ::std::ops::Deref for PluginsListParams {
    type Target = ::serde_json::Map<::std::string::String, ::serde_json::Value>;
    fn deref(&self) -> &::serde_json::Map<::std::string::String, ::serde_json::Value> {
        &self.0
    }
}
impl ::std::convert::From<PluginsListParams>
    for ::serde_json::Map<::std::string::String, ::serde_json::Value>
{
    fn from(value: PluginsListParams) -> Self {
        value.0
    }
}
impl ::std::convert::From<::serde_json::Map<::std::string::String, ::serde_json::Value>>
    for PluginsListParams
{
    fn from(value: ::serde_json::Map<::std::string::String, ::serde_json::Value>) -> Self {
        Self(value)
    }
}
#[doc = "`PluginsListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginsListResult {
    pub plugins: ::std::vec::Vec<LegacyPluginRow>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub portable_mcp_servers: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub toolsets: ::std::option::Option<::std::vec::Vec<PluginToolsetRow>>,
}
#[doc = "``toggle``: ``key``/``name`` + ``enable``; ``install``: ``identifier``/``repo`` or ``catalog_name``\n(+ ``force``, ``enable``, ``ref``, ``inspected_sha`` = the commit ``inspect`` read: a custom source with no\n``ref`` whose branch moved since is refused); ``inspect``: ``identifier``/``repo`` or ``catalog_name``;\n``install_desktop``: ``identifier``/``repo`` (any source ``install`` takes) or ``catalog_name``, always\nwith ``ref`` (the commit ``inspect`` read and the dialog showed; another commit is refused) (+ ``force``) — the desktop half onto\nthe host that serves this client; ``remove_desktop``: ``name``\n(+ ``force`` for a package's own half); ``update``: ``name`` (+ ``accept_capabilities`` to apply a re-pin\nthat widened the plugin after the user confirmed the ``delta``, + ``force`` to apply an update whose\nsecurity scan returned caution after the user saw the findings); ``remove``: ``name`` (user installs only);\n``settings``: ``key`` + ``values`` (``{setting_key: value}``, non-secret schema keys only);\n``presence``: ``names`` (catalog names, answered in that order); ``update_all``: no fields;\n``auto_update``: ``enable`` to set ``plugins.auto_apply`` (omit to read it); ``check``: no fields."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PluginsManageParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub accept_capabilities: ::std::option::Option<bool>,
    #[serde(default = "defaults::plugins_manage_params_action")]
    pub action: PluginsAction,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub catalog_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub enable: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub force: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub identifier: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub inspected_sha: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub names: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(rename = "ref", skip_serializing_if = "::std::option::Option::is_none")]
    pub ref_: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub repo: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub values:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
}
impl ::std::default::Default for PluginsManageParams {
    fn default() -> Self {
        Self {
            accept_capabilities: Default::default(),
            action: defaults::plugins_manage_params_action(),
            catalog_name: Default::default(),
            enable: Default::default(),
            force: Default::default(),
            identifier: Default::default(),
            inspected_sha: Default::default(),
            key: Default::default(),
            name: Default::default(),
            names: Default::default(),
            profile: Default::default(),
            ref_: Default::default(),
            repo: Default::default(),
            values: Default::default(),
        }
    }
}
#[doc = "``list`` → ``plugins`` + counts; ``toggle`` → ``ok``/``unchanged``/``restart_required``/``name``\n(the canonical key written)/``plugin``; ``install`` → ``hermes_cli.plugins_cmd.dashboard_install_plugin``'s\nok payload; ``inspect`` → ``ok``/``agent``/``desktop``/``agent_name``/``desktop_name``/``sha`` (the commit\nread)/``warnings``/``insecure`` or ``ok=false`` + ``error``; ``toggle``/``install``/``update`` that loaded a plugin also carry ``gateway_reloaded`` (the\nrunning gateway picked it up and re-wired its handlers) and ``activation`` — the honest split of what is\nlive now vs deferred, so ``restart_required`` is True only when no gateway answered or the running\ngateway/backend cannot import the plugin's Python dependencies (``activation.missing_dependencies``); ``update`` → ``ok``/``unchanged``/``sha``, or ``ok=false`` + ``consent_required`` with the\n``delta`` (``{surface: [added...]}``) / ``delta_lines`` a widened pin adds — nothing changed until the\nclient retries with ``accept_capabilities`` — or ``ok=false`` + ``scan_blocked`` with ``scan_verdict`` /\n``scan_findings`` (retry a caution verdict with ``force``); ``remove`` → ``ok``/``name`` plus\n``cleared_memory_provider`` when the removed plugin was the live ``memory.provider``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct PluginsManageResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub activation: ::std::option::Option<PluginActivation>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub after_install_path: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub agent: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub agent_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub auto_apply: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub bundled_count: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub check_hours: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub check_results: ::std::option::Option<::std::vec::Vec<PluginCheckRow>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cleared_memory_provider: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub consent_required: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub current: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub delta: ::std::option::Option<
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    >,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub delta_lines: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub desktop: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub desktop_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub enabled: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub gateway_reloaded: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub insecure: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub known_issues: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub missing_env: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ok: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub onboarding: ::std::option::Option<::std::vec::Vec<OnboardingCatalogPlugin>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paired_with_agent: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub path: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plugin: ::std::option::Option<AgentPluginRow>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plugin_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plugins: ::std::option::Option<::std::vec::Vec<AgentPluginRow>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub presence: ::std::option::Option<::std::vec::Vec<CatalogPluginPresence>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub python_dependencies: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub restart_required: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub results: ::std::option::Option<::std::vec::Vec<PluginUpdateAllRow>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scan_blocked: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scan_findings: ::std::option::Option<::std::vec::Vec<PluginScanFinding>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scan_verdict: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub sha: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skipped: ::std::option::Option<::std::vec::Vec<PluginUpdateAllSkip>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub unchanged: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub unpaired_from: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub user_count: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub warnings: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub written: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "``tools/drive_preview_tool.py`` and ``tools/annotate_preview_tool.py`` field sets."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PreviewActRequestParams {
    pub action: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub allow_shortcut: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub amount: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub full: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub max: ::std::option::Option<i64>,
    #[serde(rename = "ref", skip_serializing_if = "::std::option::Option::is_none")]
    pub ref_: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub selector: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub submit: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub to: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub vault: ::std::option::Option<PreviewVaultOperation>,
}
#[doc = "``tools/preview_tool.py``; ``url`` '' closes every tab."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct PreviewClosePayload {
    #[serde(default)]
    pub url: ::std::string::String,
}
#[doc = "``tools/open_preview_tool.py``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PreviewOpenPayload {
    #[serde(default)]
    pub label: ::std::string::String,
    pub url: ::std::string::String,
}
#[doc = "`PreviewRestartParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PreviewRestartParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    pub url: ::std::string::String,
}
#[doc = "``methods_prompt`` restart body + ``agent_callbacks._preview_restart_callbacks``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PreviewRestartProgressPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub level: ::std::option::Option<::std::string::String>,
    pub task_id: ::std::string::String,
    pub text: ::std::string::String,
}
#[doc = "Internal vault transport, never arguments exposed to the model."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PreviewVaultOperation {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub expression: ::std::option::Option<::std::string::String>,
    pub operation: Operation,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub target: ::std::option::Option<::std::string::String>,
}
#[doc = "`PrimaryKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum PrimaryKind {
    #[serde(rename = "cloud")]
    Cloud,
    #[serde(rename = "local")]
    Local,
    #[serde(rename = "remote")]
    Remote,
    #[serde(rename = "ssh")]
    Ssh,
    #[serde(rename = "unknown")]
    Unknown,
}
impl ::std::fmt::Display for PrimaryKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Cloud => f.write_str("cloud"),
            Self::Local => f.write_str("local"),
            Self::Remote => f.write_str("remote"),
            Self::Ssh => f.write_str("ssh"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}
impl ::std::str::FromStr for PrimaryKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "cloud" => Ok(Self::Cloud),
            "local" => Ok(Self::Local),
            "remote" => Ok(Self::Remote),
            "ssh" => Ok(Self::Ssh),
            "unknown" => Ok(Self::Unknown),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for PrimaryKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for PrimaryKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::default::Default for PrimaryKind {
    fn default() -> Self {
        PrimaryKind::Unknown
    }
}
#[doc = "``terminal_backends/process_registry.py::list_sessions`` row plus the gateway's ``output_tail``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProcessEntry {
    #[serde(default)]
    pub command: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub completion_reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub detached: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub exit_code: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub exited_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub notify_on_complete: ::std::option::Option<bool>,
    #[serde(default)]
    pub output_preview: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub output_tail: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub owner_task_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pid: ::std::option::Option<i64>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_scoped: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_epoch: ::std::option::Option<f64>,
    #[serde(default = "defaults::process_entry_status")]
    pub status: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub uptime_seconds: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub watch_hit: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub watch_patterns: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "`ProcessKillParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProcessKillParams {
    pub process_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "``terminal_backends/process_registry.py::kill_process`` snapshot; ``error`` rides on the failure statuses."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProcessKillResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub command: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub completion_reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub exit_code: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub output: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    pub status: ProcessKillStatus,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub termination_source: ::std::option::Option<::std::string::String>,
}
#[doc = "`ProcessKillStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ProcessKillStatus {
    #[serde(rename = "killed")]
    Killed,
    #[serde(rename = "already_exited")]
    AlreadyExited,
    #[serde(rename = "not_found")]
    NotFound,
    #[serde(rename = "error")]
    Error,
}
impl ::std::fmt::Display for ProcessKillStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Killed => f.write_str("killed"),
            Self::AlreadyExited => f.write_str("already_exited"),
            Self::NotFound => f.write_str("not_found"),
            Self::Error => f.write_str("error"),
        }
    }
}
impl ::std::str::FromStr for ProcessKillStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "killed" => Ok(Self::Killed),
            "already_exited" => Ok(Self::AlreadyExited),
            "not_found" => Ok(Self::NotFound),
            "error" => Ok(Self::Error),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ProcessKillStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ProcessKillStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ProcessListParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProcessListParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`ProcessListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProcessListResult {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub processes: ::std::vec::Vec<ProcessEntry>,
}
#[doc = "`ProcessStopParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProcessStopParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`ProcessStopResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProcessStopResult {
    #[serde(default)]
    pub delegations: i64,
    pub killed: i64,
}
#[doc = "The profile's \"Bot Chat\" registry row; ``resolved_id`` is the live compression tip."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfileCanonicalSession {
    pub id: ::std::string::String,
    #[serde(default = "defaults::profile_canonical_session_last_active")]
    pub last_active: LastActive,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub live_message_count: ::std::option::Option<i64>,
    #[serde(default)]
    pub message_count: i64,
    #[serde(default)]
    pub preview: ::std::string::String,
    pub resolved_id: ::std::string::String,
    #[serde(default)]
    pub root_title: ::std::string::String,
    #[serde(default = "defaults::profile_canonical_session_started_at")]
    pub started_at: StartedAt,
    #[serde(default)]
    pub title: ::std::string::String,
}
#[doc = "What ``hermes profile create`` prints about a new profile, read on the machine (and in the\nprofile scope) that made it: built after a local create, or sent by the gateway that made it\n(``profiles.create`` with ``report``). The contract uses this type itself; a stdlib dataclass, so a\nlocal create never loads pydantic. A client treats a receipt missing a field, or with a wrong type,\nas an unknown outcome."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfileCreateReceipt {
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub alias_collision: ::std::option::Option<::std::string::String>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub alias_path: ::std::option::Option<::std::string::String>,
    pub channels_left_behind: ::std::vec::Vec<::std::string::String>,
    pub cloned_plugins: ::std::vec::Vec<::std::string::String>,
    pub display_path: ::std::string::String,
    pub launch_label: ::std::string::String,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub memory_provider: ::std::option::Option<::std::string::String>,
    pub mirrored:
        ::std::collections::HashMap<::std::string::String, ProfileCreateReceiptMirroredValue>,
    pub path: ::std::string::String,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub served_now: ::std::option::Option<bool>,
    pub shared_channels: ::std::vec::Vec<::std::string::String>,
    pub skills_opted_out: bool,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub skills_synced: ::std::option::Option<i64>,
    pub source_label: ::std::string::String,
    pub warnings: ::std::vec::Vec<::std::string::String>,
}
#[doc = "`ProfileCreateReceiptMirroredValue`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum ProfileCreateReceiptMirroredValue {
    Boolean(bool),
    String(::std::string::String),
}
impl ::std::fmt::Display for ProfileCreateReceiptMirroredValue {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match self {
            Self::Boolean(x) => x.fmt(f),
            Self::String(x) => x.fmt(f),
        }
    }
}
impl ::std::convert::From<bool> for ProfileCreateReceiptMirroredValue {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "What was copied from the launch profile; ``auth`` is ``\"shared\"`` when the new profile has no\nauth.json of its own and reads the default root's."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfileMirrored {
    #[serde(default = "defaults::profile_mirrored_auth")]
    pub auth: Auth,
    #[serde(default)]
    pub env: bool,
    #[serde(default)]
    pub model_inherited: bool,
    #[serde(default)]
    pub voice: bool,
}
impl ::std::default::Default for ProfileMirrored {
    fn default() -> Self {
        Self {
            auth: defaults::profile_mirrored_auth(),
            env: Default::default(),
            model_inherited: Default::default(),
            voice: Default::default(),
        }
    }
}
#[doc = "`ProfileModelPin`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProfileModelPin {
    #[serde(default)]
    pub default: ::std::string::String,
    #[serde(default)]
    pub provider: ::std::string::String,
}
#[doc = "`ProfileNameParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProfileNameParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "Any method the desktop may route to a named profile (``requestGatewayForProfile`` adds ``profile``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProfileParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "One roster row; the session fields are present only with ``include_sessions``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfileRow {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub canonical_session: ::std::option::Option<ProfileCanonicalSession>,
    #[serde(default)]
    pub description: ::std::string::String,
    #[serde(default)]
    pub display_name: ::std::string::String,
    #[serde(default)]
    pub has_avatar: bool,
    #[serde(default)]
    pub is_default: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_session: ::std::option::Option<ProfileSessionPreview>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    pub path: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub previous_names: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub skill_count: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ui_meta:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub ui_meta_revisions: ::std::collections::HashMap<::std::string::String, i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub worker_session: ::std::option::Option<ProfileWorkerSession>,
}
#[doc = "Newest human-facing session of a profile (``_latest_profile_session_rows``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfileSessionPreview {
    pub id: ::std::string::String,
    #[serde(default = "defaults::profile_session_preview_last_active")]
    pub last_active: LastActive,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub live_message_count: ::std::option::Option<i64>,
    #[serde(default)]
    pub message_count: i64,
    #[serde(default)]
    pub preview: ::std::string::String,
    #[serde(default = "defaults::profile_session_preview_started_at")]
    pub started_at: StartedAt,
    #[serde(default)]
    pub title: ::std::string::String,
}
#[doc = "Per-profile delta inside a ``sessions.changed`` broadcast."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfileSessionsChangePayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub deleted_ids: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(default)]
    pub full_refresh: bool,
    pub profile: ::std::string::String,
    pub seq: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_ids: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(default)]
    pub tree_changed: bool,
}
#[doc = "Newest kanban/tool worker row, so rosters can show a profile as working."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfileWorkerSession {
    pub id: ::std::string::String,
    #[serde(default = "defaults::profile_worker_session_last_active")]
    pub last_active: LastActive,
    #[serde(default)]
    pub source: ::std::string::String,
    #[serde(default)]
    pub title: ::std::string::String,
}
#[doc = "Per-section outcome; only the sections the request carried are present."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProfilesConfigureApplied {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub description: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mcp_servers: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skills: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub soul: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub toolsets: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ui_meta: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ui_meta_conflicts:
        ::std::option::Option<::std::collections::HashMap<::std::string::String, UiMetaConflict>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ui_meta_revisions:
        ::std::option::Option<::std::collections::HashMap<::std::string::String, i64>>,
}
#[doc = "Sections are independent; ``ui_meta_expected_revisions`` is a per-key compare-and-swap."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfilesConfigureParams {
    #[serde(default = "defaults::profiles_configure_params_confirm_expensive_model")]
    pub confirm_expensive_model: ConfirmExpensiveModel,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub description: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub disabled_skills: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub enabled_mcp_servers: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub enabled_toolsets: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub soul: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ui_meta:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ui_meta_expected_revisions:
        ::std::option::Option<::std::collections::HashMap<::std::string::String, i64>>,
}
impl ::std::default::Default for ProfilesConfigureParams {
    fn default() -> Self {
        Self {
            confirm_expensive_model: defaults::profiles_configure_params_confirm_expensive_model(),
            description: Default::default(),
            disabled_skills: Default::default(),
            enabled_mcp_servers: Default::default(),
            enabled_toolsets: Default::default(),
            model: Default::default(),
            name: Default::default(),
            profile: Default::default(),
            provider: Default::default(),
            soul: Default::default(),
            ui_meta: Default::default(),
            ui_meta_expected_revisions: Default::default(),
        }
    }
}
#[doc = "``confirm_required`` mirrors ``config.set``: a guarded model pick wrote nothing yet."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfilesConfigureResult {
    pub applied: ProfilesConfigureApplied,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub confirm_message: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub confirm_required: ::std::option::Option<bool>,
    pub ok: bool,
}
#[doc = "``clone_from`` omitted = fresh profile + bundled skills (with ``clone_all``: a full copy of the\nactive profile, no bundled skills); ``mirror_credentials`` and\n``share_auth`` default on (the bot page's defaults) so a headless bot has a provider."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfilesCreateParams {
    #[serde(default = "defaults::profiles_create_params_clone_all")]
    pub clone_all: CloneAll,
    #[serde(default = "defaults::profiles_create_params_clone_channels")]
    pub clone_channels: CloneChannels,
    #[serde(default = "defaults::profiles_create_params_clone_config")]
    pub clone_config: CloneConfig,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub clone_from: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub description: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::profiles_create_params_mirror_credentials")]
    pub mirror_credentials: MirrorCredentials,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(default = "defaults::profiles_create_params_no_alias")]
    pub no_alias: NoAlias,
    #[serde(default = "defaults::profiles_create_params_no_skills")]
    pub no_skills: NoSkills,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::profiles_create_params_report")]
    pub report: Report,
    #[serde(default = "defaults::profiles_create_params_share_auth")]
    pub share_auth: ShareAuth,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub soul: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::profiles_create_params_sync_imports")]
    pub sync_imports: SyncImports,
}
#[doc = "`ProfilesCreateResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfilesCreateResult {
    pub mirrored: ProfileMirrored,
    #[serde(default)]
    pub model_set: bool,
    pub name: ::std::string::String,
    #[serde(default = "defaults::default_bool::<true>")]
    pub ok: bool,
    pub path: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub receipt: ::std::option::Option<ProfileCreateReceipt>,
    #[serde(default)]
    pub soul_written: bool,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub warnings: ::std::vec::Vec<::std::string::String>,
}
#[doc = "Editor snapshot; ``toolsets_pinned`` says whether ``tools.enabled_toolsets`` is explicit."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfilesDescribeResult {
    #[serde(default)]
    pub description: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub mcp_servers: ::std::vec::Vec<McpServerEntry>,
    pub model: ProfileModelPin,
    pub name: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub skills: ::std::vec::Vec<CapabilityEntry>,
    #[serde(default)]
    pub soul: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub toolsets: ::std::vec::Vec<ToolsetEntry>,
    #[serde(default)]
    pub toolsets_pinned: bool,
}
#[doc = "`ProfilesGetAssetParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProfilesGetAssetParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub asset: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "Absent is ``found: false``, not an error."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfilesGetAssetResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub data: ::std::option::Option<::std::string::String>,
    pub found: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mime: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub size: ::std::option::Option<i64>,
}
#[doc = "`ProfilesListParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfilesListParams {
    #[serde(default = "defaults::profiles_list_params_include_sessions")]
    pub include_sessions: IncludeSessions,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for ProfilesListParams {
    fn default() -> Self {
        Self {
            include_sessions: defaults::profiles_list_params_include_sessions(),
            profile: Default::default(),
        }
    }
}
#[doc = "``bot_mode_protocol`` tells clients this backend injects the teammate protocol itself;\n``install_id`` (as on ``/api/status``) names the machine that answered."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfilesListResult {
    #[serde(default = "defaults::default_bool::<true>")]
    pub bot_mode_protocol: bool,
    #[serde(default)]
    pub install_id: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub profiles: ::std::vec::Vec<ProfileRow>,
}
impl ::std::default::Default for ProfilesListResult {
    fn default() -> Self {
        Self {
            bot_mode_protocol: defaults::default_bool::<true>(),
            install_id: Default::default(),
            profiles: Default::default(),
        }
    }
}
#[doc = "``data`` is a data URL or bare base64 (PNG/JPEG/WebP, sniffed); ``clear`` deletes instead."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfilesSetAssetParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub asset: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::profiles_set_asset_params_clear")]
    pub clear: Clear,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub data: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for ProfilesSetAssetParams {
    fn default() -> Self {
        Self {
            asset: Default::default(),
            clear: defaults::profiles_set_asset_params_clear(),
            data: Default::default(),
            name: Default::default(),
            profile: Default::default(),
        }
    }
}
#[doc = "`ProfilesSetAssetResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProfilesSetAssetResult {
    pub asset: ::std::string::String,
    #[serde(default = "defaults::default_bool::<true>")]
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub removed: ::std::option::Option<i64>,
    #[serde(default)]
    pub size: i64,
}
#[doc = "``agent/coding_context.py::project_facts_for`` — the system prompt's coding-context detection."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectFacts {
    #[serde(rename = "contextFiles")]
    pub context_files: ::std::vec::Vec<::std::string::String>,
    pub manifests: ::std::vec::Vec<::std::string::String>,
    #[serde(rename = "packageManagers")]
    pub package_managers: ::std::vec::Vec<::std::string::String>,
    pub root: ::std::string::String,
    #[serde(rename = "verifyCommands")]
    pub verify_commands: ::std::vec::Vec<::std::string::String>,
}
#[doc = "`ProjectFactsParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProjectFactsParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "``facts`` null outside a workspace (or when detection failed)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProjectFactsResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub facts: ::std::option::Option<ProjectFacts>,
}
#[doc = "``hermes_cli/projects_db.py::ProjectFolder.to_dict``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectFolder {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub added_at: ::std::option::Option<i64>,
    #[serde(default)]
    pub is_primary: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub label: ::std::option::Option<::std::string::String>,
    pub path: ::std::string::String,
}
#[doc = "`ProjectFolderParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectFolderParams {
    pub id: ::std::string::String,
    pub path: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "Any method addressed at one stored project (``5062`` when the id resolves to nothing)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectIdParams {
    pub id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "``hermes_cli/projects_db.py::Project.to_dict`` — one stored project with its folders."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectInfo {
    #[serde(default)]
    pub archived: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub board_slug: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub color: ::std::option::Option<::std::string::String>,
    pub created_at: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub description: ::std::option::Option<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub folders: ::std::vec::Vec<ProjectFolder>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub icon: ::std::option::Option<::std::string::String>,
    pub id: ::std::string::String,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub primary_path: ::std::option::Option<::std::string::String>,
    pub slug: ::std::string::String,
}
#[doc = "``tui_gateway/server.py::_project_info_for_cwd``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectRef {
    pub id: ::std::string::String,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub primary_path: ::std::option::Option<::std::string::String>,
    pub slug: ::std::string::String,
}
#[doc = "`ProjectResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectResult {
    pub project: ProjectInfo,
}
#[doc = "One branch / worktree / kanban lane inside a repo; ``sessions`` is empty unless hydrated."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectTreeLane {
    pub id: ::std::string::String,
    #[serde(rename = "isGit", default = "defaults::default_bool::<true>")]
    pub is_git: bool,
    #[serde(rename = "isKanban", default)]
    pub is_kanban: bool,
    #[serde(rename = "isMain", default)]
    pub is_main: bool,
    pub label: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub path: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "sessionCount",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub session_count: ::std::option::Option<i64>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub sessions: ::std::vec::Vec<ProjectTreeSession>,
}
#[doc = "``project_tree._project_node`` — explicit, auto (git root) or the synthetic Home bucket."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectTreeNode {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub color: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "hasMore",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub has_more: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub icon: ::std::option::Option<::std::string::String>,
    pub id: ::std::string::String,
    #[serde(rename = "isAuto", default)]
    pub is_auto: bool,
    #[serde(rename = "isNoProject", default)]
    pub is_no_project: bool,
    pub label: ::std::string::String,
    #[serde(
        rename = "lastActive",
        default = "defaults::project_tree_node_last_active"
    )]
    pub last_active: f64,
    #[serde(
        rename = "nextCursor",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub next_cursor: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub path: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "previewSessions",
        default,
        skip_serializing_if = "::std::vec::Vec::is_empty"
    )]
    pub preview_sessions: ::std::vec::Vec<ProjectTreeSession>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub repos: ::std::vec::Vec<ProjectTreeRepo>,
    #[serde(rename = "sessionCount", default)]
    pub session_count: i64,
    #[serde(
        rename = "sessionIds",
        default,
        skip_serializing_if = "::std::vec::Vec::is_empty"
    )]
    pub session_ids: ::std::vec::Vec<::std::string::String>,
    #[serde(
        rename = "shelfSessions",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub shelf_sessions: ::std::option::Option<::std::vec::Vec<ProjectTreeSession>>,
    #[serde(
        rename = "totalCostUsd",
        default = "defaults::project_tree_node_total_cost_usd"
    )]
    pub total_cost_usd: f64,
    #[serde(rename = "totalTokens", default)]
    pub total_tokens: i64,
}
#[doc = "`ProjectTreeRepo`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectTreeRepo {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub groups: ::std::vec::Vec<ProjectTreeLane>,
    pub id: ::std::string::String,
    pub label: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub path: ::std::option::Option<::std::string::String>,
    #[serde(rename = "sessionCount", default)]
    pub session_count: i64,
}
#[doc = "``methods_projects._project_tree_row`` + ``project_tree.stamp_profile``: the minimal row the\nsidebar renders, stamped with the profile it belongs to."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectTreeSession {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub actual_cost_usd: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub archived: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub continuation_kind: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ended_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub estimated_cost_usd: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub git_branch: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub git_repo_root: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub handoff_platform: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub handoff_state: ::std::option::Option<::std::string::String>,
    pub id: ::std::string::String,
    #[serde(default)]
    pub input_tokens: i64,
    #[serde(default)]
    pub is_active: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_active: ::std::option::Option<f64>,
    #[serde(
        rename = "_lineage_ids",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub lineage_ids: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(
        rename = "_lineage_root_id",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub lineage_root_id: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub message_count: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub output_tokens: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub parent_session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pinned: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub preview: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub project_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub tool_call_count: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub unread: ::std::option::Option<bool>,
}
#[doc = "`ProjectsAddFolderParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectsAddFolderParams {
    pub id: ::std::string::String,
    #[serde(default)]
    pub is_primary: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub label: ::std::option::Option<::std::string::String>,
    pub path: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`ProjectsArchiveParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectsArchiveParams {
    pub id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub restore: bool,
}
#[doc = "``change_watcher._projects_changed_payload``: names affected profile(s) and monotonic\nper-profile ``seq`` when ``projects.db`` moves. Empty ``{}`` remains valid for older gateways."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProjectsChangedPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub broadcast_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub full_refresh: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile_seqs:
        ::std::option::Option<::std::collections::HashMap<::std::string::String, i64>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profiles: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "``use`` also activates the new project."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectsCreateParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub board_slug: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub color: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub description: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub folders: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub icon: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub primary_path: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub slug: ::std::option::Option<::std::string::String>,
    #[serde(rename = "use", default)]
    pub use_: bool,
}
#[doc = "``scan`` asks the host to walk the policy roots itself (remote-gateway desktop)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProjectsDiscoverReposParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub scan: bool,
}
#[doc = "`ProjectsDiscoverReposResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectsDiscoverReposResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub discovery_policy: ::std::option::Option<RepoDiscoveryPolicy>,
    pub repos: ::std::vec::Vec<DiscoveredRepo>,
}
#[doc = "Absent ``cwd`` resolves the gateway's default completion cwd."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProjectsForCwdParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`ProjectsForCwdResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectsForCwdResult {
    #[serde(default)]
    pub branch: ::std::string::String,
    pub cwd: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub project: ::std::option::Option<ProjectInfo>,
}
#[doc = "``methods_projects._projects_payload``: every project (archived included) + the active id."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectsPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub active_id: ::std::option::Option<::std::string::String>,
    pub projects: ::std::vec::Vec<ProjectInfo>,
}
#[doc = "`ProjectsProjectSessionsParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectsProjectSessionsParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cursor: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub limit: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pinned_ids: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub project_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_limit: ::std::option::Option<i64>,
}
#[doc = "`ProjectsProjectSessionsResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProjectsProjectSessionsResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub project: ::std::option::Option<ProjectTreeNode>,
}
#[doc = "Repos as ``{root, label}`` objects or bare root strings; entries without a root are skipped."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProjectsRecordReposParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub discovery_policy: ::std::option::Option<RepoDiscoveryPolicyParams>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub repos: ::std::option::Option<::std::vec::Vec<ProjectsRecordReposParamsReposItem>>,
}
#[doc = "`ProjectsRecordReposParamsReposItem`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum ProjectsRecordReposParamsReposItem {
    RecordRepoItem(RecordRepoItem),
    String(::std::string::String),
}
impl ::std::convert::From<RecordRepoItem> for ProjectsRecordReposParamsReposItem {
    fn from(value: RecordRepoItem) -> Self {
        Self::RecordRepoItem(value)
    }
}
#[doc = "`ProjectsRecordReposResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectsRecordReposResult {
    pub accepted: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub discovery_policy: ::std::option::Option<RepoDiscoveryPolicy>,
    pub repos: ::std::vec::Vec<DiscoveredRepo>,
}
#[doc = "No ``id`` (or null) clears the active project."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProjectsSetActiveParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`ProjectsTreeParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProjectsTreeParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub per_project_limit: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pinned_ids: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub preview_limit: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_limit: ::std::option::Option<i64>,
}
#[doc = "`ProjectsTreeResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectsTreeResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub active_id: ::std::option::Option<::std::string::String>,
    pub projects: ::std::vec::Vec<ProjectTreeNode>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub scoped_session_ids: ::std::vec::Vec<::std::string::String>,
}
#[doc = "Absent keys are left untouched; ``''`` clears ``color`` / ``icon``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProjectsUpdateParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub board_slug: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub color: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub description: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub icon: ::std::option::Option<::std::string::String>,
    pub id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "``agent.prompt_cache_clock.cache_window``: until when the session's cached prompt prefix is warm.\n``guaranteed_until``: the whole prefix is warm before it (a documented minimum or a proven tier);\n``estimated_until``: certainly gone after it; between the two it may still be warm. ``coverage``\nmaps each cached tier to its deadline. ``confidence`` is ``proven`` | ``declared`` | ``assumed`` |\n``unknown``; times are epoch seconds."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PromptCacheWindow {
    pub confidence: ::std::string::String,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub coverage: ::std::collections::HashMap<::std::string::String, f64>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub estimated_until: ::std::option::Option<f64>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub guaranteed_until: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub learned: ::std::option::Option<::std::string::String>,
    pub reason: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub refreshed_at: ::std::option::Option<f64>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub tier: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub tier_pending: bool,
    #[serde(default)]
    pub warming_off: bool,
}
#[doc = "`PromptCancelParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PromptCancelParams {
    pub admission_id: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "`PromptReceiptParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PromptReceiptParams {
    pub admission_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub include_result: ::std::option::Option<bool>,
    pub session_id: ::std::string::String,
}
#[doc = "``result`` / ``usage``: the structured turn result committed at settlement, only with\n``include_result`` on a terminal admission that saved one."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PromptReceiptResult {
    pub admission_id: ::std::string::String,
    pub authority_epoch: i64,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub execution_generation: ::std::option::Option<i64>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub outcome: ::std::option::Option<::std::string::String>,
    #[serde(rename = "ref")]
    pub ref_: CanonicalSessionRef,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub result: ::std::option::Option<::serde_json::Value>,
    pub sequence: i64,
    pub status: Status,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage: ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
}
#[doc = "`PromptResolveUnknownParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PromptResolveUnknownParams {
    pub admission_id: ::std::string::String,
    pub execution_generation: i64,
    pub session_id: ::std::string::String,
}
#[doc = "`PromptResponseResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PromptResponseResult {
    pub prompt_id: ::std::string::String,
    pub status: PromptResponseResultStatus,
}
#[doc = "`PromptResponseResultStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum PromptResponseResultStatus {
    #[serde(rename = "resolved")]
    Resolved,
    #[serde(rename = "already_resolved")]
    AlreadyResolved,
}
impl ::std::fmt::Display for PromptResponseResultStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Resolved => f.write_str("resolved"),
            Self::AlreadyResolved => f.write_str("already_resolved"),
        }
    }
}
impl ::std::str::FromStr for PromptResponseResultStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "resolved" => Ok(Self::Resolved),
            "already_resolved" => Ok(Self::AlreadyResolved),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for PromptResponseResultStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for PromptResponseResultStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``text`` is normally a string; the relay / hosted paths may hand a structured (parts list)\npayload, and the busy path renders it. Truncation (rewind / edit / regenerate) needs explicit\nconsent: ``confirm_truncate`` plus one durable target (``truncate_before_row_id`` preferred,\n``truncate_before_message_id``, or the legacy ``truncate_before_user_ordinal``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PromptSubmitParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub confirm_deep_truncate: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub confirm_empty_truncate: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub confirm_truncate: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_kind: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub interrupted: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub queued: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rebind_survivor_row_ids: ::std::option::Option<::std::vec::Vec<i64>>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub surface: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::prompt_submit_params_text")]
    pub text: ::serde_json::Value,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title_preview: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub truncate_before_message_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub truncate_before_row_id: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub truncate_before_user_ordinal: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub voice_context: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub voice_turn: ::std::option::Option<bool>,
}
#[doc = "``status`` is absent only on the typed-stop-phrase reply (``voice_stopped``). After a\ntruncation the survivor row ids let the client rebind its cached ``rowId``s (``None`` map\nentries: drop the cached id). ``turn_isolation`` marks a compute-host dispatch."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct PromptSubmitResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub admission_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub forwarded: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<PromptSubmitStatus>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub survivor_row_id_map: ::std::option::Option<
        ::std::collections::HashMap<::std::string::String, ::std::option::Option<i64>>,
    >,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub survivor_user_row_ids: ::std::option::Option<::std::vec::Vec<::std::option::Option<i64>>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub turn_isolation: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub user_row_id: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub voice_stopped: ::std::option::Option<bool>,
}
#[doc = "`PromptSubmitStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum PromptSubmitStatus {
    #[serde(rename = "streaming")]
    Streaming,
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "steered")]
    Steered,
    #[serde(rename = "redirected")]
    Redirected,
}
impl ::std::fmt::Display for PromptSubmitStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Streaming => f.write_str("streaming"),
            Self::Queued => f.write_str("queued"),
            Self::Steered => f.write_str("steered"),
            Self::Redirected => f.write_str("redirected"),
        }
    }
}
impl ::std::str::FromStr for PromptSubmitStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "streaming" => Ok(Self::Streaming),
            "queued" => Ok(Self::Queued),
            "steered" => Ok(Self::Steered),
            "redirected" => Ok(Self::Redirected),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for PromptSubmitStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for PromptSubmitStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``hermes_cli/inventory.py::_apply_limits`` — ``account``: the whole login is rate-limited until\n``resets_at`` (ISO, absent when unknown); ``models``: only these models are, each until its time."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProviderLimit {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub models: ::std::option::Option<
        ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    >,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resets_at: ::std::option::Option<::std::string::String>,
    pub scope: ProviderLimitScope,
}
#[doc = "`ProviderLimitScope`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ProviderLimitScope {
    #[serde(rename = "account")]
    Account,
    #[serde(rename = "models")]
    Models,
}
impl ::std::fmt::Display for ProviderLimitScope {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Account => f.write_str("account"),
            Self::Models => f.write_str("models"),
        }
    }
}
impl ::std::str::FromStr for ProviderLimitScope {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "account" => Ok(Self::Account),
            "models" => Ok(Self::Models),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ProviderLimitScope {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ProviderLimitScope {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``hermes_cli/inventory.py::_apply_usage`` — the provider's subscription usage, from cache.\n\nMulti-entry credential pools carry ``accounts`` (one row per account; the legacy ``windows``\nstays EMPTY there — a provider-wide percentage across different logins would be fabricated).\nSingle-account providers keep the legacy ``windows`` gauge."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ProviderUsage {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub accounts: ::std::option::Option<::std::vec::Vec<ProviderUsageAccount>>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub windows: ::std::vec::Vec<ProviderUsageWindow>,
}
#[doc = "One account of a provider's credential pool (``hermes_cli/inventory.py::_pool_usage_accounts``).\n``id`` is a stable non-secret account identity (never a key or URL); ``label`` may be empty (UI\nfalls back to a localized \"Account N\"). ``windows`` is empty while the account's usage is not\nyet known — state carries the meaning, never a fabricated gauge.\n\n``state``: ``ready`` — live quota below the cap (numeric windows present); ``limited`` — a live\ncredential-wide cooldown or exhausted account-scoped quota windows; ``unknown`` — no live\nnumeric windows (failed/empty fetch, stale snapshot, provider without a usage API);\n``unavailable`` — DEAD auth row (kept visible, never a quota row).\n\n``resets_at``: for a limited account, the LATEST of its exhausted account-scoped windows (or a\nlive cooldown when later); ``None`` when unknown (the frontend renders its own advisory, e.g.\nthe earliest limited sibling)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProviderUsageAccount {
    pub id: ::std::string::String,
    #[serde(default)]
    pub label: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resets_at: ::std::option::Option<::std::string::String>,
    pub state: State,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub windows: ::std::vec::Vec<ProviderUsageWindow>,
}
#[doc = "One subscription usage window (``agent/account_usage.py::AccountUsageWindow``): e.g. the 5-hour\nsession or the weekly cap, with how much of it is spent and when it rolls over (ISO).\n\n``scope``: ``account`` — exhausting the window exhausts the whole login (Codex session/weekly,\nso a limited account's resets_at must wait for it); ``model`` — the window caps only one model\nfamily (Anthropic Opus/Sonnet weekly) and can never imply the account itself is out of quota."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProviderUsageWindow {
    pub label: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resets_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scope: ::std::option::Option<ProviderUsageWindowScope>,
    pub used_percent: f64,
}
#[doc = "`ProviderUsageWindowScope`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ProviderUsageWindowScope {
    #[serde(rename = "account")]
    Account,
    #[serde(rename = "model")]
    Model,
}
impl ::std::fmt::Display for ProviderUsageWindowScope {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Account => f.write_str("account"),
            Self::Model => f.write_str("model"),
        }
    }
}
impl ::std::str::FromStr for ProviderUsageWindowScope {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "account" => Ok(Self::Account),
            "model" => Ok(Self::Model),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ProviderUsageWindowScope {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ProviderUsageWindowScope {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`QueuedPrompt`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct QueuedPrompt {
    pub user: ::std::string::String,
}
#[doc = "`ReactionAuthor`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ReactionAuthor {
    #[serde(rename = "user")]
    User,
    #[serde(rename = "agent")]
    Agent,
}
impl ::std::fmt::Display for ReactionAuthor {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::User => f.write_str("user"),
            Self::Agent => f.write_str("agent"),
        }
    }
}
impl ::std::str::FromStr for ReactionAuthor {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "user" => Ok(Self::User),
            "agent" => Ok(Self::Agent),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ReactionAuthor {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ReactionAuthor {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``agent_callbacks`` reaction_callback."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ReactionPayload {
    pub kind: ::std::string::String,
}
#[doc = "`ReadRangeRequestParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ReadRangeRequestParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub count: ::std::option::Option<i64>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub start: ::std::option::Option<i64>,
}
#[doc = "`RecordRepoItem`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RecordRepoItem {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub label: ::std::option::Option<::std::string::String>,
    pub root: ::std::string::String,
}
#[doc = "A roster row the Desktop pushes (``bots/relay.py::_normalize_roster_row``); invalid\nrows are dropped server-side, so the shape stays open."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct RelayAgentRow {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub connection_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub connection_label: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub description: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub handle: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub online: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
}
#[doc = "``bots/relay.py::enqueue_envelope``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RelayEnvelope {
    pub created_at: CreatedAt,
    pub from_handle: ::std::string::String,
    pub from_profile: ::std::string::String,
    pub id: ::std::string::String,
    pub message: ::std::string::String,
    pub target_connection: ::std::string::String,
    pub target_handle: ::std::string::String,
    pub target_profile: ::std::string::String,
}
#[doc = "The shared owner serves ``/reload`` for one session the caller controls (``session_id``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ReloadEnvParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`ReloadEnvResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ReloadEnvResult {
    pub updated: i64,
}
#[doc = "Without ``confirm`` the handler may answer ``confirm_required`` (per ``approvals.mcp_reload_confirm``);\n``always`` persists the opt-out; ``rev`` is the config revision the caller wants loaded (coalescing)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ReloadMcpParams {
    #[serde(default)]
    pub always: bool,
    #[serde(default)]
    pub confirm: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rev: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "``session``: what the calling local session's MCP servers did (a new policy generation, nothing to\nchange, or deferred while a turn runs or waits); ``unavailable``: configured servers that did not connect\nbeside what did apply; ``session_servers``: the MCP servers that session's committed policy runs."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ReloadMcpResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub coalesced: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub host_ack: ::std::option::Option<::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub loaded_rev: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session: ::std::option::Option<ReloadMcpSession>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_servers: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    pub status: ReloadMcpStatus,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub turn_isolation: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub unavailable: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "`ReloadMcpSession`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ReloadMcpSession {
    #[serde(rename = "applied")]
    Applied,
    #[serde(rename = "unchanged")]
    Unchanged,
    #[serde(rename = "busy")]
    Busy,
}
impl ::std::fmt::Display for ReloadMcpSession {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Applied => f.write_str("applied"),
            Self::Unchanged => f.write_str("unchanged"),
            Self::Busy => f.write_str("busy"),
        }
    }
}
impl ::std::str::FromStr for ReloadMcpSession {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "applied" => Ok(Self::Applied),
            "unchanged" => Ok(Self::Unchanged),
            "busy" => Ok(Self::Busy),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ReloadMcpSession {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ReloadMcpSession {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ReloadMcpStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ReloadMcpStatus {
    #[serde(rename = "confirm_required")]
    ConfirmRequired,
    #[serde(rename = "reloaded")]
    Reloaded,
}
impl ::std::fmt::Display for ReloadMcpStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::ConfirmRequired => f.write_str("confirm_required"),
            Self::Reloaded => f.write_str("reloaded"),
        }
    }
}
impl ::std::str::FromStr for ReloadMcpStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "confirm_required" => Ok(Self::ConfirmRequired),
            "reloaded" => Ok(Self::Reloaded),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ReloadMcpStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ReloadMcpStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`Repeat`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Repeat {
    Integer(i64),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for Repeat {
    fn default() -> Self {
        Repeat::Null
    }
}
impl ::std::convert::From<i64> for Repeat {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}
#[doc = "``methods_projects._repo_discovery_policy`` — the effective ``desktop.repo_scan_*`` config."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RepoDiscoveryPolicy {
    pub enabled: bool,
    pub exclude_paths: ::std::vec::Vec<::std::string::String>,
    pub roots: ::std::vec::Vec<::std::string::String>,
}
#[doc = "The policy the desktop scanned under (short or ``repo_scan_*`` long keys both accepted)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct RepoDiscoveryPolicyParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub enabled: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub exclude_paths: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub repo_scan_enabled: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub repo_scan_exclude_paths: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub repo_scan_roots: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub roots: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "`Report`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Report {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for Report {
    fn default() -> Self {
        Report::Null
    }
}
impl ::std::convert::From<bool> for Report {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "`RequestAnswerParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RequestAnswerParams {
    pub id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub result: ::serde_json::Map<::std::string::String, ::serde_json::Value>,
}
#[doc = "`RequestAnswerResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RequestAnswerResult {
    pub status: ClarifyLockStatus,
}
#[doc = "`RequestCancelPayload`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RequestCancelPayload {
    pub id: ::std::string::String,
    pub method: ::std::string::String,
    pub reason: ::std::string::String,
}
#[doc = "`ResumePhaseStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ResumePhaseStatus {
    #[serde(rename = "loading")]
    Loading,
    #[serde(rename = "complete")]
    Complete,
    #[serde(rename = "failed")]
    Failed,
}
impl ::std::fmt::Display for ResumePhaseStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Loading => f.write_str("loading"),
            Self::Complete => f.write_str("complete"),
            Self::Failed => f.write_str("failed"),
        }
    }
}
impl ::std::str::FromStr for ResumePhaseStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "loading" => Ok(Self::Loading),
            "complete" => Ok(Self::Complete),
            "failed" => Ok(Self::Failed),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ResumePhaseStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ResumePhaseStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`RetryAfter`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum RetryAfter {
    Integer(i64),
    Number(f64),
    Null,
}
impl ::std::default::Default for RetryAfter {
    fn default() -> Self {
        RetryAfter::Null
    }
}
impl ::std::convert::From<i64> for RetryAfter {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}
impl ::std::convert::From<f64> for RetryAfter {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}
#[doc = "``server`` background_review_callback."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ReviewSummaryPayload {
    pub text: ::std::string::String,
}
#[doc = "`RollbackCheckpoint`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct RollbackCheckpoint {
    #[serde(default)]
    pub hash: ::std::string::String,
    #[serde(default)]
    pub message: ::std::string::String,
    #[serde(default)]
    pub timestamp: ::std::string::String,
}
#[doc = "`RollbackDiffParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RollbackDiffParams {
    pub hash: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`RollbackDiffResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct RollbackDiffResult {
    #[serde(default)]
    pub diff: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rendered: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub stat: ::std::string::String,
}
#[doc = "`RollbackListParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RollbackListParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub undo_message_id: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub undo_since: ::std::option::Option<f64>,
}
#[doc = "`RollbackListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RollbackListResult {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub checkpoints: ::std::vec::Vec<RollbackCheckpoint>,
    pub enabled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub undo_hint: ::std::option::Option<UndoRollbackHint>,
}
#[doc = "`RollbackRestoreParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RollbackRestoreParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub all: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub file_path: ::std::option::Option<::std::string::String>,
    pub hash: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "``agent/checkpoints/manager.py::restore`` outcome; ``history_removed`` is added for a full\n(non-file) restore that also rewound the live transcript."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RollbackRestoreResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub debug: ::std::option::Option<::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub directory: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub failed_deletes: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub file: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub history_removed: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub restored_files: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub restored_to: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skipped_oversize: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skipped_user_edits: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    pub success: bool,
}
#[doc = "`RollbackSessionDiffParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RollbackSessionDiffParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "``gateway/session_tui_ops.py::_session_diff``: ``CheckpointManager.session_diff`` under the\nsession's frozen checkpoint policy (``enabled: false`` when that policy does not checkpoint).\n``diff`` is bounded to fit one frame; ``diff_lines`` counts the whole body."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RollbackSessionDiffResult {
    #[serde(default)]
    pub diff: ::std::string::String,
    #[serde(default)]
    pub diff_lines: i64,
    #[serde(default)]
    pub empty: bool,
    pub enabled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub stat: ::std::string::String,
    #[serde(default)]
    pub success: bool,
}
#[doc = "``gateway/hosted_rooms.py::_room_from_row`` plus the branch-only keys ``create`` (legacy\nadoption), ``state`` (``authority_claim``) and ``rename`` (``event``) add."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct Room {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub adopted: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub authority_claim: ::std::option::Option<RoomEvent>,
    pub authority_epoch: i64,
    pub authority_gateway_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub claim_event: ::std::option::Option<RoomEvent>,
    pub created_at: f64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub disbanded_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub event: ::std::option::Option<RoomEvent>,
    #[serde(default)]
    pub idempotent: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub latest_seq: ::std::option::Option<i64>,
    pub members: ::std::vec::Vec<RoomMember>,
    pub name: ::std::string::String,
    pub revision: i64,
    pub room_id: ::std::string::String,
    pub updated_at: f64,
}
#[doc = "``hosted_rooms._ACTOR_FIELDS``; member replies carry ``profile`` plus, when known,\n``display_name`` and the peer ``connection_id`` (``hosted_room_discussion._member_actor``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomActor {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub connection_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_name: ::std::option::Option<::std::string::String>,
    pub id: ::std::string::String,
    pub kind: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`RoomAttachment`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomAttachment {
    pub attachment_id: ::std::string::String,
    pub created_at: f64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub event_id: ::std::option::Option<::std::string::String>,
    pub idempotent: bool,
    pub kind: ::std::string::String,
    pub mime: ::std::string::String,
    pub name: ::std::string::String,
    pub sha256: ::std::string::String,
    pub size: i64,
    pub state: ::std::string::String,
}
#[doc = "`RoomAttachmentBytes`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomAttachmentBytes {
    pub attachment_id: ::std::string::String,
    pub created_at: f64,
    pub data_base64: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub event_id: ::std::option::Option<::std::string::String>,
    pub idempotent: bool,
    pub kind: ::std::string::String,
    pub mime: ::std::string::String,
    pub name: ::std::string::String,
    pub sha256: ::std::string::String,
    pub size: i64,
    pub state: ::std::string::String,
}
#[doc = "`RoomAuthority`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomAuthority {
    pub epoch: i64,
    pub gateway_id: ::std::string::String,
}
#[doc = "``gateway/hosted_room_context.py::room_context``: the purpose and shared notes every member's turn\nprompt carries (inside the user-role message)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomContext {
    #[serde(default)]
    pub lead_member_id: ::std::string::String,
    pub notes: ::std::string::String,
    pub purpose: ::std::string::String,
    #[serde(default = "defaults::room_context_routing")]
    pub routing: Routing,
}
#[doc = "``HostedRoomService.status(room_id)``; ``pending_actions`` rows are the exact attempt\n(``hosted_room_service.attempt_action``: ``kind`` + ``member_id``/``task_id``/``execution_generation``)\nor the driver's approval action (``kind: approval`` + run/session/approval context), or a stalled\nroom preparation's Retry (``task_id`` ``prepare:<room_id>``, ``member_id`` the members not woken).\n``member_activity`` lists live tasks in admission order (absent from older gateways).\n``last_error`` is this room's last preparation failure, null once one succeeds."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomDriverStatus {
    pub blocked: bool,
    pub counts: ::std::collections::HashMap<::std::string::String, i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub max_continues: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub max_rounds: ::std::option::Option<i64>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub member_activity: ::std::vec::Vec<RoomMemberActivity>,
    pub peer_routes: ::std::vec::Vec<PeerRouteStatus>,
    pub pending_actions:
        ::std::vec::Vec<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub routing_modes: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    pub running: bool,
    pub working: bool,
}
#[doc = "``gateway/hosted_rooms.py::_event_from_row``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomEvent {
    pub actor: RoomActor,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub authority_epoch: ::std::option::Option<i64>,
    pub created_at: f64,
    pub event_id: ::std::string::String,
    #[serde(default)]
    pub idempotent: bool,
    pub kind: ::std::string::String,
    pub payload: ::serde_json::Map<::std::string::String, ::serde_json::Value>,
    pub room_id: ::std::string::String,
    pub seq: i64,
}
#[doc = "``gateway/hosted_room_execution_policy.py::execution_policy_mapping``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomExecutionPolicy {
    pub approval_mode: ::std::string::String,
    pub enabled_toolsets: ::std::vec::Vec<::std::string::String>,
    pub max_iterations: i64,
    pub policy_digest: ::std::string::String,
    pub target_profile: ::std::string::String,
    pub version: i64,
}
#[doc = "``gateway/hosted_room_peer.py::GatewayRoomCatalog.as_mapping``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomLinkCatalog {
    pub attachments: bool,
    pub catalog_digest: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub endpoint: ::std::option::Option<RoomLinkEndpoint>,
    pub execution_policy: RoomExecutionPolicy,
    pub installation_id: ::std::string::String,
    pub link_modes: ::std::vec::Vec<::std::string::String>,
    pub persistent_process: bool,
    pub protocol_versions: ::std::vec::Vec<i64>,
    pub text: bool,
}
#[doc = "``GatewayRoomCatalog.endpoint_mapping``: ``url``/``transport_security`` when available,\n``reason`` when not."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomLinkEndpoint {
    pub available: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub transport_security: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub url: ::std::option::Option<::std::string::String>,
}
#[doc = "``enabled`` with ``profile``/``catalog``/``endpoint``, or disabled with a ``reason``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomLinkStatus {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub catalog: ::std::option::Option<RoomLinkCatalog>,
    pub enabled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub endpoint: ::std::option::Option<RoomLinkEndpoint>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
}
#[doc = "One roster row (``hosted_room_discussion.validate_roster``); legacy rooms may carry\npre-normalisation rows, so the set stays open."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct RoomMember {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub handle: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub member_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub target:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
}
#[doc = "One live room task: ``status`` is ``queued``, ``running`` or ``stopping``. ``thread_id`` and\n``round_index`` name the thread and 0-based round it works in; ``started_at`` is when it began running;\n``tool`` (the tool it is in now) and ``progress_at`` (its last frame) come only from the process running\nthe turn."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomMemberActivity {
    pub member_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub progress_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub round_index: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_at: ::std::option::Option<f64>,
    pub status: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub thread_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool: ::std::option::Option<::std::string::String>,
}
#[doc = "A roster row as the client proposes it; ``validate_roster`` owns the exact rules."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct RoomMemberInput {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub handle: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub member_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub target:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
}
#[doc = "`RoomTaskReceipt`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomTaskReceipt {
    pub cancel_generation: i64,
    pub execution_generation: i64,
    pub room_id: ::std::string::String,
    pub status: ::std::string::String,
    pub task_id: ::std::string::String,
    pub thread_id: ::std::string::String,
    pub turn_id: ::std::string::String,
}
#[doc = "`RoomTombstone`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RoomTombstone {
    pub disbanded_at: f64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub event: ::std::option::Option<RoomEvent>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub history_expired: ::std::option::Option<bool>,
    pub idempotent: bool,
    pub room_id: ::std::string::String,
}
#[doc = "`Routing`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Routing {
    #[serde(rename = "everyone")]
    Everyone,
    #[serde(rename = "lead")]
    Lead,
    #[serde(rename = "auto")]
    Auto,
}
impl ::std::fmt::Display for Routing {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Everyone => f.write_str("everyone"),
            Self::Lead => f.write_str("lead"),
            Self::Auto => f.write_str("auto"),
        }
    }
}
impl ::std::str::FromStr for Routing {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "everyone" => Ok(Self::Everyone),
            "lead" => Ok(Self::Lead),
            "auto" => Ok(Self::Auto),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Routing {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Routing {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::default::Default for Routing {
    fn default() -> Self {
        Routing::Everyone
    }
}
#[doc = "`RowKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum RowKind {
    #[serde(rename = "message")]
    Message,
    #[serde(rename = "compaction")]
    Compaction,
}
impl ::std::fmt::Display for RowKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Message => f.write_str("message"),
            Self::Compaction => f.write_str("compaction"),
        }
    }
}
impl ::std::str::FromStr for RowKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "message" => Ok(Self::Message),
            "compaction" => Ok(Self::Compaction),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for RowKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for RowKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`RuntimeDescribeParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct RuntimeDescribeParams(pub ::serde_json::Map<::std::string::String, ::serde_json::Value>);
impl ::std::ops::Deref for RuntimeDescribeParams {
    type Target = ::serde_json::Map<::std::string::String, ::serde_json::Value>;
    fn deref(&self) -> &::serde_json::Map<::std::string::String, ::serde_json::Value> {
        &self.0
    }
}
impl ::std::convert::From<RuntimeDescribeParams>
    for ::serde_json::Map<::std::string::String, ::serde_json::Value>
{
    fn from(value: RuntimeDescribeParams) -> Self {
        value.0
    }
}
impl ::std::convert::From<::serde_json::Map<::std::string::String, ::serde_json::Value>>
    for RuntimeDescribeParams
{
    fn from(value: ::serde_json::Map<::std::string::String, ::serde_json::Value>) -> Self {
        Self(value)
    }
}
#[doc = "`RuntimeDescribeResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RuntimeDescribeResult {
    pub authority_epoch: i64,
    pub capabilities: ::std::vec::Vec<::std::string::String>,
    pub instance_id: ::std::string::String,
    pub profile_id: ::std::string::String,
    pub session_create: SessionCreateDescriptor,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skin: ::std::option::Option<SkinPayload>,
}
#[doc = "`Scope`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Scope {
    #[serde(rename = "live")]
    Live,
    #[serde(rename = "stored")]
    Stored,
}
impl ::std::fmt::Display for Scope {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Live => f.write_str("live"),
            Self::Stored => f.write_str("stored"),
        }
    }
}
impl ::std::str::FromStr for Scope {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "live" => Ok(Self::Live),
            "stored" => Ok(Self::Stored),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Scope {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Scope {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::default::Default for Scope {
    fn default() -> Self {
        Scope::Live
    }
}
#[doc = "`SecretRequestParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SecretRequestParams {
    pub env_var: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub metadata:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    pub prompt: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "One create-time transcript row (``session_history._coerce_seed_history``); ``text`` is the\nlegacy alias of ``content``; only ``display_kind: \"hidden\"`` is accepted from the wire. Clients\nforward stored rows verbatim (``_row_id``, ``timestamp``, …) and the coercer drops what it does\nnot use, so the row stays open."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SeedMessage {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub content: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_kind: ::std::option::Option<::std::string::String>,
    pub role: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
}
#[doc = "`Selector`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Selector {
    Integer(i64),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for Selector {
    fn default() -> Self {
        Selector::Null
    }
}
impl ::std::convert::From<i64> for Selector {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}
#[doc = "``gateway/session_usage.py::account_usage``: the account blocks of ``/usage``. ``lines``: the\nroute's provider plan limits. ``nous_lines``: the Nous balance whenever Nous is signed in on the\nprofile, after them (headed as a separate account off a Nous route). ``nous_route``: the route is\nNous inference, so the ``/topup`` CTA applies. ``nous_usage``: on a Nous route, the same account\nread's dollar model, so the CLI draws its two bars without reading the account again."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionAccountUsage {
    pub lines: ::std::vec::Vec<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub nous_lines: ::std::vec::Vec<::std::string::String>,
    pub nous_route: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub nous_usage: ::std::option::Option<NousUsageDollars>,
}
#[doc = "`SessionAccountUsageParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionAccountUsageParams {
    pub session_id: ::std::string::String,
}
#[doc = "`SessionActivateParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionActivateParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cols: ::std::option::Option<i64>,
    #[serde(default)]
    pub omit_messages: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionActivateResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionActivateResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub auto_continue: ::std::option::Option<AutoContinue>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub hydrating: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub inflight: ::std::option::Option<InflightTurn>,
    pub info: SessionLiveInfo,
    pub message_count: i64,
    pub messages: ::std::vec::Vec<TranscriptMessage>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub messages_omitted: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub open_requests: ::std::option::Option<::std::vec::Vec<OpenRequestEntry>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pending_approval: ::std::option::Option<PendingApproval>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pending_connection: ::std::option::Option<ConnectionRequestPayload>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub queued: ::std::option::Option<QueuedPrompt>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resumed: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub running: ::std::option::Option<bool>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub stored_session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub todo_state: ::std::option::Option<TodoState>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub turn_started_at: ::std::option::Option<f64>,
}
#[doc = "``server._session_live_item``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionActiveItem {
    pub current: bool,
    pub id: ::std::string::String,
    pub last_active: f64,
    pub message_count: i64,
    pub model: ::std::string::String,
    pub preview: ::std::string::String,
    pub session_key: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source: ::std::option::Option<::std::string::String>,
    pub started_at: f64,
    pub status: LiveSessionStatus,
    pub title: ::std::string::String,
}
#[doc = "`SessionActiveListParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionActiveListParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub current_session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`SessionActiveListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionActiveListResult {
    pub sessions: ::std::vec::Vec<SessionActiveItem>,
}
#[doc = "``session_id`` (or its ``session_key`` alias) is a live runtime id first, else a stored id / key / title."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionArchiveParams {
    #[serde(default = "defaults::default_bool::<true>")]
    pub archived: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_key: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for SessionArchiveParams {
    fn default() -> Self {
        Self {
            archived: defaults::default_bool::<true>(),
            profile: Default::default(),
            session_id: Default::default(),
            session_key: Default::default(),
        }
    }
}
#[doc = "`SessionArchiveResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionArchiveResult {
    pub archived: bool,
    pub session_key: ::std::string::String,
}
#[doc = "`SessionAutomationParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionAutomationParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub args: ::std::option::Option<::std::vec::Vec<::serde_json::Value>>,
    pub call: ::std::string::String,
    pub kind: SessionAutomationParamsKind,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub kwargs:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionAutomationParamsKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum SessionAutomationParamsKind {
    #[serde(rename = "goal")]
    Goal,
    #[serde(rename = "loop")]
    Loop,
    #[serde(rename = "heartbeat")]
    Heartbeat,
}
impl ::std::fmt::Display for SessionAutomationParamsKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Goal => f.write_str("goal"),
            Self::Loop => f.write_str("loop"),
            Self::Heartbeat => f.write_str("heartbeat"),
        }
    }
}
impl ::std::str::FromStr for SessionAutomationParamsKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "goal" => Ok(Self::Goal),
            "loop" => Ok(Self::Loop),
            "heartbeat" => Ok(Self::Heartbeat),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for SessionAutomationParamsKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for SessionAutomationParamsKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``gateway/session_viewer_automation.py``: the manager's persisted state after the call (its own\nJSON, ``null`` when none) and the call's value, or the refusal main's manager raised."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionAutomationResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<
        ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    >,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub state: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub value: ::std::option::Option<::serde_json::Value>,
}
#[doc = "`SessionBranchParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionBranchParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub count: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub idempotency_key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionBranchResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionBranchResult {
    pub info: SessionLiveInfo,
    pub message_count: i64,
    pub messages: ::std::vec::Vec<TranscriptMessage>,
    pub parent: ::std::string::String,
    pub session_id: ::std::string::String,
    pub stored_session_id: ::std::string::String,
    pub title: ::std::string::String,
}
#[doc = "`SessionBranchStoredParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionBranchStoredParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cols: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub idempotency_key: ::std::option::Option<::std::string::String>,
    pub parent_session_id: ParentSessionId,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source: ::std::option::Option<::std::string::String>,
}
#[doc = "`SessionBranchStoredResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionBranchStoredResult {
    pub info: SessionLiveInfo,
    pub message_count: i64,
    pub messages_omitted: bool,
    pub session_id: ::std::string::String,
    pub stored_session_id: ::std::string::String,
}
#[doc = "`SessionBranchWholeParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionBranchWholeParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub idempotency_key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionBranchWholeResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionBranchWholeResult {
    pub info: SessionLiveInfo,
    pub message_count: i64,
    pub messages_omitted: bool,
    pub parent: ::std::string::String,
    pub session_id: ::std::string::String,
    pub stored_session_id: ::std::string::String,
    pub title: ::std::string::String,
}
#[doc = "`SessionCloseParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionCloseParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionCloseResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionCloseResult {
    pub closed: bool,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub messages: ::std::vec::Vec<::std::string::String>,
}
#[doc = "`SessionCompressParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionCompressParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub focus_topic: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "In-process: the before/after summary + replacement transcript. Compute host: its result passes\nthrough (hence open) with ``turn_isolation``; a lock held elsewhere answers ``compressed: false``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionCompressResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub after_messages: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub after_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub before_messages: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub before_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub compressed: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub host_ack:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub info: ::std::option::Option<SessionLiveInfo>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub lock_held: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub messages: ::std::option::Option<::std::vec::Vec<TranscriptMessage>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub removed: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub summary: ::std::option::Option<CompressionSummary>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub turn_isolation: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage: ::std::option::Option<Usage>,
}
#[doc = "`SessionContextBreakdownParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionContextBreakdownParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "``agent.context_breakdown.compute_session_context_breakdown`` (empty categories before the agent builds)\nplus the per-file context manifest (empty until the agent exists)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionContextBreakdownResult {
    pub categories: ::std::vec::Vec<ContextCategory>,
    pub context_estimated: bool,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub context_files: ::std::vec::Vec<ContextFileSource>,
    pub context_max: i64,
    pub context_percent: i64,
    pub context_source: ::std::string::String,
    pub context_used: i64,
    pub estimated_total: i64,
    pub model: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub prompt_cache: ::std::option::Option<PromptCacheWindow>,
}
#[doc = "``subgoal.add`` reads ``text``; ``subgoal.remove`` reads the 1-based ``index``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionControlArgs {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub index: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
}
#[doc = "``_dispatch_envelope`` — the command result's user-visible envelope, every key always present."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionControlDispatch {
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub display: ::std::option::Option<::std::string::String>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub message: ::std::option::Option<::std::string::String>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub notice: ::std::option::Option<::std::string::String>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub output: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "type",
        deserialize_with = "::std::option::Option::deserialize"
    )]
    pub type_: ::std::option::Option<::std::string::String>,
}
#[doc = "``action`` is validated by the handler (unknown / gate actions answer ``4004``), so it stays a\nstring on the wire; ``SessionControlAction`` lists the accepted set."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionControlParams {
    pub action: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub args: ::std::option::Option<SessionControlArgs>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionControlReadParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionControlReadParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionControlReadResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionControlReadResult {
    pub control: SessionControlSnapshot,
}
#[doc = "`SessionControlResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionControlResult {
    pub control: SessionControlSnapshot,
    pub dispatch: SessionControlDispatch,
}
#[doc = "``_snapshot_control`` — ``revision`` is a hash of the visible state (``\"\"`` when empty);\n``updated_at`` is the newest persisted timestamp (``0`` when none)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionControlSnapshot {
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub goal: ::std::option::Option<GoalSnapshot>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub heartbeat: ::std::option::Option<HeartbeatSnapshot>,
    #[serde(
        rename = "loop",
        deserialize_with = "::std::option::Option::deserialize"
    )]
    pub loop_: ::std::option::Option<LoopSnapshot>,
    pub revision: ::std::string::String,
    pub updated_at: f64,
}
#[doc = "`SessionControlUpdatePayload`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionControlUpdatePayload {
    pub control: SessionControlSnapshot,
}
#[doc = "`SessionCorrectionParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionCorrectionParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    pub text: ::std::string::String,
}
#[doc = "`SessionCorrectionResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionCorrectionResult {
    pub status: CorrectionStatus,
    pub text: ::std::string::String,
}
#[doc = "`SessionCreateDescriptor`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionCreateDescriptor {
    pub parameters: ::std::vec::Vec<::std::string::String>,
    pub sources: ::std::vec::Vec<::std::string::String>,
}
#[doc = "`SessionCreateParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionCreateParams {
    #[serde(default)]
    pub close_on_disconnect: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cols: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd_explicit: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub fast: ::std::option::Option<bool>,
    #[serde(default)]
    pub follow_profile_config: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub idempotency_key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub messages: ::std::option::Option<::std::vec::Vec<SeedMessage>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub parent_session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning_effort: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub room_plumbing: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub service_tier: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
}
#[doc = "`SessionCreateResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionCreateResult {
    pub info: SessionLiveInfo,
    pub message_count: i64,
    pub messages: ::std::vec::Vec<TranscriptMessage>,
    pub session_id: ::std::string::String,
    pub stored_session_id: ::std::string::String,
}
#[doc = "`SessionCwdSetParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionCwdSetParams {
    pub cwd: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "The refreshed ``session.info`` view (full agent view, or the lazy shape)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionCwdSetResult {
    #[serde(default = "defaults::session_cwd_set_result_approval_mode")]
    pub approval_mode: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub branch: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub credential_warning: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub cwd: ::std::string::String,
    #[serde(default = "defaults::session_cwd_set_result_desktop_contract")]
    pub desktop_contract: DesktopContract,
    #[serde(default)]
    pub fast: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub lazy: ::std::option::Option<bool>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub mcp_servers: ::std::vec::Vec<McpServerStatus>,
    #[serde(default)]
    pub model: ::std::string::String,
    #[serde(default)]
    pub personality: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub project: ::std::option::Option<ProjectRef>,
    #[serde(default)]
    pub provider: ::std::string::String,
    #[serde(default)]
    pub reasoning_effort: ::std::string::String,
    #[serde(default)]
    pub reasoning_effort_wire: ::std::string::String,
    #[serde(default)]
    pub release_date: ::std::string::String,
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub service_tier: ::std::string::String,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub skills:
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    #[serde(default)]
    pub stored_session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub system_prompt: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub terminal_backend: ::std::string::String,
    #[serde(default)]
    pub title: ::std::string::String,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub tools:
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub turn_started_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub update_behind: ::std::option::Option<::serde_json::Value>,
    #[serde(default)]
    pub update_command: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage: ::std::option::Option<Usage>,
    #[serde(default)]
    pub version: ::std::string::String,
    #[serde(default)]
    pub yolo: bool,
}
impl ::std::default::Default for SessionCwdSetResult {
    fn default() -> Self {
        Self {
            approval_mode: defaults::session_cwd_set_result_approval_mode(),
            branch: Default::default(),
            credential_warning: Default::default(),
            cwd: Default::default(),
            desktop_contract: defaults::session_cwd_set_result_desktop_contract(),
            fast: Default::default(),
            lazy: Default::default(),
            mcp_servers: Default::default(),
            model: Default::default(),
            personality: Default::default(),
            profile_name: Default::default(),
            project: Default::default(),
            provider: Default::default(),
            reasoning_effort: Default::default(),
            reasoning_effort_wire: Default::default(),
            release_date: Default::default(),
            running: Default::default(),
            service_tier: Default::default(),
            skills: Default::default(),
            stored_session_id: Default::default(),
            system_prompt: Default::default(),
            terminal_backend: Default::default(),
            title: Default::default(),
            tools: Default::default(),
            turn_started_at: Default::default(),
            update_behind: Default::default(),
            update_command: Default::default(),
            usage: Default::default(),
            version: Default::default(),
            yolo: Default::default(),
        }
    }
}
#[doc = "``session_id`` is the STORED id."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionDeleteParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionDeleteResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionDeleteResult {
    pub deleted: ::std::string::String,
}
#[doc = "`SessionDetachParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionDetachParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub end_reason: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    pub subscription_id: ::std::string::String,
}
#[doc = "`SessionDetachResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionDetachResult {
    pub detached: bool,
    pub session_id: ::std::string::String,
    pub subscription_id: ::std::string::String,
}
#[doc = "`SessionEventsSinceParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionEventsSinceParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_seen: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub replay_epoch: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionEventsSinceResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionEventsSinceResult {
    pub count: i64,
    pub epoch: ::std::string::String,
    pub events: ::std::vec::Vec<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    pub latest_seq: i64,
    pub open_requests: ::std::vec::Vec<OpenRequestEntry>,
    pub truncated: bool,
}
#[doc = "`SessionEventsStatsParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionEventsStatsParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "``event_replay.replay_stats``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionEventsStatsResult {
    pub bytes: i64,
    pub events: i64,
    pub max_bytes_per_session: i64,
    pub max_bytes_process: i64,
    pub max_per_session: i64,
    pub sessions: i64,
}
#[doc = "``format``: json (default) / md / markdown / html / snapshot (``normalize_save_format``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionExportParams {
    #[serde(default = "defaults::session_export_params_format")]
    pub format: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub redact: bool,
    pub session_id: ::std::string::String,
}
#[doc = "``gateway/session_tui_ops.py::export_session``: the rendered ``/save`` body and its default\nfile name. The client writes it (the gateway may be remote); nothing is written on the host."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionExportResult {
    pub content: ::std::string::String,
    pub filename: ::std::string::String,
    pub format: ::std::string::String,
}
#[doc = "`SessionForeignIdParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionForeignIdParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`SessionForeignImportResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionForeignImportResult {
    #[serde(default)]
    pub already_imported: bool,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionForeignListParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionForeignListParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub limit: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub offset: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source: ::std::option::Option<ForeignSource>,
}
#[doc = "``unreadable`` counts logs on this page that failed to parse."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionForeignListResult {
    pub host: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub next_offset: ::std::option::Option<i64>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub sessions: ::std::vec::Vec<ForeignSessionRow>,
    #[serde(default)]
    pub unreadable: i64,
}
#[doc = "Bounded to the last 40 turns / 8000 chars each; ``already_imported`` is the local id."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionForeignPreviewResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub already_imported: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub messages: ::std::vec::Vec<ForeignTurn>,
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub truncated: bool,
}
#[doc = "`SessionHistoryParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionHistoryParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionHistoryResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionHistoryResult {
    pub count: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub fork_after_row_id: ::std::option::Option<i64>,
    pub messages: ::std::vec::Vec<TranscriptMessage>,
}
#[doc = "`SessionId`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct SessionId(::std::string::String);
impl ::std::ops::Deref for SessionId {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<SessionId> for ::std::string::String {
    fn from(value: SessionId) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for SessionId {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() < 1usize {
            return Err("shorter than 1 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for SessionId {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for SessionId {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for SessionId {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`SessionInterruptParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionInterruptParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub expected_hosted_task_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resume: ::std::option::Option<bool>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionInterruptResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionInterruptResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub interrupted: ::std::option::Option<bool>,
    pub status: InterruptStatus,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub turn_isolation: ::std::option::Option<bool>,
}
#[doc = "`SessionListParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionListParams {
    #[serde(default)]
    pub include_hidden: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub limit: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
}
#[doc = "`SessionListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionListResult {
    pub sessions: ::std::vec::Vec<SessionListRow>,
}
#[doc = "``methods_session._session_row_summary``; ``resolved_id`` only on a title lookup that followed a\ncompression lineage to its tip."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionListRow {
    pub id: ::std::string::String,
    #[serde(
        rename = "_lineage_root_id",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub lineage_root_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub live_message_count: ::std::option::Option<i64>,
    #[serde(default)]
    pub message_count: i64,
    #[serde(default)]
    pub preview: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resolved_id: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub source: ::std::string::String,
    #[serde(default = "defaults::session_list_row_started_at")]
    pub started_at: f64,
    #[serde(default)]
    pub title: ::std::string::String,
}
#[doc = "``tui_gateway/server.py::_session_info`` — the ``session.info`` event and the ``info`` field of\n``session.create`` / ``session.resume`` / ``session.activate`` results."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionLiveInfo {
    #[serde(default = "defaults::session_live_info_approval_mode")]
    pub approval_mode: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub branch: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub credential_warning: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub cwd: ::std::string::String,
    #[serde(default = "defaults::session_live_info_desktop_contract")]
    pub desktop_contract: DesktopContract,
    #[serde(default)]
    pub fast: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub lazy: ::std::option::Option<bool>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub mcp_servers: ::std::vec::Vec<McpServerStatus>,
    #[serde(default)]
    pub model: ::std::string::String,
    #[serde(default)]
    pub personality: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub project: ::std::option::Option<ProjectRef>,
    #[serde(default)]
    pub provider: ::std::string::String,
    #[serde(default)]
    pub reasoning_effort: ::std::string::String,
    #[serde(default)]
    pub reasoning_effort_wire: ::std::string::String,
    #[serde(default)]
    pub release_date: ::std::string::String,
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub service_tier: ::std::string::String,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub skills:
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    #[serde(default)]
    pub stored_session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub system_prompt: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub terminal_backend: ::std::string::String,
    #[serde(default)]
    pub title: ::std::string::String,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub tools:
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub turn_started_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub update_behind: ::std::option::Option<::serde_json::Value>,
    #[serde(default)]
    pub update_command: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage: ::std::option::Option<Usage>,
    #[serde(default)]
    pub version: ::std::string::String,
    #[serde(default)]
    pub yolo: bool,
}
impl ::std::default::Default for SessionLiveInfo {
    fn default() -> Self {
        Self {
            approval_mode: defaults::session_live_info_approval_mode(),
            branch: Default::default(),
            credential_warning: Default::default(),
            cwd: Default::default(),
            desktop_contract: defaults::session_live_info_desktop_contract(),
            fast: Default::default(),
            lazy: Default::default(),
            mcp_servers: Default::default(),
            model: Default::default(),
            personality: Default::default(),
            profile_name: Default::default(),
            project: Default::default(),
            provider: Default::default(),
            reasoning_effort: Default::default(),
            reasoning_effort_wire: Default::default(),
            release_date: Default::default(),
            running: Default::default(),
            service_tier: Default::default(),
            skills: Default::default(),
            stored_session_id: Default::default(),
            system_prompt: Default::default(),
            terminal_backend: Default::default(),
            title: Default::default(),
            tools: Default::default(),
            turn_started_at: Default::default(),
            update_behind: Default::default(),
            update_command: Default::default(),
            usage: Default::default(),
            version: Default::default(),
            yolo: Default::default(),
        }
    }
}
#[doc = "`SessionMostRecentParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionMostRecentParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`SessionMostRecentResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionMostRecentResult {
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
}
#[doc = "``operation`` + ``payload`` are validated by ``persistence.authority.runtime.parse_mutation``;\n``expected_generation`` is required for delete/rewind/reset/branch/model/compress/reasoning/workspace.\n``reasoning`` (``{effort}``) and ``workspace`` (``{cwd}``, refused ``session_busy`` mid-turn) rewrite\nthe session's frozen policy: session-scope ``/reasoning`` and Desktop's Move to project. ``edit_policy``\n(``{policy}``: ask / workspace_session / session) is an ACP session's edit approval (main's ACP modes)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionMutateParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub expected_generation: ::std::option::Option<i64>,
    pub expected_revision: i64,
    pub operation: ::std::string::String,
    pub payload: ::serde_json::Map<::std::string::String, ::serde_json::Value>,
    pub request_id: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "The committed mutation receipt plus the operation's projection (``title``, ``archived``,\n``branched_session_id``, compress ``status``/``lines``, …). ``revision`` is absent only on a\nread-only compress preview."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionMutateResult {
    pub operation: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub revision: ::std::option::Option<i64>,
    pub session_id: ::std::string::String,
    #[serde(flatten)]
    pub extra: ::serde_json::Map<::std::string::String, ::serde_json::Value>,
}
#[doc = "`SessionOwner`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionOwner {
    pub session_id: SessionId,
    #[serde(rename = "type")]
    pub type_: SessionOwnerType,
}
#[doc = "`SessionOwnerType`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum SessionOwnerType {
    #[serde(rename = "session")]
    Session,
}
impl ::std::fmt::Display for SessionOwnerType {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Session => f.write_str("session"),
        }
    }
}
impl ::std::str::FromStr for SessionOwnerType {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "session" => Ok(Self::Session),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for SessionOwnerType {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for SessionOwnerType {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Any method addressed at one live session."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "Exactly one of ``filters`` (``older_than_days``, ``source`` and ``PruneCriteria`` fields, as\n``hermes sessions prune`` builds them), ``never_active_days`` (``--never-active``), ``ids`` (the\ndashboard's bulk delete: hand-picked rows, compression chains whole) or ``empty`` (the dashboard's\ndelete-empty sweep)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionPruneParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub empty: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub filters:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ids: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub never_active_days: ::std::option::Option<f64>,
}
#[doc = "`SessionPruneResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionPruneResult {
    pub deleted: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub routing_deleted: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skipped: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skipped_ids: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "``session_lifecycle._announce_session_reclaimed`` (broadcast)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionReclaimedPayload {
    pub reason: ::std::string::String,
    pub session_id: ::std::string::String,
    pub stored_session_id: ::std::string::String,
}
#[doc = "One session's replay window: the ``session.events.since`` answer batched, plus the session it\nbelongs to. ``open_requests`` stays None here — the answer carries the deduped union at the top\nlevel, so a reconnecting client's questions are re-delivered once."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionReplaySnapshot {
    pub count: i64,
    pub epoch: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    pub events: ::std::vec::Vec<CanonicalReplayEvent>,
    pub last_sequence: i64,
    pub latest_seq: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub open_requests: ::std::option::Option<::std::vec::Vec<OpenRequestEntry>>,
    pub replay_epoch: ::std::string::String,
    pub session_id: ::std::string::String,
    pub snapshot_required: bool,
    pub truncated: bool,
}
#[doc = "``session_id`` is the STORED id (or an exact title); the reply's ``session_id`` is the runtime id."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionResumeParams {
    #[serde(default)]
    pub close_on_disconnect: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cols: ::std::option::Option<i64>,
    #[serde(default)]
    pub defer_history: bool,
    #[serde(default)]
    pub eager_build: bool,
    #[serde(default = "defaults::default_bool::<true>")]
    pub inline_images: bool,
    #[serde(default)]
    pub lazy: bool,
    #[serde(default)]
    pub omit_messages: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source: ::std::option::Option<::std::string::String>,
}
#[doc = "``server._hydrate_resume_history``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionResumeProgressPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message_count: ::std::option::Option<i64>,
    pub phase: ::std::string::String,
    pub status: ResumePhaseStatus,
}
#[doc = "`SessionResumeResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionResumeResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub auto_continue: ::std::option::Option<AutoContinue>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub hydrating: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub inflight: ::std::option::Option<InflightTurn>,
    pub info: SessionLiveInfo,
    pub message_count: i64,
    pub messages: ::std::vec::Vec<TranscriptMessage>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub messages_omitted: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub open_requests: ::std::option::Option<::std::vec::Vec<OpenRequestEntry>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pending_approval: ::std::option::Option<PendingApproval>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pending_connection: ::std::option::Option<ConnectionRequestPayload>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub queued: ::std::option::Option<QueuedPrompt>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resumed: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub running: ::std::option::Option<bool>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub stored_session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub todo_state: ::std::option::Option<TodoState>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub turn_started_at: ::std::option::Option<f64>,
}
#[doc = "The ``client.hello`` answer — capabilities, skin identity, every session's replay and the open\nserver→client requests, in ONE response."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionResumedResult {
    pub capabilities_result: ClientCapabilitiesResult,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub open_requests: ::std::vec::Vec<OpenRequestEntry>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub per_session_replay: ::std::vec::Vec<SessionReplaySnapshot>,
    #[serde(default)]
    pub skin_etag: ::std::string::String,
}
#[doc = "`SessionSaveParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionSaveParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "Under turn isolation the compute host's result passes through verbatim."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionSaveResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub file: ::std::option::Option<::std::string::String>,
}
#[doc = "Handlers that look a live session up with ``_sessions.get(params.get(\"session_id\"))``: an\nabsent / unknown id falls back to the launch profile's config, so it is never required."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionScoped {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "``session_id`` is a live runtime id first, else a stored id / key / title."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionSetHiddenParams {
    pub hidden: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionSetHiddenResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionSetHiddenResult {
    pub hidden: bool,
    pub session_key: ::std::string::String,
}
#[doc = "``gateway/session_usage.py::usage_stats``: session-cumulative counters (the agent's ``session_*``),\ncontext / compressor figures, rolling latency and throughput, rate-limit state, live subagents."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionStats {
    pub active_subagents: i64,
    pub api_calls: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub avg_latency_s: ::std::option::Option<f64>,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub completion_tokens: i64,
    pub compression_count: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub config_context_length: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_length: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_source: ::std::option::Option<::std::string::String>,
    pub context_tokens: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub fallback_model: ::std::option::Option<::std::string::String>,
    pub input_tokens: i64,
    pub last_prompt_tokens: i64,
    pub last_turn_tokens: i64,
    pub model: ::std::string::String,
    pub output_tokens: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plan_gauge: ::std::option::Option<PlanGauge>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub prompt_cache_warm_until: ::std::option::Option<f64>,
    pub prompt_tokens: i64,
    pub provider: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rate_limit:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    pub reasoning_tokens: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tokens_per_s: ::std::option::Option<f64>,
    pub total_tokens: i64,
}
#[doc = "`SessionStatsParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionStatsParams {
    pub session_id: ::std::string::String,
}
#[doc = "`SessionStatusParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionStatusParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionStatusResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionStatusResult {
    pub output: ::std::string::String,
}
#[doc = "`SessionTitleParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionTitleParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
}
#[doc = "``prompt_turn._invoke_agent`` ``_on_session_title`` hook."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionTitlePayload {
    pub session_id: ::std::string::String,
    pub title: ::std::string::String,
}
#[doc = "`SessionTitleResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionTitleResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pending: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_key: ::std::option::Option<::std::string::String>,
    pub title: ::std::string::String,
}
#[doc = "`SessionUndoParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionUndoParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub intent: ::std::option::Option<UndoIntent>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`SessionUndoResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionUndoResult {
    pub removed: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub undo_hint: ::std::option::Option<UndoRollbackHint>,
}
#[doc = "`SessionUsageParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionUsageParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "``usage``: the status-bar view (``server._get_usage``), sent by the embedded backend's ticker\n(``server._start_usage_ticker``) and by a canonical local viewer's gateway after every API call\nand at turn end (``gateway/session_usage.py::usage_frame``). Read this.\n\nDeprecated: the top-level session-cumulative counters (``usage_stats``, the ``session.stats``\ndict) that the gateway frame also carries. They are kept for existing readers; new readers use\n``usage``, or ``session.stats`` for the raw counters. The embedded ticker never sends them."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionUsagePayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub active_subagents: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub api_calls: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub avg_latency_s: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cache_read_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cache_write_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub completion_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub compression_count: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub config_context_length: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_length: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_source: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub fallback_model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub input_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_prompt_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_turn_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub output_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plan_gauge: ::std::option::Option<PlanGauge>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub prompt_cache_warm_until: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub prompt_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rate_limit:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tokens_per_s: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub total_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage: ::std::option::Option<Usage>,
}
#[doc = "`SessionUsageResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionUsageResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub active_subagents: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub avg_latency_s: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub avg_tps: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cache_hit_pct: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cache_read: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cache_warm_until: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cache_write: ::std::option::Option<i64>,
    #[serde(default)]
    pub calls: i64,
    #[serde(default)]
    pub completion: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub compressions: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_estimated: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_max: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_percent: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_source: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_used: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cost_status: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cost_usd: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub credits_lines: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub credits_usage_window: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub dev_credits_spent_micros: ::std::option::Option<i64>,
    #[serde(default)]
    pub input: i64,
    #[serde(default)]
    pub model: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub nous_route: ::std::option::Option<bool>,
    #[serde(default)]
    pub output: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plan_gauge: ::std::option::Option<PlanGauge>,
    #[serde(default)]
    pub prompt: i64,
    #[serde(default)]
    pub reasoning: i64,
    #[serde(default)]
    pub total: i64,
}
#[doc = "`SessionWorkspaceMoveParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionWorkspaceMoveParams {
    pub cwd: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_key: ::std::string::String,
}
#[doc = "`SessionWorkspaceMoveResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionWorkspaceMoveResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub branch: ::std::option::Option<::std::string::String>,
    pub cwd: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub git_repo_root: ::std::option::Option<::std::string::String>,
}
#[doc = "One checkout a lane of the conversation worked in (``agent/session_worktrees.py``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SessionWorktree {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub branch: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub goal: ::std::option::Option<::std::string::String>,
    pub path: ::std::string::String,
    pub repo: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub subagent_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`SessionWorktreesResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionWorktreesResult {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub worktrees: ::std::vec::Vec<SessionWorktree>,
}
#[doc = "``change_watcher._sessions_changed_payload``: names affected profile(s), monotonic\nper-profile ``seq``, and changed/deleted ``session_id``s (or ``full_refresh: true`` when\nrows cannot be attributed individually). All fields are optional so legacy empty ``{}``\npayloads remain valid in both directions."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SessionsChangedPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub broadcast_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub changes: ::std::option::Option<::std::vec::Vec<ProfileSessionsChangePayload>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub full_refresh: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profiles: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "`SessionsItem`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct SessionsItem(::std::string::String);
impl ::std::ops::Deref for SessionsItem {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<SessionsItem> for ::std::string::String {
    fn from(value: SessionsItem) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for SessionsItem {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 256usize {
            return Err("longer than 256 characters".into());
        }
        if value.chars().count() < 1usize {
            return Err("shorter than 1 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for SessionsItem {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for SessionsItem {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for SessionsItem {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`SetupBeat`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum SetupBeat {
    #[serde(rename = "name")]
    Name,
    #[serde(rename = "theme")]
    Theme,
    #[serde(rename = "layout")]
    Layout,
    #[serde(rename = "connectors")]
    Connectors,
    #[serde(rename = "plugins")]
    Plugins,
    #[serde(rename = "tour")]
    Tour,
    #[serde(rename = "build")]
    Build,
}
impl ::std::fmt::Display for SetupBeat {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Name => f.write_str("name"),
            Self::Theme => f.write_str("theme"),
            Self::Layout => f.write_str("layout"),
            Self::Connectors => f.write_str("connectors"),
            Self::Plugins => f.write_str("plugins"),
            Self::Tour => f.write_str("tour"),
            Self::Build => f.write_str("build"),
        }
    }
}
impl ::std::str::FromStr for SetupBeat {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "name" => Ok(Self::Name),
            "theme" => Ok(Self::Theme),
            "layout" => Ok(Self::Layout),
            "connectors" => Ok(Self::Connectors),
            "plugins" => Ok(Self::Plugins),
            "tour" => Ok(Self::Tour),
            "build" => Ok(Self::Build),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for SetupBeat {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for SetupBeat {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``card`` is the beat's data (``agent/onboarding_flow.py::BEATS``): name, theme, connectors and\nplugins have their own shape; layout, tour and build carry ``options``. ``tool_call_id`` is the\nsetup_beat call the card belongs to: only that transcript row draws it."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupBeatRequestParams {
    pub beat: SetupBeat,
    pub card: Card,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub question: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_call_id: ::std::option::Option<::std::string::String>,
}
#[doc = "``answer`` holds the shown beat's picks; ids must be one of the card's options (the backend\nrejects any other answer). ``said`` is composer text typed while the name card waited: the name.\n``wrote_instead``: the user sent a message instead of answering; the backend ends the turn and the\nclient sends that message as the next one. A response with none of these, or none within 300 s,\ncloses the card unanswered."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupBeatResult {
    #[serde(default = "defaults::setup_beat_result_answer")]
    pub answer: Answer,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub said: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub wrote_instead: bool,
}
impl ::std::default::Default for SetupBeatResult {
    fn default() -> Self {
        Self {
            answer: defaults::setup_beat_result_answer(),
            said: Default::default(),
            wrote_instead: Default::default(),
        }
    }
}
#[doc = "`SetupBuildAnswer`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupBuildAnswer {
    pub build: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub label: ::std::option::Option<::std::string::String>,
}
#[doc = "`SetupConnectorsAnswer`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupConnectorsAnswer {
    pub connected: ::std::vec::Vec<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub newly_connected: ::std::vec::Vec<::std::string::String>,
}
#[doc = "`SetupConnectorsCard`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupConnectorsCard {
    pub suggested: ::std::vec::Vec<::std::string::String>,
}
#[doc = "`SetupLayoutAnswer`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupLayoutAnswer {
    pub layout: ::std::string::String,
}
#[doc = "`SetupNameAnswer`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupNameAnswer {
    pub name: ::std::string::String,
}
#[doc = "`SetupNameCard`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SetupNameCard {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub suggested: ::std::option::Option<::std::string::String>,
}
#[doc = "`SetupOption`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupOption {
    pub id: ::std::string::String,
    pub label: ::std::string::String,
}
#[doc = "`SetupOptionsCard`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupOptionsCard {
    pub options: ::std::vec::Vec<SetupOption>,
}
#[doc = "`SetupPluginsAnswer`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupPluginsAnswer {
    pub installed: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub label: ::std::option::Option<::std::string::String>,
}
#[doc = "`SetupPluginsCard`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupPluginsCard {
    pub plugins: ::std::vec::Vec<::std::string::String>,
}
#[doc = "``hermes_cli/free_tier_bootstrap.py::SetupRecord.as_payload``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupReadyPayload {
    #[serde(default)]
    pub error: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_code: ::std::option::Option<::std::string::String>,
    pub finished_at: f64,
    pub free_tier_account: bool,
    pub free_tier_route: bool,
    pub has_identity: bool,
    pub inference_provider: ::std::string::String,
    pub other_providers: bool,
    pub provider_configured: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub retry_after: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub retryable: ::std::option::Option<bool>,
}
#[doc = "`SetupRuntimeCheckParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SetupRuntimeCheckParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
}
#[doc = "``ok=False`` + ``error`` when the resolved model can't be served; ``free_tier_route`` says the\nselected route is the welcome host."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupRuntimeCheckResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_code: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub free_tier_route: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source: ::std::option::Option<::std::string::String>,
}
#[doc = "``provider_configured`` is the loose answer; the boot record's fields (``ready``,\n``free_tier_account``, ``free_tier_route``, ``other_providers``, ``inference_provider``) ride along\non the launch profile. An unknown ``profile`` answers ``ok=False`` + ``error``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SetupStatusResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_code: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub free_tier_account: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub free_tier_route: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub inference_provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ok: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub other_providers: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider_configured: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ready: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub retry_after: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub retryable: ::std::option::Option<bool>,
}
#[doc = "`SetupThemeAnswer`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SetupThemeAnswer {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub accent: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mode: ::std::option::Option<::std::string::String>,
}
#[doc = "`SetupThemeCard`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupThemeCard {
    pub picker: ::std::string::String,
}
#[doc = "`SetupTourAnswer`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SetupTourAnswer {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub label: ::std::option::Option<::std::string::String>,
    pub tour: ::std::string::String,
}
#[doc = "`ShareAuth`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum ShareAuth {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for ShareAuth {
    fn default() -> Self {
        ShareAuth::Null
    }
}
impl ::std::convert::From<bool> for ShareAuth {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "The focused profile's ``telemetry.shared_metrics`` opt-ins. ``send`` is never true while\n``enabled`` is false; ``decided`` = either key is written in config.yaml (the shipped defaults\nare not an answer) and it is not a ``reask``: an \"off\" from before the type-ahead fix, offered\nonce more with the reason."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsConsentResult {
    pub decided: bool,
    pub enabled: bool,
    #[serde(default)]
    pub reask: bool,
    pub send: bool,
}
#[doc = "`SharedMetricsDesktopActionDay`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsDesktopActionDay {
    pub action: ::std::string::String,
    pub count: i64,
    pub via: Via,
}
#[doc = "Counts read from the saved-connection registry when the day is reported; no label, host, URL or id."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsDesktopConnectionInventory {
    #[serde(default)]
    pub access_headers: i64,
    #[serde(default)]
    pub cloud_manual: i64,
    #[serde(default)]
    pub cloud_synced: i64,
    #[serde(default)]
    pub distinct_backends: i64,
    #[serde(default = "defaults::shared_metrics_desktop_connection_inventory_launch_mode")]
    pub launch_mode: LaunchMode,
    #[serde(default)]
    pub oauth_auth: i64,
    #[serde(default = "defaults::shared_metrics_desktop_connection_inventory_primary_kind")]
    pub primary_kind: PrimaryKind,
    #[serde(default)]
    pub saved_cloud: i64,
    #[serde(default)]
    pub saved_remote: i64,
    #[serde(default)]
    pub saved_ssh: i64,
    #[serde(default)]
    pub token_auth: i64,
}
impl ::std::default::Default for SharedMetricsDesktopConnectionInventory {
    fn default() -> Self {
        Self {
            access_headers: Default::default(),
            cloud_manual: Default::default(),
            cloud_synced: Default::default(),
            distinct_backends: Default::default(),
            launch_mode: defaults::shared_metrics_desktop_connection_inventory_launch_mode(),
            oauth_auth: Default::default(),
            primary_kind: defaults::shared_metrics_desktop_connection_inventory_primary_kind(),
            saved_cloud: Default::default(),
            saved_remote: Default::default(),
            saved_ssh: Default::default(),
            token_auth: Default::default(),
        }
    }
}
#[doc = "`SharedMetricsDesktopConnectionSwitch`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsDesktopConnectionSwitch {
    pub count: i64,
    pub kind: SharedMetricsDesktopConnectionSwitchKind,
    pub outcome: SharedMetricsDesktopConnectionSwitchOutcome,
    pub trigger: Trigger,
}
#[doc = "`SharedMetricsDesktopConnectionSwitchKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum SharedMetricsDesktopConnectionSwitchKind {
    #[serde(rename = "cloud")]
    Cloud,
    #[serde(rename = "local")]
    Local,
    #[serde(rename = "remote")]
    Remote,
    #[serde(rename = "ssh")]
    Ssh,
}
impl ::std::fmt::Display for SharedMetricsDesktopConnectionSwitchKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Cloud => f.write_str("cloud"),
            Self::Local => f.write_str("local"),
            Self::Remote => f.write_str("remote"),
            Self::Ssh => f.write_str("ssh"),
        }
    }
}
impl ::std::str::FromStr for SharedMetricsDesktopConnectionSwitchKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "cloud" => Ok(Self::Cloud),
            "local" => Ok(Self::Local),
            "remote" => Ok(Self::Remote),
            "ssh" => Ok(Self::Ssh),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for SharedMetricsDesktopConnectionSwitchKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for SharedMetricsDesktopConnectionSwitchKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`SharedMetricsDesktopConnectionSwitchOutcome`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum SharedMetricsDesktopConnectionSwitchOutcome {
    #[serde(rename = "failed_activate")]
    FailedActivate,
    #[serde(rename = "failed_dial")]
    FailedDial,
    #[serde(rename = "failed_sign_in")]
    FailedSignIn,
    #[serde(rename = "ok")]
    Ok,
    #[serde(rename = "timed_out")]
    TimedOut,
}
impl ::std::fmt::Display for SharedMetricsDesktopConnectionSwitchOutcome {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::FailedActivate => f.write_str("failed_activate"),
            Self::FailedDial => f.write_str("failed_dial"),
            Self::FailedSignIn => f.write_str("failed_sign_in"),
            Self::Ok => f.write_str("ok"),
            Self::TimedOut => f.write_str("timed_out"),
        }
    }
}
impl ::std::str::FromStr for SharedMetricsDesktopConnectionSwitchOutcome {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "failed_activate" => Ok(Self::FailedActivate),
            "failed_dial" => Ok(Self::FailedDial),
            "failed_sign_in" => Ok(Self::FailedSignIn),
            "ok" => Ok(Self::Ok),
            "timed_out" => Ok(Self::TimedOut),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for SharedMetricsDesktopConnectionSwitchOutcome {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String>
    for SharedMetricsDesktopConnectionSwitchOutcome
{
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "One finished UTC day of machine connections, aggregated on the client. ``day`` (YYYY-MM-DD)\nonly latches a resend and is never recorded; the backend buckets every count."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsDesktopConnectionsParams {
    pub day: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub inventory: ::std::option::Option<SharedMetricsDesktopConnectionInventory>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub switches: ::std::vec::Vec<SharedMetricsDesktopConnectionSwitch>,
    #[serde(default)]
    pub used_count: i64,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub used_kinds: ::std::vec::Vec<UsedKindsItem>,
}
#[doc = "One finished UTC day of Desktop use, aggregated on the client. ``day`` (YYYY-MM-DD) only latches\na resend and is never recorded; the raw counts are bucketed by the backend."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsDesktopDailyParams {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub actions: ::std::vec::Vec<SharedMetricsDesktopActionDay>,
    #[serde(default)]
    pub bot_count: i64,
    pub day: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub modes: ::std::vec::Vec<SharedMetricsDesktopModeDay>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`SharedMetricsDesktopDailyResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsDesktopDailyResult {
    pub recorded: bool,
}
#[doc = "``signal`` quick_close|cancelled|setting_off_default|rage_click|undo|feature_disabled; ``target`` a\nclosed code-defined id for that signal (area, flow, action, undo path, feature toggle); ``setting`` a\nconfig key for setting_off_default only (the value is never sent — the backend compares it to the\ndefault)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsDesktopDislikeParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub setting: ::std::option::Option<::std::string::String>,
    pub signal: ::std::string::String,
    #[serde(default)]
    pub target: ::std::string::String,
}
#[doc = "``area`` is a Desktop surface id (``command_palette``, ``terminal_pane``, ``settings_<view>`` …);\nthe backend collapses anything outside its closed set to ``other``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsDesktopFeatureUseParams {
    pub area: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "A Desktop friction kind and its code-defined detail (e.g. limit_card_shown / free_plan_limit).\nBoth are checked against the shared metrics vocabulary; never send message text."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsDesktopFrictionParams {
    pub detail: ::std::string::String,
    pub kind: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "Long animation frames counted in one duration bucket while the window was visible."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsDesktopLongFrameCount {
    pub bucket: Bucket,
    pub count: i64,
}
#[doc = "One finished UTC day's long-frame histogram and visible window time, aggregated on the client.\n``day`` (YYYY-MM-DD) only latches a resend and is never recorded."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsDesktopLongFramesParams {
    pub day: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub frames: ::std::vec::Vec<SharedMetricsDesktopLongFrameCount>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::shared_metrics_desktop_long_frames_params_visible_ms")]
    pub visible_ms: f64,
}
#[doc = "`SharedMetricsDesktopModeDay`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsDesktopModeDay {
    #[serde(default = "defaults::shared_metrics_desktop_mode_day_active_ms")]
    pub active_ms: f64,
    #[serde(default)]
    pub messages_sent: i64,
    pub mode: Mode,
}
#[doc = "``step`` a Desktop first-run step id; ``event`` reached|completed|abandoned."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsDesktopOnboardingParams {
    pub event: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub step: ::std::string::String,
}
#[doc = "``send`` is ignored unless ``enabled``; ``first_run`` marks the Desktop first-run answer."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsSetParams {
    pub enabled: bool,
    #[serde(default)]
    pub first_run: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub send: bool,
}
#[doc = "``command`` is the raw typed name (no leading ``/``, no args); the backend canonicalizes it\nagainst the published registry. ``session_id`` scopes the count to that session's profile."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsSlashCommandParams {
    pub command: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`SharedMetricsSlashCommandResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsSlashCommandResult {
    pub ok: bool,
}
#[doc = "``elapsed_ms`` = the client's own launch (TUI process start / Desktop app start) to ready\n(TUI gateway ready / Desktop backend attached), measured once per launch by the client. The\nclient names its surface because a Desktop may attach to a URL/cloud backend where\n``HERMES_DESKTOP`` is unset; without it the backend falls back to its own client detection.\n``launch_id`` is an opaque per-launch token the backend latches on (never recorded), so a\nreconnect re-sending the same launch counts once while a new launch counts again."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsStartupLatencyParams {
    pub elapsed_ms: f64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub launch_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub surface: ::std::option::Option<SharedMetricsStartupLatencyParamsSurface>,
}
#[doc = "`SharedMetricsStartupLatencyParamsSurface`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum SharedMetricsStartupLatencyParamsSurface {
    #[serde(rename = "desktop_attach")]
    DesktopAttach,
    #[serde(rename = "tui")]
    Tui,
}
impl ::std::fmt::Display for SharedMetricsStartupLatencyParamsSurface {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::DesktopAttach => f.write_str("desktop_attach"),
            Self::Tui => f.write_str("tui"),
        }
    }
}
impl ::std::str::FromStr for SharedMetricsStartupLatencyParamsSurface {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "desktop_attach" => Ok(Self::DesktopAttach),
            "tui" => Ok(Self::Tui),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for SharedMetricsStartupLatencyParamsSurface {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for SharedMetricsStartupLatencyParamsSurface {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`SharedMetricsStartupLatencyResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsStartupLatencyResult {
    pub ok: bool,
}
#[doc = "One Desktop PACKAGED self-update (electron-updater / App Installer / Store). Source-checkout\nhand-offs run ``hermes update`` and are counted from its receipt, never here. Raw words; the\nbackend buckets them: ``outcome`` success|failed|noop|refused, ``failed_stage``\ndownload|verify|apply|restart, ``mechanism`` the updater strategy kind, ``duration_ms`` wall\ntime, ``from_commit_date`` the updated-from build's commit time (epoch seconds) when known."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsUpdateRunParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub duration_ms: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub failed_stage: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub from_commit_date: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mechanism: ::std::option::Option<::std::string::String>,
    pub outcome: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`SharedMetricsUpdateRunResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SharedMetricsUpdateRunResult {
    pub ok: bool,
}
#[doc = "`Shell`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct Shell(::std::string::String);
impl ::std::ops::Deref for Shell {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<Shell> for ::std::string::String {
    fn from(value: Shell) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for Shell {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 512usize {
            return Err("longer than 512 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for Shell {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Shell {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for Shell {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`ShellExecParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ShellExecParams {
    pub command: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`ShellExecResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ShellExecResult {
    pub code: i64,
    pub stderr: ::std::string::String,
    pub stdout: ::std::string::String,
}
#[doc = "``methods_prompt._spawn_side_agent``: ``{task_id, **extra, text}``; btw adds ``question``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SideAgentCompletePayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub question: ::std::option::Option<::std::string::String>,
    pub task_id: ::std::string::String,
    pub text: ::std::string::String,
}
#[doc = "`SideAgentParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SideAgentParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    pub text: ::std::string::String,
}
#[doc = "``hermes_cli.skills_hub.browse_skills`` row."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SkillBrowseItem {
    #[serde(default)]
    pub description: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub identifier: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub name: ::std::string::String,
    #[serde(default)]
    pub source: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub trust: ::std::option::Option<::std::string::String>,
}
#[doc = "`SkillCatalogEntry`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SkillCatalogEntry {
    #[serde(default = "defaults::skill_catalog_entry_origin")]
    pub origin: ::std::string::String,
    #[serde(default)]
    pub usage: i64,
}
impl ::std::default::Default for SkillCatalogEntry {
    fn default() -> Self {
        Self {
            origin: defaults::skill_catalog_entry_origin(),
            usage: Default::default(),
        }
    }
}
#[doc = "`SkillCommandRef`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SkillCommandRef {
    #[serde(default)]
    pub description: ::std::string::String,
    pub name: ::std::string::String,
}
#[doc = "`SkillHubHit`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SkillHubHit {
    pub description: ::std::string::String,
    pub name: ::std::string::String,
}
#[doc = "``hermes_cli.skills_hub.inspect_skill``; ``{}`` when the identifier resolves nowhere."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SkillInspectInfo {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub description: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub identifier: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skill_md_preview: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tags: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "`SkillsAction`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum SkillsAction {
    #[serde(rename = "list")]
    List,
    #[serde(rename = "search")]
    Search,
    #[serde(rename = "install")]
    Install,
    #[serde(rename = "browse")]
    Browse,
    #[serde(rename = "inspect")]
    Inspect,
}
impl ::std::fmt::Display for SkillsAction {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::List => f.write_str("list"),
            Self::Search => f.write_str("search"),
            Self::Install => f.write_str("install"),
            Self::Browse => f.write_str("browse"),
            Self::Inspect => f.write_str("inspect"),
        }
    }
}
impl ::std::str::FromStr for SkillsAction {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "list" => Ok(Self::List),
            "search" => Ok(Self::Search),
            "install" => Ok(Self::Install),
            "browse" => Ok(Self::Browse),
            "inspect" => Ok(Self::Inspect),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for SkillsAction {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for SkillsAction {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``query`` is the search text / hub identifier / browse page (digits); ``page`` / ``page_size``\napply to ``browse``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SkillsManageParams {
    #[serde(default = "defaults::skills_manage_params_action")]
    pub action: SkillsAction,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub page: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub page_size: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub query: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for SkillsManageParams {
    fn default() -> Self {
        Self {
            action: defaults::skills_manage_params_action(),
            page: Default::default(),
            page_size: Default::default(),
            profile: Default::default(),
            query: Default::default(),
        }
    }
}
#[doc = "Shape follows the action: ``list`` → ``skills`` (category → names); ``search`` → ``results``;\n``install`` → ``installed`` + ``name``; ``browse`` → ``items`` + paging; ``inspect`` → ``info``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SkillsManageResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub info: ::std::option::Option<SkillInspectInfo>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub installed: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub items: ::std::option::Option<::std::vec::Vec<SkillBrowseItem>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub page: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub results: ::std::option::Option<::std::vec::Vec<SkillHubHit>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub skills: ::std::option::Option<
        ::std::collections::HashMap<::std::string::String, ::std::vec::Vec<::std::string::String>>,
    >,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub total: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub total_pages: ::std::option::Option<i64>,
}
#[doc = "``agent.skill_commands.reload_skills``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SkillsReloadDiff {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub added: ::std::vec::Vec<SkillCommandRef>,
    #[serde(default)]
    pub commands: i64,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub removed: ::std::vec::Vec<SkillCommandRef>,
    #[serde(default)]
    pub total: i64,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub unchanged: ::std::vec::Vec<::std::string::String>,
}
#[doc = "``session_id`` binds the rescan to that session's profile and workspace (project skills);\n``profile`` scopes a session-less rescan."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SkillsReloadParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`SkillsReloadResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SkillsReloadResult {
    pub output: ::std::string::String,
    pub result: SkillsReloadDiff,
}
#[doc = "``tui_gateway/change_watcher.py::resolve_skin`` — the resolved active skin (``HermesSkin``).\n``{}`` when the skin engine failed to load. Colour maps are token → colour string."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SkinPayload {
    #[serde(default)]
    pub banner_hero: ::std::string::String,
    #[serde(default)]
    pub banner_logo: ::std::string::String,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub branding: ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub colors: ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub dark_colors: ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    #[serde(default)]
    pub description: ::std::string::String,
    #[serde(default)]
    pub help_header: ::std::string::String,
    #[serde(
        default,
        skip_serializing_if = ":: std :: collections :: HashMap::is_empty"
    )]
    pub light_colors: ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    #[serde(default)]
    pub name: ::std::string::String,
    #[serde(default)]
    pub tool_prefix: ::std::string::String,
}
#[doc = "`SlashExecParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SlashExecParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ask_owner: ::std::option::Option<::std::string::String>,
    pub command: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "Plain worker/plugin text in ``output`` (+ ``warning``), or — when the command was rerouted to\n``command.dispatch`` — that method's directive fields with ``type`` set."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SlashExecResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub notice: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub output: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub target: ::std::option::Option<::std::string::String>,
    #[serde(
        rename = "type",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub type_: ::std::option::Option<DispatchType>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub warning: ::std::option::Option<::std::string::String>,
}
#[doc = "`Source`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Source {
    #[serde(rename = "cli")]
    Cli,
    #[serde(rename = "tui")]
    Tui,
    #[serde(rename = "gui")]
    Gui,
    #[serde(rename = "acp")]
    Acp,
    #[serde(rename = "tool")]
    Tool,
    #[serde(rename = "oneshot")]
    Oneshot,
}
impl ::std::fmt::Display for Source {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Cli => f.write_str("cli"),
            Self::Tui => f.write_str("tui"),
            Self::Gui => f.write_str("gui"),
            Self::Acp => f.write_str("acp"),
            Self::Tool => f.write_str("tool"),
            Self::Oneshot => f.write_str("oneshot"),
        }
    }
}
impl ::std::str::FromStr for Source {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "cli" => Ok(Self::Cli),
            "tui" => Ok(Self::Tui),
            "gui" => Ok(Self::Gui),
            "acp" => Ok(Self::Acp),
            "tool" => Ok(Self::Tool),
            "oneshot" => Ok(Self::Oneshot),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Source {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Source {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::default::Default for Source {
    fn default() -> Self {
        Source::Cli
    }
}
#[doc = "Index row (``server._append_spawn_tree_index``) or a legacy file scan."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SpawnTreeEntry {
    #[serde(default)]
    pub count: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub finished_at: ::std::option::Option<f64>,
    #[serde(default)]
    pub label: ::std::string::String,
    pub path: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_at: ::std::option::Option<f64>,
}
#[doc = "`SpawnTreeListParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SpawnTreeListParams {
    #[serde(default)]
    pub cross_session: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub limit: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`SpawnTreeListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SpawnTreeListResult {
    pub entries: ::std::vec::Vec<SpawnTreeEntry>,
}
#[doc = "`SpawnTreeLoadParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SpawnTreeLoadParams {
    pub path: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "The snapshot file as written by ``spawn_tree.save`` (open: the file is the contract)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SpawnTreeLoadResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub finished_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub label: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_at: ::std::option::Option<f64>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub subagents: ::std::vec::Vec<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
}
#[doc = "`SpawnTreeSaveParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SpawnTreeSaveParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub finished_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub label: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_at: ::std::option::Option<f64>,
    pub subagents: ::std::vec::Vec<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
}
#[doc = "`SpawnTreeSaveResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SpawnTreeSaveResult {
    pub path: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "Source identity returned by the browser upload route, checked against the live profile."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct StagedFileUpload {
    pub install_id: ::std::string::String,
    pub path: ::std::string::String,
    pub profile_home: ::std::string::String,
}
#[doc = "`StartedAt`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum StartedAt {
    Number(f64),
    Integer(i64),
}
impl ::std::default::Default for StartedAt {
    fn default() -> Self {
        StartedAt::Number(0_f64)
    }
}
impl ::std::fmt::Display for StartedAt {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match self {
            Self::Number(x) => x.fmt(f),
            Self::Integer(x) => x.fmt(f),
        }
    }
}
impl ::std::str::FromStr for StartedAt {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if let Ok(v) = value.parse() {
            Ok(Self::Number(v))
        } else if let Ok(v) = value.parse() {
            Ok(Self::Integer(v))
        } else {
            Err("string conversion failed for all variants".into())
        }
    }
}
impl ::std::convert::TryFrom<&str> for StartedAt {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for StartedAt {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::From<f64> for StartedAt {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}
impl ::std::convert::From<i64> for StartedAt {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}
#[doc = "`State`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum State {
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "limited")]
    Limited,
    #[serde(rename = "unknown")]
    Unknown,
    #[serde(rename = "unavailable")]
    Unavailable,
}
impl ::std::fmt::Display for State {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Ready => f.write_str("ready"),
            Self::Limited => f.write_str("limited"),
            Self::Unknown => f.write_str("unknown"),
            Self::Unavailable => f.write_str("unavailable"),
        }
    }
}
impl ::std::str::FromStr for State {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "ready" => Ok(Self::Ready),
            "limited" => Ok(Self::Limited),
            "unknown" => Ok(Self::Unknown),
            "unavailable" => Ok(Self::Unavailable),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for State {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for State {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`Status`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Status {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "started")]
    Started,
    #[serde(rename = "unknown")]
    Unknown,
    #[serde(rename = "terminal")]
    Terminal,
}
impl ::std::fmt::Display for Status {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Queued => f.write_str("queued"),
            Self::Started => f.write_str("started"),
            Self::Unknown => f.write_str("unknown"),
            Self::Terminal => f.write_str("terminal"),
        }
    }
}
impl ::std::str::FromStr for Status {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "queued" => Ok(Self::Queued),
            "started" => Ok(Self::Started),
            "unknown" => Ok(Self::Unknown),
            "terminal" => Ok(Self::Terminal),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Status {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Status {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``server._status_update`` and the direct emitters (goal / loop / heartbeat / process)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct StatusUpdatePayload {
    pub kind: ::std::string::String,
    pub text: ::std::string::String,
}
#[doc = "`SteerStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum SteerStatus {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "rejected")]
    Rejected,
}
impl ::std::fmt::Display for SteerStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Queued => f.write_str("queued"),
            Self::Rejected => f.write_str("rejected"),
        }
    }
}
impl ::std::str::FromStr for SteerStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "queued" => Ok(Self::Queued),
            "rejected" => Ok(Self::Rejected),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for SteerStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for SteerStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`Step`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Step {
    #[serde(rename = "preferences")]
    Preferences,
    #[serde(rename = "model")]
    Model,
}
impl ::std::fmt::Display for Step {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Preferences => f.write_str("preferences"),
            Self::Model => f.write_str("model"),
        }
    }
}
impl ::std::str::FromStr for Step {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "preferences" => Ok(Self::Preferences),
            "model" => Ok(Self::Model),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Step {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Step {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::default::Default for Step {
    fn default() -> Self {
        Step::Preferences
    }
}
#[doc = "`StoredTranscriptParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct StoredTranscriptParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cursor: ::std::option::Option<::std::string::String>,
    #[serde(default)]
    pub inline_images: bool,
    #[serde(default = "defaults::default_u64::<i64, 100>")]
    pub limit: i64,
    #[serde(default = "defaults::stored_transcript_params_order")]
    pub order: Order,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub subagent_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`StoredTranscriptResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct StoredTranscriptResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub available: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub child_session_id: ::std::option::Option<::std::string::String>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub next_cursor: ::std::option::Option<::std::string::String>,
    pub reset: bool,
    pub rows: ::std::vec::Vec<StoredTranscriptRow>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub running: ::std::option::Option<bool>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub subagent_id: ::std::option::Option<::std::string::String>,
}
#[doc = "``row_kind: 'message'`` is a ``session.resume`` ``display_messages`` row. ``row_kind: 'compaction'``\nis a compaction handoff at its position: ``role: 'system'``, ``text`` the summary a reader sees (not\nthe parts written for the model), ``compacted_messages``, ``timestamp`` and the stored ``row_id``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct StoredTranscriptRow {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub args: ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub compacted_messages: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub content: ::std::option::Option<::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_kind: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_metadata: ::std::option::Option<::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub labels: ::std::option::Option<::std::vec::Vec<ToolLabel>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning: ::std::option::Option<::std::string::String>,
    pub role: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub row_id: ::std::option::Option<i64>,
    pub row_kind: RowKind,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub timestamp: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_call_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub truncated: ::std::option::Option<bool>,
}
#[doc = "``prompt_turn._invoke_agent._stream`` (message.delta: ``text`` + optional ``rendered``),\n``agent_callbacks._agent_cbs`` (reasoning.delta / thinking.delta), ``tool_progress._progress_reasoning``\n(reasoning.available). ``verbose`` rides only when the session's verbose reasoning mode is on."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct StreamDeltaPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rendered: ::std::option::Option<::std::string::String>,
    pub text: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub verbose: ::std::option::Option<bool>,
}
#[doc = "``tool_progress._progress_subagent`` — every ``subagent.*`` frame; identity fields are optional\nbecause older emitters omit them and the TUI spawn tree falls back to flat rendering."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubagentEventPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub api_calls: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub child_session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub delegation_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub depth: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub duration_seconds: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub files_read: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub files_written: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    pub goal: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub input_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub output_tail: ::std::option::Option<::std::vec::Vec<SubagentOutputTailEntry>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub output_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub parent_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning_tokens: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<SubagentStatus>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub subagent_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub summary: ::std::option::Option<::std::string::String>,
    pub task_count: i64,
    pub task_index: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_count: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_preview: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub toolsets: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "`SubagentIdParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubagentIdParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    pub subagent_id: ::std::string::String,
}
#[doc = "`SubagentInterruptResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubagentInterruptResult {
    pub found: bool,
    pub subagent_id: ::std::string::String,
}
#[doc = "``delegations``: recently failed async delegation tasks for the session (durable store), newest first."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SubagentListResult {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub delegations: ::std::vec::Vec<FailedDelegation>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub subagents: ::std::vec::Vec<SubagentSnapshot>,
}
#[doc = "``agent/subagents/results.py::_extract_output_tail`` row."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubagentOutputTailEntry {
    pub is_error: bool,
    pub preview: ::std::string::String,
    pub tool: ::std::string::String,
}
#[doc = "`SubagentRosterEntry`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubagentRosterEntry {
    #[serde(default)]
    pub background: i64,
    pub session_id: ::std::string::String,
    #[serde(default)]
    pub subagents: i64,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub tasks: ::std::vec::Vec<SubagentRosterTask>,
}
#[doc = "`SubagentRosterResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SubagentRosterResult {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub sessions: ::std::vec::Vec<SubagentRosterEntry>,
}
#[doc = "One live top-level child on ``subagent.roster`` (sidebar hover/focus popover)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubagentRosterTask {
    pub goal: ::std::string::String,
    pub started_at: f64,
    pub status: SubagentStatus,
    pub subagent_id: ::std::string::String,
}
#[doc = "``methods_subagents._SUBAGENT_SNAPSHOT_FIELDS`` projection of one live child record."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubagentSnapshot {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub accepting_steer: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub child_session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub delegation_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub depth: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub goal: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_tool: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub parent_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub started_at: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<SubagentStatus>,
    pub subagent_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_count: ::std::option::Option<i64>,
}
#[doc = "Lifecycle of one delegated child (``agent/subagents/child_run.py``); ``failed`` /\n``error`` / ``timeout`` / ``interrupted`` / ``completed`` are terminal."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum SubagentStatus {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "timeout")]
    Timeout,
    #[serde(rename = "interrupted")]
    Interrupted,
}
impl ::std::fmt::Display for SubagentStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Queued => f.write_str("queued"),
            Self::Running => f.write_str("running"),
            Self::Completed => f.write_str("completed"),
            Self::Failed => f.write_str("failed"),
            Self::Error => f.write_str("error"),
            Self::Timeout => f.write_str("timeout"),
            Self::Interrupted => f.write_str("interrupted"),
        }
    }
}
impl ::std::str::FromStr for SubagentStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "queued" => Ok(Self::Queued),
            "running" => Ok(Self::Running),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            "error" => Ok(Self::Error),
            "timeout" => Ok(Self::Timeout),
            "interrupted" => Ok(Self::Interrupted),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for SubagentStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for SubagentStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`SubagentSteerParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubagentSteerParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    pub subagent_id: ::std::string::String,
    pub text: ::std::string::String,
}
#[doc = "``queued`` is not ``delivered``: a child past its final tool batch surfaces ``missed_steer``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubagentSteerResult {
    pub status: SteerStatus,
    pub subagent_id: ::std::string::String,
    pub text: ::std::string::String,
}
#[doc = "``available`` is false while the child has no live transcript yet (or it was cleaned up)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubagentTailResult {
    #[serde(default)]
    pub available: bool,
    pub subagent_id: ::std::string::String,
    #[serde(default)]
    pub text: ::std::string::String,
    #[serde(default)]
    pub truncated: bool,
}
#[doc = "`SubscriptionChangeEffect`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum SubscriptionChangeEffect {
    #[serde(rename = "charge_now")]
    ChargeNow,
    #[serde(rename = "scheduled")]
    Scheduled,
    #[serde(rename = "no_op")]
    NoOp,
    #[serde(rename = "blocked")]
    Blocked,
}
impl ::std::fmt::Display for SubscriptionChangeEffect {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::ChargeNow => f.write_str("charge_now"),
            Self::Scheduled => f.write_str("scheduled"),
            Self::NoOp => f.write_str("no_op"),
            Self::Blocked => f.write_str("blocked"),
        }
    }
}
impl ::std::str::FromStr for SubscriptionChangeEffect {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "charge_now" => Ok(Self::ChargeNow),
            "scheduled" => Ok(Self::Scheduled),
            "no_op" => Ok(Self::NoOp),
            "blocked" => Ok(Self::Blocked),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for SubscriptionChangeEffect {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for SubscriptionChangeEffect {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Either a target tier (downgrade / same-price change) or ``cancel`` (period-end cancellation)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SubscriptionChangeParams {
    #[serde(default)]
    pub cancel: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub subscription_type_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`SubscriptionContext`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum SubscriptionContext {
    #[serde(rename = "personal")]
    Personal,
    #[serde(rename = "team")]
    Team,
}
impl ::std::fmt::Display for SubscriptionContext {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Personal => f.write_str("personal"),
            Self::Team => f.write_str("team"),
        }
    }
}
impl ::std::str::FromStr for SubscriptionContext {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "personal" => Ok(Self::Personal),
            "team" => Ok(Self::Team),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for SubscriptionContext {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for SubscriptionContext {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`SubscriptionPreviewParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SubscriptionPreviewParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub subscription_type_id: ::std::option::Option<::std::string::String>,
}
#[doc = "``_serialize_subscription_preview`` on success; ``effect`` drives the confirm copy."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubscriptionPreviewResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub actor: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub amount_due_now_cents: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub code: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub current_tier_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub current_tier_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub effect: ::std::option::Option<SubscriptionChangeEffect>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub effective_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub monthly_credits_delta: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub payload:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub portal_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub recovery: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::subscription_preview_result_retry_after")]
    pub retry_after: RetryAfter,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub target_tier_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub target_tier_name: ::std::option::Option<::std::string::String>,
}
#[doc = "``_serialize_subscription_state``; the view's fallback emits only ``ok / logged_in / error``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubscriptionStateResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub can_change_plan: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context: ::std::option::Option<SubscriptionContext>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub current: ::std::option::Option<CurrentSubscription>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub is_admin: ::std::option::Option<bool>,
    pub logged_in: bool,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub org_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub org_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paid_plan: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plan_usage: ::std::option::Option<PlanUsage>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub portal_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub role: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tiers: ::std::option::Option<::std::vec::Vec<SubscriptionTierOption>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage: ::std::option::Option<UsageModel>,
}
#[doc = "`SubscriptionTierOption`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubscriptionTierOption {
    pub dollars_per_month_display: ::std::string::String,
    pub is_current: bool,
    pub is_enabled: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub monthly_credits: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    pub tier_id: ::std::string::String,
    pub tier_order: i64,
}
#[doc = "`SubscriptionUpgradeParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SubscriptionUpgradeParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub idempotency_key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub subscription_type_id: ::std::option::Option<::std::string::String>,
}
#[doc = "The money route: ``status`` separates a completed upgrade from an SCA / decline that must\nfinish in the portal at ``recovery_url``; ``idempotency_key`` is echoed (also on error) so a\nretry reuses it."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SubscriptionUpgradeResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub actor: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub code: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub idempotency_key: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    pub ok: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub payload:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub portal_url: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub recovery: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub recovery_url: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::subscription_upgrade_result_retry_after")]
    pub retry_after: RetryAfter,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub target_tier_name: ::std::option::Option<::std::string::String>,
}
#[doc = "Original command, redacted server-side before any password-injection rewrite."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SudoRequestParams {
    #[serde(default)]
    pub command: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "`Summary`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct Summary(::std::string::String);
impl ::std::ops::Deref for Summary {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<Summary> for ::std::string::String {
    fn from(value: Summary) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for Summary {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 500usize {
            return Err("longer than 500 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for Summary {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Summary {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for Summary {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`SyncImports`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum SyncImports {
    Boolean(bool),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for SyncImports {
    fn default() -> Self {
        SyncImports::Null
    }
}
impl ::std::convert::From<bool> for SyncImports {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "`SystemBatteryParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct SystemBatteryParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`SystemBatteryResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SystemBatteryResult {
    pub available: bool,
    #[serde(default = "defaults::system_battery_result_category")]
    pub category: BatteryCategory,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub percent: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plugged: ::std::option::Option<bool>,
}
#[doc = "`Target`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Target {
    String(::std::string::String),
    Integer(i64),
}
impl ::std::fmt::Display for Target {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match self {
            Self::String(x) => x.fmt(f),
            Self::Integer(x) => x.fmt(f),
        }
    }
}
impl ::std::convert::From<i64> for Target {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}
#[doc = "The side agent runs detached; its answer lands on the parent session as an event carrying\nthis ``task_id``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct TaskIdResult {
    pub task_id: ::std::string::String,
}
#[doc = "`TempDir`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct TempDir(::std::string::String);
impl ::std::ops::Deref for TempDir {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<TempDir> for ::std::string::String {
    fn from(value: TempDir) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for TempDir {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 512usize {
            return Err("longer than 512 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for TempDir {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for TempDir {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for TempDir {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`Terminal`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Terminal {
    #[serde(rename = "kitty")]
    Kitty,
    #[serde(rename = "unicode")]
    Unicode,
}
impl ::std::fmt::Display for Terminal {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Kitty => f.write_str("kitty"),
            Self::Unicode => f.write_str("unicode"),
        }
    }
}
impl ::std::str::FromStr for Terminal {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "kitty" => Ok(Self::Kitty),
            "unicode" => Ok(Self::Unicode),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Terminal {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Terminal {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::default::Default for Terminal {
    fn default() -> Self {
        Terminal::Unicode
    }
}
#[doc = "`TerminalClosePayload`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct TerminalClosePayload {
    pub process_id: ::std::string::String,
}
#[doc = "``session_notifications`` process_registry.on_output."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct TerminalOutputPayload {
    pub chunk: ::std::string::String,
    pub process_id: ::std::string::String,
}
#[doc = "`TerminalResizeParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct TerminalResizeParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cols: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
}
#[doc = "`TerminalResizeResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct TerminalResizeResult {
    pub cols: i64,
}
#[doc = "``tools/set_theme_tool.py`` values; accent is a swatch id, ``theme`` or ``#rrggbb``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ThemeApplyRequestParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub accent: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub layout: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mode: ::std::option::Option<ThemeMode>,
    pub session_id: ::std::string::String,
}
#[doc = "`ThemeMode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ThemeMode {
    #[serde(rename = "light")]
    Light,
    #[serde(rename = "dark")]
    Dark,
    #[serde(rename = "system")]
    System,
}
impl ::std::fmt::Display for ThemeMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Light => f.write_str("light"),
            Self::Dark => f.write_str("dark"),
            Self::System => f.write_str("system"),
        }
    }
}
impl ::std::str::FromStr for ThemeMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "light" => Ok(Self::Light),
            "dark" => Ok(Self::Dark),
            "system" => Ok(Self::System),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ThemeMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ThemeMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ThemePickRequestParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ThemePickRequestParams {
    pub picker: ThemePicker,
    pub session_id: ::std::string::String,
}
#[doc = "``picked`` once the user chose (already applied); ``cancelled`` when the card was dismissed. A response\nwith neither is a cancel."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ThemePickResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cancelled: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub picked: ::std::option::Option<ThemeValues>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub said: ::std::option::Option<::std::string::String>,
}
#[doc = "`ThemePicker`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ThemePicker {
    #[serde(rename = "accent")]
    Accent,
    #[serde(rename = "layout")]
    Layout,
}
impl ::std::fmt::Display for ThemePicker {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Accent => f.write_str("accent"),
            Self::Layout => f.write_str("layout"),
        }
    }
}
impl ::std::str::FromStr for ThemePicker {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "accent" => Ok(Self::Accent),
            "layout" => Ok(Self::Layout),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ThemePicker {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ThemePicker {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "What the renderer applied. ``accent`` is a swatch id, ``custom:#rrggbb``, or null for the theme's own."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct ThemeValues {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub accent: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub layout: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub mode: ::std::option::Option<ThemeMode>,
}
#[doc = "`Threshold`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Threshold {
    Number(f64),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for Threshold {
    fn default() -> Self {
        Threshold::Null
    }
}
impl ::std::convert::From<f64> for Threshold {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}
#[doc = "``tools/tip_tool.py``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct TipShowPayload {
    pub selector: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub side: ::std::option::Option<::std::string::String>,
    pub text: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
}
#[doc = "``tool_progress._normalize_todo_state``: the authoritative todo snapshot."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct TodoState {
    pub revision: i64,
    pub todos: ::std::vec::Vec<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
}
#[doc = "``tool_progress._normalize_todo_state`` — full task snapshot."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct TodoUpdatedPayload {
    pub revision: i64,
    pub todos: ::std::vec::Vec<::serde_json::Value>,
}
#[doc = "`Tool`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct Tool(::std::string::String);
impl ::std::ops::Deref for Tool {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<Tool> for ::std::string::String {
    fn from(value: Tool) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for Tool {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 64usize {
            return Err("longer than 64 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for Tool {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Tool {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for Tool {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "``tool_progress._on_tool_complete``; ``todos``/``revision`` merged in for the todo tools."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolCompletePayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub args: ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub duration_s: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub image_path: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub inline_diff: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub labels: ::std::option::Option<::std::vec::Vec<ToolLabel>>,
    pub name: ::std::string::String,
    #[serde(default = "defaults::tool_complete_payload_result")]
    pub result: ::serde_json::Value,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub result_text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub revision: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub summary: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub todos: ::std::option::Option<::std::vec::Vec<::serde_json::Value>>,
    pub tool_id: ::std::string::String,
}
#[doc = "``agent_callbacks`` tool_gen_callback."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolGeneratingPayload {
    pub name: ::std::string::String,
}
#[doc = "``tools.tool_labels.ToolLabel`` — what one call executed through the tool_search bridge is,\nin words. Clients render ``text`` (or ``app``/``action`` in their own columns) and never parse\nthe tool name themselves."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolLabel {
    pub action: ::std::string::String,
    pub app: ::std::string::String,
    pub emoji: ::std::string::String,
    pub kind: ToolLabelKind,
    pub name: ::std::string::String,
    #[serde(default)]
    pub preview: ::std::string::String,
    pub text: ::std::string::String,
}
#[doc = "Which surface one inner call of a bridged ``tool_call`` runs on."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ToolLabelKind {
    #[serde(rename = "connector")]
    Connector,
    #[serde(rename = "mcp")]
    Mcp,
    #[serde(rename = "tool")]
    Tool,
}
impl ::std::fmt::Display for ToolLabelKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Connector => f.write_str("connector"),
            Self::Mcp => f.write_str("mcp"),
            Self::Tool => f.write_str("tool"),
        }
    }
}
impl ::std::str::FromStr for ToolLabelKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "connector" => Ok(Self::Connector),
            "mcp" => Ok(Self::Mcp),
            "tool" => Ok(Self::Tool),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ToolLabelKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ToolLabelKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``tool_progress._progress_output_risk``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolOutputRiskPayload {
    pub findings: ::std::vec::Vec<::std::string::String>,
    pub name: ::std::string::String,
    pub redacted: bool,
    pub risk: ::std::string::String,
    pub tool_id: ::std::string::String,
}
#[doc = "``tools.context.tool_progress_payload`` — an MCP server's\n``notifications/progress`` for a running call, throttled to one per 500 ms per call."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolProgressPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub message: ::std::option::Option<::std::string::String>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub percent: ::std::option::Option<i64>,
    pub progress: f64,
    pub tool_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub total: ::std::option::Option<f64>,
}
#[doc = "`ToolShowRow`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolShowRow {
    pub description: ::std::string::String,
    pub name: ::std::string::String,
}
#[doc = "`ToolShowSection`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolShowSection {
    pub name: ::std::string::String,
    pub tools: ::std::vec::Vec<ToolShowRow>,
}
#[doc = "``tool_progress._on_tool_start`` (+ ``agent_callbacks._mirror_subagent_to_child`` rows with\n``preview`` and empty ``args``). ``todos``/``revision`` are NOT set by the emitter; kept optional\nbecause tool.start rows may pass through connector redaction unchanged."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolStartPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub args: ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub args_text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub labels: ::std::option::Option<::std::vec::Vec<ToolLabel>>,
    pub name: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub preview: ::std::option::Option<::std::string::String>,
    pub tool_id: ::std::string::String,
}
#[doc = "`ToolsAction`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ToolsAction {
    #[serde(rename = "enable")]
    Enable,
    #[serde(rename = "disable")]
    Disable,
}
impl ::std::fmt::Display for ToolsAction {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Enable => f.write_str("enable"),
            Self::Disable => f.write_str("disable"),
        }
    }
}
impl ::std::str::FromStr for ToolsAction {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "enable" => Ok(Self::Enable),
            "disable" => Ok(Self::Disable),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ToolsAction {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ToolsAction {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ToolsChange`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolsChange {
    pub connector: ::std::string::String,
    pub disabled_tools: ::std::vec::Vec<::std::string::String>,
    #[serde(rename = "type")]
    pub type_: ToolsChangeType,
}
#[doc = "`ToolsChangeType`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ToolsChangeType {
    #[serde(rename = "tools")]
    Tools,
}
impl ::std::fmt::Display for ToolsChangeType {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Tools => f.write_str("tools"),
        }
    }
}
impl ::std::str::FromStr for ToolsChangeType {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "tools" => Ok(Self::Tools),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ToolsChangeType {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ToolsChangeType {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``names`` are toolset keys or ``server:tool`` MCP targets; with ``session_id`` the live session's\nprofile is authoritative and its agent is rebuilt."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolsConfigureParams {
    pub action: ToolsAction,
    pub names: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`ToolsConfigureResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolsConfigureResult {
    pub changed: ::std::vec::Vec<::std::string::String>,
    pub enabled_toolsets: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub info: ::std::option::Option<SessionLiveInfo>,
    pub missing_servers: ::std::vec::Vec<::std::string::String>,
    pub reset: bool,
    pub unknown: ::std::vec::Vec<::std::string::String>,
}
#[doc = "`ToolsShowResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolsShowResult {
    pub sections: ::std::vec::Vec<ToolShowSection>,
    pub total: i64,
}
#[doc = "`ToolsetEntry`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolsetEntry {
    #[serde(default)]
    pub description: ::std::string::String,
    #[serde(default = "defaults::default_bool::<true>")]
    pub enabled: bool,
    #[serde(default)]
    pub label: ::std::string::String,
    pub name: ::std::string::String,
    #[serde(default)]
    pub tool_count: i64,
}
#[doc = "One row of ``methods_tools._toolset_rows``; ``tools`` only when the caller asked for them\n(``tools.list``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolsetRow {
    pub description: ::std::string::String,
    pub enabled: bool,
    pub name: ::std::string::String,
    pub tool_count: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tools: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}
#[doc = "`ToolsetsListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ToolsetsListResult {
    pub toolsets: ::std::vec::Vec<ToolsetRow>,
}
#[doc = "`TopUpAmount`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum TopUpAmount {
    Number(f64),
    String(::std::string::String),
    Null,
}
impl ::std::default::Default for TopUpAmount {
    fn default() -> Self {
        TopUpAmount::Null
    }
}
impl ::std::convert::From<f64> for TopUpAmount {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}
#[doc = "Which built-in tour ``start`` without steps runs."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum TourPreset {
    #[serde(rename = "quick")]
    Quick,
    #[serde(rename = "full")]
    Full,
}
impl ::std::fmt::Display for TourPreset {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Quick => f.write_str("quick"),
            Self::Full => f.write_str("full"),
        }
    }
}
impl ::std::str::FromStr for TourPreset {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "quick" => Ok(Self::Quick),
            "full" => Ok(Self::Full),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for TourPreset {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for TourPreset {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``tools/tour_tool.py`` field set."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct TourRequestParams {
    pub action: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub preset: ::std::option::Option<TourPreset>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub selector: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub side: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub step_index: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub steps: ::std::option::Option<::std::vec::Vec<TourStep>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub surface: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
}
#[doc = "`TourStep`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct TourStep {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub selector: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub side: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
}
#[doc = "One transcript row as the gateway PROJECTS it for renderers (``session_history._project_history``):\n``text``, display-only ``timestamp`` / ``display_kind`` / ``display_metadata``, the durable ``row_id``\nrewind targets, and for tool rows raw ``content``, ``tool_call_id``, ``name``, ``context`` and ``args``.\nAssistant detail sidecars (``reasoning``, …) ride as extra keys."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct TranscriptMessage {
    #[serde(
        default,
        deserialize_with = "crate::overrides::deserialize_archived_truncated",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub archived_truncated: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub args: ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub content: ::std::option::Option<::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_kind: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub display_metadata: ::std::option::Option<::serde_json::Value>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub labels: ::std::option::Option<::std::vec::Vec<ToolLabel>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reasoning: ::std::option::Option<::std::string::String>,
    pub role: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub row_id: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub timestamp: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub tool_call_id: ::std::option::Option<::std::string::String>,
}
#[doc = "`Trigger`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Trigger {
    #[serde(rename = "launch")]
    Launch,
    #[serde(rename = "switch")]
    Switch,
}
impl ::std::fmt::Display for Trigger {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Launch => f.write_str("launch"),
            Self::Switch => f.write_str("switch"),
        }
    }
}
impl ::std::str::FromStr for Trigger {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "launch" => Ok(Self::Launch),
            "switch" => Ok(Self::Switch),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Trigger {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Trigger {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``prompt_turn._result_status``."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum TurnStatus {
    #[serde(rename = "complete")]
    Complete,
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "interrupted")]
    Interrupted,
}
impl ::std::fmt::Display for TurnStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Complete => f.write_str("complete"),
            Self::Error => f.write_str("error"),
            Self::Interrupted => f.write_str("interrupted"),
        }
    }
}
impl ::std::str::FromStr for TurnStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "complete" => Ok(Self::Complete),
            "error" => Ok(Self::Error),
            "interrupted" => Ok(Self::Interrupted),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for TurnStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for TurnStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`Type`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Type {
    #[serde(rename = "session")]
    Session,
    #[serde(rename = "pid")]
    Pid,
}
impl ::std::fmt::Display for Type {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Session => f.write_str("session"),
            Self::Pid => f.write_str("pid"),
        }
    }
}
impl ::std::str::FromStr for Type {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "session" => Ok(Self::Session),
            "pid" => Ok(Self::Pid),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Type {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Type {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`UiMetaConflict`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct UiMetaConflict {
    #[serde(default)]
    pub actual: i64,
    #[serde(default = "defaults::ui_meta_conflict_expected")]
    pub expected: ::serde_json::Value,
}
impl ::std::default::Default for UiMetaConflict {
    fn default() -> Self {
        Self {
            actual: Default::default(),
            expected: defaults::ui_meta_conflict_expected(),
        }
    }
}
#[doc = "`UndoIntent`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum UndoIntent {
    #[serde(rename = "retry")]
    Retry,
    #[serde(rename = "undo")]
    Undo,
}
impl ::std::fmt::Display for UndoIntent {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Retry => f.write_str("retry"),
            Self::Undo => f.write_str("undo"),
        }
    }
}
impl ::std::str::FromStr for UndoIntent {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "retry" => Ok(Self::Retry),
            "undo" => Ok(Self::Undo),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for UndoIntent {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for UndoIntent {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``/undo``'s line naming the files the undone turns changed and pointing at ``/rollback``: ``files`` are\nthe changed paths, ``text`` is the rendered line in the backend's language."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct UndoRollbackHint {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub files: ::std::vec::Vec<::std::string::String>,
    pub text: ::std::string::String,
}
#[doc = "``tui_gateway/server.py::_get_usage`` + ``agent/context_breakdown.py::context_usage_fields``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct Usage {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub active_subagents: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub avg_latency_s: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub avg_tps: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cache_hit_pct: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cache_read: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cache_warm_until: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cache_write: ::std::option::Option<i64>,
    #[serde(default)]
    pub calls: i64,
    #[serde(default)]
    pub completion: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub compressions: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_estimated: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_max: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_percent: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_source: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub context_used: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cost_status: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cost_usd: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub dev_credits_spent_micros: ::std::option::Option<i64>,
    #[serde(default)]
    pub input: i64,
    #[serde(default)]
    pub model: ::std::string::String,
    #[serde(default)]
    pub output: i64,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plan_gauge: ::std::option::Option<PlanGauge>,
    #[serde(default)]
    pub prompt: i64,
    #[serde(default)]
    pub reasoning: i64,
    #[serde(default)]
    pub total: i64,
}
#[doc = "``_serialize_usage_bar``: one bar, magnitudes pre-formatted; ``pct_used`` only for ``plan``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct UsageBar {
    pub fill_fraction: f64,
    pub kind: UsageBarKind,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pct_used: ::std::option::Option<i64>,
    pub remaining_display: ::std::string::String,
    pub spent_display: ::std::string::String,
    pub total_display: ::std::string::String,
}
#[doc = "`UsageBarKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum UsageBarKind {
    #[serde(rename = "plan")]
    Plan,
    #[serde(rename = "topup")]
    Topup,
}
impl ::std::fmt::Display for UsageBarKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Plan => f.write_str("plan"),
            Self::Topup => f.write_str("topup"),
        }
    }
}
impl ::std::str::FromStr for UsageBarKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "plan" => Ok(Self::Plan),
            "topup" => Ok(Self::Topup),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for UsageBarKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for UsageBarKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``agent/plan_limits.py::LimitHit`` — a usage-window plan's limit: what ran out, when it resets, and\nthe one-click ways on (switch to a recommended model, use / add credits)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct UsageLimit {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub credits: ::std::option::Option<UsageLimitCredits>,
    #[serde(default)]
    pub current_model: ::std::string::String,
    pub gauge_id: ::std::string::String,
    pub limit_name: ::std::string::String,
    pub message: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resets_at_ms: ::std::option::Option<i64>,
    pub scope: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub suggestions: ::std::vec::Vec<UsageLimitSuggestion>,
}
#[doc = "``agent/plan_limits.py::CreditsOption`` — ``use_credits`` (turn on Keep going), ``add_credits``, or\n``add_credits_and_keep_going`` (both: Keep going is off and there is no balance)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct UsageLimitCredits {
    pub action: ::std::string::String,
}
#[doc = "``agent/plan_limits.py::ModelSuggestion`` — a recommended model that still works past the limit."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct UsageLimitSuggestion {
    pub label: ::std::string::String,
    pub model: ::std::string::String,
    pub note: ::std::string::String,
    #[serde(default = "defaults::usage_limit_suggestion_provider")]
    pub provider: ::std::string::String,
}
#[doc = "``_serialize_usage_model`` — also embedded as ``usage`` in the billing / subscription states,\nwhere the fail-open form is a bare ``{available: false}`` (no ``ok``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct UsageModel {
    pub available: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub has_topup: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ok: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plan_bar: ::std::option::Option<UsageBar>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub plan_name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub renews_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub renews_display: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub subscription_remaining_display: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub topup_bar: ::std::option::Option<UsageBar>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub topup_remaining_display: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub total_spendable_display: ::std::option::Option<::std::string::String>,
}
#[doc = "`UsedKindsItem`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum UsedKindsItem {
    #[serde(rename = "cloud")]
    Cloud,
    #[serde(rename = "local")]
    Local,
    #[serde(rename = "remote")]
    Remote,
    #[serde(rename = "ssh")]
    Ssh,
}
impl ::std::fmt::Display for UsedKindsItem {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Cloud => f.write_str("cloud"),
            Self::Local => f.write_str("local"),
            Self::Remote => f.write_str("remote"),
            Self::Ssh => f.write_str("ssh"),
        }
    }
}
impl ::std::str::FromStr for UsedKindsItem {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "cloud" => Ok(Self::Cloud),
            "local" => Ok(Self::Local),
            "remote" => Ok(Self::Remote),
            "ssh" => Ok(Self::Ssh),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for UsedKindsItem {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for UsedKindsItem {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "The user's own computer, declared by the Hermes Desktop app (Electron only, never the Webapp) when\nits \"Execution on this computer\" setting is on and the connection reaches a backend on ANOTHER\nmachine. The backend offers ``device=\"user\"`` on its device-capable tools and describes this computer\nin the system prompt; every action then crosses the ``device.*`` server requests to this connection\nonly. Electron is the authority: it refuses ``device.exec`` without a grant it minted itself."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct UserDeviceDescriptor {
    #[serde(default = "defaults::user_device_descriptor_app_version")]
    pub app_version: AppVersion,
    pub arch: Arch,
    #[serde(default)]
    pub computer_use: bool,
    pub cwd: Cwd,
    pub device_id: DeviceId,
    pub home: Home,
    pub hostname: Hostname,
    pub mode: UserDeviceDescriptorMode,
    pub os: Os,
    pub os_version: OsVersion,
    pub shell: Shell,
    pub shell_available: bool,
    pub temp_dir: TempDir,
    pub username: Username,
}
#[doc = "`UserDeviceDescriptorMode`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum UserDeviceDescriptorMode {
    #[serde(rename = "ask")]
    Ask,
    #[serde(rename = "always")]
    Always,
}
impl ::std::fmt::Display for UserDeviceDescriptorMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Ask => f.write_str("ask"),
            Self::Always => f.write_str("always"),
        }
    }
}
impl ::std::str::FromStr for UserDeviceDescriptorMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "ask" => Ok(Self::Ask),
            "always" => Ok(Self::Always),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for UserDeviceDescriptorMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for UserDeviceDescriptorMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "The Desktop's \"Execution on this computer\" setting is Off: only the install id, never the machine's\nfacts (hostname, user, home, OS), so a backend learns \"turned off\" and nothing about the computer. It\nwithdraws the device from a session that already had it (its calls get the turned-off error, its tools\nand prompt stay) and never gives it to one that did not. ``device: null`` still means Off for a\nconnection that declared before."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct UserDeviceOff {
    pub device_id: DeviceId,
    pub mode: ::std::string::String,
}
#[doc = "`Username`"]
#[derive(:: serde :: Serialize, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct Username(::std::string::String);
impl ::std::ops::Deref for Username {
    type Target = ::std::string::String;
    fn deref(&self) -> &::std::string::String {
        &self.0
    }
}
impl ::std::convert::From<Username> for ::std::string::String {
    fn from(value: Username) -> Self {
        value.0
    }
}
impl ::std::str::FromStr for Username {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        if value.chars().count() > 512usize {
            return Err("longer than 512 characters".into());
        }
        Ok(Self(value.to_string()))
    }
}
impl ::std::convert::TryFrom<&str> for Username {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Username {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl<'de> ::serde::Deserialize<'de> for Username {
    fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
    where
        D: ::serde::Deserializer<'de>,
    {
        ::std::string::String::deserialize(deserializer)?
            .parse()
            .map_err(|e: self::error::ConversionError| {
                <D::Error as ::serde::de::Error>::custom(e.to_string())
            })
    }
}
#[doc = "`Value`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Value {
    String(::std::string::String),
    Boolean(bool),
    Null,
}
impl ::std::default::Default for Value {
    fn default() -> Self {
        Value::Null
    }
}
impl ::std::convert::From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}
#[doc = "The answer to any one-string prompt (sudo, secret, vault prompts, desktop bridges):\n``''`` means skipped / declined."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ValueResult {
    pub value: ::std::string::String,
}
#[doc = "``secret`` goes straight into the encrypted store; the result carries only the new id."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct VaultAddParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub kind: ::std::option::Option<VaultKind>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub label: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub origin: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub secret:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
}
#[doc = "`VaultAddResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VaultAddResult {
    pub id: ::std::string::String,
}
#[doc = "`VaultCodeRequestParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VaultCodeRequestParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub hint: ::std::option::Option<::std::string::String>,
    pub session_id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub site: ::std::option::Option<::std::string::String>,
}
#[doc = "Metadata-only view (``VaultItemMeta.to_dict`` + ``backend``); never a secret."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VaultItem {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub allowed_origins: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    pub backend: ::std::string::String,
    #[serde(default)]
    pub created_at: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub has_otp: ::std::option::Option<bool>,
    pub id: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub identifier: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub identifier_type: ::std::option::Option<::std::string::String>,
    pub kind: ::std::string::String,
    pub label: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub origin: ::std::option::Option<::std::string::String>,
}
#[doc = "`VaultKind`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum VaultKind {
    #[serde(rename = "login")]
    Login,
    #[serde(rename = "payment")]
    Payment,
    #[serde(rename = "address")]
    Address,
}
impl ::std::fmt::Display for VaultKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Login => f.write_str("login"),
            Self::Payment => f.write_str("payment"),
            Self::Address => f.write_str("address"),
        }
    }
}
impl ::std::str::FromStr for VaultKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "login" => Ok(Self::Login),
            "payment" => Ok(Self::Payment),
            "address" => Ok(Self::Address),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for VaultKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for VaultKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`VaultListResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct VaultListResult {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub items: ::std::vec::Vec<VaultItem>,
}
#[doc = "`VaultLockParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct VaultLockParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`VaultLockResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VaultLockResult {
    #[serde(default = "defaults::default_bool::<true>")]
    pub locked: bool,
}
impl ::std::default::Default for VaultLockResult {
    fn default() -> Self {
        Self {
            locked: defaults::default_bool::<true>(),
        }
    }
}
#[doc = "``target`` is the opaque binding the renderer minted for one in-app browser tab."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VaultPreviewFillParams {
    pub handle: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub target: ::std::string::String,
}
#[doc = "Counts and the page origin only: never a secret."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VaultPreviewFillResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_type: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub filled_fields: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub origin: ::std::option::Option<::std::string::String>,
    pub success: bool,
}
#[doc = "`VaultRemoveParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct VaultRemoveParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`VaultRemoveResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VaultRemoveResult {
    pub removed: bool,
}
#[doc = "`VaultSaveLoginRequestParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VaultSaveLoginRequestParams {
    pub origin: ::std::string::String,
    pub session_id: ::std::string::String,
    pub site: ::std::string::String,
}
#[doc = "`VaultSource`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VaultSource {
    pub display_name: ::std::string::String,
    pub enabled: bool,
    pub installed: bool,
    pub name: ::std::string::String,
    pub needs_unlock: bool,
    pub unlocked: bool,
}
#[doc = "`VaultSourceSetParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct VaultSourceSetParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub enabled: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`VaultSourceSetResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VaultSourceSetResult {
    pub enabled: bool,
    pub name: ::std::string::String,
}
#[doc = "`VaultSourcesResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct VaultSourcesResult {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub sources: ::std::vec::Vec<VaultSource>,
}
#[doc = "The master password is consumed by the manager CLI and never stored or logged."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct VaultUnlockParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub password: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`VaultUnlockRequestParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VaultUnlockRequestParams {
    pub backend: ::std::string::String,
    pub display_name: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "`VaultUnlockResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VaultUnlockResult {
    pub name: ::std::string::String,
    #[serde(default = "defaults::default_bool::<true>")]
    pub unlocked: bool,
}
#[doc = "A field left out keeps its stored value; ``secret`` is partial: omit ``password`` to keep the\nsaved one (an empty ``password`` is rejected, a login needs one), and an empty optional field\n(``otp_secret``, ``address_line2``, ...) removes it. ``kind`` is fixed at creation. The result\ncarries only the id."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct VaultUpdateParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub label: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub origin: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub secret:
        ::std::option::Option<::serde_json::Map<::std::string::String, ::serde_json::Value>>,
}
#[doc = "`VaultUpdateResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VaultUpdateResult {
    pub id: ::std::string::String,
}
#[doc = "One ``verification_events`` row (``agent/verification_evidence.py``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct VerificationEvidenceRow {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub canonical_command: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub command: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub created_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub exit_code: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub id: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub kind: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub output_summary: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub root: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scope: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub status: ::std::option::Option<::std::string::String>,
}
#[doc = "``verification_status()``: ``disabled`` / ``not_applicable`` / ``unverified`` / ``stale`` or the\nlatest event's own status; ``root`` and friends only once a workspace was identified."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VerificationStatusInfo {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub changed_paths: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub evidence: ::std::option::Option<VerificationEvidenceRow>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub root: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    pub status: ::std::string::String,
}
#[doc = "`VerificationStatusParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct VerificationStatusParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cwd: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_key: ::std::option::Option<::std::string::String>,
}
#[doc = "`VerificationStatusResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VerificationStatusResult {
    pub verification: VerificationStatusInfo,
}
#[doc = "`Via`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Via {
    #[serde(rename = "click")]
    Click,
    #[serde(rename = "menu")]
    Menu,
    #[serde(rename = "palette")]
    Palette,
    #[serde(rename = "shortcut")]
    Shortcut,
    #[serde(rename = "state")]
    State,
}
impl ::std::fmt::Display for Via {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Click => f.write_str("click"),
            Self::Menu => f.write_str("menu"),
            Self::Palette => f.write_str("palette"),
            Self::Shortcut => f.write_str("shortcut"),
            Self::State => f.write_str("state"),
        }
    }
}
impl ::std::str::FromStr for Via {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "click" => Ok(Self::Click),
            "menu" => Ok(Self::Menu),
            "palette" => Ok(Self::Palette),
            "shortcut" => Ok(Self::Shortcut),
            "state" => Ok(Self::State),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Via {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Via {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``methods_voice`` voice.record ``on_partial`` — live STT text so far (``stt.streaming``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VoicePartialPayload {
    pub text: ::std::string::String,
}
#[doc = "`VoiceRecordAction`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum VoiceRecordAction {
    #[serde(rename = "start")]
    Start,
    #[serde(rename = "stop")]
    Stop,
}
impl ::std::fmt::Display for VoiceRecordAction {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Start => f.write_str("start"),
            Self::Stop => f.write_str("stop"),
        }
    }
}
impl ::std::str::FromStr for VoiceRecordAction {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "start" => Ok(Self::Start),
            "stop" => Ok(Self::Stop),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for VoiceRecordAction {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for VoiceRecordAction {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`VoiceRecordParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VoiceRecordParams {
    #[serde(default = "defaults::voice_record_params_action")]
    pub action: VoiceRecordAction,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for VoiceRecordParams {
    fn default() -> Self {
        Self {
            action: defaults::voice_record_params_action(),
            profile: Default::default(),
            session_id: Default::default(),
        }
    }
}
#[doc = "`VoiceRecordResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VoiceRecordResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    pub status: VoiceRecordStatus,
}
#[doc = "`VoiceRecordStatus`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum VoiceRecordStatus {
    #[serde(rename = "recording")]
    Recording,
    #[serde(rename = "stopped")]
    Stopped,
    #[serde(rename = "busy")]
    Busy,
}
impl ::std::fmt::Display for VoiceRecordStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Recording => f.write_str("recording"),
            Self::Stopped => f.write_str("stopped"),
            Self::Busy => f.write_str("busy"),
        }
    }
}
impl ::std::str::FromStr for VoiceRecordStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "recording" => Ok(Self::Recording),
            "stopped" => Ok(Self::Stopped),
            "busy" => Ok(Self::Busy),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for VoiceRecordStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for VoiceRecordStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "``methods_voice._vr_on_status``; states come from the recorder (idle / listening / transcribing …)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VoiceStatusPayload {
    pub state: ::std::string::String,
}
#[doc = "`VoiceToggleAction`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum VoiceToggleAction {
    #[serde(rename = "status")]
    Status,
    #[serde(rename = "on")]
    On,
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "tts")]
    Tts,
}
impl ::std::fmt::Display for VoiceToggleAction {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Status => f.write_str("status"),
            Self::On => f.write_str("on"),
            Self::Off => f.write_str("off"),
            Self::Tts => f.write_str("tts"),
        }
    }
}
impl ::std::str::FromStr for VoiceToggleAction {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "status" => Ok(Self::Status),
            "on" => Ok(Self::On),
            "off" => Ok(Self::Off),
            "tts" => Ok(Self::Tts),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for VoiceToggleAction {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for VoiceToggleAction {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`VoiceToggleParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VoiceToggleParams {
    #[serde(default = "defaults::voice_toggle_params_action")]
    pub action: VoiceToggleAction,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
impl ::std::default::Default for VoiceToggleParams {
    fn default() -> Self {
        Self {
            action: defaults::voice_toggle_params_action(),
            profile: Default::default(),
        }
    }
}
#[doc = "``methods_voice.py::_voice_status_payload`` (+ the requirements probe on ``status``, the spoken\nstop hint on ``on``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VoiceToggleResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub audio_available: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub available: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub details: ::std::option::Option<::std::string::String>,
    pub enabled: bool,
    pub record_key: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub stop_hint: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub stt_available: ::std::option::Option<bool>,
    pub tts: bool,
}
#[doc = "``methods_voice._vr_transcript`` / ``_deliver_fd_transcript`` / typed stop phrase in methods_prompt."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct VoiceTranscriptPayload {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub no_speech_limit: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub stop_phrase: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub text: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub typed: ::std::option::Option<bool>,
}
#[doc = "`VoiceTtsParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VoiceTtsParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub text: ::std::string::String,
}
#[doc = "`VoiceTtsResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct VoiceTtsResult {
    pub status: ::std::string::String,
}
#[doc = "`WaitBarrierTarget`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WaitBarrierTarget {
    #[serde(default)]
    pub reason: ::std::string::String,
    pub target: Target,
    #[serde(rename = "type")]
    pub type_: Type,
}
#[doc = "`WaitBarrierUntil`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WaitBarrierUntil {
    #[serde(default)]
    pub reason: ::std::string::String,
    #[serde(rename = "type")]
    pub type_: WaitBarrierUntilType,
    pub until_at: f64,
}
#[doc = "`WaitBarrierUntilType`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum WaitBarrierUntilType {
    #[serde(rename = "until")]
    Until,
}
impl ::std::fmt::Display for WaitBarrierUntilType {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Until => f.write_str("until"),
        }
    }
}
impl ::std::str::FromStr for WaitBarrierUntilType {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "until" => Ok(Self::Until),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for WaitBarrierUntilType {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for WaitBarrierUntilType {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`WakeControlParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct WakeControlParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "``methods_voice`` wake detector ``_on_detect``."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WakeDetectedPayload {
    pub phrase: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    pub start_new_session: bool,
}
#[doc = "``pcm`` (or the ``pcm_b64`` alias): base64 int16 mono little-endian, 16 kHz only."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct WakeFeedParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pcm: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pcm_b64: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub sample_rate: ::std::option::Option<i64>,
}
#[doc = "`WakeFeedResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WakeFeedResult {
    pub fed: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
}
#[doc = "``speech/wake_word/listener.py::_describe_input_device`` — PortAudio diagnostics for the configured mic."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WakeInputDevice {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub default_samplerate: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub hostapi: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub hostapi_index: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub max_input_channels: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub name: ::std::option::Option<::std::string::String>,
    #[serde(default = "defaults::wake_input_device_selector")]
    pub selector: Selector,
}
impl ::std::default::Default for WakeInputDevice {
    fn default() -> Self {
        Self {
            default_samplerate: Default::default(),
            error: Default::default(),
            hostapi: Default::default(),
            hostapi_index: Default::default(),
            max_input_channels: Default::default(),
            name: Default::default(),
            selector: defaults::wake_input_device_selector(),
        }
    }
}
#[doc = "`WakePauseResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WakePauseResult {
    pub paused: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
}
#[doc = "`WakeResumeResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WakeResumeResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    pub resumed: bool,
}
#[doc = "``surface`` names the caller (\"tui\" | \"gui\"); ``persist`` is the explicit gesture that also\nflips ``wake_word.enabled`` on; ``client_capture`` asks for PCM streamed via wake.feed."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct WakeStartParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub client_capture: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub persist: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub session_id: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub surface: ::std::option::Option<::std::string::String>,
}
#[doc = "``started: false`` carries ``reason`` (unavailable / disabled / disabled_for_surface / owned);\n``sample_rate`` / ``frame_length`` describe the PCM frames the armed detector expects."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WakeStartResult {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub capture: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub enabled_persisted: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub frame_length: ::std::option::Option<i64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub hint: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub owner_surface: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub phrase: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub sample_rate: ::std::option::Option<i64>,
    pub started: bool,
}
#[doc = "`WakeStatusParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct WakeStatusParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub client_capture: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub surface: ::std::option::Option<::std::string::String>,
}
#[doc = "``enabled`` is config truth; ``listening`` is this caller's armed detector; ``audio_silent``\nmeans armed but deaf (see ``hint``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WakeStatusResult {
    pub audio_silent: bool,
    pub available: bool,
    pub capture: ::std::string::String,
    pub configured_surface: ::std::string::String,
    pub enabled: bool,
    pub frame_length: i64,
    pub hint: ::std::string::String,
    pub input_device: WakeInputDevice,
    pub listening: bool,
    pub local_input_available: bool,
    pub owned_by_caller: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub owner_surface: ::std::option::Option<::std::string::String>,
    pub phrase: ::std::string::String,
    pub provider: ::std::string::String,
    pub sample_rate: i64,
}
#[doc = "`WakeStopParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct WakeStopParams {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub persist: ::std::option::Option<bool>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub profile: ::std::option::Option<::std::string::String>,
}
#[doc = "`WakeStopResult`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WakeStopResult {
    pub disabled_persisted: bool,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    pub stopped: bool,
}
#[doc = "A ``worker_executions`` row without its adoption digest."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WorkerExecution {
    pub execution_id: ::std::string::String,
    pub generation: i64,
    pub kind: ::std::string::String,
    pub last_sequence: i64,
    pub owner_epoch: i64,
    pub session_id: ::std::string::String,
    pub status: ::std::string::String,
}
#[doc = "`WorkerPersistParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WorkerPersistParams {
    pub birth: f64,
    pub epoch: i64,
    pub execution_id: ::std::string::String,
    pub generation: i64,
    pub operation: ::std::string::String,
    pub payload: ::serde_json::Map<::std::string::String, ::serde_json::Value>,
    pub pid: i64,
    pub profile_id: ::std::string::String,
    pub secret: ::std::string::String,
    pub sequence: i64,
    pub session_id: ::std::string::String,
}
#[doc = "The operation's durable receipt (``message_id`` for an append, delegation results, …)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct WorkerPersistResult(pub ::serde_json::Map<::std::string::String, ::serde_json::Value>);
impl ::std::ops::Deref for WorkerPersistResult {
    type Target = ::serde_json::Map<::std::string::String, ::serde_json::Value>;
    fn deref(&self) -> &::serde_json::Map<::std::string::String, ::serde_json::Value> {
        &self.0
    }
}
impl ::std::convert::From<WorkerPersistResult>
    for ::serde_json::Map<::std::string::String, ::serde_json::Value>
{
    fn from(value: WorkerPersistResult) -> Self {
        value.0
    }
}
impl ::std::convert::From<::serde_json::Map<::std::string::String, ::serde_json::Value>>
    for WorkerPersistResult
{
    fn from(value: ::serde_json::Map<::std::string::String, ::serde_json::Value>) -> Self {
        Self(value)
    }
}
#[doc = "`WorkerRegisterParams`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WorkerRegisterParams {
    pub birth: f64,
    pub execution_id: ::std::string::String,
    pub generation: i64,
    pub kind: ::std::string::String,
    pub pid: i64,
    pub profile_id: ::std::string::String,
    pub secret: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = "The producer claim every worker verb proves (``gateway/session_worker.py::_SCOPE``)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct WorkerScopeParams {
    pub birth: f64,
    pub execution_id: ::std::string::String,
    pub generation: i64,
    pub pid: i64,
    pub profile_id: ::std::string::String,
    pub secret: ::std::string::String,
    pub session_id: ::std::string::String,
}
#[doc = " Generation of default values for serde."]
pub mod defaults {
    pub(super) fn default_bool<const V: bool>() -> bool {
        V
    }
    pub(super) fn default_i64<T, const V: i64>() -> T
    where
        T: ::std::convert::TryFrom<i64>,
        <T as ::std::convert::TryFrom<i64>>::Error: ::std::fmt::Debug,
    {
        T::try_from(V).unwrap()
    }
    pub(super) fn default_u64<T, const V: u64>() -> T
    where
        T: ::std::convert::TryFrom<u64>,
        <T as ::std::convert::TryFrom<u64>>::Error: ::std::fmt::Debug,
    {
        T::try_from(V).unwrap()
    }
    pub(super) fn default_nzu64<T, const V: u64>() -> T
    where
        T: ::std::convert::TryFrom<::std::num::NonZeroU64>,
        <T as ::std::convert::TryFrom<::std::num::NonZeroU64>>::Error: ::std::fmt::Debug,
    {
        T::try_from(::std::num::NonZeroU64::try_from(V).unwrap()).unwrap()
    }
    pub(super) fn billing_auto_reload_params_threshold() -> super::Threshold {
        super::Threshold::Null
    }
    pub(super) fn billing_auto_reload_params_top_up_amount() -> super::TopUpAmount {
        super::TopUpAmount::Null
    }
    pub(super) fn billing_charge_params_amount_usd() -> super::AmountUsd {
        super::AmountUsd::Null
    }
    pub(super) fn billing_charge_result_retry_after() -> super::RetryAfter {
        super::RetryAfter::Null
    }
    pub(super) fn billing_charge_status_result_amount_usd() -> super::AmountUsd {
        super::AmountUsd::Null
    }
    pub(super) fn billing_charge_status_result_retry_after() -> super::RetryAfter {
        super::RetryAfter::Null
    }
    pub(super) fn billing_mutation_result_retry_after() -> super::RetryAfter {
        super::RetryAfter::Null
    }
    pub(super) fn billing_pending_change_result_retry_after() -> super::RetryAfter {
        super::RetryAfter::Null
    }
    pub(super) fn billing_step_up_result_retry_after() -> super::RetryAfter {
        super::RetryAfter::Null
    }
    pub(super) fn browser_manage_params_action() -> super::BrowserAction {
        super::BrowserAction::Status
    }
    pub(super) fn canonical_config_get_result_value() -> super::Value {
        super::Value::Null
    }
    pub(super) fn canonical_config_set_params_value() -> ::serde_json::Value {
        ::serde_json::from_str::<::serde_json::Value>("null").unwrap()
    }
    pub(super) fn canonical_create_params_max_turns() -> super::MaxTurns {
        super::MaxTurns::Null
    }
    pub(super) fn canonical_create_params_source() -> super::Source {
        super::Source::Cli
    }
    pub(super) fn canonical_groups_peer_invite_params_ttl_seconds() -> f64 {
        3600_f64
    }
    pub(super) fn canonical_list_params_scope() -> super::Scope {
        super::Scope::Live
    }
    pub(super) fn clarify_lock_params_answer() -> ::serde_json::Value {
        ::serde_json::from_str::<::serde_json::Value>("\"\"").unwrap()
    }
    pub(super) fn client_capabilities_params_device() -> super::Device {
        super::Device::Null
    }
    pub(super) fn config_get_result_value() -> super::Value {
        super::Value::Null
    }
    pub(super) fn config_set_params_value() -> ::serde_json::Value {
        ::serde_json::from_str::<::serde_json::Value>("\"\"").unwrap()
    }
    pub(super) fn config_set_result_value() -> super::Value {
        super::Value::Null
    }
    pub(super) fn cron_job_row_repeat() -> super::Repeat {
        super::Repeat::Null
    }
    pub(super) fn cron_job_row_schedule() -> ::std::string::String {
        "?".to_string()
    }
    pub(super) fn cron_manage_params_action() -> super::CronAction {
        super::CronAction::List
    }
    pub(super) fn cron_manage_params_continuity() -> super::Continuity {
        super::Continuity::Null
    }
    pub(super) fn cron_manage_params_include_disabled() -> super::IncludeDisabled {
        super::IncludeDisabled::Null
    }
    pub(super) fn cron_manage_params_repeat() -> super::Repeat {
        super::Repeat::Null
    }
    pub(super) fn cron_manage_result_repeat() -> super::Repeat {
        super::Repeat::Null
    }
    pub(super) fn discovered_repo_last_active() -> f64 {
        0.0_f64
    }
    pub(super) fn display_observe_result_placement() -> ::std::string::String {
        "gateway".to_string()
    }
    pub(super) fn display_status_placement() -> ::std::string::String {
        "gateway".to_string()
    }
    pub(super) fn display_status_payload_placement() -> ::std::string::String {
        "gateway".to_string()
    }
    pub(super) fn display_stop_result_placement() -> ::std::string::String {
        "gateway".to_string()
    }
    pub(super) fn display_switch_sandbox_image_result_placement() -> ::std::string::String {
        "gateway".to_string()
    }
    pub(super) fn free_tier_claim_nudge_params_kind() -> super::Kind {
        super::Kind::Trial
    }
    pub(super) fn i18n_catalog_params_surface() -> super::LocaleSurface {
        super::LocaleSurface::Core
    }
    pub(super) fn image_render_params_terminal() -> super::Terminal {
        super::Terminal::Unicode
    }
    pub(super) fn mcp_server_entry_transport() -> ::std::string::String {
        "stdio".to_string()
    }
    pub(super) fn nous_usage_bar_spent_usd() -> f64 {
        0.0_f64
    }
    pub(super) fn nous_usage_dollars_status() -> ::std::string::String {
        "free".to_string()
    }
    pub(super) fn onboarding_run_state_result_step() -> super::Step {
        super::Step::Preferences
    }
    pub(super) fn onboarding_start_params_facts_source() -> super::OnboardingFactsSource {
        super::OnboardingFactsSource::Local
    }
    pub(super) fn pet_cells_params_terminal() -> super::Terminal {
        super::Terminal::Unicode
    }
    pub(super) fn pet_cells_result_frames() -> super::Frames {
        super::Frames::Variant2
    }
    pub(super) fn pet_scale_params_scale() -> ::serde_json::Value {
        ::serde_json::from_str::<::serde_json::Value>("null").unwrap()
    }
    pub(super) fn plan_usage_gauge_scope() -> ::std::string::String {
        "all".to_string()
    }
    pub(super) fn plugin_catalog_lookup_entry_tier() -> ::std::string::String {
        "community".to_string()
    }
    pub(super) fn plugins_manage_params_action() -> super::PluginsAction {
        super::PluginsAction::List
    }
    pub(super) fn process_entry_status() -> ::std::string::String {
        "running".to_string()
    }
    pub(super) fn profile_canonical_session_last_active() -> super::LastActive {
        super::LastActive::Number(0_f64)
    }
    pub(super) fn profile_canonical_session_started_at() -> super::StartedAt {
        super::StartedAt::Number(0_f64)
    }
    pub(super) fn profile_mirrored_auth() -> super::Auth {
        super::Auth::Boolean(false)
    }
    pub(super) fn profile_session_preview_last_active() -> super::LastActive {
        super::LastActive::Number(0_f64)
    }
    pub(super) fn profile_session_preview_started_at() -> super::StartedAt {
        super::StartedAt::Number(0_f64)
    }
    pub(super) fn profile_worker_session_last_active() -> super::LastActive {
        super::LastActive::Number(0_f64)
    }
    pub(super) fn profiles_configure_params_confirm_expensive_model() -> super::ConfirmExpensiveModel
    {
        super::ConfirmExpensiveModel::Null
    }
    pub(super) fn profiles_create_params_clone_all() -> super::CloneAll {
        super::CloneAll::Null
    }
    pub(super) fn profiles_create_params_clone_channels() -> super::CloneChannels {
        super::CloneChannels::Null
    }
    pub(super) fn profiles_create_params_clone_config() -> super::CloneConfig {
        super::CloneConfig::Null
    }
    pub(super) fn profiles_create_params_mirror_credentials() -> super::MirrorCredentials {
        super::MirrorCredentials::Null
    }
    pub(super) fn profiles_create_params_no_alias() -> super::NoAlias {
        super::NoAlias::Null
    }
    pub(super) fn profiles_create_params_no_skills() -> super::NoSkills {
        super::NoSkills::Null
    }
    pub(super) fn profiles_create_params_report() -> super::Report {
        super::Report::Null
    }
    pub(super) fn profiles_create_params_share_auth() -> super::ShareAuth {
        super::ShareAuth::Null
    }
    pub(super) fn profiles_create_params_sync_imports() -> super::SyncImports {
        super::SyncImports::Null
    }
    pub(super) fn profiles_list_params_include_sessions() -> super::IncludeSessions {
        super::IncludeSessions::Null
    }
    pub(super) fn profiles_set_asset_params_clear() -> super::Clear {
        super::Clear::Null
    }
    pub(super) fn project_tree_node_last_active() -> f64 {
        0.0_f64
    }
    pub(super) fn project_tree_node_total_cost_usd() -> f64 {
        0.0_f64
    }
    pub(super) fn prompt_submit_params_text() -> ::serde_json::Value {
        ::serde_json::from_str::<::serde_json::Value>("\"\"").unwrap()
    }
    pub(super) fn room_context_routing() -> super::Routing {
        super::Routing::Everyone
    }
    pub(super) fn session_cwd_set_result_approval_mode() -> ::std::string::String {
        "manual".to_string()
    }
    pub(super) fn session_cwd_set_result_desktop_contract() -> super::DesktopContract {
        super::DesktopContract::Null
    }
    pub(super) fn session_export_params_format() -> ::std::string::String {
        "json".to_string()
    }
    pub(super) fn session_list_row_started_at() -> f64 {
        0_f64
    }
    pub(super) fn session_live_info_approval_mode() -> ::std::string::String {
        "manual".to_string()
    }
    pub(super) fn session_live_info_desktop_contract() -> super::DesktopContract {
        super::DesktopContract::Null
    }
    pub(super) fn setup_beat_result_answer() -> super::Answer {
        super::Answer::Null
    }
    pub(super) fn shared_metrics_desktop_connection_inventory_launch_mode() -> super::LaunchMode {
        super::LaunchMode::Unknown
    }
    pub(super) fn shared_metrics_desktop_connection_inventory_primary_kind() -> super::PrimaryKind {
        super::PrimaryKind::Unknown
    }
    pub(super) fn shared_metrics_desktop_long_frames_params_visible_ms() -> f64 {
        0_f64
    }
    pub(super) fn shared_metrics_desktop_mode_day_active_ms() -> f64 {
        0_f64
    }
    pub(super) fn skill_catalog_entry_origin() -> ::std::string::String {
        "local".to_string()
    }
    pub(super) fn skills_manage_params_action() -> super::SkillsAction {
        super::SkillsAction::List
    }
    pub(super) fn stored_transcript_params_order() -> super::Order {
        super::Order::Oldest
    }
    pub(super) fn subscription_preview_result_retry_after() -> super::RetryAfter {
        super::RetryAfter::Null
    }
    pub(super) fn subscription_upgrade_result_retry_after() -> super::RetryAfter {
        super::RetryAfter::Null
    }
    pub(super) fn system_battery_result_category() -> super::BatteryCategory {
        super::BatteryCategory::Dim
    }
    pub(super) fn tool_complete_payload_result() -> ::serde_json::Value {
        ::serde_json::from_str::<::serde_json::Value>("null").unwrap()
    }
    pub(super) fn ui_meta_conflict_expected() -> ::serde_json::Value {
        ::serde_json::from_str::<::serde_json::Value>("null").unwrap()
    }
    pub(super) fn usage_limit_suggestion_provider() -> ::std::string::String {
        "nous".to_string()
    }
    pub(super) fn user_device_descriptor_app_version() -> super::AppVersion {
        super::AppVersion("".to_string())
    }
    pub(super) fn voice_record_params_action() -> super::VoiceRecordAction {
        super::VoiceRecordAction::Start
    }
    pub(super) fn voice_toggle_params_action() -> super::VoiceToggleAction {
        super::VoiceToggleAction::Status
    }
    pub(super) fn wake_input_device_selector() -> super::Selector {
        super::Selector::Null
    }
}
#[doc = " Error types."]
pub mod error {
    #[doc = r" Error from a `TryFrom` or `FromStr` implementation."]
    pub struct ConversionError(::std::borrow::Cow<'static, str>);
    impl ::std::error::Error for ConversionError {}
    impl ::std::fmt::Display for ConversionError {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> Result<(), ::std::fmt::Error> {
            ::std::fmt::Display::fmt(&self.0, f)
        }
    }
    impl ::std::fmt::Debug for ConversionError {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> Result<(), ::std::fmt::Error> {
            ::std::fmt::Debug::fmt(&self.0, f)
        }
    }
    impl From<&'static str> for ConversionError {
        fn from(value: &'static str) -> Self {
            Self(value.into())
        }
    }
    impl From<String> for ConversionError {
        fn from(value: String) -> Self {
            Self(value.into())
        }
    }
}
