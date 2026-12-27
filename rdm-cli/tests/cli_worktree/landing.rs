//! Landing a branch whole, with the commands the `rdm-land` skill gives, in
//! their order.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::shared::{DefaultBranch, ROADMAP, World, out};
use crate::{git, git_test_support, head_of};

/// What a landing did.
#[derive(Debug)]
struct Landed {
    /// Where `main` stood before, and where it stands now.
    base: String,
    head: String,
    /// The items that were set to `done`.
    items: Vec<String>,
    /// The range that landed, as the items record it.
    range: String,
    /// The review that was needed after a rebase.
    review: Option<String>,
    /// What `worktree remove` printed, or why it was refused.
    removed: Result<String, String>,
}

/// The lines of `lines.txt`, which `tokens` changes in the middle and
/// `main` two lines above.
fn lines(first: &str, middle: &str) -> String {
    format!("{first}\n2\n{middle}\n4\n5\n")
}

fn commit(dir: &Path, file: &str, content: &str, message: &str) -> String {
    fs::write(dir.join(file), content).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
    head_of(dir)
}

/// The `field` of each entry of a list.
fn each<'v>(list: &'v Value, field: &str) -> Vec<&'v str> {
    let list = list.as_array().unwrap();
    list.iter().map(|v| v[field].as_str().unwrap()).collect()
}

/// `git <args>` in `dir`, which has to stop at a conflict.
fn conflicts(dir: &Path, args: &[&str]) {
    let out = git_test_support::git_command()
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(!out.status.success(), "{args:?} met no conflict");
}

impl World {
    /// With a worktree for the roadmap, and `lines.txt` on `main`.
    fn landing(phases: &[&str]) -> World {
        let world = World::new(phases);
        commit(world.primary(), "lines.txt", &lines("1", "3"), "lines");
        world.add();
        world
    }

    /// A commit of `file` on the branch.
    fn work(&self, file: &str) -> String {
        commit(&self.shared(), file, file, file)
    }

    /// Moves `main` on, beside what the branch changes.
    fn main_moves(&self) {
        commit(self.primary(), "lines.txt", &lines("one", "3"), "beside");
    }

    /// Records where the work on `phase` begins.
    fn start(&self, phase: &str) {
        let head = head_of(&self.shared());
        let update = ["phase", "update", phase, "--roadmap", ROADMAP, "--no-edit"];
        self.rdm_in(
            &self.shared(),
            &[&update[..], &["--start-commit", &head]].concat(),
        );
    }

    /// Approves `base..HEAD` for `phase`, which is `reviewed` then.
    fn approve(&self, phase: &str, base: &str) -> String {
        let plan = self.plan(phase);
        let id = self.review("HEAD", "approve", &["--base", base, "--implements", &plan]);
        self.status(phase, "reviewed");
        id
    }

    /// One commit for `phase`, approved alone; the review.
    fn reviewed(&self, phase: &str) -> String {
        self.work(&format!("{phase}.rs"));
        self.approve(phase, "HEAD~1")
    }

    /// The answer of the check, whose exit status has to agree with it.
    fn check(&self, item: &str) -> Value {
        let args = ["worktree", "land-check", item, "--format", "json"];
        let out = self.command(self.primary(), &args).assert();
        let report: Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
        out.code(i32::from(report["blocked"].as_bool().unwrap()));
        report
    }

    /// [`check`](Self::check), which has to refuse and to leave everything
    /// as it is.
    fn refuses(&self, item: &str) -> Value {
        let before = self.state();
        let report = self.check(item);
        assert_eq!(report["blocked"], true, "{report:#}");
        assert_eq!(self.state(), before);
        assert_eq!(self.there(), (true, true));
        report
    }

    /// The subjects of the commits that the check of `item` refuses, where
    /// the approved ones are on the branch.
    fn unreviewed(&self, item: &str) -> Vec<String> {
        let report = self.refuses(item);
        assert_eq!(report["rebased"], false, "{report:#}");
        let named = each(&report["unreviewed"], "subject");
        named.iter().map(ToString::to_string).collect()
    }

    /// Reviews what the check says is ahead, for the roadmap or for the
    /// plan of a task; the review.
    fn review_again(&self, report: &Value, verdict: &str) -> String {
        let [base, head, branch] =
            ["base", "head", "branch"].map(|field| report[field].as_str().unwrap());
        let implements = match branch.strip_prefix("task/") {
            Some(task) => format!("plan/{task}-plan"),
            None => branch.to_string(),
        };
        let extra = ["--base", base, "--implements", &implements];
        let id = self.start_review_in(self.primary(), &format!("change/{head}"), &extra);
        self.submit(&id, verdict);
        id
    }

    /// Submits the draft `review`, which requests one change.
    fn requests_changes(&self, review: &str) {
        let comment = ["review", "comment", review, "--gating", "--no-edit"];
        self.rdm(&[&comment[..], &["--body", "Fix it."]].concat());
        self.submit(review, "request-changes");
    }

    /// Closes `review`, whose one comment was dealt with.
    fn addressed(&self, review: &str) {
        let addressed = ["--comment", "1", "--status", "addressed"];
        let close = [&addressed[..], &["--state", "addressed"]].concat();
        self.rdm(&[&["review", "update", review][..], &close].concat());
    }

