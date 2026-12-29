use hermes_client::remote::{RemoteConfig, RemoteName, TokenSet, TokenStore};
use hermes_client::{
    RestClient, RestOptions, Ticket, TicketError, TicketMinter,
    audio_api::{AUDIO_LIMIT, AudioRelay, RESPONSE_LIMIT},
};
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn audio_deadline_is_longer_than_the_json_helper_deadline() {
    let json_deadline = Duration::from_secs(15);
    assert_eq!(hermes_client::audio_api::DEADLINE, Duration::from_secs(120));
    assert!(hermes_client::audio_api::DEADLINE > json_deadline);
}

struct Minter;
impl TicketMinter for Minter {
    fn mint(&self) -> Pin<Box<dyn Future<Output = Result<Ticket, TicketError>> + Send + '_>> {
        Box::pin(async { Ticket::parse("local-secret".into()) })
    }
}

fn local(addr: std::net::SocketAddr) -> AudioRelay {
    AudioRelay::Local(Arc::new(
        RestClient::new(
            &format!("http://{addr}"),
            Arc::new(Minter),
            RestOptions {
                max_body: RESPONSE_LIMIT,
                ..RestOptions::default()
            },
        )
        .unwrap(),
    ))
}

async fn read_request(stream: &mut tokio::net::TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut buf = [0; 8192];
    loop {
        let n = stream.read(&mut buf).await.unwrap();
        assert!(n > 0);
        bytes.extend_from_slice(&buf[..n]);
        if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            let header = String::from_utf8_lossy(&bytes[..end]);
            let len = header
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length: ")
                        .and_then(|v| v.parse::<usize>().ok())
                })
                .unwrap_or(0);
            if bytes.len() >= end + 4 + len {
                break;
            }
        }
    }
    String::from_utf8(bytes).unwrap()
}
/// A bare `GET /`: the unsolicited request that reaches loopback listeners on a shared host. The
/// client under test never asks for the root path, so the request line alone tells the two apart.
fn is_root_probe(request: &str) -> bool {
    let mut parts = request.lines().next().unwrap_or_default().split(' ');
    parts.next() == Some("GET")
        && parts.next() == Some("/")
        && parts.next().is_some_and(|v| v.starts_with("HTTP/1."))
        && parts.next().is_none()
}

/// The next request from the client under test, with its connection. A root probe is answered
/// 404 and passed over, so it never takes a scripted reply. Anything else is returned for the
/// script to check, including a wrong route.
async fn client_request(listener: &tokio::net::TcpListener) -> (tokio::net::TcpStream, String) {
    loop {
        let (mut stream, _) = listener.accept().await.unwrap();
        let request = read_request(&mut stream).await;
        if !is_root_probe(&request) {
            return (stream, request);
        }
        // The sender may already have gone away.
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
    }
}

/// Sends the unsolicited request and leaves it waiting for its answer.
async fn send_root_probe(addr: std::net::SocketAddr) -> tokio::net::TcpStream {
    let mut probe = tokio::net::TcpStream::connect(addr).await.unwrap();
    probe
        .write_all(format!("GET / HTTP/1.1\r\nHost: {addr}\r\nAccept: */*\r\n\r\n").as_bytes())
        .await
        .unwrap();
    probe
}

/// The fixture saw the probe and turned it away instead of leaving it queued.
async fn assert_probe_refused(mut probe: tokio::net::TcpStream) {
    let mut answer = String::new();
    tokio::time::timeout(Duration::from_secs(5), probe.read_to_string(&mut answer))
        .await
        .expect("the fixture answers an unsolicited root request")
        .unwrap();
    assert!(answer.starts_with("HTTP/1.1 404 "), "{answer}");
}

