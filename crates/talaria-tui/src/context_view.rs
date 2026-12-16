//! Context, usage and compaction blocks (#234).

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use talaria_core::context::breakdown::{Breakdown, CategoryRow, GridCell, category_index};
use talaria_core::context::compact::CompactResult;
use talaria_core::context::text::ReadError;
use talaria_core::context::tracker::{CompactingLine, ContextNotice};
use talaria_core::context::usage::{Allowance, CostLine, Plan, UsageReport, UsageSource};

use crate::chrome::InlineCard;
use crate::history::{sanitize, word_wrapped, wrap_lines};
use crate::live::LiveSection;
use crate::theme::surfaces::{ViewStyles, tokens as t};

/// Below this width the grid is left out: it is thirty-nine columns wide.
const GRID_WIDTH: u16 = 39;

/// Styles for the context blocks. `categories` follows Hermes's display order.
#[derive(Clone, Debug)]
pub struct ContextStyle {
    pub themed: bool,
    pub value: Style,
    pub border: Style,
    pub warning: Style,
    pub frame: Option<ratatui::symbols::border::Set<'static>>,
    pub color: bool,
    pub header: Style,
    pub dim: Style,
    pub error: Style,
    pub tick: Style,
    pub categories: [Style; 9],
    pub free: Style,
}

impl ContextStyle {
    /// The full-colour style.
    pub fn standard() -> Self {
        crate::theme::legacy::context_style()
    }

    /// No colours; bold and dim kept.
    pub fn plain() -> Self {
        ContextStyle {
            themed: false,
            value: Style::new(),
            border: Style::new().add_modifier(Modifier::DIM),
            warning: Style::new().add_modifier(Modifier::BOLD),
            frame: Some(ratatui::symbols::border::PLAIN),
            color: false,
            header: Style::new().add_modifier(Modifier::BOLD),
            dim: Style::new().add_modifier(Modifier::DIM),
            error: Style::new(),
            tick: Style::new(),
            categories: [Style::new(); 9],
            free: Style::new().add_modifier(Modifier::DIM),
        }
    }
}

// Keep the complete grid at its established threshold, even if the frame must go.
fn command_card<'a>(title: &'a str, width: u16, s: &ContextStyle) -> Option<InlineCard<'a>> {
    (s.themed && width >= GRID_WIDTH + 4 && s.frame.is_some())
        .then(|| InlineCard::new(title, width, s.frame, s.border, s.header))
}

/// A number with a comma every three digits.
fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(character);
    }
    out
}

/// A share of a percent with one decimal.
fn percent(tenths: u32) -> String {
    format!("{}.{}%", tenths / 10, tenths % 10)
}

/// One prose row, wrapped without dropping words or splitting graphemes.
fn prose(text: String, style: Style, width: u16) -> Vec<Line<'static>> {
    word_wrapped(&sanitize(&text), width)
        .into_iter()
        .map(|row| Line::from(Span::styled(row, style)))
        .collect()
}

