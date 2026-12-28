//! Which route of a role a turn starts on. A route is closed by what Hermes said about a turn that
//! failed on it, by its code and never by its words, and opens again at the time Hermes gave.
//!
//! It reads no clock: the time is the one recorded with the last turn that ended.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{charter::Route, files::Changed};

/// The code for a route that cannot even be started, such as one that nobody is signed in to.
pub(crate) const NOT_USABLE: &str = "not_usable";
/// Why a role goes back to a route that is better placed in its list.
pub(crate) const OPEN_AGAIN: &str = "open_again";

/// Why a piece goes on with a stronger model without a word of the coordinator.
pub(crate) const CHECK_FAILED: &str = "check_failed";

/// Why it goes on with other models because the person moved it.
pub(crate) const BY_THE_PERSON: &str = "moved";

/// Why a try ended although nothing was wrong with it: the final turn needs what is left.
pub(crate) const OUT_OF_BUDGET: &str = "out_of_budget";

/// What is known of a turn that ended, besides its outcome. It is recorded with that end, so a
/// resume chooses the same routes again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TurnEnd {
    /// When it ended, in milliseconds since 1970, by the clock that every end is recorded with.
    pub at_ms: i64,
    /// Hermes' code for the failure, or one of Talaria's for a turn that never started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    /// When the limit ends, if anybody said so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<i64>,
    /// No model worked on it, so it is no turn.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unpaid: bool,
    /// It only waited for its route and was taken back. So it has not failed there.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub given_back: bool,
    /// It ended in an earlier execution, and only now the swarm hears of it. This is not recorded:
    /// what follows from it is.
    #[serde(skip)]
    pub earlier: bool,
    /// The branch of its folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The model Hermes used, when the role does not list it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outside: Option<Used>,
    /// What differs in its folder from the start, for a turn that may change files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed: Option<Changed>,
    /// Where the work is that a worker had not committed when it was done.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_branch: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Used {
    pub model: String,
    pub provider: String,
}

/// Whether a role lists a model that Hermes goes on with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Listed {
    Yes,
    /// It lists one of this name, and the provider may be the same by another name.
    Perhaps,
    No,
}

impl Used {
    /// `routes` are models with their providers. `is_known` says that the gateway lists the provider
    /// by its name here: Hermes takes several names for some.
    pub(crate) fn listed_in<'a>(
        &self,
        routes: impl IntoIterator<Item = (&'a str, &'a str)>,
        is_known: bool,
    ) -> Listed {
        let mut listed = Listed::No;
        for (model, provider) in routes {
            if same_model((model, provider), (&self.model, &self.provider)) {
                return Listed::Yes;
            }
            if !is_known && same_model((model, ""), (&self.model, "")) {
                listed = Listed::Perhaps;
            }
        }
        listed
    }
}

/// Where a turn goes from its route.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Move {
    /// To another route of the same step.
    Sideways,
    /// To a higher step of the ladder.
    Up,
    /// To a lower one, which only the person can want.
    Down,
    /// A move that a later version writes.
    #[serde(other)]
    Unknown,
}

/// How much a failure closes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Closes {
    /// The model, until the limit ends.
    Limited,
    /// Everything of the provider, until somebody puts it right or Hermes' time for it is over.
    Provider,
    /// The model, until somebody puts it right.
    Model,
    /// Nothing. Only the piece that failed goes on elsewhere.
    Nothing,
}

/// Whether a turn failed because of its route, so that it says nothing about the work.
pub(crate) fn is_the_routes_fault(failure: Option<&str>) -> bool {
    failure.is_some_and(|failure| closes(failure).is_some())
}

/// Whether such a failure closes the model for a while, so that the same one need not be asked.
pub(crate) fn closes_the_model(failure: Option<&str>) -> bool {
    let closes = failure.and_then(closes);
    closes.is_some_and(|closes| !matches!(closes, Closes::Nothing))
}

/// `None` for a failure that another route would not help with.
fn closes(failure: &str) -> Option<Closes> {
    Some(match failure {
        "rate_limit" | "upstream_rate_limit" => Closes::Limited,
        "billing"
        | "auth"
        | "auth_permanent"
        | "region_blocked"
        | "upstream_blocked"
        | "provider_policy_blocked"
        | "invalid_provider" => Closes::Provider,
        "model_not_found" | "model_entitlement" | NOT_USABLE => Closes::Model,
        "overloaded" | "server_error" | "timeout" => Closes::Nothing,
        _ => return None,
    })
}

/// Why a turn left its route, in words that fit after "because".
pub fn because(reason: &str) -> &str {
    match reason {
        "rate_limit" | "upstream_rate_limit" => "its usage limit is reached",
        "billing" => "its provider is out of credit",
        "auth" | "auth_permanent" => "its sign-in does not work",
        "region_blocked" | "upstream_blocked" | "provider_policy_blocked" => {
            "its provider refuses the request"
        }
        "model_not_found" | "model_entitlement" | "invalid_provider" => "the account cannot use it",
        NOT_USABLE => "it cannot be used now",
        "overloaded" => "its provider is overloaded",
        "server_error" => "its provider had an error",
        "timeout" => "its provider did not answer in time",
        OPEN_AGAIN => "the first choice is open again",
        CHECK_FAILED => "the check failed twice with its work",
        BY_THE_PERSON => "you moved it",
        OUT_OF_BUDGET => "only the part of the budget for the final answer was left",
        other => other,
    }
}

