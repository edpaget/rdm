//! An executable extension's operations and event subscriptions work
//! exactly as a built-in extension's do.
//!
//! Every scenario runs the same `ScenarioExtension` on two hosts over
//! identically seeded stores: once as a built-in, and once as an
//! executable (a copy of `rdm-devtools-ext-fixture` serving it over
//! stdio). The call outcomes, the flushed store contents and the events
//! the extension received must be equal.

mod support;

use std::path::Path;
use std::time::Duration;

use rdm_devtools::ext_fixture::{Misbehave, Scenario, ScenarioExtension, SlotDoes, SlotScenario};
use rdm_host::{
    CallOutcome, Error, EventDetail, EventName, ExecutableExtension, Extension, ExtensionError,
    ExtensionHost, FailureKind, FieldReference, FieldSpec, Fragment, FragmentContent,
    FragmentFailure, HttpMounts, ManifestCache, Ports, RenderFormat, SlotQuery, Warning,
};
use rdm_kernel::KindRegistry;
use serde_json::{Value, json};

use support::ext::{
    CountingStore, Step, call, context, err_code, fixture_copy, kinds, none, same, scenario, store,
    widgets,
};

#[test]
fn echo_and_input_refused_before_running() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        none,
        &[
            call("fx.echo", json!({ "text": "hi" })),
            call("fx.echo", json!({ "text": 3 })),
            call("fx.echo", json!({ "text": "hi", "extra": true })),
            call("fx.nope", json!({})),
        ],
        false,
    );
    assert_eq!(
        outcomes[0],
        json!({ "ok": { "text": "hi", "actor": "tester" }, "reports": [] })
    );
    assert_eq!(err_code(&outcomes[1]), "host.invalid-input");
    assert_eq!(err_code(&outcomes[2]), "host.invalid-input");
    assert_eq!(err_code(&outcomes[3]), "host.unknown-operation");
}

#[test]
fn bad_output_and_an_operation_failure() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        none,
        &[call("fx.bad-output", json!({})), call("fx.fail", json!({}))],
        false,
    );
    assert_eq!(err_code(&outcomes[0]), "host.invalid-output");
    assert_eq!(
        outcomes[1]["err"],
        json!({
            "code": "fx.failed",
            "message": "the fixture fails on purpose",
            "class": "conflict"
        })
    );
}

#[test]
fn writes_through_the_document_methods_and_the_store_port() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        none,
        &[
            call(
                "fx.write",
                json!({ "action": "put", "id": "n", "title": "New" }),
            ),
            call(
                "fx.write",
                json!({ "action": "put", "id": "a", "title": "A2" }),
            ),
            call("fx.write", json!({ "action": "delete", "id": "b" })),
            call("fx.write", json!({ "action": "delete", "id": "zz" })),
            call(
                "fx.write",
                json!({ "action": "relocate", "id": "n", "layout": "archive" }),
            ),
            call(
                "fx.write",
                json!({ "action": "relocate", "id": "a", "layout": "attic" }),
            ),
            call(
                "fx.write",
                json!({ "action": "put", "kind": "nope", "id": "x", "title": "X" }),
            ),
            call("fx.store-write", json!({ "id": "s" })),
        ],
        false,
    );
    assert!(outcomes[0]["ok"].is_object(), "{}", outcomes[0]);
    assert_eq!(err_code(&outcomes[3]), "host.document-not-found");
    assert_eq!(err_code(&outcomes[5]), "host.unknown-layout");
    assert_eq!(err_code(&outcomes[6]), "host.invalid-doc-ref");
    assert!(outcomes[7]["ok"].is_object(), "{}", outcomes[7]);
}

#[test]
fn every_read_host_method_without_a_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        none,
        &[call("fx.probe", probe_input())],
        false,
    );
    let probe = &outcomes[0]["ok"];
    assert_eq!(
        probe["repos"]["source"]["rev_parse"]["err"]["code"],
        "host.no-repository"
    );
    assert_eq!(probe["head"], json!({ "ok": "mem-2" }));
    assert_eq!(probe["deadline"], json!(true));
}

