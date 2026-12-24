//! The plan repo's version control beyond its documents: the session's
//! changeset, merges and remotes, as a port a store may offer.
//!
//! A [`VersionedStore`](super::VersionedStore) reads committed history; a
//! store backed by a repository that also keeps a working tree, changesets
//! and remotes offers this port through
//! [`VersionedStore::plan_repo`](super::VersionedStore::plan_repo). The git
//! store implements it; the in-memory and filesystem stores do not. The port
//! is primitives only: what a command does with them — what it reports, when
//! it refuses, which remote it reads — is the caller's.
//!
//! The report types here are file-status lists and counts, with no domain
//! kind: a path is named as the repository names it.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::error::Result;
use crate::session::{ResolvedSession, SessionId, SessionPaths};

/// The kind of file change detected in the working tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileChange {
    /// A new file not present in HEAD.
    Added,
    /// An existing file whose content differs from HEAD.
    Modified,
    /// A file present in HEAD but missing from the working directory.
    Deleted,
}

/// A single file's status in the working tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStatus {
    /// The relative path of the file within the repository.
    pub path: String,
    /// The kind of change detected.
    pub change: FileChange,
}

/// Uncommitted working-tree changes, partitioned into what *this* changeset
/// authored and what some other session left dirty.
///
/// [`PlanRepo::status_report`] returns it: the whole-tree view, where
/// `others` and `unattributed` are always empty, or the changeset view. A
/// shared plan repo can hold several sessions' uncommitted work at once:
/// without this partition a session cannot tell its own edits from a
/// neighbour's, and so cannot predict what its `rdm commit` will land.
///
/// rdm has no generated-path class. Every path here is one some session
/// authored — including a tracked `INDEX.md` left over from a plan repo
/// that predates the removal of `rdm index`, which is an ordinary write
/// like any other.
///
/// # The one rule every consumer follows
///
/// **Gate on [`total`](Self::total) / [`is_clean`](Self::is_clean); report on
/// [`user`](Self::user).**
///
/// An action that rewrites the whole working tree — `rdm commit --all`,
/// `rdm discard --all` — must be gated by the raw truth, so it sees a
/// neighbour's dirt too. But every count and listing shown to a human or an
/// agent comes from `user`, with `others` and `unattributed` surfaced
/// separately and by name so nothing is hidden.
///
/// **One partition, not stacked filters.** The three buckets are decided
/// together in a single pass, so the view a user reads and the set a scoped
/// commit lands can never disagree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusReport {
    /// Changes this changeset authored.
    pub user: Vec<FileStatus>,
    /// Dirty paths this changeset does not claim, but that a real other live
    /// or orphaned changeset does claim.
    ///
    /// Always empty in the whole-tree view, where by definition everything is
    /// in scope.
    pub others: Vec<FileStatus>,
    /// Dirty paths claimed by no changeset at all — a write outside rdm (a
    /// raw `fs::write` bypassing the `Store`), or dirt predating
    /// session-scoped commits.
    ///
    /// Distinct from [`others`](Self::others): `others` names a *real* other
    /// changeset a caller can recover with `rdm session list` /
    /// `rdm commit --changeset <id>`; `unattributed` names dirt no changeset
    /// owns, where the only recovery is `--all`. Always empty in the
    /// whole-tree view, same as `others`.
    pub unattributed: Vec<FileStatus>,
}

impl StatusReport {
    /// Returns whether the working tree matches HEAD exactly — no changes of
    /// any kind, this session's or anyone else's.
    ///
    /// This, not `user.is_empty()`, is the correct gate for a whole-tree
    /// commit or discard.
    pub fn is_clean(&self) -> bool {
        self.user.is_empty() && self.others.is_empty() && self.unattributed.is_empty()
    }

    /// Returns whether *this changeset* has nothing to commit.
    ///
    /// Distinct from [`is_clean`](Self::is_clean): the tree can be dirty with
    /// another session's work while this changeset owns nothing at all — the
    /// case a scoped `rdm commit` must report rather than sweep.
    pub fn is_changeset_clean(&self) -> bool {
        self.user.is_empty()
    }

