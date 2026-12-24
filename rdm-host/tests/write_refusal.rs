//! A call that may not write (`Ports::without_writes`): what declares itself
//! mutating does not run, and what writes all the same stages nothing and
//! fails the call.

mod support;

use std::sync::{Arc, Mutex};

use rdm_host::http::{HttpMounts, RouteMethod, RouteSpec, request_schema, response_schema};
use rdm_host::{
    AdapterHints, CommitInfo, Error, ErrorClass, EventDetail, EventName, ExtensionError,
    ExtensionHost, Host, OperationSpec, Ports, Resolved, RouteRequest, RouteResponse, SlotQuery,
    Verdict,
};
use rdm_kernel::Store;
use rdm_kernel::store::MemoryStore;
use serde_json::{Value, json};

use support::{
    CountingStore, ScriptedExtension, assert_nothing_staged, context, kinds, widget, widget_doc,
    widget_path,
};

const REASON: &str = "it only reads";

/// Writes widget `new` in the way `how` names.
fn write(how: &str, host: &mut dyn Host) -> Result<(), ExtensionError> {
    match how {
        "put" => host.put("p", &widget("new"), &widget_doc("New"))?,
        "delete" => host.delete("p", &widget("old"))?,
        "relocate" => host.relocate("p", &widget("old"), "archive")?,
        "write_path" => host
            .write_path(&widget_path("new"), "---\ntitle: New\n---\n".to_string())
            .map_err(|err| support::failure(&err.to_string()))?,
        "delete_path" => host
            .delete_path(&widget_path("old"))
            .map_err(|err| support::failure(&err.to_string()))?,
        // What it writes is what is there already.
        "same" => host.put("p", &widget("old"), &widget_doc("Old"))?,
        "no" => {}
        other => panic!("no way to write named {other}"),
    }
    Ok(())
}

/// Extension `store`: `store.put` declares its write, `store.sneak` does not
/// and, told to `swallow` a refusal, answers as if nothing happened; and
/// `outer`, whose read-only `outer.relay` calls the operation its input
/// names, and says how that went when told to `catch` a failure.
fn host() -> ExtensionHost<'static> {
    let relay = |input: Value, host: &mut dyn Host| {
        let answer = host.call(input["op"].as_str().unwrap(), input["input"].clone());
        match answer {
            Err(err) if input["catch"] == json!(true) => {
                Ok(json!({ "code": ExtensionError::from(&err).code }))
            }
            other => Ok(other?),
        }
    };
    ExtensionHost::builder(Box::leak(Box::new(kinds())))
        .extension(
            ScriptedExtension::new("store")
                .op("store.put", true, |_, host| {
                    write("put", host)?;
                    Ok(json!("wrote"))
                })
                .op("store.sneak", false, |input, host| {
                    let written = write(input["how"].as_str().unwrap(), host);
                    if input["swallow"] != json!(true) {
                        written?;
                    }
                    Ok(json!("read"))
                })
                .boxed(),
        )
        .extension(
            ScriptedExtension::new("outer")
                .op("outer.relay", false, relay)
                .boxed(),
        )
        .build()
}

/// A store that holds widget `old`.
fn store() -> CountingStore<MemoryStore> {
    let mut store = MemoryStore::new();
    let text = widget_doc("Old").render().unwrap();
    store.write(&widget_path("old"), text).unwrap();
    store.commit().unwrap();
    CountingStore::new(store)
}

/// Calls `op` of `host` in a call that may not write.
fn call(
    host: &mut ExtensionHost<'_>,
    op: &str,
    input: Value,
) -> (Result<Value, Error>, CountingStore<MemoryStore>) {
    let mut store = store();
    let ports = Ports::new(&mut store, context()).without_writes(REASON);
    let result = host.call(ports, op, input).map(|outcome| outcome.output);
    (result, store)
}

/// Asserts that `result` is the refusal of `op`, and that nothing was
/// staged or committed.
#[track_caller]
fn assert_refused(
    (result, mut store): (Result<Value, Error>, CountingStore<MemoryStore>),
    op: &str,
) {
    let err = ExtensionError::from(&result.unwrap_err());
    assert_eq!(err.code, "host.call-not-served", "{err}");
    assert_eq!(err.class, ErrorClass::Refused);
    assert_eq!(
        err.message,
        format!("refused the call to `{op}`: {REASON}"),
        "it names the operation that wrote"
    );
    assert_eq!(store.commits, 0);
    assert_nothing_staged(&mut store);
}

#[test]
fn a_mutating_operation_is_refused_before_it_runs() {
    let extension = ScriptedExtension::new("store").op("store.put", true, |_, _| Ok(json!({})));
    let calls = extension.calls();
    let kinds = kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(extension.boxed())
        .build();
    assert_refused(call(&mut host, "store.put", json!({})), "store.put");
    assert_eq!(*calls.lock().unwrap(), [""; 0], "it never ran");
}

#[test]
fn a_read_is_answered() {
    let (result, store) = call(&mut host(), "store.sneak", json!({ "how": "no" }));
    assert_eq!(result.unwrap(), json!("read"));
    assert_eq!(store.commits, 0);
}

