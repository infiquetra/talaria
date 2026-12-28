//! Executes settings effects on profile-scoped, single-request HTTP connections.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use hermes_client::Client;
use hermes_client::capabilities_api;
use hermes_client::config_api::{self, ConfigSchema, ListedValue};
use hermes_client::rest::{RestClient, RestError, RestOptions, TicketMinter};
use hermes_client::rpc::{CallError, CallOptions};
use serde_json::{Map, Value, json};
use talaria_core::settings::{
    ConfigSchemaView, FailReason, FieldKind, FieldView, RuntimeChoice, RuntimeList, SettingsEffect,
    SettingsIndex, SettingsInput, SettingsSnapshot, WriteResult,
};

pub type MinterFactory = Arc<dyn Fn(&str) -> Arc<dyn TicketMinter> + Send + Sync>;

pub struct SettingsService {
    api_origin: Option<String>,
    served_profiles: Vec<String>,
    make_minter: MinterFactory,
    client: Mutex<Option<Arc<RestClient>>>,
    profile_clients: Mutex<HashMap<String, Arc<RestClient>>>,
}

impl fmt::Debug for SettingsService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SettingsService")
            .field("connected", &self.api_origin.is_some())
            .field("served_count", &self.served_profiles.len())
            .finish_non_exhaustive()
    }
}

impl SettingsService {
    pub fn new(
        api_origin: Option<String>,
        served_profiles: Vec<String>,
        make_minter: MinterFactory,
    ) -> Self {
        Self {
            api_origin,
            served_profiles,
            make_minter,
            client: Mutex::new(None),
            profile_clients: Mutex::default(),
        }
    }

    pub async fn execute(&self, effect: SettingsEffect) -> Vec<SettingsInput> {
        let input = match effect {
            SettingsEffect::Load { profile } => match self.load(&profile).await {
                Ok(snapshot) => SettingsInput::Loaded(snapshot),
                Err(reason) => SettingsInput::LoadFailed(reason),
            },
            SettingsEffect::LoadChoices { key, list, profile } => match self.choices(list).await {
                Ok(items) => SettingsInput::ChoicesLoaded {
                    key,
                    profile,
                    items,
                },
                Err(reason) => SettingsInput::ChoicesFailed {
                    key,
                    profile,
                    reason: reason.text(),
                },
            },
            SettingsEffect::FetchFresh => match self.active() {
                Ok(rest) => match config_api::config_read(&rest, true).await {
                    Ok(value) => SettingsInput::Fresh(value),
                    Err(error) => SettingsInput::FreshFailed(read_failure(error)),
                },
                Err(reason) => SettingsInput::FreshFailed(reason),
            },
            SettingsEffect::Write { patch } => match self.active() {
                Ok(rest) => {
                    SettingsInput::Written(match config_api::config_write(&rest, &patch).await {
                        Ok(()) => WriteResult::Ok,
                        Err(error) => write_failure(error),
                    })
                }
                Err(reason) => SettingsInput::Written(WriteResult::NotSent(reason)),
            },
            SettingsEffect::ReadBack => match self.active() {
                Ok(rest) => match tokio::try_join!(
                    config_api::config_read(&rest, true),
                    config_api::config_read(&rest, false),
                ) {
                    Ok((effective, raw)) => SettingsInput::ReadBack { effective, raw },
                    Err(error) => SettingsInput::ReadBackFailed(read_failure(error)),
                },
                Err(reason) => SettingsInput::ReadBackFailed(reason),
            },
            _ => return Vec::new(),
        };
        vec![input]
    }

