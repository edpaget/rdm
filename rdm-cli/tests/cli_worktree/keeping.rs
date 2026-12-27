//! The commits of a submitted change review stay in the source repository.

use std::path::Path;

use tempfile::TempDir;

use crate::shared::{ROADMAP, World, out};
use crate::{commit_file, git, head_of};

/// Deletes the roadmap's worktree and branch, and all that nothing leads to.
fn forget(world: &World) {
    let primary = world.primary();
    let shared = world.shared();
    git(
        primary,
        &["worktree", "remove", "--force", shared.to_str().unwrap()],
    );
    git(primary, &["branch", "-D", &format!("roadmap/{ROADMAP}")]);
    git(primary, &["reflog", "expire", "--expire=now", "--all"]);
    git(primary, &["gc", "-q", "--prune=now"]);
}

/// What `rdm review submit` of `review` in `cwd` warns of; it has to submit.
fn submit_in(world: &World, cwd: &Path, review: &str) -> String {
    let args = ["review", "submit", review, "--verdict", "approve"];
    let args = [&args[..], &["--body", "Read.", "--no-edit"]].concat();
    let run = world.command(cwd, &args).assert().success();
    let shown = world.rdm(&["review", "show", review]);
    assert!(shown.contains("State: submitted"), "{shown}");
    String::from_utf8(run.get_output().stderr.clone()).unwrap()
}

#[test]
fn the_commits_of_a_submitted_review_outlive_their_branch() {
    for verdict in ["approve", "request-changes"] {
        let world = World::new(&["tokens"]);
        world.add();
        let base = head_of(world.primary());
        commit_file(&world.shared(), "one.rs");
        commit_file(&world.shared(), "two.rs");
        let head = head_of(&world.shared());
        let review = world.review("HEAD", verdict, &["--implements", &world.plan("tokens")]);
        forget(&world);
        let range = format!("{base}..{head}");
        let subjects = out(world.primary(), &["log", "--format=%s", &range]);
        assert_eq!(subjects.lines().count(), 2, "{verdict}: {subjects}");
        let kept = format!("refs/rdm/reviews/{review}");
        assert_eq!(out(world.primary(), &["rev-parse", &kept]), head);
    }
}

#[test]
fn a_draft_keeps_nothing() {
    let world = World::new(&["tokens"]);
    world.add();
    commit_file(&world.shared(), "one.rs");
    world.start_review("change/HEAD", &["--implements", &world.plan("tokens")]);
    let refs = ["for-each-ref", "refs/rdm"];
    assert_eq!(out(world.primary(), &refs), "");
}

#[test]
fn a_review_whose_commits_cannot_be_kept_is_submitted_with_a_warning() {
    let world = World::new(&["tokens"]);
    world.add();
    commit_file(&world.shared(), "one.rs");
    let head = head_of(&world.shared());
    let implements = world.plan("tokens");
    let start = || world.start_review("change/HEAD", &["--implements", &implements]);

    // Another repository, which has no such commit.
    let elsewhere = TempDir::new().unwrap();
    git(elsewhere.path(), &["init", "-q", "-b", "main"]);
    let review = start();
    let by_hand = format!("git update-ref refs/rdm/reviews/{review} {head}");
    let warned = submit_in(&world, elsewhere.path(), &review);
    let why = format!("the commits of review {review} are not kept");
    assert!(warned.contains(&why), "{warned}");
    assert!(warned.contains("has no commit"), "{warned}");
    assert!(warned.contains(&by_hand), "{warned}");

    // No repository at all.
    let nowhere = TempDir::new().unwrap();
    let review = start();
    let warned = submit_in(&world, nowhere.path(), &review);
    let why = format!("the commits of review {review} are not kept");
    assert!(warned.contains(&why), "{warned}");
    assert!(warned.contains("not inside a git checkout"), "{warned}");

    // The command that the warning gives makes up for it.
    git(
        world.primary(),
        &["update-ref", &format!("refs/rdm/reviews/{review}"), &head],
    );
    forget(&world);
    git(world.primary(), &["cat-file", "-e", &head]);
}

#[test]
fn a_damaged_review_stops_no_other_from_being_kept() {
    let world = World::new(&["tokens"]);
    world.add();
    commit_file(&world.shared(), "one.rs");
    let head = head_of(&world.shared());
    let review = world.start_review("change/HEAD", &["--implements", &world.plan("tokens")]);
    let damaged = world.review_file("2026-01-01-0000-abcd");
    std::fs::write(damaged, "---\nid: [broken\n---\n").unwrap();
    let warned = submit_in(&world, &world.shared(), &review);
    assert!(!warned.contains("warning"), "{warned}");
    let kept = format!("refs/rdm/reviews/{review}");
    assert_eq!(out(world.primary(), &["rev-parse", &kept]), head);
}

#[test]
fn a_review_of_a_document_keeps_nothing_and_warns_of_nothing() {
    let world = World::new(&["tokens"]);
    world.add();
    let review = world.start_review("phase/auth/tokens", &[]);
    let nowhere = TempDir::new().unwrap();
    let warned = submit_in(&world, nowhere.path(), &review);
    assert!(!warned.contains("not kept"), "{warned}");
    assert_eq!(out(world.primary(), &["for-each-ref", "refs/rdm"]), "");
}