    /// Returns the total number of changed files across every list.
    pub fn total(&self) -> usize {
        self.user.len() + self.others.len() + self.unattributed.len()
    }

    /// Returns the path-sorted union of every list.
    ///
    /// This is the raw truth about what a *whole-tree* commit will contain —
    /// the input to a whole-tree commit's default message, never `user`
    /// alone, since in a scoped report `user` omits another session's dirt
    /// that a whole-tree commit would still land. A scoped commit's message
    /// comes from [`changeset`](Self::changeset) instead, so an
    /// auto-generated message can never name another session's file.
    pub fn all(&self) -> Vec<FileStatus> {
        let mut all: Vec<FileStatus> = self
            .user
            .iter()
            .chain(self.others.iter())
            .chain(self.unattributed.iter())
            .cloned()
            .collect();
        all.sort_by(|a, b| a.path.cmp(&b.path));
        all
    }

    /// Returns the path-sorted union of exactly this changeset's entries.
    ///
    /// The scoped counterpart to [`all`](Self::all), and the only correct
    /// input to a scoped commit's default message.
    pub fn changeset(&self) -> Vec<FileStatus> {
        let mut all: Vec<FileStatus> = self.user.clone();
        all.sort_by(|a, b| a.path.cmp(&b.path));
        all
    }

    /// Returns the one-line summary a caller prints after committing this
    /// report's changes.
    ///
    /// Lives here, not in each interface, so `rdm commit` and every other
    /// caller can never disagree about how the same report is summarized.
    /// Follows the rule above: the count is `user`.
    ///
    /// Only meaningful when the report is not [`is_clean`](Self::is_clean) —
    /// callers gate on that first and print their own no-op message.
    pub fn commit_summary(&self) -> String {
        format!("Committed {} file(s).", self.user.len())
    }

    /// Returns the one-line summary a caller prints after discarding this
    /// report's changes.
    ///
    /// The discard counterpart to [`commit_summary`](Self::commit_summary),
    /// shared by every caller of `rdm discard` for the same reason.
    ///
    /// Only meaningful when the report is not [`is_clean`](Self::is_clean).
    pub fn discard_summary(&self) -> String {
        format!("Discarded {} file(s).", self.user.len())
    }

    /// Returns the one-line note naming what this action deliberately left
    /// alone, or `None` when nothing belongs to another session.
    ///
    /// Shared by every caller of `rdm status`, `rdm commit`, and `rdm
    /// discard` so the three can never describe the same situation
    /// differently.
    pub fn others_summary(&self) -> Option<String> {
        others_summary(self.others.len())
    }

    /// Returns the one-line note naming dirt no changeset claims at all, or
    /// `None` when there is none.
    ///
    /// The `unattributed` counterpart to
    /// [`others_summary`](Self::others_summary) — shared the same way, by
    /// every caller of `rdm status`, `rdm commit`, and `rdm discard`.
    /// Unlike `others`, there is no owning changeset id to name, so the only
    /// recovery route offered is `--all`.
    pub fn unattributed_summary(&self) -> Option<String> {
        unattributed_summary(self.unattributed.len())
    }
}

/// The note [`StatusReport::others_summary`] gives for `count` paths that
/// belong to other changesets, for a caller that holds only the count.
pub fn others_summary(count: usize) -> Option<String> {
    if count == 0 {
        return None;
    }
    Some(format!(
        "{count} file(s) belong to other changesets and were left untouched \
         (`rdm session list` to see them, `--all` to include them)."
    ))
}

/// The note [`StatusReport::unattributed_summary`] gives for `count` paths
/// no changeset claims, for a caller that holds only the count.
pub fn unattributed_summary(count: usize) -> Option<String> {
    if count == 0 {
        return None;
    }
    Some(format!(
        "{count} file(s) are not attributed to any changeset (a write outside \
         rdm, or from before session-scoped commits) and were left \
         untouched (`rdm commit --all` to include them)."
    ))
}

