//! Removing and updating what is installed, and the sources of the skill hub.
//!
//! Hermes removes and updates in the background, and the end of that work does not say what
//! happened. So "Removed" and "Updated" come only from a list that was read afterwards.

use super::*;

pub(super) const REPORTED: &str = "update reported";
const NOT_REPORTED: &str = "no update reported";

#[derive(Debug, Default)]
pub(super) struct Manage {
    look_generation: u64,
    looking: Option<CapTab>,
    /// Folders of the hub skills that the last look named. `None` before the first look.
    skills: Option<Vec<String>>,
    plugins: Option<Vec<PluginUpdate>>,
    /// The source a search goes to. `None` is all of them.
    pub(super) source: Option<HubSource>,
    pub(super) picker: Option<Picker>,
    sources_generation: u64,
    pub(super) message_scroll: usize,
    pub(super) page: super::toolset::Page,
}
#[derive(Debug, Default)]
pub(super) struct Picker {
    pub(super) selected: usize,
    /// `None` until Hermes answered.
    sources: Option<Vec<HubSource>>,
}
#[derive(Clone, Debug)]
pub(super) struct PluginUpdateWrite {
    pub(super) name: String,
    /// The folder, which Hermes takes as the name before any other.
    sent: String,
    /// The version that Hermes named before the update, as it named it.
    before: String,
    from: String,
    to: String,
    from_catalog: bool,
    asks_for_rights: bool,
    accept_rights: bool,
    accept_scan: bool,
    shown: Rights,
    /// The commit that the question about more rights was about.
    shown_sha: String,
}

impl Manage {
    pub(super) fn source_id(&self) -> Option<String> {
        self.source.as_ref().map(|source| source.id.clone())
    }
    pub(super) fn plugin_update(&self, row: &PluginRow) -> Option<&PluginUpdate> {
        find_update(self.plugins.as_deref()?, row)
    }
}

fn find_update<'a>(updates: &'a [PluginUpdate], row: &PluginRow) -> Option<&'a PluginUpdate> {
    if !updatable(row) {
        return None;
    }
    let name = row.folder.as_deref().unwrap_or(&row.name);
    updates.iter().find(|update| update.name == name)
}
/// Hermes looks only for updates of plugins that a person installed in the profile.
fn updatable(row: &PluginRow) -> bool {
    matches!(row.source, PluginSource::User | PluginSource::Git)
}

/// A version, a commit or both. Hermes names a commit in full; seven characters are enough.
fn version_text(version: &str, id: &str) -> String {
    let commit = (id.len() >= 12 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| &id[..7]);
    match (version, commit) {
        ("", Some(commit)) => format!("commit {commit}"),
        (version, Some(commit)) => format!("{version} ({commit})"),
        ("", None) if id.is_empty() => "an unknown version".into(),
        (version, None) if id.is_empty() => version.into(),
        _ => id.into(),
    }
}
fn versions(row: &PluginRow, update: &PluginUpdate) -> (String, String) {
    (
        version_text(&row.version, &update.current),
        version_text(&row.catalog_version, &update.latest),
    )
}
/// The state of a plugin after a look, short enough for a row.
pub(super) fn update_state(row: &PluginRow, update: &PluginUpdate) -> String {
    match update.available {
        Some(true) => format!("update: {}", versions(row, update).1),
        Some(false) if update.reason.is_empty() => "up to date".into(),
        Some(false) => "no update".into(),
        None => "can't tell".into(),
    }
}
/// The end of an answer from Hermes as a sentence, never with a full path.
fn said(text: &str) -> String {
    let text = hide_paths(text);
    let text = text.trim();
    if text.is_empty() {
        "nothing.".into()
    } else if text.ends_with(['.', '!', '?', ')']) {
        text.into()
    } else {
        format!("{text}.")
    }
}

