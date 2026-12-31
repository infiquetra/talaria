mod accounts;
mod endpoints;
mod keys;
mod model;
pub mod sign_in_watch;
pub mod text;
pub use model::*;

use crate::this_computer::OnlyHere;
use std::collections::HashMap;
use std::time::Instant;

/// One proposed assignment in the branch review confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpinionReviewer {
    pub lens: &'static str,
    pub provider: String,
    pub model: String,
}

// Show the exact route without whitespace, control characters or invisible formatting.
fn opinion_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_graphic())
}

fn opinion_provider(slug: &str) -> bool {
    opinion_id(slug)
        && !["auto", "main", "unknown"]
            .iter()
            .any(|name| slug.eq_ignore_ascii_case(name))
}

/// Select explicitly authenticated alternatives in catalogue order, reusing a
/// provider only after each eligible provider has one assignment.
pub fn second_opinion_reviewers(
    options: &hermes_contract::schemas::ModelOptionsResult,
) -> Result<[OpinionReviewer; 3], &'static str> {
    const UNKNOWN: &str = "/second-opinion could not verify the active provider.";
    const LENSES: [&str; 3] = ["correctness", "security", "simplicity"];
    if !opinion_provider(&options.provider) {
        return Err(UNKNOWN);
    }

    // Index the entire reply before selecting. A later row can contradict an
    // earlier row's authentication or identify its slug as another route's alias.
    let mut routes = HashMap::new();
    for row in &options.providers {
        for name in std::iter::once(&row.slug).chain(row.aliases.iter().flatten()) {
            routes
                .entry(name.trim().to_ascii_lowercase())
                .and_modify(|route| {
                    if *route != Some(row) {
                        *route = None;
                    }
                })
                .or_insert(Some(row));
        }
    }
    let active = match routes.get(&options.provider.to_ascii_lowercase()).copied() {
        Some(None) => return Err(UNKNOWN),
        Some(Some(row)) => &row.slug,
        None => &options.provider,
    };
    if !opinion_provider(active)
        || options.providers.iter().any(|row| {
            row.is_current
                .is_some_and(|current| current != row.slug.eq_ignore_ascii_case(active))
        })
    {
        return Err(UNKNOWN);
    }

    let mut alternatives = Vec::new();
    for row in &options.providers {
        if !opinion_provider(&row.slug)
            || row.slug.eq_ignore_ascii_case(active)
            || row.authenticated != Some(true)
            || routes
                .remove(&row.slug.to_ascii_lowercase())
                .flatten()
                .is_none()
        {
            continue;
        }
        let unavailable = row.unavailable_models.as_deref().unwrap_or_default();
        if let Some(model) = row
            .models
            .iter()
            .find(|id| id.len() <= 256 && opinion_id(id) && !unavailable.contains(id))
        {
            alternatives.push((&row.slug, model));
            if alternatives.len() == LENSES.len() {
                break;
            }
        }
    }
    if alternatives.is_empty() {
        return Err(
            "/second-opinion found no other authenticated provider with an available model.",
        );
    }
    Ok(std::array::from_fn(|index| {
        let (provider, model) = alternatives[index % alternatives.len()];
        OpinionReviewer {
            lens: LENSES[index],
            provider: provider.clone(),
            model: model.clone(),
        }
    }))
}

