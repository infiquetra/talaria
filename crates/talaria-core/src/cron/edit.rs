//! Change a stored job in place: only what the person changed goes out, and a job that somebody
//! else changed meanwhile is never overwritten without asking.

use std::collections::BTreeMap;

use super::form::{Editor, digits};
use super::text::{clean, cut};
use super::{
    AddForm, CronEffect, CronState, Detail, FieldError, FormField, JobRow, Mode, Question,
    RestFailure, Write, job_name, list, rest_reason, split_and_sanitise, with_next,
};

/// The parts of a job that the form shows, by Hermes's name and in plain words.
pub const FORM_PARTS: [(&str, &str); 5] = [
    ("name", "name"),
    ("schedule", "schedule"),
    ("prompt", "prompt"),
    ("repeat", "repeat"),
    ("deliver", "delivery"),
];

/// The parts of a job that the form does not show, by Hermes's name and in plain words.
pub const OTHER_PARTS: [(&str, &str); 20] = [
    ("skills", "skills"),
    ("model", "model"),
    ("provider", "provider"),
    ("base_url", "model address"),
    ("reasoning_effort", "effort"),
    ("script", "script"),
    ("no_agent", "no agent"),
    ("interpreter", "interpreter"),
    ("workdir", "folder"),
    ("monitor_script", "watch script"),
    ("monitor_url", "watched address"),
    ("context_from", "output of earlier runs"),
    ("enabled_toolsets", "toolsets"),
    ("failure_deliver", "delivery of failures"),
    ("attach_to_session", "chat"),
    ("timezone", "time zone"),
    ("grace_minutes", "late runs"),
    ("jitter_seconds", "random delay"),
    ("catch_up", "missed runs"),
    ("wrap_response", "header and footer"),
];

/// Whether the job is paused, which other people can change too.
pub const PAUSED_PART: (&str, &str) = ("paused", "paused or resumed");

/// A job as Hermes stores it, ready for the form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobRecord {
    pub row: JobRow,
    /// The values of the form. A value that looks like a credential is empty here.
    pub form: AddForm,
    /// The fields whose value looks like a credential.
    pub hidden: Vec<FormField>,
    /// How many runs count towards the repeat limit already.
    pub runs_done: u64,
    /// The settings that the job has and the form does not show, in plain words.
    pub also_set: Vec<String>,
    /// One fingerprint for each part that a person can change, to notice a change elsewhere.
    pub prints: BTreeMap<String, u64>,
}

/// The fields that a person changed. The others are `None` and are never sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JobChanges {
    pub name: Option<String>,
    pub schedule: Option<String>,
    pub prompt: Option<String>,
    /// `Some(None)` is a change to "forever".
    pub repeat: Option<Option<u32>>,
    pub deliver: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditRequest {
    pub job_id: String,
    pub changes: JobChanges,
    /// What the job looked like when the person last saw it.
    pub seen: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditReply {
    /// Saved. Without a job when Hermes's answer could not be read.
    Saved(Option<Box<JobRecord>>),
    /// The job had all these values already, so nothing was sent.
    AlreadyThere(Box<JobRecord>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobFailure {
    /// Hermes no longer has the job.
    Gone,
    /// This gateway does not have the route.
    NoRoute,
    /// Hermes refused, in its own words.
    Refused(String),
    /// Somebody else changed the job. Nothing was sent.
    Changed(Box<JobRecord>),
    /// The look at the job before the change failed. Nothing was sent.
    NotChecked(RestFailure),
    Rest(RestFailure),
}

/// The job that a form edits.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Editing {
    pub base: JobRecord,
    seen: BTreeMap<String, u64>,
    /// The profile that the job belongs to, for the command that changes a hidden value.
    pub profile: String,
    back: Option<Detail>,
    lost_reply: bool,
}

/// A job whose form is about to open.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Opening {
    job_id: String,
    name: String,
    seq: u64,
}

impl JobChanges {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether the job has all these values already, for example because the reply to the first
    /// try was lost.
    pub fn held_by(&self, record: &JobRecord) -> bool {
        let same = |field, wanted: &Option<String>, held: &str| {
            wanted
                .as_ref()
                .is_none_or(|text| text == held && !record.hidden.contains(&field))
        };
        same(FormField::Name, &self.name, &record.form.name)
            && same(FormField::Schedule, &self.schedule, &record.form.schedule)
            && same(FormField::Prompt, &self.prompt, &record.form.prompt)
            && same(FormField::Deliver, &self.deliver, &record.form.deliver)
            && self
                .repeat
                .is_none_or(|n| n.map_or_else(String::new, |n| n.to_string()) == record.form.repeat)
    }

    fn parts(&self) -> Vec<&'static str> {
        [
            self.name.is_some(),
            self.schedule.is_some(),
            self.prompt.is_some(),
            self.repeat.is_some(),
            self.deliver.is_some(),
        ]
        .into_iter()
        .zip(FORM_PARTS)
        .filter_map(|(changed, (key, _))| changed.then_some(key))
        .collect()
    }
}

