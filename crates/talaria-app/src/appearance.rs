//! Appearance effects: skin commands, theme reports, and the start-up probe colours.
//!
//! The service holds the skin state; the terminal holder draws. Behavior contract: issue 227.
//!
//! Requests are built by hand with exactly the keys Talaria sends and go out through
//! `Client::call_raw`, as the session calls do. The describe result's `skin` is read as raw JSON,
//! so a colour that is not a string (an unquoted `#` in a skin file reads as `null`) is skipped
//! rather than failing the whole result.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use hermes_client::Client;
use hermes_client::rpc::{CallError, CallOptions, RpcError};
use serde_json::{Map, Value, json};
use talaria_core::appearance::{
    AppearanceChange, AppearanceInput, AppearanceState, ColorDepth, NotAppliedReason, Polarity,
    PolaritySource, Skin, SkippedValue, TerminalColors, ThemeFileReport, ThemeReport, ThemeSource,
};

use crate::theme_file::SelectedTheme;
use crate::theme_file::selection::{self, Background};
use crate::theme_file::watch::{self, Found, Version};

/// How long the reconnect describe waits before its one retry.
const DESCRIBE_RETRY: Duration = Duration::from_secs(1);

/// The usage line for a bad skin name.
pub const SKIN_USAGE: &str = "Usage: /skin [name]. A skin name is letters, digits, dot, dash or \
                              underscore, up to 64 characters.";

/// Shown when `config.set` never reached Hermes.
const NOT_REACHED: &str = "Talaria could not reach Hermes, so nothing was changed. Try again \
                           when the status line shows it is connected.";

/// The appearance state for one run.
#[derive(Debug, Clone)]
pub struct AppearanceService {
    state: AppearanceState,
    startup_colors: TerminalColors,
    startup_polarity: (Polarity, PolaritySource),
    override_: Option<Polarity>,
    /// The newest connection generation, shared by clones so an older reconnect describe drops
    /// its retry when a newer connection is up.
    generation: Arc<AtomicU64>,
    files: Option<ThemeFileSession>,
    file_generation: u64,
    file_loading: bool,
    file_commands: VecDeque<(String, ThemeFileWork)>,
    looks: Looks,
    /// What the `/theme` selector shows in place of the file or background, while it is open.
    preview: Option<ThemePreview>,
}

/// The looks at the selected theme file: one at a time, apart from the commands.
#[derive(Clone, Copy, Debug, Default)]
struct Looks {
    is_open: bool,
    /// A key was pressed while a look or a command was at work.
    is_wanted: bool,
    /// Changes with the selection, so a look at an earlier one is dropped.
    selection: u64,
}

/// A look the `/theme` selector shows before it is chosen. Nothing else changes while it shows.
#[derive(Clone, Debug)]
pub enum ThemePreview {
    /// This file, or no file, in place of the active one.
    File(Option<(String, crate::theme_file::ThemeFile)>),
    /// This background, or the start-up decision for `None`, in place of the one in force.
    Background(Option<Polarity>),
}

/// Local theme work serialized by the application loop.
#[derive(Clone, Debug)]
pub(crate) enum ThemeFileWork {
    Command(String),
    ProfileChanged,
}

impl AppearanceService {
    /// A service with no skin, capturing the start-up probe colours and the
    /// start-up polarity once. `/theme auto` restores that polarity.
    pub fn new(
        startup_colors: TerminalColors,
        startup_polarity: (Polarity, PolaritySource),
    ) -> Self {
        Self {
            state: AppearanceState::default(),
            startup_colors,
            startup_polarity,
            override_: None,
            generation: Arc::new(AtomicU64::new(0)),
            files: None,
            file_generation: 0,
            file_loading: false,
            file_commands: VecDeque::new(),
            looks: Looks::default(),
            preview: None,
        }
    }

    /// Show this look until it is replaced or cleared; the session's choices stay as they are.
    pub fn set_theme_preview(&mut self, preview: Option<ThemePreview>) {
        self.preview = preview;
    }

    /// The captured start-up probe colours. Nothing else writes them.
    pub fn startup_colors(&self) -> TerminalColors {
        self.startup_colors
    }

    /// Fold one input into the skin state.
    pub fn update(&mut self, input: AppearanceInput) -> AppearanceChange {
        self.state.update(input)
    }

    /// The current skin, if any.
    pub fn skin(&self) -> Option<&Skin> {
        self.state.skin()
    }

    /// The current skin's skipped values.
    pub fn skipped(&self) -> &[SkippedValue] {
        self.state.skipped()
    }

    /// The skin state, to hand back from a command run on a clone.
    pub fn skin_state(&self) -> &AppearanceState {
        &self.state
    }

    /// Take the skin state a command produced on a clone. A command's describe is at least as
    /// new as anything applied meanwhile.
    pub fn adopt(&mut self, state: AppearanceState) -> AppearanceChange {
        if state == self.state {
            return AppearanceChange::Unchanged;
        }
        self.state = state;
        AppearanceChange::Changed
    }

    /// The polarity in force, including the active profile's saved preference.
    pub fn polarity(&self) -> (Polarity, PolaritySource) {
        match self.override_ {
            Some(polarity) => (polarity, PolaritySource::Command),
            None => self.files.as_ref().map_or(self.startup_polarity, |files| {
                files.polarity(self.startup_polarity)
            }),
        }
    }

    pub(crate) fn startup_polarity(&self) -> (Polarity, PolaritySource) {
        self.startup_polarity
    }

    /// Set or clear the session polarity override. True when the theme changes.
    pub fn set_polarity_override(&mut self, override_: Option<Polarity>) -> bool {
        let before = self.polarity();
        self.override_ = override_;
        before != self.polarity()
    }

    /// The chosen background, if any.
    pub fn polarity_override(&self) -> Option<Polarity> {
        self.override_.or_else(|| {
            self.files
                .as_ref()
                .and_then(|files| files.background.map(Polarity::from))
        })
    }

    /// Adopt the selection prepared before the first frame.
    pub fn set_theme_files(&mut self, files: ThemeFileSession) {
        self.files = Some(files);
        self.looks.selection += 1;
    }

    /// Take the selection that did not answer in time at the start. False when a command or
    /// another profile came first, and the selection has to be read again.
    pub(crate) fn adopt_late_start(&mut self, files: ThemeFileSession) -> bool {
        let is_first = self.file_generation == 0
            && self.file_commands.is_empty()
            && self
                .files
                .as_ref()
                .is_some_and(|current| current.profile == files.profile);
        if is_first {
            self.set_theme_files(files);
        }
        is_first
    }

