//! Session-bound Hyper draft handoffs and the exact bytes approved by the operator.
mod editor;
mod graph;
#[cfg(test)]
mod tests;

pub use crate::drafts::{
    MAX_BYTES,
    checklist::{Checklist, ChecklistRow, TOOLSETS},
    effort::EffortSelector,
    limit::LimitField,
};
pub use editor::{BatchScope, Confirmation, Decision, Editor, EditorHandoff, Field};
pub use graph::PlanGraph;

use hermes_client::Client;
use serde_json::Value;
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};
use talaria_core::{
    directory::rows::RowKey,
    hivecode::with_plan_instruction,
    models::{Catalog, DisplayZone},
    session_yes::Proposal,
};
use talaria_workflow::hivecode_plan::{HivecodePlan, PlanDocument, PlanNode, revision};
use talaria_workflow::staffing::{PriceBook, StaffingTable};

use crate::{
    app::{InputCode, InputKey},
    drafts::{
        folder::{Folder, Kind, Snapshot},
        routes::LoadedRoutes,
    },
    hivecode::{Action, HivecodeService},
    profiles_editor::RawEdit,
};

/// Hyper's drafts, and how messages speak of them.
static PLAN: Kind = Kind {
    ending: ".plan.json",
    of: "Hyper",
    noun: "plan",
    formats: "Markdown or JSON",
};

/// The fixed name of the file the external editor opens. It never carries an assignment's
/// ID or title, so nothing from the plan reaches a file name.
pub const EDITOR_FILE: &str = "PROMPT.md";

/// How many shared files the chat review names one by one.
const SHARED_FILES_IN_CHAT: usize = 5;

pub enum Input {
    Key(InputKey),
    Paste(String),
    SelectGraphRow(usize),
    /// The external editor finished. The target says which draft and field it was opened for.
    EditorReturned {
        target: EditorTarget,
        result: RawEdit,
    },
}

/// What an external edit was opened for. The result is applied only while all of it still
/// holds: the same draft owner, the same draft file at the same revision, the same assignment
/// by ID, and the same field text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorTarget {
    pub owner: RowKey,
    /// The draft file under review when the editor opened.
    pub source_path: PathBuf,
    /// That file's revision. A refreshed or replaced draft has another one, even when the
    /// field happens to hold the same text.
    pub source_revision: String,
    /// The assignment's ID, or `None` for the plan's own description.
    pub node_id: Option<String>,
    pub field: Field,
    pub original_text: String,
}

/// One hand-off to the external editor: where the result goes and the text to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorRequest {
    pub target: EditorTarget,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Chat,
    Editor,
    Graph,
}

pub enum Surface<'a> {
    Choose {
        plan: &'a HivecodePlan,
        selected: Mode,
    },
    Edit(View<'a>),
    /// The charter of a swarm has the same place on the screen.
    Charter(&'a crate::swarm_charter::Page),
}

impl Surface<'_> {
    pub fn shows_graph(&self) -> bool {
        matches!(self, Self::Edit(view) if view.editor.graph().is_some() && view.editor.confirmation().is_none())
    }
}

pub struct View<'a> {
    pub editor: &'a Editor,
    pub revision: &'a str,
    pub busy: bool,
}

#[derive(Default)]
pub(crate) struct Planner {
    dir: Option<PathBuf>,
    /// The staffing table beside the drafts folder. Load jobs read its tiers.
    staffing: Option<PathBuf>,
    /// The session that was in front last, once its turn was over.
    front: Option<RowKey>,
    /// A turn ran in it when this was asked last.
    is_running: bool,
    drafts: HashMap<RowKey, Draft>,
    price_book: Option<Arc<PriceBook>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Binding {
    owner: RowKey,
    path: PathBuf,
}

struct Draft {
    binding: Binding,
    submission_id: Option<String>,
    /// The prompt whose turn published the plan.
    answered: Option<String>,
    asked: Asked,
    /// A new revision came, and nobody has looked yet whether a yes for the session covers it.
    is_fresh: bool,
    review: Option<Review>,
    busy: bool,
    purpose: Purpose,
    approved: Option<String>,
    /// The start of the approved plan has no answer yet.
    is_starting: bool,
    /// The revision that the lead wrote after the approved one, once a person was told of it.
    told: Option<String>,
    rejected: bool,
}

/// Where the prompt for a plan comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Asked {
    /// A person typed it in this window.
    Typed,
    #[default]
    Unknown,
    /// A model wrote it, and a person sent it.
    Suggested,
    /// The plan comes from a file, also when the chat revised it since.
    File,
}

/// What the approval that runs is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Purpose {
    #[default]
    OneRun,
    /// A person gives the yes for the session with this plan.
    GiveSession(u64),
    /// The yes for the session stands and covers this plan.
    UnderSession(u64),
    /// The yes was taken back while this was on its way.
    Withdrawn,
}

/// A new revision, for the question whether a yes for the session covers it.
pub(crate) struct Fresh {
    pub(crate) asked: Asked,
    /// The prompt whose turn published it.
    pub(crate) answered: Option<String>,
    pub(crate) check: Option<String>,
    /// The upper end of its estimate.
    pub(crate) tokens: u64,
}

/// A verified plan that Talaria itself starts.
pub(crate) struct PlanStart {
    pub(crate) plan: HivecodePlan,
    pub(crate) file: Snapshot,
    pub(crate) tokens: u64,
    /// A person gave the yes for the session with it.
    pub(crate) gives: bool,
}

/// What became of the plan that was about to start when the yes was taken back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Withdrawal {
    Nothing,
    Stopped,
    TooLate,
}

/// What a person answers in the chat to a plan.
#[derive(Debug, PartialEq, Eq)]
enum ChatAnswer {
    OneRun,
    /// With the token limit for each plan, if the person named one.
    Session(Option<u64>),
    Unclear,
}

