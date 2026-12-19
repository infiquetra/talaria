//! The host selector, its forms and the browser sign-in prompt.

use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, Paragraph, Widget, Wrap},
};
use talaria_core::hosts::{Effect, Host, Input, Mode, View};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::{
    history::{sanitize, wrap_lines},
    keys::{Action, Key, KeyCode, KeyContext, KeyKind, KeyMap},
    theme::surfaces::{ViewStyles, tokens as t},
};

/// Printable characters belong to the form while it has focus.
pub fn key_action(map: &KeyMap, key: &Key, text_focus: bool) -> Option<Input> {
    if key.kind == KeyKind::Release {
        return None;
    }
    let plain = !key.mods.alt && !key.mods.super_key && !key.mods.other && !key.mods.ctrl;
    if plain && key.code == KeyCode::Esc {
        return (key.kind == KeyKind::Press).then_some(Input::Back);
    }
    if plain && key.code == KeyCode::Enter {
        return (key.kind == KeyKind::Press).then_some(Input::Enter);
    }
    if text_focus && plain {
        return match key.code {
            KeyCode::Char(c) if !c.is_control() => Some(Input::Char(c)),
            KeyCode::Backspace => Some(Input::Backspace),
            KeyCode::Tab if key.mods.shift => Some(Input::BackTab),
            KeyCode::Tab => Some(Input::Tab),
            _ => None,
        };
    }
    if text_focus
        && key.mods.ctrl
        && !key.mods.alt
        && !key.mods.super_key
        && !key.mods.other
        && matches!(key.code, KeyCode::Char('u' | 'U'))
    {
        return Some(Input::ClearLine);
    }
    match map.resolve(key, KeyContext::Hosts)? {
        Action::HostsBack => (key.kind == KeyKind::Press).then_some(Input::Back),
        _ if text_focus => None,
        Action::HostsUp => Some(Input::Up),
        Action::HostsDown => Some(Input::Down),
        _ if key.kind == KeyKind::Repeat => None,
        Action::HostsFilter => Some(Input::Filter),
        Action::HostsRefresh => Some(Input::Refresh),
        Action::HostsConnect => Some(Input::Connect),
        Action::HostsNew => Some(Input::New),
        Action::HostsEdit => Some(Input::Edit),
        Action::HostsLogin => Some(Input::Login),
        Action::HostsLogout => Some(Input::Logout),
        Action::HostsSetDefault => Some(Input::SetDefault),
        Action::HostsRemove => Some(Input::Remove),
        _ => None,
    }
}

fn hints(mode: &Mode, map: &KeyMap, width: u16) -> Vec<String> {
    let help = match mode {
        Mode::Filter => "Enter apply · Ctrl+U clear · Esc cancel",
        Mode::Folder(_) => "Enter connect · Ctrl+U clear · Esc cancel",
        Mode::Form { .. } => {
            "Tab next · Shift+Tab previous · Ctrl+U clear · Enter save · Esc cancel"
        }
        Mode::Confirm(_) => "Enter confirm · Esc cancel",
        Mode::Login => "Paste redirect URL · Esc cancel",
        Mode::Busy => "Esc cancel",
        Mode::List => "",
    };
    let mut hints = Vec::new();
    if help.is_empty() {
        for (action, hint) in [
            (Action::HostsConnect, "connect"),
            (Action::HostsFilter, "filter"),
            (Action::HostsRefresh, "refresh"),
            (Action::HostsNew, "new"),
            (Action::HostsEdit, "edit"),
            (Action::HostsLogin, "login"),
            (Action::HostsLogout, "logout"),
            (Action::HostsSetDefault, "set default"),
            (Action::HostsRemove, "remove"),
            (Action::HostsBack, "back"),
        ] {
            if let Some(label) = map.label(action) {
                let key = match label.strip_prefix("Shift+") {
                    Some(c) if c.len() == 1 => c.to_owned(),
                    _ if label.len() == 1 => label.to_ascii_lowercase(),
                    _ => label,
                };
                hints.push(format!("{key} {hint}"));
            }
        }
    } else {
        hints.extend(help.split(" · ").map(str::to_owned));
    }
    let mut lines = Vec::new();
    let mut line = String::new();
    for hint in hints {
        if !line.is_empty() && line.width() + 3 + hint.width() > usize::from(width) {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push_str(" · ");
        }
        line.push_str(&hint);
    }
    lines.push(line);
    lines
}

