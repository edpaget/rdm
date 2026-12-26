//! `link.backlinks` for a code location reaches the parts anchored on it —
//! review comments — through the host's `review.annotations` operation,
//! never through review code linked into this crate: with a stand-in
//! offering the operation, its parts are merged with the document links,
//! each labelled with its comment; with nothing offering it, the answer is
//! the document links alone. A failure of the operation fails the backlinks
//! unchanged, and an answer that does not read as parts fails them as an
//! internal error — never as an empty list.

use std::sync::{Arc, Mutex};

use rdm_ext_links::LinksExtension;
use rdm_extkit::Kit;
use rdm_extkit::schema::{object, object_with, string};
use rdm_host::{
    CallContext, ErrorClass, Extension, ExtensionError, ExtensionHost, Host, Manifest,
    OperationSpec, Ports, RepoPorts, Workspace,
};
use rdm_kernel::source::MemorySourceRepo;
use rdm_kernel::store::{MemoryStore, Store};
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
const HEAD: &str = "1111111111111111111111111111111111111111";
const LIB: &str = "src/lib.rs";

const STUB: Kit = Kit::new("annotations-stub");

/// A stand-in for the reviews extension: it offers `review.annotations`
/// alone, records each input it is called with, and answers `reply`. Its
/// output schema requires nothing, so a malformed answer reaches the caller.
struct AnnotationsStub {
    calls: Arc<Mutex<Vec<Value>>>,
    reply: Result<Value, ExtensionError>,
}

impl AnnotationsStub {
    /// A stand-in answering `reply`, its calls recorded nowhere else.
    fn answering(reply: Result<Value, ExtensionError>) -> AnnotationsStub {
        AnnotationsStub {
            calls: Arc::new(Mutex::new(Vec::new())),
            reply,
        }
    }
}

/// One part, comment 2 of `review/r1`, a range on `src/lib.rs`.
fn part() -> Value {
    json!({
        "document": "review/r1",
        "part": 2,
        "target": {
            "link": format!("rdm:src/{LIB}@{HEAD}#L3-L4"),
            "level": "range",
            "reason": null,
            "unverified": false,
        },
    })
}

/// The well-formed answer: [`part`] alone.
fn well_formed() -> Value {
    json!({ "parts": [part()] })
}