    /// A list read over REST with the open profile's own ticket, so it names no profile. Skins
    /// and personalities have no REST route; `slash_choices` reads them.
    async fn choices(&self, list: RuntimeList) -> Result<Vec<RuntimeChoice>, FailReason> {
        if list == RuntimeList::Profiles {
            return Ok(self
                .served_profiles
                .iter()
                .map(|name| RuntimeChoice {
                    value: name.clone(),
                    description: String::new(),
                })
                .collect());
        }
        let rest = self.active()?;
        let rows = match list {
            RuntimeList::TerminalBackends => config_api::terminal_backends(&rest).await,
            RuntimeList::DashboardThemes => config_api::dashboard_themes(&rest).await,
            RuntimeList::ContextEngines => config_api::context_engines(&rest).await,
            // A toolset's label is a display name; a skill has only its description.
            RuntimeList::Toolsets => capabilities_api::own_toolsets_list(&rest)
                .await
                .map(|rows| {
                    rows.into_iter()
                        .map(|row| ListedValue {
                            name: row.name,
                            label: Some(row.label),
                            description: Some(row.description),
                            status: None,
                            detail: None,
                        })
                        .collect()
                }),
            RuntimeList::Skills => capabilities_api::own_skills_list(&rest).await.map(|rows| {
                rows.into_iter()
                    .map(|row| ListedValue {
                        name: row.name,
                        label: None,
                        description: Some(row.description),
                        status: None,
                        detail: None,
                    })
                    .collect()
            }),
            RuntimeList::Skins | RuntimeList::Personalities | RuntimeList::Profiles => {
                return Err(FailReason::NotConnected);
            }
        }
        .map_err(read_failure)?;
        // A theme's label is its display name; a backend's label only repeats its name.
        let labelled = matches!(list, RuntimeList::DashboardThemes | RuntimeList::Toolsets);
        Ok(rows
            .into_iter()
            .map(|row| listed_choice(row, labelled))
            .collect())
    }

    /// The effective configuration of `profile`, read with that profile's own ticket. It never
    /// replaces the connection the settings screens use, so a background check cannot disturb them.
    pub async fn effective_config(&self, profile: &str) -> Result<Value, FailReason> {
        let rest = self.profile_client(profile)?;
        config_api::config_read(&rest, true)
            .await
            .map_err(read_failure)
    }

    /// Every setting that `/config` shows for `profile`, for the search in the slash list. One
    /// read of the schema; the values stay with Hermes.
    pub async fn settings_index(&self, profile: &str) -> Result<SettingsIndex, FailReason> {
        let rest = self.profile_client(profile)?;
        config_api::config_schema(&rest)
            .await
            .map(|schema| SettingsIndex::new(schema_view(schema)))
            .map_err(read_failure)
    }

    /// Send only a reviewed allowed list, using the same profile client as the reads.
    pub async fn write_profile_config(
        &self,
        profile: &str,
        patch: &Value,
    ) -> Result<(), FailReason> {
        let rest = self.profile_client(profile)?;
        if !patch.as_object().is_some_and(|map| map.len() == 1)
            || !patch
                .get("command_allowlist")
                .and_then(Value::as_array)
                .is_some_and(|rules| rules.iter().all(Value::is_string))
        {
            return Err(FailReason::BadData);
        }
        config_api::config_write(&rest, patch)
            .await
            .map_err(read_failure)
    }

    // Each request still mints a fresh ticket. Loading another profile in /config cannot
    // replace this client or change which ticket a pending review will use.
    fn profile_client(&self, profile: &str) -> Result<Arc<RestClient>, FailReason> {
        let origin = self.api_origin.as_deref().ok_or(FailReason::NotConnected)?;
        if !self.served_profiles.iter().any(|name| name == profile) {
            return Err(FailReason::ProfileNotServed);
        }
        let mut clients = self
            .profile_clients
            .lock()
            .map_err(|_| FailReason::NotConnected)?;
        if let Some(rest) = clients.get(profile) {
            return Ok(rest.clone());
        }
        let rest = RestClient::new(origin, (self.make_minter)(profile), RestOptions::default())
            .map_err(read_failure)?
            .without_put_retry();
        let rest = Arc::new(rest);
        clients.insert(profile.to_owned(), rest.clone());
        Ok(rest)
    }

    fn active(&self) -> Result<Arc<RestClient>, FailReason> {
        self.client
            .lock()
            .ok()
            .and_then(|client| client.clone())
            .ok_or(FailReason::NotConnected)
    }

