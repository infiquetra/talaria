//! Model catalogue calls, saved defaults at launch, and the effort write.

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use hermes_client::{CallError, CallOptions, Client};
use hermes_contract::{
    methods::{
        canonical::{config_get, config_set},
        legacy::model_options,
    },
    schemas::{CanonicalConfigSetParams, ConfigGetParams, ModelOptionsParams, ModelOptionsResult},
};
use rustix::fs::{Mode, OFlags, open};
use serde::Deserialize;
use serde_json::Value;
use talaria_core::context::usage::ProviderQuota;
use talaria_core::models::{
    CatalogMetadata, ModelMetadata, ModelsEffect, ModelsInput, SavedChange, SavedCheck,
    SavedDefault, SavedModels, StaleReason, check_saved_default, notice_not_offered, notice_stale,
    notice_t20,
};
use talaria_core::profiles::names::is_profile_slug;

use crate::context::usage_text;
use crate::launch::{NewSession, SessionRequest, StartMode, new_request_id, plain};
use crate::models_file::SavedModelsFile;
use crate::mutation::{MutationClient, call_outcome};
use crate::sessions::{OpenError, OpenedSession, SessionService};

/// Runs one model effect against the gateway or the saved file.
pub struct ModelService {
    client: Client,
    mutation: MutationClient,
    models_path: PathBuf,
    local_cache: Option<PathBuf>,
    /// Changes a failed write left behind. The next write replays them first.
    unsaved: Arc<Mutex<Vec<SavedChange>>>,
}

impl ModelService {
    #[cfg(test)]
    pub(crate) fn local_cache(&self) -> Option<&Path> {
        self.local_cache.as_deref()
    }

    pub fn new(
        client: Client,
        models_path: impl Into<PathBuf>,
        hermes_home: &Path,
        remote_gateway: bool,
        profile: &str,
    ) -> Self {
        let mutation = MutationClient::new(client.clone());
        let local_cache =
            (!remote_gateway && !hermes_home.as_os_str().is_empty() && is_profile_slug(profile))
                .then(|| {
                    let named = Path::new("profiles").join(profile);
                    if profile == "default" || hermes_home.ends_with(&named) {
                        hermes_home.to_owned()
                    } else {
                        hermes_home.join(named)
                    }
                });
        Self {
            client,
            mutation,
            models_path: models_path.into(),
            local_cache,
            unsaved: Arc::default(),
        }
    }

    /// The saved choices as they are in the file now.
    pub async fn read_saved(&self) -> Result<SavedModels, String> {
        let path = self.models_path.clone();
        tokio::task::spawn_blocking(move || SavedModels::read(&path))
            .await
            .unwrap_or_else(|_| Err("the file reader stopped".into()))
    }

    pub async fn execute(&self, effect: ModelsEffect) -> Vec<ModelsInput> {
        let input = match effect {
            ModelsEffect::LoadOptions {
                session_id,
                refresh,
            } => match load_options(&self.client, Some(session_id.clone()), true, refresh).await {
                Ok((result, raw)) => {
                    // Read after the reply so a refresh sees the files Hermes just wrote.
                    let metadata = match self.local_cache.clone() {
                        Some(home) => {
                            tokio::task::spawn_blocking(move || catalog_metadata(&raw, Some(&home)))
                                .await
                                .unwrap_or_default()
                        }
                        None => catalog_metadata(&raw, None),
                    };
                    ModelsInput::OptionsLoaded {
                        session_id,
                        result,
                        metadata,
                    }
                }
                Err(error) => ModelsInput::OptionsFailed {
                    session_id,
                    unknown_method: unknown_method(&error),
                    reason: error.to_string(),
                },
            },
            ModelsEffect::ReadEffort { session_id } => {
                let params = ConfigGetParams {
                    session_id: Some(session_id.clone()),
                    key: "reasoning".into(),
                    cwd: None,
                    profile: None,
                };
                match self.client.call::<config_get::Marker>(params).await {
                    Ok(result) => ModelsInput::EffortRead {
                        session_id,
                        value: match result.value {
                            hermes_contract::schemas::Value::String(text) => Some(text),
                            hermes_contract::schemas::Value::Boolean(_)
                            | hermes_contract::schemas::Value::Null => None,
                        },
                    },
                    Err(error) => ModelsInput::EffortReadFailed {
                        session_id,
                        unknown_method: unknown_method(&error),
                        reason: error.to_string(),
                    },
                }
            }
            ModelsEffect::Mutate(request) => {
                let outcome = self.mutation.send(&request).await;
                ModelsInput::MutationReturned { request, outcome }
            }
            ModelsEffect::SetEffort { session_id, level } => {
                let params = CanonicalConfigSetParams {
                    session_id: Some(session_id.clone()),
                    key: "reasoning".into(),
                    value: level.map_or("reset", |level| level.as_wire()).into(),
                    confirm_expensive_model: None,
                    profile: None,
                    scope: None,
                };
                let outcome = self
                    .client
                    .call::<config_set::Marker>(params)
                    .await
                    .map(|_| ())
                    .map_err(call_outcome);
                ModelsInput::EffortSetReturned {
                    session_id,
                    level,
                    outcome,
                }
            }
            // The file gets the changes, never this client's copy of the whole file: another
            // client may have saved choices since this one read it.
            ModelsEffect::SaveFile(_, changes) => {
                let path = self.models_path.clone();
                let unsaved = Arc::clone(&self.unsaved);
                let write = move || {
                    let mut waiting = unsaved.lock().unwrap_or_else(PoisonError::into_inner);
                    waiting.extend(changes);
                    SavedModels::update(&path, &waiting).map(|_| waiting.clear())
                };
                match tokio::task::spawn_blocking(write).await {
                    Ok(Ok(())) => ModelsInput::FileSaved,
                    Ok(Err(reason)) => ModelsInput::FileFailed { reason },
                    Err(_) => ModelsInput::FileFailed {
                        reason: "the file writer stopped".into(),
                    },
                }
            }
            ModelsEffect::OpenOverlay
            | ModelsEffect::CloseOverlay
            | ModelsEffect::OpenProviders { .. }
            | ModelsEffect::Notice { .. } => {
                return Vec::new();
            }
        };
        vec![input]
    }
}