    /// Approves what was committed since `review`, and that its one comment
    /// was dealt with; the new review.
    fn follow_up(&self, review: &str) -> String {
        let again = format!("rdm:review/{review}#c1");
        let extra = ["--follows", review, "--rechecked", &again];
        self.review("HEAD", "approve", &extra)
    }

    /// Lands `item`, with an approving review where the check asks for one
    /// after a rebase.
    fn land(&self, item: &str) -> Landed {
        let primary = self.primary();
        // 1. Check.
        let mut report = self.check(item);
        if report["blocked"] == true {
            assert_eq!(report["rebased"], true, "{report:#}");
            assert_eq!(each(&report["unapproved"], "item"), [""; 0]);
        }
        let branch = report["branch"].as_str().unwrap().to_string();
        let main = report["default_branch"].as_str().unwrap().to_string();
        // 2. `main` has no upstream here. 3. Rebase.
        if report["rebase"] == true {
            let wt = self.rdm(&[
                "worktree",
                "add",
                branch.strip_prefix("roadmap/").unwrap_or(&branch),
            ]);
            let wt = Path::new(wt.trim());
            assert_eq!(out(wt, &["status", "--porcelain"]), "");
            git(wt, &["rebase", &main]);
        }
        // 4. The project's checks. 5. Check again.
        report = self.check(item);
        assert_eq!(report["rebase"], false);
        let mut review = None;
        if report["blocked"] == true {
            assert_eq!(report["rebased"], true, "{report:#}");
            review = Some(self.review_again(&report, "approve"));
            report = self.check(item);
        }
        assert_eq!(report["blocked"], false, "{report:#}");
        // 6. Fast-forward.
        let [base, head] = ["base", "head"].map(|field| report[field].as_str().unwrap());
        assert_eq!(head_of(primary), base);
        git(primary, &["merge", "--ff-only", head]);
        // 7. Record.
        self.rdm(&["worktree", "land-record", item, "--base", base]);
        self.rdm(&["commit", "-m", "chore(plan): record a landing"]);
        let items = each(&report["items"], "item");
        // 8. Clean up.
        let remove = ["worktree", "remove", items[0], "--delete-branch"];
        let done = self.command(primary, &remove).assert();
        let done = done.get_output();
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
        Landed {
            base: base.to_string(),
            head: head.to_string(),
            range: format!("{base}..{head}"),
            items: items.iter().map(ToString::to_string).collect(),
            review,
            removed: if done.status.success() {
                Ok(text(&done.stdout))
            } else {
                Err(text(&done.stderr))
            },
        }
    }

    /// What `rdm <args> --format json` prints.
    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.rdm(&[args, &["--format", "json"]].concat())).unwrap()
    }

    fn phase(&self, phase: &str) -> Value {
        self.json(&["phase", "show", phase, "--roadmap", ROADMAP])
    }

    /// How many reviews there are.
    fn reviews(&self) -> usize {
        self.json(&["review", "list"]).as_array().unwrap().len()
    }

    /// Whether `main` has `file`.
    fn main_has(&self, file: &str) -> bool {
        self.primary().join(file).exists()
    }
}

fn assert_gone(world: &World, landed: &Landed) {
    assert!(landed.removed.is_ok(), "{landed:?}");
    assert_eq!(world.there(), (false, false));
}

// Criterion 1: the worktree and the branch are gone.

#[test]
fn landing_a_roadmap_by_any_name_removes_worktree_and_branch() {
    for moved in [false, true] {
        for item in ["auth", "auth/tokens", "auth/2"] {
            let world = World::landing(&["tokens", "login", "later"]);
            world.reviewed("tokens");
            world.reviewed("login");
            if moved {
                world.main_moves();
            }
            let reviews = world.reviews();
            let landed = world.land(item);
            assert_gone(&world, &landed);
            assert_eq!(landed.items, ["auth/tokens", "auth/login"]);
            // Criterion 4: no new review where `main` has not moved.
            assert_eq!(landed.review.is_some(), moved);
            assert_eq!(world.reviews(), reviews + usize::from(moved));
            assert_eq!(head_of(world.primary()), landed.head);
            for phase in ["tokens", "login"] {
                assert!(world.main_has(&format!("{phase}.rs")));
                assert_eq!(world.phase(phase)["status"], "done");
                assert_eq!(world.phase(phase)["commit"], landed.head.as_str());
            }
            assert_eq!(world.phase("later")["status"], "not-started");
        }
    }
}

/// A worktree of the task `fix`, with one approved commit.
fn task_world() -> (World, PathBuf) {
    let world = World::landing(&[]);
    world.rdm(&["task", "create", "fix", "--title", "Fix", "--no-edit"]);
    let plan = world.plan_for("task/fix", "fix-plan");
    let wt = PathBuf::from(world.rdm(&["worktree", "add", "task/fix"]).trim());
    commit(&wt, "fix.rs", "fix", "fix.rs");
    let extra = ["--base", "main", "--implements", &plan];
    let id = world.start_review_in(&wt, "change/HEAD", &extra);
    world.submit(&id, "approve");
    world.rdm(&["task", "update", "fix", "--status", "reviewed", "--no-edit"]);
    (world, wt)
}