/// The `/context` block for a breakdown.
pub fn context_block(
    typed: &str,
    b: &Breakdown,
    width: u16,
    s: &ContextStyle,
) -> Vec<Line<'static>> {
    if width == 0 {
        return Vec::new();
    }
    let mut result = prose(typed.to_owned(), s.dim, width);
    let mut header = vec!["Context".to_owned()];
    if !b.model.is_empty() {
        header.push(sanitize(&b.model).into_owned());
    }
    if b.max > 0 {
        let used = if b.estimated {
            format!("~{}", grouped(b.used))
        } else {
            grouped(b.used)
        };
        let share = if b.estimated {
            format!("(~{:.0}%)", b.percent)
        } else {
            format!("({}%)", b.percent)
        };
        header.push(format!("{used} / {} tokens {share}", grouped(b.max)));
    } else {
        header.push(format!("{} tokens", grouped(b.used)));
    }
    let header = header.join(" · ");
    let fits = unicode_width::UnicodeWidthStr::width(header.as_str()) + 5 <= usize::from(width);
    let card = command_card(if fits { &header } else { "Context" }, width, s);
    let width = card.as_ref().map_or(width, InlineCard::inner_width);
    let mut rows = if card.is_none() {
        prose(header.clone(), s.header, width)
    } else if fits {
        Vec::new()
    } else {
        prose(
            header.trim_start_matches("Context · ").to_owned(),
            s.header,
            width,
        )
    };

    // The table is as wide as the grid: a terminal that cannot show the grid cannot
    // show the table either.
    if width >= GRID_WIDTH {
        if b.max > 0 {
            for line in grid_rows(b, s) {
                rows.push(Line::from(line));
            }
        }
        rows.extend(prose(
            "Estimated usage by category".to_owned(),
            s.header,
            width,
        ));
        for row in b.rows() {
            rows.extend(wrap_lines(
                vec![Line::from(category_spans(&row, b, s))],
                width,
            ));
        }
    }
    rows.extend(prose(source_line(b), s.dim, width));
    if !b.files.is_empty() {
        rows.extend(prose("Context files".to_owned(), s.header, width));
        for file in &b.files {
            rows.extend(wrap_lines(vec![Line::from(file_spans(file, s))], width));
        }
    }
    result.extend(match card {
        Some(card) => card.render(rows),
        None => rows,
    });
    result
}

/// The five grid rows, twenty cells each.
fn grid_rows(b: &Breakdown, s: &ContextStyle) -> Vec<Vec<Span<'static>>> {
    let grid = b.grid();
    let mut rows: Vec<Vec<Span<'static>>> = Vec::new();
    for chunk in grid.chunks(20) {
        let mut spans: Vec<Span<'static>> = Vec::new();
        for (index, cell) in chunk.iter().enumerate() {
            if index > 0 {
                spans.push(Span::styled(" ", s.value));
            }
            let (glyph, style) = match cell {
                GridCell::Category(category) => {
                    let id = b
                        .categories
                        .get(*category)
                        .map(|category| category.id.as_str())
                        .unwrap_or_default();
                    (
                        talaria_core::context::breakdown::glyph_for(id),
                        s.categories[category_index(id)],
                    )
                }
                GridCell::Free => (talaria_core::context::breakdown::FREE_GLYPH, s.free),
            };
            spans.push(Span::styled(glyph.to_string(), style));
        }
        rows.push(spans);
    }
    rows
}

/// One row of the category table.
fn category_spans(row: &CategoryRow, b: &Breakdown, s: &ContextStyle) -> Vec<Span<'static>> {
    let table = b.rows();
    let label_width = table
        .iter()
        .map(|row| row.label.chars().count())
        .max()
        .unwrap_or(0);
    let token_width = table
        .iter()
        .map(|row| format!("~{}", grouped(row.tokens)).chars().count())
        .max()
        .unwrap_or(0);
    let percent_width = table
        .iter()
        .map(|row| percent(row.tenths_of_percent).chars().count())
        .max()
        .unwrap_or(0);
    let style = match row.category {
        Some(index) => {
            let id = b
                .categories
                .get(index)
                .map(|category| category.id.as_str())
                .unwrap_or_default();
            s.categories[category_index(id)]
        }
        None => s.free,
    };
    let label = format!("{:<width$}", sanitize(&row.label), width = label_width);
    let tokens = format!(
        "{:>width$}",
        format!("~{}", grouped(row.tokens)),
        width = token_width
    );
    let share = format!(
        "{:>width$}",
        percent(row.tenths_of_percent),
        width = percent_width
    );
    vec![
        Span::styled(row.glyph.to_string(), style),
        Span::styled(format!(" {label}  {tokens} tokens  {share}"), style),
    ]
}

/// One context file row.
fn file_spans(
    file: &talaria_core::context::breakdown::ContextFile,
    s: &ContextStyle,
) -> Vec<Span<'static>> {
    let (glyph, note) = talaria_core::context::text::file_status(&file.status);
    let label = sanitize(&file.label).into_owned();
    let mut spans = vec![
        Span::styled("  ", s.value),
        Span::styled(glyph.to_owned(), s.value),
        Span::styled(format!(" {label}"), s.value),
        Span::styled(format!("  ~{} tokens", grouped(file.est_tokens)), s.value),
    ];
    if let Some(note) = note {
        spans.push(Span::styled(format!(" · {note}"), s.dim));
    }
    spans
}

