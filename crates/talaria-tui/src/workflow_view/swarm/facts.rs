//! What the board and the journal say about the swarm on the screen, ready to be drawn.
use super::super::map::Tone;
use talaria_core::background::format_elapsed;
use talaria_workflow::{
    engine::{WorkJoin, budgets_to_raise},
    progress::{
        AgentNode, AgentState, RunProgress, RunState, format_money, format_tokens,
        live::ProgressState,
        swarm::{Board, Judged, Member, Piece, Standing, Tally},
        swarm_view::{Focus, Spend, Tab},
    },
    schedule::BudgetKind,
    swarm::{
        SwarmOutcome, TURNS,
        charter::Charter,
        land::{Checks, Kind, Says},
    },
};

pub(super) struct Facts<'a> {
    pub(super) state: &'a ProgressState,
    pub(super) board: &'a Board,
    /// The tab on the screen, also behind a page.
    pub(super) tab: Tab,
    /// What the agents do now, or `None` for an earlier round.
    pub(super) agents: Option<&'a RunProgress>,
    pub(super) tally: Tally,
    pub(super) spend: Spend,
}

/// Why a run does not go on by itself, and what lets it.
pub(super) struct Halt {
    /// For a line.
    pub(super) short: &'static str,
    pub(super) why: &'static str,
    /// The command, or one for each budget when nobody knows which was used up.
    pub(super) resume: Vec<String>,
    /// What the N in a command means.
    pub(super) meaning: Option<String>,
}

/// A state in words.
pub(super) struct Row {
    pub(super) glyph: char,
    pub(super) text: String,
    pub(super) tone: Tone,
}

impl Row {
    pub(super) fn new(glyph: char, text: impl Into<String>, tone: Tone) -> Self {
        let text = text.into();
        Self { glyph, text, tone }
    }

    pub(super) fn line(&self) -> String {
        format!("{} {}", self.glyph, self.text)
    }

    pub(super) fn of(standing: Standing) -> Self {
        let (glyph, text, tone) = match standing {
            Standing::Waiting => ('○', "waiting", Tone::Muted),
            Standing::Queued => ('○', "queued", Tone::Muted),
            Standing::Working => ('◐', "working", Tone::Running),
            Standing::NeedsYou => ('●', "needs you", Tone::Warning),
            Standing::Stopping => ('◌', "stopping", Tone::Running),
            Standing::Joining => ('◐', "joining", Tone::Running),
            Standing::Done => ('✓', "done", Tone::Success),
            Standing::Joined => ('✓', "joined", Tone::Success),
            Standing::NotJoined => ('✗', "not joined", Tone::Warning),
            Standing::SentBack => ('↺', "sent back", Tone::Warning),
            Standing::CutShort => ('◒', "cut short", Tone::Warning),
            Standing::Failed => ('✗', "failed", Tone::Failure),
            Standing::Skipped => ('—', "skipped", Tone::Muted),
            Standing::StoppedByYou => ('—', "stopped by you", Tone::Muted),
            Standing::Stopped => ('—', "stopped", Tone::Warning),
            Standing::NeverStarted => ('—', "never started", Tone::Muted),
        };
        Self::new(glyph, text, tone)
    }

    /// What a turn of the verifier came to.
    pub(super) fn of_judged(judged: &Judged) -> Self {
        let Some(verdict) = &judged.verdict else {
            return Self::new('!', "no verdict", Tone::Warning);
        };
        if verdict.is_met() {
            return Self::new('✓', "all met", Tone::Success);
        }
        let all = verdict.0.len();
        let met = all - verdict.open().count();
        Self::new('✗', format!("{met} of {all} met"), Tone::Warning)
    }

    /// The state of a piece. While somebody is at it, what it has been through stays in view.
    pub(super) fn of_piece(piece: &Piece, standing: Standing) -> Self {
        let mut row = Self::of(standing);
        if matches!(standing, Standing::Working | Standing::Queued)
            && let Some(past) = Self::past(piece)
        {
            row.text.push_str(&format!(" {past}"));
        }
        row
    }

    /// The same for a narrow place: the mark says that somebody works.
    pub(super) fn short_of_piece(piece: &Piece, standing: Standing) -> Self {
        let mut row = Self::of(standing);
        if matches!(standing, Standing::Working | Standing::Queued)
            && let Some(past) = Self::past(piece)
        {
            row.text = past;
        }
        row
    }