#[test]
fn a_task_lands_as_a_roadmap_does() {
    for moved in [false, true] {
        let (world, wt) = task_world();
        if moved {
            world.main_moves();
        }
        let landed = world.land("task/fix");
        assert!(landed.removed.is_ok(), "{landed:?}");
        assert!(!wt.exists());
        assert_eq!(out(world.primary(), &["branch", "--list", "task/fix"]), "");
        assert_eq!(landed.items, ["task/fix"]);
        assert_eq!(landed.review.is_some(), moved);
        assert!(world.main_has("fix.rs"));
        assert_eq!(world.json(&["task", "show", "fix"])["status"], "done");
    }
}

#[test]
fn a_task_with_an_unreviewed_commit_does_not_land() {
    let (world, wt) = task_world();
    commit(&wt, "more.rs", "more", "more.rs");
    let report = world.check("task/fix");
    assert_eq!(report["blocked"], true);
    assert_eq!(each(&report["unreviewed"], "subject"), ["more.rs"]);
}

// Criterion 3: a commit that no approving review covers.

#[test]
fn an_unreviewed_commit_is_named_whatever_its_phase_is_at() {
    for started in [false, true] {
        for place in 0..3 {
            let world = World::landing(&["parked", "tokens", "login"]);
            let parked = |now: usize| {
                if now == place {
                    if started {
                        world.start("parked");
                    }
                    world.work("parked.rs");
                }
            };
            parked(0);
            world.reviewed("tokens");
            parked(1);
            world.reviewed("login");
            parked(2);
            for status in [
                "not-started",
                "in-progress",
                "needs-review",
                "blocked",
                "wont-fix",
            ] {
                world.status("parked", status);
                for item in ["auth", "auth/tokens"] {
                    assert_eq!(world.unreviewed(item), ["parked.rs"], "{status} {place}");
                }
            }
            assert!(!world.main_has("parked.rs"));
        }
    }
}

#[test]
fn only_the_approval_of_a_reviewed_or_done_phase_covers_commits() {
    let world = World::landing(&["parked", "tokens"]);
    world.reviewed("parked");
    world.reviewed("tokens");
    for status in [
        "not-started",
        "in-progress",
        "needs-review",
        "blocked",
        "wont-fix",
    ] {
        world.status("parked", status);
        assert_eq!(world.unreviewed("auth"), ["parked.rs"], "{status}");
    }
    for status in ["reviewed", "done"] {
        world.status("parked", status);
        assert_eq!(world.check("auth")["blocked"], false, "{status}");
    }
}

#[test]
fn a_commit_in_a_reviewed_range_is_covered_whatever_phase_it_was_made_for() {
    let world = World::landing(&["parked", "tokens"]);
    world.start("parked");
    world.work("parked.rs");
    world.status("parked", "blocked");
    world.work("tokens.rs");
    world.approve("tokens", "main");
    let report = world.check("auth");
    assert_eq!(report["blocked"], false, "{report:#}");
    assert_eq!(each(&report["items"], "item"), ["auth/tokens"]);
}

#[test]
fn a_roadmap_review_lets_no_unreviewed_commit_in_while_the_approved_ones_are_there() {
    let world = World::landing(&["parked", "tokens"]);
    world.reviewed("tokens");
    world.work("parked.rs");
    let report = world.refuses("auth");
    world.review_again(&report, "approve");
    assert_eq!(world.unreviewed("auth"), ["parked.rs"]);
}

#[test]
fn a_dismissed_approval_covers_nothing() {
    let world = World::landing(&["tokens", "login"]);
    let review = world.reviewed("tokens");
    world.reviewed("login");
    world.rdm(&["review", "update", &review, "--state", "dismissed"]);
    let report = world.refuses("auth/login");
    assert_eq!(each(&report["unapproved"], "item"), ["auth/tokens"]);
    assert_eq!(each(&report["unreviewed"], "subject"), ["tokens.rs"]);
}

#[test]
fn a_commit_that_a_patch_does_not_show_is_named() {
    // An empty one.
    let world = World::landing(&["tokens"]);
    world.reviewed("tokens");
    let wt = world.shared();
    git(&wt, &["commit", "-q", "--allow-empty", "-m", "nothing"]);
    assert_eq!(world.unreviewed("auth"), ["nothing"]);

    // A merge, of a branch that was approved.
    let world = World::landing(&["tokens"]);
    let wt = world.shared();
    git(&wt, &["checkout", "-q", "-b", "side"]);
    world.work("tokens.rs");
    let plan = world.plan("tokens");
    let review = ["--base", "main", "--implements", &plan];
    world.review("HEAD", "approve", &review);
    world.status("tokens", "reviewed");
    git(&wt, &["checkout", "-q", "roadmap/auth"]);
    git(&wt, &["merge", "-q", "--no-ff", "-m", "merge", "side"]);
    assert_eq!(world.unreviewed("auth"), ["merge"]);

    // A submodule that is moved, where its changes are hidden.
    let world = World::landing(&["tokens"]);
    let wt = world.shared();
    let modules = "[submodule \"sub\"]\n\tpath = sub\n\turl = ./sub\n\tignore = all\n";
    commit(&wt, ".gitmodules", modules, "submodule");
    let gitlink = |sha: &str, message: &str| {
        let entry = format!("160000,{sha},sub");
        git(&wt, &["update-index", "--add", "--cacheinfo", &entry]);
        git(&wt, &["commit", "-q", "--allow-empty", "-m", message]);
    };
    gitlink(&head_of(&wt), "add it");
    world.approve("tokens", "main");
    gitlink(&head_of(&wt), "move it");
    assert_eq!(world.unreviewed("auth"), ["move it"]);
}

