//! Calling operations: input is validated before the extension runs,
//! output after, and the kernel's own queries are operations.

mod support;

use rdm_host::{AdapterHints, Error, ExtensionHost, OperationSpec, Ports};
use rdm_kernel::store::{MemoryStore, RelPath};
use rdm_kernel::{Store, VersionedStore};
use serde_json::{Value, json};
use support::{ScriptedExtension, failure};

fn ports(store: &mut MemoryStore) -> Ports<'_, MemoryStore> {
    Ports {
        store,
        workspace: Default::default(),
        context: support::context(),
        edge_cache: None,
        history: None,
        writes_refused: None,
    }
}

fn closed_spec(name: &str) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: "echo".to_string(),
        input: json!({
            "type": "object",
            "required": ["project"],
            "additionalProperties": false,
            "properties": { "project": { "type": "string" }, "slug": { "type": "string" } }
        }),
        output: json!({ "type": "object", "required": ["ok"] }),
        mutates: false,
        hints: AdapterHints::default(),
        renders: Vec::new(),
        view: false,
    }
}

#[test]
fn invalid_input_never_reaches_the_extension() {
    let kinds = support::kinds();
    let extension = ScriptedExtension::new("alpha")
        .op_with(closed_spec("alpha.echo"), |_, _| Ok(json!({ "ok": true })));
    let calls = extension.calls();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(extension.boxed())
        .build();
    let mut store = MemoryStore::new();

    for (input, pointer) in [
        (json!({ "project": "p", "slug": 3 }), "/slug"),
        (json!({ "project": "p", "extra": 1 }), "/extra"),
        (json!({}), "/project"),
    ] {
        let err = host
            .call(ports(&mut store), "alpha.echo", input.clone())
            .unwrap_err();
        let Error::InvalidInput { op, violations } = &err else {
            panic!("expected InvalidInput for {input}, got {err}");
        };
        assert_eq!(op, "alpha.echo");
        assert_eq!(violations[0].pointer, pointer, "{input}");
        assert!(err.to_string().contains(pointer), "{err}");
    }
    assert!(calls.lock().unwrap().is_empty());

    let out = host
        .call(ports(&mut store), "alpha.echo", json!({ "project": "p" }))
        .unwrap()
        .output;
    assert_eq!(out, json!({ "ok": true }));
    assert_eq!(*calls.lock().unwrap(), ["alpha.echo"]);
}

#[test]
fn an_unknown_operation_is_refused() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds).build();
    let mut store = MemoryStore::new();
    let err = host
        .call(ports(&mut store), "nope.run", json!({}))
        .unwrap_err();
    assert!(matches!(err, Error::UnknownOperation { ref op } if op == "nope.run"));
}

#[test]
fn output_that_fails_its_schema_is_an_error() {
    let kinds = support::kinds();
    let extension = ScriptedExtension::new("alpha")
        .op_with(closed_spec("alpha.echo"), |_, _| Ok(json!({ "nope": 1 })));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(extension.boxed())
        .build();
    let mut store = MemoryStore::new();
    let err = host
        .call(ports(&mut store), "alpha.echo", json!({ "project": "p" }))
        .unwrap_err();
    assert!(
        matches!(&err, Error::InvalidOutput { violations, .. } if violations[0].pointer == "/ok"),
        "{err}"
    );
}

#[test]
fn an_extension_failure_keeps_its_code_and_message() {
    let kinds = support::kinds();
    let extension =
        ScriptedExtension::new("alpha").op("alpha.fail", false, |_, _| Err(failure("it broke")));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(extension.boxed())
        .build();
    let mut store = MemoryStore::new();
    let err = host
        .call(ports(&mut store), "alpha.fail", json!({}))
        .unwrap_err();
    let Error::Extension {
        extension,
        op,
        error,
    } = &err
    else {
        panic!("expected Extension, got {err}");
    };
    assert_eq!((extension.as_str(), op.as_str()), ("alpha", "alpha.fail"));
    assert_eq!(error.code, "test.failure");
    assert_eq!(err.to_string(), "it broke");
}

/// A store holding three widgets of project `p`, one archived, committed.
fn widget_store() -> MemoryStore {
    let mut store = MemoryStore::new();
    for (path, text) in [
        (
            "projects/p/widgets/a.md",
            "---\ntitle: A\nstatus: open\ntags: [ui]\n---\n\nSee [B](rdm:widget/b).\n",
        ),
        (
            "projects/p/widgets/b.md",
            "---\ntitle: B\nstatus: \"done\"\ntags: [ui, bug]\n---\n",
        ),
        ("projects/p/archive/widgets/c.md", "---\ntitle: C\n---\n"),
    ] {
        store
            .write(&RelPath::new(path).unwrap(), text.to_string())
            .unwrap();
    }
    store.commit().unwrap();
    store
}

fn ids(out: &Value) -> Vec<&str> {
    out.as_array()
        .unwrap()
        .iter()
        .map(|doc| doc["id"].as_str().unwrap())
        .collect()
}

