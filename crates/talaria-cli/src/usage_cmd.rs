//! `talaria usage`: the account's limits, the gateway's totals and the local workflow runs.
//!
//! This module reads; `talaria_core::usage_report` decides what the report says. The gateway
//! is asked over its contracted methods. The dashboard's usage totals are an extra that only
//! a local gateway is asked for, and nothing here writes to a gateway.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use clap::error::{ContextKind, ContextValue, ErrorKind};
use hermes_client::remote::{RefreshError, RemoteDial, RemoteError, RemoteName};
use hermes_client::rest::{NativeHttpMinter, RestClient, RestError, RestOptions};
use hermes_client::{
    CallError, CallOptions, Client, DiscoverOptions, Endpoint, EnsurePolicy, ProfileId,
    discover_with,
};
use hermes_contract::methods::canonical::session_account_usage;
use hermes_contract::methods::legacy::usage_bars;
use hermes_contract::schemas::{ProfileParams, Scope, SessionAccountUsageParams, UsageModel};
use serde_json::{Value, json};
use talaria_app::config::HermesConfig;
use talaria_app::connection::ConnectionService;
use talaria_app::launch::{Launch, StartMode};
use talaria_core::capabilities::redact_paths;
use talaria_core::usage_report::{
    AccountRead, AnalyticsRead, Block, GatewayFacts, GatewayRead, Inputs, RunInput, RunsRead,
    Target, UsageReport, build, parse_days, to_json, to_text, window_start_ms,
};
use talaria_workflow::runner::runs::{RunSpend, discover_spend_since};
use talaria_workflow::runner::runs_dir;
use unicode_width::UnicodeWidthStr;

/// How long one gateway method may take.
const CALL_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the dashboard may take to answer.
const DASHBOARD_TIMEOUT: Duration = Duration::from_secs(10);
/// The largest dashboard reply that is read. A year of daily rows is far smaller.
const DASHBOARD_MAX_BODY: usize = 2 * 1024 * 1024;
/// How long reaching the gateway and reading from it may take in all.
const GATEWAY_TIMEOUT: Duration = Duration::from_secs(60);
/// How many open sessions the gateway is asked to list, to choose one from.
const LIVE_ROWS: u32 = 50;
/// Why no session was asked about when the gateway's list did not say it was the live one.
const LIVE_UNCONFIRMED: &str = "the gateway did not confirm which sessions are open";

/// Options for the spend report.
#[derive(Clone, Debug, PartialEq, Eq, Parser)]
#[command(
    name = "talaria usage",
    about = "Report account limits, gateway totals and local workflow-run spend",
    after_help = "The gateway is only read. Without --json the report is text for a person."
)]
pub struct UsageArgs {
    /// Days to look back, from 1 to 365
    #[arg(
        long,
        value_name = "N",
        default_value = "30",
        allow_hyphen_values = true,
        value_parser = days
    )]
    pub days: u16,
    /// Local Hermes profile to report on
    #[arg(long, value_name = "NAME", value_parser = crate::args::required_text)]
    pub profile: Option<String>,
    /// Saved remote gateway to report on
    #[arg(long, value_name = "NAME", value_parser = crate::args::required_text)]
    pub remote: Option<String>,
    /// Print one JSON document in the talaria.usage.v1 format
    #[arg(long)]
    pub json: bool,
}

fn days(value: &str) -> Result<u16, String> {
    parse_days(value).map_err(|error| error.to_string())
}

/// Whether the command line asks for the report. `talaria -- usage` is a one-word prompt.
pub fn is_command(args: &[String]) -> bool {
    args.first().is_some_and(|arg| arg == "usage")
}

/// What a command line that is not a report asks for instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseError {
    /// `--help`: the text to print.
    Help(String),
    /// Invalid arguments: the line to print.
    Invalid(String),
}

