use super::*;
/// There is a second tab: Hermes listed something for it, or it was asked for by name.
pub(super) fn has_catalogue(state: &McpState) -> bool {
    !state.catalogue.is_empty() || state.tab == McpTab::Catalogue
}
pub fn view(state: &McpState, now: Instant) -> McpView {
    let mut view = match &state.page {
        Some(page) => page.view(state, now),
        None => list_view(state, now),
    };
    if let Some(card) = &state.card {
        view.card = Some(card_view(state, card, now));
    }
    view.secret_focus = view
        .card
        .as_ref()
        .and_then(|c| c.fields.iter().find(|f| f.focused).and_then(|f| f.secret));
    view.banner = (!state.connected)
        .then(|| "Not connected to Hermes. Changes are off until Talaria reconnects.".into());
    // Next to a newer save that is still open, the line of an earlier one reads as if both went well.
    let open = state.page.as_ref().is_some_and(|page| page.is_open());
    view.pending_line = (state.pending && !open).then(|| {
        let apply = state.keys.apply.as_deref().unwrap_or("/mcp apply");
        format!("Saved for new sessions. This one uses it after {apply}.")
    });
    view.notice = state.notice.clone();
    view
}
fn list_view(state: &McpState, now: Instant) -> McpView {
    let k = &state.keys;
    let again = keys::with(&k.reload, " ", " tries again.");
    let (rows, placeholder, status_line) = match state.tab {
        McpTab::Servers => {
            let rows: Vec<_> = servers::visible_servers(state)
                .into_iter()
                .map(|r| RowView {
                    name: short(&r.summary.name),
                    kind: servers::kind(&r.summary).into(),
                    label: servers::label(state, r, now),
                })
                .collect();
            let placeholder = if !state.list_loaded {
                Some("Loading…".into())
            } else if let Some(e) = &state.list_error {
                Some(format!("Could not load MCP servers: {e}.{again}"))
            } else if rows.is_empty() && !state.filter.is_empty() {
                Some(format!("No server matches \"{}\".", short(&state.filter)))
            } else if rows.is_empty() {
                let mut ways = vec![keys::with(&k.add, "", " adds one")];
                if has_catalogue(state) {
                    ways.push(keys::with(&k.next_tab, "", " opens Hermes's catalogue"));
                }
                ways.retain(|way| !way.is_empty());
                let mut text = format!("No MCP servers in profile {} yet.", short(&state.profile));
                if !ways.is_empty() {
                    text.push_str(&format!(" {}.", ways.join("; ")));
                }
                Some(text)
            } else {
                None
            };
            (rows, placeholder, state.status_line.clone())
        }
        McpTab::Catalogue => {
            let rows: Vec<_> = servers::visible_catalogue(state)
                .into_iter()
                .map(|r| {
                    let mut label = if r.installed {
                        format!("installed · {}   ", if r.enabled { "on" } else { "off" })
                    } else {
                        String::new()
                    };
                    label.push_str(&short(&r.description));
                    if r.connector_slug.is_some() {
                        label.push_str(" · also a connector");
                    }
                    RowView {
                        name: short(&r.name),
                        kind: kind_text(transport_kind(&r.transport)).into(),
                        label,
                    }
                })
                .collect();
            let placeholder = if !state.catalog_loaded {
                Some("Loading…".into())
            } else if let Some(e) = &state.catalog_error {
                Some(format!("Could not load catalogue: {e}.{again}"))
            } else if rows.is_empty() && !state.filter.is_empty() {
                Some(format!("No server matches \"{}\".", short(&state.filter)))
            } else {
                None
            };
            (
                rows,
                placeholder,
                Some(format!(
                    "{} servers in Hermes's catalogue",
                    state.catalogue.len()
                )),
            )
        }
    };
    let selected = (!rows.is_empty()).then_some(state.selected.min(rows.len().saturating_sub(1)));
    McpView {
        title: format!("MCP servers · profile {}", short(&state.profile)),
        tab: state.tab,
        catalogue: has_catalogue(state),
        filter: state.filter.clone(),
        placeholder,
        rows,
        selected,
        status_line,
        footer: match state.tab {
            McpTab::Servers => keys::hints(&[
                (Some("Enter"), "tools"),
                (k.test.as_deref(), "test"),
                // On a remote the server's switch is out of reach.
                (
                    k.toggle.as_deref().filter(|_| state.remote.is_none()),
                    "on/off",
                ),
                (k.set_key.as_deref(), "key"),
                (k.sign_in.as_deref(), "sign in"),
                (k.remove.as_deref(), "remove"),
                (k.add.as_deref(), "add"),
                (k.apply.as_deref(), "apply"),
                (Some("Esc"), "close"),
            ]),
            McpTab::Catalogue => keys::hints(&[
                (Some("Enter"), "install"),
                (k.next_tab.as_deref(), "servers"),
                (k.reload.as_deref(), "reload"),
                (Some("Esc"), "close"),
            ]),
        },
        ..McpView::default()
    }
}
fn kind_text(kind: TransportKind) -> &'static str {
    match kind {
        TransportKind::Remote => "remote",
        TransportKind::Local => "local",
        TransportKind::Unknown => "",
    }
}
fn card(title: String, lines: Vec<String>, fields: Vec<FieldView>, footer: &str) -> CardView {
    CardView {
        title,
        lines,
        fields,
        footer: footer.into(),
    }
}
fn card_view(state: &McpState, c: &Card, now: Instant) -> CardView {
    let k = &state.keys;
    match c {
        Card::Form(form) => {
            let mut lines = vec![];
            if form.discard {
                lines.push("Discard this server? y · n".into());
            }
            if form.local && form.env.iter().all(|n| !n.trim().is_empty()) {
                let more = keys::with(&k.set_key, "; add more later with ", "");
                lines.push(format!("Up to 8 variables here{more}."));
            }
            card(
                "Add an MCP server".into(),
                lines,
                form.fields(state),
                &keys::hints(&[
                    (k.next_tab.as_deref(), "next field"),
                    (Some("←→"), "choose"),
                    (k.save.as_deref(), "save"),
                    (Some("Esc"), "discard"),
                ]),
            )
        }
        Card::Key {
            name,
            variable,
            focus,
            error,
        } => {
            let mut fields = vec![];
            if let Some(var) = variable {
                let mut field = form::field("Variable", var, None);
                field.focused = *focus == 0;
                if *focus == 0 {
                    field.error = error.clone();
                }
                fields.push(field);
            }
            let mut value = form::field("Value", "", Some(SecretSlot::KeyValue));
            value.focused = variable.is_none() || *focus == 1;
            if value.focused {
                value.error = error.clone();
            }
            fields.push(value);
            let mut lines = vec!["This replaces any value already saved under that name.".into()];
            if variable.is_none() {
                lines.insert(
                    0,
                    format!(
                        "Saved to profile {}'s key file; the server sends it as a Bearer token.",
                        short(&state.profile)
                    ),
                );
            }
            card(
                format!("API key for {}", short(name)),
                lines,
                fields,
                "Enter save · Esc cancel",
            )
        }
        Card::Remove(name) => card(
            "Remove server".into(),
            vec![format!(
                "Remove {} from profile {}? Its saved key and sign-in stay in the profile's files.",
                short(name),
                short(&state.profile)
            )],
            vec![],
            "y remove · n cancel",
        ),
        Card::Install(entry) => {
            let mut lines = vec![
                short(&entry.description),
                kind_text(transport_kind(&entry.transport)).into(),
            ];
            let footer = if entry.requires.is_empty() {
                lines.push(format!(
                    "After install it is on for new sessions of profile {}.",
                    short(&state.profile)
                ));
                "Enter install · Esc cancel".into()
            } else {
                lines.push(format!(
                    "{} needs values Hermes asks for at install: {}. Run {} in a terminal.",
                    short(&entry.name),
                    entry
                        .requires
                        .iter()
                        .map(|n| short(n))
                        .collect::<Vec<_>>()
                        .join(", "),
                    install_command(state, &entry.name)
                ));
                keys::hints(&[(k.copy.as_deref(), "copy command"), (Some("Esc"), "back")])
            };
            card(
                format!("Install {}?", short(&entry.name)),
                lines,
                vec![],
                &footer,
            )
        }
        Card::OfferSignIn(name) => card(
            "Sign in".into(),
            vec![format!(
                "{} needs you to sign in. Sign in now? y · n",
                short(name)
            )],
            vec![],
            "y sign in · n cancel",
        ),
        Card::SignIn(signin) => {
            let mut lines = if let Some(since) = signin.since {
                let left = 300u64.saturating_sub(now.saturating_duration_since(since).as_secs());
                vec![
                    "1. Open this link in a browser on this machine:".into(),
                    signin.url.clone(),
                    "2. Approve access. Hermes receives the answer itself.".into(),
                    if left == 0 {
                        "Waiting for Hermes to give up…".into()
                    } else {
                        let waits = signin.said.map_or_else(
                            || "Waiting for approval…".to_owned(),
                            |word| format!("Hermes says: {word} ·"),
                        );
                        format!("{waits} {}:{:02} left", left / 60, left % 60)
                    },
                ]
            } else {
                vec!["Starting sign-in…".into()]
            };
            if state.ssh && signin.since.is_some() {
                lines.push(format!("You are connected over SSH. If your browser is on another computer, the redirect to {} cannot reach this machine. After approving, copy the address your browser shows (even if the page fails){}.",signin::redirect_hint(&signin.url), keys::with(&k.paste_redirect, " and press ", "")));
            }
            let fields = if signin.paste {
                let mut field = form::field("Paste", "", Some(SecretSlot::Paste));
                field.focused = true;
                vec![field]
            } else {
                vec![]
            };
            card(
                format!("Sign in to {}", short(&signin.name)),
                lines,
                fields,
                &if signin.paste {
                    "Enter send · Esc back".into()
                } else {
                    keys::hints(&[
                        (k.open_link.as_deref(), "open link"),
                        (k.copy.as_deref(), "copy link"),
                        (k.paste_redirect.as_deref(), "paste the browser's address"),
                        (Some("Esc"), "cancel"),
                    ])
                },
            )
        }
        Card::Done { title, message } => {
            card(title.clone(), vec![message.clone()], vec![], "Esc back")
        }
        Card::Apply { stage, .. } => card(
            "Apply MCP servers".into(),
            vec![match stage {
                ApplyStage::Asking => "Asking Hermes…".into(),
                ApplyStage::Applying => "Reloading MCP servers… (up to 2 minutes)".into(),
                // The reply's own text tells the reader to type a Hermes command, which this card
                // does not take.
                ApplyStage::Confirm => "Reloading MCP refreshes every chat of this profile.".into(),
            }],
            vec![],
            match stage {
                ApplyStage::Confirm => "y apply · n cancel",
                _ => "",
            },
        ),
    }
}
pub(super) fn install_command(state: &McpState, name: &str) -> String {
    format!("hermes -p {} mcp install {name}", state.profile)
}
pub(super) fn login_command(state: &McpState, name: &str) -> String {
    format!("hermes -p {} mcp login {name} --flow device", state.profile)
}
/// What a server is, apart from its tools.
pub(super) fn server_facts(state: &McpState, row: &ServerRow, now: Instant) -> Vec<String> {
    let s = &row.summary;
    let listed = |values: &[String], between: &str| {
        let values: Vec<_> = values.iter().map(|value| short(value)).collect();
        values.join(between)
    };
    let mut lines = vec![format!(
        "{} · {}",
        servers::kind(s),
        match s.source {
            hermes_contract::schemas::McpServerSource::Plugin => format!(
                "from plugin {}",
                short(s.plugin.as_deref().unwrap_or("unknown"))
            ),
            hermes_contract::schemas::McpServerSource::Config => "from config".into(),
            hermes_contract::schemas::McpServerSource::NotInContract(word) => {
                format!("from {word}")
            }
        }
    )];
    if let Some(url) = &s.url {
        lines.push(format!("URL: {}", short(url)));
    } else if let Some(command) = &s.command {
        lines.push(format!(
            "Command: {} {}",
            short(command),
            listed(&s.args, " ")
        ));
    }
    lines.push(if s.env.is_empty() {
        "Environment variables: none".into()
    } else {
        format!(
            "Environment variables: {} (values hidden)",
            listed(&s.env, ", ")
        )
    });
    lines.push(format!(
        "Authentication: {}",
        match s.auth.as_deref() {
            Some("oauth") if s.oauth_tokens_present == Some(true) => "OAuth, signed in",
            Some("oauth") => "OAuth, not signed in",
            Some("header") => "API key header",
            _ => "none",
        }
    ));
    lines.push(servers::label(state, row, now));
    lines
}