    async fn load(&self, profile: &str) -> Result<SettingsSnapshot, FailReason> {
        {
            let mut client = self.client.lock().map_err(|_| FailReason::NotConnected)?;
            *client = None;
        }
        let origin = self.api_origin.as_deref().ok_or(FailReason::NotConnected)?;
        if !self.served_profiles.iter().any(|name| name == profile) {
            return Err(FailReason::ProfileNotServed);
        }
        let rest = Arc::new(
            RestClient::new(origin, (self.make_minter)(profile), RestOptions::default())
                .map_err(read_failure)?,
        );
        let (schema, defaults, effective, raw) = tokio::try_join!(
            config_api::config_schema(&rest),
            config_api::config_defaults(&rest),
            config_api::config_read(&rest, true),
            config_api::config_read(&rest, false),
        )
        .map_err(read_failure)?;
        *self.client.lock().map_err(|_| FailReason::NotConnected)? = Some(rest);
        Ok(SettingsSnapshot {
            profile: profile.to_owned(),
            schema: schema_view(schema),
            effective,
            raw,
            defaults,
        })
    }
}

/// One fetched value with the words the gateway gives it: `label: description` when `labelled`,
/// and a terminal backend's setup status.
fn listed_choice(row: ListedValue, labelled: bool) -> RuntimeChoice {
    let text = |value: Option<String>| value.map(|v| v.trim().to_owned()).unwrap_or_default();
    let (label, description, detail) = (text(row.label), text(row.description), text(row.detail));
    let label = if labelled { label } else { String::new() };
    let mut words = match (
        label.is_empty() || label == row.name,
        description.is_empty(),
    ) {
        (false, false) => format!("{label}: {description}"),
        (false, true) => label,
        (true, _) => description,
    };
    let status = match row.status.as_deref() {
        Some("needs_setup") => Some("Needs setup"),
        Some("unavailable") => Some("Unavailable"),
        _ => None,
    };
    if let Some(status) = status {
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str(status);
        // Hermes ends most probe details with a full stop already.
        let detail = detail.trim_end_matches('.');
        words.push_str(&if detail.is_empty() {
            ".".to_owned()
        } else {
            format!(": {detail}.")
        });
    }
    RuntimeChoice {
        value: row.name,
        description: words,
    }
}

/// Skins or personalities, read through slash completion on the session socket. The call names
/// the open session when there is one and never a profile: the socket's own profile is the one
/// `/config` edits, and naming another is refused. Hermes lists `none` first for personalities;
/// Talaria already shows that as its "No personality" row.
pub async fn slash_choices(
    client: &Client,
    session: Option<&str>,
    list: RuntimeList,
) -> Result<Vec<RuntimeChoice>, String> {
    let text = match list {
        RuntimeList::Skins => "/skin ",
        RuntimeList::Personalities => "/personality ",
        _ => return Err("this list is not read through slash completion".into()),
    };
    let mut params = Map::new();
    params.insert("text".to_owned(), json!(text));
    if let Some(session) = session {
        params.insert("session_id".to_owned(), json!(session));
    }
    let reply = client
        .call_raw(
            "complete.slash",
            Value::Object(params),
            CallOptions { timeout: None },
        )
        .await
        .map_err(|error| match error {
            CallError::NotConnected | CallError::Encode | CallError::InvalidTimeout => {
                FailReason::NotConnected.text()
            }
            CallError::Rpc(_) => "Hermes refused the request".to_owned(),
            CallError::BadResult { .. } => FailReason::BadData.text(),
            CallError::TimedOut { after, .. } => FailReason::Timeout {
                secs: after.as_secs(),
            }
            .text(),
            CallError::Unknown { .. } => FailReason::Dropped.text(),
        })?;
    Ok(reply
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let value = item.get("text").and_then(Value::as_str)?.trim();
            (!value.is_empty() && !(list == RuntimeList::Personalities && value == "none")).then(
                || RuntimeChoice {
                    value: value.to_owned(),
                    description: item
                        .get("meta")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_owned(),
                },
            )
        })
        .collect())
}

/// Resolve the current control endpoint without starting or changing the gateway.
pub(crate) async fn discover_service(home: std::path::PathBuf) -> Option<Arc<SettingsService>> {
    use hermes_client::{DiscoverOptions, EnsurePolicy, discover_with};
    let endpoint = Arc::new(
        discover_with(
            &home,
            &DiscoverOptions {
                ensure: EnsurePolicy::Never,
                ..DiscoverOptions::default()
            },
        )
        .await
        .ok()?,
    );
    Some(service_for(home, endpoint))
}

