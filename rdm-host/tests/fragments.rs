//! A slot of a page filled by extensions: who is asked and with what, what
//! an answer puts there, that filling it only reads, and that whatever goes
//! wrong is a fragment that says so and not the page's failure.

mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rdm_host::http::{HttpMounts, PageOf, RouteMethod, RouteSpec};
use rdm_host::{
    CallOutcome, Error, ErrorClass, EventDetail, EventName, ExtensionError, ExtensionHost,
    ExtensionHostBuilder, FailureKind, Fragment, FragmentContent, Host, Ports, SLOTS, SlotQuery,
    SlotRequest, Verdict,
};
use rdm_kernel::store::{MemoryStore, RelPath};
use rdm_kernel::{Store, VersionedStore};
use serde_json::{Value, json};

use support::{
    CountingStore, ScriptedExtension, context, failure, kinds, widget, widget_doc, widget_path,
};

type Answer = Result<Value, ExtensionError>;

fn mounts() -> HttpMounts {
    HttpMounts::new("/x", "/projects/{project}/docs/{kind}/{id}")
}

/// `page`, whose `page.show` returns the fragments of the query it is given.
/// `page.write` first stages a write of its own, so that a test sees whether
/// filling a slot spoils it.
fn page() -> ScriptedExtension {
    ScriptedExtension::new("page")
        .op("page.show", false, |input, host| show(&input, host))
        .op("page.write", true, |input, host| {
            host.put("p", &widget("mine"), &widget_doc("Mine"))?;
            show(&input, host)
        })
}

fn show(input: &Value, host: &mut dyn Host) -> Answer {
    let query: SlotQuery = serde_json::from_value(input.clone()).unwrap();
    Ok(json!(host.fragments(&query)?))
}

/// `both`, whose `both.show` returns the fragments of `task.aside` and then
/// of `nav`: two slots of one page, so one top-level call.
fn both() -> ScriptedExtension {
    ScriptedExtension::new("both").op("both.show", false, |_, host| {
        let mut all = host.fragments(&SlotQuery::new("task.aside"))?;
        all.extend(host.fragments(&SlotQuery::new("nav"))?);
        Ok(json!(all))
    })
}

/// The fragments `both.show` of `host` returns.
fn both_slots(host: &mut ExtensionHost<'_>) -> Vec<Fragment> {
    let query = SlotQuery::new("task.aside");
    let outcome = call(host, &mut MemoryStore::new(), "both.show", &query);
    serde_json::from_value(outcome.output).unwrap()
}

/// An extension `name` that fills `slot` with what `fill` answers.
fn filling(
    name: &str,
    slot: &str,
    fill: impl FnMut(Value, &mut dyn Host) -> Answer + Send + 'static,
) -> ScriptedExtension {
    let op = format!("{name}.fill");
    ScriptedExtension::new(name)
        .op(&op, false, fill)
        .slot(slot, &op)
}

/// An extension `name` whose `task.aside` is the paragraph `name`.
fn aside(name: &'static str) -> ScriptedExtension {
    filling(name, "task.aside", move |_, _| {
        Ok(json!({ "html": format!("<p>{name}</p>") }))
    })
}

/// A host of `page` and `extensions`, with mounts, as `adjust` changes it.
fn host_as(
    extensions: Vec<ScriptedExtension>,
    adjust: impl FnOnce(ExtensionHostBuilder<'static>) -> ExtensionHostBuilder<'static>,
) -> ExtensionHost<'static> {
    let kinds = Box::leak(Box::new(kinds()));
    let mut builder = ExtensionHost::builder(kinds)
        .http(mounts())
        .extension(page().boxed());
    for extension in extensions {
        builder = builder.extension(extension.boxed());
    }
    let host = adjust(builder).build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

fn host(extensions: Vec<ScriptedExtension>) -> ExtensionHost<'static> {
    host_as(extensions, |builder| builder)
}

/// Calls `op` of `host` for `query` on `store`.
fn call(
    host: &mut ExtensionHost<'_>,
    store: &mut impl VersionedStore,
    op: &str,
    query: &SlotQuery,
) -> CallOutcome {
    host.call(Ports::new(store, context()), op, json!(query))
        .unwrap()
}