#[test]
fn every_read_host_method_with_a_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        none,
        &[call("fx.probe", probe_input())],
        true,
    );
    let probe = &outcomes[0]["ok"];
    let source = &probe["repos"]["source"];
    assert_eq!(
        source["read_binary"],
        json!({ "ok": { "entry": "blob", "base64": "iVBOR/8A" } })
    );
    assert_eq!(
        source["list"],
        json!({ "ok": { "listing": "files", "files": [
            { "path": "src/lib.rs", "kind": "file", "id": "id of src/lib.rs" },
            { "path": "src/link.rs", "kind": "symlink" },
            { "path": "src/vendor", "kind": "gitlink", "id": "id of src/vendor" },
        ]}})
    );
    assert_eq!(source["rev_parse_failing"]["err"]["code"], "host.kernel");
    assert_eq!(source["object"], json!({ "ok": [0xff, 0x00] }));
    assert_eq!(source["object_unknown"], json!({ "ok": null }));
    assert_eq!(source["object_failing"]["err"]["code"], "host.kernel");
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let changed = ["src/lib.rs", "src/link.rs"];
    for (fact, history) in [
        (
            "history",
            json!({ "history": "commits", "commits": [{ "id": sha, "paths": changed }] }),
        ),
        ("history_cut", json!({ "history": "incomplete" })),
        ("history_missing_rev", json!({ "history": "rev-missing" })),
    ] {
        assert_eq!(source[fact], json!({ "ok": history }), "{fact}");
    }
    assert_eq!(source["history_failing"]["err"]["code"], "host.kernel");
    assert_eq!(source["reachable"], json!({ "ok": true }));
    assert_eq!(source["reachable_missing"], json!({ "ok": false }));
    assert_eq!(
        source["worktree_resolve_commit"]["err"]["code"],
        "host.kernel"
    );
    assert_eq!(
        probe["repos"]["checkout"]["item"],
        json!({ "ok": "widget/a" })
    );
    assert_eq!(probe["plan_location"]["path"], "/plans");
    assert!(
        probe["edges"]["ok"]
            .as_array()
            .is_some_and(|edges| edges.len() >= 3)
    );
    assert_eq!(probe["read_path_at_unknown"]["err"]["code"], "host.kernel");
}

/// A listing's misses stay apart across the transport, and a failure is none
/// of them.
#[test]
fn a_missing_revision_and_a_missing_directory_are_listed_apart() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        none,
        &[call("fx.probe", probe_input())],
        true,
    );
    let source = &outcomes[0]["ok"]["repos"]["source"];
    assert_eq!(
        source["list_missing_rev"],
        json!({ "ok": { "listing": "rev-missing" } })
    );
    assert_eq!(
        source["list_missing_dir"],
        json!({ "ok": { "listing": "path-missing" } })
    );
    assert_eq!(
        source["list_file"],
        json!({ "ok": { "listing": "not-a-directory" } })
    );
    assert_eq!(source["list_failing"]["err"]["code"], "host.kernel");
}

/// The conformance scenario `fx`, contributing `fx_blocks` (links under
/// relation `blocks`) and `fx_weight` (an integer) to widgets.
fn contributing(log: &Path) -> Scenario {
    let field = |field: &str, schema: Value, rel: Option<&str>| FieldSpec {
        kind: "widget".to_string(),
        field: field.to_string(),
        schema,
        reference: rel.map(|rel| FieldReference {
            rel: rel.to_string(),
        }),
    };
    let links = json!({ "type": "array", "items": { "type": "string" } });
    Scenario {
        fields: vec![
            field("fx_blocks", links, Some("blocks")),
            field("fx_weight", json!({ "type": "integer" }), None),
        ],
        ..scenario("fx", log)
    }
}

