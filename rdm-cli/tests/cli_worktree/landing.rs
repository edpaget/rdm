//! Landing the reviewed commits of a roadmap's shared branch, with the
//! commands the `rdm-land` skill gives, in their order.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::shared::{ROADMAP, World, out};
use crate::{git, git_test_support, head_of};

/// What a landing did.
#[derive(Debug)]
struct Landed {
    /// The commit that the phases record.
    commit: String,
    /// Where the project's checks ran, if they did, and the files there.
    checked: Option<(PathBuf, Vec<String>)>,
    /// The phases that were set to `done`.
    phases: Vec<String>,
    /// What each `worktree remove` printed, or why the last was refused.
    removed: Vec<Result<String, String>>,
}

/// Where `main` stands when a landing begins.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Main {
    /// Where the branch began.
    Same,
    /// Further on.
    Moved,
    /// Further on, and the branch was rebased onto it already.
    Rebased,
}

const EACH_MAIN: [Main; 3] = [Main::Same, Main::Moved, Main::Rebased];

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

fn strings(value: &Value) -> Vec<&str> {
    let list = value.as_array().unwrap();
    list.iter().map(|v| v.as_str().unwrap()).collect()
}

/// The `field` of each entry of a list.
fn each<'v>(list: &'v Value, field: &str) -> Vec<&'v str> {
    let list = list.as_array().unwrap();
    list.iter().map(|v| v[field].as_str().unwrap()).collect()
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|name| name != ".git")
        .collect();
    names.sort();
    names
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

    /// The commit of `tokens` that changes `lines.txt`.
    fn work_on_lines(&self, middle: &str) -> String {
        commit(
            &self.shared(),
            "lines.txt",
            &lines("1", middle),
            "change a line",
        )
    }

    /// Moves `main` on, or the branch with it.
    fn main_is(&self, main: Main) {
        if main != Main::Same {
            commit(self.primary(), "lines.txt", &lines("one", "3"), "beside");
        }
        if main == Main::Rebased {
            git(&self.shared(), &["rebase", "-q", "main"]);
        }
    }

    /// `rdm <args>` in the worktree of the roadmap.
    fn rdm_there(&self, args: &[&str]) -> String {
        self.rdm_in(&self.shared(), args)
    }

    /// Records where the work on `phase` begins.
    fn start(&self, phase: &str) {
        let head = head_of(&self.shared());
        self.rdm_there(&[
            "phase",
            "update",
            phase,
            "--start-commit",
            &head,
            "--no-edit",
            "--roadmap",
            ROADMAP,
        ]);
    }

    fn plan(&self, phase: &str) -> String {
        let plan = format!("{phase}-plan");
        self.rdm(&[
            "plan",
            "create",
            &plan,
            "--title",
            &plan,
            "--implements",
            &format!("phase/{ROADMAP}/{phase}"),
            "--body",
            "Do it.",
            "--no-edit",
        ]);
        format!("plan/{plan}")
    }

    /// Starts a review `on` something; its id.
    fn start_review(&self, on: &str, extra: &[&str]) -> String {
        let args = ["review", "start", "--on", on, "--no-edit"];
        let args = [&args[..], &["--format", "json"], extra].concat();
        let review: Value = serde_json::from_str(&self.rdm_there(&args)).unwrap();
        review["id"].as_str().unwrap().to_string()
    }

    fn submit(&self, review: &str, verdict: &str) {
        let args = ["review", "submit", review, "--verdict", verdict];
        self.rdm(&[&args[..], &["--body", "Read.", "--no-edit"]].concat());
    }

    /// Submits a review of `head` with `verdict`; its id.
    fn review(&self, head: &str, verdict: &str, extra: &[&str]) -> String {
        let id = self.start_review(&format!("change/{head}"), extra);
        self.submit(&id, verdict);
        id
    }

    /// Approves `base..HEAD` for `phase`, which is `reviewed` then.
    fn approve(&self, phase: &str, base: &str) -> String {
        let plan = self.plan(phase);
        let id = self.review("HEAD", "approve", &["--base", base, "--implements", &plan]);
        self.status(phase, "reviewed");
        id
    }

    /// One commit for `phase`, approved alone.
    fn reviewed(&self, phase: &str) -> String {
        let sha = self.work(&format!("{phase}.rs"));
        self.approve(phase, "HEAD~1");
        sha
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
        assert_eq!(report["commit"], Value::Null);
        assert_eq!(report["phases"], serde_json::json!([]));
        assert_eq!(self.state(), before);
        report
    }

    /// Lands `item`.
    fn land(&self, item: &str) -> Landed {
        let primary = self.primary();
        let report = self.check(item);
        assert_eq!(report["blocked"], false, "{report:#}");
        let branch = report["branch"].as_str().unwrap();
        let mut checked = None;
        let run_checks = |dir: &Path| Some((dir.to_path_buf(), entries(dir)));
        let landed = if report["tip"] == true {
            let wt = self.rdm(&["worktree", "add", ROADMAP]);
            let wt = Path::new(wt.trim());
            assert_eq!(out(wt, &["status", "--porcelain"]), "");
            git(wt, &["rebase", "main"]);
            checked = run_checks(wt);
            let landed = head_of(wt);
            git(primary, &["merge", "--ff-only", &landed]);
            landed
        } else if let Some(commit) = report["commit"].as_str() {
            let id = format!("land-{}", &commit[..12]);
            let source = primary.to_str().unwrap();
            let land = self.rdm(&[
                "worktree",
                "throwaway",
                &id,
                "--head",
                commit,
                "--source",
                source,
            ]);
            let land = Path::new(land.trim());
            git(land, &["rebase", "main"]);
            checked = run_checks(land);
            let landed = head_of(land);
            git(primary, &["merge", "--ff-only", &landed]);
            self.rdm(&["worktree", "throwaway-remove", &id, "--source", source]);
            assert!(!land.exists());
            landed
        } else {
            out(primary, &["rev-parse", "main"])
        };
        assert_eq!(head_of(primary), landed);

        let phases = strings(&report["phases"]);
        for phase in &phases {
            let (roadmap, stem) = phase.split_once('/').unwrap();
            self.rdm(&[
                "phase",
                "update",
                stem,
                "--status",
                "done",
                "--commit",
                &landed,
                "--no-edit",
                "--roadmap",
                roadmap,
            ]);
        }
        self.rdm(&["commit", "-m", "chore(plan): mark items done after landing"]);

        let target = phases[0];
        let mut removed = Vec::new();
        loop {
            let args = ["worktree", "remove", target, "--delete-branch"];
            let out = self.command(primary, &args).assert();
            let out = out.get_output();
            let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
            if !out.status.success() {
                removed.push(Err(text(&out.stderr)));
                break;
            }
            removed.push(Ok(text(&out.stdout)));
            // Another branch: a leftover worktree of the phase alone.
            if text(&out.stdout).contains(&format!("(branch {branch})")) || removed.len() > 1 {
                break;
            }
        }
        Landed {
            commit: landed,
            checked,
            phases: phases.iter().map(ToString::to_string).collect(),
            removed,
        }
    }

    fn phase(&self, phase: &str) -> Value {
        let args = ["phase", "show", phase, "--roadmap", ROADMAP];
        let shown = self.rdm(&[&args[..], &["--format", "json"]].concat());
        serde_json::from_str(&shown).unwrap()
    }

    /// The ids of all reviews.
    fn reviews(&self) -> Vec<String> {
        let list = self.rdm(&["review", "list", "--format", "json"]);
        let list: Value = serde_json::from_str(&list).unwrap();
        let mut ids: Vec<String> = each(&list, "id").iter().map(ToString::to_string).collect();
        ids.sort();
        ids
    }

    /// Whether `main` has `file`.
    fn main_has(&self, file: &str) -> bool {
        self.primary().join(file).exists()
    }
}

