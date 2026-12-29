//! What the page of a card and the inspector beside the map both say.
use super::super::map::Tone;
use super::{
    Paint,
    facts::{Facts, Halt, capital, count, tokens},
};
use crate::history::word_wrapped;
use ratatui::{
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::Block,
};
use talaria_workflow::{
    journal::AttentionCause,
    progress::{
        AgentNode, AgentState, RunState,
        swarm::{Judged, Noted, Piece, Report, Round, Standing},
        swarm_view::Focus,
    },
    swarm::{
        Asked, Decision, SwarmOutcome,
        added::Addition,
        files::names,
        land::{Checked, End, Failure, Landed, Says},
        state::{PieceOutcome, Question},
        verdict::{Finding, Verdict},
    },
};
use unicode_width::UnicodeWidthStr;

/// What the coordinator is called where a member has its name.
pub(super) const COORDINATOR: &str = "Coordinator";
pub(super) const VERIFIER: &str = "Verifier";

/// Text laid out for one width, a row at a time.
pub(super) struct Text<'a> {
    pub(super) width: u16,
    pub(super) paint: Paint<'a>,
    pub(super) rows: Vec<Line<'static>>,
}

impl<'a> Text<'a> {
    pub(super) fn new(width: u16, paint: Paint<'a>) -> Self {
        Self {
            width,
            paint,
            rows: Vec::new(),
        }
    }

    pub(super) fn blank(&mut self) {
        if self.rows.last().is_some_and(|row| !row.spans.is_empty()) {
            self.rows.push(Line::default());
        }
    }

    pub(super) fn section(&mut self, heading: &str) {
        self.blank();
        self.say(heading, self.paint.heading());
    }

    pub(super) fn say(&mut self, text: &str, style: Style) {
        self.hang("", text, style);
    }

    pub(super) fn plain(&mut self, text: &str) {
        self.say(text, self.paint.theme.normal);
    }

    pub(super) fn quiet(&mut self, text: &str) {
        self.say(text, self.paint.theme.muted);
    }

    /// Text that starts behind `lead` and stays behind it when it wraps.
    pub(super) fn hang(&mut self, lead: &str, text: &str, style: Style) {
        let indent = lead.width() as u16;
        let width = self.width.saturating_sub(indent);
        let rows = self.paint.wrapped.rows(text, width, word_wrapped);
        for (index, row) in rows.iter().enumerate() {
            let lead = if index == 0 {
                lead.to_owned()
            } else {
                " ".repeat(usize::from(indent))
            };
            let lead = Span::styled(lead, self.paint.theme.muted);
            self.rows
                .push(Line::from(vec![lead, Span::styled(row.clone(), style)]));
        }
    }

    pub(super) fn field(&mut self, name: &str, value: &str) {
        self.hang(&format!("{name:<9} "), value, self.paint.theme.normal);
    }

    /// A text with parts behind `lead`. One that does not fit goes to the next row as a whole.
    pub(super) fn parts(&mut self, lead: &str, value: &str, style: Style) {
        let room = usize::from(self.width).saturating_sub(lead.width());
        let mut rows: Vec<String> = Vec::new();
        for part in value.split(" · ") {
            match rows.last_mut() {
                Some(row) if row.width() + 3 + part.width() <= room => {
                    row.push_str(" · ");
                    row.push_str(part);
                }
                _ => rows.push(part.to_owned()),
            }
        }
        let below = " ".repeat(lead.width());
        for (index, row) in rows.iter().enumerate() {
            self.hang(if index == 0 { lead } else { &below }, row, style);
        }
    }

    /// Put another text of the same width below this one.
    pub(super) fn then(&mut self, other: Self) {
        if !other.rows.is_empty() {
            self.blank();
        }
        self.rows.extend(other.rows);
    }
}

/// The part of a panel that text goes in.
pub(super) fn inside(area: Rect) -> Rect {
    let inner = Block::bordered().inner(area);
    Rect::new(
        inner.x + 1.min(inner.width),
        inner.y,
        inner.width.saturating_sub(2),
        inner.height,
    )
}