pub fn parse_providers_args(args: &str) -> Result<OpenTarget, &'static str> {
    match args.trim().to_ascii_lowercase().as_str() {
        "" => Ok(OpenTarget::Tab(ProvidersTab::All)),
        "keys" => Ok(OpenTarget::Tab(ProvidersTab::Keys)),
        "accounts" => Ok(OpenTarget::Tab(ProvidersTab::Accounts)),
        "endpoints" => Ok(OpenTarget::Tab(ProvidersTab::Endpoints)),
        _ => Err(text::USAGE),
    }
}
pub fn update(
    state: &mut ProvidersState,
    input: ProvidersInput,
    now: Instant,
) -> Vec<ProvidersEffect> {
    let mut effects = Vec::new();
    let completed = match &input {
        ProvidersInput::EnvLoaded(result) => Some((0, result.is_ok())),
        ProvidersInput::OptionsLoaded(result) => Some((1, result.is_ok())),
        ProvidersInput::OauthLoaded(result) => Some((2, result.is_ok())),
        ProvidersInput::EndpointsLoaded(result) => Some((3, result.is_ok())),
        _ => None,
    };
    let readback = match (&input, &state.busy) {
        (
            ProvidersInput::KeySaved(Err(Failure::Unknown | Failure::BadReply)),
            Some(Busy::SaveKey(_)),
        ) => Some(vec![0, 1]),
        (
            ProvidersInput::Disconnected(Err(Failure::Unknown | Failure::BadReply)),
            Some(Busy::Disconnect(_)),
        )
        | (
            ProvidersInput::SignedOut(Err(Failure::Unknown | Failure::BadReply)),
            Some(Busy::SignOut(_)),
        ) => Some(vec![0, 1, 2, 3]),
        (
            ProvidersInput::EndpointSaved(Err(Failure::Unknown | Failure::BadReply)),
            Some(Busy::SaveEndpoint(_)),
        )
        | (
            ProvidersInput::EndpointDeleted(Err(Failure::Unknown | Failure::BadReply)),
            Some(Busy::DeleteEndpoint(_)),
        ) => Some(vec![3]),
        _ => None,
    };
    let starting_readback = readback.is_some();
    if let Some(readback) = readback {
        state.uncertain = true;
        state.readback = if state.remote.is_some() {
            vec![OPTIONS]
        } else {
            readback
        };
    }
    match input {
        ProvidersInput::Open {
            target,
            profile_name,
            connected,
        } => {
            if state.card.is_some() {
                close_card(state, &mut effects);
            }
            state.open = true;
            state.profile = profile_name;
            state.connected = connected;
            state.filter.clear();
            state.selected = 0;
            state.all_selected = None;
            state.details_open = false;
            state.details_scroll = 0;
            state.notice = None;
            match target {
                OpenTarget::Tab(tab) => {
                    state.tab = tab;
                    state.target = None
                }
                OpenTarget::Provider { slug } => {
                    state.tab = ProvidersTab::All;
                    state.target = Some(slug)
                }
            }
            for entry in &mut state.loads {
                entry.done = false;
                entry.error = None
            }
            if state.target.is_some() {
                load(state, 0, &mut effects);
                load(state, 1, &mut effects);
                load(state, 2, &mut effects);
                load(state, 3, &mut effects);
            } else {
                match state.tab {
                    ProvidersTab::All => load_all(state, &mut effects),
                    ProvidersTab::Keys => {
                        load(state, 0, &mut effects);
                        load(state, 1, &mut effects);
                    }
                    ProvidersTab::Accounts => load(state, 2, &mut effects),
                    ProvidersTab::Endpoints => load(state, 3, &mut effects),
                }
            }
            for index in state.readback.clone() {
                if !state.loads[index].running {
                    load(state, index, &mut effects);
                }
            }
        }
        ProvidersInput::Close => close(state, &mut effects),
        ProvidersInput::Key(key) if state.open => key_input(state, key, now, &mut effects),
        ProvidersInput::Connection { connected } => {
            let was = state.connected;
            if was && !connected {
                let mut snapshot = state.clone();
                snapshot.tab = ProvidersTab::All;
                snapshot.filter.clear();
                for row in browse::view(&snapshot).rows {
                    if let (Some(browse::BrowseKey::Provider(slug)), Some(status)) =
                        (row.key, row.status)
                    {
                        state
                            .known_statuses
                            .insert((state.profile.clone(), slug), status);
                    }
                }
            }
            state.connected = connected;
            if connected && !was {
                load_all(state, &mut effects)
            }
        }
        ProvidersInput::Tick => accounts::tick(state, now, &mut effects),
        ProvidersInput::OpenFailed => {
            state.notice = Some("Could not open a browser. Copy the link instead.".into())
        }
        ProvidersInput::SecretEdited { empty } if state.busy.is_none() => match &mut state.card {
            Some(Card::Key(card)) => {
                card.empty = empty;
                card.unchecked = false;
                card.message = None
            }
            Some(Card::Form(form)) if form.field == 2 => endpoints::secret(form, empty),
            _ => {}
        },
        ProvidersInput::SecretCleared if state.busy.is_none() => {
            match &mut state.card {
                Some(Card::Key(card)) => {
                    card.empty = true;
                    card.unchecked = false;
                    card.message = Some(if card.row.is_set {
                        "Entry cleared. Paste a new key to replace the saved one.".into()
                    } else {
                        "Entry cleared.".into()
                    });
                }
                Some(Card::Form(form)) if form.field == 2 => endpoints::secret(form, true),
                _ => {}
            }
            effects.push(ProvidersEffect::ForgetSecret)
        }
        ProvidersInput::SecretSubmitted => {
            if matches!(state.card, Some(Card::Form(_))) {
                if state.busy.is_none() {
                    if let Some(Card::Form(form)) = &mut state.card {
                        endpoints::edit(form, ProvidersKey::Enter)
                    }
                } else {
                    state.notice = Some("Waiting for Hermes.".into())
                }
            } else {
                if let Some(Card::Key(card)) = &mut state.card {
                    card.empty = false;
                }
                keys::submit(state, &mut effects)
            }
        }
        ProvidersInput::EnvLoaded(result) => {
            let marked = state.selected;
            let error = result.as_ref().err().cloned();
            if let Ok(rows) = result {
                state.env = rows
                    .into_iter()
                    .map(|mut row| {
                        row.tail = row.tail.as_deref().and_then(keys::tail);
                        row
                    })
                    .collect();
                keys::rebuild(state)
            }
            keep_marked(state, ProvidersTab::Keys, marked);
            loaded(state, 0, error, &mut effects)
        }
        ProvidersInput::OptionsLoaded(result) => {
            let error = result.as_ref().err().cloned();
            if let Ok(options) = result {
                state.options = Some(options)
            }
            loaded(state, 1, error, &mut effects)
        }
        ProvidersInput::OauthLoaded(result) => {
            let marked = state.selected;
            let error = result.as_ref().err().cloned();
            if let Ok(accounts) = result {
                let selected = state.accounts.get(state.selected).map(|a| a.id.clone());
                state.accounts = accounts;
                if let Some(index) =
                    selected.and_then(|s| state.accounts.iter().position(|a| a.id == s))
                {
                    state.selected = index
                } else {
                    state.selected = state.selected.min(state.accounts.len().saturating_sub(1));
                }
            }
            keep_marked(state, ProvidersTab::Accounts, marked);
            loaded(state, 2, error, &mut effects)
        }
        ProvidersInput::EndpointsLoaded(result) => {
            let marked = state.selected;
            let error = result.as_ref().err().cloned();
            if let Ok(list) = result {
                let selected = state
                    .selected
                    .checked_sub(1)
                    .and_then(|i| state.endpoints.endpoints.get(i))
                    .map(|e| e.id.clone());
                state.endpoints = list;
                if let Some(index) =
                    selected.and_then(|s| state.endpoints.endpoints.iter().position(|e| e.id == s))
                {
                    state.selected = index + 1
                } else {
                    state.selected = state.selected.min(state.endpoints.endpoints.len());
                }
            }
            keep_marked(state, ProvidersTab::Endpoints, marked);
            loaded(state, 3, error, &mut effects)
        }
        ProvidersInput::KeyChecked(result) => keys::checked(state, result, &mut effects),
        ProvidersInput::KeySaved(result) => keys::saved(state, result, &mut effects),
        ProvidersInput::Disconnected(result) => keys::disconnected(state, result, &mut effects),
        ProvidersInput::SignInStarted { attempt, result } => {
            accounts::started(state, attempt, result, now, &mut effects)
        }
        ProvidersInput::SignInPolled { session_id, result } => {
            accounts::polled(state, session_id, result, now, &mut effects)
        }
        ProvidersInput::SignedOut(result) => accounts::signed_out(state, result, &mut effects),
        ProvidersInput::EndpointChecked(result) => endpoints::checked(state, result),
        ProvidersInput::EndpointSaved(result) => {
            endpoints::saved(state, result, false, &mut effects)
        }
        ProvidersInput::EndpointDeleted(result) => {
            endpoints::saved(state, result, true, &mut effects)
        }
        _ => {}
    }
    target(state, &mut effects);
    if starting_readback {
        // Wait for overlapping old reads, then a final fresh read, before allowing another write.
        for index in state.readback.clone() {
            let effect = load_effect(index);
            if !effects.contains(&effect) {
                let load = &mut state.loads[index];
                if load.running {
                    load.overlapping = load.overlapping.saturating_add(1);
                    load.again = true;
                } else {
                    load.running = true;
                }
                effects.push(effect);
            }
        }
    }
    if state.uncertain
        && let Some((index, true)) = completed
    {
        if !state.loads[index].running {
            state.readback.retain(|i| *i != index);
        }
        if state.readback.is_empty() {
            state.uncertain = false;
        }
    }
    effects
}
/// The load of the providers and their models. The other three need the dashboard routes.
const OPTIONS: usize = 1;