/// Information about a configured remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteInfo {
    /// The remote's name (e.g., `"origin"`).
    pub name: String,
    /// The remote's fetch URL, without its user and its query: either may
    /// hold a credential.
    pub url: String,
}

/// How a store synchronises with a remote when nobody is at a terminal: in a
/// server, say.
///
/// Nothing may then wait for a person. A program that would ask for a
/// password, a passphrase or a host key fails instead; a step that talks to a
/// remote is stopped at its limit; another synchronisation in progress is an
/// error at once instead of a wait; and a pull that conflicts changes
/// nothing, since nobody is there to resolve a merge left in the working
/// tree.
#[derive(Debug, Clone)]
pub struct Unattended {
    /// How long one step may take.
    pub limit: Duration,
    /// Set when the process is ending: a step in progress is then stopped.
    pub stop: Arc<AtomicBool>,
}

/// Result of a successful push.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushResult {
    /// The remote that was pushed to.
    pub remote: String,
    /// The branch that was pushed.
    pub branch: String,
    /// Number of commits pushed.
    pub commits_pushed: usize,
    /// Whether the remote's branch changed. A forced push can change it
    /// without a commit the remote did not have.
    pub changed: bool,
}

/// Result of a successful pull (fetch + fast-forward or clean merge).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullResult {
    /// The remote that was pulled from.
    pub remote: String,
    /// The branch that was pulled.
    pub branch: String,
    /// Number of commits merged.
    pub commits_merged: usize,
    /// Whether any file content changed.
    pub changed: bool,
}

/// Sync status between the local branch and a remote tracking branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncStatus {
    /// The remote name (e.g., `"origin"`).
    pub remote: String,
    /// The local branch name (e.g., `"main"`).
    pub branch: String,
    /// Number of commits ahead of the remote tracking branch.
    pub ahead: usize,
    /// Number of commits behind the remote tracking branch.
    pub behind: usize,
}

/// Result of a merge conflict during pull.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeConflictResult {
    /// The remote that was pulled from.
    pub remote: String,
    /// The branch that was merged.
    pub branch: String,
    /// Repository-relative paths with unresolved merge conflicts, as the
    /// repository lists them. Callers classify them (through a
    /// [`KindRegistry`](crate::KindRegistry), say).
    pub conflicted_files: Vec<String>,
    /// Whether the merge was left in the working tree to be resolved there.
    /// Otherwise the pull changed nothing.
    pub merge_started: bool,
}

/// Outcome of a pull.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullOutcome {
    /// The pull succeeded (fast-forward or clean merge).
    Success(PullResult),
    /// Both sides changed the same lines.
    Conflict(MergeConflictResult),
}

/// Result of resolving a single conflict file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveResult {
    /// The file that was resolved.
    pub path: String,
    /// Number of unmerged files remaining.
    pub remaining: usize,
    /// Whether the merge was auto-completed (all conflicts resolved).
    pub merge_completed: bool,
}

/// What a commit did, from one source so every porcelain reports the same
/// facts: a scoped commit of a changeset, or a whole-tree one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScopedCommit {
    /// The changeset that was committed, when one could be resolved; `None`
    /// for a whole-tree commit, which lands every session's work.
    pub changeset: Option<String>,
    /// The new commit's SHA, or `None` when nothing was committed.
    pub sha: Option<String>,
    /// The paths this commit landed.
    pub committed: Vec<String>,
    /// Journaled paths skipped because their working-tree file has vanished.
    pub skipped_missing: Vec<String>,
    /// The three-way status as it was before the commit.
    pub report: StatusReport,
}

impl ScopedCommit {
    /// Returns whether this outcome is a symptom of a fragmented harness:
    /// nothing was committed although the tree held changes.
    ///
    /// Only then does a porcelain show the harness-continuity advisory
    /// ([`PlanRepo::continuity_advisory`]); a successful commit and a no-op
    /// commit against a genuinely clean tree both stay silent. Never asked
    /// of a whole-tree (`--all`) commit, which is not scoped to a session.
    pub fn is_continuity_symptom(&self) -> bool {
        self.sha.is_none() && !self.report.is_clean()
    }

