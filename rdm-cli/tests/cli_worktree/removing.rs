//! `rdm worktree remove <roadmap>/<phase>` where the phases of the roadmap
//! share its worktree.

use std::fs;

use crate::shared::{DefaultBranch, World};
use crate::{commit_file, git};

const REMOVE: [&str; 4] = ["worktree", "remove", "auth/tokens", "--delete-branch"];

#[test]
fn a_landed_phase_removes_the_worktree_and_branch_of_its_roadmap() {
    // By stem and by number, whatever a phase that is not in work is at.
    for (target, other) in [
        ("auth/tokens", "not-started"),
        ("auth/1", "blocked"),
        ("auth/tokens", "wont-fix"),
    ] {
        let world = World::new(&["tokens", "login"]);
        world.add();
        commit_file(&world.shared(), "tokens.rs");
        world.fast_forward();
        world.status("tokens", "done");
        world.status("login", other);
        assert_eq!(
            world.rdm(&["worktree", "remove", target, "--delete-branch"]),
            format!("Removed worktree for {target} (branch roadmap/auth)\n")
        );
        assert_eq!(world.there(), (false, false), "{target}, {other}");
    }
}

#[test]
fn commits_that_have_not_landed_keep_the_worktree_also_with_force() {
    let world = World::new(&["tokens", "login"]);
    world.add();
    commit_file(&world.shared(), "tokens.rs");
    world.fast_forward();
    world.status("tokens", "done");
    commit_file(&world.shared(), "login.rs");
    fs::write(world.shared().join("draft.txt"), "draft\n").unwrap();
    let before = world.state();
    for force in [&[][..], &["--force"]] {
        let message = world.refused(&[&REMOVE[..], force].concat());
        assert!(
            message.contains("'roadmap/auth' has commits that are not on 'main'")
                && message.contains("rdm worktree remove auth"),
            "{message}"
        );
        assert_eq!(world.there(), (true, true));
        assert_eq!(world.state(), before);
    }
}

#[test]
fn another_phase_in_work_keeps_the_worktree_before_its_first_commit() {
    let world = World::new(&["tokens", "login"]);
    world.add();
    commit_file(&world.shared(), "tokens.rs");
    world.fast_forward();
    world.status("tokens", "done");
    for status in ["in-progress", "needs-review"] {
        world.status("login", status);
        for force in [&[][..], &["--force"]] {
            let message = world.refused(&[&REMOVE[..], force].concat());
            assert!(
                message.contains(&format!("phase 'auth/login' is {status}")),
                "{message}"
            );
            assert_eq!(world.there(), (true, true));
        }
    }
    // The phase itself does not stand in its own way, and the roadmap's name
    // means all of its phases.
    world.rdm(&["worktree", "remove", "auth", "--delete-branch"]);
    assert_eq!(world.there(), (false, false));
}

#[test]
fn uncommitted_changes_keep_a_shared_worktree_that_has_landed() {
    let world = World::new(&["tokens"]);
    world.add();
    fs::write(world.shared().join("draft.txt"), "draft\n").unwrap();
    let message = world.refused(&REMOVE);
    assert!(message.contains("uncommitted changes"), "{message}");
    assert_eq!(world.there(), (true, true));
}

#[test]
fn a_leftover_worktree_of_the_phase_itself_goes_first() {
    let world = World::new(&["tokens"]);
    world.add();
    world.rdm(&["worktree", "add", "auth/tokens"]);
    assert_eq!(
        world.rdm(&REMOVE),
        "Removed worktree for auth/tokens (branch phase/auth/tokens)\n"
    );
    assert_eq!(world.there(), (true, true));
    assert_eq!(
        world.rdm(&REMOVE),
        "Removed worktree for auth/tokens (branch roadmap/auth)\n"
    );
    assert_eq!(world.there(), (false, false));
}

#[test]
fn without_any_worktree_the_phase_is_the_one_named() {
    let world = World::new(&["tokens"]);
    for target in ["auth/tokens", "auth/1"] {
        let message = world.refused(&["worktree", "remove", target]);
        assert!(
            message.contains("no rdm worktree found for 'auth/tokens'"),
            "{message}"
        );
    }
}

#[test]
fn without_the_default_branch_it_says_so_and_removes_nothing() {
    let world = World::new(&["tokens"]);
    world.add();
    commit_file(&world.shared(), "tokens.rs");
    git(world.primary(), &["branch", "-m", "main", "trunk"]);
    let before = world.state();
    for force in [&[][..], &["--force"]] {
        let message = world.refused(&[&REMOVE[..], force].concat());
        assert!(
            message.contains("no local branch 'main'")
                && message.contains("set the project's default branch")
                && !message.contains("git error"),
            "{message}"
        );
        assert_eq!(world.there(), (true, true));
        assert_eq!(world.state(), before);
    }
}

#[test]
fn a_default_branch_of_another_name_decides_what_has_landed() {
    for how in DefaultBranch::EACH {
        let world = World::new(&["tokens"]);
        world.on_trunk(how);
        world.add();
        commit_file(&world.shared(), "tokens.rs");
        let message = world.refused(&REMOVE);
        assert!(message.contains("not on 'trunk'"), "{message}");
        world.fast_forward();
        world.rdm(&REMOVE);
        assert_eq!(world.there(), (false, false), "{how:?}");
    }
}
