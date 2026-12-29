//! The ways that give a sub-agent its model: read, save, and look again after a save.

use hermes_client::delegation_api::{self as api, DelegationRouting, RouteEntry};
use hermes_client::{RestClient, RestError};
use serde_json::Value;
use talaria_core::model_roles::{
    ApplyReply, ApplyStep, Loaded, Read, RouteInFile, RouteList, RoutesInFile, RoutingSave,
    RoutingView, StoredRoute, WayView,
};

use super::{Arc, Duration, ModelRolesService, PoisonError, RolesError, RolesInput, Section};
use super::{raw_view, roles_error};

/// How long a gateway may be away before the page gives up, as after a change in /capabilities.
const AWAY: Duration = Duration::from_secs(30);
const PAUSE: Duration = Duration::from_millis(250);

/// The configuration and the ways, read together. What the file says about the routes goes
/// with the ways, and nothing of it stays with the configuration.
pub(super) async fn load_both(
    rest: &RestClient,
) -> (Result<Loaded, RestError>, Result<Loaded, RestError>) {
    let (config, ways) = tokio::join!(
        api::config_without_routes(rest),
        api::delegation_routing(rest)
    );
    let (config, file) = match config {
        Ok((config, file)) => (Ok(Loaded::Raw(raw_view(&config))), file),
        Err(error) => (Err(error), api::RoutesInFile::default()),
    };
    let ways = ways.map(|ways| Loaded::Routing(Box::new(view(ways, file))));
    (config, ways)
}

pub(super) async fn read_both(rest: &RestClient) -> [RolesInput; 2] {
    let (config, ways) = load_both(rest).await;
    let input = |read, result: Result<Loaded, RestError>| match result {
        Ok(loaded) => RolesInput::Loaded(loaded),
        Err(error) => RolesInput::LoadFailed {
            read,
            error: roles_error(&error, false, false),
        },
    };
    [input(Read::Raw, config), input(Read::Routing, ways)]
}

/// The look before a save, or after it. The one route for all can be saved without knowing
/// the ways, so a failed read of them goes along.
pub(super) async fn fetch(rest: &RestClient, read_back: bool) -> RolesInput {
    let section = Section::Subagents;
    let (config, ways) = load_both(rest).await;
    let reads = match (config, ways) {
        (Ok(config), Ok(ways)) => Ok(vec![config, ways]),
        (Ok(config), Err(error)) => Ok(vec![
            config,
            Loaded::NoRouting(roles_error(&error, false, false)),
        ]),
        (Err(error), _) => Err(roles_error(&error, false, false)),
    };
    match (reads, read_back) {
        (Ok(reads), true) => RolesInput::ReadBack { section, reads },
        (Ok(reads), false) => RolesInput::Fresh { section, reads },
        (Err(error), true) => RolesInput::ReadBackFailed { section, error },
        (Err(error), false) => RolesInput::FreshFailed { section, error },
    }
}

pub(super) async fn save(rest: &RestClient, save: &RoutingSave) -> RolesInput {
    let entries = |list: &RouteList| -> Vec<RouteEntry> {
        list.routes
            .iter()
            .map(|route| RouteEntry(route.0.clone()))
            .collect()
    };
    let default = |list: &RouteList| Some(list.default.clone()).filter(|name| !name.is_empty());
    let result = match save {
        RoutingSave::Named(list) => {
            api::save_named_routes(rest, &entries(list), default(list).as_deref()).await
        }
        RoutingSave::Profiles(list) => {
            api::save_profile_routes(rest, &entries(list), default(list).as_deref()).await
        }
        RoutingSave::Way(way) => api::select_delegation_way(rest, way).await,
    };
    let step = ApplyStep::Routing(save.part());
    match result {
        Ok(()) => RolesInput::Applied {
            step,
            reply: ApplyReply::Saved,
        },
        Err(error) => RolesInput::ApplyFailed {
            step,
            error: without_previews(roles_error(&error, true, false)),
        },
    }
}

/// Hermes shows a part of a key in its shortened form, and a refusal can repeat what was sent.
fn without_previews(error: RolesError) -> RolesError {
    let RolesError::Refused {
        status,
        detail: Some(detail),
    } = error
    else {
        return error;
    };
    let mut out = String::new();
    let mut rest = detail.as_str();
    while let Some(start) = rest.find("\u{ab}redacted") {
        out.push_str(&rest[..start]);
        out.push_str(talaria_core::model_roles::KEY_SET);
        rest = rest[start..]
            .split_once('\u{bb}')
            .map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    RolesError::Refused {
        status,
        detail: Some(out),
    }
}

fn list(entries: Vec<RouteEntry>, default: &Value) -> RouteList {
    RouteList {
        routes: entries
            .into_iter()
            .map(|entry| StoredRoute(entry.0))
            .collect(),
        default: default.as_str().unwrap_or_default().trim().to_owned(),
    }
}

fn view(ways: DelegationRouting, file: api::RoutesInFile) -> RoutingView {
    RoutingView {
        way: ways.configured,
        blocked: ways
            .blocked_reason
            .filter(|reason| !reason.trim().is_empty()),
        ways: ways
            .backends
            .into_iter()
            .map(|way| WayView {
                name: way.name,
                label: way.label,
                available: way.available,
                reason: way.reason,
            })
            .collect(),
        named: list(ways.model_map.options, &ways.model_map.default),
        profiles: list(ways.profile_routes.profiles, &ways.profile_routes.default),
        known_profiles: ways.profiles,
        file: RoutesInFile {
            routes: file
                .routes
                .into_iter()
                .map(|route| RouteInFile {
                    name: route.name,
                    references: route.references,
                    has_mixed_key: route.has_mixed_key,
                    has_odd_key: route.has_odd_key,
                })
                .collect(),
            strangers: file.strangers,
            profile_strangers: file.profile_strangers,
            extra: file.extra,
            profile_extra: file.profile_extra,
        },
    }
}

impl ModelRolesService {
    /// The look after a save. The gateway can be gone for a moment, and when it started again
    /// it can have another address, so it is looked for anew.
    pub(super) async fn routing_when_back(&self, rest: &RestClient) -> RolesInput {
        let end = tokio::time::Instant::now() + AWAY;
        let mut found: Option<Arc<RestClient>> = None;
        loop {
            let input = fetch(found.as_deref().unwrap_or(rest), true).await;
            let is_gone = matches!(
                &input,
                RolesInput::ReadBackFailed {
                    error: RolesError::NotSent { .. }
                        | RolesError::SignIn
                        | RolesError::Server { .. },
                    ..
                }
            );
            let Some(local) = &self.local else {
                return input;
            };
            if !is_gone || tokio::time::Instant::now() >= end {
                return input;
            }
            tokio::time::sleep(PAUSE).await;
            if let Ok(gateway) = local.discover().await
                && let Ok(id) = gateway.endpoint().resolve_profile(&self.profile)
                && let Ok(rest) = gateway.rest(id)
            {
                found = Some(Arc::new(rest));
                self.found_again
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone_from(&found);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_shows_no_part_of_a_key() {
        let error = without_previews(RolesError::Refused {
            status: 400,
            detail: Some("bad '\u{ab}redacted:zq-4711\u{bb}' in fast".to_owned()),
        });
        assert_eq!(
            error,
            RolesError::Refused {
                status: 400,
                detail: Some("bad '[key set]' in fast".to_owned()),
            }
        );
    }
}
