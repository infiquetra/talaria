//! Operator-provided remote gateway round trip.

use crate::remote_round_trip;

use hermes_client::remote::{
    RefreshError, RemoteConfig, RemoteError, RemoteName, TokenStore, connect, native_auth,
    profile_injector, status, ws_ticket,
};
use hermes_client::{Client, Inbound, Recorder, RecorderOptions, rpc::CallOptions};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::time::{Duration, Instant};
use url::Url;

fn skip(reason: &str) {
    println!("LIVE_REMOTE_RESULT: SKIPPED ({reason})");
    if std::env::var("TALARIA_LIVE_REQUIRE").as_deref() == Ok("1") {
        panic!("a live remote was required");
    }
}
fn config_dir() -> std::path::PathBuf {
    std::env::var_os("TALARIA_CONFIG_DIR")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .expect("set TALARIA_CONFIG_DIR to the isolated live remote configuration folder")
}

fn read_config(home: &Path, name: &str) -> Result<(RemoteConfig, TokenStore), &'static str> {
    let content =
        fs::read_to_string(home.join("remotes.toml")).map_err(|_| "remote configuration")?;
    let document: toml::Value = toml::from_str(&content).map_err(|_| "configuration syntax")?;
    let row = document
        .get("remotes")
        .and_then(|rows| rows.get(name))
        .ok_or("remote not configured")?;
    let url = row
        .get("url")
        .and_then(toml::Value::as_str)
        .ok_or("remote URL")?;
    let url = Url::parse(url).map_err(|_| "invalid URL")?;
    hermes_client::remote::validate_base(&url).map_err(|_| "invalid remote address")?;
    let cfg = RemoteConfig {
        name: RemoteName::parse(name).map_err(|_| "invalid remote name")?,
        base_url: url,
        provider: row
            .get("provider")
            .and_then(toml::Value::as_str)
            .map(str::to_owned),
    };
    let store = match row.get("sign_in") {
        Some(id) => signed_in_store(home, &cfg, id.as_str().ok_or("invalid sign-in")?)?,
        // The standalone remote_probe example has its own store without a sign-in ID.
        None => TokenStore::new(home, cfg.name.clone()),
    };
    Ok((cfg, store))
}

// Match the CLI's remote_store layout. Never fall back when a binding is present but invalid.
fn signed_in_store(home: &Path, cfg: &RemoteConfig, id: &str) -> Result<TokenStore, &'static str> {
    use rustix::fs::OFlags;
    use std::io::Read;

    let suffix = id
        .strip_prefix(cfg.name.as_str())
        .and_then(|s| s.strip_prefix('.'));
    if !suffix
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
    {
        return Err("invalid sign-in folder");
    }
    let uid = rustix::process::geteuid().as_raw();
    let root = home.join("remote-credentials");
    let folder = root.join(id);
    for dir in [&root, &folder, &folder.join("remote-tokens")] {
        let meta = fs::symlink_metadata(dir).map_err(|_| "missing sign-in directory")?;
        if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o7777 != 0o700 {
            return Err("unsafe sign-in directory");
        }
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(folder.join("gateway"))
        .map_err(|_| "missing gateway binding")?;
    let meta = file.metadata().map_err(|_| "unreadable gateway binding")?;
    if !meta.is_file() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err("unsafe gateway binding");
    }
    const MAX_GATEWAY_BYTES: usize = 4096;
    let mut bound = String::new();
    file.take(MAX_GATEWAY_BYTES as u64 + 1)
        .read_to_string(&mut bound)
        .map_err(|_| "invalid gateway binding")?;
    if bound.len() > MAX_GATEWAY_BYTES || bound != cfg.base_url.as_str().trim_end_matches('/') {
        return Err("saved sign-in belongs to a different gateway");
    }
    Ok(TokenStore::new(&folder, cfg.name.clone()))
}

#[test]
fn live_remote_respects_the_saved_gateway_binding() {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt, symlink};

    let temp = tempfile::tempdir().unwrap();
    let home = &temp.path().canonicalize().unwrap();
    let id = "work.0123456789abcdef0123456789abcdef";
    let folder = home.join("remote-credentials").join(id);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder.join("remote-tokens"))
        .unwrap();
    let gateway = folder.join("gateway");
    let url = "https://gateway.example.com/hermes";
    fs::write(&gateway, url).unwrap();
    fs::set_permissions(&gateway, fs::Permissions::from_mode(0o600)).unwrap();
    let config = home.join("remotes.toml");
    let remote = format!("[remotes.work]\nurl = '{url}/'\n");
    fs::write(&config, &remote).unwrap();
    let store = || read_config(home, "work").map(|(_, store)| store.path());
    let path = "remote-tokens/work.json";
    assert_eq!(store().unwrap(), home.join(path));
    fs::write(&config, format!("{remote}sign_in = '{id}'\n")).unwrap();
    assert_eq!(store().unwrap(), folder.join(path));

    // A broken binding must never fall back to a different saved sign-in.
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(store().is_err());
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&gateway, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(store().is_err());
    fs::set_permissions(&gateway, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&gateway, "https://gateway.example.com/other").unwrap();
    assert!(store().is_err());
    fs::remove_file(&gateway).unwrap();
    assert!(store().is_err());
    fs::write(folder.join("other"), url).unwrap();
    fs::set_permissions(folder.join("other"), fs::Permissions::from_mode(0o600)).unwrap();
    symlink("other", &gateway).unwrap();
    assert!(store().is_err());
    for invalid in ["42", "'../work'", "'work.invalid'"] {
        fs::write(&config, format!("{remote}sign_in = {invalid}\n")).unwrap();
        assert!(store().is_err());
    }
}

