//! The gates extension through an in-process host: the `validate` backstop
//! on every changeset that moves a phase or task into `reviewed`, and the
//! `gate.check` operation's decisions.
//!
//! The host runs over a [`MemoryStore`] with [`GatesExtension`] and a
//! stand-in writer, `writer.put`, that writes one document's text as given —
//! a write no gate-aware operation made, which only the backstop sees.

use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_ext_gates::GatesExtension;
use rdm_ext_plans::model::{Plan, PlanStatus};
use rdm_ext_reviews::model::{Review, ReviewState, Verdict};
use rdm_extkit::Kit;
use rdm_extkit::schema::{object, object_with, string};
use rdm_extkit::test_support::seed::{SeedPhase, SeedRoadmap, seed_phase, seed_roadmap};
use rdm_host::{
    CallContext, Extension, ExtensionError, ExtensionHost, Host, Manifest, OperationSpec, Ports,
};
use rdm_kernel::Timestamp;
use rdm_kernel::store::{MemoryStore, RelPath, Store, VersionedStore};
use rdm_kernel::{Doc, DocRef};
use serde_json::{Value, json};

const PROJECT: &str = "demo";
const ROADMAP: &str = "gates";
const STEM: &str = "phase-1-enforce";
const TASK: &str = "solo";

const WRITER: Kit = Kit::new("writer");

/// A stand-in writer: `writer.put` writes `content` as document
/// `<kind>/<id>` of `project`, through the host.
struct Writer;

