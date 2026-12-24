//! A refusing subscriber that crashes, misses its deadline, errors, is
//! unavailable or handles no events refuses the write. A crashed extension
//! stays unavailable for the host's life.

mod support;

use std::time::Duration;

use rdm_host::{
    Error, EventDetail, EventName, Extension, ExtensionError, ExtensionHost, Host, Manifest, Ports,
    SubscriberFailure, Verdict,
};
use rdm_kernel::Store;
use rdm_kernel::store::MemoryStore;
use serde_json::{Value, json};
use support::{
    CountingStore, ScriptedExtension, assert_nothing_staged, failure, widget, widget_doc,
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

/// `alpha.write` puts widget A.
fn alpha() -> ScriptedExtension {
    ScriptedExtension::new("alpha").op("alpha.write", true, |_, host| {
        host.put("p", &widget("a"), &widget_doc("A"))?;
        Ok(json!(null))
    })
}

/// A subscriber `guard` to `event` on widgets, answering with `handler`,
/// and offering `guard.ping`.
fn guard(
    event: EventName,
    handler: impl FnMut(&rdm_host::Event, &mut dyn Host) -> Result<Verdict, ExtensionError>
    + Send
    + 'static,
) -> ScriptedExtension {
    ScriptedExtension::new("guard")
        .subscribe(event, &["widget"], EventDetail::Refs)
        .on_event(handler)
        .op("guard.ping", false, |_, _| Ok(json!("pong")))
}

/// Calls `alpha.write` on a fresh store and returns the one subscriber
/// failure it was refused with on `event`, after checking nothing was
/// written.
fn refused_with(host: &mut ExtensionHost<'_>, event: EventName) -> SubscriberFailure {
    let mut store = CountingStore::new(MemoryStore::new());
    let err = host
        .call(ports(&mut store), "alpha.write", json!({}))
        .unwrap_err();
    let Error::Refused {
        event: refused_on,
        mut failures,
        ..
    } = err
    else {
        panic!("expected Refused, got {err:?}");
    };
    assert_eq!(refused_on, event);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].extension, "guard");
    assert_eq!(store.commits, 0);
    assert!(store.read(&widget_path("a")).is_err());
    assert_nothing_staged(&mut store);
    failures.remove(0).failure
}

fn host_with<'k>(
    kinds: &'k rdm_kernel::KindRegistry,
    guard: ScriptedExtension,
) -> ExtensionHost<'k> {
    ExtensionHost::builder(kinds)
        .extension(alpha().boxed())
        .extension(guard.boxed())
        .build()
}

#[test]
fn panicking_validate_subscriber_refuses() {
    let kinds = support::kinds();
    let mut host = host_with(
        &kinds,
        guard(EventName::Validate, |_, _| panic!("guard blew up")),
    );
    let failure = refused_with(&mut host, EventName::Validate);
    let SubscriberFailure::Crashed { message } = failure else {
        panic!("expected Crashed, got {failure:?}");
    };
    assert!(message.contains("guard blew up"), "{message}");
}

#[test]
fn panicking_pre_write_subscriber_refuses() {
    let kinds = support::kinds();
    let mut host = host_with(
        &kinds,
        guard(EventName::PreWrite, |_, _| {
            panic!("{}", String::from("guard blew up on pre-write"))
        }),
    );
    let failure = refused_with(&mut host, EventName::PreWrite);
    let SubscriberFailure::Crashed { message } = failure else {
        panic!("expected Crashed, got {failure:?}");
    };
    assert_eq!(message, "guard blew up on pre-write");
}

/// A subscriber to `event` that answers after 200 ms, on a host with a
/// 20 ms deadline, refuses on `event`.
fn late_subscriber_refuses(event: EventName) {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(
            guard(event, |_, _| {
                std::thread::sleep(Duration::from_millis(200));
                Ok(Verdict::Accept)
            })
            .boxed(),
        )
        .event_deadline(Duration::from_millis(20))
        .build();
    let failure = refused_with(&mut host, event);
    let SubscriberFailure::DeadlineExceeded {
        deadline_ms,
        elapsed_ms,
    } = failure
    else {
        panic!("expected DeadlineExceeded, got {failure:?}");
    };
    assert_eq!(deadline_ms, 20);
    assert!(elapsed_ms >= 200, "{elapsed_ms}");
}

#[test]
fn late_validate_subscriber_refuses() {
    late_subscriber_refuses(EventName::Validate);
}

