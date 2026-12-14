//! `phase.update` reaches the `reviewed` gate through the host's
//! `gate.check` operation, never through gate code linked into this crate:
//! with a stand-in offering `gate.check`, the update hands it the item and
//! stamps its decision; a refusal stages nothing; and with nothing offering
//! `gate.check`, an enabled gate fails closed while a disabled one writes.

use std::sync::{Arc, Mutex};

use rdm_core::store::{MemoryStore, RelPath, Store, VersionedStore};
use rdm_ext_roadmaps::RoadmapsExtension;
use rdm_extkit::Kit;
use rdm_extkit::schema::{object, object_with, string};
use rdm_host::{
    CallContext, ErrorClass, Extension, ExtensionError, ExtensionHost, Host, Manifest,
    OperationSpec, Ports,
};
use serde_json::{Value, json};

const PROJECT: &str = "demo";
const ROADMAP: &str = "gates";
const STEM: &str = "phase-1-enforce";

const STUB: Kit = Kit::new("gate-stub");

/// What the stand-in answers.
enum Answer {
    /// An override by `alice` for `hotfix`.
    Overridden,
    /// A refusal of class `refused`.
    Refuse,
}

/// A stand-in for the gates extension: it offers `gate.check` alone,
/// records each input it is called with, and answers as told.
struct GateStub {
    calls: Arc<Mutex<Vec<Value>>>,
    answer: Answer,
}

impl Extension for GateStub {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        STUB.manifest(
            "0.1.0",
            vec![OperationSpec {
                name: "gate.check".to_string(),
                summary: "Evaluate the reviewed gate".to_string(),
                input: object(
                    &["project", "item"],
                    json!({ "project": string(), "item": { "type": "object" }, "observed": { "type": "object" } }),
                ),
                output: object_with(&["decision"]),
                mutates: false,
                hints: rdm_extkit::hints(&[], None),
                renders: Vec::new(),
            }],
        )
    }

    fn call(
        &mut self,
        _op: &str,
        raw: Value,
        _host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        self.calls.lock().unwrap().push(raw);
        match self.answer {
            Answer::Overridden => Ok(json!({
                "decision": "overridden",
                "override": { "reason": "hotfix", "actor": "alice", "at": "2026-09-13" }
            })),
            Answer::Refuse => Err(ExtensionError::new(
                "gates.gate-no-approved-plan",
                "refusing to mark phase/gates/phase-1-enforce reviewed",
                ErrorClass::Refused,
            )),
        }
    }
}

/// A host over `RoadmapsExtension`, plus `stub` when given.
fn host(stub: Option<GateStub>) -> ExtensionHost<'static> {
    let mut builder = ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
        .extension(Box::new(RoadmapsExtension::new()));
    if let Some(stub) = stub {
        builder = builder.extension(Box::new(stub));
    }
    let host = builder.build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// A project with one roadmap and one `needs-review` phase, committed; with
/// the `reviewed` gate enabled when `gated`.
fn seed(gated: bool) -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::CreateRoadmap {
            project: PROJECT,
            slug: ROADMAP,
            title: "Gates",
            body: None,
            priority: None,
            tags: None,
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::CreatePhase {
            project: PROJECT,
            roadmap: ROADMAP,
            slug: "enforce",
            title: "Enforce",
            number: Some(1),
            body: None,
            tags: None,
            difficulty: rdm_core::ops::DifficultyUpdate::Keep,
            model: rdm_core::ops::ModelTierUpdate::Keep,
        },
    )
    .unwrap();
    if gated {
        store
            .write(
                &rdm_core::paths::config_path(),
                "[gates]\nreviewed = true\n".to_string(),
            )
            .unwrap();
    }
    store.commit().unwrap();
    store
}

fn phase_path() -> RelPath {
    rdm_core::paths::phase_path(PROJECT, ROADMAP, STEM)
}

/// Sets the phase `reviewed` through `phase.update`.
fn update(host: &mut ExtensionHost<'_>, store: &mut MemoryStore) -> Result<Value, rdm_host::Error> {
    update_in(host, store, &CallContext::new(Some("alice".to_string())))
}

