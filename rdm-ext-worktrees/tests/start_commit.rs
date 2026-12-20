//! `--start-commit` validated against an explicit `--source` path checks
//! that path's repository, over the host's workspace ports exactly as the
//! `worktree.status` operation reads them — not the item's registered
//! worktree, and not whichever repository the caller attached.
//!
//! No `phase update`/`task update` can show this: the full binding accepts
//! only the item's own registered worktree as `--source`, so validating
//! against that path cannot be told apart from the registry lookup it
//! overrides. Called directly, with `item` unused on this branch, against
//! two independent repositories that share no objects at all, it can.

mod support;

use std::path::{Path, PathBuf};

use rdm_core::item_ref::ItemRef;
use rdm_ext_worktrees::status::{HostWorktrees, validate_start_commit};
use rdm_extkit::Kit;
use rdm_extkit::schema::{object, string};
use rdm_git::worktree::GitWorktreeRepo;
use rdm_host::{
    ErrorClass, Extension, ExtensionError, ExtensionHost, Host, Manifest, OperationSpec, Ports,
    RepoPorts, Workspace,
};
use rdm_kernel::store::MemoryStore;
use serde_json::{Value, json};
use support::{context, git};
use tempfile::TempDir;

const STUB: Kit = Kit::new("alpha");

/// An extension whose one operation validates `sha` against the explicit
/// source `path`, over the host's workspace ports.
struct StartCommit;

impl Extension for StartCommit {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        STUB.manifest(
            "0.1.0",
            vec![OperationSpec {
                name: "alpha.start-commit".to_string(),
                summary: "Validate a start commit against an explicit source".to_string(),
                input: object(
                    &["path", "sha"],
                    json!({ "path": string(), "sha": string() }),
                ),
                output: json!({ "type": "string" }),
                mutates: false,
                hints: rdm_host::AdapterHints::default(),
                renders: Vec::new(),
                view: false,
            }],
        )
    }

    fn call(
        &mut self,
        _op: &str,
        raw: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        // `item` is unused when a source path is given: any item proves it.
        let item = ItemRef::Task {
            slug: "unused".to_string(),
        };
        let bridges = HostWorktrees::new(&*host);
        validate_start_commit(
            &item,
            raw["path"].as_str(),
            &bridges.ports(),
            raw["sha"].as_str().unwrap_or_default(),
        )
        .map(Value::String)
        .map_err(|err| ExtensionError::new("alpha.refused", err.to_string(), ErrorClass::Refused))
    }
}

/// A repository with one commit unique to it, at `<temp>/<name>`, and its
/// HEAD. Keep the returned temp dir alive.
fn repo_with_one_commit(name: &str) -> (PathBuf, String, TempDir) {
    let parent = tempfile::tempdir().unwrap();
    let repo = parent.path().join(name);
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    std::fs::write(
        repo.join(format!("{name}.txt")),
        format!("only in {name}\n"),
    )
    .unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", &format!("only in {name}")]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let head = String::from_utf8_lossy(&head.stdout).trim().to_string();
    (repo, head, parent)
}

/// `sha` validated against the explicit source `path` through the host,
/// with the checkout's worktrees attached over `attached`.
fn validate(attached: &Path, path: &Path, sha: &str) -> Result<String, String> {
    let mut host = ExtensionHost::builder(support::kinds())
        .extension(Box::new(StartCommit))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let worktrees = GitWorktreeRepo::new(attached.to_path_buf());
    let workspace = Workspace {
        checkout: RepoPorts {
            worktrees: Some(&worktrees),
            ..RepoPorts::default()
        },
        ..Workspace::default()
    };
    let mut store = MemoryStore::new();
    let context = context();
    host.call(
        Ports::new(&mut store, &context).with_workspace(workspace),
        "alpha.start-commit",
        json!({ "path": path.to_str().unwrap(), "sha": sha }),
    )
    .map(|outcome| outcome.output.as_str().unwrap().to_string())
    .map_err(|err| err.to_string())
}

#[test]
fn explicit_source_succeeds_for_a_sha_that_exists_only_in_that_checkout() {
    let (repo_a, sha_a, _a) = repo_with_one_commit("a");
    let (repo_b, sha_b, _b) = repo_with_one_commit("b");

    // A SHA that exists only in `repo_a` succeeds when `--source` points at
    // `repo_a`, though the attached checkout is `repo_b` — so the source
    // path's repository was asked, not the attached one.
    assert_eq!(validate(&repo_b, &repo_a, &sha_a).unwrap(), sha_a);

    // The reciprocal: a SHA that exists only in `repo_b` does not exist in
    // `repo_a`, so the same call with that SHA fails, naming it.
    let err = validate(&repo_b, &repo_a, &sha_b).unwrap_err();
    assert!(
        err.contains(&sha_b),
        "error must name the rejected SHA: {err}"
    );
}

#[test]
fn explicit_source_refuses_a_sha_only_in_a_different_checkout_naming_the_source_path() {
    let (repo_a, sha_a, _a) = repo_with_one_commit("a");
    let (repo_b, _sha_b, _b) = repo_with_one_commit("b");

    // `sha_a` exists only in `repo_a`. Validated against `repo_b`, though
    // `repo_a` is the attached checkout, it fails, and the refusal names
    // the `--source` path actually checked — `repo_b`.
    let err = validate(&repo_a, &repo_b, &sha_a).unwrap_err();
    assert!(
        err.contains(&sha_a) && err.contains(repo_b.to_str().unwrap()),
        "error must name both the rejected SHA and the --source path it was checked against: {err}"
    );
}
