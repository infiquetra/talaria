//! The person lets a role of the swarm of a run use one more model.

use super::{
    files,
    notes::{NoteError, Taken, Wanted, is_over, open_latest},
    runs,
    services::{self, RunnerServices},
};
use crate::{
    engine::Effort,
    journal::{self, JournalError, JournalReader, Record, RunDir, wishes},
    progress::{RunProgress, model_field::Short},
    schedule::COOLDOWN,
    staffing::{Availability, PriceBook, Roster, StaffingTable, talaria_home, unusable},
    swarm::{
        added::{Addition, ListedPrice, NewModel, Terms, models, price_words, question, revision},
        charter::{Charter, Route, Who},
        limits::Limits,
        route::{because, same_model, utc},
        state::Swarm,
    },
};
use std::{path::Path, sync::Arc, time::Duration};
use time::OffsetDateTime;

/// How often Hermes is asked before a model is refused because nobody seems to be signed in. While
/// it opens a session, it says that for a moment of providers that work.
const ASKS: usize = 4;
const BETWEEN_ASKS: Duration = Duration::from_millis(500);

/// One more model that nobody has approved yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelOffer {
    /// What was wanted.
    pub new: NewModel,
    pub addition: Addition,
    /// The question, and then what it means, a line for each thing.
    pub lines: Vec<String>,
}

/// One more model that is in the folder of its run.
#[derive(Clone, Debug)]
pub struct ModelLeft(Wanted);

/// A model that Hermes offers, for somebody who chooses one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownModel {
    pub model: String,
    pub provider: String,
    /// The levels that it can be asked for.
    pub efforts: Vec<Effort>,
    /// What it costs, if a price is listed.
    pub price: Option<String>,
}

impl ModelOffer {
    /// Names all of it for whoever approves.
    pub fn revision(&self) -> &str {
        &self.addition.revision
    }
}

/// The swarm of a run, for somebody who wants to give it a model.
struct Open {
    dir: RunDir,
    swarm: u32,
    rules: Swarm,
    progress: RunProgress,
    /// The providers that failed on a usage limit within the last minute, with the time at which
    /// the runner goes on with them.
    paused: Vec<(String, i64)>,
}

fn refused(why: impl Into<String>) -> NoteError {
    NoteError::Refused(why.into())
}

fn nothing(why: impl std::fmt::Display) -> NoteError {
    refused(format!("Nothing is added: {why}."))
}

/// The runner does not ask a provider again for so long after its limit was reached.
fn paused(
    dir: &RunDir,
    progress: &RunProgress,
    now_ms: i64,
) -> Result<Vec<(String, i64)>, NoteError> {
    let (records, _) = JournalReader::read_from(&dir.path().join("journal.jsonl"), 0)?;
    let limited = records.iter().rev().filter_map(|line| {
        let Record::TurnSettled {
            key, result_meta, ..
        } = &line.record
        else {
            return None;
        };
        let until = line.at_ms.saturating_add(COOLDOWN.as_millis() as i64);
        let reason = result_meta["failure_reason"].as_str()?;
        let is_limit = matches!(reason, "rate_limit" | "upstream_rate_limit");
        let provider = progress.agent(key)?.provider.clone()?;
        (is_limit && until > now_ms).then_some((provider, until))
    });
    Ok(limited.collect())
}

fn open(run_dir: &Path, now_ms: i64) -> Result<Open, NoteError> {
    let (dir, board, progress) = open_latest(run_dir)?;
    if let Some(ended) = &board.ended {
        let mut why = String::from("The swarm is over, and it does not open again.");
        if ended.is_out_of_turns() {
            why.push(' ');
            why.push_str(&board.after_the_last_turn());
        }
        return Err(refused(why));
    }
    if is_over(&progress) {
        return Err(refused("The run is over."));
    }
    let (records, _) = JournalReader::read_from(&dir.path().join("journal.jsonl"), 0)?;
    let rules = journal::rules_to_be(dir.path(), &records)?;
    let Some((swarm, rules)) = rules.filter(|(number, _)| *number == board.number) else {
        return Err(refused("The run has no swarm."));
    };
    if let Some(why) = rules.why_no_model() {
        return Err(nothing(why));
    }
    let paused = paused(&dir, &progress, now_ms)?;
    Ok(Open {
        dir,
        swarm,
        rules,
        progress,
        paused,
    })
}

/// Read the run off the threads that everything else runs on.
async fn opened(run_dir: &Path, now: OffsetDateTime) -> Result<Open, NoteError> {
    let run_dir = run_dir.to_owned();
    let now_ms = in_ms(now);
    let read = tokio::task::spawn_blocking(move || open(&run_dir, now_ms));
    read.await
        .unwrap_or_else(|_| Err(refused("The run could not be read.")))
}

fn in_ms(at: OffsetDateTime) -> i64 {
    (at.unix_timestamp_nanos() / 1_000_000) as i64
}