// Criterion 4: all is covered, and `main` has not moved.

#[test]
fn a_chain_of_follow_ups_covers_the_range_of_all_of_it() {
    let world = World::landing(&["tokens"]);
    let plan = world.plan("tokens");
    world.work("tokens.rs");
    let extra = ["--base", "main", "--implements", &plan];
    let first = world.start_review("change/HEAD", &extra);
    world.requests_changes(&first);
    world.work("fix.rs");
    let second = world.follow_up(&first);
    world.status("tokens", "reviewed");
    // The review that it follows is still open.
    let report = world.refuses("auth");
    let reason = each(&report["unapproved"], "reason")[0];
    assert!(reason.contains("chain"), "{reason}");
    world.addressed(&first);

    let report = world.check("auth");
    assert_eq!(report["items"][0]["approved_by"], second.as_str());
    assert_eq!(report["items"][0]["reviews"][0]["base"], report["base"]);
    let landed = world.land("auth");
    assert_eq!(landed.review, None);
    assert_gone(&world, &landed);
}

#[test]
fn only_the_newest_head_of_an_amended_commit_has_to_be_there() {
    let world = World::landing(&["tokens"]);
    let old = world.reviewed("tokens");
    let wt = world.shared();
    fs::write(wt.join("tokens.rs"), "better").unwrap();
    git(&wt, &["commit", "-q", "-a", "--amend", "-m", "better"]);
    assert_eq!(world.refuses("auth")["rebased"], true);
    let extra = ["--base", "main", "--implements", "plan/tokens-plan"];
    let new = world.review("HEAD", "approve", &extra);
    let report = world.check("auth");
    assert_eq!(report["rebased"], false);
    assert_eq!(
        each(&report["items"][0]["reviews"], "review"),
        [old.as_str(), new.as_str()]
    );
    let landed = world.land("auth");
    assert_eq!(landed.review, None);
    assert_gone(&world, &landed);
}

#[test]
fn a_reviewed_phase_without_code_lands_along() {
    for alone in [false, true] {
        let world = World::landing(&["docs", "tokens"]);
        world.approve("docs", "HEAD");
        if !alone {
            world.reviewed("tokens");
        }
        let landed = world.land("auth/docs");
        assert_eq!(landed.items.len(), if alone { 1 } else { 2 });
        assert_eq!(landed.base == landed.head, alone);
        assert_eq!(world.phase("docs")["commit"], landed.head.as_str());
        assert_gone(&world, &landed);
    }
}

#[test]
fn a_phase_that_is_done_but_not_on_main_lands_with_the_branch() {
    for moved in [false, true] {
        let world = World::landing(&["tokens", "login"]);
        world.reviewed("tokens");
        world.status("tokens", "done");
        world.reviewed("login");
        if moved {
            world.main_moves();
        }
        let landed = world.land("auth");
        assert_eq!(landed.items, ["auth/login"]);
        assert!(world.main_has("tokens.rs") && world.main_has("login.rs"));
        assert_gone(&world, &landed);
    }
}

#[test]
fn an_approved_merge_lands_and_is_reviewed_again_when_a_rebase_drops_it() {
    // Of the default branch, which is not behind then.
    let world = World::landing(&["tokens"]);
    world.work("tokens.rs");
    world.main_moves();
    let wt = world.shared();
    git(&wt, &["merge", "-q", "-m", "merge main", "main"]);
    world.approve("tokens", "main~1");
    let landed = world.land("auth");
    assert_eq!(landed.review, None);
    assert_gone(&world, &landed);

    // Of another branch.
    for moved in [false, true] {
        let world = World::landing(&["tokens"]);
        let wt = world.shared();
        git(&wt, &["checkout", "-q", "-b", "side"]);
        world.work("tokens.rs");
        git(&wt, &["checkout", "-q", "roadmap/auth"]);
        git(&wt, &["merge", "-q", "--no-ff", "-m", "merge", "side"]);
        world.approve("tokens", "main");
        if moved {
            world.main_moves();
        }
        let landed = world.land("auth");
        assert_eq!(landed.review.is_some(), moved);
        assert_gone(&world, &landed);
    }
}

// Criterion 5: after a rebase.

/// Two `reviewed` phases and one without code; `main` changes a line that
/// `tokens` changed.
fn world_with_a_conflict() -> World {
    let world = World::landing(&["tokens", "login", "docs"]);
    let wt = world.shared();
    commit(&wt, "lines.txt", &lines("1", "three"), "change a line");
    world.approve("tokens", "HEAD~1");
    world.reviewed("login");
    world.approve("docs", "HEAD");
    commit(world.primary(), "lines.txt", &lines("1", "main"), "main's");
    world
}

