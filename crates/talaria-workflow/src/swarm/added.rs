//! The person lets a role of a running swarm use one more model.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    charter::{Charter, MOST_ROUTES, Role, Route, Step, Who},
    limits::{Extra, Limits, extra, grouped},
    route::{same_model, utc},
};
use crate::{
    engine::Effort,
    staffing::{Price, PriceBook, PriceValue, parse_price},
};

/// The longest name of a model or a provider.
const LONGEST_NAME: usize = 200;

/// One more model, as the person names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewModel {
    pub role: Who,
    /// From 1. It has to be named only where a role has more than one.
    pub step: Option<usize>,
    pub model: String,
    pub provider: String,
    pub effort: Effort,
}

/// Let this role use one more model, after those that its step has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Addition {
    /// Names the wish, so that the same one is not taken twice.
    pub id: String,
    pub role: Who,
    /// From 1.
    pub step: usize,
    pub model: String,
    pub provider: String,
    pub effort: Effort,
    /// When the person said yes, in milliseconds since 1970.
    pub at_ms: i64,
    /// What it cost by then. The prices that the run started with need not have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<ListedPrice>,
    /// How many agents of its provider may work at once, by the staffing table of that moment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_at_once: Option<u32>,
    /// What the person approved, by [`revision`].
    pub revision: String,
}

/// A price as Hermes writes it, for a million tokens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListedPrice {
    pub input: String,
    pub output: String,
}

impl ListedPrice {
    /// `None` for one that says nothing.
    pub fn new(price: &Price) -> Option<Self> {
        price.known().then(|| Self {
            input: price.input.wire(),
            output: price.output.wire(),
        })
    }

    pub fn price(&self) -> Price {
        Price {
            input: parse_price(&self.input),
            output: parse_price(&self.output),
            cache: PriceValue::Unknown,
        }
    }
}

impl Addition {
    pub(crate) fn place(&self) -> Step {
        Step {
            who: self.role,
            step: self.step.wrapping_sub(1),
        }
    }

    /// The addition in an event of the journal, which says more than that.
    pub(crate) fn in_event(event: &serde_json::Value) -> Option<Self> {
        #[derive(Deserialize)]
        struct Event {
            #[serde(flatten)]
            addition: Addition,
        }
        let event = serde_json::from_value::<Event>(event.clone()).ok()?;
        Some(event.addition)
    }

    /// What it cost when the person said yes.
    pub fn price_words(&self) -> Option<String> {
        price_words(self.price.as_ref().map(ListedPrice::price).as_ref())
    }

    /// When the person said yes, for somebody who may be anywhere.
    pub fn when(&self) -> String {
        utc(self.at_ms).unwrap_or_default()
    }

    pub fn route(&self) -> Route {
        Route::Full {
            model: self.model.clone(),
            provider: self.provider.clone(),
            effort: self.effort,
        }
    }

    /// Whose model it is, such as `workers on step 2`, in a charter that has several steps.
    pub fn whose(&self, charter: &Charter) -> String {
        let has_steps = charter.roles.role(self.role).is_some_and(has_steps);
        match has_steps {
            true => format!("{} on step {}", self.role.named(), self.step),
            false => self.role.named().into(),
        }
    }

    /// Why this charter cannot have it.
    pub fn why_not(&self, charter: &Charter) -> Option<String> {
        for (what, name) in [("model", &self.model), ("provider", &self.provider)] {
            if name.is_empty()
                || name.trim() != name
                || name.len() > LONGEST_NAME
                || name.chars().any(char::is_control)
            {
                return Some(format!("the {what} has no name that can be used"));
            }
        }
        let whom = self.role.named();
        let Some(role) = charter.roles.role(self.role) else {
            return Some(format!("the charter has no {whom}"));
        };
        let steps = role.ladder.len();
        let Some(routes) = self.step.checked_sub(1).and_then(|at| role.ladder.get(at)) else {
            return Some(match steps {
                1 => format!("the charter has only one step for the {whom}"),
                _ => format!("the charter has the steps 1 to {steps} for the {whom}"),
            });
        };
        let route = self.route();
        let is_same = |other: &&Route| match other {
            Route::Full {
                model, provider, ..
            } => same_model((model, provider), (&self.model, &self.provider)),
            Route::Tier(_) => false,
        };
        if let Some(known) = routes.iter().find(is_same) {
            return Some(format!(
                "the {} can use {} already",
                self.whose(charter),
                known.named()
            ));
        }
        let known = |routes: &Vec<Route>| routes.contains(&route);
        if let Some(at) = role.ladder.iter().position(known) {
            return Some(format!(
                "{} is on step {} already, and a step needs a model or an effort of its own",
                route.named(),
                at + 1
            ));
        }
        (routes.len() >= MOST_ROUTES).then(|| {
            format!(
                "there are {MOST_ROUTES} models for the {} already, and that is the most",
                self.whose(charter)
            )
        })
    }
}

