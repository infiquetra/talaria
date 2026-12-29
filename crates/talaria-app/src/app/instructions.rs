//! The page of `/instructions`: whom it belongs to, and the way of its requests to Hermes, to the
//! disk and to the editor.

use talaria_core::instructions::{
    Edited, InstructionsEffect, InstructionsInput, InstructionsView, Place,
};

use crate::instructions::{Folders, check, hermes_folder, read};

use super::{
    AppEffect, AppMessage, AppState, Executor, Screen, SessionService, UserAction, notice_lines,
    recording_in_the_way,
};

/// The open page. Each opening goes on with the numbers of the last one, so an answer for a
/// closed page reaches no other.
#[derive(Default)]
pub(crate) struct Page {
    view: Option<InstructionsView>,
    next: u64,
}

impl Page {
    pub(super) fn view(&self) -> Option<&InstructionsView> {
        self.view.as_ref()
    }

    fn close(&mut self) {
        if let Some(view) = self.view.take() {
            self.next = view.generation().wrapping_add(1);
        }
    }
}

/// Where the files of the session are. The disk of this computer has none of a remote gateway.
fn place(state: &AppState) -> Place {
    if state.chosen_remote().is_none() && state.remote_target.is_none() && !state.remote_gateway {
        Place::Here
    } else {
        Place::Remote
    }
}

fn session(state: &AppState) -> Option<&str> {
    let opened = state.opened.as_ref().filter(|_| !state.session_gone);
    opened.map(|opened| opened.session_id.as_str())
}

pub(super) fn open(state: &mut AppState) -> Vec<AppEffect> {
    let Some(session) = session(state).map(str::to_owned) else {
        return vec![notice_lines("No session is open.")];
    };
    let place = place(state);
    state.instructions.close();
    let (view, effect) = InstructionsView::open(&session, place, state.instructions.next);
    state.instructions.view = Some(view);
    vec![AppEffect::Instructions(effect), AppEffect::Redraw]
}

pub(super) fn input(state: &mut AppState, input: InstructionsInput) -> Vec<AppEffect> {
    let Some(view) = state.instructions.view.as_mut() else {
        return Vec::new();
    };
    let mut effects = Vec::new();
    for effect in view.update(input) {
        if effect == InstructionsEffect::Close {
            state.instructions.close();
        } else {
            effects.push(AppEffect::Instructions(effect));
        }
    }
    effects.push(AppEffect::Redraw);
    effects
}

/// The page is about one session. Another one in front of the person closes it.
pub(super) fn close_stale(state: &mut AppState) -> Option<&'static str> {
    let view = state.instructions.view.as_ref()?;
    if session(state) == Some(view.session_id()) {
        return None;
    }
    state.instructions.close();
    Some("The list of instruction files was closed, because its session is no longer open.")
}

fn folders(state: &AppState) -> Folders {
    Folders {
        session: state.folder.cwd.as_ref().map(Into::into),
        home: state.home.clone(),
        hermes: hermes_folder(&state.hermes_home, &state.profile),
        place: place(state),
    }
}

pub(super) fn run<S: Screen>(
    effect: InstructionsEffect,
    state: &AppState,
    executor: &Executor,
    screen: &mut S,
) {
    let answer = |input| AppMessage::User(UserAction::Instructions(input));
    match effect {
        InstructionsEffect::Read { generation } => {
            let service = state.service.as_ref();
            let client = service.and_then(SessionService::client).cloned();
            let session = session(state).unwrap_or_default().to_owned();
            let folders = folders(state);
            executor.send_later(async move {
                let result = match client {
                    Some(client) => read(client, &session, folders).await,
                    None => Err("Talaria is not connected to Hermes.".to_owned()),
                };
                answer(InstructionsInput::Read { generation, result })
            });
        }
        InstructionsEffect::Check { generation, choice } => {
            let folders = folders(state);
            executor.send_later(async move {
                let looked = tokio::task::spawn_blocking(move || check(&choice, &folders)).await;
                let verdict = looked.unwrap_or_else(|_| {
                    talaria_core::instructions::Verdict::Refuse(
                        "The file could not be looked at.".to_owned(),
                    )
                });
                answer(InstructionsInput::Checked {
                    generation,
                    verdict,
                })
            });
        }
        InstructionsEffect::Edit { generation, target } => {
            let failed = match recording_in_the_way(state) {
                Some(said) => Some(said),
                None => screen.edit_instructions(generation, target),
            };
            if let Some(said) = failed {
                let result = Edited::Failed(said);
                let _ = executor
                    .sender
                    .send(answer(InstructionsInput::Edited { generation, result }));
            }
        }
        // The page is closed where its keys are read.
        InstructionsEffect::Close => {}
    }
}
