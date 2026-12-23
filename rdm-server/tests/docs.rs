//! The generic document routes over the test extension's kinds: a document
//! read at `/projects/{project}/docs/{kind}/{id}` in JSON, HAL and HTML, one
//! with a two-segment id, `?at=` reading an earlier body, the links between
//! documents, and the 404s. The first-party kinds are read the same way in
//! `rdm-cli/tests/web/docs.rs`.

mod support;

use rdm_host::{Extension, ExtensionError, FieldSpec, Host, Manifest, OperationSpec};
use rdm_kernel::kind::DocRef;
use reqwest::Response;
use serde_json::{Value, json};
use support::server::{Server, header};

const JSON: &str = "application/json";
const HAL: &str = "application/hal+json";
const HTML: &str = "text/html";

/// The output of operation `op` on `input`, through `/ops`.
async fn op(s: &Server, op: &str, input: Value) -> Value {
    let answer = s.post(&format!("/ops/{op}"), &input).await;
    assert_eq!(answer.status(), 200, "{op}");
    answer.json::<Value>().await.unwrap()["output"].take()
}

/// A server whose project `demo` holds note `first`, note `second` that
/// follows it, and section `first/intro`.
async fn seeded() -> Server {
    let s = Server::start(support::host()).await;
    for note in [
        json!({ "project": "demo", "slug": "first", "title": "First", "body": "One.\n" }),
        json!({
            "project": "demo", "slug": "second", "title": "Second", "body": "Two.\n",
            "follows": "first",
        }),
    ] {
        op(&s, "note.create", note).await;
    }
    let section = json!({ "project": "demo", "note": "first", "slug": "intro" });
    op(&s, "section.create", section).await;
    s
}

/// GETs `path` accepting `accept`, asserting 200 in that representation.
async fn get(s: &Server, path: &str, accept: &str) -> Response {
    let answer = s.get(path, accept).await;
    assert_eq!(answer.status(), 200, "{path} as {accept}");
    let content_type = header(&answer, "content-type").unwrap();
    assert!(content_type.starts_with(accept), "{path}: {content_type}");
    answer
}

/// The hrefs under relation `rel` of a HAL resource, one link or many.
fn hrefs<'h>(hal: &'h Value, rel: &str) -> Vec<&'h str> {
    let links = &hal["_links"][rel];
    let one = std::slice::from_ref(links);
    let links = links.as_array().map_or(one, Vec::as_slice);
    links.iter().filter_map(|l| l["href"].as_str()).collect()
}

#[tokio::test]
async fn every_kind_reads_in_json_hal_and_html() {
    let s = seeded().await;
    let index: Value = get(&s, "/projects/demo/docs", JSON)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(index["kinds"], json!(["note", "section"]));
    for (kind, id, title) in [
        ("note", "first", "First"),
        ("section", "first/intro", "intro"),
    ] {
        let list = format!("/projects/demo/docs/{kind}");
        let path = format!("{list}/{id}");
        let doc: Value = get(&s, &path, JSON).await.json().await.unwrap();
        let input = json!({ "project": "demo", "kind": kind, "id": id });
        assert_eq!(doc, op(&s, "doc.get", input).await, "{path}");

        let hal: Value = get(&s, &path, HAL).await.json().await.unwrap();
        assert_eq!(hrefs(&hal, "self"), [path.as_str()]);
        assert_eq!(hrefs(&hal, "collection"), [list.as_str()]);
        assert_eq!(hal["body"], doc["body"]);

        let html = get(&s, &path, HTML).await.text().await.unwrap();
        assert!(html.contains(&format!("<h1>{title}</h1>")), "{html}");
        let row = format!("<th scope=\"row\">title</th><td>{title}</td>");
        assert!(html.contains(&row), "{html}");

        let listed: Value = get(&s, &list, HAL).await.json().await.unwrap();
        let listed = listed["_embedded"]["docs"].as_array().unwrap();
        assert!(
            listed
                .iter()
                .any(|doc| hrefs(doc, "self") == [path.as_str()]),
            "{listed:?}"
        );
        let html = get(&s, &list, HTML).await.text().await.unwrap();
        assert!(
            html.contains(&format!("<a href=\"{path}\">{title}</a>")),
            "{html}"
        );
    }
}

