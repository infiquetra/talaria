//! Approval belongs to one local session and one immutable branch review.
use crate::{git_fixture::GitRepo, mock_gateway::MockGateway};
use serde_json::json;
use std::cell::Cell;
use talaria_app::app::{
    AppEffect, AppMessage, AppState, OpinionInput, OpinionJob, SecondOpinionPlan, UserAction,
    update,
};
use talaria_app::launch::SessionRequest;
use talaria_app::sessions::SessionService;
use talaria_tui::{live::LiveSection, second_opinion::Card, theme::surfaces::ViewStyles};

fn request(state: &mut AppState) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::User(UserAction::Submit("/second-opinion".into())),
    )
}

#[tokio::test]
async fn remote_session_refuses_before_reading_a_catalogue_or_starting_a_run() {
    let (gateway, client, _inbound) = MockGateway::start().await;
    let service = SessionService::with_client("fixture", client);
    let opened = service
        .open(SessionRequest::Latest {
            workspace: "/work/proj".into(),
        })
        .await
        .unwrap();
    let mut state = AppState::new("fixture");
    state.attached_to_remote_gateway();
    update(
        &mut state,
        AppMessage::Opened {
            opened,
            notice: None,
        },
    );
    let effects = request(&mut state);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::CommitLines(lines)
        if lines.len() == 1 && lines[0].contains("local Git checkout")))
    );
    assert!(gateway.requests("model.options").is_empty());
    assert!(gateway.requests("prompt.submit").is_empty());
}

fn catalogue(gateway: &MockGateway, authenticated: bool) {
    gateway.set_model_options(
        json!({
            "provider":"original", "model":"main", "providers":[
              {"name":"Original","slug":"original","models":["main"],"authenticated":true},
              {"name":"Other","slug":"other","models":["review-a"],"authenticated":authenticated},
              {"name":"Third","slug":"third","models":["review-b"],"authenticated":authenticated}
            ]
        }),
        json!({"providers":[]}),
    );
}

async fn local(git: &GitRepo, gateway: &MockGateway, client: &hermes_client::Client) -> AppState {
    let cwd = git.repo.to_str().unwrap();
    gateway.set_resume_cwd(Some(cwd));
    catalogue(gateway, true);
    let service = SessionService::with_client("fixture", client.clone());
    let mut opened = service
        .open(SessionRequest::Latest {
            workspace: cwd.into(),
        })
        .await
        .unwrap();
    opened.info.cwd = Some(cwd.into());
    opened.info.provider = Some("original".into());
    let mut state = AppState::new("fixture");
    state.profile = "fixture".into();
    state.launch_folder = git.repo.clone();
    update(
        &mut state,
        AppMessage::Opened {
            opened,
            notice: None,
        },
    );
    state
}

fn commit(git: &GitRepo) {
    std::fs::write(git.repo.join("review.txt"), "committed\n").unwrap();
    git.ok(&git.repo, &["add", "review.txt"]);
    commit_as_test(git, &["-m", "change"]);
}

fn commit_as_test(git: &GitRepo, args: &[&str]) {
    let mut command = vec![
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "commit",
    ];
    command.extend_from_slice(args);
    git.ok(&git.repo, &command);
}

fn job(effects: Vec<AppEffect>) -> Box<OpinionJob> {
    let mut jobs = effects.into_iter().filter_map(|effect| match effect {
        AppEffect::SecondOpinion(job) => Some(job),
        AppEffect::Send(_) => panic!("unexpected session submission"),
        _ => None,
    });
    let only = jobs.next().expect("one review job");
    assert!(jobs.next().is_none());
    only
}

async fn plan(
    state: &mut AppState,
    effects: Vec<AppEffect>,
    client: &hermes_client::Client,
) -> Vec<AppEffect> {
    let reply = job(effects)
        .run(Some(client.clone()), |_, _, _| async {
            panic!("launch before confirmation and revalidation")
        })
        .await;
    update(state, reply)
}

fn press(state: &mut AppState, id: u64, input: OpinionInput) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::User(UserAction::SecondOpinion(id, input)),
    )
}

fn approve(state: &mut AppState, id: u64) -> Vec<AppEffect> {
    for c in "yes".chars() {
        let effects = press(state, id, OpinionInput::Type(c));
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, AppEffect::SecondOpinion(_)))
        );
    }
    press(state, id, OpinionInput::Enter)
}

fn assert_card(plan: &SecondOpinionPlan) {
    use ratatui::{buffer::Buffer, layout::Rect};
    let views = ViewStyles::default();
    let drawn = Cell::new(false);
    let card = Card {
        plan,
        views: &views,
        answer: "",
        drawn: &drawn,
    };
    let area = Rect::new(0, 0, 80, 24);
    let mut buf = Buffer::empty(area);
    card.render(area, &mut buf);
    assert!(drawn.get());
    let text: String = buf.content.iter().map(|cell| cell.symbol()).collect();
    assert!(
        text.contains(&format!("{}..{}", &plan.base[..12], &plan.head[..12])),
        "{text}"
    );
    assert!(text.contains(&format!("{} bytes", plan.diff_bytes)));
    for item in [
        "1 file",
        "correctness",
        "security",
        "simplicity",
        "other / review-a",
        "third / review-b",
        "100000",
        "Estimated cost unknown",
        "Esc decline",
        "yes",
    ] {
        assert!(text.contains(item), "{item} missing from {text}");
    }
    assert!(!text.contains("$0.00"));
}