    /// Start to look whether the selected theme file changed. `None` when there is no file to
    /// look at, or a preview is in front. While another look or a command is at work the look
    /// waits for [`Self::is_look_waiting`].
    pub(crate) fn begin_look(&mut self) -> Option<ThemeLook> {
        let files = self.files.as_ref()?;
        if files.watched.is_empty() || self.preview.is_some() {
            return None;
        }
        self.looks.is_wanted = self.looks.is_open || self.file_loading;
        if self.looks.is_wanted {
            return None;
        }
        self.looks.is_open = true;
        Some(ThemeLook {
            selection: self.looks.selection,
            config_path: files.config_path.clone(),
            watched: files.watched.clone(),
            found: Vec::new(),
        })
    }

    pub(crate) fn is_look_waiting(&self) -> bool {
        self.looks.is_wanted && !self.looks.is_open && !self.file_loading
    }

    /// End a look, and give what there is to say and whether the theme changed.
    pub(crate) fn finish_look(&mut self, look: Option<ThemeLook>) -> (Vec<String>, bool) {
        self.looks.is_open = false;
        let Some(look) = look else {
            return (Vec::new(), false);
        };
        let is_current = look.selection == self.looks.selection && !self.file_loading;
        match &mut self.files {
            Some(files) if is_current => files.take_found(look.found),
            _ => {
                self.looks.is_wanted = true;
                (Vec::new(), false)
            }
        }
    }

    pub fn theme_files(&self) -> Option<&ThemeFileSession> {
        self.files.as_ref()
    }

    /// Update profile selection without reading a file on the loop.
    pub fn set_file_profile(&mut self, profile: &str) -> bool {
        let is_new = self
            .files
            .as_mut()
            .is_some_and(|files| files.set_profile(profile));
        self.looks.selection += u64::from(is_new);
        is_new
    }

    pub(crate) fn queue_file_work(&mut self, work: ThemeFileWork) {
        if let Some(files) = &self.files {
            self.file_commands.push_back((files.profile.clone(), work));
        }
    }

    /// Start one queued command from the last adopted selection.
    pub(crate) fn begin_file_request(&mut self) -> Option<(u64, ThemeFileSession, ThemeFileWork)> {
        if self.file_loading {
            return None;
        }
        let mut files = self.files.clone()?;
        let (profile, work) = self.file_commands.pop_front()?;
        files.set_profile(&profile);
        self.file_loading = true;
        self.file_generation = self.file_generation.wrapping_add(1);
        Some((self.file_generation, files, work))
    }

    pub(crate) fn file_loading(&self) -> bool {
        self.file_loading
    }

    pub fn file_generation(&self) -> u64 {
        self.file_generation
    }

    pub fn finish_file_request(&mut self, generation: u64) -> bool {
        if generation != self.file_generation {
            return false;
        }
        self.file_loading = false;
        true
    }

    pub fn adopt_file_result(
        &mut self,
        generation: u64,
        files: ThemeFileSession,
    ) -> Option<AppearanceChange> {
        let current = self.files.as_ref()?;
        if generation != self.file_generation || files.profile != current.profile {
            return None;
        }
        let changed = current.active != files.active || current.background != files.background;
        self.set_theme_files(files);
        Some(if changed {
            AppearanceChange::Changed
        } else {
            AppearanceChange::Unchanged
        })
    }

    /// The newest connection generation a reconnect describe was started for.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// Run `/theme <arg>`: set or clear the session polarity override. Returns the
    /// notice lines and whether the theme changed; sends nothing to Hermes.
    ///
    /// A bare `/theme` returns no lines: its report needs the resolved theme, which the screen
    /// holds.
    pub fn theme_command(&mut self, arg: &str) -> (Vec<String>, AppearanceChange) {
        let changed = |changed: bool| {
            if changed {
                AppearanceChange::Changed
            } else {
                AppearanceChange::Unchanged
            }
        };
        match arg.trim() {
            "" => (Vec::new(), AppearanceChange::Unchanged),
            "light" | "dark" => {
                let polarity = if arg.trim() == "light" {
                    Polarity::Light
                } else {
                    Polarity::Dark
                };
                let change = changed(self.set_polarity_override(Some(polarity)));
                (vec![theme_set_line(polarity)], change)
            }
            "auto" => {
                let change = changed(self.set_polarity_override(None));
                let (polarity, source) = self.startup_polarity;
                (
                    vec![background_restored_line(polarity, &source.label())],
                    change,
                )
            }
            _ => (vec![THEME_USAGE.to_owned()], AppearanceChange::Unchanged),
        }
    }

    /// Run `/skin` or `/skin <name>`, returning the notice lines.
    ///
    /// With a name, check Hermes's completions before saving and describing the skin. If the
    /// completion is inconclusive, preserve the previous setting for a possible rollback. Without
    /// a name, read and describe the current setting and list the available skins.
    pub async fn skin_command(
        &mut self,
        client: &Client,
        name: Option<&str>,
        session: Option<&str>,
        profile: &str,
    ) -> Vec<String> {
        match name {
            Some(name) => self.set_skin(client, name.trim(), session, profile).await,
            None => self.show_skin(client, session, profile).await,
        }
    }

