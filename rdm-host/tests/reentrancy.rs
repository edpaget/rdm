//! A call into an extension already on the call stack is refused with a
//! distinct error; a call into another extension is not.

mod support;

use std::sync::{Arc, Mutex};

use rdm_host::{Error, ExtensionHost, Ports};
use rdm_kernel::store::MemoryStore;
use serde_json::json;
use support::ScriptedExtension;

/// What a nested call returned, kept by the fixture for the test to match.
type Observed = Arc<Mutex<Option<Result<serde_json::Value, Error>>>>;

fn call(host: &mut ExtensionHost<'_>, op: &str) -> Result<serde_json::Value, Error> {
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
    .map(|outcome| outcome.output)
}

#[test]
fn self_call_is_refused() {
    let kinds = support::kinds();
    let observed: Observed = Arc::default();
    let seen = Arc::clone(&observed);
    let alpha = ScriptedExtension::new("alpha")
        .op("alpha.outer", false, move |_, host| {
            *seen.lock().unwrap() = Some(host.call("alpha.inner", json!({})));
            Ok(json!("outer"))
        })
        .op("alpha.inner", false, |_, _| Ok(json!("inner")));
    let calls = alpha.calls();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .build();

    assert_eq!(call(&mut host, "alpha.outer").unwrap(), json!("outer"));

    let nested = observed.lock().unwrap().take().unwrap();
    let Err(Error::Reentrant {
        op,
        extension,
        stack,
    }) = nested
    else {
        panic!("expected Reentrant, got {nested:?}");
    };
    assert_eq!(op, "alpha.inner");
    assert_eq!(extension, "alpha");
    assert_eq!(stack, ["alpha"]);
    assert_eq!(*calls.lock().unwrap(), ["alpha.outer"]);
}

#[test]
fn indirect_reentry_is_refused() {
    let kinds = support::kinds();
    let observed: Observed = Arc::default();
    let seen = Arc::clone(&observed);
    let alpha = ScriptedExtension::new("alpha")
        .op("alpha.outer", false, |_, host| {
            host.call("beta.middle", json!({}))?;
            Ok(json!("outer"))
        })
        .op("alpha.inner", false, |_, _| Ok(json!("inner")));
    let beta = ScriptedExtension::new("beta").op("beta.middle", false, move |_, host| {
        *seen.lock().unwrap() = Some(host.call("alpha.inner", json!({})));
        Ok(json!("middle"))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .build();

    assert_eq!(call(&mut host, "alpha.outer").unwrap(), json!("outer"));

    let nested = observed.lock().unwrap().take().unwrap();
    let Err(Error::Reentrant {
        extension, stack, ..
    }) = nested
    else {
        panic!("expected Reentrant, got {nested:?}");
    };
    assert_eq!(extension, "alpha");
    assert_eq!(stack, ["alpha", "beta"]);
}

#[test]
fn cross_extension_call_is_allowed() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.outer", false, |_, host| {
        let inner = host.call("beta.inner", json!({}))?;
        Ok(json!({ "beta said": inner }))
    });
    let beta = ScriptedExtension::new("beta").op("beta.inner", false, |_, _| Ok(json!("hi")));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .build();

    assert_eq!(
        call(&mut host, "alpha.outer").unwrap(),
        json!({ "beta said": "hi" })
    );
}

#[test]
fn an_extension_can_be_called_again_after_it_returns() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha").op("alpha.twice", false, |_, host| {
        host.call("beta.inner", json!({}))?;
        host.call("beta.inner", json!({}))?;
        Ok(json!("done"))
    });
    let beta = ScriptedExtension::new("beta").op("beta.inner", false, |_, _| Ok(json!("hi")));
    let calls = beta.calls();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .build();

    call(&mut host, "alpha.twice").unwrap();
    assert_eq!(*calls.lock().unwrap(), ["beta.inner", "beta.inner"]);
    // And the host can call it at the top level again.
    call(&mut host, "alpha.twice").unwrap();
}
