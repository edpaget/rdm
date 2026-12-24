//! The banner of what the server has staged and not committed, with the
//! controls that commit or discard it.
//!
//! The list comes with the call ([`rdm_host::adapter::uncommitted`]): the
//! plan-repo operations are the host's and answer no extension. The controls
//! run them from the page, through the server's `/ops`
//! (`assets/uncommitted.js`), and are hidden until that script shows them.

use rdm_host::adapter::{Uncommitted, UncommittedFile, uncommitted};

use crate::reads::Reads;

/// What `_uncommitted.html` shows.
pub(crate) struct Banner {
    /// The files, at least one, or `None` when they could not be read: the
    /// banner then says so, and has no controls.
    pub(crate) files: Option<Vec<UncommittedFile>>,
}

impl Reads<'_> {
    /// The banner of the page, or `None` when everything is committed or the
    /// server says nothing of it.
    pub(crate) fn uncommitted(&self) -> Option<Banner> {
        match uncommitted(self.context())? {
            Uncommitted::Files(files) if files.is_empty() => None,
            Uncommitted::Files(files) => Some(Banner { files: Some(files) }),
            Uncommitted::Unreadable => Some(Banner { files: None }),
        }
    }
}
