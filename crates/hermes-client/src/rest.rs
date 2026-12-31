//! One single-use credential and one loopback connection per dashboard request.

use std::{
    future::Future,
    io,
    net::SocketAddr,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::{Duration, Instant},
};

use flight_recorder::{Event, Severity, redact::redact_http_headers};
use http::HeaderMap;
use http_body_util::{BodyExt, Full};
use hyper::{
    Request,
    body::{Body, Bytes},
    client::conn::http1,
};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};

use crate::record::{capture_content, connection_id, emit_payload, flight, has_literal};
use crate::{Endpoint, ProfileId, Purpose, Scope, Ticket, TicketError, mint_ticket};

pub trait TicketMinter: Send + Sync {
    fn mint(&self) -> Pin<Box<dyn Future<Output = Result<Ticket, TicketError>> + Send + '_>>;
}

pub struct NativeHttpMinter {
    home: PathBuf,
    endpoint: Arc<Endpoint>,
    profile: ProfileId,
}
impl NativeHttpMinter {
    pub fn new(home: PathBuf, endpoint: Arc<Endpoint>, profile: ProfileId) -> Self {
        Self {
            home,
            endpoint,
            profile,
        }
    }
}
impl TicketMinter for NativeHttpMinter {
    fn mint(&self) -> Pin<Box<dyn Future<Output = Result<Ticket, TicketError>> + Send + '_>> {
        Box::pin(mint_ticket(
            &self.home,
            &self.endpoint,
            &self.profile,
            Purpose::NativeHttp,
            Scope::profile(),
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Put,
    Post,
    Patch,
    Delete,
}
impl Method {
    fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Put => "PUT",
            Self::Post => "POST",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}
#[derive(Clone, Debug)]
pub struct RestOptions {
    pub get_deadline: Duration,
    pub write_deadline: Duration,
    pub max_body: usize,
}
impl Default for RestOptions {
    fn default() -> Self {
        Self {
            get_deadline: Duration::from_secs(15),
            write_deadline: Duration::from_secs(30),
            max_body: 8 * 1024 * 1024,
        }
    }
}
#[derive(Clone, Debug)]
pub struct RequestOpts {
    pub ticket: bool,
    pub deadline: Option<Duration>,
}
impl Default for RequestOpts {
    fn default() -> Self {
        Self {
            ticket: true,
            deadline: None,
        }
    }
}

pub struct RestClient {
    address: SocketAddr,
    authority: String,
    minter: Arc<dyn TicketMinter>,
    options: RestOptions,
    retry_put: bool,
}
impl std::fmt::Debug for RestClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RestClient(<loopback>)")
    }
}
impl std::fmt::Display for RestClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hermes loopback HTTP client")
    }
}

impl RestClient {
    pub fn new(
        api_origin: &str,
        minter: Arc<dyn TicketMinter>,
        options: RestOptions,
    ) -> Result<Self, RestError> {
        if api_origin.starts_with("https:") {
            return Err(RestError::TlsNotSupported);
        }
        // Parse the literal authority, without URL host normalization or DNS.
        let authority = api_origin
            .strip_prefix("http://")
            .ok_or(RestError::NotLoopback)?;
        let address: SocketAddr = authority.parse().map_err(|_| RestError::NotLoopback)?;
        if !matches!(address.ip(), std::net::IpAddr::V4(ip) if ip == std::net::Ipv4Addr::LOCALHOST)
            && !matches!(address.ip(), std::net::IpAddr::V6(ip) if ip == std::net::Ipv6Addr::LOCALHOST)
        {
            return Err(RestError::NotLoopback);
        }
        if authority != address.to_string() || address.port() == 0 {
            return Err(RestError::NotLoopback);
        }
        Ok(Self {
            address,
            authority: authority.to_owned(),
            minter,
            options,
            retry_put: true,
        })
    }

    /// For reviewed replacements, a second PUT would need a new comparison and confirmation.
    #[must_use]
    pub fn without_put_retry(mut self) -> Self {
        self.retry_put = false;
        self
    }