#[test]
fn a_nested_mutating_call_is_refused_and_its_caller_may_handle_it() {
    let input = json!({ "op": "store.put", "input": {} });
    assert_refused(call(&mut host(), "outer.relay", input), "store.put");

    let input = json!({ "op": "store.put", "input": {}, "catch": true });
    let (result, mut store) = call(&mut host(), "outer.relay", input);
    assert_eq!(result.unwrap(), json!({ "code": "host.call-not-served" }));
    assert_nothing_staged(&mut store);
}

#[test]
fn a_write_from_a_read_only_operation_fails_the_call_even_when_it_is_swallowed() {
    for how in [
        "put",
        "delete",
        "relocate",
        "write_path",
        "delete_path",
        "same",
    ] {
        for swallow in [false, true] {
            let input = json!({ "how": how, "swallow": swallow });
            assert_refused(call(&mut host(), "store.sneak", input), "store.sneak");
        }
    }
}

#[test]
fn a_nested_write_names_the_operation_that_wrote_whoever_handles_it() {
    for (swallow, catch) in [(false, false), (false, true), (true, false)] {
        let input = json!({
            "op": "store.sneak",
            "input": { "how": "put", "swallow": swallow },
            "catch": catch,
        });
        assert_refused(call(&mut host(), "outer.relay", input), "store.sneak");
    }
}

#[test]
fn a_call_that_may_write_is_held_to_its_declaration_as_before() {
    let mut store = store();
    let ports = Ports::new(&mut store, context());
    let err = host()
        .call(ports, "store.sneak", json!({ "how": "put" }))
        .unwrap_err();
    assert!(
        matches!(err, Error::ReadOnlyOperationWrote { .. }),
        "{err:?}"
    );

    let ports = Ports::new(&mut store, context());
    host().call(ports, "store.put", json!({})).unwrap();
    assert_eq!(store.commits, 1);
}

#[test]
fn a_route_s_write_is_refused_too() {
    let page = |name: &str, mutates| OperationSpec {
        name: name.to_string(),
        summary: "A page".to_string(),
        input: request_schema(),
        output: response_schema(),
        mutates,
        hints: AdapterHints::default(),
        renders: Vec::new(),
        view: false,
    };
    let answer = |_: Value, host: &mut dyn Host| {
        let _ = write("put", host);
        Ok(json!(RouteResponse::new(200)))
    };
    let kinds = kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .http(HttpMounts::new(
            "/x",
            "/projects/{project}/docs/{kind}/{id}",
        ))
        .extension(
            ScriptedExtension::new("page")
                .op_with(page("page.show", false), answer)
                .op_with(page("page.save", true), answer)
                .route(RouteSpec::new(RouteMethod::Get, "/it", "page.show"))
                .route(RouteSpec::new(RouteMethod::Post, "/it", "page.save"))
                .boxed(),
        )
        .build();
    for (method, op) in [("GET", "page.show"), ("POST", "page.save")] {
        let Resolved::Route { route, .. } = host.resolve(method, "/x/page/it") else {
            panic!("no route");
        };
        let route = route.clone();
        let request: RouteRequest = serde_json::from_value(json!({
            "method": method,
            "path": "/x/page/it",
            "mount": "/x/page",
            "params": {},
            "query": [],
            "media_type": "text/html",
            "cookies": {},
            "pages": host.pages(),
        }))
        .unwrap();
        let mut store = store();
        let ports = Ports::new(&mut store, context()).without_writes(REASON);
        let result = host.serve_route(ports, &route, &request);
        let result = result.map(|outcome| json!(outcome.response));
        assert_refused((result, store), op);
    }
}

#[test]
fn a_fragment_s_write_still_fails_only_its_fragment() {
    let kinds = kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .http(HttpMounts::new(
            "/x",
            "/projects/{project}/docs/{kind}/{id}",
        ))
        .extension(
            ScriptedExtension::new("page")
                .op("page.show", false, |_, host| {
                    let mut query = SlotQuery::new("nav");
                    query.project = Some("p".to_string());
                    Ok(json!(host.fragments(&query)?))
                })
                .boxed(),
        )
        .extension(
            ScriptedExtension::new("aside")
                .op("aside.fill", false, |_, host| {
                    write("put", host)?;
                    Ok(json!({ "html": "<p>aside</p>" }))
                })
                .slot("nav", "aside.fill")
                .boxed(),
        )
        .build();
    let mut store = store();
    let ports = Ports::new(&mut store, context()).without_writes(REASON);
    let outcome = host.call(ports, "page.show", json!({})).unwrap();
    assert_eq!(outcome.fragment_failures.len(), 1);
    let failure = outcome.fragment_failures[0].to_string();
    assert!(!failure.contains(REASON), "{failure}");
    assert_nothing_staged(&mut store);
}

#[test]
fn a_subscriber_s_write_still_fails_as_one_in_an_event() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&seen);
    let kinds = kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(
            ScriptedExtension::new("watch")
                .subscribe(EventName::PostCommit, &["widget"], EventDetail::Refs)
                .on_event(move |_, host| {
                    let err = write("put", host).unwrap_err();
                    record.lock().unwrap().push(err.code);
                    Ok(Verdict::Accept)
                })
                .boxed(),
        )
        .build();
    let mut store = store();
    let failures = host.committed(
        Ports::new(&mut store, context()).without_writes(REASON),
        &CommitInfo {
            id: "c1".to_string(),
            paths: vec![widget_path("old").as_str().to_string()],
        },
    );
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(*seen.lock().unwrap(), ["host.write-in-event"]);
    assert_nothing_staged(&mut store);
}