#[test]
fn contributed_fields_behave_alike_on_both_transports() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let set = |field: &str, value: Value| {
        call(
            "fx.set-field",
            json!({ "project": "p", "doc": "widget/a", "field": field, "value": value }),
        )
    };
    let outcomes = same(
        dir.path(),
        &contributing(&log),
        none,
        &[
            set("fx_blocks", json!(["rdm:widget/b"])),
            set("fx_weight", json!(3)),
            set("fx_weight", json!("soon")),
            set("fx_blocks", json!(["b"])),
            call("fx.probe", probe_input()),
            call(
                "fx.set-field",
                json!({ "project": "p", "doc": "widget/a", "field": "fx_weight" }),
            ),
            call("fx.probe", probe_input()),
        ],
        false,
    );
    for set in &outcomes[..2] {
        assert!(set["ok"].is_object(), "{set}");
    }
    for refused in &outcomes[2..4] {
        assert_eq!(err_code(refused), "host.invalid-field");
    }
    let blocks = json!({ "extension": "fx", "field": "fx_blocks", "value": ["rdm:widget/b"] });
    let weight = json!({ "extension": "fx", "field": "fx_weight", "value": 3 });
    assert_eq!(
        outcomes[4]["ok"]["contributed"],
        json!({ "ok": [blocks, weight] })
    );
    let edges = outcomes[4]["ok"]["edges"]["ok"].as_array().unwrap();
    assert!(
        edges.iter().any(|edge| edge["rel"] == "blocks"),
        "{edges:?}"
    );
    assert_eq!(outcomes[6]["ok"]["contributed"], json!({ "ok": [blocks] }));
}

fn probe_input() -> Value {
    json!({
        "project": "p",
        "doc": "widget/a",
        "path": "projects/p/widgets/a.md",
        "rev": "HEAD",
        "checkout": "/worktrees/t"
    })
}

/// The fixture `fx`, subscribed to every event for widgets with `detail`.
fn subscriber(log: &Path, detail: EventDetail) -> Scenario {
    Scenario {
        subscriptions: vec![
            widgets(EventName::PreWrite, detail),
            widgets(EventName::Validate, detail),
            widgets(EventName::PostWrite, detail),
            widgets(EventName::PostCommit, detail),
        ],
        ..scenario("fx", log)
    }
}

/// A second fixture, `other`, as a built-in on both hosts: it writes, and
/// subscribes to nothing.
fn other() -> Vec<Box<dyn Extension>> {
    vec![Box::new(ScenarioExtension::new(Scenario::new("other")))]
}

/// Events in both detail modes: a refusal on `pre-write` (another
/// extension's write) and on `validate` (the fixture's own), an accepted
/// write, `post-commit`, a gadget write that does not wake the fixture,
/// and `doc.list` from the kernel, which raises no event.
fn events_in(detail: EventDetail) {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &subscriber(&log, detail),
        other,
        &[
            call(
                "other.write",
                json!({ "action": "put", "id": "f", "title": "forbidden" }),
            ),
            call(
                "fx.write",
                json!({ "action": "put", "id": "g", "title": "forbidden" }),
            ),
            call(
                "other.write",
                json!({ "action": "put", "id": "ok", "title": "Fine" }),
            ),
            call(
                "other.write",
                json!({ "action": "put", "kind": "gadget", "id": "h", "title": "H" }),
            ),
            call("doc.list", json!({ "project": "p", "kinds": ["widget"] })),
            Step::Committed(&["projects/p/widgets/ok.md", "projects/p/gadgets/h.md"]),
            call("fx.events", json!({})),
        ],
        false,
    );
    let refused_on = |outcome: &Value| {
        assert_eq!(err_code(outcome), "host.refused", "{outcome}");
        let message = outcome["err"]["message"].as_str().unwrap().to_string();
        if message.contains("on `pre-write`") {
            "pre-write"
        } else {
            "validate"
        }
    };
    // With references only, `pre-write` cannot see the new title (the
    // write is not staged yet), so the refusal comes on `validate`.
    let first = match detail {
        EventDetail::Refs => "validate",
        EventDetail::Full => "pre-write",
    };
    assert_eq!(refused_on(&outcomes[0]), first);
    assert_eq!(refused_on(&outcomes[1]), "validate");
    assert!(outcomes[2]["ok"].is_object(), "{}", outcomes[2]);
    assert!(outcomes[3]["ok"].is_object(), "{}", outcomes[3]);
    assert_eq!(outcomes[5], json!({ "committed": [] }));
    let events = outcomes[6]["ok"].as_array().unwrap();
    let names: Vec<&str> = events
        .iter()
        .map(|event| event["event"].as_str().unwrap())
        .collect();
    let mut expected = vec!["pre-write"];
    if detail == EventDetail::Refs {
        expected.push("validate");
    }
    expected.extend([
        "validate",
        "pre-write",
        "validate",
        "post-write",
        "post-commit",
    ]);
    assert_eq!(
        names, expected,
        "the gadget write and doc.list woke nothing"
    );
    assert!(
        events
            .iter()
            .flat_map(|event| event["changes"].as_array().unwrap())
            .all(|change| change["kind"] == "widget")
    );
}

