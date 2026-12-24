//! A failing call over a real filesystem store writes nothing to disk; a
//! `validate` refusal is such a failure, and a `post-write` failure is not.

mod support;

use rdm_host::{Error, EventDetail, EventName, ExtensionHost, Ports};
use rdm_store_fs::FsStore;
use serde_json::json;
use support::{ScriptedExtension, failure, refuse, widget, widget_doc};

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
            workspace: Default::default(),
            context: support::context(),
            edge_cache: None,
            history: None,
            writes_refused: None,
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
            workspace: Default::default(),
            context: support::context(),
            edge_cache: None,
            history: None,
            writes_refused: None,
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

/// `alpha.write` puts widget A.
fn alpha() -> ScriptedExtension {
    ScriptedExtension::new("alpha").op("alpha.write", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        Ok(json!(null))
    })
}

#[test]
fn validate_refusal_leaves_nothing_on_disk() {
    let dir = tempfile::TempDir::new().unwrap();
    let kinds = support::kinds();
    let guard = ScriptedExtension::new("guard")
        .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
        .on_event(|_, _| Ok(refuse("no widgets today")));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(guard.boxed())
        .build();
    let mut store = FsStore::new(dir.path());

    let err = host
        .call(
            Ports {
                store: &mut store,
                workspace: Default::default(),
                context: support::context(),
                edge_cache: None,
                history: None,
                writes_refused: None,
            },
            "alpha.write",
            json!({}),
        )
        .unwrap_err();

    assert!(
        matches!(
            err,
            Error::Refused {
                event: EventName::Validate,
                ..
            }
        ),
        "{err:?}"
    );
    assert!(store.staged_paths().is_empty());
    assert!(!dir.path().join("projects").exists());
}

#[test]
fn post_write_failure_leaves_file_on_disk() {
    let dir = tempfile::TempDir::new().unwrap();
    let kinds = support::kinds();
    let indexer = ScriptedExtension::new("indexer")
        .subscribe(EventName::PostWrite, &["widget"], EventDetail::Refs)
        .on_event(|_, _| Err(failure("index unavailable")));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(indexer.boxed())
        .build();
    let mut store = FsStore::new(dir.path());

    let outcome = host
        .call(
            Ports {
                store: &mut store,
                workspace: Default::default(),
                context: support::context(),
                edge_cache: None,
                history: None,
                writes_refused: None,
            },
            "alpha.write",
            json!({}),
        )
        .unwrap();

    assert_eq!(outcome.reports.len(), 1);
    assert_eq!(outcome.reports[0].extension, "indexer");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("projects/p/widgets/a.md")).unwrap(),
        "---\ntitle: A\n---\n"
    );
}