/// `stays` is what a refused clean-up says.
fn assert_stays(world: &World, landed: &Landed, stays: &str) {
    let last = landed.removed.last().unwrap().as_ref().unwrap_err();
    assert!(last.contains(stays), "{last}");
    assert_eq!(world.there(), (true, true));
}

fn assert_gone(world: &World, landed: &Landed) {
    assert!(landed.removed.iter().all(Result::is_ok), "{landed:?}");
    assert_eq!(world.there(), (false, false));
}

// Criterion 1: the worktree and the branch are gone.

#[test]
fn landing_the_last_phase_with_commits_removes_worktree_and_branch() {
    for item in ["auth/tokens", "auth/1", "auth"] {
        let world = World::landing(&["tokens", "login"]);
        world.reviewed("tokens");
        let landed = world.land(item);
        assert_eq!(landed.phases, ["auth/tokens"]);
        assert_gone(&world, &landed);
        let phase = world.phase("tokens");
        assert_eq!(phase["status"], "done");
        assert_eq!(phase["commit"], landed.commit.as_str());
    }
}

#[test]
fn a_leftover_worktree_of_the_phase_goes_with_the_shared_one() {
    let world = World::landing(&["tokens"]);
    world.reviewed("tokens");
    world.rdm(&["worktree", "add", "auth/tokens"]);
    let landed = world.land("auth/tokens");
    assert_eq!(landed.removed.len(), 2);
    assert_gone(&world, &landed);
    assert_eq!(out(world.primary(), &["branch"]), "* main");
}

