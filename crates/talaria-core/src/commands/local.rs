//! Commands Talaria handles itself. Issue #223. Later units append entries.
//!
//! A local command wins over a Hermes command of the same name: it is listed first, tagged
//! `talaria`, and handled by Talaria. [`forwarded_to_hermes`] delegates `/help` with an
//! argument to Hermes.

use super::parse::parse_slash_line;
use crate::connectors::{ConnectorsOpen, ConnectorsTab};

/// What a local command does.
///
/// Later units add one variant per command they own, so callers outside this crate keep a
/// fallback arm.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalAction {
    /// Change client-owned layout preferences for the current view.
    Layout,
    /// Draw reasoning as one line per block or in full, for the current view.
    Thinking,
    /// Change tool receipt verbosity for the current view.
    Verbose,
    /// View a journaled workflow run.
    Workflows,
    /// Preview a review of committed branch changes by other providers.
    SecondOpinion,
    /// Send plain prompts to the talaria-workflows skill.
    Hivecode,
    Swarm,
    /// Give or take back a yes to every workflow and swarm of this session.
    SessionYes,
    /// Open the gateway health check.
    Doctor,
    Providers(crate::providers::OpenTarget),
    /// Leave Talaria. The Hermes session keeps running.
    Quit,
    /// Bookmark this point in the local flight.
    Mark,
    /// Choose the model of the foreground session.
    Model,
    /// Choose the reasoning level of the foreground session.
    Effort,
    /// Open the rewind overlay. Issue #233.
    Rewind,
    /// Remove the last N prompts. Issue #233.
    Undo,
    /// Remove the last prompt and send it again. Issue #233.
    Retry,
    /// List, compare, or restore file checkpoints. Issue #233.
    Rollback,
    /// Show the session diff. Issue #233.
    Diff,
    /// Show what fills the context window.
    Context,
    /// List the instruction files of the session and open one in the editor.
    Instructions,
    /// The shell hooks of the profile.
    Hooks,
    /// The group chats of Hermes.
    Rooms,
    /// Compact the conversation to free the window.
    Compact,
    /// Show the session's tokens, calls and cost.
    Usage,
    /// Ask a side question with `prompt.btw`. Never reaches `slash.exec`.
    Btw,
    /// Show or change the Hermes skin.
    Skin,
    /// Show the colour decisions or override the background for this session.
    Theme,
    /// Show or change the approval tiers. Issue #237.
    Permissions,
    /// Show or move the session's working folder, or with `/cd -` go back to the folder
    /// before the last move. Issue #237.
    Cd,
    /// Select, or queue a prompt with, the gateway's queue. Issue #232.
    Queue,
    /// Steer the running turn with typed text. Issue #232.
    Steer,
    /// Open the session picker, or switch to one session.
    Resume,
    /// Rename the current session.
    Rename,
    /// Branch the current session and switch into the child.
    Branch,
    /// Export a session to a file.
    Export,
    /// Start a new session in the current folder.
    Clear,
    /// Request a clipboard copy of a finished assistant reply.
    Copy,
    /// Open the fleet overlay.
    Fleet,
    /// Open the subagent panel, or pause and resume spawning. Issue #242.
    Agents,
    /// Open the background-process view.
    Processes,
    /// Run a prompt on a fresh agent in the background.
    Bg,
    /// Stop the running turn and this session's background processes.
    Stop,
    /// Review the foreground session's folder. Issue #245.
    Review,
    /// Open the settings screen.
    Config,
    /// Open the profiles overlay. Issue #253.
    Profiles,
    /// Switch between the local gateway and saved remotes.
    Hosts,
    /// Open the profile's model roles page.
    ModelRoles,
    /// Open the MCP servers screen.
    Mcp(crate::mcp::McpOpen),
    /// Browse skills, toolsets and plugins.
    Capabilities,
    /// Open memory and curator settings.
    MemorySettings,
    /// Manage this profile's scheduled jobs.
    Cron,
    /// Open the connectors and messaging overlay.
    Connectors(ConnectorsOpen),
    /// Continue the attached session on a messaging platform.
    Handoff,
    /// Propose configuration changes for review.
    Configure,
    /// View the shared task board.
    Kanban,
    /// Microphone push-to-talk and read-aloud for the focused session.
    Voice,
    /// Open Talaria's key and command sheet at its commands.
    Help,
}