/// What the swarm was asked, and when that is done.
pub(super) fn goal(facts: &Facts<'_>, text: &mut Text<'_>) {
    let Some(charter) = &facts.board.charter else {
        return;
    };
    text.plain(&charter.goal);
    text.section("Done means");
    criteria(facts, facts.board.verdict.as_ref(), text);
    looks(facts, text);
    let last = facts.board.judged.last();
    if facts.board.verdict.is_some()
        && let Some(call) = last.and_then(|judged| judged.call.as_deref())
        && let Some(agent) = facts.state.progress.for_call(call, 0)
    {
        text.quiet(&format!("Judged by {}.", model_line(agent)));
    }
    // It is about the criteria above.
    needs_you(facts, |ask| ask.cause == AttentionCause::NotMet, text);
    if !shows_first(facts) {
        joined_work(facts, text);
    }
}

/// The verifier is at work, and on which model.
fn looks(facts: &Facts<'_>, text: &mut Text<'_>) {
    let running = text.paint.tone(Tone::Running);
    if facts.is_judged_now() {
        text.say("The verifier is looking at the work.", running);
        if let Some(agent) = facts.agent(&Focus::Verifier) {
            text.quiet(&format!("With {}.", model_line(agent)));
        }
    }
}

/// The model of an agent, where from and with which effort.
pub(super) fn model_line(agent: &AgentNode) -> String {
    let mut line = agent.model.as_deref().unwrap_or("unknown model").to_owned();
    if let Some(provider) = &agent.provider {
        line.push_str(&format!(" on {provider}"));
    }
    if let Some(effort) = agent.effort.as_deref().filter(|effort| !effort.is_empty()) {
        line.push_str(&format!(" with {effort} effort"));
    }
    line
}

/// What the verifier said last of each criterion, and what the person decides about it.
pub(super) fn judged_last(facts: &Facts<'_>, text: &mut Text<'_>) {
    text.section("What it said last");
    match facts.board.judged.last() {
        Some(judged) => said_of_work(facts, judged, text),
        None if facts.is_judged_now() => {}
        None => text.quiet("Nothing yet."),
    }
    looks(facts, text);
    needs_you(facts, |ask| ask.cause == AttentionCause::NotMet, text);
}

fn said_of_work(facts: &Facts<'_>, judged: &Judged, text: &mut Text<'_>) {
    match &judged.verdict {
        Some(verdict) => criteria(facts, Some(verdict), text),
        None => {
            let why = judged.why.as_deref().unwrap_or("nobody knows why");
            text.say(&format!("No verdict: {why}"), text.paint.theme.warning);
        }
    }
}

/// The criteria, with what the verifier says of each.
pub(super) fn criteria(facts: &Facts<'_>, verdict: Option<&Verdict>, text: &mut Text<'_>) {
    let Some(charter) = &facts.board.charter else {
        return;
    };
    for (at, criterion) in charter.criteria.iter().enumerate() {
        let Some(judged) = verdict.and_then(|verdict| verdict.0.get(at)) else {
            text.hang("· ", criterion, text.paint.theme.normal);
            continue;
        };
        text.hang("· ", criterion, text.paint.theme.normal);
        let (mark, tone) = match judged.says {
            Finding::Met => ('✓', Tone::Success),
            Finding::NotMet => ('✗', Tone::Warning),
            Finding::CannotTell => ('?', Tone::Warning),
        };
        let style = text.paint.tone(tone);
        text.hang("  ", &format!("{mark} {}", judged.says.words()), style);
        for part in [&judged.missing, &judged.looked_at] {
            if !part.is_empty() {
                text.hang("    ", part, text.paint.theme.muted);
            }
        }
    }
}

/// The swarm has ended, so what a person can take from it stands before the goal.
fn shows_first(facts: &Facts<'_>) -> bool {
    facts.board.ended.is_some()
}