impl CapabilitiesState {
    /// The arguments of every sentence about how a change ended.
    pub(super) fn outcome_args(&self, kind: &WriteKind) -> TextArgs {
        let mut a = self.args();
        a.name = kind.name().into();
        a.label = match kind.tab() {
            CapTab::Skills => "skill",
            CapTab::Toolsets => "toolset",
            _ => "plugin",
        }
        .into();
        a
    }
    fn progress(&mut self, text: String, effects: &mut Vec<CapEffect>) {
        self.notice(text, effects);
        self.message_persistent = true;
    }
    /// A sentence for this screen only: it answers a key and changes nothing.
    pub(super) fn say(&mut self, text: &str) {
        self.message = text.lines().map(str::to_owned).collect();
        self.message_persistent = false;
    }
    fn ask(&mut self, dialog: Dialog, message: Vec<String>) {
        self.message = message
            .iter()
            .flat_map(|text| text.lines())
            .map(str::to_owned)
            .collect();
        self.manage.message_scroll = 0;
        self.dialog = Some(dialog);
    }

    // Removing a skill from the hub.

    pub(super) fn ask_skill_removal(&mut self, effects: &mut Vec<CapEffect>) {
        if self.busy(effects) {
            return;
        }
        let Some(row) = self.selected_skill().cloned() else {
            return;
        };
        let twins: Vec<_> = self
            .skills()
            .iter()
            .filter(|other| {
                (&other.name, &other.path) != (&row.name, &row.path)
                    && short_name(&other.name) == short_name(&row.name)
            })
            .collect();
        let mut a = self.args();
        a.name = row.name.clone();
        // With two skills of one name, Hermes lists both as learned, so it alone can answer.
        let blocked = match &row.provenance {
            Provenance::Hub => None,
            Provenance::Local if !twins.is_empty() => None,
            Provenance::Local => Some(CapText::LearnedRemove),
            Provenance::Bundled => Some(CapText::BundledRemove),
            Provenance::External => Some(CapText::ExternalRemove),
            Provenance::Other(_) => Some(CapText::UnknownRemove),
        };
        if let Some(kind) = blocked {
            self.notice(self.formatted(kind, &a), effects);
            return;
        }
        // The hub knows a skill by its folder. Its listed name can be the name of another one.
        let sent = match &row.folder {
            Some(folder) if row.provenance == Provenance::Hub => folder.clone(),
            _ => row.name.clone(),
        };
        if sent != row.name && row.provenance == Provenance::Hub {
            a.key = sent.clone();
        }
        if !twins.is_empty() {
            a.reason = "Another skill has the same name. Hermes goes by the name only and decides which one it removes.".into();
        }
        let question = self.formatted(CapText::ConfirmRemoveSkill, &a);
        self.ask(
            Dialog::RemoveSkill {
                name: row.name,
                sent,
            },
            vec![question],
        );
    }
    pub(super) fn remove_skill(
        &mut self,
        name: String,
        sent: String,
        effects: &mut Vec<CapEffect>,
    ) {
        let mut a = self.args();
        a.name = name.clone();
        self.progress(self.formatted(CapText::RemovingSkill, &a), effects);
        self.begin(
            WriteKind::RemoveSkill(name),
            |op_id, profile| CapEffect::RemoveSkill {
                profile,
                op_id,
                name: sent,
            },
            effects,
        );
    }
    /// What the list read after a removal says. Nothing else counts, not even the exit code.
    pub(super) fn removal_text(
        &self,
        listed: bool,
        removed: CapText,
        lost: bool,
        receipt: &WriteReceipt,
        mut a: TextArgs,
    ) -> String {
        if !listed {
            let mut text = self.formatted(removed, &a);
            if lost {
                text.push('\n');
                text.push_str(&self.formatted(CapText::RemovedAnswerLost, &a));
            }
            return text;
        }
        if lost {
            return self.formatted(CapText::RemovalUnknownListed, &a);
        }
        let action = receipt.action.as_deref();
        a.message = said(action.map_or("", |action| &action.last_line));
        self.formatted(
            if action.is_some_and(|action| !action.succeeded) {
                CapText::NotRemoved
            } else {
                CapText::StillListed
            },
            &a,
        )
    }
    fn skills(&self) -> &[SkillRow] {
        match &self.slots[0].data {
            Some(CapData::Skills(rows)) => rows,
            _ => &[],
        }
    }
    fn plugins(&self) -> &[PluginRow] {
        match &self.slots[3].data {
            Some(CapData::Plugins(rows)) => rows,
            _ => &[],
        }
    }