/// The commits of `tokens` are on `main` under other ids.
fn landed_by_patch(world: &World) {
    commit(world.primary(), "lines.txt", &lines("one", "3"), "beside");
    git(
        world.primary(),
        &["cherry-pick", &format!("main..roadmap/{ROADMAP}")],
    );
}

#[test]
fn a_branch_that_is_on_main_by_patch_only_goes_without_moving_main() {
    let world = World::landing(&["tokens"]);
    world.work_on_lines("three");
    world.approve("tokens", "main");
    landed_by_patch(&world);
    let main = head_of(world.primary());
    let report = world.check("auth/tokens");
    assert_eq!(
        (&report["commit"], &report["tip"]),
        (&Value::Null, &true.into())
    );
    let landed = world.land("auth/tokens");
    assert_eq!(landed.commit, main);
    assert_gone(&world, &landed);
}

#[test]
fn an_empty_commit_at_the_end_lands_along_also_when_the_rest_is_on_main() {
    for by_patch in [false, true] {
        let world = World::landing(&["tokens"]);
        world.work_on_lines("three");
        world.approve("tokens", "main");
        if by_patch {
            landed_by_patch(&world);
        }
        let main = head_of(world.primary());
        git(
            &world.shared(),
            &["commit", "-q", "--allow-empty", "-m", "nothing"],
        );
        let report = world.check("auth");
        assert_eq!(report["commit"].is_null(), by_patch);
        assert_eq!(report["tip"], true);
        let landed = world.land("auth");
        // The merge runs in this case too, or the branch would stay ahead.
        assert_ne!(landed.commit, main);
        assert_gone(&world, &landed);
    }
}

#[test]
fn two_phases_land_one_after_the_other() {
    for main in EACH_MAIN {
        let world = World::landing(&["tokens", "login"]);
        world.reviewed("tokens");
        world.reviewed("login");
        world.main_is(main);
        let first = world.land("auth/tokens");
        assert_eq!(first.phases, ["auth/tokens"]);
        assert_stays(&world, &first, "has commits that are not on 'main'");
        assert!(world.main_has("tokens.rs") && !world.main_has("login.rs"));
        assert_eq!(world.phase("login")["status"], "reviewed");
        let second = world.land("auth/login");
        assert_eq!(second.phases, ["auth/login"]);
        assert_gone(&world, &second);
        assert!(world.main_has("login.rs"));
    }
}

