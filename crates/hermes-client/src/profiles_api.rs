//! Rename or delete one served profile over the gateway's profile routes.
//!
//! Named profile slug renames and deletes use a local `native-profile-registry` ticket minted
//! for the profile's own home. Hermes refuses these operations on the profile it started from.
//! On gateways that support display-name editing, `PATCH /api/profiles/default` updates the
//! label and preserves the canonical `default` name, including for the gateway's launch profile.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::rest::{Method, RequestOpts, RestClient, RestError, TicketMinter};
use crate::{Endpoint, ProfileId, Purpose, Scope, Ticket, TicketError, mint_ticket};

/// Hermes stops the profile's gateway and waits up to a minute for it to let go of the folder.
pub const REGISTRY_DEADLINE: Duration = Duration::from_secs(90);

pub(crate) const DEFAULT_PROFILE_PATH: &str = "/api/profiles/default";

/// Mints `native-profile-registry` tickets for one served profile.
pub struct ProfileRegistryMinter {
    home: PathBuf,
    endpoint: Arc<Endpoint>,
    profile: ProfileId,
}

impl ProfileRegistryMinter {
    pub fn new(home: PathBuf, endpoint: Arc<Endpoint>, profile: ProfileId) -> Self {
        Self {
            home,
            endpoint,
            profile,
        }
    }
}

impl TicketMinter for ProfileRegistryMinter {
    fn mint(
        &self,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<Ticket, TicketError>> + Send + '_>> {
        Box::pin(mint_ticket(
            &self.home,
            &self.endpoint,
            &self.profile,
            Purpose::NativeProfileRegistry,
            Scope::profile(),
        ))
    }
}

/// What a delete reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeleteReply {
    /// The profile is gone.
    Deleted,
    /// The folder is gone, but its session identity is not cleared yet.
    SettlementPending {
        /// The command Hermes says finishes it.
        retry_command: String,
    },
}

/// Why a rename or delete did not succeed.
#[derive(Debug)]
pub enum RegistryError {
    /// The name cannot be a served profile's name, so nothing was sent.
    InvalidName,
    /// The request failed before Hermes answered, or the answer was unreadable.
    Rest(RestError),
    /// Remote authentication or transport failed.
    Remote(crate::remote::RemoteError),
    /// Hermes answered with an error status and, usually, its own words.
    Failed { status: u16, detail: Option<String> },
}

/// The names Hermes confirmed after a profile rename.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RenameReply {
    pub name: String,
    pub display_name: Option<String>,
}

impl RenameReply {
    pub(crate) fn confirmed_display_name(&self) -> Result<&str, RegistryError> {
        self.display_name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| RegistryError::Rest(RestError::BadBody("no display name".into())))
    }
}

