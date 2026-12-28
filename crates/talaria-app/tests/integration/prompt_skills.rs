//! A prompt that names a skill after its first word, from the list to the request that leaves;
//! and a setting that is opened from the slash list.

use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
use talaria_app::attachments::AttachmentEffect;
use talaria_app::sessions::OpenedSession;
use talaria_core::commands::outcome::ErrorView;
use talaria_core::commands::{CatalogResult, CatalogStatus, CommandCatalog, PaletteInput, RowKind};
use talaria_core::queue::{AdmissionId, QueueIntent};
use talaria_core::session::{Cell, Effect};
use talaria_core::settings::{ConfigSchemaView, FieldKind, FieldView, SettingsIndex};

struct Desk {
    state: AppState,
    /// What the last step asked for.
    effects: Vec<AppEffect>,
}

impl Desk {
    fn new(running: bool) -> Self {
        let mut desk = Self {
            state: AppState::new("prompt-skills"),
            effects: Vec::new(),
        };
        desk.open("s1", running, json!([]));
        let catalog: CatalogResult = serde_json::from_value(json!({
            "pairs": [["/review", "Reviews a change"], ["/outline", "Makes an outline"]],
            "skills": {
                "/review": {"usage": 0, "origin": "local"},
                "/outline": {"usage": 0, "origin": "local"}
            }
        }))
        .expect("catalogue");
        desk.state.commands.catalog = Some(CommandCatalog::from_result(&catalog));
        desk.state.commands.status = CatalogStatus::Ready;
        desk
    }

    fn open(&mut self, id: &str, running: bool, pending: Value) {
        let mut value: Value =
            serde_json::from_str(include_str!("../data/running_turn.json")).expect("snapshot");
        value["session_id"] = json!(id);
        value["stored_session_id"] = json!(format!("stored-{id}"));
        value["running"] = json!(running);
        value["pending"] = pending;
        let snapshot = serde_json::from_value(value).expect("contract snapshot");
        self.send(AppMessage::Opened {
            opened: OpenedSession::from_snapshot(snapshot),
            notice: None,
        });
    }

    /// Give the loop one message, and answer for the composer.
    fn send(&mut self, message: AppMessage) {
        self.effects = update(&mut self.state, message);
        let mut index = 0;
        while index < self.effects.len() {
            let answer = match &self.effects[index] {
                AppEffect::Attachment(AttachmentEffect::EditDraft { range, text }) => {
                    let mut draft = self.state.draft.clone();
                    draft.replace_range(range.clone(), text);
                    Some(AppMessage::DraftSynced {
                        caret: range.start + text.len(),
                        text: draft,
                    })
                }
                AppEffect::LoadDraft(text) | AppEffect::OfferDraft(text) => {
                    Some(AppMessage::DraftLoaded {
                        caret: text.len(),
                        text: text.clone(),
                    })
                }
                AppEffect::ClearSubmittedDraft(text) if *text == self.state.draft => {
                    Some(AppMessage::DraftSynced {
                        text: String::new(),
                        caret: 0,
                    })
                }
                _ => None,
            };
            if let Some(answer) = answer {
                let more = update(&mut self.state, answer);
                self.effects.extend(more);
            }
            index += 1;
        }
    }

    fn act(&mut self, action: UserAction) {
        self.send(AppMessage::ForegroundKey(action));
    }

    /// The composer holds `text` after one key.
    fn edit(&mut self, text: &str, caret: usize) {
        self.act(UserAction::DraftEdited {
            text: text.into(),
            caret,
            typed: true,
            recalled: false,
            now: Instant::now(),
        });
    }

    fn write(&mut self, text: &str) {
        for ch in text.chars() {
            let draft = format!("{}{ch}", self.state.draft);
            self.edit(&draft, draft.len());
        }
    }

    fn list(&mut self, input: PaletteInput) {
        self.act(UserAction::Palette(input));
    }