#[test]
fn events_with_references_only() {
    events_in(EventDetail::Refs);
}

#[test]
fn events_with_full_documents() {
    events_in(EventDetail::Full);
}

#[test]
fn a_failing_post_write_is_reported_and_undoes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &Scenario {
            fail_post_write: true,
            ..subscriber(&log, EventDetail::Refs)
        },
        other,
        &[
            call(
                "other.write",
                json!({ "action": "put", "id": "n", "title": "New" }),
            ),
            Step::Committed(&["projects/p/widgets/n.md"]),
        ],
        false,
    );
    let reports = outcomes[0]["reports"].as_array().unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0]["failure"]["code"], "fx.post-write-failed");
}

/// The fixture `scenario` registered as a built-in and as an executable
/// copy under `dir`, each alone on its own host, both registered.
fn both_transports<'k>(
    kinds: &'k KindRegistry,
    dir: &Path,
    scenario: &Scenario,
) -> (ExtensionHost<'k>, ExtensionHost<'k>) {
    let exe = fixture_copy(dir, &scenario.name, scenario);
    let builtin = ExtensionHost::builder(kinds)
        .extension(Box::new(ScenarioExtension::new(scenario.clone())))
        .build();
    let executable = ExtensionHost::builder(kinds)
        .extension(Box::new(
            ExecutableExtension::new(&exe).with_cache(ManifestCache::new(dir.join("cache"))),
        ))
        .build();
    assert!(builtin.refusals().is_empty(), "{:?}", builtin.refusals());
    assert!(
        executable.refusals().is_empty(),
        "{:?}",
        executable.refusals()
    );
    (builtin, executable)
}

/// `fx.note`'s output for `{id, text}`, then each format rendered, as
/// `{ok}` (the text, or `null` when the format is not declared) or `{err}`.
fn note_rendered(host: &mut ExtensionHost<'_>) -> Vec<Value> {
    let mut store = CountingStore::new(store());
    let output = host
        .call(
            Ports::new(&mut store, context()),
            "fx.note",
            json!({ "id": "n1", "text": "hi" }),
        )
        .unwrap()
        .output;
    let mut rendered = vec![output.clone()];
    for format in [
        RenderFormat::Human,
        RenderFormat::Markdown,
        RenderFormat::Table,
    ] {
        rendered.push(match host.render("fx.note", format, &output) {
            Ok(text) => json!({ "ok": text }),
            Err(err) => json!({ "err": ExtensionError::from(&err) }),
        });
    }
    rendered
}

#[test]
fn an_operation_renders_alike_on_both_transports() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let (mut builtin, mut executable) = both_transports(&kinds, dir.path(), &scenario("fx", &log));
    let expected = note_rendered(&mut builtin);
    assert_eq!(note_rendered(&mut executable), expected);
    assert_eq!(
        expected,
        [
            json!({ "id": "n1", "text": "hi" }),
            json!({ "ok": "Note n1: hi\n" }),
            json!({ "ok": "### Note n1\n\nhi\n" }),
            json!({ "ok": null }),
        ]
    );
}

#[test]
fn a_failed_rendering_is_the_same_extension_error_on_both_transports() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let (mut builtin, mut executable) = both_transports(
        &kinds,
        dir.path(),
        &Scenario {
            fail_render: true,
            ..scenario("fx", &log)
        },
    );
    let expected = note_rendered(&mut builtin);
    assert_eq!(note_rendered(&mut executable), expected);
    assert_eq!(
        expected[1]["err"],
        json!({
            "code": "fx.render-failed",
            "message": "the fixture fails to render on purpose",
            "class": "internal"
        })
    );
    // An extension's own failure leaves it available.
    let mut store = CountingStore::new(store());
    executable
        .call(
            Ports::new(&mut store, context()),
            "fx.echo",
            json!({ "text": "hi" }),
        )
        .unwrap();
}

