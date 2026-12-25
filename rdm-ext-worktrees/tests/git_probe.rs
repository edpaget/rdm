//! The production worktree probe and the review-source pin over real git:
//! [`RepoWorktreeProbe`] asking `rdm-git`'s [`GitWorktreeRepo`], exactly as
//! rdm composes them.
//!
//! What only real git can show is the shared-roadmap selection rule (an
//! obsolete phase checkout never wins), the task branch, the base
//! precedence over real history, and the fail-closed error mapping. The
//! done-ness `rdm worktree prune` removes by is read through the host's
//! item operations, answered here by a stand-in.

mod support;

use std::path::{Path, PathBuf};

use rdm_core::item_ref::ItemRef as CoreItemRef;
use rdm_ext_worktrees::Error;
use rdm_ext_worktrees::items::to_core;
use rdm_ext_worktrees::probe::{RepoWorktreeProbe, WorktreeProbe as _, review_worktree_item};
use rdm_ext_worktrees::source::{ReviewSourceRequest, resolve_review_source};
use rdm_ext_worktrees::{PlanItems, TopLevel};
use rdm_git::worktree::{
    GitWorktreeRepo, ItemRef, PruneAction, PruneOptions, Result, WorktreeInfo, add, list, prune,
    registered_worktree,
};
use rdm_kernel::source::WorktreeRepo as _;
use rdm_kernel::store::MemoryStore;
use support::{Items, Phase, Task, context, git, host, repo_fixture};

/// The production probe as rdm composes it: the extension's
/// `RepoWorktreeProbe` asking `rdm-git`'s [`GitWorktreeRepo`].
fn git_probe(repo_root: PathBuf) -> RepoWorktreeProbe<GitWorktreeRepo> {
    RepoWorktreeProbe::new(GitWorktreeRepo::new(repo_root))
}

/// `git worktree list` reports the resolved path, which on macOS differs
/// from the tempdir path by the `/private` symlink — compare canonically.
fn same_path(reported: &str, expected: &Path) -> bool {
    let a = std::fs::canonicalize(reported).unwrap_or_else(|_| PathBuf::from(reported));
    let b = std::fs::canonicalize(expected).unwrap_or_else(|_| expected.to_path_buf());
    a == b
}

/// An open phase of `my-roadmap`, with its own (obsolete, per-phase)
/// worktree branch.
fn open_item() -> ItemRef {
    ItemRef::Phase {
        roadmap: "my-roadmap".to_string(),
        stem: "phase-2-open-phase".to_string(),
    }
}

fn core_phase(roadmap: &str, stem: &str) -> CoreItemRef {
    CoreItemRef::Phase {
        roadmap: roadmap.to_string(),
        stem: stem.to_string(),
    }
}

/// The registered worktree serving `item`, keyed by
/// [`review_worktree_item`] and looked up with [`registered_worktree`].
fn registered_worktree_for(repo_root: &Path, item: &ItemRef) -> Result<Option<WorktreeInfo>> {
    let key =
        review_worktree_item(&to_core(item)).expect("a roadmap, phase or task always has a key");
    registered_worktree(repo_root, &key)
}