const NO_PLAN: &str = "This session has no Hyper plan to open.";

const CHAT_USAGE: &str =
    "Type yes for this session, or with another token limit: yes for this session 900000.";

fn chat_answer(text: &str) -> Option<ChatAnswer> {
    let text = text.trim().trim_end_matches(['.', '!']).to_lowercase();
    if text == "yes" {
        return Some(ChatAnswer::OneRun);
    }
    let rest = text.strip_prefix("yes")?.trim_start_matches(',').trim();
    let rest = rest.strip_prefix("for this session")?;
    match rest.trim() {
        "" => Some(ChatAnswer::Session(None)),
        _ if !rest.starts_with([' ', ',']) => None,
        number if number.contains(char::is_whitespace) => None,
        number => Some(match talaria_core::session_yes::limit(number) {
            Some(tokens) => ChatAnswer::Session(Some(tokens)),
            None => ChatAnswer::Unclear,
        }),
    }
}

struct Review {
    source: Snapshot,
    saved: Snapshot,
    editor: Editor,
    open: bool,
    mode: Option<Mode>,
    selected_mode: Mode,
    chat_presented: bool,
}

pub struct Job {
    binding: Binding,
    operation: Operation,
    staffing: Option<PathBuf>,
}

enum Operation {
    Import {
        workspace: PathBuf,
        source: PathBuf,
        model: Option<(String, String)>,
    },
    Load {
        reopen: bool,
        previous: bool,
    },
    /// See whether the lead wrote another plan than the approved one.
    LookAgain,
    Save {
        source: Snapshot,
        plan: HivecodePlan,
    },
    Approve {
        source: Snapshot,
        saved: Snapshot,
    },
}

pub struct Finished {
    binding: Binding,
    result: Result<Outcome, String>,
    routes: Option<LoadedRoutes>,
}

enum Outcome {
    Loaded {
        plan: HivecodePlan,
        source: Snapshot,
        reopen: bool,
    },
    Absent,
    /// The plan `name` is there.
    Written {
        name: String,
        revision: String,
    },
    ImportRefused(String),
    MarkdownForLead(String),
    ReopenPrevious(Option<String>),
    Saved(Snapshot),
    Approved(Snapshot),
}

pub(crate) enum Reply {
    None,
    Redraw,
    Notice(String),
    Chat(Vec<String>),
    MarkdownForLead(String),
    Job(Job),
    Approve {
        path: PathBuf,
        digest: String,
    },
    Start(Box<PlanStart>),
    /// Hand the terminal to the external editor for one field.
    OpenEditor {
        request: EditorRequest,
    },
}

pub(crate) fn import_argument(argument: &str) -> Option<&str> {
    let argument = argument.trim();
    let (command, path) = argument
        .split_once(char::is_whitespace)
        .unwrap_or((argument, ""));
    command
        .eq_ignore_ascii_case("from-plan")
        .then(|| path.trim())
}

impl Planner {
    fn set_price_book(&mut self, prices: PriceBook) {
        self.price_book = Some(Arc::new(prices));
    }

    pub(crate) fn setup(&mut self, home: &Path) -> io::Result<()> {
        let dir = std::path::absolute(talaria_workflow::roster_envelope::drafts_dir(home)?)?;
        if dir.to_str().is_none() {
            return Err(io::Error::other("the Hyper draft directory is not UTF-8"));
        }
        Folder::open(&dir, &PLAN)?;
        self.dir = Some(dir);
        self.staffing = Some(StaffingTable::default_path(home));
        Ok(())
    }

