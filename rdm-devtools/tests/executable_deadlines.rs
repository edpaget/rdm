//! A child that exceeds a call's deadline is killed and the call fails with
//! a deadline error; so is a subscriber that misses an event's deadline,
//! and a child that never answers `initialize` is refused at registration.
//! The time a nested call takes is not its caller's: a caller whose
//! nested call outlasts it is not stopped, and a subscriber is not blamed.
//! Only while it fills a slot of a page is an extension held to a deadline
//! that nothing moves.

mod support;

use std::time::{Duration, Instant};

use rdm_devtools::ext_fixture::{NestedCall, Scenario, ScenarioExtension, SlotDoes, SlotScenario};
use rdm_host::{
    Error, EventDetail, EventName, ExecutableExtension, Extension, ExtensionHost, FailureKind,
    Fragment, FragmentContent, HttpMounts, ManifestCache, Ports, RefusalReason, SlotQuery,
    SubscriberFailure,
};
use serde_json::json;

use support::ext::{
    CountingStore, Helper, context, fixture_copy, gone, kinds, scenario, starts, store, widgets,
};

const DEADLINE: Duration = Duration::from_millis(300);
const BOUND: Duration = Duration::from_secs(10);

#[test]
fn a_call_past_its_deadline_kills_the_child_and_fails() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let exe = fixture_copy(dir.path(), "fx", &scenario("fx", &log));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(ExecutableExtension::new(&exe)))
        .call_deadline(DEADLINE)
        .build();
    let mut store = CountingStore::new(store());
    let [pid] = starts(&log)[..] else {
        panic!("the child started once, to read its manifest");
    };
    assert!(!gone(pid));

    let before = Instant::now();
    let err = host
        .call(
            Ports::new(&mut store, context()),
            "fx.sleep",
            json!({ "ms": 20000, "write": "late" }),
        )
        .unwrap_err();
    let took = before.elapsed();

    let Error::DeadlineExceeded {
        extension,
        op,
        deadline_ms,
        elapsed_ms,
    } = &err
    else {
        panic!("expected DeadlineExceeded, got {err:?}");
    };
    assert_eq!((extension.as_str(), op.as_str()), ("fx", "fx.sleep"));
    assert_eq!(*deadline_ms, 300);
    assert!(*elapsed_ms >= 300, "{elapsed_ms}");
    assert!(took < BOUND, "the call returned after {took:?}");
    assert!(gone(pid), "the child was killed and reaped");
    assert_eq!(store.commits, 0);
    store.assert_nothing_staged();

    let err = host
        .call(
            Ports::new(&mut store, context()),
            "fx.echo",
            json!({ "text": "again" }),
        )
        .unwrap_err();
    assert!(
        matches!(&err, Error::ExtensionUnavailable { extension, .. } if extension == "fx"),
        "{err:?}"
    );
    assert_eq!(starts(&log).len(), 1, "it is not started again");
}

#[test]
fn a_subscriber_past_its_event_deadline_is_killed_and_refuses() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let guard = Scenario {
        subscriptions: vec![widgets(EventName::Validate, EventDetail::Refs)],
        event_sleep_ms: 20000,
        ..scenario("fx", &log)
    };
    let exe = fixture_copy(dir.path(), "fx", &guard);
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(ExecutableExtension::new(&exe)))
        .extension(Box::new(ScenarioExtension::new(Scenario::new("other"))))
        .event_deadline(DEADLINE)
        .build();
    let mut store = CountingStore::new(store());
    let [pid] = starts(&log)[..] else {
        panic!("the child started once");
    };

    let before = Instant::now();
    let err = host
        .call(
            Ports::new(&mut store, context()),
            "other.write",
            json!({ "action": "put", "id": "n", "title": "New" }),
        )
        .unwrap_err();

    assert!(before.elapsed() < BOUND);
    let Error::Refused {
        event, failures, ..
    } = &err
    else {
        panic!("expected Refused, got {err:?}");
    };
    assert_eq!(*event, EventName::Validate);
    assert_eq!(failures.len(), 1);
    assert!(
        matches!(
            failures[0].failure,
            SubscriberFailure::DeadlineExceeded {
                deadline_ms: 300,
                ..
            }
        ),
        "{:?}",
        failures[0]
    );
    assert!(gone(pid));
    assert_eq!(store.commits, 0);
    store.assert_nothing_staged();
}

