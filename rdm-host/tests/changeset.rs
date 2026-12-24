//! One top-level operation is one changeset: every write any extension
//! makes during it lands in one flush, and any failure discards them all.

mod support;

use rdm_host::{Error, ExtensionHost, Ports};
use rdm_kernel::store::MemoryStore;
use rdm_kernel::{Store, VersionedStore};
use serde_json::json;
use support::{CountingStore, ScriptedExtension, failure, widget, widget_doc, widget_path};

fn ports(store: &mut CountingStore<MemoryStore>) -> Ports<'_, CountingStore<MemoryStore>> {
    Ports {
        store,
        workspace: Default::default(),
        context: support::context(),
        edge_cache: None,
        history: None,
        writes_refused: None,
    }
}

/// `beta.write` puts widget B and succeeds.
fn beta() -> ScriptedExtension {
    ScriptedExtension::new("beta").op("beta.write", true, |_, host| {
        host.put("p", &widget("b"), &widget_doc("B"))?;
        Ok(json!({ "wrote": "b" }))
    })
}

/// Asserts nothing is staged in `store`'s memory store: committing it
/// flushes nothing, so its head does not move.
fn assert_nothing_staged(store: &mut CountingStore<MemoryStore>) {
    let head = store.inner.head_sha().unwrap();
    store.inner.commit().unwrap();
    assert_eq!(
        store.inner.head_sha().unwrap(),
        head,
        "something was staged"
    );
}

#[test]
fn nested_writes_land_in_one_flush() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.write-two", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        host.call("beta.write", json!({}))?;
        Ok(json!({ "wrote": ["a", "b"] }))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta().boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    host.call(ports(&mut store), "alpha.write-two", json!({}))
        .unwrap();

    assert_eq!(store.commits, 1);
    assert_eq!(
        store.flushes,
        [vec![
            "projects/p/widgets/a.md".to_string(),
            "projects/p/widgets/b.md".to_string(),
        ]]
    );
    assert!(store.read(&widget_path("a")).is_ok());
    assert!(store.read(&widget_path("b")).is_ok());
}

#[test]
fn failure_after_nested_write_discards_everything() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.write-two", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        host.call("beta.write", json!({}))?;
        Err(failure("alpha gave up"))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta().boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let err = host
        .call(ports(&mut store), "alpha.write-two", json!({}))
        .unwrap_err();

    assert!(matches!(err, Error::Extension { .. }), "{err}");
    assert_eq!(store.commits, 0);
    assert!(store.read(&widget_path("a")).is_err());
    assert!(store.read(&widget_path("b")).is_err());
    assert_nothing_staged(&mut store);
}

#[test]
fn invalid_output_discards() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op_with(
        rdm_host::OperationSpec {
            name: "alpha.write".to_string(),
            summary: "write".to_string(),
            input: json!({ "type": "object" }),
            output: json!({ "type": "string" }),
            mutates: true,
            hints: rdm_host::AdapterHints::default(),
            renders: Vec::new(),
            view: false,
        },
        |_, host| {
            host.put("p", &widget("a"), &widget_doc("A"))?;
            Ok(json!(3))
        },
    );
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let err = host
        .call(ports(&mut store), "alpha.write", json!({}))
        .unwrap_err();

    assert!(matches!(err, Error::InvalidOutput { .. }), "{err}");
    assert_eq!(store.commits, 0);
    assert!(store.read(&widget_path("a")).is_err());
    assert_nothing_staged(&mut store);
}

#[test]
fn read_only_operation_that_writes_is_refused_and_discarded() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.peek", false, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        Ok(json!(null))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let err = host
        .call(ports(&mut store), "alpha.peek", json!({}))
        .unwrap_err();

    let Error::ReadOnlyOperationWrote { op, paths } = &err else {
        panic!("expected ReadOnlyOperationWrote, got {err}");
    };
    assert_eq!(op, "alpha.peek");
    assert_eq!(paths, &["projects/p/widgets/a.md".to_string()]);
    assert_eq!(store.commits, 0);
    assert_nothing_staged(&mut store);
}

#[test]
fn a_read_only_operation_that_writes_nothing_is_not_committed() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.peek", false, |_, _| Ok(json!(1)));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());
    host.call(ports(&mut store), "alpha.peek", json!({}))
        .unwrap();
    assert_eq!(store.commits, 0);
}