#[test]
fn prune_resolves_roadmap_and_task_arms() {
    // The shipping model is one worktree per roadmap (ItemRef::Roadmap) plus
    // per-task worktrees (ItemRef::Task), so exercise those arms of the
    // done-ness `rdm worktree prune` removes by end-to-end through `prune`,
    // with the items answered by the host's show operations.
    let (repo, _parent) = repo_fixture();
    let phase = |roadmap, number, stem, status| Phase {
        roadmap,
        number,
        stem,
        status,
        started_head: None,
    };
    let task = Task::new;
    // `my-roadmap` has one done and one open phase → not done;
    // `done-roadmap`'s only phase is done → done.
    let (mut host, _) = host(Items {
        phases: vec![
            phase("my-roadmap", 1, "phase-1-done-phase", "done"),
            phase("my-roadmap", 2, "phase-2-open-phase", "in-progress"),
            phase("done-roadmap", 1, "phase-1-only", "done"),
        ],
        tasks: vec![task("done-task", "done"), task("open-task", "open")],
        empty_roadmaps: Vec::new(),
        unreadable: Vec::new(),
    });
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));

    // Worktrees: a done & a not-done roadmap, a done & an open task.
    let done_rm = ItemRef::Roadmap {
        roadmap: "done-roadmap".to_string(),
    };
    let open_rm = ItemRef::Roadmap {
        roadmap: "my-roadmap".to_string(),
    };
    let done_tk = ItemRef::Task {
        slug: "done-task".to_string(),
    };
    let open_tk = ItemRef::Task {
        slug: "open-task".to_string(),
    };
    for item in [&done_rm, &open_rm, &done_tk, &open_tk] {
        add(&repo, item, &item.branch_name(), None).unwrap();
    }

    let results = prune(
        &repo,
        |item| items.is_done("proj", &to_core(item)),
        PruneOptions::default(),
    )
    .unwrap();
    let removed: Vec<&str> = results
        .iter()
        .filter(|r| r.action == PruneAction::Removed)
        .map(|r| r.item.as_str())
        .collect();
    // Only the done roadmap and done task are candidates, and both removed.
    assert_eq!(removed.len(), 2);
    assert!(removed.contains(&"done-roadmap"));
    assert!(removed.contains(&"task/done-task"));

    // The not-done roadmap and open task survive.
    let remaining = list(&repo).unwrap();
    let items: Vec<&str> = remaining.iter().map(|w| w.item.as_str()).collect();
    assert!(items.contains(&"my-roadmap"));
    assert!(items.contains(&"task/open-task"));
    assert!(!items.contains(&"done-roadmap"));
    assert!(!items.contains(&"task/done-task"));
}

/// AC3: the probe's two caller-visible refusals get their own matchable
/// variants; `Error::Git` narrows back to "the repository cannot be
/// queried". Both directions are asserted, so the split cannot be
/// vacuous.
#[test]
fn probe_reports_mismatches_distinctly_from_a_query_failure() {
    let (repo, _parent) = repo_fixture();
    let roadmap = ItemRef::Roadmap {
        roadmap: "my-roadmap".into(),
    };
    let wt = add(&repo, &roadmap, &roadmap.branch_name(), None).unwrap();
    let initial = rdm_git::head_commit_info_at(&wt.path).unwrap().unwrap().sha;
    std::fs::write(wt.path.join("impl.txt"), "implemented\n").unwrap();
    git(&wt.path, &["add", "."]);
    git(&wt.path, &["commit", "-m", "implementation"]);

    let item_a = core_phase("my-roadmap", "phase-2-open-phase");
    let item_b = CoreItemRef::Task {
        slug: "somewhere-else".into(),
    };
    let request = ReviewSourceRequest {
        base: Some(initial),
        ..Default::default()
    };

    // (1) A bound probe asked about a different item.
    let bound = git_probe(repo.clone()).with_source(item_a.clone(), request);
    let err = bound.worktree_for(&item_b).unwrap_err();
    let Error::ReviewSourceItemMismatch {
        ref expected,
        ref found,
    } = err
    else {
        panic!("expected ReviewSourceItemMismatch, got {err:?}");
    };
    assert_eq!(expected, &item_a.label());
    assert_eq!(found, &item_b.label());
    assert!(
        !matches!(err, Error::Core(rdm_core::error::Error::Git(_))),
        "a mismatch must not be laundered through Error::Git"
    );
    // The bound item itself still answers.
    assert!(bound.worktree_for(&item_a).unwrap().is_some());

    // (2) A registered checkout switched off its registered branch.
    git(&wt.path, &["switch", "-c", "some-other-branch"]);
    let probe = git_probe(repo.clone());
    let err = probe.worktree_for(&item_a).unwrap_err();
    let Error::ReviewSourceBranchChanged {
        ref expected,
        ref found,
        ..
    } = err
    else {
        panic!("expected ReviewSourceBranchChanged, got {err:?}");
    };
    assert_eq!(expected, &roadmap.branch_name());
    assert_eq!(found, "some-other-branch");
    assert!(
        !matches!(err, Error::Core(rdm_core::error::Error::Git(_))),
        "a moved branch must not be laundered through Error::Git"
    );
    assert!(
        err.to_string().contains("git switch"),
        "the refusal must name the remedy: {err}"
    );

    // (2b) The same checkout on no branch at all: named as detached,
    // from both the gate probe and the source report, never as git's
    // raw `ref HEAD is not a symbolic ref`.
    git(&wt.path, &["checkout", "--detach"]);
    let source_request = ReviewSourceRequest {
        no_code: true,
        ..Default::default()
    };
    for err in [
        probe.worktree_for(&item_a).unwrap_err(),
        resolve_review_source(&probe, &item_a, &source_request).unwrap_err(),
    ] {
        let Error::ReviewSourceDetached {
            ref path,
            ref expected,
        } = err
        else {
            panic!("expected ReviewSourceDetached, got {err:?}");
        };
        assert!(same_path(path, &wt.path), "names the checkout: {path}");
        assert_eq!(expected, &roadmap.branch_name());
        let text = err.to_string();
        assert!(text.contains("detached"), "{text}");
        assert!(!text.contains("not a symbolic ref"), "{text}");
    }

    // (3) A genuine query failure is still Error::Git.
    let broken = git_probe(repo.join("definitely-not-a-repo"));
    assert!(
        matches!(
            broken.worktree_for(&item_a),
            Err(Error::Core(rdm_core::error::Error::Git(_)))
        ),
        "an unqueryable repository must still be Error::Git"
    );
}

