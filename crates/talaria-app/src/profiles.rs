//! Runs profile effects against Hermes and keeps only the fields the screen needs.

use std::path::{Path, PathBuf};
use std::time::Duration;

use hermes_client::control_verbs::{
    ControlVerbError, RESCAN_TIMEOUT, scrub_reason, served_and_parked,
};
use hermes_client::profiles_api::{self, RegistryError};
use hermes_client::rest::{RestClient, RestError};
use hermes_client::{CallError, CallOptions, Client};
use hermes_contract::{method::Method, native::NativeMethod, schemas};
use serde_json::{Value, json};
use talaria_core::profiles::names::is_profile_slug;
use talaria_core::profiles::{
    Applied, CallFailure, CreatedProfile, DeleteOutcome, Description, DiscoveryFailure,
    GatewayView, HostTopology, ProfilesEffect, ProfilesInput, RegistryFailure, RescanFailure,
    RescanSummary, RosterEntry, Section,
};

use crate::local_hermes::LocalHermes;

pub const LIST_TIMEOUT: Duration = Duration::from_secs(10);
pub const DESCRIBE_TIMEOUT: Duration = Duration::from_secs(15);
pub const CREATE_TIMEOUT: Duration = Duration::from_secs(60);
pub const CONFIGURE_TIMEOUT: Duration = Duration::from_secs(15);

// Generated parameter types emit default keys beyond the permitted request keys.
// Roster and create replies are projected directly so private metadata is not retained.
macro_rules! profile_method {
    ($marker:ident, $name:literal, $result:ty) => {
        struct $marker;
        impl Method for $marker {
            const NAME: &'static str = $name;
            type Params = Value;
            type Result = $result;
        }
        impl NativeMethod for $marker {}
    };
}
profile_method!(ListProfiles, "profiles.list", Value);
profile_method!(
    DescribeProfile,
    "profiles.describe",
    schemas::ProfilesDescribeResult
);
profile_method!(CreateProfile, "profiles.create", Value);
profile_method!(
    ConfigureProfile,
    "profiles.configure",
    schemas::ProfilesConfigureResult
);

/// Runs independent effects using the existing foreground connection.
#[derive(Clone)]
pub struct ProfilesService {
    client: Client,
    home: PathBuf,
    local: LocalHermes,
    profile: String,
}

impl std::fmt::Debug for ProfilesService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProfilesService").finish_non_exhaustive()
    }
}

impl ProfilesService {
    #[must_use]
    pub fn new(client: Client, home: PathBuf, profile: String) -> Self {
        Self::through(client, LocalHermes::of_this_computer(home), profile)
    }

    /// For a page of the interface: what goes past the connection goes through `local`.
    #[must_use]
    pub(crate) fn through(client: Client, local: LocalHermes, profile: String) -> Self {
        Self {
            client,
            home: local.home().to_owned(),
            local,
            profile,
        }
    }

    async fn list(&self) -> Result<Vec<RosterEntry>, String> {
        self.client
            .call_with::<ListProfiles>(json!({"include_sessions": false}), options(LIST_TIMEOUT))
            .await
            .map_err(|error| list_failure(&error, &self.home))
            .and_then(|reply| parse_roster(&reply))
    }

    /// A missing or unsupported roster leaves the status line on its canonical fallback.
    pub(crate) async fn connected_display_name(&self) -> Option<String> {
        connected_label(&self.list().await.ok()?, &self.profile)
    }

