//! Filesystem-backed [`Store`] implementation with in-memory staging.
//!
//! Writes are buffered in memory until [`Store::commit`] flushes them to disk.
//! [`Store::discard`] drops the buffer without touching the filesystem.
//!
//! # The flush precondition
//!
//! The filesystem is *shared committed state*: two `rdm` processes see the
//! same bytes, and the staging overlay above them does not span a process. So
//! two sessions can each read an item, each edit it, and each flush — and the
//! second flush silently destroys the first session's edit. `--tags` replacing
//! the whole list on update makes that concrete: a reserved tag disappears
//! with no error anywhere.
//!
//! [`FsStore`] closes that window with optimistic concurrency keyed on
//! content. The first time a process touches a path — reading it, probing it,
//! deleting it, or blindly staging a write over it — it records a
//! [`Baseline`]: what was there. At flush time, before anything is written,
//! every staged path is re-observed and compared. A mismatch means this flush
//! was derived from content someone else has since changed, and the whole
//! flush is refused with [`Error::StaleWrite`] and nothing written. The error
//! names the document through the kind registry attached with
//! [`FsStore::with_kinds`] (`task/fix-bug`), or by its raw path without one.
//!
//! A baseline lives for exactly one read-modify-write cycle: it is recorded
//! on first touch and dropped by the flush (or the [`Store::discard`]) that
//! ends the cycle, so the next touch observes the world afresh. That is what
//! makes a session's own sequential writes safe — no session id is consulted
//! anywhere, and a store that outlives one flush (a long-lived host process
//! can hold one across many calls) keeps re-observing rather than staying
//! pinned to what it last wrote.

//!
//! # One flush, one step
//!
//! A flush changes every staged path or none ([`Store::commit`]), and within
//! one process no read sees part of one: each root has a lock, shared by
//! every [`FsStore`] on it, that a flush holds from its check to its last
//! rename and that each single read holds shared. The lock also makes the
//! check and the renames one step to every other flush of the process.

#![warn(missing_docs)]

mod flush;

pub use flush::{FLUSH_TEMP_PREFIX, NewFile, replace_file};

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError, RwLockReadGuard};
use std::time::Duration;

use rdm_kernel::error::{Error, Result};
use rdm_kernel::kind::KindRegistry;
use rdm_kernel::lock::FileLock;
use rdm_kernel::session::journal::JournalKind;
use rdm_kernel::store::{
    Baseline, DirEntry, DirEntryKind, RelPath, Revision, StagedEntry, StagedOverlay, Stamp, Store,
    VersionedStore, content_digest,
};

/// How long a flush, a commit or a discard waits for the tree lock before it
/// is refused. A holder that dies releases it at once, so the wait only has
/// to outlast the ones that are at work.
#[cfg(not(test))]
const TREE_LOCK_WAIT: Duration = Duration::from_secs(30);
#[cfg(test)]
const TREE_LOCK_WAIT: Duration = Duration::from_millis(200);

/// The environment variable naming a harness barrier file.
///
/// A read → write window inside one `rdm` invocation is sub-millisecond, so a
/// harness cannot interleave two real processes at it by racing them. When
/// this is set, a flush blocks until the named file appears, letting a harness
/// park one process mid-flush and drive another to completion. Documented
/// alongside `RDM_HARNESS_SESSION_ID`, whose precedent it follows: inert when
/// unset, announces parking by creating `<marker>.parked`, and bounded when
/// set, so it can never wedge a real run. The contract is
/// [`rdm_kernel::session::harness_barrier`]'s, shared with the journal seams.
const HARNESS_FLUSH_BARRIER: &str = "RDM_HARNESS_FLUSH_BARRIER";

/// A test-only seam: called on the flushing thread, it may fail the step it
/// stands in front of.
#[cfg(test)]
type Seam = Box<dyn FnMut() -> std::io::Result<()>>;

#[cfg(test)]
thread_local! {
    /// Run once per flush, after the baselines are verified and before
    /// anything is prepared or written.
    static AFTER_VERIFY_SEAM: std::cell::RefCell<Option<Seam>> =
        const { std::cell::RefCell::new(None) };

    /// Run before each change is applied to disk; an error stands for a
    /// rename or an unlink that failed.
    static BEFORE_APPLY_SEAM: std::cell::RefCell<Option<Seam>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs the seam installed in `slot`, if any.
#[cfg(test)]
fn run_seam(
    slot: &'static std::thread::LocalKey<std::cell::RefCell<Option<Seam>>>,
) -> std::io::Result<()> {
    slot.with(|seam| seam.borrow_mut().as_mut().map_or(Ok(()), |seam| seam()))
}

/// The tree lock of one working tree, held until this is dropped: no other
/// rdm process, and no other store of this one, flushes, commits or discards
/// there meanwhile. See [`FsStore::lock_tree`].
#[derive(Debug)]
#[must_use = "the lock is released when this is dropped"]
pub struct TreeLock {
    /// `None` where there is nothing to lock.
    _file: Option<FileLock>,
}

/// A set of files that [`FsStore::apply_files`] put in place. Dropping it
/// leaves them there.
#[must_use = "undo it, or drop it to keep the files"]
pub struct AppliedFiles {
    applied: flush::Applied,
    gate: flush::Gate,
}

impl AppliedFiles {
    /// Puts back what was at every path before, under the tree lock the
    /// caller has held since: contents, permissions and directories.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] naming the paths that could not be put back; every other
    /// one was.
    pub fn undo(self, _lock: &TreeLock) -> Result<()> {
        let _exclusive = self.gate.write().unwrap_or_else(PoisonError::into_inner);
        self.applied.undo()
    }
}

/// A [`Store`] backed by the local filesystem with in-memory staging.
///
/// Writes and deletes are buffered in memory. Reads see staged changes first
/// (read-your-own-writes). Call [`Store::commit`] to flush staged changes to
/// disk, or [`Store::discard`] to drop them.
///
/// Commit verifies every staged path against the [`Baseline`] this process
/// first observed (see the module docs), then lands every change or none.
#[derive(Debug)]
pub struct FsStore {
    root: PathBuf,
    staged: StagedOverlay,
    /// What this process first saw at each touched path.
    ///
    /// A `Mutex` rather than a `RefCell` because `FsStore` must stay
    /// `Send + Sync` (it is stored behind `Box<dyn VersionedStore + Send +
    /// Sync>`), and interior mutability is required because baselines are
    /// recorded from `&self` methods (`read`, `exists`).
    baselines: Mutex<BTreeMap<String, Baseline>>,
    /// The registry error messages label paths through, if one is attached.
    kinds: Option<&'static KindRegistry>,
    /// This process's lock on the root, looked up on first use.
    gate: OnceLock<flush::Gate>,
    /// Where the tree lock is, when the caller said.
    lock_dir: Option<PathBuf>,
}

impl Clone for FsStore {
    /// Deep-copies the baselines rather than sharing them.
    ///
    /// Hand-written because `Mutex` is not `Clone`. Sharing would be wrong
    /// regardless: cloning an `FsStore` already yields independent staging, so
    /// the two clones are logically separate stores and must observe the world
    /// separately too.
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
            staged: self.staged.clone(),
            baselines: Mutex::new(self.snapshot_baselines()),
            kinds: self.kinds,
            gate: self.gate.clone(),
            lock_dir: self.lock_dir.clone(),
        }
    }
}