/// One local command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalCommand {
    /// Name without a slash, lower-case.
    pub name: &'static str,
    /// Aliases without a slash, lower-case.
    pub aliases: &'static [&'static str],
    /// Row description.
    pub summary: &'static str,
    /// Argument hint. Empty when the command takes none.
    pub args_hint: &'static str,
    /// Whether an argument is accepted.
    pub takes_argument: bool,
    /// The action to run.
    pub action: LocalAction,
    /// The tag the palette shows beside the command.
    pub tag: &'static str,
}

impl LocalCommand {
    /// The old workflow spelling is for dispatch only.
    #[must_use]
    pub fn visible_aliases(&self) -> &'static [&'static str] {
        if self.action == LocalAction::Hivecode {
            &[]
        } else {
            self.aliases
        }
    }

    /// True when `name` (lower-case, no slash) is this command's name or one of its aliases.
    #[must_use]
    pub fn answers_to(&self, name: &str) -> bool {
        self.name == name || self.aliases.contains(&name)
    }

    /// True for a command that leaves, stops, or takes work back.
    ///
    /// The bare list keeps these at the end of Talaria's group however often they are run, so
    /// its first rows never end something.
    #[must_use]
    pub fn listed_last(&self) -> bool {
        matches!(
            self.action,
            LocalAction::Rewind
                | LocalAction::Rollback
                | LocalAction::Undo
                | LocalAction::Retry
                | LocalAction::Stop
                | LocalAction::Clear
                | LocalAction::Quit
        )
    }
}