/// The source line of a breakdown.
fn source_line(b: &Breakdown) -> String {
    use talaria_core::context::breakdown::ContextSource;
    let source = match &b.source {
        ContextSource::ProviderUsage => "provider usage",
        ContextSource::LocalEstimate => "local estimate",
        ContextSource::ProviderUsagePlusEstimate => "provider usage + estimated new messages",
        ContextSource::Other(raw) => raw.as_str(),
    };
    let estimated = matches!(
        b.source,
        ContextSource::ProviderUsage | ContextSource::ProviderUsagePlusEstimate
    );
    if estimated {
        format!("Source: {source}; category counts are local estimates.")
    } else {
        format!("Source: {source}")
    }
}

/// The `/context` block before the agent exists, with an optional last reading.
pub fn prebuild_block(
    typed: &str,
    last: Option<&talaria_core::context::usage::ContextFigure>,
    width: u16,
    s: &ContextStyle,
) -> Vec<Line<'static>> {
    if width == 0 {
        return Vec::new();
    }
    let mut result = prose(typed.to_owned(), s.dim, width);
    let title = "Context · not measured yet";
    let card = command_card(title, width, s);
    let width = card.as_ref().map_or(width, InlineCard::inner_width);
    let mut rows = Vec::new();
    if card.is_none() {
        rows.extend(prose(title.to_owned(), s.header, width));
    }
    rows.extend(prose(
        "Hermes builds this session's agent on the next prompt; until then there is nothing to \
         break down."
            .to_owned(),
        s.dim,
        width,
    ));
    if let Some(figure) = last {
        rows.extend(prose(
            format!(
                "Last reading in this view: {} / {} tokens ({}%)",
                grouped(figure.used),
                grouped(figure.max),
                figure.percent
            ),
            s.dim,
            width,
        ));
    }
    result.extend(match card {
        Some(card) => card.render(rows),
        None => rows,
    });
    result
}

/// A scrollback card owns its glyphs and padding, never the terminal background.
struct UsageCard<'a> {
    rows: Vec<Line<'static>>,
    width: u16,
    style: &'a ContextStyle,
    ascii_gauges: bool,
}

