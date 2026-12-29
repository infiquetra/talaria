//! Calls behind the approval mode and saved rules reducers.
//!
//! Reads and writes the profile's approval mode and a session's bypass through
//! the config read and write verbs. Every call carries an explicit word, never
//! asks Hermes to toggle, and never names a profile. Saved rules use the local
//! dashboard with a ticket scoped to the reviewed profile.

use std::sync::Arc;
use std::time::Duration;

use hermes_client::channel::Client;
use hermes_client::{CallError, CallOptions};
use hermes_contract::methods::canonical::{config_get, config_set};
use hermes_contract::schemas::{CanonicalConfigSetParams, ConfigGetParams, ConfigSetResult, Value};
use serde_json::Value as Json;
use talaria_core::permissions::permission_rules::{
    Lists, RulesEffect, RulesReply, Unavailable, WriteOutcome,
};
use talaria_core::permissions::{ApprovalMode, CallFailure, PermissionsEffect, PermissionsInput};
use talaria_core::settings::FailReason;
use tokio::sync::OnceCell;

use crate::appearance::gateway_line;
use crate::local_hermes::LocalHermes;
use crate::settings::SettingsService;

/// How long one permissions call waits for Hermes.
const CALL_TIMEOUT: Duration = Duration::from_secs(10);

/// The key of the profile's approval mode.
const MODE_KEY: &str = "approvals.mode";

/// The key of a session's approval bypass.
const BYPASS_KEY: &str = "yolo";

/// Runs the permissions reducer's read and write effects.
pub struct PermissionsService {
    client: Arc<Client>,
    local: Option<LocalHermes>,
    settings: OnceCell<Arc<SettingsService>>,
}

impl PermissionsService {
    /// A service that calls through the given connection.
    pub fn new(client: Arc<Client>) -> PermissionsService {
        PermissionsService {
            client,
            local: None,
            settings: OnceCell::new(),
        }
    }

    /// The saved rules are read and written through `local`.
    pub(crate) fn with_local(mut self, local: LocalHermes) -> Self {
        self.local = Some(local);
        self
    }

    #[must_use]
    pub fn with_settings(mut self, settings: Arc<SettingsService>) -> Self {
        self.settings = OnceCell::from(settings);
        self
    }

    /// Performs one effect and returns the input its reply feeds back, if any.
    pub async fn execute(&self, effect: PermissionsEffect) -> Option<PermissionsInput> {
        match effect {
            PermissionsEffect::Rules(request) => {
                Some(PermissionsInput::Rules(self.rules(request).await))
            }
            PermissionsEffect::ReadProfileMode { generation } => {
                let result = self.read_mode().await;
                Some(PermissionsInput::ProfileModeRead { generation, result })
            }
            PermissionsEffect::ReadSessionOff {
                session_id,
                generation,
            } => {
                let result = self.read_bypass(&session_id).await;
                Some(PermissionsInput::SessionOffRead {
                    session_id,
                    generation,
                    result,
                })
            }
            PermissionsEffect::SetSessionOff {
                session_id,
                generation,
                off,
            } => {
                let result = self.write_bypass(&session_id, off).await;
                Some(PermissionsInput::SessionOffSet {
                    session_id,
                    generation,
                    sent: off,
                    result,
                })
            }
            PermissionsEffect::SetProfileMode { generation, mode } => {
                let result = self.write_mode(mode).await;
                Some(PermissionsInput::ProfileModeSet {
                    generation,
                    sent: mode,
                    result,
                })
            }
            PermissionsEffect::Notice { .. } | PermissionsEffect::Redraw => None,
        }
    }

    async fn rules(&self, request: RulesEffect) -> RulesReply {
        // Discover once per local connection, only when the person opens the view.
        let settings = self
            .settings
            .get_or_try_init(|| async {
                let local = self.local.as_ref().ok_or(())?;
                crate::settings::discover_service(local).await.ok_or(())
            })
            .await;
        let Ok(settings) = settings else {
            return request.unavailable();
        };
        match request {
            RulesEffect::Read(scope) => {
                let result = read_rules(settings, &scope.profile).await;
                RulesReply::Read(scope, result)
            }
            RulesEffect::Write(scope, kept) => {
                let raw: Vec<_> = kept.iter().map(|rule| rule.raw()).collect();
                let patch = serde_json::json!({"command_allowlist": raw});
                let outcome = match settings.write_profile_config(&scope.profile, &patch).await {
                    Ok(()) => WriteOutcome::Accepted,
                    Err(FailReason::Unauthorized) => WriteOutcome::Refused("unauthorized"),
                    Err(FailReason::Http { status: 403 }) => WriteOutcome::Refused("forbidden"),
                    Err(FailReason::NotFound { .. }) => WriteOutcome::Refused("route missing"),
                    Err(FailReason::Http { status: 400..=499 }) => {
                        WriteOutcome::Refused("invalid request")
                    }
                    Err(FailReason::Http { .. }) => WriteOutcome::Refused("server error"),
                    Err(FailReason::Timeout { .. } | FailReason::Dropped | FailReason::BadData) => {
                        WriteOutcome::Unconfirmed
                    }
                    Err(_) => WriteOutcome::NotSent,
                };
                // Even a missing reply can follow a successful write. Observe once, never retry.
                let current = read_rules(settings, &scope.profile).await.ok();
                RulesReply::Written(scope, outcome, current)
            }
        }
    }

