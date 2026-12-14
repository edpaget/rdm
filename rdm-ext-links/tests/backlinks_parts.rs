//! `link.backlinks` for a code location reaches the parts anchored on it —
//! review comments — through the host's `review.annotations` operation,
//! never through review code linked into this crate: with a stand-in
//! offering the operation, its parts are merged with the document links,
//! each labelled with its comment; with nothing offering it, the answer is
//! the document links alone.

use std::sync::{Arc, Mutex};

use rdm_core::source::MemorySourceRepo;
use rdm_core::store::{MemoryStore, Store};
use rdm_ext_links::LinksExtension;
use rdm_extkit::Kit;
use rdm_extkit::schema::{object, object_with, string};
use rdm_host::{
    CallContext, Extension, ExtensionError, ExtensionHost, Host, Manifest, OperationSpec, Ports,
    RepoPorts, Workspace,
};
use serde_json::{Value, json};

const PROJECT: &str = "demo";
const HEAD: &str = "1111111111111111111111111111111111111111";
const LIB: &str = "src/lib.rs";

const STUB: Kit = Kit::new("annotations-stub");

/// A stand-in for the reviews extension: it offers `review.annotations`
/// alone, records each input it is called with, and answers one part,
/// comment 2 of `review/r1`, a range on `src/lib.rs`.
struct AnnotationsStub {
    calls: Arc<Mutex<Vec<Value>>>,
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
                output: object_with(&["parts"]),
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
        Ok(json!({
            "parts": [{
                "document": "review/r1",
                "part": 2,
                "target": {
                    "link": format!("rdm:src/{LIB}@{HEAD}#L3-L4"),
                    "level": "range",
                    "reason": null,
                    "unverified": false,
                },
            }]
        }))
    }
}

/// A project with two tasks linking `src/lib.rs`, `a-first` and `z-last`.
fn seed() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    for slug in ["a-first", "z-last"] {
        rdm_core::ops::task::create_task(
            &mut store,
            rdm_core::ops::CreateTask {
                project: PROJECT,
                slug,
                title: slug,
                body: Some("See [lib](rdm:src/src/lib.rs)."),
                ..Default::default()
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
    let mut builder = ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
        .extension(Box::new(LinksExtension::new()));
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
    let output = host
        .call(
            Ports::new(&mut store, &context).with_workspace(workspace),
            "link.backlinks",
            json!({ "project": PROJECT, "reference": "rdm:src/src/lib.rs" }),
        )
        .unwrap()
        .output;
    output.as_array().unwrap().clone()
}

/// A [`rdm_core::source::ChangeSource`] over a [`MemorySourceRepo`] with no
/// merge bases and no branch: all `link.backlinks` reads is the repository.
struct ChangeSourceOver(MemorySourceRepo);

impl rdm_core::source::SourceRepo for ChangeSourceOver {
    fn rev_parse(&self, rev: &str) -> rdm_core::kernel::Result<Option<String>> {
        self.0.rev_parse(rev)
    }

    fn read_at(
        &self,
        rev: &str,
        path: &str,
    ) -> rdm_core::kernel::Result<rdm_core::source::SourceEntry> {
        self.0.read_at(rev, path)
    }

    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_core::kernel::Result<Option<String>> {
        self.0.unified_diff(base, head, path)
    }
}

impl rdm_core::source::ChangeSource for ChangeSourceOver {
    fn merge_base(&self, _a: &str, _b: &str) -> rdm_core::kernel::Result<Option<String>> {
        Ok(None)
    }

    fn current_branch(&self) -> rdm_core::kernel::Result<Option<String>> {
        Ok(None)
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
    }));
    // Sorted like every backlink: by kind (task before review), then id.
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
