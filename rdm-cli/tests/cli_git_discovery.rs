//! How often a command asks git where a directory is, and that it still finds
//! the repository it always found.
//!
//! The counting tests put a `git` of their own first on the `PATH` of the
//! `rdm` under test. It logs the directory it runs in and its arguments, then
//! becomes the real git.

#![cfg(unix)]

// Every use of the shared git helper is in this block.
#[path = "common/sandbox.rs"]
mod sandbox;
use sandbox::git_test_support::{git, repo_redirect_removals};

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

/// The logging `git`: one `<directory>\t<arguments>` line per run.
const LOGGING_GIT: &str = "#!/bin/sh\n\
    printf '%s\\t%s\\n' \"$(pwd -P)\" \"$*\" >> \"$DISCOVERY_LOG\"\n\
    exec \"$DISCOVERY_REAL_GIT\" \"$@\"\n";

const TOPLEVEL: &str = "rev-parse --show-toplevel";
const IS_BARE: &str = "rev-parse --is-bare-repository";
const WORKTREE_LIST: &str = "worktree list";

/// A plan repo with project `demo` and task `fix-bug`, and the directories
/// commands run from, all under one temporary directory.
struct Fixture {
    _dir: TempDir,
    /// The temporary directory's real path.
    base: PathBuf,
    real_git: PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        let real_git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|dir| dir.join("git"))
            .find(|git| git.is_file())
            .expect("git is on PATH");
        let dir = TempDir::new().unwrap();
        let base = dir.path().canonicalize().unwrap();
        for name in ["bin", "home", "plan", "outside", "source/sub"] {
            fs::create_dir_all(base.join(name)).unwrap();
        }
        // Written before anything is spawned: Linux refuses to run a file a
        // just-forked child still holds open for writing.
        let shim = base.join("bin/git");
        fs::write(&shim, LOGGING_GIT).unwrap();
        fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();
        let fx = Fixture {
            _dir: dir,
            base,
            real_git,
        };

        let source = fx.dir("source");
        git(&source, &["init", "-b", "main"]);
        fs::write(source.join("sub/file.txt"), "one\n").unwrap();
        git(&source, &["add", "."]);
        git(&source, &["commit", "-m", "initial"]);
        git(&source, &["worktree", "add", "-b", "side", "../linked"]);

        let plan = fx.dir("plan");
        fx.ok(&plan, &["init"]);
        fx.ok(&plan, &["project", "create", "demo"]);
        fx.ok(
            &plan,
            &[
                "task",
                "create",
                "fix-bug",
                "--title",
                "Fix bug",
                "--no-edit",
            ],
        );
        fx.ok(&plan, &["commit", "-m", "seed"]);
        fx
    }

    fn dir(&self, name: &str) -> PathBuf {
        self.base.join(name)
    }

    fn log(&self) -> PathBuf {
        self.base.join("git.log")
    }

    /// `rdm <args>` run in `cwd` over the plan repo, with the logging git
    /// first on `PATH` and nothing read from the caller's environment.
    fn run(&self, cwd: &Path, args: &[&str]) -> Output {
        let mut path = vec![self.dir("bin")];
        path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_rdm"));
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("RDM_") {
                cmd.env_remove(key);
            }
        }
        for key in repo_redirect_removals() {
            cmd.env_remove(key);
        }
        cmd.current_dir(cwd)
            .env("PATH", std::env::join_paths(path).unwrap())
            .env("DISCOVERY_LOG", self.log())
            .env("DISCOVERY_REAL_GIT", &self.real_git)
            .env("HOME", self.dir("home"))
            .env("XDG_CONFIG_HOME", self.dir("home/config"))
            .env("XDG_DATA_HOME", self.dir("home/data"))
            .env("XDG_STATE_HOME", self.dir("home/state"))
            .env("XDG_CACHE_HOME", self.dir("home/cache"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@test.com")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@test.com")
            .env("RDM_ROOT", self.dir("plan"))
            .env("RDM_PROJECT", "demo")
            .args(args);
        cmd.output().unwrap()
    }

    /// [`run`](Self::run), asserting success; returns stdout.
    fn ok(&self, cwd: &Path, args: &[&str]) -> String {
        let out = self.run(cwd, args);
        assert!(
            out.status.success(),
            "rdm {args:?} in {}: {}",
            cwd.display(),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    /// The git processes a successful `rdm <args>` in `cwd` starts, as
    /// (directory, arguments).
    fn git_runs(&self, cwd: &Path, args: &[&str]) -> Vec<(PathBuf, String)> {
        self.clear_log();
        self.ok(cwd, args);
        self.logged()
    }

    fn clear_log(&self) {
        fs::write(self.log(), "").unwrap();
    }

    /// The git processes started since the log was last cleared, as
    /// (directory, arguments).
    fn logged(&self) -> Vec<(PathBuf, String)> {
        fs::read_to_string(self.log())
            .unwrap()
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(dir, args)| (PathBuf::from(dir), args.to_string()))
            .collect()
    }

    /// Whether the real git finds a repository, bare or not, around `dir`.
    fn in_a_repository(&self, dir: &Path) -> bool {
        let mut cmd = Command::new(&self.real_git);
        for key in repo_redirect_removals() {
            cmd.env_remove(key);
        }
        cmd.args(["rev-parse", "--git-dir"])
            .current_dir(dir)
            .output()
            .unwrap()
            .status
            .success()
    }

    /// Registers the worktree of `task/fix-bug`, holding one commit, from
    /// `cwd`, and returns its path.
    fn add_task_worktree(&self, cwd: &Path) -> PathBuf {
        let added = self.ok(
            cwd,
            &[
                "worktree",
                "add",
                "task/fix-bug",
                "--base",
                "main",
                "--format",
                "json",
            ],
        );
        let added: Value = serde_json::from_str(&added).unwrap();
        let path = PathBuf::from(added["path"].as_str().unwrap());
        fs::write(path.join("fix.txt"), "fixed\n").unwrap();
        git(&path, &["add", "."]);
        git(&path, &["commit", "-m", "fix"]);
        path
    }
}

