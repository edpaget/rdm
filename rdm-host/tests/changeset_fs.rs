//! A failing call over a real filesystem store writes nothing to disk.

mod support;

use rdm_host::{ExtensionHost, Ports};
use rdm_store_fs::FsStore;
use serde_json::json;
use support::{ScriptedExtension, failure, widget, widget_doc};

#[test]
fn a_failing_call_writes_no_file() {
    let dir = tempfile::TempDir::new().unwrap();
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.write-two", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        host.call("beta.write", json!({}))?;
        Err(failure("alpha gave up"))
    });
    let beta = ScriptedExtension::new("beta").op("beta.write", true, |_, host| {
        host.put("p", &widget("b"), &widget_doc("B"))?;
        Ok(json!(null))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .build();
    let mut store = FsStore::new(dir.path());

    host.call(
        Ports {
            store: &mut store,
            source: None,
        },
        "alpha.write-two",
        json!({}),
    )
    .unwrap_err();

    assert!(store.staged_paths().is_empty());
    assert!(!dir.path().join("projects").exists());
}

#[test]
fn a_succeeding_call_writes_its_files() {
    let dir = tempfile::TempDir::new().unwrap();
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.write", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        Ok(json!(null))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .build();
    let mut store = FsStore::new(dir.path());

    host.call(
        Ports {
            store: &mut store,
            source: None,
        },
        "alpha.write",
        json!({}),
    )
    .unwrap();

    assert_eq!(
        std::fs::read_to_string(dir.path().join("projects/p/widgets/a.md")).unwrap(),
        "---\ntitle: A\n---\n"
    );
}
