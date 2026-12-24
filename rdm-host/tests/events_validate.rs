//! `validate` is delivered once per successful mutating top-level
//! operation, over its whole changeset, before the flush. A refusal
//! discards every write and returns every refusal to the caller.

mod support;

use std::sync::{Arc, Mutex};

use rdm_host::{
    ChangeAction, Error, EventDetail, EventName, ExtensionHost, Ports, SubscriberFailure, Verdict,
};
use rdm_kernel::Store;
use rdm_kernel::store::{MemoryStore, RelPath};
use serde_json::json;
use support::{
    CountingStore, ScriptedExtension, assert_nothing_staged, gadget, refuse, widget, widget_doc,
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

/// `alpha.write-two` puts widget A and calls `beta.write`.
fn alpha() -> ScriptedExtension {
    ScriptedExtension::new("alpha").op("alpha.write-two", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        host.call("beta.write", json!({}))?;
        Ok(json!(null))
    })
}

/// `beta.write` puts widget B.
fn beta() -> ScriptedExtension {
    ScriptedExtension::new("beta").op("beta.write", true, |_, host| {
        host.put("p", &widget("b"), &widget_doc("B"))?;
        Ok(json!(null))
    })
}

/// A `validate` subscriber on widgets named `name` that refuses with
/// "`name` says no".
fn guard(name: &str) -> ScriptedExtension {
    let message = format!("{name} says no");
    ScriptedExtension::new(name)
        .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
        .on_event(move |_, _| Ok(refuse(&message)))
}