    /// The same where there is room for one mark only.
    pub(super) fn mark_of_piece(piece: &Piece, standing: Standing) -> char {
        let row = Self::short_of_piece(piece, standing);
        let first = row.text.chars().next();
        let is_mark = |mark: &char| !mark.is_alphabetic();
        first.filter(is_mark).unwrap_or(row.glyph)
    }

    fn past(piece: &Piece) -> Option<String> {
        if let Some(step) = piece.next_step {
            return Some(format!("→ step {step} next"));
        }
        let step = piece.higher_step().map(|step| format!("↑ step {step}"));
        step.or_else(|| piece.failure().map(|_| "↺ sent back".into()))
    }
}

impl<'a> Facts<'a> {
    /// `None` for a run without a swarm.
    pub(super) fn new(state: &'a ProgressState) -> Option<Self> {
        let board = state.swarm.board()?;
        let agents = state.swarm.agents(&state.progress);
        Some(Self {
            state,
            board,
            tab: state.swarm.tab()?,
            agents,
            tally: board.tally(agents),
            spend: state.swarm.spend(state),
        })
    }

    /// The card that the keys mean.
    pub(super) fn focus(&self) -> &'a Focus {
        self.state.swarm.card()
    }

    /// Nothing goes on, so nothing on the screen may promise that something will.
    pub(super) fn is_idle(&self) -> bool {
        let is_over = self.state.progress.run.state != RunState::Running;
        !self.state.swarm.looks_back() && (is_over || self.state.no_live_runner)
    }

    /// `None` for a run that works, and for one whose script came to its end.
    pub(super) fn halt(&self) -> Option<Halt> {
        use RunState::{
            Aborted, BudgetExhausted, Completed, CompletedWithFailures, Failed, Running,
        };
        let run = &self.state.progress.run;
        let (short, why) = match run.state {
            Running if !self.state.no_live_runner => return None,
            Running => ("Runner stopped", "The runner of this run stopped."),
            BudgetExhausted => ("Budget used up", "The budget of the run was used up."),
            // A resume gives the script the same end of the swarm again.
            Failed if self.is_stuck() => return None,
            Failed => ("Run failed", "The run failed before the answer was found."),
            Aborted => (
                "Run stopped",
                "The run was stopped before the answer was found.",
            ),
            Completed | CompletedWithFailures => return None,
        };
        let resume = self.state.resume_command();
        if run.state != BudgetExhausted {
            return Some(Halt {
                short,
                why,
                resume: vec![resume],
                meaning: None,
            });
        }
        let budgets = budgets_to_raise(run.budget_reason.as_deref().unwrap_or_default());
        let resume = budgets.iter().map(|b| format!("{resume} {} N", b.flag()));
        let spent = match budgets {
            [BudgetKind::Tokens] if !run.tokens_unknown => Some(run.tokens.to_string()),
            [BudgetKind::Money] => run.money.map(|money| format_money(Some(money))),
            _ => None,
        };
        let least = match spent {
            Some(spent) => format!("above {spent}, which the run has spent already"),
            None => "more than the run has spent already".into(),
        };
        Some(Halt {
            short,
            why,
            resume: resume.collect(),
            meaning: Some(format!("N is for the whole run, so it has to be {least}.")),
        })
    }

    fn is_stuck(&self) -> bool {
        let end = self.state.swarm.end();
        end.is_some_and(|ended| ended.outcome == SwarmOutcome::Stuck)
    }

    /// What there is to say before a first round.
    pub(super) fn first_plan(&self) -> &'static str {
        if self.is_idle() {
            "No round was planned."
        } else if self.waits_for_check() {
            "Plans the first round when the check has run on the project as it is."
        } else {
            "Plans the first round."
        }
    }

    pub(super) fn coordinator(&self) -> Standing {
        match self.board.coordinator(self.agents) {
            Standing::Working if self.waits_for_check() => Standing::Waiting,
            standing => standing,
        }
    }

    /// Nobody begins before it is known what the check says of the project as it is.
    pub(super) fn waits_for_check(&self) -> bool {
        self.checks().is_some() && self.board.landed.is_none() && self.board.rounds.is_empty()
    }

    /// The state of a card.
    pub(super) fn row(&self, focus: &Focus) -> Row {
        let piece = match focus {
            Focus::Goal => return self.goal(),
            Focus::Coordinator if self.is_judged_now() => {
                return Row::new('◐', "the verifier looks", Tone::Running);
            }
            Focus::Coordinator => {
                // Its turn begins a moment after the last result, and that is no wait.
                let standing = match self.coordinator() {
                    Standing::Waiting if self.plans_next() => Standing::Working,
                    standing => standing,
                };
                let row = Row::of(standing);
                return match standing {
                    Standing::Working => Row::new(row.glyph, "planning", row.tone),
                    Standing::Failed => Row::new(row.glyph, "stuck", row.tone),
                    _ => row,
                };
            }
            Focus::Verifier => {
                let standing = self.board.verifier(self.agents);
                let row = Row::of(standing);
                return match (standing, self.board.judged.last()) {
                    (Standing::Working, _) => Row::new(row.glyph, "judging", row.tone),
                    (Standing::Done, Some(judged)) => Row::of_judged(judged),
                    _ => row,
                };
            }
            Focus::Piece(id) => self.board.piece(id),
        };
        piece.map_or_else(
            || Row::of(Standing::Waiting),
            |piece| Row::of_piece(piece, self.board.standing(piece, self.agents)),
        )
    }

    /// What the piece in focus has been through, while somebody is at it.
    pub(super) fn mark(&self) -> Option<Row> {
        let Focus::Piece(id) = self.focus() else {
            return None;
        };
        let piece = self.board.piece(id)?;
        let standing = self.board.standing(piece, self.agents);
        let row = Row::short_of_piece(piece, standing);
        row.text.starts_with(['↺', '↑']).then_some(row)
    }

    /// How far a swarm got that did not get done. A later final turn went on from an earlier one.
    pub(super) fn answer_so_far(&self) -> Option<&'a str> {
        let mut rounds = self.board.rounds.iter().rev();
        rounds.find_map(|round| round.answer.as_deref())
    }

    /// What there is instead of the answer.
    pub(super) fn no_answer(&self) -> &'static str {
        self.answer_so_far().map_or("no answer", |_| "unfinished")
    }

    fn goal(&self) -> Row {
        use SwarmOutcome::{Done, Stuck};
        let no_answer = self.no_answer();
        match self.board.ended.as_ref().map(|ended| ended.outcome) {
            Some(Done) => Row::new('✓', "answered", Tone::Success),
            Some(Stuck) => Row::new('✗', no_answer, Tone::Failure),
            None if !self.state.swarm.looks_back() && self.halt().is_some() => {
                Row::new('!', no_answer, Tone::Warning)
            }
            None => Row::new('◇', "open", Tone::Muted),
        }
    }

    /// Every piece is back, and the next step is the coordinator's.
    pub(super) fn plans_next(&self) -> bool {
        let tally = self.tally;
        let is_out = tally.is_out();
        let is_whole = tally.stopped + tally.never_started == 0;
        let is_open = self.board.ended.is_none() && !self.is_idle();
        is_open && tally.total > 0 && is_whole && !is_out
    }

    pub(super) fn title(&self, focus: &Focus) -> &'a str {
        match focus {
            Focus::Goal => "Goal",
            Focus::Coordinator => "Coordinator",
            Focus::Verifier => super::sections::VERIFIER,
            Focus::Piece(id) => self.board.piece(id).map_or("", |piece| &piece.title),
        }
    }

    /// The agent that works on a card, or did last.
    pub(super) fn agent(&self, focus: &Focus) -> Option<&'a AgentNode> {
        self.state.swarm.agent(focus, &self.state.progress)
    }

    /// The agent of a member: the one of `piece`, or its latest while that has none.
    pub(super) fn agent_of(&self, member: &Member<'_>, piece: usize) -> Option<&'a AgentNode> {
        let pieces = [&piece].into_iter().chain(member.pieces.iter().rev());
        let mut calls = pieces.filter_map(|&at| self.board.pieces[at].calls.last());
        calls.find_map(|call| self.state.progress.for_call(call, 0))
    }

    /// The agent of the card in focus is at work, so it can be told something or be stopped.
    pub(super) fn can_steer(&self) -> bool {
        let agent = self.agents.and_then(|_| self.agent(self.focus()));
        self.state.connected && agent.is_some_and(|agent| agent.state == AgentState::Running)
    }

    /// What the key that stops something stops here.
    pub(super) fn can_stop(&self) -> Option<&'static str> {
        let Focus::Piece(id) = self.focus() else {
            return self.can_steer().then_some("Stop agent");
        };
        let piece = self.state.swarm.piece_now(id)?;
        let is_open = piece.report.is_none() && !piece.is_stopped;
        (is_open && self.can_note()).then_some("Stop piece")
    }

    /// Somebody can still read a note.
    pub(super) fn can_note(&self) -> bool {
        let board = self.state.swarm.board_now();
        let run = self.state.progress.run.state;
        let is_over = matches!(run, RunState::Completed | RunState::CompletedWithFailures);
        !is_over && board.is_some_and(|board| board.ended.is_none())
    }

    /// `o` can open the session of a card.
    pub(super) fn has_session(&self, focus: &Focus) -> bool {
        let agent = self.agent(focus);
        self.state.connected
            && agent.is_some_and(|a| a.stored_session_id.is_some() || a.session_id.is_some())
    }

    pub(super) fn spend_of(&self, focus: &Focus) -> Spend {
        self.state.swarm.spend_of(focus, &self.state.progress)
    }

    /// How many turns the swarm started, the coordinator's included.
    pub(super) fn turns(&self) -> usize {
        let turns = self.state.swarm.turns(&self.state.progress);
        turns.filter(|agent| !agent.unpaid).count()
    }

    pub(super) fn most_turns(&self) -> usize {
        let charter = self.board.charter.as_ref();
        charter.map_or(TURNS, Charter::most_turns) as usize
    }

    /// The swarm asks the person something, and goes on with the answer.
    pub(super) fn waits_for_you(&self) -> bool {
        !self.is_idle() && self.board.question(self.agents).is_some()
    }

    /// The verifier has worked by the moment looked at, or does.
    pub(super) fn has_judge_turns(&self) -> bool {
        let mut turns = self.state.swarm.verifier_turns(&self.state.progress);
        !self.board.judged.is_empty() || turns.next().is_some()
    }

    /// The verifier is at work.
    pub(super) fn is_judged_now(&self) -> bool {
        let is_live = !self.state.swarm.looks_back();
        is_live && self.board.verifier_at_work(&self.state.progress).is_some()
    }

    /// The run and its swarm are over, so the branch with the joined work moves no more.
    pub(super) fn is_over(&self) -> bool {
        self.board.ended.is_some() || self.state.progress.run.state != RunState::Running
    }

    /// The checks that a person approved.
    pub(super) fn checks(&self) -> Option<&'a Checks> {
        self.board.charter.as_ref()?.checks.as_ref()
    }

    /// What the check says of the joined work, and since when, and its command.
    pub(super) fn check(&self) -> Option<(Row, &'a str)> {
        self.checks()?;
        let progress = &self.state.progress;
        let is_live = !self.state.swarm.looks_back();
        let seconds = |from: i64| {
            let passed = u64::try_from(self.state.now_ms.saturating_sub(from)).unwrap_or(0);
            format_elapsed(passed / 1_000)
        };
        let running = progress.run.work_join.as_ref().filter(|_| is_live);
        if let Some(
            check @ WorkJoin::SwarmCheck {
                command,
                since_ms,
                usual_ms,
            },
        ) = running
        {
            let mut text = format!("running for {}", seconds(*since_ms));
            if let Some(usual) = usual_ms {
                let usual = format_elapsed(usual.div_ceil(1_000));
                text.push_str(&format!(", usually {usual}"));
            }
            let row = match check.may_hang(self.state.now_ms) {
                true => Row::new(
                    '●',
                    format!("needs you · {text}, it may hang"),
                    Tone::Warning,
                ),
                false => Row::new('◐', text, Tone::Running),
            };
            return Some((row, command));
        }
        let check = self.board.landed.as_ref().and_then(|l| l.check.as_ref());
        let Some(check) = check else {
            let text = match self.board.landed {
                None => "has not run yet",
                Some(_) => "has not run on the latest work",
            };
            return Some((Row::new('○', text, Tone::Muted), ""));
        };
        let mut row = match &check.says {
            // While it works, the next join or the end asks again.
            Says::Passed if is_live && self.is_over() && !check.is_new => {
                Row::new('!', "passed, not in a new folder", Tone::Warning)
            }
            Says::Passed => Row::new('✓', "passed", Tone::Success),
            Says::Failed(_) if check.kind == Kind::All => {
                Row::new('✗', "failed on the joined work", Tone::Warning)
            }
            Says::Failed(_) => Row::new('✗', "failed", Tone::Warning),
            Says::Nothing { why } => Row::new('!', why, Tone::Warning),
        };
        if let Some(at) = progress.run.checked_at_ms.filter(|_| is_live) {
            match progress.run.state {
                RunState::Running => row.text.push_str(&format!(" {} ago", seconds(at))),
                _ => {
                    let time = self.since_start(at).unwrap_or_default();
                    row.text.push_str(&format!(" at {time}"));
                }
            }
        }
        if check.kind == Kind::Quick && matches!(check.says, Says::Failed(_)) {
            row.text.push_str(", and no piece is to blame");
        }
        let checks = self.checks()?;
        let command = match check.kind {
            Kind::Quick => &checks.quick,
            Kind::All => &checks.all,
        };
        let command = command.as_deref().or(checks.quick.as_deref());
        Some((row, command.unwrap_or_default()))
    }

    /// The pieces this one waits for.
    pub(super) fn missing(&self, piece: &Piece) -> Vec<&'a Piece> {
        let needed = piece.needs.iter().filter_map(|id| self.board.piece(id));
        needed.filter(|needed| needed.report.is_none()).collect()
    }

    /// When the latest line on the screen was written, in Unix milliseconds.
    pub(super) fn moment(&self) -> Option<i64> {
        self.state.swarm.moment(&self.state.progress)
    }

    /// How long after the run's start `at_ms` was.
    pub(super) fn since_start(&self, at_ms: i64) -> Option<String> {
        let start = self.state.progress.run.started_at_ms?;
        let passed = u64::try_from(at_ms.checked_sub(start)?).ok()?;
        Some(format_elapsed(passed / 1_000))
    }

    /// When the line that the end of `call` caused was written.
    pub(super) fn time(&self, call: Option<&str>) -> Option<String> {
        let number = self.board.number;
        self.since_start(self.state.progress.board_time(number, call)?)
    }
}

