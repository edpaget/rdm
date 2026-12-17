//! A kind registered next to the built-ins is searched when the registry
//! marks it searchable, and only then: through `search()` directly and
//! through the extension host's `search.query`, whose registry is the one
//! the host was built over.

use rdm_core::builtin_kinds::builtin;
use rdm_core::item_ref::ItemKind;
use rdm_core::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
use rdm_core::model::{Priority, TaskStatus};
use rdm_core::store::{MemoryStore, RelPath, Store};
use rdm_ext_search::SearchExtension;
use rdm_ext_search::search::{ItemStatus, SearchFilter, SearchResult, search};
use rdm_host::{CallContext, ExtensionHost, Ports};
use serde_json::{Value, json};

const WIDGETS: &[Layout] = &[Layout {
    name: "active",
    template: "projects/{project}/widgets/{widget}.md",
}];
const GADGETS: &[Layout] = &[Layout {
    name: "active",
    template: "projects/{project}/gadgets/{gadget}.md",
}];
const NOTES: &[Layout] = &[Layout {
    name: "active",
    template: "projects/{project}/notes/{note}.md",
}];

/// A kind with one layout, titled by `title` and statused by `status`.
fn spec(
    name: &'static str,
    id: &'static str,
    layouts: &'static [Layout],
    title: Option<&'static str>,
    searchable: bool,
) -> KindSpec {
    KindSpec {
        name,
        id,
        layouts,
        aliases: &[],
        roles: Roles {
            title,
            status: title.map(|_| "status"),
            searchable,
            ref_keys: &[],
            commit: None,
            statuses: &[],
        },
        references: &[],
        view_check: None,
        hooks: KindHooks::default(),
        parts: None,
    }
}

/// The built-in registry plus a searchable `widget`, a non-searchable
/// `gadget`, and a searchable `note` with no title role.
fn registry() -> KindRegistry {
    let mut registry = builtin().clone();
    registry
        .register(spec("widget", "{widget}", WIDGETS, Some("title"), true))
        .unwrap();
    registry
        .register(spec("gadget", "{gadget}", GADGETS, Some("title"), false))
        .unwrap();
    registry
        .register(spec("note", "{note}", NOTES, None, true))
        .unwrap();
    registry
}

/// Project `p` with a task, a widget, a gadget and a note, each matching
/// `lantern`.
fn store() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "p", "P").unwrap();
    // The task is written as its kind's typed view: the task operations
    // live in the tasks extension.
    rdm_core::io::write_task(
        &mut store,
        "p",
        "buy-oil",
        &rdm_core::document::Document {
            frontmatter: rdm_core::model::Task {
                project: "p".to_string(),
                title: "Buy lantern oil".to_string(),
                status: TaskStatus::Open,
                priority: Priority::Medium,
                created: chrono::Local::now().date_naive(),
                tags: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: String::new(),
            unknown: rdm_core::document::UnknownKeys::default(),
        },
    )
    .unwrap();
    for (path, text) in [
        (
            "projects/p/widgets/w1.md",
            "---\ntitle: Lantern widget\nstatus: open\ntags:\n- light\n---\n\nA widget.\n",
        ),
        (
            "projects/p/gadgets/g1.md",
            "---\ntitle: Lantern gadget\nstatus: open\n---\n\nA gadget.\n",
        ),
        (
            "projects/p/notes/n1.md",
            "---\nstatus: draft\n---\n\nRemember the lantern.\n",
        ),
    ] {
        store
            .write(&RelPath::new(path).unwrap(), text.to_string())
            .unwrap();
    }
    store
}

fn every_hit() -> SearchFilter {
    SearchFilter {
        min_score_ratio: Some(0.0),
        ..SearchFilter::default()
    }
}

fn hit<'a>(results: &'a [SearchResult], kind: &str) -> Option<&'a SearchResult> {
    results.iter().find(|r| r.kind == kind)
}

#[test]
fn a_searchable_registered_kind_is_searched_and_a_non_searchable_one_is_not() {
    let mut store = store();
    let results = search(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store),
        &registry(),
        "lantern",
        &every_hit(),
    )
    .unwrap();

    let widget = hit(&results, "widget").expect("a widget hit");
    assert_eq!(widget.identifier, "w1");
    assert_eq!(widget.project, "p");
    assert_eq!(widget.title, "Lantern widget");
    assert_eq!(widget.status.as_deref(), Some("open"));
    assert_eq!(widget.tags, Some(vec!["light".to_string()]));
    assert_eq!(widget.item, None);

    let task = hit(&results, "task").expect("the task hit beside it");
    assert_eq!(task.identifier, "buy-oil");
    assert!(hit(&results, "gadget").is_none(), "{results:?}");
}

