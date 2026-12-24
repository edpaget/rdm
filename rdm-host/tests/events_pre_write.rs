//! `pre-write` is delivered for each document as it is about to be staged,
//! to the subscribers of its kind that are not on the call stack. A refusal
//! is sticky: the write is not staged, later writes fail at once, and the
//! whole operation fails and discards every write.

mod support;

use std::sync::{Arc, Mutex};

use rdm_host::{
    ChangeAction, Error, EventDetail, EventName, ExtensionHost, HostStore, Ports,
    SubscriberFailure, Verdict,
};
use rdm_kernel::Store;
use rdm_kernel::store::MemoryStore;
use serde_json::json;
use support::{
    CountingStore, ScriptedExtension, assert_nothing_staged, refuse, widget, widget_doc,
    widget_path,
};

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

/// A `pre-write` subscriber on widgets that refuses widget `id` (every
/// widget when `None`) and accepts the rest.
fn guard(name: &str, id: Option<&'static str>) -> ScriptedExtension {
    let message = format!("{name} refuses it");
    ScriptedExtension::new(name)
        .subscribe(EventName::PreWrite, &["widget"], EventDetail::Full)
        .on_event(move |event, _| {
            let hit = event
                .changes
                .iter()
                .any(|change| id.is_none_or(|id| change.id == id));
            Ok(if hit {
                refuse(&message)
            } else {
                Verdict::Accept
            })
        })
}

/// `beta.write` puts widget B.
fn beta() -> ScriptedExtension {
    ScriptedExtension::new("beta").op("beta.write", true, |_, host| {
        host.put("p", &widget("b"), &widget_doc("B"))?;
        Ok(json!(null))
    })
}

type Seen = Arc<Mutex<Vec<String>>>;