impl FsStore {
    /// Creates a new `FsStore` rooted at the given path.
    ///
    /// No kind registry is attached, so error messages name paths verbatim;
    /// see [`FsStore::with_kinds`].
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            staged: StagedOverlay::new(),
            baselines: Mutex::new(BTreeMap::new()),
            kinds: None,
            gate: OnceLock::new(),
            lock_dir: None,
        }
    }

    /// Labels paths in this store's error messages through `kinds`.
    ///
    /// A path in one of the registry's layouts is named `<kind>/<id>`
    /// (`task/fix-bug`); without a registry, or for a path no layout holds,
    /// the message names the raw store-relative path.
    #[must_use]
    pub fn with_kinds(mut self, kinds: &'static KindRegistry) -> Self {
        self.kinds = Some(kinds);
        self
    }

    /// Keeps the tree lock in `dir`, which must be outside the documents: a
    /// git store passes the state directory in the git directory of its
    /// working tree. Without this it is `.git/rdm` below the root when
    /// `.git` is a directory; a root without one has no tree lock, and only
    /// the stores of this process exclude each other there.
    #[must_use]
    pub fn with_lock_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.lock_dir = Some(dir.into());
        self
    }

    /// Returns the root path of this store.
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// Takes the tree lock, which every flush, commit and discard of one
    /// working tree holds for as long as it needs the tree to hold still.
    ///
    /// It is not re-entrant: while it is held, flush with
    /// [`FsStore::flush_locked`], not [`Store::commit`]. It comes before
    /// every other lock of a store, and no extension may be called while it
    /// is held.
    ///
    /// Where the lock file cannot be created — a state directory that is not
    /// writable must not fail a write — nothing is locked, and only the
    /// stores of this process exclude each other.
    ///
    /// # Errors
    ///
    /// [`Error::PlanRepoBusy`] when another holder kept it for the whole
    /// wait, thirty seconds. Nothing has changed then.
    pub fn lock_tree(&self) -> Result<TreeLock> {
        let default = || {
            let git_dir = self.root.join(".git");
            git_dir.is_dir().then(|| git_dir.join("rdm"))
        };
        let Some(dir) = self.lock_dir.clone().or_else(default) else {
            return Ok(TreeLock { _file: None });
        };
        match FileLock::acquire(&dir.join("tree.lock"), TREE_LOCK_WAIT) {
            Ok(Some(file)) => Ok(TreeLock { _file: Some(file) }),
            Ok(None) => Err(Error::PlanRepoBusy {
                waited_secs: TREE_LOCK_WAIT.as_secs(),
            }),
            Err(_) => Ok(TreeLock { _file: None }),
        }
    }

    /// Begins a flush: parks at the harness barrier when a test asked for
    /// it, then takes the tree lock, unless nothing is staged.
    ///
    /// # Errors
    ///
    /// As [`FsStore::lock_tree`].
    pub fn begin_flush(&self) -> Result<TreeLock> {
        // Test seam, inert unless the harness variable is set.
        Self::harness_barrier();
        if self.staged.iter().next().is_none() {
            return Ok(TreeLock { _file: None });
        }
        self.lock_tree()
    }

    /// Flushes every staged change to disk, or none of them, under the tree
    /// lock the caller holds.
    ///
    /// Once the baselines hold, everything that can fail without changing a
    /// document is done first; only then are files renamed into place and
    /// unlinked. When one of those fails, the ones already done are undone.
    /// Either way the staged changes stay staged, so the caller can retry or
    /// discard them. A reader in this process sees all of a flush or none
    /// of it at each read; one in another process can see a document of a
    /// failing flush until it is undone.
    ///
    /// # Errors
    ///
    /// As [`Store::commit`]; [`Error::Io`] when the disk refuses the flush,
    /// naming the paths left changed when undoing it failed too.
    pub fn flush_locked(&mut self, _lock: &TreeLock) -> Result<()> {
        // From the check to the last rename, or to the last one undone, this
        // process reads nothing and flushes nothing else here. The code below
        // uses the filesystem directly, never this store's reads, which take
        // the same lock.
        let gate = self.gate().clone();
        let _exclusive = gate.write().unwrap_or_else(PoisonError::into_inner);

        // Verify BEFORE writing anything: a rejection must leave the overlay
        // intact and zero files touched, so the caller can retry or discard.
        self.verify_baselines()?;
        #[cfg(test)]
        run_seam(&AFTER_VERIFY_SEAM)?;

        flush::Flush::prepare(&self.root, &self.staged)?.apply()?;
        self.staged.discard();

        // A flush ends the cycle those baselines described, so drop all of
        // them — the same thing `discard` does, for the same reason. The next
        // touch of any path re-observes disk, which is what makes a session's
        // own sequential writes unable to trip the check (no session id is
        // consulted anywhere) *and* what keeps a store that outlives one
        // flush honest. Re-seeding only the flushed subset would instead pin
        // every previously written path to what this store last wrote: after
        // another session edited such a path, every later write to it — read
        // from disk, correctly derived, and retried exactly as the error
        // message advises — would be refused forever, because a plain read
        // never re-seeds an already-recorded baseline. That wedges any
        // long-lived store — a host process holding one across many calls.
        if let Ok(mut baselines) = self.baselines.lock() {
            baselines.clear();
        }
        Ok(())
    }

    /// Puts `files` in place, each a path with what it is to hold or `None`
    /// for a delete, or changes nothing. A path may be there only once. They
    /// have nothing to do with what is staged.
    ///
    /// This is a flush ([`FsStore::flush_locked`]) of files that are not
    /// this process's edits, so nothing is checked against what it has read:
    /// the caller has decided, under the same tree lock, that each may be
    /// replaced. It has also made sure that nothing above a path is a
    /// symbolic link, which this would follow.
    ///
    /// Files get the permissions any new file does. A directory that a
    /// delete left empty is removed, and a path that is not there is deleted
    /// already.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when the disk refuses a file, naming it, and naming the
    /// paths left changed when undoing the others failed too.
    pub fn apply_files(
        &self,
        _lock: &TreeLock,
        files: &[(RelPath, Option<NewFile>)],
    ) -> Result<AppliedFiles> {
        let gate = self.gate().clone();
        let _exclusive = gate.write().unwrap_or_else(PoisonError::into_inner);
        let applied = flush::Flush::prepare_files(&self.root, files)?.apply()?;
        applied.prune(&self.root);
        Ok(AppliedFiles {
            applied,
            gate: self.gate().clone(),
        })
    }

    /// Snapshots the pending (staged, not yet flushed) paths, what will happen
    /// to each, and — for a write — the content identity about to be flushed.
    ///
    /// This is an inherent method, deliberately not part of the [`Store`]
    /// trait: it exists so a wrapping backend can journal exactly what a
    /// [`Store::commit`] flushed, and it must be called *before* `commit`,
    /// which drains the staging overlay. It reads nothing and changes nothing.
    ///
    /// The digest travels with the path so a later scoped commit can tell
    /// "the bytes this changeset wrote" from "whatever is on disk now". It is
    /// `None` for a delete, which has no bytes.
    ///
    /// Unparsable keys are skipped — which cannot happen in practice, since
    /// every key entered the overlay through a validated [`RelPath`].
    pub fn staged_paths(&self) -> Vec<(RelPath, JournalKind, Option<String>)> {
        self.staged
            .iter()
            .filter_map(|(key, entry)| {
                let path = RelPath::new(key).ok()?;
                let (kind, digest) = match entry {
                    StagedEntry::Write(content) => {
                        (JournalKind::Write, Some(content_digest(content)))
                    }
                    StagedEntry::Delete => (JournalKind::Delete, None),
                };
                Some((path, kind, digest))
            })
            .collect()
    }

    /// Resolves a `RelPath` to an absolute filesystem path.
    fn resolve(&self, path: &RelPath) -> PathBuf {
        if path.as_str().is_empty() {
            self.root.clone()
        } else {
            self.root.join(path.as_str())
        }
    }

    /// Returns a copy of the recorded baselines.
    ///
    /// A poisoned lock reads as empty, which degrades the check to a no-op
    /// rather than making every mutation fail: the guarantee is best-effort
    /// protection, never a new way to brick the store.
    fn snapshot_baselines(&self) -> BTreeMap<String, Baseline> {
        self.baselines.lock().map(|b| b.clone()).unwrap_or_default()
    }

    /// Records `observed` as `key`'s baseline **if this is the first touch of
    /// the current cycle**.
    ///
    /// First touch wins. A later read served from the staging overlay must
    /// never re-seed the baseline, or the flush would compare this process's
    /// own staged content against itself and never detect anything. "First"
    /// is scoped to the cycle, not to the store's lifetime: `commit` and
    /// `discard` both clear the map, so the next touch observes disk again.
    fn note_baseline(&self, key: &str, observed: impl FnOnce() -> Baseline) {
        let Ok(mut baselines) = self.baselines.lock() else {
            return;
        };
        if !baselines.contains_key(key) {
            baselines.insert(key.to_string(), observed());
        }
    }

    /// This process's lock on the root.
    fn gate(&self) -> &flush::Gate {
        self.gate.get_or_init(|| flush::gate(&self.root))
    }

    /// Keeps this process's flushes of the root out while it is held. Taken
    /// once per read, never while it is already held.
    fn reading(&self) -> RwLockReadGuard<'_, ()> {
        self.gate().read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Observes `key`'s current on-disk state as a [`Baseline`].
    fn observe(&self, path: &RelPath) -> Baseline {
        Self::observe_at(&self.resolve(path))
    }

    /// Observes an absolute filesystem path as a [`Baseline`].
    fn observe_at(full: &std::path::Path) -> Baseline {
        match fs::read_to_string(full) {
            Ok(content) => Baseline::Present(content_digest(&content)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Baseline::Absent,
            // Unreadable, non-UTF8, a directory: fail open. An unreadable
            // neighbour must never brick an unrelated mutation.
            Err(_) => Baseline::Unknown,
        }
    }

    /// Parks at [`HARNESS_FLUSH_BARRIER`] when a harness sets it.
    ///
    /// Inert unless the variable is set; see
    /// [`rdm_kernel::session::harness_barrier`] for the readiness file and the
    /// ceiling that keeps an abandoned harness from wedging this flush.
    fn harness_barrier() {
        rdm_kernel::session::harness_barrier(HARNESS_FLUSH_BARRIER);
    }

    /// Names `key` for an error message: `<kind>/<id>` through the attached
    /// registry when one is attached and holds the path, `key` otherwise.
    fn label(&self, key: &str) -> String {
        self.kinds
            .map_or_else(|| key.to_string(), |kinds| kinds.label_path(key))
    }

    /// Verifies every staged path still matches the baseline this process
    /// first observed.
    ///
    /// Runs before any disk mutation, so a rejection leaves the tree
    /// untouched and the staging overlay intact.
    ///
    /// # Errors
    ///
    /// Returns [`Error::StaleWrite`] naming the first drifted path.
    fn verify_baselines(&self) -> Result<()> {
        let baselines = self.snapshot_baselines();
        for key in self.staged.keys() {
            // No path class is exempt. `INDEX.md` used to be, on the grounds
            // that every mutation regenerated it from disk so two sessions
            // legitimately rewrote it; mutations write no index any more, and
            // nothing reconciles one at commit time to paper over a clobber,
            // so it needs this check like any other path. A blind write is
            // covered too — `Store::write` records the on-disk bytes as its
            // baseline — which is what makes an uncontested `rdm index` land
            // while a contested one is refused.
            let Some(baseline) = baselines.get(key) else {
                continue;
            };
            if matches!(baseline, Baseline::Unknown) {
                continue;
            }
            let Ok(rel) = RelPath::new(key) else {
                continue;
            };
            let current = self.observe(&rel);
            // An unreadable file *now* is also fail-open: the write is about
            // to replace it anyway, and erroring would be a new way to wedge.
            if matches!(current, Baseline::Unknown) {
                continue;
            }
            if &current != baseline {
                return Err(Error::StaleWrite {
                    item: self.label(key),
                    path: key.clone(),
                });
            }
        }
        Ok(())
    }
}