    /// Maps one call error to the failure the reducer handles.
    pub fn classify(&self, error: &CallError) -> CallFailure {
        match error {
            CallError::NotConnected | CallError::Encode | CallError::InvalidTimeout => {
                CallFailure::NotSent
            }
            CallError::Rpc(rpc) => {
                let detail = (rpc.reason.as_deref() == Some("permission_denied"))
                    .then(|| gateway_line(rpc, "detail"))
                    .flatten();
                match detail {
                    Some(detail) => CallFailure::RefusedBecause {
                        field: gateway_line(rpc, "field"),
                        detail,
                    },
                    None => CallFailure::Refused {
                        reason: rpc.reason.clone().unwrap_or_default(),
                        rpc_code: rpc.code,
                        message: rpc.message.clone(),
                    },
                }
            }
            CallError::BadResult { .. } => CallFailure::Unreadable,
            CallError::TimedOut { .. } | CallError::Unknown { .. } => CallFailure::Unknown,
        }
    }

    async fn read_mode(&self) -> Result<ApprovalMode, CallFailure> {
        let reply = self
            .client
            .call_with::<config_get::Marker>(get_params(MODE_KEY, None), options())
            .await
            .map_err(|error| self.classify(&error))?;
        word_of(&reply.value)
            .and_then(ApprovalMode::parse)
            .ok_or(CallFailure::Unreadable)
    }

    async fn read_bypass(&self, session_id: &str) -> Result<bool, CallFailure> {
        let reply = self
            .client
            .call_with::<config_get::Marker>(get_params(BYPASS_KEY, Some(session_id)), options())
            .await
            .map_err(|error| self.classify(&error))?;
        word_of(&reply.value)
            .and_then(parse_bypass)
            .ok_or(CallFailure::Unreadable)
    }

    async fn write_bypass(&self, session_id: &str, off: bool) -> Result<bool, CallFailure> {
        let word = if off { "1" } else { "0" };
        let reply = self.set(BYPASS_KEY, Some(session_id), word).await?;
        word_of(&reply.value)
            .and_then(parse_bypass)
            .ok_or(CallFailure::Unreadable)
    }

    async fn write_mode(&self, mode: ApprovalMode) -> Result<ApprovalMode, CallFailure> {
        let reply = self.set(MODE_KEY, None, mode.as_wire()).await?;
        word_of(&reply.value)
            .and_then(ApprovalMode::parse)
            .ok_or(CallFailure::Unreadable)
    }

    async fn set(
        &self,
        key: &str,
        session_id: Option<&str>,
        word: &str,
    ) -> Result<ConfigSetResult, CallFailure> {
        let params = CanonicalConfigSetParams {
            confirm_expensive_model: None,
            key: key.to_owned(),
            profile: None,
            scope: None,
            session_id: session_id.map(str::to_owned),
            value: Json::String(word.to_owned()),
        };
        self.client
            .call_with::<config_set::Marker>(params, options())
            .await
            .map_err(|error| self.classify(&error))
    }
}

async fn read_rules(settings: &SettingsService, profile: &str) -> Result<Lists, Unavailable> {
    match settings.effective_config(profile).await {
        Ok(config) => Lists::parse(&config),
        Err(FailReason::NotFound { .. }) => Err(Unavailable::Routes),
        Err(_) => Err(Unavailable::Read),
    }
}

fn options() -> CallOptions {
    CallOptions {
        timeout: Some(CALL_TIMEOUT),
    }
}

fn get_params(key: &str, session_id: Option<&str>) -> ConfigGetParams {
    ConfigGetParams {
        cwd: None,
        key: key.to_owned(),
        profile: None,
        session_id: session_id.map(str::to_owned),
    }
}

/// The bypass words Hermes documents; anything else is not a reading.
fn parse_bypass(word: &str) -> Option<bool> {
    match word {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// The result's value when Hermes sent a word; a boolean or nothing is not a word.
fn word_of(value: &Value) -> Option<&str> {
    match value {
        Value::String(word) => Some(word),
        Value::Boolean(_) | Value::Null => None,
    }
}