    pub async fn request(
        &self,
        method: Method,
        path_and_query: &str,
        body: Option<&Value>,
        opts: RequestOpts,
    ) -> Result<Value, RestError> {
        let bytes = self
            .request_bytes(method, path_and_query, body, opts)
            .await?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|_| RestError::BadBody("invalid JSON".into()))
    }

    pub(crate) async fn request_bytes(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        opts: RequestOpts,
    ) -> Result<Vec<u8>, RestError> {
        let body = body
            .map(serde_json::to_vec)
            .transpose()
            .map_err(|_| RestError::BadBody("invalid request JSON".into()))?;
        self.request_encoded(method, path, body, opts).await
    }

    /// Sends a body that is already JSON text, so its object keys keep the caller's order.
    pub(crate) async fn request_encoded(
        &self,
        method: Method,
        path: &str,
        body: Option<Vec<u8>>,
        opts: RequestOpts,
    ) -> Result<Vec<u8>, RestError> {
        let (status, bytes, ticket) = self.exchange(method, path, body, opts).await?;
        map_reply(
            method,
            path,
            status,
            bytes,
            ticket.as_ref().map(Ticket::expose),
        )
    }

    /// Like `request`, with the time at which the gateway answered, by its own clock.
    pub(crate) async fn request_dated(
        &self,
        method: Method,
        path: &str,
        opts: RequestOpts,
    ) -> Result<(Value, Option<f64>), RestError> {
        let repeat = opts.ticket && (method != Method::Put || self.retry_put);
        let (reply, ticket) = self.exchange_with(method, path, None, opts, repeat).await?;
        let ticket = ticket.as_ref().map(Ticket::expose);
        let bytes = map_reply(method, path, reply.status, reply.bytes, ticket)?;
        let answer = serde_json::from_slice(&bytes)
            .map_err(|_| RestError::BadBody("invalid JSON".into()))?;
        Ok((answer, reply.date))
    }

    /// Send one request and return the raw status and body, with the ticket it carried so a
    /// caller can redact it. By default a 401 is retried once with a fresh ticket.
    pub(crate) async fn exchange(
        &self,
        method: Method,
        path: &str,
        body: Option<Vec<u8>>,
        opts: RequestOpts,
    ) -> Result<(u16, Vec<u8>, Option<Ticket>), RestError> {
        let repeat = opts.ticket && (method != Method::Put || self.retry_put);
        let (reply, ticket) = self.exchange_with(method, path, body, opts, repeat).await?;
        Ok((reply.status, reply.bytes, ticket))
    }

    /// Like `exchange`, for a change that must reach the gateway at most once: whatever it
    /// answers, nothing is sent a second time.
    pub(crate) async fn exchange_once(
        &self,
        method: Method,
        path: &str,
        body: Option<Vec<u8>>,
    ) -> Result<(u16, Vec<u8>, Option<Ticket>), RestError> {
        let (reply, ticket) = self
            .exchange_with(method, path, body, RequestOpts::default(), false)
            .await?;
        Ok((reply.status, reply.bytes, ticket))
    }

    async fn exchange_with(
        &self,
        method: Method,
        path: &str,
        body: Option<Vec<u8>>,
        opts: RequestOpts,
        repeat: bool,
    ) -> Result<(Reply, Option<Ticket>), RestError> {
        validate_path(path)?;
        if !path.starts_with("/api/plugins/kanban/")
            && body
                .as_ref()
                .is_some_and(|bytes| bytes.len() > self.options.max_body)
        {
            return Err(RestError::BodyTooLarge);
        }
        let deadline = opts.deadline.unwrap_or(if method == Method::Get {
            self.options.get_deadline
        } else {
            self.options.write_deadline
        });
        let sent = Arc::new(AtomicBool::new(false));
        let mut ticket = if opts.ticket {
            Some(self.minter.mint().await.map_err(RestError::Ticket)?)
        } else {
            None
        };
        let operation = async {
            for attempt in 0..=1 {
                if attempt > 0 {
                    ticket = Some(self.minter.mint().await.map_err(RestError::Ticket)?);
                }
                let reply = self
                    .attempt(method, path, body.as_deref(), ticket.as_ref(), sent.clone())
                    .await?;
                if reply.status == 401 && attempt == 0 && repeat {
                    continue;
                }
                return Ok(reply);
            }
            Err(RestError::Unauthorized)
        };
        let reply = tokio::time::timeout(deadline, operation)
            .await
            .unwrap_or_else(|_| {
                Err(RestError::Timeout {
                    sent: sent.load(Ordering::Relaxed),
                })
            })?;
        Ok((reply, ticket))
    }

    async fn attempt(
        &self,
        method: Method,
        path: &str,
        body: Option<&[u8]>,
        ticket: Option<&Ticket>,
        sent: Arc<AtomicBool>,
    ) -> Result<Reply, RestError> {
        let stream = TcpStream::connect(self.address)
            .await
            .map_err(RestError::Connect)?;
        let io = TokioIo::new(CountWrites {
            stream,
            sent: sent.clone(),
        });
        let (mut sender, connection) = http1::handshake(io).await.map_err(|_| dropped(&sent))?;
        let connection = AbortConnection(tokio::spawn(async move {
            let _ = connection.await;
        }));
        let mut request = Request::builder()
            .method(method.as_str())
            .uri(path)
            .header("host", &self.authority)
            .header("accept", "application/json")
            .header("connection", "close");
        if let Some(ticket) = ticket {
            request = request.header("x-hermes-gateway-ticket", ticket.expose());
        }
        if let Some(body) = body {
            request = request
                .header("content-type", "application/json")
                .header("content-length", body.len());
        }
        let request = request
            .body(Full::new(Bytes::copy_from_slice(body.unwrap_or_default())))
            .map_err(|_| RestError::BadBody("invalid request".into()))?;
        let mut recording = RestFlight::start(method, path, request.headers(), body, ticket);
        let response = sender
            .send_request(request)
            .await
            .map_err(|_| dropped(&sent))?;
        let status = response.status().as_u16();
        if let Some(recording) = &mut recording {
            recording.status = Some(status);
        }
        let (response, mut incoming) = response.into_parts();
        if incoming.size_hint().lower() > self.options.max_body as u64 {
            return Err(RestError::BodyTooLarge);
        }
        let mut bytes = Vec::new();
        while let Some(frame) = incoming.frame().await {
            let frame = frame.map_err(|_| dropped(&sent))?;
            if let Ok(data) = frame.into_data() {
                if data.len() > self.options.max_body.saturating_sub(bytes.len()) {
                    return Err(RestError::BodyTooLarge);
                }
                bytes.extend_from_slice(&data);
            }
        }
        if let Some(recording) = &mut recording {
            recording.complete(&response.headers, &bytes, ticket);
        }
        drop(connection);
        Ok(Reply {
            status,
            bytes,
            date: crate::recent_api::answered_at(&response.headers),
        })
    }

    pub async fn get_json(&self, path: &str) -> Result<Value, RestError> {
        self.request(Method::Get, path, None, RequestOpts::default())
            .await
    }
    pub async fn put_json(&self, path: &str, body: &Value) -> Result<Value, RestError> {
        self.request(Method::Put, path, Some(body), RequestOpts::default())
            .await
    }
    pub async fn post_json(&self, path: &str, body: &Value) -> Result<Value, RestError> {
        self.request(Method::Post, path, Some(body), RequestOpts::default())
            .await
    }
    pub async fn patch_json(&self, path: &str, body: &Value) -> Result<Value, RestError> {
        self.request(Method::Patch, path, Some(body), RequestOpts::default())
            .await
    }
    pub async fn delete_json(&self, path: &str) -> Result<Value, RestError> {
        self.request(Method::Delete, path, None, RequestOpts::default())
            .await
    }
    #[doc(hidden)]
    pub async fn probe_ticket_reuse(&self, path: &str) -> Result<(u16, u16), RestError> {
        validate_path(path)?;
        let sent = Arc::new(AtomicBool::new(false));
        let ticket = self.minter.mint().await.map_err(RestError::Ticket)?;
        let operation = async {
            let first = self
                .attempt(Method::Get, path, None, Some(&ticket), sent.clone())
                .await?;
            let second = self
                .attempt(Method::Get, path, None, Some(&ticket), sent.clone())
                .await?;
            Ok((first.status, second.status))
        };
        tokio::time::timeout(self.options.get_deadline, operation)
            .await
            .unwrap_or_else(|_| {
                Err(RestError::Timeout {
                    sent: sent.load(Ordering::Relaxed),
                })
            })
    }
}