/// Delete one profile. Hermes asks for no confirmation on this route.
pub async fn delete_profile(rest: &RestClient, name: &str) -> Result<DeleteReply, RegistryError> {
    let reply = send(rest, Method::Delete, name, None).await?;
    if reply["settlement_pending"] == true {
        let retry_command = reply["retry_command"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        return Ok(DeleteReply::SettlementPending { retry_command });
    }
    Ok(DeleteReply::Deleted)
}

/// Rename one profile and return the names Hermes confirmed.
pub async fn rename_profile(
    rest: &RestClient,
    name: &str,
    new_name: &str,
) -> Result<RenameReply, RegistryError> {
    let reply = send(
        rest,
        Method::Patch,
        name,
        Some(json!({"new_name": new_name})),
    )
    .await?;
    if name == "default" {
        let reply = parse_rename_reply(reply, "default")?;
        reply.confirmed_display_name()?;
        Ok(reply)
    } else {
        parse_rename_reply(reply, &new_name.trim().to_lowercase())
    }
}

pub(crate) fn parse_rename_reply(
    reply: Value,
    expected_name: &str,
) -> Result<RenameReply, RegistryError> {
    let reply: RenameReply = serde_json::from_value(reply)
        .map_err(|_| RegistryError::Rest(RestError::BadBody("invalid rename reply".into())))?;
    if reply.name.is_empty() || reply.name != expected_name {
        return Err(RegistryError::Rest(RestError::BadBody(
            "unexpected profile name".into(),
        )));
    }
    Ok(reply)
}

pub(crate) fn require_ok(reply: &Value) -> Result<(), RegistryError> {
    if reply["ok"] == true {
        Ok(())
    } else {
        Err(RegistryError::Rest(RestError::BadBody("not ok".into())))
    }
}

pub(crate) fn registry_refusal(
    status: u16,
    reply: &Value,
    credential: Option<&str>,
) -> RegistryError {
    let detail = reply["detail"].as_str().map(|detail| {
        let detail = credential.map_or_else(
            || detail.to_owned(),
            |credential| detail.replace(credential, "<redacted>"),
        );
        detail.chars().take(300).collect()
    });
    RegistryError::Failed { status, detail }
}

async fn send(
    rest: &RestClient,
    method: Method,
    name: &str,
    body: Option<Value>,
) -> Result<Value, RegistryError> {
    // Served names are lower-case letters, digits, `-` and `_`; anything else never reaches a path.
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err(RegistryError::InvalidName);
    }
    let path = if name == "default" {
        DEFAULT_PROFILE_PATH.to_owned()
    } else {
        format!("/api/profiles/{name}")
    };
    let body = body
        .map(|body| serde_json::to_vec(&body))
        .transpose()
        .map_err(|_| RegistryError::Rest(RestError::BadBody("invalid request JSON".into())))?;
    let opts = RequestOpts {
        ticket: true,
        deadline: Some(REGISTRY_DEADLINE),
    };
    let (status, bytes, ticket) = rest
        .exchange(method, &path, body, opts)
        .await
        .map_err(RegistryError::Rest)?;
    match status {
        200..=299 => {
            let reply: Value = serde_json::from_slice(&bytes)
                .map_err(|_| RegistryError::Rest(RestError::BadBody("invalid JSON".into())))?;
            require_ok(&reply)?;
            Ok(reply)
        }
        401 => Err(RegistryError::Rest(RestError::Unauthorized)),
        _ => Err(registry_refusal(
            status,
            &serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            ticket.as_ref().map(Ticket::expose),
        )),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::rest::RestOptions;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    struct RegistryTicket;

    impl TicketMinter for RegistryTicket {
        fn mint(
            &self,
        ) -> Pin<Box<dyn std::future::Future<Output = Result<Ticket, TicketError>> + Send + '_>>
        {
            Box::pin(async { Ticket::parse("registry-ticket-fixture".into()) })
        }
    }

    pub(crate) async fn serve_patch(
        expected_path: &'static str,
        credential: (&'static str, &'static str),
        new_name: &str,
        status: u16,
        response: String,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let expected_body = json!({"new_name": new_name});
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(socket);
            let mut head = String::new();
            loop {
                let mut line = String::new();
                assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                head.push_str(&line);
            }
            let mut lines = head.lines();
            assert_eq!(
                lines.next().unwrap(),
                format!("PATCH {expected_path} HTTP/1.1")
            );
            let headers: std::collections::HashMap<_, _> = lines
                .map(|line| {
                    let (key, value) = line.split_once(':').unwrap();
                    (key.to_ascii_lowercase(), value.trim())
                })
                .collect();
            assert_eq!(headers[credential.0], credential.1);
            assert_eq!(headers["content-type"], "application/json");
            let mut body = vec![0; headers["content-length"].parse().unwrap()];
            reader.read_exact(&mut body).await.unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap(),
                expected_body
            );
            let response = format!(
                "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            );
            reader
                .get_mut()
                .write_all(response.as_bytes())
                .await
                .unwrap();
        });
        (origin, server)
    }

    async fn local_rename(
        name: &str,
        path: &'static str,
        new_name: &str,
        response: Value,
    ) -> Result<RenameReply, RegistryError> {
        let (origin, server) = serve_patch(
            path,
            ("x-hermes-gateway-ticket", "registry-ticket-fixture"),
            new_name,
            200,
            response.to_string(),
        )
        .await;
        let rest =
            RestClient::new(&origin, Arc::new(RegistryTicket), RestOptions::default()).unwrap();
        let result = rename_profile(&rest, name, new_name).await;
        server.await.unwrap();
        result
    }

    #[tokio::test]
    async fn profile_rename_reads_display_name_and_supports_older_named_replies() {
        assert_eq!(
            local_rename(
                "default",
                "/api/profiles/default",
                " Studio ",
                json!({"ok": true, "name": "default", "display_name": "Studio", "path": "home"}),
            )
            .await
            .unwrap(),
            RenameReply {
                name: "default".into(),
                display_name: Some("Studio".into())
            }
        );
        assert_eq!(
            local_rename(
                "original",
                "/api/profiles/original",
                " Renamed ",
                json!({"ok": true, "name": "renamed"}),
            )
            .await
            .unwrap(),
            RenameReply {
                name: "renamed".into(),
                display_name: None
            }
        );
    }

    #[tokio::test]
    async fn profile_rename_rejects_malformed_or_mismatched_replies() {
        for reply in [
            json!({"ok": true, "name": "default"}),
            json!({"ok": true, "name": "default", "display_name": 42}),
            json!({"ok": true, "name": "default", "display_name": " "}),
            json!({"ok": true, "name": "other", "display_name": "Studio"}),
        ] {
            assert!(matches!(
                local_rename("default", "/api/profiles/default", "Studio", reply).await,
                Err(RegistryError::Rest(RestError::BadBody(_)))
            ));
        }

        assert!(matches!(
            local_rename(
                "original",
                "/api/profiles/original",
                "renamed",
                json!({"ok": true, "name": "different"}),
            )
            .await,
            Err(RegistryError::Rest(RestError::BadBody(_)))
        ));
    }
}