/// Parse the command arguments, including their leading `usage` word.
pub fn parse(args: &[String]) -> Result<UsageArgs, ParseError> {
    let parsed = UsageArgs::try_parse_from(
        std::iter::once("talaria usage".to_owned()).chain(args.iter().skip(1).cloned()),
    )
    .map_err(|error| {
        if error.kind() == ErrorKind::DisplayHelp {
            return ParseError::Help(error.to_string());
        }
        let about_days = error.kind() == ErrorKind::ValueValidation
            && matches!(
                error.get(ContextKind::InvalidArg),
                Some(ContextValue::String(name)) if name.starts_with("--days")
            );
        ParseError::Invalid(if about_days {
            format!("talaria usage: {}.", talaria_core::usage_report::DaysError)
        } else {
            "talaria usage: invalid arguments. Run talaria usage --help.".to_owned()
        })
    })?;
    if parsed.profile.is_some() && parsed.remote.is_some() {
        return Err(ParseError::Invalid(
            "talaria usage: cannot combine --profile and --remote.".to_owned(),
        ));
    }
    if let Some(name) = parsed.remote.as_deref()
        && RemoteName::parse(name).is_err()
    {
        return Err(ParseError::Invalid(
            "talaria usage: the remote name is not valid.".to_owned(),
        ));
    }
    Ok(parsed)
}

/// Which gateway the report is about. `--remote` names a remote one; `--profile` or a set
/// `HERMES_HOME` means the local one; otherwise the configured default remote, when there is
/// one, and the local gateway's default profile when there is not.
pub fn usage_target(args: &UsageArgs, env_home: Option<&str>, hermes: &HermesConfig) -> Target {
    let local = |profile: Option<&str>| Target::Local {
        profile: profile.unwrap_or("default").trim().to_lowercase(),
    };
    if let Some(remote) = &args.remote {
        Target::Remote {
            remote: remote.clone(),
        }
    } else if args.profile.is_some() || env_home.is_some_and(|home| !home.trim().is_empty()) {
        local(args.profile.as_deref())
    } else if let Some(remote) = &hermes.default_remote {
        Target::Remote {
            remote: remote.clone(),
        }
    } else {
        local(None)
    }
}

/// Print the report. The exit code is 0 when a report was printed from at least one source,
/// 1 when neither source could be read, and 2 for invalid arguments.
pub fn run(args: &[String]) -> u8 {
    let args = match parse(args) {
        Ok(args) => args,
        Err(ParseError::Help(text)) => {
            return if emit(&text) { 0 } else { 1 };
        }
        Err(ParseError::Invalid(line)) => {
            eprintln!("{line}");
            return 2;
        }
    };
    crate::args::start_flight("usage");
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let hermes = crate::startup_config::hermes(home.as_deref());
    let env_home = std::env::var("HERMES_HOME").ok();
    let target = usage_target(&args, env_home.as_deref(), &hermes);
    let runs = read_runs(&runs_dir(None), args.days, now_ms());
    let gateway = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(async {
            tokio::time::timeout(GATEWAY_TIMEOUT, read_gateway(&target, args.days))
                .await
                .unwrap_or_else(|_| unavailable("the gateway did not answer in time"))
        }),
        Err(_) => unavailable("the async runtime could not start"),
    };
    let report = build(&Inputs {
        days: args.days,
        target,
        gateway,
        runs,
    });
    let text = if args.json {
        format!("{}\n", to_json(&report))
    } else {
        render_text(&report)
    };
    if !emit(&text) {
        return 1;
    }
    if report.nothing_read() {
        eprintln!("talaria usage: neither the gateway nor the local workflow runs could be read.");
        return 1;
    }
    0
}

/// Write to standard output. A closed pipe is a failure, never a panic.
fn emit(text: &str) -> bool {
    let mut out = std::io::stdout().lock();
    out.write_all(text.as_bytes()).is_ok() && out.flush().is_ok()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or(i64::MAX)
}

/// The workflow runs that started in the window. A folder that does not exist holds no runs;
/// one that cannot be listed is reported as not read, never as empty. A run folder of the
/// window that cannot be read is counted, because its spend is missing from every total.
pub fn read_runs(dir: &Path, days: u16, now_ms: i64) -> RunsRead {
    match std::fs::read_dir(dir) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return RunsRead::Read {
                runs: Vec::new(),
                unreadable: 0,
            };
        }
        Err(_) => return RunsRead::Unreadable,
    }
    let window = discover_spend_since(dir, window_start_ms(now_ms, days));
    RunsRead::Read {
        unreadable: window.unreadable.len(),
        runs: window.runs.into_iter().map(run_input).collect(),
    }
}