/// What the gateway sent back.
struct Reply {
    status: u16,
    bytes: Vec<u8>,
    /// Seconds since 1970 by the clock of the gateway, in whole seconds.
    date: Option<f64>,
}

/// A recorded attempt owns no writer reference across an await or during cancellation.
struct RestFlight {
    id: String,
    method: Method,
    route: &'static str,
    body_allowed: bool,
    start: Instant,
    status: Option<u16>,
    complete: bool,
}

impl RestFlight {
    fn start(
        method: Method,
        path: &str,
        headers: &HeaderMap,
        body: Option<&[u8]>,
        ticket: Option<&Ticket>,
    ) -> Option<Self> {
        let writer = flight()?;
        let (route, body_allowed) = flight_route(path);
        let this = Self {
            id: connection_id(),
            method,
            route,
            body_allowed,
            start: Instant::now(),
            status: None,
            complete: false,
        };
        let event = this.event("wire.http.request");
        this.emit(&writer, event, headers, body, ticket);
        Some(this)
    }

    fn event(&self, name: &'static str) -> Event {
        let mut event = Event::new(name);
        event.request_id = Some(self.id.clone());
        event.attrs = serde_json::json!({
            "conn_id": self.id,
            "role": "rest",
            "method": self.method.as_str(),
            "path": self.route,
        });
        if name == "wire.http.response" {
            event.attrs["duration_ms"] = serde_json::json!(
                u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
            );
            if let Some(status) = self.status {
                event.attrs["status"] = serde_json::json!(status);
                if status >= 400 {
                    event.severity = Severity::Error;
                }
            }
        }
        event
    }