fn has_steps(role: &Role) -> bool {
    role.ladder.len() > 1
}

/// The models that the step of this addition has now, for a sentence.
pub(crate) fn models(charter: &Charter, addition: &Addition) -> String {
    let routes = charter.roles.of(addition.place()).iter().map(Route::named);
    let routes = routes.collect::<Vec<_>>().join(", or ");
    format!("the {} can use {routes} now", addition.whose(charter))
}

impl NewModel {
    /// The addition that this is for a charter, still without an approval, or what has to be named
    /// first.
    pub fn for_charter(
        &self,
        charter: &Charter,
        price: Option<ListedPrice>,
        provider_at_once: Option<u32>,
    ) -> Result<Addition, String> {
        let steps = charter.roles.role(self.role).map_or(1, |r| r.ladder.len());
        let step = match self.step {
            Some(step) => step,
            None if steps > 1 => {
                return Err(format!(
                    "the {} have the steps 1 to {steps}, so say which one gets the model",
                    self.role.named()
                ));
            }
            None => 1,
        };
        Ok(Addition {
            id: String::new(),
            role: self.role,
            step,
            model: self.model.clone(),
            provider: self.provider.clone(),
            effort: self.effort,
            at_ms: 0,
            price,
            provider_at_once,
            revision: String::new(),
        })
    }
}

/// What a person approves with one more model: the whole charter, the limits that stay, and all that
/// the question says of the model. So nothing else can have changed when it is taken.
pub fn revision(charter: &Charter, limits: Option<&Limits>, addition: &Addition) -> String {
    let all = serde_json::json!({
        "charter": charter,
        "limits": limits,
        "add": {
            "role": addition.role,
            "step": addition.step,
            "model": addition.model,
            "provider": addition.provider,
            "effort": addition.effort,
            "price": addition.price,
            "provider_at_once": addition.provider_at_once,
        },
    });
    hex::encode(Sha256::digest(all.to_string().as_bytes()))
}

/// What a price is, for a sentence. `None` where none is listed.
pub(crate) fn price_words(price: Option<&Price>) -> Option<String> {
    let price = price.filter(|price| price.known())?;
    Some(match (&price.input, &price.output) {
        (PriceValue::Free, PriceValue::Free) => "free".into(),
        (input, output) => format!(
            "{} in and {} out for a million tokens",
            input.text(),
            output.text()
        ),
    })
}

/// The models with what they cost.
pub(super) fn with_prices<'a>(
    routes: impl IntoIterator<Item = &'a Route>,
    prices: &PriceBook,
) -> Vec<String> {
    let named = routes.into_iter().map(|route| {
        let price = match route {
            Route::Tier(_) => None,
            Route::Full {
                model, provider, ..
            } => prices.of(provider, model),
        };
        let price = price_words(price).unwrap_or_else(|| "no price is listed".into());
        format!("{} ({price})", route.named())
    });
    named.collect()
}

/// What the person has to know besides the model itself.
pub(crate) struct Terms<'a> {
    pub charter: &'a Charter,
    /// The prices of the run as it is.
    pub prices: &'a PriceBook,
    pub limits: Option<Limits>,
    /// The tokens that the run has used.
    pub used: u64,
    /// Why the model cannot be used right now, and until when if that is known.
    pub closed: Option<(String, Option<String>)>,
}