/// What Hermes says of this model now. It is asked again before a model is refused for a sign-in.
async fn looked_up(
    services: &RunnerServices,
    profile: &str,
    new: &NewModel,
) -> Result<Arc<Roster>, NoteError> {
    let mut asked = 0;
    loop {
        asked += 1;
        let roster = services.rosters.refresh(profile, true).await;
        let roster = roster.map_err(|error| {
            nothing(format!(
                "Hermes did not say which models there are ({error})"
            ))
        })?;
        let now = services.clock.now();
        let is_there = |what: &Availability| {
            !matches!(what, Availability::Missing | Availability::Unauthenticated)
        };
        if asked == ASKS || is_there(&roster.availability(&new.provider, &new.model, now)) {
            return Ok(roster);
        }
        tokio::time::sleep(BETWEEN_ASKS).await;
    }
}

/// How many agents of a provider may work at once: what the staffing table says now, or what it said
/// when the run started, whichever is less.
fn most_at_once(dir: &RunDir, provider: &str) -> Result<Option<u32>, NoteError> {
    let home = talaria_home().unwrap_or_else(runs::configuration_dir);
    let table = StaffingTable::load_limits(&StaffingTable::default_path(&home), false);
    let table = table.map_err(nothing)?;
    let now = table.providers.get(provider).map(|its| its.max_in_flight);
    let then = &dir.manifest().roster["limits"]["providers"][provider];
    let then = then.as_u64().and_then(|most| most.try_into().ok());
    Ok(now.into_iter().chain(then).min())
}

/// The tier of this step that stands for the model already.
fn tier_of<'a>(open: &'a Open, addition: &Addition) -> Option<&'a str> {
    let tiers = &open.dir.manifest().roster["tiers"];
    let routes = open.rules.charter().roles.of(addition.place()).iter();
    let mut names = routes.filter_map(|route| match route {
        Route::Tier(name) => Some(name.as_str()),
        Route::Full { .. } => None,
    });
    let is_it = |name: &&str| {
        let tier = &tiers[*name];
        let known = (tier["model"].as_str(), tier["provider"].as_str());
        let (Some(model), Some(provider)) = known else {
            return false;
        };
        same_model((model, provider), (&addition.model, &addition.provider))
    };
    names.find(is_it)
}

/// Why the model could not start right now, and until when.
fn closed(
    open: &Open,
    addition: &Addition,
    now: &Availability,
    now_ms: i64,
) -> Option<(String, Option<String>)> {
    let limit = || because("rate_limit").to_owned();
    if let Availability::Limited { until, .. } = now {
        return Some((limit(), until.map(in_ms).and_then(utc)));
    }
    let known = open.rules.why_closed(&addition.route());
    let known = known.filter(|(_, until)| until.is_none_or(|until| until > now_ms));
    if let Some((why, until)) = known {
        return Some((why, until.and_then(utc)));
    }
    let mut paused = open.paused.iter();
    let (_, until) = paused.find(|(provider, _)| *provider == addition.provider)?;
    Some((
        "its provider reached a usage limit a moment ago".into(),
        utc(*until),
    ))
}

async fn offered(
    services: &RunnerServices,
    run_dir: &Path,
    new: &NewModel,
) -> Result<(Open, ModelOffer), NoteError> {
    let open = opened(run_dir, services.clock.now()).await?;
    let charter = open.rules.charter();
    // What the charter does not take needs no answer of Hermes.
    let addition = new.for_charter(charter, None, None).map_err(nothing)?;
    if let Some(why) = addition.why_not(charter) {
        return Err(nothing(why));
    }
    if let Some(tier) = tier_of(&open, &addition) {
        return Err(nothing(format!(
            "the {} can use {} on {} already, as the tier {tier}",
            addition.whose(charter),
            new.model,
            new.provider
        )));
    }
    let profile = open.dir.manifest().profile.clone();
    let roster = looked_up(services, &profile, new).await?;
    let now = services.clock.now();
    let (model, provider) = (new.model.as_str(), new.provider.as_str());
    let can = roster.availability(provider, model, now);
    if let Some(why) = unusable(&can) {
        return Err(nothing(format!(
            "{model} on {provider} cannot be used ({why})"
        )));
    }
    // A configuration that cannot be read says nothing plainly.
    let roster = match services.config.effective(&profile).await {
        Ok(config) => Roster::clone(&roster).with_config(&config),
        Err(_) => Roster::clone(&roster),
    };
    let misfits = roster.misfits((provider, model), new.effort);
    if !misfits.is_empty() {
        return Err(nothing(misfits.join(", and ")));
    }
    let price = roster.price(provider, model).and_then(ListedPrice::new);
    let most = most_at_once(&open.dir, provider)?;
    let addition = new.for_charter(charter, price, most).map_err(nothing)?;
    let limits = open.rules.limits();
    let addition = Addition {
        revision: revision(charter, limits.as_ref(), &addition),
        ..addition
    };
    let added = open.rules.additions();
    let prices = PriceBook::from_snapshot(&open.dir.manifest().roster);
    let prices = added.fold(prices, |prices, added| prices.with(added));
    let lines = question(
        &addition,
        &Terms {
            charter,
            prices: &prices,
            limits,
            used: open.progress.run().tokens,
            closed: closed(&open, &addition, &can, in_ms(now)),
        },
    );
    let new = new.clone();
    Ok((
        open,
        ModelOffer {
            new,
            addition,
            lines,
        },
    ))
}

