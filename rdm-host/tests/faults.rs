//! Transport faults and call deadlines in the dispatcher: an extension
//! whose `take_fault` reports a fault fails its call or its event and is
//! unavailable afterwards, every request carries its own deadline, and a
//! built-in is not judged by the call deadline.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rdm_host::{
    CallOutcome, Error, Event, EventDetail, EventName, Extension, ExtensionError, ExtensionHost,
    Fault, Host, Manifest, Ports, SubscriberFailure, Verdict, Warning,
};
use rdm_kernel::store::MemoryStore;
use serde_json::{Value, json};

use support::{CountingStore, ScriptedExtension, assert_nothing_staged, widget, widget_doc};

/// A scripted extension whose `take_fault` reports the fault its handlers
/// set, once.
struct Faulty {
    inner: ScriptedExtension,
    pending: Arc<Mutex<Option<Fault>>>,
}

impl Faulty {
    fn boxed(inner: ScriptedExtension, pending: &Arc<Mutex<Option<Fault>>>) -> Box<dyn Extension> {
        Box::new(Faulty {
            inner,
            pending: Arc::clone(pending),
        })
    }
}

impl Extension for Faulty {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        self.inner.manifest()
    }

    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        self.inner.call(op, input, host)
    }

    fn event(&mut self, event: &Event, host: &mut dyn Host) -> Result<Verdict, ExtensionError> {
        self.inner.event(event, host)
    }

    fn take_fault(&mut self) -> Option<Fault> {
        self.pending.lock().unwrap().take()
    }
}

fn late() -> Fault {
    Fault::DeadlineExceeded {
        deadline_ms: 300,
        elapsed_ms: 301,
    }
}

fn crashed() -> Fault {
    Fault::Crashed {
        message: "it exited with status 3 before answering".to_string(),
    }
}

/// Extension `flaky`: `flaky.write` writes widget `a` and then reports
/// the fault in `fault` (when one is set); `flaky.read` returns `{}`.
/// It subscribes to `validate` on widgets and accepts.
fn flaky(pending: &Arc<Mutex<Option<Fault>>>, fault: Option<Fault>) -> Box<dyn Extension> {
    let set = Arc::clone(pending);
    let scripted = ScriptedExtension::new("flaky")
        .op("flaky.write", true, move |_, host| {
            host.put("p", &widget("a"), &widget_doc("A"))?;
            *set.lock().unwrap() = fault.clone();
            Ok(json!({}))
        })
        .op("flaky.read", false, |_, _| Ok(json!({})))
        .subscribe(EventName::Validate, &["widget"], EventDetail::Refs);
    Faulty::boxed(scripted, pending)
}

/// Extension `alpha`: `alpha.write` writes widget `b`.
fn alpha() -> ScriptedExtension {
    ScriptedExtension::new("alpha").op("alpha.write", true, |_, host| {
        host.put("p", &widget("b"), &widget_doc("B"))?;
        Ok(json!({}))
    })
}

fn ports(store: &mut CountingStore<MemoryStore>) -> Ports<'_, CountingStore<MemoryStore>> {
    Ports::new(store, support::context())
}

#[test]
fn a_call_that_misses_its_deadline_fails_discards_and_leaves_the_extension_unavailable() {
    let kinds = support::kinds();
    let pending = Arc::new(Mutex::new(None));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(flaky(&pending, Some(late())))
        .extension(alpha().boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let err = host
        .call(ports(&mut store), "flaky.write", json!({}))
        .unwrap_err();

    let Error::DeadlineExceeded {
        extension,
        op,
        deadline_ms,
        elapsed_ms,
    } = &err
    else {
        panic!("expected DeadlineExceeded, got {err:?}");
    };
    assert_eq!(
        (extension.as_str(), op.as_str(), *deadline_ms, *elapsed_ms),
        ("flaky", "flaky.write", 300, 301)
    );
    assert_eq!(err.code(), "deadline-exceeded");
    assert_eq!(err.class(), rdm_host::ErrorClass::Internal);
    assert_eq!(
        ExtensionError::from(&err).code,
        "host.deadline-exceeded".to_string()
    );
    assert!(
        err.to_string().contains("every write was discarded"),
        "{err}"
    );
    assert_eq!(store.commits, 0);
    assert_eq!(store.discards, 1);
    assert_nothing_staged(&mut store);

    // A later call into it is refused before anything runs.
    let err = host
        .call(ports(&mut store), "flaky.read", json!({}))
        .unwrap_err();
    assert!(
        matches!(&err, Error::ExtensionUnavailable { extension, op }
            if extension == "flaky" && op == "flaky.read"),
        "{err:?}"
    );
    assert!(err.to_string().contains("crashed or was stopped earlier"));

    // A later event it subscribes to finds it unavailable.
    let err = host
        .call(ports(&mut store), "alpha.write", json!({}))
        .unwrap_err();
    let Error::Refused {
        event, failures, ..
    } = &err
    else {
        panic!("expected Refused, got {err:?}");
    };
    assert_eq!(*event, EventName::Validate);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].extension, "flaky");
    assert!(
        matches!(&failures[0].failure, SubscriberFailure::Unavailable { reason }
            if reason.contains("was stopped")),
        "{:?}",
        failures[0].failure
    );
}

