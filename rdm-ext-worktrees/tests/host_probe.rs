//! The worktree probe runs over the host: through the host's
//! `HostWorktreeRepo` bridge, an operation's probe reports the worktree the
//! caller attached, and what is dirty in it.

use std::path::{Path, PathBuf};

use rdm_core::item_ref::ItemRef;
use rdm_core::source::{LinkedWorktree, WorktreeRepo};
use rdm_core::store::MemoryStore;
use rdm_ext_worktrees::probe::{RepoWorktreeProbe, WorktreeProbe};
use rdm_extkit::Kit;
use rdm_extkit::schema::object;
use rdm_host::{
    CallContext, ErrorClass, Extension, ExtensionError, ExtensionHost, Host, HostWorktreeRepo,
    Manifest, OperationSpec, Ports, RepoPorts, RepoRole, Workspace,
};
use serde_json::{Value, json};

const PROBE: Kit = Kit::new("alpha");

/// An extension whose one operation runs the probe over the host's
/// checkout worktrees.
struct ProbeExtension;

impl Extension for ProbeExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        PROBE.manifest(
            "0.1.0",
            vec![OperationSpec {
                name: "alpha.probe".to_string(),
                summary: "Probe the roadmap's worktree".to_string(),
                input: object(&[], json!({})),
                output: json!({ "type": "object" }),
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
        _raw: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        let probe = RepoWorktreeProbe::new(HostWorktreeRepo::new(&*host, RepoRole::Checkout));
        let check = probe
            .worktree_for(&ItemRef::Roadmap {
                roadmap: "rm".to_string(),
            })
            .map_err(|e| ExtensionError::new("alpha.probe", e.to_string(), ErrorClass::Internal))?
            .expect("a registered worktree");
        Ok(json!({ "path": check.path, "branch": check.branch, "dirty": check.dirty }))
    }
}

/// A repository with one registered worktree, `rm` on branch `roadmap/rm`
/// at `/wt/rm`, with one modified file.
struct DirtyWorktree;

impl WorktreeRepo for DirtyWorktree {
    fn linked_worktrees(&self) -> rdm_core::kernel::Result<Vec<LinkedWorktree>> {
        Ok(vec![LinkedWorktree {
            key: "rm".to_string(),
            branch: "roadmap/rm".to_string(),
            path: PathBuf::from("/wt/rm"),
        }])
    }

    fn status_porcelain(&self, _: &Path) -> rdm_core::kernel::Result<String> {
        Ok(" M src/lib.rs\n".to_string())
    }

    fn current_branch(&self, _: &Path) -> rdm_core::kernel::Result<Option<String>> {
        Ok(Some("roadmap/rm".to_string()))
    }

    fn head(&self, _: &Path) -> rdm_core::kernel::Result<String> {
        Ok("abc123".to_string())
    }

    fn resolve_commit(&self, _: &Path, rev: &str) -> rdm_core::kernel::Result<String> {
        Ok(rev.to_string())
    }

    fn is_ancestor(&self, _: &Path, _: &str, _: &str) -> rdm_core::kernel::Result<bool> {
        Ok(true)
    }

    fn merge_base(&self, _: &Path, a: &str, _: &str) -> rdm_core::kernel::Result<String> {
        Ok(a.to_string())
    }

    fn changed_paths(&self, _: &Path, _: &str, _: &str) -> rdm_core::kernel::Result<Vec<String>> {
        Ok(vec!["src/lib.rs".to_string()])
    }

    fn diff(&self, _: &Path, _: &str, _: &str) -> rdm_core::kernel::Result<String> {
        Ok(String::new())
    }

    fn common_dir(&self, path: &Path) -> rdm_core::kernel::Result<PathBuf> {
        Ok(path.join(".git"))
    }

    fn canonical_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        Ok(path.to_path_buf())
    }
}

#[test]
fn the_worktree_probe_reports_a_dirty_worktree_through_the_host() {
    let mut host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(ProbeExtension))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let worktrees = DirtyWorktree;
    let workspace = Workspace {
        checkout: RepoPorts {
            worktrees: Some(&worktrees),
            ..RepoPorts::default()
        },
        ..Workspace::default()
    };
    let mut store = MemoryStore::new();
    let context = CallContext::new(Some("tester".to_string()));

    let output = host
        .call(
            Ports::new(&mut store, &context).with_workspace(workspace),
            "alpha.probe",
            json!({}),
        )
        .unwrap()
        .output;

    assert_eq!(
        output,
        json!({ "path": "/wt/rm", "branch": "roadmap/rm", "dirty": ["src/lib.rs"] })
    );
}