#[test]
fn review_source_real_shared_task_range_and_refusals() {
    let (repo, _parent) = repo_fixture();
    let roadmap = ItemRef::Roadmap {
        roadmap: "my-roadmap".into(),
    };
    let wt = add(&repo, &roadmap, &roadmap.branch_name(), None).unwrap();
    let stale = add(&repo, &open_item(), &open_item().branch_name(), None).unwrap();
    let initial = rdm_git::head_commit_info_at(&wt.path).unwrap().unwrap().sha;
    std::fs::write(wt.path.join("file with spaces.txt"), "implemented\n").unwrap();
    git(&wt.path, &["add", "."]);
    git(&wt.path, &["commit", "-m", "implementation"]);
    let probe = git_probe(repo.clone());
    let item = core_phase("my-roadmap", "phase-2-open-phase");
    let request = ReviewSourceRequest {
        base: Some(initial.clone()),
        ..Default::default()
    };
    let source = resolve_review_source(&probe, &item, &request).unwrap();
    assert!(same_path(&source.path, &wt.path));
    assert_eq!(source.changed_files, ["file with spaces.txt"]);
    git(&repo, &["branch", "configured-default", &initial]);
    let default_request = ReviewSourceRequest {
        default_branch: "configured-default".into(),
        ..Default::default()
    };
    assert_eq!(
        resolve_review_source(&probe, &item, &default_request)
            .unwrap()
            .base,
        initial
    );
    let wrong_branch = ReviewSourceRequest {
        expected_branch: Some("wrong-branch".into()),
        ..request.clone()
    };
    assert!(resolve_review_source(&probe, &item, &wrong_branch).is_err());
    let malformed = ReviewSourceRequest {
        base: Some("--output=unexpected".into()),
        ..request.clone()
    };
    assert!(resolve_review_source(&probe, &item, &malformed).is_err());

    assert_eq!(
        rdm_git::head_commit_info_at(&stale.path)
            .unwrap()
            .unwrap()
            .sha,
        initial
    );
    let task = CoreItemRef::Task { slug: "fix".into() };
    let explicit = ReviewSourceRequest {
        path: Some(source.path.clone()),
        expected_head: Some(source.head.clone()),
        ..request.clone()
    };
    assert_eq!(
        resolve_review_source(&probe, &task, &explicit)
            .unwrap()
            .head,
        source.head
    );
    assert_eq!(list(&repo).unwrap().len(), 2, "no task checkout created");
    let moved = ReviewSourceRequest {
        expected_head: Some(initial),
        ..explicit.clone()
    };
    assert!(resolve_review_source(&probe, &task, &moved).is_err());
    let empty = ReviewSourceRequest {
        base: Some(source.head.clone()),
        ..explicit.clone()
    };
    assert!(resolve_review_source(&probe, &task, &empty).is_err());
    assert!(
        resolve_review_source(
            &probe,
            &task,
            &ReviewSourceRequest {
                no_code: true,
                ..empty
            }
        )
        .is_ok()
    );
    let (other_repo, _other_parent) = repo_fixture();
    let other_wt = add(&other_repo, &roadmap, &roadmap.branch_name(), None).unwrap();
    let wrong = ReviewSourceRequest {
        path: Some(other_wt.path.display().to_string()),
        ..explicit
    };
    assert!(resolve_review_source(&probe, &task, &wrong).is_err());
}

