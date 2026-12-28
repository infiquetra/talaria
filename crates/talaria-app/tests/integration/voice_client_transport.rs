//! Worker-level checks using fake helpers and a loopback HTTP peer.
use hermes_client::{
    RestClient, RestOptions, Ticket, TicketError, TicketMinter, audio_api::AudioRelay,
};
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};
use talaria_app::{app::AppMessage, voice::relay::ClientAudio};
use talaria_core::voice::client::Input;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Minter;
impl TicketMinter for Minter {
    fn mint(&self) -> Pin<Box<dyn Future<Output = Result<Ticket, TicketError>> + Send + '_>> {
        Box::pin(async { Ticket::parse("fixture-ticket".into()) })
    }
}

fn relay(address: std::net::SocketAddr) -> AudioRelay {
    let client = RestClient::new(
        &format!("http://{address}"),
        Arc::new(Minter),
        RestOptions {
            get_deadline: Duration::from_secs(120),
            write_deadline: Duration::from_secs(120),
            max_body: 40 * 1024 * 1024,
        },
    )
    .unwrap();
    AudioRelay::Local(Arc::new(client))
}

const NOT_FOUND: &[u8] =
    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

/// A bare `GET /`: the unsolicited request that reaches loopback listeners on a shared host. The
/// relay client asks for `/api/audio/...` and always sends its ticket, so a request with a
/// ticket or other credentials is the client's even on the root route, and only an
/// unauthenticated root request is passed over.
fn is_root_probe(head: &[u8]) -> bool {
    let head = String::from_utf8_lossy(head);
    let mut lines = head.lines();
    let mut parts = lines.next().unwrap_or_default().split(' ');
    let bare_root = parts.next() == Some("GET")
        && parts.next() == Some("/")
        && parts.next().is_some_and(|v| v.starts_with("HTTP/1."))
        && parts.next().is_none();
    bare_root
        && !lines.any(|line| {
            line.split_once(':').is_some_and(|(name, _)| {
                let name = name.trim();
                name.eq_ignore_ascii_case("x-hermes-gateway-ticket")
                    || name.eq_ignore_ascii_case("authorization")
            })
        })
}

/// Reads until the blank line that ends the request head, or until the sender stops.
async fn read_head(stream: &mut tokio::net::TcpStream) -> std::io::Result<Vec<u8>> {
    let mut received = Vec::new();
    let mut buffer = [0; 4096];
    while !received.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut buffer).await?;
        if n == 0 {
            break;
        }
        received.extend_from_slice(&buffer[..n]);
    }
    Ok(received)
}

/// The next connection from the relay client, with the bytes already read from it: the request
/// head and whatever arrived with it. A root probe is answered 404 and passed over.
async fn relay_connection(listener: &tokio::net::TcpListener) -> (tokio::net::TcpStream, Vec<u8>) {
    loop {
        let (mut stream, _) = listener.accept().await.unwrap();
        let received = read_head(&mut stream).await.unwrap();
        if !is_root_probe(&received) {
            return (stream, received);
        }
        let _ = stream.write_all(NOT_FOUND).await;
    }
}

/// The first request to reach the relay's listener within `window` that is not a root probe, or
/// `None` when the relay was left alone. A connection that sends anything else, or nothing,
/// counts as contact. A failure to accept is returned as an error, never read as silence.
async fn relay_contact_within(
    listener: &tokio::net::TcpListener,
    window: Duration,
) -> std::io::Result<Option<String>> {
    let deadline = tokio::time::Instant::now() + window;
    loop {
        let Ok(accepted) = tokio::time::timeout_at(deadline, listener.accept()).await else {
            return Ok(None);
        };
        let (mut stream, _) = accepted?;
        let received = match tokio::time::timeout_at(deadline, read_head(&mut stream)).await {
            Ok(received) => received?,
            Err(_) => return Ok(Some("a connection that sent no complete request".into())),
        };
        if !is_root_probe(&received) {
            return Ok(Some(String::from_utf8_lossy(&received).into_owned()));
        }
        let _ = stream.write_all(NOT_FOUND).await;
    }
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

/// Sends the unsolicited request seen on loopback listeners and leaves it waiting for its answer.
async fn send_root_probe(address: std::net::SocketAddr) -> tokio::net::TcpStream {
    let mut probe = tokio::net::TcpStream::connect(address).await.unwrap();
    probe
        .write_all(format!("GET / HTTP/1.1\r\nHost: {address}\r\nAccept: */*\r\n\r\n").as_bytes())
        .await
        .unwrap();
    probe
}

#[tokio::test]
async fn remote_worker_refuses_before_starting_helper_or_contacting_relay() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    // A request nobody in this test sent must not read as the worker contacting the relay.
    let probe = send_root_probe(address).await;
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("started");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let worker = ClientAudio::new(dir.path().into(), Some(relay(address)), true, false, tx);
    worker.capture(
        vec!["/usr/bin/touch".into(), marker.to_string_lossy().into()],
        "work".into(),
        "one".into(),
        1,
        1,
    );
    assert!(matches!(
        rx.recv().await,
        Some(AppMessage::ClientVoice {
            input: Input::Failed { epoch: 1 },
            ..
        })
    ));
    assert!(!marker.exists());
    let contact = relay_contact_within(&listener, Duration::from_millis(100))
        .await
        .expect("the relay listener could not accept");
    assert_eq!(contact, None, "the refused worker contacted the relay");
    assert_probe_refused(probe).await;
    worker.close().await;
}

