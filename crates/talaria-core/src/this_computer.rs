//! What a page says when it works with the Hermes on this computer only, and the person has
//! chosen a remote one.
//!
//! The rule itself is not here: the application decides what may reach the Hermes on this
//! computer. This module names the pages and gives each of them one true sentence.

use crate::text::sanitize;

/// The remote Hermes the person has chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Remote {
    name: Option<String>,
    connected: bool,
}

impl Remote {
    /// `name` is the one the person gave the saved remote.
    #[must_use]
    pub fn new(name: Option<&str>, connected: bool) -> Self {
        Self {
            name: name
                .map(|name| sanitize(name).trim().to_owned())
                .filter(|name| !name.is_empty()),
            connected,
        }
    }

    /// The name to show.
    #[must_use]
    pub fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("a remote Hermes")
    }

    /// The reason in a row of a list. The row names the page already, and a narrow window cuts the
    /// end off.
    #[must_use]
    pub fn reason_in_a_list(&self) -> String {
        format!("Only with the Hermes on this computer. {}", self.chosen())
    }

    /// Which Hermes the screen belongs to.
    fn chosen(&self) -> String {
        let name = self.name();
        if self.connected {
            format!("You are connected to {name}.")
        } else {
            format!("You have chosen {name}.")
        }
    }
}

/// A page, or the part of one, that works with the Hermes on this computer only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum OnlyHere {
    Settings,
    ModelRoles,
    MemorySettings,
    HealthCheck,
    Messaging,
    Connectors,
    Kanban,
    Configure,
    Fleet,
    Hooks,
    /// The Skills tab of `/capabilities`.
    Skills,
    /// The Toolsets tab of `/capabilities`.
    Toolsets,
    /// The list of plugins that can be installed.
    PluginCatalog,
    /// The one source that a search of the skill hub is kept to.
    HubSources,
    /// A tool server's own switch in `/mcp`.
    ServerSwitch,
    /// The switches of a server's single tools in `/mcp`.
    ToolSwitches,
    RunNow,
    RunHistory,
    StopRun,
    EditJob,
    /// Where a job can send its result, besides the inbox and this computer's files.
    DeliveryTargets,
    /// The Keys tab of `/providers`.
    KeyList,
    /// The Accounts tab of `/providers`.
    AccountList,
    /// The Endpoints tab of `/providers`.
    Endpoints,
    /// Signing in to a provider with an account instead of a key.
    AccountSignIn,
    /// Hermes takes this one key only over its web address.
    OpenRouterKey,
}