#[test]
fn a_renamed_file_is_listed_at_both_paths() {
    let (repo, _parent) = repo_fixture();
    git(&repo, &["config", "diff.renames", "true"]);
    std::fs::create_dir(repo.join("old")).unwrap();
    std::fs::write(repo.join("old/lib.rs"), "one\ntwo\nthree\n").unwrap();
    git(&repo, &["add", "old/lib.rs"]);
    git(&repo, &["commit", "-m", "add"]);
    std::fs::create_dir(repo.join("new")).unwrap();
    git(&repo, &["mv", "old/lib.rs", "new/lib.rs"]);
    git(&repo, &["commit", "-m", "move"]);
    let changed = GitWorktreeRepo::new(repo.clone())
        .changed_paths(&repo, "HEAD~1", "HEAD")
        .unwrap();
    assert_eq!(changed, ["new/lib.rs", "old/lib.rs"]);
}

/// Phase-scoped review base
/// (`docs/specs/review/review-source.md#choosing-the-base`):
/// with no explicit `--base`, `review_source` prefers the item's
/// recorded `started_head` over the merge-base with the default branch,
/// so a second phase implemented in the same shared roadmap worktree is
/// reviewed as its own diff — not the first phase's commits too. An
/// unreachable `started_head` fails closed exactly like an invalid
/// `--base`, and an explicit `--base` still overrides both.
#[test]
fn review_source_defaults_base_to_started_head_and_falls_back_to_merge_base() {
    let (repo, _parent) = repo_fixture();
    let roadmap = ItemRef::Roadmap {
        roadmap: "my-roadmap".into(),
    };
    let wt = add(&repo, &roadmap, &roadmap.branch_name(), None).unwrap();
    let initial = rdm_git::head_commit_info_at(&wt.path).unwrap().unwrap().sha;

    // Phase 1's commit(s).
    std::fs::write(wt.path.join("phase-1.txt"), "phase one\n").unwrap();
    git(&wt.path, &["add", "."]);
    git(&wt.path, &["commit", "-m", "phase 1"]);
    let phase_1_head = rdm_git::head_commit_info_at(&wt.path).unwrap().unwrap().sha;

    // Phase 2 starts here (its recorded `started_head`) and commits.
    std::fs::write(wt.path.join("phase-2.txt"), "phase two\n").unwrap();
    git(&wt.path, &["add", "."]);
    git(&wt.path, &["commit", "-m", "phase 2"]);
    let phase_2_head = rdm_git::head_commit_info_at(&wt.path).unwrap().unwrap().sha;

    let probe = git_probe(repo.clone());
    let second = core_phase("my-roadmap", "phase-2-open-phase");

    // Defaults to `started_head`: base == phase_1_head, and only phase
    // 2's own file is in scope — phase 1's commit is excluded.
    let via_started_head = ReviewSourceRequest {
        started_head: Some(phase_1_head.clone()),
        default_branch: "main".into(),
        ..Default::default()
    };
    let source = resolve_review_source(&probe, &second, &via_started_head).unwrap();
    assert_eq!(source.base, phase_1_head);
    assert_eq!(source.head, phase_2_head);
    assert_eq!(source.changed_files, ["phase-2.txt"]);
    assert!(
        source.base_note.is_none(),
        "a resolved started_head must not carry a fallback note"
    );

    // No `started_head` recorded: falls back to the merge-base with the
    // default branch (here, `initial`, since main never advanced) and
    // says so via `base_note`.
    let no_started_head = ReviewSourceRequest {
        default_branch: "main".into(),
        ..Default::default()
    };
    let fallback = resolve_review_source(&probe, &second, &no_started_head).unwrap();
    assert_eq!(fallback.base, initial);
    assert_eq!(
        fallback.changed_files,
        ["phase-1.txt", "phase-2.txt"],
        "the merge-base fallback covers every commit since the default branch, not just phase 2's"
    );
    let note = fallback
        .base_note
        .expect("the merge-base fallback must explain itself");
    assert!(
        note.contains("main"),
        "note should name the fallback branch: {note}"
    );

    // An explicit `--base` overrides `started_head`.
    let explicit_base = ReviewSourceRequest {
        base: Some(initial.clone()),
        started_head: Some(phase_1_head.clone()),
        default_branch: "main".into(),
        ..Default::default()
    };
    let overridden = resolve_review_source(&probe, &second, &explicit_base).unwrap();
    assert_eq!(overridden.base, initial);
    assert!(overridden.base_note.is_none());

    // A stale/unreachable `started_head` fails closed, exactly like an
    // invalid `--base`.
    let bogus = ReviewSourceRequest {
        started_head: Some("deadbeefdeadbeefdeadbeefdeadbeefdeadbeef".into()),
        default_branch: "main".into(),
        ..Default::default()
    };
    assert!(
        resolve_review_source(&probe, &second, &bogus).is_err(),
        "an unreachable started_head must refuse rather than silently fall back"
    );
}

