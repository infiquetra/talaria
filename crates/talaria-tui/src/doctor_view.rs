//! The doctor report and restart confirmation overlay.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget, Wrap},
};
pub use talaria_core::doctor::DoctorKey;
use talaria_core::doctor::{
    DoctorView, RestartOutcome, RestartState, Severity, check_name, confirmation_lines, name_cell,
    outcome_fix, outcome_text, severity_text,
};

use crate::chrome;
use crate::theme::surfaces::{ViewStyles, tokens as t};

const FOOTER: &str = "For provider keys, tools and dependencies, run hermes doctor.";
const HINT: &str =
    "Keyboard only · ↑↓ select · Enter details · r check again · R restart gateway · Esc close";

/// Draw a doctor report and its current restart state.
pub fn draw_doctor(view: &DoctorView, restart: &RestartState, area: Rect, buf: &mut Buffer) {
    draw_doctor_with_theme(view, restart, area, buf, &ViewStyles::default());
}

/// Draw the diagnostics with the active list and dialog styles.
pub fn draw_doctor_with_theme(
    view: &DoctorView,
    restart: &RestartState,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let muted = views.style(t::LIST_MUTED, Style::default());
    let mut lines: Vec<Line<'static>> = Vec::new();
    if let Some(report) = &view.report {
        let (ok, warnings, failures) = report.counts();
        lines.push(chrome::header(
            views,
            &format!(
                "Doctor: {ok} ok, {warnings} {}, {failures} {}",
                plural(warnings, "warning"),
                plural(failures, "failure")
            ),
            t::LIST_HEADER,
            Style::default(),
        ));
        for (index, check) in report.checks.iter().enumerate() {
            let prefix = if area.width < 40 {
                format!("{:<6}", severity_text(check.severity))
            } else {
                format!(
                    "{:<6}{}",
                    severity_text(check.severity),
                    name_cell(check_name(check.id))
                )
            };
            let style = if index == view.selected {
                views.style(
                    t::LIST_SELECTED,
                    Style::default().add_modifier(Modifier::REVERSED),
                )
            } else {
                let token = match check.severity {
                    Severity::Skip => t::LIST_DISABLED,
                    Severity::Info => t::LIST_ROW,
                    Severity::Ok => t::LIST_SUCCESS,
                    Severity::Warn => t::LIST_WARNING,
                    Severity::Fail => t::LIST_ERROR,
                };
                views.style(token, Style::default())
            };
            let start = lines.len();
            push_wrapped(&mut lines, &prefix, &check.summary, area.width, style);
            if index == view.selected && views.active() {
                // Keep the selection fill across each wrapped summary row.
                for line in &mut lines[start..] {
                    let padding = usize::from(area.width).saturating_sub(line.width());
                    line.push_span(Span::raw(" ".repeat(padding)));
                }
            }
            if let Some(fix) = &check.fix {
                push_wrapped_with_indent(
                    &mut lines,
                    "      ",
                    &format!("Fix: {fix}"),
                    area.width,
                    muted,
                    unicode_width::UnicodeWidthStr::width(prefix.as_str()),
                );
            }
            if view.expanded.contains(&check.id) {
                for detail in &check.details {
                    push_wrapped(&mut lines, "        ", detail, area.width, muted);
                }
            }
        }
    } else {
        lines.push(Line::styled(
            "Checking the gateway…",
            views.style(t::LIST_EMPTY, Style::default()),
        ));
    }
    let mut status = Vec::new();
    match restart {
        RestartState::Idle => {}
        RestartState::Asking { .. } => {
            status.push(Line::styled("Asking the gateway what is running…", muted));
        }
        RestartState::Confirming {
            profiles,
            work,
            restart_selected,
            ..
        } => {
            let warning = views.style(t::DIALOG_WARNING, Style::default());
            for line in confirmation_lines(profiles, work.as_ref()) {
                if usize::from(area.width) < line.len()
                    && line.contains("will be interrupted:")
                    && let Some((intro, counts)) = line.split_once(": ")
                {
                    push_wrapped(&mut status, "", &format!("{intro}:"), area.width, warning);
                    push_wrapped(&mut status, "", counts, area.width, warning);
                } else {
                    push_wrapped(&mut status, "", &line, area.width, warning);
                }
            }
            let selected = views.style(
                t::DIALOG_BUTTON_FOCUSED,
                Style::default().add_modifier(Modifier::REVERSED),
            );
            let button = views.style(t::DIALOG_BUTTON, Style::default());
            status.push(Line::from(vec![
                Span::styled(
                    "[ Cancel ]",
                    if *restart_selected { button } else { selected },
                ),
                Span::raw("  "),
                Span::styled(
                    "[ Restart ]",
                    if *restart_selected { selected } else { button },
                ),
            ]));
        }
        RestartState::Requesting { .. } => push_progress(&mut status, 0, area.width, muted),
        RestartState::Waiting { elapsed, .. } => {
            push_progress(&mut status, elapsed.as_secs(), area.width, muted);
        }
        RestartState::Done(outcome) => {
            let token = match outcome {
                RestartOutcome::Restarted { .. } => t::LIST_SUCCESS,
                RestartOutcome::Declined => t::LIST_MUTED,
                _ => t::LIST_WARNING,
            };
            push_wrapped(
                &mut status,
                "",
                &outcome_text(outcome),
                area.width,
                views.style(token, Style::default()),
            );
            if let Some(fix) = outcome_fix(outcome) {
                push_wrapped(&mut status, "", &format!("Fix: {fix}"), area.width, muted);
            }
        }
    }
    let mut footer = Vec::new();
    if usize::from(area.width) < FOOTER.len() {
        let intro = FOOTER
            .strip_suffix("hermes doctor.")
            .unwrap_or(FOOTER)
            .trim_end();
        push_wrapped(&mut footer, "", intro, area.width, muted);
        push_wrapped(&mut footer, "", "hermes doctor.", area.width, muted);
    } else {
        push_wrapped(&mut footer, "", FOOTER, area.width, muted);
    }
    let hint_start = footer.len();
    push_wrapped(&mut footer, "", HINT, area.width, Style::default());
    for line in &mut footer[hint_start..] {
        *line = chrome::hints(views, &line.to_string(), t::LIST_MUTED, muted);
    }
    let footer_height = area
        .height
        .min(u16::try_from(footer.len()).unwrap_or(u16::MAX));
    let available = usize::from(area.height - footer_height);
    let report_height = available.saturating_sub(status.len());
    lines.truncate(report_height);
    lines.extend(status.into_iter().take(available));
    Paragraph::new(lines).wrap(Wrap { trim: false }).render(
        Rect {
            height: area.height - footer_height,
            ..area
        },
        buf,
    );
    let skip = footer.len().saturating_sub(usize::from(footer_height));
    Paragraph::new(footer.into_iter().skip(skip).collect::<Vec<_>>())
        .style(muted)
        .render(
            Rect::new(
                area.x,
                area.bottom() - footer_height,
                area.width,
                footer_height,
            ),
            buf,
        );
    views.finish(area, buf, t::LIST_BACKGROUND, true);
}

