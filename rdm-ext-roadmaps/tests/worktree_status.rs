//! `phase.update` reaches the worktree side of its write through the host's
//! `worktree.status` operation, never through worktree code linked into
//! this crate: with a stand-in offering `worktree.status`, the update stamps
//! the source identity it binds and hands the gate the observation it
//! takes; with nothing offering it, a source binding or a start commit is
//! refused and a `reviewed` write reaches the gate unobserved. A stamp with
//! nothing to review is warned of through the host, not in the output.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rdm_ext_roadmaps::RoadmapsExtension;
use rdm_extkit::Kit;
use rdm_extkit::schema::{object, object_with, string};
use rdm_extkit::test_support::seed::{SeedPhase, SeedRoadmap, seed_phase, seed_roadmap};
use rdm_host::{
    CallContext, ErrorClass, Extension, ExtensionError, ExtensionHost, Host, Manifest,
    OperationSpec, Ports, RepoLocation, RepoPorts, Workspace,
};
use rdm_kernel::source::{
    ChangeSource, LinkedWorktree, SourceEntry, SourceHistory, SourceListing, SourceRepo,
    WorktreeRepo,
};
use rdm_kernel::store::{MemoryStore, RelPath, Store, VersionedStore};
use serde_json::{Value, json};

const PROJECT: &str = "demo";
const ROADMAP: &str = "gates";
const STEM: &str = "phase-1-enforce";

const STUB: Kit = Kit::new("stand-in");

/// A stand-in for the worktrees and gates extensions: it offers
/// `worktree.status` (answering `worktree`) when `worktree` is given, and
/// `gate.check` (answering `satisfied`) always, recording each call's input
/// as `<op> <input>`.
struct Stub {
    worktree: Option<Value>,
    calls: Arc<Mutex<Vec<(String, Value)>>>,
}

fn op(name: &str) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: format!("Stand-in {name}"),
        input: object(
            &["project", "item"],
            json!({
                "project": string(), "item": { "type": "object" },
                "observed": { "type": "object" }, "source": { "type": "object" },
                "start_commit": string(), "started_head": string(),
                "observe": { "type": "boolean" }
            }),
        ),
        output: object_with(&[]),
        mutates: false,
        hints: rdm_extkit::hints(&[], None),
        renders: Vec::new(),
        view: false,
    }
}

impl Extension for Stub {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let mut ops = vec![op("gate.check")];
        if self.worktree.is_some() {
            ops.push(op("worktree.status"));
        }
        STUB.manifest("0.1.0", ops)
    }

    fn call(
        &mut self,
        op: &str,
        raw: Value,
        _host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        self.calls.lock().unwrap().push((op.to_string(), raw));
        match op {
            "gate.check" => Ok(json!({ "decision": "satisfied" })),
            "worktree.status" => Ok(self.worktree.clone().unwrap_or_default()),
            other => Err(STUB.unknown_operation(other)),
        }
    }
}

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

/// A host over `RoadmapsExtension` and the stand-in.
fn host(worktree: Option<Value>) -> (ExtensionHost<'static>, Calls) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(RoadmapsExtension::new()))
        .extension(Box::new(Stub {
            worktree,
            calls: Arc::clone(&calls),
        }))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    (host, calls)
}

/// A project with one roadmap and one `in-progress` phase that recorded a
/// `started_head`, committed, with the `reviewed` gate enabled.
fn seed() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    seed_roadmap(
        &mut store,
        SeedRoadmap {
            project: PROJECT,
            slug: ROADMAP,
            title: "Gates",
            body: None,
            priority: None,
            tags: None,
        },
    )
    .unwrap();
    seed_phase(
        &mut store,
        SeedPhase {
            project: PROJECT,
            roadmap: ROADMAP,
            slug: "enforce",
            title: "Enforce",
            number: Some(1),
            body: None,
            tags: None,
            difficulty: None,
            model: None,
        },
    )
    .unwrap();
    store
        .write(
            &phase_path(),
            format!(
                "---\nphase: 1\ntitle: Enforce\nstatus: in-progress\nstarted_head: {}\n---\n",
                "c".repeat(40)
            ),
        )
        .unwrap();
    store
        .write(
            &rdm_core::paths::config_path(),
            "[gates]\nreviewed = true\n".to_string(),
        )
        .unwrap();
    store.commit().unwrap();
    store
}

fn phase_path() -> RelPath {
    rdm_ext_roadmaps::kind::phase_path(PROJECT, ROADMAP, STEM)
}

/// `phase.update` of the phase with `fields` added.
fn update(
    host: &mut ExtensionHost<'_>,
    store: &mut MemoryStore,
    fields: Value,
) -> Result<Value, rdm_host::Error> {
    let mut input = json!({ "project": PROJECT, "roadmap": ROADMAP, "stem": STEM });
    for (key, value) in fields.as_object().unwrap() {
        input[key] = value.clone();
    }
    let context = CallContext::new(Some("alice".to_string()));
    host.call(Ports::new(store, &context), "phase.update", input)
        .map(|outcome| outcome.output)
}