/// The fragments `host` puts in the slot `query` names.
fn fragments(host: &mut ExtensionHost<'_>, query: &SlotQuery) -> Vec<Fragment> {
    let outcome = call(host, &mut MemoryStore::new(), "page.show", query);
    let fragments: Vec<Fragment> = serde_json::from_value(outcome.output).unwrap();
    // The operator is told of each failure the page shows, and of no other.
    let failed: Vec<_> = fragments
        .iter()
        .filter_map(|it| match &it.content {
            FragmentContent::Failed(failure) => Some((&it.extension, &query.slot, failure)),
            _ => None,
        })
        .collect();
    let told: Vec<_> = outcome
        .fragment_failures
        .iter()
        .map(|it| (&it.extension, &it.slot, &it.failure))
        .collect();
    assert_eq!(told, failed);
    fragments
}

/// The one fragment `extension` puts in `task.aside`, if any.
fn filled(extension: ScriptedExtension) -> Option<FragmentContent> {
    let mut found = fragments(&mut host(vec![extension]), &SlotQuery::new("task.aside"));
    assert!(found.len() <= 1, "{found:?}");
    found.pop().map(|it| it.content)
}

fn html(text: &str) -> FragmentContent {
    FragmentContent::Html(text.to_string())
}

/// The kind and message of a fragment that failed.
fn failed(content: Option<FragmentContent>) -> (FailureKind, String) {
    match content {
        Some(FragmentContent::Failed(failure)) => (failure.kind, failure.message),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_slot_holds_each_extension_s_fragment_in_the_order_they_were_given() {
    // `beta` needs `zeta`, so it registers after it.
    let mut host = host(vec![
        aside("beta").requires("zeta", "^1"),
        aside("zeta"),
        aside("alpha"),
    ]);
    let found = fragments(&mut host, &SlotQuery::new("task.aside"));
    let found: Vec<(&str, &FragmentContent)> = found
        .iter()
        .map(|it| (it.extension.as_str(), &it.content))
        .collect();
    assert_eq!(
        found,
        [
            ("beta", &html("<p>beta</p>")),
            ("zeta", &html("<p>zeta</p>")),
            ("alpha", &html("<p>alpha</p>")),
        ]
    );
}

#[test]
fn an_extension_with_nothing_to_show_leaves_no_fragment() {
    for nothing in [json!({}), json!({ "html": null }), json!({ "html": " \n" })] {
        let answer = nothing.clone();
        let quiet = filling("quiet", "task.aside", move |_, _| Ok(answer.clone()));
        assert_eq!(filled(quiet), None, "{nothing}");
    }
}

#[test]
fn an_extension_that_fails_leaves_a_fragment_that_says_so() {
    let nope = filling("nope", "task.aside", |_, _| Err(failure("cannot decide")));
    let (kind, message) = failed(filled(nope));
    assert_eq!(kind, FailureKind::Failed);
    assert!(message.contains("cannot decide"), "{message}");

    for bad in [
        json!("<p>text</p>"),
        json!({ "html": 3 }),
        json!({ "body": "<p>text</p>" }),
        json!({ "docs": { "widget/a": "<p>a</p>" } }),
    ] {
        let answer = bad.clone();
        let broken = filling("broken", "task.aside", move |_, _| Ok(answer.clone()));
        let (kind, message) = failed(filled(broken));
        assert_eq!(kind, FailureKind::Failed, "{bad}");
        assert!(message.contains("`broken.fill`"), "{message}");
    }
}

#[test]
fn a_failure_leaves_the_other_fragments() {
    let nope = filling("nope", "task.aside", |_, _| Err(failure("no")));
    let mut host = host(vec![aside("before"), nope, aside("after")]);
    let found = fragments(&mut host, &SlotQuery::new("task.aside"));
    assert_eq!(found[0].content, html("<p>before</p>"));
    failed(Some(found[1].content.clone()));
    assert_eq!(found[2].content, html("<p>after</p>"));
}

#[test]
fn an_extension_is_sent_the_query_its_mount_and_the_pages() {
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let mut all = ScriptedExtension::new("all")
        .op("all.item", false, |_, _| Ok(json!({ "status": 204 })))
        .route(
            RouteSpec::new(RouteMethod::Get, "/{project}/widgets/{id}", "all.item")
                .page(PageOf::Document("widget".to_string())),
        );
    for slot in SLOTS {
        let seen = Arc::clone(&seen);
        let op = format!("all.{}", slot.replace('.', "-"));
        all = all
            .op(&op, false, move |input, _| {
                seen.lock().unwrap().push(input);
                Ok(json!({}))
            })
            .slot(slot, &op);
    }
    let mut host = host(vec![all]);
    let pages = host.pages();
    let of = |slot: &str| SlotQuery {
        project: Some("p".to_string()),
        ..SlotQuery::new(slot)
    };
    let doc = |slot: &str, doc: &str| SlotQuery {
        doc: Some(doc.to_string()),
        ..of(slot)
    };
    let queries = [
        doc("task.aside", "task/t"),
        SlotQuery {
            at: Some("abc123".to_string()),
            ..doc("phase.aside", "phase/r/one")
        },
        doc("roadmap.header", "roadmap/r"),
        SlotQuery::new("nav"),
        SlotQuery {
            docs: vec!["task/t".to_string(), "roadmap/r".to_string()],
            ..of("search.result")
        },
    ];
    for query in &queries {
        assert!(fragments(&mut host, query).is_empty());
    }
    let seen: Vec<SlotRequest> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|request| serde_json::from_value(request.clone()).unwrap())
        .collect();
    let expected = queries.map(|query| SlotRequest {
        query,
        mount: "/x/all".to_string(),
        pages: pages.clone(),
    });
    assert_eq!(seen, expected);
}

#[test]
fn a_slot_request_and_answer_satisfy_their_schemas() {
    let checked = |spec: rdm_host::OperationSpec| rdm_host::OperationSpec {
        input: rdm_host::ui::slot_request_schema(),
        output: rdm_host::ui::slot_answer_schema(),
        ..spec
    };
    let spec = checked(rdm_host::OperationSpec {
        name: "strict.fill".to_string(),
        summary: "fill".to_string(),
        input: json!({}),
        output: json!({}),
        mutates: false,
        hints: Default::default(),
        renders: Vec::new(),
        view: false,
    });
    let strict = ScriptedExtension::new("strict")
        .op_with(spec, |input, _| {
            let request: SlotRequest = serde_json::from_value(input).unwrap();
            let docs: BTreeMap<String, String> = request
                .query
                .docs
                .into_iter()
                .map(|label| (label, "<b>hit</b>".to_string()))
                .collect();
            Ok(json!({ "docs": docs }))
        })
        .slot("search.result", "strict.fill")
        .slot("nav", "strict.fill");
    let mut host = host(vec![strict]);
    let query = SlotQuery {
        project: Some("p".to_string()),
        docs: vec!["task/t".to_string()],
        ..SlotQuery::new("search.result")
    };
    let hit = BTreeMap::from([("task/t".to_string(), "<b>hit</b>".to_string())]);
    assert_eq!(
        fragments(&mut host, &query)[0].content,
        FragmentContent::Docs(hit)
    );
    assert!(fragments(&mut host, &SlotQuery::new("nav")).is_empty());
}

/// What an extension answering `answer` puts in the hits `task/a` and
/// `task/b` of a search.
fn hits(answer: Value) -> Option<FragmentContent> {
    let search = filling("search", "search.result", move |_, _| Ok(answer.clone()));
    let query = SlotQuery {
        docs: vec!["task/a".to_string(), "task/b".to_string()],
        ..SlotQuery::new("search.result")
    };
    fragments(&mut host(vec![search]), &query)
        .pop()
        .map(|it| it.content)
}

#[test]
fn a_search_s_hits_are_filled_by_document() {
    let some = json!({ "docs": { "task/b": "<b>b</b>", "task/a": "" } });
    let shown = BTreeMap::from([("task/b".to_string(), "<b>b</b>".to_string())]);
    assert_eq!(hits(some), Some(FragmentContent::Docs(shown)));
    assert_eq!(hits(json!({ "docs": {} })), None);
    assert_eq!(hits(json!({ "docs": { "task/a": " " } })), None);

    for bad in [
        json!({ "html": "<p>all of them</p>" }),
        json!({ "docs": { "task/other": "<b>x</b>" } }),
    ] {
        assert_eq!(failed(hits(bad.clone())).0, FailureKind::Failed, "{bad}");
    }
}

#[test]
fn a_search_without_hits_asks_nobody() {
    let search = filling("search", "search.result", |_, _| panic!("asked"));
    let calls = search.calls();
    let mut host = host(vec![search]);
    assert!(fragments(&mut host, &SlotQuery::new("search.result")).is_empty());
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn only_the_slot_s_extensions_are_asked_and_only_where_pages_are_mounted() {
    let task = aside("task");
    let calls = task.calls();
    let mut mounted = host(vec![task]);
    assert!(fragments(&mut mounted, &SlotQuery::new("phase.aside")).is_empty());
    assert!(calls.lock().unwrap().is_empty());

    let task = aside("task");
    let calls = task.calls();
    let kinds = kinds();
    let mut unmounted = ExtensionHost::builder(&kinds)
        .extension(page().boxed())
        .extension(task.boxed())
        .build();
    assert!(fragments(&mut unmounted, &SlotQuery::new("task.aside")).is_empty());
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn an_unknown_slot_is_an_error_that_lists_the_slots() {
    let err = host(vec![])
        .call(
            Ports::new(&mut MemoryStore::new(), context()),
            "page.show",
            json!(SlotQuery::new("footer")),
        )
        .unwrap_err();
    let Error::Extension { error, .. } = &err else {
        panic!("{err:?}");
    };
    assert_eq!(error.code, "host.unknown-slot");
    assert_eq!(error.class, ErrorClass::InvalidInput);
    for slot in SLOTS {
        assert!(error.message.contains(slot), "{}", error.message);
    }
}

/// An extension that, asked for its fragment, tries every way to write and
/// answers with how each was refused.
fn writing() -> ScriptedExtension {
    ScriptedExtension::new("writer")
        .op("writer.put", true, |_, _| panic!("it may not run"))
        .op("writer.fill", false, |_, host| {
            let path = RelPath::new("notes/a.txt").unwrap();
            let code = |err: Error| ExtensionError::from(&err).code;
            let document = widget("theirs");
            let kernel = |err: rdm_kernel::Error| {
                assert!(matches!(err, rdm_kernel::Error::WriteRefused { .. }));
                err.to_string()
            };
            let refused = [
                code(host.put("p", &document, &widget_doc("A")).unwrap_err()),
                code(host.delete("p", &widget("mine")).unwrap_err()),
                code(host.relocate("p", &widget("mine"), "archive").unwrap_err()),
                code(host.call("helper.put", json!({})).unwrap_err()),
                code(host.call("helper.through", json!({})).unwrap_err()),
            ];
            for refused in refused {
                assert!(refused.starts_with("host.write-in-fragment"), "{refused}");
            }
            let refused = [
                kernel(host.write_path(&path, "text".to_string()).unwrap_err()),
                kernel(host.delete_path(&widget_path("mine")).unwrap_err()),
            ];
            for refused in refused {
                assert!(refused.contains("while filling a slot"), "{refused}");
            }
            // It does read what the page's own operation staged.
            let mine = host.get("p", &widget("mine"), None)?;
            Ok(json!({ "html": format!("<p>{}</p>", mine.is_some()) }))
        })
        .slot("task.aside", "writer.fill")
}

/// `helper.put` writes; `helper.through` calls it from a read-only
/// operation, so the mode must be inherited.
fn helper() -> Vec<ScriptedExtension> {
    vec![
        ScriptedExtension::new("helper")
            .op("helper.put", true, |_, _| panic!("it may not run"))
            .op("helper.through", false, |_, host| {
                Ok(host.call("inner.put", json!({}))?)
            }),
        ScriptedExtension::new("inner").op("inner.put", true, |_, _| panic!("it may not run")),
    ]
}

#[test]
fn filling_a_slot_only_reads_and_the_page_s_own_write_lands() {
    let mut extensions = helper();
    extensions.push(writing());
    let mut host = host(extensions);
    let mut store = CountingStore::new(MemoryStore::new());
    let outcome = call(
        &mut host,
        &mut store,
        "page.write",
        &SlotQuery::new("task.aside"),
    );
    let found: Vec<Fragment> = serde_json::from_value(outcome.output).unwrap();
    assert_eq!(found[0].content, html("<p>true</p>"));
    assert_eq!(store.flushes, [[widget_path("mine").as_str().to_string()]]);
    assert!(store.read(&widget_path("mine")).is_ok());
}

#[test]
fn an_extension_that_panics_leaves_a_notice_and_is_unavailable_after() {
    let helper = ScriptedExtension::new("helper")
        .op("helper.peek", false, |_, _| panic!("helper blew up"))
        .op("helper.nav", false, |_, _| {
            Ok(json!({ "html": "<i>n</i>" }))
        })
        .slot("nav", "helper.nav");
    let caller = filling("caller", "task.aside", |_, host| {
        Ok(host.call("helper.peek", json!({}))?)
    });
    let found = both_slots(&mut host(vec![caller, helper, aside("last"), both()]));
    let names: Vec<&str> = found.iter().map(|it| it.extension.as_str()).collect();
    assert_eq!(names, ["caller", "last", "helper"]);
    let (kind, message) = failed(Some(found[0].content.clone()));
    assert_eq!(kind, FailureKind::Crashed);
    assert!(message.contains("helper blew up"), "{message}");
    assert_eq!(found[1].content, html("<p>last</p>"));
    // `helper` was left in the middle of a call, so it is not used again.
    let (kind, _) = failed(Some(found[2].content.clone()));
    assert_eq!(kind, FailureKind::Unavailable);
}

#[test]
fn an_extension_already_being_called_is_not_asked() {
    // `acme` calls the page from an operation of its own.
    let acme = aside("acme").op("acme.page", false, |_, host| {
        let query = json!(SlotQuery::new("task.aside"));
        Ok(host.call("page.show", query)?)
    });
    let mut host = host(vec![acme, aside("other")]);
    let outcome = call(
        &mut host,
        &mut MemoryStore::new(),
        "acme.page",
        &SlotQuery::new("task.aside"),
    );
    let found: Vec<Fragment> = serde_json::from_value(outcome.output).unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].extension, "other");
    assert!(outcome.fragment_failures.is_empty());
}

#[test]
fn fragments_do_not_nest() {
    let outer = filling("outer", "task.aside", |_, host| {
        let within = host.fragments(&SlotQuery::new("nav"))?;
        Ok(json!({ "html": format!("<p>{}</p>", within.len()) }))
    });
    let nav = filling("nav", "nav", |_, _| Ok(json!({ "html": "<i>n</i>" })));
    let mut host = host(vec![outer, nav]);
    let found = fragments(&mut host, &SlotQuery::new("task.aside"));
    assert_eq!(found[0].content, html("<p>0</p>"));
    assert_eq!(fragments(&mut host, &SlotQuery::new("nav")).len(), 1);
}

#[test]
fn an_event_handler_gets_no_fragments() {
    let task = aside("task");
    let calls = task.calls();
    let guard = ScriptedExtension::new("guard")
        .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
        .on_event(|_, host| {
            assert!(host.fragments(&SlotQuery::new("task.aside"))?.is_empty());
            Ok(Verdict::Accept)
        });
    let mut host = host(vec![task, guard]);
    let mut store = CountingStore::new(MemoryStore::new());
    call(&mut host, &mut store, "page.write", &SlotQuery::new("nav"));
    assert_eq!(store.commits, 1);
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn once_the_budget_is_spent_the_rest_are_not_asked() {
    let task = aside("task");
    let calls = task.calls();
    let mut host = host_as(vec![task], |host| host.fragment_budget(Duration::ZERO));
    let found = fragments(&mut host, &SlotQuery::new("task.aside"));
    let (kind, message) = failed(Some(found[0].content.clone()));
    assert_eq!(kind, FailureKind::TimeSpent);
    assert!(message.contains("`task` was not asked"), "{message}");
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn the_time_a_fragment_takes_is_spent_for_all_of_the_call_s_slots() {
    let slow = filling("slow", "task.aside", |_, _| {
        std::thread::sleep(Duration::from_millis(50));
        Ok(json!({ "html": "<p>slow</p>" }))
    });
    let next = aside("next")
        .op("next.nav", false, |_, _| Ok(json!({ "html": "<i>n</i>" })))
        .slot("nav", "next.nav");
    let calls = next.calls();
    // The budget is a little over half a deadline, the least an extension is
    // asked with: `slow` spends that little, and whoever is asked has half a
    // minute.
    let mut host = host_as(vec![slow, next, both()], |host| {
        host.fragment_deadline(Duration::from_secs(60))
            .fragment_budget(Duration::from_millis(30_020))
    });

    let found = both_slots(&mut host);
    let names: Vec<&str> = found.iter().map(|it| it.extension.as_str()).collect();
    assert_eq!(names, ["slow", "next", "next"]);
    assert_eq!(found[0].content, html("<p>slow</p>"));
    for not_asked in &found[1..] {
        let (kind, message) = failed(Some(not_asked.content.clone()));
        assert_eq!(kind, FailureKind::TimeSpent, "{message}");
    }
    assert!(calls.lock().unwrap().is_empty());

    // Another call has a budget of its own.
    let found = fragments(&mut host, &SlotQuery::new("nav"));
    assert_eq!(found[0].content, html("<i>n</i>"));
    assert_eq!(*calls.lock().unwrap(), ["next.nav"]);
}

#[test]
fn an_extension_that_crashed_is_unavailable_even_when_the_budget_is_spent() {
    // It spends the whole budget, then crashes.
    let broken = filling("broken", "task.aside", |_, host| {
        let end = host.deadline().unwrap();
        std::thread::sleep(end.saturating_duration_since(std::time::Instant::now()));
        panic!("it blew up")
    })
    .op("broken.nav", false, |_, _| panic!("it may not run"))
    .slot("nav", "broken.nav");
    let time = Duration::from_secs(2);
    let mut host = host_as(vec![broken, both()], |host| {
        host.fragment_deadline(time).fragment_budget(time)
    });
    let found = both_slots(&mut host);
    let kinds: Vec<FailureKind> = found
        .into_iter()
        .map(|it| failed(Some(it.content)).0)
        .collect();
    assert_eq!(kinds, [FailureKind::Crashed, FailureKind::Unavailable]);
}

#[test]
fn a_fragment_s_deadline_is_its_last_and_what_it_calls_shares_it() {
    let seen: Arc<Mutex<Vec<(std::time::Instant, bool)>>> = Arc::default();
    let look = |seen: &Arc<Mutex<Vec<(std::time::Instant, bool)>>>, host: &dyn Host| {
        let deadline = host.deadline().expect("it has a deadline");
        seen.lock()
            .unwrap()
            .push((deadline, host.deadline_is_fixed()));
    };
    let (within, own) = (Arc::clone(&seen), Arc::clone(&seen));
    let helper = ScriptedExtension::new("helper").op("helper.look", false, move |_, host| {
        look(&within, host);
        std::thread::sleep(Duration::from_millis(5));
        Ok(json!({}))
    });
    let caller = filling("caller", "task.aside", move |_, host| {
        look(&own, host);
        host.call("helper.look", json!({}))?;
        look(&own, host);
        Ok(json!({}))
    });
    let mut host = host(vec![helper, caller]);
    fragments(&mut host, &SlotQuery::new("task.aside"));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert!(seen.iter().all(|it| *it == (seen[0].0, true)), "{seen:?}");
}

#[test]
fn an_operation_called_after_the_fragment_s_time_is_not_run() {
    let helper = ScriptedExtension::new("helper").op("helper.look", false, |_, _| Ok(json!({})));
    let calls = helper.calls();
    let late = filling("late", "task.aside", |_, host| {
        let end = host.deadline().unwrap();
        while std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        let err = host.call("helper.look", json!({})).unwrap_err();
        assert!(matches!(err, Error::CallNotServed { .. }), "{err:?}");
        // A built-in that is late is still heard.
        Ok(json!({ "html": "<p>late</p>" }))
    });
    let mut host = host_as(vec![helper, late], |host| {
        host.fragment_deadline(Duration::from_millis(1))
    });
    let found = fragments(&mut host, &SlotQuery::new("task.aside"));
    assert_eq!(found[0].content, html("<p>late</p>"));
    assert!(calls.lock().unwrap().is_empty());
}