    fn emit(
        &self,
        writer: &flight_recorder::FlightWriter,
        mut event: Event,
        headers: &HeaderMap,
        body: Option<&[u8]>,
        ticket: Option<&Ticket>,
    ) {
        let mut payload = None;
        if capture_content(writer) {
            let ticket = ticket.map(Ticket::expose);
            let cleaned_headers = redact_http_headers(
                headers
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_bytes())),
            )
            .into_iter()
            .map(|(name, value)| {
                // Do not keep unstructured or unknown header values from the peer.
                let value = if matches!(name.as_str(), "accept" | "content-type" | "content-length")
                    && !ticket.is_some_and(|ticket| value.contains(ticket))
                {
                    value
                } else {
                    flight_recorder::redact::REDACTED.to_owned()
                };
                (name, Value::String(value))
            })
            .collect::<serde_json::Map<_, _>>();
            event.attrs["headers"] = Value::Object(cleaned_headers);
            if self.body_allowed
                && self.status.is_none_or(|status| status < 400)
                && let Some(bytes) = body
                && let Ok(value) = serde_json::from_slice::<Value>(bytes)
                // The gateway may echo a ticket under a field without a credential name.
                && !ticket.is_some_and(|ticket| has_literal(&value, ticket))
            {
                payload = Some((value, bytes.len()));
            }
        }
        emit_payload(writer, event, "body", payload);
    }

    fn complete(&mut self, headers: &HeaderMap, body: &[u8], ticket: Option<&Ticket>) {
        self.complete = true;
        if let Some(writer) = flight() {
            self.emit(
                &writer,
                self.event("wire.http.response"),
                headers,
                Some(body),
                ticket,
            );
        }
    }
}

impl Drop for RestFlight {
    fn drop(&mut self) {
        if !self.complete
            && let Some(writer) = flight()
        {
            let mut event = self.event("wire.http.response");
            event.error_kind = Some("incomplete_http_exchange");
            emit_payload(&writer, event, "body", None);
        }
    }
}