// Criteria 2 and 3: what follows the reviewed commits stays, and is not on
// `main`.

#[test]
fn unreviewed_commits_that_follow_stay_with_worktree_and_branch() {
    for main in EACH_MAIN {
        let world = World::landing(&["tokens", "login"]);
        world.work_on_lines("three");
        world.work("tokens.rs");
        world.approve("tokens", "main");
        world.status("login", "in-progress");
        world.work("login.rs");
        world.main_is(main);
        fs::write(world.shared().join("draft.txt"), "draft\n").unwrap();
        let before = world.state();
        let reviews = world.reviews();

        let landed = world.land("auth/tokens");
        let (dir, files) = landed.checked.as_ref().unwrap();
        assert_ne!(*dir, world.shared());
        assert!(files.contains(&"tokens.rs".to_string()));
        assert!(!files.contains(&"login.rs".to_string()), "{files:?}");
        assert!(world.main_has("tokens.rs") && !world.main_has("login.rs"));
        assert_eq!(
            out(world.primary(), &["log", "-1", "--format=%s", "main"]),
            "tokens.rs"
        );
        assert_stays(&world, &landed, "roadmap/auth");
        for force in [&[][..], &["--force"]] {
            let remove = ["worktree", "remove", "auth/tokens", "--delete-branch"];
            world.refused(&[&remove[..], force].concat());
        }
        assert_eq!(world.there(), (true, true));
        assert_eq!(world.state()[1..], before[1..], "{main:?}");
        assert_eq!(world.phase("tokens")["status"], "done");
        // Criterion 7: the review from before the rebase was enough.
        assert_eq!(world.reviews(), reviews);
    }
}

// Criterion 4: unreviewed commits before or among them.

#[test]
fn an_unreviewed_commit_before_is_named_whatever_its_phase_is_at() {
    for main in EACH_MAIN {
        for started in [false, true] {
            let world = World::landing(&["parked", "tokens"]);
            if started {
                world.start("parked");
            }
            world.work("parked.rs");
            world.start("tokens");
            world.work_on_lines("three");
            // The range that `review start` takes without a base, which the
            // recorded start of the phase cuts down.
            world.approve("tokens", "main");
            world.main_is(main);
            for status in ["not-started", "in-progress", "blocked", "wont-fix"] {
                world.status("parked", status);
                for item in ["auth/tokens", "auth"] {
                    let report = world.refuses(item);
                    assert_eq!(each(&report["unreviewed"], "subject"), ["parked.rs"]);
                    assert_eq!(report["missing"], serde_json::json!([]));
                    assert_eq!(report["changed"], serde_json::json!([]));
                }
                assert!(!world.main_has("parked.rs"));
            }
        }
    }
}

#[test]
fn a_commit_between_two_reviewed_phases_is_named() {
    for main in EACH_MAIN {
        let world = World::landing(&["tokens", "login"]);
        world.reviewed("tokens");
        world.work("between.rs");
        world.reviewed("login");
        world.main_is(main);
        for item in ["auth", "auth/login"] {
            let report = world.refuses(item);
            assert_eq!(each(&report["unreviewed"], "subject"), ["between.rs"]);
        }
        let landed = world.land("auth/tokens");
        assert_eq!(landed.phases, ["auth/tokens"]);
    }
}

#[test]
fn a_dismissed_approval_covers_nothing() {
    let world = World::landing(&["tokens", "login"]);
    world.work("tokens.rs");
    let review = world.approve("tokens", "HEAD~1");
    world.reviewed("login");
    world.rdm(&["review", "update", &review, "--state", "dismissed"]);
    let report = world.refuses("auth/tokens");
    assert_eq!(each(&report["unapproved"], "phase"), ["auth/tokens"]);
    let report = world.refuses("auth/login");
    assert_eq!(each(&report["unreviewed"], "subject"), ["tokens.rs"]);
}