impl UsageCard<'_> {
    fn text(&mut self, value: &str, style: Style) {
        self.rows.extend(
            word_wrapped(value, self.width)
                .into_iter()
                .map(|row| Line::from(Span::styled(row, style))),
        );
    }

    fn section(&mut self, title: &str) {
        if !self.rows.is_empty() {
            self.rows.push(Line::default());
        }
        self.text(title, self.style.header);
    }

    fn field(&mut self, label: &str, value: String) {
        self.styled_field(label, value, self.style.value);
    }

    fn styled_field(&mut self, label: &str, value: String, style: Style) {
        let columns = if self.width >= 32 { 13 } else { 0 };
        if columns == 0 {
            self.text(label, self.style.free);
        }
        for (index, part) in word_wrapped(&value, self.width - columns)
            .into_iter()
            .enumerate()
        {
            let mut row = Vec::new();
            if columns > 0 {
                let key = if index == 0 { label } else { "" };
                row.push(Span::styled(format!("{key:<13}"), self.style.free));
            }
            row.push(Span::styled(part, style));
            self.rows.push(Line::from(row));
        }
    }

    fn gauge(&mut self, fill: f64, style: Style) {
        let length = usize::from(self.width.saturating_sub(2)).min(20);
        if length == 0 {
            return;
        }
        let mut filled = (fill.clamp(0.0, 1.0) * length as f64).round() as usize;
        if length > 1 && fill > 0.0 && fill < 1.0 {
            filled = filled.clamp(1, length - 1);
        }
        let (solid, empty) = if self.ascii_gauges {
            ("#", "-")
        } else {
            ("■", "·")
        };
        self.rows.push(Line::from(vec![
            Span::styled("[", self.style.free),
            Span::styled(solid.repeat(filled), style),
            Span::styled(empty.repeat(length - filled), self.style.free),
            Span::styled("]", self.style.free),
        ]));
    }

    fn allowance(&mut self, window: &Allowance, precision: Option<u8>) {
        let label = if window.model_only {
            format!("{} (model only)", window.label)
        } else {
            window.label.clone()
        };
        self.text(&label, self.style.value.add_modifier(Modifier::BOLD));
        let used = window.used;
        let ink = if used >= 100.0 {
            self.style.error
        } else if used >= 80.0 {
            self.style.warning
        } else {
            self.style.tick
        };
        let digits = usize::from(precision.unwrap_or(1).min(1));
        self.text(
            &format!(
                "{used:.digits$}% used ({:.digits$}% remaining)",
                100.0 - used
            ),
            self.style.value,
        );
        self.gauge(used / 100.0, ink);
        if let Some(reset) = &window.reset {
            self.text(&format!("Resets {reset}"), self.style.free);
        }
    }

    fn session(&mut self, r: &UsageReport) {
        self.section("Session");
        let s = self.style;
        if let Some(error) = &r.stats_error {
            if r.source == UsageSource::LastReading {
                self.text(&format!("(Hermes did not answer session.stats: {}; these are the last figures this view received.)", error.short()), s.free);
            } else {
                self.text(error.row("/usage", "session.stats", "").trim(), s.error);
            }
        } else if r.source == UsageSource::LastReading {
            self.text("(Hermes has not rebuilt this session's agent since its last compaction or restart; these are the last figures this view received.)", s.free);
        } else if r.source == UsageSource::Nothing {
            self.text("No API calls yet in this session.", s.free);
        }
        if r.source != UsageSource::Nothing {
            self.field("Model", model_row(r));
            let tokens = token_parts(r);
            if !tokens.is_empty() {
                self.field("Tokens", tokens.join(" · "));
            }
            if let Some(row) = cache_row(r) {
                self.field("Cache", row);
            }
            let mut calls = r.calls.to_string();
            if let Some(latency) = r.avg_latency_s {
                calls.push_str(&format!(" · average latency {latency:.1} s"));
            }
            if let Some(speed) = r.tokens_per_s {
                calls.push_str(&format!(" · {speed:.1} tokens/s"));
            }
            self.field("API calls", calls);
            if let Some(figure) = &r.context {
                let mark = if figure.estimated { "~" } else { "" };
                self.field(
                    "Context",
                    format!(
                        "{mark}{} / {} tokens ({mark}{}%)",
                        grouped(figure.used),
                        grouped(figure.max),
                        figure.percent
                    ),
                );
            }
            if let Some(compressions) = r.compressions {
                self.field("Compactions", compressions.to_string());
            }
            if let Some(subagents) = r.active_subagents.filter(|count| *count > 0) {
                self.field(
                    "Subagents",
                    format!("{subagents} running in this Hermes (all sessions)"),
                );
            }
            if !r.rate_limits.is_empty() {
                let parts: Vec<_> = r
                    .rate_limits
                    .iter()
                    .map(|row| {
                        format!(
                            "{} {} of {} left",
                            row.name,
                            grouped(row.remaining),
                            grouped(row.limit)
                        )
                    })
                    .collect();
                self.field(
                    "Rate limits",
                    format!("{} (as of the last API call)", parts.join(" · ")),
                );
            }
        }
        self.field("Cost", cost_text(&r.cost));
    }

    fn plan(&mut self, label: &str, plan: &Plan) {
        let mut parts = Vec::new();
        if let Some(name) = &plan.name {
            parts.push(name.clone());
        } else if label == "Plan" {
            parts.push("Nous Portal".into());
        }
        parts.extend(plan.status.clone());
        if let Some(spendable) = &plan.spendable {
            parts.push(format!("{spendable} spendable"));
        }
        if let Some(renews) = &plan.renews {
            parts.push(format!("renews {renews}"));
        }
        let style = self.status(plan.status.as_deref().unwrap_or_default());
        self.styled_field(label, parts.join(" · "), style);
        for bar in [&plan.plan_bar, &plan.topup_bar].into_iter().flatten() {
            let mut value = format!("{} of {} left", bar.remaining, bar.total);
            if let Some(used) = bar.pct_used {
                value.push_str(&format!(" · {used}% used"));
            }
            self.field(&bar.kind, value);
            self.gauge(bar.fill, self.style.tick);
        }
    }

    fn status(&self, text: &str) -> Style {
        if text.contains("depleted") || text == "unavailable" {
            self.style.error
        } else if matches!(text, "limited" | "low" | "unknown") {
            self.style.warning
        } else {
            self.style.value
        }
    }

    fn detail(&mut self, line: &str) {
        // The summary and reset can be localized. The accompanying
        // bracketed gauge has the same shape in every locale.
        if let Some(bar) = line
            .trim()
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            && !bar.is_empty()
            && bar.bytes().all(|ch| matches!(ch, b'#' | b'-'))
        {
            self.gauge(
                bar.matches('#').count() as f64 / bar.len() as f64,
                self.style.tick,
            );
        } else if line.starts_with("Nous Portal balance (") {
            self.text(line, self.style.free);
        } else {
            self.text(line, self.status(line));
        }
    }

    fn quotas(&mut self, r: &UsageReport) {
        let q = &r.quota;
        let s = self.style;
        if let Some(note) = &q.note {
            self.text(note, s.free);
        }
        if r.plan.is_some()
            || q.plan_name.is_some()
            || !q.windows.is_empty()
            || !q.accounts.is_empty()
            || !q.shares.is_empty()
            || !q.details.is_empty()
            || q.model_rate.is_some()
        {
            self.section("Subscription & Model Quota");
        }
        if let Some(plan) = &r.plan {
            self.plan("Plan", plan);
        } else if let Some(name) = &q.plan_name {
            self.field("Plan", name.clone());
        }
        for window in &q.windows {
            self.allowance(window, q.precision);
        }
        for account in &q.accounts {
            self.text(
                &format!("{} · {}", account.label, account.state),
                self.status(&account.state).add_modifier(Modifier::BOLD),
            );
            for window in &account.windows {
                self.allowance(window, q.precision);
            }
            if let Some(reset) = &account.reset
                && !account
                    .windows
                    .iter()
                    .any(|w| w.reset.as_ref() == Some(reset))
            {
                self.text(&format!("Resets {reset}"), s.free);
            }
        }
        if !q.shares.is_empty() {
            self.text("Share of usage by model", s.free);
            for (model, share) in &q.shares {
                let digits = usize::from(q.precision.unwrap_or(1).min(1));
                self.text(&format!("{model}: {share:.digits$}%"), s.value);
            }
        }
        if let Some(rate) = &q.model_rate {
            self.field("Model rate", rate.clone());
        }
        for line in &q.details {
            self.detail(line);
        }
        if q.other_plan.is_some() || !q.other_lines.is_empty() {
            self.section("Other Accounts");
            if let Some(plan) = &q.other_plan {
                self.plan("Nous Portal", plan);
            }
            for line in &q.other_lines {
                self.detail(line);
            }
        }
    }
}