#[test]
fn nested_failure_after_write_poisons_top_level() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.swallow", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        // The nested call fails after writing; alpha ignores the failure.
        let _ = host.call("beta.write-then-fail", json!({}));
        Ok(json!("carried on"))
    });
    let beta = ScriptedExtension::new("beta").op("beta.write-then-fail", true, |_, host| {
        host.put("p", &widget("b"), &widget_doc("B"))?;
        Err(failure("beta broke"))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let err = host
        .call(ports(&mut store), "alpha.swallow", json!({}))
        .unwrap_err();

    let Error::NestedCallFailed { op, nested, source } = &err else {
        panic!("expected NestedCallFailed, got {err}");
    };
    assert_eq!(op, "alpha.swallow");
    assert_eq!(nested, "beta.write-then-fail");
    assert_eq!(source.code, "test.failure");
    assert_eq!(store.commits, 0);
    assert!(store.read(&widget_path("a")).is_err());
    assert!(store.read(&widget_path("b")).is_err());
    assert_nothing_staged(&mut store);
}

#[test]
fn refused_nested_call_does_not_poison() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.probe", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        // An optional operation that is not registered, and one called
        // with input its schema refuses: both are refused before running.
        assert!(matches!(
            host.call("gamma.optional", json!({})),
            Err(Error::UnknownOperation { .. })
        ));
        assert!(matches!(
            host.call("beta.write", json!("not an object")),
            Err(Error::InvalidInput { .. })
        ));
        Ok(json!("probed"))
    });
    let beta = ScriptedExtension::new("beta").op_with(
        rdm_host::OperationSpec {
            name: "beta.write".to_string(),
            summary: "write".to_string(),
            input: json!({ "type": "object" }),
            output: json!({}),
            mutates: true,
            hints: rdm_host::AdapterHints::default(),
            renders: Vec::new(),
            view: false,
        },
        |_, _| Ok(json!(null)),
    );
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let out = host
        .call(ports(&mut store), "alpha.probe", json!({}))
        .unwrap()
        .output;

    assert_eq!(out, json!("probed"));
    assert_eq!(store.commits, 1);
    assert!(store.read(&widget_path("a")).is_ok());
}

#[test]
fn a_nested_failure_that_wrote_nothing_does_not_poison() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.tolerate", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        let _ = host.call("beta.fail", json!({}));
        Ok(json!("tolerated"))
    });
    let beta = ScriptedExtension::new("beta").op("beta.fail", true, |_, _| Err(failure("no")));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    host.call(ports(&mut store), "alpha.tolerate", json!({}))
        .unwrap();
    assert_eq!(store.commits, 1);
}

#[test]
fn relocate_and_delete_are_one_changeset() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.archive", true, |_, host| {
        host.relocate("p", &widget("a"), "archive")?;
        host.delete("p", &widget("b"))?;
        Ok(json!(null))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .build();
    let mut memory = MemoryStore::new();
    memory
        .write(
            &widget_path("a"),
            "---\ntitle: A\n---\n\nKept.\n".to_string(),
        )
        .unwrap();
    memory
        .write(&widget_path("b"), "---\ntitle: B\n---\n".to_string())
        .unwrap();
    memory.commit().unwrap();
    let mut store = CountingStore::new(memory);

    host.call(ports(&mut store), "alpha.archive", json!({}))
        .unwrap();

    assert_eq!(store.commits, 1);
    assert_eq!(
        store.flushes,
        [vec![
            "projects/p/archive/widgets/a.md".to_string(),
            "projects/p/widgets/a.md".to_string(),
            "projects/p/widgets/b.md".to_string(),
        ]]
    );
    let archived = rdm_kernel::store::RelPath::new("projects/p/archive/widgets/a.md").unwrap();
    assert_eq!(
        store.read(&archived).unwrap(),
        "---\ntitle: A\n---\n\nKept.\n"
    );
    assert!(!store.exists(&widget_path("a")));
    assert!(!store.exists(&widget_path("b")));
}

#[test]
fn a_failed_relocate_leaves_nothing_staged() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.archive", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        host.relocate("p", &widget("missing"), "archive")?;
        Ok(json!(null))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let err = host
        .call(ports(&mut store), "alpha.archive", json!({}))
        .unwrap_err();
    let Error::Extension { error, .. } = &err else {
        panic!("expected Extension, got {err}");
    };
    assert_eq!(error.code, "host.document-not-found");
    assert_eq!(store.commits, 0);
    assert_nothing_staged(&mut store);
}