    async fn set_skin(
        &mut self,
        client: &Client,
        name: &str,
        session: Option<&str>,
        profile: &str,
    ) -> Vec<String> {
        if !valid_skin_name(name) {
            return vec![SKIN_USAGE.to_owned()];
        }
        let exact = skin_names(client, &format!("/skin {name}"), session).await;
        let validation = match exact {
            Ok(names) if names.iter().any(|item| item == name) => Some(true),
            Ok(_) => {
                // Hermes omits an exact completion, so ask for the preceding prefix.
                let prefix = &name[..name.len() - 1];
                match skin_names(client, &format!("/skin {prefix}"), session).await {
                    Ok(names) if names.iter().any(|item| item == name) => Some(true),
                    Ok(names) if names.len() < 30 => Some(false),
                    Err(CallError::NotConnected) => return vec![NOT_REACHED.to_owned()],
                    _ => None,
                }
            }
            Err(CallError::NotConnected) => return vec![NOT_REACHED.to_owned()],
            Err(_) => None,
        };
        if validation == Some(false) {
            let mut lines = vec![format!("Hermes has no skin named \"{name}\".")];
            match skin_names(client, "/skin ", session).await {
                Ok(names) => lines.push(skins_line(&names, None)),
                Err(_) => lines.push("The list of skins could not be fetched.".to_owned()),
            }
            return lines;
        }
        if validation.is_none() {
            return vec!["The skin could not be checked, so nothing was changed.".to_owned()];
        }
        let mut params = Map::new();
        if let Some(session) = session {
            params.insert("session_id".to_owned(), json!(session));
        }
        params.insert("key".to_owned(), json!("skin"));
        params.insert("value".to_owned(), json!(name));
        let value = match call(client, "config.set", Value::Object(params)).await {
            Ok(result) => result
                .get("value")
                .and_then(Value::as_str)
                .map_or_else(|| name.to_owned(), str::to_owned),
            Err(CallError::Rpc(error)) => {
                let reason = reason(&error);
                let mut lines = vec![format!("Hermes refused to change the skin ({reason}).")];
                if reason == "permission_denied" {
                    lines.push(permission_line(&error));
                }
                return lines;
            }
            Err(error) if not_sent(&error) => return vec![NOT_REACHED.to_owned()],
            Err(_) => {
                return vec![
                    "The skin change may or may not have been saved. Run /skin to check."
                        .to_owned(),
                ];
            }
        };
        let success = format!(
            "Skin set to \"{value}\" for profile {profile}. Hermes windows with a session open on \
             this profile change too."
        );
        let mut lines = Vec::new();
        let payload = match describe(client).await {
            Ok(payload) => payload,
            Err(error) => {
                let why = match &error {
                    CallError::Rpc(error) => reason(error),
                    error if not_sent(error) => "not connected".to_owned(),
                    _ => "no answer".to_owned(),
                };
                lines.push(success);
                lines.push(format!(
                    "Talaria could not fetch the new skin ({why}). Run /skin to refresh."
                ));
                return lines;
            }
        };
        let change = self.update(AppearanceInput::Described {
            payload,
            requested: Some(value.clone()),
        });
        let unknown = matches!(change, AppearanceChange::UnknownSkin { .. });
        match (self.skin(), change) {
            (
                _,
                AppearanceChange::UnknownSkin {
                    requested, using, ..
                },
            ) => lines.push(format!(
                "Hermes has no skin named \"{requested}\"; it is using \"{using}\"."
            )),
            (None, _) => lines.push(format!(
                "Hermes sent no skin for \"{value}\", so Talaria uses its own colours."
            )),
            (Some(skin), _) if skin.name != value => {
                lines.push(format!("Hermes calls this skin \"{}\".", skin.name));
            }
            _ => {}
        }
        if !unknown {
            lines.insert(0, success);
        }
        lines
    }

    async fn show_skin(
        &mut self,
        client: &Client,
        session: Option<&str>,
        profile: &str,
    ) -> Vec<String> {
        let read_failed = |error: CallError| match error {
            CallError::Rpc(error) => format!(
                "Talaria could not read the skin from Hermes ({}).",
                reason(&error)
            ),
            error if not_sent(&error) => {
                "Talaria could not read the skin from Hermes (not connected).".to_owned()
            }
            _ => "Hermes did not answer. Run /skin again.".to_owned(),
        };
        let mut params = Map::new();
        params.insert("key".to_owned(), json!("skin"));
        if let Some(session) = session {
            params.insert("session_id".to_owned(), json!(session));
        }
        let configured = match call(client, "config.get", Value::Object(params)).await {
            Ok(result) => result
                .get("value")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or("default")
                .to_owned(),
            Err(error) => return vec![read_failed(error)],
        };
        let payload = match describe(client).await {
            Ok(payload) => payload,
            Err(error) => return vec![read_failed(error)],
        };
        self.update(AppearanceInput::Described {
            payload,
            requested: None,
        });
        let line = match self.skin() {
            None => "Skin: none. Hermes sent no skin, so Talaria uses its own colours.".to_owned(),
            Some(skin) if skin.name == "default" && configured != "default" => format!(
                "Skin: default. The profile asks for \"{configured}\", which Hermes could not \
                 find, so it uses default."
            ),
            Some(skin) if skin.name != configured => format!(
                "Skin: {} (Hermes profile {profile}, set as \"{configured}\")",
                skin.name
            ),
            Some(skin) => format!("Skin: {} (Hermes profile {profile})", skin.name),
        };
        let mut lines = vec![line];
        match skin_names(client, "/skin ", session).await {
            Ok(names) => lines.push(skins_line(
                &names,
                self.skin().map(|skin| skin.name.as_str()),
            )),
            Err(_) => lines.push("The list of skins could not be fetched.".to_owned()),
        }
        lines
    }

    /// Describe again after a reconnect, retrying once unless superseded.
    ///
    /// Any failure waits one second and tries once more, unless a newer connection has come up
    /// meanwhile (it runs its own describe). A second failure keeps the current skin quietly.
    pub async fn connection_opened(&mut self, client: &Client, generation: u64) {
        self.generation.fetch_max(generation, Ordering::SeqCst);
        for attempt in 0..2 {
            if attempt > 0 {
                tokio::time::sleep(DESCRIBE_RETRY).await;
                if self.generation() > generation {
                    return;
                }
            }
            if let Ok(payload) = describe(client).await {
                self.update(AppearanceInput::Handshake {
                    ready: None,
                    describe: Some(payload).filter(|payload| !payload.is_null()),
                });
                return;
            }
        }
    }

    /// Write `name` as the profile's skin and describe it, without the checks `/skin <name>`
    /// makes: the `/skin` selector offers only names Hermes listed.
    pub async fn preview_skin(
        &mut self,
        client: &Client,
        name: &str,
        session: Option<&str>,
    ) -> Result<(), SkinPreviewError> {
        let mut params = Map::new();
        if let Some(session) = session {
            params.insert("session_id".to_owned(), json!(session));
        }
        params.insert("key".to_owned(), json!("skin"));
        params.insert("value".to_owned(), json!(name));
        match call(client, "config.set", Value::Object(params)).await {
            Ok(_) => {}
            Err(CallError::Rpc(error)) => {
                return Err(SkinPreviewError::Refused(format!(
                    "Hermes refused to change the skin ({})",
                    reason(&error)
                )));
            }
            Err(error) if not_sent(&error) => {
                return Err(SkinPreviewError::Refused(
                    "Talaria could not reach Hermes".to_owned(),
                ));
            }
            Err(_) => {
                return Err(SkinPreviewError::Unknown(
                    "Hermes did not answer the skin change".to_owned(),
                ));
            }
        }
        if let Ok(payload) = describe(client).await {
            self.update(AppearanceInput::Described {
                payload,
                requested: Some(name.to_owned()),
            });
        }
        Ok(())
    }
}