#[test]
fn pre_write_refusal_discards_every_write_of_the_operation() {
    let kinds = support::kinds();
    let seen: Seen = Arc::default();
    let record = Arc::clone(&seen);
    let alpha = ScriptedExtension::new("alpha").op("alpha.write", true, move |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        // Swallow the refusal and report success: the call still fails.
        let refused = host.put("p", &widget("b"), &widget_doc("B"));
        record.lock().unwrap().push(match refused {
            Err(Error::WriteRefused { path, doc }) => format!("{path} {doc:?}"),
            other => format!("{other:?}"),
        });
        Ok(json!(null))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(guard("guard", Some("b")).boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let err = host
        .call(ports(&mut store), "alpha.write", json!({}))
        .unwrap_err();

    let Error::Refused {
        op,
        event: EventName::PreWrite,
        failures,
    } = &err
    else {
        panic!("expected a pre-write refusal, got {err:?}");
    };
    assert_eq!(op, "alpha.write");
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].extension, "guard");
    assert_eq!(
        *seen.lock().unwrap(),
        [r#"projects/p/widgets/b.md Some("widget/b")"#]
    );
    assert_eq!(store.commits, 0);
    assert!(store.read(&widget_path("a")).is_err());
    assert!(store.read(&widget_path("b")).is_err());
    assert_nothing_staged(&mut store);
}

#[test]
fn pre_write_refusal_through_the_store_port() {
    let kinds = support::kinds();
    let seen: Seen = Arc::default();
    let record = Arc::clone(&seen);
    let alpha = ScriptedExtension::new("alpha").op("alpha.write", true, move |_, host| {
        let mut store = HostStore::new(host);
        store.write(&widget_path("a"), "---\ntitle: A\n---\n".to_string())?;
        let refused = store.write(&widget_path("b"), "---\ntitle: B\n---\n".to_string());
        record.lock().unwrap().push(match refused {
            Err(rdm_kernel::Error::WriteRefused { path, reason }) => format!("{path}: {reason}"),
            other => format!("{other:?}"),
        });
        Ok(json!(null))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(guard("guard", Some("b")).boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let err = host
        .call(ports(&mut store), "alpha.write", json!({}))
        .unwrap_err();

    assert!(
        matches!(
            err,
            Error::Refused {
                event: EventName::PreWrite,
                ..
            }
        ),
        "{err:?}"
    );
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(
        seen[0].starts_with("projects/p/widgets/b.md: extension `guard` on `pre-write`"),
        "{}",
        seen[0]
    );
    assert_eq!(store.commits, 0);
    assert!(store.read(&widget_path("a")).is_err());
    assert_nothing_staged(&mut store);
}

#[test]
fn pre_write_returns_every_refusal() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.write", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        Ok(json!(null))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(guard("guard-one", None).boxed())
        .extension(guard("guard-two", None).boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let err = host
        .call(ports(&mut store), "alpha.write", json!({}))
        .unwrap_err();

    let Error::Refused {
        event: EventName::PreWrite,
        failures,
        ..
    } = err
    else {
        panic!("expected a pre-write refusal, got {err:?}");
    };
    let by: Vec<&str> = failures.iter().map(|f| f.extension.as_str()).collect();
    assert_eq!(by, ["guard-one", "guard-two"]);
    assert!(
        failures
            .iter()
            .all(|f| matches!(f.failure, SubscriberFailure::Refused { .. }))
    );
}

#[test]
fn pre_write_sees_one_document_old_and_new() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha")
        .op("alpha.modify", true, |_, host| {
            host.put("p", &widget("a"), &widget_doc("A2"))?;
            Ok(json!(null))
        })
        .op("alpha.remove", true, |_, host| {
            host.delete("p", &widget("a"))?;
            Ok(json!(null))
        });
    let watcher = ScriptedExtension::new("watcher").subscribe(
        EventName::PreWrite,
        &["widget"],
        EventDetail::Full,
    );
    let events = watcher.events();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(watcher.boxed())
        .build();
    let mut memory = MemoryStore::new();
    memory
        .write(&widget_path("a"), "---\ntitle: A\n---\n".to_string())
        .unwrap();
    memory.commit().unwrap();
    let mut store = CountingStore::new(memory);

    host.call(ports(&mut store), "alpha.modify", json!({}))
        .unwrap();
    host.call(ports(&mut store), "alpha.remove", json!({}))
        .unwrap();

    let events = events.lock().unwrap();
    assert_eq!(events.len(), 2);
    let modify = &events[0];
    assert_eq!(modify.event, EventName::PreWrite);
    assert_eq!(modify.operation.as_deref(), Some("alpha.modify"));
    assert_eq!(modify.changes.len(), 1);
    assert_eq!(modify.changes[0].id, "a");
    let delta = modify.changes[0].delta.as_ref().unwrap();
    assert_eq!(delta.action, ChangeAction::Modified);
    assert_eq!(delta.changed_fields, ["title"]);
    assert!(!delta.body_changed);
    assert_eq!(delta.old.as_deref(), Some("---\ntitle: A\n---\n"));
    assert_eq!(delta.new.as_deref(), Some("---\ntitle: A2\n---\n"));

    let remove = &events[1];
    assert_eq!(remove.changes.len(), 1);
    let delta = remove.changes[0].delta.as_ref().unwrap();
    assert_eq!(delta.action, ChangeAction::Deleted);
    assert_eq!(delta.old.as_deref(), Some("---\ntitle: A2\n---\n"));
    assert_eq!(delta.new, None);
}

#[test]
fn writes_after_a_refusal_fail_without_delivery() {
    let kinds = support::kinds();
    let seen: Seen = Arc::default();
    let record = Arc::clone(&seen);
    let alpha = ScriptedExtension::new("alpha").op("alpha.write", true, move |_, host| {
        let mut seen = record.lock().unwrap();
        let _ = host.put("p", &widget("b"), &widget_doc("B"));
        match host.put("p", &widget("c"), &widget_doc("C")) {
            Err(Error::WriteRefused { doc, .. }) => seen.push(format!("put {doc:?}")),
            other => seen.push(format!("put {other:?}")),
        }
        match host.write_path(&widget_path("d"), "---\ntitle: D\n---\n".to_string()) {
            Err(rdm_kernel::Error::WriteRefused { .. }) => seen.push("write_path".to_string()),
            other => seen.push(format!("write_path {other:?}")),
        }
        Ok(json!(null))
    });
    let guard = guard("guard", Some("b"));
    let events = guard.events();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(guard.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let err = host
        .call(ports(&mut store), "alpha.write", json!({}))
        .unwrap_err();

    assert!(
        matches!(&err, Error::Refused { failures, .. } if failures.len() == 1),
        "{err:?}"
    );
    assert_eq!(
        *seen.lock().unwrap(),
        [r#"put Some("widget/c")"#, "write_path"]
    );
    let delivered: Vec<String> = events
        .lock()
        .unwrap()
        .iter()
        .map(|event| event.changes[0].id.clone())
        .collect();
    assert_eq!(delivered, ["b"]);
    assert_nothing_staged(&mut store);
}

#[test]
fn pre_write_not_delivered_for_own_writes() {
    let kinds = support::kinds();
    let guard = guard("guard", None).op("guard.write", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        Ok(json!(null))
    });
    let events = guard.events();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(guard.boxed())
        .extension(beta().boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    host.call(ports(&mut store), "guard.write", json!({}))
        .unwrap();
    assert!(events.lock().unwrap().is_empty());
    assert!(store.read(&widget_path("a")).is_ok());

    let err = host
        .call(ports(&mut store), "beta.write", json!({}))
        .unwrap_err();
    assert!(
        matches!(
            err,
            Error::Refused {
                event: EventName::PreWrite,
                ..
            }
        ),
        "{err:?}"
    );
    assert_eq!(events.lock().unwrap().len(), 1);
}

#[test]
fn pre_write_not_delivered_while_subscriber_is_on_the_stack() {
    let kinds = support::kinds();
    let guard = guard("guard", None).op("guard.outer", true, |_, host| {
        host.call("beta.write", json!({}))?;
        Ok(json!(null))
    });
    let events = guard.events();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(guard.boxed())
        .extension(beta().boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    host.call(ports(&mut store), "guard.outer", json!({}))
        .unwrap();

    assert!(events.lock().unwrap().is_empty());
    assert!(store.read(&widget_path("b")).is_ok());
}

#[test]
fn validate_is_delivered_for_own_writes() {
    let kinds = support::kinds();
    let guard = ScriptedExtension::new("guard")
        .subscribe(EventName::PreWrite, &["widget"], EventDetail::Refs)
        .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
        .on_event(|event, _| {
            Ok(match event.event {
                EventName::PreWrite => refuse("no"),
                _ => Verdict::Accept,
            })
        })
        .op("guard.write", true, |_, host| {
            host.put("p", &widget("a"), &widget_doc("A"))?;
            Ok(json!(null))
        });
    let events = guard.events();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(guard.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    host.call(ports(&mut store), "guard.write", json!({}))
        .unwrap();

    let events = events.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event, EventName::Validate);
    assert_eq!(events[0].changes[0].id, "a");
}

#[test]
fn a_write_to_no_document_raises_no_event() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.note", true, |_, host| {
        host.write_path(
            &rdm_kernel::store::RelPath::new("notes.txt").unwrap(),
            "x".to_string(),
        )?;
        Ok(json!(null))
    });
    let guard = guard("guard", None);
    let events = guard.events();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(guard.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    host.call(ports(&mut store), "alpha.note", json!({}))
        .unwrap();

    assert!(events.lock().unwrap().is_empty());
    assert_eq!(store.flushes, [vec!["notes.txt".to_string()]]);
}

#[test]
fn relocate_delivers_pre_write_for_both_sides_and_a_refused_delete_stages_nothing() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.archive", true, |_, host| {
        host.relocate("p", &widget("a"), "archive")?;
        Ok(json!(null))
    });
    // Accepts the write at the target, refuses the delete at the source.
    let guard = ScriptedExtension::new("guard")
        .subscribe(EventName::PreWrite, &["widget"], EventDetail::Full)
        .on_event(|event, _| {
            let deletes = event.changes.iter().any(|change| {
                change
                    .delta
                    .as_ref()
                    .is_some_and(|delta| delta.action == ChangeAction::Deleted)
            });
            Ok(if deletes {
                refuse("keep it where it is")
            } else {
                Verdict::Accept
            })
        });
    let events = guard.events();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(guard.boxed())
        .build();
    let mut memory = MemoryStore::new();
    memory
        .write(&widget_path("a"), "---\ntitle: A\n---\n".to_string())
        .unwrap();
    memory.commit().unwrap();
    let mut store = CountingStore::new(memory);

    let err = host
        .call(ports(&mut store), "alpha.archive", json!({}))
        .unwrap_err();

    let Error::Refused {
        op,
        event: EventName::PreWrite,
        failures,
    } = &err
    else {
        panic!("expected a pre-write refusal, got {err:?}");
    };
    assert_eq!(op, "alpha.archive");
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].extension, "guard");
    let delivered: Vec<(String, ChangeAction)> = events
        .lock()
        .unwrap()
        .iter()
        .flat_map(|event| &event.changes)
        .map(|change| (change.path.clone(), change.delta.as_ref().unwrap().action))
        .collect();
    assert_eq!(
        delivered,
        [
            (
                "projects/p/archive/widgets/a.md".to_string(),
                ChangeAction::Created
            ),
            ("projects/p/widgets/a.md".to_string(), ChangeAction::Deleted),
        ]
    );
    assert_eq!(store.commits, 0);
    assert_eq!(
        store.read(&widget_path("a")).unwrap(),
        "---\ntitle: A\n---\n"
    );
    let archived = rdm_kernel::store::RelPath::new("projects/p/archive/widgets/a.md").unwrap();
    assert!(store.read(&archived).is_err());
    assert_nothing_staged(&mut store);
}
