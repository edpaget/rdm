//! What requests see of a project's edges while the server keeps them
//! between requests.

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rdm_host::{ErrorClass, Extension, ExtensionError, Host, Manifest};
use rdm_kernel::error::ViewError;
use rdm_kernel::kind::{Backlink, KindHooks, KindSpec, Layout, ReferenceField, Roles};
use rdm_kernel::store::RelPath;
use serde_json::{Value, json};

use support::ext::{Gate, Latch, manifest};
use support::host_with;
use support::server::Server;

/// The edges of `demo` as `source -> target`, from the output of an
/// operation.
fn edges(output: &Value) -> Vec<String> {
    let edges = output.as_array().unwrap().iter();
    edges
        .map(|edge| {
            let end = |key: &str| edge[key].as_str().unwrap().to_string();
            format!("{} -> {}", end("source"), end("target"))
        })
        .collect()
}

/// What `edge.list` answers now.
async fn listed(server: &Server) -> Vec<String> {
    let project = json!({ "project": "demo" });
    let answer = server.post("/ops/edge.list", &project).await;
    assert_eq!(answer.status(), 200);
    edges(&answer.json::<Value>().await.unwrap()["output"])
}

#[tokio::test]
async fn a_mutating_call_sees_its_own_edge_and_a_concurrent_request_does_not() {
    let latch = Arc::new(Latch::default());
    let gate = latch.clone();
    let host = host_with(move || vec![Box::new(Gate(gate.clone()))]);
    let server = Server::start(host).await;
    for note in [
        json!({ "project": "demo", "slug": "a", "title": "A" }),
        json!({ "project": "demo", "slug": "b", "title": "B", "follows": "a" }),
    ] {
        assert_eq!(server.post("/ops/note.create", &note).await.status(), 200);
    }
    let before = ["note/b -> rdm:note/a"];
    assert_eq!(listed(&server).await, before);

    let input = json!({ "project": "demo", "slug": "c", "follows": "b" });
    let request = server
        .request(reqwest::Method::POST, "/ops/gate.put-then-edges")
        .json(&input);
    let call = tokio::spawn(async move { request.send().await.unwrap() });
    latch.parked(1).await;
    // The call has staged its note and read the edges.
    assert_eq!(listed(&server).await, before);
    latch.open();
    let answer = call.await.unwrap();
    assert_eq!(answer.status(), 200);
    let after = ["note/b -> rdm:note/a", "note/c -> rdm:note/b"];
    let answer: Value = answer.json().await.unwrap();
    assert_eq!(edges(&answer["output"]), after);
    assert_eq!(listed(&server).await, after);
}

/// How often a document of the kind `leaf` was parsed: its view check runs
/// once each time.
static LEAVES_PARSED: AtomicUsize = AtomicUsize::new(0);

fn count(_: &RelPath, _: &str) -> Result<(), ViewError> {
    LEAVES_PARSED.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

/// The `leaves` extension, which only declares the kind `leaf`.
struct Leaves;

impl Extension for Leaves {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Ok(manifest("leaves"))
    }

    fn kinds(&self) -> Vec<KindSpec> {
        vec![KindSpec {
            name: "leaf",
            id: "{leaf}",
            layouts: &[Layout {
                name: "active",
                template: "projects/{project}/leaves/{leaf}.md",
            }],
            aliases: &[],
            roles: Roles::default(),
            references: &[ReferenceField {
                field: "follows",
                rel: "follows",
                relative: "leaf/{value}",
                backlinks: Backlink::Onward,
                link_floor: false,
            }],
            view_check: Some(count),
            hooks: KindHooks::NONE,
            parts: None,
        }]
    }

    fn call(&mut self, op: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        let message = format!("no operation {op}");
        Err(ExtensionError::new(
            "leaves.none",
            message,
            ErrorClass::NotFound,
        ))
    }
}

/// The table one request builds is there for the next.
#[tokio::test]
async fn a_second_request_over_an_unchanged_project_parses_nothing() {
    let server = Server::start(host_with(|| vec![Box::new(Leaves)])).await;
    let leaves = server.dir.path().join("projects/demo/leaves");
    std::fs::create_dir_all(&leaves).unwrap();
    let write = |leaf: &str, follows: &str| {
        let text = format!("---\nfollows: {follows}\n---\n");
        std::fs::write(leaves.join(format!("{leaf}.md")), text).unwrap();
    };
    write("a", "b");
    write("b", "a");

    let expected = ["leaf/a -> rdm:leaf/b", "leaf/b -> rdm:leaf/a"];
    assert_eq!(listed(&server).await, expected);
    let parsed = LEAVES_PARSED.swap(0, Ordering::SeqCst);
    assert_eq!(parsed, 2, "the first request parses each document once");
    assert_eq!(listed(&server).await, expected);
    let parsed = LEAVES_PARSED.swap(0, Ordering::SeqCst);
    assert_eq!(parsed, 0, "the second one parses none again");

    // And only what changed is parsed for the one after.
    write("b", "b");
    let expected = ["leaf/a -> rdm:leaf/b", "leaf/b -> rdm:leaf/b"];
    assert_eq!(listed(&server).await, expected);
    assert_eq!(LEAVES_PARSED.load(Ordering::SeqCst), 1);
}
