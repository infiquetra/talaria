//! Start the local gated gateway test double.
#[path = "../tests/support/mock_gated.rs"]
mod mock_gated;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = mock_gated::Options {
        auto_approve: args.iter().any(|a| a == "--auto-approve"),
        wrong_state: args.iter().any(|a| a == "--wrong-state"),
        ungated: args.iter().any(|a| a == "--ungated"),
        no_native: args.iter().any(|a| a == "--no-native"),
        refresh_expired: args.iter().any(|a| a == "--refresh-expired"),
        refresh_down: args.iter().any(|a| a == "--refresh-down"),
        rotating: args.iter().any(|a| a == "--rotating"),
        expire_now: args.iter().any(|a| a == "--expire-now"),
        no_authority: args.iter().any(|a| a == "--no-authority"),
        listen_both: args.iter().any(|a| a == "--listen-both"),
        no_logout: args.iter().any(|a| a == "--no-logout"),
        logout: args
            .windows(2)
            .find(|w| w[0] == "--logout")
            .map(|w| match w[1].as_str() {
                "not-revoked" => mock_gated::Logout::NotRevoked,
                "no-answer" => mock_gated::Logout::NoAnswer,
                "dashboard" => mock_gated::Logout::Dashboard,
                status => mock_gated::Logout::Status(status.parse().expect("--logout")),
            }),
        refresh_answer: args
            .windows(2)
            .find(|w| w[0] == "--refresh-status")
            .and_then(|w| Some((w[1].parse().ok()?, serde_json::json!({})))),
        refuse_upgrade: args
            .windows(2)
            .find(|w| w[0] == "--refuse")
            .and_then(|w| w[1].parse().ok()),
        profiles: args
            .windows(2)
            .find(|w| w[0] == "--profiles")
            .map(|w| w[1].split(',').map(str::to_owned).collect())
            .unwrap_or_default(),
        tls_files: args
            .windows(3)
            .find(|w| w[0] == "--tls")
            .map(|w| (w[1].clone().into(), w[2].clone().into())),
        replay: args.windows(2).find(|w| w[0] == "--replay").map(|w| {
            // Only a recording kept in this repository is played, and never through a link.
            let folder =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/frames");
            mock_gated::Replay::open(std::path::Path::new(&w[1]), &folder).unwrap_or_else(
                |reason| {
                    eprintln!("mock_gated_gateway: --replay: {reason}");
                    std::process::exit(2);
                },
            )
        }),
        user_id: Some("fixture-user".into()),
        log_stderr: true,
        ..Default::default()
    };
    let gateway = mock_gated::MockGateway::start(options).await;
    println!("{}", gateway.base());
    eprintln!(
        "MOCK_URL={}; request count: 0; token calls: 0",
        gateway.base()
    );
    if let Some(ipv6) = gateway.base_v6() {
        eprintln!("IPv6: {ipv6}");
    }
    std::future::pending::<()>().await;
}
