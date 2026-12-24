//! Two file locks, for two kinds of critical section.
//!
//! - [`FileLock`] is the kernel's own exclusive lock on a file, held for as
//!   long as the guard lives. It **excludes**: whoever cannot have it within
//!   the wait does not have it, and must not go on. It has three callers. The
//!   filesystem store's tree lock (`<git-dir>/rdm/tree.lock`) is what a
//!   flush holds from its content check until its journal record, and a
//!   commit or a discard of the git store for as long as it needs the
//!   working tree to hold still. Nothing sits underneath to catch a second
//!   writer there, so the store refuses the write
//!   ([`Error::PlanRepoBusy`](crate::Error::PlanRepoBusy)) rather than
//!   proceed without it. The git store's sync lock
//!   (`<git-dir>/rdm/sync.lock`) is what a fetch, a pull or a push holds
//!   while it talks to a remote, and a second one is refused
//!   ([`SyncError::Busy`](crate::SyncError::Busy)). It comes before the tree
//!   lock, and whoever only writes, commits or discards never takes it. The
//!   agent launcher (`rdm-ext-agents`) holds one in the user's state
//!   directory while it changes its records of sessions, so that one label
//!   names one session. It guards no store and meets none of the other locks.
//! - [`AdvisoryLock`] is a best-effort, age-bounded lock file. Its one
//!   caller is the scoped-commit path, around read-HEAD → build-tree →
//!   update-ref, against another program's commits: rdm's own are already
//!   apart, by the tree lock. It is advisory by construction: failing to
//!   take it proceeds anyway rather than erroring, because the
//!   compare-and-swap on HEAD underneath is the correctness mechanism and
//!   the lock only narrows the window in the common case.
//!
//! The session journal takes a kernel lock too, shared for an append and
//! exclusive for a compaction, on a lock file and in a function of its own
//! (see `crate::session::journal`).
//!
//! # Taking a stale advisory lock over
//!
//! Age-bounded takeover has one consequence a guard has to account for on
//! its own: a holder whose critical section outruns `stale_after` can be
//! dispossessed while still running, and is never told. So every guard
//! records an ownership token in its lock file and, on release, deletes the
//! file only while it still carries that token — releasing a dispossessed
//! guard must never hand the lock to a third party while the successor
//! believes it holds it. [`FileLock`] has no takeover to account for: the
//! kernel releases it when its holder ends, however it ends.
//!
//! The *durations* stay with the caller in both cases, since the callers
//! shorten them under `cfg(test)`.
//!
//! # Why this touches the filesystem directly
//!
//! This module is category (b) of the direct-I/O carve-out in PRINCIPLE-1
//! (`docs/standards/layering.md`) — *out-of-band coordination state*. It is
//! mechanism, not plan data: it knows no domain type, holds no
//! [`Store`](crate::store::Store), and its lock files live outside the plan
//! tree and are never committed.
//!
//! The locks of a plan repo cannot route through a `Store` even in
//! principle: they guard its flushes, commits and syncs, and the tree lock,
//! taken through the flush it guards, would be circular. That is not the
//! reason for the agent launcher's lock, which has no store it could go
//! through: it guards records of one machine, outside every plan repo, whose
//! direct I/O is `rdm-ext-agents`' own carve-out in the same section.

use std::fs::{File, TryLockError};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// How often a contended [`FileLock`] is tried again.
const FILE_LOCK_POLL: Duration = Duration::from_millis(10);

/// An exclusive lock on a file, released on drop — and by the kernel when
/// the process that holds it ends, however it ends.
///
/// It excludes every other holder of a lock on the same path: in another
/// process, on another thread, or taken twice by one thread, which would
/// then wait for itself. The lock file is created when it is missing and
/// never removed: a process that locked a removed file would hold a lock
/// that excludes nobody.
#[derive(Debug)]
pub struct FileLock {
    /// The lock is this open file's, and ends when it is closed.
    _file: File,
}

impl FileLock {
    /// Takes the lock at `path`, creating the file and its directory when
    /// they are missing, and waiting up to `wait` for another holder.
    /// `None` when that wait ran out: the caller does not have the lock.
    ///
    /// On a filesystem that has no locks the guard excludes nobody.
    ///
    /// # Errors
    ///
    /// The I/O error when the lock file cannot be created or opened.
    pub fn acquire(path: &Path, wait: Duration) -> std::io::Result<Option<FileLock>> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let deadline = Instant::now() + wait;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Some(FileLock { _file: file })),
                Err(TryLockError::WouldBlock) => {
                    if Instant::now() >= deadline {
                        return Ok(None);
                    }
                    std::thread::sleep(FILE_LOCK_POLL);
                }
                Err(TryLockError::Error(err)) if err.kind() == ErrorKind::Interrupted => {}
                Err(TryLockError::Error(_)) => return Ok(Some(FileLock { _file: file })),
            }
        }
    }
}