fn unknown_method(error: &CallError) -> bool {
    matches!(error, CallError::Rpc(error) if error.code == -32601)
}

/// Decode the contract and retain the same reply for additive provider fields (including usage).
pub(crate) async fn load_options(
    client: &Client,
    session_id: Option<String>,
    include_unconfigured: bool,
    refresh: bool,
) -> Result<(ModelOptionsResult, Value), CallError> {
    load_options_with(
        client,
        session_id,
        include_unconfigured,
        refresh,
        CallOptions::default(),
    )
    .await
}

pub(crate) async fn load_options_with(
    client: &Client,
    session_id: Option<String>,
    include_unconfigured: bool,
    refresh: bool,
    options: CallOptions,
) -> Result<(ModelOptionsResult, Value), CallError> {
    let params = serde_json::to_value(ModelOptionsParams {
        picker_usage: false,
        explicit_only: true,
        include_unconfigured,
        refresh,
        profile: None,
        session_id,
    })
    .map_err(|_| CallError::Encode)?;
    let raw = client
        .call_raw(model_options::NAME, params, options)
        .await?;
    let result = ModelOptionsResult::deserialize(&raw).map_err(|_| CallError::BadResult {
        method: model_options::NAME.into(),
        reason: "result did not decode",
    })?;
    Ok((result, raw))
}