/// review 2026-09-23-0326-b262, finding `started-head-no-ancestry-check`:
/// a `started_head` that still resolves as a commit (unlike the
/// garbage-collected-SHA case above) but is no longer an ancestor of
/// HEAD — because the branch was rebased onto an advanced default
/// branch — must fall back to the merge-base with `base_note` saying so,
/// rather than silently reviewing the wrong, unscoped range.
#[test]
fn review_source_falls_back_when_started_head_is_not_an_ancestor_of_head() {
    let (repo, _parent) = repo_fixture();
    let roadmap = ItemRef::Roadmap {
        roadmap: "my-roadmap".into(),
    };
    let wt = add(&repo, &roadmap, &roadmap.branch_name(), None).unwrap();

    // Phase 1's commit — its HEAD becomes phase 2's recorded
    // `started_head`.
    std::fs::write(wt.path.join("phase-1.txt"), "phase one\n").unwrap();
    git(&wt.path, &["add", "."]);
    git(&wt.path, &["commit", "-m", "phase 1"]);
    let phase_1_head = rdm_git::head_commit_info_at(&wt.path).unwrap().unwrap().sha;

    // Phase 2's commit.
    std::fs::write(wt.path.join("phase-2.txt"), "phase two\n").unwrap();
    git(&wt.path, &["add", "."]);
    git(&wt.path, &["commit", "-m", "phase 2"]);

    // `main` advances independently of the roadmap branch...
    std::fs::write(repo.join("main-advance.txt"), "advanced\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "advance main"]);
    let main_tip = rdm_git::head_commit_info_at(&repo).unwrap().unwrap().sha;

    // ...and the roadmap branch is rebased onto it, rewriting every
    // commit's SHA, including phase 1's recorded `started_head`.
    git(&wt.path, &["rebase", "main"]);
    let rebased_head = rdm_git::head_commit_info_at(&wt.path).unwrap().unwrap().sha;
    assert!(
        !rdm_git::is_ancestor_at(&wt.path, &phase_1_head, &rebased_head).unwrap(),
        "test setup: the pre-rebase started_head must no longer be an ancestor of the \
         rebased HEAD"
    );

    let probe = git_probe(repo.clone());
    let second = core_phase("my-roadmap", "phase-2-open-phase");
    let via_stale_started_head = ReviewSourceRequest {
        started_head: Some(phase_1_head.clone()),
        default_branch: "main".into(),
        ..Default::default()
    };
    let source = resolve_review_source(&probe, &second, &via_stale_started_head).unwrap();
    assert_eq!(
        source.base, main_tip,
        "a non-ancestor started_head must fall back to the merge-base with the default \
         branch, not the stale value"
    );
    assert_eq!(source.head, rebased_head);
    let note = source
        .base_note
        .expect("a non-ancestor started_head must explain the fallback via base_note");
    assert!(
        note.contains(&phase_1_head),
        "note should name the stale started_head: {note}"
    );
    assert!(
        note.contains("ancestor"),
        "note should explain why it fell back: {note}"
    );
}

#[test]
fn probe_prefers_shared_roadmap_over_stale_phase() {
    let (repo, _parent) = repo_fixture();
    let roadmap_item = ItemRef::Roadmap {
        roadmap: "my-roadmap".to_string(),
    };
    let phase_item = open_item();
    let roadmap_wt = add(&repo, &roadmap_item, &roadmap_item.branch_name(), None).unwrap();
    let phase_wt = add(&repo, &phase_item, &phase_item.branch_name(), None).unwrap();

    let probe = git_probe(repo.clone());
    let check = probe
        .worktree_for(&core_phase("my-roadmap", "phase-2-open-phase"))
        .unwrap()
        .expect("a worktree is registered for this phase");
    assert!(
        same_path(&check.path, &roadmap_wt.path),
        "stale phase ({}) must not win over shared roadmap ({}), got {}",
        phase_wt.path.display(),
        roadmap_wt.path.display(),
        check.path
    );
    assert!(check.is_clean(), "a fresh worktree is clean: {check:?}");
}

#[test]
fn probe_falls_back_to_the_roadmap_worktree_for_a_phase() {
    let (repo, _parent) = repo_fixture();
    let roadmap_item = ItemRef::Roadmap {
        roadmap: "my-roadmap".to_string(),
    };
    let roadmap_wt = add(&repo, &roadmap_item, &roadmap_item.branch_name(), None).unwrap();

    // Worktrees are keyed per ROADMAP and shared by sibling phases, so a
    // phase with no dedicated worktree resolves to its roadmap's.
    let probe = git_probe(repo.clone());
    let check = probe
        .worktree_for(&core_phase("my-roadmap", "phase-2-open-phase"))
        .unwrap()
        .expect("the roadmap worktree serves its phases");
    assert!(
        same_path(&check.path, &roadmap_wt.path),
        "expected {}, got {}",
        roadmap_wt.path.display(),
        check.path
    );
}

#[test]
fn registered_worktree_for_falls_back_to_the_roadmap_worktree_for_a_phase() {
    let (repo, _parent) = repo_fixture();
    let roadmap_item = ItemRef::Roadmap {
        roadmap: "my-roadmap".to_string(),
    };
    let roadmap_wt = add(&repo, &roadmap_item, &roadmap_item.branch_name(), None).unwrap();

    // Worktrees are keyed per ROADMAP and shared by sibling phases, so a
    // phase with no dedicated worktree resolves to its roadmap's — the
    // same policy `RepoWorktreeProbe::worktree_for` implements, asserted
    // here directly against `registered_worktree_for`.
    let info = registered_worktree_for(
        &repo,
        &ItemRef::Phase {
            roadmap: "my-roadmap".to_string(),
            stem: "phase-2-open-phase".to_string(),
        },
    )
    .unwrap()
    .expect("the roadmap worktree serves its phases");
    assert!(
        same_path(&info.path.display().to_string(), &roadmap_wt.path),
        "expected {}, got {}",
        roadmap_wt.path.display(),
        info.path.display()
    );
}

#[test]
fn registered_worktree_for_reports_none_rather_than_failing_on_a_miss() {
    let (repo, _parent) = repo_fixture();
    // Nothing registered at all: a benign miss, matching
    // `RepoWorktreeProbe::worktree_for`'s own miss behavior.
    assert_eq!(
        registered_worktree_for(
            &repo,
            &ItemRef::Phase {
                roadmap: "my-roadmap".to_string(),
                stem: "phase-2-open-phase".to_string(),
            },
        )
        .unwrap(),
        None
    );
    assert_eq!(
        registered_worktree_for(
            &repo,
            &ItemRef::Task {
                slug: "nope".to_string(),
            },
        )
        .unwrap(),
        None
    );
}

#[test]
fn probe_reports_a_dirty_worktree_with_its_paths() {
    let (repo, _parent) = repo_fixture();
    let roadmap_item = ItemRef::Roadmap {
        roadmap: "my-roadmap".to_string(),
    };
    let wt = add(&repo, &roadmap_item, &roadmap_item.branch_name(), None).unwrap();
    std::fs::write(wt.path.join("scratch.txt"), "wip").unwrap();

    let probe = git_probe(repo.clone());
    let check = probe
        .worktree_for(&core_phase("my-roadmap", "phase-2-open-phase"))
        .unwrap()
        .unwrap();
    assert!(!check.is_clean(), "an untracked file counts as dirty");
    assert!(
        check.dirty.iter().any(|p| p == "scratch.txt"),
        "the dirty path must be named so an operator can see whose dirt it is: {:?}",
        check.dirty
    );
}

#[test]
fn probe_resolves_a_task_worktree() {
    let (repo, _parent) = repo_fixture();
    let task_item = ItemRef::Task {
        slug: "fix-bug".to_string(),
    };
    let wt = add(&repo, &task_item, &task_item.branch_name(), None).unwrap();

    let probe = git_probe(repo.clone());
    let check = probe
        .worktree_for(&CoreItemRef::Task {
            slug: "fix-bug".to_string(),
        })
        .unwrap()
        .expect("a task worktree resolves");
    assert!(
        same_path(&check.path, &wt.path),
        "expected {}, got {}",
        wt.path.display(),
        check.path
    );
}

#[test]
fn probe_reports_no_worktree_rather_than_failing_on_a_miss() {
    let (repo, _parent) = repo_fixture();
    let probe = git_probe(repo.clone());
    // Nothing registered at all: a benign miss, which the gate treats as
    // "no worktree to check" rather than as a refusal.
    assert!(
        probe
            .worktree_for(&core_phase("my-roadmap", "phase-2-open-phase"))
            .unwrap()
            .is_none()
    );
    assert!(
        probe
            .worktree_for(&CoreItemRef::Task {
                slug: "nope".to_string()
            })
            .unwrap()
            .is_none()
    );
}

#[test]
fn probe_names_no_worktree_for_a_plan() {
    let (repo, _parent) = repo_fixture();
    let probe = git_probe(repo.clone());
    // The gate is only ever evaluated against a phase or a task, and a
    // plan names no checkout of its own. (A change target cannot reach
    // the probe: it is not an item reference.)
    assert!(
        probe
            .worktree_for(&CoreItemRef::Plan {
                slug: "a-plan".to_string()
            })
            .unwrap()
            .is_none()
    );
}
