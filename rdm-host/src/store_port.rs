//! [`HostStore`]: a `Store` that runs only through a [`Host`].

use rdm_kernel::store::{DirEntry, RelPath, Revision};
use rdm_kernel::{Store, VersionedStore};

use crate::host_api::Host;

/// A [`Store`] and [`VersionedStore`] over a [`Host`]'s store-port
/// methods, for running code written against the store traits inside an
/// operation.
///
/// Every read and write goes through the host, so a built-in extension
/// gets no typed shortcut an executable one would lack, and every write
/// joins the top-level call's changeset.
///
/// [`Store::commit`] does nothing and succeeds, and [`Store::discard`]
/// does nothing: the host owns the one flush or discard of each top-level
/// operation, after the operation returns.
pub struct HostStore<'a>(&'a mut dyn Host);

impl<'a> HostStore<'a> {
    /// A store over `host`.
    pub fn new(host: &'a mut dyn Host) -> HostStore<'a> {
        HostStore(host)
    }

    /// The host underneath.
    pub fn host(&mut self) -> &mut dyn Host {
        &mut *self.0
    }

    /// The host underneath, shared: for reading through it, for instance
    /// with a [`crate::HostChangeSource`], while the store is in use.
    pub fn host_ref(&self) -> &dyn Host {
        &*self.0
    }
}

impl Store for HostStore<'_> {
    fn read(&self, path: &RelPath) -> rdm_kernel::Result<String> {
        self.0.read_path(path)
    }

    fn exists(&self, path: &RelPath) -> bool {
        self.0.path_exists(path)
    }

    fn list(&self, path: &RelPath) -> rdm_kernel::Result<Vec<DirEntry>> {
        self.0.list_dir(path)
    }

    fn write(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()> {
        self.0.write_path(path, content)
    }

    fn delete(&mut self, path: &RelPath) -> rdm_kernel::Result<()> {
        self.0.delete_path(path)
    }

    /// Does nothing: the host flushes once, after the top-level operation
    /// returns.
    fn commit(&mut self) -> rdm_kernel::Result<()> {
        Ok(())
    }

    /// Does nothing: the host discards the whole changeset when the
    /// top-level operation fails.
    fn discard(&mut self) {}
}

impl VersionedStore for HostStore<'_> {
    fn head_sha(&self) -> rdm_kernel::Result<String> {
        self.0.head()
    }

    fn fetch_body_at(&self, path: &RelPath, sha: &str) -> rdm_kernel::Result<String> {
        self.0.read_path_at(path, sha)
    }

    fn revisions_of(&self, path: &RelPath) -> rdm_kernel::Result<Vec<Revision>> {
        self.0.path_revisions(path)
    }

    fn resolve_revision(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.0.resolve_revision(rev)
    }
}
