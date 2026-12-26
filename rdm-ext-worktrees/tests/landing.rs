//! `landing::decide`, over plain lists of commits.

use rdm_ext_worktrees::landing::{Approved, Decision, Phase, decide};
use rdm_git::worktree::PatchCommit;

/// The commit `sha`, whose patch is `patch`. Its subject is what stands
/// before an apostrophe in `sha`, so `a'` is `a` after a rebase.
fn commit(sha: &str, patch: &str) -> PatchCommit {
    PatchCommit {
        sha: sha.to_string(),
        author: "a <a@x>".to_string(),
        author_date: "2026-01-01T00:00:00Z".to_string(),
        subject: sha.trim_end_matches('\'').to_string(),
        patch: (!patch.is_empty()).then(|| patch.to_string()),
        merge: false,
    }
}

/// A commit whose patch is that of its subject.
fn c(sha: &str) -> PatchCommit {
    commit(sha, &format!("patch of {}", sha.trim_end_matches('\'')))
}

fn all(shas: &[&str]) -> Vec<PatchCommit> {
    shas.iter().map(|sha| c(sha)).collect()
}

fn approval(review: &str, commits: Vec<PatchCommit>) -> Approved {
    Approved {
        review: review.to_string(),
        commits: Ok(commits),
        note: None,
    }
}

fn broken(review: &str) -> Approved {
    Approved {
        review: review.to_string(),
        commits: Err("broken".to_string()),
        note: None,
    }
}

fn phase(item: &str, status: &str, approvals: Vec<Approved>) -> Phase {
    Phase {
        item: item.to_string(),
        status: status.to_string(),
        approvals,
    }
}

/// Two `reviewed` phases, `one` of `a b` and `two` of `d`.
fn two_phases() -> Vec<Phase> {
    vec![
        phase("one", "reviewed", vec![approval("r1", all(&["a", "b"]))]),
        phase("two", "reviewed", vec![approval("r2", all(&["d"]))]),
    ]
}

fn land(phases: &[Phase], targets: &[&str], branch: &[PatchCommit]) -> Decision {
    let targets: Vec<String> = targets.iter().map(ToString::to_string).collect();
    decide(phases, &targets, &[], branch, &all(&["m"]))
}

fn shas(named: &[rdm_ext_worktrees::landing::Named]) -> Vec<&str> {
    named.iter().map(|n| n.sha.as_str()).collect()
}

#[test]
fn it_lands_up_to_the_last_commit_of_the_target_with_every_phase_before() {
    let branch = all(&["a", "b", "d", "x", "y"]);
    let one = land(&two_phases(), &["one"], &branch);
    assert_eq!(one.commit.as_deref(), Some("b"));
    assert_eq!((one.tip, one.remaining, one.blocked), (false, 3, false));
    assert_eq!(one.phases, ["one"]);

    let two = land(&two_phases(), &["two"], &branch);
    assert_eq!(two.commit.as_deref(), Some("d"));
    assert_eq!(two.phases, ["one", "two"]);
    assert_eq!(two.remaining, 2);

    let both = land(&two_phases(), &["one", "two"], &all(&["a'", "b'", "d'"]));
    assert_eq!(both.commit.as_deref(), Some("d'"));
    assert!(both.tip);
}

#[test]
fn commits_without_a_review_are_in_the_way_before_the_landing_point_only() {
    let branch = all(&["x", "a", "y", "b", "z", "d", "end"]);
    let one = land(&two_phases(), &["one"], &branch);
    assert!(one.blocked && one.commit.is_none() && one.phases.is_empty());
    assert_eq!(shas(&one.unreviewed), ["x", "y"]);
    let both = land(&two_phases(), &["one", "two"], &branch);
    assert_eq!(shas(&both.unreviewed), ["x", "y", "z"]);
}

#[test]
fn an_unreviewed_merge_is_in_the_way_and_an_empty_commit_is_not() {
    let merge = PatchCommit {
        merge: true,
        ..commit("merge", "")
    };
    let branch = vec![c("a"), commit("empty", ""), c("b"), commit("last", "")];
    let one = land(&two_phases(), &["one"], &branch);
    assert_eq!(one.commit.as_deref(), Some("b"));
    assert!(one.tip, "an empty commit at the end lands along");

    let branch = vec![c("a"), merge.clone(), c("b")];
    let one = land(&two_phases(), &["one"], &branch);
    assert_eq!(shas(&one.unreviewed), ["merge"]);

    // Approved, it is known by its id, and by nothing else.
    let approved = |sha: &str| {
        let merge = PatchCommit {
            sha: sha.to_string(),
            ..merge.clone()
        };
        let range = vec![c("a"), merge, c("b")];
        vec![phase("one", "reviewed", vec![approval("r", range)])]
    };
    assert!(!land(&approved("merge"), &["one"], &branch).blocked);
    let other = land(&approved("other"), &["one"], &branch);
    assert_eq!(shas(&other.unreviewed), ["merge"]);
    assert_eq!(other.missing[0].sha, "other");
}