/// The check above is only worth something if a real relay call does register.
#[tokio::test]
async fn a_relay_call_counts_as_contact_and_a_root_probe_does_not() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let probe = send_root_probe(address).await;
    let contact = relay_contact_within(&listener, Duration::from_millis(100))
        .await
        .expect("the relay listener could not accept");
    assert_eq!(contact, None);
    assert_probe_refused(probe).await;

    let probe = send_root_probe(address).await;
    let relay = relay(address);
    let call = tokio::spawn(async move { relay.speak("work", "hello").await });
    let contact = relay_contact_within(&listener, Duration::from_secs(5))
        .await
        .expect("the relay listener could not accept")
        .expect("the relay call reaches the listener");
    assert!(
        contact.starts_with("POST /api/audio/speak?profile=work "),
        "{contact}"
    );
    assert!(
        contact
            .to_ascii_lowercase()
            .contains("x-hermes-gateway-ticket: fixture-ticket")
    );
    assert_probe_refused(probe).await;
    call.abort();

    let silent = tokio::net::TcpStream::connect(address).await.unwrap();
    let contact = relay_contact_within(&listener, Duration::from_millis(100))
        .await
        .expect("the relay listener could not accept");
    assert!(contact.is_some(), "an open connection is not silence");
    drop(silent);
}