// Criterion 5: all is covered.

#[test]
fn an_unfinished_phase_without_a_start_is_not_in_the_way() {
    for main in EACH_MAIN {
        let world = World::landing(&["tokens", "login"]);
        world.status("login", "blocked");
        world.reviewed("tokens");
        world.main_is(main);
        let landed = world.land("auth");
        assert_eq!(landed.phases, ["auth/tokens"]);
        assert_gone(&world, &landed);
    }
}

#[test]
fn a_follow_up_covers_the_range_of_its_whole_chain() {
    for main in EACH_MAIN {
        let world = World::landing(&["tokens"]);
        let plan = world.plan("tokens");
        world.work("tokens.rs");
        let base = ["--base", "main", "--implements", &plan];
        let first = world.start_review("change/HEAD", &base);
        world.rdm(&[
            "review",
            "comment",
            &first,
            "--gating",
            "--body",
            "Fix it.",
            "--no-edit",
        ]);
        world.submit(&first, "request-changes");
        world.work("fix.rs");
        let again = format!("rdm:review/{first}#c1");
        world.review(
            "HEAD",
            "approve",
            &["--follows", &first, "--rechecked", &again],
        );
        world.status("tokens", "reviewed");
        world.main_is(main);
        // The review that it follows is still open.
        let report = world.refuses("auth/tokens");
        let reason = each(&report["unapproved"], "reason")[0];
        assert!(reason.contains("chain"), "{reason}");
        world.rdm(&[
            "review",
            "update",
            &first,
            "--comment",
            "1",
            "--status",
            "addressed",
        ]);
        world.rdm(&["review", "update", &first, "--state", "addressed"]);
        let landed = world.land("auth/tokens");
        assert!(world.main_has("tokens.rs") && world.main_has("fix.rs"));
        assert_gone(&world, &landed);
    }
}

#[test]
fn a_phase_that_needed_no_code_is_done_at_the_tip_of_main() {
    for (main, others) in [
        (Main::Same, false),
        (Main::Moved, false),
        (Main::Same, true),
        (Main::Moved, true),
        (Main::Rebased, true),
    ] {
        let world = World::landing(&["docs", "tokens"]);
        world.approve("docs", "HEAD");
        if others {
            world.reviewed("tokens");
        }
        world.main_is(main);
        let tip = head_of(world.primary());
        let landed = world.land("auth/docs");
        assert_eq!((landed.commit.as_str(), landed.phases.len()), (&*tip, 1));
        assert_eq!(world.phase("docs")["commit"], tip.as_str());
        assert_eq!(head_of(world.primary()), tip);
        if others {
            assert_stays(&world, &landed, "has commits that are not on 'main'");
        } else {
            assert_gone(&world, &landed);
        }
    }
}

// Criterion 6, where the history that the start was recorded in is gone.

#[test]
fn an_earlier_phase_s_commit_is_told_apart_after_a_rebase_before_the_review() {
    for change_it in [false, true] {
        let world = World::landing(&["parked", "tokens"]);
        world.work_on_lines("parked");
        world.start("tokens");
        world.work("tokens.rs");
        if change_it {
            commit(world.primary(), "lines.txt", &lines("1", "main"), "same");
            conflicts(&world.shared(), &["rebase", "main"]);
            resolve(&world, &lines("1", "both"));
        } else {
            world.main_is(Main::Rebased);
        }
        world.approve("tokens", "main");
        let report = world.refuses("auth/tokens");
        assert_eq!(each(&report["unreviewed"], "subject"), ["change a line"]);
    }
}

