//! `landing::decide`, over plain lists of commits, and what `land_check`
//! needs from the build.

mod support;

use rdm_ext_worktrees::landing::{
    Approved, Candidate, Decision, LandCheckError, decide, land_check,
};
use rdm_ext_worktrees::{PlanItems, TopLevel};
use rdm_git::worktree::Commit;
use rdm_kernel::store::MemoryStore;
use support::{Items, Task, context, git, host, repo_fixture};

/// The tips of `main` and of the branch, whose commits are `a b c`.
const BASE: &str = "main";
const HEAD: &str = "c";

fn ahead() -> Vec<Commit> {
    let commit = |sha: &&str| Commit {
        sha: sha.to_string(),
        subject: format!("subject {sha}"),
    };
    ["a", "b", "c"].iter().map(commit).collect()
}

/// An approval of `base..` the last of `commits`, which are on the branch.
fn approval(review: &str, base: &str, commits: &[&str]) -> Approved {
    Approved {
        review: review.to_string(),
        base: Some(base.to_string()),
        head: commits.last().unwrap_or(&base).to_string(),
        commits: Ok(commits.iter().map(ToString::to_string).collect()),
        on_branch: true,
    }
}

/// `approval`, of commits that a rebase has replaced.
fn replaced(approval: Approved) -> Approved {
    Approved {
        on_branch: false,
        ..approval
    }
}

/// `approval`, which does not count, for a reason that leaves it a base.
fn gone(approval: Approved) -> Approved {
    Approved {
        commits: Err("gone".to_string()),
        ..approval
    }
}

/// One whose chain is broken.
fn broken(review: &str) -> Approved {
    Approved {
        base: None,
        commits: Err("broken".to_string()),
        ..approval(review, BASE, &["c"])
    }
}

fn lands(item: &str, approvals: Vec<Approved>) -> Candidate {
    Candidate {
        item: item.to_string(),
        lands: true,
        replaced: false,
        approvals,
    }
}

fn done(item: &str, approvals: Vec<Approved>) -> Candidate {
    Candidate {
        lands: false,
        ..lands(item, approvals)
    }
}

fn check(candidates: &[Candidate], roadmap: &[Approved]) -> Decision {
    decide(&ahead(), candidates, roadmap, BASE, HEAD)
}

fn unreviewed(decision: &Decision) -> Vec<&str> {
    decision.unreviewed.iter().map(|c| &*c.sha).collect()
}

fn unapproved(decision: &Decision) -> Vec<(&str, &str)> {
    let each = decision.unapproved.iter();
    each.map(|u| (&*u.item, &*u.reason)).collect()
}

#[test]
fn the_approvals_of_items_that_land_or_are_done_cover_the_branch_together() {
    let one = || lands("one", vec![approval("r1", BASE, &["a", "b"])]);
    for last in [
        lands("two", vec![approval("r2", "b", &["c"])]),
        done("two", vec![approval("r2", "b", &["c"])]),
    ] {
        let decision = check(&[one(), last], &[]);
        assert!(!decision.blocked && !decision.rebased);
        assert_eq!(decision.items[0].item, "one");
        assert_eq!(decision.items[0].approved_by.as_deref(), Some("r1"));
        assert_eq!(decision.items[0].reviews[0].head, "b");
    }
    let decision = check(&[one()], &[]);
    assert!(decision.blocked);
    assert_eq!(unreviewed(&decision), ["c"]);
}

#[test]
fn only_the_newest_approval_has_to_be_on_the_branch() {
    let old = || replaced(approval("old", BASE, &["x"]));
    let new = || approval("new", BASE, &["a", "b", "c"]);
    let decision = check(&[lands("one", vec![old(), new()])], &[]);
    assert!(!decision.blocked && !decision.rebased);
    assert_eq!(decision.items[0].approved_by.as_deref(), Some("new"));
    assert_eq!(decision.items[0].reviews.len(), 2);

    let decision = check(&[lands("one", vec![new(), old()])], &[]);
    assert!(decision.blocked && decision.rebased);
    assert!(decision.unreviewed.is_empty() && decision.unapproved.is_empty());

    // That of a phase that is `done` can be anywhere.
    let landed = done("before", vec![old()]);
    assert!(!check(&[landed, lands("one", vec![new()])], &[]).blocked);
}

