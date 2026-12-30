//! Reading the group chats of Hermes over the side connection. It only reads.

use std::future::Future;
use std::time::Duration;

use hermes_contract::schemas::{
    GroupsListAllResult, GroupsListParams, GroupsListResult, GroupsLogParams, GroupsStateParams,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use talaria_core::rooms::{Failure, LogAnswer, RoomKey, RoomList, StateAnswer};

use crate::foreign_sessions::Link;
use crate::side_connection::{CallFailure, SideScope};

const TIMEOUT: Duration = Duration::from_secs(15);
/// The rooms of one page of a list. Hermes sends no more at once.
const ROOMS: i64 = 200;
/// A list with more pages than this does not come to an end.
const PAGES: usize = 100;
const NO_METHOD: i64 = -32601;

/// The calls that this needs. The connection behind it is opened again when it is gone.
pub(crate) trait Hermes: Sync {
    /// What can be reached.
    fn scope(&self) -> impl Future<Output = Result<SideScope, String>> + Send;
    /// The profile in front.
    fn own(&self) -> &str;
    fn ask(
        &self,
        profile: &str,
        method: &'static str,
        params: Value,
    ) -> impl Future<Output = Result<Value, CallFailure>> + Send;
}

/// Hermes over the side connection.
pub(crate) struct Gateway {
    link: Link,
}

impl Gateway {
    pub(crate) fn new(link: Link) -> Self {
        Self { link }
    }
}

impl Hermes for Gateway {
    async fn scope(&self) -> Result<SideScope, String> {
        self.link.scope().await
    }

    fn own(&self) -> &str {
        &self.link.profile
    }

    async fn ask(
        &self,
        profile: &str,
        method: &'static str,
        params: Value,
    ) -> Result<Value, CallFailure> {
        match self.link.caller(profile).await {
            Ok(caller) => caller.call(method, params, TIMEOUT).await,
            Err(why) => Err(CallFailure::NotConnected(why)),
        }
    }
}

fn failure(failure: CallFailure) -> Failure {
    match failure {
        CallFailure::Refused {
            code: NO_METHOD, ..
        } => Failure::NoMethod,
        CallFailure::Refused {
            message, reason, ..
        } => Failure::Refused {
            said: reason.unwrap_or(message),
        },
        CallFailure::TooLarge => Failure::Unreadable,
        CallFailure::Dropped => Failure::Lost,
        CallFailure::TimedOut => Failure::TimedOut,
        CallFailure::NotConnected(why) => Failure::NotConnected(why),
    }
}

async fn ask<T: DeserializeOwned>(
    hermes: &impl Hermes,
    profile: &str,
    method: &'static str,
    params: impl Serialize,
) -> Result<T, Failure> {
    let params = serde_json::to_value(params).map_err(|_| Failure::Unreadable)?;
    let answer = hermes.ask(profile, method, params).await;
    serde_json::from_value(answer.map_err(failure)?).map_err(|_| Failure::Unreadable)
}

/// The rooms of all profiles. Hermes gives them in one list, or else each profile is asked.
pub(crate) async fn list(hermes: &impl Hermes) -> Result<RoomList, Failure> {
    let scope = hermes.scope().await.map_err(Failure::NotConnected)?;
    let profiles = match scope {
        SideScope::Host { profiles } => profiles,
        SideScope::ProfileOnly { profile, .. } => {
            let mut list = RoomList::default();
            of_profile(hermes, &profile, &mut list).await?;
            list.only = Some(profile);
            return Ok(list);
        }
    };
    match of_all(hermes).await {
        Ok(list) => return Ok(list),
        Err(Failure::NoMethod) => {}
        Err(Failure::Refused { said }) if said == "permission_denied" => {}
        Err(failure) => return Err(failure),
    }
    let mut list = RoomList::default();
    let mut first = None;
    for profile in &profiles {
        if let Err(failure) = of_profile(hermes, profile, &mut list).await {
            if matches!(failure, Failure::Lost | Failure::NotConnected(_)) {
                return Err(failure);
            }
            list.unread.push(profile.clone());
            first.get_or_insert(failure);
        }
    }
    match first {
        // It is the same for each of them.
        Some(failure) if list.unread.len() == profiles.len() => Err(failure),
        _ => Ok(list),
    }
}

async fn of_all(hermes: &impl Hermes) -> Result<RoomList, Failure> {
    let mut list = RoomList::default();
    let mut offset = 0;
    for _ in 0..PAGES {
        let params = page(offset);
        let answer: GroupsListAllResult =
            ask(hermes, hermes.own(), "groups.list_all", params).await?;
        list.add_listed(&answer.rooms);
        for profile in answer.unread_profiles.unwrap_or_default() {
            if !list.unread.contains(&profile) {
                list.unread.push(profile);
            }
        }
        match answer.next_offset {
            Some(next) if next > offset => offset = next,
            _ => break,
        }
    }
    Ok(list)
}

async fn of_profile(
    hermes: &impl Hermes,
    profile: &str,
    list: &mut RoomList,
) -> Result<(), Failure> {
    let mut offset = 0;
    for _ in 0..PAGES {
        let answer: GroupsListResult = ask(hermes, profile, "groups.list", page(offset)).await?;
        list.add(profile, &answer.rooms);
        match answer.next_offset {
            Some(next) if next > offset => offset = next,
            _ => break,
        }
    }
    Ok(())
}

fn page(offset: i64) -> GroupsListParams {
    GroupsListParams {
        include_disbanded: None,
        limit: Some(ROOMS),
        offset: Some(offset),
        profile: None,
    }
}

pub(crate) async fn state(
    hermes: &impl Hermes,
    key: &RoomKey,
    with_disbanded: bool,
) -> StateAnswer {
    let params = GroupsStateParams {
        include_disbanded: with_disbanded.then_some(true),
        profile: None,
        room_id: key.room_id.clone(),
    };
    ask(hermes, &key.profile, "groups.state", params).await
}

pub(crate) async fn log(hermes: &impl Hermes, key: &RoomKey, since: u64, limit: u64) -> LogAnswer {
    let number = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
    let params = GroupsLogParams {
        include_disbanded: None,
        limit: Some(number(limit)),
        profile: None,
        room_id: key.room_id.clone(),
        since_seq: Some(number(since)),
    };
    ask(hermes, &key.profile, "groups.log", params).await
}

#[cfg(test)]
mod tests;
