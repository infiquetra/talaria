//! What a person types about a new hook.

use std::fmt;

use super::text::{has_reference, trimmed, visible};
use super::{Command, HookRequest, takes_tools};

/// The time limit that Hermes gives a hook without one.
pub const DEFAULT_LIMIT: u32 = 60;
/// The longest time limit. Hermes makes a longer one shorter without saying so.
pub const LONGEST_LIMIT: u32 = 300;
const LONGEST_COMMAND: usize = 16_000;

/// A line of text with a cursor, which counts characters.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Field {
    text: String,
    cursor: usize,
}

impl fmt::Debug for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Field(<private>)")
    }
}

impl Field {
    fn with(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            cursor: text.chars().count(),
        }
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text as it is shown, in two parts: up to the cursor, and the rest.
    #[must_use]
    pub fn shown(&self) -> (String, String) {
        let (before, after) = self.text.split_at(self.byte(self.cursor));
        (visible(before).text, visible(after).text)
    }

    fn byte(&self, at: usize) -> usize {
        self.text
            .char_indices()
            .nth(at)
            .map_or(self.text.len(), |(byte, _)| byte)
    }

    fn insert(&mut self, text: &str) {
        self.text.insert_str(self.byte(self.cursor), text);
        self.cursor += text.chars().count();
    }

    fn edit(&mut self, edit: Edit) {
        let end = self.text.chars().count();
        match edit {
            Edit::Left => self.cursor = self.cursor.saturating_sub(1),
            Edit::Right => self.cursor = (self.cursor + 1).min(end),
            Edit::Start => self.cursor = 0,
            Edit::End => self.cursor = end,
            Edit::Clear => *self = Self::default(),
            Edit::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.text.remove(self.byte(self.cursor));
            }
            Edit::Delete if self.cursor < end => {
                self.text.remove(self.byte(self.cursor));
            }
            Edit::Backspace | Edit::Delete => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Left,
    Right,
    Start,
    End,
    Backspace,
    Delete,
    Clear,
}

/// A field of the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Command,
    Tools,
    Limit,
}

impl Slot {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Command => "Command",
            Self::Tools => "Only for tools",
            Self::Limit => "Time limit",
        }
    }

    /// What belongs into it.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Command => {
                "Hermes starts it without a shell. For a pipe, > or $NAME write: sh -c '…'"
            }
            Self::Tools => {
                "A name like terminal, or a pattern like terminal|process. Empty: every tool."
            }
            Self::Limit => "Seconds, from 1 to 300. Hermes ends a hook that takes longer.",
        }
    }
}

/// A hook that is not sent yet. It stays until Hermes has the hook.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Draft {
    pub event: String,
    command: Field,
    tools: Field,
    limit: Field,
    focus: Slot,
    problem: Option<(Slot, &'static str)>,
}

impl Draft {
    #[must_use]
    pub fn new(event: &str) -> Self {
        Self {
            event: event.to_owned(),
            command: Field::default(),
            tools: Field::default(),
            limit: Field::with(&DEFAULT_LIMIT.to_string()),
            focus: Slot::Command,
            problem: None,
        }
    }

    /// Whether a person has typed something here.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.command.text.is_empty() && self.tools.text.is_empty()
    }

    /// The fields that this event has.
    #[must_use]
    pub fn slots(&self) -> &'static [Slot] {
        if takes_tools(&self.event) {
            &[Slot::Command, Slot::Tools, Slot::Limit]
        } else {
            &[Slot::Command, Slot::Limit]
        }
    }

    #[must_use]
    pub fn field(&self, slot: Slot) -> &Field {
        match slot {
            Slot::Command => &self.command,
            Slot::Tools => &self.tools,
            Slot::Limit => &self.limit,
        }
    }

    #[must_use]
    pub fn focus(&self) -> Slot {
        self.focus
    }

    #[must_use]
    pub fn problem(&self) -> Option<(Slot, &'static str)> {
        self.problem
    }

    pub(super) fn choose_event(&mut self, event: &str) {
        self.event = event.to_owned();
        self.focus = Slot::Command;
        self.problem = None;
    }

    fn focused(&mut self) -> &mut Field {
        self.problem = None;
        match self.focus {
            Slot::Command => &mut self.command,
            Slot::Tools => &mut self.tools,
            Slot::Limit => &mut self.limit,
        }
    }

    pub(super) fn insert(&mut self, text: &str) {
        self.focused().insert(text);
    }

    pub(super) fn edit(&mut self, edit: Edit) {
        self.focused().edit(edit);
    }

    /// Go to the field before or after this one, and say whether there was one.
    pub(super) fn step(&mut self, forward: bool) -> bool {
        let slots = self.slots();
        let at = slots.iter().position(|slot| *slot == self.focus);
        let at = at.unwrap_or(0);
        let next = if forward {
            slots.get(at + 1)
        } else {
            at.checked_sub(1).and_then(|at| slots.get(at))
        };
        if let Some(slot) = next {
            self.focus = *slot;
        }
        next.is_some()
    }

    /// The hook to ask about. A problem moves the cursor to its field.
    pub(super) fn request(&mut self) -> Option<HookRequest> {
        match self.checked() {
            Ok(request) => {
                self.problem = None;
                Some(request)
            }
            Err((slot, said)) => {
                self.focus = slot;
                self.problem = Some((slot, said));
                None
            }
        }
    }

    fn checked(&self) -> Result<HookRequest, (Slot, &'static str)> {
        const REFERENCE: &str = "Hermes puts the value of a setting in place of ${NAME}, so another command would run than the one you allow. Put it into a script and enter the path of the script.";
        let command = trimmed(&self.command.text);
        if command.is_empty() {
            return Err((Slot::Command, "Enter the command that Hermes has to run."));
        }
        if command.chars().count() > LONGEST_COMMAND {
            return Err((
                Slot::Command,
                "This is longer than 16,000 characters. Put it into a script and enter the path of the script.",
            ));
        }
        if has_reference(command) {
            return Err((Slot::Command, REFERENCE));
        }
        let tools = Some(trimmed(&self.tools.text))
            .filter(|tools| !tools.is_empty() && takes_tools(&self.event));
        if let Some(tools) = tools {
            if tools.chars().any(char::is_control) {
                return Err((
                    Slot::Tools,
                    "The name of a tool has no line break or other control character.",
                ));
            }
            if has_reference(tools) {
                return Err((
                    Slot::Tools,
                    "Hermes puts the value of a setting in place of ${NAME}. Write the names of the tools.",
                ));
            }
        }
        let limit = self.limit.text.trim();
        let timeout = limit
            .parse()
            .ok()
            .filter(|n| (1..=LONGEST_LIMIT).contains(n))
            .filter(|_| limit.bytes().all(|b| b.is_ascii_digit()))
            .ok_or((
                Slot::Limit,
                "The time limit is a whole number from 1 to 300.",
            ))?;
        Ok(HookRequest {
            event: self.event.clone(),
            command: Command::new(command),
            matcher: tools.map(str::to_owned),
            timeout,
        })
    }
}
