//! Open the session socket and finish the opening handshake.
//!
//! Local sockets use plain TCP; remote sockets use verified TLS.

use std::time::Duration;

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use hermes_contract::{
    methods::{
        canonical::{client_hello, runtime_describe},
        legacy::client_capabilities,
    },
    native::NativeMethod,
};
use serde_json::Value;
use tokio_tungstenite::tungstenite::{
    Error as WsError, Message,
    client::IntoClientRequest,
    error::ProtocolError,
    protocol::{WebSocketConfig, frame::coding::CloseCode},
};

use crate::discovery::{Endpoint, ProfileId};
use crate::record::{FlightRole, FlightSocket, Recorder};
use crate::rpc::parse_frame;
use crate::ticket::Ticket;
use hermes_contract::schemas::{
    CanonicalClientIdentity, ClientCapabilitiesParams, ClientCapabilitiesResult, ClientHelloParams,
    GatewayReadyPayload, RuntimeDescribeResult, SessionResumedResult,
};

pub type WsStreamInner =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
pub type WsSink = SplitSink<WsStreamInner, Message>;
pub type WsStream = SplitStream<WsStreamInner>;

/// Identity expectations for an opened session socket.
#[derive(Debug, Clone)]
pub enum ExpectedIdentity {
    Unknown,
    Known {
        instance_id: String,
        profile_id: Option<ProfileId>,
    },
}

/// `http` becomes `ws` and gains `/api/ws`. `https` becomes `wss`.
pub fn ws_url(api_origin: &str) -> String {
    format!("{}/api/ws", api_origin.replacen("http", "ws", 1))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectOptions {
    pub timeout: Duration,
}

impl Default for ConnectOptions {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(15),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConnectError {
    UpgradeRejected { status: Option<u16> },
    SubprotocolMismatch,
    WrongPurpose,
    Timeout,
    TlsNotSupported,
    Io(std::io::ErrorKind),
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UpgradeRejected {
                status: Some(status),
            } => {
                write!(f, "the gateway refused the connection (HTTP {status})")
            }
            Self::UpgradeRejected { status: None } => {
                f.write_str("the gateway refused the connection")
            }
            Self::SubprotocolMismatch => {
                f.write_str("the gateway answered with a different protocol")
            }
            Self::WrongPurpose => f.write_str(
                "the ticket was made for dashboard requests, not for the session socket",
            ),
            Self::Timeout => f.write_str("the gateway did not finish the connection in time."),
            Self::TlsNotSupported => {
                f.write_str("the gateway address uses HTTPS, which Talaria does not open.")
            }
            Self::Io(_) => f.write_str("the connection to the gateway failed."),
        }
    }
}

impl ConnectError {
    pub fn next_step(&self) -> &'static str {
        match self {
            Self::UpgradeRejected { .. } => {
                "The gateway refused the connection. Try again with a new ticket; if it keeps failing, run `hermes gateway status`."
            }
            Self::SubprotocolMismatch => {
                "Update or restart Hermes and Talaria so their versions match."
            }
            Self::WrongPurpose => "Report a bug.",
            Self::Timeout | Self::Io(_) => "Try again.",
            Self::TlsNotSupported => {
                "Talaria supports only a gateway on this machine over plain HTTP."
            }
        }
    }
}

pub async fn connect(endpoint: &Endpoint, ticket: Ticket) -> Result<Connection, ConnectError> {
    connect_with(endpoint, ticket, &ConnectOptions::default()).await
}