#[test]
fn an_approval_that_may_hold_an_earlier_phase_s_commit_does_not_count() {
    let world = World::landing(&["parked", "tokens"]);
    let earlier = world.work("parked.rs");
    world.start("tokens");
    world.work("tokens.rs");
    // One that counts, but is not the newest.
    world.approve("tokens", "HEAD~1");
    let shared = world.shared();
    git(&shared, &["reset", "-q", "--soft", "main"]);
    git(&shared, &["commit", "-q", "-m", "both in one"]);
    world.review(
        "HEAD",
        "approve",
        &["--base", "main", "--implements", "plan/tokens-plan"],
    );
    let report = world.refuses("auth/tokens");
    let reason = each(&report["unapproved"], "reason")[0];
    assert!(
        reason.contains(&earlier) && reason.contains("parked.rs"),
        "{reason}"
    );
}

#[test]
fn a_range_since_the_default_branch_without_a_start_gives_a_note() {
    let world = World::landing(&["parked", "tokens"]);
    world.work("parked.rs");
    world.work("tokens.rs");
    world.approve("tokens", "main");
    let report = world.check("auth/tokens");
    assert_eq!(report["blocked"], false);
    let notes = strings(&report["notes"]);
    assert!(notes[0].contains("records no start"), "{notes:?}");
}

// Criteria 7 to 9: after a rebase, clean or not.

/// `git <args>` in `dir`, which has to stop at a conflict.
fn conflicts(dir: &Path, args: &[&str]) {
    let out = git_test_support::git_command()
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(!out.status.success(), "{args:?} met no conflict");
}

/// Resolves the conflict in `lines.txt` with `content`, and goes on.
fn resolve(world: &World, content: &str) {
    let wt = world.shared();
    fs::write(wt.join("lines.txt"), content).unwrap();
    git(&wt, &["add", "lines.txt"]);
    git(&wt, &["-c", "core.editor=true", "rebase", "--continue"]);
}

/// Two `reviewed` phases whose commits both conflict with `main`, and an
/// unreviewed commit after them; the approved commits.
fn world_with_conflicts() -> (World, [String; 2]) {
    let world = World::landing(&["tokens", "login"]);
    commit(world.primary(), "names.txt", "a\n", "names");
    git(&world.shared(), &["rebase", "-q", "main"]);
    let tokens = world.work_on_lines("three");
    world.approve("tokens", "HEAD~1");
    let login = commit(&world.shared(), "names.txt", "login\n", "rename");
    world.approve("login", "HEAD~1");
    world.work("later.rs");
    let primary = world.primary();
    commit(primary, "lines.txt", &lines("1", "main"), "main's line");
    commit(primary, "names.txt", "login\nmain\n", "main's name");
    (world, [tokens, login])
}

/// Rebases the branch of [`world_with_conflicts`] as the skill says, the
/// second commit to one that is empty.
fn rebase_with_conflicts(world: &World) {
    let wt = world.shared();
    conflicts(&wt, &["rebase", "main"]);
    fs::write(wt.join("lines.txt"), lines("1", "both")).unwrap();
    git(&wt, &["add", "lines.txt"]);
    conflicts(&wt, &["-c", "core.editor=true", "rebase", "--continue"]);
    // `main` already has all that this one did.
    git(&wt, &["checkout", "--ours", "names.txt"]);
    git(&wt, &["add", "names.txt"]);
    git(&wt, &["commit", "--allow-empty", "-C", "REBASE_HEAD"]);
    git(&wt, &["-c", "core.editor=true", "rebase", "--continue"]);
}

/// The one review of the roadmap that the check asks for in `report`.
fn roadmap_review(world: &World, report: &Value, verdict: &str, roadmap: &str) -> String {
    let base = report["review"]["base"].as_str().unwrap();
    let head = report["review"]["head"].as_str().unwrap();
    world.review(head, verdict, &["--base", base, "--implements", roadmap])
}