#[test]
fn a_child_that_never_answers_initialize_is_refused_and_the_rest_register() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let hung = Scenario {
        hang_initialize: true,
        ..scenario("fx", &log)
    };
    let exe = fixture_copy(dir.path(), "fx", &hung);

    let before = Instant::now();
    let host = ExtensionHost::builder(&kinds)
        .extension(Box::new(
            ExecutableExtension::new(&exe)
                .with_cache(ManifestCache::new(dir.path().join("cache")))
                .startup_deadline(DEADLINE),
        ))
        .extension(Box::new(Helper))
        .build();

    assert!(before.elapsed() < BOUND);
    let refusals = host.refusals();
    assert_eq!(refusals.len(), 1, "{refusals:?}");
    let RefusalReason::ManifestFailed(error) = &refusals[0].reason else {
        panic!("expected ManifestFailed, got {:?}", refusals[0]);
    };
    assert_eq!(error.code, "host.initialize-failed");
    assert!(
        host.operation("helper.call").is_some(),
        "the others register"
    );
    let [pid] = starts(&log)[..] else {
        panic!("the child started once");
    };
    assert!(gone(pid), "the hung child was killed");
    assert!(
        !dir.path().join("cache").exists()
            || std::fs::read_dir(dir.path().join("cache"))
                .unwrap()
                .next()
                .is_none(),
        "a failure is not cached"
    );
}

#[test]
fn a_nested_call_longer_than_the_caller_has_left_does_not_stop_the_caller() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let exe = fixture_copy(dir.path(), "fx", &scenario("fx", &log));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(ExecutableExtension::new(&exe)))
        .extension(Box::new(ScenarioExtension::new(Scenario::new("other"))))
        .call_deadline(DEADLINE)
        .build();
    let mut store = CountingStore::new(store());
    let [pid] = starts(&log)[..] else {
        panic!("the child started once");
    };

    // The built-in callee's own deadline is advisory, so it runs three
    // times the caller's whole deadline; the caller's clock is stopped
    // meanwhile.
    let callee_ms = 3 * u64::try_from(DEADLINE.as_millis()).unwrap();
    let before = Instant::now();
    let outcome = host
        .call(
            Ports::new(&mut store, context()),
            "fx.nested",
            json!({ "op": "other.wait", "input": { "ms": callee_ms } }),
        )
        .unwrap();
    assert!(before.elapsed() >= 3 * DEADLINE);
    assert_eq!(outcome.output, json!({ "ok": {} }));
    assert!(!gone(pid), "the caller was not stopped");

    let again = host
        .call(
            Ports::new(&mut store, context()),
            "fx.echo",
            json!({ "text": "again" }),
        )
        .unwrap();
    assert_eq!(again.output["text"], "again");
    assert_eq!(starts(&log), vec![pid], "the same child answers");
}

#[test]
fn a_subscriber_is_not_blamed_for_the_nested_calls_it_makes() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let callee_ms = 3 * u64::try_from(DEADLINE.as_millis()).unwrap();
    let guard = Scenario {
        subscriptions: vec![widgets(EventName::Validate, EventDetail::Refs)],
        event_calls: vec![NestedCall {
            op: "other.wait".to_string(),
            input: json!({ "ms": callee_ms }),
        }],
        ..scenario("fx", &log)
    };
    let exe = fixture_copy(dir.path(), "fx", &guard);
    let transports: [(&str, Box<dyn Extension>); 2] = [
        ("built-in", Box::new(ScenarioExtension::new(guard.clone()))),
        ("executable", Box::new(ExecutableExtension::new(&exe))),
    ];
    for (transport, fixture) in transports {
        let mut host = ExtensionHost::builder(&kinds)
            .extension(fixture)
            .extension(Box::new(ScenarioExtension::new(Scenario::new("other"))))
            .event_deadline(DEADLINE)
            .build();
        let mut store = CountingStore::new(store());

        let before = Instant::now();
        let outcome = host.call(
            Ports::new(&mut store, context()),
            "other.write",
            json!({ "action": "put", "id": "n", "title": "New" }),
        );

        assert!(before.elapsed() >= 3 * DEADLINE, "{transport}");
        assert!(outcome.is_ok(), "{transport}: {outcome:?}");
        assert_eq!(store.commits, 1, "{transport}");
        let calls = host
            .call(
                Ports::new(&mut store, context()),
                "fx.event-calls",
                json!({}),
            )
            .unwrap();
        assert_eq!(
            calls.output,
            json!([{ "event": "validate", "op": "other.wait", "ok": {} }]),
            "{transport}"
        );
    }
}

