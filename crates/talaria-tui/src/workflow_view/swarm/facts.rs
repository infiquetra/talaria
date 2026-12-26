//! What the board and the journal say about the swarm on the screen, ready to be drawn.
use super::super::map::Tone;
use talaria_core::background::format_elapsed;
use talaria_workflow::{
    engine::budgets_to_raise,
    progress::{
        AgentNode, AgentState, RunProgress, RunState, format_money, format_tokens,
        live::ProgressState,
        swarm::{Board, Member, Piece, Standing, Tally},
        swarm_view::{Focus, Spend, Tab},
    },
    schedule::BudgetKind,
    swarm::{SwarmOutcome, TURNS, charter::Charter},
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
            Standing::Done => ('✓', "done", Tone::Success),
            Standing::CutShort => ('◒', "cut short", Tone::Warning),
            Standing::Failed => ('✗', "failed", Tone::Failure),
            Standing::Skipped => ('—', "skipped", Tone::Muted),
            Standing::Stopped => ('—', "stopped", Tone::Warning),
            Standing::NeverStarted => ('—', "never started", Tone::Muted),
        };
        Self::new(glyph, text, tone)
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
        } else {
            "Plans the first round."
        }
    }

    pub(super) fn coordinator(&self) -> Standing {
        self.board.coordinator(self.agents)
    }

    /// The state of a card.
    pub(super) fn row(&self, focus: &Focus) -> Row {
        let piece = match focus {
            Focus::Goal => return self.goal(),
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
            Focus::Piece(id) => self.board.piece(id),
        };
        piece.map_or_else(
            || Row::of(Standing::Waiting),
            |piece| Row::of(self.board.standing(piece, self.agents)),
        )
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
