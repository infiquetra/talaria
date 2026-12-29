//! What Hermes says plainly that a model cannot do. What it does not say is never held against one.

use serde_json::Value;

use super::Roster;
use crate::engine::Effort;

const OVERRIDES: &str = "model_overrides";

/// The levels that a row of `model.options` leaves to a model. `None` when it says nothing.
pub(super) fn efforts(capabilities: &Value) -> Option<Vec<Effort>> {
    if capabilities["reasoning"] == false {
        return Some(Vec::new());
    }
    let named = capabilities["reasoning_efforts"].as_array();
    let named: Vec<Effort> = named
        .into_iter()
        .flatten()
        .filter_map(|level| Effort::parse(level.as_str()?))
        .collect();
    let always_thinks = capabilities["can_disable_reasoning"] == false;
    if named.is_empty() && !always_thinks {
        return None;
    }
    let is_there = |level: &Effort| match level {
        Effort::None => !always_thinks,
        level => named.is_empty() || named.contains(level),
    };
    Some(Effort::ALL.into_iter().filter(is_there).collect())
}

/// What Hermes sends for a level that a model does not have: the next weaker one, or the weakest.
/// It never switches the thinking off for that.
fn instead(levels: &[Effort], wanted: Effort) -> Option<Effort> {
    let mut thinks = levels.iter().filter(|level| **level != Effort::None);
    let weakest = thinks.clone().next();
    let weaker = thinks.rfind(|level| (**level as u8) < wanted as u8);
    weaker.or(weakest).copied()
}

/// Whether the configuration of Hermes marks a model as one without tools. Hermes looks for the name
/// as it is, and then without regard to the case.
fn has_no_tools(overrides: &Value, provider: &str, model: &str) -> bool {
    fn entry<'a>(entries: &'a Value, name: &str) -> Option<&'a Value> {
        let entries = entries.as_object()?;
        let same = |(key, _): &(&String, &Value)| key.eq_ignore_ascii_case(name);
        entries
            .get(name)
            .or_else(|| entries.iter().find(same).map(|(_, entry)| entry))
    }
    let models = entry(overrides, provider);
    let marks = models.and_then(|models| entry(models, model));
    marks.is_some_and(|marks| marks["supports_tools"] == false)
}

impl Roster {
    /// The levels that a model can be asked for: all of them, unless Hermes says that some are not
    /// there. Only `none` is left for one that never thinks.
    pub fn efforts(&self, provider: &str, model: &str) -> Vec<Effort> {
        match self.known_efforts(provider, model) {
            None => Effort::ALL.into(),
            Some([]) => vec![Effort::None],
            Some(levels) => levels.into(),
        }
    }

    /// The same with what the effective configuration of Hermes says of its models.
    #[must_use]
    pub fn with_config(mut self, config: &Value) -> Self {
        self.overrides = config[OVERRIDES].clone();
        self
    }

    /// What a role of a swarm needs and this model does not have, a sentence for each.
    pub fn misfits(&self, (provider, model): (&str, &str), effort: Effort) -> Vec<String> {
        let name = format!("{model} on {provider}");
        let mut found = Vec::new();
        if has_no_tools(&self.overrides, provider, model) {
            found.push(format!("{name} is marked as having no tools"));
        }
        let wanted = effort.word();
        match self.known_efforts(provider, model) {
            Some([]) if effort != Effort::None => {
                found.push(format!("{name} takes no effort; Hermes sends none"));
            }
            Some(levels) if !levels.is_empty() && !levels.contains(&effort) => {
                found.push(match instead(levels, effort) {
                    Some(sent) if effort != Effort::None => {
                        format!(
                            "{name} has no effort {wanted}; Hermes sends {}",
                            sent.word()
                        )
                    }
                    _ => format!("{name} has no effort {wanted}"),
                });
            }
            _ => {}
        }
        found
    }

    /// The same for several, each sentence once.
    pub(crate) fn all_misfits<'a>(
        &self,
        routes: impl Iterator<Item = ((&'a str, &'a str), Effort)>,
    ) -> Vec<String> {
        let mut said: Vec<String> = Vec::new();
        for text in routes.flat_map(|(route, effort)| self.misfits(route, effort)) {
            if !said.contains(&text) {
                said.push(text);
            }
        }
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use time::OffsetDateTime;

    fn roster(capabilities: Value) -> Roster {
        let options = json!({"model": "m", "provider": "p", "providers": [{
            "slug": "p", "name": "P", "authenticated": true, "models": ["m", "other"],
            "capabilities": {"m": capabilities},
        }]});
        Roster::from_model_options(&options, "work", OffsetDateTime::UNIX_EPOCH).unwrap()
    }

    #[test]
    fn only_what_hermes_says_plainly_counts() {
        let says = |capabilities, effort| roster(capabilities).misfits(("p", "m"), effort);
        let listed = json!({"reasoning": true, "reasoning_efforts": ["low", "medium"]});
        for (capabilities, effort, wanted) in [
            (
                json!({"fast": false, "reasoning": true}),
                Effort::Ultra,
                None,
            ),
            (json!(null), Effort::Ultra, None),
            (listed.clone(), Effort::Low, None),
            (listed.clone(), Effort::None, None),
            (
                listed.clone(),
                Effort::Xhigh,
                Some("m on p has no effort xhigh; Hermes sends medium"),
            ),
            (
                listed,
                Effort::Minimal,
                Some("m on p has no effort minimal; Hermes sends low"),
            ),
            (json!({"reasoning": false}), Effort::None, None),
            (
                json!({"reasoning": false}),
                Effort::High,
                Some("m on p takes no effort; Hermes sends none"),
            ),
            (
                json!({"reasoning": true, "can_disable_reasoning": false}),
                Effort::None,
                Some("m on p has no effort none"),
            ),
        ] {
            let found = says(capabilities, effort);
            assert_eq!(found.first().map(String::as_str), wanted, "{effort:?}");
        }
        let levels = roster(json!({"reasoning": false}));
        assert_eq!(levels.efforts("p", "m"), [Effort::None]);
        assert_eq!(levels.efforts("p", "other"), Effort::ALL);
    }

    #[test]
    fn a_model_without_tools_is_named_by_the_configuration() {
        let roster = roster(json!({"reasoning": true}));
        let config = json!({"model_overrides": {"P": {
            "M": {"supports_tools": false}, "other": {"supports_tools": true},
        }}});
        assert!(roster.misfits(("p", "m"), Effort::Low).is_empty());
        let roster = roster.with_config(&config);
        let says = |model| roster.misfits(("p", model), Effort::Low);
        assert_eq!(says("m"), ["m on p is marked as having no tools"]);
        assert!(says("other").is_empty());
    }
}
