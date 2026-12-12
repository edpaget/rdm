//! With a cached manifest, an rdm command that involves no operation or
//! event of an executable extension does not start it.
//!
//! Each "command" here is one host's lifetime — build it, make its calls,
//! drop it — which is what one rdm command is. The fixture logs every
//! start (and every clean exit) to its start log, so a test counts starts
//! across commands.

mod support;

use std::fs::File;
use std::path::Path;
use std::time::{Duration, SystemTime};

use rdm_devtools::ext_fixture::{Scenario, ScenarioExtension};
use rdm_host::{
    Error, EventDetail, EventName, ExecutableExtension, ExtensionHost, ManifestCache, Ports,
    RefusalReason,
};
use rdm_kernel::KindRegistry;
use serde_json::json;

use support::ext::{
    CountingStore, Helper, context, exits, fixture_copy, kinds, scenario, starts, store, widgets,
    write_scenario,
};

/// The fixture `fx`, subscribed to `validate` for widgets.
fn subscribed(log: &Path) -> Scenario {
    Scenario {
        subscriptions: vec![widgets(EventName::Validate, EventDetail::Refs)],
        ..scenario("fx", log)
    }
}

/// A host — one command — over `exe` with its cache in `dir`, beside the
/// built-in `other` fixture and `helper`.
fn command<'k>(kinds: &'k KindRegistry, exe: &Path, dir: &Path) -> ExtensionHost<'k> {
    ExtensionHost::builder(kinds)
        .extension(Box::new(
            ExecutableExtension::new(exe).with_cache(ManifestCache::new(dir.join("cache"))),
        ))
        .extension(Box::new(ScenarioExtension::new(Scenario::new("other"))))
        .extension(Box::new(Helper))
        .build()
}

/// Runs `op` on `host` over a fresh store.
fn run(host: &mut ExtensionHost<'_>, op: &str, input: serde_json::Value) -> rdm_host::Result<()> {
    let mut store = CountingStore::new(store());
    host.call(Ports::new(&mut store, context()), op, input)
        .map(drop)
}

/// The command an unrelated invocation is: it lists the operations and
/// subscriptions, runs `doc.list`, and writes a gadget, a kind the fixture
/// does not subscribe to, through a built-in.
fn unrelated(kinds: &KindRegistry, exe: &Path, dir: &Path) {
    let mut host = command(kinds, exe, dir);
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    assert!(host.operation("fx.echo").is_some());
    assert_eq!(host.subscriptions().len(), 1);
    run(&mut host, "doc.list", json!({ "project": "p" })).unwrap();
    run(
        &mut host,
        "other.write",
        json!({ "action": "put", "kind": "gadget", "id": "h", "title": "H" }),
    )
    .unwrap();
}

#[test]
fn a_cold_cache_starts_the_child_once_and_the_command_reuses_it() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let exe = fixture_copy(dir.path(), "fx", &subscribed(&log));

    let mut host = command(&kinds, &exe, dir.path());
    assert_eq!(starts(&log).len(), 1, "started to read its manifest");
    assert!(
        ManifestCache::new(dir.path().join("cache"))
            .lookup(&exe)
            .is_some(),
        "and the manifest was cached"
    );
    run(&mut host, "fx.echo", json!({ "text": "one" })).unwrap();
    run(
        &mut host,
        "other.write",
        json!({ "action": "put", "id": "n", "title": "N" }),
    )
    .unwrap();
    assert_eq!(starts(&log).len(), 1, "both reused the one child");
    drop(host);
    assert_eq!(exits(&log), starts(&log), "dropping the host shut it down");
}

#[test]
fn a_warm_cache_leaves_an_unrelated_command_without_a_start() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let exe = fixture_copy(dir.path(), "fx", &subscribed(&log));
    drop(command(&kinds, &exe, dir.path()));
    assert_eq!(starts(&log).len(), 1);

    unrelated(&kinds, &exe, dir.path());
    unrelated(&kinds, &exe, dir.path());

    assert_eq!(starts(&log).len(), 1, "no unrelated command started it");
}