#[test]
fn only_a_bare_root_get_counts_as_a_probe() {
    assert!(is_root_probe(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"));
    for head in [
        &b"POST /api/audio/speak?profile=work HTTP/1.1\r\n\r\n"[..],
        b"GET /api/audio/speak HTTP/1.1\r\n\r\n",
        b"POST / HTTP/1.1\r\n\r\n",
        b"GET / HTTP/2\r\n\r\n",
        b"",
        // The relay client's ticket identifies it, whatever route it asked for.
        b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Hermes-Gateway-Ticket: fixture-ticket\r\n\r\n",
        b"GET / HTTP/1.1\r\nx-hermes-gateway-ticket:fixture-ticket\r\n\r\n",
        b"GET / HTTP/1.1\r\nAuthorization: Bearer fixture-ticket\r\n\r\n",
    ] {
        assert!(!is_root_probe(head), "{:?}", String::from_utf8_lossy(head));
    }
}

/// A root request that carries the relay client's ticket came from the client under test, so a
/// worker that sent it did contact the relay even though it asked for the wrong route.
#[tokio::test]
async fn an_authenticated_root_request_counts_as_contact() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let mut client = tokio::net::TcpStream::connect(address).await.unwrap();
    client
        .write_all(
            format!(
                "GET / HTTP/1.1\r\nHost: {address}\r\nX-Hermes-Gateway-Ticket: fixture-ticket\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let contact = relay_contact_within(&listener, Duration::from_secs(5))
        .await
        .expect("the relay listener could not accept")
        .expect("a ticket-bearing request is contact");
    assert!(contact.starts_with("GET / HTTP/1.1\r\n"), "{contact}");
    drop(client);
}

#[tokio::test]
async fn closing_a_queued_capture_does_not_start_the_helper() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("started");
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let worker = ClientAudio::new(dir.path().into(), None, false, false, tx);
    worker.capture(
        vec!["/usr/bin/touch".into(), marker.to_string_lossy().into()],
        "work".into(),
        "one".into(),
        1,
        1,
    );
    worker.close().await;
    assert!(!marker.exists());
}

#[tokio::test]
async fn opted_in_worker_transcribes_capture_and_reports_to_application() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let probe = send_root_probe(address).await;
    let peer = tokio::spawn(async move {
        let (mut stream, mut received) = relay_connection(&listener).await;
        let end = received
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("request head");
        let length: usize = String::from_utf8_lossy(&received[..end])
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .and_then(|n| n.trim().parse().ok())
            })
            .unwrap_or(0);
        let mut buffer = [0; 4096];
        while received.len() < end + 4 + length {
            let n = stream.read(&mut buffer).await.unwrap();
            if n == 0 {
                break;
            }
            received.extend_from_slice(&buffer[..n]);
        }
        let request = String::from_utf8_lossy(&received);
        assert!(request.starts_with("POST /api/audio/transcribe?profile=work "));
        assert!(request.contains("data:audio/wav;base64,"));
        let body = r#"{"ok":true,"transcript":"hello"}"#;
        stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let worker = ClientAudio::new(dir.path().into(), Some(relay(address)), true, true, tx);
    worker.capture(
        vec![
            "/bin/sh".into(),
            "-c".into(),
            "read line; printf RIFFWAVE".into(),
        ],
        "work".into(),
        "one".into(),
        2,
        3,
    );
    worker.finish_capture();
    let text = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match rx.recv().await {
                Some(AppMessage::ClientVoice {
                    input: Input::Text { epoch: 3, text },
                    ..
                }) => break text,
                Some(AppMessage::ClientVoice {
                    input: Input::Failed { .. },
                    notice,
                    ..
                }) => panic!("worker failed: {notice:?}"),
                Some(_) => {}
                None => panic!("worker closed"),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(text, "hello");
    peer.await.unwrap();
    assert_probe_refused(probe).await;
    worker.close().await;
}

#[tokio::test]
async fn closing_worker_reaps_capture_without_sending_audio() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let pid_path = dir.path().join("pid");
    let stopped_path = dir.path().join("stopped");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let worker = ClientAudio::new(
        dir.path().into(),
        Some(relay(listener.local_addr().unwrap())),
        true,
        true,
        tx,
    );
    worker.capture(
        vec![
            "/bin/sh".into(),
            "-c".into(),
            "echo $$ > \"$1\"; read line; echo stopped > \"$2\"; exec /bin/sleep 30".into(),
            "helper".into(),
            pid_path.to_string_lossy().into(),
            stopped_path.to_string_lossy().into(),
        ],
        "work".into(),
        "one".into(),
        1,
        1,
    );
    let pid = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(pid) = std::fs::read_to_string(&pid_path)
                && let Ok(pid) = pid.trim().parse::<u32>()
                && pid > 0
            {
                break pid.to_string();
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    worker.finish_capture();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !stopped_path.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("helper must receive the stop request");
    tokio::time::timeout(Duration::from_secs(5), worker.close())
        .await
        .expect("capture worker must close");
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let status = tokio::process::Command::new("/bin/ps")
                .args(["-p", &pid])
                .output()
                .await
                .expect("query capture helper")
                .status;
            match status.code() {
                Some(1) => break,
                Some(0) => tokio::time::sleep(Duration::from_millis(5)).await,
                _ => panic!("could not query capture helper: {status}"),
            }
        }
    })
    .await
    .expect("capture helper must be reaped");
    while let Ok(message) = rx.try_recv() {
        assert!(
            !matches!(
                message,
                AppMessage::ClientVoice {
                    notice: Some(_),
                    ..
                } | AppMessage::ClientVoiceHealth { ok: false, .. }
            ),
            "intentional cancellation reported a failure"
        );
    }
    assert!(
        !std::process::Command::new("/bin/ps")
            .args(["-p", &pid])
            .output()
            .unwrap()
            .status
            .success()
    );
    let contact = relay_contact_within(&listener, Duration::from_millis(100))
        .await
        .expect("the relay listener could not accept");
    assert_eq!(contact, None, "the cancelled capture sent audio");
}