#[tokio::test]
#[ignore]
async fn live_two_processes_refresh_once() {
    let Some(name) = std::env::var_os("TALARIA_LIVE_REMOTE").filter(|v| !v.is_empty()) else {
        skip("TALARIA_LIVE_REMOTE not set; operator precondition missing");
        return;
    };
    let name = name.to_string_lossy().into_owned();
    let home = config_dir();
    let (cfg, store) = read_config(&home, &name).expect("configured remote");
    // Wait until the shared token is due in the parent before spawning either child so a
    // second process can never observe an already-replaced token and sleep for the next cycle.
    let initial = store.load().expect("token store").expect("signed in");
    loop {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        if now >= initial.expires_at - 60 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let barrier = tempfile::tempdir().expect("barrier tempdir");
    let exe = std::env::current_exe().expect("test binary path");
    // Both children start before either is waited on; start order is the index.
    let children: Vec<_> = (0..2)
        .map(|index| {
            std::process::Command::new(&exe)
                .args([
                    "--ignored",
                    "--exact",
                    "live_remote::flt3_child",
                    "--nocapture",
                ])
                .env("TALARIA_FLT3_CHILD", "1")
                .env("TALARIA_FLT3_BARRIER", barrier.path())
                .env("TALARIA_FLT3_INDEX", index.to_string())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .expect("start child")
        })
        .collect();
    let outputs: Vec<_> = children
        .into_iter()
        .map(|child| child.wait_with_output().expect("wait for child"))
        .collect();
    let codes: Vec<Option<i32>> = outputs.iter().map(|o| o.status.code()).collect();
    if codes != [Some(0), Some(0)] {
        println!(
            "child exit statuses: {:?} and {:?}",
            outputs[0].status, outputs[1].status
        );
        panic!("both children must exit 0, got {codes:?}");
    }
    for (index, output) in outputs.iter().enumerate() {
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("FLT3_CHILD_RAN=ok"),
            "child {index} never ran the child test; was it renamed?"
        );
    }
    let sign_in_refusals = codes.iter().filter(|c| **c == Some(3)).count();
    let mut shown = cfg.base_url.clone();
    shown
        .set_host(Some("gateway.example.com"))
        .expect("replacement host");
    let record = json!({
        "endpoint": hermes_client::redact_url(shown.as_str()),
        "statuses": ["ok", "ok"],
        "sign_in_refusals": sign_in_refusals,
    });
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/remote/two-process-refresh.json");
    std::fs::create_dir_all(path.parent().unwrap()).expect("fixtures/remote folder");
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&record).expect("record") + "\n",
    )
    .expect("write record");
    println!("LIVE_REMOTE_RESULT: PASSED");
}