    /// Returns whether the changeset was empty while the tree was dirty —
    /// i.e. there is dirt outside this changeset to report, whether a real
    /// other changeset's (`report.others`) or nobody's at all
    /// (`report.unattributed`).
    ///
    /// The rung-4 fragmentation case, and the case of a session that mutated
    /// before scoping shipped. A caller must NOT print "Nothing to commit."
    /// here — the tree is dirty and those paths need recovering. Despite the
    /// name, this does not mean the dirt itself is necessarily unattributed
    /// (it may belong to a real other changeset) — see `others_summary`/
    /// `unattributed_summary` for the distinction a caller must report.
    pub fn unattributed_dirt(&self) -> bool {
        self.sha.is_none()
            && (!self.report.others.is_empty() || !self.report.unattributed.is_empty())
    }

    /// The one-line note naming journaled paths whose working-tree file has
    /// vanished, or `None` when none did.
    ///
    /// Every porcelain must print this on **every** branch, the `sha: None`
    /// ones included. Skipping a vanished path is deliberately not fatal, but
    /// it must never be silent: a skipped path stays journaled regardless of
    /// whether the surrounding commit was itself a no-op, so a caller told
    /// nothing but `Nothing to commit.` would have no way to learn that its
    /// own tracked work had disappeared underneath it.
    pub fn skipped_summary(&self) -> Option<String> {
        skipped_missing_summary(&self.skipped_missing)
    }
}

/// The note [`ScopedCommit::skipped_summary`] gives for `skipped`, for a
/// caller that holds only the list.
pub fn skipped_missing_summary(skipped: &[String]) -> Option<String> {
    if skipped.is_empty() {
        return None;
    }
    Some(format!(
        "skipped {} journaled path(s) no longer on disk (still in this changeset's journal): {}",
        skipped.len(),
        skipped.join(", ")
    ))
}

/// What a discard did, from one source so every porcelain reports the same
/// facts.
///
/// The discard-side counterpart of [`ScopedCommit`]: a scoped discard
/// applies the same digest/presence guard a scoped commit does, but as a
/// per-path skip rather than a hard refusal, so a caller needs both what was
/// actually restored and what was deliberately left alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScopedDiscard {
    /// The three-way status as it was before the discard.
    pub report: StatusReport,
    /// The paths actually restored to HEAD (or removed, for a path this
    /// changeset added).
    pub restored: Vec<String>,
    /// Journaled paths left untouched because another session's content —
    /// an overwrite of a journaled write, or a recreation of a journaled
    /// delete — was detected there since this changeset last wrote them.
    pub skipped_overwritten: Vec<String>,
}

impl ScopedDiscard {
    /// Describes a whole-tree (`--all`) discard in the same shape as a scoped
    /// one, so every porcelain reports both from one value.
    ///
    /// `report` is the whole-tree status taken before the discard. A
    /// whole-tree discard has no per-path guard, so every `user` path counts
    /// as restored and nothing is skipped; a clean report restores nothing.
    pub fn whole_tree(report: StatusReport) -> Self {
        Self {
            restored: report.user.iter().map(|fs| fs.path.clone()).collect(),
            skipped_overwritten: Vec::new(),
            report,
        }
    }

    /// Returns the one-line summary a caller prints after discarding this
    /// outcome's changes.
    ///
    /// Mirrors [`StatusReport::discard_summary`], but the count comes from
    /// what was actually [`restored`](Self::restored) rather than from
    /// everything this changeset owned — they differ exactly when a path was
    /// [`skipped_overwritten`](Self::skipped_overwritten), and a count taken
    /// from the pre-discard report would claim a skipped path had been
    /// handled.
    pub fn discard_summary(&self) -> String {
        format!("Discarded {} file(s).", self.restored.len())
    }

