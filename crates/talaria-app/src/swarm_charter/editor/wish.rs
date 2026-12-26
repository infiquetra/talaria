//! A goal that the model of the chat writes for the draft. Nothing is asked before the price was on
//! the screen, and nothing in the draft changes before the person takes what came back.

use std::mem;

use talaria_core::{
    side::{RequestId, SideCell, SideOutcome, side_outcome_text},
    text::grouped,
};
use talaria_workflow::swarm::charter::{
    goal,
    rows::{Line, Setting, route_text},
};

use super::{Control, Editor, Item, List, Spot, clean_text, line};

/// What the answer is counted with in the price: it is a page, and the model thinks before it.
const ANSWER_TOKENS: u64 = 2_000;

#[derive(Default)]
pub(super) enum Wish {
    #[default]
    None,
    Waiting(RequestId),
    /// Why there is no goal.
    Failed(String),
    Written(Written),
}

/// One goal is in the draft, and the other one is here.
pub(super) struct Written {
    goal: String,
    criteria: Vec<String>,
    is_seen: bool,
    /// The model's is in the draft.
    is_taken: bool,
}

impl Editor {
    /// What the person does not know yet, for the top of the screen.
    pub fn news(&self) -> Option<&'static str> {
        match self.wish {
            Wish::Waiting(_) => Some("○ A model is writing a goal"),
            Wish::Failed(_) => Some("● No goal came back · D Why"),
            Wish::Written(Written { is_seen: false, .. }) => Some("● A new goal is here · D Look"),
            _ => None,
        }
    }

    pub(in crate::swarm_charter) fn waits_for(&self) -> Option<RequestId> {
        match self.wish {
            Wish::Waiting(request) => Some(request),
            _ => None,
        }
    }

    /// It was paid for, and nobody has read it.
    pub(in crate::swarm_charter) fn has_unread_goal(&self) -> bool {
        matches!(self.wish, Wish::Written(Written { is_seen: false, .. }))
    }

    /// The key for all of it: ask, look at what came back, or read why nothing did.
    pub(super) fn wish(&mut self) {
        match &mut self.wish {
            Wish::None => self.control = Some(Control::Ask),
            Wish::Waiting(_) => {
                let text = "A model is writing a goal. You can go on here or in the chat.";
                self.notice = Some(text.into());
            }
            Wish::Failed(why) => {
                self.notice = Some(mem::take(why));
                self.wish = Wish::None;
            }
            Wish::Written(written) => {
                written.is_seen = true;
                self.control = Some(Control::Look(0));
            }
        }
    }

    /// The question is on its way, or the chat had to be fetched first.
    pub fn asked(&mut self, request: Option<RequestId>) {
        match request {
            Some(request) => self.wish = Wish::Waiting(request),
            None => {
                let text =
                    "Hermes had put this chat away and fetches it now. In a moment, press D again.";
                self.notice = Some(text.into());
            }
        }
    }

    /// How a question ended. Gives back what the chat should have, because it is not the goal that
    /// this draft waits for.
    pub fn answered(&mut self, request: RequestId, cell: SideCell) -> Option<SideCell> {
        if self.waits_for() != Some(request) {
            return Some(cell);
        }
        let why = match &cell.outcome {
            SideOutcome::Answered { text } => match goal::read(&clean_text(text, true)) {
                Some((goal, criteria)) => {
                    self.wish = Wish::Written(Written {
                        goal,
                        criteria,
                        is_seen: false,
                        is_taken: false,
                    });
                    return None;
                }
                None => format!("This came back instead, and is in the chat too: {text}"),
            },
            outcome => side_outcome_text(outcome).unwrap_or_default(),
        };
        let words: Vec<_> = why.split_whitespace().collect();
        self.wish = Wish::Failed(words.join(" "));
        Some(cell)
    }

    /// The answer took too long, or the connection was lost before the question was there.
    pub(in crate::swarm_charter) fn give_up(&mut self) {
        let text = "No answer came. If one still does, you find it in the chat.";
        self.wish = Wish::Failed(text.into());
    }

    /// Before the chat is sent: to whom, and what it costs.
    pub(super) fn offer(&self) -> List {
        let route = &self.session.route;
        let profile = &self.session.owner.profile;
        let prices = self.prices.as_ref();
        let price = prices.and_then(|all| all.price(profile, &route.provider, &route.model));
        let context = self.session.context;
        let price = price.zip(context);
        let price = price.and_then(|(price, tokens)| price.of(tokens, ANSWER_TOKENS));
        let price = match price {
            Some(dollars) if dollars < 0.01 => "Less than $0.01".into(),
            Some(dollars) => format!("About ${dollars:.2}"),
            None => "The price is not known".into(),
        };
        let size = context.map(|tokens| format!(" ({} tokens)", grouped(tokens)));
        let last = match self.wish {
            Wish::Written(_) => " What D shows now is gone then.",
            _ => "",
        };
        let text = format!(
            "{price}: {}, reads this chat{}. Hermes may take another model. You cannot stop it. Your draft changes only when you say so.{last}",
            route_text(route),
            size.unwrap_or_default(),
        );
        text_page("A goal by a model", vec![vec![line(text)]])
    }

    /// The goal that is not in the draft.
    pub(super) fn written(&self) -> Option<List> {
        let Wish::Written(written) = &self.wish else {
            return None;
        };
        let title = match written.is_taken {
            false => "Written by a model",
            true => "In your draft before",
        };
        let heading = |setting: Setting| line(setting.label());
        let mut goal = vec![heading(Setting::Goal)];
        goal.extend(written.goal.lines().map(line));
        let mut done = vec![heading(Setting::DoneMeans)];
        let criteria = (1..).zip(&written.criteria);
        done.extend(criteria.map(|(at, text)| Line {
            mark: format!("{at} "),
            ..line(text)
        }));
        Some(text_page(title, vec![goal, done]))
    }

    pub(super) fn ask_to_take(&self) -> &'static str {
        match self.wish {
            Wish::Written(Written { is_taken: true, .. }) => "Put this back into your draft?",
            _ => "Put this into your draft?",
        }
    }

    /// The two goals change places, so nothing is lost and the same key undoes it.
    pub(super) fn take(&mut self) {
        let Wish::Written(written) = &mut self.wish else {
            return;
        };
        let before = self.draft.goal.clone();
        self.draft
            .set_goal(&mem::replace(&mut written.goal, before));
        mem::swap(&mut self.draft.criteria, &mut written.criteria);
        written.is_taken = !written.is_taken;
        self.at = Spot::Row(Setting::Goal);
        self.notice = Some("Done. D has what was there before.".into());
    }
}

/// A page that is only to be read.
fn text_page(title: &str, parts: Vec<Vec<Line>>) -> List {
    let item = |lines| Item {
        lines,
        is_apart: true,
        ..Item::default()
    };
    List {
        title: title.into(),
        items: parts.into_iter().map(item).collect(),
        // None of them is.
        selected: Spot::Start,
    }
}