/// How often each question in `questions` was asked in each directory.
fn asked<'q>(
    runs: &[(PathBuf, String)],
    questions: &[&'q str],
) -> BTreeMap<(PathBuf, &'q str), usize> {
    let mut asked = BTreeMap::new();
    for (dir, args) in runs {
        for question in questions {
            if args.starts_with(question) {
                *asked.entry((dir.clone(), *question)).or_insert(0) += 1;
            }
        }
    }
    asked
}

/// One line per question `args`, run from each of `places`, asked more than
/// once in one directory.
fn repeats(fx: &Fixture, places: &[&str], args: &[&str], questions: &[&str]) -> Vec<String> {
    let mut repeats = Vec::new();
    for place in places {
        let runs = fx.git_runs(&fx.dir(place), args);
        for ((dir, question), times) in asked(&runs, questions) {
            if times > 1 {
                repeats.push(format!(
                    "rdm {} from {place}: git {question} ran {times} times in {}",
                    args.join(" "),
                    dir.strip_prefix(&fx.base).unwrap_or(&dir).display()
                ));
            }
        }
    }
    repeats
}

const PLACES: [&str; 4] = ["plan", "outside", "source", "linked"];
const TASK_LIST: &[&str] = &["task", "list"];
const TASK_SHOW: &[&str] = &["task", "show", "fix-bug"];
const TASK_UPDATE: &[&str] = &["task", "update", "fix-bug", "--tags", "bug", "--no-edit"];

#[test]
fn task_commands_ask_where_a_directory_is_at_most_once() {
    let fx = Fixture::new();
    assert!(!fx.in_a_repository(&fx.dir("outside")));

    let repeated: Vec<String> = [TASK_LIST, TASK_SHOW, TASK_UPDATE]
        .into_iter()
        .flat_map(|args| repeats(&fx, &PLACES, args, &[TOPLEVEL, IS_BARE, WORKTREE_LIST]))
        .collect();
    assert!(repeated.is_empty(), "{}", repeated.join("\n"));

    // The logging git is in use, and a command that reads the checkout asks
    // about the directory it runs in.
    for place in PLACES {
        let runs = fx.git_runs(&fx.dir(place), TASK_UPDATE);
        assert_eq!(
            asked(&runs, &[TOPLEVEL]),
            BTreeMap::from([((fx.dir(place), TOPLEVEL), 1)]),
            "{place}"
        );
    }
}

#[test]
fn a_command_that_reads_no_repository_starts_no_git() {
    let fx = Fixture::new();
    for place in PLACES {
        for args in [TASK_LIST, TASK_SHOW] {
            let runs = fx.git_runs(&fx.dir(place), args);
            assert_eq!(runs, [], "rdm {args:?} from {place}");
        }
    }
}

#[test]
fn commands_that_read_the_workspace_ask_where_a_directory_is_at_most_once() {
    let fx = Fixture::new();
    fx.add_task_worktree(&fx.dir("source"));
    let places = ["source", "source/sub", "linked"];

    let mut repeated = Vec::new();
    for args in [
        &["link", "check"][..],
        &["review", "list"],
        &[
            "task",
            "update",
            "fix-bug",
            "--status",
            "needs-review",
            "--no-edit",
        ],
    ] {
        repeated.extend(repeats(
            &fx,
            &places,
            args,
            &[TOPLEVEL, IS_BARE, WORKTREE_LIST],
        ));
    }
    // These read the registered worktrees when they act, which is not
    // finding the repository, so `git worktree list` is not counted.
    for args in [
        &["review", "source", "--on", "task/fix-bug"][..],
        &["worktree", "list"],
        &["worktree", "current"],
        &["worktree", "add", "task/fix-bug"],
    ] {
        repeated.extend(repeats(&fx, &places, args, &[TOPLEVEL, IS_BARE]));
    }
    assert!(repeated.is_empty(), "{}", repeated.join("\n"));
}

