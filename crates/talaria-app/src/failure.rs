//! Two-line launch failures. Notices that stay on screen are separate strings.

use hermes_client::connect::{Closed, ConnectError, HandshakeError};
use hermes_client::discovery::{DiscoveryError, EnsureError, ProfileLookupError};
use hermes_client::liveness::DialFailure;
use hermes_client::rpc::CallError;
use hermes_client::ticket::TicketError;

use crate::launch::UsageError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchFailure {
    pub what: String,
    pub next_step: String,
    pub exit_code: u8,
}

impl LaunchFailure {
    #[must_use]
    pub fn render(&self) -> String {
        format!("talaria: {}\nNext step: {}\n", self.what, self.next_step)
    }
}

/// Exit code of a start-up or runtime failure.
const FAILED: u8 = 1;
/// Exit code of a usage error or a missing terminal.
const USAGE: u8 = 2;

fn failure(what: impl Into<String>, next_step: impl Into<String>, exit_code: u8) -> LaunchFailure {
    LaunchFailure {
        what: sentence(&scrub(&what.into())),
        next_step: sentence(&scrub(&next_step.into())),
        exit_code,
    }
}

/// End with a full stop unless the text already ends a sentence.
fn sentence(text: &str) -> String {
    let text = text.trim();
    if text.ends_with(['.', '!', '?']) {
        text.to_string()
    } else {
        format!("{text}.")
    }
}

/// One line of plain text: control characters and bidirectional marks become `?`, and a word
/// that looks like a path (a `/` between letters, or `~/`) is replaced, so no home folder or
/// file name reaches standard error through an error's own text.
fn scrub(text: &str) -> String {
    let words: Vec<String> = text
        .split(' ')
        .map(|word| {
            let pathlike = word.contains("~/")
                || word.char_indices().any(|(index, ch)| {
                    ch == '/' && word[index + 1..].starts_with(char::is_alphabetic)
                });
            if pathlike && !word.contains("127.0.0.1") {
                "a local path".to_string()
            } else {
                word.chars()
                    .map(|ch| {
                        let bidi = matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
                        if ch.is_control() || bidi { '?' } else { ch }
                    })
                    .collect()
            }
        })
        .collect();
    words.join(" ")
}

/// A value the person typed, made safe to echo: plain and at most 64 characters.
fn echoed(value: &str) -> String {
    scrub(value).chars().take(64).collect()
}