/// The usage report is already wrapped when the terminal commits it to scrollback.
pub fn usage_block(
    typed: &str,
    r: &UsageReport,
    width: u16,
    s: &ContextStyle,
) -> Vec<Line<'static>> {
    if width == 0 {
        return Vec::new();
    }
    let mut rows = prose(typed.to_owned(), s.free, width);
    let frame = InlineCard::new("Usage", width, s.frame, s.border, s.header);
    let mut card = UsageCard {
        rows: Vec::new(),
        width: frame.inner_width(),
        style: s,
        ascii_gauges: !s.color || width < 50,
    };
    card.session(r);
    card.quotas(r);
    rows.extend(frame.render(card.rows));
    rows
}

/// The model row, with its provider and fallback.
fn model_row(r: &UsageReport) -> String {
    let mut text = match (&r.model, &r.provider) {
        (Some(model), Some(provider)) if r.source == UsageSource::Gateway => {
            format!("{model} ({provider})")
        }
        (Some(model), _) => model.clone(),
        (None, _) => "unknown".to_owned(),
    };
    if let Some(fallback) = &r.fallback_model {
        text.push_str(&format!(" · fallback {fallback}"));
    }
    text
}

/// The token parts, for the figures that are known.
fn token_parts(r: &UsageReport) -> Vec<String> {
    let mut parts = Vec::new();
    if let Some(input) = r.input {
        parts.push(format!("input {}", grouped(input)));
    }
    if let Some(output) = r.output {
        parts.push(format!("output {}", grouped(output)));
    }
    if let Some(reasoning) = r.reasoning {
        parts.push(format!("reasoning {}", grouped(reasoning)));
    }
    if let Some(total) = r.total {
        parts.push(format!("total {}", grouped(total)));
    }
    parts
}