impl Extension for AnnotationsStub {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        STUB.manifest(
            "0.1.0",
            vec![OperationSpec {
                name: "review.annotations".to_string(),
                summary: "The review comments anchored on a code location".to_string(),
                input: object(
                    &["project", "query"],
                    json!({ "project": string(), "query": { "type": "object" } }),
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
        raw: Value,
        _host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        self.calls.lock().unwrap().push(raw);
        self.reply.clone()
    }
}

/// A project with two tasks linking `src/lib.rs`, `a-first` and `z-last`.
fn seed() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    // Each task is written as its kind's typed view: the task operations
    // live in the tasks extension.
    for slug in ["a-first", "z-last"] {
        rdm_ext_tasks::io::write_task(
            &mut store,
            PROJECT,
            slug,
            &rdm_core::document::Document {
                frontmatter: rdm_ext_tasks::model::Task {
                    project: PROJECT.to_string(),
                    title: slug.to_string(),
                    status: rdm_ext_tasks::model::TaskStatus::Open,
                    priority: rdm_core::model::Priority::Medium,
                    created: "2026-09-24".parse().unwrap(),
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
                body: "See [lib](rdm:src/src/lib.rs).".to_string(),
                unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
            },
        )
        .unwrap();
    }
    store.commit().unwrap();
    store
}

/// `link.backlinks` of `rdm:src/src/lib.rs` through a host over
/// [`LinksExtension`], plus `stub` when given, with a source repository
/// holding `src/lib.rs` at [`HEAD`] attached.
fn backlinks(stub: Option<AnnotationsStub>) -> Vec<Value> {
    try_backlinks(stub).unwrap().as_array().unwrap().clone()
}

/// [`backlinks`]' failure, as the caller of the operation sees it.
fn backlinks_error(stub: AnnotationsStub) -> ExtensionError {
    ExtensionError::from(try_backlinks(Some(stub)).unwrap_err())
}

/// [`backlinks`]' output or the host's error.
fn try_backlinks(stub: Option<AnnotationsStub>) -> Result<Value, rdm_host::Error> {
    let mut builder = ExtensionHost::builder(kinds()).extension(Box::new(LinksExtension::new()));
    if let Some(stub) = stub {
        builder = builder.extension(Box::new(stub));
    }
    let mut host = builder.build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let mut store = seed();
    let source = MemorySourceRepo::new()
        .with_file(HEAD, LIB, "fn main() {}\n")
        .with_head(HEAD);
    let changes = ChangeSourceOver(source);
    let context = CallContext::new(None);
    let workspace = Workspace {
        source: RepoPorts {
            changes: Some(&changes),
            ..RepoPorts::default()
        },
        ..Workspace::default()
    };
    host.call(
        Ports::new(&mut store, &context).with_workspace(workspace),
        "link.backlinks",
        json!({ "project": PROJECT, "reference": "rdm:src/src/lib.rs" }),
    )
    .map(|outcome| outcome.output)
}

/// A [`rdm_kernel::source::ChangeSource`] over a [`MemorySourceRepo`] with no
/// merge bases and no branch: all `link.backlinks` reads is the repository.
struct ChangeSourceOver(MemorySourceRepo);

impl rdm_kernel::source::SourceRepo for ChangeSourceOver {
    fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.0.rev_parse(rev)
    }

    fn read_at(
        &self,
        rev: &str,
        path: &str,
    ) -> rdm_kernel::Result<rdm_kernel::source::SourceEntry> {
        self.0.read_at(rev, path)
    }

    fn list_at(
        &self,
        _rev: &str,
        _dir: &str,
    ) -> rdm_kernel::Result<rdm_kernel::source::SourceListing> {
        Ok(rdm_kernel::source::SourceListing::PathMissing)
    }

    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_kernel::Result<Option<String>> {
        self.0.unified_diff(base, head, path)
    }

    fn history_at(
        &self,
        rev: &str,
        days: u32,
    ) -> rdm_kernel::Result<rdm_kernel::source::SourceHistory> {
        self.0.history_at(rev, days)
    }
}

impl rdm_kernel::source::ChangeSource for ChangeSourceOver {
    fn merge_base(&self, _a: &str, _b: &str) -> rdm_kernel::Result<Option<String>> {
        Ok(None)
    }

    fn current_branch(&self) -> rdm_kernel::Result<Option<String>> {
        Ok(None)
    }

    fn is_reachable(&self, _commit: &str) -> rdm_kernel::Result<bool> {
        Ok(true)
    }
}

/// Each entry's `(document, found_in)`, the document as its label: the
/// entry carries the referring document's fields flattened.
fn summarize(entries: &[Value]) -> Vec<(String, String)> {
    entries
        .iter()
        .map(|entry| {
            let kind = entry["kind"].as_str().unwrap();
            let id = entry["slug"]
                .as_str()
                .or_else(|| entry["id"].as_str())
                .unwrap();
            let label = match entry["comment"].as_u64() {
                Some(comment) => format!("{kind}/{id}#comment-{comment}"),
                None => format!("{kind}/{id}"),
            };
            (label, entry["found_in"].as_str().unwrap().to_string())
        })
        .collect()
}

#[test]
fn link_backlinks_merges_the_parts_an_annotations_operation_reports() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let entries = backlinks(Some(AnnotationsStub {
        calls: Arc::clone(&calls),
        reply: Ok(well_formed()),
    }));
    // Sorted like every backlink: by kind in registry order (task before
    // review, as the tasks extension is registered before the reviews
    // extension), then id.
    assert_eq!(
        summarize(&entries),
        [
            ("task/a-first".to_string(), "body".to_string()),
            ("task/z-last".to_string(), "body".to_string()),
            ("review/r1#comment-2".to_string(), "anchor".to_string()),
        ]
    );
    assert_eq!(entries[2]["link"], format!("rdm:src/{LIB}@{HEAD}#L3-L4"));
    assert_eq!(entries[2]["level"], "range");
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(
        calls[0],
        json!({ "project": PROJECT, "query": { "path": LIB } })
    );
}

#[test]
fn link_backlinks_without_an_annotations_operation_reports_document_links_only() {
    let entries = backlinks(None);
    assert_eq!(
        summarize(&entries),
        [
            ("task/a-first".to_string(), "body".to_string()),
            ("task/z-last".to_string(), "body".to_string()),
        ]
    );
}

#[test]
fn link_backlinks_passes_an_annotations_failure_on_unchanged() {
    let error = backlinks_error(AnnotationsStub::answering(Err(ExtensionError::new(
        "annotations-stub.boom",
        "the annotations could not be read",
        ErrorClass::InvalidInput,
    ))));
    assert_eq!(error.code, "annotations-stub.boom", "{error:?}");
    assert_eq!(error.class, ErrorClass::InvalidInput, "{error:?}");
    assert_eq!(error.message, "the annotations could not be read");
}

/// The error `link.backlinks` fails with when `review.annotations` answers
/// `reply`.
fn malformed_error(reply: Value) -> ExtensionError {
    backlinks_error(AnnotationsStub::answering(Ok(reply)))
}

/// Asserts `error` is the links extension's internal error for a malformed
/// `review.annotations` answer.
fn assert_malformed(error: &ExtensionError) {
    assert_eq!(error.code, "links.annotations", "{error:?}");
    assert_eq!(error.class, ErrorClass::Internal, "{error:?}");
    assert!(
        error.message.starts_with("review.annotations returned "),
        "{error:?}"
    );
}

#[test]
fn link_backlinks_fails_on_an_annotations_answer_without_parts() {
    assert_malformed(&malformed_error(json!({})));
}

#[test]
fn link_backlinks_fails_on_a_part_whose_document_is_not_a_document() {
    let mut part = part();
    part["document"] = json!(format!("src/{LIB}"));
    assert_malformed(&malformed_error(json!({ "parts": [part] })));
}

#[test]
fn link_backlinks_fails_on_a_part_number_that_is_not_a_u32() {
    for number in [json!(-1), json!(u64::from(u32::MAX) + 1), json!("2")] {
        let mut part = part();
        part["part"] = number;
        assert_malformed(&malformed_error(json!({ "parts": [part] })));
    }
}

#[test]
fn link_backlinks_fails_on_a_part_whose_target_does_not_read() {
    let mut part = part();
    part["target"] = json!({ "level": "range" });
    assert_malformed(&malformed_error(json!({ "parts": [part] })));
}
