//! The kernel's plan-repo port ([`PlanRepo`]) over a [`GitStore`]: every
//! method delegates to what the store and its [`GitRepo`] already do.

use rdm_kernel::error::Result;
use rdm_kernel::session::{ResolvedSession, SessionPaths};
use rdm_kernel::store::repo::{
    CommitTarget, PlanRepo, PullOutcome, PushResult, RemoteInfo, ResolveResult, ScopedCommit,
    ScopedDiscard, StatusReport, SyncStatus,
};

use crate::{CommitReport, GitRepo, GitStore};

/// Describes a whole-tree (`--all`) commit in the same shape as a scoped
/// one, so every porcelain reports both from one value.
///
/// `report` is the whole-tree status taken before the commit and `commit`
/// is what [`GitStore::commit_whole_tree`] returned. There is no
/// changeset: a whole-tree commit lands every session's work.
#[must_use]
pub fn whole_tree_commit(report: StatusReport, commit: CommitReport) -> ScopedCommit {
    ScopedCommit {
        changeset: None,
        sha: commit.sha,
        committed: commit.committed,
        skipped_missing: commit.skipped_missing,
        report,
    }
}

impl PlanRepo for GitStore {
    fn session_paths(&self) -> Option<&SessionPaths> {
        GitStore::session_paths(self)
    }

    fn session(&self) -> Option<&ResolvedSession> {
        GitStore::session(self)
    }

    fn continuity_advisory(&self) -> Option<String> {
        GitStore::continuity_advisory(self)
    }

    fn status_report(&self, all: bool) -> Result<StatusReport> {
        if all {
            self.git.git_status_report()
        } else {
            self.status_report_scoped()
        }
    }

    fn merge_in_progress(&self) -> Result<bool> {
        self.git.git_is_merge_in_progress()
    }

    fn unmerged(&self) -> Result<Vec<String>> {
        self.git.git_list_unmerged()
    }

    fn abort_merge(&mut self) -> Result<()> {
        Ok(self.git.git_merge_abort()?)
    }

    fn resolve(&mut self, path: &str) -> Result<ResolveResult> {
        Ok(self.git.git_resolve_conflict(path)?)
    }

    fn commit(&mut self, target: CommitTarget<'_>, message: Option<&str>) -> Result<ScopedCommit> {
        match target {
            CommitTarget::Session => self.commit_changeset(message, &[]),
            CommitTarget::Changeset(id) => self.commit_changeset_id(Some(id), message, &[]),
            CommitTarget::WholeTree => {
                // `commit_whole_tree` is called unconditionally — even when
                // the report is clean — because it also clears every
                // changeset's journal on disk, and a stale journal entry from
                // an earlier no-op write can outlive an already-clean tree.
                // Short-circuiting here before ever calling it would leave
                // that journal behind forever.
                let report = self.git.git_status_report()?;
                let message = message
                    .map(str::to_string)
                    .unwrap_or_else(|| GitRepo::default_commit_message(&report.all()));
                let commit = self.commit_whole_tree(&message)?;
                Ok(whole_tree_commit(report, commit))
            }
        }
    }

    fn discard(&mut self, all: bool) -> Result<ScopedDiscard> {
        if all {
            let report = self.git.git_status_report()?;
            if !report.is_clean() {
                self.discard_whole_tree()?;
            }
            return Ok(ScopedDiscard::whole_tree(report));
        }
        // A clean changeset is a no-op: `discard_changeset` returns its
        // report before restoring anything.
        self.discard_changeset()
    }

    fn remotes(&self) -> Result<Vec<RemoteInfo>> {
        Ok(self.git.git_remote_list()?)
    }

    fn add_remote(&mut self, name: &str, url: &str) -> Result<()> {
        Ok(self.git.git_remote_add(name, url)?)
    }

    fn remove_remote(&mut self, name: &str) -> Result<()> {
        Ok(self.git.git_remote_remove(name)?)
    }

    fn fetch(&mut self, remote: &str) -> Result<()> {
        Ok(self.git.git_fetch(remote)?)
    }

    fn sync_status(&self, remote: &str) -> Result<Option<SyncStatus>> {
        Ok(self.git.git_sync_status(remote)?)
    }

    fn push(&mut self, remote: &str, force: bool) -> Result<PushResult> {
        Ok(self.git.git_push(remote, force)?)
    }

    fn pull(&mut self, remote: &str) -> Result<PullOutcome> {
        Ok(self.git.git_pull(remote)?)
    }
}

#[cfg(test)]
mod tests {
    use rdm_kernel::session::SessionId;
    use rdm_kernel::session::journal::read_journal;
    use rdm_kernel::store::{RelPath, Store, VersionedStore};
    use tempfile::TempDir;

    use super::*;

    /// A plan repo whose HEAD holds `seed.md`.
    fn seeded() -> TempDir {
        let dir = TempDir::new().unwrap();
        let mut store = GitStore::init(dir.path()).unwrap();
        write(&mut store, "seed.md", "seed");
        store.commit_whole_tree("seed").unwrap();
        dir
    }

    /// A store over `dir` whose session is `id`.
    fn session(dir: &TempDir, id: &str) -> GitStore {
        GitStore::new(dir.path())
            .unwrap()
            .with_session_id(SessionId::new(id).unwrap())
    }

    /// Writes `path` through `store` and flushes it into its changeset.
    fn write(store: &mut GitStore, path: &str, body: &str) {
        Store::write(store, &RelPath::new(path).unwrap(), body.to_string()).unwrap();
        Store::commit(store).unwrap();
    }

    fn repo(store: &mut GitStore) -> &mut dyn PlanRepo {
        store.plan_repo().expect("the git store keeps a plan repo")
    }

