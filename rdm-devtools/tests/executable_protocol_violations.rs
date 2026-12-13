//! A child that breaks the executable protocol — a line that is not JSON
//! or not UTF-8, a response to the wrong request, a notification, a
//! request for a method that is no `host/*` method, a wrong `jsonrpc`
//! version, a request while answering `initialize`, a `warnings` member
//! that is no array of warnings — is killed, the call
//! fails with `ExtensionCrashed`, and the extension is unavailable after.
//! A `host/*` request the host cannot answer is not a violation: it gets
//! `-32601` or `-32602` back, and the child carries on.

mod support;

use std::path::{Path, PathBuf};

use rdm_devtools::ext_fixture::{Misbehave, Scenario};
use rdm_host::protocol::code;
use rdm_host::{Error, ExecutableExtension, ExtensionHost, ManifestCache, Ports, RefusalReason};
use serde_json::{Value, json};

use support::ext::{
    CountingStore, context, fixture_copy, gone, kinds, scenario, starts, store, write_scenario,
};

/// A copy of the fixture in its own directory under `dir`, misbehaving as
/// `mode` says, and its start log.
fn misbehaving(dir: &Path, mode: Misbehave) -> (PathBuf, PathBuf) {
    let dir = dir.join(format!("{mode:?}"));
    std::fs::create_dir(&dir).unwrap();
    let log = dir.join("log");
    let exe = fixture_copy(
        &dir,
        "fx",
        &Scenario {
            misbehave: Some(mode),
            ..scenario("fx", &log)
        },
    );
    (exe, log)
}

/// Asserts `err` is `ExtensionCrashed` for `fx.echo`, saying the protocol
/// was broken.
fn assert_broke_protocol(err: &Error, mode: Misbehave) {
    let Error::ExtensionCrashed {
        extension,
        op,
        message,
    } = err
    else {
        panic!("{mode:?}: expected ExtensionCrashed, got {err:?}");
    };
    assert_eq!((extension.as_str(), op.as_str()), ("fx", "fx.echo"));
    assert!(
        message.contains("broke the extension protocol"),
        "{mode:?}: {message}"
    );
}

/// Calls `fx.echo` on `host` twice: the first fails as the protocol was
/// broken, killing the child `pid`; the second finds it unavailable.
fn assert_crashes_then_unavailable(host: &mut ExtensionHost<'_>, pid: u32, mode: Misbehave) {
    let mut store = CountingStore::new(store());
    let echo = |host: &mut ExtensionHost<'_>, store: &mut CountingStore| {
        host.call(
            Ports::new(store, context()),
            "fx.echo",
            json!({ "text": "hi" }),
        )
        .unwrap_err()
    };

    let err = echo(host, &mut store);
    assert_broke_protocol(&err, mode);
    assert!(gone(pid), "{mode:?}: the child was killed and reaped");
    assert_eq!(store.commits, 0);
    store.assert_nothing_staged();

    let err = echo(host, &mut store);
    assert!(
        matches!(&err, Error::ExtensionUnavailable { extension, .. } if extension == "fx"),
        "{mode:?}: {err:?}"
    );
}

#[test]
fn a_child_that_breaks_the_protocol_while_answering_is_killed_and_unavailable_after() {
    let dir = tempfile::tempdir().unwrap();
    let kinds = kinds();
    for mode in [
        Misbehave::Garbage,
        Misbehave::WrongId,
        Misbehave::Notification,
        Misbehave::NonHostRequest,
        Misbehave::NonUtf8,
        Misbehave::BadVersion,
    ] {
        let (exe, log) = misbehaving(dir.path(), mode);
        let mut host = ExtensionHost::builder(&kinds)
            .extension(Box::new(ExecutableExtension::new(&exe)))
            .build();
        assert!(
            host.refusals().is_empty(),
            "{mode:?}: {:?}",
            host.refusals()
        );
        let [pid] = starts(&log)[..] else {
            panic!("{mode:?}: the child started once, to read its manifest");
        };

        assert_crashes_then_unavailable(&mut host, pid, mode);
        assert_eq!(starts(&log), vec![pid], "{mode:?}: it is not started again");
    }
}

