//! Profile-scoped capability routes on the dashboard API.

use crate::rest::{Method, RequestOpts, RestClient, RestError};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::time::Duration;
use zeroize::Zeroize;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkillDto {
    pub name: String,
    #[serde(default, deserialize_with = "empty_text")]
    pub description: String,
    pub category: Option<String>,
    pub enabled: bool,
    pub usage: u64,
    pub provenance: String,
    /// The folder of the skill at the gateway. Two skills with one name differ only here.
    /// It is never written out again: a caller that shows rows must not show a full path.
    #[serde(default, skip_serializing)]
    pub path: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkillToggleDto {
    pub ok: bool,
    pub name: String,
    pub enabled: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HubSearchDto {
    pub source_counts: Option<std::collections::BTreeMap<String, u64>>,
    pub results: Vec<Value>,
    pub timed_out: Vec<String>,
    pub installed: Value,
}
/// One place the hub searches. Hermes says of only some if they answer now.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct HubSourceDto {
    pub id: String,
    #[serde(default, deserialize_with = "empty_text")]
    pub label: String,
    pub available: Option<bool>,
    pub rate_limited: Option<bool>,
}
/// An installed skill for which the hub has another version. Hermes sends no version numbers,
/// and it leaves out a skill whose source is gone, so a missing row proves nothing.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct HubUpdateDto {
    pub name: String,
    #[serde(default, deserialize_with = "empty_text")]
    pub source: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HubPreviewDto {
    pub name: String,
    pub description: String,
    pub source: String,
    pub identifier: Option<String>,
    pub trust_level: Option<String>,
    pub tags: Vec<String>,
    pub skill_md: String,
    pub files: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HubScanDto {
    pub name: String,
    pub identifier: Option<String>,
    pub source: String,
    pub trust_level: Option<String>,
    pub verdict: String,
    pub summary: String,
    pub policy: String,
    pub policy_reason: String,
    pub findings: Vec<Value>,
    pub severity_counts: Value,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolsetDto {
    pub name: String,
    pub label: String,
    pub description: String,
    pub platform: String,
    pub platform_label: String,
    pub enabled: bool,
    pub configured: bool,
    pub tools: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolsetToggleDto {
    pub ok: bool,
    pub enabled: bool,
    pub post_setup_started: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolsetConfigDto {
    pub has_category: bool,
    pub active_provider: Option<String>,
    pub providers: Vec<Value>,
    /// Only for the toolset `web`: what a search and a read of a page would use now.
    #[serde(default)]
    pub active_search_backend: Option<String>,
    #[serde(default)]
    pub active_extract_backend: Option<String>,
    #[serde(default)]
    pub search_via_nous: Option<bool>,
    #[serde(default)]
    pub extract_via_nous: Option<bool>,
    /// Only for the toolset `stt`: what Hermes uses while nothing is chosen.
    #[serde(default)]
    pub stt_auto_provider: Option<String>,
}
/// What the choice of a provider answered. It does not prove what Hermes uses afterwards.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolsetProviderDto {
    pub ok: bool,
    /// The choice was saved and can't work with the account that is signed in.
    #[serde(default)]
    pub needs_nous_auth: Option<bool>,
}
/// What the saving of a key answered: names of keys, never a value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolsetEnvDto {
    pub ok: bool,
    #[serde(default)]
    pub saved: Vec<String>,
}
/// The body of a request that carries a key. It is erased when the request is over.
struct SecretBody(Value);
impl Drop for SecretBody {
    fn drop(&mut self) {
        if let Some(values) = self.0["env"].as_object_mut() {
            for value in values.values_mut() {
                if let Value::String(value) = value {
                    value.zeroize();
                }
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginCatalogDto {
    pub entries: Vec<Value>,
}

fn empty_text<'de, D: serde::Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(de)?.unwrap_or_default())
}
fn decode<T: DeserializeOwned>(value: Value) -> Result<T, RestError> {
    serde_json::from_value(value).map_err(|_| RestError::BadBody("invalid capability reply".into()))
}
fn opts(seconds: u64) -> RequestOpts {
    RequestOpts {
        deadline: Some(Duration::from_secs(seconds)),
        ..RequestOpts::default()
    }
}
fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}
async fn read<T: DeserializeOwned>(
    rest: &RestClient,
    route: String,
    seconds: u64,
) -> Result<T, RestError> {
    decode(
        rest.request(Method::Get, &route, None, opts(seconds))
            .await?,
    )
}
pub async fn skills_list(rest: &RestClient, profile: &str) -> Result<Vec<SkillDto>, RestError> {
    read(rest, format!("/api/skills?profile={}", encode(profile)), 30).await
}
/// The skills of the profile the ticket belongs to; the request names no profile.
pub async fn own_skills_list(rest: &RestClient) -> Result<Vec<SkillDto>, RestError> {
    read(rest, "/api/skills".to_owned(), 30).await
}
pub async fn skill_toggle(
    rest: &RestClient,
    profile: &str,
    name: &str,
    enabled: bool,
) -> Result<SkillToggleDto, RestError> {
    skill_toggle_at(rest, profile, name, None, enabled).await
}
/// Switch the skill in `path`, for a name that more than one skill has.
pub async fn skill_toggle_at(
    rest: &RestClient,
    profile: &str,
    name: &str,
    path: Option<&str>,
    enabled: bool,
) -> Result<SkillToggleDto, RestError> {
    let mut body = json!({"name":name,"enabled":enabled,"profile":profile});
    if let Some(path) = path {
        body["path"] = path.into();
    }
    let reply: SkillToggleDto = decode(
        rest.request(Method::Put, "/api/skills/toggle", Some(&body), opts(30))
            .await?,
    )?;
    if !reply.ok {
        return Err(RestError::BadBody("invalid skill toggle reply".into()));
    }
    Ok(reply)
}
pub async fn skill_content(
    rest: &RestClient,
    profile: &str,
    name: &str,
) -> Result<String, RestError> {
    skill_content_at(rest, profile, name, None).await
}
/// Read the skill in `path`, for a name that more than one skill has.
pub async fn skill_content_at(
    rest: &RestClient,
    profile: &str,
    name: &str,
    path: Option<&str>,
) -> Result<String, RestError> {
    #[derive(Deserialize)]
    struct Content {
        content: String,
    }
    let mut route = format!(
        "/api/skills/content?name={}&profile={}",
        encode(name),
        encode(profile)
    );
    if let Some(path) = path {
        route.push_str("&path=");
        route.push_str(&encode(path));
    }
    let reply: Content = read(rest, route, 30).await?;
    Ok(cap_content(&reply.content))
}
pub async fn hub_search(
    rest: &RestClient,
    profile: &str,
    q: &str,
) -> Result<HubSearchDto, RestError> {
    hub_search_in(rest, profile, q, "all").await
}
/// Search one source. Hermes adds its official catalog to every one, and searches only that for
/// a source it does not know: send only what [`hub_sources`] listed.
pub async fn hub_search_in(
    rest: &RestClient,
    profile: &str,
    q: &str,
    source: &str,
) -> Result<HubSearchDto, RestError> {
    read(
        rest,
        format!(
            "/api/skills/hub/search?q={}&source={}&limit=50&profile={}",
            encode(q),
            encode(source),
            encode(profile)
        ),
        45,
    )
    .await
}
pub async fn hub_sources(rest: &RestClient, profile: &str) -> Result<Vec<HubSourceDto>, RestError> {
    #[derive(Deserialize)]
    struct Sources {
        sources: Vec<HubSourceDto>,
    }
    let reply: Sources = read(
        rest,
        format!("/api/skills/hub/sources?profile={}", encode(profile)),
        45,
    )
    .await?;
    Ok(reply.sources)
}
/// Ask the hub about every installed skill. Hermes contacts each source, so this can take long.
pub async fn hub_updates(rest: &RestClient, profile: &str) -> Result<Vec<HubUpdateDto>, RestError> {
    #[derive(Deserialize)]
    struct Updates {
        updates: Vec<HubUpdateDto>,
    }
    let reply: Updates = read(
        rest,
        format!("/api/skills/hub/updates?profile={}", encode(profile)),
        120,
    )
    .await?;
    Ok(reply.updates)
}
/// Start the removal of a skill from the hub and return the name of the action.
///
/// The answer says only that a process started. Its end does not say either that the skill is
/// gone: read the list of skills afterwards.
pub async fn hub_uninstall(
    rest: &RestClient,
    profile: &str,
    name: &str,
) -> Result<String, RestError> {
    #[derive(Deserialize)]
    struct Started {
        ok: bool,
        name: String,
    }
    let reply: Started = decode(
        rest.request(
            Method::Post,
            "/api/skills/hub/uninstall",
            Some(&json!({"name":name,"profile":profile})),
            opts(30),
        )
        .await?,
    )?;
    if !reply.ok || reply.name.is_empty() {
        return Err(RestError::BadBody("invalid skill removal reply".into()));
    }
    Ok(reply.name)
}
/// The state of a started action with the last `lines` lines of its log.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct HubActionDto {
    pub running: bool,
    pub exit_code: Option<i64>,
    #[serde(default)]
    pub lines: Vec<String>,
}
pub async fn hub_action(
    rest: &RestClient,
    action: &str,
    lines: u32,
) -> Result<HubActionDto, RestError> {
    read(
        rest,
        format!("/api/actions/{}/status?lines={lines}", encode(action)),
        10,
    )
    .await
}
/// Read a small text file at the gateway, such as the manifest of an installed plugin.
///
/// `None` when the file is not text or longer than what Hermes sends at once.
pub async fn read_text(
    rest: &RestClient,
    profile: &str,
    path: &str,
) -> Result<Option<String>, RestError> {
    #[derive(Deserialize)]
    struct File {
        text: String,
        #[serde(default)]
        binary: bool,
        #[serde(default)]
        truncated: bool,
    }
    let file: File = read(
        rest,
        format!(
            "/api/fs/read-text?path={}&profile={}",
            encode(path),
            encode(profile)
        ),
        15,
    )
    .await?;
    Ok((!file.binary && !file.truncated).then_some(file.text))
}
pub async fn hub_preview(
    rest: &RestClient,
    profile: &str,
    identifier: &str,
) -> Result<HubPreviewDto, RestError> {
    let mut reply: HubPreviewDto = read(
        rest,
        format!(
            "/api/skills/hub/preview?identifier={}&profile={}",
            encode(identifier),
            encode(profile)
        ),
        45,
    )
    .await?;
    reply.skill_md = cap_content(&reply.skill_md);
    Ok(reply)
}
pub async fn hub_scan(
    rest: &RestClient,
    profile: &str,
    identifier: &str,
) -> Result<HubScanDto, RestError> {
    read(
        rest,
        format!(
            "/api/skills/hub/scan?identifier={}&profile={}",
            encode(identifier),
            encode(profile)
        ),
        45,
    )
    .await
}
pub async fn toolsets_list(rest: &RestClient, profile: &str) -> Result<Vec<ToolsetDto>, RestError> {
    read(
        rest,
        format!("/api/tools/toolsets?profile={}", encode(profile)),
        30,
    )
    .await
}
/// The toolsets of the profile the ticket belongs to; the request names no profile.
pub async fn own_toolsets_list(rest: &RestClient) -> Result<Vec<ToolsetDto>, RestError> {
    read(rest, "/api/tools/toolsets".to_owned(), 30).await
}
pub async fn toolset_toggle(
    rest: &RestClient,
    profile: &str,
    name: &str,
    enabled: bool,
) -> Result<ToolsetToggleDto, RestError> {
    let reply: ToolsetToggleDto = decode(
        rest.request(
            Method::Put,
            &format!("/api/tools/toolsets/{}", encode(name)),
            Some(&json!({"enabled":enabled,"profile":profile})),
            opts(30),
        )
        .await?,
    )?;
    if !reply.ok {
        return Err(RestError::BadBody("invalid toolset toggle reply".into()));
    }
    Ok(reply)
}
pub async fn toolset_config(
    rest: &RestClient,
    profile: &str,
    name: &str,
) -> Result<ToolsetConfigDto, RestError> {
    read(
        rest,
        format!(
            "/api/tools/toolsets/{}/config?profile={}",
            encode(name),
            encode(profile)
        ),
        30,
    )
    .await
}
/// Choose the provider of a toolset. `capability` is `search` or `extract`, and only for `web`.
pub async fn toolset_provider(
    rest: &RestClient,
    profile: &str,
    name: &str,
    provider: &str,
    capability: Option<&str>,
) -> Result<ToolsetProviderDto, RestError> {
    let mut body = json!({"provider":provider,"profile":profile});
    if let Some(capability) = capability {
        body["capability"] = capability.into();
    }
    let reply: ToolsetProviderDto = decode(
        rest.request(
            Method::Put,
            &format!("/api/tools/toolsets/{}/provider", encode(name)),
            Some(&body),
            opts(60),
        )
        .await?,
    )?;
    if !reply.ok {
        return Err(RestError::BadBody("unconfirmed provider choice".into()));
    }
    Ok(reply)
}
/// Save one key of a toolset. The recorder keeps neither the route nor the body.
pub async fn toolset_key(
    rest: &RestClient,
    profile: &str,
    name: &str,
    key: &str,
    value: &str,
) -> Result<ToolsetEnvDto, RestError> {
    let body = SecretBody(json!({"env":{key:value},"profile":profile}));
    let reply: ToolsetEnvDto = decode(
        rest.request(
            Method::Put,
            &format!("/api/tools/toolsets/{}/env", encode(name)),
            Some(&body.0),
            opts(30),
        )
        .await?,
    )?;
    if !reply.ok {
        return Err(RestError::BadBody("unconfirmed key".into()));
    }
    Ok(reply)
}
pub async fn plugin_catalog(rest: &RestClient) -> Result<PluginCatalogDto, RestError> {
    read(rest, "/api/dashboard/plugins/catalog".into(), 30).await
}
pub fn cap_content(text: &str) -> String {
    const LIMIT: usize = 256 * 1024;
    if text.len() <= LIMIT {
        return text.to_owned();
    }
    let mut end = LIMIT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n(showing the first 256 KiB)", &text[..end])
}