pub async fn connect_with(
    endpoint: &Endpoint,
    ticket: Ticket,
    options: &ConnectOptions,
) -> Result<Connection, ConnectError> {
    if ticket.purpose() != crate::ticket::Purpose::Interactive {
        return Err(ConnectError::WrongPurpose);
    }
    if endpoint.api_origin().starts_with("https://") {
        return Err(ConnectError::TlsNotSupported);
    }
    tokio::time::timeout(options.timeout, async {
        let authority = endpoint
            .api_origin()
            .strip_prefix("http://")
            .ok_or(ConnectError::Io(std::io::ErrorKind::InvalidInput))?;
        let address: std::net::SocketAddr = authority
            .parse()
            .map_err(|_| ConnectError::Io(std::io::ErrorKind::InvalidInput))?;
        let socket = open_tcp(address)
            .await
            .map_err(|err| ConnectError::Io(err.kind()))?;
        let mut request = ws_url(endpoint.api_origin())
            .into_client_request()
            .map_err(map_upgrade_error)?;
        let protocols = format!(
            "hermes-gateway-v1, hermes-gateway-ticket.{}",
            ticket.expose()
        );
        request.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            protocols
                .parse()
                .map_err(|_| ConnectError::Io(std::io::ErrorKind::InvalidInput))?,
        );
        let config = WebSocketConfig::default()
            .max_message_size(Some(8 * 1024 * 1024))
            .max_frame_size(Some(8 * 1024 * 1024));
        let (socket, response) = tokio_tungstenite::client_async_with_config(
            request,
            tokio_tungstenite::MaybeTlsStream::Plain(socket),
            Some(config),
        )
        .await
        .map_err(map_upgrade_error)?;
        if response
            .headers()
            .get("Sec-WebSocket-Protocol")
            .and_then(|h| h.to_str().ok())
            != Some("hermes-gateway-v1")
        {
            return Err(ConnectError::SubprotocolMismatch);
        }
        let (sink, stream) = socket.split();
        let (instance_id, profile_id) = match ticket.identity() {
            Some((instance, profile)) => (instance.to_owned(), Some(profile.clone())),
            None => (endpoint.instance_id().to_owned(), None),
        };
        Ok(Connection {
            sink,
            stream,
            instance_id,
            profile_id,
            client_activity: false,
            next_request_id: 1,
            buffered: Vec::new(),
            recorder: None,
            flight: FlightSocket::open(Some(ticket.expose())),
            identity_unknown: false,
            param_injector: None,
        })
    })
    .await
    .map_err(|_| ConnectError::Timeout)?
}