    /// Enter: the composer gives its text without the space at the end.
    fn enter(&mut self) {
        let text = self.state.draft.trim_end().to_owned();
        self.act(UserAction::Submit(text));
    }

    /// The request for skills that left: its number and its line.
    fn asked(&self) -> Option<(u64, String)> {
        self.effects.iter().find_map(|effect| match effect {
            AppEffect::LoadSkills { id, typed, .. } => Some((*id, typed.clone())),
            _ => None,
        })
    }

    fn answer(&mut self, result: Result<Value, ErrorView>) {
        let (id, _) = self.asked().expect("a request for skills");
        self.send(AppMessage::SkillsLoaded { id, result });
    }

    /// The prompts that left for Hermes.
    fn sent(&self) -> Vec<String> {
        self.effects
            .iter()
            .filter_map(|effect| match effect {
                AppEffect::Send(Effect::SendPrompt { text, .. })
                | AppEffect::Queue(
                    Effect::SendPrompt { text, .. }
                    | Effect::Steer { text, .. }
                    | Effect::ReplaceQueued { text, .. },
                ) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn said(&self) -> String {
        let mut said = String::new();
        for effect in &self.effects {
            if let AppEffect::CommitLines(lines) = effect {
                said.push_str(&lines.join("\n"));
                said.push('\n');
            }
        }
        said
    }

    fn last_prompt(&self) -> Option<String> {
        let opened = self.state.opened.as_ref().expect("a session");
        opened
            .state
            .cells()
            .iter()
            .rev()
            .find_map(|cell| match cell {
                Cell::User(cell) => Some(cell.text.clone()),
                _ => None,
            })
    }
}

fn message(prompt: &str) -> String {
    format!(
        "[IMPORTANT: The user has invoked the \"review\" skill, indicating they want you to follow its instructions. The full skill content is loaded below.]\n\n# Review\n\nThe user has provided the following instruction alongside the skill invocation: {prompt}"
    )
}

fn reply(prompt: &str) -> Result<Value, ErrorView> {
    Ok(json!({"type": "skill", "name": "review", "message": message(prompt), "display": "x"}))
}

fn refusal(reason: &str) -> Result<Value, ErrorView> {
    Err(ErrorView::Rpc {
        code: 4001,
        message: "no".into(),
        reason: Some(reason.into()),
        field: None,
        detail: None,
    })
}

/// A draft in which the name was chosen from the list.
fn chosen(desk: &mut Desk) {
    desk.write("look — with /rev");
    assert!(desk.state.palette.in_prompt());
    desk.list(PaletteInput::Accept);
    assert_eq!(desk.state.draft, "look — with /review ");
    assert!(!desk.state.palette.open);
}

const TYPED: &str = "look — with /review";

#[test]
fn a_chosen_name_is_sent_with_the_text_of_its_skill() {
    let mut desk = Desk::new(false);
    chosen(&mut desk);
    desk.enter();
    assert_eq!(
        desk.asked().expect("asked").1,
        format!("/review {TYPED}"),
        "the whole prompt goes behind the name"
    );
    assert!(desk.sent().is_empty(), "nothing leaves without the skill");
    assert!(desk.state.draft.is_empty());
    desk.answer(reply(TYPED));
    assert_eq!(desk.sent(), [message(TYPED)]);
    assert_eq!(desk.last_prompt().as_deref(), Some(TYPED));
}

#[test]
fn a_name_that_nobody_chose_is_plain_text() {
    // Typed by hand, with the list open when Enter comes.
    let mut desk = Desk::new(false);
    desk.write("look with /rev");
    assert!(desk.state.palette.in_prompt());
    desk.enter();
    assert_eq!(
        (desk.asked(), desk.sent()),
        (None, vec!["look with /rev".into()])
    );
    // Selected in the list, but not put in.
    let mut desk = Desk::new(false);
    desk.write("look with /rev");
    desk.list(PaletteInput::Next);
    desk.enter();
    assert_eq!(desk.sent(), ["look with /rev"]);
    // Chosen and then deleted.
    let mut desk = Desk::new(false);
    chosen(&mut desk);
    desk.edit("look — with ", "look — with ".len());
    desk.enter();
    assert_eq!(
        (desk.asked(), desk.sent()),
        (None, vec!["look — with".into()])
    );
}

#[test]
fn a_paste_opens_no_list_and_loads_nothing() {
    let mut desk = Desk::new(false);
    desk.write("a ");
    desk.act(UserAction::Paste {
        text: "with /rev".into(),
        draft: "a ".into(),
        caret: 2,
    });
    assert_eq!(desk.state.draft, "a with /rev");
    assert!(!desk.state.palette.open);
    desk.enter();
    assert_eq!(desk.sent(), ["a with /rev"]);
}

#[test]
fn a_refused_skill_brings_the_prompt_back_as_plain_text() {
    let mut desk = Desk::new(false);
    chosen(&mut desk);
    desk.enter();
    desk.answer(refusal("unsupported_command"));
    let said = desk.said();
    assert!(said.contains("does not know /review any more"), "{said}");

    let mut desk = Desk::new(false);
    chosen(&mut desk);
    desk.enter();
    desk.answer(refusal("command_unavailable"));
    assert!(desk.sent().is_empty());
    assert_eq!(desk.state.draft, TYPED);
    assert!(!desk.state.palette.open, "nobody typed it");
    let said = desk.said();
    assert!(said.contains("Nothing was sent"), "{said}");
    assert!(said.contains("may be empty or missing"), "{said}");
    desk.enter();
    assert_eq!((desk.asked(), desk.sent()), (None, vec![TYPED.into()]));
}

#[test]
fn without_an_answer_the_prompt_comes_back_with_its_skill() {
    let mut desk = Desk::new(false);
    chosen(&mut desk);
    desk.enter();
    desk.answer(Err(ErrorView::ConnectionLost));
    assert!(desk.sent().is_empty());
    assert_eq!(desk.state.draft, TYPED);
    assert!(desk.said().contains("connection to Hermes was lost"));
    desk.enter();
    desk.answer(reply(TYPED));
    assert_eq!(desk.sent(), [message(TYPED)]);
}

#[test]
fn an_answer_with_other_words_is_not_sent() {
    let mut desk = Desk::new(false);
    chosen(&mut desk);
    desk.enter();
    desk.answer(reply("look -- with /review"));
    assert!(desk.sent().is_empty());
    assert_eq!(desk.state.draft, TYPED);
}

#[test]
fn a_later_prompt_waits_for_the_one_before_it() {
    let mut desk = Desk::new(true);
    chosen(&mut desk);
    desk.enter();
    let (first, _) = desk.asked().expect("asked");
    desk.write("and then this");
    desk.enter();
    assert!(desk.sent().is_empty(), "it would overtake the first one");
    desk.send(AppMessage::SkillsLoaded {
        id: first,
        result: reply(TYPED),
    });
    assert_eq!(desk.sent(), [message(TYPED), "and then this".into()]);
}

#[test]
fn a_prompt_for_a_session_that_was_left_is_kept_for_it() {
    let mut desk = Desk::new(false);
    chosen(&mut desk);
    desk.enter();
    let (id, _) = desk.asked().expect("asked");
    desk.open("s2", false, json!([]));
    desk.send(AppMessage::SkillsLoaded {
        id,
        result: reply(TYPED),
    });
    assert!(desk.sent().is_empty());
    assert!(
        desk.state.draft.is_empty(),
        "it belongs to the other session"
    );
    assert!(desk.said().contains("not sent"), "{}", desk.said());
}

#[test]
fn send_now_and_steer_carry_the_skill_too() {
    for intent in [
        QueueIntent::SendDraftNow as fn(String) -> QueueIntent,
        QueueIntent::SteerText,
    ] {
        let mut desk = Desk::new(true);
        chosen(&mut desk);
        desk.act(UserAction::Queue(intent(TYPED.into())));
        assert!(desk.sent().is_empty());
        desk.answer(reply(TYPED));
        assert_eq!(desk.sent(), [message(TYPED)]);
    }
}

#[test]
fn a_queued_prompt_keeps_its_skill_until_its_name_is_deleted() {
    let desk = || {
        let mut desk = Desk::new(true);
        let row = json!([{
            "admission_id": "a", "input_id": "one", "text": message(TYPED),
            "ref": {"profile_id": "fixture", "session_id": "s1"}, "authority_epoch": 1,
            "execution_generation": null, "sequence": 1, "status": "queued", "outcome": null,
            "steering": false, "controls": ["replace", "steer"]
        }]);
        desk.open("s1", true, row);
        let queue = &mut desk.state.opened.as_mut().expect("open").state.queue;
        queue.selection = Some(AdmissionId("a".into()));
        desk.act(UserAction::Queue(QueueIntent::BeginEdit));
        // The composer reports the text that it was given.
        desk.edit(TYPED, TYPED.len());
        assert!(!desk.state.palette.open, "nobody typed it");
        desk
    };
    let save = |desk: &mut Desk, text: &str| {
        desk.act(UserAction::Queue(QueueIntent::SaveEdit(text.into())));
    };
    let mut same = desk();
    save(&mut same, TYPED);
    assert_eq!((same.asked(), same.sent()), (None, vec![]), "unchanged");

    let mut more = desk();
    let text = format!("{TYPED} again");
    more.edit(&text, text.len());
    save(&mut more, &text);
    more.answer(reply(&text));
    assert_eq!(more.sent(), [message(&text)]);

    let mut plain = desk();
    plain.edit("look — with ", "look — with ".len());
    save(&mut plain, "look — with");
    assert_eq!(
        (plain.asked(), plain.sent()),
        (None, vec!["look — with".into()])
    );
}

fn index() -> Arc<SettingsIndex> {
    let field = |key: &str, category: &str| FieldView {
        key: key.into(),
        kind: FieldKind::String,
        description: format!("The {key} of Hermes"),
        category: category.into(),
        options: None,
        searchable: false,
        clearable: false,
    };
    Arc::new(SettingsIndex::new(ConfigSchemaView {
        fields: vec![
            field("model", "general"),
            field("dashboard.theme", "dashboard"),
        ],
        category_order: vec!["general".into(), "dashboard".into()],
    }))
}

#[test]
fn a_setting_opens_from_the_slash_list_after_going_down_to_it() {
    let mut desk = Desk::new(false);
    let mut reads = Vec::new();
    for text in ["/", "/t", "/th", "/the", "/them", "/theme"] {
        desk.edit(text, text.len());
        reads.extend(desk.effects.iter().filter_map(|effect| match effect {
            AppEffect::ReadSettings { request, .. } => Some(*request),
            _ => None,
        }));
    }
    assert_eq!(reads.len(), 1, "once for the word");
    desk.send(AppMessage::SettingsRead {
        request: reads[0] + 7,
        index: Some(index()),
    });
    assert!(
        !desk
            .state
            .palette
            .rows
            .iter()
            .any(|row| row.kind == RowKind::Setting)
    );
    desk.send(AppMessage::SettingsRead {
        request: reads[0],
        index: Some(index()),
    });
    let first = desk.state.palette.selected_row().expect("a row");
    assert_eq!(
        (first.kind, first.name.as_str()),
        (RowKind::Command, "/theme")
    );
    while desk.state.palette.selected_row().expect("a row").kind != RowKind::Setting {
        desk.list(PaletteInput::Next);
    }
    desk.enter();
    assert!(desk.state.draft.is_empty());
    assert!(!desk.state.palette.open);
    assert!(desk.sent().is_empty());
    let settings = desk.state.view().settings.expect("/config is open");
    assert_eq!(settings.filter, "", "one Esc goes back to the conversation");
    assert!(
        desk.effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::Settings { .. }))
    );
}