#[test]
fn a_call_whose_extension_crashes_fails_with_extension_crashed() {
    let kinds = support::kinds();
    let pending = Arc::new(Mutex::new(None));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(flaky(&pending, Some(crashed())))
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let err = host
        .call(ports(&mut store), "flaky.write", json!({}))
        .unwrap_err();

    let Error::ExtensionCrashed {
        extension,
        op,
        message,
    } = &err
    else {
        panic!("expected ExtensionCrashed, got {err:?}");
    };
    assert_eq!(
        (extension.as_str(), op.as_str(), message.as_str()),
        (
            "flaky",
            "flaky.write",
            "it exited with status 3 before answering"
        )
    );
    assert_eq!(err.code(), "extension-crashed");
    assert_eq!(err.class(), rdm_host::ErrorClass::Internal);
    assert_eq!(store.commits, 0);
    assert_nothing_staged(&mut store);
    let err = host
        .call(ports(&mut store), "flaky.read", json!({}))
        .unwrap_err();
    assert!(matches!(err, Error::ExtensionUnavailable { .. }), "{err:?}");
}

#[test]
fn a_nested_call_that_faults_after_writing_poisons_the_call() {
    let kinds = support::kinds();
    let pending = Arc::new(Mutex::new(None));
    let caller = ScriptedExtension::new("caller").op("caller.run", true, |_, host| {
        let nested = host.call("flaky.write", json!({}));
        Ok(json!({ "nested_failed": nested.is_err() }))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(flaky(&pending, Some(late())))
        .extension(caller.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let err = host
        .call(ports(&mut store), "caller.run", json!({}))
        .unwrap_err();

    let Error::NestedCallFailed { nested, source, .. } = &err else {
        panic!("expected NestedCallFailed, got {err:?}");
    };
    assert_eq!(nested, "flaky.write");
    assert_eq!(source.code, "host.deadline-exceeded");
    assert_nothing_staged(&mut store);
}

/// A `validate` subscriber, `guard`, that reports `fault` on the first
/// event it handles.
fn faulting_guard(fault: Fault) -> Box<dyn Extension> {
    let pending = Arc::new(Mutex::new(None));
    let set = Arc::clone(&pending);
    let mut fault = Some(fault);
    let scripted = ScriptedExtension::new("guard")
        .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
        .on_event(move |_, _| {
            *set.lock().unwrap() = fault.take();
            Ok(Verdict::Accept)
        });
    Faulty::boxed(scripted, &pending)
}

fn refused_on_validate(
    host: &mut ExtensionHost<'_>,
    store: &mut CountingStore<MemoryStore>,
) -> SubscriberFailure {
    let err = host
        .call(ports(store), "alpha.write", json!({}))
        .unwrap_err();
    let Error::Refused {
        event,
        mut failures,
        ..
    } = err
    else {
        panic!("expected Refused, got {err:?}");
    };
    assert_eq!(event, EventName::Validate);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].extension, "guard");
    failures.remove(0).failure
}

#[test]
fn an_event_that_misses_its_deadline_refuses_and_leaves_the_subscriber_unavailable() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(faulting_guard(late()))
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let failure = refused_on_validate(&mut host, &mut store);
    assert_eq!(
        failure,
        SubscriberFailure::DeadlineExceeded {
            deadline_ms: 300,
            elapsed_ms: 301,
        }
    );
    assert_eq!(store.commits, 0);
    assert_nothing_staged(&mut store);

    let failure = refused_on_validate(&mut host, &mut store);
    assert!(
        matches!(failure, SubscriberFailure::Unavailable { .. }),
        "{failure:?}"
    );
}

#[test]
fn an_event_whose_subscriber_crashes_refuses_as_crashed() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(faulting_guard(crashed()))
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let failure = refused_on_validate(&mut host, &mut store);
    assert_eq!(
        failure,
        SubscriberFailure::Crashed {
            message: "it exited with status 3 before answering".to_string(),
        }
    );
    let failure = refused_on_validate(&mut host, &mut store);
    assert!(
        matches!(failure, SubscriberFailure::Unavailable { .. }),
        "{failure:?}"
    );
}