    pub(crate) fn view(&self, owner: &RowKey) -> Option<Surface<'_>> {
        let draft = self.drafts.get(owner)?;
        let review = draft.review.as_ref().filter(|review| review.open)?;
        Some(if review.mode.is_none() {
            Surface::Choose {
                plan: review.editor.plan(),
                selected: review.selected_mode,
            }
        } else {
            Surface::Edit(View {
                editor: &review.editor,
                revision: &review.saved.revision,
                busy: draft.busy,
            })
        })
    }

    pub(crate) fn is_revision(&self, owner: &RowKey) -> bool {
        self.drafts.get(owner).is_some_and(|draft| {
            draft.approved.is_none() && draft.review.as_ref().is_some_and(|review| !review.open)
        })
    }

    pub(crate) fn discard(&mut self, owner: &RowKey) {
        self.drafts.remove(owner);
    }

    pub(crate) fn import(
        &mut self,
        owner: &RowKey,
        workspace: &Path,
        source: &str,
        model: Option<(String, String)>,
    ) -> Reply {
        if source.is_empty() {
            return Reply::Notice("Give /hyper from-plan a Markdown or JSON file path.".into());
        }
        let Some(dir) = &self.dir else {
            return Reply::Notice("The Hyper drafts folder is unavailable.".into());
        };
        let draft = self.drafts.entry(owner.clone()).or_insert_with(|| {
            Draft::new(
                Binding {
                    owner: owner.clone(),
                    path: PLAN.new_path(dir),
                },
                None,
            )
        });
        if draft.busy {
            return Reply::Notice("Wait for the current Hyper plan operation to finish.".into());
        }
        draft.start(
            Operation::Import {
                workspace: workspace.to_owned(),
                source: source.into(),
                model,
            },
            self.staffing.clone(),
        )
    }

    pub(crate) fn markdown_handoff(
        &mut self,
        owner: &RowKey,
        hivecode: &HivecodeService,
        markdown: &str,
        model: Option<(String, String)>,
    ) -> Vec<Action> {
        let display = "Prepare a reviewable plan from the imported Markdown.";
        let request = format!(
            "{display}\n\n{markdown}\n\nEnd of imported Markdown. Publish a draft for operator review."
        );
        let Some(mut actions) = hivecode.revise_plan(
            &talaria_core::session::SessionId::new(&owner.session_id),
            display,
            &request,
            model.as_ref().map(|(m, p)| (m.as_str(), p.as_str())),
        ) else {
            return vec![Action::Notice(
                "Hyper could not start drafting the imported plan.".into(),
            )];
        };
        self.discard(owner);
        self.route(owner, &mut actions);
        if let Some(draft) = self.drafts.get_mut(owner) {
            draft.asked = Asked::File;
        }
        actions
    }

    pub(crate) fn route(&mut self, owner: &RowKey, actions: &mut [Action]) {
        let Some(dir) = &self.dir else { return };
        let Some(text) = actions.iter_mut().find_map(|action| match action {
            Action::RunCommand { command_line, .. } => Some(command_line),
            Action::SubmitCommand { text, .. } => Some(text),
            _ => None,
        }) else {
            return;
        };
        let path = PLAN.new_path(dir);
        let revision_request = self.is_revision(owner);
        let previous = self.drafts.remove(owner).filter(|_| revision_request);
        let is_from_file = previous
            .as_ref()
            .is_some_and(|draft| draft.asked == Asked::File);
        let mut previous = previous.and_then(|draft| draft.review);
        if let Some(review) = previous.as_mut() {
            review.chat_presented = false;
        }
        let mode = previous.as_ref().map_or_else(
            || "Request type: new. Answer trivial or conversational requests directly in chat. For any workflow request, including a match for an existing workflow, publish a complete plan with every assignment filled in. Use a matching workflow as a starting point where appropriate. Talaria will let the operator choose review in chat or in the planner. Ask in chat if the request type or requirements are unclear.".to_owned(),
            |review| format!(
                "Request type: revise. Use the saved plan at {} (SHA-256 {}) as the baseline and apply this chat feedback. Ask in chat if the changes are unclear.",
                path_argument(&review.saved.path), review.saved.revision,
            ),
        );
        let session_id = Value::String(owner.session_id.clone());
        let target = path_argument(&path);
        let instruction = format!(
            "{mode} Publish the plan only to {target} with top-level session_id {session_id} alongside name, description, and nodes, and check when one shell command can test the joined work in a fresh checkout. Leave check out when there is none. Write the complete JSON to a temporary file in the same directory and rename it to the target before ending the turn. In chat, summarize the assignments, dependencies, staffing and estimated cost. Wait for the operator's explicit approval of a path and SHA-256 revision before using workflow run <plan-path> --plan-revision <sha256>."
        );
        *text = with_plan_instruction(text, &instruction);
        let mut draft = Draft::new(
            Binding {
                owner: owner.clone(),
                path,
            },
            previous,
        );
        if is_from_file {
            draft.asked = Asked::File;
        }
        self.drafts.insert(owner.clone(), draft);
        self.front = Some(owner.clone());
    }

    /// Where the prompt comes from that was routed just now.
    pub(crate) fn asked_by(&mut self, owner: &RowKey, asked: Asked) {
        if let Some(draft) = self.drafts.get_mut(owner)
            && draft.asked != Asked::File
        {
            draft.asked = asked;
        }
    }

    pub(crate) fn has_fresh(&self) -> bool {
        self.drafts.values().any(|draft| draft.is_fresh)
    }

    /// The new revision of `owner`, once.
    pub(crate) fn take_fresh(&mut self, owner: &RowKey) -> Option<Fresh> {
        let draft = self.drafts.get_mut(owner)?;
        let is_ready = !draft.busy && draft.approved.is_none();
        let review = draft.review.as_ref().filter(|_| is_ready)?;
        std::mem::take(&mut draft.is_fresh).then(|| Fresh {
            asked: draft.asked,
            answered: draft.answered.clone(),
            check: review.editor.plan().check.clone(),
            tokens: review.editor.size().tokens,
        })
    }

    /// Start the revision that a yes for the session covers, after a last look at its file.
    pub(crate) fn start_under_session(&mut self, owner: &RowKey, tokens: u64) -> Reply {
        let staffing = self.staffing.clone();
        let Some(draft) = self.drafts.get_mut(owner) else {
            return Reply::None;
        };
        let Some(review) = draft.review.as_mut() else {
            return Reply::None;
        };
        review.open = false;
        let operation = review.approval();
        draft.approve(operation, Purpose::UnderSession(tokens), staffing)
    }

    /// Bring the review of `owner` to the screen, so that a person decides.
    pub(crate) fn show(&mut self, owner: &RowKey) {
        if let Some(draft) = self.drafts.get_mut(owner)
            && let Some(review) = draft.review.as_mut()
        {
            review.open = true;
        }
    }

    /// The limit that the plan in front suggests for each plan of its session.
    pub(crate) fn proposal(&self, owner: &RowKey) -> Option<Proposal> {
        let draft = self.drafts.get(owner)?;
        draft.review.as_ref().map(|review| review.editor.proposal())
    }

    /// The check of the plan that `owner` has open.
    pub(crate) fn check(&self, owner: &RowKey) -> Option<String> {
        let review = self.drafts.get(owner)?.review.as_ref()?;
        review.editor.plan().check.clone()
    }

    /// Whether a plan waits for a person's approval.
    pub(crate) fn is_waiting(&self, owner: &RowKey) -> bool {
        self.drafts.get(owner).is_some_and(|draft| {
            draft.approved.is_none() && draft.review.is_some() && draft.purpose == Purpose::OneRun
        })
    }

    /// The yes for the session was taken back.
    pub(crate) fn withdraw(&mut self, owner: &RowKey) -> Withdrawal {
        let Some(draft) = self.drafts.get_mut(owner) else {
            return Withdrawal::Nothing;
        };
        match draft.purpose {
            _ if draft.is_starting => Withdrawal::TooLate,
            Purpose::GiveSession(_) | Purpose::UnderSession(_) if draft.busy => {
                draft.purpose = Purpose::Withdrawn;
                Withdrawal::Stopped
            }
            _ => Withdrawal::Nothing,
        }
    }

    /// The approved plan is on its way to a run.
    pub(crate) fn starting(&mut self, owner: &RowKey, revision: &str) {
        self.approved(owner, format!("session yes {revision}"));
        if let Some(draft) = self.drafts.get_mut(owner) {
            draft.is_starting = true;
        }
    }

    /// What became of it. A plan that was not started waits for a person again.
    pub(crate) fn started(&mut self, owner: &RowKey, revision: &str, is_started: bool) {
        let Some(draft) = self.drafts.get_mut(owner).filter(|draft| draft.is_starting) else {
            return;
        };
        let Some(review) = draft.review.as_mut() else {
            return;
        };
        if review.saved.revision != revision {
            return;
        }
        draft.is_starting = false;
        if !is_started {
            draft.approved = None;
            review.open = true;
        }
    }

    /// Match the original handoff, not a later draft submitted while this one resolves.
    pub(crate) fn submitted(&mut self, owner: &RowKey, text: &str, submission_id: &str) {
        if let Some(draft) = self.drafts.get_mut(owner)
            && talaria_core::hivecode::has_plan_instruction(text)
            && text.contains(&format!(
                "Publish the plan only to {}",
                path_argument(&draft.binding.path)
            ))
        {
            draft.submission_id = Some(submission_id.to_owned());
        }
    }

    pub(crate) fn turn_finished(
        &mut self,
        owner: &RowKey,
        submission_id: &str,
        completed: bool,
    ) -> Reply {
        let Some(draft) = self
            .drafts
            .get_mut(owner)
            .filter(|draft| draft.submission_id.as_deref() == Some(submission_id))
        else {
            return Reply::None;
        };
        draft.answered = draft.submission_id.take();
        if !completed {
            draft.rejected = true;
            return Reply::None;
        }
        self.load(owner, false)
    }

    /// Whether `front` came to the front since this was asked last.
    pub(crate) fn comes_back(&mut self, front: Option<&RowKey>) -> bool {
        let is_new = self.front.as_ref() != front;
        if is_new {
            self.front = front.cloned();
        }
        is_new && front.is_some()
    }

    /// Whether a turn ended since this was asked last.
    pub(crate) fn turn_over(&mut self, is_running: bool) -> bool {
        std::mem::replace(&mut self.is_running, is_running) && !is_running
    }

    /// The lead knows where its approved plan came from, and it can write the next one there in a
    /// turn that nobody asked for one. Nothing starts such a plan. A person is told of it.
    pub(crate) fn look_again(&mut self, owner: &RowKey) -> Reply {
        let is_done = |draft: &&mut Draft| {
            draft.approved.is_some() && !draft.is_starting && !draft.busy && draft.review.is_some()
        };
        let Some(draft) = self.drafts.get_mut(owner).filter(is_done) else {
            return Reply::None;
        };
        draft.start(Operation::LookAgain, None)
    }

    /// The plan that is waited for can be there, although no turn of its own prompt was seen to
    /// end: Hermes joined the prompt into the turn of another one, `joined`, or this window was in
    /// another session. A person looks at such a plan.
    pub(crate) fn may_be_ready(&mut self, owner: &RowKey, joined: Option<&str>) -> Reply {
        let waits = |draft: &&mut Draft| draft.submission_id.is_some() && !draft.busy;
        let Some(draft) = self.drafts.get_mut(owner).filter(waits) else {
            return Reply::None;
        };
        draft.answered = joined
            .map(str::to_owned)
            .or_else(|| draft.submission_id.clone());
        self.load(owner, false)
    }

    pub(crate) fn load(&mut self, owner: &RowKey, reopen: bool) -> Reply {
        // The approved plan itself is done, but another one can stand at its place.
        let is_open = |draft: &&mut Draft| {
            draft.approved.is_none() || reopen && !draft.is_starting && draft.review.is_some()
        };
        let Some(draft) = self.drafts.get_mut(owner).filter(is_open) else {
            return if reopen {
                Reply::Notice(NO_PLAN.into())
            } else {
                Reply::None
            };
        };
        if draft.busy {
            return Reply::None;
        }
        if draft.rejected {
            if !reopen {
                return Reply::None;
            }
            let Some(review) = draft.review.as_mut() else {
                return Reply::Notice(
                    "The lead's last turn did not publish a reviewable plan.".into(),
                );
            };
            return review.reopen_previous(Some(
                "The lead's last turn did not finish. Showing the previous plan.".into(),
            ));
        }
        draft.start(
            Operation::Load {
                reopen,
                previous: draft.review.is_some() && draft.approved.is_none(),
            },
            self.staffing.clone(),
        )
    }

    pub(crate) fn input(&mut self, owner: &RowKey, input: Input) -> Reply {
        // An edit is never dropped silently: when the draft it was opened for can no longer
        // take it, the operator is told it was not applied, or why the editor failed.
        let lost = match &input {
            Input::EditorReturned { result, .. } => {
                Some(Editor::lost_edit_notice(result.clone()).map_or(Reply::None, Reply::Notice))
            }
            _ => None,
        };
        let Some(draft) = self
            .drafts
            .get_mut(owner)
            .filter(|draft| !draft.busy && draft.approved.is_none())
        else {
            return lost.unwrap_or(Reply::None);
        };
        let Some(review) = draft.review.as_mut().filter(|review| review.open) else {
            return lost.unwrap_or(Reply::None);
        };
        if review.mode.is_none() {
            return match lost {
                Some(reply) => reply,
                None => review.choose(input),
            };
        }
        let decision = match input {
            Input::Key(key) => review.editor.key(key),
            Input::SelectGraphRow(row) => {
                review.editor.select_graph_row(row);
                Decision::None
            }
            Input::Paste(text) => {
                review.editor.paste(&text);
                Decision::None
            }
            Input::EditorReturned { target, result } => {
                // Never apply a result to whichever draft is in front now: it must be the
                // draft the editor was opened for, at the revision it was opened on. The
                // owner alone names only the session, which keeps its key across revisions.
                let same_draft = target.owner == *owner
                    && target.source_path == review.source.path
                    && target.source_revision == review.source.revision;
                if same_draft {
                    review.editor.editor_returned(
                        target.node_id.as_deref(),
                        target.field,
                        &target.original_text,
                        result,
                    );
                } else if let Some(notice) = Editor::lost_edit_notice(result) {
                    review.editor.status = Some(notice);
                }
                Decision::None
            }
        };
        let operation = match decision {
            Decision::None => return Reply::Redraw,
            Decision::Chat => {
                return review.present_in_chat();
            }
            Decision::OpenEditor(handoff) => {
                return Reply::OpenEditor {
                    request: EditorRequest {
                        target: EditorTarget {
                            owner: owner.clone(),
                            source_path: review.source.path.clone(),
                            source_revision: review.source.revision.clone(),
                            node_id: handoff.node_id,
                            field: handoff.field,
                            original_text: handoff.original_text,
                        },
                        text: handoff.text,
                    },
                };
            }
            Decision::Save if !review.editor.dirty => {
                review.editor.status =
                    Some("Plan already saved. Ctrl+A reviews this revision for approval.".into());
                return Reply::Redraw;
            }
            Decision::Save => Operation::Save {
                source: review.source.clone(),
                plan: review.editor.plan.clone(),
            },
            Decision::Approve => review.approval(),
            Decision::ApproveSession(tokens) => {
                review.editor.status = None;
                let operation = review.approval();
                let staffing = self.staffing.clone();
                return draft.approve(operation, Purpose::GiveSession(tokens), staffing);
            }
        };
        review.editor.status = None;
        draft.start(operation, self.staffing.clone())
    }

    /// A bare yes approves the revision Talaria showed in chat, for one run. A yes for the
    /// session counts only when `is_typed`: a person typed these words in this window.
    pub(crate) fn chat_approval(
        &mut self,
        owner: &RowKey,
        text: &str,
        ready: bool,
        is_typed: bool,
    ) -> Option<Reply> {
        let answer = chat_answer(text)?;
        let draft = self
            .drafts
            .get_mut(owner)
            .filter(|draft| draft.approved.is_none())?;
        let review = draft
            .review
            .as_ref()
            .filter(|review| review.chat_presented && !review.open)?;
        if !ready || draft.busy {
            return Some(Reply::Notice(
                "Wait for the lead's current turn to finish before approving the plan.".into(),
            ));
        }
        if review.editor.dirty {
            return Some(Reply::Notice(
                "Use /hyper plan and Ctrl+S to save your edits before approving.".into(),
            ));
        }
        let purpose = match answer {
            ChatAnswer::OneRun => Purpose::OneRun,
            ChatAnswer::Session(_) if !is_typed => {
                return Some(Reply::Notice(
                    talaria_core::session_yes::NOT_TYPED.to_owned(),
                ));
            }
            ChatAnswer::Session(tokens) => {
                let proposal = review.editor.proposal();
                Purpose::GiveSession(tokens.unwrap_or(proposal.tokens))
            }
            ChatAnswer::Unclear => return Some(Reply::Notice(CHAT_USAGE.into())),
        };
        let operation = review.approval();
        Some(draft.approve(operation, purpose, self.staffing.clone()))
    }

    pub(crate) fn finish(&mut self, foreground: Option<&RowKey>, finished: Finished) -> Reply {
        let current = Some(&finished.binding.owner) == foreground;
        let mut loaded = None;
        if let Some(routes) = finished.routes {
            self.set_price_book(routes.prices);
            loaded = Some((routes.catalog, routes.staffing, routes.zone));
        }
        let Some(draft) = self
            .drafts
            .get_mut(&finished.binding.owner)
            .filter(|draft| draft.binding == finished.binding && draft.busy)
        else {
            return Reply::None;
        };
        draft.busy = false;
        let purpose = std::mem::take(&mut draft.purpose);
        if purpose != Purpose::OneRun
            && !matches!(finished.result, Ok(Outcome::Approved(_)))
            && let Some(review) = draft.review.as_mut()
        {
            // Why it did not start stands on the screen that asks.
            review.open = current;
            review.mode = Some(Mode::Editor);
        }
        match finished.result {
            Ok(Outcome::ImportRefused(reason)) => {
                if current {
                    Reply::Notice(reason)
                } else {
                    Reply::None
                }
            }
            Ok(Outcome::MarkdownForLead(text)) => {
                if current {
                    Reply::MarkdownForLead(text)
                } else {
                    Reply::None
                }
            }
            Ok(Outcome::Absent) => Reply::None,
            Ok(Outcome::Written { name, revision }) => {
                let is_known = draft.told.as_ref() == Some(&revision)
                    || draft
                        .review
                        .as_ref()
                        .is_none_or(|review| review.source.revision == revision);
                if is_known || !current {
                    return Reply::None;
                }
                draft.told = Some(revision);
                Reply::Notice(format!(
                    "The agent wrote another plan after the one you approved: {name}. Nothing starts it by itself. /hyper plan opens it."
                ))
            }
            Ok(Outcome::ReopenPrevious(error)) => {
                if let Some(review) = draft.review.as_mut().filter(|_| current) {
                    review.reopen_previous(error)
                } else {
                    Reply::None
                }
            }
            Ok(Outcome::Loaded {
                plan,
                source,
                reopen,
            }) => {
                // Imports own a fresh snapshot. Replace the old review only after the
                // new file passed the bounded read and was copied into the drafts folder.
                if draft.binding.path != source.path {
                    draft.binding.path.clone_from(&source.path);
                    draft.review = None;
                    draft.submission_id = None;
                    draft.answered = None;
                    draft.asked = Asked::File;
                    draft.approved = None;
                    draft.rejected = false;
                }
                if draft.approved.is_some() {
                    let review = draft.review.as_ref();
                    if review.is_some_and(|review| review.source.revision == source.revision) {
                        return Reply::Notice(NO_PLAN.into());
                    }
                    draft.approved = None;
                    draft.answered = None;
                    draft.asked = Asked::Unknown;
                }
                let profile = &finished.binding.owner.profile;
                if let Some(review) = draft.review.as_mut() {
                    bind_routes(
                        &mut review.editor,
                        profile,
                        loaded.take(),
                        self.price_book.clone(),
                    );
                    if review.source.path == source.path
                        && review.source.revision == source.revision
                    {
                        if reopen && current {
                            review.mode = Some(Mode::Editor);
                            review.open = true;
                        }
                        return if reopen && current {
                            Reply::Redraw
                        } else {
                            Reply::None
                        };
                    }
                    draft.is_fresh = !reopen;
                    review.source = source.clone();
                    review.saved = source;
                    review.editor.refresh(plan);
                    review.chat_presented = false;
                    review.mode = Some(Mode::Editor);
                    review.open = current;
                    return if current { Reply::Redraw } else { Reply::None };
                }
                let mut review = Review::new(plan, source, current, reopen);
                bind_routes(
                    &mut review.editor,
                    profile,
                    loaded.take(),
                    self.price_book.clone(),
                );
                if review.editor.plan().validate().is_err() {
                    review.editor.dirty = true;
                    review.editor.status =
                        Some("Set each assignment's route, then save the draft.".into());
                }
                draft.review = Some(review);
                draft.is_fresh = !reopen;
                if current { Reply::Redraw } else { Reply::None }
            }
            Ok(Outcome::Saved(saved)) => {
                if let Some(review) = draft.review.as_mut() {
                    review.saved = saved;
                    review.editor.dirty = false;
                    review.editor.status =
                        Some("Saved. Ctrl+A reviews this revision for approval.".into());
                }
                if current { Reply::Redraw } else { Reply::None }
            }
            Ok(Outcome::Approved(saved)) => match purpose {
                Purpose::Withdrawn => {
                    if let Some(review) = draft.review.as_mut() {
                        review.open = current;
                    }
                    if current { Reply::Redraw } else { Reply::None }
                }
                // It is looked at again once the session is in front.
                Purpose::UnderSession(_) if !current => {
                    draft.is_fresh = true;
                    Reply::None
                }
                _ if !current => Reply::None,
                Purpose::OneRun => Reply::Approve {
                    path: saved.path,
                    digest: saved.revision,
                },
                Purpose::GiveSession(tokens) | Purpose::UnderSession(tokens) => {
                    let Some(review) = draft.review.as_ref() else {
                        return Reply::None;
                    };
                    Reply::Start(Box::new(PlanStart {
                        plan: review.editor.plan().clone(),
                        file: saved,
                        tokens,
                        gives: matches!(purpose, Purpose::GiveSession(_)),
                    }))
                }
            },
            Err(error) => {
                if let Some(review) = draft.review.as_mut().filter(|review| review.open) {
                    review.editor.status = Some(error);
                    if current { Reply::Redraw } else { Reply::None }
                } else if current {
                    Reply::Notice(error)
                } else {
                    Reply::None
                }
            }
        }
    }

    pub(crate) fn approved(&mut self, owner: &RowKey, submission_id: String) {
        if let Some(draft) = self.drafts.get_mut(owner) {
            draft.approved = Some(submission_id);
            if let Some(review) = draft.review.as_mut() {
                review.open = false;
            }
        }
    }

    pub(crate) fn refused(&mut self, submission_id: &str) {
        for draft in self.drafts.values_mut() {
            if draft.approved.as_deref() == Some(submission_id) {
                draft.approved = None;
            }
            if draft.submission_id.as_deref() == Some(submission_id) {
                draft.submission_id = None;
                draft.rejected = true;
            }
        }
    }
}