/// Rebases the branch, and resolves the conflict.
fn rebase_and_resolve(world: &World) {
    let wt = world.shared();
    conflicts(&wt, &["rebase", "main"]);
    fs::write(wt.join("lines.txt"), lines("1", "both")).unwrap();
    git(&wt, &["add", "lines.txt"]);
    git(&wt, &["-c", "core.editor=true", "rebase", "--continue"]);
}

#[test]
fn a_conflict_that_is_aborted_leaves_everything_as_it_was() {
    let world = world_with_a_conflict();
    let before = world.state();
    let report = world.check("auth");
    assert_eq!(
        (&report["blocked"], &report["rebase"]),
        (&false.into(), &true.into())
    );
    conflicts(&world.shared(), &["rebase", "main"]);
    git(&world.shared(), &["rebase", "--abort"]);
    assert_eq!(world.state(), before);
    assert_eq!(world.check("auth"), report);
}

#[test]
fn one_roadmap_review_lands_every_reviewed_phase_after_a_rebase() {
    for how in ["clean", "conflict", "by hand"] {
        let world = if how == "conflict" {
            let world = world_with_a_conflict();
            rebase_and_resolve(&world);
            world
        } else {
            let world = World::landing(&["tokens", "login", "docs"]);
            world.reviewed("tokens");
            world.reviewed("login");
            world.approve("docs", "HEAD");
            world.main_moves();
            let wt = world.shared();
            if how == "clean" {
                git(&wt, &["rebase", "-q", "main"]);
            } else {
                git(&wt, &["reset", "-q", "--soft", "HEAD~2"]);
                git(&wt, &["commit", "-q", "-m", "in one"]);
                git(&wt, &["rebase", "-q", "main"]);
            }
            world
        };
        for item in ["auth", "auth/tokens", "auth/docs"] {
            let report = world.refuses(item);
            assert_eq!(report["rebased"], true, "{how}");
            assert_eq!(report["rebase"], false);
            assert_eq!(each(&report["unapproved"], "item"), [""; 0]);
        }
        let reviews = world.reviews();
        let landed = world.land("auth");
        assert_eq!(world.reviews(), reviews + 1);
        assert_eq!(landed.items, ["auth/tokens", "auth/login", "auth/docs"]);
        assert_gone(&world, &landed);
    }
}

#[test]
fn one_roadmap_review_is_enough_when_only_a_done_phase_had_commits() {
    let world = World::landing(&["docs", "tokens"]);
    // Approved where the branch began, which stays in its history.
    world.approve("docs", "HEAD");
    world.reviewed("tokens");
    world.status("tokens", "done");
    world.main_moves();
    let landed = world.land("auth");
    assert!(landed.review.is_some());
    assert_eq!(landed.items, ["auth/docs"]);
    assert!(world.main_has("tokens.rs"));
    assert_gone(&world, &landed);
}

#[test]
fn a_done_phase_that_was_rebased_before_it_landed_is_in_nobodys_way() {
    // Whether `tokens` records the commit it landed with, and whether `docs`
    // was approved before that.
    for (recorded, before) in [(true, true), (true, false), (false, false)] {
        let world = World::landing(&["docs", "tokens", "login", "parked"]);
        if before {
            world.approve("docs", "HEAD");
        }
        world.reviewed("tokens");
        world.main_moves();
        git(&world.shared(), &["rebase", "-q", "main"]);
        world.fast_forward();
        let head = head_of(world.primary());
        let done = ["phase", "update", "tokens", "--status", "done", "--no-edit"];
        let done = [&done[..], &["--roadmap", ROADMAP]].concat();
        let commit = ["--commit", &head];
        world.rdm(&[&done[..], if recorded { &commit } else { &[] }].concat());
        if !before {
            world.approve("docs", "HEAD");
        }

        // The branch as it is now was never rebased.
        assert_eq!(world.check("auth")["blocked"], false);
        world.work("parked.rs");
        let report = world.refuses("auth");
        world.review_again(&report, "approve");
        assert_eq!(world.unreviewed("auth"), ["parked.rs"], "{recorded}");
        world.reviewed("login");
        assert_eq!(world.unreviewed("auth"), ["parked.rs"], "{recorded}");
        world.approve("parked", "HEAD~2");
        assert_eq!(world.check("auth")["blocked"], false);
    }
}