#[test]
fn a_command_involving_the_extension_starts_it_exactly_once() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let exe = fixture_copy(dir.path(), "fx", &subscribed(&log));
    drop(command(&kinds, &exe, dir.path()));

    let mut host = command(&kinds, &exe, dir.path());
    assert_eq!(starts(&log).len(), 1, "built from the cache");
    run(&mut host, "fx.echo", json!({ "text": "a" })).unwrap();
    run(&mut host, "fx.echo", json!({ "text": "b" })).unwrap();
    drop(host);
    assert_eq!(starts(&log).len(), 2, "its operation started it once");

    let mut host = command(&kinds, &exe, dir.path());
    run(
        &mut host,
        "other.write",
        json!({ "action": "put", "id": "n", "title": "N" }),
    )
    .unwrap();
    run(
        &mut host,
        "other.write",
        json!({ "action": "put", "id": "m", "title": "M" }),
    )
    .unwrap();
    drop(host);
    assert_eq!(starts(&log).len(), 3, "its event started it once");
    assert_eq!(exits(&log), starts(&log));
}

#[test]
fn touching_the_executable_makes_the_next_build_read_its_manifest_again() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let exe = fixture_copy(dir.path(), "fx", &subscribed(&log));
    drop(command(&kinds, &exe, dir.path()));
    unrelated(&kinds, &exe, dir.path());
    assert_eq!(starts(&log).len(), 1);

    File::options()
        .write(true)
        .open(&exe)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();

    unrelated(&kinds, &exe, dir.path());
    assert_eq!(
        starts(&log).len(),
        2,
        "the cache missed, so the build read it"
    );
    unrelated(&kinds, &exe, dir.path());
    assert_eq!(starts(&log).len(), 2, "and cached it again");
}

#[test]
fn a_manifest_changed_behind_the_cache_fails_the_lazy_start_and_is_read_next_time() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let exe = fixture_copy(dir.path(), "fx", &subscribed(&log));
    drop(command(&kinds, &exe, dir.path()));
    // The same executable bytes, size and mtime, but another manifest.
    write_scenario(
        &exe,
        &Scenario {
            version: Some("2.0.0".to_string()),
            ..subscribed(&log)
        },
    );

    let mut host = command(&kinds, &exe, dir.path());
    assert_eq!(host.extensions()[1].version.to_string(), "1.0.0");
    let err = run(&mut host, "fx.echo", json!({ "text": "a" })).unwrap_err();
    let Error::ExtensionCrashed { message, .. } = &err else {
        panic!("expected ExtensionCrashed, got {err:?}");
    };
    assert!(message.contains("manifest changed"), "{message}");
    drop(host);
    assert_eq!(starts(&log).len(), 2);

    let host = command(&kinds, &exe, dir.path());
    assert_eq!(starts(&log).len(), 3, "the next command read it again");
    assert_eq!(host.extensions()[1].version.to_string(), "2.0.0");
}

#[test]
fn a_broken_extension_with_a_warm_cache_still_lists_and_breaks_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let exe = fixture_copy(dir.path(), "fx", &subscribed(&log));
    drop(command(&kinds, &exe, dir.path()));
    write_scenario(
        &exe,
        &Scenario {
            fail_start: true,
            ..subscribed(&log)
        },
    );

    unrelated(&kinds, &exe, dir.path());
    assert_eq!(
        starts(&log).len(),
        1,
        "listing and unrelated work start nothing"
    );

    let mut host = command(&kinds, &exe, dir.path());
    let err = run(&mut host, "fx.echo", json!({ "text": "a" })).unwrap_err();
    assert!(
        matches!(&err, Error::ExtensionCrashed { extension, .. } if extension == "fx"),
        "{err:?}"
    );
    run(&mut host, "helper.read", json!({})).unwrap();
}

#[test]
fn a_broken_extension_with_a_cold_cache_is_refused_and_breaks_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let exe = fixture_copy(
        dir.path(),
        "fx",
        &Scenario {
            fail_start: true,
            ..subscribed(&log)
        },
    );

    let mut host = command(&kinds, &exe, dir.path());
    let refusals = host.refusals();
    assert_eq!(refusals.len(), 1, "{refusals:?}");
    let RefusalReason::ManifestFailed(error) = &refusals[0].reason else {
        panic!("expected ManifestFailed, got {:?}", refusals[0]);
    };
    assert_eq!(error.code, "host.initialize-failed");
    run(&mut host, "helper.read", json!({})).unwrap();
    run(&mut host, "doc.list", json!({ "project": "p" })).unwrap();
    assert!(
        ManifestCache::new(dir.path().join("cache"))
            .lookup(&exe)
            .is_none(),
        "a failure is not cached"
    );

    let missing = ExtensionHost::builder(&kinds)
        .extension(Box::new(ExecutableExtension::new(
            dir.path().join("absent"),
        )))
        .build();
    let RefusalReason::ManifestFailed(error) = &missing.refusals()[0].reason else {
        panic!("expected ManifestFailed, got {:?}", missing.refusals());
    };
    assert_eq!(error.code, "host.executable-not-found");
}