#[test]
fn a_host_request_while_rendering_crashes_the_extension() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let exe = fixture_copy(
        dir.path(),
        "fx",
        &Scenario {
            misbehave: Some(Misbehave::UnknownHostMethod),
            ..scenario("fx", &log)
        },
    );
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(ExecutableExtension::new(&exe)))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let err = host
        .render(
            "fx.note",
            RenderFormat::Human,
            &json!({ "id": "n1", "text": "hi" }),
        )
        .unwrap_err();
    let Error::ExtensionCrashed {
        extension,
        op,
        message,
    } = &err
    else {
        panic!("expected ExtensionCrashed, got {err:?}");
    };
    assert_eq!((extension.as_str(), op.as_str()), ("fx", "fx.note"));
    assert!(message.contains("op/render"), "{message}");
    let mut store = CountingStore::new(store());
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

/// `fx.echo {text: "hi"}`'s outcome on `host`, over a fresh store.
fn echo(host: &mut ExtensionHost<'_>) -> CallOutcome {
    let mut store = CountingStore::new(store());
    host.call(
        Ports::new(&mut store, context()),
        "fx.echo",
        json!({ "text": "hi" }),
    )
    .unwrap()
}

#[test]
fn an_operations_warnings_arrive_alike_on_both_transports() {
    let dir = tempfile::tempdir().unwrap();
    let kinds = kinds();
    let warned = Scenario {
        warnings: vec!["w1".to_string(), "w2".to_string()],
        ..Scenario::new("fx")
    };
    let (mut builtin, mut executable) = both_transports(&kinds, dir.path(), &warned);

    let (expected, actual) = (echo(&mut builtin), echo(&mut executable));
    assert_eq!(
        expected.warnings,
        [
            Warning::new("fx.fixture-warning", "w1"),
            Warning::new("fx.fixture-warning", "w2"),
        ]
    );
    assert_eq!(actual.warnings, expected.warnings);
    assert_eq!(actual.output, expected.output);
}

#[test]
fn an_extension_sending_no_warnings_behaves_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let kinds = kinds();
    let (mut builtin, mut executable) = both_transports(&kinds, dir.path(), &Scenario::new("fx"));

    let (expected, actual) = (echo(&mut builtin), echo(&mut executable));
    assert!(expected.warnings.is_empty());
    assert!(actual.warnings.is_empty());
    assert_eq!(actual.output, json!({ "text": "hi", "actor": "tester" }));
    assert_eq!(actual.output, expected.output);
}

/// The mounts of a host that serves pages.
fn mounts() -> HttpMounts {
    HttpMounts::new("/x", "/projects/{project}/docs/{kind}/{id}")
}

/// A scenario of `name` that fills `slots`.
fn filling(name: &str, slots: Vec<SlotScenario>) -> Scenario {
    Scenario {
        slots,
        ..Scenario::new(name)
    }
}

/// What `<asker>.fragments` returns for `query` on `host`.
fn fragments(host: &mut ExtensionHost<'_>, asker: &str, query: &SlotQuery) -> Vec<Fragment> {
    let mut store = CountingStore::new(store());
    let outcome = host
        .call(
            Ports::new(&mut store, context()),
            &format!("{asker}.fragments"),
            json!(query),
        )
        .unwrap();
    store.assert_nothing_staged();
    serde_json::from_value(outcome.output).unwrap()
}

/// A task page's aside, asked for at a revision.
fn aside() -> SlotQuery {
    SlotQuery {
        project: Some("p".to_string()),
        doc: Some("widget/a".to_string()),
        at: Some("mem-1".to_string()),
        ..SlotQuery::new("task.aside")
    }
}