/// Where the joined work is, what the check says of it, and how to take it once it moves no more.
fn joined_work(facts: &Facts<'_>, text: &mut Text<'_>) {
    let Some(landed) = &facts.board.landed else {
        return;
    };
    if let Some(branch) = &landed.branch {
        text.section("Joined work");
        let pieces = facts.board.pieces.iter();
        let joined = pieces.filter(|piece| {
            let report = piece.report.as_ref();
            report.is_some_and(|report| report.landed.is_some())
        });
        let work = count(joined.count(), "piece");
        let commit = landed.tip.get(..10).unwrap_or(&landed.tip);
        text.plain(&format!("{work} on branch {branch}, at commit {commit}."));
        if facts.is_over() && !facts.state.swarm.looks_back() {
            let is_good = |check: &Checked| check.is_new && check.says == Says::Passed;
            if !landed.check.as_ref().is_some_and(is_good) {
                let warning = match &landed.check {
                    None => "No check ran on this work. Look at it and test it first.".into(),
                    Some(_) => format!("Look first: {}.", landed.checks()),
                };
                text.say(&warning, text.paint.theme.warning);
            }
            let open = facts.board.verdict.iter().flat_map(Verdict::open);
            let open: Vec<_> = open.map(|one| one.criterion.to_string()).collect();
            if !open.is_empty() {
                let which = if open.len() == 1 {
                    "criterion"
                } else {
                    "criteria"
                };
                let warning = format!(
                    "The verifier did not see {which} {} as met.",
                    open.join(", ")
                );
                text.say(&warning, text.paint.theme.warning);
            }
            text.plain(&format!("git merge {branch}"));
        }
    }
    let Some(checks) = facts.checks() else {
        return;
    };
    text.section("Checks");
    if let Some((row, _)) = facts.check() {
        text.say(&row.line(), text.paint.tone(row.tone));
    }
    for (when, command) in [("always", &checks.quick), ("at end", &checks.all)] {
        if let Some(command) = command {
            text.field(when, command);
        }
    }
    if let Some(Checked {
        says: Says::Failed(failure),
        ..
    }) = &landed.check
    {
        failed(failure, text);
    }
}

/// The answer, or why there is none and nobody looks for one.
pub(super) fn outcome(facts: &Facts<'_>, text: &mut Text<'_>) {
    let no_answer = "Why it has no answer";
    let warning = text.paint.theme.warning;
    let so_far = facts.answer_so_far();
    let no_answer = so_far.map_or(no_answer, |_| "Why it was not finished");
    match &facts.board.ended {
        Some(ended) if ended.outcome == SwarmOutcome::Done => {
            text.section("Answer");
            text.plain(&ended.answer);
        }
        Some(ended) => {
            text.section(no_answer);
            text.say(&ended.reason, warning);
        }
        None if facts.state.swarm.looks_back() => {}
        None => {
            if let Some(halt) = facts.halt() {
                text.section(no_answer);
                text.say(halt.why, warning);
                way_on(&halt, text);
            }
        }
    }
    let is_over = facts.board.ended.as_ref().map(|ended| ended.outcome);
    if let Some(answer) = so_far
        && is_over != Some(SwarmOutcome::Done)
        && (is_over.is_some() || facts.halt().is_some())
        && !facts.state.swarm.looks_back()
    {
        text.section("The answer so far");
        text.plain(answer);
    }
    if shows_first(facts) {
        joined_work(facts, text);
    }
}

/// The question of the swarm, if it is one of these, and how to answer it.
fn needs_you(facts: &Facts<'_>, is_one: impl Fn(&Asked) -> bool, text: &mut Text<'_>) {
    let is_asking = facts.coordinator() == Standing::NeedsYou;
    let question = facts.board.question(facts.agents).filter(|_| is_asking);
    if let Some((ask, episode)) = question.filter(|(ask, _)| is_one(ask)) {
        text.section("Needs you");
        asks(facts, ask, text);
        text.quiet("Answer it in the fleet view, or with this command:");
        text.plain(&facts.state.resolve_command(&ask.key, episode));
    }
}

/// What the swarm wants the person to decide.
pub(super) fn asks(facts: &Facts<'_>, ask: &Asked, text: &mut Text<'_>) {
    text.say(&capital(&ask.reason), text.paint.theme.warning);
    if !ask.held.is_empty() {
        text.plain(&format!("Waits to start: {}", ask.held.join(", ")));
    }
    if ask.cause == AttentionCause::NoRoute {
        text.plain(
            "After you signed in, answer rerun. After you added credit, stop the run and resume it. Or add a model, and the swarm goes on by itself. This command asks first:",
        );
        text.plain(&facts.state.add_model_command());
    }
    if ask.cause == AttentionCause::NotMet {
        text.quiet("rerun lets it go on, accept takes the work as it is, fail ends it as not done, abort stops the run.");
        return;
    }
    if ask.cause == AttentionCause::NoAnswer {
        text.quiet("rerun runs the check again, accept ends the swarm as done and not checked, fail ends it as not done, abort stops the run.");
        return;
    }
    text.quiet("rerun lets it go on, fail ends it with what it has, abort stops the run.");
}