/// The question that comes before a role gets one more model: what is asked, and then what it means,
/// a line for each thing.
pub(crate) fn question(addition: &Addition, terms: &Terms) -> Vec<String> {
    let Terms {
        charter,
        prices,
        limits,
        ..
    } = terms;
    let route = addition.route().named();
    let role = charter.roles.role(addition.role);
    let steps = role.map_or(1, |role| role.ladder.len());
    let on = match steps {
        1 => String::new(),
        _ => format!(" on step {} of {steps}", addition.step),
    };
    let mut lines = vec![format!(
        "Let the {}{on} use {route}?",
        addition.role.named()
    )];
    let before = with_prices(charter.roles.of(addition.place()), prices);
    lines.push(format!(
        "It gets work only while no model before it is open: {}.",
        before.join(", ")
    ));
    lines.push(match addition.price_words().as_deref() {
        Some("free") => "It is listed as free.".into(),
        Some(price) => format!("It costs {price}."),
        None => "No price is listed for it, so what it costs is not known.".into(),
    });
    lines.extend(estimate(addition, terms));
    let at_once = match charter.at_once {
        1 => "one agent at a time".into(),
        n => format!("{n} agents at once"),
    };
    let mut stays = match limits {
        Some(limits) => format!("The limits stay: {}, with {at_once}.", limits.words()),
        None => format!("The limits stay as they are, with {at_once}."),
    };
    if limits.is_some_and(|limits| limits.usd.is_none()) {
        stays.push_str(" There is no limit of money.");
    }
    if let Some(most) = addition.provider_at_once {
        let agents = if most == 1 { "agent" } else { "agents" };
        stays.push_str(&format!(
            " At most {most} {agents} of {} work at once.",
            addition.provider
        ));
    }
    lines.push(stays);
    if let Some((why, until)) = &terms.closed {
        let until = until.as_ref();
        let until = until.map_or(String::new(), |until| format!(", until {until}"));
        lines.push(format!(
            "It cannot be used right now ({why}{until}). The swarm waits for it like for the others."
        ));
    }
    lines
}