/// Select by the session's provider, never by a model name shared across providers.
pub(crate) fn provider_quota(
    (options, raw): (ModelOptionsResult, Value),
    provider: Option<&str>,
    model: Option<&str>,
    nous_route: Option<bool>,
) -> ProviderQuota {
    let Some(slug) = provider
        .filter(|p| !p.is_empty())
        .or((nous_route == Some(true)).then_some("nous"))
    else {
        return ProviderQuota::default();
    };
    let mut rows = options.providers;
    let Some(index) = rows
        .iter()
        .position(|row| usage_text(&row.slug) == slug)
        .or_else(|| {
            rows.iter().position(|row| {
                row.aliases
                    .iter()
                    .flatten()
                    .any(|alias| usage_text(alias) == slug)
            })
        })
    else {
        return ProviderQuota::default();
    };
    let row = rows.swap_remove(index);
    if usage_text(&row.slug) == "nous"
        && (nous_route == Some(false) || (nous_route.is_none() && slug != "nous"))
    {
        return ProviderQuota::default();
    }
    let active = usage_text(&options.model);
    let model = model
        .or_else(|| (usage_text(&options.provider) == slug).then(|| active.trim()))
        .unwrap_or_default();
    let mut plan_usage = row.plan_usage;
    if let Some(plan) = &mut plan_usage {
        plan.kind = usage_text(&plan.kind);
        plan.plan = plan.plan.as_deref().map(usage_text);
        plan.paused_reason = plan.paused_reason.as_deref().map(usage_text);
        for id in plan
            .subscription_model_ids
            .iter_mut()
            .chain(&mut plan.featured_model_ids)
        {
            *id = usage_text(id);
        }
        for gauge in &mut plan.gauges {
            gauge.label = usage_text(&gauge.label);
            gauge.title = usage_text(&gauge.title);
            gauge.scope = usage_text(&gauge.scope);
            gauge.style = usage_text(&gauge.style);
        }
    }
    let model_rate = if plan_usage
        .as_ref()
        .is_some_and(|plan| plan.subscription_model_ids.iter().any(|id| id == model))
    {
        Some("Included in subscription".into())
    } else if row
        .usage_free_models
        .iter()
        .flatten()
        .any(|id| usage_text(id) == model)
    {
        Some("Free · no plan usage".into())
    } else {
        row.usage_multipliers
            .into_iter()
            .flatten()
            .find(|(id, multiplier)| {
                usage_text(id) == model && multiplier.is_finite() && *multiplier > 0.0
            })
            .map(|(_, rate)| {
                let basis = [row.usage_basis_name, row.usage_basis]
                    .into_iter()
                    .flatten()
                    .map(|name| usage_text(&name))
                    .find(|name| !name.trim().is_empty());
                match basis {
                    Some(name) => format!("{rate}× (1× is {name})"),
                    None => format!("{rate}×"),
                }
            })
    };
    let mut usage = row.usage.unwrap_or_default();
    let clean_window = |window: &mut hermes_contract::schemas::ProviderUsageWindow| {
        window.label = usage_text(&window.label);
        window.resets_at = window.resets_at.as_deref().map(usage_text);
    };
    usage.windows.iter_mut().for_each(clean_window);
    for account in usage.accounts.iter_mut().flatten() {
        account.id = usage_text(&account.id);
        account.label = usage_text(&account.label);
        account.resets_at = account.resets_at.as_deref().map(usage_text);
        account.windows.iter_mut().for_each(clean_window);
    }
    let extra = &raw["providers"][index]["usage"];
    let persistent = extra["display_mode"] == "persistent";
    let precision = extra["precision"]
        .as_u64()
        .filter(|&n| n <= 1)
        .map(|n| n as u8)
        .or(persistent.then_some(1));
    let shares = extra["model_shares"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|share| {
            let id = usage_text(share["model_id"].as_str()?);
            let percent = share["percent"].as_f64()?;
            (!id.trim().is_empty() && percent > 0.0 && percent <= 100.0).then_some((id, percent))
        })
        .collect();
    ProviderQuota {
        usage,
        plan_usage,
        model_rate,
        precision,
        shares,
        summary_label: field(extra, &["summary_label"]).map(usage_text),
    }
}

/// The caches are optional snapshots. A file that changes while being read is a miss.
fn read_cache(path: &Path) -> Option<Value> {
    const MAX_BYTES: u64 = 16 * 1024 * 1024;
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let mut file = File::from(open(path, flags, Mode::empty()).ok()?);
    let before = file.metadata().ok()?;
    if !before.is_file() || before.len() > MAX_BYTES {
        return None;
    }
    // Read exactly the checked length, even if the writer grows the file.
    let mut bytes = vec![0; usize::try_from(before.len()).ok()?];
    file.read_exact(&mut bytes).ok()?;
    let after = file.metadata().ok()?;
    if after.len() != before.len() || after.modified().ok()? != before.modified().ok()? {
        return None;
    }
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()
}

/// Non-identity entries from Hermes's PROVIDER_TO_MODELS_DEV in agent/models_dev.py.
/// Model IDs alone do not identify a provider.
fn models_dev_alias(slug: &str) -> Option<&'static str> {
    Some(match slug {
        "novita" => "novita-ai",
        "openai-api" | "openai-codex" => "openai",
        "kimi" | "kimi-coding" | "kimi-coding-cn" | "moonshot" => "kimi-for-coding",
        "minimax-oauth" => "minimax",
        "qwen-oauth" => "alibaba",
        "ai-gateway" => "vercel",
        "opencode-zen" => "opencode",
        "kilocode" => "kilo",
        "fireworks" => "fireworks-ai",
        "gemini" => "google",
        "xai-oauth" => "xai",
        "meta-ai" => "meta",
        _ => return None,
    })
}