impl Review {
    fn new(plan: HivecodePlan, source: Snapshot, current: bool, reopen: bool) -> Self {
        Self {
            source: source.clone(),
            saved: source,
            editor: Editor::new(plan),
            open: current,
            mode: reopen.then_some(Mode::Editor),
            selected_mode: Mode::Chat,
            chat_presented: false,
        }
    }

    fn choose(&mut self, input: Input) -> Reply {
        use InputCode::*;
        let Input::Key(key) = input else {
            return Reply::None;
        };
        if key.ctrl || key.alt || key.super_key || key.other {
            return Reply::None;
        }
        let mode = match key.code {
            Up | Down | Left | Right | Tab => {
                let back = matches!(key.code, Up | Left) || key.shift;
                self.selected_mode = match (self.selected_mode, back) {
                    (Mode::Chat, false) | (Mode::Graph, true) => Mode::Editor,
                    (Mode::Editor, false) | (Mode::Chat, true) => Mode::Graph,
                    _ => Mode::Chat,
                };
                return Reply::Redraw;
            }
            Char('c') | Esc => Mode::Chat,
            Char('p') => Mode::Editor,
            Char('g' | 'G') => Mode::Graph,
            Enter => self.selected_mode,
            _ => return Reply::None,
        };
        self.mode = Some(mode);
        match mode {
            Mode::Chat => self.present_in_chat(),
            Mode::Editor => Reply::Redraw,
            Mode::Graph => {
                self.editor.open_graph();
                Reply::Redraw
            }
        }
    }

