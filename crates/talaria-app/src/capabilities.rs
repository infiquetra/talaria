//! Executes capability effects without owning the overlay or its write lock.

mod setup;

pub use setup::read_setup_when_back;

use crate::local_hermes::LocalHermes;
use crate::settings::MinterFactory;
use hermes_client::{
    CallError, CallOptions, Client, capabilities_api as api,
    rest::{RestClient, RestError, RestOptions},
};
use hermes_contract::{
    methods::legacy,
    native::NativeMethod,
    schemas::{
        CliExecParams, PluginCatalogLookupParams, PluginsAction, PluginsManageParams, SkillsAction,
        SkillsManageParams, SkillsReloadParams,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt, time::Duration};
use talaria_core::capabilities::*;
use zeroize::Zeroizing;

/// How long an action may take before Talaria stops waiting and reads the list.
const ACTION_LIMIT: Duration = Duration::from_secs(120);
const ACTION_PAUSE: Duration = Duration::from_millis(400);
/// How long Hermes may fetch, scan and install one update.
const COMMAND_SECONDS: u64 = 300;
/// How long the look after a change waits for a connection that broke meanwhile.
const CONNECTION_LIMIT: Duration = Duration::from_secs(30);
const CONNECTION_PAUSE: Duration = Duration::from_millis(250);

/// Read once the connection is there again. Only for reads: each try asks Hermes anew.
async fn once_connected<T, F>(read: impl Fn() -> F) -> Result<T, CapError>
where
    F: Future<Output = Result<T, CapError>>,
{
    let end = tokio::time::Instant::now() + CONNECTION_LIMIT;
    loop {
        match read().await {
            Err(
                CapError::NotConnected
                | CapError::Unknown
                | CapError::Connect
                | CapError::Dropped { .. },
            ) if tokio::time::Instant::now() < end => tokio::time::sleep(CONNECTION_PAUSE).await,
            result => return result,
        }
    }
}

// The local response projection tolerates omitted display metadata and drops
// filesystem fields before they can enter application state.
struct PluginCall;
impl hermes_contract::method::Method for PluginCall {
    const NAME: &'static str =
        <legacy::plugins_manage::Marker as hermes_contract::method::Method>::NAME;
    type Params = PluginsManageParams;
    type Result = PluginReply;
}
impl NativeMethod for PluginCall {}
struct LookupCall;
impl hermes_contract::method::Method for LookupCall {
    const NAME: &'static str =
        <legacy::plugins_catalog_lookup::Marker as hermes_contract::method::Method>::NAME;
    type Params = PluginCatalogLookupParams;
    type Result = LookupReply;
}
impl NativeMethod for LookupCall {}

#[derive(Deserialize, Serialize)]
struct PluginReply {
    plugins: Option<Vec<SafePlugin>>,
    plugin: Option<SafePlugin>,
    ok: Option<bool>,
    unchanged: Option<bool>,
    restart_required: Option<bool>,
    activation: Option<SafeActivation>,
    plugin_name: Option<String>,
    warnings: Option<Vec<String>>,
    missing_env: Option<Vec<String>>,
    known_issues: Option<Vec<String>>,
    enabled: Option<bool>,
    cleared_memory_provider: Option<bool>,
    name: Option<String>,
    sha: Option<String>,
    consent_required: Option<bool>,
    delta: Option<Value>,
    delta_lines: Option<Vec<String>>,
    scan_blocked: Option<bool>,
    scan_verdict: Option<String>,
    scan_findings: Option<Vec<Value>>,
    check_results: Option<Vec<SafeCheck>>,
}
#[derive(Deserialize, Serialize)]
struct SafeCheck {
    name: String,
    current: Option<String>,
    latest: Option<String>,
    update_available: Option<bool>,
    needs_fixing: Option<String>,
    min_hermes: Option<String>,
    reason: Option<String>,
}
#[derive(Deserialize, Serialize)]
struct SafeActivation {
    live_now: Option<SafeLiveNow>,
    #[serde(default, deserialize_with = "deferred_kinds")]
    deferred: BTreeMap<String, Vec<String>>,
}
fn deferred_kinds<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    Ok(Option::<BTreeMap<String, Vec<String>>>::deserialize(deserializer)?.unwrap_or_default())
}
#[derive(Deserialize, Serialize)]
struct SafeLiveNow {
    mcp_servers: Option<Vec<LiveName>>,
    skills: Option<Vec<LiveName>>,
}
#[derive(Deserialize, Serialize)]
struct LiveName {
    name: String,
}
#[derive(Deserialize, Serialize)]
struct SafePlugin {
    name: String,
    key: Option<String>,
    version: Option<String>,
    description: Option<String>,
    source: Option<String>,
    status: Option<String>,
    servers: Option<Vec<SafeServer>>,
    catalog_name: Option<String>,
    catalog_tier: Option<String>,
    catalog_version: Option<String>,
    install_dir: Option<String>,
    has_desktop_half: Option<bool>,
    update_available: Option<bool>,
    #[serde(default)]
    settings_schema: Option<Vec<SafeSetting>>,
}
#[derive(Deserialize, Serialize)]
struct SafeServer {
    name: String,
    state: Option<String>,
    sentence: Option<String>,
}
#[derive(Serialize)]
struct SafeSetting {
    key: String,
    label: String,
    #[serde(rename = "type")]
    kind: String,
    has_value: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<Value>,
}
impl<'de> Deserialize<'de> for SafeSetting {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct WireSetting {
            key: Option<String>,
            label: Option<String>,
            #[serde(rename = "type")]
            kind: Option<String>,
            has_value: Option<bool>,
            value: Option<Value>,
        }
        let record = Value::deserialize(deserializer)?;
        if !record.is_object() {
            return Err(serde::de::Error::custom("expected a plugin setting object"));
        }
        let record: WireSetting =
            serde_json::from_value(record).map_err(serde::de::Error::custom)?;
        let kind = record.kind.unwrap_or_default();
        let value = if kind == "secret" { None } else { record.value };
        Ok(Self {
            key: record.key.unwrap_or_default(),
            label: record.label.unwrap_or_default(),
            kind,
            has_value: record.has_value.unwrap_or(false),
            value,
        })
    }
}
#[derive(Deserialize, Serialize)]
struct LookupReply {
    status: String,
    entry: Option<LookupEntry>,
}
#[derive(Deserialize, Serialize)]
struct LookupEntry {
    name: String,
    repo: String,
    sha: Option<String>,
}

