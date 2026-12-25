//! Session-bound Hyper draft handoffs and the exact bytes approved by the operator.
mod editor;
mod graph;
#[cfg(test)]
mod tests;

pub use editor::{
    BatchScope, Checklist, ChecklistRow, Confirmation, Decision, Editor, EditorHandoff,
    EffortSelector, Field, TOOLSETS,
};
pub use graph::PlanGraph;

use hermes_client::{CallOptions, Client};
use hermes_contract::{
    methods::legacy::model_options,
    schemas::{ModelOptionsParams, ModelOptionsResult},
};
use rustix::fs::{Mode as FileMode, OFlags, open, openat};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use talaria_core::{
    directory::rows::RowKey,
    hivecode::with_plan_instruction,
    models::{Catalog, DisplayZone},
};
use talaria_workflow::hivecode_plan::{HivecodePlan, PlanDocument, PlanNode, revision};
use talaria_workflow::staffing::{PriceBook, StaffingTable};

use crate::{
    app::{InputCode, InputKey},
    hivecode::{Action, HivecodeService},
    profiles_editor::RawEdit,
};

/// The largest plan file, and the largest text the external editor may return.
pub const MAX_BYTES: u64 = 1024 * 1024;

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
    review: Option<Review>,
    busy: bool,
    approved: Option<String>,
    rejected: bool,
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

#[derive(Clone)]
struct Snapshot {
    path: PathBuf,
    revision: String,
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
    routes: Option<Routes>,
}

/// What a loaded draft learns about its profile's routes. It stays with that draft: profiles
/// list different providers, so a catalogue is never shared between drafts.
struct Routes {
    prices: PriceBook,
    /// `None` when the gateway did not answer in time.
    catalog: Option<Catalog>,
    staffing: Option<StaffingTable>,
    zone: DisplayZone,
}

enum Outcome {
    Loaded {
        plan: HivecodePlan,
        source: Snapshot,
        reopen: bool,
    },
    Absent,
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
        open_dir(&dir)?;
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
                    path: dir.join(format!(
                        "{}.plan.json",
                        crate::commands::fresh_submission_id()
                    )),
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
        let path = dir.join(format!(
            "{}.plan.json",
            crate::commands::fresh_submission_id()
        ));
        let revision_request = self.is_revision(owner);
        let mut previous = self
            .drafts
            .remove(owner)
            .and_then(|draft| draft.review)
            .filter(|_| revision_request);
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
        self.drafts.insert(
            owner.clone(),
            Draft::new(
                Binding {
                    owner: owner.clone(),
                    path,
                },
                previous,
            ),
        );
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
        draft.submission_id = None;
        if !completed {
            draft.rejected = true;
            return Reply::None;
        }
        self.load(owner, false)
    }

    pub(crate) fn load(&mut self, owner: &RowKey, reopen: bool) -> Reply {
        let Some(draft) = self
            .drafts
            .get_mut(owner)
            .filter(|draft| draft.approved.is_none())
        else {
            return if reopen {
                Reply::Notice("This session has no Hyper plan to open.".into())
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
                previous: draft.review.is_some(),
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
        };
        review.editor.status = None;
        draft.start(operation, self.staffing.clone())
    }

    /// A bare yes approves the revision Talaria showed in chat.
    pub(crate) fn chat_approval(
        &mut self,
        owner: &RowKey,
        text: &str,
        ready: bool,
    ) -> Option<Reply> {
        if !text
            .trim()
            .trim_end_matches(['.', '!'])
            .eq_ignore_ascii_case("yes")
        {
            return None;
        }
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
        let operation = review.approval();
        Some(draft.start(operation, self.staffing.clone()))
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
                    draft.approved = None;
                    draft.rejected = false;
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
            Ok(Outcome::Approved(saved)) if current => Reply::Approve {
                path: saved.path,
                digest: saved.revision,
            },
            Ok(Outcome::Approved(_)) => Reply::None,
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
        } else {
            "Type yes to approve this revision or describe changes to revise it. Use /hyper plan to inspect the full prompts and expected results."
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
        lines.extend([saved, hint.to_owned()]);
        Reply::Chat(lines)
    }
}

