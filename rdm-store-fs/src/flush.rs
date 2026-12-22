//! One flush of the staging overlay, all or nothing: everything that can
//! fail without changing a document is done first ([`Flush::prepare`]), then
//! the files are renamed into place and unlinked ([`Flush::apply`]), and
//! what was done is undone if one of those fails.

use std::collections::HashMap;
use std::fs::{self, Permissions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock, Weak};

use rdm_kernel::error::{Error, Result};
use rdm_kernel::store::{RelPath, StagedEntry, StagedOverlay};
use tempfile::{NamedTempFile, TempPath};

/// How the name of every temporary file a flush or a restore writes next to
/// its target starts. One that is found is no document: its flush is still
/// running, or was killed.
pub const FLUSH_TEMP_PREFIX: &str = ".rdm-flush-";

/// The lock that keeps this process's reads and flushes of one root apart.
pub(crate) type Gate = Arc<RwLock<()>>;

/// The one [`Gate`] of `root` in this process, however the path is spelled.
pub(crate) fn gate(root: &Path) -> Gate {
    static GATES: Mutex<Option<HashMap<PathBuf, Weak<RwLock<()>>>>> = Mutex::new(None);
    let root = canonical(root);
    let mut gates = GATES.lock().unwrap_or_else(PoisonError::into_inner);
    let gates = gates.get_or_insert_with(HashMap::new);
    if let Some(gate) = gates.get(&root).and_then(Weak::upgrade) {
        return gate;
    }
    gates.retain(|_, gate| gate.strong_count() > 0);
    let gate = Gate::default();
    gates.insert(root, Arc::downgrade(&gate));
    gate
}

/// `path` with its longest existing part canonicalised: a root need not
/// exist until its first flush creates it.
fn canonical(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut missing = Vec::new();
    let mut existing = absolute.as_path();
    loop {
        if let Ok(mut found) = fs::canonicalize(existing) {
            found.extend(missing.iter().rev());
            return found;
        }
        let (Some(name), Some(parent)) = (existing.file_name(), existing.parent()) else {
            return absolute;
        };
        missing.push(name);
        existing = parent;
    }
}

/// A file as it was before a flush changed it.
struct Saved {
    content: Vec<u8>,
    permissions: Permissions,
}

/// One change of a flush, ready to be made.
struct Prepared {
    /// The store path, for messages.
    key: String,
    target: PathBuf,
    /// The written text, in the target's directory; `None` for a delete.
    text: Option<TempPath>,
    /// What to put back if the flush fails; `None` when nothing was there.
    saved: Option<Saved>,
}

impl Prepared {
    fn new(root: &Path, key: &str, entry: &StagedEntry, made: &mut Made) -> Result<Option<Self>> {
        let target = if key.is_empty() {
            root.to_path_buf()
        } else {
            root.join(RelPath::new(key)?.as_str())
        };
        let saved = match fs::metadata(&target) {
            Ok(found) if found.is_dir() => {
                return Err(refused(key, "is a directory", io::ErrorKind::IsADirectory));
            }
            Ok(found) => Some(Saved {
                content: fs::read(&target).map_err(|err| at(key, err))?,
                permissions: found.permissions(),
            }),
            Err(err) if absent(&err) => None,
            Err(err) => return Err(at(key, err)),
        };
        if saved.is_none() && matches!(entry, StagedEntry::Delete) {
            return Ok(None);
        }
        let parent = target.parent().unwrap_or(root);
        made.directory(parent).map_err(|err| at(key, err))?;
        // Creating the file also proves that this directory's entries can be
        // changed, which is all a delete needs.
        let mut text = temporary(parent).map_err(|err| at(key, err))?;
        let text = match entry {
            StagedEntry::Write(content) => {
                text.write_all(content.as_bytes())
                    .map_err(|err| at(key, err))?;
                // Closed now: a flush may hold more files than a process may
                // have open.
                Some(text.into_temp_path())
            }
            StagedEntry::Delete => None,
        };
        Ok(Some(Prepared {
            key: key.to_string(),
            target,
            text,
            saved,
        }))
    }

    fn apply(&mut self) -> io::Result<()> {
        #[cfg(test)]
        crate::run_seam(&crate::BEFORE_APPLY_SEAM)?;
        match self.text.take() {
            Some(text) => text.persist(&self.target).map_err(|failed| failed.error),
            None => fs::remove_file(&self.target),
        }
    }