/// The one table. Lookups and the key sheet read it in this order; the bare list reads it in
/// the order of [`LISTED`].
const BUILTIN: &[LocalCommand] = &[
    LocalCommand {
        name: "quit",
        aliases: &["exit"],
        summary: "Leave Talaria; the session keeps running in Hermes",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Quit,
        tag: "talaria",
    },
    LocalCommand {
        name: "btw",
        aliases: &[],
        summary: "Ask a side question; it is not added to the conversation",
        args_hint: "<question>",
        takes_argument: true,
        action: LocalAction::Btw,
        tag: "talaria",
    },
    LocalCommand {
        name: "skin",
        aliases: &[],
        summary: "Show or change the Hermes skin",
        args_hint: "[name]",
        takes_argument: true,
        action: LocalAction::Skin,
        tag: "talaria",
    },
    LocalCommand {
        name: "theme",
        aliases: &[],
        summary: "Show appearance, select or reload a theme file, or set the background",
        args_hint: "[report|light|dark|auto|use [<id>]|new <id>|reload]",
        takes_argument: true,
        action: LocalAction::Theme,
        tag: "talaria",
    },
    LocalCommand {
        name: "model",
        aliases: &[],
        summary: "Choose the model of this session",
        args_hint: "[<model> [--provider <id>] [--effort <level>] [--default]]",
        takes_argument: true,
        action: LocalAction::Model,
        tag: "talaria",
    },
    LocalCommand {
        name: "effort",
        aliases: &[],
        summary: "Choose the reasoning level of this session",
        args_hint: "[<level>|default] [--default]",
        takes_argument: true,
        action: LocalAction::Effort,
        tag: "talaria",
    },
    LocalCommand {
        name: "context",
        aliases: &[],
        summary: "Show what fills the model's context window",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Context,
        tag: "talaria",
    },
    LocalCommand {
        name: "instructions",
        aliases: &[],
        summary: "List the instruction files Hermes read, and edit one",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Instructions,
        tag: "talaria",
    },
    LocalCommand {
        name: "compact",
        aliases: &["compress"],
        summary: "Summarize earlier conversation to free context",
        args_hint: "[focus] [--preview] [here N]",
        takes_argument: true,
        action: LocalAction::Compact,
        tag: "talaria",
    },
    LocalCommand {
        name: "usage",
        aliases: &["cost", "stats"],
        summary: "Show this session's tokens, calls and cost",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Usage,
        tag: "talaria",
    },
    LocalCommand {
        name: "permissions",
        tag: "talaria",
        aliases: &[],
        summary: "Show approval rules or change the approval tiers",
        args_hint: "[log | rules | manual | smart | off | session off | session default]",
        takes_argument: true,
        action: LocalAction::Permissions,
    },
    LocalCommand {
        name: "cd",
        tag: "talaria",
        aliases: &[],
        summary: "Show or move the session's working folder",
        args_hint: "[<path>|-]",
        takes_argument: true,
        action: LocalAction::Cd,
    },
    LocalCommand {
        name: "queue",
        aliases: &["q"],
        summary: "Select a queued prompt, or queue one while Hermes works",
        args_hint: "[text]",
        takes_argument: true,
        action: LocalAction::Queue,
        tag: "talaria",
    },
    LocalCommand {
        name: "steer",
        aliases: &["s"],
        summary: "Send a note the running turn reads after its next tool call",
        args_hint: "<text>",
        takes_argument: true,
        action: LocalAction::Steer,
        tag: "talaria",
    },
    LocalCommand {
        name: "resume",
        aliases: &[],
        summary: "Open the session picker, or switch to one session",
        args_hint: "[<session id>]",
        takes_argument: true,
        action: LocalAction::Resume,
        tag: "talaria",
    },
    LocalCommand {
        name: "rename",
        aliases: &[],
        summary: "Rename the current session",
        args_hint: "[<title>]",
        takes_argument: true,
        action: LocalAction::Rename,
        tag: "talaria",
    },
    LocalCommand {
        name: "branch",
        aliases: &[],
        summary: "Copy this conversation into a new session and switch to it; the original stays as it was",
        args_hint: "[<name for the new session>]",
        takes_argument: true,
        action: LocalAction::Branch,
        tag: "talaria",
    },
    LocalCommand {
        name: "export",
        aliases: &[],
        summary: "Export a session to a file",
        args_hint: "[--no-redact] [file]",
        takes_argument: true,
        action: LocalAction::Export,
        tag: "talaria",
    },
    LocalCommand {
        name: "copy",
        aliases: &[],
        summary: "Copy a finished assistant reply",
        args_hint: "[N|link]",
        takes_argument: true,
        action: LocalAction::Copy,
        tag: "talaria",
    },
    LocalCommand {
        name: "agents",
        aliases: &["tasks"],
        summary: "Show the session's subagents; `pause` and `resume` switch spawning",
        args_hint: "[pause|resume]",
        takes_argument: true,
        action: LocalAction::Agents,
        tag: "talaria",
    },
    LocalCommand {
        name: "changes",
        aliases: &[],
        summary: "Review the foreground session's changed files",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Review,
        tag: "talaria",
    },
    LocalCommand {
        name: "config",
        aliases: &["settings"],
        summary: "Show and change Hermes settings for this profile",
        args_hint: "[filter | key=value …]",
        takes_argument: true,
        action: LocalAction::Config,
        tag: "talaria",
    },
    LocalCommand {
        name: "doctor",
        aliases: &[],
        summary: "Check the link to the Hermes gateway",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Doctor,
        tag: "talaria",
    },
    LocalCommand {
        name: "profiles",
        aliases: &[],
        summary: "List Hermes profiles, and why one is not served",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Profiles,
        tag: "talaria",
    },
    LocalCommand {
        name: "hosts",
        aliases: &["remotes"],
        summary: "Switch hosts and manage remote gateways",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Hosts,
        tag: "talaria",
    },
    LocalCommand {
        name: "providers",
        aliases: &[],
        summary: "Set up provider keys, accounts and endpoints",
        args_hint: "[keys|accounts|endpoints]",
        takes_argument: true,
        action: LocalAction::Providers(crate::providers::OpenTarget::Tab(
            crate::providers::ProvidersTab::Keys,
        )),
        tag: "talaria",
    },
    LocalCommand {
        name: "models",
        aliases: &[],
        summary: "Show and change the profile's model roles",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::ModelRoles,
        tag: "talaria",
    },
    LocalCommand {
        name: "mcp",
        aliases: &[],
        summary: "Manage MCP servers for this profile",
        args_hint: "[servers | catalogue | apply]",
        takes_argument: true,
        action: LocalAction::Mcp(crate::mcp::McpOpen::Tab(crate::mcp::McpTab::Servers)),
        tag: "talaria",
    },
    LocalCommand {
        name: "capabilities",
        aliases: &[],
        summary: "Browse skills, toolsets and plugins for this profile",
        args_hint: "[skills|hub|toolsets|plugins]",
        takes_argument: true,
        action: LocalAction::Capabilities,
        tag: "talaria",
    },
    LocalCommand {
        name: "memory-settings",
        aliases: &[],
        summary: "Memory settings, the skill curator, and what Hermes has learned",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::MemorySettings,
        tag: "talaria",
    },
    LocalCommand {
        name: "hooks",
        aliases: &[],
        summary: "See, add and remove the commands that Hermes runs by itself",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Hooks,
        tag: "talaria",
    },
    LocalCommand {
        name: "rooms",
        aliases: &[],
        summary: "Read the group chats of Hermes and watch them live",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Rooms,
        tag: "talaria",
    },
    LocalCommand {
        name: "cron",
        aliases: &[],
        summary: "Manage scheduled jobs for this profile",
        args_hint: "[list|new]",
        takes_argument: true,
        action: LocalAction::Cron,
        tag: "talaria",
    },
    LocalCommand {
        name: "connectors",
        aliases: &[],
        summary: "Show connector accounts and messaging platforms",
        args_hint: "",
        takes_argument: true,
        action: LocalAction::Connectors(ConnectorsOpen::Tab(ConnectorsTab::Connectors)),
        tag: "talaria",
    },
    LocalCommand {
        name: "messaging",
        aliases: &[],
        summary: "Show messaging platforms and connector accounts",
        args_hint: "",
        takes_argument: true,
        action: LocalAction::Connectors(ConnectorsOpen::Tab(ConnectorsTab::Messaging)),
        tag: "talaria",
    },
    LocalCommand {
        name: "handoff",
        aliases: &[],
        summary: "Continue this session on a messaging platform",
        args_hint: "[platform]",
        takes_argument: true,
        action: LocalAction::Handoff,
        tag: "talaria",
    },
    LocalCommand {
        name: "configure",
        aliases: &[],
        summary: "Describe configuration changes, review them, then apply",
        args_hint: "<what you want to change>",
        takes_argument: true,
        action: LocalAction::Configure,
        tag: "talaria",
    },
    LocalCommand {
        name: "workflows",
        aliases: &[],
        summary: "Watch and control a workflow run",
        args_hint: "<run-folder>",
        takes_argument: true,
        action: LocalAction::Workflows,
        tag: "talaria",
    },
    LocalCommand {
        name: "second-opinion",
        aliases: &[],
        summary: "Preview a branch review by other providers",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::SecondOpinion,
        tag: "talaria",
    },
    LocalCommand {
        name: "hyper",
        aliases: &["hivecode"],
        summary: "Handle plain prompts as multi-agent workflows",
        args_hint: "[on|off|status|reinstall|plan|from-plan <path>|<prompt>]",
        takes_argument: true,
        action: LocalAction::Hivecode,
        tag: "talaria",
    },
    LocalCommand {
        name: "swarm",
        aliases: &[],
        summary: "Set up a swarm that finds something out",
        args_hint: "[<goal>|<file>.charter.json]",
        takes_argument: true,
        action: LocalAction::Swarm,
        tag: "talaria",
    },
    LocalCommand {
        name: "session-yes",
        aliases: &[],
        summary: "Start this session's workflows and swarms without asking",
        args_hint: "[on [<tokens for each plan>]|off]",
        takes_argument: true,
        action: LocalAction::SessionYes,
        tag: "talaria",
    },
    LocalCommand {
        name: "kanban",
        aliases: &[],
        summary: "View a shared task board",
        args_hint: "[board]",
        takes_argument: true,
        action: LocalAction::Kanban,
        tag: "talaria",
    },
    LocalCommand {
        name: "voice",
        aliases: &[],
        summary: "Control push-to-talk and read-aloud",
        args_hint: "[on|off|status|stop|read|mode]",
        takes_argument: true,
        action: LocalAction::Voice,
        tag: "talaria",
    },
    LocalCommand {
        name: "layout",
        aliases: &[],
        summary: "Change the workspace layout",
        args_hint: "panel|bar|menu|mouse",
        takes_argument: true,
        action: LocalAction::Layout,
        tag: "talaria",
    },
    LocalCommand {
        name: "thinking",
        aliases: &[],
        summary: "Show reasoning as one line per block or in full in this view",
        args_hint: "[collapsed|full] (without an argument: toggle)",
        takes_argument: true,
        action: LocalAction::Thinking,
        tag: "talaria",
    },
    LocalCommand {
        name: "verbose",
        aliases: &["tools"],
        summary: "Change how tool calls appear in this view",
        args_hint: "[full|compact|quiet|off] (without an argument: cycle)",
        takes_argument: true,
        action: LocalAction::Verbose,
        tag: "talaria",
    },
    LocalCommand {
        name: "clear",
        aliases: &[],
        summary: "Start a new session in this folder; the previous session keeps running",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Clear,
        tag: "talaria",
    },
    LocalCommand {
        name: "mark",
        aliases: &[],
        summary: "Bookmark and keep this flight",
        args_hint: "[note]",
        takes_argument: true,
        action: LocalAction::Mark,
        tag: "talaria",
    },
    LocalCommand {
        name: "help",
        aliases: &[],
        summary: "Show Talaria's keys and commands; /help hermes shows Hermes's list",
        args_hint: "[hermes|skills|<text>]",
        takes_argument: true,
        action: LocalAction::Help,
        tag: "talaria",
    },
];