/// Open the TCP connection under a gateway socket.
///
/// By default TCP holds a small message back until the one before it is acknowledged, so the
/// second of two quick messages would reach a remote gateway a whole round trip late.
pub(crate) async fn open_tcp(
    address: impl tokio::net::ToSocketAddrs,
) -> std::io::Result<tokio::net::TcpStream> {
    let stream = tokio::net::TcpStream::connect(address).await?;
    // Without it the connection is only slower.
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

fn map_upgrade_error(error: WsError) -> ConnectError {
    match error {
        WsError::Http(response) => ConnectError::UpgradeRejected {
            status: Some(response.status().as_u16()),
        },
        WsError::Protocol(ProtocolError::SecWebSocketSubProtocolError(_)) => {
            ConnectError::SubprotocolMismatch
        }
        WsError::Io(err) => ConnectError::Io(err.kind()),
        _ => ConnectError::Io(std::io::ErrorKind::InvalidData),
    }
}

/// The two failure lines the example prints.
pub fn format_failure(step: &str, message: &str, next_step: &str) -> String {
    format!("ATTACH FAILED at {step}: {message}\nNext step: {next_step}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandshakeOptions {
    pub ready_timeout: Duration,
    pub call_timeout: Duration,
}

impl Default for HandshakeOptions {
    fn default() -> Self {
        Self {
            ready_timeout: Duration::from_secs(15),
            call_timeout: Duration::from_secs(15),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Handshake {
    pub ready: GatewayReadyPayload,
    pub describe: RuntimeDescribeResult,
    pub server_requests: Option<ClientCapabilitiesResult>,
    pub timings: HandshakeTimings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandshakeTimings {
    pub ready: Duration,
    pub capabilities: Duration,
    pub describe: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Closed {
    Overloaded,
    Dropped,
}

impl std::fmt::Display for Closed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Overloaded => {
                f.write_str("the gateway closed the connection because it could not keep up")
            }
            Self::Dropped => f.write_str("the connection ended during the handshake"),
        }
    }
}

impl Closed {
    pub fn next_step(self) -> &'static str {
        match self {
            Self::Overloaded => "Try again; if it repeats, run `hermes gateway status`.",
            Self::Dropped => "Try again.",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HandshakeError {
    ReadyTimeout,
    CallTimeout { method: &'static str },
    BadReady,
    BadFrame,
    NotSessionAuthority,
    IdentityChanged,
    BadDescribe,
    DescribeFailed { code: i64, reason: Option<String> },
    Closed(Closed),
    Io(std::io::ErrorKind),
}

impl std::fmt::Display for HandshakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ReadyTimeout => f.write_str("the gateway did not send gateway.ready in time."),
            Self::CallTimeout { method } => {
                write!(f, "the gateway did not answer {method} in time.")
            }
            Self::BadReady => {
                f.write_str("the gateway sent a gateway.ready frame Talaria could not use.")
            }
            Self::BadFrame => f.write_str("the gateway sent a frame Talaria could not read."),
            Self::NotSessionAuthority => {
                f.write_str("the gateway did not offer a session-authority connection.")
            }
            Self::IdentityChanged => {
                f.write_str("the gateway identity changed during the handshake.")
            }
            Self::BadDescribe => {
                f.write_str("the gateway sent a runtime.describe reply Talaria could not use.")
            }
            Self::DescribeFailed { .. } => f.write_str("the gateway refused runtime.describe."),
            Self::Closed(closed) => write!(f, "{closed}"),
            Self::Io(_) => f.write_str("the handshake connection failed."),
        }
    }
}

impl HandshakeError {
    pub fn next_step(&self) -> &'static str {
        match self {
            Self::ReadyTimeout | Self::CallTimeout { .. } | Self::Io(_) => "Try again.",
            Self::BadReady | Self::BadFrame | Self::BadDescribe | Self::DescribeFailed { .. } => {
                "Update Hermes and try again."
            }
            Self::NotSessionAuthority => "Restart the gateway and try again.",
            Self::IdentityChanged => "Discover the gateway again.",
            Self::Closed(closed) => closed.next_step(),
        }
    }
}

enum FrameError {
    Closed(Closed),
    Io(std::io::ErrorKind),
}

/// An open session socket after the WebSocket upgrade.
///
/// Every text frame this unit sends goes through `queue_text`. Every text
/// frame it reads goes through `next_text`. These are the recording taps.
pub struct Connection {
    sink: WsSink,
    stream: WsStream,
    instance_id: String,
    profile_id: Option<ProfileId>,
    client_activity: bool,
    next_request_id: u64,
    buffered: Vec<String>,
    recorder: Option<(Recorder, u64)>,
    flight: Option<FlightSocket>,
    identity_unknown: bool,
    param_injector: Option<crate::remote::ParamInjector>,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Connection")
    }
}

impl Connection {
    /// Wrap an upgraded socket before its handshake.
    pub fn from_websocket(socket: WsStreamInner, identity: ExpectedIdentity) -> Self {
        Self::from_websocket_with_ticket(socket, identity, None)
    }

    pub(crate) fn from_websocket_with_ticket(
        socket: WsStreamInner,
        identity: ExpectedIdentity,
        ticket: Option<&str>,
    ) -> Self {
        let (instance_id, profile_id, identity_unknown) = match identity {
            ExpectedIdentity::Unknown => (String::new(), None, true),
            ExpectedIdentity::Known {
                instance_id,
                profile_id,
            } => (instance_id, profile_id, false),
        };
        let (sink, stream) = socket.split();
        Self {
            sink,
            stream,
            instance_id,
            profile_id,
            identity_unknown,
            client_activity: false,
            param_injector: None,
            next_request_id: 1,
            buffered: Vec::new(),
            recorder: None,
            flight: FlightSocket::open(ticket),
        }
    }

    pub(crate) fn set_param_injector(&mut self, injector: crate::remote::ParamInjector) {
        self.param_injector = Some(injector);
    }

    pub(crate) async fn request_raw(
        &mut self,
        method: &str,
        mut params: Value,
    ) -> Result<Value, HandshakeError> {
        if let Some(injector) = &self.param_injector {
            injector(method, &mut params);
        }
        let id = self.next_request_id;
        self.next_request_id += 1;
        self.send_text(
            serde_json::json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
                .to_string(),
        )
        .await?;
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                let (raw, frame) = read_frame(self).await?;
                if frame["id"] == id && is_reply(&frame) {
                    return Ok(frame);
                }
                self.buffered.push(raw);
            }
        })
        .await
        .map_err(|_| HandshakeError::CallTimeout {
            method: "session.list",
        })?
    }

    /// Record every handshake frame this connection reads or writes, tagged with
    /// `generation`. `GatewayDial::on_connect` calls this per connection.
    pub fn set_recorder(&mut self, recorder: Recorder, generation: u64) {
        self.recorder = Some((recorder, generation));
    }

    /// Tag recording for an auxiliary connection before the Hermes handshake.
    pub fn set_flight_role(&mut self, role: FlightRole) {
        if let Some(flight) = &mut self.flight {
            flight.role = role;
        }
    }

    pub fn into_parts(self) -> ConnectionParts {
        ConnectionParts {
            sink: self.sink,
            stream: self.stream,
            instance_id: self.instance_id,
            profile_id: self.profile_id,
            client_activity: self.client_activity,
            next_request_id: self.next_request_id,
            buffered: self.buffered,
            recorder: self.recorder.map(|(recorder, _)| recorder),
            flight: self.flight,
            param_injector: self.param_injector,
        }
    }

    async fn queue_text(&mut self, text: String) -> Result<(), FrameError> {
        if let Some((recorder, generation)) = &self.recorder {
            recorder.record_outbound(*generation, &text);
        }
        if let Some(flight) = &self.flight {
            flight.outbound(&text);
        }
        let result = self
            .sink
            .feed(Message::Text(text.into()))
            .await
            .map_err(frame_error);
        if result.is_err() {
            self.disconnect_flight("write_error");
        }
        result
    }

    async fn send_text(&mut self, text: String) -> Result<(), FrameError> {
        self.queue_text(text).await?;
        self.sink.flush().await.map_err(|error| {
            self.disconnect_flight("write_error");
            frame_error(error)
        })
    }

    async fn next_text(&mut self) -> Result<Option<String>, FrameError> {
        loop {
            match self.stream.next().await {
                Some(Ok(Message::Text(text))) => {
                    if let Some((recorder, generation)) = &self.recorder {
                        recorder.record_inbound(*generation, &text);
                    }
                    if let Some(flight) = &self.flight {
                        flight.inbound(text.as_bytes());
                    }
                    return Ok(Some(text.to_string()));
                }
                Some(Ok(Message::Close(frame))) => {
                    self.disconnect_flight("closed_during_handshake");
                    return Err(FrameError::Closed(
                        if frame.is_some_and(|frame| frame.code == CloseCode::Error) {
                            Closed::Overloaded
                        } else {
                            Closed::Dropped
                        },
                    ));
                }
                Some(Ok(_)) => {}
                Some(Err(err)) => {
                    self.disconnect_flight("read_error");
                    return Err(frame_error(err));
                }
                None => {
                    self.disconnect_flight("eof_during_handshake");
                    return Ok(None);
                }
            }
        }
    }

    fn disconnect_flight(&mut self, reason: &str) {
        if let Some(flight) = self.flight.take() {
            flight.disconnect(reason, true);
        }
    }
}

