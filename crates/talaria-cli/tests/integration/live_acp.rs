//! Operator-configured real agent acceptance. Set TALARIA_CONFIG_DIR to the fixture folder.

use std::path::PathBuf;
use std::time::{Duration, Instant};
use talaria_app::acp::{AcpConfig, AcpService};
use talaria_app::fleet::{FleetConfig, FleetService};
use talaria_core::fleet::RowState;
use talaria_core::fleet::acp::AcpCell;

#[tokio::test]
#[ignore = "gate: operator-configured agent"]
async fn live_acp_session_reaches_the_fleet() {
    let identity_options = hermes_client::DiscoverOptions {
        control_timeout: Duration::from_secs(5),
        ensure: hermes_client::EnsurePolicy::Never,
    };
    match hermes_client::discover_with(&hermes_client::default_home(), &identity_options).await {
        Ok(endpoint) => {
            println!(
                "{}",
                hermes_contract::pinned::gateway_version_line(
                    endpoint.code_version(),
                    endpoint.code_sha()
                )
            );
        }
        Err(_) => {
            println!(
                "{}",
                hermes_contract::pinned::gateway_version_line(None, None)
            );
        }
    }

    let Some(config_dir) = std::env::var_os("TALARIA_CONFIG_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
    else {
        println!("LIVE_ACP_RESULT: SKIPPED (set TALARIA_CONFIG_DIR to the agent fixture folder)");
        return;
    };
    let Ok(text) = std::fs::read_to_string(config_dir.join("config.toml")) else {
        println!("LIVE_ACP_RESULT: SKIPPED (no agent configuration)");
        return;
    };
    if !text.contains("[[acp.agents]]") {
        println!("LIVE_ACP_RESULT: SKIPPED (no agent configured)");
        return;
    }
    let config = AcpConfig::parse(&text).expect("agent configuration");
    let Some(entry) = config.agents.first() else {
        println!("LIVE_ACP_RESULT: SKIPPED (no usable agent configured)");
        return;
    };
    let id = entry.id.clone();
    let home = tempfile::tempdir().expect("home");
    let fleet = FleetService::start_with_runs(
        hermes_client::default_home(),
        hermes_contract::pinned::live_profile(),
        FleetConfig::default(),
        home.path().join("runs"),
        |_| {},
    );
    let mut service = AcpService::start(config, fleet);
    let cwd = std::env::current_dir().expect("working directory");
    let key = service
        .new_session(&id, &cwd, "Reply with one short sentence.")
        .await
        .expect("live session");
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let snapshot = service.fleet_snapshot();
        if let Some(row) = snapshot.rows.iter().find(|row| {
            row.key.profile == format!("acp:{id}") && row.key.session_id == key.session_id
        }) {
            if row.state == RowState::Done {
                break;
            }
            assert_ne!(row.state, RowState::Failed, "live session failed");
        }
        assert!(Instant::now() < deadline, "live session timed out");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        service
            .transcript(&key)
            .iter()
            .any(|cell| matches!(cell,AcpCell::Text(text) if !text.is_empty()))
    );
    service.close().await;
    println!("LIVE_ACP_RESULT: PASSED agent={id}");
}