    /// Run one effect. The loop owns timers, notices, drawing and editor hand-off.
    pub async fn execute(&self, effect: ProfilesEffect) -> Option<ProfilesInput> {
        Some(match effect {
            ProfilesEffect::Discover { generation } => {
                ProfilesInput::Discovered(generation, discover(&self.local).await)
            }
            ProfilesEffect::List { generation } => {
                ProfilesInput::Listed(generation, self.list().await)
            }
            ProfilesEffect::Topology { generation } => {
                ProfilesInput::Topology(generation, topology(&self.local, &self.profile).await)
            }
            ProfilesEffect::Describe { generation, name } => {
                let result = self
                    .client
                    .call_with::<DescribeProfile>(json!({"name": name}), options(DESCRIBE_TIMEOUT))
                    .await
                    .map(description_from_contract)
                    .map_err(|error| call_failure(error, &self.home));
                ProfilesInput::Described(generation, name, result)
            }
            ProfilesEffect::Create(request) => {
                let mut params =
                    json!({"name": request.name, "mirror_credentials": request.mirror_credentials});
                if let Some(description) = request.description {
                    params["description"] = description.into();
                }
                if let Some(source) = request.clone_from {
                    params["clone_from"] = source.into();
                }
                let result = self
                    .client
                    .call_with::<CreateProfile>(params, options(CREATE_TIMEOUT))
                    .await
                    .map_err(|error| call_failure(error, &self.home))
                    .and_then(|reply| {
                        if reply["ok"].as_bool() != Some(true) {
                            return Err(CallFailure::Unreadable);
                        }
                        let name = reply["name"]
                            .as_str()
                            .ok_or(CallFailure::Unreadable)?
                            .to_owned();
                        let copied =
                            reply["mirrored"]["env"] == true || reply["mirrored"]["auth"] == true;
                        Ok(CreatedProfile {
                            name,
                            keys_copied: copied,
                        })
                    });
                ProfilesInput::CreateAnswered(result)
            }
            ProfilesEffect::Delete { name } => {
                let result = delete(&self.local, &name).await;
                ProfilesInput::DeleteAnswered(name, result)
            }
            ProfilesEffect::Rename { name, new_name } => {
                let result = rename(&self.local, &name, &new_name).await;
                ProfilesInput::RenameAnswered(name, result)
            }
            ProfilesEffect::Configure {
                name,
                section,
                value,
            } => {
                let mut params = json!({"name": name});
                let key = match section {
                    Section::Description => "description",
                    Section::Soul => "soul",
                };
                params[key] = value.into();
                let result = self
                    .client
                    .call_with::<ConfigureProfile>(params, options(CONFIGURE_TIMEOUT))
                    .await
                    .map(|reply| Applied {
                        ok: reply.ok,
                        applied: match section {
                            Section::Description => reply.applied.description.unwrap_or(false),
                            Section::Soul => reply.applied.soul.unwrap_or(false),
                        },
                    })
                    .map_err(|error| call_failure(error, &self.home));
                ProfilesInput::ConfigureAnswered(name, section, result)
            }
            ProfilesEffect::Rescan => {
                let result = self
                    .local
                    .rescan(RESCAN_TIMEOUT)
                    .await
                    .map(|reply| {
                        if !reply.multiplex {
                            RescanSummary::SingleProfile
                        } else if reply.pending {
                            RescanSummary::Pending
                        } else {
                            RescanSummary::Finished {
                                added: reply.added.len(),
                                parked: reply.parked.len(),
                                removed: reply.removed.len(),
                            }
                        }
                    })
                    .map_err(rescan_failure);
                ProfilesInput::RescanAnswered(result)
            }
            ProfilesEffect::OpenEditor(_)
            | ProfilesEffect::SetDefaultProfile { .. }
            | ProfilesEffect::OpenModelRoles { .. }
            | ProfilesEffect::StartSession { .. }
            | ProfilesEffect::ScheduleTick { .. }
            | ProfilesEffect::CancelTicks
            | ProfilesEffect::Notice(_)
            | ProfilesEffect::Redraw
            | ProfilesEffect::Close => return None,
        })
    }
}

/// Which profiles the gateway on this computer serves.
pub(crate) async fn discover(local: &LocalHermes) -> Result<GatewayView, DiscoveryFailure> {
    local
        .discover()
        .await
        .map(|gateway| gateway_view(gateway.endpoint(), local.home()))
        .map_err(|error| DiscoveryFailure {
            message: error.to_string(),
            next_step: error.next_step().to_owned(),
        })
}

/// Read optional host topology independently of the foreground socket connection.
pub async fn load_topology(home: &Path, profile: &str) -> Result<HostTopology, String> {
    topology(&LocalHermes::of_this_computer(home.to_owned()), profile).await
}

/// As [`load_topology`], for a page of the interface.
pub(crate) async fn topology(local: &LocalHermes, profile: &str) -> Result<HostTopology, String> {
    let gateway = local.discover().await.map_err(|_| "no ticket")?;
    let profile = gateway
        .endpoint()
        .resolve_profile(profile)
        .map_err(|_| "no ticket")?;
    let reply = gateway
        .status(profile)
        .await
        .map_err(|error| rest_failure(&error))?;
    parse_topology(&reply, local.home())
}

/// Delete one served profile over Hermes's profile route, on a ticket bound to that profile.
/// It needs no session socket, so it runs whether or not Talaria is connected.
pub async fn delete_profile(home: &Path, name: &str) -> Result<DeleteOutcome, RegistryFailure> {
    delete(&LocalHermes::of_this_computer(home.to_owned()), name).await
}