/// What the next unit needs to keep reading the same socket.
pub struct ConnectionParts {
    pub sink: WsSink,
    pub stream: WsStream,
    pub instance_id: String,
    pub profile_id: Option<ProfileId>,
    /// Only the initial negotiation can opt this connection into activity reports.
    pub client_activity: bool,
    pub next_request_id: u64,
    pub buffered: Vec<String>,
    /// The connection's recorder, passed on so the channel records after hand-over.
    pub recorder: Option<Recorder>,
    pub(crate) flight: Option<FlightSocket>,
    /// Optional routing policy, installed by the client actor for every generation.
    pub param_injector: Option<crate::remote::ParamInjector>,
}

impl ConnectionParts {
    /// Build parts from a socket pair. The identity is empty.
    #[doc(hidden)]
    pub fn for_test(
        sink: WsSink,
        stream: WsStream,
        next_request_id: u64,
        buffered: Vec<String>,
    ) -> Self {
        Self {
            sink,
            stream,
            instance_id: String::new(),
            profile_id: None,
            client_activity: false,
            next_request_id,
            buffered,
            recorder: None,
            flight: None,
            param_injector: None,
        }
    }
}

pub async fn handshake(conn: &mut Connection) -> Result<Handshake, HandshakeError> {
    handshake_with(conn, &HandshakeOptions::default()).await
}