fn plural(count: usize, word: &'static str) -> String {
    if count == 1 {
        word.to_string()
    } else {
        format!("{word}s")
    }
}

fn push_progress(lines: &mut Vec<Line<'static>>, seconds: u64, width: u16, style: Style) {
    let prefix = "Restart requested. Waiting for the gateway to come back";
    let elapsed = format!("({seconds} s)");
    let text = format!("{prefix} {elapsed}");
    if usize::from(width) < text.len() {
        push_wrapped(lines, "", prefix, width, style);
        push_wrapped(lines, "", &elapsed, width, style);
    } else {
        push_wrapped(lines, "", &text, width, style);
    }
}

fn push_wrapped(
    lines: &mut Vec<Line<'static>>,
    prefix: &str,
    text: &str,
    width: u16,
    style: Style,
) {
    use unicode_width::UnicodeWidthStr;
    push_wrapped_with_indent(
        lines,
        prefix,
        text,
        width,
        style,
        UnicodeWidthStr::width(prefix),
    );
}

fn push_wrapped_with_indent(
    lines: &mut Vec<Line<'static>>,
    prefix: &str,
    text: &str,
    width: u16,
    style: Style,
    continuation: usize,
) {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;
    let width = usize::from(width);
    let indent = " ".repeat(continuation.min(width.saturating_sub(1)));
    let mut current = prefix.to_owned();
    let mut has_text = false;
    for word in text.split_whitespace() {
        let current_width = UnicodeWidthStr::width(current.as_str());
        if has_text && current_width + 1 + UnicodeWidthStr::width(word) > width {
            lines.push(Line::styled(current, style));
            current = indent.clone();
            has_text = false;
        }
        if has_text {
            current.push(' ');
        }
        for grapheme in word.graphemes(true) {
            if has_text
                && UnicodeWidthStr::width(current.as_str()) + UnicodeWidthStr::width(grapheme)
                    > width
            {
                lines.push(Line::styled(current, style));
                current = indent.clone();
            }
            current.push_str(grapheme);
            has_text = true;
        }
    }
    lines.push(Line::styled(current, style));
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn long_words_wrap_at_display_width_with_continuation_indent() {
        for (width, prefix, continuation) in [(60, "warn  Runtime health  ", 22), (39, "warn  ", 6)]
        {
            let mut lines = Vec::new();
            let word = "界".repeat(50);
            push_wrapped_with_indent(
                &mut lines,
                prefix,
                &word,
                width,
                Style::default(),
                continuation,
            );
            assert!(lines.len() > 1);
            let text: Vec<_> = lines
                .iter()
                .map(|line| {
                    line.spans
                        .iter()
                        .map(|span| span.content.as_ref())
                        .collect::<String>()
                })
                .collect();
            assert!(
                text.iter()
                    .all(|line| UnicodeWidthStr::width(line.as_str()) <= usize::from(width))
            );
            assert!(text[0].starts_with(prefix));
            assert!(
                text[1..]
                    .iter()
                    .all(|line| line.starts_with(&" ".repeat(continuation)))
            );
            assert_eq!(
                text.iter()
                    .map(|line| line.matches('界').count())
                    .sum::<usize>(),
                50
            );
        }
    }
}
