//! `run.round` checks a round's step through the host's `model.step`
//! operation, never through model policy linked into this crate: with a
//! stand-in extension offering `model.step` the round is recorded and the
//! stand-in sees the call, a step it refuses is refused as invalid input,
//! and with nothing offering `model.step` no round is recorded.

use std::sync::{Arc, Mutex};

use rdm_ext_runs::RunsExtension;
use rdm_extkit::Kit;
use rdm_extkit::schema::{object, object_with, string};
use rdm_host::{
    AdapterHints, CallContext, ErrorClass, Extension, ExtensionError, ExtensionHost, Host,
    Manifest, OperationSpec, Ports,
};
use rdm_kernel::store::{MemoryStore, RelPath, Store, VersionedStore};
use serde_json::{Value, json};

const RUN_ID: &str = "2026-09-25-0900-c3d4";
const RUN_PATH: &str = "projects/test/runs/2026-09-25-0900-c3d4.md";

/// An open run with an open unit, ready for a round.
const OPEN_RUN: &str = "---
id: 2026-09-25-0900-c3d4
project: test
driver: dispatch-phase
task: fix-bug
status: open
started: 2026-09-25T09:00:00Z
units:
- unit: fix-bug
  attempt: 1
  started: 2026-09-25T09:01:30.5Z
---
";

const STUB: Kit = Kit::new("steps");

/// A stand-in for the models extension: it offers `model.step` alone,
/// records each input it is called with, and either echoes the step back
/// or refuses it.
struct StepStub {
    calls: Arc<Mutex<Vec<Value>>>,
    refuse: bool,
}

impl Extension for StepStub {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        STUB.manifest(
            "0.1.0",
            vec![OperationSpec {
                name: "model.step".to_string(),
                summary: "Check a dispatch step".to_string(),
                input: object(&["step"], json!({ "step": string() })),
                output: object_with(&["step"]),
                mutates: false,
                hints: AdapterHints {
                    positional: Vec::new(),
                    env: std::collections::BTreeMap::new(),
                    body: None,
                    ..AdapterHints::default()
                },
                renders: Vec::new(),
                view: false,
            }],
        )
    }

    fn call(
        &mut self,
        _op: &str,
        raw: Value,
        _host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        self.calls.lock().unwrap().push(raw.clone());
        if self.refuse {
            return Err(STUB.invalid_input("no step of that name here"));
        }
        Ok(json!({ "step": raw["step"] }))
    }
}

/// A host over `RunsExtension`, plus a `StepStub` when `stub` is given.
fn host(stub: Option<StepStub>) -> ExtensionHost<'static> {
    let mut builder = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(RunsExtension::new()));
    if let Some(stub) = stub {
        builder = builder.extension(Box::new(stub));
    }
    let host = builder.build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// Records a round on `step` over a plan repo holding the open run;
/// returns the result and the store.
fn round(
    host: &mut ExtensionHost<'_>,
    step: &str,
) -> (Result<Value, rdm_host::Error>, MemoryStore) {
    let mut store = MemoryStore::with_contents(vec![(RUN_PATH, OPEN_RUN)]);
    let context = CallContext::new(None);
    let result = host
        .call(
            Ports::new(&mut store, &context),
            "run.round",
            json!({
                "project": "test",
                "id": RUN_ID,
                "step": step,
                "model": "opus",
                "effort": "high",
                "round": 0
            }),
        )
        .map(|outcome| outcome.output);
    (result, store)
}

/// Asserts the run file is as it was and nothing is staged.
fn assert_untouched(store: &mut MemoryStore) {
    let head = store.head_sha().unwrap();
    store.commit().unwrap();
    assert_eq!(store.head_sha().unwrap(), head, "something was staged");
    let path = RelPath::new(RUN_PATH).unwrap();
    assert_eq!(store.read(&path).unwrap(), OPEN_RUN);
}

#[test]
fn a_round_is_recorded_on_the_step_model_step_returns() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut host = host(Some(StepStub {
        calls: Arc::clone(&calls),
        refuse: false,
    }));
    let (result, store) = round(&mut host, "implement");
    let output = result.unwrap();
    assert_eq!(
        output["units"][0]["rounds"][0]["step"],
        json!("implement"),
        "{output}"
    );
    assert_eq!(*calls.lock().unwrap(), vec![json!({ "step": "implement" })]);
    let path = RelPath::new(RUN_PATH).unwrap();
    assert!(
        store.read(&path).unwrap().contains("- step: implement\n"),
        "the round is written"
    );
}

#[test]
fn a_step_model_step_refuses_is_invalid_input_and_records_nothing() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut host = host(Some(StepStub {
        calls: Arc::clone(&calls),
        refuse: true,
    }));
    let (result, mut store) = round(&mut host, "bogus");
    let err = result.unwrap_err();
    assert_eq!(err.class(), ErrorClass::InvalidInput, "{err}");
    assert!(
        err.to_string().contains("no step of that name here"),
        "{err}"
    );
    assert_eq!(*calls.lock().unwrap(), vec![json!({ "step": "bogus" })]);
    assert_untouched(&mut store);
}

#[test]
fn without_model_step_no_round_is_recorded() {
    let mut host = host(None);
    let (result, mut store) = round(&mut host, "implement");
    assert!(result.is_err());
    assert_untouched(&mut store);
}

#[test]
fn keys_nested_in_a_unit_and_a_round_survive_a_new_round_and_the_unit_s_end() {
    let mut host = host(Some(StepStub {
        calls: Arc::default(),
        refuse: false,
    }));
    let content = OPEN_RUN.replace(
        "  started: 2026-09-25T09:01:30.5Z\n",
        "  started: 2026-09-25T09:01:30.5Z\n  worker: 0123\n  rounds:\n  - step: plan\n    \
         model: opus\n    effort: high\n    round: 0\n    cost: 1.10\n",
    );
    let mut store = MemoryStore::with_contents(vec![(RUN_PATH, content.as_str())]);
    let context = CallContext::new(None);
    for (op, input) in [
        (
            "run.round",
            json!({
                "project": "test", "id": RUN_ID, "step": "implement",
                "model": "opus", "effort": "high", "round": 0
            }),
        ),
        (
            "run.unit-end",
            json!({ "project": "test", "id": RUN_ID, "outcome": "reviewed" }),
        ),
    ] {
        host.call(Ports::new(&mut store, &context), op, input)
            .unwrap_or_else(|err| panic!("{op}: {err}"));
    }
    let written = store.read(&RelPath::new(RUN_PATH).unwrap()).unwrap();
    let rounds = &written[written.find("  outcome: reviewed\n").unwrap()..];
    assert_eq!(
        rounds,
        "  outcome: reviewed\n  rounds:\n  - step: plan\n    model: opus\n    effort: high\n    \
         round: 0\n    cost: 1.10\n  - step: implement\n    model: opus\n    effort: high\n    \
         round: 0\n  worker: 0123\n---\n"
    );
}