/// Compare the form with the stored job. Only a changed field is checked, so an old job that
/// breaks a rule of the new-job form can still be edited.
pub fn changed_fields(base: &JobRecord, form: &AddForm) -> Result<JobChanges, Vec<FieldError>> {
    let mut errors = Vec::new();
    let mut fail = |field, text: &str| {
        errors.push(FieldError {
            field,
            text: text.into(),
        })
    };
    let line = |field, now: &str, before: &str| {
        (!base.hidden.contains(&field) && now.trim() != before.trim()).then(|| now.trim().into())
    };
    let changes = JobChanges {
        name: line(FormField::Name, &form.name, &base.form.name),
        schedule: line(FormField::Schedule, &form.schedule, &base.form.schedule),
        prompt: (!base.hidden.contains(&FormField::Prompt) && form.prompt != base.form.prompt)
            .then(|| form.prompt.clone()),
        repeat: match digits(&form.repeat) {
            _ if form.repeat.trim() == base.form.repeat => None,
            Ok(times) if times.map_or_else(String::new, |n| n.to_string()) == base.form.repeat => {
                None
            }
            Ok(times) => Some(times),
            Err(text) => {
                fail(FormField::Repeat, text);
                None
            }
        },
        deliver: (!base.hidden.contains(&FormField::Deliver) && form.deliver != base.form.deliver)
            .then(|| form.deliver.clone()),
    };
    if changes
        .name
        .as_ref()
        .is_some_and(|name| name.chars().count() > 100)
    {
        fail(FormField::Name, "Name: at most 100 characters.");
    }
    if changes.schedule.as_ref().is_some_and(String::is_empty) {
        fail(FormField::Schedule, "Schedule: required.");
    }
    if errors.is_empty() {
        Ok(changes)
    } else {
        Err(errors)
    }
}

/// The parts whose fingerprint differs, in plain words.
fn changed_parts(
    before: &BTreeMap<String, u64>,
    now: &BTreeMap<String, u64>,
) -> Vec<(&'static str, &'static str)> {
    FORM_PARTS
        .into_iter()
        .chain(OTHER_PARTS)
        .chain([PAUSED_PART])
        .filter(|(key, _)| before.get(*key) != now.get(*key))
        .collect()
}

fn words(parts: &[(&str, &str)]) -> String {
    parts
        .iter()
        .map(|(_, word)| *word)
        .collect::<Vec<_>>()
        .join(", ")
}

impl Editor {
    pub(super) fn of_job(record: JobRecord, profile: String, back: Option<Detail>) -> Self {
        let mut editor = Editor::new();
        editor.fill(record.form.clone());
        editor.edit = Some(Box::new(Editing {
            seen: record.prints.clone(),
            base: record,
            profile,
            back,
            lost_reply: false,
        }));
        editor.set_targets(Vec::new());
        editor
    }

    /// The lines above the fields of an edit.
    pub(super) fn head(&self) -> Vec<String> {
        let Some(edit) = &self.edit else {
            return Vec::new();
        };
        let row = &edit.base.row;
        let mut lines = vec![format!(
            "Editing {} ({}).",
            job_name(row),
            clean(&row.job_id)
        )];
        if row.state == "completed" {
            lines.push("This job has finished: Hermes does not run it again.".into());
        }
        if !edit.base.also_set.is_empty() {
            lines.push(format!(
                "Also set, and left as it is: {}.",
                clean(&edit.base.also_set.join(", "))
            ));
        }
        lines
    }
}

/// The question about a job that somebody else changed.
pub(super) fn overwrite_question(editor: &Editor, record: &JobRecord) -> String {
    let Some(edit) = &editor.edit else {
        return String::new();
    };
    let name = job_name(&edit.base.row);
    let changed = changed_parts(&edit.seen, &record.prints);
    let mine = changed_fields(&edit.base, &editor.form).map_or_else(|_| Vec::new(), |c| c.parts());
    let both: Vec<_> = changed
        .iter()
        .copied()
        .filter(|(key, _)| mine.contains(key))
        .collect();
    let who = if edit.lost_reply {
        "changed since you opened it, maybe by your own save"
    } else {
        "changed elsewhere"
    };
    let what = if both.is_empty() {
        "Your changes do not touch that.".into()
    } else {
        format!("Saving overwrites the new {} with yours.", words(&both))
    };
    format!(
        "{name} was {who}: {}. {what}  y save anyway · n go back",
        words(&changed)
    )
}