/// Only typed routes expose bodies. Settings, OAuth, tickets, and opaque path segments can
/// put secrets in position-dependent fields, so retain the route template and status alone.
fn flight_route(path: &str) -> (&'static str, bool) {
    let route = path.split_once('?').map_or(path, |(route, _)| route);
    match route {
        "/api/config" => ("/api/config", false),
        "/api/config/schema" => ("/api/config/schema", false),
        "/api/config/defaults" => ("/api/config/defaults", false),
        "/api/env" => ("/api/env", false),
        "/api/model/info" => ("/api/model/info", true),
        "/api/model/options" => ("/api/model/options", true),
        "/api/model/auxiliary" => ("/api/model/auxiliary", true),
        "/api/model/moa" => ("/api/model/moa", true),
        "/api/model/set" => ("/api/model/set", true),
        "/api/tools/terminal/backends" => ("/api/tools/terminal/backends", true),
        "/api/dashboard/themes" => ("/api/dashboard/themes", true),
        "/api/memory" => ("/api/memory", false),
        "/api/curator" => ("/api/curator", false),
        // What Hermes learned about a person: the route, never the body or the entry it names.
        "/api/learning/graph" => ("/api/learning/graph", false),
        "/api/learning/node" => ("/api/learning/node", false),
        // A shell hook is a command, and a command can hold a key: the route, never the body.
        "/api/ops/hooks" => ("/api/ops/hooks", false),
        // A webhook has a secret, and its address lets another program in: the route, never the rest.
        "/api/webhooks" => ("/api/webhooks", false),
        // Usage totals name the models and what was spent on them: the route, never the body.
        "/api/analytics/usage" => ("/api/analytics/usage", false),
        // Titles and first words of conversations: the route, never the body.
        "/api/sessions" => ("/api/sessions", false),
        _ => {
            let template = [
                ("/api/auth/", "/api/auth/*"),
                ("/api/providers/", "/api/providers/*"),
                ("/api/profiles/", "/api/profiles/*"),
                ("/api/mcp/", "/api/mcp/*"),
                ("/api/memory/", "/api/memory/*"),
                ("/api/curator/", "/api/curator/*"),
                ("/api/actions/", "/api/actions/*"),
                ("/api/plugins/kanban/", "/api/plugins/kanban/*"),
                ("/api/messaging/", "/api/messaging/*"),
                ("/api/sessions/", "/api/sessions/*"),
                ("/api/audio/", "/api/audio/*"),
                ("/api/pairing/", "/api/pairing/*"),
                ("/api/skills/", "/api/skills/*"),
                ("/api/cron/", "/api/cron/*"),
                ("/api/webhooks/", "/api/webhooks/*"),
                // Named routes of sub-agents can hold a key: the route, never the body.
                ("/api/delegation/", "/api/delegation/*"),
            ]
            .iter()
            .find(|(prefix, _)| route.starts_with(prefix))
            .map_or("/[redacted]", |(_, template)| *template);
            (template, false)
        }
    }
}

