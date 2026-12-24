//! [`HistoryIndex`]: the last commit of every path, kept between calls.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::mem;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use rdm_kernel::commit_log::{CommitLog, LoggedCommit};
use rdm_kernel::error::{Error, Result};
use rdm_kernel::store::{RelPath, Revision, Stamp, Store};

/// The last commit of every path of a plan repo, kept between the calls of a
/// process that makes many.
///
/// A caller that serves many calls over one plan repo — a server — keeps one
/// over the repo's [`CommitLog`] and hands it to each call with
/// [`Ports::with_history`](crate::Ports::with_history); then
/// [`Host::last_changes`](crate::Host::last_changes) answers from it. A clone
/// is the same index.
///
/// **The history is walked once**, on a thread of its own, begun by
/// [`start`](Self::start) or by the first read. No read waits for that walk:
/// until it is done, reads answer [`LastChanges::Reading`]. When HEAD has
/// moved on since, the next read takes in the new commits alone and answers
/// with them. When HEAD has moved to a commit that does not descend from the
/// one before, everything is dropped and walked again as the first time.
///
/// **An answer is never of another HEAD** than the one its read found.
///
/// **The last commit of a path** is the newest entry of the path's own
/// history as `git log -- <path>` simplifies it. From HEAD, a commit that has
/// at the path what one of its parents has is passed by, to the first such
/// parent; the commit the walk ends at, which differs from every parent
/// there, is the last. Which paths are the same document is the caller's to
/// say.
///
/// Reads run concurrently. Two that find HEAD moved on take turns, and the
/// second finds the first one's work done.
#[derive(Clone)]
pub struct HistoryIndex {
    shared: Arc<Shared>,
}

/// What [`HistoryIndex::read`] answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LastChanges {
    /// There is no index. [`HistoryIndex::read`] never answers this: it is
    /// what a host without one says.
    NotIndexed,
    /// The history is being walked; the answer is not known yet.
    Reading,
    /// The answers: one for each document asked, in the order asked.
    Known(Vec<LastChange>),
}

/// The last change of one document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastChange {
    /// The last commit that changed it, which may have deleted it; `None`
    /// when no commit has.
    pub commit: Option<Revision>,
    /// Whether what is stored now differs from what is committed: the
    /// document was written, moved or deleted since, by anyone.
    pub uncommitted: bool,
}

struct Shared {
    log: Arc<dyn CommitLog>,
    /// Held only to look at it or to set it.
    state: Mutex<State>,
    /// The commits read so far. Who holds it has the *update turn*: the
    /// history is read further, and the state set to an answer, by nobody
    /// else. Taken before `state` when both are.
    walked: Mutex<Walked>,
    /// The content id of each file read, under the stamp it was read at. Held
    /// only for a lookup or an update.
    files: Mutex<HashMap<RelPath, (Stamp, String)>>,
}

enum State {
    /// Nothing was walked, or it failed and was reported.
    Idle,
    /// A thread is walking the whole history.
    Reading,
    /// The answers for one HEAD.
    Ready(Arc<Answers>),
    /// The walk failed, which the next read reports.
    Failed(Error),
}

/// What the state means for a read that found HEAD at one commit.
enum Look {
    Answers(Arc<Answers>),
    Reading,
    /// The answers are of another HEAD.
    Behind,
}

/// The last commit of every path, as of one HEAD.
#[derive(Default)]
struct Answers {
    /// `None` before the first commit.
    head: Option<String>,
    last: HashMap<Arc<str>, Last>,
}

struct Last {
    commit: Arc<Revision>,
    /// The id of what the commit left there, which HEAD still has; `None`
    /// when it deleted the file.
    content: Option<Arc<str>>,
}

/// Marks the walk failed when its thread panics, so that reads are not
/// answered [`LastChanges::Reading`] for ever.
struct Walking(Arc<Shared>);