fn activation_deferred(value: &Value) -> Vec<(String, Vec<String>)> {
    value
        .as_object()
        .map(|kinds| {
            kinds
                .iter()
                .map(|(kind, names)| (kind.clone(), strings(names)))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod projection_tests {
    use super::*;

    #[test]
    fn plugin_optional_metadata_accepts_missing_and_null() {
        for row in [
            json!({"name":"plugin"}),
            json!({"name":"plugin","key":null,"version":null,"description":null,"source":null,"status":null,"servers":null,"catalog_tier":null,"update_available":null,"settings_schema":null}),
        ] {
            let plugin: SafePlugin = serde_json::from_value(row).unwrap();
            let projected = serde_json::to_value(plugin).unwrap();
            assert!(projected["source"].is_null());
            assert!(projected["servers"].is_null());
        }
        for row in [json!({}), json!({"name":null}), json!({"name":3})] {
            assert!(serde_json::from_value::<SafePlugin>(row).is_err());
        }
        for key in [
            "key",
            "version",
            "description",
            "source",
            "status",
            "servers",
            "catalog_tier",
            "update_available",
            "settings_schema",
        ] {
            let mut row = json!({"name":"plugin"});
            row[key] = json!(5);
            assert!(
                serde_json::from_value::<SafePlugin>(row).is_err(),
                "field {key}"
            );
        }
    }

    #[test]
    fn setting_rejects_malformed_fields_and_discards_secret_content() {
        for value in [
            json!(null),
            json!([]),
            json!("text"),
            json!({"key":true}),
            json!({"label":4}),
            json!({"type":[]}),
            json!({"has_value":"yes"}),
        ] {
            assert!(serde_json::from_value::<SafeSetting>(value).is_err());
        }
        let setting: SafeSetting = serde_json::from_value(json!({"key":null,"label":null,"type":"secret","has_value":true,"value":"private-setting-content"})).unwrap();
        let projected = serde_json::to_value(setting).unwrap();
        assert!(projected.get("value").is_none());
        assert_eq!(projected["has_value"], true);
        assert!(!projected.to_string().contains("private-setting-content"));
        let setting: SafeSetting =
            serde_json::from_value(json!({"key":null,"label":null,"type":null,"has_value":null}))
                .unwrap();
        assert_eq!(setting.key, "");
        assert!(!setting.has_value);
    }

    #[test]
    fn deferred_activation_has_deterministic_kind_order_through_projection() {
        let reply: PluginReply = serde_json::from_str(
            r#"{"activation":{"deferred":{"z_tools":["tool"],"a_commands":["command"]}}}"#,
        )
        .unwrap();
        let projected = serde_json::to_value(reply).unwrap();
        assert_eq!(
            activation_deferred(&projected["activation"]["deferred"]),
            vec![
                ("a_commands".into(), vec!["command".into()]),
                ("z_tools".into(), vec!["tool".into()])
            ]
        );
        for value in [json!({}), json!({"deferred":null})] {
            let activation: SafeActivation = serde_json::from_value(value).unwrap();
            assert!(activation.deferred.is_empty());
        }
        for value in [
            json!({"deferred":[]}),
            json!({"deferred":{"tools":false}}),
            json!({"deferred":{"tools":[1]}}),
        ] {
            assert!(serde_json::from_value::<SafeActivation>(value).is_err());
        }
    }
}

pub struct CapabilitiesService {
    api_origin: Option<String>,
    served_profiles: Vec<String>,
    make_minter: MinterFactory,
    socket: Client,
    hermes_home: String,
    user_home: String,
    /// A remote Hermes: there are no dashboard routes, so the skill hub is asked over the
    /// connection.
    socket_only: bool,
}
impl fmt::Debug for CapabilitiesService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CapabilitiesService")
            .field("connected", &self.api_origin.is_some())
            .field("served_count", &self.served_profiles.len())
            .finish_non_exhaustive()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeOutcome {
    Applied,
    Unchanged,
    Refused(String),
    Unknown,
    ReadBackMismatch,
}

impl CapabilitiesService {
    pub fn new(
        api_origin: Option<String>,
        served_profiles: Vec<String>,
        make_minter: MinterFactory,
        socket: Client,
        hermes_home: String,
        user_home: String,
    ) -> Self {
        Self {
            api_origin,
            served_profiles,
            make_minter,
            socket,
            hermes_home,
            user_home,
            socket_only: false,
        }
    }
    /// For a remote Hermes. Plugins and the skill hub work over the connection; what needs the
    /// dashboard routes fails without a request.
    pub fn over_socket(socket: Client) -> Self {
        Self {
            api_origin: None,
            served_profiles: Vec::new(),
            make_minter: LocalHermes::no_minters(),
            socket,
            hermes_home: String::new(),
            user_home: String::new(),
            socket_only: true,
        }
    }
    fn check_profile(&self, profile: &str) -> Result<(), CapError> {
        // Which profiles a remote serves is for the remote to say.
        if self.socket_only || self.served_profiles.iter().any(|p| p == profile) {
            Ok(())
        } else {
            Err(CapError::Forbidden {
                detail: String::new(),
            })
        }
    }
    fn rest(&self, profile: &str) -> Result<RestClient, CapError> {
        self.check_profile(profile)?;
        RestClient::new(
            self.api_origin.as_deref().ok_or(CapError::NotConnected)?,
            (self.make_minter)(profile),
            RestOptions::default(),
        )
        .map_err(|e| self.rest_error(e))
    }
    async fn call<M: NativeMethod>(
        &self,
        params: M::Params,
        seconds: u64,
    ) -> Result<Value, CapError>
    where
        M::Result: Serialize,
    {
        let reply = self
            .socket
            .call_with::<M>(
                params,
                CallOptions {
                    timeout: Some(Duration::from_secs(seconds)),
                },
            )
            .await
            .map_err(|e| self.call_error(e))?;
        serde_json::to_value(reply).map_err(|_| CapError::BadResult)
    }
    async fn plugins(
        &self,
        profile: &str,
        mut params: PluginsManageParams,
        seconds: u64,
    ) -> Result<Value, CapError> {
        self.check_profile(profile)?;
        params.profile = Some(profile.to_owned());
        self.call::<PluginCall>(params, seconds).await
    }
    async fn load(&self, profile: &str, tab: CapTab) -> Result<CapData, CapError> {
        let value = match tab {
            CapTab::Skills => {
                let rows = api::skills_list(&self.rest(profile)?, profile)
                    .await
                    .map_err(|e| self.rest_error(e))?;
                return self.skills(&rows);
            }
            CapTab::Toolsets => serde_json::to_value(
                api::toolsets_list(&self.rest(profile)?, profile)
                    .await
                    .map_err(|e| self.rest_error(e))?,
            )
            .map_err(|_| CapError::BadBody)?,
            CapTab::Plugins => {
                self.plugins(profile, PluginsManageParams::default(), 30)
                    .await?
            }
            CapTab::Hub => return self.browse(profile, 1).await,
        };
        self.data(tab, value)
    }
    fn data(&self, tab: CapTab, mut value: Value) -> Result<CapData, CapError> {
        if let Some(rows) = value.get_mut("plugins").and_then(Value::as_array_mut) {
            for row in rows {
                if let Some(folder) = row["install_dir"].as_str().and_then(folder) {
                    row["folder"] = folder.into();
                }
            }
        }
        self.clean_json(&mut value, "");
        CapData::from_json(tab, &value)
    }
    /// Keep the full folder of a skill only when its name does not tell it apart.
    fn skills(&self, rows: &[api::SkillDto]) -> Result<CapData, CapError> {
        let mut value = serde_json::to_value(rows).map_err(|_| CapError::BadBody)?;
        self.clean_json(&mut value, "");
        for (i, row) in rows.iter().enumerate() {
            let Some(path) = &row.path else { continue };
            if let Some(folder) = folder(path) {
                value[i]["folder"] = folder.into();
            }
            if rows.iter().filter(|other| other.name == row.name).count() > 1 {
                value[i]["path"] = path.as_str().into();
            }
        }
        CapData::from_json(CapTab::Skills, &value)
    }
    async fn browse(&self, profile: &str, page: u64) -> Result<CapData, CapError> {
        self.check_profile(profile)?;
        let page = i64::try_from(page).map_err(|_| CapError::Encode)?;
        let reply = self
            .call::<legacy::skills_manage::Marker>(
                SkillsManageParams {
                    action: SkillsAction::Browse,
                    profile: Some(profile.to_owned()),
                    page: Some(page),
                    page_size: Some(20),
                    ..Default::default()
                },
                45,
            )
            .await?;
        self.data(CapTab::Hub, reply)
    }
    pub async fn execute(&self, effect: CapEffect) -> Vec<CapInput> {
        self.execute_with(effect, None).await
    }
    /// Carry out an effect. `secret` is what was typed, and only for the effect that saves a key.
    pub async fn execute_with(
        &self,
        effect: CapEffect,
        secret: Option<Zeroizing<String>>,
    ) -> Vec<CapInput> {
        let input = match effect {
            CapEffect::Fetch {
                profile,
                tab,
                generation,
            } => CapInput::Loaded {
                tab,
                generation,
                result: self.load(&profile, tab).await,
            },
            CapEffect::ReadBack {
                profile,
                tab,
                op_id,
            } => CapInput::ReadBack {
                op_id,
                result: once_connected(|| self.load(&profile, tab)).await,
            },
            CapEffect::FetchDetail {
                profile,
                tab: CapTab::Toolsets,
                key,
                generation,
                ..
            } => CapInput::SetupLoaded {
                generation,
                result: self.setup(&profile, &key).await,
            },
            CapEffect::ChooseProvider {
                profile,
                op_id,
                toolset,
                provider,
                only,
            } => CapInput::WriteDone {
                op_id,
                result: self
                    .choose_provider(&profile, &toolset, &provider, only)
                    .await,
            },
            CapEffect::SaveKey {
                profile,
                op_id,
                toolset,
                key,
            } => CapInput::WriteDone {
                op_id,
                result: self.save_key(&profile, &toolset, &key, secret).await,
            },
            CapEffect::ReadSetup {
                profile,
                op_id,
                toolset,
            } => {
                let (result, rows) = self.setup_after(&profile, &toolset).await;
                CapInput::SetupReadBack {
                    op_id,
                    result,
                    rows,
                }
            }
            CapEffect::FetchDetail {
                profile,
                tab,
                key,
                path,
                generation,
            } => CapInput::DetailLoaded {
                tab,
                generation,
                result: self.detail(&profile, tab, &key, path.as_ref()).await,
            },
            CapEffect::HubBrowse {
                profile,
                page,
                generation,
            } => CapInput::Loaded {
                tab: CapTab::Hub,
                generation,
                result: self.browse(&profile, page).await,
            },
            CapEffect::HubSearch {
                profile,
                q,
                source,
                generation,
            } => CapInput::Loaded {
                tab: CapTab::Hub,
                generation,
                result: self.search(&profile, &q, source.as_deref()).await,
            },
            CapEffect::FetchSources {
                profile,
                generation,
            } => CapInput::SourcesLoaded {
                generation,
                result: self.sources(&profile).await,
            },
            CapEffect::HubPreview {
                profile,
                identifier,
            } => CapInput::PreviewDone(self.preview(&profile, &identifier).await),
            CapEffect::HubScan {
                profile,
                identifier,
            } => CapInput::ScanDone(self.scan(&profile, &identifier).await),
            CapEffect::ToggleSkill {
                profile,
                op_id,
                name,
                path,
                enabled,
            } => CapInput::WriteDone {
                op_id,
                result: self
                    .toggle_skill(&profile, &name, path.as_ref(), enabled)
                    .await,
            },
            CapEffect::ToggleToolset {
                profile,
                op_id,
                name,
                enabled,
            } => CapInput::WriteDone {
                op_id,
                result: self
                    .toggle(&profile, CapabilityChange::Toolset { name, enabled })
                    .await,
            },
            CapEffect::TogglePlugin {
                profile,
                op_id,
                key,
                enable,
            } => CapInput::WriteDone {
                op_id,
                result: self
                    .toggle(
                        &profile,
                        CapabilityChange::Plugin {
                            key,
                            enabled: enable,
                        },
                    )
                    .await,
            },
            CapEffect::InstallSkill {
                profile,
                op_id,
                install_key,
            } => CapInput::WriteDone {
                op_id,
                result: self.install_skill(&profile, install_key).await,
            },
            CapEffect::ReloadSkills { session_id } => CapInput::ReloadDone(
                self.call::<legacy::skills_reload::Marker>(
                    SkillsReloadParams {
                        session_id: Some(session_id),
                        ..Default::default()
                    },
                    30,
                )
                .await
                .map(|value| self.clean(value["output"].as_str().unwrap_or_default())),
            ),
            CapEffect::LookupPlugin { profile, name } => {
                CapInput::LookupDone(self.lookup(&profile, name).await)
            }
            CapEffect::InstallPlugin {
                profile,
                op_id,
                target,
            } => CapInput::WriteDone {
                op_id,
                result: self.install_plugin(&profile, target).await,
            },
            CapEffect::RemovePlugin {
                profile,
                op_id,
                name,
            } => CapInput::WriteDone {
                op_id,
                result: self
                    .plugins(
                        &profile,
                        PluginsManageParams {
                            action: PluginsAction::Remove,
                            name: Some(name),
                            ..Default::default()
                        },
                        30,
                    )
                    .await
                    .and_then(|v| self.receipt(v, true)),
            },
            CapEffect::RemoveSkill {
                profile,
                op_id,
                name,
            } => CapInput::WriteDone {
                op_id,
                result: self.remove_skill(&profile, &name).await,
            },
            CapEffect::LookForUpdates {
                profile,
                tab,
                generation,
            } => CapInput::UpdatesFound {
                tab,
                generation,
                result: self.updates(&profile, tab).await,
            },
            CapEffect::UpdateSkill {
                profile,
                op_id,
                name,
            } => CapInput::WriteDone {
                op_id,
                result: self.update_skill(&profile, name).await,
            },
            CapEffect::UpdatePlugin {
                profile,
                op_id,
                name,
                accept_rights,
                accept_scan,
                shown,
                shown_sha,
            } => CapInput::WriteDone {
                op_id,
                result: self
                    .update_plugin(
                        &profile,
                        PluginsManageParams {
                            action: PluginsAction::Update,
                            name: Some(name),
                            accept_capabilities: accept_rights.then_some(true),
                            force: accept_scan.then_some(true),
                            ..Default::default()
                        },
                        &shown,
                        &shown_sha,
                    )
                    .await,
            },
            CapEffect::LookBack {
                profile,
                tab,
                op_id,
            } => {
                let look = once_connected(|| self.updates(&profile, tab)).await;
                let data = match &look {
                    // This answer brings the list with it.
                    Ok(UpdateLook::Plugins { rows, .. }) if !rows.is_empty() => {
                        Ok(CapData::Plugins(rows.clone()))
                    }
                    _ => self.load(&profile, tab).await,
                };
                CapInput::LookedBack { op_id, data, look }
            }
            CapEffect::FetchCatalog {
                profile,
                generation,
            } => CapInput::CatalogLoaded {
                generation,
                result: self.catalog(&profile).await,
            },
            CapEffect::ScheduleTick { .. }
            | CapEffect::Notice(_)
            | CapEffect::ForgetKey
            | CapEffect::Dispose => {
                return Vec::new();
            }
        };
        vec![input]
    }
    async fn toggle(
        &self,
        profile: &str,
        change: CapabilityChange,
    ) -> Result<WriteReceipt, CapError> {
        match change {
            CapabilityChange::Skill { name, enabled } => {
                self.toggle_skill(profile, &name, None, enabled).await
            }
            CapabilityChange::Toolset { name, enabled } => {
                let reply = api::toolset_toggle(&self.rest(profile)?, profile, &name, enabled)
                    .await
                    .map_err(|e| self.rest_error(e))?;
                Ok(WriteReceipt {
                    post_setup_started: reply.post_setup_started.map(|s| self.clean(&s)),
                    ..Default::default()
                })
            }
            CapabilityChange::Plugin { key, enabled } => {
                let value = self
                    .plugins(
                        profile,
                        PluginsManageParams {
                            action: PluginsAction::Toggle,
                            key: Some(key),
                            enable: Some(enabled),
                            ..Default::default()
                        },
                        30,
                    )
                    .await?;
                self.receipt(value, true)
            }
        }
    }
    async fn toggle_skill(
        &self,
        profile: &str,
        name: &str,
        path: Option<&SkillPath>,
        enabled: bool,
    ) -> Result<WriteReceipt, CapError> {
        let path = path.map(|path| path.0.as_str());
        api::skill_toggle_at(&self.rest(profile)?, profile, name, path, enabled)
            .await
            .map_err(|e| self.rest_error(e))?;
        Ok(WriteReceipt::default())
    }
    async fn remove_skill(&self, profile: &str, name: &str) -> Result<WriteReceipt, CapError> {
        self.check_command_name(name)?;
        let rest = self.rest(profile)?;
        let action = api::hub_uninstall(&rest, profile, name)
            .await
            .map_err(|e| self.rest_error(e))?;
        let end = self.follow(&rest, &action).await?;
        Ok(WriteReceipt {
            action: Some(Box::new(end)),
            ..Default::default()
        })
    }
    /// Wait for the end of an action. From here on Hermes works, so every failure to read its
    /// state means that the outcome is not known.
    async fn follow(&self, rest: &RestClient, action: &str) -> Result<ActionEnd, CapError> {
        let started = tokio::time::Instant::now();
        let mut failures = 0;
        while started.elapsed() < ACTION_LIMIT {
            match api::hub_action(rest, action, 200).await {
                Ok(status) if !status.running => {
                    // Without an exit code the gateway lost the process, for example in a restart.
                    let code = status.exit_code.ok_or(CapError::Unknown)?;
                    return Ok(self.action_end(&status.lines.join("\n"), code == 0));
                }
                Ok(_) => failures = 0,
                Err(_) => {
                    failures += 1;
                    if failures == 3 {
                        return Err(CapError::Unknown);
                    }
                }
            }
            tokio::time::sleep(ACTION_PAUSE).await;
        }
        Err(CapError::TimedOut)
    }
    fn action_end(&self, output: &str, succeeded: bool) -> ActionEnd {
        let mut end = ActionEnd::read(&self.content(output), succeeded);
        end.last_line = self.clean(&hide_paths(&end.last_line));
        end
    }
    /// Hermes hands this name to a command, which would read a leading dash as an option.
    fn check_command_name(&self, name: &str) -> Result<(), CapError> {
        if name.starts_with('-') || name.trim().is_empty() {
            return Err(CapError::Rpc {
                code: 4003,
                message: "a skill of this name cannot be named in a command".into(),
                reason: None,
                log: None,
            });
        }
        Ok(())
    }
    /// Update one skill. The route of the dashboard updates all of them, so this runs the command.
    /// It never forces: Hermes would then replace what the person changed.
    async fn update_skill(&self, profile: &str, name: String) -> Result<WriteReceipt, CapError> {
        self.check_profile(profile)?;
        self.check_command_name(&name)?;
        let argv = ["-p", profile, "skills", "update", &name].map(str::to_owned);
        let reply = self
            .call::<legacy::cli_exec::Marker>(
                CliExecParams {
                    argv: argv.to_vec(),
                    profile: Some(profile.to_owned()),
                    timeout: Some(COMMAND_SECONDS as i64),
                },
                COMMAND_SECONDS + 10,
            )
            .await
            .map_err(|error| match error {
                // Hermes stopped the command. It can have changed the skill before.
                CapError::Rpc { code: 5016, .. } => CapError::Unknown,
                error => error,
            })?;
        if reply["blocked"].as_bool() == Some(true) {
            return Err(CapError::Rpc {
                code: 4003,
                message: self.clean(text(&reply, "hint")),
                reason: None,
                log: None,
            });
        }
        let end = self.action_end(text(&reply, "output"), reply["code"].as_i64() == Some(0));
        Ok(WriteReceipt {
            action: Some(Box::new(end)),
            ..Default::default()
        })
    }
    async fn updates(&self, profile: &str, tab: CapTab) -> Result<UpdateLook, CapError> {
        if tab == CapTab::Skills {
            let rows = api::hub_updates(&self.rest(profile)?, profile)
                .await
                .map_err(|e| self.rest_error(e))?;
            return Ok(UpdateLook::Skills(
                rows.into_iter().map(|row| row.name).collect(),
            ));
        }
        let mut value = self
            .plugins(
                profile,
                PluginsManageParams {
                    action: PluginsAction::Check,
                    ..Default::default()
                },
                120,
            )
            .await?;
        let checks: Vec<SafeCheck> = serde_json::from_value(value["check_results"].take())
            .map_err(|_| CapError::BadResult)?;
        let updates = checks
            .into_iter()
            .map(|check| {
                let line = |text: Option<String>| {
                    self.clean(&hide_paths(text.as_deref().unwrap_or_default()))
                };
                let fault = line(check.needs_fixing);
                PluginUpdate {
                    name: check.name,
                    current: self.clean(check.current.as_deref().unwrap_or_default()),
                    latest: self.clean(check.latest.as_deref().unwrap_or_default()),
                    // Hermes refuses to update a plugin that it wants fixed first.
                    available: check.update_available.filter(|_| fault.is_empty()),
                    reason: if fault.is_empty() {
                        line(check.reason)
                    } else {
                        fault
                    },
                    needs_hermes: line(check.min_hermes),
                }
            })
            .collect();
        let CapData::Plugins(rows) = self.data(CapTab::Plugins, value)? else {
            return Err(CapError::BadResult);
        };
        Ok(UpdateLook::Plugins { updates, rows })
    }
    async fn update_plugin(
        &self,
        profile: &str,
        params: PluginsManageParams,
        shown: &Rights,
        shown_sha: &str,
    ) -> Result<WriteReceipt, CapError> {
        let name = params.name.clone().unwrap_or_default();
        let before = self.plugin_rights(profile, &name).await;
        let mut value = self.plugins(profile, params, COMMAND_SECONDS).await?;
        let mut update = PluginUpdateReply {
            question: self.update_question(&value),
            name: text(&value, "name").to_owned(),
            sha: self.clean(text(&value, "sha")),
            ..Default::default()
        };
        if update.question.is_some() {
            return Ok(WriteReceipt {
                update: Some(Box::new(update)),
                ..Default::default()
            });
        }
        if let Some(warnings) = value["warnings"].as_array_mut() {
            // It names the folder of the copies in full. Talaria says the same without it.
            let before = warnings.len();
            warnings.retain(|warning| {
                !warning
                    .as_str()
                    .is_some_and(|text| text.starts_with("Local edits to "))
            });
            update.kept_copies = warnings.len() < before;
            for warning in warnings {
                *warning = hide_paths(warning.as_str().unwrap_or_default()).into();
            }
        }
        let mut receipt = self.receipt(value, true)?;
        if !receipt.unchanged {
            let name = if update.name.is_empty() {
                &name
            } else {
                &update.name
            };
            // The catalog can have moved on since the question, so what was shown is no proof.
            if let (Some(before), Some(after)) = (before, self.plugin_rights(profile, name).await) {
                let same = !shown_sha.is_empty() && update.sha == shown_sha;
                update.rights = RightsAfter::Extra(after.beyond(&before, shown, same));
            }
        }
        receipt.update = Some(Box::new(update));
        Ok(receipt)
    }
    fn update_question(&self, value: &Value) -> Option<UpdateQuestion> {
        if value["consent_required"].as_bool() == Some(true) {
            return Some(UpdateQuestion::Rights {
                lines: strings(&value["delta_lines"])
                    .iter()
                    .map(|line| self.clean(line))
                    .collect(),
                rights: Rights::from_delta(&value["delta"]),
                sha: self.clean(text(value, "sha")),
            });
        }
        (value["scan_blocked"].as_bool() == Some(true)).then(|| UpdateQuestion::Scan {
            verdict: self.clean(text(value, "scan_verdict")),
            findings: value["scan_findings"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|finding| self.finding(finding))
                .collect(),
        })
    }
    /// What the installed plugin declares, from its manifest at the gateway. `None` when that
    /// cannot be read, for example because the files are on another computer.
    async fn plugin_rights(&self, profile: &str, name: &str) -> Option<Rights> {
        if self.socket_only {
            return None;
        }
        let list = self
            .plugins(profile, PluginsManageParams::default(), 30)
            .await
            .ok()?;
        let rows = list["plugins"].as_array()?;
        let row = rows
            .iter()
            .find(|row| row["install_dir"].as_str().and_then(folder).as_deref() == Some(name))
            .or_else(|| rows.iter().find(|row| row["name"].as_str() == Some(name)))?;
        let folder = row["install_dir"].as_str().filter(|dir| !dir.is_empty())?;
        let desktop = row["has_desktop_half"].as_bool().unwrap_or(false);
        let rest = self.rest(profile).ok()?;
        for file in ["plugin.yaml", "plugin.yml", "plugin.json"] {
            match api::read_text(&rest, profile, &format!("{folder}/{file}")).await {
                Ok(Some(text)) => return Rights::from_manifest(&text, desktop),
                Err(RestError::NotFound { .. }) => {}
                _ => return None,
            }
        }
        None
    }
    async fn install_skill(&self, profile: &str, key: String) -> Result<WriteReceipt, CapError> {
        self.check_profile(profile)?;
        let reply = self
            .call::<legacy::skills_manage::Marker>(
                SkillsManageParams {
                    action: SkillsAction::Install,
                    query: Some(key),
                    profile: Some(profile.to_owned()),
                    ..Default::default()
                },
                120,
            )
            .await?;
        if reply["installed"].as_bool() != Some(true) {
            return Err(CapError::BadResult);
        }
        Ok(WriteReceipt::default())
    }
    async fn install_plugin(
        &self,
        profile: &str,
        target: InstallTarget,
    ) -> Result<WriteReceipt, CapError> {
        let mut params = PluginsManageParams {
            action: PluginsAction::Install,
            enable: Some(true),
            ..Default::default()
        };
        match target {
            InstallTarget::CatalogName(name) => params.catalog_name = Some(name),
            InstallTarget::Repository(address) => params.identifier = Some(address),
        }
        let reply = self.plugins(profile, params, 120).await?;
        self.receipt(reply, false)
    }
    fn receipt(&self, mut value: Value, requires_ok: bool) -> Result<WriteReceipt, CapError> {
        if requires_ok && value["ok"].as_bool() != Some(true) {
            return Err(CapError::BadResult);
        }
        if !requires_ok && value["plugin_name"].as_str().is_none() {
            return Err(CapError::BadResult);
        }
        self.clean_json(&mut value, "");
        let plugin = if value["plugin"].is_object() {
            match self.data(
                CapTab::Plugins,
                json!({"plugins":[value["plugin"].clone()]}),
            )? {
                CapData::Plugins(mut rows) => rows.pop(),
                _ => None,
            }
        } else {
            None
        };
        let activation = &value["activation"];
        let live_names = |key: &str| {
            activation["live_now"][key]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v["name"].as_str().map(|s| self.clean(s)))
                        .collect()
                })
                .unwrap_or_default()
        };
        let deferred = activation_deferred(&activation["deferred"])
            .into_iter()
            .map(|(kind, names)| (self.clean(&kind), names))
            .collect();
        Ok(WriteReceipt {
            unchanged: value["unchanged"].as_bool().unwrap_or(false),
            plugin,
            post_setup_started: value["post_setup_started"].as_str().map(|s| self.clean(s)),
            restart_required: value["restart_required"].as_bool().unwrap_or(false),
            activation: Activation {
                live_servers: live_names("mcp_servers"),
                live_skills: live_names("skills"),
                deferred,
            },
            plugin_name: value["plugin_name"].as_str().map(|s| self.clean(s)),
            warnings: strings(&value["warnings"]),
            missing_env: strings(&value["missing_env"]),
            known_issues: strings(&value["known_issues"]),
            enabled: value["enabled"].as_bool().unwrap_or(false),
            cleared_memory_provider: value["cleared_memory_provider"].as_bool().unwrap_or(false),
            action: None,
            update: None,
            ..WriteReceipt::default()
        })
    }
    async fn hub_over_socket(
        &self,
        profile: &str,
        action: SkillsAction,
        query: &str,
    ) -> Result<Value, CapError> {
        self.call::<legacy::skills_manage::Marker>(
            SkillsManageParams {
                action,
                query: Some(query.to_owned()),
                profile: Some(profile.to_owned()),
                ..Default::default()
            },
            45,
        )
        .await
    }
    async fn sources(&self, profile: &str) -> Result<Vec<HubSource>, CapError> {
        let rows = api::hub_sources(&self.rest(profile)?, profile)
            .await
            .map_err(|e| self.rest_error(e))?;
        Ok(rows
            .into_iter()
            // One that a search of all sources leaves out still answers when it is named.
            .filter(|row| !row.id.is_empty())
            .map(|row| HubSource {
                label: self.clean(if row.label.is_empty() {
                    &row.id
                } else {
                    &row.label
                }),
                state: if row.available == Some(false) {
                    "not available now".into()
                } else if row.rate_limited == Some(true) {
                    "limited now, can find less".into()
                } else {
                    String::new()
                },
                id: row.id,
            })
            .collect())
    }
    async fn search(
        &self,
        profile: &str,
        q: &str,
        source: Option<&str>,
    ) -> Result<CapData, CapError> {
        let value = if self.socket_only {
            // Over the connection Hermes takes no source, and Talaria offers none there.
            self.hub_over_socket(profile, SkillsAction::Search, q)
                .await?
        } else {
            let source = source.unwrap_or("all");
            let reply = api::hub_search_in(&self.rest(profile)?, profile, q, source)
                .await
                .map_err(|e| self.rest_error(e))?;
            serde_json::to_value(reply).map_err(|_| CapError::BadBody)?
        };
        let mut data = self.data(CapTab::Hub, value)?;
        if let CapData::Hub(page) = &mut data {
            page.query = Some(q.to_owned());
        }
        Ok(data)
    }
    async fn preview(&self, profile: &str, identifier: &str) -> Result<String, CapError> {
        if self.socket_only {
            let reply = self
                .hub_over_socket(profile, SkillsAction::Inspect, identifier)
                .await?;
            let skill = reply["info"]["skill_md_preview"]
                .as_str()
                .filter(|text| !text.is_empty());
            return Ok(match (skill, reply["info"]["description"].as_str()) {
                (Some(text), _) | (None, Some(text)) => self.content(text),
                (None, None) => {
                    return Err(CapError::NotFound {
                        route: "skills.manage".into(),
                    });
                }
            });
        }
        let reply = api::hub_preview(&self.rest(profile)?, profile, identifier)
            .await
            .map_err(|e| self.rest_error(e))?;
        Ok(self.content(&reply.skill_md))
    }
    async fn scan(&self, profile: &str, identifier: &str) -> Result<ScanReport, CapError> {
        let reply = api::hub_scan(&self.rest(profile)?, profile, identifier)
            .await
            .map_err(|e| self.rest_error(e))?;
        let policy = match reply.policy.as_str() {
            "allow" => ScanPolicy::Allow,
            "ask" => ScanPolicy::Ask,
            "block" => ScanPolicy::Block,
            other => ScanPolicy::Other(self.clean(other)),
        };
        let findings = reply.findings.iter().map(|f| self.finding(f)).collect();
        let count = |key| {
            reply.severity_counts[key]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0)
        };
        Ok(ScanReport {
            verdict: self.clean(&reply.verdict),
            policy,
            policy_reason: self.clean(&reply.policy_reason),
            source: self.clean(&reply.source),
            trust: self.clean(reply.trust_level.as_deref().unwrap_or_default()),
            counts: [
                count("critical"),
                count("high"),
                count("medium"),
                count("low"),
            ],
            findings,
        })
    }
    fn finding(&self, finding: &Value) -> Finding {
        Finding {
            severity: self.clean(text(finding, "severity")),
            category: self.clean(text(finding, "category")),
            file: self.clean(&hide_paths(text(finding, "file"))),
            line: finding["line"].as_u64().unwrap_or(0),
            description: self.clean(text(finding, "description")),
        }
    }
    async fn detail(
        &self,
        profile: &str,
        tab: CapTab,
        key: &str,
        path: Option<&SkillPath>,
    ) -> Result<String, CapError> {
        match tab {
            CapTab::Skills => {
                let path = path.map(|path| path.0.as_str());
                let text = api::skill_content_at(&self.rest(profile)?, profile, key, path)
                    .await
                    .map_err(|e| self.rest_error(e))?;
                Ok(self.content(&text))
            }
            CapTab::Hub => self.preview(profile, key).await,
            // The execution of the effect answers with typed rows instead.
            CapTab::Toolsets | CapTab::Plugins => Ok(String::new()),
        }
    }
    async fn lookup(&self, profile: &str, name: String) -> Result<PluginLookup, CapError> {
        self.check_profile(profile)?;
        let value = self
            .call::<LookupCall>(
                PluginCatalogLookupParams {
                    name,
                    profile: Some(profile.to_owned()),
                },
                20,
            )
            .await?;
        Ok(match value["status"].as_str() {
            Some("found") => PluginLookup::Found {
                name: self.clean(text(&value["entry"], "name")),
                repository: self.clean(text(&value["entry"], "repo")),
                sha: value["entry"]["sha"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| self.clean(s)),
            },
            Some("unknown") => PluginLookup::Unknown,
            Some("invalid_name") => PluginLookup::InvalidName,
            Some("unavailable") => PluginLookup::Unavailable,
            _ => return Err(CapError::BadResult),
        })
    }
    async fn catalog(&self, profile: &str) -> Result<Vec<CatalogEntry>, CapError> {
        let reply = api::plugin_catalog(&self.rest(profile)?)
            .await
            .map_err(|e| self.rest_error(e))?;
        Ok(reply
            .entries
            .into_iter()
            .map(|v| CatalogEntry {
                name: self.clean(text(&v, "name")),
                title: self.clean(text(&v, "title")),
                description: self.clean(text(&v, "description")),
                tier: self.clean(text(&v, "tier")),
                sha_short: self.clean(text(&v, "sha_short")),
                installed: v["installed"].as_bool().unwrap_or(false),
            })
            .collect())
    }
    pub async fn apply(&self, profile: &str, change: CapabilityChange) -> ChangeOutcome {
        let (tab, key, enabled) = match &change {
            CapabilityChange::Skill { name, enabled } => (CapTab::Skills, name, *enabled),
            CapabilityChange::Toolset { name, enabled } => (CapTab::Toolsets, name, *enabled),
            CapabilityChange::Plugin { key, enabled } => (CapTab::Plugins, key, *enabled),
        };
        let before = match self.load(profile, tab).await {
            Ok(data) => data,
            Err(e) => {
                return if lost(&e) {
                    ChangeOutcome::Unknown
                } else {
                    ChangeOutcome::Refused(self.error_text(&e, profile, tab))
                };
            }
        };
        let state = match current(&before, key) {
            Some(Ok(state)) => state,
            Some(Err(name)) => {
                return ChangeOutcome::Refused(format_text(
                    CapText::ReadOnly,
                    &TextArgs {
                        name: self.clean(&name),
                        ..Default::default()
                    },
                ));
            }
            None => {
                return ChangeOutcome::Refused(format!(
                    "{} is not listed in profile {}.",
                    self.clean(key),
                    self.clean(profile)
                ));
            }
        };
        if state == enabled {
            return ChangeOutcome::Unchanged;
        }
        let receipt = match self.toggle(profile, change.clone()).await {
            Ok(r) => r,
            Err(e) => {
                return if unknown(&e) {
                    ChangeOutcome::Unknown
                } else {
                    ChangeOutcome::Refused(self.error_text(&e, profile, tab))
                };
            }
        };
        if receipt.unchanged {
            return ChangeOutcome::Unchanged;
        }
        let after = if let Some(plugin) = receipt.plugin {
            CapData::Plugins(vec![plugin])
        } else {
            match self.load(profile, tab).await {
                Ok(data) => data,
                Err(_) => return ChangeOutcome::Unknown,
            }
        };
        if current(&after, key) == Some(Ok(enabled)) {
            ChangeOutcome::Applied
        } else {
            ChangeOutcome::ReadBackMismatch
        }
    }
    pub fn read_error_text(&self, error: &CapError, tab: CapTab, profile: &str) -> String {
        if matches!(
            error,
            CapError::Timeout { sent: true }
                | CapError::Dropped { sent: true }
                | CapError::TimedOut
                | CapError::Unknown
        ) {
            return format_text(
                if tab == CapTab::Hub {
                    CapText::HubUnavailable
                } else {
                    CapText::ReadTimeout
                },
                &TextArgs::default(),
            );
        }
        if tab == CapTab::Hub
            && matches!(
                error,
                CapError::Server { .. } | CapError::Rpc { code: 5024, .. }
            )
        {
            return format_text(CapText::HubUnavailable, &TextArgs::default());
        }
        self.error_text(error, profile, tab)
    }
    fn error_text(&self, error: &CapError, profile: &str, tab: CapTab) -> String {
        let args = TextArgs {
            profile: self.clean(profile),
            tab,
            ..Default::default()
        };
        let kind = match error {
            CapError::Forbidden { .. } | CapError::Rpc { code: 4064, .. } => {
                CapText::ProfileUnavailable
            }
            CapError::Rpc {
                code: 4001,
                reason: Some(reason),
                ..
            } if reason == "profile_mismatch" => CapText::ProfileUnavailable,
            CapError::Connect
            | CapError::Ticket
            | CapError::NotLoopback
            | CapError::TlsNotSupported
            | CapError::Timeout { sent: false }
            | CapError::Dropped { sent: false }
            | CapError::NotConnected
            | CapError::Encode
            | CapError::InvalidTimeout => CapText::Unreachable,
            CapError::Unauthorized => CapText::Unauthorized,
            CapError::Rpc { code: -32601, .. } => {
                return format_text(
                    CapText::Unsupported,
                    &TextArgs {
                        key: if matches!(tab, CapTab::Skills | CapTab::Hub) {
                            "skills.manage"
                        } else {
                            "plugins.manage"
                        }
                        .into(),
                        ..args
                    },
                );
            }
            CapError::NotFound { route } => {
                return format_text(
                    CapText::Unsupported,
                    &TextArgs {
                        key: self.clean(route),
                        ..args
                    },
                );
            }
            _ => {
                let detail = match error {
                    CapError::Rpc {
                        code: 4001,
                        reason: Some(reason),
                        ..
                    } => reason.clone(),
                    CapError::Rpc { message, .. } => message.clone(),
                    CapError::Refused { status, detail } => {
                        detail.clone().unwrap_or_else(|| format!("HTTP {status}"))
                    }
                    CapError::Server { status } => format!("HTTP {status}"),
                    _ => "unreadable reply".into(),
                };
                return format_text(
                    CapText::Refused,
                    &TextArgs {
                        message: self.clean(&detail),
                        ..args
                    },
                );
            }
        };
        format_text(kind, &args)
    }
    fn rest_error(&self, error: RestError) -> CapError {
        match error {
            RestError::NotLoopback => CapError::NotLoopback,
            RestError::TlsNotSupported => CapError::TlsNotSupported,
            RestError::Ticket(_) => CapError::Ticket,
            RestError::Connect(_) => CapError::Connect,
            RestError::Timeout { sent } => CapError::Timeout { sent },
            RestError::Dropped { sent } => CapError::Dropped { sent },
            RestError::Unauthorized => CapError::Unauthorized,
            RestError::Forbidden { detail } => CapError::Forbidden {
                detail: self.clean(&detail),
            },
            RestError::NotFound { route } => CapError::NotFound {
                route: self.clean(&route),
            },
            RestError::Refused { status, detail } => CapError::Refused {
                status,
                detail: detail.map(|s| self.clean(&s)),
            },
            RestError::Server { status } => CapError::Server { status },
            RestError::BodyTooLarge => CapError::BodyTooLarge,
            RestError::BadBody(_) => CapError::BadBody,
        }
    }
    fn call_error(&self, error: CallError) -> CapError {
        match error {
            CallError::NotConnected => CapError::NotConnected,
            CallError::Encode => CapError::Encode,
            CallError::InvalidTimeout => CapError::InvalidTimeout,
            CallError::TimedOut { .. } => CapError::TimedOut,
            CallError::Unknown { .. } => CapError::Unknown,
            CallError::BadResult { .. } => CapError::BadResult,
            CallError::Rpc(error) => CapError::Rpc {
                code: error.code,
                message: self.clean(&error.message),
                reason: error.reason.map(|s| self.clean(&s)),
                log: error
                    .data
                    .as_ref()
                    .and_then(|v| v["log"].as_str())
                    .map(|s| self.content(s)),
            },
        }
    }
    fn clean(&self, text: &str) -> String {
        clean_summary(&redact_paths(text, &self.hermes_home, &self.user_home))
    }
    fn content(&self, text: &str) -> String {
        let redacted = redact_paths(text, &self.hermes_home, &self.user_home);
        let normalized = redacted.replace("\r\n", "\n");
        api::cap_content(
            &normalized
                .split('\n')
                .map(talaria_core::text::sanitize)
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }
    fn clean_json(&self, value: &mut Value, key: &str) {
        match value {
            Value::Object(object) => {
                object.remove("path");
                object.remove("install_dir");
                object.remove("after_install_path");
                if object.get("type").and_then(Value::as_str) == Some("secret") {
                    object.remove("value");
                    object.remove("default");
                }
                for (key, value) in object {
                    self.clean_json(value, key);
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.clean_json(item, key);
                }
            }
            Value::String(text)
                if !matches!(
                    key,
                    "name"
                        | "key"
                        | "identifier"
                        | "source"
                        | "status"
                        | "provenance"
                        | "category"
                        | "platform"
                        | "folder"
                ) =>
            {
                *text = self.clean(text)
            }
            _ => {}
        }
    }
}
/// The last part of a folder at the gateway, which can be a computer with another separator.
fn folder(path: &str) -> Option<String> {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}
fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}
fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}
fn unknown(error: &CapError) -> bool {
    matches!(
        error,
        CapError::Timeout { sent: true }
            | CapError::Dropped { sent: true }
            | CapError::TimedOut
            | CapError::Unknown
            | CapError::BadBody
            | CapError::BodyTooLarge
            | CapError::BadResult
    )
}
fn lost(error: &CapError) -> bool {
    matches!(
        error,
        CapError::Timeout { sent: true }
            | CapError::Dropped { sent: true }
            | CapError::TimedOut
            | CapError::Unknown
    )
}
fn current(data: &CapData, key: &str) -> Option<Result<bool, String>> {
    match data {
        CapData::Skills(rows) => rows.iter().find(|r| r.name == key).map(|r| Ok(r.enabled)),
        CapData::Toolsets(rows) => rows.iter().find(|r| r.name == key).map(|r| Ok(r.enabled)),
        CapData::Plugins(rows) => rows
            .iter()
            .find(|r| r.key.as_deref() == Some(key))
            .or_else(|| rows.iter().find(|r| r.key.is_none() && r.name == key))
            .map(|r| match r.status {
                PluginStatus::Enabled if r.key.is_some() => Ok(true),
                PluginStatus::Disabled | PluginStatus::NotEnabled if r.key.is_some() => Ok(false),
                _ => Err(r.name.clone()),
            }),
        CapData::Hub(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn descriptions_fold_before_display_escaping_and_documents_keep_line_breaks() {
        let (parts, _peer) = crate::app::test_peer::Peer::pair().await;
        let (client, _inbound) = Client::start(parts);
        let service = CapabilitiesService::new(
            None,
            vec![],
            std::sync::Arc::new(|_| unreachable!()),
            client,
            "/fixture/hermes".into(),
            "/fixture".into(),
        );
        let data = service
            .data(
                CapTab::Skills,
                json!([{
                    "name": "guide", "enabled": true, "usage": 0, "provenance": "hub",
                    "description": "keyboard, \r\n  scroll\n/fixture/hermes\x07\u{202e}\n"
                }]),
            )
            .unwrap();
        let CapData::Skills(rows) = data else {
            panic!("expected skills")
        };
        assert_eq!(
            rows[0].description,
            "keyboard, scroll $HERMES_HOME␇‹U+202E›"
        );
        assert_eq!(
            service.content("---\r\nversion: 1\r\n---\r\n# Hi\x1b\u{2067}\r\n"),
            "---\nversion: 1\n---\n# Hi␛‹U+2067›\n"
        );
    }

    #[test]
    fn mutation_key_takes_precedence_over_a_read_only_display_name() {
        let data = CapData::from_json(
            CapTab::Plugins,
            &json!({ "plugins": [
            { "name": "fixture-key", "status": "enabled" },
            { "name": "fixture-plugin", "key": "fixture-key", "status": "disabled" }
        ] }),
        )
        .unwrap();
        assert_eq!(current(&data, "fixture-key"), Some(Ok(false)));
    }
}