/// The five rewind commands, in table order. Issue #233.
pub const LOCAL_COMMANDS: &[LocalCommand] = &[
    LocalCommand {
        name: "rewind",
        aliases: &["checkpoint"],
        summary: "Go back to an earlier prompt: rewind the conversation, and restore files when checkpoints are on",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Rewind,
        tag: "talaria",
    },
    LocalCommand {
        name: "undo",
        aliases: &[],
        summary: "Remove your last N prompts and their replies (default 1)",
        args_hint: "[N]",
        takes_argument: true,
        action: LocalAction::Undo,
        tag: "talaria",
    },
    LocalCommand {
        name: "retry",
        aliases: &[],
        summary: "Remove the last prompt and its reply, then send the prompt again",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Retry,
        tag: "talaria",
    },
    LocalCommand {
        name: "rollback",
        aliases: &[],
        summary: "List, compare or restore file checkpoints",
        args_hint: "[list] | diff <n> | <n> [file] [--all]",
        takes_argument: true,
        action: LocalAction::Rollback,
        tag: "talaria",
    },
    LocalCommand {
        name: "diff",
        aliases: &[],
        summary: "Show what changed since Hermes's oldest kept checkpoint",
        args_hint: "[--stat]",
        takes_argument: true,
        action: LocalAction::Diff,
        tag: "talaria",
    },
    LocalCommand {
        name: "fleet",
        aliases: &[],
        summary: "Show every live session and peek, reply, stop or open one",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Fleet,
        tag: "talaria",
    },
];