impl Drop for Walking {
    fn drop(&mut self) {
        if thread::panicking() {
            *self.0.state() = State::Failed(Error::Git(
                "reading the plan repo's history stopped on a bug in rdm".to_string(),
            ));
        }
    }
}

impl fmt::Debug for HistoryIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryIndex").finish_non_exhaustive()
    }
}

impl HistoryIndex {
    /// An index over `log`, which nothing has read yet.
    #[must_use]
    pub fn new(log: Arc<dyn CommitLog>) -> HistoryIndex {
        HistoryIndex {
            shared: Arc::new(Shared {
                log,
                state: Mutex::new(State::Idle),
                walked: Mutex::default(),
                files: Mutex::default(),
            }),
        }
    }

    /// Begins the walk of the whole history on a thread of its own, unless
    /// one has begun, and returns at once. A failure is what the next
    /// [`read`](Self::read) returns.
    pub fn start(&self) {
        let mut state = self.shared.state();
        if matches!(*state, State::Idle) {
            *state = State::Reading;
            drop(state);
            self.walk();
        }
    }

    /// The last change of each of `documents`, each given as the paths it may
    /// be stored at, one for each layout of its kind in declaration order.
    ///
    /// Of the last commits of those paths the latest by commit time is the
    /// document's, the later path's when two are equal. The document is
    /// uncommitted when `store` has other content at any of the paths than
    /// HEAD has; what `store` has staged counts.
    ///
    /// Finding HEAD where it was costs one lookup of HEAD and one of each
    /// file's stamp. When it has moved on, this reads the new commits first.
    ///
    /// # Errors
    ///
    /// What the log returned: a walk that failed is reported by one read, and
    /// the one after it begins another; new commits that could not be read
    /// are read again by the next. Also what [`Store::stamp`] and
    /// [`Store::read`] return for any reason but the file's absence.
    pub fn read(&self, store: &impl Store, documents: &[Vec<RelPath>]) -> Result<LastChanges> {
        let Some(answers) = self.answers()? else {
            return Ok(LastChanges::Reading);
        };
        let changes = documents.iter().map(|paths| {
            let commit = paths
                .iter()
                .filter_map(|path| answers.last.get(path.as_str()))
                .map(|last| &last.commit)
                // The last of equal ones.
                .max_by_key(|commit| commit.committed_at)
                .map(|commit| Revision::clone(commit));
            let mut uncommitted = false;
            for path in paths {
                let committed = answers
                    .last
                    .get(path.as_str())
                    .and_then(|last| last.content.as_deref());
                if self.shared.content(store, path)?.as_deref() != committed {
                    uncommitted = true;
                    break;
                }
            }
            Ok(LastChange {
                commit,
                uncommitted,
            })
        });
        changes.collect::<Result<_>>().map(LastChanges::Known)
    }

    /// The answers for HEAD as it is now, `None` while they are being read.
    fn answers(&self) -> Result<Option<Arc<Answers>>> {
        let shared = &*self.shared;
        let Some(head) = shared.log.head()? else {
            return Ok(Some(Arc::default()));
        };
        match self.look(&head)? {
            Look::Answers(answers) => return Ok(Some(answers)),
            Look::Reading => return Ok(None),
            Look::Behind => {}
        }

        let mut walked = shared.turn();
        // Another read may have moved the index on, or HEAD may have moved,
        // while this one waited.
        let Some(head) = shared.log.head()? else {
            return Ok(Some(Arc::default()));
        };
        match self.look(&head)? {
            Look::Answers(answers) => return Ok(Some(answers)),
            Look::Reading => return Ok(None),
            Look::Behind => {}
        }
        let follows = match &walked.head {
            Some(old) if shared.log.is_ancestor(old, &head)? => {
                let new = shared.log.commits(&head, Some(old))?;
                walked.append(&head, new)
            }
            _ => false,
        };
        if follows {
            let answers = Arc::new(walked.answers());
            *shared.state() = State::Ready(answers.clone());
            return Ok(Some(answers));
        }
        // The walk builds its own, and takes the turn only to put it here, so
        // that a read waiting for the turn does not wait for the walk.
        *walked = Walked::default();
        *shared.state() = State::Reading;
        drop(walked);
        self.walk();
        Ok(None)
    }

