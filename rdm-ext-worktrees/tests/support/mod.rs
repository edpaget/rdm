//! Shared fixtures for the worktrees extension's integration tests: an
//! isolated `git`, a source repository nested in its own temp dir, and
//! hosts over the shared stand-in for the extensions that serve plan items
//! (`rdm_extkit::test_support`), which answers from a fixed table and
//! records every call — so a test proves the worktrees extension reads
//! items only through the item operations.
//!
//! `git` here mirrors `rdm-git`'s and `rdm-cli`'s `git_test_support.rs`:
//! every inherited variable that would redirect git is cleared and the
//! global and system config are `/dev/null`, so no fixture inherits the
//! invoking developer's git config. The source repo is rooted one level
//! below its temp dir because `rdm worktree add` places worktrees beside
//! the repo root, which must stay inside the temp dir to be cleaned up.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

#[allow(unused_imports)]
pub use rdm_extkit::test_support::{Items, ItemsStub, Phase, Task, unreadable_error};
use rdm_host::{CallContext, ExtensionHost};
use tempfile::TempDir;

/// The registry of the kinds core and the extensions that own them
/// declare: what these tests read plan-repo files through.
pub fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}

/// Runs `git` in `dir`, isolated from the developer's git config and from
/// any inherited variable that would point it at another repository.
///
/// # Panics
///
/// When the command fails, printing its argv and stderr.
pub fn git(dir: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            cmd.env_remove(key);
        }
    }
    let out = cmd
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

/// A source repo with one commit on `main`, at `<temp>/repo`. Keep the
/// returned temp dir alive.
pub fn repo_fixture() -> (PathBuf, TempDir) {
    let parent = tempfile::tempdir().unwrap();
    let repo = parent.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "# project").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "initial"]);
    (repo, parent)
}

/// A host over the worktrees extension and a stand-in answering for
/// `items`, with the stand-in's call log.
pub fn host(items: Items) -> (ExtensionHost<'static>, Arc<Mutex<Vec<String>>>) {
    let (stub, calls) = ItemsStub::new(items);
    let host = ExtensionHost::builder(kinds())
        .extension(Box::new(rdm_ext_worktrees::WorktreesExtension::new()))
        .extension(Box::new(stub))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    (host, calls)
}

/// A host over the worktrees extension alone: no extension offers the item
/// operations, as in a build without the roadmaps and tasks extensions.
pub fn host_without_items() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(kinds())
        .extension(Box::new(rdm_ext_worktrees::WorktreesExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// A call context with an actor.
pub fn context() -> CallContext {
    CallContext::new(Some("tester".to_string()))
}
