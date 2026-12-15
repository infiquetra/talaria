//! Frames a launch sends. The stub sends none, so each test fails on an empty recording.

use crate::mock_gateway;

use std::collections::BTreeSet;
use std::path::PathBuf;

use mock_gateway::StandaloneGateway;
use serde_json::Value;
use talaria_app::bg::{
    CancelToken, LaunchConn, LaunchIds, LaunchLink, LaunchOrigin, LaunchRequest, LinkScope,
    WorktreeWanted, run_launch,
};
use talaria_app::worktree::GitRunner;

fn request(profile: &str, worktree: bool) -> LaunchRequest {
    LaunchRequest {
        prompt: "Reply with the single word: ready".to_owned(),
        profile: profile.to_owned(),
        // The folder check canonicalises the folder sent, so it must exist here.
        folder: launch_folder(),
        model: Some("fixture-model".to_owned()),
        provider: Some("fixture-provider".to_owned()),
        effort: Some("low".to_owned()),
        worktree: worktree.then_some(WorktreeWanted { name: None }),
        origin: LaunchOrigin::CommandLine,
    }
}

fn launch_folder() -> PathBuf {
    std::env::temp_dir()
        .canonicalize()
        .expect("the temporary folder exists")
}

fn ids() -> LaunchIds {
    LaunchIds {
        request_id: "req-1".to_owned(),
        submission_id: "sub-1".to_owned(),
    }
}

fn keys_of(params: &Value) -> BTreeSet<String> {
    params
        .as_object()
        .map(|object| object.keys().cloned().collect())
        .unwrap_or_default()
}

fn has_key(value: &Value, name: &str) -> bool {
    match value {
        Value::Object(map) => {
            map.contains_key(name) || map.values().any(|child| has_key(child, name))
        }
        Value::Array(items) => items.iter().any(|child| has_key(child, name)),
        _ => false,
    }
}

async fn launch_in(home: &std::path::Path, profile: &str, foreground: &str) {
    let link = LaunchLink::open(home, foreground).await.expect("link");
    let conn = LaunchConn::Link(link);
    let _ = run_launch(
        &conn,
        &GitRunner::from_env(),
        request(profile, false),
        ids(),
        None,
        CancelToken::new(),
    )
    .await;
}

#[tokio::test]
async fn command_line_launch_sends_exact_frames() {
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    launch_in(home.path(), "fixture", "fixture").await;
    let creates = gateway.requests("session.create");
    assert_eq!(creates.len(), 1, "no session.create frame");
    let keys = keys_of(&creates[0].params);
    let expected = BTreeSet::from([
        "request_id".to_owned(),
        "source".to_owned(),
        "cwd".to_owned(),
        "model".to_owned(),
        "provider".to_owned(),
        "reasoning".to_owned(),
    ]);
    assert_eq!(keys, expected);
    assert_eq!(creates[0].params["source"], "tui");
    let submits = gateway.requests("prompt.submit");
    assert_eq!(submits.len(), 1, "no prompt.submit frame");
    assert_eq!(
        keys_of(&submits[0].params),
        BTreeSet::from([
            "session_id".to_owned(),
            "text".to_owned(),
            "submission_id".to_owned(),
        ])
    );
    assert_eq!(
        submits[0].params["text"],
        "Reply with the single word: ready"
    );
    let detaches = gateway.requests("session.detach");
    assert_eq!(detaches.len(), 1, "no session.detach frame");
    assert!(detaches[0].params.get("end_reason").is_none());
}

#[tokio::test]
async fn host_link_routes_profile() {
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    launch_in(home.path(), "fixture", "default").await;
    let creates = gateway.requests("session.create");
    assert_eq!(creates.len(), 1, "no session.create frame");
    assert_eq!(creates[0].params["profile"], "fixture");
    let submits = gateway.requests("prompt.submit");
    assert_eq!(submits.len(), 1, "no prompt.submit frame");
    assert_eq!(submits[0].params["profile"], "fixture");
}

#[tokio::test]
async fn profile_only_link_cannot_launch_elsewhere() {
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_refuse_host_scope(true);
    let _binding = hermes_client::ticket::TicketError::BindingRejected;
    let _refused = hermes_client::ticket::TicketError::Refused(String::new());
    launch_in(home.path(), "fixture", "fixture").await;
    assert_eq!(
        gateway.requests("session.create").len(),
        1,
        "no session.create frame"
    );
    let link = LaunchLink::open(home.path(), "fixture")
        .await
        .expect("link");
    assert!(matches!(
        link.scope(),
        LinkScope::ProfileOnly { profile } if profile == "fixture"
    ));
    let before = gateway.requests("session.create").len();
    launch_in(home.path(), "default", "fixture").await;
    assert_eq!(
        gateway.requests("session.create").len(),
        before,
        "profile-only link sent a frame"
    );
}