#[test]
fn malformed_warnings_are_a_protocol_violation() {
    let dir = tempfile::tempdir().unwrap();
    let kinds = kinds();
    let mode = Misbehave::BadWarnings;
    let (exe, log) = misbehaving(dir.path(), mode);
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(ExecutableExtension::new(&exe)))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let [pid] = starts(&log)[..] else {
        panic!("the child started once, to read its manifest");
    };

    assert_crashes_then_unavailable(&mut host, pid, mode);
}

#[test]
fn a_request_while_answering_initialize_refuses_the_extension_at_registration() {
    let dir = tempfile::tempdir().unwrap();
    let kinds = kinds();
    let (exe, log) = misbehaving(dir.path(), Misbehave::InitializeRequest);

    let host = ExtensionHost::builder(&kinds)
        .extension(Box::new(ExecutableExtension::new(&exe)))
        .build();

    let refusals = host.refusals();
    assert_eq!(refusals.len(), 1, "{refusals:?}");
    let RefusalReason::ManifestFailed(error) = &refusals[0].reason else {
        panic!("expected ManifestFailed, got {:?}", refusals[0]);
    };
    assert_eq!(error.code, "host.initialize-failed");
    assert!(
        error.message.contains("broke the extension protocol"),
        "{}",
        error.message
    );
    let [pid] = starts(&log)[..] else {
        panic!("the child started once");
    };
    assert!(gone(pid));
}

#[test]
fn a_request_while_answering_a_lazy_initialize_crashes_the_call() {
    let dir = tempfile::tempdir().unwrap();
    let kinds = kinds();
    let (exe, log) = misbehaving(dir.path(), Misbehave::InitializeRequest);
    let cache = || ManifestCache::new(dir.path().join("cache"));
    let build = || {
        ExtensionHost::builder(&kinds)
            .extension(Box::new(ExecutableExtension::new(&exe).with_cache(cache())))
            .build()
    };
    // Cache its manifest while it behaves; it misbehaves from then on.
    write_scenario(&exe, &scenario("fx", &log));
    drop(build());
    write_scenario(
        &exe,
        &Scenario {
            misbehave: Some(Misbehave::InitializeRequest),
            ..scenario("fx", &log)
        },
    );

    let mut host = build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    assert_eq!(starts(&log).len(), 1, "the cached manifest needs no start");

    let mut store = CountingStore::new(store());
    let err = host
        .call(
            Ports::new(&mut store, context()),
            "fx.echo",
            json!({ "text": "hi" }),
        )
        .unwrap_err();
    assert_broke_protocol(&err, Misbehave::InitializeRequest);
    let [_, pid] = starts(&log)[..] else {
        panic!("the call started the child lazily");
    };
    assert!(gone(pid));
    let err = host
        .call(
            Ports::new(&mut store, context()),
            "fx.echo",
            json!({ "text": "hi" }),
        )
        .unwrap_err();
    assert!(
        matches!(&err, Error::ExtensionUnavailable { extension, .. } if extension == "fx"),
        "{err:?}"
    );
}

/// The host's answer to the `host/*` request the child in `mode` makes
/// during a call, asked twice; asserts the child carried on.
fn host_answers(mode: Misbehave) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let kinds = kinds();
    let (exe, log) = misbehaving(dir.path(), mode);
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(ExecutableExtension::new(&exe)))
        .build();
    let mut store = CountingStore::new(store());
    let mut probe = || {
        host.call(Ports::new(&mut store, context()), "fx.probe", json!({}))
            .unwrap()
            .output
    };

    let first = probe();
    let second = probe();
    assert_eq!(first, second, "the child carried on after the error");
    let [pid] = starts(&log)[..] else {
        panic!("the child started once");
    };
    assert!(!gone(pid), "an error answer does not stop the child");
    first["answer"].clone()
}

#[test]
fn an_unknown_host_method_is_answered_with_method_not_found() {
    let answer = host_answers(Misbehave::UnknownHostMethod);
    assert_eq!(answer["err"]["code"], code::METHOD_NOT_FOUND, "{answer}");
    assert!(
        answer["err"]["message"]
            .as_str()
            .unwrap()
            .contains("host/nope"),
        "{answer}"
    );
}

#[test]
fn malformed_host_params_are_answered_with_invalid_params() {
    let answer = host_answers(Misbehave::BadHostParams);
    assert_eq!(answer["err"]["code"], code::INVALID_PARAMS, "{answer}");
}