/// A held (or deliberately unheld) advisory lock, released on drop.
///
/// [`AdvisoryLock::held`] reports which: an unheld guard is the degraded
/// "proceed anyway" case, not an error.
#[derive(Debug)]
pub struct AdvisoryLock {
    path: Option<PathBuf>,
    /// The bytes written into the lock file when this guard created it.
    ///
    /// Ownership evidence. Age-bounded takeover means a guard can stop holding
    /// its lock without ever being told, so "the lock file exists" says
    /// nothing; "the lock file still contains *my* token" does.
    token: String,
}

/// Mints a token unique to one guard.
///
/// Uniqueness has to hold across processes (two `rdm` runs on one repo) and
/// within one (two guards on different lock files, or the same file in
/// sequence), so it combines the process id, the wall clock, and a
/// process-global counter. It is evidence of identity only — nothing reads it
/// back for meaning — so a clock that jumps costs nothing.
fn mint_token() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("rdm-lock {} {nanos} {seq}\n", std::process::id())
}

impl AdvisoryLock {
    /// Tries to take the lock file at `path`, waiting up to `wait` for a
    /// contended one and taking over any lock older than `stale_after`.
    ///
    /// Never errors and never blocks past `wait`: every failure mode — an
    /// uncreatable parent directory, a live holder, an expired deadline —
    /// degrades to an unheld guard so the caller proceeds unlocked.
    ///
    /// # Panics
    ///
    /// Never.
    pub fn acquire(path: PathBuf, wait: Duration, stale_after: Duration) -> Self {
        let token = mint_token();
        if let Some(parent) = path.parent()
            && std::fs::create_dir_all(parent).is_err()
        {
            return Self::unheld(token);
        }
        let deadline = Instant::now() + wait;
        loop {
            match std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&path)
            {
                Ok(mut file) => {
                    // The token is what later lets this guard tell its own
                    // lock from a successor's. A guard that cannot record it
                    // could never answer `still_held`, so it releases the file
                    // and degrades to unheld rather than holding a lock whose
                    // ownership it cannot prove.
                    if file.write_all(token.as_bytes()).is_err() || file.flush().is_err() {
                        drop(file);
                        let _ = std::fs::remove_file(&path);
                        return Self::unheld(token);
                    }
                    return Self {
                        path: Some(path),
                        token,
                    };
                }
                Err(_) => {
                    // Age-bounded takeover: a lock left by a killed process
                    // must never block a deadline-bounded caller forever.
                    let stale = std::fs::metadata(&path)
                        .and_then(|md| md.modified())
                        .map(|m| m.elapsed().map(|d| d > stale_after).unwrap_or(false))
                        .unwrap_or(false);
                    if stale {
                        let _ = std::fs::remove_file(&path);
                        continue;
                    }
                    if Instant::now() >= deadline {
                        return Self::unheld(token);
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
    }

    /// An acquisition that did not take the lock.
    fn unheld(token: String) -> Self {
        Self { path: None, token }
    }

    /// Returns whether this guard actually took the lock.
    ///
    /// Answers a question about *acquisition*, not about the present: a
    /// guard that took the lock can have been dispossessed since by an
    /// age-based takeover, which is why release re-checks ownership before
    /// deleting anything.
    #[must_use]
    pub fn held(&self) -> bool {
        self.path.is_some()
    }

    /// Returns whether the lock this guard took is still the one on disk.
    ///
    /// [`AdvisoryLock::acquire`] takes over a lock file older than
    /// `stale_after` without any evidence that its holder released or died,
    /// so a holder whose critical section outruns `stale_after` can be
    /// dispossessed while still running. This is what `Drop` asks before
    /// deleting the lock file, so that a dispossessed guard releases nothing
    /// that is no longer its own. Always `false` for a guard that never took
    /// the lock.
    fn still_held(&self) -> bool {
        let Some(path) = self.path.as_deref() else {
            return false;
        };
        std::fs::read(path).is_ok_and(|found| found == self.token.as_bytes())
    }

    /// Returns the lock file this guard holds, if any.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
}

impl Drop for AdvisoryLock {
    fn drop(&mut self) {
        // Only release a lock file that is still this guard's own. Deleting a
        // successor's file after a staleness takeover would hand the lock to a
        // third party while the successor believed it held it.
        let held = self.still_held();
        if let Some(path) = self.path.take()
            && held
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    const WAIT: Duration = Duration::from_millis(80);
    const STALE: Duration = Duration::from_secs(30);

    fn lock_path(dir: &TempDir) -> PathBuf {
        dir.path().join("sub").join("x.lock")
    }

    #[test]
    fn a_file_lock_excludes_another_holder_until_dropped() {
        let dir = TempDir::new().unwrap();
        let path = lock_path(&dir);
        let held = FileLock::acquire(&path, WAIT).unwrap().expect("it is free");

        let (acquired, waiter) = std::sync::mpsc::channel();
        let waiting = path.clone();
        std::thread::spawn(move || {
            let lock = FileLock::acquire(&waiting, Duration::from_secs(60)).unwrap();
            acquired.send(lock.is_some()).unwrap();
        });
        assert!(
            waiter.recv_timeout(Duration::from_millis(200)).is_err(),
            "a second holder took a lock that is held"
        );

        drop(held);
        assert!(waiter.recv_timeout(Duration::from_secs(30)).unwrap());
        assert!(path.exists(), "the lock file is never removed");
    }

    #[test]
    fn a_contended_file_lock_gives_up_after_its_wait() {
        let dir = TempDir::new().unwrap();
        let path = lock_path(&dir);
        let _held = FileLock::acquire(&path, WAIT).unwrap().expect("it is free");

        let started = Instant::now();
        assert!(FileLock::acquire(&path, WAIT).unwrap().is_none());
        assert!(started.elapsed() >= WAIT);
    }

    #[test]
    fn a_free_lock_is_taken_and_released_on_drop() {
        let dir = TempDir::new().unwrap();
        let path = lock_path(&dir);
        {
            let lock = AdvisoryLock::acquire(path.clone(), WAIT, STALE);
            assert!(lock.held());
            assert!(path.exists());
        }
        assert!(!path.exists(), "dropping the guard must release the lock");
    }

    #[test]
    fn a_fresh_foreign_lock_degrades_to_unheld_after_the_wait() {
        let dir = TempDir::new().unwrap();
        let path = lock_path(&dir);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"held").unwrap();

        {
            let lock = AdvisoryLock::acquire(path.clone(), WAIT, STALE);
            assert!(!lock.held(), "a fresh foreign lock must not be stolen");
        }
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"held",
            "releasing an unheld lock must not delete the holder's file"
        );
    }

    #[test]
    fn a_stale_lock_is_taken_over_immediately() {
        let dir = TempDir::new().unwrap();
        let path = lock_path(&dir);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"pid 1 (killed)").unwrap();
        let when = std::time::SystemTime::now() - (STALE + Duration::from_secs(5));
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(when)
            .unwrap();

        let started = Instant::now();
        let lock = AdvisoryLock::acquire(path.clone(), WAIT, STALE);
        assert!(lock.held(), "a stale lock must be taken over");
        assert!(started.elapsed() < WAIT, "takeover must be immediate");
        assert!(
            lock.still_held(),
            "the taker must have replaced the dead holder's contents with its own token"
        );
        assert_ne!(
            std::fs::read(&path).unwrap(),
            b"pid 1 (killed)".to_vec(),
            "the dead holder's bytes must not survive the takeover"
        );
    }

    #[test]
    fn a_dispossessed_holder_reports_that_it_no_longer_holds_the_lock() {
        // The residual staleness takeover creates by construction: a holder
        // whose critical section outruns `stale_after` keeps its guard while a
        // successor takes the file. `held` cannot see that; `still_held` must.
        let dir = TempDir::new().unwrap();
        let path = lock_path(&dir);
        let first = AdvisoryLock::acquire(path.clone(), WAIT, STALE);
        assert!(first.held() && first.still_held());

        // Age the lock past staleness, then let a second guard take it over.
        let when = std::time::SystemTime::now() - (STALE + Duration::from_secs(5));
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(when)
            .unwrap();
        let second = AdvisoryLock::acquire(path.clone(), WAIT, STALE);

        assert!(second.held() && second.still_held());
        assert!(first.held(), "the first guard still believes it acquired");
        assert!(
            !first.still_held(),
            "but it must be able to discover it was dispossessed"
        );

        drop(first);
        assert!(
            second.still_held(),
            "releasing a dispossessed guard must not delete the successor's lock"
        );
        assert!(path.exists());
    }

    #[test]
    fn two_guards_on_one_path_never_share_a_token() {
        let dir = TempDir::new().unwrap();
        let path = lock_path(&dir);
        let first = AdvisoryLock::acquire(path.clone(), WAIT, STALE);
        let first_bytes = std::fs::read(&path).unwrap();
        drop(first);
        let second = AdvisoryLock::acquire(path.clone(), WAIT, STALE);
        assert!(second.still_held());
        assert_ne!(
            first_bytes,
            std::fs::read(&path).unwrap(),
            "a reused lock path must not hand a released guard's token to its successor"
        );
    }

    #[test]
    fn an_unusable_lock_directory_degrades_to_unheld() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("sub"), b"not a directory").unwrap();
        let lock = AdvisoryLock::acquire(lock_path(&dir), WAIT, STALE);
        assert!(
            !lock.held(),
            "an uncreatable lock directory must degrade to unlocked, never error or hang"
        );
    }
}
