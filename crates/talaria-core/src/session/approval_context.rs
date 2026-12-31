//! What Hermes says about an approval besides the command: why it asks, and where it would run.

use hermes_contract::schemas::{
    ApprovalBoundary, ApprovalBoundaryMountsScope, ApprovalFileDiff, ApprovalKind, Availability,
    Policy,
};
use hermes_contract::word::Word;
use serde_json::Value;

use crate::usage_report::clean;

/// The folders of a sandbox that are named before the rest is counted.
const NAMED_FOLDERS: usize = 3;
/// The longest name of a terminal backend that is shown whole.
const BACKEND_NAME: usize = 40;
/// The longest folder that is shown whole.
const FOLDER_NAME: usize = 200;
/// The longest reason that is shown whole.
const REASON: usize = 600;

/// Empty for a gateway that says none of it, which is every one before Hermes 1.1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ApprovalContext {
    /// What Hermes calls this kind of question, when it is a kind this client does not know. The
    /// person reads the word, because nothing else on the card can say what kind it is.
    pub kind: Option<Word>,
    /// Which rule asked, and what saved approvals already cover. Hermes wrote it for people. It is
    /// one line, so that no part of it can stand alone like a sentence of this client.
    pub why: Option<String>,
    /// The terminal backend the command would run under. `device` is the person's own computer.
    pub runs_on: Option<String>,
    /// What Hermes knows about that place. `None` too when it cannot be read.
    pub boundary: Option<ApprovalBoundary>,
    /// The change Hermes is asking about. The live card and the session share the same text.
    pub file_diff: Option<std::sync::Arc<ApprovalFileDiff>>,
}

/// One sentence or more about where a command would run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Place {
    /// The text, in one line.
    pub text: String,
    /// It is the person's own computer, or it cannot be reached. Nobody should miss that.
    pub warning: bool,
}

impl ApprovalContext {
    /// Read these fields of an approval, from a request or from a snapshot.
    #[must_use]
    pub fn read(
        kind: Option<&Value>,
        why: Option<&Value>,
        runs_on: Option<&Value>,
        boundary: Option<&Value>,
    ) -> Self {
        let text = |value: Option<&Value>, limit| {
            value
                .and_then(Value::as_str)
                .map(|text| clean(text, limit))
                .filter(|text| !text.is_empty())
        };
        let kind = kind.and_then(|value| serde_json::from_value(value.clone()).ok());
        Self {
            kind: match kind {
                Some(ApprovalKind::NotInContract(word)) => Some(word),
                _ => None,
            },
            why: text(why, REASON),
            runs_on: text(runs_on, BACKEND_NAME),
            boundary: boundary.and_then(|value| serde_json::from_value(value.clone()).ok()),
            file_diff: None,
        }
    }

    /// The reason, with the name of the one who gives it.
    #[must_use]
    pub fn reason(&self) -> Option<String> {
        self.why.as_ref().map(|why| format!("Hermes: {why}"))
    }

    /// Where the command would run. Nothing is said for the computer Hermes runs on, unless the
    /// gateway is a remote one: a person who sits elsewhere may take it for their own.
    #[must_use]
    pub fn place(&self, remote_gateway: bool) -> Option<Place> {
        let backend = self.runs_on.as_deref()?;
        let mut text = match backend {
            "local" if !remote_gateway => return None,
            "local" => "Runs on the computer Hermes runs on, without a sandbox.".to_owned(),
            "device" => "Runs on your own computer, not where the agent runs.".to_owned(),
            "ssh" => "Runs on the agent's SSH host.".to_owned(),
            "docker" => "Runs in the agent's Docker container.".to_owned(),
            "modal" | "managed_modal" | "daytona" | "vercel_sandbox" => {
                "Runs in the agent's cloud sandbox.".to_owned()
            }
            other => format!("Runs in the agent's {other} environment."),
        };
        let mut warning = backend == "device";
        if let Some(boundary) = &self.boundary {
            // A word this client does not know is said as Hermes sent it. Nothing is made of it.
            match boundary.availability {
                Availability::Unavailable => {
                    text.push_str(" It cannot be reached now, so the command will not run.");
                    warning = true;
                }
                Availability::NotInContract(word) => {
                    text.push_str(&format!(" Availability: {word}."));
                }
                Availability::Verified | Availability::Configured | Availability::Unknown => {}
            }
            match (boundary.mounts.scope, &boundary.mounts.paths) {
                (ApprovalBoundaryMountsScope::Listed, Some(paths)) => {
                    text.push_str(&folders(paths));
                }
                (ApprovalBoundaryMountsScope::NotInContract(word), _) => {
                    text.push_str(&format!(" Folder access: {word}."));
                }
                _ => {}
            }
            if boundary.mounts.host_access == Some(true) {
                text.push_str(" Host access is on.");
            }
            // Outside a container Hermes only knows that it sets no limit, and that goes unsaid.
            match boundary.network.policy {
                Policy::Off => text.push_str(" No network."),
                Policy::On => text.push_str(" Network is on."),
                Policy::Unrestricted if backend == "docker" => {
                    text.push_str(" Network has no limit.");
                }
                Policy::Unrestricted | Policy::Unknown => {}
                Policy::NotInContract(word) => {
                    text.push_str(&format!(" Network: {word}."));
                }
            }
        }
        Some(Place { text, warning })
    }
}

fn folders(paths: &[String]) -> String {
    if paths.is_empty() {
        return " It sees no folder from outside.".to_owned();
    }
    let named: Vec<String> = paths
        .iter()
        .take(NAMED_FOLDERS)
        .map(|path| clean(path, FOLDER_NAME))
        .collect();
    let named = named.join(", ");
    match paths.len().saturating_sub(NAMED_FOLDERS) {
        0 => format!(" Folders: {named}."),
        more => format!(" Folders: {named} and {more} more."),
    }
}
