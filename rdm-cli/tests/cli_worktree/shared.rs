//! A roadmap's shared worktree, for the tests of what is done to it by one
//! of its phases.

use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

use crate::{SourceRepo, git, head_of, init_project_repo, rdm};

/// The roadmap every test works on.
pub const ROADMAP: &str = "auth";

/// How a project is told that its default branch is not `main`.
#[derive(Clone, Copy, Debug)]
pub enum DefaultBranch {
    /// The setting `default_branch`.
    Setting,
    /// The project's own `source.default_branch`.
    Source,
}

impl DefaultBranch {
    pub const EACH: [DefaultBranch; 2] = [DefaultBranch::Setting, DefaultBranch::Source];
}

/// A plan repo whose default project `demo` has the roadmap `auth`, the
/// source repo of that project, and where the roadmap's worktree is.
pub struct World {
    plan: TempDir,
    project: SourceRepo,
}

impl World {
    /// With `phases` of `auth`, in that order, each `not-started`.
    pub fn new(phases: &[&str]) -> World {
        let world = World {
            plan: TempDir::new().unwrap(),
            project: init_project_repo(),
        };
        world.rdm(&["init", "--default-project", "demo"]);
        world.rdm(&["roadmap", "create", ROADMAP, "--title", "Auth", "--no-edit"]);
        for phase in phases {
            world.rdm(&[
                "phase",
                "create",
                phase,
                "--title",
                phase,
                "--no-edit",
                "--roadmap",
                ROADMAP,
            ]);
        }
        world
    }

    /// The checkout that holds `main`.
    pub fn primary(&self) -> &Path {
        self.project.path()
    }

    /// Where the roadmap's worktree is, or would be.
    pub fn shared(&self) -> PathBuf {
        self.primary()
            .with_file_name("repo__worktrees")
            .join(format!("roadmap-{ROADMAP}"))
    }

    /// `rdm <args>` in `cwd`, not yet run.
    pub fn command(&self, cwd: &Path, args: &[&str]) -> Command {
        let mut cmd = rdm();
        cmd.arg("--root")
            .arg(self.plan.path())
            .current_dir(cwd)
            .args(args);
        cmd
    }

    /// What `rdm <args>` in `cwd` prints; it has to succeed.
    pub fn rdm_in(&self, cwd: &Path, args: &[&str]) -> String {
        let out = self.command(cwd, args).assert().success();
        String::from_utf8(out.get_output().stdout.clone()).unwrap()
    }

    /// [`rdm_in`](Self::rdm_in) in the primary checkout.
    pub fn rdm(&self, args: &[&str]) -> String {
        self.rdm_in(self.primary(), args)
    }

    /// What `rdm <args>` in the primary checkout says why it exits with 1.
    pub fn refused(&self, args: &[&str]) -> String {
        let out = self.command(self.primary(), args).assert().code(1);
        String::from_utf8(out.get_output().stderr.clone()).unwrap()
    }

    /// Makes the roadmap's worktree, or finds it.
    pub fn add(&self) {
        self.rdm(&["worktree", "add", ROADMAP]);
    }

    /// Renames `main` to `trunk`, and tells the project so.
    pub fn on_trunk(&self, how: DefaultBranch) {
        git(self.primary(), &["branch", "-m", "main", "trunk"]);
        match how {
            DefaultBranch::Setting => {
                self.rdm(&["config", "set", "default_branch", "trunk"]);
            }
            DefaultBranch::Source => {
                let repo = self.primary().to_str().unwrap();
                let source = ["--source-repo", repo, "--source-branch", "trunk"];
                self.rdm(&[&["project", "update", "demo"][..], &source].concat());
            }
        }
    }

    /// Sets `phase` to `status`.
    pub fn status(&self, phase: &str, status: &str) {
        self.rdm(&[
            "phase",
            "update",
            phase,
            "--status",
            status,
            "--no-edit",
            "--roadmap",
            ROADMAP,
        ]);
    }

    /// Makes a plan for `item`, a phase or a task; its reference.
    pub fn plan_for(&self, item: &str, plan: &str) -> String {
        self.rdm(&[
            "plan",
            "create",
            plan,
            "--title",
            plan,
            "--implements",
            item,
            "--body",
            "Do it.",
            "--no-edit",
        ]);
        format!("plan/{plan}")
    }

    /// Makes a plan for `phase`; its reference.
    pub fn plan(&self, phase: &str) -> String {
        self.plan_for(
            &format!("phase/{ROADMAP}/{phase}"),
            &format!("{phase}-plan"),
        )
    }

    /// Starts a review `on` something in `cwd`; its id.
    pub fn start_review_in(&self, cwd: &Path, on: &str, extra: &[&str]) -> String {
        let args = ["review", "start", "--on", on, "--no-edit"];
        let args = [&args[..], &["--format", "json"], extra].concat();
        let review: Value = serde_json::from_str(&self.rdm_in(cwd, &args)).unwrap();
        review["id"].as_str().unwrap().to_string()
    }

    /// Starts a review `on` something in the roadmap's worktree; its id.
    pub fn start_review(&self, on: &str, extra: &[&str]) -> String {
        self.start_review_in(&self.shared(), on, extra)
    }

    /// Submits the draft `review` with `verdict`.
    pub fn submit(&self, review: &str, verdict: &str) {
        let args = ["review", "submit", review, "--verdict", verdict];
        self.rdm(&[&args[..], &["--body", "Read.", "--no-edit"]].concat());
    }

    /// Submits a review of `head`, as the roadmap's worktree reads it, with
    /// `verdict`; its id.
    pub fn review(&self, head: &str, verdict: &str, extra: &[&str]) -> String {
        let id = self.start_review(&format!("change/{head}"), extra);
        self.submit(&id, verdict);
        id
    }

    /// The file of `review`.
    pub fn review_file(&self, review: &str) -> PathBuf {
        let file = format!("projects/demo/reviews/{review}.md");
        self.plan.path().join(file)
    }

    /// Takes the base out of `review`, as in one from before rdm kept it.
    pub fn without_base(&self, review: &str) {
        let file = self.review_file(review);
        let text = std::fs::read_to_string(&file).unwrap();
        let kept = text.lines().filter(|line| !line.starts_with("  base: "));
        let kept: String = kept.flat_map(|line| [line, "\n"]).collect();
        assert_ne!(kept, text);
        std::fs::write(&file, kept).unwrap();
    }

    /// Whether the roadmap's worktree and its branch are there.
    pub fn there(&self) -> (bool, bool) {
        let branch = git(
            self.primary(),
            &["branch", "--list", &format!("roadmap/{ROADMAP}")],
        );
        (self.shared().exists(), !branch.stdout.is_empty())
    }

    /// Moves `main` to the branch.
    pub fn fast_forward(&self) {
        git(
            self.primary(),
            &["merge", "-q", "--ff-only", &format!("roadmap/{ROADMAP}")],
        );
    }

    /// What must not change where something is refused: `main`, the branch,
    /// the `HEAD` of the worktree and what is not committed in it.
    pub fn state(&self) -> [String; 4] {
        let shared = self.shared();
        [
            head_of(self.primary()),
            out(
                self.primary(),
                &["rev-parse", &format!("roadmap/{ROADMAP}")],
            ),
            head_of(&shared),
            out(&shared, &["status", "--porcelain"]),
        ]
    }
}

/// What `git <args>` prints in `dir`, trimmed.
pub fn out(dir: &Path, args: &[&str]) -> String {
    String::from_utf8(git(dir, args).stdout)
        .unwrap()
        .trim()
        .to_string()
}