/// As [`delete_profile`], for a page of the interface.
pub(crate) async fn delete(
    local: &LocalHermes,
    name: &str,
) -> Result<DeleteOutcome, RegistryFailure> {
    let home = local.home();
    let rest = registry_client(local, name).await?;
    match profiles_api::delete_profile(&rest, name).await {
        Ok(profiles_api::DeleteReply::Deleted) => Ok(DeleteOutcome::Deleted),
        Ok(profiles_api::DeleteReply::SettlementPending { retry_command }) => {
            Ok(DeleteOutcome::SettlementPending {
                retry_command: scrub_reason(&retry_command, home),
            })
        }
        Err(error) => Err(registry_failure(error, home)),
    }
}

/// Return the confirmed display name for default or the new slug for a named profile.
pub async fn rename_profile(
    home: &Path,
    name: &str,
    new_name: &str,
) -> Result<String, RegistryFailure> {
    let local = LocalHermes::of_this_computer(home.to_owned());
    rename(&local, name, new_name).await
}

/// As [`rename_profile`], for a page of the interface.
pub(crate) async fn rename(
    local: &LocalHermes,
    name: &str,
    new_name: &str,
) -> Result<String, RegistryFailure> {
    let home = local.home();
    let rest = registry_client(local, name).await?;
    let result = profiles_api::rename_profile(&rest, name, new_name).await;
    if name == "default" {
        result
            .map_err(|error| display_name_failure(error, home))?
            .display_name
            .ok_or(RegistryFailure::Unknown)
    } else {
        result
            .map(|reply| reply.name)
            .map_err(|error| registry_failure(error, home))
    }
}

/// The remote grant permits one presentation change and no directory operations.
pub(crate) async fn remote_display_name(
    target: &crate::connection::HostTarget,
    home: &Path,
    name: &str,
    new_name: &str,
) -> Result<String, RegistryFailure> {
    if name != "default" {
        return Err(RegistryFailure::NotSent(
            "renaming a profile requires a local gateway".into(),
        ));
    }
    let crate::connection::HostTarget::Remote { config, store } = target else {
        return Err(RegistryFailure::NotSent(
            "reconnect to the remote gateway first".into(),
        ));
    };
    hermes_client::remote::patch_profile_display_name(config, store, new_name)
        .await
        .map_err(|error| display_name_failure(error, home))
}

/// A refusal here says nothing about whether the default profile still exists.
pub(crate) fn display_name_failure(error: RegistryError, home: &Path) -> RegistryFailure {
    match error {
        RegistryError::Failed {
            status: status @ 403..=405,
            ..
        } => RegistryFailure::Refused(format!(
            "this gateway did not allow display name changes (HTTP {status}). Check permissions or update Hermes."
        )),
        error => registry_failure(error, home),
    }
}

pub(crate) fn connected_label(rows: &[RosterEntry], profile: &str) -> Option<String> {
    let row = rows.iter().find(|row| row.name == profile)?;
    custom_label(&row.display_name, profile)
}

pub(crate) fn custom_label(display_name: &str, profile: &str) -> Option<String> {
    let label = display_name.trim();
    (!label.is_empty() && label != profile)
        .then(|| talaria_core::text::sanitize(label).into_owned())
}

/// A REST client whose tickets carry Hermes's registry grant for this one served profile.
/// The ticket comes from the local control socket, so only a gateway on this machine gives one.
async fn registry_client(local: &LocalHermes, name: &str) -> Result<RestClient, RegistryFailure> {
    let gateway = local
        .discover()
        .await
        .map_err(|error| RegistryFailure::NotSent(sentence(&error.to_string())))?;
    let profile = gateway
        .endpoint()
        .resolve_profile(name)
        .map_err(|_| RegistryFailure::Gone("the gateway no longer serves it".into()))?;
    gateway.registry(profile).map_err(|_| {
        RegistryFailure::NotSent("the gateway's address is not on this machine".into())
    })
}

fn sentence(text: &str) -> String {
    text.trim().trim_end_matches('.').to_owned()
}