/// What a person can do for a piece that failed because its only model is closed.
pub(super) fn needs_a_model(facts: &Facts<'_>, piece: &str, text: &mut Text<'_>) {
    if facts.state.failed_without_a_model(piece) {
        text.quiet("Its only model is closed. This command adds another, and asks first:");
        text.plain(&facts.state.add_model_command());
    }
}

/// Which model somebody can use since the person added it.
pub(super) fn added(facts: &Facts<'_>, addition: &Addition) -> String {
    let charter = facts.board.charter.as_ref();
    let whose = charter.map(|charter| addition.whose(charter));
    let whose = whose.unwrap_or_else(|| addition.role.named().into());
    format!("The {whose} can use {}", addition.route().named())
}

/// When the person said yes to a model, and what they saw of its price.
pub(super) fn added_how(addition: &Addition) -> String {
    let price = addition.price_words();
    let price = price.map_or("no price was listed".into(), |price| match price.as_str() {
        "free" => "it was listed as free".into(),
        price => format!("it cost {price}"),
    });
    format!("You added it on {}, and {price}.", addition.when())
}

/// What the person added to the charter since it was approved.
pub(super) fn additions(facts: &Facts<'_>, text: &mut Text<'_>) {
    let taken = facts.board.additions.iter();
    let mut taken = taken.filter(|(_, refused)| refused.is_none()).peekable();
    if taken.peek().is_some() {
        text.section("Added since the approval");
    }
    for (addition, _) in taken {
        text.plain(&format!("{}.", added(facts, addition)));
        text.quiet(&added_how(addition));
    }
}

/// A note of the person, for whom it is and who has read it.
pub(super) fn note(facts: &Facts<'_>, noted: &Noted, text: &mut Text<'_>) {
    text.quiet(&format!("For {}", noted.note.to.named()));
    text.plain(&noted.note.text);
    let muted = text.paint.theme.muted;
    let warning = text.paint.theme.warning;
    let (says, style) = match (&noted.refused, &noted.read_by[..]) {
        (Some(why), _) => (format!("Nobody reads it, because {why}."), warning),
        (None, []) if facts.is_over() => ("Nobody read it.".into(), warning),
        (None, []) => ("Not read yet.".into(), muted),
        (None, names) => {
            let named = |name: &String| match name.as_str() {
                "coordinator" => "the coordinator".to_owned(),
                name => name.to_owned(),
            };
            let names: Vec<_> = names.iter().map(named).collect();
            (format!("Read by {}.", names.join(", ")), muted)
        }
    };
    text.say(&says, style);
}

pub(super) fn verdict(answer: Decision) -> &'static str {
    match answer {
        Decision::Rerun => "Go on.",
        Decision::Accept => "Take the work as it is.",
        Decision::Fail => "End the swarm with what it has.",
    }
}

/// How a run that does not go on by itself does, with the whole command.
fn way_on(halt: &Halt, text: &mut Text<'_>) {
    text.quiet(match halt.resume.len() {
        1 => "This command lets it go on:",
        _ => "One of these lets it go on, for the budget that was used up:",
    });
    for command in &halt.resume {
        text.plain(command);
    }
    if let Some(meaning) = &halt.meaning {
        text.quiet(meaning);
    }
}

/// What an agent runs on, as much of it as is known.
pub(super) fn runs_on(agent: &AgentNode, text: &mut Text<'_>) {
    for (name, value) in [
        ("Model", &agent.model),
        ("Provider", &agent.provider),
        ("Effort", &agent.effort),
    ] {
        if let Some(value) = value {
            text.field(name, value);
        }
    }
}

/// Which of its member's pieces this is and what they used together, when there are several.
pub(super) fn place_in_the_work(facts: &Facts<'_>, piece: &Piece, text: &mut Text<'_>) {
    let members = facts.board.members();
    let member = members.iter().find(|member| member.name == piece.worker);
    let Some(member) = member.filter(|member| member.pieces.len() > 1) else {
        return;
    };
    let here = facts.board.position(&piece.id);
    let mut places = member.pieces.iter();
    let at = places.position(|at| Some(*at) == here).unwrap_or(0);
    let state = facts.state;
    let spend = state
        .swarm
        .spend_of_member(Some(member.name), &state.progress);
    let of = format!("{} of {}", at + 1, member.pieces.len());
    let all = format!("{of} · {} in all", tokens(&spend));
    text.parts("Pieces    ", &all, text.paint.theme.normal);
}