#[test]
fn validate_refusal_discards_every_write_and_returns_every_refusal() {
    let kinds = support::kinds();
    let allow = ScriptedExtension::new("allow").subscribe(
        EventName::Validate,
        &["widget"],
        EventDetail::Refs,
    );
    let allowed = allow.events();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(beta().boxed())
        .extension(guard("guard-one").boxed())
        .extension(guard("guard-two").boxed())
        .extension(allow.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let err = host
        .call(ports(&mut store), "alpha.write-two", json!({}))
        .unwrap_err();

    let Error::Refused {
        op,
        event,
        failures,
    } = &err
    else {
        panic!("expected Refused, got {err:?}");
    };
    assert_eq!(op, "alpha.write-two");
    assert_eq!(*event, EventName::Validate);
    let by: Vec<&str> = failures.iter().map(|f| f.extension.as_str()).collect();
    assert_eq!(by, ["guard-one", "guard-two"]);
    for failure in failures {
        let SubscriberFailure::Refused { reasons } = &failure.failure else {
            panic!("expected a refusal, got {failure:?}");
        };
        assert_eq!(reasons[0].message, format!("{} says no", failure.extension));
        assert_eq!(failure.event, EventName::Validate);
    }
    assert!(err.to_string().contains("guard-one says no"), "{err}");
    assert!(err.to_string().contains("guard-two says no"), "{err}");
    assert_eq!(allowed.lock().unwrap().len(), 1);
    assert_eq!(store.commits, 0);
    assert!(store.read(&widget_path("a")).is_err());
    assert!(store.read(&widget_path("b")).is_err());
    assert_nothing_staged(&mut store);
}

#[test]
fn validate_is_delivered_once_over_the_whole_changeset() {
    let kinds = support::kinds();
    let full = ScriptedExtension::new("full").subscribe(
        EventName::Validate,
        &["widget"],
        EventDetail::Full,
    );
    let refs = ScriptedExtension::new("refs").subscribe(
        EventName::Validate,
        &["widget"],
        EventDetail::Refs,
    );
    let (full_events, refs_events) = (full.events(), refs.events());
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(beta().boxed())
        .extension(full.boxed())
        .extension(refs.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let outcome = host
        .call(ports(&mut store), "alpha.write-two", json!({}))
        .unwrap();

    assert!(outcome.reports.is_empty());
    assert_eq!(store.commits, 1);
    for (events, detail) in [
        (&full_events, EventDetail::Full),
        (&refs_events, EventDetail::Refs),
    ] {
        let events = events.lock().unwrap();
        assert_eq!(events.len(), 1, "{detail:?}");
        let event = &events[0];
        assert_eq!(event.event, EventName::Validate);
        assert_eq!(event.operation.as_deref(), Some("alpha.write-two"));
        assert_eq!(event.commit, None);
        let paths: Vec<&str> = event.changes.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(
            paths,
            ["projects/p/widgets/a.md", "projects/p/widgets/b.md"]
        );
        for change in &event.changes {
            assert_eq!(change.kind, "widget");
            assert_eq!(change.project.as_deref(), Some("p"));
            assert_eq!(change.layout, "active");
            let delta = change.delta.as_ref().unwrap();
            assert_eq!(delta.action, ChangeAction::Created);
            assert_eq!(delta.changed_fields, ["title"]);
            assert_eq!(delta.old, None);
            match detail {
                EventDetail::Full => assert!(delta.new.as_deref().unwrap().contains("title:")),
                EventDetail::Refs => assert_eq!(delta.new, None),
            }
        }
        assert_eq!(event.changes[0].id, "a");
        assert_eq!(event.changes[1].id, "b");
    }
}

#[test]
fn validate_reads_see_the_staged_changeset() {
    let kinds = support::kinds();
    let seen: Arc<Mutex<Option<String>>> = Arc::default();
    let record = Arc::clone(&seen);
    let reader = ScriptedExtension::new("reader")
        .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
        .on_event(move |_, host| {
            let doc = host.get("p", &widget("b"), None)?;
            *record.lock().unwrap() = doc.and_then(|doc| doc.entry("title").map(str::to_string));
            Ok(Verdict::Accept)
        });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(beta().boxed())
        .extension(reader.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    host.call(ports(&mut store), "alpha.write-two", json!({}))
        .unwrap();

    assert_eq!(seen.lock().unwrap().as_deref(), Some("title: B"));
}

/// Subscribers that record their names in `log` as they are delivered
/// `validate`, and refuse.
fn logging_guard(name: &str, log: &Arc<Mutex<Vec<String>>>) -> ScriptedExtension {
    let log = Arc::clone(log);
    let own = name.to_string();
    ScriptedExtension::new(name)
        .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
        .on_event(move |_, _| {
            log.lock().unwrap().push(own.clone());
            Ok(refuse("no"))
        })
}

/// The order `validate` reached the guards in, and the order of the
/// refusals returned.
fn delivery_order(guards: Vec<ScriptedExtension>, log: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    let kinds = support::kinds();
    let mut builder = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(beta().boxed());
    for guard in guards {
        builder = builder.extension(guard.boxed());
    }
    let mut host = builder.build();
    let mut store = CountingStore::new(MemoryStore::new());
    let err = host
        .call(ports(&mut store), "alpha.write-two", json!({}))
        .unwrap_err();
    let Error::Refused { failures, .. } = err else {
        panic!("expected Refused, got {err:?}");
    };
    let refused: Vec<String> = failures.into_iter().map(|f| f.extension).collect();
    let delivered = log.lock().unwrap().clone();
    assert_eq!(delivered, refused);
    delivered
}

#[test]
fn validate_subscribers_run_in_dependency_order_then_name() {
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let guards = vec![
        logging_guard("z-guard", &log).requires("a-guard", "^1"),
        logging_guard("m-guard", &log),
        logging_guard("a-guard", &log),
    ];
    assert_eq!(
        delivery_order(guards, &log),
        ["a-guard", "m-guard", "z-guard"]
    );
}

#[test]
fn validate_dependency_order_wins_over_name() {
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let guards = vec![
        logging_guard("a-guard", &log).requires("z-guard", "^1"),
        logging_guard("m-guard", &log),
        logging_guard("z-guard", &log),
    ];
    assert_eq!(
        delivery_order(guards, &log),
        ["m-guard", "z-guard", "a-guard"]
    );
}

#[test]
fn validate_not_woken_for_other_kinds() {
    let kinds = support::kinds_two();
    let gadgets = ScriptedExtension::new("gadgets")
        .subscribe(EventName::Validate, &["gadget"], EventDetail::Refs)
        .on_event(|_, _| Ok(refuse("no gadgets")));
    let events = gadgets.events();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(beta().boxed())
        .extension(gadgets.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    host.call(ports(&mut store), "alpha.write-two", json!({}))
        .unwrap();

    assert!(events.lock().unwrap().is_empty());
    assert_eq!(store.commits, 1);
}

#[test]
fn validate_is_sent_only_the_subscribed_kinds() {
    let kinds = support::kinds_two();
    let both = ScriptedExtension::new("both").op("both.write", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        host.put("p", &gadget("g"), &widget_doc("G"))?;
        Ok(json!(null))
    });
    let gadgets = ScriptedExtension::new("gadgets").subscribe(
        EventName::Validate,
        &["gadget"],
        EventDetail::Refs,
    );
    let events = gadgets.events();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(both.boxed())
        .extension(gadgets.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    host.call(ports(&mut store), "both.write", json!({}))
        .unwrap();

    let events = events.lock().unwrap();
    assert_eq!(events.len(), 1);
    let kinds: Vec<&str> = events[0].changes.iter().map(|c| c.kind.as_str()).collect();
    assert_eq!(kinds, ["gadget"]);
}

#[test]
fn validate_subscriber_cannot_write() {
    let kinds = support::kinds();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let record = Arc::clone(&seen);
    let writer = ScriptedExtension::new("writer")
        .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
        .on_event(move |_, host| {
            let mut seen = record.lock().unwrap();
            match host.put("p", &widget("c"), &widget_doc("C")) {
                Err(Error::WriteInEvent {
                    event: EventName::Validate,
                }) => seen.push("put refused".to_string()),
                other => seen.push(format!("put {other:?}")),
            }
            match host.write_path(&RelPath::new("notes.txt").unwrap(), "x".to_string()) {
                Err(rdm_kernel::Error::WriteRefused { .. }) => {
                    seen.push("write_path refused".to_string());
                }
                other => seen.push(format!("write_path {other:?}")),
            }
            match host.call("beta.write", json!({})) {
                Err(Error::WriteInEvent {
                    event: EventName::Validate,
                }) => seen.push("mutating call refused".to_string()),
                other => seen.push(format!("mutating call {other:?}")),
            }
            match host.call(
                "doc.get",
                json!({ "project": "p", "kind": "widget", "id": "a" }),
            ) {
                Ok(doc) if doc["id"] == "a" => seen.push("read-only call ran".to_string()),
                other => seen.push(format!("read-only call {other:?}")),
            }
            Ok(Verdict::Accept)
        });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(beta().boxed())
        .extension(writer.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    host.call(ports(&mut store), "alpha.write-two", json!({}))
        .unwrap();

    assert_eq!(
        *seen.lock().unwrap(),
        [
            "put refused",
            "write_path refused",
            "mutating call refused",
            "read-only call ran",
        ]
    );
    assert_eq!(
        store.flushes,
        [vec![
            "projects/p/widgets/a.md".to_string(),
            "projects/p/widgets/b.md".to_string(),
        ]]
    );
}

#[test]
fn a_read_only_operation_is_not_validated() {
    let kinds = support::kinds();
    let reader = ScriptedExtension::new("reader").op("reader.peek", false, |_, _| Ok(json!(1)));
    let guard = guard("guard");
    let events = guard.events();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(reader.boxed())
        .extension(guard.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let outcome = host
        .call(ports(&mut store), "reader.peek", json!({}))
        .unwrap();

    assert_eq!(outcome.output, json!(1));
    assert!(events.lock().unwrap().is_empty());
    assert_eq!(store.commits, 0);
}

#[test]
fn validate_sees_a_relocate_as_a_created_target_and_a_deleted_source() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.archive", true, |_, host| {
        host.relocate("p", &widget("a"), "archive")?;
        Ok(json!(null))
    });
    let watcher = ScriptedExtension::new("watcher").subscribe(
        EventName::Validate,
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

    host.call(ports(&mut store), "alpha.archive", json!({}))
        .unwrap();

    let events = events.lock().unwrap();
    assert_eq!(events.len(), 1);
    let changes = &events[0].changes;
    assert_eq!(changes.len(), 2, "{changes:?}");
    let created = changes
        .iter()
        .find(|change| change.delta.as_ref().unwrap().action == ChangeAction::Created)
        .expect("a Created change");
    assert_eq!(created.path, "projects/p/archive/widgets/a.md");
    assert_eq!(created.id, "a");
    assert_eq!(created.layout, "archive");
    assert_eq!(
        created.delta.as_ref().unwrap().new.as_deref(),
        Some("---\ntitle: A\n---\n")
    );
    let deleted = changes
        .iter()
        .find(|change| change.delta.as_ref().unwrap().action == ChangeAction::Deleted)
        .expect("a Deleted change");
    assert_eq!(deleted.path, "projects/p/widgets/a.md");
    assert_eq!(deleted.id, "a");
    assert_eq!(deleted.layout, "active");
    assert_eq!(
        deleted.delta.as_ref().unwrap().old.as_deref(),
        Some("---\ntitle: A\n---\n")
    );
    assert_eq!(store.commits, 1);
}