fn registry_failure(error: RegistryError, home: &Path) -> RegistryFailure {
    match error {
        RegistryError::Remote(error) => {
            RegistryFailure::Refused(talaria_core::text::sanitize(&error.to_string()).into_owned())
        }
        RegistryError::InvalidName => {
            RegistryFailure::NotSent("that is not a name Hermes serves".into())
        }
        RegistryError::Failed {
            status: 403,
            detail,
        } => RegistryFailure::Refused(format!(
            "{} (Hermes lets a client rename or delete only a profile the gateway serves, never the profile the gateway was started from)",
            detail
                .as_deref()
                .map_or_else(|| "forbidden".to_owned(), |text| scrub_reason(text, home))
        )),
        // Hermes answers 404 when the profile's folder is not there any more.
        RegistryError::Failed {
            status: 404,
            detail,
        } => RegistryFailure::Gone(detail.map_or_else(
            || "Hermes has no profile by that name".to_owned(),
            |text| sentence(&scrub_reason(&text, home)),
        )),
        RegistryError::Failed { status, detail } => RegistryFailure::Refused(detail.map_or_else(
            || format!("HTTP {status}"),
            |text| scrub_reason(&text, home),
        )),
        RegistryError::Rest(RestError::Ticket(error)) => RegistryFailure::NoTicket(format!(
            "{}. {}",
            sentence(&error.to_string()),
            error.next_step()
        )),
        RegistryError::Rest(RestError::Unauthorized) => {
            RegistryFailure::NoTicket("the gateway did not accept Talaria's ticket".into())
        }
        RegistryError::Rest(error) if error.outcome_unknown() => RegistryFailure::Unknown,
        RegistryError::Rest(RestError::BadBody(_) | RestError::BodyTooLarge) => {
            RegistryFailure::Unknown
        }
        RegistryError::Rest(_) => {
            RegistryFailure::NotSent("the gateway did not take the request".into())
        }
    }
}

fn options(timeout: Duration) -> CallOptions {
    CallOptions {
        timeout: Some(timeout),
    }
}

/// Parse roster fields directly without retaining private metadata.
pub fn parse_roster(result: &Value) -> Result<Vec<RosterEntry>, String> {
    let rows = result
        .get("profiles")
        .and_then(Value::as_array)
        .ok_or("unreadable reply")?;
    rows.iter()
        .map(|row| {
            let name = row["name"].as_str().ok_or("unreadable reply")?.to_owned();
            Ok(RosterEntry {
                display_name: row["display_name"].as_str().unwrap_or(&name).to_owned(),
                name,
                is_default: row["is_default"].as_bool().unwrap_or(false),
                model: row["model"].as_str().unwrap_or_default().to_owned(),
                provider: row["provider"].as_str().unwrap_or_default().to_owned(),
                description: row["description"].as_str().unwrap_or_default().to_owned(),
                skill_count: row["skill_count"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(0),
            })
        })
        .collect()
}

/// Parse the generated description result, preserving the soul exactly.
pub fn parse_description(result: &Value) -> Result<Description, String> {
    serde_json::from_value::<schemas::ProfilesDescribeResult>(result.clone())
        .map(description_from_contract)
        .map_err(|_| "unreadable reply".into())
}

fn description_from_contract(reply: schemas::ProfilesDescribeResult) -> Description {
    Description {
        name: reply.name,
        description: reply.description,
        soul: reply.soul,
        model_provider: reply.model.provider,
        model_default: reply.model.default,
        skills: reply
            .skills
            .into_iter()
            .map(|entry| (entry.name, entry.enabled))
            .collect(),
        toolsets: reply
            .toolsets
            .into_iter()
            .map(|entry| (entry.label, entry.enabled))
            .collect(),
        toolsets_pinned: reply.toolsets_pinned,
        mcp_servers: reply
            .mcp_servers
            .into_iter()
            .map(|entry| (entry.name, entry.enabled, entry.transport))
            .collect(),
    }
}

/// Read only the four permitted topology fields and scrub the reason.
pub fn parse_topology(reply: &Value, home: &Path) -> Result<HostTopology, String> {
    let reply = reply.as_object().ok_or("unreadable reply")?;
    let parked = reply
        .get("parked_profiles")
        .and_then(Value::as_array)
        .ok_or("unreadable reply")?;
    let stopped = parked.iter().filter_map(profile_name).collect();
    let own_gateway = match reply.get("gateways") {
        None => None,
        Some(value) => {
            let gateways = value.as_array().ok_or("unreadable reply")?;
            Some(
                gateways
                    .iter()
                    .filter_map(|row| profile_name(&row["profile"]))
                    .collect(),
            )
        }
    };
    Ok(HostTopology {
        stopped,
        own_gateway,
        gateway_mode: reply
            .get("gateway_mode")
            .and_then(Value::as_str)
            .map(str::to_owned),
        single_reason: reply
            .get("multiplex_standalone_reason")
            .and_then(Value::as_str)
            .map(|reason| scrub_reason(reason, home)),
    })
}

fn profile_name(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|name| is_profile_slug(name))
        .map(str::to_owned)
}