    /// What the state says to a read that found HEAD at `head`, having begun
    /// the walk when nothing has.
    fn look(&self, head: &str) -> Result<Look> {
        let mut state = self.shared.state();
        match &*state {
            State::Ready(answers) if answers.head.as_deref() == Some(head) => {
                Ok(Look::Answers(answers.clone()))
            }
            State::Ready(_) => Ok(Look::Behind),
            State::Reading => Ok(Look::Reading),
            State::Idle => {
                *state = State::Reading;
                drop(state);
                self.walk();
                Ok(Look::Reading)
            }
            State::Failed(_) => match mem::replace(&mut *state, State::Idle) {
                State::Failed(error) => Err(error),
                _ => Ok(Look::Reading),
            },
        }
    }

    /// Walks the whole history on a thread of its own. The state is
    /// [`State::Reading`] already.
    fn walk(&self) {
        let walking = Walking(self.shared.clone());
        let spawned = thread::Builder::new()
            .name("history-index".to_string())
            .spawn(move || walking.0.walk());
        if let Err(error) = spawned {
            *self.shared.state() = State::Failed(Error::Io(error));
        }
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn turn(&self) -> MutexGuard<'_, Walked> {
        self.walked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn files(&self) -> MutexGuard<'_, HashMap<RelPath, (Stamp, String)>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads every commit HEAD reaches and sets the state to what came of it.
    fn walk(&self) {
        let next = match self.whole() {
            Ok(Some((read, answers))) => {
                let mut walked = self.turn();
                *walked = read;
                *self.state() = State::Ready(Arc::new(answers));
                return;
            }
            // No commit yet, which a read finds out without a walk.
            Ok(None) => State::Idle,
            Err(error) => State::Failed(error),
        };
        *self.state() = next;
    }

    fn whole(&self) -> Result<Option<(Walked, Answers)>> {
        let Some(head) = self.log.head()? else {
            return Ok(None);
        };
        let mut read = Walked::default();
        read.append(&head, self.log.commits(&head, None)?);
        let answers = read.answers();
        Ok(Some((read, answers)))
    }

    /// The content id of the file at `path` in `store`; `None` when there is
    /// none. A file whose stamp is the one it had when it was last read is
    /// not read again.
    fn content(&self, store: &impl Store, path: &RelPath) -> Result<Option<String>> {
        let Some(stamp) = store.stamp(path)? else {
            self.files().remove(path);
            return Ok(None);
        };
        if let Some((kept, content)) = self.files().get(path)
            && *kept == stamp
        {
            return Ok(Some(content.clone()));
        }
        let text = match store.read(path) {
            Ok(text) => text,
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let content = self.log.content_id(&text)?;
        // A stamp of the content is of what was read, which may have changed
        // since the stamp was taken.
        let stamp = match stamp {
            Stamp::Content(_) => Stamp::of(&text),
            metadata => metadata,
        };
        self.files().insert(path.clone(), (stamp, content.clone()));
        Ok(Some(content))
    }
}

/// The commits read so far, each after its parents, with paths and parents
/// as numbers.
#[derive(Default)]
struct Walked {
    /// The commit they were read from.
    head: Option<String>,
    commits: Vec<Commit>,
    /// Each commit's place in `commits`, by id.
    places: HashMap<String, usize>,
    paths: Vec<Arc<str>>,
    /// Each path's place in `paths`.
    numbers: HashMap<Arc<str>, usize>,
}

struct Commit {
    revision: Arc<Revision>,
    /// Where each parent is. `None` for one that was not read.
    parents: Vec<Option<usize>>,
    /// What differs from the first parent, and what this commit has there.
    changes: Vec<(usize, Option<Arc<str>>)>,
    /// The paths that differ from each later parent.
    others: Vec<HashSet<usize>>,
}

/// Which commit a path's chain has come to, while the commits are gone
/// through from HEAD.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// The one most paths are at, which goes from HEAD through first parents.
    Main,
    /// Another one, which lists it.
    Side,
    /// Its last.
    Found,
}

impl Walked {
    /// Adds `new`, the commits `head` reaches beyond those there are, and
    /// says whether every parent of theirs is known.
    ///
    /// One is not when a shallow history was deepened since the first walk,
    /// so that commits the log takes as read never were.
    fn append(&mut self, head: &str, new: Vec<LoggedCommit>) -> bool {
        let mut complete = true;
        for commit in new {
            let parents: Vec<Option<usize>> = commit
                .parents
                .iter()
                .map(|parent| self.places.get(parent).copied())
                .collect();
            complete &= parents.iter().all(Option::is_some);
            let mut changes = commit.changes.into_iter();
            let first = changes.next().unwrap_or_default();
            let first = first
                .into_iter()
                .map(|change| (self.number(change.path), change.content.map(Arc::from)))
                .collect();
            let others = changes
                .map(|changes| {
                    let paths = changes.into_iter();
                    paths.map(|change| self.number(change.path)).collect()
                })
                .collect();
            self.places
                .insert(commit.revision.sha.clone(), self.commits.len());
            self.commits.push(Commit {
                revision: Arc::new(commit.revision),
                parents,
                changes: first,
                others,
            });
        }
        self.head = Some(head.to_string());
        complete
    }