async fn reply(stream: &mut tokio::net::TcpStream, status: u16, body: &str) {
    stream.write_all(format!("HTTP/1.1 {status} response\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
}

#[tokio::test]
async fn local_production_relay_uses_ticket_profile_and_data_urls() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = local(listener.local_addr().unwrap());
    let peer = tokio::spawn(async move {
        let (mut stream, request) = client_request(&listener).await;
        assert!(request.starts_with("POST /api/audio/transcribe?profile=work%2F%26+team "));
        assert!(
            request
                .to_ascii_lowercase()
                .contains("x-hermes-gateway-ticket: local-secret")
        );
        assert!(request.contains("data:audio/wav;base64,YXVkaW8="));
        reply(&mut stream, 200, r#"{"ok":true,"transcript":"hello"}"#).await;
        let (mut stream, request) = client_request(&listener).await;
        assert!(request.starts_with("POST /api/audio/speak?profile=work "));
        assert!(request.contains(r#""text":"hello""#));
        reply(
            &mut stream,
            200,
            r#"{"ok":true,"data_url":"data:audio/wav;base64,YXVkaW8="}"#,
        )
        .await;
    });
    assert_eq!(
        relay.transcribe("work/& team", b"audio").await.unwrap(),
        "hello"
    );
    assert_eq!(relay.speak("work", "hello").await.unwrap(), b"audio");
    peer.await.unwrap();
}

#[tokio::test]
async fn remote_authenticates_refreshes_and_redacts_errors() {
    bearer_refresh(false).await;
}

#[tokio::test]
async fn bearer_refresh_ignores_root_probes_before_and_between_requests() {
    bearer_refresh(true).await;
}

async fn bearer_refresh(probed: bool) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut probes = Vec::new();
    if probed {
        probes.push(send_root_probe(addr).await);
    }
    let temp = tempfile::tempdir().unwrap();
    let name = RemoteName::parse("work").unwrap();
    let store = TokenStore::new(temp.path(), name.clone());
    store
        .save(&TokenSet::for_test(
            "old-secret",
            "refresh-secret",
            i64::MAX,
            1,
        ))
        .unwrap();
    let relay = AudioRelay::Remote {
        config: RemoteConfig {
            name,
            base_url: format!("http://{}/prefix", listener.local_addr().unwrap())
                .parse()
                .unwrap(),
            provider: None,
        },
        store: store.clone(),
    };
    let peer = tokio::spawn(async move {
        let (mut s, req) = client_request(&listener).await;
        assert!(req.starts_with("POST /prefix/api/audio/speak?profile=p%2Fq "));
        assert!(
            req.to_ascii_lowercase()
                .contains("authorization: bearer old-secret")
        );
        // Queued before the reply goes out, so it is ahead of the client's next connection.
        let mut probes = Vec::new();
        if probed {
            probes.push(send_root_probe(addr).await);
        }
        reply(&mut s, 401, r#"{"detail":"old-secret"}"#).await;
        let (mut s, req) = client_request(&listener).await;
        assert!(req.starts_with("POST /prefix/auth/native/refresh "));
        assert!(req.contains("refresh-secret"));
        if probed {
            probes.push(send_root_probe(addr).await);
        }
        reply(&mut s, 200, r#"{"token_type":"Bearer","access_token":"new-secret","refresh_token":"next-secret","expires_at":4102444800,"provider":"basic","user_id":"fixture"}"#).await;
        let (mut s, req) = client_request(&listener).await;
        assert!(
            req.to_ascii_lowercase()
                .contains("authorization: bearer new-secret")
        );
        reply(&mut s, 403, r#"{"detail":"new-secret refresh-secret"}"#).await;
        probes
    });
    let err = relay.speak("p/q", "hello").await.unwrap_err();
    assert!(!err.contains("secret"));
    assert_eq!(
        store.load().unwrap().unwrap().access_for_test(),
        "new-secret"
    );
    probes.extend(peer.await.unwrap());
    assert_eq!(probes.len(), if probed { 3 } else { 0 });
    for probe in probes {
        assert_probe_refused(probe).await;
    }
}

#[tokio::test]
async fn remote_reads_a_child_session_with_the_selected_profile_after_refresh() {
    child_session_read(false).await;
}

#[tokio::test]
async fn the_archived_conversations_of_a_remote_keep_the_filter_in_the_address() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let temp = tempfile::tempdir().unwrap();
    let name = RemoteName::parse("work").unwrap();
    let store = TokenStore::new(temp.path(), name.clone());
    store
        .save(&TokenSet::for_test("good", "refresh", i64::MAX, 1))
        .unwrap();
    let cfg = RemoteConfig {
        name,
        base_url: format!("http://{}/prefix", listener.local_addr().unwrap())
            .parse()
            .unwrap(),
        provider: None,
    };
    let peer = tokio::spawn(async move {
        let (mut stream, request) = client_request(&listener).await;
        let route = "GET /prefix/api/sessions?archived=only&order=recent&limit=100&offset=200&profile=work%2F%26+team ";
        assert!(request.starts_with(route), "{request}");
        reply(&mut stream, 200, r#"{"sessions":[],"total":200}"#).await;
    });
    let answer = hermes_client::remote::archived_sessions(&cfg, &store, "work/& team", 200)
        .await
        .unwrap();
    assert_eq!(answer["total"], 200);
    peer.await.unwrap();
}

#[tokio::test]
async fn the_words_of_a_search_on_a_remote_arrive_as_they_were_typed() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let temp = tempfile::tempdir().unwrap();
    let name = RemoteName::parse("work").unwrap();
    let store = TokenStore::new(temp.path(), name.clone());
    store
        .save(&TokenSet::for_test("good", "refresh", i64::MAX, 1))
        .unwrap();
    let cfg = RemoteConfig {
        name,
        base_url: format!("http://{}/prefix", listener.local_addr().unwrap())
            .parse()
            .unwrap(),
        provider: None,
    };
    let peer = tokio::spawn(async move {
        let (mut stream, request) = client_request(&listener).await;
        let route = "GET /prefix/api/sessions/search?q=a%26b%20%22caf%C3%A9%22&limit=100&exclude_sources=cron,subagent,";
        assert!(request.starts_with(route), "{request}");
        let line = request.lines().next().unwrap_or_default();
        assert!(line.contains("&profile=team "), "{line}");
        reply(&mut stream, 200, r#"{"results":[]}"#).await;
    });
    let answer = hermes_client::remote::search_sessions(&cfg, &store, "team", "a&b \"caf\u{e9}\"")
        .await
        .unwrap();
    assert_eq!(answer["results"], serde_json::json!([]));
    peer.await.unwrap();
}

#[tokio::test]
async fn child_session_read_ignores_root_probes_before_and_between_requests() {
    child_session_read(true).await;
}

async fn child_session_read(probed: bool) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut probes = Vec::new();
    if probed {
        probes.push(send_root_probe(addr).await);
    }
    let temp = tempfile::tempdir().unwrap();
    let name = RemoteName::parse("work").unwrap();
    let store = TokenStore::new(temp.path(), name.clone());
    store
        .save(&TokenSet::for_test("stale", "refresh", i64::MAX, 1))
        .unwrap();
    let cfg = RemoteConfig {
        name,
        base_url: format!("http://{}/prefix", listener.local_addr().unwrap())
            .parse()
            .unwrap(),
        provider: None,
    };
    let peer = tokio::spawn(async move {
        let (mut stream, request) = client_request(&listener).await;
        let route = "GET /prefix/api/sessions/child_1?profile=work%2F%26+team ";
        assert!(request.starts_with(route));
        assert!(
            request
                .to_ascii_lowercase()
                .contains("authorization: bearer stale")
        );
        let mut probes = Vec::new();
        if probed {
            probes.push(send_root_probe(addr).await);
        }
        reply(&mut stream, 401, "{}").await;
        let (mut stream, request) = client_request(&listener).await;
        assert!(request.starts_with("POST /prefix/auth/native/refresh "));
        if probed {
            probes.push(send_root_probe(addr).await);
        }
        reply(&mut stream, 200, r#"{"token_type":"Bearer","access_token":"fresh","refresh_token":"next","expires_at":4102444800,"provider":"basic","user_id":"fixture"}"#).await;
        let (mut stream, request) = client_request(&listener).await;
        assert!(request.starts_with(route));
        assert!(
            request
                .to_ascii_lowercase()
                .contains("authorization: bearer fresh")
        );
        reply(&mut stream, 200, r#"{"id":"child_1","profile":"work/& team","model_config":{"_subagent_id":"sa-1","reasoning_config":{"effort":"max"}}}"#).await;
        probes
    });
    let session = hermes_client::remote::stored_child_session(
        &cfg,
        &store,
        "work/& team",
        "child_1",
        Duration::from_secs(2),
    )
    .await
    .unwrap();
    assert_eq!(session["model_config"]["reasoning_config"]["effort"], "max");
    probes.extend(peer.await.unwrap());
    assert_eq!(probes.len(), if probed { 3 } else { 0 });
    for probe in probes {
        assert_probe_refused(probe).await;
    }
}

#[tokio::test]
async fn caps_inputs_and_response_without_widening_ordinary_requests() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = local(listener.local_addr().unwrap());
    assert!(
        relay
            .transcribe("p", &vec![0; AUDIO_LIMIT + 1])
            .await
            .is_err()
    );
    assert!(relay.transcribe("p", &[]).await.is_err());
    let peer = tokio::spawn(async move {
        let (mut s, _) = client_request(&listener).await;
        s.write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                RESPONSE_LIMIT + 1
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    });
    assert!(relay.speak("p", "hi").await.is_err());
    peer.await.unwrap();
    let ordinary = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", ordinary.local_addr().unwrap())
        .parse()
        .unwrap();
    let peer = tokio::spawn(async move {
        let (mut stream, _) = client_request(&ordinary).await;
        let body = serde_json::json!({"auth_required": true, "auth_flows": ["native_pkce"], "padding": "x".repeat(1024 * 1024)}).to_string();
        let _ = stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            )
            .await;
        let _ = stream.write_all(body.as_bytes()).await;
    });
    assert!(hermes_client::remote::probe_status(&base).await.is_err());
    peer.await.unwrap();
}

#[tokio::test]
async fn local_audio_accepts_requests_larger_than_the_normal_json_limit() {
    large_upload(false).await;
}

#[tokio::test]
async fn large_upload_ignores_root_probes_before_and_during_the_request() {
    large_upload(true).await;
}

async fn large_upload(probed: bool) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let relay = local(addr);
    let mut probes = Vec::new();
    if probed {
        probes.push(send_root_probe(addr).await);
    }
    let peer = tokio::spawn(async move {
        let (mut stream, request) = client_request(&listener).await;
        assert!(request.len() > 8 * 1024 * 1024);
        let late = if probed {
            Some(send_root_probe(addr).await)
        } else {
            None
        };
        reply(&mut stream, 200, r#"{"transcript":"large"}"#).await;
        (listener, late)
    });
    assert_eq!(
        relay
            .transcribe("p", &vec![0; 7 * 1024 * 1024])
            .await
            .unwrap(),
        "large"
    );
    let (listener, late) = peer.await.unwrap();
    probes.extend(late);
    // The upload is the only scripted request, so the probe sent while it was in flight is
    // still queued. A fixture that keeps listening must turn it away as well.
    let idle = tokio::spawn(async move { client_request(&listener).await });
    assert_eq!(probes.len(), if probed { 2 } else { 0 });
    for probe in probes {
        assert_probe_refused(probe).await;
    }
    idle.abort();
}

/// The fixture skips only the bare root request. A wrong route from the real client still
/// reaches the script, where the route assertion rejects it.
#[tokio::test]
async fn a_wrong_route_from_the_real_client_still_reaches_the_script() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let relay = local(addr);
    let before = send_root_probe(addr).await;
    let peer = tokio::spawn(async move {
        let (mut stream, request) = client_request(&listener).await;
        reply(&mut stream, 404, "{}").await;
        request
    });
    // The script below expects a transcription; the client is asked to speak instead.
    assert!(relay.speak("work", "hello").await.is_err());
    let request = peer.await.unwrap();
    assert!(!is_root_probe(&request));
    assert!(!request.starts_with("POST /api/audio/transcribe?profile=work "));
    assert!(request.starts_with("POST /api/audio/speak?profile=work "));
    assert!(
        request
            .to_ascii_lowercase()
            .contains("x-hermes-gateway-ticket: local-secret")
    );
    assert_probe_refused(before).await;
}

#[test]
fn only_a_bare_root_get_counts_as_a_probe() {
    assert!(is_root_probe("GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"));
    assert!(is_root_probe("GET / HTTP/1.0\r\n\r\n"));
    for request in [
        "GET /prefix/api/sessions/child_1?profile=work HTTP/1.1\r\n\r\n",
        "GET /?profile=work HTTP/1.1\r\n\r\n",
        "POST / HTTP/1.1\r\n\r\n",
        "GET // HTTP/1.1\r\n\r\n",
        "GET / HTTP/2\r\n\r\n",
        "GET /\r\n\r\n",
        "",
    ] {
        assert!(!is_root_probe(request), "{request:?}");
    }
}

#[tokio::test]
async fn relay_deadline_covers_a_stalled_peer() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = local(listener.local_addr().unwrap());
    let (ready, wait) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(async move {
        let (_held, _) = client_request(&listener).await;
        let _ = ready.send(());
        std::future::pending::<()>().await;
    });
    let task = tokio::spawn(async move { relay.speak("p", "hi").await });
    wait.await.unwrap();
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(121)).await;
    assert!(task.await.unwrap().is_err());
    peer.abort();
}