#[test]
fn an_item_needs_an_approval_that_counts() {
    let good = || approval("good", BASE, &["a", "b", "c"]);
    for (approvals, reason) in [
        (vec![], "no approving change review implements a plan of it"),
        (vec![broken("r")], "broken"),
        (vec![good(), broken("r")], "broken"),
        (vec![good(), gone(good())], "gone"),
    ] {
        let decision = check(&[lands("one", approvals)], &[]);
        assert!(decision.blocked);
        assert_eq!(unapproved(&decision), [("one", reason)]);
    }
}

#[test]
fn after_a_rebase_a_review_of_the_roadmap_covers_exactly_the_whole_branch() {
    let all = || approval("all", BASE, &["a", "b", "c"]);
    let items = |last: Approved| {
        [
            lands("one", vec![replaced(gone(approval("r1", "x", &["y"])))]),
            lands("two", vec![last]),
        ]
    };
    let one = items(approval("r2", "x", &["b"]));
    for (reviews, by) in [
        (vec![all()], Some("all")),
        (
            vec![all(), approval("newer", BASE, &["a", "b", "c"])],
            Some("newer"),
        ),
        (vec![], None),
        (vec![gone(all())], None),
        (vec![approval("short", BASE, &["a", "b"])], None),
        (vec![approval("moved", "x", &["a", "b", "c"])], None),
    ] {
        let decision = check(&one, &reviews);
        assert!(decision.rebased);
        assert_eq!(decision.blocked, by.is_none());
        let approved_by = decision.items[1].approved_by.as_deref();
        assert_eq!(approved_by, by.or(Some("r2")));
        assert_eq!(decision.unreviewed.is_empty(), by.is_some());
        assert_eq!(
            decision.notes.iter().any(|n| n.starts_with("the roadmap")),
            by.is_none() && !reviews.is_empty()
        );
    }

    // An item whose approvals record no range leaves nothing to compare.
    let decision = check(&items(broken("r2")), &[all()]);
    assert!(decision.blocked);
    assert_eq!(unapproved(&decision), [("two", "broken")]);
}

#[test]
fn before_a_rebase_a_review_of_the_roadmap_covers_nothing() {
    let one = [lands("one", vec![approval("r1", BASE, &["a", "b"])])];
    let decision = check(&one, &[approval("all", BASE, &["a", "b", "c"])]);
    assert!(decision.blocked && !decision.rebased);
    assert_eq!(unreviewed(&decision), ["c"]);
    assert!(decision.notes[0].contains("the roadmap: review all does not count"));
}

#[test]
fn a_done_phase_that_was_replaced_shows_a_rebase_where_no_commit_is_approved() {
    let gone = Candidate {
        replaced: true,
        ..done("gone", vec![replaced(approval("r1", "x", &["y"]))])
    };
    let docs = lands("docs", vec![approval("r2", "x", &[])]);
    let all = [approval("all", BASE, &["a", "b", "c"])];

    let both = [docs.clone(), gone.clone()];
    let decision = check(&both, &[]);
    assert!(decision.blocked && decision.rebased);
    assert_eq!(unreviewed(&decision), ["a", "b", "c"]);
    let decision = check(&both, &all);
    assert!(decision.rebased && !decision.blocked);
    assert_eq!(decision.items[0].approved_by.as_deref(), Some("all"));

    // An approved commit is there, so the others can be told from it.
    let one = lands("one", vec![approval("r3", BASE, &["a"])]);
    let decision = check(&[docs.clone(), one, gone.clone()], &all);
    assert!(decision.blocked && !decision.rebased);
    assert_eq!(unreviewed(&decision), ["b", "c"]);

    // Nothing is left to land.
    let decision = decide(&[], &both, &[], BASE, BASE);
    assert!(!decision.blocked && !decision.rebased);

    // It has landed, or says nothing of when `docs` was approved.
    let landed = Candidate {
        replaced: false,
        ..gone
    };
    let decision = check(&[docs, landed], &all);
    assert!(decision.blocked && !decision.rebased);
}

#[test]
fn a_build_without_gates_says_so() {
    let (repo, _keep) = repo_fixture();
    git(&repo, &["branch", "task/fix-bug"]);
    let plan = tempfile::tempdir().unwrap();
    let (mut host, _) = host(Items {
        tasks: vec![Task::new("fix-bug", "reviewed")],
        ..Items::default()
    });
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    let err = land_check(
        &mut items,
        "proj",
        &repo,
        plan.path(),
        "main",
        "task/fix-bug",
    )
    .unwrap_err();
    assert!(matches!(err, LandCheckError::NoGates), "{err:?}");
    assert!(err.to_string().contains("`gates` extension"), "{err}");
}