/// The settings service for an endpoint that is already known.
pub(crate) fn service_for(
    home: std::path::PathBuf,
    endpoint: Arc<hermes_client::Endpoint>,
) -> Arc<SettingsService> {
    use hermes_client::rest::NativeHttpMinter;
    let origin = endpoint.api_origin().to_owned();
    let profiles = endpoint
        .profiles()
        .iter()
        .map(|profile| profile.name.clone())
        .collect();
    let factory = Arc::new(move |profile: &str| -> Arc<dyn TicketMinter> {
        let profile = endpoint
            .resolve_profile(profile)
            .expect("served profile was checked before minting");
        Arc::new(NativeHttpMinter::new(
            home.clone(),
            endpoint.clone(),
            profile,
        ))
    });
    Arc::new(SettingsService::new(Some(origin), profiles, factory))
}

/// The harmful Hermes settings on `profile`, or why they could not be read.
pub(crate) async fn config_facts(
    service: &SettingsService,
    profile: &str,
) -> talaria_core::config_check::ConfigFacts {
    use talaria_core::config_check::{ConfigFacts, findings};
    match service.effective_config(profile).await {
        Ok(effective) => ConfigFacts::Read(findings(&effective)),
        Err(reason) => ConfigFacts::Unknown {
            reason: reason.text(),
        },
    }
}

/// Preserve the transport schema's field order without a dependency from the core to HTTP.
fn schema_view(schema: ConfigSchema) -> ConfigSchemaView {
    use hermes_client::config_api::FieldKind as TransportKind;
    ConfigSchemaView {
        category_order: schema.category_order,
        fields: schema
            .fields
            .into_iter()
            .map(|field| FieldView {
                key: field.key,
                kind: match field.kind {
                    TransportKind::Boolean => FieldKind::Boolean,
                    TransportKind::Number => FieldKind::Number,
                    TransportKind::String => FieldKind::String,
                    TransportKind::Text => FieldKind::Text,
                    TransportKind::List => FieldKind::List,
                    TransportKind::Select => FieldKind::Select,
                    TransportKind::Object => FieldKind::Object,
                    TransportKind::Other(value) => FieldKind::Other(value),
                },
                description: field.description,
                category: field.category,
                options: field.options,
                searchable: field.searchable,
                clearable: field.clearable,
            })
            .collect(),
    }
}

fn read_failure(error: RestError) -> FailReason {
    match error {
        RestError::Unauthorized => FailReason::Unauthorized,
        RestError::Timeout { .. } => FailReason::Timeout { secs: 15 },
        RestError::Dropped { .. } => FailReason::Dropped,
        RestError::NotFound { route } => FailReason::NotFound { route },
        RestError::Forbidden { .. } => FailReason::Http { status: 403 },
        RestError::Refused { status, .. } | RestError::Server { status } => {
            FailReason::Http { status }
        }
        RestError::BodyTooLarge | RestError::BadBody(_) => FailReason::BadData,
        RestError::Ticket(error) => FailReason::Ticket(error.to_string()),
        RestError::NotLoopback | RestError::TlsNotSupported => FailReason::NotLoopback,
        RestError::Connect(_) => FailReason::NotConnected,
    }
}

fn write_failure(error: RestError) -> WriteResult {
    if error.outcome_unknown() {
        return WriteResult::Unknown;
    }
    match error {
        RestError::Unauthorized => WriteResult::Unauthorized,
        RestError::Forbidden { .. } => WriteResult::Forbidden,
        RestError::NotFound { route } => WriteResult::NotFound { route },
        RestError::Refused { status, detail } => WriteResult::Refused { status, detail },
        RestError::Server { status } => WriteResult::Server { status },
        RestError::BodyTooLarge | RestError::BadBody(_) => WriteResult::Unknown,
        other => WriteResult::NotSent(read_failure(other)),
    }
}

/// Secret command arguments never enter either persistent or in-memory prompt history.
pub fn append_history(
    history: &mut crate::comforts::prompt_history::PromptHistory,
    text: &str,
) -> Option<String> {
    let configure_secret = text
        .trim_start()
        .strip_prefix("/configure")
        .is_some_and(|request| {
            request.starts_with(char::is_whitespace)
                && !hermes_client::scan_for_secrets(request).is_empty()
        });
    if talaria_core::settings::is_secret_config_line(text) || configure_secret {
        None
    } else {
        history.append(text)
    }
}