    fn approval(&self) -> Operation {
        Operation::Approve {
            source: self.source.clone(),
            saved: self.saved.clone(),
        }
    }

    fn reopen_previous(&mut self, error: Option<String>) -> Reply {
        self.open = true;
        self.mode = Some(Mode::Editor);
        self.editor.status = error.or_else(|| Some("Showing the last published plan.".into()));
        Reply::Redraw
    }

    fn present_in_chat(&mut self) -> Reply {
        self.open = false;
        self.chat_presented = true;
        let plan = self.editor.plan();
        let title = format!(
            "Hyper plan {} · {} assignments",
            plan.name,
            plan.nodes.len()
        );
        let saved = format!("Saved plan revision (SHA-256) {}", self.saved.revision);
        let hint = if self.editor.dirty {
            "Describe changes to revise the saved plan. Use /hyper plan to reopen and save your edits."
                .to_owned()
        } else {
            let proposal = self.editor.proposal();
            format!(
                "Type yes to approve this revision for one run or describe changes to revise it. Use /hyper plan to inspect the full prompts and expected results.\nType yes for this session to start later plans without a question too, each with at most {} tokens ({}). For another limit: yes for this session 900000",
                talaria_core::text::grouped(proposal.tokens),
                proposal.why,
            )
        };
        let mut lines = vec![title];
        if self.editor.dirty {
            lines.push("Estimates and the check include unsaved planner edits.".into());
        }
        lines.extend(self.editor.cost_lines());
        let shared = plan.shared_files();
        lines.extend(
            shared
                .iter()
                .take(SHARED_FILES_IN_CHAT)
                .map(|shared| format!("Warning: {shared}.")),
        );
        if shared.len() > SHARED_FILES_IN_CHAT {
            lines.push(format!(
                "Warning: shared files not shown here: {}. Run talaria workflow check on the plan file to list them.",
                shared.len() - SHARED_FILES_IN_CHAT
            ));
        }
        lines.extend(plan.check_notice(false).lines());
        lines.push(saved);
        lines.extend(hint.lines().map(str::to_owned));
        Reply::Chat(lines)
    }
}