    /// The one-line note naming paths left in place because another
    /// session's content or recreation was detected there since this
    /// changeset last wrote them, or `None` when none were.
    ///
    /// Shared by every caller of `rdm discard`, mirroring
    /// [`ScopedCommit::skipped_summary`], so the two can never describe the
    /// same situation differently.
    pub fn skipped_summary(&self) -> Option<String> {
        skipped_overwritten_summary(&self.skipped_overwritten)
    }
}

/// The note [`ScopedDiscard::skipped_summary`] gives for `skipped`, for a
/// caller that holds only the list.
pub fn skipped_overwritten_summary(skipped: &[String]) -> Option<String> {
    if skipped.is_empty() {
        return None;
    }
    Some(format!(
        "skipped {} path(s) changed by another session since you last wrote them (left in \
         place): {}",
        skipped.len(),
        skipped.join(", ")
    ))
}

/// Which changeset a [`PlanRepo::commit`] lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitTarget<'a> {
    /// This store's session's changeset: HEAD plus exactly the paths it
    /// journaled.
    Session,
    /// A named changeset — usually one orphaned by a killed session.
    Changeset(&'a SessionId),
    /// The whole working tree, every session's work: the explicitly-named
    /// machine-global escape hatch. It also clears every changeset's
    /// journal, even when the tree is already clean.
    WholeTree,
}

/// The plan repo's version control beyond its documents: the session's
/// changeset, merges and remotes.
///
/// A store offers it through
/// [`VersionedStore::plan_repo`](super::VersionedStore::plan_repo). Every
/// method acts on the store's own repository, and the session is the
/// store's own: the identity its writes journal under, so a commit or
/// discard acts on exactly the changeset this store staged.
pub trait PlanRepo {
    /// Where this repo's session state lives, or `None` when no state
    /// directory could be determined at all.
    fn session_paths(&self) -> Option<&SessionPaths>;

    /// This store's resolved session identity, resolved at most once per
    /// store; `None` only when no state directory could be determined.
    fn session(&self) -> Option<&ResolvedSession>;

    /// The harness-continuity advisory for this store's session, or `None`
    /// when there is nothing to say. Ask it only of an outcome that is a
    /// symptom ([`ScopedCommit::is_continuity_symptom`]).
    fn continuity_advisory(&self) -> Option<String>;

    /// The working tree's uncommitted changes: from this session's point of
    /// view, or the whole tree's when `all`.
    ///
    /// # Errors
    ///
    /// A backend error when the repository state cannot be read.
    fn status_report(&self, all: bool) -> Result<StatusReport>;

    /// This session's uncommitted files, path-sorted: the
    /// [`user`](StatusReport::user) part of its
    /// [`status_report`](Self::status_report).
    ///
    /// For a caller that asks often. A backend that can tell it from the
    /// changeset alone does so, without looking at the rest of the working
    /// tree; the default takes it from the whole report.
    ///
    /// # Errors
    ///
    /// A backend error when the changeset or the repository state cannot be
    /// read.
    fn changeset_status(&self) -> Result<Vec<FileStatus>> {
        Ok(self.status_report(false)?.user)
    }

    /// Whether a merge is in progress.
    ///
    /// # Errors
    ///
    /// A backend error when the merge state cannot be read.
    fn merge_in_progress(&self) -> Result<bool>;

    /// The paths that still carry unresolved merge conflicts.
    ///
    /// # Errors
    ///
    /// A backend error when they cannot be listed.
    fn unmerged(&self) -> Result<Vec<String>>;

    /// Aborts the merge in progress.
    ///
    /// # Errors
    ///
    /// A backend error when the abort fails.
    fn abort_merge(&mut self) -> Result<()>;

    /// Marks `path` resolved, completing the merge when it was the last.
    ///
    /// # Errors
    ///
    /// A backend error when no merge is in progress, `path` is not
    /// conflicted, or the resolution fails.
    fn resolve(&mut self, path: &str) -> Result<ResolveResult>;

