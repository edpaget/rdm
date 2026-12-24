//! The kernel's plan-repo port ([`PlanRepo`]) over a [`GitStore`]: every
//! method delegates to what the store and its [`GitRepo`] already do.

use rdm_kernel::error::Result;
use rdm_kernel::session::journal::read_journal;
use rdm_kernel::session::{ResolvedSession, SessionPaths};
use rdm_kernel::store::repo::{
    CommitTarget, FileStatus, PlanRepo, PullOutcome, PushResult, RemoteInfo, ResolveResult,
    ScopedCommit, ScopedDiscard, StatusReport, SyncStatus, Unattended,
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

    /// Compares only the paths the session journaled with HEAD. Unlike the
    /// report, which takes an unreadable journal as owning nothing, it fails
    /// on one: the caller would otherwise say that nothing is uncommitted.
    fn changeset_status(&self) -> Result<Vec<FileStatus>> {
        let (Some(paths), Some(session)) = (GitStore::session_paths(self), GitStore::session(self))
        else {
            return Ok(Vec::new());
        };
        let journal = read_journal(paths, &session.id)?;
        if journal.is_empty() {
            return Ok(Vec::new());
        }
        self.git
            .git_status_of(&GitStore::owned_paths(&journal, &[]))
    }

    fn merge_in_progress(&self) -> Result<bool> {
        self.git.git_is_merge_in_progress()
    }

    fn unmerged(&self) -> Result<Vec<String>> {
        self.git.git_list_unmerged()
    }

    fn abort_merge(&mut self) -> Result<()> {
        let _tree = self.inner.lock_tree()?;
        Ok(self.git.git_merge_abort()?)
    }

    fn resolve(&mut self, path: &str) -> Result<ResolveResult> {
        let _tree = self.inner.lock_tree()?;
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

    fn set_unattended(&mut self, unattended: Unattended) {
        self.git.unattended = Some(unattended);
    }

    fn remotes(&self) -> Result<Vec<RemoteInfo>> {
        self.git.git_remote_list()
    }

    fn add_remote(&mut self, name: &str, url: &str) -> Result<RemoteInfo> {
        Ok(self.git.git_remote_add(name, url)?)
    }

    fn remove_remote(&mut self, name: &str) -> Result<()> {
        Ok(self.git.git_remote_remove(name)?)
    }

    fn fetch(&mut self, remote: &str) -> Result<()> {
        self.git.git_fetch(remote)
    }

    fn sync_status(&self, remote: &str) -> Result<Option<SyncStatus>> {
        self.git.git_sync_status(remote)
    }

    fn push(&mut self, remote: &str, force: bool) -> Result<PushResult> {
        self.git.git_push(remote, force)
    }

    fn pull(&mut self, remote: &str) -> Result<PullOutcome> {
        GitStore::pull(self, remote)
    }
}

#[cfg(test)]
mod tests {
    use rdm_kernel::session::SessionId;
    use rdm_kernel::store::repo::FileChange;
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

    /// Removes `path` through `store` and flushes it into its changeset.
    fn remove(store: &mut GitStore, path: &str) {
        Store::delete(store, &RelPath::new(path).unwrap()).unwrap();
        Store::commit(store).unwrap();
    }

    /// The changeset's status, which is that of the full report.
    fn changeset(store: &mut GitStore) -> Vec<(String, FileChange)> {
        let own = repo(store).changeset_status().unwrap();
        assert_eq!(own, repo(store).status_report(false).unwrap().user);
        own.into_iter().map(|fs| (fs.path, fs.change)).collect()
    }

    #[test]
    fn changeset_status_is_the_user_part_of_the_status_report() {
        let dir = seeded();
        let mut seeder = session(&dir, "seeder");
        for path in [
            "dir/deleted.md",
            "dir/reverted.md",
            "swapped",
            "vanished.md",
        ] {
            write(&mut seeder, path, "seed");
        }
        seeder.commit_whole_tree("more").unwrap();

        let mut a = session(&dir, "a");
        assert_eq!(changeset(&mut a), [], "a clean changeset");

        write(&mut session(&dir, "b"), "b.md", "another session's");
        write(&mut a, "seed.md", "edited");
        write(&mut a, "dir/added.md", "a");
        write(&mut a, "brief.md", "a");
        remove(&mut a, "brief.md");
        remove(&mut a, "dir/deleted.md");
        write(&mut a, "dir/reverted.md", "edited");
        write(&mut a, "dir/reverted.md", "seed");
        // Written, then gone from the disk, or a directory there.
        write(&mut a, "vanished.md", "edited");
        std::fs::remove_file(dir.path().join("vanished.md")).unwrap();
        write(&mut a, "swapped", "edited");
        std::fs::remove_file(dir.path().join("swapped")).unwrap();
        std::fs::create_dir(dir.path().join("swapped")).unwrap();
        write(&mut a, "parent/child.md", "a");
        std::fs::remove_dir_all(dir.path().join("parent")).unwrap();
        std::fs::write(dir.path().join("parent"), "a file now").unwrap();

        assert_eq!(
            changeset(&mut a),
            [
                ("dir/added.md", FileChange::Added),
                ("dir/deleted.md", FileChange::Deleted),
                ("seed.md", FileChange::Modified),
                ("swapped", FileChange::Deleted),
                ("vanished.md", FileChange::Deleted),
            ]
            .map(|(path, change)| (path.to_string(), change))
        );
    }

    #[test]
    fn changeset_status_adds_every_file_before_the_first_commit() {
        let dir = TempDir::new().unwrap();
        let mut store = GitStore::init(dir.path())
            .unwrap()
            .with_session_id(SessionId::new("a").unwrap());
        write(&mut store, "dir/new.md", "new");
        assert_eq!(
            changeset(&mut store),
            [("dir/new.md".to_string(), FileChange::Added)]
        );
    }

    /// Every file below `dir`, sorted.
    fn files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.extend(files(&path));
            } else {
                found.push(path);
            }
        }
        found.sort();
        found
    }

    #[test]
    fn changeset_status_writes_no_object() {
        let dir = seeded();
        let mut a = session(&dir, "a");
        write(&mut a, "a.md", "content no object holds");
        let objects = dir.path().join(".git/objects");
        let before = files(&objects);
        assert_eq!(repo(&mut a).changeset_status().unwrap().len(), 1);
        assert_eq!(files(&objects), before);
    }

    #[test]
    fn changeset_status_fails_on_a_journal_it_cannot_read() {
        let dir = seeded();
        let mut a = session(&dir, "a");
        write(&mut a, "a.md", "a");
        let changesets = a.session_paths().unwrap().changesets_dir();
        let journals = files(&changesets);
        let journal = journals
            .iter()
            .find(|path| path.file_stem().is_some_and(|stem| stem == "a"))
            .unwrap();
        std::fs::remove_file(journal).unwrap();
        std::fs::create_dir(journal).unwrap();
        repo(&mut a)
            .changeset_status()
            .expect_err("a directory is no journal");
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