impl Store for FsStore {
    fn read(&self, path: &RelPath) -> Result<String> {
        let full = self.resolve(path);
        self.staged.read(path.as_str(), || {
            // Only the committed fall-through observes the world; a read
            // served from the overlay saw this process's own staged content
            // and must not be mistaken for an observation of disk.
            let _reading = self.reading();
            match fs::read_to_string(&full) {
                Ok(content) => {
                    self.note_baseline(path.as_str(), || {
                        Baseline::Present(content_digest(&content))
                    });
                    Ok(content)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    self.note_baseline(path.as_str(), || Baseline::Absent);
                    Err(Error::Io(e))
                }
                Err(e) => {
                    // Unreadable for some other reason: fail open rather than
                    // guessing, so the flush check skips this path.
                    self.note_baseline(path.as_str(), || Baseline::Unknown);
                    Err(Error::Io(e))
                }
            }
        })
    }

    fn exists(&self, path: &RelPath) -> bool {
        let full = self.resolve(path);
        self.staged.exists(path.as_str(), || {
            // A create only ever probes; recording the probe is what lets a
            // create racing another create on the same path be rejected.
            let _reading = self.reading();
            self.note_baseline(path.as_str(), || Self::observe_at(&full));
            full.exists()
        })
    }

    fn list(&self, path: &RelPath) -> Result<Vec<DirEntry>> {
        let prefix = if path.as_str().is_empty() {
            String::new()
        } else {
            format!("{}/", path.as_str())
        };

        // Start with filesystem entries
        let _reading = self.reading();
        let dir = self.resolve(path);
        let mut entries_map: BTreeMap<String, DirEntryKind> = BTreeMap::new();

        if dir.exists() {
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if name.starts_with(FLUSH_TEMP_PREFIX) {
                    continue;
                }
                let kind = if entry.file_type()?.is_dir() {
                    DirEntryKind::Dir
                } else {
                    DirEntryKind::File
                };
                entries_map.insert(name, kind);
            }
        }

        // Collect disk file keys under this prefix for deletion checks
        let mut disk_file_keys: BTreeSet<String> = BTreeSet::new();
        if dir.exists() {
            Self::collect_disk_keys(&dir, &prefix, &mut disk_file_keys);
        }

        // Apply staged changes
        for (key, entry) in self.staged.iter() {
            let suffix = if prefix.is_empty() {
                key.as_str()
            } else if let Some(s) = key.strip_prefix(&prefix) {
                s
            } else {
                continue;
            };

            if suffix.is_empty() {
                continue;
            }

            // Get the direct child name
            let (child_name, is_nested) = match suffix.split_once('/') {
                Some((first, _)) => (first, true),
                None => (suffix, false),
            };

            match entry {
                StagedEntry::Write(_) => {
                    if is_nested {
                        entries_map
                            .entry(child_name.to_string())
                            .or_insert(DirEntryKind::Dir);
                    } else {
                        entries_map.insert(child_name.to_string(), DirEntryKind::File);
                    }
                }
                StagedEntry::Delete => {
                    if !is_nested {
                        // Direct child file is staged for deletion — remove it
                        entries_map.remove(child_name);
                    }
                    // For nested deletes, the parent dir might still have other entries,
                    // so we don't remove it here
                }
            }
        }

        // Remove directories that have become empty due to staged deletes
        // A directory entry should be removed if all its disk files are staged for delete
        // and no staged writes exist under it
        let dir_names: Vec<String> = entries_map
            .iter()
            .filter(|(_, kind)| **kind == DirEntryKind::Dir)
            .map(|(name, _)| name.clone())
            .collect();

        for dir_name in dir_names {
            let dir_prefix = if prefix.is_empty() {
                format!("{dir_name}/")
            } else {
                format!("{prefix}{dir_name}/")
            };

            // Check if any effective files exist under this directory
            let has_disk_files = disk_file_keys.iter().any(|k| {
                k.starts_with(&dir_prefix)
                    && !matches!(self.staged.get(k), Some(StagedEntry::Delete))
            });

            let has_staged_writes = self
                .staged
                .iter()
                .any(|(k, e)| k.starts_with(&dir_prefix) && matches!(e, StagedEntry::Write(_)));

            if !has_disk_files && !has_staged_writes {
                // Only remove if the directory came from disk and is now empty
                // Don't remove if we never checked disk (dir didn't exist)
                if dir.exists() {
                    let child_dir = dir.join(&dir_name);
                    if child_dir.exists() {
                        entries_map.remove(&dir_name);
                    }
                }
            }
        }