/// Child half of `live_two_processes_refresh_once`; does nothing unless started by it.
#[tokio::test]
#[ignore]
async fn flt3_child() {
    if std::env::var_os("TALARIA_FLT3_CHILD").is_none() {
        return;
    }
    println!("FLT3_CHILD_RAN=ok");
    let name = std::env::var("TALARIA_LIVE_REMOTE").expect("remote name");
    let home = config_dir();
    let (cfg, store) = read_config(&home, &name).expect("configured remote");
    let Some(tokens) = store.load().ok().flatten() else {
        std::process::exit(4);
    };
    // Synchronize both children after loading the same due token so both enter the refresh path
    // with that shared token rather than one skipping refresh behind an already-saved replacement.
    if let (Some(dir), Some(index)) = (
        std::env::var_os("TALARIA_FLT3_BARRIER"),
        std::env::var_os("TALARIA_FLT3_INDEX"),
    ) {
        let dir = std::path::PathBuf::from(dir);
        let ready = dir.join(format!("ready-{}", index.to_string_lossy()));
        let _ = std::fs::write(&ready, b"1");
        let peer = if index == "0" { "ready-1" } else { "ready-0" };
        let peer_path = dir.join(peer);
        let deadline = Instant::now() + Duration::from_secs(30);
        while !peer_path.exists() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    loop {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        if now >= tokens.expires_at - 60 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    match native_auth::refresh_held(&cfg, &store, &tokens).await {
        Ok(_) => {}
        Err(RefreshError::SessionExpired { .. }) => std::process::exit(3),
        Err(_) => std::process::exit(4),
    }
    if store.load().ok().flatten().is_none() {
        std::process::exit(3);
    }
    let code = match ws_ticket::mint_ws_ticket(&cfg, &store).await {
        Ok(_) => 0,
        Err(
            RemoteError::RefusedAfterRefresh { .. }
            | RemoteError::Refresh(RefreshError::SessionExpired { .. })
            | RemoteError::NotSignedIn { .. },
        ) => 3,
        Err(_) => 4,
    };
    std::process::exit(code);
}

#[tokio::test]
#[ignore]
async fn live_remote_attach_and_round_trip() {
    let Some(name) = std::env::var_os("TALARIA_LIVE_REMOTE").filter(|v| !v.is_empty()) else {
        skip("TALARIA_LIVE_REMOTE not set; operator precondition missing");
        return;
    };
    let name = name.to_string_lossy();
    let home = config_dir();
    let (cfg, store) = read_config(&home, &name).expect("configured remote");
    let started = Instant::now();
    let gate = status::probe_status(&cfg.base_url)
        .await
        .expect("gated status");
    assert!(gate.auth_required && gate.auth_flows.iter().any(|f| f == "native_pkce"));
    println!("probe_ms={}", started.elapsed().as_millis());
    let began = Instant::now();
    let tokens = store.load().expect("token store").expect("signed in");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    if now >= tokens.expires_at - 60 {
        native_auth::refresh(&cfg, &store).await.expect("refresh");
    }
    println!("refresh_ms={}", began.elapsed().as_millis());
    let began = Instant::now();
    let ticket = ws_ticket::mint_ws_ticket(&cfg, &store)
        .await
        .expect("ticket");
    println!("ticket_ms={}", began.elapsed().as_millis());
    let began = Instant::now();
    let mut connection = connect::connect_remote(&cfg, ticket)
        .await
        .expect("upgrade");
    println!("upgrade_ms={}", began.elapsed().as_millis());
    let output = tempfile::tempdir().expect("recording dir");
    let record = output.path().join("remote.jsonl");
    let recorder = Recorder::create(
        &record,
        RecorderOptions {
            endpoint: cfg.base_url.to_string(),
            substitutions: vec![(
                cfg.base_url.host_str().unwrap().to_owned(),
                "gateway.example.com".into(),
            )],
            ..Default::default()
        },
    )
    .expect("recorder");
    connection.set_recorder(recorder.clone(), 1);
    let began = Instant::now();
    let handshake = hermes_client::handshake(&mut connection)
        .await
        .expect("handshake");
    assert_eq!(handshake.ready.session_authority, Some(true));
    println!("handshake_ms={}", began.elapsed().as_millis());
    let (client, mut inbound) = Client::start(connection.into_parts());
    client.set_param_injector(Some(profile_injector(
        hermes_contract::pinned::live_profile(),
    )));
    let call = CallOptions {
        timeout: Some(Duration::from_secs(120)),
    };
    // Hermes remembers completed submissions. A new run must start a new turn.
    let run = rand::random::<u128>();
    let created = client
        .call_raw(
            "session.create",
            json!({"request_id": format!("live-remote-{run:032x}"), "source": "oneshot"}),
            call,
        )
        .await
        .expect("create fixture session");
    let session = created["session_id"].as_str().expect("session").to_owned();
    let began = Instant::now();
    let admitted = client
        .call_raw(
            "prompt.submit",
            json!({
                "session_id": session,
                "text": "Reply with only the word ok.",
                "submission_id": format!("talaria-live-remote-{run:032x}"),
                "finite": true
            }),
            call,
        )
        .await
        .expect("submit");
    let admission = admitted["admission_id"]
        .as_str()
        .expect("admission")
        .to_owned();
    tokio::time::timeout(Duration::from_secs(120), async {
        let mut first = false;
        loop {
            match inbound.next().await {
                Some(Inbound::Event(event)) => {
                    let frame = event.raw;
                    if !first && frame["type"] == "message.delta" {
                        first = true;
                        println!("first_token_ms={}", began.elapsed().as_millis());
                    }
                    if frame["type"] == "message.complete" && frame["admission_id"] == admission {
                        assert!(remote_round_trip::matches_complete(
                            &frame, &session, &admission, "ok"
                        ));
                        assert!(first);
                        break;
                    }
                }
                Some(_) => {}
                None => panic!("remote closed before completion"),
            }
        }
    })
    .await
    .expect("finite round trip");
    client.close().await;
    recorder.finish().expect("finish recording");
    let log = std::fs::read_to_string(record).expect("recording");
    assert!(hermes_client::scan_for_secrets(&log).is_empty());
    let submits: Vec<Value> = log
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|row| row["dir"] == "out" && row["frame"]["method"] == "prompt.submit")
        .collect();
    assert_eq!(submits.len(), 1);
    assert!(submits[0]["frame"]["params"].get("unattended").is_none());
    println!("LIVE_REMOTE_RESULT: PASSED");
}