/// What the tokens that are left can cost with the model and without it, at the highest price.
fn estimate(addition: &Addition, terms: &Terms) -> Option<String> {
    let limits = terms.limits.as_ref()?;
    let left = limits.tokens?.saturating_sub(terms.used);
    let mut after = terms.charter.clone();
    after.add(addition);
    let with = extra(&after, &terms.prices.with(addition), left);
    let without = extra(terms.charter, terms.prices, left);
    let cost = |extra: &Extra| match extra.about_usd {
        _ if !extra.unpriced.is_empty() => None,
        Some(usd) if usd > 0.0 => Some(format!("about {}", PriceValue::Usd(usd).text())),
        _ => Some("nothing".into()),
    };
    let tokens = format!("the {} tokens that are left", grouped(left));
    let without = cost(&without).unwrap_or_else(|| "that is not known either".into());
    let mut text = match cost(&with) {
        Some(with) => format!(
            "With it, {tokens} can cost {with} plus cache reads, at the highest price in the charter. Without it: {without}."
        ),
        None => format!(
            "What {tokens} can cost with it is not known, because no price is listed for {}. Without it: {without}.",
            with.unpriced.join(" or ")
        ),
    };
    if let Some(cap) = limits.usd {
        text.push_str(&format!(
            " The run stops at ${cap:.2}, as far as its costs are reported."
        ));
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn route(model: &str, provider: &str) -> Value {
        json!({"model": model, "provider": provider, "effort": "low"})
    }
    fn charter(ladder: Value) -> Charter {
        Charter::parse(&json!({
            "charter": {"goal": "Find it.", "criteria": ["It is named."]},
            "roles": {
                "coordinator": {"tools": ["file"], "ladder": [[route("lead", "a")]]},
                "worker": {"tools": ["file"], "ladder": ladder},
            },
        }))
        .unwrap()
    }
    fn new(model: &str, provider: &str, step: Option<usize>) -> NewModel {
        NewModel {
            role: Who::Worker,
            step,
            model: model.into(),
            provider: provider.into(),
            effort: Effort::High,
        }
    }
    fn prices() -> PriceBook {
        PriceBook::from_snapshot(&json!({"profile": "work", "prices": {
            "a": {"lead": {"input": "$1", "output": "$2"}, "one": {"input": "free", "output": "free"}},
        }}))
    }
    fn dear() -> Option<ListedPrice> {
        Some(ListedPrice {
            input: "$3".into(),
            output: "$15".into(),
        })
    }
    fn limits() -> Option<Limits> {
        Some(Limits {
            tokens: Some(1_000_000),
            usd: Some(5.0),
            turns: Some(60),
        })
    }

    #[test]
    fn a_charter_says_why_it_cannot_have_a_model() {
        let one = charter(json!([[route("one", "a")]]));
        let two = charter(json!([[route("one", "a")], [route("two", "b")]]));
        let full: Vec<_> = (0..MOST_ROUTES)
            .map(|n| route(&format!("m{n}"), "a"))
            .collect();
        let full = charter(json!([full]));
        let why = |charter: &Charter, model: NewModel| {
            let addition = model.for_charter(charter, None, None);
            addition.map_or_else(Some, |addition| addition.why_not(charter))
        };
        assert_eq!(why(&one, new("two", "b", None)), None);
        assert_eq!(why(&two, new("three", "b", Some(2))), None);
        // The effort alone makes no other model in the same step.
        for (charter, model, part) in [
            (
                &one,
                new("one", "a", None),
                "can use one on a, effort low already",
            ),
            (&one, new("two", "b", Some(2)), "only one step"),
            (&two, new("three", "b", None), "say which one"),
            (&two, new("three", "b", Some(3)), "the steps 1 to 2"),
            (&full, new("two", "b", None), "that is the most"),
            (&one, new("", "b", None), "the model has no name"),
            (&one, new("two", " b", None), "the provider has no name"),
            (&one, new("two\n", "b", None), "the model has no name"),
        ] {
            let why = why(charter, model).unwrap();
            assert!(why.contains(part), "{part}: {why}");
        }
        let verifier = NewModel {
            role: Who::Verifier,
            ..new("two", "b", None)
        };
        assert!(why(&one, verifier).unwrap().contains("no verifier"));
        let twice = NewModel {
            effort: Effort::Low,
            ..new("two", "b", Some(1))
        };
        assert!(why(&two, twice).unwrap().contains("on step 2 already"));
    }

    #[test]
    fn the_approval_names_all_that_was_shown() {
        let charter = charter(json!([[route("one", "a")]]));
        let addition = |price| {
            let new = new("two", "b", None);
            new.for_charter(&charter, price, Some(2)).unwrap()
        };
        let limits = limits();
        let shown = revision(&charter, limits.as_ref(), &addition(dear()));
        let mut later = addition(dear());
        (later.id, later.at_ms) = ("one".into(), 5);
        assert_eq!(shown, revision(&charter, limits.as_ref(), &later));
        assert_ne!(shown, revision(&charter, limits.as_ref(), &addition(None)));
        assert_ne!(shown, revision(&charter, None, &later));
        let mut with = charter.clone();
        with.add(&later);
        assert_ne!(shown, revision(&with, limits.as_ref(), &later));
        later.provider_at_once = None;
        assert_ne!(shown, revision(&charter, limits.as_ref(), &later));
    }

    #[test]
    fn the_question_says_what_it_costs_and_what_stays() {
        let charter = charter(json!([[route("one", "a")], [route("two", "b")]]));
        let (prices, limits) = (prices(), limits());
        let asks = |price, step, closed: Option<(String, Option<String>)>, limits| {
            let new = new("three", "c", Some(step));
            let addition = new.for_charter(&charter, price, Some(2)).unwrap();
            let terms = Terms {
                charter: &charter,
                prices: &prices,
                limits,
                used: 500_000,
                closed,
            };
            question(&addition, &terms)
        };
        let lines = asks(dear(), 1, None, limits);
        assert_eq!(
            lines[0],
            "Let the workers on step 1 of 2 use three on c, effort high?"
        );
        let text = lines.join("\n");
        for part in [
            "while no model before it is open: one on a, effort low (free).",
            "It costs $3.00 in and $15.00 out for a million tokens.",
            // `two` has no price, so nobody knows it with the new model either.
            "What the 500,000 tokens that are left can cost with it is not known, because no price is listed for two",
            "Without it: that is not known either.",
            "The run stops at $5.00",
            "The limits stay: 1,000,000 tokens, $5.00 and 60 turns, with 4 agents at once.",
            "At most 2 agents of c work at once.",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        for part in ["right now", "no limit of money"] {
            assert!(!text.contains(part), "{part}: {text}");
        }
        let until = Some("2026-12-28 14:05 UTC".to_owned());
        let closed = Some(("its usage limit is reached".to_owned(), until));
        let no_money = limits.map(|limits| Limits {
            usd: None,
            ..limits
        });
        let text = asks(None, 2, closed, no_money).join("\n");
        for part in [
            "two on b, effort low (no price is listed)",
            "No price is listed for it",
            "right now (its usage limit is reached, until 2026-12-28 14:05 UTC)",
            "with 4 agents at once. There is no limit of money. At most 2 agents of c",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }

    #[test]
    fn the_estimate_names_both_amounts() {
        let charter = charter(json!([[route("one", "a")]]));
        let prices = prices();
        let says = |price| {
            let addition = new("two", "b", None).for_charter(&charter, price, None);
            let terms = Terms {
                charter: &charter,
                prices: &prices,
                limits: limits(),
                used: 0,
                closed: None,
            };
            estimate(&addition.unwrap(), &terms).unwrap()
        };
        let text = says(dear());
        assert!(text.contains("can cost about $15.00 plus"), "{text}");
        assert!(text.contains("Without it: about $2.00."), "{text}");
        let text = says(None);
        assert!(
            text.contains("is not known, because no price is listed for two"),
            "{text}"
        );
        assert!(text.contains("Without it: about $2.00."), "{text}");
    }
}