#[tokio::test]
async fn a_document_links_others_at_their_contributed_pages() {
    let s = seeded().await;
    let doc = |id: &str| format!("/projects/demo/docs/note/{id}");
    let page = |id: &str| format!("/x/notes/projects/demo/notes/{id}");
    let hal: Value = get(&s, &doc("second"), HAL).await.json().await.unwrap();
    assert_eq!(hrefs(&hal, "rdm:link"), [page("first")]);
    assert_eq!(hrefs(&hal, "canonical"), [page("second")]);
    let hal: Value = get(&s, &doc("first"), HAL).await.json().await.unwrap();
    assert_eq!(hrefs(&hal, "rdm:backlink"), [page("second")]);
    let html = get(&s, &doc("first"), HTML).await.text().await.unwrap();
    for link in [
        format!("<a href=\"{}\">note/second</a>", page("second")),
        format!("<a href=\"{}\" rel=\"canonical\">", page("first")),
    ] {
        assert!(html.contains(&link), "{link}: {html}");
    }
    // No extension contributes a page for a section.
    let section = "/projects/demo/docs/section/first/intro";
    let hal: Value = get(&s, section, HAL).await.json().await.unwrap();
    assert!(hrefs(&hal, "canonical").is_empty(), "{hal}");
}

#[tokio::test]
async fn at_reads_an_earlier_body() {
    let s = seeded().await;
    let store = rdm_store_git::GitStore::new(s.dir.path()).unwrap();
    let seed = store.commit_whole_tree("seed").unwrap().sha.unwrap();
    let changed = json!({ "project": "demo", "slug": "first", "body": "New.\n" });
    op(&s, "note.update", changed).await;

    let path = "/projects/demo/docs/note/first";
    let now: Value = get(&s, path, JSON).await.json().await.unwrap();
    assert_eq!(now["body"], "New.\n");
    let then = format!("{path}?at={seed}");
    let then: Value = get(&s, &then, JSON).await.json().await.unwrap();
    assert_eq!(then["body"], "One.\n");
}

#[tokio::test]
async fn unknown_kind_and_missing_document_are_not_found() {
    let s = seeded().await;
    for path in [
        "/projects/demo/docs/widget/x",
        "/projects/demo/docs/widget",
        "/projects/demo/docs/note/nope",
        "/projects/demo/docs/section/first/nope",
    ] {
        for accept in [JSON, HAL, HTML] {
            let answer = s.get(path, accept).await;
            assert_eq!(answer.status(), 404, "{path} as {accept}");
            assert_eq!(
                header(&answer, "content-type"),
                Some("application/problem+json")
            );
        }
    }
}

/// An extension contributing an integer field to notes, and an operation
/// setting it.
struct Weights;

impl Extension for Weights {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Ok(Manifest {
            operations: vec![OperationSpec {
                name: "weight.set".to_string(),
                summary: "Sets a note's weight".to_string(),
                input: json!({ "type": "object" }),
                output: json!({}),
                mutates: true,
                hints: Default::default(),
                renders: Vec::new(),
                view: false,
            }],
            fields: vec![FieldSpec {
                kind: "note".to_string(),
                field: "acme_weight".to_string(),
                schema: json!({ "type": "integer" }),
                reference: None,
            }],
            ..support::ext::manifest("acme")
        })
    }

    fn call(
        &mut self,
        _: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        let note = DocRef::new("note", "first");
        let mut doc = host.get("demo", &note, None)?.expect("a seeded note");
        doc.set_field("acme_weight", &input["weight"])?;
        host.put("demo", &note, &doc)?;
        Ok(json!({}))
    }
}

#[tokio::test]
async fn a_document_shows_its_contributed_fields() {
    let s = Server::start(support::host_with(|| vec![Box::new(Weights)])).await;
    for slug in ["first", "second"] {
        let note = json!({ "project": "demo", "slug": slug, "title": slug });
        op(&s, "note.create", note).await;
    }
    op(&s, "weight.set", json!({ "weight": 3 })).await;
    let refused = s
        .post("/ops/weight.set", &json!({ "weight": "3 kg" }))
        .await;
    assert_eq!(refused.status(), 400);

    for accept in [JSON, HAL] {
        let first = get(&s, "/projects/demo/docs/note/first", accept).await;
        let first: Value = first.json().await.unwrap();
        assert_eq!(
            first["contributed"],
            json!([{ "extension": "acme", "field": "acme_weight", "value": 3 }]),
            "{accept}"
        );
        let second = get(&s, "/projects/demo/docs/note/second", accept).await;
        let second: Value = second.json().await.unwrap();
        assert_eq!(second.get("contributed"), None, "{accept}");
    }
}