#[tokio::test]
async fn closing_worker_reaps_active_playback() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let peer = tokio::spawn(async move {
        let (mut stream, _) = relay_connection(&listener).await;
        let body = r#"{"ok":true,"data_url":"data:audio/wav;base64,YXVkaW8="}"#;
        stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    let pid_path = dir.path().join("player-pid");
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let worker = ClientAudio::new(dir.path().into(), Some(relay(address)), true, true, tx);
    worker.speak(
        vec![
            "/bin/sh".into(),
            "-c".into(),
            "echo $$ > \"$1\"; exec /bin/sleep 30".into(),
            "helper".into(),
            pid_path.to_string_lossy().into(),
        ],
        "work".into(),
        "one".into(),
        1,
        "hello".into(),
    );
    let pid = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(pid) = std::fs::read_to_string(&pid_path) {
                break pid.trim().to_owned();
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    let started = std::time::Instant::now();
    worker.close().await;
    assert!(started.elapsed() < Duration::from_millis(500));
    assert!(
        !std::process::Command::new("/bin/ps")
            .args(["-p", &pid])
            .output()
            .unwrap()
            .status
            .success()
    );
    peer.await.unwrap();
}

#[tokio::test]
async fn restarting_capture_waits_for_the_previous_helper_to_be_reaped() {
    let dir = tempfile::tempdir().unwrap();
    let pid_path = dir.path().join("old-pid");
    let next_path = dir.path().join("new-started");
    let overlap_path = dir.path().join("overlap");
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let worker = ClientAudio::new(dir.path().into(), None, false, false, tx);
    worker.capture(
        vec![
            "/bin/sh".into(),
            "-c".into(),
            "echo $$ > \"$1\"; exec /bin/sleep 30".into(),
            "helper".into(),
            pid_path.to_string_lossy().into(),
        ],
        "work".into(),
        "one".into(),
        1,
        1,
    );
    let old_pid = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(pid) = std::fs::read_to_string(&pid_path) {
                break pid.trim().to_owned();
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    let closing = worker.close();
    worker.capture(vec!["/bin/sh".into(), "-c".into(), "if /bin/ps -p \"$1\" >/dev/null; then /usr/bin/touch \"$2\"; fi; /usr/bin/touch \"$3\"; read line; printf audio".into(), "helper".into(), old_pid, overlap_path.to_string_lossy().into(), next_path.to_string_lossy().into()], "work".into(), "one".into(), 1, 2);
    tokio::time::timeout(Duration::from_secs(5), async {
        while !next_path.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert!(
        !overlap_path.exists(),
        "new helper started before old helper was reaped"
    );
    closing.await;
    worker.close().await;
}

#[tokio::test]
async fn closing_a_stalled_relay_does_not_block_future_capture() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (entered, waiting) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(async move {
        let (_held, _) = relay_connection(&listener).await;
        let _ = entered.send(());
        tokio::time::sleep(Duration::from_secs(3)).await;
    });
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("new-started");
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let worker = ClientAudio::new(dir.path().into(), Some(relay(address)), true, true, tx);
    worker.capture(
        vec![
            "/bin/sh".into(),
            "-c".into(),
            "read line; printf audio".into(),
        ],
        "work".into(),
        "one".into(),
        1,
        1,
    );
    worker.finish_capture();
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .unwrap()
        .unwrap();
    worker.close().await;
    assert!(
        !worker.capture_blocked(),
        "a stalled relay was mistaken for an unreaped helper"
    );
    worker.capture(
        vec![
            "/bin/sh".into(),
            "-c".into(),
            "echo started > \"$1\"; read line".into(),
            "helper".into(),
            marker.to_string_lossy().into(),
        ],
        "work".into(),
        "one".into(),
        1,
        2,
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        while !marker.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    worker.close().await;
    peer.abort();
}

#[tokio::test]
async fn closing_stalled_synthesis_does_not_block_future_playback() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (entered, waiting) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(async move {
        let (first, _) = relay_connection(&listener).await;
        // Queued while the first synthesis is stalled, ahead of the second one.
        let probe = send_root_probe(address).await;
        let _ = entered.send(());
        let _held = first;
        let (mut second, _) = relay_connection(&listener).await;
        let body = r#"{"ok":true,"data_url":"data:audio/wav;base64,YXVkaW8="}"#;
        second
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        probe
    });
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("player-started");
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let worker = ClientAudio::new(dir.path().into(), Some(relay(address)), true, true, tx);
    worker.speak(
        vec!["/bin/cat".into()],
        "work".into(),
        "one".into(),
        1,
        "first".into(),
    );
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .unwrap()
        .unwrap();
    worker.close().await;
    assert!(!worker.playback_blocked());
    worker.speak(
        vec![
            "/bin/sh".into(),
            "-c".into(),
            "echo started > \"$1\"; exec /bin/cat".into(),
            "helper".into(),
            marker.to_string_lossy().into(),
        ],
        "work".into(),
        "one".into(),
        1,
        "second".into(),
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        while !marker.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    worker.close().await;
    assert_probe_refused(peer.await.unwrap()).await;
}

/// The notice and the playback health that end a read-aloud.
async fn read_aloud_ends(
    messages: &mut tokio::sync::mpsc::UnboundedReceiver<talaria_app::app::AppMessage>,
) -> (String, Option<bool>) {
    use talaria_app::app::AppMessage;
    let mut playback = None;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match messages.recv().await.expect("the worker reports") {
                AppMessage::ClientVoiceHealth {
                    source: "playback",
                    ok,
                    ..
                } => playback = Some(ok),
                AppMessage::VoiceNotice { text, .. } => return text,
                _ => {}
            }
        }
    })
    .await
    .map(|text| (text, playback))
    .expect("the read-aloud ends with a notice")
}

fn two_sentences(command: Vec<String>) -> talaria_app::voice::relay::SpeechRequest {
    talaria_app::voice::relay::SpeechRequest {
        command,
        profile: "work".into(),
        session_id: "one".into(),
        generation: 1,
        audio_epoch: Some(1),
        sentences: vec!["The first.".into(), "The second.".into()],
    }
}

#[tokio::test]
async fn a_missing_player_is_found_before_the_text_goes_out() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (tx, mut messages) = tokio::sync::mpsc::unbounded_channel();
    let worker = ClientAudio::new(dir.path().into(), Some(relay(address)), true, true, tx);
    let program = dir.path().join("no-such-player");
    for program in [
        program.to_string_lossy().into_owned(),
        "talaria-test-no-such-player".to_owned(),
    ] {
        worker.speak_sentences(two_sentences(vec![program.clone()]));
        let (text, playback) = read_aloud_ends(&mut messages).await;
        assert_eq!(playback, Some(false));
        assert!(
            text.contains("[voice] playback_command was not found"),
            "{text}"
        );
        assert!(text.contains(&program), "{text}");
    }
    let contact = relay_contact_within(&listener, Duration::from_millis(100))
        .await
        .unwrap();
    assert_eq!(contact, None, "nobody would have heard the text");
}

#[tokio::test]
async fn a_player_that_fails_costs_one_request() {
    let dir = tempfile::tempdir().unwrap();
    // The first starts and fails, the second is a program that can't be started at all.
    let broken = dir.path().join("broken");
    std::fs::write(&broken, "#!/no/such/interpreter\n").unwrap();
    std::fs::set_permissions(
        &broken,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700),
    )
    .unwrap();
    for (command, what) in [
        (
            ["/bin/sh", "-c", "exit 1"].map(str::to_owned).to_vec(),
            "failed",
        ),
        (
            vec![broken.to_string_lossy().into_owned()],
            "could not start",
        ),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (tx, mut messages) = tokio::sync::mpsc::unbounded_channel();
        let worker = ClientAudio::new(dir.path().into(), Some(relay(address)), true, true, tx);
        worker.speak_sentences(two_sentences(command));
        let request = tokio::time::timeout(Duration::from_secs(5), relay_connection(&listener));
        let (mut stream, _) = request.await.expect("the first sentence goes out");
        let body = r#"{"ok":true,"data_url":"data:audio/wav;base64,YXVkaW8="}"#;
        stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let (text, playback) = read_aloud_ends(&mut messages).await;
        assert_eq!(playback, Some(false), "{what}");
        assert!(
            text.contains(&format!("[voice] playback_command {what}")),
            "{text}"
        );
        let contact = relay_contact_within(&listener, Duration::from_millis(100))
            .await
            .unwrap();
        assert_eq!(contact, None, "{what}: the second sentence went out");
    }
}