    fn number(&mut self, path: String) -> usize {
        if let Some(&number) = self.numbers.get(path.as_str()) {
            return number;
        }
        let path: Arc<str> = Arc::from(path);
        let number = self.paths.len();
        self.paths.push(path.clone());
        self.numbers.insert(path, number);
        number
    }

    /// The last commit of every path, from HEAD.
    ///
    /// Every path's chain starts at HEAD. A commit is looked at after every
    /// commit it is a parent of, so whatever chain comes to it has come by
    /// then. Only the paths a commit changes are looked at one by one: the
    /// others go on to its first parent together. So the work is proportional
    /// to the changes there are, however many paths have none.
    fn answers(&self) -> Answers {
        let mut last = HashMap::with_capacity(self.paths.len());
        let mut places = vec![Place::Main; self.paths.len()];
        let mut main = self
            .head
            .as_ref()
            .and_then(|head| self.places.get(head))
            .copied();
        // The paths at each commit that is not the main one.
        let mut sides: HashMap<usize, HashSet<usize>> = HashMap::new();
        for (at, commit) in self.commits.iter().enumerate().rev() {
            let mut here = sides.remove(&at).unwrap_or_default();
            let is_main = main == Some(at);
            if is_main {
                for path in here.drain() {
                    places[path] = Place::Main;
                }
            } else if here.is_empty() {
                continue;
            }
            for (path, content) in &commit.changes {
                let is_here = if is_main {
                    places[*path] == Place::Main
                } else {
                    here.remove(path)
                };
                if !is_here {
                    continue;
                }
                let same = commit.others.iter().position(|other| !other.contains(path));
                let Some(same) = same else {
                    places[*path] = Place::Found;
                    last.insert(
                        self.paths[*path].clone(),
                        Last {
                            commit: commit.revision.clone(),
                            content: content.clone(),
                        },
                    );
                    continue;
                };
                places[*path] = Place::Side;
                if let Some(parent) = commit.parents.get(same + 1).copied().flatten() {
                    sides.entry(parent).or_default().insert(*path);
                }
            }
            let first = commit.parents.first().copied().flatten();
            if is_main {
                main = first;
            } else if let Some(first) = first
                && !here.is_empty()
            {
                let there = sides.entry(first).or_default();
                if there.len() < here.len() {
                    mem::swap(there, &mut here);
                }
                there.extend(here);
            }
        }
        Answers {
            head: self.head.clone(),
            last,
        }
    }
}
