//! The page of `/hooks` and the way of its requests to Hermes.

use talaria_core::hooks::{Answer, HooksEffect, HooksInput, HooksState, Outcome};
use talaria_core::this_computer::OnlyHere;

use crate::hooks::{change, connect, read};

use super::{AppEffect, AppMessage, AppState, Executor, UserAction, not_here, notice_lines};

pub(super) fn view(state: &AppState) -> Option<&HooksState> {
    Some(&*state.hooks).filter(|page| page.is_open())
}

#[inline(never)]
pub(super) fn open(state: &mut AppState) -> Vec<AppEffect> {
    if let Some(effects) = not_here(state, OnlyHere::Hooks) {
        return effects;
    }
    let effects = state.hooks.open(&state.profile);
    drawn(effects)
}

#[inline(never)]
pub(super) fn input(state: &mut AppState, input: HooksInput) -> Vec<AppEffect> {
    let effects = state.hooks.update(input);
    drawn(effects)
}

fn drawn(effects: Vec<HooksEffect>) -> Vec<AppEffect> {
    let effects = effects.into_iter().map(|effect| match effect {
        HooksEffect::Notice(said) => notice_lines(&said),
        effect => AppEffect::Hooks(Box::new(effect)),
    });
    effects.chain([AppEffect::Redraw]).collect()
}

/// The page is about one profile of the Hermes on this computer. Another one closes it.
pub(super) fn close_stale(state: &mut AppState) -> Option<&'static str> {
    let page = view(state)?;
    if page.profile() == state.profile && state.only_here(OnlyHere::Hooks).is_none() {
        return None;
    }
    state.hooks.close();
    Some(
        "The page of shell hooks was closed, because another profile or another Hermes is open now.",
    )
}

#[inline(never)]
pub(super) fn run(effect: HooksEffect, state: &AppState, executor: &Executor) {
    let local = state.local_hermes();
    let answer = |input| AppMessage::User(UserAction::Hooks(Box::new(input)));
    match effect {
        HooksEffect::Read {
            generation,
            profile,
        } => executor.send_later(async move {
            let result = match connect(&local, &profile).await {
                Ok(rest) => read(&rest, &profile).await,
                Err(said) => Err(said),
            };
            answer(HooksInput::Read { generation, result })
        }),
        HooksEffect::Change {
            generation,
            profile,
            change: wanted,
            basis,
        } => executor.send_later(async move {
            let answered = match connect(&local, &profile).await {
                Ok(rest) => change(&rest, &profile, &wanted, &basis).await,
                Err(said) => Answer {
                    outcome: Outcome::NotSent(said.clone()),
                    list: Err(said),
                },
            };
            answer(HooksInput::Answered {
                generation,
                answer: answered,
            })
        }),
        // Told where the page makes it.
        HooksEffect::Notice(_) => {}
    }
}