impl Draft {
    fn new(binding: Binding, review: Option<Review>) -> Self {
        Self {
            binding,
            submission_id: None,
            review,
            busy: false,
            approved: None,
            rejected: false,
        }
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

/// Ask the gateway for the draft's profile catalogue. The request stays bound to the profile
/// and the session, so estimates are priced where the plan will run. `explicit_only` and
/// `include_unconfigured` match the model picker, which lets the Route picker show the same
/// providers; the larger reply still has to arrive inside the two seconds a load waits.
async fn load_catalog(client: Option<&Client>, owner: &RowKey) -> Option<ModelOptionsResult> {
    let params = ModelOptionsParams {
        explicit_only: true,
        include_unconfigured: true,
        profile: Some(owner.profile.clone()),
        session_id: Some(owner.session_id.clone()),
        ..Default::default()
    };
    let options = CallOptions {
        timeout: Some(Duration::from_secs(2)),
    };
    client?
        .call_with::<model_options::Marker>(params, options)
        .await
        .ok()
}

fn catalog_prices(profile: &str, catalog: Option<ModelOptionsResult>) -> PriceBook {
    let mut prices = serde_json::Map::new();
    for provider in catalog.into_iter().flat_map(|result| result.providers) {
        let Some(rates) = provider.pricing else {
            continue;
        };
        let mut models = serde_json::Map::new();
        for (model, rate) in rates {
            let (input, output) = if rate.free {
                ("free", "free")
            } else {
                (rate.input.as_str(), rate.output.as_str())
            };
            models.insert(
                model,
                serde_json::json!({ "input": input, "output": output }),
            );
        }
        prices.insert(provider.slug, Value::Object(models));
    }
    PriceBook::from_snapshot(&serde_json::json!({"profile": profile, "prices": prices}))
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
            let catalog = load_catalog(client.as_ref(), &binding.owner).await;
            // Both reads block, so they run off the event loop. A missing or unreadable
            // staffing table means no tier presets, never a failed load.
            let (staffing, zone) = tokio::task::spawn_blocking(move || {
                let table = staffing
                    .and_then(|path| StaffingTable::load(&path).ok())
                    .filter(|table| !table.tiers.is_empty());
                (table, crate::config::model_display_zone())
            })
            .await
            .unwrap_or((None, DisplayZone { minutes_east: 0 }));
            Some(Routes {
                catalog: catalog.as_ref().map(Catalog::from_result),
                prices: catalog_prices(&binding.owner.profile, catalog),
                staffing,
                zone,
            })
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
        let dir = open_dir(parent)
            .map_err(|error| format!("Cannot open the Hyper draft folder: {error}"))?;
        let read = |path: &Path| read_bytes(&dir, path);
        let session = self.binding.owner.session_id.as_str();
        match self.operation {
            Operation::Import {
                workspace,
                source,
                model,
            } => Ok(
                import_plan(&workspace, &source, &dir, parent, session, model)
                    .unwrap_or_else(Outcome::ImportRefused),
            ),
            Operation::Load { reopen, previous } => {
                let bytes = match read(path) {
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
            Operation::Save { source, plan } => {
                verify_source(&dir, &source)?;
                plan.validate()?;
                let bytes = encode(&plan, session)?;
                snapshot(&dir, &source.path, &bytes).map(Outcome::Saved)
            }
            Operation::Approve { source, saved } => {
                let current = verify_source(&dir, &source)?;
                let bytes = if saved.path == source.path {
                    current
                } else {
                    read(&saved.path)
                        .map_err(|error| format!("Cannot read the saved draft: {error}"))?
                };
                if revision(&bytes) != saved.revision {
                    return Err(
                        "The saved plan changed on disk. Save a fresh revision before approval."
                            .into(),
                    );
                }
                decode(&bytes, session)?;
                snapshot(&dir, &source.path, &bytes).map(Outcome::Approved)
            }
        }
    }
}

fn verify_source(dir: &File, source: &Snapshot) -> Result<Vec<u8>, String> {
    let bytes = read_bytes(dir, &source.path)
        .map_err(|error| format!("Cannot read the published plan: {error}"))?;
    if revision(&bytes) != source.revision {
        return Err("The lead published a different revision. Return to chat and use /hyper plan to review it.".into());
    }
    Ok(bytes)
}

/// Walk the untrusted suffix using held directory descriptors. A rename or a symlink
/// at any level cannot redirect the next open outside the selected root.
fn import_plan(
    workspace: &Path,
    source: &Path,
    drafts: &File,
    drafts_path: &Path,
    session: &str,
    model: Option<(String, String)>,
) -> Result<Outcome, String> {
    let absolute = workspace.join(source);
    let (root, relative) = if let Ok(relative) = absolute.strip_prefix(drafts_path) {
        (drafts.try_clone(), relative)
    } else if workspace.is_absolute()
        && let Ok(relative) = absolute.strip_prefix(workspace)
    {
        (open_dir(workspace), relative)
    } else {
        return Err("Choose a plan inside the workspace or the Hyper drafts folder.".into());
    };
    let mut directory = root.map_err(|error| format!("Cannot open the plan folder: {error}"))?;
    let mut components = relative.components();
    let Some(Component::Normal(name)) = components.next_back() else {
        return Err("Choose a regular Markdown or JSON plan file.".into());
    };
    for component in components {
        let Component::Normal(name) = component else {
            return Err("The plan path must stay inside its workspace or drafts folder.".into());
        };
        directory = File::from(
            openat(&directory, name, DIRECTORY_FLAGS, FileMode::empty())
                .map_err(|error| format!("Cannot open a folder in the plan path: {error}"))?,
        );
    }
    let name = Path::new(name);
    let bytes = read_bytes(&directory, name)
        .map_err(|error| format!("Cannot read the Hyper plan: {error}"))?;
    let text = String::from_utf8(bytes).map_err(|_| "The imported plan must be UTF-8.")?;
    let extension = name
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
    let target = drafts_path.join(format!(
        "{}.plan.json",
        crate::commands::fresh_submission_id()
    ));
    let source = snapshot(drafts, &target, &bytes)?;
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

const DIRECTORY_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

fn open_dir(path: &Path) -> io::Result<File> {
    Ok(open(path, DIRECTORY_FLAGS, FileMode::empty()).map(File::from)?)
}

fn read_bytes(dir: &File, path: &Path) -> io::Result<Vec<u8>> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("missing draft file name"))?;
    let file = File::from(openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        FileMode::empty(),
    )?);
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(io::Error::other(
            "expected a regular plan file of at most 1 MiB",
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("the plan exceeds 1 MiB"));
    }
    Ok(bytes)
}

fn snapshot(dir: &File, source: &Path, bytes: &[u8]) -> Result<Snapshot, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("The plan exceeds 1 MiB.".into());
    }
    let revision = revision(bytes);
    let name = source
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|name| name.strip_suffix(".plan.json"))
        .ok_or("Invalid Hyper draft file name.")?;
    let path = source.with_file_name(format!("{name}.{revision}.plan.json"));
    let write = || -> io::Result<()> {
        let parent = source
            .parent()
            .ok_or_else(|| io::Error::other("missing draft folder"))?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(bytes)?;
        file.as_file().sync_all()?;
        match file.persist_noclobber(&path) {
            Ok(_) => Ok(()),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error.error),
        }
    };
    write().map_err(|error| format!("Cannot save the Hyper plan: {error}"))?;
    if read_bytes(dir, &path).map_err(|error| format!("Cannot verify the saved plan: {error}"))?
        != bytes
    {
        return Err(
            "The revision file already contains different bytes. Ask for a new draft in chat."
                .into(),
        );
    }
    Ok(Snapshot { path, revision })
}