/// A host over the fixture `fx` that fills `slots`, its start log at `log`,
/// and the built-ins `asker` and `other`, giving a fragment [`DEADLINE`].
fn filling<'k>(
    kinds: &'k rdm_kernel::KindRegistry,
    dir: &std::path::Path,
    slots: &[(&str, SlotDoes)],
) -> ExtensionHost<'k> {
    let slots = slots.iter();
    let fx = Scenario {
        slots: slots
            .map(|(slot, does)| SlotScenario::new(*slot, does.clone()))
            .collect(),
        ..scenario("fx", &dir.join("log"))
    };
    let exe = fixture_copy(dir, "fx", &fx);
    let host = ExtensionHost::builder(kinds)
        .http(HttpMounts::new(
            "/x",
            "/projects/{project}/docs/{kind}/{id}",
        ))
        .extension(Box::new(
            ExecutableExtension::new(&exe).with_cache(ManifestCache::new(dir.join("cache"))),
        ))
        .extension(Box::new(ScenarioExtension::new(Scenario::new("asker"))))
        .extension(Box::new(ScenarioExtension::new(Scenario::new("other"))))
        .fragment_deadline(DEADLINE)
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// Why `fx` did not fill `slot` of `host`.
fn unfilled(host: &mut ExtensionHost<'_>, slot: &str) -> (FailureKind, String) {
    let mut store = CountingStore::new(store());
    let outcome = host
        .call(
            Ports::new(&mut store, context()),
            "asker.fragments",
            json!(SlotQuery::new(slot)),
        )
        .unwrap();
    let mut found: Vec<Fragment> = serde_json::from_value(outcome.output).unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    match found.remove(0).content {
        FragmentContent::Failed(failure) => (failure.kind, failure.message),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_fragment_past_its_deadline_kills_the_child_and_the_page_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let slots = [
        ("task.aside", SlotDoes::Sleep(20000)),
        ("nav", SlotDoes::Html("nav".to_string())),
    ];
    let mut host = filling(&kinds, dir.path(), &slots);
    let [pid] = starts(&log)[..] else {
        panic!("the child started once, to read its manifest");
    };

    let before = Instant::now();
    let (kind, message) = unfilled(&mut host, "task.aside");
    assert!(before.elapsed() < BOUND);
    assert_eq!(kind, FailureKind::Deadline, "{message}");
    assert!(gone(pid), "the child was killed and reaped");

    // One slow extension costs a page one deadline, however many slots it
    // fills.
    let (kind, message) = unfilled(&mut host, "nav");
    assert_eq!(kind, FailureKind::Unavailable, "{message}");
    assert_eq!(starts(&log).len(), 1, "it is not started again");

    // The next request's host starts it.
    unfilled(&mut filling(&kinds, dir.path(), &slots), "task.aside");
    assert_eq!(starts(&log).len(), 2);
}

/// The counterpart of
/// `a_nested_call_longer_than_the_caller_has_left_does_not_stop_the_caller`:
/// the page waits for the call as well.
#[test]
fn a_nested_call_does_not_move_a_fragment_s_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let callee_ms = 3 * u64::try_from(DEADLINE.as_millis()).unwrap();
    let calls = SlotDoes::Calls(NestedCall {
        op: "other.wait".to_string(),
        input: json!({ "ms": callee_ms }),
    });
    let mut host = filling(&kinds, dir.path(), &[("task.aside", calls)]);
    let [pid] = starts(&log)[..] else {
        panic!("the child started once, to read its manifest");
    };

    let (kind, message) = unfilled(&mut host, "task.aside");
    assert_eq!(kind, FailureKind::Deadline, "{message}");
    assert!(gone(pid), "the caller was stopped");
}