/// What it would mean to let a role of the swarm of this run use this model.
pub async fn offer_model(
    services: &RunnerServices,
    run_dir: &Path,
    new: &NewModel,
) -> Result<ModelOffer, NoteError> {
    offered(services, run_dir, new)
        .await
        .map(|(_, offer)| offer)
}

/// The state that a person did not see when they said yes.
fn changed(charter: &Charter, limits: Option<Limits>, addition: &Addition) -> String {
    let mut now = models(charter, addition);
    if let Some(limits) = limits {
        now.push_str(&format!(", the limits are {}", limits.words()));
    }
    if let Some(most) = addition.provider_at_once {
        let provider = &addition.provider;
        now.push_str(&format!(", {provider} takes {most} at once"));
    }
    match addition.price_words() {
        Some(price) => now.push_str(&format!(", and {} costs {price}", addition.model)),
        None => now.push_str(&format!(", and no price is listed for {}", addition.model)),
    }
    format!("The charter is not the one that you saw any more: {now}. Nothing was added.")
}

/// Let a role use this model, as it was approved with this revision. All of it is looked up again,
/// so what has changed since the question is not approved.
pub async fn add_model(
    services: &RunnerServices,
    run_dir: &Path,
    new: &NewModel,
    approved: &str,
) -> Result<ModelLeft, NoteError> {
    let (open, offer) = offered(services, run_dir, new).await?;
    if offer.revision() != approved {
        let limits = open.rules.limits();
        return Err(refused(changed(
            open.rules.charter(),
            limits,
            &offer.addition,
        )));
    }
    let Open { dir, swarm, .. } = open;
    let left = wishes::add(dir.path(), swarm, &offer.addition, files::now_ms());
    Ok(ModelLeft(Wanted {
        id: left.map_err(NoteError::Unusable)?.id,
        run_dir: dir.path().to_owned(),
        swarm,
    }))
}

/// The models that Hermes offers the profile of this run now.
pub async fn list_models(
    services: &RunnerServices,
    run_dir: &Path,
) -> Result<Vec<KnownModel>, NoteError> {
    let profile = RunDir::open(run_dir)?.manifest().profile.clone();
    let roster = services.rosters.refresh(&profile, true).await;
    let roster = roster.map_err(|error| {
        refused(format!(
            "Hermes did not say which models there are ({error})."
        ))
    })?;
    let now = services.clock.now();
    let models = roster.providers().iter().flat_map(|provider| {
        let named = provider.models.iter().map(|model| (model, &provider.slug));
        named.filter(|(model, slug)| unusable(&roster.availability(slug, model, now)).is_none())
    });
    Ok(models
        .map(|(model, provider)| KnownModel {
            model: model.clone(),
            provider: provider.clone(),
            efforts: roster.efforts(provider, model),
            price: price_words(roster.price(provider, model)),
        })
        .collect())
}

/// Whose only model is at this provider, which is closed now, for the start of a sentence.
pub fn closed_role(run_dir: &Path, provider: &str) -> Option<String> {
    let (dir, board, _) = open_latest(run_dir).ok()?;
    let charter = board.charter.as_ref().filter(|_| board.ended.is_none())?;
    let tiers = &dir.manifest().roster["tiers"];
    let is_there = |route: &Route| match route {
        Route::Tier(name) => tiers[name.as_str()]["provider"] == provider,
        Route::Full { provider: its, .. } => its == provider,
    };
    let steps = [Who::Worker, Who::Coordinator, Who::Verifier];
    let mut steps = steps.into_iter().flat_map(|role| {
        let ladder = charter.roles.role(role).map(|role| &role.ladder);
        let steps = ladder.into_iter().flatten().enumerate();
        steps.map(move |(at, routes)| (Short { role, step: at + 1 }, routes))
    });
    let (short, _) = steps.find(|(_, routes)| matches!(&routes[..], [only] if is_there(only)))?;
    Some(short.words(charter))
}

/// What asks Hermes for the profile of this run, without a runner of its own.
pub fn services_for(run_dir: &Path) -> Result<RunnerServices, NoteError> {
    let profile = RunDir::open(run_dir)?.manifest().profile.clone();
    services::production(None, &profile).map_err(refused)
}

impl ModelLeft {
    pub fn id(&self) -> &str {
        &self.0.id
    }

    /// Wait for at most `bound` until the swarm has it.
    pub fn wait(&self, bound: Duration) -> Result<Taken, JournalError> {
        self.0.wait(bound)
    }
}