/// The run's actual and estimated amounts stay the two figures its journal keeps apart.
fn run_input(run: RunSpend) -> RunInput {
    RunInput {
        run_id: run.summary.run_id,
        name: run.summary.name,
        profile: run.summary.profile,
        started_at_ms: run.summary.started_at_ms,
        status: run.summary.status.as_str().to_owned(),
        tokens: run.summary.tokens_spent,
        cache_read_tokens: run.summary.cache_read_tokens,
        estimated_usd: run.cost.estimated_usd,
        actual_usd: run.cost.actual_usd,
        unrecorded_calls: run.cost.unrecorded_calls,
    }
}

fn unavailable(reason: &str) -> GatewayRead {
    GatewayRead::Unavailable {
        reason: reason.trim().trim_end_matches('.').to_owned(),
    }
}

async fn read_gateway(target: &Target, days: u16) -> GatewayRead {
    match target {
        Target::Local { profile } => read_local(profile, days).await,
        Target::Remote { remote } => read_remote(remote).await,
    }
}

fn launch(profile: &str) -> Launch {
    Launch {
        mode: StartMode::New,
        model: None,
        provider: None,
        effort: None,
        profile: profile.to_owned(),
        folder: std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
        record: None,
        bench_replay: None,
        // A report never starts a gateway.
        no_ensure: true,
    }
}

/// Read a local gateway: its contracted methods, then its dashboard's totals.
async fn read_local(profile: &str, days: u16) -> GatewayRead {
    let home = hermes_client::default_home();
    let hermes_home = home.to_string_lossy().into_owned();
    let user_home = std::env::var("HOME").unwrap_or_default();
    let public = |text: &str| redact_paths(text, &hermes_home, &user_home);
    let options = DiscoverOptions {
        ensure: EnsurePolicy::Never,
        ..DiscoverOptions::default()
    };
    let endpoint = match discover_with(&home, &options).await {
        Ok(endpoint) => Arc::new(endpoint),
        Err(error) => {
            let failure = talaria_app::failure::LaunchFailure::from(error);
            return unavailable(&public(&failure.what));
        }
    };
    let Ok(profile_id) = endpoint.resolve_profile(profile) else {
        return unavailable(&format!("profile {profile} is not served by the gateway"));
    };
    let connection = match ConnectionService::open(&launch(profile), &home, None).await {
        Ok(connection) => connection,
        Err(failure) => return unavailable(&public(&failure.what)),
    };
    let client = connection.link.client();
    let plan = read_plan(&client).await;
    let account = read_account(&client).await;
    let analytics = read_dashboard(&home, endpoint, profile_id, days).await;
    connection.link.close().await;
    GatewayRead::Available(Box::new(GatewayFacts {
        plan,
        account,
        analytics,
    }))
}

/// Read a remote gateway over its contracted methods. Its dashboard is never asked: the
/// dashboard client speaks only to a local gateway, and none is built here.
async fn read_remote(name: &str) -> GatewayRead {
    let not_signed_in = || format!("not signed in to {name}; run talaria remote login {name}");
    let loaded = crate::remote::talaria_home().and_then(|home| {
        let remotes = crate::remote::Remotes::load(&home)?;
        let cfg = remotes
            .get(name)
            .map_err(|_| format!("no remote named {name} is configured"))?;
        let store = remotes
            .signed_in_store(&home, &cfg)?
            .ok_or_else(not_signed_in)?;
        match store.load() {
            Ok(Some(_)) => Ok((cfg, store)),
            Ok(None) => Err(not_signed_in()),
            Err(_) => Err(format!("the saved sign-in for {name} could not be read")),
        }
    });
    let (cfg, store) = match loaded {
        Ok(pair) => pair,
        Err(reason) => return unavailable(&reason),
    };
    if let Err(error) = hermes_client::remote::native_auth::ensure_signed_in(&cfg, &store).await {
        return unavailable(&match error {
            RemoteError::NotSignedIn { .. }
            | RemoteError::RefusedAfterRefresh { .. }
            | RemoteError::Refresh(RefreshError::SessionExpired { .. }) => not_signed_in(),
            _ => format!("could not sign in to {name}"),
        });
    }
    let profile = "default";
    let dial = RemoteDial::new(cfg, store, profile.to_owned());
    let connection = match ConnectionService::open_with_dial(&launch(profile), dial).await {
        Ok(connection) => connection,
        Err(failure) => return unavailable(&failure.what),
    };
    let client = connection.link.client();
    let plan = read_plan(&client).await;
    let account = read_account(&client).await;
    connection.link.close().await;
    GatewayRead::Available(Box::new(GatewayFacts {
        plan,
        account,
        analytics: AnalyticsRead::Remote,
    }))
}