/// Background-process commands, after the rewind commands.
const BACKGROUND_COMMANDS: &[LocalCommand] = &[
    LocalCommand {
        name: "processes",
        aliases: &[],
        summary: "Show this session's background processes, with live output and kill",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Processes,
        tag: "talaria",
    },
    LocalCommand {
        name: "bg",
        aliases: &["background"],
        summary: "Run a prompt on a fresh agent in the background; the answer appears here",
        args_hint: "<prompt>",
        takes_argument: true,
        action: LocalAction::Bg,
        tag: "talaria",
    },
    LocalCommand {
        name: "stop",
        aliases: &[],
        summary: "Stop the running turn and this session's background processes",
        args_hint: "",
        takes_argument: false,
        action: LocalAction::Stop,
        tag: "talaria",
    },
];

/// The order the bare list shows the table in: the commands reached for in a conversation,
/// then the ones that set Talaria or Hermes up, then the ones that leave, stop or take work
/// back (see [`LocalCommand::listed_last`]), with `quit` last.
///
/// A command that is missing here follows the listed ones of its kind, in table order.
const LISTED: &[&str] = &[
    "help",
    "model",
    "effort",
    "resume",
    "fleet",
    "agents",
    "context",
    "usage",
    "compact",
    "changes",
    "diff",
    "copy",
    "btw",
    "queue",
    "steer",
    "bg",
    "processes",
    "branch",
    "rename",
    "export",
    "mark",
    "cd",
    "permissions",
    "thinking",
    "layout",
    "theme",
    "skin",
    "voice",
    "config",
    "configure",
    "verbose",
    "models",
    "providers",
    "profiles",
    "hosts",
    "mcp",
    "capabilities",
    "connectors",
    "messaging",
    "rooms",
    "handoff",
    "instructions",
    "memory-settings",
    "cron",
    "hooks",
    "kanban",
    "workflows",
    "second-opinion",
    "hyper",
    "swarm",
    "session-yes",
    "doctor",
    "rewind",
    "rollback",
    "undo",
    "retry",
    "stop",
    "clear",
    "quit",
];