fn validate_path(path: &str) -> Result<(), RestError> {
    let uri: http::Uri = path
        .parse()
        .map_err(|_| RestError::BadBody("invalid route".into()))?;
    if !path.starts_with('/')
        || path.starts_with("//")
        || uri.scheme().is_some()
        || uri.authority().is_some()
        || path.contains('#')
    {
        return Err(RestError::BadBody("invalid route".into()));
    }
    Ok(())
}
pub(crate) fn map_reply(
    method: Method,
    path: &str,
    status: u16,
    bytes: Vec<u8>,
    ticket: Option<&str>,
) -> Result<Vec<u8>, RestError> {
    let detail = || {
        serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| {
            // Most routes explain a refusal in `detail`, some in `error.message`.
            let text = v
                .get("detail")
                .and_then(Value::as_str)
                .or_else(|| v.pointer("/error/message").and_then(Value::as_str));
            text.map(|text| {
                let text = ticket.map_or_else(
                    || text.to_owned(),
                    |ticket| text.replace(ticket, "<redacted>"),
                );
                if path.starts_with("/api/plugins/kanban/") {
                    text
                } else {
                    text.chars().take(200).collect::<String>()
                }
            })
        })
    };
    match status {
        200..=299 => Ok(bytes),
        401 => Err(RestError::Unauthorized),
        403 => Err(RestError::Forbidden {
            detail: detail().unwrap_or_default(),
        }),
        404 => Err(RestError::NotFound {
            route: format!(
                "{} {}",
                method.as_str(),
                path.split('?').next().unwrap_or(path)
            ),
        }),
        400..=499 => Err(RestError::Refused {
            status,
            detail: detail(),
        }),
        500..=599 => Err(RestError::Server { status }),
        _ => Err(RestError::BadBody("unexpected HTTP status".into())),
    }
}
fn dropped(sent: &AtomicBool) -> RestError {
    RestError::Dropped {
        sent: sent.load(Ordering::Relaxed),
    }
}
struct AbortConnection(tokio::task::JoinHandle<()>);
impl Drop for AbortConnection {
    fn drop(&mut self) {
        self.0.abort();
    }
}
struct CountWrites {
    stream: TcpStream,
    sent: Arc<AtomicBool>,
}
impl AsyncRead for CountWrites {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buffer)
    }
}
impl AsyncWrite for CountWrites {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, bytes);
        if matches!(result, Poll::Ready(Ok(n)) if n > 0) {
            self.sent.store(true, Ordering::Relaxed);
        }
        result
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[derive(thiserror::Error)]
pub enum RestError {
    #[error("origin must be loopback")]
    NotLoopback,
    #[error("HTTPS is not supported")]
    TlsNotSupported,
    #[error("could not authenticate")]
    Ticket(TicketError),
    #[error("connection failed")]
    Connect(io::Error),
    #[error("request timed out")]
    Timeout { sent: bool },
    #[error("connection dropped")]
    Dropped { sent: bool },
    #[error("unauthorized")]
    Unauthorized,
    #[error("forbidden")]
    Forbidden { detail: String },
    #[error("route not found")]
    NotFound { route: String },
    #[error("request refused")]
    Refused { status: u16, detail: Option<String> },
    #[error("server error")]
    Server { status: u16 },
    #[error("response body too large")]
    BodyTooLarge,
    #[error("invalid response body")]
    BadBody(String),
}
impl std::fmt::Debug for RestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ticket(_) => f.write_str("Ticket(<redacted>)"),
            Self::Connect(_) => f.write_str("Connect"),
            Self::Timeout { sent } => f.debug_struct("Timeout").field("sent", sent).finish(),
            Self::Dropped { sent } => f.debug_struct("Dropped").field("sent", sent).finish(),
            Self::Forbidden { .. } => f.write_str("Forbidden(<redacted>)"),
            Self::NotFound { .. } => f.write_str("NotFound"),
            Self::Refused { status, .. } => {
                f.debug_struct("Refused").field("status", status).finish()
            }
            Self::Server { status } => f.debug_struct("Server").field("status", status).finish(),
            Self::BadBody(_) => f.write_str("BadBody"),
            _ => std::fmt::Display::fmt(self, f),
        }
    }
}
impl RestError {
    pub fn outcome_unknown(&self) -> bool {
        matches!(
            self,
            Self::Timeout { sent: true } | Self::Dropped { sent: true }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::flight_route;

    #[test]
    fn a_key_of_a_toolset_leaves_neither_its_route_nor_its_body() {
        for route in ["env", "provider", "config?profile=work"] {
            assert_eq!(
                flight_route(&format!("/api/tools/toolsets/web/{route}")),
                ("/[redacted]", false)
            );
        }
    }

    #[test]
    fn a_route_of_a_sub_agent_never_leaves_its_body() {
        for route in ["routing", "backend", "backends/model_map"] {
            assert_eq!(
                flight_route(&format!("/api/delegation/{route}")),
                ("/api/delegation/*", false)
            );
        }
    }

    #[test]
    fn the_command_of_a_hook_is_in_no_recording() {
        assert_eq!(
            flight_route("/api/ops/hooks?profile=work"),
            ("/api/ops/hooks", false)
        );
    }

    #[test]
    fn a_webhook_is_in_no_recording_of_a_request() {
        for (path, route) in [
            ("/api/webhooks?profile=work", "/api/webhooks"),
            ("/api/webhooks/alerts?profile=work", "/api/webhooks/*"),
            (
                "/api/webhooks/alerts/enabled?profile=work",
                "/api/webhooks/*",
            ),
        ] {
            assert_eq!(flight_route(path), (route, false));
        }
    }

    #[test]
    fn pending_memory_requests_leave_no_id_profile_or_text_in_a_recording() {
        for route in [
            "/api/memory/pending?profile=work",
            "/api/memory/pending/1234abcd/approve?profile=work",
            "/api/memory/pending/all/discard?profile=work",
        ] {
            assert_eq!(flight_route(route), ("/api/memory/*", false));
        }
    }

    #[test]
    fn usage_totals_keep_their_route_and_never_their_body() {
        assert_eq!(
            flight_route("/api/analytics/usage?days=30"),
            ("/api/analytics/usage", false)
        );
        for query in [
            "graph?profile=work",
            "node?id=memory%3Amemory%3A0%3Aabc&profile=work",
        ] {
            let route = flight_route(&format!("/api/learning/{query}")).0;
            assert!(!route.contains(['?', '%']) && route.starts_with("/api/learning/"));
            assert!(!flight_route(&format!("/api/learning/{query}")).1);
        }
        // What a person looks for, and what was said about it.
        assert_eq!(
            flight_route("/api/sessions/search?q=zebra%20deploy&limit=100"),
            ("/api/sessions/*", false)
        );
        // A neighbouring route that nobody registered stays hidden whole.
        assert_eq!(flight_route("/api/analytics/other"), ("/[redacted]", false));
    }
}