fn call_options() -> CallOptions {
    CallOptions {
        timeout: Some(CALL_TIMEOUT),
    }
}

/// Why a gateway method gave no answer, in words that carry none of the gateway's own text.
fn call_reason(error: &CallError) -> &'static str {
    match error {
        CallError::Rpc(_) => "the gateway refused the request",
        CallError::TimedOut { .. } => "the gateway did not answer in time",
        CallError::BadResult { .. } => "the gateway's answer could not be read",
        CallError::NotConnected | CallError::Unknown { .. } => {
            "the connection to the gateway closed"
        }
        CallError::Encode | CallError::InvalidTimeout => "the request could not be sent",
    }
}

async fn read_plan(client: &Client) -> Option<UsageModel> {
    client
        .call_with::<usage_bars::Marker>(ProfileParams { profile: None }, call_options())
        .await
        .ok()
}

/// The session to ask about, from the gateway's answer to a request for its live sessions.
///
/// The answer has to say that it is the live list. One marked stored, marked anything else or
/// not marked at all names sessions that may not be open, so it gives an error and nothing is
/// asked. Among live sessions, one with a turn running comes first: the gateway does not
/// retire a session while it works.
fn open_session(reply: &Value) -> Result<Option<String>, &'static str> {
    let scope = serde_json::from_value::<Scope>(reply["scope"].clone());
    let (Ok(Scope::Live), Some(rows)) = (scope, reply["sessions"].as_array()) else {
        return Err(LIVE_UNCONFIRMED);
    };
    let id = |row: &Value| {
        row["session_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    };
    Ok(rows
        .iter()
        .filter(|row| row["running"] == true)
        .find_map(id)
        .or_else(|| rows.iter().find_map(id)))
}

/// The limits of the provider an open session runs on.
///
/// `session.account_usage` resolves its session, and resolving one that is not live makes the
/// gateway restore it. The contract has no account read that cannot restore, so only a
/// session the gateway itself lists as live is asked about, and with none the report says so.
///
/// One gap stays, and only the gateway can close it: an idle session can be retired between
/// the list and the question, and the gateway would then restore it to answer.
async fn read_account(client: &Client) -> AccountRead {
    let listed = client
        .call_raw(
            "session.list",
            json!({"scope": "live", "limit": LIVE_ROWS}),
            call_options(),
        )
        .await;
    let session_id = match listed.as_ref().map(open_session) {
        Ok(Ok(session_id)) => session_id,
        Ok(Err(reason)) => {
            return AccountRead::Failed {
                reason: reason.to_owned(),
            };
        }
        Err(error) => {
            return AccountRead::Failed {
                reason: call_reason(error).to_owned(),
            };
        }
    };
    let Some(session_id) = session_id else {
        return AccountRead::NoSession;
    };
    let params = SessionAccountUsageParams {
        session_id: session_id.clone(),
    };
    match client
        .call_with::<session_account_usage::Marker>(params, call_options())
        .await
    {
        Ok(usage) => AccountRead::Read {
            session_id,
            usage: Box::new(usage),
        },
        Err(error) => AccountRead::Failed {
            reason: call_reason(&error).to_owned(),
        },
    }
}

/// The dashboard's usage totals for the window. The route is in no contract, so its absence
/// and every failure cost only this part of the report. The request names no profile: the
/// ticket belongs to one, and the gateway reads that profile's totals.
async fn read_dashboard(
    home: &Path,
    endpoint: Arc<Endpoint>,
    profile_id: ProfileId,
    days: u16,
) -> AnalyticsRead {
    let origin = endpoint.api_origin().to_owned();
    let minter = Arc::new(NativeHttpMinter::new(
        home.to_path_buf(),
        endpoint,
        profile_id,
    ));
    let options = RestOptions {
        get_deadline: DASHBOARD_TIMEOUT,
        max_body: DASHBOARD_MAX_BODY,
        ..RestOptions::default()
    };
    // The client refuses any origin that is not a loopback address.
    let rest = match RestClient::new(&origin, minter, options) {
        Ok(rest) => rest,
        Err(error) => {
            return AnalyticsRead::Failed {
                reason: error.to_string(),
            };
        }
    };
    let path = format!("/api/analytics/usage?days={days}");
    match rest.get_json(&path).await {
        Ok(reply) => AnalyticsRead::Read(reply),
        Err(RestError::NotFound { .. }) => AnalyticsRead::NotOffered,
        // The error's text names the kind of failure and nothing the dashboard sent.
        Err(error) => AnalyticsRead::Failed {
            reason: error.to_string(),
        },
    }
}

/// Lay rows out in columns, two spaces in and two spaces apart.
fn columns(rows: &[Vec<String>]) -> String {
    let count = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut widths = vec![0; count];
    for row in rows {
        for (index, value) in row.iter().enumerate() {
            widths[index] = widths[index].max(UnicodeWidthStr::width(value.as_str()));
        }
    }
    let mut out = String::new();
    for row in rows {
        let mut line = String::from(" ");
        for (index, value) in row.iter().enumerate() {
            line.push(' ');
            line.push_str(value);
            if index + 1 < row.len() {
                let pad = widths[index] + 1 - UnicodeWidthStr::width(value.as_str());
                line.extend(std::iter::repeat_n(' ', pad));
            }
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// The report as text for a terminal.
pub fn render_text(report: &UsageReport) -> String {
    let mut out = String::new();
    for block in to_text(report) {
        match block {
            Block::Line(line) => {
                out.push_str(&line);
                out.push('\n');
            }
            Block::Table(rows) => out.push_str(&columns(&rows)),
        }
    }
    crate::terminal_text(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &[&str]) -> Vec<String> {
        std::iter::once("usage")
            .chain(args.iter().copied())
            .map(str::to_owned)
            .collect()
    }

    fn invalid(args: &[&str]) -> String {
        match parse(&words(args)) {
            Err(ParseError::Invalid(line)) => line,
            other => panic!("{args:?} gave {other:?}"),
        }
    }

    #[test]
    fn only_a_leading_usage_word_is_the_command() {
        let line = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert!(is_command(&line(&["usage"])));
        assert!(is_command(&line(&["usage", "--json"])));
        // After `--`, and anywhere but first, the word is a prompt.
        assert!(!is_command(&line(&["--", "usage"])));
        assert!(!is_command(&line(&["-p", "usage"])));
        assert!(!is_command(&line(&["Usage"])));
        assert!(!is_command(&line(&["usage of tokens"])));
        assert!(!is_command(&line(&[])));
    }

    #[test]
    fn arguments_parse_with_a_30_day_default() {
        assert_eq!(
            parse(&words(&[])),
            Ok(UsageArgs {
                days: 30,
                profile: None,
                remote: None,
                json: false
            })
        );
        assert_eq!(
            parse(&words(&["--days", "365", "--profile", "work", "--json"])),
            Ok(UsageArgs {
                days: 365,
                profile: Some("work".into()),
                remote: None,
                json: true
            })
        );
        assert_eq!(
            parse(&words(&["--days=1", "--remote", "lab"])).map(|args| (args.days, args.remote)),
            Ok((1, Some("lab".into())))
        );
        let Err(ParseError::Help(help)) = parse(&words(&["--help"])) else {
            panic!("--help is not help");
        };
        for part in [
            "Usage: talaria usage [OPTIONS]",
            "--days <N>",
            "from 1 to 365",
            "[default: 30]",
            "--profile <NAME>",
            "--remote <NAME>",
            "--json",
        ] {
            assert!(help.contains(part), "{part:?} is missing from\n{help}");
        }
    }

    #[test]
    fn invalid_arguments_say_what_is_wrong() {
        let days = "talaria usage: --days must be a whole number from 1 to 365.";
        for value in ["0", "-1", "366", "65536", "1.5", "seven", "", " 7", "+7"] {
            assert_eq!(invalid(&["--days", value]), days, "{value:?}");
        }
        let other = "talaria usage: invalid arguments. Run talaria usage --help.";
        for args in [
            &["--days"][..],
            &["--profile"],
            &["--profile", " "],
            &["--remote", ""],
            &["--verbose"],
            &["today"],
            &["--json", "--json"],
            &["--days", "7", "--days", "8"],
        ] {
            assert_eq!(invalid(args), other, "{args:?}");
        }
        for args in [
            &["--profile", "work", "--remote", "lab"][..],
            &["--remote", "lab", "--profile", "work"],
        ] {
            assert_eq!(
                invalid(args),
                "talaria usage: cannot combine --profile and --remote."
            );
        }
        for name in ["a b", "lab/one", "../lab", "lab\u{1b}[2J", &"x".repeat(33)] {
            assert_eq!(
                invalid(&["--remote", name]),
                "talaria usage: the remote name is not valid.",
                "{name:?}"
            );
        }
    }

    #[test]
    fn the_target_follows_the_flags_then_the_environment_then_the_settings() {
        let args = |profile: Option<&str>, remote: Option<&str>| UsageArgs {
            days: 30,
            profile: profile.map(str::to_owned),
            remote: remote.map(str::to_owned),
            json: false,
        };
        let plain = HermesConfig {
            binary: None,
            home: None,
            default_remote: None,
        };
        let with_default = HermesConfig {
            default_remote: Some("lab".into()),
            ..plain.clone()
        };
        let local = |profile: &str| Target::Local {
            profile: profile.into(),
        };
        let remote = |name: &str| Target::Remote {
            remote: name.into(),
        };
        assert_eq!(
            usage_target(&args(None, None), None, &plain),
            local("default")
        );
        assert_eq!(
            usage_target(&args(None, None), Some("  "), &plain),
            local("default")
        );
        assert_eq!(
            usage_target(&args(Some(" Work "), None), None, &with_default),
            local("work")
        );
        assert_eq!(
            usage_target(&args(None, Some("edge")), Some("/hermes"), &with_default),
            remote("edge")
        );
        // A set Hermes home means the local gateway, whatever the settings say.
        assert_eq!(
            usage_target(&args(None, None), Some("/hermes"), &with_default),
            local("default")
        );
        assert_eq!(
            usage_target(&args(None, None), None, &with_default),
            remote("lab")
        );
        assert_eq!(
            usage_target(&args(None, None), Some(""), &with_default),
            remote("lab")
        );
    }

    #[test]
    fn a_missing_runs_folder_is_empty_and_an_unlistable_one_is_not_read() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(
            read_runs(&home.path().join("absent"), 30, 0),
            RunsRead::Read {
                runs: Vec::new(),
                unreadable: 0,
            }
        );
        let empty = home.path().join("runs");
        std::fs::create_dir(&empty).unwrap();
        assert_eq!(
            read_runs(&empty, 30, 0),
            RunsRead::Read {
                runs: Vec::new(),
                unreadable: 0,
            }
        );
        assert!(!home.path().join("absent").exists());
        let file = home.path().join("file");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(read_runs(&file, 30, 0), RunsRead::Unreadable);
    }

    #[test]
    fn a_failed_gateway_method_is_described_without_the_gateways_text() {
        let refused = CallError::Rpc(hermes_client::RpcError {
            code: 5030,
            message: "secret-token-in-a-message".into(),
            reason: Some("provider_unavailable".into()),
            data: Some(json!({"detail": "secret-token-in-data"})),
        });
        assert_eq!(call_reason(&refused), "the gateway refused the request");
        let cases = [
            (
                CallError::TimedOut {
                    method: "usage.bars".into(),
                    after: CALL_TIMEOUT,
                },
                "the gateway did not answer in time",
            ),
            (
                CallError::BadResult {
                    method: "usage.bars".into(),
                    reason: "result did not decode",
                },
                "the gateway's answer could not be read",
            ),
            (
                CallError::NotConnected,
                "the connection to the gateway closed",
            ),
            (
                CallError::Unknown {
                    method: "usage.bars".into(),
                },
                "the connection to the gateway closed",
            ),
            (CallError::Encode, "the request could not be sent"),
            (CallError::InvalidTimeout, "the request could not be sent"),
        ];
        for (error, text) in cases {
            assert_eq!(call_reason(&error), text);
        }
        // A reason loses its final full stop, because it is printed inside a sentence.
        assert_eq!(
            unavailable(" Hermes is not running. "),
            GatewayRead::Unavailable {
                reason: "Hermes is not running".into()
            }
        );
    }

    #[test]
    fn only_a_reply_marked_live_names_a_session_to_ask_about() {
        let row = |id: &str, running: bool| json!({"session_id": id, "running": running});
        let rows = json!([
            row("idle-1", false),
            row("busy-1", true),
            row("busy-2", true)
        ]);
        // A running session first, since the gateway does not retire one.
        assert_eq!(
            open_session(&json!({"scope": "live", "sessions": rows})),
            Ok(Some("busy-1".to_owned()))
        );
        assert_eq!(
            open_session(&json!({"scope": "live", "sessions": [row("idle-1", false)]})),
            Ok(Some("idle-1".to_owned()))
        );
        // Rows without a usable identifier are passed over; no row is no session.
        assert_eq!(
            open_session(&json!({"scope": "live", "sessions": [
                {"running": true}, {"session_id": "", "running": true}, {"session_id": 7},
                row("idle-2", false)
            ]})),
            Ok(Some("idle-2".to_owned()))
        );
        assert_eq!(
            open_session(&json!({"scope": "live", "sessions": []})),
            Ok(None)
        );
        // Stored, any other mark, no mark, and no list: nothing is asked.
        for reply in [
            json!({"scope": "stored", "sessions": rows}),
            json!({"scope": "LIVE", "sessions": rows}),
            json!({"scope": "all", "sessions": rows}),
            json!({"scope": null, "sessions": rows}),
            json!({"scope": true, "sessions": rows}),
            json!({"scope": ["live"], "sessions": rows}),
            json!({"sessions": rows}),
            json!({"scope": "live"}),
            json!({"scope": "live", "sessions": {"session_id": "idle-1"}}),
            json!(null),
            json!([]),
        ] {
            assert_eq!(open_session(&reply), Err(LIVE_UNCONFIRMED), "{reply}");
        }
    }

    #[test]
    fn tables_are_laid_out_in_columns_and_hidden_characters_are_shown() {
        let rows = vec![
            vec!["MODEL".to_owned(), "INPUT".to_owned(), "ACTUAL".to_owned()],
            vec![
                "a".to_owned(),
                "1,000".to_owned(),
                "not recorded".to_owned(),
            ],
            vec!["宽模型".to_owned(), "7".to_owned(), "$1.50".to_owned()],
        ];
        assert_eq!(
            columns(&rows),
            "  MODEL   INPUT  ACTUAL\n  a       1,000  not recorded\n  宽模型  7      $1.50\n"
        );
        assert_eq!(columns(&[]), "");
        let report = build(&Inputs {
            days: 1,
            target: Target::Local {
                profile: "soft\u{ad}hyphen\u{e0041}".into(),
            },
            gateway: GatewayRead::Unavailable {
                reason: "offline".into(),
            },
            runs: RunsRead::Read {
                runs: Vec::new(),
                unreadable: 0,
            },
        });
        let text = render_text(&report);
        assert!(
            text.starts_with("Usage for the last 1 day, profile soft‹U+00AD›hyphen‹U+E0041›\n"),
            "{text}"
        );
        assert!(text.ends_with('\n'));
    }
}