#[test]
fn one_roadmap_review_lands_every_phase_that_a_conflict_changed() {
    for main_moves_again in [false, true] {
        let (world, approved) = world_with_conflicts();
        assert_eq!(world.check("auth")["blocked"], false);
        rebase_with_conflicts(&world);

        for item in ["auth", "auth/tokens", "auth/login"] {
            let report = world.refuses(item);
            assert_eq!(each(&report["changed"], "old"), approved);
            assert_eq!(
                each(&report["changed"], "phase"),
                ["auth/tokens", "auth/login"]
            );
            assert_eq!(
                each(&report["changed"], "new"),
                [
                    out(&world.shared(), &["rev-parse", "HEAD~2"]),
                    out(&world.shared(), &["rev-parse", "HEAD~1"])
                ]
            );
            assert_eq!(report["review"]["head"], report["changed"][1]["new"]);
            assert_eq!(report["review"]["base"], head_of(world.primary()).as_str());
            assert_eq!(report["unreviewed"], serde_json::json!([]));
            // The pairs can be compared as the answer is meant to be used.
            for pair in report["changed"].as_array().unwrap() {
                let [old, new] = ["old", "new"].map(|k| format!("{}^!", pair[k].as_str().unwrap()));
                git(
                    &world.shared(),
                    &["range-diff", "--creation-factor=999", &old, &new],
                );
            }
        }
        let report = world.check("auth");
        roadmap_review(&world, &report, "approve", "roadmap/auth");
        if main_moves_again {
            commit(world.primary(), "more.txt", "more\n", "more");
        }
        let reviews = world.reviews();
        let landed = world.land("auth");
        assert_eq!(landed.phases, ["auth/tokens", "auth/login"]);
        assert_eq!(world.reviews(), reviews);
        for phase in ["tokens", "login"] {
            assert_eq!(world.phase(phase)["status"], "done");
            assert_eq!(world.phase(phase)["commit"], landed.commit.as_str());
        }
        assert!(!world.main_has("later.rs"));
        assert_eq!(
            fs::read_to_string(world.primary().join("lines.txt")).unwrap(),
            lines("1", "both")
        );
        assert_stays(&world, &landed, "has commits that are not on 'main'");
    }
}

#[test]
fn no_other_roadmap_review_vouches() {
    let (world, _) = world_with_conflicts();
    world.rdm(&[
        "roadmap",
        "create",
        "other",
        "--title",
        "Other",
        "--no-edit",
    ]);
    rebase_with_conflicts(&world);
    let report = world.refuses("auth");
    roadmap_review(&world, &report, "request-changes", "roadmap/auth");
    roadmap_review(&world, &report, "approve", "roadmap/other");
    let dismissed = roadmap_review(&world, &report, "approve", "roadmap/auth");
    world.rdm(&["review", "update", &dismissed, "--state", "dismissed"]);
    let again = world.refuses("auth");
    assert_eq!(again["changed"], report["changed"]);
}

#[test]
fn a_fixup_after_requested_changes_keeps_the_pair() {
    let (world, approved) = world_with_conflicts();
    rebase_with_conflicts(&world);
    let report = world.refuses("auth");
    roadmap_review(&world, &report, "request-changes", "roadmap/auth");
    let wt = world.shared();
    fs::write(wt.join("lines.txt"), lines("1", "better")).unwrap();
    git(&wt, &["add", "lines.txt"]);
    let changed = report["changed"][0]["new"].as_str().unwrap();
    git(&wt, &["commit", "-q", &format!("--fixup={changed}")]);
    let squash = ["rebase", "-i", "--autosquash", "main"];
    let done = git_test_support::git_command()
        .current_dir(&wt)
        .env("GIT_SEQUENCE_EDITOR", "true")
        .args(squash)
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    let report = world.refuses("auth");
    assert_eq!(each(&report["changed"], "old"), approved);
    roadmap_review(&world, &report, "approve", "roadmap/auth");
    assert_eq!(
        world.land("auth").phases,
        ["auth/tokens", "auth/login"],
        "the second review vouches for the corrected commit"
    );
}

