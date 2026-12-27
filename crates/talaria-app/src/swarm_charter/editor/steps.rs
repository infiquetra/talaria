//! The models on the page of a role, step by step.

use talaria_workflow::swarm::charter::{
    MOST_ROUTES, MOST_STEPS,
    draft::{DraftRole, DraftRoute},
    rows::{Setting, judges, moves_up},
};

use super::{Editor, Item, Scope, Spot, line};

impl Editor {
    /// The step, and the place in it, of what is selected on the page of a role. A new model has
    /// the place after the last one.
    pub(super) fn place(&self) -> (usize, usize) {
        let ladder = &self.role().ladder;
        match self.page {
            Some(Spot::Model(at) | Spot::Effort(at)) => place_of(ladder, at).unwrap_or_default(),
            Some(Spot::Another(step)) => (step, ladder.get(step).map_or(0, Vec::len)),
            Some(Spot::Stronger) => (ladder.len(), 0),
            _ => (0, 0),
        }
    }

    pub(super) fn models(&self) -> Vec<Item> {
        let DraftRole { ladder, .. } = self.role();
        let is_new = ladder.iter().all(Vec::is_empty);
        let none = [vec![DraftRoute::default()]];
        let ladder = if is_new { &none } else { &ladder[..] };
        let add = |spot, text: &str| Item {
            spot: Some(spot),
            lines: vec![line(text)],
            ..Item::default()
        };
        let mut items = Vec::new();
        let mut at = 0;
        for (step, routes) in ladder.iter().enumerate() {
            if ladder.len() > 1 {
                items.push(Item {
                    lines: vec![line(format!("Step {}", step + 1))],
                    is_apart: step > 0,
                    ..Item::default()
                });
            }
            for (place, route) in routes.iter().enumerate() {
                let label = if place == 0 { "Model" } else { "or" };
                items.extend(self.model(at, label, route, routes.len() > 1));
                at += 1;
            }
            if !is_new && routes.len() < MOST_ROUTES {
                items.push(add(
                    Spot::Another(step),
                    match ladder.len() {
                        1 => "+ Add a model",
                        _ => "+ Add a model to this step",
                    },
                ));
            }
        }
        if self.role_name() == Setting::Workers {
            if !is_new && ladder.len() < MOST_STEPS {
                items.push(add(Spot::Stronger, "+ Add a stronger step"));
            }
            items.extend(moves_up(&self.draft).map(|text| Item {
                lines: vec![line(text)],
                is_apart: true,
                ..Item::default()
            }));
        }
        if self.role_name() == Setting::Verifier {
            items.extend(judges(&self.draft).map(|text| Item {
                lines: vec![line(text)],
                is_apart: true,
                ..Item::default()
            }));
        }
        items
    }

    fn model(
        &self,
        at: usize,
        label: &'static str,
        route: &DraftRoute,
        has_more: bool,
    ) -> [Item; 2] {
        let is_set = !route.model.is_empty() && !route.provider.is_empty();
        // With several, the swarm passes over this one.
        let refused = self.gateway.refuses(route).filter(|_| has_more);
        let refused = refused.map(|why| format!(" · {why}")).unwrap_or_default();
        let model = Item {
            spot: Some(Spot::Model(at)),
            label,
            lines: if is_set {
                vec![
                    line(&route.model),
                    line(format!("on {}{refused}", route.provider)),
                ]
            } else {
                vec![line("not set")]
            },
            ..Item::default()
        };
        let effort = Item {
            spot: Some(Spot::Effort(at)),
            label: "Effort",
            lines: vec![line(self.efforts(route))],
            ..Item::default()
        };
        [model, effort]
    }

    /// To an earlier or a later place, which can be in another step.
    pub(super) fn move_model(&mut self, at: usize, is_up: bool) {
        let ladder = &mut self.role_mut().ladder;
        let Some((step, place)) = place_of(ladder, at) else {
            return;
        };
        let next = |now: usize| {
            if is_up {
                Some(now + 1)
            } else {
                now.checked_sub(1)
            }
        };
        if let Some(to) = next(place).filter(|to| *to < ladder[step].len()) {
            ladder[step].swap(place, to);
            self.page = next(at).map(Spot::Model);
        } else if let Some(to) = next(step).filter(|to| *to < ladder.len()) {
            // It stays between the same two models.
            let route = ladder[step].remove(place);
            let place = if is_up { 0 } else { ladder[to].len() };
            ladder[to].insert(place, route);
            ladder.retain(|routes| !routes.is_empty());
        }
    }

    pub(super) fn remove_model(&mut self, at: usize) {
        let ladder = &mut self.role_mut().ladder;
        if let Some((step, place)) = place_of(ladder, at) {
            ladder[step].remove(place);
            ladder.retain(|routes| !routes.is_empty());
        }
        self.drop_an_empty_verifier();
        self.page = Some(Spot::Model(at.saturating_sub(1)));
    }

    /// Where a chosen model can go. Only the first step is there in both roles.
    pub(super) fn scopes(&self) -> Vec<Scope> {
        let scope = |label, reach: String| Scope { label, reach };
        let (step, _) = self.place();
        if self.role_name() == Setting::Verifier {
            return vec![scope("This role", "1 role".into())];
        }
        let below = step.checked_sub(1);
        let Some(below) = below.and_then(|below| self.role().ladder.get(below)?.first()) else {
            return vec![
                scope("This role", "1 role".into()),
                scope("Both roles", "2 roles".into()),
            ];
        };
        let price = self
            .price(below)
            .map(|price| format!(" · step {step} costs {price}"));
        let price = price.unwrap_or_default();
        vec![scope("This step", format!("step {}{price}", step + 1))]
    }

    pub(super) fn price(&self, route: &DraftRoute) -> Option<String> {
        let profile = &self.session.owner.profile;
        let price = self
            .prices
            .as_ref()?
            .price(profile, &route.provider, &route.model)?;
        Some(price.text()).filter(|text| text != "unknown")
    }
}

/// The step of the model that has so many before it in the whole ladder, and its place there.
fn place_of(ladder: &[Vec<DraftRoute>], at: usize) -> Option<(usize, usize)> {
    let steps = ladder.iter().enumerate();
    let mut places =
        steps.flat_map(|(step, routes)| (0..routes.len()).map(move |place| (step, place)));
    places.nth(at)
}