/// Sets the phase `reviewed` through `phase.update` under `context`.
fn update_in(
    host: &mut ExtensionHost<'_>,
    store: &mut MemoryStore,
    context: &CallContext,
) -> Result<Value, rdm_host::Error> {
    host.call(
        Ports::new(store, context),
        "phase.update",
        json!({ "project": PROJECT, "roadmap": ROADMAP, "stem": STEM, "status": "reviewed" }),
    )
    .map(|outcome| outcome.output)
}

/// Asserts the phase file is as committed and nothing is staged.
fn assert_untouched(store: &mut MemoryStore) {
    let before = store.read(&phase_path()).unwrap();
    let head = store.head_sha().unwrap();
    store.commit().unwrap();
    assert_eq!(store.head_sha().unwrap(), head, "something was staged");
    assert_eq!(store.read(&phase_path()).unwrap(), before);
    assert!(!before.contains("status: reviewed"), "{before}");
}

#[test]
fn the_update_hands_the_gate_its_item_and_records_its_override() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut host = host(Some(GateStub {
        calls: Arc::clone(&calls),
        answer: Answer::Overridden,
    }));
    let mut store = seed(true);
    let output = update(&mut host, &mut store).unwrap();
    assert_eq!(output["phase"]["status"], "reviewed", "{output}");
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0]["project"], PROJECT);
    assert_eq!(
        calls[0]["item"],
        json!({ "kind": "phase", "roadmap": ROADMAP, "stem": STEM })
    );
    let text = store.read(&phase_path()).unwrap();
    assert!(text.contains("status: reviewed"), "{text}");
    assert!(
        text.contains("gate_override:\n  reason: hotfix\n  actor: alice\n  at: 2026-09-13"),
        "{text}"
    );
}

#[test]
fn a_gate_refusal_stages_nothing() {
    let mut host = host(Some(GateStub {
        calls: Arc::new(Mutex::new(Vec::new())),
        answer: Answer::Refuse,
    }));
    let mut store = seed(true);
    let err = ExtensionError::from(update(&mut host, &mut store).unwrap_err());
    assert_eq!(
        err.code, "gates.gate-no-approved-plan",
        "passed on unchanged"
    );
    assert_eq!(err.class, ErrorClass::Refused);
    assert_untouched(&mut store);
}

#[test]
fn an_enabled_gate_without_the_gates_extension_refuses() {
    let mut host = host(None);
    let mut store = seed(true);
    let err = ExtensionError::from(update(&mut host, &mut store).unwrap_err());
    assert_eq!(err.class, ErrorClass::Refused, "{err:?}");
    assert_eq!(
        err.code,
        format!("{}.gate-unenforced", RoadmapsExtension::NAME),
        "{err:?}"
    );
    assert!(
        err.message.contains("no `gates` extension is registered"),
        "{err:?}"
    );
    assert_untouched(&mut store);
}

#[test]
fn a_disabled_gate_without_the_gates_extension_writes_reviewed() {
    let mut host = host(None);
    let mut store = seed(false);
    update(&mut host, &mut store).unwrap();
    let text = store.read(&phase_path()).unwrap();
    assert!(text.contains("status: reviewed"), "{text}");
    assert!(!text.contains("gate_override"), "{text}");
}

#[test]
fn a_disabled_gate_without_the_gates_extension_refuses_an_override() {
    let mut host = host(None);
    let mut store = seed(false);
    let context = CallContext::new(Some("alice".to_string()))
        .with_entry(rdm_extkit::status::GATE_OVERRIDE, json!("hotfix"))
        .unwrap();
    let err = ExtensionError::from(update_in(&mut host, &mut store, &context).unwrap_err());
    assert_eq!(err.class, ErrorClass::InvalidInput, "{err:?}");
    assert_eq!(
        err.code,
        format!("{}.invalid-input", RoadmapsExtension::NAME),
        "{err:?}"
    );
    assert!(
        err.message
            .contains("`gate.override` has nothing to bypass: no `gates` extension is registered"),
        "{err:?}"
    );
    assert_untouched(&mut store);
}