    // Looking for updates.

    /// `None` before the first look, and for a skill that did not come from the hub.
    pub(super) fn skill_update(&self, row: &SkillRow) -> Option<&'static str> {
        let reported = self.manage.skills.as_ref()?;
        (row.provenance == Provenance::Hub).then(|| {
            if reported.contains(hub_name(row)) {
                REPORTED
            } else {
                NOT_REPORTED
            }
        })
    }
    pub(super) fn plugin_update_lines(&self, row: &PluginRow) -> Vec<String> {
        let Some(update) = self.manage.plugin_update(row) else {
            return if row.update_available && updatable(row) {
                vec!["An update is available. Press u to look for updates.".into()]
            } else if row.update_available {
                vec!["An update is available.".into()]
            } else {
                Vec::new()
            };
        };
        let (current, latest) = versions(row, update);
        let mut lines = vec![match update.available {
            Some(true) => format!("Installed: {current}. New: {latest}. Press u to update it."),
            Some(false) if update.reason.is_empty() => format!("Up to date: {current}."),
            Some(false) => format!("No update for {current}: {}", said(&update.reason)),
            None => format!(
                "Installed: {current}. Hermes can't tell if there is an update: {}",
                said(&update.reason)
            ),
        }];
        if update.available == Some(true) {
            if !update.needs_hermes.is_empty() {
                lines.push(format!(
                    "The new version needs Hermes {}.",
                    update.needs_hermes
                ));
            }
            if !update.reason.is_empty() {
                lines.push(format!("Hermes says: {}", said(&update.reason)));
            }
        }
        lines.iter().map(|line| self.display(line)).collect()
    }
    pub(super) fn update_key(&mut self, effects: &mut Vec<CapEffect>) {
        if self.catalog || !matches!(self.tab, CapTab::Skills | CapTab::Plugins) {
            return;
        }
        if self.busy(effects) {
            return;
        }
        if self.manage.looking == Some(self.tab) {
            self.say(&self.text(CapText::LookingForUpdates));
            return;
        }
        let asked = match self.tab {
            CapTab::Skills => self.ask_skill_update(),
            _ => self.ask_plugin_update(),
        };
        if !asked {
            self.look_for_updates(effects);
        }
    }
    fn look_for_updates(&mut self, effects: &mut Vec<CapEffect>) {
        let any = match self.tab {
            CapTab::Skills => self
                .skills()
                .iter()
                .any(|row| row.provenance == Provenance::Hub),
            _ => self.plugins().iter().any(updatable),
        };
        if !any {
            self.say(&self.text(CapText::NothingFromHub));
            return;
        }
        self.manage.look_generation += 1;
        self.manage.looking = Some(self.tab);
        self.say(&self.text(CapText::LookingForUpdates));
        effects.push(CapEffect::LookForUpdates {
            profile: self.profile.clone(),
            tab: self.tab,
            generation: self.manage.look_generation,
        });
    }
    pub(super) fn updates_found(
        &mut self,
        tab: CapTab,
        generation: u64,
        result: Result<UpdateLook, CapError>,
        effects: &mut Vec<CapEffect>,
    ) {
        if generation != self.manage.look_generation || self.manage.looking != Some(tab) {
            return;
        }
        self.manage.looking = None;
        match result {
            Ok(look) => {
                let text = self.look_text(&look);
                self.keep_look(look);
                // A question that waits for a yes stays on the screen.
                if self.tab == tab && self.dialog.is_none() && self.write.is_none() {
                    self.say(&text);
                }
            }
            Err(error) => {
                let mut a = self.args();
                a.message = match &error {
                    CapError::Timeout { .. } | CapError::TimedOut => {
                        "Hermes did not answer in time".into()
                    }
                    CapError::Dropped { .. } | CapError::Unknown => {
                        "the connection was lost".into()
                    }
                    _ => hide_paths(error_detail(&error).trim_end_matches('.')),
                };
                let text = match &error {
                    CapError::Timeout { .. }
                    | CapError::TimedOut
                    | CapError::Dropped { .. }
                    | CapError::Unknown
                    | CapError::Refused { .. }
                    | CapError::Server { .. } => self.formatted(CapText::LookFailed, &a),
                    CapError::Rpc { code, .. } if !matches!(code, -32601 | 4001 | 4064) => {
                        self.formatted(CapText::LookFailed, &a)
                    }
                    _ => error_text(&error, tab, &self.profile, "", false),
                };
                if self.dialog.is_none() {
                    self.notice(text, effects);
                } else {
                    effects.push(CapEffect::Notice(text));
                }
            }
        }
    }
    fn look_text(&self, look: &UpdateLook) -> String {
        let mut a = self.args();
        match look {
            UpdateLook::Skills(reported) => {
                a.tab = CapTab::Skills;
                let hub: Vec<_> = self
                    .skills()
                    .iter()
                    .filter(|row| row.provenance == Provenance::Hub)
                    .collect();
                a.number = hub.len();
                a.sources = hub
                    .iter()
                    .filter(|row| reported.contains(hub_name(row)))
                    .map(|row| row.name.clone())
                    .collect();
                a.warnings = reported
                    .iter()
                    .filter(|name| !hub.iter().any(|row| hub_name(row) == *name))
                    .cloned()
                    .collect();
                self.formatted(CapText::SkillUpdates, &a)
            }
            UpdateLook::Plugins { updates, rows } => {
                let rows = if rows.is_empty() {
                    self.plugins()
                } else {
                    rows
                };
                for row in rows.iter().filter(|row| updatable(row)) {
                    let state = find_update(updates, row).and_then(|update| update.available);
                    a.counts[match state {
                        Some(true) => 0,
                        Some(false) => 1,
                        None => 2,
                    }] += 1;
                }
                self.formatted(CapText::PluginUpdates, &a)
            }
        }
    }
    fn keep_look(&mut self, look: UpdateLook) {
        match look {
            UpdateLook::Skills(names) => self.manage.skills = Some(names),
            UpdateLook::Plugins { updates, rows } => {
                self.manage.plugins = Some(updates);
                if !rows.is_empty() && self.write.is_none() {
                    self.show_data(CapTab::Plugins, CapData::Plugins(rows));
                }
            }
        }
    }

    // Updating one skill.

    fn ask_skill_update(&mut self) -> bool {
        let Some(row) = self
            .selected_skill()
            .filter(|row| self.skill_update(row) == Some(REPORTED))
        else {
            return false;
        };
        let (name, sent) = (row.name.clone(), hub_name(row).clone());
        let mut a = self.args();
        a.name = name.clone();
        let question = self.formatted(CapText::ConfirmUpdateSkill, &a);
        self.ask(Dialog::UpdateSkill { name, sent }, vec![question]);
        true
    }
    pub(super) fn update_skill(
        &mut self,
        name: String,
        sent: String,
        effects: &mut Vec<CapEffect>,
    ) {
        let mut a = self.args();
        a.name = name.clone();
        self.progress(self.formatted(CapText::UpdatingSkill, &a), effects);
        let send_name = sent.clone();
        self.begin(
            WriteKind::UpdateSkill { name, sent },
            |op_id, profile| CapEffect::UpdateSkill {
                profile,
                op_id,
                name: send_name,
            },
            effects,
        );
    }

    // Updating one plugin.

    fn ask_plugin_update(&mut self) -> bool {
        let Some(row) = self.selected_plugin() else {
            return false;
        };
        let Some(update) = self
            .manage
            .plugin_update(&row)
            .filter(|update| update.available == Some(true))
        else {
            return false;
        };
        let (from, to) = versions(&row, update);
        let from_catalog = row.catalog_name.is_some() || row.catalog_tier.is_some();
        let trusted =
            row.catalog_tier.as_deref() == Some("official") && row.status == PluginStatus::Enabled;
        let write = Box::new(PluginUpdateWrite {
            sent: row.folder.clone().unwrap_or_else(|| row.name.clone()),
            before: update.current.clone(),
            name: row.name,
            from,
            to,
            from_catalog,
            asks_for_rights: from_catalog && !trusted,
            accept_rights: false,
            accept_scan: false,
            shown: Rights::default(),
            shown_sha: String::new(),
        });
        let question = self.formatted(CapText::ConfirmUpdatePlugin, &self.update_args(&write));
        self.ask(Dialog::UpdatePlugin(write), vec![question]);
        true
    }
    fn update_args(&self, write: &PluginUpdateWrite) -> TextArgs {
        TextArgs {
            name: write.name.clone(),
            label: "plugin".into(),
            from: write.from.clone(),
            to: write.to.clone(),
            from_catalog: write.from_catalog,
            asks_for_rights: write.asks_for_rights,
            ..self.args()
        }
    }
    pub(super) fn update_plugin(
        &mut self,
        write: Box<PluginUpdateWrite>,
        effects: &mut Vec<CapEffect>,
    ) {
        self.progress(
            self.formatted(CapText::UpdatingPlugin, &self.update_args(&write)),
            effects,
        );
        let (name, accept_rights, accept_scan) =
            (write.sent.clone(), write.accept_rights, write.accept_scan);
        let (shown, shown_sha) = (write.shown.clone(), write.shown_sha.clone());
        self.begin(
            WriteKind::UpdatePlugin(write),
            |op_id, profile| CapEffect::UpdatePlugin {
                profile,
                op_id,
                name,
                accept_rights,
                accept_scan,
                shown,
                shown_sha,
            },
            effects,
        );
    }
    /// Hermes changed nothing yet and wants its own yes.
    fn question(
        &mut self,
        mut write: Box<PluginUpdateWrite>,
        question: UpdateQuestion,
        effects: &mut Vec<CapEffect>,
    ) {
        let mut a = self.update_args(&write);
        let shown = match question {
            UpdateQuestion::Rights { lines, rights, sha } => {
                a.to = if sha.is_empty() {
                    write.to.clone()
                } else {
                    version_text("", &sha)
                };
                let mut shown = vec![self.formatted(CapText::ConfirmRights, &a)];
                let lines = if lines.is_empty() {
                    rights.lines()
                } else {
                    lines
                };
                shown.extend(
                    lines
                        .iter()
                        .map(|line| format!("+ {}", self.display(&hide_paths(line)))),
                );
                // The files of a remote can't be read, so nothing is promised about them.
                shown.push(self.formatted(
                    if self.remote.is_some() {
                        CapText::RightsMoveOnThere
                    } else {
                        CapText::RightsMoveOn
                    },
                    &a,
                ));
                write.accept_rights = true;
                write.shown = rights;
                write.shown_sha = sha;
                shown
            }
            UpdateQuestion::Scan { verdict, findings } => {
                a.verdict = verdict.clone();
                let findings = self.finding_lines(findings);
                if verdict != "caution" {
                    let mut lines = vec![self.formatted(CapText::DangerousScan, &a)];
                    lines.extend(findings);
                    self.notice(lines.join("\n"), effects);
                    self.finish(effects);
                    return;
                }
                let mut shown = vec![self.formatted(CapText::ConfirmScan, &a)];
                shown.extend(findings);
                write.accept_scan = true;
                shown
            }
        };
        // Never put a question under the hands of a person who is typing something else.
        let can_ask = self.open
            && self.tab == CapTab::Plugins
            && !self.catalog
            && self.input.is_none()
            && self.dialog.is_none();
        if can_ask {
            self.message_persistent = false;
            self.ask(Dialog::UpdatePlugin(write), shown);
        } else {
            self.notice(self.formatted(CapText::QuestionWaits, &a), effects);
        }
        self.finish(effects);
    }
    fn finding_lines(&self, mut findings: Vec<Finding>) -> Vec<String> {
        sort_findings(&mut findings);
        findings
            .iter()
            .map(|finding| self.finding_line(finding))
            .collect()
    }

    // The end of an update.

    pub(super) fn update_ended(
        &mut self,
        kind: WriteKind,
        receipt: WriteReceipt,
        effects: &mut Vec<CapEffect>,
    ) {
        if let WriteKind::UpdatePlugin(write) = kind
            && let Some(question) = receipt
                .update
                .as_ref()
                .and_then(|update| update.question.clone())
        {
            self.question(write, question, effects);
            return;
        }
        self.look_back(false, receipt, effects);
    }
    pub(super) fn update_failed(
        &mut self,
        kind: &WriteKind,
        error: &CapError,
        effects: &mut Vec<CapEffect>,
    ) {
        let mut a = self.outcome_args(kind);
        if unknown(error) {
            self.progress(self.formatted(CapText::UpdateUnknown, &a), effects);
            self.look_back(true, WriteReceipt::default(), effects);
            return;
        }
        a.message = said(&error_detail(error));
        let text = match error {
            CapError::Rpc { code: -32601, .. } if kind.tab() == CapTab::Skills => {
                self.formatted(CapText::NoSingleUpdate, &a)
            }
            CapError::Rpc { code, .. } if !matches!(code, -32601 | 4001 | 4064) => {
                self.formatted(CapText::NotUpdated, &a)
            }
            _ => error_text(error, kind.tab(), &self.profile, kind.name(), false),
        };
        self.notice(text, effects);
        self.finish(effects);
    }
    fn look_back(&mut self, lost: bool, receipt: WriteReceipt, effects: &mut Vec<CapEffect>) {
        let Some(write) = &mut self.write else { return };
        write.reading = true;
        write.lost = lost;
        write.receipt = receipt;
        let (op_id, tab) = (write.id, write.kind.tab());
        self.slots[index(tab)].generation += 1;
        self.slots[index(tab)].loading = false;
        // An answer to an older look would hide what is read now.
        self.manage.looking = None;
        effects.push(CapEffect::LookBack {
            profile: self.profile.clone(),
            tab,
            op_id,
        });
    }
    pub(super) fn looked_back(
        &mut self,
        op_id: u64,
        data: Result<CapData, CapError>,
        look: Result<UpdateLook, CapError>,
        effects: &mut Vec<CapEffect>,
    ) {
        let Some(write) = self
            .write
            .as_ref()
            .filter(|write| write.id == op_id && write.reading)
        else {
            return;
        };
        let (kind, receipt, lost) = (write.kind.clone(), write.receipt.clone(), write.lost);
        let text = match &kind {
            WriteKind::UpdateSkill { name, sent } => {
                let listed = match &data {
                    Ok(CapData::Skills(rows)) => rows.iter().any(|row| row.name == *name),
                    _ => true,
                };
                self.skill_update_text(&kind, sent, listed, look.as_ref().ok(), lost, &receipt)
            }
            WriteKind::UpdatePlugin(write) => {
                let rows = match (&look, &data) {
                    (Ok(UpdateLook::Plugins { rows, .. }), _) if !rows.is_empty() => rows,
                    (_, Ok(CapData::Plugins(rows))) => rows,
                    _ => &Vec::new(),
                };
                self.plugin_update_text(write, rows, look.as_ref().ok(), lost, &receipt)
            }
            _ => return,
        };
        if let Ok(data) = data {
            self.show_data(kind.tab(), data);
        }
        if let Ok(look) = look {
            self.keep_look(look);
        }
        self.notice(text, effects);
        self.finish(effects);
    }
    fn skill_update_text(
        &self,
        kind: &WriteKind,
        sent: &str,
        listed: bool,
        look: Option<&UpdateLook>,
        lost: bool,
        receipt: &WriteReceipt,
    ) -> String {
        let mut a = self.outcome_args(kind);
        let reported = match look {
            Some(UpdateLook::Skills(names)) => Some(names.iter().any(|name| name == sent)),
            _ => None,
        };
        if lost {
            a.message = match reported {
                Some(true) => "Hermes still reports an update for it.",
                Some(false) => "Hermes reports no update for it now.",
                None => "Talaria could not look again. Press u to try again.",
            }
            .into();
            return self.formatted(CapText::UpdateUnknownAfter, &a);
        }
        let end = receipt.action.as_deref().cloned().unwrap_or_default();
        a.message = said(&end.last_line);
        let mut text = if end.kept_changes {
            self.formatted(CapText::KeptSkill, &a)
        } else if !end.succeeded || end.nothing_new || !listed {
            self.formatted(CapText::NotUpdated, &a)
        } else {
            self.formatted(
                match reported {
                    Some(false) => CapText::UpdatedSkill,
                    Some(true) => CapText::UpdateStillReported,
                    None => CapText::UpdateUnread,
                },
                &a,
            )
        };
        if let Some(verdict) = &end.verdict {
            text.push_str(&format!(
                "\nThe automatic scan of Hermes says: {}.",
                clean(verdict).to_lowercase()
            ));
        }
        text
    }
    fn plugin_update_text(
        &self,
        write: &PluginUpdateWrite,
        rows: &[PluginRow],
        look: Option<&UpdateLook>,
        lost: bool,
        receipt: &WriteReceipt,
    ) -> String {
        let reply = receipt.update.as_deref().cloned().unwrap_or_default();
        let mut a = self.update_args(write);
        // A new version can bring a new name, and the reply says so.
        let row = rows
            .iter()
            .filter(|row| updatable(row))
            .find(|row| {
                [reply.name.as_str(), write.sent.as_str()]
                    .iter()
                    .any(|name| !name.is_empty() && row.folder.as_deref() == Some(*name))
            })
            .or_else(|| {
                rows.iter()
                    .find(|row| updatable(row) && row.name == write.name)
            });
        let update = match (row, look) {
            (Some(row), Some(UpdateLook::Plugins { updates, .. })) => find_update(updates, row),
            _ => None,
        };
        let (Some(row), Some(update)) = (row, update) else {
            if lost {
                a.message = "Talaria could not look again. Press u to try again.".into();
                return self.formatted(CapText::UpdateUnknownAfter, &a);
            }
            return self.formatted(CapText::UpdateUnread, &a);
        };
        let now = version_text(&row.version, &update.current);
        if update.current.is_empty() || update.current == write.before {
            a.message = format!("Hermes lists it at {now}. Press u to look again.");
            return self.formatted(
                match (lost, receipt.unchanged) {
                    (true, _) => CapText::UpdateUnknownAfter,
                    (_, true) => CapText::UnchangedUpdate,
                    _ => CapText::AlreadyUpdated,
                },
                &a,
            );
        }
        a.to = now;
        a.enabled = row.status == PluginStatus::Enabled;
        a.activation = receipt.activation.clone();
        a.restart_required = receipt.restart_required;
        a.warnings = receipt.warnings.clone();
        if reply.kept_copies {
            a.reason = "copies".into();
        }
        let updated = self.formatted(CapText::UpdatedPlugin, &a);
        // What the plugin may do now stands high up, where a small window still shows it.
        let (first, rest) = updated.split_once('\n').unwrap_or((&updated, ""));
        let mut text = first.to_owned();
        if lost {
            text.push_str("\nTalaria lost the answer of Hermes; this is what Hermes lists now.");
        }
        let mut say = |kind, a: &TextArgs| {
            text.push('\n');
            text.push_str(&self.formatted(kind, a));
        };
        let other_commit = write.accept_rights && reply.sha != write.shown_sha;
        match &reply.rights {
            RightsAfter::Extra(rights) if !rights.is_empty() => {
                a.sources = rights.lines();
                a.asks_for_rights = write.accept_rights;
                say(CapText::MoreRights, &a);
            }
            RightsAfter::Extra(_) => {}
            // Hermes asked, and it installed what it asked about.
            RightsAfter::Unread if write.asks_for_rights && !other_commit => {}
            RightsAfter::Unread => {
                if other_commit && !reply.sha.is_empty() {
                    let commits = TextArgs {
                        from: version_text("", &write.shown_sha),
                        to: version_text("", &reply.sha),
                        ..a.clone()
                    };
                    say(CapText::NewerCommit, &commits);
                }
                say(CapText::RightsUnread, &a);
            }
        }
        if !rest.is_empty() {
            text.push('\n');
            text.push_str(rest);
        }
        text
    }

    // The sources of the skill hub.

    pub(super) fn fetch_sources(&mut self, effects: &mut Vec<CapEffect>) {
        self.manage.sources_generation += 1;
        self.manage.picker = Some(Picker::default());
        self.detail_focus = false;
        self.clear_detail();
        effects.push(CapEffect::FetchSources {
            profile: self.profile.clone(),
            generation: self.manage.sources_generation,
        });
    }
    pub(super) fn sources_loaded(
        &mut self,
        generation: u64,
        result: Result<Vec<HubSource>, CapError>,
        effects: &mut Vec<CapEffect>,
    ) {
        if generation != self.manage.sources_generation {
            return;
        }
        let current = self.manage.source_id();
        let Some(picker) = &mut self.manage.picker else {
            return;
        };
        match result {
            Ok(sources) if !sources.is_empty() => {
                picker.selected = sources
                    .iter()
                    .position(|source| Some(&source.id) == current.as_ref())
                    .map_or(0, |i| i + 1);
                picker.sources = Some(sources);
            }
            Ok(_) | Err(CapError::NotFound { .. }) => {
                self.manage.picker = None;
                self.notice(self.text(CapText::NoSources), effects);
            }
            Err(error) => {
                self.manage.picker = None;
                let text = error_text(&error, CapTab::Hub, &self.profile, "", false);
                self.notice(text, effects);
            }
        }
    }
    pub(super) fn picker_rows(&self) -> Option<Vec<CapListRow>> {
        let picker = self.manage.picker.as_ref()?;
        let Some(sources) = &picker.sources else {
            return Some(vec![CapListRow {
                label: "Loading the sources of the hub...".into(),
                is_header: true,
                ..CapListRow::default()
            }]);
        };
        let all = CapListRow {
            name: "All sources".into(),
            ..CapListRow::default()
        };
        Some(
            std::iter::once(all)
                .chain(sources.iter().map(|source| CapListRow {
                    name: source.label.clone(),
                    description: source.state.clone(),
                    note: source.state.clone(),
                    ..CapListRow::default()
                }))
                .collect(),
        )
    }
    /// True when the picker took the key. A change of tab closes it on its way.
    pub(super) fn picker_key(&mut self, key: &KeyAction, effects: &mut Vec<CapEffect>) -> bool {
        let Some(picker) = &mut self.manage.picker else {
            return false;
        };
        match key {
            KeyAction::NextTab | KeyAction::PrevTab | KeyAction::SelectTab(_) => return false,
            KeyAction::Cancel | KeyAction::Source => self.manage.picker = None,
            KeyAction::Up
            | KeyAction::Down
            | KeyAction::PageUp
            | KeyAction::PageDown
            | KeyAction::Home
            | KeyAction::End => {
                let last = picker.sources.as_ref().map_or(0, Vec::len);
                picker.selected = scrolled(picker.selected, key.clone(), last);
            }
            KeyAction::Enter => {
                let Some(sources) = &picker.sources else {
                    return true;
                };
                let chosen = picker
                    .selected
                    .checked_sub(1)
                    .and_then(|i| sources.get(i))
                    .cloned();
                self.manage.picker = None;
                self.dismiss_message();
                self.manage.source = chosen;
                if self.query.is_some() {
                    self.load(CapTab::Hub, effects);
                } else if self.manage.source.is_some() {
                    self.input = Some(TextInput {
                        kind: InputKind::Search,
                        text: String::new(),
                        previous: String::new(),
                    });
                }
            }
            _ => {}
        }
        true
    }
}

/// The name the hub knows an installed skill by.
fn hub_name(row: &SkillRow) -> &String {
    row.folder.as_ref().unwrap_or(&row.name)
}
/// Hermes puts the category before the name of a skill when two skills share it.
fn short_name(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}
