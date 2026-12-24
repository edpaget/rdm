//! The line that says how far the plan repo is from its default remote, with
//! the controls that fetch, pull and push for a request that may.
//!
//! What it says comes with the call ([`rdm_host::adapter::sync`]), as of the
//! last fetch, and only from a server that lets requests sync. The controls
//! run `remote.fetch`, `remote.pull` and `remote.push` from the page, through
//! the server's `/ops` (`assets/sync.js`), and are hidden until that script
//! shows them. They name the remote the line does, so that what is pressed is
//! what was read.

use rdm_host::adapter::{AccessLevel, Sync, access, sync};

use crate::reads::Reads;

/// What `_sync.html` shows.
pub(crate) struct SyncLine {
    pub(crate) state: Sync,
    /// Whether the request may fetch, pull and push.
    pub(crate) may_sync: bool,
}

impl SyncLine {
    /// The remote the controls act on, or `None` when there are none: no
    /// remote is known, or the request may not sync.
    pub(crate) fn controls(&self) -> Option<&str> {
        let remote = match &self.state {
            Sync::Known { remote, .. } | Sync::Unknown { remote } => remote,
            Sync::NoDefault | Sync::Unreadable => return None,
        };
        self.may_sync.then_some(remote)
    }
}

impl Reads<'_> {
    /// The line of the page, or `None` when the server says nothing of a
    /// remote.
    pub(crate) fn sync(&self) -> Option<SyncLine> {
        Some(SyncLine {
            state: sync(self.context())?,
            may_sync: access(self.context()) >= Some(AccessLevel::Sync),
        })
    }
}