#[tokio::test]
async fn authenticated_plan_requires_explicit_consent_and_returns_a_literal_draft() {
    let git = GitRepo::new();
    commit(&git);
    let (gateway, client, _inbound) = MockGateway::start().await;
    let mut state = local(&git, &gateway, &client).await;
    let effects = request(&mut state);
    plan(&mut state, effects, &client).await;
    let card = state.view().second_opinion.unwrap();
    assert_card(card.plan);
    let first = card.id;
    assert!(
        press(&mut state, first, OpinionInput::Enter)
            .iter()
            .all(|e| !matches!(e, AppEffect::SecondOpinion(_)))
    );
    assert!(
        !press(&mut state, first, OpinionInput::Decline)
            .iter()
            .any(|e| matches!(e, AppEffect::SecondOpinion(_)))
    );
    assert!(state.view().second_opinion.is_none());
    let effects = request(&mut state);
    plan(&mut state, effects, &client).await;
    let id = state.view().second_opinion.unwrap().id;
    assert_ne!(first, id);
    assert!(
        !approve(&mut state, first)
            .iter()
            .any(|e| matches!(e, AppEffect::SecondOpinion(_)))
    );
    assert_eq!(state.view().second_opinion.unwrap().answer, "");
    let effects = approve(&mut state, id);
    let launch = job(plan(&mut state, effects, &client).await);
    assert!(
        !approve(&mut state, id)
            .iter()
            .any(|e| matches!(e, AppEffect::SecondOpinion(_)))
    );
    assert!(state.view().second_opinion.is_none());
    let run = tempfile::tempdir().unwrap();
    let calls = Cell::new(0);
    let reply = launch
        .run(Some(client.clone()), |cwd, profile, approved| {
            calls.set(calls.get() + 1);
            assert_eq!(cwd, git.repo);
            assert_eq!(profile, "fixture");
            assert_eq!(approved.base, git.local_main);
            assert_eq!(approved.staffing().tiers.len(), 5);
            let path = run.path().to_owned();
            async move {
                std::fs::write(
                    path.join("outcome.json"),
                    json!({"result":{"status":"reviewed","summary":"/help"}}).to_string(),
                )
                .unwrap();
                Ok(path)
            }
        })
        .await;
    let effects = update(&mut state, reply);
    assert_eq!(calls.get(), 1);
    assert!(
        effects
            .iter()
            .any(|e| matches!(e,AppEffect::LoadLiteralDraft(text) if text=="/help"))
    );
    assert!(!effects.iter().any(|e| matches!(e, AppEffect::Send(_))));
    assert_eq!(state.draft, "/help");
    let reads = gateway.requests("model.options");
    assert_eq!(reads.len(), 3);
    assert!(
        reads
            .iter()
            .all(|call| call.params["session_id"] == state.opened.as_ref().unwrap().session_id)
    );
    assert!(gateway.requests("prompt.submit").is_empty());
    assert!(gateway.requests("config.set").is_empty());
}

#[tokio::test]
async fn no_commits_lost_authentication_and_moved_head_cannot_launch() {
    let git = GitRepo::new();
    let (gateway, client, _inbound) = MockGateway::start().await;
    let mut state = local(&git, &gateway, &client).await;
    std::fs::write(git.repo.join("review.txt"), "unsaved\n").unwrap();
    let effects = request(&mut state);
    let refused = plan(&mut state, effects, &client).await;
    assert!(refused.iter().any(|e|matches!(e,AppEffect::CommitLines(lines) if lines.len()==1 && lines[0].contains("commits ahead"))));
    assert!(state.view().second_opinion.is_none());
    commit(&git);
    for change_head in [false, true] {
        catalogue(&gateway, true);
        let effects = request(&mut state);
        plan(&mut state, effects, &client).await;
        let id = state.view().second_opinion.unwrap().id;
        if change_head {
            commit_as_test(&git, &["--allow-empty", "-m", "change head"]);
        } else {
            catalogue(&gateway, false);
        }
        let effects = approve(&mut state, id);
        let refused = plan(&mut state, effects, &client).await;
        assert!(
            !refused
                .iter()
                .any(|e| matches!(e, AppEffect::SecondOpinion(_)))
        );
        assert!(
            refused
                .iter()
                .any(|e| matches!(e,AppEffect::CommitLines(lines) if lines.len()==1))
        );
        assert!(state.view().second_opinion.is_none());
    }
}

#[tokio::test]
async fn later_edits_survive_and_stale_replies_are_discarded() {
    let git = GitRepo::new();
    commit(&git);
    let (gateway, client, _inbound) = MockGateway::start().await;
    let mut state = local(&git, &gateway, &client).await;
    let effects = request(&mut state);
    plan(&mut state, effects, &client).await;
    let id = state.view().second_opinion.unwrap().id;
    let effects = approve(&mut state, id);
    let launch = job(plan(&mut state, effects, &client).await);
    let run = tempfile::tempdir().unwrap();
    std::fs::write(
        run.path().join("outcome.json"),
        r#"{"result":{"status":"reviewed","summary":"the review"}}"#,
    )
    .unwrap();
    let reply = launch
        .run(Some(client.clone()), |_, _, _| async {
            Ok(run.path().to_owned())
        })
        .await;
    state.draft = "newer draft".into();
    let effects = update(&mut state, reply);
    assert_eq!(state.draft, "newer draft");
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, AppEffect::LoadLiteralDraft(_)))
    );
    state.draft.clear();
    assert!(
        request(&mut state)
            .iter()
            .any(|e| matches!(e,AppEffect::LoadLiteralDraft(text) if text=="the review"))
    );
    state.draft.clear();
    let effects = request(&mut state);
    state
        .link_epoch
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let stale = plan(&mut state, effects, &client).await;
    assert!(
        !stale
            .iter()
            .any(|e| matches!(e, AppEffect::SecondOpinion(_)))
    );
    assert!(state.view().second_opinion.is_none());
}
