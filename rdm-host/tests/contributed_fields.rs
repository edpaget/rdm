//! A field an extension contributes to a kind it does not own is checked
//! against its schema when a write changes it, and never otherwise.

mod support;

use rdm_host::{
    CallOutcome, Error, ErrorClass, ExtensionError, ExtensionHost, FieldReference, FieldSpec, Host,
    HostStore, Ports, Violation,
};
use rdm_kernel::kind::DocRef;
use rdm_kernel::store::{MemoryStore, RelPath, Store};
use serde_json::{Value, json};
use support::{
    CountingStore, ScriptedExtension, assert_nothing_staged, gadget, widget, widget_path,
};

fn field(name: &str, schema: Value, rel: Option<&str>) -> FieldSpec {
    FieldSpec {
        kind: "widget".to_string(),
        field: name.to_string(),
        schema,
        reference: rel.map(|rel| FieldReference {
            rel: rel.to_string(),
        }),
    }
}

/// `acme-dag`, contributing `acme_blocks` (links) and `acme_weight` (an
/// integer) to widgets.
fn acme() -> ScriptedExtension {
    let links = json!({ "type": "array", "items": { "type": "string" } });
    ScriptedExtension::new("acme-dag")
        .field(field("acme_blocks", links, Some("blocks")))
        .field(field(
            "acme_weight",
            json!({ "type": "integer", "minimum": 1 }),
            None,
        ))
}

type Run = Result<CallOutcome, Error>;

/// Runs `body` as one operation of an extension that owns no field, on a
/// host with `acme-dag` when `contributing`.
fn run(
    store: &mut CountingStore<MemoryStore>,
    contributing: bool,
    body: impl FnMut(&mut dyn Host) -> Result<Value, ExtensionError> + Send + 'static,
) -> Run {
    let kinds = support::kinds_two();
    let mut body = body;
    let mut host = ExtensionHost::builder(&kinds).extension(
        ScriptedExtension::new("other")
            .op("other.run", true, move |_, host| body(host))
            .boxed(),
    );
    if contributing {
        host = host.extension(acme().boxed());
    }
    let mut host = host.build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host.call(
        Ports::new(store, support::context()),
        "other.run",
        json!({}),
    )
}

/// A store holding widget `a` with the frontmatter lines `extra`.
fn store(extra: &str) -> CountingStore<MemoryStore> {
    let mut inner = MemoryStore::new();
    inner.write(&widget_path("a"), text(extra)).unwrap();
    inner.commit().unwrap();
    CountingStore::new(inner)
}

fn text(extra: &str) -> String {
    format!("---\ntitle: A\n{extra}---\n\nBody.\n")
}

fn read(store: &CountingStore<MemoryStore>, path: &RelPath) -> String {
    store.inner.read(path).unwrap()
}

/// An operation body giving field `name` of widget `a` the value `value`.
fn set(
    name: &'static str,
    value: Value,
) -> impl FnMut(&mut dyn Host) -> Result<Value, ExtensionError> + Send + 'static {
    move |host| {
        let mut doc = host.get("p", &widget("a"), None)?.unwrap();
        doc.set_field(name, &value)?;
        host.put("p", &widget("a"), &doc)?;
        Ok(Value::Null)
    }
}

/// The host error of `acme-dag`'s field `name` on `widget/a` that `err`
/// stands for, as its violations.
fn violations(err: Error) -> String {
    let Error::Extension { error, .. } = err else {
        panic!("{err:?}");
    };
    assert_eq!(error.code, "host.invalid-field", "{error:?}");
    assert_eq!(error.class, ErrorClass::InvalidInput);
    assert!(error.message.contains("acme-dag"), "{error}");
    error.message
}

#[test]
fn an_invalid_contributed_value_is_refused_and_nothing_is_staged() {
    let mut store = store("");
    let err = run(&mut store, true, |host| {
        let mut doc = host.get("p", &widget("a"), None)?.unwrap();
        doc.set_field("acme_weight", &0)?;
        let err = host.put("p", &widget("a"), &doc).unwrap_err();
        let Error::InvalidField {
            doc,
            field,
            extension,
            violations,
        } = &err
        else {
            panic!("{err:?}");
        };
        assert_eq!(doc, "widget/a");
        assert_eq!(field, "acme_weight");
        assert_eq!(extension, "acme-dag");
        let at_least_one = Violation {
            pointer: String::new(),
            problem: "expected at least 1, found 0".to_string(),
        };
        assert_eq!(violations, &[at_least_one]);
        Err(err.into())
    })
    .unwrap_err();
    violations(err);
    assert_eq!(store.commits, 0);
    assert_nothing_staged(&mut store);
    assert_eq!(read(&store, &widget_path("a")), text(""));

    // Through the store port, as an operation written against it sees it.
    let outcome = run(&mut store, true, |host| {
        let mut port = HostStore::new(host);
        let err = port
            .write(&widget_path("a"), text("acme_weight: soon\n"))
            .unwrap_err();
        let rdm_kernel::Error::WriteRefused { path, reason } = err else {
            panic!("{err:?}");
        };
        assert_eq!(path, widget_path("a").as_str());
        Ok(json!(reason))
    });
    let reason = outcome.unwrap().output.as_str().unwrap().to_string();
    for part in ["acme_weight", "acme-dag", "expected integer, found string"] {
        assert!(reason.contains(part), "{reason}");
    }
    assert_eq!(read(&store, &widget_path("a")), text(""));
}