#[test]
fn no_other_roadmap_review_is_enough() {
    let world = world_with_a_conflict();
    let create = ["roadmap", "create", "other", "--title", "Other"];
    world.rdm(&[&create[..], &["--no-edit"]].concat());
    rebase_and_resolve(&world);
    let report = world.refuses("auth");
    let still = |what: &str| {
        let again = world.refuses("auth");
        assert_eq!(again["rebased"], true, "{what}");
        assert_eq!(again["unreviewed"], report["unreviewed"], "{what}");
    };
    world.review_again(&report, "request-changes");
    still("requests changes");
    let dismissed = world.review_again(&report, "approve");
    world.rdm(&["review", "update", &dismissed, "--state", "dismissed"]);
    still("dismissed");
    for (head, base, roadmap) in [
        ("HEAD", "main", "roadmap/other"),
        ("HEAD", "main~1", "roadmap/auth"),
        ("HEAD~1", "main", "roadmap/auth"),
    ] {
        let extra = ["--base", base, "--implements", roadmap];
        world.review(head, "approve", &extra);
        still(&format!("{base}..{head} of {roadmap}"));
    }
    let review = world.review_again(&report, "approve");
    let passes = world.check("auth");
    assert_eq!(passes["blocked"], false);
    assert_eq!(each(&passes["items"], "approved_by"), [review.as_str(); 3]);
    // `main` moves again.
    commit(world.primary(), "more.txt", "more", "more");
    still("before `main` moved");
    let landed = world.land("auth");
    assert!(landed.review.is_some());
    assert_gone(&world, &landed);
}

#[test]
fn a_fix_after_requested_changes_lands_with_a_follow_up() {
    let world = world_with_a_conflict();
    rebase_and_resolve(&world);
    let report = world.refuses("auth");
    assert_eq!(report["rebased"], true);
    let extra = ["--base", "main", "--implements", "roadmap/auth"];
    let first = world.start_review("change/HEAD", &extra);
    world.requests_changes(&first);
    world.work("fix.rs");
    world.addressed(&first);
    world.refuses("auth");
    let second = world.follow_up(&first);
    let report = world.check("auth");
    assert_eq!(report["blocked"], false, "{report:#}");
    assert_eq!(report["items"][0]["approved_by"], second.as_str());
    let landed = world.land("auth");
    assert_eq!(landed.review, None);
    assert!(world.main_has("fix.rs"));
    assert_gone(&world, &landed);
}

#[test]
fn what_main_has_already_needs_a_review_of_the_empty_range() {
    let world = World::landing(&["tokens"]);
    world.reviewed("tokens");
    world.main_moves();
    git(world.primary(), &["cherry-pick", "roadmap/auth"]);
    let landed = world.land("auth");
    assert!(landed.review.is_some());
    assert_eq!(landed.base, landed.head);
    assert_gone(&world, &landed);
}

// Criterion 6: a roadmap review gives no phase a status.

#[test]
fn a_roadmap_review_makes_no_phase_reviewed() {
    let world = World::landing(&["tokens"]);
    world.rdm(&["config", "set", "gates.reviewed", "true"]);
    let plan = world.plan("tokens");
    let review = world.start_review(&plan, &[]);
    world.submit(&review, "approve");
    world.work("tokens.rs");
    let extra = ["--base", "main", "--implements", "roadmap/auth"];
    world.review("HEAD", "approve", &extra);
    let update = ["phase", "update", "tokens", "--status", "reviewed"];
    let refused = world.refused(&[&update[..], &["--no-edit", "--roadmap", ROADMAP]].concat());
    assert!(refused.contains("no approving change review"), "{refused}");
}

#[test]
fn a_phase_that_is_not_reviewed_keeps_its_status_when_its_commits_land() {
    for status in ["in-progress", "blocked"] {
        let world = World::landing(&["tokens", "login"]);
        world.reviewed("tokens");
        world.status("login", status);
        world.work("login.rs");
        world.main_moves();
        assert_eq!(world.unreviewed("auth"), ["login.rs"]);
        // Rebased by hand, whose the commits are cannot be told any more.
        git(&world.shared(), &["rebase", "-q", "main"]);
        let landed = world.land("auth");
        assert_eq!(landed.items, ["auth/tokens"]);
        assert!(world.main_has("login.rs"));
        let login = world.phase("login");
        assert_eq!(login["status"], status);
        assert_eq!(login["commit"], Value::Null);
        assert_eq!(record(&login), NO_RECORD);
        // Somebody may be at work there, unless it is `blocked`.
        if status == "blocked" {
            assert_gone(&world, &landed);
        } else {
            let kept = landed.removed.unwrap_err();
            assert!(kept.contains("phase 'auth/login' is in-progress"), "{kept}");
            assert_eq!(world.there(), (true, true));
        }
    }
}

// Which approvals count, and what the check refuses to answer.

#[test]
fn an_approval_without_a_base_does_not_count() {
    let world = World::landing(&["tokens"]);
    let review = world.reviewed("tokens");
    world.without_base(&review);
    let report = world.refuses("auth");
    let reason = each(&report["unapproved"], "reason")[0];
    assert!(reason.contains("records no base"), "{reason}");
    assert_eq!(each(&report["unreviewed"], "subject"), ["tokens.rs"]);
}

#[test]
fn an_approval_whose_commits_git_has_removed_does_not_count() {
    let world = World::landing(&["tokens"]);
    let review = world.reviewed("tokens");
    let wt = world.shared();
    git(&wt, &["commit", "-q", "--amend", "-m", "again"]);
    git(
        &wt,
        &["update-ref", "-d", &format!("refs/rdm/reviews/{review}")],
    );
    git(&wt, &["reflog", "expire", "--expire=now", "--all"]);
    git(&wt, &["update-ref", "-d", "ORIG_HEAD"]);
    git(&wt, &["gc", "-q", "--prune=now"]);
    let report = world.refuses("auth");
    assert_eq!(report["rebased"], true);
    let note = report["notes"][0].as_str().unwrap();
    assert!(note.contains(&review) && note.contains("git no longer has"));
    // The review after a rebase makes up for it.
    assert_gone(&world, &world.land("auth"));
}

