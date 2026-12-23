//! Isolated `git` for the workspace's tests: [`git`] runs one command and
//! requires success; [`git_command`] is the same command unrun, for a caller
//! that checks a failing status itself or sets its own identity.
//!
//! Every crate whose tests start `git` uses this one file: `rdm-git`,
//! `rdm-store-git`, `rdm-server`, `rdm-ext-worktrees`, `rdm-devtools` and
//! `rdm-cli`. It uses only the standard library, so another crate includes it
//! by path, under `cfg(test)` or from its `tests/`, and needs no dependency
//! for it:
//!
//! ```ignore
//! #[path = "../../rdm-git/src/git_test_support.rs"]
//! mod git_test_support;
//! ```
//!
//! Include it once per crate or test binary and name it through `crate::`
//! elsewhere; clippy rejects a file loaded twice.
//! `suite_hygiene::git_config` (`cargo nextest run --profile suite-hygiene`)
//! exercises it under a hostile git config.
//!
//! # Why ambient global/system git config is isolated by default
//!
//! Every fixture here spawns real `git` subprocesses, and left alone those
//! subprocesses would read the *invoking developer's* `~/.gitconfig` and
//! `/etc/gitconfig`. That is not hypothetical: `2c55784` fixed a path bug
//! (`unified_diff_argv` returning an empty hunk set when rooted at a
//! subdirectory of the checkout) that passed locally yet failed for a real
//! user because their `~/.gitconfig` carried `diff.relative = true` — "a
//! real config users set", in that commit's own words. [`git`] closes the
//! gap the other direction: `GIT_CONFIG_GLOBAL`/`GIT_CONFIG_SYSTEM` are
//! redirected to `/dev/null` (a valid, empty config — not an error), so no
//! fixture can accidentally inherit a real global/system config. Only
//! `--local` is left untouched, since that is the layer a fixture sets up
//! itself.
//!
//! # Deliberately injecting a hostile setting
//!
//! A scenario that wants a setting to reach git through the *global* layer
//! specifically uses [`write_global_config`] to create a scratch file inside
//! its own `TempDir` — never a real `~/.gitconfig`/`/etc/gitconfig` — and
//! [`git_with_global`] to run a command with `GIT_CONFIG_GLOBAL` pointed at
//! it instead of `/dev/null`. See `rdm-git/src/source.rs`'s
//! `unified_diff_finds_hunks_from_a_subdirectory_of_the_checkout` test and
//! `cli_review_change.rs`'s
//! `change_comment_anchors_under_a_hostile_ambient_git_config` test.
//!
//! # Why source repos are nested inside their `TempDir`
//!
//! `rdm worktree add` places a new worktree at
//! `repo_root.parent()/<repo-name>__worktrees/<item>` — a sibling of the
//! repo root. A fixture whose repo root IS the bare `TempDir` puts that
//! sibling in the system temp directory, where `TempDir::drop` never reaches
//! it — `c647ab0` fixed this by rooting every repo one level down. This
//! module does not change that shape, only the isolation of the `git` calls
//! those fixtures make. See `rdm-cli`'s `suite_hygiene::temp_hygiene` test.

#![allow(dead_code)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The inherited git variables that would redirect a child `git` (or an
/// `rdm` that shells out to git, or opens a repo through gitoxide) away from
/// the repo a fixture names: a hook-driven run exports several of these, and
/// any one of them would point the fixture at the invoking checkout instead.
/// `GIT_CONFIG_PARAMETERS`/`GIT_CONFIG_COUNT` inject configuration the same
/// way a hostile `~/.gitconfig` would; [`repo_redirect_removals`] also drops
/// the numbered `GIT_CONFIG_KEY_<n>`/`GIT_CONFIG_VALUE_<n>` pairs.
pub const REPO_REDIRECT_VARS: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
    "GIT_NAMESPACE",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
];

/// Every variable a child must not inherit: [`REPO_REDIRECT_VARS`] plus any
/// inherited numbered `GIT_CONFIG_KEY_<n>`/`GIT_CONFIG_VALUE_<n>`.
pub fn repo_redirect_removals() -> Vec<OsString> {
    let mut keys: Vec<OsString> = REPO_REDIRECT_VARS.iter().map(OsString::from).collect();
    keys.extend(std::env::vars_os().map(|(k, _)| k).filter(|k| {
        let k = k.to_string_lossy();
        k.starts_with("GIT_CONFIG_KEY_") || k.starts_with("GIT_CONFIG_VALUE_")
    }));
    keys
}

/// `git` with no inherited repo-redirecting variable, no user or system
/// config, and the identity `test <test@test.com>`.
pub fn git_command() -> Command {
    command(None)
}

fn command(global_override: Option<&Path>) -> Command {
    let mut cmd = Command::new("git");
    for key in repo_redirect_removals() {
        cmd.env_remove(key);
    }
    // `GIT_CONFIG_GLOBAL` does not cover `$XDG_CONFIG_HOME/git/ignore`.
    cmd.env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .env("GIT_CONFIG_SYSTEM", "/dev/null");
    match global_override {
        Some(path) => cmd.env("GIT_CONFIG_GLOBAL", path),
        None => cmd.env("GIT_CONFIG_GLOBAL", "/dev/null"),
    };
    cmd
}

/// Runs `git` in `dir`, asserting success and returning the raw [`Output`].
///
/// Isolated from the developer's real global/system git config — see the
/// module doc. Use [`git_with_global`] to deliberately inject a setting
/// through the global layer instead.
///
/// # Panics
///
/// Panics (via `assert!`) if the command exits non-zero, printing the argv
/// and stderr.
pub fn git(dir: &Path, args: &[&str]) -> Output {
    run(git_command(), dir, args)
}

/// Like [`git`], but overrides `GIT_CONFIG_GLOBAL` with `global_config_path`
/// instead of `/dev/null`. Pair with [`write_global_config`].
///
/// # Panics
///
/// Panics (via `assert!`) if the command exits non-zero, printing the argv
/// and stderr.
pub fn git_with_global(dir: &Path, args: &[&str], global_config_path: &Path) -> Output {
    run(command(Some(global_config_path)), dir, args)
}

fn run(mut cmd: Command, dir: &Path, args: &[&str]) -> Output {
    let out = cmd.args(args).current_dir(dir).output().unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

/// Writes a scratch global-config file inside `dir` (a directory the caller
/// owns, typically its own `TempDir`) with `contents`, and returns its path
/// for use with [`git_with_global`]. Never opens, reads, or writes a real
/// `~/.gitconfig` or `/etc/gitconfig`.
pub fn write_global_config(dir: &Path, contents: &str) -> PathBuf {
    let path = dir.join("hostile.gitconfig");
    std::fs::write(&path, contents).unwrap();
    path
}