impl CronState {
    pub(super) fn open_edit(&mut self, effects: &mut Vec<CronEffect>) {
        if self.write.is_some() {
            self.notify("Waiting for Hermes.".into(), effects);
            return;
        }
        let Some(job) = self.selected_job().cloned() else {
            return;
        };
        if let Err(reason) = &self.rest_available {
            self.notify(
                format!(
                    "Editing a job needs Hermes's dashboard routes, which are not available here: {}.",
                    clean(reason)
                ),
                effects,
            );
            return;
        }
        let seq = self.next_look();
        let name = job_name(&job);
        self.notify(format!("Opening {name}… Esc cancels."), effects);
        self.opening = Some(Opening {
            job_id: job.job_id.clone(),
            name,
            seq,
        });
        effects.push(CronEffect::LoadJob {
            job_id: job.job_id,
            seq,
        });
    }

    pub(super) fn job_loaded(
        &mut self,
        seq: u64,
        result: Result<Box<JobRecord>, JobFailure>,
        effects: &mut Vec<CronEffect>,
    ) {
        if self
            .opening
            .as_ref()
            .is_none_or(|opening| opening.seq != seq)
        {
            return;
        }
        let Some(opening) = self.opening.take() else {
            return;
        };
        if !self.open {
            return;
        }
        let name = opening.name;
        let notice = match result {
            Ok(record) => {
                let back = match std::mem::replace(&mut self.mode, Mode::List) {
                    Mode::Detail(detail) => Some(detail),
                    _ => None,
                };
                self.close_detail();
                self.selected = Some(opening.job_id);
                self.notice = None;
                let mut editor = Editor::of_job(*record, self.profile.clone(), back);
                if self.inbox.worked {
                    editor.offer_inbox();
                }
                self.mode = Mode::Form(editor);
                effects.push(CronEffect::DeliveryTargets);
                return;
            }
            Err(JobFailure::Gone) => {
                self.request_list(effects);
                format!("{name} is no longer in profile {}.", clean(&self.profile))
            }
            Err(JobFailure::NoRoute) => {
                "This Hermes is too old to edit a scheduled job in place.".into()
            }
            Err(JobFailure::Refused(detail)) => {
                format!("Hermes did not open {name}: {}.", cut(&detail, 400))
            }
            Err(JobFailure::Changed(_)) => return,
            Err(JobFailure::NotChecked(failure) | JobFailure::Rest(failure)) => {
                format!("Could not open {name}: {}.", rest_reason(&failure))
            }
        };
        self.notify(notice, effects);
    }

    pub(super) fn save_edit(&mut self, effects: &mut Vec<CronEffect>) {
        let Mode::Form(editor) = &mut self.mode else {
            return;
        };
        let Some(edit) = &editor.edit else {
            return;
        };
        match changed_fields(&edit.base, &editor.form) {
            Err(errors) => editor.show_errors(errors),
            Ok(changes) if changes.is_empty() => {
                let notice = format!("Nothing was changed in {}.", job_name(&edit.base.row));
                self.leave_form(effects);
                self.notify(notice, effects);
            }
            Ok(changes) => {
                if let Err(reason) = &self.rest_available {
                    editor.status = vec![format!(
                        "Nothing was saved: Hermes's dashboard routes are not available here ({}).",
                        clean(reason)
                    )];
                    return;
                }
                let job_id = edit.base.row.job_id.clone();
                let seen = edit.seen.clone();
                editor.errors.clear();
                editor.status = vec!["Saving…".into()];
                editor.locked = true;
                self.notice = None;
                self.write = Some(Write::Edit(job_id.clone()));
                effects.push(CronEffect::Edit(EditRequest {
                    job_id,
                    changes,
                    seen,
                }));
            }
        }
    }

    /// The person saw what changed elsewhere and still wants to save.
    pub(super) fn save_over(&mut self, record: &JobRecord, effects: &mut Vec<CronEffect>) {
        if let Mode::Form(editor) = &mut self.mode
            && let Some(edit) = &mut editor.edit
        {
            edit.seen = record.prints.clone();
            self.save_edit(effects);
        }
    }

    /// The person went back to the form instead of saving over somebody else's change.
    pub(super) fn keep_editing(&mut self, record: &JobRecord) {
        if let Mode::Form(editor) = &mut self.mode
            && let Some(edit) = &editor.edit
        {
            editor.status = vec![format!(
                "Not saved. Changed elsewhere: {}.",
                words(&changed_parts(&edit.seen, &record.prints))
            )];
        }
    }

    pub(super) fn edited(
        &mut self,
        job_id: String,
        result: Result<EditReply, JobFailure>,
        wall: i64,
        effects: &mut Vec<CronEffect>,
    ) {
        if !matches!(&self.write, Some(Write::Edit(id)) if *id == job_id) {
            return;
        }
        self.write = None;
        match result {
            Ok(reply) => self.edit_saved(&job_id, reply, wall, effects),
            Err(failure) => self.edit_failed(failure, effects),
        }
        self.after_write(effects);
    }