#[test]
fn doc_list_filters_by_tag_and_field() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds).build();
    let mut store = widget_store();

    let all = host
        .call(ports(&mut store), "doc.list", json!({ "project": "p" }))
        .unwrap()
        .output;
    assert_eq!(ids(&all), ["a", "b"]);
    assert_eq!(all[0]["path"], "projects/p/widgets/a.md");
    assert_eq!(all[0]["tags"], json!(["ui"]));
    assert_eq!(
        all[0]["entries"][1],
        json!({ "key": "status", "text": "status: open", "value": "open" })
    );
    assert_eq!(
        all[0]["entries"][2],
        json!({ "key": "tags", "text": "tags: [ui]", "value": null })
    );
    assert_eq!(all[0]["body"], "See [B](rdm:widget/b).\n");

    let bugs = host
        .call(
            ports(&mut store),
            "doc.list",
            json!({ "project": "p", "tags": ["ui", "bug"] }),
        )
        .unwrap()
        .output;
    assert_eq!(ids(&bugs), ["b"]);

    let done = host
        .call(
            ports(&mut store),
            "doc.list",
            json!({ "project": "p", "where": [{ "field": "status", "equals": "done" }] }),
        )
        .unwrap()
        .output;
    assert_eq!(ids(&done), ["b"]);
}

#[test]
fn doc_get_decodes_each_scalar_entry_value() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds).build();
    let mut store = MemoryStore::new();
    store
        .write(
            &RelPath::new("projects/p/widgets/d.md").unwrap(),
            "---\ntitle: >-\n  Folded\n  title\nstatus: \"a \\\"b\\\"\"\nname: &n Named\nalias: *n\n---\n"
                .to_string(),
        )
        .unwrap();
    store.commit().unwrap();

    let doc = host
        .call(
            ports(&mut store),
            "doc.get",
            json!({ "project": "p", "kind": "widget", "id": "d" }),
        )
        .unwrap()
        .output;
    let values: Vec<(&str, &Value)> = doc["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| (entry["key"].as_str().unwrap(), &entry["value"]))
        .collect();
    assert_eq!(
        values,
        [
            ("title", &json!("Folded title")),
            ("status", &json!("a \"b\"")),
            ("name", &json!("Named")),
            ("alias", &json!("Named")),
        ]
    );
}

#[test]
fn doc_get_finds_a_document_in_any_layout_and_at_a_revision() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds).build();
    let mut store = widget_store();
    let first = store.head_sha().unwrap();
    store
        .write(
            &RelPath::new("projects/p/widgets/a.md").unwrap(),
            "---\ntitle: A2\n---\n".to_string(),
        )
        .unwrap();
    store.commit().unwrap();

    let get = |host: &mut ExtensionHost<'_>, store: &mut MemoryStore, input: Value| {
        host.call(ports(store), "doc.get", input).unwrap().output
    };
    let archived = get(
        &mut host,
        &mut store,
        json!({ "project": "p", "kind": "widget", "id": "c" }),
    );
    assert_eq!(archived["path"], "projects/p/archive/widgets/c.md");

    let now = get(
        &mut host,
        &mut store,
        json!({ "project": "p", "kind": "widget", "id": "a" }),
    );
    assert_eq!(now["entries"][0]["text"], "title: A2");
    let then = get(
        &mut host,
        &mut store,
        json!({ "project": "p", "kind": "widget", "id": "a", "at": first }),
    );
    assert_eq!(then["entries"][0]["text"], "title: A");

    let missing = get(
        &mut host,
        &mut store,
        json!({ "project": "p", "kind": "widget", "id": "zz" }),
    );
    assert_eq!(missing, Value::Null);
}

#[test]
fn edge_list_and_tag_list() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds).build();
    let mut store = widget_store();

    let edges = host
        .call(
            ports(&mut store),
            "edge.list",
            json!({ "project": "p", "to": "widget/b" }),
        )
        .unwrap()
        .output;
    assert_eq!(edges.as_array().unwrap().len(), 1, "{edges}");
    assert_eq!(edges[0]["source"], "widget/a");
    assert_eq!(edges[0]["target"], "rdm:widget/b");
    assert_eq!(edges[0]["rel"], "links-to");
    assert_eq!(edges[0]["locator"]["in"], "body");
    let none = host
        .call(
            ports(&mut store),
            "edge.list",
            json!({ "project": "p", "from": "widget/b" }),
        )
        .unwrap()
        .output;
    assert_eq!(none, json!([]));

    let tags = host
        .call(ports(&mut store), "doc.tags", json!({ "project": "p" }))
        .unwrap()
        .output;
    assert_eq!(
        tags,
        json!([
            { "tag": "ui", "count": 2, "kinds": { "widget": 2 } },
            { "tag": "bug", "count": 1, "kinds": { "widget": 1 } }
        ])
    );
}

/// Calls a scripted operation that is declared to change something, or not,
/// and writes a widget when its input says so: whether the outcome reports a
/// write.
fn reports_a_write(mutates: bool, writes: bool) -> bool {
    let kinds = support::kinds();
    let extension = ScriptedExtension::new("alpha").op("alpha.touch", mutates, |input, host| {
        if input["write"] == true {
            host.put("p", &support::widget("a"), &support::widget_doc("a"))?;
        }
        Ok(json!({}))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(extension.boxed())
        .build();
    let mut store = MemoryStore::new();
    host.call(ports(&mut store), "alpha.touch", json!({ "write": writes }))
        .unwrap()
        .wrote
}

#[test]
fn an_outcome_says_whether_the_call_wrote_anything() {
    assert!(reports_a_write(true, true));
    assert!(!reports_a_write(true, false), "nothing was written");
    assert!(!reports_a_write(false, false), "the operation only reads");
}