#[derive(Clone, Debug)]
struct Closed {
    route: Route,
    /// Every model of the provider is closed.
    provider: bool,
    /// The queue said so itself, so it is no use to try whether the limit is over.
    queued: bool,
    reason: String,
    until_ms: Option<i64>,
}

impl Closed {
    fn has_unknown_end(&self) -> bool {
        self.until_ms.is_none() && !self.queued && self.is_limit()
    }
    fn is_limit(&self) -> bool {
        closes(&self.reason) == Some(Closes::Limited)
    }
}

/// The routes that are closed now.
#[derive(Clone, Debug, Default)]
pub(super) struct Closures {
    closed: Vec<Closed>,
    now_ms: i64,
}

/// Where work goes from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// On the route at this place in the role's list.
    Start(usize),
    /// A limit ends within minutes, and the work starts then.
    Soon,
    /// Every route is closed for longer than that.
    Shut,
    /// The work failed on what is open.
    Nowhere,
}

/// A limit that ends within this time is waited for without a word to anybody.
const SOON_MS: i64 = 5 * 60_000;

/// A time for a person. Whoever reads a board may be anywhere, so it names its zone.
pub(crate) fn utc(at_ms: i64) -> Option<String> {
    let at = time::OffsetDateTime::from_unix_timestamp(at_ms.div_euclid(1_000)).ok()?;
    Some(format!(
        "{} {:02}:{:02} UTC",
        at.date(),
        at.hour(),
        at.minute()
    ))
}

impl Closures {
    /// A turn ended at this time. If the clock was wrong for a while, the next turn puts it right.
    pub fn now(&mut self, at_ms: i64) {
        self.now_ms = at_ms;
    }

    /// A turn failed on this route. Whether another route could do better.
    pub fn failed(&mut self, route: &Route, end: &TurnEnd) -> bool {
        let failure = end.failure.as_deref().unwrap_or_default();
        let Some(closes) = closes(failure) else {
            return false;
        };
        if closes != Closes::Nothing {
            let known = self.closed.iter().find(|closed| closed.route == *route);
            let known = known.filter(|closed| self.is_closed(closed));
            let is_limit = closes == Closes::Limited;
            // A limit says nothing about a sign-in or an account, and lifts neither.
            if is_limit && known.is_some_and(|known| !known.is_limit()) {
                return true;
            }
            let known = known.filter(|_| is_limit);
            // One that looks over when it is told comes from a clock that is wrong. It holds for a
            // moment all the same, so that nothing runs against it again and again.
            let hold = if end.given_back { 1_000 } else { 60_000 };
            let said = end.until_ms.map(|until| match until > self.now_ms {
                true => until,
                false => self.now_ms.saturating_add(hold),
            });
            let queued = end.given_back || known.is_some_and(|known| known.queued);
            let until_ms = match (known.map(|closed| closed.until_ms), said) {
                (Some(known), None) => known,
                // The queue only knows how long it waits. What Hermes said counts for longer.
                (Some(known), Some(until)) if end.given_back => known.map(|k| k.max(until)),
                (_, until) => until,
            };
            self.closed.retain(|closed| closed.route != *route);
            self.closed.push(Closed {
                route: route.clone(),
                provider: closes == Closes::Provider,
                queued,
                reason: failure.into(),
                until_ms,
            });
        }
        true
    }

    fn closed(&self, route: &Route) -> Option<&Closed> {
        let covers = |closed: &&Closed| match (&closed.route, route) {
            (
                Route::Full {
                    model, provider, ..
                },
                Route::Full {
                    model: other,
                    provider: its,
                    ..
                },
            ) => provider == its && (closed.provider || model == other),
            (one, other) => one == other,
        };
        // Of several reasons the one that holds longest counts.
        let holds = |closed: &&Closed| closed.until_ms.unwrap_or(i64::MAX);
        let closed = self.closed.iter().filter(|closed| self.is_closed(closed));
        closed.filter(covers).max_by_key(holds)
    }

    /// A limit that ended in the past keeps nobody.
    fn is_closed(&self, closed: &Closed) -> bool {
        closed.until_ms.is_none_or(|until| until > self.now_ms)
    }

    /// Why a route is closed, and until when if that is known.
    pub fn why(&self, route: &Route) -> Option<(&str, Option<i64>)> {
        let closed = self.closed(route)?;
        Some((&closed.reason, closed.until_ms))
    }

