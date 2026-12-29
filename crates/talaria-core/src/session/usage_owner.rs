//! Whose figures a session shows: those of the provider its turns run on, and of no other.
//!
//! A usage reading names a provider, and so does `session.info`. They differ while another
//! provider answers in place of the session's own, for one turn or as a fallback, and after a
//! model switch until the first reading of the new one. The plan's allowance and the average
//! length of a call then belong to somebody else, so they are not kept.
//!
//! The two names are not always spelled alike. A reading has the kind of the connection, which is
//! `custom` for every endpoint a person added, and `session.info` has the name of that endpoint,
//! with or without `custom:` in front. For such a reading the model has to be the session's too.
//!
//! A snapshot has the allowance as well, and Hermes takes it from the signed-in Nous account when
//! no agent of the session is loaded, whatever provider the session uses. The snapshot does not
//! say which of the two it is. Only a loaded agent has measured calls, so without that figure the
//! allowance is kept for a session on Nous alone.

use serde_json::Value;

use super::Usage;

/// The kind of connection Hermes names for every endpoint a person added.
const CUSTOM: &str = "custom";
/// The one provider whose allowance a snapshot can have without a loaded agent.
const NOUS: &str = "nous";

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct UsageOwner {
    /// The session's provider, as `session.info` or the snapshot names it.
    provider: Option<String>,
    /// The session's model, from the same place.
    model: Option<String>,
    /// The provider of the last whole reading.
    reading: Option<String>,
    /// A whole reading was the session's own since its provider was named.
    confirmed: bool,
    /// The last reading was another provider's, or the session's provider has just changed: what
    /// a turn's end repeats of it is not taken either.
    foreign: bool,
}

/// `text` when it says something.
fn named(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|text| !text.is_empty())
}

/// The name of an endpoint without the kind of its connection.
fn bare(provider: &str) -> &str {
    provider
        .split_once(':')
        .filter(|(kind, name)| kind.eq_ignore_ascii_case(CUSTOM) && !name.is_empty())
        .map_or(provider, |(_, name)| name)
}

fn same(left: &str, right: &str) -> bool {
    bare(left).eq_ignore_ascii_case(bare(right))
}

/// Hermes picks the provider when the turn starts, so this name says nothing about it.
fn is_open(provider: &str) -> bool {
    provider.eq_ignore_ascii_case("auto")
}

impl UsageOwner {
    /// The owner of a new state, whose `usage` was filled from the snapshot.
    pub(crate) fn from_snapshot(
        usage: &mut Usage,
        provider: Option<String>,
        model: Option<String>,
    ) -> Self {
        let measured = usage.avg_latency_s.is_some();
        if !measured
            && provider
                .as_deref()
                .is_some_and(|provider| !provider.trim().eq_ignore_ascii_case(NOUS))
        {
            usage.plan_gauge = None;
        }
        Self {
            provider: named(provider.as_deref()).map(str::to_owned),
            model: named(model.as_deref()).map(str::to_owned),
            confirmed: measured,
            ..Self::default()
        }
    }

    /// Whether a reading of `provider` and `model` counts calls of the session's provider.
    fn owns(&self, provider: &str, model: Option<&str>) -> bool {
        let Some(own) = self.provider.as_deref().filter(|own| !is_open(own)) else {
            return true;
        };
        if same(own, provider) {
            return true;
        }
        provider.eq_ignore_ascii_case(CUSTOM)
            && self
                .model
                .as_deref()
                .zip(model)
                .is_none_or(|(own, model)| own == model)
    }

    /// `session.info` was applied. When the session moved to another provider, forget what the
    /// old one left: its allowance, the length of its calls and its cache.
    pub(crate) fn session_info(&mut self, usage: &mut Usage, payload: &Value) {
        if let Some(model) = named(payload["model"].as_str()) {
            self.model = Some(model.to_owned());
        }
        let Some(provider) = named(payload["provider"].as_str()) else {
            return;
        };
        let old = self.provider.replace(provider.to_owned());
        let old = old.as_deref().filter(|old| !is_open(old));
        if is_open(provider) || old.is_some_and(|old| same(old, provider)) {
            return;
        }
        // Before the first turn Hermes can name the provider by another word than after it, or
        // not at all. The reading that is already there then says who answered.
        let fits = self
            .reading
            .as_deref()
            .map(|reading| self.owns(reading, usage.model.as_deref()));
        let moved = match (old, fits) {
            (_, Some(false)) => true,
            (None, _) => false,
            (Some(_), Some(true)) => self.confirmed,
            (Some(_), None) => true,
        };
        if moved {
            forget_provider(usage);
            usage.cache_read = None;
            usage.cache_write = None;
            usage.cache_hit_pct = None;
            self.reading = None;
        }
        self.confirmed = !moved && self.reading.is_some();
        self.foreign = moved;
    }

    /// `session.usage` was merged into `usage`. Only a whole reading, one with the nested view,
    /// says whose it is; a frame without a provider is taken for the session's.
    pub(crate) fn reading(&mut self, usage: &mut Usage, payload: &Value) {
        if payload["usage"].is_object() {
            let provider = named(payload["provider"].as_str());
            let model = named(payload["model"].as_str());
            self.foreign = provider.is_some_and(|provider| !self.owns(provider, model));
            self.confirmed |= !self.foreign;
            self.reading = provider.map(str::to_owned);
        }
        self.turn_ended(usage);
    }

    /// `message.complete` was merged into `usage`. It repeats the last reading without saying
    /// whose it is.
    pub(crate) fn turn_ended(&self, usage: &mut Usage) {
        if self.foreign {
            forget_provider(usage);
        }
    }
}

/// Clear what only the provider that answered can say.
fn forget_provider(usage: &mut Usage) {
    usage.plan_gauge = None;
    usage.avg_latency_s = None;
}