pub(super) fn questions(questions: &[Question], text: &mut Text<'_>) {
    if questions.is_empty() {
        return;
    }
    text.section("Questions");
    for question in questions {
        let (mark, style) = if question.open {
            ('?', text.paint.theme.normal)
        } else {
            ('✓', text.paint.theme.muted)
        };
        // The plans call it by its id.
        let lead = format!("{mark} {}  ", question.id);
        text.hang(&lead, &question.text, style);
    }
}

/// What a piece gave, or why it gave nothing.
pub(super) fn gave(outcome: PieceOutcome, summary: &str, text: &mut Text<'_>) {
    let style = match outcome {
        PieceOutcome::Failed => text.paint.theme.warning,
        _ => text.paint.theme.normal,
    };
    text.say(summary, style);
}

/// What a result leaves for others.
pub(super) fn left_over(not_done: &[String], branch: Option<&str>, text: &mut Text<'_>) {
    if !not_done.is_empty() {
        text.section("Not done");
        for item in not_done {
            text.hang("· ", item, text.paint.theme.warning);
        }
    }
    if let Some(branch) = branch {
        text.section("Saved branch");
        text.plain(branch);
    }
}

/// How many of the last lines of a failed check are shown.
const LOG_LINES: usize = 20;

/// Where the joined work of the swarm is, and what a landing did.
pub(super) fn joined(landed: &Landed, facts: &Facts<'_>, text: &mut Text<'_>) {
    for answer in &landed.pieces {
        let piece = facts.board.piece(&answer.piece);
        let title = piece.map_or(&answer.piece, |piece| &piece.title);
        match &answer.end {
            End::Landed { commit } => {
                text.hang(
                    "· ",
                    &format!("{title}: commit {commit}"),
                    text.paint.theme.normal,
                );
            }
            End::NotLanded { why } => {
                text.hang(
                    "· ",
                    &format!("{title}: not joined, {why}"),
                    text.paint.theme.warning,
                );
            }
            End::Broke { failure, .. } => {
                let why = "not joined, the check fails with it and passes without it";
                text.hang("· ", &format!("{title}: {why}"), text.paint.theme.warning);
                failed(failure, text);
            }
        }
    }
    if let Some(Checked {
        says: Says::Failed(failure),
        ..
    }) = &landed.check
    {
        text.section("The check failed on the joined work");
        failed(failure, text);
    }
    line_of_work(landed, text);
}

/// How a check failed: where all of its words are, and the last of them.
pub(super) fn failed(failure: &Failure, text: &mut Text<'_>) {
    let exit = failure
        .exit
        .map_or_else(|| "a crash".into(), |code| format!("exit code {code}"));
    text.quiet(&format!(
        "It ended with {exit}. All that it printed is in {}, in the folder of the run.",
        failure.log
    ));
    let lines: Vec<&str> = failure.tail.lines().collect();
    for line in &lines[lines.len().saturating_sub(LOG_LINES)..] {
        text.plain(line);
    }
}

/// The branch with all joined work.
pub(super) fn line_of_work(landed: &Landed, text: &mut Text<'_>) {
    if let Some(branch) = &landed.branch {
        text.section("Joined work");
        text.plain(&format!(
            "Branch {branch}, at commit {}; {}.",
            landed.tip,
            landed.checks()
        ));
    }
}

/// What became of the work of a piece that changed files.
pub(super) fn landed(report: &Report, text: &mut Text<'_>) {
    if let Some(commit) = &report.landed {
        text.section("Joined");
        text.plain(&format!("as commit {commit}"));
    }
    if let Some(why) = &report.not_landed {
        text.section("Not joined");
        text.plain(why);
        if !report.outside.is_empty() {
            text.plain(&names(&report.outside));
        }
        if let Some(work) = &report.work {
            text.quiet(&format!("Commit {work} has it."));
        }
    }
}

/// What the coordinator said in its latest turn.
pub(super) fn said_last(facts: &Facts<'_>, text: &mut Text<'_>) {
    text.section("What it said last");
    match facts.board.rounds.last() {
        Some(round) => said(round, "", text),
        None => text.quiet(facts.first_plan()),
    }
}