/// The browser URL is borrowed for this frame only. No callback text enters the renderer.
pub fn draw_with_theme(
    view: &View<'_>,
    area: Rect,
    buffer: &mut Buffer,
    views: &ViewStyles,
    authorize_url: Option<&str>,
    map: &KeyMap,
) -> Option<(u16, u16)> {
    let area = area.intersection(buffer.area);
    if area.is_empty() {
        return None;
    }
    Clear.render(area, buffer);
    let title = views.style(t::PICKER_TITLE, Style::new().add_modifier(Modifier::BOLD));
    if area.width < 36 || area.height < 10 {
        Paragraph::new("Hosts needs 36×10 · Esc back")
            .style(title)
            .render(area, buffer);
        views.finish(area, buffer, t::PICKER_BACKGROUND, true);
        return None;
    }
    let hints = hints(view.mode, map, area.width);
    let notices = if view.notice.is_empty() {
        Vec::new()
    } else {
        wrap_lines(
            vec![Line::from(sanitize(view.notice).into_owned())],
            area.width,
        )
    };
    let [header, body, notice, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(4),
        Constraint::Length(notices.len().min(3) as u16),
        Constraint::Length(hints.len() as u16),
    ])
    .areas(area);
    Paragraph::new(notices)
        .style(views.style(t::PICKER_DETAIL_WARNING, title))
        .render(notice, buffer);
    let footer_lines: Vec<_> = hints
        .iter()
        .map(|line| crate::chrome::hints(views, line, t::PICKER_FOOTER, Style::new()))
        .collect();
    Paragraph::new(footer_lines).render(footer, buffer);
    let mut cursor = None;
    if view.mode == &Mode::Filter || !view.filter.is_empty() {
        cursor = field(
            header,
            "Hosts /",
            view.filter,
            view.mode == &Mode::Filter,
            buffer,
            views,
        );
    } else {
        Paragraph::new(format!("Hosts · {}", view.rows.len()))
            .style(title)
            .render(header, buffer);
    }
    let selected = view.rows.get(view.selected).copied();
    match view.mode {
        Mode::Login => {
            let name = selected.map_or("", Host::name);
            let lines = vec![
                Line::styled(format!("Sign in to {}", sanitize(name)), title),
                Line::from("Complete sign-in in your browser or open this URL."),
                Line::from(sanitize(authorize_url.unwrap_or("Waiting for browser…")).into_owned()),
                Line::from(""),
                Line::styled(
                    "Redirect URL  [hidden]",
                    views.style(t::DIALOG_SECRET_MASK, title),
                ),
            ];
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .render(body, buffer);
        }
        Mode::Form {
            fields,
            focused,
            editing,
        } => {
            let heading = if *editing {
                "Edit gateway"
            } else {
                "New gateway"
            };
            let first = usize::from(body.height < 5);
            if first == 0 {
                buffer.set_stringn(body.x, body.y, heading, body.width.into(), title);
            }
            for (index, label) in ["Name", "URL", "Provider", "Profile"].iter().enumerate() {
                let row = Rect::new(body.x, body.y + (index + 1 - first) as u16, body.width, 1);
                let position = field(row, label, &fields[index], index == *focused, buffer, views);
                cursor = position.or(cursor);
            }
        }
        Mode::Folder(folder) => {
            let name = selected.map_or("", Host::name);
            Paragraph::new(format!(
                "Connect to {}\nOptional absolute folder on the gateway",
                sanitize(name)
            ))
            .style(title)
            .render(body, buffer);
            cursor = field(
                Rect::new(body.x, body.y + 2, body.width, 1),
                "Folder",
                folder,
                true,
                buffer,
                views,
            );
        }
        Mode::Confirm(Effect::Save {
            remote,
            previous_url,
            ..
        }) => {
            let from = sanitize(previous_url.as_deref().unwrap_or_default());
            let to = sanitize(&remote.url);
            Paragraph::new(format!("Previous URL  {from}\nNew URL       {to}"))
                .style(views.style(t::PICKER_DETAIL_VALUE, Style::new()))
                .wrap(Wrap { trim: false })
                .render(body, buffer);
        }
        _ => roster_and_details(view, body, buffer, views),
    }
    views.finish(area, buffer, t::PICKER_BACKGROUND, true);
    cursor
}

fn field(
    area: Rect,
    label: &str,
    value: &str,
    active: bool,
    buffer: &mut Buffer,
    views: &ViewStyles,
) -> Option<(u16, u16)> {
    let label = format!("{} {label:<9}", if active { ">" } else { " " });
    let style = views.style(t::PICKER_DETAIL_LABEL, Style::new());
    let (x, y) = buffer.set_stringn(area.x, area.y, label, usize::from(area.width), style);
    let value = sanitize(value);
    let mut visible = value.as_ref();
    let width = usize::from(area.right().saturating_sub(x));
    if active {
        let mut left = width.saturating_sub(1);
        for (index, grapheme) in value.grapheme_indices(true).rev() {
            if grapheme.width() > left {
                visible = &value[index + grapheme.len()..];
                break;
            }
            left -= grapheme.width();
        }
    }
    let style = views.style(
        if active {
            t::DIALOG_INPUT
        } else {
            t::PICKER_DETAIL_VALUE
        },
        Style::new(),
    );
    let pos = buffer.set_stringn(x, y, visible, width, style);
    active.then_some(pos)
}