#[test]
fn the_default_branch_can_have_another_name() {
    for how in DefaultBranch::EACH {
        let world = World::landing(&["tokens"]);
        world.reviewed("tokens");
        world.main_moves();
        world.on_trunk(how);
        assert_eq!(world.check("auth")["default_branch"], "trunk", "{how:?}");
        assert_gone(&world, &world.land("auth"));
    }
}

#[test]
fn it_says_what_to_do_when_there_is_nothing_to_land() {
    let world = World::landing(&["tokens", "login"]);
    let check = |item: &str| world.refused(&["worktree", "land-check", item]);
    assert!(check("auth/absent").contains("not found"));
    for item in ["auth", "auth/tokens"] {
        let refused = check(item);
        assert!(refused.contains("nothing is `reviewed`"), "{refused}");
    }
    world.rdm(&["task", "create", "fix", "--title", "Fix", "--no-edit"]);
    assert!(check("task/fix").contains("nothing is `reviewed`"));

    // A phase that is not `reviewed`, where another one is.
    world.reviewed("tokens");
    let report = world.refuses("auth/login");
    assert_eq!(each(&report["unapproved"], "item"), ["auth/login"]);
    assert!(each(&report["unapproved"], "reason")[0].contains("`not-started`"));

    // Its branch is gone.
    let remove = ["worktree", "remove", "auth", "--delete-branch", "--force"];
    world.rdm(&remove);
    let refused = check("auth");
    assert!(
        refused.contains("no local branch 'roadmap/auth'"),
        "{refused}"
    );
}

// Criterion 8: what the items record.

/// What [`record`] finds in an item that never landed.
const NO_RECORD: [Value; 3] = [Value::Null, Value::Null, Value::Null];

/// The contributed fields of an item as `show --format json` has them:
/// what landed, what approved it, and what was reviewed.
fn record(shown: &Value) -> [Value; 3] {
    let fields = shown["contributed"].as_array();
    ["landed", "approved_by", "reviewed"].map(|name| {
        let field = format!("worktrees_{name}");
        let of_it = |f: &&Value| f["field"] == field.as_str();
        let found = fields.and_then(|fields| fields.iter().find(of_it));
        found.map_or(Value::Null, |f| f["value"].clone())
    })
}

#[test]
fn each_item_records_what_was_reviewed_what_landed_and_who_approved_it() {
    for moved in [false, true] {
        let world = World::landing(&["tokens", "login", "later"]);
        let base = head_of(world.primary());
        let tokens = world.reviewed("tokens");
        let middle = head_of(&world.shared());
        let login = world.reviewed("login");
        let tip = head_of(&world.shared());
        if moved {
            world.main_moves();
        }
        let landed = world.land("auth");
        for (phase, review, reviewed) in [
            ("tokens", &tokens, format!("{tokens} {base}..{middle}")),
            ("login", &login, format!("{login} {middle}..{tip}")),
        ] {
            let approved_by = landed.review.as_ref().unwrap_or(review);
            let shown = world.phase(phase);
            assert_eq!(shown["status"], "done");
            assert_eq!(shown["commit"], landed.head.as_str());
            assert_eq!(
                record(&shown),
                [
                    Value::from(landed.range.as_str()),
                    Value::from(approved_by.as_str()),
                    Value::from(vec![reviewed.as_str()])
                ]
            );
            let text = world.rdm(&["phase", "show", phase, "--roadmap", ROADMAP]);
            for part in [&landed.range, approved_by, &reviewed] {
                assert!(text.contains(part.as_str()), "{text}");
            }
        }
        assert_eq!(record(&world.phase("later")), NO_RECORD);
    }

    for moved in [false, true] {
        let (world, _) = task_world();
        if moved {
            world.main_moves();
        }
        let landed = world.land("task/fix");
        let [range, approved_by, reviewed] = record(&world.json(&["task", "show", "fix"]));
        assert_eq!(range, landed.range.as_str());
        let reviewed = reviewed.as_array().unwrap();
        assert_eq!(reviewed.len(), 1 + usize::from(moved));
        // The newest one, which after a rebase is that of the new range.
        let newest = reviewed.last().unwrap().as_str().unwrap();
        assert_eq!(
            newest,
            format!("{} {}", approved_by.as_str().unwrap(), landed.range)
        );
        let text = world.rdm(&["task", "show", "fix"]);
        assert!(text.contains(newest), "{text}");
    }
}

/// Two `reviewed` phases of one commit each, on `main` but not recorded;
/// where `main` stood before.
fn merged_but_not_recorded() -> (World, String) {
    let world = World::landing(&["tokens", "login"]);
    world.reviewed("tokens");
    world.reviewed("login");
    let base = world.check("auth")["base"].as_str().unwrap().to_string();
    world.fast_forward();
    world.rdm(&["commit", "-m", "chore(plan): before the record"]);
    (world, base)
}