/// Why a skin preview stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkinPreviewError {
    /// Nothing was written.
    Refused(String),
    /// The write may have happened.
    Unknown(String),
}

/// What the `/skin` selector lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkinChoices {
    /// The profile's skin setting, `default` when it is empty.
    pub configured: String,
    /// Each skin Hermes offers, with its description.
    pub items: Vec<(String, String)>,
}

/// Read the profile's skin setting and the skins Hermes offers, with their descriptions
/// (`complete.slash` gives each item's description as `meta`).
pub async fn skin_choices(client: &Client, session: Option<&str>) -> Result<SkinChoices, String> {
    let mut params = Map::new();
    params.insert("key".to_owned(), json!("skin"));
    if let Some(session) = session {
        params.insert("session_id".to_owned(), json!(session));
    }
    let configured = call(client, "config.get", Value::Object(params))
        .await
        .map_err(|_| "Talaria could not read the skin from Hermes.".to_owned())?
        .get("value")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("default")
        .to_owned();
    let mut params = Map::new();
    params.insert("text".to_owned(), json!("/skin "));
    if let Some(session) = session {
        params.insert("session_id".to_owned(), json!(session));
    }
    let result = call(client, "complete.slash", Value::Object(params))
        .await
        .map_err(|_| "The list of skins could not be fetched.".to_owned())?;
    let items = result
        .get("items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let name = item.get("text").and_then(Value::as_str)?.trim();
                    let meta = item.get("meta").and_then(Value::as_str).unwrap_or("");
                    valid_skin_name(name).then(|| (name.to_owned(), meta.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(SkinChoices { configured, items })
}

/// `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$`.
fn valid_skin_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && name.len() <= 64
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

/// Nothing reached Hermes.
fn not_sent(error: &CallError) -> bool {
    matches!(
        error,
        CallError::NotConnected | CallError::Encode | CallError::InvalidTimeout
    )
}

/// The refusal reason: `data.reason`, else the message, else `no reason given`.
fn reason(error: &RpcError) -> String {
    error
        .reason
        .clone()
        .or_else(|| Some(error.message.clone()).filter(|message| !message.is_empty()))
        .unwrap_or_else(|| "no reason given".to_owned())
}

/// Why a `permission_denied` refusal happened. An administrator-pinned key says why in
/// `data.detail`; without that, the connection lacks the right to change settings.
fn permission_line(error: &RpcError) -> String {
    match gateway_line(error, "detail") {
        Some(detail) => match gateway_line(error, "field") {
            Some(field) => format!("{field} is {detail}."),
            None => format!("This setting is {detail}."),
        },
        None => "This connection may not change settings.".to_owned(),
    }
}

/// The string `data.<key>` of a refusal as one line to show: its first line, without control or
/// other neutralized characters and without a closing full stop. `None` when nothing is left.
pub(crate) fn gateway_line(error: &RpcError, key: &str) -> Option<String> {
    let text = error.data.as_ref()?.get(key)?.as_str()?;
    let first = text.lines().next()?;
    let clean = talaria_core::text::sanitize_with_options(
        first,
        talaria_core::text::SanitizeOptions::DISPLAY,
        talaria_core::text::Replacement::Drop,
    );
    let clean = clean.trim().trim_end_matches('.').trim_end();
    (!clean.is_empty()).then(|| clean.to_owned())
}

async fn call(client: &Client, method: &str, params: Value) -> Result<Value, CallError> {
    client
        .call_raw(method, params, CallOptions { timeout: None })
        .await
}

async fn skin_names(
    client: &Client,
    text: &str,
    session: Option<&str>,
) -> Result<Vec<String>, CallError> {
    let mut params = Map::new();
    params.insert("text".to_owned(), json!(text));
    if let Some(session) = session {
        params.insert("session_id".to_owned(), json!(session));
    }
    let result = call(client, "complete.slash", Value::Object(params)).await?;
    let items = result
        .get("items")
        .and_then(Value::as_array)
        .ok_or(CallError::Encode)?;
    items
        .iter()
        .map(|item| {
            item.get("text")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or(CallError::Encode)
        })
        .collect()
}

fn skins_line(names: &[String], current: Option<&str>) -> String {
    let body = names
        .iter()
        .map(|name| {
            if current == Some(name.as_str()) {
                format!("{name} (current)")
            } else {
                name.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let partial = if names.len() == 30 {
        " The list may be partial."
    } else {
        ""
    };
    format!("Skins Hermes has: {body}.{partial}")
}

/// `runtime.describe {}` and its `skin`, raw; `null` when the result has none.
async fn describe(client: &Client) -> Result<Value, CallError> {
    let result = call(client, "runtime.describe", json!({})).await?;
    Ok(result.get("skin").cloned().unwrap_or(Value::Null))
}

/// The `/theme` report lines for a resolved theme.
pub fn theme_lines(report: &ThemeReport) -> Vec<String> {
    let skin = match (&report.skin, not_applied(report)) {
        (None, _) => "none".to_owned(),
        (Some(name), Some(reason)) => {
            let why = match reason {
                NotAppliedReason::ColoursOff => "colours off",
                NotAppliedReason::FollowOff => "follow_hermes_skin = false",
                NotAppliedReason::SixteenColours => "16-colour terminal",
            };
            format!("{name} (not applied: {why})")
        }
        (Some(name), None) => format!("{name} from Hermes"),
    };
    let (polarity, polarity_source) = report.polarity;
    let (depth, depth_source) = report.depth;
    let depth = match depth {
        ColorDepth::TrueColor => "24-bit",
        ColorDepth::Ansi256 => "256",
        ColorDepth::Ansi16 => "16",
        ColorDepth::None => "off",
    };
    let (motion, motion_source) = report.motion;
    let motion = match motion {
        talaria_core::appearance::Motion::Full => "full",
        talaria_core::appearance::Motion::Reduced => "reduced",
    };
    let mut lines = vec![
        "Theme".to_owned(),
        format!("  Skin: {skin}"),
        format!(
            "  Background: {} ({})",
            polarity_word(polarity),
            polarity_source.label()
        ),
        format!("  Colours: {depth} ({})", depth_source.label()),
        format!("  Motion: {motion} ({})", motion_source.label()),
    ];
    if !report.ignored.is_empty() {
        let shown: Vec<&str> = report.ignored.iter().take(3).map(String::as_str).collect();
        lines.push(format!(
            "  Ignored skin values: {} ({})",
            report.ignored.len(),
            shown.join(", ")
        ));
    }
    lines
}

fn polarity_word(polarity: Polarity) -> &'static str {
    match polarity {
        Polarity::Light => "light",
        Polarity::Dark => "dark",
    }
}

/// The `/theme light|dark` confirmation line.
pub fn theme_set_line(polarity: Polarity) -> String {
    format!(
        "Background set to {} for this session. Lines already in scrollback keep their colours.",
        polarity_word(polarity)
    )
}

/// The `/theme auto` line for the restored polarity and its source label.
pub fn background_restored_line(polarity: Polarity, source_label: &str) -> String {
    format!(
        "Background detection restored: {} ({source_label}).",
        polarity_word(polarity)
    )
}

/// The `/theme` usage line.
pub const THEME_USAGE: &str = "Usage: /theme [report|light|dark|auto|use [<id>]|new <id>|reload]";

/// The theme configuration and saved preferences for the active profile.
#[derive(Clone, Debug)]
pub struct ThemeFileSession {
    config_path: PathBuf,
    theme: crate::config::ThemeConfig,
    profile: String,
    saved_file: Option<String>,
    background: Option<Background>,
    active: Option<SelectedTheme>,
    /// The files to look at after a key press: the wanted one, and the one in use when the
    /// wanted one could not be read at the start.
    watched: Vec<Watched>,
}

#[derive(Clone, Debug)]
struct Watched {
    id: String,
    /// Chosen with `/theme`, not in `config.toml`.
    is_saved: bool,
    /// The version seen last. What was wrong with it has been said.
    version: Version,
}

/// One look at the selected theme file, which runs apart from the application loop.
#[derive(Debug)]
pub struct ThemeLook {
    selection: u64,
    config_path: PathBuf,
    watched: Vec<Watched>,
    found: Vec<(String, Found)>,
}

impl ThemeLook {
    pub(crate) fn run(mut self) -> Self {
        for watched in &self.watched {
            let found = watch::look(&self.config_path, &watched.id, &watched.version);
            let found = found.map(|found| (watched.id.clone(), found));
            self.found.extend(found);
        }
        self
    }
}

impl ThemeFileSession {
    pub fn new(config: PathBuf, theme: crate::config::ThemeConfig, profile: &str) -> Self {
        Self {
            config_path: config,
            theme,
            profile: profile.to_owned(),
            saved_file: None,
            background: None,
            active: None,
            watched: Vec::new(),
        }
    }

    /// The file chosen for this profile with `/theme use <id>`, if any.
    pub fn saved_choice(&self) -> Option<&str> {
        self.saved_file.as_deref()
    }

    /// The file the configuration selects for this profile, if any.
    pub fn configured_id(&self) -> Option<&str> {
        self.theme
            .profiles
            .get(&self.profile)
            .map(String::as_str)
            .or(self.theme.file.as_deref())
    }

    /// Resolve a saved background over the startup decision, honoring `TALARIA_THEME`.
    pub fn polarity(&self, startup: (Polarity, PolaritySource)) -> (Polarity, PolaritySource) {
        match self.background {
            Some(background) if startup.1 != PolaritySource::Environment => {
                (background.into(), PolaritySource::Command)
            }
            _ => startup,
        }
    }

    /// Talaria's `config.toml`, beside which the `themes` folder lives.
    pub fn config_path(&self) -> &std::path::Path {
        &self.config_path
    }

    pub fn selected_id(&self) -> Option<&str> {
        self.saved_choice().or_else(|| self.configured_id())
    }
    pub fn active_id(&self) -> Option<&str> {
        self.active.as_ref().map(|theme| theme.id.as_str())
    }
    pub fn file(&self) -> Option<&crate::theme_file::ThemeFile> {
        self.active.as_ref().map(|theme| &theme.file)
    }
    pub fn active_source(&self) -> Option<ThemeSource> {
        self.active.as_ref().map(|theme| theme.source)
    }
    pub fn startup(&mut self) -> Vec<String> {
        self.active = None;
        self.saved_file = None;
        self.watched.clear();
        let mut notices = Vec::new();
        let saved = selection::read(&self.config_path, &self.profile).unwrap_or_else(|error| {
            notices.push(error);
            selection::Selection::default()
        });
        self.background = saved.background;
        if let Err(error) = self.load_choice(saved.file.as_deref()) {
            notices.push(error);
            if saved.file.is_some() && saved.file.as_deref() != self.configured_id() {
                let wanted = std::mem::take(&mut self.watched);
                if let Err(error) = self.load_choice(None) {
                    notices.push(error);
                }
                self.watched.splice(0..0, wanted);
            }
        } else {
            self.saved_file = saved.file;
        }
        notices.extend(self.active_id().and_then(|id| self.reserved_notice(id)));
        notices
    }
    fn reserved_notice(&self, id: &str) -> Option<String> {
        if !crate::theme_file::reserved_id(id) {
            return None;
        }
        let parent = self
            .config_path
            .parent()
            .unwrap_or(std::path::Path::new("."));
        std::fs::symlink_metadata(parent.join("themes").join(format!("{id}.toml"))).ok()?;
        Some(format!(
            "themes/{id}.toml: reserved name; using the built-in theme."
        ))
    }
    pub fn set_profile(&mut self, profile: &str) -> bool {
        if self.profile == profile {
            return false;
        }
        self.profile = profile.to_owned();
        true
    }
    pub fn command(&mut self, argument: &str) -> (Vec<String>, AppearanceChange) {
        let words: Vec<_> = argument.split_whitespace().collect();
        let before = self.active.clone();
        let result = match words.as_slice() {
            ["use", id] if crate::theme_file::valid_id(id) => self.save_file(Some(id)),
            ["use"] => self.save_file(None),
            ["new", id] if crate::theme_file::valid_id(id) => {
                // A new file is written but not selected, and config.toml is not touched.
                let line = match crate::theme_file::write_scaffold(&self.config_path, id) {
                    Ok(_) => format!("Wrote themes/{id}.toml. Run /theme use {id}."),
                    Err(error) => error,
                };
                return (vec![line], AppearanceChange::Unchanged);
            }
            ["reload"] => self.reload(),
            _ => return (vec![THEME_USAGE.to_owned()], AppearanceChange::Unchanged),
        };
        if let Err(error) = result {
            return (vec![error], AppearanceChange::Unchanged);
        }
        let change = if self.active != before {
            AppearanceChange::Changed
        } else {
            AppearanceChange::Unchanged
        };
        let line = match &self.active {
            Some(theme) => match theme.source {
                ThemeSource::BuiltIn => format!("Theme: {} (built-in).", theme.id),
                ThemeSource::File => format!("Theme file: themes/{}.toml.", theme.id),
            },
            None => "Theme file selection cleared; using the configured skin behaviour.".to_owned(),
        };
        let mut lines = vec![line];
        if let ["use", _] = words.as_slice() {
            lines.push("Theme choice saved for this profile.".to_owned());
        }
        if let Some(notice) = self.active_id().and_then(|id| self.reserved_notice(id)) {
            lines.push(notice);
        }
        (lines, change)
    }

    /// Apply a queued command or load a different profile's preferences.
    pub(crate) fn run_work(
        &mut self,
        work: ThemeFileWork,
        startup: (Polarity, PolaritySource),
    ) -> Vec<String> {
        let argument = match work {
            ThemeFileWork::ProfileChanged => return self.startup(),
            ThemeFileWork::Command(argument) => argument,
        };
        let background = match argument.as_str() {
            "light" => Some(Background::Light),
            "dark" => Some(Background::Dark),
            "auto" => None,
            _ => return self.command(&argument).0,
        };
        if let Err(error) = selection::save(&self.config_path, &self.profile, |saved| {
            saved.background = background;
        }) {
            return vec![error];
        }
        self.background = background;
        match background {
            Some(background) => {
                let polarity = polarity_word(background.into());
                let mut lines = vec![format!("{polarity} background saved for this profile.")];
                if startup.1 == PolaritySource::Environment {
                    lines.push("TALARIA_THEME controls the background in this window.".to_owned());
                } else {
                    lines.push("Lines already in scrollback keep their colours.".to_owned());
                }
                lines
            }
            None => vec![background_restored_line(startup.0, &startup.1.label())],
        }
    }

    /// Take what a look found. A file that cannot be used changes nothing but the notices.
    fn take_found(&mut self, found: Vec<(String, Found)>) -> (Vec<String>, bool) {
        let before = self.active.clone();
        let mut notices = Vec::new();
        for (id, found) in found {
            let Some(index) = self.watched.iter().position(|watched| watched.id == id) else {
                continue;
            };
            let is_gone = found.version == Version::Absent;
            self.watched[index].version = found.version;
            match found.file {
                None => {}
                Some(Ok(file)) => {
                    if self.watched[index].is_saved {
                        self.saved_file = Some(id.clone());
                    }
                    self.active = Some(SelectedTheme {
                        id,
                        source: ThemeSource::File,
                        file,
                    });
                    // The wanted file is in use, so the one that stood in for it is not.
                    self.watched.truncate(index + 1);
                }
                Some(Err(_)) if is_gone => notices.push(format!(
                    "themes/{id}.toml is gone. The theme in use stays, and the file is read \
                     again when it is back."
                )),
                // The words about a mistake can take several lines.
                Some(Err(error)) => notices.push(format!("The theme in use stays. {error}")),
            }
        }
        (notices, self.active != before)
    }

    fn save_file(&mut self, id: Option<&str>) -> Result<(), String> {
        let (watched, active) = self.resolve_choice(id);
        let active = active?;
        let id = id.map(str::to_owned);
        selection::save(&self.config_path, &self.profile, |saved| {
            saved.file.clone_from(&id);
        })?;
        self.saved_file = id;
        self.active = active;
        self.watched = watched.into_iter().collect();
        Ok(())
    }

    fn reload(&mut self) -> Result<(), String> {
        let saved = selection::read(&self.config_path, &self.profile)?;
        self.load_choice(saved.file.as_deref())?;
        self.saved_file = saved.file;
        self.background = saved.background;
        Ok(())
    }

    /// Use the saved or the configured theme. On an error the theme in use stays, and the file
    /// is watched when it is the one that was watched before or when nothing is in use.
    fn load_choice(&mut self, saved: Option<&str>) -> Result<(), String> {
        let (watched, active) = self.resolve_choice(saved);
        match active {
            Ok(active) => {
                self.active = active;
                self.watched = watched.into_iter().collect();
                Ok(())
            }
            Err(error) => {
                if let Some(watched) = watched {
                    match self.watched.first_mut() {
                        Some(first) if first.id == watched.id => *first = watched,
                        Some(_) => {}
                        None if self.active.is_none() => self.watched.push(watched),
                        None => {}
                    }
                }
                Err(error)
            }
        }
    }

    fn resolve_choice(
        &self,
        saved: Option<&str>,
    ) -> (Option<Watched>, Result<Option<SelectedTheme>, String>) {
        let Some(id) = saved.or_else(|| self.configured_id()) else {
            return (None, Ok(None));
        };
        let (version, theme) = crate::theme_file::load_selection(&self.config_path, id);
        let watched = version.map(|version| Watched {
            id: id.to_owned(),
            is_saved: saved.is_some(),
            version,
        });
        (watched, theme.map(Some))
    }
}

/// The selection a slow disk had not answered with when the start went on.
pub type LateThemeFiles = tokio::sync::oneshot::Receiver<(ThemeFileSession, Vec<String>)>;

/// The theme selection at the start of the program.
pub struct ThemeStart {
    pub files: ThemeFileSession,
    pub notices: Vec<String>,
    pub late: Option<LateThemeFiles>,
}

/// How long the start waits for the theme files.
const START_WAIT: Duration = Duration::from_secs(2);

/// Read the selection before the first frame, but let no disk hold the start for long.
pub fn start_theme_files(runtime: &tokio::runtime::Runtime, files: ThemeFileSession) -> ThemeStart {
    start_with(runtime, files, START_WAIT, ThemeFileSession::startup)
}

fn start_with(
    runtime: &tokio::runtime::Runtime,
    files: ThemeFileSession,
    limit: Duration,
    read: impl FnOnce(&mut ThemeFileSession) -> Vec<String> + Send + 'static,
) -> ThemeStart {
    let (sender, mut late) = tokio::sync::oneshot::channel();
    let mut started = files.clone();
    // A thread of its own, so that a disk that never answers does not hold the end either.
    let thread = std::thread::Builder::new().name("theme-start".to_owned());
    let spawned = thread.spawn(move || {
        let notices = read(&mut started);
        let _ = sender.send((started, notices));
    });
    let answer = runtime.block_on(async { tokio::time::timeout(limit, &mut late).await });
    match answer {
        Ok(Ok((files, notices))) => ThemeStart {
            files,
            notices,
            late: None,
        },
        Ok(Err(_)) => ThemeStart {
            files,
            notices: vec!["The theme could not be read. Run /theme reload to try again.".into()],
            late: None,
        },
        Err(_) => ThemeStart {
            files,
            notices: vec![format!(
                "The theme files did not answer within {} seconds, so Talaria starts with its \
                 default look. The theme is used as soon as they answer.",
                limit.as_secs()
            )],
            late: spawned.is_ok().then_some(late),
        },
    }
}

/// Additional report lines for a resolved theme.
pub fn theme_file_lines(report: &ThemeFileReport) -> Vec<String> {
    let mut lines = vec![
        match report.source {
            Some(ThemeSource::BuiltIn) => format!("  Source: built-in ({})", report.file),
            Some(ThemeSource::File) => format!("  File: themes/{}.toml", report.file),
            None => format!("  Theme: {}", report.file),
        },
        format!("  Base: {}", report.base),
        format!(
            "  Hermes skin: {}",
            if report.skin_participates {
                "participates"
            } else {
                "not applied"
            }
        ),
        "  Sources:".to_owned(),
    ];
    for (token, fields) in &report.sources {
        let fields = fields
            .iter()
            .map(|(field, source)| format!("{field}={source}"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("    {token}: {fields}"));
    }
    lines.extend(
        report
            .warnings
            .iter()
            .map(|warning| format!("  Warning: {warning}")),
    );
    if !report.unknown_contrast.is_empty() {
        lines.push(format!(
            "  Contrast unknown: {}",
            report.unknown_contrast.join(", ")
        ));
    }
    lines
}

/// The reason a skin is not applied, if any, from a resolved report.
pub fn not_applied(report: &ThemeReport) -> Option<NotAppliedReason> {
    report.not_applied
}

/// What the screen needs to resolve the theme: the skin and the polarity in force.
#[derive(Debug, Clone, Copy)]
pub struct AppearanceView<'a> {
    /// The current skin, if any.
    pub skin: Option<&'a Skin>,
    /// The current skin's skipped values.
    pub skipped: &'a [SkippedValue],
    /// The session override, else the start-up decision.
    pub polarity: (Polarity, PolaritySource),
    /// The last valid selected file, if any.
    pub file: Option<&'a crate::theme_file::ThemeFile>,
    /// The identifier of the last valid selected file.
    pub file_id: Option<&'a str>,
    /// The loader's source for the active selection. A transient file preview has none.
    pub file_source: Option<ThemeSource>,
    /// The `/theme` selector is showing a look that is not in force. Rows committed meanwhile
    /// keep the look in force.
    pub previewing: bool,
}

impl AppearanceView<'_> {
    /// Attach the selected identifier and source to the renderer's style report.
    pub fn identify_theme_report(&self, report: &mut ThemeFileReport) {
        if let Some(id) = self.file_id {
            id.clone_into(&mut report.file);
        }
        report.source = self.file_source;
    }
}

impl AppearanceService {
    /// The inputs the screen resolves the theme from.
    pub fn view(&self) -> AppearanceView<'_> {
        let (file, file_id, file_source) = match &self.preview {
            Some(ThemePreview::File(file)) => (
                file.as_ref().map(|(_, file)| file),
                file.as_ref().map(|(id, _)| id.as_str()),
                None,
            ),
            _ => (
                self.files.as_ref().and_then(ThemeFileSession::file),
                self.files.as_ref().and_then(ThemeFileSession::active_id),
                self.files
                    .as_ref()
                    .and_then(ThemeFileSession::active_source),
            ),
        };
        let polarity = match self.preview {
            Some(ThemePreview::Background(Some(polarity))) => (polarity, PolaritySource::Command),
            Some(ThemePreview::Background(None)) => self.startup_polarity,
            _ => self.polarity(),
        };
        AppearanceView {
            skin: self.skin(),
            skipped: self.skipped(),
            polarity,
            file,
            file_id,
            file_source,
            previewing: self.preview.is_some(),
        }
    }
}

/// `/skin` before the connection is up: the usage line for a bad name, otherwise the line for a
/// call that never reached Hermes.
pub fn offline_skin_lines(name: Option<&str>) -> Vec<String> {
    match name.map(str::trim) {
        Some(name) if !valid_skin_name(name) => vec![SKIN_USAGE.to_owned()],
        Some(_) => vec![NOT_REACHED.to_owned()],
        None => vec!["Talaria could not read the skin from Hermes (not connected).".to_owned()],
    }
}

#[cfg(test)]
mod permission_tests {
    use super::permission_line;
    use hermes_client::rpc::RpcError;
    use serde_json::{Value, json};

    fn denied(data: Value) -> RpcError {
        RpcError {
            code: 4001,
            message: "configuration refused".to_owned(),
            reason: Some("permission_denied".to_owned()),
            data: Some(data),
        }
    }

    #[test]
    fn a_managed_key_names_itself_and_its_reason() {
        let error = denied(
            json!({"reason": "permission_denied", "field": "display.skin",
            "detail": "managed by your administrator."}),
        );
        assert_eq!(
            permission_line(&error),
            "display.skin is managed by your administrator."
        );
    }

    #[test]
    fn a_detail_without_a_field_speaks_of_the_setting() {
        let error = denied(json!({"reason": "permission_denied",
            "detail": "\u{1b}[31mlocked by policy\nsecond line"}));
        assert_eq!(
            permission_line(&error),
            "This setting is [31mlocked by policy."
        );
    }

    #[test]
    fn a_missing_blank_or_unreadable_detail_keeps_the_connection_explanation() {
        for data in [
            json!({"reason": "permission_denied", "field": "display.skin"}),
            json!({"reason": "permission_denied", "field": "display.skin", "detail": " \n x"}),
            json!({"reason": "permission_denied", "detail": 42}),
        ] {
            assert_eq!(
                permission_line(&denied(data)),
                "This connection may not change settings."
            );
        }
    }
}

#[cfg(test)]
mod theme_look_tests {
    use std::fs;
    use std::sync::mpsc;

    use super::*;

    const RED: &str = "schema = 1\n[palette]\naccent = '#ff0000'\n";
    const GREEN: &str = "schema = 1\nname = 'green'\n[palette]\naccent = '#00ff00'\n";

    /// A service whose configured theme is `themes/mine.toml`.
    fn service(theme: &str) -> (tempfile::TempDir, AppearanceService) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("themes")).unwrap();
        fs::write(dir.path().join("themes/mine.toml"), RED).unwrap();
        let config = crate::config::parse(&format!("[theme]\nfile = '{theme}'\n")).config;
        let path = dir.path().join("config.toml");
        let mut files = ThemeFileSession::new(path, config.theme, "fixture");
        files.startup();
        let mut service = AppearanceService::new(
            TerminalColors::default(),
            (Polarity::Dark, PolaritySource::Default),
        );
        service.set_theme_files(files);
        (dir, service)
    }

    fn write(dir: &tempfile::TempDir, text: &str) {
        fs::write(dir.path().join("themes/mine.toml"), text).unwrap();
    }

    fn name(service: &AppearanceService) -> Option<&str> {
        service.theme_files()?.file()?.name.as_deref()
    }

    #[test]
    fn a_look_that_hangs_holds_no_command_and_no_second_look() {
        let (dir, mut service) = service("mine");
        let hanging = service.begin_look().expect("a file to look at");
        for _ in 0..100 {
            assert!(service.begin_look().is_none(), "one look at a time");
        }
        assert!(!service.file_loading(), "the end does not wait for a look");
        write(&dir, GREEN);
        service.queue_file_work(ThemeFileWork::Command("reload".into()));
        let (generation, mut files, work) = service.begin_file_request().expect("not held");
        let lines = files.run_work(work, service.startup_polarity());
        assert_eq!(lines, ["Theme file: themes/mine.toml."]);
        assert!(service.finish_file_request(generation));
        service.adopt_file_result(generation, files);
        assert_eq!(name(&service), Some("green"));

        // The disk answers at last. What it says of the old selection is dropped, and the keys
        // that were pressed meanwhile get their look.
        write(&dir, RED);
        assert_eq!(service.finish_look(Some(hanging.run())), (vec![], false));
        assert_eq!(name(&service), Some("green"));
        assert!(service.is_look_waiting());
        let look = service.begin_look().unwrap();
        assert_eq!(service.finish_look(Some(look.run())), (vec![], true));
        assert_eq!(name(&service), None);
        assert!(!service.is_look_waiting());
    }

    #[test]
    fn there_is_no_look_for_a_built_in_theme_or_behind_a_preview() {
        for theme in ["ember", "nord"] {
            let (_dir, mut service) = service(theme);
            assert_eq!(
                service.theme_files().unwrap().active_source(),
                Some(ThemeSource::BuiltIn),
                "{theme}"
            );
            assert!(service.begin_look().is_none(), "{theme}");
        }
        let (dir, mut service) = service("mine");
        let look = service.begin_look().unwrap();
        service.set_theme_preview(Some(ThemePreview::File(None)));
        write(&dir, GREEN);
        service.finish_look(Some(look.run()));
        assert!(service.view().file.is_none(), "the preview stays in front");
        assert!(service.begin_look().is_none());
        service.set_theme_preview(None);
        assert_eq!(service.view().file.unwrap().name.as_deref(), Some("green"));
    }

    #[test]
    fn the_wanted_file_and_the_one_that_stands_in_are_both_looked_at() {
        let (dir, mut service) = service("mine");
        fs::write(dir.path().join("themes/other.toml"), "schema = 999\n").unwrap();
        let path = dir.path().join("theme-selection.json");
        fs::write(path, r#"{"fixture":{"file":"other"}}"#).unwrap();
        let mut files = service.theme_files().unwrap().clone();
        assert_eq!(files.startup().len(), 1);
        service.set_theme_files(files);
        write(&dir, GREEN);
        let look = service.begin_look().unwrap();
        assert_eq!(service.finish_look(Some(look.run())), (vec![], true));
        assert_eq!(name(&service), Some("green"));
        fs::write(dir.path().join("themes/other.toml"), RED).unwrap();
        let look = service.begin_look().unwrap();
        assert_eq!(service.finish_look(Some(look.run())), (vec![], true));
        let files = service.theme_files().unwrap();
        assert_eq!(files.active_id(), Some("other"));
        assert_eq!(files.saved_choice(), Some("other"));
        // Now only the chosen file counts.
        write(&dir, RED);
        let look = service.begin_look().unwrap();
        assert_eq!(service.finish_look(Some(look.run())), (vec![], false));
    }

    #[test]
    fn a_start_goes_on_without_a_disk_that_does_not_answer() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let (_dir, mut service) = service("mine");
        let read = service.theme_files().unwrap().clone();
        let fresh = ThemeFileSession::new(read.config_path.clone(), read.theme.clone(), "fixture");
        let (disk, answer) = mpsc::channel::<()>();
        let start = start_with(
            &runtime,
            fresh.clone(),
            Duration::from_millis(20),
            move |files| {
                let _ = answer.recv_timeout(Duration::from_secs(30));
                files.startup()
            },
        );
        assert_eq!(start.files.active_id(), None);
        assert_eq!(start.notices.len(), 1);
        assert!(start.notices[0].contains("did not answer"));
        service.set_theme_files(start.files);
        assert!(
            service.begin_look().is_none(),
            "there is nothing to compare"
        );
        disk.send(()).unwrap();
        let late = start.late.expect("the answer is still awaited");
        let (files, notices) = runtime.block_on(late).unwrap();
        assert_eq!(notices, Vec::<String>::new());
        assert!(service.adopt_late_start(files.clone()));
        assert_eq!(service.theme_files().unwrap().active_id(), Some("mine"));

        // After a command the late answer may be older than the choice.
        service.queue_file_work(ThemeFileWork::Command("use ember".into()));
        assert!(!service.adopt_late_start(files));

        let start = start_theme_files(&runtime, fresh);
        assert_eq!(start.files.active_id(), Some("mine"));
        assert!(start.notices.is_empty() && start.late.is_none());
    }
}