/// The cache row, when the session read or wrote tokens.
fn cache_row(r: &UsageReport) -> Option<String> {
    let shown =
        r.cache_read.is_some_and(|value| value > 0) || r.cache_write.is_some_and(|value| value > 0);
    if !shown {
        return None;
    }
    let mut parts = Vec::new();
    if let Some(read) = r.cache_read {
        parts.push(format!("read {}", grouped(read)));
    }
    if let Some(write) = r.cache_write {
        parts.push(format!("write {}", grouped(write)));
    }
    if let Some(hit) = r.cache_hit_pct {
        parts.push(format!("hit {hit}%"));
    }
    Some(parts.join(" · "))
}

/// The cost, as it reads.
fn cost_text(cost: &CostLine) -> String {
    match cost {
        CostLine::Amount { usd, status } => {
            let decimals = if *usd == 0.0 || *usd >= 0.01 { 2 } else { 4 };
            let text = format!("{usd:.decimals$}");
            let (whole, fraction) = text.split_once('.').unwrap_or((text.as_str(), ""));
            let mut amount = format!("${}", grouped_text(whole));
            if !fraction.is_empty() {
                amount.push('.');
                amount.push_str(fraction);
            }
            match status {
                Some(status) => format!("{amount} ({status})"),
                None => amount,
            }
        }
        CostLine::Included => "included in your plan".to_owned(),
        CostLine::NotReported => "not reported by Hermes for this session".to_owned(),
    }
}

/// A number with a comma every three digits, from text.
fn grouped_text(digits: &str) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(character);
    }
    out
}

/// The `/compact` block for a result.
pub fn compact_block(
    typed: &str,
    r: &CompactResult,
    width: u16,
    s: &ContextStyle,
) -> Vec<Line<'static>> {
    if width == 0 {
        return Vec::new();
    }
    let mut result = prose(typed.to_owned(), s.dim, width);
    let card = command_card("Compact", width, s);
    let width = card.as_ref().map_or(width, InlineCard::inner_width);
    let mut rows = Vec::new();
    match r {
        CompactResult::Preview { lines } => {
            if lines.is_empty() {
                rows.extend(prose(
                    "  Hermes sent an empty preview.".to_owned(),
                    s.dim,
                    width,
                ));
            } else {
                for line in lines {
                    rows.extend(prose(format!("  {line}"), s.dim, width));
                }
            }
        }
        CompactResult::NoChange { summary } => match summary {
            Some(summary) => {
                rows.extend(prose(format!("  {}", summary.headline), s.dim, width));
                if let Some(line) = &summary.token_line {
                    rows.extend(prose(format!("    {line}"), s.dim, width));
                }
                if let Some(note) = &summary.note {
                    rows.extend(prose(format!("    {note}"), s.dim, width));
                }
            }
            None => rows.extend(prose("  Hermes made no change.".to_owned(), s.dim, width)),
        },
        CompactResult::Compacted {
            summary,
            message_count,
            ..
        } => {
            let headline = match summary {
                Some(summary) => format!("  ✓ {}", summary.headline),
                None => match message_count {
                    Some(count) => {
                        format!("  ✓ Compacted: the conversation now has {count} messages.")
                    }
                    None => "  ✓ Compacted.".to_owned(),
                },
            };
            rows.extend(prose(headline, s.tick, width));
            if let Some(summary) = summary {
                if let Some(line) = &summary.token_line {
                    rows.extend(prose(format!("    {line}"), s.dim, width));
                }
                if let Some(note) = &summary.note {
                    rows.extend(prose(format!("    {note}"), s.dim, width));
                }
            }
            rows.extend(prose(
                "  The model now sees a summary of the earlier conversation; your scrollback above \
                 is unchanged."
                    .to_owned(),
                s.dim,
                width,
            ));
        }
        CompactResult::Refused { text } => rows.extend(prose(format!("  {text}"), s.error, width)),
        CompactResult::Unknown => rows.extend(prose(
            format!("  {}", talaria_core::context::text::T_C13),
            s.error,
            width,
        )),
        CompactResult::NotSent { text } => rows.extend(prose(format!("  {text}"), s.error, width)),
        CompactResult::UnknownStatus { status } => rows.extend(prose(
            format!(
                "  Hermes answered with status \"{status}\", which this Talaria does not know. \
                 Nothing is assumed to have changed."
            ),
            s.error,
            width,
        )),
        CompactResult::Unreadable => rows.extend(prose(
            "  Hermes's answer could not be read. Run /usage to see whether a compaction was \
             counted."
                .to_owned(),
            s.error,
            width,
        )),
    }
    result.extend(match card {
        Some(card) => card.render(rows),
        None => rows,
    });
    result
}

