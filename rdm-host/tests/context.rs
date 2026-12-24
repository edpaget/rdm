//! The caller's context reaches every operation and event subscriber of a
//! call, unchanged.

mod support;

use std::sync::{Arc, Mutex};

use rdm_host::{CallContext, ContextError, EventDetail, EventName, ExtensionHost, Ports, Verdict};
use rdm_kernel::store::MemoryStore;
use serde_json::json;
use support::{CountingStore, ScriptedExtension, widget, widget_doc};

type Records = Arc<Mutex<Vec<(String, CallContext)>>>;

#[test]
fn context_entry_is_visible_to_every_operation_and_subscriber() {
    let kinds = support::kinds();
    let records: Records = Arc::default();
    let outer = Arc::clone(&records);
    let alpha = ScriptedExtension::new("alpha").op("alpha.outer", true, move |_, host| {
        outer
            .lock()
            .unwrap()
            .push(("alpha.outer".to_string(), host.context().clone()));
        host.call("beta.inner", json!({}))?;
        Ok(json!(null))
    });
    let inner = Arc::clone(&records);
    let beta = ScriptedExtension::new("beta").op("beta.inner", true, move |_, host| {
        inner
            .lock()
            .unwrap()
            .push(("beta.inner".to_string(), host.context().clone()));
        host.put("p", &widget("a"), &widget_doc("A"))?;
        Ok(json!(null))
    });
    let seen = Arc::clone(&records);
    let watcher = ScriptedExtension::new("watcher")
        .subscribe(EventName::PreWrite, &["widget"], EventDetail::Refs)
        .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
        .subscribe(EventName::PostWrite, &["widget"], EventDetail::Refs)
        .on_event(move |event, host| {
            let mut seen = seen.lock().unwrap();
            seen.push((format!("{} payload", event.event), event.context.clone()));
            seen.push((format!("{} host", event.event), host.context().clone()));
            Ok(Verdict::Accept)
        });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .extension(watcher.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());

    host.call(
        Ports {
            store: &mut store,
            workspace: Default::default(),
            context: support::context(),
            edge_cache: None,
            history: None,
            writes_refused: None,
        },
        "alpha.outer",
        json!({}),
    )
    .unwrap();

    let records = records.lock().unwrap();
    let who: Vec<&str> = records.iter().map(|(who, _)| who.as_str()).collect();
    assert_eq!(
        who,
        [
            "alpha.outer",
            "beta.inner",
            "pre-write payload",
            "pre-write host",
            "validate payload",
            "validate host",
            "post-write payload",
            "post-write host",
        ]
    );
    for (who, context) in records.iter() {
        assert_eq!(context, support::context(), "{who}");
        assert_eq!(context.actor(), Some("tester"), "{who}");
        assert_eq!(context.get("test.flag"), Some(&json!("on")), "{who}");
    }
}

#[test]
fn context_rejects_an_invalid_key() {
    for key in ["flag", "Test.flag", "test.flag.extra", "test_x.flag"] {
        assert_eq!(
            CallContext::new(None).with_entry(key, json!(1)),
            Err(ContextError::InvalidKey {
                key: key.to_string()
            })
        );
    }
}
