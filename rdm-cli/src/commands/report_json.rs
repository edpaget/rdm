//! The `--format json` documents `rdm status`, `rdm commit` and `rdm discard`
//! print, built from the git backend's report types.
//!
//! The backend (`rdm-store-git`) builds one report value per porcelain and
//! knows nothing about the JSON contract; the document shapes live in
//! [`rdm_core::json`], and these conversions join the two at the interface.

use rdm_core::json::{
    ChangesJson, CommitJson, DiscardJson, FileChangeJson, FileChangeKindJson, MergeStateJson,
    StatusJson, SyncStatusJson,
};
use rdm_store_git::{
    FileChange, FileStatus, MergeState, ScopedCommit, ScopedDiscard, StatusReport, StatusView,
    SyncStatus,
};

/// Returns the JSON change kind for `change`.
fn file_change_kind(change: &FileChange) -> FileChangeKindJson {
    match change {
        FileChange::Added => FileChangeKindJson::Added,
        FileChange::Modified => FileChangeKindJson::Modified,
        FileChange::Deleted => FileChangeKindJson::Deleted,
    }
}

/// Returns `file`'s path and change kind as JSON.
fn file_change(file: &FileStatus) -> FileChangeJson {
    FileChangeJson {
        path: file.path.clone(),
        change: file_change_kind(&file.change),
    }
}

fn changes_to_json(files: &[FileStatus]) -> Vec<FileChangeJson> {
    files.iter().map(file_change).collect()
}

/// Returns the three-way partition of `report` as the JSON shape
/// `rdm status`, `rdm commit` and `rdm discard` share.
pub(crate) fn changes(report: &StatusReport) -> ChangesJson {
    ChangesJson {
        user: changes_to_json(&report.user),
        others: changes_to_json(&report.others),
        unattributed: changes_to_json(&report.unattributed),
    }
}

/// Returns `sync` as JSON.
fn sync_status(sync: &SyncStatus) -> SyncStatusJson {
    SyncStatusJson {
        remote: sync.remote.clone(),
        branch: sync.branch.clone(),
        ahead: sync.ahead,
        behind: sync.behind,
    }
}

/// Returns `merge` as JSON.
fn merge_state(merge: &MergeState) -> MergeStateJson {
    MergeStateJson {
        unmerged: merge.unmerged,
    }
}

/// Returns `view` as the `rdm status --format json` document.
pub(crate) fn status(view: &StatusView) -> StatusJson {
    StatusJson {
        changes: changes(&view.report),
        merge: view.merge.as_ref().map(merge_state),
        sync: view.sync.as_ref().map(sync_status),
    }
}

/// Returns `commit` as the `rdm commit --format json` document.
///
/// `advisory` is the harness-continuity advisory the caller computed
/// (see [`ScopedCommit::is_continuity_symptom`]).
pub(crate) fn commit(commit: &ScopedCommit, advisory: Option<&str>) -> CommitJson {
    CommitJson {
        commit: commit.sha.clone(),
        changeset: commit.changeset.clone(),
        skipped: commit.skipped_missing.clone(),
        advisory: advisory.map(str::to_owned),
        changes: changes(&commit.report),
    }
}

