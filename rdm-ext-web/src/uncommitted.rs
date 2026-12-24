//! The banner of what the server has staged and not committed, with the
//! controls that commit or discard it for a request that may.
//!
//! The list comes with the call ([`rdm_host::adapter::uncommitted`]): the
//! plan-repo operations are the host's and answer no extension. The controls
//! run them from the page, through the server's `/ops`
//! (`assets/uncommitted.js`), and are hidden until that script shows them.
//! A page has them only when its call was told that the request may commit
//! ([`rdm_host::adapter::access`]); the server refuses the operations of any
//! other, whatever its page has.

use rdm_host::adapter::{AccessLevel, Uncommitted, UncommittedFile, access, uncommitted};

use crate::reads::Reads;

/// What `_uncommitted.html` shows.
pub(crate) struct Banner {
    /// The files, at least one, or `None` when they could not be read: the
    /// banner then says so, and has no controls.
    pub(crate) files: Option<Vec<UncommittedFile>>,
    /// Whether the request may commit and discard them.
    pub(crate) may_commit: bool,
}

impl Reads<'_> {
    /// The banner of the page, or `None` when everything is committed or the
    /// server says nothing of it.
    pub(crate) fn uncommitted(&self) -> Option<Banner> {
        let files = match uncommitted(self.context())? {
            Uncommitted::Files(files) if files.is_empty() => return None,
            Uncommitted::Files(files) => Some(files),
            Uncommitted::Unreadable => None,
        };
        Some(Banner {
            files,
            may_commit: access(self.context()) >= Some(AccessLevel::Commit),
        })
    }
}