pub async fn handshake_with(
    conn: &mut Connection,
    options: &HandshakeOptions,
) -> Result<Handshake, HandshakeError> {
    let started = tokio::time::Instant::now();
    let ready = tokio::time::timeout(options.ready_timeout, async {
        loop {
            let (raw, value) = read_frame(conn).await?;
            if value["method"] == "event" && value["params"]["type"] == "gateway.ready" {
                let mut payload = value["params"]["payload"].clone();
                hermes_contract::overrides::skin_payload_lenient(&mut payload);
                let ready: GatewayReadyPayload =
                    serde_json::from_value(payload).map_err(|_| HandshakeError::BadReady)?;
                if ready.session_authority != Some(true) {
                    return Err(HandshakeError::NotSessionAuthority);
                }
                return Ok(ready);
            }
            if value.get("method").is_some() {
                conn.buffered.push(raw);
            } else if !is_reply(&value) {
                return Err(HandshakeError::BadFrame);
            }
        }
    })
    .await
    .map_err(|_| HandshakeError::ReadyTimeout)??;
    let ready_time = started.elapsed();
    let started = tokio::time::Instant::now();
    let mut next_id = 1u64;
    let capabilities_params = || ClientCapabilitiesParams {
        client: None,
        desktop_local: false,
        device: hermes_contract::schemas::Device::Null,
        server_requests: true,
    };
    let server_requests = if ready.resumed_handshake == Some(true) {
        let hello_id = next_id;
        next_id += 1;
        let reply = call::<client_hello::Marker>(
            conn,
            hello_id,
            ClientHelloParams {
                capabilities: Some(capabilities_params()),
                replay_budget_bytes: None,
                replay_epoch: None,
                session_epochs: std::collections::HashMap::new(),
                session_profiles: std::collections::HashMap::new(),
                watermarks: std::collections::HashMap::new(),
            },
            options.call_timeout,
        )
        .await?;
        if let Some(error) = reply.get("error") {
            if error["code"].as_i64() == Some(-32601) {
                let caps_id = next_id;
                next_id += 1;
                legacy_capabilities(conn, caps_id, capabilities_params(), options.call_timeout)
                    .await?
            } else {
                return Err(HandshakeError::BadFrame);
            }
        } else {
            let resumed: SessionResumedResult = serde_json::from_value(reply["result"].clone())
                .map_err(|_| HandshakeError::BadFrame)?;
            Some(resumed.capabilities_result)
        }
    } else {
        let caps_id = next_id;
        next_id += 1;
        legacy_capabilities(conn, caps_id, capabilities_params(), options.call_timeout).await?
    };
    // Older gateways can reject the identity field. Keep it out of the negotiation
    // and flush both requests together. The describe call skips unrelated replies,
    // including identity errors, and its deadline also bounds a silent peer.
    let identity_id = next_id;
    next_id += 1;
    let identity = request::<client_capabilities::Marker>(
        identity_id,
        ClientCapabilitiesParams {
            client: Some(CanonicalClientIdentity {
                name: "talaria".into(),
                version: Some(env!("CARGO_PKG_VERSION").into()),
                kind: Some("tui".into()),
            }),
            ..capabilities_params()
        },
    )?;
    conn.next_request_id = next_id;
    if let Ok(sent) = tokio::time::timeout(options.call_timeout, conn.queue_text(identity)).await {
        sent?;
    }
    let capabilities_time = started.elapsed();
    let started = tokio::time::Instant::now();
    let describe_id = next_id;
    let value = call::<runtime_describe::Marker>(
        conn,
        describe_id,
        hermes_contract::schemas::RuntimeDescribeParams(serde_json::Map::new()),
        options.call_timeout,
    )
    .await?;
    if let Some(error) = value.get("error") {
        let code = error["code"].as_i64().ok_or(HandshakeError::BadDescribe)?;
        let reason = error["data"]["reason"]
            .as_str()
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 80
                    && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
            .map(str::to_owned);
        return Err(HandshakeError::DescribeFailed { code, reason });
    }
    // Keep a required JSON value distinct from a missing field, which serde's
    // generic JSON value decoder otherwise accepts as null.
    if value["result"].get("session_create").is_none() {
        return Err(HandshakeError::BadDescribe);
    }
    let mut result = value["result"].clone();
    hermes_contract::overrides::skin_payload_lenient(&mut result);
    let describe: RuntimeDescribeResult =
        serde_json::from_value(result).map_err(|_| HandshakeError::BadDescribe)?;
    if !conn.identity_unknown
        && (describe.instance_id != conn.instance_id
            || conn
                .profile_id
                .as_ref()
                .is_some_and(|profile| profile.as_ref() != describe.profile_id))
    {
        return Err(HandshakeError::IdentityChanged);
    }
    if conn.identity_unknown {
        conn.instance_id = describe.instance_id.clone();
        conn.identity_unknown = false;
    }
    if conn.profile_id.is_none() {
        conn.profile_id = Some(ProfileId::from(describe.profile_id.clone()));
    }
    conn.client_activity = server_requests
        .as_ref()
        .is_some_and(|caps| caps.client_activity);
    Ok(Handshake {
        ready,
        describe,
        server_requests,
        timings: HandshakeTimings {
            ready: ready_time,
            capabilities: capabilities_time,
            describe: started.elapsed(),
        },
    })
}