/// Returns `discard` as the `rdm discard --format json` document.
///
/// `merge_aborted` says whether the caller aborted an in-progress merge
/// before discarding.
pub(crate) fn discard(discard: &ScopedDiscard, merge_aborted: bool) -> DiscardJson {
    DiscardJson {
        merge_aborted,
        restored: discard.restored.clone(),
        skipped: discard.skipped_overwritten.clone(),
        changes: changes(&discard.report),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_store_git::CommitReport;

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
    fn change_kinds_map_one_to_one() {
        assert_eq!(
            file_change_kind(&FileChange::Added),
            FileChangeKindJson::Added
        );
        assert_eq!(
            file_change_kind(&FileChange::Modified),
            FileChangeKindJson::Modified
        );
        assert_eq!(
            file_change_kind(&FileChange::Deleted),
            FileChangeKindJson::Deleted
        );
        let v = serde_json::to_value(FileChangeKindJson::Modified).unwrap();
        assert_eq!(v, "modified");
    }

    #[test]
    fn the_partition_keeps_all_three_buckets() {
        let json = changes(&report());
        let paths = |v: &[FileChangeJson]| v.iter().map(|f| f.path.clone()).collect::<Vec<_>>();
        assert_eq!(paths(&json.user), ["a.md", "m.md", "d.md"]);
        assert_eq!(json.user[2].change, FileChangeKindJson::Deleted);
        assert_eq!(paths(&json.others), ["o.md"]);
        assert_eq!(paths(&json.unattributed), ["u.md"]);
    }

    #[test]
    fn status_view_nulls_absent_merge_and_sync() {
        let view = StatusView {
            report: report(),
            warnings: vec!["warning: fetch failed: x".to_owned()],
            ..StatusView::default()
        };
        let v = serde_json::to_value(status(&view)).unwrap();
        assert!(v["merge"].is_null());
        assert!(v["sync"].is_null());
        assert!(v.get("warnings").is_none(), "warnings are stderr-only");

        let view = StatusView {
            merge: Some(MergeState { unmerged: 2 }),
            sync: Some(SyncStatus {
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
                ahead: 1,
                behind: 3,
            }),
            ..StatusView::default()
        };
        let v = serde_json::to_value(status(&view)).unwrap();
        assert_eq!(v["merge"]["unmerged"], 2);
        assert_eq!(v["sync"]["behind"], 3);
    }

    #[test]
    fn a_commit_that_landed_nothing_has_a_null_sha() {
        let scoped = ScopedCommit {
            changeset: Some("cs".to_owned()),
            skipped_missing: vec!["gone.md".to_owned()],
            report: report(),
            ..ScopedCommit::default()
        };
        let v = serde_json::to_value(commit(&scoped, Some("advice"))).unwrap();
        assert!(v["commit"].is_null());
        assert_eq!(v["changeset"], "cs");
        assert_eq!(v["skipped"][0], "gone.md");
        assert_eq!(v["advisory"], "advice");
        assert_eq!(v["changes"]["unattributed"][0]["path"], "u.md");
    }

    #[test]
    fn a_whole_tree_commit_has_no_changeset() {
        let whole = StatusReport {
            user: vec![fs("a.md", FileChange::Added)],
            ..StatusReport::default()
        };
        // `CommitReport` has a crate-private field, so it is filled in from
        // its default rather than built with struct-update syntax.
        let mut landed = CommitReport::default();
        landed.sha = Some("abc".to_owned());
        landed.committed = vec!["a.md".to_owned()];
        let scoped = rdm_store_git::whole_tree_commit(whole.clone(), landed);
        assert_eq!(scoped.report, whole);
        let v = serde_json::to_value(commit(&scoped, None)).unwrap();
        assert_eq!(v["commit"], "abc");
        assert!(v["changeset"].is_null());
        assert!(v["advisory"].is_null());
    }

    #[test]
    fn a_whole_tree_discard_restores_every_user_path() {
        let whole = StatusReport {
            user: vec![
                fs("a.md", FileChange::Added),
                fs("m.md", FileChange::Modified),
            ],
            ..StatusReport::default()
        };
        let scoped = ScopedDiscard::whole_tree(whole);
        assert_eq!(scoped.restored, ["a.md", "m.md"]);
        let v = serde_json::to_value(discard(&scoped, true)).unwrap();
        assert_eq!(v["merge_aborted"], true);
        assert_eq!(v["restored"][1], "m.md");
        assert_eq!(v["skipped"], serde_json::json!([]));

        let nothing = ScopedDiscard::whole_tree(StatusReport::default());
        let v = serde_json::to_value(discard(&nothing, false)).unwrap();
        assert_eq!(v["restored"], serde_json::json!([]));
    }

    #[test]
    fn a_scoped_discard_reports_what_it_skipped() {
        let scoped = ScopedDiscard {
            report: report(),
            restored: vec!["a.md".to_owned()],
            skipped_overwritten: vec!["m.md".to_owned()],
        };
        let v = serde_json::to_value(discard(&scoped, false)).unwrap();
        assert_eq!(v["restored"], serde_json::json!(["a.md"]));
        assert_eq!(v["skipped"], serde_json::json!(["m.md"]));
        assert_eq!(v["changes"]["others"][0]["path"], "o.md");
    }
}