#[test]
fn a_valid_contributed_value_is_written() {
    let mut store = store("");
    run(&mut store, true, set("acme_weight", json!(3))).unwrap();
    run(
        &mut store,
        true,
        set("acme_blocks", json!(["rdm:widget/b", "rdm:src/a.rs"])),
    )
    .unwrap();
    assert_eq!(
        read(&store, &widget_path("a")),
        text("acme_weight: 3\nacme_blocks:\n- rdm:widget/b\n- rdm:src/a.rs\n")
    );
}

#[test]
fn a_bare_slug_in_a_reference_field_is_refused() {
    let mut store = store("");
    let value = json!(["rdm:widget/b", "t2", "rdm:nope/x"]);
    let message = violations(run(&mut store, true, set("acme_blocks", value)).unwrap_err());
    assert!(message.contains("/1: "), "{message}");
    assert!(message.contains("t2"), "{message}");
    assert!(message.contains("/2: "), "{message}");
    assert!(!message.contains("/0: "), "{message}");
    assert_nothing_staged(&mut store);
}

#[test]
fn a_field_written_twice_or_beyond_reading_is_refused() {
    for (extra, problem) in [
        ("acme_weight: 1\nacme_weight: 2\n", "more than once"),
        ("acme_blocks: {rdm:widget/b: 1, rdm:widget/b: 2}\n", "twice"),
        ("acme_blocks:\n", "found null"),
    ] {
        let mut store = store("");
        let content = text(extra);
        let outcome = run(&mut store, true, move |host| {
            let refused = host.write_path(&widget_path("a"), content.clone());
            Ok(json!(refused.unwrap_err().to_string()))
        });
        let refused = outcome.unwrap().output.to_string();
        assert!(refused.contains(problem), "{extra:?}: {refused}");
    }
}

const BAD: &str = "acme_weight: soon\nacme_blocks: [t2]\n";

#[test]
fn an_invalid_value_already_on_disk_does_not_block_other_writes() {
    let mut store = store(BAD);
    run(&mut store, true, set("title", json!("B"))).unwrap();
    assert_eq!(
        read(&store, &widget_path("a")),
        text(BAD).replace("title: A", "title: B")
    );
    // The other field is checked on its own change only.
    run(&mut store, true, set("acme_weight", json!(2))).unwrap();
    violations(run(&mut store, true, set("acme_weight", json!("later"))).unwrap_err());
}

#[test]
fn removing_a_contributed_field_is_allowed() {
    let mut store = store(BAD);
    run(&mut store, true, |host| {
        let mut doc = host.get("p", &widget("a"), None)?.unwrap();
        doc.remove_field("acme_weight");
        host.put("p", &widget("a"), &doc)?;
        Ok(Value::Null)
    })
    .unwrap();
    assert_eq!(read(&store, &widget_path("a")), text("acme_blocks: [t2]\n"));
    run(&mut store, true, |host| {
        host.delete("p", &widget("a"))?;
        Ok(Value::Null)
    })
    .unwrap();
}

#[test]
fn relocating_a_document_with_an_invalid_value_is_allowed() {
    let mut store = store(BAD);
    run(&mut store, true, |host| {
        host.relocate("p", &widget("a"), "archive")?;
        Ok(Value::Null)
    })
    .unwrap();
    let archived = RelPath::new("projects/p/archive/widgets/a.md").unwrap();
    assert_eq!(read(&store, &archived), text(BAD));
    // Copied through the store port and then removed, as a roadmap's files
    // are when it is archived.
    run(&mut store, true, move |host| {
        host.write_path(&widget_path("a"), text(BAD))?;
        host.delete_path(&archived)?;
        Ok(Value::Null)
    })
    .unwrap();
    assert_eq!(read(&store, &widget_path("a")), text(BAD));
}

