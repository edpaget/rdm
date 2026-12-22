//! The adapter's check of every operation call, at every depth.

mod support;

use std::sync::{Arc, Mutex};

use rdm_host::{
    Error, ErrorClass, EventDetail, EventName, ExtensionError, ExtensionHost, ExtensionHostBuilder,
    Ports, Verdict,
};
use rdm_kernel::kind::KindRegistry;
use rdm_kernel::store::MemoryStore;
use serde_json::{Value, json};

use support::{
    CountingStore, ScriptedExtension, assert_nothing_staged, context, kinds, widget, widget_doc,
};

/// Extension `store`, whose `store.put` writes a widget; and `outer`, whose
/// `outer.put` writes one, then calls `store.put` with its input, and passes
/// a refusal on unless told to `catch` it.
fn guarded(kinds: &KindRegistry) -> ExtensionHostBuilder<'_> {
    ExtensionHost::builder(kinds)
        .extension(
            ScriptedExtension::new("store")
                .op("store.put", true, |input, host| {
                    let id = input["id"].as_str().unwrap();
                    host.put("p", &widget(id), &widget_doc(id))?;
                    Ok(json!({}))
                })
                .boxed(),
        )
        .extension(
            ScriptedExtension::new("outer")
                .op("outer.put", true, |input, host| {
                    host.put("p", &widget("first"), &widget_doc("First"))?;
                    match host.call("store.put", input.clone()) {
                        Err(err) if input["catch"] == json!(true) => {
                            Ok(json!({ "code": ExtensionError::from(&err).code }))
                        }
                        other => Ok(other?),
                    }
                })
                .boxed(),
        )
        // Everything but writing the widget `secret` is served.
        .call_guard(|spec, input| {
            if spec.name == "store.put" && input["id"] == "secret" {
                Err("only the operator writes it".to_string())
            } else {
                Ok(())
            }
        })
}

fn run(
    host: &mut ExtensionHost<'_>,
    op: &str,
    input: Value,
) -> (Result<Value, Error>, CountingStore<MemoryStore>) {
    let mut store = CountingStore::new(MemoryStore::new());
    let result = host
        .call(Ports::new(&mut store, context()), op, input)
        .map(|outcome| outcome.output);
    (result, store)
}

#[test]
fn a_top_level_call_the_guard_refuses_does_not_run() {
    let kinds = kinds();
    let mut host = guarded(&kinds).build();
    let (result, mut store) = run(&mut host, "store.put", json!({ "id": "secret" }));
    let err = result.unwrap_err();
    assert!(matches!(&err, Error::CallNotServed { op, .. } if op == "store.put"));
    assert_eq!(err.class(), ErrorClass::Refused);
    let err = ExtensionError::from(&err);
    assert_eq!(err.code, "host.call-not-served");
    assert_eq!(
        err.message,
        "refused the call to `store.put`: only the operator writes it"
    );
    assert_eq!(store.commits, 0);
    assert_nothing_staged(&mut store);

    let (result, store) = run(&mut host, "store.put", json!({ "id": "a" }));
    result.unwrap();
    assert_eq!(store.commits, 1);
}

#[test]
fn a_nested_call_is_checked_and_its_refusal_passed_on_writes_nothing() {
    let kinds = kinds();
    let mut host = guarded(&kinds).build();
    let (result, mut store) = run(&mut host, "outer.put", json!({ "id": "secret" }));
    let err = ExtensionError::from(&result.unwrap_err());
    assert_eq!(err.code, "host.call-not-served");
    assert_eq!(err.class, ErrorClass::Refused);
    assert_eq!(store.commits, 0);
    assert_nothing_staged(&mut store);
}

#[test]
fn a_caught_refusal_poisons_nothing() {
    let kinds = kinds();
    let mut host = guarded(&kinds).build();
    let (result, store) = run(
        &mut host,
        "outer.put",
        json!({ "id": "secret", "catch": true }),
    );
    assert_eq!(result.unwrap(), json!({ "code": "host.call-not-served" }));
    assert_eq!(store.flushes, [["projects/p/widgets/first.md"]]);
}

#[test]
fn an_event_handler_s_calls_are_checked() {
    let kinds = kinds();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&seen);
    let mut host = guarded(&kinds)
        .extension(
            ScriptedExtension::new("reader")
                .op("reader.read", false, |_, _| Ok(json!({})))
                .boxed(),
        )
        .extension(
            ScriptedExtension::new("watch")
                .subscribe(EventName::PostWrite, &["widget"], EventDetail::Refs)
                .on_event(move |_, host| {
                    let err = host.call("reader.read", json!({})).unwrap_err();
                    record.lock().unwrap().push(err.code().to_string());
                    Ok(Verdict::Accept)
                })
                .boxed(),
        )
        .call_guard(|spec, _| match spec.name.as_str() {
            "reader.read" => Err("no".to_string()),
            _ => Ok(()),
        })
        .build();
    let (result, _) = run(&mut host, "store.put", json!({ "id": "a" }));
    result.unwrap();
    assert_eq!(*seen.lock().unwrap(), ["call-not-served"]);
}

#[test]
fn the_guard_sees_only_input_the_operation_s_schema_allows() {
    let kinds = kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .call_guard(|_, input| {
            assert!(input["project"].is_string(), "{input}");
            Ok(())
        })
        .build();
    let (result, _) = run(&mut host, "doc.list", json!({ "project": 3 }));
    assert!(matches!(result, Err(Error::InvalidInput { .. })));
}