fn catalog_metadata(raw: &Value, home: Option<&Path>) -> CatalogMetadata {
    let cache = |name: &str| {
        home.and_then(|home| read_cache(&home.join(name)))
            .unwrap_or_default()
    };
    let registry = cache("models_dev_cache.json");
    let providers = cache("provider_models_cache.json");
    let mut metadata = CatalogMetadata::new();
    for provider in raw["providers"].as_array().into_iter().flatten() {
        let Some(slug) = provider["slug"].as_str() else {
            continue;
        };
        let direct = &registry[slug]["models"];
        let alias = models_dev_alias(slug).map(|key| &registry[key]["models"]);
        let cached = &providers[slug];
        // The stock cache lists string IDs. Only a retained /v1/models record has a
        // creation time. The provider's "at" time is when Hermes wrote the cache.
        let created: HashMap<_, _> = [&cached["models"], &cached["data"]]
            .into_iter()
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(|record| Some((record["id"].as_str()?, record["created"].as_i64()?)))
            .collect();
        for model in provider["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let timestamp = created
                .get(model)
                .copied()
                .or_else(|| cached["models"][model]["created"].as_i64());
            // Prefer the whole route-specific record, even if it has fewer fields.
            let record = direct
                .get(model)
                .or_else(|| alias?.get(model))
                .unwrap_or(&Value::Null);
            let info = model_metadata(provider, model, record, timestamp);
            if info != ModelMetadata::default() {
                metadata
                    .entry(slug.to_owned())
                    .or_default()
                    .insert(model.to_owned(), info);
            }
        }
    }
    metadata
}

fn field<'a>(row: &'a Value, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .find_map(|name| row[*name].as_str().map(str::trim).filter(|s| !s.is_empty()))
}

fn model_metadata(
    provider: &Value,
    model: &str,
    cached: &Value,
    created: Option<i64>,
) -> ModelMetadata {
    // Keep an explicit false from the gateway. Only missing facts can come from disk.
    let wire = [
        &provider["model_metadata"][model],
        &provider["catalog"][model],
        &provider["metadata"][model],
        &provider["capabilities"][model],
    ];
    let canonical = ["canonical", "canonical_model_id", "canonical_id"];
    let live_id = wire.iter().find_map(|row| field(row, &canonical));
    let same_build = !matches!((live_id, field(cached, &canonical)), (Some(a), Some(b)) if a != b);
    let sources = || wire.into_iter().chain(same_build.then_some(cached));
    let text = |names: &[&str]| {
        sources()
            .find_map(|row| field(row, names))
            .map(str::to_owned)
    };
    let capability = |key: &str| {
        sources()
            .find_map(|row| {
                let value = row.get(key).or_else(|| row["capabilities"].get(key))?;
                if key == "interleaved" && field(value, &["field"]).is_some() {
                    Some(true)
                } else {
                    value.as_bool()
                }
            })
            .unwrap_or(false)
    };
    let provider_created = sources()
        .find_map(|row| row["created"].as_i64())
        .or(created.filter(|_| same_build))
        .filter(|seconds| *seconds > 0)
        .and_then(|seconds| time::OffsetDateTime::from_unix_timestamp(seconds).ok())
        .map(|created| created.date().to_string());
    ModelMetadata {
        display_name: text(&["display_name", "name"]),
        canonical: text(&canonical),
        release_date: text(&["release_date"]),
        last_updated: text(&["last_updated"]),
        provider_created,
        family: text(&["family"]),
        description: text(&["description"]),
        tool_call: capability("tool_call"),
        attachment: capability("attachment"),
        structured_output: capability("structured_output"),
        interleaved: capability("interleaved"),
    }
}

/// Which command-line groups the person already set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlagsGiven {
    pub model_or_provider: bool,
    pub effort: bool,
}

/// The `session.create` parameter names `runtime.describe` offered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferedCreateKeys(pub BTreeSet<String>);

/// Which saved fields were copied onto the new session, and which the gateway does not offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedApplied {
    pub applied: Vec<&'static str>,
    pub dropped_not_offered: Vec<&'static str>,
}

/// Fill empty new-session fields from a saved default the stale check has already kept.
pub fn apply_saved_default(
    mut new: NewSession,
    saved: Option<&SavedDefault>,
    flags: FlagsGiven,
    offered: &OfferedCreateKeys,
) -> (NewSession, SavedApplied) {
    let mut applied = SavedApplied {
        applied: Vec::new(),
        dropped_not_offered: Vec::new(),
    };
    let Some(saved) = saved else {
        return (new, applied);
    };
    let fields = [
        (
            "model",
            !flags.model_or_provider,
            saved.model.clone(),
            &mut new.model,
        ),
        (
            "provider",
            !flags.model_or_provider,
            saved.provider.clone(),
            &mut new.provider,
        ),
        (
            "reasoning",
            !flags.effort,
            saved.effort.map(|effort| effort.as_wire().to_string()),
            &mut new.reasoning,
        ),
    ];
    for (key, enabled, value, destination) in fields {
        if enabled
            && destination.is_none()
            && let Some(value) = value
        {
            if offered.0.contains(key) {
                *destination = Some(value);
                applied.applied.push(key);
            } else {
                applied.dropped_not_offered.push(key);
            }
        }
    }
    (new, applied)
}