#[tokio::test]
async fn create_retry_reuses_request_id() {
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    // Error 5001 leaves the create's outcome unknown on a connection that is still open.
    gateway.set_behavior(
        "session.create",
        mock_gateway::Behavior::FailCode {
            code: 5001,
            message: "storage_unavailable".to_owned(),
            reason: Some("storage_unavailable".to_owned()),
        },
    );
    launch_in(home.path(), "fixture", "fixture").await;
    let creates = gateway.requests("session.create");
    assert_eq!(creates.len(), 2, "no session.create frame");
    assert_eq!(creates[0].params, creates[1].params);

    // A dropped connection is never retried.
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_behavior("session.create", mock_gateway::Behavior::DropBeforeReply);
    launch_in(home.path(), "fixture", "fixture").await;
    assert_eq!(
        gateway.requests("session.create").len(),
        1,
        "a dropped create was resent"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_requests_are_left_alone() {
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    // Delay the submit's reply so a server request reaches the subscribed launch connection
    // before the launch lets go. (A held frame would stop the mock writing anything at all.)
    gateway.set_delay("prompt.submit", Some(std::time::Duration::from_millis(600)));
    let path = home.path().to_path_buf();
    let launch = tokio::spawn(async move { launch_in(&path, "fixture", "fixture").await });
    assert!(
        gateway.wait_for_method("prompt.submit").is_some(),
        "no prompt.submit frame"
    );
    assert_eq!(
        gateway.requests("session.create").len(),
        1,
        "no session.create frame"
    );
    let kinds = gateway.server_request_kinds();
    let kind = kinds
        .iter()
        .find(|kind| kind.as_str() == "sudo")
        .or_else(|| kinds.first())
        .expect("a server request kind")
        .clone();
    // The mock writes server requests on its own runtime.
    let _id = std::thread::scope(|scope| {
        scope
            .spawn(|| gateway.block_on(gateway.server_request(&kind)))
            .join()
            .expect("the server request was written")
    });
    launch.await.expect("the launch task");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(
        gateway.answers().is_empty(),
        "a server request was answered"
    );
}

#[tokio::test]
async fn end_reason_only_for_abandoned_sessions() {
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    launch_in(home.path(), "fixture", "fixture").await;
    let detaches = gateway.requests("session.detach");
    assert_eq!(detaches.len(), 1, "no session.detach frame");
    assert!(detaches[0].params.get("end_reason").is_none());
    gateway.set_behavior("prompt.submit", mock_gateway::Behavior::VoiceStopped);
    launch_in(home.path(), "fixture", "fixture").await;
    let detaches = gateway.requests("session.detach");
    let abandoned = detaches
        .iter()
        .any(|frame| frame.params["end_reason"] == "launch_abandoned");
    assert!(abandoned, "abandoned detach has no end reason");
}

#[tokio::test]
async fn forbidden_keys_never_sent() {
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    launch_in(home.path(), "fixture", "fixture").await;
    assert_eq!(
        gateway.requests("session.create").len(),
        1,
        "no session.create frame"
    );
    let banned = ["title", "hidden", "cwd_explicit", "finite", "unattended"];
    for frame in gateway.seen() {
        for name in banned {
            assert!(!has_key(&frame.params, name), "forbidden key {name}");
        }
    }
    assert!(gateway.forbidden_keys().is_empty());
}

// ---------------------------------------------------------------------------------------------
// Interactive launches through a remote gateway, whose folders are on another machine. The
// mock serves only `/srv/gateway-home` and `/tmp`, so this machine's launch folder is refused
// there exactly as Hermes refuses a `cwd` that is not one of its own folders.
// ---------------------------------------------------------------------------------------------

mod remote_launch {
    use super::mock_gateway::{self, StandaloneGateway};
    use std::path::{Path, PathBuf};

    use hermes_client::liveness::GatewayDial;
    use serde_json::{Value, json};
    use talaria_app::app::{AppMessage, AppState, Ready, connect_and_open, quit, update};
    use talaria_app::connection::ConnectionService;
    use talaria_app::failure::LaunchFailure;
    use talaria_app::launch::{Launch, RemoteTarget, StartMode};

    const LAUNCH_ID: &str = "0123456789abcdef";
    const GATEWAY_HOME: &str = "/srv/gateway-home";

    struct Rig {
        gateway: StandaloneGateway,
        home: tempfile::TempDir,
        /// A folder that exists only on this machine.
        folder: PathBuf,
        _folder: tempfile::TempDir,
    }

    fn rig() -> Rig {
        let home = tempfile::tempdir().expect("home");
        let folder = tempfile::tempdir().expect("folder");
        let gateway = StandaloneGateway::start(home.path());
        gateway.serve_folders(&[GATEWAY_HOME, "/tmp"]);
        Rig {
            gateway,
            folder: folder.path().canonicalize().expect("canonical folder"),
            home,
            _folder: folder,
        }
    }

    fn launch(mode: StartMode, folder: &Path) -> Launch {
        Launch {
            mode,
            model: None,
            provider: None,
            effort: None,
            profile: "fixture".to_owned(),
            folder: folder.to_path_buf(),
            record: None,
            bench_replay: None,
            no_ensure: true,
        }
    }

    fn target(cwd: Option<&str>) -> RemoteTarget {
        RemoteTarget {
            remote_arg: Some("work".to_owned()),
            cwd: cwd.map(str::to_owned),
        }
    }

    /// Open as `talaria --remote work [--cwd …]` does, or as a local launch with `None`.
    async fn open(
        rig: &Rig,
        mode: StartMode,
        remote: Option<RemoteTarget>,
    ) -> Result<Ready, LaunchFailure> {
        let launch = launch(mode, &rig.folder);
        let dial = GatewayDial::new(rig.home.path().to_path_buf(), launch.profile.clone());
        let connection = ConnectionService::open_with_dial(&launch, dial)
            .await
            .expect("connection");
        let connection = match remote {
            Some(remote) => connection.with_remote(remote),
            None => connection,
        };
        connect_and_open(
            launch,
            rig.home.path().to_path_buf(),
            LAUNCH_ID.to_owned(),
            Some(connection),
        )
        .await
    }

    fn failure(result: Result<Ready, LaunchFailure>) -> LaunchFailure {
        match result {
            Ok(ready) => panic!("expected a failure, opened {}", ready.opened.session_id),
            Err(failure) => failure,
        }
    }

    fn resumable(cwd: &str) -> Value {
        let mut snapshot = mock_gateway::recorded_resume_snapshot();
        snapshot["prompts"] = json!([]);
        snapshot["info"]["cwd"] = json!(cwd);
        snapshot
    }

    fn create_params(rig: &Rig) -> Value {
        let creates = rig.gateway.requests("session.create");
        assert_eq!(creates.len(), 1, "one session.create");
        creates[0].params.clone()
    }

    fn resume_params(rig: &Rig) -> Value {
        let resumes = rig.gateway.requests("session.resume");
        assert_eq!(resumes.len(), 1, "one session.resume");
        resumes[0].params.clone()
    }

    #[tokio::test]
    async fn new_session_without_cwd_works_in_the_gateway_folder() {
        let rig = rig();
        let ready = open(&rig, StartMode::New, Some(target(None)))
            .await
            .expect("the gateway chooses the folder");
        let params = create_params(&rig);
        assert!(params.get("cwd").is_none(), "cwd was sent: {params}");
        assert!(
            !params
                .to_string()
                .contains(&rig.folder.display().to_string()),
            "this machine's folder reached the gateway: {params}"
        );
        assert_eq!(ready.opened.info.cwd.as_deref(), Some(GATEWAY_HOME));
        assert!(ready.notice.is_none());
    }

    #[tokio::test]
    async fn new_session_sends_cwd_exactly_as_typed() {
        let rig = rig();
        // `/tmp` is a link on some machines; only the gateway may resolve its own folders.
        let ready = open(&rig, StartMode::New, Some(target(Some("/tmp"))))
            .await
            .expect("an existing gateway folder");
        assert_eq!(create_params(&rig)["cwd"], "/tmp");
        assert_eq!(ready.opened.info.cwd.as_deref(), Some("/tmp"));
    }

    #[tokio::test]
    async fn a_refused_cwd_names_the_folder() {
        let rig = rig();
        let refused = failure(open(&rig, StartMode::New, Some(target(Some("/srv/missing")))).await);
        assert_eq!(
            refused.render(),
            "talaria: the remote gateway refused the folder /srv/missing: it must be an existing \
             folder on the gateway's machine.\nNext step: Pass --cwd with a folder that exists \
             on that machine, or leave --cwd out to use the gateway's own folder.\n"
        );
        assert_eq!(refused.exit_code, 1);
        assert_eq!(create_params(&rig)["cwd"], "/srv/missing");
    }

    #[tokio::test]
    async fn a_refused_gateway_folder_suggests_cwd() {
        let rig = rig();
        rig.gateway.serve_folders(&[]);
        let refused = failure(open(&rig, StartMode::New, Some(target(None))).await);
        assert_eq!(refused.exit_code, 1);
        let text = refused.render();
        assert!(
            text.contains("refused the folder it chose for the new session (invalid_params)"),
            "{text}"
        );
        assert!(text.contains("Pass --cwd <remote-path>"), "{text}");
    }

    #[tokio::test]
    async fn local_new_session_still_sends_this_folder() {
        let rig = rig();
        let refused = failure(open(&rig, StartMode::New, None).await);
        // A local launch keeps sending its own folder; this gateway has no such folder.
        assert_eq!(
            create_params(&rig)["cwd"],
            json!(rig.folder.display().to_string())
        );
        assert_eq!(
            refused.render(),
            "talaria: Hermes refused the request (invalid_params).\nNext step: Run the command \
             again; if it keeps failing, report the reason.\n"
        );
    }

    #[tokio::test]
    async fn continue_without_cwd_opens_the_newest_session_of_the_profile() {
        let rig = rig();
        rig.gateway.set_resume_snapshot(resumable("/srv/elsewhere"));
        let ready = open(&rig, StartMode::Continue, Some(target(None)))
            .await
            .expect("no folder of this machine is compared");
        let params = resume_params(&rig);
        assert_eq!(params["latest"], "tui");
        assert!(params.get("workspace").is_none(), "{params}");
        assert_eq!(ready.opened.info.cwd.as_deref(), Some("/srv/elsewhere"));
        assert!(rig.gateway.requests("session.detach").is_empty());
    }

    #[tokio::test]
    async fn continue_with_cwd_keeps_sessions_in_that_folder() {
        let rig = rig();
        rig.gateway.set_resume_snapshot(resumable("/srv/proj/sub"));
        let ready = open(&rig, StartMode::Continue, Some(target(Some("/srv/proj/"))))
            .await
            .expect("a session below the folder");
        assert_eq!(resume_params(&rig)["workspace"], "/srv/proj");
        assert_eq!(ready.opened.info.cwd.as_deref(), Some("/srv/proj/sub"));
    }

    #[tokio::test]
    async fn continue_with_cwd_lets_another_folder_go() {
        let rig = rig();
        rig.gateway
            .set_resume_snapshot(resumable("/srv/project-two"));
        let refused = failure(
            open(
                &rig,
                StartMode::Continue,
                Some(target(Some("/srv/project"))),
            )
            .await,
        );
        assert_eq!(
            refused.render(),
            "talaria: no earlier session found for /srv/project on the remote gateway.\n\
             Next step: Start a new one without -c, or choose one with --resume.\n"
        );
        assert_eq!(refused.exit_code, 1);
        assert_eq!(rig.gateway.requests("session.detach").len(), 1);
    }

    #[tokio::test]
    async fn local_continue_still_compares_this_machine_folder() {
        let rig = rig();
        rig.gateway.set_resume_snapshot(resumable("/srv/elsewhere"));
        let refused = failure(open(&rig, StartMode::Continue, None).await);
        assert_eq!(
            resume_params(&rig)["workspace"],
            json!(rig.folder.display().to_string())
        );
        assert_eq!(refused.what, "no earlier session found for this folder.");
        assert_eq!(rig.gateway.requests("session.detach").len(), 1);
    }

    #[tokio::test]
    async fn quit_hint_names_the_remote_and_its_folder() {
        let rig = rig();
        rig.gateway.set_resume_snapshot(resumable("/srv/elsewhere"));
        let remote = target(None);
        let ready = open(&rig, StartMode::Continue, Some(remote.clone()))
            .await
            .expect("opened");
        let mut state = AppState::new(LAUNCH_ID);
        state.profile = "fixture".to_owned();
        state.resume_through(remote);
        update(
            &mut state,
            AppMessage::Opened {
                opened: ready.opened,
                notice: None,
            },
        );
        let (_detached, code, hint) = quit(&mut state).await;
        assert_eq!(code, 0);
        assert_eq!(
            hint,
            "Resume this session with:\n  talaria --resume stored-1 --remote work --profile \
             fixture\n  It works in /srv/elsewhere on the gateway's machine.\n  talaria -c \
             --remote work --profile fixture opens the newest session on that gateway.\n"
        );
        ready.connection.link.close().await;
    }
}