/// Asserts nothing is staged.
fn assert_untouched(store: &mut MemoryStore) {
    let head = store.head_sha().unwrap();
    store.commit().unwrap();
    assert_eq!(store.head_sha().unwrap(), head, "something was staged");
}

fn calls_to(calls: &Calls, op: &str) -> Vec<Value> {
    calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(name, _)| name == op)
        .map(|(_, input)| input.clone())
        .collect()
}

#[test]
fn the_update_stamps_the_source_the_worktrees_extension_binds() {
    let head = "a".repeat(40);
    let (mut host, calls) = host(Some(json!({
        "source": { "head": head, "branch": "roadmap/gates" },
        "start_commit": null,
        "observed": null
    })));
    let mut store = seed();
    update(
        &mut host,
        &mut store,
        json!({ "status": "needs-review", "source": "/wt/gates", "base": "b".repeat(40) }),
    )
    .unwrap();
    let text = store.read(&phase_path()).unwrap();
    assert!(text.contains(&format!("review_sha: {head}")), "{text}");
    assert!(text.contains("review_branch: roadmap/gates"), "{text}");
    let seen = calls_to(&calls, "worktree.status");
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(seen[0]["started_head"], "c".repeat(40));
    assert_eq!(
        seen[0]["source"],
        json!({ "path": "/wt/gates", "base": "b".repeat(40) })
    );
    assert_eq!(
        seen[0]["item"],
        json!({ "kind": "phase", "roadmap": ROADMAP, "stem": STEM })
    );
}

#[test]
fn the_gate_receives_the_worktrees_extensions_observation() {
    let observed = json!({ "kind": "error", "message": "the probe failed" });
    let (mut host, calls) = host(Some(json!({ "observed": observed })));
    let mut store = seed();
    update(&mut host, &mut store, json!({ "status": "reviewed" })).unwrap();
    let asked = calls_to(&calls, "worktree.status");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0]["observe"], true);
    let gate = calls_to(&calls, "gate.check");
    assert_eq!(gate.len(), 1, "{gate:?}");
    assert_eq!(gate[0]["observed"], observed);
}

#[test]
fn a_source_binding_without_the_worktrees_extension_is_refused() {
    let (mut host, _) = host(None);
    let mut store = seed();
    let err = ExtensionError::from(
        update(
            &mut host,
            &mut store,
            json!({ "status": "needs-review", "source": "/wt/gates" }),
        )
        .unwrap_err(),
    );
    assert_eq!(err.class, ErrorClass::Refused, "{err:?}");
    assert_eq!(err.code, "roadmaps.worktrees-unavailable", "{err:?}");
    assert!(
        err.message
            .contains("explicit source binding needs the `worktrees` extension"),
        "{err:?}"
    );
    assert_untouched(&mut store);
}

#[test]
fn a_start_commit_without_the_worktrees_extension_is_refused() {
    let (mut host, _) = host(None);
    let mut store = seed();
    let err = ExtensionError::from(
        update(
            &mut host,
            &mut store,
            json!({ "start_commit": "d".repeat(40) }),
        )
        .unwrap_err(),
    );
    assert_eq!(err.class, ErrorClass::Refused, "{err:?}");
    assert_eq!(err.code, "roadmaps.worktrees-unavailable", "{err:?}");
    assert!(
        err.message
            .contains("--start-commit needs the `worktrees` extension"),
        "{err:?}"
    );
    assert_untouched(&mut store);
}

#[test]
fn a_reviewed_update_without_the_worktrees_extension_reaches_the_gate_unobserved() {
    let (mut host, calls) = host(None);
    let mut store = seed();
    update(&mut host, &mut store, json!({ "status": "reviewed" })).unwrap();
    let gate = calls_to(&calls, "gate.check");
    assert_eq!(gate.len(), 1, "{gate:?}");
    assert!(gate[0].get("observed").is_none(), "{:?}", gate[0]);
    let text = store.read(&phase_path()).unwrap();
    assert!(text.contains("status: reviewed"), "{text}");
}

/// A stand-in for the worktrees extension whose `worktree.status` fails on
/// a core error with a cause.
struct FailingWorktrees;

impl Extension for FailingWorktrees {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Kit::new("worktrees").manifest("0.1.0", vec![op(rdm_extkit::status::WORKTREE_STATUS)])
    }

    fn call(&mut self, _: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        Err(
            Kit::new("worktrees").core(rdm_core::error::Error::PathResolutionFailed {
                path: "/wt/alpha".into(),
                source: std::io::Error::other("permission denied"),
            }),
        )
    }
}

#[test]
fn a_worktree_side_failure_keeps_its_cause_chain() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(RoadmapsExtension::new()))
        .extension(Box::new(Stub {
            worktree: None,
            calls: Arc::clone(&calls),
        }))
        .extension(Box::new(FailingWorktrees))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let mut store = seed();
    let err = ExtensionError::from(
        update(
            &mut host,
            &mut store,
            json!({ "status": "needs-review", "source": "/wt/alpha" }),
        )
        .unwrap_err(),
    );
    assert!(
        err.message
            .contains("failed to resolve path: /wt/alpha: permission denied"),
        "{err:?}"
    );
    assert!(calls_to(&calls, "gate.check").is_empty());
    assert_untouched(&mut store);
}

