//! Reading a stored transcript from its newest page back: the one of a delegated child through its
//! attached parent, or the one of a session itself.

use hermes_contract::schemas::{Order, StoredTranscriptParams, StoredTranscriptResult};
pub use hermes_contract::schemas::{RowKind, StoredTranscriptRow};

/// One open transcript. Only this view holds page contents, never the finished-child ring.
pub struct Transcript {
    parent: String,
    child: Option<String>,
    rows: Vec<StoredTranscriptRow>,
    cursor: Option<String>,
    pending: Option<u64>,
    revision: Option<u64>,
    notice: Option<&'static str>,
}

impl Transcript {
    pub fn new(session: &str, child: &str) -> Self {
        Self {
            child: Some(child.into()),
            ..Self::of_session(session)
        }
    }

    /// The transcript of an attached session itself.
    pub fn of_session(session: &str) -> Self {
        Self {
            parent: session.into(),
            child: None,
            rows: Vec::new(),
            cursor: None,
            pending: None,
            revision: None,
            notice: None,
        }
    }

    pub fn child(&self) -> &str {
        self.child.as_deref().unwrap_or_default()
    }

    /// The rows of the last page, oldest first, for a reader that keeps them itself.
    pub fn take_rows(&mut self) -> Vec<StoredTranscriptRow> {
        let mut rows = std::mem::take(&mut self.rows);
        rows.reverse();
        rows
    }

    /// Read from the newest page again.
    pub fn start_over(&mut self) {
        self.rows.clear();
        self.cursor = None;
        self.pending = None;
        self.revision = None;
        self.notice = None;
    }

    /// No reply is waited for any more. The same page can be asked for again.
    pub fn forget_request(&mut self) {
        self.pending = None;
    }

    /// The reply to `serial` didn't come. What is there stays, and the page can be asked for again.
    pub fn interrupted(&mut self, serial: u64) -> bool {
        let is_waited_for = self.pending == Some(serial);
        if is_waited_for {
            self.pending = None;
        }
        is_waited_for
    }

    /// Index zero is the newest row. Loading older pages leaves every existing index stable.
    pub fn rows(&self) -> &[StoredTranscriptRow] {
        &self.rows
    }

    /// The first page or reset that owns the current row indices.
    pub fn revision(&self) -> Option<u64> {
        self.revision
    }

    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }
    pub fn has_older(&self) -> bool {
        self.cursor.is_some()
    }
    pub fn notice(&self) -> Option<&'static str> {
        self.notice
    }

    /// The caller assigns a fresh request number, even when reopening the same child.
    pub fn request(&mut self, serial: u64) -> Option<StoredTranscriptParams> {
        if self.loading() || self.notice.is_some() || (self.revision.is_some() && !self.has_older())
        {
            return None;
        }
        self.pending = Some(serial);
        Some(StoredTranscriptParams {
            session_id: self.parent.clone(),
            subagent_id: self.child.clone(),
            profile: None,
            order: Order::Latest,
            limit: 100,
            cursor: self.cursor.clone(),
            inline_images: false,
        })
    }

    pub fn accept(&mut self, serial: u64, page: StoredTranscriptResult) -> bool {
        if self.pending != Some(serial)
            || page.session_id != self.parent
            || page.subagent_id != self.child
        {
            return false;
        }
        if page.available == Some(false) {
            return self.failed(serial, "Hermes has no stored transcript for this sub-agent");
        }
        self.pending = None;
        // A reset already contains the replacement first page. A second read would repeat it.
        if page.reset || self.revision.is_none() {
            self.rows.clear();
            self.revision = Some(serial);
        }
        // Hermes sends even a latest-order page in chronological display order.
        self.rows.extend(page.rows.into_iter().rev());
        self.cursor = page.next_cursor;
        true
    }

    pub fn failed(&mut self, serial: u64, notice: &'static str) -> bool {
        if self.pending != Some(serial) {
            return false;
        }
        self.pending = None;
        self.rows.clear();
        self.cursor = None;
        self.notice = Some(notice);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page(ids: &[i64], next: Option<&str>, reset: bool) -> StoredTranscriptResult {
        let rows: Vec<_> = ids
            .iter()
            .map(|id| {
                json!({
                    "row_kind":"message", "role":"assistant", "text":id.to_string(), "row_id":id
                })
            })
            .collect();
        serde_json::from_value(json!({
            "session_id":"parent", "subagent_id":"child", "available":true,
            "rows":rows, "next_cursor":next, "reset":reset
        }))
        .unwrap()
    }

    fn ids(view: &Transcript) -> Vec<i64> {
        view.rows().iter().map(|r| r.row_id.unwrap()).collect()
    }

    #[test]
    fn latest_walks_back_one_page_at_a_time_and_stops_at_the_end() {
        let mut view = Transcript::new("parent", "child");
        let first = view.request(1).expect("first read");
        assert_eq!(first.session_id, "parent");
        assert_eq!(first.subagent_id.as_deref(), Some("child"));
        assert_eq!(first.order, Order::Latest);
        assert_eq!(first.limit, 100);
        assert!(!first.inline_images);
        assert_eq!(first.cursor, None);
        assert!(view.request(2).is_none(), "one outstanding read");
        assert!(view.accept(1, page(&[3, 4], Some("older"), true)));
        assert_eq!(view.request(3).unwrap().cursor.as_deref(), Some("older"));
        assert!(view.accept(3, page(&[1, 2], None, false)));
        assert_eq!(ids(&view), [4, 3, 2, 1]);
        assert!(view.request(4).is_none());
    }

    #[test]
    fn reset_replaces_the_old_window_and_rejects_duplicate_or_misdirected_replies() {
        let mut view = Transcript::new("parent", "child");
        view.request(1).unwrap();
        assert!(view.accept(1, page(&[3, 4], Some("old"), true)));
        view.request(2).unwrap();
        let reset = page(&[4, 5], Some("new"), true);
        assert!(view.accept(2, reset.clone()));
        assert!(!view.accept(2, reset));
        assert_eq!(view.request(3).unwrap().cursor.as_deref(), Some("new"));
        assert!(!view.accept(2, page(&[0], None, true)));
        let mut other = page(&[1], None, false);
        other.subagent_id = Some("different child".into());
        assert!(!view.accept(3, other.clone()));
        other.session_id = "different parent".into();
        other.subagent_id = Some("child".into());
        assert!(!view.accept(3, other));
        assert_eq!(ids(&view), [5, 4]);
        assert!(view.accept(3, page(&[2, 3], None, false)));
        assert_eq!(ids(&view), [5, 4, 3, 2]);
    }

    #[test]
    fn unavailable_discards_the_previous_page_and_its_cursor() {
        let mut view = Transcript::new("parent", "child");
        view.request(1).unwrap();
        view.accept(1, page(&[1], Some("old"), true));
        view.request(2).unwrap();
        let mut unavailable = page(&[], None, true);
        unavailable.available = Some(false);
        assert!(view.accept(2, unavailable));
        assert_eq!(
            view.notice(),
            Some("Hermes has no stored transcript for this sub-agent")
        );
        assert!(view.rows().is_empty());
        assert!(view.request(3).is_none());
    }
}