#[test]
fn late_pre_write_subscriber_refuses() {
    late_subscriber_refuses(EventName::PreWrite);
}

#[test]
fn prompt_subscriber_within_deadline_accepts() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(guard(EventName::Validate, |_, _| Ok(Verdict::Accept)).boxed())
        .event_deadline(Duration::from_secs(30))
        .build();
    assert_eq!(host.event_deadline(), Duration::from_secs(30));
    let mut store = CountingStore::new(MemoryStore::new());

    host.call(ports(&mut store), "alpha.write", json!({}))
        .unwrap();

    assert_eq!(store.commits, 1);
}

#[test]
fn crashed_subscriber_is_unavailable_afterwards() {
    for event in [EventName::PreWrite, EventName::Validate] {
        let kinds = support::kinds();
        let mut host = host_with(&kinds, guard(event, |_, _| panic!("guard blew up")));

        let first = refused_with(&mut host, event);
        assert!(
            matches!(first, SubscriberFailure::Crashed { .. }),
            "{event}: {first:?}"
        );

        // Fail closed: the crashed subscriber still refuses, unasked.
        let second = refused_with(&mut host, event);
        let SubscriberFailure::Unavailable { reason } = second else {
            panic!("{event}: expected Unavailable, got {second:?}");
        };
        assert!(reason.contains("guard blew up"), "{reason}");

        let mut store = CountingStore::new(MemoryStore::new());
        let err = host
            .call(ports(&mut store), "guard.ping", json!({}))
            .unwrap_err();
        let Error::ExtensionUnavailable { extension, op } = err else {
            panic!("{event}: expected ExtensionUnavailable, got {err:?}");
        };
        assert_eq!((extension.as_str(), op.as_str()), ("guard", "guard.ping"));
    }
}

#[test]
fn a_callee_left_mid_call_by_a_crash_is_unavailable_too() {
    let kinds = support::kinds();
    let helper =
        ScriptedExtension::new("helper").op("helper.peek", false, |_, _| panic!("helper blew up"));
    let guard = guard(EventName::Validate, |_, host| {
        host.call("helper.peek", json!({}))?;
        Ok(Verdict::Accept)
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(helper.boxed())
        .extension(guard.boxed())
        .build();

    let failure = refused_with(&mut host, EventName::Validate);
    assert!(
        matches!(&failure, SubscriberFailure::Crashed { message } if message == "helper blew up"),
        "{failure:?}"
    );

    let mut store = CountingStore::new(MemoryStore::new());
    let err = host
        .call(ports(&mut store), "helper.peek", json!({}))
        .unwrap_err();
    assert!(
        matches!(&err, Error::ExtensionUnavailable { extension, .. } if extension == "helper"),
        "{err:?}"
    );
    // The crashed guard still refuses later writes, as unavailable.
    let failure = refused_with(&mut host, EventName::Validate);
    assert!(
        matches!(failure, SubscriberFailure::Unavailable { .. }),
        "{failure:?}"
    );
}

#[test]
fn erroring_subscriber_refuses() {
    let kinds = support::kinds();
    let mut host = host_with(
        &kinds,
        guard(EventName::Validate, |_, _| Err(failure("cannot decide"))),
    );
    let failure = refused_with(&mut host, EventName::Validate);
    let SubscriberFailure::Failed(error) = failure else {
        panic!("expected Failed, got {failure:?}");
    };
    assert_eq!(error.code, "test.failure");
    assert_eq!(error.message, "cannot decide");
}

/// An extension that subscribes to `validate` but does not implement
/// [`Extension::event`].
struct Unhandled;

impl Extension for Unhandled {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let mut manifest = ScriptedExtension::new("guard")
            .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
            .manifest()?;
        manifest.operations.clear();
        Ok(manifest)
    }

    fn call(
        &mut self,
        op: &str,
        _input: Value,
        _host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        Err(failure(&format!("no operation {op}")))
    }
}

#[test]
fn subscriber_without_event_handler_refuses() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha().boxed())
        .extension(Box::new(Unhandled))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let failure = refused_with(&mut host, EventName::Validate);
    let SubscriberFailure::Failed(error) = failure else {
        panic!("expected Failed, got {failure:?}");
    };
    assert_eq!(error.code, "host.event-not-handled");
    assert!(error.message.contains("`validate`"), "{}", error.message);
}