        Ok(entries_map
            .into_iter()
            .map(|(name, kind)| DirEntry { name, kind })
            .collect())
    }

    fn write(&mut self, path: &RelPath, content: String) -> Result<()> {
        // A blind write — one with no prior read or probe — still has a
        // baseline: whatever is on disk right now. Without it, a caller that
        // constructs content from nothing could clobber a concurrent write.
        self.note_baseline(path.as_str(), || {
            let _reading = self.reading();
            self.observe(path)
        });
        self.staged.write(path.as_str(), content);
        Ok(())
    }

    fn delete(&mut self, path: &RelPath) -> Result<()> {
        let full = self.resolve(path);
        let gate = self.gate().clone();
        let _reading = gate.read().unwrap_or_else(PoisonError::into_inner);
        self.note_baseline(path.as_str(), || Self::observe_at(&full));
        self.staged.delete(path.as_str(), || full.exists())
    }

    /// Flushes every staged change to disk, or none of them: takes the tree
    /// lock, then [`FsStore::flush_locked`].
    ///
    /// # Errors
    ///
    /// Theirs.
    fn commit(&mut self) -> Result<()> {
        let lock = self.begin_flush()?;
        self.flush_locked(&lock)
    }

    fn discard(&mut self) {
        self.staged.discard();
        // Baselines describe reads that fed the discarded writes. Keeping
        // them would make a later flush compare against an observation this
        // store has disowned.
        if let Ok(mut baselines) = self.baselines.lock() {
            baselines.clear();
        }
    }

    fn modified(&self, path: &RelPath) -> Result<Option<std::time::SystemTime>> {
        match fs::metadata(self.resolve(path)) {
            Ok(meta) => Ok(meta.modified().ok()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Error::Io(e)),
        }
    }

    /// The file's metadata, when both its times are at least two seconds
    /// old; otherwise, and on a platform without inodes and change times,
    /// its content.
    ///
    /// Any later change gives such a file a later change time, which no
    /// program can set back, short of setting the system clock: one written
    /// over in place, one renamed over, one whose modification time is
    /// restored. A younger file could be changed again within the same tick
    /// of its filesystem's clock, which on every filesystem rdm supports is
    /// at most two seconds, so it is told by its content. What remains is a
    /// network filesystem whose server's clock is more than two seconds
    /// behind this machine's.
    fn stamp(&self, path: &RelPath) -> Result<Option<Stamp>> {
        match self.staged.get(path.as_str()) {
            Some(StagedEntry::Write(text)) => return Ok(Some(Stamp::of(text))),
            Some(StagedEntry::Delete) => return Ok(None),
            None => {}
        }
        #[cfg(unix)]
        {
            let now = std::time::SystemTime::now();
            let found = {
                let _reading = self.reading();
                fs::metadata(self.resolve(path))
            };
            match found {
                Ok(metadata) => {
                    if let Some(stamp) = settled(&metadata, now) {
                        return Ok(Some(stamp));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(Error::Io(e)),
            }
        }
        match self.read(path) {
            Ok(text) => Ok(Some(Stamp::of(&text))),
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// How long ago a file must last have changed for its metadata to tell any
/// later change.
#[cfg(unix)]
const SETTLED: std::time::Duration = std::time::Duration::from_secs(2);

/// The metadata of a file as a stamp, when at `now` it had not changed for
/// [`SETTLED`].
#[cfg(unix)]
fn settled(metadata: &fs::Metadata, now: std::time::SystemTime) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let latest = now
        .checked_sub(SETTLED)?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let latest = (
        i64::try_from(latest.as_secs()).ok()?,
        i64::from(latest.subsec_nanos()),
    );
    let modified = (metadata.mtime(), metadata.mtime_nsec());
    let changed = (metadata.ctime(), metadata.ctime_nsec());
    (modified <= latest && changed <= latest).then_some(Stamp::Metadata {
        len: metadata.len(),
        modified,
        changed,
        inode: metadata.ino(),
    })
}

/// `FsStore` has no notion of committed history, so every method reports
/// [`Error::HistoryUnavailable`]. It implements [`VersionedStore`] only so
/// that callers generic over revision-aware reads (e.g. the server's
/// `?at=<sha>` path) type-check against a filesystem backend; such reads
/// surface as a "history unavailable" error rather than real history.
///
/// rdm-server prefers a real, git-backed `rdm_store_git::GitStore` by
/// default (see its `default_store_factory`), so this impl is now reached
/// only as the fallback: when the plan root is not (yet) a git repository,
/// or when the server is built without its `git` cargo feature.
impl VersionedStore for FsStore {
    fn head_sha(&self) -> Result<String> {
        Err(Error::HistoryUnavailable)
    }

    fn fetch_body_at(&self, _path: &RelPath, _sha: &str) -> Result<String> {
        Err(Error::HistoryUnavailable)
    }

    fn revisions_of(&self, _path: &RelPath) -> Result<Vec<Revision>> {
        Err(Error::HistoryUnavailable)
    }
}

impl FsStore {
    /// Recursively collects all file keys under a directory for deletion
    /// tracking, but for the temporary files of a flush
    /// ([`FLUSH_TEMP_PREFIX`]).
    fn collect_disk_keys(dir: &std::path::Path, prefix: &str, keys: &mut BTreeSet<String>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let Ok(entry) = entry else { continue };
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name.starts_with(FLUSH_TEMP_PREFIX) {
                continue;
            }
            let key = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}{name}")
            };
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                Self::collect_disk_keys(&entry.path(), &format!("{key}/"), keys);
            } else {
                keys.insert(key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// The stamp of `path` once its file is old enough to be told by its
    /// metadata.
    #[cfg(unix)]
    fn old_stamp(store: &FsStore, path: &RelPath) -> Stamp {
        let started = std::time::Instant::now();
        loop {
            match store.stamp(path).unwrap().unwrap() {
                stamp @ Stamp::Metadata { .. } => return stamp,
                Stamp::Content(_) => {
                    assert!(started.elapsed() < Duration::from_secs(20), "never old");
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_young_file_is_stamped_by_its_content_and_an_old_one_by_its_metadata() {
        let dir = TempDir::new().unwrap();
        let store = FsStore::new(dir.path());
        let path = RelPath::new("a.md").unwrap();
        assert_eq!(store.stamp(&path).unwrap(), None);
        let file = dir.path().join("a.md");
        fs::write(&file, "one").unwrap();
        assert_eq!(store.stamp(&path).unwrap(), Some(Stamp::of("one")));
        let old = old_stamp(&store, &path);
        assert_eq!(store.stamp(&path).unwrap(), Some(old.clone()));

        // The same length and the same modification time.
        let modified = fs::metadata(&file).unwrap().modified().unwrap();
        fs::write(&file, "two").unwrap();
        let open = fs::File::options().append(true).open(&file).unwrap();
        open.set_modified(modified).unwrap();
        drop(open);
        assert_eq!(store.stamp(&path).unwrap(), Some(Stamp::of("two")));
        assert_ne!(old_stamp(&store, &path), old);

        // One dated in the future is never old.
        let open = fs::File::options().append(true).open(&file).unwrap();
        let later = std::time::SystemTime::now() + Duration::from_secs(3600);
        open.set_modified(later).unwrap();
        drop(open);
        assert_eq!(store.stamp(&path).unwrap(), Some(Stamp::of("two")));
    }

    #[test]
    fn a_stamp_is_of_what_is_staged() {
        let dir = TempDir::new().unwrap();
        let mut store = FsStore::new(dir.path());
        let path = RelPath::new("a.md").unwrap();
        store.write(&path, "one".to_string()).unwrap();
        assert_eq!(store.stamp(&path).unwrap(), Some(Stamp::of("one")));
        store.commit().unwrap();
        store.write(&path, "two".to_string()).unwrap();
        assert_eq!(store.stamp(&path).unwrap(), Some(Stamp::of("two")));
        store.delete(&path).unwrap();
        assert_eq!(store.stamp(&path).unwrap(), None);
    }

    /// Core's base registry, with `task`, `roadmap` and `phase` kinds on the
    /// file-format layouts and no view check: what these tests label a
    /// stale write through. A store sits below every extension, so its
    /// tests name none of the extensions that declare kinds.
    fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
        use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
        fn spec(name: &'static str, id: &'static str, layouts: &'static [Layout]) -> KindSpec {
            KindSpec {
                name,
                id,
                layouts,
                aliases: &[],
                roles: Roles::default(),
                references: &[],
                view_check: None,
                hooks: KindHooks::NONE,
                parts: None,
            }
        }
        static KINDS: std::sync::LazyLock<KindRegistry> = std::sync::LazyLock::new(|| {
            let mut kinds = rdm_core::vocabulary::base_registry().clone();
            let task = spec(
                "task",
                "{task}",
                &[Layout {
                    name: "active",
                    template: "projects/{project}/tasks/{task}.md",
                }],
            );
            let roadmap = spec(
                "roadmap",
                "{roadmap}",
                &[
                    Layout {
                        name: "active",
                        template: "projects/{project}/roadmaps/{roadmap}/roadmap.md",
                    },
                    Layout {
                        name: "archive",
                        template: "projects/{project}/archive/roadmaps/{roadmap}/roadmap.md",
                    },
                ],
            );
            let phase = spec(
                "phase",
                "{roadmap}/{stem}",
                &[
                    Layout {
                        name: "active",
                        template: "projects/{project}/roadmaps/{roadmap}/{stem}.md",
                    },
                    Layout {
                        name: "archive",
                        template: "projects/{project}/archive/roadmaps/{roadmap}/{stem}.md",
                    },
                ],
            );
            for kind in [task, roadmap, phase] {
                kinds.register(kind).unwrap();
            }
            kinds
        });
        &KINDS
    }

    fn setup() -> (TempDir, FsStore) {
        let dir = TempDir::new().unwrap();
        let store = FsStore::new(dir.path()).with_kinds(kinds());
        (dir, store)
    }

    /// Helper: write a file directly to disk (bypassing staging).
    fn write_disk(dir: &TempDir, path: &str, content: &str) {
        let full = dir.path().join(path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(full, content).unwrap();
    }

    // --- Original tests (adapted for staging semantics) ---

    #[test]
    fn write_and_read_round_trip() {
        let (_dir, mut store) = setup();
        let path = RelPath::new("hello.md").unwrap();
        store.write(&path, "world".to_string()).unwrap();
        // Read-your-own-writes: visible before commit
        assert_eq!(store.read(&path).unwrap(), "world");
    }

    #[test]
    fn write_does_not_touch_disk_before_commit() {
        let (dir, mut store) = setup();
        let path = RelPath::new("staged.md").unwrap();
        store.write(&path, "content".to_string()).unwrap();
        // File should NOT exist on disk yet
        assert!(!dir.path().join("staged.md").exists());
    }

    #[test]
    fn commit_flushes_to_disk() {
        let (dir, mut store) = setup();
        let path = RelPath::new("hello.md").unwrap();
        store.write(&path, "world".to_string()).unwrap();
        store.commit().unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("hello.md")).unwrap(),
            "world"
        );
    }

    #[test]
    fn commit_creates_parent_dirs() {
        let (dir, mut store) = setup();
        let path = RelPath::new("a/b/c.md").unwrap();
        store.write(&path, "deep".to_string()).unwrap();
        store.commit().unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("a/b/c.md")).unwrap(),
            "deep"
        );
    }

    #[test]
    fn exists_reflects_staged_writes() {
        let (_dir, mut store) = setup();
        let path = RelPath::new("test.md").unwrap();
        assert!(!store.exists(&path));
        store.write(&path, "x".to_string()).unwrap();
        assert!(store.exists(&path));
    }

    #[test]
    fn exists_reflects_staged_deletes() {
        let (dir, mut store) = setup();
        let path = RelPath::new("test.md").unwrap();
        write_disk(&dir, "test.md", "content");
        assert!(store.exists(&path));
        store.delete(&path).unwrap();
        assert!(!store.exists(&path));
    }

    #[test]
    fn list_returns_sorted_entries() {
        let (dir, store) = setup();
        write_disk(&dir, "z.md", "z");
        write_disk(&dir, "a.md", "a");
        write_disk(&dir, "sub/nested.md", "n");

        let entries = store.list(&RelPath::root()).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].name, "a.md");
        assert_eq!(entries[0].kind, DirEntryKind::File);
        assert_eq!(entries[1].name, "sub");
        assert_eq!(entries[1].kind, DirEntryKind::Dir);
        assert_eq!(entries[2].name, "z.md");
        assert_eq!(entries[2].kind, DirEntryKind::File);
    }

    #[test]
    fn list_nonexistent_dir_returns_empty() {
        let (_dir, store) = setup();
        let entries = store.list(&RelPath::new("nope").unwrap()).unwrap();
        assert!(entries.is_empty());
    }

    #[test]
    fn delete_nonexistent_returns_error() {
        let (_dir, mut store) = setup();
        assert!(store.delete(&RelPath::new("nope.md").unwrap()).is_err());
    }

    // --- New staging semantics tests ---

    #[test]
    fn read_falls_through_to_disk() {
        let (dir, store) = setup();
        write_disk(&dir, "on-disk.md", "disk content");
        assert_eq!(
            store.read(&RelPath::new("on-disk.md").unwrap()).unwrap(),
            "disk content"
        );
    }

    #[test]
    fn staged_write_shadows_disk() {
        let (dir, mut store) = setup();
        write_disk(&dir, "f.md", "old");
        store
            .write(&RelPath::new("f.md").unwrap(), "new".to_string())
            .unwrap();
        assert_eq!(store.read(&RelPath::new("f.md").unwrap()).unwrap(), "new");
    }

    #[test]
    fn staged_delete_hides_disk_file() {
        let (dir, mut store) = setup();
        write_disk(&dir, "f.md", "content");
        store.delete(&RelPath::new("f.md").unwrap()).unwrap();
        assert!(store.read(&RelPath::new("f.md").unwrap()).is_err());
        assert!(!store.exists(&RelPath::new("f.md").unwrap()));
    }

    #[test]
    fn commit_deletes_from_disk() {
        let (dir, mut store) = setup();
        write_disk(&dir, "doomed.md", "bye");
        store.delete(&RelPath::new("doomed.md").unwrap()).unwrap();
        store.commit().unwrap();
        assert!(!dir.path().join("doomed.md").exists());
    }

    #[test]
    fn discard_drops_staged_changes() {
        let (dir, mut store) = setup();
        write_disk(&dir, "a.md", "original");
        store
            .write(&RelPath::new("a.md").unwrap(), "modified".to_string())
            .unwrap();
        store
            .write(&RelPath::new("new.md").unwrap(), "new".to_string())
            .unwrap();
        store.discard();

        // Original file still readable from disk
        assert_eq!(
            store.read(&RelPath::new("a.md").unwrap()).unwrap(),
            "original"
        );
        // Staged new file gone
        assert!(!store.exists(&RelPath::new("new.md").unwrap()));
    }

    #[test]
    fn list_merges_staged_writes() {
        let (dir, mut store) = setup();
        write_disk(&dir, "a.md", "a");
        store
            .write(&RelPath::new("c.md").unwrap(), "c".to_string())
            .unwrap();

        let entries = store.list(&RelPath::root()).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["a.md", "c.md"]);
    }

    #[test]
    fn list_excludes_staged_deletes() {
        let (dir, mut store) = setup();
        write_disk(&dir, "a.md", "a");
        write_disk(&dir, "b.md", "b");
        store.delete(&RelPath::new("a.md").unwrap()).unwrap();

        let entries = store.list(&RelPath::root()).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["b.md"]);
    }

    /// What a flush that was killed leaves behind is not listed, and nor is a
    /// directory that holds nothing else: the flush had made it.
    #[test]
    fn list_leaves_out_the_leftovers_of_a_flush() {
        let (dir, store) = setup();
        write_disk(&dir, "projects/demo/tasks/real.md", "a task");
        write_disk(&dir, "projects/demo/tasks/.rdm-flush-Xy12Zz", "half a task");
        let names = |path: &str| -> Vec<String> {
            let entries = store.list(&RelPath::new(path).unwrap()).unwrap();
            entries.into_iter().map(|entry| entry.name).collect()
        };
        assert_eq!(names("projects/demo/tasks"), ["real.md"]);

        write_disk(
            &dir,
            "projects/demo/roadmaps/new/.rdm-flush-Ab34Cd",
            "half a roadmap",
        );
        assert_eq!(names("projects/demo/roadmaps"), Vec::<String>::new());
    }

    #[test]
    fn list_staged_creates_virtual_directory() {
        let (_dir, mut store) = setup();
        store
            .write(
                &RelPath::new("projects/rdm/tasks/foo.md").unwrap(),
                "x".to_string(),
            )
            .unwrap();
        let entries = store.list(&RelPath::root()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "projects");
        assert_eq!(entries[0].kind, DirEntryKind::Dir);
    }

    #[test]
    fn commit_is_idempotent_when_empty() {
        let (_dir, mut store) = setup();
        store.commit().unwrap();
        store.commit().unwrap();
    }

    #[test]
    fn delete_staged_write() {
        let (_dir, mut store) = setup();
        let path = RelPath::new("ephemeral.md").unwrap();
        store.write(&path, "temp".to_string()).unwrap();
        assert!(store.exists(&path));
        store.delete(&path).unwrap();
        assert!(!store.exists(&path));
    }

    #[test]
    fn commit_uses_atomic_write() {
        // Verify that commit writes through temp file (file should appear atomically)
        let (dir, mut store) = setup();
        let path = RelPath::new("atomic.md").unwrap();
        store.write(&path, "atomic content".to_string()).unwrap();
        store.commit().unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("atomic.md")).unwrap(),
            "atomic content"
        );
    }

    #[test]
    fn multiple_writes_to_same_path_last_wins() {
        let (dir, mut store) = setup();
        let path = RelPath::new("f.md").unwrap();
        store.write(&path, "first".to_string()).unwrap();
        store.write(&path, "second".to_string()).unwrap();
        assert_eq!(store.read(&path).unwrap(), "second");
        store.commit().unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("f.md")).unwrap(),
            "second"
        );
    }

    // --- Flush precondition (optimistic concurrency on content) ---

    /// Simulates the other session: a write straight to disk, bypassing this
    /// store entirely — which is exactly what another `rdm` process is, from
    /// this process's point of view.
    fn other_session_writes(dir: &TempDir, path: &str, content: &str) {
        write_disk(dir, path, content);
    }

    fn stale_write_item(err: Error) -> String {
        match err {
            Error::StaleWrite { item, .. } => item,
            other => panic!("expected StaleWrite, got {other:?}"),
        }
    }

    /// Reads `path`, stages an edit, lets another session change it on disk,
    /// and returns the refused flush's error.
    fn stale_write_to(dir: &TempDir, store: &mut FsStore, path: &str) -> Error {
        let rel = RelPath::new(path).unwrap();
        write_disk(dir, path, "before");
        assert_eq!(store.read(&rel).unwrap(), "before");
        store.write(&rel, "mine".to_string()).unwrap();
        other_session_writes(dir, path, "theirs");
        store.commit().unwrap_err()
    }

    #[test]
    fn stale_write_names_a_task_by_kind_and_slug_and_other_paths_by_path() {
        let (dir, mut store) = setup();
        let err = stale_write_to(&dir, &mut store, "projects/demo/tasks/fix-bug.md");
        assert!(
            err.to_string().contains("refusing to write task/fix-bug"),
            "{err}"
        );
        assert_eq!(stale_write_item(err), "task/fix-bug");

        let (dir, mut store) = setup();
        let err = stale_write_to(&dir, &mut store, "rdm.toml");
        assert_eq!(stale_write_item(err), "rdm.toml");
    }

    #[test]
    fn without_a_registry_stale_write_names_the_raw_path() {
        let dir = TempDir::new().unwrap();
        let mut store = FsStore::new(dir.path());
        let err = stale_write_to(&dir, &mut store, "projects/demo/tasks/fix-bug.md");
        assert_eq!(stale_write_item(err), "projects/demo/tasks/fix-bug.md");
    }

    #[test]
    fn a_write_derived_from_a_stale_read_is_refused() {
        let (dir, mut store) = setup();
        let path = RelPath::new("projects/demo/tasks/fix-bug.md").unwrap();
        write_disk(&dir, path.as_str(), "tags: [alpha]");

        // This session reads, then edits — the read-modify-write shape.
        assert_eq!(store.read(&path).unwrap(), "tags: [alpha]");
        store
            .write(&path, "tags: [alpha, from-a]".to_string())
            .unwrap();

        // Another session lands its own edit in between.
        other_session_writes(&dir, path.as_str(), "tags: [alpha, from-b]");

        let err = store.commit().unwrap_err();
        assert_eq!(stale_write_item(err), "task/fix-bug");
        assert_eq!(
            fs::read_to_string(dir.path().join(path.as_str())).unwrap(),
            "tags: [alpha, from-b]",
            "the other session's content must survive untouched"
        );
    }

    #[test]
    fn a_refused_flush_writes_nothing_at_all() {
        // All-or-nothing: a partial flush would leave the repo in a state
        // neither session intended, and the caller could not tell which half
        // landed.
        let (dir, mut store) = setup();
        let conflicted = RelPath::new("projects/demo/tasks/a.md").unwrap();
        let innocent = RelPath::new("projects/demo/tasks/b.md").unwrap();
        write_disk(&dir, conflicted.as_str(), "one");

        store.read(&conflicted).unwrap();
        store.write(&conflicted, "mine".to_string()).unwrap();
        store.write(&innocent, "unrelated".to_string()).unwrap();

        other_session_writes(&dir, conflicted.as_str(), "theirs");

        assert!(store.commit().is_err());
        assert!(
            !dir.path().join(innocent.as_str()).exists(),
            "an unrelated staged path must not land when the flush is refused"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join(conflicted.as_str())).unwrap(),
            "theirs"
        );
        // And the staging overlay survives, so the caller can retry.
        assert_eq!(store.read(&innocent).unwrap(), "unrelated");
    }

    /// How long a thread that is expected to be held up is watched before
    /// the test goes on: on correct code it is still waiting however slow
    /// the machine is.
    const STILL_WAITING: std::time::Duration = std::time::Duration::from_millis(300);
    /// How long anything that must finish may take.
    const WATCHDOG: std::time::Duration = std::time::Duration::from_secs(30);

    /// Every file and directory below `dir`, sorted.
    fn everything(dir: &std::path::Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.extend(everything(&path));
            }
            found.push(path);
        }
        found.sort();
        found
    }

    #[test]
    fn a_flush_that_cannot_prepare_changes_nothing() {
        let (dir, mut store) = setup();
        write_disk(&dir, "kept.md", "kept");
        write_disk(&dir, "removed.md", "removed");
        write_disk(&dir, "zz", "a file where a directory is needed");
        let before = everything(dir.path());
        let path = |path: &str| RelPath::new(path).unwrap();
        store
            .write(&path("kept.md"), "changed".to_string())
            .unwrap();
        store
            .write(&path("new/deep/doc.md"), "new".to_string())
            .unwrap();
        store.delete(&path("removed.md")).unwrap();
        store
            .write(&path("zz/doc.md"), "never".to_string())
            .unwrap();

        assert!(store.commit().is_err());
        assert_eq!(
            everything(dir.path()),
            before,
            "no document, directory or temporary file may be left"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("kept.md")).unwrap(),
            "kept"
        );

        // What was staged still is: with the obstacle gone, it all lands.
        fs::remove_file(dir.path().join("zz")).unwrap();
        store.commit().unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("zz/doc.md")).unwrap(),
            "never"
        );
        assert!(!dir.path().join("removed.md").exists());
    }

    #[test]
    fn a_flush_that_fails_while_applying_is_undone_unseen() {
        let (dir, mut store) = setup();
        let path = |path: &str| RelPath::new(path).unwrap();
        for name in ["a.md", "b.md"] {
            write_disk(&dir, name, "old");
        }
        store.write(&path("a.md"), "new".to_string()).unwrap();
        store.delete(&path("b.md")).unwrap();
        store.write(&path("c/new.md"), "new".to_string()).unwrap();
        store.write(&path("d.md"), "new".to_string()).unwrap();
        let before = everything(dir.path());

        // The fourth change fails, once the other three are on disk and a
        // reader of the first is on its way.
        let (answer, answered) = std::sync::mpsc::channel();
        let reader = FsStore::new(dir.path());
        let mut reader = Some((reader, answer));
        let answered = std::sync::Arc::new(Mutex::new(answered));
        let watched = answered.clone();
        let mut applied = 0;
        let root = dir.path().to_path_buf();
        BEFORE_APPLY_SEAM.set(Some(Box::new(move || {
            applied += 1;
            if applied < 4 {
                return Ok(());
            }
            assert_eq!(fs::read_to_string(root.join("a.md")).unwrap(), "new");
            let (reader, answer) = reader.take().unwrap();
            std::thread::spawn(move || {
                let a = reader.read(&RelPath::new("a.md").unwrap()).unwrap();
                answer.send(a).unwrap();
            });
            assert!(
                watched.lock().unwrap().recv_timeout(STILL_WAITING).is_err(),
                "a reader saw a flush that had not finished"
            );
            Err(std::io::Error::other("the disk is gone"))
        })));
        let failed = store.commit();
        BEFORE_APPLY_SEAM.set(None);

        assert!(failed.unwrap_err().to_string().contains("the disk is gone"));
        let seen = answered.lock().unwrap().recv_timeout(WATCHDOG).unwrap();
        assert_eq!(seen, "old", "a reader saw what a failed flush wrote");
        assert_eq!(everything(dir.path()), before);
        for name in ["a.md", "b.md"] {
            assert_eq!(fs::read_to_string(dir.path().join(name)).unwrap(), "old");
        }

        // What was staged still is.
        store.commit().unwrap();
        assert!(!dir.path().join("b.md").exists());
        assert_eq!(fs::read_to_string(dir.path().join("d.md")).unwrap(), "new");
    }

    /// The files of the `apply_files` tests: a changed, a removed and an
    /// executable one, and a removed one that empties two directories.
    fn incoming() -> Vec<(RelPath, Option<NewFile>)> {
        let file = |content: &str, executable| {
            Some(NewFile {
                content: content.as_bytes().to_vec(),
                executable,
            })
        };
        [
            ("a.md", file("new", false)),
            ("gone/deep/only.md", None),
            ("new/run.sh", file("#!/bin/sh\n", true)),
            ("raw.bin", file("\u{0}\r\n", false)),
            ("removed.md", None),
            ("was/never.md", None),
        ]
        .into_iter()
        .map(|(path, new)| (RelPath::new(path).unwrap(), new))
        .collect()
    }

    fn before_incoming(dir: &TempDir) {
        for name in ["a.md", "removed.md", "gone/deep/only.md", "kept/b.md"] {
            fs::create_dir_all(dir.path().join(name).parent().unwrap()).unwrap();
            write_disk(dir, name, "old");
        }
    }

    #[cfg(unix)]
    fn mode(path: &std::path::Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn files_are_applied_beside_what_is_staged_and_can_be_undone() {
        let (dir, mut store) = setup();
        before_incoming(&dir);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let private = fs::Permissions::from_mode(0o600);
            fs::set_permissions(dir.path().join("a.md"), private).unwrap();
        }
        let before = everything(dir.path());
        store
            .write(&RelPath::new("staged.md").unwrap(), "staged".to_string())
            .unwrap();

        let lock = store.lock_tree().unwrap();
        let applied = store.apply_files(&lock, &incoming()).unwrap();
        let read = |name: &str| fs::read_to_string(dir.path().join(name)).unwrap();
        assert_eq!(read("a.md"), "new");
        assert_eq!(read("raw.bin"), "\u{0}\r\n");
        assert_eq!(read("kept/b.md"), "old");
        for name in ["gone", "removed.md", "was", "staged.md"] {
            assert!(!dir.path().join(name).exists(), "{name}");
        }
        #[cfg(unix)]
        {
            // As the umask lets any new file be.
            fs::write(dir.path().join("kept/probe"), "").unwrap();
            let plain = mode(&dir.path().join("kept/probe"));
            fs::remove_file(dir.path().join("kept/probe")).unwrap();
            assert_eq!(mode(&dir.path().join("a.md")), plain);
            let script = mode(&dir.path().join("new/run.sh"));
            assert_eq!((script & 0o666, script & 0o100), (plain, 0o100));
        }

        applied.undo(&lock).unwrap();
        assert_eq!(everything(dir.path()), before);
        for name in ["a.md", "removed.md", "gone/deep/only.md"] {
            assert_eq!(read(name), "old");
        }
        #[cfg(unix)]
        assert_eq!(mode(&dir.path().join("a.md")), 0o600);

        drop(store.apply_files(&lock, &incoming()).unwrap());
        drop(lock);
        assert_eq!(read("a.md"), "new", "dropping it keeps the files");
        store.commit().unwrap();
        assert_eq!(read("staged.md"), "staged");
    }

    #[test]
    fn applying_files_fails_as_a_whole() {
        let (dir, store) = setup();
        before_incoming(&dir);
        let before = everything(dir.path());
        let lock = store.lock_tree().unwrap();
        for fails_at in 1..=5 {
            let mut applied = 0;
            BEFORE_APPLY_SEAM.set(Some(Box::new(move || {
                applied += 1;
                if applied < fails_at {
                    return Ok(());
                }
                Err(std::io::Error::other("the disk is gone"))
            })));
            let failed = store.apply_files(&lock, &incoming());
            BEFORE_APPLY_SEAM.set(None);
            let failed = failed.err().expect("the disk is gone").to_string();
            assert!(failed.contains("the disk is gone"), "{failed}");
            assert_eq!(everything(dir.path()), before, "failed at {fails_at}");
            for name in ["a.md", "removed.md", "gone/deep/only.md"] {
                assert_eq!(fs::read_to_string(dir.path().join(name)).unwrap(), "old");
            }
        }

        // Something that is found before anything changes: a directory in
        // the place of a file.
        fs::create_dir(dir.path().join("raw.bin")).unwrap();
        let before = everything(dir.path());
        assert!(store.apply_files(&lock, &incoming()).is_err());
        assert_eq!(everything(dir.path()), before);
    }

    /// One file on a disk that ignores case, two on another.
    #[test]
    fn a_name_that_changes_only_in_case_keeps_its_file() {
        for text in ["text", "edited"] {
            let (dir, store) = setup();
            write_disk(&dir, "Doc.md", "text");
            let names = || {
                let entries = fs::read_dir(dir.path()).unwrap();
                let names = entries.map(|entry| entry.unwrap().file_name());
                names.collect::<Vec<_>>()
            };
            let lock = store.lock_tree().unwrap();
            let new = NewFile {
                content: text.as_bytes().to_vec(),
                executable: false,
            };
            let files = [("doc.md", Some(new)), ("Doc.md", None)]
                .map(|(path, new)| (RelPath::new(path).unwrap(), new));
            let applied = store.apply_files(&lock, &files).unwrap();
            assert_eq!(names(), ["doc.md"]);
            let found = fs::read_to_string(dir.path().join("doc.md")).unwrap();
            assert_eq!(found, text);

            applied.undo(&lock).unwrap();
            assert_eq!(names(), ["Doc.md"]);
            let found = fs::read_to_string(dir.path().join("Doc.md")).unwrap();
            assert_eq!(found, "text");
        }
    }

    /// A reader on another thread, sent off before the first change, answers
    /// only once all of them are made.
    #[test]
    fn a_reader_sees_applied_files_together() {
        let (dir, store) = setup();
        before_incoming(&dir);
        let lock = store.lock_tree().unwrap();
        let (answer, answered) = std::sync::mpsc::channel();
        let mut reader = Some((FsStore::new(dir.path()), answer));
        BEFORE_APPLY_SEAM.set(Some(Box::new(move || {
            if let Some((reader, answer)) = reader.take() {
                std::thread::spawn(move || {
                    let a = reader.read(&RelPath::new("a.md").unwrap()).unwrap();
                    let gone = reader.exists(&RelPath::new("removed.md").unwrap());
                    answer.send((a, gone)).unwrap();
                });
                std::thread::sleep(STILL_WAITING);
            }
            Ok(())
        })));
        drop(store.apply_files(&lock, &incoming()).unwrap());
        BEFORE_APPLY_SEAM.set(None);
        let seen = answered.recv_timeout(WATCHDOG).unwrap();
        assert_eq!(seen, ("new".to_string(), false));
    }

    #[test]
    fn two_flushes_of_one_document_cannot_both_pass_verification() {
        // A root without git, where only this process's own lock stands
        // between the check and the rename.
        let (dir, mut first) = setup();
        write_disk(&dir, "doc.md", "old");
        let path = RelPath::new("doc.md").unwrap();
        let mut second = FsStore::new(dir.path());
        for (store, text) in [(&mut first, "first"), (&mut second, "second")] {
            store.read(&path).unwrap();
            store.write(&path, text.to_string()).unwrap();
        }

        let (finished, finish) = std::sync::mpsc::channel();
        let finish = std::sync::Arc::new(Mutex::new(finish));
        let watched = finish.clone();
        let mut second = Some((second, finished));
        AFTER_VERIFY_SEAM.set(Some(Box::new(move || {
            let (mut second, finished) = second.take().unwrap();
            std::thread::spawn(move || finished.send(second.commit()).unwrap());
            let early = watched.lock().unwrap().recv_timeout(STILL_WAITING);
            assert!(early.is_err(), "a second flush ran inside the first's");
            Ok(())
        })));
        let landed = first.commit();
        AFTER_VERIFY_SEAM.set(None);

        landed.unwrap();
        let refused = finish.lock().unwrap().recv_timeout(WATCHDOG).unwrap();
        assert!(matches!(refused, Err(Error::StaleWrite { .. })));
        assert_eq!(
            fs::read_to_string(dir.path().join("doc.md")).unwrap(),
            "first"
        );
    }

    #[test]
    fn a_flush_that_cannot_get_the_lock_is_refused_and_writes_nothing() {
        let (dir, _) = setup();
        let state = TempDir::new().unwrap();
        write_disk(&dir, "doc.md", "old");
        let mut store = FsStore::new(dir.path()).with_lock_dir(state.path());
        let other = FsStore::new(dir.path()).with_lock_dir(state.path());
        let path = RelPath::new("doc.md").unwrap();
        store.write(&path, "new".to_string()).unwrap();

        let held = other.lock_tree().unwrap();
        assert!(matches!(store.commit(), Err(Error::PlanRepoBusy { .. })));
        assert_eq!(
            fs::read_to_string(dir.path().join("doc.md")).unwrap(),
            "old"
        );

        // What was staged still is, and nothing staged needs no lock.
        FsStore::new(dir.path())
            .with_lock_dir(state.path())
            .commit()
            .unwrap();
        drop(held);
        store.commit().unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("doc.md")).unwrap(),
            "new"
        );
    }

    #[test]
    fn a_sessions_own_sequential_flushes_never_trip_the_check() {
        // The AC3 shape in miniature: a clean flush ends the cycle its
        // baselines described, so the next cycle observes disk afresh rather
        // than comparing against a stale read.
        let (dir, mut store) = setup();
        let path = RelPath::new("projects/demo/tasks/a.md").unwrap();

        store.write(&path, "one".to_string()).unwrap();
        store.commit().unwrap();

        let read = store.read(&path).unwrap();
        store.write(&path, format!("{read}-two")).unwrap();
        store.commit().unwrap();

        store.write(&path, "three".to_string()).unwrap();
        store.commit().unwrap();

        assert_eq!(
            fs::read_to_string(dir.path().join(path.as_str())).unwrap(),
            "three"
        );
    }

    #[test]
    fn a_long_lived_store_re_observes_after_each_flush() {
        // A store that outlives one flush — a long-lived host process
        // holding exactly one across many calls — must not stay pinned to
        // what it wrote last time. Otherwise the first
        // external edit to a path this store once wrote would refuse every
        // later write to it forever, including the retry the error message
        // itself recommends.
        let (dir, mut store) = setup();
        let path = RelPath::new("projects/demo/tasks/a.md").unwrap();

        // Cycle 1: this store writes the path and flushes.
        store.write(&path, "mine-one".to_string()).unwrap();
        store.commit().unwrap();

        // Someone else edits it between cycles.
        other_session_writes(&dir, path.as_str(), "theirs");

        // Cycle 2: a fresh read observes their content, and a write derived
        // from that read is legitimate — nothing changed between the read and
        // this flush.
        let current = store.read(&path).unwrap();
        assert_eq!(current, "theirs");
        store.write(&path, format!("{current}+mine")).unwrap();
        store.commit().unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join(path.as_str())).unwrap(),
            "theirs+mine"
        );

        // And the recovery path stays open: a third cycle after another
        // external edit works the same way, rather than wedging permanently.
        other_session_writes(&dir, path.as_str(), "theirs-again");
        let current = store.read(&path).unwrap();
        store.write(&path, format!("{current}+mine")).unwrap();
        store.commit().unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join(path.as_str())).unwrap(),
            "theirs-again+mine"
        );
    }

    #[test]
    fn a_stale_write_is_still_refused_on_a_reused_store() {
        // The flush-scoped baseline must not become a way to lose the
        // protection: within one cycle on a store that has already flushed
        // once, a genuine drift is still caught.
        let (dir, mut store) = setup();
        let path = RelPath::new("projects/demo/tasks/a.md").unwrap();

        store.write(&path, "mine-one".to_string()).unwrap();
        store.commit().unwrap();

        // Cycle 2: read, then someone else lands an edit before this flush.
        let current = store.read(&path).unwrap();
        store.write(&path, format!("{current}+mine")).unwrap();
        other_session_writes(&dir, path.as_str(), "theirs");

        let err = store.commit().unwrap_err();
        assert_eq!(stale_write_item(err), "task/a");
        assert_eq!(
            fs::read_to_string(dir.path().join(path.as_str())).unwrap(),
            "theirs"
        );
    }

    #[test]
    fn a_create_racing_another_create_on_the_same_path_is_refused() {
        // A create only ever probes for existence; recording that probe is
        // what makes the second creator lose rather than silently clobber.
        let (dir, mut store) = setup();
        let path = RelPath::new("projects/demo/tasks/new.md").unwrap();

        assert!(!store.exists(&path));
        store.write(&path, "mine".to_string()).unwrap();

        other_session_writes(&dir, path.as_str(), "theirs");

        let err = store.commit().unwrap_err();
        assert_eq!(stale_write_item(err), "task/new");
    }

    #[test]
    fn a_delete_racing_an_edit_is_refused() {
        let (dir, mut store) = setup();
        let path = RelPath::new("projects/demo/tasks/doomed.md").unwrap();
        write_disk(&dir, path.as_str(), "original");

        store.delete(&path).unwrap();
        other_session_writes(&dir, path.as_str(), "edited by someone else");

        let err = store.commit().unwrap_err();
        assert_eq!(stale_write_item(err), "task/doomed");
        assert!(
            dir.path().join(path.as_str()).exists(),
            "the other session's edit must not be destroyed"
        );
    }

    #[test]
    fn a_byte_identical_concurrent_write_is_not_a_conflict() {
        // There is no lost update when both sessions produced the same bytes.
        let (dir, mut store) = setup();
        let path = RelPath::new("projects/demo/tasks/a.md").unwrap();
        write_disk(&dir, path.as_str(), "same");

        store.read(&path).unwrap();
        store.write(&path, "mine".to_string()).unwrap();
        other_session_writes(&dir, path.as_str(), "same");

        store.commit().unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join(path.as_str())).unwrap(),
            "mine"
        );
    }

    #[test]
    fn an_index_write_is_checked_like_any_other_path() {
        // rdm has no generated-path class: an `INDEX.md` is an ordinary file.
        // A read-then-write of one is refused after a concurrent overwrite,
        // exactly like any authored document.
        let (dir, mut store) = setup();
        let root_index = RelPath::new("INDEX.md").unwrap();
        write_disk(&dir, root_index.as_str(), "old root");

        store.read(&root_index).unwrap();
        store.write(&root_index, "new root".to_string()).unwrap();
        other_session_writes(&dir, root_index.as_str(), "their root");

        let err = store.commit().unwrap_err();
        assert!(
            matches!(&err, Error::StaleWrite { path, .. } if path == "INDEX.md"),
            "a read-then-write of INDEX.md must be refused like any other \
             overwritten path, got {err:?}"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("INDEX.md")).unwrap(),
            "their root",
            "the refusal must leave the other session's content in place"
        );

        // The other direction, and the shape the retired `rdm index` used to
        // take: a blind write of a path never read, with nothing overwriting
        // it in between, so the write lands. This is the case removing the
        // exemption must not brick. Note a blind write is NOT baseline-free —
        // `write` records whatever is on disk at write time (see `Store::write`
        // above) — so an index-shaped write is guarded from that instant,
        // exactly like any other blind write.
        let (dir2, mut store2) = setup();
        let project_index = RelPath::new("projects/demo/INDEX.md").unwrap();
        write_disk(&dir2, project_index.as_str(), "old project");
        store2
            .write(&project_index, "new project".to_string())
            .unwrap();
        store2.commit().unwrap();
        assert_eq!(
            fs::read_to_string(dir2.path().join(project_index.as_str())).unwrap(),
            "new project",
            "an uncontested index regeneration must still land"
        );
    }

    #[test]
    fn an_unreadable_target_fails_open_rather_than_bricking_the_mutation() {
        // A path whose baseline could not be observed is skipped: the check
        // exists to prevent lost updates, never to become a new way to wedge
        // an unrelated write.
        let (dir, mut store) = setup();
        let path = RelPath::new("projects/demo/tasks/weird.md").unwrap();
        // A directory where a file is expected: `read_to_string` fails with
        // something other than NotFound, so the baseline is `Unknown`.
        fs::create_dir_all(dir.path().join(path.as_str())).unwrap();

        assert!(store.read(&path).is_err());
        store.write(&path, "content".to_string()).unwrap();

        // The flush is attempted rather than refused. Whether the rename
        // succeeds over a directory is the filesystem's business; what
        // matters here is that the *precondition* did not reject it.
        let flushed = store.commit();
        assert!(
            !matches!(flushed, Err(Error::StaleWrite { .. })),
            "an Unknown baseline must be skipped, not treated as drift"
        );
    }

    #[test]
    fn a_staged_read_does_not_overwrite_the_first_touch_baseline() {
        // First touch wins. If a later read served from the overlay re-seeded
        // the baseline, the flush would compare this process's own staged
        // content against itself and never detect anything.
        let (dir, mut store) = setup();
        let path = RelPath::new("projects/demo/tasks/a.md").unwrap();
        write_disk(&dir, path.as_str(), "original");

        store.read(&path).unwrap();
        store.write(&path, "mine".to_string()).unwrap();
        assert_eq!(store.read(&path).unwrap(), "mine"); // served from overlay

        other_session_writes(&dir, path.as_str(), "theirs");

        assert!(
            store.commit().is_err(),
            "the baseline must still be the original disk content"
        );
    }

    #[test]
    fn discard_clears_baselines_along_with_staging() {
        // Baselines describe reads that fed the discarded writes; keeping
        // them would make a later flush compare against an observation this
        // store has disowned.
        let (dir, mut store) = setup();
        let path = RelPath::new("projects/demo/tasks/a.md").unwrap();
        write_disk(&dir, path.as_str(), "original");

        store.read(&path).unwrap();
        store.write(&path, "abandoned".to_string()).unwrap();
        store.discard();

        other_session_writes(&dir, path.as_str(), "theirs");

        // A fresh read-modify-write after the discard is legitimate.
        let current = store.read(&path).unwrap();
        assert_eq!(current, "theirs");
        store.write(&path, format!("{current}+mine")).unwrap();
        store.commit().unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join(path.as_str())).unwrap(),
            "theirs+mine"
        );
    }

    #[test]
    fn a_cloned_store_gets_its_own_baselines() {
        let (dir, mut store) = setup();
        let path = RelPath::new("projects/demo/tasks/a.md").unwrap();
        write_disk(&dir, path.as_str(), "original");
        store.read(&path).unwrap();

        let mut clone = store.clone();
        // The clone inherits the observation but not the identity: writing
        // through the clone must not disturb the original's baselines.
        clone.write(&path, "via clone".to_string()).unwrap();
        clone.commit().unwrap();

        // The original still believes it saw "original", so its own write is
        // correctly refused as stale.
        store.write(&path, "via original".to_string()).unwrap();
        assert!(store.commit().is_err());
    }

    #[test]
    fn staged_paths_carries_the_digest_of_the_content_about_to_flush() {
        let (_dir, mut store) = setup();
        let write = RelPath::new("a.md").unwrap();
        store.write(&write, "hello".to_string()).unwrap();

        let staged = store.staged_paths();
        assert_eq!(staged.len(), 1);
        assert_eq!(staged[0].0, write);
        assert_eq!(staged[0].1, JournalKind::Write);
        assert_eq!(
            staged[0].2.as_deref(),
            Some(content_digest("hello").as_str())
        );
    }

    #[test]
    fn staged_paths_reports_no_digest_for_a_delete() {
        let (dir, mut store) = setup();
        write_disk(&dir, "gone.md", "x");
        store.delete(&RelPath::new("gone.md").unwrap()).unwrap();

        let staged = store.staged_paths();
        assert_eq!(staged.len(), 1);
        assert_eq!(staged[0].1, JournalKind::Delete);
        assert_eq!(staged[0].2, None, "a delete has no bytes to identify");
    }

    #[test]
    fn write_after_delete_resurrects_file() {
        let (dir, mut store) = setup();
        write_disk(&dir, "f.md", "original");
        store.delete(&RelPath::new("f.md").unwrap()).unwrap();
        store
            .write(&RelPath::new("f.md").unwrap(), "resurrected".to_string())
            .unwrap();
        assert_eq!(
            store.read(&RelPath::new("f.md").unwrap()).unwrap(),
            "resurrected"
        );
    }
}
