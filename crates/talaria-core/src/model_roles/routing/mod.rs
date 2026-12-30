//! Which way gives a sub-agent its model: one route for all, named routes or profiles.

mod edits;
mod page;
mod review;
mod save;
mod types;

pub(super) use edits::{List, RoutingEdits, RowRef};
pub(super) use save::RoutingRun;
pub use types::{
    NAMED_ROUTES, ONE_ROUTE, PROFILE_ROUTES, RouteInFile, RouteList, RoutesInFile, RoutingPart,
    RoutingSave, RoutingView, StoredRoute, WayView,
};