impl Draft {
    fn new(binding: Binding, review: Option<Review>) -> Self {
        Self {
            binding,
            submission_id: None,
            answered: None,
            asked: Asked::default(),
            is_fresh: false,
            review,
            busy: false,
            purpose: Purpose::default(),
            approved: None,
            is_starting: false,
            told: None,
            rejected: false,
        }
    }

    fn approve(
        &mut self,
        operation: Operation,
        purpose: Purpose,
        staffing: Option<PathBuf>,
    ) -> Reply {
        self.purpose = purpose;
        self.start(operation, staffing)
    }

    fn start(&mut self, operation: Operation, staffing: Option<PathBuf>) -> Reply {
        self.busy = true;
        Reply::Job(Job {
            binding: self.binding.clone(),
            operation,
            staffing,
        })
    }
}

/// Bind an editor to what its load learned. A load that brought no catalogue keeps the one
/// the draft already has, so a brief gateway outage does not blank a picker that was working.
fn bind_routes(
    editor: &mut Editor,
    profile: &str,
    loaded: Option<(Option<Catalog>, Option<StaffingTable>, DisplayZone)>,
    prices: Option<Arc<PriceBook>>,
) {
    match loaded {
        Some((catalog, staffing, zone)) if catalog.is_some() || !editor.has_catalog() => {
            editor.set_zone(zone);
            editor.set_catalog(profile, catalog, prices, staffing);
        }
        _ => editor.set_prices(profile, prices),
    }
}