#[test]
fn a_document_moved_to_another_id_keeps_an_invalid_value() {
    let mut store = store(BAD);
    let moved = |to: DocRef, extra: &'static str| {
        move |host: &mut dyn Host| {
            host.delete("p", &widget("a"))?;
            host.put("p", &to, &rdm_kernel::Doc::parse(&text(extra))?)?;
            Ok(Value::Null)
        }
    };
    // Only the value it had moves with it.
    let changed = "acme_weight: later\nacme_blocks: [t2]\n";
    violations(run(&mut store, true, moved(widget("b"), changed)).unwrap_err());
    run(&mut store, true, moved(widget("b"), BAD)).unwrap();
    assert_eq!(read(&store, &widget_path("b")), text(BAD));
    // A new document that nothing was moved to is checked whole.
    violations(
        run(&mut store, true, |host| {
            let doc = rdm_kernel::Doc::parse(&text(BAD))?;
            host.put("p", &widget("c"), &doc)?;
            Ok(Value::Null)
        })
        .unwrap_err(),
    );
}

#[test]
fn a_kind_without_the_field_takes_any_value() {
    let mut store = store("");
    run(&mut store, true, |host| {
        let doc = rdm_kernel::Doc::parse(&text(BAD))?;
        host.put("p", &gadget("g"), &doc)?;
        Ok(Value::Null)
    })
    .unwrap();
}

#[test]
fn a_refused_value_can_be_corrected_in_the_same_call() {
    let mut store = store("");
    run(&mut store, true, |host| {
        let mut doc = host.get("p", &widget("a"), None)?.unwrap();
        doc.set_field("acme_weight", "3 kg")?;
        assert!(host.put("p", &widget("a"), &doc).is_err());
        doc.set_field("acme_weight", &3)?;
        host.put("p", &widget("a"), &doc)?;
        Ok(Value::Null)
    })
    .unwrap();
    assert_eq!(read(&store, &widget_path("a")), text("acme_weight: 3\n"));
}

#[test]
fn without_the_extension_the_value_is_kept_as_written() {
    let extra = "acme_weight:   0x1F  # heavy\nacme_blocks: [t2,\n  \"rdm:widget/b\"]\n";
    let mut store = store(extra);
    let entry = |store: &CountingStore<MemoryStore>, key| {
        let doc = rdm_kernel::Doc::parse(&read(store, &widget_path("a"))).unwrap();
        doc.entry(key).unwrap().to_string()
    };
    let before = [entry(&store, "acme_weight"), entry(&store, "acme_blocks")];
    run(&mut store, false, set("title", json!("B"))).unwrap();
    let after = [entry(&store, "acme_weight"), entry(&store, "acme_blocks")];
    assert_eq!(after, before);
    // And any other value is taken.
    run(&mut store, false, set("acme_weight", json!("soon"))).unwrap();
}

#[test]
fn a_document_is_shown_with_its_contributed_fields() {
    let mut store = store("acme_weight: 2\n");
    store
        .inner
        .write(
            &widget_path("a"),
            text("acme_blocks: [rdm:widget/b, t2]\nacme_weight: 3\nacme_other: 1\n"),
        )
        .unwrap();
    store
        .inner
        .write(&widget_path("b"), text("acme_other: 1\n"))
        .unwrap();
    store.inner.commit().unwrap();
    let kinds = support::kinds_two();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(acme().boxed())
        .build();
    let mut shown = |op: &str, input: Value| {
        let ports = Ports::new(&mut store, support::context());
        host.call(ports, op, input).unwrap().output
    };
    let get = |id: &str| json!({ "project": "p", "kind": "widget", "id": id });
    let weight =
        |value: Value| json!({ "extension": "acme-dag", "field": "acme_weight", "value": value });

    // In the order the extension declares them, an invalid value with why.
    let a = shown("doc.get", get("a"));
    let blocks = &a["contributed"][0];
    assert_eq!(blocks["field"], "acme_blocks");
    assert_eq!(blocks["value"], json!(["rdm:widget/b", "t2"]));
    assert_eq!(blocks["problems"][0]["pointer"], "/1");
    assert_eq!(a["contributed"][1], weight(json!(3)));
    assert_eq!(a["contributed"].as_array().unwrap().len(), 2);

    // None: no key.
    assert_eq!(shown("doc.get", get("b")).get("contributed"), None);
    let listed = shown("doc.list", json!({ "project": "p" }));
    assert_eq!(listed[0]["contributed"], a["contributed"]);
    assert_eq!(listed[1].get("contributed"), None);

    // At a revision, that revision's.
    let mut at = get("a");
    at["at"] = json!("mem-1");
    assert_eq!(
        shown("doc.get", at)["contributed"],
        json!([weight(json!(2))])
    );
}