fn roster_and_details(view: &View<'_>, area: Rect, buffer: &mut Buffer, views: &ViewStyles) {
    let Some(host) = view.rows.get(view.selected) else {
        Paragraph::new("No matching hosts.")
            .style(views.style(t::PICKER_EMPTY, Style::new()))
            .render(area, buffer);
        return;
    };
    let wide = area.width >= 90;
    let [list, divider, detail] = if wide {
        Layout::horizontal([
            Constraint::Percentage(44),
            Constraint::Length(2),
            Constraint::Min(1),
        ])
        .areas(area)
    } else {
        let rows = view.rows.len().min(usize::from(area.height / 3)).max(1);
        Layout::vertical([
            Constraint::Length(rows as u16),
            Constraint::Length(1),
            Constraint::Min(1),
        ])
        .areas(area)
    };
    let rule = if wide {
        vec![views.divider_symbol("│"); usize::from(divider.height)].join("\n")
    } else {
        views.divider_symbol("─").repeat(usize::from(divider.width))
    };
    Paragraph::new(rule)
        .style(views.style(t::PICKER_DETAIL_DIVIDER, Style::new()))
        .render(divider, buffer);
    let top = (view.selected + 1).saturating_sub(list.height.into());
    for (i, row) in view
        .rows
        .iter()
        .enumerate()
        .skip(top)
        .take(list.height.into())
    {
        let selected = i == view.selected;
        let style = if selected {
            views.style(
                t::PICKER_ROW_SELECTED,
                Style::new().add_modifier(Modifier::REVERSED),
            )
        } else {
            views.style(t::PICKER_ROW_TEXT, Style::new())
        };
        let mut text = format!(
            "{} {}",
            if selected { ">" } else { " " },
            sanitize(row.name())
        );
        if row.connected {
            text.push_str(" (connected)");
        }
        if row.startup_default {
            text.push_str(" (startup default)");
        }
        let line = Rect::new(list.x, list.y + (i - top) as u16, list.width, 1);
        buffer.set_style(line, style);
        buffer.set_stringn(line.x, line.y, text, line.width.into(), style);
    }
    let mut lines = Vec::new();
    let mut push = |label: &str, value: &str| {
        lines.push(Line::from(vec![
            Span::styled(
                format!("{label:<10}"),
                views.style(
                    t::PICKER_DETAIL_LABEL,
                    Style::new().add_modifier(Modifier::BOLD),
                ),
            ),
            Span::styled(
                sanitize(value).into_owned(),
                views.style(t::PICKER_DETAIL_VALUE, Style::new()),
            ),
        ]))
    };
    push("Gateway", host.name());
    if let Some(remote) = &host.remote {
        push("URL", &remote.url);
        push(
            "Provider",
            remote.provider.as_deref().unwrap_or("automatic"),
        );
        push("Sign-in", &host.status);
        push("Live", host.live.as_deref().unwrap_or("Unchecked"));
    } else if !host.status.is_empty() {
        push("Status", &host.status);
    }
    push(
        "Profile",
        host.default_profile
            .as_deref()
            .or(host.inherited_profile.as_deref())
            .unwrap_or("default"),
    );
    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .render(detail, buffer);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::Mods;
    use talaria_core::hosts::{Host, Hosts, Remote};

    fn key(c: char) -> Key {
        Key {
            code: KeyCode::Char(c),
            kind: KeyKind::Press,
            mods: Mods {
                shift: c.is_uppercase(),
                ..Mods::default()
            },
        }
    }

    #[test]
    fn hosts_keys_distinguish_case_and_leave_form_text_alone() {
        let map = KeyMap::defaults();
        for (c, expected) in [
            ('/', Input::Filter),
            ('l', Input::Login),
            ('L', Input::Logout),
            ('D', Input::SetDefault),
            ('d', Input::Remove),
            ('c', Input::Connect),
            ('r', Input::Refresh),
            ('e', Input::Edit),
            ('n', Input::New),
        ] {
            assert_eq!(key_action(&map, &key(c), false), Some(expected));
            assert_eq!(key_action(&map, &key(c), true), Some(Input::Char(c)));
            assert_eq!(
                key_action(
                    &map,
                    &Key {
                        kind: KeyKind::Release,
                        ..key(c)
                    },
                    false
                ),
                None
            );
        }
        let (map, notices) =
            KeyMap::from_entries(&[("hosts_connect".into(), vec!["z".into()])].into());
        assert!(notices.is_empty());
        assert_eq!(key_action(&map, &key('z'), false), Some(Input::Connect));
        assert_eq!(key_action(&map, &key('c'), false), None);
        assert!(frame(&roster(), 80, 24, &map).contains("z connect"));
    }

    fn roster() -> Hosts {
        Hosts::new(vec![
            Host {
                connected: true,
                ..Host::default()
            },
            Host {
                remote: Some(Remote {
                    name: "lab".into(),
                    url: "https://lab.test".into(),
                    provider: Some("team\u{202e}".into()),
                }),
                startup_default: true,
                default_profile: Some("research".into()),
                inherited_profile: None,
                status: "expires tomorrow".into(),
                live: Some("user\u{7}name".into()),
                connected: false,
            },
        ])
    }

    fn frame(hosts: &Hosts, width: u16, height: u16, map: &KeyMap) -> String {
        let area = Rect::new(2, 1, width, height);
        let mut buf = Buffer::empty(area);
        let cursor = draw_with_theme(
            &hosts.view(),
            area,
            &mut buf,
            &ViewStyles::default(),
            Some("https://auth.test/start"),
            map,
        );
        if let Some((x, y)) = cursor {
            assert!(area.contains((x, y).into()));
        }
        (area.y..area.bottom())
            .map(|y| {
                (area.x..area.right())
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn hosts_busy_shows_themed_escape_hint_and_only_backs_out_on_press() {
        use crate::theme::*;
        let map = KeyMap::defaults();
        let mut hosts = Hosts::new(vec![Host::default()]);
        hosts.input(Input::Connect);
        assert_eq!(hosts.view().mode, &Mode::Busy);
        assert!(frame(&hosts, 36, 10, &map).contains("Esc cancel"));
        for depth in [ColorDepth::TrueColor, ColorDepth::None] {
            let inputs = ThemeInputs {
                skin: None,
                skipped: &[],
                follow_hermes_skin: true,
                polarity: (Polarity::Dark, PolaritySource::Config),
                depth: (depth, DepthSource::Config),
                motion: (Motion::Reduced, MotionSource::Config),
                terminal: TerminalColors::default(),
            };
            let file = talaria_app::theme_file::builtin("dracula").unwrap();
            let resolved = resolve_with_theme_file(&inputs, Some(&file));
            let views = &resolved.theme.views;
            let area = Rect::new(2, 1, 60, 24);
            let mut buf = Buffer::empty(area);
            draw_with_theme(&hosts.view(), area, &mut buf, views, None, &map);
            let y = area.bottom() - 1;
            let text: String = (area.x..area.right())
                .map(|x| buf[(x, y)].symbol())
                .collect();
            assert_eq!(text.trim(), "Esc cancel");
            if depth == ColorDepth::TrueColor {
                for (offset, token) in [(0, t::DIALOG_KEY), (4, t::PICKER_FOOTER)] {
                    assert_eq!(
                        Some(buf[(area.x + offset, y)].fg),
                        views.style(token, Style::new()).fg
                    );
                }
            }
        }
        for kind in [KeyKind::Press, KeyKind::Repeat, KeyKind::Release] {
            let esc = Key {
                code: KeyCode::Esc,
                kind,
                ..key('x')
            };
            assert_eq!(
                key_action(&map, &esc, false),
                (kind == KeyKind::Press).then_some(Input::Back)
            );
        }
    }

    #[test]
    fn hosts_roster_shows_badges_details_and_safe_hints_at_common_widths() {
        let map = KeyMap::defaults();
        let mut hosts = roster();
        hosts.input(Input::Down);
        for width in [60, 80, 120] {
            let text = frame(&hosts, width, 24, &map);
            for word in [
                "local",
                "(connected)",
                "lab",
                "(startup default)",
                "https://lab.test",
                "research",
                "expires tomorrow",
                "user",
                "c connect",
                "n new",
                "e edit",
                "l login",
                "L logout",
                "D set default",
                "d remove",
                "r refresh",
            ] {
                assert!(text.contains(word), "{word}\n{text}");
            }
            assert!(!text.contains(['\u{7}', '\u{202e}']));
            assert!(!text.contains("auth.test"));
        }
        hosts.input(Input::Login);
        let text = frame(&hosts, 60, 24, &map);
        assert!(text.contains("Paste redirect URL"));
        assert!(text.contains("https://auth.test/start"));
        assert!(text.contains("Esc cancel"));
        hosts.input(Input::Back);
        hosts.input(Input::Edit);
        for width in [0, 1, 20, 60] {
            for height in [0, 1, 4, 24] {
                frame(&hosts, width, height, &map);
            }
        }
    }
}