fn load(state: &mut ProvidersState, index: usize, effects: &mut Vec<ProvidersEffect>) {
    let load = &mut state.loads[index];
    if state.remote.is_some() && index != OPTIONS {
        // There is nothing to wait for. The page says why.
        load.done = true;
        return;
    }
    if load.running {
        load.again = true;
        return;
    }
    load.running = true;
    effects.push(load_effect(index));
}
fn load_effect(index: usize) -> ProvidersEffect {
    match index {
        0 => ProvidersEffect::LoadEnv,
        1 => ProvidersEffect::LoadOptions,
        2 => ProvidersEffect::LoadOauth,
        _ => ProvidersEffect::LoadEndpoints,
    }
}
fn load_all(state: &mut ProvidersState, effects: &mut Vec<ProvidersEffect>) {
    for index in 0..4 {
        load(state, index, effects)
    }
}
fn loaded(
    state: &mut ProvidersState,
    index: usize,
    error: Option<Failure>,
    effects: &mut Vec<ProvidersEffect>,
) {
    let entry = &mut state.loads[index];
    entry.done = true;
    entry.error = error;
    if entry.overlapping > 0 {
        entry.overlapping -= 1;
        return;
    }
    entry.running = false;
    let again = std::mem::take(&mut entry.again);
    if again {
        load(state, index, effects)
    }
}
fn open_card(state: &mut ProvidersState, card: Card, effects: &mut Vec<ProvidersEffect>) {
    state.notice = None;
    state.card = Some(card);
    effects.push(ProvidersEffect::ForgetSecret)
}
fn close_card(state: &mut ProvidersState, effects: &mut Vec<ProvidersEffect>) {
    match state.busy {
        Some(Busy::CheckKey) => state.busy = Some(Busy::DiscardedKeyCheck),
        Some(Busy::CheckEndpoint) => state.busy = Some(Busy::DiscardedEndpointCheck),
        _ => {}
    }
    match state.card.take() {
        Some(Card::Waiting { start, .. }) => {
            effects.push(ProvidersEffect::CancelSignIn {
                session_id: start.session_id,
            });
            state.notice = Some("Sign-in cancelled.".into())
        }
        Some(Card::Starting { attempt, .. }) => {
            if matches!(state.busy,Some(Busy::Start(a)) if a==attempt) {
                state.busy = None
            }
            state.notice = Some("Sign-in cancelled.".into())
        }
        _ => {}
    }
    effects.push(ProvidersEffect::ForgetSecret)
}
fn close(state: &mut ProvidersState, effects: &mut Vec<ProvidersEffect>) {
    close_card(state, effects);
    state.open = false;
    state.target = None;
    state.notice = None;
    effects.push(ProvidersEffect::Close)
}
fn allowed(state: &mut ProvidersState) -> bool {
    if !state.connected || state.uncertain {
        return false;
    }
    if state.busy.is_some() {
        state.notice = Some("Waiting for Hermes.".into());
        return false;
    }
    true
}
fn target(state: &mut ProvidersState, effects: &mut Vec<ProvidersEffect>) {
    if !state.open || state.target.is_none() || !state.loads[..3].iter().all(|l| l.done) {
        return;
    }
    let Some(slug) = state.target.take() else {
        return;
    };
    state.all_selected = Some(browse::BrowseKey::Provider(slug.clone()));
    let projected = browse::view(state);
    let methods = projected
        .rows
        .iter()
        .find(|row| row.key == Some(browse::BrowseKey::Provider(slug.clone())))
        .map(|row| row.methods.clone())
        .unwrap_or_default();
    if methods.len() > 1 {
        open_card(
            state,
            Card::Methods {
                slug,
                methods,
                selected: 0,
            },
            effects,
        );
        return;
    }
    if let Some(row) = state.keys.iter().find(|r| r.slug == slug).cloned() {
        state.selected = state
            .keys
            .iter()
            .position(|r| r.env_var == row.env_var)
            .unwrap_or(0);
        keys::open(state, row, effects);
        return;
    }
    if let Some(index) = state.accounts.iter().position(|a| a.id == slug) {
        if keys::option(state, &slug).is_none() {
            state.tab = ProvidersTab::Accounts;
        }
        state.selected = index;
        return;
    }
    if keys::option(state, &slug).is_some() {
        if let Some(row) = browse::key(state, &slug) {
            keys::open(state, row, effects);
            return;
        }
        if signs_in(state, &slug) && state.only_here(OnlyHere::AccountSignIn) {
            return;
        }
        let Some(p) = keys::option(state, &slug) else {
            return;
        };
        let name = if p.name.is_empty() {
            slug.clone()
        } else {
            p.name.clone()
        };
        let warning = p
            .warning
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| format!(": {s}"))
            .unwrap_or_default();
        state.notice = Some(text::sanitize(&format!(
            "{name} is set up outside Talaria{warning}."
        )))
    } else {
        state.notice = Some(format!(
            "{} is set up outside Talaria.",
            text::sanitize(&slug)
        ))
    }
}
/// Whether Hermes says that this provider takes an account and not a key.
fn signs_in(state: &ProvidersState, slug: &str) -> bool {
    keys::option(state, slug)
        .and_then(|provider| provider.auth_type.as_deref())
        .is_some_and(|kind| kind.starts_with("oauth"))
}

fn open_method(
    state: &mut ProvidersState,
    slug: &str,
    method: browse::SetupMethod,
    effects: &mut Vec<ProvidersEffect>,
) {
    match method {
        browse::SetupMethod::Key => {
            if let Some(row) = browse::key(state, slug) {
                keys::open(state, row, effects);
            }
        }
        browse::SetupMethod::Account => {
            if let Some(account) = state.accounts.iter().find(|a| a.id == slug).cloned() {
                accounts::enter(state, account, effects);
            }
        }
        browse::SetupMethod::Endpoint => {}
    }
}

fn all_key(state: &mut ProvidersState, key: ProvidersKey, effects: &mut Vec<ProvidersEffect>) {
    match key {
        ProvidersKey::Tab | ProvidersKey::Action(ProvidersAction::NextTab) => {
            change_tab(state, true, effects);
            return;
        }
        ProvidersKey::BackTab | ProvidersKey::Action(ProvidersAction::PrevTab) => {
            change_tab(state, false, effects);
            return;
        }
        ProvidersKey::Char(c) if !c.is_control() => state.filter.push(c),
        ProvidersKey::Paste(ref value) if text::clean(value) => state.filter.push_str(value),
        ProvidersKey::Backspace => {
            state.filter.pop();
        }
        ProvidersKey::Clear | ProvidersKey::CtrlU => state.filter.clear(),
        _ => {}
    }
    let view = browse::view(state);
    let selectable: Vec<_> = view
        .rows
        .iter()
        .enumerate()
        .filter_map(|(i, row)| row.key.as_ref().map(|key| (i, key.clone())))
        .collect();
    if selectable.is_empty() {
        state.all_selected = None;
        return;
    }
    let position = selectable
        .iter()
        .position(|(i, _)| Some(*i) == view.selected)
        .unwrap_or(0);
    let next = match key {
        ProvidersKey::Up => position.saturating_sub(1),
        ProvidersKey::Down => (position + 1).min(selectable.len() - 1),
        ProvidersKey::PageUp => position.saturating_sub(10),
        ProvidersKey::PageDown => (position + 10).min(selectable.len() - 1),
        ProvidersKey::Home => 0,
        ProvidersKey::End => selectable.len() - 1,
        _ => position,
    };
    state.all_selected = Some(selectable[next].1.clone());
    let row = &view.rows[selectable[next].0];
    if key == ProvidersKey::Enter {
        match &row.key {
            Some(browse::BrowseKey::Provider(slug)) => match row.methods.as_slice() {
                [] if !state.loads[0].done
                    || state.loads[0].error.is_some()
                    || !state.loads[2].done
                    || state.loads[2].error.is_some() =>
                {
                    state.notice = Some("Setup methods are unknown. Ctrl+R retries.".into());
                }
                [] if signs_in(state, slug) && state.only_here(OnlyHere::AccountSignIn) => {}
                [] => {
                    let warning = keys::option(state, slug)
                        .and_then(|p| p.warning.as_deref())
                        .filter(|s| !s.is_empty())
                        .map(|w| format!(": {w}"))
                        .unwrap_or_default();
                    state.notice = Some(text::sanitize(&format!(
                        "{} is set up outside Talaria{warning}.",
                        row.label
                    )));
                }
                [method] => open_method(state, slug, *method, effects),
                methods => open_card(
                    state,
                    Card::Methods {
                        slug: slug.clone(),
                        methods: methods.to_vec(),
                        selected: 0,
                    },
                    effects,
                ),
            },
            Some(browse::BrowseKey::AddEndpoint) => endpoints::open(state, None, effects),
            Some(browse::BrowseKey::Endpoint(id)) => {
                let endpoint = state
                    .endpoints
                    .endpoints
                    .iter()
                    .find(|e| &e.id == id)
                    .cloned();
                endpoints::open(state, endpoint, effects);
            }
            None => {}
        }
    } else if key == ProvidersKey::Action(ProvidersAction::Remove) {
        match &row.key {
            Some(browse::BrowseKey::Provider(slug)) => {
                if let Some(row) = browse::key(state, slug) {
                    keys::remove(state, row, effects);
                } else if let Some(account) = state.accounts.iter().find(|a| &a.id == slug).cloned()
                {
                    accounts::remove(state, account, effects);
                }
            }
            Some(browse::BrowseKey::Endpoint(id)) => {
                if let Some(endpoint) = state
                    .endpoints
                    .endpoints
                    .iter()
                    .find(|e| &e.id == id)
                    .cloned()
                {
                    endpoints::remove(state, endpoint, effects);
                }
            }
            _ => {}
        }
    }
}

