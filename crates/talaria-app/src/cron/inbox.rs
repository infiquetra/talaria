//! The Inbox of finished runs: `inbox.list` and `inbox.read`.

use std::time::Duration;

use hermes_client::{CallError, CallOptions, Client};
use hermes_contract::{
    methods::canonical::{inbox_list, inbox_read},
    schemas::{InboxListParams, InboxReadParams},
};
use talaria_core::cron::{InboxFailure, InboxItem, InboxReply};

use super::{classify_call, hide_secrets};

/// The most that Hermes gives, and as many as it counts.
const LIMIT: i64 = 200;
const OPTIONS: CallOptions = CallOptions {
    timeout: Some(Duration::from_secs(15)),
};

pub(super) async fn list(client: &Client) -> Result<InboxReply, InboxFailure> {
    let params = InboxListParams {
        limit: LIMIT,
        profile: None,
    };
    let reply = client
        .call_with::<inbox_list::Marker>(params, OPTIONS)
        .await
        .map_err(|error| failure(&error))?;
    let item = |item: hermes_contract::schemas::InboxItem| InboxItem {
        session_id: item.session_id,
        job_id: hide_secrets(&item.job_id),
        job_name: hide_secrets(&item.job_name),
        delivered_at: item.delivered_at,
        preview: hide_secrets(&item.preview),
        unread: item.unread,
        running: item.running,
    };
    Ok(InboxReply {
        items: reply.items.into_iter().map(item).collect(),
        unread_count: u64::try_from(reply.unread_count).unwrap_or(0),
    })
}

pub(super) async fn mark(
    client: &Client,
    session_id: &str,
    read: bool,
) -> Result<(), InboxFailure> {
    let params = InboxReadParams {
        session_id: session_id.to_owned(),
        read,
        profile: None,
    };
    client
        .call_with::<inbox_read::Marker>(params, OPTIONS)
        .await
        .map(|_| ())
        .map_err(|error| failure(&error))
}

/// Several refusals share one code. The reason beside it tells them apart.
fn failure(error: &CallError) -> InboxFailure {
    match error {
        CallError::Rpc(rpc) if rpc.code == -32601 => InboxFailure::NoMethod,
        CallError::Rpc(rpc) if rpc.reason.as_deref() == Some("not_found") => InboxFailure::NotFound,
        error => InboxFailure::Call(classify_call(error)),
    }
}
