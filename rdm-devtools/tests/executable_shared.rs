//! A shared executable extension: one child process serves every host
//! built from a [`SharedExecutable`]'s handles — what a server, which
//! builds a host per request, registers.
//!
//! The fixture logs every start to its start log, and `call wait` as each
//! `fx.wait` call begins, so a test counts processes and knows when a call
//! is in flight.

mod support;

use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use rdm_host::{ExecutableExtension, ExtensionHost, ManifestCache, Ports, SharedExecutable};
use rdm_kernel::KindRegistry;
use serde_json::{Value, json};

use support::ext::{
    CountingStore, context, fixture_copy, kinds, log_lines, scenario, starts, store,
};

/// The kinds every host here is built over, for the life of the test
/// binary, so a host can move to another thread.
static KINDS: LazyLock<KindRegistry> = LazyLock::new(kinds);

/// The fixture `fx` at `dir`, shared, its manifest cached under `dir`.
fn shared(dir: &Path) -> SharedExecutable {
    let exe = fixture_copy(dir, "fx", &scenario("fx", &dir.join("log")));
    SharedExecutable::new(
        ExecutableExtension::new(exe).with_cache(ManifestCache::new(dir.join("cache"))),
    )
}

/// One request's host: `shared`'s handle alone.
fn host(shared: &SharedExecutable) -> ExtensionHost<'static> {
    ExtensionHost::builder(&KINDS)
        .extension(shared.handle())
        .build()
}

/// Calls `op` on a fresh host over `shared`.
fn call(shared: &SharedExecutable, op: &str, input: Value) -> rdm_host::Result<Value> {
    let mut store = CountingStore::new(store());
    host(shared)
        .call(Ports::new(&mut store, context()), op, input)
        .map(|outcome| outcome.output)
}

/// Waits until `log` holds a `call wait` line, failing after ten seconds.
fn wait_for_call(log: &Path) {
    let start = Instant::now();
    while !log_lines(log).iter().any(|line| line == "call wait") {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the wait call never began"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn two_hosts_from_one_shared_executable_start_one_process() {
    let dir = tempfile::tempdir().unwrap();
    let shared = shared(dir.path());
    let log = dir.path().join("log");

    let one = call(&shared, "fx.echo", json!({ "text": "one" })).unwrap();
    let two = call(&shared, "fx.echo", json!({ "text": "two" })).unwrap();

    assert_eq!(one["text"], "one");
    assert_eq!(two["text"], "two");
    assert_eq!(starts(&log).len(), 1, "{:?}", log_lines(&log));
}

#[test]
fn calls_from_two_threads_both_answer() {
    let dir = tempfile::tempdir().unwrap();
    let shared = shared(dir.path());
    let log = dir.path().join("log");

    let threads: Vec<_> = (0..2)
        .map(|_| {
            let shared = shared.clone();
            std::thread::spawn(move || call(&shared, "fx.wait", json!({ "ms": 200 })))
        })
        .collect();
    for thread in threads {
        thread.join().unwrap().unwrap();
    }

    assert_eq!(starts(&log).len(), 1, "{:?}", log_lines(&log));
}

#[cfg(unix)]
#[test]
fn after_the_child_is_killed_a_later_host_starts_another() {
    let dir = tempfile::tempdir().unwrap();
    let shared = shared(dir.path());
    let log = dir.path().join("log");
    call(&shared, "fx.echo", json!({ "text": "one" })).unwrap();
    let pid = shared.pid().expect("the child is running");

    rustix::process::kill_process(
        rustix::process::Pid::from_raw(i32::try_from(pid).unwrap()).unwrap(),
        rustix::process::Signal::KILL,
    )
    .unwrap();

    // The first call after the kill may meet the dead child and report
    // the crash; the host after it starts a new one.
    let answered = (0..3).any(|_| call(&shared, "fx.echo", json!({ "text": "again" })).is_ok());
    assert!(answered, "no call answered after the kill");
    assert_eq!(starts(&log).len(), 2, "{:?}", log_lines(&log));
}

#[test]
fn a_later_host_is_built_without_starting_or_waiting_on_the_child() {
    let dir = tempfile::tempdir().unwrap();
    let shared = shared(dir.path());
    let log = dir.path().join("log");
    drop(host(&shared));
    assert_eq!(starts(&log).len(), 1, "the first host read the manifest");

    let waiting = {
        let shared = shared.clone();
        std::thread::spawn(move || call(&shared, "fx.wait", json!({ "ms": 2000 })))
    };
    wait_for_call(&log);

    let built = Instant::now();
    let later = host(&shared);
    assert!(later.refusals().is_empty(), "{:?}", later.refusals());
    assert!(later.operation("fx.echo").is_some());
    assert!(
        built.elapsed() < Duration::from_millis(1000),
        "building a host waited on the call in flight: {:?}",
        built.elapsed()
    );
    assert!(!waiting.is_finished(), "the wait call is still in flight");
    assert_eq!(starts(&log).len(), 1, "{:?}", log_lines(&log));
    waiting.join().unwrap().unwrap();
}
