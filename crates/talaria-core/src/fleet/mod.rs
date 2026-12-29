//! Fleet registry: rows, the needs-you queue, and the pure reducer.
//!
//! No clock, no input or output, and no terminal library.

pub mod acp;
mod cost;
mod external;
pub mod herdr;
mod queue;
mod registry;
mod row;
mod subscribed;

pub use crate::attention::{AlertKind, NeedSummary};
pub use crate::directory::rows::RowKey;
pub use cost::{ListedCost, listed_costs};
pub use external::{ExternalNeed, ExternalOption, ExternalSession, FleetBackend};
pub use queue::{Accept, NeedDetail, NeedId, NeedItem, NeedSlot, ParkedAnswer, ParkedCall};
pub use registry::{
    CallError, FleetCounts, FleetEffect, FleetInput, FleetRegistry, PolledApproval, ProfileStatus,
    update,
};
pub use row::{
    FleetRow, LiveItem, LiveStatus, Outcome, PickerFields, REDACTED, RosterRow, RowContext,
    RowState, RunRow, SubagentCounts, SubagentRoster, home_relative, reply_excerpt,
};
pub use subscribed::{SubscribedNeed, SubscribedTurn, SubscribedView};
