//! `post-write` runs after the flush and `post-commit` after a commit lands;
//! neither can refuse. Their subscribers' failures are reported and undo
//! nothing.

mod support;

use std::sync::{Arc, Mutex};

use rdm_host::{
    CommitInfo, EventDetail, EventName, ExtensionHost, Ports, SubscriberFailure, Verdict,
};
use rdm_kernel::store::MemoryStore;
use rdm_kernel::{Store, VersionedStore};
use serde_json::json;
use support::{CountingStore, ScriptedExtension, failure, refuse, widget, widget_doc, widget_path};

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

/// `alpha.write` puts widget A.
fn alpha() -> ScriptedExtension {
    ScriptedExtension::new("alpha").op("alpha.write", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        Ok(json!(null))
    })
}

#[test]
fn post_write_failure_is_reported_and_leaves_the_changeset() {
    let kinds = support::kinds();
    let subscriber = |name: &str| {
        ScriptedExtension::new(name).subscribe(EventName::PostWrite, &["widget"], EventDetail::Refs)
    };
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(
            subscriber("erroring")
                .on_event(|_, _| Err(failure("could not index it")))
                .boxed(),
        )
        .extension(
            subscriber("panicking")
                .on_event(|_, _| panic!("post-write blew up"))
                .boxed(),
        )
        .extension(
            subscriber("refusing")
                .on_event(|_, _| Ok(refuse("too late to refuse")))
                .boxed(),
        )
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let outcome = host
        .call(ports(&mut store), "alpha.write", json!({}))
        .unwrap();

    let by: Vec<&str> = outcome
        .reports
        .iter()
        .map(|report| report.extension.as_str())
        .collect();
    assert_eq!(by, ["erroring", "panicking", "refusing"]);
    assert!(
        outcome
            .reports
            .iter()
            .all(|report| report.event == EventName::PostWrite)
    );
    assert!(matches!(
        outcome.reports[0].failure,
        SubscriberFailure::Failed(_)
    ));
    assert!(matches!(
        outcome.reports[1].failure,
        SubscriberFailure::Crashed { .. }
    ));
    assert!(matches!(
        outcome.reports[2].failure,
        SubscriberFailure::Refused { .. }
    ));
    assert_eq!(store.commits, 1);
    assert_eq!(store.discards, 0);
    assert_eq!(store.flushes, [vec!["projects/p/widgets/a.md".to_string()]]);
    assert_eq!(
        store.read(&widget_path("a")).unwrap(),
        "---\ntitle: A\n---\n"
    );
}

#[test]
fn post_write_runs_after_the_flush() {
    let kinds = support::kinds();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let record = Arc::clone(&seen);
    let reader = ScriptedExtension::new("reader")
        .subscribe(EventName::PostWrite, &["widget"], EventDetail::Refs)
        .on_event(move |event, host| {
            let mut seen = record.lock().unwrap();
            seen.push(host.head()?);
            let doc = host.get("p", &widget("a"), None)?;
            seen.push(format!(
                "{:?}",
                doc.and_then(|d| d.entry("title").map(str::to_string))
            ));
            seen.push(format!("{:?}", event.operation));
            Ok(Verdict::Accept)
        });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(reader.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());
    let before = store.head_sha().unwrap();

    host.call(ports(&mut store), "alpha.write", json!({}))
        .unwrap();

    let after = store.head_sha().unwrap();
    assert_ne!(before, after);
    assert_eq!(
        *seen.lock().unwrap(),
        [
            after,
            r#"Some("title: A")"#.to_string(),
            r#"Some("alpha.write")"#.to_string(),
        ]
    );
}

#[test]
fn committed_delivers_post_commit_references() {
    let kinds = support::kinds_two();
    let widgets = ScriptedExtension::new("widgets").subscribe(
        EventName::PostCommit,
        &["widget"],
        EventDetail::Full,
    );
    let gadgets = ScriptedExtension::new("gadgets").subscribe(
        EventName::PostCommit,
        &["gadget"],
        EventDetail::Full,
    );
    let (widget_events, gadget_events) = (widgets.events(), gadgets.events());
    let mut host = ExtensionHost::builder(&kinds)
        .extension(widgets.boxed())
        .extension(gadgets.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let failures = host.committed(
        ports(&mut store),
        &CommitInfo {
            id: "c1".to_string(),
            paths: vec![
                "projects/p/widgets/b.md".to_string(),
                "README.md".to_string(),
                "projects/p/widgets/a.md".to_string(),
            ],
        },
    );

    assert!(failures.is_empty(), "{failures:?}");
    assert!(gadget_events.lock().unwrap().is_empty());
    let events = widget_events.lock().unwrap();
    assert_eq!(events.len(), 1);
    let event = &events[0];
    assert_eq!(event.event, EventName::PostCommit);
    assert_eq!(event.commit.as_deref(), Some("c1"));
    assert_eq!(event.operation, None);
    assert_eq!(&event.context, support::context());
    let ids: Vec<&str> = event.changes.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    assert!(event.changes.iter().all(|change| change.delta.is_none()));
    assert_eq!(store.commits, 0);
    assert_eq!(store.discards, 0);
}

#[test]
fn post_commit_failure_is_reported() {
    let kinds = support::kinds();
    let indexer = ScriptedExtension::new("indexer")
        .subscribe(EventName::PostCommit, &["widget"], EventDetail::Refs)
        .on_event(|_, host| {
            // Events read and never write.
            host.put("p", &widget("z"), &widget_doc("Z"))?;
            Ok(Verdict::Accept)
        });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(indexer.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let failures = host.committed(
        ports(&mut store),
        &CommitInfo {
            id: "c1".to_string(),
            paths: vec!["projects/p/widgets/a.md".to_string()],
        },
    );

    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].extension, "indexer");
    assert_eq!(failures[0].event, EventName::PostCommit);
    let SubscriberFailure::Failed(error) = &failures[0].failure else {
        panic!("expected Failed, got {failures:?}");
    };
    assert_eq!(error.code, "host.write-in-event");
    assert!(store.read(&widget_path("z")).is_err());
}