    fn undo(&self) -> io::Result<()> {
        match &self.saved {
            Some(saved) => put(
                &self.target,
                &saved.content,
                Some(saved.permissions.clone()),
            ),
            None => fs::remove_file(&self.target),
        }
    }
}

/// The directories a flush created, removed again unless it is kept.
#[derive(Default)]
struct Made(Vec<PathBuf>);

impl Made {
    /// Creates `dir` and what it needs above it.
    fn directory(&mut self, dir: &Path) -> io::Result<()> {
        let missing: Vec<&Path> = dir
            .ancestors()
            .take_while(|dir| !dir.as_os_str().is_empty() && !dir.is_dir())
            .collect();
        for dir in missing.into_iter().rev() {
            match fs::create_dir(dir) {
                Ok(()) => self.0.push(dir.to_path_buf()),
                // Another process made it meanwhile.
                Err(_) if dir.is_dir() => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        // Innermost first; one that something else was put into stays.
        for dir in self.0.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
}

/// A flush whose every change is ready to be made. Dropping it leaves the
/// disk as it was found.
pub(crate) struct Flush {
    // Dropped before the directories they are in.
    changes: Vec<Prepared>,
    made: Made,
}

impl Flush {
    /// Does everything the flush of `staged` below `root` needs that changes
    /// no document: reads what the targets hold, creates their directories
    /// and writes the new texts to temporary files next to them.
    ///
    /// # Errors
    ///
    /// The first thing that cannot be done, with nothing left on disk.
    pub(crate) fn prepare(root: &Path, staged: &StagedOverlay) -> Result<Flush> {
        let mut flush = Flush {
            changes: Vec::new(),
            made: Made::default(),
        };
        for (key, entry) in staged.iter() {
            let change = Prepared::new(root, key, entry, &mut flush.made)?;
            flush.changes.extend(change);
        }
        Ok(flush)
    }

    /// Makes every change, or none.
    ///
    /// # Errors
    ///
    /// The change that failed, with those before it undone — and, when one
    /// could not be, its path.
    pub(crate) fn apply(mut self) -> Result<()> {
        for next in 0..self.changes.len() {
            let Err(failed) = self.changes[next].apply() else {
                continue;
            };
            let left: Vec<&str> = self.changes[..next]
                .iter()
                .rev()
                .filter(|change| change.undo().is_err())
                .map(|change| change.key.as_str())
                .collect();
            let key = &self.changes[next].key;
            return Err(if left.is_empty() {
                at(key, failed)
            } else {
                Error::Io(io::Error::new(
                    failed.kind(),
                    format!(
                        "{key}: {failed}; undoing the rest of the write failed too, which left \
                         these changed: {}",
                        left.join(", ")
                    ),
                ))
            });
        }
        self.made.0.clear();
        Ok(())
    }
}

/// Replaces the file at `target` with `content` in one step: a reader finds
/// the old file or the new one. An existing file's permissions are kept.
///
/// # Errors
///
/// What creating, writing or renaming the temporary file next to `target`
/// returns; the target is then unchanged.
pub fn replace_file(target: &Path, content: &[u8]) -> io::Result<()> {
    let permissions = fs::metadata(target).ok().map(|found| found.permissions());
    put(target, content, permissions)
}

/// [`replace_file`], with `permissions`, else a new file's.
fn put(target: &Path, content: &[u8], permissions: Option<Permissions>) -> io::Result<()> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(FLUSH_TEMP_PREFIX);
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::PermissionsExt;
        // The process's umask still applies.
        builder.permissions(Permissions::from_mode(0o666))
    };
    let mut file = builder.tempfile_in(target.parent().unwrap_or(Path::new(".")))?;
    file.write_all(content)?;
    if let Some(permissions) = permissions {
        fs::set_permissions(file.path(), permissions)?;
    }
    file.persist(target).map_err(|failed| failed.error)?;
    Ok(())
}

/// A new temporary file in `dir`.
fn temporary(dir: &Path) -> io::Result<NamedTempFile> {
    tempfile::Builder::new()
        .prefix(FLUSH_TEMP_PREFIX)
        .tempfile_in(dir)
}

/// Whether `err` says that there is no such file: it is missing, or its
/// parent is a file.
fn absent(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

/// `err`, naming the document at `key` it was met at.
fn at(key: &str, err: io::Error) -> Error {
    Error::Io(io::Error::new(err.kind(), format!("{key}: {err}")))
}

/// The error of a flush that would write or delete `key`, which `why`.
fn refused(key: &str, why: &str, kind: io::ErrorKind) -> Error {
    Error::Io(io::Error::new(kind, format!("{key} {why}")))
}