impl OnlyHere {
    /// What works with the Hermes on this computer only. One thing, so that "works" fits.
    fn subject(self) -> &'static str {
        match self {
            Self::Settings => "The settings page",
            Self::ModelRoles => "The page of model roles",
            Self::MemorySettings => "The memory settings page",
            Self::HealthCheck => "The gateway health check",
            Self::Messaging => "The messaging page",
            Self::Connectors => "The connectors page",
            Self::Kanban => "The task board",
            Self::Configure => "The /configure page",
            Self::Fleet => "The fleet view",
            Self::Hooks => "The page of shell hooks",
            Self::Skills => "The list of skills",
            Self::Toolsets => "The list of toolsets",
            Self::PluginCatalog => "The plugin catalog",
            Self::HubSources => "Choosing a source of the skill hub",
            Self::ServerSwitch => "Turning a server on or off",
            Self::ToolSwitches => "Choosing the tools of a server",
            Self::RunNow => "Run now",
            Self::RunHistory => "The run history",
            Self::StopRun => "Stopping a run",
            Self::EditJob => "Changing a job",
            Self::DeliveryTargets => "The list of messaging targets",
            Self::KeyList => "The list of keys",
            Self::AccountList => "The list of accounts",
            Self::Endpoints => "The list of your own endpoints",
            Self::AccountSignIn => "Signing in with an account",
            Self::OpenRouterKey => "Changing the OpenRouter key",
        }
    }

    /// The command that opens it.
    fn command(self) -> &'static str {
        match self {
            Self::Settings => "/config",
            Self::ModelRoles => "/models",
            Self::MemorySettings => "/memory-settings",
            Self::HealthCheck => "/doctor",
            Self::Messaging => "/messaging",
            Self::Connectors => "/connectors",
            Self::Kanban => "/kanban",
            Self::Configure => "/configure",
            Self::Fleet => "/fleet",
            Self::Hooks => "/hooks",
            Self::Skills | Self::Toolsets | Self::PluginCatalog | Self::HubSources => {
                "/capabilities"
            }
            Self::ServerSwitch | Self::ToolSwitches => "/mcp",
            Self::RunNow
            | Self::RunHistory
            | Self::StopRun
            | Self::EditJob
            | Self::DeliveryTargets => "/cron",
            Self::KeyList
            | Self::AccountList
            | Self::Endpoints
            | Self::AccountSignIn
            | Self::OpenRouterKey => "/providers",
        }
    }

    /// The whole answer: what it is, why it is not here, and what works instead.
    #[must_use]
    pub fn sentence(self, remote: &Remote) -> String {
        let way = match (self, &remote.name) {
            // The health check has a command for a remote that needs no second computer.
            (Self::HealthCheck, Some(name)) => {
                format!("To check {name}, run `talaria doctor --remote {name}`.")
            }
            (Self::HealthCheck, None) => "On that computer, run `talaria doctor`.".to_owned(),
            _ => format!(
                "On that computer, start `talaria` and give {}.",
                self.command()
            ),
        };
        format!(
            "{} works with the Hermes on this computer only. {} {way}",
            self.subject(),
            remote.chosen()
        )
    }
}

/// The slash commands whose page works with the Hermes on this computer only.
pub const COMMANDS: [(&str, OnlyHere); 10] = [
    ("config", OnlyHere::Settings),
    ("doctor", OnlyHere::HealthCheck),
    ("models", OnlyHere::ModelRoles),
    ("memory-settings", OnlyHere::MemorySettings),
    ("connectors", OnlyHere::Connectors),
    ("messaging", OnlyHere::Messaging),
    ("configure", OnlyHere::Configure),
    ("kanban", OnlyHere::Kanban),
    ("fleet", OnlyHere::Fleet),
    ("hooks", OnlyHere::Hooks),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_names_the_page_the_remote_and_a_way_that_works() {
        let work = Remote::new(Some("work"), true);
        assert_eq!(
            OnlyHere::Settings.sentence(&work),
            "The settings page works with the Hermes on this computer only. You are connected to \
             work. On that computer, start `talaria` and give /config."
        );
        assert_eq!(
            OnlyHere::HealthCheck.sentence(&work),
            "The gateway health check works with the Hermes on this computer only. You are \
             connected to work. To check work, run `talaria doctor --remote work`."
        );
    }

    #[test]
    fn a_remote_that_is_away_or_has_no_name_is_not_called_connected_or_named() {
        let away = Remote::new(Some("work"), false);
        assert_eq!(
            away.reason_in_a_list(),
            "Only with the Hermes on this computer. You have chosen work."
        );
        let text = OnlyHere::Kanban.sentence(&away);
        assert!(text.contains("You have chosen work."), "{text}");
        assert!(!text.contains("connected"), "{text}");
        let unknown = Remote::new(Some(" "), true);
        let text = OnlyHere::HealthCheck.sentence(&unknown);
        assert!(text.contains("connected to a remote Hermes."), "{text}");
        assert!(text.ends_with("On that computer, run `talaria doctor`."));
        assert!(!text.contains("--remote"), "{text}");
    }

    #[test]
    fn every_closed_command_is_one_of_talaria() {
        let table = crate::commands::LocalCommandTable::builtin();
        for (name, page) in COMMANDS {
            assert!(table.iter().any(|command| command.name == name), "{name}");
            assert_eq!(page.command(), format!("/{name}"));
        }
    }
}
