//! The person lets a role use one more model while the swarm works. The charter that was approved is
//! on the board and in the journal as it was, and what is added stands beside it.

use super::*;
use crate::swarm::added::{models, revision};

impl Swarm {
    /// The models that the person added, in that order.
    pub fn additions(&self) -> impl Iterator<Item = &Addition> {
        let taken = self.additions.iter().filter(|(_, is_taken)| *is_taken);
        taken.map(|(addition, _)| addition)
    }

    /// Why this route cannot be used now, as far as the swarm knows, and until when.
    pub(crate) fn why_closed(&self, route: &Route) -> Option<(String, Option<i64>)> {
        let (why, until_ms) = self.closures.why(route)?;
        Some((crate::swarm::route::because(why).to_owned(), until_ms))
    }

    /// Whether the role of this turn has other models by now than the one that it started on.
    pub fn has_others(&self, session: u32) -> bool {
        let turn = self.running.get(&session);
        turn.is_some_and(|(seat, _)| self.routes_for(*seat).len() > 1)
    }

    /// Why this swarm takes no model at all any more.
    pub fn why_no_model(&self) -> Option<String> {
        if self.closed {
            return Some("the swarm is over".into());
        }
        (self.ending.is_some()).then(|| "the swarm is ending".into())
    }

    pub fn why_no_addition(&self, addition: &Addition) -> Option<String> {
        if let Some(why) = self.why_no_model() {
            return Some(why);
        }
        if let Some(why) = addition.why_not(&self.charter) {
            return Some(why);
        }
        let approved = revision(&self.charter, self.limits().as_ref(), addition);
        (approved != addition.revision).then(|| {
            let mut now = models(&self.charter, addition);
            if let Some(limits) = self.limits() {
                now.push_str(&format!(", and the limits are {}", limits.words()));
            }
            format!("the charter is not the one that you saw any more: {now}")
        })
    }

    /// The person adds a model. The role can go on with it at once, if it has waited for one.
    pub fn added(&mut self, addition: Addition) -> Vec<Action> {
        let is_known = |(known, _): &(Addition, bool)| known.id == addition.id;
        if self.additions.iter().any(is_known) || self.closed {
            return Vec::new();
        }
        let refused = self.why_no_addition(&addition);
        let is_taken = refused.is_none();
        self.additions.push((addition.clone(), is_taken));
        let step = addition.place();
        if is_taken {
            self.charter.add(&addition);
        }
        let mut actions = vec![post(YOU, Post::Addition { addition, refused })];
        if is_taken {
            // The question was about the models before. If this one is closed as well, another
            // question follows.
            let is_about_it = self.shut.contains(&step);
            let is_it = |ask: &mut Asked| is_about_it && ask.cause == AttentionCause::NoRoute;
            if let Some(ask) = self.asking.take_if(is_it) {
                actions.push(post(RUNNER, Post::Withdrawn { key: ask.key }));
            }
            self.go_on(&mut actions);
        }
        actions
    }

    /// The models that the person added, for the end of the swarm.
    pub(super) fn added_models(&self) -> Vec<Value> {
        let named = self.additions().map(|addition| {
            let mut named = json!({
                "by": YOU,
                "at_ms": addition.at_ms,
                "role": addition.role,
                "step": addition.step,
                "model": addition.model,
                "provider": addition.provider,
                "effort": addition.effort,
            });
            if let Some(price) = &addition.price {
                named["price"] = json!(price);
            }
            named
        });
        named.collect()
    }
}
