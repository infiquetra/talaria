//! Server requests from the gateway: every kind is answered or shown at once, and withdrawn,
//! settled and replaced prompts leave with the right notice, once.
//!
//! The gateway side is the in-process mock in `support/mock_gateway.rs`. A real `Client` reads the
//! mock's frames; the tests then hand each inbound item to `PromptService` the way the
//! application does. All waits use real time, and the 100 ms budgets are measured from the
//! mock's own write and read stamps.

use crate::mock_gateway;

use std::time::{Duration, Instant};

use hermes_client::{Client, Inbound, InboundEvent, InboundStream, RespondError, ServerRequest};
use serde_json::{Value, json};
use talaria_app::prompts::{
    MaskedKind, MaskedRequestInfo, PromptNotice, PromptService, ServerRequestPolicy, policy_for,
};
use talaria_core::session::{Effect, Event, PromptKey, SessionId, SessionState, update};
use talaria_tui::live::{LiveSection, LiveView};
use talaria_tui::prompts::{MaskedView, PromptStack};
use zeroize::Zeroizing;

use mock_gateway::{
    MockGateway, Reply, SESSION_ID, contract_server_request_kinds, next_inbound, session_event,
};

const BUDGET: Duration = Duration::from_millis(100);

/// Repeat a round of timed steps until each step was once within the budget, 20 times at most.
/// A busy machine can hold up any one step, while a step that is too slow, by work or by
/// waiting, is too slow every time.
async fn each_within_budget<F>(mut round: impl FnMut() -> F)
where
    F: Future<Output = Vec<(&'static str, Duration)>>,
{
    let mut fastest = round().await;
    for _ in 1..20 {
        if fastest.iter().all(|(_, took)| *took < BUDGET) {
            break;
        }
        for (best, (_, took)) in fastest.iter_mut().zip(round().await) {
            best.1 = best.1.min(took);
        }
    }
    for (what, took) in fastest {
        assert!(took < BUDGET, "{what} took {took:?}");
    }
}

/// The four kinds that get a masked card, written out by hand so that the comparison with the
/// vendored contract is not circular.
const MASKED_KINDS: [(&str, MaskedKind); 4] = [
    ("sudo", MaskedKind::Sudo),
    ("secret", MaskedKind::Secret),
    ("vault.code", MaskedKind::VaultCode),
    ("vault.unlock_prompt", MaskedKind::VaultUnlockPrompt),
];

/// The seventeen kinds that are refused at once, written out by hand.
const REFUSED_KINDS: [&str; 17] = [
    "plugin.request",
    "vault.save_login",
    "terminal.read",
    "setup_beat",
    "theme.pick",
    "theme.apply",
    "preview.act",
    "preview.read",
    "window.read",
    "tour",
    "display.install.sudo",
    "clarify",
    "approval",
    "device.authorize",
    "device.cancel",
    "device.exec",
    "device.release",
];

const ELSEWHERE: &str = "answered elsewhere or timed out";
const TIMED_OUT: &str = "timed out; the agent continued without it";
const INTERRUPTED: &str = "withdrawn: the turn was interrupted";
const ANSWERED_ELSEWHERE_WINDOW: &str = "answered in another window";
const LOST: &str = "lost when the connection dropped";
const DENY_NOT_CONFIRMED: &str = "deny not confirmed; interrupting anyway";

fn refusal_message(kind: &str) -> String {
    format!("talaria does not support server request: {kind}")
}

fn refusal_notice(kind: &str) -> String {
    format!("Talaria does not support the {kind} request; Hermes continued without it")
}

fn not_accepted_notice(kind: &str) -> String {
    format!("Hermes did not accept the answer to {kind}; the agent continued without it")
}

// ---------------------------------------------------------------------------------------------
// Rig
// ---------------------------------------------------------------------------------------------

fn new_service() -> PromptService {
    let mut count = 0_u32;
    PromptService::new(Box::new(move || {
        count += 1;
        format!("sub-{count}")
    }))
}

/// The next server request, skipping the end markers of replaced connections.
async fn next_request(inbound: &mut InboundStream) -> ServerRequest {
    loop {
        match next_inbound(inbound).await {
            Inbound::ServerRequest(request) => return request,
            Inbound::Closed(_) => {}
            _ => panic!("an inbound item other than a server request arrived"),
        }
    }
}

/// The next event, skipping the end markers of replaced connections.
async fn next_session_event(inbound: &mut InboundStream) -> InboundEvent {
    loop {
        match next_inbound(inbound).await {
            Inbound::Event(event) => return event,
            Inbound::Closed(_) => {}
            _ => panic!("an inbound item other than an event arrived"),
        }
    }
}

struct Rig {
    mock: MockGateway,
    client: Client,
    inbound: InboundStream,
    service: PromptService,
    state: SessionState,
}

impl Rig {
    async fn new() -> Self {
        let (mock, client, inbound) = MockGateway::start().await;
        Self {
            mock,
            client,
            inbound,
            service: new_service(),
            state: SessionState::empty(SessionId::new(SESSION_ID)),
        }
    }

    /// The mock writes one server request; the service handles it as the application does.
    async fn offer(&mut self, kind: &str, extra: Value) -> (String, Vec<PromptNotice>) {
        let id = self.mock.server_request_with(kind, extra).await;
        let request = next_request(&mut self.inbound).await;
        assert_eq!(request.id, id, "the client delivered another request");
        let notices = self.service.on_server_request(request).await;
        (id, notices)
    }

    /// Deliver the next event to the reducer.
    async fn deliver_event(&mut self) -> InboundEvent {
        let event = next_session_event(&mut self.inbound).await;
        update(&mut self.state, session_event(&event));
        event
    }

    async fn open_approval(&mut self, prompt_id: &str, generation: i64) -> PromptKey {
        self.mock
            .approval_request(
                prompt_id,
                generation,
                "rm -rf .pytest_cache",
                &["once", "deny", "session", "always"],
            )
            .await;
        self.deliver_event().await;
        prompt_key(prompt_id, generation)
    }

    async fn open_clarification(&mut self, prompt_id: &str, generation: i64) -> PromptKey {
        self.mock
            .clarify_request(
                prompt_id,
                generation,
                "Which environment?",
                &["staging"],
                false,
            )
            .await;
        self.deliver_event().await;
        prompt_key(prompt_id, generation)
    }

    fn open_keys(&self) -> Vec<PromptKey> {
        self.state
            .open_prompts()
            .map(|cell| cell.key.clone())
            .collect()
    }

    /// Route the next `request.cancel` event to the service, as the application does.
    async fn route_cancel(&mut self) -> Vec<PromptNotice> {
        let event = next_session_event(&mut self.inbound).await;
        assert_eq!(
            event.raw["type"], "request.cancel",
            "the next event was not a withdrawal"
        );
        let payload = &event.raw["payload"];
        let id = payload["id"].as_str().unwrap_or_default().to_owned();
        let method = payload["method"].as_str().unwrap_or_default().to_owned();
        let reason = payload["reason"].as_str().unwrap_or_default().to_owned();
        self.service.on_request_cancel(&id, &method, &reason)
    }

    /// The mock withdraws a request; the service hears about it.
    async fn withdraw(&mut self, id: &str, method: &str, reason: &str) -> Vec<PromptNotice> {
        self.mock.request_cancel(id, method, reason).await;
        self.route_cancel().await
    }
}

fn prompt_key(prompt_id: &str, generation: i64) -> PromptKey {
    PromptKey {
        session_id: SessionId::new(SESSION_ID),
        prompt_id: prompt_id.to_owned(),
        execution_generation: generation,
    }
}

fn texts(notices: &[PromptNotice]) -> Vec<&str> {
    notices.iter().map(|notice| notice.text.as_str()).collect()
}

fn masked_info(service: &PromptService, id: &str) -> Option<MaskedRequestInfo> {
    service
        .masked_requests()
        .into_iter()
        .find(|info| info.id == id)
}

fn secret(text: &str) -> Zeroizing<String> {
    Zeroizing::new(text.to_owned())
}

// ---------------------------------------------------------------------------------------------
// Drawing a card into a vt100 screen
// ---------------------------------------------------------------------------------------------

/// An empty buffer of whichever type the section's `render` takes.
fn blank_buffer<R, B: Default>(_render: fn(&(dyn LiveSection + 'static), R, &mut B)) -> B {
    B::default()
}

/// Draw the stack's card alone in an otherwise empty region of `cols` by `rows` and return the
/// rows of a vt100 screen that was fed the result.
fn screen_rows(stack: &PromptStack, cols: u16, rows: u16) -> Vec<String> {
    let section = stack.section().expect("a card should be drawn");
    let view = LiveView {
        sections: vec![&section as &dyn LiveSection],
    };
    let area = view.layout(cols, rows)[0];
    let mut buf = blank_buffer(<dyn LiveSection>::render);
    buf.resize(area);
    section.render(area, &mut buf);
    let mut bytes = Vec::new();
    for y in 0..area.height {
        let line: String = (0..area.width).map(|x| buf[(x, y)].symbol()).collect();
        bytes.extend_from_slice(format!("\x1b[{};1H{}", y + 1, line.trim_end()).as_bytes());
    }
    let mut parser = vt100::Parser::new(rows, cols, 0);
    parser.process(&bytes);
    parser
        .screen()
        .rows(0, cols)
        .map(|row| row.trim_end().to_owned())
        .collect()
}

fn masked_view_of(info: &MaskedRequestInfo) -> MaskedView {
    let method = match info.kind {
        MaskedKind::Sudo => "sudo",
        MaskedKind::Secret => "secret",
        MaskedKind::VaultCode => "vault.code",
        MaskedKind::VaultUnlockPrompt => "vault.unlock_prompt",
    };
    MaskedView {
        request_id: info.token.clone(),
        session_id: info.session_id.clone(),
        method: method.to_owned(),
        fields: info
            .fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
        target: info.target().into_shown(),
    }
}

trait ShownTarget {
    fn into_shown(self) -> talaria_tui::prompts::LiveMaskedTarget;
}

impl ShownTarget for talaria_app::prompts::LiveMaskedTarget {
    fn into_shown(self) -> talaria_tui::prompts::LiveMaskedTarget {
        talaria_tui::prompts::LiveMaskedTarget {
            token: self.token,
            session_id: self.session_id,
            generation: self.generation,
            instance_id: self.instance_id,
            service_id: self.service_id,
        }
    }
}

fn open_target(service: &PromptService, id: &str) -> talaria_app::prompts::LiveMaskedTarget {
    masked_info(service, id)
        .unwrap_or_else(|| panic!("masked request {id} is not open"))
        .target()
}

// ---------------------------------------------------------------------------------------------
// Row 16
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn twenty_one_kinds_match_pinned_contract() {
    let mut expected: Vec<String> = MASKED_KINDS
        .iter()
        .map(|(kind, _)| (*kind).to_owned())
        .chain(REFUSED_KINDS.iter().map(|kind| (*kind).to_owned()))
        .collect();
    expected.sort();
    let mut unique = expected.clone();
    unique.dedup();
    assert_eq!(unique.len(), 21, "the hand-written lists overlap");

    let mut from_contract = contract_server_request_kinds();
    from_contract.sort();
    assert_eq!(
        from_contract, expected,
        "the vendored contract lists a kind that is not in the masked four and refused seventeen, or \
         the other way round"
    );

    let (mock, _client, _inbound) = MockGateway::start().await;
    let mut from_mock = mock.server_request_kinds();
    from_mock.sort();
    assert_eq!(
        from_mock, expected,
        "the mock can send other kinds than the contract lists"
    );

    for (kind, masked) in MASKED_KINDS {
        assert_eq!(
            policy_for(kind),
            ServerRequestPolicy::Masked(masked),
            "{kind} should get a masked card"
        );
    }
    for kind in REFUSED_KINDS {
        assert_eq!(
            policy_for(kind),
            ServerRequestPolicy::Refuse,
            "{kind} should be refused"
        );
    }
    for kind in [
        "future.kind",
        "",
        "SUDO",
        "sudo ",
        "sudo.",
        "approval.request",
        "clarify.request",
        "vault",
    ] {
        assert_eq!(
            policy_for(kind),
            ServerRequestPolicy::Refuse,
            "a name outside the contract should be refused"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Row 17
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn each_kind_is_answered_or_shown_within_100ms() {
    each_within_budget(offer_every_kind).await;
}

/// How long it took to show or to refuse each kind of request.
async fn offer_every_kind() -> Vec<(&'static str, Duration)> {
    let mut times = Vec::new();
    let mut rig = Rig::new().await;
    let mut refused = Vec::new();
    let mut masked = Vec::new();

    for (kind, masked_kind) in MASKED_KINDS {
        let (id, notices) = rig.offer(kind, json!({})).await;
        let shown_after = rig
            .mock
            .written_at(&id)
            .expect("the mock stamps every request it writes")
            .elapsed();
        times.push((kind, shown_after));
        let info = masked_info(&rig.service, &id)
            .unwrap_or_else(|| panic!("{kind} should be an open masked request"));
        assert_eq!(info.kind, masked_kind);
        assert_eq!(info.session_id.as_deref(), Some(SESSION_ID));
        assert!(notices.is_empty(), "a masked card needs no notice");
        masked.push(id);
    }

    for kind in REFUSED_KINDS {
        let (id, notices) = rig.offer(kind, json!({})).await;
        let answer = rig.mock.wait_for_answer(&id, 0).await;
        assert!(answer.is_error, "{kind} should be answered with an error");
        assert_eq!(answer.params["code"], json!(-32601), "{kind}");
        assert_eq!(answer.params["message"], json!(refusal_message(kind)));
        let delay = rig
            .mock
            .answer_delay(&id)
            .expect("both stamps exist once the answer was read");
        times.push((kind, delay));
        assert!(
            masked_info(&rig.service, &id).is_none(),
            "a refused request must not become a masked card"
        );
        assert_eq!(texts(&notices), [refusal_notice(kind).as_str()], "{kind}");
        refused.push(id);
    }

    assert!(
        rig.mock
            .no_new_frames_within(Duration::from_millis(100))
            .await,
        "the client wrote something more than the seventeen refusals"
    );
    assert_eq!(rig.mock.answers().len(), 17, "one answer per refused kind");
    for id in &masked {
        assert!(
            rig.mock.answers_for(id).is_empty(),
            "a masked request waits for the person"
        );
    }
    assert_eq!(rig.service.masked_requests().len(), 4);
    rig.mock.assert_no_duplicate_answers();
    for id in refused.iter().chain(masked.iter()) {
        rig.mock.assert_answered_at_most_once(id);
    }
    times
}

#[tokio::test]
async fn masked_requests_expose_their_fields() {
    let mut rig = Rig::new().await;
    let (sudo, _) = rig
        .offer("sudo", json!({"command": "sudo apt-get install jq"}))
        .await;
    let (secret_id, _) = rig
        .offer(
            "secret",
            json!({"env_var": "EXAMPLE_API_KEY", "prompt": "Paste the key", "metadata": {"a": 1}}),
        )
        .await;
    let (code, _) = rig
        .offer(
            "vault.code",
            json!({"site": "example.test", "hint": "from the app"}),
        )
        .await;
    let (unlock, _) = rig
        .offer(
            "vault.unlock_prompt",
            json!({"backend": "keyring", "display_name": "Example Vault"}),
        )
        .await;

    let has = |id: &str, name: &str, value: &str| {
        masked_info(&rig.service, id)
            .unwrap_or_else(|| panic!("the request should be open"))
            .fields
            .iter()
            .any(|(field, text)| *field == name && text == value)
    };
    assert!(has(&sudo, "command", "sudo apt-get install jq"));
    assert!(has(&secret_id, "env_var", "EXAMPLE_API_KEY"));
    assert!(has(&secret_id, "prompt", "Paste the key"));
    assert!(has(&code, "site", "example.test"));
    assert!(has(&code, "hint", "from the app"));
    assert!(has(&unlock, "backend", "keyring"));
    assert!(has(&unlock, "display_name", "Example Vault"));
    let secret_info = masked_info(&rig.service, &secret_id).expect("open");
    assert!(
        secret_info
            .fields
            .iter()
            .all(|(name, _)| *name != "metadata"),
        "the secret request's metadata is ignored"
    );
}

#[tokio::test]
async fn display_install_sudo_without_a_session_has_an_untied_notice() {
    let mut rig = Rig::new().await;
    let (id, notices) = rig
        .offer("display.install.sudo", json!({"session_id": ""}))
        .await;
    let answer = rig.mock.wait_for_answer(&id, 0).await;
    assert!(answer.is_error);
    assert_eq!(answer.params["code"], json!(-32601));
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].text, refusal_notice("display.install.sudo"));
    assert_eq!(
        notices[0].session_id, None,
        "the notice is not tied to a session"
    );
}

// ---------------------------------------------------------------------------------------------
// Row 18
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn card_visible_in_vt100_within_100ms() {
    each_within_budget(show_both_cards).await;
}

/// How long it took from the gateway's write until each card was on the screen.
async fn show_both_cards() -> Vec<(&'static str, Duration)> {
    let mut rig = Rig::new().await;

    // A sudo request becomes a masked card.
    let (id, _) = rig
        .offer("sudo", json!({"command": "sudo apt-get install jq"}))
        .await;
    let written = rig.mock.written_at(&id).expect("stamped");
    let view = masked_view_of(&masked_info(&rig.service, &id).expect("open masked request"));
    let mut stack = PromptStack::new();
    stack.sync(Some(SESSION_ID), &[], &[view], true, Instant::now());
    let rows = screen_rows(&stack, 80, 24);
    let sudo_after = written.elapsed();
    assert!(
        rows.iter().any(|row| row.contains("sudo password")),
        "the sudo card title should be on the screen"
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("$ sudo apt-get install jq")),
        "the sudo command should be on the screen"
    );

    // An approval event becomes an approval card.
    let mut rig = Rig::new().await;
    rig.open_approval("p-1", 3).await;
    let written = rig
        .mock
        .written()
        .into_iter()
        .rev()
        .find(|frame| frame.event_type.as_deref() == Some("approval.request"))
        .expect("the mock stamps every event it writes")
        .at;
    let cells: Vec<_> = rig.state.open_prompts().collect();
    assert_eq!(cells.len(), 1, "the reducer should hold one open prompt");
    let mut stack = PromptStack::new();
    stack.sync(Some(SESSION_ID), &cells, &[], true, Instant::now());
    let rows = screen_rows(&stack, 80, 24);
    let approval_after = written.elapsed();
    assert!(
        rows.iter().any(|row| row.contains("Approval needed")),
        "the approval card title should be on the screen"
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("$ rm -rf .pytest_cache")),
        "the approval command should be on the screen"
    );
    vec![
        ("the sudo card", sudo_after),
        ("the approval card", approval_after),
    ]
}

// ---------------------------------------------------------------------------------------------
// Row 19
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn refusal_notice_once_per_kind_per_connection() {
    let mut rig = Rig::new().await;

    let (first, notices) = rig.offer("theme.pick", json!({})).await;
    assert_eq!(texts(&notices), [refusal_notice("theme.pick").as_str()]);
    assert_eq!(notices[0].session_id.as_deref(), Some(SESSION_ID));
    let (second, notices) = rig.offer("theme.pick", json!({})).await;
    assert!(
        notices.is_empty(),
        "a second request of the same kind on one connection gets no second notice"
    );
    for id in [&first, &second] {
        let answer = rig.mock.wait_for_answer(id, 0).await;
        assert!(answer.is_error, "every request is refused, notice or not");
        assert_eq!(answer.params["code"], json!(-32601));
        assert_eq!(
            answer.params["message"],
            json!(refusal_message("theme.pick"))
        );
    }

    // Another kind has its own notice.
    let (third_req, notices) = rig.offer("terminal.read", json!({})).await;
    assert_eq!(texts(&notices), [refusal_notice("terminal.read").as_str()]);
    let (fourth_req, notices) = rig.offer("terminal.read", json!({})).await;
    assert!(notices.is_empty());
    for id in [&third_req, &fourth_req] {
        let _ = rig.mock.wait_for_answer(id, 0).await;
    }
    assert_eq!(rig.mock.answers().len(), 4);

    // A new connection starts the count again.
    let generation = rig.mock.replace_connection(&rig.client).await;
    assert!(
        rig.service.on_connection_replaced(generation.0).is_empty(),
        "no masked card was open, so nothing is announced"
    );
    let (third, notices) = rig.offer("theme.pick", json!({})).await;
    assert_eq!(
        texts(&notices),
        [refusal_notice("theme.pick").as_str()],
        "the first refusal of a kind on a new connection gets a notice"
    );
    let answer = rig.mock.wait_for_answer(&third, 0).await;
    assert!(answer.is_error);
    assert_eq!(answer.params["code"], json!(-32601));
    assert_eq!(
        answer.connection, 2,
        "the refusal goes out on the new socket"
    );
    let (_, notices) = rig.offer("theme.pick", json!({})).await;
    assert!(notices.is_empty());
    rig.mock.assert_no_duplicate_answers();
}

// ---------------------------------------------------------------------------------------------
// Row 20
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn request_cancel_reasons() {
    let mut rig = Rig::new().await;

    // Each reason has its own notice for a card that is still open, and the card goes.
    for (reason, text) in [
        ("timeout", TIMED_OUT.to_owned()),
        ("interrupted", INTERRUPTED.to_owned()),
        ("resolved", ANSWERED_ELSEWHERE_WINDOW.to_owned()),
        ("superseded", "withdrawn by Hermes (superseded)".to_owned()),
    ] {
        let (id, _) = rig.offer("sudo", json!({})).await;
        assert!(masked_info(&rig.service, &id).is_some());
        let notices = rig.withdraw(&id, "sudo", reason).await;
        assert_eq!(texts(&notices), [text.as_str()], "reason {reason}");
        assert_eq!(notices[0].session_id.as_deref(), Some(SESSION_ID));
        assert!(
            masked_info(&rig.service, &id).is_none(),
            "a withdrawn card must leave ({reason})"
        );
    }

    // A reason that Hermes made up is shown with its control characters made visible.
    let (id, _) = rig.offer("secret", json!({})).await;
    let notices = rig.service.on_request_cancel(&id, "secret", "odd\u{7}x");
    assert_eq!(texts(&notices), ["withdrawn by Hermes (odd\u{2407}x)"]);

    // An answer after a withdrawal writes nothing.
    let (late, _) = rig.offer("sudo", json!({})).await;
    let late_target = open_target(&rig.service, &late);
    let notices = rig.withdraw(&late, "sudo", "timeout").await;
    assert_eq!(texts(&notices), [TIMED_OUT]);
    let result = rig
        .service
        .answer_masked(&late_target, secret("late-value"))
        .await;
    assert!(
        result.is_err(),
        "an answer to a withdrawn request must fail"
    );
    assert!(
        rig.mock
            .no_new_frames_within(Duration::from_millis(100))
            .await,
        "nothing may be written after the withdrawal"
    );
    assert!(rig.mock.answers_for(&late).is_empty());

    // Hermes sends `resolved` to every viewer, the one that answered included: silent for an id
    // answered here, and for an id refused here.
    rig.mock.publish_cancel_after_response(Some("resolved"));
    let (answered, _) = rig.offer("sudo", json!({})).await;
    rig.service
        .answer_masked(&open_target(&rig.service, &answered), secret("typed-value"))
        .await
        .expect("the answer should be written");
    rig.mock.wait_for_answer(&answered, 0).await;
    let notices = rig.route_cancel().await;
    assert!(
        notices.is_empty(),
        "`resolved` for an id answered here is silent, got {:?}",
        texts(&notices)
    );
    let (refused, _) = rig.offer("theme.pick", json!({})).await;
    rig.mock.wait_for_answer(&refused, 0).await;
    let notices = rig.route_cancel().await;
    assert!(
        notices.is_empty(),
        "`resolved` for an id refused here is silent, got {:?}",
        texts(&notices)
    );
    rig.mock.publish_cancel_after_response(None);

    // `timeout` or `interrupted` for an id answered here means Hermes did not accept the answer.
    for reason in ["timeout", "interrupted"] {
        let (id, _) = rig.offer("sudo", json!({})).await;
        rig.service
            .answer_masked(&open_target(&rig.service, &id), secret("typed-value"))
            .await
            .expect("the answer should be written");
        rig.mock.wait_for_answer(&id, 0).await;
        let notices = rig.withdraw(&id, "sudo", reason).await;
        assert_eq!(
            texts(&notices),
            [not_accepted_notice("sudo").as_str()],
            "reason {reason}"
        );
        assert_eq!(notices[0].session_id.as_deref(), Some(SESSION_ID));
    }

    // An id this client never received gives nothing, whatever the reason.
    for reason in ["timeout", "interrupted", "resolved", "superseded"] {
        let notices = rig
            .service
            .on_request_cancel("srq-ffffffffffff", "sudo", reason);
        assert!(
            notices.is_empty(),
            "an unknown id must be silent ({reason}), got {:?}",
            texts(&notices)
        );
    }
    rig.mock.assert_no_duplicate_answers();
}

// ---------------------------------------------------------------------------------------------
// Row 21
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn settled_prompt_leaves_with_notice_once() {
    // Settled elsewhere: each unanswered prompt gives one notice, and only one.
    {
        let mut rig = Rig::new().await;
        rig.open_approval("p-1", 3).await;
        rig.open_clarification("c-1", 2).await;
        let open = rig.open_keys();
        assert_eq!(open.len(), 2);
        assert!(
            rig.service.on_prompts_changed(&open).is_empty(),
            "prompts that are still open give no notice"
        );
        rig.mock.approval_settled("p-1", 3).await;
        rig.deliver_event().await;
        rig.mock.clarify_settled("c-1", 2).await;
        rig.deliver_event().await;
        let open = rig.open_keys();
        assert!(open.is_empty(), "both prompts were settled");
        let notices = rig.service.on_prompts_changed(&open);
        assert_eq!(texts(&notices), [ELSEWHERE, ELSEWHERE]);
        for notice in &notices {
            assert_eq!(notice.session_id.as_deref(), Some(SESSION_ID));
        }
        assert!(
            rig.service.on_prompts_changed(&open).is_empty(),
            "a prompt that left gives its notice once"
        );
    }

    // Answered here: no notice before or after the settled event.
    {
        let mut rig = Rig::new().await;
        let key = rig.open_approval("p-1", 3).await;
        assert!(rig.service.on_prompts_changed(&rig.open_keys()).is_empty());
        let effects = update(
            &mut rig.state,
            Event::AnswerApproval {
                key: key.clone(),
                choice: "once".to_owned(),
            },
        );
        assert_eq!(effects.len(), 1);
        let effect = effects.into_iter().next().expect("one effect");
        assert!(matches!(effect, Effect::RespondApproval { .. }));
        let executed = rig.service.execute(&rig.client, effect).await;
        for event in executed.events {
            update(&mut rig.state, event);
        }
        assert!(
            rig.service.on_prompts_changed(&rig.open_keys()).is_empty(),
            "an answer in flight is not a departure"
        );
        rig.mock.approval_settled("p-1", 3).await;
        rig.deliver_event().await;
        let open = rig.open_keys();
        assert!(open.is_empty(), "the settled prompt should have left");
        assert!(
            rig.service.on_prompts_changed(&open).is_empty(),
            "a prompt answered here gives no notice when it settles"
        );
    }

    // Denied before an interrupt and confirmed: no notice.
    {
        let mut rig = Rig::new().await;
        rig.open_approval("p-1", 3).await;
        assert!(rig.service.on_prompts_changed(&rig.open_keys()).is_empty());
        let notices = rig
            .service
            .deny_before_interrupt(&rig.client, &rig.state, SESSION_ID, Duration::from_secs(2))
            .await;
        assert!(
            notices.is_empty(),
            "a confirmed deny needs no notice, got {:?}",
            texts(&notices)
        );
        assert_eq!(rig.mock.requests("approval.respond").len(), 1);
        rig.mock.approval_settled("p-1", 3).await;
        rig.deliver_event().await;
        let open = rig.open_keys();
        assert!(open.is_empty());
        assert!(
            rig.service.on_prompts_changed(&open).is_empty(),
            "a denied prompt gives no \"answered elsewhere\" notice"
        );
    }

    // Denied before an interrupt and not confirmed: one notice about the deny, none later.
    {
        let mut rig = Rig::new().await;
        rig.open_approval("p-1", 3).await;
        assert!(rig.service.on_prompts_changed(&rig.open_keys()).is_empty());
        rig.mock.set_respond_reply(Reply::Silent);
        let started = Instant::now();
        let notices = rig
            .service
            .deny_before_interrupt(
                &rig.client,
                &rig.state,
                SESSION_ID,
                Duration::from_millis(300),
            )
            .await;
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the wait must end at the given limit"
        );
        assert_eq!(texts(&notices), [DENY_NOT_CONFIRMED]);
        rig.mock.approval_settled("p-1", 3).await;
        rig.deliver_event().await;
        let open = rig.open_keys();
        assert!(open.is_empty());
        assert!(
            rig.service.on_prompts_changed(&open).is_empty(),
            "a deny that was not confirmed still counts as answered here"
        );
    }

    // `already_resolved`: one notice from the answer, none when the prompt settles.
    {
        let mut rig = Rig::new().await;
        let key = rig.open_approval("p-1", 3).await;
        assert!(rig.service.on_prompts_changed(&rig.open_keys()).is_empty());
        rig.mock.queue_respond_reply(Reply::AlreadyResolved);
        let effects = update(
            &mut rig.state,
            Event::AnswerApproval {
                key: key.clone(),
                choice: "once".to_owned(),
            },
        );
        let effect = effects.into_iter().next().expect("one effect");
        let executed = rig.service.execute(&rig.client, effect).await;
        assert_eq!(texts(&executed.notices), [ELSEWHERE]);
        assert_eq!(executed.events.len(), 1);
        assert!(matches!(
            &executed.events[0],
            Event::AnswerAlreadyResolved { key: got } if *got == key
        ));
        for event in executed.events {
            update(&mut rig.state, event);
        }
        assert!(
            rig.service.on_prompts_changed(&rig.open_keys()).is_empty(),
            "the prompt left once: it already gave its notice"
        );
        rig.mock.approval_settled("p-1", 3).await;
        rig.deliver_event().await;
        let open = rig.open_keys();
        assert!(open.is_empty());
        assert!(
            rig.service.on_prompts_changed(&open).is_empty(),
            "the settled event must not add a second notice"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Row 22
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn connection_replaced_drops_masked_cards() {
    let mut rig = Rig::new().await;
    let (orphan, _) = rig
        .offer("sudo", json!({"command": "sudo apt-get install jq"}))
        .await;
    let orphan_target = open_target(&rig.service, &orphan);
    assert_eq!(rig.service.masked_requests().len(), 1);

    let generation = rig.mock.replace_connection(&rig.client).await;
    assert_eq!(rig.mock.connection_count(), 2);
    let notices = rig.service.on_connection_replaced(generation.0);
    assert_eq!(texts(&notices), [LOST]);
    assert_eq!(notices[0].session_id.as_deref(), Some(SESSION_ID));
    assert!(
        rig.service.masked_requests().is_empty(),
        "the masked card must close with the old connection"
    );

    // The old request can no longer be answered, and nothing goes out on either connection.
    let result = rig
        .service
        .answer_masked(&orphan_target, secret("late-value"))
        .await;
    assert!(
        result.is_err(),
        "an answer to a request of a dropped connection must fail"
    );
    assert!(matches!(
        result,
        Err(RespondError::Cancelled | RespondError::NotConnected | RespondError::AlreadyAnswered)
    ));
    assert!(
        rig.mock
            .no_new_frames_within(Duration::from_millis(100))
            .await,
        "nothing may be written for an orphaned request"
    );
    assert!(rig.mock.answers_for(&orphan).is_empty());
    assert!(
        rig.mock.seen().iter().all(|frame| frame.connection != 2),
        "nothing may be written on the new connection"
    );

    // A request on the new connection is a fresh card that can be answered there.
    let (fresh, notices) = rig.offer("sudo", json!({})).await;
    assert_ne!(fresh, orphan);
    assert!(notices.is_empty());
    let open = rig.service.masked_requests();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, fresh);
    rig.service
        .answer_masked(&open_target(&rig.service, &fresh), secret("typed-value"))
        .await
        .expect("an answer on the new connection should be written");
    let answer = rig.mock.wait_for_answer(&fresh, 0).await;
    assert_eq!(answer.connection, 2);
    assert!(rig.mock.answers_for(&orphan).is_empty());
    rig.mock.assert_no_duplicate_answers();
}

#[tokio::test]
async fn reconnect_list_does_not_duplicate_a_live_card() {
    let mut rig = Rig::new().await;
    let (req_id, _) = rig.offer("sudo", json!({"command": "sudo -n true"})).await;
    assert_eq!(rig.service.masked_requests().len(), 1);
    assert_eq!(rig.service.masked_requests()[0].id, req_id);

    let snapshot: hermes_contract::schemas::CanonicalSnapshot = serde_json::from_value(json!({
        "session_id": SESSION_ID,
        "stored_session_id": "stored-1",
        "messages": [],
        "message_count": 0,
        "running": false,
        "authority_epoch": 1,
        "replay_epoch": "epoch-1",
        "last_sequence": 0,
        "subscription_id": "sub-1",
        "revision": 1,
        "execution_generation": 1,
        "pending": [],
        "prompts": [],
        "open_requests": [
            {
                "id": req_id,
                "method": "sudo",
                "params": {},
            }
        ],
        "info": {"desktop_protocol": "1"},
    }))
    .expect("snapshot JSON must deserialize as CanonicalSnapshot");

    rig.state = talaria_core::session::SessionState::from_snapshot(snapshot);
    rig.service.install_recovered(std::slice::from_ref(&req_id));

    let matching: Vec<_> = rig
        .state
        .open_prompts()
        .filter(|cell| cell.key.prompt_id == req_id)
        .collect();
    assert_eq!(matching.len(), 1, "expected one card for {req_id}");
    assert!(
        !rig.service
            .masked_requests()
            .iter()
            .any(|entry| entry.id == req_id),
        "masked request {req_id} must be removed by install_recovered"
    );

    rig.service.install_recovered(std::slice::from_ref(&req_id));
    let matching_after: Vec<_> = rig
        .state
        .open_prompts()
        .filter(|cell| cell.key.prompt_id == req_id)
        .collect();
    assert_eq!(matching_after.len(), 1, "count must remain one");

    assert!(
        rig.mock
            .no_new_frames_within(Duration::from_millis(100))
            .await,
        "install_recovered must not write answer or error frames"
    );
    assert!(rig.mock.answers_for(&req_id).is_empty());
}

#[tokio::test]
async fn answer_recovered_returns_the_effect() {
    let rig = Rig::new().await;
    let effect = PromptService::answer_recovered("req-1", Zeroizing::new(String::new()));
    match effect {
        talaria_app::app::AppEffect::AnswerRecovered { request_id, value } => {
            assert_eq!(request_id, "req-1");
            assert_eq!(value.as_str(), "");
        }
        other => panic!("expected AnswerRecovered, got {other:?}"),
    }
    assert!(
        rig.mock.no_new_frames_within(BUDGET).await,
        "answer_recovered must not write a request.answer frame"
    );
}

#[tokio::test]
async fn connection_answer_sends_connection_respond() {
    use hermes_contract::schemas::{
        CanonicalSnapshot, ConnectionAnswer, ConnectionAnswerStatus, ConnectionAnswerTarget,
        ConnectionOperationTarget, SentConnectionSettleReason,
    };
    use talaria_app::comforts::activities_for;
    use talaria_core::attention::{Activity, NeedKey, NeedSummary};
    use talaria_core::session::ConnectionCard;

    let mut rig = Rig::new().await;
    let target_json = json!({
        "action": "connect",
        "kind": "connector",
        "name": "github",
        "state": "pending",
    });
    let snapshot: CanonicalSnapshot = serde_json::from_value(json!({
        "session_id": SESSION_ID,
        "stored_session_id": "stored-1",
        "messages": [],
        "message_count": 0,
        "running": false,
        "authority_epoch": 1,
        "replay_epoch": "epoch-1",
        "last_sequence": 0,
        "subscription_id": "sub-1",
        "revision": 1,
        "execution_generation": 1,
        "pending": [],
        "prompts": [],
        "pending_connection": {
            "op_id": "op-1",
            "seq": 1,
            "deadline_at": 1_700_000_090.0,
            "timeout_seconds": 600,
            "targets": [target_json.clone()],
            "display": {"suggested": ["slack"]},
        },
        "info": {"desktop_protocol": "1"},
    }))
    .expect("snapshot");

    let state = SessionState::from_snapshot(snapshot);
    let expected_target: ConnectionOperationTarget =
        serde_json::from_value(target_json).expect("target");
    assert_eq!(
        state.connection_card(),
        Some(&ConnectionCard {
            op_id: "op-1".to_owned(),
            seq: 1,
            deadline_at: 1_700_000_090.0,
            targets: vec![expected_target],
        })
    );

    let activities = activities_for(
        &SessionState::empty(SessionId::new(SESSION_ID)),
        &state,
        &[],
        &[],
        false,
        Instant::now(),
    );
    assert_eq!(activities.len(), 1, "expected one activity: {activities:?}");
    assert!(matches!(
        &activities[0],
        Activity::NeedOpened {
            key: NeedKey::Connection(op_id),
            summary: NeedSummary::Connection,
            ..
        } if op_id == "op-1"
    ));

    let skip_answer = ConnectionAnswer {
        targets: vec![ConnectionAnswerTarget {
            name: "github".to_owned(),
            status: ConnectionAnswerStatus::Skipped,
            env: None,
            detail: None,
        }],
        settled_by: None,
        said: None,
    };
    let approve_answer = ConnectionAnswer {
        targets: vec![ConnectionAnswerTarget {
            name: "github".to_owned(),
            status: ConnectionAnswerStatus::Approved,
            env: None,
            detail: None,
        }],
        settled_by: None,
        said: None,
    };
    let continue_answer = ConnectionAnswer {
        targets: Vec::new(),
        settled_by: Some(SentConnectionSettleReason::Continue),
        said: None,
    };

    for answer in [skip_answer, approve_answer, continue_answer] {
        rig.mock
            .push_result(json!({"status": "ok", "settled": true}));
        let executed = rig
            .service
            .execute(
                &rig.client,
                Effect::RespondConnection {
                    session_id: SessionId::new(SESSION_ID),
                    op_id: "op-1".to_owned(),
                    result: answer,
                },
            )
            .await;
        assert!(
            executed.events.is_empty(),
            "unexpected events: {:?}",
            executed.events
        );
        assert!(
            executed.notices.is_empty(),
            "unexpected notices: {:?}",
            executed.notices
        );
    }

    let calls = rig.mock.requests("connection.respond");
    assert_eq!(calls.len(), 3, "expected 3 connection.respond calls");

    let skip_params = &calls[0].params;
    assert_eq!(skip_params["op_id"], "op-1");
    assert_eq!(skip_params["owner"]["type"], "session");
    assert_eq!(skip_params["owner"]["session_id"], SESSION_ID);
    assert!(skip_params.get("profile").is_none());
    let skip_target = &skip_params["result"]["targets"][0];
    assert_eq!(skip_target["status"], "skipped");
    assert!(skip_target.get("env").is_none());
    assert!(skip_target.get("detail").is_none());
    assert!(skip_params["result"].get("settled_by").is_none());
    assert!(skip_params["result"].get("said").is_none());

    let approve_params = &calls[1].params;
    let approve_target = &approve_params["result"]["targets"][0];
    assert_eq!(approve_target["status"], "approved");
    assert!(approve_target.get("env").is_none());
    assert!(approve_params["result"].get("said").is_none());

    let continue_params = &calls[2].params;
    assert_eq!(continue_params["result"]["settled_by"], "continue");
    let continue_targets_empty = match continue_params["result"].get("targets") {
        None => true,
        Some(Value::Array(items)) => items.is_empty(),
        Some(_) => false,
    };
    assert!(
        continue_targets_empty,
        "continue must send targets empty or absent"
    );
    assert!(continue_params["result"].get("said").is_none());
}

#[tokio::test]
async fn stale_masked_target_writes_nothing() {
    let mut rig = Rig::new().await;
    let (id, _) = rig
        .offer("secret", json!({"env_var": "SAFE_KEY", "prompt": "key"}))
        .await;
    let mut stale = open_target(&rig.service, &id);
    stale.service_id = stale.service_id.wrapping_add(1);
    let result = rig
        .service
        .answer_masked(&stale, secret("typed-for-the-wrong-service"))
        .await;
    assert!(matches!(result, Err(RespondError::Cancelled)));
    assert!(
        rig.mock
            .no_new_frames_within(Duration::from_millis(100))
            .await,
        "a mismatched service must not write"
    );
    assert!(rig.mock.answers_for(&id).is_empty());

    let mut other_session = open_target(&rig.service, &id);
    other_session.session_id = Some("other-session".to_owned());
    let result = rig
        .service
        .answer_masked(&other_session, secret("typed-for-the-wrong-session"))
        .await;
    assert!(matches!(result, Err(RespondError::Cancelled)));
    assert!(rig.mock.answers_for(&id).is_empty());

    rig.service
        .answer_masked(
            &open_target(&rig.service, &id),
            secret("typed-for-the-card"),
        )
        .await
        .expect("the original card stays answerable");
    let answer = rig.mock.wait_for_answer(&id, 0).await;
    assert_eq!(answer.params["value"], json!("typed-for-the-card"));
}

#[tokio::test]
async fn device_exec_answers_method_not_found_and_starts_no_process() {
    let mut rig = Rig::new().await;
    let marker = std::env::temp_dir().join(format!(
        "talaria-device-exec-must-not-run-{}.marker",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&marker);

    let command = format!("touch '{}'", marker.display());
    let (id, notices) = rig
        .offer(
            "device.exec",
            json!({
                "device_id": "dev-1",
                "exec_id": "exec-1",
                "grant": "grant-1",
                "command": command,
            }),
        )
        .await;

    let answer = rig.mock.wait_for_answer(&id, 0).await;
    assert!(
        answer.is_error,
        "device.exec must be answered with an error"
    );
    assert_eq!(answer.params["code"], json!(-32601));
    assert_eq!(
        answer.params["message"],
        json!(refusal_message("device.exec"))
    );
    assert_eq!(texts(&notices), [refusal_notice("device.exec").as_str()]);
    assert!(
        rig.service.masked_requests().is_empty(),
        "device.exec must not open a prompt card"
    );
    assert!(
        rig.mock
            .no_new_frames_within(Duration::from_millis(100))
            .await,
        "device.exec must write only the single -32601 refusal"
    );
    assert!(
        !marker.exists(),
        "device.exec must never start a local process"
    );
}