/// `review source` for the task, run from `cwd`: the git directory of the
/// repository it read, and the worktree it found.
fn review_source(fx: &Fixture, cwd: &Path) -> (PathBuf, PathBuf) {
    let stdout = fx.ok(
        cwd,
        &[
            "review",
            "source",
            "--on",
            "task/fix-bug",
            "--base",
            "main",
            "--format",
            "json",
        ],
    );
    let json: Value = serde_json::from_str(&stdout).unwrap();
    let path = |key: &str| {
        Path::new(
            json[key]
                .as_str()
                .unwrap_or_else(|| panic!("{key}: {json}")),
        )
        .canonicalize()
        .unwrap()
    };
    (path("repository"), path("path"))
}

/// Asserts that a command run from each of `places` finds the repository
/// whose git directory is `repository` and whose one rdm worktree is
/// `worktree`.
fn assert_finds(fx: &Fixture, places: &[PathBuf], repository: &Path, worktree: &Path) {
    let expected = (
        repository.canonicalize().unwrap(),
        worktree.canonicalize().unwrap(),
    );
    for place in places {
        assert_eq!(review_source(fx, place), expected, "{}", place.display());
        let list = fx.ok(place, &["worktree", "list", "--format", "json"]);
        let list: Value = serde_json::from_str(&list).unwrap();
        let paths: Vec<PathBuf> = list
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                Path::new(entry["path"].as_str().unwrap())
                    .canonicalize()
                    .unwrap()
            })
            .collect();
        assert_eq!(
            paths,
            std::slice::from_ref(&expected.1),
            "{}",
            place.display()
        );
    }
}

#[test]
fn every_directory_of_a_checkout_finds_its_repository() {
    let fx = Fixture::new();
    let source = fx.dir("source");
    let worktree = fx.add_task_worktree(&source);
    let places = [
        source.clone(),
        fx.dir("source/sub"),
        fx.dir("linked"),
        worktree.clone(),
    ];
    assert_finds(&fx, &places, &source.join(".git"), &worktree);
}

#[test]
fn a_bare_repository_and_its_worktree_find_it() {
    let fx = Fixture::new();
    git(&fx.base, &["clone", "--bare", "source", "bare.git"]);
    let bare = fx.dir("bare.git");
    let worktree = fx.add_task_worktree(&bare);
    assert_finds(&fx, &[bare.clone(), worktree.clone()], &bare, &worktree);
}

#[test]
fn outside_any_repository_only_a_configured_source_is_found() {
    let fx = Fixture::new();
    let source = fx.dir("source");
    let outside = fx.dir("outside");
    assert!(!fx.in_a_repository(&outside));
    let worktree = fx.add_task_worktree(&source);

    let out = fx.run(
        &outside,
        &["review", "source", "--on", "task/fix-bug", "--base", "main"],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("not inside a git checkout"), "{stderr}");

    fx.ok(
        &outside,
        &[
            "project",
            "update",
            "demo",
            "--source-repo",
            source.to_str().unwrap(),
        ],
    );
    assert_eq!(
        review_source(&fx, &outside),
        (source.join(".git"), worktree.canonicalize().unwrap())
    );
}

/// The current directory and the configured source are one directory, spelled
/// two ways, and it is no repository. Git is asked once; the refusal still
/// names the source as it was configured.
#[test]
fn a_refusal_names_the_directory_as_its_caller_spelled_it() {
    let fx = Fixture::new();
    let real = fx.dir("outside");
    let configured = fx.dir("configured");
    symlink(&real, &configured).unwrap();
    fx.ok(
        &real,
        &[
            "project",
            "update",
            "demo",
            "--source-repo",
            configured.to_str().unwrap(),
        ],
    );

    fx.clear_log();
    let out = fx.run(
        &real,
        &[
            "task",
            "update",
            "fix-bug",
            "--status",
            "needs-review",
            "--source",
            ".",
            "--base",
            "main",
            "--no-edit",
        ],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr.contains(&format!(
            "not inside a git repository: {}",
            configured.display()
        )),
        "{stderr}"
    );
    assert_eq!(
        asked(&fx.logged(), &[TOPLEVEL, IS_BARE]),
        BTreeMap::from([((real.clone(), TOPLEVEL), 1), ((real, IS_BARE), 1)])
    );
}