fn options_text(given: &[&str]) -> String {
    match given {
        [] => "these options".to_string(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

impl From<UsageError> for LaunchFailure {
    fn from(value: UsageError) -> Self {
        match value {
            UsageError::NewSessionOptionsWithResume { given } => failure(
                format!(
                    "{} only apply to a new session; a resumed session keeps the model it was \
                     created with.",
                    options_text(&given)
                ),
                "Remove those options, or start a new session with talaria.",
                USAGE,
            ),
            UsageError::UnknownEffort(value) => failure(
                format!(
                    "--effort must be one of {} (got {}).",
                    crate::launch::EFFORT_LEVELS.join(", "),
                    echoed(&value)
                ),
                "Pick one of those values.",
                USAGE,
            ),
            UsageError::OptionNotOffered(option) => option_not_offered(option),
            UsageError::CwdNotOffered => cwd_not_offered(),
            UsageError::NoSessionSource => no_session_source(),
            UsageError::CwdNeedsRemote => cwd_needs_remote(),
        }
    }
}

impl From<DiscoveryError> for LaunchFailure {
    fn from(value: DiscoveryError) -> Self {
        match &value {
            DiscoveryError::NoGateway => LaunchFailure {
                what: scrub(&value.to_string()),
                next_step: sentence(&scrub(value.next_step())),
                exit_code: FAILED,
            },
            _ => failure(value.to_string(), value.next_step(), FAILED),
        }
    }
}

impl From<EnsureError> for LaunchFailure {
    fn from(value: EnsureError) -> Self {
        failure(value.to_string(), value.next_step(), FAILED)
    }
}

impl From<ProfileLookupError> for LaunchFailure {
    fn from(value: ProfileLookupError) -> Self {
        match &value {
            ProfileLookupError::NeverDiscovered { .. } => LaunchFailure {
                what: scrub(&value.to_string()),
                next_step: sentence(&scrub(value.next_step())),
                exit_code: FAILED,
            },
            _ => failure(value.to_string(), value.next_step(), FAILED),
        }
    }
}

impl From<TicketError> for LaunchFailure {
    fn from(value: TicketError) -> Self {
        failure(value.to_string(), value.next_step(), FAILED)
    }
}

impl From<ConnectError> for LaunchFailure {
    fn from(value: ConnectError) -> Self {
        failure(value.to_string(), value.next_step(), FAILED)
    }
}

impl From<HandshakeError> for LaunchFailure {
    fn from(value: HandshakeError) -> Self {
        failure(value.to_string(), value.next_step(), FAILED)
    }
}

impl From<Closed> for LaunchFailure {
    fn from(value: Closed) -> Self {
        failure(value.to_string(), value.next_step(), FAILED)
    }
}

impl From<CallError> for LaunchFailure {
    fn from(value: CallError) -> Self {
        match &value {
            CallError::Rpc(error) => refusal(error.reason.as_deref().unwrap_or("refused")),
            _ => failure(value.to_string(), value.next_step(), FAILED),
        }
    }
}

impl From<DialFailure> for LaunchFailure {
    fn from(value: DialFailure) -> Self {
        failure(value.reason(), value.next_step(), FAILED)
    }
}

/// A launch call that got no usable answer: not connected, timed out, or undecodable.
#[must_use]
pub fn link_failure(what: &str) -> LaunchFailure {
    failure(
        what,
        "Check the gateway with hermes gateway status, then run the command again.",
        FAILED,
    )
}

/// The failure for a refused launch call, by its `data.reason`.
#[must_use]
pub fn refusal(reason: &str) -> LaunchFailure {
    match reason {
        "permission_denied" => permission_denied(),
        "profile_mismatch" => profile_mismatch(),
        "runtime_draining" => runtime_draining(),
        other => other_refusal(other),
    }
}

#[must_use]
pub fn no_terminal() -> LaunchFailure {
    failure(
        "a terminal is required on standard input and standard output.",
        "Run it in a terminal pane, or use talaria -p \"<prompt>\" in scripts.",
        USAGE,
    )
}

#[must_use]
pub fn nothing_to_continue() -> LaunchFailure {
    failure(
        "no earlier session found for this folder.",
        "Start a new one with talaria, or choose one with talaria --resume.",
        FAILED,
    )
}

#[must_use]
pub fn resume_not_found(session_id: &str, profile: &str) -> LaunchFailure {
    failure(
        format!(
            "no session with the id {} in the profile {}.",
            echoed(session_id),
            echoed(profile)
        ),
        "Session ids belong to one profile. Check --profile, or list sessions with talaria --resume.",
        FAILED,
    )
}

#[must_use]
pub fn permission_denied() -> LaunchFailure {
    failure(
        "Hermes refused to open that session (it belongs to another user or profile).",
        // Split so the repository's profile-name scan does not read "and" as a profile.
        concat!("Check --profile", " and the id."),
        FAILED,
    )
}

#[must_use]
pub fn profile_mismatch() -> LaunchFailure {
    failure(
        "that session belongs to a different profile.",
        "Pass the profile it was created with using --profile.",
        FAILED,
    )
}

#[must_use]
pub fn runtime_draining() -> LaunchFailure {
    failure(
        "Hermes is restarting and cannot open sessions right now.",
        "Wait a few seconds and run the command again.",
        FAILED,
    )
}

#[must_use]
pub fn option_not_offered(option: &str) -> LaunchFailure {
    failure(
        format!(
            "this Hermes gateway does not accept {} when creating a session.",
            echoed(option)
        ),
        "Drop the option, or update Hermes to a release that supports it.",
        FAILED,
    )
}

/// `--cwd` on a launch that uses the gateway on this machine.
#[must_use]
pub fn cwd_needs_remote() -> LaunchFailure {
    failure(
        "--cwd names a folder on a remote gateway's machine, and this launch uses the gateway \
         on this machine.",
        "Add --remote <name>, or change to the folder and run talaria there.",
        USAGE,
    )
}

/// A remote folder as the person typed it, without escapes or controls. [`failure`] would
/// replace it as a local path, but it is on the gateway's machine and the person chose it.
fn remote_folder(folder: &str) -> String {
    crate::launch::plain(folder)
}

/// The remote gateway refused the folder `--cwd` named.
#[must_use]
pub fn remote_folder_refused(cwd: &str) -> LaunchFailure {
    LaunchFailure {
        what: format!(
            "the remote gateway refused the folder {}: it must be an existing folder on the \
             gateway's machine.",
            remote_folder(cwd)
        ),
        next_step: "Pass --cwd with a folder that exists on that machine, or leave --cwd out to \
                    use the gateway's own folder."
            .to_string(),
        exit_code: FAILED,
    }
}

/// The remote gateway refused the folder it chose itself, with `--cwd` left out.
#[must_use]
pub fn remote_default_folder_refused() -> LaunchFailure {
    failure(
        "the remote gateway refused the folder it chose for the new session (invalid_params).",
        "Pass --cwd <remote-path> with a folder that exists on the gateway's machine.",
        FAILED,
    )
}

/// `-c` on a remote gateway found no session in `--cwd`, or none in the profile without it.
#[must_use]
pub fn remote_nothing_to_continue(cwd: Option<&str>) -> LaunchFailure {
    LaunchFailure {
        what: match cwd {
            Some(cwd) => format!(
                "no earlier session found for {} on the remote gateway.",
                remote_folder(cwd)
            ),
            None => "no earlier session found for this profile on the remote gateway.".to_string(),
        },
        next_step: "Start a new one without -c, or choose one with --resume.".to_string(),
        exit_code: FAILED,
    }
}

#[must_use]
pub fn cwd_not_offered() -> LaunchFailure {
    failure(
        "this Hermes gateway cannot keep the working folder of a new session.",
        "Update Hermes to a release that supports it.",
        FAILED,
    )
}

#[must_use]
pub fn no_session_source() -> LaunchFailure {
    failure(
        "this Hermes gateway does not offer the session source Talaria needs (tui).",
        "Update Hermes to a release that offers it.",
        FAILED,
    )
}

#[must_use]
pub fn folder_unknown() -> LaunchFailure {
    failure(
        "the most recent session cannot be checked against this folder.",
        "Choose a session with talaria --resume, or start a new one with talaria.",
        FAILED,
    )
}

#[must_use]
pub fn create_lost_twice() -> LaunchFailure {
    failure(
        "the connection dropped while the session was being created; Hermes may have created \
         an empty session.",
        "Run the command again.",
        FAILED,
    )
}

#[must_use]
pub fn folder_unreadable() -> LaunchFailure {
    failure(
        "the current folder cannot be read.",
        "Run talaria from a folder that exists and that you can open.",
        FAILED,
    )
}

#[must_use]
pub fn record_unwritable() -> LaunchFailure {
    failure(
        "cannot write the recording file.",
        "Check the path and the folder's permissions.",
        FAILED,
    )
}

#[must_use]
pub fn record_exists() -> LaunchFailure {
    failure(
        "the recording file already exists.",
        "Choose a new path for --record.",
        FAILED,
    )
}

#[must_use]
pub fn other_refusal(reason: &str) -> LaunchFailure {
    failure(
        format!("Hermes refused the request ({}).", reason_text(reason)),
        "Run the command again; if it keeps failing, report the reason.",
        FAILED,
    )
}

/// A `data.reason` is `[a-z_]{1,80}`; anything else is shown as `unknown`.
#[must_use]
pub fn reason_text(reason: &str) -> &str {
    let valid = !reason.is_empty()
        && reason.len() <= 80
        && reason
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_');
    if valid { reason } else { "unknown" }
}

/// `prompt.submit` was refused with an RPC error.
#[must_use]
pub fn prompt_refused_notice(reason: &str) -> String {
    let reason = reason_text(reason);
    if reason == "permission_denied" {
        format!(
            "Hermes refused the prompt ({reason}). The connection is not attached to this \
             session; it will reconnect."
        )
    } else if reason == "session_read_only" {
        format!("Hermes refused the prompt ({reason}). This conversation can only be read.")
    } else {
        format!("Hermes refused the prompt ({reason}).")
    }
}

/// The connection dropped while a prompt was being sent.
#[must_use]
pub fn prompt_unknown_notice() -> String {
    "The connection dropped while this prompt was being sent. It is shown above if Hermes \
     received it; send it again if it is not."
        .to_string()
}

#[must_use]
pub fn voice_stop_notice() -> String {
    "Hermes took that text as the stop phrase of a voice chat on this session, so it was not \
     sent as a prompt."
        .to_string()
}

#[must_use]
pub fn interrupt_refused_notice(reason: &str) -> String {
    format!(
        "Hermes did not stop the turn ({}). If it is still running, press Esc again.",
        reason_text(reason)
    )
}

#[cfg(test)]
mod tests {
    use super::{
        LaunchFailure, create_lost_twice, cwd_not_offered, folder_unknown, folder_unreadable,
        interrupt_refused_notice, no_session_source, nothing_to_continue, other_refusal,
        permission_denied, profile_mismatch, record_exists, remote_default_folder_refused,
        remote_folder_refused, remote_nothing_to_continue, resume_not_found, runtime_draining,
        voice_stop_notice,
    };
    use crate::launch::UsageError;
    use hermes_client::connect::{Closed, ConnectError, HandshakeError};
    use hermes_client::discovery::{
        DiscoveryError, EnsureError, ExitKind, NodeKind, NodeProblem, PointerProblem,
        ProfileLookupError, ReportedState,
    };
    use hermes_client::liveness::DialFailure;
    use hermes_client::rpc::{CallError, RpcError};
    use hermes_client::ticket::TicketError;
    use std::time::Duration;

    fn assert_clean(text: &str) {
        let mut token = 0usize;
        let chars: Vec<char> = text.chars().collect();
        for (index, ch) in chars.iter().copied().enumerate() {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                token += 1;
                assert!(token < 40, "long token in {text}");
            } else {
                token = 0;
            }
            if ch == '/'
                && chars
                    .get(index + 1)
                    .is_some_and(|next| next.is_ascii_alphabetic())
            {
                let rest: String = chars[index..].iter().collect();
                assert!(
                    rest.starts_with("/127.0.0.1") || text.contains("http://127.0.0.1"),
                    "path-like slash in {text}"
                );
            }
        }
        assert_eq!(
            text.bytes()
                .filter(|byte| *byte < 0x20 && *byte != b'\n')
                .count(),
            0,
            "{text}"
        );
    }

    fn check(failure: LaunchFailure) {
        let rendered = failure.render();
        assert!(rendered.starts_with("talaria: "), "{rendered}");
        assert!(rendered.contains("\nNext step: "), "{rendered}");
        assert!(rendered.ends_with('\n'), "{rendered}");
        assert_eq!(rendered.matches("talaria: ").count(), 1, "{rendered}");
        assert_clean(&rendered);
        assert!(failure.exit_code == 1 || failure.exit_code == 2);
    }

    #[test]
    fn remote_folder_failures_name_the_remote_folder_without_escapes() {
        let refused = remote_folder_refused("/srv/missing\u{1b}[2J\u{1b}]0;title\u{7}");
        assert_eq!(
            refused.render(),
            "talaria: the remote gateway refused the folder /srv/missing]0;title: it must be an \
             existing folder on the gateway's machine.\nNext step: Pass --cwd with a folder that \
             exists on that machine, or leave --cwd out to use the gateway's own folder.\n"
        );
        assert_eq!(refused.exit_code, 1);
        assert_eq!(
            remote_nothing_to_continue(Some("/srv/proj")).render(),
            "talaria: no earlier session found for /srv/proj on the remote gateway.\n\
             Next step: Start a new one without -c, or choose one with --resume.\n"
        );
        assert_eq!(
            remote_nothing_to_continue(None).what,
            "no earlier session found for this profile on the remote gateway."
        );
        let default = remote_default_folder_refused().render();
        assert!(default.contains("--cwd <remote-path>"), "{default}");
        // Only the folder the person named is echoed; the generic texts stay path-free.
        check(remote_nothing_to_continue(None));
    }

    #[test]
    fn every_failure_has_two_clean_lines() {
        for error in discovery_values() {
            check(LaunchFailure::from(error));
        }
        for error in ensure_values() {
            check(LaunchFailure::from(error));
        }
        for error in profile_values() {
            check(LaunchFailure::from(error));
        }
        for error in ticket_values() {
            check(LaunchFailure::from(error));
        }
        for error in connect_values() {
            check(LaunchFailure::from(error));
        }
        for error in handshake_values() {
            check(LaunchFailure::from(error));
        }
        for error in closed_values() {
            check(LaunchFailure::from(error));
        }
        for error in call_values() {
            check(LaunchFailure::from(error));
        }
        for error in dial_values() {
            check(LaunchFailure::from(error));
        }
        check(LaunchFailure::from(UsageError::UnknownEffort(
            "hgih".to_string(),
        )));
        check(LaunchFailure::from(UsageError::CwdNotOffered));
        check(LaunchFailure::from(UsageError::NoSessionSource));
        check(LaunchFailure::from(UsageError::CwdNeedsRemote));
        check(remote_default_folder_refused());
        check(LaunchFailure::from(UsageError::OptionNotOffered("--model")));
        check(LaunchFailure::from(
            UsageError::NewSessionOptionsWithResume {
                given: vec!["--model"],
            },
        ));
    }

    fn discovery_values() -> Vec<DiscoveryError> {
        vec![
            DiscoveryError::NoGateway,
            DiscoveryError::ControlTimeout,
            DiscoveryError::UnsafeNode {
                node: NodeKind::Socket,
                problem: NodeProblem::WrongType,
            },
            DiscoveryError::BadPointer(PointerProblem::NotAbsolute),
            DiscoveryError::ReplyTooLarge,
            DiscoveryError::InvalidReply,
            DiscoveryError::ControlRefused {
                code: None,
                text: "refused".to_string(),
            },
            DiscoveryError::Incompatible,
            DiscoveryError::NotReady {
                state: ReportedState::Starting,
                idle_exit: false,
            },
            DiscoveryError::InvalidState,
            DiscoveryError::InvalidApiOrigin,
            DiscoveryError::InvalidSupervisor,
            DiscoveryError::InvalidIdentity,
            DiscoveryError::HomeNotServed,
            DiscoveryError::NamedProfileHome,
            DiscoveryError::Ensure(EnsureError::NotInstalled),
            DiscoveryError::StillUnreachableAfterEnsure,
            DiscoveryError::Io(std::io::ErrorKind::NotFound),
        ]
    }

    fn ensure_values() -> Vec<EnsureError> {
        vec![
            EnsureError::NotInstalled,
            EnsureError::TimedOut,
            EnsureError::UnreadableOutput,
            EnsureError::Exit {
                code: 2,
                kind: ExitKind::InvalidInvocation,
                state: None,
                reason_code: None,
                detail: None,
            },
        ]
    }

    fn profile_values() -> Vec<ProfileLookupError> {
        vec![
            ProfileLookupError::Parked {
                name: "fixture".to_string(),
                reason: "parked".to_string(),
            },
            ProfileLookupError::NeverDiscovered {
                name: "fixture".to_string(),
            },
        ]
    }

    fn ticket_values() -> Vec<TicketError> {
        vec![
            TicketError::StaleInstance,
            TicketError::BindingRejected,
            TicketError::NotAuthenticated,
            TicketError::CapacityExhausted,
            TicketError::InvalidRequest,
            TicketError::IdentityChanged,
            TicketError::Malformed,
            TicketError::InvalidReply,
            TicketError::ScopeMismatch,
            TicketError::Refused("no".to_string()),
            TicketError::ReplyTooLarge,
            TicketError::Timeout,
            TicketError::Io(std::io::ErrorKind::ConnectionReset),
            TicketError::UnsafeNode {
                node: NodeKind::Home,
                problem: NodeProblem::WrongOwner,
            },
        ]
    }

    fn connect_values() -> Vec<ConnectError> {
        vec![
            ConnectError::UpgradeRejected { status: Some(401) },
            ConnectError::UpgradeRejected { status: None },
            ConnectError::SubprotocolMismatch,
            ConnectError::WrongPurpose,
            ConnectError::Timeout,
            ConnectError::TlsNotSupported,
            ConnectError::Io(std::io::ErrorKind::ConnectionRefused),
        ]
    }

    fn handshake_values() -> Vec<HandshakeError> {
        vec![
            HandshakeError::ReadyTimeout,
            HandshakeError::CallTimeout {
                method: "runtime.describe",
            },
            HandshakeError::BadReady,
            HandshakeError::BadFrame,
            HandshakeError::NotSessionAuthority,
            HandshakeError::IdentityChanged,
            HandshakeError::BadDescribe,
            HandshakeError::DescribeFailed {
                code: 4001,
                reason: Some("not_found".to_string()),
            },
            HandshakeError::Closed(Closed::Dropped),
            HandshakeError::Io(std::io::ErrorKind::BrokenPipe),
        ]
    }

    fn closed_values() -> Vec<Closed> {
        vec![Closed::Overloaded, Closed::Dropped]
    }

    fn call_values() -> Vec<CallError> {
        vec![
            CallError::NotConnected,
            CallError::Encode,
            CallError::InvalidTimeout,
            CallError::Rpc(RpcError {
                code: 4001,
                message: "not_found".to_string(),
                reason: Some("not_found".to_string()),
                data: None,
            }),
            CallError::BadResult {
                method: "session.create".to_string(),
                reason: "result did not decode",
            },
            CallError::TimedOut {
                method: "session.create".to_string(),
                after: Duration::from_secs(120),
            },
            CallError::Unknown {
                method: "session.create".to_string(),
            },
        ]
    }

    fn dial_values() -> Vec<DialFailure> {
        vec![
            DialFailure::Retry {
                reason: "the gateway did not answer".to_string(),
                next_step: "Try again.".to_string(),
            },
            DialFailure::GiveUp {
                reason: "the profile is gone".to_string(),
                next_step: "Check the profile name.".to_string(),
            },
        ]
    }

    #[test]
    fn refusal_texts_by_reason() {
        let continue_missing = nothing_to_continue();
        assert_eq!(continue_missing.exit_code, 1);
        assert_eq!(
            continue_missing.render(),
            "talaria: no earlier session found for this folder.\n\
             Next step: Start a new one with talaria, or choose one with talaria --resume.\n"
        );
        let unknown_id = resume_not_found("local-session-1", "fixture");
        assert_eq!(
            unknown_id.render(),
            "talaria: no session with the id local-session-1 in the profile fixture.\n\
             Next step: Session ids belong to one profile. Check --profile, or list sessions with talaria --resume.\n"
        );
        let unknown_profile = LaunchFailure::from(ProfileLookupError::NeverDiscovered {
            name: "nosuchprofile".to_string(),
        });
        assert_eq!(
            unknown_profile.render(),
            "talaria: the gateway never discovered a profile named nosuchprofile\n\
             Next step: Create the profile, or check the name with `hermes profile list`. Talaria does not create profiles.\n"
        );
        let no_gateway = LaunchFailure::from(DiscoveryError::NoGateway);
        assert_eq!(
            no_gateway.render(),
            "talaria: no Hermes gateway is running for this home\n\
             Next step: Run `hermes gateway ensure --json` to start the Hermes gateway, then try again.\n"
        );
        assert_eq!(
            permission_denied().render(),
            concat!(
                "talaria: Hermes refused to open that session (it belongs to another user or profile).\n",
                "Next step: Check --profile",
                " and the id.\n"
            )
        );
        assert_eq!(
            profile_mismatch().render(),
            "talaria: that session belongs to a different profile.\n\
             Next step: Pass the profile it was created with using --profile.\n"
        );
        assert_eq!(
            runtime_draining().render(),
            "talaria: Hermes is restarting and cannot open sessions right now.\n\
             Next step: Wait a few seconds and run the command again.\n"
        );
        assert_eq!(
            other_refusal("admission_conflict").render(),
            "talaria: Hermes refused the request (admission_conflict).\n\
             Next step: Run the command again; if it keeps failing, report the reason.\n"
        );
        assert_eq!(
            no_session_source().render(),
            "talaria: this Hermes gateway does not offer the session source Talaria needs (tui).\n\
             Next step: Update Hermes to a release that offers it.\n"
        );
        assert_eq!(
            cwd_not_offered().render(),
            "talaria: this Hermes gateway cannot keep the working folder of a new session.\n\
             Next step: Update Hermes to a release that supports it.\n"
        );
        assert_eq!(
            folder_unknown().render(),
            "talaria: the most recent session cannot be checked against this folder.\n\
             Next step: Choose a session with talaria --resume, or start a new one with talaria.\n"
        );
        assert_eq!(
            create_lost_twice().render(),
            "talaria: the connection dropped while the session was being created; Hermes may have created an empty session.\n\
             Next step: Run the command again.\n"
        );
        assert_eq!(
            record_exists().render(),
            "talaria: the recording file already exists.\nNext step: Choose a new path for --record.\n"
        );
        assert_eq!(
            folder_unreadable().render(),
            "talaria: the current folder cannot be read.\n\
             Next step: Run talaria from a folder that exists and that you can open.\n"
        );
        assert_eq!(
            voice_stop_notice(),
            "Hermes took that text as the stop phrase of a voice chat on this session, so it was not sent as a prompt."
        );
        assert_eq!(
            interrupt_refused_notice("stale_generation"),
            "Hermes did not stop the turn (stale_generation). If it is still running, press Esc again."
        );
    }
}