/// How many tokens were used. Without every cache read the number is the most it can be.
pub(super) fn tokens(spend: &Spend) -> String {
    if spend.tokens_unknown {
        "unknown".into()
    } else if spend.cache_unknown_turns > 0 {
        format!("up to {}", format_tokens(spend.tokens))
    } else {
        format_tokens(spend.tokens)
    }
}

/// What qualifies [`tokens`], where there is room for it.
pub(super) fn partial_cache(spend: &Spend) -> &'static str {
    if spend.cache_unknown_turns > 0 && !spend.tokens_unknown {
        " · partial cache"
    } else {
        ""
    }
}

/// What was paid, of `budget` when there is one. Work without a price is named.
pub(super) fn money(spend: &Spend, budget: Option<f64>) -> String {
    let mut money = format_money(spend.money);
    if budget.is_some() {
        money.push_str(&format!(" of {}", format_money(budget)));
    }
    if spend.unpriced > 0 && spend.money.is_some() {
        money.push_str(&format!(" · {} unpriced", spend.unpriced));
    }
    money
}

/// The spend of one agent, or of a few.
pub(super) fn spend_line(spend: &Spend) -> String {
    let tokens = capital(&tokens(spend));
    if spend.tokens == 0 && spend.money.is_none() && !spend.tokens_unknown {
        let none = if spend.unreported {
            "not reported"
        } else {
            "none"
        };
        return none.into();
    }
    let cache = partial_cache(spend);
    format!("{tokens} tokens{cache} · {}", money(spend, None))
}

/// "1 piece" or "3 pieces".
pub(super) fn count(number: usize, what: &str) -> String {
    let end = if number == 1 { "" } else { "s" };
    format!("{number} {what}{end}")
}

/// `text` with a capital first letter.
pub(super) fn capital(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|first| first.to_uppercase());
    first.into_iter().flatten().chain(letters).collect()
}

/// What an agent runs on, as much of it as is known.
pub(super) fn route(agent: &AgentNode) -> Vec<&str> {
    [agent.model.as_deref(), agent.effort.as_deref()]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect()
}
