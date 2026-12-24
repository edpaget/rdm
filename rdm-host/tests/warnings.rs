//! An operation's warnings: what it records through `Host::warn` comes
//! back with a successful top-level call, nested calls included, each once
//! and in order; a failure drops them, and an event handler records none.

mod support;

use rdm_host::{
    CallOutcome, Error, EventDetail, EventName, ExtensionHost, Ports, Verdict, Warning,
};
use rdm_kernel::store::MemoryStore;
use serde_json::json;
use support::{ScriptedExtension, failure, widget, widget_doc};

fn call(host: &mut ExtensionHost<'_>, op: &str) -> Result<CallOutcome, Error> {
    let mut store = MemoryStore::new();
    host.call(
        Ports {
            store: &mut store,
            workspace: Default::default(),
            context: support::context(),
            edge_cache: None,
            history: None,
            writes_refused: None,
        },
        op,
        json!({}),
    )
}

fn warning(message: &str) -> Warning {
    Warning::new("test.warning", message)
}

#[test]
fn an_operations_warnings_are_returned_with_its_output() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.run", false, |_, host| {
        host.warn(warning("one"));
        host.warn(warning("two"));
        Ok(json!("done"))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .build();

    let outcome = call(&mut host, "alpha.run").unwrap();
    assert_eq!(outcome.output, json!("done"));
    assert_eq!(outcome.warnings, [warning("one"), warning("two")]);
}

#[test]
fn a_nested_calls_warning_reaches_the_caller_once_in_order() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.outer", false, |_, host| {
        host.warn(warning("a"));
        host.call("beta.inner", json!({}))?;
        host.warn(warning("c"));
        Ok(json!("outer"))
    });
    let beta = ScriptedExtension::new("beta").op("beta.inner", false, |_, host| {
        host.warn(warning("b"));
        Ok(json!("inner"))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .build();

    let outcome = call(&mut host, "alpha.outer").unwrap();
    assert_eq!(outcome.warnings, [warning("a"), warning("b"), warning("c")]);
    // A second call starts from none.
    let again = call(&mut host, "alpha.outer").unwrap();
    assert_eq!(again.warnings, [warning("a"), warning("b"), warning("c")]);
}

#[test]
fn a_failed_nested_calls_warnings_are_dropped() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.outer", false, |_, host| {
        host.warn(warning("before"));
        // The caller handles the failure; its warnings go with it.
        let failed = host.call("beta.inner", json!({}));
        assert!(failed.is_err());
        host.warn(warning("after"));
        Ok(json!("outer"))
    });
    let beta = ScriptedExtension::new("beta")
        .op("beta.inner", false, |_, host| {
            host.warn(warning("inner"));
            host.call("gamma.leaf", json!({}))?;
            Err(failure("inner fails"))
        })
        .op("beta.unused", false, |_, _| Ok(json!(null)));
    let gamma = ScriptedExtension::new("gamma").op("gamma.leaf", false, |_, host| {
        host.warn(warning("leaf"));
        Ok(json!(null))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .extension(gamma.boxed())
        .build();

    let outcome = call(&mut host, "alpha.outer").unwrap();
    assert_eq!(outcome.warnings, [warning("before"), warning("after")]);
}

#[test]
fn a_failed_call_returns_no_warnings() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha")
        .op("alpha.fail", false, |_, host| {
            host.warn(warning("lost"));
            Err(failure("it fails"))
        })
        .op("alpha.run", false, |_, _| Ok(json!(null)));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .build();

    assert!(call(&mut host, "alpha.fail").is_err());
    // Nothing from the failed call carries over to the next.
    assert!(call(&mut host, "alpha.run").unwrap().warnings.is_empty());
}

#[test]
fn warnings_while_an_event_is_handled_are_not_recorded() {
    let kinds = support::kinds();
    let writer = ScriptedExtension::new("writer").op("writer.put", true, |_, host| {
        host.warn(warning("writer"));
        host.put("p", &widget("a"), &widget_doc("A"))?;
        Ok(json!(null))
    });
    let watcher = ScriptedExtension::new("watcher")
        .subscribe(EventName::PreWrite, &["widget"], EventDetail::Refs)
        .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
        .on_event(|_, host| {
            host.warn(warning("handler"));
            host.call("helper.look", json!({}))?;
            Ok(Verdict::Accept)
        });
    let helper = ScriptedExtension::new("helper").op("helper.look", false, |_, host| {
        host.warn(warning("called by a handler"));
        Ok(json!(null))
    });
    let events = watcher.events();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(writer.boxed())
        .extension(watcher.boxed())
        .extension(helper.boxed())
        .build();

    let outcome = call(&mut host, "writer.put").unwrap();
    assert_eq!(events.lock().unwrap().len(), 2, "both events were handled");
    assert_eq!(outcome.warnings, [warning("writer")]);
}
