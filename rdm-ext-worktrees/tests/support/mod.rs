//! Shared fixtures for the worktrees extension's integration tests: an
//! isolated `git`, a source repository nested in its own temp dir, and
//! hosts over the shared stand-in for the extensions that serve plan items
//! (`rdm_extkit::test_support`), which answers from a fixed table and
//! records every call — so a test proves the worktrees extension reads
//! items only through the item operations.
//!
//! `git` is the workspace's shared helper, `rdm-git/src/git_test_support.rs`.
//! The source repo is rooted one level below its temp dir because `rdm
//! worktree add` places worktrees beside the repo root, which must stay
//! inside the temp dir to be cleaned up.

#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[allow(unused_imports)]
pub use git_test_support::git;
#[allow(unused_imports)]
pub use rdm_extkit::test_support::{Items, ItemsStub, Phase, Task, unreadable_error};
use rdm_host::{CallContext, ExtensionHost};
use tempfile::TempDir;

#[path = "../../../rdm-git/src/git_test_support.rs"]
mod git_test_support;

/// The registry of the kinds core and the extensions that own them
/// declare: what these tests read plan-repo files through.
pub fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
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
