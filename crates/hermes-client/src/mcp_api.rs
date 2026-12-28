use crate::Ticket;
use crate::cron_api::encode_component;
use crate::rest::{Method, RequestOpts, RestClient, RestError, map_reply};
use hermes_contract::schemas::McpServerRuntimeRow;
use serde_json::{Map, Value};

/// How much of Hermes's own sentence is kept. A managed install answers with several lines.
const REFUSAL_CHARS: usize = 2000;

/// Keep runtime rows understood by the pinned contract, ignoring future states.
pub fn decode_runtime_rows(value: &Value) -> Vec<McpServerRuntimeRow> {
    value
        .get("servers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| serde_json::from_value(row.clone()).ok())
        .collect()
}

#[derive(Debug, serde::Deserialize)]
pub struct EnabledReply {
    pub ok: bool,
    pub name: String,
    pub enabled: bool,
}

pub async fn set_server_enabled(
    rest: &RestClient,
    name: &str,
    enabled: bool,
) -> Result<EnabledReply, RestError> {
    let encoded = encode_component(name);
    let value = rest
        .put_json(
            &format!("/api/mcp/servers/{encoded}/enabled"),
            &serde_json::json!({ "enabled": enabled }),
        )
        .await?;
    serde_json::from_value(value).map_err(|_| RestError::BadBody("invalid enable reply".into()))
}

/// Replace the tool filter of one server. With neither list the filter goes away.
///
/// Hermes answers 404 both for a server it does not know and for a route it does not have. The
/// first carries its own sentence, so a 404 comes back as `Refused` with whatever it said.
pub async fn set_server_tools(
    rest: &RestClient,
    name: &str,
    include: Option<&[String]>,
    exclude: Option<&[String]>,
) -> Result<(), RestError> {
    let mut lists = Map::new();
    for (key, names) in [("include", include), ("exclude", exclude)] {
        if let Some(names) = names {
            lists.insert(key.into(), names.into());
        }
    }
    let body = serde_json::to_vec(&lists)
        .map_err(|_| RestError::BadBody("invalid request JSON".into()))?;
    let path = format!("/api/mcp/servers/{}/tools", encode_component(name));
    let (status, bytes, ticket) = rest
        .exchange(Method::Put, &path, Some(body), RequestOpts::default())
        .await?;
    let ticket = ticket.as_ref().map(Ticket::expose);
    if !matches!(status, 400 | 404 | 405 | 409) {
        let bytes = map_reply(Method::Put, &path, status, bytes, ticket)?;
        return match serde_json::from_slice::<Value>(&bytes) {
            Ok(reply) if reply["ok"] == true => Ok(()),
            _ => Err(RestError::BadBody("invalid tools reply".into())),
        };
    }
    let detail = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|reply| reply.get("detail")?.as_str().map(str::to_owned))
        .map(|text| match ticket {
            Some(ticket) => text.replace(ticket, "<redacted>"),
            None => text,
        })
        .map(|text| text.chars().take(REFUSAL_CHARS).collect());
    Err(RestError::Refused { status, detail })
}
