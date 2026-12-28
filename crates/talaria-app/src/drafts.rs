//! What the editors of drafts share: a text field, the model list, the effort of a model, the
//! checklist of tools, and the folder that keeps every saved revision. What a draft says, and
//! which rows it has, stays with its editor.

pub(crate) mod checklist;
pub(crate) mod effort;
pub(crate) mod folder;
pub(crate) mod limit;
pub(crate) mod route_picker;
pub(crate) mod routes;
pub(crate) mod text;

/// The largest draft file, and the largest text the external editor may return.
pub const MAX_BYTES: u64 = 1024 * 1024;

/// What a key did in an open control.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Answer<T> {
    /// It stays open.
    Open,
    Closed,
    /// This was chosen. The editor applies it and decides whether the control stays open.
    Chosen(T),
    /// Nothing was chosen, and this says why. It stays open.
    Refused(&'static str),
}