impl Extension for Writer {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        WRITER.manifest(
            "0.1.0",
            vec![OperationSpec {
                name: "writer.put".to_string(),
                summary: "Write one document as given".to_string(),
                input: object(
                    &["project", "kind", "id", "content"],
                    json!({
                        "project": string(),
                        "kind": string(),
                        "id": string(),
                        "content": string()
                    }),
                ),
                output: object_with(&[]),
                mutates: true,
                hints: rdm_extkit::hints(&[], None),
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
        let field = |name: &str| raw[name].as_str().unwrap_or_default().to_string();
        let doc = Doc::parse(&field("content")).map_err(ExtensionError::from)?;
        host.put(
            &field("project"),
            &DocRef::new(field("kind"), field("id")),
            &doc,
        )?;
        Ok(json!({}))
    }
}

/// The host: the gates extension, the stand-in writer, the tasks extension
/// declaring the task kind, and the plans and reviews extensions whose
/// `plan.list` and `review.records` the gate reads.
fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(GatesExtension::new()))
        .extension(Box::new(Writer))
        .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
        .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
        .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
        .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// A project with one roadmap, one phase and one task, both
/// `needs-review`, committed; with the `reviewed` gate enabled when `gated`.
fn seed(gated: bool) -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    seed_roadmap(
        &mut store,
        SeedRoadmap {
            project: PROJECT,
            slug: ROADMAP,
            title: "Gates",
            ..Default::default()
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
            ..Default::default()
        },
    )
    .unwrap();
    // The task is written as its kind's typed view: the task operations
    // live in the tasks extension.
    rdm_ext_tasks::io::write_task(
        &mut store,
        PROJECT,
        TASK,
        &rdm_core::document::Document {
            frontmatter: rdm_ext_tasks::model::Task {
                project: PROJECT.to_string(),
                title: "Solo".to_string(),
                status: rdm_ext_tasks::model::TaskStatus::Open,
                priority: rdm_core::model::Priority::Medium,
                created: jiff::ZonedDateTime::now().date(),
                tags: None,
                fingerprints: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
    for path in [
        rdm_ext_roadmaps::kind::phase_path(PROJECT, ROADMAP, STEM),
        rdm_ext_tasks::kind::task_path(PROJECT, TASK),
    ] {
        let text = store.read(&path).unwrap();
        let status = text
            .lines()
            .find(|line| line.starts_with("status: "))
            .unwrap()
            .to_string();
        store
            .write(&path, text.replacen(&status, "status: needs-review", 1))
            .unwrap();
    }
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

/// Adds an approved plan implementing the phase, and an approving change
/// review implementing that plan.
fn approve_the_phase(store: &mut MemoryStore) {
    let day = jiff::Timestamp::now()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .date();
    rdm_ext_plans::io::write_plan(
        store,
        PROJECT,
        "enforce-plan",
        &Document {
            frontmatter: Plan {
                project: PROJECT.to_string(),
                plan: "enforce-plan".to_string(),
                title: "Enforce plan".to_string(),
                implements: phase_item(),
                supersedes: None,
                status: PlanStatus::Approved,
                created: day,
                updated: day,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
    rdm_ext_reviews::io::write_review(
        store,
        PROJECT,
        "2026-09-13-1000-aaaa",
        &Document {
            frontmatter: Review {
                id: "2026-09-13-1000-aaaa".to_string(),
                author: "reviewer".to_string(),
                target: ReviewTarget::Change {
                    head: "a".repeat(40),
                    base: None,
                },
                state: ReviewState::Submitted,
                verdict: Some(Verdict::Approve),
                created: Timestamp::now(),
                submitted: None,
                created_commit: None,
                implements: Some(ItemRef::Plan {
                    slug: "enforce-plan".to_string(),
                }),
                change_branch: None,
                follows: None,
                rechecked: Vec::new(),
                guidance: None,
                comments: Vec::new(),
            },
            body: "Looks right.".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
    store.commit().unwrap();
}

fn phase_item() -> ItemRef {
    ItemRef::Phase {
        roadmap: ROADMAP.to_string(),
        stem: STEM.to_string(),
    }
}

/// The phase's text with its status set to `status` and `extra` appended
/// to its frontmatter.
fn phase_text(store: &MemoryStore, status: &str, extra: &str) -> String {
    let text = store
        .read(&rdm_ext_roadmaps::kind::phase_path(PROJECT, ROADMAP, STEM))
        .unwrap();
    let text = text.replacen(
        "status: needs-review",
        &format!("status: {status}{extra}"),
        1,
    );
    assert!(text.contains(&format!("status: {status}")), "{text}");
    text
}

/// Writes `content` as `<kind>/<id>` through `writer.put` under `context`.
fn put(
    store: &mut MemoryStore,
    context: &CallContext,
    kind: &str,
    id: &str,
    content: &str,
) -> Result<Value, rdm_host::Error> {
    host()
        .call(
            Ports::new(store, context),
            "writer.put",
            json!({ "project": PROJECT, "kind": kind, "id": id, "content": content }),
        )
        .map(|outcome| outcome.output)
}

fn phase_id() -> String {
    format!("{ROADMAP}/{STEM}")
}

/// A context of `alice` with `gate.override = "hotfix"`.
fn override_context() -> CallContext {
    CallContext::new(Some("alice".to_string()))
        .with_entry(rdm_ext_gates::GATE_OVERRIDE, json!("hotfix"))
        .unwrap()
}

/// Asserts the phase file is as committed and nothing is staged.
fn assert_untouched(store: &mut MemoryStore) {
    let path: RelPath = rdm_ext_roadmaps::kind::phase_path(PROJECT, ROADMAP, STEM);
    let before = store.read(&path).unwrap();
    let head = store.head_sha().unwrap();
    store.commit().unwrap();
    assert_eq!(store.head_sha().unwrap(), head, "something was staged");
    assert_eq!(store.read(&path).unwrap(), before);
    assert!(before.contains("status: needs-review"), "{before}");
}

#[test]
fn a_write_into_reviewed_without_records_is_refused() {
    let mut store = seed(true);
    let text = phase_text(&store, "reviewed", "");
    let err = put(
        &mut store,
        &CallContext::new(None),
        "phase",
        &phase_id(),
        &text,
    )
    .expect_err("no plan, no review: the backstop refuses");
    let message = err.to_string();
    assert!(matches!(err, rdm_host::Error::Refused { .. }), "{err:?}");
    assert!(
        message.contains("no approved implementation plan implements it"),
        "{message}"
    );
    assert!(message.contains("phase/gates/phase-1-enforce"), "{message}");
    assert_untouched(&mut store);

    // A task is gated alike.
    let text = store
        .read(&rdm_ext_tasks::kind::task_path(PROJECT, TASK))
        .unwrap()
        .replacen("status: needs-review", "status: reviewed", 1);
    let err = put(&mut store, &CallContext::new(None), "task", TASK, &text).unwrap_err();
    assert!(
        err.to_string()
            .contains("refusing to mark task/solo reviewed"),
        "{err}"
    );
}

#[test]
fn a_write_into_reviewed_with_plan_and_approving_review_is_accepted() {
    let mut store = seed(true);
    approve_the_phase(&mut store);
    let text = phase_text(&store, "reviewed", "");
    put(
        &mut store,
        &CallContext::new(None),
        "phase",
        &phase_id(),
        &text,
    )
    .unwrap();
}

#[test]
fn an_override_in_the_context_recorded_in_gate_override_is_accepted() {
    let mut store = seed(true);
    let text = phase_text(
        &store,
        "reviewed",
        "\ngate_override:\n  reason: hotfix\n  actor: alice\n  at: 2026-09-13",
    );
    put(&mut store, &override_context(), "phase", &phase_id(), &text).unwrap();
}

#[test]
fn an_override_in_the_context_not_recorded_is_refused() {
    let mut store = seed(true);
    for extra in [
        "",
        "\ngate_override:\n  reason: something else\n  actor: alice\n  at: 2026-09-13",
        "\ngate_override:\n  reason: hotfix\n  actor: bob\n  at: 2026-09-13",
    ] {
        let text = phase_text(&store, "reviewed", extra);
        let err = put(&mut store, &override_context(), "phase", &phase_id(), &text)
            .expect_err("an override the write does not record is refused");
        assert!(
            err.to_string().contains("is not recorded in gate_override"),
            "{extra:?}: {err}"
        );
        assert_untouched(&mut store);
    }
}

#[test]
fn an_override_while_the_gate_is_disabled_is_refused() {
    let mut store = seed(false);
    let text = phase_text(&store, "reviewed", "");
    let err = put(&mut store, &override_context(), "phase", &phase_id(), &text).unwrap_err();
    assert!(
        err.to_string()
            .contains("`override_gate` has nothing to bypass"),
        "{err}"
    );
    assert_untouched(&mut store);
}

#[test]
fn a_blank_override_reason_is_refused_even_when_recorded() {
    let mut store = seed(true);
    let context = CallContext::new(Some("alice".to_string()))
        .with_entry(rdm_ext_gates::GATE_OVERRIDE, json!("   "))
        .unwrap();
    let text = phase_text(
        &store,
        "reviewed",
        "\ngate_override:\n  reason: \"   \"\n  actor: alice\n  at: 2026-09-13",
    );
    let err = put(&mut store, &context, "phase", &phase_id(), &text)
        .expect_err("a blank override reason is refused");
    assert!(matches!(err, rdm_host::Error::Refused { .. }), "{err:?}");
    assert!(
        err.to_string()
            .contains(&rdm_ext_gates::Error::GateOverrideEmptyReason.to_string()),
        "{err}"
    );
    assert_untouched(&mut store);
}

#[test]
fn an_override_without_an_actor_is_refused() {
    let mut store = seed(true);
    let context = CallContext::new(None)
        .with_entry(rdm_ext_gates::GATE_OVERRIDE, json!("hotfix"))
        .unwrap();
    let text = phase_text(
        &store,
        "reviewed",
        "\ngate_override:\n  reason: hotfix\n  actor: alice\n  at: 2026-09-13",
    );
    let err = put(&mut store, &context, "phase", &phase_id(), &text)
        .expect_err("an override with no actor is refused");
    assert!(matches!(err, rdm_host::Error::Refused { .. }), "{err:?}");
    assert!(
        err.to_string()
            .contains(&rdm_ext_gates::Error::GateOverrideNoActor.to_string()),
        "{err}"
    );
    assert_untouched(&mut store);
}

#[test]
fn an_override_that_is_not_a_string_is_refused() {
    let mut store = seed(true);
    let context = CallContext::new(Some("alice".to_string()))
        .with_entry(rdm_ext_gates::GATE_OVERRIDE, json!(7))
        .unwrap();
    let text = phase_text(
        &store,
        "reviewed",
        "\ngate_override:\n  reason: \"7\"\n  actor: alice\n  at: 2026-09-13",
    );
    let err = put(&mut store, &context, "phase", &phase_id(), &text)
        .expect_err("a non-string override is refused");
    assert!(matches!(err, rdm_host::Error::Refused { .. }), "{err:?}");
    assert!(
        err.to_string()
            .contains(&rdm_ext_gates::Error::GateOverrideNotAString.to_string()),
        "{err}"
    );
    assert_untouched(&mut store);
}

#[test]
fn a_disabled_gate_accepts_a_write_into_reviewed() {
    let mut store = seed(false);
    let text = phase_text(&store, "reviewed", "");
    put(
        &mut store,
        &CallContext::new(None),
        "phase",
        &phase_id(),
        &text,
    )
    .unwrap();
}

#[test]
fn a_write_that_does_not_enter_reviewed_is_not_gated() {
    // Into another status.
    let mut store = seed(true);
    let text = phase_text(&store, "done", "");
    put(
        &mut store,
        &CallContext::new(None),
        "phase",
        &phase_id(),
        &text,
    )
    .unwrap();

    // Already reviewed: rewriting it is not a transition the backstop sees.
    let mut store = seed(false);
    let text = phase_text(&store, "reviewed", "");
    put(
        &mut store,
        &CallContext::new(None),
        "phase",
        &phase_id(),
        &text,
    )
    .unwrap();
    store
        .write(
            &rdm_core::paths::config_path(),
            "[gates]\nreviewed = true\n".to_string(),
        )
        .unwrap();
    store.commit().unwrap();
    let text = store
        .read(&rdm_ext_roadmaps::kind::phase_path(PROJECT, ROADMAP, STEM))
        .unwrap()
        .replacen("title: Enforce", "title: Enforce it", 1);
    put(
        &mut store,
        &CallContext::new(None),
        "phase",
        &phase_id(),
        &text,
    )
    .unwrap();
}

/// Calls `gate.check` on the phase under `context`.
fn gate_check(store: &mut MemoryStore, context: &CallContext) -> Result<Value, rdm_host::Error> {
    host()
        .call(
            Ports::new(store, context),
            "gate.check",
            json!({ "project": PROJECT, "item": phase_item() }),
        )
        .map(|outcome| outcome.output)
}

#[test]
fn gate_check_reports_each_decision() {
    let none = CallContext::new(None);

    let mut store = seed(false);
    assert_eq!(
        gate_check(&mut store, &none).unwrap(),
        json!({ "decision": "not-applicable" })
    );

    let mut store = seed(true);
    let err = gate_check(&mut store, &none).unwrap_err();
    let err = ExtensionError::from(err);
    assert_eq!(err.code, "gates.gate-no-approved-plan");
    assert_eq!(err.class, rdm_host::ErrorClass::Refused);

    let output = gate_check(&mut store, &override_context()).unwrap();
    assert_eq!(output["decision"], "overridden");
    assert_eq!(output["override"]["reason"], "hotfix");
    assert_eq!(output["override"]["actor"], "alice");
    assert!(output["override"]["at"].is_string(), "{output}");

    approve_the_phase(&mut store);
    assert_eq!(
        gate_check(&mut store, &none).unwrap(),
        json!({
            "decision": "satisfied",
            "plan": "enforce-plan",
            "review_id": "2026-09-13-1000-aaaa"
        })
    );
}