fn path_argument(path: &Path) -> String {
    Value::String(path.to_string_lossy().into_owned()).to_string()
}

pub(crate) fn approval_text(path: &Path, digest: &str) -> String {
    let command_path = shell_words::quote(&path.to_string_lossy()).into_owned();
    format!(
        "{} Approved plan path: {}\nApproved SHA-256 revision: {digest}\nUse workflow run {command_path} --plan-revision {digest}, with the agreed profile and budget.",
        talaria_core::hivecode::PLAN_APPROVAL,
        path_argument(path),
    )
}

impl Job {
    #[cfg(test)]
    pub(crate) async fn run(self) -> Finished {
        self.run_with_client(None).await
    }

    pub(crate) async fn run_with_client(self, client: Option<Client>) -> Finished {
        let binding = self.binding.clone();
        let staffing = self.staffing.clone();
        let result = tokio::task::spawn_blocking(move || self.execute())
            .await
            .unwrap_or_else(|_| Err("Hyper could not finish reading or writing the plan.".into()));
        let routes = if matches!(result, Ok(Outcome::Loaded { .. })) {
            Some(LoadedRoutes::load(client.as_ref(), &binding.owner, staffing).await)
        } else {
            None
        };
        Finished {
            binding,
            result,
            routes,
        }
    }