#[test]
fn what_the_default_branch_has_by_patch_does_not_land_again() {
    let targets = ["one".to_string()];
    let decision = decide(
        &two_phases(),
        &targets,
        &[],
        &all(&["a", "b", "d"]),
        &all(&["m", "a'", "b'"]),
    );
    assert_eq!(decision.commit, None);
    assert_eq!((decision.tip, decision.remaining), (false, 1));
    assert_eq!(decision.phases, ["one"], "another phase has to land first");

    // Also where the branch ends in an empty commit.
    let decision = decide(
        &two_phases()[..1],
        &targets,
        &[],
        &[c("a"), c("b"), commit("empty", "")],
        &all(&["m", "a'", "b'"]),
    );
    assert_eq!((decision.commit, decision.tip), (None, true));

    // A patch the default branch had before the two parted is not landed.
    let old = [commit("b0", "patch of b"), c("m")];
    let branch = [&old[..], &all(&["a", "b"])].concat();
    let decision = decide(&two_phases(), &targets, &[], &branch, &old);
    assert_eq!(decision.commit.as_deref(), Some("b"));
}

#[test]
fn a_phase_whose_approved_commit_is_gone_does_not_land() {
    let one = land(&two_phases(), &["one"], &all(&["a", "squashed"]));
    assert!(one.blocked);
    assert_eq!(one.missing.len(), 1);
    assert_eq!(
        (one.missing[0].sha.as_str(), one.missing[0].review.as_str()),
        ("b", "r1")
    );

    // Nor does it land along with another.
    let two = land(&two_phases(), &["two"], &all(&["a", "d"]));
    assert_eq!(two.commit.as_deref(), Some("d"));
    assert_eq!(two.phases, ["two"]);

    // An older approval may have a commit that the newest dropped.
    let phases = [phase(
        "one",
        "reviewed",
        vec![
            approval("r1", all(&["a", "dropped"])),
            approval("r2", all(&["a", "b"])),
        ],
    )];
    let one = land(&phases, &["one"], &all(&["a", "b"]));
    assert_eq!(one.commit.as_deref(), Some("b"));
}

#[test]
fn only_a_newest_approval_that_counts_makes_the_others_count() {
    let phases = [phase(
        "one",
        "reviewed",
        vec![approval("r1", all(&["a", "b"])), broken("r2")],
    )];
    let one = land(&phases, &["one"], &all(&["a", "b"]));
    assert!(one.blocked && one.commit.is_none());
    assert!(
        one.unapproved[0].reason.contains("r2") && one.unapproved[0].reason.contains("broken"),
        "{:?}",
        one.unapproved
    );
    // The commits of a sibling like it are in the way, and a note says why.
    let phases = [phases.to_vec(), two_phases()[1..].to_vec()].concat();
    let two = land(&phases, &["two"], &all(&["a", "b", "d"]));
    assert_eq!(shas(&two.unreviewed), ["a", "b"]);
    assert_eq!(two.notes, ["one: review r2 does not count: broken"]);

    // An older one that does not count takes nothing away.
    let phases = [phase(
        "one",
        "reviewed",
        vec![broken("r1"), approval("r2", all(&["a", "b"]))],
    )];
    assert!(!land(&phases, &["one"], &all(&["a", "b"])).blocked);
}

#[test]
fn a_target_has_to_be_reviewed_and_there_has_to_be_one() {
    for status in ["in-progress", "done", "blocked"] {
        let phases = [phase("one", status, vec![])];
        let one = land(&phases, &["one"], &all(&["a"]));
        assert!(one.blocked);
        assert!(one.unapproved[0].reason.contains(status));
    }
    let none = land(&[], &[], &all(&["a"]));
    assert!(none.blocked);
    assert_eq!(none.notes.len(), 1);
    // A `done` phase covers its commits, and is not done again.
    let mut phases = two_phases();
    phases[0].status = "done".to_string();
    let two = land(&phases, &["two"], &all(&["a", "b", "d"]));
    assert_eq!(two.commit.as_deref(), Some("d"));
    assert_eq!(two.phases, ["two"]);
}