/// What Hermes runs for `/help hermes`.
const HERMES_HELP: &str = "/help";

/// The ordered local table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalCommandTable {
    commands: Vec<LocalCommand>,
    /// Positions in `commands`, in the order the bare list shows them.
    listed: Vec<usize>,
}

fn builtin_commands() -> impl Iterator<Item = &'static LocalCommand> {
    BUILTIN
        .iter()
        .chain(LOCAL_COMMANDS)
        .chain(BACKGROUND_COMMANDS)
}

/// Workspace references belong to prompts and to slash arguments that can carry them.
#[must_use]
pub fn slash_allows_mentions(draft: &str) -> bool {
    let Some(rest) = draft.strip_prefix('/') else {
        return true;
    };
    let Some((name, _)) = rest.split_once(char::is_whitespace) else {
        return false;
    };
    if name.is_empty() || name.contains(['@', '/']) {
        return false;
    }
    let name = name.to_lowercase();
    builtin_commands()
        .find(|command| command.answers_to(&name))
        .is_none_or(|command| {
            matches!(
                command.action,
                LocalAction::Btw | LocalAction::Queue | LocalAction::Steer
            )
        })
}

impl LocalCommandTable {
    /// The built-in table, in the order the palette lists it.
    #[must_use]
    pub fn builtin() -> Self {
        let commands: Vec<LocalCommand> = builtin_commands().cloned().collect();
        let mut listed: Vec<usize> = (0..commands.len()).collect();
        // The sort is stable, so commands with the same key keep table order.
        listed.sort_by_cached_key(|index| {
            let command = &commands[*index];
            let place = LISTED.iter().position(|name| *name == command.name);
            (
                command.listed_last(),
                command.action == LocalAction::Quit,
                place.unwrap_or(LISTED.len()),
            )
        });
        Self { commands, listed }
    }

    /// Find by name or alias. The slash is optional. Case does not matter.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&LocalCommand> {
        let key = name.strip_prefix('/').unwrap_or(name).to_lowercase();
        self.commands
            .iter()
            .find(|command| command.answers_to(&key))
    }

    /// Entries in table order.
    pub fn iter(&self) -> impl Iterator<Item = &LocalCommand> {
        self.commands.iter()
    }

    /// Entries in the order the bare list shows them: common commands first, and the ones
    /// that leave, stop or take work back last.
    pub fn listed(&self) -> impl Iterator<Item = &LocalCommand> {
        self.listed.iter().map(|index| &self.commands[*index])
    }
}

/// The line Hermes should run, when a typed line names a command Talaria answers but its
/// argument asks for Hermes's.
///
/// Bare `/help` is Talaria's and sends nothing. `/help hermes` is Hermes's own `/help`. `/help`
/// with any other argument goes to Hermes as it was typed, so `/help skills` and
/// `/help <text>` keep the meaning Hermes gives them. Every other line is `None`, and so is a
/// line the slash grammar reads as prose, such as `//help hermes`.
#[must_use]
pub fn forwarded_to_hermes(line: &str) -> Option<String> {
    let typed = line.trim();
    let parsed = parse_slash_line(typed)?;
    let command = lookup(&parsed.name)?;
    if command.action != LocalAction::Help || parsed.arg.is_empty() {
        return None;
    }
    Some(if parsed.arg.eq_ignore_ascii_case("hermes") {
        HERMES_HELP.to_owned()
    } else {
        typed.to_owned()
    })
}

/// Find any command of Talaria by name or alias, also those that [`lookup`] leaves to
/// [`LocalCommandTable`]. The slash is optional.
#[must_use]
pub fn builtin(name: &str) -> Option<&'static LocalCommand> {
    let key = name.strip_prefix('/').unwrap_or(name).to_lowercase();
    builtin_commands().find(|command| command.answers_to(&key))
}