/// What the coordinator said in a turn, behind `lead`.
pub(super) fn said(round: &Round, lead: &str, text: &mut Text<'_>) {
    match &round.refused {
        Some(reason) => text.hang(
            lead,
            &format!("Could not use its plan: {reason}"),
            text.paint.theme.warning,
        ),
        None => text.hang(lead, &round.plan, text.paint.theme.normal),
    }
}

pub(super) fn job(focus: &Focus, text: &mut Text<'_>) {
    text.section("What it does");
    text.quiet(match focus {
        Focus::Verifier => {
            "Looks at the finished work and says of each criterion whether it is met. It gets the goal, the criteria and the changes, and not the plan or the reports."
        }
        _ => "Reads every result, then adds the next pieces.",
    });
}

/// Why what is in focus does not go on by itself. For the goal that is the run, unless
/// [`outcome`] says it already.
pub(super) fn holds(facts: &Facts<'_>, text: &mut Text<'_>) {
    let focus = facts.focus();
    let id = match focus {
        Focus::Goal => {
            let is_said = facts.board.ended.is_none() && !facts.state.swarm.looks_back();
            if let Some(halt) = facts.halt().filter(|_| !is_said) {
                text.section("How the run goes on");
                way_on(&halt, text);
            }
            return;
        }
        Focus::Coordinator => None,
        Focus::Verifier => return verifier_holds(facts, text),
        Focus::Piece(id) => Some(id.as_str()),
    };
    let number = facts.board.number;
    let held_up = facts.agents.and_then(|a| a.not_started(number, id));
    // What was out when the budget was used up was stopped, or never got its agent.
    let is_over_budget = facts
        .agents
        .is_some_and(|a| a.run.state == RunState::BudgetExhausted);
    let budget = facts.halt().filter(|_| is_over_budget).map(|halt| halt.why);
    let why = |reason: Option<&str>, text: &mut Text<'_>| {
        if let Some(reason) = reason {
            text.section("Why it stopped");
            text.say(reason, text.paint.theme.warning);
        }
    };
    let Some(piece) = id.and_then(|id| facts.board.piece(id)) else {
        needs_you(facts, |_| true, text);
        let budget = budget.filter(|_| facts.coordinator() == Standing::Stopped);
        return why(held_up.or(budget), text);
    };
    let agent = facts.agent(focus);
    match facts.board.standing(piece, facts.agents) {
        Standing::NeedsYou => agent_asks(agent, text),
        Standing::Stopped => {
            let failure = || agent.and_then(|agent| agent.failure.as_deref());
            why(held_up.or_else(failure).or(budget), text);
        }
        Standing::Waiting => {
            text.section("Waits for");
            let missing = facts.missing(piece);
            if agent.is_some_and(|agent| agent.state == AgentState::Failed) {
                text.quiet("A model that is open.");
            } else if missing.is_empty() {
                text.quiet("Its worker, or a free place.");
            }
            for piece in missing {
                text.hang(
                    "· ",
                    &format!("{}, {}", piece.worker, piece.title),
                    text.paint.theme.normal,
                );
            }
        }
        _ => {}
    }
}

/// Why the turn of the verifier does not go on by itself.
fn verifier_holds(facts: &Facts<'_>, text: &mut Text<'_>) {
    let agent = facts.agent(&Focus::Verifier);
    match facts.board.verifier(facts.agents) {
        Standing::NeedsYou => agent_asks(agent, text),
        Standing::Stopped => {
            if let Some(reason) = agent.and_then(|agent| agent.failure.as_deref()) {
                text.section("Why it stopped");
                text.say(reason, text.paint.theme.warning);
            }
        }
        _ => {}
    }
}

/// What the agent of a turn waits for.
fn agent_asks(agent: Option<&AgentNode>, text: &mut Text<'_>) {
    text.section("Needs you");
    match agent.and_then(|agent| agent.attention.as_deref()) {
        Some(cause) => {
            let cause = match cause {
                "lost" => "Its turn was lost, and the runner cannot tell how it ended.",
                "unknown" => "The runner cannot tell how its turn ended.",
                "identity_conflict" => "The gateway already has another turn under its id.",
                "stopped" => "Its turn was stopped by hand.",
                cause => cause,
            };
            text.say(cause, text.paint.theme.warning);
            text.quiet("The run waits for an answer (talaria workflow resolve).");
        }
        None => text.say("Its agent waits for an answer.", text.paint.theme.warning),
    }
}