#[test]
fn a_phase_without_commits_lands_with_nothing_to_land() {
    let phases = [
        phase("none", "reviewed", vec![approval("r", vec![])]),
        two_phases().remove(0),
    ];
    let none = land(&phases, &["none"], &all(&["a", "b"]));
    assert_eq!((none.commit, none.tip), (None, false));
    assert_eq!(none.phases, ["none"]);
    let none = land(&phases, &["none"], &[]);
    assert_eq!((none.commit, none.tip), (None, true));
}

/// `a` and `d` were changed by a conflict, `d` to nothing.
fn after_a_conflict() -> Vec<PatchCommit> {
    vec![c("m"), commit("a'", "new"), c("b'"), commit("d'", "")]
}

fn both(roadmap_reviews: &[Approved], branch: &[PatchCommit]) -> Decision {
    let targets = ["one".to_string(), "two".to_string()];
    decide(
        &two_phases(),
        &targets,
        roadmap_reviews,
        branch,
        &all(&["m"]),
    )
}

#[test]
fn a_changed_commit_stands_for_the_approved_one_until_a_roadmap_review_vouches() {
    let decision = both(&[], &after_a_conflict());
    assert!(decision.blocked && decision.missing.is_empty());
    assert!(decision.unreviewed.is_empty());
    let pairs: Vec<(&str, &str, &str)> = decision
        .changed
        .iter()
        .map(|c| (c.phase.as_str(), c.old.as_str(), c.new.as_str()))
        .collect();
    assert_eq!(pairs, [("one", "a", "a'"), ("two", "d", "d'")]);
    assert_eq!(decision.review_head.as_deref(), Some("d'"));

    let vouched = both(
        &[approval("r", after_a_conflict()[1..].to_vec())],
        &after_a_conflict(),
    );
    assert_eq!(vouched.commit.as_deref(), Some("d'"));
    assert_eq!(vouched.phases, ["one", "two"]);
    assert!(vouched.tip);

    // After another clean rebase: by patch, and an empty one by its name.
    let again = vec![c("m"), commit("a''", "new"), c("b''"), commit("d''", "")];
    let review = [approval("r", after_a_conflict()[1..].to_vec())];
    assert!(!both(&review, &again).blocked);
    // After another conflict a new review is needed.
    let again = vec![c("m"), commit("a''", "newer"), c("b''"), commit("d''", "")];
    assert_eq!(both(&review, &again).changed.len(), 2);

    let refused = both(&[broken("r")], &after_a_conflict());
    assert!(refused.blocked);
    assert_eq!(
        refused.notes,
        ["the roadmap: review r does not count: broken"]
    );
}

#[test]
fn a_roadmap_review_vouches_for_nothing_that_was_not_approved() {
    let mut branch = after_a_conflict();
    branch.insert(2, c("x"));
    let review = [approval("r", branch[1..].to_vec())];
    let decision = both(&review, &branch);
    assert_eq!(shas(&decision.unreviewed), ["x"]);
    assert!(decision.blocked && decision.changed.is_empty());

    // `b` was squashed into `a'`.
    let branch = vec![c("m"), commit("a'", "a and b"), c("d'")];
    let decision = both(&[approval("r", branch[1..].to_vec())], &branch);
    assert_eq!(decision.missing[0].sha, "b");
}

#[test]
fn commits_that_cannot_be_told_apart_stand_for_nothing() {
    let twice = vec![c("m"), commit("a'", "p"), commit("a''", "q"), c("b")];
    let one = land(&two_phases(), &["one"], &twice);
    assert_eq!(shas(&one.unreviewed), ["a'", "a''"]);
    // Of two empty ones neither is what is left of the approved commit.
    let twice = vec![c("m"), commit("a'", ""), commit("a''", ""), c("b")];
    let one = land(&two_phases(), &["one"], &twice);
    assert_eq!(one.missing[0].sha, "a");
    // The approved one is still there, so another of its name is new.
    let beside = vec![c("m"), c("a"), commit("a'", "p"), c("b")];
    let one = land(&two_phases(), &["one"], &beside);
    assert_eq!(shas(&one.unreviewed), ["a'"]);
}

#[test]
fn a_note_shows_for_a_phase_with_commits_to_land() {
    let mut phases = two_phases();
    phases[0].approvals[0].note = Some("wide".to_string());
    let one = land(&phases, &["one"], &all(&["a", "b", "d"]));
    assert_eq!(one.notes, ["one: wide"]);
    let two = land(&phases, &["two"], &all(&["d"]));
    assert!(two.notes.is_empty());
}