/// A one-row notice block, with no typed line.
pub fn notice_block(n: &ContextNotice, width: u16, s: &ContextStyle) -> Vec<Line<'static>> {
    if width == 0 {
        return Vec::new();
    }
    let text = match n {
        ContextNotice::AutoCompacted => {
            "Context was compacted automatically during this turn.".to_owned()
        }
        ContextNotice::CompactedElsewhere { headline, .. } => match headline {
            Some(headline) => {
                format!("Conversation compacted by another Hermes client: {headline}")
            }
            None => "Conversation compacted by another Hermes client.".to_owned(),
        },
    };
    prose(text, s.dim, width)
}

/// The error block for a failed `/context` or `/usage`.
pub fn error_block(
    typed: &str,
    command: &str,
    method: &str,
    sid: &str,
    e: &ReadError,
    width: u16,
    s: &ContextStyle,
) -> Vec<Line<'static>> {
    if width == 0 {
        return Vec::new();
    }
    let mut rows: Vec<Line<'static>> = Vec::new();
    rows.extend(prose(typed.to_owned(), s.dim, width));
    rows.extend(prose(e.row(command, method, sid), s.error, width));
    rows
}

/// The live compacting line section.
pub struct CompactingSection {
    pub line: Option<CompactingLine>,
    pub now_ms: u64,
}

impl CompactingSection {
    pub fn with_theme(self, views: &ViewStyles) -> impl LiveSection + use<> {
        CompactingRow {
            text: self.row(),
            style: views.inline(t::CONTEXT_TEXT, Style::new()),
        }
    }

    /// The row the section shows, if it shows one.
    pub fn row(&self) -> Option<String> {
        let line = self.line?;
        let (words, since_ms) = match line {
            CompactingLine::Manual { since_ms } => ("Compacting conversation", since_ms),
            CompactingLine::Auto { since_ms } => ("Compacting context", since_ms),
        };
        let seconds = self.now_ms.saturating_sub(since_ms) / 1000;
        Some(format!("✻ {words} · {seconds}s"))
    }
}

impl LiveSection for CompactingSection {
    fn height(&self, width: u16) -> u16 {
        if width == 0 {
            return 0;
        }
        u16::from(self.row().is_some())
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        CompactingRow {
            text: self.row(),
            style: Style::new(),
        }
        .render(area, buf);
    }
}

struct CompactingRow {
    text: Option<String>,
    style: Style,
}

impl LiveSection for CompactingRow {
    fn height(&self, width: u16) -> u16 {
        u16::from(width > 0 && self.text.is_some())
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        if !area.is_empty()
            && let Some(text) = &self.text
        {
            buf.set_stringn(area.x, area.y, text, usize::from(area.width), self.style);
        }
    }
}