/// The deadline each request saw, by who saw it.
type Seen = Arc<Mutex<Vec<(&'static str, Option<Instant>)>>>;

#[test]
fn every_request_carries_its_own_deadline() {
    let kinds = support::kinds();
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let (outer_seen, inner_seen, event_seen) =
        (Arc::clone(&seen), Arc::clone(&seen), Arc::clone(&seen));
    let outer = ScriptedExtension::new("outer").op("outer.run", true, move |_, host| {
        outer_seen.lock().unwrap().push(("outer", host.deadline()));
        std::thread::sleep(Duration::from_millis(30));
        host.call("inner.run", json!({}))?;
        outer_seen
            .lock()
            .unwrap()
            .push(("outer-after", host.deadline()));
        host.put("p", &widget("a"), &widget_doc("A"))?;
        Ok(json!({}))
    });
    let inner = ScriptedExtension::new("inner").op("inner.run", false, move |_, host| {
        inner_seen.lock().unwrap().push(("inner", host.deadline()));
        std::thread::sleep(Duration::from_millis(30));
        Ok(json!({}))
    });
    let guard = ScriptedExtension::new("guard")
        .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
        .on_event(move |_, host| {
            event_seen.lock().unwrap().push(("event", host.deadline()));
            Ok(Verdict::Accept)
        });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(outer.boxed())
        .extension(inner.boxed())
        .extension(guard.boxed())
        .call_deadline(Duration::from_secs(60))
        .event_deadline(Duration::from_secs(5))
        .build();
    assert_eq!(host.call_deadline(), Duration::from_secs(60));
    let mut store = CountingStore::new(MemoryStore::new());

    let before = Instant::now();
    let CallOutcome { .. } = host
        .call(ports(&mut store), "outer.run", json!({}))
        .unwrap();
    let after = Instant::now();

    let seen = seen.lock().unwrap();
    let at = |name: &str| {
        seen.iter()
            .find(|(seen, _)| *seen == name)
            .and_then(|(_, at)| *at)
            .unwrap_or_else(|| panic!("no deadline seen by {name}: {seen:?}"))
    };
    let (outer, outer_after, inner, event) =
        (at("outer"), at("outer-after"), at("inner"), at("event"));
    assert!(outer >= before + Duration::from_secs(60), "{outer:?}");
    assert!(outer <= after + Duration::from_secs(60), "{outer:?}");
    assert!(
        outer_after >= outer + Duration::from_millis(30),
        "the caller's deadline moved back by the nested call's time: {outer:?} -> \
         {outer_after:?}"
    );
    assert!(
        outer_after <= outer + (after - before),
        "and by no more than the call took: {outer:?} -> {outer_after:?}"
    );
    assert!(
        inner >= outer + Duration::from_millis(30),
        "the nested call has a fresh deadline"
    );
    assert!(event >= before + Duration::from_secs(5), "{event:?}");
    assert!(event <= after + Duration::from_secs(5), "{event:?}");
}

#[test]
fn a_built_in_is_not_judged_by_the_call_deadline() {
    let kinds = support::kinds();
    let slow = ScriptedExtension::new("slow").op("slow.write", true, |_, host| {
        std::thread::sleep(Duration::from_millis(20));
        host.put("p", &widget("a"), &widget_doc("A"))?;
        Ok(json!({ "done": true }))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(slow.boxed())
        .call_deadline(Duration::from_millis(1))
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let outcome = host
        .call(ports(&mut store), "slow.write", json!({}))
        .unwrap();

    assert_eq!(outcome.output, json!({ "done": true }));
    assert_eq!(store.commits, 1);
}

#[test]
fn a_nested_call_that_crashes_drops_its_subtrees_warnings() {
    let kinds = support::kinds();
    let pending = Arc::new(Mutex::new(None));
    let set = Arc::clone(&pending);
    let flaky = ScriptedExtension::new("flaky").op("flaky.read", false, move |_, host| {
        host.warn(Warning::new("test.warning", "flaky"));
        host.call("leaf.look", json!({}))?;
        *set.lock().unwrap() = Some(crashed());
        Ok(json!({}))
    });
    let leaf = ScriptedExtension::new("leaf").op("leaf.look", false, |_, host| {
        host.warn(Warning::new("test.warning", "leaf"));
        Ok(json!(null))
    });
    let caller = ScriptedExtension::new("caller").op("caller.run", false, |_, host| {
        host.warn(Warning::new("test.warning", "before"));
        // The caller handles the crash; the crashed subtree's warnings go with it.
        let nested = host.call("flaky.read", json!({}));
        assert!(nested.is_err());
        host.warn(Warning::new("test.warning", "after"));
        Ok(json!(null))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Faulty::boxed(flaky, &pending))
        .extension(leaf.boxed())
        .extension(caller.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    let outcome: CallOutcome = host
        .call(ports(&mut store), "caller.run", json!({}))
        .unwrap();

    let messages: Vec<&str> = outcome
        .warnings
        .iter()
        .map(|w| w.message.as_str())
        .collect();
    assert_eq!(messages, ["before", "after"]);
}