    fn execute(self) -> Result<Outcome, String> {
        let path = &self.binding.path;
        let parent = path.parent().ok_or("Hyper draft folder is missing.")?;
        let folder = Folder::open(parent, &PLAN)
            .map_err(|error| format!("Cannot open the Hyper draft folder: {error}"))?;
        let session = self.binding.owner.session_id.as_str();
        match self.operation {
            Operation::Import {
                workspace,
                source,
                model,
            } => Ok(import_plan(&workspace, &source, &folder, session, model)
                .unwrap_or_else(Outcome::ImportRefused)),
            Operation::Load { reopen, previous } => {
                let bytes = match folder.read(path) {
                    Ok(bytes) => bytes,
                    Err(error) if error.kind() == io::ErrorKind::NotFound && !reopen => {
                        return Ok(Outcome::Absent);
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound && previous => {
                        return Ok(Outcome::ReopenPrevious(None));
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        return Err("The lead has not published a plan for this request.".into());
                    }
                    Err(error) if reopen && previous => {
                        return Ok(Outcome::ReopenPrevious(Some(format!(
                            "Cannot read the new draft: {error}"
                        ))));
                    }
                    Err(error) => return Err(format!("Cannot read the Hyper draft: {error}")),
                };
                let plan = match decode(&bytes, session) {
                    Ok(plan) => plan,
                    Err(error) if reopen && previous => {
                        return Ok(Outcome::ReopenPrevious(Some(error)));
                    }
                    Err(error) => return Err(error),
                };
                Ok(Outcome::Loaded {
                    plan,
                    source: Snapshot {
                        path: path.clone(),
                        revision: revision(&bytes),
                    },
                    reopen,
                })
            }
            Operation::LookAgain => {
                let plan = folder.read(path).ok().and_then(|bytes| {
                    let name = decode(&bytes, session).ok()?.name;
                    let revision = revision(&bytes);
                    Some(Outcome::Written { name, revision })
                });
                Ok(plan.unwrap_or(Outcome::Absent))
            }
            Operation::Save { source, plan } => {
                verify_source(&folder, &source)?;
                plan.validate()?;
                let bytes = encode(&plan, session)?;
                folder.keep(&source.path, &bytes).map(Outcome::Saved)
            }
            Operation::Approve { source, saved } => {
                let current = verify_source(&folder, &source)?;
                let bytes = if saved.path == source.path {
                    current
                } else {
                    folder
                        .read(&saved.path)
                        .map_err(|error| format!("Cannot read the saved draft: {error}"))?
                };
                if revision(&bytes) != saved.revision {
                    return Err(
                        "The saved plan changed on disk. Save a fresh revision before approval."
                            .into(),
                    );
                }
                decode(&bytes, session)?;
                folder.keep(&source.path, &bytes).map(Outcome::Approved)
            }
        }
    }
}

fn verify_source(folder: &Folder, source: &Snapshot) -> Result<Vec<u8>, String> {
    let bytes = folder
        .read(&source.path)
        .map_err(|error| format!("Cannot read the published plan: {error}"))?;
    if revision(&bytes) != source.revision {
        return Err("The lead published a different revision. Return to chat and use /hyper plan to review it.".into());
    }
    Ok(bytes)
}

fn import_plan(
    workspace: &Path,
    source: &Path,
    folder: &Folder,
    session: &str,
    model: Option<(String, String)>,
) -> Result<Outcome, String> {
    let bytes = folder.read_import(workspace, source)?;
    let text = String::from_utf8(bytes).map_err(|_| "The imported plan must be UTF-8.")?;
    let extension = source
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let markdown =
        extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown");
    let plan = if markdown {
        if text.trim().is_empty() {
            return Err("The Markdown plan is empty.".into());
        }
        let (model, provider) = model.unwrap_or_default();
        HivecodePlan {
            name: "imported-plan".into(),
            description: "Plan imported from Markdown".into(),
            check: None,
            nodes: vec![PlanNode {
                id: "assignment-1".into(),
                title: "Imported assignment".into(),
                prompt: text.clone(),
                expected_result: "Complete the work described in the plan.".into(),
                model,
                provider,
                effort: "medium".into(),
                depends_on: Vec::new(),
                toolsets: vec!["todo".into()],
            }],
        }
    } else if extension.eq_ignore_ascii_case("json") {
        let document: PlanDocument = serde_json::from_str(&text)
            .map_err(|_| "The file must contain a UTF-8 Hyper JSON plan.")?;
        if document
            .session_id
            .as_deref()
            .is_some_and(|owner| owner != session)
        {
            return Err("The imported Hyper draft belongs to another session.".into());
        }
        // Keep the notice on one line even when invalid input includes line breaks.
        document
            .plan
            .validate()
            .map_err(|_| "The imported Hyper plan has invalid assignments or dependencies.")?;
        document.plan
    } else {
        return Err("Choose a Markdown (.md or .markdown) or JSON (.json) plan file.".into());
    };
    let bytes = encode(&plan, session)?;
    if bytes.len() as u64 > MAX_BYTES {
        if markdown {
            return Ok(Outcome::MarkdownForLead(text));
        }
        return Err(
            "The session-bound JSON draft exceeds 1 MiB. Shorten the plan before importing it."
                .into(),
        );
    }
    let source = folder.keep(&folder.new_path(), &bytes)?;
    Ok(Outcome::Loaded {
        plan,
        source,
        reopen: markdown,
    })
}

fn encode(plan: &HivecodePlan, session: &str) -> Result<Vec<u8>, String> {
    let mut document = serde_json::to_value(plan).map_err(|error| error.to_string())?;
    document["session_id"] = Value::String(session.to_owned());
    let pretty = serde_json::to_vec_pretty(&document).map_err(|error| error.to_string())?;
    if pretty.len() as u64 > MAX_BYTES {
        serde_json::to_vec(&document).map_err(|error| error.to_string())
    } else {
        Ok(pretty)
    }
}

fn decode(bytes: &[u8], session: &str) -> Result<HivecodePlan, String> {
    let document: PlanDocument =
        serde_json::from_slice(bytes).map_err(|error| format!("Invalid Hyper draft: {error}"))?;
    if document.session_id.as_deref() != Some(session) {
        return Err("The published Hyper draft belongs to another session.".into());
    }
    document.plan.validate()?;
    Ok(document.plan)
}