    /// Commits `target` with `message`, or a message made from what it
    /// lands when `None`.
    ///
    /// # Errors
    ///
    /// A backend error when the commit cannot be made; a scoped commit
    /// refuses a path another session has overwritten since.
    fn commit(&mut self, target: CommitTarget<'_>, message: Option<&str>) -> Result<ScopedCommit>;

    /// Restores this session's changeset to HEAD, or the whole tree when
    /// `all` — destroying every session's uncommitted work.
    ///
    /// # Errors
    ///
    /// A backend error when the restore fails.
    fn discard(&mut self, all: bool) -> Result<ScopedDiscard>;

    /// From now on, synchronises with remotes as when nobody is at a
    /// terminal; see [`Unattended`]. A store that was not told so is at one.
    fn set_unattended(&mut self, unattended: Unattended);

    /// The configured remotes, by name, their URLs without credentials.
    ///
    /// # Errors
    ///
    /// A backend error when they cannot be listed.
    fn remotes(&self) -> Result<Vec<RemoteInfo>>;

    /// Adds remote `name` at `url`, and returns it as
    /// [`remotes`](Self::remotes) lists it.
    ///
    /// # Errors
    ///
    /// A backend error when one of that name exists or it cannot be added.
    fn add_remote(&mut self, name: &str, url: &str) -> Result<RemoteInfo>;

    /// Removes remote `name`.
    ///
    /// # Errors
    ///
    /// A backend error when there is none of that name.
    fn remove_remote(&mut self, name: &str) -> Result<()>;

    /// Fetches from `remote`.
    ///
    /// # Errors
    ///
    /// [`Error::Sync`](crate::Error::Sync) when the remote is unknown or the
    /// fetch does not succeed.
    fn fetch(&mut self, remote: &str) -> Result<()>;

    /// The sync state against `remote`, or `None` when there is no tracking
    /// ref to compare with.
    ///
    /// # Errors
    ///
    /// [`Error::Sync`](crate::Error::Sync) when the remote is unknown, and a
    /// backend error when it cannot be determined.
    fn sync_status(&self, remote: &str) -> Result<Option<SyncStatus>>;

    /// Pushes the current branch to `remote`, forcing when `force` and never
    /// otherwise.
    ///
    /// # Errors
    ///
    /// [`Error::Sync`](crate::Error::Sync) when the push is rejected or does
    /// not succeed.
    fn push(&mut self, remote: &str, force: bool) -> Result<PushResult>;

    /// Pulls from `remote`: a conflict is an outcome, not an error.
    ///
    /// # Errors
    ///
    /// [`Error::Sync`](crate::Error::Sync) when the fetch does not succeed
    /// or what it brought cannot be merged, and a backend error when the
    /// pull fails otherwise.
    fn pull(&mut self, remote: &str) -> Result<PullOutcome>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fs(path: &str, change: FileChange) -> FileStatus {
        FileStatus {
            path: path.to_owned(),
            change,
        }
    }

    fn report() -> StatusReport {
        StatusReport {
            user: vec![
                fs("a.md", FileChange::Added),
                fs("m.md", FileChange::Modified),
                fs("d.md", FileChange::Deleted),
            ],
            others: vec![fs("o.md", FileChange::Modified)],
            unattributed: vec![fs("u.md", FileChange::Added)],
        }
    }

    #[test]
    fn only_an_empty_commit_over_a_dirty_tree_is_a_continuity_symptom() {
        let dirty = ScopedCommit {
            report: report(),
            ..ScopedCommit::default()
        };
        assert!(dirty.is_continuity_symptom());
        let clean = ScopedCommit::default();
        assert!(!clean.is_continuity_symptom(), "a clean tree is no symptom");
        let landed = ScopedCommit {
            sha: Some("abc".to_owned()),
            report: report(),
            ..ScopedCommit::default()
        };
        assert!(
            !landed.is_continuity_symptom(),
            "a landed commit is no symptom"
        );
    }

    #[test]
    fn the_count_notes_match_the_report_notes() {
        let report = report();
        assert_eq!(report.others_summary(), others_summary(1));
        assert_eq!(report.unattributed_summary(), unattributed_summary(1));
        assert_eq!(others_summary(0), None);
        assert_eq!(unattributed_summary(0), None);
    }
}