#[must_use]
pub fn gateway_view(endpoint: &hermes_client::Endpoint, home: &Path) -> GatewayView {
    let (served, parked) = served_and_parked(endpoint, home);
    GatewayView { served, parked }
}

fn call_failure(error: CallError, home: &Path) -> CallFailure {
    match error {
        CallError::TimedOut { .. } | CallError::Unknown { .. } => CallFailure::Unknown,
        CallError::NotConnected | CallError::Encode | CallError::InvalidTimeout => {
            CallFailure::NotSent
        }
        CallError::BadResult { .. } => CallFailure::Unreadable,
        CallError::Rpc(error) => CallFailure::Refused {
            code: error.code,
            message: scrub_reason(&error.message, home),
            reason: error.reason.map(|reason| scrub_reason(&reason, home)),
        },
    }
}

fn list_failure(error: &CallError, home: &Path) -> String {
    match error {
        CallError::TimedOut { .. } | CallError::Unknown { .. } => "no answer".into(),
        CallError::Rpc(error) => format!(
            "{} {}",
            error.code,
            scrub_reason(error.reason.as_deref().unwrap_or(&error.message), home)
        ),
        CallError::BadResult { .. } => "unreadable reply".into(),
        _ => "not connected".into(),
    }
}

fn rest_failure(error: &RestError) -> String {
    match error {
        RestError::Timeout { .. } => "no answer within 8 s".into(),
        RestError::NotFound { .. } => "not found".into(),
        RestError::Unauthorized | RestError::Forbidden { .. } => "refused".into(),
        RestError::Server { status } => format!("server error {status}"),
        RestError::BadBody(_) | RestError::BodyTooLarge => "unreadable reply".into(),
        RestError::Connect(_) | RestError::Dropped { .. } => "connection failed".into(),
        RestError::Ticket(_) => "no ticket".into(),
        _ => "request failed".into(),
    }
}

fn rescan_failure(error: ControlVerbError) -> RescanFailure {
    match error {
        ControlVerbError::UnknownVerb => RescanFailure::UnknownVerb,
        ControlVerbError::Timeout => RescanFailure::Timeout,
        ControlVerbError::Refused(text) => RescanFailure::Other(text),
        ControlVerbError::InvalidReply => RescanFailure::Other("unreadable reply".into()),
        ControlVerbError::Io(_) => RescanFailure::Other("connection failed".into()),
        ControlVerbError::UnsafeNode { .. } => {
            RescanFailure::Other("the control socket failed a safety check".into())
        }
    }
}

#[cfg(test)]
mod display_name_tests {
    use super::*;

    #[test]
    fn topology_keeps_only_exact_profile_slugs_in_gateway_order() {
        let topology = parse_topology(
            &json!({
                "parked_profiles": ["default", "../outside", " spaced", "UPPER", "mimir-engineer", "", "x".repeat(65), "a_b"],
                "gateways": [
                    {"profile":"mimir-engineer"}, {"profile":"-bad"}, {"profile":"invalid/name"},
                    {"profile":"default"}, {"profile":"default "}, {"profile":"7_lab"}
                ]
            }),
            Path::new("/home"),
        ).unwrap();
        assert_eq!(topology.stopped, ["default", "mimir-engineer", "a_b"]);
        assert_eq!(
            topology.own_gateway.unwrap(),
            ["mimir-engineer", "default", "7_lab"]
        );
    }

    #[test]
    fn topology_skips_malformed_rows_but_requires_lists() {
        let home = Path::new("/home");
        let topology = parse_topology(
            &json!({
                "parked_profiles": [null, 4, "valid"],
                "gateways": [{}, {"profile":false}, "bad", {"profile":"valid"}]
            }),
            home,
        )
        .unwrap();
        assert_eq!(topology.stopped, ["valid"]);
        assert_eq!(topology.own_gateway.unwrap(), ["valid"]);
        assert!(parse_topology(&json!({"parked_profiles":[], "gateways":{}}), home).is_err());
    }

    #[test]
    fn connected_display_name_looks_up_the_canonical_slug_in_profiles_list() {
        let rows = parse_roster(&json!({"profiles": [
            {"name": "review", "display_name": " Review Desk "},
            {"name": "default", "display_name": "Studio", "is_default": true},
            {"name": "test", "display_name": "test"}
        ]}))
        .unwrap();
        assert_eq!(
            connected_label(&rows, "review").as_deref(),
            Some("Review Desk")
        );
        assert_eq!(connected_label(&rows, "default").as_deref(), Some("Studio"));
        assert_eq!(connected_label(&rows, "test"), None);
        assert_eq!(connected_label(&rows, "missing"), None);
    }
}