/// A checkout on `roadmap/gates` whose every commit is already on the
/// default branch: a `needs-review` stamp there has nothing to review. A
/// phase's warning weighs its siblings' stamps, which needs the checkout's
/// history too.
struct MergedCheckout;

impl SourceRepo for MergedCheckout {
    fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        Ok(Some(rev.to_string()))
    }

    fn read_at(&self, _: &str, _: &str) -> rdm_kernel::Result<SourceEntry> {
        Ok(SourceEntry::RevMissing)
    }

    fn list_at(&self, _: &str, _: &str) -> rdm_kernel::Result<SourceListing> {
        Ok(SourceListing::PathMissing)
    }

    fn unified_diff(&self, _: &str, _: &str, _: &str) -> rdm_kernel::Result<Option<String>> {
        Ok(None)
    }

    fn history_at(&self, _: &str, _: u32) -> rdm_kernel::Result<SourceHistory> {
        Ok(SourceHistory::RevMissing)
    }
}

impl ChangeSource for MergedCheckout {
    fn merge_base(&self, a: &str, _: &str) -> rdm_kernel::Result<Option<String>> {
        Ok(Some(a.to_string()))
    }

    fn current_branch(&self) -> rdm_kernel::Result<Option<String>> {
        Ok(Some("roadmap/gates".to_string()))
    }

    fn is_reachable(&self, _: &str) -> rdm_kernel::Result<bool> {
        Ok(true)
    }
}

impl WorktreeRepo for MergedCheckout {
    fn linked_worktrees(&self) -> rdm_kernel::Result<Vec<LinkedWorktree>> {
        Ok(Vec::new())
    }

    fn status_porcelain(&self, _: &Path) -> rdm_kernel::Result<String> {
        Ok(String::new())
    }

    fn current_branch(&self, _: &Path) -> rdm_kernel::Result<Option<String>> {
        Ok(Some("roadmap/gates".to_string()))
    }

    fn head(&self, _: &Path) -> rdm_kernel::Result<String> {
        Ok("a".repeat(40))
    }

    fn resolve_commit(&self, _: &Path, rev: &str) -> rdm_kernel::Result<String> {
        Ok(rev.to_string())
    }

    fn is_ancestor(&self, _: &Path, _: &str, _: &str) -> rdm_kernel::Result<bool> {
        Ok(true)
    }

    fn merge_base(&self, _: &Path, a: &str, _: &str) -> rdm_kernel::Result<String> {
        Ok(a.to_string())
    }

    fn changed_paths(&self, _: &Path, _: &str, _: &str) -> rdm_kernel::Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn diff(&self, _: &Path, _: &str, _: &str) -> rdm_kernel::Result<String> {
        Ok(String::new())
    }

    fn common_dir(&self, path: &Path) -> rdm_kernel::Result<PathBuf> {
        Ok(path.join(".git"))
    }

    fn canonical_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        Ok(path.to_path_buf())
    }
}

#[test]
fn a_needs_review_stamp_with_nothing_to_review_warns_through_the_host() {
    let head = "a".repeat(40);
    let worktree = || {
        Some(json!({
            "source": { "head": head, "branch": "roadmap/gates" },
            "start_commit": null,
            "observed": null
        }))
    };
    let input = json!({
        "project": PROJECT, "roadmap": ROADMAP, "stem": STEM, "status": "needs-review",
        "source": "/wt/gates", "base": "b".repeat(40)
    });
    let (mut hosted, _) = host(worktree());
    let mut store = seed();
    let checkout = MergedCheckout;
    let location = Ok(RepoLocation {
        path: "/wt/gates".to_string(),
        git_checkout: true,
    });
    let workspace = Workspace {
        checkout: RepoPorts {
            changes: Some(&checkout),
            worktrees: Some(&checkout),
            location: Some(&location),
            ..RepoPorts::default()
        },
        ..Workspace::default()
    };
    let context = CallContext::new(Some("alice".to_string()));
    let outcome = hosted
        .call(
            Ports::new(&mut store, &context).with_workspace(workspace),
            "phase.update",
            input.clone(),
        )
        .unwrap();
    // The warning is the host's, not a key of the output.
    assert_eq!(
        outcome
            .output
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["phase"]
    );
    assert_eq!(outcome.output["phase"]["status"], "needs-review");
    assert_eq!(outcome.warnings.len(), 1, "{:?}", outcome.warnings);
    assert_eq!(outcome.warnings[0].code, "roadmaps.needs-review-unbound");
    assert!(
        outcome.warnings[0].message.starts_with(&format!(
            "phase '{STEM}' is now needs-review, but HEAD has no commits beyond"
        )),
        "{:?}",
        outcome.warnings
    );

    // Where git cannot say — no checkout attached — nothing is warned of.
    let (mut hosted, _) = host(worktree());
    let mut store = seed();
    let context = CallContext::new(Some("alice".to_string()));
    let outcome = hosted
        .call(Ports::new(&mut store, &context), "phase.update", input)
        .unwrap();
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
}
