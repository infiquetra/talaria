//! A credential-free release client. It shares neither gateway state nor a cookie jar.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::{Method, Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Empty, Limited};
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout_at};
use tokio_rustls::TlsConnector;
use url::{Position, Url};

use super::{Failure, Origin, Result, parse_tag};

const RELEASES: &str = "/infiquetra/talaria/releases/";
const NETWORK: Failure = Failure::operation(
    "Could not read the release over HTTPS.",
    "Check the connection and run talaria update --check.",
);
const LOCATION: Failure = Failure::operation(
    "Refused an unexpected release address.",
    "Check the release on GitHub.",
);
const TRUST: Failure = Failure::operation(
    "Could not verify the release server.",
    "Check the system's trusted certificates.",
);
const SIZE: Failure = Failure::operation(
    "Release file exceeds the size limit or is incomplete.",
    "Check the release files on GitHub.",
);

pub(super) struct Client<'a> {
    origin: &'a Origin,
    tls: TlsConnector,
    deadline: Instant,
}

impl<'a> Client<'a> {
    pub fn new(origin: &'a Origin) -> Result<Self> {
        let mut roots = rustls::RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        for cert in &origin.extra_roots {
            roots.add(cert.clone().into()).map_err(|_| TRUST)?;
        }
        if roots.is_empty() {
            return Err(TRUST);
        }
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|_| TRUST)?
        .with_root_certificates(roots)
        .with_no_client_auth();
        Ok(Self {
            origin,
            tls: TlsConnector::from(Arc::new(config)),
            deadline: Instant::now() + Duration::from_secs(120),
        })
    }

    // Read the tag directly from the redirect. Never fetch the release's HTML page.
    pub async fn latest(&self) -> Result<String> {
        let url = self
            .origin
            .base
            .join(&format!("{RELEASES}latest"))
            .map_err(|_| LOCATION)?;
        let response = timeout_at(self.deadline, self.request(&url, Method::HEAD))
            .await
            .map_err(|_| NETWORK)??;
        let target = self.redirect(&url, &response)?;
        if target.origin() != self.origin.base.origin() || target.query().is_some() {
            return Err(LOCATION);
        }
        let tag = target
            .path()
            .strip_prefix(&format!("{RELEASES}tag/"))
            .ok_or(LOCATION)?;
        parse_tag(tag).map_err(|_| LOCATION)
    }

    pub async fn download(&self, version: &str, file: &str, limit: usize) -> Result<Bytes> {
        let mut url = self
            .origin
            .base
            .join(&format!("{RELEASES}download/v{version}/{file}"))
            .map_err(|_| LOCATION)?;
        timeout_at(self.deadline, async {
            for _ in 0..=5 {
                let response = self.request(&url, Method::GET).await?;
                if response.status().is_redirection() {
                    url = self.redirect(&url, &response)?;
                    continue;
                }
                if response.status() != StatusCode::OK {
                    return Err(NETWORK);
                }
                if let Some(length) = response.headers().get(header::CONTENT_LENGTH)
                    && length
                        .to_str()
                        .ok()
                        .and_then(|s| s.parse::<usize>().ok())
                        .is_none_or(|n| n > limit)
                {
                    return Err(SIZE);
                }
                return Limited::new(response.into_body(), limit)
                    .collect()
                    .await
                    .map(|body| body.to_bytes())
                    .map_err(|_| SIZE);
            }
            Err(LOCATION)
        })
        .await
        .map_err(|_| NETWORK)?
    }

    fn redirect(&self, url: &Url, response: &Response<Incoming>) -> Result<Url> {
        if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            return Err(LOCATION);
        }
        let value = response
            .headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or(LOCATION)?;
        let target = url.join(value).map_err(|_| LOCATION)?;
        self.validate(&target)?;
        Ok(target)
    }

    fn validate(&self, url: &Url) -> Result<()> {
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || url.port() != self.origin.base.port()
            || !self
                .origin
                .allowed_hosts
                .iter()
                .any(|host| Some(host.as_str()) == url.host_str())
        {
            return Err(LOCATION);
        }
        Ok(())
    }

    async fn request(&self, url: &Url, method: Method) -> Result<Response<Incoming>> {
        self.validate(url)?;
        let host = url.host_str().ok_or(LOCATION)?;
        let name = ServerName::try_from(host.to_owned()).map_err(|_| LOCATION)?;
        let socket = TcpStream::connect((host, url.port_or_known_default().ok_or(LOCATION)?))
            .await
            .map_err(|_| NETWORK)?;
        let stream = self.tls.connect(name, socket).await.map_err(|_| TRUST)?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|_| NETWORK)?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        // Rebuild even on same-host redirects. Never echo response headers or signed URLs.
        let request = Request::builder()
            .method(method)
            .uri(&url[Position::BeforePath..Position::AfterQuery])
            .header(
                header::HOST,
                &url[Position::BeforeHost..Position::AfterPort],
            )
            .header(
                header::USER_AGENT,
                concat!("talaria/", env!("CARGO_PKG_VERSION")),
            )
            .header(header::CONNECTION, "close")
            .body(Empty::<Bytes>::new())
            .map_err(|_| LOCATION)?;
        sender.send_request(request).await.map_err(|_| NETWORK)
    }
}