    /// Whether work that failed like this has to stay away from the route although it may be open.
    /// A limit whose end is known, and what a person puts right, are over when the route opens.
    pub fn outlasts(&self, route: &Route, failure: &str) -> bool {
        let mut closed = self.closed.iter().filter(|closed| closed.route == *route);
        match closes(failure) {
            Some(Closes::Limited) => closed.any(Closed::has_unknown_end),
            Some(Closes::Provider | Closes::Model) => false,
            Some(Closes::Nothing) | None => true,
        }
    }

    /// Where work starts or goes on: on the first open route. `failed` has the routes on which it
    /// failed although they are open, or where nobody knows whether they are. A role with one route
    /// starts there whatever is known of it.
    pub fn next(&self, routes: &[Route], failed: &[usize]) -> Next {
        if routes.len() < 2 {
            return Next::Start(0);
        }
        let mut left = (0..routes.len()).filter(|at| !failed.contains(at));
        // Where the end of a limit is unknown it may be over. If the queue knows better, it says so.
        let may_be_open =
            |at: &usize| (self.closed(&routes[*at])).is_none_or(Closed::has_unknown_end);
        let is_open = |at: &usize| self.closed(&routes[*at]).is_none();
        let start = left.clone().find(is_open);
        if let Some(at) = start.or_else(|| left.clone().find(may_be_open)) {
            return Next::Start(at);
        }
        let soon = self.now_ms.saturating_add(SOON_MS);
        let ends_soon = |route| self.opens_at([route]).is_some_and(|until| until <= soon);
        match self.any_open(routes) {
            _ if left.any(|at| ends_soon(&routes[at])) => Next::Soon,
            true => Next::Nowhere,
            // What it failed on may work again by then.
            false if routes.iter().any(ends_soon) => Next::Soon,
            false => Next::Shut,
        }
    }

    /// When the first of these routes opens that are closed now, if that is known.
    pub fn opens_at<'a>(&self, routes: impl IntoIterator<Item = &'a Route>) -> Option<i64> {
        let ends = routes.into_iter().filter_map(|r| self.closed(r)?.until_ms);
        ends.min()
    }

    pub fn any_open<'a>(&self, routes: impl IntoIterator<Item = &'a Route>) -> bool {
        (routes.into_iter()).any(|route| self.closed(route).is_none())
    }

    /// Why none of these is open, in words, and when the first opens if that is known.
    pub fn shut<'a>(
        &self,
        routes: impl IntoIterator<Item = &'a Route> + Clone,
    ) -> (String, Option<i64>) {
        let closed = routes.clone().into_iter();
        let closed = closed.filter_map(|r| Some((r, self.closed(r)?)));
        let words = closed.map(|(route, closed)| {
            let until = closed.until_ms.and_then(utc);
            let until = until.map_or(String::new(), |at| format!(", until {at}"));
            format!("{}: {}{until}", route.named(), because(&closed.reason))
        });
        let words: Vec<_> = words.collect();
        (words.join("; "), self.opens_at(routes))
    }

    /// It is this time by now.
    pub fn passed(&mut self, at_ms: i64) {
        self.now_ms = self.now_ms.max(at_ms);
    }

    /// The person wants all of them tried again.
    pub fn open_all(&mut self) {
        self.closed.clear();
    }

    /// The run was resumed. What only a person can put right may be right now.
    pub fn resumed(&mut self) {
        self.closed.retain(|closed| closed.until_ms.is_some());
    }
    pub fn wait_for_a_person(&self) -> bool {
        self.closed.iter().any(|closed| closed.until_ms.is_none())
    }
}

/// Whether both name the same model of the same provider. Hermes writes some models in the form
/// that the provider wants: without the vendor in front, or with hyphens for dots.
pub(crate) fn same_model(a: (&str, &str), b: (&str, &str)) -> bool {
    let model = |name: &str| {
        let bare = name.rsplit('/').next().unwrap_or(name);
        bare.trim().to_lowercase().replace('.', "-")
    };
    let provider = |name: &str| {
        let name = name.trim().to_lowercase();
        name.strip_prefix("custom:").unwrap_or(&name).to_owned()
    };
    let (one, other) = (provider(a.1), provider(b.1));
    // Hermes can call a provider that a person added only `custom`, and then nothing tells which.
    let same_provider = one == other || one == "custom" || other == "custom";
    model(a.0) == model(b.0) && same_provider
}

/// The models that Hermes itself goes on with when one fails, by its effective configuration.
pub fn hermes_fallbacks(config: &Value) -> Vec<Used> {
    let entries = ["fallback_providers", "fallback_model"]
        .into_iter()
        .flat_map(|key| match &config[key] {
            Value::Array(entries) => entries.iter().collect(),
            one => vec![one],
        });
    let mut found: Vec<Used> = Vec::new();
    for entry in entries {
        let text = |key: &str| entry[key].as_str().map(str::trim).filter(|t| !t.is_empty());
        if let (Some(model), Some(provider)) = (text("model"), text("provider")) {
            let used = Used {
                model: model.into(),
                provider: provider.into(),
            };
            if !found.contains(&used) {
                found.push(used);
            }
        }
    }
    found
}