/// The hits `search.query` returns from a host built over `kinds`.
fn query_through_the_host(kinds: &KindRegistry) -> Vec<Value> {
    let mut store = store();
    let context = CallContext::new(None);
    // The tasks extension serves the store's tasks to search, through the
    // host, as it does in the shipped build.
    let mut host = ExtensionHost::builder(kinds)
        .extension(Box::new(SearchExtension::new()))
        .extension(Box::new(rdm_ext_tasks::TasksExtension))
        .build();
    let outcome = host
        .call(
            Ports::new(&mut store, &context),
            "search.query",
            json!({ "query": "lantern", "min_score_ratio": 0 }),
        )
        .unwrap();
    outcome.output.as_array().expect("an array of hits").clone()
}

#[test]
fn the_host_s_registry_brings_the_kind_into_search_query() {
    let hits = query_through_the_host(&registry());
    let widget = hits
        .iter()
        .find(|h| h["kind"] == "widget")
        .unwrap_or_else(|| panic!("a widget hit in {hits:?}"));
    assert_eq!(widget["identifier"], "w1");
    assert_eq!(widget["title"], "Lantern widget");

    let hits = query_through_the_host(builtin());
    assert!(hits.iter().any(|h| h["kind"] == "task"), "{hits:?}");
    assert!(!hits.iter().any(|h| h["kind"] == "widget"), "{hits:?}");
}

#[test]
fn kind_and_status_filters_leave_a_registered_kind_out_and_tags_select_it() {
    let mut store = store();
    let registry = registry();
    let mut found = |filter: SearchFilter| {
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store),
            &registry,
            "lantern",
            &filter,
        )
        .unwrap();
        hit(&results, "widget").is_some()
    };

    assert!(!found(SearchFilter {
        kinds: vec![ItemKind::Task],
        ..every_hit()
    }));
    assert!(!found(SearchFilter {
        status: Some(ItemStatus {
            value: "open".to_string(),
            phase: false,
            task: true,
        }),
        ..every_hit()
    }));
    assert!(found(SearchFilter {
        tags: Some(vec!["light".to_string()]),
        ..every_hit()
    }));
    assert!(!found(SearchFilter {
        tags: Some(vec!["dark".to_string()]),
        ..every_hit()
    }));
}

/// The store of [`store()`] with one more widget, `bad`, written as `text`.
fn store_with_widget(text: &str) -> MemoryStore {
    let mut store = store();
    store
        .write(
            &RelPath::new("projects/p/widgets/bad.md").unwrap(),
            text.to_string(),
        )
        .unwrap();
    store
}

#[test]
fn a_registered_kind_s_unreadable_document_fails_the_search() {
    for text in [
        // Frontmatter that is not YAML.
        "---\ntitle: [Lantern\n---\n\nA widget.\n",
        // YAML whose tagged value the frontmatter reader rejects.
        "---\ntitle: !!int Lantern\nstatus: open\n---\n\nA widget.\n",
    ] {
        let mut store = store_with_widget(text);
        assert!(
            search(
                &mut rdm_extkit::test_support::StoreItems::new(&mut store),
                &registry(),
                "lantern",
                &every_hit()
            )
            .is_err(),
            "{text:?}"
        );
        // Over the built-in registry the widget is not searched, so the
        // same store searches cleanly.
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store),
            builtin(),
            "lantern",
            &every_hit(),
        )
        .unwrap();
        assert!(hit(&results, "task").is_some(), "{results:?}");
    }
}

#[test]
fn a_title_that_is_not_a_scalar_is_read_as_no_title() {
    let mut store = store_with_widget("---\ntitle:\n- Lantern\nstatus: open\n---\n\nA lantern.\n");
    let results = search(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store),
        &registry(),
        "lantern",
        &every_hit(),
    )
    .unwrap();
    let bad = results
        .iter()
        .find(|r| r.kind == "widget" && r.identifier == "bad")
        .unwrap_or_else(|| panic!("a hit for widget bad in {results:?}"));
    assert_eq!(bad.title, "widget/bad");
}

#[test]
fn a_kind_without_a_title_role_is_titled_by_its_label() {
    let mut store = store();
    let results = search(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store),
        &registry(),
        "lantern",
        &every_hit(),
    )
    .unwrap();
    let note = hit(&results, "note").expect("a note hit");
    assert_eq!(note.title, "note/n1");
    assert_eq!(note.identifier, "n1");
}