/// Find a local command by name or alias, without the leading slash.
#[must_use]
pub fn lookup(name: &str) -> Option<&'static LocalCommand> {
    let key = name.strip_prefix('/').unwrap_or(name).to_lowercase();
    BUILTIN
        .iter()
        .chain(BACKGROUND_COMMANDS)
        .find(|command| command.answers_to(&key))
}

/// Parse a typed line into its action and argument text.
///
/// The line follows the slash grammar, so prose such as `//quit` is refused even though
/// [`lookup`] accepts a name with one slash. A command that takes no argument refuses one: the
/// refusal reads `<command> does not take an argument.`
pub fn parse(line: &str) -> Result<(LocalAction, String), String> {
    let trimmed = line.trim();
    let unknown = || {
        let name = trimmed.split_whitespace().next().unwrap_or_default();
        format!("{name} is not a Talaria command.")
    };
    let parsed = parse_slash_line(trimmed).ok_or_else(unknown)?;
    let command = lookup(&parsed.name).ok_or_else(unknown)?;
    let argument = parsed.arg.as_str();
    if !command.takes_argument && !argument.is_empty() {
        // The review's command keeps the wording its own issue settled.
        if command.action == LocalAction::Review {
            return Err(format!("/{} takes no arguments.", command.name));
        }
        if command.action == LocalAction::ModelRoles {
            return Err("Usage: /models".to_owned());
        }
        return Err(format!("/{} does not take an argument.", command.name));
    }
    let action = if command.name == "providers" {
        LocalAction::Providers(
            crate::providers::parse_providers_args(argument).map_err(str::to_owned)?,
        )
    } else {
        command.action.clone()
    };
    Ok((action, argument.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rejects_prose_that_looks_like_local_commands() {
        for typed in [
            "//quit",
            "//clear",
            "//model example",
            "  //quit",
            "/quit/now",
            "/ quit",
        ] {
            assert!(parse(typed).is_err(), "{typed:?}");
        }
    }

    #[test]
    fn lookup_accepts_quit_with_or_without_one_slash() {
        for name in ["quit", "/quit"] {
            assert_eq!(
                lookup(name).map(|command| &command.action),
                Some(&LocalAction::Quit)
            );
        }
        assert!(lookup("//quit").is_none());
    }

    #[test]
    fn parse_accepts_single_slash_commands_and_their_arguments() {
        for (typed, action, argument) in [
            ("/quit", LocalAction::Quit, ""),
            ("/clear", LocalAction::Clear, ""),
            ("/help", LocalAction::Help, ""),
            ("/help hermes", LocalAction::Help, "hermes"),
            ("/verbose off", LocalAction::Verbose, "off"),
            (
                "  /MoDeL example  --default  ",
                LocalAction::Model,
                "example  --default",
            ),
        ] {
            assert_eq!(parse(typed), Ok((action, argument.to_owned())), "{typed:?}");
        }
    }

    #[test]
    fn second_opinion_is_local_and_takes_no_arguments() {
        let table = LocalCommandTable::builtin();
        assert!(table.listed().any(|entry| entry.name == "second-opinion"));
        assert_eq!(
            parse("/second-opinion"),
            Ok((LocalAction::SecondOpinion, String::new()))
        );
        assert_eq!(
            parse("/second-opinion yes"),
            Err("/second-opinion does not take an argument.".to_owned())
        );
        assert_eq!(forwarded_to_hermes("/second-opinion"), None);
    }

    #[test]
    fn tool_verbosity_is_a_local_command_with_a_tools_alias() {
        let table = LocalCommandTable::builtin();
        assert!(table.listed().any(|entry| entry.name == "verbose"));
        for name in ["verbose", "tools"] {
            assert_eq!(table.find(name).map(|entry| entry.name), Some("verbose"));
            assert_eq!(
                parse(&format!("/{name} off")),
                Ok((LocalAction::Verbose, "off".into()))
            );
            assert_eq!(forwarded_to_hermes(&format!("/{name} off")), None);
        }
        assert_eq!(
            crate::automation::canonical_name("/verbose off", None),
            None
        );
    }

    #[test]
    fn hosts_and_remotes_open_the_same_overlay() {
        for name in ["/hosts", "/remotes"] {
            assert_eq!(parse(name), Ok((LocalAction::Hosts, String::new())));
            assert!(parse(&format!("{name} extra")).is_err());
        }
    }

    #[test]
    fn only_hyper_is_listed_but_both_names_dispatch_every_subcommand() {
        let table = LocalCommandTable::builtin();
        let names: Vec<_> = table
            .listed()
            .filter(|entry| entry.action == LocalAction::Hivecode)
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, ["hyper"]);
        for name in ["hyper", "hivecode"] {
            assert_eq!(table.find(name).unwrap().name, "hyper");
            for arg in [
                "",
                "on",
                "off",
                "status",
                "reinstall",
                "plan",
                "from-plan a.md",
            ] {
                assert_eq!(
                    parse(&format!("/{name} {arg}")).unwrap(),
                    (LocalAction::Hivecode, arg.to_owned())
                );
            }
        }
    }

    #[test]
    fn help_is_talarias_and_takes_an_argument_for_hermes() {
        let table = LocalCommandTable::builtin();
        let help = table.find("/help").expect("/help");
        assert_eq!(help.action, LocalAction::Help);
        assert!(help.takes_argument);
        assert!(help.aliases.is_empty());
        assert!(help.summary.contains("/help hermes"), "{}", help.summary);
        assert_eq!(help.args_hint, "[hermes|skills|<text>]");
        assert_eq!(parse("/help"), Ok((LocalAction::Help, String::new())));
    }

    #[test]
    fn only_help_with_an_argument_is_forwarded() {
        for (typed, sent) in [
            ("/help hermes", Some("/help")),
            ("/help  Hermes  ", Some("/help")),
            ("  /HELP hermes", Some("/help")),
            ("/help skills", Some("/help skills")),
            ("/help  resume a session ", Some("/help  resume a session")),
            ("/help hermes skills", Some("/help hermes skills")),
            ("/Help Skills", Some("/Help Skills")),
            ("/help", None),
            ("  /help  ", None),
            ("/helpful hermes", None),
            ("/quit hermes", None),
            ("/model hermes", None),
            ("help hermes", None),
            // Two slashes are prose in the shared grammar, so nothing is forwarded.
            ("//help hermes", None),
            ("//help skills", None),
            ("  //help hermes", None),
            ("/help/hermes x", None),
            ("/ help hermes", None),
            ("/", None),
            ("", None),
        ] {
            assert_eq!(forwarded_to_hermes(typed).as_deref(), sent, "{typed:?}");
        }
    }

    #[test]
    fn every_command_has_a_place_in_the_bare_list() {
        let table = LocalCommandTable::builtin();
        let listed: Vec<&str> = table.listed().map(|command| command.name).collect();
        let mut sorted = listed.clone();
        sorted.sort_unstable();
        let mut names: Vec<&str> = table.iter().map(|command| command.name).collect();
        names.sort_unstable();
        assert_eq!(sorted, names, "the bare list holds the table, once each");
        for command in table.iter() {
            assert!(
                LISTED.contains(&command.name),
                "/{} has no place in LISTED",
                command.name
            );
        }
        assert_eq!(
            LISTED.len(),
            names.len(),
            "LISTED names a command twice or one that is gone"
        );

        // The commands that end something come after every other one, with quit last.
        let first_ending = listed
            .iter()
            .position(|name| table.find(name).is_some_and(LocalCommand::listed_last))
            .expect("an ending command");
        let ending = &listed[first_ending..];
        assert_eq!(
            ending,
            [
                "rewind", "rollback", "undo", "retry", "stop", "clear", "quit"
            ]
        );
        assert!(
            ending
                .iter()
                .all(|name| table.find(name).is_some_and(LocalCommand::listed_last))
        );
        assert_eq!(listed.first(), Some(&"help"));
    }

    #[test]
    fn table_order_is_not_the_bare_list_order() {
        // Lookups and the key sheet read the table as it is written; only the bare list reads
        // it in `LISTED` order.
        let table = LocalCommandTable::builtin();
        assert_eq!(
            table.iter().next().map(|command| command.name),
            Some("quit")
        );
    }
}