/// Hold the marked row after a list came in. The tabs share one mark, so the list of another tab
/// must not move it. A filter that was typed before the rows came can hide the row it is on: the
/// page then shows the first match as marked, and Enter has to act on that one.
fn keep_marked(state: &mut ProvidersState, list: ProvidersTab, before: usize) {
    if state.tab != list {
        state.selected = before;
        return;
    }
    let shown = indices(state);
    if !shown.contains(&state.selected)
        && let Some(first) = shown.first()
    {
        state.selected = *first;
    }
}
fn indices(state: &ProvidersState) -> Vec<usize> {
    match state.tab {
        ProvidersTab::All | ProvidersTab::Keys => state
            .keys
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                text::matches(
                    &state.filter,
                    &format!("{} {} {}", r.label, r.slug, r.env_var),
                )
            })
            .map(|(i, _)| i)
            .collect(),
        ProvidersTab::Accounts => state
            .accounts
            .iter()
            .enumerate()
            .filter(|(_, a)| text::matches(&state.filter, &format!("{} {}", a.name, a.id)))
            .map(|(i, _)| i)
            .collect(),
        ProvidersTab::Endpoints => (0..=state.endpoints.endpoints.len())
            .filter(|i| {
                if *i == 0 {
                    text::matches(&state.filter, "+ Add an endpoint")
                } else {
                    let e = &state.endpoints.endpoints[i - 1];
                    text::matches(&state.filter, &format!("{} {}", e.name, e.id))
                }
            })
            .collect(),
    }
}
fn key_input(
    state: &mut ProvidersState,
    key: ProvidersKey,
    now: Instant,
    effects: &mut Vec<ProvidersEffect>,
) {
    if state.details_open {
        match key {
            ProvidersKey::Esc => state.details_open = false,
            ProvidersKey::Up => state.details_scroll = state.details_scroll.saturating_sub(1),
            ProvidersKey::Down => state.details_scroll = state.details_scroll.saturating_add(1),
            ProvidersKey::PageUp => state.details_scroll = state.details_scroll.saturating_sub(10),
            ProvidersKey::PageDown => {
                state.details_scroll = state.details_scroll.saturating_add(10)
            }
            ProvidersKey::Home => state.details_scroll = 0,
            ProvidersKey::End => state.details_scroll = usize::MAX,
            _ => {}
        }
        return;
    }
    if key == ProvidersKey::Esc {
        if let Some(Card::Form(form)) = &state.card
            && state.busy.is_none()
            && form.dirty
        {
            state.card = Some(Card::Discard(form.clone()));
            return;
        }
        if state.card.is_some() {
            close_card(state, effects)
        } else if !state.filter.is_empty() {
            state.filter.clear();
            state.selected = 0
        } else {
            close(state, effects)
        }
        return;
    }
    if let ProvidersKey::Action(ProvidersAction::Reload) = key {
        match state.tab {
            ProvidersTab::All => load_all(state, effects),
            ProvidersTab::Keys => {
                load(state, 0, effects);
                load(state, 1, effects)
            }
            ProvidersTab::Accounts => load(state, 2, effects),
            ProvidersTab::Endpoints => load(state, 3, effects),
        }
        for index in state.readback.clone() {
            if !state.loads[index].running {
                load(state, index, effects);
            }
        }
        return;
    }
    if state.card.is_some() {
        card_input(state, key, now, effects);
        return;
    }
    if key == ProvidersKey::Action(ProvidersAction::Details) {
        state.details_open = true;
        state.details_scroll = 0;
        return;
    }
    if state.tab == ProvidersTab::All {
        all_key(state, key, effects);
        return;
    }
    let changes = matches!(
        key,
        ProvidersKey::Enter | ProvidersKey::Action(ProvidersAction::Remove)
    );
    if changes && state.closed_tab().is_some() {
        // The page itself says why.
        return;
    }
    match key {
        ProvidersKey::Tab | ProvidersKey::Action(ProvidersAction::NextTab) => {
            change_tab(state, true, effects)
        }
        ProvidersKey::BackTab | ProvidersKey::Action(ProvidersAction::PrevTab) => {
            change_tab(state, false, effects)
        }
        ProvidersKey::Char(c) => {
            state.filter.push(c);
            state.selected = indices(state).first().copied().unwrap_or(0)
        }
        ProvidersKey::Paste(text) => {
            if text::clean(&text) {
                state.filter.push_str(&text);
                state.selected = indices(state).first().copied().unwrap_or(0)
            }
        }
        ProvidersKey::Backspace => {
            state.filter.pop();
            state.selected = indices(state).first().copied().unwrap_or(0)
        }
        ProvidersKey::Clear | ProvidersKey::CtrlU => {
            state.filter.clear();
            state.selected = 0
        }
        ProvidersKey::Up
        | ProvidersKey::Down
        | ProvidersKey::PageUp
        | ProvidersKey::PageDown
        | ProvidersKey::Home
        | ProvidersKey::End => {
            let rows = indices(state);
            if rows.is_empty() {
                return;
            }
            let current = rows.iter().position(|i| *i == state.selected).unwrap_or(0);
            let next = match key {
                ProvidersKey::Up => current.saturating_sub(1),
                ProvidersKey::Down => (current + 1).min(rows.len() - 1),
                ProvidersKey::PageUp => current.saturating_sub(10),
                ProvidersKey::PageDown => (current + 10).min(rows.len() - 1),
                ProvidersKey::Home => 0,
                _ => rows.len() - 1,
            };
            state.selected = rows[next]
        }
        ProvidersKey::Enter => {
            if !indices(state).contains(&state.selected) {
                return;
            }
            match state.tab {
                ProvidersTab::All | ProvidersTab::Keys => {
                    if let Some(row) = state.keys.get(state.selected).cloned() {
                        keys::open(state, row, effects)
                    }
                }
                ProvidersTab::Accounts => {
                    if let Some(account) = state.accounts.get(state.selected).cloned() {
                        accounts::enter(state, account, effects)
                    }
                }
                ProvidersTab::Endpoints => {
                    let endpoint = state
                        .selected
                        .checked_sub(1)
                        .and_then(|i| state.endpoints.endpoints.get(i))
                        .cloned();
                    endpoints::open(state, endpoint, effects)
                }
            }
        }
        ProvidersKey::Action(ProvidersAction::Remove) => {
            if !indices(state).contains(&state.selected) {
                return;
            }
            match state.tab {
                ProvidersTab::All | ProvidersTab::Keys => {
                    if let Some(row) = state.keys.get(state.selected).cloned() {
                        keys::remove(state, row, effects)
                    }
                }
                ProvidersTab::Accounts => {
                    if let Some(account) = state.accounts.get(state.selected).cloned() {
                        accounts::remove(state, account, effects)
                    }
                }
                ProvidersTab::Endpoints => {
                    if let Some(endpoint) = state
                        .selected
                        .checked_sub(1)
                        .and_then(|i| state.endpoints.endpoints.get(i))
                        .cloned()
                    {
                        endpoints::remove(state, endpoint, effects)
                    }
                }
            }
        }
        _ => {}
    }
}
fn change_tab(state: &mut ProvidersState, next: bool, effects: &mut Vec<ProvidersEffect>) {
    let tabs = [
        ProvidersTab::All,
        ProvidersTab::Keys,
        ProvidersTab::Accounts,
        ProvidersTab::Endpoints,
    ];
    let index = tabs.iter().position(|tab| *tab == state.tab).unwrap_or(0);
    state.tab = tabs[(index + if next { 1 } else { 3 }) % 4];
    state.selected = 0;
    state.notice = None;
    if state.tab == ProvidersTab::All {
        load_all(state, effects);
        return;
    }
    let index = match state.tab {
        ProvidersTab::All | ProvidersTab::Keys => 0,
        ProvidersTab::Accounts => 2,
        ProvidersTab::Endpoints => 3,
    };
    if !state.loads[index].done && !state.loads[index].running {
        load(state, index, effects)
    }
    if state.tab == ProvidersTab::Keys && !state.loads[1].done && !state.loads[1].running {
        load(state, 1, effects);
    }
}
fn card_input(
    state: &mut ProvidersState,
    key: ProvidersKey,
    now: Instant,
    effects: &mut Vec<ProvidersEffect>,
) {
    if let Some(Card::Methods {
        slug,
        methods,
        selected,
    }) = &mut state.card
    {
        match key {
            ProvidersKey::Up
            | ProvidersKey::BackTab
            | ProvidersKey::Action(ProvidersAction::PrevTab) => {
                *selected = selected.saturating_sub(1)
            }
            ProvidersKey::Down
            | ProvidersKey::Tab
            | ProvidersKey::Action(ProvidersAction::NextTab) => {
                *selected = (*selected + 1).min(methods.len().saturating_sub(1))
            }
            ProvidersKey::Enter => {
                let slug = slug.clone();
                let method = methods.get(*selected).copied();
                state.card = None;
                if let Some(method) = method {
                    open_method(state, &slug, method, effects);
                }
            }
            _ => {}
        }
        return;
    }
    if let Some(Card::Form(_)) = &state.card {
        match key {
            ProvidersKey::Action(ProvidersAction::Test) => {
                endpoints::request(state, false, effects)
            }
            ProvidersKey::Action(ProvidersAction::Save) => endpoints::request(state, true, effects),
            ProvidersKey::Action(ProvidersAction::ClearKey) => {
                if !allowed(state) {
                    return;
                }
                if let Some(Card::Form(form)) = &mut state.card {
                    form.cleared = true;
                    endpoints::secret(form, true);
                    effects.push(ProvidersEffect::ForgetSecret)
                }
            }
            _ => {
                if state.busy.is_none()
                    && let Some(Card::Form(form)) = &mut state.card
                {
                    endpoints::edit(form, key)
                }
            }
        }
        return;
    }
    if matches!(state.card, Some(Card::Key(_))) {
        if key == ProvidersKey::Enter {
            keys::submit(state, effects)
        }
        return;
    }
    if matches!(state.card, Some(Card::Discard(_))) {
        match key {
            ProvidersKey::Char('y') | ProvidersKey::Enter => close_card(state, effects),
            ProvidersKey::Char('n') => {
                if let Some(Card::Discard(form)) = state.card.take() {
                    state.card = Some(Card::Form(form))
                }
            }
            _ => {}
        }
        return;
    }
    if let Some(Card::Confirm { effect, .. }) = &state.card {
        if matches!(key, ProvidersKey::Char('n')) {
            close_card(state, effects);
            return;
        }
        if matches!(key, ProvidersKey::Char('y') | ProvidersKey::Enter) {
            let effect = effect.clone();
            if !allowed(state) {
                return;
            }
            state.busy = Some(match &effect {
                ProvidersEffect::Disconnect { slug } => Busy::Disconnect(
                    state
                        .keys
                        .iter()
                        .find(|r| r.slug == *slug)
                        .map(|r| r.label.clone())
                        .unwrap_or_else(|| slug.clone()),
                ),
                ProvidersEffect::SignOut { id } => Busy::SignOut(
                    state
                        .accounts
                        .iter()
                        .find(|a| a.id == *id)
                        .map(|a| a.name.clone())
                        .unwrap_or_else(|| id.clone()),
                ),
                ProvidersEffect::DeleteEndpoint { id } => Busy::DeleteEndpoint(
                    state
                        .endpoints
                        .endpoints
                        .iter()
                        .find(|e| e.id == *id)
                        .map(|e| e.name.clone())
                        .unwrap_or_else(|| id.clone()),
                ),
                _ => return,
            });
            state.card = None;
            effects.push(effect)
        }
        return;
    }
    if matches!(key, ProvidersKey::Enter) {
        if let Some(Card::Ended {
            account,
            retryable,
            retry_at,
            ..
        }) = &state.card
            && *retryable
            && retry_at.is_none_or(|t| now >= t)
        {
            accounts::start(state, account.clone(), effects)
        }
        return;
    }
    let copy = matches!(
        key,
        ProvidersKey::Char('c') | ProvidersKey::Action(ProvidersAction::Copy)
    );
    let open = matches!(
        key,
        ProvidersKey::Char('o') | ProvidersKey::Action(ProvidersAction::OpenLink)
    );
    let text = match &state.card {
        Some(Card::Waiting { start, .. }) if copy => Some(start.user_code.clone()),
        Some(Card::Waiting { start, .. }) if open => Some(start.verification_url.clone()),
        Some(Card::External { copy: command, .. }) if copy => command.clone(),
        _ => None,
    };
    if let Some(value) = text {
        if !text::clean(&value) {
            state.notice =
                Some("Talaria will not copy or open text that contained control characters.".into())
        } else if open {
            if value.starts_with("https://") {
                effects.push(ProvidersEffect::OpenUrl(value))
            } else {
                state.notice = Some("Talaria opens only https links. Copy the link instead.".into())
            }
        } else {
            effects.push(ProvidersEffect::CopyText(value));
            state.notice = Some("Copied to the clipboard if your terminal allows it.".into())
        }
    }
}
pub fn view(state: &ProvidersState, now: Instant) -> ProvidersView {
    let index = match state.tab {
        ProvidersTab::All | ProvidersTab::Keys => 0,
        ProvidersTab::Accounts => 2,
        ProvidersTab::Endpoints => 3,
    };
    let load = &state.loads[index];
    let visible = indices(state);
    let mut rows = Vec::new();
    let closed_tab = state.closed_tab();
    if let Some(why) = &closed_tab {
        rows.push(why.clone())
    } else if !load.done {
        rows.push("Loading…".into())
    } else if let Some(error) = &load.error {
        let (tab, route) = match state.tab {
            ProvidersTab::All | ProvidersTab::Keys => ("keys", "/api/env"),
            ProvidersTab::Accounts => ("accounts", "/api/providers/oauth"),
            ProvidersTab::Endpoints => ("endpoints", "/api/providers/custom-endpoints"),
        };
        rows.push(format!(
            "Could not load {tab}: {} ctrl+r tries again.",
            text::failure(error, route)
        ))
    } else {
        for i in &visible {
            rows.push(match state.tab {
                ProvidersTab::All | ProvidersTab::Keys => {
                    let row = &state.keys[*i];
                    let shared = if row.shared_with.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " · also used by {}",
                            row.shared_with
                                .iter()
                                .map(|(_, name)| name.clone())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    };
                    format!(
                        "{} · {} · {}{shared}",
                        row.label,
                        row.env_var,
                        keys::status(state, row)
                    )
                }
                ProvidersTab::Accounts => {
                    let account = &state.accounts[*i];
                    format!(
                        "{} · {} · {}",
                        account.name,
                        accounts::status(account),
                        if account.device_code {
                            "sign in here".into()
                        } else {
                            format!(
                                "sign in with {}",
                                account.cli_command.as_deref().unwrap_or("")
                            )
                        }
                    )
                }
                ProvidersTab::Endpoints => {
                    if *i == 0 {
                        "+ Add an endpoint".into()
                    } else {
                        let e = &state.endpoints.endpoints[*i - 1];
                        format!(
                            "{} · {} · {}{}{}{}",
                            e.name,
                            e.base_url,
                            e.model,
                            if e.is_current { " · default" } else { "" },
                            if e.has_api_key { " · key saved" } else { "" },
                            if e.source == "custom_providers" {
                                " · older format"
                            } else {
                                ""
                            }
                        )
                    }
                }
            })
        }
        if rows.is_empty() {
            rows.push(format!("No provider matches \"{}\".", state.filter))
        }
    }
    let mut footer = match state.tab {
        ProvidersTab::All | ProvidersTab::Keys => {
            "enter set key · ctrl+d remove · ctrl+r reload · tab next tab · type to filter".into()
        }
        ProvidersTab::Accounts => {
            "enter sign in · ctrl+d sign out · ctrl+r reload · tab next tab".into()
        }
        ProvidersTab::Endpoints => {
            "enter edit · ctrl+d delete · ctrl+r reload · tab next tab".into()
        }
    };
    if closed_tab.is_some() {
        footer = "tab next tab · esc close".into();
    } else if state.tab == ProvidersTab::Keys
        && let Some(error) = &state.loads[1].error
    {
        footer = format!(
            "Could not check readiness: {} ctrl+r tries again.",
            text::sentence(&text::check_reason(error, "model.options"))
        )
    }
    if state.tab == ProvidersTab::Endpoints
        && closed_tab.is_none()
        && load.done
        && load.error.is_none()
    {
        if !state.endpoints.current_provider.is_empty() {
            footer = format!(
                "Default: {} on {} · {footer}",
                state.endpoints.current_model, state.endpoints.current_provider
            )
        } else if state.endpoints.endpoints.is_empty() {
            footer = format!("No custom endpoints in this profile. · {footer}")
        }
    }
    let card = state.card.as_ref().map(|card| card_view(state, card, now));
    let browse = browse::view(state);
    if state.tab == ProvidersTab::All {
        rows = browse
            .rows
            .iter()
            .map(|row| match row.status {
                Some(status) => format!("{} · {}", row.label, status.label()),
                None => row.label.clone(),
            })
            .collect();
        footer =
            "Enter set up · Esc close · F2/Ctrl+E details\nTab view · Ctrl+R reload · Ctrl+U clear"
                .into();
    }
    let banner = if closed_tab.is_some() {
        closed_tab.clone()
    } else if !state.connected {
        Some("Offline · Not connected to Hermes. Changes are off until Talaria reconnects.".into())
    } else if state.uncertain {
        Some("Outcome unknown; reloading without repeating the write. Ctrl+R retries.".into())
    } else if state.card.is_some() {
        None
    } else if state.loads.iter().any(|load| load.error.is_some()) {
        Some("Some provider inventory is unknown; cached data may be stale. Ctrl+R retries.".into())
    } else if state.loads.iter().any(|load| load.running) {
        Some(
            if browse
                .rows
                .iter()
                .any(|r| matches!(r.key, Some(browse::BrowseKey::Provider(_))))
            {
                "Refreshing…".into()
            } else if state.tab != ProvidersTab::All {
                "Loading…".into()
            } else {
                "Loading providers…".into()
            },
        )
    } else if browse.rows.is_empty() {
        Some(format!(
            "No providers match \"{}\". Ctrl+U clears; Tab changes view; Esc clears then closes.",
            text::sanitize(&state.filter)
        ))
    } else if state.tab == ProvidersTab::All
        && browse.counts.providers == 0
        && state.filter.is_empty()
    {
        Some(if state.remote.is_some() {
            "No providers listed. Ctrl+R reloads.".into()
        } else {
            "No providers listed. Ctrl+R reloads; Enter can add an endpoint.".into()
        })
    } else {
        None
    };
    let secret_focus = state.busy.is_none()
        && matches!(
            &state.card,
            Some(Card::Key(_)) | Some(Card::Form(Form { field: 2, .. }))
        );
    ProvidersView {
        browse: Some(browse.clone()),
        title: format!("Providers · profile {}", text::sanitize(&state.profile)),
        tab: state.tab,
        rows: rows.into_iter().map(|s| text::sanitize(&s)).collect(),
        selected: if state.tab == ProvidersTab::All {
            browse.selected
        } else if closed_tab.is_none() && load.done && load.error.is_none() {
            visible.iter().position(|i| *i == state.selected)
        } else {
            None
        },
        filter: text::sanitize(&state.filter),
        card,
        notice: state.notice.as_deref().map(text::sanitize),
        banner,
        secret_focus,
        footer: if state.tab == ProvidersTab::All {
            footer
        } else {
            text::sanitize(&footer)
        },
    }
}
fn card_view(state: &ProvidersState, card: &Card, now: Instant) -> ProvidersCard {
    let (kind, title, mut lines, footer, selected_field) = match card {
        Card::Methods {
            slug,
            methods,
            selected,
        } => (
            CardKind::External,
            format!(
                "Set up {}",
                keys::option(state, slug)
                    .map(|p| p.name.as_str())
                    .unwrap_or(slug)
            ),
            methods
                .iter()
                .enumerate()
                .map(|(i, method)| {
                    format!(
                        "{}{}",
                        if i == *selected { "› " } else { "  " },
                        match method {
                            browse::SetupMethod::Key => "API key",
                            browse::SetupMethod::Account => "Account sign-in",
                            browse::SetupMethod::Endpoint => "Endpoint",
                        }
                    )
                })
                .collect(),
            "Up/Down choose · Enter open · Esc back".into(),
            None,
        ),
        Card::Key(card) => {
            let mut lines = vec![if card.row.env_var.is_empty() {
                format!("Destination: profile {}", state.profile)
            } else {
                format!(
                    "Destination: profile {} · {}",
                    state.profile, card.row.env_var
                )
            }];
            if let Some(remote) = &state.remote {
                lines.push(format!(
                    "It goes to {} and is saved there. Talaria does not check it first.",
                    remote.name()
                ));
            }
            if card.empty && card.message.is_none() && card.row.is_set {
                let saved = match card.row.tail.as_deref().filter(|s| s.chars().count() == 4) {
                    Some(tail) => format!("Saved key ends in {}", text::sanitize(tail)),
                    None => "This profile has a saved key.".into(),
                };
                lines.push(saved);
            }
            if let Some(message) = &card.message {
                lines.push(message.clone())
            }
            let footer = match state.busy {
                Some(Busy::CheckKey) => {
                    lines.push("Checking the key…".into());
                    "Esc cancel"
                }
                Some(Busy::SaveKey(_)) => {
                    lines.push("Saving the key…".into());
                    "Esc back"
                }
                _ if card.empty => "Ctrl+U clear entry · Esc cancel",
                _ => "Enter save  Ctrl+U clear  Esc cancel",
            };
            (
                CardKind::Key,
                format!("API key for {}", card.row.label),
                lines,
                footer.into(),
                None,
            )
        }
        Card::Confirm { title, effect } => (
            match effect {
                ProvidersEffect::SignOut { .. } => CardKind::SignOutConfirm,
                ProvidersEffect::DeleteEndpoint { .. } => CardKind::DeleteConfirm,
                _ => CardKind::RemoveConfirm,
            },
            title.clone(),
            Vec::new(),
            match effect {
                ProvidersEffect::SignOut { .. } => "y sign out · n keep",
                ProvidersEffect::DeleteEndpoint { .. } => "y delete · n keep",
                _ => "y remove · n keep",
            }
            .into(),
            None,
        ),
        Card::External { title, lines, copy } => (
            if title.starts_with("Sign out of ") {
                CardKind::DisconnectHint
            } else {
                CardKind::External
            },
            title.clone(),
            lines.clone(),
            if copy.is_some() {
                "c copy command · esc close"
            } else {
                "esc close"
            }
            .into(),
            None,
        ),
        Card::Starting { account, .. } => (
            CardKind::Waiting,
            format!("Sign in to {}", account.name),
            vec!["Starting sign-in…".into()],
            "esc cancel".into(),
            None,
        ),
        Card::Waiting {
            account,
            start,
            expires,
            repaint,
            ..
        } => {
            let waiting = if let Some(expiry) = expires {
                let painted_at = repaint
                    .checked_sub(std::time::Duration::from_secs(1))
                    .unwrap_or(now)
                    .max(now);
                let remaining = expiry.saturating_duration_since(painted_at);
                let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() != 0);
                format!(
                    "Waiting for you to approve in the browser… expires in {:02}:{:02}",
                    seconds / 60,
                    seconds % 60
                )
            } else {
                "Waiting for you to approve in the browser…".into()
            };
            (
                CardKind::Waiting,
                format!("Sign in to {}", account.name),
                vec![
                    format!("1. Open {}", start.verification_url),
                    format!("2. Enter the code {}", start.user_code),
                    waiting,
                ],
                "o open link · c copy code · esc cancel".into(),
                None,
            )
        }
        Card::Approved { account, text } => (
            CardKind::Ended,
            format!("Sign in to {}", account.name),
            vec![text.clone()],
            "esc close".into(),
            None,
        ),
        Card::Ended { account, text, .. } => (
            CardKind::Ended,
            format!("Sign in to {}", account.name),
            vec![text.clone()],
            "enter try again · esc close".into(),
            None,
        ),
        Card::Form(form) => (
            CardKind::EndpointForm,
            if form.original.is_some() {
                "Edit endpoint"
            } else {
                "Add an endpoint"
            }
            .into(),
            endpoints::lines(form),
            "ctrl+t test · ctrl+s save · tab next field · esc close".into(),
            Some(form.field),
        ),
        Card::Discard(_) => (
            CardKind::RemoveConfirm,
            "Discard your changes?".into(),
            Vec::new(),
            "y discard · n keep editing".into(),
            None,
        ),
    };
    if matches!(card, Card::Form(_)) {
        match state.busy {
            Some(Busy::CheckEndpoint) => lines.push("Testing…".into()),
            Some(Busy::SaveEndpoint(_)) => lines.push("Saving…".into()),
            _ => {}
        }
    }
    if let Some(index) = selected_field {
        if let Some(line) = lines.get_mut(index) {
            line.insert_str(0, "› ");
        }
    } else {
        lines.insert(0, title);
    }
    ProvidersCard {
        step: match card {
            Card::Key(_) => Some(
                match state.busy {
                    Some(Busy::CheckKey) => "Step 2 of 3: Check key",
                    Some(Busy::SaveKey(_)) if state.remote.is_some() => {
                        "Step 2 of 2: Save and read back"
                    }
                    Some(Busy::SaveKey(_)) => "Step 3 of 3: Save and read back",
                    _ if state.remote.is_some() => "Step 1 of 2: Paste key",
                    _ => "Step 1 of 3: Paste key",
                }
                .into(),
            ),
            Card::Starting { .. } => Some("Step 1 of 3: Start sign-in".into()),
            Card::Waiting { .. } => Some("Step 2 of 3: Approve in your browser".into()),
            Card::Approved { .. } | Card::Ended { .. } => {
                Some("Step 3 of 3: Confirm sign-in".into())
            }
            Card::Form(_) => Some(
                match state.busy {
                    Some(Busy::CheckEndpoint) => "Step 2 of 3: Test",
                    Some(Busy::SaveEndpoint(_)) => "Step 3 of 3: Save and read back",
                    _ => "Step 1 of 3: Fill in the endpoint",
                }
                .into(),
            ),
            _ => None,
        },
        kind,
        lines: lines.into_iter().map(|s| text::sanitize(&s)).collect(),
        footer,
    }
}
pub fn next_deadline(state: &ProvidersState) -> Option<Instant> {
    if !state.open {
        return None;
    }
    match &state.card {
        Some(Card::Waiting {
            expires: Some(expiry),
            repaint,
            ..
        }) => Some((*expiry).min(*repaint)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    fn opinion_options(rows: serde_json::Value) -> hermes_contract::schemas::ModelOptionsResult {
        serde_json::from_value(json!({"provider":"home", "providers":rows})).unwrap()
    }

    #[test]
    fn second_opinion_requires_an_unambiguous_active_provider() {
        let mut options = opinion_options(json!([
            {"name":"Home","slug":"home","is_current":true},
            {"name":"Other","slug":"other","authenticated":true,"models":["a"]}
        ]));
        for active in ["", " ", "auto", "unknown", "other"] {
            options.provider = active.into();
            let error = second_opinion_reviewers(&options).unwrap_err();
            assert!(error.contains("active provider"));
        }
        options.provider = "home".into();
        options.providers[0].is_current = Some(false);
        assert!(second_opinion_reviewers(&options).is_err());
        options.providers[0].is_current = Some(true);
        options.providers[1].is_current = Some(true);
        assert!(second_opinion_reviewers(&options).is_err());
    }

    #[test]
    fn second_opinion_excludes_active_aliases_and_refuses_ambiguous_ones() {
        let mut options = opinion_options(json!([
            {"name":"Current","slug":"primary","aliases":["HOME"],"is_current":true,"authenticated":true,"models":["active"]},
            {"name":"Other","slug":"other","authenticated":true,"models":["second"]}
        ]));
        let reviewers = second_opinion_reviewers(&options).unwrap();
        assert!(reviewers.iter().all(|r| r.provider == "other"));
        options.providers[1].aliases = Some(vec!["home".into()]);
        assert!(second_opinion_reviewers(&options).is_err());
    }

    #[test]
    fn second_opinion_requires_explicit_authentication_and_an_available_model_elsewhere() {
        let options = opinion_options(json!([
            {"name":"Home","slug":"HOME","authenticated":true,"models":["active"]},
            {"name":"Missing","slug":"missing","models":["a"]},
            {"name":"Off","slug":"off","authenticated":false,"models":["b"]},
            {"name":"Automatic","slug":"auto","authenticated":true,"models":["b"]},
            {"name":"Missing ID","slug":"","authenticated":true,"models":["b"]},
            {"name":"Empty","slug":"empty","authenticated":true},
            {"name":"Down","slug":"down","authenticated":true,"models":["c"],"unavailable_models":["c"]},
            {"name":"Unsafe","slug":"bad\nname","authenticated":true,"models":["d"]},
            {"name":"Unsafe","slug":"bad","authenticated":true,"models":["", " ", "a\u{202e}b", "x".repeat(257)]},
            {"name":"Conflict","slug":"dup","authenticated":true,"models":["e"]},
            {"name":"Conflict","slug":"dup","authenticated":false,"models":["e"]}
        ]));
        let error = second_opinion_reviewers(&options).unwrap_err();
        assert!(error.contains("other authenticated provider"));
        assert_eq!(error.lines().count(), 1);
    }

    #[test]
    fn second_opinion_spreads_lenses_across_distinct_providers_before_reuse() {
        let mut options = opinion_options(json!([
            {"name":"Home","slug":"home","authenticated":true,"models":["active"]},
            {"name":"One","slug":"one","authenticated":true,"models":["off","org/model:free"],"unavailable_models":["off"]},
            {"name":"One","slug":"one","authenticated":true,"models":["off","org/model:free"],"unavailable_models":["off"]},
            {"name":"Two","slug":"two","authenticated":true,"models":["second"]},
            {"name":"Three","slug":"three","authenticated":true,"models":["third"]}
        ]));
        let reviewers = second_opinion_reviewers(&options).unwrap();
        assert_eq!(
            reviewers.each_ref().map(|r| r.lens),
            ["correctness", "security", "simplicity"]
        );
        assert_eq!(reviewers.map(|r| r.provider), ["one", "two", "three"]);
        options.providers.pop();
        let reviewers = second_opinion_reviewers(&options).unwrap();
        assert_eq!(reviewers.map(|r| r.provider), ["one", "two", "one"]);
        options.providers.pop();
        let reviewers = second_opinion_reviewers(&options).unwrap();
        assert!(
            reviewers
                .iter()
                .all(|r| r.provider == "one" && r.model == "org/model:free")
        );
    }

    fn key_state(now: Instant) -> ProvidersState {
        let mut state = ProvidersState::new();
        update(
            &mut state,
            ProvidersInput::Open {
                target: OpenTarget::Tab(ProvidersTab::Keys),
                profile_name: "fixture".into(),
                connected: true,
            },
            now,
        );
        update(
            &mut state,
            ProvidersInput::EnvLoaded(Ok(vec![EnvRow {
                env_var: "EXAMPLE_API_KEY".into(),
                slug: "example".into(),
                label: "Example".into(),
                primary: true,
                is_password: true,
                ..EnvRow::default()
            }])),
            now,
        );
        update(&mut state, ProvidersInput::Key(ProvidersKey::Enter), now);
        state
    }

    #[test]
    fn stale_key_check_cannot_save_reopened_card() {
        let now = Instant::now();
        let mut state = key_state(now);
        update(
            &mut state,
            ProvidersInput::SecretEdited { empty: false },
            now,
        );
        assert!(
            update(&mut state, ProvidersInput::SecretSubmitted, now)
                .iter()
                .any(|effect| matches!(effect, ProvidersEffect::CheckKey { .. }))
        );
        update(&mut state, ProvidersInput::Key(ProvidersKey::Esc), now);
        update(&mut state, ProvidersInput::Key(ProvidersKey::Enter), now);
        let effects = update(
            &mut state,
            ProvidersInput::KeyChecked(Ok(KeyCheck {
                ok: true,
                reachable: true,
                message: String::new(),
            })),
            now,
        );
        assert!(effects.is_empty());
        assert!(view(&state, now).secret_focus);
        assert!(update(&mut state, ProvidersInput::Key(ProvidersKey::Enter), now).is_empty());
    }

    #[test]
    fn stale_endpoint_check_cannot_fill_replacement_form() {
        let now = Instant::now();
        let mut state = ProvidersState {
            open: true,
            connected: true,
            tab: ProvidersTab::Endpoints,
            ..ProvidersState::default()
        };
        endpoints::open(&mut state, None, &mut Vec::new());
        if let Some(Card::Form(form)) = &mut state.card {
            form.draft.name = "Example".into();
            form.draft.base_url = "https://example.invalid".into();
        }
        endpoints::request(&mut state, false, &mut Vec::new());
        update(&mut state, ProvidersInput::Key(ProvidersKey::Esc), now);
        update(&mut state, ProvidersInput::Key(ProvidersKey::Enter), now);
        let effects = update(
            &mut state,
            ProvidersInput::EndpointChecked(Ok(EndpointCheck {
                ok: true,
                reachable: true,
                message: String::new(),
                models: vec!["old-model".into()],
                model_details: Vec::new(),
                resolved_base_url: None,
            })),
            now,
        );
        assert!(effects.is_empty());
        assert!(
            !view(&state, now)
                .card
                .unwrap()
                .lines
                .iter()
                .any(|line| line.contains("old-model"))
        );
    }

    #[test]
    fn successful_key_check_does_not_write_after_disconnect() {
        let now = Instant::now();
        let mut state = key_state(now);
        update(
            &mut state,
            ProvidersInput::SecretEdited { empty: false },
            now,
        );
        update(&mut state, ProvidersInput::SecretSubmitted, now);
        update(
            &mut state,
            ProvidersInput::Connection { connected: false },
            now,
        );
        assert!(
            update(
                &mut state,
                ProvidersInput::KeyChecked(Ok(KeyCheck {
                    ok: true,
                    reachable: true,
                    message: String::new()
                })),
                now
            )
            .is_empty()
        );
        assert!(view(&state, now).banner.is_some());
    }

    #[test]
    fn load_requests_collapse_to_one_followup() {
        let now = Instant::now();
        let mut state = key_state(now);
        for _ in 0..3 {
            update(
                &mut state,
                ProvidersInput::Key(ProvidersKey::Action(ProvidersAction::Reload)),
                now,
            );
        }
        let effects = update(
            &mut state,
            ProvidersInput::OptionsLoaded(Ok(hermes_contract::schemas::ModelOptionsResult {
                model: String::new(),
                provider: String::new(),
                providers: Vec::new(),
                serving_fallback: None,
            })),
            now,
        );
        assert_eq!(effects, vec![ProvidersEffect::LoadOptions]);
    }

    #[test]
    fn countdown_expires_and_cancels_once() {
        let now = Instant::now();
        let account = Account {
            id: "example".into(),
            name: "Example".into(),
            device_code: true,
            cli_command: None,
            docs_url: None,
            disconnect_hint: None,
            disconnect_command: None,
            disconnectable: true,
            status: AccountStatus::NotSignedIn,
        };
        let mut state = ProvidersState {
            open: true,
            connected: true,
            ..ProvidersState::default()
        };
        let mut effects = Vec::new();
        accounts::start(&mut state, account, &mut effects);
        let attempt = state.attempt;
        update(
            &mut state,
            ProvidersInput::SignInStarted {
                attempt,
                result: Ok(SignInStart {
                    session_id: "one".into(),
                    user_code: "CODE".into(),
                    verification_url: "https://example.invalid".into(),
                    expires_in: Some(2),
                    poll_interval: Some(0),
                }),
            },
            now,
        );
        assert_eq!(next_deadline(&state), Some(now + Duration::from_secs(1)));
        let effects = update(
            &mut state,
            ProvidersInput::Tick,
            now + Duration::from_secs(2),
        );
        assert_eq!(
            effects,
            vec![ProvidersEffect::CancelSignIn {
                session_id: "one".into()
            }]
        );
        assert_eq!(next_deadline(&state), None);
        assert!(
            update(
                &mut state,
                ProvidersInput::Tick,
                now + Duration::from_secs(3)
            )
            .is_empty()
        );
    }
}
pub mod browse;