/// Why `land-record` of `auth` with `base` is refused, which has to change
/// nothing.
fn refuses_record(world: &World, base: &str) -> String {
    let before = (world.phase("tokens"), world.phase("login"));
    let status = world.rdm(&["status"]);
    let refused = world.refused(&["worktree", "land-record", "auth", "--base", base]);
    assert_eq!((world.phase("tokens"), world.phase("login")), before);
    assert_eq!(world.rdm(&["status"]), status);
    refused
}

#[test]
fn a_landing_that_stopped_before_the_record_is_recorded_later() {
    let (world, base) = merged_but_not_recorded();
    // `main` has moved on by now, which does not matter.
    world.main_moves();
    world.rdm(&["worktree", "land-record", "auth/login", "--base", &base]);
    for phase in ["tokens", "login"] {
        let range = format!("{base}..{}", head_of(&world.shared()));
        assert_eq!(record(&world.phase(phase))[0], range.as_str());
    }
    // A second time there is nothing left to record.
    let again = refuses_record(&world, &base);
    assert!(again.contains("nothing is `reviewed`"), "{again}");
}

#[test]
fn nothing_is_recorded_before_the_merge() {
    let world = World::landing(&["tokens", "login"]);
    world.reviewed("tokens");
    world.reviewed("login");
    world.rdm(&["commit", "-m", "chore(plan): before the record"]);
    let refused = refuses_record(&world, "main");
    assert!(refused.contains("is not on 'main'"), "{refused}");
}

#[test]
fn a_wrong_base_is_refused_and_records_nothing() {
    let (world, _) = merged_but_not_recorded();
    git(world.primary(), &["branch", "side", "HEAD~2"]);
    git(world.primary(), &["checkout", "-q", "side"]);
    commit(world.primary(), "side.txt", "side", "side");
    git(world.primary(), &["checkout", "-q", "main"]);
    for (base, why) in [
        // Further back than `main` was.
        ("main~3", "no approving review covers"),
        ("side", "is not in the history of"),
        ("absent", "names no commit"),
    ] {
        let refused = refuses_record(&world, base);
        assert!(refused.contains(why), "{base}: {refused}");
    }

    // After a rebase only the base that was reviewed is the right one.
    let world = World::landing(&["tokens", "login"]);
    world.reviewed("tokens");
    world.reviewed("login");
    world.main_moves();
    git(&world.shared(), &["rebase", "-q", "main"]);
    world.review_again(&world.check("auth"), "approve");
    world.fast_forward();
    world.rdm(&["commit", "-m", "chore(plan): before the record"]);
    for base in ["main", "main~1", "main~3"] {
        let refused = refuses_record(&world, base);
        assert!(refused.contains("rebased"), "{base}: {refused}");
    }
    world.rdm(&["worktree", "land-record", "auth", "--base", "main~2"]);
}

#[test]
fn the_base_can_be_after_the_start_of_an_approved_range() {
    // The branch followed `main` before the work began.
    let world = World::landing(&["tokens"]);
    world.main_moves();
    git(&world.shared(), &["merge", "-q", "--ff-only", "main"]);
    world.work("tokens.rs");
    world.approve("tokens", "main~1");
    let landed = world.land("auth");
    assert_eq!(record(&world.phase("tokens"))[0], landed.range.as_str());
}

#[test]
fn an_approved_range_can_hold_the_commits_of_a_phase_that_has_landed() {
    let world = World::landing(&["tokens", "login"]);
    world.reviewed("tokens");
    let first = world.land("auth");
    world.add();
    world.work("login.rs");
    world.approve("login", "main~1");
    let second = world.land("auth");
    assert_eq!(second.base, first.head);
    assert_eq!(record(&world.phase("login"))[0], second.range.as_str());
}

#[test]
fn a_merged_default_branch_is_the_right_base() {
    let world = World::landing(&["tokens"]);
    world.work("tokens.rs");
    world.main_moves();
    let wt = world.shared();
    git(&wt, &["merge", "-q", "-m", "merge main", "main"]);
    // From before the merged commit, which is part of the range then.
    world.approve("tokens", "main~1");
    let base = head_of(world.primary());
    let landed = world.land("auth");
    assert_eq!(landed.base, base);
    assert_eq!(record(&world.phase("tokens"))[0], landed.range.as_str());
}

#[test]
fn a_reopened_item_keeps_the_record_of_the_landing_until_the_next() {
    let world = World::landing(&["tokens"]);
    world.reviewed("tokens");
    let first = world.land("auth");
    world.status("tokens", "in-progress");
    assert_eq!(record(&world.phase("tokens"))[0], first.range.as_str());

    world.add();
    world.work("more.rs");
    let extra = ["--base", "main", "--implements", "plan/tokens-plan"];
    let review = world.review("HEAD", "approve", &extra);
    world.status("tokens", "reviewed");
    let second = world.land("auth");
    let [landed, approved_by, reviewed] = record(&world.phase("tokens"));
    assert_eq!(landed, second.range.as_str());
    assert_eq!(approved_by, review.as_str());
    assert_eq!(reviewed.as_array().unwrap().len(), 2);
}