#[test]
fn a_roadmap_review_brings_no_unreviewed_commit_in() {
    let world = World::landing(&["parked", "tokens"]);
    world.work("parked.rs");
    world.work_on_lines("three");
    world.approve("tokens", "HEAD~1");
    commit(world.primary(), "lines.txt", &lines("1", "main"), "same");
    conflicts(&world.shared(), &["rebase", "main"]);
    resolve(&world, &lines("1", "both"));
    let review = ["--base", "main", "--implements", "roadmap/auth"];
    world.review("HEAD", "approve", &review);
    let report = world.refuses("auth");
    assert_eq!(each(&report["unreviewed"], "subject"), ["parked.rs"]);
    assert_eq!(report["changed"], serde_json::json!([]));

    // One that is put before the approved commit after the rebase.
    let wt = world.shared();
    let tokens = head_of(&wt);
    git(&wt, &["reset", "-q", "--keep", "HEAD~1"]);
    world.work("sneaked.rs");
    git(&wt, &["cherry-pick", &tokens]);
    world.review("HEAD", "approve", &review);
    let report = world.refuses("auth/tokens");
    assert_eq!(
        each(&report["unreviewed"], "subject"),
        ["parked.rs", "sneaked.rs"]
    );
}

#[test]
fn an_approved_commit_that_was_squashed_away_or_deleted_is_reported() {
    let world = World::landing(&["tokens"]);
    let first = world.work("tokens.rs");
    world.work("more.rs");
    let review = world.approve("tokens", "main");
    let wt = world.shared();
    git(&wt, &["reset", "-q", "--soft", "HEAD~2"]);
    git(&wt, &["commit", "-q", "-m", "in one"]);
    let roadmap = ["--base", "main", "--implements", "roadmap/auth"];
    world.review("HEAD", "approve", &roadmap);
    let report = world.refuses("auth/tokens");
    assert_eq!(
        each(&report["missing"], "subject"),
        ["tokens.rs", "more.rs"]
    );
    assert_eq!(report["missing"][0]["sha"], first.as_str());
    assert_eq!(report["missing"][0]["review"], review.as_str());

    git(&wt, &["reflog", "expire", "--expire=now", "--all"]);
    git(&wt, &["update-ref", "-d", "ORIG_HEAD"]);
    git(&wt, &["gc", "-q", "--prune=now"]);
    let report = world.refuses("auth/tokens");
    let reason = each(&report["unapproved"], "reason")[0];
    assert!(reason.contains("git no longer has"), "{reason}");
}

#[test]
fn a_roadmap_review_at_the_head_makes_no_phase_reviewed() {
    let world = World::landing(&["tokens"]);
    world.rdm(&["config", "set", "gates.reviewed", "true"]);
    let plan = world.plan("tokens");
    let review = world.start_review(&plan, &[]);
    world.submit(&review, "approve");
    world.work("tokens.rs");
    world.review(
        "HEAD",
        "approve",
        &["--base", "main", "--implements", "roadmap/auth"],
    );
    let update = ["phase", "update", "tokens", "--status", "reviewed"];
    let refused = world.refused(&[&update[..], &["--no-edit", "--roadmap", ROADMAP]].concat());
    assert!(refused.contains("no approving change review"), "{refused}");
}

// What the check refuses to answer.

#[test]
fn it_answers_for_a_roadmap_only() {
    let world = World::landing(&["tokens"]);
    let refused = world.refused(&["worktree", "land-check", "task/any"]);
    assert!(refused.contains("lands whole"), "{refused}");
    let refused = world.refused(&["worktree", "land-check", "auth/absent"]);
    assert!(refused.contains("not found"), "{refused}");
    let report = world.check("auth");
    assert_eq!(report["blocked"], true);
    assert!(strings(&report["notes"])[0].contains("no phase"));
    let report = world.check("auth/tokens");
    assert!(each(&report["unapproved"], "reason")[0].contains("`not-started`"));
}
