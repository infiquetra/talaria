//! Host selection and gateway management. The application owns all sign-in data.

use crate::{profiles::names::is_profile_slug, text::is_neutralized};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub url: String,
    pub provider: Option<String>,
}

/// Only display information. The local gateway has no remote configuration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Host {
    pub remote: Option<Remote>,
    pub default_profile: Option<String>,
    /// The fallback is shown in details, but must not be saved as an explicit override.
    pub inherited_profile: Option<String>,
    pub connected: bool,
    pub startup_default: bool,
    pub status: String,
    pub live: Option<String>,
}

impl Host {
    pub fn name(&self) -> &str {
        self.remote.as_ref().map_or("local", |r| &r.name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    Up,
    Down,
    Back,
    Enter,
    New,
    Edit,
    Remove,
    Login,
    Logout,
    SetDefault,
    Refresh,
    Connect,
    Filter,
    Char(char),
    Paste(String),
    Tab,
    BackTab,
    Backspace,
    ClearLine,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Close,
    Refresh(String),
    Connect {
        name: Option<String>,
        folder: Option<String>,
    },
    /// The application checks the previous URL again while holding the registry lock.
    Save {
        remote: Remote,
        default_profile: Option<String>,
        previous_url: Option<String>,
    },
    Remove(String),
    Login(String),
    CancelLogin,
    Logout(String),
    SetDefault(Option<String>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    List,
    Filter,
    Folder(String),
    Form {
        /// Alias, gateway URL, sign-in provider and startup profile, in order.
        fields: [String; 4],
        focused: usize,
        editing: bool,
    },
    Confirm(Effect),
    Login,
    Busy,
}

pub struct View<'a> {
    pub rows: Vec<&'a Host>,
    pub selected: usize,
    pub mode: &'a Mode,
    pub filter: &'a str,
    pub notice: &'a str,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hosts {
    rows: Vec<Host>,
    selected: usize,
    mode: Mode,
    filter: String,
    notice: String,
}

impl Hosts {
    pub fn new(rows: Vec<Host>) -> Self {
        let selected = rows.iter().position(|host| host.connected).unwrap_or(0);
        Self {
            rows,
            selected,
            ..Self::default()
        }
    }

    fn visible(&self) -> impl Iterator<Item = &Host> {
        let filter = self.filter.to_ascii_lowercase();
        self.rows
            .iter()
            .filter(move |host| host.name().contains(&filter))
    }

    pub fn selected(&self) -> Option<&Host> {
        self.visible().nth(self.selected)
    }

    pub fn view(&self) -> View<'_> {
        View {
            rows: self.visible().collect(),
            selected: self.selected,
            mode: &self.mode,
            filter: &self.filter,
            notice: &self.notice,
        }
    }

    pub fn replace(&mut self, rows: Vec<Host>) {
        let previous = self
            .selected()
            .and_then(|host| host.remote.as_ref())
            .map(|r| r.name.clone());
        self.rows = rows;
        let index = self
            .visible()
            .position(|host| host.remote.as_ref().map(|r| &r.name) == previous.as_ref());
        self.selected = index.unwrap_or(0);
    }

    fn remote(&mut self, name: &str) -> Option<&mut Host> {
        self.rows
            .iter_mut()
            .find(|host| host.remote.as_ref().is_some_and(|r| r.name == name))
    }

    pub fn set_live(&mut self, name: &str, text: String) {
        if let Some(host) = self.remote(name) {
            host.live = Some(text);
        }
    }

    /// Correct what the row says about the saved sign-in.
    pub fn set_status(&mut self, name: &str, text: String) {
        if let Some(host) = self.remote(name) {
            host.status = text;
        }
    }

    pub fn finish(&mut self, notice: impl Into<String>) {
        self.mode = Mode::List;
        self.notice = notice.into();
    }

    pub fn login_active(&self) -> bool {
        matches!(self.mode, Mode::Login)
    }

    pub fn text_focus(&self) -> bool {
        matches!(
            self.mode,
            Mode::Filter | Mode::Folder(_) | Mode::Form { .. }
        )
    }

    pub fn input(&mut self, input: Input) -> Option<Effect> {
        if self.login_active() {
            return (input == Input::Back).then(|| {
                self.finish("Sign-in cancelled.");
                Effect::CancelLogin
            });
        }
        if matches!(self.mode, Mode::Busy) {
            return (input == Input::Back).then_some(Effect::Close);
        }
        if input == Input::Back {
            if self.mode == Mode::List && self.filter.is_empty() {
                return Some(Effect::Close);
            }
            if matches!(self.mode, Mode::Filter | Mode::List) {
                self.filter.clear();
                self.selected = 0;
            }
            self.finish("");
            return None;
        }
        if let Mode::Confirm(effect) = &self.mode {
            let effect = (input == Input::Enter).then(|| effect.clone())?;
            return self.start(effect);
        }
        self.notice.clear();
        match &mut self.mode {
            Mode::Filter => {
                if input == Input::Enter {
                    self.mode = Mode::List;
                } else {
                    edit(&mut self.filter, input, &mut self.notice);
                    self.selected = 0;
                }
            }
            Mode::Folder(folder) => {
                if input == Input::Enter {
                    if !folder.is_empty() && !folder.starts_with('/') {
                        self.notice =
                            "Enter an absolute folder starting with / or leave it blank.".into();
                        return None;
                    }
                    let folder = (!folder.is_empty()).then(|| folder.clone());
                    let name = self.selected()?.remote.as_ref()?.name.clone();
                    return self.start(Effect::Connect {
                        name: Some(name),
                        folder,
                    });
                }
                edit(folder, input, &mut self.notice);
            }
            Mode::Form {
                fields,
                focused,
                editing,
            } => {
                let first = usize::from(*editing);
                match input {
                    Input::Tab => {
                        *focused = if *focused == fields.len() - 1 {
                            first
                        } else {
                            *focused + 1
                        }
                    }
                    Input::BackTab => {
                        *focused = if *focused == first {
                            fields.len() - 1
                        } else {
                            *focused - 1
                        }
                    }
                    Input::Enter => return self.save(),
                    _ => edit(&mut fields[*focused], input, &mut self.notice),
                }
            }
            Mode::List => return self.list(input),
            _ => {}
        }
        None
    }

    fn list(&mut self, input: Input) -> Option<Effect> {
        match input {
            Input::Up => self.selected = self.selected.saturating_sub(1),
            Input::Down => {
                self.selected = (self.selected + 1).min(self.visible().count().saturating_sub(1))
            }
            Input::Filter => self.mode = Mode::Filter,
            Input::New => {
                self.mode = Mode::Form {
                    fields: Default::default(),
                    focused: 0,
                    editing: false,
                }
            }
            _ => {
                let host = self.selected()?;
                let name = host.remote.as_ref().map(|r| r.name.clone());
                match input {
                    Input::SetDefault => {
                        return self
                            .start(Effect::SetDefault(name.filter(|_| !host.startup_default)));
                    }
                    Input::Connect if host.connected => {
                        self.notice = "Already connected to this host.".into()
                    }
                    Input::Connect if name.is_none() => {
                        return self.start(Effect::Connect { name, folder: None });
                    }
                    Input::Connect => self.mode = Mode::Folder(String::new()),
                    Input::Remove if host.connected => {
                        self.notice = "Switch to another host before removing this one.".into()
                    }
                    Input::Edit => {
                        let remote = host.remote.as_ref()?;
                        self.mode = Mode::Form {
                            fields: [
                                remote.name.clone(),
                                remote.url.clone(),
                                remote.provider.clone().unwrap_or_default(),
                                host.default_profile.clone().unwrap_or_default(),
                            ],
                            focused: 1,
                            editing: true,
                        };
                    }
                    Input::Refresh => {
                        let name = name?;
                        self.set_live(&name, "Checking gateway…".into());
                        return Some(Effect::Refresh(name));
                    }
                    Input::Login => {
                        let name = name?;
                        self.mode = Mode::Login;
                        return Some(Effect::Login(name));
                    }
                    Input::Logout | Input::Remove => {
                        let name = name?;
                        // The gateway ends the login itself and closes what uses it.
                        let others = if host.connected {
                            "This closes its connection here and in other Talaria windows."
                        } else {
                            "This also closes its connection in other Talaria windows."
                        };
                        if input == Input::Remove {
                            self.notice = format!("Remove {name} and end its sign-in? {others}");
                            self.mode = Mode::Confirm(Effect::Remove(name));
                        } else {
                            self.notice = format!("Sign out of {name}? {others}");
                            self.mode = Mode::Confirm(Effect::Logout(name));
                        }
                    }
                    _ => {}
                }
            }
        }
        None
    }

    fn save(&mut self) -> Option<Effect> {
        let Mode::Form {
            fields: [name, url, provider, profile],
            editing,
            ..
        } = &self.mode
        else {
            return None;
        };
        if name.is_empty() || url.is_empty() {
            self.notice = "Enter a name and gateway URL.".into();
            return None;
        }
        if !editing && self.rows.iter().any(|host| host.name() == name) {
            self.notice = "Choose a different name. This host already exists.".into();
            return None;
        }
        if !profile.is_empty() && !is_profile_slug(profile) {
            self.notice = "Use a valid profile name, or leave the profile blank.".into();
            return None;
        }
        let previous_url = if *editing {
            Some(self.selected()?.remote.as_ref()?.url.clone())
        } else {
            None
        };
        let changed = previous_url
            .as_ref()
            .is_some_and(|previous| previous != url);
        if changed && self.selected()?.connected {
            self.notice = "Switch to another host before changing this URL.".into();
            return None;
        }
        let effect = Effect::Save {
            remote: Remote {
                name: name.clone(),
                url: url.clone(),
                provider: (!provider.is_empty()).then(|| provider.clone()),
            },
            default_profile: (!profile.is_empty()).then(|| profile.clone()),
            previous_url,
        };
        if changed {
            self.notice =
                format!("Changing the URL for {name} ends its sign-in. You must sign in again.");
            self.mode = Mode::Confirm(effect);
            return None;
        }
        self.start(effect)
    }

    fn start(&mut self, effect: Effect) -> Option<Effect> {
        self.mode = Mode::Busy;
        self.notice = "Working…".into();
        Some(effect)
    }
}

fn edit(value: &mut String, input: Input, notice: &mut String) {
    let text = match input {
        Input::Char(c) => c.to_string(),
        Input::Paste(text) => text,
        Input::Backspace => {
            value.pop();
            return;
        }
        Input::ClearLine => {
            value.clear();
            return;
        }
        _ => return,
    };
    if text.len().saturating_add(value.len()) > 4096 || text.chars().any(is_neutralized) {
        *notice = "Use a single line up to 4096 bytes without invisible characters.".into();
    } else {
        value.push_str(&text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roster() -> Vec<Host> {
        vec![
            Host {
                connected: true,
                ..Host::default()
            },
            Host {
                remote: Some(Remote {
                    name: "lab".into(),
                    url: "https://lab.test".into(),
                    provider: Some("company".into()),
                }),
                default_profile: Some("dev".into()),
                inherited_profile: None,
                startup_default: true,
                status: "expires tomorrow".into(),
                live: None,
                connected: false,
            },
        ]
    }

    fn at_remote() -> Hosts {
        let mut state = Hosts::new(roster());
        state.input(Input::Down);
        state
    }

    #[test]
    fn hosts_busy_escape_dismisses_a_dial_or_save_and_ignores_other_input() {
        for start in [Input::Connect, Input::SetDefault] {
            let mut hosts = Hosts::new(vec![Host::default()]);
            assert!(hosts.input(start).is_some());
            assert_eq!(hosts.view().mode, &Mode::Busy);
            assert_eq!(hosts.input(Input::Enter), None);
            assert_eq!(hosts.input(Input::New), None);
            assert_eq!(hosts.input(Input::Back), Some(Effect::Close));
        }
    }

    #[test]
    fn hosts_overlay_lists_local_and_saved_remotes_with_connected_and_default_badges() {
        let mut state = Hosts::new(roster());
        assert!(state.view().rows[0].connected);
        assert!(state.view().rows[1].startup_default);
        state.input(Input::Filter);
        state.input(Input::Char('L'));
        state.input(Input::Paste("AB".into()));
        assert_eq!(state.view().rows.len(), 1);
        state.input(Input::Enter);
        assert_eq!(
            state.input(Input::Refresh),
            Some(Effect::Refresh("lab".into()))
        );
        state.set_live("lab", "Ready".into());
        assert_eq!(state.selected().unwrap().live.as_deref(), Some("Ready"));
        state.input(Input::Back);
        assert_eq!(state.view().rows.len(), 2);
        assert_eq!(state.input(Input::Back), Some(Effect::Close));
    }

    #[test]
    fn editing_remote_url_warns_that_bound_credentials_will_require_relogin() {
        let mut state = at_remote();
        state.input(Input::Edit);
        state.input(Input::ClearLine);
        state.input(Input::Paste("https://other.test".into()));
        assert_eq!(state.input(Input::Enter), None);
        assert!(state.view().notice.contains("sign in again"));
        let Some(Effect::Save {
            remote,
            default_profile,
            previous_url,
        }) = state.input(Input::Enter)
        else {
            panic!("expected a confirmed edit");
        };
        assert_eq!(previous_url.as_deref(), Some("https://lab.test"));
        assert_eq!(remote.url, "https://other.test");
        assert_eq!(default_profile.as_deref(), Some("dev"));
        assert_eq!(remote.provider.as_deref(), Some("company"));
        assert_eq!(state.input(Input::Enter), None);
    }

    #[test]
    fn removing_or_editing_connected_host_is_refused_until_switched_away() {
        let mut rows = roster();
        rows[0].connected = false;
        rows[1].connected = true;
        let mut state = Hosts::new(rows);
        assert_eq!(state.input(Input::Remove), None);
        assert!(state.view().notice.contains("Switch"));
        state.input(Input::Edit);
        state.input(Input::Char('x'));
        assert_eq!(state.input(Input::Enter), None);
        assert!(state.view().notice.contains("Switch"));
        state.input(Input::Backspace);
        state.input(Input::Tab);
        state.input(Input::ClearLine);
        assert!(matches!(
            state.input(Input::Enter),
            Some(Effect::Save {
                remote: Remote { provider: None, .. },
                ..
            })
        ));
        state.finish("");
        state.input(Input::Up);
        assert_eq!(
            state.input(Input::Connect),
            Some(Effect::Connect {
                name: None,
                folder: None
            })
        );
    }

    #[test]
    fn paste_callback_input_redacts_echo_and_cancels_cleanly_on_esc() {
        let mut state = at_remote();
        assert_eq!(state.input(Input::Login), Some(Effect::Login("lab".into())));
        assert!(state.login_active());
        assert!(!state.text_focus());
        assert_eq!(state.input(Input::Char('a')), None);
        assert_eq!(state.input(Input::Back), Some(Effect::CancelLogin));
        assert!(!state.login_active());
        assert_eq!(state.input(Input::Back), Some(Effect::Close));
    }

    #[test]
    fn remote_folder_is_optional_absolute_and_never_resolved_here() {
        for folder in [None, Some("/srv/other folder")] {
            let mut state = at_remote();
            state.input(Input::Connect);
            state.input(Input::Paste("relative".into()));
            assert_eq!(state.input(Input::Enter), None);
            assert!(state.text_focus());
            state.input(Input::ClearLine);
            if let Some(path) = folder {
                state.input(Input::Paste(path.into()));
            }
            assert_eq!(
                state.input(Input::Enter),
                Some(Effect::Connect {
                    name: Some("lab".into()),
                    folder: folder.map(String::from)
                })
            );
        }
    }

    #[test]
    fn sign_out_and_removal_require_explicit_confirmation() {
        for (action, request) in [
            (Input::Logout, Effect::Logout("lab".into())),
            (Input::Remove, Effect::Remove("lab".into())),
        ] {
            let mut state = at_remote();
            assert_eq!(state.input(action.clone()), None);
            assert!(
                state
                    .view()
                    .notice
                    .ends_with("? This also closes its connection in other Talaria windows.")
            );
            assert_eq!(state.input(Input::Back), None);
            assert_eq!(state.input(Input::Enter), None);
            assert_eq!(state.input(action), None);
            assert_eq!(state.input(Input::Enter), Some(request));
        }
    }

    #[test]
    fn signing_out_of_the_connected_host_says_that_this_window_loses_it_too() {
        let mut rows = roster();
        rows[0].connected = false;
        rows[1].connected = true;
        let mut state = Hosts::new(rows);
        state.input(Input::Logout);
        assert_eq!(
            state.view().notice,
            "Sign out of lab? This closes its connection here and in other Talaria windows."
        );
        assert_eq!(
            state.input(Input::Enter),
            Some(Effect::Logout("lab".into()))
        );
    }

    #[test]
    fn remote_default_pins_and_local_or_a_second_press_clear_it() {
        let mut state = at_remote();
        assert_eq!(
            state.input(Input::SetDefault),
            Some(Effect::SetDefault(None))
        );
        let mut rows = roster();
        rows[1].startup_default = false;
        state.replace(rows);
        state.finish("saved");
        assert_eq!(
            state.input(Input::SetDefault),
            Some(Effect::SetDefault(Some("lab".into())))
        );
        state.finish("");
        state.input(Input::Up);
        assert_eq!(
            state.input(Input::SetDefault),
            Some(Effect::SetDefault(None))
        );
    }

    #[test]
    fn new_remote_validates_the_optional_profile_before_saving() {
        let mut state = Hosts::new(roster());
        state.input(Input::New);
        for text in ["other", "https://other.test", ""] {
            state.input(Input::Paste(text.into()));
            state.input(Input::Tab);
        }
        state.input(Input::Paste("../bad".into()));
        assert_eq!(state.input(Input::Enter), None);
        state.input(Input::ClearLine);
        state.input(Input::Paste("default".into()));
        assert_eq!(
            state.input(Input::Enter),
            Some(Effect::Save {
                remote: Remote {
                    name: "other".into(),
                    url: "https://other.test".into(),
                    provider: None
                },
                default_profile: Some("default".into()),
                previous_url: None,
            })
        );
    }
}