    fn edit_saved(
        &mut self,
        job_id: &str,
        reply: EditReply,
        wall: i64,
        effects: &mut Vec<CronEffect>,
    ) {
        let (record, lead) = match reply {
            EditReply::Saved(record) => (record, "Saved"),
            EditReply::AlreadyThere(record) => (Some(record), "Already saved:"),
        };
        let asked = match &self.mode {
            Mode::Form(editor) => editor.edit.as_ref().map(|edit| {
                let repeat = changed_fields(&edit.base, &editor.form)
                    .ok()
                    .and_then(|changes| changes.repeat)
                    .map_or_else(
                        || edit.base.form.repeat.clone(),
                        |n| n.map_or_else(String::new, |n| n.to_string()),
                    );
                (job_name(&edit.base.row), repeat)
            }),
            _ => None,
        };
        let notice = if let Some(record) = record {
            let mut notice = format!("{lead} {}.", job_name(&record.row));
            match record.row.state.as_str() {
                "paused" => notice.push_str(" It stays paused."),
                "completed" => notice.push_str(" It has finished and does not run again."),
                _ => {
                    notice = with_next(notice, record.row.next_run_at.as_deref(), wall, false);
                }
            }
            // Hermes picks a new repeat when a job turns from once to recurring or back.
            if asked.is_some_and(|(_, repeat)| repeat != record.form.repeat) {
                notice.push_str(&format!(
                    " Hermes set repeat to {}.",
                    clean(&record.row.repeat)
                ));
            }
            if let Some(row) = self.jobs.iter_mut().find(|row| row.job_id == job_id) {
                *row = record.row;
                list::sort_jobs(&mut self.jobs);
            }
            notice
        } else {
            let name = asked.map_or_else(|| clean(job_id), |(name, _)| name);
            format!("{lead} {name}.")
        };
        self.leave_form(effects);
        self.selected = Some(job_id.to_owned());
        if self.selected_position().is_none() {
            self.filter.clear();
        }
        self.fix_selection(None);
        self.notify(notice, effects);
    }

    fn edit_failed(&mut self, failure: JobFailure, effects: &mut Vec<CronEffect>) {
        let Mode::Form(editor) = &mut self.mode else {
            return;
        };
        editor.locked = false;
        let Some(edit) = &mut editor.edit else {
            return;
        };
        let name = job_name(&edit.base.row);
        let mut lost = || {
            edit.lost_reply = true;
            self.unknown_write = true;
            "Saving again looks at the job first and sends only what is missing.".to_owned()
        };
        let lines = match failure {
            JobFailure::Changed(record) => {
                editor.status.clear();
                if self.open {
                    self.question = Some(Question::Overwrite(record));
                    return;
                }
                vec![format!("{name} was changed elsewhere. Nothing was saved.")]
            }
            JobFailure::Gone => vec![
                format!(
                    "{name} was removed elsewhere. Nothing was saved, and the job is not created again."
                ),
                "Your text is still here if you want to copy it.".into(),
            ],
            JobFailure::NoRoute => {
                vec![
                    "Nothing was saved: this Hermes is too old to edit a scheduled job in place."
                        .into(),
                ]
            }
            JobFailure::Refused(detail) => {
                let mut lines = vec!["Hermes did not save the change:".to_owned()];
                lines.extend(split_and_sanitise(&detail, 12));
                lines
            }
            JobFailure::NotChecked(failure) => vec![format!(
                "Nothing was saved, because Talaria could not look at the job first: {}.",
                rest_reason(&failure)
            )],
            JobFailure::Rest(RestFailure::Unknown) => vec![
                "Talaria lost the reply, so the change may or may not be saved.".into(),
                lost(),
            ],
            JobFailure::Rest(failure @ RestFailure::Server(_)) => vec![
                format!(
                    "{}, so the change may or may not be saved.",
                    rest_reason(&failure)
                ),
                lost(),
            ],
            JobFailure::Rest(failure) => {
                vec![format!("Nothing was saved: {}.", rest_reason(&failure))]
            }
        };
        editor.status = lines.clone();
        if !self.open {
            self.notify(lines.join(" "), effects);
        }
    }

    /// Close the form and go back to where it was opened from.
    pub(super) fn leave_form(&mut self, effects: &mut Vec<CronEffect>) {
        let mode = std::mem::replace(&mut self.mode, Mode::List);
        if let Mode::Form(editor) = mode
            && let Some(edit) = editor.edit
            && let Some(mut detail) = edit.back
            && self.jobs.iter().any(|job| job.job_id == detail.job_id)
        {
            // A reply that came while the form was open was dropped.
            detail.in_flight = None;
            detail.queued = false;
            self.mode = Mode::Detail(detail);
            self.request_runs(effects);
        }
    }
}