fn frame_error(error: WsError) -> FrameError {
    match error {
        WsError::Io(err) => FrameError::Io(err.kind()),
        _ => FrameError::Closed(Closed::Dropped),
    }
}

impl From<FrameError> for HandshakeError {
    fn from(error: FrameError) -> Self {
        match error {
            FrameError::Closed(closed) => Self::Closed(closed),
            FrameError::Io(kind) => Self::Io(kind),
        }
    }
}

async fn read_frame(conn: &mut Connection) -> Result<(String, Value), HandshakeError> {
    let raw = conn
        .next_text()
        .await?
        .ok_or(HandshakeError::Closed(Closed::Dropped))?;
    let value = parse_frame(raw.as_bytes()).ok_or(HandshakeError::BadFrame)?;
    if !value.is_object() {
        return Err(HandshakeError::BadFrame);
    }
    Ok((raw, value))
}

fn is_reply(value: &Value) -> bool {
    value.get("id").is_some() && (value.get("result").is_some() || value.get("error").is_some())
}

async fn legacy_capabilities(
    conn: &mut Connection,
    id: u64,
    params: ClientCapabilitiesParams,
    timeout: Duration,
) -> Result<Option<ClientCapabilitiesResult>, HandshakeError> {
    match call::<client_capabilities::Marker>(conn, id, params, timeout).await {
        Ok(value) if value.get("error").is_none() => {
            Ok(serde_json::from_value(value["result"].clone()).ok())
        }
        Ok(_) | Err(HandshakeError::CallTimeout { .. }) => Ok(None),
        Err(err) => Err(err),
    }
}

fn request<M: NativeMethod>(id: u64, params: M::Params) -> Result<String, HandshakeError> {
    #[derive(serde::Serialize)]
    struct Request<P> {
        jsonrpc: &'static str,
        id: u64,
        method: &'static str,
        params: P,
    }
    serde_json::to_string(&Request {
        jsonrpc: "2.0",
        id,
        method: M::NAME,
        params,
    })
    .map_err(|_| HandshakeError::BadFrame)
}

async fn call<M: NativeMethod>(
    conn: &mut Connection,
    id: u64,
    params: M::Params,
    timeout: Duration,
) -> Result<Value, HandshakeError> {
    tokio::time::timeout(timeout, async {
        conn.next_request_id = id + 1;
        let text = request::<M>(id, params)?;
        conn.send_text(text).await?;
        loop {
            let (raw, value) = read_frame(conn).await?;
            if value.get("method").is_some() {
                conn.buffered.push(raw);
                continue;
            }
            if value["id"].as_u64() == Some(id) {
                // The method decides whether a matched but malformed reply is usable.
                return Ok(value);
            }
            if !is_reply(&value) {
                return Err(HandshakeError::BadFrame);
            }
        }
    })
    .await
    .map_err(|_| HandshakeError::CallTimeout { method: M::NAME })?
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn a_gateway_connection_sends_each_message_at_once() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let local = super::open_tcp(address).await.unwrap();
        assert!(local.nodelay().unwrap());

        let url = url::Url::parse(&format!("ws://{address}/api/ws")).unwrap();
        let remote = crate::remote::http::socket(&url, None).await.unwrap();
        let tokio_tungstenite::MaybeTlsStream::Plain(remote) = remote else {
            panic!("a ws:// address has no TLS");
        };
        assert!(remote.nodelay().unwrap());
    }
}