/// What the fixture puts in the slot `query` names when it does `does`: as a
/// built-in, then as an executable.
fn filled_by(does: &SlotDoes, query: &SlotQuery) -> [Vec<Fragment>; 2] {
    let dir = tempfile::tempdir().unwrap();
    let kinds = kinds();
    let fx = filling("fx", vec![SlotScenario::new(&query.slot, does.clone())]);
    let exe = fixture_copy(dir.path(), "fx", &fx);
    let transports: [Box<dyn Extension>; 2] = [
        Box::new(ScenarioExtension::new(fx)),
        Box::new(ExecutableExtension::new(&exe)),
    ];
    transports.map(|fx| {
        // Far more than either needs: how late is too late is not asked here.
        let long = Duration::from_secs(60);
        let mut host = ExtensionHost::builder(&kinds)
            .http(mounts())
            .fragment_deadline(long)
            .fragment_budget(long)
            .extension(Box::new(ScenarioExtension::new(Scenario::new("other"))))
            .extension(fx)
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        fragments(&mut host, "other", query)
    })
}

#[test]
fn a_slot_is_filled_alike_on_both_transports() {
    let search = SlotQuery {
        project: Some("p".to_string()),
        docs: vec!["widget/a".to_string(), "widget/b".to_string()],
        ..SlotQuery::new("search.result")
    };
    for (does, query) in [
        (SlotDoes::Html("hi".to_string()), aside()),
        (SlotDoes::Html("hit".to_string()), search),
        (SlotDoes::Nothing, aside()),
        (SlotDoes::Fail, aside()),
        (SlotDoes::Write, aside()),
        (SlotDoes::BadOutput, aside()),
    ] {
        let [builtin, executable] = filled_by(&does, &query);
        assert_eq!(executable, builtin, "{does:?}");
        match does {
            SlotDoes::Html(_) if query.slot == "search.result" => {
                let hit = |doc: &str| {
                    let html = format!("<p>hit [search.result p {doc} -]</p>");
                    (doc.to_string(), html)
                };
                let hits = ["widget/a", "widget/b"].map(hit).into();
                assert_eq!(builtin[0].content, FragmentContent::Docs(hits));
            }
            SlotDoes::Html(_) => {
                let html = "<p>hi [task.aside p widget/a mem-1]</p>".to_string();
                assert_eq!(builtin[0].content, FragmentContent::Html(html));
            }
            SlotDoes::Nothing => assert!(builtin.is_empty(), "{builtin:?}"),
            _ => assert_eq!(failure(&builtin).kind, FailureKind::Failed, "{does:?}"),
        }
    }
}

/// Why the one fragment of `found` failed.
fn failure(found: &[Fragment]) -> &FragmentFailure {
    match found {
        [
            Fragment {
                content: FragmentContent::Failed(failure),
                ..
            },
        ] => failure,
        other => panic!("{other:?}"),
    }
}

/// The message is each transport's own: a panic's text, or that the process
/// exited.
#[test]
fn a_crash_while_filling_a_slot_is_one_on_both_transports() {
    for found in filled_by(&SlotDoes::Crash, &aside()) {
        assert_eq!(found[0].extension, "fx");
        assert_eq!(failure(&found).kind, FailureKind::Crashed, "{found:?}");
    }
}

#[test]
fn an_executable_asks_for_fragments_as_a_built_in_does() {
    let dir = tempfile::tempdir().unwrap();
    let kinds = kinds();
    // It fills the slot too, but not while it is itself the one asking.
    let html = |text: &str| {
        vec![SlotScenario::new(
            "task.aside",
            SlotDoes::Html(text.to_string()),
        )]
    };
    let fx = filling("fx", html("mine"));
    let exe = fixture_copy(dir.path(), "fx", &fx);
    let transports: [Box<dyn Extension>; 2] = [
        Box::new(ScenarioExtension::new(fx)),
        Box::new(ExecutableExtension::new(&exe)),
    ];
    let failing = vec![SlotScenario::new("task.aside", SlotDoes::Fail)];
    let [builtin, executable] = transports.map(|fx| {
        let mut host = ExtensionHost::builder(&kinds)
            .http(mounts())
            .extension(fx)
            .extension(Box::new(ScenarioExtension::new(filling(
                "one",
                html("one"),
            ))))
            .extension(Box::new(ScenarioExtension::new(filling(
                "two",
                failing.clone(),
            ))))
            .build();
        fragments(&mut host, "fx", &aside())
    });
    assert_eq!(executable, builtin);
    let names: Vec<&str> = builtin.iter().map(|it| it.extension.as_str()).collect();
    assert_eq!(names, ["one", "two"]);
}
