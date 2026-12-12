//! The source port: `source_rev_parse`, `source_read` and `source_diff`
//! reach the source repository the top-level call was given, from nested
//! calls too, and are refused when it was given none.

mod support;

use std::sync::{Arc, Mutex};

use rdm_host::{Error, ErrorClass, ExtensionError, ExtensionHost, Host, Ports};
use rdm_kernel::source::{SourceEntry, SourceRepo};
use rdm_kernel::store::MemoryStore;
use serde_json::{Value, json};
use support::ScriptedExtension;

/// A source repository that records every call and answers each method
/// with a value naming the method and its arguments.
#[derive(Default)]
struct RecordingSource {
    calls: Mutex<Vec<String>>,
}

impl RecordingSource {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl SourceRepo for RecordingSource {
    fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.calls.lock().unwrap().push(format!("rev_parse {rev}"));
        Ok(Some(format!("sha-of-{rev}")))
    }

    fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<SourceEntry> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("read_at {rev} {path}"));
        Ok(SourceEntry::Blob(format!("blob {rev}:{path}").into_bytes()))
    }

    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_kernel::Result<Option<String>> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("unified_diff {base} {head} {path}"));
        Ok(Some(format!("diff {base}..{head} {path}")))
    }
}

/// Calls each source-port method with revisions named after `input.rev`,
/// and returns what each answered.
fn use_source(input: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
    let rev = input["rev"].as_str().unwrap_or("HEAD").to_string();
    let parsed = host.source_rev_parse(&rev)?;
    let read = match host.source_read(&rev, "src/lib.rs")? {
        SourceEntry::Blob(bytes) => String::from_utf8(bytes).unwrap(),
        other => panic!("expected a blob, got {other:?}"),
    };
    let diff = host.source_diff(&format!("{rev}~1"), &rev, "src/lib.rs")?;
    Ok(json!({ "rev_parse": parsed, "read": read, "diff": diff }))
}

/// A host with `alpha.src`, which uses the source port, and `beta.outer`,
/// which calls `alpha.src` nested.
fn host(kinds: &rdm_kernel::KindRegistry) -> ExtensionHost<'_> {
    let alpha = ScriptedExtension::new("alpha").op("alpha.src", false, use_source);
    let beta = ScriptedExtension::new("beta").op("beta.outer", false, |input, host| {
        Ok(host.call("alpha.src", input)?)
    });
    ExtensionHost::builder(kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .build()
}

fn answers(rev: &str) -> Value {
    json!({
        "rev_parse": format!("sha-of-{rev}"),
        "read": format!("blob {rev}:src/lib.rs"),
        "diff": format!("diff {rev}~1..{rev} src/lib.rs"),
    })
}

fn calls_for(rev: &str) -> Vec<String> {
    vec![
        format!("rev_parse {rev}"),
        format!("read_at {rev} src/lib.rs"),
        format!("unified_diff {rev}~1 {rev} src/lib.rs"),
    ]
}

#[test]
fn a_top_level_call_reaches_the_attached_source() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let source = RecordingSource::default();
    let mut store = MemoryStore::new();

    let output = host
        .call(
            Ports {
                store: &mut store,
                source: Some(&source),
                context: support::context(),
            },
            "alpha.src",
            json!({ "rev": "top" }),
        )
        .unwrap()
        .output;

    assert_eq!(output, answers("top"));
    assert_eq!(source.calls(), calls_for("top"));
}

#[test]
fn a_nested_call_reaches_the_attached_source() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let source = RecordingSource::default();
    let mut store = MemoryStore::new();

    let output = host
        .call(
            Ports {
                store: &mut store,
                source: Some(&source),
                context: support::context(),
            },
            "beta.outer",
            json!({ "rev": "nested" }),
        )
        .unwrap()
        .output;

    assert_eq!(output, answers("nested"));
    assert_eq!(source.calls(), calls_for("nested"));
}

/// What each source-port method answered, when no source repository was
/// given: whether it was `NoSourceRepo`, and its class.
type Refusals = Arc<Mutex<Vec<(String, bool, ErrorClass)>>>;

fn record_refusals(refusals: &Refusals, host: &mut dyn Host) {
    let mut seen = refusals.lock().unwrap();
    for (method, result) in [
        (
            "source_rev_parse",
            host.source_rev_parse("HEAD").map(|_| ()),
        ),
        ("source_read", host.source_read("HEAD", "a").map(|_| ())),
        ("source_diff", host.source_diff("a", "b", "c").map(|_| ())),
    ] {
        let err = result.expect_err(method);
        seen.push((
            method.to_string(),
            matches!(err, Error::NoSourceRepo),
            err.class(),
        ));
    }
}

#[test]
fn without_a_source_every_method_is_refused_top_level_and_nested() {
    let kinds = support::kinds();
    let top: Refusals = Arc::default();
    let nested: Refusals = Arc::default();
    let (top_seen, nested_seen) = (Arc::clone(&top), Arc::clone(&nested));
    let alpha = ScriptedExtension::new("alpha").op("alpha.src", false, move |_, host| {
        record_refusals(&nested_seen, host);
        Ok(json!(null))
    });
    let beta = ScriptedExtension::new("beta").op("beta.outer", false, move |input, host| {
        record_refusals(&top_seen, host);
        Ok(host.call("alpha.src", input)?)
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .build();
    let mut store = MemoryStore::new();

    host.call(
        Ports {
            store: &mut store,
            source: None,
            context: support::context(),
        },
        "beta.outer",
        json!({}),
    )
    .unwrap();

    let expected: Vec<(String, bool, ErrorClass)> =
        ["source_rev_parse", "source_read", "source_diff"]
            .into_iter()
            .map(|method| (method.to_string(), true, ErrorClass::Refused))
            .collect();
    assert_eq!(*top.lock().unwrap(), expected);
    assert_eq!(*nested.lock().unwrap(), expected);
}

#[test]
fn a_refused_source_read_fails_the_call_as_refused() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let mut store = MemoryStore::new();

    let err = host
        .call(
            Ports {
                store: &mut store,
                source: None,
                context: support::context(),
            },
            "alpha.src",
            json!({}),
        )
        .unwrap_err();

    let Error::Extension { error, .. } = &err else {
        panic!("expected the extension's failure, got {err}");
    };
    assert_eq!(error.code, "host.no-source-repo");
    assert_eq!(error.class, ErrorClass::Refused);
}