/// Resume and continue never read the saved file. A new session does.
pub fn saved_defaults_for_mode(mode: &StartMode) -> bool {
    matches!(mode, StartMode::New)
}

/// The launch step that checks the saved model, fills the create, and retries one refusal.
pub struct SavedLaunchOutcome {
    pub notices: Vec<String>,
    pub session_id: String,
}

pub async fn prepare_saved_launch(
    client: &Client,
    new: NewSession,
    saved: Option<&SavedDefault>,
    flags: FlagsGiven,
    offered: &OfferedCreateKeys,
) -> SavedLaunchOutcome {
    let service = SessionService::with_client("saved-launch", client.clone());
    match open_with_saved_default(&service, new, saved, flags, offered).await {
        Ok((opened, notices)) => SavedLaunchOutcome {
            notices,
            session_id: opened.session_id,
        },
        Err(_) => SavedLaunchOutcome {
            notices: vec!["The session could not be created.".into()],
            session_id: String::new(),
        },
    }
}

/// The shared preflight and create path for interactive and plain launches.
pub async fn open_with_saved_default(
    service: &SessionService,
    new: NewSession,
    saved: Option<&SavedDefault>,
    flags: FlagsGiven,
    offered: &OfferedCreateKeys,
) -> Result<(OpenedSession, Vec<String>), OpenError> {
    let mut notices = Vec::new();
    let mut kept = saved.cloned();
    if !flags.model_or_provider
        && let Some(saved) = kept.as_mut()
        && (saved.model.is_some() || saved.provider.is_some())
    {
        let options = match service.client() {
            Some(client) => load_options(client, None, false, false)
                .await
                .ok()
                .map(|(options, _)| options),
            None => None,
        };
        if let SavedCheck::DropModelAndProvider(why) = check_saved_default(saved, options.as_ref())
        {
            let why = match why {
                StaleReason::ProviderNotSetUp => "the provider is not set up",
                StaleReason::ModelNotListed => "the model is not listed",
                StaleReason::ListUnreadable => "the model list could not be read",
            };
            notices.push(notice_stale(
                &plain(saved.model.as_deref().unwrap_or_default()),
                &plain(saved.provider.as_deref().unwrap_or_default()),
                why,
            ));
            saved.model = None;
            saved.provider = None;
        }
    }
    let (mut new, applied) = apply_saved_default(new, kept.as_ref(), flags, offered);
    notices.extend(
        applied
            .dropped_not_offered
            .iter()
            .map(|key| notice_not_offered(key)),
    );
    match service.open_planned(SessionRequest::New(new.clone())).await {
        Ok(opened) => Ok((opened, notices)),
        Err(error)
            if !applied.applied.is_empty()
                && matches!(error, OpenError::Refused { .. } | OpenError::NotFound) =>
        {
            let reason = match &error {
                OpenError::Refused { reason } => reason.as_str(),
                OpenError::NotFound => "not_found",
                _ => return Err(error),
            };
            let what = saved_description(&new, &applied);
            for key in applied.applied {
                match key {
                    "model" => new.model = None,
                    "provider" => new.provider = None,
                    "reasoning" => new.reasoning = None,
                    _ => {}
                }
            }
            new.request_id = new_request_id();
            notices.push(notice_t20(&what, &plain(reason)));
            service
                .open_planned(SessionRequest::New(new))
                .await
                .map(|opened| (opened, notices))
        }
        Err(error) => Err(error),
    }
}

fn saved_description(new: &NewSession, applied: &SavedApplied) -> String {
    let mut parts = Vec::new();
    if applied.applied.contains(&"model") || applied.applied.contains(&"provider") {
        match (&new.model, &new.provider) {
            (Some(model), Some(provider)) => {
                parts.push(format!("{} on {}", plain(model), plain(provider)))
            }
            (Some(model), None) => parts.push(plain(model)),
            (None, Some(provider)) => parts.push(format!("provider {}", plain(provider))),
            (None, None) => {}
        }
    }
    if applied.applied.contains(&"reasoning")
        && let Some(reasoning) = &new.reasoning
    {
        parts.push(format!("effort {}", plain(reasoning)));
    }
    parts.join(", ")
}
