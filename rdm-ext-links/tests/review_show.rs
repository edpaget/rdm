//! `link.resolve` describes a review link further through the host's
//! `review.show` operation, never through review code linked into this
//! crate: with nothing offering it, a review link resolves as any document
//! link does; a failure of the operation fails the resolution unchanged —
//! never as the plain link.

use rdm_ext_links::LinksExtension;
use rdm_extkit::Kit;
use rdm_extkit::schema::{object, object_with, string};
use rdm_host::{
    CallContext, ErrorClass, Extension, ExtensionError, ExtensionHost, Host, Manifest,
    OperationSpec, Ports,
};
use rdm_kernel::store::{MemoryStore, RelPath, Store};
use serde_json::{Value, json};

/// The registry of the kinds core and the extensions that own them
/// declare: what these tests read plan-repo files through.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
                .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}

const PROJECT: &str = "demo";
const REVIEW_PATH: &str = "projects/demo/reviews/r1.md";

/// A review of task `t` with one comment, numbered 1.
const REVIEW: &str = "---
id: r1
author: tester
target:
  kind: task
  slug: t
state: draft
created: 2026-12-11T12:00:00Z
comments:
- id: 1
  status: open
  anchor_state: whole-document
  body: About the task.
---

Summary.
";

const STUB: Kit = Kit::new("review-show-stub");

/// A stand-in for the reviews extension: it offers `review.show` alone,
/// which always fails with this error.
struct FailingReviewShow(ExtensionError);

impl Extension for FailingReviewShow {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        STUB.manifest(
            "0.1.0",
            vec![OperationSpec {
                name: "review.show".to_string(),
                summary: "Show a review".to_string(),
                input: object(
                    &["project", "review_id"],
                    json!({ "project": string(), "review_id": string() }),
                ),
                output: object_with(&[]),
                mutates: false,
                hints: rdm_extkit::hints(&[], None),
                renders: Vec::new(),
                view: false,
            }],
        )
    }

    fn call(
        &mut self,
        _op: &str,
        _raw: Value,
        _host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        Err(self.0.clone())
    }
}

/// `link.resolve` of `uri` through a host over [`LinksExtension`], plus
/// `stub` when given, in a project holding [`REVIEW`].
fn resolve(stub: Option<FailingReviewShow>, uri: &str) -> Result<Value, rdm_host::Error> {
    let mut builder = ExtensionHost::builder(kinds()).extension(Box::new(LinksExtension::new()));
    if let Some(stub) = stub {
        builder = builder.extension(Box::new(stub));
    }
    let mut host = builder.build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    store
        .write(&RelPath::new(REVIEW_PATH).unwrap(), REVIEW.to_string())
        .unwrap();
    store.commit().unwrap();
    let context = CallContext::new(None);
    host.call(
        Ports::new(&mut store, &context),
        "link.resolve",
        json!({ "project": PROJECT, "uri": uri }),
    )
    .map(|outcome| outcome.output)
}

#[test]
fn link_resolve_without_a_review_show_operation_is_the_plain_document_link() {
    for uri in ["rdm:review/r1", "rdm:review/r1#c1"] {
        assert_eq!(
            resolve(None, uri).unwrap(),
            json!({ "kind": "item", "path": REVIEW_PATH, "exists": true }),
            "{uri}"
        );
    }
}

#[test]
fn link_resolve_passes_a_review_show_failure_on_unchanged() {
    for uri in ["rdm:review/r1", "rdm:review/r1#c1"] {
        let stub = FailingReviewShow(ExtensionError::new(
            "review-show-stub.boom",
            "the review could not be read",
            ErrorClass::Conflict,
        ));
        let error = ExtensionError::from(resolve(Some(stub), uri).unwrap_err());
        assert_eq!(error.code, "review-show-stub.boom", "{uri}: {error:?}");
        assert_eq!(error.class, ErrorClass::Conflict, "{uri}: {error:?}");
        assert_eq!(error.message, "the review could not be read", "{uri}");
    }
}