    fn paths(report: &[rdm_kernel::store::repo::FileStatus]) -> Vec<&str> {
        report.iter().map(|fs| fs.path.as_str()).collect()
    }

    fn journal(store: &GitStore, id: &str) -> Vec<String> {
        let paths = store.session_paths().unwrap();
        read_journal(paths, &SessionId::new(id).unwrap())
            .unwrap()
            .into_iter()
            .map(|entry| entry.path)
            .collect()
    }

    #[test]
    fn the_git_store_keeps_a_plan_repo_boxed_or_not() {
        let dir = seeded();
        let mut store = session(&dir, "a");
        assert!(store.plan_repo().is_some());
        let mut boxed: Box<dyn VersionedStore + Send + Sync> = Box::new(session(&dir, "a"));
        let repo = VersionedStore::plan_repo(&mut boxed).expect("the box forwards it");
        assert_eq!(repo.session().unwrap().id.as_str(), "a");
    }

    #[test]
    fn the_status_report_partitions_by_changeset_unless_all() {
        let dir = seeded();
        let mut a = session(&dir, "a");
        let mut b = session(&dir, "b");
        write(&mut a, "a.md", "a");
        write(&mut b, "b.md", "b");

        let scoped = repo(&mut a).status_report(false).unwrap();
        assert_eq!(paths(&scoped.user), ["a.md"]);
        assert_eq!(paths(&scoped.others), ["b.md"]);

        let whole = repo(&mut a).status_report(true).unwrap();
        assert_eq!(paths(&whole.user), ["a.md", "b.md"]);
        assert!(whole.others.is_empty() && whole.unattributed.is_empty());
    }

    #[test]
    fn a_session_commit_lands_only_its_changeset() {
        let dir = seeded();
        let mut a = session(&dir, "a");
        let mut b = session(&dir, "b");
        write(&mut a, "a.md", "a");
        write(&mut b, "b.md", "b");

        let landed = repo(&mut a)
            .commit(CommitTarget::Session, Some("land a"))
            .unwrap();
        assert!(landed.sha.is_some());
        assert_eq!(landed.changeset.as_deref(), Some("a"));
        assert_eq!(landed.committed, ["a.md"]);
        let after = repo(&mut a).status_report(true).unwrap();
        assert_eq!(paths(&after.user), ["b.md"], "b's work is left dirty");
        assert_eq!(journal(&a, "b"), ["b.md"], "and still journaled");
    }

    #[test]
    fn a_named_changeset_commit_lands_that_changeset() {
        let dir = seeded();
        let mut a = session(&dir, "a");
        let mut b = session(&dir, "b");
        write(&mut b, "b.md", "b");

        let id = SessionId::new("b").unwrap();
        let landed = repo(&mut a)
            .commit(CommitTarget::Changeset(&id), None)
            .unwrap();
        assert_eq!(landed.changeset.as_deref(), Some("b"));
        assert_eq!(landed.committed, ["b.md"]);
        assert!(repo(&mut a).status_report(true).unwrap().is_clean());
    }

    #[test]
    fn a_whole_tree_commit_lands_everything_and_clears_every_journal() {
        let dir = seeded();
        let mut a = session(&dir, "a");
        let mut b = session(&dir, "b");
        write(&mut a, "a.md", "a");
        write(&mut b, "b.md", "b");

        let landed = repo(&mut a)
            .commit(CommitTarget::WholeTree, Some("everything"))
            .unwrap();
        assert!(landed.sha.is_some());
        assert_eq!(landed.changeset, None);
        assert_eq!(paths(&landed.report.user), ["a.md", "b.md"]);
        assert!(repo(&mut a).status_report(true).unwrap().is_clean());
        assert!(journal(&a, "a").is_empty() && journal(&a, "b").is_empty());
    }

    #[test]
    fn a_whole_tree_commit_of_a_clean_tree_still_clears_the_journals() {
        let dir = seeded();
        let mut a = session(&dir, "a");
        // A write-back of HEAD's own content: journaled, but no change.
        write(&mut a, "seed.md", "seed");
        assert_eq!(journal(&a, "a"), ["seed.md"]);

        let landed = repo(&mut a).commit(CommitTarget::WholeTree, None).unwrap();
        assert_eq!(landed.sha, None, "nothing to land");
        assert!(journal(&a, "a").is_empty(), "the journal is cleared anyway");
    }

    #[test]
    fn a_scoped_discard_restores_only_the_changeset() {
        let dir = seeded();
        let mut a = session(&dir, "a");
        let mut b = session(&dir, "b");
        write(&mut a, "a.md", "a");
        write(&mut b, "b.md", "b");

        let discarded = repo(&mut a).discard(false).unwrap();
        assert_eq!(discarded.restored, ["a.md"]);
        assert!(!dir.path().join("a.md").exists());
        assert!(dir.path().join("b.md").exists(), "b's work survives");

        let nothing = repo(&mut a).discard(false).unwrap();
        assert!(nothing.restored.is_empty(), "a clean changeset is a no-op");
        assert!(dir.path().join("b.md").exists());
    }

    #[test]
    fn a_whole_tree_discard_restores_everything() {
        let dir = seeded();
        let mut a = session(&dir, "a");
        let mut b = session(&dir, "b");
        write(&mut a, "a.md", "a");
        write(&mut b, "b.md", "b");

        let discarded = repo(&mut a).discard(true).unwrap();
        assert_eq!(discarded.restored, ["a.md", "b.md"]);
        assert!(!dir.path().join("a.md").exists());
        assert!(!dir.path().join("b.md").exists());
        assert!(repo(&mut a).status_report(true).unwrap().is_clean());
    }
}
